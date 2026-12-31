//! `ldx diff`'s arguments and exit codes, on the real binary. None of these gets as far as a request.

use assert_cmd::Command;

fn diff(args: &[&str]) -> (i32, String) {
    let home = tempfile::tempdir().unwrap();
    let out = Command::cargo_bin("ldx")
        .unwrap()
        .current_dir(home.path())
        // Never this computer's own login: a command that gets further than expected would send a real request.
        .env("LUDIX_CONFIG_DIR", home.path())
        .env_remove("LUDIX_TOKEN")
        .env_remove("LUDIX_PROJECT")
        .arg("diff")
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn a_failure_exits_1_and_2_with_exit_code() {
    for (args, code) in [
        (&["no-such-folder"][..], 1),
        (&["no-such-folder", "--exit-code"], 2),
    ] {
        let (got, err) = diff(args);
        assert_eq!(got, code, "{args:?}: {err}");
        assert!(err.contains("no folder or zip at no-such-folder"), "{err}");
    }
}

#[test]
fn two_versions_take_no_channel_or_config() {
    for flag in [["--channel", "live"], ["--config", "ludix.toml"]] {
        let (code, err) = diff(&["1.0.0", "1.1.0", flag[0], flag[1]]);
        assert_eq!(code, 1, "{err}");
        assert!(err.contains("two versions compare"), "{err}");
    }
    assert_eq!(diff(&[]).0, 2, "clap: an argument is required");
    assert_eq!(diff(&["1", "2", "3"]).0, 2, "clap: at most two");
}

#[test]
fn each_systems_folder_as_push_takes_it() {
    for bad in [
        &["game", "--linux", "l"][..],
        &["1", "2", "--mac", "m"],
        &["--common", "c"],
        &["game", "--common", "c"],
    ] {
        assert_eq!(diff(bad).0, 2, "{bad:?}");
    }
    let (code, err) = diff(&["--linux", "l", "--mac", "m", "--common", "c"]);
    assert!(code == 1 && err.contains("no project"), "{code} {err}");
}
