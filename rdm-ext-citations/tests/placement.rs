//! Where each changed line of a file goes: a case per rule.

use std::collections::HashSet;

use rdm_ext_citations::citation::find;
use rdm_ext_citations::diff::{Changes, Side};
use rdm_ext_citations::document::Document;
use rdm_ext_citations::json::Reason;
use rdm_ext_citations::language::Languages;
use rdm_ext_citations::outline::{Covered, Outline};
use rdm_ext_citations::place::{Analysis, Home, Placement, place};
use rdm_extkit::glob::Pattern;

/// The outline of the Rust file `text`, and what in it the citations cover
/// whose heading is not `missing`.
fn code(text: &str) -> (Outline, HashSet<Covered>) {
    let languages = Languages::shipped();
    let rust = languages.for_path("a.rs").unwrap();
    let outline = Outline::new(text, rust.parse(text).unwrap(), rust.separator());
    let documents = Pattern::new("docs/**/*.md").unwrap();
    let cited = outline
        .comments()
        .iter()
        .filter(|placed| {
            let mut found = find(&placed.comment.lines, &documents).into_iter();
            found.any(|citation| citation.heading != "missing")
        })
        .map(|placed| placed.covers)
        .collect();
    (outline, cited)
}

/// What `covers` is in `outline`.
fn name(covers: Covered, outline: &Outline) -> &str {
    match covers {
        Covered::File => "file",
        Covered::Item(item) => &outline.items()[item].name,
    }
}

/// One line per run and per covering citation of the change of a Rust file
/// from `base` to `head`:
/// `-<first>-<last> <base or head> <what is cited>[ in <item>]`, or
/// `... none[ in <item>]`; and `<side> <what is cited> +<narrower>`.
fn told(base: &str, head: &str) -> (Vec<String>, Vec<String>) {
    let changes = Changes::between(base.as_bytes(), head.as_bytes(), true);
    let (base, head) = (code(base), code(head));
    let outline = |side| match side {
        Side::Base => &base.0,
        Side::Head => &head.0,
    };
    let side_name = |side| match side {
        Side::Base => "base",
        Side::Head => "head",
    };
    let Placement { runs, covering } = place(
        &changes,
        &Analysis::Code(&base.0, &base.1),
        &Analysis::Code(&head.0, &head.1),
    );
    let runs = runs
        .iter()
        .map(|run| {
            let home = match run.home {
                Home::Cited(side, covers) => {
                    format!("{} {}", side_name(side), name(covers, outline(side)))
                }
                Home::Unexplained => "none".to_string(),
                other => format!("{other:?}"),
            };
            let item = run.item.map_or(String::new(), |item| {
                format!(" in {}", name(Covered::Item(item), outline(run.side)))
            });
            let sign = if run.side == Side::Base { '-' } else { '+' };
            format!("{sign}{}-{} {home}{item}", run.lines.start, run.lines.end)
        })
        .collect();
    let covering = covering
        .iter()
        .map(|found| {
            let covers = name(found.covers, outline(found.side));
            format!("{} {covers} +{}", side_name(found.side), found.narrower)
        })
        .collect();
    (runs, covering)
}

const REFUSE: &str = "// docs/a.md#refuse\nfn refuse() {\n    1;\n}\n";

#[test]
fn an_added_line_belongs_to_the_nearest_citation_around_it() {
    let base = "\
// docs/a.md#landing
mod landing {
    fn plain() {}
    // docs/a.md#refuse
    fn refuse() {
    }
}
fn outside() {}
";
    let head = base
        .replace("plain() {}", "plain() { 1 }")
        .replace("refuse() {\n", "refuse() {\n        2;\n        3;\n")
        .replace("outside() {}", "outside() { 4 }");
    let (runs, covering) = told(base, &head);
    assert_eq!(
        runs,
        [
            "-3-3 head landing",
            "+3-3 head landing",
            "+6-7 head landing::refuse",
            "-8-8 none in outside",
            "+10-10 none in outside",
        ]
    );
    assert_eq!(covering, ["head landing +2", "head landing::refuse +0"]);
}

#[test]
fn a_deleted_item_goes_where_its_own_citation_says() {
    let base = format!("fn kept() {{}}\n{REFUSE}");
    let (runs, covering) = told(&base, "fn kept() {}\n");
    assert_eq!(runs, ["-2-5 base refuse"]);
    assert_eq!(covering, ["base refuse +0"]);
}

