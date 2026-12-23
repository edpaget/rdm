//! The find → refute → filter pipeline, in both review modes.

use rdm_devtools::workflow::JsError;
use serde_json::{Value, json};

use crate::support::{
    Agent, Failure, Js, Label, Lib, Outcome, Reply, find, ids, load, parse_label, plant, run_real,
    split,
};

const CTX_TARGET: &str = "phase widget/phase-1-foo";

fn ctx() -> serde_json::Value {
    json!({ "target": CTX_TARGET })
}

/// The FINDING schema inside a finder's schema, once per form of `findings` the
/// schema accepts: the array itself, then the array nested one level deeper.
fn finding_schemas(schema: &Value) -> [Value; 2] {
    let forms = &schema["properties"]["findings"]["anyOf"];
    [
        forms[0]["items"].clone(),
        forms[1]["properties"]["findings"]["items"].clone(),
    ]
}

fn code_findings() -> serde_json::Value {
    plant(&[(
        "correctness",
        json!([
            { "id": "real-bug", "concern": "correctness", "severity": "blocking", "confidence": 90, "what_fails": "off-by-one" },
            { "id": "false-alarm", "concern": "correctness", "severity": "concern", "confidence": 85, "what_fails": "looks wrong but is fine" },
            { "id": "low-conf", "concern": "correctness", "severity": "suggestion", "confidence": 50, "what_fails": "possible nit" }
        ]),
    )])
}

fn code_verdicts() -> serde_json::Value {
    plant(&[
        ("real-bug", json!({ "refuted": false, "confidence": 95 })),
        ("false-alarm", json!({ "refuted": true, "confidence": 88 })),
        ("low-conf", json!({ "refuted": false, "confidence": 40 })),
    ])
}

/// Only the real, un-refuted, high-confidence finding survives; one finder
/// per code dimension; a distinct fresh refuter per gating finding whose
/// prompt is not a finder's; the target reaches every prompt; the `ac`
/// finder returning no `ac` array leaves no AC table.
fn code_mode_drops_refuted_and_low_confidence(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let dims = js.call("resolveReviewers", vec![json!("code")])?;
    let dim_count = dims.as_array().map_or(0, Vec::len);
    let agent = Agent::planted(code_findings(), code_verdicts());
    let out = js.review_ok("code", &agent, ctx())?;

    check_eq!(
        ids(&out, "survivors"),
        vec!["real-bug"],
        "only the real finding survives"
    );
    check_eq!(
        out["acTable"],
        json!(null),
        "no AC table without an `ac` array"
    );
    let finders = agent.calls_with("find:");
    let refuters = agent.calls_with("refute:");
    check!(dim_count > 1, "code mode has several dimensions: {dims}");
    check_eq!(finders.len(), dim_count, "one finder per code dimension");
    let distinct: std::collections::BTreeSet<_> = finders.iter().map(|c| c.label.clone()).collect();
    check_eq!(
        distinct.len(),
        dim_count,
        "finder labels are distinct per dimension"
    );
    check_eq!(
        refuters.len(),
        2,
        "a fresh refuter per GATING finding (the suggestion is passed through)"
    );
    let refute_labels: std::collections::BTreeSet<_> =
        refuters.iter().map(|c| c.label.clone()).collect();
    check_eq!(
        refute_labels.len(),
        refuters.len(),
        "refuter labels are unique per finding"
    );
    check!(
        refuters
            .iter()
            .all(|r| finders.iter().all(|f| f.prompt != r.prompt)),
        "refuter prompts differ from finder prompts"
    );
    check!(
        finders
            .iter()
            .chain(refuters.iter())
            .all(|c| c.prompt.contains(CTX_TARGET)),
        "context.target is threaded into every finder and refuter prompt"
    );
    let survivor = find(&out, "survivors", "real-bug")
        .cloned()
        .unwrap_or_default();
    check_eq!(
        survivor["severity"],
        json!("blocking"),
        "survivor keeps its severity"
    );
    check_eq!(
        survivor["confidence"],
        json!(90),
        "survivor keeps the finder's confidence"
    );
    Ok(())
}

