//! The project guidance a review's agents are handed: every test takes the
//! `rdm guidance show` command out of a prompt the real engine built, runs it
//! against `CARGO_BIN_EXE_rdm`, and looks at which documents it prints and at
//! which revision, or lands the persist script the engine returned and reads
//! the recorded guidance back.
//!
//! Each guidance document's body is one marker word of its own, so a command's
//! output says exactly which documents an agent was given. Commands run with
//! `PATH=/usr/bin:/bin` from outside every checkout.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::driver::{
    Fx, PROJECT, args, drive, finding, fixture, fleet, land, persist_args, strict, triaged_on,
};
use crate::plan_driver::{drive_real, plan_repo};
use crate::plan_fixture::{Pin, PlanRepo, Run, SourceRepo, branch, rev, review_id};
use crate::sandbox::git_test_support::git;
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, Failure, Lib, Outcome, REVIEW_ENGINE, Reply, bundle_reply, infra, merge, run_driver,
    run_real, strings, violation,
};

/// Every marker a test plants, so an unexpected document is seen too.
const MARKERS: [&str; 10] = [
    "ALDER", "BIRCH", "CEDAR", "DOGWOOD", "ELDER", "FIR", "HAZEL", "JUNIPER", "LARCH", "MAPLE",
];

/// A guidance document of `kind` whose body is `marker`; `extra` is further
/// frontmatter.
fn doc(kind: &str, stage: &str, extra: &str, marker: &str) -> String {
    format!("---\ntitle: T\nkind: {kind}\nstages: [{stage}]\n{extra}---\n\n{marker}\n")
}

/// Commits `files` (path, content) on `dir`'s branch; the commit.
fn commit(dir: &Path, files: &[(&str, &str)]) -> Result<String, Failure> {
    for (path, content) in files {
        let path = dir.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(infra)?;
        }
        std::fs::write(&path, content).map_err(infra)?;
    }
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "--quiet", "-m", "chore: files"]);
    Ok(rev(dir, "HEAD"))
}

/// `base..HEAD` of the worktree `wt`.
fn pin_from(wt: &Path, base: String) -> Pin {
    Pin {
        source: wt.to_string_lossy().into_owned(),
        base,
        expected_head: rev(wt, "HEAD"),
        expected_branch: branch(wt),
    }
}

/// [`fixture`] whose reviewed range is the commit of `after` on top of the
/// commit of `before`.
fn reviewed(before: &[(&str, &str)], after: &[(&str, &str)]) -> Result<Fx, Failure> {
    let mut fx = fixture()?;
    let wt = fx.roadmap_wt();
    let base = commit(&wt, before)?;
    commit(&wt, after)?;
    fx.roadmap_pin = pin_from(&wt, base);
    Ok(fx)
}

/// The one guidance command `prompt` tells its agent to run.
fn command(prompt: &str) -> Result<String, Failure> {
    let found: Vec<&str> = prompt
        .lines()
        .map(str::trim)
        .filter(|l| l.contains(" guidance show "))
        .collect();
    check_eq!(found.len(), 1, "one guidance command: {prompt}");
    Ok(found[0].to_owned())
}

/// What the guidance command of `prompt` prints.
fn handed(repo: &PlanRepo, prompt: &str) -> Result<String, Failure> {
    repo.run_ok(&strict(), &command(prompt)?)
}

/// Asserts the line of `prompt` right after `command` tells the agent to read
/// all of that command's output, in the file it was saved to if there is one.
/// Only that line counts: a prompt may carry two commands, and what is said of
/// one says nothing of the other.
pub(crate) fn assert_read_whole(label: &str, prompt: &str, command: &str) -> Outcome {
    let next = prompt
        .lines()
        .skip_while(|l| l.trim() != command)
        .nth(1)
        .unwrap_or_default();
    for phrase in [
        "all of its output",
        "saves the output to a file",
        "open that file",
    ] {
        check!(
            next.contains(phrase),
            "{label}: the line after `{command}` says {phrase:?}: {next}"
        );
    }
    Ok(())
}

