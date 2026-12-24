//! The throwaway worktree a review's executing calls share: how
//! `buildReviewPipeline` uses the one it is given (`deps.worktree`), and the
//! Claude runtime's supplier, `workflowReviewWorktree`, against the real
//! `rdm` binary and a real git repository, alone and through the engine's
//! `worktreeId`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rdm_devtools::workflow::Host;
use serde_json::{Value, json};

use crate::driver::{Fx, args, finding, fixture, strict};
use crate::plan_fixture::{PlanRepo, SourceRepo, commit_file, rev};
use crate::sandbox::git_test_support::git;
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, AgentCall, Failure, Js, Label, Lib, REVIEW_ENGINE, Reply, bundle_reply, defect, find,
    ids, infra, listed, merge, observation, parse_label, plant, planted_reply, run_driver,
    run_real, split, structural, violation,
};

const CHECKOUT: &str = "/checkout/under/review";
const WORKTREE: &str = "/worktrees/throwaway";
const PREAMBLE: &str = "You may edit this one.";

/// What happened, in order: `create`, `reset`, `remove`, and the label of
/// every refuter call.
type Events = Rc<RefCell<Vec<String>>>;

/// A `deps.worktree` whose three calls append to `events`. `fails` says
/// whether the `n`th (from 0) call of a method rejects.
fn lifecycle(
    host: &mut Host,
    events: &Events,
    fails: impl Fn(&str, usize) -> bool + Clone + 'static,
) -> Value {
    let mut method = |name: &'static str, value: Value| {
        let (events, fails, mut n) = (Rc::clone(events), fails.clone(), 0);
        host.register_fn(move |_| {
            events.borrow_mut().push(name.to_owned());
            n += 1;
            if fails(name, n - 1) {
                Err(format!("{name} failed"))
            } else {
                Ok(value.clone())
            }
        })
    };
    json!({
        "create": method("create", json!({
            "path": WORKTREE, "preamble": PREAMBLE, "options": { "worktree": WORKTREE }
        })),
        "reset": method("reset", Value::Null),
        "remove": method("remove", Value::Null),
    })
}

/// Records the label of every refuter call `script` answers.
fn recording(events: &Events, mut script: impl FnMut(&AgentCall) -> Reply + 'static) -> Agent {
    let events = Rc::clone(events);
    Agent::scripted(move |call| {
        if matches!(parse_label(&call.label), Label::Refute { .. }) {
            events.borrow_mut().push(call.label.clone());
        }
        script(call)
    })
}

/// A blocking plan finding.
fn blocker(id: &str) -> Value {
    json!({ "id": id, "severity": "blocking", "confidence": 95, "what_fails": id })
}

/// Two defects of two reviewers in two files, so two calls: `c0` for `a`, then
/// `c1` for `b`.
fn two_findings() -> Value {
    plant(&[
        ("correctness", json!([defect("a", json!({}))])),
        ("tests", json!([defect("b", json!({}))])),
    ])
}

/// What became of finding `id`, and what its refuter call said about it.
fn graded(out: &Value, id: &str) -> (Value, String) {
    let f = find(out, "survivors", id).cloned().unwrap_or_default();
    (
        f["disposition"].clone(),
        f["found"].as_str().unwrap_or_default().to_owned(),
    )
}

/// Runs a review in `mode` with a [`lifecycle`] and returns its result with
/// the events.
fn review(
    lib: &Lib,
    mode: &str,
    ctx: Value,
    fails: impl Fn(&str, usize) -> bool + Clone + 'static,
    script: impl FnMut(&AgentCall) -> Reply + 'static,
) -> Result<(Value, Vec<String>, Agent), Failure> {
    let events = Events::default();
    let agent = recording(&events, script);
    let mut js = Js::open(lib)?;
    let mut deps = agent.install(&mut js.host);
    deps["worktree"] = lifecycle(&mut js.host, &events, fails);
    let run = js.call("buildReviewPipeline", vec![json!(mode), deps])?;
    let ctx = merge(&[json!({ "target": CHECKOUT }), ctx]);
    let out = split(js.host.call(&run, vec![ctx]))?.map_err(Failure::Js)?;
    let events = events.borrow().clone();
    Ok((out, events, agent))
}

fn never(_: &str, _: usize) -> bool {
    false
}