#[test]
fn code_mode_drops_refuted_and_low_confidence_findings() {
    run_real(code_mode_drops_refuted_and_low_confidence);
}

fn survival_rule(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    check_eq!(
        js.get("CONFIDENCE_FLOOR")?,
        json!(70),
        "the confidence floor is 70"
    );
    let cases = [
        (
            json!({ "confidence": 70 }),
            json!({ "refuted": false }),
            true,
            "exactly at the floor survives",
        ),
        (
            json!({ "confidence": 69 }),
            json!({ "refuted": false }),
            false,
            "below the floor is dropped",
        ),
        (
            json!({ "confidence": 100 }),
            json!({ "refuted": true }),
            false,
            "refuted is dropped regardless of confidence",
        ),
        (
            json!({ "confidence": 69 }),
            json!(null),
            false,
            "the floor applies to an ungraded finding",
        ),
        (
            json!({ "confidence": 70 }),
            json!(null),
            true,
            "an ungraded finding at the floor survives",
        ),
    ];
    for (finding, verdict, want, why) in cases {
        let got = js.call("survives", vec![finding, verdict])?;
        check_eq!(got, json!(want), "{why}");
    }
    Ok(())
}

#[test]
fn survival_rule_boundaries() {
    run_real(survival_rule);
}

#[test]
fn rank_total_order() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let ranked = js.call(
            "rankFindings",
            vec![json!([
                { "id": "b", "severity": "concern", "confidence": 80 },
                { "id": "a", "severity": "concern", "confidence": 80 },
                { "id": "c", "severity": "blocking", "confidence": 10 },
                { "id": "d", "severity": "suggestion", "confidence": 99 },
                { "id": "e", "severity": "concern", "confidence": 90 }
            ])],
        )?;
        check_eq!(
            ids(&json!({ "r": ranked }), "r"),
            vec!["c", "e", "a", "b", "d"],
            "blocking first; concerns by confidence desc then id; suggestion last"
        );
        Ok(())
    });
}

fn plan_findings() -> serde_json::Value {
    plant(&[
        ("scope", json!([])),
        (
            "specification",
            json!([
                { "id": "vague-step", "concern": "specification", "severity": "blocking", "confidence": 88, "what_fails": "step 3 is ambiguous" },
                { "id": "nonissue", "concern": "specification", "severity": "concern", "confidence": 80, "what_fails": "reads odd but is fine" },
                { "id": "weak-plan", "concern": "specification", "severity": "suggestion", "confidence": 50, "what_fails": "minor plan nit" }
            ]),
        ),
        ("acceptance-criteria", json!([])),
        ("intent-alignment", json!([])),
        ("code-change", json!([])),
        ("confirmation", json!([])),
        ("architectural-fit", json!([])),
    ])
}

fn plan_verdicts() -> serde_json::Value {
    plant(&[
        ("vague-step", json!({ "refuted": false, "confidence": 90 })),
        ("nonissue", json!({ "refuted": true, "confidence": 85 })),
        ("weak-plan", json!({ "refuted": false, "confidence": 40 })),
    ])
}

#[test]
fn plan_mode_battery() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::planted(plan_findings(), plan_verdicts());
        let out = js.review_ok("plan", &agent, ctx())?;
        check_eq!(
            ids(&out, "survivors"),
            vec!["vague-step"],
            "plan: only the real finding survives"
        );
        check_eq!(
            out["acTable"],
            json!(null),
            "plan mode never resolves an AC table"
        );
        let finders: Vec<String> = agent
            .calls_with("find:")
            .into_iter()
            .map(|c| c.label)
            .collect();
        check_eq!(
            finders,
            vec![
                "find:plan:scope",
                "find:plan:specification",
                "find:plan:acceptance-criteria",
                "find:plan:intent-alignment",
                "find:plan:code-change",
                "find:plan:confirmation",
                "find:plan:architectural-fit"
            ],
            "with no target kind stated, one finder per plan dimension, in dimension order"
        );
        check_eq!(
            agent.calls_with("refute:").len(),
            2,
            "a fresh refuter per GATING plan finding"
        );
        check!(
            agent
                .calls()
                .iter()
                .filter(|c| !c.label.starts_with("consolidate:"))
                .all(|c| c.prompt.contains(CTX_TARGET)),
            "context.target is threaded into every plan finder and refuter prompt"
        );
        Ok(())
    });
}

