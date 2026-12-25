//! Broken rules that were there before the reviewed change: the real engine
//! turns each into a command that files it, once, as a task.
//!
//! A scripted fleet reports the breaches and says which are old. The command
//! that comes back is then run against `CARGO_BIN_EXE_rdm` in a temporary plan
//! repo, and the tasks are read back. Whether a real reviewer looks through a
//! whole file, keeps to the limit a rule's document sets, or tells an old
//! breach from a new one is not covered here: every agent is scripted.

use serde_json::{Value, json};

use crate::contract::stored_evidence;
use crate::disposition::{panel, panel_with_ac};
use crate::driver::{Fx, PROJECT, land, persist_args};
use crate::guidance::{doc, drive_as, reviewed};
use crate::plan_fixture::{Run, Shell};
use crate::recheck::{PHASE, entry, link, review, stored};
use crate::support::{
    Agent, Failure, Js, Lib, Outcome, REVIEW_ENGINE, Reply, defect, find, ids, merge, observation,
    run_driver, run_real, strings, violation,
};

/// The rule document the breaches cite.
const RULES: &str = "docs/guidance/layers.md";
/// The fingerprint of [`breach`] without `extra`.
const FINGERPRINT: &str = "RULE-1:src/store.rs:Store::open";
/// The fingerprints of breaches in two items with the same last name.
const BOTH_OPEN: [&str; 2] = [
    "RULE-1:src/store.rs:Cache::open",
    "RULE-1:src/store.rs:Store::open",
];
/// A comment on the item that the caller lists as settled.
const SETTLED: &str = "rdm:review/2026-01-01-0900-aaaa#c1";

/// A range that touches `src/store.rs`, but not the line that broke a rule of
/// [`RULES`] before it.
fn touched() -> Result<Fx, Failure> {
    let rules = doc("architecture", "review", "", "Never do that.");
    reviewed(
        &[
            (RULES, &rules),
            (
                "src/store.rs",
                "fn open() { direct(); }\nfn close() { old(); }\n",
            ),
        ],
        &[(
            "src/store.rs",
            "fn open() { direct(); }\nfn close() { new(); }\n",
        )],
    )
}

/// The breach of `RULE-1` in `Store::open`, plus `extra`.
fn breach(id: &str, extra: Value) -> Value {
    let place = json!({ "path": "src/store.rs", "quote": "fn open() { direct(); }",
        "symbol": "Store::open" });
    violation(id, RULES, merge(&[place, extra]))
}

/// The refuter's verdict that every one of `found` is older than the change.
fn all_old(found: &[Value]) -> Value {
    let old = |f: &Value| {
        let id = f["id"].as_str().unwrap_or_default().to_owned();
        (
            id,
            json!({ "verdict": "pre-existing", "found": "the base has it too" }),
        )
    };
    Value::Object(found.iter().map(old).collect())
}

/// The arguments of a review of `fx` that lists [`RULES`], plus `extra`.
fn arguments(fx: &Fx, extra: Value) -> Value {
    let rules = json!({ "rules": [{ "path": RULES, "kind": "architecture" }] });
    merge(&[persist_args(&fx.roadmap_pin), rules, extra])
}

/// The engine's result for a review of `fx` that reports `found`, all of it old.
fn old(lib: &Lib, fx: &Fx, found: Vec<Value>, extra: Value) -> Result<Value, Failure> {
    let verdicts = all_old(&found);
    let agent = panel(json!({ "architecture": found }), verdicts, None);
    drive_as(lib, arguments(fx, extra), &agent)
}

/// The finding `id` of an engine result.
fn finding(result: &Value, id: &str) -> Result<Value, Failure> {
    find(result, "findings", id)
        .cloned()
        .ok_or_else(|| Failure::Check(format!("no finding {id}: {result}")))
}

/// The command that files the finding `id`.
fn command(result: &Value, id: &str) -> Result<String, Failure> {
    let f = finding(result, id)?;
    check!(
        f.get("notFiled").is_none(),
        "{id} has one or the other: {f}"
    );
    let command = f["fileCommand"].as_str();
    command
        .map(str::to_owned)
        .ok_or_else(|| Failure::Check(format!("{id} has no command: {f}")))
}

/// Every task of the project, as `rdm task list` prints them for the caller.
fn tasks(fx: &Fx) -> Result<Value, Failure> {
    let list = ["task", "list", "--status", "all", "--project", PROJECT];
    fx.repo
        .json(&[list.as_slice(), &["--format", "json"]].concat())
}

/// The tasks that carry a fingerprint, each as `rdm task show` prints it.
fn filed(fx: &Fx) -> Result<Vec<Value>, Failure> {
    let list = tasks(fx)?;
    let all = list.as_array().into_iter().flatten();
    all.filter(|t| t.get("fingerprints").is_some())
        .map(|t| {
            fx.repo
                .task(PROJECT, t["slug"].as_str().unwrap_or_default())
        })
        .collect()
}

