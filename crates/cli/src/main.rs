use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use ludix_cli::api::{revoke_token, token_info, Api, Refused, ReleaseInfo, Revoked};
use ludix_cli::build::BuildArgs;
use ludix_cli::channels::{
    channel_line, say_who_stays, serves_intel_macs, set_channel_and_wait, VERIFY_WAIT,
};
use ludix_cli::config::{
    credentials_path, current_credentials, current_project, named_project, Granted, Store,
};
use ludix_cli::diff;
use ludix_cli::endpoints::{CONSOLE_URL, VERSION};
use ludix_cli::everyday::{is_person, Game};
use ludix_cli::finish::{self, FinishArgs};
use ludix_cli::folders::{folders_path, key_of, remember_sent, Entry, Folders};
use ludix_cli::game_build::{system_of_flag, Input};
use ludix_cli::hashes;
use ludix_cli::launcher::{self, parse_pair, LauncherPush};
use ludix_cli::launcher_check::{self, ExitWith};
use ludix_cli::login;
use ludix_cli::news;
use ludix_cli::out::Stdio;
use ludix_cli::patch::{self, PatchArgs};
use ludix_cli::plain_push::{self, Plan};
use ludix_cli::promote::{self, promote, Promote};
use ludix_cli::push::{push, push_agreed, read_notes, PushArgs};
use ludix_cli::status;
use ludix_cli::switch;
use ludix_cli::syncing::{run_sync, run_verify, Endpoints, RemoteArgs, STEP_CHECK, STEP_VERIFY};
use ludix_cli::ui::{self, paint, paint_err, Kind, Progress, Session, Settings};

#[derive(Parser)]
#[command(name = "ldx", version = VERSION.as_str(), about = "Ludix update service CLI")]
struct Cli {
    /// The game to act on, by name or id (default: the one `ldx use` set; see `ldx projects`).
    #[arg(long, global = true, value_name = "NAME|ID")]
    project: Option<String>,
    /// How commands show their steps: a live view on an interactive terminal (auto), plain lines for logs
    /// (plain), or the live view wherever ANSI codes work (tty).
    #[arg(long, global = true, value_enum, default_value_t = Progress::Auto)]
    progress: Progress,
    /// List every file and the build tools' whole output, as plain lines.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Cmd,
}

/// A folder or zip for each system.
#[derive(Args)]
#[group(id = "systems", multiple = true)]
struct SystemInputs {
    /// The Windows build: a folder or zip.
    #[arg(long, value_name = "PATH")]
    windows: Option<PathBuf>,
    /// The Mac build for both kinds of Mac: `Game.app`, or a folder or zip that holds it.
    #[arg(long, value_name = "PATH")]
    mac: Option<PathBuf>,
    /// A Mac build for Apple silicon only.
    #[arg(long, value_name = "PATH")]
    mac_arm64: Option<PathBuf>,
    /// A Mac build for Intel only.
    #[arg(long, value_name = "PATH")]
    mac_intel: Option<PathBuf>,
    /// The Linux build: a folder or zip.
    #[arg(long, value_name = "PATH")]
    linux: Option<PathBuf>,
}

