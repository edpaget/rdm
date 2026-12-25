//! What makes a code review send work back: a defect its refuter reproduced, a
//! failed acceptance criterion among them, a broken architecture rule or a
//! structural problem, and nothing else. Each scenario drives the real engine or
//! the real pipeline with a scripted fleet that states what the reviewers claim
//! and what the refuters say.

use serde_json::{Value, json};

use crate::disposition::{fates, panel, panel_with_ac, recorded};
use crate::driver::{Fx, fixture, land, persist_args};
use crate::guidance::drive_as;
use crate::support::{
    Agent, Failure, Js, Lib, Reply, bundle_reply, defect, demonstrated, failed, find, ids, listed,
    merge, not_demonstrable, observation, plant, run_real, structural, violation,
};

/// The seven reviewers of a full code review.
const REVIEWERS: [&str; 7] = [
    "ac",
    "correctness",
    "tests",
    "architecture",
    "api-docs",
    "changelog",
    "security",
];

/// The code engine on `fx` with `extra` arguments; the reviewers report `found`
/// by reviewer, and the refuters answer `verdicts` by finding.
fn engine(
    lib: &Lib,
    fx: &Fx,
    extra: Value,
    found: Value,
    verdicts: Value,
) -> Result<(Value, Agent), Failure> {
    let agent = panel(found, verdicts, None);
    let args = merge(&[persist_args(&fx.roadmap_pin), extra]);
    let result = drive_as(lib, args, &agent)?;
    Ok((result, agent))
}

/// The finding `id` of an engine result.
fn reported(result: &Value, id: &str) -> Result<Value, Failure> {
    find(result, "findings", id)
        .cloned()
        .ok_or_else(|| Failure::Check(format!("no finding {id}: {result}")))
}

/// The comment of `review` about finding `id`.
fn comment(js: &mut Js, review: &Value, id: &str) -> Result<(Value, String), Failure> {
    for c in review["comments"].as_array().into_iter().flatten() {
        let header = js.call("parseCommentHeader", vec![c["body"].clone()])?;
        if header["findingId"] == json!(id) {
            return Ok((header, c["body"].as_str().unwrap_or_default().to_owned()));
        }
    }
    Err(Failure::Check(format!("no comment on {id}: {review}")))
}

/// `finding` without `key`.
fn without(mut finding: Value, key: &str) -> Value {
    if let Some(o) = finding.as_object_mut() {
        o.remove(key);
    }
    finding
}

// --- Observations never gate ----------------------------------------------------------

#[test]
fn a_review_of_observations_only_is_reviewed_with_no_refuter() {
    run_real(|lib| {
        let fx = fixture()?;
        let mut found = json!({});
        for dim in REVIEWERS {
            found[dim] = json!([observation(&format!("{dim}-note"), json!({}))]);
        }
        let (r, agent) = engine(lib, &fx, json!({}), found, json!({}))?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome: {r}");
        check_eq!(ids(&r, "findings").len(), 7, "every one is recorded");
        check!(
            agent.calls_with("refute:").is_empty(),
            "no refuter: {:?}",
            agent.labels()
        );
        Ok(())
    });
}

#[test]
fn a_claim_without_its_evidence_is_an_observation() {
    run_real(|lib| {
        let fx = fixture()?;
        let steps = |command: &str| json!({ "command": command, "expected": "0", "observed": "1" });
        let place = json!({ "path": "src/a.rs", "quote": "one copy" });
        let rule = |source: &str| json!({ "source": source, "anchor": "R", "text": "Never." });
        let source = "docs/rules.md";
        let claims = [
            (
                "defect",
                without(defect("no-steps", json!({})), "reproduction"),
            ),
            (
                "defect",
                defect("blank-command", json!({ "reproduction": steps(" ") })),
            ),
            (
                "defect",
                defect("no-object", json!({ "reproduction": "run it" })),
            ),
            (
                "violation",
                without(violation("no-rule", source, json!({})), "rule"),
            ),
            (
                "violation",
                violation("no-source", "", json!({ "rule": rule("") })),
            ),
            (
                "violation",
                without(violation("no-quote", source, json!({})), "quote"),
            ),
            (
                "violation",
                without(violation("no-path", source, json!({})), "path"),
            ),
            (
                "structural",
                structural("one-place", json!({ "places": [place] })),
            ),
            (
                "structural",
                structural("no-places", json!({ "places": null })),
            ),
            (
                "structural",
                structural("own-word", json!({ "problem": "ugly" })),
            ),
            (
                "blocking",
                observation("own-kind", json!({ "kind": "blocking" })),
            ),
            ("none", without(observation("no-kind", json!({})), "kind")),
        ];
        let found: Vec<&Value> = claims.iter().map(|(_, f)| f).collect();
        let (r, agent) = engine(
            lib,
            &fx,
            json!({}),
            json!({ "architecture": found }),
            json!({}),
        )?;
        check_eq!(r["outcome"], json!("reviewed"), "the outcome: {r}");
        check!(
            agent.calls_with("refute:").is_empty(),
            "no refuter: {:?}",
            agent.labels()
        );
        for (claimed, f) in &claims {
            let id = f["id"].as_str().unwrap_or_default();
            let kept = reported(&r, id)?;
            check_eq!(
                (&kept["kind"], &kept["claimedKind"], &kept["what_fails"]),
                (&json!("observation"), &json!(claimed), &f["what_fails"]),
                "{id}: kept, with what it claimed"
            );
        }
        Ok(())
    });
}

// --- Defects ----------------------------------------------------------------------------

