//! The findings already settled on the reviewed item: every test reads them
//! the way a caller does (`rdm review settled --no-body`), passes their links
//! to the real engine as `settled`, and looks at what the command it hands its
//! agents prints when run against `CARGO_BIN_EXE_rdm`, at the outcome, and at
//! the review its persist script records.
//!
//! Each finding a test plants on an earlier review is named by one marker word
//! of its own, and so is the reply that resolved it, so a command's output
//! says exactly which comments an agent was given.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::driver::{
    Fx, PROJECT, args, drive, finding, fixture, land, persist_args, strict, triaged_on,
};
use crate::guidance::{assert_read_whole, drive_as, planted, upheld};
use crate::plan_fixture::{Pin, commit_file};
use crate::support::{Agent, Failure, Outcome, merge, run_real, strings};

/// The phase [`persist_args`] reviews.
const PHASE: &str = "phase/rm-rev/phase-2-dirty";
const TASK: &str = "task/standalone-task";

/// Every marker a test plants.
const MARKERS: [&str; 8] = [
    "ALDER", "BIRCH", "CEDAR", "DOGWOOD", "ELDER", "FIR", "HAZEL", "JUNIPER",
];

/// The markers in `text`.
fn markers(text: &str) -> BTreeSet<&'static str> {
    MARKERS.into_iter().filter(|m| text.contains(m)).collect()
}

/// What a caller passes the engine as `settled` for `item`.
pub(crate) fn settled(fx: &Fx, item: &str) -> Result<Vec<String>, Failure> {
    let listed = fx.repo.json(&[
        "review",
        "settled",
        "--on",
        item,
        "--no-body",
        "--format",
        "json",
        "--project",
        PROJECT,
    ])?;
    let comments: Vec<Value> = listed
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| c["comment"].clone())
        .collect();
    Ok(strings(&json!(comments)))
}

/// The settled-findings commands `prompt` tells its agent to run.
fn commands(prompt: &str) -> Vec<&str> {
    prompt
        .lines()
        .map(str::trim)
        .filter(|l| l.contains(" review settled "))
        .collect()
}

/// What the one settled-findings command of `prompt` prints.
fn handed(fx: &Fx, prompt: &str) -> Result<String, Failure> {
    let found = commands(prompt);
    check_eq!(found.len(), 1, "one settled-findings command: {prompt}");
    fx.repo.run_ok(&strict(), found[0])
}

/// The finders and refuters `agent` was asked for, as (label, prompt).
fn judges(agent: &Agent) -> Vec<(String, String)> {
    agent
        .calls()
        .into_iter()
        .filter(|c| c.label.starts_with("find:") || c.label.starts_with("refute:"))
        .map(|c| (c.label.clone(), c.prompt.clone()))
        .collect()
}