/// The markers in `text`.
fn markers(text: &str) -> BTreeSet<&'static str> {
    MARKERS.into_iter().filter(|m| text.contains(m)).collect()
}

/// A review whose `dim` finder reports `found` and whose other finders report
/// nothing; the refuter upholds it, with the fields of `verdict` in its reply.
pub(crate) fn planted(dim: &'static str, found: Value, verdict: Value) -> Agent {
    let id = found["id"].as_str().unwrap_or_default().to_owned();
    Agent::scripted(move |call| {
        let label = call.label.as_str();
        if label.starts_with("refute:code:") {
            bundle_reply(&json!({ id.as_str(): verdict }), call)
        } else if label.starts_with("find:") && label.ends_with(&format!(":{dim}")) {
            Reply::Value(json!({ "findings": [found] }))
        } else if label == "find:code:ac" {
            Reply::Value(json!({ "findings": [],
                "ac": [{ "criterion": "AC1: it works", "status": "PASS", "evidence": "tested" }] }))
        } else if label.starts_with("find:") {
            Reply::Value(json!({ "findings": [] }))
        } else {
            Reply::Value(merge(&[
                json!({ "refuted": false, "confidence": 95 }),
                verdict.clone(),
            ]))
        }
    })
}

/// A verdict that says nothing beyond upholding the finding.
pub(crate) fn upheld() -> Value {
    json!({})
}

/// A blocking finding of a plan reviewer, plus `extra`.
fn plan_finding(id: &str, extra: Value) -> Value {
    merge(&[
        json!({ "id": id, "severity": "blocking", "confidence": 90, "what_fails": format!("{id} fails") }),
        extra,
    ])
}

/// Runs the persist script of a review in project `prv` as `run` says; the
/// review it created.
fn land_as(repo: &PlanRepo, run: &Run, script: &str) -> Result<Value, Failure> {
    let out = repo.run_ok(run, script)?;
    let id = review_id(&out)
        .ok_or_else(|| Failure::Check(format!("the script prints the review's id: {out}")))?;
    repo.review("prv", &id)
}

/// The code engine under `agent`.
pub(crate) fn drive_as(lib: &Lib, args: Value, agent: &Agent) -> Result<Value, Failure> {
    run_driver(lib, REVIEW_ENGINE, args, agent)?.map_err(Failure::Js)
}

// --- What the reviewers of a first code review receive ------------------------------

#[test]
fn code_finders_receive_the_documents_for_their_reviewer_and_paths() {
    run_real(|lib| {
        let emacs = "scope: [editors/emacs/]\n";
        let fx = reviewed(
            &[
                (
                    "docs/guidance/emacs-tests.md",
                    &doc(
                        "practice",
                        "review",
                        &format!("{emacs}reviewers: [tests]\n"),
                        "ALDER",
                    ),
                ),
                (
                    "docs/guidance/emacs-security.md",
                    &doc(
                        "premise",
                        "review",
                        &format!("{emacs}reviewers: [security]\n"),
                        "BIRCH",
                    ),
                ),
                (
                    "docs/guidance/core.md",
                    &doc("premise", "review", "scope: ['rdm-core/**']\n", "CEDAR"),
                ),
                (
                    "docs/guidance/layers.md",
                    &doc("architecture", "review", "", "DOGWOOD"),
                ),
                (
                    "docs/guidance/planning.md",
                    &doc("premise", "plan", "", "ELDER"),
                ),
            ],
            &[("editors/emacs/rdm.el", ";;; rdm.el\n")],
        )?;
        let (r, agent) = drive(lib, persist_args(&fx.roadmap_pin), vec![])?;
        check_eq!(r["outcome"], json!("reviewed"), "a clean review");
        let finders = agent.calls_with("find:");
        check_eq!(finders.len(), 7, "the whole code fleet");
        for call in finders {
            let want: BTreeSet<&str> = match call.label.as_str() {
                "find:code:tests" => ["ALDER"].into(),
                "find:code:security" => ["BIRCH"].into(),
                "find:code:architecture" => ["DOGWOOD"].into(),
                _ => BTreeSet::new(),
            };
            check_eq!(
                markers(&handed(&fx.repo, &call.prompt)?),
                want,
                "{}",
                call.label
            );
        }
        Ok(())
    });
}

