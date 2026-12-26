//! What held an earlier review of the item back is checked again, and the
//! outcome turns on whether a fix changed anything.
//!
//! The cases over [`Rounds`] go through the real engine and the real binary: a
//! review is driven and its script run, the fix is committed, the comments are
//! resolved, and the next review gets what `rdm review gating` printed. The
//! others run the pipeline on gating comments that [`entry`] writes with the
//! module's own writer.

use serde_json::{Value, json};

use crate::driver::{
    Fx, PROJECT, finding, fixture, fleet, gate_on, land, mark_reviewed, persist_args, phase_status,
    rdm_in_wt, strict,
};
use crate::guidance::drive_as;
use crate::plan_fixture::{Pin, commit_file};
use crate::support::{
    Agent, Failure, Js, Lib, Outcome, Reply, bundle_reply, defect, demonstrated, failed, find, ids,
    listed, merge, observation, run_real, structural, violation,
};

pub(crate) const PHASE: &str = "phase/rm-rev/phase-2-dirty";
/// The document of the rules in these tests.
pub(crate) const RULES: &str = "docs/architecture.md";

// --- Scripted agents -----------------------------------------------------------------------

/// Reviewers of which one reports `found`, an `ac` reviewer that demonstrates
/// its criterion, and refuters that answer with `verdicts` by finding id.
pub(crate) fn judges(found: Vec<Value>, verdicts: Value) -> Agent {
    Agent::scripted(move |call| {
        let label = call.label.as_str();
        if label.starts_with("refute:") {
            bundle_reply(&verdicts, call)
        } else if label == "find:code:follow-up" || label == "find:code:architecture" {
            Reply::Value(json!({ "findings": found }))
        } else if label == "find:code:ac" {
            Reply::Value(json!({ "findings": [], "ac": [demonstrated("AC1: it works")] }))
        } else if label.starts_with("find:") {
            Reply::Value(json!({ "findings": [] }))
        } else {
            Reply::Null
        }
    })
}

/// A verdict that the finding fails as `found` says, as before or not.
pub(crate) fn still_fails(unchanged: bool, found: &str) -> Value {
    json!({ "verdict": "confirmed", "unchanged": unchanged, "found": found })
}

pub(crate) fn fixed() -> Value {
    json!({ "verdict": "not-reproduced", "found": "it printed 0" })
}

/// The row of the finding `id` that a refuter of `agent` was handed.
fn row(agent: &Agent, id: &str) -> Result<Value, Failure> {
    agent
        .calls_with("refute:")
        .iter()
        .flat_map(listed)
        .find(|r| r["id"] == json!(id))
        .ok_or_else(|| Failure::Check(format!("no refuter was handed {id}: {:?}", agent.labels())))
}

// --- The pipeline ----------------------------------------------------------------------------

pub(crate) fn link(n: usize) -> String {
    format!("rdm:review/2026-01-0{n}-0900-aaaa#c1")
}

/// The entry of `rdm review gating` for the comment `link`, which records
/// `finding` as confirmed, plus `extra`.
pub(crate) fn entry(
    js: &mut Js,
    link: &str,
    finding: Value,
    extra: Value,
) -> Result<Value, Failure> {
    let graded =
        json!({ "verdict": "confirmed", "disposition": "confirmed", "found": "it printed 1" });
    let body = js.call("formatCommentBody", vec![merge(&[finding, graded, extra])])?;
    Ok(json!({ "comment": link, "change": "change/abc", "status": "addressed", "body": body }))
}

/// What the pipeline's context carries for the comments `gating`.
fn prior_defects(js: &mut Js, gating: Vec<Value>) -> Result<Value, Failure> {
    let prior = js.call("priorFindings", vec![json!(gating)])?;
    Ok(merge(&[
        json!({ "command": "rdm review gating --on it" }),
        prior,
    ]))
}

/// Runs a full review beside which `gating` is checked again; the result and
/// its outcome.
pub(crate) fn review(
    js: &mut Js,
    agent: &Agent,
    gating: Vec<Value>,
    extra: Value,
) -> Result<(Value, Value), Failure> {
    let prior = prior_defects(js, gating)?;
    let ctx = merge(&[json!({ "target": "it", "priorDefects": prior }), extra]);
    let out = js.code_review(agent, ctx)?;
    let outcome = classify(js, &out)?;
    Ok((out, outcome))
}

fn classify(js: &mut Js, out: &Value) -> Result<Value, Failure> {
    js.call(
        "classifyOutcome",
        vec![json!({ "codeReviews": [out["survivors"]], "evidence": out })],
    )
}

// --- Rounds of review and fix ----------------------------------------------------------------

/// An item in rework: its reviews so far, and the head after the last fix.
pub(crate) struct Rounds {
    pub(crate) fx: Fx,
    reviews: Vec<Value>,
    head: String,
}

impl Rounds {
    /// A first full review that found `findings`, all confirmed, and is on
    /// record. With `gated`, the project runs with `gates.reviewed` on.
    fn start(lib: &Lib, gated: bool, findings: Vec<Value>) -> Result<Self, Failure> {
        let fx = fixture()?;
        if gated {
            gate_on(&fx)?;
        }
        Self::begin(lib, fx, &fleet(findings), "rework")
    }