fn deterministic(lib: &Lib, mode: &str) -> Outcome {
    let (findings, verdicts) = if mode == "code" {
        (code_findings(), code_verdicts())
    } else {
        (plan_findings(), plan_verdicts())
    };
    let mut a = Js::open(lib)?;
    let first = a.review_ok(
        mode,
        &Agent::planted(findings.clone(), verdicts.clone()),
        ctx(),
    )?;
    let mut b = Js::open(lib)?;
    let second = b.review_ok(mode, &Agent::planted(findings, verdicts), ctx())?;
    check_eq!(
        first.to_string(),
        second.to_string(),
        "{mode} review output is byte-identical across runs"
    );
    Ok(())
}

#[test]
fn output_deterministic_code() {
    run_real(|lib| deterministic(lib, "code"));
}

#[test]
fn output_deterministic_plan() {
    run_real(|lib| deterministic(lib, "plan"));
}

#[test]
fn thrown_finder_drops_only_its_dimension() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let base = Agent::planted(code_findings(), code_verdicts());
        let agent = Agent::scripted(move |call| {
            if call.label == "find:code:correctness" {
                return Reply::Throw("boom finder".to_owned());
            }
            base.reply_for(call)
        });
        let out = js.review_ok("code", &agent, ctx())?;
        check_eq!(
            ids(&out, "survivors"),
            Vec::<String>::new(),
            "the thrown dimension's findings are gone, the run still resolves"
        );
        check!(
            out["coverage"]["failed"]
                .as_array()
                .is_some_and(|f| f.contains(&json!("correctness"))),
            "the thrown dimension is recorded as not having run: {}",
            out["coverage"]
        );
        Ok(())
    });
}

#[test]
fn crashed_refuter_keeps_finding() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let base = Agent::planted(
            plant(&[(
                "correctness",
                json!([{ "id": "infra", "concern": "correctness", "severity": "blocking", "confidence": 90, "what_fails": "real bug" }]),
            )]),
            json!({}),
        );
        let agent = Agent::scripted(move |call| {
            if call.label.starts_with("refute:") {
                return Reply::Throw("boom refuter".to_owned());
            }
            base.reply_for(call)
        });
        let out = js.review_ok("code", &agent, ctx())?;
        check_eq!(
            ids(&out, "survivors"),
            vec!["infra"],
            "a refuter crash keeps the finding"
        );
        check_eq!(
            find(&out, "survivors", "infra").map(|f| f["refuterError"].clone()),
            Some(json!(true)),
            "and marks it refuterError"
        );
        Ok(())
    });
}

#[test]
fn unknown_mode_throws() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::planted(json!({}), json!({}));
        let err = match js.review("bogus", &agent, ctx())? {
            Ok(v) => {
                return Err(crate::support::Failure::Check(format!(
                    "bogus mode resolved: {v}"
                )));
            }
            Err(e) => e,
        };
        check!(err.message.contains("unknown review mode: bogus"), "{err}");
        check!(
            agent.calls().is_empty(),
            "no agent is dispatched for an unknown mode"
        );
        Ok(())
    });
}

#[test]
fn review_modes_are_code_and_plan() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for mode in ["code", "plan"] {
            let agent = Agent::planted(json!({}), json!({}));
            let out = js.review(mode, &agent, ctx())?;
            check!(out.is_ok(), "{mode} is a review mode: {out:?}");
        }
        for mode in ["Code", "review", "", "ac"] {
            let agent = Agent::planted(json!({}), json!({}));
            let out = js.review(mode, &agent, ctx())?;
            check!(
                out.as_ref()
                    .is_err_and(|e| e.message.contains("unknown review mode")),
                "{mode:?} is not a review mode: {out:?}"
            );
        }
        Ok(())
    });
}

