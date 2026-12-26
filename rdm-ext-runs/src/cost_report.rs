//! Joining run records to session spend by time window: what a roadmap cost,
//! and which of its phases dominated.
//!
//! [`cost_report`] takes every run record of a project, the roadmap to report
//! and a [`TranscriptSource`]. It keeps the runs that target the roadmap,
//! locates and reaps each distinct session they name exactly once, and
//! attributes every spend source of those sessions by time. Tokens only: no
//! dollars.
//!
//! # Runs with several sessions
//!
//! A run names the session that recorded it, those its host noted
//! ([`Run::session_uuids`]), or both. All are joined by the same windows, so
//! an agent that had a session of its own is placed request by request, as
//! the main session is.
//!
//! Two of these sessions can hold the same request. The sessions of the runs
//! **without** `session_uuids` are joined first, as they were read, so that no
//! duplicate is dropped from them. A later run that names such a session
//! still shares its requests by the windows. From each session that only runs
//! with the list name, a request that is in the total already is then dropped,
//! with a warning. An excluded request is in no total and takes nothing from
//! another session.
//!
//! # What is attributed, and by which timestamp
//!
//! - An `agent` or `workflow_agent` source is attributed **whole**, by its
//!   anchor: the main-transcript line that launched or returned it.
//! - The `main` source spans the whole session, so it is split **per
//!   request**, each request by its own timestamp.
//!
//! # Windows
//!
//! Every window is half-open, `start <= ts < end`.
//!
//! - A run's window is `[started, ended)`. A run with no `ended` (an `open`
//!   run) ends at the `started` of the next run, of any target, that names
//!   the same session, and is unbounded when there is none. With several
//!   sessions this is decided for each, and the end shown is the earliest.
//! - A unit entry's window is `[started, ended)`. An entry with no `ended` is
//!   incomplete: it ends at the next entry's `started` in the same run, or
//!   else at the run window's end.
//! - Within a session, an item belongs to the run with the latest
//!   `started <= ts` among the session's runs of **every** target, and counts
//!   only if `ts` is also inside that run's window. The same rule picks among
//!   a run's unit entries. Each item therefore has at most one owner.
//!
//! # Buckets
//!
//! | bucket | contents |
//! |---|---|
//! | per-unit | inside a complete unit entry's window, not errored; summed per phase stem |
//! | overhead | inside the run window but outside every unit window, not errored |
//! | run unattributed | inside the run window and an errored `workflow_agent`, or inside an incomplete unit entry's window |
//! | session unattributed | an unanchored `agent` or `workflow_agent`, or an untimestamped main request |
//! | excluded | owned by no run of this roadmap; reported, never totalled |
//!
//! For each joined or partial run, the per-unit, overhead and unattributed
//! figures sum to the run's total. For each joined session, what the runs used
//! in it, its session-unattributed figure and its excluded figure sum to the
//! session's total; a run's own total can span several sessions. The roadmap
//! total is the sum of the runs' totals and every session's unattributed
//! figure.

use std::collections::BTreeMap;
use std::fmt;

use rdm_kernel::Timestamp;
use serde::Serialize;

use rdm_transcript::transcript::{
    CountedRequests, ModelRow, SessionReport, SourceKind, SourceReport, TranscriptError,
    TranscriptSource, UsageSummary, locate_session, model_rows, reap_session,
};
use rdm_transcript::usage::{RequestUsage, UsageLedger};

use crate::model::{Run, RunDriver, RunStatus, RunUnit};

/// What a roadmap's recorded runs spent, joined by time window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoadmapCostReport {
    /// The roadmap slug reported.
    pub roadmap: String,
    /// How many runs target the roadmap, by join state.
    pub counts: RunCounts,
    /// Every attributed item summed: the totals of the joined and partial
    /// runs plus every session-unattributed item. Excluded items are not part
    /// of it.
    pub totals: UsageSummary,
    /// [`totals`](Self::totals) per model, in model-string order.
    pub models: Vec<ModelRow>,
    /// The four buckets that sum to [`totals`](Self::totals).
    pub buckets: Buckets,
    /// One row per phase stem with a unit entry in a joined or partial run, by
    /// total tokens descending, then stem.
    pub phases: Vec<PhaseCost>,
    /// Run-level unattributed items, by run, then timestamp, then id.
    pub unattributed: Vec<UnattributedItem>,
    /// Session-level unattributed items, by session, then kind, then id.
    pub session_unattributed: Vec<SessionUnattributedItem>,
    /// Items outside every run of this roadmap, over all joined sessions.
    pub excluded: ExcludedCost,
    /// Every run targeting the roadmap, by `started`, then id.
    pub runs: Vec<RunCost>,
    /// Every joined session: first those that a run without
    /// [`session_uuids`](Run::session_uuids) names, then the others, each in
    /// the order its first run appears and names it.
    pub sessions: Vec<SessionCost>,
    /// The joined sessions' warnings, from the reap and about requests that
    /// another session has counted, each prefixed with its session uuid.
    pub warnings: Vec<String>,
}

/// The runs targeting a roadmap, by join state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RunCounts {
    /// Every run targeting the roadmap.
    pub runs: u64,
    /// Runs all of whose sessions were located and reaped.
    pub joined: u64,
    /// Runs of which some sessions were counted and others could not be read.
    /// Not serialized when there are none.
    #[serde(skip_serializing_if = "is_zero")]
    pub partial: u64,
    /// Runs whose session could not be located or read, and runs with noted
    /// sessions for which nothing was counted.
    pub missing: u64,
    /// Runs that name no session.
    pub unjoinable: u64,
    /// Runs still `open`, whatever their join state.
    pub incomplete: u64,
}

/// For serde, which passes a reference.
fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// The four buckets a roadmap's attributed spend falls into.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Buckets {
    /// Every per-unit item, summed over all phases.
    pub phases: UsageSummary,
    /// Items in a run window but outside every unit window.
    pub overhead: UsageSummary,
    /// Run-level unattributed items.
    pub unattributed: UsageSummary,
    /// Session-level unattributed items.
    pub session_unattributed: UsageSummary,
}

/// One phase stem's per-unit spend across every joined or partial run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PhaseCost {
    /// The phase stem.
    pub stem: String,
    /// Unit entries for the stem across those runs, incomplete ones included.
    pub attempts: u64,
    /// `ended - started` summed over the complete entries, in milliseconds.
    pub wall_clock_ms: u64,
    /// `true` when an entry never ended, so the wall clock is partial and
    /// that entry's spend is unattributed.
    pub has_incomplete_attempt: bool,
    /// The per-unit spend of the complete entries.
    pub usage: UsageSummary,
    /// [`usage`](Self::usage) per model.
    pub models: Vec<ModelRow>,
}

/// Why an item could not be attributed to a unit or to run overhead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum UnattributedCause {
    /// A Workflow agent whose progress `state` was `"error"`.
    Errored,
    /// Inside a unit entry that never recorded an end time.
    UnitIncomplete {
        /// The unit's phase stem.
        unit: String,
        /// The entry's attempt ordinal.
        attempt: u32,
    },
    /// An `agent` or `workflow_agent` source with no anchor.
    Unanchored,
    /// A main-transcript request with no timestamp.
    Untimestamped,
}

impl fmt::Display for UnattributedCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnattributedCause::Errored => f.write_str("errored"),
            UnattributedCause::UnitIncomplete { unit, attempt } => {
                write!(f, "unit-incomplete ({unit} attempt {attempt})")
            }
            UnattributedCause::Unanchored => f.write_str("unanchored"),
            UnattributedCause::Untimestamped => f.write_str("untimestamped"),
        }
    }
}

/// A source (or a run of main requests) inside a run window that belongs to
/// no complete unit entry and is not overhead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnattributedItem {
    /// The run whose window holds the item.
    pub run_id: String,
    /// The session the item was spent in.
    pub session_uuid: String,
    /// The source kind.
    pub kind: SourceKind,
    /// The agent id, or the session uuid for main requests.
    pub id: String,
    /// The source's label.
    pub label: String,
    /// The Workflow run of a Workflow agent.
    pub workflow_run_id: Option<String>,
    /// The anchor, or the earliest of the main requests aggregated here.
    pub timestamp: Timestamp,
    /// Why it is unattributed.
    pub cause: UnattributedCause,
    /// What it spent.
    pub usage: UsageSummary,
}

/// A source (or the main requests) of a session that cannot be placed in any
/// window. Listed once per session, never inside a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionUnattributedItem {
    /// The session the item was spent in.
    pub session_uuid: String,
    /// The source kind.
    pub kind: SourceKind,
    /// The agent id, or the session uuid for main requests.
    pub id: String,
    /// The source's label.
    pub label: String,
    /// The Workflow run of a Workflow agent.
    pub workflow_run_id: Option<String>,
    /// `unanchored` or `untimestamped`.
    pub cause: UnattributedCause,
    /// What it spent.
    pub usage: UsageSummary,
}

/// Items owned by no run of this roadmap: before or after every run, between
/// runs, or inside another target's run. Never part of any total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ExcludedCost {
    /// Whole `agent` and `workflow_agent` sources excluded.
    pub sources: u64,
    /// Main-transcript requests excluded.
    pub main_requests: u64,
    /// What they spent.
    pub usage: UsageSummary,
}

/// How a run joined to spend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RunJoin {
    /// Its sessions were located and reaped.
    Joined,
    /// Something was counted for the run, and some of its sessions could not
    /// be located or read.
    Partial {
        /// Those sessions, in the order the run names them.
        missing: Vec<MissingSession>,
    },
    /// The run contributes nothing: its session could not be located or
    /// read, or it has [`session_uuids`](Run::session_uuids) and nothing was
    /// counted in its time, also when its sessions were read.
    Missing {
        /// The locate or reap error, or that nothing was counted, with each
        /// session that was not read.
        reason: String,
    },
    /// The run names no session; it contributes nothing.
    Unjoinable,
}

/// A session of a run that could not be located or read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingSession {
    /// The session, as the run names it.
    pub session_uuid: String,
    /// Why it was not counted.
    pub reason: String,
}

impl fmt::Display for MissingSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.session_uuid, self.reason)
    }
}

