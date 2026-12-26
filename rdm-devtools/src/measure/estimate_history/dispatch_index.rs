//! `rdm-measure index-dispatch`: what each dispatch unit of the run records
//! cost by role, read from an archive of Claude Code transcripts.
//!
//! One record per unit entry whose spend the archive holds. A unit that does
//! not match gets no record and is counted under the reason, so a unit in the
//! index always has its tokens observed.
//!
//! Prompts and descriptions are read to tell a planner from an implementer
//! and are never kept: a record holds identifiers, counts and timestamps
//! only, because the index outlives the transcripts and is meant to be read
//! without them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rdm_ext_runs::cost_report::SessionWindows;
use rdm_ext_runs::model::{Run, RunTarget, RunUnit};
use rdm_kernel::Timestamp;
use rdm_kernel::store::Store;
use rdm_transcript::transcript::{
    SessionLocation, SourceKind, SourceReport, TranscriptError, TranscriptSource, locate_session,
    reap_session,
};
use rdm_transcript::usage::{RequestUsage, UNKNOWN_MODEL};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::measure::lane_workflow::LaneWorkflow;
use crate::measure::refuter_agreement::dispatch::run_pool;

/// The `instrument` value of the count summary.
pub const INSTRUMENT: &str = "rdm-measure index-dispatch";

/// The [`Profile::source`] of a profile the run record's rounds name.
pub const FROM_RUN_ROUND: &str = "run-round";

/// The [`Profile::source`] of a profile the agent's own transcript names.
pub const FROM_TRANSCRIPT: &str = "transcript";

/// How much of a prompt is read for the agent's role.
const OPENING_CHARS: usize = 200;

/// What an agent did for a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// The main session, which drives the unit.
    Orchestrator,
    /// A planner, or an agent that revises the plan.
    Planner,
    /// An agent of the plan review workflow.
    PlanReviewer,
    /// An implementer, a rework implementer included.
    Implementer,
    /// An agent of the code review workflow.
    CodeReviewer,
    /// An agent that rated the item's difficulty before the unit began.
    Rater,
    /// Any other agent.
    Other,
}

/// What one role spent in a unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoleUsage {
    /// The agents that spent it. The main session is one.
    pub agents: u64,
    /// API requests.
    pub requests: u64,
    /// Input tokens outside the cache.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens written to the cache for five minutes.
    pub cache_write_5m: u64,
    /// Tokens written to the cache for one hour.
    pub cache_write_1h: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
}

impl RoleUsage {
    /// Adds the requests of one more agent; none leaves it unchanged.
    fn add_agent<'a>(&mut self, requests: impl IntoIterator<Item = &'a RequestUsage>) {
        let before = self.requests;
        for r in requests {
            self.requests += 1;
            self.input += r.usage.input;
            self.output += r.usage.output;
            self.cache_write_5m += r.usage.cache_write_5m;
            self.cache_write_1h += r.usage.cache_write_1h;
            self.cache_read += r.usage.cache_read;
        }
        self.agents += u64::from(self.requests > before);
    }
}

/// The model and effort an agent ran on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    /// The model, as its source spells it: a run round holds the model rdm
    /// asked for (`opus`), a transcript the one that answered.
    pub model: String,
    /// The reasoning effort, when the source names one.
    pub effort: Option<String>,
    /// [`FROM_RUN_ROUND`] or [`FROM_TRANSCRIPT`].
    pub source: String,
}

/// One implementer of a unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Implementer {
    /// The agent id.
    pub agent: String,
    /// When the main session launched it.
    pub started_at: Timestamp,
    /// The model its transcript names.
    pub model: Option<String>,
    /// The effort its transcript names.
    pub effort: Option<String>,
    /// The largest context of any one of its requests: input, cache writes
    /// and cache reads.
    pub peak_context_tokens: u64,
    /// Whether its context was compacted.
    pub compacted: bool,
}