#[test]
fn only_a_reproduced_defect_sends_the_work_back() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (verdict, outcome, disposition) in [
            ("confirmed", "rework", "confirmed"),
            ("not-reproduced", "reviewed", "not-reproduced"),
            ("not-behavioral", "reviewed", "observation"),
            ("could-not-run", "escalated", "could-not-run"),
        ] {
            let fx = fixture()?;
            let said = "the linker is missing on this machine";
            let (r, _) = engine(
                lib,
                &fx,
                json!({}),
                json!({ "correctness": [defect("claim", json!({}))] }),
                json!({ "claim": { "verdict": verdict, "found": said } }),
            )?;
            check_eq!(r["outcome"], json!(outcome), "{verdict}: {r}");
            check_eq!(
                r["reason"]
                    .as_str()
                    .is_some_and(|s| s.contains("claim") && s.contains(said)),
                verdict == "could-not-run",
                "{verdict}: only an escalation names the finding and the cause: {r}"
            );
            // What the review records: the verdict, what the reviewer showed and
            // what the refuter saw.
            let (review, _) = land(&fx, &r)?;
            let (header, body) = comment(&mut js, &review, "claim")?;
            check_eq!(
                (&header["disposition"], &header["verdict"]),
                (&json!(disposition), &json!(verdict)),
                "{verdict}: {body}"
            );
            let demoted = verdict == "not-behavioral";
            check_eq!(
                header["kind"],
                json!(if demoted { "observation" } else { "defect" }),
                "{verdict}: {body}"
            );
            for text in ["run claim", said] {
                check!(body.contains(text), "{verdict}: {text}: {body}");
            }
            check_eq!(
                body.lines().any(|l| l == "Claimed as: defect"),
                demoted,
                "{verdict}: {body}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_confirmed_defect_beside_one_nobody_could_run_reworks() {
    run_real(|lib| {
        let fx = fixture()?;
        let (r, _) = engine(
            lib,
            &fx,
            json!({ "gate": true }),
            json!({ "correctness": [defect("seen", json!({})), defect("unseen", json!({}))] }),
            json!({ "unseen": { "verdict": "could-not-run", "found": "no network" } }),
        )?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        check!(
            r["gateCommands"].as_array().is_some_and(|c| !c.is_empty()),
            "a finished review writes its status: {r}"
        );
        check_eq!(
            reported(&r, "unseen")?["found"],
            json!("no network"),
            "and the other defect still says why"
        );
        Ok(())
    });
}

#[test]
fn a_reproduced_defect_that_is_excused_does_not_gate() {
    run_real(|lib| {
        let fx = fixture()?;
        let premise = json!({ "document": "docs/guidance/trust.md", "anchor": "TRUST-1" });
        let settled = "rdm:review/2026-01-01-1200-ab12#c3";
        for (what, said, disposition) in [
            ("a premise", json!({ "premise": premise }), "observation"),
            ("a repeat", json!({ "repeats": settled }), "observation"),
            ("scope", json!({ "inScope": false }), "out-of-scope"),
        ] {
            let (r, _) = engine(
                lib,
                &fx,
                json!({ "settled": [settled] }),
                json!({ "correctness": [defect("claim", json!({}))] }),
                json!({ "claim": said }),
            )?;
            check_eq!(r["outcome"], json!("reviewed"), "{what}: {r}");
            check_eq!(
                reported(&r, "claim")?["disposition"],
                json!(disposition),
                "{what}"
            );
        }
        Ok(())
    });
}

/// A correction is recorded whatever the verdict it came with, and never gates.
#[test]
fn a_correction_is_recorded_beside_any_verdict() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for verdict in [
            "confirmed",
            "not-reproduced",
            "not-behavioral",
            "could-not-run",
        ] {
            let fx = fixture()?;
            let (r, _) = engine(
                lib,
                &fx,
                json!({}),
                json!({ "correctness": [defect("claim", json!({}))] }),
                json!({ "claim": { "verdict": verdict, "correction": "only on retry" } }),
            )?;
            let (review, _) = land(&fx, &r)?;
            let (header, _) = comment(&mut js, &review, "claim.correction")?;
            check_eq!(
                (
                    &header["kind"],
                    &header["disposition"],
                    &header["whatFails"]
                ),
                (
                    &json!("observation"),
                    &json!("correction"),
                    &json!("only on retry")
                ),
                "{verdict}"
            );
        }
        Ok(())
    });
}

// --- Opting in to running the change --------------------------------------------------------

#[test]
fn without_a_worktree_id_nothing_is_run_and_the_result_names_the_setting() {
    run_real(|lib| {
        let fx = fixture()?;
        let not_opted_in = json!({ "worktreeId": null, "gate": true });
        let claim = json!([defect("claim", json!({}))]);
        let (r, agent) = engine(
            lib,
            &fx,
            not_opted_in.clone(),
            json!({ "correctness": claim }),
            json!({}),
        )?;
        check!(
            agent.calls_with("refute:").is_empty(),
            "no refuter: {:?}",
            agent.labels()
        );
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        check!(
            r["reason"]
                .as_str()
                .is_some_and(|s| s.contains("claim") && s.contains("worktreeId")),
            "the reason names the finding and the setting: {r}"
        );
        for key in ["worktreeCleanupScript", "gateCommands"] {
            check!(r.get(key).is_none(), "no {key}: {r}");
        }

        // Beside something that gates, the review is finished and the finding
        // carries the text.
        let (r, agent) = engine(
            lib,
            &fx,
            not_opted_in,
            json!({ "correctness": claim, "architecture": [structural("twice", json!({}))] }),
            json!({}),
        )?;
        check_eq!(
            agent.calls_with("refute:").len(),
            1,
            "only the reading refuter: {:?}",
            agent.labels()
        );
        check_eq!(r["outcome"], json!("rework"), "{r}");
        let kept = reported(&r, "claim")?;
        check_eq!(kept["disposition"], json!("could-not-run"), "{kept}");
        check!(
            kept["found"]
                .as_str()
                .is_some_and(|s| s.contains("worktreeId")),
            "{kept}"
        );
        Ok(())
    });
}

/// A review of a loose diff has no commit to run anything at, so asking for a
/// `worktreeId`, which it would refuse, helps nobody.
#[test]
fn a_review_without_an_item_does_not_ask_for_a_worktree_id() {
    run_real(|lib| {
        let agent = panel(
            json!({ "correctness": [defect("claim", json!({}))] }),
            json!({}),
            None,
        );
        let args = json!({ "mode": "code", "context": { "target": "a loose diff" } });
        let r = drive_as(lib, args, &agent)?;
        let kept = find(&r, "survivors", "claim")
            .cloned()
            .ok_or_else(|| Failure::Check(format!("no survivor: {r}")))?;
        check_eq!(kept["disposition"], json!("could-not-run"), "{kept}");
        let why = kept["found"].as_str().unwrap_or_default();
        check!(!why.is_empty() && !why.contains("worktreeId"), "{why}");
        Ok(())
    });
}

// --- Broken rules ---------------------------------------------------------------------------

/// The project's review rules, as a caller lists them.
pub(crate) fn rules() -> Value {
    json!([
        { "path": "docs/architecture.md", "kind": "architecture" },
        { "path": "docs/practice.md", "kind": "practice" },
        { "path": "docs/trust.md", "kind": "premise" },
    ])
}

#[test]
fn only_a_broken_architecture_rule_gates() {
    run_real(|lib| {
        let fx = fixture()?;
        // What the reviewer itself says about the rule's kind decides nothing.
        let claims_architecture = json!({ "rule": { "source": "docs/practice.md", "anchor": "R",
            "text": "Never.", "kind": "architecture" } });
        for (source, extra, outcome, disposition, kind) in [
            (
                "docs/architecture.md",
                json!({}),
                "rework",
                "confirmed",
                json!("architecture"),
            ),
            (
                "./docs/architecture.md",
                json!({}),
                "rework",
                "confirmed",
                json!("architecture"),
            ),
            (
                "docs/practice.md",
                json!({}),
                "reviewed",
                "advisory",
                json!("practice"),
            ),
            (
                "docs/practice.md",
                claims_architecture,
                "reviewed",
                "advisory",
                json!("practice"),
            ),
            (
                "docs/trust.md",
                json!({}),
                "reviewed",
                "advisory",
                Value::Null,
            ),
            (
                "CONTRIBUTING.md",
                json!({}),
                "reviewed",
                "advisory",
                Value::Null,
            ),
        ] {
            let (r, _) = engine(
                lib,
                &fx,
                json!({ "rules": rules() }),
                json!({ "tests": [violation("broken", source, extra.clone())] }),
                json!({}),
            )?;
            check_eq!(r["outcome"], json!(outcome), "{source}, {extra}: {r}");
            let kept = reported(&r, "broken")?;
            check_eq!(
                (&kept["disposition"], &kept["rule"]["kind"]),
                (&json!(disposition), &kind),
                "{source}, {extra}"
            );
        }
        // With no list, no rule is known to be one of architecture.
        let (r, _) = engine(
            lib,
            &fx,
            json!({}),
            json!({ "tests": [violation("broken", "docs/architecture.md", json!({}))] }),
            json!({}),
        )?;
        check_eq!(r["outcome"], json!("reviewed"), "no rules passed: {r}");
        Ok(())
    });
}

