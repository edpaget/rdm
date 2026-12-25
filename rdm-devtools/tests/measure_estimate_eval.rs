//! Integration tests for `rdm-measure estimate-eval`: the real binary over
//! corpora built here, of projects that do not exist, against a temporary
//! registry and a fake rater. Nothing in them is mined.

mod measure_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use measure_support::{fails, json, ok, run, stderr, stdout};
use rdm_devtools::measure::DEFAULT_HOST_TIMEOUT;
use rdm_devtools::measure::estimate_history::corpus::{
    CorpusItem, Outcome, PlanAbsent, PlanRound, PlanSnapshot, StageOutcome, to_jsonl,
};
use rdm_devtools::measure::estimate_history::prompt::{
    EstimatorPrompt, NodeEstimatorPrompt, default_estimator_lib,
};
use rdm_devtools::measure::estimate_history::score::{burden, stage_burden};
use rdm_ext_reviews::model::Verdict;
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

/// The items of a whole study: rdm and orchard tune, harbour is held out and
/// quarry left out.
fn study_items() -> Vec<CorpusItem> {
    [
        tasks("rdm", 6, 10),
        tasks("orchard", 8, 12),
        tasks("harbour", 5, 7),
        tasks("quarry", 1, 2),
    ]
    .concat()
}

