//! `tour.show` over two revisions of a source repository held in memory.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use rdm_ext_citations::diff::{Changes, Side};
use rdm_ext_citations::json::Reason;
use rdm_ext_citations::language::Languages;
use rdm_ext_citations::tour_display;
use rdm_ext_citations::tour_json::{AtHead, List, RunJson, SectionRefJson, TourJson};
use rdm_host::{ErrorClass, ExtensionError, NoSpell, Workspace};
use rdm_kernel::source::{MemorySourceRepo, SourceObjectKind};
use serde_json::{Value, json};
use support::{Answer, BASE, FORK, HEAD, Tour, call_over, page, python, store};

/// `files` as [`Tour::new`] takes them.
fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
    let files = files.iter();
    files.map(|(path, text)| (&path[..], &text[..])).collect()
}

fn section(document: &str, heading: Option<&str>) -> String {
    format!("{document}#{}", heading.unwrap_or("(above)"))
}

fn runs(runs: &[RunJson]) -> String {
    let runs: Vec<String> = runs
        .iter()
        .map(|run| {
            let sign = if run.side == Side::Base { '-' } else { '+' };
            let item = run.item.as_deref().map(|item| format!(" in {item}"));
            let item = item.unwrap_or_default();
            format!("{sign}{}-{}{item}", run.start, run.end)
        })
        .collect();
    runs.join(", ")
}

/// A line per stop, and beneath it one per change of its text and per code.
fn stops(tour: &Value) -> Vec<String> {
    let tour: TourJson = serde_json::from_value(tour.clone()).unwrap();
    let mut told = Vec::new();
    for stop in &tour.stops {
        let name = section(&stop.document, stop.heading.as_deref());
        let status = serde_json::to_value(stop.status).unwrap();
        told.push(format!("{name} {}", status.as_str().unwrap()));
        if !stop.text_changes.is_empty() {
            told.push(format!("  text: {}", runs(&stop.text_changes)));
        }
        for code in &stop.code {
            let mut line = format!("  {} {}: ", code.covers.kind, code.covers.name);
            match code.at_head {
                AtHead::There => assert_eq!(code.side, Side::Head),
                AtHead::Gone => line = format!("  gone{line}"),
                AtHead::Unknown => line = format!("  at the base{line}"),
            }
            line += &runs(&code.changes);
            if let Some(SectionRefJson { document, heading }) = &code.shown_at {
                line += &format!("at {}", section(document, heading.as_deref()));
            }
            if code.narrower_lines > 0 {
                line += &format!(" ({} nearer)", code.narrower_lines);
            }
            told.push(line);
        }
    }
    told
}

/// A line per item no citation explains.
fn unexplained(tour: &Value) -> Vec<String> {
    let tour: TourJson = serde_json::from_value(tour.clone()).unwrap();
    let mut told = Vec::new();
    for file in &tour.not_explained.code {
        for found in &file.items {
            let item = found.item.as_ref();
            let item = item.map_or("(between)", |item| item.name.as_str());
            told.push(format!("{} {item}: {}", file.path, runs(&found.changes)));
        }
    }
    told
}

const LANDING: &str = "\
Intro.

# Landing

About landing.

## Refuse

Stale ones.

## Notes
";

const LAND: &str = "\
// docs/landing.md#refuse
// Compares the heads.
fn refuse() {
    1;
}

fn other() {
    1;
}
";

#[test]
fn a_change_is_at_the_section_its_code_cites() {
    let base = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    let head = [
        ("docs/landing.md", LANDING),
        ("src/land.rs", &LAND.replace("1;", "2;")),
    ];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        output,
        json!({
            "base": BASE, "head": HEAD, "note": null,
            "documents": "docs/**/*.md", "links_note": null,
            "stops": [{
                "document": "docs/landing.md", "heading": "refuse", "title": "Refuse",
                "status": "unchanged",
                "lines": { "start": 7, "end": 10 },
                "text": "## Refuse\n\nStale ones.\n\n",
                "subsections": [], "text_changes": [],
                "code": [{
                    "path": "src/land.rs", "side": "head", "at_head": "there",
                    "covers": {
                        "kind": "function", "name": "refuse", "lines": { "start": 1, "end": 5 }
                    },
                    "citations": [{ "line": 1, "text": "Compares the heads." }],
                    "changes": [
                        {
                            "side": "base", "start": 4, "end": 4, "item": null,
                            "text": "    1;\n", "no_newline": false
                        },
                        {
                            "side": "head", "start": 4, "end": 4, "item": null,
                            "text": "    2;\n", "no_newline": false
                        }
                    ],
                    "shown_at": null, "narrower_lines": 0
                }],
                "linked_from": []
            }],
            "not_explained": {
                "code": [{
                    "path": "src/land.rs",
                    "items": [
                        {
                            "item": {
                                "kind": "function", "name": "other",
                                "lines": { "start": 7, "end": 9 }
                            },
                            "side": "base",
                            "changes": [{
                                "side": "base", "start": 8, "end": 8, "item": null,
                                "text": "    1;\n", "no_newline": false
                            }]
                        },
                        {
                            "item": {
                                "kind": "function", "name": "other",
                                "lines": { "start": 7, "end": 9 }
                            },
                            "side": "head",
                            "changes": [{
                                "side": "head", "start": 8, "end": 8, "item": null,
                                "text": "    2;\n", "no_newline": false
                            }]
                        }
                    ]
                }],
                "not_analysed": [], "whole_files": [], "broken": [], "sections": [],
                "file_citations": [], "partly_parsed": [], "skipped": []
            },
            "omitted": {
                "files": 0, "lines": 0, "sections": 0, "undiffed": [], "unlisted": []
            }
        })
    );
}

#[test]
fn stops_are_in_the_order_of_the_documents() {
    let code = |body: &str| {
        format!(
            "// docs/b.md#one\nfn a() {{ {body} }}\n\
             // docs/a.md#two\nfn b() {{ {body} }}\n\
             // docs/a.md#one\nfn c() {{ {body} }}\n"
        )
    };
    let documents = [("docs/a.md", "# One\n# Two\n"), ("docs/b.md", "# One\n")];
    let (was, is) = (code("1"), code("2"));
    let at = |code| [documents[0], documents[1], ("a.rs", code)];
    let output = Tour::new(&at(&was), &at(&is)).show();
    assert_eq!(
        stops(&output),
        [
            "docs/a.md#one unchanged",
            "  function c: -6-6, +6-6",
            "docs/a.md#two unchanged",
            "  function b: -4-4, +4-4",
            "docs/b.md#one unchanged",
            "  function a: -2-2, +2-2",
        ]
    );
}