impl SystemInputs {
    fn with(self, common: Option<PathBuf>) -> Input {
        use ludix_core::system::{LINUX, MACOS, MACOS_ARM64, MACOS_X64, WINDOWS};
        let builds = [
            (WINDOWS, self.windows),
            (MACOS, self.mac),
            (MACOS_ARM64, self.mac_arm64),
            (MACOS_X64, self.mac_intel),
            (LINUX, self.linux),
        ];
        Input::Systems {
            builds: (builds.into_iter())
                .filter_map(|(system, path)| Some((system, path?)))
                .collect(),
            common,
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Log in: authorize ldx for one or more games in the browser (LUDIX_PROJECT / LUDIX_TOKEN skip the login).
    Login {
        /// Store an API token created in the console instead (CI and scripts). Prefer --token-stdin: a token on the
        /// command line can show in the process list and shell history.
        #[arg(long, conflicts_with_all = ["use_device_code", "token_stdin"])]
        token: Option<String>,
        /// Read the API token from standard input (`echo "$LUDIX_TOKEN" | ldx login --token-stdin`).
        #[arg(long, conflicts_with = "use_device_code")]
        token_stdin: bool,
        /// No browser here (SSH, a build box): print a link to open on any device and wait for approval.
        #[arg(long)]
        use_device_code: bool,
    },
    /// List the games ldx is logged in to; `*` marks the default.
    Projects,
    /// Make a stored game the default.
    Use {
        /// The game, by name or id (see `ldx projects`).
        #[arg(value_name = "NAME|ID")]
        project: String,
    },
    /// Revoke and forget a game's token (every game's without an argument).
    Logout {
        /// The game, by name or id (default: every game).
        #[arg(value_name = "NAME|ID")]
        project: Option<String>,
    },
    /// Remember the game and channel for this folder, as a default for your own use at the terminal.
    ///
    /// Run it in the game's folder: `ldx switch beta`. Folders inside it use the same channel. It is stored in your own
    /// settings, never in the folder, and scripts don't use it.
    Switch {
        /// The channel to use here. It must exist (see `ldx channels list`).
        #[arg(required_unless_present = "none")]
        channel: Option<String>,
        /// Forget this folder's game and channel.
        #[arg(long, conflicts_with = "channel")]
        none: bool,
    },
    /// Show this folder's game and channel, the version it has, and what changed here since. Changes nothing.
    ///
    /// It compares the build of the last push from here, or the one named, as `ldx diff` does, with a shorter report.
    /// Choose the folder's channel with `ldx switch`.
    Status {
        /// The Windows build's folder, or a zip of it.
        #[arg(conflicts_with_all = ["systems", "common"])]
        input: Option<PathBuf>,
        #[command(flatten)]
        systems: SystemInputs,
        /// Files every system gets: a folder or zip. A system's own file of the same name wins.
        #[arg(long, value_name = "PATH", requires = "systems")]
        common: Option<PathBuf>,
        /// The ludix.toml to scan with (default: the one in the folder or zip), as `ldx push --config`.
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Upload a game as a new release: one folder or zip for Windows, or one for each system.
    ///
    /// `ldx push ./Game --version 1.2.0` publishes a Windows build. A version for several systems is pushed in one go:
    /// `ldx push --windows build/win --mac build/Game.app --linux build/linux --version 1.2.0`.
    Push {
        /// The Windows build's folder, or a zip of it.
        #[arg(required_unless_present = "systems", conflicts_with_all = ["systems", "common"])]
        input: Option<PathBuf>,
        #[command(flatten)]
        systems: SystemInputs,
        /// Files every system gets: a folder or zip. A system's own file of the same name wins.
        #[arg(long, value_name = "PATH", requires = "systems")]
        common: Option<PathBuf>,
        /// Add these builds to a version that other machines push builds of too. Nothing is published until
        /// `ldx releases finish`, which also sets the channel and the notes. Pushing a system again replaces its build.
        #[arg(long, conflicts_with_all = ["channel", "notes"])]
        part: bool,
        /// The new release's version, as players see it (`1.2.0`).
        #[arg(long)]
        version: String,
        /// Point this channel at the release once it is published. Default: on a terminal, the channel this folder uses
        /// (`ldx switch`), after asking if all players would get the release; otherwise no channel.
        #[arg(long)]
        channel: Option<String>,
        /// Publish without setting a channel, also where this folder uses one.
        #[arg(long, conflicts_with = "channel")]
        no_channel: bool,
        /// Don't ask before pushing to the channel this folder uses.
        #[arg(long)]
        yes: bool,
        /// Make a private release (for testers) without setting a channel. A push to a private channel is private
        /// already.
        #[arg(long, conflicts_with = "channel")]
        private: bool,
        /// The ludix.toml to use, for every system (default: the one at the root of each folder or zip).
        #[arg(long)]
        config: Option<PathBuf>,
        /// Markdown file with the release notes players see (optional; editable later with `releases notes`).
        #[arg(long, value_name = "FILE")]
        notes: Option<PathBuf>,
    },
    /// The game's news posts, as players see them in the launcher: list them, or change them with the commands below.
    News {
        #[command(subcommand)]
        cmd: Option<NewsCmd>,
        /// Print the posts as JSON, for scripts.
        #[arg(long)]
        json: bool,
    },

    /// List, pin and delete releases, and edit their release notes.
    Releases {
        #[command(subcommand)]
        cmd: ReleasesCmd,
    },
    /// List channels and point them at releases.
    Channels {
        #[command(subcommand)]
        cmd: ChannelsCmd,
    },
    /// Put the version that one channel has on another: `ldx promote beta live`. Uploads nothing.
    ///
    /// Shows who gets it and asks first. It never takes players back to an older version: `ldx rollback` does.
    Promote {
        /// The channel that has the version.
        from: String,
        /// The channel that gets it.
        to: String,
        /// Don't ask. Needed in a script.
        #[arg(long)]
        yes: bool,
    },
    /// Publish a new version that is the one on a channel with only the named files replaced.
    ///
    /// Run it in the build folder: `ldx patch live --version 2.0.6 data/levels.pak`. Only the named files are read and
    /// uploaded; all others stay as they are in the channel's version. Shows the changes and asks first. It can't add
    /// or delete files, or change files inside a Mac app: `ldx push` does.
    Patch {
        /// The channel whose version is patched, and which gets the new one.
        channel: String,
        /// The files, by their path in the game, as `ldx diff` shows them.
        #[arg(required = true, value_name = "FILE")]
        files: Vec<String>,
        /// The new release's version, as players see it (`1.2.1`).
        #[arg(long)]
        version: String,
        #[command(flatten)]
        systems: SystemInputs,
        /// A folder whose files replace those of every system's build that has them.
        #[arg(long, value_name = "PATH")]
        common: Option<PathBuf>,
        /// Markdown file with the release notes players see.
        #[arg(long, value_name = "FILE")]
        notes: Option<PathBuf>,
        /// Don't ask. Needed in a script.
        #[arg(long)]
        yes: bool,
    },
    /// Point a channel at the release with the given version.
    Rollback {
        /// The channel to change.
        channel: String,
        /// The version of a published release.
        #[arg(long)]
        to: String,
    },
    /// Bring a local folder up to date with a channel.
    Sync {
        /// The folder to update (created if needed).
        dir: PathBuf,
        #[command(flatten)]
        remote: RemoteOpts,
        /// Hash every file instead of trusting size and mtime.
        #[arg(long)]
        repair: bool,
    },
    /// Hash a local folder against a channel and report mismatches; downloads nothing.
    Verify {
        /// The installed copy to check.
        dir: PathBuf,
        #[command(flatten)]
        remote: RemoteOpts,
    },
    /// Show what `ldx push` would change on a channel, or what changed between two releases; changes nothing.
    ///
    /// With one argument, a folder or zip is scanned exactly as `ldx push` scans it (ludix.toml, the default
    /// exclusions, `include`) and compared with the release the channel has now. With two, they are release versions,
    /// older first (`ldx diff 2.0.5 2.0.6`). Unlike `ldx verify`, which hashes an installed copy to find damaged
    /// files, `diff` compares what you are about to publish with what players have. Exit 0 whether or not anything
    /// differs (see --exit-code).
    ///
    /// `--windows`, `--mac`, `--linux` and `--common` take the same folders and zips as `ldx push`, and compare each
    /// system's build with the one the channel has for it.
    #[command(verbatim_doc_comment)]
    Diff {
        /// A folder or zip, or two release versions (older first).
        #[arg(value_name = "FOLDER|ZIP|VERSION", required_unless_present = "systems", num_args = 1..=2,
              conflicts_with_all = ["systems", "common"])]
        targets: Vec<String>,
        #[command(flatten)]
        systems: SystemInputs,
        /// Files every system gets: a folder or zip. A system's own file of the same name wins.
        #[arg(long, value_name = "PATH", requires = "systems")]
        common: Option<PathBuf>,
        /// The channel to compare a folder or zip with [default: live].
        #[arg(long)]
        channel: Option<String>,
        /// The ludix.toml to scan with (default: the one in the folder or zip), as `ldx push --config`.
        #[arg(long)]
        config: Option<PathBuf>,
        /// The game's public key (default: the game's own key from Ludix, when ldx is logged in).
        #[arg(long)]
        public_key: Option<String>,
        /// Read every file again. Without it, a file whose size and times are the same since ldx last read it is
        /// taken as unchanged.
        #[arg(long)]
        rehash: bool,
        /// Exit 1 when something differs and 2 when the comparison fails (for scripts).
        #[arg(long)]
        exit_code: bool,
        /// Print the comparison as one JSON object on stdout.
        #[arg(long)]
        json: bool,
    },
    /// Build, check, publish and manage launchers.
    Launcher {
        #[command(subcommand)]
        cmd: LauncherCmd,
    },
    /// Replace this ldx with the newest release for this computer (checked and signed; never a downgrade).
    Upgrade,
}

#[derive(Args)]
struct RemoteOpts {
    /// The game's public key (the console shows it).
    #[arg(long)]
    public_key: String,
    /// The channel to read.
    #[arg(long, default_value = "live")]
    channel: String,
    /// The build to read: windows, mac, mac-arm64, mac-intel or linux [default: the one the folder has, else the one
    /// for this computer, else the only one there is].
    #[arg(long, value_parser = system_of_flag)]
    system: Option<&'static str>,
}

#[derive(Subcommand)]
enum ReleasesCmd {
    /// List the versions that wait to be finished, then the published releases, newest first.
    List,
    /// Publish a version whose builds were pushed with `ldx push --part`, and wait until it is.
    ///
    /// Run it once, after every machine has pushed its part. For a version that is already finished, it only sets the
    /// channel, and refuses when the channel has a version that was published later or replaced this one.
    Finish {
        /// The version, as given to `ldx push`.
        version: String,
        /// Refuse unless the version has a build for each of these: windows, mac, mac-arm64, mac-intel, linux.
        #[arg(long, value_name = "SYSTEMS", value_delimiter = ',', value_parser = system_of_flag)]
        require: Vec<&'static str>,
        /// Point this channel at the release once it is published (default: no channel).
        #[arg(long)]
        channel: Option<String>,
        /// Make it a private release (for testers) without setting a channel.
        #[arg(long, conflicts_with = "channel")]
        private: bool,
        /// Markdown file with the release notes players see (optional; editable later with `releases notes`).
        #[arg(long, value_name = "FILE")]
        notes: Option<PathBuf>,
    },
    /// Pin a release so it is never pruned, or unpin it.
    Pin {
        /// The release's `rel_` id (see `ldx releases list`).
        rid: String,
        /// Unpin it instead.
        #[arg(long)]
        unpin: bool,
    },
    /// Set or clear the release notes of a published release (no new release needed).
    Notes {
        /// The version of a published release.
        version: String,
        /// Markdown file with the new notes.
        #[arg(
            long,
            value_name = "FILE",
            required_unless_present = "clear",
            conflicts_with = "clear"
        )]
        file: Option<PathBuf>,
        /// Remove the notes.
        #[arg(long)]
        clear: bool,
    },
    /// Delete a release that is not live on any channel and not pinned, or a version that isn't finished. Asks first;
    /// this can't be undone.
    Delete {
        /// The release's version, or its `rel_` id (other drafts and failed releases have no listed version).
        #[arg(value_name = "VERSION|REL_ID")]
        release: String,
        /// Don't ask for confirmation (needed when stdin isn't a terminal, as in CI).
        #[arg(long, short = 'y')]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ChannelsCmd {
    /// List the channels with their label, sequence number, whether each is private, and release.
    List,
    /// Point a channel at a release. A private release set on a public channel is published first, and ldx waits.
    Set {
        /// The channel to change.
        channel: String,
        /// The release's `rel_` id (see `ldx releases list`).
        release_id: String,
    },
}

