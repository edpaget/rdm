//! Integration tests for `rdm-measure mine-estimate-corpus` and
//! `rdm-measure estimate-eval prompts|rate|score`.

mod measure_support;
mod synthetic_history;

use rdm_extkit::test_support::seed::{SeedTask, seed_task, set_task_status};
use std::path::{Path, PathBuf};

use measure_support::{fails, fixture, golden, json, ok, run, run_with};
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{Priority, ReviewTarget};
use rdm_core::ops::{self, BodyUpdate};
use rdm_devtools::measure::DEFAULT_HOST_TIMEOUT;
use rdm_devtools::measure::estimate_history::corpus::{
    CorpusItem, Outcome, PlanAbsent, StageOutcome, load_corpus, to_jsonl,
};
use rdm_devtools::measure::estimate_history::prompt::{
    EstimatorPrompt, NodeEstimatorPrompt, default_estimator_lib,
};
use rdm_ext_plans::ops::CreatePlan;
use rdm_ext_reviews::model::Verdict;
use rdm_ext_roadmaps::model::PhaseStatus;
use rdm_ext_runs::model::{RunDriver, RunTarget};
use rdm_ext_runs::ops::CreateRun;
use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
use rdm_kernel::Timestamp;
use rdm_kernel::store::Store;
use rdm_store_git::GitStore;
use serde_json::Value;

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn jsonl(text: &str) -> Vec<Value> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("json line"))
        .collect()
}

/// Flushes staged writes and lands them as one git commit.
fn land(store: &mut GitStore, msg: &str) {
    store.commit().expect("flush");
    store.commit_whole_tree(msg).expect("git commit");
}

/// Moves phase `stem` of roadmap `r` to `status` and applies `body`, as a
/// phase status write does: `completed` stamped today on a terminal status,
/// and `commit` and the review stamps cleared.
fn set_phase(store: &mut GitStore, stem: &str, status: PhaseStatus, body: BodyUpdate) {
    let mut doc = rdm_ext_roadmaps::io::load_phase(store, "p", "r", stem).expect("read phase");
    let phase = &mut doc.frontmatter;
    phase.status = status;
    phase.completed = status
        .is_terminal()
        .then(|| jiff::ZonedDateTime::now().date());
    phase.commit = None;
    phase.review_sha = None;
    phase.review_branch = None;
    body.apply(&mut doc.body).expect("apply body");
    rdm_ext_roadmaps::io::write_phase(store, "p", "r", stem, &doc).expect("update phase");
    land(store, &format!("{stem} -> {status}"));
}

fn new_phase(store: &mut GitStore, slug: &str, body: &str) -> String {
    let path = seed_phase(
        store,
        SeedPhase {
            project: "p",
            roadmap: "r",
            slug,
            title: slug,
            body: Some(body),
            ..Default::default()
        },
    )
    .expect("create phase");
    land(store, &format!("add {slug}"));
    rdm_extkit::test_support::seed::stem_of(&path).to_string()
}

