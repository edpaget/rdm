//! Outcome classification, the outcome→status mapping and the mode-dispatched
//! gate policy.

use rdm_devtools::workflow::Host;
use serde_json::{Value, json};

use crate::support::{
    Agent, Failure, Js, Outcome, Reply, bundle_reply, defect, demonstrated, merge, run_real,
};

fn classify(js: &mut Js, input: Value) -> Result<Value, Failure> {
    js.call("classifyOutcome", vec![input])
}

/// A finding that ended as `disposition`.
fn graded(kind: &str, disposition: &str) -> Value {
    json!({ "id": "x", "kind": kind, "disposition": disposition, "what_fails": "boom" })
}

#[test]
fn classify_outcome_and_status_mapping() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        check_eq!(
            js.get("OUTCOMES")?,
            json!(["reviewed", "rework", "escalated"]),
            "the outcome vocabulary"
        );
        let gates = json!([graded("defect", "confirmed")]);
        let cases = [
            (
                json!({ "codeReviews": [gates, gates] }),
                "rework",
                "a finding that gates on the last round is rework",
            ),
            (
                json!({ "codeReviews": [[]] }),
                "reviewed",
                "a clean review is reviewed",
            ),
            (
                json!({ "codeReviews": [] }),
                "escalated",
                "no round at all is no review",
            ),
        ];
        for (input, want, why) in cases {
            check_eq!(classify(&mut js, input)?, json!(want), "{why}");
        }
        let statuses = [
            ("reviewed", "phase", "reviewed"),
            ("reviewed", "task", "reviewed"),
            ("rework", "phase", "in-progress"),
            ("rework", "task", "in-progress"),
            ("escalated", "phase", "blocked"),
            ("escalated", "task", "blocked"),
        ];
        for (outcome, kind, want) in statuses {
            let got = js.call("statusFor", vec![json!(outcome), json!(kind)])?;
            check_eq!(got, json!(want), "statusFor({outcome}, {kind})");
        }
        let err = js.try_call("statusFor", vec![json!("PASS"), json!("phase")])?;
        check!(
            err.as_ref()
                .is_err_and(|e| e.message.contains("unknown outcome")),
            "a retired verdict word throws: {err:?}"
        );
        let err = js.try_call("statusFor", vec![json!("reviewed"), json!("roadmap")])?;
        check!(
            err.as_ref()
                .is_err_and(|e| e.message.contains("unknown item kind")),
            "an unknown item kind throws: {err:?}"
        );
        for (outcome, want) in [("reviewed", true), ("rework", false), ("escalated", false)] {
            check_eq!(
                js.call("writesCompletion", vec![json!(outcome)])?,
                json!(want),
                "writesCompletion({outcome})"
            );
        }
        let err = js.try_call("writesCompletion", vec![json!("BLOCKED")])?;
        check!(
            err.as_ref()
                .is_err_and(|e| e.message.contains("unknown outcome")),
            "{err:?}"
        );
        Ok(())
    });
}