#[derive(Subcommand)]
enum NewsCmd {
    /// Add a post. Players see it right away, without a question first.
    Add {
        /// The post's title, at most 100 characters.
        title: String,
        /// The web page the post opens.
        #[arg(long, value_name = "URL")]
        link: Option<String>,
        /// The post's picture: a PNG, JPEG, WebP or GIF file of at most 1 MB.
        #[arg(long, value_name = "FILE")]
        image: Option<PathBuf>,
        /// Prepare it for later: players don't see it until `ldx news show`.
        #[arg(long)]
        hidden: bool,
        /// Print the new post as JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Change a post. What isn't named stays as it is.
    #[command(group(clap::ArgGroup::new("change").required(true).multiple(true)))]
    Edit {
        /// The post's id (see `ldx news`).
        #[arg(value_name = "ID")]
        post: String,
        /// The new title, at most 100 characters.
        #[arg(long, group = "change")]
        title: Option<String>,
        /// The web page the post opens.
        #[arg(long, value_name = "URL", group = "change")]
        link: Option<String>,
        /// Take the link away.
        #[arg(long, conflicts_with = "link", group = "change")]
        no_link: bool,
        /// The new picture: a PNG, JPEG, WebP or GIF file of at most 1 MB.
        #[arg(long, value_name = "FILE", group = "change")]
        image: Option<PathBuf>,
        /// Take the picture away.
        #[arg(long, conflicts_with = "image", group = "change")]
        no_image: bool,
    },
    /// Take a post out of the launcher. It can be shown again.
    Hide {
        /// The post's id (see `ldx news`).
        #[arg(value_name = "ID")]
        post: String,
    },
    /// Show a hidden post to players.
    Show {
        /// The post's id (see `ldx news`).
        #[arg(value_name = "ID")]
        post: String,
    },
    /// Delete a post for good. Asks first.
    Delete {
        /// The post's id (see `ldx news`).
        #[arg(value_name = "ID")]
        post: String,
        /// Don't ask. Needed in a script.
        #[arg(short, long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum LauncherCmd {
    /// Upload a signed launcher build for one or more platforms and publish it.
    Push {
        /// The launcher's version. Players' launchers update only to a higher one.
        #[arg(long)]
        version: String,
        /// The launcher channel to publish on.
        #[arg(long)]
        channel: String,
        /// Release notes, as text.
        #[arg(long, default_value = "")]
        notes: String,
        /// An installer, as target=path (repeatable; one per target).
        #[arg(long = "file", value_parser = parse_pair)]
        files: Vec<(String, PathBuf)>,
        /// Its signature file, as target=path (repeatable; one for each --file).
        #[arg(long = "sig", value_parser = parse_pair)]
        sigs: Vec<(String, PathBuf)>,
    },
    /// Publish an earlier launcher release again under a higher version.
    Republish {
        /// The launcher release's id (see `ldx launcher list`).
        lrid: String,
        /// The new version, higher than the published one.
        #[arg(long)]
        version: String,
    },
    /// List the launcher releases as JSON.
    List,
    /// Check a build config against a template: values, images, the SDK range (exit 2 issues, 3 SDK).
    Check {
        /// The template folder (holds template.json).
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The build config: {template, values, system}.
        #[arg(long)]
        config: PathBuf,
        /// Print {"issues": [...]} on stdout instead of lines on stderr.
        #[arg(long)]
        json: bool,
    },
    /// Build the launcher installer: a template with a build config, or a plain SDK launcher project.
    /// Exit 2 invalid config, 3 SDK outside the template's range, 4 build failed.
    Build {
        /// The launcher project (holds src-tauri/, and template.json for a template).
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The build config {template, values, system} (template projects).
        #[arg(long)]
        config: Option<PathBuf>,
        /// Output folder for the installer and build.json (default: <DIR>/.ludix-build/out).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Launcher version (default: the project's tauri.conf.json version).
        #[arg(long)]
        version: Option<String>,
        /// Tauri updater key file (`tauri signer generate`): writes <installer>.sig. Its password comes from
        /// TAURI_SIGNING_PRIVATE_KEY_PASSWORD (unset: empty).
        #[arg(long)]
        updater_key: Option<PathBuf>,
        /// Rust target (Linux always cross-compiles to x86_64-pc-windows-msvc with cargo-xwin).
        #[arg(long)]
        target: Option<String>,
        /// Keep the staged copy after the build.
        #[arg(long)]
        keep_stage: bool,
        /// Only stage (and check) the template into this folder; build nothing.
        #[arg(long, value_name = "DIR")]
        stage_only: Option<PathBuf>,
    },
    /// Sign a file for the Tauri updater: writes <FILE>.sig (exit 4 on a wrong password or an invalid key).
    /// The key's password comes from TAURI_SIGNING_PRIVATE_KEY_PASSWORD (unset: empty).
    Sign {
        /// The file to sign (an installer).
        file: PathBuf,
        /// The Tauri key file.
        #[arg(
            long,
            required_unless_present = "key_stdin",
            conflicts_with = "key_stdin"
        )]
        key: Option<PathBuf>,
        /// Read the key's text from stdin instead.
        #[arg(long)]
        key_stdin: bool,
        /// Where to write the signature (default: <FILE>.sig).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Check a look's values against a template, without a build config's `system` (the server's save check).
    /// Exit 2 on issues.
    CheckValues {
        /// The template.json.
        #[arg(long)]
        template: PathBuf,
        /// The values: a JSON object, as in a build config's `values`.
        #[arg(long)]
        values: PathBuf,
        /// The folder image values are file names in.
        #[arg(long)]
        images: PathBuf,
        /// The launcher's games: a JSON array of {id, args?, registryKey?, launchVars?} (a look's games). A perGame
        /// value must then have exactly these ids, and each game's fixed args, channel values, registry key and
        /// settings targets are checked.
        #[arg(long)]
        games: Option<PathBuf>,
        /// Print {"issues": [...]} on stdout instead of lines on stderr.
        #[arg(long)]
        json: bool,
    },
    /// Check a template's template.json on its own (exit 2 on issues).
    CheckTemplate {
        /// The template folder (holds template.json).
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Check this file instead of <DIR>/template.json (a release snapshot, say).
        #[arg(long, conflicts_with = "dir")]
        file: Option<PathBuf>,
        /// Print {"issues": [...]} on stdout instead of lines on stderr.
        #[arg(long)]
        json: bool,
    },
}

/// The text a failed command's error shows in the live view.
fn error_text(e: &anyhow::Error) -> String {
    match e.downcast_ref::<Refused>() {
        Some(r) => r.to_string(),
        None => format!("{e:#}"),
    }
}

/// Ends `session` with `r`'s outcome and hands `r` back.
fn finished<T>(session: &Session, r: Result<T>) -> Result<T> {
    session.finish(r.as_ref().err().map(error_text).as_deref());
    r
}

/// With a token for the project (the one `push` and `channels` use), a private channel is read with it; without one
/// (a tokenless reference client), the project alone and the public CDN, as before.
fn remote_args(project: Option<&str>, o: RemoteOpts) -> Result<RemoteArgs> {
    let (project, token) = match current_credentials(project) {
        Ok(c) => (c.project, Some(c.token)),
        Err(_) => (current_project(project)?, None),
    };
    Ok(RemoteArgs {
        project,
        public_key: o.public_key,
        channel: o.channel,
        token,
        system: o.system,
    })
}

/// Revokes tokens a new login replaced, so re-logging in leaves no live tokens behind. Best effort.
async fn revoke_replaced(tokens: Vec<String>) {
    for t in tokens {
        if let Err(e) = revoke_token(&t).await {
            eprintln!(
                "{} could not revoke a replaced token: {e:#}",
                paint_err(Kind::Note, "warning:")
            );
        }
    }
}

/// The token on standard input: its first line, trimmed.
fn read_token_stdin() -> Result<String> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("cannot read the token from standard input")?;
    let token = line.trim();
    if token.is_empty() {
        bail!("no token on standard input");
    }
    Ok(token.to_string())
}

