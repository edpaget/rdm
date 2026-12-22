//! `rdm-measure replay-refuter-corpus`: the refuter profile replay, driven
//! as a real child process over a corpus, labels file and two-commit git
//! repository generated in a temp dir. The `rdm-devtools-fixture` fakes
//! stand in for `claude` (answering per item marker and per `--effort`) and
//! for `rdm` (`review show` and `model resolve`); the prompt is rendered by
//! the real `review.mjs` through Node. No test dispatches a real agent, and
//! nothing here reads a mined corpus or a source file.

mod measure_support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use measure_support::{fails, ok, run_with, stderr};
use rdm_devtools::measure::refuter_agreement::corpus::sha256;
use rdm_devtools::measure::refuter_agreement::paired::mdd_paired;
use serde_json::{Value, json};

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

const GIT_CONTEXT_VARS: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
];

fn git(repo: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for k in GIT_CONTEXT_VARS {
        cmd.env_remove(k);
    }
    let out = cmd.stdin(Stdio::null()).output().expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn mark(id: &str) -> String {
    format!("[MARK:{id}]")
}

/// Every marker kind a corpus item, document or answer carries.
const MARKERS: [&str; 4] = ["[MARK:", "[RAT:", "[EXC:", "[DOC:"];

/// How an item's context block is recorded.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    /// A code item: review source, phase show, plan show.
    Code,
    /// A plan item with a pinned source.
    PinnedPlan,
    /// A plan item with no source pin.
    Plan,
    /// An unrecoverable block (a free-form `cat` command).
    Broken,
}

struct Spec {
    id: &'static str,
    mode: &'static str,
    /// `refuted`, `open`, `unpersisted`, `addressed` or `wont-fix`.
    kind: &'static str,
    review: &'static str,
    confidence: u64,
    block: Block,
    /// Code: replace the head with an absent commit.
    absent_head: bool,
}

const fn spec(
    id: &'static str,
    mode: &'static str,
    kind: &'static str,
    review: &'static str,
    block: Block,
) -> Spec {
    Spec {
        id,
        mode,
        kind,
        review,
        confidence: 90,
        block,
        absent_head: false,
    }
}

/// The standard corpus. Code: addressed x2, a labelled not-defect refuted at
/// inclusion 0.5, a labelled defect refuted, a labelled not-defect survivor,
/// wont-fix, an unlabelled refuted item, a below-floor addressed item, and
/// three skips (a broken block, an unknown review, an absent head). Plan: a
/// pinned addressed item, an unpinned labelled-defect refuted item and an
/// unpinned labelled not-defect survivor.
fn specs() -> Vec<Spec> {
    vec![
        spec("c-add-1", "code", "addressed", "rv-1", Block::Code),
        spec("c-add-2", "code", "addressed", "rv-1", Block::Code),
        spec("c-ref-1", "code", "refuted", "rv-2", Block::Code),
        spec("c-ref-2", "code", "refuted", "rv-2", Block::Code),
        spec("c-sur-1", "code", "open", "rv-3", Block::Code),
        spec("c-wf-1", "code", "wont-fix", "rv-3", Block::Code),
        spec("c-unl-1", "code", "refuted", "rv-4", Block::Code),
        Spec {
            confidence: 50,
            ..spec("c-low-1", "code", "addressed", "rv-4", Block::Code)
        },
        spec("c-bad-1", "code", "addressed", "rv-4", Block::Broken),
        spec("c-norev-1", "code", "addressed", "rv-missing", Block::Code),
        Spec {
            absent_head: true,
            ..spec("c-nohead-1", "code", "addressed", "rv-4", Block::Code)
        },
        spec("p-add-1", "plan", "addressed", "rv-5", Block::PinnedPlan),
        spec("p-ref-1", "plan", "refuted", "rv-5", Block::Plan),
        spec("p-sur-1", "plan", "unpersisted", "rv-6", Block::Plan),
    ]
}

/// The dispatchable items (selected and prepared) per mode.
const CODE_RUN: [&str; 8] = [
    "c-add-1", "c-add-2", "c-ref-1", "c-ref-2", "c-sur-1", "c-wf-1", "c-unl-1", "c-low-1",
];
const PLAN_RUN: [&str; 3] = ["p-add-1", "p-ref-1", "p-sur-1"];

/// The `(id, verdict, inclusion probability)` label records.
const LABELS: [(&str, &str, f64); 5] = [
    ("c-ref-1", "not-defect", 0.5),
    ("c-ref-2", "defect", 1.0),
    ("c-sur-1", "not-defect", 1.0),
    ("p-ref-1", "defect", 1.0),
    ("p-sur-1", "not-defect", 1.0),
];

fn block_text(spec: &Spec, repo: &Path, h1: &str, h2: &str) -> String {
    let n = spec.id;
    match spec.block {
        Block::Code => format!(
            "phase/demo-road/phase-1-{n}\n\
             RESOLVE THE CHANGE YOURSELF. Run exactly this read-only command and use what it reports:\n  \
             /old/build/rdm review source --on 'phase/demo-road/phase-1-{n}' --source '/gone/demo__worktrees/demo-road' --base '{h1}' --expected-head '{h2}' --expected-branch 'roadmap/demo-road' --project 'demo' --format json\n\
             Then `cd` into the `path` it reports and review exactly the committed range `base..head` it reports (use `git log` / `git diff` there). Review nothing outside that range, and never review uncommitted work.\n\
             READ THE DOCUMENT UNDER REVIEW YOURSELF — nothing has transcribed it for you, and for an rdm item its acceptance criteria are in its `body`:\n  \
             /old/build/rdm phase show 'phase-1-{n}' --roadmap 'demo-road' --project 'demo' --format json\n\
             The approved implementation plan this change implements is read the same way:\n  \
             /old/build/rdm plan show 'plan-{n}' --project 'demo' --format json"
        ),
        Block::PinnedPlan => format!(
            "plan/plan-{n}\n\
             VERIFY THE PINNED CHECKOUT YOURSELF. Run exactly this read-only command:\n  \
             rdm review source --on 'phase/demo-road/phase-1-{n}' --source '{}' --base '{h1}' --expected-head '{h2}' --expected-branch 'main' --no-code --project demo --format json\n\
             A non-zero exit means the pinned checkout could not be verified.\n\
             READ THE DOCUMENT UNDER REVIEW YOURSELF — nothing has transcribed it for you. This command prints its body with a line number before every line:\n  \
             rdm plan show plan-{n} --project demo --numbered\n\
             THE ITEM THIS PLAN IMPLEMENTS — read it yourself for its acceptance criteria.\n  \
             rdm phase show phase-1-{n} --roadmap demo-road --project demo --format json",
            s(repo)
        ),
        Block::Plan => format!(
            "phase/demo-road/phase-2-{n}\n\
             READ THE DOCUMENT UNDER REVIEW YOURSELF — nothing has transcribed it for you. This command prints its body with a line number before every line:\n  \
             rdm phase show phase-2-{n} --roadmap demo-road --project demo --numbered\n\
             The PARENT ROADMAP — read it yourself when you need its recorded `## Intent` section:\n  \
             rdm roadmap show demo-road --project demo --format json"
        ),
        Block::Broken => format!("plan/free-{n}\nREAD IT:\n  cat -n -- 'notes-{n}.md'"),
    }
}

fn item_json(spec: &Spec, repo: &Path, h1: &str, h2: &str) -> Value {
    let id = spec.id;
    let disposition = match spec.kind {
        "refuted" => Value::Null,
        k => json!({"status": k}),
    };
    let mut item = json!({
        "id": id,
        "project": "demo",
        "mode": spec.mode,
        "reviewId": spec.review,
        "refuter": {"model": "claude-opus-5-5", "effort": "high"},
        "dim": {"key": "correctness"},
        "target": block_text(spec, repo, h1, h2),
        "finding": {
            "id": "F-1", "severity": "concern", "confidence": spec.confidence,
            "what_fails": format!("{} fails", mark(id)), "why": "because", "recommendation": "fix it"
        },
        "verdict": {"refuted": spec.kind == "refuted", "inScope": true, "confidence": 70,
                    "rationale": format!("[RAT:refuter-{id}]")},
        "disposition": disposition,
    });
    let o = item.as_object_mut().expect("object");
    if spec.mode == "code" {
        let head = if spec.absent_head {
            "0".repeat(40)
        } else {
            h2.to_owned()
        };
        o.insert("repository".into(), json!(s(repo)));
        o.insert("base".into(), json!(h1));
        o.insert("head".into(), json!(head));
        o.insert(
            "excerpt".into(),
            json!({"path": "src/lib.rs", "startLine": 1, "endLine": 1, "text": format!("[EXC:{id}]\n")}),
        );
    } else {
        o.insert(
            "document".into(),
            json!({"ref": "plan/demo", "commit": "d0c0000000000000000000000000000000000001", "text": format!("[DOC:{id}] the body")}),
        );
        o.insert(
            "source".into(),
            if spec.block == Block::PinnedPlan {
                json!({"path": s(repo), "base": h1, "head": h2})
            } else {
                Value::Null
            },
        );
    }
    item
}

