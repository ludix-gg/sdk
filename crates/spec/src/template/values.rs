//! A customer's `values` against a template's options, and `resolve`: the whole check of a build config.

use super::blocks::{blocks_problems, built_size, BlocksContext, Problems};
use super::custom::{
    check_palette_value, check_sections_value, check_widgets_value, pointer_token,
};
use super::games::check_games;
use super::image::check_image;
use super::issue::{Issue, Source};
use super::languages::languages_problems;
use super::launcher_text::launcher_text_problems;
use super::name::{is_reserved_name, sanitise_product_name};
use super::rules::{
    arr, check_gradient, check_launch_options, check_list_entry, is_color, is_http_url, s,
};
use super::{check_config_shape, check_template, schema};
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The text option whose value names the launcher (the product name).
pub const SERVER_NAME_KEY: &str = "serverName";
/// Most launch options a value may hold.
pub const MAX_LAUNCH_OPTIONS: usize = 10;
/// Most games a `perGame` value may hold when the launcher's game ids are not known.
pub const MAX_GAMES: usize = 20;
/// The key a per-game option always has; image paths of a game are keyed `games/<id>/<key>`.
pub const PER_GAME_KEY: &str = "games";

static GAME_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9-]{0,31}\z").unwrap());

/// A build config that passed every check: values with defaults applied, image files resolved.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub template: Value,
    pub values: Value,
    pub system: Value,
    pub product_name: String,
    /// The config file, absolute (a template's `generate.mjs` reads it, and its images, again).
    pub config_path: PathBuf,
    /// Image values by key (`logo`, `games/<id>/background`), as absolute paths.
    pub image_paths: BTreeMap<String, PathBuf>,
}

struct Ctx<'a> {
    out: &'a mut Vec<Issue>,
    dir: &'a Path,
    image_paths: BTreeMap<String, PathBuf>,
}

