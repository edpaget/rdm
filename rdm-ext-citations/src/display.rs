//! The citation extension's views: what `rdm citation to`, `from` and `list`
//! print with `--format human`, `table` and `markdown`, through the shared
//! rendering framework, decoded from the JSON the operations return
//! ([`crate::json`]).

use rdm_host::View;
use serde_json::Value;

use crate::json::{
    Broken, CitationJson, FromJson, ListJson, PartlyParsedJson, SkippedJson, ToJson,
};

/// `citation.to`: the revision read, a row per citation, and in one line what
/// was not analysed.
///
/// # Errors
///
/// The decode error, when `output` is not what the operation returns.
pub fn to(output: &Value) -> Result<View, serde_json::Error> {
    let ToJson {
        revision,
        target,
        citations,
        not_analysed,
        partly_parsed,
        ..
    } = serde_json::from_value(output.clone())?;
    let target = match target.heading {
        Some(heading) => format!("{}#{heading}", target.document),
        None => target.document,
    };
    let view = table(
        header(&revision),
        citations.iter(),
        format!("No code comment cites {target}."),
    );
    let view = parts(view, &partly_parsed);
    if not_analysed.is_empty() {
        return Ok(view);
    }
    let count: usize = not_analysed.iter().map(|skipped| skipped.count).sum();
    let groups: Vec<String> = not_analysed.iter().map(group).collect();
    Ok(view.paragraph(format!(
        "Not analysed, {count} in all: {}.",
        groups.join(", ")
    )))
}

/// `citation.from`: the revision read and a row per citation, or why the file
/// was not analysed.
///
/// # Errors
///
/// The decode error, when `output` is not what the operation returns.
pub fn from(output: &Value) -> Result<View, serde_json::Error> {
    let FromJson {
        revision,
        path,
        not_analysed,
        citations,
        partly_parsed,
        ..
    } = serde_json::from_value(output.clone())?;
    let view = header(&revision);
    if let Some(reason) = not_analysed {
        return Ok(view.paragraph(format!("{path} was not analysed: {reason}.")));
    }
    let view = table(view, citations.iter(), format!("{path} cites no document."));
    Ok(parts(view, &partly_parsed))
}

/// `citation.list`: the citations, the broken ones, the sections none names
/// by document, and a line per group of files not analysed.
///
/// # Errors
///
/// The decode error, when `output` is not what the operation returns.
pub fn list(output: &Value) -> Result<View, serde_json::Error> {
    let ListJson {
        revision,
        documents,
        citations,
        uncited,
        not_analysed,
        partly_parsed,
    } = serde_json::from_value(output.clone())?;
    let whole = citations.iter().filter(|found| found.broken.is_none());
    let broken = citations.iter().filter(|found| found.broken.is_some());
    let view = header(&revision).fields([("Documents", documents)]);
    let view = table(
        view.heading(2, "Citations"),
        whole,
        "No code comment cites a section.".to_string(),
    );
    let view = table(
        view.heading(2, "Broken"),
        broken,
        "No citation is broken.".to_string(),
    );

    let mut view = view.heading(2, "Uncited sections");
    if uncited.is_empty() {
        view = view.paragraph("Every section is cited.");
    }
    for document in uncited.chunk_by(|a, b| a.document == b.document) {
        let sections = document
            .iter()
            .map(|section| format!("#{} — {}", section.heading, section.title))
            .collect();
        view = view.heading(3, &document[0].document).list(sections);
    }

    view = view.heading(2, "Not analysed");
    view = if not_analysed.is_empty() {
        view.paragraph("Every file was analysed.")
    } else {
        view.list(
            not_analysed
                .iter()
                .map(|skipped| format!("{}: {}", group(skipped), skipped.reason))
                .collect(),
        )
    };
    Ok(parts(view, &partly_parsed))
}

fn header(revision: &str) -> View {
    View::new().fields([("Revision", revision)])
}

/// `view` with a row per citation, or `empty`.
fn table<'c>(view: View, citations: impl Iterator<Item = &'c CitationJson>, empty: String) -> View {
    view.table(
        ["Place", "Covers", "Section", "Text"]
            .map(str::to_string)
            .to_vec(),
        citations.map(row).collect(),
        Some(empty),
    )
}

fn row(citation: &CitationJson) -> Vec<String> {
    let covers = &citation.covers;
    let section = format!("{}#{}", citation.document, citation.heading);
    let words: Vec<&str> = citation.text.split_whitespace().collect();
    vec![
        format!("{}:{}", citation.path, citation.line),
        format!(
            "{} {} ({}-{})",
            covers.kind, covers.name, covers.lines.start, covers.lines.end
        ),
        match citation.broken {
            None => section,
            Some(Broken::DocumentMissing) => format!("{section} (no such document)"),
            Some(Broken::HeadingMissing) => format!("{section} (no such heading)"),
        },
        words.join(" "),
    ]
}

