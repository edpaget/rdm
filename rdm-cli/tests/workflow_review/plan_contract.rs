//! What makes a plan review send the plan back, and what makes it ask a person.
//! Only a claim its refuter checked does either: a contradiction, a citation of
//! something that does not exist, a broken written rule or a structural problem.
//! Each scenario drives the real engine, driver or pipeline with a scripted
//! fleet, and the reviews that later rounds read are written by the real `rdm`.

use serde_json::{Value, json};

use crate::contract::rules;
use crate::disposition::{fates, land_plan, panel, panel_with_ac, plan_args, recorded};
use crate::driver::{LEGACY_SHAPES, legacy_body};
use crate::plan_driver::{drive_real, plan_repo};
use crate::plan_fixture::{PlanRepo, Run};
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, AgentCall, Failure, Js, Label, Lib, PLAN_ENGINE, Reply, broken_step, bundle_reply,
    contradiction, find, ids, listed, merge, missing_citation, not_demonstrable, observation,
    parse_label, place, plant, planted_reply, run_driver, run_real, structural,
};

const ARCHITECTURE: &str = "docs/architecture.md";
const PRACTICE: &str = "docs/practice.md";

/// The plan engine on plan `p` with `extra` arguments; the reviewers report
/// `found` by reviewer and the refuter answers `verdicts` by finding.
fn engine(
    lib: &Lib,
    extra: Value,
    found: Value,
    verdicts: Value,
) -> Result<(Value, Agent), Failure> {
    let agent = panel(found, verdicts, None);
    let result = run_driver(lib, PLAN_ENGINE, plan_args(extra), &agent)?.map_err(Failure::Js)?;
    Ok((result, agent))
}

/// The reviews of plan `p`, as the caller of the engine reads them.
fn earlier(repo: &PlanRepo) -> Result<Value, Failure> {
    repo.json(&[
        "review",
        "list",
        "--on",
        "plan/p",
        "--project",
        "prv",
        "--format",
        "json",
    ])
}

/// The one step that breaks the rule `anchor` of the document `source`, as
/// `reviewer` reports it.
fn breaks_for(reviewer: &str, source: &str, anchor: &str) -> Value {
    let rule = json!({ "source": source, "anchor": anchor, "text": "Never do that." });
    json!({ reviewer: [broken_step("step", source, json!({ "rule": rule }))] })
}

/// [`breaks_for`] the one reviewer of a plan that judges its rules.
fn breaks(source: &str, anchor: &str) -> Value {
    breaks_for("architectural-fit", source, anchor)
}

/// A round of review of plan `p` that confirms `found`, with the earlier
/// reviews passed the way the caller reads them; its review is landed. Returns
/// the engine's result.
fn round(lib: &Lib, repo: &PlanRepo, found: Value) -> Result<Value, Failure> {
    let args = json!({ "rules": rules(), "priorReviews": earlier(repo)? });
    let (result, _) = engine(lib, args, found, json!({}))?;
    land_plan(repo, &result)?;
    Ok(result)
}

// --- What a claim comes to -----------------------------------------------------------------------

#[test]
fn only_a_confirmed_contradiction_sends_the_plan_back() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let claim = json!({ "code-change": [contradiction("c", json!({}))] });
        let remark = json!({ "architectural-fit": [
            observation("c", json!({ "what_fails": "one helper would do" }))] });
        for (what, found, verdict, outcome, fate, checked) in [
            (
                "confirmed with two quotations",
                &claim,
                json!({ "evidence": [place("plan/p", "delete it"), place("phase/r/phase-1-x", "keep it")] }),
                "rework",
                json!(["confirmed", "open"]),
                1,
            ),
            (
                "not reproduced",
                &claim,
                json!({ "verdict": "not-reproduced", "found": "the second step reads it first" }),
                "reviewed",
                json!(["not-reproduced", "wont-fix"]),
                1,
            ),
            (
                "a remark on restraint",
                &remark,
                json!({}),
                "reviewed",
                json!(["observation", "open"]),
                0,
            ),
        ] {
            let verdicts = json!({ "c": verdict });
            let agent = Agent::planted(found.clone(), verdicts.clone());
            let out = js.review_ok("plan", &agent, json!({ "target": "plan/p" }))?;
            check_eq!(
                js.call("classifyPlanOutcome", vec![out["survivors"].clone()])?,
                json!(outcome),
                "{what}: the pipeline"
            );
            check_eq!(agent.calls_with("refute:").len(), checked, "{what}: calls");

            let (r, agent) = engine(lib, json!({}), found.clone(), verdicts)?;
            check_eq!(r["outcome"], json!(outcome), "{what}: the engine: {r}");
            check_eq!(r["reason"], json!(""), "{what}: no decision for a person");
            let labels: Vec<String> = agent
                .calls_with("refute:")
                .into_iter()
                .map(|c| c.label)
                .collect();
            let want = vec!["refute:plan:reading"; checked];
            check_eq!(labels, want, "{what}: who checked it");

            let repo = plan_repo()?;
            let review = land_plan(&repo, &r)?;
            let comments = recorded(&mut js, &review)?;
            check_eq!(fates(&comments), json!({ "c": fate }), "{what}: recorded");
            if outcome == "rework" {
                let body = comments["c"].body();
                for line in [
                    "Place: plan/p: delete the file",
                    "Evidence: phase/r/phase-1-x: keep it",
                ] {
                    check!(body.lines().any(|l| l == line), "{what}: {line}: {body}");
                }
            }
        }
        Ok(())
    });
}

#[test]
fn a_plan_claim_without_its_evidence_is_an_observation() {
    run_real(|lib| {
        let one = json!([place("plan/p", "delete the file")]);
        let claims = [
            contradiction("one-passage", json!({ "places": one })),
            contradiction(
                "no-quote",
                json!({ "places": [one[0], { "path": "plan/p", "quote": " " }] }),
            ),
            missing_citation("no-step", "src/a.rs", json!({ "places": [] })),
            broken_step("no-place", ARCHITECTURE, json!({ "places": null })),
            structural("no-proof", json!({ "places": one })),
        ];
        let found = json!({ "architectural-fit": claims });
        let (r, agent) = engine(lib, json!({}), found, json!({}))?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome: {r}");
        check!(agent.calls_with("refute:").is_empty(), "no refuter");
        for claim in &claims {
            let id = claim["id"].as_str().unwrap_or_default();
            let kept = find(&r, "findings", id).cloned().unwrap_or_default();
            check_eq!(
                (&kept["kind"], &kept["claimedKind"]),
                (&json!("observation"), &claim["kind"]),
                "{id}: kept, with what it claimed"
            );
        }
        Ok(())
    });
}

