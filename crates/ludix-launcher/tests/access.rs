//! The invite access store (DPAPI `access.bin` plus the last known access), the device hash and the
//! `/play/v1` client, against a small fake API on a local port.

use ludix_launcher::access::{
    computer_name, device_hash, AccessResult, AccessStore, ChannelAccess, ChannelHint,
    DeviceCredential, KnownAccess, PlayClient, PlayError, StoreError, StoredCredential,
    ACCESS_FILE, KNOWN_FILE, OUR_FAULT, SET_ASIDE_FILE,
};
mod common;

use common::fake_api;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::TcpListener;
use url::Url;

fn run<F: std::future::Future>(f: F) -> F::Output {
    tauri::async_runtime::block_on(f)
}

fn cred(invite: &str, project: &str, credential: &str) -> StoredCredential {
    StoredCredential {
        invite_id: invite.into(),
        project: project.into(),
        credential: credential.into(),
    }
}

fn redeemed_body(invite: &str, credential: &str) -> String {
    json!({
        "credential": credential,
        "invite_id": invite,
        "project": "prj_game",
        "channels": [{"name": "beta", "label": "Beta"}],
        "access_ends_at": null
    })
    .to_string()
}

fn hashes() -> BTreeMap<String, String> {
    BTreeMap::from([("prj_game".to_string(), device_hash("prj_game").unwrap())])
}

// ---------------------------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------------------------

#[test]
fn redeem_new_invite_keeps_other_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let store = AccessStore::new(dir.path());
    assert_eq!(store.load().unwrap(), vec![], "no file yet: nothing stored");
    store
        .upsert(cred("inv_alpha", "prj_game", "ldd_alpha"))
        .unwrap();

    let (api, seen) = fake_api(|_| (200, redeemed_body("inv_beta", "ldd_beta")));
    let client = PlayClient::new(api).unwrap();
    let r = run(client.redeem("prj_launcher", "TICKET_abc", &hashes(), "DESKTOP-1")).unwrap();
    assert_eq!(r.invite_id, "inv_beta");
    assert_eq!(
        r.channels,
        vec![ChannelAccess {
            name: "beta".into(),
            label: "Beta".into(),
            private: true,
            launch_values: Default::default(),
        }]
    );
    store.upsert(r.stored()).unwrap();

    let mut got = store.load().unwrap();
    got.sort_by(|a, b| a.invite_id.cmp(&b.invite_id));
    assert_eq!(
        got,
        vec![
            cred("inv_alpha", "prj_game", "ldd_alpha"),
            cred("inv_beta", "prj_game", "ldd_beta")
        ]
    );

    // The wire shape: POST /play/v1/redeem, no credential headers.
    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        (reqs[0].method.as_str(), reqs[0].path.as_str()),
        ("POST", "/play/v1/redeem")
    );
    assert_eq!(
        reqs[0].body,
        json!({
            "launcher": "prj_launcher",
            "ticket": "TICKET_abc",
            "device": {"hashes": {"prj_game": device_hash("prj_game").unwrap()}, "name": "DESKTOP-1"}
        })
    );
    assert!(!reqs[0].headers.contains_key("authorization"));
    assert!(!reqs[0].headers.contains_key("x-ludix-device"));
}

#[test]
fn same_invite_redeem_replaces_its_credential() {
    let dir = tempfile::tempdir().unwrap();
    let store = AccessStore::new(dir.path());
    store
        .upsert(cred("inv_alpha", "prj_game", "ldd_alpha"))
        .unwrap();
    store
        .upsert(cred("inv_beta", "prj_game", "ldd_old"))
        .unwrap();
    store
        .upsert(cred("inv_beta", "prj_game", "ldd_new"))
        .unwrap();
    let mut got = store.load().unwrap();
    got.sort_by(|a, b| a.invite_id.cmp(&b.invite_id));
    assert_eq!(
        got,
        vec![
            cred("inv_alpha", "prj_game", "ldd_alpha"),
            cred("inv_beta", "prj_game", "ldd_new")
        ]
    );
    assert!(store.remove_invite("inv_beta").unwrap());
    assert!(!store.remove_invite("inv_beta").unwrap());
    assert_eq!(
        store.load().unwrap(),
        vec![cred("inv_alpha", "prj_game", "ldd_alpha")]
    );
    // Atomic writes leave no temp file behind.
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
}

