//! What the number of fix rounds before a code review decides: in a late
//! review only a serious finding holds the work back, and after four rounds a
//! serious one goes to a person.
//!
//! The cases over [`Rounds`] go through the real engine and the real binary,
//! and the count comes from the change reviews on record. The others run the
//! pipeline, or the engine, with a count they were given.

use serde_json::{Value, json};

use crate::driver::{Fx, fixture, gate_on, mark_reviewed, persist_args};
use crate::guidance::drive_as;
use crate::pipeline::validate;
use crate::recheck::{
    PHASE, RULES, Rounds, entry, fixed, judges, link, review, still_fails, stored,
};
use crate::support::{
    Agent, Failure, Js, Lib, Outcome, Reply, contradiction, defect, failed, find, ids, merge,
    plant, run_real, structural, violation,
};

/// A refuter's answer that a finding has no serious consequence.
fn small() -> Value {
    json!({ "ground": "none" })
}

/// A refuter's answer that a finding loses data.
fn serious() -> Value {
    json!({ "ground": "data-loss", "ground_evidence": "the file is emptied" })
}

/// Reviewers that report the new defect `bug-<n>`, and refuters that confirm it
/// with `answer` and find every earlier one of these fixed.
fn new_defect(n: usize, answer: &Value) -> Agent {
    let mut verdicts: Vec<Value> = (0..n)
        .map(|i| json!({ format!("bug-{i}"): fixed() }))
        .collect();
    let id = format!("bug-{n}");
    verdicts.push(json!({ id.clone(): answer }));
    judges(vec![defect(&id, json!({}))], merge(&verdicts))
}

/// An item with two fix rounds behind it. Each of its two reviews found one new
/// small defect, `bug-0` and `bug-1`, which asked for changes.
fn two_small_rounds(lib: &Lib, fx: Fx) -> Result<Rounds, Failure> {
    let mut rounds = Rounds::begin(lib, fx, &new_defect(0, &small()), "rework")?;
    rounds.fix("fix-0.txt", "addressed")?;
    let r = drive_as(lib, rounds.args()?, &new_defect(1, &small()))?;
    check_eq!(r["outcome"], json!("rework"), "after one fix round: {r}");
    check_eq!(r["fixRounds"], json!(1), "one fix round: {r}");
    rounds.land(&r)?;
    rounds.fix("fix-1.txt", "addressed")?;
    Ok(rounds)
}

// --- Small and serious findings ----------------------------------------------------------

#[test]
fn a_small_defect_holds_the_work_back_only_before_two_fix_rounds() {
    run_real(|lib| {
        let fx = fixture()?;
        gate_on(&fx)?;
        let mut rounds = two_small_rounds(lib, fx)?;
        let r = drive_as(lib, rounds.args()?, &new_defect(2, &small()))?;
        check_eq!(r["outcome"], json!("reviewed"), "a late review: {r}");
        check_eq!(r["fixRounds"], json!(2), "two fix rounds: {r}");

        let review = rounds.land(&r)?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        let c = stored(&review, "bug-2")?;
        check_eq!(c["status"], json!("open"), "it is left to triage: {c}");
        check!(c.get("gating").is_none(), "it holds nothing back: {c}");
        let body = c["body"].as_str().unwrap_or_default();
        for start in ["disposition: let-through", "Let through: 2 fix rounds"] {
            check!(
                body.lines().any(|l| l.starts_with(start)),
                "{start}: {body}"
            );
        }
        let summary = review["body"].as_str().unwrap_or_default();
        for text in ["let through 1", "\nLate review: 2 fix rounds"] {
            check!(summary.contains(text), "{text}: {summary}");
        }
        let gating = rounds.gating()?.to_string();
        check!(
            gating.contains("bug-1") && !gating.contains("bug-2"),
            "only the early ones were marked: {gating}"
        );
        let written = mark_reviewed(&rounds.fx, &rounds.pin())?;
        check!(
            written.status.success(),
            "the gate accepts the review: {}",
            String::from_utf8_lossy(&written.stderr)
        );
        Ok(())
    });
}

