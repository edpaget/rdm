//! `rdm-measure mine-refuter-corpus --corpus precision`: the refuter-precision
//! corpus miner, driven as a real child process over the checked-in
//! two-project `tests/fixtures/refuter-precision/mine-archive` (placeholders
//! substituted into a temp copy) and over archives generated case by case,
//! with temporary git repositories standing in for each project's checkout
//! and the `rdm-devtools-fixture` fake `rdm` answering review and document
//! reads per project from a scenario file. Nothing here reads a mined corpus.

mod measure_support;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use measure_support::{fails, fixture, git, measure, ok, repo_root, stderr};
use rdm_devtools::measure::jsjson::JsValue;
use rdm_devtools::measure::sidecar::slugify;
use serde_json::{Value, json};

const REVIEW_ID: &str = "2026-12-10-1100-aaaa";
const DECOY_REVIEW_ID: &str = "2026-12-10-1100-bbbb";
const PLAN_REVIEW_ID: &str = "2026-12-10-1200-cccc";
const PHASE_REVIEW_ID: &str = "2026-12-10-1200-dddd";
const BETA_REVIEW_ID: &str = "2026-12-10-1100-eeee";
const APPLIED: &str = "1111111111111111111111111111111111111111";
const PLAN_COMMIT: &str = "2222222222222222222222222222222222222222";
const PHASE_COMMIT: &str = "3333333333333333333333333333333333333333";
const PLAN_BODY: &str = "# Plan: demo\n\nStep one.\n";
const PHASE_BODY: &str = "# Phase 1: demo\n\nDo it.\n";

const CODE_KEYS: [&str; 14] = [
    "id",
    "project",
    "mode",
    "reviewId",
    "refuter",
    "dim",
    "target",
    "finding",
    "verdict",
    "disposition",
    "repository",
    "base",
    "head",
    "excerpt",
];
const PLAN_KEYS: [&str; 12] = [
    "id",
    "project",
    "mode",
    "reviewId",
    "refuter",
    "dim",
    "target",
    "finding",
    "verdict",
    "disposition",
    "document",
    "source",
];

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|a| (*a).to_owned()).collect()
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

/// A temp git repository pinned at (base, head).
struct Repo {
    path: PathBuf,
    base: String,
    head: String,
}

