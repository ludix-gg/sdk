#![cfg(feature = "testkit")]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ludix_core::fetch::Fetcher;
use ludix_core::model::Policy;
use ludix_core::play::PlayFetcher;
use ludix_core::sign::{PublicKey, SigningKey};
use ludix_core::state::LocalState;
use ludix_core::sync::{resolve_channel, sync, Remote, Resolved};
use ludix_core::testkit::{self, publish_dir, windows_options, FakeHost, FakePlayApi};
use ludix_core::CoreError;

const PID: &str = "prj_test";
const CH: &str = "beta";

fn key() -> SigningKey {
    SigningKey::from_seed([7; 32])
}

fn fetcher(api: &FakePlayApi) -> PlayFetcher {
    PlayFetcher::with_device(api.api.clone(), "ldd_secret".into(), "a".repeat(64))
        .for_channel(PID, CH)
}

fn blob_rel(sha: &str) -> String {
    format!("p/{PID}/blobs/{sha}")
}

/// A published channel with one file; returns (release id, blob sha of that file).
fn publish(root: &Path, files: &[(&str, &[u8], Policy)]) -> String {
    publish_dir(root, &key(), PID, CH, 1, "1.0.0", files, &[])
}

fn sha_of(data: &[u8]) -> String {
    ludix_core::hash::sha256_bytes(data)
}

#[tokio::test]
async fn pointer_and_manifest_go_to_play_api() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    std::fs::create_dir_all(root.path().join(format!("p/{PID}/notes"))).unwrap();
    std::fs::write(root.path().join(format!("p/{PID}/notes/{CH}.json")), b"[]").unwrap();
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);

    f.get(&format!("p/{PID}/channels/{CH}.json")).await.unwrap();
    f.get(&format!("p/{PID}/channels/{CH}.json.sig?r=ab12"))
        .await
        .unwrap();
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    f.get(&format!("p/{PID}/releases/{rid}.json.sig"))
        .await
        .unwrap();
    assert_eq!(
        &f.get(&format!("p/{PID}/notes/{CH}.json")).await.unwrap()[..],
        b"[]"
    );

    let reqs = api.requests();
    let paths: Vec<&str> = reqs.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            format!("/play/v1/p/{PID}/channels/{CH}.json"),
            format!("/play/v1/p/{PID}/channels/{CH}.json.sig"),
            format!("/play/v1/p/{PID}/releases/{rid}.json"),
            format!("/play/v1/p/{PID}/releases/{rid}.json.sig"),
            format!("/play/v1/p/{PID}/notes/{CH}.json"),
        ]
    );
    for r in &reqs {
        assert_eq!(r.host, FakeHost::Api);
        assert_eq!(r.headers["authorization"], "Bearer ldd_secret");
        assert_eq!(r.headers["x-ludix-device"], "a".repeat(64));
    }
    // Missing objects and foreign paths.
    assert!(matches!(
        f.get(&format!("p/{PID}/channels/none.json")).await,
        Err(CoreError::NotFound(_))
    ));
    for bad in [
        format!("p/{PID}/other/x"),
        format!("p/other/channels/{CH}.json"),
        "channels/x.json".to_string(),
        format!("p/{PID}/blobs/../x"),
    ] {
        assert!(
            matches!(f.get(&bad).await, Err(CoreError::Invalid(_))),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn token_sends_only_authorization() {
    let root = tempfile::tempdir().unwrap();
    publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let api = FakePlayApi::start(root.path()).await;
    let f = PlayFetcher::with_token(api.api.clone(), "tok_proj".into()).for_channel(PID, CH);
    f.get(&format!("p/{PID}/channels/{CH}.json")).await.unwrap();
    let r = &api.requests()[0];
    assert_eq!(r.headers["authorization"], "Bearer tok_proj");
    assert!(!r.headers.contains_key("x-ludix-device"));
}

#[tokio::test]
async fn prepare_batches_by_500() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let shas: Vec<String> = (0..1001)
        .map(|i| testkit::put_blob(root.path(), PID, format!("blob {i}").as_bytes()))
        .collect();
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);

    // No manifest fetched yet: the release id is unknown.
    let rels: Vec<String> = shas.iter().map(|s| blob_rel(s)).collect();
    assert!(matches!(f.prepare(&rels).await, Err(CoreError::Invalid(_))));
    assert!(api.url_batches().is_empty());

    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    f.prepare(&rels).await.unwrap();
    let batches = api.url_batches();
    assert_eq!(
        batches.iter().map(|(_, b)| b.len()).collect::<Vec<_>>(),
        vec![500, 500, 1]
    );
    assert!(batches.iter().all(|(r, _)| *r == rid));
    let before = api.requests().len();
    // Prepared blobs need no further /urls calls.
    let got = f.get(&blob_rel(&shas[700])).await.unwrap();
    assert_eq!(&got[..], b"blob 700");
    assert_eq!(api.url_batches().len(), 3);
    assert_eq!(api.requests().len(), before + 1);
    // Rels that are not blobs are ignored; no blobs is a no-op.
    f.prepare(&[format!("p/{PID}/channels/{CH}.json")])
        .await
        .unwrap();
    f.prepare(&[]).await.unwrap();
    assert_eq!(api.url_batches().len(), 3);
}