/// A git plan repo with: a phase that bounces once and has a plan with a
/// request-changes plan review (one comment), an approving change review
/// and an escalated run unit; a phase that parks; a clean phase; a task;
/// and an unfinished phase.
fn plan_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = GitStore::init(dir.path()).expect("git init");
    ops::init::init(&mut store).expect("rdm init");
    ops::project::create_project(&mut store, "p", "P").expect("project");
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: "p",
            slug: "r",
            title: "R",
            ..Default::default()
        },
    )
    .expect("roadmap");
    land(&mut store, "seed");

    let bouncy = new_phase(&mut store, "bouncy", "the plan as written");
    let parked = new_phase(&mut store, "parked", "parked body");
    let clean = new_phase(&mut store, "clean", "clean body");
    new_phase(&mut store, "unfinished", "later");
    seed_task(
        &mut store,
        SeedTask {
            project: "p",
            slug: "chore",
            title: "Chore",
            priority: Priority::Low,
            tags: None,
            body: Some("task body"),
            close_reason: None,
        },
    )
    .expect("task");
    land(&mut store, "add task");

    // bouncy: plan, request-changes plan review, start, bounce, approve, done.
    let item = ItemRef::Phase {
        roadmap: "r".to_owned(),
        stem: bouncy.clone(),
    };
    rdm_ext_plans::ops::create_plan(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, rdm_devtools::kinds()),
        CreatePlan {
            project: "p",
            slug: "bouncy-plan",
            title: "Plan",
            implements: ReviewTarget::from(item),
            supersedes: None,
            body: Some("plan body"),
        },
    )
    .expect("plan");
    land(&mut store, "add plan");
    let plan_ref = ReviewTarget::Item(ItemRef::Plan {
        slug: "bouncy-plan".to_owned(),
    });
    let review = |store: &mut GitStore, target: ReviewTarget, implements, verdict, comment| {
        let doc = rdm_ext_reviews::ops::create_review(
            &mut rdm_extkit::test_support::StoreItems::new(store, rdm_devtools::kinds()),
            rdm_ext_reviews::ops::CreateReview {
                project: "p",
                author: "t",
                target,
                body: Some("summary"),
                implements,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .expect("review");
        let id = doc.frontmatter.id;
        if comment {
            rdm_ext_reviews::ops::add_comment(
                &mut rdm_extkit::test_support::StoreItems::new(store, rdm_devtools::kinds()),
                rdm_ext_reviews::ops::AddComment {
                    project: "p",
                    review_id: &id,
                    body: "fix this",
                    doc: None,
                    anchor: None,
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    gating: false,
                },
            )
            .expect("comment");
        }
        // A plan review's verdict is applied through the plans extension,
        // as every surface applies it.
        let mut host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .build();
        rdm_ext_reviews::ops::submit_review(
            &mut rdm_extkit::items::Hosted::new(store, &mut host, rdm_host::CallContext::new(None)),
            "p",
            &id,
            Some(verdict),
        )
        .expect("submit");
        land(store, "review");
    };
    review(
        &mut store,
        plan_ref.clone(),
        None,
        Verdict::RequestChanges,
        true,
    );

    set_phase(
        &mut store,
        &bouncy,
        PhaseStatus::InProgress,
        BodyUpdate::Keep,
    );
    set_phase(
        &mut store,
        &bouncy,
        PhaseStatus::NeedsReview,
        BodyUpdate::Set("MID-FLIGHT EDIT".to_owned()),
    );
    set_phase(
        &mut store,
        &bouncy,
        PhaseStatus::InProgress,
        BodyUpdate::Keep,
    );
    review(
        &mut store,
        ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        },
        Some(plan_ref),
        Verdict::Approve,
        false,
    );
    let run = rdm_ext_runs::ops::create_run(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, rdm_devtools::kinds()),
        CreateRun {
            project: "p",
            driver: RunDriver::Autopilot,
            target: RunTarget::Roadmap("r".to_owned()),
            session_uuid: None,
            args: None,
            now: Timestamp::now(),
        },
    )
    .expect("run")
    .frontmatter
    .id;
    rdm_ext_runs::ops::start_unit(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, rdm_devtools::kinds()),
        "p",
        &run,
        &bouncy,
        Timestamp::now(),
    )
    .expect("unit");
    rdm_ext_runs::ops::end_unit(&mut store, "p", &run, "escalated", Timestamp::now())
        .expect("unit end");
    land(&mut store, "run");
    set_phase(&mut store, &bouncy, PhaseStatus::Done, BodyUpdate::Keep);

    set_phase(
        &mut store,
        &parked,
        PhaseStatus::InProgress,
        BodyUpdate::Keep,
    );
    set_phase(&mut store, &parked, PhaseStatus::Blocked, BodyUpdate::Keep);
    set_phase(
        &mut store,
        &parked,
        PhaseStatus::InProgress,
        BodyUpdate::Keep,
    );
    set_phase(&mut store, &parked, PhaseStatus::Done, BodyUpdate::Keep);

    set_phase(
        &mut store,
        &clean,
        PhaseStatus::InProgress,
        BodyUpdate::Keep,
    );
    set_phase(&mut store, &clean, PhaseStatus::Done, BodyUpdate::Keep);

    for st in ["in-progress", "done"] {
        set_task_status(&mut store, rdm_devtools::kinds(), "p", "chore", st).expect("task update");
        land(&mut store, "task");
    }
    dir
}

