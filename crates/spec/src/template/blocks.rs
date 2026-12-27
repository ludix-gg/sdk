//! A `blocks` option's value: the launcher as blocks, their settings, and where each one sits in every window size.
//! What exists and every limit is data, `spec/blocks.json`. Twin of the kit's `blocksProblems` (`blocks.ts`), with the
//! same paths and messages; shared cases in `spec/vectors/blocks.json`.

use super::custom::{field_problem, pointer_token, Field, FONT_IDS};
use super::rules::{arr, is_color, s, whole_in, MAX_URL_LENGTH};
use super::values::MAX_GAMES;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// `spec/blocks.json`, the crate's copy (`schemas/`, byte-for-byte the spec's).
pub const BLOCKS_JSON: &str = include_str!("../../schemas/blocks.json");

static SPEC: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(BLOCKS_JSON).expect("blocks.json"));

static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9-]{0,31}\z").unwrap());

const REQUIRED: &str = "required value missing";

/// `(path, message)` for each problem.
pub type Problems = Vec<(String, String)>;

/// Checks a picture (an `image` or `media` setting): its path, the setting from `blocks.json`, the value.
pub type PictureCheck<'a> = dyn FnMut(&str, &Value, &Value) -> Problems + 'a;

/// What the check knows about the launcher.
#[derive(Debug, Default, Clone, Copy)]
pub struct BlocksContext<'a> {
    /// The launcher's game ids, when known.
    pub game_ids: Option<&'a [&'a str]>,
    /// The arrangement that is built (`large`, `compact`, `mini`): it must be there, with everything a player needs.
    pub size: Option<&'a str>,
}

/// The arrangement a `windowSize` choice is built from.
pub(crate) fn built_size(window_size: &str) -> Option<&'static str> {
    SPEC["windowSizes"].get(window_size).and_then(Value::as_str)
}

/// The window the owner gave a page of blocks for this `windowSize` choice: `width`, `height` or both.
pub fn own_window<'a>(page: &'a Value, window_size: &str) -> Option<&'a Map<String, Value>> {
    page["sizes"][built_size(window_size)?]["window"].as_object()
}

fn limit(name: &str) -> usize {
    SPEC["limits"][name].as_u64().expect(name) as usize
}

fn fields(name: &str) -> &'static Map<String, Value> {
    SPEC[name].as_object().expect(name)
}

fn flag(o: &Value, key: &str) -> bool {
    o[key] == true
}

fn put(out: &mut Problems, path: impl Into<String>, message: impl Into<String>) {
    out.push((path.into(), message.into()));
}

fn unknown_fields<'a>(
    out: &mut Problems,
    o: &Map<String, Value>,
    path: &str,
    known: impl IntoIterator<Item = &'a str>,
) {
    let known: BTreeSet<&str> = known.into_iter().collect();
    for k in o.keys().filter(|k| !known.contains(k.as_str())) {
        put(out, format!("{path}/{}", pointer_token(k)), "unknown field");
    }
}

fn is_id(v: &Value) -> bool {
    v.as_str().is_some_and(|v| ID.is_match(v))
}

fn has_word(f: &Value, v: &Value) -> bool {
    v.is_string() && arr(f, "words").contains(v)
}

/// The names in a list of strings, `", "` between them.
fn names(f: &Value, key: &str) -> String {
    let list: Vec<&str> = arr(f, key).iter().filter_map(Value::as_str).collect();
    list.join(", ")
}

fn check_number(out: &mut Problems, v: &Value, f: &Value, path: &str) {
    let (lo, hi) = (
        f["min"].as_f64().unwrap_or(0.0),
        f["max"].as_f64().unwrap_or(0.0),
    );
    if whole_in(v, lo, hi) || has_word(f, v) {
        return;
    }
    let number = format!("a whole number from {lo} to {hi}");
    let parts = arr(f, "parts");
    if let Some(o) = v.as_object().filter(|o| {
        !parts.is_empty()
            && o.len() == parts.len()
            && parts
                .iter()
                .all(|p| p.as_str().is_some_and(|p| o.contains_key(p)))
    }) {
        for p in parts.iter().filter_map(Value::as_str) {
            if !whole_in(&o[p], lo, hi) {
                put(out, format!("{path}/{p}"), format!("must be {number}"));
            }
        }
        return;
    }
    let words = match names(f, "words") {
        w if w.is_empty() => w,
        w => format!("{w} or "),
    };
    let each = match names(f, "parts") {
        p if p.is_empty() => p,
        p => format!(", or one for each of {p}"),
    };
    put(out, path, format!("must be {words}{number}{each}"));
}

