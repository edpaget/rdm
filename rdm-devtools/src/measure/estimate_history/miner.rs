//! `rdm-measure mine-estimate-corpus`: mine every finished phase and task of
//! one or more projects into corpus records, reading plan data only through
//! rdm-core.
//!
//! The dispatch point of an item is the first revision in its history whose
//! status leaves `not-started` (phases) or `open` (tasks). The pre-dispatch
//! body comes from the nearest parsed revision before it; the recorded
//! difficulty is the one the item carried at the dispatch revision (an
//! estimate written in the same commit as the start still counts). An item
//! whose dispatch revision is already `reviewed` or `done` is excluded as
//! `collapsed-dispatch`: its in-flight transitions were never committed, so
//! its bounces and parks cannot be observed. Items that cannot be placed
//! honestly are dropped into a counted `excluded`
//! bucket with a reason rather than guessed.

use std::collections::{BTreeMap, BTreeSet};

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::ops;
use rdm_ext_plans::io::PlansByItem;
use rdm_ext_plans::model::Plan;
use rdm_ext_roadmaps::model::{Phase, PhaseStatus};
use rdm_ext_runs::model::{Run, RunUnit};
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_kernel::Timestamp;
use rdm_kernel::store::VersionedStore;
use rdm_transcript::transcript::TranscriptSource;
use serde::{Deserialize, Serialize};

use super::corpus::{CorpusItem, ImplementationStart, Outcome, PlanAbsent, split_of};
use super::dispatch_index::{DispatchRecord, UnitKey, round_profile, unit_key};
use super::outcome::{
    ItemReviews, PlanRevision, Snapshot, approved_plan, implementation_start, plan_rounds,
    plan_snapshot, review_outcome, run_outcome, stage_outcomes, status_transitions, units_of,
};
use super::score::burden;
use crate::measure::refuter_agreement::dispatch::run_pool;

/// The `instrument` value of the mining summary.
pub const INSTRUMENT: &str = "rdm-measure mine-estimate-corpus";

/// The built-in end of the `pre-tier` era: the committer date of source commit 39045060
/// ("feat: add phase difficulty & model-tier metadata"; authored
/// 2026-06-19, committed 2026-06-22).
pub const TIER_ERA_START: &str = "2026-06-22T20:36:22-05:00";

/// The built-in end of the `tier` era: the committer date of source commit 657110cc
/// ("feat(core): resolve model tiers to per-host model + effort profiles").
pub const EFFORT_ERA_START: &str = "2026-09-23T23:23:28-05:00";

/// What to leave out of the corpus, and why.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Exclusion {
    /// Every item dispatched in a window of time.
    Window(ExclusionWindow),
    /// One item.
    Item(ExcludedItem),
}

impl Exclusion {
    /// Whether it leaves out item `id` of `project`, dispatched at `at`.
    fn covers(&self, project: &str, id: &str, at: Timestamp) -> bool {
        match self {
            Self::Window(w) => at >= w.from && at < w.to,
            Self::Item(x) => x.project == project && x.item == id,
        }
    }

    /// The bucket the items it leaves out are counted in.
    fn bucket(&self) -> &'static str {
        match self {
            Self::Window(_) => "exclusion-window",
            Self::Item(_) => "excluded-item",
        }
    }
}

/// One item to leave out of the corpus whole.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExcludedItem {
    /// The item's project.
    pub project: String,
    /// The item id, as in a corpus record.
    pub item: String,
    /// Why its record is not wanted.
    pub reason: String,
}

/// A window of known review-pipeline bugs: items dispatched inside it are
/// excluded, because their outcomes measure the bug, not the item.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExclusionWindow {
    /// Start (inclusive, RFC 3339).
    pub from: Timestamp,
    /// End (exclusive, RFC 3339).
    pub to: Timestamp,
    /// Why outcomes inside it are unreliable.
    pub reason: String,
    /// Where the bug is recorded (an rdm item reference).
    pub citation: String,
}

/// Parses `--exclude-window <from>..<to>` (RFC 3339 instants).
///
/// # Errors
///
/// When the value is not two RFC 3339 instants joined by `..`, or `to` is
/// not after `from`.
pub fn parse_window_flag(raw: &str) -> Result<ExclusionWindow, String> {
    let (from, to) = raw
        .split_once("..")
        .ok_or_else(|| format!("--exclude-window {raw:?} is not <from>..<to>"))?;
    let parse = |s: &str| {
        s.parse::<Timestamp>()
            .map_err(|e| format!("--exclude-window {raw:?}: {e}"))
    };
    let (from, to) = (parse(from)?, parse(to)?);
    if to <= from {
        return Err(format!(
            "--exclude-window {raw:?}: the end is not after the start"
        ));
    }
    Ok(ExclusionWindow {
        from,
        to,
        reason: "--exclude-window".to_owned(),
        citation: String::new(),
    })
}

/// Reads an exclusions JSON file (an array of [`Exclusion`]).
///
/// # Errors
///
/// When the file cannot be read or parsed.
pub fn load_exclusions(path: &std::path::Path) -> Result<Vec<Exclusion>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read exclusions {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| {
        format!(
            "exclusions {} is not an exclusion list: {e}",
            path.display()
        )
    })
}

/// Where one era ends and the next begins. The built-in boundaries
/// ([`Default`]) are when rdm's own source changed, so a plan repo whose
/// users upgraded later needs its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EraBounds {
    tier: Timestamp,
    effort: Timestamp,
}

impl EraBounds {
    /// The `tier` era beginning at `tier` and the `effort` era at `effort`,
    /// each at its built-in start when `None`.
    ///
    /// # Errors
    ///
    /// When the `tier` era does not begin before the `effort` era.
    pub fn new(tier: Option<Timestamp>, effort: Option<Timestamp>) -> Result<Self, String> {
        let built_in = Self::default();
        let tier = tier.unwrap_or(built_in.tier);
        let effort = effort.unwrap_or(built_in.effort);
        if tier < effort {
            Ok(Self { tier, effort })
        } else {
            Err(format!(
                "the tier era must start before the effort era, but {tier} is not before {effort}"
            ))
        }
    }
}

impl Default for EraBounds {
    fn default() -> Self {
        let bound = |s: &str| {
            s.parse::<Timestamp>()
                .expect("era boundary constants are RFC 3339")
        };
        Self {
            tier: bound(TIER_ERA_START),
            effort: bound(EFFORT_ERA_START),
        }
    }
}

/// The era an instant falls in.
#[must_use]
pub fn era_of(at: Timestamp, bounds: &EraBounds) -> &'static str {
    // docs/estimator-history-eval.md#eras: a boundary instant belongs to the
    // era it begins.
    if at < bounds.tier {
        "pre-tier"
    } else if at < bounds.effort {
        "tier"
    } else {
        "effort"
    }
}

/// A roadmap's phases, by stem.
type PhaseList = Vec<(String, Document<rdm_ext_roadmaps::model::Phase>)>;

/// Mining options.
pub struct MineOptions<'a> {
    /// The projects to mine. One named twice is mined once.
    pub projects: Vec<String>,
    /// The items to leave out, by dispatch window or by name.
    pub exclusions: Vec<Exclusion>,
    /// The era boundaries.
    pub eras: EraBounds,
    /// The dispatch index: what it says of a unit is preferred to the join
    /// below. It may name other projects.
    pub index: Vec<DispatchRecord>,
    /// When set, join the units the index lacks to transcripts by time window
    /// for their token counts. Units of task runs are not covered.
    pub tokens: Option<&'a dyn TranscriptSource>,
    /// How many histories are read at once. It changes no result.
    pub concurrency: usize,
}

/// An item left out of the corpus, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Excluded {
    /// The item's project.
    pub project: String,
    /// The item id.
    pub id: String,
    /// The bucket.
    pub reason: String,
}

/// The mined corpus and what was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MineResult {
    /// The projects mined, whether or not they had a finished item.
    pub projects: BTreeSet<String>,
    /// Corpus records, by project and id.
    pub items: Vec<CorpusItem>,
    /// Excluded items, by project and id.
    pub excluded: Vec<Excluded>,
    /// The exclusions that matched nothing, by their position in
    /// [`MineOptions::exclusions`] from 1: a window in which no item that
    /// could be mined was dispatched, or an item none of the projects has.
    pub unmatched_exclusions: Vec<usize>,
}

/// The JSON summary printed after mining: counts only, so that it can be
/// shown for a project whose item names must not be.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MineSummary {
    /// Always [`INSTRUMENT`].
    pub instrument: &'static str,
    /// The exclusions that matched nothing.
    pub unmatched_exclusions: UnmatchedExclusions,
    /// The counts of each project mined.
    pub projects: BTreeMap<String, ProjectSummary>,
}

/// The exclusions that matched nothing. An entry is told by its position,
/// because the item it holds must not be named.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmatchedExclusions {
    /// How many there are.
    pub count: usize,
    /// [`MineResult::unmatched_exclusions`].
    pub positions: Vec<usize>,
}

/// The counts of one mined project.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    /// The mined items of each era that has any.
    pub eras: BTreeMap<String, EraSummary>,
    /// Mined items per split.
    pub by_split: BTreeMap<String, usize>,
    /// Mined items per source of their implementation's start, `unknown`
    /// included.
    pub implementation_start: BTreeMap<String, usize>,
    /// Mined items whose approved plan is `recorded`, and the others per
    /// reason.
    pub plans: BTreeMap<String, usize>,
    /// Mined items whose `planning` and whose `implementation` was observed.
    pub observed: BTreeMap<String, usize>,
    /// Excluded items per reason.
    pub excluded: BTreeMap<String, usize>,
}

