use ludix_cli::config::{resolve_credentials, Config, Credentials};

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

#[test]
fn env_overrides_credentials_file() {
    let file = Credentials {
        server: "https://a".into(),
        project: "p1".into(),
        token: "ldx_file".into(),
    };
    let env = |k: &str| match k {
        "LUDIX_TOKEN" => Some("ldx_env".to_string()),
        _ => None,
    };
    let c = resolve_credentials(Some(file), &env).unwrap();
    assert_eq!(
        (c.server.as_str(), c.project.as_str(), c.token.as_str()),
        ("https://a", "p1", "ldx_env")
    );
    assert!(resolve_credentials(None, &|_| None).is_err());
}

#[test]
fn project_resolves_without_token() {
    use ludix_cli::config::resolve_project;
    let env = |k: &str| (k == "LUDIX_PROJECT").then(|| "p_env".to_string());
    assert_eq!(
        resolve_project(Some("flag".into()), None, &env).unwrap(),
        "flag"
    );
    assert_eq!(resolve_project(None, None, &env).unwrap(), "p_env");
    assert!(resolve_project(None, None, &|_| None).is_err());
}