fn is_listed(list: &str, id: &Value) -> bool {
    id.is_string() && arr(&SPEC, list).iter().any(|c| &c["id"] == id)
}

fn is_block_color(v: &Value, f: &Value) -> bool {
    let one = |c: &Value| is_color(c) || is_listed("colors", c);
    match v {
        Value::String(_) => one(v) || has_word(f, v),
        Value::Object(o) => o.len() == 2 && one(&v["dark"]) && one(&v["light"]),
        _ => false,
    }
}

fn check_field(
    out: &mut Problems,
    v: &Value,
    f: &Value,
    path: &str,
    picture: &mut PictureCheck<'_>,
) {
    let max = f["max"].as_u64().unwrap_or(0) as usize;
    let problem = match s(f, "type") {
        "number" => return check_number(out, v, f, path),
        "list" => {
            let Some(list) = v.as_array() else {
                return put(out, path, "must be a list");
            };
            if list.len() > max {
                put(out, path, format!("at most {max} entries allowed"));
            }
            let item = f["item"].as_object().expect("a list's item");
            for (i, entry) in list.iter().take(max).enumerate() {
                check_object(out, entry, &[item], &format!("{path}/{i}"), picture);
            }
            return;
        }
        "image" | "media" => return out.extend(picture(path, f, v)),
        "text" => field_problem(Field::Text(max), v, false),
        "bool" => field_problem(Field::Bool, v, false),
        // An emptied field is one that isn't filled in yet, not a wrong one.
        "https" | "date" | "discordInvite" | "discordServer" if v == "" => None,
        "https" => field_problem(Field::Https, v, false),
        "date" => field_problem(Field::At, v, false),
        "discordInvite" => field_problem(Field::Invite, v, false),
        "discordServer" => field_problem(Field::ServerId, v, false),
        "choice" => (!arr(f, "choices").iter().any(|c| &c["id"] == v))
            .then(|| "must be one of the choices".into()),
        "color" => (!is_block_color(v, f)).then(|| {
            let words: String = arr(f, "words")
                .iter()
                .filter_map(Value::as_str)
                .map(|w| format!("{w}, "))
                .collect();
            format!("must be {words}a #rrggbb colour, a launcher colour or {{dark, light}}")
        }),
        "font" => {
            let known = v.as_str().is_some_and(|v| FONT_IDS.contains(v)) || is_listed("fonts", v);
            (!known).then(|| "unknown font".into())
        }
        // A missing or wrong address only leaves the link out of the launcher, so it is not refused here.
        "link" => match v.as_str() {
            Some(link) if link.chars().count() <= MAX_URL_LENGTH => None,
            _ => Some(format!(
                "must be a link of at most {MAX_URL_LENGTH} characters"
            )),
        },
        "launchOption" => (!is_id(v)).then(|| "must be the id of a launch option".into()),
        // A type in the data that isn't checked here must not let anything through.
        other => Some(format!("no check for the type {other}")),
    };
    if let Some(message) = problem {
        put(out, path, message);
    }
}

/// The fields of `o` that `defs` describe; unknown ones are the caller's.
fn check_fields(
    out: &mut Problems,
    o: &Map<String, Value>,
    defs: &[&Map<String, Value>],
    path: &str,
    picture: &mut PictureCheck<'_>,
) {
    for (key, f) in defs.iter().copied().flatten() {
        match o.get(key) {
            Some(v) => check_field(out, v, f, &format!("{path}/{key}"), picture),
            None if flag(f, "required") => put(out, format!("{path}/{key}"), REQUIRED),
            None => {}
        }
    }
}

/// `v` as an object of exactly the fields in `defs`.
fn check_object(
    out: &mut Problems,
    v: &Value,
    defs: &[&Map<String, Value>],
    path: &str,
    picture: &mut PictureCheck<'_>,
) {
    let Some(o) = v.as_object() else {
        return put(out, path, "must be an object");
    };
    unknown_fields(
        out,
        o,
        path,
        defs.iter().flat_map(|d| d.keys()).map(String::as_str),
    );
    check_fields(out, o, defs, path, picture);
}

/// Every setting of a block type: the common frame's, then its own.
fn settings_of(ty: &'static Value) -> Vec<(&'static str, &'static Value)> {
    let frame = fields("frame")
        .iter()
        .filter(|(key, _)| ty["frame"] != false && !arr(ty, "without").iter().any(|w| w == *key));
    let own = ty["settings"].as_object().into_iter().flatten();
    frame.chain(own).map(|(k, f)| (k.as_str(), f)).collect()
}