#[test]
fn a_serious_defect_goes_to_a_person_after_four_fix_rounds() {
    run_real(|lib| {
        let first = new_defect(0, &serious());
        let mut rounds = Rounds::begin(lib, fixture()?, &first, "rework")?;
        for n in 1..=5 {
            rounds.fix(&format!("fix-{n}.txt"), "addressed")?;
            let r = drive_as(lib, rounds.args()?, &new_defect(n, &serious()))?;
            check_eq!(r["fixRounds"], json!(n), "the count: {r}");
            let review = rounds.land(&r)?;
            let c = stored(&review, &format!("bug-{n}"))?;
            check!(
                c["body"].as_str().is_some_and(|b| b
                    .lines()
                    .any(|l| l == "Serious: data-loss: the file is emptied")),
                "the comment says why it is serious: {c}"
            );
            if n < 4 {
                check_eq!(r["outcome"], json!("rework"), "{n} fix rounds: {r}");
                continue;
            }
            check_eq!(r["outcome"], json!("escalated"), "{n} fix rounds: {r}");
            let reason = r["reason"].as_str().unwrap_or_default();
            let id = format!("bug-{n}");
            for part in [
                &id,
                "data-loss",
                "the file is emptied",
                "a new plan",
                "another round",
            ] {
                check!(reason.contains(part), "the reason has {part}: {reason}");
            }
            check!(
                !reason.contains("incomplete"),
                "the review finished: {reason}"
            );
            if n == 5 {
                check_eq!(r["reReview"], json!("full"), "after an escalation");
            }
        }
        Ok(())
    });
}

/// The host of these tests does not check a reply against its schema, as the
/// number needs: one that does fails the call for it.
#[test]
fn a_ground_that_cannot_be_read_is_serious() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (what, answer, want) in [
            ("no answer", json!({}), "rework"),
            ("a blank one", json!({ "ground": "  " }), "rework"),
            ("a number", json!({ "ground": 42 }), "rework"),
            (
                "an unknown word",
                json!({ "ground": "severe", "ground_evidence": "it is bad" }),
                "rework",
            ),
            (
                "no evidence",
                json!({ "ground": "data-loss", "ground_evidence": " " }),
                "rework",
            ),
            ("none", small(), "reviewed"),
        ] {
            let other = defect("other", json!({ "location": "src/bug.rs:9" }));
            let agent = judges(
                vec![defect("bug", json!({})), other],
                json!({ "bug": answer, "other": small() }),
            );
            let ctx = json!({ "fixRounds": 2 });
            let (out, outcome) = review(&mut js, &agent, vec![], ctx)?;
            check_eq!(outcome, json!(want), "{what}: {out}");
            let ground = |id: &str| {
                find(&out, "survivors", id)
                    .map(|f| json!([f["disposition"], f["serious"]["ground"]]))
                    .unwrap_or_default()
            };
            let let_through = json!(["let-through", null]);
            let bug = if want == "rework" {
                json!(["confirmed", "unreadable"])
            } else {
                let_through.clone()
            };
            check_eq!(ground("bug"), bug, "{what}: {out}");
            check_eq!(ground("other"), let_through, "{what}: the other one");
            check_eq!(agent.calls_with("refute:").len(), 1, "{what}: one call");
        }
        Ok(())
    });
}

/// The answers a refuter can put into words, on a host that does check them.
#[test]
fn a_reply_with_a_ground_satisfies_the_schema_of_its_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (what, answer) in [
            ("none", small()),
            ("a ground with its evidence", serious()),
            ("an unknown word", json!({ "ground": "severe" })),
        ] {
            let found = vec![defect("bug", json!({})), structural("twice", json!({}))];
            let agent = judges(found, json!({ "bug": answer, "twice": answer }));
            review(&mut js, &agent, vec![], json!({}))?;
            let calls = agent.calls_with("refute:");
            let mut labels: Vec<&str> = calls.iter().map(|c| c.label.as_str()).collect();
            labels.sort_unstable();
            check_eq!(
                labels,
                ["refute:code:c0", "refute:code:reading"],
                "{what}: one call of each kind"
            );
            for call in &calls {
                let Reply::Value(reply) = agent.reply_for(call) else {
                    return Err(Failure::Check(format!("{what}: no reply")));
                };
                check_eq!(
                    reply["verdicts"][0]["ground"],
                    answer["ground"],
                    "{what}: the reply has the ground"
                );
                let verdict = validate(&mut js, lib, &agent, &call.label, &reply)?;
                check!(verdict.is_ok(), "{what}, {}: {verdict:?}", call.label);
            }
        }
        Ok(())
    });
}