#[test]
fn a_reading_verdict_other_than_confirmed_gates_nothing() {
    run_real(|lib| {
        let fx = fixture()?;
        for (verdict, disposition) in [
            ("pre-existing", Some("observation")),
            ("not-reproduced", None),
        ] {
            let said = json!({ "verdict": verdict });
            let (r, _) = engine(
                lib,
                &fx,
                json!({ "rules": rules() }),
                json!({
                    "tests": [violation("broken", "docs/architecture.md", json!({}))],
                    "architecture": [structural("twice", json!({}))],
                }),
                json!({ "broken": said, "twice": said }),
            )?;
            check_eq!(r["outcome"], json!("reviewed"), "{verdict}: {r}");
            for id in ["broken", "twice"] {
                let kept = find(&r, "findings", id).map(|f| f["disposition"].clone());
                check_eq!(kept, disposition.map(|d| json!(d)), "{verdict}, {id}");
            }
        }
        Ok(())
    });
}

// --- Structural problems ----------------------------------------------------------------------

#[test]
fn a_structural_problem_gates_when_its_places_prove_it() {
    run_real(|lib| {
        let fx = fixture()?;
        for (dim, outcome, kind, refuters) in [
            ("architecture", "rework", "structural", 1),
            // No other reviewer may claim one.
            ("correctness", "reviewed", "observation", 0),
        ] {
            let (r, agent) = engine(
                lib,
                &fx,
                json!({}),
                json!({ dim: [structural("twice", json!({}))] }),
                json!({}),
            )?;
            check_eq!(r["outcome"], json!(outcome), "{dim}: {r}");
            check_eq!(reported(&r, "twice")?["kind"], json!(kind), "{dim}");
            check_eq!(agent.calls_with("refute:").len(), refuters, "{dim}");
        }
        Ok(())
    });
}

/// The implementer acts on the comment alone, so it carries the rule or the
/// places, and says which other findings the same refuter call judged.
#[test]
fn a_review_records_the_evidence_of_what_was_read_together() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let (r, agent) = engine(
            lib,
            &fx,
            json!({ "rules": rules() }),
            json!({ "architecture": [
                violation("layers", "docs/architecture.md", json!({})),
                violation("unlisted", "CONTRIBUTING.md", json!({})),
                structural("twice", json!({})),
            ] }),
            json!({}),
        )?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        check_eq!(
            agent.calls_with("refute:").len(),
            1,
            "one call read all three: {:?}",
            agent.labels()
        );
        let (review, _) = land(&fx, &r)?;
        for (id, lines) in [
            (
                "layers",
                vec![
                    "Rule: docs/architecture.md#RULE-1 (kind: architecture): Never do that.",
                    "Checked together with: unlisted, twice",
                ],
            ),
            (
                "unlisted",
                vec![
                    "Rule: CONTRIBUTING.md#RULE-1 (kind: none declared): Never do that.",
                    "Checked together with: layers, twice",
                ],
            ),
            (
                "twice",
                vec![
                    "Problem: duplicated-logic",
                    "Place: src/twice.rs: the new copy",
                    "Place: src/old.rs: the old one",
                    "Checked together with: layers, unlisted",
                ],
            ),
        ] {
            let (_, body) = comment(&mut js, &review, id)?;
            for line in lines {
                check!(body.lines().any(|l| l == line), "{id}: {line}: {body}");
            }
        }
        Ok(())
    });
}

// --- How the claims are shared out ---------------------------------------------------------------

/// The findings every refuter call was handed, by the pipeline's references.
fn bundles(agent: &Agent) -> Vec<Vec<String>> {
    agent
        .calls_with("refute:")
        .iter()
        .map(|c| {
            listed(c)
                .iter()
                .map(|f| f["finding"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .collect()
}

#[test]
fn every_defect_is_checked_whatever_their_number() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let claims: Vec<Value> = (0..20)
            .map(|n| {
                let file = format!("src/{}.rs:{n}", n % 12);
                defect(&format!("d{n}"), json!({ "location": file }))
            })
            .collect();
        for ctx in [
            json!({ "target": "T" }),
            json!({ "target": "T", "maxRefutations": 0 }),
        ] {
            let agent = Agent::planted(plant(&[("correctness", json!(claims))]), json!({}));
            let out = js.code_review(&agent, ctx.clone())?;
            let mut checked = agent.refuted_ids();
            checked.sort();
            let mut want: Vec<String> = (0..20).map(|n| format!("d{n}")).collect();
            want.sort();
            check_eq!(checked, want, "{ctx}: each once");
            check_eq!(agent.calls_with("refute:").len(), 12, "{ctx}: one per file");
            for f in out["survivors"].as_array().into_iter().flatten() {
                check_eq!(f["disposition"], json!("confirmed"), "{ctx}: {f}");
                check!(f.get("unrefutedReason").is_none(), "{ctx}: {f}");
            }
            check_eq!(ids(&out, "survivors").len(), 20, "{ctx}: all are kept");
        }
        Ok(())
    });
}

#[test]
fn defects_of_one_file_share_a_call_and_keep_their_own_verdicts() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        // Two reviewers used one id, and the references tell the two apart.
        let at = |location: &str, what: &str| {
            defect("same", json!({ "location": location, "what_fails": what }))
        };
        let base = Agent::planted(
            plant(&[
                (
                    "correctness",
                    json!([at("src/a.rs:1", "first"), at("src/b.rs:1", "other")]),
                ),
                ("tests", json!([at("src/a.rs:90", "second")])),
            ]),
            json!({}),
        );
        // Rows in the reverse order, so only their references can match them.
        let agent = Agent::scripted(move |call| {
            if !call.label.starts_with("refute:") {
                return base.reply_for(call);
            }
            let rows: Vec<Value> = listed(call)
                .iter()
                .rev()
                .map(|f| {
                    let real = f["what_fails"] != json!("second");
                    json!({ "finding": f["finding"], "found": f["what_fails"],
                            "verdict": if real { "confirmed" } else { "not-reproduced" } })
                })
                .collect();
            Reply::Value(json!({ "verdicts": rows }))
        });
        let out = js.code_review(&agent, json!({ "target": "T" }))?;
        check_eq!(bundles(&agent), [vec!["c0", "c2"], vec!["c1"]], "two calls");
        let texts = |list: &Value| -> Vec<Value> {
            let of = |f: &Value| json!([f["what_fails"], f["found"]]);
            list.as_array().into_iter().flatten().map(of).collect()
        };
        check_eq!(
            texts(&out["survivors"]),
            [json!(["first", "first"]), json!(["other", "other"])],
            "confirmed"
        );
        check_eq!(
            texts(&out["record"]["dropped"]),
            [json!(["second", "second"])],
            "not reproduced"
        );
        Ok(())
    });
}

