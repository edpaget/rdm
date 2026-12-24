//! A stand-in for the extensions that serve plan items, for tests that
//! prove an extension reads items only through the host's item operations
//! ([`crate::items`]).
//!
//! [`ItemsStub`] offers `phase.get`, `phase.stamp-review`, `task.get`,
//! `task.records`, `task.list`, `task.stamp-review`, `task.fold-into`,
//! `roadmap.get`, `roadmap.show` and `roadmap.records` over a fixed table
//! ([`Items`]), and records every call as `<op> <input>`. An item it knows
//! exists only in the table, never on disk, so a test that finds one proves
//! the read went through the host. [`StoreItems`] answers the same
//! operations from the store instead, reading each file generically through
//! the registry it is given, for tests whose items are written to the store;
//! [`seed`] writes roadmaps, phases and tasks there.
//!
//! [`PlanReviewStub`] does the same for the plans and reviews extensions:
//! it offers `plan.list` and `plan.apply-verdict` over a fixed list of
//! plans ([`StubPlan`]) and `review.records` over a fixed list of reviews
//! ([`StubReview`]), logging each call as `<op> <input>`.
//!
//! Compiled only with the `test-support` cargo feature, which a crate
//! enables as a dev-dependency feature.

#![allow(missing_docs)]

pub mod seed;

use std::sync::{Arc, Mutex};

use rdm_host::{ErrorClass, Extension, ExtensionError, Host, Manifest, OperationSpec};
use serde_json::{Value, json};

use crate::Kit;
use crate::schema::{boolean, object, project, string};

/// One phase the stand-in knows.
#[derive(Clone)]
pub struct Phase {
    pub roadmap: &'static str,
    pub number: u32,
    pub stem: &'static str,
    pub status: &'static str,
    pub started_head: Option<String>,
}

impl Phase {
    /// The phase's record, as `roadmap.records` reports it.
    fn record(&self) -> Value {
        let mut out = json!({
            "stem": self.stem,
            "number": self.number,
            "title": self.stem,
            "status": self.status,
            "lifecycle": stage(rdm_core::vocabulary::PHASE, self.status),
            "body": "",
        });
        if let Some(head) = &self.started_head {
            out["started_head"] = json!(head);
        }
        out
    }
}

/// The lifecycle stage a stand-in record carries beside its stored
/// `status`, as the `kind` kind declares it; `null` for a value it does not
/// declare. The task and phase kinds are the tasks and roadmaps
/// extensions', which sit above this crate, so their stages are
/// [`TASK_STAGES`] and [`PHASE_STAGES`].
fn stage(kind: &str, status: &str) -> Value {
    let stages = match kind {
        rdm_core::vocabulary::TASK => TASK_STAGES,
        rdm_core::vocabulary::PHASE => PHASE_STAGES,
        _ => &[],
    };
    json!(
        stages
            .iter()
            .find(|(value, _)| *value == status)
            .map(|(_, stage)| *stage)
    )
}

/// Each task status and its stage, as the tasks extension's task kind
/// declares them: what [`ItemsStub`]'s task records carry as `lifecycle`.
const TASK_STAGES: &[(&str, rdm_kernel::kind::Lifecycle)] = &[
    ("open", rdm_kernel::kind::Lifecycle::Pending),
    ("in-progress", rdm_kernel::kind::Lifecycle::InProgress),
    ("needs-review", rdm_kernel::kind::Lifecycle::NeedsReview),
    ("reviewed", rdm_kernel::kind::Lifecycle::Reviewed),
    ("done", rdm_kernel::kind::Lifecycle::Done),
    ("blocked", rdm_kernel::kind::Lifecycle::Blocked),
    ("wont-fix", rdm_kernel::kind::Lifecycle::WontFix),
];

/// Each phase status and its stage, as the roadmaps extension's phase kind
/// declares them: what [`ItemsStub`]'s phase records carry as `lifecycle`.
/// The phase kind is the roadmaps extension's, which sits above this crate,
/// so the table is spelled here.
const PHASE_STAGES: &[(&str, rdm_kernel::kind::Lifecycle)] = &[
    ("not-started", rdm_kernel::kind::Lifecycle::Pending),
    ("in-progress", rdm_kernel::kind::Lifecycle::InProgress),
    ("needs-review", rdm_kernel::kind::Lifecycle::NeedsReview),
    ("reviewed", rdm_kernel::kind::Lifecycle::Reviewed),
    ("done", rdm_kernel::kind::Lifecycle::Done),
    ("blocked", rdm_kernel::kind::Lifecycle::Blocked),
    ("wont-fix", rdm_kernel::kind::Lifecycle::WontFix),
];

/// A roadmap's status as `roadmap.records` computes it from its phases'
/// statuses: `not-started` with none, `done` when every one is terminal,
/// `in-progress` when one is terminal or active.
fn computed_status(statuses: &[&str]) -> &'static str {
    let terminal = |s: &&str| matches!(*s, "done" | "wont-fix");
    let active = |s: &&str| matches!(*s, "in-progress" | "needs-review" | "reviewed");
    if statuses.is_empty() {
        "not-started"
    } else if statuses.iter().all(terminal) {
        "done"
    } else if statuses.iter().any(|s| terminal(s) || active(s)) {
        "in-progress"
    } else {
        "not-started"
    }
}

/// The body `task.fold-into` writes: the task's own body, then a pointer
/// to the phase it was consolidated into.
#[must_use]
pub fn folded_body(body: &str, roadmap: &str, stem: &str) -> String {
    format!("{body}\n\nConsolidated into roadmap `{roadmap}` as `{stem}`.")
}

/// One task the stand-in knows.
#[derive(Clone)]
pub struct Task {
    pub slug: &'static str,
    pub status: &'static str,
    pub started_head: Option<String>,
    pub title: &'static str,
    pub priority: &'static str,
    pub created: &'static str,
    pub tags: Vec<&'static str>,
    pub body: &'static str,
    pub review_sha: Option<String>,
    pub review_branch: Option<String>,
}

impl Task {
    /// A task `slug` with status `status`, titled after its slug, of
    /// priority `medium`, created `2026-01-01`, with no tags, body or
    /// stamps.
    #[must_use]
    pub fn new(slug: &'static str, status: &'static str) -> Task {
        Task {
            slug,
            status,
            started_head: None,
            title: slug,
            priority: "medium",
            created: "2026-01-01",
            tags: Vec::new(),
            body: "",
            review_sha: None,
            review_branch: None,
        }
    }

    /// The task's record, as `task.get` and `task.records` report it.
    fn record(&self) -> Value {
        let mut out = json!({
            "kind": "task",
            "slug": self.slug,
            "ref": format!("task/{}", self.slug),
            "review_ref": format!("task/{}", self.slug),
            "project": "stub",
            "title": self.title,
            "status": self.status,
            "lifecycle": stage(rdm_core::vocabulary::TASK, self.status),
            "priority": self.priority,
            "created": self.created,
            "body": self.body,
        });
        if !self.tags.is_empty() {
            out["tags"] = json!(self.tags);
        }
        for (key, value) in [
            ("started_head", &self.started_head),
            ("review_sha", &self.review_sha),
            ("review_branch", &self.review_branch),
        ] {
            if let Some(value) = value {
                out[key] = json!(value);
            }
        }
        out
    }

    /// The task's summary, as `task.list` reports it.
    fn summary(&self) -> Value {
        let mut out = json!({
            "slug": self.slug,
            "ref": format!("task/{}", self.slug),
            "review_ref": format!("task/{}", self.slug),
            "title": self.title,
            "status": self.status,
            "priority": self.priority,
            "created": self.created,
        });
        if !self.tags.is_empty() {
            out["tags"] = json!(self.tags);
        }
        out
    }
}

