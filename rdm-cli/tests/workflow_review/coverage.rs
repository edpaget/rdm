//! Finder retry, per-dimension participation, and the absent-vs-clean AC
//! table.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::support::{
    Agent, Js, Label, Lib, Outcome, Reply, bundle_reply, contradiction, defect, ids, merge,
    parse_label, run_real,
};

const TARGET: &str = "phase widget/phase-1-foo";

fn ctx() -> Value {
    json!({ "target": TARGET })
}

/// A finder script: `attempts[dim]` is consumed in order (the last entry
/// repeats); unscripted dimensions return a clean, participating payload.
fn scripted(attempts: Vec<(&str, Vec<Option<Value>>)>) -> Agent {
    let mut plan: HashMap<String, Vec<Option<Value>>> = attempts
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    let mut cursor: HashMap<String, usize> = HashMap::new();
    Agent::scripted(move |call| match parse_label(&call.label) {
        Label::Find { dim, .. } => match plan.get_mut(&dim) {
            None if dim == "ac" => Reply::Value(json!({ "ac": [], "findings": [] })),
            None => Reply::Value(json!({ "findings": [] })),
            Some(script) => {
                let i = cursor.entry(dim.clone()).or_insert(0);
                let reply = script.get(*i).or_else(|| script.last()).cloned().flatten();
                *i += 1;
                reply.map_or(Reply::Null, Reply::Value)
            }
        },
        Label::Refute { .. } => bundle_reply(&json!({}), call),
        Label::Consolidate { .. } => Reply::Null,
        Label::CrossFind { .. } | Label::Other => {
            Reply::Throw(format!("unexpected label: {}", call.label))
        }
    })
}

fn dims(js: &mut Js, mode: &str) -> Result<Vec<String>, crate::support::Failure> {
    let d = js.call("resolveReviewers", vec![json!(mode)])?;
    Ok(d.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["key"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

fn count(agent: &Agent, label: &str) -> usize {
    agent.calls().iter().filter(|c| c.label == label).count()
}

fn finder_retried_once(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let all = dims(&mut js, "code")?;
    let agent = scripted(vec![(
        "correctness",
        vec![
            None,
            Some(json!({ "findings": [defect("flaky-1", json!({}))] })),
        ],
    )]);
    let out = js.review_ok("code", &agent, ctx())?;
    check!(
        ids(&out, "survivors").contains(&"flaky-1".to_owned()),
        "the retry's result reaches the survivors"
    );
    check_eq!(
        out["coverage"]["retried"],
        json!(["correctness"]),
        "the retried dimension is recorded"
    );
    check_eq!(
        out["coverage"]["failed"],
        json!([]),
        "a dimension that succeeded on retry is not a failure"
    );
    check_eq!(
        out["coverage"]["complete"],
        json!(true),
        "retried-then-succeeded is complete coverage"
    );
    let clause = js.call("coverageSummaryClause", vec![out["coverage"].clone()])?;
    check_eq!(
        clause,
        json!(""),
        "a complete run appends no summary clause"
    );
    check_eq!(
        count(&agent, "find:code:correctness"),
        1,
        "one first attempt"
    );
    check_eq!(
        count(&agent, "find:code:correctness:retry"),
        1,
        "exactly one retry"
    );
    for k in all.iter().filter(|k| *k != "correctness") {
        check_eq!(
            count(&agent, &format!("find:code:{k}")),
            1,
            "healthy dimension {k} ran once"
        );
        check_eq!(
            count(&agent, &format!("find:code:{k}:retry")),
            0,
            "{k} was not retried"
        );
    }
    Ok(())
}

#[test]
fn finder_retried_exactly_once() {
    run_real(finder_retried_once);
}

#[test]
fn empty_payload_not_retried() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = scripted(vec![("correctness", vec![Some(json!({ "findings": [] }))])]);
        let out = js.review_ok("code", &agent, ctx())?;
        check!(
            agent.calls().iter().all(|c| !c.label.ends_with(":retry")),
            "an empty payload is not retried"
        );
        check_eq!(
            out["coverage"]["complete"],
            json!(true),
            "an empty payload counts as participation"
        );
        check_eq!(
            out["coverage"]["failed"],
            json!([]),
            "and is never a failure"
        );
        Ok(())
    });
}