/// An `ac` reviewer that finds its criterion failed, beside [`judges`].
fn failed_criterion(found: Vec<Value>, verdicts: Value) -> Agent {
    Agent::scripted(move |call| match call.label.as_str() {
        "find:code:ac" => {
            Reply::Value(json!({ "ac": [failed("AC1", "src/a.rs:1")], "findings": [] }))
        }
        "consolidate:code" => {
            Reply::Value(json!({ "clusters": [{ "ids": ["c0", "c1"], "why": "one cause" }] }))
        }
        _ => judges(found.clone(), verdicts.clone()).reply_for(call),
    })
}

#[test]
fn what_the_engine_can_tell_is_serious_whatever_its_refuter_says() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let none = || json!({ "bug": small(), "criterion-1": small() });
        let rule = || violation("bug", RULES, json!({}));
        for (what, agent, id, kind, outcome, disposition, ground) in [
            (
                "a failed criterion",
                failed_criterion(vec![], none()),
                "criterion-1",
                "practice",
                "rework",
                "confirmed",
                json!("acceptance-criterion"),
            ),
            (
                "a defect merged with one",
                failed_criterion(vec![defect("bug", json!({}))], none()),
                "criterion-1",
                "practice",
                "rework",
                "confirmed",
                json!("acceptance-criterion"),
            ),
            (
                "a broken architecture rule",
                judges(vec![rule()], none()),
                "bug",
                "architecture",
                "rework",
                "confirmed",
                json!("architecture-rule"),
            ),
            (
                "a broken practice rule",
                judges(vec![rule()], none()),
                "bug",
                "practice",
                "reviewed",
                "advisory",
                Value::Null,
            ),
            (
                "a structural problem",
                judges(vec![structural("bug", json!({}))], none()),
                "bug",
                "practice",
                "reviewed",
                "let-through",
                Value::Null,
            ),
        ] {
            let ctx = json!({ "fixRounds": 2, "rules": [{ "path": RULES, "kind": kind }] });
            let (out, got) = review(&mut js, &agent, vec![], ctx)?;
            check_eq!(got, json!(outcome), "{what}: {out}");
            check_eq!(ids(&out, "survivors"), vec![id], "{what}: one finding");
            let f = &out["survivors"][0];
            check_eq!(f["disposition"], json!(disposition), "{what}: {f}");
            check_eq!(f["serious"]["ground"], ground, "{what}: {f}");
        }
        Ok(())
    });
}

#[test]
fn an_earlier_finding_is_judged_by_its_ground_in_a_late_review() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let criterion = json!({ "criteria": ["AC1: it works"] });
        for (what, rounds, record, answer, unchanged, want) in [
            ("small", 2, json!({}), small(), true, "reviewed"),
            ("small", 2, json!({}), small(), false, "reviewed"),
            ("serious", 2, json!({}), serious(), true, "escalated"),
            ("serious", 2, json!({}), serious(), false, "rework"),
            ("a criterion", 2, criterion, small(), true, "escalated"),
            ("small, early", 1, json!({}), small(), true, "escalated"),
        ] {
            let gating = vec![entry(&mut js, &link(1), defect("bug", json!({})), record)?];
            let verdict = merge(&[still_fails(unchanged, "it printed 1"), answer]);
            let agent = judges(vec![], json!({ "bug": verdict }));
            let ctx = json!({ "fixRounds": rounds });
            let (out, outcome) = review(&mut js, &agent, gating, ctx)?;
            check_eq!(
                outcome,
                json!(want),
                "{what}, unchanged {unchanged}, {rounds} fix rounds: {out}"
            );
            check_eq!(ids(&out, "survivors"), vec!["bug"], "{what}: on the record");
        }
        Ok(())
    });
}