struct Fixture {
    tmp: tempfile::TempDir,
    repo: PathBuf,
    corpus: PathBuf,
    labels: PathBuf,
    rdm: PathBuf,
    plan_root: PathBuf,
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    fn out(&self) -> PathBuf {
        self.path("corpus.replay.jsonl")
    }

    fn work(&self) -> PathBuf {
        self.path("work")
    }
}

/// The fake `rdm`: every review but `rv-missing` has a `created_commit`.
fn rdm_scenario() -> Value {
    let mut shows = serde_json::Map::new();
    for i in 1..=6 {
        shows.insert(
            format!("rv-{i}"),
            json!({"id": format!("rv-{i}"), "created_commit": format!("c0de{i:036}")}),
        );
    }
    json!({
        "projects": {"demo": {"reviewShow": shows}},
        "modelResolve": {
            "none": {"step": "review-verify", "model": "opus", "effort": "high"},
            "fable": {"step": "review-verify", "model": "claude-fable-5-2", "effort": "high"}
        }
    })
}

fn standard() -> Fixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("src/lib.rs"), "one\n").expect("write");
    std::fs::write(repo.join("README"), "readme\n").expect("write");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    let h1 = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("src/lib.rs"), "two\n").expect("write");
    git(&repo, &["commit", "-q", "-am", "two"]);
    let h2 = git(&repo, &["rev-parse", "HEAD"]);
    let specs = specs();
    let code_n = specs.iter().filter(|s| s.mode == "code").count();
    let plan_n = specs.len() - code_n;
    let header = json!({"header": {
        "instrument": "rdm-measure mine-refuter-corpus", "corpus": "refuter-precision", "schemaVersion": 2,
        "window": {"from": "2026-01-02T03:04:05.000Z", "to": "2026-02-03T04:05:06.000Z", "until": null},
        "counts": {"groups": [
            {"project": "demo", "mode": "code", "items": code_n},
            {"project": "demo", "mode": "plan", "items": plan_n},
            {"project": "sample", "mode": "plan", "items": 0}
        ]}
    }});
    let mut text = header.to_string() + "\n";
    for spec in &specs {
        text.push_str(&item_json(spec, &repo, &h1, &h2).to_string());
        text.push('\n');
    }
    let corpus = tmp.path().join("corpus.jsonl");
    std::fs::write(&corpus, &text).expect("corpus");
    let mut labels = json!({"header": {
        "instrument": "rdm-measure label-refuter-corpus", "schemaVersion": 1,
        "corpus": {"sha256": sha256(&text), "schemaVersion": 2},
        "judge": {"model": "claude-judge-1", "effort": "high", "provider": "anthropic"},
        "sampling": {"fractions": {"code:refuted": 0.5, "code:survived": 1, "plan:refuted": 1, "plan:survived": 1}}
    }})
    .to_string()
        + "\n";
    for (id, verdict, p) in LABELS {
        labels.push_str(
            &json!({"id": id, "set": "label", "verdict": verdict, "inclusionProbability": p,
                    "rationale": format!("[RAT:judge-{id}]")})
            .to_string(),
        );
        labels.push('\n');
    }
    labels.push_str(
        &json!({"id": "c-add-1", "set": "calibration", "verdict": "not-defect", "inclusionProbability": 1})
            .to_string(),
    );
    labels.push('\n');
    let labels_path = tmp.path().join("corpus.labels.jsonl");
    std::fs::write(&labels_path, labels).expect("labels");
    let fakes = tmp.path().join("fakes");
    std::fs::create_dir_all(&fakes).expect("fakes");
    let rdm = fakes.join("rdm");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_rdm-devtools-fixture"), &rdm).expect("symlink");
    std::fs::write(fakes.join("rdm.scenario.json"), rdm_scenario().to_string()).expect("scenario");
    let plan_root = tmp.path().join("plan-root");
    std::fs::create_dir_all(&plan_root).expect("plan root");
    Fixture {
        tmp,
        repo,
        corpus,
        labels: labels_path,
        rdm,
        plan_root,
    }
}

/// A refuter body: `structured_output` with `refuted`, `inScope` and a
/// confidence, a rationale marker, the given usage and cost.
fn body(refuted: bool, in_scope: Option<bool>, usage: [u64; 4], cost: f64) -> String {
    json!({
        "type": "result",
        "structured_output": {"refuted": refuted, "inScope": in_scope, "confidence": 80,
                              "rationale": "[RAT:refuter-answer]"},
        "usage": {"input_tokens": usage[0], "output_tokens": usage[1],
                  "cache_read_input_tokens": usage[2], "cache_creation_input_tokens": usage[3]},
        "total_cost_usd": cost,
        "num_turns": 3, "duration_ms": 1500,
        "permission_denials": []
    })
    .to_string()
}

/// A scenario: `specific` responses first (each `(id, effort, stdout)`), then
/// per-effort defaults that keep.
fn scenario(specific: &[(&str, &str, String)], defaults: &[(&str, String)]) -> Value {
    let mut responses: Vec<Value> = specific
        .iter()
        .map(|(id, effort, out)| json!({"match": mark(id), "effort": effort, "stdout": out}))
        .collect();
    for (effort, out) in defaults {
        responses.push(json!({"effort": effort, "stdout": out}));
    }
    json!({"responses": responses, "default": {"stdout": body(false, None, [1, 1, 1, 1], 0.01)}})
}

/// Everyone keeps.
fn keep_all() -> Value {
    scenario(&[], &[])
}

/// A fake `claude` with its scenario beside it: (bin, call log, guard).
fn fake_claude(scenario: Value) -> (PathBuf, PathBuf, tempfile::TempDir) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bin = tmp.path().join("claude");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_rdm-devtools-fixture"), &bin).expect("symlink");
    let record = tmp.path().join("calls.jsonl");
    let mut scenario = scenario;
    scenario["record"] = Value::String(s(&record).to_owned());
    std::fs::write(
        tmp.path().join("claude.scenario.json"),
        scenario.to_string(),
    )
    .expect("scenario");
    (bin, record, tmp)
}

fn calls(record: &Path) -> Vec<Value> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).expect("call line"))
        .collect()
}

fn records(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .skip(1)
        .map(|l| serde_json::from_str(l).expect("record line"))
        .collect()
}

const AB: [&str; 4] = ["--arm", "claude-x:high", "--arm", "claude-x:xhigh"];

/// The flags every invocation over `fx` shares (corpus, labels, out, rdm,
/// plan root, work dir), then `extra`.
fn base_args<'a>(fx: &'a Fixture, extra: &[&'a str]) -> Vec<String> {
    let mut v: Vec<String> = [
        "replay-refuter-corpus",
        "--corpus",
        s(&fx.corpus),
        "--labels",
        s(&fx.labels),
        "--rdm-bin",
        s(&fx.rdm),
        "--rdm-root",
        s(&fx.plan_root),
        "--work-dir",
        s(&fx.work()),
    ]
    .iter()
    .map(|a| (*a).to_owned())
    .collect();
    if !extra.contains(&"--out") {
        v.push("--out".to_owned());
        v.push(s(&fx.out()).to_owned());
    }
    v.extend(extra.iter().map(|a| (*a).to_owned()));
    v
}

/// One invocation with the fake `claude` answering from `scenario`.
struct Ran {
    output: Output,
    calls: Vec<Value>,
}

fn replay(fx: &Fixture, scenario: Value, extra: &[&str]) -> Ran {
    replay_env(fx, scenario, extra, &[])
}

fn replay_env(fx: &Fixture, scenario: Value, extra: &[&str], env: &[(&str, &str)]) -> Ran {
    let (bin, record, _guard) = fake_claude(scenario);
    let mut args = base_args(fx, extra);
    args.push("--claude-bin".to_owned());
    args.push(s(&bin).to_owned());
    let home = tempfile::tempdir().expect("home");
    let mut all_env = vec![("HOME", s(home.path()))];
    all_env.extend_from_slice(env);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_with(&refs, &all_env);
    Ran {
        output,
        calls: calls(&record),
    }
}