/// One run targeting the roadmap and what it spent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunCost {
    /// The run id.
    pub id: String,
    /// The lane driver.
    pub driver: RunDriver,
    /// The recorded status.
    pub status: RunStatus,
    /// The status as rendered, e.g. `open (incomplete)`.
    pub status_label: String,
    /// `false` while the run is still `open`.
    pub complete: bool,
    /// The session that recorded the run.
    pub session_uuid: Option<String>,
    /// The sessions of the run that its host noted. Not serialized when there
    /// are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub session_uuids: Vec<String>,
    /// How the run joined to spend.
    pub join: RunJoin,
    /// When the run was recorded.
    pub started: Timestamp,
    /// When the run was closed or abandoned.
    pub ended: Option<Timestamp>,
    /// Where the run's window ends; `None` is unbounded.
    pub window_end: Option<Timestamp>,
    /// `ended - started` in milliseconds; `None` while the run has no end.
    pub wall_clock_ms: Option<u64>,
    /// Per-unit, overhead and unattributed spend summed.
    pub totals: UsageSummary,
    /// [`totals`](Self::totals) per model.
    pub models: Vec<ModelRow>,
    /// Spend inside the run window but outside every unit window.
    pub overhead: UsageSummary,
    /// The run's unattributed items summed.
    pub unattributed: UsageSummary,
    /// The run's unit entries, in recorded order.
    pub units: Vec<UnitCost>,
}

/// One unit entry of a run and its per-unit spend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnitCost {
    /// The phase stem.
    pub unit: String,
    /// The attempt ordinal.
    pub attempt: u32,
    /// When the unit started.
    pub started: Timestamp,
    /// When the unit ended.
    pub ended: Option<Timestamp>,
    /// Where the entry's window ends; `None` is unbounded.
    pub window_end: Option<Timestamp>,
    /// `false` when the entry never ended.
    pub complete: bool,
    /// The recorded outcome.
    pub outcome: Option<String>,
    /// `ended - started` in milliseconds, for a complete entry.
    pub wall_clock_ms: Option<u64>,
    /// Per-unit spend. Always zero for an incomplete entry, whose items are
    /// run-unattributed.
    pub usage: UsageSummary,
}

/// One joined session: how its spend divides between this roadmap's runs,
/// the session-unattributed items and the excluded items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionCost {
    /// The session uuid.
    pub session_uuid: String,
    /// The project-slug directory holding it.
    pub project_slug: String,
    /// This roadmap's runs in the session, in run order.
    pub run_ids: Vec<String>,
    /// Everything the session spent, without the requests that were dropped
    /// from it because another session has counted them.
    pub totals: UsageSummary,
    /// What this roadmap's runs used in this session. The total of a run that
    /// names several sessions spans them all.
    pub attributed_to_runs: UsageSummary,
    /// The session's unattributed items summed.
    pub unattributed: UsageSummary,
    /// The session's excluded items.
    pub excluded: ExcludedCost,
}

/// A half-open window `[start, end)`; `end: None` is unbounded.
#[derive(Debug, Clone, Copy)]
struct Window {
    start: Timestamp,
    end: Option<Timestamp>,
}

impl Window {
    fn contains(self, ts: Timestamp) -> bool {
        self.start <= ts && self.end.is_none_or(|end| ts < end)
    }
}

/// The position of the window owning `ts` in `windows` (sorted by start):
/// the last one starting at or before `ts`, if `ts` is also inside it.
fn owner(windows: &[Window], ts: Timestamp) -> Option<usize> {
    let i = windows.iter().rposition(|w| w.start <= ts)?;
    windows[i].contains(ts).then_some(i)
}

fn millis(start: Timestamp, end: Timestamp) -> u64 {
    u64::try_from((end - start).as_millis()).unwrap_or(0)
}

fn summary(ledger: &UsageLedger) -> UsageSummary {
    ledger.total().into()
}

fn ledger_of(requests: &[RequestUsage]) -> UsageLedger {
    UsageLedger::from_requests(requests)
}

fn kind_rank(kind: SourceKind) -> u8 {
    match kind {
        SourceKind::Main => 0,
        SourceKind::Agent => 1,
        SourceKind::WorkflowAgent => 2,
    }
}

/// A run's unit entries in start order, with their windows.
#[derive(Default)]
struct UnitWindows {
    /// Indices into the run's `units`, sorted by `started` then position.
    order: Vec<usize>,
    /// The window of `order[k]`.
    windows: Vec<Window>,
}

fn unit_windows(units: &[RunUnit], run_end: Option<Timestamp>) -> UnitWindows {
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|&i| (units[i].started, i));
    let windows = order
        .iter()
        .enumerate()
        .map(|(k, &i)| Window {
            start: units[i].started,
            end: units[i]
                .ended
                .or_else(|| order.get(k + 1).map(|&j| units[j].started))
                .or(run_end),
        })
        .collect();
    UnitWindows { order, windows }
}

/// The windows of one session's runs and of their unit entries: which of them
/// owns an instant.
///
/// This is the one ownership rule of the join (see [Windows](self#windows)):
/// an instant belongs to the run with the latest `started` at or before it,
/// if that run has not ended by then, and within that run to the unit entry
/// chosen the same way. An open run ends where the session's next run starts,
/// and an entry with no `ended` where the next entry starts, else with its
/// run.
///
/// # Examples
///
/// ```
/// use rdm_kernel::Timestamp;
/// use rdm_ext_runs::cost_report::{SessionWindows, WindowOwner};
/// use rdm_ext_runs::model::{Run, RunDriver, RunStatus, RunTarget, RunUnit};
///
/// let t = |s: &str| -> Timestamp { s.parse().unwrap_or_default() };
/// let run = |id: &str, started: &str, units| Run {
///     id: id.into(),
///     project: "demo".into(),
///     driver: RunDriver::Autopilot,
///     target: RunTarget::Roadmap("auth".into()),
///     session_uuid: Some("s1".into()),
///     session_uuids: vec![],
///     args: None,
///     status: RunStatus::Open,
///     started: t(started),
///     ended: None,
///     stop_reason: None,
///     units,
/// };
/// let unit = RunUnit {
///     unit: "login".into(),
///     attempt: 1,
///     started: t("2026-01-01T10:01:00Z"),
///     ended: Some(t("2026-01-01T10:03:00Z")),
///     outcome: None,
///     rounds: vec![],
/// };
/// let first = run("r1", "2026-01-01T10:00:00Z", vec![unit]);
/// let second = run("r2", "2026-01-01T11:00:00Z", vec![]);
/// // The runs are given in any order; an owner names them by position.
/// let windows = SessionWindows::new(&[&second, &first]);
/// let owner = |s: &str| windows.owner(t(s));
/// assert_eq!(owner("2026-01-01T09:59:00Z"), None);
/// assert_eq!(owner("2026-01-01T10:02:00Z"), Some(WindowOwner { run: 1, unit: Some(0) }));
/// assert_eq!(owner("2026-01-01T10:03:00Z"), Some(WindowOwner { run: 1, unit: None }));
/// assert_eq!(owner("2026-01-01T11:00:00Z"), Some(WindowOwner { run: 0, unit: None }));
/// assert_eq!(windows.run_end(1), Some(t("2026-01-01T11:00:00Z")));
/// ```
pub struct SessionWindows {
    /// Positions in the slice given, sorted by `started` then id.
    order: Vec<usize>,
    /// The window of `order[k]`.
    windows: Vec<Window>,
    /// The unit windows of each run, by its position in the slice given.
    units: Vec<UnitWindows>,
}

/// What [`SessionWindows::owner`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowOwner {
    /// The run's position in the slice [`SessionWindows::new`] was given.
    pub run: usize,
    /// The unit entry's position in that run's `units`; `None` between its
    /// unit entries.
    pub unit: Option<usize>,
}

impl SessionWindows {
    /// The windows of `runs`: every run of one session, of any target, since
    /// each run bounds the open run before it.
    #[must_use]
    pub fn new(runs: &[&Run]) -> Self {
        let mut order: Vec<usize> = (0..runs.len()).collect();
        order.sort_by(|&a, &b| {
            runs[a]
                .started
                .cmp(&runs[b].started)
                .then_with(|| runs[a].id.cmp(&runs[b].id))
        });
        let windows: Vec<Window> = order
            .iter()
            .enumerate()
            .map(|(k, &i)| Window {
                start: runs[i].started,
                end: runs[i]
                    .ended
                    .or_else(|| order.get(k + 1).map(|&j| runs[j].started)),
            })
            .collect();
        let mut units: Vec<UnitWindows> = Vec::with_capacity(runs.len());
        units.resize_with(runs.len(), UnitWindows::default);
        for (&i, w) in order.iter().zip(&windows) {
            units[i] = unit_windows(&runs[i].units, w.end);
        }
        Self {
            order,
            windows,
            units,
        }
    }

    /// The run, and the unit entry within it, whose window holds `ts`;
    /// `None` when no run's does.
    #[must_use]
    pub fn owner(&self, ts: Timestamp) -> Option<WindowOwner> {
        let run = self.order[owner(&self.windows, ts)?];
        let units = &self.units[run];
        Some(WindowOwner {
            run,
            unit: owner(&units.windows, ts).map(|k| units.order[k]),
        })
    }

    /// Where the window of the run at position `run` ends; `None` when it is
    /// unbounded, or there is no such run.
    #[must_use]
    pub fn run_end(&self, run: usize) -> Option<Timestamp> {
        let k = self.order.iter().position(|&i| i == run)?;
        self.windows[k].end
    }

    /// Where the window of unit entry `unit` of the run at position `run`
    /// ends; `None` when it is unbounded, or there is no such entry.
    #[must_use]
    pub fn unit_end(&self, run: usize, unit: usize) -> Option<Timestamp> {
        let units = self.units.get(run)?;
        let k = units.order.iter().position(|&i| i == unit)?;
        units.windows[k].end
    }
}

/// A session's runs, as positions among all of them, with their windows.
struct SessionRuns {
    runs: Vec<usize>,
    windows: SessionWindows,
}

impl SessionRuns {
    fn new(all: &[Run], runs: Vec<usize>) -> Self {
        let session: Vec<&Run> = runs.iter().map(|&i| &all[i]).collect();
        Self {
            windows: SessionWindows::new(&session),
            runs,
        }
    }
}

/// Where an item with a timestamp lands.
#[derive(Debug, Clone, Copy)]
enum Place {
    Excluded,
    /// Targeted-run position and unit index.
    Unit(usize, usize),
    Overhead(usize),
    Errored(usize),
    /// Targeted-run position and the incomplete unit's index.
    Incomplete(usize, usize),
}

#[derive(Default)]
struct RunAcc {
    total: UsageLedger,
    overhead: UsageLedger,
    unattributed: UsageLedger,
    units: Vec<UsageLedger>,
    items: Vec<UnattributedItem>,
    /// Main requests in an incomplete unit, by unit index: earliest
    /// timestamp and ledger.
    main_items: BTreeMap<usize, (Timestamp, UsageLedger)>,
}

#[derive(Default)]
struct SessionAcc {
    /// What the warnings of other sessions call this one.
    name: String,
    attributed: UsageLedger,
    unattributed: UsageLedger,
    excluded_sources: u64,
    excluded_main: u64,
    excluded: UsageLedger,
    items: Vec<SessionUnattributedItem>,
    untimestamped_main: Option<(String, UsageLedger)>,
}