#[test]
fn a_criterion_that_only_a_later_record_names_is_serious() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let bug = || defect("bug", json!({}));
        let again = json!({
            "criteria": ["AC1: it works"],
            "recheck": { "comments": [link(1)], "checked": true },
        });
        let gating = vec![
            entry(&mut js, &link(1), bug(), json!({}))?,
            entry(&mut js, &link(2), bug(), again)?,
        ];
        let verdict = merge(&[still_fails(false, "it printed 2"), small()]);
        let agent = judges(vec![], json!({ "bug": verdict }));
        let ctx = json!({ "fixRounds": 2 });
        let (out, outcome) = review(&mut js, &agent, gating, ctx)?;
        check_eq!(outcome, json!("rework"), "{out}");
        check_eq!(ids(&out, "survivors"), vec!["bug"], "one finding: {out}");
        let f = &out["survivors"][0];
        check_eq!(f["recheck"]["comments"], json!([link(1), link(2)]), "{f}");
        check_eq!(f["disposition"], json!("confirmed"), "{f}");
        check_eq!(f["serious"]["ground"], json!("acceptance-criterion"), "{f}");
        Ok(())
    });
}

/// A claim nobody could check still needs a person, unless something else
/// sends the work back.
#[test]
fn an_unchecked_claim_escalates_in_a_late_review() {
    run_real(|lib| {
        let fx = fixture()?;
        for (n, answer, outcome, named) in [
            (2, small(), "escalated", &["claim"][..]),
            (3, serious(), "rework", &[][..]),
            (4, serious(), "escalated", &["claim", "bug (data-loss"][..]),
        ] {
            let found = vec![defect("bug", json!({})), defect("claim", json!({}))];
            let no_tool = json!({ "verdict": "could-not-run", "found": "no tool" });
            let agent = judges(found, json!({ "bug": answer, "claim": no_tool }));
            let reviews: Vec<Value> = (1..=n)
                .map(|i| json!({ "head": i.to_string().repeat(40), "verdict": "approve" }))
                .collect();
            let prior = json!({ "prior": { "reviews": reviews } });
            let args = merge(&[persist_args(&fx.roadmap_pin), prior]);
            let r = drive_as(lib, args, &agent)?;
            check_eq!(r["fixRounds"], json!(n), "the count: {r}");
            check_eq!(r["outcome"], json!(outcome), "{n} fix rounds: {r}");
            let reason = r["reason"].as_str().unwrap_or_default();
            for part in ["claim", "bug (data-loss"] {
                check_eq!(
                    reason.contains(part),
                    named.contains(&part),
                    "{n} fix rounds, {part}: {reason}"
                );
            }
        }
        Ok(())
    });
}

#[test]
fn a_plan_review_has_no_late_rounds() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let mut seen = Vec::new();
        for ctx in [
            json!({ "target": "plan/p" }),
            json!({ "target": "plan/p", "fixRounds": 4 }),
        ] {
            let found = plant(&[("code-change", json!([contradiction("two", json!({}))]))]);
            let agent = Agent::planted(found, json!({ "two": small() }));
            let out = js.review_ok("plan", &agent, ctx)?;
            let outcome = js.call("classifyPlanOutcome", vec![out["survivors"].clone()])?;
            check_eq!(outcome, json!("rework"), "{out}");
            check_eq!(ids(&out, "survivors"), vec!["two"], "it was reported");
            seen.push(out["survivors"].clone());
        }
        check_eq!(seen[0], seen[1], "the count changes nothing");
        Ok(())
    });
}

// --- The count ---------------------------------------------------------------------------

