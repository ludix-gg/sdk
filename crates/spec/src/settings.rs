//! Fixed game args with `{setting}` placeholders, a launch option's value, and settings-target
//! declarations. Pure: no Tauri APIs, no file system (the writers are in `targets.rs`).
//!
//! The rules and messages match `validate.py` and the kit's checks; the shared cases are in
//! `spec/vectors/targets.json`.

use crate::args::{option_args, ArgError, Choices};
use crate::baked::{LaunchOption, LaunchVar, SystemGame};
use ludix_core::paths::validate_file_path;
use ludix_core::system::WINDOWS;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Most fixed args a game may have.
pub const MAX_GAME_ARGS: usize = 20;
/// Longest fixed arg, in characters.
pub const MAX_GAME_ARG: usize = 200;
/// Most options of one game that write the same file.
pub const MAX_WRITES_PER_FILE: usize = 10;

pub const MSG_ARGS_COUNT: &str = "at most 20 arguments";
pub const MSG_ARG: &str = "must be 1-200 characters with no control characters";
pub const MSG_BRACE: &str = "unmatched brace";
pub const MSG_REGISTRY_KEY: &str = "must be 1-4 parts separated by \\, each 1-64 letters, digits, spaces, dots, underscores or hyphens, not . or .., with no leading or trailing space";
pub const MSG_FILE: &str = "must be a relative path with / separators inside the install folder";
pub const MSG_INI_EXT: &str = "must end in .ini, .cfg or .conf";
pub const MSG_JSON_EXT: &str = "must end in .json";
pub const MSG_SECTION: &str = "must be at most 100 characters with no [, ], line breaks or control characters, and no leading or trailing space";
pub const MSG_KEY: &str = "must be 1-100 characters with no =, ;, #, [, line breaks or control characters, and no leading or trailing space";
pub const MSG_POINTER: &str = "must be a JSON pointer of 1-8 object keys, each 1-100 characters";
pub const MSG_NAME: &str = "must be 1-255 characters with no \\ or control characters";
pub const MSG_VALUE: &str = "must be at most 200 characters with no control characters";
pub const MSG_PAIR: &str = "valueOn and valueOff go together";
pub const MSG_NO_KEY: &str = "the game has no registry key";
pub const MSG_PER_FILE: &str = "at most 10 settings can write one file";
pub const MSG_VARS_COUNT: &str = "at most 20 channel values";
pub const MSG_VAR_KEY: &str =
    "must be 1-64 letters, digits, underscores or hyphens, starting with a letter";
pub const MSG_VAR_DUP: &str = "duplicate key";
pub const MSG_EMPTY_TEMPLATE: &str =
    "argTemplate can be empty only with a target or a placeholder in the game's arguments";

/// Most channel values (`launchVars`) a game may have.
pub const MAX_LAUNCH_VARS: usize = 20;
/// What a channel-value placeholder starts with: `{channel.<key>}`.
pub const CHANNEL_PREFIX: &str = "channel.";

/// The channel values `fill_args` fills `{channel.<key>}` with: key → value.
pub type ChannelValues = BTreeMap<String, String>;

const RESERVED_KEYS: [&str; 5] = ["classes", "microsoft", "policies", "wow6432node", "ludix"];

/// Where the core also writes a launch option's value just before launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Target {
    /// `key` in `[section]` of an INI file inside the install dir (`""`: before the first header).
    Ini {
        file: String,
        section: String,
        key: String,
    },
    /// The member at `pointer` (RFC 6901) of a JSON file inside the install dir.
    Json { file: String, pointer: String },
    /// Value `name` under `HKCU\Software\<registryKey>` of the game.
    Registry { name: String },
}

impl Target {
    /// The file a file target writes (as declared), or None for the registry.
    pub fn file(&self) -> Option<&str> {
        match self {
            Target::Ini { file, .. } | Target::Json { file, .. } => Some(file),
            Target::Registry { .. } => None,
        }
    }
}

/// A launch option's value: what a `{setting}` placeholder becomes and what a target writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    /// A checkbox without `valueOn`/`valueOff`: `1`/`0` as text, `true`/`false` in JSON, a DWORD
    /// in the registry.
    Bool(bool),
    Text(String),
}

