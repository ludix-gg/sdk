//! `ldx launcher build`: exit codes, outputs and `build.json`, with the frontend and Tauri steps done by a fake
//! `pnpm` (`tests/fake-tools/`). Ported from the kit's `templates/tests/test_build_cli.py`.

use assert_cmd::Command;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(name: &str) -> PathBuf {
    manifest().join("tests/fixtures").join(name)
}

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

fn copy_dir(from: &Path, to: &Path) {
    for e in walkdir::WalkDir::new(from) {
        let e = e.unwrap();
        let dst = to.join(e.path().strip_prefix(from).unwrap());
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&dst).unwrap();
        } else {
            std::fs::copy(e.path(), &dst).unwrap();
        }
    }
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display())),
    )
    .unwrap()
}

fn write_json(p: &Path, v: &Value) {
    std::fs::write(p, v.to_string()).unwrap();
}

/// A launcher project (a copy of a fixture with a `node_modules`), its config, and where the fakes write.
struct Proj {
    tmp: TempDir,
    dir: PathBuf,
    config: PathBuf,
}

impl Proj {
    fn template() -> Proj {
        Self::of("mini-template", |cfg| {
            let mut c = read_json(&fixture("mini-template/ok.json"));
            c["system"]["updaterPubkey"] = json!("PUBKEY");
            write_json(&cfg.join("config.json"), &c);
            for f in ["icon.png", "logo.png"] {
                std::fs::copy(fixture("mini-template").join(f), cfg.join(f)).unwrap();
            }
        })
    }

    fn plain() -> Proj {
        Self::of("mini-plain", |_| {})
    }

    fn of(name: &str, config: impl FnOnce(&Path)) -> Proj {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("proj");
        copy_dir(&fixture(name), &dir);
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::write(dir.join("node_modules/marker"), "keep me").unwrap();
        let cfg = tmp.path().join("cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        config(&cfg);
        Proj {
            config: cfg.join("config.json"),
            tmp,
            dir,
        }
    }

    fn edit_config(&self, f: impl FnOnce(&mut Value)) {
        let mut c = read_json(&self.config);
        f(&mut c);
        write_json(&self.config, &c);
    }

    fn target(&self) -> PathBuf {
        self.tmp.path().join("target")
    }

    fn out(&self) -> PathBuf {
        self.tmp.path().join("out")
    }

    fn log(&self) -> PathBuf {
        self.tmp.path().join("pnpm.log")
    }

    fn stage(&self) -> PathBuf {
        self.dir.join(".ludix-build/stage/mini")
    }

    /// `ldx launcher build <proj> --out <out>` (with `--config` for a template), the fakes first on PATH.
    fn ldx(&self, extra: &[&str]) -> Command {
        Command::from_std(self.ldx_std(extra))
    }

    /// [`Self::ldx`] as a plain process command (to spawn one and keep it running).
    fn ldx_std(&self, extra: &[&str]) -> std::process::Command {
        let mut path = vec![manifest().join("tests/fake-tools")];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let mut c = std::process::Command::new(assert_cmd::cargo::cargo_bin("ldx"));
        c.args(["launcher", "build"])
            .arg(&self.dir)
            .arg("--out")
            .arg(self.out());
        if self.dir.join("template.json").is_file() {
            c.arg("--config").arg(&self.config);
        }
        c.args(extra)
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("CARGO_TARGET_DIR", self.target())
            .env("FAKE_LOG", self.log())
            .env_remove("TAURI_SIGNING_PRIVATE_KEY")
            .env_remove("TAURI_SIGNING_PRIVATE_KEY_PASSWORD")
            .env_remove("FAKE_FAIL");
        c
    }

    fn run(&self, extra: &[&str]) -> Out {
        Out(self.ldx(extra).output().unwrap())
    }

    /// The fake pnpm's calls, in order.
    fn calls(&self) -> Vec<Value> {
        std::fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn node_modules_intact(&self) -> bool {
        std::fs::read_to_string(self.dir.join("node_modules/marker")).is_ok_and(|s| s == "keep me")
    }
}

struct Out(std::process::Output);

impl Out {
    fn code(&self) -> Option<i32> {
        self.0.status.code()
    }
    fn err(&self) -> String {
        String::from_utf8_lossy(&self.0.stderr).into_owned()
    }
}

fn argv(call: &Value) -> Vec<String> {
    call["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect()
}

fn has_seq(args: &[String], seq: &[&str]) -> bool {
    args.windows(seq.len())
        .any(|w| w.iter().zip(seq).all(|(a, b)| a == b))
}

#[test]
fn refuses_out_of_range_sdk() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let mut t = read_json(&p.dir.join("template.json"));
    t["sdk"] = json!("^9.0.0");
    write_json(&p.dir.join("template.json"), &t);
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(3), "{}", o.err());
    assert!(o.err().contains("^9.0.0"), "{}", o.err());
    assert!(!p.out().exists());
    assert!(p.calls().is_empty());
}

#[test]
fn validation_exit_2() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    p.edit_config(|c| {
        c["values"]["accent"] = json!("orange");
        c["values"].as_object_mut().unwrap().remove("serverName");
    });
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    let err = o.err();
    let lines: Vec<&str> = err.lines().collect();
    assert!(
        lines.contains(&"config:/values/accent: must be a #rrggbb colour"),
        "{err}"
    );
    assert!(
        lines.contains(&"config:/values/serverName: required value missing"),
        "{err}"
    );
    assert!(!p.out().exists());
    assert!(p.calls().is_empty());
}