#[test]
fn finder_schema_accepts_category() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::planted(json!({}), json!({}));
        js.review_ok("code", &agent, ctx())?;
        let calls = agent.calls();
        let schema_of = |label: &str| {
            calls
                .iter()
                .find(|c| c.label == label)
                .map(|c| c.opts["schema"].clone())
                .unwrap_or_default()
        };
        for finding in finding_schemas(&schema_of("find:code:correctness")) {
            check_eq!(
                finding["properties"]["category"]["type"],
                json!("string"),
                "a FINDING may carry a `category` string"
            );
            check_eq!(
                finding["required"],
                json!(["id", "concern", "severity", "confidence", "what_fails"]),
                "`category` is optional: the required set is unchanged"
            );
            check_eq!(
                finding["properties"]["severity"]["enum"],
                json!(["blocking", "concern", "suggestion"]),
                "the severity vocabulary is the three-value contract"
            );
        }
        check_eq!(
            schema_of("find:code:ac")["properties"]["findings"],
            schema_of("find:code:correctness")["properties"]["findings"],
            "the ac reviewer's narrative findings share the FINDING shape"
        );
        let outcome = js.call(
            "classifyPlanOutcome",
            vec![json!([{ "id": "b", "concern": "security", "category": "path-traversal", "severity": "blocking", "confidence": 90 }])],
        )?;
        check_eq!(
            outcome,
            json!("rework"),
            "a `category` slug does not perturb `concern`/`severity` classification"
        );
        Ok(())
    });
}

#[test]
fn ac_finder_dispatched_with_ac_review_schema() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let row = json!({ "criterion": "the CLI must reject empty input", "status": "FAIL", "evidence": "no such check exists" });
        let table = json!([row]);
        let reply = table.clone();
        let agent = Agent::scripted(move |call| {
            if call.label == "find:code:ac" {
                Reply::Value(json!({ "ac": reply }))
            } else if call.label.starts_with("find:") {
                Reply::Value(json!({ "findings": [] }))
            } else {
                Reply::Throw(format!("unexpected agent label: {}", call.label))
            }
        });
        let out = js.review_ok("code", &agent, ctx())?;
        check_eq!(
            out["survivors"],
            json!([]),
            "the AC table is not folded into findings"
        );
        check_eq!(
            out["acTable"],
            table,
            "the FAIL row is resolved intact as the AC table"
        );
        let ac_schema = js.get("AC_REVIEW_SCHEMA")?;
        let findings_schema = js.get("FINDINGS_SCHEMA")?;
        let ac_call = agent.calls_with("find:code:ac");
        check_eq!(ac_call.len(), 1, "the ac finder was dispatched once");
        check_eq!(
            ac_call[0].opts["schema"],
            ac_schema,
            "the ac finder is dispatched with AC_REVIEW_SCHEMA"
        );
        let other = agent.calls_with("find:code:correctness");
        check_eq!(
            other[0].opts["schema"],
            findings_schema,
            "other finders get FINDINGS_SCHEMA"
        );

        let plan = js.review_ok(
            "plan",
            &Agent::planted(plan_findings(), plan_verdicts()),
            ctx(),
        )?;
        check_eq!(
            plan["acTable"],
            json!(null),
            "plan mode never populates an AC table"
        );
        Ok(())
    });
}

#[test]
fn architectural_blocker_ranked_ahead_of_nit() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::planted(
            plant(&[
                ("confirmation", json!([])),
                (
                    "architectural-fit",
                    json!([{ "id": "tier-downgrade", "concern": "architectural-fit", "severity": "blocking", "confidence": 92,
                              "what_fails": "The plan silently downgrades the review tier on failure." }]),
                ),
                (
                    "code-change",
                    json!([{ "id": "impl-nit", "concern": "code-change", "severity": "concern", "confidence": 85,
                              "what_fails": "Off-by-one in the proposed pseudo-code." }]),
                ),
            ]),
            plant(&[
                (
                    "tier-downgrade",
                    json!({ "refuted": false, "confidence": 95 }),
                ),
                ("impl-nit", json!({ "refuted": false, "confidence": 88 })),
            ]),
        );
        let out = js.review_ok("plan", &agent, ctx())?;
        check_eq!(
            ids(&out, "survivors"),
            vec!["tier-downgrade", "impl-nit"],
            "the blocker ranks first"
        );
        check_eq!(
            find(&out, "survivors", "tier-downgrade").map(|f| f["severity"].clone()),
            Some(json!("blocking")),
            "the architectural finding stays blocking"
        );
        check_eq!(
            find(&out, "survivors", "impl-nit").map(|f| f["severity"].clone()),
            Some(json!("concern")),
            "the nit is not promoted"
        );
        Ok(())
    });
}