#[tokio::test]
async fn unprepared_blob_asks_for_its_own_url() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    let sha = sha_of(b"hello");
    assert_eq!(&f.get(&blob_rel(&sha)).await.unwrap()[..], b"hello");
    assert_eq!(api.url_batches(), vec![(rid, vec![sha])]);
}

#[tokio::test]
async fn expired_url_refreshed_once_then_error() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let sha = sha_of(b"hello");
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    f.prepare(&[blob_rel(&sha)]).await.unwrap();

    // The server stops honouring the URL: one refresh, then it works.
    api.expire_issued_urls();
    assert_eq!(&f.get(&blob_rel(&sha)).await.unwrap()[..], b"hello");
    assert_eq!(api.url_batches().len(), 2);

    // The refreshed URL is cached: no third call.
    assert_eq!(&f.get(&blob_rel(&sha)).await.unwrap()[..], b"hello");
    assert_eq!(api.url_batches().len(), 2);

    // Refreshed URLs fail too: exactly one refresh, then an error.
    api.refuse_vault_blobs(true);
    api.expire_issued_urls();
    let err = f.get(&blob_rel(&sha)).await.unwrap_err();
    assert!(matches!(err, CoreError::Http(_)), "{err:?}");
    assert_eq!(api.url_batches().len(), 3);
}

#[tokio::test]
async fn url_past_expires_in_is_refreshed() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let sha = sha_of(b"hello");
    let api = FakePlayApi::start(root.path()).await;
    api.set_expires_in(0);
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    f.prepare(&[blob_rel(&sha)]).await.unwrap();
    assert_eq!(&f.get(&blob_rel(&sha)).await.unwrap()[..], b"hello");
    assert_eq!(api.url_batches().len(), 2);
}

#[tokio::test]
async fn public_blob_url_followed() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let sha = sha_of(b"hello");
    let api = FakePlayApi::start(root.path()).await;
    api.make_public(&sha);
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    f.prepare(&[blob_rel(&sha)]).await.unwrap();
    assert_eq!(&f.get(&blob_rel(&sha)).await.unwrap()[..], b"hello");
    let last = api.requests().pop().unwrap();
    assert_eq!(last.host, FakeHost::Blob);
    assert_eq!(last.path, format!("/cdn/p/{PID}/blobs/{sha}"));
    assert!(!last.headers.contains_key("authorization"));
}