/// The plan items the stand-in answers for: every roadmap is the set of
/// phases naming it, plus any roadmap listed with no phases. An item whose
/// label (`phase/<roadmap>/<stem>`, `task/<slug>`, `roadmap/<slug>`) is
/// `unreadable` exists but does not parse: reading it fails with
/// [`unreadable_error`], and so does `roadmap.show` of a roadmap one of
/// whose phases is unreadable, and `task.records`/`task.list` when any
/// task is.
#[derive(Clone, Default)]
pub struct Items {
    pub phases: Vec<Phase>,
    pub tasks: Vec<Task>,
    pub empty_roadmaps: Vec<&'static str>,
    pub unreadable: Vec<&'static str>,
}

/// The error the stand-in fails an unreadable item's read with: what a
/// document that does not parse reports (class `invalid-input`).
#[must_use]
pub fn unreadable_error(label: &str) -> ExtensionError {
    ExtensionError::new(
        "items-stub.frontmatter-parse",
        format!("failed to parse {label}.md"),
        ErrorClass::InvalidInput,
    )
}

impl Items {
    /// Roadmap `rm` (phase 1 `phase-1-done` done, phase 2 `phase-2-open`
    /// open), roadmap `finished` (its only phase done), roadmap `empty`
    /// (no phases), a done task `done-task` and an open task `open-task`.
    #[must_use]
    pub fn standard() -> Items {
        let phase = |roadmap, number, stem, status| Phase {
            roadmap,
            number,
            stem,
            status,
            started_head: None,
        };
        Items {
            phases: vec![
                phase("rm", 1, "phase-1-done", "done"),
                phase("rm", 2, "phase-2-open", "in-progress"),
                phase("finished", 1, "phase-1-only", "wont-fix"),
            ],
            tasks: vec![
                Task::new("done-task", "done"),
                Task::new("open-task", "open"),
            ],
            empty_roadmaps: vec!["empty"],
            unreadable: Vec::new(),
        }
    }

    /// Only `tasks`: no roadmap or phase.
    #[must_use]
    pub fn tasks(tasks: Vec<Task>) -> Items {
        Items {
            tasks,
            ..Items::default()
        }
    }

    /// Every roadmap's slug, sorted.
    fn roadmap_slugs(&self) -> Vec<&'static str> {
        let mut slugs: Vec<&'static str> = self
            .empty_roadmaps
            .iter()
            .copied()
            .chain(self.phases.iter().map(|p| p.roadmap))
            .collect();
        slugs.sort_unstable();
        slugs.dedup();
        slugs
    }

    fn roadmap_exists(&self, slug: &str) -> bool {
        self.empty_roadmaps.contains(&slug) || self.phases.iter().any(|p| p.roadmap == slug)
    }

    /// Reading the item `label`: [`unreadable_error`] when it is unreadable.
    fn read(&self, label: &str) -> Result<(), ExtensionError> {
        if self.unreadable.contains(&label) {
            return Err(unreadable_error(label));
        }
        Ok(())
    }

    /// Every task, each readable, sorted by slug.
    fn every_task(&self) -> Result<Vec<&Task>, ExtensionError> {
        let mut tasks: Vec<&Task> = self.tasks.iter().collect();
        for task in &tasks {
            self.read(&format!("task/{}", task.slug))?;
        }
        tasks.sort_by_key(|task| task.slug);
        Ok(tasks)
    }
}

const STUB: Kit = Kit::new("items-stub");

fn not_found(code: &str, message: String) -> ExtensionError {
    ExtensionError::new(code, message, ErrorClass::NotFound)
}

/// What the tasks extension answers for a task `slug` that does not exist.
fn task_not_found(slug: &str) -> ExtensionError {
    not_found("tasks.task-not-found", format!("task not found: {slug}"))
}

/// A stand-in for the roadmaps and tasks extensions over [`Items`], which
/// records each call as `<op> <input>`.
pub struct ItemsStub {
    pub items: Items,
    pub calls: Arc<Mutex<Vec<String>>>,
    /// Offer only the `task.*` operations, so the stand-in can share a host
    /// with the roadmaps extension itself.
    pub tasks_only: bool,
    /// The body `roadmap.records` reports for an item, by its label
    /// (`roadmap/<slug>`, `phase/<roadmap>/<stem>`); an item not listed has
    /// an empty body.
    pub bodies: Vec<(&'static str, &'static str)>,
}