async fn login(token: Option<String>, use_device_code: bool) -> Result<()> {
    let granted = match token {
        Some(token) => {
            let info = token_info(&token).await?;
            vec![Granted {
                project_id: info.project_id,
                project_name: info.project_name,
                token,
            }]
        }
        None if use_device_code => login::device_login(CONSOLE_URL, &login::host()).await?,
        None => login::browser_login(CONSOLE_URL, &login::host()).await?,
    };
    let path = credentials_path()?;
    let mut store = Store::load(&path)?;
    for g in &granted {
        println!(
            "{}",
            paint(
                Kind::Ok,
                &format!("logged in to {} ({})", g.project_name, g.project_id)
            )
        );
    }
    let replaced = store.add(granted);
    store.save(&path)?;
    if let Some(d) = &store.default {
        println!("default: {} ({d})", store.projects[d].name);
    }
    println!("credentials saved to {}", path.display());
    revoke_replaced(replaced).await;
    Ok(())
}

fn stored(store: &Store, sel: &str) -> Result<String> {
    store
        .find(sel)?
        .map(str::to_string)
        .ok_or_else(|| anyhow!("not logged in to {sel:?}; see `ldx projects`"))
}

async fn logout(project: Option<String>) -> Result<()> {
    let path = credentials_path()?;
    let mut store = Store::load(&path)?;
    let ids: Vec<String> = match project {
        Some(sel) => vec![stored(&store, &sel)?],
        None => store.projects.keys().cloned().collect(),
    };
    if ids.is_empty() {
        println!("not logged in to any game");
        return Ok(());
    }
    let mut failed = 0;
    for id in ids {
        let token = store.projects[&id].token.clone();
        match revoke_token(&token).await {
            Ok(r) => {
                let p = store.remove(&id).expect("stored");
                store.save(&path)?;
                let note = if r == Revoked::AlreadyInvalid {
                    " (token was already revoked)"
                } else {
                    ""
                };
                println!(
                    "{}",
                    paint(Kind::Ok, &format!("logged out of {} ({id}){note}", p.name))
                );
            }
            Err(e) => {
                failed += 1;
                eprintln!(
                    "{}",
                    paint_err(Kind::Bad, &format!("could not log out of {id}: {e:#}"))
                );
            }
        }
    }
    if failed > 0 {
        bail!("{failed} game(s) are still logged in; run ldx logout again");
    }
    Ok(())
}

/// The published release with `version`. The server lists only published ones today; ldx checks too, so a draft or a
/// failed release is never picked by its version.
fn published(releases: Vec<ReleaseInfo>, version: &str) -> Option<ReleaseInfo> {
    releases
        .into_iter()
        .find(|r| r.version == version && r.status == "published")
}