    /// A first full review by `agent` that ends as `outcome` and is on record.
    pub(crate) fn begin(lib: &Lib, fx: Fx, agent: &Agent, outcome: &str) -> Result<Self, Failure> {
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), agent)?;
        check_eq!(r["outcome"], json!(outcome), "the first review: {r}");
        let head = fx.roadmap_pin.expected_head.clone();
        let mut rounds = Self {
            fx,
            reviews: Vec::new(),
            head,
        };
        rounds.land(&r)?;
        Ok(rounds)
    }

    pub(crate) fn land(&mut self, r: &Value) -> Result<Value, Failure> {
        let (review, _) = land(&self.fx, r)?;
        self.reviews.push(review.clone());
        Ok(review)
    }

    fn last(&self) -> &Value {
        &self.reviews[self.reviews.len() - 1]
    }

    /// The link of the comment of the last review that records `id`.
    pub(crate) fn link(&self, id: &str) -> Result<String, Failure> {
        let review = self.last();
        let c = stored(review, id)?;
        let review = review["id"].as_str().unwrap_or_default();
        Ok(format!("rdm:review/{review}#c{}", c["id"]))
    }

    /// Commits `file` and resolves every open comment of the last review:
    /// `addressed` by that commit, or `wont-fix` with a reply.
    pub(crate) fn fix(&mut self, file: &str, status: &str) -> Outcome {
        self.head = commit_file(&self.fx.roadmap_wt(), file, "fixed\n", "fix: try again");
        let review = self.last().clone();
        let id = review["id"].as_str().unwrap_or_default();
        for c in review["comments"].as_array().into_iter().flatten() {
            if c["status"] != json!("open") {
                continue;
            }
            let n = c["id"].to_string();
            let mut cmd = vec!["review", "update", id, "--comment", &n, "--status", status];
            cmd.extend(["--reply", "Done as asked.", "--project", PROJECT]);
            if status == "addressed" {
                cmd.extend(["--applied-commit", &self.head]);
            }
            rdm_in_wt(&self.fx, "triage", &cmd)?;
        }
        let close = [
            "review",
            "update",
            id,
            "--state",
            "addressed",
            "--project",
            PROJECT,
        ];
        rdm_in_wt(&self.fx, "triage", &close)?;
        rdm_in_wt(&self.fx, "triage", &["commit", "-m", "chore(plan): triage"])?;
        Ok(())
    }

    pub(crate) fn pin(&self) -> Pin {
        Pin {
            expected_head: self.head.clone(),
            ..self.fx.roadmap_pin.clone()
        }
    }

    /// What `rdm review gating` prints for the item.
    pub(crate) fn gating(&self) -> Result<Value, Failure> {
        let on = [
            "review",
            "gating",
            "--on",
            PHASE,
            "--project",
            PROJECT,
            "--format",
            "json",
        ];
        self.fx.repo.json(&on)
    }

    /// The change reviews of all plans of the item, as `rdm plan show` prints
    /// them.
    fn change_reviews(&self) -> Result<Value, Failure> {
        let plan = |rest: &[&str]| {
            let common = ["--project", PROJECT, "--format", "json"];
            self.fx.repo.json(&[&["plan"], rest, &common].concat())
        };
        let mut reviews = Vec::new();
        for p in plan(&["list", "--implements", PHASE])?
            .as_array()
            .into_iter()
            .flatten()
        {
            let slug = p["slug"].as_str().unwrap_or_default();
            let shown = plan(&["show", slug, "--no-body"])?;
            reviews.extend(
                shown["change_reviews"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
        }
        Ok(json!(reviews))
    }

    /// Replaces the item's plan with `plan/second-plan`.
    pub(crate) fn replan(&self) -> Outcome {
        let mut plan = vec!["plan", "create", "second-plan", "--title", "Second"];
        plan.extend([
            "--implements",
            PHASE,
            "--supersedes",
            "plan/rev-verify-plan",
        ]);
        plan.extend([
            "--body",
            "Do it otherwise.",
            "--no-edit",
            "--project",
            PROJECT,
        ]);
        self.fx.repo.seed(&[plan.as_slice()])?;
        Ok(())
    }

    /// The arguments of the next review, with the last one as `prior`.
    pub(crate) fn args(&self) -> Result<Value, Failure> {
        let last = self.last();
        Ok(merge(&[
            persist_args(&self.pin()),
            json!({ "prior": {
                "review": last["id"], "verdict": last["verdict"], "head": last["target"]["head"],
                "implements": last["implements"], "gating": self.gating()?,
                "reviews": self.change_reviews()?,
            } }),
        ]))
    }

    /// The next review, by [`judges`].
    pub(crate) fn next(
        &self,
        lib: &Lib,
        found: Vec<Value>,
        verdicts: Value,
    ) -> Result<(Value, Agent), Failure> {
        let agent = judges(found, verdicts);
        Ok((drive_as(lib, self.args()?, &agent)?, agent))
    }
}

/// The finding a stored comment records, by its header.
fn finding_id(comment: &Value) -> Option<&str> {
    comment["body"]
        .as_str()?
        .lines()
        .find_map(|l| l.strip_prefix("finding-id: "))
}

/// The comment of `review` that records the finding `id`.
pub(crate) fn stored(review: &Value, id: &str) -> Result<Value, Failure> {
    let mut comments = review["comments"].as_array().into_iter().flatten();
    comments
        .find(|c| finding_id(c) == Some(id))
        .cloned()
        .ok_or_else(|| Failure::Check(format!("no comment records {id}: {review}")))
}

// --- The outcome of a check ------------------------------------------------------------------

#[test]
fn a_prior_defect_that_fails_as_before_escalates_and_is_named() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let link = rounds.link("bug")?;
        rounds.fix("fix.txt", "addressed")?;
        let verdicts = json!({ "bug": still_fails(true, "it printed 1") });
        let (r, _) = rounds.next(lib, vec![], verdicts)?;
        check_eq!(r["reReview"], json!("follow-up"), "the kind of review");
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        let reason = r["reason"].as_str().unwrap_or_default();
        for part in ["bug", &link, "run bug"] {
            check!(reason.contains(part), "the reason names {part}: {reason}");
        }
        Ok(())
    });
}

