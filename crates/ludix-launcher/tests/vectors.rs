//! The shared cases in `spec/vectors/targets.json` (also run by validate.py and the kit).

use ludix_launcher::args::{build_args, check_definition, Choices};
use ludix_launcher::settings::{
    channel_values, cross_issues, fill_args, game_args_issues, launch_vars_issues, option_issues,
    registry_key_issue,
};
use ludix_launcher::spec::LaunchOption;
use ludix_launcher::spec::LaunchVar;
use serde_json::Value;

fn vectors() -> Value {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/vectors/targets.json"
    );
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    serde_json::from_value(v.clone()).unwrap()
}

fn options(v: &Value) -> Vec<LaunchOption> {
    serde_json::from_value(v.clone()).unwrap()
}

fn pair(c: &Value) -> (String, String) {
    (
        c["path"].as_str().unwrap().to_string(),
        c["message"].as_str().unwrap().to_string(),
    )
}

fn ids(v: &Value) -> Vec<String> {
    strings(v)
}

/// A case's `launchVars` (none when absent).
fn vars(c: &Value) -> Vec<LaunchVar> {
    serde_json::from_value(c.get("launchVars").cloned().unwrap_or(Value::Array(vec![]))).unwrap()
}

fn var_keys(c: &Value) -> Vec<String> {
    vars(c).into_iter().map(|v| v.key).collect()
}

#[test]
fn game_args() {
    let v = vectors();
    for c in v["args"]["valid"].as_array().unwrap() {
        let s = ids(&c["settings"]);
        let s: Vec<&str> = s.iter().map(String::as_str).collect();
        let k = var_keys(c);
        let k: Vec<&str> = k.iter().map(String::as_str).collect();
        assert_eq!(
            game_args_issues(&strings(&c["args"]), &s, &k),
            vec![],
            "{c}"
        );
    }
    for c in v["args"]["invalid"].as_array().unwrap() {
        let s = ids(&c["settings"]);
        let s: Vec<&str> = s.iter().map(String::as_str).collect();
        let k = var_keys(c);
        let k: Vec<&str> = k.iter().map(String::as_str).collect();
        assert_eq!(
            game_args_issues(&strings(&c["args"]), &s, &k),
            vec![pair(c)],
            "{c}"
        );
    }
}

#[test]
fn launch_var_lists() {
    let v = vectors();
    for c in v["launchVars"]["valid"].as_array().unwrap() {
        let l: Vec<LaunchVar> = serde_json::from_value(c.clone()).unwrap();
        assert_eq!(launch_vars_issues(&l), vec![], "{c}");
    }
    for c in v["launchVars"]["invalid"].as_array().unwrap() {
        assert_eq!(launch_vars_issues(&vars(c)), vec![pair(c)], "{c}");
    }
}

#[test]
fn registry_keys() {
    let v = vectors();
    for c in v["registryKey"]["valid"].as_array().unwrap() {
        assert_eq!(registry_key_issue(c.as_str().unwrap()), None, "{c}");
    }
    for c in v["registryKey"]["invalid"].as_array().unwrap() {
        assert_eq!(
            registry_key_issue(c["value"].as_str().unwrap()).as_deref(),
            c["message"].as_str(),
            "{c}"
        );
    }
}

#[test]
fn option_declarations() {
    let v = vectors();
    for c in v["option"]["valid"].as_array().unwrap() {
        let o: LaunchOption = serde_json::from_value(c.clone()).unwrap();
        assert_eq!(option_issues(&o), vec![], "{c}");
        assert_eq!(check_definition(&o), Ok(()), "{c}");
    }
    for c in v["option"]["invalid"].as_array().unwrap() {
        let o: LaunchOption = serde_json::from_value(c["option"].clone()).unwrap();
        assert!(
            option_issues(&o).contains(&pair(c)),
            "{c}: {:?}",
            option_issues(&o)
        );
    }
}

fn fixed_args(c: &Value) -> Vec<String> {
    c["game"]["args"]
        .as_array()
        .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

#[test]
fn cross_rules() {
    let v = vectors();
    for c in v["cross"]["valid"].as_array().unwrap() {
        let key = c["game"]["registryKey"].as_str();
        let args = fixed_args(c);
        assert_eq!(
            cross_issues(key, &args, &options(&c["options"])),
            vec![],
            "{c}"
        );
    }
    for c in v["cross"]["invalid"].as_array().unwrap() {
        let key = c["game"]["registryKey"].as_str();
        let args = fixed_args(c);
        assert_eq!(
            cross_issues(key, &args, &options(&c["options"])),
            vec![pair(c)],
            "{c}"
        );
    }
}

#[test]
fn argv() {
    for c in vectors()["fill"].as_array().unwrap() {
        let opts = options(&c["options"]);
        let choices: Choices = serde_json::from_value(c["choices"].clone()).unwrap();
        // `channel`: the served values of the case's `launchVars` (absent: the defaults).
        let (channel, _) = channel_values(&vars(c), c.get("channel").and_then(Value::as_object));
        let mut argv = fill_args(&strings(&c["args"]), &opts, &choices, &channel).unwrap();
        argv.extend(build_args(&opts, &choices).unwrap());
        assert_eq!(argv, strings(&c["argv"]), "{c}");
    }
}
