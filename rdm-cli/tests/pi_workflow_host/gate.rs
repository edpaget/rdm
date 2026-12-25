//! A code review that the `Workflow` tool ran, saved with the script it
//! returns, and the `reviewed` gate that asks for it.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;

use serde_json::{Value, json};

use crate::plan_fixture::{Pin, PlanRepo, Run, Shell, SourceRepo, pin, review_id};
use crate::sandbox::rdm_bin;
use crate::scripted::{Cause, Project, causes, clean_agents, text, tool_failure};
use crate::workflow_support::{Failure, Outcome};

const PROJECT: &str = "shop";
const CRITERIA: &str = "## Acceptance criteria\n\n- It works";

/// A phase or a task with an approved plan and a committed change in its
/// worktree.
struct Item {
    /// What names it for the workflow.
    target: Value,
    /// The command that names it, without `show` or `update`.
    kind: &'static str,
    /// The arguments that name it after `show` or `update`.
    name: Vec<&'static str>,
    plan: &'static str,
    change: Pin,
}

impl Item {
    fn command<'a>(&'a self, verb: &'a str, more: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec![self.kind, verb];
        args.extend(&self.name);
        args.extend(["--project", PROJECT]);
        args.extend(more);
        args
    }

    fn status(&self, repo: &PlanRepo) -> Result<Value, Failure> {
        let item = repo.json(&self.command("show", &["--format", "json"]))?;
        Ok(item["status"].clone())
    }
}

/// Creates the plan `slug` for `item` and approves it.
fn approve_plan(repo: &PlanRepo, slug: &str, item: &str) -> Outcome {
    let of_project = |args: &[&str]| {
        let mut args = args.to_vec();
        args.extend(["--no-edit", "--project", PROJECT]);
        repo.ok("seed", &args)
    };
    of_project(&[
        "plan",
        "create",
        slug,
        "--title",
        slug,
        "--implements",
        item,
        "--body",
        "Do it.",
    ])?;
    let on = format!("plan/{slug}");
    let started = of_project(&["review", "start", "--on", &on, "--format", "json"])?;
    let review: Value = serde_json::from_str(&started).expect(&started);
    let id = review["id"].as_str().expect(&started);
    of_project(&[
        "review",
        "submit",
        id,
        "--verdict",
        "approve",
        "--body",
        "It is sound.",
    ])?;
    Ok(())
}

/// A plan repo whose `reviewed` gate is on, with a phase and a task. The
/// default project is another one, so that a command which leaves its project
/// out finds nothing.
fn fixture() -> Result<(PlanRepo, [Item; 2]), Failure> {
    let repo = PlanRepo::with_decoy(&[PROJECT])?;
    let of_project = |args: &[&str]| {
        let mut args = args.to_vec();
        args.extend(["--project", PROJECT]);
        repo.ok("seed", &args)
    };
    of_project(&["config", "set", "gates.reviewed", "true"])?;
    let titled = |args: &[&str]| {
        let mut args = args.to_vec();
        args.extend(["--title", "T", "--body", CRITERIA, "--no-edit"]);
        of_project(&args)
    };
    titled(&["roadmap", "create", "checkout"])?;
    titled(&[
        "phase",
        "create",
        "cart",
        "--number",
        "1",
        "--roadmap",
        "checkout",
    ])?;
    titled(&["task", "create", "tidy"])?;
    approve_plan(&repo, "cart-plan", "phase/checkout/phase-1-cart")?;
    approve_plan(&repo, "tidy-plan", "task/tidy")?;
    repo.ok("seed", &["commit", "-m", "chore(plan): seed"])?;

    let source = SourceRepo::init(&repo)?;
    let change = |item: &str, file: &str| {
        let worktree = source.add_worktree(&repo, item, PROJECT)?;
        pin(Path::new(&worktree), &[file])
    };
    let phase = Item {
        target: json!({"roadmap": "checkout", "phase": "phase-1-cart"}),
        kind: "phase",
        name: vec!["phase-1-cart", "--roadmap", "checkout"],
        plan: "plan/cart-plan",
        change: change("checkout", "cart.txt")?,
    };
    let task = Item {
        target: json!({"task": "tidy"}),
        kind: "task",
        name: vec!["tidy"],
        plan: "plan/tidy-plan",
        change: change("task/tidy", "tidy.txt")?,
    };
    Ok((repo, [phase, task]))
}

const REVIEW: &str = "rdm-wf-review-refute-fix";

/// The arguments for a review of `item`.
fn review_args(item: &Item) -> Value {
    let mut args = json!({
        "mode": "code", "rdmBin": rdm_bin(), "project": PROJECT,
        "implements": item.plan, "gate": false, "persist": true,
    });
    for more in [&item.target, &item.change.args()] {
        let more = more.as_object().expect("an object").clone();
        args.as_object_mut().expect("an object").extend(more);
    }
    args
}

