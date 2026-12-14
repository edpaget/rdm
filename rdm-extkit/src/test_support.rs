//! A stand-in for the extensions that serve plan items, for tests that
//! prove an extension reads items only through the host's item operations
//! ([`crate::items`]).
//!
//! [`ItemsStub`] offers `phase.get`, `task.get`, `task.records`,
//! `task.list`, `task.stamp-review`, `roadmap.get` and `roadmap.show` over a
//! fixed table ([`Items`]), and records every call as `<op> <input>`. An
//! item it knows exists only in the table, never on disk, so a test that
//! finds one proves the read went through the host.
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

/// A stand-in for the roadmaps and tasks extensions over [`Items`], which
/// records each call as `<op> <input>`.
pub struct ItemsStub {
    pub items: Items,
    pub calls: Arc<Mutex<Vec<String>>>,
    /// Offer only the `task.*` operations, so the stand-in can share a host
    /// with the roadmaps extension itself.
    pub tasks_only: bool,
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
    /// roadmap, as `phase.get` resolves one.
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
            siblings.clone().find(|p| p.stem == id)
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
        record["review_sha"] = input["sha"].clone();
        if let Some(branch) = input.get("branch") {
            record["review_branch"] = branch.clone();
        }
        Ok(record)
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
                    "roadmap.get",
                    json!({ "project": project(), "slug": string() }),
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

/// A store that also answers the task item operations from its own typed
/// view of the task kind, as a host with the tasks extension would — a
/// stand-in for tests whose tasks are written to the store rather than
/// listed in [`Items`]. It answers `task.get`, `task.records`, `task.list`
/// (the non-terminal tasks, every one with `status: all`, or the active
/// ones) and `task.stamp-review`; any other operation is the host's
/// `host.unknown-operation`.
pub struct StoreTasks<'a, S>(pub &'a mut S);

impl<S: rdm_core::store::Store> StoreTasks<'_, S> {
    fn core(err: rdm_core::error::Error) -> ExtensionError {
        crate::Kit::new("tasks").core(err)
    }

    fn answer(&mut self, op: &str, input: &Value) -> Result<Value, ExtensionError> {
        let project = input["project"].as_str().unwrap_or_default();
        let slug = input["slug"].as_str().unwrap_or_default();
        let record = |slug: &str, doc: &rdm_core::document::Document<rdm_core::model::Task>| {
            // The keys `task.get` answers (`rdm_ext_tasks::json::TaskRecordJson`),
            // built here because this crate does not depend on the tasks
            // extension.
            let fm = &doc.frontmatter;
            let mut out = json!({
                "kind": "task",
                "slug": slug,
                "ref": format!("task/{slug}"),
                "review_ref": format!("task/{slug}"),
                "project": fm.project,
                "title": fm.title,
                "status": fm.status.to_string(),
                "priority": fm.priority.to_string(),
                "created": fm.created.to_string(),
                "body": doc.body,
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
            if let Some(sha) = &doc.frontmatter.review_sha {
                out["review_sha"] = json!(sha);
            }
            if let Some(branch) = &doc.frontmatter.review_branch {
                out["review_branch"] = json!(branch);
            }
            out
        };
        match op {
            "task.get" => rdm_core::io::load_task(&*self.0, project, slug)
                .map(|doc| record(slug, &doc))
                .map_err(Self::core),
            "task.records" | "task.list" => {
                let tasks = rdm_core::io::list_tasks(&*self.0, project).map_err(Self::core)?;
                let active = input["active"].as_bool().unwrap_or(false);
                let all = input["status"] == "all";
                Ok(Value::Array(
                    tasks
                        .iter()
                        .filter(|(_, doc)| {
                            let status = doc.frontmatter.status;
                            match (op, active) {
                                ("task.records", _) => true,
                                (_, false) if all => true,
                                (_, true) => matches!(
                                    status,
                                    rdm_core::model::TaskStatus::InProgress
                                        | rdm_core::model::TaskStatus::NeedsReview
                                        | rdm_core::model::TaskStatus::Reviewed
                                ),
                                (_, false) => !status.is_terminal(),
                            }
                        })
                        .map(|(slug, doc)| record(slug, doc))
                        .collect(),
                ))
            }
            "task.stamp-review" => {
                let mut doc =
                    rdm_core::io::load_task(&*self.0, project, slug).map_err(Self::core)?;
                doc.frontmatter.status = rdm_core::model::TaskStatus::NeedsReview;
                doc.frontmatter.completed = None;
                doc.frontmatter.commit = None;
                doc.frontmatter.review_sha = input["sha"].as_str().map(str::to_string);
                doc.frontmatter.review_branch = input["branch"].as_str().map(str::to_string);
                rdm_core::io::write_task(&mut *self.0, project, slug, &doc).map_err(Self::core)?;
                Ok(record(slug, &doc))
            }
            other => Err(ExtensionError::new(
                "host.unknown-operation",
                format!("no registered extension offers operation `{other}`"),
                ErrorClass::NotFound,
            )),
        }
    }
}

impl<S: rdm_core::store::Store> crate::items::Calls for StoreTasks<'_, S> {
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        self.answer(op, &input)
    }
}

impl<S: rdm_core::store::Store> rdm_core::store::Store for StoreTasks<'_, S> {
    fn read(&self, path: &rdm_core::store::RelPath) -> rdm_core::kernel::Result<String> {
        self.0.read(path)
    }

    fn exists(&self, path: &rdm_core::store::RelPath) -> bool {
        self.0.exists(path)
    }

    fn list(
        &self,
        path: &rdm_core::store::RelPath,
    ) -> rdm_core::kernel::Result<Vec<rdm_core::store::DirEntry>> {
        self.0.list(path)
    }

    fn write(
        &mut self,
        path: &rdm_core::store::RelPath,
        content: String,
    ) -> rdm_core::kernel::Result<()> {
        self.0.write(path, content)
    }

    fn delete(&mut self, path: &rdm_core::store::RelPath) -> rdm_core::kernel::Result<()> {
        self.0.delete(path)
    }

    fn commit(&mut self) -> rdm_core::kernel::Result<()> {
        self.0.commit()
    }

    fn discard(&mut self) {
        self.0.discard();
    }

    fn modified(
        &self,
        path: &rdm_core::store::RelPath,
    ) -> rdm_core::kernel::Result<Option<std::time::SystemTime>> {
        self.0.modified(path)
    }
}

impl<S: rdm_core::store::VersionedStore> rdm_core::store::VersionedStore for StoreTasks<'_, S> {
    fn head_sha(&self) -> rdm_core::kernel::Result<String> {
        self.0.head_sha()
    }

    fn fetch_body_at(
        &self,
        path: &rdm_core::store::RelPath,
        sha: &str,
    ) -> rdm_core::kernel::Result<String> {
        self.0.fetch_body_at(path, sha)
    }

    fn revisions_of(
        &self,
        path: &rdm_core::store::RelPath,
    ) -> rdm_core::kernel::Result<Vec<rdm_core::store::Revision>> {
        self.0.revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_core::kernel::Result<Option<String>> {
        self.0.resolve_revision(rev)
    }
}
