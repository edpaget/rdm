//! `rdm-measure index-dispatch`, driven as a real child process over a git
//! plan repo and a transcript tree built in temp directories.
//!
//! The transcript lines are synthetic: no test shows that they still match
//! what Claude Code writes, which is an undocumented format.

mod measure_support;

use std::collections::BTreeSet;
use std::path::Path;

use measure_support::{fails, json, ok, run, stderr};
use rdm_core::ops;
use rdm_devtools::measure::estimate_history::dispatch_index::{DispatchRecord, Role, parse_index};
use rdm_ext_runs::cost_report::cost_report;
use rdm_ext_runs::model::{Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit};
use rdm_kernel::Timestamp;
use rdm_kernel::store::Store;
use rdm_store_git::GitStore;
use rdm_transcript::FsTranscriptSource;
use serde_json::{Value, json};

/// In every text of a transcript that must not reach the index.
const SECRET: &str = "MARKER-7f3a";

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

/// 2026-11-02 at `time` (`HH:MM`), UTC.
fn at(time: &str) -> String {
    format!("2026-11-02T{time}:00Z")
}

fn ts(time: &str) -> Timestamp {
    at(time).parse().expect("timestamp")
}

/// A plan repo with `runs` and their projects.
fn plan_repo(runs: &[Run]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = GitStore::init(dir.path()).expect("git init");
    ops::init::init(&mut store).expect("rdm init");
    for project in runs.iter().map(|r| &r.project).collect::<BTreeSet<_>>() {
        ops::project::create_project(&mut store, project, project).expect("project");
    }
    write_runs(&mut store, runs);
    dir
}

