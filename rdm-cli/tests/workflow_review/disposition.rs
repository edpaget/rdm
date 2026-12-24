//! What becomes of every finding: each scenario drives a real review engine
//! with a scripted fleet, runs the `persistScript` it returns against
//! `CARGO_BIN_EXE_rdm` in a temporary plan repo, and reads the review back.
//!
//! The scenarios plant findings of every fate (confirmed, not reproduced, not
//! run, outside the plan, advisory, an observation) and check
//! that the persisted review holds each of them with its disposition, that its
//! summary counts them, and that recording them changes no outcome.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::driver::{Fx, PROJECT, finding, fixture, land, persist_args};
use crate::guidance::drive_as;
use crate::plan_driver::plan_repo;
use crate::plan_fixture::{PlanRepo, Run, review_id};
use crate::sandbox::rdm_bin;
use crate::settled::settled;
use crate::support::{
    Agent, Failure, Js, Outcome, PLAN_ENGINE, Reply, bundle_reply, ids, listed, merge, run_driver,
    run_real, violation,
};

/// The phase [`persist_args`] reviews.
const PHASE: &str = "phase/rm-rev/phase-2-dirty";

/// A plan refuter's verdict that refutes the finding.
fn refuted(rationale: &str) -> Value {
    json!({ "refuted": true, "confidence": 90, "rationale": rationale })
}

/// A code refuter's verdict that the finding does not reproduce.
fn not_reproduced(found: &str) -> Value {
    json!({ "verdict": "not-reproduced", "found": found })
}

/// A blocking plan finding, plus `extra`.
fn plan_finding(id: &str, extra: Value) -> Value {
    merge(&[
        json!({ "id": id, "severity": "blocking", "confidence": 90, "concern": "code-change",
                "what_fails": format!("{id} fails") }),
        extra,
    ])
}

/// A fleet whose finder for dimension `d` reports `found[d]`, whose refuter of
/// finding `id` answers `verdicts[id]` (upheld when absent, a crash of its whole
/// call when it is the string `throw`), and whose consolidator groups the pipeline ids of
/// `cluster` (none: every finding stays its own unit). The `ac` finder reports
/// one PASS row.
pub(crate) fn panel(found: Value, verdicts: Value, cluster: Option<Vec<&'static str>>) -> Agent {
    panel_with_ac("PASS", found, verdicts, cluster)
}

/// [`panel`] whose `ac` finder reports its one row as `status`.
pub(crate) fn panel_with_ac(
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
        if label.starts_with("refute:code:") {
            let crash = listed(call)
                .iter()
                .any(|f| verdicts[f["id"].as_str().unwrap_or_default()] == json!("throw"));
            return if crash {
                Reply::Throw("refuter down".into())
            } else {
                bundle_reply(&verdicts, call)
            };
        }
        if let Some(rest) = label.strip_prefix("refute:") {
            let id = rest.split_once(':').map_or("", |(_, id)| id);
            return match verdicts.get(id) {
                Some(verdict) => Reply::Value(verdict.clone()),
                None => Reply::Value(json!({ "refuted": false, "confidence": 95 })),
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

/// Five findings: `gone` does not reproduce, `nit` is an observation, `rule`
/// breaks a rule no list gives a kind, `other` is outside the plan, and `kept`
/// is a finding of `kind`.
fn mixed(kind: &str) -> Agent {
    panel(
        json!({
            "correctness": [
                finding("gone", "defect", json!({ "location": "roadmap-work.txt:1" })),
                finding("other", "defect", json!({})),
            ],
            "tests": [
                finding("nit", "observation", json!({})),
                violation("rule", "docs/rules.md", json!({})),
            ],
            "changelog": [finding("kept", kind, json!({}))],
        }),
        json!({ "gone": not_reproduced("the caller already checks it"), "other": { "inScope": false } }),
        None,
    )
}

#[test]
fn a_mixed_fleet_is_recorded_in_full() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &mixed("observation"))?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome");
        check_eq!(
            ids(&r, "findings"),
            ["other", "rule", "nit", "kept"],
            "only the survivors"
        );

        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        assert_summary_line(
            &review,
            "Finder outputs: 5 (7 of 7 reviewers ran) - confirmed 0, could not be run 0, out of \
             scope 1, advisory 1, observations 2, not reproduced 1.",
        )?;
        let comments = recorded(&mut js, &review)?;
        check_eq!(
            fates(&comments),
            json!({
                "kept": ["observation", "open"],
                "nit": ["observation", "open"],
                "rule": ["advisory", "open"],
                "other": ["out-of-scope", "open"],
                "gone": ["not-reproduced", "wont-fix"],
            }),
            "each finding with what became of it"
        );
        let gone = &comments["gone"];
        check_eq!(
            gone.header["verdict"],
            json!("not-reproduced"),
            "the header has the verdict"
        );
        for text in [
            "gone fails",
            "roadmap-work.txt:1",
            "run gone",
            "the caller already checks it",
        ] {
            check!(gone.body().contains(text), "{text}: {}", gone.body());
        }
        check!(
            gone.comment["reply"].is_null(),
            "closed with no reply: {}",
            gone.comment
        );
        Ok(())
    });
}

