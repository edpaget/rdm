//! `rdm citation to`, `from` and `list` over a real plan repo and a real git
//! source repo: which revision each reads, what each prints, and what is
//! refused.

use serde_json::{Value, json};

#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/source_repos.rs"]
mod source_repos;
use sandbox::git_test_support::git;
use source_repos::{Repos, commit, json_of, write};

const LANDING: &str = "# Landing\n\n## Refuse a stale review\n\n## Notes\n";

const LAND: &str = "\
struct Landing;

impl Landing {
    // docs/landing.md#refuse-a-stale-review
    // Compares the reviewed head with the branch tip.
    fn refuse() {}
}
";

/// A source repo that holds [`LANDING`] and [`LAND`], and its plan repo.
fn landing() -> Repos {
    let files = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    Repos::new("citation", &files)
}

/// Each citation of `output` as `<path>:<line> <document>#<heading>`.
fn cited(output: &Value) -> Vec<String> {
    output["citations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|citation| {
            format!(
                "{}:{} {}#{}",
                citation["path"].as_str().unwrap(),
                citation["line"],
                citation["document"].as_str().unwrap(),
                citation["heading"].as_str().unwrap()
            )
        })
        .collect()
}

const REFUSAL: &str = "src/land.rs:4 docs/landing.md#refuse-a-stale-review";

#[test]
fn a_section_lists_the_file_line_text_and_item_citing_it() {
    let repos = landing();
    let query = ["to", "docs/landing.md#refuse-a-stale-review"];
    let text = repos.text(&query);
    let row = text
        .lines()
        .find(|line| line.contains("src/land.rs:4"))
        .unwrap_or_else(|| panic!("no row: {text}"));
    for cell in [
        "function Landing::refuse (4-6)",
        "Compares the reviewed head with the branch tip.",
    ] {
        assert!(row.contains(cell), "{cell}: {text}");
    }
    let output = repos.json(&query);
    assert_eq!(cited(&output), [REFUSAL]);
    assert_eq!(
        output["citations"][0]["covers"],
        json!({
            "kind": "function", "name": "Landing::refuse", "lines": { "start": 4, "end": 6 }
        })
    );
}

#[test]
fn a_source_file_lists_the_sections_it_cites() {
    let repos = landing();
    let text = repos.text(&["from", "src/land.rs"]);
    assert!(
        text.contains("docs/landing.md#refuse-a-stale-review"),
        "{text}"
    );
    let output = repos.json(&["from", "src/land.rs"]);
    assert_eq!(cited(&output), [REFUSAL]);
    assert_eq!(output["citations"][0]["title"], "Refuse a stale review");
}

