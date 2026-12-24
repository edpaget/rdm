//! The code engine's source-bound standalone path, driven and then executed.
//!
//! Executes the real `.claude/workflows/rdm-wf-review-refute-fix.js` driver
//! (loaded with `Host::load_driver`) under a Rust-scripted reviewer fleet,
//! then runs the `gateScript` / `persistScript` it returns under `/bin/bash`
//! (the system bash — bash 3.2 on macOS) against `CARGO_BIN_EXE_rdm` in a
//! per-test plan repo, and asserts on the plan state read back through the
//! binary. The lib cases import `.claude/workflows/lib/review.mjs`.
//!
//! Each test owns its fixture: a plan repo whose default project is the
//! decoy (so a dropped `--project` misses), project `rev-verify` with roadmap
//! `rm-rev` (phases `phase-1-clean`, `phase-2-dirty`), task
//! `standalone-task` and plan `rev-verify-plan`; a source repo with the
//! roadmap and task worktrees registered through `rdm worktree add` and one
//! pinned commit on each. Scripts run with `PATH=/usr/bin:/bin`, so only the
//! binary the engine was handed can run. Ported from a retired Node test of
//! the review driver; see
//! `docs/test-migration-inventory.md` § "Phase 3".

use std::path::{Path, PathBuf};
use std::time::Duration;

use rdm_core::model::AnchorState;
use rdm_devtools::workflow::Host;
use serde_json::{Value, json};

use crate::plan_fixture::{
    OpenStdin, Pin, PlanRepo, Run, Shell, SourceRepo, branch, commit_file, pin, rev, review_id,
};
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, Failure, Js, Lib, Outcome, REVIEW_ENGINE, Reply, bundle_reply, defect, infra, merge,
    observation, run_driver, run_real, structural,
};

pub(crate) const PROJECT: &str = "rev-verify";
const ROADMAP: &str = "rm-rev";
const TASK: &str = "standalone-task";
const PLAN: &str = "rev-verify-plan";
const AC_BODY: &str = "## Acceptance criteria\n\n- AC1: it works";
/// Finding dimensions a planted finding list is spread across, in order.
const DIMS: [&str; 6] = [
    "correctness",
    "tests",
    "architecture",
    "api-docs",
    "changelog",
    "security",
];

pub(crate) struct Fx {
    pub(crate) repo: PlanRepo,
    pub(crate) roadmap_pin: Pin,
    pub(crate) task_pin: Pin,
}

impl Fx {
    pub(crate) fn roadmap_wt(&self) -> PathBuf {
        PathBuf::from(&self.roadmap_pin.source)
    }
}

fn phase_seed(slug: &'static str, n: &'static str) -> Vec<&'static str> {
    vec![
        "phase",
        "create",
        slug,
        "--title",
        slug,
        "--number",
        n,
        "--body",
        AC_BODY,
        "--no-edit",
        "--roadmap",
        ROADMAP,
        "--project",
        PROJECT,
    ]
}

pub(crate) fn fixture() -> Result<Fx, Failure> {
    let repo = PlanRepo::with_decoy(&[PROJECT])?;
    let implements = format!("phase/{ROADMAP}/phase-2-dirty");
    repo.seed(&[
        &[
            "roadmap",
            "create",
            ROADMAP,
            "--title",
            "Review RM",
            "--body",
            "seed",
            "--no-edit",
            "--project",
            PROJECT,
        ],
        &phase_seed("clean", "1"),
        &phase_seed("dirty", "2"),
        &[
            "task",
            "create",
            TASK,
            "--title",
            "Standalone",
            "--body",
            AC_BODY,
            "--no-edit",
            "--project",
            PROJECT,
        ],
        &[
            "plan",
            "create",
            PLAN,
            "--title",
            "Review Verify Plan",
            "--implements",
            &implements,
            "--body",
            "the approved plan",
            "--no-edit",
            "--project",
            PROJECT,
        ],
    ])?;
    let src = SourceRepo::init(&repo)?;
    let rw = src.add_worktree(&repo, ROADMAP, PROJECT)?;
    let roadmap_pin = pin(&rw, &["roadmap-work.txt", "dir/roadmap-work.txt"])?;
    let tw = src.add_worktree(&repo, &format!("task/{TASK}"), PROJECT)?;
    let task_pin = pin(&tw, &["task-work.txt"])?;
    Ok(Fx {
        repo,
        roadmap_pin,
        task_pin,
    })
}

/// The engine arguments every source-bound case shares, plus `extra`. They opt
/// in to running reproductions.
pub(crate) fn args(pin: &Pin, extra: Value) -> Value {
    merge(&[
        json!({ "mode": "code", "rdmBin": rdm_bin(), "project": PROJECT, "gate": true, "worktreeId": "review-1" }),
        pin.args(),
        extra,
    ])
}

/// Phase-target arguments for `phase` on the roadmap pin.
fn phase_args(fx: &Fx, phase: &str, extra: Value) -> Value {
    args(
        &fx.roadmap_pin,
        merge(&[json!({ "roadmap": ROADMAP, "phase": phase }), extra]),
    )
}

/// Persist-only arguments naming the approved plan, on `phase-2-dirty`.
pub(crate) fn persist_args(pin: &Pin) -> Value {
    args(
        pin,
        json!({ "gate": false, "persist": true, "implements": format!("plan/{PLAN}"),
                "roadmap": ROADMAP, "phase": "phase-2-dirty" }),
    )
}

/// A fleet whose `ac` finder reports one PASS row, whose other finders each
/// plant the next of `findings` (spread across [`DIMS`]), whose refuters
/// confirm everything, and whose consolidator resolves `null` (so the pipeline
/// fails open to singletons, the pre-consolidation behaviour). A
/// cross-provider finder (`find-cross:`) resolves `null`, as one whose model id
/// the gateway rejected does.
pub(crate) fn fleet(findings: Vec<Value>) -> Agent {
    fleet_with_ac(
        json!([{ "criterion": "AC1: it works", "status": "PASS", "evidence": "the tests cover it" }]),
        findings,
    )
}

/// [`fleet`] whose `ac` finder reports the rows `ac` instead of one PASS row.
fn fleet_with_ac(ac: Value, findings: Vec<Value>) -> Agent {
    Agent::scripted(move |call| {
        let label = call.label.as_str();
        if label == "find:code:ac" {
            return Reply::Value(json!({ "ac": ac, "findings": [] }));
        }
        for (dim, f) in DIMS.iter().zip(&findings) {
            if label == format!("find:code:{dim}") {
                return Reply::Value(json!({ "findings": [f] }));
            }
        }
        if label.starts_with("refute:") {
            return bundle_reply(&json!({}), call);
        }
        if label.starts_with("consolidate:") || label.starts_with("find-cross:") {
            return Reply::Null;
        }
        Reply::Value(json!({ "findings": [] }))
    })
}

/// Runs the engine with `args` under [`fleet`]; a throw is a failure.
pub(crate) fn drive(
    lib: &Lib,
    args: Value,
    findings: Vec<Value>,
) -> Result<(Value, Agent), Failure> {
    let agent = fleet(findings);
    let out = run_driver(lib, REVIEW_ENGINE, args, &agent)?.map_err(Failure::Js)?;
    Ok((out, agent))
}

pub(crate) fn strict() -> Run {
    Run::bare().shell(Shell::BashStrict)
}

fn plain() -> Run {
    Run::bare().shell(Shell::Bash)
}

fn phase_status(fx: &Fx, stem: &str) -> Result<Value, Failure> {
    Ok(fx.repo.phase(PROJECT, ROADMAP, stem)?["status"].clone())
}

fn task_status(fx: &Fx) -> Result<Value, Failure> {
    Ok(fx.repo.task(PROJECT, TASK)?["status"].clone())
}

/// Runs the returned persist ladder to success and returns `(review, stdout)`.
pub(crate) fn land(fx: &Fx, result: &Value) -> Result<(Value, String), Failure> {
    let script = result["persistScript"]
        .as_str()
        .ok_or_else(|| Failure::Check(format!("a persist:true run emits a ladder: {result}")))?;
    let out = fx.repo.run_ok(&strict(), script)?;
    let id = review_id(&out)
        .ok_or_else(|| Failure::Check(format!("the ladder prints the id it created: {out}")))?;
    Ok((fx.repo.review(PROJECT, &id)?, out))
}

fn has_line(out: &str, line: &str) -> bool {
    out.lines().any(|l| l == line)
}

fn comments(review: &Value) -> Vec<Value> {
    review["comments"].as_array().cloned().unwrap_or_default()
}

/// The comment whose body carries `needle` (a finding id the test planted).
fn comment_with(review: &Value, needle: &str) -> Result<Value, Failure> {
    comments(review)
        .into_iter()
        .find(|c| c["body"].as_str().is_some_and(|b| b.contains(needle)))
        .ok_or_else(|| Failure::Check(format!("no comment carries {needle}: {review}")))
}

/// The lost anchors are a review-level count, never a comment: the review
/// reports `degraded` of them and holds no `persist-note` comment.
fn assert_degraded_count(review: &Value, degraded: u32) -> Outcome {
    check_eq!(
        review["anchors_degraded"],
        json!(degraded),
        "the review-level degraded-anchor count"
    );
    check!(
        !comments(review).iter().any(|c| c["body"]
            .as_str()
            .is_some_and(|b| b.starts_with("persist-note"))),
        "no note comment is written: {review}"
    );
    Ok(())
}

/// Resolves every comment of `review` (`wont-fix`, with a reply) and then
/// closes it, as triage does; returns the review re-read.
fn close(fx: &Fx, review: &Value) -> Result<Value, Failure> {
    let id = review["id"].as_str().unwrap_or_default().to_owned();
    for c in comments(review) {
        let n = c["id"].to_string();
        let out = fx.repo.rdm(
            "triage",
            &[
                "review",
                "update",
                &id,
                "--comment",
                &n,
                "--status",
                "wont-fix",
                "--reply",
                "Recorded.",
                "--project",
                PROJECT,
            ],
        )?;
        check!(
            out.status.success(),
            "resolving comment {n} of {id}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = fx.repo.rdm(
        "triage",
        &[
            "review",
            "update",
            &id,
            "--state",
            "addressed",
            "--project",
            PROJECT,
        ],
    )?;
    check!(
        out.status.success(),
        "closing {id} once every comment is terminal: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    fx.repo.review(PROJECT, &id)
}

/// [`close`], asserting the review then reads `addressed`.
fn assert_closes(fx: &Fx, review: &Value) -> Outcome {
    let closed = close(fx, review)?;
    check_eq!(
        closed["state"],
        json!("addressed"),
        "the review closes once each finding comment is resolved"
    );
    Ok(())
}

fn no_anchor(c: &Value) -> bool {
    c.get("anchor").is_none_or(Value::is_null)
}

/// The `anchor` header the persisted comment body parses back to.
fn header_anchor(js: &mut Js, c: &Value) -> Result<Value, Failure> {
    let h = js.call("parseCommentHeader", vec![c["body"].clone()])?;
    Ok(h.get("anchor").cloned().unwrap_or(Value::Null))
}

/// A planted finding of `kind`, `defect` or `observation`, that names no place
/// beyond what `extra` says.
pub(crate) fn finding(id: &str, kind: &str, extra: Value) -> Value {
    let mut f = if kind == "defect" {
        defect(id, json!({}))
    } else {
        observation(id, json!({}))
    };
    if let Some(o) = f.as_object_mut() {
        o.remove("location");
    }
    merge(&[f, extra])
}

/// Commits on `wt`'s branch: `before` ends at the pinned base, `after` at the
/// pinned head.
fn range(wt: &Path, before: &[(&str, &str)], after: &[(&str, &str)]) -> Pin {
    for (f, c) in before {
        commit_file(wt, f, c, &format!("feat: {f}"));
    }
    let base = rev(wt, "HEAD");
    for (f, c) in after {
        commit_file(wt, f, c, &format!("feat: change {f}"));
    }
    Pin {
        source: wt.to_string_lossy().into_owned(),
        base,
        expected_head: rev(wt, "HEAD"),
        expected_branch: branch(wt),
    }
}

fn make_executable(path: &Path) -> Outcome {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(infra)
}

// --- Gate ladders ------------------------------------------------------------

#[test]
fn clean_review_gates_phase_to_reviewed() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = drive(lib, phase_args(&fx, "phase-1-clean", json!({})), vec![])?;
        check_eq!(r["outcome"], json!("reviewed"), "a clean review");
        check_eq!(r["status"], json!("reviewed"), "maps to reviewed");
        check_eq!(
            r["writesCompletion"],
            json!(true),
            "a reviewed outcome tells the lander it may write the trailer"
        );
        check_eq!(
            phase_status(&fx, "phase-1-clean")?,
            json!("not-started"),
            "nothing is written before the ladder runs"
        );
        let script = r["gateScript"].as_str().unwrap_or_default();
        check!(!script.is_empty(), "gate:true emits a ladder: {r}");
        fx.repo.run_ok(&strict(), script)?;
        check_eq!(
            phase_status(&fx, "phase-1-clean")?,
            json!("reviewed"),
            "the executed ladder drove the phase to reviewed"
        );
        Ok(())
    });
}