#[test]
fn a_confirmed_defect_still_reworks() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &mixed("defect"))?;
        check_eq!(r["outcome"], json!("rework"), "the outcome");
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("request-changes"), "the verdict");
        assert_summary_line(
            &review,
            "Finder outputs: 5 (7 of 7 reviewers ran) - confirmed 1, could not be run 0, out of \
             scope 1, advisory 1, observations 1, not reproduced 1.",
        )?;
        check_eq!(recorded(&mut js, &review)?.len(), 5, "all five findings");
        Ok(())
    });
}

#[test]
fn findings_of_a_crashed_refuter_are_counted() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut js = Js::open(lib)?;
        let agent = panel(
            json!({ "correctness": [
                finding("down", "defect", json!({})),
                finding("gone", "defect", json!({})),
            ] }),
            json!({ "down": "throw", "gone": not_reproduced("it works") }),
            None,
        );
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
        check_eq!(r["outcome"], json!("escalated"), "the outcome");
        let (review, _) = land(&fx, &r)?;
        check!(
            review["body"].as_str().is_some_and(|b| b.contains(
                "Finder outputs: 2 (7 of 7 reviewers ran) - confirmed 0, could not be run 1, \
                 out of scope 0, advisory 0, observations 0, not reproduced 1."
            )),
            "the counts: {review}"
        );
        check_eq!(
            fates(&recorded(&mut js, &review)?),
            json!({
                "down": ["could-not-run", "open"],
                "gone": ["not-reproduced", "wont-fix"],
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
            json!({ "correctness": [finding("gone", "defect", json!({}))] }),
            json!({ "gone": merge(&[not_reproduced("no"), json!({ "correction": "a narrower claim" })]) }),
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
                "gone": ["not-reproduced", "wont-fix"],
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
                not_reproduced("no"),
                "not-reproduced",
                "wont-fix",
                "confirmed 0, could not be run 0, out of scope 0, advisory 0, observations 0, \
                 not reproduced 3",
            ),
            (
                json!({}),
                "confirmed",
                "open",
                "confirmed 3, could not be run 0, out of scope 0, advisory 0, observations 0, \
                 not reproduced 0",
            ),
        ] {
            let fx = fixture()?;
            let mut js = Js::open(lib)?;
            // `lead` is the unit's representative: the first member.
            let agent = panel(
                json!({ "correctness": [
                    finding("lead", "defect", json!({})),
                    finding("second", "defect", json!({ "why": "the second\nreason", "location": "a.rs:2" })),
                    finding("third", "defect", json!({ "recommendation": "the third remedy" })),
                ] }),
                json!({ "lead": verdict }),
                Some(vec!["c0", "c1", "c2"]),
            );
            let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
            let (review, _) = land(&fx, &r)?;
            assert_summary_line(
                &review,
                &format!(
                    "Finder outputs: 3 (7 of 7 reviewers ran) - {counts}; 3 findings merged into 1 \
                     unit."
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
                "run lead",
                "run second",
                "run third",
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
    plan_finding(
        "known",
        json!({ "what_fails": "the plan omits regenerating the checked-in plugin tree entirely" }),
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
            json!({ "code-change": [plan_finding("gone", json!({})), dismissed()] }),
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
            json!({ "scope": [plan_finding("gone", json!({ "concern": "scope" }))] }),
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

/// `review` holds the dropped finding `claim` with `disposition`, and its
/// refuter's correction as an open, non-gating comment naming it; its summary
/// has the line `counts`.
fn assert_correction(js: &mut Js, review: &Value, disposition: &str, counts: &str) -> Outcome {
    let comments = recorded(js, review)?;
    check_eq!(
        fates(&comments),
        json!({ "claim": [disposition, "wont-fix"], "claim.correction": ["correction", "open"] }),
        "the finding is closed and its correction is open"
    );
    let kept = &comments["claim.correction"];
    check!(kept.is("correction"), "its disposition");
    check_eq!(
        kept.header["whatFails"],
        json!("only the retry path is affected"),
        "the correction is what the comment claims"
    );
    check!(
        kept.header["severity"] == json!("suggestion")
            || kept.header["kind"] == json!("observation"),
        "it is of a sort that never gates: {}",
        kept.header
    );
    check!(
        kept.body().contains(&format!("claim ({disposition})"))
            && kept.body().contains("claim fails"),
        "it names the finding it came from: {}",
        kept.body()
    );
    assert_summary_line(review, counts)
}

/// The summary of a plan review whose one finding was refuted and corrected.
const CORRECTED_PLAN: &str = "Finder outputs: 1 (3 of 3 reviewers ran) - survived 0, refuted 1, \
                              below the confidence floor 0, non-gating 0, passed through for \
                              budget 0, refuter crashed 0; corrections kept 1.";

#[test]
fn a_refuters_correction_is_kept_and_does_not_gate() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let correction = json!({ "correction": "only the retry path is affected" });

        let fx = fixture()?;
        let code = |verdict: &Value| {
            let agent = panel(
                json!({ "correctness": [finding("claim", "defect", json!({}))] }),
                json!({ "claim": verdict }),
                None,
            );
            drive_as(lib, persist_args(&fx.roadmap_pin), &agent)
        };
        let plain = not_reproduced("the main path is fine");
        let (without, with) = (code(&plain)?, code(&merge(&[plain, correction.clone()]))?);
        check_eq!(with["outcome"], json!("reviewed"), "code: the outcome");
        check_eq!(
            decided(&with),
            decided(&without),
            "code: nothing it decides"
        );
        assert_correction(
            &mut js,
            &land(&fx, &with)?.0,
            "not-reproduced",
            "Finder outputs: 1 (7 of 7 reviewers ran) - confirmed 0, could not be run 0, out of \
             scope 0, advisory 0, observations 0, not reproduced 1; corrections kept 1.",
        )?;

        let repo = plan_repo()?;
        let run = |verdict: &Value| {
            let agent = panel(
                json!({ "code-change": [plan_finding("claim", json!({}))] }),
                json!({ "claim": verdict }),
                None,
            );
            run_driver(lib, PLAN_ENGINE, plan_args(json!({})), &agent)?.map_err(Failure::Js)
        };
        let plain = refuted("the main path is fine");
        let (without, with) = (run(&plain)?, run(&merge(&[plain, correction]))?);
        check_eq!(with["outcome"], json!("reviewed"), "plan: the outcome");
        check_eq!(
            decided(&with),
            decided(&without),
            "plan: nothing it decides"
        );
        assert_correction(
            &mut js,
            &land_plan(&repo, &with)?,
            "refuted",
            CORRECTED_PLAN,
        )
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
            json!({ "scope": [plan_finding("claim", json!({ "concern": "scope" }))] }),
            json!({ "claim": verdict }),
            None,
        );
        let args = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r",
                           "phase": "phase-1-x", "persist": true });
        let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome");
        let review = land_plan(&repo, &r["units"][0])?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        assert_correction(&mut js, &review, "refuted", CORRECTED_PLAN)
    });
}

/// A review of the phase that dropped its only finding; the engine's result
/// and the persisted review.
fn all_dropped(lib: &crate::support::Lib, fx: &Fx) -> Result<(Value, Value), Failure> {
    let agent = panel(
        json!({ "correctness": [finding("gone", "defect", json!({}))] }),
        json!({ "gone": not_reproduced("no") }),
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
            json!({ "correctness": [finding("gone", "defect", json!({ "repeats": link }))] }),
            json!({}),
            None,
        );
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "settled": known })]);
        let r = drive_as(lib, args, &agent)?;
        check_eq!(
            r["outcome"],
            json!("rework"),
            "confirmed this time, it gates"
        );
        Ok(())
    });
}
