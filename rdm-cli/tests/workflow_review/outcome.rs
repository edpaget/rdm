//! Outcome classification, the outcome→status mapping, the AC-table channel
//! and the mode-dispatched gate policy.

use rdm_devtools::workflow::Host;
use serde_json::{Value, json};

use crate::support::{Agent, Failure, Js, Outcome, Reply, bundle_reply, defect, merge, run_real};

fn classify(js: &mut Js, input: Value) -> Result<Value, Failure> {
    js.call("classifyOutcome", vec![input])
}

/// A blocking plan finding.
fn blocker() -> Value {
    json!([{ "id": "x", "severity": "blocking", "confidence": 90, "what_fails": "boom" }])
}

/// A code finding that ended as `disposition`.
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
        let b = blocker();
        let gates = json!([graded("defect", "confirmed")]);
        let cases = [
            (
                json!({ "planFindings": b }),
                "escalated",
                "a blocking plan finding escalates",
            ),
            (
                json!({ "planFindings": [], "codeReviews": [gates, gates] }),
                "rework",
                "a finding that gates on the last round is rework",
            ),
            (
                json!({ "planFindings": [], "codeReviews": [[]] }),
                "reviewed",
                "a clean review is reviewed",
            ),
            (
                json!({ "planFindings": [], "codeFindings": gates, "maxRework": 0 }),
                "rework",
                "budget 0 with a first pass that gates is rework",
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
fn ac_table_gap_rules() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let row = |status: &str| json!([{ "criterion": "x", "status": status, "evidence": "y" }]);
        let cases = [
            (json!(null), false, "a null table is not a gap"),
            (
                json!({ "$undefined": true }),
                false,
                "an undefined table is not a gap",
            ),
            (json!([]), false, "an empty table is not a gap"),
            (row("PASS"), false, "an all-PASS table is not a gap"),
            (row("FAIL"), true, "a FAIL row is a gap"),
            (row("PARTIAL"), true, "a PARTIAL row is a gap"),
        ];
        for (table, want, why) in cases {
            check_eq!(js.call("acTableHasGap", vec![table])?, json!(want), "{why}");
        }
        Ok(())
    });
}

#[test]
fn ac_table_channel_forces_rework() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let table = |status: &str| json!([{ "criterion": "x", "status": status, "evidence": "e" }]);
        let cases = [
            (
                json!({ "tier": "medium", "codeReviews": [[]], "acTable": table("FAIL") }),
                "rework",
                "FAIL forces rework with zero findings",
            ),
            (
                json!({ "tier": "medium", "codeReviews": [[]], "acTable": table("PARTIAL") }),
                "rework",
                "PARTIAL forces rework",
            ),
            (
                json!({ "tier": "medium", "codeReviews": [[]], "acTable": table("PASS") }),
                "reviewed",
                "all-PASS does not force rework",
            ),
            (
                json!({ "tier": "medium", "codeReviews": [[]], "acTable": null }),
                "reviewed",
                "a null table does not force rework",
            ),
            (
                json!({ "tier": "medium", "planFindings": blocker(), "acTable": table("FAIL") }),
                "escalated",
                "a blocking plan finding wins over the AC gate",
            ),
        ];
        for (input, want, why) in cases {
            check_eq!(classify(&mut js, input)?, json!(want), "{why}");
        }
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
    let table = json!([{ "criterion": "Feature X ships fully configurable", "status": "PASS", "evidence": "src/x.rs:12, test_x" }]);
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
    let gap = js.call("acTableHasGap", vec![out["acTable"].clone()])?;
    check_eq!(gap, json!(false), "the planted AC table is all-PASS");
    let outcome = classify(
        js,
        json!({ "acTable": out["acTable"], "codeReviews": [out["survivors"]] }),
    )?;
    Ok((out, outcome))
}