#[test]
fn gate_policy_table() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let policy = js.get("GATE_POLICY")?;
        let keys: Vec<&String> = policy
            .as_object()
            .map(|o| o.keys().collect())
            .unwrap_or_default();
        check_eq!(keys, vec!["code", "plan"], "exactly two gate modes");
        check_eq!(
            policy["code"],
            js.get("STATUS_MAPPING")?,
            "the code gate is the status mapping, not a fork"
        );
        let gate = |js: &mut Js, mode: &str, outcome: &str| {
            js.call("gateFor", vec![json!(mode), json!(outcome)])
        };
        let reviewed = gate(&mut js, "code", "reviewed")?;
        check_eq!(
            reviewed["status"],
            json!("reviewed"),
            "code reviewed status"
        );
        check_eq!(
            reviewed["writesCompletion"],
            json!(true),
            "code reviewed writes completion"
        );
        for outcome in ["reviewed", "rework", "escalated"] {
            let row = gate(&mut js, "code", outcome)?;
            check_eq!(
                row.get("clearsPlanReviewTag"),
                None,
                "a code row says nothing about a tag ({outcome})"
            );
        }
        check_eq!(
            gate(&mut js, "code", "escalated")?["reasonPrefix"],
            json!("[code]"),
            "code escalation prefix"
        );
        check_eq!(
            gate(&mut js, "plan", "escalated")?["reasonPrefix"],
            json!("[plan]"),
            "plan escalation prefix"
        );
        for outcome in ["reviewed", "rework", "escalated"] {
            let row = gate(&mut js, "plan", outcome)?;
            check_eq!(
                row.get("clearsPlanReviewTag"),
                None,
                "a plan row says nothing about a tag ({outcome})"
            );
            check_eq!(
                row.get("status"),
                Some(&json!(null)),
                "a plan row declares a literal null status ({outcome})"
            );
            check_eq!(
                row["writesCompletion"],
                json!(false),
                "a plan review never writes completion ({outcome})"
            );
        }
        for (mode, outcome, needle) in [
            ("bogus", "reviewed", "unknown gate mode"),
            ("plan", "bogus", "unknown outcome"),
            ("code", "PASS", "unknown outcome"),
        ] {
            let r = js.try_call("gateFor", vec![json!(mode), json!(outcome)])?;
            check!(
                r.as_ref().is_err_and(|e| e.message.contains(needle)),
                "gateFor({mode}, {outcome}): {r:?}"
            );
        }
        Ok(())
    });
}

fn deferred_ac_agent(findings: Value) -> Agent {
    let table = json!([demonstrated("Feature X ships fully configurable")]);
    Agent::scripted(move |call| {
        if call.label == "find:code:ac" {
            Reply::Value(json!({ "ac": table, "findings": findings }))
        } else if call.label.starts_with("find:") {
            Reply::Value(json!({ "findings": [] }))
        } else if call.label.starts_with("refute:") {
            bundle_reply(&json!({}), call)
        } else {
            Reply::Throw(format!("unexpected agent label: {}", call.label))
        }
    })
}

fn deferred_ac_outcome(js: &mut Js, findings: Value) -> Result<(Value, Value), Failure> {
    let out = js.code_review(
        &deferred_ac_agent(findings),
        json!({ "target": "task widget/deferred-ac" }),
    )?;
    check_eq!(
        out["acTable"][0]["verdict"],
        json!("demonstrated"),
        "the planted table has no failed criterion"
    );
    let outcome = classify(js, json!({ "codeReviews": [out["survivors"]] }))?;
    Ok((out, outcome))
}

#[test]
fn confirmed_ac_defect_forces_rework_beside_demonstrated_criteria() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let (out, outcome) = deferred_ac_outcome(
            &mut js,
            json!([defect("not-configurable", json!({ "concern": "ac" }))]),
        )?;
        check!(
            crate::support::ids(&out, "survivors").contains(&"not-configurable".to_owned()),
            "the ac reviewer's defect is confirmed"
        );
        check_eq!(
            outcome,
            json!("rework"),
            "which forces rework whatever the table says"
        );

        // Negative control: the same table and no findings-array entry.
        let (out, outcome) = deferred_ac_outcome(&mut js, json!([]))?;
        check_eq!(out["survivors"], json!([]), "the control has no survivors");
        check_eq!(
            outcome,
            json!("reviewed"),
            "the control classifies reviewed"
        );
        Ok(())
    });
}

