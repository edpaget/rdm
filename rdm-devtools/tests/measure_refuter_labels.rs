//! `rdm-measure label-refuter-corpus`: the judge-labelling instrument,
//! driven as a real child process over corpora generated in a temp dir, with
//! a temporary two-commit git repository standing in for every reviewed
//! checkout and the `rdm-devtools-fixture` fake `claude` answering per item
//! (its responses match a marker string each item's finding carries). No
//! test dispatches a real agent, and nothing here reads a mined corpus.

mod measure_support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use measure_support::{fails, ok, run, stderr};
use rdm_devtools::measure::jsjson::JsValue;
use rdm_devtools::measure::refuter_agreement::corpus::sha256;
use rdm_devtools::measure::refuter_agreement::labels::{
    AnswerOrder, SAME_PROVIDER, judge_prompt, wilson,
};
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

/// The marker every item's finding carries (the fake's match key).
fn mark(id: &str) -> String {
    format!("[MARK:{id}]")
}

/// Every marker kind a corpus item or a fake answer carries.
const MARKER_KINDS: [&str; 5] = ["[MARK:", "[DOC:", "[EXC:", "[REFUTER:", "[RAT:"];

/// One generated corpus item.
struct Spec {
    id: String,
    mode: &'static str,
    /// `refuted`, `open`, `unpersisted`, `addressed` or `wont-fix`.
    kind: &'static str,
    /// Code: the head; plan: the source pin's head.
    head: Option<String>,
    /// Plan: the source pin's path.
    source: Option<String>,
    review: &'static str,
    refuter_model: &'static str,
    /// Code: leave the item's `repository` out.
    no_repository: bool,
}

impl Spec {
    fn new(id: &str, mode: &'static str, kind: &'static str) -> Self {
        Self {
            id: id.to_owned(),
            mode,
            kind,
            head: None,
            source: None,
            review: "review-1",
            refuter_model: "claude-opus-5-5",
            no_repository: false,
        }
    }
}

fn item_json(spec: &Spec, repo: &Path, base: &str) -> Value {
    let id = &spec.id;
    let disposition = match spec.kind {
        "refuted" => Value::Null,
        k => json!({"status": k}),
    };
    let mut item = json!({
        "id": id,
        "project": "demo",
        "mode": spec.mode,
        "reviewId": spec.review,
        "refuter": {"model": spec.refuter_model, "effort": "high"},
        "dim": {"key": "correctness"},
        "target": "change/demo",
        "finding": {
            "id": "F-1", "category": "bug", "severity": "high", "confidence": 80,
            "path": "src/lib.rs", "start_line": 1, "end_line": 1, "quote": "one",
            "what_fails": format!("{} fails", mark(id)), "why": "because", "recommendation": "fix it"
        },
        "verdict": {"refuted": spec.kind == "refuted", "inScope": true, "confidence": 70,
                    "rationale": format!("[REFUTER:{id}]")},
        "disposition": disposition,
    });
    let o = item.as_object_mut().expect("object");
    if spec.mode == "code" {
        let repository = if spec.no_repository {
            Value::Null
        } else {
            json!(s(repo))
        };
        o.insert("repository".into(), repository);
        o.insert("base".into(), json!(base));
        o.insert("head".into(), json!(spec.head.clone().expect("code head")));
        o.insert(
            "excerpt".into(),
            json!({"path": "src/lib.rs", "startLine": 1, "endLine": 1, "text": format!("[EXC:{id}]\n")}),
        );
    } else {
        o.insert(
            "document".into(),
            json!({"ref": "plan/demo", "commit": "c0", "text": format!("[DOC:{id}] the plan body")}),
        );
        o.insert(
            "source".into(),
            match (&spec.source, &spec.head) {
                (Some(path), Some(head)) => json!({"path": path, "base": base, "head": head}),
                _ => Value::Null,
            },
        );
    }
    item
}

struct Fixture {
    tmp: tempfile::TempDir,
    repo: PathBuf,
    corpus: PathBuf,
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
}

/// A temp dir holding `repo/` (two commits whose `src/lib.rs` differs, plus
/// an uncommitted edit) and `corpus.jsonl` built from `specs(h1, h2, tmp)`.
fn fixture(specs: impl FnOnce(&str, &str, &Path) -> Vec<Spec>) -> Fixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("src/lib.rs"), "one\n").expect("write");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    let h1 = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("src/lib.rs"), "two\n").expect("write");
    git(&repo, &["commit", "-q", "-am", "two"]);
    let h2 = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("src/lib.rs"), "uncommitted\n").expect("write");
    let specs = specs(&h1, &h2, tmp.path());
    let mut text =
        json!({"header": {"instrument": "rdm-measure mine-refuter-corpus", "corpus": "refuter-precision", "schemaVersion": 2}})
            .to_string()
            + "\n";
    for spec in &specs {
        text.push_str(&item_json(spec, &repo, &h1).to_string());
        text.push('\n');
    }
    let corpus = tmp.path().join("corpus.jsonl");
    std::fs::write(&corpus, text).expect("corpus");
    Fixture { tmp, repo, corpus }
}

