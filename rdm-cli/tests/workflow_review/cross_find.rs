//! The additive cross-provider finder pass: with `crossFindModel` set,
//! `buildReviewPipeline` dispatches one extra `find-cross:<mode>:<dim>` finder
//! per selected dimension on that model (and `crossFindEffort`), and its
//! findings take the same consolidate → refute → filter path as every other
//! finding. A cross finder that resolves `null` is recorded under
//! `coverage.cross.failed` and named in the summary clause, but it neither
//! blocks automatic approval nor counts toward the every-dimension throw.
//! Unset, the engine dispatches exactly the same-provider fleet. Decided by
//! executing the real `lib/review.mjs` against a recording scripted agent.

use serde_json::{Value, json};

use crate::support::{
    Agent, AgentCall, Failure, Js, Label, Lib, Outcome, Reply, bundle_reply, defect, listed,
    parse_label, run_real, structural,
};

/// One well-formed PASS row, so the same-provider `ac` reviewer participates
/// and its table satisfies the evidence gate.
fn ac_rows() -> Value {
    json!([{ "criterion": "AC1: it works", "status": "PASS", "evidence": "covered by a test" }])
}

/// A defect with `id`, which gates when it is confirmed.
fn gating(id: &str, what: &str) -> Value {
    defect(id, json!({ "what_fails": what }))
}