#[test]
fn a_section_removed_or_renamed_keeps_its_place() {
    let base = "intro\n# One\n## Old\nx\n# Gone\n# Last\n";
    let head = "intro 2\n# One\n## New\nx\n# Last\n";
    let code = "// docs/a.md#gone\nfn a() {}\n";
    let tour = Tour::new(
        &[("docs/a.md", base), ("a.rs", code)],
        &[("docs/a.md", head)],
    );
    let output = tour.show();
    assert_eq!(
        stops(&output),
        [
            "docs/a.md#(above) changed",
            "  text: -1-1, +1-1",
            "docs/a.md#old removed",
            "  text: -3-3",
            "docs/a.md#gone removed",
            "  text: -5-5",
            "  gone  function a: -1-2",
            "docs/a.md#new added",
            "  text: +3-3",
        ]
    );
    let removed = &output["stops"][2];
    assert_eq!(removed["text"], "# Gone\n");
    assert_eq!(removed["lines"], json!({ "start": 5, "end": 5 }));
    // Its own code went with it, and nothing cites the others.
    let sections = output["not_explained"]["sections"].as_array().unwrap();
    let headings: Vec<&Value> = sections.iter().map(|section| &section["heading"]).collect();
    assert_eq!(
        json!(headings),
        json!([null, "old", "new"]),
        "{sections:#?}"
    );
}

/// Only a head that was read whole says that it no longer has some code.
#[test]
fn code_is_gone_only_when_the_head_is_known_not_to_have_it() {
    let other = "fn other() {\n    1;\n}\n";
    let broken = format!("{other}fn (\n");
    let long = format!("{other}// {}\n", "x".repeat(1024 * 1024));
    let base = Tour::new(&[("src/land.rs", LAND)], &[("docs/landing.md", LANDING)]).repo;
    let base = base.with_file(BASE, "docs/landing.md", LANDING);
    let at_head = |text: &str| base.clone().with_file(HEAD, "src/land.rs", text);
    for (what, repo, gone) in [
        ("no such file", base.clone(), true),
        ("no such item", at_head(other), true),
        ("a syntax error", at_head(&broken), false),
        ("over 1 MiB", at_head(&long), false),
        (
            "not UTF-8",
            base.clone().with_bytes(HEAD, "src/land.rs", b"// \xe9\n"),
            false,
        ),
        (
            "a symlink in its place",
            base.clone().with_symlink(HEAD, "src/land.rs", "x.rs"),
            true,
        ),
    ] {
        let tour = Tour::of(repo);
        let output = tour.show();
        let mark = if gone { "gone" } else { "at the base" };
        let told = stops(&output);
        assert_eq!(told[0], "docs/landing.md#refuse unchanged", "{what}");
        assert!(
            told[1].starts_with(&format!("  {mark}  function refuse: -1-5")),
            "{what}: {told:?}"
        );
        assert_eq!(output["stops"][0]["code"][0]["side"], "base", "{what}");
        for shown in [text(&output), page(&tour)] {
            let said = |words: &str| shown.contains(&format!("function refuse (1-5){words}"));
            assert_eq!(said(", gone at the head"), gone, "{what}: {shown}");
            assert_eq!(said(", as the base has it"), !gone, "{what}: {shown}");
        }
    }
}

#[test]
fn a_document_added_or_removed_is_a_stop_per_section() {
    let one = [("docs/a.md", "# One\nx\n## Two\ny\n")];
    let added = Tour::new(&[], &one).show();
    assert_eq!(
        stops(&added),
        [
            "docs/a.md#one added",
            "  text: +1-2",
            "docs/a.md#two added",
            "  text: +3-4",
        ]
    );
    assert_eq!(added["stops"][0]["text"], "# One\nx\n");
    assert_eq!(
        added["stops"][0]["subsections"],
        json!([{ "heading": "two", "title": "Two" }])
    );
    let removed = Tour::new(&one, &[]).show();
    assert_eq!(removed["stops"][1]["status"], "removed");
    assert_eq!(removed["stops"][1]["text"], "## Two\ny\n");
}

#[test]
fn changed_lines_are_shown_once_where_sections_share_the_code() {
    let code = |body: &str| {
        format!(
            "// docs/landing.md#notes\n\
             //\n\
             // docs/landing.md#refuse\n\
             // Both.\n\
             fn refuse() {{\n    {body};\n}}\n"
        )
    };
    let base = [("docs/landing.md", LANDING), ("a.rs", &code("1"))];
    let head = [("docs/landing.md", LANDING), ("a.rs", &code("2"))];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        stops(&output),
        [
            "docs/landing.md#refuse unchanged",
            "  function refuse: -6-6, +6-6",
            "docs/landing.md#notes unchanged",
            "  function refuse: at docs/landing.md#refuse",
        ]
    );
}

#[test]
fn a_nearer_citation_takes_its_lines_from_the_one_around_it() {
    let code = |body: &str| {
        format!(
            "// docs/landing.md#landing\n\
             mod land {{\n\
             \x20   // docs/landing.md#refuse\n\
             \x20   fn refuse() {{ {body} }}\n\
             \x20   fn other() {{ {body} }}\n\
             }}\n"
        )
    };
    let base = [("docs/landing.md", LANDING), ("a.rs", &code("1"))];
    let head = [("docs/landing.md", LANDING), ("a.rs", &code("2"))];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        stops(&output),
        [
            "docs/landing.md#landing unchanged",
            "  module land: -5-5, +5-5 (2 nearer)",
            "docs/landing.md#refuse unchanged",
            "  function land::refuse: -4-4, +4-4",
        ]
    );
}

#[test]
fn a_citation_of_the_whole_file_names_the_item_of_each_change() {
    let code = |body: &str| {
        format!(
            "//! docs/landing.md#landing\n\nconst A: u8 = {body};\nfn refuse() {{\n    {body};\n}}\n"
        )
    };
    let base = [("docs/landing.md", LANDING), ("a.rs", &code("1"))];
    let more = format!("{}// {}\n", code("2"), "between");
    let head = [("docs/landing.md", LANDING), ("a.rs", &more)];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        stops(&output),
        [
            "docs/landing.md#landing unchanged",
            "  file a.rs: -3-3 in A, +3-3 in A, -5-5 in refuse, +5-5 in refuse, +7-7",
        ]
    );
    assert_eq!(
        output["not_explained"]["file_citations"],
        json!([{
            "path": "a.rs", "lines": 5,
            "sections": [{ "document": "docs/landing.md", "heading": "landing" }]
        }])
    );
    assert_eq!(unexplained(&output), [""; 0]);
}