#[test]
fn last_known_access_survives_restart_and_leaves_with_its_invite() {
    let dir = tempfile::tempdir().unwrap();
    let known = KnownAccess {
        project: "prj_game".into(),
        channels: vec![ChannelAccess {
            name: "beta".into(),
            label: "Beta".into(),
            private: false,
            launch_values: Default::default(),
        }],
        access_ends_at: Some("2027-01-01T00:00:00Z".into()),
        game: None,
    };
    {
        let store = AccessStore::new(dir.path());
        store
            .upsert(cred("inv_beta", "prj_game", "ldd_beta"))
            .unwrap();
        store.set_known("inv_beta", known.clone()).unwrap();
    }
    let store = AccessStore::new(dir.path());
    assert_eq!(store.known().get("inv_beta"), Some(&known));
    // The cache holds channel names, never the credential.
    let cache = std::fs::read_to_string(dir.path().join(KNOWN_FILE)).unwrap();
    assert!(
        cache.contains("beta") && !cache.contains("ldd_beta"),
        "{cache}"
    );
    store.remove_invite("inv_beta").unwrap();
    assert!(store.known().is_empty());
}

#[cfg(windows)]
#[test]
fn dpapi_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let store = AccessStore::new(dir.path());
    let secret = "ldd_SECRET_0123456789abcdefghijklmnopqrstuvwxyz";
    store.upsert(cred("inv_one", "prj_game", secret)).unwrap();
    assert_eq!(
        store.load().unwrap(),
        vec![cred("inv_one", "prj_game", secret)]
    );

    // The file is a DPAPI blob: neither the credential nor the JSON around it is readable.
    let path = dir.path().join(ACCESS_FILE);
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for needle in [secret, "ldd_", "inv_one", "credential", "prj_game"] {
        assert!(!text.contains(needle), "access.bin shows {needle:?}");
    }
    let utf16: Vec<u8> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(!bytes.windows(utf16.len()).any(|w| w == utf16.as_slice()));

    // A changed blob does not decrypt.
    let mut bad = bytes.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0x55;
    std::fs::write(&path, &bad).unwrap();
    match store.load() {
        Err(StoreError::Unreadable(s)) => {
            assert_eq!(s.path, dir.path().join(SET_ASIDE_FILE));
            assert!(s.reason.contains("decrypt"), "{}", s.reason);
        }
        other => panic!("a tampered access.bin must not decrypt: {other:?}"),
    }
    // It is kept aside, not overwritten, and the store starts over.
    assert_eq!(std::fs::read(dir.path().join(SET_ASIDE_FILE)).unwrap(), bad);
    assert!(!path.exists());
    assert_eq!(store.load().unwrap(), vec![]);
    assert_eq!(
        store
            .upsert(cred("inv_two", "prj_game", "ldd_two"))
            .unwrap(),
        None
    );
    assert_eq!(
        store.load().unwrap(),
        vec![cred("inv_two", "prj_game", "ldd_two")]
    );
}

#[test]
fn unreadable_access_bin_is_set_aside_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = AccessStore::new(dir.path());
    let garbage = b"\x01\x02 not a DPAPI blob, not JSON".to_vec();
    std::fs::write(dir.path().join(ACCESS_FILE), &garbage).unwrap();

    // A redeem still saves its credential, and says what it set aside.
    let set_aside = store
        .upsert(cred("inv_new", "prj_game", "ldd_new"))
        .unwrap()
        .expect("the unreadable file is reported");
    assert_eq!(set_aside.path, dir.path().join(SET_ASIDE_FILE));
    assert_eq!(std::fs::read(&set_aside.path).unwrap(), garbage);
    assert_eq!(
        store.load().unwrap(),
        vec![cred("inv_new", "prj_game", "ldd_new")]
    );

    // remove_invite reports it too (as an error: nothing could be removed from it). A second
    // unreadable file gets a name of its own: the first one set aside is never overwritten.
    std::fs::write(dir.path().join(ACCESS_FILE), b"junk").unwrap();
    let second = match store.remove_invite("inv_new") {
        Err(StoreError::Unreadable(s)) => s.path,
        other => panic!("expected Unreadable, got {other:?}"),
    };
    assert_ne!(second, dir.path().join(SET_ASIDE_FILE));
    assert_eq!(second.parent(), Some(dir.path()));
    assert!(second
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with(SET_ASIDE_FILE));
    assert_eq!(std::fs::read(&second).unwrap(), b"junk");
    assert_eq!(
        std::fs::read(dir.path().join(SET_ASIDE_FILE)).unwrap(),
        garbage
    );
    // And a third.
    std::fs::write(dir.path().join(ACCESS_FILE), b"more junk").unwrap();
    let third = match store.load() {
        Err(StoreError::Unreadable(s)) => s.path,
        other => panic!("expected Unreadable, got {other:?}"),
    };
    assert!(third != second && third != dir.path().join(SET_ASIDE_FILE));
    assert_eq!(std::fs::read(&second).unwrap(), b"junk");
    assert_eq!(std::fs::read(&third).unwrap(), b"more junk");
    assert_eq!(store.load().unwrap(), vec![]);
}