#[test]
fn a_missing_citation_is_no_defect_when_its_absence_is_declared() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let claim =
            json!({ "code-change": [missing_citation("m", "rdm-core/src/tag.rs", json!({}))] });
        let declaration = json!([place("plan/p", "tag.rs, which phase/r/phase-1-x adds")]);
        for (what, verdict, outcome, fate, calls) in [
            (
                "declared, and the declaration quoted",
                json!({ "verdict": "declared", "evidence": declaration }),
                "reviewed",
                json!(["observation", "open"]),
                1,
            ),
            (
                "confirmed by the step alone",
                json!({ "evidence": [place("plan/p", "call it")] }),
                "rework",
                json!(["confirmed", "open"]),
                1,
            ),
            (
                "declared without a quotation",
                json!({ "verdict": "declared", "evidence": [] }),
                "escalated",
                json!(["could-not-run", "open"]),
                2,
            ),
        ] {
            let (r, agent) = engine(lib, json!({}), claim.clone(), json!({ "m": verdict }))?;
            check_eq!(r["outcome"], json!(outcome), "{what}: {r}");
            check_eq!(agent.calls_with("refute:").len(), calls, "{what}: calls");
            let repo = plan_repo()?;
            let mut comments = recorded(&mut js, &land_plan(&repo, &r)?)?;
            let gate = comments.remove("review-gate");
            check_eq!(
                gate.is_some(),
                outcome == "escalated",
                "{what}: a gate comment says what a person has to decide"
            );
            check_eq!(fates(&comments), json!({ "m": fate }), "{what}");
            check!(
                comments["m"]
                    .body()
                    .lines()
                    .any(|l| l == "Missing: rdm-core/src/tag.rs"),
                "{what}: the comment names it"
            );
        }
        Ok(())
    });
}

/// The document's own command prints no tags, so both the reviewer and the
/// refuter are handed one that does.
#[test]
fn the_prompts_name_a_command_that_prints_the_items_tags() {
    run_real(|lib| {
        let repo = plan_repo()?;
        repo.seed(&[&[
            "task",
            "create",
            "u",
            "--title",
            "U",
            "--body",
            "Task body.",
            "--tags",
            "depends-unlanded",
            "--no-edit",
            "--project",
            "prv",
        ]])?;
        let claim =
            |reviewer: &str| json!({ reviewer: [missing_citation("m", "tag.rs", json!({}))] });
        let own = json!({ "rdmBin": rdm_bin(), "project": "prv", "task": "u" });
        let plan = plan_args(json!({ "task": "u" }));
        for (what, args, found) in [
            ("the item itself", own, claim("specification")),
            ("a plan that implements it", plan, claim("code-change")),
        ] {
            let agent = panel(found, json!({}), None);
            run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
            let mut calls = agent.calls_with("find:");
            let refuters = agent.calls_with("refute:");
            check_eq!(refuters.len(), 1, "{what}: one refuter");
            calls.extend(refuters);
            for call in calls {
                let named = call
                    .prompt
                    .split('`')
                    .find(|code| code.contains("--no-body"))
                    .ok_or_else(|| {
                        Failure::Check(format!("{what}: {} names no command", call.label))
                    })?;
                let printed = repo.run_ok(&Run::bare(), named)?;
                check!(
                    printed.contains("depends-unlanded"),
                    "{what}: {}: {named}: {printed}",
                    call.label
                );
            }
        }
        Ok(())
    });
}

// --- Acceptance criteria --------------------------------------------------------------------------

/// The plan engine on the document `target` whose reviewer of the criteria
/// reports the table `rows`; the refuter answers `verdicts` by finding.
fn judged(
    lib: &Lib,
    target: &Value,
    rows: Value,
    verdicts: Value,
) -> Result<(Value, Agent), Failure> {
    let axes = json!({ "rdmBin": rdm_bin(), "project": "prv", "persist": true });
    let agent = panel_with_ac(rows, json!({}), verdicts, None);
    let args = merge(&[axes, target.clone()]);
    let result = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
    Ok((result, agent))
}

/// The item documents that state acceptance criteria.
fn items() -> [Value; 2] {
    [
        json!({ "roadmap": "r", "phase": "phase-1-x", "priorReviews": [] }),
        json!({ "task": "t", "priorReviews": [] }),
    ]
}

const BOTH: &str = "AC3: the file is gone and still read";

/// A row that says the document makes [`BOTH`] impossible, with both passages.
fn impossible() -> Value {
    json!({ "criterion": BOTH, "verdict": "failed", "why": "both cannot be true",
            "places": [place("phase/r/phase-1-x", "delete it"), place("phase/r/phase-1-x", "read it")] })
}

#[test]
fn only_a_failed_criterion_gates_a_plan_review() {
    const PAST: &str = "AC2: phase 6 was approved";
    const REWRITE: &str = "`rdm review list` prints an approved review of phase 6";
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let calm = vec![
            json!({ "criterion": "AC1: it works", "verdict": "demonstrated", "command": "cargo test it_works" }),
            not_demonstrable(PAST, REWRITE),
        ];
        let mut unmet = calm.clone();
        unmet.push(impossible());
        for target in items() {
            for (rows, outcome, refuters) in [(&calm, "reviewed", 0), (&unmet, "rework", 1)] {
                let (r, agent) = judged(lib, &target, json!(rows), json!({}))?;
                check_eq!(r["outcome"], json!(outcome), "{target}: {r}");
                check_eq!(
                    agent.calls_with("refute:plan:reading").len(),
                    refuters,
                    "{target}: {outcome}: {:?}",
                    agent.labels()
                );
                let verdicts = |table: &Value| -> Vec<Value> {
                    let rows = table.as_array().into_iter().flatten();
                    rows.map(|row| row["verdict"].clone()).collect()
                };
                let want = verdicts(&json!(rows));
                check_eq!(verdicts(&r["acTable"]), want, "{target}: the table");
                check_eq!(verdicts(&r["units"][0]["acTable"]), want, "of its unit");

                let review = land_plan(&plan_repo()?, &r)?;
                let comments = recorded(&mut js, &review)?;
                let mut lines = vec![(
                    "criterion-2",
                    vec![
                        format!("Criterion (not-demonstrable): {PAST}"),
                        format!("Recommendation: {REWRITE}"),
                    ],
                )];
                if outcome == "rework" {
                    lines.push((
                        "criterion-3",
                        vec![
                            format!("Criterion (failed): {BOTH}"),
                            "Place: phase/r/phase-1-x: delete it".to_owned(),
                            "Place: phase/r/phase-1-x: read it".to_owned(),
                        ],
                    ));
                }
                check_eq!(comments.len(), lines.len(), "{target}: {review}");
                for (id, lines) in lines {
                    let body = comments[id].body();
                    for line in lines {
                        check!(body.lines().any(|l| l == line), "{id}: {line}: {body}");
                    }
                }
            }
        }
        Ok(())
    });
}