/// The remembered entry for the current folder, its own or from a folder above it, and the folder it belongs to.
fn remembered() -> Result<Option<(String, Entry)>> {
    let folders = Folders::load(&folders_path()?)?;
    let here = key_of(&std::env::current_dir()?)?;
    Ok((folders.nearest(&here)).map(|(folder, e)| (folder.to_string(), e.clone())))
}

/// The game for a command that uses the folder's entry: `--project`, then `LUDIX_PROJECT`, then the folder's game, then
/// the default.
fn game_here(flag: Option<&str>, entry: Option<&Entry>) -> Result<Game> {
    let selected = named_project(flag).or_else(|| entry.map(|e| e.project.clone()));
    let c = current_credentials(selected.as_deref())?;
    let store = Store::load(&credentials_path()?)?;
    let by_default = current_credentials(None).is_ok_and(|d| d.project == c.project);
    Ok(Game {
        api: Api::new(&c.project, &c.token),
        name: (store.projects.get(&c.project))
            .map_or_else(|| c.project.clone(), |p| p.name.clone()),
        flag: match by_default {
            true => String::new(),
            false => format!(" --project {}", c.project),
        },
        id: c.project,
        token: c.token,
    })
}

/// The game for a command that exists for people and scripts: only a person's uses what the folder remembers.
fn game_now(flag: Option<&str>) -> Result<Game> {
    let entry = match is_person() {
        true => remembered()?.map(|(_, e)| e),
        false => None,
    };
    game_here(flag, entry.as_ref())
}

/// Before any request: `command` always asks, so with nobody to ask it needs `--yes`.
fn must_ask(yes: bool, command: &str) -> Result<()> {
    if !yes && !is_person() {
        bail!("ldx can't ask here. Pass --yes to {command} without asking");
    }
    Ok(())
}

/// `ldx status`.
async fn status_cmd(project: Option<&str>, named: Option<status::Build>) -> Result<()> {
    let found = remembered()?;
    let game = game_here(project, found.as_ref().map(|(_, e)| e))?;
    // `--project` or `LUDIX_PROJECT` names another game: the channel isn't that game's.
    let found = found.filter(|(_, e)| e.project == game.id);
    let build = match (named, &found) {
        (Some(b), _) => Some(b),
        (None, Some((folder, Entry { sent: Some(s), .. }))) => {
            let here = key_of(&std::env::current_dir()?)?;
            (s.input(folder, &here)).map(|(input, config)| status::Build { input, config })
        }
        _ => None,
    };
    let entry = found.as_ref().map(|(_, e)| e);
    let ep = Endpoints::built_in();
    let cache = hashes::cache_dir();
    if build.is_none() || entry.is_none() {
        return status::status(&ep, &game, entry, build, cache, &Stdio).await;
    }
    let session = Session::start("ldx status", &status::STEPS, 3);
    let r = status::status(&ep, &game, entry, build, cache, session.as_ref()).await;
    finished(&session, r)
}

/// `ldx push`. Only a person's push that names no channel uses the one this folder remembers.
async fn push_cmd(
    project: Option<&str>,
    mut args: PushArgs,
    no_channel: bool,
    yes: bool,
) -> Result<()> {
    let plain = args.channel.is_none() && !args.private && !args.part && !no_channel;
    if is_person() {
        let found = if plain {
            remembered()?
        } else {
            remembered().unwrap_or_default()
        };
        if let Some((folder, entry)) = found {
            let game = game_here(project, plain.then_some(&entry))?;
            if plain && game.id == entry.project {
                let ask = |question: &str| confirm(question);
                let plan = Plan {
                    channel: &entry.channel,
                    version: &args.version,
                    input: &args.input,
                    yes,
                };
                let Some(agreed) = plain_push::agree(&game, plan, &ask, &Stdio).await? else {
                    println!("Nothing was pushed.");
                    return Err(ExitWith(1).into());
                };
                args.channel = Some(entry.channel);
                let (input, config) = (args.input.clone(), args.config.clone());
                let session = start_push(&args);
                let r = push_agreed(&game.api, args, &agreed, VERIFY_WAIT, session.as_ref()).await;
                finished(&session, r)?;
                let file = folders_path()?;
                if let Err(e) = remember_sent(&file, &folder, &game.id, &input, config.as_deref()) {
                    eprintln!(
                        "{} ldx status won't know this build: {e:#}",
                        paint_err(Kind::Note, "warning:")
                    );
                }
                return Ok(());
            }
            if game.id != entry.project {
                let store = Store::load(&credentials_path()?)?;
                let name = (store.projects.get(&entry.project))
                    .map_or(entry.project.as_str(), |p| p.name.as_str());
                let why = match game.flag.is_empty() {
                    true => " (your default game)",
                    false => "",
                };
                eprintln!(
                    "{} this folder is set to {name}, but this push goes to {}{why}",
                    paint_err(Kind::Note, "note:"),
                    game.name
                );
            }
        }
    } else if plain {
        // A script. What its folder remembers, or whether that can be read, changes nothing but this line.
        if let Ok(Some((_, e))) = remembered() {
            if current_credentials(project).is_ok_and(|c| c.project == e.project) {
                eprintln!(
                    "{} this folder's channel {} is not used in a script. To push to it: --channel {}",
                    paint_err(Kind::Note, "note:"),
                    e.channel,
                    e.channel
                );
            }
        }
    }
    let c = current_credentials(project)?;
    let session = start_push(&args);
    let r = push(&Api::new(&c.project, &c.token), args, session.as_ref()).await;
    finished(&session, r)
}

fn start_push(args: &PushArgs) -> std::sync::Arc<Session> {
    let steps = match args.part {
        true => &ludix_cli::push::PART_STEPS,
        false => &ludix_cli::push::STEPS,
    };
    Session::start(&format!("ldx push {}", args.version), steps, 3)
}

struct DiffOpts {
    targets: Vec<String>,
    systems: SystemInputs,
    common: Option<PathBuf>,
    channel: Option<String>,
    config: Option<PathBuf>,
    public_key: Option<String>,
    rehash: bool,
    json: bool,
}

/// `ldx diff`: prints the comparison and says whether anything differs.
async fn diff_cmd(project: Option<&str>, o: DiffOpts) -> Result<bool> {
    let target = match o.targets.is_empty() {
        true => diff::Target::Builds(o.systems.with(o.common)),
        false => diff::target(&o.targets)?,
    };
    if matches!(target, diff::Target::Releases { .. })
        && (o.channel.is_some() || o.config.is_some())
    {
        bail!("--channel and --config are for a folder or zip; two versions compare those two releases");
    }
    let (project, token) = match current_credentials(project) {
        Ok(c) => (c.project, Some(c.token)),
        Err(_) => (current_project(project)?, None),
    };
    let args = diff::DiffArgs {
        project,
        token,
        public_key: o.public_key,
        channel: o.channel.unwrap_or_else(|| "live".to_string()),
        config: o.config,
        json: o.json,
        verbose: ui::settings().verbose,
        rehash: o.rehash,
        hash_cache: hashes::cache_dir(),
    };
    let (header, steps): (String, &[&str]) = match &target {
        diff::Target::Folder(_) | diff::Target::Builds(_) => {
            (format!("ldx diff {}", args.channel), &diff::STEPS)
        }
        diff::Target::Releases { old, new } => {
            (format!("ldx diff {old} {new}"), &[diff::STEP_RELEASES])
        }
    };
    let session = Session::start(&header, steps, 3);
    let r = diff::run_diff(&args, &target, session.as_ref()).await;
    Ok(finished(&session, r)?.differs())
}