impl Ctx<'_> {
    fn issue(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.out.push(Issue::new(Source::Config, path, message));
    }

    /// `values` against `options`; returns them with defaults applied.
    fn entry(
        &mut self,
        options: &[Value],
        values: &Map<String, Value>,
        base: &str,
        prefix: &str,
        ids: Option<&[&str]>,
    ) -> Value {
        let by_key: BTreeMap<&str, &Value> = options.iter().map(|o| (s(o, "key"), o)).collect();
        for key in values.keys() {
            if !by_key.contains_key(key.as_str()) {
                self.issue(format!("{base}/{key}"), "unknown option");
            }
        }
        let mut resolved = Map::new();
        for (&key, &opt) in &by_key {
            let p = format!("{base}/{key}");
            let t = s(opt, "type");
            let Some(v) = values.get(key) else {
                if let Some(d) = opt.get("default") {
                    resolved.insert(key.into(), d.clone()); // the template's own defaults are checked by check_template
                } else if t == "perGame" {
                    self.issue(p, "an entry per game is required");
                } else if t == "blocks" {
                    self.issue(p, "required value missing");
                } else if opt
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    self.issue(p, "required value missing");
                }
                continue;
            };
            resolved.insert(key.into(), v.clone());
            match t {
                "text" => {
                    let max = opt["maxLength"].as_u64().unwrap_or(0) as usize;
                    match v.as_str() {
                        Some(text) if text.chars().count() <= max => {
                            if opt
                                .get("required")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                                && text.trim().is_empty()
                            {
                                self.issue(p, "required value is empty");
                            }
                        }
                        _ => self.issue(p, format!("must be a string of at most {max} characters")),
                    }
                }
                "color" if !is_color(v) => self.issue(p, "must be a #rrggbb colour"),
                "gradient" => check_gradient(self.out, Source::Config, &p, v),
                "launcherText" => {
                    let any = options.iter().any(|o| s(o, "type") == "languages");
                    for (lp, message) in launcher_text_problems(v, &p, any) {
                        self.issue(lp, message);
                    }
                }
                "languages" => {
                    for (lp, message) in languages_problems(v, &p) {
                        self.issue(lp, message);
                    }
                }
                "blocks" => self.blocks(options, values, v, &p, &format!("{prefix}{key}"), ids),
                "url" if !is_http_url(v) => self.issue(p, "must be an http or https URL"),
                "bool" if !v.is_boolean() => self.issue(p, "must be a boolean"),
                "select" => {
                    if !arr(opt, "choices").iter().any(|c| c.get("id") == Some(v)) {
                        self.issue(p, "must be one of the choices");
                    }
                }
                "theme" | "font" | "position" => {
                    let list = match t {
                        "theme" => "modes",
                        "font" => "fonts",
                        _ => "positions",
                    };
                    if !arr(opt, list).contains(v) {
                        self.issue(p, "must be one of the choices");
                    }
                }
                "palette" => check_palette_value(self.out, &p, opt, v),
                "sections" => check_sections_value(self.out, &p, opt, v),
                "widgets" => check_widgets_value(self.out, &p, opt, v),
                "image" | "icon" | "media" => {
                    if let Some(full) = check_image(self.out, &p, opt, v, self.dir) {
                        self.image_paths.insert(format!("{prefix}{key}"), full);
                    }
                }
                "list" => match v.as_array() {
                    None => self.issue(p, "must be a list"),
                    Some(list) => {
                        let max = opt["maxItems"].as_u64().unwrap_or(0) as usize;
                        if list.len() > max {
                            self.issue(p.clone(), format!("at most {max} entries allowed"));
                        }
                        for (j, e) in list.iter().enumerate() {
                            check_list_entry(
                                self.out,
                                Source::Config,
                                &format!("{p}/{j}"),
                                e,
                                arr(opt, "item"),
                            );
                        }
                    }
                },
                "launchOptions" => match v.as_array() {
                    None => self.issue(p, "must be a list"),
                    Some(list) => {
                        if list.len() > MAX_LAUNCH_OPTIONS {
                            self.issue(
                                p.clone(),
                                format!("at most {MAX_LAUNCH_OPTIONS} launch options allowed"),
                            );
                        }
                        let mut good = BTreeSet::new();
                        for (j, e) in list.iter().enumerate() {
                            let errs = schema::issues(
                                &schema::LAUNCH_OPTION,
                                e,
                                Source::Config,
                                &format!("{p}/{j}"),
                            );
                            if errs.is_empty() {
                                good.insert(j);
                            }
                            self.out.extend(errs);
                        }
                        check_launch_options(self.out, Source::Config, &p, list, Some(&good));
                    }
                },
                "perGame" => {
                    let r = self.per_game(opt, v, &p, ids);
                    resolved.insert(key.into(), r);
                }
                _ => {}
            }
        }
        Value::Object(resolved)
    }

    /// A `blocks` value, its pictures as `<key>/<block>/<setting>` in `image_paths`.
    fn blocks(
        &mut self,
        options: &[Value],
        values: &Map<String, Value>,
        v: &Value,
        p: &str,
        key: &str,
        ids: Option<&[&str]>,
    ) {
        // The launcher's games: the ones given, else those with a `perGame` entry.
        let entries: Option<Vec<&str>> = options
            .iter()
            .find(|o| s(o, "type") == "perGame")
            .and_then(|o| values.get(s(o, "key")))
            .and_then(Value::as_object)
            .map(|g| g.keys().map(String::as_str).collect());
        // A wrong window size is reported on its own; which arrangement is built is then unknown.
        let size = match options.iter().find(|o| s(o, "key") == "windowSize") {
            None => Some("large"),
            Some(o) => values
                .get("windowSize")
                .or_else(|| o.get("default"))
                .and_then(Value::as_str)
                .and_then(built_size),
        };
        let ctx = BlocksContext {
            game_ids: ids.or(entries.as_deref()),
            size,
        };
        let (dir, image_paths) = (self.dir, &mut self.image_paths);
        let settings = format!("{p}/blocks/");
        let problems = blocks_problems(v, p, &ctx, &mut |path, setting, value| {
            let mut found = Vec::new();
            if let Some(full) = check_image(&mut found, path, setting, value, dir) {
                let name = path.strip_prefix(&settings).unwrap_or(path);
                image_paths.insert(
                    format!("{key}/{}", name.replacen("/settings/", "/", 1)),
                    full,
                );
            }
            found
                .into_iter()
                .map(|i| (i.path, i.message))
                .collect::<Problems>()
        });
        for (path, message) in problems {
            self.issue(path, message);
        }
    }

    /// One entry per game, each checked against `item`; returns the entries with item defaults applied.
    fn per_game(&mut self, opt: &Value, v: &Value, p: &str, ids: Option<&[&str]>) -> Value {
        let Some(games) = v.as_object() else {
            self.issue(p, "must be an object with an entry per game");
            return v.clone();
        };
        match ids {
            Some(ids) => {
                for gid in ids {
                    if !games.contains_key(*gid) {
                        self.issue(
                            format!("{p}/{}", pointer_token(gid)),
                            "missing entry for game",
                        );
                    }
                }
            }
            None if games.len() > MAX_GAMES => self.issue(p, format!("at most {MAX_GAMES} games")),
            None => {}
        }
        let mut resolved = Map::new();
        for (gid, entry) in games {
            let gp = format!("{p}/{}", pointer_token(gid));
            if ids.is_some_and(|ids| !ids.contains(&gid.as_str())) {
                self.issue(gp, "not a game of this launcher");
                continue;
            }
            if ids.is_none() && !GAME_ID.is_match(gid) {
                self.issue(gp, "not a valid game id");
                continue;
            }
            let Some(entry) = entry.as_object() else {
                self.issue(gp, "must be an object");
                continue;
            };
            let r = self.entry(
                arr(opt, "item"),
                entry,
                &gp,
                &format!("{PER_GAME_KEY}/{gid}/"),
                None,
            );
            resolved.insert(gid.clone(), r);
        }
        Value::Object(resolved)
    }
}

