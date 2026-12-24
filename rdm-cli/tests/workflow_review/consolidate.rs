//! The semantic consolidator: one agent between the finder barrier and the
//! budget cut that clusters duplicate findings, so a duplicate costs one
//! refuter and one budget slot instead of N.
//!
//! Every scenario runs the real `buildReviewPipeline` in BOTH modes through
//! [`Js::review`], with a scripted agent whose consolidator reply is supplied
//! here. Pipeline ids are `c<order>`, `order` being the flattened candidate
//! index (dimension selection order, then within-dimension order).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::persist::{
    PROJECT as PERSIST_PROJECT, comments as persisted_comments, ladder, land, seeded,
};
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, AgentCall, Failure, Js, Label, Lib, Outcome, REVIEW_ENGINE, Reply, bundle_reply, defect,
    find, ids, listed, merge, parse_label, run_driver, run_real,
};

const MODES: [&str; 2] = ["code", "plan"];

/// Three reviewers per mode, in each mode's declaration order, so the
/// flattened `order` is fixed by this list.
fn reviewers(mode: &str) -> [&'static str; 3] {
    if mode == "code" {
        ["correctness", "tests", "architecture"]
    } else {
        ["scope", "specification", "acceptance-criteria"]
    }
}

fn ctx(mode: &str) -> Value {
    json!({ "target": "phase widget/phase-1-foo", "reviewers": reviewers(mode) })
}

fn ctx_with(mode: &str, extra: Value) -> Value {
    let mut c = ctx(mode);
    for (k, v) in extra.as_object().into_iter().flatten() {
        c[k] = v.clone();
    }
    c
}

/// What the consolidator answers. `NullThen`/`ThrowThen` fail the first
/// `consolidate:<mode>` call and answer the `:retry` call with the value.
#[derive(Clone)]
enum Consolidator {
    Reply(Value),
    Null,
    Throw,
    NullThen(Value),
    ThrowThen(Value),
}

/// A scripted fleet: finder `d` (the `d`-th reviewer) returns `findings[d]`;
/// a refuter upholds every finding except the ids in `refuted`, or throws for
/// an id in `crash`; the consolidator answers `consolidator`.
fn fleet(
    mode: &'static str,
    findings: [Vec<Value>; 3],
    consolidator: Consolidator,
    refuted: &[&str],
    crash: &[&str],
) -> Agent {
    let refuted: BTreeSet<String> = refuted.iter().map(|s| (*s).to_owned()).collect();
    let crash: BTreeSet<String> = crash.iter().map(|s| (*s).to_owned()).collect();
    let dims = reviewers(mode);
    Agent::scripted(move |call: &AgentCall| match parse_label(&call.label) {
        Label::Find { dim, .. } => {
            let i = dims.iter().position(|d| *d == dim);
            Reply::Value(json!({ "findings": i.map_or_else(Vec::new, |i| findings[i].clone()) }))
        }
        Label::Refute { .. } if mode == "code" => {
            let checked: Vec<String> = listed(call)
                .iter()
                .map(|f| f["id"].as_str().unwrap_or_default().to_owned())
                .collect();
            if checked.iter().any(|id| crash.contains(id)) {
                return Reply::Throw("refuter crashed".into());
            }
            let dropped = checked.iter().filter(|id| refuted.contains(*id));
            let verdict = json!({ "verdict": "not-reproduced" });
            let verdicts: serde_json::Map<String, Value> =
                dropped.map(|id| (id.clone(), verdict.clone())).collect();
            bundle_reply(&json!(verdicts), call)
        }
        Label::Refute { id } if crash.contains(&id) => Reply::Throw("refuter crashed".into()),
        Label::Refute { id } => {
            Reply::Value(json!({ "refuted": refuted.contains(&id), "confidence": 90 }))
        }
        Label::Consolidate { retry } => match &consolidator {
            Consolidator::Reply(v) => Reply::Value(v.clone()),
            Consolidator::NullThen(v) | Consolidator::ThrowThen(v) if retry => {
                Reply::Value(v.clone())
            }
            Consolidator::Null | Consolidator::NullThen(_) => Reply::Null,
            Consolidator::Throw | Consolidator::ThrowThen(_) => {
                Reply::Throw("consolidator crashed".into())
            }
        },
        Label::CrossFind { .. } | Label::Other => {
            Reply::Throw(format!("unexpected label: {}", call.label))
        }
    })
}

/// A plan finding, plus `extra`.
fn f(id: &str, severity: &str, confidence: i64, extra: Value) -> Value {
    merge(&[
        json!({ "id": id, "severity": severity, "confidence": confidence,
                "what_fails": format!("{id} fails") }),
        extra,
    ])
}

/// `findings` as reviewers of `mode` report them: a code finding is a defect
/// in a file of its own, with neither severity nor confidence.
fn in_mode(mode: &str, findings: [Vec<Value>; 3]) -> [Vec<Value>; 3] {
    if mode == "plan" {
        return findings;
    }
    findings.map(|list| {
        list.into_iter()
            .map(|mut f| {
                for key in ["severity", "confidence", "concern"] {
                    f.as_object_mut().and_then(|o| o.remove(key));
                }
                let id = f["id"].as_str().unwrap_or_default().to_owned();
                let mut found = defect(&id, f);
                found.as_object_mut().and_then(|o| o.remove("concern"));
                found
            })
            .collect()
    })
}

/// The member of the duplicates of [`corpus`] that speaks for them: the most
/// confident plan finding, the first code finding.
fn lead(mode: &str) -> (&'static str, usize) {
    if mode == "code" {
        ("x-a", 0)
    } else {
        ("x-c", 2)
    }
}

/// The duplicate corpus. Orders: c0 `x-a`, c1 `solo-1` (dim 0); c2 `x-b`
/// (dim 1); c3 `x-c`, c4 `solo-2` (dim 2). `x-a`/`x-b`/`x-c` are one defect
/// seen by three dimensions, with differing severity and confidence; `x-c`
/// is the highest-confidence member but the least severe.
fn corpus(mode: &str) -> [Vec<Value>; 3] {
    let findings = [
        vec![
            f(
                "x-a",
                "concern",
                80,
                json!({ "quote": "qa", "path": "a.rs", "why": "why-a", "recommendation": "rec-a" }),
            ),
            f("solo-1", "blocking", 90, json!({})),
        ],
        vec![f(
            "x-b",
            "blocking",
            85,
            json!({ "quote": "qb", "path": "b.rs", "why": "why-b", "recommendation": "rec-b" }),
        )],
        vec![
            f(
                "x-c",
                "suggestion",
                92,
                json!({ "quote": "qc", "path": "c.rs", "why": "why-c", "recommendation": "rec-c" }),
            ),
            f("solo-2", "concern", 88, json!({})),
        ],
    ];
    in_mode(mode, findings)
}