#[test]
fn a_section_changed_without_the_code_citing_it_is_listed_with_that_code() {
    let head = LANDING.replace("Stale ones.", "Late ones.");
    let base = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    let head = [
        ("docs/landing.md", head.as_str()),
        (
            "src/land.rs",
            &LAND.replace("other() {\n    1", "other() {\n    2"),
        ),
    ];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        output["not_explained"]["sections"],
        json!([{
            "document": "docs/landing.md", "heading": "refuse", "title": "Refuse",
            "citations": [{
                "path": "src/land.rs", "line": 1,
                "covers": {
                    "kind": "function", "name": "refuse", "lines": { "start": 1, "end": 5 }
                }
            }]
        }])
    );
    assert_eq!(
        stops(&output),
        ["docs/landing.md#refuse changed", "  text: -9-9, +9-9"]
    );
}

#[test]
fn every_broken_citation_is_listed_with_whether_the_change_broke_it() {
    let code = "// docs/a.md#gone\nfn a() {}\n// docs/a.md#never\nfn b() {}\n";
    let base = [("docs/a.md", "# Gone\n# Here\n"), ("a.rs", code)];
    let head = [("docs/a.md", "# Here\n"), ("a.rs", code)];
    let output = Tour::new(&base, &head).show();
    let broken: Vec<_> = output["not_explained"]["broken"]
        .as_array()
        .unwrap()
        .iter()
        .map(|broken| {
            (
                &broken["heading"],
                &broken["broken"],
                &broken["by_this_range"],
            )
        })
        .collect();
    let missing = json!("heading-missing");
    assert_eq!(
        broken,
        [
            (&json!("gone"), &missing, &json!(true)),
            (&json!("never"), &missing, &json!(false)),
        ]
    );
}

#[test]
fn a_file_that_changed_as_a_whole_is_listed_without_a_line() {
    let repo = support::repo(&[
        ("new.rs", "fn a() {}\n"),
        ("twice-1.txt", "same\n"),
        ("twice-2.txt", "same\n"),
        ("empty.txt", ""),
    ])
    .with_rev(BASE, BASE)
    .with_file(BASE, "old.rs", "fn a() {}\n")
    .with_file(BASE, "once.txt", "same\n")
    .with_file(BASE, "none.txt", "")
    .with_bytes(BASE, "a.png", b"\0a")
    .with_bytes(HEAD, "a.png", b"\0b")
    .with_object_kind(HEAD, "vendored", SourceObjectKind::Gitlink);
    let output = Tour::of(repo).show();
    let whole: Vec<String> = output["not_explained"]["whole_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let text = |key: &str| file[key].as_str().unwrap_or("-").to_string();
            format!("{} {} {}", text("path"), text("change"), text("from"))
        })
        .collect();
    assert_eq!(
        whole,
        [
            "a.png binary -",
            "empty.txt empty -",
            "new.rs moved old.rs",
            "none.txt empty -",
            "vendored unknown -",
        ]
    );
    // Which of the two copies is the one that moved cannot be told.
    let not_analysed: Vec<&Value> = output["not_explained"]["not_analysed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| &file["path"])
        .collect();
    assert_eq!(
        json!(not_analysed),
        json!(["once.txt", "twice-1.txt", "twice-2.txt"])
    );
}

#[test]
fn a_change_of_a_file_not_analysed_is_listed_with_the_reason_and_no_text() {
    let repo = support::repo(&[("notes.txt", "a\nb"), ("other.md", "# New\n")])
        .with_rev(BASE, BASE)
        .with_file(BASE, "notes.txt", "a\n")
        .with_symlink(HEAD, "link.rs", "notes.txt")
        .with_file(BASE, "link.rs", "fn a() {}\n")
        .with_bytes(HEAD, "latin.rs", b"// \xe9\n");
    let output = Tour::of(repo).show();
    let told: Vec<String> = output["not_explained"]["not_analysed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let changes: Vec<RunJson> = serde_json::from_value(file["changes"].clone()).unwrap();
            assert!(changes.iter().all(|run| run.text.is_none()));
            let text = |key: &str| file[key].as_str().unwrap().to_string();
            format!("{} {}: {}", text("path"), text("reason"), runs(&changes))
        })
        .collect();
    assert_eq!(
        told,
        [
            "latin.rs not-text: +1-1",
            "link.rs symlink: +1-1",
            "notes.txt no-language: +2-2",
            "other.md markdown: +1-1",
        ]
    );
    assert_eq!(unexplained(&output), ["link.rs a: -1-1"]);
    let runs = &output["not_explained"]["not_analysed"][2]["changes"];
    assert_eq!(runs[0]["no_newline"], true);
    assert_eq!(
        output["not_explained"]["skipped"],
        json!([
            { "reason": "no-language", "extension": "txt", "count": 1 },
            { "reason": "not-text", "extension": "rs", "count": 1 }
        ])
    );
}

#[test]
fn a_changed_document_too_large_or_not_text_is_not_analysed() {
    let long = |text: &str| format!("# Long\n{text}\n{}", "x".repeat(MIB));
    let latin = |text: &[u8]| [b"# Latin\n\xe9\n", text].concat();
    let citing = "// docs/long.md#long\nfn a() { 1 }\n";
    let repo = support::repo(&[
        ("docs/long.md", &long("b")),
        ("a.rs", &citing.replace("1", "2")),
    ])
    .with_rev(BASE, BASE)
    .with_file(BASE, "docs/long.md", &long("a"))
    .with_file(BASE, "a.rs", citing)
    .with_bytes(BASE, "docs/latin.md", &latin(b"a\n"))
    .with_bytes(HEAD, "docs/latin.md", &latin(b"a\nb\n"));
    let output = Tour::of(repo).show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    assert_eq!(
        not_analysed(&shown),
        [
            ("latin.md".to_string(), Reason::NotText, 1, true),
            ("long.md".to_string(), Reason::TooLarge, 2, true),
        ]
    );
    // The change may be in the section cited.
    assert_eq!(
        stops(&output),
        ["docs/long.md#long unknown", "  function a: -2-2, +2-2"]
    );
}

/// The search of the head for citations says nothing of a file without one, or
/// of what the base had.
#[test]
fn a_changed_file_read_in_part_is_listed_though_it_cites_nothing() {
    let whole = "fn a() {}\n";
    let base = [("base.rs", "fn a() {}\n\nfn (\n"), ("head.rs", whole)];
    let head = [("base.rs", whole), ("head.rs", "fn a() {}\nfn (\n")];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        output["not_explained"]["partly_parsed"],
        json!([{ "path": "base.rs", "line": 3 }, { "path": "head.rs", "line": 2 }])
    );
}