/// A reviewer that says it could not start is asked once more, like one that
/// did not answer, and only a reply that reviewed something settles it.
#[test]
fn a_reviewer_that_could_not_start_is_asked_once_more() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let stop = |error: &str| Some(json!({ "findings": [], "could_not_start": error }));
        let clean = Some(json!({ "findings": [] }));
        for (mode, dim) in [("code", "tests"), ("plan", "scope")] {
            for (what, replies, error) in [
                ("then reads it", vec![stop("locked"), clean.clone()], None),
                (
                    "twice",
                    vec![stop("locked"), stop("no such commit")],
                    Some("no such commit"),
                ),
                (
                    "then does not answer",
                    vec![stop("locked"), None],
                    Some("locked"),
                ),
                (
                    "after no answer",
                    vec![None, stop("locked")],
                    Some("locked"),
                ),
                (
                    "a blank reason is none",
                    vec![Some(json!({ "findings": [], "could_not_start": " " }))],
                    None,
                ),
            ] {
                let attempts = replies.len();
                let agent = scripted(vec![(dim, replies)]);
                let out = js.review_ok(mode, &agent, ctx())?;
                let coverage = &out["coverage"];
                let label = format!("find:{mode}:{dim}");
                check_eq!(
                    agent.calls_with(&label).len(),
                    attempts,
                    "{mode}, {what}: calls"
                );
                check_eq!(
                    coverage["complete"],
                    json!(error.is_none()),
                    "{mode}, {what}: {coverage}"
                );
                let stopped = error.map(|e| json!([{ "dimension": dim, "error": e }]));
                check_eq!(
                    coverage.get("stopped").cloned(),
                    stopped,
                    "{mode}, {what}: with its last reason"
                );
            }
        }
        Ok(())
    });
}

fn dead_dimensions_recorded(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let all = dims(&mut js, "code")?;
    check!(all.len() > 3, "enough code dimensions: {all:?}");
    let dead = vec![all[0].clone(), all[3].clone()];
    let mut script: Vec<(&str, Vec<Option<Value>>)> = vec![(
        "correctness",
        vec![Some(json!({ "findings": [defect("live-1", json!({}))] }))],
    )];
    for k in &dead {
        script.push((k.as_str(), vec![None, None]));
    }
    let agent = scripted(script);
    let out = js.review_ok("code", &agent, ctx())?;
    let cov = &out["coverage"];
    check_eq!(
        cov["failed"],
        json!(dead),
        "both dead dimensions are recorded, in selection order"
    );
    check_eq!(
        cov["total"],
        json!(all.len()),
        "total is the selected dimension count"
    );
    let ran: Vec<&String> = all.iter().filter(|k| !dead.contains(k)).collect();
    check_eq!(cov["ran"], json!(ran), "the rest ran, in selection order");
    check_eq!(
        cov["complete"],
        json!(false),
        "a run missing a dimension is not complete"
    );
    check!(
        ids(&out, "survivors").contains(&"live-1".to_owned()),
        "live dimensions still contribute"
    );
    for k in &dead {
        check_eq!(
            count(&agent, &format!("find:code:{k}")),
            1,
            "{k} first attempt"
        );
        check_eq!(
            count(&agent, &format!("find:code:{k}:retry")),
            1,
            "{k} retried exactly once"
        );
    }
    let projected = js.call("buildReviewCoverage", vec![json!([cov]), json!(null)])?;
    let clause = js.call("coverageSummaryClause", vec![projected])?;
    let clause = clause.as_str().unwrap_or_default().to_owned();
    check!(
        clause.contains(&format!(
            "[review coverage: {}/{} dimensions ran; failed: ",
            ran.len(),
            all.len()
        )),
        "the clause states the coverage: {clause}"
    );
    for k in &dead {
        check!(
            clause.contains(k.as_str()),
            "the clause names {k}: {clause}"
        );
    }
    check!(
        !clause.chars().any(|c| matches!(c, '"' | '\'' | '$' | '`')),
        "the clause is free of shell-quoting hazards: {clause}"
    );
    Ok(())
}