#[test]
fn confirmed_ac_defect_forces_rework_with_all_pass_table() {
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
            "which forces rework through an all-PASS table"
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
        let ac = json!([{ "criterion": "AC1: works", "status": "PASS", "evidence": "test" }]);
        let criteria = json!(["AC1: works"]);
        let escalated = [
            json!({ "planFindings": [], "codeReviews": [[]], "evidence": {
                "coverage": with(&complete, json!({ "complete": false, "failed": ["ac"], "acDimensionRan": false })), "acTable": null } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": null } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": [] } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": [{ "status": "INVALID" }] } }),
            json!({ "codeReviews": [[]], "evidence": { "coverage": with(&complete, json!({ "complete": false, "failed": ["correctness"] })), "acTable": ac } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": ac, "budget": { "passedThroughBudget": 1 } } }),
            json!({ "codeReviews": [[]], "evidence": { "criteria": criteria, "coverage": complete, "acTable": ac,
                    "survivors": [{ "severity": "concern", "refuterError": true }] } }),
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
                json!({ "coverage": coverage(json!({})), "budget": {}, "acTable": null, "survivors": [] })
            )?,
            json!(true),
            "a follow-up whose reviewer ran is complete without an AC table"
        );
        check_eq!(
            classify(
                &mut js,
                json!({ "codeReviews": [[]], "acTable": null,
                        "evidence": { "coverage": coverage(json!({})), "budget": {}, "acTable": null, "survivors": [] } })
            )?,
            json!("reviewed"),
            "and a clean one classifies reviewed"
        );
        let incomplete = [
            (
                json!({ "coverage": coverage(json!({ "complete": false, "ran": [], "failed": ["follow-up"] })),
                        "budget": {}, "acTable": null, "survivors": [] }),
                "a follow-up whose reviewer failed",
            ),
            (
                json!({ "coverage": coverage(json!({})), "budget": { "passedThroughBudget": 1 },
                        "acTable": null, "survivors": [] }),
                "a follow-up with a finding passed through for budget",
            ),
            (
                json!({ "coverage": coverage(json!({})), "budget": { "refuterErrors": 1 },
                        "acTable": null, "survivors": [] }),
                "a follow-up with a refuter error",
            ),
            (
                json!({ "coverage": coverage(json!({})), "budget": {}, "acTable": null,
                        "survivors": [{ "severity": "blocking", "refuterError": true }] }),
                "a follow-up survivor whose refuter crashed",
            ),
            (
                json!({ "coverage": coverage(json!({})), "budget": {}, "acTable": null,
                        "survivors": [merge(&[graded("structural", "could-not-run"), json!({ "found": "no reply" })])] }),
                "a follow-up with a structural claim nobody checked",
            ),
            (
                json!({ "coverage": coverage(json!({ "followUp": Host::undefined() })), "budget": {},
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
                    json!({ "codeReviews": [evidence["survivors"]], "acTable": null, "evidence": evidence })
                )?,
                json!("escalated"),
                "{why} escalates"
            );
        }
        Ok(())
    });
}

/// A plan finding that repeats a settled comment keeps its severity and gates
/// nothing, at any tier, and is ranked and summarized as one that does not.
#[test]
fn a_repeat_of_a_settled_comment_denies_a_finding_its_gating_power() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let finding = |id: &str, severity: &str, repeats: &Value| {
            let mut f = json!({ "id": id, "severity": severity, "concern": "correctness",
                                "confidence": 90, "what_fails": format!("{id} fails") });
            if !repeats.is_null() {
                f["repeats"] = repeats.clone();
            }
            f
        };
        let link = json!("rdm:review/2026-01-01-1200-ab12#c3");
        for (repeats, downgraded) in [(link.clone(), true), (Value::Null, false)] {
            for (tier, severity, unfixed) in [
                ("small", "blocking", "escalated"),
                ("medium", "blocking", "escalated"),
                ("large", "blocking", "escalated"),
                ("large", "concern", "escalated"),
                ("medium", "concern", "reviewed"),
            ] {
                let f = finding("s", severity, &repeats);
                check_eq!(
                    classify(&mut js, json!({ "tier": tier, "planFindings": [f] }))?,
                    json!(if downgraded { "reviewed" } else { unfixed }),
                    "{tier}, {severity}, {repeats}"
                );
            }
        }
        let again = finding("again", "blocking", &link);
        let gates = finding("gates", "blocking", &Value::Null);
        check_eq!(
            classify(&mut js, json!({ "planFindings": [again, gates] }))?,
            json!("escalated"),
            "a repeat does not hide a finding that gates"
        );
        let minor = finding("minor", "suggestion", &Value::Null);
        let ranked = js.call("rankFindings", vec![json!([again, minor, gates])])?;
        check_eq!(
            [&ranked[0]["id"], &ranked[1]["id"], &ranked[2]["id"]],
            [&json!("gates"), &json!("minor"), &json!("again")],
            "the ranking"
        );
        let summary = js.call("summarizeFindings", vec![json!([again])])?;
        check!(
            summary
                .as_str()
                .is_some_and(|s| s.contains("[blocking, non-gating] again fails")),
            "a downgraded top finding says so: {summary}"
        );
        Ok(())
    });
}

