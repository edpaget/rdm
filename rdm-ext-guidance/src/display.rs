//! The guidance extension's views: what `rdm guidance list`, `rdm guidance
//! show` and `rdm guidance units` print with `--format human`, `table` and
//! `markdown`, through the shared rendering framework, decoded from the JSON
//! the operations return ([`crate::json`]).

use rdm_extkit::text::visible;
use rdm_host::View;
use serde_json::Value;

use crate::document::Reviewer;
use crate::json::{DocumentJson, LeftOutJson, LeftOutReason, SelectionJson, SweepJson};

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

/// `guidance.units`: the revision and the window, a row per unit, then the
/// rules that were left out.
///
/// # Errors
///
/// The decode error, when `output` is not a list of units.
pub fn units(output: &Value) -> Result<View, serde_json::Error> {
    let sweep: SweepJson = serde_json::from_value(output.clone())?;
    let shown = sweep.units.len();
    let view = View::new().fields([
        ("Revision", sweep.revision.clone()),
        (
            "Window",
            match sweep.days {
                1 => "1 day".to_string(),
                days => format!("{days} days"),
            },
        ),
        (
            "Units",
            if shown == sweep.total {
                shown.to_string()
            } else {
                format!("{shown} of {}", sweep.total)
            },
        ),
    ]);
    let view = if sweep.fallback {
        view.paragraph(format!(
            "No guidance document matches {}, and the file that stands in for them names no \
             rules.",
            sweep.location
        ))
    } else {
        view
    };
    let rows: Vec<Vec<String>> = sweep
        .units
        .iter()
        .map(|unit| {
            vec![
                unit.rank.to_string(),
                visible(&unit.rule.id).into_owned(),
                visible(&unit.document.path).into_owned(),
                visible(&unit.module).into_owned(),
                format!("{}/{}", unit.part, unit.parts),
                unit.files.len().to_string(),
                unit.commits.to_string(),
                unit.lines.to_string(),
                unit.score.to_string(),
            ]
        })
        .collect();
    let view = view.table(
        [
            "Rank", "Rule", "Document", "Module", "Part", "Files", "Commits", "Lines", "Score",
        ]
        .map(str::to_string)
        .to_vec(),
        rows,
        Some(NO_UNITS.to_string()),
    );
    let paragraphs = [
        (
            LeftOutReason::NoScope,
            "Left out, since the document names no scope",
            " `--rule <rule>` looks for one in every file.",
        ),
        (
            LeftOutReason::NoFile,
            "Left out, since the scope of the document matches no file",
            "",
        ),
    ];
    Ok(paragraphs
        .into_iter()
        .fold(view, |view, (reason, why, next)| {
            match left_out(&sweep.left_out, reason) {
                Some(rules) => view.paragraph(format!("{why}: {rules}.{next}")),
                None => view,
            }
        }))
}

/// The rules of `left_out` with this `reason`, by document; `None` when there
/// is none.
fn left_out(left_out: &[LeftOutJson], reason: LeftOutReason) -> Option<String> {
    let of_reason: Vec<&LeftOutJson> = left_out
        .iter()
        .filter(|left| left.reason == reason)
        .collect();
    let documents: Vec<String> = of_reason
        .chunk_by(|a, b| a.document.path == b.document.path)
        .map(|rules| {
            let ids: Vec<_> = rules.iter().map(|left| visible(&left.rule.id)).collect();
            let path = visible(&rules[0].document.path);
            format!("{} ({path})", ids.join(", "))
        })
        .collect();
    (!documents.is_empty()).then(|| documents.join("; "))
}

/// What an empty selection prints.
const EMPTY: &str = "No guidance applies.";

/// What an empty list of units prints.
const NO_UNITS: &str = "There is nothing to look at.";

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
    use crate::json::{AnchorJson, RuleDocumentJson, UnitJson};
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

    fn sweep(units: Vec<UnitJson>, total: usize) -> SweepJson {
        SweepJson {
            revision: REVISION.to_string(),
            location: "docs/guidance/*.md".to_string(),
            fallback: false,
            days: 180,
            depth: 1,
            max_lines: None,
            spread: false,
            total,
            units,
            left_out: Vec::new(),
        }
    }

    fn rule(id: &str) -> AnchorJson {
        AnchorJson {
            id: id.to_string(),
            title: "A rule".to_string(),
        }
    }

    fn rule_document(path: &str) -> RuleDocumentJson {
        RuleDocumentJson {
            path: path.to_string(),
            title: "Rules".to_string(),
            kind: "practice".to_string(),
        }
    }

    fn printed(sweep: &SweepJson) -> String {
        let output = serde_json::to_value(sweep).unwrap();
        super::units(&output).unwrap().text(&NoSpell)
    }

    #[test]
    fn units_are_a_row_each_and_steer_no_terminal() {
        let unit = UnitJson {
            rank: 1,
            rule: rule("TDD-1"),
            document: rule_document("docs/a\u{1b}[2J.md"),
            module: "src/\u{202e}x".to_string(),
            part: 2,
            parts: 7,
            files: vec!["src/\u{202e}x/a".to_string(), "src/\u{202e}x/b".to_string()],
            commits: 3,
            lines: 15,
            score: 45,
        };
        let text = printed(&sweep(vec![unit.clone()], 2));
        for shown in [REVISION, "180 days", "1 of 2"] {
            assert!(text.contains(shown), "{shown}: {text}");
        }
        let row = text.lines().find(|line| line.contains("TDD-1")).unwrap();
        assert_eq!(
            row.split_whitespace().collect::<Vec<_>>(),
            [
                "1",
                "TDD-1",
                "docs/a\\u{1b}[2J.md",
                "src/\\u{202e}x",
                "2/7",
                "2",
                "3",
                "15",
                "45"
            ]
        );
        assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text}");
        let whole = printed(&SweepJson {
            days: 1,
            ..sweep(vec![unit], 1)
        });
        assert!(
            whole.contains("1 day\n") && !whole.contains(" of "),
            "{whole}"
        );
    }

    #[test]
    fn rules_that_were_left_out_are_named_by_reason_and_document() {
        let left = |id: &str, path: &str, reason| LeftOutJson {
            rule: rule(id),
            document: rule_document(path),
            reason,
        };
        let text = printed(&SweepJson {
            left_out: vec![
                left("A-1", "docs/a.md", LeftOutReason::NoScope),
                left("A-2", "docs/a.md", LeftOutReason::NoScope),
                left("B-1", "docs/b.md", LeftOutReason::NoFile),
                left("C-1", "docs/\u{1b}c.md", LeftOutReason::NoScope),
            ],
            ..sweep(Vec::new(), 0)
        });
        assert!(text.contains(NO_UNITS), "{text}");
        let line = |id: &str| text.lines().find(|line| line.contains(id)).unwrap();
        assert!(
            line("A-1").contains("A-1, A-2 (docs/a.md); C-1 (docs/\\u{1b}c.md)"),
            "{text}"
        );
        assert!(line("A-1").contains("`--rule"), "{text}");
        assert!(line("B-1").contains("B-1 (docs/b.md)"), "{text}");
        assert!(!line("B-1").contains("A-1"), "{text}");
    }

    #[test]
    fn units_say_when_there_is_no_guidance_to_take_rules_from() {
        let text = printed(&SweepJson {
            fallback: true,
            ..sweep(Vec::new(), 0)
        });
        assert!(text.contains("docs/guidance/*.md"), "{text}");
        assert!(text.contains(NO_UNITS), "{text}");
        assert!(super::units(&json!([])).is_err());
    }
}