fn lib_rs(prefix: &str) -> String {
    (1..=30).map(|i| format!("{prefix} {i}\n")).collect()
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

/// A repository `<tmp>/<name>` with a base commit and a head commit adding
/// `src/lib.rs` (lines `<prefix> <n>`) and `rdm-core/x.rs`; the working tree
/// then moves on, so the miner must read the pinned head.
fn make_repo(tmp: &Path, name: &str, prefix: &str) -> Repo {
    let path = tmp.join(name);
    std::fs::create_dir_all(path.join("src")).expect("mkdir repo");
    std::fs::create_dir_all(path.join("rdm-core")).expect("mkdir");
    git(&path, &["init", "-q"]);
    std::fs::write(path.join("README"), "base\n").expect("write");
    git(&path, &["add", "README"]);
    git(&path, &["commit", "-q", "-m", "base"]);
    let base = git(&path, &["rev-parse", "HEAD"]);
    std::fs::write(path.join("src/lib.rs"), lib_rs(prefix)).expect("write");
    std::fs::write(path.join("rdm-core/x.rs"), x_rs()).expect("write");
    git(&path, &["add", "src/lib.rs", "rdm-core/x.rs"]);
    git(&path, &["commit", "-q", "-m", "head"]);
    let head = git(&path, &["rev-parse", "HEAD"]);
    std::fs::write(path.join("src/lib.rs"), "rewritten\n").expect("write");
    Repo { path, base, head }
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

/// The comment a review's persist script writes, and closes, for a finding
/// that did not survive.
fn dropped_comment(id: u64, disposition: &str, finding_id: &str) -> Value {
    let mut c = comment(id, "wont-fix", None, finding_id);
    c["body"] = json!(format!(
        "severity: concern\nconfidence: 60\nrefuted: false\nfinding-id: {finding_id}\ninScope: n/a\ndisposition: {disposition}\n\nThe finding text."
    ));
    c
}

/// The comment a code review's persist script writes, and closes, for a claim
/// its refuter found untrue.
fn not_reproduced_comment(id: u64, finding_id: &str) -> Value {
    let mut c = comment(id, "wont-fix", None, finding_id);
    c["body"] = json!(format!(
        "kind: defect\nverdict: not-reproduced\ndimension: correctness\nfinding-id: {finding_id}\nanchor: wholeDocumentIntended\ndisposition: not-reproduced\n\nThe finding text."
    ));
    c
}

fn code_review(id: &str, base: &str, head: &str, comments: Vec<Value>) -> Value {
    json!({
        "id": id,
        "author": "fixture",
        "target": {"kind": "change", "head": head, "base": base, "ref": format!("change/{head}")},
        "state": "addressed",
        "verdict": "request-changes",
        "created": "2026-12-10T11:00:00.000000Z",
        "created_commit": "4444444444444444444444444444444444444444",
        "comments": comments,
    })
}

fn doc_review(id: &str, on: &str, commit: Option<&str>, comments: Vec<Value>) -> Value {
    let mut r = json!({
        "id": id,
        "author": "fixture",
        "target": {"kind": on.split('/').next(), "ref": on},
        "state": "addressed",
        "verdict": "request-changes",
        "created": "2026-12-10T12:00:00.000000Z",
        "comments": comments,
    });
    if let Some(c) = commit {
        r["created_commit"] = json!(c);
    }
    r
}

/// One project's scenario: `review list` per ref, `review show` for every
/// listed review, and documents keyed `<ref>@<commit>`.
fn project(lists: &[(String, Vec<Value>)], documents: Value) -> Value {
    project_hiding(lists, documents, &[])
}

/// [`project`], except `review show` fails for the `unshowable` review ids
/// although `review list` still lists them.
fn project_hiding(lists: &[(String, Vec<Value>)], documents: Value, unshowable: &[&str]) -> Value {
    let mut show = serde_json::Map::new();
    let mut list = serde_json::Map::new();
    for (on, reviews) in lists {
        for r in reviews {
            let id = r["id"].as_str().expect("review id");
            if !unshowable.contains(&id) {
                show.insert(id.to_owned(), r.clone());
            }
        }
        list.insert(on.clone(), json!(reviews));
    }
    json!({"reviewList": list, "reviewShow": show, "documents": documents})
}

/// The fake `rdm` and its call-record path.
fn fake_rdm(tmp: &Path, projects: Value) -> (PathBuf, PathBuf) {
    let bin_dir = tmp.join("bin");
    std::fs::create_dir_all(&bin_dir).expect("mkdir bin");
    let rdm = bin_dir.join("rdm");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_rdm-devtools-fixture"), &rdm).expect("symlink");
    let record = tmp.join("rdm-calls.jsonl");
    let scenario = json!({"record": s(&record), "projects": projects});
    std::fs::write(bin_dir.join("rdm.scenario.json"), scenario.to_string()).expect("scenario");
    (rdm, record)
}

/// One isolated mining environment.
struct Env {
    tmp: tempfile::TempDir,
    archive: PathBuf,
    alpha: Repo,
    beta: Repo,
    rdm: PathBuf,
    record: PathBuf,
}

/// The checked-in two-project archive: `alpha` (code run + implementation
/// plan run) and `beta` (code run + roadmap-scope plan run).
fn setup() -> Env {
    let tmp = tempfile::tempdir().expect("tempdir");
    let alpha = make_repo(tmp.path(), "repo", "line");
    let beta = make_repo(tmp.path(), "repo-beta", "beta");
    let main = code_review(
        REVIEW_ID,
        &alpha.base,
        &alpha.head,
        vec![
            comment(1, "addressed", Some(APPLIED), "f-addressed"),
            comment(2, "wont-fix", None, "f-wontfix"),
            comment(3, "addressed", Some(APPLIED), "f-other"),
            dropped_comment(4, "below-floor", "f-unpersisted"),
        ],
    );
    let decoy = code_review(DECOY_REVIEW_ID, &"0".repeat(40), &alpha.head, vec![]);
    let plan = doc_review(
        PLAN_REVIEW_ID,
        "plan/demo-plan",
        Some(PLAN_COMMIT),
        vec![
            comment(1, "addressed", Some(APPLIED), "p-0"),
            comment(2, "open", None, "p-1"),
        ],
    );
    let beta_code = code_review(
        BETA_REVIEW_ID,
        &beta.base,
        &beta.head,
        vec![comment(1, "addressed", Some(APPLIED), "f-foreign")],
    );
    let phase = doc_review(
        PHASE_REVIEW_ID,
        "phase/demo-roadmap/phase-1-demo",
        Some(PHASE_COMMIT),
        vec![comment(1, "wont-fix", None, "ph-0")],
    );
    let (rdm, record) = fake_rdm(
        tmp.path(),
        json!({
            "alpha": project(
                &[
                    (format!("change/{}", alpha.head), vec![main, decoy]),
                    ("plan/demo-plan".to_owned(), vec![plan]),
                ],
                json!({format!("plan/demo-plan@{PLAN_COMMIT}"): {"body": PLAN_BODY, "revision": PLAN_COMMIT}}),
            ),
            "beta": project(
                &[
                    (format!("change/{}", beta.head), vec![beta_code]),
                    ("phase/demo-roadmap/phase-1-demo".to_owned(), vec![phase]),
                ],
                json!({format!("phase/demo-roadmap/phase-1-demo@{PHASE_COMMIT}"): {"body": PHASE_BODY, "revision": PHASE_COMMIT}}),
            ),
        }),
    );
    let archive = tmp.path().join("archive");
    copy_substituted(
        &fixture("refuter-precision/mine-archive"),
        &archive,
        &[
            ("{{BASE}}", &alpha.base),
            ("{{HEAD}}", &alpha.head),
            ("{{SOURCE}}", s(&alpha.path)),
            ("{{BASE_B}}", &beta.base),
            ("{{HEAD_B}}", &beta.head),
            ("{{SOURCE_B}}", s(&beta.path)),
            ("{{RDM_BIN}}", "/opt/rdm-build/target/debug/rdm"),
        ],
    );
    Env {
        tmp,
        archive,
        alpha,
        beta,
        rdm,
        record,
    }
}

impl Env {
    fn run_on(&self, root: &Path, extra: &[&str]) -> Output {
        measure()
            .args([
                "mine-refuter-corpus",
                "--corpus",
                "precision",
                "--root",
                s(root),
                "--rdm-bin",
                s(&self.rdm),
            ])
            .args(extra)
            .current_dir(repo_root())
            .env("HOME", self.tmp.path())
            .stdin(Stdio::null())
            .output()
            .expect("rdm-measure runs")
    }

    fn run(&self, extra: &[&str]) -> Output {
        self.run_on(&self.archive, extra)
    }

    /// Mines to stdout; returns (header, items).
    fn mine(&self, extra: &[&str]) -> (Value, Vec<Value>) {
        parse_corpus(&ok(&self.run(extra)))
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

    fn repo_of(&self, project: &str) -> &Repo {
        if project == "beta" {
            &self.beta
        } else {
            &self.alpha
        }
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

fn finding_ids(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|i| i["finding"]["id"].as_str().expect("finding id"))
        .collect()
}

/// The header group for `(project, mode)`.
fn group<'a>(header: &'a Value, project: Option<&str>, mode: Option<&str>) -> &'a Value {
    header["counts"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .find(|g| g["project"].as_str() == project && g["mode"].as_str() == mode)
        .unwrap_or_else(|| panic!("no group ({project:?}, {mode:?}) in {header}"))
}

fn skip_total(g: &Value) -> u64 {
    g["skips"]
        .as_object()
        .expect("skips")
        .values()
        .map(|v| v.as_u64().expect("count"))
        .sum()
}

/// `items + Σ skips == refuteRecords` in every group and in the totals.
fn assert_accounting(header: &Value) {
    let groups = header["counts"]["groups"].as_array().expect("groups");
    for g in groups.iter().chain([&header["counts"]["totals"]]) {
        assert_eq!(
            g["items"].as_u64().expect("items") + skip_total(g),
            g["refuteRecords"].as_u64().expect("records"),
            "items + skips == refuteRecords: {g}"
        );
    }
    let sum = |k: &str| -> u64 { groups.iter().map(|g| g[k].as_u64().expect("count")).sum() };
    assert_eq!(
        sum("refuteRecords"),
        header["counts"]["totals"]["refuteRecords"]
    );
    assert_eq!(sum("items"), header["counts"]["totals"]["items"]);
}

// ---------------------------------------------------------------------------
// The checked-in two-project archive.

#[test]
fn precision_mine_emits_one_item_per_refute_record_of_every_project_in_both_modes() {
    let env = setup();
    let (header, items) = env.mine(&[]);
    assert_eq!(
        header["projectSlugs"],
        json!({"include": [], "exclude": []})
    );
    assert_eq!(header["counts"]["totals"]["refuteRecords"], 9);
    assert_eq!(
        finding_ids(&items),
        [
            "f-foreign",
            "ph-0",
            "f-addressed",
            "f-localpath",
            "f-refuted",
            "f-unpersisted",
            "f-wontfix",
            "p-0",
            "p-1"
        ]
    );
    let pm = |i: &Value| {
        (
            i["project"].as_str().expect("project").to_owned(),
            i["mode"].as_str().expect("mode").to_owned(),
        )
    };
    let groups: BTreeSet<(String, String)> = items.iter().map(pm).collect();
    assert_eq!(
        groups,
        [
            ("alpha", "code"),
            ("alpha", "plan"),
            ("beta", "code"),
            ("beta", "plan")
        ]
        .iter()
        .map(|(p, m)| ((*p).to_owned(), (*m).to_owned()))
        .collect()
    );
    for i in &items {
        assert!(i["finding"].is_object());
        assert!(i["verdict"]["refuted"].is_boolean());
        assert!(i["verdict"]["confidence"].is_number());
        assert!(i["verdict"]["rationale"].is_string());
        assert_eq!(i["refuter"]["effort"], "high");
        assert!(i["reviewId"].is_string());
        assert!(i.get("disposition").is_some());
        let id = i["id"].as_str().expect("id");
        assert!(id.starts_with("wf_") && id.contains("/a-"), "{id}");
    }
    assert_eq!(item(&items, "f-addressed")["id"], "wf_code001/a-addressed");
    assert_eq!(
        item(&items, "f-wontfix")["refuter"]["model"],
        "claude-fable-5-2"
    );
    assert_eq!(
        item(&items, "f-addressed")["refuter"]["model"],
        "claude-opus-5-5"
    );
    assert_eq!(item(&items, "f-refuted")["verdict"]["refuted"], true);
    assert_eq!(item(&items, "f-addressed")["verdict"]["inScope"], true);
    assert_eq!(item(&items, "p-1")["verdict"]["inScope"], false);
    assert_eq!(
        item(&items, "ph-0")["verdict"]["inScope"],
        Value::Null,
        "a verdict without inScope records null"
    );
    assert_eq!(
        item(&items, "f-addressed")["dim"],
        json!({"key": "correctness"})
    );
    assert_eq!(item(&items, "p-1")["dim"], json!({"key": "restraint"}));
    assert!(
        item(&items, "p-0")["target"]
            .as_str()
            .expect("target")
            .starts_with("plan/demo-plan\n")
    );
    assert_accounting(&header);
}

#[test]
fn precision_reads_the_computed_task_after_a_user_request_relay() {
    let env = setup();
    let (_, items) = env.mine(&[]);
    let relayed = item(&items, "p-1");
    assert_eq!(relayed["mode"], "plan");
    assert_eq!(relayed["verdict"]["rationale"], "Holds after the relay.");
    assert_eq!(relayed["document"]["ref"], "plan/demo-plan");
}

#[test]
fn precision_item_fields_are_exactly_the_schema() {
    let env = setup();
    let out = ok(&env.run(&[]));
    let (_, items) = parse_corpus(&out);
    for line in out.lines().skip(1) {
        let v = JsValue::parse(line).expect("item line");
        let top: Vec<&String> = v.as_object().expect("item object").keys().collect();
        let expected: &[&str] = if v.get("mode").and_then(JsValue::as_str) == Some("code") {
            &CODE_KEYS
        } else {
            &PLAN_KEYS
        };
        assert_eq!(top, expected.iter().collect::<Vec<_>>(), "key order");
        let verdict: Vec<&String> = v
            .get("verdict")
            .and_then(JsValue::as_object)
            .expect("verdict")
            .keys()
            .collect();
        assert_eq!(verdict, ["refuted", "inScope", "confidence", "rationale"]);
    }
    for i in &items {
        assert_eq!(keys(&i["refuter"]), set(&["model", "effort"]));
        if i["mode"] == "code" {
            assert_eq!(
                keys(&i["excerpt"]),
                set(&["path", "startLine", "endLine", "text"])
            );
        } else {
            assert_eq!(keys(&i["document"]), set(&["ref", "commit", "text"]));
            assert!(i["source"].is_null() || keys(&i["source"]) == set(&["path", "base", "head"]));
        }
    }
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
    let (_, items) = env.mine(&[]);
    let code: Vec<&Value> = items.iter().filter(|i| i["mode"] == "code").collect();
    assert_eq!(code.len(), 6);
    for i in &code {
        let repo = env.repo_of(i["project"].as_str().expect("project"));
        assert_eq!(i["repository"], s(&repo.path));
        assert_eq!(i["base"], repo.base.as_str());
        assert_eq!(i["head"], repo.head.as_str());
        let path = i["excerpt"]["path"].as_str().expect("excerpt path");
        assert!(!path.starts_with('/'), "{path} is repository-relative");
        let blob = git(&repo.path, &["show", &format!("{}:{path}", repo.head)]) + "\n";
        let first = i["excerpt"]["startLine"].as_u64().expect("start") as usize;
        let last = i["excerpt"]["endLine"].as_u64().expect("end") as usize;
        assert_eq!(i["excerpt"]["text"], expected_lines(&blob, first, last));
    }
    let range = |id: &str| {
        let e = &item(&items, id)["excerpt"];
        (e["startLine"].clone(), e["endLine"].clone())
    };
    assert_eq!(
        range("f-addressed"),
        (json!(10), json!(12)),
        "start_line..=end_line"
    );
    assert_eq!(range("f-refuted"), (json!(20), json!(25)));
    assert_eq!(range("f-unpersisted"), (json!(2), json!(2)));
    assert_eq!(range("f-wontfix"), (json!(9), json!(9)), "the quote's span");
    assert_eq!(
        item(&items, "f-wontfix")["excerpt"]["text"],
        "    let needle = 42;\n"
    );
    assert_eq!(
        item(&items, "f-addressed")["excerpt"]["text"],
        "line 10\nline 11\nline 12\n"
    );
    // Per-project resolution: the same path and lines differ by project.
    assert_eq!(
        item(&items, "f-foreign")["excerpt"]["text"],
        "beta 1\nbeta 2\n"
    );
}

#[test]
fn precision_keeps_findings_verbatim_and_relativises_only_the_excerpt_path() {
    let env = setup();
    let (_, items) = env.mine(&[]);
    let src = s(&env.alpha.path);
    let local = item(&items, "f-localpath");
    assert_eq!(local["finding"]["path"], format!("{src}/src/lib.rs"));
    assert_eq!(local["excerpt"]["path"], "src/lib.rs");
    assert_eq!(local["excerpt"]["text"], "line 3\n");
    assert_eq!(
        local["verdict"]["rationale"],
        "Compared against /Users/example/elsewhere/lib.rs."
    );
    let wontfix = item(&items, "f-wontfix");
    assert_eq!(
        wontfix["finding"]["location"],
        format!("{src}/rdm-core/x.rs (needle)")
    );
    assert_eq!(wontfix["excerpt"]["path"], "rdm-core/x.rs");
    assert_eq!(
        wontfix["verdict"]["rationale"],
        format!(
            "Holds in {src}; see {src}/rdm-core/x.rs and `/opt/rdm-build/target/debug/rdm review source`."
        )
    );
}

#[test]
fn plan_item_carries_document_ref_commit_and_rdm_show_at_text() {
    let env = setup();
    let (_, items) = env.mine(&[]);
    let plan = item(&items, "p-0");
    assert_eq!(plan["reviewId"], PLAN_REVIEW_ID);
    assert_eq!(
        plan["document"],
        json!({"ref": "plan/demo-plan", "commit": PLAN_COMMIT, "text": PLAN_BODY})
    );
    assert_eq!(
        plan["source"],
        json!({"path": s(&env.alpha.path), "base": env.alpha.base, "head": env.alpha.head})
    );
    let phase = item(&items, "ph-0");
    assert_eq!(phase["project"], "beta");
    assert_eq!(phase["reviewId"], PHASE_REVIEW_ID);
    assert_eq!(
        phase["document"],
        json!({"ref": "phase/demo-roadmap/phase-1-demo", "commit": PHASE_COMMIT, "text": PHASE_BODY})
    );
    assert_eq!(
        phase["source"],
        Value::Null,
        "a roadmap-scope run has no pin"
    );
    let calls = env.calls();
    for want in [
        strings(&[
            "plan",
            "show",
            "demo-plan",
            "--at",
            PLAN_COMMIT,
            "--format",
            "json",
            "--project",
            "alpha",
        ]),
        strings(&[
            "phase",
            "show",
            "phase-1-demo",
            "--roadmap",
            "demo-roadmap",
            "--at",
            PHASE_COMMIT,
            "--format",
            "json",
            "--project",
            "beta",
        ]),
    ] {
        assert!(calls.contains(&want), "{want:?} in {calls:?}");
        assert_eq!(calls.iter().filter(|c| **c == want).count(), 1, "memoised");
    }
}

#[test]
fn survived_items_carry_disposition_from_rdm_review_show() {
    let env = setup();
    let (_, items) = env.mine(&[]);
    let addressed = json!({"status": "addressed", "appliedCommit": APPLIED});
    assert_eq!(item(&items, "f-addressed")["disposition"], addressed);
    assert_eq!(
        item(&items, "f-wontfix")["disposition"],
        json!({"status": "wont-fix"})
    );
    // One has no comment; the other's was closed by the persist script, so no
    // reviewer said anything about either.
    for id in ["f-localpath", "f-unpersisted"] {
        assert_eq!(
            item(&items, id)["disposition"],
            json!({"status": "unpersisted"}),
            "{id}"
        );
    }
    assert_eq!(item(&items, "f-refuted")["disposition"], Value::Null);
    assert_eq!(item(&items, "p-0")["disposition"], addressed);
    assert_eq!(
        item(&items, "p-1")["disposition"],
        json!({"status": "open"})
    );
    assert_eq!(item(&items, "f-foreign")["disposition"], addressed);
    assert_eq!(
        item(&items, "ph-0")["disposition"],
        json!({"status": "wont-fix"})
    );

    let calls = env.calls();
    let code_list = strings(&[
        "review",
        "list",
        "--on",
        &format!("change/{}", env.alpha.head),
        "--format",
        "json",
        "--project",
        "alpha",
    ]);
    let plan_list = strings(&[
        "review",
        "list",
        "--on",
        "plan/demo-plan",
        "--format",
        "json",
        "--project",
        "alpha",
    ]);
    let beta_show = strings(&[
        "review",
        "show",
        BETA_REVIEW_ID,
        "--format",
        "json",
        "--project",
        "beta",
    ]);
    let alpha_show = strings(&[
        "review",
        "show",
        REVIEW_ID,
        "--format",
        "json",
        "--project",
        "alpha",
    ]);
    for want in [&code_list, &plan_list, &beta_show, &alpha_show] {
        assert!(calls.contains(want), "{want:?} in {calls:?}");
        // Memoised: one list per (project, ref), one show per review.
        assert_eq!(calls.iter().filter(|c| c == &want).count(), 1, "{want:?}");
    }
}

fn tally(items: &[&Value]) -> Value {
    let count = |f: &dyn Fn(&Value) -> bool| items.iter().filter(|i| f(i)).count();
    let refuted = count(&|i| i["verdict"]["refuted"] == true);
    json!({
        "items": items.len(),
        "byVerdict": {"survived": items.len() - refuted, "refuted": refuted},
        "byInScope": {
            "true": count(&|i| i["verdict"]["inScope"] == true),
            "false": count(&|i| i["verdict"]["inScope"] == false),
            "unknown": count(&|i| i["verdict"]["inScope"].is_null()),
        },
        "byDisposition": {
            "addressed": count(&|i| i["disposition"]["status"] == "addressed"),
            "wont-fix": count(&|i| i["disposition"]["status"] == "wont-fix"),
            "open": count(&|i| i["disposition"]["status"] == "open"),
            "unpersisted": count(&|i| i["disposition"]["status"] == "unpersisted"),
            "none": count(&|i| i["disposition"].is_null()),
        },
    })
}

fn assert_tallies(g: &Value, items: &[&Value]) {
    let want = tally(items);
    for k in ["items", "byVerdict", "byInScope", "byDisposition"] {
        assert_eq!(g[k], want[k], "{k} of {g}");
    }
}

#[test]
fn precision_header_records_counts_and_window() {
    let env = setup();
    let (header, items) = env.mine(&[]);
    assert_eq!(header["instrument"], "rdm-measure mine-refuter-corpus");
    assert_eq!(header["corpus"], "refuter-precision");
    assert_eq!(header["schemaVersion"], 2);
    assert_eq!(
        header["window"],
        json!({"from": "2026-12-10T10:53:20.000Z", "to": "2026-12-10T11:53:20.000Z", "until": null})
    );
    let all: Vec<&Value> = items.iter().collect();
    assert_tallies(&header["counts"]["totals"], &all);
    assert_eq!(header["counts"]["totals"]["skips"], json!({}));
    let order: Vec<(Value, Value)> = header["counts"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|g| (g["project"].clone(), g["mode"].clone()))
        .collect();
    assert_eq!(
        order,
        [
            (json!("alpha"), json!("code")),
            (json!("alpha"), json!("plan")),
            (json!("beta"), json!("code")),
            (json!("beta"), json!("plan")),
        ]
    );
    for g in header["counts"]["groups"].as_array().expect("groups") {
        let mine: Vec<&Value> = items
            .iter()
            .filter(|i| i["project"] == g["project"] && i["mode"] == g["mode"])
            .collect();
        assert_tallies(g, &mine);
    }
    assert_eq!(
        group(&header, Some("alpha"), Some("code"))["byDisposition"]["unpersisted"],
        2
    );
    assert_eq!(
        group(&header, Some("beta"), Some("plan"))["byInScope"]["unknown"],
        1
    );
    assert_accounting(&header);
}

#[test]
fn precision_remine_is_byte_identical() {
    let env = setup();
    let a = env.tmp.path().join("a.jsonl");
    let b = env.tmp.path().join("b.jsonl");
    ok(&env.run(&["--out", s(&a)]));
    ok(&env.run(&["--out", s(&b)]));
    let first = std::fs::read(&a).expect("first");
    assert!(first.len() > 1000, "a non-trivial corpus");
    assert_eq!(first, std::fs::read(&b).expect("second"));
}

#[test]
fn mining_the_archive_matches_mining_the_projects_root() {
    let env = setup();
    let archive = env.tmp.path().join("transcript-archive");
    let archived = measure()
        .args([
            "archive-transcripts",
            "--from",
            s(&env.archive),
            "--to",
            s(&archive),
        ])
        .env("HOME", env.tmp.path())
        .stdin(Stdio::null())
        .output()
        .expect("archive runs");
    ok(&archived);
    let direct = ok(&env.run(&[]));
    let from_archive = ok(&env.run_on(&archive, &[]));
    assert!(parse_corpus(&direct).1.len() == 9);
    assert_eq!(direct, from_archive);
}

#[test]
fn precision_rejects_agreement_only_flags() {
    let env = setup();
    fails(&env.run(&["--severity", "concern"]));
    fails(&env.run(&["--format", "json"]));
    fails(&env.run(&["--min-group-size", "2"]));
    fails(&env.run(&["--project", "alpha"]));
    fails(&env.run(&["--repo", s(&env.alpha.path)]));
    let missing_bin = measure()
        .args([
            "mine-refuter-corpus",
            "--corpus",
            "precision",
            "--root",
            s(&env.archive),
        ])
        .env("HOME", env.tmp.path())
        .stdin(Stdio::null())
        .output()
        .expect("runs");
    let e = fails(&missing_bin);
    assert!(e.contains("--rdm-bin"), "{e}");
}

#[test]
fn agreement_rejects_precision_only_flags() {
    let env = setup();
    let agreement = |extra: &[&str]| {
        measure()
            .args(["mine-refuter-corpus", "--root", s(&env.archive)])
            .args(extra)
            .env("HOME", env.tmp.path())
            .stdin(Stdio::null())
            .output()
            .expect("runs")
    };
    for extra in [
        &["--exclude-project-slug", "-fixture-other"][..],
        &["--fallback-project", "-fixture-rdm=alpha"],
        &["--rdm-bin", s(&env.rdm)],
    ] {
        let e = fails(&agreement(extra));
        assert!(e.contains("only to --corpus precision"), "{e}");
    }
    let e = fails(&env.run(&[
        "--fallback-project",
        "-fixture-rdm=alpha",
        "--fallback-project",
        "-fixture-rdm=beta",
    ]));
    assert!(e.contains("more than once"), "{e}");
}

// ---------------------------------------------------------------------------
// Generated archives: one run sidecar and its refute transcripts per case.

const GEN_SLUG: &str = "-fixture-gen";
const GEN_SESSION: &str = "sess-gen";
const CODE_WORKFLOW: &str = "rdm-wf-review-refute-fix";
const PLAN_WORKFLOW: &str = "rdm-wf-plan-review";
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
const STANCE_PLAN: &str = "Start from the stance: this is NOT a real issue unless the plan proves otherwise. Read the actual cited location and its surrounding context before deciding.";

/// A refuter prompt against `target`: the finding block (or `body`
/// verbatim) then `stance`.
fn refute_prompt_on(target: &str, body: &str, stance: &str) -> String {
    format!(
        "You are a READ-ONLY refuter. Do not edit any files.\nA prior reviewer raised this correctness finding against {target}:\n{body}\n{stance}\nReturn JSON matching the VERDICT schema: refuted (boolean), confidence (0-100), and rationale."
    )
}

fn refute_prompt(body: &str, stance: &str) -> String {
    refute_prompt_on("phase/demo-roadmap/phase-1-demo", body, stance)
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

/// A plan-mode refuter of `f` against `target`.
fn plan_agent(id: &'static str, target: &str, f: &Value) -> Agent {
    Agent {
        id,
        label: format!("refute:plan:{}", f["id"].as_str().expect("finding id")),
        transcript: Some(transcript(
            id,
            Some(&refute_prompt_on(
                target,
                &serde_json::to_string_pretty(f).expect("finding json"),
                STANCE_PLAN,
            )),
            Some(verdict(false)),
        )),
    }
}

/// Where a generated run lives and what produced it.
struct At<'a> {
    slug: &'a str,
    session: &'a str,
    workflow: &'a str,
}

const GEN: At<'static> = At {
    slug: GEN_SLUG,
    session: GEN_SESSION,
    workflow: CODE_WORKFLOW,
};

/// Writes one run sidecar and its agents' transcripts.
fn write_run_at(
    archive: &Path,
    at: &At<'_>,
    run_id: &str,
    args: &Value,
    result: &Value,
    start: u64,
    agents: &[Agent],
) {
    let session = archive.join(at.slug).join(at.session);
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
        "workflowName": at.workflow,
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

fn write_run(
    archive: &Path,
    run_id: &str,
    args: &Value,
    result: &Value,
    start: u64,
    agents: &[Agent],
) {
    write_run_at(archive, &GEN, run_id, args, result, start, agents);
}

/// Extra `review list` answers for `alpha`, built from its repository.
type ExtraLists<'a> = &'a dyn Fn(&Repo) -> Vec<(String, Vec<Value>)>;

/// A mining environment over an empty generated archive; `alpha` knows one
/// review pinned to the alpha repo's (base, head) carrying `comments`, plus
/// `extra` lists; `beta` knows one review on the same pin, with no comments.
fn gen_env_with(comments: Vec<Value>, extra: ExtraLists<'_>) -> Env {
    gen_env_hiding(comments, extra, &[])
}

/// [`gen_env_with`], with `alpha`'s `review show` failing for the
/// `unshowable` review ids.
fn gen_env_hiding(comments: Vec<Value>, extra: ExtraLists<'_>, unshowable: &[&str]) -> Env {
    let tmp = tempfile::tempdir().expect("tempdir");
    let alpha = make_repo(tmp.path(), "repo", "line");
    let beta = make_repo(tmp.path(), "repo-b", "beta");
    let mut lists = vec![(
        format!("change/{}", alpha.head),
        vec![code_review(REVIEW_ID, &alpha.base, &alpha.head, comments)],
    )];
    lists.extend(extra(&alpha));
    let (rdm, record) = fake_rdm(
        tmp.path(),
        json!({
            "alpha": project_hiding(&lists, json!({}), unshowable),
            "beta": project(
                &[(
                    format!("change/{}", alpha.head),
                    vec![code_review(BETA_REVIEW_ID, &alpha.base, &alpha.head, vec![])],
                )],
                json!({}),
            ),
        }),
    );
    let archive = tmp.path().join("gen-archive");
    std::fs::create_dir_all(&archive).expect("mkdir archive");
    Env {
        tmp,
        archive,
        alpha,
        beta,
        rdm,
        record,
    }
}

fn gen_env(comments: Vec<Value>) -> Env {
    gen_env_with(comments, &|_| Vec::new())
}

impl Env {
    /// The review workflow's args, pinned to the alpha repository.
    fn code_args(&self) -> Value {
        json!({
            "mode": "code",
            "source": s(&self.alpha.path),
            "base": self.alpha.base,
            "expectedHead": self.alpha.head,
            "verifyEffort": "high",
            "rdmBin": "/opt/rdm-build/target/debug/rdm",
            "project": "alpha",
        })
    }

    /// [`Env::code_args`] with `key` replaced (`Value::Null`: removed).
    fn code_args_with(&self, key: &str, value: Value) -> Value {
        let mut a = self.code_args();
        if value.is_null() {
            a.as_object_mut().expect("args").remove(key);
        } else {
            a[key] = value;
        }
        a
    }

    /// The workflow result's `source` pin.
    fn pinned_result(&self, base: &str) -> Value {
        self.pinned_result_at(s(&self.alpha.path), base, &self.alpha.head)
    }

    fn pinned_result_at(&self, path: &str, base: &str, head: &str) -> Value {
        json!({"outcome": "rework", "source": {
            "item": "phase/demo-roadmap/phase-1-demo",
            "path": path,
            "base": base,
            "head": head,
        }})
    }
}

/// The skip-reason names, as the module documents them.
const ALL_SKIP_REASONS: [&str; 18] = [
    "bundled-verdicts",
    "document-unavailable",
    "excerpt-unavailable",
    "head-unavailable",
    "no-document-ref",
    "no-excerpt-anchor",
    "no-excerpt-path",
    "no-project",
    "no-prompt",
    "no-repository",
    "no-review",
    "no-review-commit",
    "no-source-pin",
    "no-transcript",
    "no-verdict",
    "review-unavailable",
    "unparseable-finding",
    "unrecoverable-mode",
];

#[test]
#[allow(clippy::too_many_lines)]
fn precision_counts_every_skip_reason_and_emits_an_open_disposition() {
    let missing_head = "3".repeat(40);
    let env = gen_env_with(vec![comment(1, "open", None, "f-open")], &|alpha| {
        vec![
            // A review on a head the repository does not hold.
            (
                format!("change/{missing_head}"),
                vec![code_review(
                    "2026-12-10-1100-ffff",
                    &alpha.base,
                    &missing_head,
                    vec![],
                )],
            ),
            (
                "plan/no-commit".to_owned(),
                vec![doc_review(
                    "2026-12-10-1200-0001",
                    "plan/no-commit",
                    None,
                    vec![],
                )],
            ),
            (
                "plan/no-doc".to_owned(),
                vec![doc_review(
                    "2026-12-10-1200-0002",
                    "plan/no-doc",
                    Some(PLAN_COMMIT),
                    vec![],
                )],
            ),
        ]
    });

    let lib = json!({"path": "src/lib.rs"});
    let open = finding("f-open", json!({"path": "src/lib.rs", "start_line": 4}));
    let valid = finding("f-valid", json!({"path": "src/lib.rs", "start_line": 1}));
    let refuters = vec![
        code_agent("a-open", &open, false),
        code_agent(
            "a-nopath",
            &finding(
                "f-nopath",
                json!({"location": "somewhere", "quote": "line 4"}),
            ),
            false,
        ),
        code_agent(
            "a-unavail",
            &finding(
                "f-unavail",
                json!({"path": "src/missing.rs", "start_line": 1}),
            ),
            false,
        ),
        code_agent(
            "a-noanchor",
            &finding(
                "f-noanchor",
                json!({"path": "src/lib.rs", "quote": "not in the file", "start_line": 99}),
            ),
            false,
        ),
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
        // A code review's refuter that graded two findings in one reply.
        Agent {
            id: "a-bundled",
            label: "refute:code:c0+c1".to_owned(),
            transcript: Some(transcript(
                "a-bundled",
                Some("You are the refuter of a code review who runs things."),
                Some(json!({"verdicts": [
                    {"finding": "c0", "verdict": "confirmed", "found": "it fails"},
                    {"finding": "c1", "verdict": "not-reproduced", "found": "it passes"},
                ]})),
            )),
        },
    ];
    let pinned = env.pinned_result(&env.alpha.base);
    write_run(
        &env.archive,
        "wf_skip001",
        &env.code_args(),
        &pinned,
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
        &json!({"mode": "code", "verifyEffort": "high", "project": "alpha"}),
        &json!({}),
        T1,
        &[code_agent(
            "a-nopin",
            &finding("f-nopin", lib.clone()),
            false,
        )],
    );
    // No recorded project and no --fallback-project.
    write_run(
        &env.archive,
        "wf_skip004",
        &env.code_args_with("project", Value::Null),
        &pinned,
        T1,
        &[code_agent("a-noproject", &valid, false)],
    );
    // No mode anywhere: a mode-less label, no args.mode, the code workflow,
    // and a prompt whose stance names no mode.
    write_run(
        &env.archive,
        "wf_skip005",
        &env.code_args_with("mode", Value::Null),
        &pinned,
        T1,
        &[Agent {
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
        }],
    );
    // A project the plan repo does not know.
    write_run(
        &env.archive,
        "wf_skip006",
        &env.code_args_with("project", json!("gamma")),
        &pinned,
        T1,
        &[code_agent("a-unknownproject", &valid, false)],
    );
    // A source with no checkout and no `__worktrees` parent.
    let nowhere = env.tmp.path().join("nowhere/x");
    write_run(
        &env.archive,
        "wf_skip007",
        &env.code_args_with("source", json!(s(&nowhere))),
        &env.pinned_result_at(s(&nowhere), &env.alpha.base, &env.alpha.head),
        T1,
        &[code_agent("a-norepo", &valid, false)],
    );
    // A head the repository does not hold.
    write_run(
        &env.archive,
        "wf_skip008",
        &env.code_args(),
        &env.pinned_result_at(s(&env.alpha.path), &env.alpha.base, &missing_head),
        T1,
        &[code_agent("a-nohead", &valid, false)],
    );
    // Plan mode: a non-document target, a review without created_commit, and
    // a document the plan repo cannot show.
    let p = |id: &str| finding(id, json!({"quote": "Step one."}));
    write_run_at(
        &env.archive,
        &At {
            workflow: PLAN_WORKFLOW,
            ..GEN
        },
        "wf_skip009",
        &json!({"project": "alpha", "verifyEffort": "high"}),
        &json!({}),
        T1,
        &[
            plan_agent("a-nodocref", "change/abc", &p("p-nodocref")),
            plan_agent("a-nocommit", "plan/no-commit", &p("p-nocommit")),
            plan_agent("a-nodoc", "plan/no-doc", &p("p-nodoc")),
        ],
    );

    let (header, items) = env.mine(&[]);
    let one = |reasons: &[&str]| -> Value {
        Value::Object(
            reasons
                .iter()
                .map(|r| ((*r).to_owned(), json!(1)))
                .collect(),
        )
    };
    assert_eq!(
        group(&header, None, Some("code"))["skips"],
        one(&["no-project"])
    );
    assert_eq!(
        group(&header, Some("alpha"), None)["skips"],
        one(&["unrecoverable-mode"])
    );
    assert_eq!(
        group(&header, Some("gamma"), Some("code"))["skips"],
        one(&["review-unavailable"])
    );
    assert_eq!(
        group(&header, Some("alpha"), Some("plan"))["skips"],
        one(&[
            "document-unavailable",
            "no-document-ref",
            "no-review-commit"
        ])
    );
    let code = group(&header, Some("alpha"), Some("code"));
    assert_eq!(
        code["skips"],
        one(&[
            "bundled-verdicts",
            "excerpt-unavailable",
            "head-unavailable",
            "no-excerpt-anchor",
            "no-excerpt-path",
            "no-prompt",
            "no-repository",
            "no-review",
            "no-source-pin",
            "no-transcript",
            "no-verdict",
            "unparseable-finding",
        ])
    );
    assert_eq!(code["refuteRecords"], 13);
    assert_eq!(code["items"], 1);
    assert_eq!(header["counts"]["totals"]["refuteRecords"], 19);
    assert_eq!(header["counts"]["totals"]["skips"], one(&ALL_SKIP_REASONS));
    assert_accounting(&header);
    assert_eq!(finding_ids(&items), ["f-open"]);
    assert_eq!(items[0]["disposition"], json!({"status": "open"}));
    assert_eq!(header["counts"]["totals"]["byDisposition"]["open"], 1);
}

#[test]
fn a_comment_closed_as_not_reproduced_is_nobodys_judgement() {
    let env = gen_env(vec![not_reproduced_comment(1, "f-untrue")]);
    let f = finding("f-untrue", json!({"path": "src/lib.rs", "start_line": 4}));
    write_run(
        &env.archive,
        "wf_untrue001",
        &env.code_args(),
        &env.pinned_result(&env.alpha.base),
        T1,
        &[code_agent("a-untrue", &f, false)],
    );
    let (_, items) = env.mine(&[]);
    assert_eq!(
        item(&items, "f-untrue")["disposition"],
        json!({"status": "unpersisted"})
    );
}

#[test]
fn survived_finding_whose_review_cannot_be_shown_skips_as_review_unavailable() {
    // `review list` finds the review for the pin, but `review show` fails.
    let env = gen_env_hiding(
        vec![comment(1, "addressed", Some(APPLIED), "f-survived")],
        &|_| Vec::new(),
        &[REVIEW_ID],
    );
    let at = |id: &str| finding(id, json!({"path": "src/lib.rs", "start_line": 1}));
    write_run(
        &env.archive,
        "wf_hidden01",
        &env.code_args(),
        &env.pinned_result(&env.alpha.base),
        T1,
        &[
            code_agent("a-survived", &at("f-survived"), false),
            code_agent("a-refuted", &at("f-refuted"), true),
        ],
    );

    let (header, items) = env.mine(&[]);
    let code = group(&header, Some("alpha"), Some("code"));
    assert_eq!(code["refuteRecords"], 2);
    assert_eq!(code["skips"], json!({"review-unavailable": 1}));
    assert_accounting(&header);
    assert_eq!(
        finding_ids(&items),
        ["f-refuted"],
        "the survived finding yields no item; the refuted one needs no review show"
    );
    assert_eq!(items[0]["disposition"], Value::Null);
    assert!(
        env.calls()
            .iter()
            .any(|argv| argv.windows(2).any(|w| w[0] == "show" && w[1] == REVIEW_ID)),
        "the miner asked `rdm review show` for the listed review"
    );
}

#[test]
fn fallback_project_applies_only_to_runs_without_a_recorded_project() {
    let env = gen_env(vec![]);
    let f = |id: &str| finding(id, json!({"path": "src/lib.rs", "start_line": 1}));
    let pinned = env.pinned_result(&env.alpha.base);
    let projectless = env.code_args_with("project", Value::Null);
    write_run(
        &env.archive,
        "wf_fb001",
        &projectless,
        &pinned,
        T1,
        &[code_agent("a-byslug", &f("f-byslug"), false)],
    );
    write_run(
        &env.archive,
        "wf_fb002",
        &env.code_args_with("project", json!("beta")),
        &pinned,
        T1,
        &[code_agent("a-beta", &f("f-beta"), false)],
    );
    write_run_at(
        &env.archive,
        &At {
            slug: "-fixture-src",
            ..GEN
        },
        "wf_fb003",
        &projectless,
        &pinned,
        T1,
        &[code_agent("a-bysource", &f("f-bysource"), false)],
    );

    let (header, items) = env.mine(&[]);
    assert_eq!(
        group(&header, None, Some("code"))["skips"],
        json!({"no-project": 2})
    );
    assert_eq!(finding_ids(&items), ["f-beta"]);
    assert_eq!(items[0]["project"], "beta");

    let by_slug = format!("{GEN_SLUG}=alpha");
    let by_source = format!("{}=alpha", slugify(s(&env.alpha.path)));
    let (header, items) = env.mine(&[
        "--fallback-project",
        &by_slug,
        "--fallback-project",
        &by_source,
    ]);
    let projects: Vec<(&str, &str)> = items
        .iter()
        .map(|i| {
            (
                i["finding"]["id"].as_str().expect("id"),
                i["project"].as_str().expect("project"),
            )
        })
        .collect();
    assert_eq!(
        projects,
        [
            ("f-byslug", "alpha"),
            ("f-beta", "beta"),
            ("f-bysource", "alpha")
        ]
    );
    assert_eq!(header["counts"]["totals"]["skips"], json!({}));
    assert_accounting(&header);
}

#[test]
fn code_excerpt_reads_the_main_checkout_when_the_recorded_worktree_is_gone() {
    let env = gen_env(vec![]);
    let worktree = env.tmp.path().join("repo__worktrees/roadmap-x");
    assert!(!worktree.exists());
    let f = finding(
        "f-gone",
        json!({"path": format!("{}/src/lib.rs", s(&worktree)), "start_line": 5, "end_line": 6}),
    );
    write_run(
        &env.archive,
        "wf_gone",
        &env.code_args_with("source", json!(s(&worktree))),
        &env.pinned_result_at(s(&worktree), &env.alpha.base, &env.alpha.head),
        T1,
        &[code_agent("a-gone", &f, false)],
    );
    let (header, items) = env.mine(&[]);
    assert_eq!(header["counts"]["totals"]["skips"], json!({}));
    let gone = item(&items, "f-gone");
    assert_eq!(gone["repository"], s(&env.alpha.path));
    assert_eq!(gone["excerpt"]["path"], "src/lib.rs");
    assert_eq!(gone["excerpt"]["text"], "line 5\nline 6\n");
}

/// Directories made unreadable for a test, restored on drop.
struct Locked(Vec<PathBuf>);

impl Locked {
    /// Locks `dirs`; `None` when a locked directory is still readable
    /// (running as root), so the test's precondition does not hold.
    fn new(dirs: Vec<PathBuf>) -> Option<Self> {
        for d in &dirs {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        }
        let locked = Self(dirs);
        if locked.0.iter().any(|d| std::fs::read_dir(d).is_ok()) {
            return None;
        }
        Some(locked)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        for d in &self.0 {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755));
        }
    }
}

#[test]
fn miner_never_reads_excluded_projects_or_their_worktrees() {
    let env = gen_env(vec![]);
    let f = |id: &str| finding(id, json!({"path": "src/lib.rs", "start_line": 2}));
    let pinned = env.pinned_result(&env.alpha.base);
    let at = |slug: &'static str, session: &'static str| At {
        slug,
        session,
        workflow: CODE_WORKFLOW,
    };
    write_run_at(
        &env.archive,
        &at("-fx-keep", "s-keep"),
        "wf_keep",
        &env.code_args(),
        &pinned,
        T1,
        &[code_agent("a-keep", &f("f-keep"), false)],
    );
    let skipped_source = env.tmp.path().join("fx-skip__worktrees/z");
    write_run_at(
        &env.archive,
        &at("-fx-keep", "s-src"),
        "wf_src",
        &env.code_args_with("project", json!("srcskip"))
            .as_object()
            .map(|o| {
                let mut o = o.clone();
                o.insert("source".to_owned(), json!(s(&skipped_source)));
                Value::Object(o)
            })
            .expect("args"),
        &pinned,
        T1,
        &[code_agent("a-src", &f("f-src"), false)],
    );
    for slug in ["-fx-skip", "-fx-skip--worktrees-roadmap-y"] {
        write_run_at(
            &env.archive,
            &at(slug, "s1"),
            "wf_skip",
            &env.code_args_with("project", json!("skipped")),
            &pinned,
            T1,
            &[code_agent("a-skip", &f("f-skip"), false)],
        );
    }
    let Some(_locked) = Locked::new(vec![
        env.archive.join("-fx-skip"),
        env.archive.join("-fx-skip--worktrees-roadmap-y"),
    ]) else {
        return;
    };
    let source_prefix = slugify(s(&env.tmp.path().join("fx-skip")));
    let (header, items) = env.mine(&[
        "--exclude-project-slug",
        "-fx-skip",
        "--exclude-project-slug",
        &source_prefix,
    ]);
    assert_eq!(
        header["projectSlugs"]["exclude"],
        json!(["-fx-skip", source_prefix])
    );
    assert_eq!(finding_ids(&items), ["f-keep"]);
    assert_eq!(
        header["counts"]["totals"]["refuteRecords"], 1,
        "the source-excluded run is not counted"
    );
    for g in header["counts"]["groups"].as_array().expect("groups") {
        assert_eq!(g["project"], "alpha", "{g}");
    }
    for call in env.calls() {
        let p = call
            .iter()
            .position(|a| a == "--project")
            .map(|i| call[i + 1].as_str());
        assert_eq!(p, Some("alpha"), "{call:?}");
    }
    // Without the exclusion the unreadable project is read, and fails.
    let e = fails(&env.run(&[]));
    assert!(e.contains("-fx-skip"), "{e}");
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
        &env.pinned_result(&env.alpha.base),
        T2,
        &[code_agent("a-late", &late, true)],
    );
    env
}

