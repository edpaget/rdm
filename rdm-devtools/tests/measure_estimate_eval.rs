//! Integration tests for `rdm-measure estimate-eval`: the real binary over
//! corpora built here, of projects that do not exist, against a temporary
//! registry and a fake rater. Nothing in them is mined.

mod measure_support;
mod synthetic_items;

use std::path::{Path, PathBuf};
use std::process::Output;

use measure_support::{fails, fixture, json, measure, ok, run, run_with, stderr, stdout};
use rdm_devtools::fake_scorer::{FakeModel, FakeScorer, Reply};
use rdm_devtools::measure::DEFAULT_HOST_TIMEOUT;
use rdm_devtools::measure::estimate_history::corpus::{
    CorpusItem, PlanAbsent, PlanRound, to_jsonl,
};
use rdm_devtools::measure::estimate_history::prompt::{
    EstimatorPrompt, NodeEstimatorPrompt, default_estimator_lib,
};
use rdm_devtools::measure::estimate_history::score::stage_burden;
use rdm_ext_reviews::model::Verdict;
use serde_json::{Value, json as value};
use synthetic_items::{item, stage, tasks};

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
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
fn ratings_of_prompts_that_are_not_rated_now_are_kept_after_the_others() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = prompts_for(tmp.path(), &["hard", "easy", "moderate"]);
    let all = std::fs::read_to_string(&prompts).expect("prompts");
    let (rater, out) = (Rater::new(), tmp.path().join("ratings.jsonl"));
    ok(&rater.rate(&prompts, &out, &["--repeats", "2"]));
    let before = ratings(&out);
    assert_eq!(before.len(), 6);

    let second = all.lines().nth(1).expect("the prompt of t1");
    std::fs::write(&prompts, format!("{second}\n")).expect("write");
    ok(&rater.rate(&prompts, &out, &["--repeats", "3"]));
    assert_eq!(rater.calls().len(), 7, "the third rating of t1 only");
    let after = ratings(&out);
    assert_eq!(
        summary(&after[..3]),
        ["t1 1 easy", "t1 2 easy", "t1 3 easy"]
    );
    assert_eq!(after[3..], [&before[..2], &before[4..]].concat());

    // So the whole file needs no call again.
    std::fs::write(&prompts, all).expect("write");
    ok(&rater.rate(&prompts, &out, &["--repeats", "2"]));
    assert_eq!(rater.calls().len(), 7);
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

/// The items of a study with 6 of 13 dev items of rdm and 6 of 15 of orchard
/// reworked, enough for an interval in each stratum.
fn larger_study_items() -> Vec<CorpusItem> {
    [
        tasks("rdm", 8, 10),
        tasks("orchard", 8, 12),
        tasks("harbour", 5, 7),
        tasks("quarry", 1, 2),
    ]
    .concat()
}

fn reworked(item: &CorpusItem) -> bool {
    item.outcome.code_changes_requested > 0
}

/// Gives every item a body with the answers a [`Rater`] is to give for it: the
/// one to today's prompt and the one to a candidate's.
fn mark(items: &mut [CorpusItem], answers: impl Fn(&CorpusItem) -> (&'static str, &'static str)) {
    for (n, item) in items.iter_mut().enumerate() {
        let (base, other) = answers(item);
        item.pre_dispatch_body = format!("<item={n}> <base={base}> <other={other}>");
    }
}

/// A candidate whose prompts are rated by the `<other=...>` answers.
const OTHER: &str = "export const buildEstimatorPrompt = (body) => `RATE AS other\n${body}`;\n";

/// A candidate with an implementation prompt of its own, which carries on the
/// answer in the plan.
const OTHER_BY_PLAN: &str =
    "export const buildEstimatorPrompt = (body) => `RATE AS other\n${body}`;
export const buildImplementationEstimatorPrompt = ({ plan }) => `RATE AS other\nPLAN ${plan}`;
";

impl Files {
    /// Builds the dev prompts, of today's estimator or of `module`, and rates
    /// them into the file `name`.
    fn rated(&self, name: &str, module: Option<&Path>, rater: &Rater, repeats: &str) -> PathBuf {
        self.rated_split("dev", name, module, rater, repeats)
    }

    fn rated_split(
        &self,
        split: &str,
        name: &str,
        module: Option<&Path>,
        rater: &Rater,
        repeats: &str,
    ) -> PathBuf {
        let prompts = self.path(&format!("{name}-prompts.jsonl"));
        let mut args = vec!["--out", s(&prompts)];
        args.extend(module.iter().flat_map(|m| ["--estimator-lib", s(m)]));
        ok(&self.prompts(split, &args));
        let out = self.path(name);
        let mut how = vec!["--repeats", repeats, "--concurrency", "8"];
        how.extend(["--max-consecutive-failures", "99"]);
        ok(&rater.rate(&prompts, &out, &how));
        out
    }

    fn score(&self, ratings: &Path, extra: &[&str]) -> Output {
        self.study_eval("score", &[&["--ratings", s(ratings)], extra].concat())
    }
}

/// The entry of `rows` whose `field` is `name`.
fn named<'a>(rows: &'a Value, field: &str, name: &str) -> &'a Value {
    let mut rows = rows.as_array().expect("rows").iter();
    rows.find(|r| r[field] == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn of_target<'a>(report: &'a Value, target: &str) -> &'a Value {
    named(&report["targets"], "target", target)
}

fn point(x: f64) -> Value {
    value!({"value": x, "low": x, "high": x})
}

#[test]
fn a_candidate_is_compared_with_the_baseline_through_a_fake_rater() {
    let mut items = larger_study_items();
    // With these, 5 of each class are held out in rdm and in orchard.
    items.extend([held_out("rdm", 3, 2), held_out("orchard", 3, 2)].concat());
    // The baseline cannot tell the items apart. The candidate rates every
    // reworked item hard, except one of rdm's.
    mark(&mut items, |i| {
        let missed = i.id == "task/plain-rdm-job-1";
        let other = if reworked(i) && !missed {
            "hard"
        } else {
            "easy"
        };
        ("moderate", other)
    });
    let files = Files::study(&items);
    let rater = Rater::new();
    let baseline = files.rated("baseline.jsonl", None, &rater, "1");
    let module = files.module("other.mjs", OTHER);
    let candidate = files.rated("candidate.jsonl", Some(&module), &rater, "1");

    let alone = json(&ok(&files.score(&baseline, &[])));
    let compared = json(&ok(&files.score(&candidate, &["--baseline", s(&baseline)])));
    assert_eq!(alone["targets"].as_array().map(Vec::len), Some(2));
    for target in ["planning", "implementation"] {
        let t = of_target(&alone, target);
        assert_eq!(t["combined"]["auc"], point(0.5));
        assert_eq!(t["combined"].get("difference"), None);
        assert_eq!(
            t["minimumDetectable"],
            value!({"value": null, "from": "auc"})
        );

        let t = of_target(&compared, target);
        let names: Vec<&Value> = t["strata"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| &r["stratum"])
            .collect();
        assert_eq!(
            names,
            ["A/effort", "rdm/effort"],
            "the tuning projects only"
        );
        let a = named(&t["strata"], "stratum", "A/effort");
        assert_eq!((&a["items"], &a["rework"]), (&value!(15), &value!(6)));
        assert_eq!(a["auc"], point(1.0));
        assert_eq!(a["baselineAuc"], point(0.5));
        assert_eq!(a["difference"], point(0.5));
        assert_eq!(a["rho"], point(1.0));

        // Of rdm's 6 x 7 pairs the candidate orders 35 and ties 7.
        let rdm = named(&t["strata"], "stratum", "rdm/effort");
        assert_eq!((&rdm["items"], &rdm["rework"]), (&value!(13), &value!(6)));
        assert_eq!(rdm["auc"]["value"], 0.9167);
        assert_eq!(rdm["difference"]["value"], 0.4167);
        assert_eq!(rdm["rho"]["value"], 0.8539);
        // Combined, 92.5 of 42 + 54 pairs.
        let all = &t["combined"];
        assert_eq!((&all["items"], &all["rework"]), (&value!(28), &value!(12)));
        assert_eq!(all["auc"]["value"], 0.9635);
        assert_eq!(all["baselineAuc"], point(0.5));
        assert_eq!(all["difference"]["value"], 0.4635);
        for estimate in [
            &rdm["auc"],
            &rdm["difference"],
            &rdm["rho"],
            &all["auc"],
            &all["difference"],
        ] {
            let [low, value, high] =
                ["low", "value", "high"].map(|k| estimate[k].as_f64().expect("a number"));
            assert!(low < value && value <= high, "{estimate}");
        }
        assert_eq!(all.get("rho"), None, "rho is given for each stratum only");
        assert_eq!(t["noAuc"], value!([]));
        assert_eq!(t["minimumDetectable"]["from"], "difference");
        assert!(
            t["minimumDetectable"]["value"]
                .as_f64()
                .is_some_and(|m| m > 0.0)
        );
    }

    let args = ["--baseline", s(&baseline), "--format", "markdown"];
    let text = ok(&files.score(&candidate, &args));
    assert!(
        text.contains("### planning") && text.contains("### implementation"),
        "{text}"
    );
    assert!(
        text.contains("| A/effort | 15 | 6 | 0 | 0 | 1.0000 [1.0000, 1.0000] | 0.5000 [0.5000, 0.5000] | 0.5000 [0.5000, 0.5000] | 1.0000 [1.0000, 1.0000] |"),
        "{text}"
    );

    // The same two on the held-out set.
    files.register();
    let baseline = files.sealed("sealed-baseline.jsonl", None, &rater);
    let candidate = files.sealed("sealed-candidate.jsonl", Some(&module), &rater);
    let alone = json(&ok(&files.score_held_out("baseline", &baseline, &[])));
    let args = ["--baseline", s(&baseline)];
    let compared = json(&ok(&files.score_held_out("other", &candidate, &args)));
    assert_eq!(
        (&alone["role"], &compared["role"]),
        (&value!("baseline"), &value!("decide"))
    );
    for target in ["planning", "implementation"] {
        let t = of_target(&alone, target);
        assert_eq!(t["heldoutProjects"]["combined"]["auc"], point(0.5));
        assert_eq!(t.get("decision"), None, "a baseline is not decided on");

        let t = of_target(&compared, target);
        assert_eq!(t["strata"].as_array().map(Vec::len), Some(2));
        for stratum in ["A/effort", "rdm/effort"] {
            let r = named(&t["strata"], "stratum", stratum);
            assert_eq!((&r["items"], &r["rework"]), (&value!(10), &value!(5)));
            assert_eq!((&r["auc"], &r["baselineAuc"]), (&point(1.0), &point(0.5)));
            assert_eq!((&r["difference"], &r["rho"]), (&point(0.5), &point(1.0)));
        }
        assert_eq!(t["combined"]["items"], 20);
        assert_eq!(t["combined"]["difference"], point(0.5));
        let projects = &t["heldoutProjects"];
        assert_eq!(projects["strata"].as_array().map(Vec::len), Some(1));
        assert_eq!(projects["strata"][0]["stratum"], "B/effort");
        assert_eq!(
            (
                &projects["combined"]["items"],
                &projects["combined"]["rework"]
            ),
            (&value!(12), &value!(5))
        );
        assert_eq!(projects["combined"]["difference"], point(0.5));
        assert_eq!(t["decision"], "adopt");
    }
}