fn jsonl(text: &str) -> Vec<Value> {
    text.lines().map(json).collect()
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

    /// The files of a study of `items`, with the selection the rule gives.
    fn study(items: &[CorpusItem]) -> Self {
        let files = Self::new(items);
        std::fs::create_dir(files.path("registry")).expect("registry");
        let out = files.path("registry/heldout-projects.json");
        ok(&files.eval("select", &["--out", s(&out)]));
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

    /// Runs `estimate-eval <command>` against the registry.
    fn study_eval(&self, command: &str, extra: &[&str]) -> Output {
        let registry = self.path("registry");
        self.eval(command, &[&["--registry", s(&registry)], extra].concat())
    }

    fn prompts(&self, split: &str, extra: &[&str]) -> Output {
        self.study_eval("prompts", &[&["--split", split], extra].concat())
    }

    /// Writes an estimator module of which `functions` are the exports.
    fn module(&self, name: &str, functions: &str) -> PathBuf {
        self.write(name, functions)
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

#[test]
fn prompts_come_from_the_estimator_modules_own_builder() {
    let items = study_items();
    let files = Files::study(&items);
    let prompts = jsonl(&ok(&files.prompts("dev", &[])));
    let dev: Vec<&CorpusItem> = items
        .iter()
        .filter(|i| ["rdm", "orchard"].contains(&i.project.as_str()) && i.split == "dev")
        .collect();
    assert_eq!(prompts.len(), dev.len());
    let mut node = NodeEstimatorPrompt::start(&default_estimator_lib(), DEFAULT_HOST_TIMEOUT)
        .unwrap_or_else(|e| panic!("{e}"));
    for (p, item) in prompts.iter().zip(&dev) {
        assert_eq!(
            (&p["project"], &p["id"]),
            (&value!(item.project), &value!(item.id))
        );
        let body = node.body_prompt(&item.pre_dispatch_body).unwrap();
        assert_eq!(p["prompt"], value!(body));
        // Today's prompt reads the body for both, so one rating serves both.
        assert_eq!(p["targets"], value!(["planning", "implementation"]));
        assert_eq!(p["input"], "body");
    }
    node.shutdown().expect("shutdown");

    // A candidate copy with an edited buildEstimatorPrompt changes the hashes.
    let original = std::fs::read_to_string(default_estimator_lib()).expect("estimate.mjs");
    let agent = "You are a difficulty-estimation agent";
    let edited = original.replacen(agent, "You are a CANDIDATE difficulty-estimation agent", 1);
    assert_ne!(original, edited);
    let candidate = files.module("estimate.mjs", &edited);
    let out = files.path("prompts.jsonl");
    let args = ["--estimator-lib", s(&candidate), "--out", s(&out)];
    assert_eq!(ok(&files.prompts("dev", &args)), "");
    let theirs = jsonl(&std::fs::read_to_string(&out).expect("prompts"));
    assert_ne!(prompts[0]["promptSha256"], theirs[0]["promptSha256"]);
    assert_ne!(
        prompts[0]["estimatorLibSha256"],
        theirs[0]["estimatorLibSha256"]
    );
    assert!(theirs[0]["prompt"].as_str().unwrap().contains("CANDIDATE"));
}

/// An estimator whose implementation prompt repeats what it is given.
const ECHO: &str = "export const buildEstimatorPrompt = (body) => `BODY ${body}`;
export const buildImplementationEstimatorPrompt = (input) => `PLAN ${JSON.stringify(input)}`;
";

#[test]
fn the_implementation_prompt_reads_the_plan_and_its_reviews() {
    let round = |hour: u32, verdict, summary: &str, comments: &[&str]| PlanRound {
        review: format!("review-{hour}"),
        plan: "a-plan".to_owned(),
        submitted: format!("2026-10-01T{hour:02}:00:00Z")
            .parse()
            .expect("time"),
        verdict,
        summary: summary.to_owned(),
        comments: comments.iter().map(|c| (*c).to_owned()).collect(),
    };
    let mut items = study_items();
    let at = items
        .iter()
        .position(|i| i.split == "dev")
        .expect("a dev item");
    items[at].plan_rounds = vec![
        round(
            1,
            Verdict::RequestChanges,
            "Say which crates.",
            &["Count them.", "Name them."],
        ),
        round(2, Verdict::Approve, "Good now.", &[]),
    ];
    items[at].implementation_start = Some(
        serde_json::from_value(value!({"at": "2026-10-02T00:00:00Z", "source": "dispatch-index"}))
            .expect("a start"),
    );
    let files = Files::study(&items);
    let echo = files.module("echo.mjs", ECHO);
    let o = files.prompts("dev", &["--estimator-lib", s(&echo)]);
    let of_item: Vec<Value> = jsonl(&ok(&o))
        .into_iter()
        .filter(|p| p["project"] == *items[at].project && p["id"] == *items[at].id)
        .collect();
    assert_eq!(of_item.len(), 2, "one for each target");
    let [planning, implementation] = [&of_item[0], &of_item[1]];
    assert_eq!(planning["targets"], value!(["planning"]));
    assert_eq!(planning["input"], "body");
    assert_eq!(
        planning["prompt"],
        format!("BODY {}", items[at].pre_dispatch_body)
    );
    assert_eq!(implementation["targets"], value!(["implementation"]));
    assert_eq!(implementation["input"], "plan");
    let prompt = implementation["prompt"].as_str().expect("a prompt");
    let given = json(prompt.strip_prefix("PLAN ").expect("the plan prompt"));
    assert_eq!(
        given,
        value!({
            "plan": format!("The plan of {}.", items[at].id),
            "reviews": [
                {
                    "verdict": "request-changes",
                    "summary": "Say which crates.",
                    "comments": ["Count them.", "Name them."],
                },
                {"verdict": "approve", "summary": "Good now.", "comments": []},
            ],
        }),
        "the plan and what its reviews said, oldest first, and nothing else"
    );
    let summary = json(stderr(&o).trim());
    assert_eq!(summary["targets"]["planning"]["input"], "body");
    assert_eq!(summary["targets"]["implementation"]["input"], "plan");

    let one = ["--estimator-lib", s(&echo), "--target", "implementation"];
    let only = jsonl(&ok(&files.prompts("dev", &one)));
    assert!(
        only.iter()
            .all(|p| p["targets"] == value!(["implementation"]))
    );
}

#[test]
fn each_split_has_only_its_own_items_and_says_what_it_left_out() {
    let mut items = study_items();
    // Reviewed for planning only, and for neither.
    items.push(item("rdm", "task/only-planned-here", "dev", Some(1), None));
    items.push(item("rdm", "task/never-looked-at", "dev", None, None));
    let files = Files::study(&items);
    let built = |split: &str| {
        let o = files.prompts(split, &[]);
        let items: Vec<(String, String)> = jsonl(&ok(&o))
            .iter()
            .map(|p| {
                [&p["project"], &p["id"]]
                    .map(|v| v.as_str().unwrap().to_owned())
                    .into()
            })
            .collect();
        (items, json(stderr(&o).trim()))
    };
    let (dev, summary) = built("dev");
    let expected = |keeps: &dyn Fn(&CorpusItem) -> bool| -> Vec<(String, String)> {
        let kept = items.iter().filter(|i| keeps(i) && !i.id.contains("never"));
        kept.map(|i| (i.project.clone(), i.id.clone())).collect()
    };
    let tunes = |i: &CorpusItem| ["rdm", "orchard"].contains(&i.project.as_str());
    assert_eq!(dev, expected(&|i| tunes(i) && i.split == "dev"));
    // Held out are 4 of rdm's 16 and 5 of orchard's 20.
    assert_eq!(summary["prompts"], 28);
    assert_eq!(summary["targets"]["planning"]["items"], 28);
    assert_eq!(summary["targets"]["implementation"]["items"], 27);
    assert_eq!(
        summary["skipped"],
        value!({"otherSplit": 9, "heldOutProject": 12, "leftOutProject": 3, "notEligible": 1})
    );
    let (heldout, summary) = built("heldout");
    let held = |i: &CorpusItem| i.project == "harbour" || (tunes(i) && i.split == "heldout");
    assert_eq!(heldout, expected(&held));
    assert_eq!(
        summary["skipped"],
        value!({"otherSplit": 29, "heldOutProject": 0, "leftOutProject": 3, "notEligible": 0})
    );
}

#[test]
fn a_prompt_that_names_a_held_out_stem_is_refused() {
    let named = |project: &str, id: &str, title: &str, split: &str| CorpusItem {
        title: title.to_owned(),
        ..item(project, id, split, Some(0), Some(0))
    };
    let mut items = study_items();
    items.push(named(
        "rdm",
        "phase/yard/phase-3-count-the-crates",
        "Crate tally",
        "heldout",
    ));
    items.push(named("rdm", "phase/yard/phase-4-paint", "Paint", "heldout"));
    items.push(named(
        "harbour",
        "task/mend-the-net",
        "Mended  nets hold",
        "dev",
    ));
    items.push(named("rdm", "task/sweep-the-barn", "Barn sweep", "dev"));
    let files = Files::study(&items);
    let build = |split: &str, builder: &str, text: &str| {
        let module = files.module(
            "candidate.mjs",
            &format!("{ECHO}export const example = {};", value!(text)).replacen(
                &format!("({builder}) => `"),
                &format!("({builder}) => `${{example}} "),
                1,
            ),
        );
        files.prompts(split, &["--estimator-lib", s(&module)])
    };
    for (text, item) in [
        (
            "Hard: PHASE-3-count-the-crates.",
            "rdm phase/yard/phase-3-count-the-crates",
        ),
        (
            "like count-the-crates",
            "rdm phase/yard/phase-3-count-the-crates",
        ),
        (
            "the crate\ntally",
            "rdm phase/yard/phase-3-count-the-crates",
        ),
        ("phase-4-paint", "rdm phase/yard/phase-4-paint"),
        ("mend-the-net", "harbour task/mend-the-net"),
        ("mended nets hold", "harbour task/mend-the-net"),
    ] {
        for (split, builder) in [("dev", "body"), ("heldout", "body"), ("dev", "input")] {
            let e = refused(&build(split, builder, text));
            assert!(e.contains(item), "{text}: {e}");
        }
    }
    // Ordinary words, a longer name, and an item of the dev split.
    for text in ["paint", "discount-the-crates", "sweep-the-barn: barn sweep"] {
        let o = build("dev", "body", text);
        ok(&o);
        let searched = &json(stderr(&o).trim())["leakSearch"];
        // Two of rdm, and the 4 + 5 + 12 of study_items.
        assert_eq!(
            *searched,
            value!({"items": 24, "stemsNotSearched": 1, "titlesNotSearched": 1})
        );
    }
}

#[test]
fn a_study_needs_the_selection_the_rule_gives() {
    let files = Files::study(&study_items());
    let path = files.path("registry/heldout-projects.json");
    let committed = json(&std::fs::read_to_string(&path).expect("selection"));
    let refused_with = |edit: &dyn Fn(&mut Value)| {
        let mut edited = committed.clone();
        edit(&mut edited);
        std::fs::write(&path, edited.to_string()).expect("write");
        refused(&files.prompts("dev", &[]))
    };
    let held_out =
        |v: &Value| v["projects"][2]["label"] == "B" && v["projects"][2]["group"] == "held-out";
    assert!(held_out(&committed), "{committed}");
    let e = refused_with(&|v| v["projects"][2]["group"] = "tuning".into());
    assert!(e.contains("B is [tuning, planning 5/7"), "{e}");
    let e = refused_with(&|v| v["projects"][0]["planning"]["rework"] = 9.into());
    assert!(e.contains("A is [tuning, planning 9/12"), "{e}");
    let e = refused_with(&|v| v["rule"]["minRework"] = 4.into());
    assert!(e.contains("another rule"), "{e}");
    let e = refused_with(&|v| drop(v["projects"].as_array_mut().map(Vec::pop)));
    assert!(e.contains("C is [absent] there"), "{e}");
    std::fs::remove_file(&path).expect("remove");
    let e = refused(&files.prompts("dev", &[]));
    assert!(e.contains("does not exist; write it with"), "{e}");
}

#[test]
fn prompts_need_a_corpus_and_a_split() {
    let files = Files::study(&study_items());
    for split in [&[][..], &["--split", "all"]] {
        let e = refused(&files.study_eval("prompts", split));
        assert!(e.contains("--split"), "{e}");
    }
    let e = refused(&run(&["estimate-eval", "prompts", "--split", "dev"]));
    assert!(e.contains("--corpus"), "{e}");
}