const IDS: [&str; 5] = ["c0", "c1", "c2", "c3", "c4"];
const WHY: &str = "same missing null check";

fn merge_x() -> Value {
    json!({ "clusters": [
        { "ids": ["c0", "c2", "c3"], "why": WHY },
        { "ids": ["c1"], "why": "distinct" },
        { "ids": ["c4"], "why": "distinct" }
    ]})
}

fn singletons() -> Value {
    json!({ "clusters": IDS.iter().map(|id| json!({ "ids": [id], "why": "distinct" })).collect::<Vec<_>>() })
}

/// A review in `mode`; a code review gets a worktree, so its defects are run.
fn run(js: &mut Js, mode: &'static str, agent: &Agent, extra: Value) -> Result<Value, Failure> {
    let ctx = ctx_with(mode, extra);
    if mode == "code" {
        js.code_review(agent, ctx)
    } else {
        js.review_ok(mode, agent, ctx)
    }
}

/// Survivors deep-equal to the baseline, by id.
fn survivor(out: &Value, id: &str) -> Result<Value, Failure> {
    find(out, "survivors", id)
        .cloned()
        .ok_or_else(|| Failure::Check(format!("no survivor {id}: {}", out["survivors"])))
}

// --- AC: fail open ---------------------------------------------------------------

fn fail_open(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let base_agent = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(singletons()),
        &[],
        &[],
    );
    let baseline = run(&mut js, mode, &base_agent, json!({}))?;
    check_eq!(
        baseline["budget"]["clustering"],
        json!({ "ran": true, "retried": false, "failedOpen": false, "reason": null }),
        "{mode}: an all-singletons partition is a valid, non-fail-open run"
    );
    let cases: Vec<(&str, Consolidator, &str, usize)> = vec![
        (
            "omitted id",
            Consolidator::Reply(json!({ "clusters": [
                { "ids": ["c0", "c2", "c3"], "why": WHY }, { "ids": ["c1"], "why": "d" }
            ]})),
            "missing-id",
            1,
        ),
        (
            "invented id",
            Consolidator::Reply(json!({ "clusters": [
                { "ids": ["c0", "c2", "c3", "c99"], "why": WHY },
                { "ids": ["c1"], "why": "d" }, { "ids": ["c4"], "why": "d" }
            ]})),
            "unknown-id",
            1,
        ),
        (
            "id in two clusters",
            Consolidator::Reply(json!({ "clusters": [
                { "ids": ["c0", "c2", "c3"], "why": WHY },
                { "ids": ["c1", "c0"], "why": "d" }, { "ids": ["c4"], "why": "d" }
            ]})),
            "duplicate-id",
            1,
        ),
        (
            "malformed clusters",
            Consolidator::Reply(json!({ "clusters": "c0 c2 c3" })),
            "invalid-shape",
            1,
        ),
        ("null consolidator", Consolidator::Null, "null", 2),
        ("throwing consolidator", Consolidator::Throw, "threw", 2),
    ];
    for (why, reply, reason, calls) in cases {
        let agent = fleet(mode, corpus(mode), reply, &[], &[]);
        let out = run(&mut js, mode, &agent, json!({}))?;
        check_eq!(
            out["survivors"],
            baseline["survivors"],
            "{mode} {why}: falls back to singletons"
        );
        let b = &out["budget"];
        check_eq!(
            b["clustering"]["failedOpen"],
            json!(true),
            "{mode} {why}: recorded as failed open"
        );
        check_eq!(
            b["clustering"]["reason"],
            json!(reason),
            "{mode} {why}: reason"
        );
        check_eq!(
            (b["consolidated"].clone(), b["collapsed"].clone()),
            (b["produced"].clone(), json!(0)),
            "{mode} {why}: nothing collapsed"
        );
        let labels: Vec<String> = agent
            .calls_with("consolidate:")
            .into_iter()
            .map(|c| c.label)
            .collect();
        let mut want = vec![format!("consolidate:{mode}")];
        if calls == 2 {
            want.push(format!("consolidate:{mode}:retry"));
        }
        check_eq!(
            labels,
            want,
            "{mode} {why}: null/throw retried exactly once, a bad partition never"
        );
        check_eq!(
            b["clustering"]["retried"],
            json!(calls == 2),
            "{mode} {why}: retried flag"
        );
    }
    Ok(())
}

#[test]
fn invalid_or_missing_partition_fails_open_to_singletons() {
    for mode in MODES {
        run_real(|lib| fail_open(lib, mode));
    }
}

// --- AC: a retry that answers ------------------------------------------------------

/// The consolidate labels an agent recorded, in call order.
fn consolidate_labels(agent: &Agent) -> Vec<String> {
    agent
        .calls_with("consolidate:")
        .into_iter()
        .map(|c| c.label)
        .collect()
}

fn retry_recovers(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let want_labels = vec![
        format!("consolidate:{mode}"),
        format!("consolidate:{mode}:retry"),
    ];
    let first_try = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    let merged = run(&mut js, mode, &first_try, json!({}))?;
    let singles = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(singletons()),
        &[],
        &[],
    );
    let unmerged = run(&mut js, mode, &singles, json!({}))?;

    for (why, first) in [
        ("null then valid", Consolidator::NullThen(merge_x())),
        ("throw then valid", Consolidator::ThrowThen(merge_x())),
    ] {
        let agent = fleet(mode, corpus(mode), first, &[], &[]);
        let out = run(&mut js, mode, &agent, json!({}))?;
        check_eq!(
            consolidate_labels(&agent),
            want_labels,
            "{mode} {why}: the first call and exactly one retry"
        );
        let b = &out["budget"];
        check_eq!(
            b["clustering"],
            json!({ "ran": true, "retried": true, "failedOpen": false, "reason": null }),
            "{mode} {why}: the retry's partition is used"
        );
        check_eq!(
            (b["consolidated"].clone(), b["collapsed"].clone()),
            (json!(3), json!(2)),
            "{mode} {why}: the three duplicates collapse"
        );
        check_eq!(
            survivor(&out, lead(mode).0)?,
            survivor(&merged, lead(mode).0)?,
            "{mode} {why}: the merged unit equals a first-try merge's"
        );
        check_eq!(
            survivor(&out, lead(mode).0)?["mergedFrom"],
            json!(["c0", "c2", "c3"]),
            "{mode} {why}: the merged unit's members"
        );
    }

    let missing = json!({ "clusters": [
        { "ids": ["c0", "c2", "c3"], "why": WHY }, { "ids": ["c1"], "why": "d" }
    ]});
    for (why, first) in [
        ("null then invalid", Consolidator::NullThen(missing.clone())),
        (
            "throw then invalid",
            Consolidator::ThrowThen(missing.clone()),
        ),
    ] {
        let agent = fleet(mode, corpus(mode), first, &[], &[]);
        let out = run(&mut js, mode, &agent, json!({}))?;
        check_eq!(
            consolidate_labels(&agent),
            want_labels,
            "{mode} {why}: the first call and exactly one retry"
        );
        check_eq!(
            out["budget"]["clustering"],
            json!({ "ran": true, "retried": true, "failedOpen": true, "reason": "missing-id" }),
            "{mode} {why}: the retry's bad partition fails open with its reason"
        );
        check_eq!(
            out["survivors"],
            unmerged["survivors"],
            "{mode} {why}: falls back to singletons"
        );
    }
    Ok(())
}