#[test]
fn classify_outcome_completeness_cases() {
    run_real(|lib| -> Outcome {
        let mut js = Js::open(lib)?;
        let complete = json!({ "complete": true, "selected": ["ac", "correctness"], "ran": ["ac", "correctness"], "failed": [], "acDimensionRan": true });
        let with = |base: &Value, patch: Value| {
            let mut v = base.clone();
            if let (Some(o), Some(p)) = (v.as_object_mut(), patch.as_object()) {
                for (k, x) in p {
                    o.insert(k.clone(), x.clone());
                }
            }
            v
        };
        let ac = json!([demonstrated("AC1: works")]);
        let old = json!([{ "criterion": "AC1: works", "status": "PASS", "evidence": "test" }]);
        let twice = json!([demonstrated("AC1: works"), demonstrated("AC1: works")]);
        let blank = json!([demonstrated(" ")]);
        let criteria = json!(["AC1: works"]);
        let escalated = [
            json!({ "codeReviews": [[]], "evidence": {
                "coverage": with(&complete, json!({ "complete": false, "failed": ["ac"], "acDimensionRan": false })), "acTable": null } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": null } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": [] } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": old } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": twice } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": blank } }),
            json!({ "codeReviews": [[]], "evidence": { "coverage": with(&complete, json!({ "complete": false, "failed": ["correctness"] })), "acTable": ac } }),
            json!({ "codeReviews": [[graded("defect", "could-not-run")]],
                    "evidence": { "criteria": criteria, "coverage": complete, "acTable": ac } }),
        ];
        for (i, input) in escalated.into_iter().enumerate() {
            check_eq!(
                classify(&mut js, input)?,
                json!("escalated"),
                "incomplete evidence case {i} escalates"
            );
        }
        let reviewed = [
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": ac,
                    "survivors": [graded("observation", "observation")] } }),
            json!({ "codeReviews": [[graded("violation", "could-not-run")]],
                    "evidence": { "criteria": criteria, "coverage": complete, "acTable": ac } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria,
                    "coverage": { "complete": false, "last": complete }, "acTable": ac } }),
        ];
        for (i, input) in reviewed.into_iter().enumerate() {
            check_eq!(
                classify(&mut js, input)?,
                json!("reviewed"),
                "complete evidence case {i} is reviewed"
            );
        }
        Ok(())
    });
}

/// The count sends a confirmed finding to a person, and nothing else.
#[test]
fn classify_outcome_counts_fix_rounds() {
    run_real(|lib| -> Outcome {
        let mut js = Js::open(lib)?;
        let unchanged = merge(&[
            graded("defect", "confirmed"),
            json!({ "unchanged": true, "recheck": { "comments": [], "checked": true } }),
        ]);
        let missing = json!({ "coverage": { "complete": false, "acDimensionRan": false } });
        for (what, finding, evidence, want) in [
            (
                "a confirmed finding",
                graded("defect", "confirmed"),
                Host::undefined(),
                ["rework", "rework", "escalated"],
            ),
            (
                "an unchanged one",
                unchanged,
                Host::undefined(),
                ["escalated"; 3],
            ),
            (
                "one let through",
                graded("defect", "let-through"),
                Host::undefined(),
                ["reviewed"; 3],
            ),
            (
                "an unchecked claim",
                graded("defect", "could-not-run"),
                Host::undefined(),
                ["escalated"; 3],
            ),
            (
                "incomplete evidence",
                graded("defect", "let-through"),
                missing,
                ["escalated"; 3],
            ),
        ] {
            for (rounds, want) in [0, 3, 4].into_iter().zip(want) {
                let input = json!({ "codeReviews": [[finding]], "evidence": evidence, "fixRounds": rounds });
                check_eq!(
                    classify(&mut js, input)?,
                    json!(want),
                    "{what}, {rounds} fix rounds"
                );
            }
        }
        Ok(())
    });
}

// --- Re-review after triage: the decision and a follow-up's evidence ---------------

const PRIOR_HEAD: &str = "1111111111111111111111111111111111111111";
const NEW_HEAD: &str = "2222222222222222222222222222222222222222";