#[test]
fn a_range_that_edits_guidance_is_judged_by_the_text_at_its_base() {
    run_real(|lib| {
        let everyone = "premise";
        let fx = reviewed(
            &[(
                "docs/guidance/trust.md",
                &doc(everyone, "review", "", "ALDER"),
            )],
            &[(
                "docs/guidance/trust.md",
                &doc(everyone, "review", "", "BIRCH"),
            )],
        )?;
        let findings = vec![
            finding("one", "defect", json!({})),
            violation("two", "docs/guidance/trust.md", json!({})),
        ];
        let (_, agent) = drive(lib, persist_args(&fx.roadmap_pin), findings)?;
        let calls: Vec<_> = agent
            .calls()
            .into_iter()
            .filter(|c| c.label.starts_with("find:") || c.label.starts_with("refute:"))
            .collect();
        check_eq!(calls.len(), 9, "seven finders and two refuters");
        for call in calls {
            let printed = handed(&fx.repo, &call.prompt)?;
            check_eq!(markers(&printed), ["ALDER"].into(), "{}", call.label);
            check!(
                printed.contains(&fx.roadmap_pin.base),
                "{}: read at the base: {printed}",
                call.label
            );
            assert_read_whole(&call.label, &call.prompt, &command(&call.prompt)?)?;
        }
        Ok(())
    });
}

#[test]
fn a_repository_without_guidance_hands_out_its_principles_file() {
    run_real(|lib| {
        let fx = reviewed(
            &[("docs/principles.md", "Our principles: MAPLE.\n")],
            &[("src/lib.rs", "// one\n")],
        )?;
        let (_, agent) = drive(lib, persist_args(&fx.roadmap_pin), vec![])?;
        for call in agent.calls_with("find:") {
            check_eq!(
                markers(&handed(&fx.repo, &call.prompt)?),
                ["MAPLE"].into(),
                "{}",
                call.label
            );
        }
        Ok(())
    });
}

/// The survivors-only shape pins no source and names no project, so there is
/// no command to hand out.
#[test]
fn a_review_of_an_unpinned_target_names_no_guidance_command() {
    run_real(|lib| {
        for mode in ["code", "plan"] {
            let (dim, found) = if mode == "code" {
                (
                    "correctness",
                    violation("one", "docs/principles.md", json!({})),
                )
            } else {
                ("scope", plan_finding("one", json!({})))
            };
            let agent = planted(dim, found, upheld());
            let r = drive_as(
                lib,
                json!({ "mode": mode, "context": { "target": "a loose diff" } }),
                &agent,
            )?;
            check_eq!(
                r["survivors"].as_array().map(Vec::len),
                Some(1),
                "{mode}: it ran"
            );
            for call in agent.calls() {
                check!(
                    !call.prompt.contains(" guidance show "),
                    "{mode}: {} names a command: {}",
                    call.label,
                    call.prompt
                );
                check!(
                    !call.prompt.contains("all of its output"),
                    "{mode}: {} is told to read the output of no command: {}",
                    call.label,
                    call.prompt
                );
            }
        }
        Ok(())
    });
}

// --- A follow-up review ---------------------------------------------------------------

/// The follow-up of a triaged review whose reviewed range edited
/// `docs/guidance/trust.md`, in a branch that edited it again before the
/// follow-up. The first range also changed `first/a.rs` and the commit since
/// changed `later/b.rs`; a document is scoped to each (`DOGWOOD` and `ELDER`).
struct FollowUp {
    fx: Fx,
    /// The base of the review the follow-up follows.
    first_base: String,
    result: Value,
    agent: Agent,
}

