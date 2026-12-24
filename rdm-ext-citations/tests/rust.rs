//! Which item each comment of a Rust file covers.

use rdm_ext_citations::language::{Language, Languages, ParseError};
use rdm_ext_citations::outline::{Covered, Outline, PlacedComment};

fn outline(text: &str) -> Outline {
    let languages = Languages::shipped();
    let rust = languages.for_path("src/lib.rs").unwrap();
    Outline::new(text, rust.parse(text).unwrap(), rust.separator())
}

/// The one comment of `outline` with a line holding `needle`.
fn comment<'a>(outline: &'a Outline, needle: &str) -> &'a PlacedComment {
    let found: Vec<&PlacedComment> = outline
        .comments()
        .iter()
        .filter(|placed| {
            let mut lines = placed.comment.lines.iter();
            lines.any(|line| line.text.contains(needle))
        })
        .collect();
    assert_eq!(found.len(), 1, "{needle}: {found:?}");
    found[0]
}

/// What the comment holding `needle` covers, as `<kind> <name>
/// <first>-<last line>`, or `file`.
fn covers(outline: &Outline, needle: &str) -> String {
    match comment(outline, needle).covers {
        Covered::File => "file".to_string(),
        Covered::Item(index) => {
            let item = &outline.items()[index];
            format!(
                "{} {} {}-{}",
                item.kind, item.name, item.lines.start, item.lines.end
            )
        }
    }
}

#[test]
fn a_comment_above_a_function_covers_it_through_attributes_and_doc_comments() {
    let outline = outline(
        "\
use std::fmt;

// plain
#[test]
#[ignore] // trailing an attribute
/// documented
fn refuse() {
    1;
}
",
    );
    for needle in ["plain", "trailing", "documented"] {
        assert_eq!(covers(&outline, needle), "function refuse 3-9", "{needle}");
    }
}

#[test]
fn a_blank_line_separates_a_comment_from_the_item_below() {
    let outline = outline(
        "\
// apart

// next to
fn refuse() {
    // inside

    fn nested() {}
}
",
    );
    assert_eq!(covers(&outline, "apart"), "file");
    assert_eq!(covers(&outline, "next to"), "function refuse 3-8");
    assert_eq!(covers(&outline, "inside"), "function refuse 3-8");
}

#[test]
fn a_comment_in_a_body_covers_the_innermost_item_around_it() {
    let outline = outline(
        "\
fn outer() {
    // above a statement
    let a = 1;
    // above the nested one
    fn inner() {
        match a {
            // above an arm
            _ => {}
        }
    }
}
",
    );
    assert_eq!(covers(&outline, "above a statement"), "function outer 1-11");
    assert_eq!(
        covers(&outline, "above the nested one"),
        "function outer::inner 4-10"
    );
    assert_eq!(
        covers(&outline, "above an arm"),
        "function outer::inner 4-10"
    );
}

#[test]
fn a_trailing_comment_covers_what_the_code_before_it_is_in() {
    let outline = outline(
        "\
struct Landing { // the brace
    pub base: u32, // the base
    head: u32,
} // the end

fn refuse() {
    let a = 1; // a statement
} // refused
fn next() {}
use std::fmt; // an import
fn last() {}
",
    );
    for (needle, covered) in [
        ("the brace", "struct Landing 1-4"),
        ("the base", "field Landing::base 2-2"),
        ("the end", "struct Landing 1-4"),
        ("a statement", "function refuse 6-8"),
        ("refused", "function refuse 6-8"),
        ("an import", "file"),
    ] {
        assert_eq!(covers(&outline, needle), covered, "{needle}");
    }
    let next = outline.items().iter().find(|item| item.name == "next");
    assert_eq!(next.unwrap().lines.start, 9);
}

#[test]
fn a_method_is_named_by_the_type_of_its_impl() {
    let outline = outline(
        "\
impl<T> Landing<T> {
    // inherent
    fn refuse(&self) {}
}
impl<T: Copy> fmt::Display for Landing<T> {
    // from the trait
    fn fmt(&self) {}
}
impl Gate for &mut other::Landing {
    // by reference
    fn refuse(&self) {}
}
impl<T> Gate for &Landing<T> {
    // by generic reference
    fn refuse(&self) {}
}
",
    );
    assert_eq!(covers(&outline, "inherent"), "function Landing::refuse 2-3");
    assert_eq!(
        covers(&outline, "from the trait"),
        "function Landing::fmt 6-7"
    );
    assert_eq!(
        covers(&outline, "by reference"),
        "function other::Landing::refuse 10-11"
    );
    assert_eq!(
        covers(&outline, "by generic reference"),
        "function Landing::refuse 14-15"
    );
}