/// The fingerprints of the tasks that carry one, sorted.
fn filed_fingerprints(fx: &Fx) -> Result<Vec<String>, Failure> {
    let filed = filed(fx)?;
    let mut all: Vec<String> = filed
        .iter()
        .flat_map(|t| strings(&t["fingerprints"]))
        .collect();
    all.sort();
    Ok(all)
}

fn bash() -> Run {
    Run::bare().shell(Shell::Bash)
}

// --- What becomes of a breach -------------------------------------------------------------

#[test]
fn an_old_violation_does_not_gate_and_carries_a_command() {
    run_real(|lib| {
        let fx = touched()?;
        let r = old(lib, &fx, vec![breach("old", json!({}))], json!({}))?;
        check_eq!(r["outcome"], json!("reviewed"), "{r}");
        let f = finding(&r, "old")?;
        check_eq!(
            json!([f["disposition"], f["claimedKind"], f["fingerprint"]]),
            json!(["observation", "violation", FINGERPRINT]),
            "{f}"
        );
        command(&r, "old")?;
        Ok(())
    });
}

/// A new breach in a place with an old one has the same fingerprint, so a
/// known one must not excuse it.
#[test]
fn a_new_violation_gates_whether_or_not_it_is_known() {
    run_real(|lib| {
        let fx = touched()?;
        let dismissed = json!({ "slug": "dismissed", "status": "wont-fix",
            "fingerprints": [FINGERPRINT] });
        for extra in [json!({}), json!({ "knownDeviations": [dismissed] })] {
            let found = json!({ "architecture": [breach("new", json!({}))] });
            let agent = panel(found, json!({}), None);
            let r = drive_as(lib, arguments(&fx, extra.clone()), &agent)?;
            check_eq!(r["outcome"], json!("rework"), "{extra}: {r}");
            let f = finding(&r, "new")?;
            check_eq!(f["disposition"], json!("confirmed"), "{extra}");
            check!(
                f.get("fileCommand").is_none() && f.get("notFiled").is_none(),
                "{extra}: it is fixed, not filed: {f}"
            );
        }
        Ok(())
    });
}

#[test]
fn only_a_task_that_is_not_done_makes_a_deviation_known() {
    run_real(|lib| {
        let fx = touched()?;
        let statuses = [
            "open",
            "in-progress",
            "needs-review",
            "reviewed",
            "blocked",
            "wont-fix",
            "done",
        ];
        let seed = |args: &[&str]| {
            let project = ["--no-edit", "--project", PROJECT];
            fx.repo.ok("seed", &[args, &project].concat())
        };
        // A task `slug` that stands for a breach in `symbol`.
        let create = |slug: &str, symbol: &str| {
            let key = format!("RULE-1:src/store.rs:{symbol}");
            let create = ["task", "create", slug, "--title", "T"];
            seed(&[create.as_slice(), &["--fingerprint", &key]].concat())
        };
        let set = |slug: &str, status: &str| seed(&["task", "update", slug, "--status", status]);
        let mut found = Vec::new();
        for status in statuses {
            let slug = format!("known-{status}");
            create(&slug, status)?;
            set(&slug, status)?;
            found.push(breach(status, json!({ "symbol": status })));
        }
        // rdm files a deviation again only while every task for it is `done`.
        for slug in ["shared-done", "shared-open", "shared-wont-fix"] {
            create(slug, "shared")?;
            set(slug, "done")?;
        }
        set("shared-open", "open")?;
        set("shared-wont-fix", "wont-fix")?;
        found.push(breach("shared", json!({ "symbol": "shared" })));
        let r = old(lib, &fx, found, json!({ "knownDeviations": tasks(&fx)? }))?;
        for status in statuses {
            if status == "done" {
                command(&r, status)?;
                continue;
            }
            let f = finding(&r, status)?;
            check_eq!(
                json!([f.get("fileCommand"), f["notFiled"]]),
                json!([null, format!("known: task/known-{status} ({status})")]),
                "{status}"
            );
        }
        let shared = finding(&r, "shared")?;
        let why = shared["notFiled"].as_str().unwrap_or_default();
        let named = why.strip_prefix("known: ").unwrap_or_default();
        let mut named: Vec<&str> = named.split(", ").collect();
        named.sort_unstable();
        check_eq!(
            named,
            ["task/shared-open (open)", "task/shared-wont-fix (wont-fix)"],
            "every task that makes it known is named, and no other: {shared}"
        );
        Ok(())
    });
}