/// The name a summary counts a corpus value under: the one it is stored by.
fn stored_name(value: impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => "unknown".to_owned(),
    }
}

/// The counts of one project's items in one era.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EraSummary {
    /// Items mined.
    pub mined: usize,
    /// Of those, the ones with any rework, park or escalation: a burden
    /// above zero.
    pub reworked_or_parked: usize,
    /// Of `mined`, the ones with a token count.
    pub with_tokens: usize,
}

impl MineResult {
    /// The counts summary.
    #[must_use]
    pub fn summary(&self) -> MineSummary {
        let mut projects: BTreeMap<String, ProjectSummary> = self
            .projects
            .iter()
            .map(|p| (p.clone(), ProjectSummary::default()))
            .collect();
        for i in &self.items {
            let project = projects.entry(i.project.clone()).or_default();
            *project.by_split.entry(i.split.clone()).or_default() += 1;
            let start = stored_name(i.implementation_start.map(|s| s.source));
            *project.implementation_start.entry(start).or_default() += 1;
            let plan = i
                .plan_absent
                .map_or_else(|| "recorded".to_owned(), stored_name);
            *project.plans.entry(plan).or_default() += 1;
            for (stage, outcome) in [
                ("planning", i.planning),
                ("implementation", i.implementation),
            ] {
                *project.observed.entry(stage.to_owned()).or_default() +=
                    usize::from(outcome.observed);
            }
            let era = project.eras.entry(i.era.clone()).or_default();
            era.mined += 1;
            era.reworked_or_parked += usize::from(i.burden > 0);
            era.with_tokens += usize::from(i.outcome.tokens.is_some());
        }
        for e in &self.excluded {
            let project = projects.entry(e.project.clone()).or_default();
            *project.excluded.entry(e.reason.clone()).or_default() += 1;
        }
        MineSummary {
            instrument: INSTRUMENT,
            unmatched_exclusions: UnmatchedExclusions {
                count: self.unmatched_exclusions.len(),
                positions: self.unmatched_exclusions.clone(),
            },
            projects,
        }
    }
}

/// One item to mine: its reference, id and final status.
struct Candidate {
    item: ItemRef,
    id: String,
    title: String,
    final_status: String,
}

impl Candidate {
    fn new(item: ItemRef, id: String, title: &str, final_status: &impl ToString) -> Self {
        Self {
            item,
            id,
            title: title.to_owned(),
            final_status: final_status.to_string(),
        }
    }

    /// The status the item had before it was dispatched.
    fn start_status(&self) -> &'static str {
        match self.item {
            ItemRef::Task { .. } => "open",
            _ => "not-started",
        }
    }

    /// The item's reduced history, oldest first.
    fn history(&self, store: &impl VersionedStore, project: &str) -> Result<Vec<Snapshot>, String> {
        let at = self.item.doc_ref();
        let read = match self.item {
            ItemRef::Task { .. } => {
                ops::history::history::<Task>(crate::kinds(), store, project, &at).map(|h| {
                    h.iter()
                        .map(|e| Snapshot::from_entry(e, task_view))
                        .collect()
                })
            }
            _ => ops::history::history::<Phase>(crate::kinds(), store, project, &at).map(|h| {
                h.iter()
                    .map(|e| Snapshot::from_entry(e, phase_view))
                    .collect()
            }),
        };
        read.map_err(|err| format!("reading the history of {}: {err}", self.id))
    }
}

/// Statuses that end the in-flight part of an item's life. When the first
/// revision that leaves the start status already carries one, the start and
/// the finish were committed together: every bounce and park in between is
/// invisible, and the dispatch time is really the completion time.
const TERMINAL_STATUSES: [&str; 2] = ["reviewed", "done"];

/// Places one candidate in its history, or says why it cannot be placed.
fn place(c: &Candidate, snapshots: &[Snapshot]) -> Result<(usize, usize), &'static str> {
    let dispatch = snapshots
        .iter()
        .position(|s| s.status.as_deref().is_some_and(|st| st != c.start_status()))
        .ok_or("never-dispatched")?;
    let pre = snapshots[..dispatch]
        .iter()
        .rposition(|s| s.status.is_some())
        .ok_or(if dispatch == 0 {
            "no-pre-dispatch-revision"
        } else {
            "pre-dispatch-unparseable"
        })?;
    if snapshots[pre]
        .body
        .as_deref()
        .is_none_or(|b| b.trim().is_empty())
    {
        return Err("empty-pre-dispatch-body");
    }
    if snapshots[dispatch]
        .status
        .as_deref()
        .is_some_and(|st| TERMINAL_STATUSES.contains(&st))
    {
        return Err("collapsed-dispatch");
    }
    Ok((pre, dispatch))
}

/// What every record of one project is built from.
struct Context<'a> {
    project: &'a str,
    eras: &'a EraBounds,
    index: &'a BTreeMap<UnitKey, &'a DispatchRecord>,
    /// What the time-window join gives a unit entry.
    joined: BTreeMap<UnitKey, u64>,
    /// The committed texts of the plans the records quote, by slug.
    plan_texts: BTreeMap<&'a str, Vec<PlanRevision>>,
}

impl Context<'_> {
    fn key(&self, (run, unit): &(&Run, &RunUnit)) -> UnitKey {
        unit_key(self.project, &run.id, &unit.unit, unit.attempt)
    }

    fn indexed(&self, unit: &(&Run, &RunUnit)) -> Option<&DispatchRecord> {
        self.index.get(&self.key(unit)).copied()
    }

    /// The input and output tokens of a unit entry.
    fn tokens(&self, unit: &(&Run, &RunUnit)) -> Option<u64> {
        // docs/estimator-history-eval.md#tokens: the index first, then the
        // time-window join, unit by unit.
        self.indexed(unit)
            .map(|r| r.tokens)
            .or_else(|| self.joined.get(&self.key(unit)).copied())
    }
}

/// One candidate placed in its history, with what the records of its project
/// say of it.
struct Placed<'a> {
    candidate: &'a Candidate,
    snapshots: &'a [Snapshot],
    /// The position of the revision before the dispatch, and of the dispatch.
    at: (usize, usize),
    plans: &'a [(String, Document<Plan>)],
    reviews: ItemReviews<'a>,
    /// The item's unit entries, by start.
    units: Vec<(&'a Run, &'a RunUnit)>,
    start: Option<ImplementationStart>,
    /// The plan approved last by then, and when.
    approved: Option<(Timestamp, &'a str)>,
}

fn build(cx: &Context<'_>, p: &Placed<'_>) -> CorpusItem {
    let c = p.candidate;
    let (pre, dispatch) = p.at;
    let d = &p.snapshots[dispatch];
    let transitions = status_transitions(p.snapshots, dispatch);
    let tokens: Vec<u64> = p.units.iter().filter_map(|u| cx.tokens(u)).collect();
    let mut outcome = Outcome {
        review_bounces: transitions.review_bounces,
        parks: len(&transitions.parks),
        tokens: (!tokens.is_empty()).then(|| tokens.iter().sum()),
        ..Outcome::default()
    };
    review_outcome(p.plans, &p.reviews, &mut outcome);
    run_outcome(&p.units, &mut outcome);
    let start = p.start.map(|s| s.at);
    let (planning, implementation) =
        stage_outcomes(&p.reviews, &transitions, &p.units, d.committed_at, start);
    let plan = match (start, p.approved) {
        (Some(at), Some((approved_at, slug))) => {
            let texts = cx.plan_texts.get(slug).map_or(&[][..], Vec::as_slice);
            plan_snapshot(slug, approved_at, texts, at)
        }
        _ if p.plans.is_empty() => Err(PlanAbsent::NoPlan),
        _ => Err(PlanAbsent::NotApproved),
    };
    // A round names what was asked for, and holds for a unit the index lacks.
    let profile =
        |step: &str, of: fn(&DispatchRecord) -> Option<&super::dispatch_index::Profile>| {
            p.units.iter().find_map(|u| {
                round_profile(u.1, step).or_else(|| cx.indexed(u).and_then(of).cloned())
            })
        };
    CorpusItem {
        project: cx.project.to_owned(),
        id: c.id.clone(),
        kind: c.item.kind().to_string(),
        title: c.title.clone(),
        dispatch_sha: d.sha.clone(),
        dispatched_at: format!("{:.0}", d.committed_at),
        era: era_of(d.committed_at, cx.eras).to_owned(),
        split: split_of(&c.id).to_owned(),
        pre_dispatch_body: p.snapshots[pre].body.clone().unwrap_or_default(),
        recorded_difficulty: d.difficulty.clone(),
        final_status: c.final_status.clone(),
        burden: burden(&outcome),
        outcome,
        dispatch_units: len(&p.units),
        dispatch_units_with_tokens: len(&tokens),
        planner: profile("plan", |r| r.planner.as_ref()),
        implementer: profile("implement", |r| r.implementer.as_ref()),
        implementation_start: p.start,
        plan_absent: plan.as_ref().err().copied(),
        plan: plan.ok(),
        plan_rounds: start.map_or_else(Vec::new, |at| plan_rounds(&p.reviews, at)),
        planning,
        implementation,
    }
}

