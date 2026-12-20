//! Tests keep their temporary files in the checkout (`.cargo/config.toml` points TMP/TEMP/TMPDIR at `.tmp-test`),
//! never the system temp folder, which on Windows is on C:.

use std::path::Path;

#[test]
fn tests_write_temporary_files_inside_the_checkout() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let want = dunce::canonicalize(workspace.join(".tmp-test")).expect(".tmp-test exists");
    let temp = dunce::canonicalize(std::env::temp_dir()).unwrap();
    assert_eq!(temp, want, "run the tests with cargo from the sdk workspace");
    let t = tempfile::tempdir().unwrap();
    assert!(dunce::canonicalize(t.path()).unwrap().starts_with(&want));
}
