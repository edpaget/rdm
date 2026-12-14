//! The worktrees extension reaches plan items only through the host's item
//! operations — `phase.get`, `task.get`, `roadmap.get`, and `roadmap.show`
//! for a roadmap's progress: every test runs over an **empty** store, with
//! a stand-in answering those operations, so a direct store read would find
//! nothing.

mod support;

use std::path::{Path, PathBuf};

use rdm_core::item_ref::ItemRef;
use rdm_core::model::{PhaseStatus, ReviewTarget};
use rdm_core::ops::status_write::{SourceBinding, SourceStamp, WorktreeStatus};
use rdm_core::source::{LinkedWorktree, WorktreeRepo};
use rdm_core::store::MemoryStore;
use rdm_core::worktree::WorktreeObservation;
use rdm_ext_worktrees::items::WorktreeItemError;
use rdm_ext_worktrees::json::ItemStateJson;
use rdm_ext_worktrees::status::{StatusRequest, WorktreePorts, worktree_status};
use rdm_ext_worktrees::{Error, PlanItems, TopLevel};
use rdm_host::{Ports, RepoPorts, Workspace};
use serde_json::json;
use support::{Items, Phase, Task, context, host, host_without_items, unreadable_error};

fn phase(roadmap: &str, stem: &str) -> ItemRef {
    ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }
}

fn task(slug: &str) -> ItemRef {
    ItemRef::Task {
        slug: slug.to_string(),
    }
}

fn roadmap(slug: &str) -> ItemRef {
    ItemRef::Roadmap {
        roadmap: slug.to_string(),
    }
}

#[test]
fn item_is_done_answers_each_arm() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert!(items.is_done("proj", &phase("rm", "phase-1-done")));
    assert!(!items.is_done("proj", &phase("rm", "phase-2-open")));
    assert!(items.is_done("proj", &task("done-task")));
    assert!(!items.is_done("proj", &task("open-task")));
    assert!(items.is_done("proj", &roadmap("finished")));
    assert!(!items.is_done("proj", &roadmap("rm")));
    // A roadmap with no phases is not done.
    assert!(!items.is_done("proj", &roadmap("empty")));
    assert_eq!(calls.lock().unwrap().len(), 7, "one show call per question");
}

#[test]
fn item_is_done_is_false_for_a_missing_item_or_a_plan() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert!(!items.is_done("proj", &phase("rm", "phase-9-gone")));
    assert!(!items.is_done("proj", &task("gone")));
    assert!(!items.is_done("proj", &roadmap("gone")));
    let plan = ItemRef::Plan {
        slug: "p".to_string(),
    };
    assert!(!items.is_done("proj", &plan));
    assert_eq!(
        calls.lock().unwrap().len(),
        3,
        "a plan keys no worktree and is never looked up"
    );
}

#[test]
fn resolve_worktree_item_resolves_a_phase_number_and_keeps_existing_items() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert_eq!(
        items.resolve("proj", phase("rm", "2")),
        Ok(phase("rm", "phase-2-open"))
    );
    assert_eq!(
        items.resolve("proj", phase("rm", "phase-1-done")),
        Ok(phase("rm", "phase-1-done"))
    );
    assert_eq!(
        items.resolve("proj", task("open-task")),
        Ok(task("open-task"))
    );
    assert_eq!(items.resolve("proj", roadmap("rm")), Ok(roadmap("rm")));
    let calls = calls.lock().unwrap();
    assert!(
        calls[0].starts_with("phase.get ") && calls[0].contains(r#""stem":"2""#),
        "the number is resolved by phase.get: {calls:?}"
    );
    assert!(
        calls[3].starts_with("roadmap.get "),
        "a roadmap's existence is read from it alone: {calls:?}"
    );
}

#[test]
fn resolve_worktree_item_refusals_name_the_listing_command() {
    let (mut host, _) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let mut refusal = |item: ItemRef| items.resolve("proj", item).unwrap_err().to_string();
    assert_eq!(
        refusal(phase("rm", "9")),
        "unknown item 'rm/9' — check `rdm phase list`"
    );
    assert_eq!(
        refusal(phase("gone", "1")),
        "unknown item 'gone/1' — check `rdm phase list`"
    );
    assert_eq!(
        refusal(phase("rm", "no-such-phase")),
        "phase 'rm/no-such-phase' not found — check `rdm phase list`"
    );
    assert_eq!(
        refusal(task("gone")),
        "task 'gone' not found — check `rdm task list`"
    );
    assert_eq!(
        refusal(roadmap("gone")),
        "roadmap 'gone' not found — check `rdm roadmap list`"
    );
    assert_eq!(
        refusal(ItemRef::Plan {
            slug: "p".to_string()
        }),
        "'plan/p' has no worktree — use <roadmap>, <roadmap>/<phase>, or task/<slug>"
    );
    assert!(matches!(
        items.resolve("proj", phase("rm", "9")),
        Err(WorktreeItemError::UnknownPhase { .. })
    ));
}