#[test]
fn each_target_counts_only_the_items_observed_for_it() {
    let mut items = larger_study_items();
    let without_plan = |id: &str, planning, implementation| CorpusItem {
        plan: None,
        plan_absent: Some(PlanAbsent::NoPlan),
        ..item("orchard", id, "dev", planning, implementation)
    };
    items.extend([
        item("orchard", "task/only-planned-here", "dev", Some(2), None),
        item("orchard", "task/only-built-here", "dev", None, Some(0)),
        item("orchard", "task/never-looked-at", "dev", None, None),
        without_plan("task/planned-without-plan", Some(1), Some(1)),
        without_plan("task/built-without-plan", None, Some(1)),
    ]);
    let mut stopped = item("rdm", "task/parked-in-planning", "dev", Some(0), Some(0));
    stopped.planning.parks = 1;
    stopped.planning.burden = stage_burden(&stopped.planning);
    items.push(stopped);
    mark(&mut items, |i| {
        (if reworked(i) { "hard" } else { "easy" }, "-")
    });
    let files = Files::study(&items);
    let ratings = files.rated("ratings.jsonl", None, &Rater::new(), "1");
    let score = |files: &Files| json(&ok(&files.score(&ratings, &[])));
    let before = score(&files);
    let counts = |target: &str, stratum: &str| {
        let r = named(&of_target(&before, target)["strata"], "stratum", stratum);
        [&r["items"], &r["rework"], &r["ungraded"]].map(|n| n.as_u64().expect("a count"))
    };
    assert_eq!(counts("planning", "A/effort"), [17, 8, 0]);
    assert_eq!(counts("implementation", "A/effort"), [16, 6, 0]);
    // A parked planning without a change request is no rework, and is counted.
    assert_eq!(counts("planning", "rdm/effort"), [14, 6, 0]);
    assert_eq!(of_target(&before, "planning")["stoppedWithoutRework"], 1);
    assert_eq!(
        of_target(&before, "implementation").get("stoppedWithoutRework"),
        None
    );

    // The implementation of one dev item turns out otherwise.
    let turned = items.iter_mut().find(|i| i.split == "dev" && reworked(i));
    turned.expect("a reworked dev item").implementation = stage(Some(0));
    files.write("corpus.jsonl", &to_jsonl(&items).expect("jsonl"));
    let selection = files.path("registry/heldout-projects.json");
    ok(&files.eval("select", &["--out", s(&selection)]));
    let after = score(&files);
    assert_eq!(
        of_target(&after, "planning"),
        of_target(&before, "planning")
    );
    assert_ne!(
        of_target(&after, "implementation"),
        of_target(&before, "implementation")
    );

    let only = json(&ok(&files.score(&ratings, &["--target", "planning"])));
    assert_eq!(only["targets"], value!([of_target(&before, "planning")]));
}

#[test]
fn the_phases_of_a_roadmap_are_resampled_as_one() {
    // Five roadmaps, each with a phase that was reworked and one that was not.
    // Both are rated right in the first three and wrong in the last two.
    let mut items = Vec::new();
    for roadmap in 0..5 {
        for (phase, changes) in [(1, 1), (2, 0)] {
            let id = format!("phase/road-{roadmap}/phase-{phase}-job");
            items.push(item("rdm", &id, "dev", Some(changes), Some(changes)));
        }
    }
    let rated_right = |i: &CorpusItem| !["road-3", "road-4"].iter().any(|r| i.id.contains(r));
    mark(&mut items, |i| {
        let hard = reworked(i) == rated_right(i);
        (if hard { "hard" } else { "easy" }, "-")
    });
    let files = Files::study(&items);
    let ratings = files.rated("ratings.jsonl", None, &Rater::new(), "1");
    let report = json(&ok(&files.score(&ratings, &[])));
    for target in ["planning", "implementation"] {
        let t = of_target(&report, target);
        let rdm = named(&t["strata"], "stratum", "rdm/effort");
        assert_eq!((&rdm["items"], &rdm["rework"]), (&value!(10), &value!(5)));
        // A draw of five roadmaps of which g are rated right has an AUC of
        // g/5. At least one is in 99.0% of the draws and at least two in
        // 91.3%, and all five are in 7.8%: the interval is from 1/5 to 5/5.
        // Drawn one by one, all ten phases would be rated right in 0.6% of the
        // draws only, and the interval would end below 1.
        let whole_roadmaps = value!({"value": 0.6, "low": 0.2, "high": 1.0});
        assert_eq!(rdm["auc"], whole_roadmaps, "{target}");
        assert_eq!(t["combined"]["auc"], whole_roadmaps, "{target}");
    }
}

#[test]
fn rate_repeats_each_item_and_score_reports_agreement() {
    let mut items = larger_study_items();
    mark(&mut items, |i| {
        let answer = match i.id.as_str() {
            "task/plain-orchard-job-9" => "trivial,trivial,hard",
            "task/plain-orchard-job-10" => "hard,easy,NONE",
            "task/plain-orchard-job-11" => "easy,NONE,NONE",
            _ if reworked(i) => "hard",
            _ => "easy",
        };
        (answer, "-")
    });
    let files = Files::study(&items);
    let rater = Rater::new();
    let out = files.rated("ratings.jsonl", None, &rater, "3");
    assert_eq!(rater.calls().len(), 28 * 3);
    let lines = ratings(&out);
    assert_eq!(lines.len(), 28 * 3);

    let report = json(&ok(&files.score(&out, &[])));
    assert_eq!(report["ratings"]["repeats"], 3);
    let planning = of_target(&report, "planning");
    let a = named(&planning["strata"], "stratum", "A/effort");
    // The item with one rating of three is left out.
    assert_eq!((&a["items"], &a["ungraded"]), (&value!(14), &value!(1)));
    // Twelve items always agree; of one the three pairs are 0, 3 and 3 levels
    // apart, and of one the only pair is 2.
    assert_eq!(
        a["agreement"],
        value!({"items": 14, "equalPairs": 0.881, "allEqual": 0.8571, "meanDifference": 0.2857})
    );
    assert_eq!(
        named(&planning["strata"], "stratum", "rdm/effort")["agreement"],
        value!({"items": 13, "equalPairs": 1.0, "allEqual": 1.0, "meanDifference": 0.0})
    );
    assert_eq!(
        planning["combined"]["agreement"],
        value!({"items": 27, "equalPairs": 0.9383, "allEqual": 0.9259, "meanDifference": 0.1481})
    );
    // Their medians are trivial and moderate: of the 6 x 8 pairs none is
    // ordered wrongly.
    assert_eq!(a["auc"]["value"], 1.0);

    let once = files.rated("once.jsonl", None, &Rater::new(), "1");
    let text = ok(&files.score(&once, &["--format", "markdown"]));
    assert!(
        text.contains("| n/a | n/a | n/a |"),
        "one repeat cannot agree: {text}"
    );
}

#[test]
fn an_item_only_one_side_rated_is_not_compared() {
    let mut items = larger_study_items();
    mark(&mut items, |i| {
        let level = if reworked(i) { "hard" } else { "easy" };
        match i.id.as_str() {
            "task/plain-orchard-job-9" => ("NONE", level),
            "task/plain-orchard-job-10" => (level, "NONE"),
            "task/plain-orchard-job-11" => ("NONE", "NONE"),
            _ => (level, level),
        }
    });
    let files = Files::study(&items);
    let rater = Rater::new();
    let baseline = files.rated("baseline.jsonl", None, &rater, "1");
    let module = files.module("other.mjs", OTHER);
    let candidate = files.rated("candidate.jsonl", Some(&module), &rater, "1");
    let report = json(&ok(&files.score(&candidate, &["--baseline", s(&baseline)])));
    let t = of_target(&report, "implementation");
    for row in [named(&t["strata"], "stratum", "A/effort"), &t["combined"]] {
        assert_eq!(
            (&row["uncompared"], &row["ungraded"]),
            (&value!(2), &value!(2))
        );
        assert_eq!(row["difference"], point(0.0));
    }
    assert_eq!(named(&t["strata"], "stratum", "A/effort")["items"], 12);
}

