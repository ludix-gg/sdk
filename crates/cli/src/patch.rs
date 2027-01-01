//! `ldx patch live --version 2.0.6 data/levels.pak`: a new version that is the one on the channel with only these files
//! replaced. It is an ordinary release whose lists come from the old version instead of a folder, so the server says
//! which files it lacks, and that can only be the named ones. The channel is set only if nobody changed it meanwhile.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use ludix_core::model::{FileEntry, Manifest, Policy};
use ludix_core::paths::name_key;
use ludix_core::sign::PublicKey;
use ludix_core::system::{family, Family, ALL, LINUX, WINDOWS};

use crate::api::{ChannelInfo, Refused};
use crate::channels::{move_unchanged, Wait};
use crate::diff::release_manifest_of;
use crate::everyday::{has_now, no_channel, not_used, who_stays, Game, Players};
use crate::game_build::{config_of, flag_of, label, target, Build, Contents};
use crate::out::Out;
use crate::programs::Program;
use crate::push::{read_notes, say_missing, upload, wait_published, STEPS as PUSH_STEPS};
use crate::scan::{app_name, is_app, read_one, ScannedFile, Source};
use crate::syncing::Endpoints;
use crate::ui::render::{count, size};
use crate::ui::{paint, Kind};

/// The steps of sending it, as the live view lists them.
pub const STEPS: [&str; 3] = [PUSH_STEPS[1], PUSH_STEPS[2], PUSH_STEPS[3]];

