//! The citations in a comment, and the text that goes with each.
//!
//! # What is a citation
//!
//! docs/specs/plan-data/citations.md#writing-a-citation says how to write one.
//! Exactly, it is `<path>#<heading>`, where
//!
//! - the path is the longest run before the `#` that holds no white space,
//!   quote, backtick, bracket, `|`, `,`, `;`, `*` or `#`. It names a markdown
//!   file the project's glob matches as a whole, spelled from the repository
//!   root: no leading `/`, no empty, `.` or `..` segment. A run holding a `:`
//!   is no such path, whatever the glob: it is a URL or another reference
//!   scheme.
//! - the heading is the longest run after the `#` of characters a heading's
//!   slug can hold ([`slug_prefix`]), and is compared as it is written.
//!
//! A path without a heading is not a citation, and one split over two lines
//! is not found.
//!
//! # Its text
//!
//! Where only punctuation precedes the citation on its line, its text is what
//! follows: the rest of the line, then the next lines, to the end of the
//! paragraph or to the next line that starts with a citation. Empty lines
//! directly after the citation are skipped. Citations with nothing but
//! punctuation or a line break between them share the text after the last
//! one. Where words precede it, its text is the whole paragraph.

use std::collections::HashSet;
use std::sync::Arc;

use rdm_extkit::glob::Pattern;
use rdm_kernel::heading::{is_markdown_path, slug_prefix};

use crate::language::CommentLine;

/// The longest path a file can have, in bytes. No longer run is matched
/// against the glob: source text is not trusted, and [`may_cite`] tries every
/// end of a run.
const LONGEST_PATH: usize = 4096;

/// How many characters of a citation's text are kept. Source text is not
/// trusted, and one text can belong to many citations.
const TEXT_LENGTH: usize = 4000;

/// One citation of a document's section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    /// The line it is on.
    pub line: u32,
    /// The document's path, from the repository root.
    pub document: String,
    /// The heading, as written.
    pub heading: String,
    /// What the comment says of it; empty when that is nothing. Citations with
    /// the same text share it.
    pub text: Arc<str>,
}

/// The citations in the comment `lines` of the documents `documents`
/// matches, in order. The same section twice on one line counts once.
///
/// # Examples
///
/// ```
/// use rdm_ext_citations::citation::find;
/// use rdm_ext_citations::language::CommentLine;
/// use rdm_extkit::glob::Pattern;
///
/// let lines = ["specs/landing.md#refuse-a-stale-review", "Compares the heads."];
/// let lines: Vec<CommentLine> = (7..)
///     .zip(lines)
///     .map(|(number, text)| CommentLine { number, text: text.to_string() })
///     .collect();
/// let found = find(&lines, &Pattern::new("specs/**/*.md").unwrap());
/// assert_eq!(found.len(), 1);
/// assert_eq!((found[0].line, found[0].document.as_str()), (7, "specs/landing.md"));
/// assert_eq!(found[0].heading, "refuse-a-stale-review");
/// assert_eq!(&*found[0].text, "Compares the heads.");
/// ```
#[must_use]
pub fn find(lines: &[CommentLine], documents: &Pattern) -> Vec<Citation> {
    let read: Vec<Line<'_>> = lines
        .iter()
        .map(|line| Line::read(&line.text, documents))
        .collect();
    if read.iter().all(|line| line.spots.is_empty()) {
        return Vec::new();
    }
    let following = following(&read);
    let mut paragraph = 0;
    // The text of the paragraph, once a citation has asked for it.
    let mut whole: Option<Arc<str>> = None;
    let mut citations: Vec<Citation> = Vec::new();
    for (at, line) in read.iter().enumerate() {
        if line.text.is_empty() {
            paragraph = at + 1;
            whole = None;
        }
        let mut seen = HashSet::new();
        for spot in &line.spots {
            if !seen.insert((spot.document, spot.heading)) {
                continue;
            }
            let text = if spot.leads {
                &following[at]
            } else {
                whole.get_or_insert_with(|| {
                    joined(to_paragraph_end(&read[paragraph..]).map(|line| line.text))
                })
            };
            citations.push(Citation {
                line: lines[at].number,
                document: spot.document.to_string(),
                heading: spot.heading.to_string(),
                text: Arc::clone(text),
            });
        }
    }
    citations
}