impl ItemsStub {
    /// A stand-in answering for `items`, with its call log.
    #[must_use]
    pub fn new(items: Items) -> (ItemsStub, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            ItemsStub {
                items,
                calls: Arc::clone(&calls),
                tasks_only: false,
                bodies: Vec::new(),
            },
            calls,
        )
    }

    /// A stand-in for the tasks extension alone over `items`: it offers
    /// only the `task.*` operations.
    #[must_use]
    pub fn tasks_only(items: Items) -> (ItemsStub, Arc<Mutex<Vec<String>>>) {
        let (mut stub, calls) = ItemsStub::new(items);
        stub.tasks_only = true;
        (stub, calls)
    }

    /// The phase alone; a number is resolved against every phase of the
    /// roadmap, and a legacy `phase-<n>-<slug>` stem naming no phase to the
    /// bare `<slug>` one, as `phase.get` resolves them.
    fn phase_get(&self, input: &Value) -> Result<Value, ExtensionError> {
        let roadmap = input["roadmap"].as_str().unwrap_or_default();
        let id = input["stem"].as_str().unwrap_or_default();
        if !self.items.roadmap_exists(roadmap) {
            return Err(not_found(
                "roadmaps.roadmap-not-found",
                format!("roadmap not found: {roadmap}"),
            ));
        }
        let siblings = self.items.phases.iter().filter(|p| p.roadmap == roadmap);
        let phase = if let Ok(number) = id.parse::<u32>() {
            for sibling in siblings.clone() {
                self.items
                    .read(&format!("phase/{roadmap}/{}", sibling.stem))?;
            }
            siblings.clone().find(|p| p.number == number)
        } else {
            siblings.clone().find(|p| p.stem == id).or_else(|| {
                rdm_core::vocabulary::legacy_phase_remainder(id)
                    .and_then(|rest| siblings.clone().find(|p| p.stem == rest))
            })
        };
        let Some(phase) = phase else {
            return Err(not_found(
                "roadmaps.phase-not-found",
                format!("phase not found: {id}"),
            ));
        };
        self.items
            .read(&format!("phase/{roadmap}/{}", phase.stem))?;
        let mut out = json!({ "stem": phase.stem, "roadmap": roadmap, "status": phase.status });
        if let Some(head) = &phase.started_head {
            out["started_head"] = json!(head);
        }
        Ok(out)
    }

    fn find_task(&self, slug: &str) -> Result<&Task, ExtensionError> {
        let Some(task) = self.items.tasks.iter().find(|t| t.slug == slug) else {
            return Err(not_found(
                "tasks.task-not-found",
                format!("task not found: {slug}"),
            ));
        };
        self.items.read(&format!("task/{slug}"))?;
        Ok(task)
    }

    fn task_get(&self, input: &Value) -> Result<Value, ExtensionError> {
        let slug = input["slug"].as_str().unwrap_or_default();
        Ok(self.find_task(slug)?.record())
    }

    fn task_records(&self) -> Result<Value, ExtensionError> {
        Ok(Value::Array(
            self.items
                .every_task()?
                .into_iter()
                .map(Task::record)
                .collect(),
        ))
    }

    /// The non-terminal tasks, or with `active` the in-progress,
    /// needs-review and reviewed ones.
    fn task_list(&self, input: &Value) -> Result<Value, ExtensionError> {
        let active = input["active"].as_bool().unwrap_or(false);
        let all = input["status"] == "all";
        Ok(Value::Array(
            self.items
                .every_task()?
                .into_iter()
                .filter(|task| {
                    if active {
                        matches!(task.status, "in-progress" | "needs-review" | "reviewed")
                    } else if all {
                        true
                    } else {
                        !matches!(task.status, "done" | "wont-fix")
                    }
                })
                .map(Task::summary)
                .collect(),
        ))
    }

    /// Records the stamp: the stand-in's table is not changed.
    fn task_stamp_review(&self, input: &Value) -> Result<Value, ExtensionError> {
        let slug = input["slug"].as_str().unwrap_or_default();
        let mut record = self.find_task(slug)?.record();
        record["status"] = json!("needs-review");
        record["lifecycle"] = stage(rdm_core::vocabulary::TASK, "needs-review");
        record["review_sha"] = input["sha"].clone();
        if let Some(branch) = input.get("branch") {
            record["review_branch"] = branch.clone();
        }
        Ok(record)
    }

    /// Records the stamp: the stand-in's table is not changed.
    fn phase_stamp_review(&self, input: &Value) -> Result<Value, ExtensionError> {
        let found = self.phase_get(input)?;
        let roadmap = input["roadmap"].as_str().unwrap_or_default();
        let stem = found["stem"].as_str().unwrap_or_default();
        let phase = self
            .items
            .phases
            .iter()
            .find(|p| p.roadmap == roadmap && p.stem == stem)
            .expect("phase.get found it");
        let mut record = phase.record();
        record["status"] = json!("needs-review");
        record["lifecycle"] = stage(rdm_core::vocabulary::PHASE, "needs-review");
        record["review_sha"] = input["sha"].clone();
        if let Some(branch) = input.get("branch") {
            record["review_branch"] = branch.clone();
        }
        Ok(record)
    }

    /// Records the fold: the stand-in's table is not changed.
    fn task_fold_into(&self, input: &Value) -> Result<Value, ExtensionError> {
        let slug = input["slug"].as_str().unwrap_or_default();
        let task = self.find_task(slug)?;
        let mut record = task.record();
        record["status"] = json!("done");
        record["lifecycle"] = stage(rdm_core::vocabulary::TASK, "done");
        record["body"] = json!(folded_body(
            task.body,
            input["roadmap"].as_str().unwrap_or_default(),
            input["stem"].as_str().unwrap_or_default(),
        ));
        Ok(record)
    }

    /// The body [`bodies`](Self::bodies) lists for the item `label`.
    fn body(&self, label: &str) -> &'static str {
        self.bodies
            .iter()
            .find(|(item, _)| *item == label)
            .map_or("", |(_, body)| body)
    }

    /// Every roadmap with its status and phases; with `lenient`, a roadmap
    /// one of whose phases is unreadable has `phases: null`.
    fn roadmap_records(&self, input: &Value) -> Result<Value, ExtensionError> {
        let lenient = input["lenient"].as_bool().unwrap_or(false);
        let mut records = Vec::new();
        for slug in self.items.roadmap_slugs() {
            self.items.read(&format!("roadmap/{slug}"))?;
            let mut phases: Vec<&Phase> = self
                .items
                .phases
                .iter()
                .filter(|p| p.roadmap == slug)
                .collect();
            phases.sort_by_key(|p| p.number);
            let readable = phases
                .iter()
                .try_for_each(|p| self.items.read(&format!("phase/{slug}/{}", p.stem)));
            let statuses: Vec<&str> = phases.iter().map(|p| p.status).collect();
            let phases = match readable {
                Ok(()) => json!(
                    phases
                        .iter()
                        .map(|p| {
                            let mut record = p.record();
                            record["body"] = json!(self.body(&format!("phase/{slug}/{}", p.stem)));
                            record
                        })
                        .collect::<Vec<_>>()
                ),
                Err(_) if lenient => Value::Null,
                Err(err) => return Err(err),
            };
            records.push(json!({
                "slug": slug,
                "title": slug,
                "body": self.body(&format!("roadmap/{slug}")),
                "status": computed_status(&statuses),
                "phases": phases,
            }));
        }
        Ok(Value::Array(records))
    }

    /// The roadmap alone.
    fn roadmap_get(&self, input: &Value) -> Result<Value, ExtensionError> {
        let slug = input["slug"].as_str().unwrap_or_default();
        if !self.items.roadmap_exists(slug) {
            return Err(not_found(
                "roadmaps.roadmap-not-found",
                format!("roadmap not found: {slug}"),
            ));
        }
        self.items.read(&format!("roadmap/{slug}"))?;
        Ok(json!({ "slug": slug }))
    }

    /// The roadmap with its phases, every one of which must be readable.
    fn roadmap_show(&self, input: &Value) -> Result<Value, ExtensionError> {
        self.roadmap_get(input)?;
        let slug = input["slug"].as_str().unwrap_or_default();
        let phases: Vec<&Phase> = self
            .items
            .phases
            .iter()
            .filter(|p| p.roadmap == slug)
            .collect();
        for phase in &phases {
            self.items.read(&format!("phase/{slug}/{}", phase.stem))?;
        }
        let done = phases
            .iter()
            .filter(|p| matches!(p.status, "done" | "wont-fix"))
            .count();
        Ok(json!({
            "slug": slug,
            "total_phases": phases.len(),
            "done_phases": done,
            "progress": format!("{done}/{} done", phases.len()),
        }))
    }
}

fn stub_op(name: &str, properties: Value, mutates: bool) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("Stand-in {name}"),
        input: object(&["project"], properties),
        output: json!({}),
        mutates,
        hints: crate::hints(&[], None),
        renders: Vec::new(),
        view: false,
    }
}

impl Extension for ItemsStub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let tasks_only = self.tasks_only;
        STUB.manifest(
            "0.1.0",
            [
                stub_op(
                    "phase.get",
                    json!({ "project": project(), "roadmap": string(), "stem": string() }),
                    false,
                ),
                stub_op(
                    "phase.stamp-review",
                    json!({
                        "project": project(),
                        "roadmap": string(),
                        "stem": string(),
                        "sha": string(),
                        "branch": string()
                    }),
                    true,
                ),
                stub_op(
                    "task.get",
                    json!({ "project": project(), "slug": string() }),
                    false,
                ),
                stub_op("task.records", json!({ "project": project() }), false),
                stub_op(
                    "task.list",
                    json!({ "project": project(), "active": boolean(), "status": string() }),
                    false,
                ),
                stub_op(
                    "task.stamp-review",
                    json!({
                        "project": project(),
                        "slug": string(),
                        "sha": string(),
                        "branch": string()
                    }),
                    true,
                ),
                stub_op(
                    "task.fold-into",
                    json!({
                        "project": project(),
                        "slug": string(),
                        "roadmap": string(),
                        "stem": string()
                    }),
                    true,
                ),
                stub_op(
                    "roadmap.get",
                    json!({ "project": project(), "slug": string() }),
                    false,
                ),
                stub_op(
                    "roadmap.records",
                    json!({ "project": project(), "lenient": boolean() }),
                    false,
                ),
                stub_op(
                    "roadmap.show",
                    json!({ "project": project(), "slug": string(), "no_body": boolean() }),
                    false,
                ),
            ]
            .into_iter()
            .filter(|op| !tasks_only || op.name.starts_with("task."))
            .collect(),
        )
    }

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls
            .lock()
            .expect("the call log is not poisoned")
            .push(format!("{op} {raw}"));
        match op {
            "phase.get" => self.phase_get(&raw),
            "phase.stamp-review" => self.phase_stamp_review(&raw),
            "task.fold-into" => self.task_fold_into(&raw),
            "roadmap.records" => self.roadmap_records(&raw),
            "task.get" => self.task_get(&raw),
            "task.records" => self.task_records(),
            "task.list" => self.task_list(&raw),
            "task.stamp-review" => self.task_stamp_review(&raw),
            "roadmap.get" => self.roadmap_get(&raw),
            "roadmap.show" => self.roadmap_show(&raw),
            other => Err(STUB.unknown_operation(other)),
        }
    }
}

/// One review [`PlanReviewStub`] knows, as `review.records` reports it.
#[derive(Clone)]
pub struct StubReview {
    pub id: &'static str,
    pub author: &'static str,
    pub target: rdm_core::model::ReviewTarget,
    /// The review's state, as its file spells it (`draft`, `submitted`, …).
    pub state: &'static str,
    /// The review's verdict, as its file spells it (`approve`, …).
    pub verdict: Option<&'static str>,
    pub implements: Option<rdm_core::item_ref::ItemRef>,
    pub follows: Option<&'static str>,
    pub body: &'static str,
    pub comments: Vec<&'static str>,
}