/// How a comment of [`reviewed`] is resolved: its finding's marker, the
/// status, and the reply's marker.
type Resolved = (&'static str, &'static str, &'static str);

/// Persists a review of `args` with one defect per entry of
/// `comments` and resolves each comment; the link of each, in that order.
fn reviewed(
    lib: &crate::support::Lib,
    fx: &Fx,
    args: Value,
    comments: &[Resolved],
) -> Result<Vec<String>, Failure> {
    let findings = comments
        .iter()
        .map(|(marker, ..)| finding(marker, "defect", json!({})))
        .collect();
    let (r, _) = drive(lib, args, findings)?;
    let (review, _) = land(fx, &r)?;
    let id = review["id"].as_str().unwrap_or_default();
    let mut links = Vec::new();
    for (marker, status, reply) in comments {
        let n = review["comments"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["body"].as_str().is_some_and(|b| b.contains(marker)))
            .map(|c| c["id"].to_string())
            .ok_or_else(|| Failure::Check(format!("no comment {marker}: {review}")))?;
        fx.repo.ok(
            "triage",
            &[
                "review",
                "update",
                id,
                "--comment",
                &n,
                "--status",
                status,
                "--reply",
                reply,
                "--project",
                PROJECT,
            ],
        )?;
        links.push(format!("rdm:review/{id}#c{n}"));
    }
    fx.repo
        .ok("triage", &["commit", "-m", "chore(plan): triage"])?;
    Ok(links)
}

/// Creates plan `slug` implementing `item`; `extra` is further arguments.
fn plan(fx: &Fx, slug: &str, item: &str, extra: &[&str]) -> Outcome {
    let mut cmd = vec!["plan", "create", slug, "--title", slug];
    cmd.extend(["--implements", item, "--body", "Do it.", "--no-edit"]);
    cmd.extend(["--project", PROJECT]);
    cmd.extend(extra);
    fx.repo.seed(&[cmd.as_slice()])
}

/// Asserts every finder and refuter of `agent`, `count` of them, is handed a
/// command that prints the comment `link` and exactly the markers `want`, and
/// is told to read all it prints.
fn assert_handed(fx: &Fx, agent: &Agent, count: usize, link: &str, want: [&str; 2]) -> Outcome {
    let calls = judges(agent);
    check_eq!(calls.len(), count, "the finders and the refuter");
    for (label, prompt) in calls {
        let printed = handed(fx, &prompt)?;
        check!(printed.contains(link), "{label}: the link: {printed}");
        check_eq!(
            markers(&printed),
            BTreeSet::from(want),
            "{label}: its finding and its reply, and no other"
        );
        assert_read_whole(&label, &prompt, commands(&prompt)[0])?;
    }
    Ok(())
}

// --- What the next review's agents are handed -------------------------------------------

#[test]
fn the_next_review_is_handed_the_settled_comments() {
    run_real(|lib| {
        let fx = fixture()?;
        // An earlier review under a plan that is then superseded, and one of
        // another phase on the same branch.
        let links = reviewed(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &[
                ("ALDER", "wont-fix", "BIRCH"),
                ("CEDAR", "addressed", "DOGWOOD"),
            ],
        )?;
        plan(
            &fx,
            "second-plan",
            PHASE,
            &["--supersedes", "plan/rev-verify-plan"],
        )?;
        plan(&fx, "clean-plan", "phase/rm-rev/phase-1-clean", &[])?;
        let other = merge(&[
            persist_args(&fx.roadmap_pin),
            json!({ "phase": "phase-1-clean", "implements": "plan/clean-plan" }),
        ]);
        reviewed(lib, &fx, other, &[("ELDER", "wont-fix", "FIR")])?;

        let known = settled(&fx, PHASE)?;
        check_eq!(known, vec![links[0].clone()], "what a caller passes");
        let next = merge(&[
            persist_args(&fx.roadmap_pin),
            json!({ "implements": "plan/second-plan", "settled": known }),
        ]);
        let (_, agent) = drive(lib, next, vec![finding("new", "defect", json!({}))])?;
        assert_handed(&fx, &agent, 8, &links[0], ["ALDER", "BIRCH"])
    });
}

#[test]
fn a_task_review_is_handed_the_tasks_settled_comments() {
    run_real(|lib| {
        let fx = fixture()?;
        plan(&fx, "task-plan", TASK, &[])?;
        let on_task = |extra: Value| {
            args(
                &fx.task_pin,
                merge(&[
                    json!({ "gate": false, "persist": true, "task": "standalone-task",
                            "implements": "plan/task-plan" }),
                    extra,
                ]),
            )
        };
        let links = reviewed(
            lib,
            &fx,
            on_task(json!({})),
            &[
                ("ALDER", "wont-fix", "BIRCH"),
                ("CEDAR", "addressed", "DOGWOOD"),
            ],
        )?;
        let next = on_task(json!({ "settled": settled(&fx, TASK)? }));
        let (_, agent) = drive(lib, next, vec![finding("new", "defect", json!({}))])?;
        assert_handed(&fx, &agent, 8, &links[0], ["ALDER", "BIRCH"])
    });
}

/// A follow-up is handed what was settled on any earlier review, not only on
/// the one it follows.
#[test]
fn a_follow_up_is_handed_the_settled_comments() {
    run_real(|lib| {
        let fx = fixture()?;
        let links = reviewed(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &[("ALDER", "wont-fix", "BIRCH")],
        )?;
        let t = triaged_on(lib, fx, false)?;
        let next = merge(&[t.args(), json!({ "settled": settled(&t.fx, PHASE)? })]);
        let agent = planted("follow-up", finding("late", "defect", json!({})), upheld());
        let r = drive_as(lib, next, &agent)?;
        check_eq!(r["reReview"], json!("follow-up"), "the engine's mode");
        assert_handed(&t.fx, &agent, 2, &links[0], ["ALDER", "BIRCH"])
    });
}

#[test]
fn an_item_never_reviewed_is_handed_no_settled_findings_command() {
    run_real(|lib| {
        let fx = fixture()?;
        let none = settled(&fx, PHASE)?;
        check_eq!(none, Vec::<String>::new(), "nothing is settled");
        for extra in [json!({ "settled": none }), json!({})] {
            let (_, agent) = drive(
                lib,
                merge(&[persist_args(&fx.roadmap_pin), extra.clone()]),
                vec![finding("new", "defect", json!({}))],
            )?;
            let calls = judges(&agent);
            check_eq!(calls.len(), 8, "{extra}: the fleet and a refuter");
            for (label, prompt) in calls {
                check!(commands(&prompt).is_empty(), "{extra}: {label}: {prompt}");
            }
        }
        Ok(())
    });
}

// --- A finding that repeats one ------------------------------------------------------------

#[test]
fn a_repeat_of_a_settled_comment_leaves_a_clean_review_reviewed() {
    run_real(|lib| {
        let fx = fixture()?;
        let links = reviewed(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &[("ALDER", "wont-fix", "BIRCH")],
        )?;
        let link = &links[0];
        let next = merge(&[
            persist_args(&fx.roadmap_pin),
            json!({ "settled": settled(&fx, PHASE)? }),
        ]);
        let cited = json!({ "repeats": link });
        // Who cites the comment, and how many refuters that takes.
        for (who, extra, verdict, refuters) in [
            ("the finder", &cited, upheld(), 0),
            (
                "the refuter",
                &json!({}),
                merge(&[upheld(), cited.clone()]),
                1,
            ),
            (
                "a refuter that refutes",
                &json!({}),
                json!({ "verdict": "not-reproduced", "repeats": link }),
                1,
            ),
        ] {
            let again = finding("again", "defect", extra.clone());
            let agent = planted("correctness", again, verdict);
            let r = drive_as(lib, next.clone(), &agent)?;
            check_eq!(r["outcome"], json!("reviewed"), "{who}: {r}");
            let findings = r["findings"].as_array().cloned().unwrap_or_default();
            check_eq!(findings.len(), 1, "{who}: it is in the result");
            check_eq!(
                (
                    &findings[0]["kind"],
                    &findings[0]["claimedKind"],
                    &findings[0]["repeats"]
                ),
                (&json!("observation"), &json!("defect"), &json!(link)),
                "{who}: an observation that says what it claimed, naming the comment"
            );
            check_eq!(
                agent.calls_with("refute:").len(),
                refuters,
                "{who}: refuters"
            );

            let (review, _) = land(&fx, &r)?;
            check_eq!(review["verdict"], json!("approve"), "{who}: the verdict");
            check_eq!(
                review["comments"].as_array().map(Vec::len),
                Some(1),
                "{who}: it is recorded"
            );
            let body = review["comments"][0]["body"].as_str().unwrap_or_default();
            check!(body.contains(link), "{who}: naming the comment: {body}");
            // The name is a link rdm follows.
            let earlier = link
                .trim_start_matches("rdm:")
                .split('#')
                .next()
                .unwrap_or_default();
            let linking = fx
                .repo
                .ok("reader", &["backlinks", earlier, "--project", PROJECT])?;
            let id = review["id"].as_str().unwrap_or_default();
            check!(
                linking.contains(&format!("review/{id}")),
                "{who}: {earlier} is linked from {id}: {linking}"
            );
        }
        Ok(())
    });
}

#[test]
fn only_a_settled_comment_can_be_repeated() {
    run_real(|lib| {
        let fx = fixture()?;
        let links = reviewed(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &[
                ("ALDER", "wont-fix", "BIRCH"),
                ("CEDAR", "addressed", "DOGWOOD"),
            ],
        )?;
        let (link, addressed) = (&links[0], &links[1]);
        let known = json!({ "settled": settled(&fx, PHASE)? });
        let id = link.split('#').next().unwrap_or_default();
        for (what, passed, cited) in [
            ("an addressed comment", &known, json!(addressed)),
            ("no such comment", &known, json!(format!("{id}#c9"))),
            ("no such review", &known, json!("rdm:review/ghost#c1")),
            ("the review alone", &known, json!(id)),
            ("no string", &known, json!([link])),
            ("no list was passed", &json!({}), json!(link)),
            (
                "what was passed is no list",
                &json!({ "settled": link }),
                json!(link),
            ),
            (
                "the list holds no links",
                &json!({ "settled": [1, null, "ALDER", { "comment": link }] }),
                json!(link),
            ),
        ] {
            let next = merge(&[persist_args(&fx.roadmap_pin), passed.clone()]);
            let cited = json!({ "repeats": cited });
            // From the finder, and from the refuter of a finding without one.
            for (who, extra, verdict) in [
                ("finder", cited.clone(), upheld()),
                ("refuter", json!({}), merge(&[upheld(), cited.clone()])),
            ] {
                let again = finding("again", "defect", extra);
                let agent = planted("correctness", again, verdict);
                let r = drive_as(lib, next.clone(), &agent)?;
                check_eq!(r["outcome"], json!("rework"), "{what}, {who}: {r}");
                check_eq!(
                    r["findings"].as_array().map(Vec::len),
                    Some(1),
                    "{what}, {who}: the finding stands"
                );
                check!(
                    r["findings"][0].get("repeats").is_none(),
                    "{what}, {who}: and repeats nothing: {r}"
                );
                let graded = agent.calls_with("refute:");
                check_eq!(graded.len(), 1, "{what}, {who}: it is graded");
                check!(
                    who == "refuter" || !graded[0].prompt.contains("\"repeats\""),
                    "{what}: its refuter is not shown the citation"
                );
            }
        }
        Ok(())
    });
}

/// What was settled stays settled however the code moved since: the earlier
/// comment is still handed out, and citable, at a later head.
#[test]
fn a_comment_settled_at_an_earlier_head_can_be_repeated() {
    run_real(|lib| {
        let fx = fixture()?;
        let links = reviewed(
            lib,
            &fx,
            persist_args(&fx.roadmap_pin),
            &[("ALDER", "wont-fix", "BIRCH")],
        )?;
        let head = commit_file(
            Path::new(&fx.roadmap_pin.source),
            "later.txt",
            "later\n",
            "feat: later",
        );
        let pin = Pin {
            expected_head: head,
            ..fx.roadmap_pin.clone()
        };
        let agent = planted(
            "tests",
            finding("again", "defect", json!({ "repeats": links[0] })),
            upheld(),
        );
        let next = merge(&[
            persist_args(&pin),
            json!({ "settled": settled(&fx, PHASE)? }),
        ]);
        let r = drive_as(lib, next, &agent)?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        assert_handed(&fx, &agent, 7, &links[0], ["ALDER", "BIRCH"])
    });
}