#[test]
fn score_breaks_the_result_down_by_the_effort_given() {
    let profile = |effort: Option<&str>| {
        Some(
            serde_json::from_value(
                value!({"model": "a-model", "effort": effort, "source": "run-round"}),
            )
            .expect("a profile"),
        )
    };
    let mut items = larger_study_items();
    for (n, i) in items.iter_mut().enumerate() {
        i.implementer = profile(Some(if n % 2 == 0 { "high" } else { "low" }));
        i.planner = if n % 2 == 0 {
            profile(Some("max"))
        } else {
            None
        };
    }
    // Low effort is rated backwards, high effort rightly.
    let low = |i: &CorpusItem| i.planner.is_none();
    mark(&mut items, |i| {
        (
            if reworked(i) == low(i) {
                "easy"
            } else {
                "hard"
            },
            "-",
        )
    });
    let files = Files::study(&items);
    let ratings = files.rated("ratings.jsonl", None, &Rater::new(), "1");
    let report = json(&ok(&files.score(&ratings, &[])));
    let rows = |target: &str| -> Vec<(String, u64, f64)> {
        let of = |r: &Value| {
            let effort = r["effort"].as_str().expect("an effort").to_owned();
            (
                effort,
                r["items"].as_u64().unwrap(),
                r["auc"]["value"].as_f64().unwrap(),
            )
        };
        of_target(&report, target)["effort"]
            .as_array()
            .unwrap()
            .iter()
            .map(of)
            .collect()
    };
    let dev = |low_only: bool| {
        let tunes =
            |i: &&CorpusItem| ["rdm", "orchard"].contains(&i.project.as_str()) && i.split == "dev";
        items
            .iter()
            .filter(tunes)
            .filter(|i| low(i) == low_only)
            .count() as u64
    };
    let (lows, highs) = (dev(true), dev(false));
    assert_eq!(
        rows("implementation"),
        [("low".into(), lows, 0.0), ("high".into(), highs, 1.0)]
    );
    assert_eq!(
        rows("planning"),
        [("max".into(), highs, 1.0), ("unknown".into(), lows, 0.0)]
    );
}

/// A dispatch index record of `item` whose implementers had those contexts.
fn indexed(item: &CorpusItem, attempt: u32, day: u32, contexts: &[usize]) -> Value {
    let at = format!("2026-10-{day:02}T00:00:00Z");
    let implementer = |peak: &usize| {
        value!({
            "agent": "a", "startedAt": at, "model": null, "effort": null,
            "peakContextTokens": peak, "compacted": false,
        })
    };
    value!({
        "project": item.project,
        "run": format!("run-of-{}-{}", item.project, item.id),
        "unit": "a-unit",
        "item": item.id,
        "attempt": attempt,
        "outcome": "reviewed",
        "startedAt": at,
        "endedAt": at,
        "tokens": 1,
        "roles": {},
        "planner": null,
        "implementer": null,
        "implementationStartedAt": at,
        "implementers": contexts.iter().map(implementer).collect::<Vec<_>>(),
    })
}

#[test]
fn sizes_are_held_against_the_implementers_contexts() {
    let sizes = ["easy/1", "easy/2", "easy/3", "easy/4"];
    let mut items = larger_study_items();
    let at = |i: &CorpusItem| i.id.rsplit('-').next().unwrap().parse::<usize>().unwrap();
    mark(&mut items, |i| (sizes[at(i) % 4], "-"));
    let files = Files::study(&items);
    let ratings = files.rated("ratings.jsonl", None, &Rater::new(), "1");
    let mut records = Vec::new();
    for i in items
        .iter()
        .filter(|i| i.split == "dev" && i.project == "orchard")
    {
        // A later unit, listed first, tells the opposite. The largest of the
        // implementers' contexts counts, whichever of them had it.
        let size = at(i) % 4;
        records.push(indexed(i, 2, 9, &[1000 - size]));
        records.push(indexed(i, 1, 3, &[5, 100 + size, 7]));
    }
    // Of rdm two items only, which is too few.
    let rdm = items
        .iter()
        .filter(|i| i.split == "dev" && i.project == "rdm");
    records.extend(rdm.take(2).map(|i| indexed(i, 1, 3, &[at(i)])));
    let (a, b) = records.split_at(4);
    let a = files.write("index-a.jsonl", &to_jsonl(a).expect("jsonl"));
    let b = files.write("index-b.jsonl", &to_jsonl(b).expect("jsonl"));
    let index = ["--dispatch-index", s(&a), "--dispatch-index", s(&b)];
    let report = json(&ok(&files.score(&ratings, &index)));
    for target in ["planning", "implementation"] {
        assert_eq!(
            of_target(&report, target)["size"],
            value!([
                {"stratum": "A/effort", "items": 15, "rho": 1.0},
                {"stratum": "rdm/effort", "items": 2, "rho": null},
            ])
        );
    }
    let without = json(&ok(&files.score(&ratings, &[])));
    assert_eq!(of_target(&without, "planning").get("size"), None);
    let text = ok(&files.score(&ratings, &["--format", "markdown"]));
    assert!(!text.contains("peak context"), "{text}");
}

#[test]
fn the_tails_name_the_misrated_items_in_a_file_and_nothing_else_does() {
    let mut items = larger_study_items();
    let at = |id: &str| items.iter().position(|i| i.id == id).expect("an item");
    let [twice, once, clean] = [1, 2, 9].map(|n| at(&format!("task/plain-orchard-job-{n}")));
    items[twice].outcome.superseded_plans = 1;
    items[twice].planning.review_rounds = 5;
    mark(&mut items, |i| {
        let answer = match i.id.as_str() {
            "task/plain-orchard-job-1" => "easy",
            "task/plain-orchard-job-2" => "trivial,easy,hard",
            "task/plain-orchard-job-9" => "hard",
            _ => "moderate",
        };
        (answer, "-")
    });
    let files = Files::study(&items);
    let ratings = files.rated("ratings.jsonl", None, &Rater::new(), "3");
    let path = files.path("tails.json");
    let args = ["--tails", s(&path)];
    let entry = |i: usize, ratings: [&str; 3], burden: u32| {
        value!({
            "project": "orchard",
            "id": items[i].id,
            "title": items[i].title,
            "ratings": ratings,
            "burden": burden,
            "outcome": items[i].planning,
        })
    };
    let mut printed = ok(&files.score(&ratings, &args));
    let tails = json(&std::fs::read_to_string(&path).expect("tails"));
    assert_eq!(
        tails["planning"],
        value!({
            "underrated": [entry(twice, ["easy"; 3], 2), entry(once, ["trivial", "easy", "hard"], 1)],
            "overrated": [entry(clean, ["hard"; 3], 0)],
        })
    );
    // The superseded plan is no rework of the implementation.
    let burdens = tails["implementation"]["underrated"]
        .as_array()
        .expect("a tail");
    assert_eq!(
        burdens.iter().map(|t| &t["burden"]).collect::<Vec<_>>(),
        [1, 1]
    );

    printed += &ok(&files.score(&ratings, &["--format", "markdown"]));
    for private in ["orchard", "harbour", "quarry", "task/", "plain-", "Title"] {
        assert!(
            !printed.contains(private),
            "{private} is printed: {printed}"
        );
    }
}

#[test]
fn a_comparison_of_different_models_is_marked() {
    let mut items = larger_study_items();
    mark(&mut items, |_| ("easy", "hard"));
    let files = Files::study(&items);
    let rater = Rater::new();
    let baseline = files.rated("baseline.jsonl", None, &rater, "1");
    let module = files.module("other.mjs", OTHER);
    // The fake rater's model is named after the answers it gives.
    let candidate = files.rated("candidate.jsonl", Some(&module), &rater, "1");
    let against = |ratings: &Path, format: &str| {
        ok(&files.score(ratings, &["--baseline", s(&baseline), "--format", format]))
    };
    let report = json(&against(&candidate, "json"));
    assert_eq!(report["ratings"]["models"], value!(["model-of-other"]));
    assert_eq!(report["baseline"]["models"], value!(["model-of-base"]));
    let warning = report["warning"].as_str().expect("a warning");
    assert!(warning.contains("different models"), "{warning}");
    assert!(against(&candidate, "markdown").contains("Warning: "));
    let same = json(&against(&baseline, "json"));
    assert_eq!(same.get("warning"), None);
}

