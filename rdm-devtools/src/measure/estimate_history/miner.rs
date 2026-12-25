//! `rdm-measure mine-estimate-corpus`: mine every finished phase and task of
//! a project into corpus records, reading plan data only through rdm-core.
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

use std::collections::BTreeMap;

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::ops;
use rdm_ext_plans::io::PlansByItem;
use rdm_ext_plans::model::Plan;
use rdm_ext_reviews::model::Review;
use rdm_ext_roadmaps::model::{Phase, PhaseStatus};
use rdm_ext_runs::model::Run;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_kernel::Timestamp;
use rdm_kernel::store::VersionedStore;
use rdm_transcript::transcript::TranscriptSource;
use serde::{Deserialize, Serialize};

use super::corpus::{CorpusItem, Outcome, split_of};
use super::outcome::{Snapshot, review_outcome, run_outcome, status_transitions};
use super::score::burden;
use crate::measure::refuter_agreement::dispatch::run_pool;

/// The `instrument` value of the mining summary.
pub const INSTRUMENT: &str = "rdm-measure mine-estimate-corpus";

/// End of the `pre-tier` era: the committer date of source commit 39045060
/// ("feat: add phase difficulty & model-tier metadata"; authored
/// 2026-06-19, committed 2026-06-22).
pub const TIER_ERA_START: &str = "2026-06-22T20:36:22-05:00";

/// End of the `tier` era: the committer date of source commit 657110cc
/// ("feat(core): resolve model tiers to per-host model + effort profiles").
pub const EFFORT_ERA_START: &str = "2026-09-23T23:23:28-05:00";

/// The default checked-in exclusion windows, relative to the checkout.
pub const DEFAULT_EXCLUSIONS: &str = "tests/fixtures/estimate-history/exclusions.json";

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

/// Reads an exclusions JSON file (an array of [`ExclusionWindow`]).
///
/// # Errors
///
/// When the file cannot be read or parsed.
pub fn load_exclusions(path: &std::path::Path) -> Result<Vec<ExclusionWindow>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read exclusions {}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("exclusions {} is not a window list: {e}", path.display()))
}

/// The era an instant falls in.
#[must_use]
pub fn era_of(at: Timestamp) -> &'static str {
    let bound = |s: &str| {
        s.parse::<Timestamp>()
            .expect("era boundary constants are RFC 3339")
    };
    if at < bound(TIER_ERA_START) {
        "pre-tier"
    } else if at < bound(EFFORT_ERA_START) {
        "tier"
    } else {
        "effort"
    }
}

/// A roadmap's phases, by stem.
type PhaseList = Vec<(String, Document<rdm_ext_roadmaps::model::Phase>)>;

/// Mining options.
pub struct MineOptions<'a> {
    /// The project to mine.
    pub project: String,
    /// Windows whose dispatched items are excluded.
    pub exclusions: Vec<ExclusionWindow>,
    /// When set, join run records to transcripts for token counts.
    pub tokens: Option<&'a dyn TranscriptSource>,
    /// How many histories are read at once. It changes no result.
    pub concurrency: usize,
}

/// An item left out of the corpus, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Excluded {
    /// The item id.
    pub id: String,
    /// The bucket.
    pub reason: String,
}

/// The mined corpus and what was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MineResult {
    /// Corpus records, by id.
    pub items: Vec<CorpusItem>,
    /// Excluded items, by id.
    pub excluded: Vec<Excluded>,
}

/// The JSON summary printed after mining.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MineSummary {
    /// Always [`INSTRUMENT`].
    pub instrument: &'static str,
    /// Items mined.
    pub mined: usize,
    /// Mined items per era.
    pub by_era: BTreeMap<String, usize>,
    /// Mined items per split.
    pub by_split: BTreeMap<String, usize>,
    /// Excluded items per reason.
    pub excluded: BTreeMap<String, usize>,
}