#[test]
fn re_review_decision_table() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        check_eq!(
            js.get("RE_REVIEW")?,
            json!(["none", "follow-up", "full"]),
            "the re-review vocabulary"
        );
        let prior = |verdict: Value, head: Value, review: Value| json!({ "review": review, "verdict": verdict, "head": head });
        let id = json!("2026-11-11-0900-abcd");
        let cases = [
            (
                prior(json!("approve"), json!(PRIOR_HEAD), id.clone()),
                json!(PRIOR_HEAD),
                "none",
                "an approve at the current head stands: triage made no source commit",
            ),
            (
                prior(json!("approve"), json!(PRIOR_HEAD), id.clone()),
                json!(NEW_HEAD),
                "follow-up",
                "an approve followed by a source commit is a follow-up",
            ),
            (
                prior(json!("request-changes"), json!(PRIOR_HEAD), id.clone()),
                json!(NEW_HEAD),
                "full",
                "a request-changes review is followed by a full review",
            ),
            (
                prior(json!("request-changes"), json!(PRIOR_HEAD), id.clone()),
                json!(PRIOR_HEAD),
                "full",
                "request-changes with an unmoved head is still a full review",
            ),
            (
                prior(json!("comment"), json!(PRIOR_HEAD), id.clone()),
                json!(PRIOR_HEAD),
                "full",
                "a comment verdict approved nothing",
            ),
            (
                prior(Host::undefined(), json!(PRIOR_HEAD), id.clone()),
                json!(NEW_HEAD),
                "full",
                "a missing verdict",
            ),
            (
                Host::undefined(),
                json!(NEW_HEAD),
                "full",
                "no prior review at all",
            ),
            (json!(null), json!(NEW_HEAD), "full", "a null prior"),
            (
                json!("2026-11-11-0900-abcd"),
                json!(NEW_HEAD),
                "full",
                "a prior that is not an object",
            ),
            (
                prior(json!("approve"), json!(PRIOR_HEAD), Host::undefined()),
                json!(NEW_HEAD),
                "full",
                "an approve with no review id cannot be followed",
            ),
            (
                prior(json!("approve"), json!(PRIOR_HEAD), json!("")),
                json!(NEW_HEAD),
                "full",
                "an empty review id cannot be followed",
            ),
            (
                prior(json!("approve"), json!("abc123"), id.clone()),
                json!(NEW_HEAD),
                "full",
                "a short prior head",
            ),
            (
                prior(json!("approve"), Host::undefined(), id.clone()),
                json!(NEW_HEAD),
                "full",
                "a missing prior head",
            ),
            (
                prior(json!("approve"), json!(PRIOR_HEAD), id.clone()),
                json!("HEAD"),
                "full",
                "a current head that is not a full commit id",
            ),
            (
                prior(json!("approve"), Host::undefined(), id.clone()),
                Host::undefined(),
                "full",
                "two missing heads are not an unmoved head",
            ),
        ];
        for (prior, head, want, why) in cases {
            check_eq!(
                js.call("reReviewDecision", vec![prior, head])?,
                json!(want),
                "{why}"
            );
        }

        // After a request for changes, the review's own gating comments decide.
        let graded = merge(&[
            defect("bug", json!({})),
            json!({ "disposition": "confirmed", "verdict": "confirmed", "found": "1" }),
        ]);
        let body = js.call("formatCommentBody", vec![graded])?;
        let gate = json!({ "id": "review-gate", "kind": "gate", "concern": "ac",
                           "disposition": "gate", "what_fails": "it escalated" });
        let gate = js.call("formatCommentBody", vec![gate])?;
        let own = "rdm:review/2026-11-11-0900-abcd#c1";
        let entry = |link: &str, body: &Value| json!({ "comment": link, "body": body });
        let bug = entry(own, &body);
        let elsewhere = "rdm:review/2026-11-10-0900-abcd#c1";
        let changes = |gating: Value| {
            merge(&[
                prior(json!("request-changes"), json!(PRIOR_HEAD), id.clone()),
                json!({ "gating": gating }),
            ])
        };
        for (gating, want, why) in [
            (json!([bug]), "follow-up", "one that can be checked again"),
            (
                json!([entry(elsewhere, &gate), bug]),
                "follow-up",
                "another review's gate comment is not this one's",
            ),
            (json!([]), "full", "none"),
            (
                json!([entry(elsewhere, &body)]),
                "full",
                "only another review's",
            ),
            (
                json!([bug, entry(own, &gate)]),
                "full",
                "a review that escalated",
            ),
            (
                json!([bug, entry(own, &json!("Fix this."))]),
                "full",
                "a person's",
            ),
            (
                json!([bug, entry(own, &json!(null))]),
                "full",
                "one without its body",
            ),
            (
                json!([bug, { "body": body }]),
                "full",
                "one without its link",
            ),
            (json!([bug, null]), "full", "an entry that is nothing"),
            (json!({ "0": bug }), "full", "no list"),
            (json!("x"), "full", "no list at all"),
        ] {
            check_eq!(
                js.call(
                    "reReviewDecision",
                    vec![changes(gating.clone()), json!(NEW_HEAD)]
                )?,
                json!(want),
                "gating: {why}"
            );
            check_eq!(
                js.call("reReviewDecision", vec![changes(gating), json!(PRIOR_HEAD)])?,
                json!("full"),
                "gating, at an unmoved head: {why}"
            );
        }

        // A review of another plan answers another question.
        for (before, now, same) in [
            (json!("rdm:plan/a"), json!("plan/a"), true),
            (json!("plan/a"), json!("plan/b"), false),
            (json!("plan/a"), json!(null), true),
            (json!(null), json!("plan/b"), true),
            (json!(7), json!("plan/b"), true),
        ] {
            let approve = prior(json!("approve"), json!(PRIOR_HEAD), id.clone());
            for (prior, head, want) in [
                (approve.clone(), PRIOR_HEAD, "none"),
                (approve, NEW_HEAD, "follow-up"),
                (changes(json!([bug])), NEW_HEAD, "follow-up"),
            ] {
                let prior = merge(&[prior, json!({ "implements": before })]);
                check_eq!(
                    js.call("reReviewDecision", vec![prior, json!(head), now.clone()])?,
                    json!(if same { want } else { "full" }),
                    "from {before} to {now}, {want}"
                );
            }
        }
        Ok(())
    });
}