#[test]
fn confirmation_finding_survives_on_an_implementation_plan() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::planted(
            plant(&[(
                "confirmation",
                json!([{ "id": "unconfirmed", "concern": "confirmation", "severity": "blocking", "confidence": 90,
                          "what_fails": "the second acceptance criterion has no stated means of confirmation" }]),
            )]),
            plant(&[("unconfirmed", json!({ "refuted": false, "confidence": 92 }))]),
        );
        let mut context = ctx();
        context["targetKind"] = json!("implementation-plan");
        let out = js.review_ok("plan", &agent, context)?;
        check!(
            agent.calls_with("find:plan:confirmation").len() == 1,
            "confirmation runs by default on an implementation plan"
        );
        check!(
            agent.calls_with("find:plan:acceptance-criteria").is_empty()
                && agent.calls_with("find:plan:scope").is_empty(),
            "and the item-document reviewers do not"
        );
        check_eq!(
            ids(&out, "survivors"),
            vec!["unconfirmed"],
            "a seeded confirmation finding survives"
        );
        Ok(())
    });
}

fn null_agent() -> Agent {
    Agent::scripted(|_| Reply::Null)
}

#[test]
fn all_null_finders_reject_with_model() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = null_agent();
        let mut c = ctx();
        c["findModel"] = json!("bogus-model");
        c["verifyModel"] = json!("bogus-model");
        let err = match js.review("code", &agent, c)? {
            Ok(v) => {
                return Err(crate::support::Failure::Check(format!(
                    "all-null finders resolved: {v}"
                )));
            }
            Err(e) => e,
        };
        check!(
            err.message.contains("every code dimension finder failed"),
            "{err}"
        );
        check!(
            err.message.contains("[models]"),
            "the model path names the [models] bindings: {err}"
        );
        let calls = agent.calls();
        check!(!calls.is_empty(), "finders were dispatched");
        check!(
            calls
                .iter()
                .all(|c| c.model() == Some(&json!("bogus-model"))),
            "findModel is threaded onto every finder call"
        );

        let clean = Agent::planted(json!({}), json!({}));
        let mut c = ctx();
        c["findModel"] = json!("haiku");
        c["verifyModel"] = json!("opus");
        let out = js.review_ok("code", &clean, c)?;
        check_eq!(
            out["survivors"],
            json!([]),
            "a genuinely clean review with models set still resolves"
        );
        Ok(())
    });
}

#[test]
fn all_null_finders_reject_without_model() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = null_agent();
        let err = match js.review("code", &agent, ctx())? {
            Ok(v) => {
                return Err(crate::support::Failure::Check(format!(
                    "all-null finders resolved: {v}"
                )));
            }
            Err(e) => e,
        };
        check!(
            err.message
                .contains("every code dimension finder failed after one retry each"),
            "{err}"
        );
        check!(
            !err.message.contains("[models]"),
            "no [models] text without a model: {err}"
        );
        check!(
            agent.calls().iter().all(|c| c.model().is_none()),
            "no model key is invented"
        );
        Ok(())
    });
}

/// A premise for the `security` finding `s`, and everything a verdict on it
/// may say.
const TRUST: &str = "docs/guidance/trust.md";

fn security_finding(extra: serde_json::Value) -> serde_json::Value {
    let mut f = json!({ "id": "s", "concern": "security", "severity": "blocking",
                        "confidence": 90, "what_fails": "a local user can read it",
                        "assumed_attacker": "another account on this machine" });
    for (k, v) in extra.as_object().into_iter().flatten() {
        f[k] = v.clone();
    }
    f
}