impl StubReview {
    /// A draft review `id` of `target` by `stub`, with no verdict, plan,
    /// follow-up, body or comments.
    #[must_use]
    pub fn new(id: &'static str, target: rdm_core::model::ReviewTarget) -> StubReview {
        StubReview {
            id,
            author: "stub",
            target,
            state: "draft",
            verdict: None,
            implements: None,
            follows: None,
            body: "",
            comments: Vec::new(),
        }
    }

    /// The review's record; without bodies, its body is empty and its
    /// comments are not listed.
    fn record(&self, with_bodies: bool) -> Value {
        let mut out = json!({
            "id": self.id,
            "author": self.author,
            "target": serde_json::to_value(&self.target).expect("a target serialises"),
            "state": self.state,
            "body": if with_bodies { self.body } else { "" },
            "comments": if with_bodies { self.comments.clone() } else { Vec::new() },
        });
        if let Some(verdict) = self.verdict {
            out["verdict"] = json!(verdict);
        }
        if let Some(implements) = &self.implements {
            out["implements"] = serde_json::to_value(implements).expect("a reference serialises");
        }
        if let Some(follows) = self.follows {
            out["follows"] = json!(follows);
        }
        out
    }
}

/// One plan [`PlanReviewStub`] knows, as `plan.list` reports it.
#[derive(Clone)]
pub struct StubPlan {
    pub slug: &'static str,
    pub title: &'static str,
    /// The plan's status, as its file spells it (`draft`, `approved`, …).
    pub status: &'static str,
    pub implements: rdm_core::item_ref::ItemRef,
}

impl StubPlan {
    /// The plan's summary, as `plan.list` reports it.
    fn summary(&self) -> Value {
        json!({
            "slug": self.slug,
            "title": self.title,
            "status": self.status,
            "implements": format!("rdm:{}", self.implements.label()),
            "created": "2026-01-01",
            "updated": "2026-01-01",
        })
    }
}

const PLAN_REVIEW_STUB: Kit = Kit::new("plan-review-stub");

/// A stand-in for the plans and reviews extensions: `plan.list` over
/// [`plans`](Self::plans), sorted by slug and kept by an exact match of
/// `implements` (an item label) and `status`; `plan.apply-verdict`, which
/// answers the plan and changes nothing (`plans.plan-not-found` for a slug
/// it does not know); and `review.records` over
/// [`reviews`](Self::reviews), sorted by id. Each call is recorded as
/// `<op> <input>`. A plan or review it knows exists only in its lists,
/// never on disk.
///
/// A plan or review whose label (`plan/<slug>`, `review/<id>`) is
/// [`unreadable`](Self::unreadable) exists but does not parse. The
/// extension owning it reads every plan or review before it filters, so
/// an unreadable plan fails every `plan.list`, and an unreadable review
/// every `review.records`, with [`unreadable_record_error`].
pub struct PlanReviewStub {
    pub plans: Vec<StubPlan>,
    pub reviews: Vec<StubReview>,
    pub unreadable: Vec<&'static str>,
    pub calls: Arc<Mutex<Vec<String>>>,
}

/// The error [`PlanReviewStub`] fails a read of the unreadable plan or
/// review `label` with: what a document that does not parse reports
/// through the extension owning it — `plans.frontmatter-parse` for a
/// `plan/<slug>`, `reviews.frontmatter-parse` for a `review/<id>` (class
/// `internal`).
#[must_use]
pub fn unreadable_record_error(label: &str) -> ExtensionError {
    let owner = if label.starts_with("plan/") {
        "plans"
    } else {
        "reviews"
    };
    ExtensionError::new(
        format!("{owner}.frontmatter-parse"),
        format!("failed to parse {label}.md"),
        ErrorClass::Internal,
    )
}

impl PlanReviewStub {
    /// A stand-in answering for `plans` and `reviews`, with its call log.
    #[must_use]
    pub fn new(
        plans: Vec<StubPlan>,
        reviews: Vec<StubReview>,
    ) -> (PlanReviewStub, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            PlanReviewStub {
                plans,
                reviews,
                unreadable: Vec::new(),
                calls: Arc::clone(&calls),
            },
            calls,
        )
    }

    /// Reading every plan or review (`kind` `plan` or `review`):
    /// [`unreadable_record_error`] for the first unreadable one.
    fn read_every(&self, kind: &str) -> Result<(), ExtensionError> {
        let prefix = format!("{kind}/");
        match self
            .unreadable
            .iter()
            .find(|label| label.starts_with(&prefix))
        {
            Some(label) => Err(unreadable_record_error(label)),
            None => Ok(()),
        }
    }

    fn plan_list(&self, input: &Value) -> Result<Value, ExtensionError> {
        self.read_every("plan")?;
        let implements = input["implements"].as_str();
        let status = input["status"].as_str();
        let mut plans: Vec<&StubPlan> = self
            .plans
            .iter()
            .filter(|plan| implements.is_none_or(|label| plan.implements.label() == label))
            .filter(|plan| status.is_none_or(|status| plan.status == status))
            .collect();
        plans.sort_by_key(|plan| plan.slug);
        Ok(Value::Array(
            plans.into_iter().map(StubPlan::summary).collect(),
        ))
    }

    fn plan_apply_verdict(&self, input: &Value) -> Result<Value, ExtensionError> {
        let slug = input["slug"].as_str().unwrap_or_default();
        self.plans
            .iter()
            .find(|plan| plan.slug == slug)
            .map(StubPlan::summary)
            .ok_or_else(|| not_found("plans.plan-not-found", format!("plan not found: {slug}")))
    }

    fn review_records(&self, input: &Value) -> Result<Value, ExtensionError> {
        self.read_every("review")?;
        let with_bodies = !input["no_body"].as_bool().unwrap_or(false);
        let mut reviews: Vec<&StubReview> = self.reviews.iter().collect();
        reviews.sort_by_key(|review| review.id);
        Ok(Value::Array(
            reviews
                .into_iter()
                .map(|review| review.record(with_bodies))
                .collect(),
        ))
    }
}

impl Extension for PlanReviewStub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        PLAN_REVIEW_STUB.manifest(
            "0.1.0",
            vec![
                stub_op(
                    "plan.list",
                    json!({ "project": project(), "implements": string(), "status": string() }),
                    false,
                ),
                stub_op(
                    "plan.apply-verdict",
                    json!({ "project": project(), "slug": string(), "verdict": string() }),
                    true,
                ),
                stub_op(
                    "review.records",
                    json!({ "project": project(), "no_body": boolean() }),
                    false,
                ),
            ],
        )
    }

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls
            .lock()
            .expect("the call log is not poisoned")
            .push(format!("{op} {raw}"));
        match op {
            "plan.list" => self.plan_list(&raw),
            "plan.apply-verdict" => self.plan_apply_verdict(&raw),
            "review.records" => self.review_records(&raw),
            other => Err(PLAN_REVIEW_STUB.unknown_operation(other)),
        }
    }
}

/// A store that also answers the item operations from the store itself, as
/// a host with the roadmaps and tasks extensions would — a stand-in for
/// tests whose items are written to the store (see [`seed`]) rather than
/// listed in [`Items`]. It answers `task.get`, `task.records`, `task.list`
/// (the non-terminal tasks, every one with `status: all`, or the active
/// ones), `task.stamp-review`, `task.fold-into`, `roadmap.get`,
/// `roadmap.show` (the progress counts), `roadmap.records`, `phase.get` (a
/// number resolved through
/// [`resolve_phase_stem_in`](rdm_core::item_ref::resolve_phase_stem_in)),
/// `phase.stamp-review` and `review.records`; any other operation is the
/// host's `host.unknown-operation`. Each call is logged in
/// [`StoreItems::calls`] as `<op> <input>`.
///
/// Every operation reads and writes its files generically, at the path the
/// registry it is given places them, through no typed view: this crate
/// depends on no extension. A file is read only once the view check its
/// kind declares in that registry accepts it, and a write lays declared
/// keys out in the order the kind declares them.
pub struct StoreItems<'a, S> {
    /// The store answered from, and read and written through.
    pub store: &'a mut S,
    /// Every operation called, as `<op> <input>`.
    pub calls: Vec<String>,
    /// The registry [`Calls::kinds`](crate::items::Calls::kinds) answers,
    /// and every operation places and reads files through.
    kinds: &'a rdm_kernel::kind::KindRegistry,
}

