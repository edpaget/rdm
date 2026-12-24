//! The find → refute → filter pipeline, in both review modes.

use rdm_devtools::workflow::JsError;
use serde_json::{Value, json};

use crate::support::{
    Agent, Failure, Js, Label, Lib, Outcome, Reply, broken_step, bundle_reply, contradiction,
    defect, demonstrated, find, ids, load, merge, not_demonstrable, observation, parse_label,
    plant, run_real, split, violation,
};

const CTX_TARGET: &str = "phase widget/phase-1-foo";

fn ctx() -> serde_json::Value {
    json!({ "target": CTX_TARGET })
}

/// A review of `mode` by `agent`, whose refuters may run things in code mode.
fn reviewed(lib: &Lib, mode: &str, agent: &Agent, ctx: Value) -> Result<Value, Failure> {
    let mut js = Js::open(lib)?;
    if mode == "code" {
        js.code_review(agent, ctx)
    } else {
        js.review_ok(mode, agent, ctx)
    }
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
            defect("real-bug", json!({})),
            defect("false-alarm", json!({})),
            observation("nit", json!({}))
        ]),
    )])
}

fn code_verdicts() -> serde_json::Value {
    plant(&[
        ("real-bug", json!({ "verdict": "confirmed" })),
        ("false-alarm", json!({ "verdict": "not-reproduced" })),
    ])
}

/// Only what did not reproduce leaves the list; one finder per code dimension;
/// a fresh refuter per file with a defect, whose prompt is not a finder's, and
/// none for an observation; the target reaches every prompt; the `ac` finder
/// returning no `ac` array leaves no AC table.
fn code_mode_drops_not_reproduced(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let dims = js.call("resolveReviewers", vec![json!("code")])?;
    let dim_count = dims.as_array().map_or(0, Vec::len);
    let agent = Agent::planted(code_findings(), code_verdicts());
    let out = js.code_review(&agent, ctx())?;

    check_eq!(
        ids(&out, "survivors"),
        vec!["real-bug", "nit"],
        "what did not reproduce is dropped"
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
        agent.refuted_ids(),
        ["real-bug", "false-alarm"],
        "the observation is not checked"
    );
    check_eq!(
        refuters
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>(),
        ["refute:code:c0", "refute:code:c1"],
        "a refuter for each of the two files, named by the findings it checks"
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
    let as_reported = defect("real-bug", json!({}));
    check_eq!(
        merge(&[survivor.clone(), as_reported]),
        survivor,
        "a survivor keeps what its reviewer reported"
    );
    Ok(())
}

#[test]
fn code_mode_drops_findings_that_do_not_reproduce() {
    run_real(code_mode_drops_not_reproduced);
}

/// Survivors are listed by what they mean for the review, and in the finders'
/// order within each group.
#[test]
fn rank_total_order() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let ranked = js.call(
            "rankFindings",
            vec![json!([
                { "id": "b", "disposition": "observation" },
                { "id": "a", "disposition": "observation" },
                { "id": "c", "disposition": "could-not-run" },
                { "id": "z", "disposition": "confirmed" },
                { "id": "d", "disposition": "out-of-scope" },
                { "id": "y", "disposition": "confirmed" },
                { "id": "e", "disposition": "advisory" }
            ])],
        )?;
        check_eq!(
            ids(&json!({ "r": ranked }), "r"),
            vec!["z", "y", "c", "d", "e", "b", "a"],
            "confirmed, could-not-run, out-of-scope, advisory, observation"
        );
        Ok(())
    });
}

fn plan_findings() -> serde_json::Value {
    let of = |f: Value| merge(&[f, json!({ "concern": "specification" })]);
    plant(&[(
        "specification",
        json!([
            of(observation("reads-odd", json!({}))),
            of(contradiction("vague-step", json!({}))),
            of(contradiction("nonissue", json!({}))),
        ]),
    )])
}

