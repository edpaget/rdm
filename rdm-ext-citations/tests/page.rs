//! `tour.page`: the page of a tour, over a source repository held in memory.

mod support;

use rdm_ext_citations::tour_display;
use rdm_ext_citations::tour_json::TourJson;
use rdm_host::http::Pages;
use rdm_host::{ErrorClass, NoSpell};
use serde_json::{Value, json};
use support::{
    BASE, FORK, HEAD, NOT_UTF8, PROJECT, Tour, answered, html, page, pages, plain, request, rich,
    words,
};

const LANDING: &str = "\n# Landing\n\n## Refuse\n\nStale ones.\n";
const LAND: &str =
    "// docs/landing.md#refuse\n// Compares the heads.\nfn refuse() { 1 }\nfn other() { 1 }\n";

fn landing() -> Tour {
    Tour::new(
        &[("docs/landing.md", LANDING), ("src/land.rs", LAND)],
        &[
            ("docs/landing.md", LANDING),
            ("src/land.rs", &LAND.replace("{ 1 }", "{ 2 }")),
        ],
    )
}

#[test]
fn without_a_range_it_is_a_form_and_nothing_is_read() {
    let tour = Tour {
        merge_bases: Vec::new(),
        ..landing()
    };
    let (status, page) = html(&tour, &[]);
    assert_eq!(status, 200);
    assert!(page.contains("<h1>Tour of a change</h1>"), "{page}");
    assert!(page.contains("action=\"/x/citations/projects/demo/tour\""));
    assert!(!page.contains("role=\"alert\""), "{page}");
    assert!(!page.contains("not-explained"), "{page}");
}

#[test]
fn a_blank_revision_is_the_one_the_command_takes() {
    let tour = landing();
    let (status, page) = html(&tour, &[("base", ""), ("head", " ")]);
    assert_eq!(status, 200);
    assert!(page.contains(BASE) && page.contains(HEAD), "{page}");
    let (status, json) = answered(&tour, request("application/json", &[]));
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), tour.show());
}

/// The attribute that leads to the page for `target`.
fn source(target: String) -> String {
    let page = pages().source(PROJECT, &target).unwrap();
    format!("href=\"{page}\"")
}

/// The words of `text`, a tour as the command prints it, without the marks of
/// its headings: the page has tags for them.
fn printed(text: &str) -> String {
    let words = text.split_whitespace();
    let words = words.filter(|word| word.chars().any(|c| c != '#'));
    words.collect::<Vec<_>>().join(" ")
}

/// What stands before the stops of `page`, each stop, and what follows them.
fn sections(page: &str) -> Vec<&str> {
    page.split("<section id=").collect()
}