/// How a scripted cross finder answers.
#[derive(Clone)]
enum Cross {
    /// `{ findings: [] }` for every dimension (the code-mode `ac` cross
    /// finder adds [`ac_rows`], as `AC_REVIEW_SCHEMA` requires).
    Empty,
    /// `null` for every dimension.
    AllNull,
    /// `null` for the named dimension, [`Cross::Empty`]'s reply for the rest.
    NullFor(&'static str),
    /// Says that it could not start for the named dimension, [`Cross::Empty`]'s
    /// reply for the rest.
    StoppedFor(&'static str),
    /// One finding that would gate, `<dim>-1`, for every dimension (the `ac` cross
    /// finder also returns a FAIL row, which must never reach the AC table).
    Gating,
    /// `{ findings: [] }` for every dimension, except the code-mode `ac`
    /// cross finder, which returns `{ ac: [...] }` with no `findings` — the
    /// minimal shape `AC_REVIEW_SCHEMA` requires.
    AcOnly,
}

/// The test fleet. Same-provider finders return `{ findings: same(dim) }`
/// (the `ac` one adds [`ac_rows`]), or `null` for every attempt when
/// `same_null`; cross finders answer per `cross`; refuters confirm every
/// finding except the cross ones whose ids are in `refute`, which do not
/// reproduce; the consolidator resolves `null` (fail open to singletons).
fn fleet(
    mode: &'static str,
    same: impl Fn(&str) -> Value + 'static,
    same_null: bool,
    cross: Cross,
    refute: &[&str],
) -> Agent {
    let refute: Vec<String> = refute.iter().map(|s| (*s).to_owned()).collect();
    Agent::scripted(move |call: &AgentCall| match parse_label(&call.label) {
        Label::Find { .. } if same_null => Reply::Null,
        Label::Find { dim, .. } => {
            if mode == "code" && dim == "ac" {
                Reply::Value(json!({ "ac": ac_rows(), "findings": same(&dim) }))
            } else {
                Reply::Value(json!({ "findings": same(&dim) }))
            }
        }
        Label::CrossFind { dim } => match &cross {
            Cross::AllNull => Reply::Null,
            Cross::NullFor(d) if *d == dim => Reply::Null,
            Cross::StoppedFor(d) if *d == dim => {
                Reply::Value(json!({ "findings": [], "could_not_start": "no such commit" }))
            }
            Cross::Empty | Cross::NullFor(_) | Cross::StoppedFor(_)
                if mode == "code" && dim == "ac" =>
            {
                Reply::Value(json!({ "ac": ac_rows(), "findings": [] }))
            }
            Cross::Empty | Cross::NullFor(_) | Cross::StoppedFor(_) => {
                Reply::Value(json!({ "findings": [] }))
            }
            Cross::AcOnly if mode == "code" && dim == "ac" => {
                Reply::Value(json!({ "ac": ac_rows() }))
            }
            Cross::AcOnly => Reply::Value(json!({ "findings": [] })),
            Cross::Gating => {
                let f = gating(&format!("{dim}-1"), &format!("cross view of {dim}"));
                if mode == "code" && dim == "ac" {
                    Reply::Value(json!({
                        "ac": [{ "criterion": "AC9: bogus", "status": "FAIL", "evidence": "cross row" }],
                        "findings": [f],
                    }))
                } else {
                    Reply::Value(json!({ "findings": [f] }))
                }
            }
        },
        Label::Refute { .. } => {
            let mut verdicts = json!({});
            for f in listed(call) {
                let id = f["id"].as_str().unwrap_or_default();
                let cross = f["what_fails"]
                    .as_str()
                    .is_some_and(|w| w.starts_with("cross"));
                if cross && refute.iter().any(|r| r == id) {
                    verdicts[id] = json!({ "verdict": "not-reproduced" });
                }
            }
            bundle_reply(&verdicts, call)
        }
        Label::Consolidate { .. } => Reply::Null,
        Label::Other => Reply::Throw(format!("unexpected label: {}", call.label)),
    })
}

fn none(_: &str) -> Value {
    json!([])
}

/// Every same-provider finder reports one finding `<dim>-1`.
fn one_each(dim: &str) -> Value {
    json!([gating(&format!("{dim}-1"), &format!("same view of {dim}"))])
}

/// The selected dimension keys for `mode` with no reviewer list.
fn dims(js: &mut Js, mode: &str) -> Result<Vec<String>, Failure> {
    let d = js.call("resolveReviewers", vec![json!(mode)])?;
    Ok(d.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["key"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

/// Shallow-merges `extra` into `base`.
fn with(base: &Value, extra: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in extra.as_object().into_iter().flatten() {
        out[k] = v.clone();
    }
    out
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn cross_carries_model_and_effort(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    {
        let js = &mut js;
        let agent = fleet(mode, none, false, Cross::Empty, &[]);
        js.review_ok(
            mode,
            &agent,
            json!({
                "target": "x", "findModel": "m-find", "findEffort": "low",
                "crossFindModel": "gw/other-1", "crossFindEffort": "high",
            }),
        )?;
        let keys = dims(js, mode)?;
        let cross = agent.calls_with("find-cross:");
        check_eq!(
            sorted(cross.iter().map(|c| c.label.clone()).collect()),
            sorted(
                keys.iter()
                    .map(|d| format!("find-cross:{mode}:{d}"))
                    .collect()
            ),
            "exactly one cross finder per selected dimension"
        );
        for c in &cross {
            check_eq!(
                (c.opts["model"].clone(), c.opts["effort"].clone()),
                (json!("gw/other-1"), json!("high")),
                "{} carries crossFindModel/crossFindEffort",
                c.label
            );
        }
        let same = agent.calls_with("find:");
        check_eq!(same.len(), keys.len(), "the same-provider fleet still runs");
        for c in &same {
            check_eq!(
                (c.opts["model"].clone(), c.opts["effort"].clone()),
                (json!("m-find"), json!("low")),
                "{} still carries findModel/findEffort",
                c.label
            );
        }
    }
    Ok(())
}

#[test]
fn cross_finder_carries_cross_model_and_effort_code() {
    run_real(|lib| cross_carries_model_and_effort(lib, "code"));
}

#[test]
fn cross_finder_carries_cross_model_and_effort_plan() {
    run_real(|lib| cross_carries_model_and_effort(lib, "plan"));
}

#[test]
fn invalid_cross_effort_refused_before_dispatch() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = fleet("code", none, false, Cross::Empty, &[]);
        let result = js.review(
            "code",
            &agent,
            json!({ "target": "x", "crossFindModel": "gw/other-1", "crossFindEffort": "bogus" }),
        )?;
        check!(
            result.as_ref().is_err_and(|e| e.message.contains("bogus")),
            "an invalid crossFindEffort is refused naming the value: {result:?}"
        );
        check!(
            agent.calls().is_empty(),
            "no agent was dispatched: {:?}",
            agent.labels()
        );
        Ok(())
    });
}

#[test]
fn every_cross_finding_is_checked() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        // The same-provider finding `correctness-1` is in another file, so the
        // two of that id are two calls.
        let same = |dim: &str| {
            if dim == "correctness" {
                json!([defect(
                    "correctness-1",
                    json!({ "location": "src/same.rs:1" })
                )])
            } else {
                json!([])
            }
        };
        let agent = fleet("code", same, false, Cross::Gating, &["correctness-1"]);
        let out = js.code_review(
            &agent,
            json!({ "target": "x", "crossFindModel": "gw/other-1" }),
        )?;
        let keys = dims(&mut js, "code")?;
        let mut want: Vec<String> = keys.iter().map(|d| format!("{d}-1")).collect();
        want.push("correctness-1".to_owned());
        check_eq!(
            sorted(agent.refuted_ids()),
            sorted(want),
            "each cross finding is checked once, beside the same-provider one of its id"
        );
        let survivors = out["survivors"].as_array().cloned().unwrap_or_default();
        let cross: Vec<&Value> = survivors
            .iter()
            .filter(|f| f["crossFind"] == json!(true))
            .collect();
        check_eq!(
            sorted(
                cross
                    .iter()
                    .map(|f| f["id"].as_str().unwrap_or_default().to_owned())
                    .collect()
            ),
            sorted(
                keys.iter()
                    .filter(|d| *d != "correctness")
                    .map(|d| format!("{d}-1"))
                    .collect()
            ),
            "the cross finding that did not reproduce is dropped, the rest survive"
        );
        for f in &cross {
            check_eq!(
                f["disposition"],
                json!("confirmed"),
                "a surviving cross finding carries its refuter's verdict: {f}"
            );
        }
        check!(
            survivors
                .iter()
                .any(|f| f["id"] == json!("correctness-1") && f.get("crossFind").is_none()),
            "the same-provider finding with the same id is untouched: {survivors:?}"
        );
        check_eq!(
            out["acTable"].clone(),
            ac_rows(),
            "the cross ac finder's rows never reach the AC table"
        );
        Ok(())
    });
}

