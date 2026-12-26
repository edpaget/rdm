//! Run-record operations: record a run, start and end its units, close it,
//! and list a project's runs.
//!
//! A [`Run`] records **what ran, where, when** — the lane driver, the
//! roadmap or task it drove, the sessions it ran in, and one
//! [`RunUnit`] entry per dispatched unit with its time window and outcome.
//! While a unit is open, [`record_round`] appends [`RunRound`] entries to it
//! naming the profile (step, model, effort, round, provider) each of its
//! rounds ran on.
//! Every operation here is commit-free and takes the clock as a parameter:
//! the runs extension never reads the clock or the environment for run data,
//! so the caller (the CLI, or the extension's operation) supplies `now` and
//! the session uuids. [`name_sessions`] adds the ones a host noted to the run
//! that another operation has just written.
//!
//! The run record's typed view ([`Run`]) is [`crate::model`]'s and its `run`
//! kind [`crate::kind`]'s; reading and writing a run file ([`load_run`],
//! [`write_run`], [`run_path`]) is here.

use rdm_kernel::Timestamp;

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::model::Effort;
use rdm_core::vocabulary::ACTIVE;
use rdm_extkit::items::{Calls, PlanItems, is_absent, is_phase_number};
use rdm_kernel::store::{RelPath, Store};

use crate::kind::{RUN, registry};
use crate::model::{Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit};

use crate::error::{Error, Result};

/// Returns the path to a run-record file.
///
/// # Panics
///
/// Panics if `project` or `run_id` contains a `.` or `..` path component or
/// a `\\`, or `project` starts with `/`. A `run_id` taken from user input
/// must be validated first; the public run operations do so and return
/// [`Error::RunNotFound`] instead.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     rdm_ext_runs::ops::run_path("fbm", "2026-09-24-1530-a1b2").as_str(),
///     "projects/fbm/runs/2026-09-24-1530-a1b2.md"
/// );
/// ```
#[must_use]
pub fn run_path(project: &str, run_id: &str) -> RelPath {
    registry()
        .path(RUN, ACTIVE, &[("project", project), ("run", run_id)])
        .expect("valid path")
}

/// Builds a run file's path from a caller-supplied id, refusing any id that
/// is not a single path component.
///
/// A run id is user input (`rdm run show <id>`), so an id such as `../x`
/// must surface as [`Error::RunNotFound`] — no run can carry it — rather
/// than reach [`run_path`], which panics on a path-escaping component.
fn run_file_path(project: &str, run_id: &str) -> Result<RelPath> {
    if !rdm_core::paths::is_single_component(run_id) {
        return Err(Error::RunNotFound(run_id.to_string()));
    }
    Ok(run_path(project, run_id))
}

/// Loads and parses a run record from the store.
///
/// It does not check target existence: a run whose roadmap or task has
/// since been deleted or archived (a dangling target) still loads.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if the run file does not exist or
/// `run_id` is not a single path component (it contains `/` or `\\`, is
/// empty, or is `.`/`..`) and so can never name a run, [`CoreError::Io`] on
/// read failure, or [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`]
/// if the YAML is invalid.
pub fn load_run(store: &impl Store, project: &str, run_id: &str) -> Result<Document<Run>> {
    let path = run_file_path(project, run_id)?;
    if !store.exists(&path) {
        return Err(Error::RunNotFound(run_id.to_string()));
    }
    let content = store.read(&path)?;
    Ok(rdm_core::io::parse_stored(&path, &content)?)
}

/// Writes a run record to the store.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if `run_id` is not a single path
/// component (see [`load_run`]), [`CoreError::Io`] if writing fails, or
/// [`CoreError::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_run(
    store: &mut impl Store,
    project: &str,
    run_id: &str,
    doc: &Document<Run>,
) -> Result<()> {
    let path = run_file_path(project, run_id)?;
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

/// Adds the sessions of `ids` that the run does not name yet, and writes it
/// if there was one.
///
/// `doc` is the run as the operation before this one wrote it, which may
/// have closed it: the sessions of a run are complete only with its last
/// write.
///
/// # Errors
///
/// Those of [`write_run`].
///
/// # Examples
///
/// ```
/// use rdm_core::document::Document;
/// use rdm_ext_runs::model::Run;
/// use rdm_ext_runs::ops::{load_run, name_sessions, write_run};
/// use rdm_kernel::store::MemoryStore;
///
/// let mut store = MemoryStore::new();
/// let doc = Document::<Run>::parse(
///     "---\nid: r1\nproject: demo\ndriver: autopilot\nroadmap: auth\nstatus: open\n\
///      started: 2026-01-01T10:00:00Z\nunits: []\n---\n",
/// )?;
/// write_run(&mut store, "demo", "r1", &doc)?;
/// name_sessions(&mut store, "demo", doc, &["main".into(), "planner".into()])?;
/// assert_eq!(load_run(&store, "demo", "r1")?.frontmatter.sessions(), ["main", "planner"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn name_sessions(
    store: &mut impl Store,
    project: &str,
    mut doc: Document<Run>,
    ids: &[String],
) -> Result<Document<Run>> {
    if doc.frontmatter.add_sessions(ids) {
        let id = doc.frontmatter.id.clone();
        write_run(store, project, &id, &doc)?;
    }
    Ok(doc)
}

/// Request describing a new run to record.
#[derive(Debug, Clone)]
pub struct CreateRun<'a> {
    /// Project the run belongs to.
    pub project: &'a str,
    /// Which lane driver is opening the run.
    pub driver: RunDriver,
    /// The roadmap or task the run drives. Must exist at record time.
    pub target: RunTarget,
    /// The raw Claude Code session uuid, when known. An empty string is
    /// treated as absent.
    pub session_uuid: Option<&'a str>,
    /// Free-form invocation arguments of the driver. An empty string is
    /// treated as absent.
    pub args: Option<&'a str>,
    /// The mint instant: becomes the run's `started` and seeds its id.
    pub now: Timestamp,
}