#[test]
fn dead_dimensions_recorded_in_order() {
    run_real(dead_dimensions_recorded);
}

#[test]
fn absent_vs_clean_ac_table() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let dead = js.review_ok("code", &scripted(vec![("ac", vec![None, None])]), ctx())?;
        check_eq!(
            dead["acTable"],
            json!(null),
            "a dead ac finder leaves acTable null"
        );
        check_eq!(
            dead["coverage"]["acDimensionRan"],
            json!(false),
            "recorded as not having run"
        );
        check_eq!(
            dead["coverage"]["acTableAbsent"],
            json!(true),
            "ABSENT is recorded explicitly"
        );
        let clause = js.call("coverageSummaryClause", vec![dead["coverage"].clone()])?;
        check!(
            clause.as_str().is_some_and(|c| c.contains("NO AC TABLE")),
            "the absent table is named: {clause}"
        );

        let clean = js.review_ok(
            "code",
            &scripted(vec![(
                "ac",
                vec![Some(json!({ "ac": [], "findings": [] }))],
            )]),
            ctx(),
        )?;
        check_eq!(
            clean["acTable"],
            json!([]),
            "a clean run reports an empty table"
        );
        check_eq!(
            clean["coverage"]["acDimensionRan"],
            json!(true),
            "the ac dimension ran"
        );
        check_eq!(
            clean["coverage"]["acTableAbsent"],
            json!(false),
            "a clean table is not an absent one"
        );
        let clause = js.call("coverageSummaryClause", vec![clean["coverage"].clone()])?;
        check_eq!(clause, json!(""), "a clean complete run appends nothing");

        let plan = js.review_ok("plan", &scripted(vec![]), ctx())?;
        check_eq!(
            plan["coverage"]["acDimensionRan"],
            json!(null),
            "plan mode reports no ac participation"
        );
        check_eq!(
            plan["coverage"]["acTableAbsent"],
            json!(false),
            "plan mode is never AC-table-absent"
        );
        let clause = js.call("coverageSummaryClause", vec![plan["coverage"].clone()])?;
        check_eq!(clause, json!(""), "a complete plan run appends nothing");

        check_eq!(
            js.call("acTableHasGap", vec![json!(null)])?,
            json!(false),
            "an absent table is not a gap"
        );
        check_eq!(
            js.call("acTableHasGap", vec![json!([])])?,
            json!(false),
            "an empty table is not a gap"
        );
        Ok(())
    });
}

fn no_models_guard(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    for mode in ["code", "plan"] {
        let all = dims(&mut js, mode)?;
        let one = scripted(vec![(all[0].as_str(), vec![None, None])]);
        let out = js.review_ok(mode, &one, json!({ "target": TARGET }))?;
        check_eq!(
            out["coverage"]["failed"],
            json!([all[0]]),
            "{mode}: one dead finder is recorded, not fatal"
        );
        check_eq!(
            out["coverage"]["complete"],
            json!(false),
            "{mode}: the run is marked incomplete"
        );

        let every = scripted(all.iter().map(|k| (k.as_str(), vec![None, None])).collect());
        let r = js.review(mode, &every, json!({ "target": TARGET }))?;
        let want = format!("every {mode} dimension finder failed");
        check!(
            r.as_ref().is_err_and(|e| e.message.contains(&want)),
            "{mode}: a wholesale failure with no model still rejects: {r:?}"
        );
    }
    let all = dims(&mut js, "code")?;
    let every = scripted(all.iter().map(|k| (k.as_str(), vec![None, None])).collect());
    let r = js.review(
        "code",
        &every,
        json!({ "target": TARGET, "findModel": "bogus" }),
    )?;
    let msg = r.err().map(|e| e.message).unwrap_or_default();
    check!(
        msg.contains("every code dimension finder failed"),
        "shared prefix: {msg}"
    );
    check!(
        msg.contains("[models] tier bindings"),
        "the model path names the [models] bindings: {msg}"
    );
    Ok(())
}