/// The reviewer and the refuter disagree about a criterion, which the author of
/// the document has to see, so the claim stays open.
#[test]
fn a_criterion_whose_failure_is_rejected_stays_an_open_observation() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let said = "the two steps are about different files";
        for target in items() {
            let verdict = json!({ "criterion-1": { "verdict": "not-reproduced", "found": said, "evidence": [] } });
            let (r, agent) = judged(lib, &target, json!([impossible()]), verdict)?;
            check_eq!(r["outcome"], json!("reviewed"), "{target}: {r}");
            check_eq!(agent.refuted_ids(), ["criterion-1"], "{target}: checked");
            let row = &r["acTable"][0];
            check_eq!(
                (&row["verdict"], &row["claimed"], &row["found"]),
                (&json!("not-demonstrable"), &json!("failed"), &json!(said)),
                "{target}: {row}"
            );
            let review = land_plan(&plan_repo()?, &r)?;
            check_eq!(
                fates(&recorded(&mut js, &review)?),
                json!({ "criterion-1": ["observation", "open"] }),
                "{target}: {review}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_plan_row_without_its_evidence_does_not_gate() {
    run_real(|lib| {
        let mut one_place = impossible();
        one_place["places"] = json!([place("phase/r/phase-1-x", "delete it")]);
        let rows = json!([one_place, { "criterion": "AC1: it works", "verdict": "demonstrated" }]);
        for target in items() {
            let (r, agent) = judged(lib, &target, rows.clone(), json!({}))?;
            check_eq!(r["outcome"], json!("reviewed"), "{target}: {r}");
            check!(
                agent.calls_with("refute:").is_empty(),
                "{target}: nothing to check: {:?}",
                agent.labels()
            );
            for (n, claimed) in ["failed", "demonstrated"].iter().enumerate() {
                let row = &r["acTable"][n];
                check_eq!(
                    (&row["verdict"], &row["claimed"], &row["disposition"]),
                    (
                        &json!("not-demonstrable"),
                        &json!(claimed),
                        &json!("observation")
                    ),
                    "{target}: {row}"
                );
            }
        }
        Ok(())
    });
}

/// A plan comment is anchored by lines. A row that names none takes those of the
/// other report, with the place that report states, and one that names its own
/// keeps them and takes neither.
#[test]
fn a_merged_criterion_is_anchored_at_the_other_reports_lines() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let own = json!({ "start_line": 1, "end_line": 1 });
        for (what, lines, anchor, location) in [
            ("no lines", json!({}), (3, 4), "Location: Step 1"),
            ("its own", own, (1, 1), "Location: lines 1-1"),
        ] {
            let rows = json!([merge(&[impossible(), lines])]);
            let spanned = json!({ "start_line": 3, "end_line": 4 });
            let found = json!({ "acceptance-criteria": [contradiction("claim", spanned)] });
            let agent = panel_with_ac(rows, found, json!({}), Some(vec!["c0", "c1"]));
            let args = json!({ "rdmBin": rdm_bin(), "project": "prv", "persist": true,
                               "task": "lines", "priorReviews": [] });
            let repo = plan_repo()?;
            let body = "One.\nTwo.\nThree.\nFour.";
            repo.seed(&[&[
                "task",
                "create",
                "lines",
                "--title",
                "Lines",
                "--body",
                body,
                "--no-edit",
                "--project",
                "prv",
            ]])?;
            let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
            let review = land_plan(&repo, &r)?;
            let comments = recorded(&mut js, &review)?;
            check_eq!(comments.len(), 1, "{what}: one comment: {review}");
            let stored = &comments["criterion-1"];
            let at = &stored.comment["anchor"];
            check_eq!(
                (&stored.header["anchor"], &at["start_line"], &at["end_line"]),
                (&json!("line"), &json!(anchor.0), &json!(anchor.1)),
                "{what}: {}",
                stored.comment
            );
            check!(
                stored.body().lines().any(|l| l == location),
                "{what}: {location}: {}",
                stored.body()
            );
        }
        Ok(())
    });
}

#[test]
fn a_document_without_criteria_has_an_empty_table() {
    run_real(|lib| {
        for target in items() {
            let (r, _) = judged(lib, &target, json!([]), json!({}))?;
            check_eq!(r["outcome"], json!("reviewed"), "{target}: {r}");
            check_eq!(r["acTable"], json!([]), "{target}: {r}");
            let coverage = &r["coverage"];
            check_eq!(coverage["complete"], json!(true), "{target}: {coverage}");
            check!(
                coverage["ran"]
                    .as_array()
                    .is_some_and(|ran| ran.contains(&json!("acceptance-criteria"))),
                "{target}: the reviewer ran: {coverage}"
            );
        }
        // An implementation plan has no such reviewer, and so no table.
        let context = json!({ "target": "plan/p", "targetKind": "implementation-plan" });
        let agent = panel(json!({}), json!({}), None);
        let out = Js::open(lib)?.review_ok("plan", &agent, context)?;
        check_eq!(out["acTable"], Value::Null, "a plan: {out}");
        Ok(())
    });
}

// --- A reviewer that could not start --------------------------------------------------------------

const UNREADABLE: &str = "fatal: not a git repository";

/// [`Agent::planted`] in which each reviewer of `stopped` could not read what
/// it was to review, and says so beside whatever is planted for it.
fn stopping(stopped: &[&str], found: Value, verdicts: Value) -> Agent {
    let stopped: Vec<String> = stopped.iter().map(|s| (*s).to_owned()).collect();
    Agent::scripted(move |call| {
        let reply = planted_reply(&found, &verdicts, call);
        match (parse_label(&call.label), reply) {
            (Label::Find { dim, .. }, Reply::Value(own)) if stopped.contains(&dim) => {
                Reply::Value(merge(&[own, json!({ "could_not_start": UNREADABLE })]))
            }
            (_, reply) => reply,
        }
    })
}

