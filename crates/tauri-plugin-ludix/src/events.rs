//! DTOs that cross to JS, and the progress throttle. All JSON is camelCase.
//!
//! Exact shapes (the JS SDK mirrors these; extend by adding fields or new tags, never by
//! renaming):
//!
//! Per-call channel events (`update`/`repair` `onEvent`), tag `event`, payload under `data`:
//! ```json
//! { "event": "checking" }
//! { "event": "planned",  "data": { "downloadFiles": 3, "downloadBytes": 1024, "delete": 1 } }
//! { "event": "progress", "data": { "doneBytes": 512, "totalBytes": 1024 } }
//! { "event": "deleting", "data": { "path": "old/file.dat" } }
//! { "event": "done",     "data": { "outcome": <SyncOutcome> } }
//! ```
//! Order: `checking`, then either `done` (nothing to do / stale pointer / no build) or `planned`,
//! `progress`*, `deleting`*, `done`. `progress` is throttled to at most 10 per second; the
//! latest progress is always delivered before any other event, so the last `progress` before
//! `done` has `doneBytes == totalBytes`. On failure no `done` is sent: the command rejects with
//! `{ "kind", "message" }` instead.
//!
//! `SyncOutcome` (result of `update`/`repair`, and `done.outcome`), tag `status`:
//! ```json
//! { "status": "upToDate" }
//! { "status": "updated", "releaseId": "rel_..", "version": "1.2.0" }
//! { "status": "stale", "seen": 4, "last": 5 }
//! ```
//! `CheckResult` (result of `check`), tag `status`:
//! ```json
//! { "status": "upToDate" }
//! { "status": "updateAvailable", "version": "1.2.0", "downloadFiles": 3, "downloadBytes": 1024, "delete": 1 }
//! { "status": "stale", "seen": 4, "last": 5 }
//! ```
//! `VerifyResult` (result of `verify`), tag `status`:
//! ```json
//! { "status": "verified", "releaseId": "rel_..", "version": "1.2.0", "ok": false,
//!   "missing": ["a.dat"], "mismatched": ["b.dat"], "extra": ["old.dat"] }
//! { "status": "stale", "seen": 4, "last": 5 }
//! ```
//! (`extra` = files a sync would delete; `ok` = no missing and no mismatched files.)
//!
//! Each of the three can also be this, when the game has no build this computer can run:
//! ```json
//! { "status": "noBuild", "reason": "notOffered", "system": "linux", "installed": false }
//! ```
//! `reason` is `notOffered`, `otherProcessor` (there is one for this system, but not for this processor) or
//! `needsRosetta` (an Intel-only Mac build, and this Mac has no Rosetta); `system` is
//! `windows`, `macos` or `linux`. Nothing was changed. `installed`: a copy from before is there and
//! this computer can run it.
//!
//! Every game command (`status`, `check`, `update`, `verify`, `repair`, `cancel`, `launch`) takes an
//! optional `channel`; omitted (or the game's baked channel) it acts on the default channel and its
//! install dir exactly as before. Another channel works in its own folder (see [`crate::Ludix::channel_install_dir`]).
//!
//! `GameState` (result of `status`): `"idle" | "checking" | "updating" | "running"`.
//!
//! App event `ludix://game-state`, emitted on every state change:
//! `{ "gameId": "main", "state": "updating" }`. For a channel other than the game's default
//! one (an op called with `channel`), the payload also names it:
//! `{ "gameId": "main", "channel": "beta", "state": "updating" }`; the default channel's
//! payloads never carry `channel`. `ludix://game-exited` does the same.
//!
//! `launch({ gameId, extraArgs? })` resolves once the process has spawned, with
//! `{ "pid": 1234 }`. App event `ludix://game-exited` when it ends:
//! `{ "gameId": "main", "code": 3 }` (`code` is `null` if it was killed by a Unix signal; on
//! Windows it can be negative, an NTSTATUS such as `-1073741819` when the game crashed), always
//! followed by the `ludix://game-state` change it causes (to `idle`, or to the `checking` /
//! `updating` of a read-only op started while the game ran).

