//! The invite access store (DPAPI `access.bin` plus the last known access), the device hash and the
//! `/play/v1` client, against a small fake API on a local port.

use ludix_launcher::access::{
    computer_name, device_hash, AccessResult, AccessStore, ChannelAccess, DeviceCredential,
    KnownAccess, PlayClient, PlayError, StoredCredential, ACCESS_FILE, KNOWN_FILE, OUR_FAULT,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use url::Url;

// ---------------------------------------------------------------------------------------------
// Fake /play/v1
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Value,
}

type Handler = dyn Fn(&Req) -> (u16, String) + Send + Sync;

/// Serves every connection with `handler`; returns the API base and the recorded requests.
fn fake_api(
    handler: impl Fn(&Req) -> (u16, String) + Send + Sync + 'static,
) -> (Url, Arc<Mutex<Vec<Req>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let handler: Arc<Handler> = Arc::new(handler);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or_default().to_string();
            let path = parts.next().unwrap_or_default().to_string();
            let mut headers = BTreeMap::new();
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
            let len: usize = headers
                .get("content-length")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let req = Req {
                method,
                path,
                headers,
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            };
            let (status, payload) = handler(&req);
            log.lock().unwrap().push(req);
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    (base, seen)
}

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
    BTreeMap::from([("prj_game".to_string(), device_hash("prj_game"))])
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
            label: "Beta".into()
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
            "device": {"hashes": {"prj_game": device_hash("prj_game")}, "name": "DESKTOP-1"}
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
        }],
        access_ends_at: Some("2027-01-01T00:00:00Z".into()),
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
    assert!(
        store.load().is_err(),
        "a tampered access.bin must not decrypt"
    );
    // ...and the store recovers by starting over on the next redeem.
    store
        .upsert(cred("inv_two", "prj_game", "ldd_two"))
        .unwrap();
    assert_eq!(
        store.load().unwrap(),
        vec![cred("inv_two", "prj_game", "ldd_two")]
    );
}

// ---------------------------------------------------------------------------------------------
// Device identity
// ---------------------------------------------------------------------------------------------

#[test]
fn device_hash_is_per_project_sha256_hex() {
    let a = device_hash("prj_a");
    assert_eq!(a.len(), 64);
    assert!(
        a.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{a}"
    );
    assert_eq!(a, device_hash("prj_a"), "stable");
    assert_ne!(a, device_hash("prj_b"), "differs per project");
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
    assert_eq!(device_hash("prj_game"), want);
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
    assert_eq!(e.player_text("Aurora Online", None), "Server says no.");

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
    ];
    for (status, body, want) in cases {
        let e = redeem_error(*status, body.clone());
        assert_eq!(
            e.player_text("Aurora Online", None),
            *want,
            "{status} {body}"
        );
    }
    let e = redeem_error(409, json!({"code": "access_ended", "kind": null}));
    assert_eq!(
        e.player_text("Aurora Online", Some("Beta")),
        "The Aurora Online Beta has ended for this invite."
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
    assert_eq!(e.player_text("Aurora Online", None), OUR_FAULT);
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
            device: device_hash("prj_game"),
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
        json!({"credential": "ldd_0", "device": device_hash("prj_game")})
    );
    assert!(run(client.access(&[])).unwrap().is_empty());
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
    assert_eq!(e.player_text("G", None), OUR_FAULT);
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
    assert_eq!(e.player_text("G", None), OUR_FAULT);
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