fn write_runs(store: &mut GitStore, runs: &[Run]) {
    for run in runs {
        let doc = rdm_core::document::Document {
            frontmatter: run.clone(),
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_runs::ops::write_run(store, &run.project, &run.id, &doc).expect("run");
    }
    store.commit().expect("flush");
    store.commit_whole_tree("runs").expect("git commit");
}

/// A closed run of `target` in `session`, open from 09:00 to 23:00.
fn a_run(id: &str, target: RunTarget, session: Option<&str>, units: Vec<RunUnit>) -> Run {
    Run {
        id: id.to_owned(),
        project: "p".to_owned(),
        driver: RunDriver::Autopilot,
        target,
        session_uuid: session.map(str::to_owned),
        session_uuids: vec![],
        args: None,
        status: RunStatus::Closed,
        started: ts("09:00"),
        ended: Some(ts("23:00")),
        stop_reason: Some("done".to_owned()),
        units,
    }
}

fn unit(name: &str, attempt: u32, started: &str, ended: Option<&str>) -> RunUnit {
    RunUnit {
        unit: name.to_owned(),
        attempt,
        started: ts(started),
        ended: ended.map(ts),
        outcome: ended.map(|_| "reviewed".to_owned()),
        rounds: Vec::new(),
    }
}

fn roadmap() -> RunTarget {
    RunTarget::Roadmap("r".to_owned())
}

/// `[input, output, cache write 5m, cache write 1h, cache read]`.
type Tokens = [u64; 5];

/// One assistant line spending `tokens` as request `id`, with `content`.
fn request(id: &str, time: &str, tokens: Tokens, content: Value) -> Value {
    let [input, output, five, hour, read] = tokens;
    json!({
        "type": "assistant",
        "requestId": id,
        "timestamp": at(time),
        "cwd": format!("/home/{SECRET}"),
        "effort": "high",
        "message": {
            "model": "claude-opus",
            "content": content,
            "usage": {
                "input_tokens": input,
                "output_tokens": output,
                "cache_creation_input_tokens": five + hour,
                "cache_creation": {
                    "ephemeral_5m_input_tokens": five,
                    "ephemeral_1h_input_tokens": hour,
                },
                "cache_read_input_tokens": read,
            },
        },
    })
}

fn launch(tool_use: &str) -> Value {
    json!([{"type": "tool_use", "id": tool_use, "name": "Agent", "input": {"prompt": SECRET}}])
}

fn said() -> Value {
    json!([{"type": "text", "text": SECRET}])
}

fn prompt(text: &str) -> Value {
    json!({"type": "user", "message": {"content": format!("{text} {SECRET}")}})
}

/// The main-transcript line on which Workflow run `run` returned.
fn returned(run: &str, time: &str) -> Value {
    json!({
        "type": "user",
        "timestamp": at(time),
        "toolUseResult": {"runId": run, "text": SECRET},
        "message": {"content": [{"type": "tool_result", "content": SECRET}]},
    })
}

fn lines(lines: &[Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// A session directory of a projects tree.
struct Session<'a> {
    root: &'a Path,
    id: &'a str,
}

impl Session<'_> {
    fn main(&self, body: &[Value]) {
        let file = format!("-work-p/{}.jsonl", self.id);
        write(&self.root.join(file), &lines(body));
    }

    fn dir(&self) -> std::path::PathBuf {
        self.root.join("-work-p").join(self.id)
    }

    /// Agent `id`, launched by `tool_use`, or nested under `parent`.
    fn agent(&self, id: &str, tool_use: &str, parent: Option<&str>, body: &[Value]) {
        let dir = self.dir().join("subagents");
        write(&dir.join(format!("agent-{id}.jsonl")), &lines(body));
        let meta = json!({
            "agentType": "general-purpose",
            "description": SECRET,
            "toolUseId": tool_use,
            "parentAgentId": parent,
        });
        write(
            &dir.join(format!("agent-{id}.meta.json")),
            &meta.to_string(),
        );
    }

    /// Workflow run `run` with one agent `run-agent` labelled `label`.
    fn workflow(&self, run: &str, name: &str, label: &str, args: &Value, body: &[Value]) {
        let sidecar = json!({
            "runId": run,
            "workflowName": name,
            "args": args,
            "result": SECRET,
            "workflowProgress": [{
                "type": "workflow_agent",
                "agentId": format!("{run}-agent"),
                "label": label,
                "promptPreview": SECRET,
            }],
        });
        write(
            &self.dir().join(format!("workflows/{run}.json")),
            &sidecar.to_string(),
        );
        write(
            &self
                .dir()
                .join(format!("subagents/workflows/{run}/agent-{run}-agent.jsonl")),
            &lines(body),
        );
    }
}

/// A session whose main transcript spends one request of `output` tokens at
/// 10:05.
fn small_session(root: &Path, id: &str, output: u64) {
    let spent = request(&format!("{id}-m"), "10:05", [0, output, 0, 0, 0], said());
    Session { root, id }.main(&[spent]);
}

/// The index of project `p`, and its counts.
fn index(archive: &Path, repo: &Path) -> (Vec<DispatchRecord>, Value) {
    let (records, mut counts) = index_projects(archive, repo, "p");
    (records, counts["p"].take())
}

/// The index of the comma-separated `projects`, and the counts of each.
fn index_projects(archive: &Path, repo: &Path, projects: &str) -> (Vec<DispatchRecord>, Value) {
    let o = run(&[
        "index-dispatch",
        "--archive",
        s(archive),
        "--root",
        s(repo),
        "--project",
        projects,
    ]);
    let text = ok(&o);
    let records = parse_index(&text).expect("index");
    (records, json(stderr(&o).trim())["projects"].take())
}

#[test]
fn each_role_of_a_unit_is_totalled_and_no_text_is_kept() {
    let archive = tempfile::tempdir().expect("tempdir");
    let session = Session {
        root: archive.path(),
        id: "s1",
    };
    session.main(&[
        // Before the unit: rated, then the run's own overhead.
        returned("wf_e", "09:10"),
        request("m0", "09:20", [500, 500, 0, 0, 0], said()),
        // Inside it.
        request("m1", "10:01", [1, 2, 3, 4, 5], launch("tu-plan")),
        returned("wf_p", "10:10"),
        request("m2", "10:20", [1, 1, 1, 1, 1], launch("tu-impl")),
        returned("wf_c", "10:30"),
        // After it.
        request("m3", "11:00", [600, 600, 0, 0, 0], said()),
    ]);
    session.agent(
        "planner",
        "tu-plan",
        None,
        &[
            prompt("You are the planner for one phase."),
            request("p1", "10:02", [10, 20, 30, 40, 50], said()),
        ],
    );
    session.agent(
        "impl",
        "tu-impl",
        None,
        &[
            prompt("You are the implementer for one phase."),
            request(
                "i1",
                "10:21",
                [100, 200, 300, 400, 500],
                launch("tu-nested"),
            ),
        ],
    );
    // An implementer's helper counts for the implementer, whatever it says.
    session.agent(
        "helper",
        "tu-nested",
        Some("impl"),
        &[
            prompt("You are the planner of a search."),
            request("h1", "10:22", [1, 1, 1, 1, 1], said()),
        ],
    );
    let none = json!({"source": SECRET});
    session.workflow(
        "wf_p",
        "rdm-wf-plan-review",
        "find",
        &none,
        &[request("pr", "10:09", [7, 8, 9, 10, 11], said())],
    );
    session.workflow(
        "wf_c",
        "rdm-wf-review-refute-fix",
        "refute",
        &none,
        &[request("cr", "10:29", [70, 80, 90, 100, 110], said())],
    );
    session.workflow(
        "wf_e",
        "rdm-wf-estimate",
        "estimate:rate:core",
        &json!({"roadmap": "r", "project": "p", "secret": SECRET}),
        &[request("e1", "09:09", [1000, 2000, 0, 0, 3000], said())],
    );
    let mut core = unit("core", 1, "10:00", Some("10:40"));
    core.rounds = [("plan", "sonnet"), ("plan-revise", "haiku")]
        .map(|(step, model)| RunRound {
            step: step.to_owned(),
            model: model.to_owned(),
            effort: rdm_core::model::Effort::Medium,
            round: 0,
            provider: None,
        })
        .to_vec();
    let runs = [a_run("run-1", roadmap(), Some("s1"), vec![core])];
    let repo = plan_repo(&runs);

    let out = archive.path().join("index.jsonl");
    let o = run(&[
        "index-dispatch",
        "--archive",
        s(archive.path()),
        "--root",
        s(repo.path()),
        "--project",
        "p",
        "--out",
        s(&out),
    ]);
    assert_eq!(ok(&o), "");
    let text = std::fs::read_to_string(&out).expect("index");
    for (what, text) in [("the index", &text), ("stderr", &stderr(&o))] {
        assert!(!text.contains(SECRET), "transcript text in {what}: {text}");
    }
    let usage = |agents: u64, requests: u64, [input, output, five, hour, read]: Tokens| {
        json!({
            "agents": agents, "requests": requests, "input": input, "output": output,
            "cacheWrite5m": five, "cacheWrite1h": hour, "cacheRead": read,
        })
    };
    assert_eq!(
        json(text.trim()),
        json!({
            "project": "p",
            "run": "run-1",
            "unit": "core",
            "item": "phase/r/core",
            "attempt": 1,
            "outcome": "reviewed",
            "startedAt": at("10:00"),
            "endedAt": at("10:40"),
            // Every input and output below but the rater's.
            "tokens": 5 + 30 + 302 + 15 + 150,
            "roles": {
                "orchestrator": usage(1, 2, [2, 3, 4, 5, 6]),
                "planner": usage(1, 1, [10, 20, 30, 40, 50]),
                "implementer": usage(2, 2, [101, 201, 301, 401, 501]),
                "plan-reviewer": usage(1, 1, [7, 8, 9, 10, 11]),
                "code-reviewer": usage(1, 1, [70, 80, 90, 100, 110]),
                "rater": usage(1, 1, [1000, 2000, 0, 0, 3000]),
            },
            // The run record names the planner's profile; the implementer's
            // is only in its transcript.
            "planner": {"model": "sonnet", "effort": "medium", "source": "run-round"},
            "implementer": {"model": "claude-opus", "effort": "high", "source": "transcript"},
            "implementationStartedAt": at("10:20"),
            "implementers": [{
                "agent": "impl",
                "startedAt": at("10:20"),
                "model": "claude-opus",
                "effort": "high",
                "peakContextTokens": 1300,
                "compacted": false,
            }],
        })
    );

    // The unit costs what the cost report says it does.
    let source = FsTranscriptSource::new(archive.path().to_path_buf());
    let report = cost_report("r", &runs, &source);
    let spent = report.runs[0].units[0].usage.usage;
    let (records, _) = index(archive.path(), repo.path());
    assert_eq!(records[0].tokens, spent.input + spent.output);
}

#[test]
fn an_implementers_largest_context_and_its_compaction_are_recorded() {
    let archive = tempfile::tempdir().expect("tempdir");
    let session = Session {
        root: archive.path(),
        id: "s1",
    };
    session.main(&[
        request("m1", "10:01", [1, 1, 0, 0, 0], launch("tu-1")),
        request("m2", "10:10", [1, 1, 0, 0, 0], launch("tu-2")),
    ]);
    session.agent(
        "first",
        "tu-1",
        None,
        &[
            prompt("You are the implementer."),
            request("a1", "10:02", [10, 0, 0, 0, 90], said()),
            request("a2", "10:03", [5, 9000, 100, 200, 300], said()),
            json!({"type": "system", "subtype": "compact_boundary", "content": SECRET}),
            request("a3", "10:04", [10, 0, 0, 0, 40], said()),
        ],
    );
    session.agent(
        "second",
        "tu-2",
        None,
        &[
            prompt("You are the implementer."),
            request("b1", "10:11", [10, 0, 0, 0, 90], said()),
            json!({"type": "system", "subtype": "informational"}),
        ],
    );
    let core = unit("core", 1, "10:00", Some("10:40"));
    let repo = plan_repo(&[a_run("run-1", roadmap(), Some("s1"), vec![core])]);
    let (records, _) = index(archive.path(), repo.path());
    let got: Vec<_> = records[0]
        .implementers
        .iter()
        .map(|i| (i.agent.as_str(), i.peak_context_tokens, i.compacted))
        .collect();
    assert_eq!(got, [("first", 605, true), ("second", 100, false)]);
}

#[test]
fn a_unit_that_does_not_match_is_counted_by_reason_and_has_no_record() {
    let archive = tempfile::tempdir().expect("tempdir");
    small_session(archive.path(), "s1", 7);
    let whole = |name: &str| vec![unit(name, 1, "10:00", Some("10:10"))];
    let task = RunTarget::Task("chore".to_owned());
    let runs = [
        a_run("run-1", roadmap(), None, whole("no-session")),
        a_run("run-2", roadmap(), Some("gone"), whole("not-archived")),
        // A task's unit is indexed as a phase's is; one that never ended
        // would take in whatever came after it.
        a_run(
            "run-3",
            task,
            Some("s1"),
            vec![
                unit("chore", 1, "09:30", Some("10:00")),
                unit("chore", 2, "10:00", Some("10:10")),
                unit("chore", 3, "10:10", None),
            ],
        ),
    ];
    let repo = plan_repo(&runs);
    let (records, counts) = index(archive.path(), repo.path());
    let got: Vec<_> = records
        .iter()
        .map(|r| (r.item.as_str(), r.attempt, r.tokens))
        .collect();
    assert_eq!(got, [("task/chore", 2, 7)]);
    assert_eq!(
        counts,
        json!({
            "units": 5,
            "matched": 1,
            "unmatched": {
                "no-session-uuid": 1,
                "session-not-archived": 1,
                "unit-incomplete": 1,
                "no-spend-in-window": 1,
            },
            "ratersWithoutUnit": 0,
            "unanchoredAgents": 0,
            "agentsOfUnknownRole": 0,
        })
    );

    let missing = archive.path().join("nowhere");
    let args = ["index-dispatch", "--root", s(repo.path()), "--project", "p"];
    let e = fails(&run(&[&args[..], &["--archive", s(&missing)]].concat()));
    assert!(e.contains("--archive"), "{e}");
}

#[test]
fn a_rater_belongs_to_its_items_first_unit_after_it() {
    let archive = tempfile::tempdir().expect("tempdir");
    let session = Session {
        root: archive.path(),
        id: "s1",
    };
    session.main(&[
        request("m1", "10:01", [0, 1, 0, 0, 0], said()),
        returned("wf_a", "10:20"),
        returned("wf_b", "10:21"),
        request("m2", "11:01", [0, 1, 0, 0, 0], said()),
        request("m3", "12:01", [0, 1, 0, 0, 0], said()),
    ]);
    for (run, stem) in [("wf_a", "core"), ("wf_b", "never-dispatched")] {
        session.workflow(
            run,
            "rdm-wf-estimate",
            &format!("estimate:rate:{stem}"),
            &json!({"roadmap": "r", "project": "p"}),
            &[request(run, "10:19", [0, 9, 0, 0, 0], said())],
        );
    }
    let units = vec![
        unit("core", 1, "10:00", Some("10:10")),
        unit("other", 1, "11:00", Some("11:10")),
        unit("core", 2, "12:00", Some("12:10")),
    ];
    let repo = plan_repo(&[a_run("run-1", roadmap(), Some("s1"), units)]);
    let (records, counts) = index(archive.path(), repo.path());
    let rated: Vec<_> = records
        .iter()
        .filter(|r| r.roles.contains_key(&Role::Rater))
        .map(|r| (r.unit.as_str(), r.attempt, r.tokens))
        .collect();
    assert_eq!(rated, [("core", 2, 1)]);
    assert_eq!(counts["ratersWithoutUnit"], 1);
}

#[test]
fn projects_that_share_a_session_each_get_their_own_units_and_raters() {
    let archive = tempfile::tempdir().expect("tempdir");
    let session = Session {
        root: archive.path(),
        id: "s1",
    };
    session.main(&[
        returned("wf_elsewhere", "09:10"),
        returned("wf_unnamed", "09:20"),
        returned("wf_q", "09:30"),
        request("m1", "10:02", [0, 1, 0, 0, 0], said()),
        request("m2", "10:07", [0, 10, 0, 0, 0], launch("tu-1")),
        request("m3", "10:12", [0, 100, 0, 0, 0], said()),
        request("m4", "11:01", [0, 1000, 0, 0, 0], said()),
    ]);
    for (wf, stem, args, output) in [
        // Nobody asked for the project of this one.
        ("wf_elsewhere", "core", json!({"project": "x"}), 5),
        // This one names no project, so any that shares the session may own
        // it; only `q` has the phase.
        ("wf_unnamed", "late", json!({}), 6),
        // Both have this phase.
        ("wf_q", "core", json!({"project": "q"}), 7),
    ] {
        let mut args = args;
        args["roadmap"] = "r".into();
        session.workflow(
            wf,
            "rdm-wf-estimate",
            &format!("estimate:rate:{stem}"),
            &args,
            &[request(wf, "09:05", [0, output, 0, 0, 0], said())],
        );
    }
    session.agent(
        "planner",
        "tu-1",
        None,
        &[
            prompt("You are the planner."),
            request("a1", "10:08", [0, 20, 0, 0, 0], said()),
        ],
    );
    // The two runs have the same id, and their `core` units overlap: what was
    // spent from 10:05 to 10:10 counts for both.
    let of = |project: &str, units: Vec<RunUnit>| Run {
        project: project.to_owned(),
        ..a_run("run-1", roadmap(), Some("s1"), units)
    };
    let repo = plan_repo(&[
        of("p", vec![unit("core", 1, "10:00", Some("10:10"))]),
        of(
            "q",
            vec![
                unit("core", 1, "10:05", Some("10:15")),
                unit("late", 1, "11:00", Some("11:10")),
            ],
        ),
        of("x", vec![unit("core", 1, "10:00", Some("10:10"))]),
    ]);
    let (records, counts) = index_projects(archive.path(), repo.path(), "q,p");
    let got: Vec<_> = records
        .iter()
        .map(|r| {
            let rated = r.roles.get(&Role::Rater).map(|r| r.output);
            (r.project.as_str(), r.unit.as_str(), r.tokens, rated)
        })
        .collect();
    assert_eq!(
        got,
        [
            ("p", "core", 31, None),
            ("q", "core", 130, Some(7)),
            ("q", "late", 1000, Some(6)),
        ]
    );
    let all_matched = |units: u64| {
        json!({
            "units": units,
            "matched": units,
            "unmatched": {},
            "ratersWithoutUnit": 0,
            "unanchoredAgents": 0,
            "agentsOfUnknownRole": 0,
        })
    };
    assert_eq!(counts, json!({"p": all_matched(1), "q": all_matched(2)}));
}

#[test]
fn agents_that_cannot_be_placed_or_named_are_counted() {
    let archive = tempfile::tempdir().expect("tempdir");
    let session = Session {
        root: archive.path(),
        id: "s1",
    };
    session.main(&[request("m1", "10:01", [0, 1, 0, 0, 0], launch("tu-1"))]);
    session.agent(
        "nameless",
        "tu-1",
        None,
        &[
            prompt("Look around."),
            request("a1", "10:02", [10, 20, 0, 0, 0], said()),
        ],
    );
    session.agent(
        "lost",
        "tu-gone",
        None,
        &[
            prompt("You are the planner."),
            request("b1", "10:03", [300, 400, 0, 0, 0], said()),
        ],
    );
    let core = unit("core", 1, "10:00", Some("10:40"));
    let repo = plan_repo(&[a_run("run-1", roadmap(), Some("s1"), vec![core])]);
    let (records, counts) = index(archive.path(), repo.path());
    let spent: Vec<_> = records[0]
        .roles
        .iter()
        .map(|(role, r)| (*role, r.agents, r.input, r.output))
        .collect();
    assert_eq!(
        spent,
        [(Role::Orchestrator, 1, 0, 1), (Role::Other, 1, 10, 20)]
    );
    assert_eq!(counts["unanchoredAgents"], 1);
    assert_eq!(counts["agentsOfUnknownRole"], 1);
}

#[test]
fn a_session_deleted_at_the_source_keeps_its_files_and_its_index_record() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (from, to) = (tmp.path().join("projects"), tmp.path().join("archive"));
    let a_unit = |id: &str, session: &str| {
        let core = unit("core", 1, "10:00", Some("10:10"));
        a_run(id, roadmap(), Some(session), vec![core])
    };
    let repo = plan_repo(&[a_unit("run-1", "s1"), a_unit("run-2", "s2")]);
    let archive = || {
        ok(&run(&[
            "archive-transcripts",
            "--from",
            s(&from),
            "--to",
            s(&to),
            "--all-sessions",
        ]));
    };
    small_session(&from, "s1", 1);
    small_session(&from, "s2", 2);
    archive();
    let (before, _) = index(&to, repo.path());
    assert_eq!(before.len(), 2);

    std::fs::remove_file(from.join("-work-p/s1.jsonl")).expect("delete the source");
    small_session(&from, "s3", 3);
    let mut store = GitStore::new(repo.path())
        .expect("open")
        .with_kinds(rdm_devtools::kinds());
    write_runs(&mut store, &[a_unit("run-3", "s3")]);
    archive();
    let (after, counts) = index(&to, repo.path());

    assert_eq!(after[..2], before);
    assert_eq!((after[2].run.as_str(), after[2].tokens), ("run-3", 3));
    assert_eq!(
        (counts["units"].clone(), counts["matched"].clone()),
        (3.into(), 3.into())
    );
    for id in ["s1", "s2", "s3"] {
        assert!(to.join(format!("-work-p/{id}.jsonl")).is_file(), "{id}");
    }
}