#[tokio::test]
async fn access_denied_maps_code() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    for code in ["revoked", "ended", "removed", "invalid"] {
        api.deny(Some(code));
        let e = f.get(&format!("p/{PID}/channels/{CH}.json")).await;
        assert!(
            matches!(&e, Err(CoreError::AccessDenied(c)) if c == code),
            "{e:?}"
        );
        let e = f.prepare(&[blob_rel(&sha_of(b"hello"))]).await;
        assert!(
            matches!(&e, Err(CoreError::AccessDenied(c)) if c == code),
            "{e:?}"
        );
        let e = f.get(&blob_rel(&sha_of(b"hello"))).await;
        assert!(
            matches!(&e, Err(CoreError::AccessDenied(c)) if c == code),
            "{e:?}"
        );
    }
}

fn remote_for(api: &FakePlayApi) -> Remote {
    let mut r = Remote::new(
        Arc::new(fetcher(api)),
        PID.into(),
        PublicKey::from_base64(&key().public_b64()).unwrap(),
    );
    r.pointer_retry_delays = vec![Duration::from_millis(1); 2];
    r
}

#[tokio::test]
async fn private_resolve_passes_signed_vectors() {
    // The server-written fixture, served through /play/v1.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/vectors/signed");
    let pid = "prj_01j0interopfixture00000000";
    let rid = "rel_01j0interopfixture00000000";
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("p").join(pid);
    std::fs::create_dir_all(base.join("channels")).unwrap();
    std::fs::create_dir_all(base.join("releases")).unwrap();
    for (src, dst) in [
        ("pointer.json", "channels/live.json".to_string()),
        ("pointer.json.sig", "channels/live.json.sig".to_string()),
        ("manifest.json", format!("releases/{rid}.json")),
        ("manifest.json.sig", format!("releases/{rid}.json.sig")),
    ] {
        std::fs::copy(dir.join(src), base.join(dst)).unwrap();
    }
    let api = FakePlayApi::start(root.path()).await;
    let public = std::fs::read_to_string(dir.join("pubkey.b64")).unwrap();
    let remote = Remote::new(
        Arc::new(
            PlayFetcher::with_device(api.api.clone(), "ldd_x".into(), "b".repeat(64))
                .for_channel(pid, "live"),
        ),
        pid.into(),
        PublicKey::from_base64(&public).unwrap(),
    );
    let resolved = resolve_channel(&remote, &LocalState::default(), "live", Some("windows"))
        .await
        .unwrap();
    let Resolved::Current {
        pointer, manifest, ..
    } = resolved
    else {
        panic!("expected a current release");
    };
    assert_eq!(pointer.seq, 7);
    assert_eq!(manifest.files.len(), 4);
}

#[tokio::test]
async fn sync_through_play_fetcher() {
    let root = tempfile::tempdir().unwrap();
    publish(
        root.path(),
        &[
            ("a.txt", b"alpha", Policy::Managed),
            ("sub/b.txt", b"beta", Policy::Managed),
            ("c.txt", b"alpha", Policy::Managed),
        ],
    );
    let api = FakePlayApi::start(root.path()).await;
    let install = tempfile::tempdir().unwrap();
    sync(
        &remote_for(&api),
        install.path(),
        &windows_options(CH),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(install.path().join("a.txt")).unwrap(),
        b"alpha"
    );
    assert_eq!(
        std::fs::read(install.path().join("sub/b.txt")).unwrap(),
        b"beta"
    );
    // One /urls call for the two distinct blobs.
    let batches = api.url_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].1.len(), 2);
}

