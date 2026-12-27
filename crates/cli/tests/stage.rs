//! Staging: a copy of the template with the generated files (via `scripts/generate.mjs`), icons and Tauri
//! overrides. Ported from the kit's `templates/tests/test_stage.py`, against the `mini-template` fixture.

use ludix_cli::build::{make_icons, overrides, remove_stage, stage, BuildError, StageOptions};
use ludix_spec::template::{resolve, Resolved};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn mini() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini-template")
}

/// False (with the reason printed) when `node` is missing: staging runs the template's `generate.mjs`.
fn have_node() -> bool {
    let ok = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("skipped: node is not on PATH");
    }
    ok
}

/// The mini config in its own folder (images copied along), `system` fields overridden, `values` edited.
fn write_config(root: &Path, system: Value, edit: impl FnOnce(&mut Value)) -> PathBuf {
    let dir = root.join("cfg");
    std::fs::create_dir_all(&dir).unwrap();
    let mut config: Value =
        serde_json::from_str(&std::fs::read_to_string(mini().join("ok.json")).unwrap()).unwrap();
    for (k, v) in system.as_object().unwrap() {
        config["system"][k] = v.clone();
    }
    edit(&mut config["values"]);
    for f in ["icon.png", "logo.png"] {
        std::fs::copy(mini().join(f), dir.join(f)).unwrap();
    }
    let path = dir.join("config.json");
    std::fs::write(&path, config.to_string()).unwrap();
    path
}

fn opts(sign: bool, pubkey: Option<&str>) -> StageOptions {
    StageOptions {
        version: "1.2.3".into(),
        updater_pubkey: pubkey.map(str::to_string),
        sign,
    }
}

struct Staged {
    _tmp: TempDir,
    dir: PathBuf,
    resolved: Resolved,
    cfg: PathBuf,
}

fn staged_with(
    template: &Path,
    system: Value,
    edit: impl FnOnce(&mut Value),
    o: StageOptions,
) -> Staged {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = write_config(tmp.path(), system, edit);
    let resolved = resolve(template, &cfg).unwrap();
    let dir = tmp.path().join("stage");
    stage(&resolved, template, &dir, &o).unwrap();
    Staged {
        _tmp: tmp,
        dir,
        resolved,
        cfg,
    }
}

fn staged() -> Staged {
    staged_with(&mini(), json!({}), |_| {}, opts(true, Some("PUBKEY")))
}

fn build_json(s: &Staged) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(s.dir.join("src-tauri/ludix.build.json")).unwrap(),
    )
    .unwrap()
}

fn tauri_conf() -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(mini().join("src-tauri/tauri.conf.json")).unwrap(),
    )
    .unwrap()
}

/// The sizes in an `.ico` directory (a width byte of 0 is 256), checking each entry is square.
fn ico_sizes(path: &Path) -> std::collections::BTreeSet<u32> {
    let d = std::fs::read(path).unwrap();
    assert_eq!(
        (
            u16::from_le_bytes([d[0], d[1]]),
            u16::from_le_bytes([d[2], d[3]])
        ),
        (0, 1)
    );
    let count = u16::from_le_bytes([d[4], d[5]]) as usize;
    (0..count)
        .map(|i| {
            let (w, h) = (d[6 + 16 * i], d[7 + 16 * i]);
            let size = |b: u8| if b == 0 { 256 } else { u32::from(b) };
            assert_eq!(size(w), size(h));
            size(w)
        })
        .collect()
}

#[test]
fn stage_writes_baked_config() {
    if !have_node() {
        return;
    }
    let s = staged();
    let baked: Value = serde_json::from_str(
        &std::fs::read_to_string(s.dir.join("src-tauri/launcher.config.json")).unwrap(),
    )
    .unwrap();
    let mut values = s.resolved.values.clone();
    let lo = values
        .as_object_mut()
        .unwrap()
        .remove("launchOptions")
        .unwrap();
    for k in ["appIcon", "logo"] {
        values.as_object_mut().unwrap().remove(k);
    }
    assert_eq!(
        baked,
        json!({ "template": { "id": "mini", "version": "1.0.0" }, "values": values, "system": s.resolved.system,
                "launchOptions": lo })
    );
    assert_eq!(baked["values"]["accent"], "#ff8800");
}