impl SettingValue {
    pub fn text(&self) -> String {
        match self {
            SettingValue::Bool(b) => if *b { "1" } else { "0" }.to_string(),
            SettingValue::Text(s) => s.clone(),
        }
    }
}

/// The value of `opt` for the player's `choice` (or its default), checked as for argv.
pub fn setting_value(opt: &LaunchOption, choice: Option<&Value>) -> Result<SettingValue, ArgError> {
    option_args(opt, choice)?; // the same checks as argv: type, known choice, pattern, length
    Ok(match opt {
        LaunchOption::Checkbox {
            default,
            value_on,
            value_off,
            ..
        } => {
            let on = choice.and_then(Value::as_bool).unwrap_or(*default);
            match (value_on, value_off) {
                (Some(a), Some(b)) => SettingValue::Text(if on { a } else { b }.clone()),
                _ => SettingValue::Bool(on),
            }
        }
        LaunchOption::Select {
            choices, default, ..
        } => {
            let picked = choice.and_then(Value::as_str).unwrap_or(default);
            let c = choices
                .iter()
                .find(|c| c.id == picked)
                .expect("checked above");
            SettingValue::Text(c.value.clone().unwrap_or_else(|| c.id.clone()))
        }
        LaunchOption::Text { default, .. } => SettingValue::Text(
            choice
                .and_then(Value::as_str)
                .unwrap_or(default)
                .to_string(),
        ),
    })
}

/// One piece of a fixed arg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Setting(String),
}

/// A fixed arg has an unmatched brace or `{}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BraceError;

/// Issues at JSON-pointer paths, with their messages.
pub type Issues = Vec<(String, String)>;

/// Split a fixed arg into text and `{setting}` pieces (`{{`, `}}`: literal braces). Err on an
/// unmatched brace or `{}`.
pub fn parse_arg(arg: &str) -> Result<Vec<Piece>, BraceError> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut it = arg.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' if it.peek() == Some(&'{') => {
                it.next();
                text.push('{');
            }
            '{' => {
                let mut id = String::new();
                loop {
                    match it.next() {
                        Some('}') => break,
                        Some('{') | None => return Err(BraceError),
                        Some(ch) => id.push(ch),
                    }
                }
                if id.is_empty() {
                    return Err(BraceError);
                }
                if !text.is_empty() {
                    out.push(Piece::Text(std::mem::take(&mut text)));
                }
                out.push(Piece::Setting(id));
            }
            '}' if it.peek() == Some(&'}') => {
                it.next();
                text.push('}');
            }
            '}' => return Err(BraceError),
            _ => text.push(c),
        }
    }
    if !text.is_empty() {
        out.push(Piece::Text(text));
    }
    Ok(out)
}

/// The fixed args with their placeholders filled: `{setting}` from `opts` and `choices`, `{channel.<key>}` from
/// `channel` (see [`channel_values`]). An arg that is just one placeholder resolving to `""` is left out.
pub fn fill_args(
    fixed: &[String],
    opts: &[LaunchOption],
    choices: &Choices,
    channel: &ChannelValues,
) -> Result<Vec<String>, ArgError> {
    let mut argv = Vec::with_capacity(fixed.len());
    for arg in fixed {
        let pieces = parse_arg(arg).map_err(|_| ArgError::BadDefinition {
            option: arg.clone(),
            message: MSG_BRACE.into(),
        })?;
        let mut s = String::new();
        for p in &pieces {
            match p {
                Piece::Text(t) => s.push_str(t),
                Piece::Setting(id) if id.starts_with(CHANNEL_PREFIX) => {
                    let v = channel
                        .get(&id[CHANNEL_PREFIX.len()..])
                        .ok_or_else(|| ArgError::UnknownOption { option: id.clone() })?;
                    s.push_str(v);
                }
                Piece::Setting(id) => {
                    let opt = opts
                        .iter()
                        .find(|o| o.id() == id)
                        .ok_or_else(|| ArgError::UnknownOption { option: id.clone() })?;
                    s.push_str(&setting_value(opt, choices.get(id))?.text());
                }
            }
        }
        let lone_placeholder = matches!(pieces.as_slice(), [Piece::Setting(_)]);
        if !(lone_placeholder && s.is_empty()) {
            argv.push(s);
        }
    }
    Ok(argv)
}

