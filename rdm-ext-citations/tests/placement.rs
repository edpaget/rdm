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

// The comment above the old one stays where the new one comes, and none of the
// new one's own lines were there before.
#[test]
fn a_new_item_of_the_same_name_does_not_take_the_deleted_lines() {
    let base = "// Shared.\nfn f() {\n    one();\n    two();\n}\n";
    let head = "\
// Shared.
fn g() {}

#[cfg(a)]
fn f() { new(); }

// docs/a.md#two
#[cfg(b)]
fn f() {
    uno();
    two();
}
";
    let (runs, _) = told(base, head);
    assert!(runs.contains(&"-3-3 head f".to_string()), "{runs:?}");
}

#[test]
fn a_comment_left_above_a_new_item_does_not_take_the_lines_of_the_old_one() {
    let comment: String = (1..7).map(|n| format!("/// Sentence {n}.\n")).collect();
    let base = format!("{comment}fn f() {{\n    one();\n    two();\n}}\n");
    for new in ["fn f() { new(); }", "fn f() {\n    new();\n    newer();\n}"] {
        let head = format!(
            "{comment}#[cfg(a)]\n{new}\n\n// docs/a.md#two\n#[cfg(b)]\n\
             fn f() {{\n    uno();\n    two();\n}}\n"
        );
        let (runs, _) = told(&base, &head);
        assert!(runs.contains(&"-8-8 head f".to_string()), "{new}: {runs:?}");
    }
}

#[test]
fn of_items_that_share_as_much_the_first_is_the_same() {
    let base = "fn f() {\n    one();\n    gone();\n    two();\n}\n";
    let first = "fn f() { // 1\n    one();\n} // 1\n";
    let second = "fn f() { // 2\n    two();\n} // 2\n";
    let cited = "// docs/a.md#f\n";
    for (head, home) in [
        (format!("{cited}{first}{second}"), "-3-3 head f"),
        (format!("{first}{cited}{second}"), "-3-3 none in f"),
    ] {
        let (runs, _) = told(base, &head);
        assert!(runs.contains(&home.to_string()), "{home}: {runs:?}");
    }
}

#[test]
fn of_items_that_share_no_code_the_one_that_kept_more_of_the_comment_is_the_same() {
    let base = "// One.\n// Two.\n// Three.\nfn f() { old(); }\n";
    let head = "\
// One.
fn f() { new(); }

// docs/a.md#f
// Two.
// Three.
fn f() { newer(); }
";
    let (runs, _) = told(base, head);
    assert!(runs.contains(&"-4-4 head f".to_string()), "{runs:?}");
}

// The lines of the ones beside it are around the place it was in.
#[test]
fn an_item_with_no_line_left_is_gone_from_among_the_lines_of_its_namesake() {
    let base = "\
fn f() {
    one();
} // 1
fn f() { gone(); }
fn g() {
    two();
}
";
    let head = "// docs/a.md#f\nfn f() {\n    one();\n    two();\n}\n";
    let (runs, _) = told(base, head);
    assert!(runs.contains(&"-3-3 head f".to_string()), "{runs:?}");
    assert!(runs.contains(&"-4-4 none in f".to_string()), "{runs:?}");
}

// The function of the first module goes to the second, and the module stays.
#[test]
fn a_member_of_a_repeated_module_is_decided_by_its_own_lines() {
    let base = "\
#[cfg(x)]
mod a {
    const ONE: u8 = 1;
    const TWO: u8 = 2;
    fn f() {
        first();
        old();
        second();
    }
}
#[cfg(y)]
mod a {
    fn f() { other(); }
}
";
    let head = "\
#[cfg(x)]
mod a {
    const ONE: u8 = 1;
    const TWO: u8 = 2;
    fn f() { new(); }
}
#[cfg(z)]
mod a {
    // docs/a.md#f
    fn f() {
        first();
        second();
    }
}
";
    let (runs, _) = told(base, head);
    assert!(runs.contains(&"-7-7 head a::f".to_string()), "{runs:?}");
    // No line of this one is left.
    assert!(
        runs.contains(&"-13-13 none in a::f".to_string()),
        "{runs:?}"
    );
}

// What is chosen shows whether the bound is there, which saves the time that
// comparing each with each would take.
#[test]
fn of_many_items_around_one_line_the_first_64_are_compared() {
    let code = |small: usize, line: u32| {
        let small = "fn a() {} ".repeat(small);
        format!("{small}fn a() {{\n    //! docs/a.md#a\n    {line};\n    kept;\n}}\n")
    };
    for (small, home) in [(63, "-3-3 head a"), (64, "-3-3 none in a")] {
        let (runs, _) = told(&code(small, 1), &code(small, 2));
        assert_eq!(runs[0], home, "{small}: {runs:?}");
    }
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