/// `view` with a line per file read in part.
fn parts(view: View, partly_parsed: &[PartlyParsedJson]) -> View {
    partly_parsed.iter().fold(view, |view, file| {
        view.paragraph(format!(
            "{} was read in part: its line {} is not understood, so what is there may be \
             missing or misplaced.",
            file.path, file.line
        ))
    })
}

/// `skipped` as a number of files: "970 `.snap` files".
fn group(skipped: &SkippedJson) -> String {
    let files = if skipped.count == 1 { "file" } else { "files" };
    match &skipped.extension {
        Some(extension) => format!("{} `.{extension}` {files}", skipped.count),
        None => format!("{} {files} without an extension", skipped.count),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::NoSpell;
    use serde_json::json;

    const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

    fn citation(line: u32, broken: Value) -> Value {
        json!({
            "path": "src/land.rs", "line": line, "document": "docs/landing.md",
            "heading": format!("h{line}"), "title": null,
            "text": "Compares\nthe heads.",
            "covers": {
                "kind": "function", "name": "Landing::refuse",
                "lines": { "start": 11, "end": 40 }
            },
            "broken": broken
        })
    }

    fn skipped() -> Value {
        json!([
            { "reason": "no-language", "extension": null, "count": 1 },
            { "reason": "no-language", "extension": "snap", "count": 970 },
        ])
    }

    #[test]
    fn a_citation_is_one_row_whatever_its_text() {
        let output = json!({
            "revision": REVISION, "documents": "docs/**/*.md",
            "target": {
                "document": "docs/landing.md", "heading": "h12", "title": "H", "broken": null
            },
            "citations": [citation(12, Value::Null)],
            "not_analysed": skipped(), "partly_parsed": []
        });
        let text = to(&output).unwrap().text(&NoSpell);
        assert!(text.contains(REVISION), "{text}");
        let row = text.lines().find(|line| line.contains("land.rs:12"));
        for cell in [
            "function Landing::refuse (11-40)",
            "docs/landing.md#h12",
            "Compares the heads.",
        ] {
            assert!(row.unwrap().contains(cell), "{cell}: {text}");
        }
        assert!(
            text.contains("971 in all: 1 file without an extension, 970 `.snap` files."),
            "{text}"
        );
    }

    #[test]
    fn nothing_found_and_nothing_analysed_say_so() {
        let mut output = json!({
            "revision": REVISION, "documents": "docs/**/*.md", "path": "src/a.py",
            "not_analysed": "no-language", "citations": [], "partly_parsed": []
        });
        let text = from(&output).unwrap().text(&NoSpell);
        assert!(
            text.contains("src/a.py was not analysed: no language definition."),
            "{text}"
        );
        output["not_analysed"] = json!("too-complex");
        let text = from(&output).unwrap().text(&NoSpell);
        assert!(text.contains("too many steps to parse"), "{text}");
        output["not_analysed"] = Value::Null;
        output["partly_parsed"] = json!([{ "path": "src/a.py", "line": 129 }]);
        let text = from(&output).unwrap().text(&NoSpell);
        assert!(text.contains("src/a.py cites no document."), "{text}");
        assert!(text.contains("line 129"), "{text}");
        for view in [to, from, list] {
            assert!(view(&json!([])).is_err());
        }
    }

    #[test]
    fn a_list_separates_the_broken_and_groups_the_uncited() {
        let section = |document: &str, heading: &str| {
            json!({
                "document": document, "heading": heading, "title": heading.to_uppercase(),
                "lines": { "start": 1, "end": 2 }
            })
        };
        let output = json!({
            "revision": REVISION, "documents": "docs/**/*.md",
            "citations": [
                citation(1, Value::Null),
                citation(2, json!("heading-missing")),
                citation(3, json!("document-missing")),
            ],
            "uncited": [section("docs/a.md", "x"), section("docs/a.md", "y"), section("docs/b.md", "z")],
            "not_analysed": skipped(), "partly_parsed": []
        });
        let text = list(&output).unwrap().markdown(&NoSpell);
        let at = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("no {needle}: {text}"))
        };
        assert_eq!(text.matches("### docs/a.md").count(), 1, "{text}");
        let order = [
            "## Citations",
            "land.rs:1 ",
            "## Broken",
            "#h2 (no such heading)",
            "#h3 (no such document)",
            "## Uncited sections",
            "### docs/a.md",
            "#x — X",
            "#y — Y",
            "### docs/b.md",
            "#z — Z",
            "## Not analysed",
            "970 `.snap` files: no language definition",
        ]
        .map(at);
        assert!(order.is_sorted(), "{order:?}: {text}");
    }
}
