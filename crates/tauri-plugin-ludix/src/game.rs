//! Per-game runtime state machine. Pure Rust (no Tauri types) so it is unit-testable.
//!
//! Entries are keyed by [`Slot`]: a game and a channel, where `None` is the game's default
//! (baked) channel. A game's live channel and its Beta channel are two slots with their own
//! folders, so they can update, verify and run at the same time; everything below that says
//! "game" means one slot, and "another game" any other slot (another channel of the same game
//! included).
//!
//! Each game has two independent slots:
//! - the **op slot**: at most one `check`, `verify` or `update`/`repair` at a time;
//! - the **run slot**: the game process, `Starting` (being spawned, invisible) or `Running`.
//!
//! The state JS sees is derived from both: `running` while the process runs (whatever op is in
//! flight), else the op's state (`checking`/`updating`), else `idle`. Every change of that
//! derived state is recorded, so a `check` started during play shows nothing, and if the game
//! exits before the check ends, the state goes `running` → `checking` → `idle`.
//!
//! Only games with something in either slot have an entry; a missing entry means `Idle`.
//!
//! Conflicts are decided when an operation or launch starts:
//! - same game: `update`/`repair` while it runs → `GameRunning`; any op while another op is in
//!   flight → `Busy`; `launch` while an `update`/`repair`/`verify` is in flight or it
//!   already runs → `Busy`. `check` and `verify` may run while the game runs (they change no
//!   game files), and the game may be launched while a `check` is in flight; the state shows
//!   `running` and stays so when the check ends.
//! - another game whose canonical install dir equals, contains or is inside this game's dir
//!   (a running game counts too): `update`/`repair` against a running one → `GameRunning`;
//!   any op against one with an op in flight → `Busy`; `launch` against one with an
//!   `update`/`repair`/`verify` in flight, or a running one → `Busy`; `check`/`verify`
//!   against a running one, and `launch` against one with only a `check` in flight, are
//!   allowed. `GameRunning` wins over `Busy`.
//!
//! Comparing live install dirs (rather than a key computed at registration) means a game
//! registered later, e.g. a parent dir, still conflicts with an operation already running.
//! Core's `.ludix/lock` additionally guards against other processes (such as `ldx`).

use crate::config::is_within;
use crate::error::{Error, ErrorKind};
use ludix_core::cancel::CancelToken;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

/// What a game is doing, as JS sees it. Serialised as a lowercase string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GameState {
    Idle,
    Checking,
    /// `update`, `repair` or `verify` (anything that holds the install lock).
    Updating,
    /// The game process is running (set by `launch`).
    Running,
}

/// An operation that occupies a game's op slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Check,
    Verify,
    /// `update` or `repair`: writes game files.
    Update,
}

impl Op {
    /// The state shown while this op runs (and the game is not running).
    pub fn state(self) -> GameState {
        match self {
            Op::Check => GameState::Checking,
            Op::Verify | Op::Update => GameState::Updating,
        }
    }

    /// Changes no game files, so it may run while the game is running.
    pub fn read_only(self) -> bool {
        matches!(self, Op::Check | Op::Verify)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    None,
    /// Admitted and being spawned; conflicts like `Running` but is not visible.
    Starting,
    Running {
        pid: u32,
    },
}

/// Bookkeeping for one active game. Extra per-slot data belongs here, not in [`GameState`],
/// so the JS-facing state stays a plain string.
#[derive(Debug)]
struct Entry {
    install_dir: PathBuf,
    op: Option<(Op, Option<CancelToken>)>,
    run: Run,
}

impl Entry {
    fn visible(&self) -> GameState {
        match (self.run, &self.op) {
            (Run::Running { .. }, _) => GameState::Running,
            (_, Some((op, _))) => op.state(),
            _ => GameState::Idle,
        }
    }
    fn runs(&self) -> bool {
        self.run != Run::None
    }
    fn is_empty(&self) -> bool {
        self.op.is_none() && self.run == Run::None
    }
}

/// What operations are keyed by: a game and one of its channels. `channel` is `None` for the
/// game's default (baked) channel, whose folder is the game's install dir; callers normalise an
/// explicitly named default channel to `None`, so both spellings share one slot.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot {
    pub game: String,
    pub channel: Option<String>,
}