/// A block's `settings`; with `one_size` those of one window size, where the pictures stay the same.
fn check_settings(
    out: &mut Problems,
    settings: &Value,
    ty: &'static Value,
    path: &str,
    one_size: bool,
    picture: &mut PictureCheck<'_>,
) {
    let Some(o) = settings.as_object() else {
        return put(out, path, "must be an object");
    };
    let all = settings_of(ty);
    unknown_fields(out, o, path, all.iter().map(|(key, _)| *key));
    for (key, f) in all {
        let Some(v) = o.get(key) else { continue };
        let path = format!("{path}/{key}");
        if one_size && matches!(s(f, "type"), "image" | "media") {
            put(out, path, "is the same in every window size");
        } else {
            check_field(out, v, f, &path, picture);
        }
    }
}

/// One walk through the arrangement of a window size.
struct Walk<'a, 'b, 'p> {
    out: &'b mut Problems,
    picture: &'b mut PictureCheck<'p>,
    /// Every block of the launcher with its type's id and description.
    types: &'b BTreeMap<&'a str, (&'a str, &'static Value)>,
    placed: BTreeSet<&'a str>,
    /// Containers that hold a block which shows for every game, in any size.
    holds: &'b mut BTreeSet<&'a str>,
    in_title_bar: bool,
}

impl<'a> Walk<'a, '_, '_> {
    fn put(&mut self, path: impl Into<String>, message: impl Into<String>) {
        put(self.out, path, message);
    }

    fn layout(&mut self, o: &'a Map<String, Value>, path: &str, parents: &[&'a str]) {
        if let Some(layout) = o.get("layout") {
            let path = format!("{path}/layout");
            check_object(self.out, layout, &[fields("layout")], &path, self.picture);
        }
        let Some(children) = o.get("children") else {
            return;
        };
        let path = format!("{path}/children");
        let Some(children) = children.as_array() else {
            return self.put(path, "must be a list of blocks");
        };
        let max = limit("children");
        if children.len() > max {
            self.put(path.as_str(), format!("at most {max} blocks here"));
        }
        for (i, c) in children.iter().take(max).enumerate() {
            self.node(c, &format!("{path}/{i}"), parents);
        }
    }

    fn node(&mut self, node: &'a Value, path: &str, parents: &[&'a str]) {
        let Some(o) = node.as_object() else {
            return self.put(path, "must be an object");
        };
        let id = o.get("id");
        let known = id
            .and_then(Value::as_str)
            .and_then(|id| self.types.get(id).map(|t| (id, t.1)));
        let Some((id, ty)) = known else {
            let message = match id {
                None => REQUIRED,
                Some(_) => "not a block of this launcher",
            };
            return self.put(format!("{path}/id"), message);
        };
        if !self.placed.insert(id) {
            return self.put(format!("{path}/id"), "is placed twice");
        }
        if flag(ty, "everyGame") {
            self.holds.extend(parents);
        }
        let container = flag(ty, "container");
        let depth = limit("depth");
        if container && parents.len() >= depth {
            return self.put(path, format!("containers can be at most {depth} deep"));
        }
        if self.in_title_bar && !flag(ty, "titleBar") {
            self.put(format!("{path}/id"), "doesn't fit in the title bar");
        }
        let mut defs = vec![fields("placement")];
        defs.extend(ty["placement"].as_object());
        let own = ["id", "settings", "free", "layout", "children"];
        let common = defs.iter().flat_map(|d| d.keys()).map(String::as_str);
        unknown_fields(self.out, o, path, own.into_iter().chain(common));
        check_fields(self.out, o, &defs, path, self.picture);
        if let Some(settings) = o.get("settings") {
            let path = format!("{path}/settings");
            check_settings(self.out, settings, ty, &path, true, self.picture);
        }
        if let Some(free) = o.get("free") {
            let path = format!("{path}/free");
            if self.in_title_bar {
                self.put(path, "can't be placed freely in the title bar");
            } else {
                check_object(self.out, free, &[fields("free")], &path, self.picture);
            }
        }
        if container {
            let mut parents = parents.to_vec();
            parents.push(id);
            return self.layout(o, path, &parents);
        }
        if o.contains_key("layout") {
            self.put(format!("{path}/layout"), "only a container has a layout");
        }
        if o.contains_key("children") {
            self.put(format!("{path}/children"), "only a container holds blocks");
        }
    }

    /// The page, or the title bar.
    fn area(&mut self, area: &'a Value, path: &str, in_title_bar: bool) {
        self.in_title_bar = in_title_bar;
        let Some(o) = area.as_object() else {
            return self.put(path, "must be an object");
        };
        let own = fields("area");
        let known = own.keys().map(String::as_str);
        unknown_fields(self.out, o, path, known.chain(["layout", "children"]));
        check_fields(self.out, o, &[own], path, self.picture);
        self.layout(o, path, &[]);
    }

    fn size(&mut self, id: &str, size: &'a Value, path: &str) {
        let Some(o) = size.as_object() else {
            return self.put(path, "must be an object");
        };
        let known = ["window", "behindTitleBar", "settings", "titleBar", "page"];
        unknown_fields(self.out, o, path, known);
        if let Some(window) = o.get("window") {
            let limits = SPEC["windows"][id].as_object().expect(id);
            let path = format!("{path}/window");
            check_object(self.out, window, &[limits], &path, self.picture);
        }
        if o.get("behindTitleBar").is_some_and(|b| !b.is_boolean()) {
            self.put(format!("{path}/behindTitleBar"), "must be a boolean");
        }
        if let Some(settings) = o.get("settings") {
            let path = format!("{path}/settings");
            check_object(self.out, settings, &[fields("page")], &path, self.picture);
        }
        if let Some(bar) = o.get("titleBar") {
            self.area(bar, &format!("{path}/titleBar"), true);
        }
        match o.get("page") {
            Some(page) => self.area(page, &format!("{path}/page"), false),
            None => self.put(format!("{path}/page"), REQUIRED),
        }
    }
}