#[test]
fn the_record_says_which_findings_shared_a_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let at = |id: &str, location: &str| defect(id, json!({ "location": location }));
        let agent = Agent::planted(
            plant(&[
                (
                    "correctness",
                    json!([
                        at("one", "src/a.rs:1"),
                        at("alone", "src/b.rs:1"),
                        at("two", "src/a.rs:9")
                    ]),
                ),
                (
                    "tests",
                    json!([
                        violation("rule", "docs/rules.md", json!({})),
                        observation("note", json!({}))
                    ]),
                ),
            ]),
            json!({}),
        );
        let out = js.code_review(&agent, json!({ "target": "T" }))?;
        check_eq!(
            out["record"]["calls"],
            json!([
                { "label": "refute:code:c0+c2", "findings": ["one", "two"] },
                { "label": "refute:code:c1", "findings": ["alone"] },
                { "label": "refute:code:reading", "findings": ["rule"] },
            ]),
            "every call with what it carried"
        );
        for (id, others) in [
            ("one", json!(["two"])),
            ("two", json!(["one"])),
            ("alone", Value::Null),
            ("rule", Value::Null),
        ] {
            let kept = find(&out, "survivors", id).map(|f| f["checkedWith"].clone());
            check_eq!(kept, Some(others), "{id}: the others of its call");
        }
        Ok(())
    });
}

#[test]
fn everything_that_is_read_goes_to_one_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let rule = |id: &str| violation(id, "docs/rules.md", json!({}));
        let agent = Agent::planted(
            plant(&[
                ("tests", json!([rule("v1"), rule("v2")])),
                (
                    "architecture",
                    json!([
                        structural("s1", json!({})),
                        rule("v3"),
                        structural("s2", json!({}))
                    ]),
                ),
            ]),
            json!({}),
        );
        js.code_review(&agent, json!({ "target": "T" }))?;
        check_eq!(
            bundles(&agent),
            [vec!["c0", "c1", "c2", "c3", "c4"]],
            "one call with all five"
        );
        Ok(())
    });
}

// --- A refuter call that fails -----------------------------------------------------------------

/// Two defects in two files, a broken architecture rule and one that is not.
fn four_claims() -> Value {
    json!({
        "correctness": [defect("down", json!({})), defect("up", json!({}))],
        "tests": [
            violation("practice", "docs/practice.md", json!({})),
        ],
    })
}

/// [`panel`] whose refuter calls that carry finding `id` answer `reply`.
fn failing(id: &'static str, found: Value, verdicts: Value, reply: Reply) -> Agent {
    let base = panel(found, verdicts, None);
    Agent::scripted(move |call| {
        if call.label.starts_with("refute:") && listed(call).iter().any(|f| f["id"] == json!(id)) {
            reply.clone()
        } else {
            base.reply_for(call)
        }
    })
}

#[test]
fn a_failed_defect_call_costs_only_its_own_findings() {
    run_real(|lib| {
        let fx = fixture()?;
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "rules": rules() })]);
        let row =
            |finding: &str| json!({ "finding": finding, "verdict": "confirmed", "found": "seen" });
        for (what, reply) in [
            ("a crash", Reply::Throw("refuter down".into())),
            ("no reply", Reply::Null),
            ("no verdict", Reply::Value(json!({ "verdicts": [] }))),
            (
                "a verdict on another call's finding",
                Reply::Value(json!({ "verdicts": [row("c1")] })),
            ),
            (
                "two verdicts on one finding",
                Reply::Value(json!({ "verdicts": [row("c0"), row("c0")] })),
            ),
        ] {
            let verdicts = json!({ "up": { "verdict": "not-reproduced" } });
            let agent = failing("down", four_claims(), verdicts, reply);
            let r = drive_as(lib, args.clone(), &agent)?;
            check_eq!(r["outcome"], json!("escalated"), "{what}: {r}");
            check_eq!(
                reported(&r, "down")?["disposition"],
                json!("could-not-run"),
                "{what}"
            );
            check!(
                find(&r, "findings", "up").is_none(),
                "{what}: the other defect call's verdict stands: {r}"
            );
            check_eq!(
                reported(&r, "practice")?["disposition"],
                json!("advisory"),
                "{what}: and the reading call's"
            );
            check_eq!(
                agent.calls_with("refute:code:c0").len(),
                2,
                "{what}: tried twice"
            );
        }
        Ok(())
    });
}

#[test]
fn a_reply_that_lacks_one_verdict_is_a_failed_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let here = json!({ "location": "src/a.rs:1" });
        let base = Agent::planted(
            plant(&[(
                "correctness",
                json!([defect("one", here.clone()), defect("two", here)]),
            )]),
            json!({}),
        );
        let agent = Agent::scripted(move |call| {
            let reply = base.reply_for(call);
            match reply {
                Reply::Value(mut v) if call.label.starts_with("refute:") => {
                    v["verdicts"].as_array_mut().and_then(Vec::pop);
                    Reply::Value(v)
                }
                other => other,
            }
        });
        let out = js.code_review(&agent, json!({ "target": "T" }))?;
        for id in ["one", "two"] {
            check_eq!(
                find(&out, "survivors", id).map(|f| f["disposition"].clone()),
                Some(json!("could-not-run")),
                "{id}: neither verdict is used"
            );
        }
        Ok(())
    });
}

#[test]
fn a_failed_reading_call_escalates_when_one_of_its_findings_could_gate() {
    run_real(|lib| {
        let fx = fixture()?;
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "rules": rules() })]);
        let practice = violation("practice", "docs/practice.md", json!({}));
        let architecture = violation("rule", "docs/architecture.md", json!({}));
        for (what, beside, outcome) in [
            ("only advisory", None, "reviewed"),
            ("an architecture rule", Some(architecture), "escalated"),
            (
                "a structural problem",
                Some(structural("twice", json!({}))),
                "escalated",
            ),
        ] {
            let mut read = vec![practice.clone()];
            read.extend(beside);
            let found = json!({ "architecture": read });
            let down = Reply::Throw("refuter down".into());
            let agent = failing("practice", found, json!({}), down);
            let r = drive_as(lib, args.clone(), &agent)?;
            check_eq!(r["outcome"], json!(outcome), "{what}: {r}");
            check_eq!(
                reported(&r, "practice")?["disposition"],
                json!("could-not-run"),
                "{what}"
            );
        }
        Ok(())
    });
}

// --- Acceptance criteria ------------------------------------------------------------------------

const WORKS: &str = "AC1: `rdm x` prints the total";
const FAILS: &str = "AC2: an empty file is refused";
const RECORD: &str = "AC3: the review of phase 6 was approved";
const REWRITE: &str = "`rdm review list` prints an approved review of phase 6";