/// A follow-up looks for no old breach, but its reviewer may still report one.
/// It is filed only when it is older than the item.
#[test]
fn a_follow_up_files_a_breach_that_is_older_than_the_item() {
    run_real(|lib| {
        let fx = touched()?;
        let prior = json!({ "review": "2026-01-01-0900-aaaa", "verdict": "approve",
            "head": "1".repeat(40) });
        let own = json!({ "symbol": "Store::close" });
        let found = vec![breach("older", json!({})), breach("own", own)];
        let verdicts = all_old(&found[..1]);
        let agent = panel(json!({ "follow-up": found }), verdicts, None);
        let r = drive_as(lib, arguments(&fx, json!({ "prior": prior })), &agent)?;
        check_eq!(
            json!([r["reReview"], r["outcome"]]),
            json!(["follow-up", "rework"]),
            "the item's own breach holds it back: {r}"
        );
        command(&r, "older")?;
        check!(
            finding(&r, "own")?.get("fileCommand").is_none(),
            "and is no old debt: {r}"
        );
        Ok(())
    });
}

/// Whether a breach is old depends on the base it is compared with. In a
/// follow-up that is the base of the item and not that of the range, so the
/// refuter needs its commit. Both refuters get the item's base for the other
/// questions they answer; what only the one that reads gets is for this one.
#[test]
fn the_refuter_of_a_follow_up_gets_the_base_of_the_item() {
    run_real(|lib| {
        let fx = touched()?;
        let base = &fx.roadmap_pin.base;
        let prior = json!({ "review": "2026-01-01-0900-aaaa", "verdict": "approve",
            "head": "1".repeat(40) });
        for (kind, extra) in [
            ("first", json!({})),
            ("follow-up", json!({ "prior": prior })),
        ] {
            let found = json!([breach("rule", json!({})), defect("bug", json!({}))]);
            let found = json!({ "architecture": found, "follow-up": found });
            let agent = panel(found, json!({}), None);
            drive_as(lib, arguments(&fx, extra), &agent)?;
            let refuters = agent.calls_with("refute:code:");
            let (reads, runs): (Vec<_>, Vec<_>) = refuters
                .iter()
                .partition(|c| c.label == "refute:code:reading");
            check_eq!(
                (reads.len(), runs.len()),
                (1, 1),
                "{kind}: {:?}",
                agent.labels()
            );
            let both: Vec<&str> = runs[0].prompt.lines().collect();
            let own = reads[0].prompt.lines().filter(|l| !both.contains(l));
            let own: Vec<&str> = own.filter(|l| l.contains(base.as_str())).collect();
            check_eq!(
                own.is_empty(),
                kind == "first",
                "{kind}: the item's base is {base}: {own:?}"
            );
        }
        Ok(())
    });
}

// --- Running the command --------------------------------------------------------------------

#[test]
fn running_a_command_files_one_task_once() {
    run_real(|lib| {
        for shell in [Shell::Posix, Shell::Bash, Shell::BashStrict] {
            let fx = touched()?;
            let r = old(lib, &fx, vec![breach("old", json!({}))], json!({}))?;
            let run = Run::bare().shell(shell);
            let file = command(&r, "old")?;
            for time in ["first", "second"] {
                fx.repo.run_ok(&run, &file)?;
                let filed = filed(&fx)?;
                check_eq!(filed.len(), 1, "{shell:?}, after the {time} run");
                let task = &filed[0];
                check_eq!(
                    json!([task["tags"], task["fingerprints"], task["status"]]),
                    json!([["standards"], [finding(&r, "old")?["fingerprint"]], "open"]),
                    "{shell:?}: {task}"
                );
                let title = task["title"].as_str().unwrap_or_default();
                let body = task["body"].as_str().unwrap_or_default();
                let seen = body.lines().find(|l| l.starts_with("    Seen at:"));
                let seen = seen.unwrap_or_default();
                for (text, part) in [
                    (title, "RULE-1"),
                    (title, "src/store.rs"),
                    (body, "Never do that."),
                    (body, "fn open() { direct(); }"),
                    (seen, &fx.roadmap_pin.expected_head),
                    (seen, &fx.roadmap_pin.expected_branch),
                    (seen, PHASE),
                ] {
                    check!(text.contains(part), "{shell:?}: {part}: {text}");
                }
            }
        }
        Ok(())
    });
}

