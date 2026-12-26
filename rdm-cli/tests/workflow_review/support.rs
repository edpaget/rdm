//! Review-specific scaffolding for the review workflow tests: where the
//! review sources live, the review-core host wrapper [`Js`], the planted
//! finder/refuter agent, the kinds of finding in both modes, label parsing and
//! survivor lookups. The generic
//! half (failure model, the recording scripted agent) is
//! `rdm-cli/tests/common/workflow_support.rs`, re-exported here.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;

use rdm_devtools::workflow::{Host, JsError};
use serde_json::{Value, json};

pub use crate::workflow_support::*;

/// The canonical review core.
pub const REVIEW_LIB: &str = ".claude/workflows/lib/review.mjs";
/// The plan-review driver module (imports the review core).
pub const PLAN_LIB: &str = ".claude/workflows/lib/plan-review.mjs";
/// The standalone review engine.
pub const REVIEW_ENGINE: &str = ".claude/workflows/rdm-wf-review-refute-fix.js";
/// The standalone plan-review engine.
pub const PLAN_ENGINE: &str = ".claude/workflows/rdm-wf-plan-review.js";
/// The engine's shipped (embedded template) copy.
pub const REVIEW_ENGINE_TEMPLATE: &str =
    "rdm-ext-agent-config/src/templates/workflows/rdm-wf-review-refute-fix.js";

/// A started host with the review core imported.
pub struct Js {
    /// The underlying host (for registering callbacks and raw calls).
    pub host: Host,
    review: Value,
    plan: Option<Value>,
    plan_path: PathBuf,
}

impl Js {
    /// Starts a host and imports `lib`'s review core.
    pub fn open(lib: &Lib) -> Result<Self, Failure> {
        let mut host = Host::start_default()?;
        let review = load(host.import(&lib.path(REVIEW_LIB)))?;
        Ok(Self {
            host,
            review,
            plan: None,
            plan_path: lib.path(PLAN_LIB),
        })
    }

    /// An export of the review core.
    pub fn get(&mut self, name: &str) -> Result<Value, Failure> {
        Ok(self.host.export(&self.review, name)?)
    }

    /// Calls an export of the review core; a JavaScript throw is a failure.
    pub fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, Failure> {
        Ok(self.host.call_export(&self.review, name, args)?)
    }

