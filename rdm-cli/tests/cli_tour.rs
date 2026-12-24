//! `rdm tour` over a real plan repo and a real git source repo: what a range
//! shows, which range is taken, and what is refused.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};

#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/source_repos.rs"]
mod source_repos;
use sandbox::git_test_support::{git, git_command};
use source_repos::{Repos, commit, head, json_of, write};

const LANDING: &str = "\
# Landing

## Refuse a stale review

A review of another head is refused.

## Notes

What was said.
";

const LAND: &str = "\
// docs/landing.md#refuse-a-stale-review
// Compares the heads.
fn refuse() {
    one();
}

fn uncited() {
    one();
}
";

const NOTE: &str = "\
// docs/landing.md#notes
fn note() {
    one();
}
";

/// A source repo that holds [`LANDING`], [`LAND`] and [`NOTE`], and its plan
/// repo.
fn landing() -> Repos {
    let files = [
        ("docs/landing.md", LANDING),
        ("src/land.rs", LAND),
        ("src/a.rs", NOTE),
    ];
    Repos::new("tour", &files)
}

/// The JSON of the change made by the last commit on `main`.
fn last_commit(repos: &Repos) -> Value {
    repos.json(&["--base", "main~1", "--head", "main"])
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

/// The runs of `value` and of all in it, each with the path nearest to it.
fn runs<'v>(value: &'v Value, path: Option<&'v str>, found: &mut Vec<(&'v str, &'v Value)>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| runs(item, path, found)),
        Value::Object(fields) if fields.contains_key("no_newline") => {
            found.push((path.unwrap(), value));
        }
        Value::Object(fields) => {
            let own = fields.get("path").or(fields.get("document"));
            let path = own.and_then(Value::as_str).or(path);
            fields.values().for_each(|field| runs(field, path, found));
        }
        _ => {}
    }
}

/// Every line of the runs of `tour`, as its file, `-` or `+`, and its number.
fn lines(tour: &Value) -> BTreeSet<(String, char, u64)> {
    let mut found = Vec::new();
    runs(tour, None, &mut found);
    let mut lines = BTreeSet::new();
    for (path, run) in found {
        let sign = if run["side"] == "base" { '-' } else { '+' };
        for line in run["start"].as_u64().unwrap()..=run["end"].as_u64().unwrap() {
            let new = lines.insert((path.to_string(), sign, line));
            assert!(new, "{path} {sign}{line} is there twice: {tour:#}");
        }
    }
    lines
}

/// [`lines`], as `git diff` of the last commit in the repo at `dir` has them.
fn git_lines(dir: &Path) -> BTreeSet<(String, char, u64)> {
    let args = ["diff", "--no-renames", "--unified=0", "HEAD~1", "HEAD"];
    let diff = String::from_utf8(git(dir, &args).stdout).unwrap();
    let mut lines = BTreeSet::new();
    let (mut old, mut new) = ("", "");
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("--- ") {
            old = path.strip_prefix("a/").unwrap_or_default();
        } else if let Some(path) = line.strip_prefix("+++ ") {
            new = path.strip_prefix("b/").unwrap_or_default();
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            for (path, range) in [old, new].into_iter().zip(hunk.split(' ')) {
                let (sign, range) = range.split_at(1);
                let (start, count) = range.split_once(',').unwrap_or((range, "1"));
                let start: u64 = start.parse().unwrap();
                for line in start..start + count.parse::<u64>().unwrap() {
                    lines.insert((path.to_string(), sign.chars().next().unwrap(), line));
                }
            }
        }
    }
    lines
}