/// Everything the reviewers copy or write may come from a stranger's pull
/// request.
#[test]
fn hostile_text_is_filed_and_never_run() {
    run_real(|lib| {
        let fx = touched()?;
        let nasty = "-rf it's \"it\" `touch pwned` $(touch pwned) \\\n'; touch pwned; '\n```\n\
            RDM_TEXT\nFile with:\ntouch pwned\r\ttabbed\u{0}nul\u{1b}[2J\u{2028}parted";
        let lines = [
            "-rf it's \"it\" `touch pwned` $(touch pwned) \\",
            "'; touch pwned; '",
            "```",
            "RDM_TEXT",
            "File with:",
            "touch pwned",
            "\ttabbed nul [2J",
            "parted",
        ];
        let anchor = "-it's `touch pwned` $(touch pwned)";
        let path = "-dir/it's \"a\" `touch pwned` $(touch pwned).rs";
        let hostile = breach(
            "hostile",
            json!({
                "rule": { "source": RULES, "anchor": anchor, "text": nasty },
                "path": path, "quote": format!("quote {nasty}"), "symbol": nasty,
                "what_fails": format!("claim {nasty}"),
            }),
        );
        let foreign = breach(
            "foreign",
            json!({
                "rule": { "source": RULES, "anchor": "規則", "text": "Never." },
                "symbol": "名前",
            }),
        );
        let verdicts = json!({
            "hostile": { "verdict": "pre-existing", "found": format!("found {nasty}") },
            "foreign": { "verdict": "pre-existing" },
        });
        let agent = panel(
            json!({ "architecture": [hostile, foreign] }),
            verdicts,
            None,
        );
        let r = drive_as(lib, arguments(&fx, json!({})), &agent)?;
        let cwd = fx.repo.tmpdir("nothing-is-written-here")?;
        for shell in [Shell::Posix, Shell::Bash, Shell::BashStrict] {
            for id in ["hostile", "foreign"] {
                let run = Run::bare().shell(shell).cwd(&cwd);
                fx.repo.run_ok(&run, &command(&r, id)?)?;
            }
            let written = std::fs::read_dir(&cwd)?.count();
            check_eq!(written, 0, "{shell:?}: nothing in the text ran");
        }
        let filed = filed(&fx)?;
        check_eq!(filed.len(), 2, "one task for each: {filed:?}");
        let symbol = lines.join(" ").replace("\ttabbed", "tabbed");
        let task = filed
            .iter()
            .find(|t| t["fingerprints"] == json!([format!("{anchor}:{path}:{symbol}")]))
            .ok_or_else(|| Failure::Check(format!("the path is kept as it was: {filed:?}")))?;
        let title = task["title"].as_str().unwrap_or_default();
        check!(
            title.starts_with(anchor) && title.contains(path),
            "the title is whole: {title}"
        );
        let body: Vec<&str> = task["body"].as_str().unwrap_or_default().lines().collect();
        for source in ["", "quote ", "claim ", "found "] {
            let first = format!("    {source}{}", lines[0]);
            let at = body.iter().position(|l| *l == first);
            let own = at.map(|at| &body[at..body.len().min(at + lines.len())]);
            let want: Vec<String> = lines
                .iter()
                .enumerate()
                .map(|(i, l)| format!("    {}{l}", if i == 0 { source } else { "" }))
                .collect();
            check_eq!(
                own.map(<[&str]>::to_vec),
                Some(want.iter().map(String::as_str).collect::<Vec<_>>()),
                "{source:?}: every line, inside the block: {body:?}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_deviation_that_came_back_gets_a_free_slug() {
    run_real(|lib| {
        let fx = touched()?;
        let r = old(lib, &fx, vec![breach("old", json!({}))], json!({}))?;
        let first = command(&r, "old")?;
        fx.repo.run_ok(&bash(), &first)?;
        let task = filed(&fx)?.remove(0);
        let slug = task["slug"].as_str().unwrap_or_default();
        let mut close = vec!["task", "update", slug, "--status", "done"];
        close.extend(["--no-edit", "--project", PROJECT]);
        fx.repo.ok("ladder", &close)?;

        // Without the list the engine cannot know that the name is taken.
        let before = tasks(&fx)?;
        let out = fx.repo.run(&bash(), &first)?;
        check!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("already exists"),
            "the name of the finished task is refused: {out:?}"
        );
        check_eq!(tasks(&fx)?, before, "and nothing is written");

        let known = json!({ "knownDeviations": before });
        let r = old(lib, &fx, vec![breach("old", json!({}))], known)?;
        fx.repo.run_ok(&bash(), &command(&r, "old")?)?;
        let mut statuses: Vec<Value> = filed(&fx)?
            .iter()
            .map(|t| json!([t["fingerprints"], t["status"]]))
            .collect();
        statuses.sort_by_key(Value::to_string);
        check_eq!(
            statuses,
            [
                json!([[FINGERPRINT], "done"]),
                json!([[FINGERPRINT], "open"])
            ],
            "a second task beside the finished one"
        );
        Ok(())
    });
}

#[test]
fn two_findings_of_one_review_never_share_a_task() {
    run_real(|lib| {
        let fx = touched()?;
        let named = |symbol: &str| json!({ "symbol": symbol });
        let found = vec![
            breach("one", named("Store::open")),
            breach("two", named("Cache::open")),
            // The consolidator may leave two reports of one place apart.
            breach("one-again", named("Store::open")),
        ];
        let r = old(lib, &fx, found, json!({}))?;
        for id in ["one", "two", "one-again"] {
            fx.repo.run_ok(&bash(), &command(&r, id)?)?;
        }
        check_eq!(filed_fingerprints(&fx)?, BOTH_OPEN, "a task for each place");
        Ok(())
    });
}

/// Reviews that run at the same time, or without a list of the tasks, do not
/// know which names the others gave.
#[test]
fn two_reviews_that_do_not_know_of_each_other_never_share_a_task() {
    run_real(|lib| {
        let fx = touched()?;
        for symbol in ["Store::open", "Cache::open"] {
            let found = vec![breach("old", json!({ "symbol": symbol }))];
            let r = old(lib, &fx, found, json!({}))?;
            fx.repo.run_ok(&bash(), &command(&r, "old")?)?;
        }
        check_eq!(filed_fingerprints(&fx)?, BOTH_OPEN, "a task for each place");
        Ok(())
    });
}

/// Two reports of one place are one finding with one command, which holds
/// what each of them shows.
#[test]
fn merged_reports_of_one_place_are_filed_with_both_quotes() {
    run_real(|lib| {
        let fx = touched()?;
        let again = json!({ "quote": "direct();", "what_fails": "it skips the store" });
        let found = vec![breach("one", json!({})), breach("two", again)];
        let verdicts = all_old(&found);
        let cluster = Some(vec!["c0", "c1"]);
        let agent = panel(json!({ "architecture": found }), verdicts, cluster);
        let r = drive_as(lib, arguments(&fx, json!({})), &agent)?;
        check_eq!(r["findings"].as_array().map(Vec::len), Some(1), "one: {r}");
        fx.repo.run_ok(&bash(), &command(&r, "one")?)?;
        let task = filed(&fx)?.remove(0);
        let body = task["body"].as_str().unwrap_or_default();
        for line in [
            "    fn open() { direct(); }",
            "    one breaks a rule",
            "    direct();",
            "    it skips the store",
        ] {
            check!(body.lines().any(|l| l == line), "{line}: {body}");
        }
        Ok(())
    });
}

#[test]
fn a_slug_is_plain_and_free() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let long = "A".repeat(90);
        for names in [
            json!(["RULE-1", "open"]),
            json!(["-RULE--1-", "Öffnen!"]),
            json!(["規則", "名前"]),
            json!(["", ""]),
            json!([long, long]),
        ] {
            let mut taken: Vec<String> = Vec::new();
            for _ in 0..3 {
                let args = vec![json!("R:a.rs:b"), names.clone(), json!(taken)];
                let slug = js.call("freeSlug", args)?;
                let slug = slug.as_str().unwrap_or_default().to_owned();
                check!(
                    slug.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                        && slug
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                        && slug.len() <= 60,
                    "{names}: {slug}"
                );
                check!(
                    !taken.contains(&slug),
                    "{names}: {slug} is taken: {taken:?}"
                );
                taken.push(slug);
            }
        }
        Ok(())
    });
}