pub struct PatchArgs {
    pub channel: String,
    pub version: String,
    /// Paths in the game.
    pub files: Vec<String>,
    /// The builds named; none: `here` is the channel's only one.
    pub builds: Vec<(&'static str, PathBuf)>,
    pub common: Option<PathBuf>,
    pub here: PathBuf,
    pub notes: Option<PathBuf>,
}

/// A patch that is ready to be shown, agreed to and sent.
#[derive(Debug)]
pub struct Patch {
    channel: String,
    seq: u64,
    private: bool,
    version: String,
    /// The version it starts from.
    base: String,
    notes: Option<String>,
    /// Complete lists. Only the files of `new` can be read.
    builds: Vec<Build>,
    new: Vec<Build>,
    /// What the user is shown, without the question.
    pub lines: Vec<String>,
    pub question: String,
}

/// One system's build on the channel.
struct Served {
    system: &'static str,
    release_id: String,
    version: String,
}

/// A file to put in the place of `old`.
struct Replacement {
    system: &'static str,
    old: FileEntry,
    new: ScannedFile,
}

/// Reads the channel's version and the named files. `None`: they are the same as in that version.
pub async fn prepare(ep: &Endpoints, game: &Game, args: &PatchArgs) -> Result<Option<Patch>> {
    let api = &game.api;
    if !api.has_feature("expected_seq").await? {
        bail!("Ludix can't do this yet. Try again later, or use ldx push");
    }
    let notes = args.notes.as_deref().map(read_notes).transpose()?;
    let all = api.list_channels().await?;
    let Some(channel) = all.iter().find(|c| c.name == args.channel) else {
        return Err(no_channel(&game.name, &args.channel, &all));
    };
    not_used(api, &args.version).await?;
    let served = served(channel)?;
    let (base, named) = choose(channel, &served, args)?;
    let files = (args.files.iter())
        .map(|f| path_in_game(f))
        .collect::<Result<BTreeSet<String>>>()?;

    let key = (api.project_public_key().await?)
        .ok_or_else(|| anyhow!("Ludix didn't send this game's public key"))?;
    let key = PublicKey::from_base64(&key)?;
    let mut releases = BTreeMap::new();
    let mut lists: Vec<(&Served, Manifest)> = Vec::new();
    for s in &served {
        if !releases.contains_key(&s.release_id) {
            releases.insert(&s.release_id, api.get_release(&s.release_id).await?);
        }
        let release = &releases[&s.release_id];
        let m = release_manifest_of(ep, &game.id, release, s.system, &game.token, &key).await?;
        lists.push((s, m));
    }

    let of_base = || {
        lists
            .iter()
            .filter(|(s, _)| s.release_id == base.release_id)
    };
    let (named, common, version) = (named, args.common.clone(), base.version.clone());
    let builds: Vec<(&'static str, Manifest)> =
        of_base().map(|(s, m)| (s.system, m.clone())).collect();
    let (found, builds) = tokio::task::spawn_blocking(move || {
        replacements(&files, &builds, &named, common.as_deref(), &version).map(|r| (r, builds))
    })
    .await??;
    let changed: Vec<Replacement> = (found.into_iter())
        .filter(|r| r.old.sha256 != r.new.sha256 || r.old.exec != r.new.exec)
        .collect();
    if changed.is_empty() {
        return Ok(None);
    }

    let lines = lines(game, channel, base, args, &changed, &lists);
    let to = match Players::of(channel) {
        Players::All => format!("all players on {}", channel.name),
        Players::Everyone => "everyone who can see the game".to_string(),
        Players::Invited => format!("testers with an invite to {}", channel.name),
        Players::Private => format!("players on the private channel {}", channel.name),
    };
    Ok(Some(Patch {
        channel: channel.name.clone(),
        seq: channel.seq,
        private: channel.private,
        version: args.version.clone(),
        base: base.version.clone(),
        notes,
        new: builds
            .iter()
            .map(|(system, _)| Build {
                system,
                files: (changed.iter())
                    .filter(|r| r.system == *system)
                    .map(|r| r.new.clone())
                    .collect(),
                links: Vec::new(),
                remove: None,
            })
            .collect(),
        builds: (builds.into_iter())
            .map(|(system, m)| full_list(system, m, &changed))
            .collect(),
        lines,
        question: format!("Publish {} and give it to {to}? [y/N] ", args.version),
    }))
}

/// Publishes it and sets the channel, unless the channel changed since [`prepare`].
pub async fn send(game: &Game, patch: Patch, wait: Wait, out: &dyn Out) -> Result<()> {
    let (api, channel, version) = (&game.api, patch.channel.as_str(), patch.version.as_str());
    out.step(STEPS[0]);
    let mut builds = patch.builds;
    let contents = match builds.len() == 1 && builds[0].system == WINDOWS {
        true => Contents::Plain(builds.remove(0)),
        false => Contents::Systems(builds),
    };
    let notes = patch.notes.as_deref();
    let draft = api.create_release(version, &contents, notes, patch.private, Some(channel));
    let draft = draft.await?;
    let rid = draft.release_id.as_str();
    let new: BTreeSet<&str> = (patch.new.iter())
        .flat_map(|b| b.files.iter().map(|f| f.sha256.as_str()))
        .collect();
    if draft.missing.iter().any(|sha| !new.contains(sha.as_str())) {
        // Only a draft, which the next push of this version replaces anyway.
        let _ = api.delete_release(rid).await;
        bail!(
            "{} was deleted while you were patching it. Nothing was published",
            patch.base
        );
    }
    say_missing(out, &format!("draft {rid} created"), draft.missing.len());
    upload(api, rid, &draft.missing, &patch.new, out).await?;

    out.step(STEPS[2]);
    api.finalize(rid).await?;
    out.say(&format!("finalizing {rid} ..."));
    wait_published(api, rid, wait, out).await?;
    let why = match move_unchanged(api, channel, rid, false, Some(patch.seq), wait, out).await {
        Ok(Some(_)) => {
            out.done(Some(&format!("live on channel \"{channel}\"")));
            out.result(&paint(Kind::Ok, &format!("{channel} has {version}")));
            return Ok(());
        }
        Ok(None) => format!(
            "{channel} changed while you were patching: {}.",
            has_now(api, channel).await
        ),
        Err(e) if e.is::<Refused>() => e.to_string(),
        Err(e) => {
            return Err(e.context(format!(
                "{version} is published, but it may not be on {channel}. Look with ldx channels list. To put it there: \
                 ldx channels set {channel} {rid}{}",
                game.flag
            )))
        }
    };
    match api.delete_release(rid).await {
        Ok(()) => bail!(
            "{why}\n{version} was not given to anyone and has been deleted. Look at the channel, then patch again"
        ),
        Err(e) => bail!(
            "{why}\n{version} was not given to anyone, but it couldn't be deleted: {e:#}\n\
             To delete it: ldx releases delete {version}{}",
            game.flag
        ),
    }
}

fn served(channel: &ChannelInfo) -> Result<Vec<Served>> {
    if channel.builds.is_empty() {
        let version = channel.version.clone();
        return Ok(vec![Served {
            system: WINDOWS,
            release_id: channel.release_id.clone(),
            version: version
                .ok_or_else(|| anyhow!("{} has no version yet. Use ldx push", channel.name))?,
        }]);
    }
    (channel.builds.iter())
        .map(|b| {
            let system = (ALL.into_iter().find(|s| *s == b.system)).ok_or_else(|| {
                anyhow!(
                    "{} has a build this ldx doesn't know ({}). Run ldx upgrade",
                    channel.name,
                    b.system
                )
            })?;
            Ok(Served {
                system,
                release_id: b.release_id.clone(),
                version: b.version.clone(),
            })
        })
        .collect()
}

type Folders = Vec<(&'static str, PathBuf)>;

/// The version to patch, and the folder of each build that was named.
fn choose<'a>(
    channel: &ChannelInfo,
    served: &'a [Served],
    args: &PatchArgs,
) -> Result<(&'a Served, Folders)> {
    let name = &channel.name;
    let example = || format!("--{} build/game", flag_of(served[0].system));
    let one_version = served.iter().all(|s| s.release_id == served[0].release_id);
    if args.builds.is_empty() {
        if served.len() == 1 {
            let here = match args.common {
                Some(_) => Vec::new(),
                None => vec![(served[0].system, args.here.clone())],
            };
            return Ok((&served[0], here));
        }
        if args.common.is_some() && one_version {
            return Ok((&served[0], Vec::new()));
        }
        let names: Vec<&str> = served.iter().map(|s| label(s.system)).collect();
        bail!(
            "{name} has builds for {}{}. Say which one, for example {}",
            names.join(" and "),
            if one_version {
                ""
            } else {
                ", from different versions"
            },
            example()
        );
    }
    let mut base: Option<&Served> = None;
    for (system, _) in &args.builds {
        let Some(s) = served.iter().find(|s| s.system == *system) else {
            bail!("{name} has no {} build", label(system));
        };
        match base {
            Some(b) if b.release_id != s.release_id => bail!(
                "on {name}, {} is on {} and {} is on {}. Patch one version at a time",
                label(b.system),
                b.version,
                label(s.system),
                s.version
            ),
            _ => base = Some(s),
        }
    }
    Ok((base.expect("a build was named"), args.builds.clone()))
}

/// `data\levels.pak` and `./data/levels.pak` are `data/levels.pak`.
fn path_in_game(typed: &str) -> Result<String> {
    let path = match cfg!(windows) {
        true => typed.replace('\\', "/"),
        false => typed.to_string(),
    };
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !matches!(*p, "" | "."))
        .collect();
    if Path::new(typed).is_absolute()
        || path.starts_with('/')
        || path.contains(':')
        || parts.contains(&"..")
        || parts.is_empty()
    {
        bail!("{typed}: name a file by its path in the game, for example data/levels.pak");
    }
    Ok(parts.join("/"))
}

/// Finds each of `files` in `builds`, and reads the new one from the build's own folder, else from the common files.
fn replacements(
    files: &BTreeSet<String>,
    builds: &[(&'static str, Manifest)],
    named: &[(&'static str, PathBuf)],
    common: Option<&Path>,
    version: &str,
) -> Result<Vec<Replacement>> {
    for root in named.iter().map(|(_, p)| p.as_path()).chain(common) {
        if !root.is_dir() {
            bail!(
                "{} isn't a folder. patch takes files from a folder",
                root.display()
            );
        }
    }
    let mut out = Vec::new();
    for path in files {
        let mut replaced = false;
        // A build of this version that hasn't the file, though its folder does.
        let mut lacks = None;
        for (system, m) in builds {
            let own = (named.iter().find(|(s, _)| s == system)).map(|(_, p)| p.as_path());
            if own.is_none() && common.is_none() {
                continue;
            }
            if let Some(app) = own.and_then(|p| app_name(p, target(system))) {
                bail!("{}", in_app(&format!("{app}/{path}")));
            }
            let Some(old) = find(system, m, path) else {
                if own.is_some_and(|p| p.join(path).is_file()) {
                    lacks = Some(*system);
                }
                continue;
            };
            let sources = own.into_iter().chain(common);
            let Some((root, file)) = (sources
                .flat_map(|r| [(r, r.join(path)), (r, r.join(&old.path))]))
            .find(|(_, f)| f.symlink_metadata().is_ok()) else {
                match own {
                    Some(own) => bail!("there is no {path} in {}", own.display()),
                    None => continue,
                }
            };
            if family(system) == Some(Family::Mac) && is_sealed(m, &old.path) {
                bail!("{}", in_app(&old.path));
            }
            if file.symlink_metadata()?.is_symlink() {
                bail!(
                    "{path} is a link in {}. To change links, use ldx push",
                    root.display()
                );
            }
            let mut new = read_one(&file, &old.path, &config_of(root, None, target(system))?, target(system))?
                .ok_or_else(|| anyhow!(
                    "{path} is left out of every push, as it usually holds secrets. To ship it anyway, add it to \
                     `include` in ludix.toml"
                ))?;
            new.policy = old.policy;
            new.exec = *system != WINDOWS && (new.exec || old.exec);
            replaced = true;
            out.push(Replacement {
                system,
                old: old.clone(),
                new,
            });
        }
        if let (Some(system), true) = (lacks, replaced) {
            bail!(
                "the {} build of {version} has no {path}\npatch only replaces files. To add files, use ldx push",
                label(system)
            );
        }
        if !replaced {
            bail!("{}", not_there(path, builds, named, common, version));
        }
    }
    Ok(out)
}

/// The file at `path`, by the system's own rules for names.
fn find<'m>(system: &str, m: &'m Manifest, path: &str) -> Option<&'m FileEntry> {
    let key = |p: &str| name_key(Some(system), p);
    let wanted = key(path);
    (m.files.iter()).find(|f| key(&f.path) == wanted && (system != LINUX || f.path == path))
}

fn in_app(path: &str) -> String {
    format!(
        "{path} is inside a Mac app\n\
         Changing it breaks the app's signature. Build and sign the app again, then use ldx push"
    )
}

/// Whether `path` is in a Mac app, or in anything else with a signature over its files.
fn is_sealed(m: &Manifest, path: &str) -> bool {
    let folders = path.rsplit_once('/').map_or("", |(f, _)| f);
    folders.split('/').any(is_app)
        || m.names().any(|n| {
            n.strip_suffix("_CodeSignature/CodeResources")
                .map(|p| p.strip_suffix("Contents/").unwrap_or(p))
                .is_some_and(|sealed| path.starts_with(sealed))
        })
}

/// Why `path` can't be replaced in any of the builds.
fn not_there(
    path: &str,
    builds: &[(&'static str, Manifest)],
    named: &[(&'static str, PathBuf)],
    common: Option<&Path>,
    version: &str,
) -> String {
    let only = "patch only replaces files. To add files, use ldx push";
    let roots = || named.iter().map(|(_, p)| p.as_path()).chain(common);
    if roots().any(|r| r.join(path).is_dir()) {
        return format!("{path} is a folder. Name the files in it");
    }
    let looked_in = |system: &str| common.is_some() || named.iter().any(|(s, _)| *s == system);
    let lists = || builds.iter().filter(|(s, _)| looked_in(s));
    if lists().any(|(s, m)| find(s, m, path).is_some()) {
        let root = common.map_or_else(String::new, |p| p.display().to_string());
        return format!("there is no {path} in {root}");
    }
    if lists().any(|(_, m)| m.links.iter().any(|l| l.path == path)) {
        return format!("{path} is a link in {version}. To change links, use ldx push");
    }
    let names: BTreeSet<&str> = lists()
        .flat_map(|(_, m)| m.files.iter().map(|f| f.path.as_str()))
        .collect();
    let similar = similar(path, &names);
    match similar.is_empty() {
        true => format!("{path} isn't in {version}\n{only}"),
        false => format!(
            "{path} isn't in {version}. Did you mean {}?\n{only}",
            similar.join(" or ")
        ),
    }
}

/// Up to three of `names` that `path` may be a mistake for: a letter or two off, or the same file in another folder.
fn similar<'a>(path: &str, names: &BTreeSet<&'a str>) -> Vec<&'a str> {
    let last = |p: &str| p.rsplit('/').next().unwrap_or(p).to_lowercase();
    let (wanted, file) = (path.to_lowercase(), last(path));
    let mut found: Vec<(usize, &str)> = (names.iter())
        .filter_map(|n| match distance(&wanted, &n.to_lowercase(), 2) {
            Some(d) => Some((d, *n)),
            None if last(n) == file => Some((3, *n)),
            None => None,
        })
        .collect();
    found.sort();
    found.into_iter().take(3).map(|(_, n)| n).collect()
}

/// How many letters to add, remove or change to get from `a` to `b`; `None` when it is more than `most`.
fn distance(a: &str, b: &str, most: usize) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > most {
        return None;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = before + usize::from(x != y);
            before = row[j + 1];
            row[j + 1] = change.min(before + 1).min(row[j] + 1);
        }
    }
    Some(row[b.len()]).filter(|d| *d <= most)
}

/// The old list with the new files in it. `remove` is always sent: left out, the server would take it from the newest
/// version, which may be another one.
fn full_list(system: &'static str, m: Manifest, changed: &[Replacement]) -> Build {
    let files = (m.files.into_iter())
        .map(|f| {
            let new = changed
                .iter()
                .find(|r| r.system == system && r.old.path == f.path);
            match new {
                Some(r) => r.new.clone(),
                None => ScannedFile {
                    path: f.path,
                    size: f.size,
                    sha256: f.sha256,
                    policy: f.policy,
                    source: Source::Dir(PathBuf::new()), // never read
                    exec: f.exec,
                    program: Program::None,
                },
            }
        })
        .collect();
    Build {
        system,
        files,
        links: m.links,
        remove: Some(m.remove),
    }
}

fn lines(
    game: &Game,
    channel: &ChannelInfo,
    base: &Served,
    args: &PatchArgs,
    changed: &[Replacement],
    lists: &[(&Served, Manifest)],
) -> Vec<String> {
    let of_base: Vec<_> = (lists.iter())
        .filter(|(s, _)| s.release_id == base.release_id)
        .collect();
    let paths: BTreeSet<&str> = changed.iter().map(|r| r.old.path.as_str()).collect();
    let mut out = vec![format!(
        "{}: {} is {} from {} with {} replaced",
        game.name,
        args.version,
        base.version,
        channel.name,
        match paths.len() {
            1 => "1 file".to_string(),
            n => format!("{} files", count(n as u64)),
        }
    )];
    // One line for the systems where a file changes in the same way.
    let mut rows: Vec<(String, Vec<&str>)> = Vec::new();
    for r in changed {
        let was = match r.old.size == r.new.size {
            true => String::new(),
            false => format!(" (was {})", size(r.old.size)),
        };
        let row = format!("{}  {}{was}", r.old.path, size(r.new.size));
        match rows.iter_mut().find(|(text, _)| *text == row) {
            Some((_, systems)) => systems.push(label(r.system)),
            None => rows.push((row, vec![label(r.system)])),
        }
    }
    for (row, systems) in rows {
        let systems = match of_base.len() {
            1 => String::new(),
            _ => format!("  {}", systems.join(", ")),
        };
        out.push(format!("  {} {row}{systems}", paint(Kind::Note, "~")));
    }
    let total: usize = of_base.iter().map(|(_, m)| m.files.len()).sum();
    match total - changed.len() {
        0 => {}
        1 => out.push(format!(
            "The other file stays as it is in {}.",
            base.version
        )),
        n => out.push(format!(
            "The other {} files stay as they are in {}.",
            count(n as u64),
            base.version
        )),
    }
    for path in &paths {
        let of_path = || changed.iter().filter(|r| r.old.path == *path);
        if of_path().any(|r| r.old.policy == Policy::Preserve) {
            out.push(format!(
                "{path} is preserved: only new installs get this one."
            ));
        }
        for (s, m) in lists {
            let taken = of_path().any(|r| r.system == s.system && s.release_id == base.release_id);
            let same = find(s.system, m, path)
                .is_some_and(|f| of_path().any(|r| r.old.sha256 == f.sha256));
            if same && !taken {
                out.push(format!(
                    "{} has the same {path}, and it isn't changed.",
                    label(s.system)
                ));
            }
        }
    }
    let systems: Vec<&str> = of_base.iter().map(|(s, _)| s.system).collect();
    out.extend(who_stays(channel, &systems, "This patch"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_the_ones_in_the_game() {
        for (typed, path) in [
            ("data/a.pak", "data/a.pak"),
            ("./data//a.pak", "data/a.pak"),
        ] {
            assert_eq!(path_in_game(typed).unwrap(), path);
        }
        if cfg!(windows) {
            assert_eq!(path_in_game(r".\data\a.pak").unwrap(), "data/a.pak");
        }
        for typed in [
            "../a.pak",
            "data/../../a",
            "/etc/passwd",
            "C:/game/a.pak",
            ".",
            "",
        ] {
            assert!(path_in_game(typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn mistakes_find_what_was_meant() {
        let names = BTreeSet::from([
            "data/levels.pak",
            "data/music.pak",
            "old/Arena.pak",
            "game.exe",
        ]);
        for (typed, meant) in [
            ("data/levls.pak", vec!["data/levels.pak"]),
            ("DATA/Levels.pak", vec!["data/levels.pak"]),
            ("data/arena.pak", vec!["old/Arena.pak"]),
            ("readme.txt", vec![]),
        ] {
            assert_eq!(similar(typed, &names), meant, "{typed}");
        }
    }
}