/// The page and the command are two renderings of one tour.
#[test]
fn the_page_and_the_text_say_the_same_of_each_stop_and_in_each_list() {
    let mut tour = rich();
    let input = json!({ "base": BASE });
    let shown = |tour: &Tour| {
        let output = tour.answer(input.clone()).output;
        let text = tour_display::show(&output).unwrap().text(&NoSpell);
        let (status, page) = html(tour, &[("base", BASE)]);
        assert_eq!(status, 200, "{page}");
        let text: Vec<String> = text.split("\n## ").map(printed).collect();
        let page: Vec<String> = sections(&page).into_iter().map(words).collect();
        [text, page]
    };
    let expected: [&[&str]; 6] = [
        &[FORK, "11 of code a citation explains"],
        &[
            "docs/a.md#shared — Shared (text unchanged)",
            "src/nested.rs: module outer (1-6) Line 1: cited without a word of its own \
             Its changed lines: -5 fn other() { 1 } +5 fn other() { 2 } \
             Changed lines in it shown with a nearer citation: 2.",
            "src/shared.rs: function shared (1-4) Line 1: Both. \
             Its changed lines: -4 fn shared() { 1 } +4 fn shared() { 2 } Linked from: note/a",
        ],
        &[
            "docs/a.md#gone — Gone (removed)",
            "Lines 5-8, all removed.",
            "src/gone.rs: function gone (1-3), gone at the head Line 1: Goes with it. \
             Its changed lines: -1 // docs/a.md#gone -2 // Goes with it. -3 fn gone() {}",
        ],
        &[
            "docs/a.md#nearer — Nearer (text unchanged)",
            "src/nested.rs: function outer::inner (3-4) Line 3: cited without a word of its own \
             Its changed lines: -4 fn inner() { 1 } +4 fn inner() { 2 }",
            "src/shared.rs: function shared (1-4) Line 2: Both. \
             Its changes are shown at docs/a.md#shared.",
            "src/whole.rs: the whole file Line 1: cited without a word of its own \
             Covered only by a citation of the whole file: \
             in within: -3 fn within() { 1 } +3 fn within() { 2 }",
        ],
        &[
            "docs/a.md#alone — Alone (text changed)",
            "Its text",
            "-15 Four. +11 4.",
        ],
        &[
            "Changed code no citation covers src/part.rs: function a (1-1) \
             -1 fn a() {} +1 fn a() { 1 }",
            "Changed files not analysed notes.txt: no language definition: 1 changed line, +1",
            "Files changed as a whole src/new.rs: moved, unchanged, from src/old.rs",
            "Citations that name no section \
             src/citing.rs:3 cites docs/a.md#never: no such heading",
            "Sections changed without the code citing them \
             docs/a.md#alone: cited at src/citing.rs:1 function alone (1-2)",
            "Covered only by a citation of the whole file \
             src/whole.rs: 2 changed lines, by docs/a.md#nearer",
            "Files read in part src/part.rs: its line 2 is not understood",
            "Files not searched for citations no language definition: 1 `.txt` file",
        ],
    ];
    for parts in shown(&tour) {
        assert_eq!(parts.len(), expected.len(), "{parts:?}");
        for (part, expected) in parts.iter().zip(expected) {
            for said in expected {
                assert!(part.contains(said), "{said}: {part}");
            }
        }
    }

    // A document that cannot be read may link to any of them.
    let unreadable = "---\ntitle: [\n---\n".to_string();
    tour.notes.push(("c", unreadable));
    for parts in shown(&tour) {
        assert!(parts[0].contains("unavailable: "), "{}", parts[0]);
        for stop in &parts[1..5] {
            assert!(stop.contains("Linked from: unavailable"), "{stop}");
        }
    }
}

/// Lines of code are read by their place, so spaces count too.
#[test]
fn the_page_has_the_changed_lines_in_the_columns_of_the_text() {
    let whole = |n: u32| {
        let before = "\n".repeat(5);
        let parts = [format!("fn a() {{\n    {n}\n}}"), format!("use b{n};")];
        format!("//! docs/landing.md#refuse\n{before}{}", parts.join("\n\n"))
    };
    let [was, is] = [1, 2].map(whole);
    let landing = ("docs/landing.md", LANDING);
    let numbers = Tour::new(
        &[landing, ("a.rs", &was)],
        &[landing, ("a.rs", &format!("{is}\n"))],
    );
    // An empty line among others and one that ends in spaces are as they are.
    let spaces = Tour::new(
        &[landing, ("a.rs", "fn a() {\n}\n")],
        &[landing, ("a.rs", "fn a() {\n    1;  \n\n    2;\n}\n")],
    );
    let mut blocks = Vec::new();
    for tour in [rich(), spaces, numbers] {
        let shown = tour_display::show(&tour.show()).unwrap().text(&NoSpell);
        let mut text = vec![String::new()];
        for line in shown.lines() {
            match line.strip_prefix("    ") {
                Some(line) => *text.last_mut().unwrap() += &format!("{line}\n"),
                None if text.last().unwrap().is_empty() => {}
                None => text.push(String::new()),
            }
        }
        text.retain(|block| !block.is_empty());
        let page = page(&tour);
        let page: Vec<String> = page
            .split("<pre>\n<code>")
            .skip(1)
            .map(|block| plain(block.split_once("</code>").unwrap().0))
            .collect();
        assert_eq!(page, text);
        blocks.extend(page);
    }
    let last = "in a:\n -8      1\n +8      2\nbetween items:\n\
                -11  use b1;\n     (no line feed at the end)\n+11  use b2;\n";
    assert_eq!(blocks.last().unwrap(), last);
    // The heading is there for what follows it alone.
    let tour = rich();
    let shown = tour_display::show(&tour.show()).unwrap().text(&NoSpell);
    let its_text = shown.matches("### Its text").count();
    assert_eq!(page(&tour).matches("<h3>Its text</h3>").count(), its_text);
}

