//! Tests keep their temporary files in the checkout (`.cargo/config.toml` points TMP/TEMP/TMPDIR at `.tmp-test`),
//! never the system temp folder, which on Windows is on C:. Run cargo from inside the checkout: cargo reads that
//! file from the current folder up, not from the manifest's.

#[test]
fn tests_write_temporary_files_inside_the_checkout() {
    let temp = dunce::canonicalize(std::env::temp_dir()).expect("the temp folder exists");
    assert_eq!(
        temp.file_name().and_then(|n| n.to_str()),
        Some(".tmp-test"),
        "temporary files go to {}, not a checkout's .tmp-test: run cargo from inside the checkout",
        temp.display()
    );
    let t = tempfile::tempdir().unwrap();
    assert!(dunce::canonicalize(t.path()).unwrap().starts_with(&temp));
}