fn plan_verdicts() -> serde_json::Value {
    plant(&[("nonissue", json!({ "verdict": "not-reproduced" }))])
}

#[test]
fn plan_mode_battery() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::planted(plan_findings(), plan_verdicts());
        let out = js.review_ok("plan", &agent, ctx())?;
        check_eq!(
            ids(&out, "survivors"),
            vec!["vague-step", "reads-odd"],
            "plan: what did not reproduce is dropped"
        );
        check_eq!(out["acTable"], json!([]), "the document states no criteria");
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
            agent.refuted_ids(),
            ["vague-step", "nonissue"],
            "the observation is not checked"
        );
        check_eq!(
            agent
                .calls_with("refute:")
                .into_iter()
                .map(|c| c.label)
                .collect::<Vec<_>>(),
            ["refute:plan:reading"],
            "and one refuter checks every claim"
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
    let run = || {
        let agent = if mode == "code" {
            Agent::planted(code_findings(), code_verdicts())
        } else {
            Agent::planted(plan_findings(), plan_verdicts())
        };
        reviewed(lib, mode, &agent, ctx())
    };
    let (first, second) = (run()?, run()?);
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
        let crashing = |findings: Value| {
            let base = Agent::planted(findings, json!({}));
            Agent::scripted(move |call| {
                if call.label.starts_with("refute:") {
                    return Reply::Throw("boom refuter".to_owned());
                }
                base.reply_for(call)
            })
        };
        for (mode, dim, claim) in [
            ("code", "correctness", defect("infra", json!({}))),
            ("plan", "code-change", contradiction("infra", json!({}))),
        ] {
            let agent = crashing(plant(&[(dim, json!([claim]))]));
            let out = reviewed(lib, mode, &agent, ctx())?;
            let kept = find(&out, "survivors", "infra")
                .cloned()
                .unwrap_or_default();
            check_eq!(
                kept["disposition"],
                json!("could-not-run"),
                "{mode}: a refuter crash keeps the finding, unchecked: {out}"
            );
            check!(
                kept["found"]
                    .as_str()
                    .is_some_and(|f| f.contains("boom refuter")),
                "{mode}: with the error: {kept}"
            );
            check_eq!(
                agent.calls_with("refute:").len(),
                2,
                "{mode}: after one retry"
            );
        }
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
        js.review_ok("plan", &agent, ctx())?;
        let calls = agent.calls();
        let schema_of = |label: &str| {
            calls
                .iter()
                .find(|c| c.label == label)
                .map(|c| c.opts["schema"].clone())
                .unwrap_or_default()
        };
        let plain = json!(["defect", "violation", "observation"]);
        let with_structural = json!(["defect", "violation", "structural", "observation"]);
        for (dim, kinds) in [
            ("code:correctness", &plain),
            ("code:architecture", &with_structural),
            ("plan:code-change", &plain),
            ("plan:architectural-fit", &with_structural),
        ] {
            for finding in finding_schemas(&schema_of(&format!("find:{dim}"))) {
                check_eq!(
                    finding["properties"]["category"]["type"],
                    json!("string"),
                    "{dim}: a finding may carry a `category` string"
                );
                check_eq!(
                    finding["required"],
                    json!(["id", "kind", "concern", "location", "what_fails"]),
                    "{dim}: `category` is optional"
                );
                check_eq!(
                    &finding["properties"]["kind"]["enum"],
                    kinds,
                    "{dim}: the kinds this reviewer may report"
                );
            }
        }
        check_eq!(
            schema_of("find:code:ac")["properties"]["findings"],
            schema_of("find:code:correctness")["properties"]["findings"],
            "the ac reviewer's narrative findings share the finding shape"
        );
        Ok(())
    });
}