fn follow_up(lib: &Lib, reviewers: &str) -> Result<FollowUp, Failure> {
    let at = |marker: &str| doc("premise", "review", reviewers, marker);
    let fx = reviewed(
        &[
            ("docs/guidance/trust.md", &at("ALDER")),
            (
                "docs/guidance/first.md",
                &doc("premise", "review", "scope: ['first/**']\n", "DOGWOOD"),
            ),
            (
                "docs/guidance/later.md",
                &doc("premise", "review", "scope: ['later/**']\n", "ELDER"),
            ),
        ],
        &[
            ("docs/guidance/trust.md", &at("BIRCH")),
            ("first/a.rs", "// a\n"),
        ],
    )?;
    let first_base = fx.roadmap_pin.base.clone();
    let mut t = triaged_on(lib, fx, false)?;
    t.head = commit(
        &t.fx.roadmap_wt(),
        &[
            ("docs/guidance/trust.md", &at("CEDAR")),
            ("later/b.rs", "// b\n"),
        ],
    )?;
    let agent = planted(
        "follow-up",
        violation("late", "docs/guidance/trust.md", json!({})),
        upheld(),
    );
    let result = drive_as(lib, t.args(), &agent)?;
    check_eq!(result["reReview"], json!("follow-up"), "the engine's mode");
    check_eq!(
        agent
            .calls()
            .iter()
            .map(|c| c.label.clone())
            .collect::<Vec<_>>(),
        vec!["find:code:follow-up", "refute:code:reading"],
        "its one finder and the refuter that reads the rule it cites"
    );
    Ok(FollowUp {
        fx: t.fx,
        first_base,
        result,
        agent,
    })
}

#[test]
fn a_follow_up_receives_a_document_for_one_reviewer_only() {
    run_real(|lib| {
        let f = follow_up(lib, "reviewers: [security]\n")?;
        for call in f.agent.calls() {
            check!(
                handed(&f.fx.repo, &call.prompt)?.contains("ALDER"),
                "{}: the document routed to the security reviewer",
                call.label
            );
        }
        Ok(())
    });
}

#[test]
fn a_follow_up_receives_the_documents_for_the_paths_changed_since() {
    run_real(|lib| {
        let f = follow_up(lib, "")?;
        for call in f.agent.calls() {
            check_eq!(
                markers(&handed(&f.fx.repo, &call.prompt)?),
                ["ALDER", "ELDER"].into(),
                "{}: not the one for a path only the first range changed",
                call.label
            );
            assert_read_whole(&call.label, &call.prompt, &command(&call.prompt)?)?;
        }
        Ok(())
    });
}

/// `trust.md` says one thing at the first review's base, another at that
/// review's head (which is the follow-up's own base) and a third at the head.
#[test]
fn a_follow_up_reads_the_revision_the_followed_review_recorded() {
    run_real(|lib| {
        let f = follow_up(lib, "")?;
        for call in f.agent.calls() {
            let printed = handed(&f.fx.repo, &call.prompt)?;
            let texts = ["ALDER", "BIRCH", "CEDAR"].map(|m| printed.contains(m));
            check_eq!(texts, [true, false, false], "{}", call.label);
            check!(
                printed.contains(&f.first_base),
                "{}: read at the first review's base: {printed}",
                call.label
            );
        }
        // The follow-up records that revision in turn.
        let (review, _) = land(&f.fx, &f.result)?;
        check_eq!(
            review["guidance"],
            json!({ "revision": f.first_base,
                    "documents": ["docs/guidance/later.md", "docs/guidance/trust.md"] }),
            "the follow-up's own record"
        );
        Ok(())
    });
}

// --- A roadmap sweep -------------------------------------------------------------------

