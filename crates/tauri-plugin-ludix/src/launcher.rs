//! Launcher self-update on top of `tauri-plugin-updater` (which must be registered by the app,
//! with the minisign `pubkey` in its own `plugins.updater` config).
//!
//! JSON shapes (camelCase; the JS SDK mirrors them):
//! ```json
//! launcher_check   -> { "available": true, "version": "1.4.0", "notes": "..." }   // or { "available": false }
//! launcher_install -> { "installed": true }   // or { "installed": false } when there is no update
//! launcher_install onEvent: { "downloaded": 1024, "total": 4096 }   // cumulative bytes; total omitted if unknown
//! launcher_install onEvent: { "downloaded": 4096, "total": 4096, "installing": true }   // last: about to install
//! ```
//! The `installing` event comes once, after the download, [`INSTALL_NOTICE`] before the installer starts: on
//! Windows the installer ends the process, so this is the page's only chance to say the launcher is restarting.
//! `launcher_install` never relaunches the app: the caller does that. Progress is throttled to
//! [`PROGRESS_INTERVAL`] and the last event always carries the final byte count. Without a
//! `launcher` section in the plugin config both commands fail with `NotConfigured`; so do they
//! when the updater plugin is not registered.

use crate::error::{Error, ErrorKind};
use crate::events::PROGRESS_INTERVAL;
use crate::Ludix;
use serde::Serialize;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::Runtime;
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use url::Url;

/// `{ available, version?, notes? }`; absent fields are omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherCheckDto {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// Result of `launcher_install`. `installed: false` means no update was available (not an error).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherInstallDto {
    pub installed: bool,
}

/// Download progress event, cumulative bytes. `installing` (only serialized when true) marks the last event: the
/// download is done and the installer starts in [`INSTALL_NOTICE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherProgressDto {
    pub downloaded: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub installing: bool,
}

/// How long `launcher_install` waits between the `installing` event and starting the installer, so the page can
/// show "Restarting the launcher…" before the window goes (the Windows installer ends the process at once).
pub const INSTALL_NOTICE: Duration = Duration::from_millis(1000);

/// `{cdn}/p/{project}/launcher/{channel}.json`, for a `cdn` with or without trailing slash or
/// path prefix. Query and fragment of `cdn` are dropped; project and channel are escaped.
pub fn endpoint(cdn: &Url, project: &str, channel: &str) -> Result<Url, Error> {
    if project.is_empty() || channel.is_empty() {
        return Err(Error::invalid(
            "launcher project and channel must not be empty",
        ));
    }
    let mut url = cdn.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.path_segments_mut()
        .map_err(|_| Error::invalid(format!("cdn {cdn} cannot be a base URL")))?
        .pop_if_empty()
        .extend(["p", project, "launcher", &format!("{channel}.json")]);
    Ok(url)
}

impl From<tauri_plugin_updater::Error> for Error {
    fn from(e: tauri_plugin_updater::Error) -> Error {
        use tauri_plugin_updater::Error as U;
        if let U::Io(io) = e {
            // Same io mapping as core (disk full -> DiskFull).
            return ludix_core::CoreError::from(io).into();
        }
        let kind = match &e {
            U::Network(_) | U::Reqwest(_) => {
                crate::diag::log("self-update", &e.to_string());
                return Error::new(ErrorKind::Network, crate::error::UNREACHABLE);
            }
            U::ReleaseNotFound => ErrorKind::Network,
            U::Minisign(_) | U::Base64(_) | U::SignatureUtf8(_) => ErrorKind::BadSignature,
            U::Http(_) => ErrorKind::Invalid,
            _ => ErrorKind::Invalid,
        };
        Error::new(kind, e.to_string())
    }
}

type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

/// Throttles chunk progress to one event per [`PROGRESS_INTERVAL`] and guarantees a final one.
struct Progress<F> {
    sink: F,
    clock: Clock,
    st: Mutex<ProgressState>,
}

#[derive(Default)]
struct ProgressState {
    downloaded: u64,
    last_at: Option<Instant>,
    last_sent: Option<u64>,
}

impl<F: Fn(LauncherProgressDto)> Progress<F> {
    fn new(sink: F) -> Self {
        Self::with_clock(sink, Box::new(Instant::now))
    }

    fn with_clock(sink: F, clock: Clock) -> Self {
        Progress {
            sink,
            clock,
            st: Mutex::default(),
        }
    }