/// A listing need not say what names the content of a file.
#[test]
fn a_source_without_object_ids_has_the_same_tour() {
    let binary = b"\0same";
    let repo = support::repo(&[
        ("docs/landing.md", LANDING),
        ("src/land.rs", &LAND.replace("1;", "2;")),
        ("same.rs", LAND),
        ("empty.txt", ""),
    ])
    .with_rev(BASE, BASE)
    .with_file(BASE, "docs/landing.md", LANDING)
    .with_file(BASE, "src/land.rs", LAND)
    .with_file(BASE, "same.rs", LAND)
    .with_file(BASE, "empty.txt", "")
    .with_bytes(BASE, "same.png", binary)
    .with_bytes(HEAD, "same.png", binary)
    .with_symlink(BASE, "link", "same.rs")
    .with_symlink(HEAD, "link", "same.rs");
    let mut tour = Tour::of(repo);
    let with_ids = tour.show();
    assert_eq!(stops(&with_ids).len(), 2);
    assert_eq!(with_ids["not_explained"]["whole_files"], json!([]));
    tour.without_ids = true;
    assert_eq!(tour.show(), with_ids);
}

#[test]
fn the_plan_documents_linking_a_section_are_with_it() {
    let base = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    let head = [
        ("docs/landing.md", LANDING),
        ("src/land.rs", &LAND.replace("1;", "2;")),
    ];
    let mut tour = Tour::new(&base, &head);
    let pinned = format!("rdm:src/docs/landing.md@{BASE}#refuse");
    tour.notes = vec![
        (
            "a",
            format!(
                "---\ntitle: A\n---\n\n[one](rdm:src/docs/landing.md#refuse), [again]({pinned}), \
                 [notes](rdm:src/docs/landing.md#notes)\n"
            ),
        ),
        (
            "b",
            "---\ntitle: B\n---\n\n[whole](rdm:src/docs/landing.md) [lines](rdm:src/docs/landing.md#L7)\n".to_string(),
        ),
    ];
    let output = tour.show();
    assert_eq!(
        output["stops"][0]["linked_from"],
        json!([
            { "document": "note/a", "part": null, "link": "rdm:src/docs/landing.md#refuse" },
            { "document": "note/a", "part": null, "link": pinned }
        ])
    );

    // A document that cannot be read loses the links, not the tour.
    let whole = output;
    tour.notes.push(("c", "---\ntitle: [\n---\n".to_string()));
    let mut output = tour.show();
    let reason = output["links_note"].take();
    assert!(reason.as_str().is_some_and(|reason| !reason.is_empty()));
    assert_eq!(output["stops"][0]["linked_from"].take(), Value::Null);
    let mut whole = whole;
    whole["stops"][0]["linked_from"].take();
    assert_eq!(output, whole);
}

#[test]
fn a_text_the_output_has_no_room_for_is_left_out_and_counted() {
    let line = "x".repeat(900_000);
    let paths: Vec<String> = (0..5).map(|n| format!("docs/{n}.md")).collect();
    let texts: Vec<String> = (0..5).map(|n| format!("# H\n{n}{line}\n")).collect();
    let base: Vec<(&str, &str)> = paths.iter().map(|path| (path.as_str(), "# H\n")).collect();
    let head: Vec<(&str, &str)> = paths
        .iter()
        .zip(&texts)
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let tour = Tour::new(&base, &head);
    let answer = tour.answer(json!({}));
    // Two documents and their changes, then nothing the size of one.
    assert_eq!(
        answer.output["omitted"],
        json!({ "files": 0, "lines": 3, "sections": 3, "undiffed": [], "unlisted": [] })
    );
    let stops = answer.output["stops"].as_array().unwrap();
    let there: Vec<(bool, bool)> = stops
        .iter()
        .map(|stop| {
            assert_eq!(stop["text_changes"][0]["start"], 2);
            let text = |of: &Value| of["text"].is_string();
            (text(stop), text(&stop["text_changes"][0]))
        })
        .collect();
    assert_eq!(there[..2], [(true, true), (true, true)]);
    assert_eq!(there[2..], [(false, false); 3]);
    assert_eq!(answer.warnings.len(), 1);
    let said = "Too much changed to show whole: 3 changed lines and 3 sections are named";
    assert!(answer.warnings[0].contains(said), "{}", answer.warnings[0]);
    for shown in [text(&answer.output), page(&tour)] {
        assert_eq!(shown.matches(said).count(), 1);
        assert_eq!(shown.matches("Lines 1-2, too much to show.").count(), 3);
        assert_eq!(shown.matches("  (too much to show)").count(), 3);
    }
}

/// How many changed lines `runs` are.
fn changed(runs: &[RunJson]) -> u32 {
    runs.iter().map(|run| run.end - run.start + 1).sum()
}

/// How many changed lines `tour` accounts for: those it places, those of the
/// files it does not analyse, and those of files it does not even name.
fn accounted(tour: &TourJson) -> u32 {
    let stops = tour.stops.iter();
    let stops = stops.map(|stop| {
        let code: u32 = stop.code.iter().map(|code| changed(&code.changes)).sum();
        changed(&stop.text_changes) + code
    });
    let items = tour.not_explained.code.iter().flat_map(|file| &file.items);
    let not_analysed = tour.not_explained.not_analysed.iter();
    stops
        .chain(items.map(|item| changed(&item.changes)))
        .chain(not_analysed.map(|file| file.lines))
        .chain(tour.omitted.unlisted.iter().map(|rest| rest.lines))
        .sum()
}

/// The tour of `tour`, after checking that it accounts for `lines` changed
/// lines, and that it, its page and its text are no longer than a megabyte.
fn small(tour: &Tour, lines: u32) -> (TourJson, Vec<String>) {
    let Answer { output, warnings } = tour.answer(json!({}));
    let longest = [output.to_string(), page(tour), text(&output)].map(|shown| shown.len());
    assert!(longest.iter().all(|len| *len < MIB), "{longest:?}");
    let shown: TourJson = serde_json::from_value(output).unwrap();
    assert_eq!(accounted(&shown), lines);
    (shown, warnings)
}

const MIB: usize = 1024 * 1024;

/// A path of almost four thousand characters: every link to a line repeats it.
fn long_path(name: &str) -> String {
    format!("{}{name}", format!("{}/", "d".repeat(240)).repeat(16))
}