struct Join<'a> {
    runs: &'a [Run],
    /// Indices into `runs` of the runs targeting the roadmap, in run order.
    targeted: Vec<usize>,
    /// For each run, its position in `targeted`.
    target_pos: Vec<Option<usize>>,
    accs: Vec<RunAcc>,
    totals: UsageLedger,
    /// The requests in `totals`, each with its session.
    counted: CountedRequests,
    phases: BTreeMap<String, UsageLedger>,
    phases_total: UsageLedger,
    overhead: UsageLedger,
    run_unattributed: UsageLedger,
    session_unattributed: UsageLedger,
}

impl Join<'_> {
    fn place(&self, session_runs: &SessionRuns, ts: Timestamp, errored: bool) -> Place {
        let Some(owner) = session_runs.windows.owner(ts) else {
            return Place::Excluded;
        };
        let ri = session_runs.runs[owner.run];
        let Some(pos) = self.target_pos[ri] else {
            return Place::Excluded;
        };
        if errored {
            return Place::Errored(pos);
        }
        match owner.unit {
            None => Place::Overhead(pos),
            Some(ui) if self.runs[ri].units[ui].is_complete() => Place::Unit(pos, ui),
            Some(ui) => Place::Incomplete(pos, ui),
        }
    }

    /// Counts one request in the total.
    fn count(&mut self, session: &SessionAcc, r: &RequestUsage) {
        self.totals.record(r);
        self.counted.note(&r.request_id, &session.name);
    }

    /// Books one request into every ledger `place` implies.
    fn book(&mut self, place: Place, session: &mut SessionAcc, r: &RequestUsage) {
        if let Place::Excluded = place {
            session.excluded.record(r);
            return;
        }
        self.count(session, r);
        session.attributed.record(r);
        match place {
            Place::Excluded => {}
            Place::Unit(pos, ui) => {
                let acc = &mut self.accs[pos];
                acc.total.record(r);
                acc.units[ui].record(r);
                let stem = self.runs[self.targeted[pos]].units[ui].unit.clone();
                self.phases.entry(stem).or_default().record(r);
                self.phases_total.record(r);
            }
            Place::Overhead(pos) => {
                let acc = &mut self.accs[pos];
                acc.total.record(r);
                acc.overhead.record(r);
                self.overhead.record(r);
            }
            Place::Errored(pos) | Place::Incomplete(pos, _) => {
                let acc = &mut self.accs[pos];
                acc.total.record(r);
                acc.unattributed.record(r);
                self.run_unattributed.record(r);
            }
        }
    }

    fn book_session_unattributed(&mut self, session: &mut SessionAcc, r: &RequestUsage) {
        self.count(session, r);
        self.session_unattributed.record(r);
        session.unattributed.record(r);
    }

    fn cause(&self, place: Place) -> Option<UnattributedCause> {
        match place {
            Place::Errored(_) => Some(UnattributedCause::Errored),
            Place::Incomplete(pos, ui) => {
                let unit = &self.runs[self.targeted[pos]].units[ui];
                Some(UnattributedCause::UnitIncomplete {
                    unit: unit.unit.clone(),
                    attempt: unit.attempt,
                })
            }
            _ => None,
        }
    }

    fn join_session(
        &mut self,
        report: &SessionReport,
        session_runs: &SessionRuns,
        session: &mut SessionAcc,
    ) {
        for source in &report.sources {
            if source.kind == SourceKind::Main {
                self.join_main(report, source, session_runs, session);
            } else {
                self.join_whole(report, source, session_runs, session);
            }
        }
    }

    fn join_whole(
        &mut self,
        report: &SessionReport,
        source: &SourceReport,
        session_runs: &SessionRuns,
        session: &mut SessionAcc,
    ) {
        let Some(anchor) = source
            .anchor
            .filter(|_| source.anchored)
            .map(Timestamp::from)
        else {
            for r in &source.requests {
                self.book_session_unattributed(session, r);
            }
            session.items.push(SessionUnattributedItem {
                session_uuid: report.session_id.clone(),
                kind: source.kind,
                id: source.id.clone(),
                label: source.label.clone(),
                workflow_run_id: source.run_id.clone(),
                cause: UnattributedCause::Unanchored,
                usage: summary(&ledger_of(&source.requests)),
            });
            return;
        };
        let errored = source.kind == SourceKind::WorkflowAgent && source.errored;
        let place = self.place(session_runs, anchor, errored);
        if let Place::Excluded = place {
            session.excluded_sources += 1;
        }
        for r in &source.requests {
            self.book(place, session, r);
        }
        if let (Some(cause), Place::Errored(pos) | Place::Incomplete(pos, _)) =
            (self.cause(place), place)
        {
            let run_id = self.runs[self.targeted[pos]].id.clone();
            self.accs[pos].items.push(UnattributedItem {
                run_id,
                session_uuid: report.session_id.clone(),
                kind: source.kind,
                id: source.id.clone(),
                label: source.label.clone(),
                workflow_run_id: source.run_id.clone(),
                timestamp: anchor,
                cause,
                usage: summary(&ledger_of(&source.requests)),
            });
        }
    }

    fn join_main(
        &mut self,
        report: &SessionReport,
        source: &SourceReport,
        session_runs: &SessionRuns,
        session: &mut SessionAcc,
    ) {
        for r in &source.requests {
            let Some(ts) = r.timestamp.filter(|_| source.anchored).map(Timestamp::from) else {
                self.book_session_unattributed(session, r);
                session
                    .untimestamped_main
                    .get_or_insert_with(|| (source.label.clone(), UsageLedger::new()))
                    .1
                    .record(r);
                continue;
            };
            let place = self.place(session_runs, ts, false);
            match place {
                Place::Excluded => {
                    session.excluded_main += 1;
                    self.book(place, session, r);
                }
                Place::Incomplete(pos, ui) => {
                    self.book(place, session, r);
                    let slot = self.accs[pos]
                        .main_items
                        .entry(ui)
                        .or_insert_with(|| (ts, UsageLedger::new()));
                    slot.0 = slot.0.min(ts);
                    slot.1.record(r);
                }
                _ => self.book(place, session, r),
            }
        }
        let main_items = self
            .accs
            .iter_mut()
            .enumerate()
            .flat_map(|(pos, acc)| {
                std::mem::take(&mut acc.main_items)
                    .into_iter()
                    .map(move |(ui, slot)| (pos, ui, slot))
            })
            .collect::<Vec<_>>();
        for (pos, ui, (ts, ledger)) in main_items {
            let unit = &self.runs[self.targeted[pos]].units[ui];
            let item = UnattributedItem {
                run_id: self.runs[self.targeted[pos]].id.clone(),
                session_uuid: report.session_id.clone(),
                kind: SourceKind::Main,
                id: source.id.clone(),
                label: source.label.clone(),
                workflow_run_id: None,
                timestamp: ts,
                cause: UnattributedCause::UnitIncomplete {
                    unit: unit.unit.clone(),
                    attempt: unit.attempt,
                },
                usage: summary(&ledger),
            };
            self.accs[pos].items.push(item);
        }
    }
}

/// Whether the run has sessions that its host noted. From the session of a run
/// without them, no request is dropped as a duplicate. A later run that names
/// the same session still shares its requests by the windows.
fn has_noted(run: &Run) -> bool {
    !run.session_uuids.is_empty()
}

/// How `run` joined, for which `total` was counted. `reaped` has each of its
/// sessions, or why it was not read.
fn run_join(
    run: &Run,
    total: &UsageLedger,
    reaped: &[(&str, Result<SessionReport, TranscriptError>)],
) -> RunJoin {
    // docs/specs/lane/roadmap-costs.md#runs-that-cannot-be-joined
    // This decides which runs the report says were not counted, in whole or
    // in part, and why.
    let sessions = run.sessions();
    if sessions.is_empty() {
        return RunJoin::Unjoinable;
    }
    let errors = sessions.iter().filter_map(|uuid| {
        let (uuid, result) = reaped.iter().find(|(reaped, _)| reaped == uuid)?;
        Some((*uuid, result.as_ref().err()?))
    });
    if !has_noted(run) {
        return match errors.map(|(_, error)| error.to_string()).next() {
            Some(reason) => RunJoin::Missing { reason },
            None => RunJoin::Joined,
        };
    }
    let missing: Vec<MissingSession> = errors
        .map(|(uuid, error)| MissingSession {
            session_uuid: uuid.to_owned(),
            reason: match error {
                // Its text lists every project directory, for each session.
                TranscriptError::SessionNotFound { .. } => "no transcript here".to_owned(),
                other => other.to_string(),
            },
        })
        .collect();
    if total.total().requests > 0 {
        return if missing.is_empty() {
            RunJoin::Joined
        } else {
            RunJoin::Partial { missing }
        };
    }
    let mut reason = "nothing was counted in its time".to_owned();
    if !missing.is_empty() {
        let missing: Vec<String> = missing.iter().map(ToString::to_string).collect();
        reason.push_str(&format!("; not read: {}", missing.join(", ")));
    }
    RunJoin::Missing { reason }
}