impl<'a, S> StoreItems<'a, S> {
    /// Items answered from `store`, with an empty call log, over `kinds`.
    pub fn new(store: &'a mut S, kinds: &'a rdm_kernel::kind::KindRegistry) -> StoreItems<'a, S> {
        StoreItems {
            store,
            calls: Vec::new(),
            kinds,
        }
    }
}

/// A task's frontmatter fields `task.get` answers, read from the file
/// generically: this crate depends on no extension, so it names no task
/// type.
#[derive(serde::Deserialize)]
struct TaskFields {
    project: String,
    title: String,
    status: String,
    priority: rdm_core::model::Priority,
    created: jiff::civil::Date,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    completed: Option<jiff::civil::Date>,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    review_sha: Option<String>,
    #[serde(default)]
    review_branch: Option<String>,
    #[serde(default)]
    started_head: Option<String>,
    #[serde(default)]
    close_reason: Option<String>,
    #[serde(default)]
    gate_override: Option<rdm_core::model::GateOverride>,
}

/// The frontmatter of `doc` read as `T`.
fn read_fields<T: serde::de::DeserializeOwned>(
    doc: &rdm_kernel::doc::Doc,
) -> rdm_core::error::Result<T> {
    use rdm_core::error::Error;
    let text =
        rdm_kernel::frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
    let yaml = text.strip_suffix('\n').unwrap_or(&text);
    rdm_kernel::frontmatter::from_frontmatter::<T>(yaml)
        .map_err(|err| Error::FrontmatterParse(err.after_lines(1)))
}

/// The keys `task.get` answers (`rdm_ext_tasks::json::TaskRecordJson`),
/// built here because this crate depends on no extension; `lifecycle` is
/// the stage `kinds`' task kind declares for the stored status.
fn task_record(
    kinds: &rdm_kernel::kind::KindRegistry,
    slug: &str,
    doc: &rdm_kernel::doc::Doc,
) -> rdm_core::error::Result<Value> {
    let fm: TaskFields = read_fields(doc)?;
    let mut out = json!({
        "kind": "task",
        "slug": slug,
        "ref": format!("task/{slug}"),
        "review_ref": format!("task/{slug}"),
        "project": fm.project,
        "title": fm.title,
        "status": fm.status,
        "lifecycle": task_stage(kinds, &fm.status),
        "priority": fm.priority.to_string(),
        "created": fm.created.to_string(),
        "body": doc.body(),
    });
    if let Some(tags) = &fm.tags {
        out["tags"] = json!(tags);
    }
    if let Some(completed) = &fm.completed {
        out["completed"] = json!(completed.to_string());
    }
    if let Some(commit) = &fm.commit {
        out["commit"] = json!(commit);
    }
    if let Some(head) = &fm.started_head {
        out["started_head"] = json!(head);
    }
    if let Some(reason) = &fm.close_reason {
        out["close_reason"] = json!(reason);
    }
    if let Some(o) = &fm.gate_override {
        out["gate_override"] = serde_json::to_value(o).expect("a gate override serialises");
    }
    if let Some(sha) = &fm.review_sha {
        out["review_sha"] = json!(sha);
    }
    if let Some(branch) = &fm.review_branch {
        out["review_branch"] = json!(branch);
    }
    Ok(out)
}

/// The stage `kinds`' task kind declares for `status`, if any.
pub(crate) fn task_stage(
    kinds: &rdm_kernel::kind::KindRegistry,
    status: &str,
) -> Option<rdm_kernel::kind::Lifecycle> {
    kinds
        .kind(rdm_core::vocabulary::TASK)
        .and_then(|kind| kind.stage_of(status))
}

/// Where task `slug` of `project` lives, as `kinds` places it.
fn task_path(
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    slug: &str,
) -> Option<rdm_kernel::store::RelPath> {
    let doc = rdm_core::item_ref::ItemRef::Task {
        slug: slug.to_string(),
    }
    .doc_ref();
    kinds.doc_path(&doc, project)
}

/// The document stored at `path`, read raw; `None` when no file is there.
/// A frontmatter failure names `path`.
fn read_doc(
    store: &impl rdm_kernel::store::Store,
    path: &rdm_kernel::store::RelPath,
) -> rdm_core::error::Result<Option<rdm_kernel::doc::Doc>> {
    if !store.exists(path) {
        return Ok(None);
    }
    let content = store.read(path)?;
    let doc =
        rdm_kernel::doc::Doc::parse(&content).map_err(
            |err| match rdm_core::error::Error::from(err) {
                rdm_core::error::Error::FrontmatterParse(problem) => {
                    rdm_core::error::Error::FrontmatterParse(problem.in_document(path.as_str()))
                }
                other => other,
            },
        )?;
    Ok(Some(doc))
}

/// Task `slug` of `project`, read raw at the path `kinds` places it; `None`
/// when no file is there.
fn read_task(
    store: &impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    slug: &str,
) -> rdm_core::error::Result<Option<(rdm_kernel::store::RelPath, rdm_kernel::doc::Doc)>> {
    let Some(path) = task_path(kinds, project, slug) else {
        return Ok(None);
    };
    Ok(read_doc(store, &path)?.map(|doc| (path, doc)))
}

/// The document of kind `kind` stored at `path`, read as `T` once the view
/// check `kinds` declares for the kind accepts it; `None` when no file is
/// there. The view check is what keeps the read as strict as the kind's
/// owner reads it: `T` holds only the keys the stand-in answers.
fn read_item<T>(
    store: &impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    kind: &str,
    path: &rdm_kernel::store::RelPath,
) -> rdm_core::error::Result<Option<rdm_core::document::Document<T>>>
where
    T: serde::de::DeserializeOwned + rdm_core::document::DeclaredKeys,
{
    if !store.exists(path) {
        return Ok(None);
    }
    let content = store.read(path)?;
    if let Some(check) = kinds.kind(kind).and_then(|kind| kind.view_check()) {
        check(path, &content).map_err(rdm_kernel::Error::ViewRefused)?;
    }
    rdm_core::io::parse_stored(path, &content).map(Some)
}

/// One change [`rewrite_doc`] makes to a document's frontmatter: the key,
/// and its new value, or `None` to drop it.
pub type DocEdit<'a> = (&'a str, Option<Value>);

/// Rewrites the document of kind `kind` stored at `path` in place, the way
/// the kind's owner lays it out: each key of `edits` takes its new value,
/// or is dropped; the keys `kinds`' `kind` declares
/// ([`declared_keys`](rdm_kernel::kind::KindHooks::declared_keys)) are then
/// ordered as it declares them, and the other keys follow in their order.
/// An entry not edited keeps its source text. With `body`, the body is
/// replaced by what it makes of the old one. `None` when no file is there.
///
/// # Errors
///
/// The read's, the parse's, the write's, or
/// [`rdm_core::error::Error::FrontmatterParse`] when an edited value cannot
/// be written.
pub(crate) fn rewrite_doc(
    store: &mut impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    kind: &str,
    path: &rdm_kernel::store::RelPath,
    edits: &[DocEdit<'_>],
    body: Option<&dyn Fn(&str) -> String>,
) -> rdm_core::error::Result<Option<rdm_kernel::doc::Doc>> {
    use rdm_core::error::Error;
    let Some(doc) = read_doc(&*store, path)? else {
        return Ok(None);
    };
    let (mut entries, old_body) = doc.into_parts();
    for (key, value) in edits {
        entries.retain(|entry| entry.key() != *key);
        if let Some(value) = value {
            let mut one = serde_json::Map::new();
            one.insert((*key).to_string(), value.clone());
            entries.extend(
                rdm_kernel::frontmatter::serialized_entries(&one)
                    .map_err(Error::FrontmatterParse)?,
            );
        }
    }
    let declared: &[&str] = kinds
        .kind(kind)
        .and_then(|kind| kind.hooks().declared_keys)
        .map_or(&[], |keys| keys());
    let position = |key: &str| declared.iter().position(|declared| *declared == key);
    let (mut known, unknown): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|entry| position(entry.key()).is_some());
    known.sort_by_key(|entry| position(entry.key()));
    known.extend(unknown);
    let body = body.map_or(old_body.clone(), |edit| edit(&old_body));
    let doc = rdm_kernel::doc::Doc::from_parts(known, body);
    store.write(path, doc.render()?)?;
    Ok(Some(doc))
}