/// A cross-provider finding's citation of a settled comment is checked like any
/// other's: one of a listed comment downgrades it, any other is dropped.
#[test]
fn a_cross_findings_citation_is_checked() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let link = "rdm:review/2026-01-01-1200-ab12#c3";
        for (cited, kept) in [(link, true), ("rdm:review/ghost#c1", false)] {
            let agent = Agent::scripted(move |call| {
                let f = structural("again", json!({ "repeats": cited }));
                match call.label.as_str() {
                    "find-cross:code:architecture" => Reply::Value(json!({ "findings": [f] })),
                    "refute:code:reading" => bundle_reply(&json!({}), call),
                    _ => Reply::Value(json!({ "findings": [], "ac": ac_rows() })),
                }
            });
            let out = js.review_ok(
                "code",
                &agent,
                json!({ "target": "t", "crossFindModel": "other",
                        "settled": { "command": "true", "comments": [link] } }),
            )?;
            let s = &out["survivors"][0];
            check_eq!(s["id"], json!("again"), "{cited}: it survives");
            check_eq!(s.get("repeats").is_some(), kept, "{cited}: {s}");
            check_eq!(
                agent.calls_with("refute:").len(),
                usize::from(!kept),
                "{cited}: refuters"
            );
        }
        Ok(())
    });
}