/// The code engine whose `ac` reviewer reports the table `rows` and nothing
/// else; the refuters answer `verdicts` by finding.
fn judged(
    lib: &Lib,
    fx: &Fx,
    extra: Value,
    rows: Value,
    verdicts: Value,
) -> Result<(Value, Agent), Failure> {
    let agent = panel_with_ac(rows, json!({}), verdicts, None);
    let args = merge(&[persist_args(&fx.roadmap_pin), extra]);
    Ok((drive_as(lib, args, &agent)?, agent))
}

/// The evidence that the stored summary of `review` ends with.
pub(crate) fn stored_evidence(review: &Value) -> Result<Value, Failure> {
    let summary = review["body"].as_str().unwrap_or_default();
    summary
        .split_once("Review evidence:\n")
        .and_then(|(_, json)| serde_json::from_str(json.trim()).ok())
        .ok_or_else(|| Failure::Check(format!("no evidence in the summary: {summary}")))
}

/// The table of criteria in the stored summary of `review`.
fn stored_table(review: &Value) -> Result<Vec<Value>, Failure> {
    let evidence = stored_evidence(review)?;
    Ok(evidence["acTable"].as_array().cloned().unwrap_or_default())
}

fn has_lines(what: &str, body: &str, lines: &[String]) -> Result<(), Failure> {
    for line in lines {
        check!(body.lines().any(|l| l == line), "{what}: {line}: {body}");
    }
    Ok(())
}

#[test]
fn a_criterion_nothing_can_show_is_recorded_with_its_rewrite() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let rows = json!([demonstrated(WORKS), not_demonstrable(RECORD, REWRITE)]);
        let (r, agent) = judged(lib, &fx, json!({}), rows.clone(), json!({}))?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        check!(
            agent.calls_with("refute:").is_empty(),
            "no refuter: {:?}",
            agent.labels()
        );
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        check_eq!(
            review["comments"].as_array().map(Vec::len),
            Some(1),
            "a demonstrated row is no finding: {review}"
        );
        let (header, body) = comment(&mut js, &review, "criterion-2")?;
        check_eq!(
            (
                &header["kind"],
                &header["disposition"],
                &header["dimension"]
            ),
            (&json!("observation"), &json!("observation"), &json!("ac")),
            "{body}"
        );
        check!(
            header["whatFails"]
                .as_str()
                .is_some_and(|w| w.contains(RECORD)),
            "the claim names the criterion: {header}"
        );
        has_lines(
            "the comment",
            &body,
            &[
                format!("Criterion (not-demonstrable): {RECORD}"),
                "Why: it records a past event".to_owned(),
                format!("Recommendation: {REWRITE}"),
            ],
        )?;
        let table = stored_table(&review)?;
        check_eq!(table[0], rows[0], "the first row is what the reviewer gave");
        check_eq!(
            (&table[1]["verdict"], &table[1]["finding"]),
            (&json!("not-demonstrable"), &json!("criterion-2")),
            "{table:?}"
        );
        Ok(())
    });
}

#[test]
fn a_failed_criterion_reworks_with_its_command_and_output() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let rows = json!([demonstrated(WORKS), failed(FAILS, "src/a.rs:4")]);
        let saw = json!({ "criterion-2": { "found": "it exits 0 on an empty file" } });
        let (r, agent) = judged(lib, &fx, json!({}), rows, saw)?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        check_eq!(agent.calls_with("refute:").len(), 1, "one refuter call");
        let handed = listed(&agent.calls_with("refute:")[0]);
        check_eq!(handed[0]["criteria"], json!([FAILS]), "{handed:?}");

        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("request-changes"), "the verdict");
        let (header, body) = comment(&mut js, &review, "criterion-2")?;
        check_eq!(
            (&header["kind"], &header["disposition"]),
            (&json!("defect"), &json!("confirmed")),
            "{body}"
        );
        check!(
            header["whatFails"]
                .as_str()
                .is_some_and(|w| w.contains(FAILS) && w.contains("it printed 1")),
            "the claim says what fails, and how: {header}"
        );
        has_lines(
            "the comment",
            &body,
            &[
                format!("Criterion (failed): {FAILS}"),
                "Location: src/a.rs:4".to_owned(),
                "Reproduction: run the check".to_owned(),
                format!("Expected: {FAILS}"),
                "Observed: it printed 1".to_owned(),
                "Refuter: it exits 0 on an empty file".to_owned(),
            ],
        )?;
        let table = stored_table(&review)?;
        check_eq!(
            (&table[1]["verdict"], &table[1]["disposition"]),
            (&json!("failed"), &json!("confirmed")),
            "{table:?}"
        );
        check!(table[1].get("claimed").is_none(), "it stands: {table:?}");
        Ok(())
    });
}

#[test]
fn a_failure_that_only_reads_text_is_not_demonstrable() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let mut row = failed(FAILS, "src/a.rs:4");
        row["command"] = json!("grep -c refuse src/a.rs");
        let said = "the command only prints lines of source";
        let verdict = json!({ "criterion-1": { "verdict": "not-behavioral", "found": said } });
        let (r, _) = judged(lib, &fx, json!({}), json!([row]), verdict)?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        let (review, _) = land(&fx, &r)?;
        let (header, body) = comment(&mut js, &review, "criterion-1")?;
        check_eq!(header["disposition"], json!("observation"), "{body}");
        has_lines(
            "the comment",
            &body,
            &[
                format!("Criterion (not-demonstrable): {FAILS}"),
                format!("Refuter: {said}"),
                "Claimed as: defect".to_owned(),
            ],
        )?;
        let table = stored_table(&review)?;
        check_eq!(
            (
                &table[0]["verdict"],
                &table[0]["claimed"],
                &table[0]["found"]
            ),
            (&json!("not-demonstrable"), &json!("failed"), &json!(said)),
            "{table:?}"
        );
        Ok(())
    });
}

/// The reviewer and the refuter disagree about a criterion, which the author of
/// the item has to see, so it is not closed like another rejected claim.
#[test]
fn a_failure_not_reproduced_stays_an_open_observation() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let verdict = json!({ "criterion-1": { "verdict": "not-reproduced", "found": "refused" } });
        let rows = json!([failed(FAILS, "src/a.rs:4")]);
        let (r, _) = judged(lib, &fx, json!({}), rows, verdict)?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        let (review, _) = land(&fx, &r)?;
        check_eq!(
            fates(&recorded(&mut js, &review)?),
            json!({ "criterion-1": ["observation", "open"] }),
            "{review}"
        );
        check_eq!(
            stored_table(&review)?[0]["verdict"],
            json!("not-demonstrable"),
            "the table says so too"
        );
        Ok(())
    });
}