#[test]
fn bad_version_exit_2() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let o = p.run(&["--version", "1.0"]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(o.err().contains("args:--version: "), "{}", o.err());
}

#[test]
fn build_json_fields_and_tauri_step() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let o = Out(p
        .ldx(&["--version", "1.0.1"])
        .env("TAURI_SIGNING_PRIVATE_KEY", "inherited, must not leak")
        .output()
        .unwrap());
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let exe = "Mini Server_1.0.1_x64-setup.exe";
    assert_eq!(
        std::fs::read(p.out().join(exe)).unwrap(),
        b"MZ fake installer"
    );

    let info = read_json(&p.out().join("build.json"));
    assert_eq!(
        info["template"],
        json!({ "id": "mini", "version": "1.0.0" })
    );
    let sha = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(std::fs::read(&p.config).unwrap()))
    };
    assert_eq!(info["configSha256"], sha);
    assert_eq!(info["sdk"]["version"], ludix_spec::SDK_VERSION);
    assert!(
        info["sdk"].get("tag").is_some() && info["sdk"].get("commit").is_some(),
        "{info}"
    );
    let started = info["startedAt"].as_str().unwrap();
    assert!(
        started.len() == 20 && started.ends_with('Z') && started.as_bytes()[10] == b'T',
        "{started}"
    );
    let durations = info["durations"].as_object().unwrap();
    assert_eq!(
        durations.keys().map(String::as_str).collect::<Vec<_>>(),
        ["configCheck", "frontend", "stage", "tauri"]
    );
    assert!(durations
        .values()
        .all(|v| v.as_f64().is_some_and(|d| d >= 0.0)));
    assert_eq!(
        info["launcher"],
        json!({ "productName": "Mini Server", "version": "1.0.1", "identifier": "gg.ludix.l.prj-dev-mini" })
    );
    assert_eq!(info["artifacts"], json!([exe]));

    let calls = p.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    let (frontend, tauri) = (argv(&calls[0]), argv(&calls[1]));
    assert!(has_seq(&frontend, &["run", "build"]), "{frontend:?}");
    assert!(frontend.contains(&"--config.verify-deps-before-run=false".to_string()));
    assert!(
        has_seq(&tauri, &["exec", "tauri", "build", "--bundles", "nsis"]),
        "{tauri:?}"
    );
    assert_eq!(
        tauri.last().map(String::as_str),
        Some("--locked"),
        "{tauri:?}"
    );
    let config = &tauri[tauri.iter().position(|a| a == "--config").unwrap() + 1];
    assert!(
        config.ends_with("ludix.build.json") && Path::new(config).is_absolute(),
        "{config}"
    );
    if cfg!(target_os = "linux") {
        assert!(
            has_seq(
                &tauri,
                &[
                    "--runner",
                    "cargo-xwin",
                    "--target",
                    "x86_64-pc-windows-msvc"
                ]
            ),
            "{tauri:?}"
        );
    } else {
        assert!(!tauri.contains(&"--runner".to_string()), "{tauri:?}");
    }
    let env = &calls[1]["env"];
    assert_eq!(
        Path::new(env["CARGO_TARGET_DIR"].as_str().unwrap()),
        p.target()
    );
    assert_eq!(env["CARGO_PROFILE_RELEASE_STRIP"], "true");
    assert!(env.get("TAURI_SIGNING_PRIVATE_KEY").is_none(), "{env}");
    // The steps ran in the stage, which is gone without --keep-stage.
    assert_eq!(
        std::fs::canonicalize(calls[1]["cwd"].as_str().unwrap()).ok(),
        None
    );
    assert!(Path::new(calls[1]["cwd"].as_str().unwrap()).ends_with(".ludix-build/stage/mini"));
    assert!(!p.stage().exists());
    assert!(p.node_modules_intact());
}