/// The files not analysed: each path's end, the reason, how many lines, and
/// whether it says where they are.
fn not_analysed(tour: &TourJson) -> Vec<(String, Reason, u32, bool)> {
    let files = tour.not_explained.not_analysed.iter();
    files
        .map(|file| {
            let name = file.path.rsplit('/').next().unwrap().to_string();
            (name, file.reason, file.lines, !file.changes.is_empty())
        })
        .collect()
}

#[test]
fn a_file_with_more_changes_than_there_is_room_for_is_counted() {
    let lines = |more: &str, count: usize| -> String {
        (0..count).map(|n| format!("// {n}\n{more}")).collect()
    };
    let (many, more) = (long_path("a.rs"), long_path("b.rs"));
    let (few, text) = (long_path("c.rs"), long_path("d.txt"));
    let files = |blank: &str| {
        [
            (many.clone(), lines(blank, 9_000)),
            (more.clone(), lines(blank, 4_000)),
            (few.clone(), lines(blank, 3)),
            (text.clone(), lines(blank, 20_000)),
        ]
    };
    let (was, is) = (files(""), files("\n"));
    let tour = Tour::new(&borrowed(&was), &borrowed(&is));
    let (shown, warnings) = small(&tour, 33_003);
    // A file that needs less still has its place, and the lines of one that
    // has none are named as long as there is room for their numbers.
    let too_many = Reason::TooManyChanges;
    assert_eq!(
        not_analysed(&shown),
        [
            ("a.rs".to_string(), too_many, 9_000, true),
            ("b.rs".to_string(), too_many, 4_000, false),
            ("d.txt".to_string(), Reason::NoLanguage, 20_000, false),
        ]
    );
    assert_eq!(shown.not_explained.code.len(), 1);
    assert_eq!(shown.not_explained.code[0].path, few);
    assert_eq!(shown.omitted.files, 2);
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].contains("2 files are listed as not analysed"),
        "{warnings:?}"
    );
}

#[test]
fn a_document_of_too_many_sections_is_counted_and_not_called_unchanged() {
    let sections =
        |text: &str| -> String { (0..8_000).map(|n| format!("# S {n}\n{text}")).collect() };
    let (was, is) = (sections(""), sections("x\n"));
    let base = [("docs/a.md", was.as_str()), ("src/land.rs", CITING)];
    let changed_code = CITING.replace("1", "2");
    let head = [("docs/a.md", is.as_str()), ("src/land.rs", &changed_code)];
    let (shown, _) = small(&Tour::new(&base, &head), 8_002);
    let entry = ("a.md".to_string(), Reason::TooManyChanges, 8_000, true);
    assert_eq!(not_analysed(&shown), [entry]);
    let output = serde_json::to_value(&shown).unwrap();
    assert_eq!(
        stops(&output),
        ["docs/a.md#s-7 unknown", "  function land: -2-2, +2-2"]
    );
    let shown = self::text(&output);
    assert!(
        shown.contains("docs/a.md#s-7 — S 7 (text not compared)"),
        "{shown}"
    );
    assert!(
        shown.contains("docs/a.md: too many changes to show: +2, +4,"),
        "{shown}"
    );
}

/// A short text brings the names of all the sections beneath it.
#[test]
fn the_names_of_subsections_need_room_like_a_text() {
    let beneath: String = (0..2_000)
        .map(|n| format!("## {n}{}\n", "x".repeat(200)))
        .collect();
    let documents = |text: &str| -> Vec<(String, String)> {
        let document = format!("# Top\n{text}\n{beneath}");
        let paths = (0..8).map(|n| format!("docs/{n}.md"));
        paths.map(|path| (path, document.clone())).collect()
    };
    let (was, is) = (documents("a"), documents("b"));
    let output = Tour::new(&borrowed(&was), &borrowed(&is)).show();
    let shown: TourJson = serde_json::from_value(output).unwrap();
    let names: Vec<_> = shown
        .stops
        .iter()
        .map(|stop| (stop.text.is_some(), stop.subsections.len()))
        .collect();
    let there = names.iter().filter(|stop| **stop == (true, 2_000)).count();
    assert!((1..8).contains(&there), "{names:?}");
    assert!(
        names[there..].iter().all(|stop| *stop == (false, 0)),
        "{names:?}"
    );
    assert_eq!(usize::try_from(shown.omitted.sections).unwrap(), 8 - there);
}

const CITING: &str = "// docs/a.md#s-7\nfn land() { 1 }\n";

/// The code citing it may have changed with it, though nothing says where.
#[test]
fn a_section_cited_by_a_file_without_a_place_is_not_called_uncited() {
    let path = long_path("a.rs");
    let code = |body: &str| -> String {
        let more = (0..3_000).map(|n| format!("fn f{n}() {{ {body} }}\n\n"));
        CITING.replace("1", body) + &more.collect::<String>()
    };
    let (was, is) = (code("1"), code("2"));
    let document = |text: &str| format!("# S 7\n{text}\n# Alone\n{text}\n");
    let (before, after) = (document("a"), document("b"));
    let base = [("docs/a.md", before.as_str()), (&path, &was)];
    let head = [("docs/a.md", after.as_str()), (&path, &is)];
    let (shown, _) = small(&Tour::new(&base, &head), 4 + 2 * 3_001);
    assert_eq!(shown.stops.len(), 2);
    let sections = &shown.not_explained.sections;
    let headings: Vec<_> = sections.iter().map(|section| &section.heading).collect();
    assert_eq!(headings, [&Some("alone".to_string())]);
}

