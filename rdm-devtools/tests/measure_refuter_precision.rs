//! `rdm-measure mine-refuter-corpus --corpus precision`: the refuter-precision
//! corpus miner, driven as a real child process over the checked-in
//! `tests/fixtures/refuter-precision/mine-archive` (placeholders substituted
//! into a temp copy), a temp git repository standing in for this checkout,
//! and the `rdm-devtools-fixture` fake `rdm` answering `review list` /
//! `review show` from a scenario file. Also checks the committed
//! `tests/fixtures/refuter-precision/corpus.jsonl` artifact.

mod measure_support;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use measure_support::{fails, fixture, measure_bin, ok, repo_root};
use rdm_devtools::measure::jsjson::JsValue;
use serde_json::{Value, json};

const REVIEW_ID: &str = "2026-12-10-1100-aaaa";
const DECOY_REVIEW_ID: &str = "2026-12-10-1100-bbbb";
const APPLIED: &str = "1111111111111111111111111111111111111111";
/// The checked-in fixture archive's project slug. Neutral rather than a real
/// home-directory slug, so it is passed explicitly as `--project-slug`; the
/// sibling `-fixture-other` slug is the foreign project it must exclude.
const FIXTURE_SLUG: &str = "-fixture-rdm";

const ITEM_KEYS: [&str; 8] = [
    "reviewId",
    "base",
    "head",
    "refuter",
    "finding",
    "excerpt",
    "verdict",
    "disposition",
];

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn copy_substituted(from: &Path, to: &Path, subs: &[(&str, &str)]) {
    std::fs::create_dir_all(to).expect("mkdir");
    for entry in std::fs::read_dir(from).expect("read fixture dir") {
        let entry = entry.expect("entry");
        let dest = to.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_substituted(&entry.path(), &dest, subs);
        } else {
            let mut text = std::fs::read_to_string(entry.path()).expect("fixture text");
            for (k, v) in subs {
                text = text.replace(k, v);
            }
            std::fs::write(dest, text).expect("write fixture copy");
        }
    }
}

/// One isolated mining environment.
struct Env {
    tmp: tempfile::TempDir,
    archive: PathBuf,
    repo: PathBuf,
    base: String,
    head: String,
    rdm: PathBuf,
    record: PathBuf,
}

fn lib_rs() -> String {
    (1..=30).map(|i| format!("line {i}\n")).collect()
}

fn x_rs() -> String {
    (1..=20)
        .map(|i| {
            if i == 9 {
                "    let needle = 42;\n".to_owned()
            } else {
                format!("fn f{i}() {{}}\n")
            }
        })
        .collect()
}

fn comment(id: u64, status: &str, applied: Option<&str>, finding_id: &str) -> Value {
    json!({
        "id": id,
        "status": status,
        "closed": status != "open",
        "applied_commit": applied,
        "body": format!("severity: concern\nconfidence: 80\nrefuted: false\nfinding-id: {finding_id}\ninScope: true\n\nThe finding text."),
    })
}

fn review(id: &str, base: &str, head: &str, comments: Vec<Value>) -> Value {
    json!({
        "id": id,
        "author": "fixture",
        "target": {"kind": "change", "head": head, "base": base, "ref": format!("change/{head}")},
        "state": "addressed",
        "verdict": "request-changes",
        "created": "2026-12-10T11:00:00.000000Z",
        "comments": comments,
    })
}