#[test]
fn keep_stage_and_default_version() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let o = p.run(&["--keep-stage"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let overrides = read_json(&p.stage().join("src-tauri/ludix.build.json"));
    assert_eq!(overrides["version"], "1.0.0"); // the template's tauri.conf.json version
    assert_eq!(overrides["bundle"]["createUpdaterArtifacts"], false);
    assert_eq!(overrides["plugins"]["updater"]["pubkey"], "PUBKEY");
    assert_eq!(
        overrides["plugins"]["deep-link"]["desktop"]["schemes"],
        json!(["ludix-prj-dev-mini"])
    );
    let hooks = overrides["bundle"]["windows"]["nsis"]["installerHooks"]
        .as_str()
        .unwrap();
    assert!(
        Path::new(hooks).is_absolute() && Path::new(hooks).is_file(),
        "{hooks}"
    );
    assert_eq!(
        read_json(&p.out().join("build.json"))["artifacts"],
        json!(["Mini Server_1.0.0_x64-setup.exe"])
    );
    assert!(p.stage().join("node_modules/marker").is_file());

    // The next build replaces the kept stage and removes it, never the template's node_modules.
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(!p.stage().exists());
    assert!(p.node_modules_intact());
}

fn key(name: &str) -> PathBuf {
    fixture("keys").join(name)
}

fn key_text(name: &str) -> String {
    std::fs::read_to_string(key(name))
        .unwrap()
        .trim()
        .to_string()
}

/// tauri-plugin-updater's check: the `.sig` against the launcher's baked public key.
fn updater_verifies(data: &[u8], sig: &str, pubkey: &str) -> bool {
    use base64::Engine;
    let b64 = |t: &str| {
        String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(t.trim())
                .unwrap(),
        )
        .unwrap()
    };
    let pk = minisign_verify::PublicKey::decode(&b64(pubkey)).unwrap();
    let sig = minisign_verify::Signature::decode(&b64(sig)).unwrap();
    pk.verify(data, &sig, true).is_ok()
}