#[test]
fn a_failure_nobody_could_run_escalates() {
    run_real(|lib| {
        let fx = fixture()?;
        for (what, extra, verdict, cause) in [
            (
                "the refuter could not",
                json!({}),
                json!({ "verdict": "could-not-run", "found": "no network" }),
                "no network",
            ),
            (
                "nothing may be run",
                json!({ "worktreeId": null }),
                json!({}),
                "worktreeId",
            ),
        ] {
            let rows = json!([demonstrated(WORKS), failed(FAILS, "src/a.rs:4")]);
            let (r, _) = judged(lib, &fx, extra, rows, json!({ "criterion-2": verdict }))?;
            check_eq!(r["outcome"], json!("escalated"), "{what}: {r}");
            check!(
                r["reason"]
                    .as_str()
                    .is_some_and(|s| s.contains("criterion-2") && s.contains(cause)),
                "{what}: the reason names the finding and the cause: {r}"
            );
            let row = &r["acTable"][1];
            check_eq!(
                (&row["verdict"], &row["disposition"]),
                (&json!("failed"), &json!("could-not-run")),
                "{what}: {row}"
            );
        }
        Ok(())
    });
}

/// The item asks for it, whatever the approved plan covers.
#[test]
fn a_criterion_is_never_out_of_scope() {
    run_real(|lib| {
        let fx = fixture()?;
        let rows = json!([failed(FAILS, "src/a.rs:4")]);
        let outside = json!({ "criterion-1": { "inScope": false } });
        let (r, _) = judged(lib, &fx, json!({}), rows, outside)?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        check_eq!(
            reported(&r, "criterion-1")?["disposition"],
            json!("confirmed"),
            "{r}"
        );
        Ok(())
    });
}

#[test]
fn an_incomplete_row_does_not_gate() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let rows = json!([
            without(failed(FAILS, "src/a.rs:4"), "output"),
            without(demonstrated(WORKS), "command"),
        ]);
        let (r, agent) = judged(lib, &fx, json!({}), rows, json!({}))?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        check!(
            agent.calls_with("refute:").is_empty(),
            "nothing to run: {:?}",
            agent.labels()
        );
        for (n, claimed) in ["failed", "demonstrated"].iter().enumerate() {
            let row = &r["acTable"][n];
            check_eq!(
                (&row["verdict"], &row["claimed"]),
                (&json!("not-demonstrable"), &json!(claimed)),
                "{row}"
            );
        }
        // Every row says what it is about, also the one that claimed no failure.
        let (review, _) = land(&fx, &r)?;
        for (id, criterion) in [("criterion-1", FAILS), ("criterion-2", WORKS)] {
            let (header, body) = comment(&mut js, &review, id)?;
            check!(
                header["whatFails"]
                    .as_str()
                    .is_some_and(|w| w.contains(criterion)),
                "{id}: {body}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_table_of_unknown_verdicts_is_no_review() {
    run_real(|lib| {
        let fx = fixture()?;
        let old = json!({ "criterion": WORKS, "status": "FAIL", "evidence": "src/a.rs:4" });
        let word = json!({ "criterion": WORKS, "verdict": "partial", "command": "run it" });
        let blank = demonstrated(" ");
        for bad in [old, word, blank, json!("AC1 holds")] {
            let rows = json!([demonstrated(FAILS), bad]);
            let (r, _) = judged(lib, &fx, json!({}), rows, json!({}))?;
            check_eq!(r["outcome"], json!("escalated"), "{bad}: {r}");
            check_eq!(r["reviewCoverage"]["failed"], json!(["ac"]), "{bad}: {r}");
            check_eq!(r["findings"], json!([]), "{bad}: it reported nothing");
        }
        Ok(())
    });
}

/// `ac` and `correctness` report one failure. Its unit is one finding with both
/// commands, and it still settles the criterion.
#[test]
fn one_failure_from_two_reviewers_gates_once() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let agent = panel_with_ac(
            json!([failed(FAILS, "src/a.rs:4")]),
            json!({ "correctness": [defect("claim", json!({ "location": "src/a.rs:9" }))] }),
            json!({}),
            Some(vec!["c0", "c1"]),
        );
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        let calls = agent.calls_with("refute:");
        check_eq!(calls.len(), 1, "one call: {:?}", agent.labels());
        let steps: Vec<Value> = listed(&calls[0])
            .iter()
            .flat_map(|f| f["reproductions"].as_array().cloned().unwrap_or_default())
            .map(|r| r["command"].clone())
            .collect();
        check_eq!(steps, ["run the check", "run claim"], "both reproductions");
        check_eq!(ids(&r, "findings"), ["criterion-1"], "one finding");
        check_eq!(r["acTable"][0]["disposition"], json!("confirmed"), "{r}");
        let (review, _) = land(&fx, &r)?;
        let (_, body) = comment(&mut js, &review, "criterion-1")?;
        has_lines(
            "the comment",
            &body,
            &[format!("Criterion (failed): {FAILS}")],
        )
    });
}

/// The code engine on `fx` whose `ac` reviewer reports the table `rows` and
/// whose `correctness` reviewer reports `found`; the consolidator answers
/// `clusters`, lists of the pipeline's references.
fn grouped(
    lib: &Lib,
    fx: &Fx,
    rows: Value,
    found: Value,
    clusters: Value,
) -> Result<(Value, Agent), Failure> {
    let base = panel_with_ac(rows, json!({ "correctness": found }), json!({}), None);
    let agent = Agent::scripted(move |call| {
        if !call.label.starts_with("consolidate:") {
            return base.reply_for(call);
        }
        let lists = clusters.as_array().into_iter().flatten();
        let clusters: Vec<Value> = lists
            .map(|ids| json!({ "ids": ids, "why": "one failure" }))
            .collect();
        Reply::Value(json!({ "clusters": clusters }))
    });
    Ok((drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?, agent))
}

/// A row of the table quotes no code, so its unit is anchored where the other
/// report of the failure is, and checked with the other defects of that file.
#[test]
fn a_merged_criterion_is_anchored_where_the_other_report_is() {
    const FILE: &str = "roadmap-work.txt";
    const OTHER: &str = "dir/roadmap-work.txt";
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let quoted = |id: &str, location: &str| {
            let at = json!({ "location": location, "path": FILE, "quote": "shipped" });
            defect(id, at)
        };
        let beside = defect("beside", json!({ "location": format!("{FILE}:1") }));
        let unplaced = without(failed(FAILS, ""), "location");
        let elsewhere = defect("elsewhere", json!({ "location": format!("{OTHER}:1") }));
        for (what, row, found, clusters) in [
            (
                "the row names the file",
                failed(FAILS, &format!("{FILE}:1")),
                vec![quoted("claim", "the first line"), beside.clone()],
                json!([["c0", "c1"], ["c2"]]),
            ),
            (
                "the row names no place",
                unplaced.clone(),
                vec![quoted("claim", &format!("{FILE}:1")), beside.clone()],
                json!([["c0", "c1"], ["c2"]]),
            ),
            (
                "the first report that has a location is about another file",
                unplaced,
                vec![elsewhere, quoted("claim", &format!("{FILE}:1")), beside],
                json!([["c0", "c1", "c2"], ["c3"]]),
            ),
        ] {
            let (r, agent) = grouped(lib, &fx, json!([row]), json!(found), clusters)?;
            check_eq!(ids(&r, "findings"), ["criterion-1", "beside"], "{what}");
            let handed: Vec<Vec<Value>> = agent
                .calls_with("refute:")
                .iter()
                .map(|call| listed(call).iter().map(|f| f["id"].clone()).collect())
                .collect();
            check_eq!(
                handed,
                [[json!("criterion-1"), json!("beside")]],
                "{what}: one call for the file"
            );
            let (review, _) = land(&fx, &r)?;
            let comments = recorded(&mut js, &review)?;
            let stored = &comments["criterion-1"];
            let anchor = &stored.comment["anchor"];
            check_eq!(
                (&stored.header["anchor"], &anchor["path"], &anchor["quote"]),
                (&json!("path"), &json!(FILE), &json!("shipped")),
                "{what}: {}",
                stored.comment
            );
            has_lines(what, stored.body(), &[format!("Location: {FILE}:1")])?;
        }
        Ok(())
    });
}