/// A temp git repository with a base commit and a head commit adding
/// `src/lib.rs` and `rdm-core/x.rs`; the working tree then moves on.
fn make_repo(tmp: &Path) -> (PathBuf, String, String) {
    let repo = tmp.join("repo");
    std::fs::create_dir_all(&repo).expect("mkdir repo");
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README"), "base\n").expect("write");
    git(&repo, &["add", "README"]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    std::fs::create_dir_all(repo.join("rdm-core")).expect("mkdir");
    std::fs::write(repo.join("src/lib.rs"), lib_rs()).expect("write");
    std::fs::write(repo.join("rdm-core/x.rs"), x_rs()).expect("write");
    git(&repo, &["add", "src/lib.rs", "rdm-core/x.rs"]);
    git(&repo, &["commit", "-q", "-m", "head"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    // The working tree moves on after the review: the miner must read the
    // pinned head, not the checkout.
    std::fs::write(repo.join("src/lib.rs"), "rewritten\n").expect("write");
    (repo, base, head)
}

/// The fake `rdm` and its call-record path, answering `review list` for
/// `change/<head>` with `reviews` and `review show` with each of them.
fn fake_rdm(tmp: &Path, head: &str, reviews: &[Value]) -> (PathBuf, PathBuf) {
    let bin_dir = tmp.join("bin");
    std::fs::create_dir_all(&bin_dir).expect("mkdir bin");
    let rdm = bin_dir.join("rdm");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_rdm-devtools-fixture"), &rdm).expect("symlink");
    let record = tmp.join("rdm-calls.jsonl");
    let show: serde_json::Map<String, Value> = reviews
        .iter()
        .map(|r| (r["id"].as_str().expect("review id").to_owned(), r.clone()))
        .collect();
    let scenario = json!({
        "record": s(&record),
        "reviewList": { format!("change/{head}"): reviews },
        "reviewShow": show,
    });
    std::fs::write(bin_dir.join("rdm.scenario.json"), scenario.to_string()).expect("scenario");
    (rdm, record)
}

fn setup() -> Env {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, base, head) = make_repo(tmp.path());
    let main = review(
        REVIEW_ID,
        &base,
        &head,
        vec![
            comment(1, "addressed", Some(APPLIED), "f-addressed"),
            comment(2, "wont-fix", None, "f-wontfix"),
            comment(3, "addressed", Some(APPLIED), "f-other"),
        ],
    );
    let decoy = review(DECOY_REVIEW_ID, &"0".repeat(40), &head, vec![]);
    let (rdm, record) = fake_rdm(tmp.path(), &head, &[main, decoy]);

    let archive = tmp.path().join("archive");
    copy_substituted(
        &fixture("refuter-precision/mine-archive"),
        &archive,
        &[
            ("{{BASE}}", &base),
            ("{{HEAD}}", &head),
            ("{{SOURCE}}", s(&repo)),
            ("{{RDM_BIN}}", "/opt/rdm-build/target/debug/rdm"),
        ],
    );
    Env {
        tmp,
        archive,
        repo,
        base,
        head,
        rdm,
        record,
    }
}

impl Env {
    fn mine_args(&self) -> Vec<String> {
        [
            "mine-refuter-corpus",
            "--corpus",
            "precision",
            "--root",
            s(&self.archive),
            "--rdm-bin",
            s(&self.rdm),
            "--project",
            "rdm",
            "--repo",
            s(&self.repo),
            "--project-slug",
            FIXTURE_SLUG,
        ]
        .iter()
        .map(|a| (*a).to_owned())
        .collect()
    }

    fn run(&self, extra: &[&str]) -> Output {
        let mut args = self.mine_args();
        args.extend(extra.iter().map(|a| (*a).to_owned()));
        Command::new(measure_bin())
            .args(&args)
            .current_dir(repo_root())
            .env("HOME", self.tmp.path())
            .stdin(Stdio::null())
            .output()
            .expect("rdm-measure runs")
    }

    /// Mines to stdout; returns (header, items).
    fn mine(&self) -> (Value, Vec<Value>) {
        parse_corpus(&ok(&self.run(&[])))
    }

    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(&self.record)
            .unwrap_or_default()
            .lines()
            .map(|l| {
                let v: Value = serde_json::from_str(l).expect("record line");
                serde_json::from_value(v["argv"].clone()).expect("argv")
            })
            .collect()
    }
}

fn parse_corpus(text: &str) -> (Value, Vec<Value>) {
    assert!(text.ends_with('\n'), "corpus is newline-terminated");
    let mut lines = text.lines();
    let header: Value = serde_json::from_str(lines.next().expect("header line")).expect("header");
    let items = lines
        .map(|l| serde_json::from_str(l).expect("item line"))
        .collect();
    (header["header"].clone(), items)
}

fn item<'a>(items: &'a [Value], finding_id: &str) -> &'a Value {
    items
        .iter()
        .find(|i| i["finding"]["id"] == finding_id)
        .unwrap_or_else(|| panic!("no item for {finding_id}"))
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object()
        .expect("object")
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn precision_mine_emits_one_item_per_code_refute_record() {
    let env = setup();
    let (_, items) = env.mine();
    let ids: Vec<&str> = items
        .iter()
        .map(|i| i["finding"]["id"].as_str().expect("finding id"))
        .collect();
    assert_eq!(
        ids,
        ["f-addressed", "f-refuted", "f-unpersisted", "f-wontfix"]
    );
    for i in &items {
        assert_eq!(i["reviewId"], REVIEW_ID);
        assert_eq!(i["base"], env.base.as_str());
        assert_eq!(i["head"], env.head.as_str());
        assert_eq!(i["refuter"]["effort"], "high");
        assert!(i["verdict"]["refuted"].is_boolean());
    }
    assert_eq!(
        item(&items, "f-wontfix")["refuter"]["model"],
        "claude-fable-5-2"
    );
    assert_eq!(
        item(&items, "f-addressed")["refuter"]["model"],
        "claude-opus-5-5"
    );
    assert_eq!(item(&items, "f-refuted")["verdict"]["refuted"], true);
    assert_eq!(item(&items, "f-addressed")["verdict"]["refuted"], false);
    assert!(!ids.contains(&"f-foreign"));
}