#[test]
fn the_recorded_started_head_and_a_phase_stem_come_from_the_item_operations() {
    let mut fixture = Items::standard();
    fixture.phases.push(Phase {
        roadmap: "rm",
        number: 3,
        stem: "phase-3-begun",
        status: "in-progress",
        started_head: Some("c".repeat(40)),
    });
    fixture.tasks.push(Task {
        slug: "begun",
        status: "in-progress",
        started_head: Some("d".repeat(40)),
    });
    let (mut host, _) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert_eq!(
        items
            .started_head("proj", &phase("rm", "phase-3-begun"))
            .unwrap(),
        Some("c".repeat(40))
    );
    assert_eq!(
        items.started_head("proj", &task("begun")).unwrap(),
        Some("d".repeat(40))
    );
    assert_eq!(
        items.started_head("proj", &task("open-task")).unwrap(),
        None
    );
    // An item that does not exist records nothing.
    assert_eq!(items.started_head("proj", &task("gone")).unwrap(), None);
    assert_eq!(
        items.phase_stem("proj", "rm", "3").unwrap(),
        "phase-3-begun"
    );
    assert_eq!(
        items.phase_stem("proj", "rm", "9").unwrap_err().to_string(),
        "phase not found: 9"
    );
    assert!(items.roadmap_exists("proj", "empty").unwrap());
    assert!(!items.roadmap_exists("proj", "gone").unwrap());
}

#[test]
fn a_sibling_phase_that_does_not_parse_leaves_the_item_itself_readable() {
    let mut fixture = Items::standard();
    fixture.phases[1].started_head = Some("c".repeat(40));
    fixture.unreadable = vec!["phase/rm/phase-1-done"];
    let (mut host, calls) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));

    let open = phase("rm", "phase-2-open");
    assert_eq!(items.resolve("proj", open.clone()), Ok(open.clone()));
    assert_eq!(
        items.started_head("proj", &open).unwrap(),
        Some("c".repeat(40))
    );
    assert_eq!(
        items.state("proj", &ReviewTarget::Item(open.clone())),
        Some(ItemStateJson::Phase {
            status: PhaseStatus::InProgress
        })
    );
    assert_eq!(items.resolve("proj", roadmap("rm")), Ok(roadmap("rm")));
    assert!(items.roadmap_exists("proj", "rm").unwrap());

    // A roadmap's done-ness and progress are read from its phases, one of
    // which does not parse: it is not done, and has no state to report.
    assert!(!items.is_done("proj", &roadmap("rm")));
    assert_eq!(
        items.state("proj", &ReviewTarget::Item(roadmap("rm"))),
        None
    );
    // A number is resolved against every phase of the roadmap: the
    // failure is the unparseable phase's own.
    assert_eq!(
        items.resolve("proj", phase("rm", "2")),
        Err(WorktreeItemError::Lookup(unreadable_error(
            "phase/rm/phase-1-done"
        )))
    );
    let calls = calls.lock().unwrap();
    assert!(
        calls
            .iter()
            .all(|c| !c.starts_with("phase.show ") && !c.starts_with("task.show ")),
        "{calls:?}"
    );
}

#[test]
fn an_item_that_does_not_parse_is_a_failed_lookup_not_an_absent_item() {
    let mut fixture = Items::standard();
    fixture.unreadable = vec!["phase/rm/phase-2-open", "task/open-task", "roadmap/empty"];
    let (mut host, _) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));

    for (item, label) in [
        (phase("rm", "phase-2-open"), "phase/rm/phase-2-open"),
        (task("open-task"), "task/open-task"),
        (roadmap("empty"), "roadmap/empty"),
    ] {
        let failed = items.resolve("proj", item.clone()).unwrap_err();
        assert_eq!(
            failed,
            WorktreeItemError::Lookup(unreadable_error(label)),
            "{label}"
        );
        assert_eq!(failed.to_string(), format!("failed to parse {label}.md"));
        assert!(!items.is_done("proj", &item), "a read error never prunes");
    }
    for (item, label) in [
        (phase("rm", "phase-2-open"), "phase/rm/phase-2-open"),
        (task("open-task"), "task/open-task"),
    ] {
        assert!(
            matches!(
                items.started_head("proj", &item),
                Err(Error::Lookup(err)) if err == unreadable_error(label)
            ),
            "{label}"
        );
    }
    assert!(matches!(
        items.roadmap_exists("proj", "empty"),
        Err(Error::Lookup(err)) if err == unreadable_error("roadmap/empty")
    ));
}