/// Values with defaults applied and their image files; issues go to `out`.
fn check_values_into(
    out: &mut Vec<Issue>,
    template: &Value,
    values: &Value,
    dir: &Path,
    ids: Option<&[&str]>,
) -> (Value, BTreeMap<String, PathBuf>) {
    let Some(values) = values.as_object() else {
        out.push(Issue::new(Source::Config, "/values", "must be an object"));
        return (Value::Object(Map::new()), BTreeMap::new());
    };
    let mut ctx = Ctx {
        out,
        dir,
        image_paths: BTreeMap::new(),
    };
    let resolved = ctx.entry(arr(template, "options"), values, "/values", "", ids);
    (resolved, ctx.image_paths)
}

/// The server-name rule: the template needs a text option `serverName`; its value becomes the product name.
fn check_server_name(out: &mut Vec<Issue>, template: &Value, values: &Value) -> String {
    let opt = arr(template, "options")
        .iter()
        .find(|o| s(o, "key") == SERVER_NAME_KEY);
    if opt.is_none_or(|o| s(o, "type") != "text") {
        out.push(Issue::new(
            Source::Template,
            "/options",
            format!("template needs a text option '{SERVER_NAME_KEY}' for the server name"),
        ));
        return String::new();
    }
    let Some(raw) = values.get(SERVER_NAME_KEY).and_then(Value::as_str) else {
        return String::new();
    };
    let name = sanitise_product_name(raw);
    if name.is_empty() || is_reserved_name(&name) {
        out.push(Issue::new(
            Source::Config,
            format!("/values/{SERVER_NAME_KEY}"),
            "server name is empty or reserved once characters illegal in Windows file names are removed",
        ));
    }
    name
}

/// Check customer `values` against `template` without a config file (the console's save check); image values are
/// paths relative to `image_dir`. With `game_ids` (the launcher's `system.games[].id`) a `perGame` value must have
/// exactly those keys; without, its keys are only checked as game ids. An invalid template is reported alone.
pub fn check_values(
    template: &Value,
    values: &Value,
    game_ids: Option<&[&str]>,
    image_dir: &Path,
) -> Vec<Issue> {
    let mut issues = check_template(template);
    if !issues.is_empty() {
        return issues;
    }
    let (resolved, _) = check_values_into(&mut issues, template, values, image_dir, game_ids);
    check_server_name(&mut issues, template, &resolved);
    issues
}