#[test]
fn precision_mine_counts_plan_mode_records_it_skips() {
    let env = setup();
    let (header, items) = env.mine();
    let counts = &header["counts"];
    assert_eq!(counts["planModeSkipped"], 2);
    assert_eq!(counts["refuteRecords"], 7);
    assert!(items.iter().all(|i| {
        !i["finding"]["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("p-"))
    }));
    let skipped: u64 = header["skips"]
        .as_object()
        .expect("skips")
        .values()
        .map(|v| v.as_u64().expect("count"))
        .sum();
    assert_eq!(
        counts["items"].as_u64().expect("items") + 2 + skipped,
        counts["refuteRecords"].as_u64().expect("records")
    );
    assert_eq!(counts["items"], items.len());
}

#[test]
fn survived_items_carry_disposition_from_rdm_review_show() {
    let env = setup();
    let (_, items) = env.mine();
    assert_eq!(
        item(&items, "f-addressed")["disposition"],
        json!({"status": "addressed", "appliedCommit": APPLIED})
    );
    assert_eq!(
        item(&items, "f-wontfix")["disposition"],
        json!({"status": "wont-fix"})
    );
    assert_eq!(
        item(&items, "f-unpersisted")["disposition"],
        json!({"status": "unpersisted"})
    );
    assert_eq!(item(&items, "f-refuted")["disposition"], Value::Null);

    let calls = env.calls();
    let list = vec![
        "review".to_owned(),
        "list".to_owned(),
        "--on".to_owned(),
        format!("change/{}", env.head),
        "--format".to_owned(),
        "json".to_owned(),
        "--project".to_owned(),
        "rdm".to_owned(),
    ];
    let show: Vec<String> = [
        "review",
        "show",
        REVIEW_ID,
        "--format",
        "json",
        "--project",
        "rdm",
    ]
    .iter()
    .map(|a| (*a).to_owned())
    .collect();
    assert!(calls.contains(&list), "calls: {calls:?}");
    assert!(calls.contains(&show), "calls: {calls:?}");
    // Memoised: one list per pin, one show per review.
    assert_eq!(calls.iter().filter(|c| **c == list).count(), 1);
    assert_eq!(calls.iter().filter(|c| **c == show).count(), 1);
}

fn expected_lines(blob: &str, first: usize, last: usize) -> String {
    blob.split_inclusive('\n')
        .skip(first - 1)
        .take(last + 1 - first)
        .collect()
}

#[test]
fn excerpt_text_equals_git_show_lines_at_head() {
    let env = setup();
    let (_, items) = env.mine();
    for i in &items {
        let path = i["excerpt"]["path"].as_str().expect("excerpt path");
        assert!(!path.starts_with('/'), "{path} is repository-relative");
        let blob = git(&env.repo, &["show", &format!("{}:{path}", env.head)]) + "\n";
        let text = i["excerpt"]["text"].as_str().expect("excerpt text");
        assert!(blob.contains(text), "excerpt is a slice of the blob");
        assert!(text.ends_with('\n'), "whole lines");
    }
    let lib = lib_rs();
    assert_eq!(
        item(&items, "f-addressed")["excerpt"]["text"],
        expected_lines(&lib, 5, 17)
    );
    assert_eq!(
        item(&items, "f-unpersisted")["excerpt"]["text"],
        expected_lines(&lib, 1, 7)
    );
    assert_eq!(
        item(&items, "f-refuted")["excerpt"]["text"],
        expected_lines(&lib, 15, 30)
    );
    // No line numbers: anchored on the quote (line 9), ±5 lines.
    let wontfix = item(&items, "f-wontfix");
    assert_eq!(wontfix["excerpt"]["path"], "rdm-core/x.rs");
    assert_eq!(wontfix["excerpt"]["text"], expected_lines(&x_rs(), 4, 14));
}

#[test]
fn precision_item_fields_are_exactly_the_schema() {
    let env = setup();
    let out = ok(&env.run(&[]));
    let (_, items) = parse_corpus(&out);
    assert!(!items.is_empty());
    assert_item_key_order(&out);
    for i in &items {
        assert_item_schema(i);
    }
}

/// Every item line's top-level keys, in written order.
fn assert_item_key_order(corpus: &str) {
    for line in corpus.lines().skip(1) {
        let v = JsValue::parse(line).expect("item line");
        let top: Vec<&String> = v.as_object().expect("item object").keys().collect();
        assert_eq!(top, ITEM_KEYS.iter().collect::<Vec<_>>(), "key order");
    }
}

fn assert_item_schema(i: &Value) {
    assert_eq!(keys(i), set(&ITEM_KEYS));
    assert_eq!(keys(&i["refuter"]), set(&["model", "effort"]));
    assert_eq!(keys(&i["excerpt"]), set(&["path", "text"]));
    assert_eq!(
        keys(&i["verdict"]),
        set(&["refuted", "confidence", "rationale"])
    );
    assert!(i["finding"].is_object());
}

fn tally(items: &[Value]) -> (Value, Value) {
    let mut survived = 0;
    let mut refuted = 0;
    let mut by = std::collections::BTreeMap::from([
        ("addressed", 0),
        ("wont-fix", 0),
        ("open", 0),
        ("unpersisted", 0),
        ("none", 0),
    ]);
    for i in items {
        if i["verdict"]["refuted"] == true {
            refuted += 1;
        } else {
            survived += 1;
        }
        let key = i["disposition"]["status"].as_str().unwrap_or("none");
        *by.get_mut(key).expect("known disposition") += 1;
    }
    (
        json!({"survived": survived, "refuted": refuted}),
        serde_json::to_value(by).expect("tally"),
    )
}

#[test]
fn precision_header_records_counts_and_window() {
    let env = setup();
    let (header, items) = env.mine();
    assert_eq!(header["instrument"], "rdm-measure mine-refuter-corpus");
    assert_eq!(header["corpus"], "refuter-precision");
    assert_eq!(header["schemaVersion"], 1);
    let (by_verdict, by_disposition) = tally(&items);
    assert_eq!(header["counts"]["byVerdict"], by_verdict);
    assert_eq!(header["counts"]["byDisposition"], by_disposition);
    assert_eq!(by_verdict, json!({"survived": 3, "refuted": 1}));
    assert_eq!(
        header["window"],
        json!({"from": "2026-12-10T10:53:20.000Z", "to": "2026-12-10T11:53:20.000Z", "until": null})
    );
    assert_eq!(header["skips"], json!({"local-path": 1}));
}

#[test]
fn precision_remine_is_byte_identical() {
    let env = setup();
    let a = env.tmp.path().join("a.jsonl");
    let b = env.tmp.path().join("b.jsonl");
    ok(&env.run(&["--out", s(&a)]));
    ok(&env.run(&["--out", s(&b)]));
    let first = std::fs::read(&a).expect("first");
    assert!(!first.is_empty());
    assert_eq!(first, std::fs::read(&b).expect("second"));
}

#[test]
fn precision_scrubs_worktree_paths_and_skips_unscrubbable() {
    let env = setup();
    let out = ok(&env.run(&[]));
    let (header, items) = parse_corpus(&out);
    let wontfix = item(&items, "f-wontfix");
    assert_eq!(wontfix["finding"]["path"], "rdm-core/x.rs");
    assert_eq!(wontfix["finding"]["location"], "rdm-core/x.rs (needle)");
    assert_eq!(
        wontfix["verdict"]["rationale"],
        "Holds in .; see rdm-core/x.rs and `rdm review source`."
    );
    assert_eq!(
        item(&items, "f-unpersisted")["verdict"]["rationale"],
        "Holds; harness at `<session-path>` reproduced it."
    );
    assert!(!out.contains(s(env.tmp.path())), "no temp path leaks");
    assert!(!out.contains("/opt/rdm-build"), "no rdm-bin path leaks");
    assert!(!out.contains("/Users/"));
    assert!(!out.contains("sess-code") && !out.contains("wf_code001"));
    assert!(!out.contains("a-addressed"), "no agent id");
    assert!(items.iter().all(|i| i["finding"]["id"] != "f-localpath"));
    assert_eq!(header["skips"]["local-path"], 1);
}

#[test]
fn precision_rejects_agreement_only_flags() {
    let env = setup();
    fails(&env.run(&["--severity", "concern"]));
    fails(&env.run(&["--format", "json"]));
    fails(&env.run(&["--min-group-size", "2"]));
    let missing_bin = Command::new(measure_bin())
        .args([
            "mine-refuter-corpus",
            "--corpus",
            "precision",
            "--root",
            s(&env.archive),
            "--project",
            "rdm",
        ])
        .env("HOME", env.tmp.path())
        .stdin(Stdio::null())
        .output()
        .expect("runs");
    fails(&missing_bin);
}

fn committed_corpus_text() -> String {
    std::fs::read_to_string(fixture("refuter-precision/corpus.jsonl")).expect("committed corpus")
}

fn committed_corpus() -> (Value, Vec<Value>) {
    parse_corpus(&committed_corpus_text())
}

#[test]
fn committed_precision_corpus_header_matches_items() {
    let (header, items) = committed_corpus();
    assert_item_key_order(&committed_corpus_text());
    assert_eq!(header["corpus"], "refuter-precision");
    let counts = &header["counts"];
    assert_eq!(counts["items"], items.len());
    let (by_verdict, by_disposition) = tally(&items);
    assert_eq!(counts["byVerdict"], by_verdict);
    assert_eq!(counts["byDisposition"], by_disposition);
    assert!(counts["planModeSkipped"].is_u64());
    assert!(header["window"]["from"].is_string());
    assert!(header["window"]["to"].is_string());
    let skipped: u64 = header["skips"]
        .as_object()
        .expect("skips")
        .values()
        .map(|v| v.as_u64().expect("count"))
        .sum();
    assert_eq!(
        counts["items"].as_u64().expect("items")
            + counts["planModeSkipped"].as_u64().expect("plan")
            + skipped,
        counts["refuteRecords"].as_u64().expect("records")
    );
    for i in &items {
        assert_item_schema(i);
        let path = i["excerpt"]["path"].as_str().expect("excerpt path");
        assert!(!path.starts_with('/'), "{path} is repository-relative");
    }
}

#[test]
#[ignore = "needs every historical review head as a local object; CI's shallow clone has none of them"]
fn committed_precision_corpus_excerpts_match_git_show() {
    let (_, items) = committed_corpus();
    let root = repo_root();
    for i in &items {
        let head = i["head"].as_str().expect("head");
        let path = i["excerpt"]["path"].as_str().expect("path");
        let out = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["show", &format!("{head}:{path}")])
            .stdin(Stdio::null())
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git show {head}:{path}");
        let blob = String::from_utf8(out.stdout).expect("utf-8 blob");
        let text = i["excerpt"]["text"].as_str().expect("text");
        let lines: Vec<&str> = blob.split_inclusive('\n').collect();
        let found = (0..lines.len()).any(|start| {
            let mut acc = String::new();
            lines[start..].iter().any(|l| {
                acc.push_str(l);
                acc == text
            })
        });
        assert!(found, "{head}:{path}: excerpt is not a run of whole lines");
    }
}