/// Reviewers of `item` who find a defect that a refuter confirms.
fn finding_agents(item: &Item) -> Vec<Value> {
    let file = format!("{}.txt", item.name[0].trim_start_matches("phase-1-"));
    let mut agents = vec![
        json!({"when": "(architecture).", "turns": [[{"answer": {"findings": [{
            "id": "twice", "kind": "structural", "concern": "architecture",
            "location": format!("{file}:1"), "what_fails": "The text exists twice.",
            "why": "One copy goes stale.", "recommendation": "Keep one.",
            "problem": "duplicated-logic",
            "places": [{"path": file, "quote": "shipped"}, {"path": file, "quote": "shipped"}],
        }]}}]]}),
        // `c0` is what the reviewer of the criteria remarks.
        json!({"when": "the READ-ONLY refuter", "turns": [[{"answer": {"verdicts": [{
            "finding": "c1", "verdict": "confirmed", "found": "Both are there.",
        }]}}]]}),
    ];
    agents.extend(clean_agents());
    agents
}

/// Has `item` reviewed by `agents`, saves the review with the script the
/// workflow returned, and returns the saved review.
fn review(repo: &PlanRepo, item: &Item, agents: Vec<Value>) -> Result<Value, Failure> {
    let result = Project::new(json!(agents)).result(REVIEW, review_args(item));
    save(repo, &result, "ladder")
}

/// Saves a review in the rdm session `session`, and returns it.
fn save(repo: &PlanRepo, result: &Value, session: &str) -> Result<Value, Failure> {
    let printed = repo.run_ok(&saving(session), script(result))?;
    let id = review_id(&printed).unwrap_or_else(|| panic!("no review: {printed}"));
    repo.review(PROJECT, &id)
}

/// The script that a workflow returned for its review.
fn script(result: &Value) -> &str {
    let script = result["persistScript"].as_str();
    script.unwrap_or_else(|| panic!("no script: {result}"))
}

/// How the model runs that script: in bash, in the plan repo's environment. No
/// `rdm` is on the path, so only the one the workflow was given can run.
fn saving(session: &str) -> Run {
    Run::bare().shell(Shell::BashStrict).session(session)
}

/// Asks for the status `reviewed`, as `rdm-dispatch-phase` does: from the
/// source repo, with the change that was reviewed.
fn mark_reviewed(repo: &PlanRepo, item: &Item) -> Result<std::process::Output, Failure> {
    let change = &item.change;
    repo.rdm_in(
        "gate",
        &item.command(
            "update",
            &[
                "--status",
                "reviewed",
                "--source",
                &change.source,
                "--base",
                &change.base,
                "--expected-head",
                &change.expected_head,
                "--expected-branch",
                &change.expected_branch,
                "--no-edit",
            ],
        ),
        &repo.dir.path().join("src"),
    )
}

#[test]
fn an_approving_review_lets_the_gate_accept() -> Outcome {
    let (repo, items) = fixture()?;
    for item in &items {
        let review = review(&repo, item, clean_agents())?;
        assert_eq!(review["verdict"], "approve", "{review}");
        let marked = mark_reviewed(&repo, item)?;
        assert!(marked.status.success(), "{}: {marked:?}", item.kind);
        assert_eq!(item.status(&repo)?, "reviewed", "{}", item.kind);
    }
    Ok(())
}

#[test]
fn a_requesting_review_makes_the_gate_refuse() -> Outcome {
    let (repo, items) = fixture()?;
    for item in &items {
        let before = item.status(&repo)?;

        let review = review(&repo, item, finding_agents(item))?;
        assert_eq!(review["verdict"], "request-changes", "{review}");
        assert_eq!(review["state"], "submitted", "{review}");

        // The plan is approved, so what the gate misses is an approved change.
        let marked = mark_reviewed(&repo, item)?;
        let message = String::from_utf8_lossy(&marked.stderr);
        assert!(!marked.status.success(), "{}: {marked:?}", item.kind);
        assert!(
            message.contains("no approving change review implements"),
            "{message}"
        );
        assert_eq!(item.status(&repo)?, before, "{}", item.kind);
    }
    Ok(())
}

#[test]
fn a_tool_failure_is_no_review() -> Outcome {
    let (repo, [phase, _]) = fixture()?;
    let before = repo.snapshot()?;
    // An rdm command of the tools would find the plan repo.
    let root = repo.root.to_str().expect("UTF-8");
    let mut project = Project::with_env(json!([]), &[("RDM_ROOT", root)]);
    for Cause { turn, limit, named } in causes() {
        let mut agents = vec![json!({"when": "(correctness).", "turns": [turn]})];
        agents.extend(clean_agents());
        project.play(json!(agents));
        let mut args = review_args(&phase);
        let mut options = json!({});
        let mut role = json!({"cwd": phase.change.source, "prompt": "You fail (correctness)."});
        if let Some(ms) = limit {
            options["agentTimeoutMs"] = json!(ms);
            role["timeout_minutes"] = json!(f64::from(ms) / 60_000.0);
            // Another reviewer could reach the limit first.
            args["reviewers"] = json!(["correctness"]);
        }

        let reply = project.call(REVIEW, args, options);
        let message = tool_failure(&reply);
        for part in [&["correctness"], &named[..]].concat() {
            assert!(message.contains(part), "no {part:?} in {message}");
        }
        for part in ["outcome", "persistScript"] {
            assert!(!reply["content"].to_string().contains(part), "{reply}");
        }
        assert!(reply["details"].get("file").is_none(), "{reply}");

        tool_failure(&project.role(role, json!({})));
        assert!(
            repo.snapshot()? == before,
            "the plan repo changed: {named:?}"
        );
    }

    // A review that found something is no failed call.
    project.play(json!(finding_agents(&phase)));
    let reply = project.call(REVIEW, review_args(&phase), json!({}));
    assert_ne!(reply["isError"], true, "{reply}");
    assert!(reply["details"].get("toolFailure").is_none(), "{reply}");
    let result: Value = serde_json::from_str(text(&reply)).expect("JSON");
    assert_eq!(result["outcome"], "rework", "{result}");
    Ok(())
}