#[tokio::test]
async fn never_fetches_public_cdn_paths() {
    let root = tempfile::tempdir().unwrap();
    publish(
        root.path(),
        &[
            ("a.txt", b"private one", Policy::Managed),
            ("b.txt", b"public one", Policy::Managed),
        ],
    );
    std::fs::create_dir_all(root.path().join(format!("p/{PID}/notes"))).unwrap();
    std::fs::write(root.path().join(format!("p/{PID}/notes/{CH}.json")), b"[]").unwrap();
    let api = FakePlayApi::start(root.path()).await;
    api.make_public(&sha_of(b"public one"));
    let f = Arc::new(fetcher(&api));
    let mut remote = remote_for(&api);
    remote.fetcher = f.clone();
    let install = tempfile::tempdir().unwrap();
    sync(&remote, install.path(), &windows_options(CH), |_| {})
        .await
        .unwrap();
    f.get(&format!("p/{PID}/notes/{CH}.json")).await.unwrap();

    let reqs = api.requests();
    assert!(!reqs.is_empty());
    for r in &reqs {
        let path = r.path.split('?').next().unwrap();
        match r.host {
            FakeHost::Api => {
                assert!(path.starts_with("/play/v1/"), "API host got {path}");
                assert!(r.headers.contains_key("authorization"));
            }
            FakeHost::Blob => {
                // Only blob URLs from `/urls`: never a pointer, manifest or notes path.
                assert!(
                    path.contains("/blobs/") || path.starts_with("/v/"),
                    "blob host got {path}"
                );
                assert!(!path.contains("/channels/") && !path.contains("/releases/"));
                assert!(!path.contains("/notes/"));
                assert!(!r.headers.contains_key("authorization"), "{path}");
                assert!(!r.headers.contains_key("x-ludix-device"), "{path}");
            }
        }
    }
    // Every pointer, manifest and notes request was made on the API host.
    for needle in ["/channels/", "/releases/", "/notes/"] {
        assert!(reqs
            .iter()
            .filter(|r| r.path.contains(needle))
            .all(|r| r.host == FakeHost::Api));
        assert!(reqs.iter().any(|r| r.path.contains(needle)));
    }
    assert!(reqs.iter().filter(|r| r.host == FakeHost::Blob).count() >= 2);
}

#[tokio::test]
async fn expired_urls_refresh_in_batches() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let datas: Vec<Vec<u8>> = (0..1200)
        .map(|i| format!("blob {i}").into_bytes())
        .collect();
    let shas: Vec<String> = datas
        .iter()
        .map(|d| testkit::put_blob(root.path(), PID, d))
        .collect();
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    // Every prepared URL is already expired when it arrives.
    api.set_expires_in(0);
    let rels: Vec<String> = shas.iter().map(|s| blob_rel(s)).collect();
    f.prepare(&rels).await.unwrap();
    assert_eq!(api.url_batches().len(), 3);
    api.set_expires_in(900);
    for (sha, data) in shas.iter().zip(&datas) {
        assert_eq!(&f.get(&blob_rel(sha)).await.unwrap()[..], &data[..]);
    }
    // 1200 blobs renewed 500 at a time: 3 more calls, not 1200.
    let batches = api.url_batches();
    assert_eq!(
        batches.len(),
        6,
        "{:?}",
        batches.iter().map(|b| b.1.len()).collect::<Vec<_>>()
    );
    assert!(batches[3..]
        .iter()
        .all(|(r, b)| *r == rid && b.len() <= 500));
}

#[tokio::test]
async fn concurrent_gets_share_one_refresh() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let datas: Vec<Vec<u8>> = (0..40).map(|i| format!("blob {i}").into_bytes()).collect();
    let shas: Vec<String> = datas
        .iter()
        .map(|d| testkit::put_blob(root.path(), PID, d))
        .collect();
    let api = FakePlayApi::start(root.path()).await;
    let f = Arc::new(fetcher(&api));
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    api.set_expires_in(0);
    let rels: Vec<String> = shas.iter().map(|s| blob_rel(s)).collect();
    f.prepare(&rels).await.unwrap();
    api.set_expires_in(900);
    let mut set = tokio::task::JoinSet::new();
    for sha in shas {
        let f = f.clone();
        set.spawn(async move { f.get(&blob_rel(&sha)).await.unwrap() });
    }
    while let Some(r) = set.join_next().await {
        r.unwrap();
    }
    // The prepare call plus one shared refresh.
    assert_eq!(api.url_batches().len(), 2);
}