// ---------------------------------------------------------------------------
// Generated archives: one run sidecar and its refute transcripts per case,
// under a neutral project slug mined with `--project-slug`.

const GEN_SLUG: &str = "-fixture-gen";
const GEN_SESSION: &str = "sess-gen";
/// 2026-12-10T10:53:20.000Z.
const T1: u64 = 1_796_900_000_000;
/// One hour after [`T1`].
const T2: u64 = T1 + 3_600_000;

fn finding(id: &str, extra: Value) -> Value {
    let mut f = json!({
        "id": id,
        "concern": format!("concern for {id}"),
        "severity": "concern",
        "confidence": 80,
        "what_fails": format!("what fails for {id}"),
        "why": "why it matters",
        "recommendation": "fix it",
    });
    for (k, v) in extra.as_object().expect("extra fields") {
        f[k] = v.clone();
    }
    f
}

const STANCE_CODE: &str = "Start from the stance: this is NOT a real issue unless the code proves otherwise. Read the actual cited location and its surrounding context before deciding.";

/// A refuter prompt: the finding block (or `body` verbatim) then `stance`.
fn refute_prompt(body: &str, stance: &str) -> String {
    format!(
        "You are a READ-ONLY refuter. Do not edit any files.\nA prior reviewer raised this correctness finding against phase/demo-roadmap/phase-1-demo:\n{body}\n{stance}\nReturn JSON matching the VERDICT schema: refuted (boolean), confidence (0-100), and rationale."
    )
}