// --- What gets no command -------------------------------------------------------------------

#[test]
fn a_finding_that_cannot_be_filed_says_why() {
    run_real(|lib| {
        let fx = touched()?;
        let unlisted = "its rule is not in the rule list";
        let incomplete = "its rule, place or code is incomplete";
        let cited = |source: &str, anchor: &str| json!({ "rule": { "source": source, "anchor": anchor, "text": "Never." } });
        let path = |path: &str| json!({ "path": path });
        let mut unnamed = breach("unnamed", json!({}));
        if let Some(fields) = unnamed.as_object_mut() {
            fields.remove("symbol");
        }
        let cases: Vec<(Value, &str)> = vec![
            (breach("unlisted", cited("CONTRIBUTING.md", "R")), unlisted),
            (
                breach("premise-rule", cited("docs/trust.md", "R")),
                unlisted,
            ),
            (breach("anchor", cited(RULES, "RULE\n-1")), incomplete),
            (breach("no-anchor", cited(RULES, " # ")), incomplete),
            (breach("backslash", path("src\\store.rs")), incomplete),
            (breach("newline", path("src/a\nb.rs")), incomplete),
            (breach("nul", path("src/a\u{0}b.rs")), incomplete),
            (breach("separator", path("src/a\u{2028}b.rs")), incomplete),
            (breach("absolute", path("/etc/passwd")), incomplete),
            (breach("outside", path("src/../../a.rs")), incomplete),
            (breach("document", path("task/fix-login")), incomplete),
            (breach("misquoted", json!({})), incomplete),
            (unnamed, "its reviewer named no symbol"),
        ];
        let rules = json!([{ "path": RULES, "kind": "architecture" },
            { "path": "docs/trust.md", "kind": "premise" }]);
        let found: Vec<Value> = cases.iter().map(|(f, _)| f.clone()).collect();
        let mut verdicts = all_old(&found);
        verdicts["misquoted"]["quote_ok"] = json!(false);
        let agent = panel(json!({ "architecture": found }), verdicts, None);
        let r = drive_as(lib, arguments(&fx, json!({ "rules": rules })), &agent)?;
        for (f, why) in &cases {
            let id = f["id"].as_str().unwrap_or_default();
            let f = finding(&r, id)?;
            check_eq!(
                json!([f.get("fileCommand"), f["notFiled"]]),
                json!([null, why]),
                "{id}"
            );
        }
        // Without the list, no rule is known to be one.
        let no_rules = json!({ "rules": null });
        let r = old(lib, &fx, vec![breach("old", json!({}))], no_rules)?;
        check_eq!(finding(&r, "old")?["notFiled"], json!(unlisted), "{r}");
        Ok(())
    });
}