/// It reviewed nothing, so neither a check that succeeds later nor a finding it
/// could not substantiate makes the plan approved.
#[test]
fn a_plan_that_a_reviewer_could_not_read_is_not_approved() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let pin = |extra: Value| json!([missing_citation("pin", "the pinned checkout", extra)]);
        for (what, own) in [
            ("nothing else", json!([])),
            (
                "a finding that its refuter cannot reproduce",
                pin(json!({})),
            ),
            (
                "a finding that quotes no place",
                pin(json!({ "places": [] })),
            ),
        ] {
            for (stopped, named) in [
                (
                    &["code-change", "confirmation", "architectural-fit"][..],
                    "code-change, confirmation, architectural-fit",
                ),
                (&["confirmation"][..], "confirmation"),
            ] {
                let found: Value = stopped
                    .iter()
                    .map(|dim| ((*dim).to_owned(), own.clone()))
                    .collect::<serde_json::Map<_, _>>()
                    .into();
                let gone = json!({ "pin": { "verdict": "not-reproduced", "found": "the command succeeds" } });
                let agent = stopping(stopped, found, gone);
                let r = run_driver(lib, PLAN_ENGINE, plan_args(json!({})), &agent)?
                    .map_err(Failure::Js)?;
                let cause = format!("reviewers that could not start: {named}: {UNREADABLE}");
                check_eq!(
                    (r["outcome"].clone(), r["reason"].clone()),
                    (json!("escalated"), json!(format!("[plan] {cause}"))),
                    "{what}, from {named}: {r}"
                );
                check_eq!(
                    r["coverage"]["failed"],
                    json!(stopped),
                    "{what}, from {named}: it counts as not having run"
                );

                let repo = plan_repo()?;
                let review = land_plan(&repo, &r)?;
                check_eq!(review["verdict"], json!("request-changes"), "{what}");
                check_eq!(
                    recorded(&mut js, &review)?
                        .get("review-gate")
                        .map(|gate| gate.header["whatFails"].clone()),
                    Some(json!(format!("The review escalated: {cause}"))),
                    "{what}, from {named}: the review says so"
                );
                let plan =
                    repo.json(&["plan", "show", "p", "--project", "prv", "--format", "json"])?;
                check_eq!(plan["status"], json!("changes-requested"), "{what}: {plan}");
            }
        }
        Ok(())
    });
}

/// What the others confirmed is kept, but a repair by the planner would not
/// make the document readable.
#[test]
fn a_reviewer_that_could_not_start_escalates_beside_a_confirmed_finding() {
    run_real(|lib| {
        let found = json!({ "code-change": [contradiction("c", json!({}))] });
        let agent = stopping(&["confirmation"], found, json!({}));
        let r = run_driver(lib, PLAN_ENGINE, plan_args(json!({})), &agent)?.map_err(Failure::Js)?;
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        check_eq!(ids(&r, "findings"), ["c"], "the finding is kept");
        Ok(())
    });
}

#[test]
fn every_kind_of_target_escalates_when_a_reviewer_could_not_start() {
    run_real(|lib| {
        for (target, stopped, named) in [
            (
                json!({ "implementationPlan": true, "planFile": "/work/plan.md" }),
                &["code-change", "confirmation", "architectural-fit"][..],
                "code-change, confirmation, architectural-fit",
            ),
            (
                json!({ "roadmap": "r", "phase": "phase-1-x", "priorReviews": [] }),
                &["scope", "specification", "acceptance-criteria"][..],
                "scope, specification, acceptance-criteria",
            ),
            (
                json!({ "task": "t", "priorReviews": [] }),
                &["scope"][..],
                "scope",
            ),
        ] {
            let axes = json!({ "rdmBin": rdm_bin(), "project": "prv", "persist": false });
            let agent = stopping(stopped, json!({}), json!({}));
            let args = merge(&[axes, target.clone()]);
            let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
            check_eq!(
                (r["outcome"].clone(), r["reason"].clone()),
                (
                    json!("escalated"),
                    json!(format!(
                        "[plan] reviewers that could not start: {named}: {UNREADABLE}"
                    ))
                ),
                "{target}: {r}"
            );
        }

        // In a sweep, the document that was not read and no other.
        let args = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r", "persist": false,
                           "phases": [{ "stem": "phase-1-x", "priorReviews": [] }] });
        let agent = stopping(&["scope"], json!({}), json!({}));
        let r = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
        let units: Vec<Value> = r["units"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|u| json!([u["ident"], u["outcome"]]))
            .collect();
        check_eq!(
            units,
            [json!(["r", "reviewed"]), json!(["phase-1-x", "escalated"])],
            "{r}"
        );
        Ok(())
    });
}

// --- Decisions for a person ----------------------------------------------------------------------

#[test]
fn a_contradiction_of_the_recorded_intent_goes_to_a_person() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let repo = plan_repo()?;
        let found = json!({ "code-change": [contradiction("c", json!({}))] });
        let intent = json!({ "contradicts_intent": true });
        let (r, _) = engine(lib, json!({}), found.clone(), json!({ "c": intent }))?;
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        check_eq!(
            r["reason"],
            json!("[plan] c contradicts the recorded Intent"),
            "the result names the decision"
        );
        let review = land_plan(&repo, &r)?;
        check_eq!(review["verdict"], json!("request-changes"), "not approved");
        let comments = recorded(&mut js, &review)?;
        check_eq!(
            fates(&comments),
            json!({ "c": ["confirmed", "open"], "review-gate": ["gate", "open"] }),
            "the finding and the decision"
        );
        let body = comments["c"].body();
        check!(
            body.lines()
                .any(|l| l == "Contradicts: the recorded Intent"),
            "the comment says so: {body}"
        );
        let gate = &comments["review-gate"].header["whatFails"];
        check_eq!(
            gate,
            &json!("The review escalated: c contradicts the recorded Intent"),
            "and so does the review"
        );

        // It is said of a confirmed defect only.
        let refuted = merge(&[
            intent.clone(),
            json!({ "verdict": "not-reproduced", "found": "both hold" }),
        ]);
        let (r, _) = engine(lib, json!({}), found, json!({ "c": refuted }))?;
        check_eq!(r["outcome"], json!("reviewed"), "a claim that did not hold");
        let (r, _) = engine(
            lib,
            json!({ "rules": rules() }),
            breaks(ARCHITECTURE, "RULE-1"),
            json!({ "step": intent }),
        )?;
        check_eq!(r["outcome"], json!("rework"), "a broken rule");
        Ok(())
    });
}