#[test]
fn the_ac_reviewer_is_asked_for_a_table_of_criteria() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let row = not_demonstrable("the CLI was approved", "`rdm x` exits 0");
        let table = json!([demonstrated("the CLI rejects empty input"), row]);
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
            ids(&out, "survivors"),
            vec!["criterion-2"],
            "a row that is not demonstrated is a finding"
        );
        let settled = json!({ "finding": "criterion-2", "disposition": "observation" });
        check_eq!(
            out["acTable"],
            json!([table[0], merge(&[table[1].clone(), settled])]),
            "the table is returned with what became of that row"
        );
        let ac_schema = js.call("finderSchema", vec![json!("code"), json!({ "key": "ac" })])?;
        let ac_call = agent.calls_with("find:code:ac");
        check_eq!(ac_call.len(), 1, "the ac finder was dispatched once");
        check_eq!(
            ac_call[0].opts["schema"],
            ac_schema,
            "the ac finder is dispatched with the schema of the table"
        );
        let other = agent.calls_with("find:code:correctness");
        check!(
            other[0].opts["schema"]["properties"].get("ac").is_none(),
            "no other finder is asked for a table"
        );

        let agent = Agent::planted(plan_findings(), plan_verdicts());
        let plan = js.review_ok("plan", &agent, ctx())?;
        check_eq!(plan["acTable"], json!([]), "a plan review has one too");
        let asked = agent.calls_with("find:plan:acceptance-criteria");
        check_eq!(asked.len(), 1, "one reviewer of the criteria");
        let schema = &asked[0].opts["schema"];
        check_eq!(schema["required"], json!(["ac"]), "it owes the table");
        let row = &schema["properties"]["ac"]["items"];
        check_eq!(
            row["required"],
            json!(["criterion", "verdict"]),
            "of verdicts on criteria"
        );
        let other = agent.calls_with("find:plan:specification");
        check!(
            other[0].opts["schema"]["properties"].get("ac").is_none(),
            "no other plan reviewer is asked for one"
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
                json!([contradiction(
                    "unconfirmed",
                    json!({ "concern": "confirmation" })
                )]),
            )]),
            json!({}),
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

/// The document of the premise the citing tests name.
const TRUST: &str = "docs/guidance/trust.md";

const ATTACKER: &str = "another account on this machine";

/// The `security` reviewer's defect `s`, plus `extra`.
fn security_finding(extra: Value) -> Value {
    let named = json!({ "concern": "security", "assumed_attacker": ATTACKER });
    defect("s", merge(&[named, extra]))
}

/// A plan reviewer's defect `s`, plus `extra`.
fn plan_finding(extra: Value) -> Value {
    let named = json!({ "concern": "architectural-fit", "assumed_attacker": ATTACKER });
    contradiction("s", merge(&[named, extra]))
}

#[test]
fn a_finding_that_arrives_with_a_citation_is_an_observation() {
    run_real(|lib| {
        let premise = json!({ "document": TRUST, "anchor": "TRUST-1" });
        let of_kind = |mode: &str, kind: &str, extra: Value| match (mode, kind) {
            ("code", "violation") => violation("s", "docs/rules.md", extra),
            ("code", _) => security_finding(extra),
            (_, "violation") => broken_step("s", "docs/rules.md", extra),
            _ => plan_finding(extra),
        };
        for (mode, dim, kind) in [
            ("code", "security", "defect"),
            ("code", "security", "violation"),
            ("plan", "architectural-fit", "defect"),
            ("plan", "architectural-fit", "violation"),
        ] {
            let run = |cited: Value| {
                let f = of_kind(mode, kind, json!({ "premise": cited }));
                let agent = Agent::planted(plant(&[(dim, json!([f]))]), json!({}));
                let out = reviewed(lib, mode, &agent, ctx())?;
                let s = find(&out, "survivors", "s").cloned().unwrap_or_default();
                Ok::<_, Failure>((s, agent.refuted_ids()))
            };
            let (s, checked) = run(premise.clone())?;
            check!(checked.is_empty(), "{mode} {kind}: no refuter: {checked:?}");
            check_eq!(
                (&s["disposition"], &s["claimedKind"], &s["premise"]),
                (&json!("observation"), &json!(kind), &premise),
                "{mode} {kind}: {s}"
            );
            // One that does not name a document and an anchor in it is none.
            for none in [
                json!({ "document": TRUST }),
                json!({ "document": TRUST, "anchor": " " }),
                json!({ "anchor": "TRUST-1" }),
                json!("docs/guidance/trust.md#TRUST-1"),
            ] {
                let (s, checked) = run(none.clone())?;
                check_eq!(checked, ["s"], "{mode} {kind}, {none}: checked");
                check_eq!(s["kind"], json!(kind), "{mode} {kind}, {none}: {s}");
            }
        }
        Ok(())
    });
}