#[test]
fn cross_unset_dispatches_todays_fleet() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let base = json!({
            "target": "x", "findModel": "m-find", "findEffort": "low",
            "verifyModel": "m-verify",
        });
        let record = |js: &mut Js, ctx: Value| -> Result<(Vec<String>, Value, Agent), Failure> {
            let agent = fleet("code", one_each, false, Cross::Gating, &[]);
            let out = js.code_review(&agent, ctx)?;
            let calls = sorted(
                agent
                    .calls()
                    .iter()
                    .map(|c| format!("{} {}", c.label, c.opts))
                    .collect(),
            );
            Ok((calls, out, agent))
        };
        let (unset, out, agent) = record(&mut js, base.clone())?;
        let keys = dims(&mut js, "code")?;
        for extra in [
            json!({ "crossFindEffort": "high" }),
            json!({ "crossFindEffort": "high", "crossFindModel": "" }),
            json!({ "crossFindModel": "   " }),
        ] {
            let (calls, other, _) = record(&mut js, with(&base, extra.clone()))?;
            check_eq!(calls, unset, "{extra} dispatches the same agents as unset");
            check!(
                other["coverage"].get("cross").is_none(),
                "{extra}: no cross coverage entry: {}",
                other["coverage"]
            );
        }
        check!(
            !agent.labels().iter().any(|l| l.starts_with("find-cross:")),
            "no cross agent was dispatched: {:?}",
            agent.labels()
        );
        check_eq!(
            sorted(
                agent
                    .calls_with("find:")
                    .into_iter()
                    .map(|c| c.label)
                    .collect()
            ),
            sorted(keys.iter().map(|d| format!("find:code:{d}")).collect()),
            "exactly one same-provider finder per selected dimension"
        );
        check!(
            out["coverage"].get("cross").is_none(),
            "an unset run's coverage has no cross key: {}",
            out["coverage"]
        );
        Ok(())
    });
}

#[test]
fn a_cross_finder_without_a_review_is_recorded_and_named() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for cross in [
            Cross::NullFor("correctness"),
            Cross::StoppedFor("correctness"),
        ] {
            let agent = fleet("code", none, false, cross, &[]);
            let out = js.review_ok(
                "code",
                &agent,
                json!({ "target": "x", "crossFindModel": "gw/other-1" }),
            )?;
            let keys = dims(&mut js, "code")?;
            let coverage = out["coverage"].clone();
            check_eq!(
                coverage["cross"]["failed"].clone(),
                json!(["correctness"]),
                "it is a failed cross entry"
            );
            check_eq!(
                coverage["cross"]["ran"].clone(),
                json!(
                    keys.iter()
                        .filter(|d| *d != "correctness")
                        .collect::<Vec<_>>()
                ),
                "the other cross finders ran"
            );
            check_eq!(
                coverage["cross"]["model"].clone(),
                json!("gw/other-1"),
                "the entry names the cross model"
            );
            check_eq!(
                coverage["complete"].clone(),
                json!(true),
                "same-provider coverage is still complete"
            );
            let clause = js.call("coverageSummaryClause", vec![coverage.clone()])?;
            check_eq!(
                clause,
                json!(" [cross finder failed: correctness]"),
                "the raw round's summary clause names it"
            );
            let projected = js.call("buildReviewCoverage", vec![json!([coverage]), Value::Null])?;
            let clause = js.call("coverageSummaryClause", vec![projected])?;
            check_eq!(
                clause,
                json!(" [cross finder failed: correctness]"),
                "the projection's summary clause names it"
            );
            check_eq!(
                agent
                    .calls()
                    .iter()
                    .filter(|c| c.label == "find-cross:code:correctness")
                    .count(),
                1,
                "the pipeline does not retry a cross finder"
            );
        }
        Ok(())
    });
}