    fn chunk(&self, len: usize, total: Option<u64>) {
        let mut st = self.st.lock().unwrap_or_else(|p| p.into_inner());
        st.downloaded += len as u64;
        let now = (self.clock)();
        if st
            .last_at
            .is_none_or(|t| now.saturating_duration_since(t) >= PROGRESS_INTERVAL)
        {
            st.last_at = Some(now);
            st.last_sent = Some(st.downloaded);
            (self.sink)(LauncherProgressDto {
                downloaded: st.downloaded,
                total,
                installing: false,
            });
        }
    }

    /// Deliver the final byte count unless it was already the last event sent.
    fn finish(&self, total: Option<u64>) {
        let mut st = self.st.lock().unwrap_or_else(|p| p.into_inner());
        if st.last_sent != Some(st.downloaded) {
            st.last_sent = Some(st.downloaded);
            (self.sink)(LauncherProgressDto {
                downloaded: st.downloaded,
                total,
                installing: false,
            });
        }
    }
}

impl<R: Runtime> Ludix<R> {
    /// Is there a newer launcher on the configured channel? `NotConfigured` without a `launcher`
    /// config section or without the updater plugin registered.
    pub async fn launcher_check(&self) -> Result<LauncherCheckDto, Error> {
        Ok(match self.launcher_update().await? {
            Some(u) => LauncherCheckDto {
                available: true,
                version: Some(u.version),
                notes: u.body,
            },
            None => LauncherCheckDto {
                available: false,
                version: None,
                notes: None,
            },
        })
    }

    /// Re-check, then download, verify the signature and install, streaming progress. Does not
    /// relaunch. Returns `installed: false` if there is no update. On Windows the installer may
    /// end the process during the install step.
    pub async fn launcher_install(
        &self,
        on_progress: impl Fn(LauncherProgressDto) + Send + Sync,
    ) -> Result<LauncherInstallDto, Error> {
        let _busy = self.launcher_guard()?;
        refuse_if_game_ops(self.ops.any_op())?;
        let Some(update) = self.launcher_update().await? else {
            return Ok(LauncherInstallDto { installed: false });
        };
        let (bytes, last) = download(&update, &on_progress).await?;
        // A game update may have started during the download; the installer can end the process.
        refuse_if_game_ops(self.ops.any_op())?;
        announce_install(&on_progress, last, INSTALL_NOTICE).await;
        refuse_if_game_ops(self.ops.any_op())?;
        update.install(bytes)?;
        Ok(LauncherInstallDto { installed: true })
    }

    /// Rust-only (for e2e tests, not an IPC command): check, then download and verify the
    /// signature WITHOUT installing. Returns the downloaded byte count, or `None` if no update.
    pub async fn launcher_download(&self) -> Result<Option<u64>, Error> {
        let _busy = self.launcher_guard()?;
        let Some(update) = self.launcher_update().await? else {
            return Ok(None);
        };
        Ok(Some(download(&update, &|_| {}).await?.0.len() as u64))
    }

    fn launcher_guard(&self) -> Result<BusyGuard<'_>, Error> {
        BusyGuard::take(&self.launcher_busy)
    }

    async fn launcher_update(&self) -> Result<Option<Update>, Error> {
        Ok(self.launcher_updater()?.check().await?)
    }

    fn launcher_updater(&self) -> Result<Updater, Error> {
        let l = self.launcher.as_ref().ok_or_else(|| {
            Error::new(
                ErrorKind::NotConfigured,
                "no `launcher` section in the ludix plugin config",
            )
        })?;
        let url = endpoint(&self.cdn, &l.project, &l.channel)?;
        // `updater_builder` panics when tauri-plugin-updater is not registered; the default hook prints
        // that panic once on stderr, which is expected for this misconfiguration. Needs
        // `panic = "unwind"`: hosts built with `panic = "abort"` must register the updater plugin.
        let builder = catch_unwind(AssertUnwindSafe(|| self.app.updater_builder())).map_err(|_| {
            Error::new(
                ErrorKind::NotConfigured,
                "tauri-plugin-updater is not registered (add tauri_plugin_updater::Builder::new().build() and plugins.updater.pubkey)",
            )
        })?;
        Ok(builder.endpoints(vec![url])?.build()?)
    }
}

/// Held while a launcher install or download runs; dropping it (also on error or panic) frees it.
struct BusyGuard<'a>(&'a AtomicBool);