#[test]
fn no_models_dead_finder_recorded_not_fatal() {
    run_real(no_models_guard);
}

#[test]
fn dead_dimension_does_not_gate() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let all = dims(&mut js, "code")?;
        for seed in [
            None,
            Some(json!({ "findings": [defect("blk", json!({}))] })),
        ] {
            let base = |extra: Option<(&str, Vec<Option<Value>>)>| {
                let mut s: Vec<(&str, Vec<Option<Value>>)> = Vec::new();
                if let Some(v) = &seed {
                    s.push(("correctness", vec![Some(v.clone())]));
                }
                if let Some(e) = extra {
                    s.push(e);
                }
                scripted(s)
            };
            let healthy = js.code_review(&base(None), ctx())?;
            let with_dead =
                js.code_review(&base(Some((all[2].as_str(), vec![None, None]))), ctx())?;
            let classify = |js: &mut Js, survivors: &Value| {
                js.call(
                    "classifyOutcome",
                    vec![
                        json!({ "planFindings": [], "acTable": null, "codeReviews": [survivors] }),
                    ],
                )
            };
            let a = classify(&mut js, &with_dead["survivors"])?;
            let b = classify(&mut js, &healthy["survivors"])?;
            check_eq!(a, b, "a dead dimension yields the same outcome");
            check!(
                with_dead["coverage"]["failed"] != healthy["coverage"]["failed"],
                "they differ only in recorded coverage"
            );
        }
        let inputs = [
            (
                json!({ "planFindings": [{ "disposition": "confirmed" }] }),
                "escalated",
            ),
            (
                json!({ "planFindings": [], "acTable": [{ "status": "FAIL" }] }),
                "rework",
            ),
            (
                json!({ "planFindings": [], "acTable": [{ "status": "PASS" }], "codeReviews": [[]] }),
                "reviewed",
            ),
            (
                json!({ "planFindings": [], "acTable": null, "codeReviews": [[{ "disposition": "confirmed" }]] }),
                "rework",
            ),
            (
                json!({ "planFindings": [], "acTable": null, "codeReviews": [[{ "disposition": "observation" }]] }),
                "reviewed",
            ),
            (json!({}), "reviewed"),
        ];
        for (input, want) in inputs {
            let got = js.call("classifyOutcome", vec![input.clone()])?;
            check_eq!(got, json!(want), "classifyOutcome input {input}");
        }
        Ok(())
    });
}