#[test]
fn stage_writes_ts_module_and_copies_images() {
    if !have_node() {
        return;
    }
    let s = staged();
    let ts = std::fs::read_to_string(s.dir.join("src/generated/config.ts")).unwrap();
    assert!(ts.contains(r#""serverName": "Mini Server""#), "{ts}");
    assert!(
        ts.contains(r#"import logo from "./assets/logo.png";"#),
        "{ts}"
    );
    let assets = s.dir.join("src/generated/assets");
    let names: Vec<_> = std::fs::read_dir(&assets)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["logo.png"]);
    assert_eq!(
        std::fs::read(assets.join("logo.png")).unwrap(),
        std::fs::read(s.cfg.parent().unwrap().join("logo.png")).unwrap()
    );
}

#[test]
fn stage_tauri_overrides() {
    if !have_node() {
        return;
    }
    let s = staged();
    let o = build_json(&s);
    assert_eq!(o["productName"], "Mini Server");
    assert_eq!(o["mainBinaryName"], "Mini Server");
    assert_eq!(o["version"], "1.2.3");
    assert_eq!(o["identifier"], "gg.ludix.l.prj-dev-mini");
    let windows = o["app"]["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0]["title"], "Mini Server");
    assert_eq!(windows[0]["label"], "main");
    assert_eq!(windows[0]["decorations"], false);
    assert_eq!(
        o["bundle"]["icon"],
        json!([
            "icons/32x32.png",
            "icons/128x128.png",
            "icons/128x128@2x.png",
            "icons/icon.ico"
        ])
    );
    for icon in o["bundle"]["icon"].as_array().unwrap() {
        assert!(
            s.dir
                .join("src-tauri")
                .join(icon.as_str().unwrap())
                .is_file(),
            "{icon}"
        );
    }
    assert_eq!(o["bundle"]["windows"]["nsis"]["installMode"], "currentUser");
    // ldx signs the bundle itself (`ldx launcher sign`), so tauri never makes updater artifacts.
    assert_eq!(o["bundle"]["createUpdaterArtifacts"], false);
    let updater = &o["plugins"]["updater"];
    assert_eq!(
        updater["endpoints"],
        json!(["https://cdn.example.com/p/prj_dev_mini/launcher/live.json"])
    );
    assert_eq!(updater["pubkey"], "PUBKEY");
    assert_eq!(updater["dangerousInsecureTransportProtocol"], false);
    let csp = o["app"]["security"]["csp"].as_str().unwrap();
    assert!(
        csp.ends_with("connect-src ipc: http://ipc.localhost"),
        "{csp}"
    );
    assert!(
        csp.contains("default-src 'self'") && !format!("{csp} ").contains(" http: "),
        "{csp}"
    );
    assert_eq!(o["build"]["beforeBuildCommand"], "");
}

#[test]
fn stage_tauri_overrides_without_key_on_a_loopback_cdn() {
    if !have_node() {
        return;
    }
    let s = staged_with(
        &mini(),
        json!({ "cdn": "http://localhost:9000/public/", "launcher": { "project": "p_q", "channel": "be ta" } }),
        |_| {},
        opts(false, None),
    );
    let o = build_json(&s);
    assert_eq!(o["bundle"]["createUpdaterArtifacts"], false);
    let updater = &o["plugins"]["updater"];
    assert_eq!(updater["pubkey"], ""); // never the template's placeholder
    assert_eq!(
        updater["endpoints"],
        json!(["http://localhost:9000/public/p/p_q/launcher/be%20ta.json"])
    );
    assert_eq!(updater["dangerousInsecureTransportProtocol"], true);
    assert!(o["app"]["security"]["csp"]
        .as_str()
        .unwrap()
        .ends_with("connect-src ipc: http://ipc.localhost"));
}

#[test]
fn stage_rewrites_cargo_path_dependencies() {
    if !have_node() {
        return;
    }
    let s = staged();
    let cargo = std::fs::read_to_string(s.dir.join("src-tauri/Cargo.toml")).unwrap();
    let launcher =
        std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../ludix-launcher"))
            .unwrap();
    let launcher = launcher
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    assert!(
        cargo.contains(&format!(r#"path = "{launcher}""#)),
        "{cargo}"
    );
    assert!(!cargo.contains("../"), "{cargo}");
}

#[test]
fn icons_generated() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("icon.png");
    image::RgbaImage::from_pixel(512, 512, image::Rgba([200, 10, 10, 255]))
        .save(&src)
        .unwrap();
    let out = tmp.path().join("icons");
    let written = make_icons(&src, &out).unwrap();
    assert_eq!(written.len(), 5);
    assert_eq!(
        ico_sizes(&out.join("icon.ico")),
        [16, 24, 32, 48, 64, 128, 256].into_iter().collect()
    );
    for (name, size) in [
        ("32x32.png", 32),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
        ("icon.png", 512),
    ] {
        assert_eq!(
            image::image_dimensions(out.join(name)).unwrap(),
            (size, size),
            "{name}"
        );
    }
}

#[test]
fn stage_icons_come_from_the_config() {
    if !have_node() {
        return;
    }
    let s = staged();
    let icons = s.dir.join("src-tauri/icons");
    assert!(
        ico_sizes(&icons.join("icon.ico")).is_superset(&[16, 32, 48, 256].into_iter().collect())
    );
    assert!(!icons.join("icon.icns").exists()); // the template's own icons are gone
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for e in walkdir::WalkDir::new(root).sort_by_file_name() {
        let e = e.unwrap();
        if e.file_type().is_file() {
            out.push((
                e.path()
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read(e.path()).unwrap(),
            ));
        }
    }
    out
}

#[test]
fn stage_leaves_template_untouched_and_replaces_an_old_stage() {
    if !have_node() {
        return;
    }
    let before = tree(&mini());
    let tmp = tempfile::tempdir().unwrap();
    let cfg = write_config(tmp.path(), json!({}), |_| {});
    let resolved = resolve(&mini(), &cfg).unwrap();
    let dir = tmp.path().join("stage");
    std::fs::create_dir_all(dir.join("leftover")).unwrap();
    std::fs::write(dir.join(".ludix-stage"), "").unwrap(); // an earlier stage
    stage(&resolved, &mini(), &dir, &opts(false, None)).unwrap();
    assert_eq!(tree(&mini()), before);
    assert!(!dir.join("leftover").exists());
    assert!(dir.join("template.json").is_file());
}

#[test]
fn stage_reports_generate_failure() {
    if !have_node() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let cfg = write_config(tmp.path(), json!({}), |_| {});
    let resolved = resolve(&mini(), &cfg).unwrap();
    std::fs::remove_file(cfg.parent().unwrap().join("logo.png")).unwrap(); // gone after the check
    let err = stage(
        &resolved,
        &mini(),
        &tmp.path().join("stage"),
        &opts(false, None),
    )
    .unwrap_err();
    assert_eq!(err.exit_code(), 4);
    match err {
        BuildError::Failed(m) => assert!(m.contains("generate.mjs") && m.contains("logo"), "{m}"),
        e => panic!("{e:?}"),
    }
}

#[test]
fn insecure_transport_only_for_a_loopback_cdn() {
    if !have_node() {
        return;
    }
    for (cdn, flag) in [
        ("http://localhost:9000/public", true),
        ("http://127.0.0.1:9000", true),
        ("https://cdn.example.com", false),
    ] {
        let s = staged_with(&mini(), json!({ "cdn": cdn }), |_| {}, opts(false, None));
        assert_eq!(
            build_json(&s)["plugins"]["updater"]["dangerousInsecureTransportProtocol"],
            flag,
            "{cdn}"
        );
    }
}

fn resolved_with(edit: impl FnOnce(&mut Value)) -> (TempDir, Resolved) {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = write_config(tmp.path(), json!({}), edit);
    let r = resolve(&mini(), &cfg).unwrap();
    (tmp, r)
}

#[test]
fn insecure_transport_never_for_a_remote_http_cdn() {
    // resolve() refuses this config; overrides() must not grant the flag even if it gets one.
    let (_t, mut r) = resolved_with(|_| {});
    r.system["cdn"] = json!("http://cdn.customer.com");
    let o = overrides(&r, &tauri_conf(), "1.0.0", Some("K")).unwrap();
    assert_eq!(
        o["plugins"]["updater"]["dangerousInsecureTransportProtocol"],
        false
    );
}

/// A copy of the mini template with a real `node_modules` holding files that must survive every stage removal.
fn template_with_node_modules(root: &Path) -> PathBuf {
    let tpl = root.join("tpl");
    for e in walkdir::WalkDir::new(mini()) {
        let e = e.unwrap();
        let to = tpl.join(e.path().strip_prefix(mini()).unwrap());
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&to).unwrap();
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
    std::fs::create_dir_all(tpl.join("node_modules/pkg")).unwrap();
    std::fs::write(tpl.join("node_modules/marker"), "keep me").unwrap();
    std::fs::write(tpl.join("node_modules/pkg/index.js"), "// keep me too").unwrap();
    tpl
}

fn node_modules_intact(tpl: &Path) -> bool {
    std::fs::read_to_string(tpl.join("node_modules/marker")).is_ok_and(|s| s == "keep me")
        && tpl.join("node_modules/pkg/index.js").is_file()
}

#[test]
fn remove_stage_keeps_the_template_node_modules() {
    if !have_node() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let tpl = template_with_node_modules(tmp.path());
    let cfg = write_config(tmp.path(), json!({}), |_| {});
    let dir = tmp.path().join("stage");
    stage(
        &resolve(&tpl, &cfg).unwrap(),
        &tpl,
        &dir,
        &opts(false, None),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("node_modules/marker")).unwrap(),
        "keep me"
    ); // linked, not copied
    remove_stage(&dir).unwrap();
    assert!(!dir.exists());
    assert!(node_modules_intact(&tpl));
}

#[test]
fn restage_over_a_kept_stage_keeps_the_template_node_modules() {
    if !have_node() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let tpl = template_with_node_modules(tmp.path());
    let cfg = write_config(tmp.path(), json!({}), |_| {});
    let resolved = resolve(&tpl, &cfg).unwrap();
    let dir = tmp.path().join("stage");
    stage(&resolved, &tpl, &dir, &opts(false, None)).unwrap(); // as left by --keep-stage
    stage(&resolved, &tpl, &dir, &opts(false, None)).unwrap(); // the next build replaces it
    assert!(node_modules_intact(&tpl));
    assert!(dir.join("node_modules/marker").is_file());
}

#[test]
fn window_title_keeps_the_server_name_punctuation() {
    let (_t, r) = resolved_with(|v| v["serverName"] = json!(r#"Mini: Reborn? <"Classic">"#));
    let o = overrides(&r, &tauri_conf(), "1.0.0", Some("K")).unwrap();
    assert_eq!(
        o["app"]["windows"][0]["title"],
        r#"Mini: Reborn? <"Classic">"#
    );
    // Tauri refuses / \ : * ? " < > | in productName (and they are illegal in file names)
    assert_eq!(o["productName"], "Mini Reborn Classic");
    assert_eq!(o["mainBinaryName"], "Mini Reborn Classic");
}

#[test]
fn csp_allows_cdn_images() {
    for (cdn, origin) in [
        ("https://cdn.ludix.gg", "https://cdn.ludix.gg"),
        ("http://localhost:9000/public", "http://localhost:9000"),
    ] {
        let (_t, mut r) = resolved_with(|_| {});
        r.system["cdn"] = json!(cdn);
        let o = overrides(&r, &tauri_conf(), "1.0.0", None).unwrap();
        let csp = o["app"]["security"]["csp"].as_str().unwrap();
        assert!(
            csp.contains(&format!("img-src 'self' data: {origin}")),
            "{csp}"
        );
        assert!(
            csp.ends_with("connect-src ipc: http://ipc.localhost"),
            "{csp}"
        );
    }
}

fn overrides_with(window_size: Option<&str>) -> Value {
    let (_t, mut r) = resolved_with(|_| {});
    match window_size {
        Some(w) => r.values["windowSize"] = json!(w),
        None => {
            r.values.as_object_mut().unwrap().remove("windowSize");
        }
    }
    overrides(&r, &tauri_conf(), "1.0.0", Some("K")).unwrap()
}

#[test]
fn window_size_compact_sets_a_fixed_window() {
    let o = overrides_with(Some("compact"));
    let w = &o["app"]["windows"][0];
    assert_eq!(
        (w["width"].as_u64(), w["height"].as_u64()),
        (Some(960), Some(550))
    );
    assert_eq!(w["resizable"], false);
    assert_eq!(w["maximizable"], false);
    assert!(w.get("minWidth").is_none() && w.get("minHeight").is_none());
    assert_eq!(w["label"], "main");
    assert_eq!(w["title"], "Mini Server");
}

#[test]
fn window_size_standard() {
    let o = overrides_with(Some("standard"));
    let w = &o["app"]["windows"][0];
    assert_eq!(
        (w["width"].as_u64(), w["height"].as_u64()),
        (Some(1100), Some(688))
    );
    assert_eq!(w["resizable"], true);
    assert_eq!(w["maximizable"], true);
    assert_eq!(
        (w["minWidth"].as_u64(), w["minHeight"].as_u64()),
        (Some(1000), Some(625))
    );
}

#[test]
fn window_size_mini_sets_a_fixed_near_square_window() {
    let o = overrides_with(Some("mini"));
    let w = &o["app"]["windows"][0];
    assert_eq!(
        (w["width"].as_u64(), w["height"].as_u64()),
        (Some(560), Some(480))
    );
    assert_eq!(w["resizable"], false);
    assert_eq!(w["maximizable"], false);
    assert!(w.get("minWidth").is_none() && w.get("minHeight").is_none());
}

#[test]
fn window_size_wide() {
    let o = overrides_with(Some("wide"));
    let w = &o["app"]["windows"][0];
    assert_eq!(
        (w["width"].as_u64(), w["height"].as_u64()),
        (Some(1280), Some(760))
    );
    assert_eq!(w["resizable"], true);
    assert_eq!(w["maximizable"], true);
    assert_eq!(
        (w["minWidth"].as_u64(), w["minHeight"].as_u64()),
        (Some(1100), Some(650))
    );
}

#[test]
fn a_template_with_a_fixed_window_stays_fixed_at_every_size() {
    let mut conf = tauri_conf();
    conf["app"]["windows"][0]["resizable"] = json!(false);
    for (size, width) in [
        ("standard", 1100),
        ("compact", 960),
        ("wide", 1280),
        ("mini", 560),
    ] {
        let (_t, mut r) = resolved_with(|_| {});
        r.values["windowSize"] = json!(size);
        let o = overrides(&r, &conf, "1.0.0", Some("K")).unwrap();
        let w = &o["app"]["windows"][0];
        assert_eq!(w["width"], width, "{size}");
        assert_eq!(w["resizable"], false, "{size}");
        assert_eq!(w["maximizable"], false, "{size}");
        assert!(
            w.get("minWidth").is_none() && w.get("minHeight").is_none(),
            "{size}"
        );
    }
}

#[test]
fn a_page_of_blocks_may_set_the_window() {
    let mut conf = tauri_conf();
    conf["app"]["windows"][0]["resizable"] = json!(false);
    let built = |size: &str, page: Value| {
        let (_t, mut r) = resolved_with(|_| {});
        let options = r.template["options"].as_array_mut().unwrap();
        options.push(json!({ "key": "page", "type": "blocks", "label": "Page" }));
        r.values["windowSize"] = json!(size);
        r.values["page"] = page;
        let o = overrides(&r, &conf, "1.0.0", Some("K")).unwrap();
        let w = o["app"]["windows"][0].clone();
        assert_eq!((&w["resizable"], w.get("minWidth")), (&json!(false), None));
        (w["width"].as_u64().unwrap(), w["height"].as_u64().unwrap())
    };
    let page = json!({ "sizes": {
        "large": { "window": { "width": 1240, "height": 700 } },
        "mini": { "window": { "height": 640 } },
        "compact": {}
    } });
    assert_eq!(built("standard", page.clone()), (1240, 700));
    assert_eq!(built("wide", page.clone()), (1240, 700));
    assert_eq!(built("mini", page.clone()), (560, 640));
    assert_eq!(built("compact", page), (960, 550));
}

#[test]
fn window_sizes_lists_every_size() {
    assert_eq!(
        ludix_cli::build::WINDOW_SIZES,
        ["standard", "compact", "wide", "mini"]
    );
}

#[test]
fn window_size_absent_or_unknown_keeps_the_template_window() {
    for size in [None, Some("huge")] {
        let o = overrides_with(size);
        let mut w = o["app"]["windows"][0].clone();
        let mut t = tauri_conf()["app"]["windows"][0].clone();
        w.as_object_mut().unwrap().remove("title");
        t.as_object_mut().unwrap().remove("title");
        assert_eq!(w, t, "{size:?}");
    }
}

#[test]
fn identifier_and_endpoint() {
    use ludix_cli::build::{identifier, launcher_endpoint};
    assert_eq!(
        identifier("prj_dev_Aurora").unwrap(),
        "gg.ludix.l.prj-dev-aurora"
    );
    assert!(identifier("__").is_err());
    assert_eq!(
        launcher_endpoint("https://cdn.example.com/a/", "p/x", "be ta").unwrap(),
        "https://cdn.example.com/a/p/p%2Fx/launcher/be%20ta.json"
    );
}

#[test]
fn a_stage_inside_the_template_never_copies_itself() {
    if !have_node() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let tpl = template_with_node_modules(tmp.path());
    let cfg = write_config(tmp.path(), json!({}), |_| {});
    let resolved = resolve(&tpl, &cfg).unwrap();
    for inside in [".ludix-build/stage/mini", "elsewhere/stage"] {
        let dir = tpl.join(inside);
        stage(&resolved, &tpl, &dir, &opts(false, None)).unwrap();
        assert!(dir.join("template.json").is_file());
        assert!(!dir.join(".ludix-build").exists(), "{inside}");
        assert!(!dir.join(inside).exists(), "{inside}");
    }
}

#[test]
fn remove_stage_refuses_a_folder_that_is_not_a_stage() {
    let tmp = tempfile::tempdir().unwrap();
    let mine = tmp.path().join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("keep.txt"), "keep me").unwrap();
    let e = remove_stage(&mine).unwrap_err();
    assert!(e.to_string().contains("not a stage"), "{e}");
    assert!(mine.join("keep.txt").is_file());
    // An empty folder or a missing one is fine.
    let empty = tmp.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    remove_stage(&empty).unwrap();
    assert!(!empty.exists());
    remove_stage(&tmp.path().join("absent")).unwrap();
}

fn overrides_with_shape(shape: Option<&str>) -> Value {
    let (_t, mut r) = resolved_with(|_| {});
    if let Some(s) = shape {
        r.values["windowShape"] = json!(s);
    }
    overrides(&r, &tauri_conf(), "1.0.0", Some("K")).unwrap()
}

#[test]
fn window_shape_square_turns_the_shadow_off() {
    // Windows 11 rounds an undecorated window only while it has its shadow.
    let o = overrides_with_shape(Some("square"));
    assert_eq!(o["app"]["windows"][0]["shadow"], false);
}

#[test]
fn window_shape_rounded_or_absent_keeps_the_template_window() {
    for shape in [Some("rounded"), None, Some("other")] {
        let o = overrides_with_shape(shape);
        assert!(o["app"]["windows"][0].get("shadow").is_none(), "{shape:?}");
    }
}