#[test]
fn consolidator_retry_answer_is_used_or_fails_open() {
    for mode in MODES {
        run_real(|lib| retry_recovers(lib, mode));
    }
}

// --- AC: a valid assignment collapses ---------------------------------------------

fn collapses(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let dims = reviewers(mode);
    let (speaks, from) = lead(mode);
    let units: BTreeSet<String> = ["solo-1", "solo-2", speaks]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let single = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(singletons()),
        &[],
        &[],
    );
    let baseline = run(&mut js, mode, &single, json!({}))?;
    let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    let out = run(&mut js, mode, &agent, json!({}))?;

    check_eq!(
        ids(&out, "survivors").into_iter().collect::<BTreeSet<_>>(),
        units,
        "{mode}: the three duplicates collapse into one unit"
    );
    let unit = survivor(&out, speaks)?;
    if mode == "plan" {
        check_eq!(
            unit["severity"],
            json!("blocking"),
            "the most severe member's severity"
        );
        check_eq!(
            unit["confidence"],
            json!(92),
            "exactly the max confidence: three agreeing dimensions add nothing"
        );
    }
    check_eq!(
        unit["concerns"],
        json!([dims[0], dims[1], dims[2]]),
        "{mode}: the ordered union of member dimensions"
    );
    check_eq!(
        unit["concern"],
        json!(dims[from]),
        "{mode}: the representative's dimension"
    );
    check_eq!(
        unit["mergedFrom"],
        json!(["c0", "c2", "c3"]),
        "{mode}: the member pipeline ids"
    );
    check_eq!(unit["clusterWhy"], json!(WHY), "{mode}: the reply's why");
    let spoken = corpus(mode)[from][0].clone();
    for k in ["what_fails", "why", "recommendation", "quote", "path"] {
        check_eq!(
            unit[k],
            spoken[k],
            "{mode}: {k} is that of the member that speaks for the unit"
        );
    }
    for id in ["solo-1", "solo-2"] {
        let s = survivor(&out, id)?;
        check_eq!(
            s,
            survivor(&baseline, id)?,
            "{mode}: singleton {id} equals the unconsolidated run's"
        );
        for k in ["concerns", "mergedFrom", "clusterWhy"] {
            check!(s.get(k).is_none(), "{mode}: singleton {id} carries {k}");
        }
    }
    let b = &out["budget"];
    check_eq!(
        (
            b["produced"].clone(),
            b["consolidated"].clone(),
            b["collapsed"].clone()
        ),
        (json!(5), json!(3), json!(2)),
        "{mode}: produced stays raw; consolidated/collapsed count units"
    );
    check_eq!(
        b["clustering"],
        json!({ "ran": true, "retried": false, "failedOpen": false, "reason": null }),
        "{mode}: a valid partition"
    );
    check_eq!(
        agent.refuted_ids().into_iter().collect::<BTreeSet<_>>(),
        units,
        "{mode}: the cluster costs one refuter"
    );
    Ok(())
}

#[test]
fn valid_assignment_collapses_duplicates() {
    for mode in MODES {
        run_real(|lib| collapses(lib, mode));
    }
}

fn tie_goes_to_earlier_order(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let findings = [
        vec![f("t-a", "blocking", 90, json!({ "quote": "first" }))],
        vec![f("t-b", "blocking", 90, json!({ "quote": "second" }))],
        vec![],
    ];
    let agent = fleet(
        mode,
        in_mode(mode, findings),
        Consolidator::Reply(json!({ "clusters": [{ "ids": ["c1", "c0"], "why": "same" }] })),
        &[],
        &[],
    );
    let out = run(&mut js, mode, &agent, json!({}))?;
    check_eq!(
        ids(&out, "survivors"),
        vec!["t-a"],
        "{mode}: a confidence tie picks the earlier order"
    );
    check_eq!(
        survivor(&out, "t-a")?["quote"],
        json!("first"),
        "{mode}: the earlier member's narrative"
    );
    check_eq!(
        survivor(&out, "t-a")?["mergedFrom"],
        json!(["c0", "c1"]),
        "{mode}: mergedFrom is in flattened order"
    );
    Ok(())
}

#[test]
fn confidence_tie_picks_the_earlier_member() {
    for mode in MODES {
        run_real(|lib| tie_goes_to_earlier_order(lib, mode));
    }
}

// --- AC: a refuted cluster / a crashed cluster refuter -----------------------------

fn refuted_and_crashed(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let speaks = lead(mode).0;
    let agent = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(merge_x()),
        &[speaks],
        &[],
    );
    let out = run(&mut js, mode, &agent, json!({}))?;
    check_eq!(
        ids(&out, "survivors")
            .into_iter()
            .filter(|id| id.starts_with("x-"))
            .count(),
        0,
        "{mode}: one refuted verdict drops every member of the cluster"
    );

    let agent = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(merge_x()),
        &[],
        &[speaks],
    );
    let out = run(&mut js, mode, &agent, json!({}))?;
    let unit = survivor(&out, speaks)?;
    let ungraded = if mode == "code" {
        unit["disposition"] == json!("could-not-run")
    } else {
        unit["refuterError"] == json!(true) && out["budget"]["refuterErrors"] == json!(1)
    };
    check!(ungraded, "{mode}: it is recorded as not graded: {unit}");
    check_eq!(
        unit["mergedFrom"],
        json!(["c0", "c2", "c3"]),
        "{mode}: a crashed cluster refuter keeps the whole merged unit"
    );
    Ok(())
}

