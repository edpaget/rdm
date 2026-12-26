//! `rdm cost report --roadmap <slug>` over the checked-in fixture plan repo
//! `tests/fixtures/cost-report/plan/`, joined to Phase 2's session fixture
//! `tests/fixtures/cost-session/home/.claude/`, which is read, never written.
//! The tests of runs with several sessions write their own runs and
//! transcripts.
//!
//! Each test copies the fixture plan repo into a temp dir and initialises it
//! as a git repository, so no read touches the checked-in tree. Every
//! invocation points `HOME` and `CLAUDE_CONFIG_DIR` at the session fixture,
//! clears `CLAUDE_CODE_SESSION_ID`, `RDM_ROOT`, `RDM_PROJECT` and the git
//! variables that would redirect the store to another repository, because
//! the suite often runs inside a Claude Code session or a git hook.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

const S1: &str = "11111111-2222-4333-8444-555555555555";
const S2: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures")
}

fn config_dir() -> PathBuf {
    fixtures().join("cost-session/home/.claude")
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for entry in fs::read_dir(from).expect("read fixture dir") {
        let entry = entry.expect("fixture entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy fixture file");
        }
    }
}

/// A private copy of the fixture plan repo, initialised as a git repository.
struct PlanRepo {
    dir: TempDir,
    state: TempDir,
}

impl PlanRepo {
    fn new() -> Self {
        let repo = PlanRepo {
            dir: TempDir::new().expect("tempdir"),
            state: TempDir::new().expect("tempdir"),
        };
        copy_tree(&fixtures().join("cost-report/plan"), &repo.root());
        gix::init(repo.root()).expect("git init the plan repo copy");
        repo
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("plan")
    }

    /// `rdm` pointed at the transcript fixture, with no `--root`.
    fn bare(&self) -> Command {
        let mut cmd = sandbox::rdm();
        cmd.env("RDM_SESSION", "cli-cost-report-test")
            .env("XDG_STATE_HOME", self.state.path())
            .env("HOME", fixtures().join("cost-session/home"))
            .env("CLAUDE_CONFIG_DIR", config_dir());
        cmd
    }

    /// `rdm` rooted at this plan repo.
    fn rdm(&self) -> Command {
        let mut cmd = self.bare();
        cmd.arg("--root").arg(self.root());
        cmd
    }
}

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn run(cmd: &mut Command) -> Out {
    let out = cmd.output().expect("run rdm");
    Out {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

const REPORT: [&str; 6] = [
    "cost",
    "report",
    "--roadmap",
    "demo",
    "--project",
    "fixture",
];

fn report_json(repo: &PlanRepo) -> Value {
    let r = run(repo.rdm().args(REPORT).args(["--format", "json"]));
    assert!(r.ok, "rdm cost report failed: {}", r.stderr);
    // The report's warnings are inside the JSON.
    assert!(
        r.stderr.is_empty(),
        "json stderr holds no warning: {}",
        r.stderr
    );
    serde_json::from_str(&r.stdout).expect("stdout is JSON")
}

const CLASSES: [&str; 7] = [
    "requests",
    "input",
    "output",
    "cache_write_5m",
    "cache_write_1h",
    "cache_read",
    "total",
];

fn class(v: &Value, key: &str) -> u64 {
    v[key]
        .as_u64()
        .unwrap_or_else(|| panic!("{key} is not a number in {v}"))
}

/// Asserts, per token class, that `parts` sum to `whole`.
fn assert_sums(parts: &[&Value], whole: &Value, what: &str) {
    for key in CLASSES {
        let sum: u64 = parts.iter().map(|p| class(p, key)).sum();
        assert_eq!(sum, class(whole, key), "{what}: {key}");
    }
}

fn array<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} is not an array"))
}

fn run_by_id<'a>(report: &'a Value, id: &str) -> &'a Value {
    array(report, "runs")
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("no run {id}"))
}