fn check_shown_for(
    out: &mut Problems,
    games: &Value,
    ty: Option<&Value>,
    path: &str,
    ids: Option<&[&str]>,
) {
    if ty.is_some_and(|t| flag(t, "everyGame")) {
        return put(out, path, "this block shows for every game");
    }
    let Some(games) = games.as_array() else {
        return put(out, path, "must be a list of games");
    };
    if games.is_empty() {
        put(out, path, "needs at least one game");
    }
    if games.len() > MAX_GAMES {
        put(out, path, format!("at most {MAX_GAMES} games"));
    }
    let mut seen = BTreeSet::new();
    for (i, g) in games.iter().take(MAX_GAMES).enumerate() {
        let message = match g.as_str().filter(|g| ID.is_match(g)) {
            None => "not a valid game id",
            Some(g) if ids.is_some_and(|ids| !ids.contains(&g)) => "not a game of this launcher",
            Some(g) if !seen.insert(g) => "is listed twice",
            Some(_) => continue,
        };
        put(out, format!("{path}/{i}"), message);
    }
}

/// Checks every block; gives those of a known type, each with its type's id and description.
fn check_blocks<'a>(
    out: &mut Problems,
    blocks: &'a Map<String, Value>,
    path: &str,
    ctx: &BlocksContext<'_>,
    picture: &mut PictureCheck<'_>,
) -> BTreeMap<&'a str, (&'a str, &'static Value)> {
    let max = limit("blocks");
    if blocks.len() > max {
        put(out, path, format!("at most {max} blocks"));
    }
    let types = fields("types");
    let mut known = BTreeMap::new();
    for (id, block) in blocks {
        let p = format!("{path}/{}", pointer_token(id));
        if !ID.is_match(id) {
            put(out, p, "not a valid block id");
            continue;
        }
        let Some(o) = block.as_object() else {
            put(out, p, "must be an object");
            continue;
        };
        unknown_fields(out, o, &p, ["type", "name", "games", "settings"]);
        let type_id = o.get("type");
        let ty = type_id
            .and_then(Value::as_str)
            .and_then(|t| types.get(t).map(|d| (t, d)));
        match (ty, type_id) {
            (Some(ty), _) => {
                known.insert(id.as_str(), ty);
            }
            (None, None) => put(out, format!("{p}/type"), REQUIRED),
            (None, Some(_)) => put(out, format!("{p}/type"), "unknown block type"),
        }
        if let Some(m) = o
            .get("name")
            .and_then(|n| field_problem(Field::Text(limit("name")), n, false))
        {
            put(out, format!("{p}/name"), m);
        }
        let ty = ty.map(|t| t.1);
        if let Some(games) = o.get("games") {
            check_shown_for(out, games, ty, &format!("{p}/games"), ctx.game_ids);
        }
        if let (Some(ty), Some(settings)) = (ty, o.get("settings")) {
            let path = format!("{p}/settings");
            check_settings(out, settings, ty, &path, false, picture);
        }
    }
    for (t, d) in types {
        if let Some(max) = d["max"].as_u64() {
            if known.values().filter(|(k, _)| k == t).count() as u64 > max {
                put(out, path, format!("at most {max} {}", s(d, "label")));
            }
        }
    }
    known
}