#[test]
fn refuted_cluster_drops_all_and_crashed_cluster_is_kept() {
    for mode in MODES {
        run_real(|lib| refuted_and_crashed(lib, mode));
    }
}

// --- AC: coverage ---------------------------------------------------------------

/// Defect A on three dimensions and B on two, all highest-ranked, plus four
/// distinct lower-ranked defects: nine gating candidates against a budget of
/// five. Orders: c0 a-1, c1 b-1, c2 d-1, c3 d-2 | c4 a-2, c5 b-2, c6 d-3 |
/// c7 a-3, c8 d-4.
fn coverage_corpus() -> [Vec<Value>; 3] {
    let x = |id: &str, c| f(id, "blocking", c, json!({}));
    [
        vec![x("a-1", 99), x("b-1", 98), x("d-1", 80), x("d-2", 80)],
        vec![x("a-2", 99), x("b-2", 98), x("d-3", 80)],
        vec![x("a-3", 99), x("d-4", 80)],
    ]
}

fn defect_of(id: &str) -> String {
    match id.chars().next() {
        Some('a') => "A".into(),
        Some('b') => "B".into(),
        _ => id.to_owned(),
    }
}

fn graded_defects(agent: &Agent) -> BTreeSet<String> {
    agent.refuted_ids().iter().map(|id| defect_of(id)).collect()
}

fn coverage(lib: &Lib) -> Outcome {
    let mode = "plan";
    let mut js = Js::open(lib)?;
    let partition = json!({ "clusters": [
        { "ids": ["c0", "c4", "c7"], "why": "A" }, { "ids": ["c1", "c5"], "why": "B" },
        { "ids": ["c2"], "why": "d" }, { "ids": ["c3"], "why": "d" },
        { "ids": ["c6"], "why": "d" }, { "ids": ["c8"], "why": "d" }
    ]});
    let open = fleet(mode, coverage_corpus(), Consolidator::Null, &[], &[]);
    let open_out = run(&mut js, mode, &open, json!({}))?;
    let merged = fleet(
        mode,
        coverage_corpus(),
        Consolidator::Reply(partition),
        &[],
        &[],
    );
    let merged_out = run(&mut js, mode, &merged, json!({}))?;
    check_eq!(
        (
            open_out["budget"]["hit"].clone(),
            merged_out["budget"]["hit"].clone()
        ),
        (json!(true), json!(true)),
        "both runs exceed the budget"
    );
    let (before, after) = (graded_defects(&open), graded_defects(&merged));
    check!(
        after.len() > before.len(),
        "consolidation grades strictly more distinct defects ({before:?} → {after:?})"
    );
    Ok(())
}

#[test]
fn consolidation_grades_more_distinct_defects_under_the_budget() {
    run_real(coverage);
}

// --- AC: skip below two candidates ------------------------------------------------

fn skip(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let one = f("only", "blocking", 90, json!({}));
    for (why, findings) in [
        ("0 candidates", [vec![], vec![], vec![]]),
        ("1 candidate", [vec![one], vec![], vec![]]),
    ] {
        let agent = fleet(mode, in_mode(mode, findings), Consolidator::Throw, &[], &[]);
        let out = run(&mut js, mode, &agent, json!({}))?;
        check!(
            agent.calls_with("consolidate:").is_empty(),
            "{mode} {why}: no consolidator call: {:?}",
            agent.labels()
        );
        check_eq!(
            out["budget"]["clustering"],
            json!({ "ran": false, "retried": false, "failedOpen": false, "reason": "skipped" }),
            "{mode} {why}: clustering did not run"
        );
    }
    Ok(())
}

#[test]
fn fewer_than_two_candidates_skip_the_consolidator() {
    for mode in MODES {
        run_real(|lib| skip(lib, mode));
    }
}

// --- AC: a plan refuter's prompt stays single-finding ------------------------------------

fn refuter_prompt(lib: &Lib) -> Outcome {
    let mode = "plan";
    let mut js = Js::open(lib)?;
    let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    let context = ctx(mode);
    js.review_ok(mode, &agent, context.clone())?;
    let all_dims = js.get("DIMENSIONS")?[mode].clone();
    let dims = reviewers(mode);
    // Each finding's own dimension and raw finder object.
    let raws: Vec<(&str, Value)> = corpus(mode)
        .iter()
        .zip(dims)
        .flat_map(|(list, d)| list.iter().map(move |f| (d, f.clone())))
        .collect();
    let refuters = agent.calls_with("refute:");
    check_eq!(refuters.len(), 3, "three units graded");
    for call in refuters {
        let Label::Refute { id } = parse_label(&call.label) else {
            return Err(Failure::Check(format!("not a refuter: {}", call.label)));
        };
        let (dim_key, raw) = raws
            .iter()
            .find(|(_, f)| f["id"] == json!(id))
            .ok_or_else(|| Failure::Check(format!("unknown refuted id {id}")))?;
        let dim = all_dims
            .as_array()
            .and_then(|a| a.iter().find(|d| d["key"] == json!(dim_key)))
            .cloned()
            .ok_or_else(|| Failure::Check(format!("no dimension {dim_key}")))?;
        let want = js.call(
            "refutePrompt",
            vec![json!(mode), dim, raw.clone(), context.clone()],
        )?;
        check_eq!(
            json!(call.prompt),
            want,
            "{id}'s refuter prompt is the representative's single-finding prompt"
        );
    }
    Ok(())
}

#[test]
fn refuter_prompt_is_the_representatives_single_finding_prompt() {
    run_real(refuter_prompt);
}

// --- AC: what the consolidator is shown ---------------------------------------------

/// The fields a consolidator row carries besides `id`, in the order the pipeline
/// hands them over. Everything else a finder emits (its own `id`, `confidence`,
/// `quote`, `recommendation`) stays out of the consolidator's input.
const ROW_FIELDS: [&str; 8] = [
    "concern",
    "kind",
    "severity",
    "location",
    "path",
    "what_fails",
    "why",
    "category",
];