#[test]
fn rework_gates_phase_to_in_progress() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = drive(
            lib,
            phase_args(&fx, "phase-2-dirty", json!({})),
            vec![finding(
                "real-bug",
                "defect",
                json!({ "what_fails": "it drops a write" }),
            )],
        )?;
        check_eq!(r["outcome"], json!("rework"), "a live blocker reworks");
        check_eq!(
            r["writesCompletion"],
            json!(false),
            "rework never authorises a completion trailer"
        );
        check_eq!(
            r["findings"].as_array().map(Vec::len),
            Some(1),
            "the blocker survived"
        );
        fx.repo
            .run_ok(&strict(), r["gateScript"].as_str().unwrap_or_default())?;
        check_eq!(
            phase_status(&fx, "phase-2-dirty")?,
            json!("in-progress"),
            "the ladder parked the phase for rework"
        );
        Ok(())
    });
}

#[test]
fn task_target_gates_via_task_update() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = drive(lib, args(&fx.task_pin, json!({ "task": TASK })), vec![])?;
        check_eq!(r["task"], json!(TASK), "a task result names the task");
        check!(
            r.get("roadmap").is_none() && r.get("phase").is_none(),
            "a task result carries no roadmap/phase identity: {r}"
        );
        check_eq!(r["outcome"], json!("reviewed"), "clean");
        check_eq!(task_status(&fx)?, json!("open"), "nothing written yet");
        fx.repo
            .run_ok(&strict(), r["gateScript"].as_str().unwrap_or_default())?;
        check_eq!(
            task_status(&fx)?,
            json!("reviewed"),
            "the ladder drove the task to reviewed"
        );
        Ok(())
    });
}

#[test]
fn refused_gate_write_fails_plain_shell() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = drive(lib, phase_args(&fx, "phase-1-clean", json!({})), vec![])?;
        // Fault injection: move the branch on, so the pinned head is no longer
        // the checkout's and the binding makes the real binary refuse.
        commit_file(
            &fx.roadmap_wt(),
            "moved-on.txt",
            "later\n",
            "feat: moved on",
        );
        let out = fx
            .repo
            .run(&plain(), r["gateScript"].as_str().unwrap_or_default())?;
        check!(
            !out.status.success(),
            "a refused write fails the ladder in a plain shell, not masked by the trailing read-back"
        );
        check!(
            phase_status(&fx, "phase-1-clean")? != json!("reviewed"),
            "the refused ladder did not stamp reviewed"
        );
        Ok(())
    });
}

#[test]
fn gate_false_writes_nothing() {
    run_real(|lib| {
        let fx = fixture()?;
        let before = fx.repo.snapshot()?;
        let (r, _) = drive(
            lib,
            phase_args(&fx, "phase-1-clean", json!({ "gate": false })),
            vec![],
        )?;
        check_eq!(r["outcome"], json!("reviewed"), "the verdict is returned");
        check!(
            r.get("gateCommands").is_none() && r.get("gateScript").is_none(),
            "no ladder when the caller keeps its own gate: {r}"
        );
        check_eq!(
            fx.repo.snapshot()?,
            before,
            "the plan repo is untouched by the call"
        );
        Ok(())
    });
}

/// Ported from main's retired review-driver Node test (0f83454): `findEffort` /
/// `verifyEffort` reach every finder and refuter dispatch, and a run without
/// them dispatches no `effort` key at all.
#[test]
fn find_and_verify_effort_reach_every_finder_and_refuter() {
    run_real(|lib| {
        let fx = fixture()?;
        // Two findings, so the consolidator is dispatched too.
        let blocker = || {
            vec![
                finding("c-1", "defect", json!({})),
                finding("c-2", "defect", json!({})),
            ]
        };
        let (_, agent) = drive(
            lib,
            phase_args(
                &fx,
                "phase-1-clean",
                json!({ "gate": false, "findModel": "m-find", "findEffort": "low",
                        "verifyModel": "m-verify", "verifyEffort": "high",
                        "consolidateModel": "m-consolidate", "consolidateEffort": "medium" }),
            ),
            blocker(),
        )?;
        let (finds, refutes) = (agent.calls_with("find:"), agent.calls_with("refute:"));
        let consolidates = agent.calls_with("consolidate:");
        check!(
            !finds.is_empty() && !refutes.is_empty() && !consolidates.is_empty(),
            "the engine dispatched finders, refuters and the consolidator: {:?}",
            agent.labels()
        );
        for c in &consolidates {
            check_eq!(
                (c.opts["model"].clone(), c.opts["effort"].clone()),
                (json!("m-consolidate"), json!("medium")),
                "{}",
                c.label
            );
        }
        for c in &finds {
            check_eq!(
                (c.opts["model"].clone(), c.opts["effort"].clone()),
                (json!("m-find"), json!("low")),
                "{}",
                c.label
            );
        }
        for c in &refutes {
            check_eq!(
                (c.opts["model"].clone(), c.opts["effort"].clone()),
                (json!("m-verify"), json!("high")),
                "{}",
                c.label
            );
        }

        let (_, bare) = drive(
            lib,
            phase_args(&fx, "phase-1-clean", json!({ "gate": false })),
            blocker(),
        )?;
        check!(!bare.calls().is_empty(), "the bare run dispatched agents");
        for c in bare.calls() {
            check!(
                c.opts.get("effort").is_none(),
                "{} carries no effort key without effort args: {}",
                c.label,
                c.opts
            );
        }
        Ok(())
    });
}

#[test]
fn standalone_summary_names_failed_cross_finder() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, agent) = drive(
            lib,
            phase_args(
                &fx,
                "phase-1-clean",
                json!({ "gate": false, "crossFindModel": "gw/other-1" }),
            ),
            vec![],
        )?;
        let selected = r["reviewCoverage"]["selected"].clone();
        check!(
            selected.as_array().is_some_and(|a| !a.is_empty()),
            "the review selected dimensions: {r}"
        );
        check_eq!(
            agent.calls_with("find-cross:").len(),
            selected.as_array().map_or(0, Vec::len),
            "one cross finder per selected dimension"
        );
        check_eq!(
            r["reviewCoverage"]["cross"]["failed"].clone(),
            selected,
            "every null cross finder is a failed cross entry"
        );
        let summary = r["summary"].as_str().unwrap_or_default();
        check!(
            summary.contains("[cross finder failed: "),
            "the summary names the failed cross pass: {summary}"
        );
        check_eq!(
            r["outcome"],
            json!("reviewed"),
            "a failed cross pass does not hold the review"
        );
        Ok(())
    });
}

// --- The persist ladder: anchors -------------------------------------------------

#[test]
fn persist_ladder_records_change_review_anchors() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (r, _) = drive(
            lib,
            persist_args(&fx.roadmap_pin),
            vec![
                // The explicit `path` field is used directly; the messy
                // `location` defeats pathFromLocation's end-anchored strip.
                finding(
                    "anchored-bug",
                    "defect",
                    json!({ "location": "roadmap-work.txt:1 (mirrored at README.md:9-12)",
                            "path": "roadmap-work.txt", "quote": "shipped" }),
                ),
                // Prose-only location and no path: the requested anchor is
                // dropped at build time.
                finding(
                    "degraded-bug",
                    "observation",
                    json!({ "concern": "tests", "location": "throughout the gate step", "quote": "shipped" }),
                ),
                // No quote: this finding never asked for an anchor.
                finding(
                    "whole-doc-note",
                    "observation",
                    json!({ "concern": "architecture", "location": "general" }),
                ),
            ],
        )?;
        let (review, out) = land(&fx, &r)?;
        check_eq!(review["state"], json!("submitted"), "submitted");
        check_eq!(
            review["verdict"],
            json!("request-changes"),
            "rework persists request-changes"
        );
        check_eq!(
            review["target"]["kind"],
            json!("change"),
            "the reviewed artifact is the pinned change"
        );
        check_eq!(comments(&review).len(), 3, "each survivor once");

        let anchored = comment_with(&review, "anchored-bug")?;
        check_eq!(
            anchored["anchor"]["anchor_type"],
            json!("file-quote"),
            "a change review anchors into the source file"
        );
        check_eq!(
            anchored["anchor"]["path"],
            json!("roadmap-work.txt"),
            "the finder's `path` field landed the anchor"
        );
        check_eq!(anchored["anchor"]["quote"], json!("shipped"), "the quote");
        check_eq!(
            header_anchor(&mut js, &anchored)?,
            json!("path"),
            "header-marked path"
        );
        check!(
            anchored.get("anchor_state").is_none(),
            "an anchored comment carries no anchor state: {anchored}"
        );

        assert_build_time_degraded(&mut js, &review, "degraded-bug")?;

        let whole = comment_with(&review, "whole-doc-note")?;
        check!(no_anchor(&whole), "whole-document by design: {whole}");
        check_eq!(
            header_anchor(&mut js, &whole)?,
            json!("wholeDocumentIntended"),
            "never recorded as a degraded anchor"
        );
        check_eq!(
            whole["anchor_state"],
            json!("whole-document"),
            "stored as whole-document on purpose"
        );

        assert_degraded_count(&review, 1)?;
        check!(
            review["body"].as_str().is_some_and(|b| b.contains(
                "1 of 2 requested anchor(s) could not be placed at persist time (path-missing x1); see the stored `anchor_state` on each comment."
            )),
            "the review's own summary names the build-time degradation: {}",
            review["body"]
        );
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 2, "degraded": 1, "all": false }),
            "a partially-degraded review does not set all"
        );
        check!(
            has_line(&out, "anchorsDegraded=partial"),
            "the ladder prints the partial disposition: {out}"
        );
        assert_closes(&fx, &review)
    });
}

#[test]
fn apostrophe_finding_runs_under_system_bash() {
    run_real(|lib| {
        let fx = fixture()?;
        let text = "it's dropped on the fallback path";
        let (r, _) = drive(
            lib,
            persist_args(&fx.roadmap_pin),
            vec![finding(
                "apostrophe-bug",
                "defect",
                json!({ "what_fails": text, "location": "general" }),
            )],
        )?;
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["state"], json!("submitted"), "submitted");
        let c = comment_with(&review, "apostrophe-bug")?;
        check!(
            c["body"].as_str().is_some_and(|b| b.contains(text)),
            "the apostrophe-bearing text rides through verbatim: {c}"
        );
        Ok(())
    });
}

#[test]
fn path_with_line_suffix_lands_anchor() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        // A slash-bearing suffixed path: accepted whole by the path check, so
        // only the strip makes it name a real file; the prose location cannot
        // rescue a broken strip.
        let (r, _) = drive(
            lib,
            persist_args(&fx.roadmap_pin),
            vec![finding(
                "suffixed-path-bug",
                "defect",
                json!({ "location": "see the gate step", "path": "dir/roadmap-work.txt:1", "quote": "shipped" }),
            )],
        )?;
        let (review, out) = land(&fx, &r)?;
        check!(
            has_line(&out, "anchorsDegraded=none"),
            "nothing degraded: {out}"
        );
        let cs = comments(&review);
        check_eq!(cs.len(), 1, "one comment");
        check_eq!(
            cs[0]["anchor"]["anchor_type"],
            json!("file-quote"),
            "a real file anchor"
        );
        check_eq!(
            cs[0]["anchor"]["path"],
            json!("dir/roadmap-work.txt"),
            "the `:1` suffix is stripped"
        );
        check_eq!(header_anchor(&mut js, &cs[0])?, json!("path"), "anchored");
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 1, "degraded": 0, "all": false }),
            "nothing degraded at build time"
        );
        Ok(())
    });
}

#[test]
fn a_repeated_quote_anchors_to_the_findings_line() {
    run_real(|lib| {
        let fx = fixture()?;
        let pin = range(
            &fx.roadmap_wt(),
            &[],
            &[("dup.txt", "same line\nother\nmiddle\nsame line\n")],
        );
        // Two findings quote the same twice-occurring line; each names a
        // different line, so the pick follows the line, not a fixed index.
        let (r, _) = drive(
            lib,
            persist_args(&pin),
            vec![
                finding(
                    "dup-at-four",
                    "defect",
                    json!({ "path": "dup.txt", "location": "dup.txt:4", "quote": "same line" }),
                ),
                finding(
                    "dup-at-one",
                    "defect",
                    json!({ "path": "dup.txt", "location": "dup.txt:1", "quote": "same line" }),
                ),
            ],
        )?;
        let (review, out) = land(&fx, &r)?;
        check!(
            has_line(&out, "anchorsDegraded=none"),
            "nothing degraded: {out}"
        );
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 2, "degraded": 0, "all": false }),
            "nothing degraded at build time"
        );
        for (needle, occurrence, line) in [("dup-at-four", 2, 4), ("dup-at-one", 1, 1)] {
            let c = comment_with(&review, &format!("finding-id: {needle}"))?;
            check_eq!(
                c["anchor"]["anchor_type"],
                json!("file-quote"),
                "{needle} anchors to the file: {c}"
            );
            check_eq!(
                c["anchor"]["occurrence"],
                json!(occurrence),
                "{needle}'s occurrence"
            );
            check_eq!(c["anchor"]["start_line"], json!(line), "{needle}'s line");
            check!(
                c.get("anchor_state").is_none_or(Value::is_null),
                "{needle} records no anchor_state: {c}"
            );
        }
        Ok(())
    });
}

