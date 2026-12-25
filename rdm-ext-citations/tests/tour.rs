//! `tour.show` over two revisions of a source repository held in memory.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use rdm_ext_citations::diff::{Changes, Side};
use rdm_ext_citations::json::Reason;
use rdm_ext_citations::language::Languages;
use rdm_ext_citations::tour_display;
use rdm_ext_citations::tour_json::{
    AtHead, List, RunJson, SectionRefJson, Status, TourJson, UnlistedJson,
};
use rdm_host::{ErrorClass, ExtensionError, NoSpell, Workspace};
use rdm_kernel::source::{MemorySourceRepo, SourceObjectKind};
use serde_json::{Value, json};
use support::{
    Answer, BASE, FORK, HEAD, NOT_UTF8, Tour, call_over, listed, page, plain, python, store, words,
};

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
        match stop.text_changes.as_deref() {
            // Nothing is known of its text either.
            None if stop.status == Status::NotRead => assert!(stop.text.is_none()),
            None => told.push("  text: no room".to_string()),
            Some([]) => {}
            Some(changes) => told.push(format!("  text: {}", runs(changes))),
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
                "text": [{ "start": 7, "end": 10, "text": "## Refuse\n\nStale ones.\n\n" }],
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
                "not_analysed": [], "whole_files": [], "broken": [], "more_broken": [],
                "unread": [], "sections": [], "more_sections": [], "file_citations": [],
                "partly_parsed": [], "skipped": []
            },
            "omitted": {
                "files": 0, "lines": 0, "sections": 0, "documents": 0, "undiffed": [],
                "unlisted": []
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
    assert_eq!(removed["text"], json!([]));
    assert_eq!(removed["text_changes"][0]["text"], "# Gone\n");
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

#[test]
fn code_citing_a_section_added_with_it_is_at_that_section() {
    let base = [("docs/a.md", "# Old\n"), ("a.rs", "fn a() { 1 }\n")];
    let head = [
        ("docs/a.md", "# Old\n# New\n"),
        ("a.rs", "// docs/a.md#new\nfn a() { 2 }\n"),
    ];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        stops(&output),
        [
            "docs/a.md#new added",
            "  text: +2-2",
            "  function a: -1-1, +1-2",
        ]
    );
    assert_eq!(unexplained(&output), [""; 0]);
}

