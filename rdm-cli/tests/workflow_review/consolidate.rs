//! The semantic consolidator: one agent between the finder barrier and the
//! refuters that clusters duplicate findings, so a duplicate is checked once
//! instead of N times.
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
    Agent, AgentCall, Failure, Js, Label, Lib, Outcome, REVIEW_ENGINE, Reply, bundle_reply,
    contradiction, defect, demonstrated, find, ids, listed, merge, parse_label, run_driver,
    run_real,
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
/// a refuter confirms every finding except the ids in `refuted`, or throws when
/// its bundle holds an id in `crash`; the consolidator answers `consolidator`.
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
            let mut reply = json!({ "findings": i.map_or_else(Vec::new, |i| findings[i].clone()) });
            if dim == "acceptance-criteria" {
                reply["ac"] = json!([]);
            }
            Reply::Value(reply)
        }
        Label::Refute { .. } => {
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

/// What a finding says, whatever its mode, plus `extra`.
fn f(id: &str, extra: Value) -> Value {
    merge(&[
        json!({ "id": id, "what_fails": format!("{id} fails") }),
        extra,
    ])
}

/// `findings` as the reviewers of `mode` report them: each a defect of its
/// own, whose concern its reviewer gives it unless the finding names one.
fn in_mode(mode: &str, findings: [Vec<Value>; 3]) -> [Vec<Value>; 3] {
    findings.map(|list| {
        list.into_iter()
            .map(|f| {
                let id = f["id"].as_str().unwrap_or_default().to_owned();
                let own_concern = f.get("concern").is_some();
                let mut found = if mode == "code" {
                    defect(&id, f)
                } else {
                    contradiction(&id, f)
                };
                if let Some(o) = found.as_object_mut().filter(|_| !own_concern) {
                    o.remove("concern");
                }
                found
            })
            .collect()
    })
}

/// The member of the duplicates of [`corpus`] that speaks for them: the first.
const LEAD: &str = "x-a";

/// The duplicate corpus. Orders: c0 `x-a`, c1 `solo-1` (dim 0); c2 `x-b`
/// (dim 1); c3 `x-c`, c4 `solo-2` (dim 2). `x-a`/`x-b`/`x-c` are one defect
/// seen by three dimensions, each in its own words.
fn corpus(mode: &str) -> [Vec<Value>; 3] {
    let x = |n: &str| {
        f(
            &format!("x-{n}"),
            json!({ "quote": format!("q{n}"), "path": format!("{n}.rs"),
                    "why": format!("why-{n}"), "recommendation": format!("rec-{n}") }),
        )
    };
    let findings = [
        vec![x("a"), f("solo-1", json!({}))],
        vec![x("b")],
        vec![x("c"), f("solo-2", json!({}))],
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
        baseline["consolidation"]["clustering"],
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
        let b = &out["consolidation"];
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
            (b["units"].clone(), b["collapsed"].clone()),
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
        let b = &out["consolidation"];
        check_eq!(
            b["clustering"],
            json!({ "ran": true, "retried": true, "failedOpen": false, "reason": null }),
            "{mode} {why}: the retry's partition is used"
        );
        check_eq!(
            (b["units"].clone(), b["collapsed"].clone()),
            (json!(3), json!(2)),
            "{mode} {why}: the three duplicates collapse"
        );
        check_eq!(
            survivor(&out, LEAD)?,
            survivor(&merged, LEAD)?,
            "{mode} {why}: the merged unit equals a first-try merge's"
        );
        check_eq!(
            survivor(&out, LEAD)?["mergedFrom"],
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
            out["consolidation"]["clustering"],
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

/// `finding` without the list of what its refuter call also carried, which
/// names the units of the run and not the finding.
fn alone(mut finding: Value) -> Value {
    if let Some(o) = finding.as_object_mut() {
        o.remove("checkedWith");
    }
    finding
}

// --- AC: a valid assignment collapses ---------------------------------------------

fn collapses(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let dims = reviewers(mode);
    let units: BTreeSet<String> = ["solo-1", "solo-2", LEAD]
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
    let unit = survivor(&out, LEAD)?;
    check_eq!(
        unit["concerns"],
        json!([dims[0], dims[1], dims[2]]),
        "{mode}: the ordered union of member dimensions"
    );
    check_eq!(
        unit["concern"],
        json!(dims[0]),
        "{mode}: the representative's dimension"
    );
    check_eq!(
        unit["mergedFrom"],
        json!(["c0", "c2", "c3"]),
        "{mode}: the member pipeline ids"
    );
    check_eq!(unit["clusterWhy"], json!(WHY), "{mode}: the reply's why");
    let spoken = corpus(mode)[0][0].clone();
    for k in ["what_fails", "why", "recommendation", "places"] {
        check_eq!(
            unit[k],
            spoken[k],
            "{mode}: {k} is that of the member that speaks for the unit"
        );
    }
    for id in ["solo-1", "solo-2"] {
        let s = survivor(&out, id)?;
        check_eq!(
            alone(s.clone()),
            alone(survivor(&baseline, id)?),
            "{mode}: singleton {id} equals the unconsolidated run's"
        );
        for k in ["concerns", "mergedFrom", "clusterWhy"] {
            check!(s.get(k).is_none(), "{mode}: singleton {id} carries {k}");
        }
    }
    let b = &out["consolidation"];
    check_eq!(
        (
            b["produced"].clone(),
            b["units"].clone(),
            b["collapsed"].clone()
        ),
        (json!(5), json!(3), json!(2)),
        "{mode}: produced stays raw; units/collapsed count units"
    );
    check_eq!(
        b["clustering"],
        json!({ "ran": true, "retried": false, "failedOpen": false, "reason": null }),
        "{mode}: a valid partition"
    );
    check_eq!(
        agent.refuted_ids().into_iter().collect::<BTreeSet<_>>(),
        units,
        "{mode}: the cluster is checked once"
    );
    Ok(())
}

#[test]
fn valid_assignment_collapses_duplicates() {
    for mode in MODES {
        run_real(|lib| collapses(lib, mode));
    }
}

fn earliest_speaks(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let findings = [
        vec![f("t-a", json!({ "why": "first" }))],
        vec![f("t-b", json!({ "why": "second" }))],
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
        "{mode}: the earlier member speaks for the unit"
    );
    check_eq!(
        survivor(&out, "t-a")?["why"],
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
fn the_earliest_member_speaks_for_its_unit() {
    for mode in MODES {
        run_real(|lib| earliest_speaks(lib, mode));
    }
}

// --- AC: a refuted cluster / a crashed cluster refuter -----------------------------

fn refuted_and_crashed(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let agent = fleet(
        mode,
        corpus(mode),
        Consolidator::Reply(merge_x()),
        &[LEAD],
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
        &[LEAD],
    );
    let out = run(&mut js, mode, &agent, json!({}))?;
    let unit = survivor(&out, LEAD)?;
    check_eq!(
        unit["disposition"],
        json!("could-not-run"),
        "{mode}: it is recorded as not checked"
    );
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

// --- AC: skip below two candidates ------------------------------------------------

fn skip(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let one = f("only", json!({}));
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
            out["consolidation"]["clustering"],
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

// --- AC: what the consolidator is shown ---------------------------------------------

/// The fields a consolidator row carries besides `id`, in the order the pipeline
/// hands them over. Everything else a finder emits (its own `id`,
/// `quote`, `recommendation`) stays out of the consolidator's input.
const ROW_FIELDS: [&str; 7] = [
    "concern",
    "kind",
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
                json!({ "location": "src/a.rs:12", "path": "src/a.rs", "why": "why-a",
                        "category": "null-handling", "quote": "qa", "recommendation": "rec-a" }),
            ),
            f("p-b", json!({ "category": null, "path": null })),
        ],
        vec![f(
            "p-c",
            json!({ "concern": "finder-set", "location": "docs/x.md", "category": "docs" }),
        )],
        vec![
            f("p-d", json!({ "why": "why-d" })),
            f("p-e", json!({ "path": "src/e.rs", "category": "perf" })),
        ],
    ];
    in_mode(mode, findings)
}

/// Each finding of `corpus` with its flattened order and dimension key, as the
/// pipeline takes it in: a plan finding has no place of its own but its lines.
fn flattened(mode: &str, corpus: &[Vec<Value>; 3]) -> Vec<(usize, &'static str, Value)> {
    corpus
        .iter()
        .zip(reviewers(mode))
        .flat_map(|(list, d)| list.iter().map(move |f| (d, f.clone())))
        .enumerate()
        .map(|(order, (d, mut f))| {
            if let Some(o) = f.as_object_mut().filter(|_| mode == "plan") {
                o.remove("path");
            }
            (order, d, f)
        })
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
        if h["findingId"] == json!(LEAD) {
            merged = Some((c, h));
        }
    }
    let (comment, header) = merged.ok_or_else(|| {
        Failure::Check(format!(
            "{mode}: no persisted comment parses to finding-id {LEAD}: {review}"
        ))
    })?;
    check_eq!(
        header["dimension"],
        json!(dims[0]),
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
            js.call("formatCommentBody", vec![alone(survivor(&out, id)?)])?,
            js.call("formatCommentBody", vec![alone(survivor(&baseline, id)?)])?,
            "{mode}: singleton {id}'s body is unchanged beside a merged unit"
        );
    }
    let unit = survivor(&out, LEAD)?;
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
/// demonstrated row, `correctness`/`tests`/`architecture` report [`corpus`], refuters
/// never refute, and the consolidator answers `consolidator`.
fn engine_fleet(consolidator: Option<Value>) -> Agent {
    let dims = reviewers("code");
    let findings = corpus("code");
    Agent::scripted(move |call: &AgentCall| match parse_label(&call.label) {
        Label::Find { dim, .. } if dim == "ac" => Reply::Value(json!({
            "ac": [demonstrated("AC1")],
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

fn engine_consolidation(lib: &Lib) -> Outcome {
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
        let b = &r["reviewConsolidation"];
        check_eq!(
            (b["units"].clone(), b["collapsed"].clone()),
            (json!(3), json!(2)),
            "{item}: the OUTCOME carries the round's consolidation counts"
        );
        check_eq!(
            b["collapsed"].as_i64(),
            Some(b["produced"].as_i64().unwrap_or(0) - b["units"].as_i64().unwrap_or(0)),
            "{item}: collapsed = produced - consolidated"
        );
        check_eq!(
            b["clustering"]["failedOpen"],
            json!(false),
            "{item}: a clean consolidation never reads as failed open"
        );

        let agent = engine_fleet(None);
        let r = run_driver(lib, REVIEW_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        let b = &r["reviewConsolidation"];
        check_eq!(
            consolidate_labels(&agent).len(),
            2,
            "{item}: the consolidator failed both attempts"
        );
        check_eq!(
            b["clustering"]["failedOpen"],
            json!(true),
            "{item}: a fail-open round is flagged in the OUTCOME"
        );
        check_eq!(
            (b["units"].clone(), b["collapsed"].clone()),
            (b["produced"].clone(), json!(0)),
            "{item}: nothing collapsed when the consolidator failed open"
        );
    }
    Ok(())
}

#[test]
fn engine_outcome_carries_its_consolidation() {
    run_real(engine_consolidation);
}

fn round(produced: i64, units: i64, failed_open: bool) -> Value {
    json!({
        "produced": produced, "units": units, "collapsed": produced - units,
        "clustering": { "ran": true, "retried": failed_open, "failedOpen": failed_open,
                        "reason": if failed_open { json!("null") } else { Value::Null } }
    })
}

fn summary_clause(lib: &Lib) -> Outcome {
    let mut js = Js::open(lib)?;
    let mut clause = |consolidation: Value| -> Result<String, Failure> {
        let c = js.call("consolidationSummaryClause", vec![consolidation])?;
        Ok(c.as_str().unwrap_or_default().to_owned())
    };
    check_eq!(
        clause(Value::Null)?,
        "",
        "a review that states nothing adds nothing"
    );
    check_eq!(
        clause(round(4, 4, false))?,
        "",
        "a clean run with nothing collapsed adds nothing"
    );
    let collapsed = clause(round(5, 3, false))?;
    let mut hostile = round(4, 4, true);
    hostile["clustering"]["reason"] = json!("it's \"$HOME\" `x`");
    let failed = clause(hostile)?;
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

// --- A cluster with a member that cites a premise -----------------------------------

/// A finding that cites a premise is an observation, so it is no part of a unit
/// that can gate: it neither takes that power from its duplicate nor lends the
/// duplicate its citation.
fn cited_member(lib: &Lib, mode: &'static str) -> Outcome {
    let mut js = Js::open(lib)?;
    let premise = json!({ "document": "docs/guidance/trust.md", "anchor": "TRUST-1" });
    let findings = [
        vec![f("cited", json!({ "premise": premise }))],
        vec![f("open", json!({}))],
        vec![f("open-too", json!({}))],
    ];
    let all =
        Consolidator::Reply(json!({ "clusters": [{ "ids": ["c0", "c1", "c2"], "why": WHY }] }));
    let agent = fleet(mode, in_mode(mode, findings), all, &[], &[]);
    let out = run(&mut js, mode, &agent, json!({}))?;
    check_eq!(
        ids(&out, "survivors"),
        vec!["open", "cited"],
        "{mode}: two units"
    );
    let open = survivor(&out, "open")?;
    check_eq!(
        (
            open["disposition"].clone(),
            open.get("premise"),
            open["mergedFrom"].clone()
        ),
        (json!("confirmed"), None, json!(["c1", "c2"])),
        "{mode}: the claims nobody excused are one unit, without the citation"
    );
    let cited = survivor(&out, "cited")?;
    check_eq!(
        (cited["disposition"].clone(), cited["premise"].clone()),
        (json!("observation"), premise),
        "{mode}: the cited one is an observation"
    );
    check_eq!(
        agent.refuted_ids(),
        vec!["open"],
        "{mode}: which takes no refuter"
    );
    check_eq!(
        js.call("hasBlocking", vec![out["survivors"].clone()])?,
        json!(true),
        "{mode}: the unit still gates"
    );
    Ok(())
}

#[test]
fn a_cited_member_has_no_say_in_what_the_others_decide() {
    for mode in MODES {
        run_real(|lib| cited_member(lib, mode));
    }
}