#[test]
fn score_refuses_ratings_that_do_not_belong_together() {
    let mut items = larger_study_items();
    mark(&mut items, |_| ("easy", "hard"));
    for i in &mut items {
        i.plan.as_mut().expect("a plan").body = i.pre_dispatch_body.clone();
    }
    let files = Files::study(&items);
    let rater = Rater::new();
    let module = files.module("other.mjs", OTHER_BY_PLAN);
    let good = files.rated("good.jsonl", Some(&module), &rater, "1");
    let lines = ratings(&good);
    ok(&files.score(&good, &[]));

    let refusal = |lines: &[Value], extra: &[&str]| {
        let path = files.write("bad.jsonl", &to_jsonl(lines).expect("jsonl"));
        refused(&files.score(&path, extra))
    };
    let with = |field: &str, to: &str| {
        let mut lines = lines.clone();
        lines.last_mut().expect("a line")[field] = value!(to);
        lines
    };
    for (lines, why) in [
        (
            with("id", "task/no-such-item"),
            "task/no-such-item, which is not in the corpora",
        ),
        (with("project", "harbour"), "not in the corpora"),
        (
            with("estimatorLibSha256", "another"),
            "two estimator modules",
        ),
        (with("rater", "another"), "two rater commands"),
        (Vec::new(), "holds no rating"),
    ] {
        let e = refusal(&lines, &[]);
        assert!(e.contains(why), "{why}: {e}");
    }
    // Two prompts for the same estimate: the item's text changed in between.
    let mut twice = lines.clone();
    twice.push(value!(lines[0]));
    twice.last_mut().unwrap()["promptSha256"] = value!("another");
    let e = refusal(&twice, &[]);
    assert!(e.contains("two prompts for one item"), "{e}");

    // A target that one of the sides was not rated for.
    let of = |l: &&Value| l["targets"] == value!(["planning"]);
    let planning: Vec<Value> = lines.iter().filter(of).cloned().collect();
    assert_eq!(planning.len(), 28);
    let e = refusal(&planning, &["--target", "implementation"]);
    assert!(e.contains("no rating for the implementation target"), "{e}");
    let half = files.write("half.jsonl", &to_jsonl(&planning).expect("jsonl"));
    let e = refused(&files.score(&good, &["--baseline", s(&half)]));
    assert!(
        e.contains("half.jsonl has no rating for the implementation"),
        "{e}"
    );
    ok(&files.score(&good, &["--baseline", s(&half), "--target", "planning"]));
}

#[test]
fn an_item_of_a_held_out_project_is_refused_on_dev() {
    let files = Files::study(&larger_study_items());
    let rating = |project: &str, n: usize| {
        value!({
            "project": project,
            "id": format!("task/plain-{project}-job-{n}"),
            "targets": ["planning"],
            "promptSha256": "sha",
            "estimatorLibSha256": "lib",
            "rater": "rater",
            "repeat": 1,
            "difficulty": "easy",
            "models": [],
            "usage": {"input": 1, "output": 1, "cacheRead": 0, "cacheWrite": 0},
            "costUsd": null,
            "seconds": 1.0,
        })
    };
    let score = |project: &str, n: usize| {
        let lines = [rating("rdm", 1), rating(project, n)];
        let path = files.write("ratings.jsonl", &to_jsonl(&lines).expect("jsonl"));
        files.score(&path, &[])
    };
    ok(&score("orchard", 1));
    for (project, n, why) in [
        ("orchard", 4, "is held out"),
        ("harbour", 1, "is held out"),
        ("quarry", 1, "left out of the study"),
    ] {
        let e = refused(&score(project, n));
        assert!(e.contains(why) && e.contains(project), "{e}");
        assert_eq!(e.contains("--holdout"), why == "is held out", "{e}");
    }
    // As a baseline they are refused too.
    let ours = files.write("ours.jsonl", &to_jsonl(&[rating("rdm", 1)]).expect("jsonl"));
    let theirs = files.write(
        "theirs.jsonl",
        &to_jsonl(&[rating("harbour", 1)]).expect("jsonl"),
    );
    let e = refused(&files.score(&ours, &["--baseline", s(&theirs)]));
    assert!(e.contains("is held out"), "{e}");
}

/// `rework` tasks of `project` that were reworked in both stages and `clean`
/// that were not, all of them held out.
fn held_out(project: &str, rework: usize, clean: usize) -> Vec<CorpusItem> {
    let of = |i: usize| {
        let n = Some(u32::from(i < rework));
        let id = format!("task/kept-{project}-job-{i}");
        item(project, &id, "heldout", n, n)
    };
    (0..rework + clean).map(of).collect()
}

/// The items of a study whose held-out strata all have an interval: 5 and 5 of
/// rdm, 8 and 8 of orchard, and harbour whole. Beside them are 3 dev items.
fn sealed_study_items() -> Vec<CorpusItem> {
    let dev = |project: &str| item(project, "task/open-job", "dev", Some(0), Some(0));
    let mut items = [
        held_out("rdm", 5, 5),
        held_out("orchard", 8, 8),
        held_out("harbour", 5, 5),
    ]
    .concat();
    items.extend(["rdm", "orchard", "quarry"].map(dev));
    items
}

/// How many of them are held out and eligible, for either target.
const HELD_OUT: usize = 36;

impl Files {
    /// Writes the candidates: `baseline`, `other` and four more to decide on,
    /// and `measured` for reference.
    fn register(&self) {
        let of = |(name, role): (&str, &str)| value!({"name": name, "role": role});
        let candidates = [
            ("baseline", "baseline"),
            ("other", "decide"),
            ("spans", "decide"),
            ("uneven", "decide"),
            ("local", "decide"),
            ("measured", "reference"),
        ];
        let text = Value::from_iter(candidates.map(of)).to_string();
        self.write("registry/holdout-candidates.json", &text);
    }

    /// The held-out prompts of today's estimator or of `module`, rated three
    /// times.
    fn sealed(&self, name: &str, module: Option<&Path>, rater: &Rater) -> PathBuf {
        self.rated_split("heldout", name, module, rater, "3")
    }

    fn score_held_out(&self, candidate: &str, ratings: &Path, extra: &[&str]) -> Output {
        let who = ["--holdout", "--candidate", candidate];
        self.score(ratings, &[&who, extra].concat())
    }

    /// The text of the ledger, empty when there is none.
    fn ledger_text(&self) -> String {
        std::fs::read_to_string(self.path("registry/holdout-ledger.jsonl")).unwrap_or_default()
    }

    /// `<candidate> <target> <decision>` of each ledger entry.
    fn ledger(&self) -> Vec<String> {
        let of = |e: Value| {
            let text = |field: &str| e[field].as_str().unwrap_or("-").to_owned();
            ["candidate", "target", "decision"].map(text).join(" ")
        };
        jsonl(&self.ledger_text()).into_iter().map(of).collect()
    }

    /// Asserts that a held-out run is refused and enters nothing.
    fn sealed_refusal(&self, candidate: &str, ratings: &Path, extra: &[&str]) -> String {
        let before = self.ledger_text();
        let e = refused(&self.score_held_out(candidate, ratings, extra));
        assert_eq!(self.ledger_text(), before, "{e}");
        e
    }
}

/// A candidate whose prompts are rated by the `<name=...>` answers.
fn candidate_module(files: &Files, name: &str) -> PathBuf {
    files.module(&format!("{name}.mjs"), &OTHER.replace("other", name))
}

/// The same with an implementation prompt that carries on the answer in the
/// plan.
fn candidate_module_by_plan(files: &Files, name: &str) -> PathBuf {
    files.module(
        &format!("{name}.mjs"),
        &OTHER_BY_PLAN.replace("other", name),
    )
}

fn right(item: &CorpusItem) -> &'static str {
    if reworked(item) { "hard" } else { "easy" }
}

#[test]
fn scoring_held_out_items_needs_the_flag() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| (right(i), "-"));
    let files = Files::study(&items);
    files.register();
    let rater = Rater::new();
    let ratings = files.sealed("ratings.jsonl", None, &rater);
    let e = refused(&files.score(&ratings, &[]));
    assert!(e.contains("is held out; pass --holdout"), "{e}");
    let e = refused(&files.score(&ratings, &["--candidate", "baseline"]));
    assert!(e.contains("--holdout"), "{e}");
    assert_eq!(files.ledger_text(), "");

    // Nor does the flag let in a dev item, or one of a project left out.
    let dev = files.rated("dev.jsonl", None, &rater, "3");
    let e = files.sealed_refusal("baseline", &dev, &[]);
    assert!(e.contains("open-job, a dev item"), "{e}");
    let mut lines = jsonl(&std::fs::read_to_string(&ratings).expect("ratings"));
    lines[0]["project"] = value!("quarry");
    lines[0]["id"] = value!("task/open-job");
    let left_out = files.write("left-out.jsonl", &to_jsonl(&lines).expect("jsonl"));
    let e = files.sealed_refusal("baseline", &left_out, &[]);
    assert!(e.contains("left out of the study"), "{e}");
    ok(&files.score_held_out("baseline", &ratings, &[]));
}