#[test]
fn stops_are_in_document_order_with_text_citation_and_changes() {
    let repos = landing();
    repos.commit(&[
        ("src/a.rs", &NOTE.replace("one", "two")),
        ("src/land.rs", &LAND.replacen("one", "two", 1)),
    ]);
    let tour = last_commit(&repos);
    let stops = list(&tour["stops"]);
    let headings: Vec<&Value> = stops.iter().map(|stop| &stop["heading"]).collect();
    assert_eq!(json!(headings), json!(["refuse-a-stale-review", "notes"]));
    let refuse = &stops[0];
    assert_eq!(
        refuse["text"],
        "## Refuse a stale review\n\nA review of another head is refused.\n\n"
    );
    let code = &refuse["code"][0];
    assert_eq!(code["path"], "src/land.rs");
    assert_eq!(code["covers"]["name"], "refuse");
    assert_eq!(
        code["citations"],
        json!([{ "line": 1, "text": "Compares the heads." }])
    );
    let changes: Vec<&Value> = list(&code["changes"])
        .iter()
        .map(|run| &run["text"])
        .collect();
    assert_eq!(json!(changes), json!(["    one();\n", "    two();\n"]));

    let text = repos.text(&["--base", "main~1", "--head", "main"]);
    let at = |needle: &str| {
        let found = text.find(needle);
        found.unwrap_or_else(|| panic!("no {needle}: {text}"))
    };
    let order = [
        "docs/landing.md#refuse-a-stale-review",
        "A review of another head is refused.",
        "src/land.rs: function refuse (1-5)",
        "Compares the heads.",
        "-4      one();",
        "+4      two();",
        "docs/landing.md#notes",
        "What was said.",
        "src/a.rs: function note (1-4)",
        "What this tour cannot explain",
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}: {text}");
}

#[test]
fn an_uncited_function_is_unexplained_beside_a_cited_one() {
    let repos = landing();
    repos.commit(&[("src/land.rs", &LAND.replace("one", "two"))]);
    let tour = last_commit(&repos);
    assert_eq!(list(&tour["stops"]).len(), 1);
    let code = &tour["stops"][0]["code"];
    assert_eq!(list(code).len(), 1);
    assert_eq!(code[0]["covers"]["name"], "refuse");
    let left = list(&tour["not_explained"]["code"]);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["path"], "src/land.rs");
    let items: Vec<(&Value, &Value)> = list(&left[0]["items"])
        .iter()
        .map(|item| (&item["item"]["name"], &item["changes"][0]["start"]))
        .collect();
    let uncited = json!("uncited");
    assert_eq!(items, [(&uncited, &json!(8)), (&uncited, &json!(8))]);
}

#[test]
fn every_line_git_reports_changed_is_in_the_tour() {
    let repos = landing();
    repos.commit(&[
        ("src/gone.rs", "// docs/landing.md#notes\nfn gone() {}\n"),
        ("notes.txt", "one\ntwo\nthree"),
        ("old.md", "# Old\n\nWords.\n"),
    ]);
    std::fs::remove_file(repos.source.join("src/gone.rs")).unwrap();
    git(&repos.source, &["mv", "old.md", "renamed.md"]);
    repos.commit(&[
        (
            "docs/landing.md",
            "# Landing\n\n## Refuse a stale review\n\nIt is refused.\n\n## Added\n",
        ),
        (
            "src/land.rs",
            &LAND.replace("fn uncited() {\n    one();\n}\n", "struct New;\n"),
        ),
        ("src/a.rs", &format!("use x;\n\n{NOTE}\nfn end() {{}}\n")),
        ("src/new.rs", "fn new() {\n}\n"),
        ("notes.txt", "one\ntwo\nthree\n"),
        ("renamed.md", "# Renamed\n\nOther words.\n"),
    ]);
    let tour = last_commit(&repos);
    let git = git_lines(&repos.source);
    assert!(git.len() > 25, "{git:?}");
    assert_eq!(lines(&tour), git, "{tour:#}");
}

