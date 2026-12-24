//! What makes a plan review send the plan back, and what makes it ask a person.
//! Only a claim its refuter checked does either: a contradiction, a citation of
//! something that does not exist, a broken written rule or a structural problem.
//! Each scenario drives the real engine, driver or pipeline with a scripted
//! fleet, and the reviews that later rounds read are written by the real `rdm`.

use serde_json::{Value, json};

use crate::contract::rules;
use crate::disposition::{fates, land_plan, panel, plan_args, recorded};
use crate::driver::{LEGACY_SHAPES, legacy_body};
use crate::plan_driver::{drive_real, plan_repo};
use crate::plan_fixture::{PlanRepo, Run};
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, Failure, Js, Lib, PLAN_ENGINE, Reply, broken_step, bundle_reply, contradiction, find,
    ids, listed, merge, missing_citation, observation, place, plant, run_driver, run_real,
    structural,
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

/// The one plan step that breaks the rule `anchor` of the document `source`.
fn breaks(source: &str, anchor: &str) -> Value {
    let rule = json!({ "source": source, "anchor": anchor, "text": "Never do that." });
    json!({ "architectural-fit": [broken_step("step", source, json!({ "rule": rule }))] })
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

/// A pinned checkout that cannot be verified is one claim, and nobody can check
/// it: editing the plan would not repair a pin.
#[test]
fn a_checkout_that_cannot_be_verified_goes_to_a_person() {
    run_real(|lib| {
        let found = json!({ "code-change": [
            missing_citation("pin", "the pinned checkout", json!({}))] });
        let error = "fatal: not a git repository";
        let verdicts = json!({ "pin": { "verdict": "could-not-run", "found": error } });
        let (r, _) = engine(lib, json!({}), found, verdicts)?;
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        check_eq!(
            r["reason"],
            json!(format!("[plan] nobody could check pin: {error}")),
            "the person sees the error"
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
            let first = call.prompt.contains("phase-1-x");
            if call.label.starts_with("find:") {
                let specification = call.label == "find:plan:specification";
                let phase = first || call.prompt.contains("phase-2-y");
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