#[test]
fn each_unit_of_a_sweep_receives_the_documents_for_what_its_own_document_cites() {
    run_real(|lib| {
        let repo = plan_repo()?;
        repo.seed(&[
            &[
                "roadmap",
                "create",
                "sweep",
                "--title",
                "Sweep",
                "--body",
                "Reshape [the core](rdm:src/core/lib.rs).",
                "--no-edit",
                "--project",
                "prv",
            ],
            &[
                "phase",
                "create",
                "api",
                "--title",
                "Api",
                "--number",
                "1",
                "--body",
                "Change [the server](rdm:src/api/server.rs).",
                "--no-edit",
                "--roadmap",
                "sweep",
                "--project",
                "prv",
            ],
            &[
                "phase",
                "create",
                "web",
                "--title",
                "Web",
                "--number",
                "2",
                "--body",
                "Change [the page](rdm:src/web/page.ts).",
                "--no-edit",
                "--roadmap",
                "sweep",
                "--project",
                "prv",
            ],
        ])?;
        let src = SourceRepo::init(&repo)?;
        let scoped = |dir: &str, marker: &str| {
            doc("premise", "plan", &format!("scope: ['{dir}/**']\n"), marker)
        };
        commit(
            &src.root,
            &[
                ("docs/guidance/core.md", &scoped("core", "ALDER")),
                ("docs/guidance/api.md", &scoped("api", "BIRCH")),
                ("docs/guidance/web.md", &scoped("web", "CEDAR")),
                ("docs/guidance/uncited.md", &scoped("cli", "DOGWOOD")),
            ],
        )?;
        let mut js = crate::support::Js::open(lib)?;
        let (_, agent) = drive_real(
            &mut js,
            json!({ "rdmBin": rdm_bin(), "project": "prv", "roadmap": "sweep",
                    "phases": [{ "stem": "phase-1-api" }, { "stem": "phase-2-web" }] }),
            Agent::scripted(|_| Reply::Value(json!({ "findings": [] }))),
        )?;
        let run = Run::bare().cwd(&src.root);
        // A finder's unit is the one whose document its prompt tells it to read.
        let units = [
            ("roadmap show sweep --project prv --numbered", 1, "ALDER"),
            ("phase show phase-1-api --roadmap sweep", 3, "BIRCH"),
            ("phase show phase-2-web --roadmap sweep", 3, "CEDAR"),
        ];
        let finders = agent.calls_with("find:");
        check_eq!(finders.len(), 7, "every unit's reviewers");
        for (reads, reviewers, marker) in units {
            let of_unit: Vec<_> = finders
                .iter()
                .filter(|c| c.prompt.contains(reads))
                .collect();
            check_eq!(of_unit.len(), reviewers, "{reads}: its reviewers");
            for call in of_unit {
                let printed = repo.run_ok(&run, &command(&call.prompt)?)?;
                check_eq!(
                    markers(&printed),
                    [marker].into(),
                    "{reads}: {}",
                    call.label
                );
            }
        }
        Ok(())
    });
}

// --- A refuter and its finder ------------------------------------------------------------

/// The arguments of a plan review of `plan/<slug>`, with `extra`.
fn plan_args(slug: &str, extra: Value) -> Value {
    merge(&[
        json!({ "rdmBin": rdm_bin(), "project": "prv", "implementationPlan": true,
                "planSlug": slug, "persist": true }),
        extra,
    ])
}

/// The command of the one call labelled `label`.
fn command_of(agent: &Agent, label: &str) -> Result<String, Failure> {
    let calls = agent.calls_with(label);
    check_eq!(calls.len(), 1, "one {label} call");
    command(&calls[0].prompt)
}