#[test]
fn an_architecture_rule_broken_twice_goes_to_a_person() {
    run_real(|lib| {
        let repo = plan_repo()?;
        let first = round(lib, &repo, breaks(ARCHITECTURE, "RULE-1"))?;
        check_eq!(first["outcome"], json!("rework"), "the first time: {first}");
        check_eq!(first["reason"], json!(""), "the planner's to repair");

        // Read once, before either second round adds a review.
        let args = json!({ "rules": rules(), "priorReviews": earlier(&repo)? });
        for (what, found, outcome, reason) in [
            (
                "the same rule",
                breaks(ARCHITECTURE, "RULE-1"),
                "escalated",
                "[plan] step breaks docs/architecture.md#RULE-1 again",
            ),
            (
                "another rule of the document",
                breaks(ARCHITECTURE, "RULE-2"),
                "rework",
                "",
            ),
        ] {
            let (r, _) = engine(lib, args.clone(), found, json!({}))?;
            check_eq!(
                (r["outcome"].clone(), r["reason"].clone()),
                (json!(outcome), json!(reason)),
                "{what}"
            );
        }
        Ok(())
    });
}

/// A phase has a history of its own, whether the caller names it as the target
/// or as one entry of a roadmap sweep.
#[test]
fn an_architecture_rule_a_phase_breaks_twice_goes_to_a_person() {
    run_real(|lib| {
        let repo = plan_repo()?;
        let run = |target: Value, anchor: &str| {
            let axes = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r",
                               "rules": rules(), "persist": true });
            // A reviewer of the phase that the roadmap's own document does not get.
            let found = breaks_for("acceptance-criteria", ARCHITECTURE, anchor);
            let agent = panel(found, json!({}), None);
            run_driver(lib, PLAN_ENGINE, merge(&[axes, target]), &agent)?.map_err(Failure::Js)
        };
        let first = run(
            json!({ "phase": "phase-1-x", "priorReviews": [] }),
            "RULE-1",
        )?;
        check_eq!(first["outcome"], json!("rework"), "the first time: {first}");
        check_eq!(first["reason"], json!(""), "the planner's to repair");
        land_plan(&repo, &first)?;

        let earlier = repo.reviews_on("prv", "phase/r/phase-1-x")?;
        check_eq!(earlier.len(), 1, "the round before");
        for (form, target) in [
            (
                "the target",
                json!({ "phase": "phase-1-x", "priorReviews": earlier }),
            ),
            (
                "in a sweep",
                json!({ "phases": [{ "stem": "phase-1-x", "priorReviews": earlier }] }),
            ),
        ] {
            for (anchor, outcome, reason) in [
                (
                    "RULE-1",
                    "escalated",
                    "[plan] step breaks docs/architecture.md#RULE-1 again",
                ),
                ("RULE-2", "rework", ""),
            ] {
                let r = run(target.clone(), anchor)?;
                let units = r["units"].as_array().cloned().unwrap_or_default();
                let phase = units.iter().find(|u| u["ident"] == json!("phase-1-x"));
                check_eq!(
                    phase.map(|u| (
                        u["round"].clone(),
                        u["outcome"].clone(),
                        u["reason"].clone()
                    )),
                    Some((json!(2), json!(outcome), json!(reason))),
                    "{form}, {anchor}: {r}"
                );
            }
        }
        Ok(())
    });
}

#[test]
fn an_architecture_rule_the_planner_disputes_goes_to_a_person() {
    run_real(|lib| {
        for (what, reply, outcome) in [
            (
                "with a reason",
                Some("the rule is out of date"),
                "escalated",
            ),
            ("without one", None, "rework"),
        ] {
            let repo = plan_repo()?;
            round(lib, &repo, breaks(ARCHITECTURE, "RULE-1"))?;
            let first = earlier(&repo)?;
            let id = first[0]["id"].as_str().unwrap_or_default().to_owned();
            let mut resolve = vec![
                "review",
                "update",
                &id,
                "--comment",
                "1",
                "--status",
                "wont-fix",
            ];
            resolve.extend(reply.iter().flat_map(|text| ["--reply", *text]));
            resolve.extend(["--project", "prv"]);
            repo.ok("planner", &resolve)?;
            // A round that no longer finds it, so that only the dispute is left.
            let clean = round(lib, &repo, json!({}))?;
            check_eq!(clean["outcome"], json!("reviewed"), "{what}: clean between");

            let r = round(lib, &repo, breaks(ARCHITECTURE, "RULE-1"))?;
            check_eq!(r["outcome"], json!(outcome), "{what}: {r}");
            if outcome == "escalated" {
                check_eq!(
                    r["reason"],
                    json!(
                        "[plan] step breaks docs/architecture.md#RULE-1, which the planner disputes"
                    ),
                    "{what}"
                );
            }
        }
        Ok(())
    });
}

#[test]
fn what_is_no_architecture_rule_is_the_planners_to_repair_every_time() {
    run_real(|lib| {
        let structural = json!({ "architectural-fit": [
            structural("step", json!({ "concern": "architectural-fit" }))] });
        for (what, rules, found) in [
            ("a practice", rules(), breaks(PRACTICE, "RULE-1")),
            (
                "a document that declares no kind",
                rules(),
                breaks("AGENTS.md", "RULE-1"),
            ),
            (
                "no list of rules",
                Value::Null,
                breaks(ARCHITECTURE, "RULE-1"),
            ),
            ("a structural problem", rules(), structural),
        ] {
            let repo = plan_repo()?;
            for pass in ["first", "second"] {
                let args = json!({ "rules": rules, "priorReviews": earlier(&repo)? });
                let (r, _) = engine(lib, args, found.clone(), json!({}))?;
                check_eq!(r["outcome"], json!("rework"), "{what}, {pass} time: {r}");
                land_plan(&repo, &r)?;
            }
        }
        Ok(())
    });
}

// --- Which review was the round before -----------------------------------------------------------

/// What an architecture rule broken in the first round and again in the last
/// comes to, with `between` done to the plan's reviews in the meantime.
fn broken_around(
    lib: &Lib,
    between: impl FnOnce(&PlanRepo) -> Result<(), Failure>,
) -> Result<Value, Failure> {
    let repo = plan_repo()?;
    round(lib, &repo, breaks(ARCHITECTURE, "RULE-1"))?;
    between(&repo)?;
    round(lib, &repo, breaks(ARCHITECTURE, "RULE-1"))
}