/// Each list of files or citations ends where there is no more room for it,
/// and what is left out is counted.
#[test]
fn a_list_too_long_to_show_is_cut_and_its_rest_counted() {
    let code = "// docs/a.md#gone\nfn a() {}\nfn (\n";
    let other = "// docs/a.md#s-7\nfn b() {}\n";
    let names: Vec<[String; 5]> = (1_000..1_400)
        .map(|n| {
            ["cited.rs", "part.rs", "x.txt", "y.png", "z.w"].map(|end| {
                let extension = if end == "z.w" {
                    n.to_string()
                } else {
                    String::new()
                };
                long_path(&format!("{n}{end}{extension}"))
            })
        })
        .collect();
    let document = |text: &str| format!("# S 7\n{text}\n");
    let repo = MemorySourceRepo::new()
        .with_head(HEAD)
        .with_rev(HEAD, HEAD)
        .with_rev(BASE, BASE)
        .with_file(BASE, "docs/a.md", &document("a"))
        .with_file(HEAD, "docs/a.md", &document("b"));
    let repo = names
        .iter()
        .fold(repo, |repo, [cited, part, text, image, odd]| {
            repo.with_file(BASE, cited, other)
                .with_file(HEAD, cited, other)
                .with_file(BASE, part, code)
                .with_file(HEAD, part, code)
                .with_file(HEAD, text, &format!("{text}\nb\n"))
                .with_bytes(HEAD, image, image.as_bytes())
                .with_bytes(HEAD, image, &[image.as_bytes(), b"\0"].concat())
                .with_file(BASE, odd, "a")
                .with_file(HEAD, odd, "a")
        });
    let tour = Tour::of(repo);
    let output = tour.show();
    let sizes = [output.to_string(), page(&tour), text(&output)].map(|shown| shown.len());
    assert!(sizes.iter().all(|size| *size < 5 * MIB), "{sizes:?}");
    let shown: TourJson = serde_json::from_value(output).unwrap();
    assert_eq!(accounted(&shown), 2 + 2 * 400);

    let not = &shown.not_explained;
    let citing = not.sections.iter().map(|section| section.citations.len());
    for (list, there, all) in [
        (List::NotAnalysed, not.not_analysed.len(), 400),
        (List::WholeFiles, not.whole_files.len(), 400),
        (List::Broken, not.broken.len(), 400),
        (List::Citing, citing.sum(), 400),
        (List::PartlyParsed, not.partly_parsed.len(), 400),
    ] {
        let rest: Vec<_> = shown
            .omitted
            .unlisted
            .iter()
            .filter(|rest| rest.list == list)
            .collect();
        let [rest] = rest[..] else {
            panic!("{list:?} is not cut: {there}")
        };
        assert!(there > 0, "{list:?}");
        assert_eq!(
            there + usize::try_from(rest.count).unwrap(),
            all,
            "{list:?}"
        );
        // The names left out are those that follow, by their ends.
        let after = |name: &str, n: usize| name.contains(&format!("/{}", 1_000 + n));
        assert!(
            after(&rest.first, there) && after(&rest.last, all - 1),
            "{rest:?}"
        );
        assert!(rest.first.len() < 250, "{rest:?}");
    }
    // Few enough to be there whole, though there is one for each extension.
    assert_eq!(not.skipped.len(), 401 + 1);
}

#[test]
fn a_file_too_costly_to_compare_is_shown_whole_between_its_ends() {
    let lines = |of: &str| -> String {
        let middle: String = (0..100_001).map(|n| format!("{of}{n}\n")).collect();
        format!("first\n{middle}last\n")
    };
    let (was, is) = (lines("a"), lines("b"));
    let base = [("big.txt", was.as_str()), ("small.txt", "a\nb\nc\n")];
    let head = [("big.txt", is.as_str()), ("small.txt", "1\nb\n2\n")];
    let answer = Tour::new(&base, &head).answer(json!({}));
    assert_eq!(answer.output["omitted"]["undiffed"], json!(["big.txt"]));
    assert_eq!(answer.warnings.len(), 1);
    assert!(answer.warnings[0].contains("big.txt"));
    let changes = |at: usize| {
        let file = &answer.output["not_explained"]["not_analysed"][at];
        runs(&serde_json::from_value::<Vec<RunJson>>(file["changes"].clone()).unwrap())
    };
    assert_eq!(changes(0), "-2-100002, +2-100002");
    assert_eq!(changes(1), "-1-1, +1-1, -3-3, +3-3");
}

#[test]
fn a_range_with_nothing_in_it_is_an_empty_tour() {
    let files = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    let answer = Tour::new(&files, &files).answer(json!({ "base": HEAD, "head": HEAD }));
    assert_eq!(answer.output["base"], HEAD);
    assert_eq!(answer.output["note"], Value::Null);
    assert_eq!(answer.output["stops"], json!([]));
    assert_eq!(answer.warnings, [""; 0]);
}

#[test]
fn a_range_starts_where_the_head_left_the_default_branch_unless_told() {
    let mut tour = Tour::new(&[], &[("a.txt", "a\n")]);
    assert_eq!(tour.show()["base"], BASE);
    tour.config = "default_branch = \"trunk\"\n";
    for code in ["no-default-branch", "no-common-base"] {
        let refused = tour.refusal(json!({}));
        assert_eq!(refused.code, format!("citations.{code}"));
        assert_eq!(refused.class, ErrorClass::Refused);
        assert!(refused.message.contains("`trunk`"), "{}", refused.message);
        assert!(refused.message.contains("--base"), "{}", refused.message);
        assert_eq!(tour.answer(json!({ "base": BASE })).output["base"], BASE);
        // The branch is there, and the head has nothing of it.
        tour.repo = tour.repo.with_rev("trunk", BASE);
    }
}

#[test]
fn a_commit_on_no_branch_or_tag_is_not_shown() {
    let mut tour = Tour::new(&[("a.rs", "one();\n")], &[("a.rs", "two();\n")]);
    tour.unreachable = vec![HEAD];
    // What is checked out is, whatever names it.
    assert_eq!(tour.show()["head"], HEAD);
    for (op, input, with) in [
        ("tour.show", json!({ "head": HEAD }), "head"),
        ("tour.show", json!({ "base": HEAD, "head": BASE }), "base"),
        ("citation.list", json!({ "at": HEAD }), "at"),
        ("citation.from", json!({ "at": HEAD, "path": "a.rs" }), "at"),
        (
            "citation.to",
            json!({ "at": HEAD, "target": "docs/a.md" }),
            "at",
        ),
    ] {
        let refused = tour.call(op, input.clone()).unwrap_err();
        assert_eq!(
            (refused.code.as_str(), refused.class),
            ("citations.revision-unreachable", ErrorClass::Refused),
            "{op} {input}"
        );
        let named = format!("`{with}`");
        assert!(refused.message.contains(&named), "{}", refused.message);
    }
    for (op, input) in [
        ("tour.show", json!({ "base": BASE, "head": BASE })),
        ("citation.list", json!({ "at": BASE })),
    ] {
        tour.call(op, input).unwrap();
    }
    // The range of an item is one that its worktree holds, not the caller's.
    tour.review_source = Some(Ok(json!({ "base": BASE, "head": HEAD })));
    let shown = tour.answer(json!({ "on": "task/a" }));
    assert_eq!(shown.output["head"], HEAD);
}