fn len<T>(items: &[T]) -> u32 {
    u32::try_from(items.len()).unwrap_or(u32::MAX)
}

/// The input and output tokens the time-window join gives each unit entry of
/// `roadmap`'s runs that spent any.
fn joined_tokens(
    project: &str,
    roadmap: &str,
    runs: &[Run],
    src: &dyn TranscriptSource,
) -> Vec<(UnitKey, u64)> {
    let report = rdm_ext_runs::cost_report::cost_report(roadmap, runs, src);
    let mut out = Vec::new();
    for run in &report.runs {
        // An incomplete entry, and one whose spend is not in the transcripts,
        // has no usage at all: that is unknown, not zero.
        for unit in run.units.iter().filter(|u| u.usage.requests > 0) {
            out.push((
                unit_key(project, &run.id, &unit.unit, unit.attempt),
                unit.usage.usage.input + unit.usage.usage.output,
            ));
        }
    }
    out
}

/// The committed texts of plan `slug`, oldest first. A revision that does not
/// parse has none.
fn plan_texts(
    store: &impl VersionedStore,
    project: &str,
    slug: &str,
) -> Result<Vec<PlanRevision>, String> {
    let plan = ItemRef::Plan {
        slug: slug.to_owned(),
    };
    let history = ops::history::history::<Plan>(crate::kinds(), store, project, &plan.doc_ref())
        .map_err(|err| format!("reading the history of plan/{slug}: {err}"))?;
    Ok(history
        .iter()
        .filter_map(|e| {
            Some(PlanRevision {
                sha: e.revision().sha.clone(),
                committed_at: e.revision().committed_at,
                body: e.document()?.body.clone(),
            })
        })
        .collect())
}

fn phase_view(p: &rdm_ext_roadmaps::model::Phase) -> (String, Option<String>, String) {
    (
        p.status.to_string(),
        p.difficulty.map(|d| d.to_string()),
        p.title.clone(),
    )
}

fn task_view(t: &rdm_ext_tasks::model::Task) -> (String, Option<String>, String) {
    (t.status.to_string(), None, t.title.clone())
}

/// Mines the corpus.
///
/// Every phase of every roadmap (active and archived) and every task in
/// `done` is a candidate; `wont-fix` items are counted as excluded.
///
/// # Errors
///
/// When a project does not exist, or plan data cannot be read through
/// rdm-core.
pub fn mine(
    store: &(impl VersionedStore + Sync),
    opts: &MineOptions<'_>,
) -> Result<MineResult, String> {
    let mut result = MineResult {
        projects: opts.projects.iter().cloned().collect(),
        items: Vec::new(),
        excluded: Vec::new(),
        unmatched_exclusions: Vec::new(),
    };
    let index: BTreeMap<UnitKey, &DispatchRecord> =
        opts.index.iter().map(|r| (r.key(), r)).collect();
    let mut matched = BTreeSet::new();
    for project in &result.projects {
        let mined = mine_project(store, project, &index, opts)?;
        result.items.extend(mined.items);
        result.excluded.extend(mined.excluded);
        matched.extend(mined.matched);
    }
    result.unmatched_exclusions = (1..=opts.exclusions.len())
        .filter(|position| !matched.contains(position))
        .collect();
    Ok(result)
}

/// What one project gives a [`MineResult`].
struct Mined {
    /// Its corpus records, by id.
    items: Vec<CorpusItem>,
    /// Its excluded items, by id.
    excluded: Vec<Excluded>,
    /// The positions, from 1, of the exclusions that matched one of its
    /// items.
    matched: BTreeSet<usize>,
}

