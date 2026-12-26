//! A sweep of existing code: the real script takes units and scripted answers,
//! and gives back the tasks it proposes, as commands.
//!
//! The commands are run against `CARGO_BIN_EXE_rdm` in a temporary plan repo
//! where a test is about the task, and so are those that the agents are told to
//! run, in a temporary source repository. Whether a real finder sees a breach, keeps to
//! its rule, or reads its files to the end is not covered here: every agent is
//! scripted.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::driver::PROJECT;
use crate::guidance::{commit, doc, handed, markers};
use crate::plan_fixture::{PlanRepo, Run, Shell};
use crate::sandbox::git_test_support::git;
use crate::sandbox::rdm_bin;
use crate::support::{
    Agent, AgentCall, Failure, Lib, Outcome, Reply, bundle_reply, listed, merge, run_driver,
    run_real, strings,
};

const SWEEP_ENGINE: &str = ".claude/workflows/rdm-wf-standards-sweep.js";
/// The commit the units were made at.
const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const SOURCE: &str = "/checkouts/the demo";
/// How many characters the places of one body may have together.
const LIMIT: usize = 20_000;

// --- What a caller passes ------------------------------------------------------------------------

/// The unit of `rule` for `files`, whose directory is its module.
fn unit(rule: &str, score: u64, files: &[&str]) -> Value {
    let module = files[0].split('/').next().unwrap_or_default();
    json!({
        "rank": 1, "part": 1, "parts": 1, "commits": 1, "lines": score, "score": score,
        "rule": { "id": rule, "title": format!("{rule} in short") },
        "document": { "path": document(rule), "title": "Rules", "kind": "practice" },
        "module": module, "files": files,
    })
}

/// The document of `rule`.
fn document(rule: &str) -> String {
    format!("docs/guidance/{}.md", rule.to_lowercase())
}

/// What `rdm guidance units --format json` prints for `list`, the best of 40.
fn units(list: &[Value]) -> Value {
    json!({
        "revision": REVISION, "days": 180, "depth": 1, "location": "docs/guidance/*.md",
        "fallback": false, "left_out": [], "max_lines": 5000, "spread": true,
        "total": 40, "units": list,
    })
}

/// The arguments of a sweep of `list` that may run reproductions, plus `extra`.
fn arguments(list: &[Value], extra: Value) -> Value {
    let shared = json!({
        "units": units(list), "knownDeviations": [], "source": SOURCE,
        "rdmBin": rdm_bin(), "project": PROJECT, "worktreeId": "sweep-1",
    });
    merge(&[shared, extra])
}

fn sweep(lib: &Lib, args: Value, agent: &Agent) -> Result<Value, Failure> {
    run_driver(lib, SWEEP_ENGINE, args, agent)?.map_err(Failure::Js)
}

// --- What the agents answer ----------------------------------------------------------------------

/// A finder's claim that the code of `symbol` in `path` breaks `rule`. Its quote
/// is `code of <symbol>`.
fn breach(rule: &str, path: &str, symbol: &str) -> Value {
    json!({
        "kind": "violation", "rule_anchor": rule, "rule_text": format!("{rule} says never."),
        "path": path, "symbol": symbol, "quote": format!("code of {symbol}"),
        "what_fails": format!("{symbol} does it"), "why": "it matters",
    })
}

/// [`breach`] as a claim about behavior.
fn misbehavior(rule: &str, path: &str, symbol: &str) -> Value {
    let reproduction = json!({ "command": format!("run {symbol}"),
        "expected": format!("{symbol} is quiet"), "observed": format!("{symbol} is loud") });
    let own = json!({ "kind": "defect", "reproduction": reproduction });
    merge(&[breach(rule, path, symbol), own])
}