#[test]
fn without_the_item_operations_every_read_reports_them_missing() {
    let mut host = host_without_items();
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let unknown = |err: &rdm_host::ExtensionError, op: &str| {
        err.code == "host.unknown-operation" && err.message.contains(&format!("`{op}`"))
    };

    for (item, op) in [
        (phase("rm", "2"), "phase.get"),
        (phase("rm", "phase-2-open"), "phase.get"),
        (task("open-task"), "task.get"),
        (roadmap("rm"), "roadmap.get"),
    ] {
        let failed = items.resolve("proj", item.clone()).unwrap_err();
        assert!(
            matches!(&failed, WorktreeItemError::Lookup(err) if unknown(err, op)),
            "{failed:?}"
        );
        assert!(!items.is_done("proj", &item));
    }
    for (item, op) in [
        (phase("rm", "phase-2-open"), "phase.get"),
        (task("open-task"), "task.get"),
    ] {
        assert!(
            matches!(items.started_head("proj", &item), Err(Error::Lookup(err)) if unknown(&err, op)),
            "{item:?}"
        );
    }
    assert!(matches!(
        items.roadmap_exists("proj", "rm"),
        Err(Error::Lookup(err)) if unknown(&err, "roadmap.get")
    ));
}

/// A source repository with one registered worktree for roadmap `rm` at
/// `/wt/rm` on `roadmap/rm`, clean, whose base resolution records the
/// candidate it was asked about: every revision resolves to itself and is
/// an ancestor of HEAD.
struct ScriptedRepo;

impl WorktreeRepo for ScriptedRepo {
    fn linked_worktrees(&self) -> rdm_core::kernel::Result<Vec<LinkedWorktree>> {
        Ok(vec![LinkedWorktree {
            key: "rm".to_string(),
            branch: "roadmap/rm".to_string(),
            path: PathBuf::from("/wt/rm"),
        }])
    }

    fn status_porcelain(&self, _: &Path) -> rdm_core::kernel::Result<String> {
        Ok(String::new())
    }

    fn current_branch(&self, _: &Path) -> rdm_core::kernel::Result<Option<String>> {
        Ok(Some("roadmap/rm".to_string()))
    }

    fn head(&self, _: &Path) -> rdm_core::kernel::Result<String> {
        Ok("f".repeat(40))
    }

    fn resolve_commit(&self, _: &Path, rev: &str) -> rdm_core::kernel::Result<String> {
        Ok(if rev == "HEAD" {
            "f".repeat(40)
        } else {
            rev.to_string()
        })
    }

    fn is_ancestor(&self, _: &Path, _: &str, _: &str) -> rdm_core::kernel::Result<bool> {
        Ok(true)
    }

    fn merge_base(&self, _: &Path, a: &str, _: &str) -> rdm_core::kernel::Result<String> {
        Ok(format!("merge-base-of-{a}"))
    }

    fn changed_paths(&self, _: &Path, _: &str, _: &str) -> rdm_core::kernel::Result<Vec<String>> {
        Ok(vec!["src/lib.rs".to_string()])
    }

    fn diff(&self, _: &Path, base: &str, head: &str) -> rdm_core::kernel::Result<String> {
        Ok(format!("diff {base}..{head}"))
    }

    fn common_dir(&self, path: &Path) -> rdm_core::kernel::Result<PathBuf> {
        Ok(path.join(".git"))
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }
}