fn code_prompt(f: &Value) -> String {
    refute_prompt(
        &serde_json::to_string_pretty(f).expect("finding json"),
        STANCE_CODE,
    )
}

/// A transcript: the prompt line (when given), then the verdict's
/// `StructuredOutput` line (when given).
fn transcript(agent: &str, prompt: Option<&str>, verdict: Option<Value>) -> String {
    let mut lines = Vec::new();
    if let Some(p) = prompt {
        lines.push(json!({
            "parentUuid": null, "isSidechain": true, "agentId": agent, "type": "user",
            "message": {"role": "user", "content": p},
            "timestamp": "2026-12-10T10:00:01.000Z",
        }));
    }
    if let Some(v) = verdict {
        lines.push(json!({
            "parentUuid": "u1", "isSidechain": true, "agentId": agent, "type": "assistant",
            "requestId": format!("req-{agent}"),
            "message": {
                "id": format!("msg-{agent}"), "role": "assistant", "model": "claude-opus-5-5",
                "content": [{"type": "tool_use", "id": format!("tu-{agent}"), "name": "StructuredOutput", "input": v}],
                "usage": {"input_tokens": 10, "output_tokens": 20, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0},
            },
            "timestamp": "2026-12-10T10:00:02.000Z",
        }));
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn verdict(refuted: bool) -> Value {
    json!({"refuted": refuted, "confidence": 85, "quote_ok": true, "inScope": true, "rationale": "Checked."})
}

/// One refute agent of a generated run (`transcript: None`: no file).
struct Agent {
    id: &'static str,
    label: String,
    transcript: Option<String>,
}

/// A code-mode refuter of `f` with the given verdict.
fn code_agent(id: &'static str, f: &Value, refuted: bool) -> Agent {
    Agent {
        id,
        label: format!("refute:code:{}", f["id"].as_str().expect("finding id")),
        transcript: Some(transcript(
            id,
            Some(&code_prompt(f)),
            Some(verdict(refuted)),
        )),
    }
}

/// Writes one review-workflow run sidecar and its agents' transcripts.
fn write_run(
    archive: &Path,
    run_id: &str,
    args: &Value,
    result: &Value,
    start: u64,
    agents: &[Agent],
) {
    let session = archive.join(GEN_SLUG).join(GEN_SESSION);
    let transcripts = session.join("subagents/workflows").join(run_id);
    std::fs::create_dir_all(session.join("workflows")).expect("mkdir workflows");
    std::fs::create_dir_all(&transcripts).expect("mkdir transcripts");
    let progress: Vec<Value> = agents
        .iter()
        .enumerate()
        .map(|(i, a)| {
            json!({
                "type": "workflow_agent", "index": i + 1, "label": a.label, "agentId": a.id,
                "model": "claude-opus-5-5", "state": "done", "tokens": 100,
            })
        })
        .collect();
    let sidecar = json!({
        "runId": run_id,
        "workflowName": "rdm-wf-review-refute-fix",
        "status": "completed",
        "args": args,
        "result": result,
        "startTime": start,
        "totalTokens": 100 * agents.len(),
        "workflowProgress": progress,
    });
    std::fs::write(
        session.join("workflows").join(format!("{run_id}.json")),
        sidecar.to_string(),
    )
    .expect("write sidecar");
    for a in agents {
        if let Some(t) = &a.transcript {
            std::fs::write(transcripts.join(format!("agent-{}.jsonl", a.id)), t)
                .expect("write transcript");
        }
    }
}

/// A mining environment over an empty generated archive, with one review
/// pinned to (base, head) carrying `comments`.
fn gen_env(comments: Vec<Value>) -> Env {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, base, head) = make_repo(tmp.path());
    let main = review(REVIEW_ID, &base, &head, comments);
    let (rdm, record) = fake_rdm(tmp.path(), &head, &[main]);
    let archive = tmp.path().join("gen-archive");
    std::fs::create_dir_all(&archive).expect("mkdir archive");
    Env {
        tmp,
        archive,
        repo,
        base,
        head,
        rdm,
        record,
    }
}

impl Env {
    /// The review workflow's args, pinned to this environment.
    fn code_args(&self) -> Value {
        json!({
            "mode": "code",
            "source": s(&self.repo),
            "base": self.base,
            "expectedHead": self.head,
            "verifyEffort": "high",
            "rdmBin": "/opt/rdm-build/target/debug/rdm",
            "project": "rdm",
        })
    }

    /// The workflow result's `source` pin (`base` overridable).
    fn pinned_result(&self, base: &str) -> Value {
        json!({"outcome": "rework", "source": {
            "item": "phase/demo-roadmap/phase-1-demo",
            "path": s(&self.repo),
            "base": base,
            "head": self.head,
        }})
    }

    /// Mines the generated archive.
    fn mine_gen(&self, extra: &[&str]) -> (Value, Vec<Value>) {
        let mut args = vec!["--project-slug", GEN_SLUG];
        args.extend_from_slice(extra);
        parse_corpus(&ok(&self.run(&args)))
    }
}

fn skip_total(header: &Value) -> u64 {
    header["skips"]
        .as_object()
        .expect("skips")
        .values()
        .map(|v| v.as_u64().expect("count"))
        .sum()
}

fn assert_accounting(header: &Value) {
    let counts = &header["counts"];
    assert_eq!(
        counts["items"].as_u64().expect("items")
            + counts["planModeSkipped"].as_u64().expect("plan")
            + skip_total(header),
        counts["refuteRecords"].as_u64().expect("records"),
        "items + planModeSkipped + skips == refuteRecords: {header}"
    );
}

#[test]
fn precision_counts_every_skip_reason_and_emits_an_open_disposition() {
    let env = gen_env(vec![comment(1, "open", None, "f-open")]);
    let lib = json!({"path": "src/lib.rs"});
    let open = finding("f-open", json!({"path": "src/lib.rs", "start_line": 4}));
    let no_path = finding(
        "f-nopath",
        json!({"location": "somewhere", "quote": "line 4"}),
    );
    let unavailable = finding(
        "f-unavail",
        json!({"path": "src/missing.rs", "start_line": 1}),
    );
    let no_anchor = finding(
        "f-noanchor",
        json!({"path": "src/lib.rs", "quote": "not in the file"}),
    );
    let valid = finding("f-valid", lib.clone());
    let refuters = vec![
        code_agent("a-open", &open, false),
        code_agent("a-nopath", &no_path, false),
        code_agent("a-unavail", &unavailable, false),
        code_agent("a-noanchor", &no_anchor, false),
        Agent {
            id: "a-unparse",
            label: "refute:code:f-unparse".to_owned(),
            transcript: Some(transcript(
                "a-unparse",
                Some(&refute_prompt(
                    "(the finding was not rendered)",
                    STANCE_CODE,
                )),
                Some(verdict(false)),
            )),
        },
        Agent {
            id: "a-nomode",
            label: "refute:other".to_owned(),
            transcript: Some(transcript(
                "a-nomode",
                Some(&refute_prompt(
                    &serde_json::to_string_pretty(&valid).expect("json"),
                    "Start from the stance: decide on the evidence.",
                )),
                Some(verdict(false)),
            )),
        },
        Agent {
            id: "a-noverdict",
            label: "refute:code:f-valid".to_owned(),
            transcript: Some(transcript("a-noverdict", Some(&code_prompt(&valid)), None)),
        },
        Agent {
            id: "a-notranscript",
            label: "refute:code:f-valid".to_owned(),
            transcript: None,
        },
        Agent {
            id: "a-noprompt",
            label: "refute:code:f-valid".to_owned(),
            transcript: Some(transcript("a-noprompt", None, Some(verdict(false)))),
        },
    ];
    write_run(
        &env.archive,
        "wf_skip001",
        &env.code_args(),
        &env.pinned_result(&env.base),
        T1,
        &refuters,
    );
    // A pin no review carries.
    write_run(
        &env.archive,
        "wf_skip002",
        &env.code_args(),
        &env.pinned_result(&"2".repeat(40)),
        T1,
        &[code_agent(
            "a-noreview",
            &finding("f-noreview", lib.clone()),
            false,
        )],
    );
    // No pin at all: neither result.source nor args.base/expectedHead.
    write_run(
        &env.archive,
        "wf_skip003",
        &json!({"mode": "code", "verifyEffort": "high"}),
        &json!({}),
        T1,
        &[code_agent("a-nopin", &finding("f-nopin", lib), false)],
    );

    let (header, items) = env.mine_gen(&[]);
    assert_eq!(
        header["skips"],
        json!({
            "excerpt-unavailable": 1,
            "no-excerpt-anchor": 1,
            "no-excerpt-path": 1,
            "no-prompt": 1,
            "no-review": 1,
            "no-source-pin": 1,
            "no-transcript": 1,
            "no-verdict": 1,
            "unparseable-finding": 1,
            "unrecoverable-mode": 1,
        })
    );
    assert_eq!(header["counts"]["refuteRecords"], 11);
    assert_eq!(header["counts"]["planModeSkipped"], 0);
    assert_eq!(header["counts"]["items"], 1);
    assert_accounting(&header);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["finding"]["id"], "f-open");
    assert_eq!(items[0]["disposition"], json!({"status": "open"}));
    assert_eq!(header["counts"]["byDisposition"]["open"], 1);
}