/// Joins the runs targeting `roadmap` to their sessions' spend by time
/// window.
///
/// `runs` is every run record of the project, of any target: runs of other
/// targets are needed because they own the items recorded inside their own
/// windows, and they clip an `open` run of this roadmap that shares a
/// session with them. Each distinct session of this roadmap's runs is located
/// and reaped through `src` exactly once. One that cannot be located or read
/// leaves its run [`RunJoin::Missing`], or [`RunJoin::Partial`] when another
/// session of the run was counted, and the rest of the report still proceeds;
/// a run that names no session is [`RunJoin::Unjoinable`]. See the
/// [module docs](self) for the windows, the buckets and what is counted of
/// several sessions.
///
/// # Examples
///
/// ```
/// use rdm_kernel::Timestamp;
/// use rdm_ext_runs::cost_report::{cost_report, RunJoin};
/// use rdm_ext_runs::model::{Run, RunDriver, RunStatus, RunTarget, RunUnit};
/// use rdm_transcript::transcript::MemoryTranscriptSource;
///
/// let t = |s: &str| -> Timestamp { s.parse().unwrap_or_default() };
/// let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", concat!(
///     r#"{"type":"assistant","requestId":"a","timestamp":"2026-01-01T10:00:10Z","message":{"model":"opus","usage":{"output_tokens":5}}}"#, "\n",
///     r#"{"type":"assistant","requestId":"b","timestamp":"2026-01-01T10:02:00Z","message":{"model":"opus","usage":{"output_tokens":7}}}"#, "\n",
/// ));
/// let run = Run {
///     id: "r1".into(),
///     project: "demo".into(),
///     driver: RunDriver::Autopilot,
///     target: RunTarget::Roadmap("auth".into()),
///     session_uuid: Some("s1".into()),
///     session_uuids: vec![],
///     args: None,
///     status: RunStatus::Closed,
///     started: t("2026-01-01T10:00:00Z"),
///     ended: Some(t("2026-01-01T10:05:00Z")),
///     stop_reason: Some("done".into()),
///     units: vec![RunUnit {
///         unit: "phase-1-login".into(),
///         attempt: 1,
///         started: t("2026-01-01T10:01:00Z"),
///         ended: Some(t("2026-01-01T10:03:00Z")),
///         outcome: Some("reviewed".into()),
///         rounds: vec![],
///     }],
/// };
/// let report = cost_report("auth", &[run], &src);
/// assert_eq!(report.runs[0].join, RunJoin::Joined);
/// assert_eq!(report.phases[0].stem, "phase-1-login");
/// assert_eq!(report.phases[0].usage.usage.output, 7);
/// assert_eq!(report.buckets.overhead.usage.output, 5);
/// assert_eq!(report.totals.usage.output, 12);
/// ```
#[must_use]
pub fn cost_report<S: TranscriptSource + ?Sized>(
    roadmap: &str,
    runs: &[Run],
    src: &S,
) -> RoadmapCostReport {
    let mut targeted: Vec<usize> = (0..runs.len())
        .filter(|&i| runs[i].target.roadmap() == Some(roadmap))
        .collect();
    targeted.sort_by(|&a, &b| {
        runs[a]
            .started
            .cmp(&runs[b].started)
            .then_with(|| runs[a].id.cmp(&runs[b].id))
    });
    let mut target_pos = vec![None; runs.len()];
    for (pos, &i) in targeted.iter().enumerate() {
        target_pos[i] = Some(pos);
    }

    // Every run of every target, grouped by session.
    let mut by_session: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, run) in runs.iter().enumerate() {
        for uuid in run.sessions() {
            by_session.entry(uuid).or_default().push(i);
        }
    }
    let by_session: BTreeMap<&str, SessionRuns> = by_session
        .into_iter()
        .map(|(uuid, indices)| (uuid, SessionRuns::new(runs, indices)))
        .collect();

    // Each distinct session of this roadmap's runs, located and reaped once.
    let (listed, unlisted): (Vec<usize>, Vec<usize>) =
        targeted.iter().partition(|&&i| has_noted(&runs[i]));
    let mut session_order: Vec<&str> = Vec::new();
    let mut add_sessions_of = |some: &[usize]| {
        for uuid in some.iter().flat_map(|&i| runs[i].sessions()) {
            if !session_order.contains(&uuid) {
                session_order.push(uuid);
            }
        }
        session_order.len()
    };
    let joined_as_read = add_sessions_of(&unlisted);
    add_sessions_of(&listed);
    let mut reaped: Vec<(&str, Result<SessionReport, TranscriptError>)> = session_order
        .iter()
        .map(|&uuid| {
            (
                uuid,
                locate_session(src, uuid).and_then(|loc| reap_session(src, &loc)),
            )
        })
        .collect();

    let mut join = Join {
        runs,
        accs: targeted
            .iter()
            .map(|&i| RunAcc {
                units: vec![UsageLedger::new(); runs[i].units.len()],
                ..RunAcc::default()
            })
            .collect(),
        targeted,
        target_pos,
        totals: UsageLedger::new(),
        counted: CountedRequests::default(),
        phases: BTreeMap::new(),
        phases_total: UsageLedger::new(),
        overhead: UsageLedger::new(),
        run_unattributed: UsageLedger::new(),
        session_unattributed: UsageLedger::new(),
    };

    let mut sessions = Vec::new();
    let mut session_items = Vec::new();
    let mut warnings = Vec::new();
    for (k, (uuid, result)) in reaped.iter_mut().enumerate() {
        let uuid = *uuid;
        let Ok(report) = result else { continue };
        let Some(session_runs) = by_session.get(uuid) else {
            continue;
        };
        // docs/specs/lane/roadmap-costs.md#the-same-request-in-two-sessions
        // This decides which of two sessions counts a request that both hold:
        // the one joined first, where only runs with noted sessions name the
        // later one. What any other run names stays as it was read.
        if k >= joined_as_read {
            report.drop_counted(&join.counted);
        }
        let mut acc = SessionAcc {
            name: format!("session {uuid}"),
            ..SessionAcc::default()
        };
        join.join_session(report, session_runs, &mut acc);
        let mut items = std::mem::take(&mut acc.items);
        if let Some((label, ledger)) = acc.untimestamped_main.take() {
            items.push(SessionUnattributedItem {
                session_uuid: report.session_id.clone(),
                kind: SourceKind::Main,
                id: report.session_id.clone(),
                label,
                workflow_run_id: None,
                cause: UnattributedCause::Untimestamped,
                usage: summary(&ledger),
            });
        }
        items.sort_by(|a, b| {
            kind_rank(a.kind)
                .cmp(&kind_rank(b.kind))
                .then_with(|| a.id.cmp(&b.id))
        });
        session_items.extend(items);
        warnings.extend(report.warnings.iter().map(|w| format!("{uuid}: {w}")));
        sessions.push(SessionCost {
            session_uuid: report.session_id.clone(),
            project_slug: report.project_slug.clone(),
            run_ids: join
                .targeted
                .iter()
                .filter(|&i| session_runs.runs.contains(i))
                .map(|&i| runs[i].id.clone())
                .collect(),
            totals: report.totals,
            attributed_to_runs: summary(&acc.attributed),
            unattributed: summary(&acc.unattributed),
            excluded: ExcludedCost {
                sources: acc.excluded_sources,
                main_requests: acc.excluded_main,
                usage: summary(&acc.excluded),
            },
        });
    }

    let excluded = sessions
        .iter()
        .fold(ExcludedCost::default(), |acc, s| ExcludedCost {
            sources: acc.sources.saturating_add(s.excluded.sources),
            main_requests: acc.main_requests.saturating_add(s.excluded.main_requests),
            usage: acc.usage + s.excluded.usage,
        });

    // Runs, phases and counts.
    let mut counts = RunCounts::default();
    let mut run_costs = Vec::with_capacity(join.targeted.len());
    let mut phase_meta: BTreeMap<String, (u64, u64, bool)> = BTreeMap::new();
    let mut unattributed = Vec::new();
    for (pos, &i) in join.targeted.iter().enumerate() {
        let run = &runs[i];
        let acc = &mut join.accs[pos];
        let state = run_join(run, &acc.total, &reaped);
        counts.runs += 1;
        match state {
            RunJoin::Joined => counts.joined += 1,
            RunJoin::Partial { .. } => counts.partial += 1,
            RunJoin::Missing { .. } => counts.missing += 1,
            RunJoin::Unjoinable => counts.unjoinable += 1,
        }
        if !run.is_complete() {
            counts.incomplete += 1;
        }
        // A run with no session has only itself to be bounded by.
        let alone;
        let mut in_sessions: Vec<&SessionRuns> = run
            .sessions()
            .iter()
            .filter_map(|uuid| by_session.get(uuid))
            .collect();
        if in_sessions.is_empty() {
            alone = SessionRuns::new(runs, vec![i]);
            in_sessions.push(&alone);
        }
        // The earliest end that a session gives; one without an end gives
        // none.
        let earliest = |end: &dyn Fn(&SessionWindows, usize) -> Option<Timestamp>| {
            in_sessions
                .iter()
                .filter_map(|session| {
                    let at = session.runs.iter().position(|&r| r == i)?;
                    end(&session.windows, at)
                })
                .min()
        };
        let units = run
            .units
            .iter()
            .enumerate()
            .map(|(ui, u)| UnitCost {
                unit: u.unit.clone(),
                attempt: u.attempt,
                started: u.started,
                ended: u.ended,
                window_end: earliest(&|windows, at| windows.unit_end(at, ui)),
                complete: u.is_complete(),
                outcome: u.outcome.clone(),
                wall_clock_ms: u.ended.map(|e| millis(u.started, e)),
                usage: summary(&acc.units[ui]),
            })
            .collect();
        if matches!(state, RunJoin::Joined | RunJoin::Partial { .. }) {
            for u in &run.units {
                let meta = phase_meta.entry(u.unit.clone()).or_default();
                meta.0 += 1;
                match u.ended {
                    Some(e) => meta.1 = meta.1.saturating_add(millis(u.started, e)),
                    None => meta.2 = true,
                }
            }
        }
        unattributed.append(&mut acc.items);
        run_costs.push(RunCost {
            id: run.id.clone(),
            driver: run.driver,
            status: run.status,
            status_label: crate::display::status_label(run),
            complete: run.is_complete(),
            session_uuid: run.session_uuid.clone(),
            session_uuids: run.session_uuids.clone(),
            join: state,
            started: run.started,
            ended: run.ended,
            window_end: earliest(&|windows, at| windows.run_end(at)),
            wall_clock_ms: run.ended.map(|e| millis(run.started, e)),
            totals: summary(&acc.total),
            models: model_rows(&acc.total),
            overhead: summary(&acc.overhead),
            unattributed: summary(&acc.unattributed),
            units,
        });
    }
    let run_rank: BTreeMap<&str, usize> = run_costs
        .iter()
        .enumerate()
        .map(|(k, r)| (r.id.as_str(), k))
        .collect();
    unattributed.sort_by(|a, b| {
        run_rank
            .get(a.run_id.as_str())
            .cmp(&run_rank.get(b.run_id.as_str()))
            .then_with(|| a.timestamp.cmp(&b.timestamp))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut phases: Vec<PhaseCost> = phase_meta
        .into_iter()
        .map(
            |(stem, (attempts, wall_clock_ms, has_incomplete_attempt))| {
                let ledger = join.phases.remove(&stem).unwrap_or_default();
                PhaseCost {
                    stem,
                    attempts,
                    wall_clock_ms,
                    has_incomplete_attempt,
                    usage: summary(&ledger),
                    models: model_rows(&ledger),
                }
            },
        )
        .collect();
    phases.sort_by(|a, b| {
        b.usage
            .total
            .cmp(&a.usage.total)
            .then_with(|| a.stem.cmp(&b.stem))
    });

    RoadmapCostReport {
        roadmap: roadmap.to_owned(),
        counts,
        totals: summary(&join.totals),
        models: model_rows(&join.totals),
        buckets: Buckets {
            phases: summary(&join.phases_total),
            overhead: summary(&join.overhead),
            unattributed: summary(&join.run_unattributed),
            session_unattributed: summary(&join.session_unattributed),
        },
        phases,
        unattributed,
        session_unattributed: session_items,
        excluded,
        runs: run_costs,
        sessions,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;
    use crate::model::RunTarget;
    use rdm_transcript::transcript::{
        MemoryTranscriptSource, TranscriptEntry, TranscriptPath, TranscriptSource,
    };

    /// `2026-01-01T10:MM:SSZ`.
    fn at(min: u32, sec: u32) -> String {
        format!("2026-01-01T10:{min:02}:{sec:02}Z")
    }

    fn t(min: u32, sec: u32) -> Timestamp {
        at(min, sec)
            .parse()
            .unwrap_or_else(|e| panic!("bad test time: {e}"))
    }

    /// An assistant line whose usage is `n` input, `2n` output, `3n` cache
    /// write and `4n` cache read, so every class is exercised. `tool_use`
    /// adds an `Agent` tool_use block with that id.
    fn line(req: &str, ts: Option<&str>, model: &str, n: u64, tool_use: Option<&str>) -> String {
        let ts = ts.map_or(String::new(), |ts| format!(r#""timestamp":"{ts}","#));
        let content = tool_use.map_or(String::new(), |id| {
            format!(r#""content":[{{"type":"tool_use","id":"{id}","name":"Agent"}}],"#)
        });
        format!(
            r#"{{"type":"assistant","requestId":"{req}",{ts}"message":{{"model":"{model}",{content}"usage":{{"input_tokens":{n},"output_tokens":{},"cache_creation_input_tokens":{},"cache_read_input_tokens":{}}}}}}}"#,
            2 * n,
            3 * n,
            4 * n
        )
    }

    fn result_line(ts: &str, run_id: &str) -> String {
        format!(r#"{{"type":"user","timestamp":"{ts}","toolUseResult":{{"runId":"{run_id}"}}}}"#)
    }

    fn meta(description: &str, tool_use: &str) -> String {
        format!(
            r#"{{"agentType":"general-purpose","description":"{description}","toolUseId":"{tool_use}"}}"#
        )
    }

    /// Adds an `Agent` subagent `id` with one request of size `n`.
    fn agent(
        src: MemoryTranscriptSource,
        session: &str,
        id: &str,
        tool_use: &str,
        n: u64,
    ) -> MemoryTranscriptSource {
        src.with_file(
            &format!("-p/{session}/subagents/agent-{id}.jsonl"),
            line(&format!("req-{id}"), None, "haiku", n, None),
        )
        .with_file(
            &format!("-p/{session}/subagents/agent-{id}.meta.json"),
            meta(&format!("agent {id}"), tool_use),
        )
    }

    fn unit(stem: &str, attempt: u32, started: Timestamp, ended: Option<Timestamp>) -> RunUnit {
        RunUnit {
            unit: stem.to_owned(),
            attempt,
            started,
            ended,
            outcome: ended.map(|_| "reviewed".to_owned()),
            rounds: vec![],
        }
    }

    fn run(
        id: &str,
        target: RunTarget,
        session: Option<&str>,
        started: Timestamp,
        ended: Option<Timestamp>,
        units: Vec<RunUnit>,
    ) -> Run {
        Run {
            id: id.to_owned(),
            project: "demo".to_owned(),
            driver: RunDriver::Autopilot,
            target,
            session_uuid: session.map(str::to_owned),
            session_uuids: vec![],
            args: None,
            status: if ended.is_some() {
                RunStatus::Closed
            } else {
                RunStatus::Open
            },
            started,
            ended,
            stop_reason: ended.map(|_| "done".to_owned()),
            units,
        }
    }

    fn roadmap(slug: &str) -> RunTarget {
        RunTarget::Roadmap(slug.to_owned())
    }

    fn sum(parts: &[UsageSummary]) -> UsageSummary {
        parts
            .iter()
            .copied()
            .fold(UsageSummary::default(), |a, b| a + b)
    }

    fn assert_run_identity(r: &RunCost) {
        let units: Vec<UsageSummary> = r.units.iter().map(|u| u.usage).collect();
        assert_eq!(
            sum(&[sum(&units), r.overhead, r.unattributed]),
            r.totals,
            "per-unit + overhead + unattributed == run total, per class, for {}",
            r.id
        );
    }

    fn assert_session_conservation(report: &RoadmapCostReport) {
        let all_runs: Vec<UsageSummary> = report.runs.iter().map(|r| r.totals).collect();
        let attributed: Vec<UsageSummary> = report
            .sessions
            .iter()
            .map(|s| s.attributed_to_runs)
            .collect();
        assert_eq!(sum(&all_runs), sum(&attributed));
        for s in &report.sessions {
            let runs: Vec<&RunCost> = report
                .runs
                .iter()
                .filter(|r| s.run_ids.contains(&r.id))
                .collect();
            // The total of a run that names another session spans both.
            let only = [s.session_uuid.clone()];
            if runs.iter().all(|r| {
                r.session_uuid.iter().all(|id| *id == only[0])
                    && (r.session_uuids.is_empty() || r.session_uuids == only)
            }) {
                let runs: Vec<UsageSummary> = runs.iter().map(|r| r.totals).collect();
                assert_eq!(sum(&runs), s.attributed_to_runs);
            }
            assert_eq!(
                sum(&[s.attributed_to_runs, s.unattributed, s.excluded.usage]),
                s.totals,
                "session {} conserves its spend",
                s.session_uuid
            );
        }
    }

    fn assert_roadmap_identity(report: &RoadmapCostReport) {
        let runs: Vec<UsageSummary> = report.runs.iter().map(|r| r.totals).collect();
        let sessions: Vec<UsageSummary> = report.sessions.iter().map(|s| s.unattributed).collect();
        assert_eq!(sum(&[sum(&runs), sum(&sessions)]), report.totals);
        let b = report.buckets;
        assert_eq!(
            sum(&[b.phases, b.overhead, b.unattributed, b.session_unattributed]),
            report.totals
        );
        let phases: Vec<UsageSummary> = report.phases.iter().map(|p| p.usage).collect();
        assert_eq!(sum(&phases), b.phases);
    }

    fn unattributed_pairs(report: &RoadmapCostReport) -> Vec<(String, String)> {
        report
            .unattributed
            .iter()
            .map(|u| (u.label.clone(), u.cause.to_string()))
            .collect()
    }

    /// One session exercising every run bucket: main requests before, in and
    /// between units and inside an incomplete unit; an agent in a complete
    /// unit; an agent in the incomplete unit; and an errored Workflow agent
    /// anchored inside the complete unit.
    fn every_bucket_session() -> MemoryTranscriptSource {
        let main = [
            line("m-overhead", Some(&at(0, 10)), "opus", 1, None),
            line("m-unit", Some(&at(1, 10)), "opus", 2, Some("tu-a")),
            result_line(&at(1, 20), "wf_r"),
            line("m-between", Some(&at(3, 0)), "opus", 3, None),
            line("m-incomplete", Some(&at(4, 10)), "opus", 4, Some("tu-b")),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let src = agent(src, "s1", "a", "tu-a", 10);
        let src = agent(src, "s1", "b", "tu-b", 20);
        src.with_file(
            "-p/s1/workflows/wf_r.json",
            r#"{"runId":"wf_r","workflowName":"review","workflowProgress":[{"type":"workflow_agent","agentId":"w","label":"refute:1","state":"error"}]}"#,
        )
        .with_file(
            "-p/s1/subagents/workflows/wf_r/agent-w.jsonl",
            line("req-w", None, "sonnet", 30, None),
        )
    }

    #[test]
    fn run_total_is_per_unit_plus_overhead_plus_unattributed() {
        let src = every_bucket_session();
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            t(0, 0),
            Some(t(9, 0)),
            vec![
                unit("phase-1-a", 1, t(1, 0), Some(t(2, 0))),
                unit("phase-2-b", 1, t(4, 0), None),
            ],
        );
        let report = cost_report("demo", &[r], &src);
        let run = &report.runs[0];
        assert_eq!(run.join, RunJoin::Joined);
        assert_run_identity(run);
        assert_session_conservation(&report);
        assert_roadmap_identity(&report);

        // Per unit: main m-unit (2) and agent a (10).
        assert_eq!(run.units[0].usage.usage.input, 12);
        // Overhead: m-overhead (1) and m-between (3).
        assert_eq!(run.overhead.usage.input, 4);
        // Unattributed: w errored (30), b (20) and m-incomplete (4) in the
        // incomplete unit.
        assert_eq!(run.unattributed.usage.input, 54);
        assert_eq!(run.units[1].usage, UsageSummary::default());
        assert_eq!(
            unattributed_pairs(&report),
            [
                ("review / refute:1".to_owned(), "errored".to_owned()),
                // Same timestamp: by id, and `b` sorts before `s1`.
                (
                    "agent b".to_owned(),
                    "unit-incomplete (phase-2-b attempt 1)".to_owned()
                ),
                (
                    "main session".to_owned(),
                    "unit-incomplete (phase-2-b attempt 1)".to_owned()
                ),
            ]
        );
        assert!(report.unattributed.iter().all(|u| u.run_id == "r1"));
        assert_eq!(report.excluded, ExcludedCost::default());
        assert_eq!(report.totals, report.sessions[0].totals);
    }

    #[test]
    fn a_rework_pair_attributes_both_entries_to_its_stem() {
        let main = [
            line("m1", Some(&at(1, 10)), "opus", 1, Some("tu-a")),
            line("m2", Some(&at(5, 10)), "opus", 2, Some("tu-b")),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let src = agent(src, "s1", "a", "tu-a", 10);
        let src = agent(src, "s1", "b", "tu-b", 20);
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            t(0, 0),
            Some(t(9, 0)),
            vec![
                unit("phase-1-a", 1, t(1, 0), Some(t(2, 0))),
                unit("phase-1-a", 2, t(5, 0), Some(t(6, 30))),
            ],
        );
        let report = cost_report("demo", &[r], &src);
        assert_eq!(report.phases.len(), 1);
        let phase = &report.phases[0];
        assert_eq!(phase.stem, "phase-1-a");
        assert_eq!(phase.attempts, 2);
        assert_eq!(phase.usage.usage.input, 1 + 10 + 2 + 20);
        assert_eq!(phase.wall_clock_ms, 60_000 + 90_000);
        assert!(!phase.has_incomplete_attempt);
        assert_run_identity(&report.runs[0]);
    }

    #[test]
    fn items_outside_the_run_window_are_excluded_and_counted() {
        let main = [
            line("m-before", Some(&at(0, 30)), "opus", 1, None),
            line("m-in", Some(&at(1, 30)), "opus", 2, None),
            line("m-launch", Some(&at(6, 0)), "opus", 3, Some("tu-late")),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let src = agent(src, "s1", "late", "tu-late", 50);
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            t(1, 0),
            Some(t(5, 0)),
            vec![],
        );
        let report = cost_report("demo", &[r], &src);
        // m-before precedes the run; m-launch and the agent it launched
        // follow its end.
        assert_eq!(report.excluded.sources, 1);
        assert_eq!(report.excluded.main_requests, 2);
        assert_eq!(report.excluded.usage.usage.input, 1 + 3 + 50);
        assert_eq!(report.totals.usage.input, 2);
        assert_eq!(report.buckets.overhead.usage.input, 2);
        assert!(report.unattributed.is_empty());
        assert!(report.session_unattributed.is_empty());
        assert_session_conservation(&report);
        assert_roadmap_identity(&report);
    }

    #[test]
    fn a_window_end_is_exclusive() {
        let main = [
            line("m-end", Some(&at(2, 0)), "opus", 1, None),
            line("m-run-end", Some(&at(5, 0)), "opus", 2, None),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            t(1, 0),
            Some(t(5, 0)),
            vec![unit("phase-1-a", 1, t(1, 0), Some(t(2, 0)))],
        );
        let report = cost_report("demo", &[r], &src);
        assert_eq!(report.buckets.phases.requests, 0);
        assert_eq!(report.buckets.overhead.usage.input, 1);
        assert_eq!(report.excluded.usage.usage.input, 2);
    }

    #[test]
    fn phases_are_ordered_by_total_then_stem_with_attempts_and_wall_clock() {
        let main = [
            line("m-c", Some(&at(1, 10)), "opus", 100, None),
            line("m-a", Some(&at(2, 10)), "opus", 50, None),
            line("m-b", Some(&at(3, 10)), "opus", 50, None),
            line("m-d", Some(&at(4, 10)), "opus", 5, None),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            t(0, 0),
            Some(t(9, 0)),
            vec![
                unit("phase-3-c", 1, t(1, 0), Some(t(1, 30))),
                unit("phase-2-b", 1, t(2, 0), Some(t(2, 20))),
                unit("phase-1-a", 1, t(3, 0), Some(t(3, 45))),
                unit("phase-4-d", 1, t(4, 0), None),
            ],
        );
        // phase-2-b's window [2:00, 2:20) holds m-a; phase-1-a's holds m-b.
        let report = cost_report("demo", &[r], &src);
        let rows: Vec<(&str, u64, u64, bool)> = report
            .phases
            .iter()
            .map(|p| {
                (
                    p.stem.as_str(),
                    p.usage.usage.input,
                    p.wall_clock_ms,
                    p.has_incomplete_attempt,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("phase-3-c", 100, 30_000, false),
                ("phase-1-a", 50, 45_000, false),
                ("phase-2-b", 50, 20_000, false),
                ("phase-4-d", 0, 0, true),
            ]
        );
        assert!(report.phases.iter().all(|p| p.attempts == 1));
        // Every class is carried per phase.
        let c = &report.phases[0].usage.usage;
        assert_eq!(
            (c.input, c.output, c.cache_write_5m, c.cache_read),
            (100, 200, 300, 400)
        );
    }

    #[test]
    fn a_roadmap_driven_by_two_runs_in_two_sessions_aggregates_both() {
        let src = MemoryTranscriptSource::new()
            .with_file("-p/s1.jsonl", line("m1", Some(&at(1, 10)), "opus", 1, None))
            .with_file(
                "-p2/s2.jsonl",
                [
                    line("m2", Some(&at(21, 10)), "opus", 2, None),
                    line("m3", Some(&at(25, 0)), "opus", 4, None),
                ]
                .join("\n"),
            );
        let runs = [
            run(
                "r1",
                roadmap("demo"),
                Some("s1"),
                t(0, 0),
                Some(t(9, 0)),
                vec![unit("phase-1-a", 1, t(1, 0), Some(t(2, 0)))],
            ),
            run(
                "r2",
                roadmap("demo"),
                Some("s2"),
                t(20, 0),
                Some(t(29, 0)),
                vec![unit("phase-1-a", 2, t(21, 0), Some(t(22, 0)))],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        assert_eq!(report.counts.joined, 2);
        assert_eq!(report.sessions.len(), 2);
        assert_eq!(report.totals.usage.input, 1 + 2 + 4);
        assert_eq!(report.phases.len(), 1);
        assert_eq!(report.phases[0].attempts, 2);
        assert_eq!(report.phases[0].usage.usage.input, 3);
        assert_eq!(report.buckets.overhead.usage.input, 4);
        for r in &report.runs {
            assert_run_identity(r);
        }
        assert_roadmap_identity(&report);
        assert_session_conservation(&report);
    }

    /// A [`TranscriptSource`] that counts how often each file is read.
    struct Counting {
        inner: MemoryTranscriptSource,
        reads: RefCell<BTreeMap<String, u32>>,
    }

    impl TranscriptSource for Counting {
        fn root_display(&self) -> String {
            self.inner.root_display()
        }

        fn list(&self, dir: &TranscriptPath) -> Result<Vec<TranscriptEntry>, TranscriptError> {
            self.inner.list(dir)
        }

        fn read(&self, file: &TranscriptPath) -> Result<String, TranscriptError> {
            *self.reads.borrow_mut().entry(file.to_string()).or_default() += 1;
            self.inner.read(file)
        }
    }

    #[test]
    fn two_runs_in_one_session_count_each_source_once() {
        let main = [
            line("m1", Some(&at(1, 10)), "opus", 1, None),
            line("m2", Some(&at(12, 0)), "opus", 2, None),
            line("m-gap", Some(&at(10, 30)), "opus", 8, None),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let src = agent(src, "s1", "orphan", "tu-missing", 40);
        let src = Counting {
            inner: src,
            reads: RefCell::new(BTreeMap::new()),
        };
        let runs = [
            run(
                "r1",
                roadmap("demo"),
                Some("s1"),
                t(0, 0),
                Some(t(10, 0)),
                vec![unit("phase-1-a", 1, t(1, 0), Some(t(2, 0)))],
            ),
            run(
                "r2",
                roadmap("demo"),
                Some("s1"),
                t(11, 0),
                Some(t(15, 0)),
                vec![unit("phase-2-b", 1, t(11, 30), Some(t(12, 30)))],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        assert_eq!(
            src.reads.borrow().get("-p/s1.jsonl").copied(),
            Some(1),
            "the shared session is reaped once"
        );
        assert_eq!(report.sessions.len(), 1);
        assert_eq!(report.sessions[0].run_ids, ["r1", "r2"]);
        let orphans: Vec<&SessionUnattributedItem> = report
            .session_unattributed
            .iter()
            .filter(|i| i.id == "orphan")
            .collect();
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].cause, UnattributedCause::Unanchored);
        let session = &report.sessions[0];
        // m-gap falls between the runs.
        assert_eq!(session.excluded.main_requests, 1);
        assert_eq!(
            report.totals,
            UsageSummary {
                requests: session.totals.requests - session.excluded.usage.requests,
                usage: rdm_transcript::usage::TokenUsage {
                    input: session.totals.usage.input - session.excluded.usage.usage.input,
                    output: session.totals.usage.output - session.excluded.usage.usage.output,
                    cache_write_5m: session.totals.usage.cache_write_5m
                        - session.excluded.usage.usage.cache_write_5m,
                    cache_write_1h: session.totals.usage.cache_write_1h
                        - session.excluded.usage.usage.cache_write_1h,
                    cache_read: session.totals.usage.cache_read
                        - session.excluded.usage.usage.cache_read,
                },
                total: session.totals.total - session.excluded.usage.total,
            },
            "roadmap total == session total - excluded"
        );
        assert_eq!(report.totals.usage.input, 1 + 2 + 40);
        assert_roadmap_identity(&report);
        assert_session_conservation(&report);
    }

    #[test]
    fn an_open_run_is_incomplete_and_clipped_by_a_later_run_of_any_target() {
        let main = [
            line("m1", Some(&at(1, 0)), "opus", 1, None),
            line("m-task", Some(&at(6, 0)), "opus", 2, Some("tu-t")),
            line("m-late", Some(&at(30, 0)), "opus", 4, None),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let src = agent(src, "s1", "t", "tu-t", 16);
        let runs = [
            run("open", roadmap("demo"), Some("s1"), t(0, 0), None, vec![]),
            run(
                "task-run",
                RunTarget::Task("fix".to_owned()),
                Some("s1"),
                t(5, 0),
                Some(t(10, 0)),
                vec![],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        assert_eq!(report.runs.len(), 1);
        let open = &report.runs[0];
        assert!(!open.complete);
        assert_eq!(open.status_label, "open (incomplete)");
        assert_eq!(open.window_end, Some(t(5, 0)));
        assert_eq!(open.wall_clock_ms, None);
        assert_eq!(report.counts.incomplete, 1);
        // Only m1 is the open run's; the task run owns m-task and its agent,
        // and m-late follows the task run's end.
        assert_eq!(open.totals.usage.input, 1);
        assert_eq!(report.excluded.sources, 1);
        assert_eq!(report.excluded.main_requests, 2);
        assert_session_conservation(&report);

        // With no later run, an open run's window is unbounded.
        let alone = cost_report("demo", &runs[..1], &src);
        assert_eq!(alone.runs[0].window_end, None);
        assert_eq!(alone.totals.usage.input, 1 + 2 + 16 + 4);
        assert_eq!(alone.excluded, ExcludedCost::default());
    }

    #[test]
    fn a_run_of_another_roadmap_owns_its_window() {
        let main = [
            line("m1", Some(&at(1, 0)), "opus", 1, None),
            line("m2", Some(&at(6, 0)), "opus", 2, None),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let runs = [
            run(
                "mine",
                roadmap("demo"),
                Some("s1"),
                t(0, 0),
                Some(t(5, 0)),
                vec![],
            ),
            run(
                "theirs",
                roadmap("other"),
                Some("s1"),
                t(5, 0),
                Some(t(9, 0)),
                vec![],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        assert_eq!(report.runs.len(), 1);
        assert_eq!(report.totals.usage.input, 1);
        assert_eq!(report.excluded.main_requests, 1);
    }

    #[test]
    fn a_missing_session_is_reported_while_the_others_still_join() {
        let src = MemoryTranscriptSource::new()
            .with_file("-p/s1.jsonl", line("m1", Some(&at(1, 0)), "opus", 1, None));
        let runs = [
            run(
                "joined",
                roadmap("demo"),
                Some("s1"),
                t(0, 0),
                Some(t(5, 0)),
                vec![],
            ),
            run(
                "gone",
                roadmap("demo"),
                Some("pruned"),
                t(6, 0),
                Some(t(9, 0)),
                vec![unit("phase-1-a", 1, t(6, 30), Some(t(7, 0)))],
            ),
            run(
                "escape",
                roadmap("demo"),
                Some("../x"),
                t(10, 0),
                None,
                vec![],
            ),
            run(
                "none",
                roadmap("demo"),
                None,
                t(11, 0),
                Some(t(12, 0)),
                vec![],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        let states: Vec<(&str, &RunJoin)> = report
            .runs
            .iter()
            .map(|r| (r.id.as_str(), &r.join))
            .collect();
        assert_eq!(states[0], ("joined", &RunJoin::Joined));
        match states[1].1 {
            RunJoin::Missing { reason } => assert!(!reason.is_empty()),
            other => panic!("expected missing, got {other:?}"),
        }
        assert!(matches!(states[2].1, RunJoin::Missing { .. }));
        assert_eq!(states[3], ("none", &RunJoin::Unjoinable));
        assert_eq!(
            (
                report.counts.runs,
                report.counts.joined,
                report.counts.missing,
                report.counts.unjoinable
            ),
            (4, 1, 2, 1)
        );
        assert_eq!(report.totals.usage.input, 1);
        // A missing run's units contribute no attempts.
        assert!(report.phases.is_empty());
        assert!(
            report.runs[1..]
                .iter()
                .all(|r| r.totals == UsageSummary::default())
        );
    }

    /// What a run without `session_uuids` is reported with does not depend on
    /// what other sessions hold.
    #[test]
    fn runs_without_noted_sessions_both_count_a_request_they_share() {
        let src = MemoryTranscriptSource::new()
            .with_file(
                "-p/s1.jsonl",
                line("shared", Some(&at(1, 0)), "opus", 1, None),
            )
            .with_file(
                "-p/s2.jsonl",
                line("shared", Some(&at(11, 0)), "opus", 1, None),
            );
        let runs = [
            run(
                "r1",
                roadmap("demo"),
                Some("s1"),
                t(0, 0),
                Some(t(5, 0)),
                vec![],
            ),
            run(
                "r2",
                roadmap("demo"),
                Some("s2"),
                t(10, 0),
                Some(t(15, 0)),
                vec![],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        let of_runs: Vec<u64> = report.runs.iter().map(|r| r.totals.requests).collect();
        assert_eq!(of_runs, [1, 1]);
        let of_sessions: Vec<u64> = report.sessions.iter().map(|s| s.totals.requests).collect();
        assert_eq!(of_sessions, [1, 1]);
        assert_eq!(report.totals.requests, 2);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    /// A run with `session_uuids`, as a host that notes its sessions leaves
    /// it.
    fn noting(mut run: Run, sessions: &[&str]) -> Run {
        run.session_uuids = sessions.iter().map(ToString::to_string).collect();
        run
    }

    /// A closed run of `target` without units, over these minutes.
    fn over(id: &str, target: RunTarget, session: Option<&str>, minutes: (u32, u32)) -> Run {
        let (from, to) = minutes;
        run(id, target, session, t(from, 0), Some(t(to, 0)), vec![])
    }

    /// A request of a main transcript: its id, minute and size.
    type Request<'a> = (&'a str, u32, u64);

    /// One main transcript for each session.
    fn transcripts(sessions: &[(&str, &[Request<'_>])]) -> MemoryTranscriptSource {
        let mut src = MemoryTranscriptSource::new();
        for (session, requests) in sessions {
            let lines: Vec<String> = requests
                .iter()
                .map(|(id, min, n)| line(id, Some(&at(*min, 0)), "opus", *n, None))
                .collect();
            src = src.with_file(&format!("-p/{session}.jsonl"), lines.join("\n"));
        }
        src
    }

    fn assert_identities(report: &RoadmapCostReport) {
        report.runs.iter().for_each(assert_run_identity);
        assert_session_conservation(report);
        assert_roadmap_identity(report);
    }

    fn inputs_of_runs(report: &RoadmapCostReport) -> Vec<u64> {
        report.runs.iter().map(|r| r.totals.usage.input).collect()
    }

    #[test]
    fn a_run_with_three_sessions_counts_all_of_them() {
        // In the first unit, in the second, between them, and after the run.
        let src = transcripts(&[
            (
                "m",
                &[("m1", 1, 1), ("m2", 5, 2), ("m3", 4, 3), ("m4", 12, 4)],
            ),
            (
                "a",
                &[("a1", 2, 10), ("a2", 6, 20), ("a3", 3, 30), ("a4", 13, 40)],
            ),
            (
                "b",
                &[
                    ("b1", 1, 100),
                    ("b2", 5, 200),
                    ("b3", 4, 300),
                    ("b4", 14, 400),
                ],
            ),
        ]);
        let units = vec![
            unit("phase-1-a", 1, t(1, 0), Some(t(3, 0))),
            unit("phase-2-b", 1, t(5, 0), Some(t(7, 0))),
        ];
        let r = run("r1", roadmap("demo"), None, t(0, 0), Some(t(10, 0)), units);
        let report = cost_report("demo", &[noting(r, &["m", "a", "b"])], &src);

        let phases: Vec<(&str, u64)> = report
            .phases
            .iter()
            .map(|p| (p.stem.as_str(), p.usage.usage.input))
            .collect();
        assert_eq!(phases, [("phase-2-b", 222), ("phase-1-a", 111)]);
        assert_eq!(report.buckets.overhead.usage.input, 333);
        assert_eq!(report.totals.usage.input, 666);
        assert_eq!(report.excluded.usage.usage.input, 444);
        assert_eq!(report.runs[0].join, RunJoin::Joined);
        assert_eq!(report.runs[0].totals, report.totals);
        let sessions: Vec<&str> = report
            .sessions
            .iter()
            .map(|s| s.session_uuid.as_str())
            .collect();
        assert_eq!(sessions, ["m", "a", "b"]);
        assert!(report.sessions.iter().all(|s| s.run_ids == ["r1"]));
        assert_identities(&report);
    }

    #[test]
    fn a_request_in_two_transcripts_is_counted_once() {
        let src = transcripts(&[
            ("s1", &[("shared", 1, 1), ("m1", 2, 2)]),
            ("s2", &[("shared", 1, 1), ("m2", 11, 4)]),
        ]);
        let within = [noting(
            over("r1", roadmap("demo"), None, (0, 15)),
            &["s1", "s2"],
        )];
        let across = [
            noting(over("r1", roadmap("demo"), None, (0, 5)), &["s1"]),
            noting(over("r2", roadmap("demo"), None, (0, 15)), &["s2"]),
        ];
        for runs in [&within[..], &across[..]] {
            let report = cost_report("demo", runs, &src);
            assert_eq!(report.totals.requests, 3);
            assert_eq!(report.totals.usage.input, 1 + 2 + 4);
            assert_eq!(report.sessions[0].totals.usage.input, 1 + 2);
            assert_eq!(report.sessions[1].totals.usage.input, 4);
            assert_eq!(
                report.warnings,
                [
                    "s2: main transcript: dropped 1 request(s) already counted by session s1"
                        .to_owned()
                ]
            );
            assert_identities(&report);
        }
    }

    #[test]
    fn a_run_without_noted_sessions_keeps_a_request_that_a_newer_run_has_too() {
        let src = transcripts(&[
            ("old", &[("shared", 11, 1), ("m1", 12, 2)]),
            ("new", &[("shared", 1, 1), ("m2", 2, 4)]),
        ]);
        let old = over("old-run", roadmap("demo"), Some("old"), (10, 15));
        // It started first, and is joined last all the same.
        let new = noting(over("new-run", roadmap("demo"), None, (0, 5)), &["new"]);
        let alone = cost_report("demo", std::slice::from_ref(&old), &src);
        let report = cost_report("demo", &[old, new], &src);
        assert_eq!(report.runs[1], alone.runs[0]);
        assert_eq!(report.sessions[0], alone.sessions[0]);
        assert_eq!(inputs_of_runs(&report), [4, 3]);
        assert_eq!(report.totals.requests, 3);
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert_identities(&report);
    }

    #[test]
    fn a_session_that_both_kinds_of_run_name_loses_nothing() {
        let src = transcripts(&[
            ("both", &[("shared", 1, 1), ("m1", 2, 2), ("m2", 11, 4)]),
            ("own", &[("shared", 12, 1), ("m3", 13, 8)]),
        ]);
        let runs = [
            over("r1", roadmap("demo"), Some("both"), (0, 5)),
            noting(
                over("r2", roadmap("demo"), None, (10, 15)),
                &["own", "both"],
            ),
        ];
        let report = cost_report("demo", &runs, &src);
        assert_eq!(inputs_of_runs(&report), [1 + 2, 4 + 8]);
        assert_eq!(report.totals.requests, 4);
        assert_eq!(report.sessions[0].session_uuid, "both");
        assert_eq!(report.sessions[0].run_ids, ["r1", "r2"]);
        assert_eq!(report.sessions[0].totals.requests, 3);
        assert_eq!(report.sessions[1].totals.requests, 1);
        assert_identities(&report);
    }

    #[test]
    fn a_second_run_of_a_pi_session_leaves_the_first_its_sessions() {
        let src = transcripts(&[
            ("m", &[("m1", 1, 1), ("m2", 11, 2)]),
            ("a", &[("a1", 2, 10)]),
            ("b", &[("b1", 12, 100)]),
        ]);
        let runs = |first: &str| {
            [
                noting(over("r1", roadmap(first), None, (0, 5)), &["m", "a"]),
                noting(
                    over("r2", roadmap("demo"), None, (10, 15)),
                    &["m", "a", "b"],
                ),
            ]
        };
        let report = cost_report("demo", &runs("demo"), &src);
        assert_eq!(inputs_of_runs(&report), [11, 102]);
        assert_eq!(report.totals.usage.input, 113);
        assert_eq!(report.counts.joined, 2);
        assert_identities(&report);

        let report = cost_report("demo", &runs("other"), &src);
        assert_eq!(inputs_of_runs(&report), [102]);
        assert_eq!(report.totals.usage.input, 102);
        assert_eq!(report.excluded.usage.usage.input, 11);
        assert_identities(&report);
    }

    #[test]
    fn a_request_outside_every_run_is_counted_in_another_session() {
        let src = transcripts(&[
            ("s1", &[("m1", 1, 1), ("shared", 7, 2)]),
            ("s2", &[("shared", 11, 2)]),
        ]);
        let listed = noting(over("r1", roadmap("demo"), None, (0, 5)), &["s1"]);
        let unlisted = over("r1", roadmap("demo"), Some("s1"), (0, 5));
        for first in [listed, unlisted] {
            let units = vec![unit("phase-2-b", 1, t(10, 0), Some(t(12, 0)))];
            let second = run("r2", roadmap("demo"), None, t(10, 0), Some(t(15, 0)), units);
            let report = cost_report("demo", &[first, noting(second, &["s2"])], &src);
            assert_eq!(report.phases[0].stem, "phase-2-b");
            assert_eq!(report.phases[0].usage.usage.input, 2);
            assert_eq!(report.totals.usage.input, 1 + 2);
            assert_eq!(report.excluded.usage.usage.input, 2);
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            assert_identities(&report);
        }
    }

    #[test]
    fn a_request_without_a_place_is_not_counted_in_another_session_too() {
        // The first session holds the shared request without a time, or in an
        // agent that nothing launched; the second in the run's window.
        let untimed = [
            line("m1", Some(&at(1, 0)), "opus", 1, None),
            line("shared", None, "opus", 2, None),
        ];
        let untimed = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", untimed.join("\n"));
        let orphan = transcripts(&[("s1", &[("m1", 1, 1)])]);
        let orphan = agent(orphan, "s1", "orphan", "tu-missing", 2);
        for (src, shared, cause) in [
            (untimed, "shared", UnattributedCause::Untimestamped),
            (orphan, "req-orphan", UnattributedCause::Unanchored),
        ] {
            let second = [
                line(shared, Some(&at(2, 0)), "opus", 2, None),
                line("m2", Some(&at(3, 0)), "opus", 4, None),
            ];
            let src = src.with_file("-p/s2.jsonl", second.join("\n"));
            let r = noting(over("r1", roadmap("demo"), None, (0, 5)), &["s1", "s2"]);
            let report = cost_report("demo", &[r], &src);
            assert_eq!(report.totals.requests, 3, "{cause}");
            assert_eq!(report.totals.usage.input, 1 + 2 + 4);
            assert_eq!(inputs_of_runs(&report), [1 + 4]);
            assert_eq!(report.sessions[1].totals.usage.input, 4);
            let items: Vec<(&str, &UnattributedCause, u64)> = report
                .session_unattributed
                .iter()
                .map(|i| (i.session_uuid.as_str(), &i.cause, i.usage.usage.input))
                .collect();
            assert_eq!(items, [("s1", &cause, 2)]);
            assert_eq!(report.buckets.session_unattributed.usage.input, 2);
            let of_second: Vec<&String> = report
                .warnings
                .iter()
                .filter(|w| w.starts_with("s2: "))
                .collect();
            assert_eq!(
                of_second,
                ["s2: main transcript: dropped 1 request(s) already counted by session s1"]
            );
            assert_identities(&report);
        }
    }

    /// What a session that cannot be read is reported with.
    fn missing(session: &str, reason: &str) -> MissingSession {
        MissingSession {
            session_uuid: session.to_owned(),
            reason: reason.to_owned(),
        }
    }

    const ESCAPES: &str = "invalid id \"../x\": it contains a path separator; pass a bare session \
                           uuid or Workflow run id";

    #[test]
    fn a_run_with_some_sessions_missing_is_partial() {
        let src = transcripts(&[("s1", &[("m1", 1, 1)])]);
        for (session, noted, not_read) in [
            (
                None,
                &["gone", "s1", "../x"][..],
                [
                    missing("gone", "no transcript here"),
                    missing("../x", ESCAPES),
                ],
            ),
            (
                Some("../x"),
                &["s1", "gone"][..],
                [
                    missing("../x", ESCAPES),
                    missing("gone", "no transcript here"),
                ],
            ),
        ] {
            let units = vec![unit("phase-1-a", 1, t(1, 0), Some(t(3, 0)))];
            let r = run(
                "r1",
                roadmap("demo"),
                session,
                t(0, 0),
                Some(t(5, 0)),
                units,
            );
            let report = cost_report("demo", &[noting(r, noted)], &src);
            let not_read = not_read.to_vec();
            assert_eq!(report.runs[0].join, RunJoin::Partial { missing: not_read });
            let counts = RunCounts {
                runs: 1,
                partial: 1,
                ..RunCounts::default()
            };
            assert_eq!(report.counts, counts);
            assert_eq!(report.phases[0].attempts, 1);
            assert_eq!(report.phases[0].wall_clock_ms, 120_000);
            assert_eq!(report.phases[0].usage.usage.input, 1);
            assert_eq!(report.totals.usage.input, 1);
            assert_identities(&report);
        }
    }

    #[test]
    fn a_run_with_nothing_counted_is_missing() {
        // Its one request lies before every run.
        let src = transcripts(&[("before", &[("m1", 1, 1)])]);
        let one_unit = || vec![unit("phase-1-a", 1, t(11, 0), Some(t(12, 0)))];
        let closed = |session| {
            let (from, to) = (t(10, 0), Some(t(15, 0)));
            run("r1", roadmap("demo"), session, from, to, one_unit())
        };
        for (noted, not_read) in [
            (&["gone"][..], "; not read: gone (no transcript here)"),
            (
                &["gone", "lost"],
                "; not read: gone (no transcript here), lost (no transcript here)",
            ),
            (&["before"], ""),
            (&["before", "gone"], "; not read: gone (no transcript here)"),
        ] {
            let report = cost_report("demo", &[noting(closed(None), noted)], &src);
            let reason = format!("nothing was counted in its time{not_read}");
            assert_eq!(report.runs[0].join, RunJoin::Missing { reason });
            assert_eq!(report.counts.missing, 1);
            assert_eq!(report.runs[0].totals, UsageSummary::default());
            assert_eq!(report.totals, UsageSummary::default());
            assert!(report.phases.is_empty());
            assert_identities(&report);
        }

        // The state of a run without the list depends on its session only.
        let report = cost_report("demo", &[closed(Some("before"))], &src);
        assert_eq!(report.runs[0].join, RunJoin::Joined);
        assert_eq!(report.phases[0].attempts, 1);
        assert_eq!(report.totals, UsageSummary::default());
    }

    #[test]
    fn an_open_run_ends_at_the_next_run_that_shares_a_session() {
        let units = vec![unit("phase-1-a", 1, t(1, 0), None)];
        let open = run("open", roadmap("demo"), None, t(0, 0), None, units);
        let runs = [
            noting(open, &["m", "a", "alone"]),
            noting(over("r3", roadmap("demo"), None, (8, 9)), &["m"]),
            noting(over("r2", roadmap("other"), None, (5, 6)), &["a"]),
        ];
        let report = cost_report("demo", &runs, &MemoryTranscriptSource::new());
        assert_eq!(report.runs[0].window_end, Some(t(5, 0)));
        assert_eq!(report.runs[0].units[0].window_end, Some(t(5, 0)));
        let report = cost_report("demo", &runs[..2], &MemoryTranscriptSource::new());
        assert_eq!(report.runs[0].window_end, Some(t(8, 0)));
        let report = cost_report("demo", &runs[..1], &MemoryTranscriptSource::new());
        assert_eq!(report.runs[0].window_end, None);
    }

    #[test]
    fn untimestamped_main_requests_are_session_unattributed() {
        let main = [
            line("m1", Some(&at(1, 0)), "opus", 1, None),
            line("m-no-ts", None, "opus", 2, None),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            t(0, 0),
            Some(t(5, 0)),
            vec![],
        );
        let report = cost_report("demo", &[r], &src);
        assert_eq!(report.session_unattributed.len(), 1);
        let item = &report.session_unattributed[0];
        assert_eq!(item.kind, SourceKind::Main);
        assert_eq!(item.cause, UnattributedCause::Untimestamped);
        assert_eq!(item.usage.usage.input, 2);
        assert_eq!(report.totals.usage.input, 3);
        assert_roadmap_identity(&report);
        assert_session_conservation(&report);
    }

    /// Every time in the serialized report keeps its trailing zeros, and a
    /// wall clock drops the part below a millisecond.
    #[test]
    fn a_serialized_report_writes_each_time_with_every_digit_it_had() {
        let time = |s: &str| s.parse().unwrap_or_else(|e| panic!("bad test time: {e}"));
        let main = [
            line(
                "m-launch",
                Some("2026-01-01T10:04:10.120Z"),
                "opus",
                1,
                Some("tu-a"),
            ),
            line(
                "m-later",
                Some("2026-01-01T10:04:20.123400Z"),
                "opus",
                2,
                None,
            ),
        ]
        .join("\n");
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", main);
        let src = agent(src, "s1", "a", "tu-a", 10);
        let r = run(
            "r1",
            roadmap("demo"),
            Some("s1"),
            time("2026-01-01T10:00:00.120Z"),
            Some(time("2026-01-01T10:09:00.123400Z")),
            vec![
                unit(
                    "phase-1-a",
                    1,
                    time("2026-01-01T10:01:00.123450Z"),
                    Some(time("2026-01-01T10:02:00.123400Z")),
                ),
                unit("phase-2-b", 1, time("2026-01-01T10:04:00.123456700Z"), None),
            ],
        );
        let report = cost_report("demo", &[r], &src);
        let json = serde_json::to_value(&report).unwrap_or_default();

        let run = &json["runs"][0];
        assert_eq!(run["started"], "2026-01-01T10:00:00.120Z");
        assert_eq!(run["ended"], "2026-01-01T10:09:00.123400Z");
        assert_eq!(run["window_end"], "2026-01-01T10:09:00.123400Z");
        // 540 003.4 ms.
        assert_eq!(run["wall_clock_ms"], 540_003);

        let complete = &run["units"][0];
        assert_eq!(complete["started"], "2026-01-01T10:01:00.123450Z");
        assert_eq!(complete["ended"], "2026-01-01T10:02:00.123400Z");
        assert_eq!(complete["window_end"], "2026-01-01T10:02:00.123400Z");
        // 59 999.95 ms: cut, not rounded.
        assert_eq!(complete["wall_clock_ms"], 59_999);
        let open = &run["units"][1];
        assert_eq!(open["started"], "2026-01-01T10:04:00.123456700Z");
        assert_eq!(open["ended"], serde_json::Value::Null);
        assert_eq!(open["window_end"], "2026-01-01T10:09:00.123400Z");

        // The agent's anchor, and the earliest of the main requests.
        let items: Vec<(&serde_json::Value, &serde_json::Value)> = json["unattributed"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| (&item["kind"], &item["timestamp"]))
            .collect();
        assert_eq!(
            items,
            [
                (&"agent".into(), &"2026-01-01T10:04:10.120Z".into()),
                (&"main".into(), &"2026-01-01T10:04:10.120Z".into()),
            ]
        );
    }

    #[test]
    fn no_runs_for_the_roadmap_is_an_empty_report() {
        let src = MemoryTranscriptSource::new();
        let runs = [run(
            "x",
            roadmap("other"),
            Some("s1"),
            t(0, 0),
            None,
            vec![],
        )];
        let report = cost_report("demo", &runs, &src);
        assert_eq!(report.counts, RunCounts::default());
        assert!(report.runs.is_empty() && report.sessions.is_empty());
        assert_eq!(report.totals, UsageSummary::default());
    }
}