#[test]
fn precision_until_drops_runs_starting_after_it() {
    let env = until_env();
    let (all, items) = env.mine(&[]);
    assert_eq!(finding_ids(&items), ["f-early", "f-late"]);
    assert_eq!(all["counts"]["totals"]["refuteRecords"], 2);
    assert_eq!(all["window"]["until"], Value::Null);

    let until = "2026-12-10T11:00:00.000Z";
    let (header, items) = env.mine(&["--until", until]);
    assert_eq!(finding_ids(&items), ["f-early"]);
    assert_eq!(header["counts"]["totals"]["refuteRecords"], 1);
    assert_eq!(header["counts"]["totals"]["items"], 1);
    assert_accounting(&header);
    assert_eq!(
        header["window"],
        json!({"from": "2026-12-10T10:53:20.000Z", "to": "2026-12-10T10:53:20.000Z", "until": until})
    );
}

#[test]
fn precision_pin_falls_back_to_args_without_result_source() {
    let env = until_env();
    let (_, items) = env.mine(&[]);
    let early = item(&items, "f-early");
    assert_eq!(early["base"], env.alpha.base.as_str());
    assert_eq!(early["head"], env.alpha.head.as_str());
    assert_eq!(early["reviewId"], REVIEW_ID);
    assert_eq!(early["refuter"]["effort"], "high");
    // Excerpted at args.expectedHead, not the moved-on working tree.
    assert_eq!(early["excerpt"]["text"], "line 8\n");
    assert_eq!(
        early["disposition"],
        json!({"status": "addressed", "appliedCommit": APPLIED})
    );
}

#[test]
fn precision_summary_line_reports_items_per_mode_and_skips() {
    let env = setup();
    let out = env.run(&[]);
    ok(&out);
    let e = stderr(&out);
    assert!(
        e.contains("9 item(s) of 9 refute record(s) (code 6/6, plan 3/3)"),
        "{e}"
    );
}