/// The citation at the head is broken, though the base has its section.
#[test]
fn changed_code_still_citing_a_section_that_was_removed_is_not_explained() {
    let code = "// docs/a.md#gone\nfn a() { 1 }\n";
    let base = [("docs/a.md", "# Here\n# Gone\n"), ("a.rs", code)];
    let head = [("docs/a.md", "# Here\n"), ("a.rs", &code.replace("1", "2"))];
    let output = Tour::new(&base, &head).show();
    assert_eq!(stops(&output), ["docs/a.md#gone removed", "  text: -2-2"]);
    assert_eq!(unexplained(&output), ["a.rs a: -2-2", "a.rs a: +2-2"]);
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

/// The next item of its name begins where its last line was, and has none of
/// its lines.
#[test]
fn a_removed_item_is_not_taken_for_the_next_one_of_its_name() {
    let first = "fn same() {\n    // docs/landing.md#refuse\n    1;\n}\n";
    let next = "fn same() {\n    // docs/landing.md#notes\n    2;\n}\n";
    let base = [first, next].concat();
    let head = [&first.replace("same", "other"), next].concat();
    let landing = ("docs/landing.md", LANDING);
    let tour = Tour::new(&[landing, ("a.rs", &base)], &[landing, ("a.rs", &head)]);
    assert_eq!(
        stops(&tour.show()),
        [
            "docs/landing.md#refuse unchanged",
            "  gone  function same: -1-1",
            "  function other: +1-1",
        ]
    );
}

/// The comment that was above the old one is above the new one now.
#[test]
fn lines_deleted_from_an_item_are_with_the_one_that_kept_its_body() {
    let base = "// Shared.\nfn f() {\n    one();\n    two();\n}\n";
    let head = "\
// Shared.
#[cfg(a)]
fn f() { new(); }

// docs/landing.md#refuse
#[cfg(b)]
fn f() {
    uno();
    two();
}
";
    let landing = ("docs/landing.md", LANDING);
    let tour = Tour::new(&[landing, ("a.rs", base)], &[landing, ("a.rs", head)]).show();
    let [stop, code] = &stops(&tour)[..] else {
        panic!("{:?}", stops(&tour));
    };
    assert_eq!(stop, "docs/landing.md#refuse unchanged");
    assert!(code.starts_with("  function f: "), "{code}");
    assert!(code.contains("-3-3, +8-8"), "{code}");
    assert_eq!(unexplained(&tour), ["a.rs f: +2-3", "a.rs (between): +4-4"]);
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
    // Every line of it changed.
    assert_eq!(added["stops"][0]["text"], json!([]));
    assert_eq!(added["stops"][0]["text_changes"][0]["text"], "# One\nx\n");
    assert_eq!(
        added["stops"][0]["subsections"],
        json!([{ "heading": "two", "title": "Two" }])
    );
    let removed = Tour::new(&one, &[]).show();
    assert_eq!(removed["stops"][1]["status"], "removed");
    assert_eq!(removed["stops"][1]["text"], json!([]));
    assert_eq!(
        removed["stops"][1]["text_changes"][0]["text"],
        "## Two\ny\n"
    );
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

/// What the text of `tour` and its page, without its tags, have in the list of
/// the changed code no citation covers.
fn uncovered(tour: &Tour) -> [String; 2] {
    [text(&tour.show()), plain(&page(tour))].map(|shown| {
        let (_, list) = shown
            .split_once("Changed code no citation covers")
            .unwrap_or_else(|| panic!("no list: {shown}"));
        let (list, _) = list.split_once("Changed files not analysed").unwrap();
        list.to_string()
    })
}

/// Listed by item, each of them would repeat the path of the file.
#[test]
fn a_new_or_deleted_file_is_one_entry_with_all_its_lines() {
    let functions = |names: &[&str]| -> String {
        let one = |name: &&str| format!("// Says {name}.\nfn {name}() {{\n    1;\n}}\n");
        names.iter().map(one).collect::<Vec<_>>().join("\nuse a;\n")
    };
    let (gone, new) = (
        functions(&["a", "b", "c"]),
        functions(&["d", "e", "f", "g"]),
    );
    // One that was there without a line is not new.
    let filled = "fn h() {}\nfn i() {}\n";
    let tour = Tour::new(
        &[("gone.rs", &gone), ("filled.rs", "")],
        &[("new.rs", &new), ("filled.rs", filled)],
    );
    let output = tour.show();
    assert_eq!(
        unexplained(&output),
        [
            "filled.rs h: +1-1",
            "filled.rs i: +2-2",
            "gone.rs gone.rs: -1-16",
            "new.rs new.rs: +1-22",
        ]
    );
    for (at, path, side, text) in [(1, "gone.rs", "base", &gone), (2, "new.rs", "head", &new)] {
        assert_eq!(
            output["not_explained"]["code"][at]["items"],
            json!([{
                "item": {
                    "kind": "file", "name": path, "lines": { "start": 1, "end": count(text) }
                },
                "side": side,
                "changes": [{
                    "side": side, "start": 1, "end": count(text), "item": null,
                    "text": text, "no_newline": false
                }]
            }])
        );
    }
    for shown in uncovered(&tour) {
        for (path, said, sign, text) in [
            ("gone.rs", "a deleted file (1-16)", '-', &gone),
            ("new.rs", "a new file (1-22)", '+', &new),
        ] {
            assert_eq!(shown.matches(path).count(), 1, "{path}: {shown}");
            let (_, entry) = shown
                .split_once(&format!("{path}: {said}\n"))
                .unwrap_or_else(|| panic!("no {said}: {shown}"));
            let lines = entry.lines().map(str::trim_start);
            let lines = lines.skip_while(|line| line.is_empty());
            let lines: Vec<&str> = lines.take(text.lines().count()).collect();
            let all = (1..).zip(text.lines());
            let all: Vec<String> = all
                .map(|(number, line)| format!("{sign}{number}  {line}"))
                .collect();
            assert_eq!(lines, all);
        }
    }
    let lines = format!("rdm:src/new.rs@{HEAD}#L1-L22");
    let href = support::pages().source(support::PROJECT, &lines).unwrap();
    let entry = format!("<h4><a href=\"{href}\">new.rs: a new file (1-22)</a></h4>");
    assert!(page(&tour).contains(&entry), "{entry}: {}", page(&tour));
}

#[test]
fn the_rest_of_a_new_file_with_a_citation_is_one_entry() {
    let function = |name: &str| format!("fn {name}() {{\n    1;\n}}\n");
    let [a, b, c, d] = ["a", "b", "c", "d"].map(function);
    let code = format!("{a}\n{b}\n// docs/landing.md#refuse\nfn cited() {{}}\n\n{c}\n{d}");
    let landing = ("docs/landing.md", LANDING);
    let tour = Tour::new(&[landing], &[landing, ("new.rs", &code)]);
    let output = tour.show();
    assert_eq!(
        stops(&output),
        [
            "docs/landing.md#refuse unchanged",
            "  function cited: +9-10"
        ]
    );
    assert_eq!(unexplained(&output), ["new.rs new.rs: +1-8, +11-18"]);
    for shown in uncovered(&tour) {
        let said = "new.rs: a new file (1-18), but for what a citation explains\n";
        assert!(shown.contains(said), "{said}: {shown}");
        assert_eq!(shown.matches("new.rs").count(), 1, "{shown}");
    }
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
            }],
            "more_citations": 0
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
fn what_has_no_line_or_no_heading_is_named_for_what_it_is() {
    let code = "// docs/gone.md#y\nfn a() {}\n";
    let mut repo = support::repo(&[
        ("docs/a.md", "New.\n\n# A\n"),
        ("a.rs", code),
        ("new.txt", ""),
        ("to.rs", "fn moved() {}\n"),
        ("vendored", "two"),
    ])
    .with_rev(BASE, BASE)
    .with_file(BASE, "docs/a.md", "Old.\n\n# A\n")
    .with_file(BASE, "a.rs", code)
    .with_file(BASE, "old.txt", "")
    .with_file(BASE, "from.rs", "fn moved() {}\n")
    .with_file(BASE, "vendored", "one")
    .with_bytes(HEAD, "new.png", b"\0new")
    .with_bytes(BASE, "gone.png", b"\0gone");
    for rev in [BASE, HEAD] {
        repo = repo.with_object_kind(rev, "vendored", SourceObjectKind::Gitlink);
    }
    let tour = Tour::of(repo);
    let output = tour.show();
    let id = |path: &str, side: &str| {
        let files = output["not_explained"]["whole_files"].as_array().unwrap();
        let file = files.iter().find(|file| file["path"] == path);
        let file = file.unwrap_or_else(|| panic!("no {path}: {files:#?}"));
        file[side].as_str().unwrap().to_string()
    };
    let expected = [
        "docs/a.md above its first heading (text changed)".to_string(),
        "docs/a.md: no citation found of the text above its first heading".to_string(),
        format!(
            "vendored: a submodule, from {} to {}",
            id("vendored", "base"),
            id("vendored", "head")
        ),
        format!("new.png: not text, added at {}", id("new.png", "head")),
        format!("gone.png: not text, removed at {}", id("gone.png", "base")),
        format!("new.txt: an empty file, added at {}", id("new.txt", "head")),
        format!(
            "old.txt: an empty file, removed at {}",
            id("old.txt", "base")
        ),
        "to.rs: moved, unchanged, from from.rs".to_string(),
        "a.rs:1 cites docs/gone.md#y: no such document".to_string(),
    ];
    let page = page(&tour);
    for shown in [text(&output), words(&page)] {
        for said in &expected {
            assert!(shown.contains(said), "{said}: {shown}");
        }
    }
    // A commit of another repository has no page here.
    assert!(page.contains("<li>vendored: a submodule"), "{page}");
    for path in ["new.png", "gone.png"] {
        assert!(page.contains(&format!(">{path}</a>: not text")), "{page}");
    }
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
    assert_eq!(unexplained(&output), ["link.rs link.rs: -1-1"]);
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

/// The files not analysed and those that changed as a whole, a line each.
fn by_the_file(tour: &Value) -> Vec<String> {
    let tour: TourJson = serde_json::from_value(tour.clone()).unwrap();
    let not = &tour.not_explained;
    let not_analysed = not.not_analysed.iter().map(|file| {
        let reason = serde_json::to_value(file.reason).unwrap();
        let (reason, runs) = (reason.as_str().unwrap(), runs(&file.changes));
        format!("{} {reason} {}: {runs}", file.path, file.lines)
    });
    let whole = not.whole_files.iter().map(|file| {
        let change = serde_json::to_value(file.change).unwrap();
        let from = file.from.as_ref().map(|from| format!(" from {from}"));
        let from = from.unwrap_or_default();
        format!("{} {}{from}", file.path, change.as_str().unwrap())
    });
    not_analysed.chain(whole).collect()
}

/// Its text is read by what names its content, and nothing says what the file
/// is called, so it is counted and not analysed.
#[test]
fn a_changed_file_whose_name_is_not_utf8_is_not_analysed_with_its_lines() {
    let [odd, other] = NOT_UTF8.map(|byte| format!("name-{byte}.rs"));
    let same = "name-\u{fffd}.rs";
    let (one, two) = ("fn a() {}\nfn b() { 1 }\n", "fn a() {}\nfn b() { 2 }\n");
    let odd = odd.as_str();
    let other = other.as_str();
    let reason = "name-\u{fffd}.rs name-not-text";
    let changed = format!("{reason} 2: -2-2, +2-2");
    let added = format!("{reason} 2: +1-2");
    let removed = format!("{reason} 2: -1-2");
    let told = |base: &[(&str, &str)], head: &[(&str, &str)]| {
        let tour = Tour::new(base, head);
        let output = tour.show();
        assert_eq!(unexplained(&output), [""; 0]);
        let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
        let lines: u32 = changed_by_file(&shown).values().sum();
        for shown in [text(&output), page(&tour)] {
            if lines > 0 {
                let said = format!(" {lines} not analysed.");
                assert!(shown.contains(&said), "{said}: {shown}");
            }
            assert!(!shown.contains("cannot be compared"), "{shown}");
        }
        by_the_file(&output)
    };
    assert_eq!(told(&[(odd, one)], &[(odd, two)]), [&*changed]);
    assert_eq!(told(&[], &[(odd, one)]), [&*added]);
    assert_eq!(told(&[(odd, one)], &[]), [&*removed]);
    // Others read the same: what is on both sides is not in the change.
    for beside in [other, same] {
        let was = [(odd, one), (beside, "kept\n")];
        let is = [(odd, two), (beside, "kept\n")];
        assert_eq!(told(&was, &is), [&*changed]);
        assert_eq!(told(&was[1..], &is), [&*added]);
        assert_eq!(told(&was, &is[1..]), [&*removed]);
        // Nothing says which is which, so all of both is counted.
        assert_eq!(
            told(
                &[(odd, one), (beside, "a\n")],
                &[(odd, two), (beside, "b\n")]
            )
            .len(),
            4
        );
        assert_eq!(told(&was, &was), [""; 0]);
    }
    // One of the two has the name, on one side.
    assert_eq!(told(&[(same, one)], &[(odd, two)]), [&*changed]);
    // Without another, a name with that character in it is one like any other.
    let output = Tour::new(&[(same, one)], &[(same, two)]).show();
    assert_eq!(by_the_file(&output), [""; 0]);
    assert_eq!(unexplained(&output).len(), 2);

    // What has no lines is there as under any other name.
    assert_eq!(
        told(&[(odd, one)], &[("new.rs", one)]),
        ["new.rs moved from name-\u{fffd}.rs"]
    );
    assert_eq!(
        told(&[("old.rs", one)], &[(odd, one)]),
        ["name-\u{fffd}.rs moved from old.rs"]
    );
    assert_eq!(told(&[], &[(odd, "")]), ["name-\u{fffd}.rs empty"]);
    let repo = Tour::new(&[(odd, "a\n")], &[]).repo;
    let output = Tour::of(repo.with_bytes(HEAD, odd, b"\0")).show();
    assert_eq!(by_the_file(&output), ["name-\u{fffd}.rs binary"]);
}

/// Its lines are not known, so the tour must not seem to have them all.
#[test]
fn a_file_that_cannot_be_read_is_said_to_be_missing_from_the_count() {
    let [odd, other] = NOT_UTF8.map(|byte| format!("name-{byte}.txt"));
    let base = [(odd.as_str(), "a\n"), (&other, "a\n"), ("b.txt", "b\n")];
    let head = [(odd.as_str(), "b\n"), (&other, "a\n"), ("b.txt", "c\n")];
    let mut tour = Tour::new(&base, &head);
    tour.without_ids = true;
    let output = tour.show();
    assert_eq!(
        by_the_file(&output),
        [
            "b.txt no-language 2: -1-1, +1-1",
            "name-\u{fffd}.txt unknown"
        ]
    );
    for shown in [text(&output), page(&tour)] {
        for said in [
            "2 not analysed. Files that cannot be compared, so their changed lines are not \
             counted: 1.",
            "name-\u{fffd}.txt: cannot be compared",
        ] {
            assert!(shown.contains(said), "{said}: {shown}");
        }
        assert!(!shown.contains("Files changed as a whole: "), "{shown}");
    }
}

/// Each number by itself: what changed in one way only did change.
#[test]
fn the_summary_has_the_lines_of_each_kind_apart() {
    let changed = |path, was, is| Tour::new(&[(path, was)], &[(path, is)]);
    let cited = LAND.replacen("1;", "2;", 1);
    let landing = ("docs/landing.md", LANDING);
    let code = Tour::new(
        &[landing, ("a.rs", LAND)],
        &[landing, ("a.rs", cited.as_str())],
    );
    for (tour, lines) in [
        (
            changed("docs/a.md", "# A\na\n", "# A\nb\nc\n"),
            [3, 0, 0, 0],
        ),
        (code, [0, 2, 0, 0]),
        (changed("a.rs", "struct A;\n", "struct B;\n"), [0, 0, 2, 0]),
        (changed("a.txt", "a\n", "b\n"), [0, 0, 0, 2]),
        (Tour::new(&[], &[("a.txt", "")]), [0; 4]),
    ] {
        let [text_lines, explained, unexplained, not_analysed] = lines;
        let said = format!(
            "Changed lines: {text_lines} of the documents, {explained} of code a citation \
             explains, {unexplained} of code none explains, {not_analysed} not analysed."
        );
        for shown in [text(&tour.show()), page(&tour)] {
            assert!(shown.contains(&said), "{said}: {shown}");
            assert!(!shown.contains("No content changed"), "{shown}");
        }
    }
}

/// It has no lines to count, and is not in the numbers.
#[test]
fn the_summary_counts_the_files_that_changed_as_a_whole() {
    let repo = Tour::new(&[("old.rs", "fn a() {}\n")], &[("new.rs", "fn a() {}\n")]).repo;
    let tour = Tour::of(repo.with_bytes(HEAD, "a.png", b"\0a"));
    for shown in [text(&tour.show()), page(&tour)] {
        let said = "0 not analysed. Files changed as a whole: 2.";
        assert!(shown.contains(said), "{said}: {shown}");
        assert!(!shown.contains("cannot be compared"), "{shown}");
    }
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
    // Whether it has the section cited is not known.
    assert_eq!(
        stops(&output),
        ["docs/long.md#long not-read", "  function a: -2-2, +2-2"]
    );
}

/// No line of it was compared, so any of its sections may have changed.
#[test]
fn a_section_of_a_document_changed_as_a_whole_is_not_called_unchanged() {
    let citing = "// docs/a.md#a\nfn a() { 1 }\n";
    let [plain, binary] = [&b"# A\nold\n"[..], b"# A\nnew\0\n"];
    for (was, is) in [(plain, binary), (binary, plain)] {
        let repo = support::repo(&[("a.rs", &citing.replace("1", "2"))])
            .with_rev(BASE, BASE)
            .with_file(BASE, "a.rs", citing)
            .with_bytes(BASE, "docs/a.md", was)
            .with_bytes(HEAD, "docs/a.md", is);
        let tour = Tour::of(repo);
        let output = tour.show();
        assert_eq!(
            stops(&output),
            ["docs/a.md#a unknown", "  function a: -2-2, +2-2"]
        );
        let whole = &output["not_explained"]["whole_files"];
        assert_eq!(whole[0]["path"], "docs/a.md");
        assert_eq!(whole[0]["change"], "binary");
        for shown in [text(&output), page(&tour)] {
            assert!(shown.contains("(text not compared)"), "{shown}");
        }
    }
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
            {
                "document": "note/a",
                "part": null,
                "links": ["rdm:src/docs/landing.md#refuse", pinned]
            }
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

/// A document's links are read in the order of its body and then its
/// frontmatter, so those outside a part stand on both sides of it.
#[test]
fn a_document_that_links_a_section_twice_from_one_part_is_named_once() {
    let base = [("docs/landing.md", LANDING), ("src/land.rs", LAND)];
    let head = [
        ("docs/landing.md", LANDING),
        ("src/land.rs", &LAND.replace("1;", "2;")),
    ];
    let mut tour = Tour::new(&base, &head);
    let plain = "rdm:src/docs/landing.md#refuse".to_string();
    let pinned = format!("rdm:src/docs/landing.md@{BASE}#refuse");
    for (written, links) in [
        ([&plain, &plain, &plain], vec![&plain]),
        ([&plain, &pinned, &plain], vec![&plain, &pinned]),
    ] {
        let comment = written.map(|link| format!("[it]({link})")).join(" and ");
        let comments = format!("comments:\n- id: 3\n  body: \"{comment}\"\n");
        tour.notes = vec![
            (
                "a",
                format!("---\ntitle: A\n{comments}see_also: {plain}\n---\n\n[it]({plain})\n"),
            ),
            ("b", format!("---\ntitle: B\n{comments}---\n")),
        ];
        let output = tour.show();
        assert_eq!(
            output["stops"][0]["linked_from"],
            json!([
                { "document": "note/a", "part": null, "links": [plain] },
                { "document": "note/a", "part": 3, "links": links },
                { "document": "note/b", "part": 3, "links": links }
            ])
        );
        let shown = text(&output);
        let said = "Linked from: note/a, note/a (part 3), note/b (part 3)\n";
        assert!(shown.contains(said), "{shown}");
        let page = page(&tour);
        assert_eq!(page.matches(">note/a (part 3)</a>").count(), 1, "{page}");
        assert_eq!(page.matches("\"/docs/demo/note/a\"").count(), 2, "{page}");
    }
}

#[test]
fn a_text_the_output_has_no_room_for_is_left_out_and_counted() {
    let line = "x".repeat(510_000);
    let documents = |added: &str| -> Vec<(String, String)> {
        let document = |n: u32| (format!("docs/{n}.md"), format!("# H\n{line}\n{added}"));
        (0..6).map(document).collect()
    };
    let (base, head) = (documents(""), documents(&format!("{line}\n")));
    let tour = Tour::new(&borrowed(&base), &borrowed(&head));
    let answer = tour.answer(json!({}));
    // Four documents and their changes, then nothing the size of either: a line
    // that changed takes its room once.
    assert_eq!(
        answer.output["omitted"],
        json!({
            "files": 0, "lines": 2, "sections": 2, "documents": 0, "undiffed": [], "unlisted": []
        })
    );
    let stops = answer.output["stops"].as_array().unwrap();
    let there: Vec<(bool, bool)> = stops
        .iter()
        .map(|stop| {
            assert_eq!(stop["text_changes"][0]["start"], 3);
            let there = |of: &Value| !of["text"].is_null();
            (there(stop), there(&stop["text_changes"][0]))
        })
        .collect();
    assert_eq!(there[..4], [(true, true); 4]);
    assert_eq!(there[4..], [(false, false); 2]);
    assert_eq!(answer.warnings.len(), 1);
    let said = "Too much changed to show whole: 2 changed lines and 2 sections are named";
    assert!(answer.warnings[0].contains(said), "{}", answer.warnings[0]);
    for shown in [text(&answer.output), page(&tour)] {
        assert_eq!(shown.matches(said).count(), 1);
        assert_eq!(shown.matches("Lines 1-3, too much to show.").count(), 2);
        assert_eq!(shown.matches("  (too much to show)").count(), 2);
    }
}

/// Nothing of it is unchanged, so its own text is there and has no line.
#[test]
fn an_added_or_removed_section_there_is_no_room_for_is_not_said_to_be_shown() {
    let document = format!("# H\n{}\n", "x".repeat(900_000));
    let paths = [1, 2, 3, 4, 5].map(|n| format!("docs/{n}.md"));
    let documents = paths.each_ref().map(|path| (path.as_str(), &document[..]));
    for (tour, whole, left_out) in [
        (
            Tour::new(&[], &documents),
            "Lines 1-2, all added.",
            "+1-2  (too much to show)",
        ),
        (
            Tour::new(&documents, &[]),
            "Lines 1-2, all removed.",
            "-1-2  (too much to show)",
        ),
    ] {
        let output = tour.show();
        let last = &output["stops"][4];
        assert_eq!(last["text"], json!([]));
        assert_eq!(last["text_changes"][0]["text"], Value::Null);
        for shown in [text(&output), plain(&page(&tour))] {
            assert_eq!(shown.matches(whole).count(), 4, "{whole}");
            assert_eq!(shown.matches(left_out).count(), 1, "{left_out}");
        }
    }
}

/// How many changed lines `runs` are.
fn changed(runs: &[RunJson]) -> u32 {
    runs.iter().map(|run| run.end - run.start + 1).sum()
}

/// How many changed lines of each file `tour` has: those it places, and those
/// of the files it does not analyse.
fn changed_by_file(tour: &TourJson) -> BTreeMap<&str, u32> {
    let stops = tour.stops.iter().flat_map(|stop| {
        let text = stop.text_changes.as_deref().unwrap_or_default();
        let code = stop.code.iter();
        let code = code.map(|code| (&code.path, changed(&code.changes)));
        code.chain([(&stop.document, changed(text))])
    });
    let code = tour.not_explained.code.iter().flat_map(|file| {
        let items = file.items.iter();
        items.map(|item| (&file.path, changed(&item.changes)))
    });
    let not_analysed = tour.not_explained.not_analysed.iter();
    let mut found = BTreeMap::new();
    for (path, lines) in stops
        .chain(code)
        .chain(not_analysed.map(|file| (&file.path, file.lines)))
        .filter(|(_, lines)| *lines > 0)
    {
        *found.entry(path.as_str()).or_default() += lines;
    }
    found
}

/// The tour of `tour`, after checking that it has `lines` changed lines, and
/// that it, its page and its text are no longer than two megabytes.
fn small(tour: &Tour, lines: u32) -> (TourJson, Vec<String>) {
    let Answer { output, warnings } = tour.answer(json!({}));
    let longest = [output.to_string(), page(tour), text(&output)].map(|shown| shown.len());
    assert!(longest.iter().all(|len| *len < 2 * MIB), "{longest:?}");
    let shown: TourJson = serde_json::from_value(output).unwrap();
    assert_eq!(changed_by_file(&shown).values().sum::<u32>(), lines);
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
fn the_sections_of_a_document_with_more_than_there_is_room_for_are_named() {
    let sections =
        |text: &str| -> String { (0..8_000).map(|n| format!("# S {n}\n{text}")).collect() };
    let (was, is) = (sections(""), sections("x\n"));
    let base = [("docs/a.md", was.as_str()), ("src/land.rs", CITING)];
    let changed_code = CITING.replace("1", "2");
    let head = [("docs/a.md", is.as_str()), ("src/land.rs", &changed_code)];
    let tour = Tour::new(&base, &head);
    let (shown, _) = small(&tour, 8_002);
    let entry = ("a.md".to_string(), Reason::TooManyChanges, 8_000, true);
    assert_eq!(not_analysed(&shown), [entry]);
    let output = serde_json::to_value(&shown).unwrap();
    assert_eq!(
        stops(&output),
        [
            "docs/a.md#s-7 changed",
            "  text: no room",
            "  function land: -2-2, +2-2"
        ]
    );
    // The code of the seventh changed with it.
    let not = &shown.not_explained;
    let headings = not.sections.iter().map(|section| section.heading.clone());
    let [more] = &not.more_sections[..] else {
        panic!("{:?}", not.more_sections.len())
    };
    assert!(headings.len() > 0, "none is there with its title");
    assert_eq!(more.document, "docs/a.md");
    let headings: Vec<_> = headings.chain(more.headings.clone()).flatten().collect();
    let all = (0..8_000).filter(|n| *n != 7).map(|n| format!("s-{n}"));
    assert!(
        headings.iter().eq(all.collect::<Vec<_>>().iter()),
        "{headings:?}"
    );
    for shown in [text(&output), page(&tour)] {
        for said in [
            "S 7 ",
            "(text changed)",
            "Too much changed to show which lines",
            "too many changes to show: 8000 changed lines, +2, +4,",
            "too many to show what cites each: #s-",
            ", #s-7998, #s-7999",
        ] {
            assert!(shown.contains(said), "{said}: {shown}");
        }
    }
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

/// More files than any list has room for the detail of.
#[test]
fn every_changed_file_is_named_with_its_changed_lines_however_many_there_are() {
    let paths: Vec<String> = (0..4_000)
        .map(|n| format!("packages/web/src/components/feature{n:04}/index.ts"))
        .collect();
    let repo = paths.iter().fold(
        Tour::new(&[], &[]).repo,
        // The first ones changed in three places, the others in one.
        |repo, path| {
            let (was, is) = if path.as_str() < "packages/web/src/components/feature3" {
                ("a\nb\nc\nd\ne\n", "a\n1\nc\n2\ne\n3\n")
            } else {
                ("a\nb\n", "a\nc\n")
            };
            repo.with_file(BASE, path, was).with_file(HEAD, path, is)
        },
    );
    let tour = Tour::of(repo);
    let output = tour.show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let files = &shown.not_explained.not_analysed;
    let named: Vec<_> = files.iter().map(|file| (&file.path, file.lines)).collect();
    let all = (0..).zip(&paths);
    let all: Vec<_> = all
        .map(|(n, path)| (path, if n < 3_000 { 5 } else { 2 }))
        .collect();
    assert_eq!(named, all);
    // What gives way is where the lines are, and with them the link there.
    let placed = files.iter().filter(|file| !file.changes.is_empty()).count();
    assert!((1_000..3_000).contains(&placed), "{placed}");
    let page = page(&tour);
    let links = page.matches("</a>: no language definition").count();
    assert_eq!(links, placed);
    for shown in [text(&output), page.replace("</a>", "")] {
        let mut rest = shown.as_str();
        for (path, lines) in &all {
            let said = format!("{path}: no language definition: {lines} changed lines");
            let found = rest.split_once(&said);
            rest = found.unwrap_or_else(|| panic!("no {said}")).1;
        }
        assert!(shown.contains("0 of code none explains, 17000 not analysed."));
    }
}

/// A section is not said to be cited by nothing when there is only no room to
/// say by what.
#[test]
fn the_citations_of_a_changed_section_there_is_no_room_for_are_counted_with_it() {
    let citing = |section: &str| format!("// docs/a.md#{section}\nfn a() {{}}\n");
    let paths: Vec<String> = (0..300).map(|n| long_path(&format!("{n:03}.rs"))).collect();
    let document = |text: &str| format!("# One\n{text}\n# Two\n{text}\n# Three\n{text}\n");
    let repo = Tour::new(
        &[("docs/a.md", &document("a"))],
        &[("docs/a.md", &document("b"))],
    )
    .repo;
    let repo = paths.iter().enumerate().fold(repo, |repo, (n, path)| {
        let code = citing(if n < 295 { "one" } else { "two" });
        repo.with_file(BASE, path, &code)
            .with_file(HEAD, path, &code)
    });
    let tour = Tour::of(repo);
    let output = tour.show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let found: Vec<_> = shown
        .not_explained
        .sections
        .iter()
        .map(|section| {
            let shown = u32::try_from(section.citations.len()).unwrap();
            (shown > 0, shown + section.more_citations)
        })
        .collect();
    assert_eq!(found, [(true, 295), (false, 5), (false, 0)]);
    for shown in [text(&output), page(&tour)] {
        for said in [
            "docs/a.md#one: cited at ",
            ", and in ",
            "docs/a.md#two: cited in 5 places there is no room to show",
            "docs/a.md: no citation found of #three",
        ] {
            assert!(shown.contains(said), "{said}");
        }
    }
}

/// A list no changed line depends on ends where there is no more room for it.
#[test]
fn the_files_read_in_part_are_counted_where_there_is_no_room_to_name_them() {
    let code = "// docs/a.md#a\nfn a() {}\nfn (\n";
    let names: Vec<String> = (100..500)
        .map(|n| long_path(&format!("{n}part.rs")))
        .collect();
    let files = names.iter().fold(Tour::new(&[], &[]).repo, |repo, name| {
        repo.with_file(BASE, name, code).with_file(HEAD, name, code)
    });
    let output = Tour::of(files).show();
    let shown: TourJson = serde_json::from_value(output).unwrap();
    let there = shown.not_explained.partly_parsed.len();
    let [rest] = &shown.omitted.unlisted[..] else {
        panic!("{:?}", shown.omitted.unlisted)
    };
    assert!(there > 0);
    assert_eq!(there + usize::try_from(rest.count).unwrap(), names.len());
    // The names left out are those that follow, by their ends.
    let ends = |name: &str, n: usize| name.ends_with(&format!("/{}part.rs", 100 + n));
    assert!(
        ends(&rest.first, there) && ends(&rest.last, 399),
        "{rest:?}"
    );
    assert!(rest.first.len() < 250, "{rest:?}");
}

#[test]
fn a_file_too_costly_to_compare_is_shown_whole_between_its_ends() {
    let lines = |of: &str| -> String {
        let middle: String = (0..100_000).map(|n| format!("{of}{n}\n")).collect();
        format!("first\n{of}\nsame\n{middle}last\n")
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
    assert_eq!(changes(0), "-2-100003, +2-100003");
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
    // The mode may have changed.
    assert!(text(&answer.output).contains("No content changed.\n"));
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
fn a_refusal_passed_on_writes_out_what_steers_a_terminal() {
    let mut tour = Tour::new(&[], &[]);
    tour.review_source = Some(Err(ExtensionError::new(
        "reviews.wrong-branch",
        "on `a\u{1b}[2J`,\nnot `b\u{202e}c`",
        ErrorClass::Refused,
    )));
    assert_eq!(
        tour.refusal(json!({ "on": "task/a" })),
        ExtensionError::new(
            "reviews.wrong-branch",
            "on `a\\u{1b}[2J`,\nnot `b\\u{202e}c`",
            ErrorClass::Refused,
        )
    );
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

/// The text of each code block of `markdown` outside a quote, with the
/// heading above it.
fn code_blocks(markdown: &str) -> Vec<(String, String)> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let (mut quoted, mut in_heading, mut in_code) = (0, false, false);
    let mut heading = String::new();
    let mut blocks = Vec::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quoted += 1,
            Event::End(TagEnd::BlockQuote(_)) => quoted -= 1,
            Event::Start(Tag::Heading { .. }) if quoted == 0 => {
                in_heading = true;
                heading.clear();
            }
            Event::End(TagEnd::Heading(_)) => in_heading = false,
            Event::Start(Tag::CodeBlock(_)) if quoted == 0 => {
                in_code = true;
                blocks.push((heading.clone(), String::new()));
            }
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Text(text) if in_code => blocks.last_mut().unwrap().1 += &text,
            Event::Text(text) if in_heading => heading += &text,
            _ => {}
        }
    }
    blocks
}

/// Each line of `runs` as a reader gets it: its sign, its number and itself,
/// with an escape character written out.
fn signed(runs: &[RunJson]) -> Vec<String> {
    let mut lines = Vec::new();
    for run in runs {
        let sign = if run.side == Side::Base { '-' } else { '+' };
        for (number, line) in (run.start..).zip(run.text.as_deref().unwrap().lines()) {
            let line = line.replace('\u{1b}', "\\u{1b}");
            lines.push(format!("{sign}{number}  {line}"));
        }
    }
    lines.sort();
    lines
}

/// The names of the files are not trusted either: three of them would open a
/// comment or a list.
#[test]
fn changed_lines_are_code_in_markdown() {
    let lines = |n: u32| {
        [
            format!("Vec<T> *x* _y_ &amp; [a](b) {n}"),
            format!("``` {n} ```` {n} `````"),
            format!("~~~ {n}"),
            format!("\ttab\t{n}"),
            format!("            deep {n}"),
            format!("trailing {n}   "),
            format!("    {n}\\"),
            format!("\u{1b}[{n}m"),
        ]
        .join("\n")
    };
    let code = |n: u32| format!("fn a() {{\n    r##\"\n{}\n\"##;\n}}\n", lines(n));
    let document = |n: u32| format!("# Item\n\n# File\n\n# Text\n\nIt:\n{}\n", lines(n));
    let files = |n: u32| {
        [
            ("- a.rs", code(n)),
            ("1. a.rs", code(n)),
            ("<!--.rs", code(n)),
            ("docs/a.md", document(n)),
            ("src/item.rs", format!("// docs/a.md#item\n{}", code(n))),
            ("src/whole.rs", format!("//! docs/a.md#file\n\n{}", code(n))),
        ]
        .map(|(path, text)| (path.to_string(), text))
    };
    let (base, head) = (files(1), files(2));
    let output = Tour::new(&borrowed(&base), &borrowed(&head)).show();
    let tour: TourJson = serde_json::from_value(output.clone()).unwrap();
    let mut places: Vec<(String, Vec<String>)> = Vec::new();
    for stop in &tour.stops {
        let changes = stop.text_changes.as_deref().unwrap();
        if !changes.is_empty() {
            places.push((stop.document.clone(), signed(changes)));
        }
        for code in &stop.code {
            places.push((code.path.clone(), signed(&code.changes)));
        }
    }
    for file in &tour.not_explained.code {
        let changes = file.items.iter().flat_map(|item| item.changes.clone());
        places.push((file.path.clone(), signed(&changes.collect::<Vec<_>>())));
    }
    assert_eq!(places.len(), 6, "{places:?}");

    let markdown = tour_display::show(&output).unwrap().markdown(&NoSpell);
    let found: Vec<(String, Vec<String>)> = code_blocks(&markdown)
        .into_iter()
        .map(|(heading, block)| {
            // The numbers are aligned, and a line can name an item.
            let lines = block.lines().map(|line| line.trim_start_matches(' '));
            let lines = lines.filter(|line| line.starts_with(['-', '+']));
            let mut lines: Vec<String> = lines.map(str::to_string).collect();
            lines.sort();
            (heading, lines)
        })
        .collect();
    assert_eq!(found.len(), places.len(), "{found:#?}\n{markdown}");
    for ((heading, lines), (path, expected)) in found.iter().zip(&places) {
        assert!(heading.contains(path), "{path}: {heading}");
        assert_eq!(lines, expected, "{path}");
    }
}

#[test]
fn the_text_of_an_added_section_is_there_once() {
    let head = [("docs/a.md", "# One\n\nthe only line\n")];
    let shown = text(&Tour::new(&[], &head).show());
    assert_eq!(shown.matches("the only line").count(), 1, "{shown}");
    assert!(shown.contains("Lines 1-3, all added."), "{shown}");
}

/// Nothing was there before, though no line of it is new.
#[test]
fn a_section_of_a_document_that_moved_is_added_at_its_new_path() {
    let citing = |path: &str| format!("// {path}#a\nfn a() {{}}\n");
    let base = [("docs/a.md", "# A\n"), ("a.rs", &citing("docs/a.md"))];
    let head = [("docs/b.md", "# A\n"), ("a.rs", &citing("docs/b.md"))];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        stops(&output),
        ["docs/b.md#a added", "  function a: -1-1, +1-1"]
    );
    let whole = &output["not_explained"]["whole_files"];
    assert_eq!(
        (&whole[0]["path"], &whole[0]["from"]),
        (&json!("docs/b.md"), &json!("docs/a.md"))
    );
}

/// A section in a block quote can stay while the one around it comes.
#[test]
fn lines_of_another_section_are_not_said_to_be_added_with_the_ones_around_them() {
    let base = [("docs/a.md", "> ## Quoted\n> old\n")];
    let head = [("docs/a.md", "# New\nfirst\n> ## Quoted\n> old\n\nlast\n")];
    let output = Tour::new(&base, &head).show();
    assert_eq!(
        stops(&output),
        ["docs/a.md#new added", "  text: +1-2, +5-6"]
    );
    let shown = text(&output);
    assert!(!shown.contains("all added"), "{shown}");
    assert!(shown.contains("+6  last\n"), "{shown}");
}

/// Its heading is what makes it new.
#[test]
fn lines_an_added_section_took_over_are_not_said_to_be_added() {
    let base = [("docs/a.md", "# One\nfirst\nkept\n")];
    let head = [("docs/a.md", "# One\nfirst\n# Two\nkept\n")];
    let tour = Tour::new(&base, &head);
    assert_eq!(stops(&tour.show()), ["docs/a.md#two added", "  text: +3-3"]);
    for shown in [text(&tour.show()), page(&tour)] {
        assert!(!shown.contains("all added"), "{shown}");
        assert_eq!(shown.matches("+3").count(), 1, "{shown}");
    }
}

/// What stands under `Its text` in the text of `tour` and on its page: each
/// paragraph, and each line of the block as it is indented there.
fn its_text(tour: &Tour) -> [Vec<String>; 2] {
    let shown = text(&tour.show());
    let (_, part) = shown
        .split_once("### Its text: ")
        .unwrap_or_else(|| panic!("no text: {shown}"));
    let part = part.split("\n#").next().unwrap();
    let lines = part.lines().skip(1).filter(|line| !line.is_empty());
    let lines = lines.map(|line| line.strip_prefix("    ").unwrap_or(line).to_string());

    let page = page(tour);
    let (_, part) = page.split_once("<h3>Its text</h3>").unwrap();
    let part = part.split("<h").next().unwrap();
    let part = part.split("</section>").next().unwrap();
    let (said, block) = part.split_once("<code>").unwrap();
    let said = said.split("<p>").skip(1);
    let said = said.map(|said| said.split_once("</p>").unwrap().0.to_string());
    let block = plain(block.split_once("</code>").unwrap().0);
    let block = block.lines().map(str::to_string);
    [lines.collect(), said.chain(block).collect()]
}

/// The lines of a block: `-3` and `+3` are the third line of `base` and of
/// `head`, `3` is that of `own`, and `…` stands for what is left out.
fn block(rows: &str, base: &str, head: &str, own: &str) -> Vec<String> {
    let digits = |row: &str| row.trim_start_matches(['-', '+', '…']).len();
    let width = rows.split(' ').map(digits).max().unwrap() + 1;
    rows.split(' ')
        .map(|row| {
            let of = match row.chars().next().unwrap() {
                '…' => return format!("{row:>width$}"),
                '-' => base,
                '+' => head,
                _ => own,
            };
            let number: usize = row.trim_start_matches(['-', '+']).parse().unwrap();
            format!("{row:>width$}  {}", of.lines().nth(number - 1).unwrap())
        })
        .collect()
}

/// A document of one section with `lines` lines.
fn long_section(lines: u32) -> String {
    let lines = (2..=lines).map(|n| format!("line {n}\n"));
    format!("# Long\n{}", lines.collect::<String>())
}

#[test]
fn a_long_section_shows_what_is_around_its_changes_and_how_much_is_not() {
    let document = long_section(40);
    let edited = |lines: &[u32]| {
        lines.iter().fold(document.clone(), |text, n| {
            text.replace(&format!("line {n}\n"), &format!("edited {n}\n"))
        })
    };
    let without = document.replace("line 20\n", "");
    let blank = document.replace("line 20\n", "line 20\n\n");
    let middle = "… 17 18 19 -20 +20 21 22 23 …";
    for (what, head, left_out, rows) in [
        (
            "the middle",
            edited(&[20]),
            "33 unchanged lines of 1-40",
            middle,
        ),
        (
            "the second line",
            edited(&[2]),
            "35 unchanged lines of 1-40",
            "1 -2 +2 3 4 5 …",
        ),
        (
            "the last line",
            edited(&[40]),
            "36 unchanged lines of 1-40",
            "… 37 38 39 -40 +40",
        ),
        (
            "a line deleted",
            without,
            "33 unchanged lines of 1-39",
            "… 17 18 19 -20 20 21 22 …",
        ),
        (
            "an empty line added",
            blank,
            "34 unchanged lines of 1-41",
            "… 18 19 20 +21 22 23 24 …",
        ),
        (
            "six lines between",
            edited(&[10, 17]),
            "26 unchanged lines of 1-40",
            "… 7 8 9 -10 +10 11 12 13 14 15 16 -17 +17 18 19 20 …",
        ),
        (
            "seven lines between",
            edited(&[10, 18]),
            "26 unchanged lines of 1-40",
            "… 7 8 9 -10 +10 11 12 13 … 15 16 17 -18 +18 19 20 21 …",
        ),
    ] {
        let tour = Tour::new(&[("docs/a.md", &document)], &[("docs/a.md", &head)]);
        let mut expected = vec![format!("{left_out} left out:")];
        expected.extend(block(rows, &document, &head, &head));
        for shown in its_text(&tour) {
            assert_eq!(shown, expected, "{what}");
        }
        // The JSON has every line.
        let output = tour.show();
        let stop = &serde_json::from_value::<TourJson>(output).unwrap().stops[0];
        let there = stop.text.iter().flatten().map(|lines| count(&lines.text));
        let changes = stop.text_changes.iter().flatten();
        let added = changes.filter(|run| run.side == Side::Head);
        let added = added.map(|run| count(run.text.as_deref().unwrap()));
        assert_eq!(there.chain(added).sum::<u32>(), count(&head), "{what}");
    }

    // The same when changed code cites it.
    let (cited, head) = ("// docs/a.md#long\nfn a() { 1 }\n", edited(&[20]));
    let tour = Tour::new(
        &[("docs/a.md", &document), ("a.rs", cited)],
        &[("docs/a.md", &head), ("a.rs", &cited.replace('1', "2"))],
    );
    let mut expected = vec!["33 unchanged lines of 1-40 left out:".to_string()];
    expected.extend(block(middle, &document, &head, &head));
    assert_eq!(its_text(&tour), [expected.clone(), expected]);

    // One that is around its change as a whole, and one of a line more.
    for (lines, left_out, rows) in [
        (7, None, "1 2 3 -4 +4 5 6 7"),
        (
            8,
            Some("1 unchanged line of 1-8 left out:"),
            "1 2 3 -4 +4 5 6 7 …",
        ),
    ] {
        let base = long_section(lines);
        let head = base.replace("line 4\n", "edited 4\n");
        let tour = Tour::new(&[("docs/a.md", &base)], &[("docs/a.md", &head)]);
        let mut expected: Vec<String> = left_out.map(str::to_string).into_iter().collect();
        expected.extend(block(rows, &base, &head, &head));
        assert_eq!(its_text(&tour), [expected.clone(), expected]);
    }
}

/// The numbers of the two sides are apart from there on.
#[test]
fn a_deleted_line_stands_where_it_was_after_lines_were_added() {
    let base = long_section(40);
    let head = base
        .replace("line 5\n", "line 5\none\ntwo\nthree\n")
        .replace("line 20\n", "");
    let tour = Tour::new(&[("docs/a.md", &base)], &[("docs/a.md", &head)]);
    let rows = "… 3 4 5 +6 +7 +8 9 10 11 … 20 21 22 -20 23 24 25 …";
    let mut expected = vec!["27 unchanged lines of 1-42 left out:".to_string()];
    expected.extend(block(rows, &base, &head, &head));
    assert_eq!(its_text(&tour), [expected.clone(), expected]);
}

#[test]
fn a_section_in_pieces_or_without_its_heading_shows_its_own_lines() {
    let base = "# One\nfirst\n> ## Quoted\n> old\n\nlast\n";
    let head = base.replace("last", "final");
    let tour = Tour::new(&[("docs/a.md", base)], &[("docs/a.md", &head)]);
    assert_eq!(
        tour.show()["stops"][0]["text"],
        json!([
            { "start": 1, "end": 2, "text": "# One\nfirst\n" },
            { "start": 5, "end": 5, "text": "\n" }
        ])
    );
    let expected = block("1 2 5 -6 +6", base, &head, &head);
    assert_eq!(its_text(&tour), [expected.clone(), expected]);

    // What is left of a removed section has the numbers it had.
    let base = "# One\nfirst\n# Two\nkept\n";
    let head = "# One\nfirst\nkept\n";
    let tour = Tour::new(&[("docs/a.md", base)], &[("docs/a.md", head)]);
    let output = tour.show();
    assert_eq!(stops(&output), ["docs/a.md#two removed", "  text: -3-3"]);
    assert_eq!(
        output["stops"][0]["text"],
        json!([{ "start": 4, "end": 4, "text": "kept\n" }])
    );
    let expected = block("-3 4", base, head, base);
    assert_eq!(its_text(&tour), [expected.clone(), expected]);
}

/// No part of it says more of the code than another.
#[test]
fn a_long_section_that_did_not_change_is_shown_whole() {
    let document = long_section(40);
    let cited = "// docs/a.md#long\nfn a() { 1 }\n";
    let tour = Tour::new(
        &[("docs/a.md", &document), ("a.rs", cited)],
        &[("docs/a.md", &document), ("a.rs", &cited.replace('1', "2"))],
    );
    let shown = text(&tour.show());
    let quoted = document.lines().map(|line| format!("  > {line}\n"));
    // A line of the quote in the text stands for each of the document.
    let quoted: String = quoted.skip(1).collect();
    assert!(shown.contains(&quoted), "{quoted}: {shown}");
    let page = page(&tour);
    assert!(page.contains(document.trim_end()), "{page}");
    for shown in [shown, page] {
        assert!(!shown.contains("left out"), "{shown}");
        assert!(!shown.contains("Its text"), "{shown}");
    }
}

/// A title, a heading and the words of a citation are extracts of a line, not
/// the line.
#[test]
fn the_json_has_each_changed_line_once() {
    let code = |of: &str| -> String {
        let one = |n: u32| {
            format!("fn f{n}() {{ // {of} {n} a\n    1; // {of} {n} b\n}} // {of} {n} c\n")
        };
        (0..4).map(one).collect()
    };
    let cited = "// docs/new.md#added -- cited 1\nfn cited() {} // cited 2\n";
    let (gone, new) = (code("gone"), format!("{}{cited}", code("new")));
    let added = "Above 1.\nAbove 2.\n# Added\nBelow 1.\n## Beneath\nBelow 2.\n";
    let long = long_section(40);
    let edited = long
        .replace("line 12\n", "edited 12\nand more\n")
        .replace("line 30\n", "edited 30\n");
    let tour = Tour::new(
        &[("gone.rs", &gone), ("docs/long.md", &long)],
        &[
            ("new.rs", &new),
            ("docs/new.md", added),
            ("docs/long.md", &edited),
        ],
    );
    let output = tour.show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    assert_eq!(shown.stops.len(), 4);
    assert_eq!(unexplained(&output).len(), 2);
    let json = output.to_string();
    let in_long = "line 12\nline 30\nedited 12\nand more\nedited 30\n";
    let all = [&gone, &new, added, in_long].concat();
    for line in all.split_inclusive('\n') {
        let written = json!(line).to_string();
        let written = written.trim_matches('"');
        assert_eq!(json.matches(written).count(), 1, "{line}: {output:#}");
    }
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
        "files": 3, "lines": 7, "sections": 2, "documents": 1, "undiffed": ["big.txt"],
        "unlisted": [
            {
                "list": "partly_parsed", "reason": null, "count": 12, "lines": 0,
                "first": "a.rs", "last": "z.rs"
            }
        ]
    });
    output["not_explained"]["code"][0]["items"][0]["changes"][0]["text"] = Value::Null;
    output["links_note"] = json!("unreadable");
    // One of the two is enough to say it.
    for (lines, sections) in [(7, 0), (0, 2)] {
        let mut one = output.clone();
        one["omitted"]["lines"] = json!(lines);
        one["omitted"]["sections"] = json!(sections);
        let said = format!("{lines} changed lines and {sections} sections are named without");
        assert!(text(&one).contains(&said), "{said}");
    }
    let shown = text(&output);
    for said in [
        "3 files are listed as not analysed",
        "7 changed lines and 2 sections",
        "Too many headings to hold: 1 document is not read.",
        "files read in part to list them all: 12 more, from a.rs to z.rs.",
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
    let odd = format!("odd-{}.rs", NOT_UTF8[0]);
    let kinds: [(&str, &[&str]); 9] = [
        (&odd, RUST),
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
        let files = |side: &BTreeMap<&str, String>, rev, repo| {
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
            add(&stop.document, stop.text_changes.as_deref().unwrap());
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
        // The rest of a section's text has none of them.
        for stop in &tour.stops {
            let (side, files) = match stop.status {
                Status::Removed => (Side::Base, &base),
                _ => (Side::Head, &head),
            };
            for lines in stop.text.as_deref().unwrap() {
                let own = files[&*stop.document].split_inclusive('\n');
                let own = own.skip(usize::try_from(lines.start).unwrap() - 1);
                let own = own.take(usize::try_from(lines.end - lines.start).unwrap() + 1);
                assert_eq!(lines.text, own.collect::<String>());
                for line in lines.start..=lines.end {
                    let line = (stop.document.clone(), side, line);
                    assert!(!found.contains(&line), "{line:?} changed: {stop:#?}");
                }
            }
        }

        let mut whole: BTreeSet<&str> = BTreeSet::new();
        for file in &not.whole_files {
            whole.insert(&file.path);
            whole.extend(file.from.as_deref());
        }
        let mut wanted = BTreeSet::new();
        for (path, _) in kinds {
            let shown = listed(path);
            if whole.contains(&*shown) {
                continue;
            }
            let changes = match (base.get(path), head.get(path)) {
                (Some(was), Some(is)) => Changes::between(was.as_bytes(), is.as_bytes(), true),
                (Some(was), None) => Changes::deletion(count(was)),
                (None, Some(is)) => Changes::addition(count(is)),
                (None, None) => continue,
            };
            for hunk in changes.hunks() {
                for side in [Side::Base, Side::Head] {
                    let lines = hunk.on(side).clone().map(|line| line + 1);
                    put(&mut wanted, &shown, side, lines);
                }
            }
        }
        assert_eq!(found, wanted, "{base:#?} {head:#?}");
    }
}

/// What a tour names, with the directory of the code taken out of the paths:
/// how many lines of each file changed, the files changed as a whole, the
/// lines with a broken citation, and the sections changed without their code.
#[derive(Debug, PartialEq)]
struct Named {
    changed: BTreeMap<String, u32>,
    whole: Vec<(String, Option<String>)>,
    broken: BTreeSet<(String, u32)>,
    sections: BTreeSet<(String, Option<String>)>,
}

impl Named {
    fn new(tour: &TourJson, directory: &str) -> Named {
        let short = |path: &str| path.replacen(directory, "", 1);
        let changed = changed_by_file(tour).into_iter();
        let not = &tour.not_explained;
        let whole = not.whole_files.iter();
        let broken = not.broken.iter().map(|found| &found.citation);
        let broken = broken.map(|found| (short(&found.path), found.line));
        let more = not.more_broken.iter().flat_map(|found| {
            let lines = found.lines.iter();
            lines.map(|line| (short(&found.path), *line))
        });
        let sections = not.sections.iter();
        let sections = sections.map(|found| (found.document.clone(), found.heading.clone()));
        let more_sections = not.more_sections.iter().flat_map(|found| {
            let headings = found.headings.iter();
            headings.map(|heading| (found.document.clone(), heading.clone()))
        });
        let mut all = Named {
            changed: changed.map(|(path, lines)| (short(path), lines)).collect(),
            whole: whole
                .map(|file| (short(&file.path), file.from.as_deref().map(short)))
                .collect(),
            broken: broken.collect(),
            sections: sections.collect(),
        };
        // One line may hold a citation that is shown and one that is not.
        all.broken.extend(more);
        for section in more_sections {
            assert!(all.sections.insert(section.clone()), "{section:?}");
        }
        all
    }
}

/// One change twice: under paths so long that every limit is reached, and
/// under short ones that reach none. Both tours have to name the same, and the
/// text and the page of the first each file with how many of its lines
/// changed.
#[test]
fn a_tour_that_reaches_its_limits_names_all_that_one_without_them_does() {
    let mut seeded = Seeded(0x2545_f491_4f6c_dd1d);
    let titles: Vec<String> = ["One", "Two", "Three", "Four"]
        .iter()
        .map(|title| format!("# {title} {}\n", "x".repeat(1_500)))
        .collect();
    let parts = [
        "text\n", "\n", &titles[0], &titles[1], &titles[2], &titles[3],
    ];
    let short = "code/";
    let long = long_path("").replacen("d/", "code/", 1);
    for _ in 0..2 {
        // The path beneath the directory of the code, and both contents.
        let mut code: Vec<(String, Option<String>, Option<String>)> = Vec::new();
        let some = |seeded: &mut Seeded, text| (seeded.below(8) > 0).then_some(text);
        for n in 0..260 {
            let (was, is) = (seeded.file(RUST), seeded.file(RUST));
            let sides = (some(&mut seeded, was), some(&mut seeded, is));
            code.push((format!("a{n}.rs"), sides.0, sides.1));
            let text: &[&str] = &["a\n", "b\n", "c\n"];
            let (was, is) = (seeded.file(text), seeded.file(text));
            let sides = (some(&mut seeded, was), some(&mut seeded, is));
            code.push((format!("b{n}.txt"), sides.0, sides.1));
            let gone = "// docs/0-calm.md#gone\n".repeat(1 + n % 2);
            let calm = format!("// docs/0-calm.md#calm\nfn a() {{}}\n{gone}");
            code.push((format!("c{n}.rs"), Some(calm.clone()), Some(calm)));
            code.push((format!("d{n}.png"), None, Some(format!("\0{n}"))));
            code.push((format!("e{n}.txt"), Some(format!("moved {n}")), None));
            code.push((format!("f{n}.txt"), None, Some(format!("moved {n}"))));
        }
        // Fewer and fewer places, until the room for their numbers is full.
        for (n, count) in [4_000, 500, 500, 100, 100, 100, 20, 20, 20, 20, 20]
            .into_iter()
            .enumerate()
        {
            let lines = |of: &str| -> String {
                let lines = (0..count).map(|line| format!("{line}\n{of}\n"));
                lines.collect()
            };
            let name = format!("b/{n:02}.txt");
            code.push((name, Some(lines("a")), Some(lines("b"))));
        }
        let documents: Vec<(String, String, String)> = (0..150)
            .map(|n| {
                let path = format!("docs/{n:03}.md");
                (path, seeded.file(&parts), seeded.file(&parts))
            })
            .collect();
        let tour = |directory: &str| {
            // The first document, so that there is room for its citations.
            let calm = |text: &str| format!("# Calm\n{text}\n");
            let repo = Tour::new(
                &[("docs/a.md", "# One\n"), ("docs/0-calm.md", &calm("a"))],
                &[
                    ("docs/a.md", "# One\n# Two\n"),
                    ("docs/0-calm.md", &calm("b")),
                ],
            )
            .repo;
            let repo = code.iter().fold(repo, |repo, (name, was, is)| {
                let path = format!("{directory}{name}");
                let sides = [(BASE, was), (HEAD, is)].into_iter();
                sides.fold(repo, |repo, (rev, text)| match text {
                    Some(text) => repo.with_file(rev, &path, text),
                    None => repo,
                })
            });
            Tour::of(documents.iter().fold(repo, |repo, (path, was, is)| {
                repo.with_file(BASE, path, was).with_file(HEAD, path, is)
            }))
        };

        let whole = tour(short).show();
        let whole: TourJson = serde_json::from_value(whole).unwrap();
        assert_eq!(whole.omitted.files, 0);
        assert_eq!(whole.not_explained.more_broken, []);
        assert_eq!(whole.not_explained.more_sections, []);

        let cut = tour(&long);
        let output = cut.show();
        let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
        assert_eq!(Named::new(&shown, &long), Named::new(&whole, short));
        let calm = |tour: &TourJson| {
            let mut sections = tour.not_explained.sections.iter();
            let calm = sections.find(|found| found.document == "docs/0-calm.md");
            let calm = calm.unwrap();
            let shown = u32::try_from(calm.citations.len()).unwrap();
            (shown + calm.more_citations, calm.more_citations > 0)
        };
        assert_eq!((calm(&whole), calm(&shown)), ((260, false), (260, true)));

        let not = &shown.not_explained;
        let page = page(&cut);
        let mut rest = page.as_str();
        let linked = not.whole_files.iter().filter(|file| {
            let found = rest.split_once(&format!(">{}", file.path));
            rest = found.unwrap_or_else(|| panic!("no {}", file.path)).1;
            rest.starts_with("</a>")
        });
        let linked = linked.count();
        let without_numbers = not
            .not_analysed
            .iter()
            .filter(|file| file.changes.is_empty());
        for (limit, over) in [
            ("places", shown.omitted.files > 100),
            ("numbers", without_numbers.count() > 100),
            ("broken", not.more_broken.len() > 100),
            ("sections", !not.more_sections.is_empty()),
            ("links", (1..not.whole_files.len()).contains(&linked)),
        ] {
            assert!(over, "the limit of {limit} is not reached");
        }
        let lines = not.not_analysed.iter().map(|file| {
            let more = if file.lines == 1 { "" } else { "s" };
            let reason = file.reason;
            format!("{}: {reason}: {} changed line{more}", file.path, file.lines)
        });
        let whole_files = not
            .whole_files
            .iter()
            .map(|file| format!("{}: ", file.path));
        let cites = "too many to show what each cites: line";
        let broken = not.more_broken.iter();
        let broken = broken.map(|found| {
            let more = if found.lines.len() == 1 { "" } else { "s" };
            format!("{}: {cites}{more} {}", found.path, found.lines[0])
        });
        // A file is there once, with all its lines.
        let once: BTreeSet<&str> = not.more_broken.iter().map(|file| &file.path[..]).collect();
        assert_eq!(once.len(), not.more_broken.len());
        let cited = "too many to show what cites each: ";
        let sections = not.more_sections.iter();
        let sections = sections.map(|found| format!("{}: {cited}", found.document));
        let all: Vec<String> = lines
            .chain(whole_files)
            .chain(broken)
            .chain(sections)
            .collect();
        for shown in [text(&output), page.replace("</a>", "")] {
            // Each after the one before: there are too many to look for from
            // the start.
            let mut rest = shown.as_str();
            for said in &all {
                let found = rest.split_once(said);
                rest = found.unwrap_or_else(|| panic!("no {said}")).1;
            }
        }
    }
}

/// The sentence for the end `rest` of the list of `what`.
fn ended(what: &str, rest: &UnlistedJson) -> String {
    let lines = match rest.lines {
        0 => String::new(),
        lines => format!(" with {lines} changed lines"),
    };
    format!(
        "Too many {what} to list them all: {} more{lines}, from {} to {}.",
        rest.count, rest.first, rest.last
    )
}

/// What an end of a list says of `names`, those not in it: how many there are,
/// and the first and the last, each without its start.
fn left_out(names: &[String]) -> (usize, String, String) {
    let short = |name: &String| format!("…{}", &name[name.len() - 200..]);
    let ends = (names.first().map(short), names.last().map(short));
    (names.len(), ends.0.unwrap(), ends.1.unwrap())
}

/// `rest` as [`left_out`] has it.
fn counted(rest: &UnlistedJson) -> (usize, String, String) {
    let count = usize::try_from(rest.count).unwrap();
    (count, rest.first.clone(), rest.last.clone())
}

#[test]
fn each_list_without_room_for_every_name_says_which_it_leaves_out() {
    let name = |kind: &str, n: usize| long_path(&format!("{kind}{n:04}"));
    let total = 2_600;
    // Two lines with broken citations each, of which one has two.
    let citing = "// docs/a.md#one docs/a.md#two\nfn a() {}\n// docs/a.md#one\nfn b() {}\n";
    let repo = (0..total).fold(Tour::new(&[], &[]).repo, |repo, n| {
        let code = name("c", n) + ".rs";
        repo.with_file(HEAD, &(name("t", n) + ".txt"), "1\n2\n3\n")
            .with_bytes(HEAD, &(name("w", n) + ".png"), format!("\0{n}").as_bytes())
            .with_file(BASE, &code, citing)
            .with_file(HEAD, &code, citing)
    });
    let tour = Tour::of(repo);
    let Answer { output, warnings } = tour.answer(json!({}));
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let not = &shown.not_explained;

    let texts: Vec<String> = not.not_analysed.iter().map(|f| f.path.clone()).collect();
    let whole: Vec<String> = not.whole_files.iter().map(|f| f.path.clone()).collect();
    let mut broken: Vec<String> = Vec::new();
    for found in &not.broken {
        broken.push(format!("{}:{}", found.citation.path, found.citation.line));
    }
    for found in &not.more_broken {
        let lines = found.lines.iter();
        broken.extend(lines.map(|line| format!("{}:{line}", found.path)));
    }
    // The room for detail may end between the two citations of one line.
    broken.dedup();
    let lines = |n: usize| [1, 3].map(|line| format!("{}.rs:{line}", name("c", n)));
    let all = [
        (0..total).map(|n| name("t", n) + ".txt").collect(),
        (0..total).map(|n| name("w", n) + ".png").collect(),
        (0..total).flat_map(lines).collect::<Vec<String>>(),
    ];
    let of = [
        "files not analysed",
        "files changed as a whole",
        "lines with a citation that names no section",
    ];
    let lists = [List::NotAnalysed, List::WholeFiles, List::MoreBroken];
    let (page, text) = (page(&tour), text(&output));
    let ends = &shown.omitted.unlisted;
    assert_eq!(ends.iter().map(|rest| rest.list).collect::<Vec<_>>(), lists);
    for ((listed, all), (rest, what)) in [&texts, &whole, &broken]
        .into_iter()
        .zip(&all)
        .zip(ends.iter().zip(of))
    {
        // The first names in order are there, and the others are counted.
        assert!(listed.len() > 1_000, "{what}: {}", listed.len());
        assert!(*listed == all[..listed.len()], "{what}");
        assert_eq!(counted(rest), left_out(&all[listed.len()..]), "{what}");
        let said = ended(what, rest);
        assert!(page.contains(&said) && text.contains(&said), "{said}");
        assert!(warnings.contains(&said), "{said}: {warnings:?}");
    }
    let lines = 3 * (total - texts.len());
    assert_eq!(
        ends.iter().map(|rest| rest.lines).collect::<Vec<_>>(),
        [u32::try_from(lines).unwrap(), 0, 0]
    );
    // The line at the top has them all.
    let top = format!(
        "{} not analysed. Files changed as a whole: {}. Files of these kinds that are not \
         listed: {}.",
        3 * total,
        whole.len(),
        total - whole.len()
    );
    assert!(page.contains(&top) && text.contains(&top), "{top}");
}

/// Its two sides are not analysed for reasons of their own.
#[test]
fn a_file_left_out_with_two_reasons_is_counted_once() {
    let name = |n: usize| long_path(&format!("{n:04}.rs"));
    let total = 2_600;
    let repo = (0..total).fold(Tour::new(&[], &[]).repo, |repo, n| {
        repo.with_bytes(BASE, &name(n), b"\xe9\n")
            .with_file(HEAD, &name(n), "fn a() {}\n")
    });
    let tour = Tour::of(repo);
    let output = tour.show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let files = &shown.not_explained.not_analysed;
    let mut listed: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    listed.dedup();
    let placed = total - usize::try_from(shown.omitted.files).unwrap();
    // A file is there with both of its reasons, or not at all.
    assert!((1..listed.len()).contains(&placed), "{placed}");
    assert_eq!(files.len(), placed + 2 * (listed.len() - placed));
    let all: Vec<String> = (0..total).map(name).collect();
    assert!(listed == all[..listed.len()]);
    let [rest] = &shown.omitted.unlisted[..] else {
        panic!("{:?}", shown.omitted.unlisted)
    };
    assert_eq!(counted(rest), left_out(&all[listed.len()..]));
    assert_eq!(rest.lines, 2 * rest.count);
    let said = ended("files not analysed", rest);
    let top = format!("{} not analysed.", 2 * total - placed);
    for shown in [text(&output), page(&tour)] {
        assert!(
            shown.contains(&said) && shown.contains(&top),
            "{said} {top}"
        );
    }
}

#[test]
fn the_sections_without_room_for_their_names_are_counted() {
    let heading = |n: usize| format!("{}{n:05}", "x".repeat(400));
    let (documents, each) = (30, 1_000);
    let path = |n: usize| format!("docs/{n:02}.md");
    // The last document has no heading, and too many changes with too long a
    // name for what is left of any room.
    let above = format!("docs/{}.md", "z".repeat(1_000));
    let lines = |line: &str| format!("{line}\nsame\n").repeat(3_000);
    let repo = (0..documents).fold(Tour::new(&[], &[]).repo, |repo, document| {
        let sections = (0..each).map(|n| format!("# {}\n", heading(document * each + n)));
        repo.with_file(HEAD, &path(document), &sections.collect::<String>())
    });
    let repo = repo
        .with_file(BASE, &above, &lines("old"))
        .with_file(HEAD, &above, &lines("new"));
    let tour = Tour::of(repo);
    let Answer { output, warnings } = tour.answer(json!({}));
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let not = &shown.not_explained;
    let name = |document: &str, heading: &Option<String>| {
        format!("{document}#{}", heading.as_deref().unwrap())
    };
    let sections = not.sections.iter();
    let mut named: BTreeSet<String> = sections
        .map(|found| name(&found.document, &found.heading))
        .collect();
    let detailed = named.len();
    for found in &not.more_sections {
        for heading in &found.headings {
            let new = named.insert(name(&found.document, heading));
            assert!(new, "{} {heading:?} is there twice", found.document);
        }
    }
    assert!((1..named.len()).contains(&detailed), "{detailed}");
    let all: Vec<String> = (0..documents * each)
        .map(|n| format!("{}#{}", path(n / each), heading(n)))
        .chain([above])
        .collect();
    assert!(named.iter().eq(&all[..named.len()]));
    let [rest] = &shown.omitted.unlisted[..] else {
        panic!("{:?}", shown.omitted.unlisted)
    };
    assert_eq!((rest.list, rest.lines), (List::MoreSections, 0));
    assert_eq!(counted(rest), left_out(&all[named.len()..]));
    let said = ended("sections changed without the code citing them", rest);
    assert!(warnings.contains(&said), "{said}: {warnings:?}");
    assert!(page(&tour).contains(&said) && text(&output).contains(&said));
}

/// A document of 1 MiB there is no room for the headings of.
fn no_room() -> String {
    "# a\n".repeat(MIB / 4 - 2)
}

#[test]
fn a_document_without_room_for_its_headings_is_named_with_what_is_not_known_of_it() {
    let headings = no_room();
    let citing = |document: &str, body: &str| {
        format!("// {document}#a\nfn a() {{ {body} }}\n// {document}#never\nfn b() {{}}\n")
    };
    let [big, gone, small] = ["docs/big.md", "docs/gone.md", "docs/small.md"];
    let [calm, dead] = [citing(big, "1"), citing(big, "1") + &citing(gone, "1")];
    let mut tour = Tour::new(
        &[
            (big, &headings),
            (gone, &headings),
            (small, "# A\n"),
            ("calm.rs", &calm),
            ("changed.rs", &citing(big, "1")),
            ("dead.rs", &dead),
            ("small.rs", &citing(small, "1")),
        ],
        &[
            (big, &format!("{headings}one\ntwo\n")),
            (small, "# A\nnew\n"),
            ("calm.rs", &calm),
            ("changed.rs", &citing(big, "2")),
            ("small.rs", &citing(small, "1")),
        ],
    );
    tour.notes = vec![(
        "a",
        "---\ntitle: A\n---\n\n[a](rdm:src/docs/big.md#a)\n".to_string(),
    )];
    let Answer { output, warnings } = tour.answer(json!({}));
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let not = &shown.not_explained;
    let deleted = u32::try_from(MIB / 4 - 2).unwrap();
    let no_room = Reason::TooManyHeadings;
    assert_eq!(
        not_analysed(&shown),
        [
            ("big.md".to_string(), no_room, 2, true),
            ("gone.md".to_string(), no_room, deleted, true),
        ]
    );
    // The code is at the section it says it is of, and not called uncited.
    assert_eq!(
        stops(&output),
        [
            "docs/big.md#a not-read",
            "  function a: -2-2, +2-2",
            "  gone  function a: -1-2",
            "docs/big.md#never not-read",
            "  gone  function b: -3-4",
            "docs/gone.md#a not-read",
            "  gone  function a: -5-6",
            "docs/gone.md#never not-read",
            "  gone  function b: -7-8",
            "docs/small.md#a changed",
            "  text: +2-2",
        ]
    );
    assert_eq!(unexplained(&output), [""; 0]);
    let stop = &shown.stops[0];
    assert_eq!((stop.lines.start, stop.lines.end), (0, 0));
    assert_eq!((&stop.title, &stop.text_changes), (&None, &None));
    assert_eq!(stop.linked_from.as_ref().unwrap()[0].document, "note/a");
    // Two citations in each of the two files of the head.
    assert_eq!(
        output["not_explained"]["unread"],
        json!([{ "document": big, "reason": "too-many-headings", "citations": 4 }])
    );
    let broken = not.broken.iter();
    let broken: Vec<_> = broken
        .map(|found| found.citation.document.as_str())
        .collect();
    assert_eq!((broken, not.more_broken.len()), (vec![small], 0));
    assert_eq!((shown.omitted.documents, shown.omitted.sections), (2, 0));

    let left_out = "Too many headings to hold: 2 documents are not read.";
    assert!(warnings.iter().any(|said| said == left_out), "{warnings:?}");
    let page = page(&tour);
    for shown in [text(&output), plain(&page)] {
        for said in [
            "docs/big.md: no room for its headings: 2 changed lines",
            "docs/gone.md: no room for its headings: 262142 changed lines",
            "docs/big.md: no room for its headings: 4 citations not looked up, so any may be broken",
            "Cited documents not read",
            "(not read)",
            "Its document was not read, so nobody knows whether it has this section.",
            left_out,
        ] {
            assert!(shown.contains(said), "{said}: {shown}");
        }
        assert!(!shown.contains("too much to show"), "{shown}");
    }
    // Nothing leads to a section that may not be there.
    assert!(page.contains("<h2>docs/big.md#a "), "{page}");
}

#[test]
fn documents_without_room_for_headings_or_names_are_counted_apart() {
    let name = |n: usize| format!("docs/{}", long_path(&format!("{n:04}")));
    let headings = "# a\n".repeat(1_000);
    let changed = format!("{headings}one\ntwo\n");
    let document = |n: usize| name(n) + ".md";
    let other = |n: usize| name(n) + ".txt";
    let total = 2_800;
    let repo = (0..total).fold(Tour::new(&[], &[]).repo, |repo, n| {
        let document = document(n);
        let code = format!("// {document}#a\nfn a() {{}}\n// {document}#never\nfn b() {{}}\n");
        let path = format!("src/{n:04}.rs");
        repo.with_file(BASE, &document, &headings)
            .with_file(HEAD, &document, &changed)
            .with_file(HEAD, &other(n), "1\n2\n3\n")
            .with_file(BASE, &path, &code)
            .with_file(HEAD, &path, &code)
    });
    let tour = Tour::of(repo);
    let Answer { output, warnings } = tour.answer(json!({}));
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let not = &shown.not_explained;
    let left = usize::try_from(shown.omitted.documents).unwrap();
    let fits = total - left;
    assert!(fits > 0);
    let of = |headings: bool| -> Vec<String> {
        let files = not.not_analysed.iter();
        let files = files.filter(|file| (file.reason == Reason::TooManyHeadings) == headings);
        files.map(|file| file.path.clone()).collect()
    };
    let unread = not.unread.iter().map(|found| found.document.clone());
    let lists: [Vec<String>; 3] = [of(false), of(true), unread.collect()];
    let documents: Vec<String> = (fits..total).map(document).collect();
    let all = [
        (0..total).map(other).collect(),
        documents.clone(),
        documents,
    ];
    assert!(not.unread.iter().all(|found| found.citations == 2));
    // No citation of one that was not read is called broken.
    assert_eq!(not.broken.len() + not.more_broken.len(), fits);

    let (page, text) = (page(&tour), text(&output));
    let ends = &shown.omitted.unlisted;
    let kinds: Vec<_> = ends.iter().map(|rest| (rest.list, rest.reason)).collect();
    assert_eq!(
        kinds,
        [
            (List::NotAnalysed, None),
            (List::NotAnalysed, Some(Reason::TooManyHeadings)),
            (List::Unread, None),
        ]
    );
    let of = [
        (
            "files not analysed for other reasons than their headings",
            3,
        ),
        ("changed documents without room for their headings", 2),
        ("cited documents not read", 0),
    ];
    for ((listed, all), (rest, (what, lines))) in lists.iter().zip(&all).zip(ends.iter().zip(of)) {
        assert!(listed.len() > 1_000, "{what}: {}", listed.len());
        assert!(*listed == all[..listed.len()], "{what}");
        assert_eq!(counted(rest), left_out(&all[listed.len()..]), "{what}");
        assert_eq!(rest.lines, lines * rest.count, "{what}");
        let said = ended(what, rest);
        assert!(page.contains(&said) && text.contains(&said), "{said}");
        assert!(warnings.contains(&said), "{said}: {warnings:?}");
    }
    let top = format!("{} not analysed.", 3 * total + 2 * left);
    assert!(page.contains(&top) && text.contains(&top), "{top}");
}

#[test]
fn other_files_do_not_push_out_a_document_without_room_for_its_headings() {
    let name = |n: usize| format!("docs/{}", long_path(&format!("{n:04}")));
    let [between, after] = [1_300, 2_601].map(|n| name(n) + ".md");
    let headings = no_room();
    let repo = Tour::new(
        &[(&between, &headings)],
        &[(&between, &format!("{headings}one\n")), (&after, &headings)],
    )
    .repo;
    let others = (0..=2_600).filter(|n| *n != 1_300);
    let others: Vec<String> = others.map(|n| name(n) + ".txt").collect();
    let repo = others
        .iter()
        .fold(repo, |repo, path| repo.with_file(HEAD, path, "1\n"));
    let output = Tour::of(repo).show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    let files = shown.not_explained.not_analysed.iter();
    let (documents, listed): (Vec<_>, Vec<_>) =
        files.partition(|file| file.reason == Reason::TooManyHeadings);
    let documents: Vec<_> = documents
        .iter()
        .map(|file| (&file.path[..], file.lines))
        .collect();
    assert_eq!(documents, [(&between[..], 1), (&after[..], 262_142)]);
    let [rest] = &shown.omitted.unlisted[..] else {
        panic!("{:?}", shown.omitted.unlisted)
    };
    assert_eq!((rest.list, rest.reason), (List::NotAnalysed, None));
    assert_eq!(counted(rest), left_out(&others[listed.len()..]));
    assert_eq!(rest.lines, rest.count);
    let said = ended(
        "files not analysed for other reasons than their headings",
        rest,
    );
    assert!(text(&output).contains(&said), "{said}");
}

#[test]
fn a_cited_document_over_a_mebibyte_is_not_read() {
    let long = format!("# Long\n\n{}\n", "x".repeat(MIB));
    let citing = "// docs/long.md#long\nfn a() { 1 }\n";
    let calm = "// docs/long.md#long\nfn a() {}\n// docs/long.md#never\nfn b() {}\n";
    let document = ("docs/long.md", &long[..]);
    let tour = Tour::new(
        &[document, ("a.rs", citing), ("calm.rs", calm)],
        &[
            document,
            ("a.rs", &citing.replace('1', "2")),
            ("calm.rs", calm),
        ],
    );
    let output = tour.show();
    assert_eq!(
        stops(&output),
        ["docs/long.md#long not-read", "  function a: -2-2, +2-2"]
    );
    let not = &output["not_explained"];
    assert_eq!(
        not["unread"],
        json!([{ "document": "docs/long.md", "reason": "too-large", "citations": 3 }])
    );
    // The document did not change, and one of its citations names no section.
    for none in ["not_analysed", "broken", "more_broken"] {
        assert_eq!(not[none], json!([]), "{none}");
    }
    assert_eq!(output["omitted"]["documents"], 0);
    let said = "docs/long.md: over 1 MiB: 3 citations not looked up, so any may be broken";
    for shown in [text(&output), plain(&page(&tour))] {
        assert!(shown.contains(said), "{shown}");
        assert!(!shown.contains("Too many headings"), "{shown}");
    }
}

#[test]
fn a_document_over_a_mebibyte_on_one_side_is_not_read_on_either() {
    let long = format!("# Long\n\n{}\n", "x".repeat(MIB));
    let short = "# Long\n\nx\n";
    let citing = |document: &str| format!("// docs/{document}.md#long\nfn a() {{ 1 }}\n");
    let [shrinks, grows] = ["shrinks", "grows"].map(citing);
    let tour = Tour::new(
        &[
            ("docs/grows.md", short),
            ("docs/shrinks.md", &long),
            ("grows.rs", &grows),
            ("shrinks.rs", &shrinks),
        ],
        &[
            ("docs/grows.md", &long),
            ("docs/shrinks.md", short),
            ("grows.rs", &grows.replace('1', "2")),
            ("shrinks.rs", &shrinks.replace('1', "2")),
        ],
    );
    let output = tour.show();
    let shown: TourJson = serde_json::from_value(output.clone()).unwrap();
    assert_eq!(
        not_analysed(&shown),
        ["grows.md", "shrinks.md"].map(|name| (name.to_string(), Reason::TooLarge, 2, true))
    );
    assert_eq!(
        stops(&output),
        [
            "docs/grows.md#long not-read",
            "  function a: -2-2, +2-2",
            "docs/shrinks.md#long not-read",
            "  function a: -2-2, +2-2",
        ]
    );
    let unread = |document| json!({ "document": document, "reason": "too-large", "citations": 1 });
    assert_eq!(
        output["not_explained"]["unread"],
        json!([unread("docs/grows.md"), unread("docs/shrinks.md")])
    );
}

/// It is looked up last, when the code of the head is searched.
#[test]
fn a_document_without_room_that_only_unchanged_code_cites_is_counted() {
    let headings = no_room();
    let files = |text| {
        [
            ("docs/big.md", &headings[..]),
            ("calm.rs", "// docs/big.md#a\nfn a() {}\n"),
            ("other.txt", text),
        ]
    };
    let tour = Tour::new(&files("1\n"), &files("2\n"));
    let Answer { output, warnings } = tour.answer(json!({}));
    assert_eq!(output["omitted"]["documents"], 1);
    assert_eq!(
        output["not_explained"]["unread"],
        json!([{ "document": "docs/big.md", "reason": "too-many-headings", "citations": 1 }])
    );
    let said = "Too many headings to hold: 1 document is not read.";
    assert!(
        warnings.iter().any(|warning| warning == said),
        "{warnings:?}"
    );
}

#[test]
fn whether_the_change_broke_a_citation_of_a_document_not_read_is_not_said() {
    let code = "// docs/big.md#a\nfn a() {}\n";
    let tour = Tour::new(
        &[("docs/big.md", &no_room()), ("a.rs", code)],
        &[("a.rs", code)],
    );
    let output = tour.show();
    let [broken] = &output["not_explained"]["broken"].as_array().unwrap()[..] else {
        panic!("{:?}", output["not_explained"])
    };
    // The head has no such document, which is known.
    assert_eq!(broken["broken"], "document-missing");
    assert_eq!(broken["by_this_range"], Value::Null);
    assert_eq!(output["not_explained"]["unread"], json!([]));
    let said = "; whether this change removed it is not known";
    assert!(text(&output).contains(said) && page(&tour).contains(said));
}

/// It fits once, and not twice.
#[test]
fn a_cited_document_that_did_not_change_takes_room_once() {
    let headings = "# a\n".repeat(100_000);
    let citing = "// docs/a.md#a\nfn a() { 1 }\n";
    let is = citing.replace('1', "2");
    let code = [("a.rs", citing), ("a.rs", &is)];
    let of = |head: &str| {
        let output = Tour::new(
            &[("docs/a.md", &headings), code[0]],
            &[("docs/a.md", head), code[1]],
        )
        .show();
        (
            stops(&output)[0].clone(),
            output["omitted"]["documents"].clone(),
        )
    };
    let named = |status: &str| format!("docs/a.md#a {status}");
    assert_eq!(of(&headings), (named("unchanged"), json!(0)));
    assert_eq!(of(&format!("{headings}x\n")), (named("not-read"), json!(1)));
}