fn arg_after<'a>(argv: &'a [Value], flag: &str) -> Option<&'a str> {
    argv.iter()
        .position(|a| a == flag)
        .and_then(|i| argv.get(i + 1))
        .and_then(Value::as_str)
}

/// Each record's id by its prompt sha (one sha per item).
fn id_by_sha(recs: &[Value]) -> BTreeMap<String, String> {
    recs.iter()
        .map(|r| {
            (
                r["promptSha256"].as_str().expect("sha").to_owned(),
                r["id"].as_str().expect("id").to_owned(),
            )
        })
        .collect()
}

fn full_run(fx: &Fixture, scenario: Value, extra: &[&str]) -> Ran {
    let mut args: Vec<&str> = AB.to_vec();
    args.extend_from_slice(&["--max-calls", "1000"]);
    args.extend_from_slice(extra);
    replay(fx, scenario, &args)
}

fn all_items() -> Vec<&'static str> {
    CODE_RUN.iter().chain(PLAN_RUN.iter()).copied().collect()
}

#[test]
fn replay_writes_every_replicate_decision_per_item_and_arm() {
    let fx = standard();
    // The fake refutes at xhigh and keeps at high.
    let sc = scenario(
        &[],
        &[
            ("xhigh", body(true, None, [1, 1, 1, 1], 0.01)),
            ("high", body(false, None, [1, 1, 1, 1], 0.01)),
        ],
    );
    let r = full_run(&fx, sc, &["--replicates", "3"]);
    ok(&r.output);
    let recs = records(&fx.out());
    let items = all_items();
    assert_eq!(recs.len(), items.len() * 6);
    for id in &items {
        for (effort, refuted) in [("high", false), ("xhigh", true)] {
            let mine: Vec<&Value> = recs
                .iter()
                .filter(|r| r["id"] == *id && r["arm"]["effort"] == effort)
                .collect();
            let reps: BTreeSet<u64> = mine
                .iter()
                .map(|r| r["replicate"].as_u64().expect("rep"))
                .collect();
            assert_eq!(reps, BTreeSet::from([1, 2, 3]), "{id} {effort}");
            for r in mine {
                assert_eq!(r["decision"]["refuted"], refuted, "{r}");
                assert_eq!(r["arm"]["model"], "claude-x");
                assert_eq!(r["arm"]["preset"], Value::Null);
            }
        }
    }
    let by_sha = id_by_sha(&recs);
    let mut per_item: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in &r.calls {
        let argv = c["argv"].as_array().expect("argv");
        assert_eq!(arg_after(argv, "--model"), Some("claude-x"));
        let id = &by_sha[c["promptSha256"].as_str().expect("sha")];
        per_item
            .entry(id.clone())
            .or_default()
            .push(arg_after(argv, "--effort").expect("effort").to_owned());
    }
    assert_eq!(per_item.len(), items.len());
    for (id, efforts) in per_item {
        assert_eq!(efforts.len(), 6, "{id}");
        assert_eq!(efforts.iter().filter(|e| *e == "high").count(), 3, "{id}");
    }
    let skipped: BTreeSet<&str> = ["c-bad-1", "c-norev-1", "c-nohead-1"].into();
    assert!(
        recs.iter()
            .all(|r| !skipped.contains(r["id"].as_str().unwrap_or(""))),
        "preparation skips are never dispatched"
    );
}

#[test]
fn refuter_calls_carry_the_isolation_flags_and_the_canonical_schema() {
    let fx = standard();
    let r = full_run(&fx, keep_all(), &[]);
    ok(&r.output);
    assert!(!r.calls.is_empty());
    for c in &r.calls {
        let argv = c["argv"].as_array().expect("argv");
        for flag in ["--safe-mode", "--no-session-persistence"] {
            assert!(argv.iter().any(|a| a == flag), "{flag}");
        }
        assert_eq!(arg_after(argv, "--tools"), Some("Bash,Read,Grep,Glob"));
        assert_eq!(arg_after(argv, "--permission-mode"), Some("dontAsk"));
        assert!(
            !argv.iter().any(|a| a
                .as_str()
                .is_some_and(|a| a.contains("Edit") || a.contains("Write"))),
            "no write tool"
        );
        let schema: Value =
            serde_json::from_str(arg_after(argv, "--json-schema").expect("schema")).expect("json");
        assert_eq!(schema["required"], json!(["refuted", "confidence"]));
    }
}

#[test]
fn arm_flags_need_exactly_two_distinct_legal_profiles_and_three_replicates() {
    let fx = standard();
    for (bad, needle) in [
        (vec!["--arm", "claude-x:high"], "exactly twice"),
        (
            vec![
                "--arm",
                "opus:high",
                "--arm",
                "opus:low",
                "--arm",
                "opus:max",
            ],
            "exactly twice",
        ),
        (
            vec!["--arm", "opus:high", "--arm", "opus:high"],
            "same profile",
        ),
        (vec!["--arm", "opus:high", "--arm", "opus:ultra"], "effort"),
        (vec!["--arm", "gpt-x:high", "--arm", "opus:high"], "model"),
        (
            vec![
                "--arm",
                "opus:high",
                "--arm",
                "opus:max",
                "--replicates",
                "2",
            ],
            "at least 3",
        ),
    ] {
        let mut args = bad.clone();
        args.extend_from_slice(&["--max-calls", "5"]);
        let r = replay(&fx, keep_all(), &args);
        let err = fails(&r.output);
        assert!(err.contains(needle), "{bad:?}: {err}");
        assert!(r.calls.is_empty(), "{bad:?} dispatched");
    }
}

#[test]
fn preset_arm_resolves_through_rdm_model_resolve() {
    let fx = standard();
    let r = replay(
        &fx,
        keep_all(),
        &[
            "--arm",
            "preset:none",
            "--arm",
            "preset:fable",
            "--max-calls",
            "1000",
        ],
    );
    ok(&r.output);
    let recs = records(&fx.out());
    let arms: BTreeSet<String> = recs.iter().map(|r| r["arm"].to_string()).collect();
    assert_eq!(
        arms,
        BTreeSet::from([
            json!({"model": "opus", "effort": "high", "preset": "none"}).to_string(),
            json!({"model": "claude-fable-5-2", "effort": "high", "preset": "fable"}).to_string(),
        ])
    );
    let models: BTreeSet<&str> = r
        .calls
        .iter()
        .filter_map(|c| arg_after(c["argv"].as_array().expect("argv"), "--model"))
        .collect();
    assert_eq!(models, BTreeSet::from(["opus", "claude-fable-5-2"]));
    let missing = replay(
        &fx,
        keep_all(),
        &[
            "--arm",
            "preset:nope",
            "--arm",
            "opus:high",
            "--max-calls",
            "5",
        ],
    );
    assert!(fails(&missing.output).contains("preset nope"));
}

#[test]
fn a_real_run_requires_max_calls() {
    let fx = standard();
    let r = replay(&fx, keep_all(), &AB);
    let err = fails(&r.output);
    assert!(
        err.contains("--max-calls") && err.contains("--dry-run"),
        "{err}"
    );
    assert!(r.calls.is_empty());
    assert!(!fx.out().exists(), "nothing written");
}