#[test]
fn a_fixed_prior_defect_and_a_clean_fix_diff_are_reviewed() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let link = rounds.link("bug")?;
        rounds.fix("fix.txt", "addressed")?;
        let (r, _) = rounds.next(lib, vec![], json!({ "bug": fixed() }))?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        let review = rounds.land(&r)?;
        check_eq!(review["verdict"], json!("approve"), "the verdict");
        check_eq!(review["rechecked"], json!([link]), "what was checked again");
        let c = stored(&review, "bug")?;
        check_eq!(c["status"], json!("wont-fix"), "the re-check is closed");
        check!(c.get("gating").is_none(), "and holds nothing back: {c}");
        let summary = review["body"].as_str().unwrap_or_default();
        check!(
            summary.contains(" Re-checked 1: fixed 1, unchanged 0,"),
            "the summary counts it: {summary}"
        );
        Ok(())
    });
}

#[test]
fn a_prior_defect_that_fails_differently_is_rework() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let link = rounds.link("bug")?;
        rounds.fix("fix.txt", "addressed")?;
        let verdicts = json!({ "bug": still_fails(false, "it panicked") });
        let (r, _) = rounds.next(lib, vec![], verdicts)?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        let c = stored(&rounds.land(&r)?, "bug")?;
        check_eq!(
            c["gating"],
            json!(true),
            "it holds the work back again: {c}"
        );
        check!(
            c["body"].as_str().is_some_and(|b| b.contains(&link)),
            "and names the first record: {c}"
        );
        Ok(())
    });
}

#[test]
fn a_new_defect_in_the_fix_diff_is_rework() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        rounds.fix("fix.txt", "addressed")?;
        let new = vec![defect("new", json!({}))];
        let (r, _) = rounds.next(lib, new, json!({ "bug": fixed() }))?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        check_eq!(ids(&r, "findings"), vec!["new"], "only the new one is open");
        Ok(())
    });
}

/// A finding of each kind as an earlier review recorded it: what it is, what
/// it adds to its record, and the refuter call that checks it again.
fn kinds() -> Vec<(&'static str, Value, Value, &'static str)> {
    let criterion = json!({ "criteria": ["AC1: it works"] });
    let merged = json!({
        "mergedFrom": ["c0", "c1"], "concerns": ["correctness", "tests"], "clusterWhy": "one cause",
        "mergedMembers": [defect("other", json!({}))],
        "reproductions": [
            { "command": "run bug", "expected": "0", "observed": "1" },
            { "command": "run other", "expected": "0", "observed": "2" },
        ],
    });
    let rule =
        json!({ "source": RULES, "anchor": "RULE-1", "text": "Never.", "kind": "architecture" });
    let rule = json!({ "rule": rule });
    let runs = "refute:code:c0";
    let reads = "refute:code:reading";
    vec![
        ("a defect", defect("bug", json!({})), json!({}), runs),
        ("a criterion", defect("bug", json!({})), criterion, runs),
        ("a merged finding", defect("bug", json!({})), merged, runs),
        (
            "a violation",
            violation("bug", RULES, json!({})),
            rule,
            reads,
        ),
        (
            "a structural problem",
            structural("bug", json!({})),
            json!({}),
            reads,
        ),
    ]
}

#[test]
fn each_kind_is_checked_again_by_its_own_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        for (what, finding, extra, label) in kinds() {
            for (verdict, want) in [
                (still_fails(true, "as before"), "escalated"),
                (still_fails(false, "in another way"), "rework"),
                (fixed(), "reviewed"),
            ] {
                let gating = vec![entry(&mut js, &link(1), finding.clone(), extra.clone())?];
                let agent = judges(vec![], json!({ "bug": verdict }));
                let (out, outcome) = review(&mut js, &agent, gating, json!({}))?;
                check_eq!(outcome, json!(want), "{what}, {verdict}: {out}");
                let calls = agent.calls_with("refute:");
                check_eq!(
                    calls.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
                    vec![label],
                    "{what}: one call"
                );
                // Only a failed criterion says so in its row.
                let told = json!({ "comments": [link(1)], "checked": true });
                let criteria = extra
                    .get("criteria")
                    .map_or(json!({}), |c| json!({ "criteria": c }));
                check_eq!(
                    row(&agent, "bug")?["recheck"],
                    merge(&[told, criteria]),
                    "{what}: its row"
                );
            }
        }
        Ok(())
    });
}