/// [`check_values`] with the launcher's games (`[{id, args?, registryKey?}]`, a look's games) instead of bare ids:
/// they give the ids, and each game's fixed args, registry key and settings targets are checked too (issue paths
/// `/games/<i>/...` and `/values/...`).
pub fn check_values_with_games(
    template: &Value,
    values: &Value,
    games: &[Value],
    image_dir: &Path,
) -> Vec<Issue> {
    let ids: Vec<&str> = games
        .iter()
        .filter_map(|g| g.get("id").and_then(Value::as_str))
        .collect();
    let mut issues = check_template(template);
    if !issues.is_empty() {
        return issues;
    }
    let (resolved, _) = check_values_into(&mut issues, template, values, image_dir, Some(&ids));
    check_server_name(&mut issues, template, &resolved);
    check_games(&mut issues, template, &resolved, games, "/games");
    issues
}

fn load_json(path: &Path, source: Source, out: &mut Vec<Issue>) -> Option<Value> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            out.push(Issue::new(source, "", format!("{name} not found")));
            return None;
        }
        Err(e) => {
            out.push(Issue::new(
                source,
                "",
                format!("{name} is not readable JSON: {e}"),
            ));
            return None;
        }
    };
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            out.push(Issue::new(
                source,
                "",
                format!("{name} is not readable JSON: {e}"),
            ));
            None
        }
    }
}

/// Check the build config at `config_path` against the template in `template_dir` (its `template.json`) and
/// collect every problem. The SDK range is checked separately ([`super::sdk_in_range`]).
pub fn resolve(template_dir: &Path, config_path: &Path) -> Result<Resolved, Vec<Issue>> {
    let mut issues = Vec::new();
    let template = load_json(
        &template_dir.join("template.json"),
        Source::Template,
        &mut issues,
    );
    let config = load_json(config_path, Source::Config, &mut issues);

    let template_ok = match &template {
        Some(t) => {
            let t_issues = check_template(t);
            let ok = t_issues.is_empty();
            issues.extend(t_issues);
            ok
        }
        None => false,
    };
    if let Some(c) = &config {
        issues.extend(check_config_shape(c));
    }

    let mut values = Value::Object(Map::new());
    let mut image_paths = BTreeMap::new();
    let mut product_name = String::new();
    if let (true, Some(t), Some(c)) = (
        template_ok,
        &template,
        config.as_ref().filter(|c| c.is_object()),
    ) {
        if let Some(r) = c.get("template").filter(|r| r.is_object()) {
            if r.get("id") != t.get("id") {
                issues.push(Issue::new(
                    Source::Config,
                    "/template/id",
                    format!(
                        "config is for template {}, not {}",
                        r.get("id").unwrap_or(&Value::Null),
                        t["id"]
                    ),
                ));
            }
            if r.get("version") != t.get("version") {
                issues.push(Issue::new(
                    Source::Config,
                    "/template/version",
                    format!(
                        "config is for template version {}, not {}",
                        r.get("version").unwrap_or(&Value::Null),
                        t["version"]
                    ),
                ));
            }
        }
        if c.get("values").is_some_and(Value::is_object) {
            let ids: Vec<&str> = c["system"]["games"]
                .as_array()
                .map(|g| {
                    g.iter()
                        .filter_map(|g| g.get("id").and_then(Value::as_str))
                        .collect()
                })
                .unwrap_or_default();
            let config_dir = match config_path.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            (values, image_paths) =
                check_values_into(&mut issues, t, &c["values"], config_dir, Some(&ids));
            product_name = check_server_name(&mut issues, t, &values);
            if let Some(games) = c["system"]["games"].as_array() {
                check_games(&mut issues, t, &values, games, "/system/games");
            }
        }
    }

    if !issues.is_empty() {
        return Err(issues);
    }
    let (template, config) = (template.unwrap_or_default(), config.unwrap_or_default());
    let config_path =
        std::path::absolute(config_path).unwrap_or_else(|_| config_path.to_path_buf());
    Ok(Resolved {
        template,
        values,
        system: config["system"].clone(),
        product_name,
        config_path,
        image_paths,
    })
}