/// A corpus whose findings each carry a different subset of the row fields,
/// including a finder-set `concern`, `null` fields, and fields that must not
/// reach the consolidator. Orders: c0 `p-a`, c1 `p-b` (dim 0); c2 `p-c`
/// (dim 1); c3 `p-d`, c4 `p-e` (dim 2).
fn prompt_corpus(mode: &str) -> [Vec<Value>; 3] {
    let findings = [
        vec![
            f(
                "p-a",
                "blocking",
                90,
                json!({ "location": "src/a.rs:12", "path": "src/a.rs", "why": "why-a",
                        "category": "null-handling", "quote": "qa", "recommendation": "rec-a" }),
            ),
            f(
                "p-b",
                "concern",
                70,
                json!({ "category": null, "path": null }),
            ),
        ],
        vec![f(
            "p-c",
            "suggestion",
            60,
            json!({ "concern": "finder-set", "location": "docs/x.md", "category": "docs" }),
        )],
        vec![
            f("p-d", "concern", 80, json!({ "why": "why-d" })),
            f(
                "p-e",
                "blocking",
                95,
                json!({ "path": "src/e.rs", "category": "perf" }),
            ),
        ],
    ];
    in_mode(mode, findings)
}

/// Each finding of `corpus` with its flattened order and dimension key.
fn flattened(mode: &str, corpus: &[Vec<Value>; 3]) -> Vec<(usize, &'static str, Value)> {
    corpus
        .iter()
        .zip(reviewers(mode))
        .flat_map(|(list, d)| list.iter().map(move |f| (d, f.clone())))
        .enumerate()
        .map(|(order, (d, f))| (order, d, f))
        .collect()
}

/// The row the consolidator must see for one finding, built from the data:
/// pipeline id `c<order>`, `concern` defaulted to the dimension key, and each
/// other row field only when the finder set it to a non-null value.
fn expected_row(order: usize, dim: &str, raw: &Value) -> Value {
    let mut row = json!({ "id": format!("c{order}") });
    for k in ROW_FIELDS {
        let v = match raw.get(k) {
            Some(v) if !v.is_null() => v.clone(),
            _ if k == "concern" => json!(dim),
            _ => continue,
        };
        row[k] = v;
    }
    row
}

/// The JSON rows a consolidator prompt carries: its final paragraph.
fn prompt_rows(prompt: &str) -> Result<Value, Failure> {
    let (_, payload) = prompt
        .rsplit_once("\n\n")
        .ok_or_else(|| Failure::Check(format!("no payload paragraph: {prompt}")))?;
    serde_json::from_str(payload)
        .map_err(|e| Failure::Check(format!("payload is not JSON ({e}): {payload}")))
}

fn consolidator_input(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let corpus = prompt_corpus(mode);
    let rows = flattened(mode, &corpus);
    let agent = fleet(
        mode,
        corpus.clone(),
        Consolidator::NullThen(singletons()),
        &[],
        &[],
    );
    run(&mut js, mode, &agent, json!({}))?;
    let calls = agent.calls_with("consolidate:");
    check_eq!(calls.len(), 2, "{mode}: the first call and its retry");

    let want_rows: Vec<Value> = rows
        .iter()
        .map(|(order, dim, raw)| expected_row(*order, dim, raw))
        .collect();
    let candidates: Vec<Value> = rows
        .iter()
        .map(|(order, dim, raw)| {
            let mut finding = raw.clone();
            finding["concern"] = raw
                .get("concern")
                .filter(|v| !v.is_null())
                .cloned()
                .unwrap_or_else(|| json!(dim));
            json!({ "order": order, "finding": finding })
        })
        .collect();
    let want_prompt = js.call("consolidatePrompt", vec![json!(mode), json!(candidates)])?;
    let hygiene = js.get("INJECTION_HYGIENE")?;
    let hygiene = hygiene
        .as_str()
        .ok_or_else(|| Failure::Check(format!("INJECTION_HYGIENE is not a string: {hygiene}")))?
        .to_owned();
    let schema = js.get("CONSOLIDATION_SCHEMA")?;

    for call in &calls {
        let label = &call.label;
        check_eq!(
            json!(call.prompt),
            want_prompt,
            "{mode} {label}: the prompt is consolidatePrompt over the run's candidates"
        );
        check_eq!(
            prompt_rows(&call.prompt)?,
            json!(want_rows),
            "{mode} {label}: one row per candidate — pipeline id c<order>, its fields, absent and null fields omitted"
        );
        check!(
            call.prompt.contains(&hygiene),
            "{mode} {label}: the prompt carries the injection-hygiene paragraph"
        );
        check_eq!(
            call.opts["schema"],
            schema,
            "{mode} {label}: the call is forced to the consolidation schema"
        );
    }
    check_eq!(
        (
            schema["required"].clone(),
            schema["properties"]["clusters"]["items"]["required"].clone()
        ),
        (json!(["clusters"]), json!(["ids", "why"])),
        "{mode}: the schema asks for clusters of ids, each with a why"
    );
    Ok(())
}

#[test]
fn consolidator_is_shown_each_candidates_row_under_its_schema() {
    for mode in MODES {
        run_real(|lib| consolidator_input(lib, mode));
    }
}

// --- AC: determinism ----------------------------------------------------------------

fn determinism(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let mut outs = Vec::new();
    for _ in 0..2 {
        let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
        outs.push(run(&mut js, mode, &agent, json!({}))?);
    }
    check_eq!(
        outs[0],
        outs[1],
        "{mode}: the same assignment gives the same result"
    );
    Ok(())
}

#[test]
fn same_assignment_gives_equal_results() {
    for mode in MODES {
        run_real(|lib| determinism(lib, mode));
    }
}

// --- AC: model and effort -----------------------------------------------------------