/// `ldx news`.
async fn news_cmd(project: Option<&str>, cmd: Option<NewsCmd>, json: bool) -> Result<()> {
    if json && !matches!(cmd, None | Some(NewsCmd::Add { .. })) {
        bail!("--json is for the list and for ldx news add");
    }
    if let Some(NewsCmd::Delete { yes, .. }) = &cmd {
        must_ask(*yes, "delete")?;
    }
    let game = game_now(project)?;
    match cmd {
        None => news::list(&game, json, &Stdio).await,
        Some(NewsCmd::Add {
            title,
            link,
            image,
            hidden,
            json: also,
        }) => {
            let fields = news::Fields {
                title: Some(&title),
                link: link.as_deref().map(Some),
                image: image.as_deref().map(Some),
            };
            news::add(&game, fields, hidden, json || also, &Stdio).await
        }
        Some(NewsCmd::Edit {
            post,
            title,
            link,
            no_link,
            image,
            no_image,
        }) => {
            let fields = news::Fields {
                title: title.as_deref(),
                link: (link.is_some() || no_link).then_some(link.as_deref()),
                image: (image.is_some() || no_image).then_some(image.as_deref()),
            };
            news::edit(&game, &post, fields, &Stdio).await
        }
        Some(NewsCmd::Hide { post }) => news::set_hidden(&game, &post, true, &Stdio).await,
        Some(NewsCmd::Show { post }) => news::set_hidden(&game, &post, false, &Stdio).await,
        Some(NewsCmd::Delete { post, yes }) => {
            let ask = |question: &str| confirm(question);
            if !news::delete(&game, &post, yes, &ask, &Stdio).await? {
                println!("Nothing was deleted.");
                return Err(ExitWith(1).into());
            }
            Ok(())
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    let project = cli.project.as_deref();
    let api = || -> Result<Api> {
        let c = current_credentials(project)?;
        Ok(Api::new(&c.project, &c.token))
    };
    match cli.command {
        Cmd::Login {
            token,
            token_stdin,
            use_device_code,
        } => {
            let token = if token_stdin {
                Some(read_token_stdin()?)
            } else {
                token
            };
            login(token, use_device_code).await?
        }
        Cmd::Projects => {
            let store = Store::load(&credentials_path()?)?;
            if store.projects.is_empty() {
                println!("not logged in to any game; run ldx login");
            }
            for (id, p) in &store.projects {
                let mark = if store.default.as_deref() == Some(id.as_str()) {
                    "*"
                } else {
                    " "
                };
                println!(
                    "{} {}  {}",
                    paint(Kind::Ok, mark),
                    p.name,
                    paint(Kind::Dim, id)
                );
            }
        }
        Cmd::Use { project } => {
            let path = credentials_path()?;
            let mut store = Store::load(&path)?;
            let id = stored(&store, &project)?;
            store.default = Some(id.clone());
            store.save(&path)?;
            println!("default: {} ({id})", store.projects[&id].name);
        }
        Cmd::Logout { project } => logout(project).await?,
        Cmd::Switch { channel, none: _ } => {
            let (here, file) = (std::env::current_dir()?, folders_path()?);
            match channel {
                Some(channel) => {
                    let game = game_here(project, remembered()?.as_ref().map(|(_, e)| e))?;
                    let home = dirs::home_dir();
                    switch::switch(&game, &channel, &here, home.as_deref(), &file, &Stdio).await?
                }
                None => switch::forget(&here, &file, &Stdio)?,
            }
        }
        Cmd::Status {
            input,
            systems,
            common,
            config,
        } => {
            let input = match input {
                Some(path) => Some(Input::Plain(path)),
                None => Some(systems.with(common))
                    .filter(|i| !matches!(i, Input::Systems { builds, .. } if builds.is_empty())),
            };
            if input.is_none() && config.is_some() {
                bail!("--config is for a build named here: ldx status ./Game --config ludix.toml");
            }
            let build = input.map(|input| status::Build { input, config });
            status_cmd(project, build).await?
        }
        Cmd::Push {
            input,
            systems,
            common,
            part,
            version,
            channel,
            no_channel,
            yes,
            private,
            config,
            notes,
        } => {
            let args = PushArgs {
                input: match input {
                    Some(path) => Input::Plain(path),
                    None => systems.with(common),
                },
                version,
                channel,
                private,
                part,
                config,
                notes,
                hash_cache: hashes::cache_dir(),
            };
            push_cmd(project, args, no_channel, yes).await?
        }
        Cmd::Promote { from, to, yes } => {
            must_ask(yes, "promote")?;
            let game = game_now(project)?;
            let (from, to) = (from.as_str(), to.as_str());
            let p = Promote { from, to, yes };
            let ask = |question: &str| confirm(question);
            if promote(&game, p, &ask, VERIFY_WAIT, &Stdio).await? == promote::Outcome::Declined {
                println!("Nothing was promoted.");
                return Err(ExitWith(1).into());
            }
        }
        Cmd::Patch {
            channel,
            files,
            version,
            systems,
            common,
            notes,
            yes,
        } => {
            must_ask(yes, "patch")?;
            let game = game_now(project)?;
            let Input::Systems { builds, common } = systems.with(common) else {
                unreachable!("SystemInputs gives systems")
            };
            let args = PatchArgs {
                channel,
                version,
                files,
                builds,
                common,
                here: std::env::current_dir()?,
                notes,
            };
            let ready = patch::prepare(&Endpoints::built_in(), &game, &args).await?;
            let Some(ready) = ready else {
                println!(
                    "Nothing to patch. The files are the same as on {}.",
                    args.channel
                );
                return Ok(());
            };
            let lines = ready.lines.join("\n");
            if yes {
                println!("{lines}");
            } else if !confirm(&format!("{lines}\n{}", ready.question))? {
                println!("Nothing was published.");
                return Err(ExitWith(1).into());
            }
            let title = format!("ldx patch {}", args.version);
            let session = Session::start(&title, &patch::STEPS, 3);
            let r = patch::send(&game, ready, VERIFY_WAIT, session.as_ref()).await;
            finished(&session, r)?
        }
        Cmd::News { cmd, json } => news_cmd(project, cmd, json).await?,
        Cmd::Releases { cmd } => match cmd {
            ReleasesCmd::Finish {
                version,
                require,
                channel,
                private,
                notes,
            } => {
                let api = api()?;
                let title = format!("ldx releases finish {version}");
                let session = Session::start(&title, &finish::STEPS, 1);
                let args = FinishArgs {
                    version,
                    require,
                    channel,
                    private,
                    notes,
                };
                let r = finish::finish(&api, args, VERIFY_WAIT, session.as_ref()).await;
                finished(&session, r)?
            }
            ReleasesCmd::List => {
                for v in api()?.list_open().await? {
                    println!("{}", finish::open_line(&v));
                }
                for r in api()?.list_releases().await? {
                    let status = match r.status.as_str() {
                        "published" => paint(Kind::Ok, &r.status),
                        "failed" => paint(Kind::Bad, &r.status),
                        _ => paint(Kind::Note, &r.status),
                    };
                    println!(
                        "{}  {}  {}{}{}  {}",
                        r.release_id,
                        r.version,
                        status,
                        if r.pinned { "  pinned" } else { "" },
                        if r.has_notes { "  notes" } else { "" },
                        r.published_at.or(r.created_at).unwrap_or_default()
                    );
                }
            }
            ReleasesCmd::Pin { rid, unpin } => {
                api()?.pin(&rid, !unpin).await?;
                let done = format!("{} {}", if unpin { "unpinned" } else { "pinned" }, rid);
                println!("{}", paint(Kind::Ok, &done));
            }
            ReleasesCmd::Notes {
                version,
                file,
                clear,
            } => {
                let text = match (&file, clear) {
                    (Some(f), false) => Some(read_notes(f)?),
                    _ => None,
                };
                let api = api()?;
                let rel = published(api.list_releases().await?, &version)
                    .ok_or_else(|| anyhow!("no published release with version {version}"))?;
                let set = api.set_notes(&rel.release_id, text.as_deref()).await?;
                if set.notes.is_some() {
                    println!("{}", paint(Kind::Ok, &format!("notes set on {version}")));
                } else {
                    println!(
                        "{}",
                        paint(Kind::Ok, &format!("notes cleared on {version}"))
                    );
                }
                if !set.published {
                    eprintln!(
                        "{} the notes are saved, but the launchers' copy could not be updated; run the command again",
                        paint_err(Kind::Note, "warning:")
                    );
                }
            }
            ReleasesCmd::Delete { release, yes } => {
                // Before any request: with nobody to ask, fail at once rather than after resolving the release.
                if !yes && !std::io::stdin().is_terminal() {
                    bail!("ldx can't ask for confirmation here (stdin is not a terminal); pass --yes to delete without asking");
                }
                let api = api()?;
                let (rid, label) = if release.starts_with("rel_") {
                    (release.clone(), release.clone())
                } else {
                    let rid = match published(api.list_releases().await?, &release) {
                        Some(rel) => rel.release_id,
                        None => (api.list_open().await?.into_iter())
                            .find(|v| v.version == release)
                            .ok_or_else(|| {
                                anyhow!("no published or unfinished release with version {release} (delete another draft or a failed release by its rel_ id)")
                            })?
                            .release_id,
                    };
                    let label = format!("{release} ({rid})");
                    (rid, label)
                };
                if !yes
                    && !confirm(&format!(
                        "Delete release {label}? This can't be undone. [y/N] "
                    ))?
                {
                    bail!("nothing deleted");
                }
                api.delete_release(&rid).await?;
                println!("{}", paint(Kind::Ok, &format!("deleted {label}")));
            }
        },
        Cmd::Channels { cmd } => match cmd {
            ChannelsCmd::List => {
                for c in api()?.list_channels().await? {
                    println!("{}", channel_line(&c));
                }
            }
            ChannelsCmd::Set {
                channel,
                release_id,
            } => {
                let api = api()?;
                let intel = serves_intel_macs(&api, &channel).await;
                let r =
                    set_channel_and_wait(&api, &channel, &release_id, VERIFY_WAIT, &Stdio).await?;
                let set = format!("channel {} -> {} (seq {})", r.channel, r.release_id, r.seq);
                println!("{}", paint(Kind::Ok, &set));
                say_who_stays(&api, &r, intel, &Stdio).await;
            }
        },
        Cmd::Rollback { channel, to } => {
            let api = api()?;
            let rel = published(api.list_releases().await?, &to)
                .ok_or_else(|| anyhow!("no published release with version {to}"))?;
            let intel = serves_intel_macs(&api, &channel).await;
            let r =
                set_channel_and_wait(&api, &channel, &rel.release_id, VERIFY_WAIT, &Stdio).await?;
            let back = format!(
                "channel {} rolled back to {} ({}), seq {}",
                r.channel, to, r.release_id, r.seq
            );
            println!("{}", paint(Kind::Ok, &back));
            say_who_stays(&api, &r, intel, &Stdio).await;
        }
        Cmd::Sync {
            dir,
            remote,
            repair,
        } => {
            let remote = remote_args(project, remote)?;
            let session = Session::start(&format!("ldx sync {}", remote.channel), &[STEP_CHECK], 3);
            let r = run_sync(&remote, &dir, repair).await;
            finished(&session, r)?;
        }
        Cmd::Verify { dir, remote } => {
            let remote = remote_args(project, remote)?;
            let session =
                Session::start(&format!("ldx verify {}", remote.channel), &[STEP_VERIFY], 3);
            let r = run_verify(&remote, &dir).await;
            let bad = finished(&session, r)?;
            if bad > 0 {
                bail!("verification failed");
            }
        }
        Cmd::Diff {
            targets,
            systems,
            common,
            channel,
            config,
            public_key,
            rehash,
            exit_code,
            json,
        } => {
            let opts = DiffOpts {
                targets,
                systems,
                common,
                channel,
                config,
                public_key,
                rehash,
                json,
            };
            match diff_cmd(project, opts).await {
                Ok(differs) if exit_code && differs => return Err(ExitWith(1).into()),
                Ok(_) => {}
                // With --exit-code, 1 means "differs", so a failure is 2.
                Err(e) if exit_code => {
                    if !ui::error_shown() {
                        eprintln!("{} {}", paint_err(Kind::Bad, "error:"), error_text(&e));
                    }
                    return Err(ExitWith(2).into());
                }
                Err(e) => return Err(e),
            }
        }
        Cmd::Upgrade => {
            let opts = ludix_cli::upgrade::Options::for_this_build()?;
            let session = Session::start("ldx upgrade", &ludix_cli::upgrade::STEPS, 3);
            let out = ui::out();
            let r = ludix_cli::upgrade::upgrade(&opts, out.as_ref()).await;
            // Held by the live view and printed when it ends, like the other commands' results.
            if let Ok(outcome) = &r {
                out.result(&upgrade_result(outcome));
            }
            finished(&session, r)?;
        }
        Cmd::Launcher { cmd } => match cmd {
            LauncherCmd::Push {
                version,
                channel,
                notes,
                files,
                sigs,
            } => {
                let api = api()?;
                let session =
                    Session::start(&format!("ldx launcher push {version}"), &launcher::STEPS, 3);
                let args = LauncherPush {
                    version,
                    channel,
                    notes,
                    files,
                    sigs,
                };
                let r = launcher::push(&api, args).await;
                finished(&session, r)?
            }
            LauncherCmd::Republish { lrid, version } => {
                launcher::republish(&api()?, &lrid, &version).await?
            }
            LauncherCmd::List => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&api()?.launcher_list().await?)?
                )
            }
            LauncherCmd::Build {
                dir,
                config,
                out,
                version,
                updater_key,
                target,
                keep_stage,
                stage_only,
            } => launcher_check::build(BuildArgs {
                dir,
                config,
                out,
                version,
                updater_key,
                target,
                keep_stage,
                stage_only,
            })?,
            LauncherCmd::Sign {
                file,
                key,
                key_stdin: _, // clap: exactly one of --key, --key-stdin
                out,
            } => launcher_check::sign(&file, key.as_deref(), out.as_deref())?,
            LauncherCmd::Check { dir, config, json } => launcher_check::check(&dir, &config, json)?,
            LauncherCmd::CheckTemplate { dir, file, json } => {
                let path = file.unwrap_or_else(|| dir.join("template.json"));
                launcher_check::check_template_file(&path, json)?
            }
            LauncherCmd::CheckValues {
                template,
                values,
                images,
                games,
                json,
            } => launcher_check::check_values(&template, &values, &images, games.as_deref(), json)?,
        },
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    ui::init(Settings::detect(cli.progress, cli.verbose));
    // Windows: the copy an earlier `ldx upgrade` moved aside (it was running then) is deleted now.
    if cfg!(windows) {
        if let Ok(exe) = std::env::current_exe() {
            ludix_cli::upgrade::clean_old_copies(&exe);
        }
    }
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.downcast_ref::<ExitWith>().is_some() => {
            ExitCode::from(e.downcast_ref::<ExitWith>().unwrap().0)
        }
        // The live view showed it under the step that failed.
        Err(_) if ui::error_shown() => ExitCode::from(1),
        // The server's sentence for the user (409, 426, a promotion's publish_error): printed as it is.
        Err(e) if e.downcast_ref::<Refused>().is_some() => {
            eprintln!("{}", e.downcast_ref::<Refused>().unwrap());
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("{} {e:#}", paint_err(Kind::Bad, "error:"));
            ExitCode::from(1)
        }
    }
}

