//! What becomes of every finding: each scenario drives a real review engine
//! with a scripted fleet, runs the `persistScript` it returns against
//! `CARGO_BIN_EXE_rdm` in a temporary plan repo, and reads the review back.
//!
//! The scenarios plant findings of every fate (upheld, refuted, below the
//! confidence floor, never graded, over budget, refuter crashed) and check
//! that the persisted review holds each of them with its disposition, that its
//! summary counts them, and that recording them changes no outcome.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::driver::{Fx, PROJECT, finding, fixture, land, merge, persist_args};
use crate::guidance::{drive_as, upheld};
use crate::plan_driver::plan_repo;
use crate::plan_fixture::{PlanRepo, Run, review_id};
use crate::sandbox::rdm_bin;
use crate::settled::settled;
use crate::support::{Agent, Failure, Js, Outcome, PLAN_ENGINE, Reply, ids, run_driver, run_real};

/// The phase [`persist_args`] reviews.
const PHASE: &str = "phase/rm-rev/phase-2-dirty";

/// A verdict that refutes the finding.
fn refuted(rationale: &str) -> Value {
    json!({ "refuted": true, "confidence": 90, "rationale": rationale })
}

/// A fleet whose finder for dimension `d` reports `found[d]`, whose refuter of
/// finding `id` answers `verdicts[id]` (upheld when absent, a crash when it is
/// the string `throw`), and whose consolidator groups the pipeline ids of
/// `cluster` (none: every finding stays its own unit). The `ac` finder reports
/// one PASS row.
fn panel(found: Value, verdicts: Value, cluster: Option<Vec<&'static str>>) -> Agent {
    panel_with_ac("PASS", found, verdicts, cluster)
}

/// [`panel`] whose `ac` finder reports its one row as `status`.
fn panel_with_ac(
    status: &'static str,
    found: Value,
    verdicts: Value,
    cluster: Option<Vec<&'static str>>,
) -> Agent {
    Agent::scripted(move |call| {
        let label = call.label.as_str();
        if let Some(rest) = label.strip_prefix("find:") {
            let dim = rest.split(':').nth(1).unwrap_or_default();
            let findings = found.get(dim).cloned().unwrap_or_else(|| json!([]));
            if findings.is_null() {
                return Reply::Null;
            }
            if label == "find:code:ac" {
                return Reply::Value(json!({ "findings": findings,
                    "ac": [{ "criterion": "AC1: it works", "status": status, "evidence": "tested" }] }));
            }
            return Reply::Value(json!({ "findings": findings }));
        }
        if let Some(rest) = label.strip_prefix("refute:") {
            let id = rest.split_once(':').map_or("", |(_, id)| id);
            return match verdicts.get(id) {
                Some(Value::String(s)) if s == "throw" => Reply::Throw("refuter down".into()),
                Some(verdict) => Reply::Value(verdict.clone()),
                None => Reply::Value(upheld()),
            };
        }
        match &cluster {
            Some(ids) if label.starts_with("consolidate:") => {
                Reply::Value(json!({ "clusters": [{ "ids": ids, "why": "one defect" }] }))
            }
            _ => Reply::Null,
        }
    })
}

/// A persisted comment: its parsed header and the comment itself.
struct Recorded {
    header: Value,
    comment: Value,
}

impl Recorded {
    fn body(&self) -> &str {
        self.comment["body"].as_str().unwrap_or_default()
    }
    fn is(&self, disposition: &str) -> bool {
        self.header["disposition"] == json!(disposition)
    }
}

/// Every comment of `review`, by finding id, its header parsed by the
/// writer's own inverse.
fn recorded(js: &mut Js, review: &Value) -> Result<BTreeMap<String, Recorded>, Failure> {
    let mut out = BTreeMap::new();
    for comment in review["comments"].as_array().into_iter().flatten() {
        let header = js.call("parseCommentHeader", vec![comment["body"].clone()])?;
        let id = header["findingId"].as_str().unwrap_or_default().to_owned();
        check!(!id.is_empty(), "every comment names its finding: {comment}");
        let entry = Recorded {
            header,
            comment: comment.clone(),
        };
        check!(
            out.insert(id.clone(), entry).is_none(),
            "{id} is recorded once: {review}"
        );
    }
    Ok(out)
}