impl Slot {
    pub fn new(game: &str, channel: Option<&str>) -> Slot {
        Slot {
            game: game.to_string(),
            channel: channel.map(str::to_string),
        }
    }
}

/// The game's default channel.
impl From<&str> for Slot {
    fn from(game: &str) -> Slot {
        Slot::new(game, None)
    }
}

impl From<&Slot> for Slot {
    fn from(s: &Slot) -> Slot {
        s.clone()
    }
}

/// `"main"` for the default channel, `"main" (channel "beta")` otherwise (used in messages).
impl std::fmt::Display for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.game)?;
        if let Some(c) = &self.channel {
            write!(f, " (channel {c:?})")?;
        }
        Ok(())
    }
}

/// Something JS is told about, in the order it happened. Recorded under the same lock that
/// changes the state, so the receiver sees each game's notices in their true order. `channel`
/// is `None` for the default channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The game's visible state changed (`ludix://game-state`).
    State {
        game_id: String,
        channel: Option<String>,
        state: GameState,
    },
    /// The game process ended (`ludix://game-exited`); `code` is `None` when it was killed by a
    /// signal. Always followed by the state change it causes.
    Exited {
        game_id: String,
        channel: Option<String>,
        code: Option<i32>,
    },
}

/// What a caller wants to start.
#[derive(Debug, Clone, Copy)]
enum Want {
    Op(Op),
    Launch,
}

#[derive(Debug)]
pub struct Ops {
    active: Mutex<HashMap<Slot, Entry>>,
    notices: Sender<Notice>,
}

impl Ops {
    /// The receiver yields every notice in order; the owner forwards them (e.g. as app events)
    /// from a single consumer, outside the lock, so listeners may call back into `Ops`.
    pub fn new() -> (Ops, Receiver<Notice>) {
        let (tx, rx) = channel();
        (
            Ops {
                active: Mutex::new(HashMap::new()),
                notices: tx,
            },
            rx,
        )
    }