/// One unit entry of a run, with what it cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DispatchRecord {
    /// The run's project.
    pub project: String,
    /// The run id.
    pub run: String,
    /// The unit: a phase stem, or the task of a task run.
    pub unit: String,
    /// The item, as the corpus names it.
    pub item: String,
    /// Which of the run's entries for the unit this is, from 1.
    pub attempt: u32,
    /// The recorded outcome.
    pub outcome: Option<String>,
    /// When the unit started.
    pub started_at: Timestamp,
    /// When the unit ended.
    pub ended_at: Timestamp,
    /// Input and output tokens over every role but [`Role::Rater`], which
    /// spent outside the unit's window.
    pub tokens: u64,
    /// What each role spent.
    pub roles: BTreeMap<Role, RoleUsage>,
    /// What the planner ran on, where known.
    pub planner: Option<Profile>,
    /// What the implementer ran on, where known.
    pub implementer: Option<Profile>,
    /// When the first implementer was launched, if one was.
    pub implementation_started_at: Option<Timestamp>,
    /// The implementers the main session launched, in that order.
    pub implementers: Vec<Implementer>,
}

/// What identifies a unit entry: project, run id, unit and attempt.
pub type UnitKey = (String, String, String, u32);

impl DispatchRecord {
    /// The unit entry this record is about.
    #[must_use]
    pub fn key(&self) -> UnitKey {
        unit_key(&self.project, &self.run, &self.unit, self.attempt)
    }
}

/// The [`UnitKey`] of its parts.
#[must_use]
pub fn unit_key(project: &str, run: &str, unit: &str, attempt: u32) -> UnitKey {
    (project.to_owned(), run.to_owned(), unit.to_owned(), attempt)
}

/// The item a run's unit works on, as the corpus names it.
#[must_use]
pub fn unit_item(run: &Run, unit: &RunUnit) -> String {
    match &run.target {
        RunTarget::Roadmap(roadmap) => format!("phase/{roadmap}/{}", unit.unit),
        RunTarget::Task(task) => format!("task/{task}"),
    }
}

/// The profile the run record names for dispatch step `step` of `unit`, from
/// the first round of that step.
#[must_use]
pub fn round_profile(unit: &RunUnit, step: &str) -> Option<Profile> {
    let round = unit.rounds.iter().find(|r| r.step == step)?;
    Some(Profile {
        model: round.model.clone(),
        effort: Some(round.effort.to_string()),
        source: FROM_RUN_ROUND.to_owned(),
    })
}

/// The indexing options.
pub struct IndexOptions {
    /// The projects whose runs are indexed. One named twice is indexed once.
    pub projects: Vec<String>,
    /// How many sessions are read at once. Each is held in memory whole.
    pub concurrency: usize,
}

/// The index and what was left out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexResult {
    /// The records, by project, run and start.
    pub records: Vec<DispatchRecord>,
    /// The counts.
    pub summary: IndexSummary,
}

/// The JSON summary printed after indexing: counts only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSummary {
    /// Always [`INSTRUMENT`].
    pub instrument: &'static str,
    /// The counts of each project.
    pub projects: BTreeMap<String, ProjectCounts>,
}

/// The counts of one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCounts {
    /// The unit entries of its runs.
    pub units: usize,
    /// Of those, the ones in the index.
    pub matched: usize,
    /// The others, by [`Unmatched`] reason.
    pub unmatched: BTreeMap<Unmatched, usize>,
    /// Raters whose item has no indexed unit after them.
    pub raters_without_unit: usize,
    /// Agents that no line of their main transcript launched.
    pub unanchored_agents: usize,
    /// Agents in an indexed unit whose prompt and description name no role.
    pub agents_of_unknown_role: usize,
}

/// Why a unit entry is not in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unmatched {
    /// The run has no `session_uuid`, as when it was driven from pi.
    NoSessionUuid,
    /// The archive does not hold the session.
    SessionNotArchived,
    /// The entry has no end, so its window would take in later work.
    UnitIncomplete,
    /// The session is archived but nothing was spent in the window.
    NoSpendInWindow,
}

/// What one unit entry spent, before its raters are known.
#[derive(Default)]
struct UnitSpend {
    roles: BTreeMap<Role, RoleUsage>,
    planner: Option<(Timestamp, Profile)>,
    implementers: Vec<Implementer>,
    unknown_role: usize,
}

/// A rater's spend: it ran before the unit it belongs to.
struct Rater {
    at: Timestamp,
    /// The project the workflow was given, if any.
    project: Option<String>,
    /// The item rated, when the workflow's arguments name it.
    item: Option<String>,
    requests: Vec<RequestUsage>,
}

/// What one archived session holds for the indexed runs.
#[derive(Default)]
struct SessionSpend {
    /// By project, run id and position among the run's units.
    units: BTreeMap<(String, String, usize), UnitSpend>,
    raters: Vec<Rater>,
    unanchored: usize,
}