#[test]
fn a_base_the_head_does_not_contain_is_noted() {
    let mut tour = Tour::new(&[("a.txt", "a\n")], &[]);
    let input = json!({ "base": BASE, "head": HEAD });
    assert_eq!(tour.answer(input.clone()).output["note"], Value::Null);
    tour.merge_bases = vec![[BASE, HEAD, FORK]];
    let output = tour.answer(input.clone()).output;
    assert!(output["note"].as_str().unwrap().contains(FORK));
    assert_eq!(output["base"], BASE);
    tour.merge_bases.clear();
    let output = tour.answer(input).output;
    assert!(
        output["note"]
            .as_str()
            .unwrap()
            .contains("no commit in common")
    );
}

#[test]
fn an_item_is_shown_at_the_range_its_review_source_names() {
    let mut tour = Tour::new(&[("a.txt", "a\n")], &[("a.txt", "b\n")]);
    tour.merge_bases.clear();
    tour.review_source = Some(Ok(json!({
        "item": "task/a", "base": BASE, "head": HEAD, "headName": "task/a",
        "baseNote": "merge-base with main"
    })));
    let output = tour.answer(json!({ "on": "task/a" })).output;
    assert_eq!(output["note"], "merge-base with main");
    assert_eq!(
        (&output["base"], &output["head"]),
        (&json!(BASE), &json!(HEAD))
    );
    tour.review_source = Some(Ok(json!({ "base": HEAD, "head": HEAD })));
    let output = tour.answer(json!({ "on": "task/a" })).output;
    assert_eq!(
        (&output["base"], &output["note"]),
        (&json!(HEAD), &Value::Null)
    );
}

#[test]
fn an_item_without_a_review_source_is_refused() {
    let mut tour = Tour::new(&[], &[]);
    let on = || json!({ "on": "task/a" });
    let code = |err: &ExtensionError| (err.code.clone(), err.class);
    let none = || {
        (
            "citations.no-review-source".to_string(),
            ErrorClass::Refused,
        )
    };
    let refused = tour.refusal(on());
    assert_eq!(code(&refused), none());
    assert!(
        refused.message.contains("no extension"),
        "{}",
        refused.message
    );
    assert!(refused.message.contains("rdm review source --on task/a"));

    tour.review_source = Some(Ok(json!({ "base": BASE, "head": HEAD })));
    tour.worktrees = false;
    let refused = tour.refusal(on());
    assert_eq!(code(&refused), none());
    assert!(refused.message.contains("worktrees"), "{}", refused.message);

    // What the extension refuses itself is passed on.
    tour.worktrees = true;
    let own = ExtensionError::new("reviews.no-worktree", "there is none", ErrorClass::NotFound);
    tour.review_source = Some(Err(own));
    let refused = tour.refusal(on());
    assert_eq!(
        code(&refused),
        ("reviews.no-worktree".to_string(), ErrorClass::NotFound)
    );
    assert_eq!(refused.message, "there is none");

    for with in ["base", "head"] {
        let refused = tour.refusal(json!({ "on": "task/a", with: HEAD }));
        assert_eq!(refused.class, ErrorClass::InvalidInput, "{with}");
    }
}

#[test]
fn a_question_that_cannot_be_answered_is_refused() {
    let tour = Tour::new(&[], &[]);
    for with in ["base", "head"] {
        let refused = tour.refusal(json!({ with: "nowhere" }));
        assert_eq!(
            (refused.code.as_str(), refused.class),
            ("citations.revision-missing", ErrorClass::NotFound)
        );
        assert!(
            refused.message.contains(&format!("`{with}`")),
            "{}",
            refused.message
        );
    }
    let refused = tour.refusal(json!({ "project": "nobody" }));
    assert_eq!(refused.class, ErrorClass::NotFound);

    for input in [json!({}), json!({ "on": "task/a" })] {
        let refused = call_over(
            &mut store(""),
            Languages::shipped(),
            Workspace::default(),
            "tour.show",
            input,
        )
        .unwrap_err();
        assert_eq!(refused.code, "citations.no-source-repo");
    }
}

/// What `rdm tour` prints of `output`.
fn text(output: &Value) -> String {
    tour_display::show(output).unwrap().text(&NoSpell)
}

#[test]
fn the_text_has_each_stop_and_at_the_end_every_list() {
    let tidy = LAND.replace("}\n\nfn other", "}\n\n\nfn other");
    let base = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    let head = [
        ("docs/landing.md", LANDING),
        ("src/land.rs", &tidy.replace("1;", "2;")),
    ];
    let shown = text(&Tour::new(&base, &head).show());
    let at = |needle: &str| {
        let found = shown.find(needle);
        found.unwrap_or_else(|| panic!("no {needle}: {shown}"))
    };
    let order = [
        BASE,
        HEAD,
        "docs/landing.md#refuse — Refuse (text unchanged)",
        "  > Stale ones.",
        "src/land.rs: function refuse (1-5)",
        "Line 1: Compares the heads.",
        "    -4      1;\n    +4      2;\n",
        "What this tour cannot explain",
        "Changed code no citation covers",
        "src/land.rs: between items",
        "    (blank: +7)",
        "src/land.rs: function other (8-10)",
        // What changed in one place is together, whatever its numbers.
        "    -8      1;\n    +9      2;\n",
        "Changed files not analysed",
        "Files changed as a whole",
        "Citations that name no section",
        "Sections changed without the code citing them",
        "Covered only by a citation of the whole file",
        "Files read in part",
        "Files not searched for citations",
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}: {shown}");
    assert_eq!(shown.matches("None.").count(), 7, "{shown}");
}

#[test]
fn the_text_of_an_added_section_is_there_once() {
    let head = [("docs/a.md", "# One\n\nthe only line\n")];
    let shown = text(&Tour::new(&[], &head).show());
    assert_eq!(shown.matches("the only line").count(), 1, "{shown}");
    assert!(shown.contains("Lines 1-3, all added."), "{shown}");
}

#[test]
fn a_control_character_is_written_out_in_the_text_and_kept_in_the_json() {
    let head = [("a.rs", "fn a() {\n    \"\u{1b}[2J\u{202e}\";\r\n}")];
    let output = Tour::new(&[], &head).show();
    let runs = &output["not_explained"]["code"][0]["items"][0]["changes"];
    assert_eq!(runs[0]["text"], head[0].1);
    let shown = text(&output);
    assert!(
        shown.contains("+2      \"\\u{1b}[2J\\u{202e}\";\\r\n"),
        "{shown}"
    );
    assert!(shown.contains("(no line feed at the end)"), "{shown}");
    assert!(!shown.contains(['\u{1b}', '\u{202e}', '\r']), "{shown}");
}