#[test]
fn remove_if_forgets_an_invite_only_with_that_credential() {
    let dir = tempfile::tempdir().unwrap();
    let store = AccessStore::new(dir.path());
    store
        .upsert(cred("inv_one", "prj_game", "ldd_new"))
        .unwrap();
    store
        .set_known(
            "inv_one",
            KnownAccess {
                project: "prj_game".into(),
                channels: vec![],
                access_ends_at: None,
                game: None,
            },
        )
        .unwrap();
    // An older credential of the same invite (a newer redeem replaced it): kept.
    assert!(!store.remove_if("inv_one", "ldd_old").unwrap());
    assert_eq!(
        store.load().unwrap(),
        vec![cred("inv_one", "prj_game", "ldd_new")]
    );
    assert!(store.known().contains_key("inv_one"));
    // The stored one: removed, with its known access.
    assert!(store.remove_if("inv_one", "ldd_new").unwrap());
    assert_eq!(store.load().unwrap(), vec![]);
    assert!(store.known().is_empty());
    assert!(!store.remove_if("inv_one", "ldd_new").unwrap());
}

#[test]
fn redeem_sends_a_computer_name_of_at_most_255_characters() {
    let (api, seen) = fake_api(|_| (200, redeemed_body("inv_beta", "ldd_beta")));
    let client = PlayClient::new(api).unwrap();
    // Multi-byte letters and characters outside the BMP, around a long run.
    let long = format!("  {}{}  ", "א".repeat(200), "😀".repeat(100));
    run(client.redeem("prj_launcher", "TICKET_abc", &hashes(), &long)).unwrap();
    let sent = seen.lock().unwrap()[0].body["device"]["name"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(sent.chars().count() <= 255, "{}", sent.chars().count());
    assert!(sent.encode_utf16().count() <= 255);
    assert!(
        long.trim().starts_with(&sent),
        "a prefix, cut on a character"
    );
    assert!(sent.starts_with('א') && sent.chars().count() >= 200);
    // A short name goes as it is (trimmed).
    let (api, seen) = fake_api(|_| (200, redeemed_body("inv_beta", "ldd_beta")));
    let client = PlayClient::new(api).unwrap();
    run(client.redeem("prj_launcher", "TICKET_abc", &hashes(), " DESKTOP-1 ")).unwrap();
    assert_eq!(seen.lock().unwrap()[0].body["device"]["name"], "DESKTOP-1");
}

#[test]
fn concurrent_store_updates_are_not_lost() {
    let dir = tempfile::tempdir().unwrap();
    let threads: Vec<_> = (0..16)
        .map(|i| {
            // Separate values on the same folder, as separate commands would hold.
            let store = AccessStore::new(dir.path());
            std::thread::spawn(move || {
                for round in 0..3 {
                    store
                        .upsert(cred(
                            &format!("inv_{i}"),
                            "prj_game",
                            &format!("ldd_{i}_{round}"),
                        ))
                        .unwrap();
                    store
                        .set_known(
                            &format!("inv_{i}"),
                            KnownAccess {
                                project: "prj_game".into(),
                                channels: vec![],
                                access_ends_at: None,
                                game: None,
                            },
                        )
                        .unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let store = AccessStore::new(dir.path());
    let list = store.load().unwrap();
    assert_eq!(list.len(), 16, "{list:?}");
    assert!(list.iter().all(|c| c.credential.ends_with("_2")));
    assert_eq!(store.known().len(), 16);
}

// ---------------------------------------------------------------------------------------------
// Device identity
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_access_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("access.bin");
    // Left by a crash, readable by all.
    std::fs::write(dir.path().join("access.bin.tmp"), b"old").unwrap();
    let store = AccessStore::new(dir.path());
    for invite in ["inv_1", "inv_2"] {
        let entry = StoredCredential {
            invite_id: invite.into(),
            project: "prj_game".into(),
            credential: "ldd_1".into(),
        };
        store.upsert(entry).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(store.load().unwrap().len(), 2);
}

#[cfg(target_os = "macos")]
#[test]
fn a_macs_id_is_its_hardware_uuid() {
    use sha2::{Digest, Sha256};
    let out = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let line = text.lines().find(|l| l.contains("IOPlatformUUID")).unwrap();
    let uuid = line.split('"').nth(3).unwrap().replace('-', "");
    let want = hex::encode(Sha256::digest(format!("{uuid}prj_game")));
    // Not `assert_eq`: a failure must not print the id.
    assert!(device_hash("prj_game").unwrap() == want);
}

#[test]
fn device_hash_is_per_project_sha256_hex() {
    let a = device_hash("prj_a").unwrap();
    assert_eq!(a.len(), 64);
    assert!(
        a.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{a}"
    );
    assert_eq!(a, device_hash("prj_a").unwrap(), "stable");
    assert_ne!(a, device_hash("prj_b").unwrap(), "differs per project");
    assert!(!computer_name().is_empty());
}

#[cfg(windows)]
#[test]
fn device_hash_is_sha256_of_machine_guid_then_project() {
    use sha2::{Digest, Sha256};
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
            "/reg:64",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let guid = text
        .lines()
        .find(|l| l.contains("MachineGuid"))
        .and_then(|l| l.split_whitespace().last())
        .expect("MachineGuid")
        .to_string();
    let want = hex::encode(Sha256::digest(format!("{guid}prj_game").as_bytes()));
    assert_eq!(device_hash("prj_game").unwrap(), want);
}

// ---------------------------------------------------------------------------------------------
// /play/v1 client
// ---------------------------------------------------------------------------------------------

#[test]
fn play_client_refuses_http_outside_loopback() {
    assert!(PlayClient::new(Url::parse("http://api.ludix.gg").unwrap()).is_err());
    assert!(PlayClient::new(Url::parse("https://api.ludix.gg").unwrap()).is_ok());
    assert!(PlayClient::new(Url::parse("http://localhost:8000").unwrap()).is_ok());
}

fn redeem_error(status: u16, body: Value) -> PlayError {
    let (api, _) = fake_api(move |_| (status, body.to_string()));
    let client = PlayClient::new(api).unwrap();
    run(client.redeem("prj_launcher", "T", &hashes(), "PC")).unwrap_err()
}

#[test]
fn redeem_errors_show_the_server_message_else_the_spec_text() {
    // R7: the server's message when present and non-empty.
    let e = redeem_error(
        409,
        json!({"code": "revoked", "message": "Server says no.", "kind": null}),
    );
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::NONE),
        "Server says no."
    );

    let cases: &[(u16, Value, &str)] = &[
        (409, json!({"code": "ticket_invalid", "kind": null}), "This invite link was already used. Press the button on the invite page again."),
        (409, json!({"code": "revoked", "message": "", "kind": null}), "This invite was cancelled. Ask the Aurora Online team if you think this is a mistake."),
        (409, json!({"code": "link_expired", "message": "  ", "kind": "personal"}), "This invite link has expired. Ask the Aurora Online team to send it again."),
        (409, json!({"code": "used_up", "kind": "personal"}), "This invite is already used on 3 computers. Ask the team to remove one, or for a new invite."),
        (409, json!({"code": "used_up", "kind": "shared"}), "This link has been used up. Ask the Aurora Online team for a new one."),
        (404, json!({"code": "not_found", "kind": null}), "This invite link isn't valid. Check that you copied the whole link."),
        (409, json!({"code": "unavailable", "kind": null}), "This invite can't be used right now. Ask the Aurora Online team."),
        (429, json!({"code": "rate_limited"}), "Too many tries. Wait a few minutes and try again."),
        (429, json!({}), "Too many tries. Wait a few minutes and try again."),
        (500, json!({"code": "boom", "message": "Traceback: secret detail"}), OUR_FAULT),
        (502, json!(null), OUR_FAULT),
        (409, json!({"code": "something_new"}), OUR_FAULT),
        // A request the server can't take (e.g. a field too long) is our fault, whatever it says.
        (422, json!({"code": "invalid_request"}), OUR_FAULT),
        (422, json!({"code": "invalid_request", "message": "device.name: too long"}), OUR_FAULT),
    ];
    for (status, body, want) in cases {
        let e = redeem_error(*status, body.clone());
        assert_eq!(
            e.player_text("Aurora Online", ChannelHint::NONE),
            *want,
            "{status} {body}"
        );
    }
    let e = redeem_error(409, json!({"code": "access_ended", "kind": null}));
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::label("Beta")),
        "The Aurora Online Beta has ended for this invite."
    );
    // R12: only the channel name known: its first letter capitalised.
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::name("beta")),
        "The Aurora Online Beta has ended for this invite."
    );
    // No channel known at all: §16.2's text, never new wording.
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::NONE),
        "This invite can't be used right now. Ask the Aurora Online team."
    );

    // The 401 path (lost access, §8.6).
    let e = redeem_error(401, json!({"code": "revoked"}));
    assert!(matches!(&e, PlayError::Denied { code, .. } if code == "revoked"));
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::label("Closed Beta")),
        "Your Closed Beta access has ended."
    );
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::name("beta")),
        "Your Beta access has ended."
    );
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::NONE),
        "This invite can't be used right now. Ask the Aurora Online team."
    );
    let e = redeem_error(401, json!({"code": "ended", "message": "Beta is over."}));
    assert_eq!(
        e.player_text("Aurora Online", ChannelHint::NONE),
        "Beta is over."
    );

    // Nothing listening: a network error.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client =
        PlayClient::new(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()).unwrap();
    let e = run(client.redeem("prj_launcher", "T", &hashes(), "PC")).unwrap_err();
    assert_eq!(e.player_text("Aurora Online", ChannelHint::NONE), OUR_FAULT);
}