#[test]
fn a_held_out_run_is_entered_in_the_ledger() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| ("moderate", right(i)));
    // Of rdm's tier era one held-out item of each kind: too few for an
    // interval.
    for (id, body) in [("rework", "<other=hard>"), ("clean", "<other=easy>")] {
        let n = Some(u32::from(id == "rework"));
        items.push(CorpusItem {
            era: "tier".to_owned(),
            pre_dispatch_body: format!("<item=90> <base=moderate> {body}"),
            ..item("rdm", &format!("task/earlier-{id}"), "heldout", n, n)
        });
    }
    // Of harbour's two that are clean: no AUC.
    for id in ["task/old-one", "task/old-two"] {
        items.push(CorpusItem {
            era: "tier".to_owned(),
            pre_dispatch_body: "<item=91> <base=moderate> <other=easy>".to_owned(),
            ..item("harbour", id, "heldout", Some(0), Some(0))
        });
    }
    let files = Files::study(&items);
    files.register();
    let rater = Rater::new();
    let baseline = files.sealed("baseline.jsonl", None, &rater);
    let candidate = files.sealed(
        "candidate.jsonl",
        Some(&candidate_module(&files, "other")),
        &rater,
    );

    let o = files.score_held_out("baseline", &baseline, &[]);
    assert_eq!(json(&ok(&o))["candidate"], "baseline");
    let entries = jsonl(&files.ledger_text());
    assert_eq!(
        files.ledger(),
        ["baseline planning -", "baseline implementation -"]
    );
    assert_eq!(entries[0]["baselineDefinitionSha256"], Value::Null);
    assert_eq!(entries[0]["combined"]["difference"], Value::Null);
    assert_eq!(entries[0]["untestedConditions"], value!([]));

    let before = files.ledger_text();
    let args = ["--baseline", s(&baseline), "--format", "markdown"];
    let text = ok(&files.score_held_out("other", &candidate, &args));
    assert!(text.starts_with("Held-out run of `other`."), "{text}");
    let ledger = files.ledger_text();
    assert!(ledger.starts_with(&before), "the ledger is only added to");
    let entries = jsonl(&ledger);
    assert_eq!(
        files.ledger()[2..],
        ["other planning adopt", "other implementation adopt"]
    );
    let lib =
        &jsonl(&std::fs::read_to_string(&candidate).expect("ratings"))[0]["estimatorLibSha256"];
    // The hash of the two fields without spaces, in this order.
    let definition = rdm_devtools::measure::refuter_agreement::corpus::sha256(&format!(
        r#"{{"estimatorLibSha256":{lib},"rater":{}}}"#,
        value!(rater.command())
    ));
    let mut entry = entries[3].clone();
    let date = entry["date"].take();
    assert!(entry["secondsPerItem"].take().is_number());
    assert!(
        date.as_str().is_some_and(|d| d.len() == "2026-01-02".len()),
        "{date}"
    );
    let combined = value!({
        "auc": point(1.0),
        "baselineAuc": point(0.5),
        "difference": point(0.5),
        "minimumDetectable": null,
    });
    let stratum = |name: &str, items: usize, auc: Value, half: Value, rho: Value| {
        value!({
            "stratum": name, "items": items, "rework": items / 2,
            "auc": auc, "baselineAuc": half, "difference": half, "rho": rho,
        })
    };
    let bare = |x: f64| value!({"value": x, "low": null, "high": null});
    assert_eq!(
        entry,
        value!({
            "date": null,
            "candidate": "other",
            "role": "decide",
            "target": "implementation",
            "definitionSha256": definition,
            "estimatorLibSha256": lib,
            "raterModels": ["model-of-other"],
            "repeats": 3,
            "secondsPerItem": null,
            "baselineDefinitionSha256": entries[0]["definitionSha256"],
            "strata": [
                stratum("A/effort", 16, point(1.0), point(0.5), point(1.0)),
                stratum("rdm/effort", 10, point(1.0), point(0.5), point(1.0)),
                stratum("rdm/tier", 2, bare(1.0), bare(0.5), value!({"value": null, "low": null, "high": null})),
            ],
            "combined": combined,
            "heldoutProjects": combined,
            "noAuc": ["B/tier"],
            "untestedConditions": [{"condition": "no-stratum-worse", "stratum": "rdm/tier"}],
            "decision": "adopt",
        })
    );
    // What is committed names no item, no private project and no rater.
    for private in ["orchard", "harbour", "task/", "kept-", &rater.command()] {
        assert!(!ledger.contains(private), "{private}: {ledger}");
        assert!(!text.contains(private), "{private}: {text}");
    }
    for line in [
        "Without an AUC, and not in the combined figures: B/tier.",
        "- Could not be tested: the interval of rdm/tier does not lie below 0. Difference: 0.5000 [n/a].",
    ] {
        assert!(text.lines().any(|l| l == line), "{line}: {text}");
    }
}

#[test]
fn a_second_run_of_a_candidate_is_refused_and_changes_no_file() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| ("moderate", right(i)));
    let files = Files::study(&items);
    files.register();
    let rater = Rater::new();
    let baseline = files.sealed("baseline.jsonl", None, &rater);
    let candidate = files.sealed(
        "candidate.jsonl",
        Some(&candidate_module(&files, "other")),
        &rater,
    );
    let against = ["--baseline", s(&baseline)];
    let planning = [&against[..], &["--target", "planning"]].concat();
    ok(&files.score_held_out("baseline", &baseline, &[]));
    ok(&files.score_held_out("measured", &candidate, &planning));
    assert_eq!(
        files.ledger()[2..],
        ["measured planning -"],
        "it is never adopted"
    );

    let registry = || {
        let entries = std::fs::read_dir(files.path("registry")).expect("registry");
        let read = |e: std::io::Result<std::fs::DirEntry>| {
            let path = e.expect("entry").path();
            (std::fs::read(&path).expect("file"), path)
        };
        let mut files: Vec<(Vec<u8>, PathBuf)> = entries.map(read).collect();
        files.sort();
        files
    };
    let before = registry();
    for (name, ratings, extra, why) in [
        (
            "measured",
            &candidate,
            &planning[..],
            "measured was scored on the held-out set for the planning target",
        ),
        // One of the two targets is enough.
        (
            "measured",
            &candidate,
            &against,
            "has one run for each target",
        ),
        (
            "baseline",
            &baseline,
            &[],
            "this estimator and rater for the planning target already",
        ),
    ] {
        let e = files.sealed_refusal(name, ratings, extra);
        assert!(e.contains(why), "{e}");
    }
    assert_eq!(registry(), before);

    // The other target still has its run.
    let implementation = [&against[..], &["--target", "implementation"]].concat();
    ok(&files.score_held_out("measured", &candidate, &implementation));
    assert_eq!(files.ledger()[3..], ["measured implementation -"]);
}

#[test]
fn a_result_that_cannot_be_entered_is_not_shown() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| (right(i), "-"));
    let files = Files::study(&items);
    files.register();
    let ratings = files.sealed("ratings.jsonl", None, &Rater::new());
    // It reads as a ledger that is not there yet, and cannot be made.
    let ledger = files.path("registry/holdout-ledger.jsonl");
    std::os::unix::fs::symlink(files.path("no-such-directory/ledger"), &ledger).expect("symlink");
    let e = refused(&files.score_held_out("baseline", &ratings, &[]));
    assert!(e.contains("cannot use the held-out ledger"), "{e}");
    std::fs::remove_file(&ledger).expect("remove");
    ok(&files.score_held_out("baseline", &ratings, &[]));
}

#[test]
fn held_out_scoring_needs_the_selection_the_rule_gives() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| (right(i), "-"));
    let files = Files::study(&items);
    files.register();
    let ratings = files.sealed("ratings.jsonl", None, &Rater::new());
    let path = files.path("registry/heldout-projects.json");
    let committed = std::fs::read_to_string(&path).expect("selection");
    let refused_with = |edit: &dyn Fn(&mut Value)| {
        let mut edited = json(&committed);
        edit(&mut edited);
        std::fs::write(&path, edited.to_string()).expect("write");
        files.sealed_refusal("baseline", &ratings, &[])
    };
    let e = refused_with(&|v| v["projects"][2]["group"] = "tuning".into());
    assert!(e.contains("B is [tuning, planning 5/5"), "{e}");
    let e = refused_with(&|v| v["projects"][0]["implementation"]["rework"] = 9.into());
    assert!(
        e.contains("A is [tuning, planning 8/9, implementation 9/9]"),
        "{e}"
    );
    std::fs::remove_file(&path).expect("remove");
    let e = files.sealed_refusal("baseline", &ratings, &[]);
    assert!(e.contains("does not exist; write it with"), "{e}");
    assert_eq!(files.ledger_text(), "");
    std::fs::write(&path, committed).expect("write");
    ok(&files.score_held_out("baseline", &ratings, &[]));
}

#[test]
fn held_out_scoring_needs_a_registered_candidate_and_the_right_baseline() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| ("moderate", right(i)));
    let files = Files::study(&items);
    let rater = Rater::new();
    let baseline = files.sealed("baseline.jsonl", None, &rater);
    let candidate = files.sealed(
        "candidate.jsonl",
        Some(&candidate_module(&files, "other")),
        &rater,
    );
    let e = files.sealed_refusal("baseline", &baseline, &[]);
    assert!(e.contains("holdout-candidates.json"), "{e}");
    files.register();

    let e = refused(&files.score(&baseline, &["--holdout"]));
    assert!(e.contains("--candidate"), "{e}");
    let e = files.sealed_refusal("somebody", &baseline, &[]);
    assert!(
        e.contains("\"somebody\" is not among the candidates"),
        "{e}"
    );
    let tails = files.path("tails.json");
    let e = files.sealed_refusal("baseline", &baseline, &["--tails", s(&tails)]);
    assert!(e.contains("--tails is for the dev split"), "{e}");
    assert!(!tails.exists());

    let against = |path: &'static str| ["--baseline".to_owned(), s(&files.path(path)).to_owned()];
    let refusal = |name: &str, ratings: &Path, extra: &[String]| {
        let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
        files.sealed_refusal(name, ratings, &extra)
    };
    // The baseline is the estimator in use, scored alone and first.
    let e = refusal("other", &candidate, &against("baseline.jsonl"));
    assert!(e.contains("no baseline for the planning target"), "{e}");
    let e = refusal("baseline", &candidate, &[]);
    assert!(e.contains("the estimator in use"), "{e}");
    let e = refusal("baseline", &baseline, &against("candidate.jsonl"));
    assert!(e.contains("leave out --baseline"), "{e}");
    ok(&files.score_held_out("baseline", &baseline, &[]));

    let e = refusal("other", &candidate, &[]);
    assert!(
        e.contains("pass the ratings of \"baseline\" as --baseline"),
        "{e}"
    );
    let e = refusal("other", &candidate, &against("candidate.jsonl"));
    assert!(
        e.contains("not have the ratings of the baseline in place for the planning target"),
        "{e}"
    );
    assert!(
        !e.contains("--target"),
        "both targets have the same baseline: {e}"
    );
    // The same module by another rater is another baseline.
    let lines = std::fs::read_to_string(&baseline).expect("ratings");
    files.write("another.jsonl", &lines.replace(&rater.command(), "another"));
    let e = refusal("other", &candidate, &against("another.jsonl"));
    assert!(e.contains("another.jsonl does not have the ratings"), "{e}");
    assert_eq!(files.ledger().len(), 2);
}