#[test]
fn a_refuters_citation_joins_the_finding_and_never_refutes_it() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let premise = json!({ "document": TRUST, "anchor": "TRUST-1" });
        let blank = json!({ "document": TRUST, "anchor": "" });
        let none = json!({ "document": TRUST });
        for (upheld, cited, survives, cites) in [
            (true, &premise, true, true),
            (false, &premise, true, true),
            (false, &blank, false, false),
            (true, &none, true, false),
        ] {
            let verdict = if upheld {
                "confirmed"
            } else {
                "not-reproduced"
            };
            for (mode, dim, claim) in [
                ("code", "security", security_finding(json!({}))),
                ("plan", "architectural-fit", plan_finding(json!({}))),
            ] {
                let what = format!("{mode}, upheld {upheld}, {cited}");
                let agent = Agent::planted(
                    plant(&[(dim, json!([claim]))]),
                    plant(&[("s", json!({ "verdict": verdict, "premise": cited }))]),
                );
                let out = reviewed(lib, mode, &agent, ctx())?;
                check_eq!(agent.refuted_ids(), vec!["s"], "{what}: graded once");
                let s = find(&out, "survivors", "s").cloned();
                check_eq!(s.is_some(), survives, "{what}: kept");
                let s = s.unwrap_or_default();
                check_eq!(
                    s.get("premise"),
                    cites.then_some(&premise),
                    "{what}: the citation: {s}"
                );
                check_eq!(
                    js.call("hasBlocking", vec![out["survivors"].clone()])?,
                    json!(survives && !cites),
                    "{what}: gates"
                );
            }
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
                json!({ "verdict": "not-reproduced", "premise": premise, "repeats": link }),
            )]),
        );
        let mut context = ctx();
        context["settled"] = json!({ "command": "true", "comments": [link] });
        let out = js.code_review(&agent, context)?;
        let s = find(&out, "survivors", "s").cloned().unwrap_or_default();
        check_eq!(
            (&s["premise"], &s["repeats"], &s["disposition"]),
            (&premise, &json!(link), &json!("observation")),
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

/// Validates `value` against the schema of the call labelled `label`, with the
/// validator the Codex runtime applies to every reply.
pub(crate) fn validate(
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
        "correctness" => json!([defect("bug", json!({}))]),
        "security" => json!([security_finding(json!({}))]),
        "ac" => json!([observation("note", json!({ "concern": "ac" }))]),
        _ => json!([]),
    }
}

/// A finder's reply holding `findings`, with the AC table when `dim` is `ac`.
fn finder_reply(dim: &str, findings: Value) -> Value {
    let mut reply = json!({ "findings": findings });
    if dim == "ac" {
        reply["ac"] = json!([demonstrated("it works")]);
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
                Label::Refute { .. } => bundle_reply(&json!({}), call),
                _ => Reply::Null,
            });
            let out = js.code_review(&agent, ctx())?;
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
                        Label::Refute { .. } => bundle_reply(&json!({}), call),
                        _ => Reply::Null,
                    }
                });
                let mut context = ctx();
                if cross {
                    context["crossFindModel"] = json!("other-provider");
                }
                results.push(js.code_review(&agent, context)?);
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