/// Two runs on the same pin: `wf_early` at [`T1`] pinned only through its
/// args (no `result.source`), `wf_late` at [`T2`] pinned through its result.
fn until_env() -> Env {
    let env = gen_env(vec![comment(1, "addressed", Some(APPLIED), "f-early")]);
    let early = finding("f-early", json!({"path": "src/lib.rs", "start_line": 8}));
    let late = finding("f-late", json!({"path": "src/lib.rs", "start_line": 20}));
    write_run(
        &env.archive,
        "wf_early",
        &env.code_args(),
        &json!({"outcome": "rework"}),
        T1,
        &[code_agent("a-early", &early, false)],
    );
    write_run(
        &env.archive,
        "wf_late",
        &env.code_args(),
        &env.pinned_result(&env.base),
        T2,
        &[code_agent("a-late", &late, true)],
    );
    env
}

fn finding_ids(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|i| i["finding"]["id"].as_str().expect("finding id"))
        .collect()
}

#[test]
fn precision_until_drops_runs_starting_after_it() {
    let env = until_env();
    let (all, items) = env.mine_gen(&[]);
    assert_eq!(finding_ids(&items), ["f-early", "f-late"]);
    assert_eq!(all["counts"]["refuteRecords"], 2);
    assert_eq!(all["window"]["until"], Value::Null);

    let until = "2026-12-10T11:00:00.000Z";
    let (header, items) = env.mine_gen(&["--until", until]);
    assert_eq!(finding_ids(&items), ["f-early"]);
    assert_eq!(header["counts"]["refuteRecords"], 1);
    assert_eq!(header["counts"]["items"], 1);
    assert_accounting(&header);
    assert_eq!(
        header["window"],
        json!({"from": "2026-12-10T10:53:20.000Z", "to": "2026-12-10T10:53:20.000Z", "until": until})
    );
}

#[test]
fn precision_pin_falls_back_to_args_without_result_source() {
    let env = until_env();
    let (_, items) = env.mine_gen(&[]);
    let early = item(&items, "f-early");
    assert_eq!(early["base"], env.base.as_str());
    assert_eq!(early["head"], env.head.as_str());
    assert_eq!(early["reviewId"], REVIEW_ID);
    assert_eq!(early["refuter"]["effort"], "high");
    // Excerpted at args.expectedHead, not the moved-on working tree.
    assert_eq!(early["excerpt"]["text"], expected_lines(&lib_rs(), 3, 13));
    assert_eq!(
        early["disposition"],
        json!({"status": "addressed", "appliedCommit": APPLIED})
    );
}