#[test]
fn json_report_joins_runs_and_holds_the_accounting_identities() {
    let repo = PlanRepo::new();
    let report = report_json(&repo);
    assert_eq!(report["project"], "fixture");
    assert_eq!(report["roadmap"], "demo");

    // Join states: the missing run is reported while the others join.
    let a = run_by_id(&report, "2026-09-24-1000-aaaa");
    let b = run_by_id(&report, "2026-09-24-1009-bbbb");
    let c = run_by_id(&report, "2026-09-24-1200-cccc");
    let d = run_by_id(&report, "2026-09-24-1300-dddd");
    let e = run_by_id(&report, "2026-09-24-1400-eeee");
    for joined in [a, b, c] {
        assert_eq!(joined["join"]["state"], "joined");
        assert!(class(&joined["totals"], "total") > 0);
    }
    assert_eq!(d["join"]["state"], "missing");
    assert!(
        d["join"]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("99999999-0000-4000-8000-000000000000")),
        "{}",
        d["join"]
    );
    assert_eq!(e["join"]["state"], "unjoinable");
    assert_eq!(c["status_label"], "open (incomplete)");
    assert_eq!(c["complete"], false);

    // Per run: per-unit + overhead + unattributed == run total.
    for r in array(&report, "runs") {
        let mut parts: Vec<&Value> = array(r, "units").iter().map(|u| &u["usage"]).collect();
        parts.push(&r["overhead"]);
        parts.push(&r["unattributed"]);
        assert_sums(&parts, &r["totals"], "run identity");
    }

    // Per session: its runs + its unattributed + its excluded == its total.
    for s in array(&report, "sessions") {
        assert_sums(
            &[
                &s["attributed_to_runs"],
                &s["unattributed"],
                &s["excluded"]["usage"],
            ],
            &s["totals"],
            "session conservation",
        );
    }

    // The buckets and the per-phase rows sum to the roadmap total.
    let buckets = &report["buckets"];
    assert_sums(
        &[
            &buckets["phases"],
            &buckets["overhead"],
            &buckets["unattributed"],
            &buckets["session_unattributed"],
        ],
        &report["totals"],
        "buckets",
    );
    let phases: Vec<&Value> = array(&report, "phases")
        .iter()
        .map(|p| &p["usage"])
        .collect();
    assert_sums(&phases, &buckets["phases"], "phases");

    // The rework pair lands on one stem; the missing run's unit is absent.
    let stems: Vec<&str> = array(&report, "phases")
        .iter()
        .filter_map(|p| p["stem"].as_str())
        .collect();
    assert!(stems.contains(&"phase-1-parser"));
    assert!(!stems.contains(&"phase-4-release"));
    let parser = array(&report, "phases")
        .iter()
        .find(|p| p["stem"] == "phase-1-parser")
        .expect("phase-1-parser row");
    assert_eq!(parser["attempts"], 2);

    // Two runs share S1: each unanchored source is listed once.
    let session_items: Vec<&str> = array(&report, "session_unattributed")
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert_eq!(session_items, ["a4", "x1"]);

    // Nothing is dropped or double counted: the roadmap total plus the
    // excluded spend is everything `rdm cost` reports for the two sessions.
    let mut sessions = Vec::new();
    for id in [S1, S2] {
        let r = run(repo
            .rdm()
            .args(["cost", "--session", id, "--format", "json"]));
        assert!(r.ok, "{}", r.stderr);
        sessions.push(serde_json::from_str::<Value>(&r.stdout).expect("JSON"));
    }
    let whole: Value = serde_json::json!({
        "requests": class(&sessions[0]["totals"], "requests") + class(&sessions[1]["totals"], "requests"),
        "input": class(&sessions[0]["totals"], "input") + class(&sessions[1]["totals"], "input"),
        "output": class(&sessions[0]["totals"], "output") + class(&sessions[1]["totals"], "output"),
        "cache_write_5m": class(&sessions[0]["totals"], "cache_write_5m") + class(&sessions[1]["totals"], "cache_write_5m"),
        "cache_write_1h": class(&sessions[0]["totals"], "cache_write_1h") + class(&sessions[1]["totals"], "cache_write_1h"),
        "cache_read": class(&sessions[0]["totals"], "cache_read") + class(&sessions[1]["totals"], "cache_read"),
        "total": class(&sessions[0]["totals"], "total") + class(&sessions[1]["totals"], "total"),
    });
    assert_sums(
        &[&report["totals"], &report["excluded"]["usage"]],
        &whole,
        "roadmap total + excluded == both sessions",
    );
    assert!(class(&report["excluded"]["usage"], "total") > 0);

    // Reap warnings are inside the JSON, not on stderr.
    assert!(!array(&report, "warnings").is_empty());
}