#[test]
fn projection_helpers() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let build = |js: &mut Js, rounds: Value, plan: Value| {
            js.call("buildReviewCoverage", vec![rounds, plan])
        };
        let clause = |js: &mut Js, c: Value| js.call("coverageSummaryClause", vec![c]);
        check_eq!(
            build(&mut js, json!([]), json!(null))?,
            json!(null),
            "nothing reported is null"
        );
        check_eq!(
            build(&mut js, json!(null), json!(null))?,
            json!(null),
            "an older caller reporting nothing is null"
        );
        check_eq!(
            clause(&mut js, json!(null))?,
            json!(""),
            "a null projection appends nothing"
        );
        let bad = json!({ "total": 3, "selected": ["a", "b", "c"], "ran": ["a", "b"], "failed": ["c"], "retried": ["c"], "complete": false, "acTableAbsent": false });
        let good = json!({ "total": 3, "selected": ["a", "b", "c"], "ran": ["a", "b", "c"], "failed": [], "retried": [], "complete": true, "acTableAbsent": false });
        let p = build(&mut js, json!([bad, good]), json!(null))?;
        check_eq!(
            p["complete"],
            json!(false),
            "any incomplete round makes the run incomplete"
        );
        check_eq!(
            p["everIncomplete"],
            json!(true),
            "everIncomplete mirrors it"
        );
        check_eq!(
            p["failed"],
            json!(["c"]),
            "the reported failure is the incomplete round's"
        );
        check_eq!(p["rounds"], json!(2), "both rounds are counted");
        let c = clause(&mut js, p)?;
        check!(
            c.as_str()
                .is_some_and(|s| s.contains("[review coverage: 2/3 dimensions ran; failed: c]")),
            "exact clause: {c}"
        );
        let healthy = build(&mut js, json!([good, good]), json!(null))?;
        check_eq!(
            clause(&mut js, healthy)?,
            json!(""),
            "an all-complete projection is silent"
        );
        let merged = build(&mut js, json!([good]), json!([bad]))?;
        check_eq!(
            merged["planRounds"],
            json!(1),
            "plan rounds are counted separately"
        );
        check_eq!(
            merged["failed"],
            json!(["c"]),
            "the plan round gap is reported"
        );
        let single = build(&mut js, json!([]), bad)?;
        check_eq!(
            single["everIncomplete"],
            json!(true),
            "a single plan coverage object is accepted"
        );
        Ok(())
    });
}

#[test]
fn cross_projection_reports_the_failed_round_over_a_later_healthy_one() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let round = |cross: Value| json!({ "total": 1, "selected": ["a"], "ran": ["a"], "failed": [], "retried": [], "complete": true, "acTableAbsent": false, "cross": cross });
        let gap = round(json!({ "model": "gw/other-1", "ran": [], "failed": ["correctness"] }));
        let healthy = round(json!({ "model": "gw/other-1", "ran": ["correctness"], "failed": [] }));
        let p = js.call(
            "buildReviewCoverage",
            vec![json!([gap, healthy]), json!(null)],
        )?;
        check_eq!(
            p["cross"]["failed"].clone(),
            json!(["correctness"]),
            "the failed cross round is reported over the later healthy one"
        );
        check_eq!(
            js.call("coverageSummaryClause", vec![p])?,
            json!(" [cross finder failed: correctness]"),
            "the projection's summary clause names it"
        );
        let plain = json!({ "total": 1, "selected": ["a"], "ran": ["a"], "failed": [], "retried": [], "complete": true, "acTableAbsent": false });
        let p = js.call(
            "buildReviewCoverage",
            vec![json!([plain.clone(), plain]), json!(null)],
        )?;
        check!(
            p.get("cross").is_none(),
            "rounds without a cross key project no cross field: {p}"
        );
        Ok(())
    });
}

// --- A follow-up review: one dedicated reviewer, held to the delta ----------------

/// The context a follow-up run carries: the followed review, its head, and
/// the command that prints its comments.
fn follow_up_ctx(extra: Value) -> Value {
    let mut ctx = json!({
        "target": TARGET,
        "followUp": { "review": "2026-11-11-0900-abcd",
                      "head": "1111111111111111111111111111111111111111",
                      "reviewCommand": "rdm review show '2026-11-11-0900-abcd' --format json" },
    });
    if let (Some(o), Some(p)) = (ctx.as_object_mut(), extra.as_object()) {
        for (k, v) in p {
            o.insert(k.clone(), v.clone());
        }
    }
    ctx
}

fn finder_labels(agent: &Agent) -> Vec<String> {
    agent
        .labels()
        .into_iter()
        .filter(|l| l.starts_with("find:"))
        .collect()
}

