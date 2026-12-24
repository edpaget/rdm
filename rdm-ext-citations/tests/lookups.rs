//! `citation.to`, `citation.from` and `citation.list` over a source
//! repository of Rust files.

mod support;

use rdm_ext_citations::display;
use rdm_ext_citations::language::Languages;
use rdm_host::{ErrorClass, ExtensionError, NoSpell, RepoPorts, Workspace};
use rdm_kernel::source::{MemorySourceRepo, SourceObjectKind};
use serde_json::{Value, json};
use support::{HEAD, NOT_UTF8, call, call_over, call_with, repo, store, told};

const LANDING: &str = "\
# Landing

## Refuse a stale review

### Example

## Notes

## Notes

## !?
";

const LAND: &str = "\
//! docs/landing.md#landing

struct Landing;

impl Landing {
    // docs/landing.md#refuse-a-stale-review
    // Compares the reviewed head with the branch tip.
    fn refuse() {
        // docs/landing.md#notes-1: only
        // when asked.
        1;
    }
}
";

/// A repository whose one source file cites `docs/landing.md`.
fn landing() -> MemorySourceRepo {
    repo(&[("docs/landing.md", LANDING), ("src/land.rs", LAND)])
}

const HEADED: &str = "src/land.rs:1 docs/landing.md#landing file src/land.rs 1-13: ";
const REFUSED: &str = "src/land.rs:6 docs/landing.md#refuse-a-stale-review function \
                       Landing::refuse 6-12: Compares the reviewed head with the branch tip.";
const NOTED: &str = "src/land.rs:9 docs/landing.md#notes-1 function Landing::refuse 6-12: \
                     only\nwhen asked.";

fn refusal(repo: &MemorySourceRepo, op: &str, input: Value) -> ExtensionError {
    call_with("", Languages::shipped(), repo, op, input).unwrap_err()
}

#[test]
fn a_section_and_a_document_list_the_code_citing_them() {
    let target = json!({ "target": "docs/landing.md#refuse-a-stale-review" });
    let section = call(&landing(), "citation.to", target);
    assert_eq!(
        section,
        json!({
            "revision": HEAD,
            "documents": "docs/**/*.md",
            "target": {
                "document": "docs/landing.md",
                "heading": "refuse-a-stale-review",
                "title": "Refuse a stale review",
                "broken": null
            },
            "citations": [{
                "path": "src/land.rs",
                "line": 6,
                "document": "docs/landing.md",
                "heading": "refuse-a-stale-review",
                "title": "Refuse a stale review",
                "text": "Compares the reviewed head with the branch tip.",
                "covers": {
                    "kind": "function",
                    "name": "Landing::refuse",
                    "lines": { "start": 6, "end": 12 }
                },
                "broken": null
            }],
            "not_analysed": [],
            "partly_parsed": []
        })
    );
    let document = call(
        &landing(),
        "citation.to",
        json!({ "target": "./docs/landing.md" }),
    );
    assert_eq!(told(&document), [HEADED, REFUSED, NOTED]);
    assert_eq!(document["target"]["heading"], Value::Null);
    // A section's own citations, not those of what is beneath it.
    let top = call(
        &landing(),
        "citation.to",
        json!({ "target": "docs/landing.md#landing" }),
    );
    assert_eq!(told(&top), [HEADED]);
}