impl<'a> BusyGuard<'a> {
    fn take(flag: &'a AtomicBool) -> Result<Self, Error> {
        if flag.swap(true, Ordering::AcqRel) {
            return Err(Error::new(ErrorKind::Busy, "launcher update in progress"));
        }
        Ok(BusyGuard(flag))
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Downloads and verifies the update; returns the bytes and the final progress (what `announce_install` repeats).
async fn download(
    update: &Update,
    on_progress: &(impl Fn(LauncherProgressDto) + Send + Sync),
) -> Result<(Vec<u8>, LauncherProgressDto), Error> {
    let progress = Progress::new(on_progress);
    let total = AtomicU64::new(0);
    let bytes = update
        .download(
            |len, t| {
                if let Some(t) = t {
                    total.store(t, Ordering::Relaxed);
                }
                progress.chunk(len, t);
            },
            || {},
        )
        .await?;
    let t = total.load(Ordering::Relaxed);
    let t = (t > 0).then_some(t);
    progress.finish(t);
    let last = LauncherProgressDto {
        downloaded: bytes.len() as u64,
        total: t,
        installing: false,
    };
    Ok((bytes, last))
}

/// Tells the page the installer is about to start (the last progress event, with `installing`), then waits
/// `notice` so it can show that before the Windows installer ends the process.
async fn announce_install(
    on_progress: &(impl Fn(LauncherProgressDto) + Send + Sync),
    last: LauncherProgressDto,
    notice: Duration,
) {
    on_progress(LauncherProgressDto {
        installing: true,
        ..last
    });
    tokio::time::sleep(notice).await;
}

/// The installer may end the process (Windows), which would kill a game update partway.
fn refuse_if_game_ops(any_op: bool) -> Result<(), Error> {
    if any_op {
        return Err(Error::new(
            ErrorKind::Busy,
            "a game update is in progress; retry when it finishes",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn install_refused_while_a_game_op_runs() {
        use crate::game::{Op, Ops};
        let ops = Ops::new().0;
        assert!(refuse_if_game_ops(ops.any_op()).is_ok());
        ops.begin("a", std::path::PathBuf::from("/a"), Op::Update, None)
            .unwrap();
        assert_eq!(
            refuse_if_game_ops(ops.any_op()).unwrap_err().kind,
            ErrorKind::Busy
        );
        ops.end("a");
        assert!(refuse_if_game_ops(ops.any_op()).is_ok());
    }

    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    fn ep(cdn: &str) -> String {
        endpoint(&Url::parse(cdn).unwrap(), "prj_x", "live")
            .unwrap()
            .to_string()
    }

    #[test]
    fn endpoint_plain_and_trailing_slash() {
        assert_eq!(
            ep("https://cdn.ludix.gg"),
            "https://cdn.ludix.gg/p/prj_x/launcher/live.json"
        );
        assert_eq!(
            ep("https://cdn.ludix.gg/"),
            "https://cdn.ludix.gg/p/prj_x/launcher/live.json"
        );
    }

    #[test]
    fn endpoint_keeps_path_prefix() {
        let want = "http://localhost:9000/public/p/prj_x/launcher/live.json";
        assert_eq!(ep("http://localhost:9000/public"), want);
        assert_eq!(ep("http://localhost:9000/public/"), want);
    }

    #[test]
    fn endpoint_drops_query_and_encodes_segments() {
        assert_eq!(
            ep("https://c.example/a?x=1#f"),
            "https://c.example/a/p/prj_x/launcher/live.json"
        );
        let u = endpoint(&Url::parse("https://c.example").unwrap(), "p/q", "be ta").unwrap();
        assert_eq!(
            u.as_str(),
            "https://c.example/p/p%2Fq/launcher/be%20ta.json"
        );
    }

    #[test]
    fn endpoint_rejects_empty_parts() {
        let cdn = Url::parse("https://c.example").unwrap();
        assert!(endpoint(&cdn, "", "live").is_err());
        assert!(endpoint(&cdn, "p", "").is_err());
    }

    #[test]
    fn dto_shapes() {
        let v = |d: &LauncherCheckDto| serde_json::to_value(d).unwrap();
        assert_eq!(
            v(&LauncherCheckDto {
                available: false,
                version: None,
                notes: None
            }),
            serde_json::json!({"available": false})
        );
        assert_eq!(
            v(&LauncherCheckDto {
                available: true,
                version: Some("1.0.0".into()),
                notes: Some("n".into())
            }),
            serde_json::json!({"available": true, "version": "1.0.0", "notes": "n"})
        );
        assert_eq!(
            serde_json::to_value(LauncherProgressDto {
                downloaded: 5,
                total: None,
                installing: false,
            })
            .unwrap(),
            serde_json::json!({"downloaded": 5})
        );
        assert_eq!(
            serde_json::to_value(LauncherProgressDto {
                downloaded: 5,
                total: Some(5),
                installing: true,
            })
            .unwrap(),
            serde_json::json!({"downloaded": 5, "total": 5, "installing": true})
        );
    }

    #[test]
    fn updater_errors_map_to_kinds() {
        use tauri_plugin_updater::Error as U;
        assert_eq!(
            Error::from(U::Network("https://cdn.example/x: 502".into())),
            Error::new(ErrorKind::Network, "Couldn't reach the update server.")
        );
        assert_eq!(Error::from(U::ReleaseNotFound).kind, ErrorKind::Network);
        assert_eq!(
            Error::from(U::SignatureUtf8("x".into())).kind,
            ErrorKind::BadSignature
        );
        assert_eq!(
            Error::from(U::Io(std::io::Error::other("x"))).kind,
            ErrorKind::Io
        );
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert_eq!(Error::from(U::Io(full)).kind, ErrorKind::DiskFull);
        let sig = minisign_verify::Signature::decode("not a signature")
            .err()
            .unwrap();
        assert_eq!(Error::from(U::Minisign(sig)).kind, ErrorKind::BadSignature);
        let http = tauri::http::Request::builder()
            .uri(
                "not a uri 
",
            )
            .body(())
            .unwrap_err();
        assert_eq!(Error::from(U::Http(http)).kind, ErrorKind::Invalid);
        assert_eq!(Error::from(U::EmptyEndpoints).kind, ErrorKind::Invalid);
    }

    #[test]
    fn busy_guard_excludes_second_holder_and_releases() {
        let flag = AtomicBool::new(false);
        let g = BusyGuard::take(&flag).unwrap();
        let e = BusyGuard::take(&flag).err().unwrap();
        assert_eq!(
            (e.kind, e.message.as_str()),
            (ErrorKind::Busy, "launcher update in progress")
        );
        drop(g);
        assert!(BusyGuard::take(&flag).is_ok());
    }

    #[test]
    fn progress_is_throttled_and_ends_with_final_count() {
        use std::sync::atomic::AtomicU64;
        let start = Instant::now();
        let ms = Arc::new(AtomicU64::new(0));
        let m2 = ms.clone();
        let out = Arc::new(Mutex::new(Vec::new()));
        let o2 = out.clone();
        let p = Progress::with_clock(
            move |e| o2.lock().unwrap().push(e),
            Box::new(move || start + Duration::from_millis(m2.load(Ordering::SeqCst))),
        );
        for i in 0..1000u64 {
            ms.store(i, Ordering::SeqCst);
            p.chunk(1, Some(1000));
        }
        assert_eq!(out.lock().unwrap().len(), 10);
        p.finish(Some(1000));
        let v = out.lock().unwrap();
        assert_eq!(v.len(), 11);
        assert_eq!(
            v[10],
            LauncherProgressDto {
                downloaded: 1000,
                total: Some(1000),
                installing: false,
            }
        );
        drop(v);
        p.finish(Some(1000)); // already delivered: no duplicate
        assert_eq!(out.lock().unwrap().len(), 11);
    }

    #[test]
    fn install_is_announced_and_waits_before_the_installer() {
        let out = Arc::new(Mutex::new(Vec::new()));
        let o2 = out.clone();
        let sink = move |e| o2.lock().unwrap().push(e);
        let last = LauncherProgressDto {
            downloaded: 4096,
            total: Some(4096),
            installing: false,
        };
        let wait = Duration::from_millis(60);
        let started = Instant::now();
        tauri::async_runtime::block_on(announce_install(&sink, last, wait));
        assert!(started.elapsed() >= wait);
        assert_eq!(
            *out.lock().unwrap(),
            vec![LauncherProgressDto {
                downloaded: 4096,
                total: Some(4096),
                installing: true,
            }]
        );
        assert!(
            INSTALL_NOTICE >= Duration::from_millis(500)
                && INSTALL_NOTICE <= Duration::from_secs(2)
        );
    }
}