/// Whether objects and lists in `v` sit in one another more than `levels` deep.
fn is_deeper(v: &Value, levels: usize) -> bool {
    match v {
        Value::Array(list) => levels == 0 || list.iter().any(|x| is_deeper(x, levels - 1)),
        Value::Object(o) => levels == 0 || o.values().any(|x| is_deeper(x, levels - 1)),
        _ => false,
    }
}

/// `(path, message)` for each problem of a `blocks` value, with paths under `base` (`/values/page`).
pub fn blocks_problems(
    value: &Value,
    base: &str,
    ctx: &BlocksContext<'_>,
    picture: &mut PictureCheck<'_>,
) -> Problems {
    let Some(o) = value.as_object() else {
        return vec![(base.into(), "must be an object of blocks".into())];
    };
    // Before anything that walks the whole value.
    if is_deeper(value, limit("nesting")) {
        return vec![(base.into(), "is nested too deeply".into())];
    }
    let bytes = limit("bytes");
    if value.to_string().len() > bytes {
        return vec![(base.into(), format!("is larger than {} KB", bytes / 1024))];
    }
    let mut out = Problems::new();
    unknown_fields(&mut out, o, base, ["start", "settings", "blocks", "sizes"]);
    match o.get("start") {
        None => put(&mut out, format!("{base}/start"), REQUIRED),
        Some(start) if !is_id(start) => put(&mut out, format!("{base}/start"), "must be an id"),
        Some(_) => {}
    }
    if let Some(settings) = o.get("settings") {
        let path = format!("{base}/settings");
        check_object(&mut out, settings, &[fields("page")], &path, picture);
    }

    let path = format!("{base}/blocks");
    let blocks = o.get("blocks");
    let types = match blocks {
        None => {
            put(&mut out, path, REQUIRED);
            BTreeMap::new()
        }
        Some(Value::Object(blocks)) => check_blocks(&mut out, blocks, &path, ctx, picture),
        Some(_) => {
            put(&mut out, path, "must be an object of blocks");
            BTreeMap::new()
        }
    };

    let mut holds = BTreeSet::new();
    match o.get("sizes") {
        None => put(&mut out, format!("{base}/sizes"), REQUIRED),
        Some(Value::Object(sizes)) => {
            for (key, size) in sizes {
                let p = format!("{base}/sizes/{}", pointer_token(key));
                if !arr(&SPEC, "sizes").iter().any(|x| x == key) {
                    put(&mut out, p, "unknown window size");
                    continue;
                }
                let before = out.len();
                let mut walk = Walk {
                    out: &mut out,
                    picture: &mut *picture,
                    types: &types,
                    placed: BTreeSet::new(),
                    holds: &mut holds,
                    in_title_bar: false,
                };
                walk.size(key, size, &p);
                let placed = walk.placed;
                // What a player needs is judged only once the size is otherwise right: a broken part may hold it.
                if Some(key.as_str()) != ctx.size || out.len() > before {
                    continue;
                }
                let has = |t: &str| placed.iter().any(|b| types[b].0 == t);
                if !has("play") {
                    put(&mut out, p.as_str(), "needs a Play button");
                }
                if ctx.game_ids.is_some_and(|g| g.len() > 1) && !has("games") {
                    put(
                        &mut out,
                        p,
                        "needs a Game list: the launcher has several games",
                    );
                }
            }
            if let Some(size) = ctx.size.filter(|size| !sizes.contains_key(*size)) {
                put(&mut out, format!("{base}/sizes/{size}"), REQUIRED);
            }
        }
        Some(_) => put(
            &mut out,
            format!("{base}/sizes"),
            "must be an object of window sizes",
        ),
    }
    for id in holds {
        if blocks.is_some_and(|b| b[id].get("games").is_some()) {
            put(
                &mut out,
                format!("{base}/blocks/{id}/games"),
                "holds a block that shows for every game",
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every type in the data has a check: a new one that isn't handled here would refuse every value.
    #[test]
    fn every_field_type_has_a_check() {
        fn walk(v: &Value) {
            for f in v.as_object().unwrap().values() {
                let mut out = Problems::new();
                check_field(&mut out, &Value::Null, f, "", &mut |_, _, _| vec![]);
                assert!(!out.iter().any(|p| p.1.starts_with("no check")), "{f}");
                if let Some(item) = f.get("item") {
                    walk(item);
                }
            }
        }
        for group in ["page", "area", "layout", "placement", "free", "frame"] {
            walk(&SPEC[group]);
        }
        for t in fields("types").values() {
            walk(&t["settings"]);
            if let Some(placement) = t.get("placement") {
                walk(placement);
            }
        }
    }
}
