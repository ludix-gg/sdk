//! A channel whose systems are on different versions: who stays behind when it is set, and its line in the list.

use std::time::Duration;

use ludix_cli::api::{Api, ChannelInfo, ChannelSet};
use ludix_cli::channels::{channel_line, say_who_stays, serves_intel_macs, Wait};
use ludix_cli::finish::{finish, FinishArgs};
use ludix_cli::push::{push, PushArgs};
use serde_json::{json, Value};

mod fake;
use fake::*;

/// `live` was just set to `rel_2`, version 1.4.0; `builds` are (system, release, version).
fn live(builds: &[(&str, &str, &str)]) -> Value {
    let builds: Vec<Value> = (builds.iter())
        .map(|(s, r, v)| json!({"system": s, "release_id": r, "version": v}))
        .collect();
    json!({"name": "live", "seq": 5, "release_id": "rel_2", "version": "1.4.0", "builds": builds})
}

async fn said(status: u16, channels: Value) -> Vec<String> {
    said_after(false, status, channels).await
}

/// `served_intel_macs`: whether they got the channel's versions before.
async fn said_after(served_intel_macs: bool, status: u16, channels: Value) -> Vec<String> {
    let (base, _) = fake_server(move |_, _| (status, vec![], channels.to_string()));
    let set = ChannelSet {
        channel: "live".into(),
        seq: 5,
        release_id: "rel_2".into(),
    };
    let out = Captured::default();
    say_who_stays(
        &Api::with_base(&base, PID, "ldx_test"),
        &set,
        served_intel_macs,
        &out,
    )
    .await;
    assert!(out.out.lock().unwrap().is_empty(), "stdout is for scripts");
    let warned = out.warned.lock().unwrap().clone();
    warned
}

fn line(channel: Value) -> String {
    channel_line(&serde_json::from_value::<ChannelInfo>(channel).unwrap())
}

const PLAIN: &str = "live  seq 5  private no  rel_2  1.4.0";

#[tokio::test]
async fn windows_alone_is_as_before() {
    let same = live(&[("windows", "rel_2", "1.4.0")]);
    assert_eq!(line(same.clone()), PLAIN);
    assert!(said(200, json!([same])).await.is_empty());
    // a server from before Mac and Linux games
    let old = json!({"name": "live", "seq": 5, "release_id": "rel_2", "version": "1.4.0"});
    assert_eq!(line(old.clone()), PLAIN);
    assert!(said(200, json!([old])).await.is_empty());
}

#[tokio::test]
async fn systems_without_a_build_stay_on_their_version() {
    let c = live(&[
        ("windows", "rel_2", "1.4.0"),
        ("macos-arm64", "rel_1", "1.3.0"),
        ("macos-x64", "rel_1", "1.3.0"),
        ("linux", "rel_0", "1.2.0"),
        ("amiga", "rel_0", "1.2.0"), // a system this ldx doesn't know
    ]);
    assert_eq!(
        line(c.clone()),
        format!("{PLAIN}  Mac: 1.3.0  Linux: 1.2.0")
    );
    assert_eq!(
        said(200, json!([c])).await,
        [
            "Mac players stay on 1.3.0. This version has no Mac build.",
            "Linux players stay on 1.2.0. This version has no Linux build.",
        ]
    );
    let mac_only = live(&[("windows", "rel_1", "1.3.0"), ("macos", "rel_2", "1.4.0")]);
    assert_eq!(
        said(200, json!([mac_only])).await,
        ["Windows players stay on 1.3.0. This version has no Windows build."]
    );
}

const INTEL: &str =
    "Players with an Intel Mac won't get this version: its Mac build is for Apple silicon only.";

#[tokio::test]
async fn intel_macs_are_named_when_they_lose_the_channel() {
    let arm = json!([live(&[("macos-arm64", "rel_2", "1.4.0")])]);
    assert_eq!(said_after(true, 200, arm.clone()).await, [INTEL]);
    assert!(said(200, arm).await.is_empty(), "they had no build before");
    let runs = [
        live(&[("macos", "rel_2", "1.4.0")]),
        live(&[
            ("macos-arm64", "rel_2", "1.4.0"),
            ("macos-x64", "rel_2", "1.4.0"),
        ]),
    ];
    for c in runs {
        assert!(said_after(true, 200, json!([c])).await.is_empty());
    }
    // no Mac build at all: they stay, like every Mac player
    let windows = live(&[("windows", "rel_2", "1.4.0"), ("macos", "rel_1", "1.3.0")]);
    assert_eq!(
        said_after(true, 200, json!([windows])).await,
        ["Mac players stay on 1.3.0. This version has no Mac build."]
    );
}