// --- Run-time refusals: stored whole-document with core's reason ---------------

/// One finding over a custom range, persisted by the executed ladder; returns
/// `(review, stdout, result)`.
fn refused(
    lib: &Lib,
    fx: &Fx,
    before: &[(&str, &str)],
    after: &[(&str, &str)],
    f: Value,
) -> Result<(Value, String, Value), Failure> {
    let pin = range(&fx.roadmap_wt(), before, after);
    let (r, _) = drive(lib, persist_args(&pin), vec![f])?;
    let (review, out) = land(fx, &r)?;
    Ok((review, out, r))
}

/// A run-time refusal: stored whole-document with core's `reason` and the
/// requested `path` as its intended path, while the body header keeps the
/// anchor that was requested.
fn assert_whole_doc_degraded(
    js: &mut Js,
    review: &Value,
    id: &str,
    reason: &str,
    path: &str,
) -> Outcome {
    let c = comment_with(review, id)?;
    check!(
        no_anchor(&c),
        "the refused anchor lands whole-document: {c}"
    );
    check_eq!(
        c["anchor_state"],
        json!(reason),
        "the stored anchor state records core's reason"
    );
    check_eq!(
        c["intended_path"],
        json!(path),
        "the stored intended path records the requested file"
    );
    check_eq!(
        header_anchor(js, &c)?,
        json!("path"),
        "the header keeps the requested anchor"
    );
    Ok(())
}

/// A lost anchor never stops the ladder: the review is submitted and the
/// ladder prints exactly its two result lines, `reviewId=` then
/// `anchorsDegraded=<degraded>`.
fn assert_persisted(review: &Value, out: &str, degraded: &str) -> Outcome {
    check_eq!(
        review["state"],
        json!("submitted"),
        "a lost anchor never stops the review being submitted"
    );
    check_eq!(
        result_lines(out),
        vec![
            format!("reviewId={}", review["id"].as_str().unwrap_or_default()),
            format!("anchorsDegraded={degraded}"),
        ],
        "the ladder's result lines"
    );
    Ok(())
}

/// The ladder's `key=value` result lines, in order: every stdout line whose
/// text before the first `=` is a bare ASCII identifier.
fn result_lines(out: &str) -> Vec<String> {
    out.lines()
        .filter(|l| {
            l.split_once('=')
                .is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric()))
        })
        .map(str::to_owned)
        .collect()
}

/// A build-time drop: no usable path, so the writer records `path-missing`
/// itself, with no intended path, and the header says `degraded`.
fn assert_build_time_degraded(js: &mut Js, review: &Value, id: &str) -> Outcome {
    let c = comment_with(review, id)?;
    check!(no_anchor(&c), "landed whole-document: {c}");
    check_eq!(
        c["anchor_state"],
        json!("path-missing"),
        "the writer's own reason is stored"
    );
    check!(
        c.get("intended_path").is_none(),
        "no usable path, so none is recorded: {c}"
    );
    check_eq!(
        header_anchor(js, &c)?,
        json!("degraded"),
        "a dropped anchor is header-marked degraded"
    );
    Ok(())
}

#[test]
fn runtime_refusal_outside_hunk_blocking_reworks() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        // `--unified=0` hunks: only the second line changes, so the first is
        // outside every hunk.
        let pin = range(
            &fx.roadmap_wt(),
            &[("outside-hunk.txt", "keepme\nchangeme\n")],
            &[("outside-hunk.txt", "keepme\nchanged\n")],
        );
        let (r, _) = drive(
            lib,
            merge(&[persist_args(&pin), json!({ "gate": true })]),
            vec![finding(
                "outside-hunk-bug",
                "defect",
                json!({ "location": "see the gate step", "path": "outside-hunk.txt", "quote": "keepme" }),
            )],
        )?;
        check_eq!(
            r["outcome"],
            json!("rework"),
            "a blocking finding gates whatever its anchor did"
        );
        check_eq!(
            r["status"],
            json!("in-progress"),
            "rework maps to in-progress"
        );
        let (review, out) = land(&fx, &r)?;
        check!(has_line(&out, "anchorsDegraded=all"), "all: {out}");
        check_eq!(comments(&review).len(), 1, "the finding alone");
        assert_whole_doc_degraded(
            &mut js,
            &review,
            "outside-hunk-bug",
            "outside-hunk",
            "outside-hunk.txt",
        )?;
        let c = comment_with(&review, "outside-hunk-bug")?;
        check_eq!(
            c["target"]["level"],
            json!("file"),
            "a file-level target: {c}"
        );
        check_eq!(
            c["target"]["link"],
            json!(format!(
                "rdm:src/outside-hunk.txt@{}",
                r["source"]["head"].as_str().unwrap_or_default()
            )),
            "the target links the intended file at the reviewed head"
        );
        check_eq!(
            c["target"]["reason"],
            json!("outside-hunk"),
            "the target records why it is file-level"
        );
        check_eq!(
            review["verdict"],
            json!("request-changes"),
            "the persisted verdict still requests changes"
        );
        // The run-time result is the review's own count, not a comment.
        assert_degraded_count(&review, 1)?;
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 1, "degraded": 0, "all": false }),
            "the build-time preview cannot see a run-time refusal"
        );
        assert_closes(&fx, &review)?;
        fx.repo
            .run_ok(&strict(), r["gateScript"].as_str().unwrap_or_default())?;
        check_eq!(
            phase_status(&fx, "phase-2-dirty")?,
            json!("in-progress"),
            "the gate ladder sends the phase back for rework"
        );
        Ok(())
    });
}

#[test]
fn runtime_refusal_persists_whether_or_not_the_finding_gates() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        for kind in ["defect", "observation"] {
            // A path never committed, with a quote that exists elsewhere.
            let real = format!("systemic-real-{kind}.txt");
            let absent = format!("systemic-never-committed-{kind}.txt");
            let id = format!("path-missing-{kind}");
            let (review, out, _) = refused(
                lib,
                &fx,
                &[(real.as_str(), "first line\nsecond line\n")],
                &[(real.as_str(), "first line\nsecond line, changed\n")],
                finding(
                    &id,
                    kind,
                    json!({ "location": "see the gate step", "path": absent, "quote": "second line" }),
                ),
            )?;
            assert_persisted(&review, &out, "all")?;
            assert_whole_doc_degraded(&mut js, &review, &id, "path-missing", &absent)?;
            assert_degraded_count(&review, 1)?;
            assert_closes(&fx, &review)?;

            // A quote that occurs twice in a touched file.
            let dup = format!("systemic-ambiguous-{kind}.txt");
            let id = format!("ambiguous-{kind}");
            let (review, out, _) = refused(
                lib,
                &fx,
                &[(dup.as_str(), "dup\ndup\nchangeme\n")],
                &[(dup.as_str(), "dup\ndup\nchanged\n")],
                finding(
                    &id,
                    kind,
                    json!({ "location": "see the gate step", "path": dup, "quote": "dup" }),
                ),
            )?;
            assert_persisted(&review, &out, "all")?;
            assert_whole_doc_degraded(&mut js, &review, &id, "ambiguous", &dup)?;
            assert_degraded_count(&review, 1)?;
        }
        Ok(())
    });
}

#[test]
fn runtime_refusal_outside_hunk_suggestion_persists() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (review, out, _) = refused(
            lib,
            &fx,
            &[("outside-hunk-suggestion.txt", "keepme\nchangeme\n")],
            &[("outside-hunk-suggestion.txt", "keepme\nchanged\n")],
            finding(
                "outside-hunk-suggestion",
                "observation",
                json!({ "location": "see the gate step", "path": "outside-hunk-suggestion.txt", "quote": "keepme" }),
            ),
        )?;
        check!(has_line(&out, "anchorsDegraded=all"), "all: {out}");
        assert_whole_doc_degraded(
            &mut js,
            &review,
            "outside-hunk-suggestion",
            "outside-hunk",
            "outside-hunk-suggestion.txt",
        )?;
        assert_degraded_count(&review, 1)
    });
}

#[test]
fn runtime_refusal_quote_not_found_persists() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (review, out, _) = refused(
            lib,
            &fx,
            &[("missing-quote.txt", "keepme\nchangeme\n")],
            &[("missing-quote.txt", "keepme\nchanged\n")],
            finding(
                "quote-does-not-exist",
                "observation",
                json!({ "concern": "tests", "location": "see the gate step",
                        "path": "missing-quote.txt", "quote": "this text appears nowhere in the file" }),
            ),
        )?;
        assert_persisted(&review, &out, "all")?;
        assert_whole_doc_degraded(
            &mut js,
            &review,
            "quote-does-not-exist",
            "quote-not-found",
            "missing-quote.txt",
        )?;
        assert_degraded_count(&review, 1)?;
        assert_closes(&fx, &review)
    });
}

#[test]
fn runtime_refusal_unmodified_file_benign() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (review, out, _) = refused(
            lib,
            &fx,
            &[("never-modified.txt", "existing content\n")],
            &[("other-change.txt", "something else entirely\n")],
            finding(
                "whole-file-untouched",
                "observation",
                json!({ "location": "see the gate step", "path": "never-modified.txt", "quote": "existing content" }),
            ),
        )?;
        check!(has_line(&out, "anchorsDegraded=all"), "all: {out}");
        assert_whole_doc_degraded(
            &mut js,
            &review,
            "whole-file-untouched",
            "outside-hunk",
            "never-modified.txt",
        )?;
        assert_degraded_count(&review, 1)
    });
}

#[test]
fn runtime_refusal_path_absent_at_head_persists() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (review, out, _) = refused(
            lib,
            &fx,
            &[("real-file.txt", "first line\nsecond line\n")],
            &[("real-file.txt", "first line\nsecond line, changed\n")],
            finding(
                "path-does-not-exist-at-head",
                "observation",
                json!({ "concern": "tests", "location": "see the gate step",
                        "path": "this-path-was-never-committed.txt", "quote": "second line" }),
            ),
        )?;
        assert_persisted(&review, &out, "all")?;
        assert_whole_doc_degraded(
            &mut js,
            &review,
            "path-does-not-exist-at-head",
            "path-missing",
            "this-path-was-never-committed.txt",
        )?;
        assert_degraded_count(&review, 1)
    });
}

#[test]
fn mixed_anchor_run_reports_partial() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let pin = range(
            &fx.roadmap_wt(),
            &[("untouched.txt", "never touched\n")],
            &[("landed.txt", "shipped-anchor\n")],
        );
        let (r, _) = drive(
            lib,
            persist_args(&pin),
            vec![
                finding(
                    "lands-fine",
                    "defect",
                    json!({ "location": "see the gate step", "path": "landed.txt", "quote": "shipped-anchor" }),
                ),
                finding(
                    "refused-at-runtime",
                    "observation",
                    json!({ "concern": "tests", "location": "see the gate step",
                            "path": "untouched.txt", "quote": "never touched" }),
                ),
            ],
        )?;
        let (review, out) = land(&fx, &r)?;
        // One landed, one refused: the exact result lines.
        assert_persisted(&review, &out, "partial")?;
        check_eq!(comments(&review).len(), 2, "the two findings");
        let landed = comment_with(&review, "lands-fine")?;
        check_eq!(
            landed["anchor"]["anchor_type"],
            json!("file-quote"),
            "landed"
        );
        check_eq!(header_anchor(&mut js, &landed)?, json!("path"), "anchored");
        check!(
            landed.get("anchor_state").is_none(),
            "the landed anchor carries no anchor state: {landed}"
        );
        assert_whole_doc_degraded(
            &mut js,
            &review,
            "refused-at-runtime",
            "outside-hunk",
            "untouched.txt",
        )?;
        // AC3: one path-anchored comment fell back, and the count says so.
        assert_degraded_count(&review, 1)?;
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 2, "degraded": 0, "all": false }),
            "the build-time preview sees neither run-time outcome"
        );
        // AC4: the review closes once each finding comment is terminal.
        assert_closes(&fx, &review)
    });
}