#[test]
fn miner_end_to_end_over_a_git_plan_repo() {
    let repo = plan_repo();
    let out_dir = tempfile::tempdir().expect("tempdir");
    let out = out_dir.path().join("corpus.jsonl");
    let o = run(&[
        "mine-estimate-corpus",
        "--root",
        s(repo.path()),
        "--project",
        "p",
        "--out",
        s(&out),
    ]);
    ok(&o);
    let summary: Value =
        serde_json::from_str(measure_support::stderr(&o).trim()).expect("summary json");
    assert_eq!(
        summary["projects"]["p"]["eras"],
        serde_json::json!({"effort": {"mined": 4, "reworkedOrParked": 2, "withTokens": 0}}),
        "{summary}"
    );

    let items = load_corpus(&out).expect("valid corpus");
    let by_id = |suffix: &str| -> &CorpusItem {
        items
            .iter()
            .find(|i| i.id.ends_with(suffix))
            .unwrap_or_else(|| panic!("{suffix} missing from {items:#?}"))
    };
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert!(!ids.iter().any(|i| i.contains("unfinished")), "{ids:?}");

    assert!(items.iter().all(|i| i.project == "p"));

    let bouncy = by_id("bouncy");
    assert_eq!(bouncy.pre_dispatch_body.trim(), "the plan as written");
    assert!(!bouncy.pre_dispatch_body.contains("MID-FLIGHT"));
    assert_eq!(bouncy.era, "effort");
    assert_eq!(
        bouncy.outcome,
        Outcome {
            plan_review_rounds: 1,
            plan_changes_requested: 1,
            superseded_plans: 0,
            code_review_rounds: 1,
            code_changes_requested: 0,
            blocking_findings: 1,
            review_bounces: 1,
            parks: 0,
            escalations: 1,
            dispatch_attempts: Some(1),
            verify_failures: None,
            tokens: None,
        }
    );
    assert_eq!(bouncy.burden, 1 + 1 + 2);

    let parked = by_id("parked");
    assert_eq!(parked.outcome.parks, 1);
    assert_eq!(parked.burden, 2);
    let clean = by_id("clean");
    assert_eq!(clean.burden, 0);
    assert_eq!(clean.outcome.dispatch_attempts, None);
    let chore = by_id("task/chore");
    assert_eq!(chore.kind, "task");
    assert_eq!(chore.pre_dispatch_body.trim(), "task body");
    assert_eq!(chore.recorded_difficulty, None);

    // An exclusion window over everything empties the corpus into a bucket.
    let o = run(&[
        "mine-estimate-corpus",
        "--root",
        s(repo.path()),
        "--project",
        "p",
        "--exclude-window",
        "2000-01-01T00:00:00Z..2100-01-01T00:00:00Z",
        "--out",
        s(&out),
    ]);
    ok(&o);
    let summary: Value =
        serde_json::from_str(measure_support::stderr(&o).trim()).expect("summary json");
    let project = &summary["projects"]["p"];
    assert_eq!(project["eras"], serde_json::json!({}));
    assert_eq!(project["excluded"]["exclusion-window"], 4);
}

/// Projects `alpha` and `beta`, each with one finished task `secret-chore`;
/// beta's was parked on the way.
fn two_project_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = GitStore::init(dir.path()).expect("git init");
    ops::init::init(&mut store).expect("rdm init");
    for (project, statuses) in [
        ("alpha", &["in-progress", "done"][..]),
        (
            "beta",
            &["in-progress", "needs-review", "in-progress", "done"],
        ),
    ] {
        ops::project::create_project(&mut store, project, project).expect("project");
        seed_task(
            &mut store,
            SeedTask {
                project,
                slug: "secret-chore",
                title: "Secret title",
                priority: Priority::Low,
                tags: None,
                body: Some("secret body"),
                close_reason: None,
            },
        )
        .expect("task");
        land(&mut store, "add task");
        for st in statuses {
            set_task_status(
                &mut store,
                rdm_devtools::kinds(),
                project,
                "secret-chore",
                st,
            )
            .expect("task update");
            land(&mut store, "task");
        }
    }
    dir
}

