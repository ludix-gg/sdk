//! `ldx login --token-stdin`: the token comes from standard input, never the command line. Only what needs no server:
//! an empty input and the flags that can't go together.

use assert_cmd::Command;

#[test]
fn token_stdin_needs_a_token() {
    let home = tempfile::tempdir().unwrap();
    let out = Command::cargo_bin("ldx")
        .unwrap()
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("APPDATA", home.path())
        .env_remove("LUDIX_TOKEN")
        .env_remove("LUDIX_PROJECT")
        .args(["login", "--token-stdin"])
        .write_stdin("\n")
        .assert()
        .code(1)
        .get_output()
        .clone();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("no token on standard input"), "{stderr}");
}

#[test]
fn token_and_token_stdin_conflict() {
    for args in [
        &["login", "--token", "x", "--token-stdin"][..],
        &["login", "--token-stdin", "--use-device-code"][..],
    ] {
        Command::cargo_bin("ldx")
            .unwrap()
            .args(args)
            .assert()
            .code(2);
    }
}