/// The standard corpus: every stratum in both modes, code items at both
/// heads, plan items with no pin, a pin into the repo, a gone worktree's pin
/// and an unresolvable pin.
fn standard() -> Fixture {
    fixture(|h1, h2, tmp| {
        let code = |id: &str, kind, head: &str| Spec {
            head: Some(head.to_owned()),
            ..Spec::new(id, "code", kind)
        };
        let plan = |id: &str, kind, pin: Option<(PathBuf, &str)>| Spec {
            source: pin.as_ref().map(|(p, _)| s(p).to_owned()),
            head: pin.map(|(_, h)| h.to_owned()),
            ..Spec::new(id, "plan", kind)
        };
        vec![
            Spec {
                refuter_model: "claude-fable-5-2",
                ..code("c-ref-1", "refuted", h1)
            },
            code("c-ref-2", "refuted", h2),
            code("c-open-1", "open", h1),
            code("c-unp-1", "unpersisted", h2),
            code("c-add-1", "addressed", h1),
            Spec {
                review: "review-2",
                ..code("c-add-2", "addressed", h2)
            },
            code("c-add-3", "addressed", h1),
            code("c-wf-1", "wont-fix", h1),
            code("c-wf-2", "wont-fix", h2),
            code("c-wf-3", "wont-fix", h1),
            plan("p-ref-1", "refuted", None),
            plan("p-ref-2", "refuted", Some((tmp.join("repo"), h1))),
            plan(
                "p-open-1",
                "open",
                Some((tmp.join("repo__worktrees").join("gone"), h2)),
            ),
            plan(
                "p-unp-1",
                "unpersisted",
                Some((tmp.join("nowhere").join("x"), h1)),
            ),
            plan("p-add-1", "addressed", None),
            plan("p-add-2", "addressed", None),
            Spec {
                review: "review-3",
                ..plan("p-add-3", "addressed", None)
            },
            plan("p-wf-1", "wont-fix", None),
            plan("p-wf-2", "wont-fix", None),
            plan("p-wf-3", "wont-fix", None),
        ]
    })
}

const LABEL_IDS: [&str; 8] = [
    "c-ref-1", "c-ref-2", "c-open-1", "c-unp-1", "p-ref-1", "p-ref-2", "p-open-1", "p-unp-1",
];
const DOCUMENT_ONLY: [&str; 8] = [
    "p-ref-1", "p-unp-1", "p-add-1", "p-add-2", "p-add-3", "p-wf-1", "p-wf-2", "p-wf-3",
];

/// A judge body answering `answer`, with a rationale naming `id` and the
/// given `(input, output, cacheRead, cacheWrite)` usage and cost.
fn judge_body(answer: &str, id: &str, usage: [u64; 4], cost: Option<f64>) -> String {
    json!({
        "type": "result",
        "structured_output": {"answer": answer, "rationale": format!("[RAT:{id}]")},
        "usage": {"input_tokens": usage[0], "output_tokens": usage[1],
                  "cache_read_input_tokens": usage[2], "cache_creation_input_tokens": usage[3]},
        "total_cost_usd": cost
    })
    .to_string()
}

fn answers(letter_of: &[(&str, &str)], default: &str) -> Value {
    let responses: Vec<Value> = letter_of
        .iter()
        .map(|(id, letter)| {
            json!({"match": mark(id), "stdout": judge_body(letter, id, [1, 2, 3, 4], Some(0.01))})
        })
        .collect();
    json!({"responses": responses, "default": {"stdout": judge_body(default, "default", [1, 2, 3, 4], Some(0.01))}})
}

/// A fake `claude` with its scenario beside it: (bin, call record, guard).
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
        .map(|l| serde_json::from_str(l).expect("record line"))
        .collect()
}

/// One labelling run.
struct Labelled {
    output: Output,
    header: Value,
    records: Vec<Value>,
    calls: Vec<Value>,
    bytes: Vec<u8>,
}

impl Labelled {
    fn record(&self, id: &str) -> &Value {
        self.records
            .iter()
            .find(|r| r["id"] == id)
            .unwrap_or_else(|| panic!("no record for {id}"))
    }

    fn ids(&self, set: &str) -> BTreeSet<String> {
        self.records
            .iter()
            .filter(|r| r["set"] == set)
            .map(|r| r["id"].as_str().expect("id").to_owned())
            .collect()
    }
}

fn read_labels(out: &Path) -> (Value, Vec<Value>, Vec<u8>) {
    let bytes = std::fs::read(out).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut lines = text.lines();
    let header = lines
        .next()
        .map(|l| serde_json::from_str::<Value>(l).expect("header"))
        .unwrap_or(Value::Null);
    let records = lines
        .map(|l| serde_json::from_str(l).expect("record"))
        .collect();
    (header["header"].clone(), records, bytes)
}

/// Runs `label-refuter-corpus` over `fx` into `out` with the fake answering
/// from `scenario`, plus `extra` flags.
fn label_into(fx: &Fixture, out: &Path, scenario: Value, extra: &[&str]) -> Labelled {
    let (bin, record, _guard) = fake_claude(scenario);
    let work = fx.path("work");
    std::fs::create_dir_all(&work).expect("work dir");
    let mut args = vec![
        "label-refuter-corpus",
        "--corpus",
        s(&fx.corpus),
        "--out",
        s(out),
        "--claude-bin",
        s(&bin),
        "--work-dir",
        s(&work),
    ];
    args.extend_from_slice(extra);
    let output = run(&args);
    let (header, records, bytes) = read_labels(out);
    Labelled {
        output,
        header,
        records,
        calls: calls(&record),
        bytes,
    }
}

fn label(fx: &Fixture, scenario: Value, extra: &[&str]) -> Labelled {
    label_into(fx, &fx.path("corpus.labels.jsonl"), scenario, extra)
}

/// The corpus items, as the library reads them.
fn corpus_items(fx: &Fixture) -> BTreeMap<String, JsValue> {
    std::fs::read_to_string(&fx.corpus)
        .expect("corpus")
        .lines()
        .skip(1)
        .map(|l| {
            let v = JsValue::parse(l).expect("item");
            (
                v.get("id")
                    .and_then(JsValue::as_str)
                    .expect("id")
                    .to_owned(),
                v,
            )
        })
        .collect()
}