#[test]
fn one_run_mines_several_projects_within_the_era_bounds_it_is_given() {
    let repo = two_project_repo();
    let mine = |extra: &[&str]| {
        let mut args = vec!["mine-estimate-corpus", "--root", s(repo.path())];
        args.extend(extra);
        run(&args)
    };
    // Repeated and comma-separated name the same two projects.
    let o = mine(&["--project", "beta", "--project", "alpha"]);
    let corpus = ok(&o);
    assert_eq!(ok(&mine(&["--project", "beta,alpha"])), corpus);
    let got: Vec<_> = jsonl(&corpus)
        .iter()
        .map(|i| (i["project"].clone(), i["id"].clone(), i["era"].clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("alpha".into(), "task/secret-chore".into(), "effort".into()),
            ("beta".into(), "task/secret-chore".into(), "effort".into()),
        ]
    );
    let text = measure_support::stderr(&o);
    assert!(!text.to_lowercase().contains("secret"), "{text}");
    let summary: Value = serde_json::from_str(text.trim()).expect("summary json");
    let era = |reworked: u64| serde_json::json!({"effort": {"mined": 1, "reworkedOrParked": reworked, "withTokens": 0}});
    assert_eq!(summary["projects"]["alpha"]["eras"], era(0));
    assert_eq!(summary["projects"]["beta"]["eras"], era(1));

    let later = [
        "--project",
        "alpha",
        "--tier-era-start",
        "2990-01-01T00:00:00Z",
        "--effort-era-start",
        "2991-01-01T00:00:00Z",
    ];
    assert_eq!(jsonl(&ok(&mine(&later)))[0]["era"], "pre-tier");
    let mut reversed = later;
    reversed.swap(3, 5);
    let e = fails(&mine(&reversed));
    assert!(e.contains("--tier-era-start"), "{e}");
    let e = fails(&mine(&["--project", "alpha,nope"]));
    assert!(e.contains("nope"), "{e}");
}

/// A plan repo with `project` and one finished task that `run` dispatched.
fn repo_with_run(project: &str, task: &str, run: rdm_ext_runs::model::Run) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = GitStore::init(dir.path()).expect("git init");
    ops::init::init(&mut store).expect("rdm init");
    ops::project::create_project(&mut store, project, project).expect("project");
    seed_task(
        &mut store,
        SeedTask {
            project,
            slug: task,
            title: "Chore",
            priority: Priority::Low,
            tags: None,
            body: Some("body"),
            close_reason: None,
        },
    )
    .expect("task");
    land(&mut store, "add task");
    for st in ["in-progress", "done"] {
        set_task_status(&mut store, rdm_devtools::kinds(), project, task, st).expect("task");
        land(&mut store, "task");
    }
    let id = run.id.clone();
    let doc = rdm_core::document::Document {
        frontmatter: run,
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_runs::ops::write_run(&mut store, project, &id, &doc).expect("run");
    land(&mut store, "run");
    dir
}