/// Records a new `open` run with no units.
///
/// The id is `YYYY-MM-DD-HHMM-xxxx` from `now` plus a collision-resistant
/// suffix, probed against the project's existing run files.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`Error::RoadmapNotFound`] / [`Error::TaskNotFound`] if the target
/// doesn't exist, [`Error::RunIdExhausted`] if repeated id-generation
/// attempts all collided, [`CoreError::Io`] if the write fails, or
/// [`CoreError::FrontmatterParse`] if serialization fails.
///
/// # Examples
///
/// ```
/// use rdm_kernel::Timestamp;
/// use rdm_ext_runs::model::{RunDriver, RunStatus, RunTarget};
/// use rdm_ext_runs::ops::{CreateRun, create_run};
/// use rdm_kernel::store::MemoryStore;
///
/// let mut store = MemoryStore::new();
/// rdm_core::ops::init::init(&mut store).unwrap();
/// rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
/// // Task `fix-bug` is read through the host's `task.get`: here a
/// // stand-in host that serves it, from rdm-extkit's `test-support`.
/// # use rdm_extkit::test_support::{Items, ItemsStub, Task};
/// # let (stub, _) = ItemsStub::new(Items::tasks(vec![Task::new("fix-bug", "open")]));
/// # let mut host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
/// #     .extension(Box::new(stub))
/// #     .build();
/// let mut store =
///     rdm_extkit::items::Hosted::new(&mut store, &mut host, rdm_host::CallContext::new(None));
///
/// let run = create_run(
///     &mut store,
///     CreateRun {
///         project: "demo",
///         driver: RunDriver::DispatchPhase,
///         target: RunTarget::Task("fix-bug".into()),
///         session_uuid: Some("0f3c9a1e-1111-4222-8333-444455556666"),
///         args: None,
///         now: Timestamp::now(),
///     },
/// )
/// .unwrap();
/// assert_eq!(run.frontmatter.status, RunStatus::Open);
/// assert!(run.frontmatter.units.is_empty());
/// ```
pub fn create_run<S: Store + Calls>(store: &mut S, req: CreateRun<'_>) -> Result<Document<Run>> {
    let CreateRun {
        project,
        driver,
        target,
        session_uuid,
        args,
        now,
    } = req;
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    match &target {
        // A roadmap is read through the host's `roadmap.get`, a task
        // through its `task.get`, whoever serves them.
        RunTarget::Roadmap(slug) => {
            if !PlanItems::new(&mut *store).roadmap_exists(project, slug)? {
                return Err(Error::RoadmapNotFound(slug.clone()));
            }
        }
        RunTarget::Task(slug) => {
            if !PlanItems::new(&mut *store).task_exists(project, slug)? {
                return Err(Error::TaskNotFound(slug.clone()));
            }
        }
    }

    let id = next_available_run_id(store, project, || {
        rdm_core::ops::id::generate_timestamp_id(now)
    })?;
    let non_empty = |s: Option<&str>| s.filter(|v| !v.is_empty()).map(str::to_string);
    let doc = Document {
        frontmatter: Run {
            id: id.clone(),
            project: project.to_string(),
            driver,
            target,
            session_uuid: non_empty(session_uuid),
            session_uuids: vec![],
            args: non_empty(args),
            status: RunStatus::Open,
            started: now,
            ended: None,
            stop_reason: None,
            units: Vec::new(),
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    write_run(store, project, &id, &doc)?;
    Ok(doc)
}

/// Returns the first candidate id that does not collide with an existing
/// run file, retrying up to
/// [`MAX_ID_ATTEMPTS`](rdm_core::ops::id::MAX_ID_ATTEMPTS) times.
fn next_available_run_id(
    store: &impl Store,
    project: &str,
    candidate: impl FnMut() -> String,
) -> Result<String> {
    rdm_core::ops::id::next_available_id(
        |id| store.exists(&run_path(project, id)),
        candidate,
        Error::RunIdExhausted,
    )
}

/// Loads a single run by id.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if the run doesn't exist — including an
/// id that can never name a run because it is not a single path component
/// (such as `../x`) — [`CoreError::Io`] on read failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] on a malformed
/// run file.
pub fn get_run(store: &impl Store, project: &str, run_id: &str) -> Result<Document<Run>> {
    load_run(store, project, run_id)
}

/// Lists all runs for a project, sorted by id — which is chronological,
/// since ids start with the mint timestamp.
///
/// Returns an empty vec if the runs directory doesn't exist. Compose with
/// [`filter_runs`] to narrow by roadmap or task.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project does not exist,
/// [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a run file
/// has invalid frontmatter.
pub fn list_runs(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Run>)>> {
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let mut runs = Vec::new();
    for found in registry().enumerate(store, RUN, Some(ACTIVE), &[("project", project)])? {
        let id = found.at.id();
        let doc = load_run(store, project, id)?;
        runs.push((id.to_string(), doc));
    }
    runs.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(runs)
}

/// Filter criteria for [`run_matches`].
///
/// Each populated field narrows the result independently; the default (all
/// `None`) keeps every run. Matching is by recorded slug only — a run whose
/// roadmap has since been deleted still matches its slug.
#[derive(Debug, Clone, Default)]
pub struct RunFilter {
    /// Keep only runs driving exactly this roadmap.
    pub roadmap: Option<String>,
    /// Keep only runs driving exactly this task.
    pub task: Option<String>,
}

/// Returns whether `run` satisfies every populated criterion in `filter`.
#[must_use]
pub fn run_matches(run: &Run, filter: &RunFilter) -> bool {
    filter
        .roadmap
        .as_deref()
        .is_none_or(|r| run.target.roadmap() == Some(r))
        && filter
            .task
            .as_deref()
            .is_none_or(|t| run.target.task() == Some(t))
}

/// Filters `runs` to those satisfying `filter`, preserving order.
#[must_use]
pub fn filter_runs(
    runs: Vec<(String, Document<Run>)>,
    filter: &RunFilter,
) -> Vec<(String, Document<Run>)> {
    runs.into_iter()
        .filter(|(_, doc)| run_matches(&doc.frontmatter, filter))
        .collect()
}

/// Loads a run and refuses when it is already closed or abandoned.
fn load_open_run(store: &impl Store, project: &str, run_id: &str) -> Result<Document<Run>> {
    let doc = load_run(store, project, run_id)?;
    if doc.frontmatter.status.is_terminal() {
        return Err(Error::RunNotOpen {
            run_id: run_id.to_string(),
            status: doc.frontmatter.status,
        });
    }
    Ok(doc)
}

/// Starts a new unit entry on an open run.
///
/// On a roadmap run, `unit` is a phase stem or number, resolved against the
/// run's roadmap (so `3` and `phase-3-run-artifact` name the same unit); on
/// a task run it must be the run's task slug. The new entry's attempt
/// ordinal is one more than the number of entries this run already has for
/// the resolved unit — a rework re-dispatch appends a new entry, never
/// mutates an old one.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if the run doesn't exist,
/// [`Error::RunNotOpen`] if it is closed or abandoned,
/// [`Error::RunUnitAlreadyOpen`] while another unit entry is still open,
/// [`Error::PhaseNotFound`] / [`Error::RoadmapNotFound`] if a roadmap run's
/// unit does not resolve to an existing phase — including a unit that is not
/// a single path component (such as `../x`) — [`Error::RunUnitMismatch`] if
/// a task run's unit is not its task, [`Error::Host`] if the host's
/// `phase.get` or `roadmap.get` fails for a reason other than the item's
/// absence, or [`CoreError::Io`] / [`CoreError::FrontmatterParse`] on read
/// or write failure.
pub fn start_unit<S: Store + Calls>(
    store: &mut S,
    project: &str,
    run_id: &str,
    unit: &str,
    now: Timestamp,
) -> Result<Document<Run>> {
    let mut doc = load_open_run(store, project, run_id)?;
    if let Some(open) = doc.frontmatter.units.iter().find(|u| !u.is_complete()) {
        return Err(Error::RunUnitAlreadyOpen {
            run_id: run_id.to_string(),
            unit: open.unit.clone(),
            attempt: open.attempt,
        });
    }
    let resolved = match &doc.frontmatter.target {
        RunTarget::Roadmap(roadmap) => {
            // A unit that is not a single path component (`../x`) can never
            // name a phase, so it is never asked after.
            if !rdm_core::paths::is_single_component(unit) {
                return Err(Error::PhaseNotFound(unit.to_string()));
            }
            // The phase is read through the host's `phase.get`, whoever
            // serves phases, which resolves a phase number to its stem.
            let mut items = PlanItems::new(&mut *store);
            match items.phase_stem(project, roadmap, unit) {
                Ok(stem) => stem,
                // A phase number names nothing in a roadmap that is gone.
                Err(err)
                    if is_absent(&err)
                        && is_phase_number(unit)
                        && !items.roadmap_exists(project, roadmap)? =>
                {
                    return Err(Error::RoadmapNotFound(roadmap.clone()));
                }
                Err(err) if is_absent(&err) => {
                    return Err(Error::PhaseNotFound(unit.to_string()));
                }
                Err(err) => return Err(err.into()),
            }
        }
        RunTarget::Task(task) => {
            if unit != task {
                return Err(Error::RunUnitMismatch {
                    run_id: run_id.to_string(),
                    unit: unit.to_string(),
                    expected: task.clone(),
                });
            }
            task.clone()
        }
    };
    let prior = doc
        .frontmatter
        .units
        .iter()
        .filter(|u| u.unit == resolved)
        .count();
    let attempt = u32::try_from(prior).unwrap_or(u32::MAX).saturating_add(1);
    doc.frontmatter.units.push(RunUnit {
        unit: resolved,
        attempt,
        started: now,
        ended: None,
        outcome: None,
        rounds: Vec::new(),
    });
    write_run(store, project, run_id, &doc)?;
    Ok(doc)
}

/// Ends the run's single open unit entry with an outcome.
///
/// `outcome` is free-form (the lane's own vocabulary — `reviewed`,
/// `rework`, `escalated`, …) but must be non-empty.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if the run doesn't exist,
/// [`Error::RunNotOpen`] if it is closed or abandoned,
/// [`Error::RunOutcomeEmpty`] if `outcome` is empty or whitespace,
/// [`Error::RunNoOpenUnit`] if no unit entry is open, or [`CoreError::Io`] /
/// [`CoreError::FrontmatterParse`] on read or write failure.
pub fn end_unit(
    store: &mut impl Store,
    project: &str,
    run_id: &str,
    outcome: &str,
    now: Timestamp,
) -> Result<Document<Run>> {
    let mut doc = load_open_run(store, project, run_id)?;
    if outcome.trim().is_empty() {
        return Err(Error::RunOutcomeEmpty);
    }
    let open = doc
        .frontmatter
        .units
        .iter_mut()
        .find(|u| !u.is_complete())
        .ok_or_else(|| Error::RunNoOpenUnit(run_id.to_string()))?;
    open.ended = Some(now);
    open.outcome = Some(outcome.to_string());
    write_run(store, project, run_id, &doc)?;
    Ok(doc)
}

/// Request describing one round entry to record on a run's open unit.
#[derive(Debug, Clone)]
pub struct RecordRound<'a> {
    /// Project the run belongs to.
    pub project: &'a str,
    /// The run to record on.
    pub run_id: &'a str,
    /// The dispatch step the round resolved, stored verbatim. The caller
    /// has validated it against the dispatch-step vocabulary
    /// (`rdm model resolve`'s steps).
    pub step: &'a str,
    /// The model id rdm requested for the round (never the transcript's
    /// `message.model`). Must be non-empty; stored verbatim.
    pub model: &'a str,
    /// The reasoning effort the round requested.
    pub effort: Effort,
    /// The round number: 0 for the unit's initial resolution of a step,
    /// higher for revise/rework rounds. Not checked for order or
    /// uniqueness.
    pub round: u32,
    /// The provider the round was routed to, when known. An empty or
    /// whitespace-only string is treated as absent.
    pub provider: Option<&'a str>,
}

/// Appends a round entry to the run's single open unit.
///
/// The entry is plain data: core checks its shape but attaches no meaning
/// to it, so it never compares an entry with the unit's earlier rounds.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if the run doesn't exist,
/// [`Error::RunNotOpen`] if it is closed or abandoned,
/// [`Error::RunRoundModelEmpty`] if `model` is empty or whitespace,
/// [`Error::RunNoOpenUnit`] if no unit entry is open, or [`CoreError::Io`] /
/// [`CoreError::FrontmatterParse`] on read or write failure.
///
/// # Examples
///
/// ```
/// use rdm_kernel::Timestamp;
/// use rdm_core::model::Effort;
/// use rdm_ext_runs::model::{RunDriver, RunTarget};
/// use rdm_ext_runs::ops::{CreateRun, RecordRound, create_run, record_round, start_unit};
/// use rdm_kernel::store::MemoryStore;
///
/// let mut store = MemoryStore::new();
/// rdm_core::ops::init::init(&mut store).unwrap();
/// rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
/// // Task `fix-bug` is read through the host's `task.get`: here a
/// // stand-in host that serves it, from rdm-extkit's `test-support`.
/// # use rdm_extkit::test_support::{Items, ItemsStub, Task};
/// # let (stub, _) = ItemsStub::new(Items::tasks(vec![Task::new("fix-bug", "open")]));
/// # let mut host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
/// #     .extension(Box::new(stub))
/// #     .build();
/// let mut store =
///     rdm_extkit::items::Hosted::new(&mut store, &mut host, rdm_host::CallContext::new(None));
/// let run = create_run(
///     &mut store,
///     CreateRun {
///         project: "demo",
///         driver: RunDriver::DispatchPhase,
///         target: RunTarget::Task("fix-bug".into()),
///         session_uuid: None,
///         args: None,
///         now: Timestamp::now(),
///     },
/// )
/// .unwrap();
/// let id = run.frontmatter.id;
/// start_unit(&mut store, "demo", &id, "fix-bug", Timestamp::now()).unwrap();
///
/// let doc = record_round(
///     &mut store,
///     RecordRound {
///         project: "demo",
///         run_id: &id,
///         step: "implement",
///         model: "opus",
///         effort: Effort::Medium,
///         round: 0,
///         provider: None,
///     },
/// )
/// .unwrap();
/// assert_eq!(doc.frontmatter.units[0].rounds[0].step, "implement");
/// ```
pub fn record_round(store: &mut impl Store, req: RecordRound<'_>) -> Result<Document<Run>> {
    let RecordRound {
        project,
        run_id,
        step,
        model,
        effort,
        round,
        provider,
    } = req;
    let mut doc = load_open_run(store, project, run_id)?;
    if model.trim().is_empty() {
        return Err(Error::RunRoundModelEmpty);
    }
    let open = doc
        .frontmatter
        .units
        .iter_mut()
        .find(|u| !u.is_complete())
        .ok_or_else(|| Error::RunNoOpenUnit(run_id.to_string()))?;
    open.rounds.push(RunRound {
        step: step.to_string(),
        model: model.to_string(),
        effort,
        round,
        provider: provider
            .filter(|p| !p.trim().is_empty())
            .map(str::to_string),
    });
    write_run(store, project, run_id, &doc)?;
    Ok(doc)
}

/// How a run ends: the two terminal [`RunStatus`] values, so `open` is
/// unrepresentable as a close status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnd {
    /// The driver finished and recorded why.
    Closed,
    /// The driver was interrupted.
    Abandoned,
}