fn upgrade_result(o: &ludix_cli::upgrade::Outcome) -> String {
    use ludix_cli::upgrade::Outcome;
    match o {
        Outcome::Current { version } => paint(Kind::Ok, &format!("ldx {version} is the newest version")),
        Outcome::Ahead { here, newest } => format!(
            "ldx {here} is newer than the newest release ({newest}); nothing changed (ldx never downgrades itself)"
        ),
        Outcome::NotForMacYet { here, newest } => format!(
            "ldx {newest} isn't available for Mac yet; nothing changed (you have {here})"
        ),
        Outcome::Upgraded { from, to } => paint(Kind::Ok, &format!("ldx upgraded from {from} to {to}")),
    }
}

/// Asks a yes/no question on the terminal (the caller checks there is one); anything but y/yes is no.
fn confirm(question: &str) -> Result<bool> {
    eprint!("{question}");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(is_yes(&answer))
}

fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// The docs' command pages are made from `--help`: a command or option without a text is a gap there.
    #[test]
    fn every_visible_command_and_option_has_help() {
        fn check(c: &clap::Command, path: &str, missing: &mut Vec<String>) {
            for a in c.get_arguments().filter(|a| !a.is_hide_set()) {
                if a.get_help().is_none_or(|h| h.to_string().trim().is_empty()) {
                    missing.push(format!("{path}: {a}"));
                }
            }
            for s in c.get_subcommands().filter(|s| !s.is_hide_set()) {
                let path = format!("{path} {}", s.get_name());
                if s.get_about()
                    .is_none_or(|h| h.to_string().trim().is_empty())
                {
                    missing.push(path.clone());
                }
                check(s, &path, missing);
            }
        }
        let mut missing = Vec::new();
        let mut ldx = Cli::command();
        ldx.build();
        check(&ldx, "ldx", &mut missing);
        assert!(missing.is_empty(), "no help text: {missing:#?}");
    }

    #[test]
    fn only_a_published_release_is_found_by_version() {
        let list = || -> Vec<ReleaseInfo> {
            serde_json::from_value(serde_json::json!([
                {"release_id": "rel_draft", "version": "1.0.0", "status": "draft"},
                {"release_id": "rel_failed", "version": "1.0.0", "status": "failed"},
                {"release_id": "rel_good", "version": "1.0.0", "status": "published"},
                {"release_id": "rel_other", "version": "2.0.0", "status": "failed"},
            ]))
            .unwrap()
        };
        assert_eq!(published(list(), "1.0.0").unwrap().release_id, "rel_good");
        assert!(published(list(), "2.0.0").is_none());
    }

    #[test]
    fn only_y_or_yes_confirms() {
        for yes in ["y", "Y", "yes", "YES", " yes\r\n"] {
            assert!(is_yes(yes), "{yes:?}");
        }
        for no in ["", "\n", "n", "no", "ye", "yes please", "1"] {
            assert!(!is_yes(no), "{no:?}");
        }
    }

    #[test]
    fn releases_delete_parses_version_id_and_yes() {
        let cli = Cli::try_parse_from(["ldx", "releases", "delete", "1.2.0", "--yes"]).unwrap();
        match cli.command {
            Cmd::Releases {
                cmd: ReleasesCmd::Delete { release, yes },
            } => assert_eq!((release.as_str(), yes), ("1.2.0", true)),
            _ => panic!("parsed as another command"),
        }
        let cli = Cli::try_parse_from(["ldx", "releases", "delete", "rel_abc", "-y"]).unwrap();
        assert!(matches!(
            cli.command,
            Cmd::Releases {
                cmd: ReleasesCmd::Delete { yes: true, .. }
            }
        ));
        assert!(Cli::try_parse_from(["ldx", "releases", "delete"]).is_err());
    }
}