/// A finding about a plan document names it in `path` and quotes nothing.
#[test]
fn a_merged_criterion_stays_linked_to_the_document_the_other_report_is_about() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let fx = fixture()?;
        let wording = json!({ "location": "the criteria", "path": "phase/rm-rev/phase-2-dirty" });
        let rows = json!([not_demonstrable(RECORD, REWRITE)]);
        let found = json!([observation("wording", wording)]);
        let (r, _) = grouped(lib, &fx, rows, found, json!([["c0", "c1"]]))?;
        let (review, _) = land(&fx, &r)?;
        let stored = &recorded(&mut js, &review)?["criterion-1"];
        check_eq!(stored.header["anchor"], json!("document"), "{review}");
        check_eq!(
            stored.comment["target"]["link"],
            json!("rdm:phase/rm-rev/dirty"),
            "it links the document"
        );
        Ok(())
    });
}

/// An anchor in another file than the one the row names would contradict it.
#[test]
fn a_merged_criterion_takes_no_anchor_from_another_file() {
    run_real(|lib| {
        let fx = fixture()?;
        let quoted = json!({ "path": "dir/roadmap-work.txt", "quote": "shipped" });
        let rows = json!([failed(FAILS, "roadmap-work.txt:1")]);
        let found = json!([defect("claim", quoted)]);
        let (r, _) = grouped(lib, &fx, rows, found, json!([["c0", "c1"]]))?;
        let unit = reported(&r, "criterion-1")?;
        check_eq!(
            (&unit["location"], unit.get("path"), unit.get("quote")),
            (&json!("roadmap-work.txt:1"), None, None),
            "{unit}"
        );
        Ok(())
    });
}

/// Two criteria that fail for one reason: the one finding settles both rows.
#[test]
fn a_merged_unit_keeps_every_members_criteria() {
    run_real(|lib| {
        let fx = fixture()?;
        let agent = panel_with_ac(
            json!([failed(FAILS, "src/a.rs:4"), failed(RECORD, "src/a.rs:5")]),
            json!({}),
            json!({}),
            Some(vec!["c0", "c1"]),
        );
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
        check_eq!(ids(&r, "findings"), ["criterion-1"], "one finding");
        for row in r["acTable"].as_array().into_iter().flatten() {
            check_eq!(
                (&row["verdict"], &row["finding"], &row["disposition"]),
                (&json!("failed"), &json!("criterion-1"), &json!("confirmed")),
                "{row}"
            );
        }
        Ok(())
    });
}

#[test]
fn only_a_failed_criterion_gates_a_code_review() {
    run_real(|lib| {
        let fx = fixture()?;
        let calm = vec![demonstrated(WORKS), not_demonstrable(RECORD, REWRITE)];
        let mut unmet = calm.clone();
        unmet.push(failed(FAILS, "src/a.rs:4"));
        for (rows, outcome, status) in [
            (calm, "reviewed", "reviewed"),
            (unmet, "rework", "in-progress"),
        ] {
            let (r, _) = judged(lib, &fx, json!({}), json!(rows), json!({}))?;
            check_eq!(
                (&r["outcome"], &r["status"]),
                (&json!(outcome), &json!(status)),
                "{r}"
            );
        }
        Ok(())
    });
}

/// A failed criterion sends the work back beside a claim nobody could run.
#[test]
fn an_unmet_criterion_comes_before_an_unchecked_claim() {
    run_real(|lib| {
        let fx = fixture()?;
        for (row, outcome) in [
            (failed(FAILS, "src/a.rs:4"), "rework"),
            (demonstrated(FAILS), "escalated"),
        ] {
            let agent = panel_with_ac(
                json!([row]),
                json!({ "correctness": [defect("claim", json!({}))] }),
                json!({ "claim": { "verdict": "could-not-run", "found": "no network" } }),
                None,
            );
            let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
            check_eq!(r["outcome"], json!(outcome), "{row}: {r}");
        }
        Ok(())
    });
}

// --- Findings the consolidator grouped --------------------------------------------------------------

/// A code review whose consolidator puts all of `found` in one cluster.
fn clustered(js: &mut Js, found: Value, verdicts: Value) -> Result<(Value, Agent), Failure> {
    let total: usize = found
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, list)| list.as_array().map(Vec::len))
        .sum();
    let every: Vec<String> = (0..total).map(|n| format!("c{n}")).collect();
    let agent = Agent::scripted(move |call| {
        if call.label.starts_with("consolidate:") {
            return Reply::Value(json!({ "clusters": [{ "ids": every, "why": "one defect" }] }));
        }
        if call.label.starts_with("refute:") {
            return bundle_reply(&verdicts, call);
        }
        let dim = call.label.split(':').nth(2).unwrap_or_default();
        Reply::Value(
            json!({ "findings": found.get(dim).cloned().unwrap_or_else(|| json!([])), "ac": [] }),
        )
    });
    let out = js.code_review(&agent, json!({ "target": "T", "rules": rules() }))?;
    Ok((out, agent))
}

#[test]
fn a_cluster_is_split_into_what_may_be_merged() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let other_rule = json!({ "rule": { "source": "docs/architecture.md", "anchor": "RULE-2",
            "text": "Always do this." } });
        let (out, _) = clustered(
            &mut js,
            json!({ "architecture": [
                defect("d1", json!({})),
                observation("o1", json!({})),
                violation("arch", "docs/architecture.md", json!({})),
                violation("practice", "docs/practice.md", json!({})),
                defect("d2", json!({})),
                structural("s1", json!({})),
                observation("o2", json!({})),
                violation("arch-2", "docs/architecture.md", other_rule),
            ] }),
            json!({ "d1": { "verdict": "not-reproduced" } }),
        )?;
        let of = |f: &Value| json!([f["id"], f["kind"], f["mergedFrom"]]);
        let kept: Vec<Value> = out["survivors"]
            .as_array()
            .into_iter()
            .flatten()
            .map(of)
            .collect();
        check_eq!(
            kept,
            [
                json!(["arch", "violation", null]),
                json!(["s1", "structural", null]),
                json!(["arch-2", "violation", null]),
                json!(["practice", "violation", null]),
                json!(["o1", "observation", ["c1", "c6"]]),
            ],
            "one unit for each kind and each rule, also of two rules in one document"
        );
        check_eq!(
            of(&out["record"]["dropped"][0]),
            json!(["d1", "defect", ["c0", "c4"]]),
            "and the defects of the cluster stand or fall together"
        );
        Ok(())
    });
}