#[test]
fn updater_key_needs_a_pubkey() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    p.edit_config(|c| {
        c["system"].as_object_mut().unwrap().remove("updaterPubkey");
    });
    let k = p.tmp.path().join("updater.key");
    std::fs::copy(key("tauri.key"), &k).unwrap();
    let o = p.run(&["--updater-key", k.to_str().unwrap()]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(o.err().contains("updaterPubkey"), "{}", o.err());
    assert!(p.calls().is_empty());
    // The key's .pub next to it stands in for a missing system.updaterPubkey.
    std::fs::copy(key("tauri.key.pub"), p.tmp.path().join("updater.key.pub")).unwrap();
    let o = p.run(&["--updater-key", k.to_str().unwrap(), "--keep-stage"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert_eq!(
        read_json(&p.stage().join("src-tauri/ludix.build.json"))["plugins"]["updater"]["pubkey"],
        key_text("tauri.key.pub")
    );
}

#[test]
fn updater_key_must_match_the_pubkey() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    // updaterPubkey is another key's
    let o = p.run(&["--updater-key", key("tauri.key").to_str().unwrap()]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(o.err().contains("does not match"), "{}", o.err());
    p.edit_config(|c| c["system"]["updaterPubkey"] = json!(key_text("tauri-pw.key.pub")));
    let o = p.run(&["--updater-key", key("tauri.key").to_str().unwrap()]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(
        o.err()
            .contains("config:/system/updaterPubkey: does not match"),
        "{}",
        o.err()
    );
    // a .pub next to the key that is not the key's
    let k = p.tmp.path().join("updater.key");
    std::fs::copy(key("tauri.key"), &k).unwrap();
    std::fs::write(p.tmp.path().join("updater.key.pub"), "OTHER").unwrap();
    p.edit_config(|c| {
        c["system"].as_object_mut().unwrap().remove("updaterPubkey");
    });
    let o = p.run(&["--updater-key", k.to_str().unwrap()]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(o.err().contains("does not match"), "{}", o.err());
    assert!(p.calls().is_empty());
    let o = p.run(&[
        "--updater-key",
        p.tmp.path().join("absent.key").to_str().unwrap(),
    ]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(o.err().contains("args:--updater-key: "), "{}", o.err());
}

#[test]
fn updater_key_signs_the_installer() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    p.edit_config(|c| c["system"]["updaterPubkey"] = json!(key_text("tauri-pw.key.pub")));
    let o = Out(p
        .ldx(&[
            "--updater-key",
            key("tauri-pw.key").to_str().unwrap(),
            "--keep-stage",
        ])
        .env("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "test")
        .output()
        .unwrap());
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let exe = "Mini Server_1.0.0_x64-setup.exe";
    let sig = std::fs::read_to_string(p.out().join(format!("{exe}.sig"))).unwrap();
    assert!(updater_verifies(
        &std::fs::read(p.out().join(exe)).unwrap(),
        &sig,
        &key_text("tauri-pw.key.pub")
    ));
    let info = read_json(&p.out().join("build.json"));
    assert_eq!(info["artifacts"], json!([exe, format!("{exe}.sig")]));
    assert!(info["durations"]["sign"].is_number(), "{info}");
    // The key never reaches Tauri: it is not asked to sign.
    let tauri = argv(&p.calls()[1]);
    let overrides = read_json(Path::new(
        &tauri[tauri.iter().position(|a| a == "--config").unwrap() + 1],
    ));
    assert_eq!(overrides["bundle"]["createUpdaterArtifacts"], false);
}

#[test]
fn wrong_key_password_exits_4_before_building() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    p.edit_config(|c| c["system"]["updaterPubkey"] = json!(key_text("tauri-pw.key.pub")));
    let o = p.run(&["--updater-key", key("tauri-pw.key").to_str().unwrap()]);
    assert_eq!(o.code(), Some(4), "{}", o.err());
    assert!(
        o.err().contains("wrong password or invalid key"),
        "{}",
        o.err()
    );
    assert!(p.calls().is_empty());
    assert!(!p.stage().exists());
}

#[test]
fn failed_step_exits_4_and_cleans_up() {
    if !have_node() {
        return;
    }
    for step in ["frontend", "tauri"] {
        let p = Proj::template();
        let o = Out(p.ldx(&[]).env("FAKE_FAIL", step).output().unwrap());
        assert_eq!(o.code(), Some(4), "{step}: {}", o.err());
        assert!(
            o.err().contains(&format!("{step} build failed")),
            "{}",
            o.err()
        );
        assert!(!p.out().join("build.json").exists());
        assert!(
            !p.stage().exists(),
            "{step}: the stage is removed on failure too"
        );
        assert!(p.node_modules_intact());
    }
}

#[test]
fn missing_installer_exits_4() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let o = Out(p.ldx(&[]).env("FAKE_NO_INSTALLER", "1").output().unwrap());
    assert_eq!(o.code(), Some(4), "{}", o.err());
    assert!(o.err().contains("installer not found"), "{}", o.err());
}

/// Replace the project's generate.mjs with one that writes `baked` as launcher.config.json.
fn generate_writes(p: &Proj, baked: &Value) {
    let script = format!(
        "import {{ writeFileSync }} from \"node:fs\";\nwriteFileSync(\"src-tauri/launcher.config.json\", {});\n",
        serde_json::to_string(&baked.to_string()).unwrap()
    );
    std::fs::write(p.dir.join("scripts/generate.mjs"), script).unwrap();
}

#[test]
fn core_config_check_refusal_exits_2() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let system = read_json(&p.config)["system"].clone();
    generate_writes(
        &p,
        &json!({ "system": system, "launchOptions": [{ "id": "host", "label": "Host", "kind": "text",
            "argTemplate": ["-c", "{value}"], "pattern": "[[a-z]+", "maxLength": 10, "default": "a" }] }),
    );
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(
        o.err()
            .lines()
            .any(|l| l.starts_with("config:/values/launchOptions/0")),
        "{}",
        o.err()
    );
    assert!(p.calls().is_empty(), "never reaches the frontend or Tauri");
    assert!(!p.out().exists());
    assert!(!p.stage().exists());

    generate_writes(&p, &json!({ "nope": 1 }));
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(
        o.err()
            .lines()
            .any(|l| l.starts_with("launcher.config.json:/: ")),
        "{}",
        o.err()
    );
}

#[test]
fn warns_only_without_an_updater_pubkey() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(!o.err().contains("warning"), "{}", o.err());
    p.edit_config(|c| {
        c["system"].as_object_mut().unwrap().remove("updaterPubkey");
    });
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(
        o.err().contains("warning: no updater public key"),
        "{}",
        o.err()
    );
}

#[test]
fn ludix_build_script_runs_instead_of_build() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let mut pkg = read_json(&p.dir.join("package.json"));
    pkg["scripts"]["ludix:build"] = json!("node -e \"\"");
    write_json(&p.dir.join("package.json"), &pkg);
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(
        has_seq(&argv(&p.calls()[0]), &["run", "ludix:build"]),
        "{:?}",
        p.calls()
    );
}