/// A plan finding that cites a premise keeps its severity and gates nothing, at
/// any tier; a citation with no anchor changes nothing.
#[test]
fn a_premise_citation_denies_a_finding_its_gating_power() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let cited = json!({ "document": "docs/guidance/trust.md", "anchor": "TRUST-1" });
        let finding = |id: &str, severity: &str, concern: &str, premise: &Value| {
            let mut f = json!({ "id": id, "severity": severity, "concern": concern,
                                "confidence": 90, "what_fails": format!("{id} fails") });
            if !premise.is_null() {
                f["premise"] = premise.clone();
            }
            f
        };
        for (premise, downgraded) in [
            (cited.clone(), true),
            (Value::Null, false),
            (json!({ "document": "docs/guidance/trust.md" }), false),
            (
                json!({ "document": "docs/guidance/trust.md", "anchor": " " }),
                false,
            ),
            (json!({ "anchor": "TRUST-1" }), false),
            (json!("docs/guidance/trust.md#TRUST-1"), false),
        ] {
            let of = |gates: &str| if downgraded { "reviewed" } else { gates }.to_owned();
            for (tier, severity, unfixed) in [
                ("medium", "blocking", "escalated"),
                ("large", "blocking", "escalated"),
                ("large", "concern", "escalated"),
                ("medium", "concern", "reviewed"),
            ] {
                let f = finding("s", severity, "security", &premise);
                check_eq!(
                    classify(&mut js, json!({ "tier": tier, "planFindings": [f] }))?,
                    json!(of(unfixed)),
                    "{tier}, {severity}, {premise}"
                );
            }
            for (concern, unfixed) in [
                ("architectural-fit", "escalated"),
                ("code-change", "rework"),
            ] {
                check_eq!(
                    js.call(
                        "classifyPlanOutcome",
                        vec![json!([finding("s", "blocking", concern, &premise)])]
                    )?,
                    json!(of(unfixed)),
                    "{concern}, {premise}"
                );
            }
        }

        // Beside a finding that gates, the cited one neither hides it nor
        // turns its rework into an escalation.
        let fit = finding("fit", "blocking", "architectural-fit", &cited);
        let gates = finding("gates", "blocking", "code-change", &Value::Null);
        check_eq!(
            js.call("classifyPlanOutcome", vec![json!([fit, gates])])?,
            json!("rework"),
            "only the uncited blocker decides"
        );
        // Ranked last, whatever its severity, so the summary names what gates.
        let minor = finding("minor", "suggestion", "code-change", &Value::Null);
        let ranked = js.call("rankFindings", vec![json!([fit, minor, gates])])?;
        check_eq!(
            [&ranked[0]["id"], &ranked[1]["id"], &ranked[2]["id"]],
            [&json!("gates"), &json!("minor"), &json!("fit")],
            "the ranking"
        );
        let summary = js.call("summarizeFindings", vec![json!([fit])])?;
        check!(
            summary
                .as_str()
                .is_some_and(|s| s.contains("[blocking, non-gating] fit fails")),
            "a downgraded top finding says so: {summary}"
        );
        Ok(())
    });
}
