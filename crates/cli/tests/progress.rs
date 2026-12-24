//! How `ldx` draws a long command, end to end through the binary: plain lines without a single control code when its
//! output is redirected (as here: assert_cmd pipes both streams) or in CI; the live view with `--progress tty`; no
//! color with NO_COLOR. `launcher build` of a folder that is no launcher project fails in its first step (exit 4),
//! with no network or tools needed.

use assert_cmd::Command;

/// `ldx launcher build <empty dir>` with `args` before it and the environment `env`.
fn failed_build(args: &[&str], env: &[(&str, &str)]) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::cargo_bin("ldx").unwrap();
    cmd.env_remove("CI")
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .env("LANG", "C.UTF-8")
        .args(args)
        .arg("launcher")
        .arg("build")
        .arg(dir.path());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.assert().code(4).get_output().clone();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn last_line(s: &str) -> &str {
    s.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("")
}

#[test]
fn redirected_output_has_no_control_codes() {
    for (args, env) in [
        (vec![], vec![]),
        (vec!["--progress", "auto"], vec![]),
        (vec!["--progress", "plain"], vec![]),
        (vec![], vec![("CI", "true")]),
        (vec!["--progress", "tty", "--verbose"], vec![]),
    ] {
        let (stdout, stderr) = failed_build(&args, &env);
        assert!(!stdout.contains('\x1b'), "{args:?} {env:?}: {stdout:?}");
        assert!(!stderr.contains('\x1b'), "{args:?} {env:?}: {stderr:?}");
        // The build service reads the last "ldx: " line of stderr.
        assert!(
            last_line(&stderr).starts_with("ldx: "),
            "{args:?}: {stderr:?}"
        );
    }
}

#[test]
fn progress_tty_draws_the_live_view_in_color() {
    let (stdout, stderr) = failed_build(&["--progress", "tty"], &[]);
    assert!(!stdout.contains('\x1b'), "results stay plain: {stdout:?}");
    assert!(stderr.contains("\x1b[J"), "redrawn in place: {stderr:?}");
    assert!(stderr.contains("Check project"), "{stderr:?}");
    assert!(
        stderr.contains("\x1b[31m"),
        "the failed step in red: {stderr:?}"
    );
    assert!(stderr.contains("ldx launcher build"), "{stderr:?}");
    // The error once, in the view, not again as a plain line after it.
    // (Which check fails first depends on the machine: missing build tools, or the empty folder.)
    assert!(
        stderr.contains("\n     \x1b[31m"),
        "the error under its step: {stderr:?}"
    );
    assert!(!stderr.contains("ldx: "), "{stderr:?}");
}

#[test]
fn no_color_keeps_the_live_view_without_colors() {
    let (_, stderr) = failed_build(&["--progress", "tty"], &[("NO_COLOR", "1")]);
    assert!(stderr.contains("\x1b[J"), "{stderr:?}");
    for color in [
        "\x1b[31m", "\x1b[32m", "\x1b[33m", "\x1b[36m", "\x1b[1m", "\x1b[2m",
    ] {
        assert!(!stderr.contains(color), "{color:?} in {stderr:?}");
    }
    // The symbols carry the meaning without color.
    assert!(
        stderr.contains(" ✗ Check project") || stderr.contains(" x Check project"),
        "{stderr:?}"
    );
}

#[test]
fn progress_takes_only_its_three_values() {
    Command::cargo_bin("ldx")
        .unwrap()
        .args(["--progress", "fancy", "projects"])
        .assert()
        .code(2);
}
