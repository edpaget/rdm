//! Integration tests for `rdm-measure estimate-eval`: the real binary over
//! corpora built here, of projects that do not exist, against a temporary
//! registry and a fake rater. Nothing in them is mined.

mod measure_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use measure_support::{fails, json, ok, run, stdout};
use rdm_devtools::measure::estimate_history::corpus::{
    CorpusItem, Outcome, PlanAbsent, PlanSnapshot, StageOutcome, to_jsonl,
};
use rdm_devtools::measure::estimate_history::score::{burden, stage_burden};
use serde_json::{Value, json as value};

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

/// A stage reviewed until it was approved after `changes` change requests, or
/// one that nobody reviewed.
fn stage(changes: Option<u32>) -> StageOutcome {
    let mut stage = StageOutcome::default();
    if let Some(changes_requested) = changes {
        stage.observed = true;
        stage.review_rounds = changes_requested + 1;
        stage.changes_requested = changes_requested;
        stage.burden = stage_burden(&stage);
    }
    stage
}

/// A finished item of the `effort` era with a recorded plan, whose planning
/// and implementation met with that many change requests (`None`: nobody
/// reviewed the stage).
fn item(
    project: &str,
    id: &str,
    split: &str,
    planning: Option<u32>,
    implementation: Option<u32>,
) -> CorpusItem {
    let outcome = Outcome {
        plan_changes_requested: planning.unwrap_or(0),
        code_changes_requested: implementation.unwrap_or(0),
        ..Outcome::default()
    };
    CorpusItem {
        project: project.to_owned(),
        id: id.to_owned(),
        kind: id.split('/').next().unwrap_or("task").to_owned(),
        title: format!("Title of {id}"),
        dispatch_sha: "abc".to_owned(),
        dispatched_at: "2026-10-01T00:00:00Z".to_owned(),
        era: "effort".to_owned(),
        split: split.to_owned(),
        pre_dispatch_body: format!("The body of {id}."),
        recorded_difficulty: None,
        final_status: "done".to_owned(),
        burden: burden(&outcome),
        outcome,
        dispatch_units: 0,
        dispatch_units_with_tokens: 0,
        planner: None,
        implementer: None,
        implementation_start: None,
        plan: Some(PlanSnapshot {
            slug: "a-plan".to_owned(),
            approved_at: "2026-10-01T00:00:00Z".parse().expect("time"),
            sha: "abc".to_owned(),
            body: format!("The plan of {id}."),
        }),
        plan_absent: None,
        plan_rounds: Vec::new(),
        planning: stage(planning),
        implementation: stage(implementation),
    }
}

/// `rework` tasks of `project` that were reworked in both stages and `clean`
/// that were not, of which every fourth is held out.
fn tasks(project: &str, rework: usize, clean: usize) -> Vec<CorpusItem> {
    (0..rework + clean)
        .map(|i| {
            let n = Some(u32::from(i < rework));
            let split = if i % 4 == 0 { "heldout" } else { "dev" };
            item(
                project,
                &format!("task/plain-{project}-job-{i}"),
                split,
                n,
                n,
            )
        })
        .collect()
}

/// The files of one study.
struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new(items: &[CorpusItem]) -> Self {
        let files = Self {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        files.write("corpus.jsonl", &to_jsonl(items).expect("jsonl"));
        files.write(
            "projects.json",
            &value!({"orchard": "A", "harbour": "B", "quarry": "C", "mill": "D"}).to_string(),
        );
        files
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, text).expect("write");
        path
    }

    /// Runs `estimate-eval <command>` over the corpus, with `extra` arguments.
    fn eval(&self, command: &str, extra: &[&str]) -> Output {
        let (corpus, projects) = (self.path("corpus.jsonl"), self.path("projects.json"));
        let mut args = vec!["estimate-eval", command];
        args.extend(["--corpus", s(&corpus), "--projects", s(&projects)]);
        args.extend(extra);
        run(&args)
    }
}

/// Asserts that the command failed and printed no result, and returns why.
fn refused(o: &Output) -> String {
    let e = fails(o);
    assert_eq!(stdout(o), "", "a refused command prints no result");
    e
}

#[test]
fn select_groups_the_projects_by_their_counts() {
    // harbour has exactly five of each class for each target; quarry has one
    // planning rework item too few, and mill one clean implementation.
    let mut quarry = tasks("quarry", 5, 9);
    quarry[0] = item("quarry", &quarry[0].id, "dev", Some(0), Some(1));
    let mut mill = tasks("mill", 5, 5);
    mill[9] = item("mill", &mill[9].id, "dev", Some(0), None);
    // Items that count for one target or for none.
    let extra = vec![
        item("orchard", "task/only-planned-here", "dev", Some(2), None),
        item("orchard", "task/only-built-here", "dev", None, Some(0)),
        item("orchard", "task/never-looked-at", "dev", None, None),
        CorpusItem {
            plan: None,
            plan_absent: Some(PlanAbsent::NoPlan),
            ..item("orchard", "task/without-a-plan", "dev", None, Some(1))
        },
    ];
    let items = [
        quarry,
        mill,
        tasks("harbour", 5, 5),
        tasks("rdm", 2, 3),
        tasks("orchard", 6, 8),
        extra,
    ];
    let files = Files::new(&items.concat());
    let counts =
        |rework: usize, no_rework: usize| value!({"rework": rework, "noRework": no_rework});
    let project = |label: &str, group: &str, planning: Value, implementation: Value| value!({"label": label, "group": group, "planning": planning, "implementation": implementation});
    let want = value!({
        "rule": {"minRework": 5, "minNoRework": 5, "tuningProjects": 2},
        "projects": [
            project("A", "tuning", counts(7, 8), counts(6, 9)),
            project("rdm", "tuning", counts(2, 3), counts(2, 3)),
            project("B", "held-out", counts(5, 5), counts(5, 5)),
            project("C", "left-out", counts(4, 10), counts(5, 9)),
            project("D", "left-out", counts(5, 5), counts(5, 4)),
        ],
    });
    let printed = ok(&files.eval("select", &[]));
    assert_eq!(json(&printed), want);
    let out = files.path("heldout-projects.json");
    assert_eq!(ok(&files.eval("select", &["--out", s(&out)])), "");
    assert_eq!(std::fs::read_to_string(&out).expect("selection"), printed);
}

#[test]
fn select_reads_several_corpora_and_refuses_an_item_that_occurs_twice() {
    let files = Files::new(&tasks("rdm", 1, 2));
    let more = files.write(
        "more.jsonl",
        &to_jsonl(&tasks("orchard", 5, 6)).expect("jsonl"),
    );
    let printed = json(&ok(&files.eval("select", &["--corpus", s(&more)])));
    assert_eq!(printed["projects"][0]["planning"]["noRework"], 6);
    assert_eq!(printed["projects"][1]["planning"]["noRework"], 2);

    let again = files.path("corpus.jsonl");
    let e = refused(&files.eval("select", &["--corpus", s(&again)]));
    assert!(e.contains("rdm task/plain-rdm-job-0 occurs twice"), "{e}");
}

#[test]
fn a_project_without_a_label_is_refused() {
    let files = Files::new(&[tasks("rdm", 1, 1), tasks("orchard", 1, 1)].concat());
    files.write("projects.json", "{}");
    let e = refused(&files.eval("select", &[]));
    assert!(e.contains("\"orchard\" has no label"), "{e}");
    files.write("projects.json", r#"{"orchard": "rdm"}"#);
    let e = refused(&files.eval("select", &[]));
    assert!(e.contains("two projects have the label"), "{e}");
}