#[test]
fn a_mined_item_takes_its_tokens_from_the_dispatch_index_file() {
    use rdm_ext_runs::model::{Run, RunStatus, RunUnit};

    let (started, ended) = (
        "2026-11-02T10:00:00Z".parse().expect("time"),
        "2026-11-02T11:00:00Z".parse().expect("time"),
    );
    let run_record = Run {
        id: "run-1".to_owned(),
        project: "demo".to_owned(),
        driver: RunDriver::DispatchPhase,
        target: RunTarget::Task("chore".to_owned()),
        session_uuid: None,
        args: None,
        status: RunStatus::Closed,
        started,
        ended: Some(ended),
        stop_reason: Some("done".to_owned()),
        units: vec![RunUnit {
            unit: "chore".to_owned(),
            attempt: 1,
            started,
            ended: Some(ended),
            outcome: Some("reviewed".to_owned()),
            rounds: Vec::new(),
        }],
    };
    let repo = repo_with_run("demo", "chore", run_record);
    let files = tempfile::tempdir().expect("tempdir");
    let index = files.path().join("index.jsonl");
    let record = serde_json::json!({
        "project": "demo", "run": "run-1", "unit": "chore", "item": "task/chore",
        "attempt": 1, "outcome": "reviewed",
        "startedAt": started, "endedAt": ended, "tokens": 1234, "roles": {},
        "planner": null, "implementer": null,
        "implementationStartedAt": null, "implementers": [],
    });
    std::fs::write(&index, format!("{record}\n")).expect("write");
    let mine = |extra: &[&str]| -> Value {
        let mut args = vec!["mine-estimate-corpus", "--root", s(repo.path())];
        args.extend(["--project", "demo"]);
        args.extend(extra);
        let mut items = jsonl(&ok(&run(&args)));
        assert_eq!(items.len(), 1);
        items.remove(0)["outcome"]["tokens"].take()
    };
    // With no transcript to read, only the index can say.
    assert_eq!(mine(&[]), Value::Null);
    assert_eq!(mine(&["--dispatch-index", s(&index)]), 1234);

    std::fs::write(&index, "{}\n").expect("write");
    let mut args = vec!["mine-estimate-corpus", "--root", s(repo.path())];
    args.extend(["--project", "demo", "--dispatch-index", s(&index)]);
    let e = fails(&run(&args));
    assert!(e.contains("index.jsonl") && e.contains("line 1"), "{e}");
}

fn two_item_corpus(dir: &Path) -> PathBuf {
    let item = |id: &str, body: &str| CorpusItem {
        project: "p".to_owned(),
        id: id.to_owned(),
        kind: "task".to_owned(),
        title: id.to_owned(),
        dispatch_sha: "abc".to_owned(),
        dispatched_at: "2026-10-01T00:00:00Z".to_owned(),
        era: "effort".to_owned(),
        split: "heldout".to_owned(),
        pre_dispatch_body: body.to_owned(),
        recorded_difficulty: None,
        final_status: "done".to_owned(),
        outcome: Outcome::default(),
        burden: 0,
        dispatch_units: 0,
        dispatch_units_with_tokens: 0,
        planner: None,
        implementer: None,
        implementation_start: None,
        plan: None,
        plan_absent: Some(PlanAbsent::NoPlan),
        plan_rounds: Vec::new(),
        planning: StageOutcome::default(),
        implementation: StageOutcome::default(),
    };
    let path = dir.join("corpus.jsonl");
    std::fs::write(
        &path,
        to_jsonl(&[
            item("task/a", "Rename one flag."),
            item("task/b", "Rewrite the storage layer."),
        ])
        .expect("jsonl"),
    )
    .expect("write corpus");
    path
}

#[test]
fn prompts_come_from_the_estimator_modules_own_builder() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let corpus = two_item_corpus(tmp.path());
    let out = tmp.path().join("prompts.jsonl");
    ok(&run(&[
        "estimate-eval",
        "prompts",
        "--corpus",
        s(&corpus),
        "--split",
        "all",
        "--out",
        s(&out),
    ]));
    let prompts = jsonl(&std::fs::read_to_string(&out).expect("prompts"));
    assert_eq!(prompts.len(), 2);

    let mut node = NodeEstimatorPrompt::start(&default_estimator_lib(), DEFAULT_HOST_TIMEOUT)
        .unwrap_or_else(|e| panic!("{e}"));
    for (p, body) in prompts
        .iter()
        .zip(["Rename one flag.", "Rewrite the storage layer."])
    {
        assert_eq!(
            p["prompt"].as_str(),
            Some(node.build(body).unwrap().as_str())
        );
    }
    node.shutdown().expect("shutdown");

    // A candidate copy with an edited buildEstimatorPrompt changes the hash.
    let original = std::fs::read_to_string(default_estimator_lib()).expect("estimate.mjs");
    let edited = original.replacen(
        "You are a difficulty-estimation agent",
        "You are a CANDIDATE difficulty-estimation agent",
        1,
    );
    assert_ne!(original, edited);
    let candidate = tmp.path().join("estimate.mjs");
    std::fs::write(&candidate, edited).expect("candidate");
    let out2 = tmp.path().join("prompts2.jsonl");
    ok(&run(&[
        "estimate-eval",
        "prompts",
        "--corpus",
        s(&corpus),
        "--split",
        "all",
        "--estimator-lib",
        s(&candidate),
        "--out",
        s(&out2),
    ]));
    let prompts2 = jsonl(&std::fs::read_to_string(&out2).expect("prompts"));
    assert_ne!(prompts[0]["promptSha256"], prompts2[0]["promptSha256"]);
    assert_ne!(
        prompts[0]["estimatorLibSha256"],
        prompts2[0]["estimatorLibSha256"]
    );
    assert!(
        prompts2[0]["prompt"]
            .as_str()
            .unwrap()
            .contains("CANDIDATE")
    );
}