#[test]
fn whole_document_by_design_never_degrades() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (r, _) = drive(
            lib,
            phase_args(
                &fx,
                "phase-1-clean",
                json!({ "persist": true, "implements": format!("plan/{PLAN}") }),
            ),
            vec![finding(
                "note-only",
                "observation",
                json!({ "location": "general" }),
            )],
        )?;
        check_eq!(
            r["outcome"],
            json!("reviewed"),
            "a lone suggestion gates cleanly"
        );
        let (review, out) = land(&fx, &r)?;
        let cs = comments(&review);
        check_eq!(cs.len(), 1, "one comment");
        check!(no_anchor(&cs[0]), "no anchor to land");
        check_eq!(
            header_anchor(&mut js, &cs[0])?,
            json!("wholeDocumentIntended"),
            "never confused with a dropped anchor"
        );
        check_eq!(
            cs[0]["anchor_state"],
            json!("whole-document"),
            "stored as whole-document on purpose"
        );
        // Negative control for the degradation clause asserted in
        // `persist_ladder_records_change_review_anchors`.
        check!(
            !review["body"].as_str().is_some_and(
                |b| b.contains("requested anchor(s) could not be placed at persist time")
            ),
            "nothing degraded, so the summary carries no degradation clause: {}",
            review["body"]
        );
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 0, "degraded": 0, "all": false }),
            "zero requested never reports all"
        );
        check!(
            has_line(&out, "anchorsDegraded=none"),
            "none when nothing was requested: {out}"
        );
        Ok(())
    });
}

#[test]
fn all_anchors_degraded_sets_all() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (r, _) = drive(
            lib,
            persist_args(&fx.roadmap_pin),
            vec![
                finding(
                    "first-degraded",
                    "defect",
                    json!({ "location": "throughout the gate step", "quote": "shipped" }),
                ),
                finding(
                    "second-degraded",
                    "observation",
                    json!({ "concern": "tests", "location": "elsewhere, also prose-only", "quote": "shipped" }),
                ),
            ],
        )?;
        let (review, out) = land(&fx, &r)?;
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 2, "degraded": 2, "all": true }),
            "every requested anchor degrading sets all"
        );
        check!(has_line(&out, "anchorsDegraded=all"), "all: {out}");
        check_eq!(comments(&review).len(), 2, "both findings");
        for id in ["first-degraded", "second-degraded"] {
            assert_build_time_degraded(&mut js, &review, id)?;
        }
        assert_degraded_count(&review, 2)?;
        assert_closes(&fx, &review)
    });
}

// --- Findings about plan-repo documents -------------------------------------------

/// A persisted comment about a plan-repo document: it stores `document`,
/// targets it at the `plan-item` level, and is not a lost anchor.
fn assert_document_comment(js: &mut Js, review: &Value, id: &str, document: &str) -> Outcome {
    let c = comment_with(review, id)?;
    check_eq!(c["document"], json!(document), "the stored document: {c}");
    check_eq!(
        c["target"]["level"],
        json!("plan-item"),
        "a document-level target: {c}"
    );
    for source_level in ["commit", "file", "range"] {
        check!(
            c["target"]["level"] != json!(source_level),
            "distinct from the {source_level} level: {c}"
        );
    }
    check_eq!(
        c["target"]["link"],
        json!(document),
        "the target links that document"
    );
    check!(no_anchor(&c), "whole-document: {c}");
    check_eq!(
        c["anchor_state"],
        json!("whole-document"),
        "on purpose, not a lost anchor"
    );
    check!(
        c.get("intended_path").is_none(),
        "no source path is recorded: {c}"
    );
    check_eq!(
        header_anchor(js, &c)?,
        json!("document"),
        "the header records the request"
    );
    Ok(())
}

/// One finding persisted against `args`; asserts the document outcome and
/// returns the review.
fn document_run(
    lib: &Lib,
    fx: &Fx,
    args: Value,
    path: &str,
    document: &str,
) -> Result<Value, Failure> {
    let mut js = Js::open(lib)?;
    let (r, _) = drive(
        lib,
        args,
        vec![finding(
            "about-the-document",
            "observation",
            json!({ "concern": "tests", "location": "the acceptance criteria", "path": path,
                    "quote": "AC1: it works" }),
        )],
    )?;
    let (review, out) = land(fx, &r)?;
    check_eq!(comments(&review).len(), 1, "one comment: {review}");
    assert_document_comment(&mut js, &review, "about-the-document", document)?;
    check!(
        has_line(&out, "anchorsDegraded=none"),
        "a document finding is not a degraded anchor: {out}"
    );
    check_eq!(
        r["persistDegraded"],
        json!({ "requested": 0, "degraded": 0, "all": false }),
        "left out of the requested and degraded counts"
    );
    assert_degraded_count(&review, 0)?;
    Ok(review)
}

#[test]
fn item_document_finding_persists_as_a_document_comment() {
    run_real(|lib| {
        let fx = fixture()?;
        // The finder names the phase's legacy alias; the comment stores
        // the stem the phase was created under.
        let review = document_run(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &format!("phase/{ROADMAP}/phase-2-dirty"),
            &format!("rdm:phase/{ROADMAP}/dirty"),
        )?;
        assert_closes(&fx, &review)
    });
}

#[test]
fn plan_document_finding_persists_as_a_document_comment() {
    run_real(|lib| {
        let fx = fixture()?;
        document_run(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &format!("rdm:plan/{PLAN}"),
            &format!("rdm:plan/{PLAN}"),
        )?;
        Ok(())
    });
}

#[test]
fn item_document_finding_matches_a_phase_given_by_number() {
    run_real(|lib| {
        let fx = fixture()?;
        // The dispatch names the phase by number; the finder names its stem.
        // The comment stores the stem either way.
        document_run(
            lib,
            &fx,
            merge(&[persist_args(&fx.roadmap_pin), json!({ "phase": "2" })]),
            &format!("phase/{ROADMAP}/phase-2-dirty:3"),
            &format!("rdm:phase/{ROADMAP}/dirty"),
        )?;
        Ok(())
    });
}

#[test]
fn findings_about_other_plan_documents_persist_as_document_comments() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (r, _) = drive(
            lib,
            persist_args(&fx.roadmap_pin),
            vec![
                finding(
                    "about-the-roadmap",
                    "observation",
                    json!({ "concern": "tests", "location": "the roadmap summary",
                            "path": format!("roadmap/{ROADMAP}") }),
                ),
                finding(
                    "about-a-sibling-phase",
                    "observation",
                    json!({ "concern": "tests", "location": "the acceptance criteria",
                            "path": format!("rdm:phase/{ROADMAP}/phase-1-clean:4"),
                            "quote": "AC1: it works" }),
                ),
                finding(
                    "about-another-task",
                    "observation",
                    json!({ "concern": "tests", "location": format!("task/{TASK}") }),
                ),
            ],
        )?;
        let (review, out) = land(&fx, &r)?;
        check_eq!(comments(&review).len(), 3, "three comments: {review}");
        assert_document_comment(
            &mut js,
            &review,
            "about-the-roadmap",
            &format!("rdm:roadmap/{ROADMAP}"),
        )?;
        assert_document_comment(
            &mut js,
            &review,
            "about-a-sibling-phase",
            &format!("rdm:phase/{ROADMAP}/clean"),
        )?;
        assert_document_comment(
            &mut js,
            &review,
            "about-another-task",
            &format!("rdm:task/{TASK}"),
        )?;
        check!(
            has_line(&out, "anchorsDegraded=none"),
            "no document finding is a degraded anchor: {out}"
        );
        check_eq!(
            r["persistDegraded"],
            json!({ "requested": 0, "degraded": 0, "all": false }),
            "left out of the requested and degraded counts"
        );
        assert_degraded_count(&review, 0)?;
        assert_closes(&fx, &review)
    });
}

#[test]
fn a_bare_phase_stem_resolves_against_the_reviewed_roadmap() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (r, _) = drive(
            lib,
            persist_args(&fx.roadmap_pin),
            vec![
                finding(
                    "by-bare-stem",
                    "observation",
                    json!({ "concern": "tests", "location": "the acceptance criteria",
                            "path": "phase-1-clean" }),
                ),
                finding(
                    "by-bare-number",
                    "observation",
                    json!({ "concern": "tests", "location": "the acceptance criteria",
                            "path": "1" }),
                ),
            ],
        )?;
        let (review, _) = land(&fx, &r)?;
        let sibling = format!("rdm:phase/{ROADMAP}/clean");
        assert_document_comment(&mut js, &review, "by-bare-stem", &sibling)?;
        assert_document_comment(&mut js, &review, "by-bare-number", &sibling)?;

        // A task review has no home roadmap: the bare stem is not routed.
        let (r, _) = drive(
            lib,
            args(
                &fx.task_pin,
                json!({ "task": TASK, "gate": false, "persist": true,
                        "implements": format!("plan/{PLAN}") }),
            ),
            vec![finding(
                "bare-stem-on-a-task",
                "observation",
                json!({ "concern": "tests", "location": "the acceptance criteria",
                        "path": "phase-1-clean", "quote": "AC1: it works" }),
            )],
        )?;
        let (review, _) = land(&fx, &r)?;
        let c = comment_with(&review, "bare-stem-on-a-task")?;
        check!(c.get("document").is_none(), "not a document comment: {c}");
        check_eq!(
            c["anchor_state"],
            json!("path-missing"),
            "no home roadmap and no file: a lost anchor"
        );
        Ok(())
    });
}

#[test]
fn a_ref_to_a_missing_document_falls_back_to_whole_document() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let missing = [
            ("no-such-task", "task/no-such-task".to_owned()),
            ("no-such-stem", format!("phase/{ROADMAP}/phase-9-ghost")),
            ("no-such-number", format!("phase/{ROADMAP}/9")),
            ("no-such-plan", "plan/no-such-plan".to_owned()),
        ];
        let mut findings: Vec<Value> = missing
            .iter()
            .map(|(id, path)| {
                finding(
                    id,
                    "observation",
                    json!({ "concern": "tests", "location": "the acceptance criteria",
                            "path": path }),
                )
            })
            .collect();
        findings.push(finding(
            "the-real-roadmap",
            "observation",
            json!({ "concern": "tests", "location": "the roadmap summary",
                    "path": format!("roadmap/{ROADMAP}"), "confidence": 85 }),
        ));
        let (r, _) = drive(lib, persist_args(&fx.roadmap_pin), findings)?;
        // `land` runs the ladder under a strict shell and asserts exit 0.
        let (review, out) = land(&fx, &r)?;
        check_eq!(
            review["state"],
            json!("submitted"),
            "the review is submitted: {review}"
        );
        check!(
            has_line(&out, "anchorsDegraded=none"),
            "the fallback is not a degraded anchor: {out}"
        );
        for (id, _) in &missing {
            let c = comment_with(&review, id)?;
            check!(c.get("document").is_none(), "no document is stored: {c}");
            check_eq!(
                c["anchor_state"],
                json!("whole-document"),
                "stored whole-document: {c}"
            );
            check!(no_anchor(&c), "no anchor: {c}");
        }
        let cs = comments(&review);
        check_eq!(cs.len(), 5, "every finding is stored: {review}");
        check!(
            cs.last()
                .and_then(|c| c["body"].as_str())
                .is_some_and(|b| b.contains("the-real-roadmap")),
            "the valid ref is persisted after the refused ones: {review}"
        );
        assert_document_comment(
            &mut js,
            &review,
            "the-real-roadmap",
            &format!("rdm:roadmap/{ROADMAP}"),
        )?;
        assert_degraded_count(&review, 0)
    });
}

// --- A rework with nothing to act on ---------------------------------------------

#[test]
fn rework_without_a_surviving_finding_carries_one_gate_comment() {
    run_real(|lib| {
        let fx = fixture()?;
        let criterion = "AC1: it works";
        let agent = fleet_with_ac(
            json!([{ "criterion": criterion, "status": "FAIL",
                     "evidence": "no test exercises the shipped path" }]),
            vec![],
        );
        let r = run_driver(lib, REVIEW_ENGINE, persist_args(&fx.roadmap_pin), &agent)?
            .map_err(Failure::Js)?;
        check_eq!(r["outcome"], json!("rework"), "an unmet criterion reworks");
        check_eq!(r["findings"], json!([]), "with no surviving finding");
        let (review, _) = land(&fx, &r)?;
        check_eq!(
            review["verdict"],
            json!("request-changes"),
            "persisted as request-changes"
        );
        let cs = comments(&review);
        check_eq!(cs.len(), 1, "exactly one comment: {review}");
        let body = cs[0]["body"].as_str().unwrap_or_default();
        check!(
            body.contains(criterion) && body.contains("no test exercises the shipped path"),
            "the comment names the criterion that gated and its evidence: {body}"
        );
        check_eq!(
            cs[0]["anchor_state"],
            json!("whole-document"),
            "an ordinary whole-document comment"
        );
        assert_degraded_count(&review, 0)?;
        assert_closes(&fx, &review)
    });
}

