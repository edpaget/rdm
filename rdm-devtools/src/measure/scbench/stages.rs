//! Splits an rdm-lane checkpoint's cost and tokens by lane stage, from the
//! Claude Code trace files SCBench copies into the checkpoint.
//!
//! # Where the usage comes from
//!
//! The checkpoint's stream ([`super::outputs::STREAM_FILE`]) cannot
//! attribute cost: it repeats one event per content block with a stale
//! `output_tokens`, and never shows workflow agents. Its final `result` stays
//! the recorded total. The trace files under [`PROJECTS_DIR`] are a Claude
//! Code projects tree holding every request with its final usage, and
//! reading them is [`rdm_transcript::transcript`]'s job: every session it lists
//! ([`rdm_transcript::transcript::list_sessions`]) is reaped with
//! [`rdm_transcript::transcript::reap_session`]. Which files make up a session,
//! how requests are deduped (by `requestId`, the first source in canonical
//! order owning a request), how a request's tokens split into classes, and
//! which subagent hangs off which main-thread `tool_use` are therefore core's
//! rules, the same ones `rdm cost` uses; whatever core tolerates and cannot
//! place (an unreadable meta file, a run without a sidecar) reaches this
//! module as a source without an anchor or a workflow name.
//!
//! # The attribution rule
//!
//! Stages are [`Stage::ALL`]: planning, plan review, implementation,
//! verification, code review, triage, other, and unattributed.
//!
//! 1. **Main thread.** The main source's requests are read in order with a
//!    current stage that starts as `other`. Each `tool_use` of a request
//!    moves it:
//!    - `Agent` whose `subagent_type`, after a `<plugin>:` prefix, starts
//!      with `rdm-effort-`: its role stage, `planning` when its `prompt`
//!      contains `plan create` (the dispatch-phase planner brief), else
//!      `triage` when a code-review `Workflow` call came earlier in the same
//!      phase, else `implementation`;
//!    - `Workflow` whose `name`, after the last `:`, is `rdm-wf-plan-review`:
//!      `plan_review`; `rdm-wf-review-refute-fix`: `code_review`; any other:
//!      `other`;
//!    - `Bash` whose `command` contains `verify run`: `verification`;
//!    - `Skill` whose `skill`, after the last `:`, is `land` or `rdm-land`:
//!      `other`; `roadmap` or `rdm-roadmap`: `planning`; `dispatch-phase` or
//!      `rdm-dispatch-phase`: `other` when it is the first one after a
//!      `roadmap`, which ends that skill's work;
//!    - any other `tool_use` leaves it unchanged.
//!
//!    A session can drive several phases one after another. A phase ends when
//!    the main thread marks it `done`, with a `Bash` call whose `command`
//!    contains `phase update` and `--status done`: `land` writes that once the
//!    phase is on the main branch. No other call ends one. A `land` can abort,
//!    or be called while a review still runs, and the same phase goes on after
//!    it. A session can load `dispatch-phase` again in the middle of a phase,
//!    and a planner can plan a phase anew after its code review.
//!
//!    A request counts toward the stage current after its own `tool_use`s,
//!    so a dispatching turn counts toward the stage it opens, and every turn
//!    between openers (reading results, persisting, status writes, triage
//!    replies) counts toward the stage most recently opened.
//! 2. **Agent subagents** take the stage of the main-thread `Agent` call
//!    core anchors them to ([`SourceReport::anchor_tool_use_id`]): an
//!    `rdm-effort-*` call's role stage; any other subagent type, `other`. A
//!    nested subagent is anchored through its `parentAgentId` chain, so it
//!    takes its top-level ancestor's stage. A subagent core cannot anchor (no
//!    readable meta, a `toolUseId` the main thread never called, a parent
//!    below a workflow agent) is `unattributed`.
//! 3. **Workflow agents** take their run's `workflowName`, mapped as in 1. A
//!    run without a readable sidecar naming it is `unattributed`.
//!
//! # Dollars and the remainder
//!
//! No trace records a per-request cost, so a request's dollars are its
//! tokens times its own model's prices ([`Pricing`]); a request whose model
//! has no price gets tokens but no dollars, and
//! [`Breakdown::models`] shows it by name. Against the
//! checkpoint's recorded totals ([`Breakdown::reconcile`]) every named
//! stage keeps what it was attributed and `unattributed` takes the rest:
//! recorded cost minus the named stages' dollars, recorded tokens minus
//! their tokens. That picks up models no trace shows (Claude Code's own
//! haiku side calls), unpriced models, unplaceable requests and any trace
//! the export missed. It is signed and never clamped: a negative remainder
//! means the traces hold usage the final result does not. Without any
//! price every stage's dollars are `None`; without a trace directory the
//! whole checkpoint is unattributed.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use rdm_transcript::FsTranscriptSource;
use rdm_transcript::transcript::{
    SessionReport, SourceKind, SourceReport, list_sessions, reap_session,
};
use rdm_transcript::usage::{RequestUsage, TokenUsage, ToolUse};
use serde::{Deserialize, Serialize};