#[test]
fn cross_ac_reply_without_findings_participates() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = fleet("code", none, false, Cross::AcOnly, &[]);
        let out = js.review_ok(
            "code",
            &agent,
            json!({ "target": "x", "crossFindModel": "gw/other-1" }),
        )?;
        let coverage = out["coverage"].clone();
        check!(
            coverage["cross"]["ran"]
                .as_array()
                .is_some_and(|a| a.contains(&json!("ac"))),
            "the cross ac finder ran: {coverage}"
        );
        check!(
            !coverage["cross"]["failed"]
                .as_array()
                .is_some_and(|a| a.contains(&json!("ac"))),
            "the cross ac finder did not fail: {coverage}"
        );
        check_eq!(
            js.call("coverageSummaryClause", vec![coverage.clone()])?,
            json!(""),
            "a healthy cross pass appends nothing"
        );
        check_eq!(
            out["acTable"].clone(),
            ac_rows(),
            "the AC table is still the same-provider one"
        );
        Ok(())
    });
}

/// Everything AC5 compares between the two runs.
fn decided(js: &mut Js, out: &Value) -> Result<Value, Failure> {
    let mut coverage = out["coverage"].clone();
    if let Some(o) = coverage.as_object_mut() {
        o.remove("cross");
    }
    let survivors = out["survivors"].clone();
    let evidence = json!({
        "coverage": out["coverage"],
        "acTable": out["acTable"], "survivors": survivors,
    });
    let complete = js.call("reviewEvidenceComplete", vec![evidence.clone()])?;
    let outcome = js.call(
        "classifyOutcome",
        vec![json!({
            "planFindings": [], "codeReviews": [survivors],
            "acTable": out["acTable"], "evidence": evidence,
        })],
    )?;
    let ids: Vec<Value> = out["survivors"]
        .as_array()
        .map(|a| a.iter().map(|f| f["id"].clone()).collect())
        .unwrap_or_default();
    Ok(json!({
        "ids": ids, "acTable": out["acTable"], "consolidation": out["consolidation"],
        "coverage": coverage, "complete": complete, "outcome": outcome,
    }))
}

#[test]
fn failed_cross_pass_matches_unset_outcome() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let blocker = |dim: &str| {
            if dim == "correctness" {
                json!([gating("correctness-1", "a real defect")])
            } else {
                json!([])
            }
        };
        for (name, want, same) in [
            (
                "clean",
                "reviewed",
                Box::new(none) as Box<dyn Fn(&str) -> Value>,
            ),
            ("gating", "rework", Box::new(blocker)),
        ] {
            let same: std::rc::Rc<dyn Fn(&str) -> Value> = std::rc::Rc::from(same);
            let (s1, s2) = (same.clone(), same.clone());
            let a = fleet("code", move |d| s1(d), false, Cross::Empty, &[]);
            let unset = js.code_review(&a, json!({ "target": "x" }))?;
            let b = fleet("code", move |d| s2(d), false, Cross::AllNull, &[]);
            let failed =
                js.code_review(&b, json!({ "target": "x", "crossFindModel": "gw/other-1" }))?;
            let (da, db) = (decided(&mut js, &unset)?, decided(&mut js, &failed)?);
            check_eq!(db, da, "{name}: a failed cross pass decides like unset");
            check_eq!(da["outcome"].clone(), json!(want), "{name}: the outcome");
            check_eq!(
                da["complete"].clone(),
                json!(true),
                "{name}: evidence is complete"
            );
            check!(
                !b.calls_with("find-cross:").is_empty(),
                "{name}: the cross pass was dispatched"
            );
        }
        Ok(())
    });
}

#[test]
fn every_same_provider_failed_still_throws() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = fleet("code", none, true, Cross::Gating, &[]);
        let result = js.review(
            "code",
            &agent,
            json!({ "target": "x", "crossFindModel": "gw/other-1" }),
        )?;
        check!(
            result
                .as_ref()
                .is_err_and(|e| e.message.contains("every code dimension finder failed")),
            "a run whose same-provider finders all failed still throws: {result:?}"
        );
        Ok(())
    });
}