/// A roadmap's frontmatter fields `roadmap.records` answers, read from the
/// file generically: this crate depends on no extension, so it names no
/// roadmap type.
#[derive(serde::Deserialize)]
struct RoadmapFields {
    title: String,
    #[serde(default)]
    dependencies: Option<Vec<String>>,
    #[serde(default)]
    priority: Option<rdm_core::model::Priority>,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

impl rdm_core::document::DeclaredKeys for RoadmapFields {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}

/// A phase's frontmatter fields `phase.get` and `roadmap.records` answer,
/// read from the file generically.
#[derive(serde::Deserialize)]
struct PhaseFields {
    phase: u32,
    title: String,
    status: String,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    completed: Option<jiff::civil::Date>,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    review_sha: Option<String>,
    #[serde(default)]
    review_branch: Option<String>,
    #[serde(default)]
    started_head: Option<String>,
    #[serde(default)]
    blocked_reason: Option<String>,
    #[serde(default)]
    difficulty: Option<rdm_core::model::Difficulty>,
    #[serde(default)]
    model: Option<rdm_core::model::ModelTier>,
}

impl rdm_core::document::DeclaredKeys for PhaseFields {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}

/// A review comment's fields `review.records` answers: its body, and its id
/// when it is gating.
#[derive(serde::Deserialize)]
struct CommentFields {
    id: u32,
    #[serde(default)]
    gating: bool,
    body: String,
}

/// A review's frontmatter fields `review.records` answers, read from the
/// file generically.
#[derive(serde::Deserialize)]
struct ReviewFields {
    author: String,
    target: rdm_core::model::ReviewTarget,
    state: String,
    #[serde(default)]
    verdict: Option<String>,
    #[serde(default)]
    submitted: Option<rdm_kernel::Timestamp>,
    #[serde(default, with = "rdm_core::model::item_ref_uri::option")]
    implements: Option<rdm_core::item_ref::ItemRef>,
    #[serde(default)]
    follows: Option<String>,
    #[serde(default)]
    rechecked: Vec<String>,
    #[serde(default)]
    guidance: Option<rdm_core::model::ReviewGuidance>,
    comments: Vec<CommentFields>,
}

impl rdm_core::document::DeclaredKeys for ReviewFields {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}

/// What the roadmaps extension answers for a roadmap `slug` that does not
/// exist.
fn roadmap_not_found(slug: &str) -> ExtensionError {
    not_found(
        "roadmaps.roadmap-not-found",
        format!("roadmap not found: {slug} — create it with `rdm roadmap create`"),
    )
}

/// What the roadmaps extension answers for a phase `id` that does not
/// exist.
fn phase_not_found(id: &str) -> ExtensionError {
    not_found("roadmaps.phase-not-found", format!("phase not found: {id}"))
}

/// The bindings of roadmap `roadmap` of `project`.
fn roadmap_bindings<'a>(project: &'a str, roadmap: &'a str) -> [(&'static str, &'a str); 2] {
    [("project", project), ("roadmap", roadmap)]
}

/// Where active roadmap `roadmap` of `project` lives, as `kinds` places it.
fn roadmap_path(
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
) -> Option<rdm_kernel::store::RelPath> {
    kinds.path(
        rdm_core::vocabulary::ROADMAP,
        rdm_core::vocabulary::ACTIVE,
        &roadmap_bindings(project, roadmap),
    )
}

/// Where phase `stem` of active roadmap `roadmap` lives, as `kinds` places
/// it: only a path the phase kind holds, so `roadmap.md` is never a phase.
fn phase_path(
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
    stem: &str,
) -> Option<rdm_kernel::store::RelPath> {
    use rdm_core::vocabulary::{ACTIVE, PHASE};
    kinds
        .path(
            PHASE,
            ACTIVE,
            &[("project", project), ("roadmap", roadmap), ("stem", stem)],
        )
        .filter(|path| kinds.holds(PHASE, ACTIVE, path))
}

/// Roadmap `roadmap` of `project`, read through `kinds`; `None` when it
/// does not exist.
fn read_roadmap(
    store: &impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
) -> rdm_core::error::Result<Option<rdm_core::document::Document<RoadmapFields>>> {
    match roadmap_path(kinds, project, roadmap) {
        Some(path) => read_item(store, kinds, rdm_core::vocabulary::ROADMAP, &path),
        None => Ok(None),
    }
}

/// Phase `stem` of active roadmap `roadmap`, read through `kinds`; `None`
/// when it does not exist.
fn read_phase(
    store: &impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
    stem: &str,
) -> rdm_core::error::Result<Option<rdm_core::document::Document<PhaseFields>>> {
    match phase_path(kinds, project, roadmap, stem) {
        Some(path) => read_item(store, kinds, rdm_core::vocabulary::PHASE, &path),
        None => Ok(None),
    }
}

/// Every phase of active roadmap `roadmap`, as `(stem, document)`, sorted by
/// phase number as the roadmaps extension lists them.
fn list_phases(
    store: &impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
) -> rdm_core::error::Result<Vec<(String, rdm_core::document::Document<PhaseFields>)>> {
    use rdm_core::vocabulary::{ACTIVE, PHASE};
    if kinds.kind(PHASE).is_none() {
        return Ok(Vec::new());
    }
    let mut phases = Vec::new();
    for found in kinds.enumerate(
        store,
        PHASE,
        Some(ACTIVE),
        &roadmap_bindings(project, roadmap),
    )? {
        let doc = read_item::<PhaseFields>(store, kinds, PHASE, &found.path)?
            .expect("an enumerated phase exists");
        phases.push((found.at.var("stem").unwrap_or_default().to_string(), doc));
    }
    phases.sort_by_key(|(_, doc)| doc.frontmatter.phase);
    Ok(phases)
}

/// The ID of every document of kind `kind` in `kinds`' active layout of
/// `project`, with its path; none when `kinds` does not declare the kind.
fn enumerate_active(
    store: &impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    kind: &str,
    project: &str,
) -> rdm_core::error::Result<Vec<(String, rdm_kernel::store::RelPath)>> {
    if kinds.kind(kind).is_none() {
        return Ok(Vec::new());
    }
    Ok(kinds
        .enumerate(
            store,
            kind,
            Some(rdm_core::vocabulary::ACTIVE),
            &[("project", project)],
        )?
        .into_iter()
        .map(|found| (found.at.id().to_string(), found.path))
        .collect())
}

/// A `dependencies` entry as the roadmaps extension reads it: the bare slug
/// an `rdm:roadmap/<slug>` link names, any other entry as written.
fn bare_dependency(entry: &str) -> String {
    match rdm_core::item_ref::ItemRef::from_uri(entry) {
        Some(rdm_core::item_ref::ItemRef::Roadmap { roadmap }) if entry.starts_with("rdm:") => {
            roadmap
        }
        _ => entry.to_string(),
    }
}

/// Whether `status` is a terminal stage of `kinds`' phase kind.
fn phase_terminal(kinds: &rdm_kernel::kind::KindRegistry, status: &str) -> bool {
    kinds
        .kind(rdm_core::vocabulary::PHASE)
        .and_then(|kind| kind.stage_of(status))
        .is_some_and(rdm_kernel::kind::Lifecycle::is_terminal)
}

