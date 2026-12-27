//! End-to-end: the `ldx` binary against a real server, worker and object store.
//! Needs a running Ludix server stack; run by the Ludix server's end-to-end script, which starts it, exports the
//! variables read below (E2E=1) and builds `ldx` with `LUDIX_API_URL` / `LUDIX_CDN_URL` pointing at that stack.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use assert_cmd::Command;
use walkdir::WalkDir;

struct Env {
    /// Where the test itself reads the CDN (to check files directly); ldx has its own built-in URL.
    cdn: String,
    project: String,
    token: String,
    public_key: String,
    /// ldx's own files (remembered hashes) go here, not into the user's folders.
    home: tempfile::TempDir,
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        panic!("{name} is not set; this test needs a running Ludix server (E2E=1)")
    })
}

impl Env {
    fn load() -> Env {
        Env {
            cdn: var("E2E_CDN"),
            project: var("PRJ"),
            token: var("TOKEN"),
            public_key: var("PUBKEY"),
            home: tempfile::tempdir().unwrap(),
        }
    }

    fn ldx(&self, args: &[&str]) -> String {
        let out = Command::cargo_bin("ldx")
            .unwrap()
            .env("LUDIX_CONFIG_DIR", self.home.path())
            .env("LUDIX_PROJECT", &self.project)
            .env("LUDIX_TOKEN", &self.token)
            .args(args)
            .timeout(std::time::Duration::from_secs(300))
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "ldx {args:?} failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        stdout
    }

    fn push(&self, dir: &Path, version: &str, channel: &[&str]) {
        let mut args = vec!["push", dir.to_str().unwrap(), "--version", version];
        args.extend_from_slice(channel);
        self.ldx(&args);
    }

    fn sync(&self, install: &Path, extra: &[&str]) {
        let mut args = vec![
            "sync",
            install.to_str().unwrap(),
            "--public-key",
            &self.public_key,
            "--channel",
            "live",
        ];
        args.extend_from_slice(extra);
        self.ldx(&args);
    }
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, body) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
}

/// Every file under `root` except the client state directory, by relative path.
fn snapshot(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for e in WalkDir::new(root).into_iter().map(|e| e.unwrap()) {
        if !e.file_type().is_file() {
            continue;
        }
        let rel = e.path().strip_prefix(root).unwrap();
        let rel = rel
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        if rel.starts_with(".ludix/") {
            continue;
        }
        out.insert(rel, fs::read_to_string(e.path()).unwrap());
    }
    out
}