#[test]
fn a_prior_finding_nobody_can_check_escalates() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let gating = vec![entry(
            &mut js,
            &link(1),
            defect("bug", json!({})),
            json!({}),
        )?];
        let could_not = json!({ "bug": { "verdict": "could-not-run", "found": "no compiler" } });
        let silent = Agent::scripted(|call| {
            if call.label.starts_with("refute:") {
                return Reply::Null;
            }
            judges(vec![], json!({})).reply_for(call)
        });
        for (what, agent) in [
            ("it cannot run", judges(vec![], could_not)),
            ("no reply", silent),
        ] {
            let (out, outcome) = review(&mut js, &agent, gating.clone(), json!({}))?;
            check_eq!(outcome, json!("escalated"), "{what}: {out}");
        }
        // Without a worktree nothing is run.
        let prior = prior_defects(&mut js, gating)?;
        let agent = judges(vec![], json!({ "bug": fixed() }));
        let ctx = json!({ "target": "it", "priorDefects": prior });
        let out = js.review_ok("code", &agent, ctx)?;
        check_eq!(classify(&mut js, &out)?, json!("escalated"), "{out}");
        check!(agent.calls_with("refute:").is_empty(), "nobody was asked");
        Ok(())
    });
}

#[test]
fn a_verdict_that_cannot_stand_is_a_failed_call() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let rule =
            json!({ "rule": { "source": RULES, "anchor": "RULE-1", "kind": "architecture" } });
        let bug = || defect("bug", json!({}));
        for (what, finding, extra, verdict) in [
            ("no answer", bug(), json!({}), json!({})),
            (
                "not-behavioral",
                bug(),
                json!({}),
                json!({ "verdict": "not-behavioral" }),
            ),
            (
                "pre-existing",
                violation("bug", RULES, json!({})),
                rule,
                json!({ "verdict": "pre-existing" }),
            ),
        ] {
            let gating = vec![entry(&mut js, &link(1), finding, extra)?];
            let agent = judges(vec![], json!({ "bug": verdict }));
            let (out, outcome) = review(&mut js, &agent, gating, json!({}))?;
            check_eq!(outcome, json!("escalated"), "{what}: {out}");
            check_eq!(
                find(&out, "survivors", "bug").map(|f| f["disposition"].clone()),
                Some(json!("could-not-run")),
                "{what}: nobody checked it"
            );
            check_eq!(agent.calls_with("refute:").len(), 2, "{what}: tried twice");
        }
        Ok(())
    });
}

#[test]
fn an_unchecked_claim_confirmed_later_is_a_first_confirmation() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let unchecked =
            json!({ "disposition": "could-not-run", "verdict": "none", "found": "no tool" });
        let gating = vec![entry(
            &mut js,
            &link(1),
            defect("bug", json!({})),
            unchecked,
        )?];
        // Its refuter need not say whether it is unchanged, and may still find
        // that it is no defect of the change.
        for (verdict, want) in [
            (json!({}), "rework"),
            (json!({ "verdict": "not-behavioral" }), "reviewed"),
            (json!({ "inScope": false }), "reviewed"),
        ] {
            let agent = judges(vec![], json!({ "bug": verdict }));
            let ctx = json!({ "planCommand": "rdm plan show p" });
            let (out, outcome) = review(&mut js, &agent, gating.clone(), ctx)?;
            check_eq!(outcome, json!(want), "{verdict}: {out}");
        }
        Ok(())
    });
}

/// The scope of a finding that was confirmed before is settled.
#[test]
fn a_confirmed_finding_stays_in_scope() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let gating = vec![entry(
            &mut js,
            &link(1),
            defect("bug", json!({})),
            json!({}),
        )?];
        let verdict = merge(&[still_fails(false, "else"), json!({ "inScope": false })]);
        let agent = judges(vec![], json!({ "bug": verdict }));
        let (out, outcome) = review(&mut js, &agent, gating, json!({}))?;
        check_eq!(outcome, json!("rework"), "{out}");
        Ok(())
    });
}

#[test]
fn a_wont_fix_holds_when_its_reason_does() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let link = rounds.link("bug")?;
        rounds.fix("fix.txt", "wont-fix")?;
        let cited = json!({ "repeats": link });
        for (extra, want) in [(cited, "reviewed"), (json!({}), "escalated")] {
            let verdict = merge(&[still_fails(true, "it printed 1"), extra]);
            let agent = judges(vec![], json!({ "bug": verdict }));
            let args = merge(&[rounds.args()?, json!({ "settled": [link] })]);
            let r = drive_as(lib, args, &agent)?;
            check_eq!(r["outcome"], json!(want), "{verdict}: {r}");
        }
        Ok(())
    });
}

// --- What a later round is handed ------------------------------------------------------------

#[test]
fn a_finding_is_carried_through_every_later_round() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let mut records = vec![rounds.link("bug")?];
        for n in 1..=3 {
            rounds.fix(&format!("fix-{n}.txt"), "addressed")?;
            let verdicts = json!({ "bug": still_fails(false, &format!("failure {n}")) });
            let (r, agent) = rounds.next(lib, vec![], verdicts)?;
            check_eq!(
                row(&agent, "bug")?["recheck"],
                json!({ "comments": records, "checked": true }),
                "round {n}"
            );
            check_eq!(r["outcome"], json!("rework"), "round {n}: {r}");
            rounds.land(&r)?;
            records.push(rounds.link("bug")?);
        }
        Ok(())
    });
}

