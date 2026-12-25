use ludix_cli::config::{
    credentials_path_from, resolve_credentials, resolve_project, Config, Granted, Store,
    StoredProject,
};

#[test]
fn config_remove_omitted_is_none_empty_is_some_empty() {
    let c = Config::parse("").unwrap();
    assert_eq!(c.remove, None);
    assert!(c.ignore.is_empty() && c.preserve.is_empty());
    let c = Config::parse("remove = []").unwrap();
    assert_eq!(c.remove, Some(vec![]));
    let c = Config::parse("remove = [\"Data/OldPatch.dll\"]\npreserve=[\"a\"]\nignore=[\"*.log\"]")
        .unwrap();
    assert_eq!(c.remove, Some(vec!["Data/OldPatch.dll".to_string()]));
    assert_eq!(c.preserve, vec!["a".to_string()]);
}

fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |k| {
        pairs
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| v.to_string())
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn granted(id: &str, name: &str, token: &str) -> Granted {
    Granted {
        project_id: id.into(),
        project_name: name.into(),
        token: token.into(),
    }
}

fn two_games() -> Store {
    let mut s = Store::default();
    s.add(vec![
        granted("prj_a", "Realm of Ash", "ldx_a"),
        granted("prj_b", "Frostveil", "ldx_b"),
    ]);
    s
}

#[test]
fn old_format_reads_as_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.toml");
    std::fs::write(&path, "project = \"prj_old\"\ntoken = \"ldx_old\"\n").unwrap();
    let s = Store::load(&path).unwrap();
    assert_eq!(s.default.as_deref(), Some("prj_old"));
    assert_eq!(s.projects["prj_old"].token, "ldx_old");
    assert_eq!(s.projects["prj_old"].name, "prj_old");
    // reading does not rewrite; saving writes the new form
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .starts_with("project ="));
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("default = \"prj_old\""), "{text}");
    assert!(text.contains("[projects.prj_old]"), "{text}");
    assert_eq!(Store::load(&path).unwrap(), s);
}

#[test]
fn missing_file_is_empty_and_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join("credentials.toml");
    assert_eq!(Store::load(&path).unwrap(), Store::default());
    let s = two_games();
    s.save(&path).unwrap();
    assert_eq!(Store::load(&path).unwrap(), s);
    std::fs::write(&path, "default = 3").unwrap();
    assert!(Store::load(&path).is_err());
}

/// The tokens file is replaced in one step, readable only by its owner from the moment it exists.
#[test]
fn saving_replaces_the_file_whole_and_owner_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.toml");
    two_games().save(&path).unwrap();
    two_games().save(&path).unwrap(); // over an existing file
    assert_eq!(Store::load(&path).unwrap(), two_games());
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["credentials.toml"], "no temporary file left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn add_keeps_default_and_returns_replaced() {
    let mut s = two_games();
    assert_eq!(s.default.as_deref(), Some("prj_a"));
    let replaced = s.add(vec![
        granted("prj_b", "Frostveil 2", "ldx_b2"),
        granted("prj_c", "Duskwatch", "ldx_c"),
    ]);
    assert_eq!(replaced, vec!["ldx_b".to_string()]);
    assert_eq!(s.default.as_deref(), Some("prj_a"));
    assert_eq!(
        s.projects["prj_b"],
        StoredProject {
            name: "Frostveil 2".into(),
            token: "ldx_b2".into()
        }
    );
    // the same token again is not "replaced"
    assert!(s
        .add(vec![granted("prj_c", "Duskwatch", "ldx_c")])
        .is_empty());
}

#[test]
fn add_sets_first_when_default_gone() {
    let mut s = two_games();
    s.remove("prj_a");
    assert_eq!(s.default, None);
    s.add(vec![granted("prj_c", "Duskwatch", "ldx_c")]);
    assert_eq!(s.default.as_deref(), Some("prj_c"));
}

#[test]
fn find_by_id_name_and_ambiguous() {
    let mut s = two_games();
    assert_eq!(s.find("prj_b").unwrap(), Some("prj_b"));
    assert_eq!(s.find("frostveil").unwrap(), Some("prj_b"));
    assert_eq!(s.find("nope").unwrap(), None);
    s.add(vec![granted("prj_c", "Frostveil", "ldx_c")]);
    let err = s.find("Frostveil").unwrap_err().to_string();
    assert!(err.contains("prj_b") && err.contains("prj_c"), "{err}");
}

#[test]
fn flag_beats_env_beats_default() {
    let s = two_games();
    let c = resolve_credentials(&s, None, &no_env).unwrap();
    assert_eq!((c.project.as_str(), c.token.as_str()), ("prj_a", "ldx_a"));
    let env = env_of(&[("LUDIX_PROJECT", "Frostveil")]);
    assert_eq!(
        resolve_credentials(&s, None, &env).unwrap().project,
        "prj_b"
    );
    let c = resolve_credentials(&s, Some("Realm of Ash"), &env).unwrap();
    assert_eq!(c.token, "ldx_a");
    assert!(resolve_credentials(&Store::default(), None, &no_env).is_err());
}

#[test]
fn env_token_bypasses_store() {
    let s = two_games();
    let env = env_of(&[("LUDIX_TOKEN", "ldx_env"), ("LUDIX_PROJECT", "prj_env")]);
    let c = resolve_credentials(&s, None, &env).unwrap();
    assert_eq!(
        (c.project.as_str(), c.token.as_str()),
        ("prj_env", "ldx_env")
    );
    // the flag still wins, and a stored name maps to its id
    assert_eq!(
        resolve_credentials(&s, Some("Frostveil"), &env)
            .unwrap()
            .project,
        "prj_b"
    );
    assert_eq!(
        resolve_credentials(&s, Some("prj_raw"), &env)
            .unwrap()
            .project,
        "prj_raw"
    );
    let only_token = env_of(&[("LUDIX_TOKEN", "ldx_env")]);
    assert!(resolve_credentials(&s, None, &only_token).is_err());
}

#[test]
fn unknown_project_errors_for_api_but_raw_for_sync() {
    let s = two_games();
    let err = resolve_credentials(&s, Some("prj_zzz"), &no_env)
        .unwrap_err()
        .to_string();
    assert!(err.contains("ldx login"), "{err}");
    assert_eq!(
        resolve_project(Some("prj_zzz"), &s, &no_env).unwrap(),
        "prj_zzz"
    );
    assert_eq!(
        resolve_project(Some("Frostveil"), &s, &no_env).unwrap(),
        "prj_b"
    );
    assert_eq!(resolve_project(None, &s, &no_env).unwrap(), "prj_a");
    let env = env_of(&[("LUDIX_PROJECT", "p_env")]);
    assert_eq!(resolve_project(None, &s, &env).unwrap(), "p_env");
    assert!(resolve_project(None, &Store::default(), &no_env).is_err());
}

#[test]
fn remove_clears_default() {
    let mut s = two_games();
    assert!(s.remove("prj_b").is_some());
    assert_eq!(s.default.as_deref(), Some("prj_a"));
    assert!(s.remove("prj_a").is_some());
    assert_eq!(s.default, None);
    assert!(s.remove("prj_a").is_none());
}

#[test]
fn config_dir_override() {
    let p = credentials_path_from(Some("/tmp/x".into())).unwrap();
    assert_eq!(p, std::path::Path::new("/tmp/x").join("credentials.toml"));
    assert!(credentials_path_from(None)
        .unwrap()
        .ends_with("ludix/credentials.toml"));
}