#[test]
fn executing_calls_share_one_worktree_one_at_a_time_reset_before_each() {
    run_real(|lib| {
        let findings = merge(&[
            two_findings(),
            plant(&[(
                "architecture",
                json!([
                    structural("s", json!({})),
                    violation("v", "docs/rules.md", json!({})),
                    observation("o", json!({}))
                ]),
            )]),
        ]);
        let (out, events, agent) = review(lib, "code", json!({}), never, move |call| {
            planted_reply(&findings, &json!({}), call)
        })?;
        let (reading, executing): (Vec<_>, Vec<_>) =
            events.into_iter().partition(|e| e == "refute:code:reading");
        check_eq!(reading.len(), 1, "one call reads");
        check_eq!(
            executing,
            [
                "create",
                "reset",
                "refute:code:c0",
                "reset",
                "refute:code:c1",
                "remove"
            ],
            "one worktree, reset before each call, the next call after the last"
        );
        check_eq!(
            ids(&out, "survivors"),
            ["a", "b", "s", "v", "o"],
            "all are kept"
        );
        for call in agent.calls() {
            let executes = call.label.starts_with("refute:code:c");
            check_eq!(
                call.opts.get("worktree").cloned(),
                executes.then(|| json!(WORKTREE)),
                "{}: only a call that runs things is handed the worktree",
                call.label
            );
            check_eq!(
                call.prompt.starts_with(PREAMBLE),
                executes,
                "{}: and told about it",
                call.label
            );
        }
        Ok(())
    });
}

#[test]
fn a_crashed_call_is_retried_once_in_a_reset_worktree() {
    run_real(|lib| {
        for crash in [
            || Reply::Throw("boom".to_owned()),
            || Reply::Null,
            || Reply::Value(json!({ "verdicts": [] })),
        ] {
            let (out, events, _) = review(lib, "code", json!({}), never, move |call| {
                if call.label.starts_with("refute:code:c0") {
                    crash()
                } else {
                    planted_reply(&two_findings(), &json!({}), call)
                }
            })?;
            check_eq!(
                events,
                [
                    "create",
                    "reset",
                    "refute:code:c0",
                    "reset",
                    "refute:code:c0:retry",
                    "reset",
                    "refute:code:c1",
                    "remove"
                ],
                "the retry starts from a reset worktree, and the next call still runs"
            );
            let (a, why) = graded(&out, "a");
            check_eq!(a, json!("could-not-run"), "a is kept, nobody ran it");
            check!(!why.is_empty(), "and the failure is on it");
            check_eq!(graded(&out, "b").0, json!("confirmed"), "b was graded");
        }
        Ok(())
    });
}

#[test]
fn a_retry_that_answers_grades_its_finding() {
    run_real(|lib| {
        let (out, _, _) = review(lib, "code", json!({}), never, |call| {
            match call.label.as_str() {
                "refute:code:c0" => Reply::Null,
                _ => planted_reply(
                    &two_findings(),
                    &json!({ "a": { "verdict": "not-reproduced" } }),
                    call,
                ),
            }
        })?;
        check_eq!(
            ids(&out, "survivors"),
            ["b"],
            "the retry did not reproduce a"
        );
        Ok(())
    });
}

#[test]
fn a_failed_create_dispatches_nothing_and_still_removes() {
    run_real(|lib| {
        let (out, events, agent) = review(
            lib,
            "code",
            json!({}),
            |name, _| name == "create",
            |call| planted_reply(&two_findings(), &json!({}), call),
        )?;
        check_eq!(
            events,
            ["create", "remove"],
            "no refuter without a worktree"
        );
        for id in ["a", "b"] {
            let (disposition, why) = graded(&out, id);
            check_eq!(disposition, json!("could-not-run"), "{id} is kept");
            check!(why.contains("create failed"), "with the reason: {why}");
        }
        check!(
            agent.logs().iter().any(|l| l.contains("create failed")),
            "the reason is logged: {:?}",
            agent.logs()
        );
        Ok(())
    });
}

#[test]
fn no_call_follows_a_failed_reset() {
    run_real(|lib| {
        // The second reset fails: b's first attempt.
        let (out, events, _) = review(
            lib,
            "code",
            json!({}),
            |name, n| name == "reset" && n == 1,
            |call| planted_reply(&two_findings(), &json!({}), call),
        )?;
        check_eq!(
            events,
            [
                "create",
                "reset",
                "refute:code:c0",
                "reset",
                "reset",
                "refute:code:c1:retry",
                "remove"
            ],
            "a failed reset uses up the attempt"
        );
        check_eq!(
            graded(&out, "b").0,
            json!("confirmed"),
            "the retry graded b"
        );

        let (out, events, _) = review(
            lib,
            "code",
            json!({}),
            |name, _| name == "reset",
            |call| planted_reply(&two_findings(), &json!({}), call),
        )?;
        check_eq!(
            events,
            ["create", "reset", "reset", "reset", "reset", "remove"],
            "with no reset, no refuter"
        );
        for id in ["a", "b"] {
            let (disposition, why) = graded(&out, id);
            check_eq!(disposition, json!("could-not-run"), "{id} is not graded");
            check!(why.contains("reset failed"), "with the reason: {why}");
        }
        Ok(())
    });
}