#[test]
fn access_sends_batches_of_20_in_request_order() {
    let (api, seen) = fake_api(|req| {
        let results: Vec<Value> = req.body["credentials"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let cred = c["credential"].as_str().unwrap();
                if cred.ends_with("_7") {
                    json!({"ok": false, "code": "revoked"})
                } else {
                    json!({"ok": true, "project": "prj_game", "channels": [{"name": cred, "label": "L"}], "access_ends_at": null})
                }
            })
            .collect();
        (200, json!({ "results": results }).to_string())
    });
    let client = PlayClient::new(api).unwrap();
    let creds: Vec<DeviceCredential> = (0..45)
        .map(|i| DeviceCredential {
            credential: format!("ldd_{i}"),
            device: device_hash("prj_game").unwrap(),
        })
        .collect();
    let results = run(client.access(&creds)).unwrap();
    assert_eq!(results.len(), 45);
    for (i, r) in results.iter().enumerate() {
        match r {
            AccessResult::Denied { code } => {
                assert_eq!(i, 7);
                assert_eq!(code, "revoked");
            }
            AccessResult::Granted(k) => assert_eq!(k.channels[0].name, format!("ldd_{i}")),
        }
    }
    let reqs = seen.lock().unwrap().clone();
    let sizes: Vec<usize> = reqs
        .iter()
        .map(|r| r.body["credentials"].as_array().unwrap().len())
        .collect();
    assert_eq!(sizes, vec![20, 20, 5]);
    assert!(reqs
        .iter()
        .all(|r| r.method == "POST" && r.path == "/play/v1/access"));
    assert_eq!(
        reqs[0].body["credentials"][0],
        json!({"credential": "ldd_0", "device": device_hash("prj_game").unwrap()})
    );
    assert!(run(client.access(&[])).unwrap().is_empty());
}