fn model_and_effort(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    run(
        &mut js,
        mode,
        &agent,
        json!({ "consolidateModel": "m-consolidate", "consolidateEffort": "xhigh" }),
    )?;
    let calls = agent.calls_with("consolidate:");
    check_eq!(calls.len(), 1, "{mode}: one consolidator call");
    check_eq!(
        (
            calls[0].opts["model"].clone(),
            calls[0].opts["effort"].clone()
        ),
        (json!("m-consolidate"), json!("xhigh")),
        "{mode}: the consolidator carries consolidateModel/consolidateEffort"
    );
    check!(
        calls[0].opts.get("agentType").is_none(),
        "{mode}: the consolidator is a judgment site, not a mechanical agent"
    );

    for extra in [
        json!({ "consolidateModel": "m-consolidate" }),
        json!({ "consolidateModel": "m-consolidate", "consolidateEffort": "" }),
        json!({ "consolidateModel": "m-consolidate", "consolidateEffort": null }),
    ] {
        let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
        run(&mut js, mode, &agent, extra.clone())?;
        let calls = agent.calls_with("consolidate:");
        check_eq!(calls.len(), 1, "{mode} {extra}: one consolidator call");
        check_eq!(
            calls[0].opts["model"],
            json!("m-consolidate"),
            "{mode} {extra}: model"
        );
        check!(
            calls[0].opts.get("effort").is_none(),
            "{mode} {extra}: no effort key: {}",
            calls[0].opts
        );
    }

    let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    let result = js.review(
        mode,
        &agent,
        ctx_with(mode, json!({ "consolidateEffort": "turbo" })),
    )?;
    check!(
        result.as_ref().is_err_and(|e| e.message.contains("turbo")),
        "{mode}: an invalid consolidateEffort is refused naming the value: {result:?}"
    );
    check!(
        agent.calls().is_empty(),
        "{mode}: refused before any agent is dispatched: {:?}",
        agent.labels()
    );
    Ok(())
}

#[test]
fn consolidator_carries_its_model_and_effort() {
    for mode in MODES {
        run_real(|lib| model_and_effort(lib, mode));
    }
}

// --- Phase 4: a merged unit is legible downstream ------------------------------------

/// The survivors a run returned, with each one's quote/path removed so the
/// persist ladder lands a whole-document comment on the seeded task (the
/// corpus quotes are not in its body).
fn unanchored(out: &Value) -> Value {
    let list = out["survivors"].as_array().cloned().unwrap_or_default();
    json!(
        list.into_iter()
            .map(|mut s| {
                if let Some(o) = s.as_object_mut() {
                    o.remove("quote");
                    o.remove("path");
                }
                s
            })
            .collect::<Vec<_>>()
    )
}

/// `survivors` with every consolidation field removed — what the same
/// findings look like to a run with no consolidator.
fn without_consolidation(survivors: &Value) -> Value {
    let list = survivors.as_array().cloned().unwrap_or_default();
    json!(
        list.into_iter()
            .map(|mut s| {
                if let Some(o) = s.as_object_mut() {
                    for k in ["concerns", "mergedFrom", "clusterWhy"] {
                        o.remove(k);
                    }
                }
                s
            })
            .collect::<Vec<_>>()
    )
}

fn persist_cmds(js: &mut Js, mode: &str, survivors: &Value) -> Result<Value, Failure> {
    js.call(
        "persistReviewCommands",
        vec![
            json!({ "mode": mode, "outcome": "rework", "survivors": survivors }),
            json!("task/persist-target"),
            json!({ "rdmBin": rdm_bin(), "project": PERSIST_PROJECT }),
        ],
    )
}

fn merged_persists(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let dims = reviewers(mode);
    let (speaks, from) = lead(mode);
    let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    let out = run(&mut js, mode, &agent, json!({}))?;
    let survivors = unanchored(&out);

    let repo = seeded()?;
    let script = ladder(&mut js, mode, "rework", survivors, "task/persist-target")?;
    let id = land(&repo, &script, &format!("merged-{mode}"))?;
    let review = repo.review(PERSIST_PROJECT, &id)?;
    let mut merged = None;
    for c in persisted_comments(&review) {
        let h = js.call("parseCommentHeader", vec![c["body"].clone()])?;
        if h["findingId"] == json!(speaks) {
            merged = Some((c, h));
        }
    }
    let (comment, header) = merged.ok_or_else(|| {
        Failure::Check(format!(
            "{mode}: no persisted comment parses to finding-id {speaks}: {review}"
        ))
    })?;
    check_eq!(
        header["dimension"],
        json!(dims[from]),
        "{mode}: the header keeps the representative's dimension"
    );
    let body = comment["body"].as_str().unwrap_or_default();
    for needle in dims.iter().copied().chain(["c0", "c2", "c3", WHY]) {
        check!(
            body.contains(needle),
            "{mode}: the merged comment names {needle}: {body:?}"
        );
    }
    Ok(())
}

#[test]
fn merged_survivor_persists_its_dimensions_members_and_reason() {
    for mode in MODES {
        run_real(|lib| merged_persists(lib, mode));
    }
}

fn singletons_unchanged(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    // Fail-open and an all-singleton partition: nothing merged, so the
    // persist commands equal those built with no consolidation fields at all.
    for (why, reply) in [
        ("fail-open", Consolidator::Null),
        ("all singletons", Consolidator::Reply(singletons())),
    ] {
        let agent = fleet(mode, corpus(mode), reply, &[], &[]);
        let out = run(&mut js, mode, &agent, json!({}))?;
        check_eq!(
            persist_cmds(&mut js, mode, &out["survivors"])?,
            persist_cmds(&mut js, mode, &without_consolidation(&out["survivors"]))?,
            "{mode} {why}: persist commands equal a no-consolidator run's"
        );
    }
    // Mixed: in a run with one merged unit, each singleton's comment body is
    // the body the unconsolidated run gives the same finding.
    let single = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(singletons()),
        &[],
        &[],
    );
    let baseline = run(&mut js, mode, &single, json!({}))?;
    let agent = fleet(mode, corpus(mode), Consolidator::Reply(merge_x()), &[], &[]);
    let out = run(&mut js, mode, &agent, json!({}))?;
    for id in ["solo-1", "solo-2"] {
        check_eq!(
            js.call("formatCommentBody", vec![survivor(&out, id)?])?,
            js.call("formatCommentBody", vec![survivor(&baseline, id)?])?,
            "{mode}: singleton {id}'s body is unchanged beside a merged unit"
        );
    }
    let unit = survivor(&out, lead(mode).0)?;
    check!(
        js.call("formatCommentBody", vec![unit.clone()])?
            != js.call(
                "formatCommentBody",
                vec![without_consolidation(&json!([unit]))[0].clone()]
            )?,
        "{mode}: the merged unit's body differs from its unconsolidated form"
    );
    Ok(())
}

#[test]
fn singleton_persist_commands_are_unchanged() {
    for mode in MODES {
        run_real(|lib| singletons_unchanged(lib, mode));
    }
}