// --- Empty reviewed range: the build-time outside-hunk drop ------------------------

/// One path-bearing finding persisted over an EMPTY reviewed range (base ==
/// head, declared `noCode`), so the writer drops its anchor at build time as
/// `outside-hunk`; returns `(review, stdout, result)`.
fn empty_range(
    lib: &Lib,
    fx: &Fx,
    id: &str,
    path: &str,
) -> Result<(Value, String, Value), Failure> {
    let head = fx.roadmap_pin.expected_head.clone();
    let pin = Pin {
        base: head.clone(),
        expected_head: head,
        ..fx.roadmap_pin.clone()
    };
    let (r, _) = drive(
        lib,
        merge(&[persist_args(&pin), json!({ "noCode": true })]),
        vec![finding(
            id,
            "observation",
            json!({ "location": "see the gate step", "path": path, "quote": "shipped" }),
        )],
    )?;
    let (review, out) = land(fx, &r)?;
    Ok((review, out, r))
}

/// The empty-range drop, stored whole-document as `outside-hunk` and counted
/// as degraded both at build time and by the executed ladder.
fn assert_empty_range_drop(
    js: &mut Js,
    review: &Value,
    out: &str,
    r: &Value,
    id: &str,
) -> Result<Value, Failure> {
    let c = comment_with(review, id)?;
    check!(no_anchor(&c), "no hunk can hold the anchor: {c}");
    check_eq!(
        c["anchor_state"],
        json!("outside-hunk"),
        "the writer's own empty-range reason is stored"
    );
    check_eq!(
        header_anchor(js, &c)?,
        json!("degraded"),
        "the dropped anchor is header-marked degraded"
    );
    check_eq!(
        r["persistDegraded"],
        json!({ "requested": 1, "degraded": 1, "all": true }),
        "the build-time drop is pre-counted"
    );
    check!(
        has_line(out, "anchorsDegraded=all"),
        "anchorsDegraded counts the drop: {out}"
    );
    Ok(c)
}

#[test]
fn empty_range_drop_records_the_intended_path() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let (review, out, r) = empty_range(lib, &fx, "empty-range-bug", "roadmap-work.txt")?;
        let c = assert_empty_range_drop(&mut js, &review, &out, &r, "empty-range-bug")?;
        check_eq!(
            c["intended_path"],
            json!("roadmap-work.txt"),
            "the file the finding meant rides --intended-path"
        );
        Ok(())
    });
}

#[test]
fn empty_range_drop_omits_an_unlinkable_intended_path() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        // `@` is reserved by the `rdm:src/<path>@<rev>` grammar, so core
        // would refuse it as `--intended-path`; the ladder must still write
        // the comment (`land` runs it to a zero exit) without the path.
        let (review, out, r) = empty_range(
            lib,
            &fx,
            "scoped-pkg-bug",
            "node_modules/@scope/pkg/index.js",
        )?;
        let c = assert_empty_range_drop(&mut js, &review, &out, &r, "scoped-pkg-bug")?;
        check!(
            c.get("intended_path").is_none(),
            "an unlinkable path is dropped, not refused: {c}"
        );
        Ok(())
    });
}

// --- Lost anchors never park ------------------------------------------------------

/// A stand-in for the binary that passes every command through to the real
/// one except `review comment … --on-anchor-failure whole-document`. That one
/// it stores through the real binary as a whole-document comment carrying
/// `RDM_STUB_STORED` as its `anchor_state` (and the requested `--path` as its
/// intended path), then prints the one JSON line core prints, reporting
/// `RDM_STUB_REPORTED`. This reaches the reasons the ladder's own flags cannot
/// provoke from the real binary.
fn anchor_stub(fx: &Fx) -> Result<PathBuf, Failure> {
    let stub = fx.repo.dir.path().join("lost-anchor-rdm");
    let text = format!(
        r#"#!/bin/sh
real='{real}'
if [ "$1" != review ] || [ "$2" != comment ]; then exec "$real" "$@"; fi
prev=; fallback=; path=; body=; proj=
for a in "$@"; do
  case "$prev" in
    --path) path=$a ;;
    --body) body=$a ;;
    --project) proj=$a ;;
    --on-anchor-failure) fallback=$a ;;
  esac
  prev=$a
done
[ "$fallback" = whole-document ] || exec "$real" "$@"
"$real" review comment "$3" --anchor-state "$RDM_STUB_STORED" --intended-path "$path" --body "$body" --no-edit --project "$proj" > /dev/null < /dev/null || exit 1
printf '{{"anchor_state":"%s"}}\n' "$RDM_STUB_REPORTED"
"#,
        real = rdm_bin()
    );
    std::fs::write(&stub, text).map_err(infra)?;
    make_executable(&stub)?;
    Ok(stub)
}

/// A persist ladder over a fresh range whose one finding (`id`) carries a
/// quote that would land, with the binary swapped for [`anchor_stub`].
fn stubbed_ladder(lib: &Lib, fx: &Fx, id: &str) -> Result<(String, Value), Failure> {
    let file = format!("{id}.txt");
    let pin = range(
        &fx.roadmap_wt(),
        &[(file.as_str(), "keepme\nchangeme\n")],
        &[(file.as_str(), "keepme\nchanged\n")],
    );
    let (r, _) = drive(
        lib,
        persist_args(&pin),
        vec![finding(
            id,
            "defect",
            json!({ "location": "see the gate step", "path": file, "quote": "changed" }),
        )],
    )?;
    let script = r["persistScript"].as_str().unwrap_or_default().to_owned();
    let stub = anchor_stub(fx)?;
    let stubbed = script.replace(rdm_bin(), &stub.to_string_lossy());
    check!(
        stubbed != script,
        "the stub replaced the binary in the ladder"
    );
    Ok((stubbed, r))
}

#[test]
fn every_lost_anchor_reason_persists_and_submits() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        // The reasons the real binary produces from the ladder's own flags.
        let real: [(&str, &str, &str, &str); 4] = [
            (
                "quote-not-found",
                "lost-quote.txt",
                "lost-quote.txt",
                "nowhere in the file",
            ),
            ("ambiguous", "lost-dup.txt", "lost-dup.txt", "dup"),
            (
                "path-missing",
                "lost-real.txt",
                "lost-never-committed.txt",
                "keepme",
            ),
            ("path-not-a-file", "lost.d/inner.txt", "lost.d", "keepme"),
        ];
        for (reason, touched, path, quote) in real {
            let id = format!("lost-{reason}");
            if let Some(dir) = Path::new(touched).parent() {
                std::fs::create_dir_all(fx.roadmap_wt().join(dir)).map_err(infra)?;
            }
            let (review, out, _) = refused(
                lib,
                &fx,
                &[(touched, "keepme\ndup\ndup\nchangeme\n")],
                &[(touched, "keepme\ndup\ndup\nchanged\n")],
                finding(
                    &id,
                    "defect",
                    json!({ "location": "see the gate step", "path": path, "quote": quote }),
                ),
            )?;
            assert_persisted(&review, &out, "all")?;
            assert_whole_doc_degraded(&mut js, &review, &id, reason, path)?;
        }
        // The reasons only a stand-in can report; an unrecognised one is
        // stored as a known value, since core cannot store it.
        let stubbed: [(&str, &str); 4] = [
            ("occurrence-out-of-range", "occurrence-out-of-range"),
            ("path-not-linkable", "path-not-linkable"),
            ("start-fallback", "start-fallback"),
            ("a-reason-from-a-newer-rdm", "quote-not-found"),
        ];
        for (reported, stored) in stubbed {
            let id = format!("stub-{reported}");
            let (script, _) = stubbed_ladder(lib, &fx, &id)?;
            let run = strict()
                .env("RDM_STUB_REPORTED", reported)
                .env("RDM_STUB_STORED", stored);
            let out = fx.repo.run_ok(&run, &script)?;
            let rid = review_id(&out)
                .ok_or_else(|| Failure::Check(format!("{reported}: no reviewId: {out}")))?;
            let review = fx.repo.review(PROJECT, &rid)?;
            assert_persisted(&review, &out, "all")?;
            let c = comment_with(&review, &id)?;
            check_eq!(
                c["anchor_state"],
                json!(stored),
                "{reported}: the comment carries its anchor state"
            );
        }
        Ok(())
    });
}

#[test]
fn head_not_in_source_fails_the_persist() {
    run_real(|lib| {
        let fx = fixture()?;
        let (script, r) = stubbed_ladder(lib, &fx, "head-gone")?;
        let run = plain()
            .env("RDM_STUB_REPORTED", "head-not-in-source")
            .env("RDM_STUB_STORED", "head-not-in-source");
        let out = fx.repo.run(&run, &script)?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        check!(
            !out.status.success(),
            "head-not-in-source fails the ladder in a plain shell: {stdout}{stderr}"
        );
        check!(
            stderr.contains("head-not-in-source"),
            "the failure names its cause on stderr: {stderr}"
        );
        check!(
            !stdout.lines().any(|l| l.starts_with("reviewId=")),
            "no review id is reported: {stdout}"
        );
        let head = r["source"]["head"].as_str().unwrap_or_default();
        for review in fx.repo.reviews_on(PROJECT, &format!("change/{head}"))? {
            check!(
                review["state"] != json!("submitted"),
                "the review is never submitted: {review}"
            );
        }
        Ok(())
    });
}

#[test]
fn approve_with_lost_anchors_gates_to_reviewed() {
    run_real(|lib| {
        let fx = fixture()?;
        let pin = range(
            &fx.roadmap_wt(),
            &[("approve-lost.txt", "keepme\nchangeme\n")],
            &[("approve-lost.txt", "keepme\nchanged\n")],
        );
        let (r, _) = drive(
            lib,
            merge(&[persist_args(&pin), json!({ "gate": true })]),
            vec![finding(
                "lost-suggestion",
                "observation",
                json!({ "location": "see the gate step", "path": "approve-lost.txt",
                        "quote": "this text appears nowhere in the file" }),
            )],
        )?;
        check_eq!(
            r["outcome"],
            json!("reviewed"),
            "a lone suggestion approves"
        );
        let (review, out) = land(&fx, &r)?;
        assert_persisted(&review, &out, "all")?;
        check_eq!(review["verdict"], json!("approve"), "persisted as approve");
        check_eq!(
            comment_with(&review, "lost-suggestion")?["anchor_state"],
            json!("quote-not-found"),
            "the lost anchor is recorded"
        );
        // The old orchestrator contract threaded the persist ladder's park
        // signal into the gate ladder; nothing in it refuses `reviewed` now.
        let run = strict().env("RDM_PERSIST_ANCHORS_PARK_REQUIRED", "yes");
        fx.repo
            .run_ok(&run, r["gateScript"].as_str().unwrap_or_default())?;
        check_eq!(
            phase_status(&fx, "phase-2-dirty")?,
            json!("reviewed"),
            "an approve with lost anchors writes reviewed"
        );
        Ok(())
    });
}

#[test]
fn refused_review_start_fails_persist_plain_shell() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = drive(
            lib,
            args(
                &fx.task_pin,
                json!({ "task": TASK, "gate": false, "persist": true }),
            ),
            vec![],
        )?;
        let script = r["persistScript"].as_str().unwrap_or_default();
        // Fault injection: refuse `review start` and nothing else. The
        // ladder's last line is a printf, so only per-line failure handling
        // can surface the refusal.
        let stub = fx.repo.dir.path().join("refusing-rdm");
        std::fs::write(
            &stub,
            "#!/bin/sh\n[ \"$2\" = start ] || exit 0\necho \"error: refused\" >&2\nexit 1\n",
        )
        .map_err(infra)?;
        make_executable(&stub)?;
        let refusing = script.replace(rdm_bin(), &stub.to_string_lossy());
        check!(
            refusing != script,
            "the stub replaced the binary in the ladder"
        );
        let out = fx.repo.run(&plain(), &refusing)?;
        check!(
            !out.status.success(),
            "a refused review start fails the ladder in a plain shell"
        );
        Ok(())
    });
}

// --- Escalation without a verdict -------------------------------------------------

#[test]
fn no_ac_reviewer_escalates() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = drive(
            lib,
            phase_args(
                &fx,
                "phase-1-clean",
                json!({ "reviewers": ["correctness", "tests"] }),
            ),
            vec![],
        )?;
        check_eq!(
            r["outcome"],
            json!("escalated"),
            "no acceptance-criteria evidence"
        );
        check!(
            r.get("gateCommands").is_none(),
            "an evidence-incomplete run emits no ladder: {r}"
        );
        let summary = r["summary"].as_str().unwrap_or_default();
        check!(
            summary.contains("ac") && summary.contains("NO AC TABLE"),
            "the summary names the missing reviewer and the absent table: {summary}"
        );
        check_eq!(
            r["reviewCoverage"]["acTableAbsent"],
            json!(true),
            "an unselected ac reviewer counts as absent"
        );
        Ok(())
    });
}