#[test]
fn review_source_reads_started_head_through_the_host() {
    let mut fixture = Items::standard();
    fixture.phases[1].started_head = Some("c".repeat(40));
    let (mut host, calls) = host(fixture);
    let mut store = MemoryStore::new();
    let repo = ScriptedRepo;
    let workspace = Workspace {
        source: RepoPorts {
            worktrees: Some(&repo),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let context = context();
    let output = host
        .call(
            Ports::new(&mut store, &context).with_workspace(workspace),
            "review.source",
            json!({ "project": "proj", "on": "phase/rm/2" }),
        )
        .unwrap()
        .output;
    assert_eq!(output["item"], "phase/rm/phase-2-open");
    assert_eq!(output["base"], "c".repeat(40), "{output}");
    assert_eq!(output["head"], "f".repeat(40));
    assert!(output.get("baseNote").is_none(), "{output}");
    let calls = calls.lock().unwrap();
    assert!(
        calls.iter().all(|c| c.starts_with("phase.get ")),
        "{calls:?}"
    );
}

/// `review.source` on `on`, over a host whose source repository is
/// [`ScriptedRepo`].
fn review_source(
    host: &mut rdm_host::ExtensionHost<'_>,
    on: &str,
) -> Result<serde_json::Value, rdm_host::ExtensionError> {
    let mut store = MemoryStore::new();
    let repo = ScriptedRepo;
    let workspace = Workspace {
        source: RepoPorts {
            worktrees: Some(&repo),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let context = context();
    host.call(
        Ports::new(&mut store, &context).with_workspace(workspace),
        "review.source",
        json!({ "project": "proj", "on": on }),
    )
    .map(|outcome| outcome.output)
    .map_err(rdm_host::ExtensionError::from)
}

#[test]
fn review_source_keeps_started_head_beside_a_sibling_that_does_not_parse() {
    let mut fixture = Items::standard();
    fixture.phases[1].started_head = Some("c".repeat(40));
    fixture.unreadable = vec!["phase/rm/phase-1-done"];
    let (mut host, _) = host(fixture);
    let output = review_source(&mut host, "phase/rm/phase-2-open").unwrap();
    assert_eq!(output["base"], "c".repeat(40), "{output}");
    assert!(output.get("baseNote").is_none(), "{output}");
}

#[test]
fn review_source_fails_rather_than_widening_when_the_item_cannot_be_read() {
    let mut fixture = Items::standard();
    fixture.phases[1].started_head = Some("c".repeat(40));
    fixture.unreadable = vec!["phase/rm/phase-2-open"];
    let (mut host, _) = host(fixture);
    assert_eq!(
        review_source(&mut host, "phase/rm/phase-2-open").unwrap_err(),
        unreadable_error("phase/rm/phase-2-open")
    );

    let mut host = host_without_items();
    let err = review_source(&mut host, "phase/rm/phase-2-open").unwrap_err();
    assert_eq!(err.code, "host.unknown-operation", "{err:?}");
    assert!(err.message.contains("`phase.get`"), "{err:?}");
}

#[test]
fn worktree_status_answers_what_the_function_computes() {
    let (mut host, _) = host(Items::standard());
    let mut store = MemoryStore::new();
    let repo = ScriptedRepo;
    let item = phase("rm", "phase-2-open");
    let binding = SourceBinding {
        base: Some("b".repeat(40)),
        ..SourceBinding::default()
    };
    let ports = WorktreePorts {
        checkout_worktrees: Ok(&repo),
        source_worktrees: Ok(&repo),
        commit_exists: Box::new(|_, _| Ok(true)),
    };
    let request =
        |source: SourceBinding, start_commit: Option<String>, observe: bool| StatusRequest {
            item: item.clone(),
            source,
            default_branch: "main".to_string(),
            started_head: None,
            start_commit,
            observe,
        };
    for (source, start_commit, observe) in [
        (SourceBinding::default(), None, false),
        (SourceBinding::default(), None, true),
        (binding.clone(), Some("e".repeat(40)), true),
    ] {
        let expected = worktree_status(
            &ports,
            &request(source.clone(), start_commit.clone(), observe),
        )
        .unwrap();
        let workspace = Workspace {
            source: RepoPorts {
                worktrees: Some(&repo),
                ..RepoPorts::default()
            },
            checkout: RepoPorts {
                worktrees: Some(&repo),
                ..RepoPorts::default()
            },
            ..Workspace::default()
        };
        let mut input =
            json!({ "project": "proj", "item": item, "source": source, "observe": observe });
        if let Some(sha) = &start_commit {
            input["start_commit"] = json!(sha);
        }
        let context = context();
        let output = host
            .call(
                Ports::new(&mut store, &context).with_workspace(workspace),
                "worktree.status",
                input,
            )
            .unwrap()
            .output;
        let answered: WorktreeStatus = serde_json::from_value(output).unwrap();
        assert_eq!(answered, expected);
    }
    let bound = worktree_status(&ports, &request(binding, None, true)).unwrap();
    assert_eq!(
        bound.source,
        Some(SourceStamp {
            head: "f".repeat(40),
            branch: "roadmap/rm".to_string()
        })
    );
    assert!(matches!(
        bound.observed,
        Some(WorktreeObservation::Check(_))
    ));
    let none = worktree_status(&ports, &request(SourceBinding::default(), None, false)).unwrap();
    assert_eq!(none, WorktreeStatus::default());
}