#[test]
fn a_full_review_after_a_new_plan_checks_prior_findings() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let link = rounds.link("bug")?;
        rounds.fix("fix.txt", "addressed")?;
        rounds.replan()?;
        let next = merge(&[rounds.args()?, json!({ "implements": "plan/second-plan" })]);
        let agent = judges(vec![], json!({ "bug": still_fails(true, "it printed 1") }));
        let r = drive_as(lib, next, &agent)?;
        check_eq!(r["reReview"], json!("full"), "another plan is judged");
        check_eq!(
            row(&agent, "bug")?["recheck"]["comments"],
            json!([link]),
            "the earlier finding is checked beside it"
        );
        check_eq!(r["outcome"], json!("escalated"), "{r}");
        let review = rounds.land(&r)?;
        check!(
            review.get("follows").is_none_or(Value::is_null) && review.get("rechecked").is_none(),
            "a full review follows nothing: {review}"
        );
        Ok(())
    });
}

/// A claim that nobody could check goes to the next round beside a confirmed
/// finding, and is still unchecked there.
#[test]
fn an_unchecked_claim_is_carried_beside_a_confirmed_finding() {
    run_real(|lib| {
        let found = vec![defect("bug", json!({})), defect("claim", json!({}))];
        let no_tool = json!({ "verdict": "could-not-run", "found": "no tool" });
        let agent = judges(found, json!({ "claim": no_tool }));
        let mut rounds = Rounds::begin(lib, fixture()?, &agent, "rework")?;
        let (bug, claim) = (rounds.link("bug")?, rounds.link("claim")?);
        rounds.fix("fix.txt", "addressed")?;
        let gating = rounds.gating()?;
        let listed: Vec<&Value> = gating
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| &c["comment"])
            .collect();
        check_eq!(json!(listed), json!([bug, claim]), "both hold it back");

        let verdicts = json!({ "bug": fixed(), "claim": {} });
        let (r, agent) = rounds.next(lib, vec![], verdicts)?;
        check_eq!(r["reReview"], json!("follow-up"), "the kind of review");
        for (id, link, checked) in [("bug", bug, true), ("claim", claim, false)] {
            check_eq!(
                row(&agent, id)?["recheck"],
                json!({ "comments": [link], "checked": checked }),
                "{id}: what its refuter is told"
            );
        }
        check_eq!(r["outcome"], json!("rework"), "the claim holds: {r}");
        Ok(())
    });
}

/// A full review that loses a gating comment says so: no gate would.
#[test]
fn gating_comments_that_cannot_be_read_are_named() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let intact = rounds.link("bug")?;
        rounds.fix("fix.txt", "addressed")?;
        let mut args = rounds.args()?;
        let printed = args["prior"]["gating"][0].clone();
        let with = |patch: Value| merge(&[printed.clone(), patch]);
        let body = printed["body"].as_str().unwrap_or_default();
        let cut = body.split_once('\n').map_or("", |(_, rest)| rest);
        args["prior"]["gating"] = json!([
            printed,
            with(json!({ "comment": link(1), "body": null })),
            with(json!({ "comment": link(2), "body": format!("kind: {cut}") })),
            { "status": "open" },
            // These two are left out on purpose.
            with(json!({ "comment": link(3), "body": "This has to change first." })),
            with(json!({ "comment": link(4), "body": body.replacen("kind: defect", "kind: gate", 1) })),
        ]);
        let agent = judges(vec![], json!({ "bug": fixed() }));
        let r = drive_as(lib, args, &agent)?;
        let lost = json!([link(1), link(2), "entry 4"]);
        check_eq!(r["reReview"], json!("full"), "what held it back is unclear");
        check_eq!(r["unreadableGating"], lost, "the result names them");
        check_eq!(
            row(&agent, "bug")?["recheck"]["comments"],
            json!([intact]),
            "the readable one is checked"
        );
        let review = rounds.land(&r)?;
        let summary = review["body"].as_str().unwrap_or_default();
        for name in lost.as_array().into_iter().flatten() {
            let name = name.as_str().unwrap_or_default();
            check!(
                summary.contains(name),
                "the summary names {name}: {summary}"
            );
        }
        for n in [3, 4] {
            check!(!summary.contains(&link(n)), "and not {n}: {summary}");
        }
        Ok(())
    });
}

// --- The record of a check -------------------------------------------------------------------