// --- Escalations are persisted ---------------------------------------------------

/// The four escalations the persist rule covers, each as `(name, extra args,
/// fleet)`: two that still have findings (defects nobody ran, because the
/// caller did not opt in, and an empty acceptance-criteria table) and two failures
/// that produced none (an engine refusal before any agent, every finder
/// failing).
fn escalation_cases() -> Vec<(&'static str, Value, Agent)> {
    vec![
        (
            "claims nobody could run",
            json!({ "worktreeId": Value::Null }),
            fleet(vec![
                finding("unrun-a", "defect", json!({})),
                finding("unrun-b", "defect", json!({ "concern": "tests" })),
                finding("note", "observation", json!({ "concern": "architecture" })),
            ]),
        ),
        (
            "empty AC table",
            json!({}),
            fleet_with_ac(
                json!([]),
                vec![finding("empty-ac", "observation", json!({}))],
            ),
        ),
        (
            "engine failure",
            json!({ "findEffort": "turbo" }),
            fleet(vec![]),
        ),
        (
            "failed reviewers",
            json!({}),
            Agent::scripted(|_| Reply::Null),
        ),
    ]
}

/// Runs one escalation case on `pin` with `persist` set as given.
fn escalate(
    lib: &Lib,
    pin: &Pin,
    extra: &Value,
    agent: &Agent,
    persist: bool,
) -> Result<Value, Failure> {
    let a = merge(&[
        persist_args(pin),
        extra.clone(),
        json!({ "persist": persist }),
    ]);
    run_driver(lib, REVIEW_ENGINE, a, agent)?.map_err(Failure::Js)
}

/// The failure text an escalated run's summary carries after its prefix.
fn failure_text(r: &Value) -> Result<String, Failure> {
    r["summary"]
        .as_str()
        .and_then(|s| s.strip_prefix("code review incomplete: "))
        .map(str::to_owned)
        .ok_or_else(|| Failure::Check(format!("an escalated summary names its failure: {r}")))
}

/// Lands an escalation's ladder and checks the review every escalation gets:
/// submitted, `request-changes`, on `change/<head>`, carrying the gate
/// comment. Returns `(review, gate comment body)`.
fn land_escalation(fx: &Fx, pin: &Pin, r: &Value) -> Result<(Value, String), Failure> {
    check_eq!(r["outcome"], json!("escalated"), "the run escalates: {r}");
    check!(
        r.get("gateCommands").is_none(),
        "an escalation writes no status: {r}"
    );
    let (review, _) = land(fx, r)?;
    check_eq!(review["state"], json!("submitted"), "submitted");
    check_eq!(
        review["verdict"],
        json!("request-changes"),
        "an escalation never approves"
    );
    check_eq!(review["target"]["kind"], json!("change"), "a change review");
    check_eq!(
        review["target"]["head"],
        json!(pin.expected_head),
        "on the reviewed head"
    );
    let gate = comment_with(&review, "finding-id: review-gate")?;
    let body = gate["body"].as_str().unwrap_or_default().to_owned();
    Ok((review, body))
}

#[test]
fn could_not_run_escalation_persists_every_finding_and_the_cause() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, extra, agent) = escalation_cases().remove(0);
        let r = escalate(lib, &fx.roadmap_pin, &extra, &agent, true)?;
        let (review, gate) = land_escalation(&fx, &fx.roadmap_pin, &r)?;
        for id in ["unrun-a", "unrun-b", "note"] {
            comment_with(&review, &format!("finding-id: {id}"))?;
        }
        check_eq!(
            comments(&review).len(),
            4,
            "three findings and the gate comment"
        );
        check!(
            ["unrun-a", "unrun-b", "worktreeId"]
                .iter()
                .all(|cause| gate.contains(cause)),
            "the gate comment names both claims and the setting: {gate}"
        );
        Ok(())
    });
}

#[test]
fn empty_ac_table_escalation_persists_the_finding_and_the_cause() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, extra, agent) = escalation_cases().remove(1);
        let r = escalate(lib, &fx.roadmap_pin, &extra, &agent, true)?;
        let (review, gate) = land_escalation(&fx, &fx.roadmap_pin, &r)?;
        comment_with(&review, "finding-id: empty-ac")?;
        check_eq!(
            comments(&review).len(),
            2,
            "the finding and the gate comment"
        );
        check!(
            gate.contains("the acceptance-criteria table is empty"),
            "the gate comment names the empty table: {gate}"
        );
        Ok(())
    });
}

#[test]
fn engine_failure_persists_the_failure_verbatim() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, extra, agent) = escalation_cases().remove(2);
        let r = escalate(lib, &fx.roadmap_pin, &extra, &agent, true)?;
        check!(agent.calls().is_empty(), "refused before any agent ran");
        let failure = failure_text(&r)?;
        check!(
            failure.contains("turbo"),
            "the refusal names the bad effort: {failure}"
        );
        let (review, gate) = land_escalation(&fx, &fx.roadmap_pin, &r)?;
        check_eq!(
            comments(&review).len(),
            1,
            "only the gate comment: {review}"
        );
        check!(
            gate.contains(&format!("Why: Failure (verbatim): {failure}")),
            "the gate comment carries the failure verbatim: {gate}"
        );
        check!(
            review["body"]
                .as_str()
                .is_some_and(|s| s.contains(&failure)),
            "the review summary carries it too: {review}"
        );
        Ok(())
    });
}

/// Every finder fails, so the review itself throws: the record is the thrown
/// failure, with no coverage clause (no coverage was ever produced).
#[test]
fn failed_reviewers_escalation_persists_the_failure() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, extra, agent) = escalation_cases().remove(3);
        let r = escalate(lib, &fx.roadmap_pin, &extra, &agent, true)?;
        check_eq!(r["findings"], json!([]), "no finding was produced");
        let failure = failure_text(&r)?;
        let (review, gate) = land_escalation(&fx, &fx.roadmap_pin, &r)?;
        check_eq!(
            comments(&review).len(),
            1,
            "only the gate comment: {review}"
        );
        check!(
            gate.contains(&format!("Why: Failure (verbatim): {failure}")),
            "the gate comment carries the thrown failure verbatim: {gate}"
        );
        Ok(())
    });
}

/// AC3: persisting never changes what an escalation reports.
#[test]
fn escalation_result_is_unchanged_by_persist() {
    run_real(|lib| {
        let fx = fixture()?;
        for ((name, extra, on), (_, _, off)) in
            escalation_cases().into_iter().zip(escalation_cases())
        {
            let with = escalate(lib, &fx.roadmap_pin, &extra, &on, true)?;
            let without = escalate(lib, &fx.roadmap_pin, &extra, &off, false)?;
            check!(
                with.get("persistScript").is_some(),
                "{name}: persist on returns a ladder"
            );
            for key in ["outcome", "status", "summary", "reason", "failure"] {
                check_eq!(
                    with.get(key),
                    without.get(key),
                    "{name}: {key} is the same with persist on and off"
                );
            }
        }
        Ok(())
    });
}

/// AC4: with persist off an escalation returns no ladder.
#[test]
fn escalation_without_persist_or_source_returns_no_ladder() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, extra, agent) = escalation_cases().remove(0);
        let r = escalate(lib, &fx.roadmap_pin, &extra, &agent, false)?;
        check_eq!(r["outcome"], json!("escalated"), "it escalates");
        for key in ["persistCommands", "persistScript"] {
            check!(r.get(key).is_none(), "persist off: no {key}: {r}");
        }
        Ok(())
    });
}

#[test]
fn unresolvable_source_escalates_without_dispatch() {
    run_real(|lib| {
        let fx = fixture()?;
        let broken: [(&str, Value); 5] = [
            ("a short head", json!({ "expectedHead": "abc123" })),
            ("a non-hex head", json!({ "expectedHead": "z".repeat(40) })),
            ("a missing branch", json!({ "expectedBranch": "" })),
            ("a missing base", json!({ "base": Host::undefined() })),
            ("a missing source path", json!({ "source": "   " })),
        ];
        for (name, patch) in broken {
            let a = merge(&[
                phase_args(&fx, "phase-1-clean", json!({ "persist": true })),
                patch,
            ]);
            let (r, agent) = drive(lib, a, vec![])?;
            check_eq!(r["outcome"], json!("escalated"), "{name}: no verdict");
            for key in ["gateCommands", "gateScript", "persistCommands"] {
                check!(r.get(key).is_none(), "{name}: no {key}: {r}");
            }
            check!(
                agent.calls().is_empty(),
                "{name}: the refusal precedes every agent dispatch"
            );
        }
        Ok(())
    });
}

// --- Re-review after triage: `prior` -----------------------------------------------

/// The file the triage commit adds.
const FIX_FILE: &str = "triage-fix.txt";
/// The reply triage recorded on the prior review's comment.
const FIX_REPLY: &str = "Fixed: the fallback path now keeps the write.";
/// The finding id the prior review's one comment carries.
const PRIOR_FINDING: &str = "prior-note";

/// [`fixture`] after one triage round on `phase-2-dirty`: a full review that
/// approved with one comment, a triage commit that fixed it, the comment
/// resolved `addressed` with that commit and a reply, and the review closed.
pub(crate) struct Triaged {
    pub(crate) fx: Fx,
    /// The full review's id.
    prior: String,
    /// The head the full review covered.
    prior_head: String,
    /// The head after the triage commit.
    pub(crate) head: String,
}

impl Triaged {
    /// The item's pinned identity at the post-triage head: the original
    /// base, the new head.
    fn pin(&self) -> Pin {
        Pin {
            expected_head: self.head.clone(),
            ..self.fx.roadmap_pin.clone()
        }
    }

    /// Persist-only engine arguments at the post-triage head, with the full
    /// review as `prior`.
    pub(crate) fn args(&self) -> Value {
        merge(&[
            persist_args(&self.pin()),
            json!({ "prior": { "review": self.prior, "verdict": "approve", "head": self.prior_head } }),
        ])
    }

    /// The source-bound terminal write for `phase-2-dirty` at the
    /// post-triage head, run from the worktree.
    fn mark_reviewed(&self) -> Result<std::process::Output, Failure> {
        let pin = self.pin();
        self.fx.repo.rdm_in(
            "gate",
            &[
                "phase",
                "update",
                "phase-2-dirty",
                "--status",
                "reviewed",
                "--source",
                &pin.source,
                "--base",
                &pin.base,
                "--expected-head",
                &pin.expected_head,
                "--expected-branch",
                &pin.expected_branch,
                "--no-edit",
                "--roadmap",
                ROADMAP,
                "--project",
                PROJECT,
            ],
            &self.fx.roadmap_wt(),
        )
    }
}