#[test]
fn a_section_changed_without_its_code_is_not_explained() {
    let repos = landing();
    repos.commit(&[("docs/landing.md", &LANDING.replace("was said", "is said"))]);
    let tour = last_commit(&repos);
    assert_eq!(
        tour["not_explained"]["sections"],
        json!([{
            "document": "docs/landing.md", "heading": "notes", "title": "Notes",
            "citations": [{
                "path": "src/a.rs", "line": 1,
                "covers": {
                    "kind": "function", "name": "note", "lines": { "start": 1, "end": 4 }
                }
            }],
            "more_citations": 0
        }])
    );
    let text = repos.text(&["--base", "main~1", "--head", "main"]);
    let line = "docs/landing.md#notes: cited at src/a.rs:1 function note (1-4)";
    assert!(text.contains(line), "{text}");
}

#[test]
fn a_citation_broken_at_the_head_is_not_explained() {
    let repos = landing();
    repos.commit(&[(
        "docs/landing.md",
        &LANDING.replace("## Notes", "## Remarks"),
    )]);
    let tour = last_commit(&repos);
    let broken = list(&tour["not_explained"]["broken"]);
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0]["path"], "src/a.rs");
    assert_eq!(broken[0]["heading"], "notes");
    assert_eq!(broken[0]["broken"], "heading-missing");
    assert_eq!(broken[0]["by_this_range"], true);
    let text = repos.text(&["--base", "main~1", "--head", "main"]);
    let line = "src/a.rs:1 cites docs/landing.md#notes: no such heading, which this change removed";
    assert!(text.contains(line), "{text}");
}

#[test]
fn a_range_with_both_exits_zero() {
    let repos = landing();
    repos.commit(&[
        (
            "docs/landing.md",
            &LANDING
                .replace("## Notes", "## Remarks")
                .replace("another head", "an older head"),
        ),
        (
            "src/land.rs",
            &LAND.replace("uncited() {\n    one", "uncited() {\n    two"),
        ),
    ]);
    for format in ["human", "json"] {
        let args = repos.args(&["--base", "main~1", "--head", "main"], format);
        let (code, stdout, stderr) = repos.run_in(repos.config.path(), &args);
        assert_eq!(code, Some(0), "{stderr}");
        assert_eq!(stderr, "", "{stdout}");
    }
    let left = &last_commit(&repos)["not_explained"];
    for list_of in ["code", "sections", "broken"] {
        assert!(!list(&left[list_of]).is_empty(), "{list_of}: {left:#}");
    }
}

#[test]
fn on_a_phase_is_the_range_of_its_review_source() {
    let repos = landing();
    let project = ["--no-edit", "--project", "demo"];
    let run = |cwd: &Path, args: &[&str]| {
        let (code, stdout, stderr) = repos.run_in(cwd, args);
        assert_eq!(code, Some(0), "rdm {args:?}: {stderr}");
        stdout
    };
    let made = |args: &[&str]| run(&repos.source, &[args, &project].concat());
    made(&["roadmap", "create", "auth", "--title", "Auth"]);
    made(&[
        "phase",
        "create",
        "one",
        "--title",
        "One",
        "--number",
        "1",
        "--roadmap",
        "auth",
    ]);
    let worktree = run(
        &repos.source,
        &["worktree", "add", "auth", "--project", "demo"],
    );
    let worktree = Path::new(worktree.trim());
    // The phase starts after the work of another one.
    let start = commit(worktree, &[("src/a.rs", &NOTE.replace("one", "two"))]);
    made(&[
        "phase",
        "update",
        "1",
        "--status",
        "in-progress",
        "--start-commit",
        &start,
        "--roadmap",
        "auth",
    ]);
    let end = commit(worktree, &[("src/land.rs", &LAND.replace("one", "two"))]);

    let on = ["--on", "phase/auth/1"];
    let source = [
        "review",
        "source",
        on[0],
        on[1],
        "--project",
        "demo",
        "--format",
        "json",
    ];
    let source = json_of(&run(&repos.source, &source));
    assert_eq!(
        (&source["base"], &source["head"]),
        (&json!(start), &json!(end))
    );
    let there = |args: &[&str]| json_of(&run(&repos.source, &repos.args(args, "json")));
    let tour = there(&on);
    assert_eq!(tour, there(&["--base", &start, "--head", &end]));
    assert_eq!(list(&tour["stops"]).len(), 1, "{tour:#}");
}