#[test]
fn a_failed_removal_changes_no_verdict() {
    run_real(|lib| {
        let (out, _, agent) = review(
            lib,
            "code",
            json!({}),
            |name, _| name == "remove",
            |call| planted_reply(&two_findings(), &json!({}), call),
        )?;
        for id in ["a", "b"] {
            check_eq!(
                graded(&out, id).0,
                json!("confirmed"),
                "{id}'s verdict stands"
            );
        }
        check!(
            agent.logs().iter().any(|l| l.contains("remove failed")),
            "the reason is logged: {:?}",
            agent.logs()
        );
        Ok(())
    });
}

#[test]
fn a_review_with_nothing_to_execute_makes_no_worktree() {
    run_real(|lib| {
        let reading = plant(&[(
            "architecture",
            json!([structural("s", json!({})), observation("o", json!({}))]),
        )]);
        let plan = plant(&[("scope", json!([blocker("p")]))]);
        for (what, mode, findings) in [
            ("nothing but reading", "code", reading),
            ("no findings", "code", json!({})),
            ("plan mode", "plan", plan),
        ] {
            let (_, events, _) = review(lib, mode, json!({}), never, move |call| {
                planted_reply(&findings, &json!({}), call)
            })?;
            let made: Vec<_> = events.iter().filter(|e| !e.contains(':')).collect();
            check!(made.is_empty(), "{what}: {events:?}");
        }
        Ok(())
    });
}

#[test]
fn without_a_worktree_no_defect_call_is_started() {
    run_real(|lib| {
        let agent = Agent::planted(two_findings(), json!({}));
        let out = Js::open(lib)?.review_ok("code", &agent, json!({ "target": CHECKOUT }))?;
        check!(
            agent.calls_with("refute:").is_empty(),
            "nothing was run: {:?}",
            agent.labels()
        );
        for id in ["a", "b"] {
            let (disposition, why) = graded(&out, id);
            check_eq!(disposition, json!("could-not-run"), "{id}");
            check!(!why.is_empty(), "{id} says why");
        }
        Ok(())
    });
}