/// `{ id: [disposition, comment status] }` of `comments`.
fn fates(comments: &BTreeMap<String, Recorded>) -> Value {
    json!(
        comments
            .iter()
            .map(|(id, r)| (
                id.clone(),
                json!([r.header["disposition"], r.comment["status"]])
            ))
            .collect::<BTreeMap<_, _>>()
    )
}

/// The review's own summary text holds the line `want`.
fn assert_summary_line(review: &Value, want: &str) -> Outcome {
    let body = review["body"].as_str().unwrap_or_default();
    check!(
        body.lines().any(|l| l == want),
        "the summary states {want:?}: {body}"
    );
    Ok(())
}

/// Four findings, one of each fate a small review produces: `gone` is
/// refuted, `faint` is below the floor, `nit` never gates, `kept` survives at
/// `severity`.
fn mixed(severity: &str) -> Agent {
    panel(
        json!({
            "correctness": [
                finding("gone", "blocking", json!({ "location": "roadmap-work.txt:1" })),
                finding("faint", "concern", json!({ "confidence": 60 })),
            ],
            "tests": [finding("nit", "suggestion", json!({}))],
            "changelog": [finding("kept", severity, json!({}))],
        }),
        json!({ "gone": refuted("the caller already checks it") }),
        None,
    )
}

const MIXED_LINE: &str = "Finder outputs: 4 (7 of 7 reviewers ran) - survived 1, refuted 1, \
                          below the confidence floor 1, non-gating 1, passed through for budget 0, \
                          refuter crashed 0.";

#[test]
fn a_mixed_fleet_is_recorded_in_full() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &mixed("concern"))?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome");
        check_eq!(ids(&r, "findings"), ["kept", "nit"], "only the survivors");

        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        assert_summary_line(&review, MIXED_LINE)?;
        let comments = recorded(&mut js, &review)?;
        check_eq!(
            fates(&comments),
            json!({
                "kept": ["survived", "open"],
                "nit": ["non-gating", "open"],
                "gone": ["refuted", "wont-fix"],
                "faint": ["below-floor", "wont-fix"],
            }),
            "each finding with what became of it"
        );
        let gone = &comments["gone"];
        check_eq!(
            gone.header["refuted"],
            json!(true),
            "the header says refuted"
        );
        for text in [
            "gone fails",
            "roadmap-work.txt:1",
            "the caller already checks it",
        ] {
            check!(gone.body().contains(text), "{text}: {}", gone.body());
        }
        check!(
            gone.comment["reply"].is_null(),
            "closed with no reply: {}",
            gone.comment
        );
        check_eq!(
            comments["faint"].header["refuted"],
            json!(false),
            "a finding below the floor was not refuted"
        );
        Ok(())
    });
}

#[test]
fn a_surviving_blocker_still_reworks() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &mixed("blocking"))?;
        check_eq!(r["outcome"], json!("rework"), "the outcome");
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("request-changes"), "the verdict");
        assert_summary_line(&review, MIXED_LINE)?;
        check_eq!(recorded(&mut js, &review)?.len(), 4, "all four findings");
        Ok(())
    });
}

#[test]
fn crashed_and_over_budget_findings_are_counted() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let agent = panel(
            json!({ "correctness": [
                finding("graded", "blocking", json!({ "confidence": 95 })),
                finding("waiting", "blocking", json!({})),
            ] }),
            json!({ "graded": "throw" }),
            None,
        );
        let args = merge(&[
            persist_args(&fx.roadmap_pin),
            json!({ "maxRefutations": 1 }),
        ]);
        let r = drive_as(lib, args, &agent)?;
        check_eq!(r["outcome"], json!("escalated"), "the outcome");
        let (review, _) = land(&fx, &r)?;
        assert_summary_line(
            &review,
            "Finder outputs: 2 (7 of 7 reviewers ran) - survived 0, refuted 0, below the \
             confidence floor 0, non-gating 0, passed through for budget 1, refuter crashed 1.",
        )?;
        check_eq!(
            fates(&recorded(&mut js, &review)?),
            json!({
                "graded": ["refuter-crashed", "open"],
                "waiting": ["budget", "open"],
                "review-gate": ["gate", "open"],
            }),
            "both, and the comment naming why the review escalated"
        );
        Ok(())
    });
}