#[test]
fn follow_up_runs_one_dedicated_reviewer() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (name, extra) in [
            ("no reviewers key", json!({})),
            (
                "a caller-supplied reviewers list",
                json!({ "reviewers": ["ac", "correctness", "security"] }),
            ),
        ] {
            let agent = scripted(vec![]);
            let out = js.review_ok("code", &agent, follow_up_ctx(extra))?;
            check_eq!(
                finder_labels(&agent),
                vec!["find:code:follow-up".to_owned()],
                "{name}: the follow-up reviewer is the only finder"
            );
            check_eq!(
                out["coverage"]["selected"],
                json!(["follow-up"]),
                "{name}: coverage names the one reviewer"
            );
            check_eq!(
                out["coverage"]["ran"],
                json!(["follow-up"]),
                "{name}: it ran"
            );
            check_eq!(
                out["coverage"]["followUp"],
                json!(true),
                "{name}: the round is marked a follow-up"
            );
            check_eq!(
                out["coverage"]["acTableAbsent"],
                json!(false),
                "{name}: a follow-up has no AC table to be absent"
            );
            check_eq!(
                out["acTable"],
                json!(null),
                "{name}: no AC table is produced"
            );
            let clause = js.call("coverageSummaryClause", vec![out["coverage"].clone()])?;
            check_eq!(
                clause,
                json!(""),
                "{name}: a healthy follow-up appends no clause"
            );
        }

        let full = js.review_ok("code", &scripted(vec![]), ctx())?;
        check!(
            full["coverage"].get("followUp").is_none(),
            "a full review's coverage carries no followUp key: {}",
            full["coverage"]
        );
        Ok(())
    });
}

#[test]
fn follow_up_blocker_gates_only_inside_the_delta() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (in_scope, disposition, want) in [
            (false, "out-of-scope", "reviewed"),
            (true, "confirmed", "rework"),
        ] {
            let agent = Agent::scripted(move |call| match parse_label(&call.label) {
                Label::Find { .. } => {
                    Reply::Value(json!({ "findings": [defect("delta-bug", json!({}))] }))
                }
                Label::Refute { .. } => {
                    bundle_reply(&json!({ "delta-bug": { "inScope": in_scope } }), call)
                }
                Label::Consolidate { .. } => Reply::Null,
                Label::CrossFind { .. } | Label::Other => {
                    Reply::Throw(format!("unexpected label: {}", call.label))
                }
            });
            let out = js.code_review(&agent, follow_up_ctx(json!({})))?;
            check_eq!(
                ids(&out, "survivors"),
                vec!["delta-bug".to_owned()],
                "inScope {in_scope}: the defect is kept"
            );
            check_eq!(
                out["survivors"][0]["disposition"],
                json!(disposition),
                "the refuter's scope verdict decides what becomes of it"
            );
            let evidence = json!({ "coverage": out["coverage"],
                                   "acTable": out["acTable"], "survivors": out["survivors"] });
            check_eq!(
                js.call(
                    "classifyOutcome",
                    vec![
                        json!({ "codeReviews": [out["survivors"]], "acTable": out["acTable"],
                                 "evidence": evidence })
                    ]
                )?,
                json!(want),
                "inScope {in_scope} classifies {want}"
            );
        }
        Ok(())
    });
}