fn is_control(c: char) -> bool {
    c < ' ' || c == '\u{7f}'
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Issues of a game's fixed args (paths relative to the args list). `settings`: the ids of the
/// game's launch options; `vars`: the keys of its channel values (`launchVars`).
pub fn game_args_issues(
    args: &[String],
    settings: &[&str],
    vars: &[&str],
) -> Vec<(String, String)> {
    args_issues(args, Some(settings), vars)
}

/// [`game_args_issues`]; without `settings` a `{setting}` placeholder is only checked for its braces (a build
/// config checked without its template). A `{channel.<key>}` placeholder must name one of `vars`.
pub fn args_issues(
    args: &[String],
    settings: Option<&[&str]>,
    vars: &[&str],
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if args.len() > MAX_GAME_ARGS {
        out.push((String::new(), MSG_ARGS_COUNT.to_string()));
    }
    for (j, a) in args.iter().enumerate() {
        let p = format!("/{j}");
        if a.is_empty() || len(a) > MAX_GAME_ARG || a.chars().any(is_control) {
            out.push((p, MSG_ARG.into()));
            continue;
        }
        match parse_arg(a) {
            Err(BraceError) => out.push((p, MSG_BRACE.into())),
            Ok(pieces) => {
                let unknown = pieces.iter().find_map(|x| {
                    let Piece::Setting(id) = x else { return None };
                    match id.strip_prefix(CHANNEL_PREFIX) {
                        Some(key) if !vars.contains(&key) => {
                            Some(format!("unknown channel value {key:?}"))
                        }
                        Some(_) => None,
                        None if settings.is_some_and(|s| !s.contains(&id.as_str())) => {
                            Some(format!("unknown setting {id:?}"))
                        }
                        None => None,
                    }
                });
                if let Some(m) = unknown {
                    out.push((p, m));
                }
            }
        }
    }
    out
}

/// Whether `key` is a good channel-value key: 1-64 ASCII letters, digits, underscores or hyphens, starting with a
/// letter (the server's rule).
pub fn var_key_ok(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key.as_bytes()[0].is_ascii_alphabetic()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether `v` can be a channel value (or a default): at most 200 characters, no control characters.
pub fn var_value_ok(v: &str) -> bool {
    value_ok(v)
}

/// Issues of a game's `launchVars` (paths relative to the list).
pub fn launch_vars_issues(vars: &[LaunchVar]) -> Issues {
    let mut out = Vec::new();
    if vars.len() > MAX_LAUNCH_VARS {
        out.push((String::new(), MSG_VARS_COUNT.into()));
    }
    for (i, v) in vars.iter().enumerate() {
        if !var_key_ok(&v.key) {
            out.push((format!("/{i}/key"), MSG_VAR_KEY.into()));
        } else if vars[..i].iter().any(|w| w.key == v.key) {
            out.push((format!("/{i}/key"), MSG_VAR_DUP.into()));
        }
        if !value_ok(&v.default) {
            out.push((format!("/{i}/default"), MSG_VALUE.into()));
        }
    }
    out
}

/// The channel values to launch with: each of `vars` with its `served` value (the channel's, from the server)
/// when that is a string that passes [`var_value_ok`], else its default. Also the keys whose served value was
/// refused (to log; keys the game doesn't declare are ignored).
pub fn channel_values(
    vars: &[LaunchVar],
    served: Option<&serde_json::Map<String, Value>>,
) -> (ChannelValues, Vec<String>) {
    let mut refused = Vec::new();
    let values = vars
        .iter()
        .map(|v| {
            let value = match served.and_then(|m| m.get(&v.key)) {
                None => v.default.clone(),
                Some(Value::String(s)) if value_ok(s) => s.clone(),
                Some(_) => {
                    refused.push(v.key.clone());
                    v.default.clone()
                }
            };
            (v.key.clone(), value)
        })
        .collect();
    (values, refused)
}

/// The issue of a registry key (under `HKCU\Software`), if any.
pub fn registry_key_issue(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split('\\').collect();
    let part_ok = |s: &&str| {
        (1..=64).contains(&s.len())
            && *s != "."
            && *s != ".."
            && !s.starts_with(' ')
            && !s.ends_with(' ')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'.' | b'_' | b'-'))
    };
    if !(1..=4).contains(&parts.len()) || !parts.iter().all(part_ok) {
        return Some(MSG_REGISTRY_KEY.into());
    }
    let first = parts[0];
    RESERVED_KEYS
        .contains(&first.to_ascii_lowercase().as_str())
        .then(|| format!("{first:?} is reserved for Windows or Ludix"))
}