/// An unmet criterion with nothing left to act on adds the `review-gate`
/// comment ahead of the correction and the dropped finding, and closing the
/// dropped one leaves both of them open.
#[test]
fn a_gate_comment_stays_open_beside_a_dropped_finding() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let agent = panel_with_ac(
            "FAIL",
            json!({ "correctness": [finding("gone", "blocking", json!({}))] }),
            json!({ "gone": merge(&[refuted("no"), json!({ "correction": "a narrower claim" })]) }),
            None,
        );
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
        check_eq!(r["outcome"], json!("rework"), "the unmet criterion gates");
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("request-changes"), "the verdict");
        check_eq!(
            fates(&recorded(&mut js, &review)?),
            json!({
                "review-gate": ["gate", "open"],
                "gone.correction": ["correction", "open"],
                "gone": ["refuted", "wont-fix"],
            }),
            "only the dropped finding is closed"
        );
        Ok(())
    });
}

#[test]
fn zero_findings_say_so() {
    run_real(|lib| {
        for (found, want) in [
            (
                json!({}),
                "Finder outputs: 0 (7 of 7 reviewers ran) - the finders returned nothing.",
            ),
            (
                json!({ "tests": null }),
                "Finder outputs: 0 (6 of 7 reviewers ran) - the finders returned nothing.",
            ),
        ] {
            let fx = fixture()?;
            let agent = panel(found, json!({}), None);
            let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
            let (review, _) = land(&fx, &r)?;
            assert_summary_line(&review, want)?;
        }
        Ok(())
    });
}

#[test]
fn a_merged_unit_accounts_for_every_member() {
    run_real(|lib| {
        for (verdict, disposition, status, counts) in [
            (
                refuted("no"),
                "refuted",
                "wont-fix",
                "survived 0, refuted 3",
            ),
            (upheld(), "survived", "open", "survived 3, refuted 0"),
        ] {
            let fx = fixture()?;
            let mut js = Js::open(lib)?;
            // `lead` is the unit's representative: the most confident member.
            let agent = panel(
                json!({ "correctness": [
                    finding("lead", "concern", json!({ "confidence": 95 })),
                    finding("second", "concern", json!({ "why": "the second\nreason", "location": "a.rs:2" })),
                    finding("third", "suggestion", json!({ "recommendation": "the third remedy" })),
                ] }),
                json!({ "lead": verdict }),
                Some(vec!["c0", "c1", "c2"]),
            );
            let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
            let (review, _) = land(&fx, &r)?;
            assert_summary_line(
                &review,
                &format!(
                    "Finder outputs: 3 (7 of 7 reviewers ran) - {counts}, below the confidence \
                     floor 0, non-gating 0, passed through for budget 0, refuter crashed 0; 3 \
                     findings merged into 1 unit."
                ),
            )?;
            let comments = recorded(&mut js, &review)?;
            check_eq!(
                fates(&comments),
                json!({ "lead": [disposition, status] }),
                "one comment for the unit"
            );
            let lead = &comments["lead"];
            for text in [
                "lead fails",
                "second fails",
                "the second reason",
                "a.rs:2",
                "third fails",
                "the third remedy",
            ] {
                check!(lead.body().contains(text), "{text}: {}", lead.body());
            }
            check_eq!(
                lead.header["whatFails"],
                json!("lead fails"),
                "the unit's own claim is the representative's"
            );
        }
        Ok(())
    });
}

/// The arguments of a persisted review of plan `p` in [`plan_repo`].
fn plan_args(extra: Value) -> Value {
    merge(&[
        json!({ "rdmBin": rdm_bin(), "project": "prv", "implementationPlan": true,
                "planSlug": "p", "persist": true }),
        extra,
    ])
}

/// Runs the plan engine's persist script; the review it created.
fn land_plan(repo: &PlanRepo, result: &Value) -> Result<Value, Failure> {
    let out = repo.run_ok(
        &Run::bare(),
        result["persistScript"].as_str().unwrap_or_default(),
    )?;
    let id = review_id(&out)
        .ok_or_else(|| Failure::Check(format!("the script prints the review's id: {out}")))?;
    repo.review("prv", &id)
}

/// A plan finding a `wont-fix` task already dismissed.
fn dismissed() -> Value {
    finding(
        "known",
        "blocking",
        json!({ "concern": "code-change",
                "what_fails": "the plan omits regenerating the checked-in plugin tree entirely" }),
    )
}