#[test]
fn follow_up_evidence_needs_no_ac_table() {
    run_real(|lib| -> Outcome {
        let mut js = Js::open(lib)?;
        let coverage = |patch: Value| {
            let mut v = json!({ "complete": true, "selected": ["follow-up"], "ran": ["follow-up"], "failed": [],
                                "acDimensionRan": null, "acTableAbsent": false, "followUp": true });
            if let (Some(o), Some(p)) = (v.as_object_mut(), patch.as_object()) {
                for (k, x) in p {
                    o.insert(k.clone(), x.clone());
                }
            }
            v
        };
        let complete =
            |js: &mut Js, evidence: Value| js.call("reviewEvidenceComplete", vec![evidence]);
        check_eq!(
            complete(
                &mut js,
                json!({ "coverage": coverage(json!({})), "acTable": null, "survivors": [] })
            )?,
            json!(true),
            "a follow-up whose reviewer ran is complete without an AC table"
        );
        check_eq!(
            classify(
                &mut js,
                json!({ "codeReviews": [[]],
                        "evidence": { "coverage": coverage(json!({})), "acTable": null, "survivors": [] } })
            )?,
            json!("reviewed"),
            "and a clean one classifies reviewed"
        );
        let incomplete = [
            (
                json!({ "coverage": coverage(json!({ "complete": false, "ran": [], "failed": ["follow-up"] })),
                        "acTable": null, "survivors": [] }),
                "a follow-up whose reviewer failed",
            ),
            (
                json!({ "coverage": coverage(json!({})), "acTable": null,
                        "survivors": [merge(&[graded("structural", "could-not-run"), json!({ "found": "no reply" })])] }),
                "a follow-up with a structural claim nobody checked",
            ),
            (
                json!({ "coverage": coverage(json!({ "followUp": Host::undefined() })),
                        "acTable": null, "survivors": [] }),
                "a round that is not a follow-up still needs its AC table",
            ),
        ];
        for (evidence, why) in incomplete {
            check_eq!(
                complete(&mut js, evidence.clone())?,
                json!(false),
                "{why} is incomplete"
            );
            check_eq!(
                classify(
                    &mut js,
                    json!({ "codeReviews": [evidence["survivors"]], "evidence": evidence })
                )?,
                json!("escalated"),
                "{why} escalates"
            );
        }
        Ok(())
    });
}