fn value_ok(s: &str) -> bool {
    len(s) <= 200 && !s.chars().any(is_control)
}

/// The decoded tokens of a target pointer, or None when it breaks the pointer rule.
pub fn pointer_tokens(pointer: &str) -> Option<Vec<String>> {
    let rest = pointer.strip_prefix('/')?;
    let raw: Vec<&str> = rest.split('/').collect();
    if raw.len() > 8 {
        return None;
    }
    let mut out = Vec::new();
    for t in raw {
        let mut s = String::new();
        let mut it = t.chars();
        while let Some(c) = it.next() {
            if c == '~' {
                match it.next() {
                    Some('0') => s.push('~'),
                    Some('1') => s.push('/'),
                    _ => return None,
                }
            } else {
                s.push(c);
            }
        }
        if !(1..=100).contains(&len(&s)) {
            return None;
        }
        out.push(s);
    }
    Some(out)
}

/// Issues of one target's declaration (paths relative to the target).
pub fn target_issues(t: &Target) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(file) = t.file() {
        let lower = file.to_ascii_lowercase();
        if validate_file_path(file).is_err() {
            out.push(("/file".into(), MSG_FILE.into()));
        } else if matches!(t, Target::Ini { .. })
            && ![".ini", ".cfg", ".conf"].iter().any(|e| lower.ends_with(e))
        {
            out.push(("/file".into(), MSG_INI_EXT.into()));
        } else if matches!(t, Target::Json { .. }) && !lower.ends_with(".json") {
            out.push(("/file".into(), MSG_JSON_EXT.into()));
        }
    }
    match t {
        Target::Ini { section, key, .. } => {
            if len(section) > 100
                || section.starts_with(' ')
                || section.ends_with(' ')
                || section
                    .chars()
                    .any(|c| is_control(c) || c == '[' || c == ']')
            {
                out.push(("/section".into(), MSG_SECTION.into()));
            }
            if !(1..=100).contains(&len(key))
                || key.starts_with(' ')
                || key.ends_with(' ')
                || key
                    .chars()
                    .any(|c| is_control(c) || matches!(c, '=' | ';' | '#' | '['))
            {
                out.push(("/key".into(), MSG_KEY.into()));
            }
        }
        Target::Json { pointer, .. } => {
            if pointer_tokens(pointer).is_none() {
                out.push(("/pointer".into(), MSG_POINTER.into()));
            }
        }
        Target::Registry { name } => {
            if !(1..=255).contains(&len(name)) || name.chars().any(|c| is_control(c) || c == '\\') {
                out.push(("/name".into(), MSG_NAME.into()));
            }
        }
    }
    out
}

/// Issues of one launch option's settings fields (paths relative to the option).
pub fn option_issues(opt: &LaunchOption) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match opt {
        LaunchOption::Checkbox {
            value_on,
            value_off,
            ..
        } => match (value_on, value_off) {
            (Some(a), Some(b)) => {
                if !value_ok(a) {
                    out.push(("/valueOn".into(), MSG_VALUE.into()));
                }
                if !value_ok(b) {
                    out.push(("/valueOff".into(), MSG_VALUE.into()));
                }
            }
            (None, None) => {}
            _ => out.push(("/valueOn".into(), MSG_PAIR.into())),
        },
        LaunchOption::Select { choices, .. } => {
            for (j, c) in choices.iter().enumerate() {
                if c.value.as_deref().is_some_and(|v| !value_ok(v)) {
                    out.push((format!("/choices/{j}/value"), MSG_VALUE.into()));
                }
            }
        }
        LaunchOption::Text { .. } => {}
    }
    if let Some(t) = opt.target() {
        for (p, m) in target_issues(t) {
            out.push((format!("/target{p}"), m));
        }
    }
    out
}