#[tokio::test]
async fn refresh_uses_the_release_a_blob_was_prepared_for() {
    let root = tempfile::tempdir().unwrap();
    let old = publish(root.path(), &[("a.txt", b"old", Policy::Managed)]);
    let new = publish_dir(
        root.path(),
        &key(),
        PID,
        CH,
        2,
        "2.0.0",
        &[("a.txt", b"new", Policy::Managed)],
        &[],
    );
    assert_ne!(old, new);
    let (old_sha, new_sha) = (sha_of(b"old"), sha_of(b"new"));
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{old}.json"))
        .await
        .unwrap();
    f.prepare(&[blob_rel(&old_sha)]).await.unwrap();
    // A newer release is resolved on the same fetcher.
    f.get(&format!("p/{PID}/releases/{new}.json"))
        .await
        .unwrap();
    api.expire_issued_urls();
    // The prepared blob refreshes for its own release; a never-prepared one uses the last manifest's.
    assert_eq!(&f.get(&blob_rel(&old_sha)).await.unwrap()[..], b"old");
    assert_eq!(&f.get(&blob_rel(&new_sha)).await.unwrap()[..], b"new");
    let releases: Vec<String> = api.url_batches().into_iter().map(|b| b.0).collect();
    assert_eq!(releases, vec![old.clone(), old, new]);
}

#[tokio::test]
async fn server_errors_keep_code_and_message() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let api = FakePlayApi::start(root.path()).await;
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    let e = f.get(&blob_rel(&sha_of(b"missing"))).await.unwrap_err();
    match e {
        CoreError::Play {
            status,
            code,
            message,
        } => {
            assert_eq!(status, 400);
            assert_eq!(code, "unknown_blob");
            assert_eq!(message, "That file is not part of this version.");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn api_redirect_to_blob_host_is_not_followed() {
    let root = tempfile::tempdir().unwrap();
    publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let api = FakePlayApi::start(root.path()).await;
    api.redirect_api_to_blob_host(true);
    let f = fetcher(&api);
    let e = f.get(&format!("p/{PID}/channels/{CH}.json")).await;
    assert!(matches!(e, Err(CoreError::Http(_))), "{e:?}");
    let reqs = api.requests();
    assert!(reqs.iter().all(|r| r.host == FakeHost::Api), "{reqs:?}");
    assert!(reqs
        .iter()
        .filter(|r| r.host == FakeHost::Blob)
        .all(|r| !r.headers.contains_key("authorization")));
}

#[tokio::test]
async fn blob_errors_never_show_the_presigned_url() {
    let root = tempfile::tempdir().unwrap();
    let rid = publish(root.path(), &[("a.txt", b"hello", Policy::Managed)]);
    let sha = sha_of(b"hello");
    let api = FakePlayApi::start(root.path()).await;
    api.presign_vault_urls(true);
    api.drop_blob_connections(true);
    let f = fetcher(&api);
    f.get(&format!("p/{PID}/releases/{rid}.json"))
        .await
        .unwrap();
    f.prepare(&[blob_rel(&sha)]).await.unwrap();
    let err = f.get(&blob_rel(&sha)).await.unwrap_err();
    assert!(matches!(err, CoreError::Http(_)), "{err:?}");
    let text = format!("{err} {err:?}");
    for leak in [
        "X-Amz",
        "presigned0secret",
        "?",
        "http://",
        "127.0.0.1",
        "/v/",
    ] {
        assert!(!text.contains(leak), "{leak:?} in {text}");
    }
    // The blob host was asked (with the presigned query), so this is the blob request's error.
    assert!(api
        .requests()
        .iter()
        .any(|r| r.host == FakeHost::Blob && r.path.contains("X-Amz-Signature")));
}