#[test]
fn a_finding_that_arrives_with_a_citation_gets_no_refuter() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let premise = json!({ "document": TRUST, "anchor": "TRUST-1" });
        let run = |js: &mut Js, extra: serde_json::Value, budget: serde_json::Value| {
            let agent = Agent::planted(
                plant(&[("security", json!([security_finding(extra)]))]),
                plant(&[("s", json!({ "refuted": true, "confidence": 99 }))]),
            );
            let mut context = ctx();
            context["maxRefutations"] = budget;
            let out = js.review_ok("code", &agent, context)?;
            Ok::<_, Failure>((out, agent.refuted_ids()))
        };
        // A budget of 0 would pass a gating finding through for cost; this one
        // consumes none.
        let (out, refuted) = run(&mut js, json!({ "premise": premise }), json!(0))?;
        check!(refuted.is_empty(), "no refuter: {refuted:?}");
        let s = find(&out, "survivors", "s").cloned().unwrap_or_default();
        check_eq!(s["severity"], json!("blocking"), "the reported severity");
        check_eq!(s["premise"], premise, "the citation");
        check_eq!(
            s["assumed_attacker"],
            json!("another account on this machine"),
            "the attacker"
        );
        check_eq!(s["unrefutedReason"], json!("non-gating"), "why ungraded");
        check_eq!(out["budget"]["gating"], json!(0), "it consumes no budget");

        // Still subject to the confidence floor.
        let low = json!({ "premise": premise, "confidence": 60 });
        let (out, _) = run(&mut js, low, json!(5))?;
        check_eq!(out["survivors"], json!([]), "below the floor");

        // A citation with no anchor is none: the finding is graded, and here
        // refuted.
        let (out, refuted) = run(
            &mut js,
            json!({ "premise": { "document": TRUST } }),
            json!(5),
        )?;
        check_eq!(refuted, vec!["s"], "graded like any other");
        check_eq!(out["survivors"], json!([]), "and refuted");
        Ok(())
    });
}

#[test]
fn a_refuters_citation_joins_the_finding_and_never_refutes_it() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let premise = json!({ "document": TRUST, "anchor": "TRUST-1" });
        for (verdict, survives, cites) in [
            (
                json!({ "refuted": false, "confidence": 90, "premise": premise }),
                true,
                true,
            ),
            (
                json!({ "refuted": true, "confidence": 90, "premise": premise }),
                true,
                true,
            ),
            (
                json!({ "refuted": true, "confidence": 90, "premise": { "document": TRUST, "anchor": "" } }),
                false,
                false,
            ),
            (
                json!({ "refuted": false, "confidence": 90, "premise": { "document": TRUST } }),
                true,
                false,
            ),
        ] {
            let agent = Agent::planted(
                plant(&[("security", json!([security_finding(json!({}))]))]),
                plant(&[("s", verdict.clone())]),
            );
            let out = js.review_ok("code", &agent, ctx())?;
            check_eq!(agent.refuted_ids(), vec!["s"], "{verdict}: graded once");
            let s = find(&out, "survivors", "s").cloned();
            check_eq!(s.is_some(), survives, "{verdict}: kept");
            let s = s.unwrap_or_default();
            if cites {
                check_eq!(s["premise"], premise, "{verdict}: carries the citation");
                check!(
                    s.get("unrefuted").is_none(),
                    "{verdict}: it was graded: {s}"
                );
            } else {
                check!(s.get("premise").is_none(), "{verdict}: cites nothing: {s}");
            }
            check_eq!(
                js.call(
                    "hasBlocking",
                    vec![out["survivors"].clone(), json!("large")]
                )?,
                json!(survives && !cites),
                "{verdict}: gates"
            );
        }
        Ok(())
    });
}

/// A verdict may cite a premise and a settled comment, and the finding then
/// carries both.
#[test]
fn a_verdict_can_cite_a_premise_and_a_settled_comment() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let premise = json!({ "document": TRUST, "anchor": "TRUST-1" });
        let link = "rdm:review/2026-01-01-1200-ab12#c3";
        let agent = Agent::planted(
            plant(&[("security", json!([security_finding(json!({}))]))]),
            plant(&[(
                "s",
                json!({ "refuted": true, "confidence": 90, "premise": premise, "repeats": link }),
            )]),
        );
        let mut context = ctx();
        context["settled"] = json!({ "command": "true", "comments": [link] });
        let out = js.review_ok("code", &agent, context)?;
        let s = find(&out, "survivors", "s").cloned().unwrap_or_default();
        check_eq!(
            (&s["premise"], &s["repeats"]),
            (&premise, &json!(link)),
            "{out}"
        );
        Ok(())
    });
}