/// Whatever form a comment is stored in, it is marked when its finding holds
/// the work back, and only then.
#[test]
fn every_form_of_comment_is_marked_when_it_holds_the_work_back() {
    run_real(|lib| {
        let fx = fixture()?;
        let head = commit_file(&fx.roadmap_wt(), "code.txt", "new line\n", "feat: code");
        let pin = Pin {
            expected_head: head,
            ..fx.roadmap_pin.clone()
        };
        let quoted = json!({ "path": "code.txt", "quote": "new line" });
        // What each finding says of its place, the state its comment is stored
        // in, and whether it names a document.
        let forms = [
            ("anchored", quoted.clone(), Value::Null, false),
            (
                "refused",
                json!({ "path": "code.txt", "quote": "not in the file" }),
                json!("quote-not-found"),
                false,
            ),
            (
                "document",
                json!({ "path": "plan/rev-verify-plan" }),
                json!("whole-document"),
                true,
            ),
            (
                "no-document",
                json!({ "path": "plan/no-such-plan" }),
                json!("whole-document"),
                false,
            ),
            (
                "declined",
                json!({ "quote": "new line" }),
                json!("path-missing"),
                false,
            ),
            ("plain", json!({}), json!("whole-document"), false),
        ];
        let mut found: Vec<Value> = forms
            .iter()
            .map(|(id, place, ..)| finding(id, "defect", place.clone()))
            .collect();
        found.extend([
            violation("advice", RULES, quoted.clone()),
            observation("remark", quoted.clone()),
            defect("elsewhere", quoted.clone()),
            defect("untrue", quoted),
        ]);
        let verdicts = json!({ "elsewhere": { "inScope": false }, "untrue": fixed() });
        let r = drive_as(lib, persist_args(&pin), &judges(found, verdicts))?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        let (review, _) = land(&fx, &r)?;
        for (id, _, state, document) in forms {
            let c = stored(&review, id)?;
            check_eq!(
                c.get("anchor_state").cloned().unwrap_or_default(),
                state,
                "{id}: the form it is stored in: {c}"
            );
            check_eq!(c.get("document").is_some(), document, "{id}: {c}");
            check_eq!(c["gating"], json!(true), "{id} holds the work back: {c}");
        }
        for id in ["advice", "remark", "elsewhere", "untrue"] {
            let c = stored(&review, id)?;
            check!(c.get("gating").is_none(), "{id} holds nothing back: {c}");
        }
        Ok(())
    });
}

/// The summary of a review says what became of each finding it checked again.
#[test]
fn a_summary_counts_the_results_of_a_re_check() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let unchecked =
            json!({ "disposition": "could-not-run", "verdict": "none", "found": "no tool" });
        let settled = link(5);
        let cited = merge(&[
            still_fails(true, "it printed 1"),
            json!({ "repeats": settled }),
        ]);
        let no_tool = json!({ "verdict": "could-not-run", "found": "no tool" });
        let small = merge(&[still_fails(true, "as before"), json!({ "ground": "none" })]);
        let none = json!({});
        // Each finding, what its record adds, its new verdict, and the counts of
        // a review that checked it alone.
        let cases = [
            ("fixed", &none, fixed(), [1, 0, 0, 0, 0], ""),
            (
                "same",
                &none,
                still_fails(true, "as before"),
                [0, 1, 0, 0, 0],
                "",
            ),
            (
                "other",
                &none,
                still_fails(false, "in another way"),
                [0, 0, 1, 0, 0],
                "",
            ),
            ("stuck", &none, no_tool, [0, 0, 0, 1, 0], ""),
            ("closed", &none, cited, [0, 0, 0, 0, 1], ""),
            (
                "first",
                &unchecked,
                json!({}),
                [0; 5],
                ", confirmed for the first time 1",
            ),
            (
                "outside",
                &unchecked,
                json!({ "inScope": false }),
                [0; 5],
                ", not holding the work back 1",
            ),
            (
                "small",
                &none,
                small,
                [0; 5],
                ", not holding the work back 1",
            ),
        ];
        let context = json!({
            "planCommand": "rdm plan show p",
            "fixRounds": 2,
            "settled": { "command": "rdm review settled --on it", "comments": [settled] },
        });
        let sentence = |n: usize, [fixed, same, other, stuck, closed]: [u32; 5], rest: &str| {
            format!(
                " Re-checked {n}: fixed {fixed}, unchanged {same}, still failing in another way \
                 {other}, could not be run {stuck}, settled {closed}{rest}."
            )
        };
        let summary = |agent: &Agent| agent.logs().join("\n");
        let mut entries = Vec::new();
        let mut verdicts = Vec::new();
        for (n, (id, record, verdict, counts, rest)) in cases.into_iter().enumerate() {
            let finding = defect(id, json!({}));
            let gating = entry(&mut js, &link(n + 1), finding, record.clone())?;
            let verdict = json!({ id: verdict });
            let agent = judges(vec![], verdict.clone());
            review(&mut js, &agent, vec![gating.clone()], context.clone())?;
            let want = format!("the finders returned nothing.{}", sentence(1, counts, rest));
            let text = summary(&agent);
            check!(text.contains(&want), "{id}: {want:?} in {text}");
            entries.push(gating);
            verdicts.push(verdict);
        }

        // All of them, beside a finding of a reviewer, which is counted apart.
        let agent = judges(vec![defect("new", json!({}))], merge(&verdicts));
        review(&mut js, &agent, entries, context)?;
        let rest = ", confirmed for the first time 1, not holding the work back 2";
        let text = summary(&agent);
        for want in ["- confirmed 1, ", &sentence(8, [1; 5], rest)] {
            check!(text.contains(want), "{want:?} in {text}");
        }
        Ok(())
    });
}