/// Writes a fake rater: it records its cwd, the number of entries in it
/// and `RDM_ROOT`, then answers with a real `claude -p --output-format json`
/// envelope whose `result` names the difficulty the prompt text spells.
fn fake_rater(dir: &Path) -> (PathBuf, PathBuf) {
    let record = dir.join("calls.txt");
    let bin = dir.join("rater");
    let script = format!(
        r#"#!/bin/sh
d=$(cat)
printf '%s|%s|%s\n' "$PWD" "$(ls -A | wc -l | tr -d ' ')" "${{RDM_ROOT-unset}}" >> "{record}"
printf '{{"type":"result","subtype":"success","is_error":false,"result":"{{\\"stem\\":\\"x\\",\\"difficulty\\":\\"%s\\",\\"justification\\":\\"j\\"}}","session_id":"s","usage":{{"input_tokens":1,"output_tokens":1}}}}' "$d"
"#,
        record = s(&record)
    );
    std::fs::write(&bin, script).expect("rater");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    (bin, record)
}

#[test]
fn rate_is_blind_ordered_and_never_coerces() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (bin, record) = fake_rater(tmp.path());
    let answers = ["hard", "trivial", "GARBAGE", "easy", "moderate", "hard"];
    let prompts: Vec<Value> = answers
        .iter()
        .enumerate()
        .map(|(i, a)| {
            serde_json::json!({
                "project": "p",
                "id": format!("task/t{i}"),
                "prompt": a,
                "promptSha256": format!("sha{i}"),
                "estimatorLibSha256": "lib",
            })
        })
        .collect();
    let prompts_path = tmp.path().join("prompts.jsonl");
    std::fs::write(&prompts_path, to_jsonl(&prompts).expect("jsonl")).expect("prompts");
    let out = tmp.path().join("ratings.jsonl");
    let home = tempfile::tempdir().expect("home");
    ok(&run_with(
        &[
            "estimate-eval",
            "rate",
            "--prompts",
            s(&prompts_path),
            "--rater-cmd",
            s(&bin),
            "--concurrency",
            "3",
            "--out",
            s(&out),
        ],
        &[("HOME", s(home.path())), ("RDM_ROOT", "/must/not/leak")],
    ));
    let ratings = jsonl(&std::fs::read_to_string(&out).expect("ratings"));
    let ids: Vec<&str> = ratings.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "task/t0", "task/t1", "task/t2", "task/t3", "task/t4", "task/t5"
        ]
    );
    let got: Vec<Option<&str>> = ratings.iter().map(|r| r["difficulty"].as_str()).collect();
    assert_eq!(
        got,
        [
            Some("hard"),
            Some("trivial"),
            None,
            Some("easy"),
            Some("moderate"),
            Some("hard")
        ]
    );
    assert!(ratings[2]["error"].as_str().is_some());
    assert!(ratings.iter().all(|r| r["project"] == "p"));
    assert_eq!(ratings[0]["promptSha256"], "sha0");

    let calls = std::fs::read_to_string(&record).expect("record");
    assert_eq!(calls.lines().count(), 6);
    for line in calls.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        assert_ne!(parts[0], s(&measure_support::repo_root()), "{line}");
        assert_eq!(parts[1], "0", "the rater's cwd is empty: {line}");
        assert_eq!(parts[2], "unset", "RDM_ROOT is stripped: {line}");
    }
}

#[test]
fn rate_without_a_rater_command_runs_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prompts = tmp.path().join("prompts.jsonl");
    std::fs::write(&prompts, "").expect("prompts");
    let err = fails(&run(&["estimate-eval", "rate", "--prompts", s(&prompts)])).to_lowercase();
    assert!(err.contains("rater-cmd"), "{err}");
}