/// The `security` reviewer's findings must name their attacker, on every
/// dispatch of it; no other reviewer's must.
#[test]
fn only_the_security_finder_is_required_to_name_an_attacker() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        // The first dispatch answers null, so the retry runs too.
        let agent = Agent::scripted(|call| {
            if call.label == "find:code:security" {
                Reply::Null
            } else {
                Reply::Value(json!({ "findings": [], "ac": [] }))
            }
        });
        let mut context = ctx();
        context["crossFindModel"] = json!("other-provider");
        js.review_ok("code", &agent, context)?;
        let requires = |label: &str| -> Result<bool, Failure> {
            let calls = agent.calls_with(label);
            let call = calls
                .iter()
                .find(|c| c.label == label)
                .ok_or_else(|| Failure::Check(format!("no call {label}")))?;
            let mut required = Vec::new();
            for item in finding_schemas(&call.opts["schema"]) {
                check!(
                    item["properties"]["assumed_attacker"].is_object()
                        && item["properties"]["premise"].is_object(),
                    "{label} accepts both fields: {item}"
                );
                required.push(
                    item["required"]
                        .as_array()
                        .is_some_and(|r| r.contains(&json!("assumed_attacker"))),
                );
            }
            check_eq!(required[0], required[1], "{label}: both forms agree");
            Ok(required[0])
        };
        for label in [
            "find:code:security",
            "find:code:security:retry",
            "find-cross:code:security",
        ] {
            check!(requires(label)?, "{label} requires an attacker");
        }
        for label in ["find:code:correctness", "find:code:ac"] {
            check!(!requires(label)?, "{label} does not");
        }
        Ok(())
    });
}

/// Validates `value` against the schema of the finder call labelled `label`,
/// with the validator the Codex runtime applies to every reply.
fn validate(
    js: &mut Js,
    lib: &Lib,
    agent: &Agent,
    label: &str,
    value: &Value,
) -> Result<Result<Value, JsError>, Failure> {
    let calls = agent.calls_with(label);
    let call = calls
        .iter()
        .find(|c| c.label == label)
        .ok_or_else(|| Failure::Check(format!("no call {label}")))?;
    let transport = load(js.host.import(&lib.path("scripts/lib/codex-process.mjs")))?;
    split(js.host.call_export(
        &transport,
        "validateSchema",
        vec![value.clone(), call.opts["schema"].clone()],
    ))
}

/// The findings the nesting tests plant, by reviewer.
fn planted_for(dim: &str) -> Value {
    match dim {
        "correctness" => json!([
            { "id": "bug", "concern": "correctness", "severity": "blocking", "confidence": 90, "what_fails": "off-by-one" }
        ]),
        "security" => json!([security_finding(json!({}))]),
        "ac" => json!([
            { "id": "note", "concern": "ac", "severity": "concern", "confidence": 85, "what_fails": "one case is untested" }
        ]),
        _ => json!([]),
    }
}

/// A finder's reply holding `findings`, with the AC table when `dim` is `ac`.
fn finder_reply(dim: &str, findings: Value) -> Value {
    let mut reply = json!({ "findings": findings });
    if dim == "ac" {
        reply["ac"] = json!([{ "criterion": "it works", "status": "PASS", "evidence": "a test" }]);
    }
    reply
}

/// `findings`, one level too deep when `nested`.
fn maybe_nested(findings: Value, nested: bool) -> Value {
    if nested {
        json!({ "findings": findings })
    } else {
        findings
    }
}