/// A code-mode fleet for the standalone engine: the `ac` finder reports one
/// PASS row, `correctness`/`tests`/`architecture` report [`corpus`], refuters
/// never refute, and the consolidator answers `consolidator`.
fn engine_fleet(consolidator: Option<Value>) -> Agent {
    let dims = reviewers("code");
    let findings = corpus("code");
    Agent::scripted(move |call: &AgentCall| match parse_label(&call.label) {
        Label::Find { dim, .. } if dim == "ac" => Reply::Value(json!({
            "ac": [{ "criterion": "AC1", "status": "PASS", "evidence": "covered" }],
            "findings": []
        })),
        Label::Find { dim, .. } => {
            let i = dims.iter().position(|d| *d == dim);
            Reply::Value(json!({ "findings": i.map_or_else(Vec::new, |i| findings[i].clone()) }))
        }
        Label::Refute { .. } => bundle_reply(&json!({}), call),
        Label::Consolidate { .. } => consolidator.clone().map_or(Reply::Null, Reply::Value),
        Label::CrossFind { .. } | Label::Other => {
            Reply::Throw(format!("unexpected label: {}", call.label))
        }
    })
}

fn engine_budget(lib: &Lib) -> Outcome {
    let sha = |c: char| std::iter::repeat_n(c, 40).collect::<String>();
    let base = json!({
        "mode": "code", "rdmBin": rdm_bin(), "project": "p",
        "source": "/nonexistent/checkout", "base": sha('a'), "expectedHead": sha('b'),
        "expectedBranch": "roadmap/widget",
        "reviewers": ["ac", "correctness", "tests", "architecture"],
    });
    for item in [
        json!({ "roadmap": "widget", "phase": "phase-1-foo" }),
        json!({ "task": "widget-task" }),
    ] {
        let mut args = base.clone();
        for (k, v) in item.as_object().into_iter().flatten() {
            args[k] = v.clone();
        }

        let agent = engine_fleet(Some(merge_x()));
        let r = run_driver(lib, REVIEW_ENGINE, args.clone(), &agent)?.map_err(Failure::Js)?;
        let b = &r["reviewBudget"];
        check_eq!(
            (b["consolidated"].clone(), b["collapsed"].clone()),
            (json!(3), json!(2)),
            "{item}: the OUTCOME carries the round's consolidation counts"
        );
        check_eq!(
            b["collapsed"].as_i64(),
            Some(b["produced"].as_i64().unwrap_or(0) - b["consolidated"].as_i64().unwrap_or(0)),
            "{item}: collapsed = produced - consolidated"
        );
        check_eq!(
            (
                b["everFailedOpen"].clone(),
                b["clustering"]["failedOpen"].clone()
            ),
            (json!(false), json!(false)),
            "{item}: a clean consolidation never reads as failed open"
        );

        let agent = engine_fleet(None);
        let r = run_driver(lib, REVIEW_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        let b = &r["reviewBudget"];
        check_eq!(
            consolidate_labels(&agent).len(),
            2,
            "{item}: the consolidator failed both attempts"
        );
        check_eq!(
            (
                b["everFailedOpen"].clone(),
                b["clustering"]["failedOpen"].clone()
            ),
            (json!(true), json!(true)),
            "{item}: a fail-open round is flagged in the OUTCOME"
        );
        check_eq!(
            (b["consolidated"].clone(), b["collapsed"].clone()),
            (b["produced"].clone(), json!(0)),
            "{item}: nothing collapsed when the consolidator failed open"
        );
    }
    Ok(())
}

#[test]
fn engine_outcome_carries_consolidation_in_review_budget() {
    run_real(engine_budget);
}

fn round(produced: i64, consolidated: i64, failed_open: bool) -> Value {
    json!({
        "max": 5, "produced": produced, "consolidated": consolidated,
        "collapsed": produced - consolidated, "gating": consolidated, "graded": consolidated,
        "passedThroughNonGating": 0, "passedThroughBudget": 0, "refuterErrors": 0, "hit": false,
        "clustering": { "ran": true, "retried": failed_open, "failedOpen": failed_open,
                        "reason": if failed_open { json!("null") } else { Value::Null } }
    })
}

fn budget_across_rounds(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let failed = round(4, 4, true);
    let clean = round(5, 3, false);
    for (why, code, plan) in [
        (
            "code fail-open then clean",
            json!([failed, clean]),
            Value::Null,
        ),
        (
            "plan fail-open, clean code",
            json!([clean]),
            json!([failed]),
        ),
    ] {
        let b = js.call("buildReviewBudget", vec![code, plan])?;
        check_eq!(
            b["everFailedOpen"],
            json!(true),
            "{why}: an earlier fail-open stays visible"
        );
        check_eq!(
            (
                b["consolidated"].clone(),
                b["collapsed"].clone(),
                b["clustering"].clone()
            ),
            (json!(3), json!(2), clean["clustering"].clone()),
            "{why}: counts come from the last round"
        );
    }
    let legacy =
        json!({ "max": 5, "produced": 4, "graded": 4, "passedThroughBudget": 0, "hit": false });
    let b = js.call("buildReviewBudget", vec![json!([legacy]), Value::Null])?;
    check_eq!(
        (
            b["consolidated"].clone(),
            b["collapsed"].clone(),
            b["clustering"].clone(),
            b["everFailedOpen"].clone()
        ),
        (json!(4), json!(0), Value::Null, json!(false)),
        "a pre-consolidation round reports defined, neutral fields"
    );
    Ok(())
}

#[test]
fn review_budget_carries_consolidation_across_rounds() {
    run_real(budget_across_rounds);
}

fn summary_clause(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let mut clause = |rounds: Value| -> Result<String, Failure> {
        let b = js.call("buildReviewBudget", vec![rounds, Value::Null])?;
        let c = js.call("consolidationSummaryClause", vec![b])?;
        Ok(c.as_str().unwrap_or_default().to_owned())
    };
    let legacy =
        json!({ "max": 5, "produced": 4, "graded": 4, "passedThroughBudget": 0, "hit": false });
    check_eq!(
        clause(json!([legacy]))?,
        "",
        "a pre-consolidation round adds nothing"
    );
    check_eq!(
        clause(json!([round(4, 4, false)]))?,
        "",
        "a clean run with nothing collapsed adds nothing"
    );
    let collapsed = clause(json!([round(5, 3, false)]))?;
    let mut hostile = round(4, 4, true);
    hostile["clustering"]["reason"] = json!("it's \"$HOME\" `x`");
    let failed = clause(json!([hostile]))?;
    check!(!collapsed.is_empty(), "a collapse is named");
    check!(!failed.is_empty(), "a fail-open is named");
    check!(
        collapsed != failed,
        "a fail-open reads differently from a collapse: {collapsed:?} / {failed:?}"
    );
    for c in [&collapsed, &failed] {
        check!(
            !c.contains(['\'', '"', '$', '`']),
            "the clause is shell-safe: {c:?}"
        );
    }
    Ok(())
}

#[test]
fn consolidation_summary_clause_names_collapse_and_fail_open() {
    run_real(summary_clause);
}

// --- A cluster of plan findings with a downgraded member ---------------------------

/// The `n`-th of three citations of a premise.
fn citation(n: u8) -> Value {
    json!({ "document": "docs/guidance/trust.md", "anchor": format!("TRUST-{n}") })
}

/// A finding's extra keys: the `n`-th citation.
fn cited(n: u8) -> Value {
    json!({ "premise": citation(n) })
}

/// One defect seen by all three reviewers, one cluster.
fn cited_cluster(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let all =
        Consolidator::Reply(json!({ "clusters": [{ "ids": ["c0", "c1", "c2"], "why": WHY }] }));
    // The cited member is both the most severe and the most confident.
    let mut trusted = f("cited", "blocking", 95, cited(1));
    trusted["assumed_attacker"] = json!("a trusted caller");
    let mixed = [
        vec![trusted.clone()],
        vec![f("minor", "concern", 75, json!({}))],
        vec![f("minor-too", "suggestion", 80, json!({}))],
    ];
    let agent = fleet("plan", mixed, all.clone(), &[], &[]);
    let out = run(&mut js, "plan", &agent, json!({}))?;
    check_eq!(ids(&out, "survivors"), vec!["minor-too"], "one unit");
    let unit = survivor(&out, "minor-too")?;
    check!(
        unit.get("premise").is_none(),
        "one member's citation does not speak for the others: {unit}"
    );
    check_eq!(
        (unit["severity"].clone(), unit["confidence"].clone()),
        (json!("concern"), json!(80)),
        "severity and confidence come from the members that gate"
    );
    check_eq!(
        unit["mergedFrom"],
        json!(["c0", "c1", "c2"]),
        "every member is listed"
    );
    check_eq!(
        unit["assumed_attacker"],
        json!("a trusted caller"),
        "the one attacker named"
    );
    check_eq!(
        js.call(
            "hasBlocking",
            vec![out["survivors"].clone(), json!("large")]
        )?,
        json!(true),
        "the unit still gates"
    );
    check_eq!(agent.refuted_ids(), vec!["minor-too"], "and is graded");

    let every = [
        vec![trusted],
        vec![f("also", "concern", 75, cited(2))],
        vec![f("third", "blocking", 80, cited(3))],
    ];
    let agent = fleet("plan", every, all, &[], &[]);
    let out = run(&mut js, "plan", &agent, json!({}))?;
    let unit = survivor(&out, "cited")?;
    check_eq!(
        unit["premise"],
        citation(1),
        "cited by every member, the unit carries the representative's citation"
    );
    check!(agent.refuted_ids().is_empty(), "and takes no refuter");
    Ok(())
}

#[test]
fn a_cited_member_has_no_say_while_another_member_can_gate() {
    run_real(cited_cluster);
}

/// `findings`, each from a reviewer of its own, as one cluster: the run and
/// its agent.
fn clustered(js: &mut Js, findings: [Option<Value>; 3]) -> Result<(Value, Agent), Failure> {
    let ids: Vec<String> = (0..findings.iter().flatten().count())
        .map(|n| format!("c{n}"))
        .collect();
    let agent = fleet(
        "plan",
        findings.map(|f| f.into_iter().collect()),
        Consolidator::Reply(json!({ "clusters": [{ "ids": ids, "why": WHY }] })),
        &[],
        &[],
    );
    let out = run(js, "plan", &agent, json!({}))?;
    Ok((out, agent))
}

/// The confidence floor reads the finding's own confidence, so a duplicate
/// below it is dropped whatever its refuter answers (90, in this fleet).
fn cited_survives(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let trusted = f("cited", "blocking", 95, cited(1));
    for severity in ["suggestion", "concern", "blocking", "unheard-of"] {
        let weak = f("weak", severity, 55, json!({}));
        let (alone, _) = clustered(&mut js, [None, Some(weak.clone()), None])?;
        check_eq!(
            alone["survivors"],
            json!([]),
            "the {severity} alone does not survive"
        );
        let (out, _) = clustered(&mut js, [Some(trusted.clone()), Some(weak), None])?;
        check_eq!(
            ids(&out, "survivors"),
            vec!["cited"],
            "merged with a {severity}, the cited finding survives"
        );
        let unit = survivor(&out, "cited")?;
        check_eq!(
            (
                unit["premise"].clone(),
                unit["severity"].clone(),
                unit["confidence"].clone(),
                unit["mergedFrom"].clone()
            ),
            (
                citation(1),
                json!("blocking"),
                json!(95),
                json!(["c0", "c1"])
            ),
            "with its citation, naming the {severity} member"
        );
        check_eq!(
            js.call(
                "hasBlocking",
                vec![out["survivors"].clone(), json!("large")]
            )?,
            json!(false),
            "and does not gate"
        );
    }
    Ok(())
}

#[test]
fn a_cited_finding_outlives_a_duplicate_that_could_not_survive() {
    run_real(cited_survives);
}

/// The two uncited members gate only together: the blocker is below the
/// confidence floor and the member that reaches it is a suggestion.
fn gate_kept(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let trusted = f("cited", "blocking", 95, cited(1));
    let blocker = f("blocker", "blocking", 55, json!({}));
    let sure = f("sure", "suggestion", 80, json!({}));
    for (what, first) in [("without", None), ("with", Some(trusted))] {
        let (out, agent) = clustered(&mut js, [first, Some(blocker.clone()), Some(sure.clone())])?;
        let unit = survivor(&out, "sure")?;
        check_eq!(
            (
                unit["severity"].clone(),
                unit["confidence"].clone(),
                unit.get("premise").is_none()
            ),
            (json!("blocking"), json!(80), true),
            "{what} a cited duplicate, the unit of the uncited members"
        );
        check_eq!(
            agent.refuted_ids(),
            vec!["sure"],
            "{what} one, it is graded"
        );
        check_eq!(
            js.call(
                "hasBlocking",
                vec![out["survivors"].clone(), json!("small")]
            )?,
            json!(true),
            "{what} one, it gates"
        );
    }
    Ok(())
}

#[test]
fn a_cited_duplicate_takes_no_gating_power_from_the_others() {
    run_real(gate_kept);
}
