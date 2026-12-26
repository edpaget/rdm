//! A review of a project that marks no guidance document as its trust model:
//! no `security` reviewer starts, a finding that depends on an attacker is
//! recorded and holds nothing back, and the result and the recorded review say
//! so. With a marked document, and when the caller does not say whether there
//! is one, every reviewer runs and such a finding counts.
//!
//! `rules` is what a caller copies from `rdm guidance list`. The tests that
//! have a source repository take it from the real command.

use std::path::Path;

use serde_json::{Value, json};

use crate::driver::{PROJECT, fixture, land, persist_args, strict};
use crate::guidance::{commit, doc, drive_as, handed, land_as, markers, plan_args, reviewed};
use crate::plan_driver::{drive_real, plan_repo};
use crate::plan_fixture::{PlanRepo, Run, SourceRepo};
use crate::recheck::{Rounds, entry, fixed, judges, link, review, still_fails, stored};
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, Failure, Js, Lib, Outcome, Reply, bundle_reply, contradiction, defect, demonstrated,
    find, infra, listed, merge, observation, run_real, trust_model,
};

/// The frontmatter that marks a premise as the trust model.
const MARK: &str = "trust_model: true\n";
/// Where the tests keep the trust model.
const TRUST: &str = "docs/guidance/trust.md";
/// A premise that says nothing about trust, and is listed before [`TRUST`].
const GRADING: &str = "docs/guidance/grading.md";

/// An entry of `rules` for a document of `kind` that is not marked.
fn unmarked(kind: &str) -> Value {
    json!({ "path": TRUST, "kind": kind, "trust_model": false })
}

/// The `rules` a caller copies from `rdm guidance list --stage <stage>` at
/// `revision` of the checkout `source`.
fn rules_at(
    repo: &PlanRepo,
    project: &str,
    source: &Path,
    stage: &str,
    revision: &str,
) -> Result<Value, Failure> {
    let list = format!(
        "{} guidance list --stage {stage} --at {revision} --project {project} --format json",
        rdm_bin()
    );
    let printed: Value =
        serde_json::from_str(&repo.run_ok(&strict().cwd(source), &list)?).map_err(infra)?;
    let documents = printed["documents"].as_array().cloned().unwrap_or_default();
    Ok(documents
        .iter()
        .map(|d| json!({ "path": d["path"], "kind": d["kind"], "trust_model": d["trust_model"] }))
        .collect())
}

/// Reviewers of which `dim` reports `found`, a consolidator that puts all
/// findings in one group, and refuters that confirm what they are handed.
fn reports(dim: &'static str, found: Vec<Value>) -> Agent {
    Agent::scripted(move |call| {
        let label = call.label.as_str();
        if label.starts_with("refute:") {
            bundle_reply(&json!({}), call)
        } else if label.starts_with("consolidate:") {
            let ids: Vec<String> = (0..found.len()).map(|i| format!("c{i}")).collect();
            Reply::Value(json!({ "clusters": [{ "ids": ids, "why": "one theme" }] }))
        } else if label.starts_with("find:") && label.ends_with(&format!(":{dim}")) {
            Reply::Value(json!({ "findings": found }))
        } else if label == "find:code:ac" {
            Reply::Value(json!({ "ac": [demonstrated("AC1: it works")] }))
        } else {
            Reply::Value(json!({ "findings": [] }))
        }
    })
}