#[test]
fn a_refuter_is_handed_what_its_finders_read() {
    run_real(|lib| {
        // One document for each of two reviewers, both edited by the range.
        let routed = |reviewer: &str, marker: &str| {
            let to = format!("reviewers: [{reviewer}]\n");
            doc("practice", "review", &to, marker)
        };
        let fx = reviewed(
            &[
                ("docs/guidance/logic.md", &routed("correctness", "ALDER")),
                ("docs/guidance/tests.md", &routed("tests", "BIRCH")),
            ],
            &[
                ("docs/guidance/logic.md", &routed("correctness", "CEDAR")),
                ("docs/guidance/tests.md", &routed("tests", "DOGWOOD")),
            ],
        )?;
        let findings = vec![
            finding("run", "defect", json!({})),
            violation("read", "docs/guidance/tests.md", json!({})),
        ];
        let (_, agent) = drive(lib, persist_args(&fx.roadmap_pin), findings)?;
        let mut read = BTreeSet::new();
        for dim in ["correctness", "tests"] {
            let finder = &agent.calls_with(&format!("find:code:{dim}"))[0];
            read.extend(markers(&handed(&fx.repo, &finder.prompt)?));
        }
        check_eq!(read, ["ALDER", "BIRCH"].into(), "each finder read its own");
        let refuters = agent.calls_with("refute:");
        check_eq!(refuters.len(), 2, "one runs, one reads");
        for call in refuters {
            check_eq!(
                markers(&handed(&fx.repo, &call.prompt)?),
                read,
                "{}: every document its finders read, at the same revision",
                call.label
            );
        }

        let mut js = crate::support::Js::open(lib)?;
        let agent = planted(
            "code-change",
            plan_finding("vague", json!({ "concern": "code-change" })),
            upheld(),
        );
        let (_, agent) = drive_real(&mut js, plan_args("p", json!({})), agent)?;
        check_eq!(
            command_of(&agent, "refute:plan:vague")?,
            command_of(&agent, "find:plan:code-change")?,
            "plan"
        );
        for label in ["find:plan:code-change", "refute:plan:vague"] {
            let call = &agent.calls_with(label)[0];
            assert_read_whole(label, &call.prompt, &command(&call.prompt)?)?;
        }
        Ok(())
    });
}

// --- A finding a premise downgraded ---------------------------------------------------------

#[test]
fn a_premise_citation_leaves_a_clean_review_reviewed() {
    run_real(|lib| {
        let premise = json!({ "document": "docs/guidance/trust.md", "anchor": "TRUST-1" });
        let claimed = |concern: &str, extra: &Value| {
            merge(&[
                json!({ "concern": concern, "assumed_attacker": "another local user" }),
                extra.clone(),
            ])
        };
        let cited = json!({ "premise": premise });
        let by_refuter = merge(&[upheld(), cited.clone()]);
        // Who cites the premise, and how many refuters that takes.
        for (who, extra, verdict, refuters) in [
            ("the finder", &cited, upheld(), 0),
            ("the refuter", &json!({}), by_refuter, 1),
        ] {
            let fx = fixture()?;
            let agent = planted(
                "security",
                finding("exposed", "defect", claimed("security", extra)),
                verdict.clone(),
            );
            let r = drive_as(lib, persist_args(&fx.roadmap_pin), &agent)?;
            check_eq!(r["outcome"], json!("reviewed"), "code, cited by {who}: {r}");
            let mut js = crate::support::Js::open(lib)?;
            let plan_agent = planted(
                "architectural-fit",
                plan_finding("exposed", claimed("architectural-fit", extra)),
                verdict,
            );
            let (p, plan_agent) = drive_real(&mut js, plan_args("p", json!({})), plan_agent)?;
            check_eq!(p["outcome"], json!("reviewed"), "plan, cited by {who}: {p}");
            let as_recorded = json!({ "kind": "observation", "claimedKind": "defect" });
            let as_reported = json!({ "severity": "blocking" });
            for (mode, result, agent, want) in [
                ("code", &r, &agent, as_recorded),
                ("plan", &p, &plan_agent, as_reported),
            ] {
                let findings = result["findings"].as_array().cloned().unwrap_or_default();
                check_eq!(findings.len(), 1, "{mode}, {who}: it is in the result");
                check_eq!(
                    findings[0],
                    merge(&[findings[0].clone(), want, cited.clone()]),
                    "{mode}, {who}: with its citation, and still saying what it claimed"
                );
                check_eq!(
                    agent.calls_with("refute:").len(),
                    refuters,
                    "{mode}, {who}: refuters"
                );
            }

            // The review it is persisted as approves and shows the citation.
            let (review, _) = land(&fx, &r)?;
            check_eq!(review["verdict"], json!("approve"), "{who}: the verdict");
            let body = review["comments"][0]["body"].as_str().unwrap_or_default();
            check!(
                body.contains("docs/guidance/trust.md#TRUST-1"),
                "{who}: the comment names the premise: {body}"
            );
        }
        Ok(())
    });
}