#[test]
fn held_out_scoring_needs_every_repeat_of_every_item() {
    let mut items = sealed_study_items();
    mark(&mut items, |i| ("moderate", right(i)));
    let files = Files::study(&items);
    files.register();
    let baseline = files.sealed("baseline.jsonl", None, &Rater::new());
    let lines = jsonl(&std::fs::read_to_string(&baseline).expect("ratings"));
    assert_eq!(lines.len(), HELD_OUT * 3);
    let refusal = |lines: Vec<Value>| {
        let path = files.write("part.jsonl", &to_jsonl(&lines).expect("jsonl"));
        files.sealed_refusal("baseline", &path, &[])
    };
    let twice = lines.iter().filter(|l| l["repeat"] != 3).cloned();
    let e = refusal(twice.collect());
    assert!(
        e.contains("the candidate's ratings in") && e.contains("have 2 repeat(s), and 36 of"),
        "{e}"
    );
    assert!(e.contains("again with --repeats 3"), "{e}");

    // A fifth repeat of one item fails, which leaves four that agree.
    let mut five = lines.clone();
    for repeat in [4, 5] {
        five.extend(
            lines
                .iter()
                .filter(|l| l["repeat"] == 1)
                .cloned()
                .map(|mut l| {
                    l["repeat"] = value!(repeat);
                    l
                }),
        );
    }
    let whole = files.write("five.jsonl", &to_jsonl(&five).expect("jsonl"));
    five.last_mut().expect("a line")["difficulty"] = Value::Null;
    let e = refusal(five);
    assert!(e.contains("have 5 repeat(s), and 1 of"), "{e}");
    assert!(e.contains("again with --repeats 5"), "{e}");
    // An item that was never rated.
    let e = refusal(lines[3..].to_vec());
    assert!(e.contains("have 3 repeat(s), and 3 of"), "{e}");

    // Each side goes by its own number of repeats, and the baseline's have to
    // be all there too.
    ok(&files.score_held_out("baseline", &whole, &[]));
    let mut candidate = lines.clone();
    for l in &mut candidate {
        l["estimatorLibSha256"] = value!("another");
    }
    let candidate = files.write("candidate.jsonl", &to_jsonl(&candidate).expect("jsonl"));
    let part = files.path("part.jsonl");
    let e = files.sealed_refusal("other", &candidate, &["--baseline", s(&part)]);
    assert!(e.contains("the baseline's ratings in"), "{e}");
    ok(&files.score_held_out("other", &candidate, &["--baseline", s(&whole)]));
}

/// Gives every item the answers to today's prompt and, for each of `names`, to
/// that candidate's: for planning in the body, for implementation in the plan.
fn mark_all(
    items: &mut [CorpusItem],
    names: &[&str],
    answer: impl Fn(&str, &str, &CorpusItem) -> &'static str,
) {
    for (n, item) in items.iter_mut().enumerate() {
        let answers = |target: &str| {
            let of = |name: &&str| format!(" <{name}={}>", answer(name, target, item));
            let of_all: String = names.iter().map(of).collect();
            format!("<item={n}> <base=moderate>{of_all}")
        };
        let (body, plan) = (answers("planning"), answers("implementation"));
        item.pre_dispatch_body = body;
        item.plan.as_mut().expect("a plan").body = plan;
    }
}

/// The right answer, except that for planning `spans` is wrong about half of
/// every project, `uneven` about all of rdm, and `local` about all of the
/// held-out project. So for planning each of them fails one condition of the
/// rule, and for implementation none.
fn wrong_somewhere(name: &str, target: &str, i: &CorpusItem) -> &'static str {
    let number =
        i.id.rsplit('-')
            .next()
            .and_then(|n| n.parse::<usize>().ok());
    let fails = target == "planning"
        && match name {
            "spans" => number.is_some_and(|n| n % 2 == 0),
            "uneven" => i.project == "rdm",
            "local" => i.project == "harbour",
            _ => false,
        };
    match reworked(i) != fails {
        true => "hard",
        false => "easy",
    }
}

#[test]
fn the_rule_adopts_or_keeps_each_target() {
    let mut items = sealed_study_items();
    let names = ["spans", "uneven", "local", "other"];
    mark_all(&mut items, &names, wrong_somewhere);
    let files = Files::study(&items);
    files.register();
    let rater = Rater::new();
    let baseline = files.sealed("baseline.jsonl", None, &rater);
    let score = |name: &str, format: &str| {
        // Each has a ledger of its own, or one that was adopted would be the
        // baseline of the next.
        let _ = std::fs::remove_file(files.path("registry/holdout-ledger.jsonl"));
        ok(&files.score_held_out("baseline", &baseline, &[]));
        let ratings = files.path(&format!("{name}.jsonl"));
        let args = ["--baseline", s(&baseline), "--format", format];
        ok(&files.score_held_out(name, &ratings, &args))
    };
    for (name, failed) in [
        ("other", None),
        ("spans", Some(value!({"condition": "combined-better"}))),
        (
            "uneven",
            Some(value!({"condition": "no-stratum-worse", "stratum": "rdm/effort"})),
        ),
        (
            "local",
            Some(value!({"condition": "heldout-projects-not-worse"})),
        ),
    ] {
        let module = candidate_module_by_plan(&files, name);
        files.sealed(&format!("{name}.jsonl"), Some(&module), &rater);
        let report = json(&score(name, "json"));
        let [planning, implementation] =
            ["planning", "implementation"].map(|t| of_target(&report, t));
        for t in [planning, implementation] {
            assert_eq!(t["untested"], value!([]), "{name}");
        }
        assert_eq!(implementation["decision"], "adopt", "{name}");
        assert_eq!(implementation["failed"], value!([]), "{name}");
        let decision = if failed.is_some() { "keep" } else { "adopt" };
        assert_eq!(planning["decision"], decision, "{name}");
        assert_eq!(
            files.ledger()[2..],
            [
                format!("{name} planning {decision}"),
                format!("{name} implementation adopt")
            ]
        );
        let combined = &planning["combined"]["difference"];
        let [low, high] = ["low", "high"].map(|k| combined[k].as_f64().expect("a number"));
        let mut reasons = planning["failed"].as_array().expect("reasons").clone();
        let Some(mut failed) = failed else {
            assert_eq!(reasons, Vec::<Value>::new());
            assert!(low > 0.0);
            continue;
        };
        // Only the failed condition is named, with its interval.
        if name == "spans" {
            assert!(low < 0.0 && high > 0.0, "{combined}");
            failed["difference"] = combined.clone();
        } else {
            assert!(low > 0.0, "{name}: {combined}");
            failed["difference"] = point(-0.5);
        }
        assert_eq!(reasons.pop(), Some(failed), "{name}");
        assert_eq!(reasons, Vec::<Value>::new(), "{name}");
    }

    let text = score("local", "markdown");
    let (planning, implementation) = text.split_once("### implementation").expect("two targets");
    assert!(
        planning.contains("Decision: **keep**, where the minimum detectable difference is "),
        "{text}"
    );
    assert!(
        planning.contains("- Failed: the combined interval of the held-out projects does not lie below 0. Difference: -0.5000 [-0.5000, -0.5000]."),
        "{text}"
    );
    assert!(implementation.contains("Decision: **adopt**"), "{text}");
    assert!(!implementation.contains("Failed"), "{text}");
}