fn expect(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

const V1: &[(&str, &str)] = &[
    ("Game.exe", "game binary v1"),
    ("Data/level1.pak", "level one"),
    ("Data/old.pak", "to be deleted in v2"),
    ("Docs/readme.txt", "read me"),
];

#[test]
#[ignore = "needs a running Ludix server stack (E2E=1)"]
fn e2e_full_cycle() {
    assert_eq!(
        std::env::var("E2E").as_deref(),
        Ok("1"),
        "needs a running Ludix server stack"
    );
    let env = Env::load();
    let tmp = tempfile::tempdir().unwrap();

    // 0. `ldx login --token`: the API names the token's project, ldx stores both, and later commands
    //    need no environment. LUDIX_CONFIG_DIR points into tmp, so the real credentials are untouched.
    let config_home = tmp.path().join("config");
    fs::create_dir_all(&config_home).unwrap();
    let with_home = |args: &[&str]| {
        Command::cargo_bin("ldx")
            .unwrap()
            .env_remove("LUDIX_PROJECT")
            .env_remove("LUDIX_TOKEN")
            // keeps credentials.toml in tmp: the OS config dir cannot be redirected on Windows
            .env("LUDIX_CONFIG_DIR", &config_home)
            .args(args)
            .timeout(std::time::Duration::from_secs(60))
            .output()
            .unwrap()
    };
    let login = with_home(&["login", "--token", &env.token]);
    let out = String::from_utf8_lossy(&login.stdout).into_owned();
    assert!(
        login.status.success(),
        "ldx login failed:\n{out}\n{}",
        String::from_utf8_lossy(&login.stderr)
    );
    assert!(out.contains(&env.project), "login names the project: {out}");
    let listed = with_home(&["releases", "list"]);
    assert!(
        listed.status.success(),
        "releases list with stored credentials failed:\n{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    assert!(
        !with_home(&["login", "--token", "ldx_not-a-real-token"])
            .status
            .success(),
        "a bad token is refused at login"
    );
    let install = tmp.path().join("install");
    fs::create_dir(&install).unwrap();

    // 1. v1 on the live channel, synced into an empty install.
    let v1 = tmp.path().join("v1");
    write(&v1, V1);
    env.push(&v1, "1.0.0", &["--channel", "live"]);
    env.sync(&install, &[]);
    assert_eq!(snapshot(&install), expect(V1));

    // 2. v2: one file changed, one deleted, `Junk/` removed. A player file must survive.
    let v2 = tmp.path().join("v2");
    let v2_files: &[(&str, &str)] = &[
        ("Game.exe", "game binary v2, patched"),
        ("Data/level1.pak", "level one"),
        ("Docs/readme.txt", "read me"),
    ];
    write(&v2, v2_files);
    write(&v2, &[("ludix.toml", "remove = [\"Junk/\"]\n")]);
    write(
        &install,
        &[("Junk/x", "junk"), ("Screens/a.png", "player shot")],
    );
    env.push(&v2, "1.1.0", &["--channel", "live"]);
    env.sync(&install, &[]);
    let mut want = expect(v2_files);
    want.insert("Screens/a.png".into(), "player shot".into());
    assert_eq!(snapshot(&install), want);
    assert!(!install.join("Junk").exists(), "Junk/ should be removed");

    // 3. Roll back to 1.0.0. The player file is still not ours to touch.
    env.ldx(&["rollback", "live", "--to", "1.0.0"]);
    env.sync(&install, &[]);
    let mut want = expect(V1);
    want.insert("Screens/a.png".into(), "player shot".into());
    assert_eq!(snapshot(&install), want);

    // 4. Corrupt a file in place (same length, so size and mtime checks would not notice).
    let victim = install.join("Data/level1.pak");
    let mtime = fs::metadata(&victim).unwrap().modified().unwrap();
    fs::write(&victim, "level 0ne").unwrap();
    fs::File::options()
        .write(true)
        .open(&victim)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    env.sync(&install, &["--repair"]);
    assert_eq!(snapshot(&install)["Data/level1.pak"], "level one");

    // 5. Launcher release: dummy bundle and signature, then the public updater JSON.
    let bundle = tmp.path().join("launcher.zip");
    let sig = tmp.path().join("launcher.zip.sig");
    fs::write(&bundle, "dummy bundle").unwrap();
    fs::write(&sig, "dummy signature\n").unwrap();
    env.ldx(&[
        "launcher",
        "push",
        "--version",
        "0.1.0",
        "--channel",
        "live",
        "--file",
        &format!("windows-x86_64={}", bundle.display()),
        "--sig",
        &format!("windows-x86_64={}", sig.display()),
    ]);
    let url = format!("{}/p/{}/launcher/live.json", env.cdn, env.project);
    let json: serde_json::Value = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(async { reqwest::get(&url).await?.error_for_status()?.json().await })
        .unwrap_or_else(|e| panic!("GET {url}: {e}"));
    assert_eq!(json["version"], "0.1.0");
    let entry = &json["platforms"]["windows-x86_64"];
    assert!(
        entry["url"].as_str().unwrap().ends_with("launcher.zip"),
        "{json}"
    );
    assert_eq!(entry["signature"], "dummy signature");
}

/// `ldx login --use-device-code` against the real server: ldx prints a link, a signed-in owner approves two games
/// through the console API (what the console page does), ldx stores both; `--project`, `projects` and `logout`
/// then work on the stored games.
#[test]
#[ignore = "needs a running Ludix server stack (E2E=1)"]
fn e2e_device_login() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    assert_eq!(std::env::var("E2E").as_deref(), Ok("1"));
    let api = var("E2E_API");
    let console = var("E2E_CONSOLE");
    let (prj, prj2) = (var("PRJ"), var("PRJ2"));
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("config");
    fs::create_dir_all(&home).unwrap();
    let ldx = |args: &[&str]| {
        let mut c = std::process::Command::new(assert_cmd::cargo::cargo_bin("ldx"));
        c.env_remove("LUDIX_PROJECT")
            .env_remove("LUDIX_TOKEN")
            .env("LUDIX_CONFIG_DIR", &home)
            .args(args);
        c
    };

    let mut child = ldx(&["login", "--use-device-code"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let link = loop {
        let line = lines.next().expect("ldx printed no device link").unwrap();
        if let Some(i) = line.find("/cli/device?") {
            break line[line[..i].rfind(char::is_whitespace).map_or(0, |p| p + 1)..]
                .trim()
                .to_string();
        }
    };
    assert!(
        link.starts_with(&format!("{console}/cli/device?")),
        "{link}"
    );
    let url = url::Url::parse(&link).unwrap();
    let q: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["challenge"].len(), 43);
    assert!(!q["host"].is_empty());

    let rt = tokio::runtime::Runtime::new().unwrap();
    let http = reqwest::Client::new();
    rt.block_on(async {
        let signed = http
            .post(format!("{api}/console/auth/sign-in"))
            .json(&serde_json::json!({"email": var("E2E_EMAIL"), "password": var("E2E_PASSWORD")}))
            .send()
            .await
            .unwrap();
        assert!(signed.status().is_success(), "sign-in: {}", signed.status());
        let cookie = signed
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string())
            .find(|c| c.starts_with("ldx_console_session="))
            .expect("session cookie");
        let r = http
            .post(format!("{api}/console/cli/grants"))
            .header("cookie", &cookie)
            .json(&serde_json::json!({
                "mode": "device", "challenge": q["challenge"], "host": q["host"], "project_ids": [prj, prj2],
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 201, "approve: {}", r.text().await.unwrap());
    });

    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(
            Instant::now() < deadline,
            "ldx did not finish after approval"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    let rest: Vec<String> = lines.map_while(Result::ok).collect();
    assert!(status.success(), "ldx login failed: {rest:?}");
    assert!(
        rest.iter().any(|l| l.contains(&prj)) && rest.iter().any(|l| l.contains(&prj2)),
        "{rest:?}"
    );

    let run = |args: &[&str]| {
        let out = ldx(args).output().unwrap();
        assert!(
            out.status.success(),
            "ldx {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let listed = run(&["projects"]);
    assert!(listed.contains(&prj) && listed.contains(&prj2), "{listed}");
    assert_eq!(listed.matches('*').count(), 1, "{listed}");
    run(&["releases", "list", "--project", "e2e-beta"]);
    run(&["--project", &prj, "releases", "list"]);

    // logout revokes on the server: the stored tokens stop working
    let creds = fs::read_to_string(home.join("credentials.toml")).unwrap();
    let tokens: Vec<String> = creds
        .lines()
        .filter_map(|l| l.strip_prefix("token = \""))
        .map(|t| t.trim_end_matches('"').to_string())
        .collect();
    assert_eq!(tokens.len(), 2, "{creds}");
    assert!(run(&["logout"]).contains("logged out of"));
    assert!(run(&["projects"]).contains("not logged in"));
    rt.block_on(async {
        for t in &tokens {
            let r = http
                .get(format!("{api}/v1/token"))
                .bearer_auth(t)
                .send()
                .await
                .unwrap();
            assert_eq!(r.status().as_u16(), 401);
        }
    });
}

/// Release notes: `push --notes`, `releases notes --file/--clear` and a rollback, checked in the channel's public
/// notes file. Uses its own channel and versions, so it does not disturb `e2e_full_cycle`.
#[test]
#[ignore = "needs a running Ludix server stack (E2E=1)"]
fn e2e_release_notes() {
    assert_eq!(
        std::env::var("E2E").as_deref(),
        Ok("1"),
        "needs a running Ludix server stack"
    );
    let env = Env::load();
    let tmp = tempfile::tempdir().unwrap();
    let notes_url = format!("{}/p/{}/notes/notes.json", env.cdn, env.project);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let channel = || -> serde_json::Value {
        rt.block_on(async {
            reqwest::get(&notes_url)
                .await?
                .error_for_status()?
                .json()
                .await
        })
        .unwrap_or_else(|e| panic!("GET {notes_url}: {e}"))
    };
    let versions = |v: &serde_json::Value| -> Vec<String> {
        v["releases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["version"].as_str().unwrap().to_string())
            .collect()
    };
    let notes = tmp.path().join("notes.md");
    fs::write(&notes, "## What's new\n\n- שלום, faster loading\n").unwrap();
    let notes2 = tmp.path().join("notes2.md");
    fs::write(&notes2, "## 2.0\n\nBig update.\n").unwrap();
    let n = notes.to_str().unwrap();

    let d1 = tmp.path().join("n1");
    write(&d1, &[("Game.exe", "notes game 1")]);
    env.ldx(&[
        "push",
        d1.to_str().unwrap(),
        "--version",
        "n-1.0",
        "--channel",
        "notes",
        "--notes",
        n,
    ]);
    let file = channel();
    assert_eq!(file["channel"], "notes");
    assert_eq!(versions(&file), ["n-1.0"]);
    assert_eq!(
        file["releases"][0]["markdown"],
        "## What's new\n\n- שלום, faster loading\n"
    );
    assert!(env
        .ldx(&["releases", "list"])
        .lines()
        .any(|l| l.contains("n-1.0") && l.contains("  notes")));

    let out = env.ldx(&["releases", "notes", "n-1.0", "--clear"]);
    assert!(out.contains("notes cleared on n-1.0"), "{out}");
    assert!(versions(&channel()).is_empty());
    let out = env.ldx(&["releases", "notes", "n-1.0", "--file", n]);
    assert!(out.contains("notes set on n-1.0"), "{out}");
    assert_eq!(versions(&channel()), ["n-1.0"]);

    let d2 = tmp.path().join("n2");
    write(&d2, &[("Game.exe", "notes game 2")]);
    env.push(&d2, "n-2.0", &["--channel", "notes"]);
    assert_eq!(
        versions(&channel()),
        ["n-1.0"],
        "a release without notes is left out"
    );
    env.ldx(&[
        "releases",
        "notes",
        "n-2.0",
        "--file",
        notes2.to_str().unwrap(),
    ]);
    assert_eq!(versions(&channel()), ["n-2.0", "n-1.0"]);

    env.ldx(&["rollback", "notes", "--to", "n-1.0"]);
    assert_eq!(
        versions(&channel()),
        ["n-1.0"],
        "a rolled-back version leaves the file"
    );
}

/// `releases delete`: a release that is only published goes away; a live one and a pinned one are refused with the
/// server's reason. Uses its own channel and versions. Needs a server with `DELETE …/releases/{id}`.
#[test]
#[ignore = "needs a running Ludix server stack (E2E=1)"]
fn e2e_release_delete() {
    assert_eq!(
        std::env::var("E2E").as_deref(),
        Ok("1"),
        "needs a running Ludix server stack"
    );
    let env = Env::load();
    let tmp = tempfile::tempdir().unwrap();
    let refused = |args: &[&str]| -> String {
        let out = Command::cargo_bin("ldx")
            .unwrap()
            .env("LUDIX_CONFIG_DIR", env.home.path())
            .env("LUDIX_PROJECT", &env.project)
            .env("LUDIX_TOKEN", &env.token)
            .args(args)
            .timeout(std::time::Duration::from_secs(120))
            .output()
            .unwrap();
        assert!(!out.status.success(), "ldx {args:?} should have failed");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let listed = |version: &str| {
        env.ldx(&["releases", "list"])
            .lines()
            .any(|l| l.split_whitespace().nth(1) == Some(version))
    };

    let live = tmp.path().join("live");
    write(&live, &[("Game.exe", "delete-test live")]);
    env.push(&live, "d-1.0", &["--channel", "delete-test"]);
    let spare = tmp.path().join("spare");
    write(&spare, &[("Game.exe", "delete-test spare")]);
    env.push(&spare, "d-1.1", &[]);
    let pinned = tmp.path().join("pinned");
    write(&pinned, &[("Game.exe", "delete-test pinned")]);
    env.push(&pinned, "d-1.2", &[]);

    let err = refused(&["releases", "delete", "d-1.0", "--yes"]);
    assert!(
        err.contains("can't delete") && err.contains("live on channel"),
        "{err}"
    );
    assert!(listed("d-1.0"));

    let rid = env
        .ldx(&["releases", "list"])
        .lines()
        .find(|l| l.split_whitespace().nth(1) == Some("d-1.2"))
        .and_then(|l| l.split_whitespace().next())
        .unwrap()
        .to_string();
    env.ldx(&["releases", "pin", &rid]);
    let err = refused(&["releases", "delete", "d-1.2", "--yes"]);
    assert!(
        err.contains("can't delete") && err.contains("pinned"),
        "{err}"
    );
    env.ldx(&["releases", "pin", &rid, "--unpin"]);

    let out = env.ldx(&["releases", "delete", "d-1.1", "--yes"]);
    assert!(out.contains("deleted d-1.1"), "{out}");
    assert!(!listed("d-1.1"));
    let out = env.ldx(&["releases", "delete", &rid, "--yes"]);
    assert!(out.contains(&format!("deleted {rid}")), "{out}");
    assert!(!listed("d-1.2"));

    let err = refused(&["releases", "delete", "d-1.1", "--yes"]);
    assert!(
        err.contains("no published release with version d-1.1"),
        "{err}"
    );
}

/// `ldx diff` against the real API: the project's key and `blobs/missing` come from the server, with no --public-key.
#[test]
#[ignore = "needs a running Ludix server stack (E2E=1)"]
fn e2e_diff() {
    let env = Env::load();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    let dir = game.to_str().unwrap();
    let diff = |args: &[&str]| -> serde_json::Value {
        let mut all = vec!["diff", "--json"];
        all.extend_from_slice(args);
        serde_json::from_str(&env.ldx(&all)).expect("one JSON object")
    };
    let fails = |args: &[&str]| {
        let out = Command::cargo_bin("ldx")
            .unwrap()
            .env("LUDIX_CONFIG_DIR", env.home.path())
            .env("LUDIX_PROJECT", &env.project)
            .env("LUDIX_TOKEN", &env.token)
            .args(args)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), err)
    };
    let on = ["--channel", "e2e-diff"];

    // 1. A channel with no release: every file is new, and all of it would be sent.
    write(
        &game,
        &[
            ("keep.txt", "e2e diff: same"),
            ("game.exe", "e2e diff: game v1"),
        ],
    );
    let d = diff(&[dir, on[0], on[1]]);
    assert_eq!(d["old"]["release_id"], serde_json::Value::Null, "{d}");
    assert_eq!(d["added"].as_array().unwrap().len(), 2, "{d}");
    assert_eq!(
        d["upload"],
        serde_json::json!({"files": 2, "bytes": 31, "exact": true})
    );

    // 2. Pushed: nothing differs, also by exit code.
    env.push(&game, "9.0.0", &on);
    let d = diff(&[dir, on[0], on[1], "--exit-code"]);
    assert_eq!(
        (&d["differs"], &d["unchanged"]),
        (&false.into(), &2.into()),
        "{d}"
    );

    // 3. The next release: one changed, one new; only those two are sent.
    write(
        &game,
        &[
            ("game.exe", "e2e diff: game v2!"),
            ("new.txt", "e2e diff: new"),
        ],
    );
    let d = diff(&[dir, on[0], on[1]]);
    assert_eq!(d["changed"][0]["path"], "game.exe", "{d}");
    assert_eq!(d["added"][0]["path"], "new.txt", "{d}");
    assert_eq!(
        d["upload"],
        serde_json::json!({"files": 2, "bytes": 31, "exact": true})
    );
    assert_eq!(
        fails(&["diff", dir, on[0], on[1], "--exit-code"]).0,
        Some(1)
    );
    env.push(&game, "9.1.0", &on);

    // 4. Back to the first game.exe: changed, but Ludix still has it from 9.0.0, so nothing is sent.
    write(&game, &[("game.exe", "e2e diff: game v1")]);
    let d = diff(&[dir, on[0], on[1]]);
    assert_eq!(d["changed"].as_array().unwrap().len(), 1, "{d}");
    assert_eq!(
        d["upload"],
        serde_json::json!({"files": 0, "bytes": 0, "exact": true})
    );

    // 5. Two releases.
    let d = diff(&["9.0.0", "9.1.0"]);
    assert_eq!(d["changed"][0]["path"], "game.exe", "{d}");
    assert_eq!(d["added"][0]["path"], "new.txt", "{d}");
    assert_eq!(d["upload"], serde_json::Value::Null);

    // 6. A private release that is on no channel can't be read; ldx says why.
    env.ldx(&["push", dir, "--version", "9.2.0", "--private"]);
    let (code, err) = fails(&["diff", "9.1.0", "9.2.0", "--exit-code"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(
        err.contains("can't compare release 9.2.0: it is private"),
        "{err}"
    );
}