/// How the consolidator answers.
#[derive(Clone)]
enum Causes {
    /// Every finding has the same.
    One,
    /// Each finding has its own.
    Own,
    /// The findings with these quotes have one; each other has its own.
    Shared(Vec<&'static str>),
    /// Not at all, or with this.
    Fails(Reply),
}

/// A fleet whose finder of unit `u1` answers `found.u1`: a list of findings with
/// every file read, a whole reply when it is an object, nothing when `null`, and
/// a crash when it is text. The refuter of the finding `u1-1`, the first of
/// `u1`, answers `verdicts["u1-1"]`, by default that it is confirmed, and its
/// whole call crashes when that is text.
fn fleet(found: Value, verdicts: Value, causes: Causes) -> Agent {
    Agent::scripted(move |call| {
        let label = call.label.trim_end_matches(":retry");
        if let Some(id) = label.strip_prefix("find:sweep:") {
            return match &found[id] {
                Value::Array(list) => Reply::Value(json!({ "findings": list, "not_read": [] })),
                Value::String(error) => Reply::Throw(error.clone()),
                Value::Null => Reply::Null,
                reply => Reply::Value(reply.clone()),
            };
        }
        if label.starts_with("refute:") {
            let crash = listed(call)
                .iter()
                .find_map(|f| verdicts[text(&f["id"])].as_str().map(str::to_owned));
            return crash.map_or_else(|| bundle_reply(&verdicts, call), Reply::Throw);
        }
        clusters(call, &causes)
    })
}

fn clusters(call: &AgentCall, causes: &Causes) -> Reply {
    let shares = |quote: &str| match causes {
        Causes::One => true,
        Causes::Shared(quotes) => quotes.contains(&quote),
        _ => false,
    };
    if let Causes::Fails(reply) = causes {
        return reply.clone();
    }
    let rows = listed(call);
    let (shared, own): (Vec<_>, Vec<_>) = rows.iter().partition(|f| shares(text(&f["quote"])));
    let mut clusters: Vec<Value> = own.iter().map(|f| cluster(&[f])).collect();
    if !shared.is_empty() {
        clusters.push(cluster(&shared));
    }
    Reply::Value(json!({ "clusters": clusters }))
}

fn cluster(members: &[&Value]) -> Value {
    let ids: Vec<&Value> = members.iter().map(|f| &f["id"]).collect();
    json!({ "ids": ids, "why": "they were made by one mistake" })
}

/// A verdict other than `confirmed`.
fn verdict(verdict: &str, found: &str) -> Value {
    json!({ "verdict": verdict, "found": found })
}

// --- Reading the result --------------------------------------------------------------------------

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn entries(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

fn count(value: &Value) -> usize {
    value.as_array().map_or(0, Vec::len)
}

/// `key` of each entry of `rows`.
fn each(rows: &Value, key: &str) -> Vec<Value> {
    entries(rows).iter().map(|row| row[key].clone()).collect()
}

/// The fingerprints of each proposal of `result`, in order.
fn proposed(result: &Value) -> Vec<Vec<String>> {
    let proposals = entries(&result["proposals"]);
    proposals
        .iter()
        .map(|p| strings(&p["fingerprints"]))
        .collect()
}

/// Files the proposals of `result` in a new plan repo, and returns the tasks in
/// the order of the proposals.
fn file(result: &Value) -> Result<Vec<Value>, Failure> {
    let repo = PlanRepo::with_decoy(&[PROJECT])?;
    let mut tasks = Vec::new();
    for proposal in entries(&result["proposals"]) {
        repo.run_ok(&Run::bare().shell(Shell::Bash), text(&proposal["command"]))?;
        tasks.push(repo.task(PROJECT, text(&proposal["slug"]))?);
    }
    let all = ["task", "list", "--status", "all", "--project", PROJECT];
    let all = repo.json(&[all.as_slice(), &["--format", "json"]].concat())?;
    check_eq!(entries(&all).len(), tasks.len(), "one task for each: {all}");
    Ok(tasks)
}

/// Is `want` a line of the evidence in `body`?
fn has_evidence(body: &Value, want: &str) -> bool {
    text(body).lines().any(|line| line == format!("    {want}"))
}

// --- The acceptance criteria ---------------------------------------------------------------------

#[test]
fn one_finder_per_unit_sees_only_its_own_rule_and_files() {
    run_real(|lib| {
        let own = [
            ("RULE-1", vec!["a/one.rs", "a/both.rs"]),
            ("RULE-2", vec!["a/two.rs", "a/both.rs"]),
            ("RULE-3", vec!["b/three.rs"]),
        ];
        let list: Vec<Value> = own
            .iter()
            .map(|(rule, files)| unit(rule, 9, files))
            .collect();
        let agent = fleet(
            json!({ "u1": [], "u2": [], "u3": [] }),
            json!({}),
            Causes::Own,
        );
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(r["outcome"], json!("no-proposals"), "{r}");
        check_eq!(agent.calls().len(), 3, "{:?}", agent.labels());
        let finders = agent.calls_with("find:");
        for (call, (rule, files)) in finders.iter().zip(&own) {
            for (other, theirs) in &own {
                check_eq!(
                    call.prompt.contains(other),
                    other == rule,
                    "{rule}: {other}"
                );
                for path in theirs {
                    let has = call.prompt.contains(path);
                    check_eq!(has, files.contains(path), "{rule}: {path}");
                }
            }
            for shared in [REVISION, SOURCE] {
                check!(call.prompt.contains(shared), "{rule}: {shared}");
            }
        }
        Ok(())
    });
}

#[test]
fn a_violation_is_proposed_only_when_it_is_confirmed() {
    run_real(|lib| {
        let found = json!({ "u1": [
            breach("RULE-1", "a/x.rs", "holds"), breach("RULE-1", "a/x.rs", "refuted"),
        ] });
        let verdicts = json!({ "u1-2": verdict("not-reproduced", "it is fine") });
        let agent = fleet(found, verdicts, Causes::Own);
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(r["outcome"], json!("proposals"), "{r}");
        check_eq!(proposed(&r), [["RULE-1:a/x.rs:holds"]], "{r}");
        check_eq!(
            json!([r["counts"]["notReproduced"], r["reported"], r["complete"]]),
            json!([1, [], true]),
            "the other is only counted: {r}"
        );
        Ok(())
    });
}

#[test]
fn a_defect_nobody_ran_is_reported_and_not_proposed() {
    run_real(|lib| {
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let could_not = json!({ "u1-1": verdict("could-not-run", "no compiler") });
        for (what, extra, verdicts, calls) in [
            ("not allowed", json!({ "worktreeId": null }), json!({}), 0),
            ("not possible", json!({}), could_not, 1),
        ] {
            let found = json!({ "u1": [misbehavior("RULE-1", "a/x.rs", "open")] });
            let agent = fleet(found, verdicts, Causes::Own);
            let r = sweep(lib, arguments(&list, extra), &agent)?;
            check_eq!(agent.calls_with("refute:").len(), calls, "{what}");
            check_eq!(r["proposals"], json!([]), "{what}");
            check_eq!(
                each(&r["reported"], "symbol"),
                [json!("open")],
                "{what}: {r}"
            );
            let found = &r["reported"][0]["found"];
            check!(!text(found).is_empty(), "{what}: it says why: {r}");
            check_eq!(
                json!([r["outcome"], r["complete"], r["counts"]["notChecked"]]),
                json!(["no-proposals", false, 1]),
                "{what}: {r}"
            );
        }
        Ok(())
    });
}

#[test]
fn one_cause_in_two_units_becomes_one_task() {
    run_real(|lib| {
        let found = json!({
            "u1": [breach("RULE-1", "a/x.rs", "first"), breach("RULE-1", "a/y.rs", "second")],
            "u2": [breach("RULE-1", "b/z.rs", "third")],
        });
        let agent = fleet(found, json!({}), Causes::One);
        let list = [
            unit("RULE-1", 9, &["a/x.rs", "a/y.rs"]),
            unit("RULE-1", 5, &["b/z.rs"]),
        ];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(count(&r["proposals"]), 1, "{r}");
        let task = file(&r)?.remove(0);
        check_eq!(
            json!([task["tags"], task["fingerprints"]]),
            json!([
                ["standards"],
                [
                    "RULE-1:a/x.rs:first",
                    "RULE-1:a/y.rs:second",
                    "RULE-1:b/z.rs:third"
                ]
            ]),
            "{task}"
        );
        let body = &task["body"];
        check!(
            has_evidence(body, &format!("Rule: {}#RULE-1", document("RULE-1")))
                && has_evidence(body, "RULE-1 says never."),
            "{body}"
        );
        for place in ["first", "second", "third"] {
            check!(
                has_evidence(body, &format!("code of {place}")),
                "{place}: {body}"
            );
        }
        Ok(())
    });
}

/// Places of one cause can break different sentences of the rule.
#[test]
fn a_task_has_every_sentence_of_the_rule_that_its_places_break() {
    run_real(|lib| {
        let place = |symbol: &str, sentence: &str| {
            let own = json!({ "rule_text": sentence });
            merge(&[breach("RULE-1", "a/x.rs", symbol), own])
        };
        let found = json!({ "u1": [
            place("first", "Never here."), place("second", "Nor there."),
            // Copied with another line break.
            place("third", "Never\nhere."),
        ] });
        let agent = fleet(found, json!({}), Causes::One);
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        let body = &file(&r)?.remove(0)["body"];
        for (sentence, times) in [("Never here.", 1), ("Nor there.", 1), ("Never", 0)] {
            let line = format!("    {sentence}");
            let count = text(body).lines().filter(|l| *l == line).count();
            check_eq!(count, times, "{sentence}: {body}");
        }
        Ok(())
    });
}

/// Breaches of two rules are no one cause either, whatever their kind.
#[test]
fn defects_of_two_rules_stay_apart_in_one_cluster() {
    run_real(|lib| {
        for claim in [misbehavior, breach] {
            let found = json!({
                "u1": [claim("RULE-1", "a/x.rs", "first")],
                "u2": [claim("RULE-2", "a/x.rs", "first")],
            });
            let agent = fleet(found, json!({}), Causes::One);
            let list = [
                unit("RULE-1", 9, &["a/x.rs"]),
                unit("RULE-2", 5, &["a/x.rs"]),
            ];
            let r = sweep(lib, arguments(&list, json!({})), &agent)?;
            check_eq!(
                proposed(&r),
                [["RULE-1:a/x.rs:first"], ["RULE-2:a/x.rs:first"]],
                "{r}"
            );
        }
        Ok(())
    });
}

#[test]
fn proposals_come_with_the_highest_score_first() {
    run_real(|lib| {
        let found = json!({
            "u1": [breach("RULE-1", "a/x.rs", "low")],
            "u2": [breach("RULE-2", "b/x.rs", "high")],
            "u3": [breach("RULE-3", "c/x.rs", "middle")],
            "u4": [breach("RULE-1", "d/x.rs", "high too")],
        });
        // One cause in the first and the last unit has the score of the last.
        let causes = Causes::Shared(vec!["code of low", "code of high too"]);
        let agent = fleet(found, json!({}), causes);
        let list = [
            unit("RULE-1", 5, &["a/x.rs"]),
            unit("RULE-2", 50, &["b/x.rs"]),
            unit("RULE-3", 20, &["c/x.rs"]),
            unit("RULE-1", 40, &["d/x.rs"]),
        ];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(each(&r["proposals"], "score"), [50, 40, 20], "{r}");
        check_eq!(
            each(&r["proposals"], "rule"),
            ["RULE-2", "RULE-1", "RULE-3"].map(|r| json!(format!("{}#{r}", document(r)))),
            "{r}"
        );
        Ok(())
    });
}

#[test]
fn one_fingerprint_gives_one_proposal() {
    run_real(|lib| {
        let quoted = |claim: Value, quote: &str| merge(&[claim, json!({ "quote": quote })]);
        let a = |quote| quoted(breach("RULE-1", "a/x.rs", "a"), quote);
        let b = |quote| quoted(breach("RULE-1", "a/x.rs", "b"), quote);
        let runs = |quote| quoted(misbehavior("RULE-1", "a/x.rs", "a"), quote);
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        for (what, found, causes, fingerprints) in [
            (
                "two violations",
                vec![a("1"), a("2")],
                Causes::Own,
                vec!["a"],
            ),
            ("two kinds", vec![a("1"), runs("2")], Causes::One, vec!["a"]),
            // Only the second group has something in common with each of the others.
            (
                "a chain",
                vec![a("1"), a("2"), b("3"), runs("4"), b("5")],
                Causes::Shared(vec!["2", "3"]),
                vec!["a", "b"],
            ),
        ] {
            let places = found.len();
            let agent = fleet(json!({ "u1": found }), json!({}), causes);
            let r = sweep(lib, arguments(&list, json!({})), &agent)?;
            let want: Vec<String> = fingerprints
                .iter()
                .map(|symbol| format!("RULE-1:a/x.rs:{symbol}"))
                .collect();
            check_eq!(proposed(&r), [want], "{what}: {r}");
            let proposal = &r["proposals"][0];
            check_eq!(
                count(&proposal["places"]),
                places,
                "{what}: each report is kept"
            );
            file(&r)?;
        }
        Ok(())
    });
}

#[test]
fn a_place_that_was_not_confirmed_is_not_in_the_command() {
    run_real(|lib| {
        let names = ["held", "refuted", "unchecked", "held too"];
        let found: Vec<Value> = names
            .iter()
            .map(|name| misbehavior("RULE-1", "a/x.rs", name))
            .collect();
        let verdicts = json!({
            "u1-2": verdict("not-reproduced", "it is fine"),
            "u1-3": verdict("could-not-run", "it hangs"),
        });
        let agent = fleet(json!({ "u1": found }), verdicts, Causes::One);
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(
            proposed(&r),
            [["RULE-1:a/x.rs:held", "RULE-1:a/x.rs:held too"]],
            "{r}"
        );
        let command = text(&r["proposals"][0]["command"]);
        check!(
            !command.contains("refuted") && !command.contains("unchecked"),
            "{command}"
        );
        check_eq!(each(&r["reported"], "symbol"), [json!("unchecked")], "{r}");
        Ok(())
    });
}

#[test]
fn the_reproduction_of_a_defect_is_in_the_task() {
    run_real(|lib| {
        let found = json!({ "u1": [misbehavior("RULE-1", "a/x.rs", "open")] });
        let verdicts = json!({ "u1-1": { "found": "it was loud indeed" } });
        let agent = fleet(found, verdicts, Causes::Own);
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        let task = file(&r)?.remove(0);
        for evidence in [
            "run open",
            "open is quiet",
            "open is loud",
            "it was loud indeed",
        ] {
            check!(
                has_evidence(&task["body"], evidence),
                "{evidence}: {}",
                task["body"]
            );
        }
        Ok(())
    });
}

/// The lists of fingerprints that `prompt` gives as known.
fn known(prompt: &str) -> Vec<String> {
    let lists = prompt
        .lines()
        .filter_map(|l| serde_json::from_str::<Vec<String>>(l).ok());
    lists.flatten().collect()
}

#[test]
fn a_known_deviation_is_neither_checked_nor_proposed() {
    run_real(|lib| {
        let names = ["dismissed", "came back", "is new"];
        let found: Vec<Value> = names
            .iter()
            .map(|name| breach("RULE-1", "a/x.rs", name))
            .collect();
        let key = |name: &str| format!("RULE-1:a/x.rs:{name}");
        let tasks = json!([
            { "slug": "no", "status": "wont-fix", "fingerprints": [key("dismissed")] },
            { "slug": "fixed", "status": "done", "fingerprints": [key("came back")] },
            { "slug": "elsewhere", "status": "open", "fingerprints": ["RULE-1:b/y.rs:other"] },
            { "slug": "plain", "status": "open" },
        ]);
        let agent = fleet(json!({ "u1": found, "u2": [] }), json!({}), Causes::One);
        let list = [
            unit("RULE-1", 9, &["a/x.rs"]),
            unit("RULE-1", 5, &["b/y.rs"]),
        ];
        let r = sweep(
            lib,
            arguments(&list, json!({ "knownDeviations": tasks })),
            &agent,
        )?;
        check_eq!(proposed(&r), [[key("came back"), key("is new")]], "{r}");
        check_eq!(
            json!([r["counts"]["known"], r["known"]]),
            json!([1, [{ "fingerprint": key("dismissed"), "tasks": ["task/no (wont-fix)"] }]]),
            "{r}"
        );
        for call in agent.calls_with("refute:") {
            check!(!call.prompt.contains("dismissed"), "{}", call.prompt);
        }
        let told: Vec<_> = agent
            .calls_with("find:")
            .iter()
            .map(|c| known(&c.prompt))
            .collect();
        check_eq!(
            told,
            [
                vec![key("dismissed")],
                vec!["RULE-1:b/y.rs:other".to_owned()]
            ],
            "a finder is told what is known in its own unit"
        );
        Ok(())
    });
}

// --- Arguments -----------------------------------------------------------------------------------

#[test]
fn a_sweep_refuses_bad_arguments_before_any_agent() {
    run_real(|lib| {
        let one = unit("RULE-1", 9, &["a/x.rs"]);
        let refused = |args: Value, names: &str, what: &str| -> Outcome {
            let agent = fleet(json!({ "u1": [] }), json!({}), Causes::Own);
            let error = match run_driver(lib, SWEEP_ENGINE, args, &agent)? {
                Ok(r) => return Err(Failure::Check(format!("{what} is accepted: {r}"))),
                Err(error) => error.message,
            };
            check!(error.starts_with("standards-sweep: "), "{what}: {error}");
            check!(error.contains(names), "{what}: {error}");
            check_eq!(agent.labels(), Vec::<String>::new(), "{what}: no agent ran");
            Ok(())
        };
        let with = |extra: Value| arguments(std::slice::from_ref(&one), extra);
        let units_of = |extra: Value| with(json!({ "units": merge(&[units(&[]), extra]) }));
        let unit_of =
            |extra: Value| with(json!({ "units": units(&[merge(&[one.clone(), extra])]) }));

        let many: Vec<String> = (0..101).map(|n| format!("a/{n}.rs")).collect();
        let print = "guidance units";
        for (args, names, what) in [
            (json!(null), print, "nothing"),
            (json!("sweep everything"), print, "text"),
            (with(json!({ "units": null })), print, "no units"),
            (with(json!({ "units": [one] })), print, "a bare list"),
            (
                units_of(json!({ "units": {} })),
                print,
                "units that are no list",
            ),
            (
                units_of(json!({ "revision": "0123abc" })),
                print,
                "a short commit id",
            ),
            (units_of(json!({ "revision": null })), print, "no commit id"),
            (units_of(json!({ "total": null })), print, "no total"),
            (
                units_of(json!({ "units": [null] })),
                print,
                "a unit that is nothing",
            ),
            (
                unit_of(json!({ "rule": {} })),
                print,
                "a unit without a rule",
            ),
            (
                unit_of(json!({ "document": { "kind": "practice" } })),
                print,
                "no document",
            ),
            (
                unit_of(json!({ "document": { "path": "a.md", "kind": "premise" } })),
                print,
                "a premise",
            ),
            (
                unit_of(json!({ "document": { "path": "a\ntouch pwned", "kind": "practice" } })),
                print,
                "a document whose name has a line break",
            ),
            (
                unit_of(json!({ "module": "" })),
                print,
                "a unit without a module",
            ),
            (
                unit_of(json!({ "score": "9" })),
                print,
                "a score that is text",
            ),
            (unit_of(json!({ "score": -1 })), print, "a score below 0"),
            (
                unit_of(json!({ "files": [] })),
                print,
                "a unit without files",
            ),
            (
                unit_of(json!({ "files": ["a/x.rs", 1] })),
                print,
                "a file that is no path",
            ),
            (
                unit_of(json!({ "files": ["a/x.rs", "a/x.rs"] })),
                print,
                "a file twice",
            ),
            (
                unit_of(json!({ "files": many })),
                "--max-lines",
                "too many files",
            ),
            (
                with(json!({ "knownDeviations": null })),
                "rdm task list",
                "no tasks",
            ),
            (
                with(json!({ "knownDeviations": [{}] })),
                "rdm task list",
                "a bad task",
            ),
            (
                with(json!({ "source": null })),
                "git rev-parse --show-toplevel",
                "no source",
            ),
            (
                with(json!({ "source": "demo" })),
                "git rev-parse --show-toplevel",
                "a relative one",
            ),
            (
                with(json!({ "worktreeId": "../x" })),
                "worktreeId",
                "a bad worktree",
            ),
            (
                with(json!({ "worktreeId": "" })),
                "worktreeId",
                "an empty worktree",
            ),
            (with(json!({ "rdmBin": 7 })), "rdmBin", "a bad binary"),
            (
                with(json!({ "project": "a b" })),
                "project",
                "a bad project",
            ),
            (
                with(json!({ "findEffort": "huge" })),
                "findEffort",
                "a bad effort",
            ),
            (
                with(json!({ "verifyEffort": "huge" })),
                "verifyEffort",
                "a bad effort",
            ),
            (
                with(json!({ "consolidateEffort": "huge" })),
                "consolidateEffort",
                "a bad effort",
            ),
        ] {
            refused(args, names, what)?;
        }

        let full: Vec<&str> = many[..100].iter().map(String::as_str).collect();
        let agent = fleet(json!({ "u1": [] }), json!({}), Causes::Own);
        sweep(
            lib,
            arguments(&[unit("RULE-1", 9, &full)], json!({})),
            &agent,
        )?;
        check_eq!(agent.calls().len(), 1, "a hundred files are read");
        Ok(())
    });
}

#[test]
fn a_sweep_takes_its_arguments_as_json_text() {
    run_real(|lib| {
        let args = arguments(&[unit("RULE-1", 9, &["a/x.rs"])], json!({}));
        let run = |args: Value| {
            let found = json!({ "u1": [breach("RULE-1", "a/x.rs", "open")] });
            sweep(lib, args, &fleet(found, json!({}), Causes::Own))
        };
        let result = run(args.clone())?;
        check_eq!(result["outcome"], json!("proposals"), "{result}");
        check_eq!(run(json!(args.to_string()))?, result, "the same sweep");
        Ok(())
    });
}

#[test]
fn a_sweep_without_units_starts_no_agent_and_says_why() {
    run_real(|lib| {
        let left = json!([{ "rule": { "id": "RULE-9", "title": "T" },
            "document": { "path": "docs/guidance/x.md" }, "reason": "no scope" }]);
        for (extra, names) in [
            (json!({ "left_out": left, "total": 0 }), "RULE-9"),
            (
                json!({ "fallback": true, "location": "docs/rules/*.md" }),
                "docs/rules/*.md",
            ),
        ] {
            let agent = fleet(json!({}), json!({}), Causes::Own);
            let extra = json!({ "units": merge(&[units(&[]), extra]) });
            let r = sweep(lib, arguments(&[], extra), &agent)?;
            check_eq!(agent.labels(), Vec::<String>::new(), "{names}");
            check_eq!(
                json!([
                    r["outcome"],
                    r["complete"],
                    r["proposals"],
                    r["counts"]["found"]
                ]),
                json!(["nothing-to-sweep", false, [], 0]),
                "{names}: {r}"
            );
            check!(text(&r["reason"]).contains(names), "{names}: {r}");
        }
        Ok(())
    });
}

/// A call without an effort does not name one, because a runtime may refuse an
/// empty one.
#[test]
fn a_sweep_asks_for_the_model_and_effort_of_each_call() {
    run_real(|lib| {
        let found = json!({ "u1": [
            breach("RULE-1", "a/x.rs", "read"), misbehavior("RULE-1", "a/x.rs", "run"),
        ] });
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let profiles = json!({
            "findModel": "finder", "findEffort": "low", "verifyModel": "refuter",
            "verifyEffort": "high", "consolidateModel": "joiner", "consolidateEffort": "medium",
        });
        for (extra, given) in [(profiles, true), (json!({}), false)] {
            let agent = fleet(found.clone(), json!({}), Causes::Own);
            sweep(lib, arguments(&list, extra), &agent)?;
            let phases = [
                ("find:", "Find", "finder", "low", 1),
                ("refute:", "Refute", "refuter", "high", 2),
                ("consolidate:", "Consolidate", "joiner", "medium", 1),
            ];
            for (prefix, phase, model, effort, count) in phases {
                let calls = agent.calls_with(prefix);
                check_eq!(calls.len(), count, "{prefix}");
                for call in calls {
                    check_eq!(call.opts["phase"], json!(phase), "{}", call.label);
                    let model = given.then(|| json!(model));
                    check_eq!(call.model(), model.as_ref(), "{prefix}");
                    let effort = given.then(|| json!(effort));
                    check_eq!(call.opts.get("effort"), effort.as_ref(), "{prefix}");
                }
            }
        }
        Ok(())
    });
}

// --- What was read, and what failed --------------------------------------------------------------

#[test]
fn a_sweep_says_which_units_were_not_read_whole() {
    run_real(|lib| {
        let not_read = json!([
            { "path": "b/y.rs", "why": "too long" }, { "path": "elsewhere.rs", "why": "never mind" },
        ]);
        let found = json!({
            "u1": [breach("RULE-1", "a/x.rs", "open")],
            "u2": { "findings": [], "not_read": not_read },
            "u3": { "findings": [], "not_read": [], "not_applicable": "It holds for new code." },
            "u4": "the finder crashed",
            // One that names a limit and finds something has looked.
            "u5": { "findings": [breach("RULE-5", "e/x.rs", "open")], "not_read": [],
                "not_applicable": "It holds for new code." },
            // Only files of the unit count.
            "u6": { "findings": [], "not_read": [{ "path": "a/x.rs", "why": "not mine" }] },
        });
        let list = [
            unit("RULE-1", 9, &["a/x.rs"]),
            unit("RULE-2", 8, &["b/x.rs", "b/y.rs"]),
            unit("RULE-3", 7, &["c/x.rs"]),
            unit("RULE-4", 6, &["d/x.rs"]),
            unit("RULE-5", 5, &["e/x.rs"]),
            unit("RULE-6", 4, &["f/x.rs"]),
        ];
        let agent = fleet(found, json!({}), Causes::Own);
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(
            each(&r["units"], "status"),
            [
                "read",
                "partial",
                "not-applicable",
                "failed",
                "read",
                "read"
            ],
            "{r}"
        );
        let rows = &r["units"];
        check_eq!(
            rows[1]["notRead"],
            json!([{ "path": "b/y.rs", "why": "too long" }]),
            "{r}"
        );
        check_eq!(rows[2]["limit"], json!("It holds for new code."), "{r}");
        check!(
            text(&rows[3]["error"]).contains("the finder crashed"),
            "{r}"
        );
        check_eq!(
            json!([
                r["complete"],
                r["total"],
                r["revision"],
                count(&r["proposals"])
            ]),
            json!([false, 40, REVISION, 2]),
            "{r}"
        );
        for part in ["u2", "u4", "b/y.rs", "the finder crashed"] {
            check!(text(&r["reason"]).contains(part), "{part}: {r}");
        }
        for part in ["2 proposals", "5 of 40", "u2", "u4"] {
            check!(text(&r["summary"]).contains(part), "{part}: {r}");
        }
        Ok(())
    });
}

/// A finder that gave no answer is asked once more, and one that crashed is not.
#[test]
fn a_sweep_asks_a_finder_once_more() {
    run_real(|lib| {
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let stopped =
            json!({ "findings": [], "not_read": [], "could_not_start": "no such commit" });
        for (first, twice, error) in [
            (Reply::Null, true, ""),
            (Reply::Value(stopped), true, "no such commit"),
            (
                Reply::Throw("no such commit".into()),
                false,
                "no such commit",
            ),
        ] {
            for recovers in [true, false] {
                let first = first.clone();
                let agent = Agent::scripted(move |call| {
                    if recovers && call.label.ends_with(":retry") {
                        return Reply::Value(json!({ "findings": [], "not_read": [] }));
                    }
                    first.clone()
                });
                let r = sweep(lib, arguments(&list, json!({})), &agent)?;
                check_eq!(agent.calls().len(), if twice { 2 } else { 1 }, "{r}");
                let read = recovers && twice;
                check_eq!(
                    json!([r["units"][0]["status"], r["outcome"], r["complete"]]),
                    if read {
                        json!(["read", "no-proposals", true])
                    } else {
                        json!(["failed", "failed", false])
                    },
                    "{r}"
                );
                check!(read || text(&r["reason"]).contains(error), "{r}");
            }
        }
        Ok(())
    });
}

#[test]
fn a_sweep_that_read_nothing_has_failed() {
    run_real(|lib| {
        let list = [
            unit("RULE-1", 9, &["a/x.rs"]),
            unit("RULE-2", 5, &["b/x.rs"]),
        ];
        let agent = fleet(
            json!({ "u1": "it crashed", "u2": null }),
            json!({}),
            Causes::Own,
        );
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(
            json!([r["outcome"], r["complete"], r["proposals"]]),
            json!(["failed", false, []]),
            "{r}"
        );
        for part in ["u1", "it crashed", "u2"] {
            check!(text(&r["reason"]).contains(part), "{part}: {r}");
        }
        Ok(())
    });
}

/// The unit whose refuter failed loses its claims, and no other unit does.
#[test]
fn a_sweep_reports_the_claims_of_a_refuter_that_failed_twice() {
    run_real(|lib| {
        let list = [
            unit("RULE-1", 9, &["a/x.rs"]),
            unit("RULE-2", 5, &["b/x.rs"]),
        ];
        let found = json!({
            "u1": [breach("RULE-1", "a/x.rs", "one"), breach("RULE-1", "a/x.rs", "two")],
            "u2": [breach("RULE-2", "b/x.rs", "three")],
        });
        let agent = fleet(found, json!({ "u1-2": "it crashed" }), Causes::Own);
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(agent.calls_with("refute:").len(), 3, "{:?}", agent.labels());
        check_eq!(proposed(&r), [["RULE-2:b/x.rs:three"]], "{r}");
        check_eq!(each(&r["reported"], "symbol"), ["one", "two"], "{r}");
        for finding in entries(&r["reported"]) {
            check!(text(&finding["found"]).contains("it crashed"), "{finding}");
        }
        check_eq!(
            json!([r["complete"], r["counts"]["notChecked"]]),
            json!([false, 2]),
            "{r}"
        );
        Ok(())
    });
}

/// The claims of a refuter that cannot read the commit keep the error it met.
#[test]
fn a_sweep_reports_why_a_refuter_could_not_start() {
    run_real(|lib| {
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        for (what, claim) in [
            ("one that reads", breach("RULE-1", "a/x.rs", "open")),
            ("one that runs", misbehavior("RULE-1", "a/x.rs", "open")),
        ] {
            let others = fleet(json!({ "u1": [claim] }), json!({}), Causes::Own);
            let agent = Agent::scripted(move |call| {
                if call.label.starts_with("refute:") {
                    let stopped = json!({ "verdicts": [], "could_not_start": "no such commit" });
                    return Reply::Value(stopped);
                }
                others.reply_for(call)
            });
            let r = sweep(lib, arguments(&list, json!({})), &agent)?;
            let asked = agent.calls_with("refute:");
            check_eq!(asked.len(), 2, "{what}: once more: {:?}", agent.labels());
            check_eq!(
                each(&r["reported"], "found"),
                ["no such commit"],
                "{what}: {r}"
            );
            check_eq!(
                json!([r["proposals"], r["complete"], r["counts"]["notChecked"]]),
                json!([[], false, 1]),
                "{what}: {r}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_sweep_keeps_every_place_apart_when_the_consolidator_fails() {
    run_real(|lib| {
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let partition = json!({ "clusters": [{ "ids": ["c0"], "why": "alone" }] });
        for (reply, calls) in [
            (Reply::Null, 2),
            (Reply::Throw("it crashed".into()), 2),
            (Reply::Value(partition), 1),
        ] {
            // The second and the third report the same place.
            let found = json!({ "u1": [
                breach("RULE-1", "a/x.rs", "one"), breach("RULE-1", "a/x.rs", "two"),
                breach("RULE-1", "a/x.rs", "two"),
            ] });
            let agent = fleet(found, json!({}), Causes::Fails(reply));
            let r = sweep(lib, arguments(&list, json!({})), &agent)?;
            check_eq!(agent.calls_with("consolidate:sweep").len(), calls, "{r}");
            check_eq!(
                proposed(&r),
                [["RULE-1:a/x.rs:one"], ["RULE-1:a/x.rs:two"]],
                "{r}"
            );
            check_eq!(
                r["consolidation"]["clustering"]["failedOpen"],
                json!(true),
                "{r}"
            );
            check!(text(&r["summary"]).contains("consolidator"), "{r}");
        }
        Ok(())
    });
}

// --- What is only reported -----------------------------------------------------------------------

#[test]
fn a_sweep_only_reports_what_it_cannot_file() {
    run_real(|lib| {
        let base = || breach("RULE-1", "a/x.rs", "open");
        let but = |extra: Value| merge(&[base(), extra]);
        let without = |key: &str| {
            let mut claim = base();
            if let Some(fields) = claim.as_object_mut() {
                fields.remove(key);
            }
            claim
        };
        let premise =
            json!({ "premise": { "document": "docs/guidance/trust.md", "anchor": "T-1" } });
        let ran = || misbehavior("RULE-1", "a/x.rs", "open");
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        for (what, claim, answer, checked, complete) in [
            (
                "a premise of the finder",
                but(premise.clone()),
                json!({}),
                false,
                true,
            ),
            ("a premise of the refuter", base(), premise, true, true),
            (
                "another file",
                but(json!({ "path": "b/x.rs" })),
                json!({}),
                false,
                false,
            ),
            ("no symbol", without("symbol"), json!({}), false, false),
            (
                "another rule",
                but(json!({ "rule_anchor": "RULE-2" })),
                json!({}),
                false,
                false,
            ),
            ("no rule", without("rule_anchor"), json!({}), false, false),
            ("no quote", without("quote"), json!({}), false, true),
            (
                "no text of the rule",
                without("rule_text"),
                json!({}),
                false,
                true,
            ),
            (
                "an observation",
                but(json!({ "kind": "observation" })),
                json!({}),
                false,
                true,
            ),
            (
                "a kind it has not",
                but(json!({ "kind": "structural" })),
                json!({}),
                false,
                true,
            ),
            (
                "a grep",
                ran(),
                verdict("not-behavioral", "it reads text"),
                true,
                true,
            ),
        ] {
            let agent = fleet(
                json!({ "u1": [claim] }),
                json!({ "u1-1": answer }),
                Causes::Own,
            );
            let r = sweep(lib, arguments(&list, json!({})), &agent)?;
            check_eq!(
                !agent.calls_with("refute:").is_empty(),
                checked,
                "{what}: {r}"
            );
            check_eq!(
                json!([r["outcome"], count(&r["reported"]), r["complete"]]),
                json!(["no-proposals", 1, complete]),
                "{what}: {r}"
            );
            check!(!text(&r["reported"][0]["why"]).is_empty(), "{what}: {r}");
        }

        // The anchor may be given with its document, and a path with the line.
        let spelled = but(
            json!({ "rule_anchor": format!("{}#RULE-1", document("RULE-1")),
            "path": "./a/x.rs:12" }),
        );
        let agent = fleet(json!({ "u1": [spelled] }), json!({}), Causes::Own);
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        check_eq!(proposed(&r), [["RULE-1:a/x.rs:open"]], "{r}");
        Ok(())
    });
}

// --- Order and names -----------------------------------------------------------------------------

/// Whichever agent answers first, one set of answers gives one list.
#[test]
fn a_sweep_orders_equal_scores_by_unit_and_finding() {
    run_real(|lib| {
        let list = [
            unit("RULE-1", 9, &["a/x.rs"]),
            unit("RULE-2", 9, &["b/x.rs"]),
        ];
        let run = |order: Vec<usize>| {
            let found = json!({
                "u1": [breach("RULE-1", "a/x.rs", "one"), breach("RULE-1", "a/x.rs", "two")],
                "u2": [breach("RULE-2", "b/x.rs", "three")],
            });
            let agent = fleet(found, json!({}), Causes::Own);
            sweep(
                lib,
                arguments(&list, json!({})),
                &agent.hold_then_release("find:", 2, order),
            )
        };
        let r = run(vec![0, 1])?;
        check_eq!(
            proposed(&r),
            [
                ["RULE-1:a/x.rs:one"],
                ["RULE-1:a/x.rs:two"],
                ["RULE-2:b/x.rs:three"]
            ],
            "{r}"
        );
        check_eq!(run(vec![1, 0])?, r, "the same");
        Ok(())
    });
}

#[test]
fn a_sweep_takes_no_slug_twice() {
    run_real(|lib| {
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let run = |symbols: [&str; 2], tasks: Value| {
            let found = symbols.map(|symbol| breach("RULE-1", "a/x.rs", symbol));
            let agent = fleet(json!({ "u1": found }), json!({}), Causes::Own);
            let args = arguments(&list, json!({ "knownDeviations": tasks }));
            Ok::<_, Failure>(each(&sweep(lib, args, &agent)?["proposals"], "slug"))
        };
        let both = ["Store::open", "Cache::open"];
        let first = run(both, json!([]))?;
        check!(
            first
                .iter()
                .all(|slug| text(slug).starts_with("rule-1-open-"))
                && first[0] != first[1],
            "one readable name, and two slugs: {first:?}"
        );
        // A finished task still has its name.
        let taken = json!([{ "slug": first[0], "status": "done",
            "fingerprints": ["RULE-1:a/x.rs:Store::open"] }]);
        let second = run(both, taken)?;
        check!(
            second[0] != first[0] && second[1] == first[1],
            "{first:?} {second:?}"
        );
        // The digits at the end of a slug, made from the fingerprint, are the
        // same for these two.
        let alike = run(["S983792::open", "S1412080::open"], json!([]))?;
        check_eq!(
            text(&alike[1]),
            format!("{}-2", text(&alike[0])),
            "the second gives way"
        );
        Ok(())
    });
}

#[test]
fn a_sweep_files_hostile_text_and_never_runs_it() {
    run_real(|lib| {
        let nasty = "-rf it's \"it\" `touch pwned` $(touch pwned) \\\n'; touch pwned; '\n```\nEOF";
        let path = "a/it's `touch pwned` $(touch pwned).rs";
        let hostile = json!({
            "rule_text": nasty, "quote": nasty, "symbol": nasty, "what_fails": nasty,
            "reproduction": { "command": nasty, "expected": nasty, "observed": nasty },
        });
        let claim = merge(&[misbehavior("RULE-1", path, "x"), hostile]);
        let verdicts = json!({ "u1-1": { "found": nasty } });
        let agent = fleet(json!({ "u1": [claim] }), verdicts, Causes::Own);
        let r = sweep(
            lib,
            arguments(&[unit("RULE-1", 9, &[path])], json!({})),
            &agent,
        )?;
        for shell in [Shell::Posix, Shell::Bash, Shell::BashStrict] {
            let repo = PlanRepo::with_decoy(&[PROJECT])?;
            let cwd = repo.tmpdir("nothing-is-written-here")?;
            let run = Run::bare().shell(shell).cwd(&cwd);
            repo.run_ok(&run, text(&r["proposals"][0]["command"]))?;
            let written = std::fs::read_dir(&cwd)?.count();
            check_eq!(written, 0, "{shell:?}: nothing in the text ran");
            let task = repo.task(PROJECT, text(&r["proposals"][0]["slug"]))?;
            check_eq!(
                task["fingerprints"],
                r["proposals"][0]["fingerprints"],
                "{task}"
            );
            let own = |line: &str| line.is_empty() || line.starts_with("    ");
            let body = text(&task["body"]);
            let first = nasty.lines().next().unwrap_or_default();
            let whole = body
                .lines()
                .filter(|l| *l == format!("    {first}"))
                .count();
            check_eq!(whole, 7, "{shell:?}: each text stands in it: {body}");
            for line in body.lines().filter(|line| line.contains("pwned")) {
                check!(own(line), "{shell:?}: inside the block: {line}");
            }
        }
        Ok(())
    });
}

// --- The commands that the agents are given ------------------------------------------------------

/// A plan repo, and a source repository whose files have changed since the
/// commit that is swept.
struct Swept {
    repo: PlanRepo,
    source: PathBuf,
    revision: String,
}

impl Swept {
    /// Commits `files` in the source repository `name`, and `later` after them.
    fn new(name: &str, files: &[(&str, &str)], later: &[(&str, &str)]) -> Result<Self, Failure> {
        let repo = PlanRepo::with_decoy(&[PROJECT])?;
        let source = repo.tmpdir(name)?;
        git(&source, &["init", "--quiet", "-b", "main", "."]);
        let revision = commit(&source, files)?;
        commit(&source, later)?;
        Ok(Self {
            repo,
            source,
            revision,
        })
    }

    /// [`arguments`] for a sweep of `list` at that commit.
    fn arguments(&self, list: &[Value]) -> Value {
        let units = merge(&[units(list), json!({ "revision": self.revision })]);
        arguments(list, json!({ "units": units, "source": self.source }))
    }
}

/// The rule and the premises are those that cover the files an agent has to
/// judge, read at the commit that is swept.
#[test]
fn the_agents_of_a_sweep_get_the_guidance_for_their_files_as_it_was() {
    run_real(|lib| {
        let (one, two) = (document("RULE-1"), document("RULE-2"));
        let covers = |kind: &str, module: &str, marker: &str| {
            doc(kind, "review", &format!("scope: [{module}/]\n"), marker)
        };
        let swept = Swept::new(
            "src",
            &[
                (&one, &covers("practice", "a", "ALDER")),
                ("docs/guidance/trust.md", &covers("premise", "a", "BIRCH")),
                (&two, &covers("practice", "b", "CEDAR")),
                ("a/x.rs", "// x\n"),
                ("b/x.rs", "// x\n"),
            ],
            &[(&one, &covers("practice", "a", "DOGWOOD"))],
        )?;
        let found = json!({
            "u1": [breach("RULE-1", "a/x.rs", "read"), misbehavior("RULE-1", "a/x.rs", "run")],
            "u2": [breach("RULE-2", "b/x.rs", "other")],
        });
        let agent = fleet(found, json!({}), Causes::Own);
        let list = [
            unit("RULE-1", 9, &["a/x.rs"]),
            unit("RULE-2", 5, &["b/x.rs"]),
        ];
        sweep(lib, swept.arguments(&list), &agent)?;
        let (finders, refuters) = (agent.calls_with("find:"), agent.calls_with("refute:"));
        check_eq!(
            (finders.len(), refuters.len()),
            (2, 3),
            "{:?}",
            agent.labels()
        );
        for call in finders.iter().chain(&refuters) {
            let want = if call.label.ends_with(":u2") {
                BTreeSet::from(["CEDAR"])
            } else {
                BTreeSet::from(["ALDER", "BIRCH"])
            };
            let printed = handed(&swept.repo, &call.prompt)?;
            check_eq!(markers(&printed), want, "{}: {printed}", call.label);
        }
        Ok(())
    });
}

/// The commands of `prompt` that run `git <verb>`. Each stands on a line of its
/// own. The ones with a `<...>` for the agent to replace come second.
fn git_commands(prompt: &str, verb: &str) -> (Vec<String>, Vec<String>) {
    prompt
        .lines()
        .filter(|line| line.starts_with("  git -C ") && line.contains(&format!(" {verb} ")))
        .map(|line| line.trim().to_owned())
        .partition(|command| !command.contains("path>"))
}

/// What stands for `text` inside the single quotes of a command.
fn in_quotes(text: &str) -> String {
    text.replace('\'', r"'\''")
}

#[test]
fn a_file_name_adds_no_command_to_those_that_read_the_file() {
    run_real(|lib| {
        let hostile = "it's = $(touch pwned) `touch pwned`";
        let paths = [
            "a/a'$(touch pwned)'.rs",
            "a/b\"`touch pwned`\".rs",
            "a/c; touch pwned; .rs",
            "a/d.rs",
        ];
        let other = "b/other'$(touch pwned)'.rs";
        let content = |path: &str| format!("{hostile} in {path}\n");
        let rule = document("RULE-1");
        let all: Vec<&str> = paths.into_iter().chain([other, rule.as_str()]).collect();
        let first: Vec<(&str, String)> = all.iter().map(|path| (*path, content(path))).collect();
        let first: Vec<(&str, &str)> = first.iter().map(|(p, c)| (*p, c.as_str())).collect();
        let later: Vec<(&str, &str)> = all.iter().map(|path| (*path, "later\n")).collect();
        let swept = Swept::new("the 'demo' $(touch pwned)", &first, &later)?;

        let found = json!({ "u1": [
            breach("RULE-1", paths[0], "read"), breach("RULE-1", paths[1], "read too"),
            misbehavior("RULE-1", paths[0], "run"), misbehavior("RULE-1", paths[2], "run too"),
        ] });
        let agent = fleet(found, json!({}), Causes::Own);
        sweep(lib, swept.arguments(&[unit("RULE-1", 9, &paths)]), &agent)?;
        let refuters = agent.calls_with("refute:");
        check_eq!(refuters.len(), 3, "{:?}", agent.labels());

        let empty = swept.repo.tmpdir("nothing-is-written-here")?;
        let print = |shell: Shell, command: &str| {
            let run = Run::bare().shell(shell).cwd(&empty);
            swept.repo.run_ok(&run, command)
        };
        for call in agent.calls_with("find:").iter().chain(&refuters) {
            let mut given: BTreeSet<String> = match listed(call) {
                rows if rows.is_empty() => paths.map(str::to_owned).into(),
                rows => rows.iter().map(|f| text(&f["path"]).to_owned()).collect(),
            };
            given.insert(rule.clone());
            let want: BTreeSet<String> = given.iter().map(|path| content(path)).collect();
            for shell in [Shell::Posix, Shell::Bash] {
                let name = format!("{} in {shell:?}", call.label);
                let (first, _) = git_commands(&call.prompt, "cat-file");
                check_eq!(first.len(), 1, "{name}: it looks for the commit first");
                print(shell, &first[0])?;
                let (ready, mut open) = git_commands(&call.prompt, "show");
                let printed = ready.iter().map(|command| print(shell, command));
                let printed: BTreeSet<String> = printed.collect::<Result<_, _>>()?;
                check_eq!(printed, want, "{name}: the files it was given, as swept");

                // For another file, and for a search, the agent fills one in.
                open.extend(git_commands(&call.prompt, "grep").1);
                check_eq!(open.len(), 2, "{name}: {open:?}");
                for command in open {
                    let command = command
                        .replace("<other path>", &in_quotes(other))
                        .replace("<pattern>", &in_quotes(hostile));
                    let printed = print(shell, &command)?;
                    check!(
                        printed.ends_with(&content(other)),
                        "{name}: {command}: {printed}"
                    );
                }
                let written = std::fs::read_dir(&empty)?.count();
                check_eq!(written, 0, "{name}: nothing else ran");
            }
        }
        Ok(())
    });
}

/// A line break in a name would put the rest of it on a line of the prompt that
/// reads like a command.
#[test]
fn a_file_whose_name_has_a_line_break_is_not_given_to_an_agent() {
    run_real(|lib| {
        let broken = "a/x\n  touch pwned\n.rs";
        let found = json!({ "u1": [breach("RULE-1", "a/x.rs", "open")], "u2": [] });
        let agent = fleet(found, json!({}), Causes::Own);
        let list = [
            unit("RULE-1", 9, &["a/x.rs", broken]),
            unit("RULE-2", 5, &[broken]),
        ];
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        for call in agent.calls() {
            check!(!call.prompt.contains("pwned"), "{}", call.prompt);
        }
        check_eq!(agent.calls_with("find:").len(), 1, "{:?}", agent.labels());
        check_eq!(proposed(&r), [["RULE-1:a/x.rs:open"]], "{r}");
        check_eq!(each(&r["units"], "status"), ["partial", "failed"], "{r}");
        check_eq!(
            json!([r["units"][0]["files"], r["units"][0]["notRead"][0]["path"]]),
            json!([2, broken]),
            "{r}"
        );
        check_eq!(r["complete"], json!(false), "{r}");
        Ok(())
    });
}

// --- The throwaway worktree ----------------------------------------------------------------------

#[test]
fn a_sweep_hands_its_worktree_to_the_refuter_that_runs_things() {
    run_real(|lib| {
        let found = json!({ "u1": [
            breach("RULE-1", "a/x.rs", "read"), misbehavior("RULE-1", "a/x.rs", "run"),
        ] });
        let list = [unit("RULE-1", 9, &["a/x.rs"])];
        let agent = fleet(found, json!({}), Causes::Own);
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        let prepare =
            format!("worktree throwaway 'sweep-1' --head '{REVISION}' --source '{SOURCE}'");
        for call in agent.calls() {
            let runs = call.label.starts_with("refute:") && call.prompt.contains("run run");
            check_eq!(call.prompt.contains(&prepare), runs, "{}", call.label);
        }
        let remove = format!("worktree throwaway-remove 'sweep-1' --source '{SOURCE}'");
        check!(text(&r["worktreeCleanupScript"]).contains(&remove), "{r}");

        // Whatever the outcome, and only when there may be one.
        let failed = fleet(json!({}), json!({}), Causes::Own);
        let r = sweep(lib, arguments(&list, json!({})), &failed)?;
        check!(text(&r["worktreeCleanupScript"]).contains(&remove), "{r}");
        let r = sweep(lib, arguments(&[], json!({})), &failed)?;
        check!(text(&r["worktreeCleanupScript"]).contains(&remove), "{r}");
        let r = sweep(
            lib,
            arguments(&list, json!({ "worktreeId": null })),
            &failed,
        )?;
        check!(r.get("worktreeCleanupScript").is_none(), "{r}");
        Ok(())
    });
}

// --- A cause in more places than one body holds --------------------------------------------------

/// [`breach`] of `RULE-1` whose quote is `name` and dots, `size` characters.
fn long(path: &str, symbol: &str, name: &str, size: usize) -> Value {
    let quote = format!("{name}{}", ".".repeat(size - name.len()));
    merge(&[breach("RULE-1", path, symbol), json!({ "quote": quote })])
}

#[test]
fn a_long_group_is_split_and_loses_no_evidence() {
    run_real(|lib| {
        // `<1>` and `<6>` are one place, and `<3>`, which is too long for any
        // body, stands between them.
        let claims: Vec<Value> = [
            ("a/x.rs", "s0", "<0>", 3000),
            ("a/x.rs", "s1", "<1>", 3000),
            ("a/x.rs", "s2", "<2>", 3000),
            ("a/x.rs", "s3", "<3>", LIMIT + 5000),
            ("a/x.rs", "s4", "<4>", 3000),
            ("a/x.rs", "s5", "<5>", 3000),
            ("a/x.rs", "s1", "<6>", 3000),
            ("b/x.rs", "s7", "<7>", 9000),
            ("b/x.rs", "s8", "<8>", 9000),
        ]
        .map(|(path, symbol, name, size)| long(path, symbol, name, size))
        .to_vec();
        let found = json!({ "u1": claims[..7], "u2": claims[7..],
            "u3": [breach("RULE-2", "c/x.rs", "between")] });
        let list = [
            unit("RULE-1", 50, &["a/x.rs"]),
            unit("RULE-1", 10, &["b/x.rs"]),
            unit("RULE-2", 30, &["c/x.rs"]),
        ];
        let agent = fleet(found, json!({}), Causes::One);
        let r = sweep(lib, arguments(&list, json!({})), &agent)?;
        let proposals = entries(&r["proposals"]);
        let (last, parts) = proposals
            .split_last()
            .ok_or_else(|| Failure::Check(format!("no proposals: {r}")))?;
        check_eq!(
            json!([last["score"], last["part"], last["parts"]]),
            json!([30, 1, 1]),
            "{last}"
        );
        check!(parts.len() > 2, "{r}");
        for (i, part) in parts.iter().enumerate() {
            check_eq!(
                json!([part["score"], part["part"], part["parts"]]),
                json!([50, i + 1, parts.len()]),
                "{part}"
            );
        }
        for key in ["slug", "title"] {
            let distinct: BTreeSet<String> = parts.iter().map(|p| p[key].to_string()).collect();
            check_eq!(
                distinct.len(),
                parts.len(),
                "each {key} is its own: {distinct:?}"
            );
        }

        let tasks = file(&r)?;
        let bodies: Vec<&str> = tasks[..parts.len()]
            .iter()
            .map(|t| text(&t["body"]))
            .collect();
        let mut home = Vec::new();
        for claim in &claims {
            let quote = format!("    {}", text(&claim["quote"]));
            let holds = |body: &&str| body.lines().any(|line| line == quote);
            let own: Vec<usize> = (0..bodies.len()).filter(|i| holds(&bodies[*i])).collect();
            check_eq!(own.len(), 1, "{}: it stands whole in one body", &quote[..7]);
            home.push(own[0]);
        }
        check_eq!(home[1], home[6], "what has one fingerprint is not divided");
        check_eq!(
            home.iter().filter(|h| **h == home[3]).count(),
            1,
            "the long one is alone"
        );
        for (i, body) in bodies.iter().enumerate() {
            check_eq!(
                body.len() > LIMIT + 2000,
                i == home[3],
                "{i}: {}",
                body.len()
            );
            for (j, other) in parts.iter().enumerate() {
                let named = body.contains(&format!("task/{}", text(&other["slug"])));
                check_eq!(named, i != j, "{i} names the other parts, not {j}");
            }
            let mut want = Vec::new();
            for (claim, _) in claims.iter().zip(&home).filter(|(_, h)| **h == i) {
                let key = format!("RULE-1:{}:{}", text(&claim["path"]), text(&claim["symbol"]));
                if !want.contains(&key) {
                    want.push(key);
                }
            }
            check_eq!(
                strings(&tasks[i]["fingerprints"]),
                want,
                "{i}: those of its places"
            );
        }
        Ok(())
    });
}

#[test]
fn a_group_of_exactly_the_limit_is_not_split() {
    run_real(|lib| {
        let list = [unit("RULE-1", 50, &["a/x.rs"])];
        let run = |size: usize| {
            let found = json!({ "u1": [
                long("a/x.rs", "s0", "<0>", 9000), long("a/x.rs", "s1", "<1>", size),
            ] });
            sweep(
                lib,
                arguments(&list, json!({})),
                &fleet(found, json!({}), Causes::One),
            )
        };
        let r = run(9000)?;
        // The places are the rest of the body from the first one on.
        let command = text(&r["proposals"][0]["command"]);
        let places = command
            .find("    Path: ")
            .zip(command.rfind("' --no-edit"))
            .map(|(from, to)| to - from)
            .ok_or_else(|| Failure::Check(format!("no places: {command}")))?;
        let full = 9000 + LIMIT - places;
        check_eq!(count(&run(full)?["proposals"]), 1, "the limit");
        check_eq!(count(&run(full + 1)?["proposals"]), 2, "one more");
        Ok(())
    });
}
