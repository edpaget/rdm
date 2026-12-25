//! Integration tests for `rdm-measure estimate-eval`: the real binary over
//! corpora built here, of projects that do not exist, against a temporary
//! registry and a fake rater. Nothing in them is mined.

mod measure_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use measure_support::{fails, json, ok, run, run_with, stderr, stdout};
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

/// A rater that spends nothing. It answers from a marker in the prompt:
/// `<base=hard>` is the answer, `<base=hard/4>` one with a size, and of
/// `<base=hard,easy>` it gives the first, then the second, and so on, for the
/// item that `<item=N>` names. A prompt that says `RATE AS other` is answered
/// from `<other=...>` instead. Anything that is no difficulty is passed on as
/// it is, and while the usage limit is reached every call fails.
struct Rater {
    dir: tempfile::TempDir,
}

const RATER: &str = r##"#!/bin/sh
p=$(cat)
dir=${0%/*}
printf '%s|%s|%s\n' "$PWD" "$(ls -A | wc -l | tr -d ' ')" "${RDM_ROOT-unset}" >> "$dir/calls"
[ -e "$dir/limit" ] && exit 1
name=base
case $p in *"RATE AS "*) name=${p#*RATE AS }; name=${name%%[!a-z]*};; esac
rest=${p#*"<$name="}
answer=${rest%%>*}
case $answer in *,*)
    item=${p#*<item=}; seen=$dir/seen-$name-${item%%>*}
    echo >> "$seen"
    n=$(($(wc -l < "$seen")))
    while [ "$n" -gt 1 ]; do answer=${answer#*,}; n=$((n - 1)); done
    answer=${answer%%,*};;
esac
size=
case $answer in */*) size=",\\\"size\\\":${answer#*/}"; answer=${answer%/*};; esac
printf '{"type":"result","is_error":false,"result":"{\\"difficulty\\":\\"%s\\"%s}",' "$answer" "$size"
printf '"total_cost_usd":0.02,"modelUsage":{"model-of-%s":{}},' "$name"
printf '"usage":{"input_tokens":10,"output_tokens":7,"cache_read_input_tokens":30,"cache_creation_input_tokens":60}}'
"##;

impl Rater {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("rater");
        std::fs::write(&bin, RATER).expect("rater");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        Self { dir }
    }

    fn command(&self) -> String {
        s(&self.dir.path().join("rater")).to_owned()
    }

    /// The calls made so far, each its directory, the files in it and its
    /// `RDM_ROOT`.
    fn calls(&self) -> Vec<Vec<String>> {
        let text = std::fs::read_to_string(self.dir.path().join("calls")).unwrap_or_default();
        let fields = |l: &str| l.split('|').map(str::to_owned).collect();
        text.lines().map(fields).collect()
    }

    /// Makes every call fail from now on, or no longer.
    fn limit(&self, reached: bool) {
        let limit = self.dir.path().join("limit");
        if reached {
            std::fs::write(limit, "").expect("limit");
        } else {
            std::fs::remove_file(limit).expect("no limit");
        }
    }

    /// Rates `prompts` into `out`.
    fn rate(&self, prompts: &Path, out: &Path, extra: &[&str]) -> Output {
        let home = tempfile::tempdir().expect("home");
        let command = self.command();
        let args = [
            "estimate-eval",
            "rate",
            "--prompts",
            s(prompts),
            "--out",
            s(out),
        ];
        run_with(
            &[&args, &["--rater-cmd", &command][..], extra].concat(),
            &[("HOME", s(home.path())), ("RDM_ROOT", "/must/not/leak")],
        )
    }
}

/// A prompts file with one prompt for each of `answers`, for items named
/// `task/t0` and on.
fn prompts_for(dir: &Path, answers: &[&str]) -> PathBuf {
    let line = |(i, a): (usize, &&str)| {
        value!({
            "project": "rdm",
            "id": format!("task/t{i}"),
            "targets": ["planning", "implementation"],
            "input": "body",
            "prompt": format!("Rate <item={i}> <base={a}>"),
            "promptSha256": format!("sha{i}"),
            "estimatorLibSha256": "lib",
        })
    };
    let lines: Vec<Value> = answers.iter().enumerate().map(line).collect();
    let path = dir.join("prompts.jsonl");
    std::fs::write(&path, to_jsonl(&lines).expect("jsonl")).expect("write");
    path
}

fn ratings(path: &Path) -> Vec<Value> {
    jsonl(&std::fs::read_to_string(path).expect("ratings"))
}

/// `<id> <repeat> <difficulty>` of each rating.
fn summary(ratings: &[Value]) -> Vec<String> {
    let of = |r: &Value| {
        let id = r["id"].as_str().expect("id").trim_start_matches("task/");
        format!(
            "{id} {} {}",
            r["repeat"],
            r["difficulty"].as_str().unwrap_or("-")
        )
    };
    ratings.iter().map(of).collect()
}

#[test]
fn rate_is_blind_ordered_and_never_coerces() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let answers = ["hard", "trivial", "GARBAGE", "easy"];
    let prompts = prompts_for(tmp.path(), &answers);
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    let o = rater.rate(&prompts, &out, &["--concurrency", "3", "--repeats", "2"]);
    assert_eq!(ok(&o), "");
    let got = ratings(&out);
    assert_eq!(
        summary(&got),
        [
            "t0 1 hard",
            "t0 2 hard",
            "t1 1 trivial",
            "t1 2 trivial",
            "t2 1 -",
            "t2 2 -",
            "t3 1 easy",
            "t3 2 easy",
        ]
    );
    assert!(
        got[4]["error"]
            .as_str()
            .is_some_and(|e| e.contains("garbage"))
    );
    let mut first = got[0].clone();
    assert!(first["seconds"].take().is_number());
    assert_eq!(
        first,
        value!({
            "project": "rdm",
            "id": "task/t0",
            "targets": ["planning", "implementation"],
            "promptSha256": "sha0",
            "estimatorLibSha256": "lib",
            "rater": rater.command(),
            "repeat": 1,
            "difficulty": "hard",
            "models": ["model-of-base"],
            "usage": {"input": 10, "output": 7, "cacheRead": 30, "cacheWrite": 60},
            "costUsd": 0.02,
            "seconds": null,
        })
    );
    let calls = rater.calls();
    assert_eq!(calls.len(), 8);
    for call in calls {
        assert_ne!(call[0], s(&measure_support::repo_root()));
        assert_eq!(call[1], "0", "the rater's directory is empty: {call:?}");
        assert_eq!(call[2], "unset", "RDM_ROOT is stripped: {call:?}");
    }
}

#[test]
fn a_size_rating_is_recorded() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let answers = ["hard/4", "easy/9", "easy/2.5", "easy/null", "easy"];
    let prompts = prompts_for(tmp.path(), &answers);
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    ok(&rater.rate(&prompts, &out, &["--repeats", "1"]));
    let got = ratings(&out);
    assert_eq!(got[0]["size"], 4);
    assert_eq!(got[0]["sizeError"], Value::Null);
    for invalid in &got[1..3] {
        assert_eq!(invalid["size"], Value::Null);
        assert!(
            invalid["sizeError"]
                .as_str()
                .is_some_and(|e| e.contains("from 1 to 5"))
        );
        assert_eq!(invalid["difficulty"], "easy", "the difficulty still counts");
    }
    for absent in &got[3..] {
        assert_eq!(
            (&absent["size"], &absent["sizeError"]),
            (&Value::Null, &Value::Null)
        );
    }
}

#[test]
fn rate_resumes_without_repeating_a_finished_call() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = prompts_for(tmp.path(), &["hard", "easy", "moderate"]);
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    let rate = |extra: &[&str]| {
        let before = rater.calls().len();
        let o = rater.rate(&prompts, &out, &[&["--concurrency", "1"], extra].concat());
        (o, rater.calls().len() - before)
    };
    // Stopped by its limit of calls, after the first pass and one more.
    let (o, calls) = rate(&["--max-calls", "4"]);
    ok(&o);
    assert_eq!(calls, 4);
    assert!(
        stderr(&o).contains("5 of 9 planned call(s) pending"),
        "{}",
        stderr(&o)
    );
    let got = summary(&ratings(&out));
    assert_eq!(
        got,
        ["t0 1 hard", "t0 2 hard", "t1 1 easy", "t2 1 moderate"]
    );

    // Stopped by failures.
    rater.limit(true);
    let (o, calls) = rate(&["--max-consecutive-failures", "2"]);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert_eq!(calls, 2);
    let e = stderr(&o);
    assert!(e.contains("5 of 9 planned call(s) pending"), "{e}");
    assert!(e.contains("stopped after 2 consecutive failures"), "{e}");
    assert!(e.contains("re-run the same command to resume"), "{e}");
    assert_eq!(ratings(&out).len(), 6, "the failed calls are recorded");
    rater.limit(false);

    // Killed in the middle of a line: that call is lost, and no other.
    let text = std::fs::read_to_string(&out).expect("ratings");
    let last = text.lines().nth(3).expect("a rating of t1");
    assert!(
        last.contains("task/t1") && last.contains("\"repeat\":2"),
        "{last}"
    );
    std::fs::write(&out, format!("{text}{}", &last[..last.len() / 2])).expect("write");
    let (o, calls) = rate(&["--max-calls", "1"]);
    ok(&o);
    assert_eq!(calls, 1);

    // The same command finishes the run, and then has nothing to do.
    let (o, calls) = rate(&[]);
    ok(&o);
    assert_eq!(calls, 4);
    let whole = std::fs::read_to_string(&out).expect("ratings");
    assert_eq!(
        summary(&ratings(&out)),
        [
            "t0 1 hard",
            "t0 2 hard",
            "t0 3 hard",
            "t1 1 easy",
            "t1 2 easy",
            "t1 3 easy",
            "t2 1 moderate",
            "t2 2 moderate",
            "t2 3 moderate",
        ],
        "the failed lines are gone"
    );
    let (o, calls) = rate(&[]);
    ok(&o);
    assert_eq!(calls, 0);
    assert_eq!(std::fs::read_to_string(&out).expect("ratings"), whole);

    // More repeats add only the missing passes.
    let (o, calls) = rate(&["--repeats", "5"]);
    ok(&o);
    assert_eq!(calls, 6);
}

#[test]
fn rate_adds_to_no_ratings_of_another_module_or_rater() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = prompts_for(tmp.path(), &["hard"]);
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    ok(&rater.rate(&prompts, &out, &["--repeats", "1"]));
    let made = std::fs::read_to_string(&out).expect("ratings");

    let other = Rater::new();
    let e = refused(&other.rate(&prompts, &out, &[]));
    assert!(
        e.contains(&rater.command()) && e.contains(&other.command()),
        "{e}"
    );
    let edited = std::fs::read_to_string(&prompts).expect("prompts");
    std::fs::write(&prompts, edited.replace("\"lib\"", "\"lib2\"")).expect("write");
    let e = refused(&rater.rate(&prompts, &out, &[]));
    assert!(e.contains("estimator module lib, not lib2"), "{e}");
    assert_eq!(std::fs::read_to_string(&out).expect("ratings"), made);

    // `rate` never writes a line it cannot read, except as the last.
    std::fs::write(&prompts, edited).expect("write");
    std::fs::write(&out, format!("{made}{{\"id\":\n")).expect("write");
    let e = refused(&rater.rate(&prompts, &out, &[]));
    assert!(e.contains("line 2 is not a rating"), "{e}");
    assert_eq!((rater.calls().len(), other.calls().len()), (1, 0));
}

#[test]
fn a_rating_made_for_one_target_serves_the_other_with_the_same_prompt() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = prompts_for(tmp.path(), &["hard"]);
    let both = std::fs::read_to_string(&prompts).expect("prompts");
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    std::fs::write(&prompts, both.replace("\"planning\",", "")).expect("write");
    ok(&rater.rate(&prompts, &out, &["--repeats", "1"]));
    assert_eq!(ratings(&out)[0]["targets"], value!(["implementation"]));
    std::fs::write(&prompts, both).expect("write");
    ok(&rater.rate(&prompts, &out, &["--repeats", "1"]));
    assert_eq!(
        ratings(&out)[0]["targets"],
        value!(["planning", "implementation"])
    );
    assert_eq!(rater.calls().len(), 1);
}

#[test]
fn a_dry_run_says_what_is_left_and_calls_nobody() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = prompts_for(tmp.path(), &["hard", "easy", "NONSENSE"]);
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    let dry = |extra: &[&str]| ok(&rater.rate(&prompts, &out, &[&["--dry-run"], extra].concat()));
    let text = dry(&[]);
    assert!(
        text.contains("planned 9 call(s), done 0, pending 9, of which this command would make 9")
    );
    assert!(text.contains("projection: none"), "{text}");
    assert!(!out.exists());
    assert_eq!(rater.calls().len(), 0);

    ok(&rater.rate(&prompts, &out, &["--repeats", "1"]));
    let made = std::fs::read_to_string(&out).expect("ratings");
    // Two of the three are done. The seven left are taken to cost what they
    // did: 100 input tokens, 7 output tokens and $0.02 each.
    let text = dry(&["--max-calls", "4"]);
    assert!(
        text.contains("planned 9 call(s), done 2, pending 7, of which this command would make 4")
    );
    assert!(
        text.contains("from 2 graded call(s): 700 input tokens (cached ones included), 49 output tokens, $0.14, "),
        "{text}"
    );
    assert_eq!(rater.calls().len(), 3);
    assert_eq!(std::fs::read_to_string(&out).expect("ratings"), made);
}

#[test]
fn rate_needs_a_rater_command_and_a_file_for_its_ratings() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = prompts_for(tmp.path(), &["hard"]);
    let rater = Rater::new();
    let command = rater.command();
    let rate = ["estimate-eval", "rate", "--prompts", s(&prompts)];
    for (given, missing) in [
        (["--out", s(&tmp.path().join("o"))], "--rater-cmd"),
        (["--rater-cmd", &command], "--out"),
    ] {
        let e = refused(&run(&[&rate[..], &given].concat()));
        assert!(e.contains(missing), "{e}");
    }
    assert_eq!(rater.calls().len(), 0);
}