#[test]
fn fix_rounds_are_counted_from_the_item_s_reviews() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let (a, b, now) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let of = |head: &str, verdict: &str| json!({ "id": "r", "head": head, "state": "addressed", "verdict": verdict });
        let changes = |head: &str| of(head, "request-changes");
        let draft = json!({ "id": "r", "head": a, "state": "draft" });
        for (what, reviews, want) in [
            ("no list", Value::Null, Value::Null),
            ("no list either", json!({ "0": changes(&a) }), Value::Null),
            ("no review", json!([]), json!(0)),
            (
                "two of one head",
                json!([changes(&a), changes(&a)]),
                json!(1),
            ),
            ("one of the current head", json!([changes(&now)]), json!(0)),
            ("an approval", json!([of(&a, "approve")]), json!(1)),
            ("a comment verdict", json!([of(&a, "comment")]), json!(1)),
            ("a draft", json!([draft]), json!(0)),
            (
                "malformed entries",
                json!([null, "x", {}, of("abc", "approve"), { "head": 7, "verdict": "approve" }]),
                json!(0),
            ),
            (
                "the reviews of two plans",
                json!([changes(&a), changes(&b)]),
                json!(2),
            ),
        ] {
            let got = js.call("countFixRounds", vec![reviews, json!(now)])?;
            check_eq!(got, want, "{what}");
        }
        Ok(())
    });
}

#[test]
fn two_reviews_of_one_head_are_one_round() {
    run_real(|lib| {
        let first = new_defect(0, &small());
        let mut rounds = Rounds::begin(lib, fixture()?, &first, "rework")?;
        let again = json!({ "bug-0": still_fails(false, "else") });
        let (r, _) = rounds.next(lib, vec![], again)?;
        check_eq!(r["fixRounds"], json!(0), "HEAD has not moved: {r}");
        rounds.land(&r)?;
        rounds.fix("fix.txt", "addressed")?;
        let r = drive_as(lib, rounds.args()?, &new_defect(1, &small()))?;
        check_eq!(r["fixRounds"], json!(1), "it moved once: {r}");
        check_eq!(r["outcome"], json!("rework"), "{r}");
        Ok(())
    });
}

#[test]
fn an_approving_review_followed_by_a_commit_is_a_round() {
    run_real(|lib| {
        let clean = judges(vec![], json!({}));
        let mut rounds = Rounds::begin(lib, fixture()?, &clean, "reviewed")?;
        rounds.fix("fix-1.txt", "addressed")?;
        let (r, _) = rounds.next(lib, vec![], json!({}))?;
        check_eq!(r["fixRounds"], json!(1), "one commit since: {r}");
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        rounds.land(&r)?;
        rounds.fix("fix-2.txt", "addressed")?;
        let found = vec![defect("bug", json!({}))];
        let (r, _) = rounds.next(lib, found, json!({ "bug": small() }))?;
        check_eq!(r["fixRounds"], json!(2), "two commits since: {r}");
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        check_eq!(ids(&r, "findings"), vec!["bug"], "it is on the record");
        Ok(())
    });
}

#[test]
fn a_new_plan_does_not_start_the_count_again() {
    run_real(|lib| {
        let rounds = two_small_rounds(lib, fixture()?)?;
        rounds.replan()?;
        let args = merge(&[rounds.args()?, json!({ "implements": "plan/second-plan" })]);
        let r = drive_as(lib, args, &new_defect(2, &small()))?;
        check_eq!(r["reReview"], json!("full"), "{PHASE} has another plan");
        check_eq!(
            r["fixRounds"],
            json!(2),
            "the old plan's reviews count: {r}"
        );
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        Ok(())
    });
}

#[test]
fn without_the_item_s_reviews_nothing_is_let_through() {
    run_real(|lib| -> Outcome {
        let rounds = two_small_rounds(lib, fixture()?)?;
        let mut args = rounds.args()?;
        if let Some(prior) = args["prior"].as_object_mut() {
            prior.remove("reviews");
        }
        let r = drive_as(lib, args, &new_defect(2, &small()))?;
        check_eq!(r.get("fixRounds"), Some(&Value::Null), "it is unknown: {r}");
        check_eq!(r["outcome"], json!("rework"), "{r}");
        Ok(())
    });
}