/// Mines one project.
fn mine_project(
    store: &(impl VersionedStore + Sync),
    project: &str,
    index: &BTreeMap<UnitKey, &DispatchRecord>,
    opts: &MineOptions<'_>,
) -> Result<Mined, String> {
    let er = |what: &str| {
        let what = what.to_owned();
        move |err: rdm_ext_roadmaps::Error| format!("{what}: {err}")
    };
    let erv = |what: &str| {
        let what = what.to_owned();
        move |err: rdm_ext_reviews::Error| format!("{what}: {err}")
    };
    let reviews =
        rdm_ext_reviews::io::list_reviews(store, project).map_err(erv("listing reviews"))?;
    let runs: Vec<Run> = rdm_ext_runs::ops::list_runs(store, project)
        .map_err(|err| format!("listing runs: {err}"))?
        .into_iter()
        .map(|(_, d)| d.frontmatter)
        .collect();
    let plans = PlansByItem::read(crate::kinds(), store, project)
        .map_err(|err| format!("listing plans: {err}"))?;

    let mut roadmaps: Vec<(String, PhaseList)> = Vec::new();
    for r in rdm_ext_roadmaps::io::list_roadmaps(store, project).map_err(er("listing roadmaps"))? {
        let slug = r.frontmatter.roadmap.clone();
        let phases = rdm_ext_roadmaps::io::list_phases(store, project, &slug)
            .map_err(er("listing phases"))?;
        roadmaps.push((slug, phases));
    }
    for r in rdm_ext_roadmaps::io::list_archived_roadmaps(store, project)
        .map_err(er("listing archived roadmaps"))?
    {
        let slug = r.frontmatter.roadmap.clone();
        let phases = rdm_ext_roadmaps::io::list_archived_phases(store, project, &slug)
            .map_err(er("listing archived phases"))?;
        roadmaps.push((slug, phases));
    }

    let mut items = Vec::new();
    let mut excluded = Vec::new();
    let exclude = |id: String, reason: &str| Excluded {
        project: project.to_owned(),
        id,
        reason: reason.to_owned(),
    };
    let mut candidates = Vec::new();
    // Every phase and task, whatever its status.
    let mut ids = BTreeSet::new();
    let mut joined = BTreeMap::new();
    for (slug, phases) in &roadmaps {
        // A session is read again for each roadmap that ran in it, so only for
        // one with a unit the index does not hold.
        let lacking = runs
            .iter()
            .filter(|r| r.target.roadmap() == Some(slug) && r.session_uuid.is_some())
            .flat_map(|r| r.units.iter().map(move |u| (r, u)))
            .any(|(r, u)| {
                u.is_complete()
                    && !index.contains_key(&unit_key(project, &r.id, &u.unit, u.attempt))
            });
        if let Some(src) = opts.tokens
            && lacking
        {
            joined.extend(joined_tokens(project, slug, &runs, src));
        }
        for (stem, doc) in phases {
            let id = format!("phase/{slug}/{stem}");
            ids.insert(id.clone());
            match doc.frontmatter.status {
                PhaseStatus::Done => {}
                PhaseStatus::WontFix => {
                    excluded.push(exclude(id, "wont-fix"));
                    continue;
                }
                _ => continue,
            }
            let item = ItemRef::Phase {
                roadmap: slug.clone(),
                stem: stem.clone(),
            };
            candidates.push(Candidate::new(
                item,
                id,
                &doc.frontmatter.title,
                &doc.frontmatter.status,
            ));
        }
    }
    for (slug, doc) in rdm_ext_tasks::io::list_tasks(store, project)
        .map_err(|err| format!("listing tasks: {err}"))?
    {
        let id = format!("task/{slug}");
        ids.insert(id.clone());
        match doc.frontmatter.status {
            TaskStatus::Done => {}
            TaskStatus::WontFix => {
                excluded.push(exclude(id, "wont-fix"));
                continue;
            }
            _ => continue,
        }
        let item = ItemRef::Task { slug: slug.clone() };
        candidates.push(Candidate::new(
            item,
            id,
            &doc.frontmatter.title,
            &doc.frontmatter.status,
        ));
    }

    // Each history waits for a git process of its own that walks the whole
    // plan repo, which is nearly all the time mining takes.
    let histories = run_pool(candidates.len(), opts.concurrency, &|i| {
        candidates[i].history(store, project)
    })?;
    // docs/estimator-history-eval.md#exclusions-that-match-nothing: an entry
    // may name an item that is left out for another reason or not finished.
    let mut matched: BTreeSet<usize> = (1..)
        .zip(&opts.exclusions)
        .filter(|(_, x)| {
            matches!(x, Exclusion::Item(x) if x.project == project && ids.contains(&x.item))
        })
        .map(|(position, _)| position)
        .collect();
    let mut placed = Vec::new();
    for (c, snapshots) in candidates.iter().zip(&histories) {
        let at = match place(c, snapshots) {
            Ok(at) => at,
            Err(reason) => {
                excluded.push(exclude(c.id.clone(), reason));
                continue;
            }
        };
        let dispatched_at = snapshots[at.1].committed_at;
        // docs/estimator-history-eval.md#excluded-items: a named item is left
        // out as a whole record, and only one that would have been mined
        // counts.
        let covering: Vec<(usize, &Exclusion)> = (1..)
            .zip(&opts.exclusions)
            .filter(|(_, x)| x.covers(project, &c.id, dispatched_at))
            .collect();
        matched.extend(covering.iter().map(|(position, _)| position));
        if let Some((_, first)) = covering.first() {
            excluded.push(exclude(c.id.clone(), first.bucket()));
            continue;
        }
        let plans = plans
            .implementing(&c.item)
            .map_err(|err| format!("listing plans for {}: {err}", c.id))?;
        let reviews = ItemReviews::of(&c.item, plans, &reviews);
        let mut units: Vec<_> = units_of(&c.item, &runs).collect();
        units.sort_by_key(|(_, u)| u.started);
        let first_unit = units
            .first()
            .and_then(|(r, u)| index.get(&unit_key(project, &r.id, &u.unit, u.attempt)))
            .copied();
        let start = implementation_start(first_unit, !plans.is_empty(), &reviews, dispatched_at);
        placed.push(Placed {
            candidate: c,
            snapshots,
            at,
            plans,
            approved: start.and_then(|s| approved_plan(&reviews, s.at)),
            reviews,
            units,
            start,
        });
    }
    let quoted: BTreeSet<&str> = placed
        .iter()
        .filter_map(|p| p.approved.map(|(_, slug)| slug))
        .collect();
    let quoted: Vec<&str> = quoted.into_iter().collect();
    let texts = run_pool(quoted.len(), opts.concurrency, &|i| {
        plan_texts(store, project, quoted[i])
    })?;
    let cx = Context {
        project,
        eras: &opts.eras,
        index,
        joined,
        plan_texts: quoted.into_iter().zip(texts).collect(),
    };
    items.extend(placed.iter().map(|p| build(&cx, p)));
    items.sort_by(|a, b| a.id.cmp(&b.id));
    excluded.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Mined {
        items,
        excluded,
        matched,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::model::Difficulty;
    use rdm_core::ops::BodyUpdate;
    use rdm_extkit::test_support::seed::{
        SeedPhase, SeedRoadmap, edit_phase, seed_phase, seed_roadmap, set_phase_status,
    };
    use rdm_kernel::store::{MemoryStore, Store};
    use serde_json::json;

    /// Writes open task `slug` of project `p` (low priority, body `b`),
    /// created today, straight through the task kind's typed view: the task
    /// operations live in the tasks extension.
    fn seed_task(s: &mut impl Store, slug: &str) {
        let doc = rdm_core::document::Document {
            frontmatter: rdm_ext_tasks::model::Task {
                project: "p".to_string(),
                title: slug.to_string(),
                status: TaskStatus::Open,
                priority: rdm_core::model::Priority::Low,
                created: jiff::ZonedDateTime::now().date(),
                tags: None,
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: "b".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_tasks::io::write_task(s, "p", slug, &doc).unwrap();
    }

    /// Moves task `slug` of project `p` to `status` through the task kind's
    /// typed view, stamping `completed` today on a terminal status and
    /// clearing it otherwise.
    fn set_task_status(s: &mut impl Store, slug: &str, status: TaskStatus) {
        let mut doc = rdm_ext_tasks::io::load_task(s, "p", slug).unwrap();
        doc.frontmatter.status = status;
        doc.frontmatter.completed = status
            .is_terminal()
            .then(|| jiff::ZonedDateTime::now().date());
        rdm_ext_tasks::io::write_task(s, "p", slug, &doc).unwrap();
    }

    fn store_at(at: Timestamp) -> MemoryStore {
        let mut s = MemoryStore::new();
        s.set_next_commit_time(at);
        ops::init::init(&mut s).unwrap();
        ops::project::create_project(&mut s, "p", "P").unwrap();
        seed_roadmap(
            &mut s,
            SeedRoadmap {
                project: "p",
                slug: "r",
                title: "R",
                ..Default::default()
            },
        )
        .unwrap();
        s.commit().unwrap();
        s
    }

    fn phase(s: &mut MemoryStore, slug: &str, body: &str) -> String {
        let path = seed_phase(
            s,
            SeedPhase {
                project: "p",
                roadmap: "r",
                slug,
                title: slug,
                body: Some(body),
                ..Default::default()
            },
        )
        .unwrap();
        s.commit().unwrap();
        rdm_extkit::test_support::seed::stem_of(&path).to_string()
    }

    /// Moves phase `stem` of roadmap `r` to `st` and applies `body`, as a
    /// phase status write does: `completed` stamped today on a terminal
    /// status, and `commit` and the review stamps cleared.
    fn status(s: &mut MemoryStore, stem: &str, st: PhaseStatus, body: BodyUpdate) {
        let mut doc = rdm_ext_roadmaps::io::load_phase(s, "p", "r", stem).unwrap();
        let phase = &mut doc.frontmatter;
        phase.status = st;
        phase.completed = st.is_terminal().then(|| jiff::ZonedDateTime::now().date());
        phase.commit = None;
        phase.review_sha = None;
        phase.review_branch = None;
        body.apply(&mut doc.body).unwrap();
        rdm_ext_roadmaps::io::write_phase(s, "p", "r", stem, &doc).unwrap();
        s.commit().unwrap();
    }

    fn opts() -> MineOptions<'static> {
        MineOptions {
            projects: vec!["p".to_owned()],
            exclusions: Vec::new(),
            eras: EraBounds::default(),
            index: Vec::new(),
            tokens: None,
            concurrency: 1,
        }
    }

    #[test]
    fn eras_split_at_the_boundary_commits() {
        let era = |s: &str| era_of(s.parse().unwrap(), &EraBounds::default());
        assert_eq!(era("2026-06-22T20:36:21-05:00"), "pre-tier");
        assert_eq!(era(TIER_ERA_START), "tier");
        assert_eq!(era("2026-09-23T23:23:27-05:00"), "tier");
        assert_eq!(era(EFFORT_ERA_START), "effort");
    }

    #[test]
    fn a_bounced_phase_keeps_its_pre_dispatch_body_and_difficulty_at_dispatch() {
        let mut s = store_at("2026-10-01T00:00:00Z".parse().unwrap());
        let stem = phase(&mut s, "core", "the original plan");
        edit_phase(
            &mut s,
            crate::kinds(),
            "p",
            "r",
            &stem,
            &[
                ("difficulty", Some(json!(Difficulty::Easy.to_string()))),
                (
                    "model",
                    Some(json!(Difficulty::Easy.model_tier().to_string())),
                ),
            ],
            None,
        )
        .unwrap();
        s.commit().unwrap();
        status(&mut s, &stem, PhaseStatus::InProgress, BodyUpdate::Keep);
        status(
            &mut s,
            &stem,
            PhaseStatus::NeedsReview,
            BodyUpdate::Set("rewritten mid-flight".to_owned()),
        );
        status(&mut s, &stem, PhaseStatus::InProgress, BodyUpdate::Keep);
        status(&mut s, &stem, PhaseStatus::Blocked, BodyUpdate::Keep);
        status(&mut s, &stem, PhaseStatus::Done, BodyUpdate::Keep);

        let r = mine(&s, &opts()).unwrap();
        assert_eq!(r.items.len(), 1, "{:?}", r.excluded);
        let it = &r.items[0];
        assert_eq!(it.id, format!("phase/r/{stem}"));
        assert_eq!(it.pre_dispatch_body.trim(), "the original plan");
        assert_eq!(it.recorded_difficulty.as_deref(), Some("easy"));
        assert_eq!(it.era, "effort");
        assert_eq!(it.outcome.review_bounces, 1);
        assert_eq!(it.outcome.parks, 1);
        assert_eq!(it.burden, 3);
        assert_eq!(it.outcome.verify_failures, None);
    }

    #[test]
    fn concurrency_changes_no_result() {
        let mut s = store_at("2026-10-01T00:00:00Z".parse().unwrap());
        for i in 0..12 {
            let stem = phase(&mut s, &format!("p{i}"), &format!("body {i}"));
            status(&mut s, &stem, PhaseStatus::InProgress, BodyUpdate::Keep);
            for _ in 0..i % 3 {
                status(&mut s, &stem, PhaseStatus::NeedsReview, BodyUpdate::Keep);
                status(&mut s, &stem, PhaseStatus::InProgress, BodyUpdate::Keep);
            }
            let end = if i % 4 == 3 {
                PhaseStatus::WontFix
            } else {
                PhaseStatus::Done
            };
            status(&mut s, &stem, end, BodyUpdate::Keep);
        }
        let one = mine(&s, &opts()).unwrap();
        assert_eq!((one.items.len(), one.excluded.len()), (9, 3));
        for it in &one.items {
            let i: u32 = it.title[1..].parse().unwrap();
            assert_eq!(it.pre_dispatch_body.trim(), format!("body {i}"));
            assert_eq!(it.outcome.review_bounces, i % 3);
        }
        let six = MineOptions {
            concurrency: 6,
            ..opts()
        };
        assert_eq!(mine(&s, &six).unwrap(), one);
    }

    #[test]
    fn a_dispatch_time_drops_the_fraction_of_the_commit_time() {
        let mut s = store_at("2026-10-01T00:00:00Z".parse().unwrap());
        let stem = phase(&mut s, "core", "b");
        s.set_next_commit_time("2026-10-02T00:00:00.987600Z".parse().unwrap());
        status(&mut s, &stem, PhaseStatus::InProgress, BodyUpdate::Keep);
        status(&mut s, &stem, PhaseStatus::Done, BodyUpdate::Keep);
        let r = mine(&s, &opts()).unwrap();
        assert_eq!(r.items[0].dispatched_at, "2026-10-02T00:00:00Z");
    }

    #[test]
    fn unplaceable_and_unfinished_items_are_bucketed_or_skipped() {
        let at = "2026-07-01T00:00:00Z".parse().unwrap();
        let mut s = store_at(at);
        // Created and finished in one commit: no pre-dispatch revision.
        let a = rdm_extkit::test_support::seed::stem_of(
            &seed_phase(
                &mut s,
                SeedPhase {
                    project: "p",
                    roadmap: "r",
                    slug: "born-done",
                    title: "x",
                    body: Some("b"),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .to_string();
        set_phase_status(&mut s, crate::kinds(), "p", "r", &a, "done").unwrap();
        s.commit().unwrap();
        // Abandoned.
        let b = phase(&mut s, "dropped", "b");
        status(&mut s, &b, PhaseStatus::WontFix, BodyUpdate::Keep);
        // Still open: not a candidate at all.
        phase(&mut s, "later", "b");
        // Started and finished in one commit: the in-flight part is hidden.
        let d = phase(&mut s, "collapsed", "b");
        status(&mut s, &d, PhaseStatus::Done, BodyUpdate::Keep);
        let e = phase(&mut s, "collapsed-reviewed", "b");
        status(&mut s, &e, PhaseStatus::Reviewed, BodyUpdate::Keep);
        status(&mut s, &e, PhaseStatus::Done, BodyUpdate::Keep);
        // Dispatched inside an exclusion window.
        let c = phase(&mut s, "windowed", "b");
        status(&mut s, &c, PhaseStatus::InProgress, BodyUpdate::Keep);
        status(&mut s, &c, PhaseStatus::Done, BodyUpdate::Keep);

        let mut o = opts();
        o.exclusions = vec![Exclusion::Window(ExclusionWindow {
            from: at + jiff::SignedDuration::from_secs(5),
            to: at + jiff::SignedDuration::from_hours(1),
            reason: "bug".to_owned(),
            citation: "task/bug".to_owned(),
        })];
        let r = mine(&s, &o).unwrap();
        assert!(r.items.is_empty(), "{:?}", r.items);
        let reasons: BTreeMap<_, _> = r
            .excluded
            .iter()
            .map(|e| {
                (
                    e.id.rsplit('/').next().unwrap().to_owned(),
                    e.reason.as_str(),
                )
            })
            .collect();
        assert_eq!(reasons[&a], "no-pre-dispatch-revision");
        assert_eq!(reasons[&b], "wont-fix");
        assert_eq!(reasons[&c], "exclusion-window");
        assert_eq!(reasons[&d], "collapsed-dispatch");
        assert_eq!(reasons[&e], "collapsed-dispatch");
        let excluded = &r.summary().projects["p"].excluded;
        assert_eq!(excluded["collapsed-dispatch"], 2);
        assert_eq!(excluded.values().sum::<usize>(), 5);
    }

    #[test]
    fn with_tokens_joins_input_plus_output_to_the_spending_phase_only() {
        use rdm_ext_runs::model::{RunDriver, RunTarget};
        use rdm_ext_runs::ops::CreateRun;
        use rdm_transcript::transcript::MemoryTranscriptSource;

        let t = |s: &str| s.parse().unwrap();
        let mut s = store_at(t("2026-11-01T00:00:00Z"));
        let spent = phase(&mut s, "spent", "b");
        let unspent = phase(&mut s, "unspent", "b");
        // The same stem in another roadmap must not borrow r's spend.
        seed_roadmap(
            &mut s,
            SeedRoadmap {
                project: "p",
                slug: "r2",
                title: "R2",
                ..Default::default()
            },
        )
        .unwrap();
        let twin = rdm_extkit::test_support::seed::stem_of(
            &seed_phase(
                &mut s,
                SeedPhase {
                    project: "p",
                    roadmap: "r2",
                    slug: "spent",
                    title: "spent",
                    body: Some("b"),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .to_string();
        assert_eq!(twin, spent);
        seed_task(&mut s, "chore");
        s.commit().unwrap();
        for stem in [&spent, &unspent] {
            status(&mut s, stem, PhaseStatus::InProgress, BodyUpdate::Keep);
            status(&mut s, stem, PhaseStatus::Done, BodyUpdate::Keep);
        }
        for st in ["in-progress", "done"] {
            set_phase_status(&mut s, crate::kinds(), "p", "r2", &twin, st).unwrap();
            s.commit().unwrap();
        }
        for st in [TaskStatus::InProgress, TaskStatus::Done] {
            set_task_status(&mut s, "chore", st);
            s.commit().unwrap();
        }
        let run = rdm_ext_runs::ops::create_run(
            &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
            CreateRun {
                project: "p",
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("r".to_owned()),
                session_uuid: Some("s1"),
                args: None,
                now: t("2026-11-02T10:00:00Z"),
            },
        )
        .unwrap()
        .frontmatter
        .id;
        rdm_ext_runs::ops::start_unit(
            &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
            "p",
            &run,
            &spent,
            t("2026-11-02T10:01:00Z"),
        )
        .unwrap();
        rdm_ext_runs::ops::end_unit(&mut s, "p", &run, "reviewed", t("2026-11-02T10:03:00Z"))
            .unwrap();
        rdm_ext_runs::ops::close_run(
            &mut s,
            "p",
            &run,
            rdm_ext_runs::ops::RunEnd::Closed,
            "done",
            t("2026-11-02T10:05:00Z"),
        )
        .unwrap();
        s.commit().unwrap();
        // One request inside the unit's window; cache tokens are not summed.
        let src = MemoryTranscriptSource::new().with_file(
            "-p/s1.jsonl",
            r#"{"type":"assistant","requestId":"a","timestamp":"2026-11-02T10:02:00Z","message":{"model":"opus","usage":{"input_tokens":3,"output_tokens":7,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000}}}"#,
        );

        let mut o = opts();
        o.tokens = Some(&src);
        let r = mine(&s, &o).unwrap();
        let tokens: BTreeMap<_, _> = r
            .items
            .iter()
            .map(|i| (i.id.clone(), i.outcome.tokens))
            .collect();
        assert_eq!(
            tokens,
            BTreeMap::from([
                (format!("phase/r/{spent}"), Some(10)),
                (format!("phase/r/{unspent}"), None),
                (format!("phase/r2/{twin}"), None),
                ("task/chore".to_owned(), None),
            ])
        );
    }

    /// Creates project `project` with roadmap `r`.
    fn add_project(s: &mut MemoryStore, project: &str) {
        ops::project::create_project(s, project, project).unwrap();
        seed_roadmap(
            s,
            SeedRoadmap {
                project,
                slug: "r",
                title: "R",
                ..Default::default()
            },
        )
        .unwrap();
        s.commit().unwrap();
    }

    /// Creates phase `slug` of `project`'s roadmap `r` with `body`, takes it
    /// through `statuses` from `at` on, and returns its stem.
    fn phase_through(
        s: &mut MemoryStore,
        project: &str,
        (slug, body): (&str, &str),
        at: &str,
        statuses: &[&str],
    ) -> String {
        s.set_next_commit_time(at.parse().unwrap());
        let path = seed_phase(
            s,
            SeedPhase {
                project,
                roadmap: "r",
                slug,
                title: "Secret title",
                body: Some(body),
                ..Default::default()
            },
        )
        .unwrap();
        s.commit().unwrap();
        let stem = rdm_extkit::test_support::seed::stem_of(&path).to_string();
        for st in statuses {
            set_phase_status(s, crate::kinds(), project, "r", &stem, st).unwrap();
            s.commit().unwrap();
        }
        stem
    }

    const CLEAN: [&str; 2] = ["in-progress", "done"];

    #[test]
    fn supplied_era_boundaries_replace_the_built_in_ones() {
        let mut s = store_at("2026-10-01T00:00:00Z".parse().unwrap());
        for (slug, at) in [
            ("a", "2026-10-01T00:00:00Z"),
            ("b", "2026-11-01T00:00:00Z"),
            ("c", "2026-12-01T00:00:00Z"),
        ] {
            phase_through(&mut s, "p", (slug, "b"), at, &CLEAN);
        }
        let eras = |o: &MineOptions<'_>| -> Vec<String> {
            mine(&s, o)
                .unwrap()
                .items
                .into_iter()
                .map(|i| i.era)
                .collect()
        };
        assert_eq!(eras(&opts()), ["effort", "effort", "effort"]);
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        let (tier, effort) = (at("2026-10-15T00:00:00Z"), at("2026-11-15T00:00:00Z"));
        let later = MineOptions {
            eras: EraBounds::new(Some(tier), Some(effort)).unwrap(),
            ..opts()
        };
        assert_eq!(eras(&later), ["pre-tier", "tier", "effort"]);
        assert!(EraBounds::new(Some(effort), Some(tier)).is_err());
        assert!(EraBounds::new(Some(tier), Some(tier)).is_err());
        // One boundary alone is held against the other's built-in one.
        assert!(EraBounds::new(Some(tier), None).is_err());
        assert!(EraBounds::new(None, Some(effort)).is_ok());
    }

    #[test]
    fn one_run_mines_two_projects_that_hold_the_same_item_id() {
        let mut s = store_at("2026-10-01T00:00:00Z".parse().unwrap());
        add_project(&mut s, "a");
        let at = "2026-10-02T00:00:00Z";
        let first = phase_through(&mut s, "p", ("core", "body in p"), at, &CLEAN);
        let second = phase_through(
            &mut s,
            "a",
            ("core", "body in a"),
            at,
            &["in-progress", "blocked", "in-progress", "done"],
        );
        assert_eq!(first, second);
        let dropped = phase_through(&mut s, "a", ("dropped", "b"), at, &["wont-fix"]);

        let both = MineOptions {
            // The order given does not matter, nor does naming one twice.
            projects: ["p", "a", "p"].map(str::to_owned).to_vec(),
            // An index record is of one project's unit, whatever the ids.
            index: vec![indexed("a", &first, 1, 77, None)],
            ..opts()
        };
        for project in ["p", "a"] {
            write_units(&mut s, project, vec![unit(&first, 1, at)]);
        }
        let r = mine(&s, &both).unwrap();
        let id = format!("phase/r/{first}");
        let got: Vec<_> = r
            .items
            .iter()
            .map(|i| {
                (
                    i.project.as_str(),
                    i.id.as_str(),
                    i.pre_dispatch_body.trim(),
                    i.outcome.parks,
                    i.outcome.tokens,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("a", id.as_str(), "body in a", 1, Some(77)),
                ("p", id.as_str(), "body in p", 0, None)
            ]
        );
        assert_eq!(
            r.excluded,
            [Excluded {
                project: "a".to_owned(),
                id: format!("phase/r/{dropped}"),
                reason: "wont-fix".to_owned(),
            }]
        );

        let unknown = MineOptions {
            projects: ["p", "nope"].map(str::to_owned).to_vec(),
            ..opts()
        };
        let err = mine(&s, &unknown).unwrap_err();
        assert!(err.contains("nope"), "{err}");
    }

    #[test]
    fn the_summary_counts_each_project_and_era_and_names_no_item() {
        use rdm_ext_runs::model::{RunDriver, RunTarget};
        use rdm_transcript::transcript::MemoryTranscriptSource;

        let mut s = store_at("2026-07-01T00:00:00Z".parse().unwrap());
        for project in ["q", "empty"] {
            add_project(&mut s, project);
        }
        let (tier, effort) = ("2026-07-02T00:00:00Z", "2026-11-01T00:00:00Z");
        let bounced = ["in-progress", "needs-review", "in-progress", "done"];
        let parked = ["in-progress", "blocked", "in-progress", "done"];
        phase_through(&mut s, "p", ("secret-one", "b"), tier, &CLEAN);
        phase_through(&mut s, "p", ("secret-two", "b"), tier, &bounced);
        let spent = phase_through(&mut s, "p", ("secret-three", "b"), effort, &parked);
        phase_through(&mut s, "p", ("secret-four", "b"), effort, &["done"]);
        phase_through(&mut s, "q", ("secret-five", "b"), effort, &CLEAN);
        phase_through(&mut s, "q", ("secret-six", "b"), effort, &["wont-fix"]);

        let t = |s: &str| s.parse().unwrap();
        let run = rdm_ext_runs::ops::create_run(
            &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
            rdm_ext_runs::ops::CreateRun {
                project: "p",
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("r".to_owned()),
                session_uuid: Some("s1"),
                args: None,
                now: t("2026-11-02T10:00:00Z"),
            },
        )
        .unwrap()
        .frontmatter
        .id;
        rdm_ext_runs::ops::start_unit(
            &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
            "p",
            &run,
            &spent,
            t("2026-11-02T10:01:00Z"),
        )
        .unwrap();
        rdm_ext_runs::ops::end_unit(&mut s, "p", &run, "reviewed", t("2026-11-02T10:03:00Z"))
            .unwrap();
        s.commit().unwrap();
        let src = MemoryTranscriptSource::new().with_file(
            "-p/s1.jsonl",
            r#"{"type":"assistant","requestId":"a","timestamp":"2026-11-02T10:02:00Z","message":{"model":"opus","usage":{"input_tokens":3,"output_tokens":7}}}"#,
        );

        let o = MineOptions {
            projects: ["p", "q", "empty"].map(str::to_owned).to_vec(),
            tokens: Some(&src),
            ..opts()
        };
        let r = mine(&s, &o).unwrap();
        let mut got = serde_json::to_value(r.summary()).unwrap();
        // The split of an id is `split_of`'s; here only that each is counted.
        for (project, mined) in [("p", 3), ("q", 1), ("empty", 0)] {
            let split = got["projects"][project]
                .as_object_mut()
                .unwrap()
                .remove("bySplit")
                .unwrap();
            let total: u64 = split
                .as_object()
                .unwrap()
                .values()
                .map(|n| n.as_u64().unwrap())
                .sum();
            assert_eq!(total, mined, "{project}");
        }
        assert_eq!(
            got,
            json!({
                "instrument": INSTRUMENT,
                "unmatchedExclusions": {"count": 0, "positions": []},
                "projects": {
                    "empty": {
                        "eras": {},
                        "implementationStart": {},
                        "plans": {},
                        "observed": {},
                        "excluded": {},
                    },
                    "p": {
                        "eras": {
                            "tier": {"mined": 2, "reworkedOrParked": 1, "withTokens": 0},
                            "effort": {"mined": 1, "reworkedOrParked": 1, "withTokens": 1},
                        },
                        "implementationStart": {"dispatch": 3},
                        "plans": {"no-plan": 3},
                        "observed": {"planning": 0, "implementation": 0},
                        "excluded": {"collapsed-dispatch": 1},
                    },
                    "q": {
                        "eras": {
                            "effort": {"mined": 1, "reworkedOrParked": 0, "withTokens": 0},
                        },
                        "implementationStart": {"dispatch": 1},
                        "plans": {"no-plan": 1},
                        "observed": {"planning": 0, "implementation": 0},
                        "excluded": {"wont-fix": 1},
                    },
                },
            })
        );
        let text = serde_json::to_string(&r.summary()).unwrap().to_lowercase();
        assert!(!text.contains("secret"), "{text}");
    }

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    /// A reviewed unit entry of one hour from `started` on.
    fn unit(name: &str, attempt: u32, started: &str) -> RunUnit {
        RunUnit {
            unit: name.to_owned(),
            attempt,
            started: at(started),
            ended: Some(at(started) + jiff::SignedDuration::from_hours(1)),
            outcome: Some("reviewed".to_owned()),
            rounds: Vec::new(),
        }
    }

    /// Writes run `<target>-run` of `project` in session `s1`, holding
    /// `units`.
    fn write_run(
        s: &mut MemoryStore,
        project: &str,
        target: rdm_ext_runs::model::RunTarget,
        units: Vec<RunUnit>,
    ) {
        let slug = target.roadmap().or(target.task()).unwrap().to_owned();
        let id = format!("{slug}-run");
        let doc = Document {
            frontmatter: Run {
                id: id.clone(),
                project: project.to_owned(),
                driver: rdm_ext_runs::model::RunDriver::Autopilot,
                target,
                session_uuid: Some("s1".to_owned()),
                session_uuids: vec![],
                args: None,
                status: rdm_ext_runs::model::RunStatus::Closed,
                started: units[0].started,
                ended: units.iter().filter_map(|u| u.ended).max(),
                stop_reason: Some("done".to_owned()),
                units,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_runs::ops::write_run(s, project, &id, &doc).unwrap();
        s.commit().unwrap();
    }

    /// Writes the run of `project`'s roadmap `r`.
    fn write_units(s: &mut MemoryStore, project: &str, units: Vec<RunUnit>) {
        let target = rdm_ext_runs::model::RunTarget::Roadmap("r".to_owned());
        write_run(s, project, target, units);
    }

    /// The index record of a unit entry [`write_units`] wrote.
    fn indexed(
        project: &str,
        unit: &str,
        attempt: u32,
        tokens: u64,
        implementation_started_at: Option<&str>,
    ) -> DispatchRecord {
        DispatchRecord {
            project: project.to_owned(),
            run: "r-run".to_owned(),
            unit: unit.to_owned(),
            item: format!("phase/r/{unit}"),
            attempt,
            outcome: Some("reviewed".to_owned()),
            started_at: at("2026-11-02T10:00:00Z"),
            ended_at: at("2026-11-02T11:00:00Z"),
            tokens,
            roles: BTreeMap::new(),
            planner: None,
            implementer: None,
            implementation_started_at: implementation_started_at.map(at),
            implementers: Vec::new(),
        }
    }

    fn plan_ref(slug: &str) -> ItemRef {
        ItemRef::Plan {
            slug: slug.to_owned(),
        }
    }

    /// Commits plan `slug` of phase `stem` with `body` at `when`.
    fn commit_plan(s: &mut MemoryStore, slug: &str, stem: &str, body: &str, when: &str) {
        let doc = Document {
            frontmatter: Plan {
                project: "p".to_owned(),
                plan: slug.to_owned(),
                title: slug.to_owned(),
                implements: ItemRef::Phase {
                    roadmap: "r".to_owned(),
                    stem: stem.to_owned(),
                },
                supersedes: None,
                status: rdm_ext_plans::model::PlanStatus::Draft,
                created: "2026-11-01".parse().unwrap(),
                updated: "2026-11-01".parse().unwrap(),
            },
            body: body.to_owned(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        s.set_next_commit_time(at(when));
        rdm_ext_plans::io::write_plan(s, "p", slug, &doc).unwrap();
        s.commit().unwrap();
    }

    /// Writes review `id`, submitted at `when`, of plan `plan`, or of a
    /// change made from it when `code`. Its one comment and its summary name
    /// the review.
    fn write_review(
        s: &mut MemoryStore,
        (id, when): (&str, &str),
        plan: &str,
        code: bool,
        verdict: rdm_ext_reviews::model::Verdict,
    ) {
        use rdm_core::model::ReviewTarget;
        let (target, implements) = if code {
            let change = ReviewTarget::Change {
                head: "a".repeat(40),
                base: None,
            };
            (change, Some(plan_ref(plan)))
        } else {
            (ReviewTarget::from(plan_ref(plan)), None)
        };
        let comment = json!({"id": 1, "status": "open", "body": format!("comment of {id}")});
        let doc = Document {
            frontmatter: rdm_ext_reviews::model::Review {
                id: id.to_owned(),
                author: "t".to_owned(),
                target,
                state: rdm_ext_reviews::model::ReviewState::Submitted,
                verdict: Some(verdict),
                created: at(when),
                submitted: Some(at(when)),
                created_commit: None,
                implements,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: vec![serde_json::from_value(comment).unwrap()],
            },
            body: format!("summary of {id}"),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_reviews::io::write_review(s, "p", id, &doc).unwrap();
        s.commit().unwrap();
    }

    use rdm_ext_reviews::model::Verdict::{Approve, RequestChanges};

    fn the_item(s: &MemoryStore, o: &MineOptions<'_>, stem: &str) -> CorpusItem {
        let id = format!("phase/r/{stem}");
        let r = mine(s, o).unwrap();
        let item = r.items.into_iter().find(|i| i.id == id).unwrap();
        crate::measure::estimate_history::corpus::validate_item(&item).unwrap();
        item
    }

    #[test]
    fn a_stage_nobody_reviewed_is_unobserved_and_not_clean() {
        use super::super::corpus::StageOutcome;

        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let when = "2026-11-02T00:00:00Z";
        let planned = phase_through(&mut s, "p", ("planned", "b"), when, &CLEAN);
        let coded = phase_through(&mut s, "p", ("coded", "b"), when, &CLEAN);
        for stem in [&planned, &coded] {
            let slug = format!("{stem}-plan");
            commit_plan(&mut s, &slug, stem, "the plan", when);
        }
        let review = ("rev-1", "2026-11-02T01:00:00Z");
        let plan = format!("{planned}-plan");
        write_review(&mut s, review, &plan, false, RequestChanges);
        let review = ("rev-2", "2026-11-02T02:00:00Z");
        let plan = format!("{coded}-plan");
        write_review(&mut s, review, &plan, true, RequestChanges);

        let reworked_once = StageOutcome {
            observed: true,
            review_rounds: 1,
            changes_requested: 1,
            blocking_findings: 1,
            burden: Some(1),
            ..StageOutcome::default()
        };
        let unobserved = StageOutcome::default();
        assert_eq!((unobserved.observed, unobserved.burden), (false, None));
        let it = the_item(&s, &opts(), &planned);
        assert_eq!(
            (it.planning, it.implementation),
            (reworked_once, unobserved)
        );
        let it = the_item(&s, &opts(), &coded);
        assert_eq!(
            (it.planning, it.implementation),
            (unobserved, reworked_once)
        );
        // Both still count as before in the outcome of the whole.
        assert_eq!(it.burden, 1);
    }

    #[test]
    fn a_park_or_an_escalation_counts_for_the_stage_it_fell_in() {
        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        // Parked at 00:00:02 and at 00:00:04.
        let statuses = ["in-progress", "blocked", "in-progress", "blocked", "done"];
        let start = "2026-11-02T00:00:00Z";
        let stem = phase_through(&mut s, "p", ("core", "b"), start, &statuses);
        let mut gave_up = unit(&stem, 1, "2026-11-01T22:00:00Z");
        gave_up.outcome = Some("escalated".to_owned());
        write_units(&mut s, "p", vec![gave_up]);
        commit_plan(&mut s, "v1", &stem, "the plan", start);
        // Nothing says when the implementation began, so nothing is placed.
        let it = the_item(&s, &opts(), &stem);
        assert_eq!(it.implementation_start, None);
        assert_eq!((it.planning.parks, it.implementation.parks), (0, 0));
        assert_eq!((it.outcome.parks, it.outcome.escalations), (2, 1));

        let approval = ("rev-1", "2026-11-02T00:00:03Z");
        write_review(&mut s, approval, "v1", false, Approve);
        let it = the_item(&s, &opts(), &stem);
        assert_eq!((it.planning.parks, it.implementation.parks), (1, 1));
        let escalations = (it.planning.escalations, it.implementation.escalations);
        assert_eq!(escalations, (1, 0));
        assert_eq!(it.planning.burden, Some(4));
        assert_eq!(it.implementation.burden, None);
    }

    #[test]
    fn the_plan_and_its_rounds_are_as_they_stood_when_implementation_began() {
        use super::super::corpus::StartSource;

        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let start = "2026-11-02T08:00:00Z";
        let stem = phase_through(&mut s, "p", ("core", "b"), start, &CLEAN);
        commit_plan(&mut s, "v1", &stem, "as approved", "2026-11-02T08:30:00Z");
        write_review(
            &mut s,
            ("rev-1", "2026-11-02T09:00:00Z"),
            "v1",
            false,
            Approve,
        );
        // The implementer starts at 10:00; everything below is later.
        commit_plan(&mut s, "v1", &stem, "as edited", "2026-11-02T11:00:00Z");
        write_review(
            &mut s,
            ("rev-2", "2026-11-02T11:30:00Z"),
            "v1",
            false,
            RequestChanges,
        );
        commit_plan(&mut s, "v2", &stem, "another", "2026-11-02T11:40:00Z");
        write_review(
            &mut s,
            ("rev-3", "2026-11-02T12:00:00Z"),
            "v2",
            false,
            Approve,
        );
        let units = ["2026-11-02T09:30:00Z", "2026-11-02T12:30:00Z"];
        let units = [unit(&stem, 1, units[0]), unit(&stem, 2, units[1])];
        write_units(&mut s, "p", units.to_vec());

        let implementer = "2026-11-02T10:00:00Z";
        let first = |started| indexed("p", &stem, 1, 5, started);
        let rework = || indexed("p", &stem, 2, 5, Some("2026-11-02T12:40:00Z"));
        let approved = "2026-11-02T09:00:00Z";
        for (what, index, source, started) in [
            (
                "both attempts are indexed",
                vec![rework(), first(Some(implementer))],
                StartSource::DispatchIndex,
                implementer,
            ),
            ("no index", vec![], StartSource::PlanApproval, approved),
            // What the index knows is a rework's start, which is too late.
            (
                "only the rework is indexed",
                vec![rework()],
                StartSource::PlanApproval,
                approved,
            ),
            (
                "the first attempt launched no implementer",
                vec![first(None), rework()],
                StartSource::PlanApproval,
                approved,
            ),
        ] {
            let it = the_item(&s, &MineOptions { index, ..opts() }, &stem);
            let got = it.implementation_start.unwrap();
            assert_eq!((got.source, got.at), (source, at(started)), "{what}");
            let plan = it.plan.unwrap();
            assert_eq!(
                (plan.slug.as_str(), plan.body.trim()),
                ("v1", "as approved")
            );
            assert_eq!(plan.approved_at, at(approved), "{what}");
            assert_eq!(it.plan_rounds.len(), 1, "{what}");
            let round = &it.plan_rounds[0];
            assert_eq!(
                (round.review.as_str(), round.plan.as_str()),
                ("rev-1", "v1")
            );
            assert_eq!(round.summary.trim(), "summary of rev-1");
            assert_eq!(round.comments, ["comment of rev-1"]);
            assert_eq!(it.planning.review_rounds, 1, "{what}");
            assert_eq!(it.outcome.plan_review_rounds, 3, "{what}");
        }
    }

    #[test]
    fn of_two_plans_approved_before_the_implementation_the_later_is_quoted() {
        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let start = "2026-11-02T08:00:00Z";
        let stem = phase_through(&mut s, "p", ("core", "b"), start, &CLEAN);
        // Named so that the order of the slugs is not that of the approvals.
        for (plan, body, committed, review, approved) in [
            ("v2-old", "abandoned", "08:30", "rev-1", "08:40"),
            ("v1-new", "followed", "08:50", "rev-2", "09:00"),
        ] {
            let on_the_day = |time: &str| format!("2026-11-02T{time}:00Z");
            commit_plan(&mut s, plan, &stem, body, &on_the_day(committed));
            let review = (review, &*on_the_day(approved));
            write_review(&mut s, review, plan, false, Approve);
        }
        write_units(&mut s, "p", vec![unit(&stem, 1, "2026-11-02T08:20:00Z")]);
        let implementer = Some("2026-11-02T09:10:00Z");
        let o = MineOptions {
            index: vec![indexed("p", &stem, 1, 5, implementer)],
            ..opts()
        };
        let plan = the_item(&s, &o, &stem).plan.unwrap();
        assert_eq!(
            (plan.slug.as_str(), plan.body.trim(), plan.approved_at),
            ("v1-new", "followed", at("2026-11-02T09:00:00Z"))
        );
    }

    #[test]
    fn a_plan_that_cannot_be_quoted_says_why() {
        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let start = "2026-11-02T08:00:00Z";
        let [none, unapproved, late] = ["none", "unapproved", "late"]
            .map(|slug| phase_through(&mut s, "p", (slug, "b"), start, &CLEAN));
        commit_plan(&mut s, "draft", &unapproved, "x", "2026-11-02T09:00:00Z");
        // Approved in the working tree, and committed only after that.
        commit_plan(&mut s, "batched", &late, "x", "2026-11-02T10:00:01Z");
        write_review(
            &mut s,
            ("rev-1", "2026-11-02T10:00:00Z"),
            "batched",
            false,
            Approve,
        );
        for (stem, want) in [
            (none, PlanAbsent::NoPlan),
            (unapproved, PlanAbsent::NotApproved),
            (late, PlanAbsent::NotCommitted),
        ] {
            let it = the_item(&s, &opts(), &stem);
            assert_eq!((it.plan, it.plan_absent), (None, Some(want)), "{stem}");
        }
        let plans = mine(&s, &opts()).unwrap().summary().projects["p"]
            .plans
            .clone();
        let want = ["no-plan", "not-approved", "not-committed"].map(|r| (r.to_owned(), 1));
        assert_eq!(plans, BTreeMap::from(want));
    }

    #[test]
    fn a_units_tokens_come_from_the_index_and_else_from_its_time_window() {
        use rdm_ext_runs::model::RunTarget;
        use rdm_transcript::transcript::MemoryTranscriptSource;

        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let when = "2026-11-02T00:00:00Z";
        let [both, joined, silent] = ["both", "joined", "silent"]
            .map(|slug| phase_through(&mut s, "p", (slug, "b"), when, &CLEAN));
        seed_task(&mut s, "chore");
        s.commit().unwrap();
        for st in [TaskStatus::InProgress, TaskStatus::Done] {
            set_task_status(&mut s, "chore", st);
            s.commit().unwrap();
        }
        let mut open = unit(&silent, 2, "2026-11-02T16:00:00Z");
        open.ended = None;
        let units = vec![
            unit(&both, 1, "2026-11-02T10:00:00Z"),
            unit(&both, 2, "2026-11-02T12:00:00Z"),
            unit(&joined, 1, "2026-11-02T13:00:00Z"),
            // Nothing was spent in this one, and the next never ended.
            unit(&silent, 1, "2026-11-02T14:00:00Z"),
            open,
        ];
        write_units(&mut s, "p", units);
        let chore = unit("chore", 1, "2026-11-03T10:00:00Z");
        write_run(
            &mut s,
            "p",
            RunTarget::Task("chore".to_owned()),
            vec![chore],
        );
        let lines: String = [(10, 1), (12, 20), (13, 300), (16, 4000)]
            .iter()
            .map(|(hour, output)| {
                let line = json!({
                    "type": "assistant",
                    "requestId": format!("r{hour}"),
                    "timestamp": format!("2026-11-02T{hour}:30:00Z"),
                    "message": {"model": "opus", "usage": {"output_tokens": output}},
                });
                format!("{line}\n")
            })
            .collect();
        let src = MemoryTranscriptSource::new().with_file("-p/s1.jsonl", lines);
        let chore = DispatchRecord {
            run: "chore-run".to_owned(),
            unit: "chore".to_owned(),
            ..indexed("p", "chore", 1, 9, None)
        };
        let index = vec![indexed("p", &both, 1, 50_000, None), chore];
        let tokens = |index: &[DispatchRecord], join: bool| -> Vec<_> {
            let o = MineOptions {
                index: index.to_vec(),
                tokens: join.then_some(&src as &dyn TranscriptSource),
                ..opts()
            };
            let r = mine(&s, &o).unwrap();
            [&both, &joined, &silent, &"chore".to_owned()]
                .map(|name| {
                    let i = r.items.iter().find(|i| i.id.ends_with(name.as_str()));
                    let i = i.unwrap();
                    (
                        i.outcome.tokens,
                        i.dispatch_units_with_tokens,
                        i.dispatch_units,
                    )
                })
                .to_vec()
        };
        assert_eq!(
            tokens(&index, true),
            [
                // Attempt 1 by the index, whatever its window gives.
                (Some(50_020), 2, 2),
                (Some(300), 1, 1),
                (None, 0, 2),
                (Some(9), 1, 1),
            ]
        );
        assert_eq!(
            tokens(&index, false),
            [
                (Some(50_000), 1, 2),
                (None, 0, 1),
                (None, 0, 2),
                (Some(9), 1, 1),
            ]
        );
        // The join covers no task run.
        assert_eq!(tokens(&[], true)[0], (Some(21), 2, 2));
        assert_eq!(tokens(&[], true)[3], (None, 0, 1));
    }

    #[test]
    fn an_items_profiles_are_those_of_its_first_unit_that_names_one() {
        use super::super::dispatch_index::Profile;

        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let when = "2026-11-02T00:00:00Z";
        let stem = phase_through(&mut s, "p", ("core", "b"), when, &CLEAN);
        let round = |step: &str, model: &str| rdm_ext_runs::model::RunRound {
            step: step.to_owned(),
            model: model.to_owned(),
            effort: rdm_core::model::Effort::High,
            round: 0,
            provider: None,
        };
        let mut second = unit(&stem, 2, "2026-11-02T12:00:00Z");
        second.rounds = vec![round("plan", "opus"), round("implement", "opus")];
        let units = vec![unit(&stem, 1, "2026-11-02T10:00:00Z"), second];
        write_units(&mut s, "p", units);
        let seen = Profile {
            model: "claude-sonnet".to_owned(),
            effort: None,
            source: "transcript".to_owned(),
        };
        let first = DispatchRecord {
            implementer: Some(seen.clone()),
            ..indexed("p", &stem, 1, 5, None)
        };
        let o = MineOptions {
            index: vec![first],
            ..opts()
        };
        let it = the_item(&s, &o, &stem);
        assert_eq!(it.implementer, Some(seen));
        let asked_for = Profile {
            model: "opus".to_owned(),
            effort: Some("high".to_owned()),
            source: "run-round".to_owned(),
        };
        assert_eq!(it.planner, Some(asked_for));
    }

    #[test]
    fn a_named_item_is_left_out_of_its_own_project_only() {
        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        add_project(&mut s, "a");
        let when = "2026-11-02T00:00:00Z";
        let named = phase_through(&mut s, "p", ("named", "b"), when, &CLEAN);
        let other = phase_through(&mut s, "p", ("other", "b"), when, &CLEAN);
        assert_eq!(
            phase_through(&mut s, "a", ("named", "b"), when, &CLEAN),
            named
        );

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("exclusions.json");
        let load = |list: serde_json::Value| {
            std::fs::write(&file, list.to_string()).unwrap();
            load_exclusions(&file)
        };
        let window = json!({
            "from": "2026-10-01T00:00:00Z", "to": "2026-10-02T00:00:00Z",
            "reason": "a bug", "citation": "task/bug",
        });
        let id = format!("phase/r/{named}");
        let item = json!({"project": "p", "item": id, "reason": "not ours to keep"});
        let o = MineOptions {
            projects: vec!["p".to_owned(), "a".to_owned()],
            exclusions: load(json!([window, item])).unwrap(),
            ..opts()
        };
        let r = mine(&s, &o).unwrap();
        let kept: Vec<_> = r
            .items
            .iter()
            .map(|i| (&*i.project, i.id.clone()))
            .collect();
        assert_eq!(kept, [("a", id), ("p", format!("phase/r/{other}"))]);
        let projects = r.summary().projects;
        let left_out = BTreeMap::from([("excluded-item".to_owned(), 1)]);
        assert_eq!(projects["p"].excluded, left_out);
        assert!(projects["a"].excluded.is_empty());

        // An entry is a whole window or a whole item.
        assert!(load(json!([{"project": "p", "reason": "which?"}])).is_err());
    }

    #[test]
    fn an_exclusion_that_matches_nothing_is_reported_by_its_position() {
        let mut s = store_at(at("2026-11-01T00:00:00Z"));
        let when = "2026-11-02T00:00:00Z";
        let named = phase_through(&mut s, "p", ("named", "b"), when, &CLEAN);
        let dropped = phase_through(&mut s, "p", ("dropped", "b"), when, &["wont-fix"]);
        let later = phase_through(&mut s, "p", ("later", "b"), when, &[]);
        let item = |project: &str, stem: &str| {
            Exclusion::Item(ExcludedItem {
                project: project.to_owned(),
                item: format!("phase/r/{stem}"),
                reason: "not ours to keep".to_owned(),
            })
        };
        let window = |flag: &str| Exclusion::Window(parse_window_flag(flag).unwrap());
        let o = MineOptions {
            exclusions: vec![
                item("p", "secret-typo"),
                item("p", &named),
                // Its item is left out already, by the entry before it.
                window("2026-11-02T00:00:00Z..2026-11-03T00:00:00Z"),
                window("2026-10-02T00:00:00Z..2026-10-03T00:00:00Z"),
                // These name an item, though neither would have been mined.
                item("p", &dropped),
                item("p", &later),
                // The item is there, but in a project that is not mined.
                item("q", &named),
            ],
            ..opts()
        };
        let r = mine(&s, &o).unwrap();
        assert!(r.items.is_empty());
        let summary = serde_json::to_value(r.summary()).unwrap();
        assert_eq!(
            summary["unmatchedExclusions"],
            json!({"count": 3, "positions": [1, 4, 7]})
        );
        assert_eq!(
            summary["projects"]["p"]["excluded"],
            json!({"excluded-item": 1, "wont-fix": 1})
        );
        assert!(!summary.to_string().contains("secret"), "{summary}");
    }

    #[test]
    fn window_flags_parse_and_reject_garbage() {
        let w = parse_window_flag("2026-07-01T00:00:00Z..2026-07-02T00:00:00Z").unwrap();
        assert!(w.to > w.from);
        assert!(parse_window_flag("2026-07-01").is_err());
        assert!(parse_window_flag("2026-07-02T00:00:00Z..2026-07-01T00:00:00Z").is_err());
    }
}