#[test]
fn a_clean_round_between_makes_a_broken_rule_a_first_one() {
    run_real(|lib| {
        let last = broken_around(lib, |repo| {
            let clean = round(lib, repo, json!({}))?;
            check_eq!(clean["outcome"], json!("reviewed"), "clean: {clean}");
            check_eq!(clean["findings"], json!([]), "with no comment to read");
            Ok(())
        })?;
        check_eq!(last["outcome"], json!("rework"), "{last}");
        Ok(())
    });
}

#[test]
fn a_failed_round_hides_no_confirmation() {
    run_real(|lib| {
        let last = broken_around(lib, |repo| {
            let agent = Agent::scripted(|_| Reply::Throw("every reviewer is down".to_owned()));
            let args = plan_args(json!({ "priorReviews": earlier(repo)? }));
            let failed = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
            check!(failed["failure"].is_string(), "it failed: {failed}");
            land_plan(repo, &failed)?;
            Ok(())
        })?;
        check_eq!(last["outcome"], json!("escalated"), "{last}");

        let last = broken_around(lib, |repo| {
            let fleet = ["code-change", "confirmation", "architectural-fit"];
            let agent = stopping(&fleet, json!({}), json!({}));
            let args = plan_args(json!({ "priorReviews": earlier(repo)? }));
            let unread = run_driver(lib, PLAN_ENGINE, args, &agent)?.map_err(Failure::Js)?;
            land_plan(repo, &unread)?;
            Ok(())
        })?;
        check_eq!(
            last["outcome"],
            json!("escalated"),
            "nobody could start: {last}"
        );
        Ok(())
    });
}

#[test]
fn a_persons_review_between_hides_no_confirmation() {
    run_real(|lib| {
        let last = broken_around(lib, |repo| {
            let on = ["--project", "prv"];
            let run = |args: &[&str]| repo.ok("person", &[args, &on].concat());
            run(&["review", "start", "--on", "plan/p", "--no-edit"])?;
            let list = earlier(repo)?;
            let draft = list
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["state"] == json!("draft"))
                .and_then(|r| r["id"].as_str())
                .unwrap_or_default()
                .to_owned();
            run(&[
                "review",
                "comment",
                &draft,
                "--body",
                "Shorter, please.",
                "--no-edit",
            ])?;
            run(&[
                "review",
                "submit",
                &draft,
                "--verdict",
                "comment",
                "--no-edit",
            ])?;
            Ok(())
        })?;
        check_eq!(last["outcome"], json!("escalated"), "{last}");
        Ok(())
    });
}

/// Reviews written while findings had a severity count as rounds but name no
/// rule, so the first finding of one is a first finding.
#[test]
fn a_review_of_an_earlier_rdm_confirms_no_rule() {
    run_real(|lib| {
        for shape in LEGACY_SHAPES {
            let earlier = json!([{
                "id": "2026-01-01-0000-aaaa", "created": "2026-01-01", "state": "submitted",
                "verdict": "request-changes", "body": "Review: rework.",
                "comments": [{ "id": 1, "status": "wont-fix", "reply": "No.",
                               "body": format!("{}\nRule: docs/architecture.md#RULE-1", legacy_body(shape)) }],
            }]);
            let args = json!({ "rules": rules(), "priorReviews": earlier });
            let (r, _) = engine(lib, args, breaks(ARCHITECTURE, "RULE-1"), json!({}))?;
            check_eq!(r["outcome"], json!("rework"), "{shape:?}: {r}");
        }
        Ok(())
    });
}

// --- The one call that checks --------------------------------------------------------------------

#[test]
fn a_confirmation_that_quotes_too_little_is_a_failed_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let one = json!([place("plan/p", "delete it")]);
        let blank = json!([place("plan/p", "delete it"), place("plan/p", " ")]);
        for (what, finding, evidence) in [
            ("a contradiction", contradiction("c", json!({})), one),
            ("a blank quotation", contradiction("c", json!({})), blank),
            (
                "a missing citation",
                missing_citation("c", "tag.rs", json!({})),
                json!([]),
            ),
        ] {
            let found = plant(&[("code-change", json!([finding]))]);
            let agent = Agent::planted(found, json!({ "c": { "evidence": evidence } }));
            let out = js.review_ok("plan", &agent, json!({ "target": "plan/p" }))?;
            let labels: Vec<String> = agent
                .calls_with("refute:")
                .into_iter()
                .map(|c| c.label)
                .collect();
            check_eq!(
                labels,
                ["refute:plan:reading", "refute:plan:reading:retry"],
                "{what}: asked once more"
            );
            check_eq!(
                find(&out, "survivors", "c").map(|f| f["disposition"].clone()),
                Some(json!("could-not-run")),
                "{what}: {out}"
            );
        }
        // Only an absence can be declared.
        let agent = Agent::planted(
            plant(&[("code-change", json!([contradiction("c", json!({}))]))]),
            json!({ "c": { "verdict": "declared" } }),
        );
        let out = js.review_ok("plan", &agent, json!({ "target": "plan/p" }))?;
        check_eq!(
            find(&out, "survivors", "c").map(|f| f["disposition"].clone()),
            Some(json!("could-not-run")),
            "a contradiction is not declared away"
        );
        Ok(())
    });
}

/// A review whose only reply is lost must not approve, and costs only the
/// document it was about.
#[test]
fn a_call_that_dies_twice_escalates_its_own_document_only() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let agent = Agent::scripted(|call| {
            let first = call.prompt.contains("phase/r/phase-1-x");
            if call.label.starts_with("find:") {
                let specification = call.label == "find:plan:specification";
                let phase = first || call.prompt.contains("phase/r/phase-2-y");
                let found = match (specification && phase, first) {
                    (false, _) => vec![],
                    (true, true) => vec![contradiction("dead", json!({}))],
                    (true, false) => vec![contradiction("alive", json!({}))],
                };
                return Reply::Value(json!({ "findings": found }));
            }
            if call.label.starts_with("refute:") && first {
                return Reply::Throw("the refuter is down".to_owned());
            }
            bundle_reply(&json!({}), call)
        });
        let args = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r", "tags": [],
                           "phases": [{ "stem": "phase-1-x" }, { "stem": "phase-2-y" }] });
        let (r, agent) = drive_real(&mut js, args, agent)?;
        let units: Vec<Value> = r["units"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|u| json!([u["ident"], u["outcome"], u["reason"]]))
            .collect();
        check_eq!(
            units,
            [
                json!(["r", "reviewed", ""]),
                json!([
                    "phase-1-x",
                    "escalated",
                    "[plan] nobody could check dead: the refuter is down"
                ]),
                json!(["phase-2-y", "rework", ""]),
            ],
            "each by its own claims"
        );
        check_eq!(agent.calls_with("refute:").len(), 3, "two tries and one");
        Ok(())
    });
}