// Its method has no citation, so the question goes outward to what the head
// still has.
#[test]
fn a_deleted_item_without_a_citation_asks_what_the_head_has_around_it() {
    let base = "struct S;\nimpl S {\n    fn gone() {}\n    fn kept() {}\n}\n";
    let head = "struct S;\n// docs/a.md#s\nimpl S {\n    fn kept() {}\n}\n";
    let (runs, covering) = told(base, head);
    assert_eq!(runs, ["+2-2 head S", "-3-3 head S"]);
    assert_eq!(covering, ["head S +0"]);
}

#[test]
fn a_moved_item_is_the_heads() {
    let other = "fn other() {\n    a;\n    b;\n    c;\n    d;\n    e;\n}\n";
    let base = format!("{REFUSE}{other}");
    let head = format!("{other}{}", REFUSE.replace("#refuse", "#new"));
    let (runs, _) = told(&base, &head);
    assert_eq!(runs, ["-1-4 head refuse", "+8-11 head refuse"]);
}

#[test]
fn a_citation_the_change_adds_explains_the_old_lines_too() {
    let base = "fn refuse() {\n    1;\n}\n";
    let (runs, _) = told(base, &REFUSE.replace("1;", "2;"));
    assert_eq!(
        runs,
        ["+1-1 head refuse", "-2-2 head refuse", "+3-3 head refuse"]
    );
}

#[test]
fn a_citation_the_change_removes_from_what_remains_explains_nothing() {
    let (runs, covering) = told(REFUSE, "fn refuse() {\n    2;\n}\n");
    assert_eq!(
        runs,
        [
            "-1-1 none in refuse",
            "-3-3 none in refuse",
            "+2-2 none in refuse"
        ]
    );
    assert_eq!(covering, [""; 0]);
}

#[test]
fn a_change_of_a_comment_alone_belongs_to_what_it_covers() {
    let head = format!("{REFUSE}\n// Between\nfn other() {{}}\n");
    let base = head
        .replace("#refuse\n", "#refuse\n// Compares.\n")
        .replace("// Between", "// Not");
    let (runs, _) = told(&base, &head);
    assert_eq!(
        runs,
        [
            "-2-2 head refuse",
            "-7-7 none in other",
            "+6-6 none in other"
        ]
    );
}

// Two of the same name: each deleted line follows the one that kept some of
// its lines.
#[test]
fn an_item_that_shares_its_name_is_the_one_holding_a_line_of_it() {
    let one = |citation: &str, body: &str, line: &str| {
        format!("#[cfg({body})]\n{citation}fn run() {{\n    {body};\n    {line};\n}}\n")
    };
    let base = one("", "wasm", "0") + &one("", "unix", "0") + &one("", "windows", "0");
    let head = one("// docs/a.md#unix\n", "unix", "1") + &one("", "windows", "1");
    let (runs, covering) = told(&base, &head);
    assert_eq!(
        runs,
        [
            // No line of it is left.
            "-1-5 none in run",
            "+2-2 head run",
            "-9-9 head run",
            "+5-5 head run",
            "-14-14 none in run",
            "+10-10 none in run",
        ]
    );
    assert_eq!(covering, ["head run +0"]);
}

// The one that is left is another function than the first: its citation says
// nothing of what was deleted.
#[test]
fn a_deleted_item_is_not_the_only_one_left_of_its_name() {
    let run = "fn run() {\n    0;\n}\n";
    let cited = "// docs/a.md#one\nfn run() {\n    1;\n}\n";
    let (runs, covering) = told(&format!("{run}{cited}"), cited);
    assert_eq!(runs, ["-1-3 none in run"]);
    assert_eq!(covering, [""; 0]);
}

#[test]
fn a_nearer_citation_that_is_broken_does_not_stop_the_search() {
    let base = "\
// docs/a.md#landing
mod landing {
    // docs/a.md#missing
    fn refuse() {}
}
";
    let (runs, _) = told(base, &base.replace("refuse() {}", "refuse() { 1 }"));
    assert_eq!(runs, ["-4-4 head landing", "+4-4 head landing"]);
}