#[test]
fn a_finding_matching_a_wont_fix_task_is_recorded() {
    run_real(|lib| {
        let repo = plan_repo()?;
        let mut js = Js::open(lib)?;
        let agent = panel(
            json!({ "code-change": [dismissed()] }),
            json!({ "known": { "refuted": false, "confidence": 90, "correction": "only the skills are missed" } }),
            None,
        );
        let args = plan_args(json!({ "wontFixedTexts": [dismissed()["what_fails"]] }));
        let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome");
        check_eq!(r["findings"], json!([]), "it leaves the report");
        let review = land_plan(&repo, &r)?;
        assert_summary_line(
            &review,
            "Finder outputs: 1 (3 of 3 reviewers ran) - survived 0, refuted 0, below the \
             confidence floor 0, non-gating 0, passed through for budget 0, refuter crashed 0, \
             already closed wont-fix 1; corrections kept 1.",
        )?;
        let comments = recorded(&mut js, &review)?;
        check_eq!(
            fates(&comments),
            json!({ "known": ["wont-fixed", "wont-fix"], "known.correction": ["correction", "open"] }),
            "but not the record"
        );
        let correction = comments["known.correction"].body();
        check!(
            correction.contains("known (wont-fixed)"),
            "the correction names what became of its origin: {correction}"
        );
        Ok(())
    });
}

/// A plan review with nowhere to persist (a plan in a file) still returns the
/// record: the result is the only place its dropped findings are kept.
#[test]
fn a_plan_review_that_persists_nothing_returns_the_record() {
    run_real(|lib| {
        let agent = panel(
            json!({ "code-change": [finding("gone", "blocking", json!({})), dismissed()] }),
            json!({ "gone": merge(&[refuted("no"), json!({ "correction": "a narrower claim" })]) }),
            None,
        );
        let args = json!({ "implementationPlan": true, "planFile": "/tmp/plan.md",
                           "wontFixedTexts": [dismissed()["what_fails"]] });
        let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        check!(r.get("persistScript").is_none(), "nothing to run: {r}");
        check_eq!(
            ids(&r["record"], "dropped"),
            ["gone", "known"],
            "the dropped findings"
        );
        check_eq!(
            r["record"]["corrections"][0]["what_fails"],
            json!("a narrower claim"),
            "and the correction"
        );

        // An item's review reports it on the unit and on the flattened result.
        let agent = panel(
            json!({ "scope": [finding("gone", "blocking", json!({}))] }),
            json!({ "gone": refuted("no") }),
            None,
        );
        let args = json!({ "task": "t", "persist": false });
        let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        for record in [&r["record"], &r["units"][0]["record"]] {
            check_eq!(ids(record, "dropped"), ["gone"], "{r}");
        }
        Ok(())
    });
}

/// `result` without what may differ when a correction is recorded.
fn decided(result: &Value) -> Value {
    json!([
        result["outcome"],
        result["status"],
        result["findings"],
        result["summary"]
    ])
}

/// `review` holds the refuted finding `claim`, and its refuter's correction as
/// an open, non-gating comment naming it; `reviewers` ran (`<ran> of <total>`).
fn assert_correction(js: &mut Js, review: &Value, reviewers: &str) -> Outcome {
    let comments = recorded(js, review)?;
    check_eq!(
        fates(&comments),
        json!({ "claim": ["refuted", "wont-fix"], "claim.correction": ["correction", "open"] }),
        "the finding is closed and its correction is open"
    );
    let kept = &comments["claim.correction"];
    check!(kept.is("correction"), "its disposition");
    check_eq!(
        kept.header["whatFails"],
        json!("only the retry path is affected"),
        "the correction is what the comment claims"
    );
    check_eq!(
        kept.header["severity"],
        json!("suggestion"),
        "a severity that never gates"
    );
    check!(
        kept.body().contains("claim (refuted)") && kept.body().contains("claim fails"),
        "it names the finding it came from: {}",
        kept.body()
    );
    assert_summary_line(
        review,
        &format!(
            "Finder outputs: 1 ({reviewers} reviewers ran) - survived 0, refuted 1, below the \
             confidence floor 0, non-gating 0, passed through for budget 0, refuter crashed 0; \
             corrections kept 1."
        ),
    )
}