#[test]
fn plain_project_builds() {
    if !have_node() {
        return;
    }
    let p = Proj::plain();
    let o = p.run(&["--keep-stage"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let exe = "Mini Plain_0.4.0_x64-setup.exe";
    assert!(p.out().join(exe).is_file());
    let info = read_json(&p.out().join("build.json"));
    assert_eq!(info["template"], Value::Null);
    assert_eq!(info["launcher"]["productName"], "Mini Plain");
    assert_eq!(
        info["launcher"]["identifier"],
        "gg.ludix.example.mini-plain"
    );
    assert_eq!(info["artifacts"], json!([exe]));
    let calls = p.calls();
    assert_eq!(
        std::fs::canonicalize(calls[1]["cwd"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(&p.dir).unwrap()
    );
    let tauri = argv(&calls[1]);
    let overrides = read_json(Path::new(
        &tauri[tauri.iter().position(|a| a == "--config").unwrap() + 1],
    ));
    assert_eq!(overrides["version"], "0.4.0");
    assert!(
        overrides.get("productName").is_none(),
        "a plain project keeps its own name"
    );
    assert_eq!(overrides["plugins"]["updater"]["pubkey"], "PLAIN-PUBKEY");
    assert_eq!(
        overrides["plugins"]["updater"]["endpoints"],
        json!(["https://cdn.example.com/p/prj_plain/launcher/live.json"])
    );
    assert!(overrides["app"]["security"]["csp"]
        .as_str()
        .unwrap()
        .ends_with("connect-src ipc: http://ipc.localhost"));
    assert_eq!(
        overrides["bundle"]["windows"]["nsis"]["installMode"],
        "currentUser"
    );
    assert_eq!(
        overrides["plugins"]["deep-link"]["desktop"]["schemes"],
        json!(["ludix-prj-plain"])
    );
    let hooks = overrides["bundle"]["windows"]["nsis"]["installerHooks"]
        .as_str()
        .unwrap();
    assert!(
        Path::new(hooks).is_absolute() && Path::new(hooks).is_file(),
        "{hooks}"
    );
}

#[test]
fn plain_project_core_check_refusal_is_a_launcher_config_issue() {
    if !have_node() {
        return;
    }
    let p = Proj::plain();
    let mut baked = read_json(&p.dir.join("src-tauri/launcher.config.json"));
    baked["launchOptions"] = json!([{ "id": "host", "label": "Host", "kind": "text", "argTemplate": ["{value}"],
        "pattern": "[[a-z]+", "maxLength": 10, "default": "a" }]);
    write_json(&p.dir.join("src-tauri/launcher.config.json"), &baked);
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(
        o.err()
            .lines()
            .any(|l| l.starts_with("launcher.config.json:/launchOptions/0")),
        "{}",
        o.err()
    );
}

#[test]
fn missing_tool_exits_4_naming_it() {
    let p = Proj::template();
    let empty = p.tmp.path().join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let o = Out(p.ldx(&[]).env("PATH", &empty).output().unwrap());
    assert_eq!(o.code(), Some(4), "{}", o.err());
    assert!(o.err().contains("node"), "{}", o.err());
}

#[test]
fn missing_node_modules_exits_4() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    std::fs::remove_dir_all(p.dir.join("node_modules")).unwrap();
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(4), "{}", o.err());
    assert!(o.err().contains("node_modules"), "{}", o.err());
}

#[test]
fn stage_only_leaves_the_stage_and_builds_nothing() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let at = p.tmp.path().join("preview/stage");
    let o = Out(Command::cargo_bin("ldx")
        .unwrap()
        .args(["launcher", "build"])
        .arg(&p.dir)
        .arg("--config")
        .arg(&p.config)
        .arg("--stage-only")
        .arg(&at)
        .env("FAKE_LOG", p.log())
        .output()
        .unwrap());
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(at.join("src-tauri/ludix.build.json").is_file());
    assert!(at.join("src-tauri/launcher.config.json").is_file());
    assert!(p.calls().is_empty());
    assert!(!p.out().exists());
}

#[test]
fn explicit_target_is_passed_and_its_installer_found() {
    if !have_node() || cfg!(target_os = "linux") {
        return;
    }
    let p = Proj::template();
    let o = p.run(&["--target", "x86_64-pc-windows-msvc"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let tauri = argv(&p.calls()[1]);
    assert!(
        has_seq(&tauri, &["--target", "x86_64-pc-windows-msvc"]),
        "{tauri:?}"
    );
    assert!(p
        .target()
        .join("x86_64-pc-windows-msvc/release/bundle/nsis/Mini Server_1.0.0_x64-setup.exe")
        .is_file());
}

#[test]
fn target_dir_without_cargo_target_dir_is_what_cargo_reports() {
    let project = fixture("mini-template");
    let r = std::process::Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(project.join("src-tauri/Cargo.toml"))
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let expected = PathBuf::from(
        serde_json::from_slice::<Value>(&r.stdout).unwrap()["target_directory"]
            .as_str()
            .unwrap(),
    );
    assert_eq!(
        ludix_cli::build::cargo_target_dir(&project).unwrap(),
        expected
    );
}

#[test]
fn one_build_at_a_time_per_project() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let mut first = p
        .ldx_std(&[])
        .env("FAKE_SLEEP_FRONTEND", "3")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Wait until the first build is in its (slow) frontend step, holding the lock.
    let t = std::time::Instant::now();
    while p.calls().is_empty() {
        if let Some(status) = first.try_wait().unwrap() {
            let mut err = String::new();
            std::io::Read::read_to_string(first.stderr.as_mut().unwrap(), &mut err).unwrap();
            panic!("the first build ended early ({status}): {err}");
        }
        assert!(
            t.elapsed().as_secs() < 60,
            "the first build never reached the frontend step"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let second = Out(p
        .ldx_std(&[])
        .env("FAKE_LOG", p.tmp.path().join("second.log"))
        .output()
        .unwrap());
    assert_eq!(second.code(), Some(4), "{}", second.err());
    assert!(
        second.err().contains("another build is using"),
        "{}",
        second.err()
    );
    let first = first.wait_with_output().unwrap();
    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(p.out().join("Mini Server_1.0.0_x64-setup.exe").is_file());
    // The lock is released: the next build runs.
    assert_eq!(p.run(&[]).code(), Some(0));
}

fn stage_only(p: &Proj, at: &Path) -> Out {
    Out(Command::cargo_bin("ldx")
        .unwrap()
        .args(["launcher", "build"])
        .arg(&p.dir)
        .arg("--config")
        .arg(&p.config)
        .arg("--stage-only")
        .arg(at)
        .env("FAKE_LOG", p.log())
        .output()
        .unwrap())
}

#[test]
fn stage_only_never_deletes_a_folder_that_is_not_a_stage() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    // The project itself, a folder inside it, the config's folder and a folder holding the project: refused.
    let cfg_dir = p.config.parent().unwrap().to_path_buf();
    for at in [
        p.dir.clone(),
        p.dir.join("preview"),
        cfg_dir,
        p.tmp.path().to_path_buf(),
    ] {
        let o = stage_only(&p, &at);
        assert_eq!(o.code(), Some(2), "{}: {}", at.display(), o.err());
        assert!(o.err().contains("args:--stage-only: "), "{}", o.err());
    }
    assert!(p.dir.join("template.json").is_file());
    assert!(p.config.is_file());
    // Someone's own folder: refused, kept.
    let mine = p.tmp.path().join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("keep.txt"), "keep me").unwrap();
    let o = stage_only(&p, &mine);
    assert_eq!(o.code(), Some(4), "{}", o.err());
    assert!(o.err().contains("not a stage"), "{}", o.err());
    assert!(mine.join("keep.txt").is_file());
    // A stage made before is replaced.
    let at = p.tmp.path().join("preview/stage");
    assert_eq!(stage_only(&p, &at).code(), Some(0));
    let o = stage_only(&p, &at);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(at.join("src-tauri/ludix.build.json").is_file());
}

#[test]
fn installer_name_follows_the_target_arch() {
    if !have_node() || cfg!(target_os = "linux") {
        return;
    }
    let p = Proj::template();
    let o = p.run(&["--target", "aarch64-pc-windows-msvc"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let exe = "Mini Server_1.0.0_arm64-setup.exe";
    assert!(p.out().join(exe).is_file());
    assert_eq!(
        read_json(&p.out().join("build.json"))["artifacts"],
        json!([exe])
    );
    let o = p.run(&["--target", "riscv64gc-unknown-linux-gnu"]);
    assert_eq!(o.code(), Some(2), "{}", o.err());
    assert!(o.err().contains("args:--target: "), "{}", o.err());
}

#[test]
fn unsigned_rebuild_drops_an_old_signature() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    p.edit_config(|c| c["system"]["updaterPubkey"] = json!(key_text("tauri.key.pub")));
    let o = p.run(&["--updater-key", key("tauri.key").to_str().unwrap()]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let sig = p.out().join("Mini Server_1.0.0_x64-setup.exe.sig");
    assert!(sig.is_file());
    let o = p.run(&[]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    assert!(
        !sig.exists(),
        "a .sig for an older installer is left in --out"
    );
}

/// makensis on Linux crashes on a non-ASCII exe path, so a non-Latin server name gets the launcher project's slug
/// for the exe and installer file names; players still see the name as written.
#[test]
fn a_non_latin_name_gets_ascii_file_names() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    p.edit_config(|c| c["values"]["serverName"] = json!("אמיו ישראל"));
    let o = p.run(&["--keep-stage"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());

    let exe = "prj-dev-mini_1.0.0_x64-setup.exe";
    assert!(p.out().join(exe).is_file(), "{}", o.err());
    let info = read_json(&p.out().join("build.json"));
    assert_eq!(info["artifacts"], json!([exe]));
    assert_eq!(info["launcher"]["productName"], "אמיו ישראל");

    let overrides = read_json(&p.stage().join("src-tauri/ludix.build.json"));
    // Shortcut, Add/Remove Programs and the install folder come from productName; the title is the window's.
    assert_eq!(overrides["productName"], "אמיו ישראל");
    assert_eq!(overrides["app"]["windows"][0]["title"], "אמיו ישראל");
    assert_eq!(overrides["mainBinaryName"], "prj-dev-mini");
}

/// A Latin name keeps its own file names (an installed launcher's exe must not change name on update).
#[test]
fn a_latin_name_keeps_its_file_names() {
    if !have_node() {
        return;
    }
    let p = Proj::template();
    let o = p.run(&["--keep-stage"]);
    assert_eq!(o.code(), Some(0), "{}", o.err());
    let overrides = read_json(&p.stage().join("src-tauri/ludix.build.json"));
    assert_eq!(overrides["mainBinaryName"], "Mini Server");
    assert!(p.out().join("Mini Server_1.0.0_x64-setup.exe").is_file());
}