#[test]
fn in_a_linked_worktree_the_change_is_that_of_its_branch() {
    let repos = landing();
    let fork = head(&repos.source);
    let worktree = repos.sources.path().join("topic");
    let path = worktree.to_str().unwrap();
    git(&repos.source, &["worktree", "add", "-b", "topic", path]);
    let topic = commit(&worktree, &[("src/a.rs", &NOTE.replace("one", "two"))]);
    repos.commit(&[("src/later.rs", "fn later() {}\n")]);
    let (code, stdout, stderr) = repos.run_in(&worktree, &repos.args(&[], "json"));
    assert_eq!(code, Some(0), "{stderr}");
    let there = json_of(&stdout);
    assert_eq!(
        (&there["base"], &there["head"]),
        (&json!(fork), &json!(topic))
    );
    assert_eq!(list(&there["stops"]).len(), 1);
    // The main checkout is where its default branch is: nothing to show.
    assert_eq!(repos.json(&[])["stops"], json!([]));

    let beside = repos.json(&["--base", "main", "--head", "topic"]);
    assert!(
        beside["note"].as_str().unwrap().contains(&fork),
        "{beside:#}"
    );
}

#[test]
fn a_file_that_moved_or_is_a_submodule_or_changed_its_mode_has_no_line() {
    let repos = landing();
    git(&repos.source, &["mv", "src/a.rs", "src/b.rs"]);
    let commit_id = head(&repos.source);
    let link = format!("160000,{commit_id},vendored");
    git(
        &repos.source,
        &["update-index", "--add", "--cacheinfo", &link],
    );
    git(
        &repos.source,
        &["update-index", "--chmod=+x", "src/land.rs"],
    );
    git(&repos.source, &["commit", "-m", "move"]);
    let tour = last_commit(&repos);
    let whole: Vec<Value> = list(&tour["not_explained"]["whole_files"])
        .iter()
        .map(|file| json!([file["path"], file["change"], file["from"]]))
        .collect();
    assert_eq!(
        json!(whole),
        json!([
            ["src/b.rs", "moved", "src/a.rs"],
            ["vendored", "submodule", null]
        ])
    );
    assert_eq!(
        tour["not_explained"]["whole_files"][1]["head"],
        json!(commit_id)
    );
    assert_eq!(lines(&tour), BTreeSet::new());
}

/// A name that is not UTF-8 can read like another. Which of the two files
/// changed cannot be said, but that something under that name did can.
#[test]
fn a_change_of_a_file_whose_name_reads_like_another_is_shown() {
    let repos = landing();
    let blob = |text: &str| {
        let beside = repos.sources.path();
        write(beside, &[("blob", text)]);
        let path = beside.join("blob");
        let id = git(
            &repos.source,
            &["hash-object", "-w", path.to_str().unwrap()],
        );
        String::from_utf8(id.stdout).unwrap().trim().to_string()
    };
    let commit = |files: [(&[u8], &str); 2]| {
        let mut entries = Vec::new();
        for (last, id) in files {
            entries.extend(format!("100644 {id}\tname-").into_bytes());
            entries.extend(last);
            entries.push(0);
        }
        let mut index = git_command()
            .args(["update-index", "-z", "--index-info"])
            .current_dir(&repos.source)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        index.stdin.take().unwrap().write_all(&entries).unwrap();
        assert!(index.wait().unwrap().success());
        git(&repos.source, &["commit", "-m", "names"]);
    };
    let [one, two, three] = ["one\n", "two\n", "three\n"].map(blob);
    let (first, last): (&[u8], &[u8]) = (b"\xfe", b"\xff");
    // It is what the others read as.
    let readable = "\u{fffd}".as_bytes();
    commit([(first, &one), (last, &two)]);
    for files in [
        [(first, &three), (last, &two)],
        [(first, &three), (last, &one)],
        [(first, &two), (readable, &two)],
        [(first, &one), (readable, &two)],
    ] {
        commit(files.map(|(name, id)| (name, id.as_str())));
        let tour = last_commit(&repos);
        let whole = list(&tour["not_explained"]["whole_files"]);
        let whole: Vec<_> = whole
            .iter()
            .map(|file| json!([file["path"], file["change"]]))
            .collect();
        assert_eq!(whole, [json!(["name-\u{fffd}", "unknown"])], "{tour:#}");
    }
}