#[test]
fn an_adopted_candidate_is_the_next_baseline() {
    let mut items = sealed_study_items();
    mark_all(&mut items, &["uneven", "other"], wrong_somewhere);
    let files = Files::study(&items);
    files.register();
    let rater = Rater::new();
    let rated = |name: &str| {
        let module = candidate_module_by_plan(&files, name);
        files.sealed(&format!("{name}.jsonl"), Some(&module), &rater)
    };
    let baseline = files.sealed("baseline.jsonl", None, &rater);
    let (uneven, other) = (rated("uneven"), rated("other"));
    ok(&files.score_held_out("baseline", &baseline, &[]));
    ok(&files.score_held_out("uneven", &uneven, &["--baseline", s(&baseline)]));
    assert_eq!(
        files.ledger()[2..],
        ["uneven planning keep", "uneven implementation adopt"]
    );

    // Now each target has a baseline of its own, so they are scored apart,
    // from the ratings there are.
    let calls = rater.calls().len();
    for (given, target, in_place) in [
        (&baseline, "implementation", "\"uneven\""),
        (&uneven, "planning", "\"baseline\""),
    ] {
        let e = files.sealed_refusal("other", &other, &["--baseline", s(given)]);
        assert!(
            e.contains(&format!("for the {target} target")) && e.contains(in_place),
            "{e}"
        );
        assert!(e.contains("a command of its own with --target"), "{e}");
    }
    for (given, target) in [(&baseline, "planning"), (&uneven, "implementation")] {
        let args = ["--baseline", s(given), "--target", target];
        ok(&files.score_held_out("other", &other, &args));
    }
    assert_eq!(
        files.ledger()[4..],
        ["other planning adopt", "other implementation keep"]
    );
    let entries = jsonl(&files.ledger_text());
    assert_eq!(
        entries[5]["baselineDefinitionSha256"],
        entries[3]["definitionSha256"]
    );
    let args = ["--baseline", s(&other), "--target", "planning"];
    ok(&files.score_held_out("measured", &uneven, &args));
    assert_eq!(rater.calls().len(), calls);
}

/// A coefficients file for the scorer whose answers are in `scores`: an item
/// is `hard` when its scores say so, and else `easy`.
fn coefficients(files: &Files, name: &str, scores: &Path) -> PathBuf {
    let lines = std::fs::read_to_string(scores).expect("scores");
    let scorer = &json(lines.lines().next().expect("a line"))["definition"];
    let formula = value!({
        "cuts": [-9.0, 0.0, 0.0],
        "fit": {"items": 60, "rework": 30, "seed": 1, "strength": 0.1, "withoutRework": 30},
        "weights": {"ambiguity": 1.0, "coupling": 1.0, "subtlety": 1.0, "verification": -1.0},
    });
    let file = value!({
        "effort": "medium",
        "format": 1,
        "scorer": scorer,
        "targets": {"planning": formula, "implementation": formula},
    });
    files.write(name, &file.to_string())
}

/// The arguments for the model `m:4b` of `server`, whose memory is said to be
/// `peak`.
fn local<'a>(url: &'a str, peak: &'a str) -> [&'a str; 6] {
    [
        "--scorer",
        url,
        "--scorer-model",
        "m:4b",
        "--memory-cmd",
        peak,
    ]
}

/// A study whose held-out items a formula is to be judged on, with the
/// baseline's ratings, which are in the ledger, and a server with the model
/// `m:4b` that gives every item the scores of its burden.
fn formula_study() -> (Files, PathBuf, FakeScorer) {
    let mut items = sealed_study_items();
    mark_all(&mut items, &["formula"], |_, _, i| right(i));
    let files = Files::study(&items);
    files.register();
    let baseline = files.sealed("baseline.jsonl", None, &Rater::new());
    ok(&files.score_held_out("baseline", &baseline, &[]));
    let server = FakeScorer::start(FakeModel::local("m:4b"), |text| {
        Reply::Scores(if text.contains("<formula=hard>") {
            [5.0, 4.0, 2.0, 4.0, 3.0]
        } else {
            [2.0, 2.0, 4.0, 1.0, 3.0]
        })
    });
    (files, baseline, server)
}

/// Has `scorer` score the held-out items three times, and gives their ratings
/// by a formula and what `apply-formula` says of them.
fn rated_by_formula(files: &Files, name: &str, scorer: &[&str]) -> (PathBuf, String) {
    let scores = files.path(&format!("{name}-scores.jsonl"));
    let split = ["--split", "heldout"];
    let args = ["--repeats", "3", "--cache", s(&scores)];
    ok(&files.study_eval("scores", &[&split, &args[..], scorer].concat()));
    let formula = coefficients(files, &format!("{name}.json"), &scores);
    let out = files.path(&format!("{name}-ratings.jsonl"));
    let args = ["--coefficients", s(&formula), "--scores", s(&scores)];
    let args = [&split, &args[..], &["--out", s(&out)]].concat();
    let said = ok(&files.study_eval("apply-formula", &args));
    assert!(said.contains("0 rating(s) missing"), "{said}");
    (out, said)
}

#[test]
fn a_formula_is_entered_with_its_time_and_memory() {
    let (files, baseline, server) = formula_study();
    let command = r#"if grep -q "<formula=hard>"; then n=5; v=1; else n=1; v=5; fi
        echo "{\"type\":\"result\",\"modelUsage\":{\"hosted\":{}},\"result\":\"{\\\"ambiguity\\\":$n,\\\"subtlety\\\":$n,\\\"verification\\\":$v,\\\"coupling\\\":$n,\\\"size\\\":2}\"}""#;
    let (hosted, said) = rated_by_formula(&files, "hosted", &["--scorer-cmd", command]);
    assert!(said.contains("peak memory not measured"), "{said}");
    let url = server.url();
    let (ours, said) = rated_by_formula(&files, "ours", &local(&url, "echo 7700000000"));
    assert!(said.contains("peak memory 7,700,000,000 bytes"), "{said}");
    assert!(!server.is_loaded());

    // The reference first: a candidate that is adopted takes the place of the
    // baseline, and the reference could not be compared with it any more.
    let args = ["--baseline", s(&baseline)];
    ok(&files.score_held_out("measured", &hosted, &args));
    ok(&files.score_held_out("local", &ours, &args));
    assert_eq!(
        files.ledger()[2..],
        [
            "measured planning -",
            "measured implementation -",
            "local planning adopt",
            "local implementation adopt",
        ]
    );
    let entries = jsonl(&files.ledger_text());
    for entry in &entries[2..] {
        assert_eq!(
            entry["baselineDefinitionSha256"],
            entries[0]["definitionSha256"]
        );
        assert_eq!(entry["combined"]["difference"], point(0.5));
        assert!(entry["secondsPerItem"].is_number(), "{entry}");
    }
    for entry in &entries[2..4] {
        assert_eq!(entry["raterModels"], value!(["hosted"]));
        assert_eq!(entry.get("peakMemoryBytes"), None);
    }
    for entry in &entries[4..] {
        assert_eq!(entry["raterModels"], value!(["m:4b"]));
        assert_eq!(entry["peakMemoryBytes"], 7_700_000_000_u64);
    }
}

#[test]
fn the_ledger_has_the_mean_time_and_no_peak_that_may_be_too_low() {
    let (files, baseline, server) = formula_study();
    // It fails at the first answer, which is about planning.
    let asked = files.path("asked");
    let peak = format!(
        "if [ -e '{0}' ]; then echo 7700000000; else touch '{0}'; exit 1; fi",
        s(&asked)
    );
    let url = server.url();
    let (ratings, said) = rated_by_formula(&files, "ours", &local(&url, &peak));
    let of = |target: &str| said.lines().find(|l| l.starts_with(target)).expect(target);
    let measured = "peak memory 7,700,000,000 bytes";
    let partly = format!("{measured}, not measured for 1 answer(s)");
    assert!(of("planning").ends_with(&partly), "{said}");
    assert!(of("implementation").ends_with(measured), "{said}");

    let mut lines = jsonl(&std::fs::read_to_string(&ratings).expect("ratings"));
    for line in &mut lines {
        let planning = line["targets"] == value!(["planning"]);
        line["seconds"] = value!(match (planning, line["repeat"].as_u64()) {
            (true, Some(1)) => 2.0,
            (true, Some(2)) => 4.0,
            (true, _) => 9.0,
            (false, Some(1)) => 10.0,
            (false, Some(2)) => 20.0,
            (false, _) => 60.0,
        });
    }
    let timed = files.write("timed.jsonl", &to_jsonl(&lines).expect("jsonl"));
    ok(&files.score_held_out("measured", &timed, &["--baseline", s(&baseline)]));
    let entries = jsonl(&files.ledger_text());
    let [.., planning, implementation] = &entries[..] else {
        panic!("{entries:?}");
    };
    assert_eq!(planning["target"], "planning");
    assert_eq!(planning["secondsPerItem"], 5.0);
    assert_eq!(planning.get("peakMemoryBytes"), None);
    assert_eq!(implementation["target"], "implementation");
    assert_eq!(implementation["secondsPerItem"], 30.0);
    assert_eq!(implementation["peakMemoryBytes"], 7_700_000_000_u64);
}

/// The dev items of [`study_items`].
const DEV: usize = 27;

/// Rates the dev items by the formula of [`coefficients`] over the scores in
/// `cache`, and gives what the command says and the ratings.
fn dev_by_formula(files: &Files, cache: &Path) -> (String, Vec<Value>) {
    let formula = coefficients(files, "formula.json", cache);
    let out = files.path("ratings.jsonl");
    let args = ["--coefficients", s(&formula), "--scores", s(cache)];
    let args = [&["--split", "dev", "--out", s(&out)], &args[..]].concat();
    let said = ok(&files.study_eval("apply-formula", &args));
    let ratings = std::fs::read_to_string(&out).expect("ratings");
    (said, jsonl(&ratings))
}