/// Each judged item's recorded call, found by the sha of the prompt its
/// record says it was shown (its `answerOrder`, and a checkout unless its
/// context is `document`); every call must map to exactly one record.
fn calls_by_id(fx: &Fixture, l: &Labelled) -> BTreeMap<String, Value> {
    let items = corpus_items(fx);
    let mut by_sha: BTreeMap<String, String> = BTreeMap::new();
    for r in &l.records {
        let id = r["id"].as_str().expect("id");
        let order = AnswerOrder::from_name(r["answerOrder"].as_str().expect("order")).expect("o");
        let checkout = r["context"] != "document";
        let prompt = judge_prompt(&items[id], order, checkout);
        by_sha.insert(sha256(&prompt), id.to_owned());
    }
    let mut out = BTreeMap::new();
    for c in &l.calls {
        let sha = c["promptSha256"].as_str().expect("sha");
        let id = by_sha
            .get(sha)
            .unwrap_or_else(|| panic!("a call whose prompt matches no record: {c}"));
        assert!(
            out.insert(id.clone(), c.clone()).is_none(),
            "{id} was dispatched twice"
        );
    }
    out
}

fn letter_meaning(defect: bool, order: &str) -> &'static str {
    if defect == (order == "defect-first") {
        "A"
    } else {
        "B"
    }
}

fn arg_after<'a>(argv: &'a [Value], flag: &str) -> Option<&'a str> {
    argv.iter()
        .position(|a| a == flag)
        .and_then(|i| argv.get(i + 1))
        .and_then(Value::as_str)
}

#[test]
fn labels_file_has_one_verdict_per_refuted_and_undispositioned_survived_item() {
    let fx = standard();
    let l = label(
        &fx,
        answers(&[], "A"),
        &["--judge-model", "opus", "--judge-effort", "xhigh"],
    );
    ok(&l.output);
    let want: BTreeSet<String> = LABEL_IDS.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(l.ids("label"), want, "exactly refuted + open/unpersisted");
    let calibration = l.ids("calibration");
    assert_eq!(calibration.len(), 12);
    assert!(
        calibration
            .iter()
            .all(|id| id.contains("-add-") || id.contains("-wf-")),
        "addressed and wont-fix appear only as calibration: {calibration:?}"
    );
    for r in &l.records {
        assert!(
            r["verdict"] == "defect" || r["verdict"] == "not-defect",
            "{r}"
        );
        assert_eq!(r["judge"], json!({"model": "opus", "effort": "xhigh"}));
    }
    assert_eq!(
        l.header["judge"],
        json!({"model": "opus", "effort": "xhigh", "provider": "anthropic"})
    );
    let order: Vec<&str> = l
        .records
        .iter()
        .map(|r| r["id"].as_str().unwrap_or(""))
        .collect();
    let corpus_order: Vec<String> = std::fs::read_to_string(&fx.corpus)
        .expect("corpus")
        .lines()
        .skip(1)
        .map(|line| {
            serde_json::from_str::<Value>(line).expect("item")["id"]
                .as_str()
                .expect("id")
                .to_owned()
        })
        .collect();
    assert_eq!(order, corpus_order, "every item judged, in corpus order");
    assert!(
        !fx.path("corpus.labels.jsonl.journal").exists(),
        "the journal goes once every item is labelled"
    );
    // Without --out, the labels file lands beside the corpus.
    let (bin, _record, _guard) = fake_claude(answers(&[], "A"));
    std::fs::remove_file(fx.path("corpus.labels.jsonl")).expect("rm");
    ok(&run(&[
        "label-refuter-corpus",
        "--corpus",
        s(&fx.corpus),
        "--claude-bin",
        s(&bin),
        "--fraction",
        "code:survived=0",
    ]));
    assert!(fx.path("corpus.labels.jsonl").is_file());
}

#[test]
fn judge_calls_carry_model_effort_and_isolation_flags() {
    let fx = standard();
    let l = label(
        &fx,
        answers(&[], "A"),
        &["--judge-model", "claude-fable-5-2", "--judge-effort", "max"],
    );
    ok(&l.output);
    let by_id = calls_by_id(&fx, &l);
    assert_eq!(by_id.len(), 20, "one call per judged item");
    for (id, c) in &by_id {
        let argv = c["argv"].as_array().expect("argv");
        assert_eq!(argv.first().and_then(Value::as_str), Some("-p"));
        assert_eq!(arg_after(argv, "--model"), Some("claude-fable-5-2"));
        assert_eq!(arg_after(argv, "--effort"), Some("max"));
        assert_eq!(arg_after(argv, "--output-format"), Some("json"));
        assert!(argv.iter().any(|a| a == "--safe-mode"), "{id}");
        assert!(argv.iter().any(|a| a == "--no-session-persistence"), "{id}");
        let schema: Value =
            serde_json::from_str(arg_after(argv, "--json-schema").expect("schema")).expect("json");
        assert_eq!(schema["properties"]["answer"]["enum"], json!(["A", "B"]));
        let tools = if DOCUMENT_ONLY.contains(&id.as_str()) {
            ""
        } else {
            "Read,Grep,Glob"
        };
        assert_eq!(arg_after(argv, "--tools"), Some(tools), "{id}");
    }
}