/// A finding that names an attacker.
fn attacked(finding: Value) -> Value {
    merge(&[
        finding,
        json!({ "assumed_attacker": "anyone who can send a request" }),
    ])
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Asserts `text` says that security was not reviewed, why, and what changes it.
fn assert_says_so(what: &str, text: &str) -> Outcome {
    for part in [
        "Security was not reviewed",
        "states no trust model",
        "trust_model: true",
        "threat-model.md",
    ] {
        check!(text.contains(part), "{what} says {part:?}: {text}");
    }
    Ok(())
}

/// Asserts `finding` was recorded as an observation because the project states
/// no trust model.
fn assert_not_judged(what: &str, finding: Option<&Value>) -> Outcome {
    let finding = finding.ok_or_else(|| Failure::Check(format!("{what}: it is in the result")))?;
    let recorded = json!({ "kind": "observation", "claimedKind": "defect",
                           "disposition": "observation" });
    check_eq!(
        *finding,
        merge(&[finding.clone(), recorded]),
        "{what}: recorded, and saying what it claimed"
    );
    Ok(())
}

/// Asserts the comment `body` names the attacker and says why it does not count.
fn assert_comment_says_why(what: &str, body: &str) -> Outcome {
    for start in [
        "disposition: observation",
        "Assumed attacker: anyone who can send a request",
        "No trust model: ",
        "Claimed as: defect",
    ] {
        check!(
            body.lines().any(|l| l.starts_with(start)),
            "{what}: a line {start:?}: {body}"
        );
    }
    Ok(())
}

// --- Without a trust model -------------------------------------------------------------------

#[test]
fn no_security_reviewer_starts_and_the_review_is_complete() {
    run_real(|lib| {
        let fx = fixture()?;
        for rules in [
            json!([]),
            json!([unmarked("premise")]),
            json!([unmarked("practice")]),
        ] {
            for reviewers in [Value::Null, json!(["ac", "correctness", "security"])] {
                for cross in [Value::Null, json!("another-model")] {
                    let what = format!("{rules} {reviewers} {cross}");
                    let agent = reports("correctness", vec![]);
                    let extra = json!({ "rules": rules, "reviewers": reviewers,
                                        "crossFindModel": cross });
                    let args = merge(&[persist_args(&fx.roadmap_pin), extra]);
                    let r = drive_as(lib, args, &agent)?;
                    let labels = agent.labels();
                    check!(
                        !labels.iter().any(|l| l.contains(":security")),
                        "{what}: {labels:?}"
                    );
                    check!(
                        labels.contains(&"find:code:correctness".to_owned()),
                        "{what}: the others ran: {labels:?}"
                    );
                    check_eq!(
                        labels.contains(&"find-cross:code:correctness".to_owned()),
                        !cross.is_null(),
                        "{what}: the cross-provider pass"
                    );
                    check_eq!(r["reviewCoverage"]["complete"], json!(true), "{what}: {r}");
                    check_eq!(r["outcome"], json!("reviewed"), "{what}: {r}");
                }
            }
        }
        Ok(())
    });
}

#[test]
fn security_alone_starts_no_agent_and_says_why() {
    run_real(|lib| {
        let agent = reports("security", vec![]);
        let context = json!({ "target": "a loose diff", "rules": [], "reviewers": ["security"] });
        let r = drive_as(lib, json!({ "mode": "code", "context": context }), &agent)?;
        check_eq!(agent.labels(), Vec::<String>::new(), "no agent");
        check_eq!(r["coverage"]["complete"], json!(true), "complete: {r}");
        check_eq!(r["coverage"]["selected"], json!([]), "nothing selected");
        assert_says_so("the result", text(&r["coverage"]["trustModel"], "note"))
    });
}

#[test]
fn the_result_and_the_recorded_review_say_that_security_was_not_reviewed() {
    run_real(|lib| {
        let fx = fixture()?;
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "rules": [] })]);
        let r = drive_as(lib, args, &reports("correctness", vec![]))?;
        assert_says_so("the code result", text(&r, "summary"))?;
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("approve"), "it approves");
        assert_says_so("the code review", text(&review, "body"))?;

        let repo = plan_repo()?;
        let mut js = Js::open(lib)?;
        let args = plan_args("p", json!({ "rules": [] }));
        let (p, _) = drive_real(&mut js, args, reports("code-change", vec![]))?;
        assert_says_so("the plan result", text(&p, "summary"))?;
        let review = land_as(&repo, &Run::bare(), text(&p, "persistScript"))?;
        assert_says_so("the plan review", text(&review, "body"))
    });
}