fn status(worktree: &Path) -> String {
    let out = git(worktree, &["status", "--porcelain", "--ignored"]);
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Edits a tracked file and adds an untracked and an ignored one, as a
/// reproduction might.
fn dirty(worktree: &Path, tracked: &str) -> Result<(), Failure> {
    std::fs::write(worktree.join(tracked), "edited\n")?;
    std::fs::write(worktree.join("notes.txt"), "untracked\n")?;
    std::fs::create_dir_all(worktree.join("build"))?;
    std::fs::write(worktree.join("build/out"), "ignored\n")?;
    Ok(())
}

/// Ignores `build/` in the repository at `root`, for every worktree of it.
fn ignore_build(root: &Path) -> Result<(), Failure> {
    std::fs::write(root.join(".git/info/exclude"), "build/\n").map_err(infra)
}

fn registered(root: &Path) -> String {
    let out = git(root, &["worktree", "list", "--porcelain"]);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_claude_supplier_creates_resets_and_removes_a_real_worktree() {
    run_real(|lib| {
        let plans = PlanRepo::init("demo")?;
        let src = SourceRepo::init(&plans)?;
        ignore_build(&src.root)?;
        let reviewed = commit_file(&src.root, "work.txt", "reviewed\n", "feat: work");
        commit_file(&src.root, "work.txt", "later\n", "feat: more");
        let before = registered(&src.root);

        let mut js = Js::open(lib)?;
        let supplier = js.call(
            "workflowReviewWorktree",
            vec![json!({
                "bin": rdm_bin(), "source": src.root, "head": reviewed, "id": "review-1"
            })],
        )?;
        let command = |name: &str| supplier[name].as_str().unwrap_or_default().to_owned();
        let prepare = || -> Result<PathBuf, Failure> {
            let out = plans.run_ok(&strict(), &command("prepareCommand"))?;
            Ok(PathBuf::from(out.trim_end()))
        };
        let path = prepare()?;
        check_eq!(rev(&path, "HEAD"), reviewed, "at the given commit");
        check!(
            rev(&src.root, "HEAD") != reviewed,
            "not the checkout's HEAD"
        );
        check!(
            path.canonicalize()? != src.root.canonicalize()?,
            "and not the checkout: {}",
            path.display()
        );

        dirty(&path, "work.txt")?;
        check_eq!(prepare()?, path, "a reset keeps the worktree");
        check_eq!(
            std::fs::read_to_string(path.join("work.txt"))?,
            "reviewed\n",
            "the edited tracked file is restored"
        );
        check!(
            !path.join("notes.txt").exists(),
            "the untracked file is gone"
        );
        check_eq!(
            std::fs::read_to_string(path.join("build/out"))?,
            "ignored\n",
            "the ignored file is still there"
        );

        plans.run_ok(&strict(), &command("removeCommand"))?;
        check!(!path.exists(), "the directory is gone");
        check_eq!(registered(&src.root), before, "and the registration");
        check_eq!(status(&src.root), "", "the checkout stayed clean");
        Ok(())
    });
}

/// The command a refuter's prompt gives it to run first.
fn prepare_command(prompt: &str) -> Option<String> {
    let start = format!("{} worktree throwaway ", rdm_bin());
    prompt
        .lines()
        .find(|l| l.trim_start().starts_with(&start))
        .map(|l| l.trim().to_owned())
}

/// Phase-target arguments on the roadmap checkout, plus `extra`.
fn engine_args(fx: &Fx, extra: Value) -> Value {
    args(
        &fx.roadmap_pin,
        merge(&[
            json!({ "roadmap": "rm-rev", "phase": "phase-2-dirty", "persist": true }),
            extra,
        ]),
    )
}

/// What a refuter that runs the reproduction of every finding it is handed in
/// `worktree` finds: `confirmed` when it prints what the finding says.
fn run_reproductions(call: &AgentCall, worktree: &Path) -> Reply {
    let mut verdicts = json!({});
    for f in listed(call) {
        let steps = &f["reproduction"];
        let out = match std::process::Command::new("/bin/sh")
            .args(["-c", steps["command"].as_str().unwrap_or("exit 1")])
            .current_dir(worktree)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .output()
        {
            Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_owned(),
            Err(e) => return Reply::Throw(e.to_string()),
        };
        let holds = steps["observed"] == json!(out);
        verdicts[f["id"].as_str().unwrap_or_default()] = json!({
            "verdict": if holds { "confirmed" } else { "not-reproduced" },
            "found": format!("printed `{out}`"),
        });
    }
    bundle_reply(&verdicts, call)
}

/// A refuter that does what its prompt says: runs the command it names, and
/// in the worktree that prints runs the reproductions it is handed. The second
/// one shows what the first left behind, which is nothing.
#[test]
fn the_engine_hands_refuters_a_worktree_and_the_caller_its_removal() {
    run_real(|lib| {
        let fx = Rc::new(fixture()?);
        let source = fx.roadmap_wt();
        let root = fx.repo.dir.path().join("src");
        ignore_build(&root)?;
        let before = registered(&root);
        let seen: Rc<RefCell<Vec<(PathBuf, String, String)>>> = Rc::default();
        let content = std::fs::read_to_string(source.join("roadmap-work.txt"))?;
        let steps = |command: &str, observed: &str| json!({ "reproduction": { "command": command, "expected": "nothing", "observed": observed } });
        let fleet = crate::driver::fleet(vec![
            finding(
                "one",
                "defect",
                steps("cat roadmap-work.txt", content.trim()),
            ),
            finding(
                "two",
                "defect",
                steps("test -e notes.txt && echo leftovers", "leftovers"),
            ),
        ]);
        let agent = {
            let (fx, seen, fleet) = (Rc::clone(&fx), Rc::clone(&seen), fleet.clone());
            Agent::scripted(move |call| {
                if call.label.starts_with("refute:") {
                    let Some(command) = prepare_command(&call.prompt) else {
                        return Reply::Throw("the prompt names no command".to_owned());
                    };
                    let out = match fx.repo.run_ok(&strict(), &command) {
                        Ok(out) => out,
                        Err(f) => return Reply::Throw(f.to_string()),
                    };
                    let path = PathBuf::from(out.trim_end());
                    seen.borrow_mut()
                        .push((path.clone(), rev(&path, "HEAD"), status(&path)));
                    let reply = run_reproductions(call, &path);
                    if let Err(f) = dirty(&path, "roadmap-work.txt") {
                        return Reply::Throw(f.to_string());
                    }
                    return reply;
                }
                fleet.reply_for(call)
            })
        };
        let result = run_driver(
            lib,
            REVIEW_ENGINE,
            engine_args(&fx, json!({ "worktreeId": "review-1" })),
            &agent,
        )?
        .map_err(Failure::Js)?;
        check_eq!(
            result["outcome"],
            json!("rework"),
            "one was confirmed: {result}"
        );
        check_eq!(
            ids(&result, "findings"),
            ["one"],
            "the other did not reproduce"
        );
        check_eq!(
            result["findings"][0]["found"],
            json!(format!("printed `{}`", content.trim())),
            "with what its reproduction printed"
        );

        let seen = seen.borrow().clone();
        check_eq!(seen.len(), 2, "both refuters ran in it: {seen:?}");
        let head = fx.roadmap_pin.expected_head.clone();
        check_eq!(
            (&seen[0].1, seen[0].2.as_str()),
            (&head, ""),
            "the first finds the reviewed commit"
        );
        check_eq!(
            seen[1],
            (seen[0].0.clone(), head, "!! build/".to_owned()),
            "the second finds the same worktree reset, its build output kept"
        );
        check!(seen[0].0 != source, "it is not the reviewed checkout");
        check_eq!(status(&source), "", "which stayed clean");

        let cleanup = result["worktreeCleanupScript"].as_str().unwrap_or_default();
        fx.repo.run_ok(&strict(), cleanup)?;
        check!(!seen[0].0.exists(), "the caller's cleanup removed it");
        check_eq!(registered(&root), before, "with its registration");
        // Cleanup can run again, and after a review that never made one.
        fx.repo.run_ok(&strict(), cleanup)?;

        // Without an id nothing is run, and there is nothing to clean up.
        let plain = crate::driver::fleet(vec![
            finding("one", "defect", json!({})),
            finding("two", "defect", json!({})),
        ]);
        let without = run_driver(
            lib,
            REVIEW_ENGINE,
            engine_args(&fx, json!({ "worktreeId": Value::Null })),
            &plain,
        )?
        .map_err(Failure::Js)?;
        check!(
            without.get("worktreeCleanupScript").is_none(),
            "nothing to clean up: {without}"
        );
        check!(
            plain.calls_with("refute:").is_empty(),
            "no refuter: {:?}",
            plain.labels()
        );
        check_eq!(registered(&root), before, "and no worktree");
        Ok(())
    });
}

#[test]
fn an_escalated_review_still_returns_the_cleanup() {
    run_real(|lib| {
        let fx = fixture()?;
        let agent = Agent::scripted(|_| Reply::Throw("no model".to_owned()));
        let result = run_driver(
            lib,
            REVIEW_ENGINE,
            engine_args(&fx, json!({ "worktreeId": "review-1" })),
            &agent,
        )?
        .map_err(Failure::Js)?;
        check_eq!(result["outcome"], json!("escalated"), "no finder ran");
        let cleanup = result["worktreeCleanupScript"].as_str().unwrap_or_default();
        check!(!cleanup.is_empty(), "{result}");
        fx.repo.run_ok(&strict(), cleanup)?;
        Ok(())
    });
}

#[test]
fn a_worktree_id_is_refused_when_malformed_or_without_a_pinned_source() {
    run_real(|lib| {
        let agent = Agent::planted(json!({}), json!({}));
        let fx = fixture()?;
        for id in [
            json!(""),
            json!("../x"),
            json!("a b"),
            json!("$(id)"),
            json!("A"),
            json!("a".repeat(65)),
            json!(7),
            json!(true),
        ] {
            let r = run_driver(
                lib,
                REVIEW_ENGINE,
                engine_args(&fx, json!({ "worktreeId": id })),
                &agent,
            )?;
            check!(r.is_err(), "{id} is no worktree id: {r:?}");
        }
        for shape in [json!({ "mode": "plan" }), json!({ "mode": "code" })] {
            let shape = merge(&[
                shape,
                json!({ "context": { "target": "legacy" }, "worktreeId": "review-1" }),
            ]);
            let r = run_driver(lib, REVIEW_ENGINE, shape.clone(), &agent)?;
            check!(r.is_err(), "{shape} has no source: {r:?}");
        }
        check!(agent.calls().is_empty(), "nothing was dispatched");
        Ok(())
    });
}