impl From<RunEnd> for RunStatus {
    fn from(end: RunEnd) -> Self {
        match end {
            RunEnd::Closed => RunStatus::Closed,
            RunEnd::Abandoned => RunStatus::Abandoned,
        }
    }
}

/// Closes or abandons an open run, stamping its end time and stop reason.
///
/// A unit entry still open at close time is left as is — without `ended` —
/// and reported incomplete: recording is observe-only, so a close never
/// fails because the lane skipped a `unit-end`.
///
/// # Errors
///
/// Returns [`Error::RunNotFound`] if the run doesn't exist,
/// [`Error::RunNotOpen`] if it is already closed or abandoned,
/// [`Error::RunStopReasonEmpty`] if `stop_reason` is empty or whitespace,
/// or [`CoreError::Io`] / [`CoreError::FrontmatterParse`] on read or write failure.
pub fn close_run(
    store: &mut impl Store,
    project: &str,
    run_id: &str,
    end: RunEnd,
    stop_reason: &str,
    now: Timestamp,
) -> Result<Document<Run>> {
    let mut doc = load_open_run(store, project, run_id)?;
    if stop_reason.trim().is_empty() {
        return Err(Error::RunStopReasonEmpty);
    }
    doc.frontmatter.status = end.into();
    doc.frontmatter.ended = Some(now);
    doc.frontmatter.stop_reason = Some(stop_reason.to_string());
    write_run(store, project, run_id, &doc)?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::ops::id::MAX_ID_ATTEMPTS;
    use rdm_extkit::test_support::StoreItems;
    use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
    use rdm_kernel::store::MemoryStore;

    /// Writes open task `slug` of project `test`, titled `title`, created
    /// today, as the task file format holds it: the task operations live in
    /// the tasks extension.
    fn seed_task(store: &mut MemoryStore, slug: &str, title: &str) {
        rdm_extkit::test_support::seed::seed_task(
            store,
            rdm_extkit::test_support::seed::SeedTask {
                project: "test",
                slug,
                title,
                ..Default::default()
            },
        )
        .unwrap();
    }

    fn t(min: u32, sec: u32) -> Timestamp {
        format!("2026-09-24T15:{min:02}:{sec:02}Z").parse().unwrap()
    }

    /// Deletes roadmap `slug` and its phases straight through the store:
    /// the roadmap operations live in the roadmaps extension.
    fn delete_roadmap(store: &mut MemoryStore, project: &str, slug: &str) {
        for (stem, _) in rdm_ext_roadmaps::io::list_phases(store, project, slug).unwrap() {
            store
                .delete(&rdm_ext_roadmaps::kind::phase_path(project, slug, &stem))
                .unwrap();
        }
        store
            .delete(&rdm_ext_roadmaps::kind::roadmap_path(project, slug))
            .unwrap();
    }

    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        rdm_core::ops::project::create_project(&mut store, "test", "Test Project").unwrap();
        for slug in ["alpha", "beta"] {
            seed_roadmap(
                &mut store,
                SeedRoadmap {
                    project: "test",
                    slug,
                    title: slug,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        for (n, slug) in [(1, "one"), (2, "two")] {
            seed_phase(
                &mut store,
                SeedPhase {
                    project: "test",
                    roadmap: "alpha",
                    slug,
                    title: slug,
                    number: Some(n),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        seed_task(&mut store, "fix-bug", "Fix bug");
        store
    }

    fn record(store: &mut MemoryStore, target: RunTarget, now: Timestamp) -> String {
        create_run(
            &mut StoreItems::new(store, crate::test_kinds()),
            CreateRun {
                project: "test",
                driver: RunDriver::Autopilot,
                target,
                session_uuid: None,
                args: None,
                now,
            },
        )
        .unwrap()
        .frontmatter
        .id
    }

    fn alpha() -> RunTarget {
        RunTarget::Roadmap("alpha".to_string())
    }

    // -- ids --

    #[test]
    fn next_available_run_id_returns_first_free_candidate() {
        let mut store = setup_store();
        let taken = record(&mut store, alpha(), t(30, 0));
        let mut calls = 0;
        let id = next_available_run_id(&store, "test", || {
            calls += 1;
            if calls == 1 {
                taken.clone()
            } else {
                "free".to_string()
            }
        })
        .unwrap();
        assert_eq!(id, "free");
        assert_eq!(calls, 2);
    }

    #[test]
    fn next_available_run_id_exhausted_after_repeated_collisions() {
        let mut store = setup_store();
        let stuck = record(&mut store, alpha(), t(30, 0));
        let mut calls = 0;
        let result = next_available_run_id(&store, "test", || {
            calls += 1;
            stuck.clone()
        });
        assert!(matches!(result, Err(Error::RunIdExhausted)));
        assert_eq!(calls, MAX_ID_ATTEMPTS);
    }

    #[test]
    fn create_run_twice_at_the_same_instant_yields_distinct_ids() {
        let mut store = setup_store();
        let a = record(&mut store, alpha(), t(30, 0));
        let b = record(&mut store, alpha(), t(30, 0));
        assert_ne!(a, b);
        assert!(a.starts_with("2026-09-24-1530-"), "{a}");
    }

    // -- create / get / list --

    #[test]
    fn create_run_records_an_open_run() {
        let mut store = setup_store();
        let doc = create_run(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            CreateRun {
                project: "test",
                driver: RunDriver::DispatchPhase,
                target: RunTarget::Task("fix-bug".to_string()),
                session_uuid: Some("sess-1"),
                args: Some("task/fix-bug"),
                now: t(30, 0),
            },
        )
        .unwrap();
        let fm = &doc.frontmatter;
        assert_eq!(fm.status, RunStatus::Open);
        assert_eq!(fm.started, t(30, 0));
        assert_eq!(fm.session_uuid.as_deref(), Some("sess-1"));
        assert_eq!(fm.args.as_deref(), Some("task/fix-bug"));
        assert!(fm.units.is_empty());
        assert_eq!(get_run(&store, "test", &fm.id).unwrap(), doc);
    }

    #[test]
    fn create_run_treats_empty_session_and_args_as_absent() {
        let mut store = setup_store();
        let doc = create_run(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            CreateRun {
                project: "test",
                driver: RunDriver::Autopilot,
                target: alpha(),
                session_uuid: Some(""),
                args: Some(""),
                now: t(30, 0),
            },
        )
        .unwrap();
        assert_eq!(doc.frontmatter.session_uuid, None);
        assert_eq!(doc.frontmatter.args, None);
    }

    #[test]
    fn create_run_rejects_missing_project_and_targets() {
        let mut store = setup_store();
        let mut req = |project: &'static str, target: RunTarget| {
            create_run(
                &mut StoreItems::new(&mut store, crate::test_kinds()),
                CreateRun {
                    project,
                    driver: RunDriver::Autopilot,
                    target,
                    session_uuid: None,
                    args: None,
                    now: t(30, 0),
                },
            )
        };
        assert!(matches!(
            req("nope", alpha()),
            Err(Error::Core(CoreError::ProjectNotFound(_)))
        ));
        assert!(matches!(
            req("test", RunTarget::Roadmap("ghost".to_string())),
            Err(Error::RoadmapNotFound(_))
        ));
        assert!(matches!(
            req("test", RunTarget::Task("ghost".to_string())),
            Err(Error::TaskNotFound(_))
        ));
    }

    #[test]
    fn list_runs_is_sorted_and_filterable_without_the_target_existing() {
        let mut store = setup_store();
        let late = record(&mut store, alpha(), t(45, 0));
        let early = record(&mut store, RunTarget::Roadmap("beta".to_string()), t(10, 0));
        let task = record(&mut store, RunTarget::Task("fix-bug".to_string()), t(20, 0));

        let all = list_runs(&store, "test").unwrap();
        let ids: Vec<&str> = all.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec![early.as_str(), task.as_str(), late.as_str()]);

        delete_roadmap(&mut store, "test", "alpha");
        let alpha_runs = filter_runs(
            list_runs(&store, "test").unwrap(),
            &RunFilter {
                roadmap: Some("alpha".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(alpha_runs.len(), 1);
        assert_eq!(alpha_runs[0].0, late);
        let task_runs = filter_runs(
            list_runs(&store, "test").unwrap(),
            &RunFilter {
                task: Some("fix-bug".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(task_runs.len(), 1);
        assert_eq!(task_runs[0].0, task);
    }

    #[test]
    fn list_runs_missing_dir_is_empty_and_unknown_project_errors() {
        let store = setup_store();
        assert!(list_runs(&store, "test").unwrap().is_empty());
        assert!(matches!(
            list_runs(&store, "nope"),
            Err(Error::Core(CoreError::ProjectNotFound(_)))
        ));
    }

    #[test]
    fn get_run_survives_its_roadmap_being_deleted() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        delete_roadmap(&mut store, "test", "alpha");
        let doc = get_run(&store, "test", &id).unwrap();
        assert_eq!(doc.frontmatter.target, alpha());
        assert!(matches!(
            get_run(&store, "test", "missing"),
            Err(Error::RunNotFound(_))
        ));
    }

    #[test]
    fn a_path_escaping_run_id_is_not_found_rather_than_a_panic() {
        let mut store = setup_store();
        for bad in ["../x", "./x", "a/../b", "..", ".", "", "a\\b", "x/y"] {
            assert!(
                matches!(get_run(&store, "test", bad), Err(Error::RunNotFound(ref id)) if id == bad),
                "get_run {bad:?}"
            );
            assert!(
                matches!(
                    start_unit(
                        &mut StoreItems::new(&mut store, crate::test_kinds()),
                        "test",
                        bad,
                        "1",
                        t(31, 0)
                    ),
                    Err(Error::RunNotFound(_))
                ),
                "start_unit {bad:?}"
            );
            assert!(
                matches!(
                    end_unit(&mut store, "test", bad, "reviewed", t(31, 0)),
                    Err(Error::RunNotFound(_))
                ),
                "end_unit {bad:?}"
            );
            assert!(
                matches!(
                    close_run(&mut store, "test", bad, RunEnd::Closed, "done", t(31, 0)),
                    Err(Error::RunNotFound(_))
                ),
                "close_run {bad:?}"
            );
        }
        let id = record(&mut store, alpha(), t(30, 0));
        let doc = get_run(&store, "test", &id).unwrap();
        assert!(matches!(
            write_run(&mut store, "test", "../x", &doc),
            Err(Error::RunNotFound(_))
        ));
    }

    #[test]
    fn a_path_escaping_unit_is_not_found_rather_than_a_panic() {
        let mut store = setup_store();
        let roadmap_run = record(&mut store, alpha(), t(30, 0));
        let task_run = record(&mut store, RunTarget::Task("fix-bug".to_string()), t(30, 0));
        for bad in ["../x", "./x", "a/../b", "..", ".", "", "a\\b", "x/y"] {
            assert!(
                matches!(
                    start_unit(&mut StoreItems::new(&mut store, crate::test_kinds()), "test", &roadmap_run, bad, t(31, 0)),
                    Err(Error::PhaseNotFound(ref u)) if u == bad
                ),
                "roadmap run {bad:?}"
            );
            assert!(
                matches!(
                    start_unit(&mut StoreItems::new(&mut store, crate::test_kinds()), "test", &task_run, bad, t(31, 0)),
                    Err(Error::RunUnitMismatch { ref unit, .. }) if unit == bad
                ),
                "task run {bad:?}"
            );
        }
        for id in [&roadmap_run, &task_run] {
            assert!(
                get_run(&store, "test", id)
                    .unwrap()
                    .frontmatter
                    .units
                    .is_empty()
            );
        }
    }

    // -- units --

    #[test]
    fn start_and_end_unit_record_one_complete_entry() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        let started = start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        let unit = &started.frontmatter.units[0];
        assert_eq!(unit.unit, "phase-1-one");
        assert_eq!(unit.attempt, 1);
        assert!(!unit.is_complete());

        let ended = end_unit(&mut store, "test", &id, "reviewed", t(40, 0)).unwrap();
        let unit = &ended.frontmatter.units[0];
        assert_eq!(unit.started, t(31, 0));
        assert_eq!(unit.ended, Some(t(40, 0)));
        assert_eq!(unit.outcome.as_deref(), Some("reviewed"));
        assert_eq!(get_run(&store, "test", &id).unwrap(), ended);
    }

    #[test]
    fn attempt_ordinal_counts_per_unit() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        for (unit, min) in [("1", 31), ("phase-2-two", 33), ("phase-1-one", 35)] {
            start_unit(
                &mut StoreItems::new(&mut store, crate::test_kinds()),
                "test",
                &id,
                unit,
                t(min, 0),
            )
            .unwrap();
            end_unit(&mut store, "test", &id, "rework", t(min + 1, 0)).unwrap();
        }
        let units = get_run(&store, "test", &id).unwrap().frontmatter.units;
        let got: Vec<(&str, u32)> = units.iter().map(|u| (u.unit.as_str(), u.attempt)).collect();
        assert_eq!(
            got,
            vec![("phase-1-one", 1), ("phase-2-two", 1), ("phase-1-one", 2)]
        );
    }

    #[test]
    fn start_unit_refuses_while_another_unit_is_open() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        let err = start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "2",
            t(32, 0),
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::RunUnitAlreadyOpen { unit, attempt: 1, .. } if unit == "phase-1-one"),
            "{err:?}"
        );
    }

    #[test]
    fn start_unit_rejects_an_unknown_phase() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        for bad in ["9", "phase-9-typo"] {
            assert!(matches!(
                start_unit(
                    &mut StoreItems::new(&mut store, crate::test_kinds()),
                    "test",
                    &id,
                    bad,
                    t(31, 0)
                ),
                Err(Error::PhaseNotFound(_))
            ));
        }
    }

    #[test]
    fn a_phase_number_on_a_deleted_roadmap_is_the_roadmap_not_found() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        delete_roadmap(&mut store, "test", "alpha");
        assert!(matches!(
            start_unit(&mut StoreItems::new(&mut store, crate::test_kinds()), "test", &id, "1", t(31, 0)),
            Err(Error::RoadmapNotFound(ref slug)) if slug == "alpha"
        ));
        assert!(matches!(
            start_unit(&mut StoreItems::new(&mut store, crate::test_kinds()), "test", &id, "phase-1-one", t(31, 0)),
            Err(Error::PhaseNotFound(ref unit)) if unit == "phase-1-one"
        ));
    }

    #[test]
    fn task_run_units_must_name_the_task() {
        let mut store = setup_store();
        let id = record(&mut store, RunTarget::Task("fix-bug".to_string()), t(30, 0));
        let err = start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "other",
            t(31, 0),
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::RunUnitMismatch { expected, .. } if expected == "fix-bug"),
            "{err:?}"
        );
        let doc = start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "fix-bug",
            t(31, 0),
        )
        .unwrap();
        assert_eq!(doc.frontmatter.units[0].unit, "fix-bug");
    }

    #[test]
    fn end_unit_needs_an_open_unit_and_a_non_empty_outcome() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        assert!(matches!(
            end_unit(&mut store, "test", &id, "reviewed", t(31, 0)),
            Err(Error::RunNoOpenUnit(_))
        ));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        assert!(matches!(
            end_unit(&mut store, "test", &id, "  ", t(32, 0)),
            Err(Error::RunOutcomeEmpty)
        ));
    }

    // -- close --

    #[test]
    fn close_run_stamps_end_reason_and_status() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        let doc = close_run(&mut store, "test", &id, RunEnd::Closed, "done", t(50, 0)).unwrap();
        assert_eq!(doc.frontmatter.status, RunStatus::Closed);
        assert_eq!(doc.frontmatter.ended, Some(t(50, 0)));
        assert_eq!(doc.frontmatter.stop_reason.as_deref(), Some("done"));
        assert!(doc.frontmatter.is_complete());

        let other = record(&mut store, alpha(), t(30, 0));
        let doc = close_run(
            &mut store,
            "test",
            &other,
            RunEnd::Abandoned,
            "interrupted",
            t(51, 0),
        )
        .unwrap();
        assert_eq!(doc.frontmatter.status, RunStatus::Abandoned);
    }

    #[test]
    fn close_run_keeps_unknown_frontmatter() {
        // Top-level keys no frontmatter type declares, as another tool might
        // write them.
        const BLOCK: &str = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";
        // Where the frontmatter ends: the start of the line of its closing `---`.
        let frontmatter_end = |content: &str| content[3..].find("\n---\n").unwrap() + 4;

        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        let path = run_path("test", &id);
        let content = store.read(&path).unwrap();
        let end = frontmatter_end(&content);
        let with_block = format!("{}{BLOCK}{}", &content[..end], &content[end..]);
        store.write(&path, with_block).unwrap();

        close_run(&mut store, "test", &id, RunEnd::Closed, "done", t(50, 0)).unwrap();

        let content = store.read(&path).unwrap();
        let frontmatter = content[4..frontmatter_end(&content)].to_string();
        assert!(frontmatter.contains("status: closed\n"), "{frontmatter}");
        assert!(frontmatter.contains("stop_reason: done\n"), "{frontmatter}");
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    }

    #[test]
    fn close_run_rejects_an_empty_stop_reason() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        for end in [RunEnd::Closed, RunEnd::Abandoned] {
            for bad in ["", "   ", "\t\n"] {
                assert!(
                    matches!(
                        close_run(&mut store, "test", &id, end, bad, t(50, 0)),
                        Err(Error::RunStopReasonEmpty)
                    ),
                    "{end:?} {bad:?}"
                );
            }
        }
        let doc = get_run(&store, "test", &id).unwrap();
        assert_eq!(doc.frontmatter.status, RunStatus::Open);
        assert_eq!(doc.frontmatter.stop_reason, None);
        assert_eq!(doc.frontmatter.ended, None);
    }

    #[test]
    fn a_terminal_run_refuses_further_writes() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        close_run(&mut store, "test", &id, RunEnd::Closed, "done", t(50, 0)).unwrap();
        let not_open = |r: Result<Document<Run>>| {
            matches!(
                r,
                Err(Error::RunNotOpen {
                    status: RunStatus::Closed,
                    ..
                })
            )
        };
        assert!(not_open(close_run(
            &mut store,
            "test",
            &id,
            RunEnd::Abandoned,
            "again",
            t(51, 0)
        )));
        assert!(not_open(start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(52, 0)
        )));
        assert!(not_open(end_unit(&mut store, "test", &id, "x", t(53, 0))));
    }

    #[test]
    fn close_with_an_open_unit_leaves_that_unit_incomplete() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        let doc = close_run(
            &mut store,
            "test",
            &id,
            RunEnd::Abandoned,
            "killed",
            t(40, 0),
        )
        .unwrap();
        assert_eq!(doc.frontmatter.status, RunStatus::Abandoned);
        assert!(!doc.frontmatter.units[0].is_complete());
        assert_eq!(doc.frontmatter.units[0].outcome, None);
    }

    // -- round entries --

    fn round_req<'a>(
        id: &'a str,
        step: &'a str,
        model: &'a str,
        round: u32,
        provider: Option<&'a str>,
    ) -> RecordRound<'a> {
        RecordRound {
            project: "test",
            run_id: id,
            step,
            model,
            effort: Effort::Medium,
            round,
            provider,
        }
    }

    #[test]
    fn record_round_appends_entries_to_the_open_unit_in_order() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        end_unit(&mut store, "test", &id, "rework", t(32, 0)).unwrap();
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(33, 0),
        )
        .unwrap();
        record_round(&mut store, round_req(&id, "implement", "opus", 0, None)).unwrap();
        record_round(
            &mut store,
            round_req(&id, "implement-rework", "fable", 1, Some("anthropic")),
        )
        .unwrap();
        let doc = get_run(&store, "test", &id).unwrap();
        let units = &doc.frontmatter.units;
        assert!(units[0].rounds.is_empty(), "the closed unit is untouched");
        assert_eq!(
            units[1].rounds,
            vec![
                RunRound {
                    step: "implement".to_string(),
                    model: "opus".to_string(),
                    effort: Effort::Medium,
                    round: 0,
                    provider: None,
                },
                RunRound {
                    step: "implement-rework".to_string(),
                    model: "fable".to_string(),
                    effort: Effort::Medium,
                    round: 1,
                    provider: Some("anthropic".to_string()),
                },
            ]
        );
    }

    #[test]
    fn record_round_refuses_a_run_with_no_open_unit() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        assert!(matches!(
            record_round(&mut store, round_req(&id, "implement", "opus", 0, None)),
            Err(Error::RunNoOpenUnit(_))
        ));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        end_unit(&mut store, "test", &id, "reviewed", t(32, 0)).unwrap();
        assert!(matches!(
            record_round(&mut store, round_req(&id, "implement", "opus", 0, None)),
            Err(Error::RunNoOpenUnit(_))
        ));
    }

    #[test]
    fn record_round_refuses_a_closed_run() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        close_run(&mut store, "test", &id, RunEnd::Closed, "done", t(40, 0)).unwrap();
        assert!(matches!(
            record_round(&mut store, round_req(&id, "implement", "opus", 0, None)),
            Err(Error::RunNotOpen {
                status: RunStatus::Closed,
                ..
            })
        ));
    }

    #[test]
    fn record_round_refuses_an_empty_model() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        for model in ["", "   "] {
            assert!(matches!(
                record_round(&mut store, round_req(&id, "implement", model, 0, None)),
                Err(Error::RunRoundModelEmpty)
            ));
        }
        let doc = get_run(&store, "test", &id).unwrap();
        assert!(doc.frontmatter.units[0].rounds.is_empty());
    }

    #[test]
    fn record_round_treats_an_empty_provider_as_absent() {
        let mut store = setup_store();
        let id = record(&mut store, alpha(), t(30, 0));
        start_unit(
            &mut StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            "1",
            t(31, 0),
        )
        .unwrap();
        for provider in ["", "  "] {
            record_round(
                &mut store,
                round_req(&id, "implement", "opus", 0, Some(provider)),
            )
            .unwrap();
        }
        let doc = get_run(&store, "test", &id).unwrap();
        assert!(
            doc.frontmatter.units[0]
                .rounds
                .iter()
                .all(|r| r.provider.is_none())
        );
    }

    // -- run-file I/O --

    /// An RFC 3339 instant.
    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn write_and_load_run_round_trip() {
        let mut store = MemoryStore::new();
        let id = "2026-09-24-1530-a1b2";
        let doc = Document {
            frontmatter: Run {
                id: id.to_string(),
                project: "test".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("alpha".to_string()),
                session_uuid: Some("0f3c9a1e-1111-4222-8333-444455556666".to_string()),
                session_uuids: vec![],
                args: Some("alpha --max 3".to_string()),
                status: RunStatus::Closed,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: Some(at("2026-09-24T16:40:00.001Z")),
                stop_reason: Some("all phases reviewed".to_string()),
                units: vec![
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:31:00.000Z"),
                        ended: Some(at("2026-09-24T15:58:10.250Z")),
                        outcome: Some("reviewed".to_string()),
                        rounds: vec![],
                    },
                    RunUnit {
                        unit: "phase-2-two".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:59:00.000Z"),
                        ended: None,
                        outcome: None,
                        rounds: vec![],
                    },
                ],
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        write_run(&mut store, "test", id, &doc).unwrap();
        assert!(store.exists(&run_path("test", id)));
        let loaded = load_run(&store, "test", id).unwrap();
        assert_eq!(loaded.frontmatter, doc.frontmatter);
        assert_eq!(loaded.body, "");
    }

    #[test]
    fn minimal_run_round_trips_without_absent_keys() {
        let mut store = MemoryStore::new();
        let id = "2026-09-24-1530-ffff";
        let doc = Document {
            frontmatter: Run {
                id: id.to_string(),
                project: "test".to_string(),
                driver: RunDriver::DispatchPhase,
                target: RunTarget::Task("fix-bug".to_string()),
                session_uuid: None,
                session_uuids: vec![],
                args: None,
                status: RunStatus::Open,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: None,
                stop_reason: None,
                units: vec![],
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        write_run(&mut store, "test", id, &doc).unwrap();
        let raw = store.read(&run_path("test", id)).unwrap();
        for absent in ["session_uuid", "args", "ended", "stop_reason", "roadmap"] {
            assert!(!raw.contains(absent), "{absent} must not be emitted: {raw}");
        }
        let loaded = load_run(&store, "test", id).unwrap();
        assert_eq!(loaded.frontmatter, doc.frontmatter);
    }

    #[test]
    fn load_run_not_found() {
        let store = MemoryStore::new();
        assert!(matches!(
            load_run(&store, "test", "nonexistent"),
            Err(Error::RunNotFound(_))
        ));
    }

    #[test]
    fn a_path_escaping_id_is_not_found_and_never_reaches_the_path_builder() {
        let store = MemoryStore::new();
        for bad in ["", ".", "..", "../x", "a/b", "a\\b"] {
            assert!(
                matches!(load_run(&store, "test", bad), Err(Error::RunNotFound(ref id)) if id == bad),
                "{bad:?}"
            );
        }
    }

    const PREVIOUS_RUN: &str = "\
---
id: 2026-09-24-1530-a1b2
project: rdm
driver: autopilot
roadmap: alpha
session_uuid: 0f3c9a1e-1111-4222-8333-444455556666
args: alpha --max 3
status: closed
started: 2026-09-24T15:30:12.345Z
ended: 2026-09-24T16:40:00.001Z
stop_reason: 'blocked: phase-2-two'
units:
- unit: phase-1-one
  attempt: 1
  started: 2026-09-24T15:31:00Z
  ended: 2026-09-24T15:58:10.250Z
  outcome: reviewed
- unit: phase-2-two
  attempt: 2
  started: 2026-09-24T15:59:00Z
  outcome: 'blocked: needs a decision'
---
";

    const PREVIOUS_RUN_WITHOUT_UNITS: &str = "\
---
id: 2026-09-24-1530-ffff
project: rdm
driver: dispatch-phase
task: fix-login
args: ''
status: open
started: 2026-09-24T15:30:12.345Z
units: []
---
";

    /// What [`PREVIOUS_RUN`] holds.
    fn previous_run() -> Document<Run> {
        Document {
            frontmatter: Run {
                id: "2026-09-24-1530-a1b2".to_string(),
                project: "rdm".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("alpha".to_string()),
                session_uuid: Some("0f3c9a1e-1111-4222-8333-444455556666".to_string()),
                session_uuids: vec![],
                args: Some("alpha --max 3".to_string()),
                status: RunStatus::Closed,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: Some(at("2026-09-24T16:40:00.001Z")),
                stop_reason: Some("blocked: phase-2-two".to_string()),
                units: vec![
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:31:00Z"),
                        ended: Some(at("2026-09-24T15:58:10.250Z")),
                        outcome: Some("reviewed".to_string()),
                        rounds: vec![],
                    },
                    RunUnit {
                        unit: "phase-2-two".to_string(),
                        attempt: 2,
                        started: at("2026-09-24T15:59:00Z"),
                        ended: None,
                        outcome: Some("blocked: needs a decision".to_string()),
                        rounds: vec![],
                    },
                ],
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_RUN_WITHOUT_UNITS`] holds.
    fn previous_run_without_units() -> Document<Run> {
        Document {
            frontmatter: Run {
                id: "2026-09-24-1530-ffff".to_string(),
                project: "rdm".to_string(),
                driver: RunDriver::DispatchPhase,
                target: RunTarget::Task("fix-login".to_string()),
                session_uuid: None,
                session_uuids: vec![],
                args: Some(String::new()),
                status: RunStatus::Open,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: None,
                stop_reason: None,
                units: vec![],
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// Stores `file`, a file the previous writer wrote, at `path` and
    /// asserts that it is read to `expected`, that writing what was read
    /// and reading it again gives the same document, and that writing that
    /// a second time leaves the stored bytes as the first write left them.
    /// Both run files hold single quotes, which the writer in use now puts
    /// in double quotes, so neither is written back as it was: the first
    /// write reformats it, and only the first.
    fn assert_previous_file_keeps_its_document<T>(
        path: &RelPath,
        file: &str,
        expected: &Document<T>,
        load: impl Fn(&MemoryStore) -> Result<Document<T>>,
        write: impl Fn(&mut MemoryStore, &Document<T>) -> Result<()>,
    ) where
        T: PartialEq + std::fmt::Debug,
    {
        let mut store = MemoryStore::new();
        store.write(path, file.to_string()).unwrap();

        let loaded = load(&store).unwrap();
        assert_eq!(&loaded, expected, "{path}: as the previous writer left it");

        write(&mut store, &loaded).unwrap();
        let first = store.read(path).unwrap();
        let reloaded = load(&store).unwrap();
        assert_eq!(&reloaded, expected, "{path}: once rewritten\n{first}");
        assert_ne!(first, file, "{path}: rewritten as it was");

        write(&mut store, &reloaded).unwrap();
        let second = store.read(path).unwrap();
        assert_eq!(second, first, "{path}: written a second time");
    }

    #[test]
    fn a_run_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        assert_previous_file_keeps_its_document(
            &run_path("rdm", "2026-09-24-1530-a1b2"),
            PREVIOUS_RUN,
            &previous_run(),
            |store| load_run(store, "rdm", "2026-09-24-1530-a1b2"),
            |store, doc| write_run(store, "rdm", "2026-09-24-1530-a1b2", doc),
        );
        assert_previous_file_keeps_its_document(
            &run_path("rdm", "2026-09-24-1530-ffff"),
            PREVIOUS_RUN_WITHOUT_UNITS,
            &previous_run_without_units(),
            |store| load_run(store, "rdm", "2026-09-24-1530-ffff"),
            |store, doc| write_run(store, "rdm", "2026-09-24-1530-ffff", doc),
        );
    }

    #[test]
    fn listing_skips_what_is_not_a_run_and_sorts_by_id() {
        const RUN_TEXT: &str = "---\nid: r1\nproject: test\ndriver: autopilot\nroadmap: alpha\nstatus: open\nstarted: 2026-09-24T15:30:12.345Z\nunits: []\n---\n";
        let mut store = setup_store();
        let put = |store: &mut MemoryStore, path: &str, text: &str| {
            store
                .write(&RelPath::new(path).unwrap(), text.to_string())
                .unwrap();
        };
        // Ids sort byte-wise, so `foo` comes before `foo-bar` (whose file
        // name sorts first) and `B` before `a`.
        for id in ["foo-bar", "foo", "a", "B"] {
            put(&mut store, &format!("projects/test/runs/{id}.md"), RUN_TEXT);
        }
        put(&mut store, "projects/test/runs/notes.txt", "not a document");
        put(&mut store, "projects/test/runs/sub/nested.md", RUN_TEXT);
        let listed: Vec<String> = list_runs(&store, "test")
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(listed, ["B", "a", "foo", "foo-bar"]);
    }
}