/// Where a target writes, for overlap checks: same file (case-insensitive) and the same INI key,
/// a JSON pointer one of which contains the other, or the same registry value name.
fn same_setting(a: &Target, b: &Target) -> bool {
    let file = |t: &Target| t.file().map(str::to_lowercase);
    match (a, b) {
        (
            Target::Ini {
                section: s1,
                key: k1,
                ..
            },
            Target::Ini {
                section: s2,
                key: k2,
                ..
            },
        ) => file(a) == file(b) && s1.eq_ignore_ascii_case(s2) && k1.eq_ignore_ascii_case(k2),
        (Target::Json { pointer: p1, .. }, Target::Json { pointer: p2, .. }) => {
            if file(a) != file(b) {
                return false;
            }
            match (pointer_tokens(p1), pointer_tokens(p2)) {
                (Some(x), Some(y)) => {
                    let n = x.len().min(y.len());
                    x[..n] == y[..n]
                }
                _ => false,
            }
        }
        (Target::Registry { name: n1 }, Target::Registry { name: n2 }) => {
            n1.eq_ignore_ascii_case(n2)
        }
        _ => false,
    }
}

/// The settings that `{setting}` placeholders in fixed `args` name.
pub(crate) fn used_settings(args: &[String]) -> Vec<String> {
    args.iter()
        .filter_map(|a| parse_arg(a).ok())
        .flatten()
        .filter_map(|p| match p {
            Piece::Setting(id) => Some(id),
            Piece::Text(_) => None,
        })
        .collect()
}

/// The rules that need the game: a text option with an empty `argTemplate` needs a target or a
/// placeholder in the game's fixed `args`, a registry target needs its `registryKey`, at most 10
/// options write one file, no two options write the same setting. Paths relative to the options
/// list.
pub fn cross_issues(
    registry_key: Option<&str>,
    args: &[String],
    opts: &[LaunchOption],
) -> Vec<(String, String)> {
    let pairs: Vec<(usize, &LaunchOption)> = opts.iter().enumerate().collect();
    cross_issues_at(registry_key, args, &pairs)
}

/// [`cross_issues`] over `(index, option)` pairs, for a list some of whose entries were left out (they failed the
/// schema): paths use each option's own index.
pub fn cross_issues_at(
    registry_key: Option<&str>,
    args: &[String],
    opts: &[(usize, &LaunchOption)],
) -> Vec<(String, String)> {
    let used = used_settings(args);
    let mut out = Vec::new();
    let mut per_file: BTreeMap<String, usize> = BTreeMap::new();
    for (k, &(i, opt)) in opts.iter().enumerate() {
        if let LaunchOption::Text {
            id,
            arg_template,
            target: None,
            ..
        } = opt
        {
            if arg_template.is_empty() && !used.iter().any(|u| u == id) {
                out.push((format!("/{i}/argTemplate"), MSG_EMPTY_TEMPLATE.into()));
            }
        }
        let Some(t) = opt.target() else { continue };
        let p = format!("/{i}/target");
        if matches!(t, Target::Registry { .. }) && registry_key.is_none() {
            out.push((p.clone(), MSG_NO_KEY.into()));
        }
        if let Some(f) = t.file() {
            let n = per_file.entry(f.to_lowercase()).or_default();
            *n += 1;
            if *n > MAX_WRITES_PER_FILE {
                out.push((p.clone(), MSG_PER_FILE.into()));
            }
        }
        if let Some((_, other)) = opts[..k]
            .iter()
            .find(|(_, o)| o.target().is_some_and(|u| same_setting(u, t)))
        {
            out.push((
                p,
                format!("writes the same setting as option {:?}", other.id()),
            ));
        }
    }
    out
}