/// A phase's keys, as `phase.get` and `roadmap.records` answer them, built
/// here because this crate depends on no extension; `lifecycle` is the
/// stage `kinds`' phase kind declares for the stored status.
fn phase_record(
    kinds: &rdm_kernel::kind::KindRegistry,
    roadmap: &str,
    stem: &str,
    doc: &rdm_core::document::Document<PhaseFields>,
) -> Value {
    let fm = &doc.frontmatter;
    let mut out = json!({
        "kind": "phase",
        "roadmap": roadmap,
        "stem": stem,
        "number": fm.phase,
        "phase": fm.phase,
        "title": fm.title,
        "status": fm.status,
        "lifecycle": kinds
            .kind(rdm_core::vocabulary::PHASE)
            .and_then(|kind| kind.stage_of(&fm.status)),
        "body": doc.body,
    });
    if let Some(tags) = &fm.tags {
        out["tags"] = json!(tags);
    }
    for (key, value) in [
        ("review_sha", &fm.review_sha),
        ("review_branch", &fm.review_branch),
        ("commit", &fm.commit),
        ("started_head", &fm.started_head),
        ("blocked_reason", &fm.blocked_reason),
    ] {
        if let Some(value) = value {
            out[key] = json!(value);
        }
    }
    if let Some(completed) = &fm.completed {
        out["completed"] = json!(completed.to_string());
    }
    if let Some(difficulty) = &fm.difficulty {
        out["difficulty"] = json!(difficulty.to_string());
    }
    if let Some(model) = &fm.model {
        out["model"] = json!(model.to_string());
    }
    out
}

/// The keys `review.records` answers for one review
/// (`rdm_ext_reviews::json::ReviewRecordJson`), built here because this
/// crate depends on no extension; without bodies, its body is empty and its
/// comments are not listed.
fn review_record(
    id: &str,
    doc: &rdm_core::document::Document<ReviewFields>,
    with_bodies: bool,
) -> Value {
    let fm = &doc.frontmatter;
    let mut out = json!({
        "id": id,
        "author": fm.author,
        "target": serde_json::to_value(&fm.target).expect("a target serialises"),
        "state": fm.state,
        "body": if with_bodies { doc.body.as_str() } else { "" },
        "comments": if with_bodies {
            fm.comments.iter().map(|c| c.body.clone()).collect::<Vec<_>>()
        } else {
            Vec::new()
        },
    });
    if let Some(verdict) = &fm.verdict {
        out["verdict"] = json!(verdict);
    }
    if let Some(submitted) = &fm.submitted {
        out["submitted"] = json!(submitted);
    }
    if let Some(implements) = &fm.implements {
        out["implements"] = serde_json::to_value(implements).expect("a reference serialises");
    }
    if let Some(follows) = &fm.follows {
        out["follows"] = json!(follows);
    }
    let gating: Vec<u32> = fm
        .comments
        .iter()
        .filter(|c| c.gating)
        .map(|c| c.id)
        .collect();
    if !gating.is_empty() {
        out["gating"] = json!(gating);
    }
    if !fm.rechecked.is_empty() {
        out["rechecked"] = json!(fm.rechecked);
    }
    if let Some(guidance) = &fm.guidance {
        out["guidance"] = json!(guidance);
    }
    out
}