/// The runs of one session, by project.
type SessionRuns<'a> = BTreeMap<&'a str, Vec<&'a Run>>;

/// Indexes the runs of `opts.projects` against the transcripts of `src`.
///
/// # Errors
///
/// When a project does not exist, its runs cannot be read, or a session the
/// archive holds cannot be read.
pub fn index(
    store: &impl Store,
    src: &(dyn TranscriptSource + Sync),
    opts: &IndexOptions,
) -> Result<IndexResult, String> {
    let projects: BTreeSet<&str> = opts.projects.iter().map(String::as_str).collect();
    let mut runs: BTreeMap<&str, Vec<Run>> = BTreeMap::new();
    for project in projects {
        let listed = rdm_ext_runs::ops::list_runs(store, project)
            .map_err(|err| format!("listing runs: {err}"))?;
        runs.insert(
            project,
            listed.into_iter().map(|(_, d)| d.frontmatter).collect(),
        );
    }
    let mut by_session: BTreeMap<&str, SessionRuns<'_>> = BTreeMap::new();
    for (project, runs) in &runs {
        for run in runs {
            if let Some(uuid) = run.session_uuid.as_deref() {
                let session = by_session.entry(uuid).or_default();
                session.entry(project).or_default().push(run);
            }
        }
    }
    let sessions: Vec<(&str, SessionRuns<'_>)> = by_session.into_iter().collect();
    let spends = run_pool(sessions.len(), opts.concurrency, &|i| {
        let (uuid, runs) = &sessions[i];
        read_session(src, uuid, runs).map_err(|err| format!("reading session {uuid}: {err}"))
    })?;

    let mut counts: BTreeMap<String, ProjectCounts> = runs
        .keys()
        .map(|p| ((*p).to_owned(), ProjectCounts::default()))
        .collect();
    let mut archived: BTreeSet<&str> = BTreeSet::new();
    let mut units = BTreeMap::new();
    let mut raters = Vec::new();
    for ((uuid, session_runs), spend) in sessions.iter().zip(spends) {
        let Some(spend) = spend else { continue };
        archived.insert(uuid);
        units.extend(spend.units);
        for project in session_runs.keys() {
            counts
                .entry((*project).to_owned())
                .or_default()
                .unanchored_agents += spend.unanchored;
        }
        let here: Vec<&str> = session_runs.keys().copied().collect();
        raters.extend(spend.raters.into_iter().map(|r| (here.clone(), r)));
    }

    let mut records: BTreeMap<UnitKey, DispatchRecord> = BTreeMap::new();
    for (project, runs) in &runs {
        let count = counts.entry((*project).to_owned()).or_default();
        for run in runs {
            for (i, unit) in run.units.iter().enumerate() {
                count.units += 1;
                let spend = units.remove(&((*project).to_owned(), run.id.clone(), i));
                match record_of(project, run, unit, spend, &archived) {
                    Ok((record, unknown_role)) => {
                        count.matched += 1;
                        count.agents_of_unknown_role += unknown_role;
                        records.insert(record.key(), record);
                    }
                    Err(reason) => *count.unmatched.entry(reason).or_default() += 1,
                }
            }
        }
    }
    for (session_projects, rater) in &raters {
        let of = match &rater.project {
            Some(project) if !runs.contains_key(project.as_str()) => continue,
            Some(project) => vec![project.as_str()],
            None => session_projects.clone(),
        };
        let unit = of
            .iter()
            .find_map(|project| rated_unit(project, &runs[project], rater));
        match unit.and_then(|key| records.get_mut(&key)) {
            Some(record) => record
                .roles
                .entry(Role::Rater)
                .or_default()
                .add_agent(&rater.requests),
            None => {
                counts
                    .entry(of[0].to_owned())
                    .or_default()
                    .raters_without_unit += 1;
            }
        }
    }
    let mut records: Vec<DispatchRecord> = records.into_values().collect();
    records.sort_by(|a, b| {
        (&a.project, &a.run, a.started_at, a.attempt).cmp(&(
            &b.project,
            &b.run,
            b.started_at,
            b.attempt,
        ))
    });
    Ok(IndexResult {
        records,
        summary: IndexSummary {
            instrument: INSTRUMENT,
            projects: counts,
        },
    })
}

/// The record of one unit entry and how many of its agents have no known
/// role, or why it has none.
fn record_of(
    project: &str,
    run: &Run,
    unit: &RunUnit,
    spend: Option<UnitSpend>,
    archived: &BTreeSet<&str>,
) -> Result<(DispatchRecord, usize), Unmatched> {
    let uuid = run
        .session_uuid
        .as_deref()
        .ok_or(Unmatched::NoSessionUuid)?;
    if !archived.contains(uuid) {
        return Err(Unmatched::SessionNotArchived);
    }
    let ended_at = unit.ended.ok_or(Unmatched::UnitIncomplete)?;
    let mut spend = spend
        .filter(|s| s.roles.values().any(|r| r.requests > 0))
        .ok_or(Unmatched::NoSpendInWindow)?;
    spend
        .implementers
        .sort_by(|a, b| (a.started_at, &a.agent).cmp(&(b.started_at, &b.agent)));
    let implementer = spend.implementers.iter().find_map(|i| {
        Some(Profile {
            model: i.model.clone()?,
            effort: i.effort.clone(),
            source: FROM_TRANSCRIPT.to_owned(),
        })
    });
    let record = DispatchRecord {
        project: project.to_owned(),
        run: run.id.clone(),
        unit: unit.unit.clone(),
        item: unit_item(run, unit),
        attempt: unit.attempt,
        outcome: unit.outcome.clone(),
        started_at: unit.started,
        ended_at,
        tokens: spend.roles.values().map(|r| r.input + r.output).sum(),
        planner: round_profile(unit, "plan").or(spend.planner.map(|(_, p)| p)),
        implementer: round_profile(unit, "implement").or(implementer),
        implementation_started_at: spend.implementers.first().map(|i| i.started_at),
        implementers: spend.implementers,
        roles: spend.roles,
    };
    Ok((record, spend.unknown_role))
}

/// The unit entry a rater belongs to: its item's first one started at or
/// after the rater ran.
fn rated_unit(project: &str, runs: &[Run], rater: &Rater) -> Option<UnitKey> {
    // docs/estimator-history-eval.md#matching-units-to-transcripts: a rater
    // runs before its unit, so it is the one agent matched by item.
    let item = rater.item.as_deref()?;
    runs.iter()
        .flat_map(|run| run.units.iter().map(move |unit| (run, unit)))
        .filter(|(run, unit)| unit.started >= rater.at && unit_item(run, unit) == item)
        .min_by_key(|(_, unit)| unit.started)
        .map(|(run, unit)| unit_key(project, &run.id, &unit.unit, unit.attempt))
}

/// Places everything session `uuid` spent in the unit windows of `runs`;
/// `None` when the archive does not hold the session.
fn read_session(
    src: &(dyn TranscriptSource + Sync),
    uuid: &str,
    runs: &SessionRuns<'_>,
) -> Result<Option<SessionSpend>, TranscriptError> {
    let location = match locate_session(src, uuid) {
        Ok(location) => location,
        Err(TranscriptError::SessionNotFound { .. } | TranscriptError::InvalidId { .. }) => {
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    let report = reap_session(src, &location)?;
    let agents: BTreeMap<&str, &SourceReport> = report
        .sources
        .iter()
        .filter(|s| s.kind == SourceKind::Agent)
        .map(|s| (s.id.as_str(), s))
        .collect();
    let mut transcripts = AgentTranscripts {
        src,
        location: &location,
        read: BTreeMap::new(),
    };
    let mut sidecars: BTreeMap<&str, Option<Value>> = BTreeMap::new();
    let mut out = SessionSpend::default();
    // docs/estimator-history-eval.md#matching-units-to-transcripts: the
    // windows are the cost report's, and like them are drawn from one
    // project's runs, so the two agree on what a unit spent.
    let windows: Vec<(&str, &[&Run], SessionWindows)> = runs
        .iter()
        .map(|(project, runs)| (*project, runs.as_slice(), SessionWindows::new(runs)))
        .collect();
    for source in &report.sources {
        if source.requests.is_empty() {
            continue;
        }
        if source.kind == SourceKind::Main {
            for (project, runs, windows) in &windows {
                let mut in_unit: BTreeMap<(usize, usize), Vec<&RequestUsage>> = BTreeMap::new();
                for r in &source.requests {
                    if let Some(at) = r.timestamp.map(Timestamp::from)
                        && let Some(unit) = complete_unit(windows, runs, at)
                    {
                        in_unit.entry(unit).or_default().push(r);
                    }
                }
                for ((run, unit), requests) in in_unit {
                    out.unit(project, runs[run], unit)
                        .roles
                        .entry(Role::Orchestrator)
                        .or_default()
                        .add_agent(requests);
                }
            }
            continue;
        }
        let Some(at) = source.anchor.map(Timestamp::from) else {
            out.unanchored += 1;
            continue;
        };
        let in_workflow = (source.kind == SourceKind::WorkflowAgent)
            .then(|| workflow_role(source.workflow_name.as_deref()));
        if in_workflow == Some(Role::Rater) {
            let run_id = source.run_id.as_deref().unwrap_or_default();
            let args = sidecars
                .entry(run_id)
                .or_insert_with(|| workflow_args(src, &location, run_id));
            out.raters.push(rater_of(source, at, args.as_ref()));
            continue;
        }
        for (project, runs, windows) in &windows {
            let Some((run, unit)) = complete_unit(windows, runs, at) else {
                continue;
            };
            let spend = out.unit(project, runs[run], unit);
            let role = if let Some(role) = in_workflow {
                role
            } else {
                let top = topmost(source, &agents);
                let facts = transcripts.facts(&top.id)?;
                let role = agent_role(&facts.opening, &top.label);
                if top.id == source.id {
                    spend.launched(source, at, role, facts);
                }
                role.unwrap_or(Role::Other)
            };
            spend
                .roles
                .entry(role)
                .or_default()
                .add_agent(&source.requests);
        }
    }
    Ok(Some(out))
}

impl SessionSpend {
    fn unit(&mut self, project: &str, run: &Run, unit: usize) -> &mut UnitSpend {
        self.units
            .entry((project.to_owned(), run.id.clone(), unit))
            .or_default()
    }
}

impl UnitSpend {
    /// Notes what only an agent the main session launched itself tells: its
    /// profile, and an implementer's size.
    fn launched(
        &mut self,
        source: &SourceReport,
        at: Timestamp,
        role: Option<Role>,
        facts: &AgentFacts,
    ) {
        let model = source
            .requests
            .first()
            .map(|r| r.model.clone())
            .filter(|m| m != UNKNOWN_MODEL);
        match role {
            None => self.unknown_role += 1,
            Some(Role::Planner) => {
                if let Some(model) = model
                    && self.planner.as_ref().is_none_or(|(first, _)| at < *first)
                {
                    let profile = Profile {
                        model,
                        effort: facts.effort.clone(),
                        source: FROM_TRANSCRIPT.to_owned(),
                    };
                    self.planner = Some((at, profile));
                }
            }
            Some(Role::Implementer) => self.implementers.push(Implementer {
                agent: source.id.clone(),
                started_at: at,
                model,
                effort: facts.effort.clone(),
                peak_context_tokens: source
                    .requests
                    .iter()
                    .map(|r| r.usage.input + r.usage.cache_write() + r.usage.cache_read)
                    .max()
                    .unwrap_or(0),
                compacted: facts.compacted,
            }),
            Some(_) => {}
        }
    }
}

/// The complete unit entry owning `at`, as positions of its run and of
/// itself in the run.
fn complete_unit(windows: &SessionWindows, runs: &[&Run], at: Timestamp) -> Option<(usize, usize)> {
    let owner = windows.owner(at)?;
    let unit = owner.unit?;
    runs[owner.run].units[unit]
        .is_complete()
        .then_some((owner.run, unit))
}

/// The ancestor of `agent` that the main session launched, or `agent`.
fn topmost<'a>(
    agent: &'a SourceReport,
    agents: &BTreeMap<&str, &'a SourceReport>,
) -> &'a SourceReport {
    let mut top = agent;
    let mut seen = BTreeSet::from([agent.id.as_str()]);
    while let Some(parent) = top
        .parent_agent_id
        .as_deref()
        .and_then(|id| agents.get(id))
        .filter(|p| seen.insert(p.id.as_str()))
    {
        top = parent;
    }
    top
}

/// The role of an agent of the Workflow called `name`.
fn workflow_role(name: Option<&str>) -> Role {
    // docs/estimator-history-eval.md#roles
    match name.map(LaneWorkflow::named) {
        Some(LaneWorkflow::PlanReview) => Role::PlanReviewer,
        Some(LaneWorkflow::CodeReview) => Role::CodeReviewer,
        Some(LaneWorkflow::Estimate) => Role::Rater,
        Some(LaneWorkflow::Other) | None => Role::Other,
    }
}

/// The role an `Agent` subagent's prompt opens with, else the one its
/// description names.
fn agent_role(opening: &str, description: &str) -> Option<Role> {
    named_role(opening).or_else(|| named_role(description))
}

/// The role whose word comes first in `text`.
fn named_role(text: &str) -> Option<Role> {
    // docs/estimator-history-eval.md#roles
    const WORDS: [(&str, Role); 5] = [
        ("planner", Role::Planner),
        ("plan reviser", Role::Planner),
        ("write the implementation plan", Role::Planner),
        ("implementer", Role::Implementer),
        ("implement", Role::Implementer),
    ];
    let text = text.to_lowercase();
    let whole = |at: usize, len: usize| {
        let word = |c: char| c.is_alphanumeric();
        !text[..at].chars().next_back().is_some_and(word)
            && !text[at + len..].chars().next().is_some_and(word)
    };
    WORDS
        .iter()
        .filter_map(|(word, role)| {
            let (at, _) = text
                .match_indices(word)
                .find(|(at, _)| whole(*at, word.len()))?;
            Some((at, *role))
        })
        .min_by_key(|(at, _)| *at)
        .map(|(_, role)| role)
}

/// The `args` a Workflow run was given, when its sidecar can be read.
fn workflow_args(
    src: &(dyn TranscriptSource + Sync),
    location: &SessionLocation,
    run_id: &str,
) -> Option<Value> {
    let raw = src.read(&location.workflow_sidecar(run_id).ok()?).ok()?;
    let mut sidecar: Value = serde_json::from_str(&raw).ok()?;
    Some(sidecar.get_mut("args")?.take())
}

fn rater_of(source: &SourceReport, at: Timestamp, args: Option<&Value>) -> Rater {
    let arg = |key: &str| args?.get(key)?.as_str().map(str::to_owned);
    let stem = source.label.rsplit_once("estimate:rate:").map(|(_, s)| s);
    Rater {
        at,
        project: arg("project"),
        item: arg("roadmap")
            .zip(stem)
            .map(|(roadmap, stem)| format!("phase/{roadmap}/{stem}")),
        requests: source.requests.clone(),
    }
}

/// What a second read of an agent's transcript tells that its requests do
/// not.
#[derive(Default)]
struct AgentFacts {
    /// The start of its prompt.
    opening: String,
    effort: Option<String>,
    compacted: bool,
}

/// Reads each agent's facts once.
struct AgentTranscripts<'a> {
    src: &'a (dyn TranscriptSource + Sync),
    location: &'a SessionLocation,
    read: BTreeMap<String, AgentFacts>,
}