#[test]
fn a_citation_of_the_file_explains_the_rest_and_names_each_item() {
    let base = format!("//! docs/a.md#file\n\nfn plain() {{}}\n\nuse x;\n{REFUSE}");
    let head = base
        .replace("plain() {}", "plain() { 1 }")
        .replace("use x;", "use y;")
        .replace("1;", "2;");
    let (runs, covering) = told(&base, &head);
    assert_eq!(
        runs,
        [
            "-3-3 head file in plain",
            "+3-3 head file in plain",
            "-5-5 head file",
            "+5-5 head file",
            "-8-8 head refuse",
            "+8-8 head refuse",
        ]
    );
    assert_eq!(covering, ["head file +2", "head refuse +0"]);
}

#[test]
fn each_side_is_judged_alone_when_the_other_cannot_be_analysed() {
    let text = format!("//! docs/a.md#file\nuse x;\n{REFUSE}");
    let (outline, cited) = code(&text);
    let analysed = Analysis::Code(&outline, &cited);
    let not = Analysis::NotAnalysed(Reason::TooLarge);
    let changes = Changes::between(text.as_bytes(), b"a\nb\n", true);
    let homes = |placement: Placement| -> Vec<(Side, u32, Home)> {
        let runs = placement.runs.iter();
        runs.map(|run| (run.side, run.lines.end, run.home))
            .collect()
    };
    let refuse = Covered::Item(0);
    assert_eq!(
        homes(place(&changes, &analysed, &not)),
        [
            (Side::Base, 2, Home::Cited(Side::Base, Covered::File)),
            (Side::Base, 6, Home::Cited(Side::Base, refuse)),
            (Side::Head, 2, Home::NotAnalysed(Reason::TooLarge)),
        ]
    );
    let changes = Changes::between(b"a\nb\n", text.as_bytes(), true);
    assert_eq!(
        homes(place(&changes, &not, &analysed)),
        [
            (Side::Base, 2, Home::NotAnalysed(Reason::TooLarge)),
            (Side::Head, 2, Home::Cited(Side::Head, Covered::File)),
            (Side::Head, 6, Home::Cited(Side::Head, refuse)),
        ]
    );
    let deleted = place(&Changes::deletion(6), &analysed, &Analysis::Absent);
    assert_eq!(
        homes(deleted),
        [
            (Side::Base, 2, Home::Cited(Side::Base, Covered::File)),
            (Side::Base, 6, Home::Cited(Side::Base, refuse)),
        ]
    );
}

#[test]
fn a_line_of_a_document_belongs_to_its_innermost_section() {
    let (base, head) = ("top\n# A\n\n## B\nb\n", "TOP\n# A\n\n## B\nB\n## C\n");
    let changes = Changes::between(base.as_bytes(), head.as_bytes(), true);
    let (base, head) = (Document::new(base), Document::new(head));
    let placed = place(
        &changes,
        &Analysis::Document(&base),
        &Analysis::Document(&head),
    );
    let homes: Vec<(Side, u32, Home)> = placed
        .runs
        .iter()
        .map(|run| (run.side, run.lines.start, run.home))
        .collect();
    assert_eq!(
        homes,
        [
            (Side::Base, 1, Home::Section(0)),
            (Side::Head, 1, Home::Section(0)),
            (Side::Base, 5, Home::Section(2)),
            (Side::Head, 5, Home::Section(2)),
            (Side::Head, 6, Home::Section(3)),
        ]
    );
    assert_eq!(placed.covering, []);
}

// Looking through all items of a name for each, or outward from each line,
// would take longer here than a test may run.
#[test]
fn many_items_and_changes_are_placed_in_one_pass() {
    let count: u32 = 30_000;
    let same = |line: u32| format!("fn a(){{{line}}}\n");
    let base: String = (0..count).map(same).collect();
    let head: String = (0..count)
        .map(|line| same(if line % 2 == 0 { line } else { line + count }))
        .collect();
    let changes = Changes::between(base.as_bytes(), head.as_bytes(), true);
    let (base, head) = (code(&base), code(&head));
    let placed = place(
        &changes,
        &Analysis::Code(&base.0, &base.1),
        &Analysis::Code(&head.0, &head.1),
    );
    let lines: u32 = placed
        .runs
        .iter()
        .map(|run| run.lines.end - run.lines.start + 1)
        .sum();
    assert_eq!(lines, count);
}