#[test]
fn a_comment_heading_a_file_covers_the_file() {
    let documented = outline("//! about it\nfn first() {}\n");
    assert_eq!(covers(&documented, "about it"), "file");
    let plain = outline("// about it\n\nfn first() {}\n");
    assert_eq!(covers(&plain, "about it"), "file");
    let import = outline("// about it\nuse std::fmt;\n");
    assert_eq!(covers(&import, "about it"), "file");
    // Directly above an item it is that item's.
    let above = outline("// about it\nfn first() {}\n");
    assert_eq!(covers(&above, "about it"), "function first 1-2");
}

#[test]
fn an_inner_comment_covers_the_module_it_is_in() {
    let outline = outline(
        "\
// outside
mod land {
    //! line
    /*! block */
    // in it

    fn refuse() {}
}
",
    );
    for needle in ["outside", "line", "block", "in it"] {
        assert_eq!(covers(&outline, needle), "module land 1-8", "{needle}");
    }
}

#[test]
fn every_kind_of_item_is_found() {
    let outline = outline(
        "\
struct S { a: u8 }
enum E { A, B { b: u8 } }
union U { c: u8 }
trait T { type O; const K: u8; fn f(); in_trait!(); }
impl S { const L: u8 = 1; in_impl!(); }
type A = u8;
const C: u8 = 1;
static G: u8 = 1;
mod m { fn f() {} in_mod! {} }
macro_rules! mac { () => {} }
bitflags! { struct F; }
mac!();
struct P(u8);
",
    );
    let found: Vec<String> = outline
        .items()
        .iter()
        .map(|item| format!("{} {}", item.kind, item.name))
        .collect();
    assert_eq!(
        found,
        [
            "struct S",
            "field S::a",
            "enum E",
            "variant E::A",
            "variant E::B",
            "field E::B::b",
            "union U",
            "field U::c",
            "trait T",
            "type T::O",
            "const T::K",
            "function T::f",
            "macro-call T::in_trait",
            "impl S",
            "const S::L",
            "macro-call S::in_impl",
            "type A",
            "const C",
            "static G",
            "module m",
            "function m::f",
            "macro-call m::in_mod",
            "macro mac",
            "macro-call bitflags",
            "macro-call mac",
            "struct P",
        ]
    );
}

#[test]
fn a_comment_in_a_macro_call_covers_the_call_or_the_function_it_is_in() {
    let outline = outline(
        "\
bitflags! {
    // of the flags
    struct Flags: u32 {}
}
fn list() {
    vec![
        // of an element
        1,
    ];
}
",
    );
    assert_eq!(covers(&outline, "of the flags"), "macro-call bitflags 1-4");
    assert_eq!(covers(&outline, "of an element"), "function list 5-10");
}

#[test]
fn a_block_comment_loses_its_markers_and_leading_stars() {
    let outline = outline(
        "\
/**
 * docs/a.md#x
 *
 *   Compares *both*.
 */
fn refuse(/* in line */) {}
/**/
fn next() {}
",
    );
    let block = comment(&outline, "Compares");
    let lines: Vec<(u32, &str)> = block
        .comment
        .lines
        .iter()
        .map(|line| (line.number, line.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (1, ""),
            (2, "docs/a.md#x"),
            (3, ""),
            (4, "Compares *both*."),
            (5, "")
        ]
    );
    assert_eq!(covers(&outline, "Compares"), "function refuse 1-6");
    assert_eq!(comment(&outline, "in line").comment.lines.len(), 1);
}