/// Part A: `/access` and `/redeem` list each channel with `private`; a missing flag (an older
/// server, or a cache written before it) means private.
#[test]
fn channels_carry_the_private_flag_and_default_to_private() {
    let channels = json!([
        {"name": "beta", "label": "Beta", "private": false},
        {"name": "alpha", "label": "Alpha", "private": true},
        {"name": "old", "label": "Old"}
    ]);
    let flags = |list: &[ChannelAccess]| -> Vec<(String, bool)> {
        list.iter().map(|c| (c.name.clone(), c.private)).collect()
    };
    let want = vec![
        ("beta".to_string(), false),
        ("alpha".to_string(), true),
        ("old".to_string(), true),
    ];
    let ch = channels.clone();
    let (api, _) = fake_api(move |req| {
        let body = if req.path.ends_with("/redeem") {
            json!({"credential": "ldd_x", "invite_id": "inv_x", "project": "prj_game", "channels": ch})
        } else {
            json!({"results": [{"ok": true, "project": "prj_game", "channels": ch}]})
        };
        (200, body.to_string())
    });
    let client = PlayClient::new(api).unwrap();
    let r = run(client.redeem("prj_launcher", "TICKET_abc", &hashes(), "PC")).unwrap();
    assert_eq!(flags(&r.channels), want);
    assert_eq!(flags(&r.known().channels), want);
    let creds = [DeviceCredential {
        credential: "ldd_x".into(),
        device: "d".into(),
    }];
    match run(client.access(&creds)).unwrap().pop() {
        Some(AccessResult::Granted(k)) => assert_eq!(flags(&k.channels), want),
        other => panic!("{other:?}"),
    }
    // A cache written before the field reads as private.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(KNOWN_FILE),
        json!({"inv_x": {"project": "prj_game", "channels": [{"name": "beta", "label": "Beta"}]}})
            .to_string(),
    )
    .unwrap();
    assert!(AccessStore::new(dir.path()).known()["inv_x"].channels[0].private);
}