#[tokio::test]
async fn whether_a_channel_serves_intel_macs() {
    for (system, serves) in [
        ("macos", true),
        ("macos-x64", true),
        ("macos-arm64", false),
        ("windows", false),
    ] {
        let list = json!([live(&[(system, "rel_1", "1.3.0")])]);
        let (base, _) = fake_server(move |_, _| (200, vec![], list.to_string()));
        let api = Api::with_base(&base, PID, "ldx_test");
        assert_eq!(serves_intel_macs(&api, "live").await, serves, "{system}");
        assert!(!serves_intel_macs(&api, "beta").await);
    }
}

#[tokio::test]
async fn nothing_is_said_of_a_channel_that_moved_on_or_cant_be_read() {
    let mut moved = live(&[("windows", "rel_3", "1.5.0"), ("macos", "rel_1", "1.3.0")]);
    moved["release_id"] = json!("rel_3");
    assert!(said(200, json!([moved])).await.is_empty());
    assert!(said(500, json!({"detail": "boom"})).await.is_empty());
}

#[tokio::test]
async fn finish_with_a_channel_says_who_stays() {
    let (base, _) = fake_server(|_, req| {
        let answer = match (req.method.as_str(), req.path.replace(&p(""), "").as_str()) {
            ("GET", "/channels") => json!([live(&[
                ("windows", "rel_2", "1.4.0"),
                ("macos", "rel_1", "1.3.0"),
            ])]),
            ("PUT", _) => json!({"channel": "live", "seq": 5, "release_id": "rel_2"}),
            ("POST", _) => json!({"release_id": "rel_2", "status": "verifying"}),
            _ => json!({"release_id": "rel_2", "version": "1.4.0", "status": "published"}),
        };
        (200, vec![], answer.to_string())
    });
    let wait = Wait {
        interval: Duration::from_millis(5),
        timeout: Duration::from_secs(20),
    };
    let args = FinishArgs {
        version: "1.4.0".into(),
        require: vec![],
        channel: Some("live".into()),
        private: false,
        notes: None,
    };
    let out = Captured::default();
    let api = Api::with_base(&base, PID, "ldx_test");
    finish(&api, args, wait, &out).await.unwrap();
    assert_eq!(
        *out.warned.lock().unwrap(),
        ["Mac players stay on 1.3.0. This version has no Mac build."]
    );
}

/// `ldx push` of a Windows build to `live`, which had `builds` from release `rel_0`: what it warned of, and how often it
/// read the channel list.
async fn push_to(builds: Value) -> (Vec<String>, usize) {
    let (base, seen) = fake_server(move |_, req| {
        let answer = match (req.method.as_str(), req.path.replace(&p(""), "").as_str()) {
            ("GET", "/channels") => {
                json!([{"name": "live", "seq": 4, "release_id": "rel_0", "version": "1.3.0", "builds": builds}])
            }
            ("PUT", _) => json!({"channel": "live", "seq": 5, "release_id": "rel_0"}),
            ("POST", _) => json!({"release_id": "rel_1", "missing": []}),
            _ => json!({"release_id": "rel_1", "version": "1.4.0", "status": "published"}),
        };
        (200, vec![], answer.to_string())
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.exe"), b"game").unwrap();
    let args = PushArgs {
        input: dir.path().into(),
        version: "1.4.0".into(),
        channel: Some("live".into()),
        private: false,
        part: false,
        config: None,
        notes: None,
        hash_cache: None,
    };
    let out = Captured::default();
    let api = Api::with_base(&base, PID, "ldx_test");
    push(&api, args, &out).await.unwrap();
    let warned = out.warned.lock().unwrap().clone();
    let reads = (seen.lock().unwrap().iter())
        .filter(|r| r.method == "GET" && r.path.ends_with("/channels"))
        .count();
    (warned, reads)
}

#[tokio::test]
async fn push_reads_the_list_again_only_when_a_system_may_stay() {
    let windows = json!({"system": "windows", "release_id": "rel_0", "version": "1.4.0"});
    let mac = json!({"system": "macos", "release_id": "rel_m", "version": "1.3.0"});
    assert_eq!(push_to(json!([windows])).await, (vec![], 1));
    let stays = "Mac players stay on 1.3.0. This version has no Mac build.".to_string();
    assert_eq!(push_to(json!([windows, mac])).await, (vec![stays], 3));
}