/// Two reviewers report one defect, which the consolidator merges.
fn merged_first_review(first: Value, second: Value) -> Agent {
    Agent::scripted(move |call| match call.label.as_str() {
        "find:code:correctness" => Reply::Value(json!({ "findings": [first] })),
        "find:code:tests" => Reply::Value(json!({ "findings": [second] })),
        "consolidate:code" => {
            Reply::Value(json!({ "clusters": [{ "ids": ["c0", "c1"], "why": "one cause" }] }))
        }
        _ => judges(vec![], json!({})).reply_for(call),
    })
}

/// A stored re-check comment keeps the reproduction of the finding, whole, and
/// the command the refuter is told to run prints the first record whole.
#[test]
fn a_stored_re_check_keeps_every_reproduction() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let script = "cat > t.sh <<'EOS'\necho 'one'\n\nexit 1\nEOS\nsh t.sh";
        let long = json!({ "command": script, "expected": "exit 0", "observed": "one\nexit 1" });
        let short = json!({ "command": "run it", "expected": "0", "observed": "2" });
        let one = defect("bug", json!({ "reproduction": long }));
        let two = defect(
            "other",
            json!({ "reproduction": short, "location": "src/bug.rs:9" }),
        );
        let alone = judges(vec![one.clone()], json!({}));
        for (what, first, want) in [
            ("one with a script", alone, json!([long])),
            (
                "a merged one",
                merged_first_review(one, two),
                json!([long, short]),
            ),
        ] {
            let mut rounds = Rounds::begin(lib, fixture()?, &first, "rework")?;
            for n in 1..=2 {
                rounds.fix(&format!("fix-{n}.txt"), "addressed")?;
                let verdicts = json!({ "bug": still_fails(false, &format!("failure {n}")) });
                let (r, agent) = rounds.next(lib, vec![], verdicts)?;
                let calls = agent.calls_with("refute:");
                let command = calls[0]
                    .prompt
                    .lines()
                    .map(str::trim)
                    .find(|l| l.contains(" review gating "))
                    .unwrap_or_default();
                let printed = rounds.fx.repo.run_ok(&strict(), command)?;
                for ran in want.as_array().into_iter().flatten() {
                    for line in ran["command"].as_str().unwrap_or_default().lines() {
                        check!(printed.contains(line), "{what}: {line:?} in {printed}");
                    }
                }
                let c = stored(&rounds.land(&r)?, "bug")?;
                let read = js.call("parseCommentHeader", vec![c["body"].clone()])?;
                check_eq!(read["reproductions"], want, "{what}, re-check {n}: {c}");
            }
        }
        Ok(())
    });
}

// --- A defect of the plan --------------------------------------------------------------------

fn plan_change() -> Value {
    json!({ "plan_change": { "quote": "print 1", "change": "print 0" } })
}

#[test]
fn a_plan_change_is_kept_on_a_confirmed_finding_only() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let graded = json!({ "quote": "print 1", "change": "print 0" });
        let of_kind = |kind: &str| json!([{ "path": RULES, "kind": kind }]);
        let broken = violation("bug", RULES, json!({}));
        let blank = json!({ "plan_change": { "quote": " ", "change": "print 0" } });
        let outside = merge(&[plan_change(), json!({ "inScope": false })]);
        let untrue = merge(&[plan_change(), json!({ "verdict": "not-behavioral" })]);
        let bug = || defect("bug", json!({}));
        let small = merge(&[plan_change(), json!({ "ground": "none" })]);
        let plan = json!({ "planCommand": "rdm plan show p" });
        let late = merge(&[plan.clone(), json!({ "fixRounds": 2 })]);
        for (what, finding, verdict, kind, ctx, disposition, kept) in [
            (
                "a defect",
                bug(),
                plan_change(),
                "practice",
                &plan,
                "confirmed",
                true,
            ),
            (
                "a violation",
                broken.clone(),
                plan_change(),
                "architecture",
                &plan,
                "confirmed",
                true,
            ),
            (
                "a structural problem",
                structural("bug", json!({})),
                plan_change(),
                "practice",
                &plan,
                "confirmed",
                true,
            ),
            (
                "out of scope",
                bug(),
                outside,
                "practice",
                &plan,
                "out-of-scope",
                false,
            ),
            (
                "a broken practice rule",
                broken,
                plan_change(),
                "practice",
                &plan,
                "advisory",
                false,
            ),
            (
                "not confirmed",
                bug(),
                untrue,
                "practice",
                &plan,
                "observation",
                false,
            ),
            (
                "a small one in a late review",
                bug(),
                small,
                "practice",
                &late,
                "let-through",
                false,
            ),
            (
                "a blank quote",
                bug(),
                blank,
                "practice",
                &plan,
                "confirmed",
                false,
            ),
            (
                "no approved plan",
                bug(),
                plan_change(),
                "practice",
                &json!({}),
                "confirmed",
                false,
            ),
        ] {
            let agent = judges(vec![finding], json!({ "bug": verdict }));
            let ctx = merge(&[ctx.clone(), json!({ "rules": of_kind(kind) })]);
            let (out, _) = review(&mut js, &agent, vec![], ctx)?;
            let survivor = find(&out, "survivors", "bug").cloned().unwrap_or_default();
            let want = kept.then(|| graded.clone());
            check_eq!(
                survivor["disposition"],
                json!(disposition),
                "{what}: {survivor}"
            );
            check_eq!(
                survivor.get("planChange").cloned(),
                want,
                "{what}: {survivor}"
            );
        }

        // A failed criterion carries it too, and so does a finding checked again.
        let agent = Agent::scripted(|call| match call.label.as_str() {
            "find:code:ac" => {
                Reply::Value(json!({ "ac": [failed("AC1", "src/a.rs:1")], "findings": [] }))
            }
            label if label.starts_with("refute:") => {
                let id = listed(call)[0]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                bundle_reply(&json!({ id: plan_change() }), call)
            }
            _ => judges(vec![], json!({})).reply_for(call),
        });
        let (out, _) = review(&mut js, &agent, vec![], plan.clone())?;
        check_eq!(
            out["survivors"][0]["planChange"],
            graded,
            "a criterion: {out}"
        );
        let gating = vec![entry(&mut js, &link(1), bug(), json!({}))?];
        let again = merge(&[still_fails(false, "else"), plan_change()]);
        let agent = judges(vec![], json!({ "bug": again }));
        let (out, _) = review(&mut js, &agent, gating, plan)?;
        check_eq!(
            out["survivors"][0]["planChange"],
            graded,
            "checked again: {out}"
        );
        Ok(())
    });
}