#[test]
fn max_calls_caps_one_invocation_and_a_rerun_continues() {
    let fx = standard();
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--max-calls", "10"]);
    let first = replay(&fx, keep_all(), &args);
    ok(&first.output);
    assert_eq!(first.calls.len(), 10);
    assert_eq!(records(&fx.out()).len(), 10);
    let second = full_run(&fx, keep_all(), &[]);
    ok(&second.output);
    let total = all_items().len() * 6;
    assert_eq!(
        second.calls.len(),
        total - 10,
        "only the rest is dispatched"
    );
    let recs = records(&fx.out());
    assert_eq!(recs.len(), total);
    let keys: BTreeSet<String> = recs
        .iter()
        .map(|r| format!("{} {} {}", r["id"], r["arm"]["effort"], r["replicate"]))
        .collect();
    assert_eq!(keys.len(), total, "no call was made twice");
    // The first chunk is whole reviews' worth of interleaved A/B calls.
    let firsts: Vec<(String, String)> = recs[..10]
        .iter()
        .map(|r| {
            (
                r["arm"]["effort"].as_str().unwrap_or("").to_owned(),
                r["id"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect();
    let a = firsts.iter().filter(|(e, _)| e == "high").count();
    assert_eq!(a, 5, "both arms balanced in a prefix: {firsts:?}");
}

#[test]
fn dry_run_prints_planned_calls_and_dispatches_nothing() {
    let fx = standard();
    let mut args = AB.to_vec();
    args.push("--dry-run");
    let dry = replay(&fx, keep_all(), &args);
    let text = ok(&dry.output);
    assert!(dry.calls.is_empty(), "nothing dispatched");
    assert!(!fx.out().exists(), "no replay file");
    assert!(!fx.work().join("checkouts").exists(), "nothing cloned");
    let total = all_items().len() * 6;
    assert!(
        text.contains(&format!("planned {total}, done 0, pending {total}")),
        "{text}"
    );
    assert!(
        text.contains("code:addressed: population 6, fraction 1, selected 6, skipped 3 (checkout-unavailable 1, context-unrecoverable 1, review-commit-unavailable 1), planned 18"),
        "{text}"
    );
    assert!(text.contains("unmeasured"), "{text}");
    let real = full_run(&fx, keep_all(), &[]);
    let err = stderr(&real.output);
    assert!(
        err.contains(&format!("calls made {total}, failed 0")),
        "{err}"
    );
    assert_eq!(
        real.calls.len(),
        total,
        "the dry run's count is the real run's"
    );
    let again = replay(&fx, keep_all(), &args);
    let text = ok(&again.output);
    assert!(
        text.contains(&format!("planned {total}, done {total}, pending 0")),
        "{text}"
    );
    assert!(text.contains("code arm A claude-x:high: pending 0 call(s), projected 0 tokens (mean 4 per call over 24 measured call(s))"), "{text}");
}

#[test]
fn code_calls_run_in_a_clone_and_plan_calls_in_their_pinned_context() {
    let fx = standard();
    let state = || {
        (
            git(&fx.repo, &["status", "--porcelain"]),
            git(&fx.repo, &["worktree", "list", "--porcelain"]),
            git(&fx.repo, &["rev-parse", "HEAD"]),
            git(&fx.repo, &["for-each-ref"]),
            std::fs::read(fx.repo.join(".git/index")).unwrap_or_default(),
        )
    };
    let before = state();
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--max-calls", "1000", "--concurrency", "3"]);
    let r = replay_env(&fx, keep_all(), &args, &[("RDM_PROJECT", "should-vanish")]);
    ok(&r.output);
    let recs = records(&fx.out());
    let by_sha = id_by_sha(&recs);
    let work = std::fs::canonicalize(fx.work()).expect("work dir");
    let checkouts = work.join("checkouts");
    let mut cwd_of: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for c in &r.calls {
        let sha = c["promptSha256"].as_str().expect("sha");
        let id = by_sha
            .get(sha)
            .unwrap_or_else(|| panic!("a call whose prompt matches no record: {c}"));
        cwd_of
            .entry(id.clone())
            .or_default()
            .insert(c["cwd"].as_str().expect("cwd").to_owned());
        assert_eq!(c["env"]["RDM_ROOT"], json!(s(&fx.plan_root)));
        assert_eq!(c["env"]["RDM_PROJECT"], Value::Null, "RDM_PROJECT removed");
    }
    let one = |id: &str| {
        let set = &cwd_of[id];
        assert_eq!(set.len(), 1, "{id}: {set:?}");
        set.iter().next().cloned().unwrap_or_default()
    };
    for id in CODE_RUN.iter().chain(["p-add-1"].iter()) {
        assert!(
            one(id).starts_with(s(&checkouts)),
            "{id} runs in a clone: {}",
            one(id)
        );
    }
    assert!(
        CODE_RUN.iter().all(|id| one(id) == one("c-add-1")) && one("p-add-1") == one("c-add-1"),
        "items sharing a head share one clone"
    );
    for id in ["p-ref-1", "p-sur-1"] {
        assert_eq!(one(id), s(&work.join("empty")), "{id}");
    }
    let context = |id: &str| {
        recs.iter()
            .find(|r| r["id"] == id)
            .map(|r| r["context"].clone())
            .unwrap_or_default()
    };
    assert_eq!(context("c-add-1"), "checkout");
    assert_eq!(context("p-add-1"), "document+checkout");
    assert_eq!(context("p-ref-1"), "document");
    let left: Vec<_> = std::fs::read_dir(&checkouts)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "every clone is removed: {left:?}");
    assert_eq!(state(), before, "the source repository is untouched");
    // The source reports name the clone and the range.
    let reports: Vec<Value> = std::fs::read_dir(work.join("sources"))
        .expect("sources")
        .flatten()
        .map(|e| {
            serde_json::from_str(&std::fs::read_to_string(e.path()).expect("read")).expect("json")
        })
        .collect();
    // One per (repository, head, base, item): eight code items and the
    // pinned plan item each name their own item.
    assert_eq!(reports.len(), 9, "one per (repository, head, base, item)");
    for rep in &reports {
        assert_eq!(rep["changedFiles"], json!(["src/lib.rs"]));
        assert!(
            rep["path"]
                .as_str()
                .is_some_and(|p| p.starts_with(s(&checkouts)))
        );
        assert!(rep["diffText"].as_str().is_some_and(|d| d.contains("+two")));
    }
}

#[test]
fn failed_calls_are_recorded_missing_and_a_rerun_redispatches_only_them() {
    let fx = standard();
    let bad = vec![
        ("c-add-1", "high", String::new()),
        ("c-add-2", "high", "Rate limit reached.".to_owned()),
        (
            "c-ref-1",
            "high",
            json!({"structured_output": {"confidence": 80}}).to_string(),
        ),
        (
            "c-ref-2",
            "high",
            json!({"structured_output": {"refuted": true}}).to_string(),
        ),
    ];
    let mut sc = scenario(&bad, &[]);
    // c-add-1 at high exits 1.
    sc["responses"][0] =
        json!({"match": mark("c-add-1"), "effort": "high", "stderr": "boom", "exit": 1});
    let first = full_run(&fx, sc, &["--max-consecutive-failures", "100"]);
    ok(&first.output);
    let recs = records(&fx.out());
    let failed: Vec<&Value> = recs.iter().filter(|r| r["decision"].is_null()).collect();
    assert_eq!(failed.len(), 12, "four item-arms, three replicates each");
    for r in &failed {
        assert!(r["error"].as_str().is_some_and(|e| !e.is_empty()), "{r}");
        assert_eq!(r["arm"]["effort"], "high");
    }
    let errs: BTreeMap<&str, &str> = failed
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap_or(""),
                r["error"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert!(errs["c-add-1"].contains("exited 1"), "{errs:?}");
    assert!(errs["c-add-2"].contains("non-JSON"), "{errs:?}");
    assert!(errs["c-ref-1"].contains("refuted"), "{errs:?}");
    assert!(errs["c-ref-2"].contains("confidence"), "{errs:?}");
    let second = full_run(&fx, keep_all(), &[]);
    ok(&second.output);
    assert_eq!(
        second.calls.len(),
        12,
        "only the failed calls are re-dispatched"
    );
    let by_sha = id_by_sha(&recs);
    let ids: BTreeSet<&str> = second
        .calls
        .iter()
        .map(|c| by_sha[c["promptSha256"].as_str().expect("sha")].as_str())
        .collect();
    assert_eq!(
        ids,
        BTreeSet::from(["c-add-1", "c-add-2", "c-ref-1", "c-ref-2"])
    );
    let mut args = AB.to_vec();
    args.push("--dry-run");
    let text = ok(&replay(&fx, keep_all(), &args).output);
    assert!(text.contains("pending 0, superseded 0"), "{text}");
}

#[test]
fn consecutive_failures_stop_the_run_and_resume_continues() {
    let fx = standard();
    let failing = json!({"default": {"stderr": "usage limit reached", "exit": 1}});
    let first = full_run(
        &fx,
        failing,
        &["--max-consecutive-failures", "3", "--concurrency", "1"],
    );
    assert_eq!(
        first.output.status.code(),
        Some(3),
        "{}",
        stderr(&first.output)
    );
    let err = stderr(&first.output);
    assert!(
        err.contains("stopped after 3 consecutive failures")
            && err.contains("re-run the same command to resume"),
        "{err}"
    );
    assert!(
        err.contains("usage limit reached"),
        "names the last error: {err}"
    );
    assert_eq!(records(&fx.out()).len(), 3);
    assert_eq!(first.calls.len(), 3);
    let left: Vec<_> = std::fs::read_dir(fx.work().join("checkouts"))
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "a stopped run leaves no clone");
    let second = full_run(&fx, keep_all(), &[]);
    ok(&second.output);
    let total = all_items().len() * 6;
    assert_eq!(second.calls.len(), total);
    assert_eq!(
        records(&fx.out())
            .iter()
            .filter(|r| r["decision"].is_object())
            .count(),
        total
    );
}

#[test]
fn a_replay_file_for_another_corpus_is_refused() {
    let fx = standard();
    let other = "f".repeat(64);
    std::fs::write(
        fx.out(),
        json!({"header": {"instrument": "rdm-measure replay-refuter-corpus", "schemaVersion": 1,
                          "corpus": {"sha256": other, "schemaVersion": 2}}})
        .to_string()
            + "\n",
    )
    .expect("write");
    let r = full_run(&fx, keep_all(), &[]);
    let err = fails(&r.output);
    let ours = sha256(&std::fs::read_to_string(&fx.corpus).expect("corpus"));
    assert!(err.contains(&other) && err.contains(&ours), "{err}");
    assert!(r.calls.is_empty());
}

#[test]
fn changed_prompt_supersedes_old_records() {
    let fx = standard();
    ok(&full_run(&fx, keep_all(), &[]).output);
    let total = all_items().len() * 6;
    // Another rdm build changes every pinned command, so every prompt.
    let other_dir = fx.path("other-build");
    std::fs::create_dir_all(&other_dir).expect("dir");
    let other_rdm = other_dir.join("rdm");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_rdm-devtools-fixture"), &other_rdm)
        .expect("symlink");
    std::fs::write(
        other_dir.join("rdm.scenario.json"),
        rdm_scenario().to_string(),
    )
    .expect("scenario");
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--dry-run", "--rdm-bin", s(&other_rdm)]);
    let text = ok(&replay(&fx, keep_all(), &args).output);
    assert!(
        text.contains(&format!(
            "planned {total}, done 0, pending {total}, superseded {total}"
        )),
        "{text}"
    );
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--max-calls", "1000", "--rdm-bin", s(&other_rdm)]);
    let r = replay(&fx, keep_all(), &args);
    ok(&r.output);
    assert_eq!(r.calls.len(), total, "superseded calls are re-dispatched");
    assert_eq!(records(&fx.out()).len(), 2 * total, "the old records stay");
}

#[test]
fn calls_are_shared_across_comparisons_by_profile() {
    let fx = standard();
    ok(&full_run(&fx, keep_all(), &[]).output);
    let r = replay(
        &fx,
        keep_all(),
        &[
            "--arm",
            "claude-x:high",
            "--arm",
            "claude-x:max",
            "--max-calls",
            "1000",
        ],
    );
    ok(&r.output);
    assert_eq!(r.calls.len(), all_items().len() * 3);
    for c in &r.calls {
        assert_eq!(
            arg_after(c["argv"].as_array().expect("argv"), "--effort"),
            Some("max"),
            "only the new profile's calls"
        );
    }
}

#[test]
fn missing_claude_is_fatal_and_names_the_fix() {
    let fx = standard();
    let mut args = base_args(&fx, &AB);
    args.extend(
        ["--max-calls", "5", "--claude-bin", "/nonexistent/claude"]
            .iter()
            .map(|a| (*a).to_owned()),
    );
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let home = tempfile::tempdir().expect("home");
    let out = run_with(&refs, &[("HOME", s(home.path()))]);
    let err = fails(&out);
    assert!(
        err.contains("`claude` binary was not found") && err.contains("--claude-bin"),
        "{err}"
    );
}

#[test]
fn each_replicate_records_its_token_classes() {
    let fx = standard();
    let items = all_items();
    let mut specific = Vec::new();
    let mut usage_of: BTreeMap<(String, String), [u64; 4]> = BTreeMap::new();
    for (i, id) in items.iter().enumerate() {
        for (j, effort) in ["high", "xhigh"].iter().enumerate() {
            let k = (i * 2 + j) as u64;
            let u = [100 + k, 200 + k, 300 + k, 400 + k];
            usage_of.insert(((*id).to_owned(), (*effort).to_owned()), u);
            #[allow(clippy::cast_precision_loss)]
            specific.push((*id, *effort, body(false, None, u, 0.5 + k as f64)));
        }
    }
    let r = full_run(&fx, scenario(&specific, &[]), &[]);
    ok(&r.output);
    for rec in records(&fx.out()) {
        let key = (
            rec["id"].as_str().expect("id").to_owned(),
            rec["arm"]["effort"].as_str().expect("effort").to_owned(),
        );
        let u = usage_of[&key];
        assert_eq!(
            rec["tokens"],
            json!({"input": u[0], "output": u[1], "cacheRead": u[2], "cacheWrite": u[3]}),
            "{key:?}"
        );
        assert_eq!(rec["costUsd"], json!(0.5 + (u[0] - 100) as f64));
        assert_eq!(rec["numTurns"], 3);
        assert_eq!(rec["durationMs"], 1500);
        assert_eq!(rec["permissionDenials"], 0);
        // `2026-07-01T14:30:05.120Z`: always to the millisecond.
        assert!(
            rec["at"]
                .as_str()
                .is_some_and(|a| a.len() == 24 && a.ends_with('Z')),
            "{key:?}: {}",
            rec["at"]
        );
    }
}

// ---------------------------------------------------------------- the report

/// The report scenario. Arm A is `high`, B is `xhigh`; tokens are
/// 1000/10/100/0 at A and 3000/10/100/0 at B for every item.
///
/// Code headline: c-add-1 (d, w1) keep/keep, c-add-2 (d, w1) keep/refute,
/// c-ref-2 (d, w1) refute/refute, c-low-1 (d, w1, below floor) keep/keep,
/// c-ref-1 (nd, w2) keep/refute, c-sur-1 (nd, w1) refute/keep; B says
/// `inScope: false` on c-add-2. Plan headline: p-add-1 (d) keep/keep,
/// p-ref-1 (d) refute/keep, p-sur-1 (nd) keep/keep.
fn report_scenario() -> Value {
    let a = |refuted: bool| body(refuted, None, [1000, 10, 100, 0], 0.1);
    let b =
        |refuted: bool, in_scope: Option<bool>| body(refuted, in_scope, [3000, 10, 100, 0], 0.3);
    scenario(
        &[
            ("c-add-2", "xhigh", b(true, Some(false))),
            ("c-ref-2", "high", a(true)),
            ("c-ref-2", "xhigh", b(true, None)),
            ("c-ref-1", "xhigh", b(true, None)),
            ("c-sur-1", "high", a(true)),
            ("p-ref-1", "high", a(true)),
        ],
        &[("high", a(false)), ("xhigh", b(false, None))],
    )
}

/// Runs the report scenario, then adds one flip: a later decided record for
/// c-add-1's third replicate at A that refutes (2 keep, 1 refute: still a
/// keep, not unanimous).
fn report_fixture() -> Fixture {
    let fx = standard();
    ok(&full_run(&fx, report_scenario(), &[]).output);
    let recs = records(&fx.out());
    let mut flip = recs
        .iter()
        .find(|r| r["id"] == "c-add-1" && r["arm"]["effort"] == "high" && r["replicate"] == 3)
        .cloned()
        .expect("record");
    flip["decision"]["refuted"] = json!(true);
    let mut text = std::fs::read_to_string(fx.out()).expect("replay");
    text.push_str(&flip.to_string());
    text.push('\n');
    std::fs::write(fx.out(), text).expect("append");
    fx
}

fn report(fx: &Fixture, format: &str) -> String {
    report_with(fx, format, &[])
}

fn report_with(fx: &Fixture, format: &str, extra: &[&str]) -> String {
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--report", "--format", format, "--bootstrap", "300"]);
    args.extend_from_slice(extra);
    let r = replay(fx, keep_all(), &args);
    assert!(r.calls.is_empty(), "a report dispatches nothing");
    ok(&r.output)
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn close(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < 1e-9)
}

/// `{value, ci95, resamples}` with `lo ≤ value ≤ hi`.
fn assert_estimate(e: &Value, want: f64, what: &str) {
    assert!(close(&e["value"], want), "{what}: {e}");
    let (lo, hi) = (num(&e["ci95"][0]), num(&e["ci95"][1]));
    let v = num(&e["value"]);
    assert!(lo <= v + 1e-9 && v <= hi + 1e-9, "{what}: {e}");
    assert!(num(&e["resamples"]) > 0.0, "{what}: {e}");
}

fn pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

#[test]
fn report_gives_error_inscope_and_flip_rates_per_mode_and_arm_with_intervals() {
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    let code = &j["score"]["modes"]["code"]["headline"];
    assert_estimate(&code["falseKeep"]["A"], 2.0 / 3.0, "FK A");
    assert_estimate(&code["falseKeep"]["B"], 1.0 / 3.0, "FK B");
    assert_estimate(&code["falseDrop"]["A"], 1.0 / 4.0, "FD A");
    assert_estimate(&code["falseDrop"]["B"], 2.0 / 4.0, "FD B");
    assert_estimate(&code["inScopeFalse"]["A"], 0.0, "IS A");
    assert_estimate(&code["inScopeFalse"]["B"], 1.0 / 7.0, "IS B");
    assert_estimate(&code["flip"]["A"], 1.0 / 7.0, "flip A");
    assert_estimate(&code["flip"]["B"], 0.0, "flip B");
    assert_eq!(
        code["denominators"]["falseKeep"],
        json!({"n": 2, "weighted": 3})
    );
    assert_eq!(
        code["denominators"]["falseDrop"],
        json!({"n": 4, "weighted": 4})
    );
    assert_eq!(
        code["denominators"]["inScopeFalse"],
        json!({"n": 6, "weighted": 7})
    );
    let plan = &j["score"]["modes"]["plan"]["headline"];
    assert_estimate(&plan["falseDrop"]["A"], 0.5, "plan FD A");
    assert_estimate(&plan["falseDrop"]["B"], 0.0, "plan FD B");
    assert_estimate(&plan["falseKeep"]["A"], 1.0, "plan FK A");
    let md = report(&fx, "markdown");
    let row_a = md
        .lines()
        .find(|l| l.starts_with("| code | A | ") && l.contains("resamples"))
        .expect("code A row");
    for want in [pct(2.0 / 3.0), pct(0.25), pct(0.0), pct(1.0 / 7.0)] {
        assert!(row_a.contains(&want), "{want} in {row_a}");
    }
    assert!(
        md.contains("near zero by construction"),
        "plan inScope note"
    );
}

#[test]
fn report_gives_discordant_pairs_and_exact_mcnemar_per_mode() {
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    let d = &j["score"]["modes"]["code"]["headline"]["discordant"];
    assert_eq!(d["all"]["b"], 1);
    assert_eq!(d["all"]["c"], 2);
    assert!(close(&d["all"]["p"], 1.0));
    assert_eq!(
        (d["defects"]["b"].clone(), d["defects"]["c"].clone()),
        (json!(0), json!(1))
    );
    assert_eq!(
        (d["notDefects"]["b"].clone(), d["notDefects"]["c"].clone()),
        (json!(1), json!(1))
    );
    let p = &j["score"]["modes"]["plan"]["headline"]["discordant"]["all"];
    assert_eq!((p["b"].clone(), p["c"].clone()), (json!(1), json!(0)));
    assert!(close(&p["p"], 1.0));
}

#[test]
fn report_gives_paired_rate_differences_with_intervals() {
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    let code = &j["score"]["modes"]["code"]["headline"];
    assert_estimate(&code["deltaFalseKeep"], 1.0 / 3.0 - 2.0 / 3.0, "ΔFK code");
    assert_estimate(&code["deltaFalseDrop"], 0.25, "ΔFD code");
    let plan = &j["score"]["modes"]["plan"]["headline"];
    assert_estimate(&plan["deltaFalseDrop"], -0.5, "ΔFD plan");
    assert_estimate(&plan["deltaFalseKeep"], 0.0, "ΔFK plan");
    let md = report(&fx, "markdown");
    assert!(md.contains("+25.0 pts"), "{md}");
}

#[test]
fn report_gives_mean_tokens_per_item_and_paired_difference() {
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    for m in ["code", "plan"] {
        let t = &j["score"]["modes"][m]["tokens"];
        assert_estimate(&t["meanPerItem"]["A"], 1110.0, "tokens A");
        assert_estimate(&t["meanPerItem"]["B"], 3110.0, "tokens B");
        assert_estimate(&t["deltaPerItem"], 2000.0, "Δtok");
        assert!(close(&t["meanPerItemByClass"]["A"]["input"], 1000.0));
        assert!(close(&t["meanPerItemByClass"]["B"]["cacheRead"], 100.0));
    }
    let calls = &j["score"]["modes"]["code"]["calls"];
    // 8 code items x 3 replicates, plus the appended flip record at A.
    assert_eq!(calls["A"]["done"], 25);
    assert_eq!(calls["B"]["done"], 24);
    assert!(close(&calls["B"]["tokens"], 24.0 * 3110.0));
    let md = report(&fx, "markdown");
    assert!(md.contains("paired Δtok per item (B − A) 2,000"), "{md}");
}

#[test]
fn report_gives_rate_change_per_million_tokens_per_mode() {
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    let pm = &j["score"]["modes"]["code"]["perMillionTokens"];
    assert_eq!(
        pm["unit"],
        "percentage points per 1M additional tokens per item"
    );
    // 100 x 0.25 / (2000 / 1e6) = 12,500 points per 1M.
    assert_estimate(&pm["deltaFalseDrop"], 12_500.0, "ΔFD per 1M");
    assert_estimate(
        &pm["deltaFalseKeep"],
        100.0 * (-1.0 / 3.0) / 0.002,
        "ΔFK per 1M",
    );
    assert_eq!(pm["informative"], true, "Δtok is 2000 on every resample");
    assert!(j["score"]["modes"]["plan"]["perMillionTokens"]["deltaFalseDrop"]["value"].is_number());
    let md = report(&fx, "markdown");
    let section = md.split("## Per million tokens").nth(1).expect("section");
    let code_row = section
        .lines()
        .find(|l| l.starts_with("| code | "))
        .expect("code row");
    assert!(code_row.contains("| +12500.0 ["), "{code_row}");
    assert!(section.contains("| plan | "), "{section}");
}

#[test]
fn report_header_names_window_projects_counts_arms_reviews_and_denominators() {
    let fx = report_fixture();
    let md = report(&fx, "markdown");
    for want in [
        "2026-01-02T03:04:05.000Z",
        "2026-02-03T04:05:06.000Z",
        "Project `demo`: code 11, plan 3.",
        "Project `sample`: code 0, plan 0.",
        "items: code 11, plan 3",
        "Arm A (baseline): `claude-x` at effort `high`. Arm B: `claude-x` at effort `xhigh`.",
        "judge `claude-judge-1` at effort `high`",
        "- code: false-keep n = 2, weighted 3.0; false-drop n = 4, weighted 4.0; `inScope: false` and tokens n = 6, weighted 7.0; flip A n = 6, weighted 7.0; flip B n = 6, weighted 7.0.",
        "- plan: false-keep n = 1, weighted 1.0; false-drop n = 2, weighted 2.0;",
    ] {
        assert!(md.contains(want), "missing {want:?}:\n{md}");
    }
    // Per-mode reviews: code scored items span rv-1..rv-4, plan rv-5 and rv-6.
    let row = |m: &str| {
        md.lines()
            .find(|l| l.starts_with(&format!("| {m} | ")) && l.matches('|').count() == 11)
            .unwrap_or_else(|| panic!("no {m} header row"))
            .to_owned()
    };
    assert!(row("code").ends_with("| 4 |"), "{}", row("code"));
    assert!(row("plan").ends_with("| 2 |"), "{}", row("plan"));
    assert!(
        row("code").contains("| 1 / 1 / 1 |"),
        "skips by reason: {}",
        row("code")
    );
    for m in MARKERS {
        assert!(!md.contains(m), "no corpus text: {m}");
    }
    for spec in specs() {
        assert!(!md.contains(spec.id), "no item id: {}", spec.id);
        assert!(!md.contains(spec.review), "no review id: {}", spec.review);
    }
    let json = report(&fx, "json");
    for m in MARKERS {
        assert!(!json.contains(m), "no corpus text in the JSON: {m}");
    }
}

#[test]
fn report_states_power_before_any_rate() {
    let fx = report_fixture();
    let md = report(&fx, "markdown");
    let power = md.find("## Power").expect("power");
    let rates = md.find("## Error rates").expect("rates");
    assert!(power < rates, "power precedes the rates");
    assert!(md[power..rates].contains("could-not-tell, not as no difference"));
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    for m in ["code", "plan"] {
        for rate in ["falseKeep", "falseDrop"] {
            let p = &j["score"]["modes"][m]["headline"]["power"][rate];
            let want = p["discordance"]
                .as_f64()
                .and_then(|d| mdd_paired(num(&p["nEff"]), d));
            match want {
                Some(w) => assert!(close(&p["mdd"], w), "{m} {rate}: {p}"),
                None => assert!(p["mdd"].is_null(), "{m} {rate}: {p}"),
            }
        }
    }
    // Code FD: 4 equal-weight defects, one discordant: estimable.
    let fd = &j["score"]["modes"]["code"]["headline"]["power"]["falseDrop"];
    assert!(
        close(&fd["nEff"], 4.0) && close(&fd["discordance"], 0.25),
        "{fd}"
    );
    assert!(fd["mdd"].is_number(), "{fd}");
    let fd_row = md[power..rates]
        .lines()
        .find(|l| l.starts_with("| code | false-drop |"))
        .expect("row");
    let mdd = num(&fd["mdd"]);
    assert!(
        fd_row.contains(&format!("{:.1} pts", mdd * 100.0)),
        "{fd_row}"
    );
    // Plan FK: one item, no discordance.
    let pk = &j["score"]["modes"]["plan"]["headline"]["power"]["falseKeep"];
    assert!(pk["mdd"].is_null());
    assert!(md.contains("not estimable (no discordance observed)"));
}

#[test]
fn report_is_reproducible_and_breaks_down_floor_and_side_strata() {
    let fx = report_fixture();
    let a = report(&fx, "json");
    assert_eq!(a, report(&fx, "json"), "same seed, same report");
    let j: Value = serde_json::from_str(&a).expect("json");
    let above = &j["score"]["modes"]["code"]["atOrAboveFloor"];
    // c-low-1 is below the floor: three defects remain.
    assert_eq!(
        above["denominators"]["falseDrop"],
        json!({"n": 3, "weighted": 3})
    );
    assert!(close(&above["falseDrop"]["A"]["value"], 1.0 / 3.0));
    let side = j["score"]["modes"]["code"]["side"]
        .as_array()
        .expect("side");
    let n_of = |name: &str| {
        side.iter()
            .find(|x| x["stratum"] == name)
            .map(|x| x["n"].clone())
            .unwrap_or_default()
    };
    assert_eq!(n_of("wont-fix"), 1);
    assert_eq!(n_of("refuted-unlabelled"), 1);
    assert_eq!(n_of("survived-unlabelled"), 0);
    assert_eq!(j["header"]["selection"]["code"]["selected"], 11);
    assert_eq!(
        j["header"]["selection"]["code"]["skips"],
        json!({"context-unrecoverable": 1, "review-commit-unavailable": 1, "checkout-unavailable": 1})
    );
    assert!(j["header"]["replayDates"]["from"].is_string());
}

// ---------------------------------------------------------------- the item cap

/// Each dispatchable item's review.
fn review_of(id: &str) -> &'static str {
    specs()
        .into_iter()
        .find(|s| s.id == id)
        .map(|s| s.review)
        .unwrap_or_else(|| panic!("no spec {id}"))
}

/// The reviews of `recs` in first-appearance order, each with its distinct
/// item ids.
fn reviews_in_order(recs: &[Value]) -> Vec<(String, BTreeSet<String>)> {
    let mut out: Vec<(String, BTreeSet<String>)> = Vec::new();
    for r in recs {
        let review = r["reviewId"].as_str().expect("review").to_owned();
        let id = r["id"].as_str().expect("id").to_owned();
        match out.iter_mut().find(|(rv, _)| *rv == review) {
            Some((_, ids)) => {
                ids.insert(id);
            }
            None => out.push((review, BTreeSet::from([id]))),
        }
    }
    out
}

/// The run items of `review`.
fn run_items_of(review: &str) -> BTreeSet<String> {
    all_items()
        .into_iter()
        .filter(|id| review_of(id) == review)
        .map(str::to_owned)
        .collect()
}

#[test]
fn max_items_caps_the_sample_at_whole_reviews_in_replay_order() {
    // The uncapped run order, from another fixture (the order depends only on
    // the seed and the review ids).
    let whole = standard();
    ok(&full_run(&whole, keep_all(), &["--concurrency", "1"]).output);
    let full_order: Vec<String> = reviews_in_order(&records(&whole.out()))
        .into_iter()
        .map(|(r, _)| r)
        .collect();
    let fx = standard();
    let r = full_run(&fx, keep_all(), &["--max-items", "3", "--concurrency", "1"]);
    ok(&r.output);
    let recs = records(&fx.out());
    let reviews = reviews_in_order(&recs);
    let names: Vec<String> = reviews.iter().map(|(r, _)| r.clone()).collect();
    assert_eq!(
        names,
        full_order[..names.len()],
        "a prefix of the replay order"
    );
    for (review, ids) in &reviews {
        assert_eq!(*ids, run_items_of(review), "{review} is whole");
    }
    let sizes: Vec<usize> = reviews.iter().map(|(_, ids)| ids.len()).collect();
    let total: usize = sizes.iter().sum();
    assert!(total >= 3, "{sizes:?}");
    assert!(total - sizes[sizes.len() - 1] < 3, "{sizes:?}");
    assert!(total < all_items().len(), "the cap dropped something");
    assert_eq!(r.calls.len(), 6 * total);
    assert_eq!(recs.len(), 6 * total);
}

#[test]
fn raising_max_items_extends_the_sample_and_reuses_every_call() {
    let fx = standard();
    let first = full_run(&fx, keep_all(), &["--max-items", "3"]);
    ok(&first.output);
    let n1 = first.calls.len();
    assert!(n1 > 0);
    let second = full_run(&fx, keep_all(), &["--max-items", "100"]);
    ok(&second.output);
    let total = all_items().len() * 6;
    assert_eq!(
        second.calls.len(),
        total - n1,
        "only the new reviews' calls"
    );
    let err = stderr(&second.output);
    assert!(err.contains(&format!("reused {n1},")), "{err}");
    let recs = records(&fx.out());
    let keys: BTreeSet<String> = recs
        .iter()
        .map(|r| format!("{} {} {}", r["id"], r["arm"]["effort"], r["replicate"]))
        .collect();
    assert_eq!(keys.len(), recs.len(), "no duplicate key");
    assert_eq!(recs.len(), total);
}

/// Items in a fixture's capped sample, from a full capped run of another
/// fixture (the sample depends only on the seed and ids).
fn capped_sample(max_items: &str) -> BTreeSet<String> {
    let fx = standard();
    ok(&full_run(&fx, keep_all(), &["--max-items", max_items]).output);
    records(&fx.out())
        .iter()
        .map(|r| r["id"].as_str().expect("id").to_owned())
        .collect()
}

/// The headline items (truth known: addressed or labelled).
fn headline(id: &str) -> bool {
    !matches!(id, "c-wf-1" | "c-unl-1")
}

#[test]
fn report_names_the_item_cap_and_calls_completed_of_planned() {
    let sample = capped_sample("3");
    let fx = standard();
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--max-items", "3", "--max-calls", "7"]);
    ok(&replay(&fx, keep_all(), &args).output);
    let recs = records(&fx.out());
    assert_eq!(recs.len(), 7);
    let j: Value =
        serde_json::from_str(&report_with(&fx, "json", &["--max-items", "3"])).expect("json");
    let cap = &j["header"]["itemCap"];
    assert_eq!(cap["maxItems"], 3);
    assert_eq!(num(&cap["items"]) as usize, sample.len());
    assert!(num(&cap["items"]) >= 3.0, "{cap}");
    assert_eq!(cap["reviewsAvailable"], 6);
    let reviews: BTreeSet<&str> = sample.iter().map(|id| review_of(id)).collect();
    assert_eq!(num(&cap["reviews"]) as usize, reviews.len());
    let sel = &j["header"]["selection"];
    let done: f64 = ["code", "plan"]
        .iter()
        .map(|m| num(&sel[m]["doneCalls"]))
        .sum();
    let planned: f64 = ["code", "plan"]
        .iter()
        .map(|m| num(&sel[m]["plannedCalls"]))
        .sum();
    assert!(close(&json!(done), 7.0), "{sel}");
    assert_eq!(planned as usize, 6 * sample.len());
    let sampled: f64 = ["code", "plan"]
        .iter()
        .map(|m| num(&sel[m]["sample"]))
        .sum();
    assert_eq!(sampled as usize, sample.len());
    // Incomplete: sample headline items short of a majority in either arm.
    let decided = |id: &str, effort: &str| {
        recs.iter()
            .filter(|r| r["id"] == id && r["arm"]["effort"] == effort && r["decision"].is_object())
            .count()
    };
    let want_incomplete = sample
        .iter()
        .filter(|id| headline(id))
        .filter(|id| decided(id, "high") < 2 || decided(id, "xhigh") < 2)
        .count();
    let incomplete: f64 = ["code", "plan"]
        .iter()
        .map(|m| num(&j["score"]["modes"][m]["incomplete"]))
        .sum();
    assert_eq!(incomplete as usize, want_incomplete);
    let items: f64 = ["code", "plan"]
        .iter()
        .map(|m| num(&j["score"]["modes"][m]["items"]))
        .sum();
    assert_eq!(items as usize, sample.len(), "no out-of-sample row");
    let md = report_with(&fx, "markdown", &["--max-items", "3"]);
    let line = md
        .lines()
        .find(|l| l.contains("Calls completed"))
        .expect("calls line");
    assert!(
        line.contains(&format!("Calls completed 7 of {planned} planned")),
        "{line}"
    );
    assert!(
        md.contains(&format!(
            "- Item cap: 3 requested; {} items in {} of 6 reviews in replay order.",
            sample.len(),
            reviews.len()
        )),
        "{md}"
    );
}

#[test]
fn dry_run_names_the_item_cap() {
    let sample = capped_sample("3");
    let fx = standard();
    let mut args = AB.to_vec();
    args.extend_from_slice(&["--max-items", "3", "--dry-run"]);
    let dry = replay(&fx, keep_all(), &args);
    let text = ok(&dry.output);
    assert!(dry.calls.is_empty());
    let planned = 6 * sample.len();
    assert!(
        text.contains(&format!("planned {planned}, done 0, pending {planned}")),
        "{text}"
    );
    let reviews: BTreeSet<&str> = sample.iter().map(|id| review_of(id)).collect();
    assert!(
        text.contains(&format!(
            "Item cap: 3 requested; {} items in {} of 6 reviews in replay order.",
            sample.len(),
            reviews.len()
        )),
        "{text}"
    );
}

#[test]
fn report_dates_only_the_sample_s_calls_at_the_two_arms() {
    let sample = capped_sample("3");
    let fx = standard();
    ok(&full_run(&fx, keep_all(), &["--max-items", "3"]).output);
    let recs = records(&fx.out());
    let in_sample = sample.iter().next().expect("an item").clone();
    let outside = all_items()
        .into_iter()
        .find(|id| !sample.contains(*id))
        .expect("an out-of-cap item");
    let mut other_arm = recs
        .iter()
        .find(|r| r["id"] == in_sample.as_str())
        .cloned()
        .expect("record");
    other_arm["arm"] = json!({"model": "claude-x", "effort": "low", "preset": null});
    other_arm["at"] = json!("2099-01-01T00:00:00.000Z");
    let mut out_of_cap = recs[0].clone();
    out_of_cap["id"] = json!(outside);
    out_of_cap["reviewId"] = json!(review_of(outside));
    out_of_cap["at"] = json!("2099-01-01T00:00:00.000Z");
    let mut text = std::fs::read_to_string(fx.out()).expect("replay");
    for r in [other_arm, out_of_cap] {
        text.push_str(&r.to_string());
        text.push('\n');
    }
    std::fs::write(fx.out(), text).expect("append");
    let md = report_with(&fx, "markdown", &["--max-items", "3"]);
    let line = md
        .lines()
        .find(|l| l.contains("Replay calls dated"))
        .expect("dates line");
    assert!(!line.contains("2099"), "{line}");
    assert!(line.contains("20"), "dated: {line}");
}

// ---------------------------------------------------------------- strata and MDD

#[test]
fn report_gives_each_corpus_project_beside_all_projects() {
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    for m in ["code", "plan"] {
        let h = &j["score"]["modes"][m]["headline"];
        let p = &j["score"]["modes"][m]["byProject"]["demo"];
        assert_eq!(
            j["score"]["modes"][m]["byProject"]
                .as_object()
                .map(serde_json::Map::len),
            Some(1),
            "{m}: only demo"
        );
        for k in ["deltaFalseKeep", "deltaFalseDrop"] {
            assert_eq!(p[k]["value"], h[k]["value"], "{m} {k}");
        }
        assert_eq!(
            p["tokens"]["deltaPerItem"]["value"],
            j["score"]["modes"][m]["tokens"]["deltaPerItem"]["value"],
            "{m} Δtok"
        );
        assert_eq!(p["denominators"], h["denominators"], "{m}");
        assert!(p["perMillionTokens"]["deltaFalseDrop"].is_object(), "{p}");
    }
    let md = report(&fx, "markdown");
    let power = md.find("## Power").expect("power");
    let by = md.find("## By project").expect("by project");
    let breakdowns = md.find("## Breakdowns").expect("breakdowns");
    assert!(power < by && by < breakdowns, "placed after power");
    let section = &md[by..breakdowns];
    for m in ["code", "plan"] {
        let part = section
            .split(&format!("### {m}\n"))
            .nth(1)
            .and_then(|p| p.split("### ").next())
            .unwrap_or_else(|| panic!("no {m} table"));
        assert!(part.contains("| all projects | "), "{part}");
        assert!(part.contains("| `demo` | "), "{part}");
    }
    for spec in specs() {
        assert!(!md.contains(spec.id), "no item id: {}", spec.id);
        assert!(!md.contains(spec.review), "no review id: {}", spec.review);
    }
    for m in MARKERS {
        assert!(!md.contains(m), "no corpus text: {m}");
    }
}

#[test]
fn report_says_whether_each_observed_difference_exceeds_its_mdd() {
    use rdm_devtools::measure::refuter_agreement::paired::{Z80, Z975};
    let fx = report_fixture();
    let j: Value = serde_json::from_str(&report(&fx, "json")).expect("json");
    for m in ["code", "plan"] {
        let h = &j["score"]["modes"][m]["headline"];
        for (rate, delta) in [
            ("falseKeep", &h["deltaFalseKeep"]),
            ("falseDrop", &h["deltaFalseDrop"]),
            ("tokens", &j["score"]["modes"][m]["tokens"]["deltaPerItem"]),
        ] {
            let p = &h["power"][rate];
            let d = num(&delta["value"]).abs();
            assert!(close(&p["observed"], d), "{m} {rate}: {p}");
            for (mdd, flag) in [
                ("mdd", "exceedsMdd"),
                ("mddBootstrap", "exceedsMddBootstrap"),
            ] {
                match p[mdd].as_f64() {
                    Some(x) => assert_eq!(p[flag], json!(d > x), "{m} {rate} {mdd}: {p}"),
                    None => assert!(p[flag].is_null(), "{m} {rate} {mdd}: {p}"),
                }
            }
        }
        let tok = &h["power"]["tokens"];
        let se = num(&j["score"]["modes"][m]["tokens"]["deltaPerItem"]["se"]);
        if se > 0.0 {
            assert!(close(&tok["mddBootstrap"], (Z975 + Z80) * se), "{m}: {tok}");
        } else {
            // A zero SE (every resample alike) is not estimable, not a threshold.
            assert!(tok["mddBootstrap"].is_null(), "{m}: {tok}");
            assert!(tok["exceedsMddBootstrap"].is_null(), "{m}: {tok}");
        }
        assert!(tok["mdd"].is_null(), "no closed-form token MDD");
    }
    let fd = &j["score"]["modes"]["code"]["headline"]["power"]["falseDrop"];
    let want = |flag: &str| match fd[flag].as_bool() {
        Some(true) => "exceeds",
        Some(false) => "inside",
        None => "n/a",
    };
    let md = report(&fx, "markdown");
    let paired = md
        .split("## Paired (B − A)")
        .nth(1)
        .expect("paired section");
    let row = paired
        .lines()
        .find(|l| l.starts_with("| code | "))
        .expect("code paired row");
    let cells: Vec<&str> = row.split('|').map(str::trim).collect();
    // | code | b/c all | defects | not defects | p | ΔFK | ΔFD | ΔFK vs | ΔFD vs |
    assert_eq!(
        cells[9],
        format!("{} / {}", want("exceedsMdd"), want("exceedsMddBootstrap")),
        "{row}"
    );
    let tokens_line = md
        .lines()
        .find(|l| l.starts_with("- code: paired Δtok per item"))
        .expect("tokens line");
    let tok = &j["score"]["modes"]["code"]["headline"]["power"]["tokens"];
    let v = match tok["exceedsMddBootstrap"].as_bool() {
        Some(true) => "exceeds",
        Some(false) => "inside",
        None => "n/a",
    };
    assert!(tokens_line.ends_with(&format!(": {v}.")), "{tokens_line}");
    assert!(md.contains("| code | tokens per item | "), "{md}");
}