/// Every member's reproduction reaches the refuter, so either one can confirm
/// the merged defect.
#[test]
fn a_merged_defect_is_confirmed_by_either_reproduction() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for shows in ["run one", "run two"] {
            let found =
                json!({ "correctness": [defect("one", json!({})), defect("two", json!({}))] });
            let agent = Agent::scripted(move |call| {
                if call.label.starts_with("consolidate:") {
                    let all = json!({ "ids": ["c0", "c1"], "why": "one defect" });
                    return Reply::Value(json!({ "clusters": [all] }));
                }
                if call.label.starts_with("refute:") {
                    let rows = listed(call);
                    let steps = rows[0]["reproductions"].as_array().cloned();
                    let seen = steps
                        .into_iter()
                        .flatten()
                        .any(|r| r["command"] == json!(shows));
                    let verdict = if seen { "confirmed" } else { "not-reproduced" };
                    return bundle_reply(&json!({ "one": { "verdict": verdict } }), call);
                }
                let dim = call.label.split(':').nth(2).unwrap_or_default();
                Reply::Value(
                    json!({ "findings": found.get(dim).cloned().unwrap_or_else(|| json!([])), "ac": [] }),
                )
            });
            let out = js.code_review(&agent, json!({ "target": "T" }))?;
            check_eq!(
                find(&out, "survivors", "one").map(|f| f["disposition"].clone()),
                Some(json!("confirmed")),
                "{shows}: {out}"
            );
        }
        Ok(())
    });
}

/// A merged unit shows one member's text, so the reading refuter is handed the
/// places of the other ones too: any of them may be the true report.
#[test]
fn a_merged_reading_claim_hands_over_every_members_places() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let again = json!({ "path": "src/v1.rs", "quote": "another hunk" });
        let places = json!([
            { "path": "src/s2.rs", "quote": "a third copy" },
            { "path": "src/old.rs", "quote": "the old one" },
        ]);
        let (out, agent) = clustered(
            &mut js,
            json!({ "architecture": [
                violation("v1", "docs/architecture.md", json!({})),
                structural("s1", json!({})),
                violation("v2", "docs/architecture.md", again),
                structural("s2", json!({ "places": places })),
            ] }),
            json!({}),
        )?;
        check_eq!(ids(&out, "survivors"), ["v1", "s1"], "two units");
        let calls = agent.calls_with("refute:");
        check_eq!(calls.len(), 1, "one reading call: {:?}", agent.labels());
        let handed: Vec<Value> = listed(&calls[0])
            .iter()
            .map(|f| json!([f["id"], f["also"]]))
            .collect();
        check_eq!(
            handed,
            [
                json!(["v1", [{ "location": "src/v2.rs:1", "path": "src/v1.rs",
                    "quote": "another hunk", "what_fails": "v2 breaks a rule" }]]),
                json!(["s1", [{ "location": "src/s2.rs:1", "problem": "duplicated-logic",
                    "places": places, "what_fails": "s2 exists twice" }]]),
            ],
            "each with the other report's places"
        );
        Ok(())
    });
}

/// Two reports of one structural problem may name different problems. The
/// second report is judged by its own, so it can confirm the unit when the
/// first one is wrong.
#[test]
fn a_merged_structural_problem_is_judged_by_each_reports_own_problem() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let found = json!({ "architecture": [
            structural("first", json!({})),
            structural("second", json!({ "problem": "bypassed-boundary" })),
        ] });
        let agent = Agent::scripted(move |call| {
            if call.label.starts_with("consolidate:") {
                let all = json!({ "ids": ["c0", "c1"], "why": "one problem" });
                return Reply::Value(json!({ "clusters": [all] }));
            }
            if call.label.starts_with("refute:") {
                let rows = listed(call);
                let second = rows[0]["also"][0]["problem"] == json!("bypassed-boundary");
                let verdict = if second {
                    "confirmed"
                } else {
                    "not-reproduced"
                };
                return bundle_reply(&json!({ "first": { "verdict": verdict } }), call);
            }
            let dim = call.label.split(':').nth(2).unwrap_or_default();
            Reply::Value(
                json!({ "findings": found.get(dim).cloned().unwrap_or_else(|| json!([])), "ac": [] }),
            )
        });
        let out = js.code_review(&agent, json!({ "target": "T" }))?;
        check_eq!(
            find(&out, "survivors", "first").map(|f| f["disposition"].clone()),
            Some(json!("confirmed")),
            "{out}"
        );
        Ok(())
    });
}

/// A unit has one verdict, so what may be old in one place and new in another
/// is never one unit: each file, and each named place in it, is judged alone.
/// A place that was left out is not the place outside every named item.
#[test]
fn violations_in_two_places_are_two_units() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let at = |id: &str, path: &str, symbol: Option<&str>| {
            let place = json!({ "path": path });
            let symbol = symbol.map_or_else(|| json!({}), |s| json!({ "symbol": s }));
            violation(id, "docs/architecture.md", merge(&[place, symbol]))
        };
        let (out, agent) = clustered(
            &mut js,
            json!({ "architecture": [
                at("open", "src/store.rs", Some("Store::open")),
                at("elsewhere", "src/other.rs", Some("Store::open")),
                at("close", "src/store.rs", Some("Store::close")),
                at("file", "src/store.rs", Some("")),
                at("unnamed", "src/store.rs", None),
                at("open-again", "./src/store.rs:7", Some("  Store::open\n")),
            ] }),
            json!({ "elsewhere": { "verdict": "pre-existing" } }),
        )?;
        let mut kept: Vec<(String, Value)> = out["survivors"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| {
                let id = f["id"].as_str().unwrap_or_default().to_owned();
                (id, json!([f["disposition"], f["mergedFrom"]]))
            })
            .collect();
        kept.sort_by(|a, b| a.0.cmp(&b.0));
        check_eq!(
            kept,
            [
                ("close", json!(["confirmed", null])),
                ("elsewhere", json!(["observation", null])),
                ("file", json!(["confirmed", null])),
                ("open", json!(["confirmed", ["c0", "c5"]])),
                ("unnamed", json!(["confirmed", null])),
            ]
            .map(|(id, of)| (id.to_owned(), of)),
            "one unit for each place, with a verdict of its own"
        );
        let calls = agent.calls_with("refute:");
        let handed: Vec<Value> = listed(&calls[0])
            .iter()
            .map(|f| json!([f["id"], f.get("symbol"), f["also"][0]["symbol"]]))
            .collect();
        check_eq!(
            handed,
            [
                json!(["open", "Store::open", "Store::open"]),
                json!(["elsewhere", "Store::open", null]),
                json!(["close", "Store::close", null]),
                json!(["file", "", null]),
                json!(["unnamed", null, null]),
            ],
            "and the refuter is told the place of each"
        );
        Ok(())
    });
}