#[test]
fn a_doubly_nested_findings_reply_reviews_like_the_flat_one() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let mut results = Vec::new();
        for nested in [false, true] {
            let agent = Agent::scripted(move |call| match parse_label(&call.label) {
                Label::Find { dim, .. } => {
                    Reply::Value(finder_reply(&dim, maybe_nested(planted_for(&dim), nested)))
                }
                Label::Refute { .. } => Reply::Value(json!({ "refuted": false, "confidence": 90 })),
                _ => Reply::Null,
            });
            let out = js.review_ok("code", &agent, ctx())?;
            for dim in ["correctness", "security", "ac"] {
                let reply = finder_reply(dim, maybe_nested(planted_for(dim), nested));
                let verdict = validate(&mut js, lib, &agent, &format!("find:code:{dim}"), &reply)?;
                check!(
                    verdict.is_ok(),
                    "{dim}, nested {nested}: the reply satisfies its schema: {verdict:?}"
                );
            }
            check!(
                !agent
                    .calls()
                    .iter()
                    .any(|c| matches!(parse_label(&c.label), Label::Find { retry: true, .. })),
                "nested {nested}: no finder was retried"
            );
            results.push(out);
        }
        let mut survivors = ids(&results[0], "survivors");
        survivors.sort();
        check_eq!(
            survivors,
            ["bug", "note", "s"],
            "the planted findings survive"
        );
        for key in ["survivors", "acTable", "coverage", "budget"] {
            check_eq!(results[1][key], results[0][key], "`{key}` is the same");
        }
        Ok(())
    });
}

#[test]
fn a_nested_reply_is_unwrapped_on_the_retry_and_the_cross_pass() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        // Which dispatch of the `correctness` finder reports the finding.
        for cross in [false, true] {
            let mut results = Vec::new();
            for nested in [false, true] {
                let agent = Agent::scripted(move |call| {
                    let report =
                        |dim: &str| finder_reply(dim, maybe_nested(planted_for(dim), nested));
                    match parse_label(&call.label) {
                        Label::Find { dim, retry } if dim == "correctness" && !cross => {
                            if retry {
                                Reply::Value(report(&dim))
                            } else {
                                Reply::Null
                            }
                        }
                        Label::CrossFind { dim } if dim == "correctness" => {
                            Reply::Value(report(&dim))
                        }
                        Label::Find { dim, .. } | Label::CrossFind { dim } => {
                            Reply::Value(finder_reply(&dim, json!([])))
                        }
                        Label::Refute { .. } => {
                            Reply::Value(json!({ "refuted": false, "confidence": 90 }))
                        }
                        _ => Reply::Null,
                    }
                });
                let mut context = ctx();
                if cross {
                    context["crossFindModel"] = json!("other-provider");
                }
                results.push(js.review_ok("code", &agent, context)?);
            }
            check_eq!(
                results[0]["survivors"].as_array().map(Vec::len),
                Some(1),
                "cross {cross}: the planted finding survives"
            );
            for key in ["survivors", "coverage"] {
                check_eq!(
                    results[1][key],
                    results[0][key],
                    "cross {cross}: `{key}` is the same"
                );
            }
        }
        Ok(())
    });
}

#[test]
fn a_findings_object_without_a_findings_array_is_a_failed_finder() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for malformed in [json!({}), json!({ "items": [] }), json!({ "findings": {} })] {
            for bad in ["correctness", "ac"] {
                let reply = finder_reply(bad, malformed.clone());
                let handed = reply.clone();
                let agent = Agent::scripted(move |call| match parse_label(&call.label) {
                    Label::Find { dim, .. } | Label::CrossFind { dim } => {
                        Reply::Value(if dim == bad {
                            handed.clone()
                        } else {
                            finder_reply(&dim, json!([]))
                        })
                    }
                    _ => Reply::Null,
                });
                let mut context = ctx();
                context["crossFindModel"] = json!("other-provider");
                let out = js.review_ok("code", &agent, context)?;
                let label = format!("find:code:{bad}");
                let verdict = validate(&mut js, lib, &agent, &label, &reply)?;
                check!(
                    verdict
                        .as_ref()
                        .is_err_and(|e| e.message.contains("failed schema validation")),
                    "{reply}: the schema rejects it: {verdict:?}"
                );
                let coverage = &out["coverage"];
                check_eq!(coverage["failed"], json!([bad]), "{reply}: a failed finder");
                check_eq!(coverage["complete"], json!(false), "{reply}: incomplete");
                check_eq!(
                    coverage["cross"]["failed"],
                    json!([bad]),
                    "{reply}: a failed cross finder"
                );
            }
        }
        Ok(())
    });
}