#[test]
fn follow_up_prompts_name_the_followed_review_and_grade_delta_scope() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let dim = json!({ "key": "follow-up", "title": "Follow-up", "focus": "focus" });
        let review_command = "rdm review show 'sentinel-review-5c1e' --format json";
        let plan_command = "rdm plan show sentinel-plan-7f3a --format json";
        let follow_up = json!({ "review": "sentinel-review-5c1e",
                                "head": "1111111111111111111111111111111111111111",
                                "reviewCommand": review_command });
        // One reviewer in every review, so that each has the one finding to refute.
        let bare = json!({ "target": "T", "reviewers": ["correctness"] });
        let of = |extra: Value| merge(&[bare.clone(), extra]);
        let follow = of(json!({ "followUp": follow_up }));
        let planned = of(json!({ "planCommand": plan_command }));
        let both = of(json!({ "planCommand": plan_command, "followUp": follow_up }));
        let find_prompt = |js: &mut Js, ctx: &Value| -> Result<String, crate::support::Failure> {
            let prompt = js.call("findPrompt", vec![json!("code"), dim.clone(), ctx.clone()])?;
            Ok(prompt.as_str().unwrap_or_default().to_owned())
        };
        let refute_prompt = |js: &mut Js, ctx: &Value| -> Result<String, crate::support::Failure> {
            let found = json!({ "findings": [defect("f1", json!({}))] });
            let agent = scripted(vec![
                ("correctness", vec![Some(found.clone())]),
                ("follow-up", vec![Some(found)]),
            ]);
            js.code_review(&agent, ctx.clone())?;
            let calls = agent.calls_with("refute:");
            check_eq!(calls.len(), 1, "one refuter: {:?}", agent.labels());
            Ok(calls[0].prompt.clone())
        };
        let only_in = |a: &str, b: &str| -> Vec<String> {
            let other: std::collections::HashSet<&str> = b.lines().collect();
            a.lines()
                .filter(|l| !other.contains(l))
                .map(str::to_owned)
                .collect()
        };

        let find_bare = find_prompt(&mut js, &bare)?;
        let find_follow = find_prompt(&mut js, &follow)?;
        check!(
            find_follow.contains(review_command),
            "the finder is handed the command that prints the followed review"
        );
        check!(
            !find_bare.contains("sentinel-review-5c1e"),
            "a full review's finder is told nothing about a followed review"
        );

        let refute_bare = refute_prompt(&mut js, &bare)?;
        let refute_follow = refute_prompt(&mut js, &follow)?;
        check!(
            refute_follow.contains(review_command),
            "the refuter is handed it too"
        );
        // Both prompts gain the target block's follow-up lines; the refuter
        // gains a scope-grading clause on top of them.
        let find_added = only_in(&find_follow, &find_bare);
        let refute_added = only_in(&refute_follow, &refute_bare);
        check!(
            refute_added.iter().any(|l| !find_added.contains(l)),
            "a follow-up refuter gets a clause the finder does not: {refute_added:?} vs {find_added:?}"
        );
        // With an approved plan too, that clause stands in place of the
        // plan-scope clause rather than beside it.
        let refute_planned = refute_prompt(&mut js, &planned)?;
        let refute_both = refute_prompt(&mut js, &both)?;
        let plan_scope = only_in(&refute_planned, &refute_follow);
        check!(
            plan_scope.len() > 1,
            "a full review's refuter grades scope against the plan: {plan_scope:?}"
        );
        let plan_read = only_in(&refute_both, &refute_follow);
        check!(
            !plan_read.is_empty() && plan_read.len() < plan_scope.len(),
            "a follow-up with a plan keeps the plan-read line and drops the plan-scope clause: {plan_read:?}"
        );
        Ok(())
    });
}

#[test]
fn crashed_finder_contributes_no_candidates() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let two = json!([
            contradiction("one", json!({})),
            contradiction("two", json!({}))
        ]);
        let base = scripted(vec![(
            "specification",
            vec![Some(json!({ "findings": two }))],
        )]);
        let agent = Agent::scripted(move |call| {
            if call.label == "find:plan:scope" {
                return Reply::Throw("boom finder".to_owned());
            }
            base.reply_for(call)
        });
        let out = js.review_ok("plan", &agent, ctx())?;
        check_eq!(
            (
                &out["consolidation"]["produced"],
                &out["record"]["produced"]
            ),
            (&json!(2), &json!(2)),
            "only the reviewers that ran produced findings"
        );
        check_eq!(
            out["coverage"]["failed"],
            json!(["scope"]),
            "and it is named"
        );
        Ok(())
    });
}