#[test]
fn a_plan_change_is_on_the_stored_comment() {
    run_real(|lib| {
        let fx = fixture()?;
        let agent = judges(
            vec![defect("bug", json!({}))],
            json!({ "bug": plan_change() }),
        );
        let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
        check_eq!(
            r["outcome"],
            json!("rework"),
            "the outcome is not its own: {r}"
        );
        let (review, _) = land(&fx, &r)?;
        let c = stored(&review, "bug")?;
        let body = c["body"].as_str().unwrap_or_default();
        for line in ["Plan change: print 0", "Plan text: print 1"] {
            check!(body.lines().any(|l| l == line), "{line}: {body}");
        }
        Ok(())
    });
}

// --- The end of the rounds -------------------------------------------------------------------

#[test]
fn two_rounds_decide_by_the_last_one() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let blocking = judges(vec![defect("bug", json!({}))], json!({}));
        let (first, _) = review(&mut js, &blocking, vec![], json!({}))?;
        let (last, _) = review(&mut js, &judges(vec![], json!({})), vec![], json!({}))?;
        let (first, last) = (&first["survivors"], &last["survivors"]);
        for (rounds, want) in [([first, last], "reviewed"), ([last, first], "rework")] {
            let outcome = js.call(
                "classifyOutcome",
                vec![json!({ "codeReviews": rounds, "maxRework": 0 })],
            )?;
            check_eq!(outcome, json!(want), "{rounds:?}");
        }
        Ok(())
    });
}

#[test]
fn a_rework_reaches_reviewed_through_its_follow_up() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, true, vec![defect("bug", json!({}))])?;
        // Two rounds, so the approving follow-up answers for two reviews.
        rounds.fix("fix-1.txt", "addressed")?;
        let new = vec![defect("late", json!({}))];
        let (r, _) = rounds.next(lib, new, json!({ "bug": fixed() }))?;
        check_eq!(r["outcome"], json!("rework"), "{r}");
        rounds.land(&r)?;
        rounds.fix("fix-2.txt", "addressed")?;
        let refused = mark_reviewed(&rounds.fx, &rounds.pin())?;
        check!(!refused.status.success(), "nothing approved this head yet");

        let (r, _) = rounds.next(lib, vec![], json!({ "bug": fixed(), "late": fixed() }))?;
        check_eq!(r["reReview"], json!("follow-up"), "the kind of review");
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        rounds.land(&r)?;
        let written = mark_reviewed(&rounds.fx, &rounds.pin())?;
        check!(
            written.status.success(),
            "the gate accepts the chain: {}",
            String::from_utf8_lossy(&written.stderr)
        );
        check_eq!(
            phase_status(&rounds.fx, "phase-2-dirty")?,
            json!("reviewed"),
            "the phase"
        );
        Ok(())
    });
}

#[test]
fn an_escalated_follow_up_is_stored_as_one() {
    run_real(|lib| {
        let mut rounds = Rounds::start(lib, false, vec![defect("bug", json!({}))])?;
        let prior = rounds.last()["id"].clone();
        rounds.fix("fix-1.txt", "addressed")?;
        let verdicts = json!({ "bug": still_fails(true, "it printed 1") });
        let (r, _) = rounds.next(lib, vec![], verdicts)?;
        let review = rounds.land(&r)?;
        check_eq!(review["follows"], prior, "it follows the prior one");
        check_eq!(review["verdict"], json!("request-changes"), "the verdict");
        let gate = stored(&review, "review-gate")?;
        check_eq!(gate["gating"], json!(true), "nobody can approve over it");
        let body = gate["body"].as_str().unwrap_or_default();
        check!(
            body.contains("run bug") && !body.contains("criteria table"),
            "it names what is unchanged, and no table a follow-up never has: {body}"
        );

        // It cannot be followed: the next review is a full one.
        rounds.fix("fix-2.txt", "addressed")?;
        let (r, _) = rounds.next(lib, vec![], json!({ "bug": fixed() }))?;
        check_eq!(r["reReview"], json!("full"), "after an escalation");
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        Ok(())
    });
}