impl<S: rdm_kernel::store::Store> StoreItems<'_, S> {
    fn tasks(err: rdm_core::error::Error) -> ExtensionError {
        crate::Kit::new("tasks").core(err)
    }

    fn roadmaps(err: rdm_core::error::Error) -> ExtensionError {
        crate::Kit::new("roadmaps").core(err)
    }

    fn reviews(err: rdm_core::error::Error) -> ExtensionError {
        crate::Kit::new("reviews").core(err)
    }

    /// The stem phase identifier `id` of roadmap `roadmap` names, resolved
    /// through `kinds`' phase aliases, or what the roadmaps extension
    /// answers for the roadmap or phase that is missing.
    fn resolve_stem(
        store: &S,
        kinds: &rdm_kernel::kind::KindRegistry,
        project: &str,
        roadmap: &str,
        id: &str,
    ) -> Result<String, ExtensionError> {
        match rdm_core::item_ref::resolve_phase_stem_in(kinds, store, project, roadmap, id)
            .map_err(Self::roadmaps)?
        {
            Ok(stem) => Ok(stem),
            Err(missing) if missing.kind() == rdm_core::vocabulary::ROADMAP => {
                Err(roadmap_not_found(roadmap))
            }
            Err(_) => Err(phase_not_found(id)),
        }
    }

    fn answer(&mut self, op: &str, input: &Value) -> Result<Value, ExtensionError> {
        let project = input["project"].as_str().unwrap_or_default();
        let slug = input["slug"].as_str().unwrap_or_default();
        let roadmap = input["roadmap"].as_str().unwrap_or_default();
        let kinds = self.kinds;
        let store = &mut *self.store;
        match op {
            "task.get" => {
                let (_, doc) = read_task(&*store, kinds, project, slug)
                    .map_err(Self::tasks)?
                    .ok_or_else(|| task_not_found(slug))?;
                task_record(kinds, slug, &doc).map_err(Self::tasks)
            }
            "task.records" | "task.list" => {
                if !store.exists(&rdm_core::paths::project_md_path(project)) {
                    return Err(Self::tasks(rdm_core::error::Error::ProjectNotFound(
                        project.to_string(),
                    )));
                }
                let active = input["active"].as_bool().unwrap_or(false);
                let all = input["status"] == "all";
                let mut slugs: Vec<String> = match kinds.kind(rdm_core::vocabulary::TASK) {
                    Some(_) => kinds
                        .enumerate(
                            &*store,
                            rdm_core::vocabulary::TASK,
                            Some(rdm_core::vocabulary::ACTIVE),
                            &[("project", project)],
                        )
                        .map_err(|err| Self::tasks(err.into()))?
                        .into_iter()
                        .map(|found| found.at.id().to_string())
                        .collect(),
                    None => Vec::new(),
                };
                slugs.sort();
                let mut records = Vec::new();
                for slug in slugs {
                    let (_, doc) = read_task(&*store, kinds, project, &slug)
                        .map_err(Self::tasks)?
                        .ok_or_else(|| task_not_found(&slug))?;
                    let record = task_record(kinds, &slug, &doc).map_err(Self::tasks)?;
                    let stage: Option<rdm_kernel::kind::Lifecycle> =
                        serde_json::from_value(record["lifecycle"].clone()).ok();
                    let keep = match (op, active) {
                        ("task.records", _) => true,
                        (_, false) if all => true,
                        (_, true) => matches!(
                            stage,
                            Some(
                                rdm_kernel::kind::Lifecycle::InProgress
                                    | rdm_kernel::kind::Lifecycle::NeedsReview
                                    | rdm_kernel::kind::Lifecycle::Reviewed
                            )
                        ),
                        (_, false) => !stage.is_some_and(rdm_kernel::kind::Lifecycle::is_terminal),
                    };
                    if keep {
                        records.push(record);
                    }
                }
                Ok(Value::Array(records))
            }
            "task.stamp-review" => {
                let path = task_path(kinds, project, slug).ok_or_else(|| task_not_found(slug))?;
                let doc = rewrite_doc(
                    store,
                    kinds,
                    rdm_core::vocabulary::TASK,
                    &path,
                    &[
                        ("status", Some(json!("needs-review"))),
                        ("completed", None),
                        ("commit", None),
                        ("review_sha", input["sha"].as_str().map(|sha| json!(sha))),
                        (
                            "review_branch",
                            input["branch"].as_str().map(|branch| json!(branch)),
                        ),
                        ("gate_override", None),
                    ],
                    None,
                )
                .map_err(Self::tasks)?
                .ok_or_else(|| task_not_found(slug))?;
                task_record(kinds, slug, &doc).map_err(Self::tasks)
            }
            "task.fold-into" => {
                let stem = input["stem"].as_str().unwrap_or_default();
                let path = task_path(kinds, project, slug).ok_or_else(|| task_not_found(slug))?;
                let doc = rewrite_doc(
                    store,
                    kinds,
                    rdm_core::vocabulary::TASK,
                    &path,
                    &[
                        ("status", Some(json!("done"))),
                        (
                            "completed",
                            Some(json!(jiff::ZonedDateTime::now().date().to_string())),
                        ),
                        ("commit", None),
                        ("review_sha", None),
                        ("review_branch", None),
                        ("gate_override", None),
                    ],
                    Some(&|body: &str| folded_body(body, roadmap, stem)),
                )
                .map_err(Self::tasks)?
                .ok_or_else(|| task_not_found(slug))?;
                task_record(kinds, slug, &doc).map_err(Self::tasks)
            }
            "roadmap.get" => read_roadmap(&*store, kinds, project, slug)
                .map_err(Self::roadmaps)?
                .map(|doc| json!({ "slug": slug, "title": doc.frontmatter.title }))
                .ok_or_else(|| roadmap_not_found(slug)),
            "roadmap.show" => {
                read_roadmap(&*store, kinds, project, slug)
                    .map_err(Self::roadmaps)?
                    .ok_or_else(|| roadmap_not_found(slug))?;
                let phases = list_phases(&*store, kinds, project, slug).map_err(Self::roadmaps)?;
                let done = phases
                    .iter()
                    .filter(|(_, doc)| phase_terminal(kinds, &doc.frontmatter.status))
                    .count();
                Ok(json!({
                    "slug": slug,
                    "total_phases": phases.len(),
                    "done_phases": done,
                    "progress": format!("{done}/{} done", phases.len()),
                }))
            }
            "roadmap.records" => {
                if !store.exists(&rdm_core::paths::project_md_path(project)) {
                    return Err(Self::roadmaps(rdm_core::error::Error::ProjectNotFound(
                        project.to_string(),
                    )));
                }
                let lenient = input["lenient"].as_bool().unwrap_or(false);
                let mut records = Vec::new();
                let roadmaps =
                    enumerate_active(&*store, kinds, rdm_core::vocabulary::ROADMAP, project)
                        .map_err(Self::roadmaps)?;
                for (slug, path) in roadmaps {
                    let doc = read_item::<RoadmapFields>(
                        &*store,
                        kinds,
                        rdm_core::vocabulary::ROADMAP,
                        &path,
                    )
                    .map_err(Self::roadmaps)?
                    .ok_or_else(|| roadmap_not_found(&slug))?;
                    let fm = &doc.frontmatter;
                    let phases = match list_phases(&*store, kinds, project, &slug) {
                        Ok(phases) => Some(phases),
                        Err(_) if lenient => None,
                        Err(err) => return Err(Self::roadmaps(err)),
                    };
                    let statuses: Vec<&str> = phases
                        .iter()
                        .flatten()
                        .map(|(_, doc)| doc.frontmatter.status.as_str())
                        .collect();
                    let mut out = json!({
                        "slug": slug,
                        "title": fm.title,
                        "body": doc.body,
                        "status": computed_status(&statuses),
                        "phases": phases.as_ref().map(|phases| {
                            phases
                                .iter()
                                .map(|(stem, phase)| phase_record(kinds, &slug, stem, phase))
                                .collect::<Vec<_>>()
                        }),
                    });
                    if let Some(priority) = &fm.priority {
                        out["priority"] = json!(priority.to_string());
                    }
                    if let Some(tags) = &fm.tags {
                        out["tags"] = json!(tags);
                    }
                    if let Some(dependencies) = &fm.dependencies {
                        out["dependencies"] = json!(
                            dependencies
                                .iter()
                                .map(|entry| bare_dependency(entry))
                                .collect::<Vec<_>>()
                        );
                    }
                    records.push(out);
                }
                Ok(Value::Array(records))
            }
            "phase.get" => {
                let id = input["stem"].as_str().unwrap_or_default();
                let stem = Self::resolve_stem(&*store, kinds, project, roadmap, id)?;
                read_phase(&*store, kinds, project, roadmap, &stem)
                    .map_err(Self::roadmaps)?
                    .map(|doc| phase_record(kinds, roadmap, &stem, &doc))
                    .ok_or_else(|| phase_not_found(&stem))
            }
            "phase.stamp-review" => {
                let stem = input["stem"].as_str().unwrap_or_default();
                let path = phase_path(kinds, project, roadmap, stem)
                    .filter(|path| store.exists(path))
                    .ok_or_else(|| phase_not_found(stem))?;
                rewrite_doc(
                    store,
                    kinds,
                    rdm_core::vocabulary::PHASE,
                    &path,
                    &[
                        ("status", Some(json!("needs-review"))),
                        ("completed", None),
                        ("commit", None),
                        ("review_sha", input["sha"].as_str().map(|sha| json!(sha))),
                        (
                            "review_branch",
                            input["branch"].as_str().map(|branch| json!(branch)),
                        ),
                        ("gate_override", None),
                    ],
                    None,
                )
                .map_err(Self::roadmaps)?;
                read_phase(&*store, kinds, project, roadmap, stem)
                    .map_err(Self::roadmaps)?
                    .map(|doc| phase_record(kinds, roadmap, stem, &doc))
                    .ok_or_else(|| phase_not_found(stem))
            }
            "review.records" => {
                if !store.exists(&rdm_core::paths::project_md_path(project)) {
                    return Err(Self::reviews(rdm_core::error::Error::ProjectNotFound(
                        project.to_string(),
                    )));
                }
                let with_bodies = !input["no_body"].as_bool().unwrap_or(false);
                let mut reviews =
                    enumerate_active(&*store, kinds, rdm_core::vocabulary::REVIEW, project)
                        .map_err(Self::reviews)?;
                reviews.sort();
                let mut records = Vec::new();
                for (id, path) in reviews {
                    let doc = read_item::<ReviewFields>(
                        &*store,
                        kinds,
                        rdm_core::vocabulary::REVIEW,
                        &path,
                    )
                    .map_err(Self::reviews)?
                    .expect("an enumerated review exists");
                    records.push(review_record(&id, &doc, with_bodies));
                }
                Ok(Value::Array(records))
            }
            other => Err(ExtensionError::new(
                "host.unknown-operation",
                format!("no registered extension offers operation `{other}`"),
                ErrorClass::NotFound,
            )),
        }
    }
}

impl<S: rdm_kernel::store::Store> crate::items::Calls for StoreItems<'_, S> {
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        self.calls.push(format!("{op} {input}"));
        self.answer(op, &input)
    }

    fn kinds(&self) -> &rdm_kernel::kind::KindRegistry {
        self.kinds
    }
}

impl<S: rdm_kernel::store::Store> rdm_kernel::store::Store for StoreItems<'_, S> {
    fn read(&self, path: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<String> {
        self.store.read(path)
    }

    fn exists(&self, path: &rdm_kernel::store::RelPath) -> bool {
        self.store.exists(path)
    }

    fn list(
        &self,
        path: &rdm_kernel::store::RelPath,
    ) -> rdm_kernel::Result<Vec<rdm_kernel::store::DirEntry>> {
        self.store.list(path)
    }

    fn write(
        &mut self,
        path: &rdm_kernel::store::RelPath,
        content: String,
    ) -> rdm_kernel::Result<()> {
        self.store.write(path, content)
    }

    fn delete(&mut self, path: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<()> {
        self.store.delete(path)
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.store.commit()
    }

    fn discard(&mut self) {
        self.store.discard();
    }

    fn modified(
        &self,
        path: &rdm_kernel::store::RelPath,
    ) -> rdm_kernel::Result<Option<std::time::SystemTime>> {
        self.store.modified(path)
    }
}

impl<S: rdm_kernel::store::VersionedStore> rdm_kernel::store::VersionedStore for StoreItems<'_, S> {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.store.head_sha()
    }

    fn fetch_body_at(
        &self,
        path: &rdm_kernel::store::RelPath,
        sha: &str,
    ) -> rdm_kernel::Result<String> {
        self.store.fetch_body_at(path, sha)
    }

    fn revisions_of(
        &self,
        path: &rdm_kernel::store::RelPath,
    ) -> rdm_kernel::Result<Vec<rdm_kernel::store::Revision>> {
        self.store.revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.store.resolve_revision(rev)
    }
}