#[test]
fn what_no_branch_or_tag_holds_is_not_shown() {
    let repos = landing();
    let first = head(&repos.source);
    let second = repos.commit(&[("src/a.rs", &NOTE.replace("one", "two"))]);
    write(&repos.source, &[("src/draft.rs", "fn secret() {}\n")]);
    git(&repos.source, &["stash", "push", "--include-untracked"]);
    for args in [["--head", "stash^3"], ["--base", "stash"]] {
        let stderr = repos.refused(&args);
        assert!(stderr.contains(&format!("`{}`", args[1])), "{stderr}");
        assert!(stderr.contains("create a branch"), "{stderr}");
    }
    // What it says to do.
    git(&repos.source, &["branch", "draft", "stash^3"]);
    let tour = repos.json(&["--base", &first, "--head", "draft"]);
    let file = &tour["not_explained"]["code"][0];
    assert_eq!(file["path"], "src/draft.rs", "{tour:#}");

    // A checkout on no branch shows its own commit, and a full hash works.
    git(&repos.source, &["checkout", "--detach"]);
    let detached = repos.commit(&[("src/more.rs", "fn more() {}\n")]);
    let tour = repos.json(&[]);
    assert_eq!(
        (&tour["base"], &tour["head"]),
        (&json!(second), &json!(detached))
    );
    assert_eq!(repos.json(&["--head", &detached]), tour);
    assert_eq!(repos.json(&["--base", &second]), tour);
}

#[test]
fn a_question_that_cannot_be_answered_is_refused() {
    let repos = landing();
    let stderr = repos.refused(&["--base", "nowhere"]);
    assert!(stderr.contains("`nowhere`"), "{stderr}");
    let stderr = repos.refused(&["--head", "nowhere"]);
    assert!(stderr.contains("`nowhere`"), "{stderr}");
    git(&repos.source, &["checkout", "--orphan", "alone"]);
    // Of other files than the first commit, or it could be the same one.
    repos.commit(&[("src/a.rs", &NOTE.replace("one", "two"))]);
    git(&repos.source, &["checkout", "main"]);
    let stderr = repos.refused(&["--head", "alone"]);
    assert!(stderr.contains("--base"), "{stderr}");
    git(&repos.source, &["checkout", "alone"]);
    git(&repos.source, &["branch", "--move", "main", "trunk"]);
    let stderr = repos.refused(&[]);
    for said in ["`main`", "--source-branch <branch>", "--base"] {
        assert!(stderr.contains(said), "{said}: {stderr}");
    }
    repos.ok(&["project", "update", "demo", "--source-branch", "alone"]);
    assert_eq!(repos.json(&[])["stops"], json!([]));

    let args = repos.args(&["--on", "phase/auth/1", "--base", "main"], "human");
    let (code, _, stderr) = repos.run_in(repos.config.path(), &args);
    assert_eq!(code, Some(2), "{stderr}");
    // An item without a worktree: the refusal of `rdm review source`.
    let on = ["--on", "task/none"];
    let source = ["review", "source", on[0], on[1], "--project", "demo"];
    let (_, _, source) = repos.run_in(repos.config.path(), &source);
    assert_eq!(repos.refused(&on), source);

    repos.ok(&["project", "create", "bare"]);
    let args = ["tour", "--project", "bare"];
    let (code, _, stderr) = repos.run_in(repos.config.path(), &args);
    assert_eq!(code, Some(1));
    assert!(stderr.contains("source repository"), "{stderr}");
}