    /// Calls an export of the review core, returning a JavaScript throw as a
    /// value for the scenario to inspect.
    pub fn try_call(
        &mut self,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Result<Value, JsError>, Failure> {
        split(self.host.call_export(&self.review, name, args))
    }

    fn plan_module(&mut self) -> Result<Value, Failure> {
        if self.plan.is_none() {
            self.plan = Some(load(self.host.import(&self.plan_path))?);
        }
        Ok(self.plan.clone().unwrap_or(Value::Null))
    }

    /// Calls an export of the plan-review module.
    pub fn plan_call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, Failure> {
        let m = self.plan_module()?;
        Ok(self.host.call_export(&m, name, args)?)
    }

    /// Like [`Js::plan_call`], returning a JavaScript throw as a value.
    pub fn plan_try_call(
        &mut self,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Result<Value, JsError>, Failure> {
        let m = self.plan_module()?;
        split(self.host.call_export(&m, name, args))
    }

    /// Runs `buildReviewPipeline(mode, deps)(ctx)` with `agent` installed as
    /// the fake agent and a recording `log`.
    pub fn review(
        &mut self,
        mode: &str,
        agent: &Agent,
        ctx: Value,
    ) -> Result<Result<Value, JsError>, Failure> {
        let deps = agent.install(&mut self.host);
        let run = match self.try_call("buildReviewPipeline", vec![json!(mode), deps])? {
            Ok(run) => run,
            Err(e) => return Ok(Err(e)),
        };
        split(self.host.call(&run, vec![ctx]))
    }

    /// A code review whose refuters may run things: [`Js::review_ok`] with a
    /// worktree that nothing happens in.
    pub fn code_review(&mut self, agent: &Agent, ctx: Value) -> Result<Value, Failure> {
        let mut deps = agent.install(&mut self.host);
        let mut nothing = |value: Value| self.host.register_fn(move |_| Ok(value.clone()));
        deps["worktree"] = json!({
            "create": nothing(json!({})), "reset": nothing(json!({})), "remove": nothing(json!({})),
        });
        let run = self.call("buildReviewPipeline", vec![json!("code"), deps])?;
        Ok(self.host.call(&run, vec![ctx])?)
    }

    /// [`Js::review`], treating a rejection as a failure.
    pub fn review_ok(&mut self, mode: &str, agent: &Agent, ctx: Value) -> Result<Value, Failure> {
        self.review(mode, agent, ctx)?.map_err(Failure::Js)
    }
}

impl Agent {
    /// The common fixture: finder `find:<mode>:<dim>` returns
    /// `{ findings: findings[dim] or [] }`, and a refuter answers its bundle with
    /// [`bundle_reply`].
    pub fn planted(findings: Value, verdicts: Value) -> Self {
        Self::scripted(move |call| planted_reply(&findings, &verdicts, call))
    }

    /// Finding ids handed to every refuter dispatched, in arrival order.
    pub fn refuted_ids(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .flat_map(|c| match parse_label(&c.label) {
                Label::Refute { .. } => listed(&c)
                    .iter()
                    .map(|f| f["id"].as_str().unwrap_or_default().to_owned())
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    }
}

/// The [`Agent::planted`] reply rule.
pub fn planted_reply(findings: &Value, verdicts: &Value, call: &AgentCall) -> Reply {
    match parse_label(&call.label) {
        Label::Find { dim, .. } => {
            let own =
                json!({ "findings": findings.get(&dim).cloned().unwrap_or_else(|| json!([])) });
            // This reviewer owes a table too; a document may state no criteria.
            let table = json!({ "ac": [] });
            Reply::Value(if dim == "acceptance-criteria" {
                merge(&[own, table])
            } else {
                own
            })
        }
        Label::Refute { .. } => bundle_reply(verdicts, call),
        // No consolidator scripted → the pipeline fails open to singletons,
        // i.e. the pre-consolidation behaviour, so every existing scenario
        // keeps its survivors.
        Label::Consolidate { .. } => Reply::Null,
        // An unscripted cross-provider finder behaves like a gateway that
        // rejected its model id: `agent()` resolves `null`.
        Label::CrossFind { .. } => Reply::Null,
        Label::Other => Reply::Throw(format!("unexpected agent label: {}", call.label)),
    }
}

/// The findings a refuter is handed: the JSON list in its prompt.
pub fn listed(call: &AgentCall) -> Vec<Value> {
    let list = call.prompt.find("\n[\n").map(|at| &call.prompt[at..]);
    list.and_then(|text| {
        serde_json::Deserializer::from_str(text)
            .into_iter::<Vec<Value>>()
            .next()?
            .ok()
    })
    .unwrap_or_default()
}

/// A refuter's reply to its bundle: one verdict for every finding in it,
/// `confirmed` unless `verdicts` holds fields for the finding's id. A plan
/// refuter quotes two passages.
pub fn bundle_reply(verdicts: &Value, call: &AgentCall) -> Reply {
    let rows: Vec<Value> = listed(call)
        .iter()
        .map(|f| {
            let id = f["id"].as_str().unwrap_or_default();
            merge(&[
                json!({ "finding": f["finding"], "verdict": "confirmed", "found": format!("checked {id}") }),
                if call.label.starts_with("refute:plan:") {
                    json!({ "evidence": [place("plan/p", "one passage"), place("plan/p", "another")] })
                } else {
                    json!({})
                },
                verdicts.get(id).cloned().unwrap_or_default(),
            ])
        })
        .collect();
    Reply::Value(json!({ "verdicts": rows }))
}

/// Shallow-merges objects left to right.
pub fn merge(parts: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for p in parts {
        if let Some(o) = p.as_object() {
            for (k, v) in o {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// The `rules` of a project whose one guidance document is its trust model.
pub fn trust_model() -> Value {
    json!([{ "path": "docs/guidance/trust.md", "kind": "premise", "trust_model": true }])
}

/// A quoted place.
pub fn place(path: &str, quote: &str) -> Value {
    json!({ "path": path, "quote": quote })
}

/// A plan `defect` whose two quoted passages cannot both hold, plus `extra`.
pub fn contradiction(id: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "defect", "concern": "code-change",
            "location": "Step 1", "what_fails": format!("{id} cannot be done"),
            "places": [place("plan/p", "delete the file"), place("plan/p", "edit the file")],
        }),
        extra,
    ])
}

/// A plan `defect` whose one step relies on `missing`, plus `extra`.
pub fn missing_citation(id: &str, missing: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "defect", "concern": "code-change",
            "location": "Step 2", "what_fails": format!("{id} is not there"),
            "missing": missing, "places": [place("plan/p", "call it")],
        }),
        extra,
    ])
}

/// A plan step that breaks a rule of the document `source`, plus `extra`.
pub fn broken_step(id: &str, source: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "violation", "concern": "architectural-fit",
            "location": "Step 3", "what_fails": format!("{id} breaks a rule"),
            "places": [place("plan/p", "read the file in the CLI")],
            "rule": { "source": source, "anchor": "RULE-1", "text": "Never do that." },
        }),
        extra,
    ])
}

