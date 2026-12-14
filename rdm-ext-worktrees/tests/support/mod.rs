//! Shared fixtures for the worktrees extension's integration tests: an
//! isolated `git`, a source repository nested in its own temp dir, and a
//! stand-in for the extensions that serve plan items (`phase.get`,
//! `task.get`, `roadmap.get`, `roadmap.show`), answering from a fixed table
//! and recording every call — so a test proves the worktrees extension
//! reads items only through those operations.
//!
//! `git` here mirrors `rdm-git`'s and `rdm-cli`'s `git_test_support.rs`:
//! every inherited variable that would redirect git is cleared and the
//! global and system config are `/dev/null`, so no fixture inherits the
//! invoking developer's git config. The source repo is rooted one level
//! below its temp dir because `rdm worktree add` places worktrees beside
//! the repo root, which must stay inside the temp dir to be cleaned up.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use rdm_extkit::Kit;
use rdm_extkit::schema::{boolean, object, project, string};
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec,
};
use serde_json::{Value, json};
use tempfile::TempDir;

/// Runs `git` in `dir`, isolated from the developer's git config and from
/// any inherited variable that would point it at another repository.
///
/// # Panics
///
/// When the command fails, printing its argv and stderr.
pub fn git(dir: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// A source repo with one commit on `main`, at `<temp>/repo`. Keep the
/// returned temp dir alive.
pub fn repo_fixture() -> (PathBuf, TempDir) {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "# project").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "initial"]);
    (repo, parent)
}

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
}

/// The plan items the stand-in answers for: every roadmap is the set of
/// phases naming it, plus any roadmap listed with no phases. An item whose
/// label (`phase/<roadmap>/<stem>`, `task/<slug>`, `roadmap/<slug>`) is
/// `unreadable` exists but does not parse: reading it fails with
/// [`unreadable_error`], and so does `roadmap.show` of a roadmap one of
/// whose phases is unreadable.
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
    pub fn standard() -> Items {
        let phase = |roadmap, number, stem, status| Phase {
            roadmap,
            number,
            stem,
            status,
            started_head: None,
        };
        let task = |slug, status| Task {
            slug,
            status,
            started_head: None,
        };
        Items {
            phases: vec![
                phase("rm", 1, "phase-1-done", "done"),
                phase("rm", 2, "phase-2-open", "in-progress"),
                phase("finished", 1, "phase-1-only", "wont-fix"),
            ],
            tasks: vec![task("done-task", "done"), task("open-task", "open")],
            empty_roadmaps: vec!["empty"],
            unreadable: Vec::new(),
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
}

const STUB: Kit = Kit::new("items-stub");

fn not_found(code: &str, message: String) -> ExtensionError {
    ExtensionError::new(code, message, ErrorClass::NotFound)
}

/// A stand-in for the roadmaps and tasks extensions: it offers
/// `phase.get`, `task.get`, `roadmap.get` and `roadmap.show` over
/// [`Items`], and records each call as `<op> <input>`.
pub struct ItemsStub {
    pub items: Items,
    pub calls: Arc<Mutex<Vec<String>>>,
}

impl ItemsStub {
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

    fn task_get(&self, input: &Value) -> Result<Value, ExtensionError> {
        let slug = input["slug"].as_str().unwrap_or_default();
        let Some(task) = self.items.tasks.iter().find(|t| t.slug == slug) else {
            return Err(not_found(
                "tasks.task-not-found",
                format!("task not found: {slug}"),
            ));
        };
        self.items.read(&format!("task/{slug}"))?;
        let mut out = json!({ "slug": slug, "status": task.status });
        if let Some(head) = &task.started_head {
            out["started_head"] = json!(head);
        }
        Ok(out)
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

fn stub_op(name: &str, properties: Value) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("Stand-in {name}"),
        input: object(&["project"], properties),
        output: json!({ "type": "object" }),
        mutates: false,
        hints: rdm_extkit::hints(&[], None),
        renders: Vec::new(),
    }
}

impl Extension for ItemsStub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        STUB.manifest(
            "0.1.0",
            vec![
                stub_op(
                    "phase.get",
                    json!({ "project": project(), "roadmap": string(), "stem": string() }),
                ),
                stub_op(
                    "task.get",
                    json!({ "project": project(), "slug": string() }),
                ),
                stub_op(
                    "roadmap.get",
                    json!({ "project": project(), "slug": string() }),
                ),
                stub_op(
                    "roadmap.show",
                    json!({ "project": project(), "slug": string(), "no_body": boolean() }),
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
        self.calls.lock().unwrap().push(format!("{op} {raw}"));
        match op {
            "phase.get" => self.phase_get(&raw),
            "task.get" => self.task_get(&raw),
            "roadmap.get" => self.roadmap_get(&raw),
            "roadmap.show" => self.roadmap_show(&raw),
            other => Err(STUB.unknown_operation(other)),
        }
    }
}

/// A host over the worktrees extension and a stand-in answering for
/// `items`, with the stand-in's call log.
pub fn host(items: Items) -> (ExtensionHost<'static>, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()))
        .extension(Box::new(ItemsStub {
            items,
            calls: Arc::clone(&calls),
        }))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

/// A host over the worktrees extension alone: no extension offers the item
/// operations, as in a build without the roadmaps and tasks extensions.
pub fn host_without_items() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A call context with an actor.
pub fn context() -> CallContext {
    CallContext::new(Some("tester".to_string()))
}