impl AgentTranscripts<'_> {
    fn facts(&mut self, agent: &str) -> Result<&AgentFacts, TranscriptError> {
        if !self.read.contains_key(agent) {
            let raw = self.src.read(&self.location.agent_transcript(agent)?)?;
            self.read.insert(agent.to_owned(), agent_facts(&raw));
        }
        Ok(&self.read[agent])
    }
}

fn agent_facts(raw: &str) -> AgentFacts {
    const COMPACTION: &str = "compact_boundary";
    let mut facts = AgentFacts::default();
    for line in raw.lines() {
        // Only a few lines matter, and a transcript runs to many megabytes.
        let wanted =
            facts.opening.is_empty() || facts.effort.is_none() || line.contains(COMPACTION);
        if !wanted {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        match text("type") {
            Some("user") if facts.opening.is_empty() => {
                facts.opening = message_text(&entry).chars().take(OPENING_CHARS).collect();
            }
            Some("assistant") if facts.effort.is_none() => {
                facts.effort = text("effort").map(str::to_owned);
            }
            Some("system") => facts.compacted |= text("subtype") == Some(COMPACTION),
            _ => {}
        }
    }
    facts
}

/// The text of a message: a string, or the text blocks of a list.
fn message_text(entry: &Value) -> String {
    match entry.get("message").and_then(|m| m.get("content")) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

/// Parses index JSONL text.
///
/// # Errors
///
/// The first line that is not an index record, or that names a unit entry an
/// earlier line already named.
pub fn parse_index(text: &str) -> Result<Vec<DispatchRecord>, String> {
    let mut seen = BTreeSet::new();
    let mut records = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: DispatchRecord = serde_json::from_str(line)
            .map_err(|e| format!("line {} is not a dispatch record: {e}", i + 1))?;
        if !seen.insert(record.key()) {
            return Err(format!(
                "line {} repeats attempt {} of unit {} of run {}",
                i + 1,
                record.attempt,
                record.unit,
                record.run
            ));
        }
        records.push(record);
    }
    Ok(records)
}

/// Reads an index file written by `index-dispatch`.
///
/// # Errors
///
/// When the file cannot be read, or as for [`parse_index`].
pub fn load_index(path: &Path) -> Result<Vec<DispatchRecord>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read the dispatch index {}: {e}", path.display()))?;
    parse_index(&text).map_err(|e| format!("dispatch index {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_is_the_word_that_comes_first() {
        let role = |opening: &str, description: &str| agent_role(opening, description);
        for (opening, description, want) in [
            (
                "You are the planner for one phase.",
                "",
                Some(Role::Planner),
            ),
            (
                "You are the PLAN REVISER for one phase; the implementer waits.",
                "",
                Some(Role::Planner),
            ),
            (
                "Write the implementation plan for one phase. Do not implement it.",
                "",
                Some(Role::Planner),
            ),
            (
                "Implement one phase, following its approved implementation plan.",
                "",
                Some(Role::Implementer),
            ),
            (
                "You are the second implementer; the planner is done.",
                "",
                Some(Role::Implementer),
            ),
            // The prompt decides, whatever the description says.
            (
                "You are the planner.",
                "Implement phase 3",
                Some(Role::Planner),
            ),
            // The description decides when the prompt does not say.
            (
                "Fix the findings.",
                "Implement rework",
                Some(Role::Implementer),
            ),
            ("Look around.", "planner: phase 2", Some(Role::Planner)),
            // Part of another word is not the word.
            ("Check the implementation.", "implemented", None),
            ("", "", None),
        ] {
            assert_eq!(
                role(opening, description),
                want,
                "{opening} / {description}"
            );
        }
    }

    #[test]
    fn a_workflow_agent_has_the_role_of_its_workflow_with_or_without_a_plugin() {
        for (name, want) in [
            ("rdm-wf-plan-review", Role::PlanReviewer),
            ("rdm-wf-review-refute-fix", Role::CodeReviewer),
            ("rdm-wf-estimate", Role::Rater),
            ("rdm-wf-backlog", Role::Other),
        ] {
            assert_eq!(workflow_role(Some(name)), want, "{name}");
            let prefixed = format!("rdm:{name}");
            assert_eq!(workflow_role(Some(&prefixed)), want, "{prefixed}");
        }
        assert_eq!(workflow_role(None), Role::Other);
    }

    #[test]
    fn an_index_that_names_a_unit_entry_twice_is_refused() {
        let line = |attempt: u32| {
            let record = serde_json::json!({
                "project": "p", "run": "run-1", "unit": "core", "item": "phase/r/core",
                "attempt": attempt, "outcome": "reviewed",
                "startedAt": "2026-11-02T10:00:00Z", "endedAt": "2026-11-02T11:00:00Z",
                "tokens": 1, "roles": {}, "planner": null, "implementer": null,
                "implementationStartedAt": null, "implementers": [],
            });
            format!("{record}\n")
        };
        let two = parse_index(&[line(1), line(2)].concat()).unwrap();
        assert_eq!(two.len(), 2);
        let e = parse_index(&[line(1), line(1)].concat()).unwrap_err();
        assert!(e.contains("line 2") && e.contains("unit core"), "{e}");
    }

    #[test]
    fn only_the_start_of_a_prompt_tells_the_role() {
        let prompt = format!("{} You are the planner.", "x ".repeat(OPENING_CHARS));
        let line = serde_json::json!({"type": "user", "message": {"content": prompt}});
        assert_eq!(named_role(&agent_facts(&line.to_string()).opening), None);
        let blocks = serde_json::json!({
            "type": "user",
            "message": {"content": [{"type": "text", "text": "You are the planner."}]},
        });
        assert_eq!(
            named_role(&agent_facts(&blocks.to_string()).opening),
            Some(Role::Planner)
        );
    }

    #[test]
    fn text_about_a_compaction_is_not_one() {
        let compacted = |line: Value| agent_facts(&line.to_string()).compacted;
        assert!(compacted(serde_json::json!({
            "type": "system", "subtype": "compact_boundary"
        })));
        assert!(!compacted(serde_json::json!({
            "type": "user", "message": {"content": "a compact_boundary line"}
        })));
    }
}