#[test]
fn a_source_file_lists_the_sections_it_cites() {
    let output = call(
        &landing(),
        "citation.from",
        json!({ "path": "src/land.rs" }),
    );
    assert_eq!(told(&output), [HEADED, REFUSED, NOTED]);
    let titles: Vec<&Value> = output["citations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|citation| &citation["title"])
        .collect();
    assert_eq!(titles, ["Landing", "Refuse a stale review", "Notes"]);
    assert_eq!(output["path"], "src/land.rs");
    assert_eq!(output["not_analysed"], Value::Null);
}

#[test]
fn a_list_names_every_citation_every_broken_one_and_every_uncited_section() {
    let repo = landing().with_file(HEAD, "docs/z.md", "# Zed\n").with_file(
        HEAD,
        "a.rs",
        "// docs/landing.md#gone\nfn a() {} // docs/gone.md#x\n",
    );
    let output = call(&repo, "citation.list", json!({}));
    assert_eq!(
        told(&output),
        [
            "a.rs:1 docs/landing.md#gone function a 1-2: ",
            "a.rs:2 docs/gone.md#x function a 1-2: ",
            HEADED,
            REFUSED,
            NOTED,
        ]
    );
    let broken: Vec<&Value> = output["citations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|citation| &citation["broken"])
        .collect();
    assert_eq!(
        broken,
        [
            &json!("heading-missing"),
            &json!("document-missing"),
            &Value::Null,
            &Value::Null,
            &Value::Null
        ]
    );
    assert_eq!(output["citations"][0]["title"], Value::Null);
    // The heading `!?` has no slug, so no citation could name it.
    let section = |document: &str, heading: &str, title: &str, start: u32, end: u32| {
        json!({
            "document": document, "heading": heading, "title": title,
            "lines": { "start": start, "end": end }
        })
    };
    assert_eq!(
        output["uncited"],
        json!([
            section("docs/landing.md", "example", "Example", 5, 6),
            section("docs/landing.md", "notes", "Notes", 7, 8),
            section("docs/z.md", "zed", "Zed", 1, 1),
        ])
    );
}

#[test]
fn an_older_revision_answers_for_itself() {
    let old = "2222222222222222222222222222222222222222";
    let repo = landing()
        .with_rev("v1", old)
        .with_file(old, "docs/landing.md", "# Old\n")
        .with_file(old, "src/old.rs", "// docs/landing.md#old\nfn old() {}\n");
    let at = |op, mut input: Value| {
        input["at"] = json!("v1");
        call(&repo, op, input)
    };
    let cited = ["src/old.rs:1 docs/landing.md#old function old 1-2: "];
    for output in [
        at("citation.to", json!({ "target": "docs/landing.md" })),
        at("citation.from", json!({ "path": "src/old.rs" })),
        at("citation.list", json!({})),
    ] {
        assert_eq!(told(&output), cited);
        assert_eq!(output["revision"], old);
    }
    let now = call(&repo, "citation.list", json!({}));
    assert_eq!(told(&now), [HEADED, REFUSED, NOTED]);
}

#[test]
fn markdown_files_and_other_paths_cite_nothing() {
    let repo = repo(&[
        (
            "docs/a.md",
            "# A\n\nSee [b](docs/b.md#b) and docs/b.md#b.\n",
        ),
        ("docs/b.md", "# B\n"),
        (
            "a.rs",
            "// README.md#top\n// rdm:src/docs/b.md#b\n// ./docs/b.md#b\n\
             const A: &str = \"docs/b.md#b\";\n",
        ),
        ("README.md", "# Top\n"),
    ]);
    let output = call(&repo, "citation.list", json!({}));
    assert_eq!(told(&output), [""; 0]);
    // Nor is a markdown file reported as one rdm could not read.
    assert_eq!(output["not_analysed"], json!([]));
    let from = call(&repo, "citation.from", json!({ "path": "docs/a.md" }));
    assert_eq!(from["not_analysed"], "markdown");
}

#[test]
fn the_configured_glob_says_what_can_be_cited() {
    let repo = repo(&[
        ("docs/a.md", "# A\n"),
        ("specs/b.md", "# B\n"),
        ("specs/c.txt", "# C\n"),
        (
            "a.rs",
            "// docs/a.md#a\n\n// specs/c.txt#c\n\n// specs/b.md#b\nfn a() {}\n",
        ),
    ]);
    let list = |config: &str| {
        call_with(
            config,
            Languages::shipped(),
            &repo,
            "citation.list",
            json!({}),
        )
        .unwrap()
        .output
    };
    let whole = list("[citations]\ndocuments = \"specs/\"\n");
    assert_eq!(whole["documents"], "specs/");
    assert_eq!(told(&whole), ["a.rs:5 specs/b.md#b function a 5-6: "]);
    let own = list(
        "[citations]\ndocuments = \"docs/*.md\"\n\
         [projects.demo.citations]\ndocuments = \"specs/*.md\"\n",
    );
    assert_eq!(own["documents"], "specs/*.md");
    assert_eq!(told(&own), told(&whole));
}

#[test]
fn what_was_not_analysed_is_counted_by_reason_and_extension() {
    let large = format!("// docs/a.md#a\n{}", " ".repeat(1024 * 1024));
    let repo = repo(&[
        ("docs/a.md", "# A\n"),
        ("a.rs", "// docs/a.md#a\n"),
        ("large.rs", &large),
        // Without a possible citation the size does not matter.
        ("large_too.rs", &" ".repeat(2 * 1024 * 1024)),
        ("tool.py", "# docs/a.md#a\n"),
        ("deep/other.PY", ""),
        ("Makefile", ""),
        ("rdm/linked.rs", "// docs/a.md#a\n"),
    ])
    .with_bytes(HEAD, "bytes.rs", b"// docs/a.md#a \xff\n")
    .with_symlink(HEAD, "link.rs", "a.rs")
    .with_object_kind(HEAD, "vendor/lib", SourceObjectKind::Gitlink);

    let list = call(&repo, "citation.list", json!({}));
    assert_eq!(
        list["not_analysed"],
        json!([
            { "reason": "no-language", "extension": null, "count": 1, "paths": ["Makefile"] },
            { "reason": "no-language", "extension": "py", "count": 2,
              "paths": ["deep/other.PY", "tool.py"] },
            { "reason": "not-text", "extension": "rs", "count": 1, "paths": ["bytes.rs"] },
            { "reason": "too-large", "extension": "rs", "count": 1, "paths": ["large.rs"] },
        ])
    );
    assert_eq!(told(&list).len(), 2, "{list}");
    let to = call(&repo, "citation.to", json!({ "target": "docs/a.md" }));
    let mut counted = list["not_analysed"].clone();
    for group in counted.as_array_mut().unwrap() {
        group.as_object_mut().unwrap().remove("paths");
    }
    assert_eq!(to["not_analysed"], counted);
    for (path, reason) in [
        ("tool.py", "no-language"),
        ("bytes.rs", "not-text"),
        ("large.rs", "too-large"),
    ] {
        let from = call(&repo, "citation.from", json!({ "path": path }));
        assert_eq!(from["not_analysed"], reason, "{path}");
        assert_eq!(from["citations"], json!([]), "{path}");
    }
}

/// What such a file cites is not known, whatever its text is.
#[test]
fn a_file_whose_name_is_not_utf8_is_counted_with_its_reason() {
    let [odd, other] = NOT_UTF8.map(|byte| format!("{byte}.rs"));
    let cites = "// docs/a.md#a\n";
    let files = [("docs/a.md", "# A\n"), (&odd, cites), (&other, cites)];
    let group = |count: usize| {
        let paths = vec!["\u{fffd}.rs"; count];
        json!([{ "reason": "name-not-text", "extension": "rs", "count": count, "paths": paths }])
    };
    for (files, cited) in [
        (&files[..2], [""; 0].as_slice()),
        (&files, &[]),
        // One has the name the other reads as.
        (
            &[files[0], ("\u{fffd}.rs", cites), files[1], files[2]],
            &["\u{fffd}.rs:1 docs/a.md#a file \u{fffd}.rs 1-1: "],
        ),
    ] {
        let list = call(&repo(files), "citation.list", json!({}));
        assert_eq!(told(&list), cited);
        let counted = files.len() - 1 - cited.len();
        assert_eq!(list["not_analysed"], group(counted));
    }
    let from = json!({ "path": "\u{fffd}.rs" });
    let from = call(&repo(&files), "citation.from", from);
    assert_eq!(from["not_analysed"], "name-not-text");
}

#[test]
fn a_file_too_complex_to_parse_leaves_the_others_answered() {
    let brackets = format!("// docs/a.md#a\n{}", "(".repeat(20_000));
    let repo = repo(&[
        ("docs/a.md", "# A\n"),
        ("a.rs", "// docs/a.md#a\n"),
        ("brackets.rs", &brackets),
        ("c.rs", "// docs/a.md#a\n"),
    ]);
    let cited = [
        "a.rs:1 docs/a.md#a file a.rs 1-1: ",
        "c.rs:1 docs/a.md#a file c.rs 1-1: ",
    ];
    let to = call(&repo, "citation.to", json!({ "target": "docs/a.md#a" }));
    assert_eq!(told(&to), cited);
    assert_eq!(
        to["not_analysed"],
        json!([{ "reason": "too-complex", "extension": "rs", "count": 1 }])
    );
    let list = call(&repo, "citation.list", json!({}));
    assert_eq!(told(&list), cited);
    assert_eq!(list["not_analysed"][0]["paths"], json!(["brackets.rs"]));
    let from = call(&repo, "citation.from", json!({ "path": "brackets.rs" }));
    assert_eq!(from["not_analysed"], "too-complex");
    assert_eq!(from["citations"], json!([]));
}

// A thousand short lines that share one long text, or name one deep item,
// would each repeat it in the answer.
#[test]
fn a_file_whose_citations_come_to_too_much_is_reported_and_not_cut_short() {
    let lines = |count: usize| {
        (0..count)
            .map(|at| format!("// docs/a.md#h{at}\n"))
            .collect::<String>()
    };
    let shared = format!("{}// {}\n", lines(1000), "long ".repeat(1000));
    let long = "m".repeat(200);
    let named = format!(
        "{}{}{}",
        format!("mod {long} {{\n").repeat(30),
        lines(1000),
        "}".repeat(30)
    );
    let ordinary = format!("{}// Of all of them.\n", lines(1000));
    let repo = repo(&[
        ("docs/a.md", "# A\n"),
        ("named.rs", &named),
        ("ordinary.rs", &ordinary),
        ("shared.rs", &shared),
    ]);
    let list = call(&repo, "citation.list", json!({}));
    assert_eq!(told(&list).len(), 1000);
    assert_eq!(list["citations"][999]["text"], "Of all of them.");
    assert_eq!(
        list["not_analysed"],
        json!([{
            "reason": "too-many-citations", "extension": "rs", "count": 2,
            "paths": ["named.rs", "shared.rs"]
        }])
    );
    // Whatever is asked for: a file's own citations decide.
    for (target, found) in [("docs/a.md#h7", 1), ("docs/a.md#none", 0)] {
        let to = call(&repo, "citation.to", json!({ "target": target }));
        assert_eq!(told(&to).len(), found, "{target}");
        assert_eq!(to["not_analysed"][0]["count"], 2, "{target}");
    }
    let from = call(&repo, "citation.from", json!({ "path": "shared.rs" }));
    assert_eq!(from["not_analysed"], "too-many-citations");
    assert_eq!(from["citations"], json!([]));
}

#[test]
fn a_long_heading_is_cut() {
    let words = "é ".repeat(200);
    let slug = "é-".repeat(200);
    let repo = repo(&[
        ("docs/a.md", &format!("# {words}end\n\n## {words}other\n")),
        ("a.rs", &format!("// docs/a.md#{slug}end\n")),
    ]);
    let list = call(&repo, "citation.list", json!({}));
    let cut = format!("{}…", &words[..words.len() / 2]);
    assert_eq!(list["citations"][0]["title"], cut);
    assert_eq!(list["uncited"][0]["title"], cut);
}

#[test]
fn a_file_read_in_part_is_listed_with_what_was_found_in_it() {
    let repo = repo(&[
        ("docs/a.md", "# A\n"),
        (
            "a.rs",
            "// docs/a.md#a\nfn a() {}\n\nfn b() {\n    let = ;\n}\n",
        ),
    ]);
    for (op, input) in [
        ("citation.to", json!({ "target": "docs/a.md#a" })),
        ("citation.from", json!({ "path": "a.rs" })),
        ("citation.list", json!({})),
    ] {
        let output = call(&repo, op, input);
        assert_eq!(
            told(&output),
            ["a.rs:1 docs/a.md#a function a 1-2: "],
            "{op}"
        );
        assert_eq!(
            output["partly_parsed"],
            json!([{ "path": "a.rs", "line": 5 }]),
            "{op}"
        );
    }
}

#[test]
fn a_missing_target_is_answered_with_a_warning() {
    let repo = repo(&[
        ("docs/a.md", "# A\n"),
        ("a.rs", "// docs/a.md#gone, docs/gone.md#x\nfn a() {}\n"),
    ])
    .with_symlink(HEAD, "docs/link.md", "a.md");
    let to = |target: &str| {
        let input = json!({ "target": target });
        call_with("", Languages::shipped(), &repo, "citation.to", input).unwrap()
    };
    let heading = to("docs/a.md#gone");
    assert_eq!(
        told(&heading.output),
        ["a.rs:1 docs/a.md#gone function a 1-2: "]
    );
    assert_eq!(heading.output["target"]["broken"], "heading-missing");
    assert_eq!(heading.warnings.len(), 1);
    for named in ["`docs/a.md`", "`gone`"] {
        assert!(
            heading.warnings[0].contains(named),
            "{:?}",
            heading.warnings
        );
    }
    for (target, named) in [
        ("docs/gone.md#x", "`docs/gone.md`"),
        ("docs/gone.md", "`docs/gone.md`"),
        ("docs/link.md", "`docs/link.md`"),
    ] {
        let missing = to(target);
        assert_eq!(missing.output["target"]["broken"], "document-missing");
        assert!(missing.warnings[0].contains(named), "{target}");
    }
    assert_eq!(told(&to("docs/gone.md").output).len(), 1);
    assert_eq!(to("docs/a.md#a").warnings, [""; 0]);
}

#[test]
fn a_sentence_about_a_name_writes_out_what_steers_a_terminal() {
    let repo = repo(&[
        // Parsed only because it may hold a citation, which is none.
        (
            "src/part\u{1b}\n.rs",
            "const A: &str = \"docs/a.md#a\";\nfn (\n",
        ),
        ("src/tool\u{1b}\n.py", ""),
    ]);
    let from = |path: &str| {
        let output = call(&repo, "citation.from", json!({ "path": path }));
        display::from(&output).unwrap().text(&NoSpell)
    };
    let to = |target: &str| {
        let output = call(&repo, "citation.to", json!({ "target": target }));
        display::to(&output).unwrap().text(&NoSpell)
    };
    for (text, sentences) in [
        (
            from("src/part\u{1b}\n.rs"),
            &[
                "src/part\\u{1b}\\n.rs cites no document.",
                "src/part\\u{1b}\\n.rs was read in part: its line 2 is not understood, so what \
                 is there may be missing or misplaced.",
            ][..],
        ),
        (
            from("src/tool\u{1b}\n.py"),
            &["src/tool\\u{1b}\\n.py was not analysed: no language definition."],
        ),
        (
            to("docs/a\u{1b}\n.md"),
            &["No code comment cites docs/a\\u{1b}\\n.md."],
        ),
        (
            to("docs/a\u{1b}\n.md#b\u{1b}\nc"),
            &["No code comment cites docs/a\\u{1b}\\n.md#b\\u{1b}\\nc."],
        ),
    ] {
        for sentence in sentences {
            assert!(text.lines().any(|line| line == *sentence), "{text:?}");
        }
        assert!(!text.contains('\u{1b}'), "{text:?}");
    }
}

#[test]
fn a_warning_and_a_refusal_write_out_what_steers_a_terminal() {
    let repo = repo(&[("docs/a\u{1b}c.md", "# A\n")]).with_symlink(HEAD, "src/l\u{1b}c.rs", "a.rs");
    for (target, names) in [
        ("docs/gone\u{1b}c.md", &["`docs/gone\\u{1b}c.md`"][..]),
        (
            "docs/a\u{1b}c.md#go\u{1b}ne",
            &["`docs/a\\u{1b}c.md`", "`go\\u{1b}ne`"],
        ),
    ] {
        let input = json!({ "target": target });
        let answer = call_with("", Languages::shipped(), &repo, "citation.to", input).unwrap();
        assert_eq!(answer.warnings.len(), 1);
        let warning = &answer.warnings[0];
        assert!(!warning.contains('\u{1b}'), "{warning:?}");
        for name in names {
            assert!(warning.contains(name), "{warning:?}");
        }
    }
    for (path, code, name) in [
        (
            "src/gone\u{1b}c.rs",
            "citations.file-missing",
            "`src/gone\\u{1b}c.rs`",
        ),
        (
            "src/l\u{1b}c.rs",
            "citations.not-a-file",
            "`src/l\\u{1b}c.rs`",
        ),
    ] {
        let err = refusal(&repo, "citation.from", json!({ "path": path }));
        assert_eq!(err.code, code);
        assert!(!err.message.contains('\u{1b}'), "{err:?}");
        assert!(err.message.contains(name), "{err:?}");
    }
}

#[test]
fn a_question_that_has_no_answer_is_refused() {
    let repo = landing()
        .with_symlink(HEAD, "src/link.rs", "land.rs")
        .with_object_kind(HEAD, "vendor/lib", SourceObjectKind::Gitlink);
    let target = |target: &str| ("citation.to", json!({ "target": target }));
    let path = |path: &str| ("citation.from", json!({ "path": path }));
    for ((op, input), code, class) in [
        (
            target("README.md"),
            "not-a-document",
            ErrorClass::InvalidInput,
        ),
        (
            target("docs/a.txt"),
            "not-a-document",
            ErrorClass::InvalidInput,
        ),
        (
            target("docs/a.md/"),
            "not-a-document",
            ErrorClass::InvalidInput,
        ),
        (
            target("docs/landing.md#"),
            "invalid-path",
            ErrorClass::InvalidInput,
        ),
        (
            target("/docs/landing.md"),
            "invalid-path",
            ErrorClass::InvalidInput,
        ),
        (target("#x"), "invalid-path", ErrorClass::InvalidInput),
        (path("src/gone.rs"), "file-missing", ErrorClass::NotFound),
        (path("src/land.rs/"), "file-missing", ErrorClass::NotFound),
        (path("src"), "not-a-file", ErrorClass::InvalidInput),
        (path("src/"), "not-a-file", ErrorClass::InvalidInput),
        (path("src/link.rs"), "not-a-file", ErrorClass::InvalidInput),
        (path("vendor/lib"), "not-a-file", ErrorClass::InvalidInput),
        (path("../land.rs"), "invalid-path", ErrorClass::InvalidInput),
        (
            ("citation.list", json!({ "at": "v9" })),
            "revision-missing",
            ErrorClass::NotFound,
        ),
        (
            ("citation.list", json!({ "project": "nope" })),
            "project-not-found",
            ErrorClass::NotFound,
        ),
    ] {
        let err = refusal(&repo, op, input.clone());
        assert_eq!(err.code, format!("citations.{code}"), "{op} {input}");
        assert_eq!(err.class, class, "{op} {input}");
    }
    let config = "[citations]\ndocuments = \"docs[\"\n";
    let err = call_with(
        config,
        Languages::shipped(),
        &repo,
        "citation.list",
        json!({}),
    );
    assert_eq!(err.unwrap_err().code, "citations.invalid-location");
}

#[test]
fn without_a_source_repository_every_lookup_is_refused_with_the_reason() {
    let reason = Err("nothing was configured".to_string());
    for (op, input) in [
        ("citation.to", json!({ "target": "docs/a.md" })),
        ("citation.from", json!({ "path": "a.rs" })),
        ("citation.list", json!({})),
    ] {
        let workspace = Workspace {
            source: RepoPorts {
                location: Some(&reason),
                ..RepoPorts::default()
            },
            ..Workspace::default()
        };
        let mut store = store("");
        let err = call_over(&mut store, Languages::shipped(), workspace, op, input).unwrap_err();
        assert_eq!(err.code, "citations.no-source-repo", "{op}");
        assert_eq!(err.class, ErrorClass::Refused, "{op}");
        assert!(err.message.contains("nothing was configured"), "{err}");
    }
}