#[test]
fn every_claim_is_checked_in_one_call() {
    run_real(|lib| {
        let names: Vec<String> = (0..12).map(|n| format!("c{n:02}")).collect();
        let claims: Vec<Value> = names
            .iter()
            .map(|id| contradiction(id, json!({})))
            .collect();
        for extra in [json!({}), json!({ "maxRefutations": 0 })] {
            let found = json!({ "code-change": claims });
            let (r, agent) = engine(lib, extra.clone(), found, json!({}))?;
            let calls = agent.calls_with("refute:");
            check_eq!(calls.len(), 1, "{extra}: one call");
            check_eq!(listed(&calls[0]).len(), 12, "{extra}: with every claim");
            check_eq!(ids(&r, "findings"), names, "{extra}: and all are confirmed");
            for f in r["findings"].as_array().into_iter().flatten() {
                check_eq!(f["disposition"], json!("confirmed"), "{extra}: {f}");
            }
        }
        Ok(())
    });
}

#[test]
fn a_premise_the_refuter_cites_excuses_a_confirmed_claim() {
    run_real(|lib| {
        let premise = json!({ "document": "docs/trust.md", "anchor": "TRUST-1" });
        let (r, _) = engine(
            lib,
            json!({}),
            json!({ "code-change": [contradiction("c", json!({}))] }),
            json!({ "c": { "premise": premise, "contradicts_intent": true } }),
        )?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        let c = &r["findings"][0];
        check_eq!(
            (
                c["kind"].clone(),
                c["claimedKind"].clone(),
                c["disposition"].clone(),
                c["premise"].clone()
            ),
            (
                json!("observation"),
                json!("defect"),
                json!("observation"),
                premise
            ),
            "kept as an observation with what excused it"
        );
        Ok(())
    });
}

/// `declared` answers a missing citation only, so one is never merged into a
/// contradiction, whatever the consolidator says.
#[test]
fn a_missing_citation_is_not_merged_with_a_contradiction() {
    run_real(|lib| {
        let found = json!({ "code-change": [
            contradiction("c1", json!({})),
            missing_citation("m1", "tag.rs", json!({})),
            contradiction("c2", json!({})),
            missing_citation("m2", "the tag module", json!({})),
        ] });
        let agent = panel(found, json!({}), Some(vec!["c0", "c1", "c2", "c3"]));
        let r = run_driver(lib, PLAN_ENGINE, plan_args(json!({})), &agent)?.map_err(Failure::Js)?;
        let units: Vec<Value> = r["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| json!([f["id"], f["mergedFrom"]]))
            .collect();
        check_eq!(
            units,
            [json!(["c1", ["c0", "c2"]]), json!(["m1", ["c1", "c3"]])],
            "one unit of each"
        );
        let rows = listed(&agent.calls_with("refute:")[0]);
        check_eq!(
            rows[1]["also"][0]["missing"],
            json!("the tag module"),
            "with the other report's words for it"
        );
        Ok(())
    });
}

// --- The phases of a roadmap against each other ---------------------------------------------------

/// The command that prints the document of the roadmap unit of `r`, which only
/// the prompts of that unit hold.
const ROADMAP_DOCUMENT: &str = "roadmap show r --project prv --numbered";

/// The lines of `call`'s prompt that are commands printing a phase.
fn phase_commands(call: &AgentCall) -> Vec<String> {
    let show = format!("{} phase show ", rdm_bin());
    let lines = call.prompt.lines().map(str::trim);
    lines
        .filter(|l| l.starts_with(&show))
        .map(str::to_owned)
        .collect()
}

/// The finders of a sweep of roadmap `r` over `phases` in which nobody finds
/// anything: those of the roadmap document, and those of its phases.
fn finders(js: &mut Js, extra: Value) -> Result<(Vec<AgentCall>, Vec<AgentCall>), Failure> {
    let axes = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r", "tags": [] });
    let agent = Agent::planted(json!({}), json!({}));
    let (_, agent) = drive_real(js, merge(&[axes, extra]), agent)?;
    Ok(agent
        .calls_with("find:")
        .into_iter()
        .partition(|c| c.prompt.contains(ROADMAP_DOCUMENT)))
}

#[test]
fn a_sweep_hands_the_roadmap_reviewer_every_phase() {
    run_real(|lib| {
        let repo = plan_repo()?;
        let create = |slug: &'static str, number: &'static str, body: &'static str| {
            [
                "phase",
                "create",
                slug,
                "--title",
                slug,
                "--number",
                number,
                "--body",
                body,
                "--no-edit",
                "--roadmap",
                "r",
                "--project",
                "prv",
            ]
        };
        let settle = |slug: &'static str, status: &'static str| {
            [
                "phase",
                "update",
                slug,
                "--status",
                status,
                "--no-edit",
                "--roadmap",
                "r",
                "--project",
                "prv",
            ]
        };
        repo.seed(&[
            &create("z", "3", "Phase z body."),
            &create("w", "4", "Phase w body."),
            &settle("z", "done"),
            &settle("w", "wont-fix"),
        ])?;
        let roadmap = repo.json(&[
            "roadmap",
            "show",
            "r",
            "--project",
            "prv",
            "--format",
            "json",
        ])?;
        let phases = roadmap["phases"].as_array().cloned().unwrap_or_default();
        check_eq!(phases.len(), 4, "the fixture: {roadmap}");

        let mut js = Js::open(lib)?;
        let (of_roadmap, of_phases) = finders(&mut js, json!({ "phases": phases }))?;
        check_eq!(
            of_roadmap
                .iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>(),
            ["find:plan:specification"],
            "the roadmap document keeps its one reviewer"
        );
        check_eq!(of_phases.len(), 6, "three for each open phase");
        let commands = phase_commands(&of_roadmap[0]);
        check_eq!(
            commands.len(),
            4,
            "one command for each phase: {commands:?}"
        );
        let mut printed = String::new();
        for command in &commands {
            printed.push_str(&repo.run_ok(&Run::bare(), command)?);
        }
        let mut rest = printed.as_str();
        for text in [
            "Phase x body.",
            "Phase y body.",
            "Status: done",
            "Phase z body.",
            "Status: wont-fix",
            "Phase w body.",
        ] {
            let at = rest.find(text);
            check!(at.is_some(), "{text}, in the roadmap's order: {printed}");
            rest = &rest[at.unwrap_or_default()..];
        }
        for call in &of_phases {
            check_eq!(
                phase_commands(call).len(),
                1,
                "{} reads its own phase only",
                call.label
            );
        }

        // Another reviewer of the roadmap document is not asked to compare.
        let both = json!({ "phases": phases, "reviewers": ["scope", "specification"] });
        let (of_roadmap, _) = finders(&mut js, both)?;
        let mut handed: Vec<_> = of_roadmap
            .iter()
            .map(|c| (c.label.as_str(), phase_commands(c).len()))
            .collect();
        handed.sort_unstable();
        check_eq!(
            handed,
            [("find:plan:scope", 0), ("find:plan:specification", 4)],
            "who reads the phases"
        );

        // One phase, or none, leaves nothing to compare.
        for phases in [json!(phases[..1]), json!([])] {
            let (of_roadmap, _) = finders(&mut js, json!({ "phases": phases }))?;
            check_eq!(of_roadmap.len(), 1, "{phases}: still reviewed");
            check_eq!(phase_commands(&of_roadmap[0]).len(), 0, "{phases}");
        }
        Ok(())
    });
}