#[test]
fn a_refuters_correction_is_kept_and_does_not_gate() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let plain = refuted("the main path is fine");
        let corrected = merge(&[
            plain.clone(),
            json!({ "correction": "only the retry path is affected" }),
        ]);
        let claim = |dim: &str, verdict: &Value| {
            panel(
                json!({ dim: [finding("claim", "blocking", json!({}))] }),
                json!({ "claim": verdict }),
                None,
            )
        };

        let fx = fixture()?;
        let args = persist_args(&fx.roadmap_pin);
        let without = drive_as(lib, args.clone(), &claim("correctness", &plain))?;
        let with = drive_as(lib, args, &claim("correctness", &corrected))?;
        check_eq!(with["outcome"], json!("reviewed"), "code: the outcome");
        check_eq!(
            decided(&with),
            decided(&without),
            "code: nothing it decides"
        );
        assert_correction(&mut js, &land(&fx, &with)?.0, "7 of 7")?;

        let repo = plan_repo()?;
        let run = |verdict: &Value| {
            run_driver(
                lib,
                PLAN_ENGINE,
                plan_args(json!({})),
                &claim("code-change", verdict),
            )?
            .map_err(Failure::Js)
        };
        let (without, with) = (run(&plain)?, run(&corrected)?);
        check_eq!(with["outcome"], json!("reviewed"), "plan: the outcome");
        check_eq!(
            decided(&with),
            decided(&without),
            "plan: nothing it decides"
        );
        assert_correction(&mut js, &land_plan(&repo, &with)?, "3 of 3")
    });
}

/// A plan review of an item builds its ladder apart from a review of an
/// implementation plan, one per unit, and records the same things.
#[test]
fn an_items_plan_review_records_what_it_dropped() {
    run_real(|lib| {
        let repo = plan_repo()?;
        let mut js = Js::open(lib)?;
        let verdict = merge(&[
            refuted("the main path is fine"),
            json!({ "correction": "only the retry path is affected" }),
        ]);
        let agent = panel(
            json!({ "scope": [finding("claim", "blocking", json!({}))] }),
            json!({ "claim": verdict }),
            None,
        );
        let args = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r",
                           "phase": "phase-1-x", "persist": true });
        let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome");
        let review = land_plan(&repo, &r["units"][0])?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        assert_correction(&mut js, &review, "3 of 3")
    });
}

/// A review of the phase that dropped its only finding; the engine's result
/// and the persisted review.
fn all_dropped(lib: &crate::support::Lib, fx: &Fx) -> Result<(Value, Value), Failure> {
    let agent = panel(
        json!({ "correctness": [finding("gone", "blocking", json!({}))] }),
        json!({ "gone": refuted("no") }),
        None,
    );
    let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
    let (review, _) = land(fx, &r)?;
    Ok((r, review))
}

#[test]
fn dropped_findings_need_no_triage() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, review) = all_dropped(lib, &fx)?;
        check_eq!(
            review["comments"].as_array().map(Vec::len),
            Some(1),
            "the dropped finding is on the record"
        );
        let open = fx.repo.json(&[
            "review",
            "list",
            "--open-comments",
            "--format",
            "json",
            "--project",
            PROJECT,
        ])?;
        check_eq!(open, json!([]), "no review waits for triage");
        let id = review["id"].as_str().unwrap_or_default();
        fx.repo.ok(
            "triage",
            &[
                "review",
                "update",
                id,
                "--state",
                "addressed",
                "--project",
                PROJECT,
            ],
        )?;
        check_eq!(
            fx.repo.review(PROJECT, id)?["state"],
            json!("addressed"),
            "it closes at once"
        );
        Ok(())
    });
}

#[test]
fn a_dropped_finding_is_not_settled() {
    run_real(|lib| {
        let fx = fixture()?;
        let (_, review) = all_dropped(lib, &fx)?;
        let known = settled(&fx, PHASE)?;
        check_eq!(known, Vec::<String>::new(), "nothing was settled");

        // The next review raises it again, naming the earlier comment.
        let link = format!(
            "rdm:review/{}#c1",
            review["id"].as_str().unwrap_or_default()
        );
        let agent = panel(
            json!({ "correctness": [finding("gone", "blocking", json!({ "repeats": link }))] }),
            json!({}),
            None,
        );
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "settled": known })]);
        let r = drive_as(lib, args, &agent)?;
        check_eq!(r["outcome"], json!("rework"), "upheld this time, it gates");
        Ok(())
    });
}