#[test]
fn human_report_prints_its_warnings_in_the_report() {
    let repo = PlanRepo::new();
    let report = report_json(&repo);
    let r = run(repo.rdm().args(REPORT));
    assert!(r.ok, "{}", r.stderr);
    assert!(!r.stderr.contains("warning:"), "{}", r.stderr);
    let (_, warnings) = r
        .stdout
        .split_once("## Warnings\n")
        .unwrap_or_else(|| panic!("no warnings section: {}", r.stdout));
    for warning in array(&report, "warnings") {
        let warning = warning.as_str().unwrap();
        assert!(warning.starts_with(&format!("{S1}: ")), "{warning}");
        assert!(warnings.contains(warning), "{warning}: {warnings}");
    }
}

/// A run of roadmap `several` that was closed after its two units, with
/// these lines of frontmatter for its sessions.
fn write_run(repo: &PlanRepo, id: &str, sessions: &str) {
    let text = format!(
        "---\nid: {id}\nproject: fixture\ndriver: autopilot\nroadmap: several\n{sessions}\
         status: closed\nstarted: 2026-10-01T10:00:00Z\nended: 2026-10-01T10:30:00Z\n\
         stop_reason: done\nunits:\n\
         - unit: one\n  attempt: 1\n  started: 2026-10-01T10:01:00Z\n  \
         ended: 2026-10-01T10:10:00Z\n  outcome: reviewed\n\
         - unit: two\n  attempt: 1\n  started: 2026-10-01T10:11:00Z\n  \
         ended: 2026-10-01T10:20:00Z\n  outcome: reviewed\n---\n"
    );
    let file = format!("projects/fixture/runs/{id}.md");
    fs::write(repo.root().join(file), text).expect("write run");
}

/// Writes a main transcript with requests of (id, minute, output tokens).
fn write_transcript(claude: &Path, session: &str, requests: &[(&str, u32, u64)]) {
    let dir = claude.join("projects/-p");
    fs::create_dir_all(&dir).expect("create dir");
    let line = |(id, minute, output): &(&str, u32, u64)| {
        serde_json::json!({
            "type": "assistant", "requestId": id,
            "timestamp": format!("2026-10-01T10:{minute:02}:00Z"),
            "message": {"model": "claude-opus-5", "usage": {"output_tokens": output}},
        })
        .to_string()
    };
    let lines: Vec<String> = requests.iter().map(line).collect();
    fs::write(dir.join(format!("{session}.jsonl")), lines.join("\n")).expect("write transcript");
}

const SEVERAL: [&str; 6] = [
    "cost",
    "report",
    "--roadmap",
    "several",
    "--project",
    "fixture",
];

#[test]
fn a_run_with_three_sessions_reports_each_phase() {
    let repo = PlanRepo::new();
    let claude = TempDir::new().expect("tempdir");
    write_run(
        &repo,
        "r1",
        "session_uuids:\n- main\n- planner\n- reviewer\n",
    );
    write_transcript(
        claude.path(),
        "main",
        &[("m1", 2, 1), ("m2", 12, 2), ("m3", 25, 4)],
    );
    write_transcript(claude.path(), "planner", &[("p1", 3, 10), ("m2", 12, 2)]);
    write_transcript(
        claude.path(),
        "reviewer",
        &[("r1", 4, 100), ("r2", 13, 200), ("r3", 50, 400)],
    );
    let r = run(repo
        .rdm()
        .env("CLAUDE_CONFIG_DIR", claude.path())
        .args(SEVERAL)
        .args(["--format", "json"]));
    assert!(r.ok, "{}", r.stderr);
    let report: Value = serde_json::from_str(&r.stdout).expect("JSON");
    let phases: Vec<(&str, u64)> = array(&report, "phases")
        .iter()
        .map(|p| {
            (
                p["stem"].as_str().expect("stem"),
                class(&p["usage"], "output"),
            )
        })
        .collect();
    assert_eq!(phases, [("two", 202), ("one", 111)]);
    assert_eq!(class(&report["totals"], "output"), 202 + 111 + 4);
    assert_eq!(class(&report["totals"], "requests"), 6);
    let run = run_by_id(&report, "r1");
    assert_eq!(
        run["session_uuids"],
        serde_json::json!(["main", "planner", "reviewer"])
    );
    assert_eq!(run["join"], serde_json::json!({"state": "joined"}));
    assert!(report["counts"].get("partial").is_none());
    assert_eq!(
        report["warnings"],
        serde_json::json!([
            "planner: main transcript: dropped 1 request(s) already counted by session main"
        ])
    );
}

