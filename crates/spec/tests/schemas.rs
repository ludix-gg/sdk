//! The crate's copy of the schemas and the launcher texts (`schemas/`, what crates.io gets) is byte-for-byte `spec/`'s.

#[test]
fn bundled_schemas_match_spec() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for name in [
        "template.schema.json",
        "config.schema.json",
        "launcher-text.json",
        "languages.json",
        "fonts.json",
        "blocks.json",
    ] {
        let spec = std::fs::read_to_string(root.join("../../spec").join(name)).unwrap();
        let ours = std::fs::read_to_string(root.join("schemas").join(name)).unwrap();
        assert_eq!(
            ours, spec,
            "crates/spec/schemas/{name} differs from spec/{name}: copy it again"
        );
    }
}