/// Runs `rdm <args>` in `session` from the roadmap worktree, requiring
/// success.
fn rdm_in_wt(fx: &Fx, session: &str, args: &[&str]) -> Result<String, Failure> {
    let out = fx.repo.rdm_in(session, args, &fx.roadmap_wt())?;
    check!(
        out.status.success(),
        "rdm {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// See [`Triaged`]. With `gated`, the project runs with `gates.reviewed` on
/// and the plan is approved by a plan review.
fn triaged(lib: &Lib, gated: bool) -> Result<Triaged, Failure> {
    triaged_on(lib, fixture()?, gated)
}

/// [`triaged`] on a fixture the caller made, whose reviewed range is its
/// `roadmap_pin`.
pub(crate) fn triaged_on(lib: &Lib, fx: Fx, gated: bool) -> Result<Triaged, Failure> {
    if gated {
        fx.repo.ok(
            "seed",
            &[
                "config",
                "set",
                "gates.reviewed",
                "true",
                "--project",
                PROJECT,
            ],
        )?;
        let started = fx.repo.ok(
            "seed",
            &[
                "review",
                "start",
                "--on",
                &format!("plan/{PLAN}"),
                "--no-edit",
                "--format",
                "json",
                "--project",
                PROJECT,
            ],
        )?;
        let started: Value = serde_json::from_str(&started).map_err(infra)?;
        let plan_review = started["id"].as_str().unwrap_or_default().to_owned();
        fx.repo.ok(
            "seed",
            &[
                "review",
                "submit",
                &plan_review,
                "--verdict",
                "approve",
                "--body",
                "The plan is sound.",
                "--no-edit",
                "--project",
                PROJECT,
            ],
        )?;
        fx.repo
            .ok("seed", &["commit", "-m", "chore(plan): approve the plan"])?;
    }
    let (r, _) = drive(
        lib,
        persist_args(&fx.roadmap_pin),
        vec![finding(
            PRIOR_FINDING,
            "observation",
            json!({ "location": "general" }),
        )],
    )?;
    check_eq!(
        r["outcome"],
        json!("reviewed"),
        "a concern does not hold the full review back"
    );
    let (full, _) = land(&fx, &r)?;
    check_eq!(
        full["verdict"],
        json!("approve"),
        "the full review approves"
    );
    check_eq!(comments(&full).len(), 1, "with one comment");
    let prior = full["id"].as_str().unwrap_or_default().to_owned();
    let prior_head = fx.roadmap_pin.expected_head.clone();

    let head = commit_file(
        &fx.roadmap_wt(),
        FIX_FILE,
        "fixed\n",
        "fix: keep the write on the fallback path",
    );
    rdm_in_wt(
        &fx,
        "triage",
        &[
            "review",
            "update",
            &prior,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            &head,
            "--reply",
            FIX_REPLY,
            "--project",
            PROJECT,
        ],
    )?;
    rdm_in_wt(
        &fx,
        "triage",
        &[
            "review",
            "update",
            &prior,
            "--state",
            "addressed",
            "--project",
            PROJECT,
        ],
    )?;
    rdm_in_wt(
        &fx,
        "triage",
        &["commit", "-m", "chore(plan): triage the full review"],
    )?;
    Ok(Triaged {
        fx,
        prior,
        prior_head,
        head,
    })
}

/// The command lines `prompt` tells its agent to run through the engine's
/// binary that carry `needle`.
fn named_commands(prompt: &str, needle: &str) -> Vec<String> {
    prompt
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(rdm_bin()) && l.contains(needle))
        .map(str::to_owned)
        .collect()
}

/// Runs the one command of `prompt` carrying `needle` in the fixture shell,
/// from the source checkout a reviewer works in, and parses what it prints.
fn run_named(fx: &Fx, prompt: &str, needle: &str) -> Result<Value, Failure> {
    let cmds = named_commands(prompt, needle);
    check_eq!(
        cmds.len(),
        1,
        "the prompt names one `{needle}` command: {prompt}"
    );
    let out = fx.repo.run_ok(&strict().cwd(&fx.roadmap_wt()), &cmds[0])?;
    serde_json::from_str(&out).map_err(|e| Failure::Check(format!("{}: {e}: {out}", cmds[0])))
}

/// AC2: a follow-up run hands its one finder the range from the prior head to
/// the current head and the text of the comments addressed in it.
#[test]
fn follow_up_hands_its_finder_the_triage_delta_and_the_addressed_comments() {
    run_real(|lib| {
        let t = triaged(lib, false)?;
        let (r, agent) = drive(lib, t.args(), vec![])?;
        check_eq!(r["reReview"], json!("follow-up"), "the engine's decision");
        check_eq!(
            r["follows"],
            json!(t.prior),
            "the result names the followed review"
        );
        let finders = agent.calls_with("find:");
        check_eq!(
            finders.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            vec!["find:code:follow-up"],
            "one dedicated finder, not the fleet"
        );
        let prompt = &finders[0].prompt;

        let source = run_named(&t.fx, prompt, " review source ")?;
        check_eq!(
            source["base"],
            json!(t.prior_head),
            "the range starts at the head the prior review covered"
        );
        check_eq!(
            source["head"],
            json!(t.head),
            "and ends at the current head"
        );
        check_eq!(
            source["changedFiles"],
            json!([FIX_FILE]),
            "so it holds the triage commit's file and nothing the prior review covered"
        );

        let followed = run_named(&t.fx, prompt, " review show ")?;
        check_eq!(
            followed["id"],
            json!(t.prior),
            "the review command prints the followed review"
        );
        let c = comment_with(&followed, PRIOR_FINDING)?;
        check_eq!(c["status"], json!("addressed"), "the comment's status");
        check_eq!(c["reply"], json!(FIX_REPLY), "its reply");
        check_eq!(
            c["applied_commit"],
            json!(t.head),
            "and the commit that fixed it, which is inside the range"
        );

        check_eq!(
            r["source"]["base"],
            json!(t.fx.roadmap_pin.base),
            "the result's source stays the item's pinned identity"
        );
        check_eq!(
            r["outcome"],
            json!("reviewed"),
            "a clean follow-up is reviewed with no acceptance table"
        );
        Ok(())
    });
}

/// AC3: the follow-up's persist script records a change review that follows
/// the prior review, with the prior review's head as its base.
#[test]
fn follow_up_persist_script_records_a_review_following_the_prior() {
    run_real(|lib| {
        let t = triaged(lib, false)?;
        let (r, _) = drive(lib, t.args(), vec![])?;
        let (review, _) = land(&t.fx, &r)?;
        check_eq!(
            review["follows"],
            json!(t.prior),
            "review show reports the followed review"
        );
        check_eq!(
            review["target"]["base"],
            json!(t.prior_head),
            "its base is the prior review's head"
        );
        check_eq!(
            review["target"]["head"],
            json!(t.head),
            "its head is the current head"
        );
        check_eq!(
            review["verdict"],
            json!("approve"),
            "a clean follow-up approves"
        );
        check_eq!(
            review["implements"],
            json!(format!("rdm:plan/{PLAN}")),
            "it implements the plan the prior review did"
        );
        Ok(())
    });
}

/// AC4: with the gate on, the stale approval is refused until the follow-up
/// is persisted, and then the same write succeeds through the chain.
#[test]
fn follow_up_persisted_lets_the_gated_reviewed_write_through() {
    run_real(|lib| {
        let t = triaged(lib, true)?;
        let stale = t.mark_reviewed()?;
        let err = String::from_utf8_lossy(&stale.stderr).into_owned();
        check!(
            !stale.status.success(),
            "the approval at the pre-triage head is stale"
        );
        check!(
            err.contains(&format!("that `follows` `{}`", t.prior)),
            "the refusal is the stale one, offering a follow-up of the prior review: {err}"
        );
        check!(
            phase_status(&t.fx, "phase-2-dirty")? != json!("reviewed"),
            "the refused write did not stamp reviewed"
        );

        let (r, _) = drive(lib, t.args(), vec![])?;
        land(&t.fx, &r)?;
        let written = t.mark_reviewed()?;
        check!(
            written.status.success(),
            "the same write succeeds once the follow-up is on record: {}",
            String::from_utf8_lossy(&written.stderr)
        );
        check_eq!(
            phase_status(&t.fx, "phase-2-dirty")?,
            json!("reviewed"),
            "the phase reads reviewed"
        );
        let plan = t.fx.repo.json(&[
            "plan",
            "show",
            PLAN,
            "--format",
            "json",
            "--project",
            PROJECT,
        ])?;
        check_eq!(
            plan["change_reviews"].as_array().map(Vec::len),
            Some(2),
            "the full review and its follow-up are both on record: {plan}"
        );
        Ok(())
    });
}

#[test]
fn prior_approve_at_the_current_head_reviews_nothing() {
    run_real(|lib| {
        let fx = fixture()?;
        let before = fx.repo.snapshot()?;
        let prior = "2026-11-11-0900-abcd";
        let (r, agent) = drive(
            lib,
            merge(&[
                phase_args(&fx, "phase-2-dirty", json!({ "persist": true })),
                json!({ "prior": { "review": prior, "verdict": "approve",
                                   "head": fx.roadmap_pin.expected_head } }),
            ]),
            vec![],
        )?;
        check_eq!(r["reReview"], json!("none"), "the engine's decision");
        check!(
            agent.calls().is_empty(),
            "no agent is dispatched: {:?}",
            agent.labels()
        );
        for key in [
            "outcome",
            "status",
            "findings",
            "persistCommands",
            "persistScript",
            "gateCommands",
            "gateScript",
        ] {
            check!(
                r.get(key).is_none(),
                "a run that reviewed nothing returns no {key}: {r}"
            );
        }
        check_eq!(
            r["source"]["head"],
            json!(fx.roadmap_pin.expected_head),
            "the pinned identity is returned"
        );
        check!(
            r["summary"].as_str().is_some_and(|s| s.contains(prior)),
            "the summary names the review whose approval stands: {}",
            r["summary"]
        );
        check_eq!(fx.repo.snapshot()?, before, "the plan repo is untouched");
        Ok(())
    });
}

#[test]
fn prior_request_changes_runs_the_full_review() {
    run_real(|lib| {
        let t = triaged(lib, false)?;
        let (r, agent) = drive(
            lib,
            merge(&[
                t.args(),
                json!({ "prior": { "review": t.prior, "verdict": "request-changes", "head": t.prior_head } }),
            ]),
            vec![],
        )?;
        check_eq!(r["reReview"], json!("full"), "the engine's decision");
        check!(
            r.get("follows").is_none(),
            "a full review follows nothing: {r}"
        );
        let labels = agent.labels();
        check!(
            labels.contains(&"find:code:ac".to_owned())
                && !labels.contains(&"find:code:follow-up".to_owned()),
            "the full fleet ran: {labels:?}"
        );
        let (review, _) = land(&t.fx, &r)?;
        check!(
            review.get("follows").is_none_or(Value::is_null),
            "the persisted review follows nothing: {review}"
        );
        check_eq!(
            review["target"]["base"],
            json!(t.fx.roadmap_pin.base),
            "it covers the item's whole range"
        );
        Ok(())
    });
}

#[test]
fn follow_up_with_a_blocker_in_the_delta_reworks_and_still_follows() {
    run_real(|lib| {
        let t = triaged(lib, false)?;
        let agent = Agent::scripted(|call| {
            let label = call.label.as_str();
            if label == "find:code:follow-up" {
                Reply::Value(json!({ "findings": [finding(
                    "delta-bug",
                    "defect",
                    json!({ "what_fails": "the fix drops the write again", "location": "general" }),
                )] }))
            } else if label.starts_with("refute:") {
                bundle_reply(&json!({ "delta-bug": { "inScope": true } }), call)
            } else {
                Reply::Throw(format!("unexpected agent label: {label}"))
            }
        });
        let r = run_driver(lib, REVIEW_ENGINE, t.args(), &agent)?.map_err(Failure::Js)?;
        check_eq!(r["reReview"], json!("follow-up"), "still a follow-up");
        check_eq!(
            r["outcome"],
            json!("rework"),
            "a blocker in the delta reworks"
        );
        let (review, _) = land(&t.fx, &r)?;
        check_eq!(
            review["verdict"],
            json!("request-changes"),
            "rework persists request-changes"
        );
        check_eq!(
            review["follows"],
            json!(t.prior),
            "and the review still records what it follows"
        );
        comment_with(&review, "delta-bug")?;
        Ok(())
    });
}

/// The follow-up's one reviewer stands in for the whole fleet, the
/// `architecture` reviewer included.
#[test]
fn a_structural_problem_in_the_delta_reworks() {
    run_real(|lib| {
        let t = triaged(lib, false)?;
        let agent = Agent::scripted(|call| {
            let label = call.label.as_str();
            if label == "find:code:follow-up" {
                Reply::Value(json!({ "findings": [structural("delta-copy", json!({}))] }))
            } else if label.starts_with("refute:") {
                bundle_reply(&json!({}), call)
            } else {
                Reply::Throw(format!("unexpected agent label: {label}"))
            }
        });
        let r = run_driver(lib, REVIEW_ENGINE, t.args(), &agent)?.map_err(Failure::Js)?;
        check_eq!(
            agent.labels(),
            ["find:code:follow-up", "refute:code:reading"],
            "one reviewer, and one refuter that reads"
        );
        check_eq!(r["outcome"], json!("rework"), "{r}");
        Ok(())
    });
}

// --- Review-core helpers the driver's decisions rest on ---------------------------

#[test]
fn persist_degraded_reasons_are_anchor_state_values() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        // Every build-time reason the writer records is a value core accepts.
        let reasons = js.get("PERSIST_DEGRADED_REASONS")?;
        for r in reasons.as_array().cloned().unwrap_or_default() {
            let r = r.as_str().unwrap_or_default().to_owned();
            check!(
                r.parse::<AnchorState>().is_ok(),
                "{r} is an AnchorState value"
            );
        }
        Ok(())
    });
}

#[test]
fn persist_anchor_empty_range_keeps_the_intended_path() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let d = js.call(
            "persistAnchorFor",
            vec![
                json!({ "id": "f1", "concern": "correctness", "quote": "shipped", "path": "src/foo.rs" }),
                json!("change/abc123"),
                json!({ "pathAnchors": true, "source": { "noCode": true } }),
            ],
        )?;
        check_eq!(d["quote"], json!(false), "no anchor can land");
        check_eq!(d["reason"], json!("outside-hunk"), "an empty range");
        check_eq!(
            d["intendedPath"],
            json!("src/foo.rs"),
            "the file the finding meant is still recorded"
        );
        Ok(())
    });
}