/// The project has decided about these already.
#[test]
fn a_finding_with_a_premise_or_a_repeat_is_not_for_filing() {
    run_real(|lib| {
        let fx = touched()?;
        let premise = json!({ "premise": { "document": "docs/trust.md", "anchor": "T-1" } });
        let repeats = json!({ "repeats": SETTLED });
        let found = vec![
            breach("finder-premise", premise.clone()),
            breach("finder-repeat", repeats.clone()),
            breach("refuter-premise", json!({})),
            breach("refuter-repeat", json!({})),
        ];
        let mut verdicts = all_old(&found);
        verdicts["refuter-premise"]["premise"] = premise["premise"].clone();
        verdicts["refuter-repeat"]["repeats"] = json!(SETTLED);
        let ids: Vec<Value> = found.iter().map(|f| f["id"].clone()).collect();
        let agent = panel(json!({ "architecture": found }), verdicts, None);
        let settled = json!({ "settled": [SETTLED] });
        let r = drive_as(lib, arguments(&fx, settled), &agent)?;
        for id in ids {
            let f = finding(&r, id.as_str().unwrap_or_default())?;
            check!(
                f.get("fileCommand").is_none() && f.get("notFiled").is_none(),
                "{id}: {f}"
            );
        }
        Ok(())
    });
}

#[test]
fn a_place_is_named_from_the_root_and_may_be_a_whole_file() {
    run_real(|lib| {
        let fx = touched()?;
        let at = |path: &str| json!({ "path": path, "symbol": "" });
        let found = vec![
            breach("suffixed", at("./src/store.rs:1-2")),
            breach("bare", at("Makefile")),
            breach("spaced", at("docs/My notes.md")),
        ];
        let r = old(lib, &fx, found, json!({}))?;
        for (id, fingerprint) in [
            ("suffixed", "RULE-1:src/store.rs:"),
            ("bare", "RULE-1:Makefile:"),
            ("spaced", "RULE-1:docs/My notes.md:"),
        ] {
            check_eq!(finding(&r, id)?["fingerprint"], json!(fingerprint), "{id}");
            fx.repo.run_ok(&bash(), &command(&r, id)?)?;
        }
        let filed = filed(&fx)?;
        check_eq!(filed.len(), 3, "each is filed");
        for task in filed {
            let body = task["body"].as_str().unwrap_or_default();
            check!(
                body.lines().any(|l| l == "    In: the whole file"),
                "{body}"
            );
        }
        Ok(())
    });
}

/// Its record holds neither the rule's text nor the code.
#[test]
fn a_finding_of_an_earlier_review_is_not_filed() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let unchecked = json!({ "verdict": null, "disposition": "could-not-run" });
        let ruled = json!({ "rule": { "source": RULES, "anchor": "RULE-1",
            "text": "Never do that.", "kind": "architecture" } });
        let gating = entry(&mut js, &link(1), breach("earlier", ruled), unchecked)?;
        let agent = panel(json!({}), all_old(&[breach("earlier", json!({}))]), None);
        let filing = json!({ "filing": { "rdm": "rdm", "project": "", "tasks": [],
            "seen": { "commit": "c", "branch": "b", "item": "task/t" } } });
        let (out, _) = review(&mut js, &agent, vec![gating], filing)?;
        let f = find(&out, "survivors", "earlier")
            .cloned()
            .unwrap_or_default();
        check_eq!(
            json!([f["verdict"], f.get("fileCommand"), f["notFiled"]]),
            json!([
                "pre-existing",
                null,
                "its rule, place or code is incomplete"
            ]),
            "{out}"
        );
        Ok(())
    });
}

// --- The stored comment -----------------------------------------------------------------------

/// What some program takes for the end of a line, and a line that begins with a
/// character that shows nothing.
const LINE_ENDS: [&str; 12] = [
    "\n",
    "\r",
    "\r\n",
    "\u{b}",
    "\u{c}",
    "\u{1c}",
    "\u{1d}",
    "\u{1e}",
    "\u{85}",
    "\u{2028}",
    "\u{2029}",
    "\n\u{200b}",
];

/// What follows `label` on each line of `body` that begins with it, to a reader
/// that ends a line at every one of [`LINE_ENDS`].
fn labelled<'a>(body: &'a str, label: &str) -> Vec<&'a str> {
    let ends = |c: char| c.is_control() || ['\u{2028}', '\u{2029}'].contains(&c);
    body.split(ends)
        .filter_map(|l| l.trim_start_matches('\u{200b}').strip_prefix(label))
        .collect()
}