use crate::game::GameState;
use ludix_core::state::LocalState;
use ludix_core::sync::{CheckResult, FileProblem, SyncEvent, SyncOutcome, VerifyResult};
use ludix_core::system::{runs_here, Family, NoBuild};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Name of the app-wide state-change event.
pub const GAME_STATE_EVENT: &str = "ludix://game-state";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "event",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SyncEventDto {
    Checking,
    Planned {
        download_files: usize,
        download_bytes: u64,
        delete: usize,
    },
    Progress {
        done_bytes: u64,
        total_bytes: u64,
    },
    Deleting {
        path: String,
    },
    Done {
        outcome: SyncOutcomeDto,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SyncOutcomeDto {
    UpToDate,
    Updated { release_id: String, version: String },
    Stale { seen: u64, last: u64 },
    NoBuild(NoBuildDto),
}

impl From<SyncOutcome> for SyncOutcomeDto {
    fn from(o: SyncOutcome) -> Self {
        match o {
            SyncOutcome::UpToDate => SyncOutcomeDto::UpToDate,
            SyncOutcome::Updated {
                release_id,
                version,
            } => SyncOutcomeDto::Updated {
                release_id,
                version,
            },
            SyncOutcome::StalePointer { seen, last } => SyncOutcomeDto::Stale { seen, last },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CheckResultDto {
    UpToDate,
    UpdateAvailable {
        version: String,
        download_files: usize,
        download_bytes: u64,
        delete: usize,
    },
    Stale {
        seen: u64,
        last: u64,
    },
    NoBuild(NoBuildDto),
}

impl From<CheckResult> for CheckResultDto {
    fn from(c: CheckResult) -> Self {
        match c {
            CheckResult::UpToDate => CheckResultDto::UpToDate,
            CheckResult::UpdateAvailable {
                version,
                download_files,
                download_bytes,
                delete,
            } => CheckResultDto::UpdateAvailable {
                version,
                download_files,
                download_bytes,
                delete,
            },
            CheckResult::Stale { seen, last } => CheckResultDto::Stale { seen, last },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum VerifyResultDto {
    Verified {
        release_id: String,
        version: String,
        ok: bool,
        missing: Vec<String>,
        mismatched: Vec<String>,
        extra: Vec<String>,
    },
    Stale {
        seen: u64,
        last: u64,
    },
    NoBuild(NoBuildDto),
}

impl From<VerifyResult> for VerifyResultDto {
    fn from(v: VerifyResult) -> Self {
        match v {
            VerifyResult::Stale { seen, last } => VerifyResultDto::Stale { seen, last },
            VerifyResult::Verified(r) => {
                let (mut missing, mut mismatched) = (Vec::new(), Vec::new());
                for (path, p) in r.problems {
                    match p {
                        FileProblem::Missing => missing.push(path),
                        FileProblem::Mismatch => mismatched.push(path),
                    }
                }
                VerifyResultDto::Verified {
                    release_id: r.release_id,
                    version: r.version,
                    ok: missing.is_empty() && mismatched.is_empty(),
                    missing,
                    mismatched,
                    extra: r.extra,
                }
            }
        }
    }
}

/// The game has no build this computer can run. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoBuildDto {
    pub reason: NoBuildReason,
    /// This computer's system: `windows`, `macos` or `linux`; left out for another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<Family>,
    /// The folder holds a copy from before that this computer can run.
    pub installed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoBuildReason {
    /// The channel has none for this system.
    NotOffered,
    /// It has one for this system, but for another processor.
    OtherProcessor,
    /// The only Mac build is for Intel, and this Mac has no Rosetta to run it.
    NeedsRosetta,
}

impl NoBuildDto {
    /// Blocking: reads the folder's state, and may run a program to see what this Mac runs.
    pub(crate) fn new(why: NoBuild, install_dir: &Path) -> Self {
        let installed = LocalState::load(install_dir)
            .is_ok_and(|s| s.release_id.is_some() && !s.updating && runs_here(s.system.as_deref()));
        NoBuildDto {
            reason: match why {
                NoBuild::NotOffered => NoBuildReason::NotOffered,
                NoBuild::OtherProcessor => NoBuildReason::OtherProcessor,
                NoBuild::NeedsRosetta => NoBuildReason::NeedsRosetta,
            },
            system: Family::current(),
            installed,
        }
    }
}

/// Payload of [`GAME_STATE_EVENT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStateEvent {
    pub game_id: String,
    /// Set only for a channel other than the game's default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    pub state: GameState,
}

/// Name of the app-wide event sent when a launched game process ends.
pub const GAME_EXITED_EVENT: &str = "ludix://game-exited";

/// Payload of [`GAME_EXITED_EVENT`]. `code` is `null` when the process was killed by a Unix
/// signal; on Windows it can be negative (an NTSTATUS, e.g. `-1073741819` = `0xC0000005` on a
/// crash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameExitedEvent {
    pub game_id: String,
    /// Set only for a channel other than the game's default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    pub code: Option<i32>,
}

/// Result of `launch`, returned once the game process has spawned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchedDto {
    pub pid: u32,
}

/// Result of `Ludix::clear_channel` (Rust-only): `{ "leftFiles": 2 }`, the files still in the
/// channel's folder (the player's own); 0 means the folder is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearedChannelDto {
    pub left_files: usize,
}

/// Minimum gap between two delivered `progress` events (≤ 10 per second).
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

/// Translates core events to DTOs and rate-limits `progress`. A progress event arriving
/// within [`PROGRESS_INTERVAL`] of the last delivered one is held back (replacing any held
/// one) and flushed before the next non-progress event, so the final numbers always arrive.
/// Core's `Done` is dropped: the caller sends `done` with the outcome.
pub struct Throttle<F> {
    sink: F,
    clock: Clock,
    inner: Mutex<ThrottleState>,
}

#[derive(Default)]
struct ThrottleState {
    last_sent: Option<Instant>,
    pending: Option<SyncEventDto>,
}

impl<F: Fn(SyncEventDto)> Throttle<F> {
    pub fn new(sink: F) -> Self {
        Self::with_clock(sink, Box::new(Instant::now))
    }

    pub fn with_clock(sink: F, clock: Clock) -> Self {
        Throttle {
            sink,
            clock,
            inner: Mutex::new(ThrottleState::default()),
        }
    }

    /// Feed one core event.
    pub fn core(&self, e: SyncEvent) {
        match e {
            SyncEvent::Checking => self.send(SyncEventDto::Checking),
            SyncEvent::Planned {
                download_files,
                download_bytes,
                delete,
            } => self.send(SyncEventDto::Planned {
                download_files,
                download_bytes,
                delete,
            }),
            SyncEvent::Progress {
                done_bytes,
                total_bytes,
            } => self.progress(SyncEventDto::Progress {
                done_bytes,
                total_bytes,
            }),
            SyncEvent::Deleting(path) => self.send(SyncEventDto::Deleting { path }),
            SyncEvent::Done => {}
        }
    }

    /// Flush held progress, then deliver `e`.
    pub fn send(&self, e: SyncEventDto) {
        // The lock is held while calling the sink so events keep their order across threads.
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(p) = st.pending.take() {
            (self.sink)(p);
        }
        (self.sink)(e);
    }

    fn progress(&self, e: SyncEventDto) {
        let mut st = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let now = (self.clock)();
        if st
            .last_sent
            .is_none_or(|t| now.saturating_duration_since(t) >= PROGRESS_INTERVAL)
        {
            st.last_sent = Some(now);
            st.pending = None;
            (self.sink)(e);
        } else {
            st.pending = Some(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    #[test]
    fn json_shapes() {
        let j = |e: &SyncEventDto| serde_json::to_value(e).unwrap();
        assert_eq!(j(&SyncEventDto::Checking), json!({ "event": "checking" }));
        assert_eq!(
            j(&SyncEventDto::Planned {
                download_files: 1,
                download_bytes: 2,
                delete: 3
            }),
            json!({ "event": "planned", "data": { "downloadFiles": 1, "downloadBytes": 2, "delete": 3 } })
        );
        assert_eq!(
            j(&SyncEventDto::Progress {
                done_bytes: 1,
                total_bytes: 2
            }),
            json!({ "event": "progress", "data": { "doneBytes": 1, "totalBytes": 2 } })
        );
        assert_eq!(
            j(&SyncEventDto::Deleting { path: "x".into() }),
            json!({ "event": "deleting", "data": { "path": "x" } })
        );
        assert_eq!(
            j(&SyncEventDto::Done {
                outcome: SyncOutcomeDto::Stale { seen: 1, last: 2 }
            }),
            json!({ "event": "done", "data": { "outcome": { "status": "stale", "seen": 1, "last": 2 } } })
        );
        assert_eq!(
            serde_json::to_value(GameStateEvent {
                game_id: "g".into(),
                channel: None,
                state: GameState::Running
            })
            .unwrap(),
            json!({ "gameId": "g", "state": "running" })
        );
        assert_eq!(
            serde_json::to_value(GameStateEvent {
                game_id: "g".into(),
                channel: Some("beta".into()),
                state: GameState::Idle
            })
            .unwrap(),
            json!({ "gameId": "g", "channel": "beta", "state": "idle" })
        );
        assert_eq!(
            serde_json::to_value(GameExitedEvent {
                game_id: "g".into(),
                channel: Some("beta".into()),
                code: Some(0)
            })
            .unwrap(),
            json!({ "gameId": "g", "channel": "beta", "code": 0 })
        );
        assert_eq!(
            serde_json::to_value(GameExitedEvent {
                game_id: "g".into(),
                channel: None,
                code: Some(3)
            })
            .unwrap(),
            json!({ "gameId": "g", "code": 3 })
        );
        assert_eq!(
            serde_json::to_value(GameExitedEvent {
                game_id: "g".into(),
                channel: None,
                code: None
            })
            .unwrap(),
            json!({ "gameId": "g", "code": null })
        );
        assert_eq!(
            serde_json::to_value(LaunchedDto { pid: 7 }).unwrap(),
            json!({ "pid": 7 })
        );
        assert_eq!(
            serde_json::to_value(CheckResultDto::from(CheckResult::UpdateAvailable {
                version: "1".into(),
                download_files: 2,
                download_bytes: 3,
                delete: 4
            }))
            .unwrap(),
            json!({ "status": "updateAvailable", "version": "1", "downloadFiles": 2, "downloadBytes": 3, "delete": 4 })
        );
    }

    /// 1000 progress events over one fake second: at most 10 delivered (one per 100 ms),
    /// plus the final one flushed before the next event.
    #[test]
    fn throttles_progress_to_ten_per_second_and_flushes_last() {
        let ms = Arc::new(AtomicU64::new(0));
        let start = Instant::now();
        let m2 = ms.clone();
        let out = Arc::new(Mutex::new(Vec::new()));
        let o2 = out.clone();
        let t = Throttle::with_clock(
            move |e| o2.lock().unwrap().push(e),
            Box::new(move || start + Duration::from_millis(m2.load(Ordering::SeqCst))),
        );
        t.core(SyncEvent::Checking);
        for i in 1..=1000u64 {
            ms.store(i - 1, Ordering::SeqCst); // 0..999 ms
            t.core(SyncEvent::Progress {
                done_bytes: i,
                total_bytes: 1000,
            });
        }
        let progress = |v: &Vec<SyncEventDto>| {
            v.iter()
                .filter(|e| matches!(e, SyncEventDto::Progress { .. }))
                .count()
        };
        assert_eq!(progress(&out.lock().unwrap()), 10);
        t.core(SyncEvent::Done); // dropped: no flush, no event
        assert_eq!(progress(&out.lock().unwrap()), 10);
        t.send(SyncEventDto::Done {
            outcome: SyncOutcomeDto::UpToDate,
        });
        let v = out.lock().unwrap();
        assert_eq!(progress(&v), 11);
        assert_eq!(
            v[v.len() - 2],
            SyncEventDto::Progress {
                done_bytes: 1000,
                total_bytes: 1000
            }
        );
        assert!(matches!(v[v.len() - 1], SyncEventDto::Done { .. }));
    }
}