/// Every settings issue of one game: its fixed args, channel values, registry key and the cross rules against its
/// launch options. Game paths are relative to the game, option paths to its options list.
pub fn game_issues(game: &SystemGame, opts: &[LaunchOption]) -> (Issues, Issues) {
    let ids: Vec<&str> = opts.iter().map(LaunchOption::id).collect();
    let vars: Vec<&str> = game.launch_vars.iter().map(|v| v.key.as_str()).collect();
    let mut on_game: Vec<(String, String)> = game_args_issues(&game.args, &ids, &vars)
        .into_iter()
        .map(|(p, m)| (format!("/args{p}"), m))
        .collect();
    on_game.extend(
        launch_vars_issues(&game.launch_vars)
            .into_iter()
            .map(|(p, m)| (format!("/launchVars{p}"), m)),
    );
    for (family, own) in &game.systems {
        let args = own.args.as_deref().unwrap_or_default();
        for (p, m) in game_args_issues(args, &ids, &vars) {
            on_game.push((format!("/systems/{}/args{p}", family.id()), m));
        }
    }
    if let Some(s) = game.system.as_deref().filter(|s| *s != WINDOWS) {
        let m = format!("system {s:?} (leave it out, or use \"windows\")");
        on_game.push(("/system".into(), m));
    }
    if let Some(k) = &game.registry_key {
        if let Some(m) = registry_key_issue(k) {
            on_game.push(("/registryKey".into(), m));
        }
    }
    (
        on_game,
        cross_issues(game.registry_key.as_deref(), &game.args, opts),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opts(v: Value) -> Vec<LaunchOption> {
        serde_json::from_value(v).unwrap()
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn language() -> Vec<LaunchOption> {
        opts(
            json!([{"id":"language","label":"Language","kind":"select","default":"he","choices":[
            {"id":"he","label":"Hebrew","args":[],"value":"HE"},{"id":"en","label":"English","args":[]}]}]),
        )
    }

    #[test]
    fn fills_placeholders_and_escapes() {
        let o = language();
        let fixed = s(&[
            "connect",
            "/u",
            "/p11901",
            "0",
            "{language}",
            "{{x}}",
            "-l={language}",
        ]);
        let argv = fill_args(&fixed, &o, &Choices::new(), &ChannelValues::new()).unwrap();
        assert_eq!(
            argv,
            s(&["connect", "/u", "/p11901", "0", "HE", "{x}", "-l=HE"])
        );
        let en: Choices = serde_json::from_value(json!({"language":"en"})).unwrap();
        assert_eq!(
            fill_args(&s(&["{language}"]), &o, &en, &ChannelValues::new()).unwrap(),
            s(&["en"])
        );
    }

    #[test]
    fn empty_text_placeholder_drops_whole_arg_only() {
        let o = opts(
            json!([{"id":"nick","label":"N","kind":"text","argTemplate":[],"pattern":"[a-z]*",
            "maxLength":16,"default":"","target":{"kind":"registry","name":"Nick"}}]),
        );
        let argv = fill_args(
            &s(&["{nick}", "-name={nick}"]),
            &o,
            &Choices::new(),
            &ChannelValues::new(),
        )
        .unwrap();
        assert_eq!(argv, s(&["-name="]));
    }

    #[test]
    fn checkbox_value_on_off() {
        let plain = opts(
            json!([{"id":"w","label":"W","kind":"checkbox","argsOn":["-on"],"argsOff":["-off"],"default":false}]),
        );
        assert_eq!(
            setting_value(&plain[0], None).unwrap(),
            SettingValue::Bool(false)
        );
        assert_eq!(
            setting_value(&plain[0], Some(&json!(true))).unwrap().text(),
            "1"
        );
        assert_eq!(option_args(&plain[0], None).unwrap(), s(&["-off"]));
        let named = opts(
            json!([{"id":"w","label":"W","kind":"checkbox","argsOn":[],"default":true,
            "valueOn":"True","valueOff":"False"}]),
        );
        assert_eq!(
            setting_value(&named[0], None).unwrap(),
            SettingValue::Text("True".into())
        );
        assert_eq!(
            setting_value(&named[0], Some(&json!(false)))
                .unwrap()
                .text(),
            "False"
        );
    }

    fn vars(v: Value) -> Vec<LaunchVar> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn fills_channel_values() {
        let o = language();
        let ch: ChannelValues = [("serverUrl".into(), "beta.example.com".into())].into();
        let argv = fill_args(
            &s(&["--server={channel.serverUrl}", "{language}"]),
            &o,
            &Choices::new(),
            &ch,
        )
        .unwrap();
        assert_eq!(argv, s(&["--server=beta.example.com", "HE"]));
        let empty: ChannelValues = [("realm".into(), String::new())].into();
        let argv = fill_args(
            &s(&["{channel.realm}", "-r={channel.realm}"]),
            &o,
            &Choices::new(),
            &empty,
        );
        assert_eq!(argv.unwrap(), s(&["-r="]));
        // A key the game doesn't declare is refused (the build and startup checks catch it first).
        assert!(fill_args(&s(&["{channel.nope}"]), &o, &Choices::new(), &ch).is_err());
    }

    #[test]
    fn channel_values_fall_back_to_defaults() {
        let v = vars(
            json!([{"key":"server","default":"live.example.com"},{"key":"realm","default":""}]),
        );
        let (all_default, refused) = channel_values(&v, None);
        assert_eq!(all_default["server"], "live.example.com");
        assert_eq!(all_default["realm"], "");
        assert!(refused.is_empty());
        let served = json!({"server":"beta.example.com","realm":"a\nb","extra":"x"});
        let (got, refused) = channel_values(&v, served.as_object());
        assert_eq!(got["server"], "beta.example.com");
        assert_eq!(got["realm"], "");
        assert!(!got.contains_key("extra"));
        assert_eq!(refused, s(&["realm"]));
        let served = json!({"server": 5, "realm": "x".repeat(201)});
        let (got, refused) = channel_values(&v, served.as_object());
        assert_eq!(got["server"], "live.example.com");
        assert_eq!(refused, s(&["server", "realm"]));
    }

    #[test]
    fn launch_vars_rules() {
        assert!(launch_vars_issues(&vars(
            json!([{"key":"serverUrl","default":"x"},{"key":"a_1-b","default":""}])
        ))
        .is_empty());
        let bad = vars(json!([
            {"key":"1x","default":"x"},{"key":"ok","default":"a\tb"},{"key":"ok","default":""},
            {"key":"has.dot","default":""},{"key":"a".repeat(65),"default":""}
        ]));
        assert_eq!(
            launch_vars_issues(&bad),
            vec![
                ("/0/key".to_string(), MSG_VAR_KEY.to_string()),
                ("/1/default".to_string(), MSG_VALUE.to_string()),
                ("/2/key".to_string(), MSG_VAR_DUP.to_string()),
                ("/3/key".to_string(), MSG_VAR_KEY.to_string()),
                ("/4/key".to_string(), MSG_VAR_KEY.to_string()),
            ]
        );
        let many: Vec<LaunchVar> = (0..21)
            .map(|i| LaunchVar {
                key: format!("k{i}"),
                default: String::new(),
            })
            .collect();
        assert_eq!(
            launch_vars_issues(&many),
            vec![(String::new(), MSG_VARS_COUNT.to_string())]
        );
    }

    #[test]
    fn channel_placeholders_must_name_a_var() {
        let args = s(&["--server={channel.server}", "{channel.nope}", "{language}"]);
        assert_eq!(
            game_args_issues(&args, &["language"], &["server"]),
            vec![(
                "/1".to_string(),
                "unknown channel value \"nope\"".to_string()
            )]
        );
        // Without the template, settings aren't checked but channel values still are.
        assert_eq!(
            args_issues(&args, None, &[]),
            vec![
                (
                    "/0".to_string(),
                    "unknown channel value \"server\"".to_string()
                ),
                (
                    "/1".to_string(),
                    "unknown channel value \"nope\"".to_string()
                ),
            ]
        );
    }

    #[test]
    fn bad_choice_is_refused() {
        let o = language();
        let bad: Choices = serde_json::from_value(json!({"language":"fr"})).unwrap();
        assert!(fill_args(&s(&["{language}"]), &o, &bad, &ChannelValues::new()).is_err());
    }
}
