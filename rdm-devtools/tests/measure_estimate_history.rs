//! Integration tests for `rdm-measure mine-estimate-corpus` and
//! `rdm-measure estimate-eval prompts|rate|score`.

mod measure_support;

use std::path::{Path, PathBuf};

use chrono::Utc;
use measure_support::{fails, fixture, ok, run, run_with};
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{PhaseStatus, Priority, ReviewTarget, TaskStatus, Verdict};
use rdm_core::ops::{self, BodyUpdate};
use rdm_core::store::Store;
use rdm_devtools::measure::estimate_history::corpus::{
    CorpusItem, ERAS, Outcome, load_corpus, to_jsonl,
};
use rdm_devtools::measure::estimate_history::prompt::{
    EstimatorPrompt, NodeEstimatorPrompt, default_estimator_lib,
};
use rdm_devtools::measure::review_rules::DEFAULT_HOST_TIMEOUT;
use rdm_ext_plans::ops::CreatePlan;
use rdm_ext_runs::model::{RunDriver, RunTarget};
use rdm_ext_runs::ops::CreateRun;
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, edit_phase, seed_phase, seed_roadmap,
};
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
    edit_phase(store, "p", "r", stem, |doc| {
        let phase = &mut doc.frontmatter;
        phase.status = status;
        phase.completed = status
            .is_terminal()
            .then(|| chrono::Local::now().date_naive());
        phase.commit = None;
        phase.review_sha = None;
        phase.review_branch = None;
        body.apply(&mut doc.body).expect("apply body");
    })
    .expect("update phase");
    land(store, &format!("{stem} -> {status}"));
}

fn new_phase(store: &mut GitStore, slug: &str, body: &str) -> String {
    let doc = seed_phase(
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
    rdm_extkit::test_support::seed::legacy_stem(doc.frontmatter.phase, slug)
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
        &mut rdm_extkit::test_support::StoreItems::new(&mut store),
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
            &mut rdm_extkit::test_support::StoreItems::new(store),
            rdm_ext_reviews::ops::CreateReview {
                project: "p",
                author: "t",
                target,
                body: Some("summary"),
                implements,
                change_branch: None,
                follows: None,
            },
        )
        .expect("review");
        let id = doc.frontmatter.id;
        if comment {
            rdm_ext_reviews::ops::add_comment(
                &mut rdm_extkit::test_support::StoreItems::new(store),
                rdm_ext_reviews::ops::AddComment {
                    project: "p",
                    review_id: &id,
                    body: "fix this",
                    doc: None,
                    anchor: None,
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                },
            )
            .expect("comment");
        }
        // A plan review's verdict is applied through the plans extension,
        // as every surface applies it.
        let mut host = rdm_host::ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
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
        &mut rdm_extkit::test_support::StoreItems::new(&mut store),
        CreateRun {
            project: "p",
            driver: RunDriver::Autopilot,
            target: RunTarget::Roadmap("r".to_owned()),
            session_uuid: None,
            args: None,
            now: Utc::now(),
        },
    )
    .expect("run")
    .frontmatter
    .id;
    rdm_ext_runs::ops::start_unit(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store),
        "p",
        &run,
        &bouncy,
        Utc::now(),
    )
    .expect("unit");
    rdm_ext_runs::ops::end_unit(&mut store, "p", &run, "escalated", Utc::now()).expect("unit end");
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

    for st in [TaskStatus::InProgress, TaskStatus::Done] {
        set_task_status(&mut store, "p", "chore", st).expect("task update");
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
    assert_eq!(summary["mined"], 4, "{summary}");

    let items = load_corpus(&out).expect("valid corpus");
    let by_id = |suffix: &str| -> &CorpusItem {
        items
            .iter()
            .find(|i| i.id.ends_with(suffix))
            .unwrap_or_else(|| panic!("{suffix} missing from {items:#?}"))
    };
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert!(!ids.iter().any(|i| i.contains("unfinished")), "{ids:?}");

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
    assert_eq!(summary["mined"], 0);
    assert_eq!(summary["excluded"]["exclusion-window"], 4);
}

#[test]
fn the_frozen_corpus_loads_validates_and_covers_every_era() {
    let items = load_corpus(&fixture("estimate-history/corpus.jsonl")).expect("valid corpus");
    for era in ERAS {
        assert!(
            items.iter().any(|i| i.era == era),
            "no corpus item in era {era}"
        );
    }
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    // Strictly increasing: sorted, and therefore unique.
    if let Some(w) = ids.windows(2).find(|w| w[0] >= w[1]) {
        panic!("ids are not unique and sorted: {:?} then {:?}", w[0], w[1]);
    }
}

fn two_item_corpus(dir: &Path) -> PathBuf {
    let item = |id: &str, body: &str| CorpusItem {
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

#[test]
fn score_of_the_baseline_matches_the_golden() {
    let got = ok(&run(&[
        "estimate-eval",
        "score",
        "--corpus",
        s(&fixture("estimate-history/corpus.jsonl")),
        "--ratings",
        s(&fixture("estimate-history/baseline-ratings.jsonl")),
        "--format",
        "json",
    ]));
    let want = std::fs::read_to_string(fixture("estimate-history/expected/baseline-score.json"))
        .expect("golden");
    assert_eq!(got, want);
}

/// A task [`seed_task`] writes. `priority` defaults to medium, `tags` to
/// none and `body` to empty.
#[derive(Debug, Clone)]
struct SeedTask<'a> {
    project: &'a str,
    slug: &'a str,
    title: &'a str,
    priority: rdm_core::model::Priority,
    tags: Option<Vec<String>>,
    body: Option<&'a str>,
}

impl Default for SeedTask<'_> {
    fn default() -> Self {
        SeedTask {
            project: "",
            slug: "",
            title: "",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: None,
        }
    }
}

/// Writes `req` as an open task created today, straight through the task
/// kind's typed view: the task operations live in the tasks extension.
fn seed_task(
    store: &mut impl rdm_core::store::Store,
    req: SeedTask<'_>,
) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
    let doc = rdm_core::document::Document {
        frontmatter: rdm_core::model::Task {
            project: req.project.to_string(),
            title: req.title.to_string(),
            status: rdm_core::model::TaskStatus::Open,
            priority: req.priority,
            created: chrono::Local::now().date_naive(),
            tags: rdm_core::tags::normalize_optional_tags(req.tags),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: req.body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(store, req.project, req.slug, &doc)?;
    Ok(doc)
}

/// Moves task `slug` of `project` to `status` through the task kind's typed
/// view, stamping `completed` today on a terminal status and clearing it
/// otherwise.
fn set_task_status(
    store: &mut impl rdm_core::store::Store,
    project: &str,
    slug: &str,
    status: rdm_core::model::TaskStatus,
) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
    let mut doc = rdm_core::io::load_task(store, project, slug)?;
    doc.frontmatter.status = status;
    doc.frontmatter.completed = status
        .is_terminal()
        .then(|| chrono::Local::now().date_naive());
    rdm_core::io::write_task(store, project, slug, &doc)?;
    Ok(doc)
}