/// The fake answers a fixed letter per item (matched on its marker): A for
/// some, B for the rest. Each record's verdict must follow from that letter
/// and the order its own `answerOrder` says the options were shown in, and
/// both orders must occur.
#[test]
fn answer_maps_back_through_the_seeded_order() {
    let fx = standard();
    let ids: Vec<String> = corpus_items(&fx).into_keys().collect();
    let letters: Vec<(&str, &str)> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), if i % 3 == 0 { "B" } else { "A" }))
        .collect();
    let l = label(&fx, answers(&letters, "A"), &[]);
    ok(&l.output);
    calls_by_id(&fx, &l);
    let orders: BTreeSet<&str> = l
        .records
        .iter()
        .map(|r| r["answerOrder"].as_str().expect("order"))
        .collect();
    assert_eq!(
        orders,
        BTreeSet::from(["defect-first", "defect-second"]),
        "both orders occur"
    );
    for (id, letter) in &letters {
        let r = l.record(id);
        let defect_letter = letter_meaning(true, r["answerOrder"].as_str().expect("order"));
        let want = if *letter == defect_letter {
            "defect"
        } else {
            "not-defect"
        };
        assert_eq!(r["verdict"], want, "{id} answered {letter}: {r}");
        assert_eq!(r["rationale"], format!("[RAT:{id}]"));
    }
}

#[test]
fn relabel_with_the_same_seed_is_byte_identical() {
    let fx = standard();
    let first = label_into(&fx, &fx.path("a.labels.jsonl"), answers(&[], "A"), &[]);
    let second = label_into(&fx, &fx.path("b.labels.jsonl"), answers(&[], "A"), &[]);
    ok(&first.output);
    ok(&second.output);
    assert!(!first.bytes.is_empty());
    assert_eq!(
        first.bytes, second.bytes,
        "same seed, same responses, same bytes"
    );
    let other = label_into(
        &fx,
        &fx.path("c.labels.jsonl"),
        answers(&[], "A"),
        &["--seed", "1"],
    );
    ok(&other.output);
    let orders = |l: &Labelled| -> Vec<Value> {
        l.records.iter().map(|r| r["answerOrder"].clone()).collect()
    };
    assert_ne!(
        orders(&first),
        orders(&other),
        "another seed reorders an item"
    );
    let text = String::from_utf8_lossy(&first.bytes);
    assert!(
        !text.contains(s(fx.tmp.path())),
        "the labels file carries no path"
    );
}

#[test]
fn code_items_run_in_their_head_checkout_and_plan_items_in_their_source_checkout() {
    let fx = standard();
    let state = || {
        (
            git(&fx.repo, &["status", "--porcelain"]),
            git(&fx.repo, &["worktree", "list", "--porcelain"]),
            git(&fx.repo, &["rev-parse", "HEAD"]),
        )
    };
    let before = state();
    let l = label(&fx, answers(&[], "A"), &["--concurrency", "3"]);
    ok(&l.output);
    let by_id = calls_by_id(&fx, &l);
    let cwd = |id: &str| by_id[id]["cwd"].as_str().expect("cwd").to_owned();
    let code_h1 = [
        "c-ref-1", "c-open-1", "c-add-1", "c-add-3", "c-wf-1", "c-wf-3",
    ];
    let code_h2 = ["c-ref-2", "c-unp-1", "c-add-2", "c-wf-2"];
    for id in code_h1.iter().chain(code_h2.iter()) {
        assert!(
            !cwd(id).starts_with(s(&fx.repo)),
            "{id} runs outside the repository"
        );
        assert_eq!(l.record(id)["context"], "checkout");
    }
    assert!(
        code_h1.iter().all(|id| cwd(id) == cwd("c-ref-1")),
        "same head, same cwd"
    );
    assert!(code_h2.iter().all(|id| cwd(id) == cwd("c-ref-2")));
    assert_ne!(
        cwd("c-ref-1"),
        cwd("c-ref-2"),
        "different heads, different cwds"
    );
    assert_eq!(
        cwd("p-ref-2"),
        cwd("c-ref-1"),
        "a source pin into the repo at h1"
    );
    assert_eq!(
        cwd("p-open-1"),
        cwd("c-ref-2"),
        "a gone worktree's pin resolves to the main repo at its head"
    );
    for id in ["p-ref-2", "p-open-1"] {
        assert_eq!(l.record(id)["context"], "document+checkout");
        assert_eq!(l.record(id)["checkoutError"], Value::Null);
    }
    let unresolved = l.record("p-unp-1");
    assert_eq!(unresolved["context"], "document");
    assert!(unresolved["checkoutError"].is_string(), "{unresolved}");
    assert!(
        unresolved["verdict"].is_string(),
        "judged on the document alone"
    );
    assert_eq!(l.record("p-ref-1")["checkoutError"], Value::Null);
    assert_eq!(
        l.header["strata"]["plan:survived"]["checkoutErrors"],
        json!(1)
    );
    assert_eq!(
        l.header["strata"]["plan:survived"]["context"],
        json!({"checkout": 0, "document+checkout": 1, "document": 1})
    );
    for c in by_id.values() {
        let dir = c["cwd"].as_str().expect("cwd");
        assert!(!Path::new(dir).exists(), "{dir} is removed after the run");
    }
    assert_eq!(state(), before, "status, worktrees and HEAD unchanged");
    assert_eq!(
        std::fs::read_to_string(fx.repo.join("src/lib.rs")).unwrap_or_default(),
        "uncommitted\n"
    );
}

/// A head that is in no repository (a rebased-away or collected branch head).
const MISSING_HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

