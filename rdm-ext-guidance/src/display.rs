//! The guidance extension's views: what `rdm guidance list` and `rdm
//! guidance show` print with `--format human`, `table` and `markdown`,
//! through the shared rendering framework, decoded from the JSON the
//! operations return ([`crate::json`]).

use rdm_host::View;
use serde_json::Value;

use crate::document::Reviewer;
use crate::json::{DocumentJson, SelectionJson};

/// `guidance.list`: the revision read, then a row per document.
///
/// # Errors
///
/// The decode error, when `output` is not a selection.
pub fn list(output: &Value) -> Result<View, serde_json::Error> {
    let selection: SelectionJson = serde_json::from_value(output.clone())?;
    let view = header(&selection);
    let rows: Vec<Vec<String>> = selection
        .documents
        .into_iter()
        .map(|document| {
            vec![
                document.path.clone(),
                kind(&document),
                document.stages.join(", "),
                scope(&document),
                reviewers(&document),
                anchors(&document),
            ]
        })
        .collect();
    Ok(view.table(
        ["Path", "Kind", "Stages", "Scope", "Reviewers", "Anchors"]
            .map(str::to_string)
            .to_vec(),
        rows,
        Some(EMPTY.to_string()),
    ))
}

/// `guidance.show`: the revision read, then each document under its own
/// heading, its text as written.
///
/// # Errors
///
/// The decode error, when `output` is not a selection.
pub fn show(output: &Value) -> Result<View, serde_json::Error> {
    let selection: SelectionJson = serde_json::from_value(output.clone())?;
    let view = header(&selection);
    if selection.documents.is_empty() {
        return Ok(view.paragraph(EMPTY));
    }
    Ok(selection
        .documents
        .into_iter()
        .fold(view, |view, document| {
            view.heading(2, format!("{} ({})", document.title, document.path))
                .fields([
                    ("Kind", kind(&document)),
                    ("Stages", document.stages.join(", ")),
                    ("Scope", scope(&document)),
                    ("Reviewers", reviewers(&document)),
                    ("Anchors", anchors(&document)),
                ])
                .body(document.body.unwrap_or_default())
        }))
}

/// What an empty selection prints.
const EMPTY: &str = "No guidance applies.";

/// The revision read, and that the documents are the fallback when they
/// are.
fn header(selection: &SelectionJson) -> View {
    let view = View::new().fields([("Revision", selection.revision.as_str())]);
    if !selection.fallback {
        return view;
    }
    let instead = match selection.documents.first() {
        Some(document) => format!("using {} instead.", document.path),
        None => "and there is no project instructions file to use instead.".to_string(),
    };
    view.paragraph(format!(
        "No guidance document matches {}; {instead}",
        selection.location
    ))
}

/// The document's kind, and that it is the trust model when it is one.
fn kind(document: &DocumentJson) -> String {
    if document.trust_model {
        format!("{} (trust model)", document.kind)
    } else {
        document.kind.clone()
    }
}

/// The document's scope: its patterns, or `all`.
fn scope(document: &DocumentJson) -> String {
    document
        .scope
        .as_ref()
        .map_or_else(|| "all".to_string(), |patterns| patterns.join(", "))
}

/// The document's reviewers, `all` when it names every one.
fn reviewers(document: &DocumentJson) -> String {
    if document.reviewers.len() == Reviewer::ALL.len() {
        "all".to_string()
    } else {
        document.reviewers.join(", ")
    }
}

/// The IDs of the document's anchors, or `none`.
fn anchors(document: &DocumentJson) -> String {
    if document.anchors.is_empty() {
        return "none".to_string();
    }
    let ids: Vec<&str> = document
        .anchors
        .iter()
        .map(|anchor| anchor.id.as_str())
        .collect();
    ids.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{fallback, parse};
    use rdm_host::NoSpell;
    use serde_json::json;

    const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

    fn selection(documents: Vec<DocumentJson>, fallback: bool) -> Value {
        serde_json::to_value(SelectionJson {
            revision: REVISION.to_string(),
            location: "docs/guidance/*.md".to_string(),
            fallback,
            documents,
        })
        .unwrap()
    }

    fn testing() -> DocumentJson {
        let text = "---\ntitle: Testing\nkind: practice\nstages: [review]\n\
                    scope: [src/]\nreviewers: [tests]\n---\n\n\
                    ### TDD-1 — Test first\n\nWrite  the test *first*.\n";
        let document = parse("docs/guidance/testing.md", text).unwrap().document;
        DocumentJson::new(document, true)
    }

    #[test]
    fn a_list_has_the_revision_and_a_row_per_document() {
        let whole = DocumentJson::new(fallback("CLAUDE.md", String::new()), false);
        let text = list(&selection(vec![testing(), whole], false))
            .unwrap()
            .text(&NoSpell);
        assert!(text.contains(REVISION), "{text}");
        let row = |path: &str| {
            text.lines()
                .find(|line| line.contains(path))
                .unwrap_or_else(|| panic!("no row for {path}: {text}"))
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            row("testing.md"),
            [
                "docs/guidance/testing.md",
                "practice",
                "review",
                "src/",
                "tests",
                "TDD-1"
            ]
        );
        assert_eq!(row("CLAUDE.md")[5..], ["all", "all", "none"]);
    }

    #[test]
    fn show_prints_each_body_as_written() {
        let output = selection(vec![testing()], false);
        for text in [
            show(&output).unwrap().text(&NoSpell),
            show(&output).unwrap().markdown(&NoSpell),
        ] {
            assert!(text.contains(REVISION), "{text}");
            assert!(
                text.contains("Testing (docs/guidance/testing.md)"),
                "{text}"
            );
            assert!(
                text.contains("### TDD-1 — Test first\n\nWrite  the test *first*.\n"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_trust_model_is_named_as_one() {
        let document = |extra: &str| {
            let text =
                format!("---\ntitle: T\nkind: premise\nstages: [plan, review]\n{extra}---\n");
            DocumentJson::new(parse("trust.md", &text).unwrap().document, true)
        };
        let marked = selection(vec![document("trust_model: true\n")], false);
        let unmarked = selection(vec![document("")], false);
        for view in [list, show] {
            let text = |output: &Value| view(output).unwrap().text(&NoSpell);
            assert!(text(&marked).contains("premise (trust model)"));
            assert!(text(&unmarked).contains("premise"));
            assert!(!text(&unmarked).contains("trust model"));
        }
    }

    #[test]
    fn a_document_of_an_rdm_without_the_mark_is_no_trust_model() {
        let mut written = serde_json::to_value(testing()).unwrap();
        assert_eq!(written["trust_model"], json!(false));
        written.as_object_mut().unwrap().remove("trust_model");
        let read: DocumentJson = serde_json::from_value(written).unwrap();
        assert_eq!(read, testing());
    }

    #[test]
    fn the_fallback_and_an_empty_selection_say_so() {
        let whole = DocumentJson::new(fallback("CLAUDE.md", "Be brief.\n".into()), true);
        for view in [list, show] {
            let used = view(&selection(vec![whole.clone()], true))
                .unwrap()
                .text(&NoSpell);
            assert!(used.contains("docs/guidance/*.md"), "{used}");
            assert!(used.contains("using CLAUDE.md instead"), "{used}");
            let none = view(&selection(Vec::new(), false)).unwrap().text(&NoSpell);
            assert!(none.contains(EMPTY) && !none.contains("instead"), "{none}");
            assert!(view(&json!([])).is_err());
        }
    }
}