/// Whether the file `text` may hold a citation of a document `documents`
/// matches, in any language: whether some end of the run before a `#`
/// matches, since the mark that opens a comment can be glued to the path.
///
/// It accepts every file with a citation, and some without one.
#[must_use]
pub fn may_cite(text: &str, documents: &Pattern) -> bool {
    text.match_indices('#').any(|(hash, _)| {
        let run = run_before(&text[..hash]);
        is_markdown_path(run)
            && run
                .char_indices()
                .filter(|(at, _)| run.len() - at <= LONGEST_PATH)
                .any(|(at, _)| documents.matches(&run[at..]))
    })
}

/// One line of a comment, with the citations on it.
struct Line<'a> {
    text: &'a str,
    spots: Vec<Spot<'a>>,
}

/// One citation on a line.
struct Spot<'a> {
    document: &'a str,
    heading: &'a str,
    /// Where on the line it ends.
    end: usize,
    /// Whether only punctuation and other citations precede it.
    leads: bool,
}

impl<'a> Line<'a> {
    fn read(text: &'a str, documents: &Pattern) -> Line<'a> {
        let mut spots: Vec<Spot<'a>> = Vec::new();
        for (hash, _) in text.match_indices('#') {
            let document = run_before(&text[..hash]);
            let heading = slug_prefix(&text[hash + 1..]);
            if heading.is_empty() || !is_document(document, documents) {
                continue;
            }
            let (from, led) = spots
                .last()
                .map_or((0, true), |spot| (spot.end, spot.leads));
            let between = &text[from..hash - document.len()];
            spots.push(Spot {
                document,
                heading,
                end: hash + 1 + heading.len(),
                leads: led && !between.contains(char::is_alphanumeric),
            });
        }
        Line { text, spots }
    }

    /// What follows the citations the line starts with; `None` when it starts
    /// with none.
    fn rest(&self) -> Option<&'a str> {
        let last = self.spots.iter().take_while(|spot| spot.leads).last()?;
        Some(without_punctuation(&self.text[last.end..]))
    }
}

/// The path at the end of `text`, as far back as one can go.
fn run_before(text: &str) -> &str {
    let ends = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '\'' | '"' | '`' | '\u{2018}'..='\u{201f}' | '\u{ab}' | '\u{bb}'
            )
            || matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>')
            || matches!(c, '|' | ',' | ';' | '*' | '#')
    };
    text.rfind(ends)
        .and_then(|at| {
            text[at..]
                .chars()
                .next()
                .map(|c| &text[at + c.len_utf8()..])
        })
        .unwrap_or(text)
}

/// Whether `path` is the plain path of a document `documents` matches.
fn is_document(path: &str, documents: &Pattern) -> bool {
    path.len() <= LONGEST_PATH
        && is_markdown_path(path)
        && !path.contains(':')
        && !path
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
        && documents.matches(path)
}

/// `rest`, what follows a citation on its line, without the punctuation that
/// separates the two: what is glued to the citation, then each word made of
/// punctuation alone. The first real word keeps its own, as `` `head` `` does.
fn without_punctuation(rest: &str) -> &str {
    let glued = |c: char| !c.is_alphanumeric() && !c.is_whitespace();
    let mut rest = rest.trim_start_matches(glued).trim_start();
    while let Some(word) = rest.split_whitespace().next()
        && !word.contains(char::is_alphanumeric)
    {
        rest = rest[word.len()..].trim_start();
    }
    rest
}