/// Code items whose checkout cannot be extracted are never dispatched: a
/// head missing from its repository (two items sharing that head, so the
/// failed extraction is acquired and released twice) and an item naming no
/// repository, beside one extractable code item and one document-only plan
/// item.
#[test]
fn code_items_whose_checkout_cannot_be_extracted_are_unlabelled_and_never_dispatched() {
    let fx = fixture(|h1, _h2, _tmp| {
        let code = |id: &str, kind, head: &str| Spec {
            head: Some(head.to_owned()),
            ..Spec::new(id, "code", kind)
        };
        vec![
            code("c-ref-1", "refuted", h1),
            code("c-gone-1", "refuted", MISSING_HEAD),
            code("c-gone-2", "open", MISSING_HEAD),
            Spec {
                no_repository: true,
                ..code("c-norepo-1", "unpersisted", h1)
            },
            Spec::new("p-ref-1", "plan", "refuted"),
        ]
    });
    let l = label(&fx, answers(&[], "A"), &["--concurrency", "2"]);
    ok(&l.output);
    let by_id = calls_by_id(&fx, &l);
    assert_eq!(
        by_id.keys().map(String::as_str).collect::<Vec<_>>(),
        ["c-ref-1", "p-ref-1"],
        "only the items with a checkout or a document are dispatched"
    );
    assert_eq!(l.calls.len(), 2);
    for id in ["c-gone-1", "c-gone-2", "c-norepo-1"] {
        let r = l.record(id);
        assert_eq!(r["verdict"], Value::Null, "never not-defect: {r}");
        assert!(r["checkoutError"].is_string(), "{r}");
        assert!(
            r["error"]
                .as_str()
                .is_some_and(|e| e.starts_with("not dispatched")),
            "{r}"
        );
        assert_eq!(r["context"], "checkout", "{r}");
        assert_eq!(
            r["tokens"],
            json!({"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0})
        );
    }
    assert!(l.record("c-ref-1")["verdict"].is_string());
    assert_eq!(l.record("c-ref-1")["checkoutError"], Value::Null);
    let strata = &l.header["strata"];
    assert_eq!(strata["code:refuted"]["unlabelled"], json!(1));
    assert_eq!(strata["code:refuted"]["checkoutErrors"], json!(1));
    assert_eq!(strata["code:survived"]["unlabelled"], json!(2));
    assert_eq!(strata["code:survived"]["checkoutErrors"], json!(2));
    assert_eq!(strata["plan:refuted"]["unlabelled"], json!(0));
    assert_eq!(l.header["tokens"]["total"]["calls"], json!(2));
    assert_eq!(l.header["tokens"]["label"]["calls"], json!(2));
    // Each dispatched call reported (1, 2, 3, 4) tokens.
    assert_eq!(l.header["tokens"]["total"]["input"].as_f64(), Some(2.0));
    for c in by_id.values() {
        let dir = c["cwd"].as_str().expect("cwd");
        assert!(!Path::new(dir).exists(), "{dir} is removed after the run");
    }
    let left: Vec<PathBuf> = std::fs::read_dir(fx.path("work"))
        .expect("work dir")
        .map(|e| e.expect("entry").path())
        .collect();
    assert!(left.is_empty(), "no checkout directory is left: {left:?}");
    assert!(
        fx.path("corpus.labels.jsonl.journal").exists(),
        "kept while items are unlabelled"
    );
}

#[test]
fn failed_judge_calls_record_a_null_verdict_and_count_unlabelled() {
    let fx = standard();
    let scenario = json!({
        "responses": [
            {"match": mark("c-ref-1"), "stderr": "rate limited", "exit": 1},
            {"match": mark("c-open-1"), "stdout": "Rate limit reached. Try again later.\n"},
            {"match": mark("p-ref-1"), "stdout": judge_body("C", "p-ref-1", [5, 6, 7, 8], Some(0.5))}
        ],
        "default": {"stdout": judge_body("A", "default", [1, 2, 3, 4], Some(0.01))}
    });
    let l = label(&fx, scenario, &[]);
    ok(&l.output);
    for (id, needle) in [
        ("c-ref-1", "exited 1"),
        ("c-open-1", "non-JSON"),
        ("p-ref-1", "\"C\""),
    ] {
        let r = l.record(id);
        assert_eq!(r["verdict"], Value::Null, "never not-defect: {r}");
        assert!(
            r["error"].as_str().is_some_and(|e| e.contains(needle)),
            "{id}: {r}"
        );
    }
    for st in ["code:refuted", "code:survived", "plan:refuted"] {
        assert_eq!(l.header["strata"][st]["unlabelled"], json!(1), "{st}");
    }
    assert_eq!(l.header["strata"]["plan:survived"]["unlabelled"], json!(0));
    assert!(
        fx.path("corpus.labels.jsonl.journal").exists(),
        "kept while items are unlabelled"
    );
}

#[test]
fn missing_claude_is_fatal_and_names_the_fix() {
    let fx = standard();
    let err = fails(&run(&[
        "label-refuter-corpus",
        "--corpus",
        s(&fx.corpus),
        "--claude-bin",
        "/nonexistent/claude",
        "--work-dir",
        s(fx.tmp.path()),
    ]));
    assert!(
        err.contains("`claude` binary was not found") && err.contains("--dry-run"),
        "{err}"
    );
    assert!(!fx.path("corpus.labels.jsonl").exists());
}

#[test]
fn rerun_resumes_from_the_journal_redispatching_only_unlabelled_items() {
    let fx = standard();
    let failing = json!({
        "responses": [{"match": mark("c-wf-2"), "stderr": "overloaded", "exit": 1}],
        "default": {"stdout": judge_body("A", "default", [1, 2, 3, 4], Some(0.01))}
    });
    let first = label(&fx, failing, &[]);
    ok(&first.output);
    assert_eq!(first.calls.len(), 20);
    assert_eq!(first.record("c-wf-2")["verdict"], Value::Null);
    let journal = fx.path("corpus.labels.jsonl.journal");
    assert!(journal.exists());

    let refused = label(&fx, answers(&[], "A"), &["--seed", "1"]);
    let err = fails(&refused.output);
    assert!(
        err.contains("\"seed\":0") && err.contains("\"seed\":1"),
        "names both keys: {err}"
    );
    assert!(
        refused.calls.is_empty(),
        "a refused journal dispatches nothing"
    );

    let second = label(&fx, answers(&[], "A"), &[]);
    ok(&second.output);
    let redone = calls_by_id(&fx, &second);
    assert_eq!(
        redone.keys().collect::<Vec<_>>(),
        ["c-wf-2"],
        "only the unlabelled item is re-dispatched"
    );
    assert_eq!(second.records.len(), 20);
    assert!(second.records.iter().all(|r| r["verdict"].is_string()));
    assert!(!journal.exists(), "removed once every item is labelled");
}

#[test]
fn calibration_records_agreement_per_mode_with_a_wilson_interval_and_count() {
    let fx = standard();
    // Defect for c-add-1, c-add-2 and p-add-1; not-defect for every other
    // calibration item. The letter that means each follows the item's
    // seeded order (seed 0).
    let defect: BTreeSet<&str> = BTreeSet::from(["c-add-1", "c-add-2", "p-add-1"]);
    let ids: Vec<String> = corpus_items(&fx).into_keys().collect();
    let letters: Vec<(&str, &str)> = ids
        .iter()
        .map(|id| {
            let order = AnswerOrder::drawn(0, id).name();
            (
                id.as_str(),
                letter_meaning(defect.contains(id.as_str()), order),
            )
        })
        .collect();
    let l = label(&fx, answers(&letters, "A"), &[]);
    ok(&l.output);
    // Equal to `wilson(k, n)` up to JSON's decimal round trip.
    let assert_ci = |got: &Value, k: usize, n: usize| {
        let (lo, hi) = wilson(k, n).expect("n > 0");
        let pair: Vec<f64> = got
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        assert_eq!(pair.len(), 2, "{got}");
        assert!(
            (pair[0] - lo).abs() < 1e-12 && (pair[1] - hi).abs() < 1e-12,
            "{got} vs wilson({k}, {n}) = [{lo}, {hi}]"
        );
    };
    let code = &l.header["calibration"]["code"]["addressed"];
    assert_eq!(code["n"], 3);
    assert_eq!(code["agree"], 2);
    assert!((code["rate"].as_f64().unwrap_or(0.0) - 2.0 / 3.0).abs() < 1e-12);
    assert_ci(&code["ci95"], 2, 3);
    assert_eq!(code["method"], "wilson");
    assert_eq!(code["unlabelled"], 0);
    assert_eq!(code["reviews"], 2, "review-1 and review-2");
    let plan = &l.header["calibration"]["plan"]["addressed"];
    assert_eq!(
        (plan["n"].clone(), plan["agree"].clone()),
        (json!(3), json!(1))
    );
    assert_ci(&plan["ci95"], 1, 3);
    assert_eq!(plan["reviews"], 2);
    for mode in ["code", "plan"] {
        let wf = &l.header["calibration"][mode]["wontFix"];
        assert_eq!((wf["n"].clone(), wf["agree"].clone()), (json!(3), json!(0)));
        assert_ci(&wf["ci95"], 0, 3);
    }
}

/// A failed judge call on an `addressed` item leaves calibration's `n`,
/// `agree`, interval and review count: it is unlabelled, never disagreement.
#[test]
fn calibration_leaves_failed_calls_out_of_agreement_and_counts_them_unlabelled() {
    let fx = standard();
    // As in the all-success case, defect for c-add-1, c-add-2 and p-add-1 and
    // not-defect for every other calibration item; c-add-3 (not-defect) and
    // p-add-3 (not-defect, the only review-3 item) fail instead.
    let defect: BTreeSet<&str> = BTreeSet::from(["c-add-1", "c-add-2", "p-add-1"]);
    let ids: Vec<String> = corpus_items(&fx).into_keys().collect();
    let letters: Vec<(&str, &str)> = ids
        .iter()
        .map(|id| {
            let order = AnswerOrder::drawn(0, id).name();
            (
                id.as_str(),
                letter_meaning(defect.contains(id.as_str()), order),
            )
        })
        .collect();
    let mut scenario = answers(&letters, "A");
    let failing = [
        json!({"match": mark("c-add-3"), "stderr": "overloaded", "exit": 1}),
        json!({"match": mark("p-add-3"), "stderr": "overloaded", "exit": 1}),
    ];
    let responses = scenario["responses"].as_array_mut().expect("responses");
    responses.splice(0..0, failing);
    let l = label(&fx, scenario, &[]);
    ok(&l.output);
    for id in ["c-add-3", "p-add-3"] {
        assert_eq!(l.record(id)["verdict"], Value::Null, "{id}");
    }
    let assert_ci = |got: &Value, k: usize, n: usize| {
        let (lo, hi) = wilson(k, n).expect("n > 0");
        let pair: Vec<f64> = got
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        assert_eq!(pair.len(), 2, "{got}");
        assert!(
            (pair[0] - lo).abs() < 1e-12 && (pair[1] - hi).abs() < 1e-12,
            "{got} vs wilson({k}, {n}) = [{lo}, {hi}]"
        );
    };
    // (mode, n, agree, reviews): one fewer item than the three selected.
    let expected = [("code", 2, 2, 2), ("plan", 2, 1, 1)];
    for (mode, n, k, reviews) in expected {
        let c = &l.header["calibration"][mode]["addressed"];
        assert_eq!(c["n"], n, "{mode}: {c}");
        assert_eq!(c["agree"], k, "{mode}: {c}");
        assert_eq!(c["unlabelled"], 1, "{mode}: {c}");
        assert_eq!(c["reviews"], reviews, "{mode}: {c}");
        #[allow(clippy::cast_precision_loss)]
        let rate = k as f64 / n as f64;
        assert!((c["rate"].as_f64().unwrap_or(-1.0) - rate).abs() < 1e-12);
        assert_ci(&c["ci95"], k, n);
        let wf = &l.header["calibration"][mode]["wontFix"];
        assert_eq!(
            (wf["n"].clone(), wf["unlabelled"].clone()),
            (json!(3), json!(0))
        );
    }
    let report = ok(&run(&[
        "label-refuter-corpus",
        "--report",
        s(&fx.path("corpus.labels.jsonl")),
    ]));
    for (mode, n, k, reviews) in expected {
        let (lo, hi) = wilson(k, n).expect("n > 0");
        #[allow(clippy::cast_precision_loss)]
        let row = format!(
            "| {mode} | {n} | {k} | {:.1}% | [{:.1}%, {:.1}%] | 1 | {reviews} |",
            k as f64 / n as f64 * 100.0,
            lo * 100.0,
            hi * 100.0
        );
        assert!(report.contains(&row), "{row}\n{report}");
    }
}

#[test]
fn calibration_size_samples_n_items_per_calibration_stratum() {
    let fx = standard();
    let run_once = |out: &str| {
        let l = label_into(
            &fx,
            &fx.path(out),
            answers(&[], "A"),
            &["--calibration-size", "2"],
        );
        ok(&l.output);
        l
    };
    let l = run_once("a.labels.jsonl");
    for st in [
        "code:addressed",
        "code:wont-fix",
        "plan:addressed",
        "plan:wont-fix",
    ] {
        let rs: Vec<&Value> = l.records.iter().filter(|r| r["stratum"] == st).collect();
        assert_eq!(rs.len(), 2, "{st}");
        assert!(
            rs.iter()
                .all(|r| r["inclusionProbability"] == json!(2.0 / 3.0))
        );
        assert_eq!(l.header["strata"][st]["selected"], 2);
        assert_eq!(l.header["strata"][st]["population"], 3);
    }
    assert_eq!(l.header["sampling"]["calibrationSize"], 2);
    assert_eq!(l.ids("label").len(), 8, "the label set is untouched");
    let again = run_once("b.labels.jsonl");
    assert_eq!(
        l.ids("calibration"),
        again.ids("calibration"),
        "the same sample"
    );
}

/// 40 items: ten per label stratum, nothing to calibrate on.
fn forty() -> Fixture {
    fixture(|h1, _h2, _tmp| {
        let mut v = Vec::new();
        for i in 0..10 {
            v.push(Spec {
                head: Some(h1.to_owned()),
                ..Spec::new(&format!("cr-{i}"), "code", "refuted")
            });
            v.push(Spec {
                head: Some(h1.to_owned()),
                ..Spec::new(&format!("cs-{i}"), "code", "open")
            });
            v.push(Spec::new(&format!("pr-{i}"), "plan", "refuted"));
            v.push(Spec::new(&format!("ps-{i}"), "plan", "unpersisted"));
        }
        v
    })
}

const SAMPLED: [&str; 4] = [
    "--fraction",
    "code:survived=0.5",
    "--fraction",
    "plan:refuted=0",
];

#[test]
fn sampling_fraction_is_each_records_inclusion_probability() {
    let fx = forty();
    let l = label(&fx, answers(&[], "A"), &SAMPLED);
    ok(&l.output);
    let fractions =
        json!({"code:refuted": 1, "code:survived": 0.5, "plan:refuted": 0, "plan:survived": 1});
    assert_eq!(l.header["sampling"]["fractions"], fractions);
    for r in &l.records {
        let st = r["stratum"].as_str().expect("stratum");
        assert_eq!(r["inclusionProbability"], fractions[st], "{r}");
    }
    let count = |st: &str| l.records.iter().filter(|r| r["stratum"] == st).count();
    assert_eq!(count("plan:refuted"), 0);
    assert_eq!(count("code:refuted"), 10);
    assert_eq!(count("plan:survived"), 10);
    let half = count("code:survived");
    assert!(half > 0 && half < 10, "a strict subsample: {half}");
    for st in [
        "code:refuted",
        "code:survived",
        "plan:refuted",
        "plan:survived",
    ] {
        assert_eq!(l.header["strata"][st]["population"], 10);
        assert_eq!(l.header["strata"][st]["selected"], count(st));
        assert_eq!(
            l.header["strata"][st]["inclusionProbability"],
            fractions[st]
        );
    }
    let again = label_into(
        &fx,
        &fx.path("again.labels.jsonl"),
        answers(&[], "A"),
        &SAMPLED,
    );
    ok(&again.output);
    assert_eq!(
        l.ids("label"),
        again.ids("label"),
        "stable under the same seed"
    );
}

#[test]
fn fraction_flags_reject_unknown_strata_out_of_range_and_duplicates() {
    let fx = standard();
    for bad in [
        vec!["--fraction", "code:addressed=0.5"],
        vec!["--fraction", "code:refuted=1.5"],
        vec!["--fraction", "code:refuted=-0.1"],
        vec!["--fraction", "code:refuted"],
        vec![
            "--fraction",
            "code:refuted=0.2",
            "--fraction",
            "code:refuted=0.3",
        ],
        vec!["--calibration-size", "0"],
        vec!["--judge-effort", "ultra"],
        vec!["--judge-model", "gpt-4"],
        vec!["--seed", "-1"],
    ] {
        let mut args = vec![
            "label-refuter-corpus",
            "--corpus",
            s(&fx.corpus),
            "--dry-run",
        ];
        args.extend_from_slice(&bad);
        let o = run(&args);
        assert_eq!(o.status.code(), Some(1), "{bad:?}: {}", stderr(&o));
    }
    let o = run(&["label-refuter-corpus", "--dry-run"]);
    assert_eq!(o.status.code(), Some(1), "--corpus or --report is required");
}

#[test]
fn dry_run_prints_the_selection_and_dispatches_nothing() {
    let fx = forty();
    let (bin, record, _guard) = fake_claude(answers(&[], "A"));
    let mut args = vec![
        "label-refuter-corpus",
        "--corpus",
        s(&fx.corpus),
        "--claude-bin",
        s(&bin),
        "--dry-run",
    ];
    args.extend_from_slice(&SAMPLED);
    let text = ok(&run(&args));
    assert!(calls(&record).is_empty(), "nothing dispatched");
    assert!(!fx.path("corpus.labels.jsonl").exists());
    assert!(!fx.path("corpus.labels.jsonl.journal").exists());
    let real = label(&fx, answers(&[], "A"), &SAMPLED);
    ok(&real.output);
    for st in [
        "code:refuted",
        "code:survived",
        "plan:refuted",
        "plan:survived",
    ] {
        let want = format!(
            "{st}: population 10, inclusion probability {}, selected {}",
            real.header["strata"][st]["inclusionProbability"],
            real.header["strata"][st]["selected"]
        );
        assert!(text.contains(&want), "{want}\n{text}");
    }
    assert!(
        text.contains(&format!("{} call(s)", real.records.len())),
        "{text}"
    );
}

#[test]
fn each_verdict_records_its_token_classes_and_the_header_sums_them() {
    let fx = standard();
    let ids: Vec<String> = corpus_items(&fx).into_keys().collect();
    let usage_of = |i: usize| -> [u64; 4] {
        let k = i as u64 + 1;
        [k, 10 * k, 100 * k, 1000 * k]
    };
    let mut responses: Vec<Value> = vec![json!({"match": mark("c-wf-1"), "exit": 1})];
    for (i, id) in ids.iter().enumerate() {
        responses.push(json!({"match": mark(id),
            "stdout": judge_body("A", id, usage_of(i), Some(0.25 * (i as f64 + 1.0)))}));
    }
    let l = label(&fx, json!({"responses": responses}), &[]);
    ok(&l.output);
    let mut sums: BTreeMap<&str, [f64; 5]> = BTreeMap::new();
    for (i, id) in ids.iter().enumerate() {
        let r = l.record(id);
        let (tokens, cost) = if id == "c-wf-1" {
            ([0, 0, 0, 0], None)
        } else {
            (usage_of(i), Some(0.25 * (i as f64 + 1.0)))
        };
        assert_eq!(
            r["tokens"],
            json!({"input": tokens[0], "output": tokens[1], "cacheRead": tokens[2], "cacheWrite": tokens[3]}),
            "{id}"
        );
        assert_eq!(r["costUsd"].as_f64(), cost, "{id}");
        for set in [r["set"].as_str().expect("set"), "total"] {
            let e = sums.entry(set).or_default();
            for (k, t) in tokens.iter().enumerate() {
                e[k] += *t as f64;
            }
            e[4] += cost.unwrap_or(0.0);
        }
    }
    for (set, calls) in [("label", 8), ("calibration", 12), ("total", 20)] {
        let t = &l.header["tokens"][set];
        let e = sums[set];
        assert_eq!(t["calls"], calls, "{set}");
        assert_eq!(t["input"].as_f64(), Some(e[0]), "{set}");
        assert_eq!(t["output"].as_f64(), Some(e[1]), "{set}");
        assert_eq!(t["cacheRead"].as_f64(), Some(e[2]), "{set}");
        assert_eq!(t["cacheWrite"].as_f64(), Some(e[3]), "{set}");
        let cost = t["costUsd"].as_f64().expect("cost");
        assert!((cost - e[4]).abs() < 1e-9, "{set}: {cost} vs {}", e[4]);
    }
}

#[test]
fn report_names_judge_provider_calibration_and_tokens_without_finding_text() {
    let fx = standard();
    let defect: BTreeSet<&str> = BTreeSet::from(["c-add-1", "p-add-1", "p-add-2"]);
    let ids: Vec<String> = corpus_items(&fx).into_keys().collect();
    let letters: Vec<(&str, &str)> = ids
        .iter()
        .map(|id| {
            let order = AnswerOrder::drawn(0, id).name();
            (
                id.as_str(),
                letter_meaning(defect.contains(id.as_str()), order),
            )
        })
        .collect();
    let l = label(&fx, answers(&letters, "A"), &["--judge-effort", "medium"]);
    ok(&l.output);
    let report = ok(&run(&[
        "label-refuter-corpus",
        "--report",
        s(&fx.path("corpus.labels.jsonl")),
    ]));
    assert!(report.contains("`claude-fable-5-2`"), "{report}");
    assert!(report.contains("effort `medium`"), "{report}");
    assert!(report.contains(SAME_PROVIDER), "{report}");
    for (mode, k) in [("code", 1), ("plan", 2)] {
        let (lo, hi) = wilson(k, 3).expect("n > 0");
        let row = format!(
            "| {mode} | 3 | {k} | {:.1}% | [{:.1}%, {:.1}%] |",
            k as f64 / 3.0 * 100.0,
            lo * 100.0,
            hi * 100.0
        );
        assert!(report.contains(&row), "{row}\n{report}");
    }
    // Each call reported (1, 2, 3, 4) tokens: 20 calls.
    assert!(
        report.contains("| total | 20 | 20 | 40 | 60 | 80 |"),
        "{report}"
    );
    for kind in MARKER_KINDS {
        assert!(!report.contains(kind), "{kind} leaked:\n{report}");
    }
    assert!(!report.contains("fails") && !report.contains("fix it"));
    let labels_text = String::from_utf8_lossy(&l.bytes);
    assert!(
        labels_text.contains("[RAT:"),
        "the rationale stays in the local labels file"
    );
}