/// The change reviews of `item`, and those of them that count.
fn change_reviews(repo: &PlanRepo, item: &Item) -> Result<(Vec<Value>, Vec<Value>), Failure> {
    let on = format!("change/{}", item.change.expected_head);
    let all = repo.reviews_on(PROJECT, &on)?;
    let submitted = |review: &&Value| review["state"] == "submitted";
    let counting = all.iter().filter(submitted).cloned().collect();
    Ok((all, counting))
}

/// Has `item` reviewed, and kills the shell that saves the review when it
/// submits it, before rdm does so or after.
fn killed_at_submit(repo: &PlanRepo, item: &Item, before: bool) -> Result<(), Failure> {
    let rdm = rdm_bin();
    let submit = if before { "" } else { r#""$rdm" "$@""# };
    let wrapper = format!(
        r#"#!/bin/sh
rdm='{rdm}'
if [ "$1 $2" = "review submit" ]; then
  {submit}
  kill -KILL "$PPID"
  exit 1
fi
exec "$rdm" "$@"
"#
    );
    let file = repo.dir.path().join("rdm-until-submit");
    std::fs::write(&file, wrapper)?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?;
    let mut args = review_args(item);
    args["rdmBin"] = json!(file);

    let result = Project::new(json!(clean_agents())).result(REVIEW, args);
    let killed = repo.run(&saving("first"), script(&result))?;
    assert_eq!(killed.status.signal(), Some(9), "{killed:?}");
    Ok(())
}

#[test]
fn a_review_killed_partway_is_saved_once() -> Outcome {
    // While a reviewer works.
    let (repo, [item, _]) = fixture()?;
    let reviewing = [
        &[json!({"when": "(correctness).", "turns": [[
            {"bash": "echo $$ > reviewing"}, {"hang": true},
        ]]})][..],
        &clean_agents()[..],
    ];
    let mut project = Project::new(json!(reviewing.concat()));
    let _lost = project.start(REVIEW, review_args(&item), json!({}), Value::Null);
    project.wait_for("reviewing");
    project.restart();
    assert!(change_reviews(&repo, &item)?.0.is_empty());
    project.play(json!(clean_agents()));
    save(&repo, &project.result(REVIEW, review_args(&item)), "second")?;
    let (all, submitted) = change_reviews(&repo, &item)?;
    assert_eq!((all.len(), submitted.len()), (1, 1), "{all:?}");

    // While the review is saved, before it is submitted.
    let (repo, [item, _]) = fixture()?;
    killed_at_submit(&repo, &item, true)?;
    let (all, submitted) = change_reviews(&repo, &item)?;
    assert_eq!((all.len(), submitted.len()), (1, 0), "{all:?}");
    save(&repo, &project.result(REVIEW, review_args(&item)), "second")?;
    let (all, submitted) = change_reviews(&repo, &item)?;
    assert_eq!((all.len(), submitted.len()), (2, 1), "{all:?}");
    let marked = mark_reviewed(&repo, &item)?;
    assert!(marked.status.success(), "{marked:?}");

    // After it is submitted, before it is committed.
    let (repo, [item, _]) = fixture()?;
    killed_at_submit(&repo, &item, false)?;
    let (_, submitted) = change_reviews(&repo, &item)?;
    let [prior] = &submitted[..] else {
        panic!("not one submitted review: {submitted:?}");
    };
    let plan = item.plan.trim_start_matches("plan/");
    let shown = ["plan", "show", plan, "--no-body", "--format", "json"];
    let plan = repo.json(&[&shown[..], &["--project", PROJECT]].concat())?;
    let mut args = review_args(&item);
    args["prior"] = json!({
        "review": prior["id"], "verdict": prior["verdict"],
        "head": item.change.expected_head, "implements": item.plan,
        "gating": [], "reviews": plan["change_reviews"],
    });
    let again = project.result(REVIEW, args);
    assert_eq!(again["reReview"], "none", "{again}");
    assert!(again.get("persistScript").is_none(), "{again}");
    let (all, submitted) = change_reviews(&repo, &item)?;
    assert_eq!((all.len(), submitted.len()), (1, 1), "{all:?}");
    let marked = mark_reviewed(&repo, &item)?;
    assert!(marked.status.success(), "{marked:?}");
    Ok(())
}