#[test]
fn consecutive_line_comments_with_one_marker_are_one_comment() {
    let outline = outline(
        "\
// one
// two
/// three
/// four

// five
//
// six
let a = 1; // seven
// eight
",
    );
    let comments: Vec<(&str, Vec<&str>)> = outline
        .comments()
        .iter()
        .map(|placed| {
            let lines = placed.comment.lines.iter();
            (
                placed.comment.marker.as_str(),
                lines.map(|line| line.text.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        comments,
        [
            ("//", vec!["one", "two"]),
            ("///", vec!["three", "four"]),
            ("//", vec!["five", "", "six"]),
            ("//", vec!["seven"]),
            ("//", vec!["eight"]),
        ]
    );
}

// The grammar counts the line break after a doc comment in, which must move
// neither its lines nor what is next to it.
#[test]
fn a_doc_comment_ends_on_its_own_line() {
    let text = "/// one\n\n/// two\nfn refuse() {}\n\n/// three\r\nfn next() {}\r\n";
    let outline = outline(text);
    assert_eq!(covers(&outline, "one"), "file");
    assert_eq!(covers(&outline, "two"), "function refuse 3-4");
    assert_eq!(covers(&outline, "three"), "function next 6-7");
    let one = &comment(&outline, "one").comment;
    assert_eq!(&text[one.range.clone()], "/// one");
    assert_eq!((one.lines.len(), one.lines[0].number), (1, 1));
}

#[test]
fn text_that_is_not_a_comment_is_none() {
    let outline = outline(
        "\
#[doc = \"docs/a.md#attribute\"]
fn refuse() {
    let a = \"// docs/a.md#string\";
    let b = r#\"
// docs/a.md#raw\"#;
}
",
    );
    assert_eq!(outline.comments(), []);
}

#[test]
fn a_file_with_a_syntax_error_is_read_around_it() {
    let text = "\
// before
fn first() {}

fn broken( {

// after
fn second() {}
";
    let outline = outline(text);
    assert_eq!(outline.first_error(), Some(4));
    assert_eq!(covers(&outline, "before"), "function first 1-2");
    assert_eq!(covers(&outline, "after"), "function second 6-7");
    let local = text.replace("broken( {", "broken() {\n    let = ;\n}");
    assert_eq!(self::outline(&local).first_error(), Some(5));
    let languages = Languages::shipped();
    let rust: &dyn Language = languages.for_path("a.RS").unwrap();
    assert_eq!(rust.parse("fn whole() {}\n").unwrap().first_error, None);
}

#[test]
fn every_line_is_the_innermost_items() {
    let outline = outline(
        "\
use std::fmt;

// The review.
struct Landing { head: u8, tip: u8 }

impl Landing {
    /// Refuses.
    #[must_use]
    fn refuse() {
        1;
    } fn accept() {

        2;
    }

    // between two of them
}
fn last() {}",
    );
    let owners: Vec<&str> = outline
        .owners()
        .into_iter()
        .map(|owner| owner.map_or("-", |item| outline.items()[item].name.as_str()))
        .collect();
    let (field, item) = ("Landing::head", "Landing");
    let (refuse, accept) = ("Landing::refuse", "Landing::accept");
    assert_eq!(
        owners,
        [
            "-", "-", item, field, "-", item, refuse, refuse, refuse, refuse, refuse, accept,
            accept, accept, item, item, item, "last"
        ]
    );
    assert_eq!(outline.line_count(), 18);
}

// The syntax tree is searched a number of levels at a time, and what lies
// across two of the parts is found all the same.
#[test]
fn an_item_is_found_whatever_its_depth() {
    for depth in (28..36).chain(60..68) {
        let text = format!(
            "{}\n{}\n{}",
            "mod m {".repeat(depth),
            "\
// above
impl<T> Gate for &Landing<T> {
    // inside
    fn refuse(&self) {}
    // of the call
    gate!();
}",
            "}".repeat(depth)
        );
        let outline = outline(&text);
        assert_eq!(outline.items().len(), depth + 3, "{depth}");
        assert_eq!(outline.comments().len(), 3, "{depth}");
        for (needle, kind, name) in [
            ("above", "impl", "Landing"),
            ("inside", "function", "Landing::refuse"),
            ("of the call", "macro-call", "Landing::gate"),
        ] {
            let covered = covers(&outline, needle);
            assert!(covered.starts_with(&format!("{kind} ")), "{covered}");
            assert!(covered.contains(&format!("{name} ")), "{covered}");
        }
    }
}

// One search of the whole tree would take too many steps here.
#[test]
fn a_file_that_only_nests_is_read_like_any_other() {
    let depth = 30_000;
    let text = format!(
        "{}\n// innermost\nfn last() {{}}\n{}",
        "mod a{".repeat(depth),
        "}".repeat(depth)
    );
    let outline = outline(&text);
    assert_eq!(outline.items().len(), depth + 1);
    assert!(covers(&outline, "innermost").ends_with("::a::last 2-3"));
}

#[test]
fn a_file_that_takes_too_many_steps_is_refused() {
    let languages = Languages::shipped();
    let rust = languages.for_path("a.rs").unwrap();
    for (what, times) in [("(", 60_000), ("r#\" ", 60_000)] {
        let text = format!("// docs/a.md#x\n{}", what.repeat(times));
        assert_eq!(rust.parse(&text), Err(ParseError::TooComplex), "{what}");
        // A few of them are no more than a syntax error.
        let few = format!("// docs/a.md#x\n{}", what.repeat(100));
        assert_eq!(rust.parse(&few).unwrap().comments.len(), 1, "{what}");
    }
}