use super::models::ModelPrice;
use crate::measure::lane_workflow::{LaneWorkflow, bare};

/// Where SCBench copies Claude Code's `~/.claude/projects`, under a
/// checkpoint directory.
pub const PROJECTS_DIR: &str = "agent/workspace/projects";

/// A lane stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The dispatch-phase planner, and the `roadmap` skill, which divides the
    /// work into phases.
    Planning,
    /// The plan-review workflow.
    PlanReview,
    /// The implementer.
    Implementation,
    /// `rdm verify run`.
    Verification,
    /// The code-review workflow.
    CodeReview,
    /// Fix dispatches after a code review of the same phase.
    Triage,
    /// Everything else the rule places (setup, landing, other subagents).
    Other,
    /// What the rule cannot place, and the remainder against the recorded
    /// totals.
    Unattributed,
}

impl Stage {
    /// Every stage, in report order.
    pub const ALL: [Stage; 8] = [
        Stage::Planning,
        Stage::PlanReview,
        Stage::Implementation,
        Stage::Verification,
        Stage::CodeReview,
        Stage::Triage,
        Stage::Other,
        Stage::Unattributed,
    ];

    /// The stage's key (`plan_review`).
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Planning => "planning",
            Stage::PlanReview => "plan_review",
            Stage::Implementation => "implementation",
            Stage::Verification => "verification",
            Stage::CodeReview => "code_review",
            Stage::Triage => "triage",
            Stage::Other => "other",
            Stage::Unattributed => "unattributed",
        }
    }
}

/// Token counts by class.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tokens {
    /// Uncached input.
    pub input: f64,
    /// Output.
    pub output: f64,
    /// Cache reads.
    pub cache_read: f64,
    /// Cache writes, both durations.
    pub cache_write: f64,
}

impl Tokens {
    /// Every class summed.
    pub fn total(&self) -> f64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
    }

    fn minus(&self, o: &Tokens) -> Tokens {
        Tokens {
            input: self.input - o.input,
            output: self.output - o.output,
            cache_read: self.cache_read - o.cache_read,
            cache_write: self.cache_write - o.cache_write,
        }
    }
}

impl From<&TokenUsage> for Tokens {
    #[allow(clippy::cast_precision_loss)]
    fn from(u: &TokenUsage) -> Self {
        Tokens {
            input: u.input as f64,
            output: u.output as f64,
            cache_read: u.cache_read as f64,
            cache_write: u.cache_write() as f64,
        }
    }
}

fn input_str<'a>(t: &'a ToolUse, key: &str) -> &'a str {
    t.input
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
}

/// The stage of workflow `name` (with or without a plugin prefix).
fn workflow_stage(name: &str) -> Stage {
    match LaneWorkflow::named(name) {
        LaneWorkflow::PlanReview => Stage::PlanReview,
        LaneWorkflow::CodeReview => Stage::CodeReview,
        LaneWorkflow::Estimate | LaneWorkflow::Other => Stage::Other,
    }
}

fn is_rdm_effort(t: &ToolUse) -> bool {
    bare(input_str(t, "subagent_type")).starts_with("rdm-effort-")
}