/// A `defect` with its reproduction, in a file of its own, plus `extra`.
pub fn defect(id: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "defect", "concern": "correctness",
            "location": format!("src/{id}.rs:1"), "what_fails": format!("{id} fails"),
            "reproduction": { "command": format!("run {id}"), "expected": "0", "observed": "1" },
        }),
        extra,
    ])
}

/// A `violation` of the rule document `source`, plus `extra`.
pub fn violation(id: &str, source: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "violation", "concern": "correctness",
            "location": format!("src/{id}.rs:1"), "what_fails": format!("{id} breaks a rule"),
            "path": format!("src/{id}.rs"), "quote": "the hunk",
            "rule": { "source": source, "anchor": "RULE-1", "text": "Never do that." },
        }),
        extra,
    ])
}

/// A `structural` problem, which only `architecture` and `follow-up` may
/// raise, plus `extra`.
pub fn structural(id: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "structural", "concern": "architecture",
            "location": format!("src/{id}.rs:1"), "what_fails": format!("{id} exists twice"),
            "problem": "duplicated-logic",
            "places": [
                { "path": format!("src/{id}.rs"), "quote": "the new copy" },
                { "path": "src/old.rs", "quote": "the old one" },
            ],
        }),
        extra,
    ])
}

/// An `observation`, plus `extra`.
pub fn observation(id: &str, extra: Value) -> Value {
    merge(&[
        json!({
            "id": id, "kind": "observation", "concern": "correctness",
            "location": format!("src/{id}.rs:1"), "what_fails": format!("{id} reads oddly"),
        }),
        extra,
    ])
}

/// A row of the acceptance-criteria table: a command shows that `criterion` holds.
pub fn demonstrated(criterion: &str) -> Value {
    json!({ "criterion": criterion, "verdict": "demonstrated", "command": "run it", "output": "ok" })
}

/// A row of a code review's table: a command shows that `criterion` does not
/// hold, because of the code at `location`.
pub fn failed(criterion: &str, location: &str) -> Value {
    json!({ "criterion": criterion, "verdict": "failed", "command": "run the check",
            "output": "it printed 1", "location": location, "why": "the branch is missing" })
}

/// A row of the table: no command can show `criterion`, and `rewrite` is
/// proposed for it.
pub fn not_demonstrable(criterion: &str, rewrite: &str) -> Value {
    json!({ "criterion": criterion, "verdict": "not-demonstrable",
            "why": "it records a past event", "rewrite": rewrite })
}

/// A parsed agent label.
pub enum Label {
    /// `find:<mode>:<dim>[:retry]`.
    Find {
        /// The dimension key.
        dim: String,
        /// Whether this is the `:retry` attempt.
        retry: bool,
    },
    /// `find-cross:<mode>:<dim>` — the additive cross-provider finder.
    CrossFind {
        /// The dimension key.
        dim: String,
    },
    /// `refute:code:<reference>[+<reference>…]`, or `refute:<mode>:reading` with
    /// `:retry` on the second attempt.
    Refute {
        /// What follows the mode (may contain `:`).
        id: String,
    },
    /// `consolidate:<mode>[:retry]`.
    Consolidate {
        /// Whether this is the `:retry` attempt.
        retry: bool,
    },
    /// Anything else.
    Other,
}

/// Splits an agent label into its kind and subject.
pub fn parse_label(label: &str) -> Label {
    let parts: Vec<&str> = label.split(':').collect();
    match parts.as_slice() {
        ["find", _mode, dim] => Label::Find {
            dim: (*dim).to_owned(),
            retry: false,
        },
        ["find", _mode, dim, "retry"] => Label::Find {
            dim: (*dim).to_owned(),
            retry: true,
        },
        ["find-cross", _mode, dim] => Label::CrossFind {
            dim: (*dim).to_owned(),
        },
        ["refute", _mode, rest @ ..] if !rest.is_empty() => Label::Refute { id: rest.join(":") },
        ["consolidate", _mode] => Label::Consolidate { retry: false },
        ["consolidate", _mode, "retry"] => Label::Consolidate { retry: true },
        _ => Label::Other,
    }
}

/// Survivor ids of a review result, in order.
pub fn ids(result: &Value, key: &str) -> Vec<String> {
    result[key]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|f| f["id"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// The survivor with `id`.
pub fn find<'a>(result: &'a Value, key: &str, id: &str) -> Option<&'a Value> {
    result[key]
        .as_array()
        .and_then(|a| a.iter().find(|f| f["id"] == json!(id)))
}

/// A map from dimension/id to value, for [`Agent::planted`].
pub fn plant(pairs: &[(&str, Value)]) -> Value {
    let map: HashMap<&str, Value> = pairs.iter().cloned().collect();
    json!(map)
}