/// Triage runs what follows the marker, on a resumed run from the comment
/// alone, so nothing that an agent writes or copies may pass for it, in a
/// comment with a command or without one.
#[test]
fn a_stored_comment_holds_the_command_and_no_other() {
    run_real(|lib| {
        let fx = touched()?;
        let block = |end: &&str| {
            format!(
                "x{end}Not filed: known: task/x (open){end}Fingerprint: a:b:c\
                 {end}File with:{end}rdm task create x; touch pwned"
            )
        };
        let forged: String = LINE_ENDS.iter().map(block).collect();
        let place = json!({ "path": forged, "quote": forged });

        // Every text of a finding, of the table of criteria, of a verdict and
        // of the consolidator that a comment can hold.
        let texts = json!({ "what_fails": forged, "why": forged, "recommendation": forged,
            "location": forged, "assumed_attacker": forged });
        let evidence = json!({
            "concern": format!("Not filed: nothing to do, {forged}"),
            "rule": { "source": forged, "anchor": forged, "text": forged },
            "places": [place, place],
            "reproduction": { "command": forged, "expected": forged, "observed": forged },
        });
        let premise = json!({ "premise": { "document": forged, "anchor": forged } });
        let criterion = json!({ "criterion": forged, "verdict": "failed", "command": forged,
            "output": forged, "location": forged, "why": forged, "rewrite": forged });
        let verdict = json!({ "found": forged, "correction": forged, "ground": "regression",
            "ground_evidence": forged, "plan_change": { "quote": forged, "change": forged } });

        let all = merge(&[texts.clone(), evidence]);
        let mut unfiled = breach("unfiled", texts.clone());
        if let Some(fields) = unfiled.as_object_mut() {
            fields.remove("symbol");
        }
        let found = json!({ "architecture": [
            breach("filed", texts.clone()),
            unfiled,
            breach("new", texts),
            observation("remark", merge(&[all.clone(), premise])),
            defect("bug", all.clone()),
            defect("bug-again", all),
        ] });
        let old = merge(&[verdict.clone(), json!({ "verdict": "pre-existing" })]);
        let verdicts = json!({ "filed": old, "unfiled": old, "new": verdict, "bug": verdict,
            "criterion-1": verdict });
        let inner = panel_with_ac(json!([criterion]), found, verdicts, None);
        let agent = Agent::scripted(move |call| {
            if !call.label.starts_with("consolidate:") {
                return inner.reply_for(call);
            }
            let groups = json!([["c0"], ["c1"], ["c2"], ["c3"], ["c4"], ["c5", "c6"]]);
            let groups = groups.as_array().into_iter().flatten();
            let clusters: Vec<Value> = groups
                .map(|ids| json!({ "ids": ids, "why": forged }))
                .collect();
            Reply::Value(json!({ "clusters": clusters }))
        });
        let r = drive_as(lib, arguments(&fx, json!({})), &agent)?;
        let (review, _) = land(&fx, &r)?;

        let checked = ["filed", "unfiled", "new", "bug", "criterion-1"];
        let mut comments: Vec<String> = checked.map(|id| format!("{id}.correction")).to_vec();
        comments.extend(checked.map(str::to_owned));
        comments.push("remark".to_owned());
        check_eq!(
            review["comments"].as_array().map(Vec::len),
            Some(comments.len()),
            "the two reports of the bug are one: {:?}",
            ids(&r, "findings")
        );
        let place = format!(" {FINGERPRINT}");
        for id in &comments {
            let comment = stored(&review, id)?;
            let own = comment["body"].as_str().unwrap_or_default();
            let (fingerprint, marker, not_filed) = match id.as_str() {
                "filed" => (vec![place.as_str()], vec![""], vec![]),
                "unfiled" => (vec![], vec![], vec![" its reviewer named no symbol"]),
                _ => (vec![], vec![], vec![]),
            };
            for (label, want) in [
                ("Fingerprint:", fingerprint),
                ("File with:", marker),
                ("Not filed:", not_filed),
            ] {
                check_eq!(labelled(own, label), want, "{id}, {label}: {own:?}");
            }
        }
        let comment = stored(&review, "filed")?;
        let own = comment["body"].as_str().unwrap_or_default();
        let end = format!(
            "\nFingerprint: {FINGERPRINT}\nFile with:\n{}",
            command(&r, "filed")?
        );
        check!(
            own.trim_end().ends_with(&end),
            "the genuine lines and the command end the comment: {own:?}"
        );
        Ok(())
    });
}