/// The section `heading` of a printed report.
fn section<'a>(report: &'a str, heading: &str) -> &'a str {
    let (_, rest) = report
        .split_once(&format!("## {heading}\n"))
        .unwrap_or_else(|| panic!("no section {heading}: {report}"));
    rest.split("\n## ").next().unwrap_or(rest)
}

#[test]
fn a_run_without_transcripts_is_listed_as_not_counted() {
    let repo = PlanRepo::new();
    let claude = TempDir::new().expect("tempdir");
    write_run(&repo, "r1", "session_uuids:\n- gone\n- lost\n");
    write_run(&repo, "r2", "");
    // One session behind pi and, of an agent on another model, pi's own.
    write_run(&repo, "r3", "session_uuids:\n- claude\n- 019b-pi\n");
    write_transcript(claude.path(), "claude", &[("c1", 2, 77)]);
    let report = |format: &str| {
        let r = run(repo
            .rdm()
            .env("CLAUDE_CONFIG_DIR", claude.path())
            .args(SEVERAL)
            .args(["--format", format]));
        assert!(r.ok, "{format}: {}", r.stderr);
        r.stdout
    };

    for format in ["human", "markdown"] {
        let printed = report(format);
        let counts = "3 (0 joined, 1 partial, 1 missing, 1 unjoinable; 0 open (incomplete))";
        assert!(printed.contains(counts), "{printed}");
        let not_counted = section(&printed, "Not counted");
        for line in [
            "r1: nothing was counted in its time; not read: gone (no transcript here), lost (no \
             transcript here)",
            "r2: it names no session",
            "r3: 1 of its 2 sessions: 019b-pi (no transcript here)",
        ] {
            assert!(not_counted.contains(line), "{line:?}: {not_counted}");
        }
        let runs = section(&printed, "Runs");
        let row = |id: &str| {
            let of_run = runs.lines().find(|line| line.contains(id));
            of_run.unwrap_or_else(|| panic!("no row {id}: {runs}"))
        };
        for (id, session, total) in [
            ("r1", "2 sessions", "not counted"),
            ("r2", " - ", "not counted"),
            ("r3", "2 sessions", "77"),
        ] {
            let row = row(id);
            assert!(row.contains(session), "{row}");
            assert!(row.trim_end_matches([' ', '|']).ends_with(total), "{row}");
        }
    }

    let json: Value = serde_json::from_str(&report("json")).expect("JSON");
    assert_eq!(
        run_by_id(&json, "r3")["join"],
        serde_json::json!({
            "state": "partial",
            "missing": [{"session_uuid": "019b-pi", "reason": "no transcript here"}],
        })
    );
    assert_eq!(json["counts"]["partial"], 1);
}

#[test]
fn a_roadmap_with_no_runs_reports_so_and_succeeds() {
    let repo = PlanRepo::new();
    let r = run(repo.rdm().args([
        "cost",
        "report",
        "--roadmap",
        "elsewhere",
        "--format",
        "json",
    ]));
    assert!(r.ok, "{}", r.stderr);
    let report: Value = serde_json::from_str(&r.stdout).expect("JSON");
    assert_eq!(report["counts"]["runs"], 0);
    assert!(array(&report, "runs").is_empty());

    let human = run(repo
        .rdm()
        .args(["cost", "report", "--roadmap", "elsewhere"]));
    assert!(human.ok, "{}", human.stderr);
    assert!(
        human
            .stdout
            .contains("No runs recorded for this roadmap.\n"),
        "{}",
        human.stdout
    );
}

#[test]
fn the_project_resolves_from_the_plan_repo_config() {
    let repo = PlanRepo::new();
    let explicit = report_json(&repo);
    let r = run(repo
        .rdm()
        .args(["cost", "report", "--roadmap", "demo", "--format", "json"]));
    assert!(r.ok, "{}", r.stderr);
    assert_eq!(
        serde_json::from_str::<Value>(&r.stdout).expect("JSON"),
        explicit
    );
}

#[test]
fn report_needs_a_plan_repo_and_rejects_session_selectors() {
    let repo = PlanRepo::new();
    let empty = TempDir::new().expect("tempdir");
    let r = run(repo.bare().arg("--root").arg(empty.path()).args([
        "cost",
        "report",
        "--roadmap",
        "demo",
    ]));
    assert!(!r.ok);
    assert!(r.stderr.contains("no plan repo"), "{}", r.stderr);

    let r = run(repo
        .rdm()
        .args(["cost", "--session", S1, "report", "--roadmap", "demo"]));
    assert!(!r.ok);
}
