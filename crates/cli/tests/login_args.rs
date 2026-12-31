//! `ldx login --token-stdin`: the token comes from standard input, never the command line. Only what needs no server:
//! an empty input and the flags that can't go together.

mod ldx;
use ldx::ldx;

#[test]
fn token_stdin_needs_a_token() {
    let out = ldx()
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
        ldx().args(args).assert().code(2);
    }
}