impl MineResult {
    /// The counts summary.
    #[must_use]
    pub fn summary(&self) -> MineSummary {
        let mut by_era = BTreeMap::new();
        let mut by_split = BTreeMap::new();
        for i in &self.items {
            *by_era.entry(i.era.clone()).or_default() += 1;
            *by_split.entry(i.split.clone()).or_default() += 1;
        }
        let mut excluded = BTreeMap::new();
        for e in &self.excluded {
            *excluded.entry(e.reason.clone()).or_default() += 1;
        }
        MineSummary {
            instrument: INSTRUMENT,
            mined: self.items.len(),
            by_era,
            by_split,
            excluded,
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
fn place(
    c: &Candidate,
    snapshots: &[Snapshot],
    exclusions: &[ExclusionWindow],
) -> Result<(usize, usize), &'static str> {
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
    let at = snapshots[dispatch].committed_at;
    if exclusions.iter().any(|w| at >= w.from && at < w.to) {
        return Err("exclusion-window");
    }
    Ok((pre, dispatch))
}

fn build(
    c: &Candidate,
    snapshots: &[Snapshot],
    (pre, dispatch): (usize, usize),
    plans: &[(String, Document<Plan>)],
    reviews: &[(String, Document<Review>)],
    runs: &[Run],
    tokens: Option<u64>,
) -> CorpusItem {
    let d = &snapshots[dispatch];
    let (review_bounces, parks) = status_transitions(snapshots, dispatch);
    let mut outcome = Outcome {
        review_bounces,
        parks,
        tokens,
        ..Outcome::default()
    };
    review_outcome(&c.item, plans, reviews, &mut outcome);
    run_outcome(&c.item, runs, &mut outcome);
    CorpusItem {
        id: c.id.clone(),
        kind: c.item.kind().to_string(),
        title: c.title.clone(),
        dispatch_sha: d.sha.clone(),
        dispatched_at: format!("{:.0}", d.committed_at),
        era: era_of(d.committed_at).to_owned(),
        split: split_of(&c.id).to_owned(),
        pre_dispatch_body: snapshots[pre].body.clone().unwrap_or_default(),
        recorded_difficulty: d.difficulty.clone(),
        final_status: c.final_status.clone(),
        burden: burden(&outcome),
        outcome,
    }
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
/// When plan data cannot be read through rdm-core.
pub fn mine(
    store: &(impl VersionedStore + Sync),
    opts: &MineOptions<'_>,
) -> Result<MineResult, String> {
    let project = opts.project.as_str();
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

    let mut result = MineResult {
        items: Vec::new(),
        excluded: Vec::new(),
    };
    let mut candidates = Vec::new();
    let mut phase_tokens: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for (slug, phases) in &roadmaps {
        if let Some(src) = opts.tokens {
            let report = rdm_ext_runs::cost_report::cost_report(slug, &runs, src);
            phase_tokens.insert(
                slug.clone(),
                report
                    .phases
                    .iter()
                    .map(|p| (p.stem.clone(), p.usage.usage.input + p.usage.usage.output))
                    .collect(),
            );
        }
        for (stem, doc) in phases {
            let id = format!("phase/{slug}/{stem}");
            match doc.frontmatter.status {
                PhaseStatus::Done => {}
                PhaseStatus::WontFix => {
                    result.excluded.push(Excluded {
                        id,
                        reason: "wont-fix".to_owned(),
                    });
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
        match doc.frontmatter.status {
            TaskStatus::Done => {}
            TaskStatus::WontFix => {
                result.excluded.push(Excluded {
                    id,
                    reason: "wont-fix".to_owned(),
                });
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
    for (c, snapshots) in candidates.iter().zip(&histories) {
        match place(c, snapshots, &opts.exclusions) {
            Ok(at) => {
                let plans = plans
                    .implementing(&c.item)
                    .map_err(|err| format!("listing plans for {}: {err}", c.id))?;
                let tokens = match &c.item {
                    ItemRef::Phase { roadmap, stem } => {
                        phase_tokens.get(roadmap).and_then(|m| m.get(stem)).copied()
                    }
                    _ => None,
                };
                result
                    .items
                    .push(build(c, snapshots, at, plans, &reviews, &runs, tokens));
            }
            Err(reason) => result.excluded.push(Excluded {
                id: c.id.clone(),
                reason: reason.to_owned(),
            }),
        }
    }
    result.items.sort_by(|a, b| a.id.cmp(&b.id));
    result.excluded.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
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
            project: "p".to_owned(),
            exclusions: Vec::new(),
            tokens: None,
            concurrency: 1,
        }
    }

    #[test]
    fn eras_split_at_the_boundary_commits() {
        let utc = |s: &str| s.parse().unwrap();
        assert_eq!(era_of(utc("2026-06-22T20:36:21-05:00")), "pre-tier");
        assert_eq!(era_of(utc(TIER_ERA_START)), "tier");
        assert_eq!(era_of(utc("2026-09-23T23:23:27-05:00")), "tier");
        assert_eq!(era_of(utc(EFFORT_ERA_START)), "effort");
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
        o.exclusions = vec![ExclusionWindow {
            from: at + jiff::SignedDuration::from_secs(5),
            to: at + jiff::SignedDuration::from_hours(1),
            reason: "bug".to_owned(),
            citation: "task/bug".to_owned(),
        }];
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
        assert_eq!(r.summary().excluded["collapsed-dispatch"], 2);
        assert_eq!(r.summary().excluded.values().sum::<usize>(), 5);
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

    #[test]
    fn window_flags_parse_and_reject_garbage() {
        let w = parse_window_flag("2026-07-01T00:00:00Z..2026-07-02T00:00:00Z").unwrap();
        assert!(w.to > w.from);
        assert!(parse_window_flag("2026-07-01").is_err());
        assert!(parse_window_flag("2026-07-02T00:00:00Z..2026-07-01T00:00:00Z").is_err());
    }
}