#[test]
fn the_text_says_what_was_left_out() {
    let mut output = Tour::new(&[], &[("a.rs", "fn a() {}\n")]).show();
    output["omitted"] = json!({
        "files": 3, "lines": 7, "sections": 2, "undiffed": ["big.txt"],
        "unlisted": [
            { "list": "whole_files", "count": 12, "lines": 0, "first": "a.png", "last": "z.png" },
            { "list": "not_analysed", "count": 1, "lines": 40, "first": "a.py", "last": "a.py" }
        ]
    });
    output["not_explained"]["code"][0]["items"][0]["changes"][0]["text"] = Value::Null;
    output["links_note"] = json!("unreadable");
    let shown = text(&output);
    for said in [
        "3 files are listed as not analysed",
        "7 changed lines and 2 sections",
        "files changed as a whole to list them all: 12 more, from a.png to z.png.",
        "not analysed to list them all: 1 more, with 40 changed lines, from a.py to a.py.",
        "1 of code none explains, 40 not analysed",
        "big.txt",
        "+1  (too much to show)",
        "unreadable",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
    assert!(tour_display::show(&json!({})).is_err());
}

/// A small generator of the same numbers on every run.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % 1_000_003).unwrap() % limit
    }

    /// Up to nine of `parts`, the last line with or without its line feed.
    fn file(&mut self, parts: &[&str]) -> String {
        let count = self.below(10);
        let mut text: String = (0..count).map(|_| parts[self.below(parts.len())]).collect();
        if self.below(4) == 0 {
            text.pop();
        }
        text
    }
}

const RUST: &[&str] = &[
    "//! docs/a.md#one\n",
    "// docs/a.md#one\n// why\nfn a() {\n    1;\n}\n",
    "fn a() {\n    2;\n}\n",
    "// docs/a.md#two\nfn b() {}\n",
    "mod m {\n    // docs/b.md#gone\n    fn a() {}\n    fn c() { 1 }\n}\n",
    "\n",
    "}\n",
    "// a comment\n",
    "struct S; fn d() {}\n",
];

const PYTHON: &[&str] = &[
    "# docs/a.md#one\n",
    "# docs/a.md#two\ndef a():\n    return 1\n",
    "class C:\n    # docs/a.md#one\n    def a(self):\n        return 2\n",
    "\n",
    "    pass\n",
    "x = 1\r\n",
];

const MARKDOWN: &[&str] = &[
    "# One\n",
    "## Two\n",
    "text\n",
    "\n",
    "```\n# One\n```\n",
    "> # Quoted\n",
    "# !!!\n",
    "Two\n---\n",
];

/// How many lines `text` has.
fn count(text: &str) -> u32 {
    u32::try_from(text.split_inclusive('\n').count()).unwrap()
}

/// Puts `lines` of `side` of the file at `path` in `found`, where none is yet.
fn put(
    found: &mut BTreeSet<(String, Side, u32)>,
    path: &str,
    side: Side,
    lines: impl Iterator<Item = u32>,
) {
    for line in lines {
        let new = found.insert((path.to_string(), side, line));
        assert!(new, "{path} {side:?} {line} is there twice");
    }
}

#[test]
fn every_changed_line_is_in_the_tour_once() {
    let mut seeded = Seeded(0x9e37_79b9_7f4a_7c15);
    let kinds: [(&str, &[&str]); 8] = [
        ("a.rs", RUST),
        ("src/b.rs", RUST),
        ("c.py", PYTHON),
        ("docs/a.md", MARKDOWN),
        ("docs/b.md", MARKDOWN),
        ("notes/other.md", MARKDOWN),
        ("d.txt", &["a\n", "b\n", "\n", "c\r"]),
        ("moved.txt", &["same\n"]),
    ];
    for _ in 0..120 {
        let mut side = || -> BTreeMap<&str, String> {
            let mut files = BTreeMap::new();
            for (path, parts) in kinds {
                if seeded.below(5) > 0 {
                    files.insert(path, seeded.file(parts));
                }
            }
            files
        };
        let (base, head) = (side(), side());
        let files = |side: &BTreeMap<&'static str, String>, rev, repo| {
            side.iter()
                .fold(repo, |repo: MemorySourceRepo, (path, text)| {
                    repo.with_file(rev, path, text)
                })
        };
        let repo = MemorySourceRepo::new().with_head(HEAD);
        let repo = repo.with_rev(HEAD, HEAD).with_rev(BASE, BASE);
        let repo = files(&head, HEAD, files(&base, BASE, repo));
        let mut asked = Tour::of(repo);
        asked.languages = || Languages::shipped().with(python());
        let tour: TourJson = serde_json::from_value(asked.show()).unwrap();

        let not = &tour.not_explained;
        let mut found = BTreeSet::new();
        let mut add = |path: &str, runs: &[RunJson]| {
            for run in runs {
                put(&mut found, path, run.side, run.start..=run.end);
                // It shows the lines it names.
                let Some(text) = &run.text else { continue };
                let side = if run.side == Side::Base { &base } else { &head };
                let lines: String = side[path]
                    .split_inclusive('\n')
                    .skip(usize::try_from(run.start).unwrap() - 1)
                    .take(usize::try_from(run.end - run.start).unwrap() + 1)
                    .collect();
                assert_eq!(*text, lines);
                assert_eq!(run.no_newline, !text.ends_with('\n'));
            }
        };
        for stop in &tour.stops {
            add(&stop.document, &stop.text_changes);
            for code in &stop.code {
                add(&code.path, &code.changes);
            }
        }
        for file in &not.code {
            for item in &file.items {
                add(&file.path, &item.changes);
            }
        }
        for file in &not.not_analysed {
            add(&file.path, &file.changes);
            assert_eq!(file.lines, changed(&file.changes));
        }

        let mut whole: BTreeSet<&str> = BTreeSet::new();
        for file in &not.whole_files {
            whole.insert(&file.path);
            whole.extend(file.from.as_deref());
        }
        let mut wanted = BTreeSet::new();
        for (path, _) in kinds.iter().filter(|(path, _)| !whole.contains(path)) {
            let changes = match (base.get(path), head.get(path)) {
                (Some(was), Some(is)) => Changes::between(was.as_bytes(), is.as_bytes(), true),
                (Some(was), None) => Changes::deletion(count(was)),
                (None, Some(is)) => Changes::addition(count(is)),
                (None, None) => continue,
            };
            for hunk in changes.hunks() {
                for side in [Side::Base, Side::Head] {
                    let lines = hunk.on(side).clone().map(|line| line + 1);
                    put(&mut wanted, path, side, lines);
                }
            }
        }
        assert_eq!(found, wanted, "{base:#?} {head:#?}");
    }
}