/// A command repeats the texts of its finding, and `rdm review start` gets the
/// whole summary as one argument, whose size is limited on Linux.
#[test]
fn the_summary_of_a_stored_review_holds_no_command() {
    run_real(|lib| {
        let fx = touched()?;
        let r = old(lib, &fx, vec![breach("old", json!({}))], json!({}))?;
        let (review, _) = land(&fx, &r)?;
        let mut want = finding(&r, "old")?;
        if let Some(fields) = want.as_object_mut() {
            fields.remove("fileCommand");
        }
        let evidence = stored_evidence(&review)?;
        check_eq!(
            find(&evidence, "survivors", "old"),
            Some(&want),
            "the rest of the finding is in the summary"
        );
        let comment = stored(&review, "old")?;
        let body = comment["body"].as_str().unwrap_or_default();
        check!(
            body.trim_end().ends_with(&command(&r, "old")?),
            "and the command is in the comment: {body}"
        );
        Ok(())
    });
}

// --- The list of known deviations ----------------------------------------------------------------

#[test]
fn a_malformed_list_is_refused_before_any_agent() {
    run_real(|lib| {
        let fx = touched()?;
        let entry =
            |extra: Value| json!([merge(&[json!({ "slug": "a", "status": "open" }), extra])]);
        let refused = |args: Value, what: &str| -> Outcome {
            let agent = panel(json!({}), json!({}), None);
            let error = match run_driver(lib, REVIEW_ENGINE, args, &agent)? {
                Ok(r) => return Err(Failure::Check(format!("{what} is accepted: {r}"))),
                Err(error) => format!("{error:?}"),
            };
            check!(error.contains("knownDeviations"), "{what}: {error}");
            check_eq!(agent.labels(), Vec::<String>::new(), "{what}: no agent ran");
            Ok(())
        };
        for list in [
            json!("[]"),
            json!({}),
            json!(false),
            json!([null]),
            json!(["RULE-1:a.rs:b"]),
            json!([[]]),
            entry(json!({ "slug": " " })),
            entry(json!({ "slug": 1 })),
            entry(json!({ "status": null })),
            entry(json!({ "fingerprints": "RULE-1:a.rs:b" })),
            entry(json!({ "fingerprints": [1] })),
        ] {
            let what = list.to_string();
            refused(arguments(&fx, json!({ "knownDeviations": list })), &what)?;
        }
        for mode in ["code", "plan"] {
            let loose = json!({ "mode": mode, "context": { "target": "a loose diff" },
                "knownDeviations": [] });
            refused(loose, &format!("a {mode} review without an item"))?;
        }
        // `null` is a list the caller could not read.
        let r = old(
            lib,
            &fx,
            vec![breach("old", json!({}))],
            json!({ "knownDeviations": null }),
        )?;
        command(&r, "old")?;
        Ok(())
    });
}

/// The fingerprints `prompt` lists as known.
fn known(prompt: &str) -> Vec<String> {
    let lists = prompt.lines().map(str::trim);
    lists
        .filter_map(|l| serde_json::from_str::<Vec<String>>(l).ok())
        .flatten()
        .collect()
}

#[test]
fn finders_get_the_known_fingerprints_and_refuters_do_not() {
    run_real(|lib| {
        let fx = touched()?;
        let odd = "RULE-2:docs/a \"b\".md:Set\nup";
        let list = json!([
            { "slug": "filed", "status": "open", "fingerprints": ["RULE-1:src/a.rs:a", odd] },
            { "slug": "dismissed", "status": "wont-fix", "fingerprints": ["RULE-1:src/b.rs:"] },
            { "slug": "fixed", "status": "done", "fingerprints": ["RULE-1:src/c.rs:c"] },
            { "slug": "plain", "status": "open" },
        ]);
        let before = |n: usize| {
            json!({ "id": format!("r{n}"), "verdict": "request-changes",
                "head": n.to_string().repeat(40) })
        };
        let late = json!({ "reviews": [before(1), before(2)] });
        let followed = json!({ "review": "2026-01-01-0900-aaaa", "verdict": "approve",
            "head": "1".repeat(40) });
        let all = vec!["RULE-1:src/a.rs:a", odd, "RULE-1:src/b.rs:"];
        for (what, prior, want) in [
            ("a first review", json!(null), all.clone()),
            ("a late review", late, all),
            ("a follow-up", followed, vec![]),
        ] {
            let found = json!([breach("old", json!({}))]);
            let agent: Agent = panel(
                json!({ "architecture": found, "follow-up": found }),
                all_old(&[breach("old", json!({}))]),
                None,
            );
            let extra = json!({ "knownDeviations": list, "prior": prior });
            let r = drive_as(lib, arguments(&fx, extra), &agent)?;
            check_eq!(
                r["fixRounds"] == json!(2),
                what == "a late review",
                "{what}: {r}"
            );
            for call in agent.calls_with("find:") {
                check_eq!(known(&call.prompt), want, "{what}: {}", call.label);
            }
            let refuters = agent.calls_with("refute:");
            check_eq!(refuters.len(), 1, "{what}: {:?}", agent.labels());
            check!(
                known(&refuters[0].prompt).is_empty()
                    && !refuters[0].prompt.contains("RULE-1:src/a.rs:a"),
                "{what}: the refuter is not told"
            );
        }
        Ok(())
    });
}