/// For each line that starts with a citation, the text that follows it;
/// nothing for the others.
fn following(lines: &[Line<'_>]) -> Vec<Arc<str>> {
    let mut found: Vec<Arc<str>> = vec![Arc::default(); lines.len()];
    for at in (0..lines.len()).rev() {
        let Some(rest) = lines[at].rest() else {
            continue;
        };
        let after = &lines[at + 1..];
        let starts = |line: &Line<'_>| line.rest().is_some();
        if rest.is_empty() && after.first().is_some_and(starts) {
            found[at] = Arc::clone(&found[at + 1]);
            continue;
        }
        let skipped = if rest.is_empty() {
            after.iter().take_while(|line| line.text.is_empty()).count()
        } else {
            0
        };
        let own = Some(rest).filter(|rest| !rest.is_empty());
        let next = to_paragraph_end(&after[skipped..]).take_while(|line| !starts(line));
        found[at] = joined(own.into_iter().chain(next.map(|line| line.text)));
    }
    found
}

/// The first of `lines`, up to an empty one.
fn to_paragraph_end<'l, 'a>(lines: &'l [Line<'a>]) -> impl Iterator<Item = &'l Line<'a>> {
    lines.iter().take_while(|line| !line.text.is_empty())
}

/// `lines` as one text, cut to [`TEXT_LENGTH`] characters.
fn joined<'a>(lines: impl Iterator<Item = &'a str>) -> Arc<str> {
    let mut text = String::new();
    let mut room = TEXT_LENGTH;
    for line in lines {
        if !text.is_empty() {
            text.push('\n');
        }
        let Some((cut, _)) = line.char_indices().nth(room) else {
            text.push_str(line);
            room -= line.chars().count();
            continue;
        };
        text.push_str(&line[..cut]);
        text.push('…');
        break;
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs() -> Pattern {
        Pattern::new("docs/**/*.md").unwrap()
    }

    /// The comment of `text`, whose first line is line 1.
    fn comment(text: &str) -> Vec<CommentLine> {
        (1..)
            .zip(text.split('\n'))
            .map(|(number, text)| CommentLine {
                number,
                text: text.to_string(),
            })
            .collect()
    }

    fn targets(text: &str, documents: &Pattern) -> Vec<String> {
        find(&comment(text), documents)
            .into_iter()
            .map(|citation| format!("{}#{}", citation.document, citation.heading))
            .collect()
    }

    /// Each citation's document and heading with its text.
    fn told(text: &str) -> Vec<(String, String)> {
        find(&comment(text), &docs())
            .into_iter()
            .map(|citation| {
                (
                    format!("{}#{}", citation.document, citation.heading),
                    citation.text.to_string(),
                )
            })
            .collect()
    }

    fn pair(target: &str, text: &str) -> (String, String) {
        (target.to_string(), text.to_string())
    }

    #[test]
    fn a_citation_ends_where_neither_a_path_nor_a_slug_goes_on() {
        for (text, target) in [
            ("docs/a.md#x", "docs/a.md#x"),
            ("(docs/a.md#x)", "docs/a.md#x"),
            ("see `docs/a.md#x`.", "docs/a.md#x"),
            ("[the rule](docs/a.md#x)", "docs/a.md#x"),
            ("<docs/a.md#x>", "docs/a.md#x"),
            ("“docs/a.md#x”", "docs/a.md#x"),
            ("'docs/a.md#x'", "docs/a.md#x"),
            ("|docs/a.md#x|", "docs/a.md#x"),
            ("*docs/a.md#x*", "docs/a.md#x"),
            ("a,docs/a.md#x;b", "docs/a.md#x"),
            ("docs/a.md#x.", "docs/a.md#x"),
            ("docs/a.md#x, because", "docs/a.md#x"),
            ("docs/a.md#x: because", "docs/a.md#x"),
            ("docs/a.md#x—because", "docs/a.md#x"),
            ("docs/a/b.markdown#x", ""),
            ("docs/a/b.md#a-b_c-1", "docs/a/b.md#a-b_c-1"),
            ("docs/a.md#café", "docs/a.md#café"),
            ("docs/a.md#Some-Heading", "docs/a.md#Some-Heading"),
            ("docs/a.md#L5", "docs/a.md#L5"),
        ] {
            let found = targets(text, &docs());
            let expected: Vec<&str> = Some(target).filter(|t| !t.is_empty()).into_iter().collect();
            assert_eq!(found, expected, "{text}");
        }
    }

    #[test]
    fn anything_else_is_not_a_citation() {
        for text in [
            "docs/a.md",
            "docs/a.md#",
            "docs/a.md#.x",
            "docs/a.md #x",
            "docs/a.rs#x",
            "docs/#x",
            "src/a.md#x",
            "a.md#x",
            "#x",
            "/docs/a.md#x",
            "./docs/a.md#x",
            "../docs/a.md#x",
            "docs//a.md#x",
            "docs/./a.md#x",
            "docs/../docs/a.md#x",
            "docs/my file.md#x",
            "rdm:src/docs/a.md#x",
            "https://host/docs/a.md#x",
            "docs/a\n.md#x",
        ] {
            assert_eq!(targets(text, &docs()), [""; 0], "{text}");
        }
    }

    #[test]
    fn the_glob_says_which_documents_count() {
        let specs = Pattern::new("specs/*.markdown").unwrap();
        let text = "docs/a.md#x specs/b.markdown#y specs/deep/c.markdown#z";
        assert_eq!(targets(text, &specs), ["specs/b.markdown#y"]);
        // Not even a glob that starts with a wildcard takes a URL, another
        // scheme's reference or a relative path for a document.
        let any = Pattern::new("**/*.md").unwrap();
        for text in [
            "rdm:src/docs/a.md#x",
            "https://host/docs/a.md#x",
            "see:docs/a.md#x",
            "./docs/a.md#x",
            "/docs/a.md#x",
        ] {
            assert_eq!(targets(text, &any), [""; 0], "{text}");
        }
        assert_eq!(targets("a.md#x src/b.md#y", &any), ["a.md#x", "src/b.md#y"]);
        // A file that is not markdown has no headings, whatever the glob.
        let all = Pattern::new("docs/").unwrap();
        assert_eq!(targets("docs/a.txt#x docs/a.md#y", &all), ["docs/a.md#y"]);
    }

    #[test]
    fn a_section_counts_once_per_line() {
        let text = "docs/a.md#x and docs/a.md#x, docs/a.md#y\ndocs/a.md#x";
        assert_eq!(
            targets(text, &docs()),
            ["docs/a.md#x", "docs/a.md#y", "docs/a.md#x"]
        );
        let lines: Vec<u32> = find(&comment(text), &docs())
            .iter()
            .map(|citation| citation.line)
            .collect();
        assert_eq!(lines, [1, 1, 2]);
    }

    #[test]
    fn the_text_of_a_leading_citation_is_what_follows_it() {
        for (text, told_as) in [
            ("docs/a.md#x\nCompares the heads.", "Compares the heads."),
            ("docs/a.md#x: compares\nthe heads.", "compares\nthe heads."),
            ("- `docs/a.md#x` — compares", "compares"),
            ("docs/a.md#x `head` is compared", "`head` is compared"),
            ("docs/a.md#x -1 is refused", "-1 is refused"),
            ("before\n\ndocs/a.md#x\none\n\ntwo", "one"),
            ("docs/a.md#x\n\n\none\ntwo\n\nthree", "one\ntwo"),
            ("docs/a.md#x one\n\ntwo", "one"),
            ("docs/a.md#x", ""),
            ("docs/a.md#x.\n\n", ""),
        ] {
            assert_eq!(told(text), [pair("docs/a.md#x", told_as)], "{text}");
        }
    }

    #[test]
    fn the_text_of_a_citation_after_words_is_its_paragraph() {
        let text = "apart\n\nThis\nfollows docs/a.md#x because\nof it.\n\napart";
        assert_eq!(
            told(text),
            [pair(
                "docs/a.md#x",
                "This\nfollows docs/a.md#x because\nof it."
            )]
        );
    }

    #[test]
    fn citations_side_by_side_share_the_text_after_the_last() {
        for text in [
            "docs/a.md#x, docs/b.md#y: both",
            "docs/a.md#x\ndocs/b.md#y\nboth",
            "- docs/a.md#x,\n- docs/b.md#y\n\nboth",
        ] {
            assert_eq!(
                told(text),
                [pair("docs/a.md#x", "both"), pair("docs/b.md#y", "both")],
                "{text}"
            );
        }
    }

    #[test]
    fn a_shared_text_is_kept_once() {
        for text in [
            "docs/a.md#x, docs/b.md#y: both",
            "docs/a.md#x\ndocs/b.md#y\nboth",
            "both docs/a.md#x and docs/b.md#y\nand docs/c.md#z",
        ] {
            let found = find(&comment(text), &docs());
            assert!(found.len() > 1, "{text}");
            for citation in &found {
                assert!(Arc::ptr_eq(&citation.text, &found[0].text), "{text}");
            }
        }
    }

    // Comparing each citation with all before it on the line would take longer
    // here than a test may run.
    #[test]
    fn a_line_can_hold_any_number_of_citations() {
        let count = 200_000;
        let sections: Vec<String> = (0..count).map(|at| format!("docs/a.md#{at}")).collect();
        let once = sections.join(" ");
        let twice = format!("{once} {once}");
        assert_eq!(targets(&twice, &docs()), sections);
    }

    #[test]
    fn a_line_that_starts_with_a_citation_ends_the_text_of_the_one_before() {
        assert_eq!(
            told("docs/a.md#x one\nmore\ndocs/b.md#y two, see docs/c.md#z\nand on"),
            [
                pair("docs/a.md#x", "one\nmore"),
                pair("docs/b.md#y", "two, see docs/c.md#z\nand on"),
                pair(
                    "docs/c.md#z",
                    "docs/a.md#x one\nmore\ndocs/b.md#y two, see docs/c.md#z\nand on"
                ),
            ]
        );
        // An empty line is not nothing: the first is left without a text.
        assert_eq!(
            told("docs/a.md#x\n\ndocs/b.md#y\ntwo"),
            [pair("docs/a.md#x", ""), pair("docs/b.md#y", "two")]
        );
    }

    #[test]
    fn a_text_without_end_is_cut() {
        let long = format!("docs/a.md#x {}\nmore", "é".repeat(TEXT_LENGTH + 1));
        let text = &told(&long)[0].1;
        assert_eq!(text.chars().count(), TEXT_LENGTH + 1);
        assert!(text.ends_with("é…"));
    }

    #[test]
    fn the_filter_accepts_every_citation_with_a_marker_glued_to_it() {
        for text in [
            "docs/a.md#x",
            "// docs/a.md#x",
            "//docs/a.md#x",
            "#docs/a.md#x",
            "--docs/a.md#x",
            "/*docs/a.md#x*/",
            "%é docs/a.md#x",
            "fn a() {}\n// (docs/deep/a.md#x)\n",
            "a#b docs/b.md, docs/a.md#x",
        ] {
            assert!(may_cite(text, &docs()), "{text}");
        }
        for text in [
            "",
            "docs/a.md",
            "// docs/a.md x#",
            "src/a.md#x",
            "docs/a.rs#x",
        ] {
            assert!(!may_cite(text, &docs()), "{text}");
        }
        let long = format!("{}docs/a.md#x", "/".repeat(LONGEST_PATH * 2));
        assert!(may_cite(&long, &docs()));
    }
}