#[test]
fn has_blocking_in_scope_matrix() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let tiers: [(&str, Value, &[&str]); 2] = [
            ("default", Host::undefined(), &["blocking"]),
            ("large", json!("large"), &["blocking", "concern"]),
        ];
        for (tier_name, tier, severities) in tiers {
            for sev in severities {
                for (scope, gates) in [
                    (json!({ "inScope": false }), false),
                    (json!({ "inScope": true }), true),
                    (json!({}), true),
                ] {
                    let f = merge(&[json!({ "severity": sev, "confidence": 90 }), scope.clone()]);
                    check_eq!(
                        js.call("hasBlocking", vec![json!([f]), tier.clone()])?,
                        json!(gates),
                        "{tier_name} tier, {sev}, {scope}"
                    );
                }
            }
        }
        Ok(())
    });
}

#[test]
fn refute_prompt_plan_command_follows_mode() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let dim = json!({ "key": "correctness" });
        let f = json!({ "id": "f1", "concern": "correctness", "severity": "blocking", "confidence": 90,
                        "what_fails": "it drops a write" });
        let sentinel = "rdm plan show sentinel-plan-7f3a --format json";
        let mut prompt = |mode: &str, ctx: Value| -> Result<String, Failure> {
            Ok(js
                .call(
                    "refutePrompt",
                    vec![json!(mode), dim.clone(), f.clone(), ctx],
                )?
                .as_str()
                .unwrap_or_default()
                .to_owned())
        };
        let code_with = prompt("code", json!({ "target": "T", "planCommand": sentinel }))?;
        let code_none = prompt("code", json!({ "target": "T" }))?;
        let code_undef = prompt(
            "code",
            json!({ "target": "T", "planCommand": Host::undefined() }),
        )?;
        let code_empty = prompt("code", json!({ "target": "T", "planCommand": "" }))?;
        let plan_with = prompt("plan", json!({ "target": "T", "planCommand": sentinel }))?;
        let plan_none = prompt("plan", json!({ "target": "T" }))?;
        check!(
            code_with.contains(sentinel),
            "the injected plan command reaches the code refuter"
        );
        check!(!code_none.contains(sentinel), "no plan, no plan command");
        check_eq!(
            code_none,
            code_undef,
            "absent and undefined are one spelling"
        );
        check_eq!(code_none, code_empty, "absent and '' are one spelling");
        // Supplying a plan adds lines in both modes (the plan-read line); in
        // code mode it also adds a clause plan mode never gets.
        let added = |with: &str, without: &str| -> Vec<String> {
            let base: std::collections::HashSet<&str> = without.lines().collect();
            with.lines()
                .filter(|l| !base.contains(l))
                .map(str::to_owned)
                .collect()
        };
        let code_added = added(&code_with, &code_none);
        let plan_added = added(&plan_with, &plan_none);
        check!(
            !plan_added.is_empty() && plan_added.iter().all(|l| code_added.contains(l)),
            "plan mode adds only what code mode also adds: {plan_added:?} vs {code_added:?}"
        );
        check!(
            code_added.len() > plan_added.len(),
            "code mode adds a clause plan mode does not: {code_added:?}"
        );
        Ok(())
    });
}

#[test]
fn out_of_scope_blocker_reviewed_in_scope_reworks() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (in_scope, disposition, want) in [
            (false, "out-of-scope", "reviewed"),
            (true, "confirmed", "rework"),
        ] {
            let agent = Agent::scripted(move |call| {
                let l = call.label.as_str();
                if l == "find:code:ac" {
                    Reply::Value(
                        json!({ "ac": [{ "criterion": "AC1: it works", "status": "PASS", "evidence": "covered" }],
                                         "findings": [] }),
                    )
                } else if l == "find:code:correctness" {
                    Reply::Value(json!({ "findings": [defect("scope-bug", json!({}))] }))
                } else if l.starts_with("refute:") {
                    bundle_reply(&json!({ "scope-bug": { "inScope": in_scope } }), call)
                } else {
                    Reply::Value(json!({ "findings": [] }))
                }
            });
            let out = js.code_review(
                &agent,
                json!({ "reviewers": ["ac", "correctness"], "planCommand": "rdm plan show scope-flip --format json",
                        "target": "the change under review" }),
            )?;
            let survivors = out["survivors"].clone();
            check_eq!(
                survivors.as_array().map(Vec::len),
                Some(1),
                "inScope {in_scope}: the defect is kept"
            );
            check_eq!(
                survivors[0]["disposition"],
                json!(disposition),
                "the verdict's scope decides the disposition"
            );
            check_eq!(
                js.call(
                    "classifyOutcome",
                    vec![json!({ "codeReviews": [survivors], "acTable": out["acTable"] })]
                )?,
                json!(want),
                "inScope {in_scope} classifies {want}"
            );
        }
        Ok(())
    });
}

#[test]
fn comment_header_in_scope_round_trip() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let base = json!({ "id": "f1", "concern": "correctness", "severity": "blocking", "confidence": 90,
                           "what_fails": "it drops a write" });
        for (scope, want) in [
            (json!({ "inScope": true }), json!(true)),
            (json!({ "inScope": false }), json!(false)),
            (json!({}), Value::Null),
        ] {
            let body = js.call(
                "formatCommentBody",
                vec![merge(&[base.clone(), scope.clone()])],
            )?;
            let h = js.call("parseCommentHeader", vec![body])?;
            check_eq!(
                h["inScope"],
                want,
                "{scope}: inScope round-trips (never graded parses back null)"
            );
        }
        Ok(())
    });
}

fn legacy_body(newer_keys: &[&'static str]) -> String {
    let mut lines = vec![
        "severity: blocking",
        "confidence: 90",
        "refuted: false",
        "unrefutedReason: none",
        "dimension: correctness",
        "finding-id: f1",
    ];
    lines.extend(newer_keys);
    lines.extend(["", "correctness", "What fails: it drops a write"]);
    lines.join("\n")
}

fn assert_legacy(js: &mut Js, body: String, anchor: Option<&str>) -> Outcome {
    let h = js.call("parseCommentHeader", vec![json!(body)])?;
    check!(!h.is_null(), "a legacy body is still machine-written: {h}");
    check_eq!(h["severity"], json!("blocking"), "severity");
    check_eq!(h["confidence"], json!(90), "confidence");
    check_eq!(h["refuted"], json!(false), "refuted");
    check_eq!(h["unrefutedReason"], json!("none"), "unrefutedReason");
    check_eq!(h["dimension"], json!("correctness"), "dimension");
    check_eq!(h["findingId"], json!("f1"), "finding id");
    check_eq!(h["inScope"], Value::Null, "inScope unknown, not guessed");
    let member = |key: &str| rdm_devtools::workflow::member(&h, key).cloned();
    check_eq!(
        member("anchor"),
        anchor.map(|a| json!(a)),
        "anchor unknown where the body has none, not guessed: {h}"
    );
    check!(
        member("disposition").is_none(),
        "disposition unknown, not guessed: {h}"
    );
    check_eq!(h["whatFails"], json!("it drops a write"), "whatFails");
    Ok(())
}

#[test]
fn parse_comment_header_legacy_eight_key() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        assert_legacy(
            &mut js,
            legacy_body(&["inScope: n/a", "anchor: quote"]),
            Some("quote"),
        )
    });
}

#[test]
fn parse_comment_header_legacy_seven_key() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        assert_legacy(&mut js, legacy_body(&["inScope: n/a"]), None)?;
        // The current shape is still preferred.
        let current = js.call(
            "formatCommentBody",
            vec![
                json!({ "id": "f1", "concern": "correctness", "severity": "blocking", "confidence": 90,
                        "what_fails": "it drops a write" }),
                json!("path"),
            ],
        )?;
        check_eq!(
            js.call("parseCommentHeader", vec![current])?["anchor"],
            json!("path"),
            "the current shape parses its anchor"
        );
        Ok(())
    });
}

#[test]
fn parse_comment_header_legacy_six_key() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        assert_legacy(&mut js, legacy_body(&[]), None)
    });
}

#[test]
fn persist_anchor_invalid_path_falls_back() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let opts = json!({ "pathAnchors": true, "source": { "noCode": false } });
        for bad in ["/abs/path.rs", "../escape.rs", "   "] {
            let d = js.call(
                "persistAnchorFor",
                vec![
                    json!({ "id": "f1", "concern": "correctness", "quote": "shipped", "path": bad,
                            "location": "roadmap-work.txt:1" }),
                    json!("change/abc123"),
                    opts.clone(),
                ],
            )?;
            check_eq!(
                d["path"],
                json!("roadmap-work.txt"),
                "{bad:?} falls back to the location"
            );
            check_eq!(d["quote"], json!(true), "a usable fallback still anchors");
            check_eq!(d["reason"], Value::Null, "not a degradation");
        }
        // Negative control: no usable fallback still degrades.
        let d = js.call(
            "persistAnchorFor",
            vec![
                json!({ "id": "f2", "concern": "correctness", "quote": "shipped", "path": "/abs/path.rs",
                        "location": "throughout the gate step" }),
                json!("change/abc123"),
                opts,
            ],
        )?;
        check_eq!(d["path"], Value::Null, "no path");
        check_eq!(d["reason"], json!("path-missing"), "degraded");
        Ok(())
    });
}

#[test]
fn persist_anchor_strips_slashed_suffix() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let d = js.call(
            "persistAnchorFor",
            vec![
                json!({ "id": "f1", "concern": "correctness", "quote": "shipped", "path": "src/foo.rs:12-18",
                        "location": "prose" }),
                json!("change/abc123"),
                json!({ "pathAnchors": true, "source": { "noCode": false } }),
            ],
        )?;
        check_eq!(
            d["path"],
            json!("src/foo.rs"),
            "the range suffix is stripped"
        );
        check_eq!(d["quote"], json!(true), "anchored");
        check_eq!(d["reason"], Value::Null, "not a degradation");
        Ok(())
    });
}

// --- Held-open stdin -----------------------------------------------------------

fn stdin_ladder(lib: &Lib, fx: &Fx, id: &str) -> Result<String, Failure> {
    let (r, _) = drive(
        lib,
        args(
            &fx.task_pin,
            json!({ "task": TASK, "gate": false, "persist": true, "implements": format!("plan/{PLAN}") }),
        ),
        vec![finding(
            id,
            "concern",
            json!({ "location": "general", "what_fails": "a stub finding for a non-empty ladder" }),
        )],
    )?;
    Ok(r["persistScript"].as_str().unwrap_or_default().to_owned())
}

#[test]
fn persist_ladder_completes_under_open_stdin() {
    run_real(|lib| {
        let fx = fixture()?;
        let script = stdin_ladder(lib, &fx, "stdin-hang-regression")?;
        match fx
            .repo
            .run_open_stdin(&Run::bare(), &script, Duration::from_secs(8))?
        {
            OpenStdin::Exited { code, stdout } => {
                check_eq!(code, 0, "the ladder exits 0 with stdin held open: {stdout}");
                check!(
                    review_id(&stdout).is_some(),
                    "and reports its review: {stdout}"
                );
                Ok(())
            }
            OpenStdin::TimedOut { stdout, stderr } => Err(Failure::Check(format!(
                "the ladder hung with stdin held open: {stdout}{stderr}"
            ))),
        }
    });
}

#[test]
fn dev_null_redirects_prevent_stdin_hang() {
    run_real(|lib| {
        let fx = fixture()?;
        let script = stdin_ladder(lib, &fx, "stdin-hang-regression-stub")?;
        // A stand-in for `rdm` that reads stdin to EOF before delegating, so
        // only the ladder's own per-line redirects can let it finish.
        let stub = fx.repo.dir.path().join("stdin-blocking-rdm");
        std::fs::write(
            &stub,
            format!("#!/bin/sh\ncat >/dev/null\nexec {} \"$@\"\n", rdm_bin()),
        )
        .map_err(infra)?;
        make_executable(&stub)?;
        let blocking = script.replace(rdm_bin(), &stub.to_string_lossy());
        check!(
            blocking != script,
            "every rdm invocation now goes through the stub"
        );
        match fx
            .repo
            .run_open_stdin(&Run::bare(), &blocking, Duration::from_secs(8))?
        {
            OpenStdin::Exited { code, stdout } => {
                check_eq!(
                    code,
                    0,
                    "the redirects feed the blocking read EOF: {stdout}"
                );
                check!(
                    review_id(&stdout).is_some(),
                    "the ladder completed: {stdout}"
                );
            }
            OpenStdin::TimedOut { stdout, stderr } => {
                return Err(Failure::Check(format!(
                    "the ladder hung despite its redirects: {stdout}{stderr}"
                )));
            }
        }
        // The redirect-strip mutant must hang: the Session deadline expires and
        // the process group is killed.
        let stripped = blocking.replace(" < /dev/null", "");
        check!(stripped != blocking, "the mutant removes the redirects");
        match fx
            .repo
            .run_open_stdin(&Run::bare(), &stripped, Duration::from_millis(1500))?
        {
            OpenStdin::TimedOut { .. } => Ok(()),
            OpenStdin::Exited { code, stdout } => Err(Failure::Check(format!(
                "without the redirects the stub must block on stdin, but the ladder exited {code}: {stdout}"
            ))),
        }
    });
}