/// The words of `tour` as the command prints it, and as its page has it.
fn told(tour: &Tour) -> [String; 2] {
    let text = tour_display::show(&tour.show()).unwrap().text(&NoSpell);
    [printed(&text), words(&page(tour))]
}

/// A header holds for the lines beneath it up to the next one.
#[test]
fn a_change_between_items_is_not_shown_as_one_in_the_item_before_it() {
    let code = |n: u32, uses: &str| {
        let parts = [
            format!("fn foo() {{ {n} }}"),
            format!("use a::b{n};"),
            format!("use a::c{n};"),
            format!("fn bar() {{ {n} }}"),
            format!("// {n}"),
        ];
        format!(
            "//! docs/landing.md#landing\n\n{uses}{}\n",
            parts.join("\n\n")
        )
    };
    let tour = |uses: [&str; 2]| {
        let [base, head] = [code(1, uses[0]), code(2, uses[1])];
        Tour::new(
            &[("docs/landing.md", LANDING), ("a.rs", &base)],
            &[("docs/landing.md", LANDING), ("a.rs", &head)],
        )
    };
    for shown in told(&tour(["", ""])) {
        let expected = "whole file: in foo: -3 fn foo() { 1 } +3 fn foo() { 2 } \
                        between items: -5 use a::b1; +5 use a::b2; -7 use a::c1; +7 use a::c2; \
                        in bar: -9 fn bar() { 1 } +9 fn bar() { 2 } \
                        between items: -11 // 1 +11 // 2";
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
    // Also above the first item.
    for shown in told(&tour(["use x;\n\n", "use y;\n\n"])) {
        let expected = "whole file: between items: -3 use x; +3 use y; in foo: -5 fn foo()";
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
    // Where no item is named there is none to tell the lines from.
    let uses = |n: u32| format!("//! docs/landing.md#landing\n\nuse a::b{n};\n");
    let tour = Tour::new(
        &[("docs/landing.md", LANDING), ("a.rs", &uses(1))],
        &[("docs/landing.md", LANDING), ("a.rs", &uses(2))],
    );
    for shown in told(&tour) {
        let expected = "whole file: -3 use a::b1; +3 use a::b2;";
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
}

/// The name of its item goes with the text, so it is not known to be in none.
#[test]
fn a_change_without_its_text_is_not_said_to_be_in_an_item_or_between_two() {
    let long = "x".repeat(900_000);
    let document = |n: u32| format!("# H\n{n}{long}\n");
    let code = |n: u32| {
        format!(
            "//! docs/z.md#z\n\nfn a() {{ {n} }}\n\n\
             fn b() {{ \"{n}{long}\" }}\n\nfn c() {{ {n} }}\n"
        )
    };
    let [was, is] = [code(1), code(2)];
    let documents = [1, 2, 3, 4].map(document);
    let tour = Tour::new(
        &[("docs/z.md", "# Z\n"), ("a.rs", &was)],
        &[
            ("docs/1.md", &documents[0]),
            ("docs/2.md", &documents[1]),
            ("docs/3.md", &documents[2]),
            ("docs/4.md", &documents[3]),
            ("docs/z.md", "# Z\n"),
            ("a.rs", &is),
        ],
    );
    for shown in told(&tour) {
        let expected = "in a: -3 fn a() { 1 } +3 fn a() { 2 } \
                        item not shown: -5 (too much to show) +5 (too much to show) \
                        in c: -7 fn c() { 1 } +7 fn c() { 2 }";
        let from = shown.find("whole file: in a:").unwrap_or_default();
        assert!(shown.contains(expected), "{:.300}", &shown[from..]);
    }
}

/// Each has its own reason, document, item or number, and none that of the one
/// before it.
#[test]
fn what_differs_is_not_said_together() {
    let a = "# Top\n\nold\n\n## Beneath\n\nleft\n\n# Lone\n\nold\n";
    let b = "# Other\n\nold\n";
    let new = |text: &str| text.replace("old", "new");
    let lines = |added: &dyn Fn(u32) -> &'static str| -> String {
        (0..13).map(|n| format!("{n}\n{}", added(n))).collect()
    };
    let after = |n: u32| match n {
        11 => "added\nadded\nadded\n",
        12 => "",
        _ => "added\n",
    };
    let twice = "fn same() { 1 }\n\nfn same() {\n    2\n}\n";
    let repo = Tour::new(
        &[
            ("docs/a.md", a),
            ("docs/b.md", b),
            ("places.txt", &lines(&|_| "")),
            // A new file would be one entry.
            ("twice.rs", "// kept\n"),
        ],
        &[
            ("docs/a.md", &new(a)),
            ("docs/b.md", &new(b)),
            ("places.txt", &lines(&after)),
            ("twice.rs", &format!("// kept\n{twice}")),
        ],
    )
    .repo;
    // Not in the change, and not searched for another reason.
    let latin = b"// \xe9\n";
    let repo = repo.with_bytes(BASE, "latin.rs", latin);
    let tour = Tour::of(repo.with_bytes(HEAD, "latin.rs", latin));
    for shown in told(&tour) {
        for expected in [
            "docs/a.md#top — Top (text changed)",
            "Subsections, not shown: #beneath",
            "twice.rs: function same (1-2) +2 fn same() { 1 } \
             twice.rs: between items (blank: +3) \
             twice.rs: function same (4-6) +4 fn same() { +5 2 +6 }",
            "Changed files not analysed places.txt: no language definition: 14 changed lines, \
             +2, +4, +6, +8, +10, +12, +14, +16, +18, +20, and 4 lines in 2 more places",
            "Sections changed without the code citing them \
             docs/a.md: no citation found of #top, #lone \
             docs/b.md: no citation found of #other",
            "Files not searched for citations no language definition: 1 `.txt` file \
             not UTF-8 text: 1 `.rs` file",
        ] {
            assert!(shown.contains(expected), "{expected}: {shown}");
        }
        let beneath = shown.matches("Subsections, not shown").count();
        assert_eq!(beneath, 1, "{shown}");
    }
}

/// It is not found by what its name reads as.
#[test]
fn a_file_whose_name_is_not_utf8_leads_nowhere() {
    let odd = format!("{}.txt", NOT_UTF8[0]);
    let mut repo = Tour::new(&[(&odd, "a\n")], &[(&odd, "b\n"), ("even.txt", "b\n")]).repo;
    let binary = format!("{}.png", NOT_UTF8[0]);
    for (name, content) in [(binary.as_str(), b"\0"), ("even.png", b"\0")] {
        repo = repo.with_bytes(HEAD, name, content);
    }
    let page = page(&Tour::of(repo));
    for (file, linked) in [
        (
            "\u{fffd}.txt: a name that is not UTF-8: 2 changed lines",
            false,
        ),
        ("even.txt</a>: no language definition: 1 changed line", true),
        ("\u{fffd}.png: not text", false),
        ("even.png</a>: not text", true),
    ] {
        let entry = if linked { ">" } else { "<li>" };
        assert!(page.contains(&format!("{entry}{file}")), "{file}: {page}");
    }
}

#[test]
fn it_leads_from_stop_to_stop_and_to_the_revision_that_has_the_section() {
    let tour = rich();
    let page = page(&tour);
    let stops = tour.show();
    let stops: TourJson = serde_json::from_value(stops).unwrap();
    let parts = sections(&page);
    let lines = [
        (HEAD, "L1-L4", "text unchanged"),
        (BASE, "L5-L8", "removed"),
        (HEAD, "L5-L8", "text unchanged"),
        (HEAD, "L9-L11", "text changed"),
    ];
    assert_eq!(stops.stops.len(), lines.len());
    let mut navigation = parts[0];
    for ((n, stop), (rev, lines, status)) in (1..).zip(&stops.stops).zip(lines) {
        let heading = stop.heading.as_deref().unwrap();
        let entry = format!("<a href=\"#stop-{n}\">docs/a.md#{heading}</a> ({status})");
        let (_, rest) = navigation
            .split_once(&entry)
            .unwrap_or_else(|| panic!("no {entry}: {navigation}"));
        navigation = rest;
        let href = source(format!("rdm:src/docs/a.md@{rev}#{lines}"));
        let title = format!("\"stop-{n}\">\n  <h2><a {href}>docs/a.md#{heading}</a>");
        assert!(parts[n].starts_with(&title), "{title}: {}", parts[n]);
    }
    assert!(navigation.contains("<a href=\"#not-explained\">"));
    assert!(parts[5].starts_with("\"not-explained\">"), "{}", parts[5]);

    // The code two sections share is at the first, and the second leads there.
    let there = "Its changes are shown at <a href=\"#stop-1\">docs/a.md#shared</a>.";
    assert!(parts[3].contains(there), "{}", parts[3]);
    assert_eq!(page.matches("Its changes are shown at").count(), 1);
    // What the head no longer has is linked where it was.
    let gone = source(format!("rdm:src/src/gone.rs@{BASE}#L1-L3"));
    let gone = format!("<a {gone}>src/gone.rs</a>: function gone");
    assert!(parts[2].contains(&gone), "{gone}: {}", parts[2]);
}

#[test]
fn it_leads_to_the_source_and_the_documents() {
    let mut tour = landing();
    let link = "---\ntitle: A\n---\n\n[one](rdm:src/docs/landing.md#refuse)\n";
    tour.notes = vec![("a", link.to_string())];
    let (_, page) = html(&tour, &[("base", BASE), ("head", "HEAD")]);
    for (line, target) in [
        (
            "the section",
            format!("rdm:src/docs/landing.md@{HEAD}#L4-L6"),
        ),
        ("the citation", format!("rdm:src/src/land.rs@{HEAD}#L1")),
        ("the code", format!("rdm:src/src/land.rs@{HEAD}#L1-L3")),
        ("the deleted line", format!("rdm:src/src/land.rs@{BASE}#L3")),
        ("the added line", format!("rdm:src/src/land.rs@{HEAD}#L3")),
        ("the item", format!("rdm:src/src/land.rs@{HEAD}#L4")),
    ] {
        let href = source(target);
        assert!(page.contains(&href), "{line}: {href}: {page}");
    }
    assert!(page.contains("<a href=\"/docs/demo/note/a\">note/a</a>"));
    assert!(page.contains("value=\"HEAD\""), "{page}");

    // Without a page for the source the same is there as text.
    let mut bare = request("text/html", &[("base", BASE)]);
    bare["pages"] = json!(Pages::fallback("/docs/{project}/{kind}/{id}"));
    let (_, page) = answered(&tour, bare);
    assert!(!page.contains("target="), "{page}");
    assert!(
        page.contains("-3  fn refuse() { 1 }\n+3  fn refuse() { 2 }\n"),
        "{page}"
    );
}

/// The numbers of the two sides differ, so a link to the wrong one shows.
#[test]
fn only_the_changed_lines_of_a_section_lead_to_its_document() {
    let base = "# A\nfirst\nold\nlast\n";
    let head = "# A\nadded\nfirst\nnew\nlast\n";
    let page = page(&Tour::new(&[("docs/a.md", base)], &[("docs/a.md", head)]));
    let (_, block) = page.split_once("<h3>Its text</h3>").unwrap();
    let (_, block) = block.split_once("<code>").unwrap();
    let (block, _) = block.split_once("</code>").unwrap();
    let href = |rev: &str, line: u32| source(format!("rdm:src/docs/a.md@{rev}#L{line}"));
    let expected = [
        " 1  # A".to_string(),
        format!("<a {}>+2</a>  added", href(HEAD, 2)),
        " 3  first".to_string(),
        format!("<a {}>-3</a>  old", href(BASE, 3)),
        format!("<a {}>+4</a>  new", href(HEAD, 4)),
        " 5  last".to_string(),
    ];
    assert_eq!(block.lines().collect::<Vec<_>>(), expected);
}

#[test]
fn what_the_source_repository_holds_is_text() {
    let evil = "<script>alert(1)</script>";
    let document = format!("# {evil}\n\n</pre>{evil}\n");
    let code = |body: &str| {
        format!(
            "// docs/a.md#scriptalert1script {evil}\n\
             fn a() {{ \"{evil}\u{1b}[2J\"; {body} }}\n\
             fn b() {{ \"{evil}\"; {body} }}\n"
        )
    };
    let path = format!("src/{evil}.rs");
    let txt = format!("{evil}.txt");
    let tour = Tour::new(
        &[("docs/a.md", "x\n"), (&path, &code("1"))],
        &[("docs/a.md", &document), (&path, &code("2")), (&txt, "a\n")],
    );
    let (status, page) = html(&tour, &[("base", BASE)]);
    assert_eq!(status, 200);
    assert!(!page.contains("<script"), "{page}");
    assert_eq!(
        page.matches("<pre>").count(),
        page.matches("</pre>").count()
    );
    assert!(page.contains("script"), "{page}");
    assert!(
        page.contains("\\u{1b}[2J") && !page.contains('\u{1b}'),
        "{page}"
    );

    // As is what the client sent.
    let named = format!("\"{evil}");
    let (status, page) = html(&tour, &[("base", &named), ("head", &named)]);
    assert_eq!(status, 404);
    assert!(!page.contains("<script"), "{page}");
    assert!(!page.contains("value=\"\""), "{page}");
}

#[test]
fn a_range_that_cannot_be_shown_is_said_beside_the_form() {
    let mut tour = landing();
    tour.merge_bases = Vec::new();
    for (query, status, message) in [
        (&[("base", "nowhere")][..], 404, "nowhere"),
        (&[("base", "")][..], 409, "no commit to start from"),
    ] {
        let (answered_with, page) = html(&tour, query);
        assert_eq!(answered_with, status, "{page}");
        assert!(
            page.contains("role=\"alert\"") && page.contains(message),
            "{page}"
        );
        assert!(page.contains("<form"), "{page}");
        let refused = tour
            .call("tour.page", request("application/json", query))
            .unwrap_err();
        assert!(refused.code.starts_with("citations."), "{}", refused.code);
    }

    // Those the repository or the project decides.
    let mut trunk = landing();
    trunk.config = "default_branch = \"trunk\"\n";
    let mut stashed = landing();
    stashed.unreachable = vec![BASE];
    let mut no_source = landing();
    no_source.source = false;
    for (tour, query, message) in [
        (trunk, [("base", "")], "`trunk`"),
        (stashed, [("base", BASE)], "create a branch"),
        (no_source, [("base", "")], "there is none to read"),
    ] {
        let (answered_with, page) = html(&tour, &query);
        assert_eq!(answered_with, 409, "{page}");
        let alert = page.split_once("role=\"alert\">");
        let (form, said) = alert.unwrap_or_else(|| panic!("no alert: {page}"));
        assert!(form.contains("<form"), "{page}");
        let (said, _) = said.split_once("</p>").unwrap();
        assert!(said.contains(message), "{message}: {said}");
    }

    let mut unknown = request("text/html", &[("base", BASE)]);
    unknown["params"]["project"] = json!("nobody");
    let refused = tour.call("tour.page", unknown).unwrap_err();
    assert_eq!(refused.class, ErrorClass::NotFound);
}