/// Mines the synthetic history with the checked-in index and exclusions:
/// the corpus, its commit ids replaced by their labels, and the summary.
fn mine_the_synthetic_history() -> (String, Value) {
    let history = synthetic_history::build();
    let o = run(&[
        "mine-estimate-corpus",
        "--root",
        s(history.root()),
        "--project",
        synthetic_history::PROJECT,
        "--dispatch-index",
        s(&fixture("estimate-history/dispatch-index.jsonl")),
        "--exclusions",
        s(&fixture("estimate-history/exclusions.json")),
    ]);
    let corpus = history.relabel(&ok(&o));
    (corpus, json(measure_support::stderr(&o).trim()))
}

fn score_the_synthetic_ratings() -> String {
    ok(&run(&[
        "estimate-eval",
        "score",
        "--corpus",
        s(&synthetic_corpus()),
        "--ratings",
        s(&fixture("estimate-history/ratings.jsonl")),
    ]))
}

fn synthetic_corpus() -> PathBuf {
    fixture("estimate-history/corpus.jsonl")
}

fn synthetic_score() -> PathBuf {
    fixture("estimate-history/expected/score.json")
}

#[test]
fn mining_the_synthetic_history_gives_the_checked_in_corpus() {
    let (corpus, summary) = mine_the_synthetic_history();
    let none = serde_json::json!({"count": 0, "positions": []});
    assert_eq!(summary["unmatchedExclusions"], none);
    // Written out, so that a regenerated corpus cannot quietly lose a case.
    let project = synthetic_history::PROJECT;
    assert_eq!(
        summary["projects"],
        serde_json::json!({project: {
            "eras": {
                "pre-tier": {"mined": 3, "reworkedOrParked": 2, "withTokens": 0},
                "tier": {"mined": 4, "reworkedOrParked": 3, "withTokens": 0},
                "effort": {"mined": 7, "reworkedOrParked": 3, "withTokens": 6},
            },
            "bySplit": {"dev": 9, "heldout": 5},
            "implementationStart": {
                "dispatch": 5, "plan-approval": 4, "dispatch-index": 4, "unknown": 1,
            },
            "plans": {"recorded": 6, "no-plan": 6, "not-approved": 1, "not-committed": 1},
            "observed": {"planning": 8, "implementation": 8},
            "excluded": {
                "exclusion-window": 1,
                "excluded-item": 1,
                "wont-fix": 1,
                "collapsed-dispatch": 1,
                "no-pre-dispatch-revision": 1,
            },
        }})
    );
    let want = golden(&synthetic_corpus());
    for (got, want) in corpus.lines().zip(want.lines()) {
        assert_eq!(json(got), json(want));
    }
    assert_eq!(corpus, want);
}

#[test]
fn scoring_the_synthetic_ratings_gives_the_checked_in_score() {
    assert_eq!(score_the_synthetic_ratings(), golden(&synthetic_score()));
}

/// Writes the corpus and the score the two tests above compare with. Run it
/// after changing the synthetic history, the index, the exclusions or the
/// ratings, or what the miner or the scorer writes, and read the diff.
#[test]
#[ignore = "generator: rewrites the checked-in synthetic corpus and score; run deliberately with `cargo test -p rdm-devtools --test measure_estimate_history regenerate_the_synthetic_corpus_and_score -- --ignored`"]
fn regenerate_the_synthetic_corpus_and_score() {
    let (corpus, _) = mine_the_synthetic_history();
    std::fs::write(synthetic_corpus(), corpus).expect("write the corpus");
    std::fs::write(synthetic_score(), score_the_synthetic_ratings()).expect("write the score");
}

#[test]
fn prompts_and_score_refuse_to_run_without_a_corpus() {
    let ratings = fixture("estimate-history/ratings.jsonl");
    for args in [
        &["estimate-eval", "prompts"][..],
        &["estimate-eval", "score", "--ratings", s(&ratings)],
    ] {
        let o = run(args);
        let e = fails(&o);
        assert!(e.contains("--corpus"), "{e}");
        assert_eq!(measure_support::stdout(&o), "");
    }
}