/// Every request `report` counts, with its stage by the module's rule: the
/// main source's requests first, in order, then every other source's.
pub fn attribute(report: &SessionReport) -> Vec<(Stage, &RequestUsage)> {
    // The stage of every main-thread `Agent` call, by its tool_use id.
    let mut agent_stage: HashMap<&str, Stage> = HashMap::new();
    let mut out = Vec::new();
    for source in report.sources.iter().filter(|s| s.kind == SourceKind::Main) {
        let mut current = Stage::Other;
        // Whether the current phase had a code review.
        let mut reviewed = false;
        // Whether the `roadmap` skill's work is still open.
        let mut dividing = false;
        for request in &source.requests {
            for tu in &request.tool_uses {
                match tu.name.as_str() {
                    "Agent" if is_rdm_effort(tu) => {
                        let stage = if input_str(tu, "prompt").contains("plan create") {
                            Stage::Planning
                        } else if reviewed {
                            Stage::Triage
                        } else {
                            Stage::Implementation
                        };
                        agent_stage.insert(&tu.id, stage);
                        current = stage;
                    }
                    "Agent" => {
                        agent_stage.insert(&tu.id, Stage::Other);
                    }
                    "Workflow" => {
                        let stage = workflow_stage(input_str(tu, "name"));
                        if stage == Stage::CodeReview {
                            reviewed = true;
                        }
                        current = stage;
                    }
                    "Bash" => {
                        let command = input_str(tu, "command");
                        if command.contains("verify run") {
                            current = Stage::Verification;
                        }
                        if command.contains("phase update") && command.contains("--status done") {
                            reviewed = false;
                        }
                    }
                    "Skill" => match bare(input_str(tu, "skill")) {
                        "land" | "rdm-land" => current = Stage::Other,
                        "roadmap" | "rdm-roadmap" => {
                            current = Stage::Planning;
                            dividing = true;
                        }
                        "dispatch-phase" | "rdm-dispatch-phase" if dividing => {
                            current = Stage::Other;
                            dividing = false;
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            out.push((current, request));
        }
    }
    let stage_of = |source: &SourceReport| match source.kind {
        SourceKind::Main => None,
        SourceKind::Agent => Some(
            source
                .anchor_tool_use_id
                .as_deref()
                .and_then(|id| agent_stage.get(id).copied())
                .unwrap_or(Stage::Unattributed),
        ),
        SourceKind::WorkflowAgent => Some(
            source
                .workflow_name
                .as_deref()
                .map_or(Stage::Unattributed, workflow_stage),
        ),
    };
    for source in &report.sources {
        if let Some(stage) = stage_of(source) {
            out.extend(source.requests.iter().map(|r| (stage, r)));
        }
    }
    out
}

/// The prices a run's usage is reported at: one [`ModelPrice`] per model.
#[derive(Debug, Clone, PartialEq)]
pub struct Pricing {
    models: Vec<ModelPrice>,
    recorded: bool,
}

impl Pricing {
    /// The prices `models` a run read before it started and recorded.
    pub fn recorded(models: Vec<ModelPrice>) -> Self {
        Self {
            models,
            recorded: true,
        }
    }

    /// The price in the model file at `path` as it is now, for a run whose
    /// record holds no prices; `None` when the file does not exist.
    ///
    /// # Errors
    ///
    /// When it exists but cannot be read or parsed, naming it.
    pub fn from_file(path: &Path) -> Result<Option<Self>, String> {
        Ok(ModelPrice::read(path)?.map(|price| Self {
            models: vec![price],
            recorded: false,
        }))
    }

    /// Whether the prices are the run's own ([`Pricing::recorded`]) rather
    /// than whatever its model file says today.
    pub fn is_recorded(&self) -> bool {
        self.recorded
    }

    /// `usage`'s dollars at `model`'s own prices; `None` for a model without
    /// a price, never the price of another.
    pub fn cost(&self, model: &str, usage: &TokenUsage) -> Option<f64> {
        self.models
            .iter()
            .find(|m| m.names(model))
            .map(|m| m.cost(usage))
    }
}

/// The share of a checkpoint one stage has, or one model within a stage.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageUsage {
    /// Its dollars. For a stage, the sum of its priced requests, and `None`
    /// when the run has no price at all; for a model, `None` when that model
    /// has no price.
    pub cost_usd: Option<f64>,
    /// Its tokens.
    pub tokens: Tokens,
}

/// A checkpoint's usage per [`Stage`]; every stage is present.
#[derive(Debug, Clone, PartialEq)]
pub struct Breakdown {
    stages: BTreeMap<Stage, StageUsage>,
    models: BTreeMap<(Stage, String), StageUsage>,
}

impl Breakdown {
    /// The usage of `stage`.
    pub fn get(&self, stage: Stage) -> StageUsage {
        self.stages.get(&stage).copied().unwrap_or_default()
    }

    /// The traced usage of each model in each stage that has any. Its
    /// [`Stage::Unattributed`] entries are the requests no rule places, not
    /// the remainder [`Breakdown::reconcile`] puts there.
    pub fn models(&self) -> &BTreeMap<(Stage, String), StageUsage> {
        &self.models
    }

    /// The attributed sums of the sessions `reports` ([`attribute`]), priced
    /// with `pricing`.
    pub fn attributed(reports: &[SessionReport], pricing: Option<&Pricing>) -> Self {
        let mut sums: BTreeMap<Stage, (f64, Tokens)> = BTreeMap::new();
        let mut models: BTreeMap<(Stage, String), StageUsage> = BTreeMap::new();
        for (stage, r) in reports.iter().flat_map(attribute) {
            let tokens = Tokens::from(&r.usage);
            let cost = pricing.and_then(|p| p.cost(&r.model, &r.usage));
            let e = sums.entry(stage).or_default();
            e.1.add(&tokens);
            e.0 += cost.unwrap_or(0.0);
            // Claude Code's own messages (model `<synthetic>`) have no usage.
            if tokens.total() > 0.0 {
                let m = models.entry((stage, r.model.clone())).or_default();
                m.tokens.add(&tokens);
                if let Some(c) = cost {
                    *m.cost_usd.get_or_insert(0.0) += c;
                }
            }
        }
        Self {
            models,
            stages: Stage::ALL
                .iter()
                .map(|&s| {
                    let (cost, tokens) = sums.get(&s).copied().unwrap_or_default();
                    (
                        s,
                        StageUsage {
                            cost_usd: pricing.map(|_| cost),
                            tokens,
                        },
                    )
                })
                .collect(),
        }
    }

    /// The checkpoint's breakdown against its recorded cost and tokens: every
    /// named stage keeps what `attributed` gave it (nothing without a trace),
    /// and [`Stage::Unattributed`] is the recorded totals minus the named
    /// stages, signed. Without `priced`, every stage's dollars are `None`.
    pub fn reconcile(
        attributed: Option<&Breakdown>,
        recorded_cost: f64,
        recorded: &Tokens,
        priced: bool,
    ) -> Self {
        let mut stages = BTreeMap::new();
        let (mut cost, mut tokens) = (0.0, Tokens::default());
        for s in Stage::ALL.into_iter().filter(|&s| s != Stage::Unattributed) {
            let u = attributed.map(|b| b.get(s)).unwrap_or_default();
            cost += u.cost_usd.unwrap_or(0.0);
            tokens.add(&u.tokens);
            stages.insert(
                s,
                StageUsage {
                    cost_usd: priced.then_some(u.cost_usd.unwrap_or(0.0)),
                    tokens: u.tokens,
                },
            );
        }
        stages.insert(
            Stage::Unattributed,
            StageUsage {
                cost_usd: priced.then_some(recorded_cost - cost),
                tokens: recorded.minus(&tokens),
            },
        );
        Self {
            stages,
            models: attributed.map(|b| b.models.clone()).unwrap_or_default(),
        }
    }
}

/// The attributed usage of the checkpoint at `dir`
/// ([`Breakdown::attributed`] over every session core reaps from its
/// [`PROJECTS_DIR`]); `None` when it has no [`PROJECTS_DIR`].
///
/// # Errors
///
/// When core cannot list a directory of the tree or read a main transcript,
/// naming the projects directory.
pub fn read_checkpoint(dir: &Path, pricing: Option<&Pricing>) -> Result<Option<Breakdown>, String> {
    let projects = dir.join(PROJECTS_DIR);
    if !projects.is_dir() {
        return Ok(None);
    }
    let src = FsTranscriptSource::new(projects.clone());
    let reports = list_sessions(&src)
        .and_then(|sessions| {
            sessions
                .iter()
                .map(|location| reap_session(&src, location))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|e| format!("cannot read the traces under {}: {e}", projects.display()))?;
    Ok(Some(Breakdown::attributed(&reports, pricing)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_transcript::transcript::{MemoryTranscriptSource, locate_session};
    use serde_json::json;

    const MODEL: &str = "claude-test-1";

    /// A model file pricing input 4, output 20, cache read 0.2, 5-minute
    /// cache write 5 USD/MTok.
    const MODEL_FILE: &str = "internal_name: claude-test-1\nprovider: anthropic\naliases:\n  - \
                              test-1\npricing:\n  input: 4\n  output: 20\n  cache_read: 0.20\n  \
                              cache_write: 5.00\n";

    fn pricing() -> Pricing {
        Pricing::recorded(vec![ModelPrice::parse(MODEL_FILE).expect("model file")])
    }

    /// A tool call: `(id, name, input)`.
    type Call = (&'static str, &'static str, serde_json::Value);

    /// An assistant line of request `id` on `model`, with `input` input
    /// tokens and the calls `calls`.
    fn model_line(id: &str, model: &str, input: u64, calls: &[Call]) -> String {
        let content: Vec<serde_json::Value> = calls
            .iter()
            .map(|(id, name, input)| {
                json!({ "type": "tool_use", "id": id, "name": name, "input": input })
            })
            .collect();
        json!({
            "type": "assistant",
            "requestId": id,
            "timestamp": "2026-01-01T00:00:00Z",
            "message": {
                "id": format!("msg_{id}"), "model": model, "content": content,
                "usage": { "input_tokens": input },
            },
        })
        .to_string()
    }

    /// [`model_line`] on the priced model.
    fn line(id: &str, input: u64, calls: &[Call]) -> String {
        model_line(id, MODEL, input, calls)
    }

    /// An `rdm-effort` `Agent` call `id` with `prompt`.
    fn rdm_agent(id: &'static str, prompt: &str) -> Call {
        (
            id,
            "Agent",
            json!({ "subagent_type": "rdm:rdm-effort-medium", "prompt": prompt }),
        )
    }

    /// An in-memory projects tree holding session `s` under `-w`.
    struct Tree(MemoryTranscriptSource);

    impl Tree {
        fn new(main: &[String]) -> Self {
            Tree(MemoryTranscriptSource::new().with_file("-w/s.jsonl", main.join("\n")))
        }

        /// Adds `Agent` subagent `id` with its meta (none when `None`).
        fn agent(self, id: &str, meta: Option<serde_json::Value>, lines: &[String]) -> Self {
            let mut src = self.0.with_file(
                &format!("-w/s/subagents/agent-{id}.jsonl"),
                lines.join("\n"),
            );
            if let Some(meta) = meta {
                src = src.with_file(
                    &format!("-w/s/subagents/agent-{id}.meta.json"),
                    meta.to_string(),
                );
            }
            Tree(src)
        }

        /// Adds agent `id` of workflow run `wf_<run>`, with a sidecar naming
        /// the run `name` (no sidecar when `None`).
        fn workflow(self, run: &str, name: Option<&str>, id: &str, lines: &[String]) -> Self {
            let mut src = self.0.with_file(
                &format!("-w/s/subagents/workflows/wf_{run}/agent-{id}.jsonl"),
                lines.join("\n"),
            );
            if let Some(name) = name {
                src = src.with_file(
                    &format!("-w/s/workflows/wf_{run}.json"),
                    json!({ "runId": format!("wf_{run}"), "workflowName": name }).to_string(),
                );
            }
            Tree(src)
        }

        fn reap(&self) -> SessionReport {
            let location = locate_session(&self.0, "s").expect("locate");
            reap_session(&self.0, &location).expect("reap")
        }
    }

    fn meta(tool_use_id: &str, parent: Option<&str>) -> Option<serde_json::Value> {
        Some(json!({
            "agentType": "rdm:rdm-effort-medium",
            "toolUseId": tool_use_id,
            "parentAgentId": parent,
        }))
    }

    fn stages_by_id(report: &SessionReport) -> BTreeMap<String, Stage> {
        attribute(report)
            .into_iter()
            .map(|(s, r)| (r.request_id.clone(), s))
            .collect()
    }

    /// The dispatch-phase sequence of the main thread, one request each.
    fn dispatch_main() -> Vec<String> {
        vec![
            line("m01", 1, &[]),
            line(
                "m02",
                1,
                &[("s1", "Skill", json!({ "skill": "rdm:dispatch-phase" }))],
            ),
            line(
                "m03",
                1,
                &[rdm_agent(
                    "a-plan",
                    "Write the plan; run rdm plan create ...",
                )],
            ),
            line("m04", 1, &[]),
            line(
                "m05",
                1,
                &[(
                    "w1",
                    "Workflow",
                    json!({ "name": "rdm:rdm-wf-plan-review" }),
                )],
            ),
            line(
                "m06",
                1,
                &[rdm_agent("a-impl", "Implement the approved plan.")],
            ),
            line(
                "m07",
                1,
                &[(
                    "b1",
                    "Bash",
                    json!({ "command": "rdm verify run --item phase/x/phase-1 --project p" }),
                )],
            ),
            line(
                "m08",
                1,
                &[("b2", "Bash", json!({ "command": "git log --oneline" }))],
            ),
            line(
                "m09",
                1,
                &[(
                    "w2",
                    "Workflow",
                    json!({ "name": "rdm-wf-review-refute-fix" }),
                )],
            ),
            line("m10", 1, &[]),
            line("m11", 1, &[rdm_agent("a-fix", "Fix the review comments.")]),
            line(
                "m12",
                1,
                &[(
                    "w3",
                    "Workflow",
                    json!({ "name": "rdm:rdm-wf-review-refute-fix" }),
                )],
            ),
            line("m13", 1, &[("s2", "Skill", json!({ "skill": "rdm:land" }))]),
            line(
                "m14",
                1,
                &[(
                    "a-explore",
                    "Agent",
                    json!({ "subagent_type": "Explore", "prompt": "look" }),
                )],
            ),
        ]
    }

    #[test]
    fn main_thread_requests_take_the_most_recently_opened_stage() {
        use Stage::*;
        let got = stages_by_id(&Tree::new(&dispatch_main()).reap());
        let want: BTreeMap<String, Stage> = [
            ("m01", Other),
            ("m02", Other),
            ("m03", Planning),
            ("m04", Planning),
            ("m05", PlanReview),
            ("m06", Implementation),
            ("m07", Verification),
            ("m08", Verification),
            ("m09", CodeReview),
            ("m10", CodeReview),
            ("m11", Triage),
            ("m12", CodeReview),
            ("m13", Other),
            ("m14", Other),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        assert_eq!(got, want);
    }

    /// A `Skill` call `id` of `skill`.
    fn skill(id: &'static str, skill: &str) -> Call {
        (id, "Skill", json!({ "skill": skill }))
    }

    /// A code-review `Workflow` call `id`.
    fn code_review(id: &'static str) -> Call {
        (
            id,
            "Workflow",
            json!({ "name": "rdm:rdm-wf-review-refute-fix" }),
        )
    }

    /// A `Bash` call `id` of `command`.
    fn bash(id: &'static str, command: &str) -> Call {
        (id, "Bash", json!({ "command": command }))
    }

    /// The main thread making `calls`, one request each, under the call's id.
    fn one_request_each(calls: &[Call]) -> Vec<String> {
        calls
            .iter()
            .map(|call| line(call.0, 1, std::slice::from_ref(call)))
            .collect()
    }

    const DONE_1: &str = "rdm phase update 1 --status done --commit abc123 --no-edit \
                          --roadmap cp-1 --project bench";

    #[test]
    fn each_phase_of_a_session_has_its_own_implementation_and_rework() {
        use Stage::*;
        let main = one_request_each(&[
            skill("dispatch-1", "rdm:dispatch-phase"),
            rdm_agent("plan-1", "Write the plan; run rdm plan create ..."),
            rdm_agent("implement-1", "Implement the approved plan."),
            code_review("review-1"),
            rdm_agent("rework-1", "Fix the review comments."),
            code_review("re-review-1"),
            skill("land-1", "rdm:land"),
            bash("done-1", DONE_1),
            skill("dispatch-2", "rdm:dispatch-phase"),
            rdm_agent("plan-2", "Write the plan; run rdm plan create ..."),
            rdm_agent("implement-2", "Implement the approved plan."),
            code_review("review-2"),
            rdm_agent("rework-2", "Fix the review comments."),
            code_review("re-review-2"),
            skill("land-2", "rdm:land"),
        ]);
        let mut tree = Tree::new(&main);
        for call in ["implement-1", "rework-1", "implement-2", "rework-2"] {
            let request = line(&format!("{call}-agent"), 1, &[]);
            tree = tree.agent(call, meta(call, None), &[request]);
        }
        let got = stages_by_id(&tree.reap());
        for (id, want) in [
            ("dispatch-1", Other),
            ("plan-1", Planning),
            ("implement-1", Implementation),
            ("implement-1-agent", Implementation),
            ("review-1", CodeReview),
            ("rework-1", Triage),
            ("rework-1-agent", Triage),
            ("re-review-1", CodeReview),
            ("land-1", Other),
            ("done-1", Other),
            ("dispatch-2", Other),
            ("plan-2", Planning),
            ("implement-2", Implementation),
            ("implement-2-agent", Implementation),
            ("review-2", CodeReview),
            ("rework-2", Triage),
            ("rework-2-agent", Triage),
            ("re-review-2", CodeReview),
            ("land-2", Other),
        ] {
            assert_eq!(got[id], want, "{id}");
        }
    }

    #[test]
    fn a_reviewed_phase_is_reworked_until_it_is_marked_done() {
        for between in [
            skill("x", "rdm:dispatch-phase"),
            rdm_agent("x", "Plan it anew; run rdm plan create ..."),
            // A landing that aborts, or is called while a review still runs.
            skill("x", "rdm:land"),
            bash("x", "rdm phase update 1 --status in-progress --no-edit"),
            bash("x", "rdm task list --status done"),
        ] {
            let ctx = format!("{between:?}");
            let report = Tree::new(&one_request_each(&[
                code_review("review"),
                between,
                rdm_agent("next", "Implement the approved plan."),
            ]))
            .reap();
            assert_eq!(stages_by_id(&report)["next"], Stage::Triage, "{ctx}");
        }
    }

    #[test]
    fn the_roadmap_skill_is_planning_until_the_dispatch_after_it() {
        use Stage::*;
        for prefix in ["rdm:", "rdm-"] {
            let named = |id, name: &str| skill(id, &format!("{prefix}{name}"));
            let report = Tree::new(&one_request_each(&[
                bash("setup", "git init -b main"),
                named("roadmap", "roadmap"),
                bash("create", "rdm phase create parser --number 1"),
                named("dispatch", "dispatch-phase"),
                bash("worktree", "rdm worktree add cp-1"),
                rdm_agent("implement", "Implement the approved plan."),
                named("reload", "dispatch-phase"),
            ]))
            .reap();
            let got = stages_by_id(&report);
            for (id, want) in [
                ("setup", Other),
                ("roadmap", Planning),
                ("create", Planning),
                ("dispatch", Other),
                ("worktree", Other),
                ("implement", Implementation),
                ("reload", Implementation),
            ] {
                assert_eq!(got[id], want, "{prefix}: {id}");
            }
        }
    }

    #[test]
    fn subagents_take_their_anchoring_calls_stage() {
        use Stage::*;
        let report = Tree::new(&dispatch_main())
            .agent("plan", meta("a-plan", None), &[line("p1", 1, &[])])
            .agent("impl", meta("a-impl", None), &[line("i1", 1, &[])])
            .agent(
                "fix",
                meta("a-fix", None),
                &[line(
                    "f1",
                    1,
                    &[("a-nested", "Agent", json!({ "subagent_type": "Explore" }))],
                )],
            )
            // Nested: anchored through its parent to the main-thread call.
            .agent(
                "nested",
                meta("a-nested", Some("fix")),
                &[line("n1", 1, &[])],
            )
            .agent("explore", meta("a-explore", None), &[line("e1", 1, &[])])
            .agent("unknown", meta("a-unknown", None), &[line("u1", 1, &[])])
            .agent("nometa", None, &[line("u2", 1, &[])])
            .reap();
        let got = stages_by_id(&report);
        for (id, want) in [
            ("p1", Planning),
            ("i1", Implementation),
            ("f1", Triage),
            ("n1", Triage),
            ("e1", Other),
            ("u1", Unattributed),
            ("u2", Unattributed),
        ] {
            assert_eq!(got[id], want, "{id}");
        }
    }

    #[test]
    fn workflow_agents_take_their_runs_workflow() {
        use Stage::*;
        let report = Tree::new(&[line("m", 1, &[])])
            .workflow("1", Some("rdm-wf-plan-review"), "a", &[line("w1", 1, &[])])
            .workflow(
                "2",
                Some("rdm-wf-review-refute-fix"),
                "a",
                &[line("w2", 1, &[])],
            )
            .workflow("3", Some("rdm-wf-estimate"), "a", &[line("w3", 1, &[])])
            .workflow("4", None, "a", &[line("w4", 1, &[])])
            .reap();
        let got = stages_by_id(&report);
        assert_eq!(
            [&got["w1"], &got["w2"], &got["w3"], &got["w4"]],
            [&PlanReview, &CodeReview, &Other, &Unattributed]
        );
    }

    #[test]
    fn a_request_streamed_over_several_lines_counts_once_at_its_last_usage() {
        let report = Tree::new(&[
            line("x", 10, &[]),
            line("x", 30, &[rdm_agent("a1", "Implement.")]),
            line("y", 5, &[]),
        ])
        .reap();
        let b = Breakdown::attributed(&[report], None);
        assert_eq!(b.get(Stage::Implementation).tokens.input, 35.0);
        assert_eq!(b.get(Stage::Other).tokens.input, 0.0);
        assert_eq!(b.get(Stage::Implementation).cost_usd, None);
    }

    #[test]
    fn dollars_price_both_cache_write_durations_and_skip_unknown_models() {
        let p = pricing();
        let u = TokenUsage {
            input: 1_000_000,
            output: 100_000,
            cache_read: 10_000_000,
            cache_write_5m: 200_000,
            cache_write_1h: 500_000,
        };
        // 4 + 2 + 2 + 1 + 0.5 * 4 * 2 = 13.
        assert_eq!(p.cost("claude-test-1", &u), Some(13.0));
        assert_eq!(p.cost("test-1", &u), Some(13.0));
        assert_eq!(p.cost("claude-other", &u), None);

        let report = Tree::new(&[
            line("a", 1_000_000, &[]),
            model_line("z", "claude-other", 1_000_000, &[]),
        ])
        .reap();
        let b = Breakdown::attributed(&[report], Some(&p));
        let other = b.get(Stage::Other);
        assert_eq!(other.tokens.input, 2_000_000.0);
        assert_eq!(other.cost_usd, Some(4.0));
        assert_eq!(b.get(Stage::Planning).cost_usd, Some(0.0));
        let models: Vec<_> = b
            .models()
            .iter()
            .map(|((s, m), u)| (*s, m.as_str(), u.tokens.input, u.cost_usd))
            .collect();
        assert_eq!(
            models,
            [
                (Stage::Other, "claude-other", 1_000_000.0, None),
                (Stage::Other, MODEL, 1_000_000.0, Some(4.0)),
            ]
        );
    }

    #[test]
    fn a_message_without_usage_is_no_model_of_its_stage() {
        let report = Tree::new(&[line("a", 5, &[]), model_line("s", "<synthetic>", 0, &[])]).reap();
        let b = Breakdown::attributed(&[report], None);
        let models: Vec<_> = b.models().keys().map(|(_, m)| m.as_str()).collect();
        assert_eq!(models, [MODEL]);
    }

    #[test]
    fn each_model_is_priced_at_its_own_rates() {
        let price =
            |name: &str, input: f64, output: f64, cache_read: f64, cache_write: f64| ModelPrice {
                internal_name: Some(name.to_owned()),
                aliases: vec![format!("{name}-alias")],
                input,
                output,
                cache_read,
                cache_write,
            };
        let p = Pricing::recorded(vec![
            price("big", 4.0, 20.0, 0.5, 5.0),
            price("mid", 2.0, 10.0, 0.25, 2.5),
            price("top", 8.0, 40.0, 1.0, 10.0),
        ]);
        let u = TokenUsage {
            input: 1_000_000,
            output: 100_000,
            cache_read: 4_000_000,
            cache_write_5m: 200_000,
            cache_write_1h: 500_000,
        };
        // big: 4 + 2 + 2 + 1 + 0.5 * 4 * 2; mid is half of it, top twice.
        assert_eq!(p.cost("big", &u), Some(13.0));
        assert_eq!(p.cost("mid", &u), Some(6.5));
        assert_eq!(p.cost("mid-alias", &u), Some(6.5));
        assert_eq!(p.cost("top", &u), Some(26.0));
        assert_eq!(p.cost("claude-other", &u), None);
    }

    #[test]
    fn the_remainder_against_the_recorded_totals_is_unattributed() {
        let p = pricing();
        // 1M input in other ($4), 1M input in planning ($4).
        let report = Tree::new(&[
            line("a", 1_000_000, &[]),
            line("b", 1_000_000, &[rdm_agent("a1", "rdm plan create")]),
        ])
        .reap();
        let attributed = Breakdown::attributed(&[report], Some(&p));
        // The recorded totals add an untraced model's 500 input, 300 output
        // tokens and $0.25.
        let recorded = Tokens {
            input: 2_000_500.0,
            output: 300.0,
            cache_read: 0.0,
            cache_write: 0.0,
        };
        let b = Breakdown::reconcile(Some(&attributed), 8.25, &recorded, true);
        assert_eq!(b.get(Stage::Planning).cost_usd, Some(4.0));
        assert_eq!(b.get(Stage::Other).cost_usd, Some(4.0));
        let u = b.get(Stage::Unattributed);
        assert_eq!(u.cost_usd, Some(0.25));
        assert_eq!(
            u.tokens,
            Tokens {
                input: 500.0,
                output: 300.0,
                cache_read: 0.0,
                cache_write: 0.0
            }
        );
        let total: f64 = Stage::ALL
            .iter()
            .map(|&s| b.get(s).cost_usd.expect("priced"))
            .sum();
        assert_eq!(total, 8.25);

        // No trace: everything is unattributed. No prices: no dollars.
        let none = Breakdown::reconcile(None, 8.25, &recorded, true);
        assert_eq!(none.get(Stage::Unattributed).cost_usd, Some(8.25));
        assert_eq!(none.get(Stage::Unattributed).tokens, recorded);
        assert_eq!(none.get(Stage::Planning).cost_usd, Some(0.0));
        let unpriced = Breakdown::reconcile(Some(&attributed), 8.25, &recorded, false);
        assert!(
            Stage::ALL
                .iter()
                .all(|&s| unpriced.get(s).cost_usd.is_none())
        );
        assert_eq!(unpriced.get(Stage::Planning).tokens.input, 1_000_000.0);
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }

    /// An assistant line with `hour` 1-hour and 100 5-minute cache writes.
    fn cached_line(id: &str, input: u64, hour: u64, tools: serde_json::Value) -> String {
        json!({
            "type": "assistant",
            "requestId": id,
            "timestamp": "2026-01-01T00:00:00Z",
            "message": {
                "id": format!("msg_{id}"), "model": MODEL, "content": tools,
                "usage": {
                    "input_tokens": input, "output_tokens": 0,
                    "cache_read_input_tokens": 0, "cache_creation_input_tokens": hour + 100,
                    "cache_creation": { "ephemeral_1h_input_tokens": hour,
                                        "ephemeral_5m_input_tokens": 100 },
                },
            },
        })
        .to_string()
    }

    #[test]
    fn a_trace_tree_is_read_and_attributed() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let project = tmp.path().join(PROJECTS_DIR).join("-workspace");
        let session = project.join("s1");
        let main_lines = [
            json!({ "type": "user", "message": { "content": "go" } }).to_string(),
            "not json".to_owned(),
            cached_line(
                "m1",
                10,
                0,
                json!([{ "type": "tool_use", "id": "t-plan", "name": "Agent",
                         "input": { "subagent_type": "rdm-effort-low", "prompt": "rdm plan create" } }]),
            ),
            cached_line(
                "m2",
                20,
                0,
                json!([{ "type": "tool_use", "id": "t-wf", "name": "Workflow",
                         "input": { "name": "rdm:rdm-wf-plan-review" } }]),
            ),
        ];
        write(&project.join("s1.jsonl"), &main_lines.join("\n"));
        write(
            &session.join("subagents/agent-a1.jsonl"),
            &cached_line("p1", 100, 1000, json!([])),
        );
        let meta = session.join("subagents/agent-a1.meta.json");
        write(
            &meta,
            r#"{"agentType":"rdm:rdm-effort-low","toolUseId":"t-plan"}"#,
        );
        write(
            &session.join("subagents/workflows/wf_1/agent-b1.jsonl"),
            &cached_line("r1", 1000, 0, json!([])),
        );
        write(
            &session.join("workflows/wf_1.json"),
            r#"{"runId":"wf_1","workflowName":"rdm-wf-plan-review"}"#,
        );
        write(
            &session.join("subagents/workflows/wf_2/agent-c1.jsonl"),
            &cached_line("q1", 7, 0, json!([])),
        );
        // Not a session's trace: the plan-repo snapshots beside it.
        write(&project.join("rdm-plan/000001.tar"), "tar");

        let b = read_checkpoint(tmp.path(), Some(&pricing()))
            .expect("read")
            .expect("trace");
        let planning = b.get(Stage::Planning);
        assert_eq!(planning.tokens.input, 110.0);
        assert_eq!(planning.tokens.cache_write, 1200.0);
        // (110 * 4 + 200 * 5 + 1000 * 8) / 1e6.
        assert_eq!(planning.cost_usd, Some(9440.0 / 1_000_000.0));
        assert_eq!(b.get(Stage::PlanReview).tokens.input, 1020.0);
        assert_eq!(b.get(Stage::Unattributed).tokens.input, 7.0);

        assert_eq!(read_checkpoint(&tmp.path().join("none"), None), Ok(None));

        // A meta that does not parse leaves its subagent unanchored, so its
        // usage is unattributed instead of failing the checkpoint.
        write(&meta, "{not json");
        let b = read_checkpoint(tmp.path(), None)
            .expect("read")
            .expect("trace");
        assert_eq!(b.get(Stage::Planning).tokens.input, 10.0);
        assert_eq!(b.get(Stage::Unattributed).tokens.input, 107.0);
    }

    #[test]
    fn a_model_file_that_does_not_parse_is_named() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            Pricing::from_file(&tmp.path().join("missing.yaml")),
            Ok(None)
        );
        let bad = tmp.path().join("m.yaml");
        std::fs::write(&bad, "internal_name: x\n").expect("write");
        let e = Pricing::from_file(&bad).expect_err("no pricing");
        assert!(e.contains(&bad.display().to_string()), "{e}");
    }
}