/// The note explains what a review covers. It is no cause of an escalation.
#[test]
fn the_reason_of_an_escalation_does_not_name_the_trust_model() {
    run_real(|lib| {
        let fx = fixture()?;
        let error = "error: the head is not in the source";
        let agent = Agent::scripted(move |call| match call.label.as_str() {
            "find:code:ac" => Reply::Value(json!({ "ac": [demonstrated("AC1: it works")] })),
            label if label.contains("find:code:tests") => {
                Reply::Value(json!({ "findings": [], "could_not_start": error }))
            }
            _ => Reply::Value(json!({ "findings": [] })),
        });
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "rules": [] })]);
        let r = drive_as(lib, args, &agent)?;
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        let (review, _) = land(&fx, &r)?;
        assert_says_so("the review", text(&review, "body"))?;
        let gate = stored(&review, "review-gate")?;
        let gate = text(&gate, "body");
        check!(
            gate.contains(error),
            "the gate comment has the cause: {gate}"
        );
        for part in ["Security was not reviewed", "trust model"] {
            check!(!gate.contains(part), "and not {part:?}: {gate}");
        }
        Ok(())
    });
}

/// The attacker-dependent claim stands in one group with an ordinary defect and
/// an ordinary observation: only the defect holds the work back.
#[test]
fn a_finding_that_depends_on_an_attacker_holds_nothing_back() {
    run_real(|lib| {
        let fx = fixture()?;
        let claims = |extra: Vec<Value>| {
            let mut found = vec![attacked(defect("flood", json!({})))];
            found.extend(extra);
            reports("correctness", found)
        };
        let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "rules": [] })]);

        let agent = claims(vec![]);
        let r = drive_as(lib, args.clone(), &agent)?;
        check_eq!(r["outcome"], json!("reviewed"), "code: {r}");
        check!(agent.calls_with("refute:").is_empty(), "nobody checks it");
        assert_not_judged("code", find(&r, "findings", "flood"))?;
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["verdict"], json!("approve"), "the recorded verdict");
        let comment = stored(&review, "flood")?;
        check!(comment.get("gating").is_none(), "not gating: {comment}");
        assert_comment_says_why("code", text(&comment, "body"))?;

        let agent = claims(vec![
            defect("bug", json!({})),
            observation("note", json!({})),
        ]);
        let r = drive_as(lib, args, &agent)?;
        check_eq!(agent.calls_with("consolidate:").len(), 1, "one group");
        check_eq!(r["outcome"], json!("rework"), "beside a defect: {r}");
        let all = r["findings"].as_array().cloned().unwrap_or_default();
        check_eq!(all.len(), 3, "each on its own: {r}");
        check!(
            all.iter().all(|f| f.get("mergedFrom").is_none()),
            "none merged: {r}"
        );
        assert_not_judged("beside a defect", find(&r, "findings", "flood"))?;

        let repo = plan_repo()?;
        let mut js = Js::open(lib)?;
        let found = vec![attacked(contradiction("exposed", json!({})))];
        let args = plan_args("p", json!({ "rules": [] }));
        let (p, agent) = drive_real(&mut js, args, reports("architectural-fit", found))?;
        check_eq!(p["outcome"], json!("reviewed"), "plan: {p}");
        check!(agent.calls_with("refute:").is_empty(), "nobody checks it");
        assert_not_judged("plan", find(&p, "findings", "exposed"))?;
        let review = land_as(&repo, &Run::bare(), text(&p, "persistScript"))?;
        assert_comment_says_why("plan", text(&stored(&review, "exposed")?, "body"))
    });
}

// --- With one, and when the caller does not say ------------------------------------------------

/// The premise `trust.md` with `extra` frontmatter, for reviews of code and plans.
fn premise(extra: &str) -> String {
    doc("premise", "plan, review", extra, "ALDER")
}