#[test]
fn access_with_a_short_answer_is_our_fault() {
    let (api, _) = fake_api(|_| (200, json!({"results": []}).to_string()));
    let client = PlayClient::new(api).unwrap();
    let creds = [DeviceCredential {
        credential: "ldd_x".into(),
        device: "d".into(),
    }];
    let e = run(client.access(&creds)).unwrap_err();
    assert_eq!(e.player_text("G", ChannelHint::NONE), OUR_FAULT);
}

#[test]
fn leave_sends_device_headers_and_counts_401_as_done() {
    let (api, seen) = fake_api(|req| {
        if req.headers.get("authorization").map(String::as_str) == Some("Bearer ldd_gone") {
            (401, json!({"code": "invalid", "message": "x"}).to_string())
        } else {
            (204, String::new())
        }
    });
    let client = PlayClient::new(api).unwrap();
    let c = DeviceCredential {
        credential: "ldd_live".into(),
        device: "abc123".into(),
    };
    run(client.leave(&c)).unwrap();
    let gone = DeviceCredential {
        credential: "ldd_gone".into(),
        device: "abc123".into(),
    };
    run(client.leave(&gone)).unwrap();
    let reqs = seen.lock().unwrap().clone();
    assert_eq!(
        (reqs[0].method.as_str(), reqs[0].path.as_str()),
        ("DELETE", "/play/v1/device")
    );
    assert_eq!(reqs[0].headers["authorization"], "Bearer ldd_live");
    assert_eq!(reqs[0].headers["x-ludix-device"], "abc123");

    let (api, _) = fake_api(|_| (500, String::new()));
    let e = run(PlayClient::new(api).unwrap().leave(&c)).unwrap_err();
    assert_eq!(e.player_text("G", ChannelHint::NONE), OUR_FAULT);
}

#[test]
fn secrets_stay_out_of_debug_output() {
    let c = cred("inv", "prj", "ldd_SECRET");
    assert!(!format!("{c:?}").contains("ldd_SECRET"));
    let d = DeviceCredential {
        credential: "ldd_SECRET".into(),
        device: "h".into(),
    };
    assert!(!format!("{d:?}").contains("ldd_SECRET"));
}

#[test]
fn redirects_from_the_api_are_not_followed() {
    // Another host the redirect points at: it must never see a request (or the credential).
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let target = format!("http://{}/steal", other.local_addr().unwrap());
    let (api, seen) = fake_api(move |_| (302, target.clone()));
    let client = PlayClient::new(api).unwrap();

    let e = run(client.redeem("prj_launcher", "T", &hashes(), "PC")).unwrap_err();
    assert_eq!(e.player_text("G", ChannelHint::label("Beta")), OUR_FAULT);
    let c = DeviceCredential {
        credential: "ldd_secret".into(),
        device: "h".into(),
    };
    let e = run(client.leave(&c)).unwrap_err();
    assert_eq!(e.player_text("G", ChannelHint::NONE), OUR_FAULT);
    let e = run(client.access(std::slice::from_ref(&c))).unwrap_err();
    assert_eq!(e.player_text("G", ChannelHint::NONE), OUR_FAULT);

    assert_eq!(seen.lock().unwrap().len(), 3, "the API itself was asked");
    std::thread::sleep(std::time::Duration::from_millis(200));
    match other.accept() {
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
        other => panic!("the redirect target got a connection: {other:?}"),
    }
}