// --- The persisted review ---------------------------------------------------------------------

/// Every document path the finders of `agent` are handed, by running each
/// one's command.
fn handed_out(repo: &PlanRepo, run: &Run, agent: &Agent) -> Result<BTreeSet<String>, Failure> {
    let mut paths = BTreeSet::new();
    for call in agent.calls_with("find:") {
        let printed: Value = serde_json::from_str(
            &repo.run_ok(run, &format!("{} --format json", command(&call.prompt)?))?,
        )
        .map_err(infra)?;
        for document in printed["documents"].as_array().into_iter().flatten() {
            paths.insert(document["path"].as_str().unwrap_or_default().to_owned());
        }
    }
    Ok(paths)
}

/// Asserts `review` records `documents` at `revision`, that they are what
/// `agent`'s finders were handed, and that the text output shows both.
fn assert_recorded(
    repo: &PlanRepo,
    project: &str,
    run: &Run,
    agent: &Agent,
    review: &Value,
    revision: &str,
    documents: &[&str],
) -> Outcome {
    check_eq!(
        review["guidance"],
        json!({ "revision": revision, "documents": documents }),
        "the recorded guidance"
    );
    check_eq!(
        handed_out(repo, run, agent)?,
        documents
            .iter()
            .map(|d| (*d).to_owned())
            .collect::<BTreeSet<_>>(),
        "which is what the reviewers were handed"
    );
    let id = review["id"].as_str().unwrap_or_default();
    let text = repo.ok("reader", &["review", "show", id, "--project", project])?;
    for shown in documents.iter().chain([&revision]) {
        check!(text.contains(shown), "the text output has {shown}: {text}");
    }
    Ok(())
}

#[test]
fn persisting_a_review_records_its_guidance() {
    run_real(|lib| {
        // A code review.
        let fx = reviewed(
            &[
                (
                    "docs/guidance/security.md",
                    &doc("premise", "review", "reviewers: [security]\n", "ALDER"),
                ),
                (
                    "docs/guidance/src.md",
                    &doc("practice", "review", "scope: ['src/**']\n", "BIRCH"),
                ),
                (
                    "docs/guidance/web.md",
                    &doc("practice", "review", "scope: ['web/**']\n", "CEDAR"),
                ),
            ],
            &[("src/lib.rs", "// one\n")],
        )?;
        let (r, agent) = drive(lib, persist_args(&fx.roadmap_pin), vec![])?;
        let (review, _) = land(&fx, &r)?;
        assert_recorded(
            &fx.repo,
            PROJECT,
            &strict(),
            &agent,
            &review,
            &fx.roadmap_pin.base,
            &["docs/guidance/security.md", "docs/guidance/src.md"],
        )?;

        // A plan review: `api.md` applies to what the plan cites, `web.md`
        // does not, and no reviewer of an implementation plan is `scope`.
        let repo = plan_repo()?;
        repo.seed(&[&[
            "plan",
            "create",
            "cites",
            "--title",
            "Cites",
            "--implements",
            "task/t",
            "--body",
            "Change [the server](rdm:src/api/server.rs).",
            "--no-edit",
            "--project",
            "prv",
        ]])?;
        let src = SourceRepo::init(&repo)?;
        let wt = src.add_worktree(&repo, "task/t", "prv")?;
        let docs = |marker: &str| {
            [
                (
                    "docs/guidance/api.md",
                    doc("architecture", "plan", "scope: ['api/**']\n", marker),
                ),
                (
                    "docs/guidance/scope.md",
                    doc("premise", "plan", "reviewers: [scope]\n", "FIR"),
                ),
                (
                    "docs/guidance/web.md",
                    doc("architecture", "plan", "scope: ['web/**']\n", "HAZEL"),
                ),
            ]
        };
        let old = docs("ALDER");
        let base = commit(&wt, &old.each_ref().map(|(p, c)| (*p, c.as_str())))?;
        commit(
            &wt,
            &[(
                "docs/guidance/late.md",
                &doc("premise", "plan", "", "JUNIPER"),
            )],
        )?;
        let new = docs("BIRCH");
        let main = commit(&src.root, &new.each_ref().map(|(p, c)| (*p, c.as_str())))?;
        let source = pin_from(&wt, base.clone());
        // With a pin the command and the script find the checkout themselves;
        // without one they read the project's repository from where they run.
        for (what, extra, run, revision, marker) in [
            (
                "pinned",
                merge(&[source.args(), json!({ "task": "t" })]),
                Run::bare(),
                &base,
                "ALDER",
            ),
            (
                "unpinned",
                json!({}),
                Run::bare().cwd(&src.root),
                &main,
                "BIRCH",
            ),
        ] {
            let mut js = crate::support::Js::open(lib)?;
            let (r, agent) = drive_real(
                &mut js,
                plan_args("cites", extra),
                Agent::scripted(|_| Reply::Value(json!({ "findings": [] }))),
            )?;
            let fit = agent.calls_with("find:plan:architectural-fit");
            check_eq!(fit.len(), 1, "{what}: the reviewer ran");
            let printed = repo.run_ok(&run, &command(&fit[0].prompt)?)?;
            check_eq!(markers(&printed), [marker].into(), "{what}: its text");
            let script = r["persistScript"].as_str().unwrap_or_default();
            let review = land_as(&repo, &run, script)?;
            assert_recorded(
                &repo,
                "prv",
                &run,
                &agent,
                &review,
                revision,
                &["docs/guidance/api.md"],
            )?;
        }

        // An item under review by itself: its unit's script records too.
        let mut js = crate::support::Js::open(lib)?;
        let (r, agent) = drive_real(
            &mut js,
            json!({ "rdmBin": rdm_bin(), "project": "prv", "task": "t", "persist": true }),
            Agent::scripted(|_| Reply::Value(json!({ "findings": [] }))),
        )?;
        let run = Run::bare().cwd(&src.root);
        let script = strings(&r["units"][0]["persistCommands"]).join("\n");
        let review = land_as(&repo, &run, &script)?;
        assert_recorded(
            &repo,
            "prv",
            &run,
            &agent,
            &review,
            &main,
            &["docs/guidance/scope.md"],
        )
    });
}