/// A code review by the real rules at the base of a range that turns the
/// trust document `before` into `after`, beside an unmarked premise that is
/// listed first: its result and its agent. Its `correctness` reviewer reports a
/// defect that names an attacker.
fn judged_at_the_base(lib: &Lib, before: &str, after: &str) -> Result<(Value, Agent), Failure> {
    let grading = doc("premise", "plan, review", "", "BIRCH");
    let fx = reviewed(
        &[(GRADING, &grading), (TRUST, before)],
        &[(TRUST, after), ("src/a.rs", "// a\n")],
    )?;
    let base = &fx.roadmap_pin.base;
    let rules = rules_at(&fx.repo, PROJECT, &fx.roadmap_wt(), "review", base)?;
    let paths: Vec<&str> = (0..2).map(|i| text(&rules[i], "path")).collect();
    check_eq!(paths, [GRADING, TRUST], "the unmarked premise comes first");
    let agent = reports("correctness", vec![attacked(defect("flood", json!({})))]);
    let args = merge(&[persist_args(&fx.roadmap_pin), json!({ "rules": rules })]);
    let r = drive_as(lib, args, &agent)?;
    for call in agent.calls_with("find:") {
        let printed = handed(&fx.repo, &call.prompt)?;
        let both = ["ALDER", "BIRCH"].into();
        check_eq!(markers(&printed), both, "{}", call.label);
    }
    Ok((r, agent))
}