#[test]
fn an_item_without_scores_has_no_difficulty_and_is_counted() {
    let mut items = study_items();
    let dev = |i: &CorpusItem| ["rdm", "orchard"].contains(&&*i.project) && i.split == "dev";
    let first = items.iter_mut().find(|i| dev(i)).expect("a dev item");
    first.plan.as_mut().expect("a plan").body = "<broken>".to_owned();
    let failed = first.id.clone();
    let last = items.iter().rfind(|i| dev(i)).expect("a dev item");
    let never_asked = last.id.clone();
    let files = Files::study(&items);
    let server = FakeScorer::start(FakeModel::local("m:4b"), |text| {
        if text.contains("<broken>") {
            Reply::Status(500, "out of memory".to_owned())
        } else {
            Reply::Scores([5.0, 4.0, 2.0, 4.0, 3.0])
        }
    });
    let (url, cache) = (server.url(), files.path("scores.jsonl"));
    let all_but_one = (DEV - 1).to_string();
    let args = ["--split", "dev", "--target", "implementation"];
    let args = [
        &args[..],
        &["--max-calls", &all_but_one, "--cache", s(&cache)],
    ]
    .concat();
    let args = [&args[..], &local(&url, "echo 1")].concat();
    ok(&files.study_eval("scores", &args));

    let (said, ratings) = dev_by_formula(&files, &cache);
    for (target, missing) in [("planning", DEV), ("implementation", 2)] {
        let counted = format!("{target}: {DEV} items, 1 repeat(s), {missing} rating(s) missing");
        assert!(said.contains(&counted), "{said}");
    }
    let without: Vec<(&Value, &Value)> = ratings
        .iter()
        .filter(|r| r["targets"] == value!(["implementation"]) && r["difficulty"].is_null())
        .map(|r| (&r["id"], &r["error"]))
        .collect();
    let refused = "the scorer answered with status 500: out of memory";
    assert_eq!(
        without,
        [
            (&value!(failed), &value!(refused)),
            (&value!(never_asked), &value!("it was not scored")),
        ]
    );
}

#[test]
fn items_that_are_not_rated_do_not_raise_the_repeats() {
    let files = Files::study(&study_items());
    let server = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::Scores([3.0; 5]));
    let (url, cache) = (server.url(), files.path("scores.jsonl"));
    let scorer = [&local(&url, "echo 1")[..], &["--cache", s(&cache)]].concat();
    // One file for both splits, of which the other is scored more often.
    for split in [
        &["--split", "heldout", "--longest", "1", "--repeats", "3"][..],
        &["--split", "dev"],
    ] {
        ok(&files.study_eval("scores", &[&scorer, split].concat()));
    }
    let (said, ratings) = dev_by_formula(&files, &cache);
    let counted = format!("{DEV} items, 1 repeat(s), 0 rating(s) missing");
    assert_eq!(said.matches(&counted).count(), 2, "{said}");
    assert_eq!(ratings.len(), 2 * DEV);
}

#[test]
fn the_judged_formula_rates_with_the_scorer_it_names() {
    let mut items = study_items();
    for (n, item) in items.iter_mut().enumerate() {
        let text = format!("Job {n} {}", ["<tangled>", "<plain>"][n % 2]);
        item.plan.as_mut().expect("a plan").body.clone_from(&text);
        item.pre_dispatch_body = text;
    }
    let tangled: std::collections::BTreeSet<(&str, &str)> = items
        .iter()
        .filter(|i| i.pre_dispatch_body.contains("<tangled>"))
        .map(|i| (i.project.as_str(), i.id.as_str()))
        .collect();
    let files = Files::study(&items);

    let judged = fixture("estimate-history/formula-local.json");
    let named = json(&std::fs::read_to_string(&judged).expect("the formula"))["scorer"].take();
    let text = |field: &str| named[field].as_str().expect(field).to_owned();
    let (name, limit) = (text("model"), named["maxInputChars"].to_string());
    let model = FakeModel {
        digest: text("digest"),
        ..FakeModel::decides(&name)
    };
    let server = FakeScorer::start(model, |text| {
        Reply::Scores(if text.contains("<tangled>") {
            [5.0, 5.0, 1.0, 5.0, 3.0]
        } else {
            [1.0, 1.0, 5.0, 1.0, 3.0]
        })
    });
    let (url, cache) = (server.url(), files.path("scores.jsonl"));
    let mut scorer = local(&url, "echo 1");
    scorer[3] = &name;
    let args = ["--split", "dev", "--max-input-chars", &limit];
    let args = [&args[..], &["--cache", s(&cache)], &scorer].concat();
    ok(&files.study_eval("scores", &args));

    let out = files.path("ratings.jsonl");
    let args = ["--split", "dev", "--coefficients", s(&judged)];
    let args = [&args[..], &["--scores", s(&cache), "--out", s(&out)]].concat();
    ok(&files.study_eval("apply-formula", &args));
    let ratings = jsonl(&std::fs::read_to_string(&out).expect("ratings"));
    assert_eq!(ratings.len(), 2 * DEV);
    for rating in &ratings {
        let item = ["project", "id"].map(|field| rating[field].as_str().expect(field));
        let expected = match tangled.contains(&(item[0], item[1])) {
            true => "hard",
            false => "trivial",
        };
        assert_eq!(rating["difficulty"], expected, "{rating}");
    }
}

#[test]
fn a_signal_ends_a_run_that_waits_for_the_model() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let files = Files::study(&study_items());
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let server = FakeScorer::start(FakeModel::local("m:4b"), move |_| {
        // The second answer, after the first measurement of the memory.
        if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            std::thread::sleep(Duration::from_secs(5));
        }
        Reply::Scores([3.0; 5])
    });
    let url = server.url();
    let mut run = measure()
        .args(["estimate-eval", "scores", "--split", "dev"])
        .args(["--corpus", s(&files.path("corpus.jsonl"))])
        .args(["--projects", s(&files.path("projects.json"))])
        .args(["--registry", s(&files.path("registry"))])
        .args(["--cache", s(&files.path("scores.jsonl"))])
        .args(["--max-calls", "2"])
        .args(local(&url, "echo 1"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("rdm-measure starts");
    let end = Instant::now() + Duration::from_secs(60);
    while server.texts().len() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    let pid = i32::try_from(run.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
        .expect("a pid");
    rustix::process::kill_process(pid, rustix::process::Signal::INT).expect("signal");
    let status = run.wait().expect("it ends");
    let by = rustix::process::Signal::INT.as_raw();
    assert_eq!(status.signal(), Some(by), "{status}");
}

#[test]
fn a_formula_passes_the_size_on_and_finds_a_shortened_text() {
    let mut items = study_items();
    for (n, item) in items.iter_mut().enumerate() {
        let size = ["<small>", "<middling>", "<huge>"][n % 3];
        item.pre_dispatch_body = format!("Body {n} {size}");
        item.plan.as_mut().expect("a plan").body = format!("Plan {n} {size}");
    }
    let dev = |i: &CorpusItem| ["rdm", "orchard"].contains(&&*i.project) && i.split == "dev";
    let count = items.iter().filter(|i| dev(i)).count();
    let long = items.iter_mut().find(|i| dev(i)).expect("a dev item");
    long.plan.as_mut().expect("a plan").body = "<huge> ".repeat(5_000);
    let files = Files::study(&items);
    let server = FakeScorer::start(FakeModel::decides("m:4b"), |text| {
        if text.len() > 25_000 {
            return Reply::Status(413, "text and schema must not exceed 64 KiB".to_owned());
        }
        let size = match text {
            t if t.contains("<small>") => 1.0,
            t if t.contains("<middling>") => 2.5,
            _ => 5.0,
        };
        Reply::Scores([4.2, 3.9, 1.8, 4.4, size])
    });
    let (url, cache) = (server.url(), files.path("scores.jsonl"));
    let scorer = local(&url, "echo 1");
    let args = [&scorer[..], &["--split", "dev", "--cache", s(&cache)]].concat();

    let plan = ok(&files.study_eval("scores", &[&args[..], &["--dry-run"]].concat()));
    let said = format!("planned {} call(s), done 0", 2 * count);
    assert!(plan.contains(&said), "{plan}");
    assert_eq!(server.texts(), [""; 0]);

    // The long plan is sent twice, and only the second time taken.
    ok(&files.study_eval("scores", &[&args[..], &["--longest", "1"]].concat()));
    assert_eq!(server.texts().len(), 3);
    ok(&files.study_eval("scores", &args));
    assert_eq!(server.texts().len(), 2 * count + 1);

    let formula = coefficients(&files, "formula.json", &cache);
    let out = files.path("ratings.jsonl");
    let args = ["--coefficients", s(&formula), "--scores", s(&cache)];
    let args = [&["--split", "dev", "--out", s(&out)], &args[..]].concat();
    let said = ok(&files.study_eval("apply-formula", &args));
    assert!(
        said.contains("implementation: ")
            && said.contains("0 rating(s) missing, 1 answer(s) to a shortened text"),
        "{said}"
    );
    let ratings = jsonl(&std::fs::read_to_string(&out).expect("ratings"));
    assert_eq!(ratings.len(), 2 * count);
    let mut sizes = std::collections::BTreeSet::new();
    for rating in &ratings {
        assert_eq!(rating["difficulty"], "hard");
        if rating["targets"] == value!(["planning"]) {
            assert_eq!(rating.get("size"), None);
        } else {
            sizes.insert(rating["size"].as_u64());
        }
    }
    assert_eq!(sizes, [Some(1), Some(3), Some(5)].into());

    // Scores of another scorer are not taken for its.
    let other = std::fs::read_to_string(&formula).expect("coefficients");
    let id = json(&other)["scorer"]["definitionSha256"].clone();
    let other = other.replace(id.as_str().expect("a hash"), "another");
    files.write("formula.json", &other);
    let e = refused(&files.study_eval("apply-formula", &args));
    assert!(e.contains("no answer of the scorer"), "{e}");
}