#[test]
fn a_persisted_review_records_nothing_when_its_guidance_cannot_be_read() {
    run_real(|lib| {
        let fx = reviewed(
            &[("docs/guidance/broken.md", "no frontmatter\n")],
            &[("src/lib.rs", "// one\n")],
        )?;
        let (r, agent) = drive(lib, persist_args(&fx.roadmap_pin), vec![])?;
        let finder = &agent.calls_with("find:code:security")[0];
        check!(
            !fx.repo
                .run(&strict(), &command(&finder.prompt)?)?
                .status
                .success(),
            "the fixture's guidance is invalid"
        );
        let (review, _) = land(&fx, &r)?;
        check_eq!(review["state"], json!("submitted"), "the review stands");
        check_eq!(review["verdict"], json!("approve"), "with its verdict");
        check!(
            review.get("guidance").is_none(),
            "and records no guidance: {review}"
        );
        Ok(())
    });
}

/// `fleet` and `args` keep a task target working like a phase's: its worktree
/// is another checkout, and its command reads that one.
#[test]
fn a_task_review_reads_guidance_in_the_tasks_own_checkout() {
    run_real(|lib| {
        let fx = fixture()?;
        let wt = Path::new(&fx.task_pin.source).to_owned();
        let base = commit(
            &wt,
            &[(
                "docs/guidance/task.md",
                &doc("premise", "review", "", "LARCH"),
            )],
        )?;
        commit(&wt, &[("task.rs", "// one\n")])?;
        let agent = fleet(vec![]);
        drive_as(
            lib,
            args(
                &pin_from(&wt, base),
                json!({ "task": "standalone-task", "gate": false }),
            ),
            &agent,
        )?;
        for call in agent.calls_with("find:") {
            check_eq!(
                markers(&handed(&fx.repo, &call.prompt)?),
                ["LARCH"].into(),
                "{}",
                call.label
            );
        }
        Ok(())
    });
}