#[test]
fn the_mark_at_the_base_of_the_change_decides() {
    run_real(|lib| {
        let (marked, unmarked) = (premise(MARK), premise(""));
        for (what, before, after, security) in [
            ("a trust model", &marked, &marked, true),
            ("a change that removes the mark", &marked, &unmarked, true),
            ("a change that adds the mark", &unmarked, &marked, false),
        ] {
            let (r, agent) = judged_at_the_base(lib, before, after)?;
            check_eq!(
                agent.calls_with("find:code:security").len(),
                usize::from(security),
                "{what}: the security reviewer"
            );
            let outcome = if security { "rework" } else { "reviewed" };
            check_eq!(r["outcome"], json!(outcome), "{what}: {r}");
            check_eq!(
                r["reviewCoverage"].get("trustModel").is_none(),
                security,
                "{what}: a note only without one: {r}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_plan_review_with_a_trust_model_hands_it_to_every_reviewer() {
    run_real(|lib| {
        let repo = plan_repo()?;
        let src = SourceRepo::init(&repo)?;
        commit(&src.root, &[(TRUST, &premise(MARK))])?;
        let rules = rules_at(&repo, "prv", &src.root, "plan", "HEAD")?;
        let mut js = Js::open(lib)?;
        let found = vec![attacked(contradiction("exposed", json!({})))];
        let args = plan_args("p", json!({ "rules": rules }));
        let (p, agent) = drive_real(&mut js, args, reports("architectural-fit", found))?;
        check_eq!(
            p["outcome"],
            json!("rework"),
            "once confirmed it counts: {p}"
        );
        check!(
            p["coverage"].get("trustModel").is_none(),
            "there is nothing to say: {p}"
        );
        let finders = agent.calls_with("find:");
        check_eq!(finders.len(), 3, "the reviewers of a plan");
        let run = Run::bare().cwd(&src.root);
        for call in finders {
            let printed = repo.run_ok(&run, &crate::guidance::command(&call.prompt)?)?;
            check_eq!(markers(&printed), ["ALDER"].into(), "{}", call.label);
        }
        Ok(())
    });
}

/// The finders' prompts of a review with `rules`, its result, and whether the
/// attacker-dependent defect was confirmed.
fn prompts(lib: &Lib, rules: Option<Value>) -> Result<(Vec<String>, Value), Failure> {
    let agent = reports("correctness", vec![attacked(defect("flood", json!({})))]);
    let mut js = Js::open(lib)?;
    let mut ctx = json!({ "target": "it" });
    if let Some(rules) = rules {
        ctx["rules"] = rules;
    }
    let out = js.code_review(&agent, ctx)?;
    let finders = agent.calls_with("find:");
    Ok((finders.into_iter().map(|c| c.prompt).collect(), out))
}

#[test]
fn a_caller_that_does_not_say_gets_the_review_of_today() {
    run_real(|lib| {
        let (with, _) = prompts(lib, Some(trust_model()))?;
        check_eq!(with.len(), 7, "the whole fleet");
        let old = json!([{ "path": TRUST, "kind": "premise" }]);
        for (what, rules) in [("no rules", None), ("rules without the mark", Some(old))] {
            let (told, out) = prompts(lib, rules)?;
            check!(told == with, "{what}: the reviewers are told the same");
            check_eq!(
                find(&out, "survivors", "flood").map(|f| f["disposition"].clone()),
                Some(json!("confirmed")),
                "{what}: it counts: {out}"
            );
            let note = text(&out["coverage"]["trustModel"], "note");
            check!(note.contains("not told"), "{what}: it says so: {note}");
            check!(
                !note.contains("states no trust model"),
                "{what}: and claims nothing about the project: {note}"
            );
        }
        let (without, _) = prompts(lib, Some(json!([])))?;
        check!(
            without.iter().all(|prompt| !with.contains(prompt)),
            "without a trust model every reviewer is told something else"
        );
        Ok(())
    });
}

// --- Earlier findings, and late reviews ---------------------------------------------------------

#[test]
fn an_earlier_finding_that_depends_on_an_attacker_is_not_checked_again() {
    run_real(|lib| {
        let first = reports("correctness", vec![attacked(defect("flood", json!({})))]);
        let mut rounds = Rounds::begin(lib, fixture()?, &first, "rework")?;
        let link = rounds.link("flood")?;
        rounds.fix("fix.txt", "addressed")?;
        let agent = judges(vec![], json!({}));
        let args = merge(&[rounds.args()?, json!({ "rules": [] })]);
        let r = drive_as(lib, args, &agent)?;
        check_eq!(r["reReview"], json!("follow-up"), "the kind of review");
        check!(agent.calls_with("refute:").is_empty(), "nobody checks it");
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        let review = rounds.land(&r)?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        check_eq!(review["rechecked"], json!([link]), "it is named");
        assert_comment_says_why("the record", text(&stored(&review, "flood")?, "body"))
    });
}

/// Reviewers that report `found`, each finding by the reviewer it stands
/// beside, a consolidator that merges the two, and refuters that confirm them.
fn merged(found: [(&'static str, Value); 2]) -> Agent {
    Agent::scripted(move |call| {
        let label = call.label.as_str();
        if label.starts_with("refute:") {
            return bundle_reply(&json!({}), call);
        }
        if label.starts_with("consolidate:") {
            let one = json!({ "ids": ["c0", "c1"], "why": "one cause" });
            return Reply::Value(json!({ "clusters": [one] }));
        }
        let dim = label.split(':').nth(2).unwrap_or_default();
        let own = found.iter().filter(|(by, _)| *by == dim);
        let own: Vec<&Value> = own.map(|(_, finding)| finding).collect();
        let ac = if dim == "ac" {
            json!({ "ac": [demonstrated("AC1: it works")] })
        } else {
            json!({})
        };
        Reply::Value(merge(&[json!({ "findings": own }), ac]))
    })
}

/// Asserts that a review without a trust model of what `gating` records checks
/// the finding again, still knowing its attacker, or else sets it aside.
fn assert_checked_again(js: &mut Js, what: &str, gating: Vec<Value>, again: bool) -> Outcome {
    let agent = judges(vec![], json!({ "bug": still_fails(false, "it panicked") }));
    let (out, outcome) = review(js, &agent, gating, json!({ "rules": [] }))?;
    let rows: Vec<Value> = agent
        .calls_with("refute:")
        .iter()
        .flat_map(listed)
        .collect();
    check_eq!(rows.len(), usize::from(again), "{what}: is it checked");
    let want = if again { "rework" } else { "reviewed" };
    check_eq!(outcome, json!(want), "{what}: {out}");
    for row in rows {
        let attacker = json!("anyone who can send a request");
        check_eq!(row["assumed_attacker"], attacker, "{what}: its row");
    }
    Ok(())
}

/// What an ordinary finding reports counts whoever is trusted, also when it was
/// merged with a claim that depends on an attacker, and in every later record.
#[test]
fn an_earlier_merged_finding_is_set_aside_only_when_every_member_needs_an_attacker() {
    run_real(|lib| {
        let bug = || defect("bug", json!({}));
        let other = || defect("other", json!({}));
        for (what, found, again) in [
            (
                "the first member is ordinary",
                [("correctness", bug()), ("security", attacked(other()))],
                true,
            ),
            (
                "the second member is ordinary",
                [("correctness", attacked(bug())), ("tests", other())],
                true,
            ),
            (
                "both are of one reviewer",
                [("correctness", attacked(bug())), ("correctness", other())],
                true,
            ),
            (
                "every member needs an attacker",
                [
                    ("correctness", attacked(bug())),
                    ("security", attacked(other())),
                ],
                false,
            ),
        ] {
            let mut rounds = Rounds::begin(lib, fixture()?, &merged(found), "rework")?;
            let mut js = Js::open(lib)?;
            let gating = |rounds: &Rounds| {
                let all = rounds.gating()?.as_array().cloned().unwrap_or_default();
                Ok::<_, Failure>(all)
            };
            let first = gating(&rounds)?;
            check_eq!(first.len(), 1, "{what}: one merged finding");
            assert_checked_again(&mut js, what, first, again)?;

            // The next review is told of a trust model, and its record alone says
            // the same.
            rounds.fix("fix.txt", "addressed")?;
            let args = merge(&[rounds.args()?, json!({ "rules": trust_model() })]);
            let verdict = json!({ "bug": still_fails(false, "it panicked") });
            let r = drive_as(lib, args, &judges(vec![], verdict))?;
            check_eq!(r["outcome"], json!("rework"), "{what}: {r}");
            rounds.land(&r)?;
            let later: Vec<Value> = gating(&rounds)?.into_iter().skip(1).collect();
            check_eq!(later.len(), 1, "{what}: its later record");
            assert_checked_again(&mut js, &format!("{what}, later"), later, again)?;
        }
        Ok(())
    });
}

/// A comment that does not say which members need an attacker tells it only
/// when all of them are of the `security` reviewer, which always names one.
#[test]
fn a_merged_comment_that_does_not_tell_is_checked_again() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (concerns, again) in [
            (json!(["correctness", "security"]), true),
            (json!(["security", "correctness"]), true),
            (json!(["correctness"]), true),
            (json!(["security"]), false),
        ] {
            let record = json!({ "mergedFrom": ["c0", "c1"], "concerns": concerns,
                                 "clusterWhy": "one cause",
                                 "mergedMembers": [defect("other", json!({}))] });
            let bug = attacked(defect("bug", json!({})));
            let gating = vec![entry(&mut js, &link(1), bug, record)?];
            assert_checked_again(&mut js, &concerns.to_string(), gating, again)?;
        }
        Ok(())
    });
}

/// An unmet criterion of the item counts whoever is trusted, also when it was
/// merged with a claim that names an attacker.
#[test]
fn an_earlier_unmet_criterion_is_checked_again_although_it_names_an_attacker() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let criterion = json!({ "criteria": ["AC1: it works"] });
        for (what, verdict, want) in [
            ("unmet", still_fails(false, "it printed 2"), "rework"),
            ("met", fixed(), "reviewed"),
        ] {
            let bug = attacked(defect("bug", json!({})));
            let gating = vec![entry(&mut js, &link(1), bug, criterion.clone())?];
            let agent = judges(vec![], json!({ "bug": verdict }));
            let (out, outcome) = review(&mut js, &agent, gating, json!({ "rules": [] }))?;
            check_eq!(
                agent.calls_with("refute:").len(),
                1,
                "{what}: it is checked"
            );
            check_eq!(outcome, json!(want), "{what}: {out}");
        }
        Ok(())
    });
}

#[test]
fn a_security_hole_is_no_ground_without_a_trust_model() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let answer = json!({ "ground": "security-hole", "ground_evidence": "anyone can write" });
        for (rules, disposition) in [(json!([]), "let-through"), (trust_model(), "confirmed")] {
            let agent = judges(
                vec![defect("bug", json!({}))],
                json!({ "bug": answer.clone() }),
            );
            let ctx = json!({ "fixRounds": 2, "rules": rules });
            let (out, _) = review(&mut js, &agent, vec![], ctx)?;
            check_eq!(
                find(&out, "survivors", "bug").map(|f| f["disposition"].clone()),
                Some(json!(disposition)),
                "{rules}: {out}"
            );
        }
        Ok(())
    });
}
