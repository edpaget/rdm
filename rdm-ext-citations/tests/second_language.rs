//! A language rdm does not ship, defined here alone: Python, which opens a
//! comment with `#` and separates names with a dot.

mod support;

use rdm_ext_citations::language::Languages;
use rdm_ext_citations::tree_sitter::{Definition, Grammar};
use rdm_kernel::source::MemorySourceRepo;
use serde_json::{Value, json};
use support::{call_with, repo, told};

fn python() -> Grammar {
    Grammar::new(Definition {
        name: "Python",
        extensions: &["py"],
        grammar: tree_sitter_python::LANGUAGE,
        query: "
            (comment) @comment
            (decorator) @attached
            (function_definition name: (_) @name) @item.function
            (class_definition name: (_) @name) @item.class
        ",
        line_comments: &["#"],
        block_comments: &[],
        separator: ".",
    })
}

const LAND: &str = "\
# docs/landing.md#landing

# docs/landing.md#refuse
# Compares the heads.
def refuse(a, b):
    # docs/landing.md#notes: only
    # when asked.
    return a == b


class Landing:
    # docs/landing.md#refuse
    # On a method.
    @staticmethod
    # between
    @cached
    def refuse():
        return \"# docs/landing.md#notes\"
";

fn both() -> MemorySourceRepo {
    repo(&[
        ("docs/landing.md", "# Landing\n\n## Refuse\n\n## Notes\n"),
        ("land.py", LAND),
        (
            "land.rs",
            "// docs/landing.md#refuse\n// Compares the heads.\nfn refuse() {}\n",
        ),
    ])
}

fn call(languages: Languages, op: &str, input: Value) -> Value {
    call_with("", languages, &both(), op, input).unwrap().output
}

fn two_languages() -> Languages {
    Languages::shipped().with(python())
}

const HEADED: &str = "land.py:1 docs/landing.md#landing file land.py 1-18: ";
const ABOVE: &str = "land.py:3 docs/landing.md#refuse function refuse 3-8: Compares the heads.";
const INSIDE: &str = "land.py:6 docs/landing.md#notes function refuse 3-8: only\nwhen asked.";
const METHOD: &str = "land.py:12 docs/landing.md#refuse function Landing.refuse 12-18: \
                      On a method.";
const RUST: &str = "land.rs:1 docs/landing.md#refuse function refuse 1-3: Compares the heads.";

#[test]
fn its_comments_cover_its_items_as_rusts_do() {
    let output = call(
        two_languages(),
        "citation.from",
        json!({ "path": "land.py" }),
    );
    assert_eq!(told(&output), [HEADED, ABOVE, INSIDE, METHOD]);
    assert_eq!(output["not_analysed"], Value::Null);
    assert_eq!(output["partly_parsed"], json!([]));
}

#[test]
fn one_lookup_reads_both_languages() {
    let to = call(
        two_languages(),
        "citation.to",
        json!({ "target": "docs/landing.md#refuse" }),
    );
    assert_eq!(told(&to), [ABOVE, METHOD, RUST]);
    assert_eq!(to["not_analysed"], json!([]));
    let list = call(two_languages(), "citation.list", json!({}));
    assert_eq!(told(&list), [HEADED, ABOVE, INSIDE, METHOD, RUST]);
    assert_eq!(list["uncited"], json!([]));
}

#[test]
fn without_its_definition_its_files_are_not_analysed() {
    let from = call(
        Languages::shipped(),
        "citation.from",
        json!({ "path": "land.py" }),
    );
    assert_eq!(from["not_analysed"], "no-language");
    let list = call(Languages::shipped(), "citation.list", json!({}));
    assert_eq!(told(&list), [RUST]);
    assert_eq!(
        list["not_analysed"],
        json!([{
            "reason": "no-language", "extension": "py", "count": 1, "paths": ["land.py"]
        }])
    );
}