    fn send(&self, n: Notice) {
        // A dropped receiver only means nobody listens.
        let _ = self.notices.send(n);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Slot, Entry>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Apply `f` to `slot`'s entry (created if missing, with `install_dir`), record the visible
    /// state if it changed, and drop the entry once both slots are empty. Caller holds the lock.
    fn change(
        &self,
        active: &mut HashMap<Slot, Entry>,
        slot: &Slot,
        install_dir: Option<PathBuf>,
        f: impl FnOnce(&mut Entry),
    ) {
        let before = active.get(slot).map_or(GameState::Idle, Entry::visible);
        let entry = match (active.get_mut(slot), install_dir) {
            (Some(e), _) => e,
            (None, Some(dir)) => active.entry(slot.clone()).or_insert(Entry {
                install_dir: dir,
                op: None,
                run: Run::None,
            }),
            (None, None) => return,
        };
        f(entry);
        let after = entry.visible();
        if entry.is_empty() {
            active.remove(slot);
        }
        if after != before {
            self.send(Notice::State {
                game_id: slot.game.clone(),
                channel: slot.channel.clone(),
                state: after,
            });
        }
    }

    pub fn state(&self, slot: impl Into<Slot>) -> GameState {
        self.lock()
            .get(&slot.into())
            .map_or(GameState::Idle, Entry::visible)
    }

    /// Whether any game has an update, repair, check or verify in flight. A running game
    /// without an op does not count.
    pub fn any_op(&self) -> bool {
        self.lock().values().any(|e| e.op.is_some())
    }

    /// Succeeds only when `slot` has nothing in either slot (no op, not running or starting).
    /// A running or starting game gives `GameRunning`, an op in flight gives `Busy`. The caller
    /// (changing the install dir) holds the registry write lock, and `begin`/launch callers
    /// re-check their target against the registry after admission.
    pub fn ensure_idle(&self, slot: impl Into<Slot>) -> Result<(), Error> {
        let slot = slot.into();
        match self.lock().get(&slot) {
            Some(e) if e.runs() => Err(Error::new(
                ErrorKind::GameRunning,
                format!("game {slot} is running; close it and retry"),
            )),
            Some(e) => Err(Error::new(
                ErrorKind::Busy,
                format!("game {slot} is busy ({:?})", e.visible()),
            )),
            None => Ok(()),
        }
    }

    /// Non-default channels of `game` with something in either slot.
    pub fn channels_of(&self, game: &str) -> Vec<String> {
        self.lock()
            .keys()
            .filter(|s| s.game == game)
            .filter_map(|s| s.channel.clone())
            .collect()
    }

    /// Pid of the game process while it runs.
    pub fn pid(&self, slot: impl Into<Slot>) -> Option<u32> {
        match self.lock().get(&slot.into())?.run {
            Run::Running { pid } => Some(pid),
            _ => None,
        }
    }

    /// Start `op` on `slot` if nothing conflicts. `install_dir` must be canonical.
    pub fn begin(
        &self,
        slot: impl Into<Slot>,
        install_dir: PathBuf,
        op: Op,
        cancel: Option<CancelToken>,
    ) -> Result<(), Error> {
        let slot = slot.into();
        let mut active = self.lock();
        admit(&active, &slot, &install_dir, Want::Op(op))?;
        self.change(&mut active, &slot, Some(install_dir), |e| {
            e.op = Some((op, cancel))
        });
        Ok(())
    }

    /// End `slot`'s op. Returns false if it had none.
    pub fn end(&self, slot: impl Into<Slot>) -> bool {
        let slot = slot.into();
        let mut active = self.lock();
        let had = active.get(&slot).is_some_and(|e| e.op.is_some());
        self.change(&mut active, &slot, None, |e| e.op = None);
        had
    }

    /// Request cancellation of `slot`'s current op. No-op when it has none. Does not affect a
    /// running game process.
    pub fn cancel(&self, slot: impl Into<Slot>) {
        if let Some((_, Some(t))) = self.lock().get(&slot.into()).and_then(|e| e.op.as_ref()) {
            t.cancel();
        }
    }

    /// Admit a launch of `slot`: the game is reserved (conflicting like a running game) but its
    /// visible state does not change until [`Ops::launch_started`]. Every successful call must
    /// be followed by exactly one of `launch_started` or `launch_failed`.
    pub fn reserve_launch(&self, slot: impl Into<Slot>, install_dir: PathBuf) -> Result<(), Error> {
        let slot = slot.into();
        let mut active = self.lock();
        admit(&active, &slot, &install_dir, Want::Launch)?;
        self.change(&mut active, &slot, Some(install_dir), |e| {
            e.run = Run::Starting
        });
        Ok(())
    }

    /// The reserved launch spawned process `pid`: the game is now `Running`.
    pub fn launch_started(&self, slot: impl Into<Slot>, pid: u32) {
        let slot = slot.into();
        let mut active = self.lock();
        self.change(&mut active, &slot, None, |e| {
            debug_assert_eq!(e.run, Run::Starting);
            e.run = Run::Running { pid };
        });
    }

    /// The reserved launch did not start: release it with no visible change.
    pub fn launch_failed(&self, slot: impl Into<Slot>) {
        let slot = slot.into();
        let mut active = self.lock();
        self.change(&mut active, &slot, None, |e| {
            debug_assert_eq!(e.run, Run::Starting);
            e.run = Run::None;
        });
    }

    /// The game process ended: record the exit, then the state it leaves (the op still in
    /// flight, or idle), atomically and in that order.
    pub fn exited(&self, slot: impl Into<Slot>, code: Option<i32>) {
        let slot = slot.into();
        let mut active = self.lock();
        self.send(Notice::Exited {
            game_id: slot.game.clone(),
            channel: slot.channel.clone(),
            code,
        });
        self.change(&mut active, &slot, None, |e| e.run = Run::None);
    }
}

/// Decide whether `want` may start on `slot` given every active slot. Any other slot (another
/// game, or another channel of this game) whose folder equals, contains or is inside `dir`
/// conflicts. `GameRunning` wins over `Busy` so the caller learns the actionable reason ("close
/// the game").
fn admit(active: &HashMap<Slot, Entry>, slot: &Slot, dir: &Path, want: Want) -> Result<(), Error> {
    let writes = matches!(want, Want::Op(op) if !op.read_only());
    let overlaps = |e: &Entry| is_within(&e.install_dir, dir) || is_within(dir, &e.install_dir);
    let mut others: Vec<(&Slot, &Entry)> = active
        .iter()
        .filter(|(o, e)| *o != slot && overlaps(e))
        .collect();
    others.sort_by(|a, b| a.0.cmp(b.0));
    let own = active.get(slot);

    if writes {
        if own.is_some_and(Entry::runs) {
            return Err(Error::new(
                ErrorKind::GameRunning,
                format!("game {slot} is running; close it and retry"),
            ));
        }
        if let Some((other, _)) = others.iter().find(|(_, e)| e.runs()) {
            return Err(Error::new(
                ErrorKind::GameRunning,
                format!("game {other}, which shares its install folder with {slot}, is running; close it and retry"),
            ));
        }
    }
    let launch = matches!(want, Want::Launch);
    // An op in flight blocks another op, and a launch unless it is a check: a check may go on
    // while the game starts (as it may when started during play). A verify still blocks it, as
    // the launch writes launch-option files the verify could then report as changed.
    let op_blocks = |e: &Entry| {
        e.op.as_ref()
            .is_some_and(|(op, _)| !launch || *op != Op::Check)
    };
    if let Some(e) = own {
        if launch && e.runs() {
            return Err(Error::new(
                ErrorKind::Busy,
                format!("game {slot} is already running"),
            ));
        }
        if let Some((op, _)) = e.op.as_ref().filter(|_| op_blocks(e)) {
            return Err(Error::new(
                ErrorKind::Busy,
                format!("game {slot} is busy ({:?})", op.state()),
            ));
        }
    }
    let blocks = |e: &Entry| op_blocks(e) || (launch && e.runs());
    if let Some((other, _)) = others.iter().find(|(_, e)| blocks(e)) {
        return Err(Error::new(
            ErrorKind::Busy,
            format!("game {slot} shares its install folder with {other}, which is busy; retry when it finishes"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        let s = if cfg!(windows) {
            s.replace('/', "\\")
        } else {
            s.to_string()
        };
        PathBuf::from(if cfg!(windows) {
            format!(r"C:\g\{s}")
        } else {
            format!("/g/{s}")
        })
    }

    fn kind(r: Result<(), Error>) -> ErrorKind {
        r.unwrap_err().kind
    }

    fn states(rx: &Receiver<Notice>) -> Vec<Notice> {
        rx.try_iter().collect()
    }

    fn st(id: &str, state: GameState) -> Notice {
        Notice::State {
            game_id: id.into(),
            channel: None,
            state,
        }
    }

    #[test]
    fn begin_end_and_state() {
        let ops = Ops::new().0;
        assert_eq!(ops.state("a"), GameState::Idle);
        ops.begin("a", p("a"), Op::Check, None).unwrap();
        assert_eq!(ops.state("a"), GameState::Checking);
        assert_eq!(
            kind(ops.begin("a", p("a"), Op::Update, None)),
            ErrorKind::Busy
        );
        assert!(ops.end("a"));
        assert!(!ops.end("a"));
        assert_eq!(ops.state("a"), GameState::Idle);
        ops.begin("a", p("a"), Op::Verify, None).unwrap();
        assert_eq!(ops.state("a"), GameState::Updating);
    }

    #[test]
    fn overlapping_dirs_conflict_disjoint_do_not() {
        let ops = Ops::new().0;
        ops.begin("a", p("x"), Op::Update, None).unwrap();
        for (id, dir) in [("same", "x"), ("child", "x/y"), ("parent", "")] {
            assert_eq!(
                kind(ops.begin(id, p(dir), Op::Update, None)),
                ErrorKind::Busy,
                "{id}"
            );
            assert_eq!(
                kind(ops.begin(id, p(dir), Op::Check, None)),
                ErrorKind::Busy,
                "{id}"
            );
            assert_eq!(
                kind(ops.reserve_launch(id, p(dir))),
                ErrorKind::Busy,
                "{id}"
            );
        }
        ops.begin("prefix", p("x-other"), Op::Update, None).unwrap();
        ops.begin("apart", p("z"), Op::Check, None).unwrap();
    }

    #[test]
    fn running_game_refuses_writes_and_launch_allows_reads() {
        let (ops, rx) = Ops::new();
        ops.reserve_launch("a", p("a")).unwrap();
        assert_eq!(ops.state("a"), GameState::Idle, "starting is invisible");
        assert_eq!(
            kind(ops.begin("a", p("a"), Op::Update, None)),
            ErrorKind::GameRunning,
            "starting counts"
        );
        ops.launch_started("a", 42);
        assert_eq!(
            (ops.state("a"), ops.pid("a")),
            (GameState::Running, Some(42))
        );
        assert_eq!(
            kind(ops.begin("a", p("a"), Op::Update, None)),
            ErrorKind::GameRunning
        );
        assert_eq!(kind(ops.reserve_launch("a", p("a"))), ErrorKind::Busy);
        for op in [Op::Check, Op::Verify] {
            ops.begin("a", p("a"), op, None).unwrap();
            assert_eq!(ops.state("a"), GameState::Running);
            assert_eq!(
                kind(ops.begin("a", p("a"), Op::Check, None)),
                ErrorKind::Busy,
                "one op at a time"
            );
            assert_eq!(
                kind(ops.begin("a", p("a"), Op::Update, None)),
                ErrorKind::GameRunning
            );
            assert!(ops.end("a"));
            assert_eq!(ops.state("a"), GameState::Running);
        }
        ops.exited("a", Some(3));
        assert_eq!((ops.state("a"), ops.pid("a")), (GameState::Idle, None));
        assert_eq!(
            states(&rx),
            [
                st("a", GameState::Running),
                Notice::Exited {
                    game_id: "a".into(),
                    channel: None,
                    code: Some(3)
                },
                st("a", GameState::Idle)
            ]
        );
    }

    /// Update/repair and verify hold a launch back, on the game or an overlapping one: the
    /// core's `play` writes launch-option files a verify could then report as changed.
    #[test]
    fn launch_refused_during_an_update_or_a_verify() {
        let ops = Ops::new().0;
        for op in [Op::Update, Op::Verify] {
            ops.begin("a", p("a"), op, None).unwrap();
            assert_eq!(
                kind(ops.reserve_launch("a", p("a"))),
                ErrorKind::Busy,
                "{op:?}"
            );
            ops.end("a");
            ops.begin("b", p("a/sub"), op, None).unwrap();
            assert_eq!(
                kind(ops.reserve_launch("a", p("a"))),
                ErrorKind::Busy,
                "{op:?}"
            );
            ops.end("b");
        }
        ops.reserve_launch("a", p("a")).unwrap();
    }

    /// A check in flight does not hold a launch back: Play may start the game while a
    /// background check is still running. The game shows `running` and stays so when the
    /// check ends (the reverse order of a check started while the game runs).
    #[test]
    fn launch_admitted_during_a_check_and_stays_running() {
        {
            let op = Op::Check;
            let (ops, rx) = Ops::new();
            ops.begin("a", p("a"), op, None).unwrap();
            ops.reserve_launch("a", p("a")).unwrap();
            assert_eq!(ops.state("a"), op.state(), "starting is invisible");
            ops.launch_started("a", 9);
            assert_eq!(ops.state("a"), GameState::Running, "{op:?}");
            // Still one op at a time, no write while it runs, no second launch.
            assert_eq!(
                kind(ops.begin("a", p("a"), Op::Check, None)),
                ErrorKind::Busy
            );
            assert_eq!(
                kind(ops.begin("a", p("a"), Op::Update, None)),
                ErrorKind::GameRunning
            );
            assert_eq!(kind(ops.reserve_launch("a", p("a"))), ErrorKind::Busy);
            assert!(ops.end("a"));
            assert_eq!(ops.state("a"), GameState::Running, "{op:?}");
            ops.exited("a", Some(0));
            assert_eq!(ops.state("a"), GameState::Idle);
            assert_eq!(
                states(&rx),
                [
                    st("a", op.state()),
                    st("a", GameState::Running),
                    Notice::Exited {
                        game_id: "a".into(),
                        channel: None,
                        code: Some(0)
                    },
                    st("a", GameState::Idle)
                ],
                "{op:?}"
            );
        }
    }

    /// A check on an overlapping game does not hold a launch back either.
    #[test]
    fn launch_admitted_during_an_overlapping_check() {
        let ops = Ops::new().0;
        ops.begin("b", p("a/sub"), Op::Check, None).unwrap();
        ops.reserve_launch("a", p("a")).unwrap();
    }

    #[test]
    fn exit_during_a_read_shows_the_read_then_idle() {
        let (ops, rx) = Ops::new();
        ops.reserve_launch("a", p("a")).unwrap();
        ops.launch_started("a", 1);
        ops.begin("a", p("a"), Op::Check, None).unwrap();
        ops.exited("a", None);
        assert_eq!(ops.state("a"), GameState::Checking);
        assert_eq!(
            kind(ops.begin("a", p("a"), Op::Update, None)),
            ErrorKind::Busy
        );
        ops.end("a");
        assert_eq!(
            states(&rx),
            [
                st("a", GameState::Running),
                Notice::Exited {
                    game_id: "a".into(),
                    channel: None,
                    code: None
                },
                st("a", GameState::Checking),
                st("a", GameState::Idle)
            ]
        );
    }

    #[test]
    fn failed_launch_leaves_no_trace() {
        let (ops, rx) = Ops::new();
        ops.reserve_launch("a", p("a")).unwrap();
        ops.launch_failed("a");
        assert_eq!(ops.state("a"), GameState::Idle);
        assert!(states(&rx).is_empty());
        ops.begin("a", p("a"), Op::Update, None).unwrap();
    }

    #[test]
    fn running_game_counts_for_overlap() {
        let ops = Ops::new().0;
        ops.reserve_launch("a", p("x")).unwrap();
        ops.launch_started("a", 1);
        for (id, dir) in [("same", "x"), ("child", "x/y"), ("parent", "")] {
            assert_eq!(
                kind(ops.begin(id, p(dir), Op::Update, None)),
                ErrorKind::GameRunning,
                "{id}"
            );
            assert_eq!(
                kind(ops.reserve_launch(id, p(dir))),
                ErrorKind::Busy,
                "{id}"
            );
            ops.begin(id, p(dir), Op::Check, None).unwrap();
            ops.end(id);
        }
        // GameRunning wins over Busy when both apply.
        ops.begin("child", p("x/y"), Op::Check, None).unwrap();
        assert_eq!(
            kind(ops.begin("parent", p(""), Op::Update, None)),
            ErrorKind::GameRunning
        );
        ops.reserve_launch("apart", p("z")).unwrap();
    }

    #[test]
    fn cancel_flags_only_the_active_token() {
        let ops = Ops::new().0;
        ops.cancel("a"); // nothing active: no-op
        let t = CancelToken::new();
        ops.begin("a", p("a"), Op::Update, Some(t.clone())).unwrap();
        ops.cancel("b");
        assert!(!t.is_cancelled());
        ops.cancel("a");
        assert!(t.is_cancelled());
    }

    /// End and begin racing on one game (op1 ends while op2 starts) must never reorder the
    /// recorded transitions: the sequence strictly alternates busy/idle and ends idle.
    #[test]
    fn transitions_keep_their_order_under_racing_begin_and_end() {
        let (ops, rx) = Ops::new();
        let ops = std::sync::Arc::new(ops);
        let started = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (ops, started) = (ops.clone(), started.clone());
                std::thread::spawn(move || {
                    let op = if i % 2 == 0 { Op::Update } else { Op::Check };
                    for _ in 0..500 {
                        if ops.begin("a", p("a"), op, None).is_ok() {
                            started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            ops.end("a");
                        }
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        drop(ops);
        let seq: Vec<Notice> = rx.iter().collect();
        let n = started.load(std::sync::atomic::Ordering::SeqCst);
        assert!(n > 0);
        assert_eq!(seq.len(), 2 * n);
        for (i, t) in seq.iter().enumerate() {
            let Notice::State { game_id, state, .. } = t else {
                panic!("unexpected {t:?}")
            };
            assert_eq!(game_id, "a");
            assert_eq!(
                *state == GameState::Idle,
                i % 2 == 1,
                "out of order at {i}: {:?}",
                &seq[i.saturating_sub(2)..(i + 2).min(seq.len())]
            );
        }
    }

    /// The same, with the game exiting while reads start and end: every exit is followed by
    /// the state it leaves, and the visible state never jumps (no repeated state).
    #[test]
    fn notices_stay_consistent_with_exits_racing_reads() {
        let (ops, rx) = Ops::new();
        let ops = std::sync::Arc::new(ops);
        let reader = {
            let ops = ops.clone();
            std::thread::spawn(move || {
                for _ in 0..2000 {
                    if ops.begin("a", p("a"), Op::Check, None).is_ok() {
                        ops.end("a");
                    }
                }
            })
        };
        for i in 0..300 {
            if ops.reserve_launch("a", p("a")).is_ok() {
                ops.launch_started("a", i);
                ops.exited("a", Some(0));
            }
        }
        reader.join().unwrap();
        assert_eq!(ops.state("a"), GameState::Idle);
        drop(ops);
        let mut shown = GameState::Idle;
        let mut after_exit = false;
        for n in rx.iter() {
            match n {
                Notice::Exited { .. } => {
                    assert_eq!(shown, GameState::Running);
                    after_exit = true;
                }
                Notice::State { state, .. } => {
                    assert_ne!(state, shown, "repeated state");
                    if after_exit {
                        assert!(
                            matches!(state, GameState::Idle | GameState::Checking),
                            "{state:?} after exit"
                        );
                    } else {
                        assert_ne!(shown, GameState::Running, "left running without an exit");
                    }
                    after_exit = false;
                    shown = state;
                }
            }
        }
        assert_eq!(shown, GameState::Idle);
    }

    fn beta(game: &str) -> Slot {
        Slot::new(game, Some("beta"))
    }

    #[test]
    fn live_and_beta_ops_run_concurrently() {
        let (ops, rx) = Ops::new();
        ops.begin("a", p("Aurora"), Op::Update, None).unwrap();
        ops.begin(beta("a"), p("Aurora (Beta)"), Op::Update, None)
            .unwrap();
        assert_eq!(ops.state("a"), GameState::Updating);
        assert_eq!(ops.state(beta("a")), GameState::Updating);
        // Each slot is busy on its own.
        assert_eq!(
            kind(ops.begin(beta("a"), p("Aurora (Beta)"), Op::Check, None)),
            ErrorKind::Busy
        );
        assert!(ops.end("a"));
        assert_eq!(ops.state("a"), GameState::Idle);
        assert_eq!(ops.state(beta("a")), GameState::Updating);
        // Live can be played while Beta updates, and Beta while live runs.
        ops.reserve_launch("a", p("Aurora")).unwrap();
        ops.launch_started("a", 7);
        assert!(ops.end(beta("a")));
        ops.reserve_launch(beta("a"), p("Aurora (Beta)")).unwrap();
        ops.launch_started(beta("a"), 8);
        assert_eq!((ops.pid("a"), ops.pid(beta("a"))), (Some(7), Some(8)));
        // Cancelling one never touches the other.
        let t = CancelToken::new();
        ops.exited(beta("a"), Some(0));
        ops.begin(beta("a"), p("Aurora (Beta)"), Op::Update, Some(t.clone()))
            .unwrap();
        ops.cancel("a");
        assert!(!t.is_cancelled());
        ops.cancel(beta("a"));
        assert!(t.is_cancelled());
        ops.end(beta("a"));
        ops.exited("a", Some(1));
        let beta_st = |state| Notice::State {
            game_id: "a".into(),
            channel: Some("beta".into()),
            state,
        };
        assert_eq!(
            states(&rx),
            [
                st("a", GameState::Updating),
                beta_st(GameState::Updating),
                st("a", GameState::Idle),
                st("a", GameState::Running),
                beta_st(GameState::Idle),
                beta_st(GameState::Running),
                Notice::Exited {
                    game_id: "a".into(),
                    channel: Some("beta".into()),
                    code: Some(0)
                },
                beta_st(GameState::Idle),
                beta_st(GameState::Updating),
                beta_st(GameState::Idle),
                Notice::Exited {
                    game_id: "a".into(),
                    channel: None,
                    code: Some(1)
                },
                st("a", GameState::Idle),
            ]
        );
    }

    #[test]
    fn overlapping_channel_dirs_conflict() {
        let ops = Ops::new().0;
        ops.begin("a", p("x"), Op::Update, None).unwrap();
        // Beta of the same game nested in live, live nested in Beta, or the same folder.
        for dir in ["x", "x/beta", ""] {
            assert_eq!(
                kind(ops.begin(beta("a"), p(dir), Op::Update, None)),
                ErrorKind::Busy,
                "{dir:?}"
            );
            assert_eq!(
                kind(ops.reserve_launch(beta("a"), p(dir))),
                ErrorKind::Busy,
                "{dir:?}"
            );
        }
        // Another game's channel too.
        assert_eq!(
            kind(ops.begin(beta("b"), p("x/b"), Op::Check, None)),
            ErrorKind::Busy
        );
        // The sibling folder is apart.
        ops.begin(beta("a"), p("x (Beta)"), Op::Update, None)
            .unwrap();
        ops.end("a");
        ops.end(beta("a"));

        // A running channel blocks writes to a nested live folder, with GameRunning.
        ops.reserve_launch(beta("a"), p("x/beta")).unwrap();
        ops.launch_started(beta("a"), 1);
        assert_eq!(
            kind(ops.begin("a", p("x"), Op::Update, None)),
            ErrorKind::GameRunning
        );
        assert_eq!(kind(ops.reserve_launch("a", p("x"))), ErrorKind::Busy);
        ops.begin("a", p("x"), Op::Check, None).unwrap();
    }

    #[test]
    fn default_channel_when_omitted() {
        let s: Slot = "a".into();
        assert_eq!(s, Slot::new("a", None));
        assert_eq!(s.to_string(), r#""a""#);
        assert_eq!(beta("a").to_string(), r#""a" (channel "beta")"#);
        let (ops, rx) = Ops::new();
        ops.begin(Slot::new("a", None), p("a"), Op::Check, None)
            .unwrap();
        assert_eq!(ops.state("a"), GameState::Checking);
        assert_eq!(ops.state(beta("a")), GameState::Idle);
        assert_eq!(
            kind(ops.begin("a", p("a"), Op::Check, None)),
            ErrorKind::Busy
        );
        ops.end("a");
        assert_eq!(
            states(&rx),
            [st("a", GameState::Checking), st("a", GameState::Idle)]
        );
    }

    #[test]
    fn state_serialises_lowercase() {
        let s: Vec<_> = [
            GameState::Idle,
            GameState::Checking,
            GameState::Updating,
            GameState::Running,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(s, ["idle", "checking", "updating", "running"]);
    }
}