/// The lines of the prompt of `with` that the prompt of `without` lacks.
fn added<'a>(with: &'a AgentCall, without: &AgentCall) -> Vec<&'a str> {
    let before: Vec<&str> = without.prompt.lines().collect();
    let lines = with.prompt.lines();
    lines.filter(|l| !before.contains(l)).collect()
}

#[test]
fn a_contradiction_between_two_phases_sends_only_the_roadmap_back() {
    const OLD: &str = "`--limit` defaults to 10";
    const NEW: &str = "`--limit` defaults to 50";
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let places = || {
            json!([
                place("phase/r/phase-1-x", OLD),
                place("phase/r/phase-2-y", NEW)
            ])
        };
        let clash = contradiction(
            "clash",
            json!({ "concern": "specification", "places": places() }),
        );
        let both = json!([{ "stem": "phase-1-x" }, { "stem": "phase-2-y" }]);
        let mut sweep = |phases: &Value, found: Vec<Value>, verdict: Value| {
            let agent = Agent::scripted(move |call| {
                let of_roadmap = call.prompt.contains(ROADMAP_DOCUMENT);
                let own = !of_roadmap && call.prompt.contains("phase/r/phase-2-y");
                let found = if of_roadmap {
                    json!(found)
                } else if own {
                    json!([contradiction("own", json!({}))])
                } else {
                    json!([])
                };
                planted_reply(
                    &json!({ "specification": found }),
                    &json!({ "clash": verdict }),
                    call,
                )
            });
            let args = json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "r", "tags": [],
                               "persist": true, "phases": phases });
            drive_real(&mut js, args, agent)
        };
        let confirmed = json!({ "evidence": places() });
        let rejected = json!({ "verdict": "not-reproduced", "found": "phase 2 changes it" });
        for (what, found, verdict, outcome) in [
            ("no contradiction", vec![], json!({}), "reviewed"),
            (
                "a confirmed one",
                vec![clash.clone()],
                confirmed.clone(),
                "rework",
            ),
            ("a rejected one", vec![clash.clone()], rejected, "reviewed"),
        ] {
            let (r, _) = sweep(&both, found, verdict)?;
            let units = r["units"].as_array().cloned().unwrap_or_default();
            let outcomes: Vec<Value> = units
                .iter()
                .map(|u| json!([u["ident"], u["outcome"]]))
                .collect();
            check_eq!(
                outcomes,
                [
                    json!(["r", outcome]),
                    json!(["phase-1-x", "reviewed"]),
                    json!(["phase-2-y", "rework"]),
                ],
                "{what}"
            );
            if outcome != "rework" {
                continue;
            }

            let repo = plan_repo()?;
            let review = land_plan(&repo, &units[0])?;
            check_eq!(review["verdict"], json!("request-changes"), "{what}");
            check_eq!(repo.reviews_on("prv", "roadmap/r")?.len(), 1, "{what}");
            let comments = recorded(&mut Js::open(lib)?, &review)?;
            check_eq!(
                fates(&comments),
                json!({ "clash": ["confirmed", "open"] }),
                "{what}: recorded"
            );
            let body = comments["clash"].body();
            for line in [
                format!("Place: phase/r/phase-1-x: {OLD}"),
                format!("Place: phase/r/phase-2-y: {NEW}"),
                format!("Evidence: phase/r/phase-1-x: {OLD}"),
                format!("Evidence: phase/r/phase-2-y: {NEW}"),
            ] {
                check!(body.lines().any(|l| l == line), "{line}: {body}");
            }
            for phase in ["phase/r/phase-1-x", "phase/r/phase-2-y"] {
                let on_phase = repo.reviews_on("prv", phase)?;
                check_eq!(on_phase, Vec::<Value>::new(), "{phase} is left alone");
            }
        }

        // The refuter judges such a claim by the definition its finder was given,
        // and only where phases were compared.
        let (_, compared) = sweep(&both, vec![clash.clone()], confirmed.clone())?;
        let (_, alone) = sweep(&json!([]), vec![clash], confirmed)?;
        let of_roadmap = |agent: &Agent, role: &str| -> Result<AgentCall, Failure> {
            let mut calls = agent.calls_with(role).into_iter();
            calls
                .find(|c| c.prompt.contains(ROADMAP_DOCUMENT))
                .ok_or_else(|| Failure::Check(format!("{role} of the roadmap")))
        };
        let [finder, refuter] = ["find:", "refute:"].map(|role| {
            Ok::<_, Failure>((of_roadmap(&compared, role)?, of_roadmap(&alone, role)?))
        });
        let (finder, refuter) = (finder?, refuter?);
        let told = added(&finder.0, &finder.1);
        let shared: Vec<_> = added(&refuter.0, &refuter.1)
            .into_iter()
            .filter(|l| told.contains(l))
            .collect();
        check_eq!(shared.len(), 1, "one definition for both: {told:?}");
        for call in compared.calls() {
            let given = call.prompt.lines().any(|l| l == shared[0]);
            let compares = call.prompt.contains(ROADMAP_DOCUMENT);
            check_eq!(given, compares, "{}: the definition", call.label);
        }
        Ok(())
    });
}