#[test]
fn a_broken_citation_is_listed_and_the_exit_is_zero() {
    let repos = landing();
    repos.commit(&[
        (
            "src/other.rs",
            "// docs/landing.md#gone\nfn a() {}\n// docs/gone.md#x\nfn b() {}\n",
        ),
        ("tool.py", "# docs/landing.md#notes\n"),
    ]);
    let output = repos.json(&["list"]);
    let citations = output["citations"].as_array().unwrap();
    let broken: Vec<&Value> = citations
        .iter()
        .map(|citation| &citation["broken"])
        .collect();
    assert_eq!(
        broken,
        [
            &Value::Null,
            &json!("heading-missing"),
            &json!("document-missing")
        ]
    );
    let uncited: Vec<&str> = output["uncited"]
        .as_array()
        .unwrap()
        .iter()
        .map(|section| section["heading"].as_str().unwrap())
        .collect();
    assert_eq!(uncited, ["landing", "notes"]);
    assert_eq!(output["not_analysed"][0]["paths"], json!(["tool.py"]));

    let text = repos.text(&["list"]);
    for line in [
        "docs/landing.md#gone (no such heading)",
        "docs/gone.md#x (no such document)",
        "#notes — Notes",
        "1 `.py` file: no language definition",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

#[test]
fn a_target_that_is_gone_is_answered_with_a_warning_on_stderr() {
    let repos = landing();
    repos.commit(&[("src/other.rs", "// docs/landing.md#gone\nfn a() {}\n")]);
    let args = repos.args(&["to", "docs/landing.md#gone"], "json");
    let (code, stdout, stderr) = repos.run_in(repos.config.path(), &args);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        cited(&json_of(&stdout)),
        ["src/other.rs:1 docs/landing.md#gone"]
    );
    assert!(
        stderr.contains("warning") && stderr.contains("`gone`"),
        "{stderr}"
    );
}

#[test]
fn a_lookup_reads_the_commit_checked_out_or_the_one_named() {
    let repos = landing();
    let git_out = git(&repos.source, &["rev-parse", "HEAD"]);
    let first = String::from_utf8(git_out.stdout).unwrap();
    let first = first.trim();
    let second = repos.commit(&[("src/more.rs", "// docs/landing.md#notes\nfn a() {}\n")]);
    let more = "src/more.rs:1 docs/landing.md#notes";
    // What is not committed is not read.
    write(
        &repos.source,
        &[("src/draft.rs", "// docs/landing.md#notes\nfn b() {}\n")],
    );

    let now = repos.json(&["list"]);
    assert_eq!(now["revision"], json!(second));
    assert_eq!(cited(&now), [REFUSAL, more]);
    let then = repos.json(&["list", "--at", &first[..12]]);
    assert_eq!(then["revision"], json!(first));
    assert_eq!(cited(&then), [REFUSAL]);
    let to = ["to", "docs/landing.md#notes"];
    assert_eq!(cited(&repos.json(&to)), [more]);
    assert_eq!(cited(&repos.json(&[to[0], to[1], "--at", first])), [""; 0]);
    let stderr = repos.refused(&["from", "src/more.rs", "--at", first]);
    assert!(stderr.contains("src/more.rs"), "{stderr}");
}

#[test]
fn in_a_linked_worktree_the_worktrees_commit_is_read() {
    let repos = landing();
    let worktree = repos.sources.path().join("topic");
    let path = worktree.to_str().unwrap();
    git(&repos.source, &["worktree", "add", "-b", "topic", path]);
    let topic = commit(
        &worktree,
        &[("src/topic.rs", "// docs/landing.md#notes\nfn a() {}\n")],
    );
    let (code, stdout, stderr) = repos.run_in(&worktree, &repos.args(&["list"], "json"));
    assert_eq!(code, Some(0), "{stderr}");
    let there = json_of(&stdout);
    assert_eq!(there["revision"], json!(topic));
    assert_eq!(
        cited(&there),
        [REFUSAL, "src/topic.rs:1 docs/landing.md#notes"]
    );
    assert_eq!(cited(&repos.json(&["list"])), [REFUSAL]);
}

#[test]
fn one_project_can_keep_its_documents_elsewhere() {
    let repos = landing();
    repos.commit(&[
        ("specs/a.md", "# A\n"),
        ("src/a.rs", "// specs/a.md#a\nfn a() {}\n"),
    ]);
    assert_eq!(cited(&repos.json(&["list"])), [REFUSAL]);
    repos.ok(&[
        "config",
        "set",
        "citations.documents",
        "specs/*.md",
        "--project",
        "demo",
    ]);
    let own = repos.json(&["list"]);
    assert_eq!(own["documents"], "specs/*.md");
    assert_eq!(cited(&own), ["src/a.rs:1 specs/a.md#a"]);
    let stderr = repos.refused(&["to", "docs/landing.md"]);
    assert!(stderr.contains("citations.documents"), "{stderr}");
}

#[test]
fn a_project_without_a_source_repository_is_refused() {
    let repos = landing();
    repos.ok(&["project", "create", "bare"]);
    for args in [
        &["to", "docs/landing.md"][..],
        &["from", "src/land.rs"],
        &["list"],
    ] {
        let mut all = vec!["citation"];
        all.extend(args);
        all.extend(["--project", "bare"]);
        let (code, stdout, stderr) = repos.run_in(repos.config.path(), &all);
        assert_eq!(code, Some(1), "{args:?}: {stdout}{stderr}");
        assert!(stderr.contains("source repository"), "{args:?}: {stderr}");
    }
}

/// The characters that change the direction of text.
const DIRECTIONS: [char; 12] = [
    '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

/// `x<c>y` for each of [`DIRECTIONS`].
fn directions() -> String {
    DIRECTIONS.map(|c| format!("x{c}y")).join(" ")
}

/// [`directions`], written out.
fn directions_shown() -> String {
    DIRECTIONS
        .map(|c| format!("x\\u{{{:x}}}y", u32::from(c)))
        .join(" ")
}

const STEERING_DOCUMENT: &str = "docs/a\u{1b}c.md";
const STEERING_FILE: &str = "src/wipe\u{1b}c.rs";

/// A source repo with characters that steer a terminal in a comment, in the
/// name of a file, of a document and of an item, and in a heading's title.
fn steering() -> Repos {
    let source = format!(
        "impl [u8; \"\u{1b}[2J\".len()] {{\n    // {STEERING_DOCUMENT}#cited\n    // Wipes \
         \u{1b}[2J {}\n    fn a() {{}}\n}}\n\n// {STEERING_DOCUMENT}#gone\nfn b() {{}}\n",
        directions()
    );
    Repos::new(
        "citation",
        &[
            (STEERING_DOCUMENT, "# Cited\n\n## Un\u{1b}[2Jcited\n"),
            (STEERING_FILE, &source),
        ],
    )
}

#[test]
fn what_steers_a_terminal_is_written_out_in_every_format() {
    let repos = steering();
    for query in [
        &["to", STEERING_DOCUMENT][..],
        &["from", STEERING_FILE],
        &["list"],
    ] {
        let printed = |format: &str| {
            let text = repos.ok(&repos.args(query, format));
            let raw = |c: char| (c.is_control() && c != '\n') || DIRECTIONS.contains(&c);
            assert!(!text.contains(raw), "{query:?} {format}: {text:?}");
            let mut named = vec![
                "src/wipe\\u{1b}c.rs:2",
                "function [u8; \"\\u{1b}[2J\".len()]::a (",
                "docs/a\\u{1b}c.md#cited",
                "docs/a\\u{1b}c.md#gone (no such heading)",
                "Wipes \\u{1b}[2J",
            ];
            if query == ["list"] {
                named.push("Un\\u{1b}[2Jcited");
            }
            for name in named {
                assert!(text.contains(name), "{name}: {query:?} {format}: {text}");
            }
            text
        };
        let human = printed("human");
        assert!(human.contains(&directions_shown()), "{query:?}: {human}");
        assert_eq!(printed("table"), human, "{query:?}");
        printed("markdown");
    }
}

#[test]
fn json_keeps_the_text_as_it_is() {
    let output = steering().json(&["list"]);
    let citation = &output["citations"][0];
    assert_eq!(
        citation["text"],
        json!(format!("Wipes \u{1b}[2J {}", directions()))
    );
    assert_eq!(citation["path"], STEERING_FILE);
    assert_eq!(citation["covers"]["name"], "[u8; \"\u{1b}[2J\".len()]::a");
    assert_eq!(output["uncited"][0]["title"], "Un\u{1b}[2Jcited");
}
