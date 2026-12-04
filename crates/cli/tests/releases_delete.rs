//! `ldx releases delete` without a terminal: it refuses before any request (no server needed), unless `--yes`.

use assert_cmd::Command;

#[test]
fn delete_without_a_terminal_and_without_yes_refuses_before_any_request() {
    // assert_cmd gives the child a non-terminal stdin, as CI does. The token is fake: a request would fail with a
    // network or auth error instead of the message checked here.
    let out = Command::cargo_bin("ldx")
        .unwrap()
        .env("LUDIX_PROJECT", "prj_test")
        .env("LUDIX_TOKEN", "ldx_not_a_real_token")
        .args(["releases", "delete", "1.0.0"])
        .write_stdin("y\n")
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("pass --yes"),
        "expected the --yes hint, got:\n{stderr}"
    );
}
