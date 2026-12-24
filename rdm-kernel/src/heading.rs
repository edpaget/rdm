//! The headings of a markdown file: their text, the fragment a git forge
//! gives each one, and where each heading's section ends.
//!
//! A `src` link names a heading of a markdown file by that fragment
//! (`rdm:src/<path>.md#<slug>`, see [`crate::link`]), so the same text works
//! on the forge.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use regex::Regex;

use crate::link::markdown_options;
use crate::markdown::split_frontmatter;

/// The mark some editors write at the start of a UTF-8 file. It is not
/// whitespace, so it would hide a heading or frontmatter on the first line.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// One heading of a markdown file, as [`headings`] lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// The heading's level, 1 to 6.
    pub level: u8,
    /// The heading's rendered text: its text and code spans, without markup,
    /// image alt text or inline HTML tags.
    pub text: String,
    /// The fragment that names the heading, unique in the file: GitHub's
    /// slug of the text, with `-1`, `-2`, … after a repeated one. Empty for a
    /// heading whose text has no character a slug keeps; no link can name
    /// that one.
    pub slug: String,
    /// The bytes of the whole file the heading's section covers: from the
    /// heading to the next heading of the same or a higher level, else to the
    /// end of the file. The section of a heading in a block quote or a list
    /// item ends with that container at the latest.
    pub section: Range<usize>,
    /// The section's first and last line in the whole file, 1-based and
    /// inclusive.
    pub lines: (u32, u32),
}

/// Lists the headings of the markdown file `content`, in file order.
///
/// ATX (`## Title`) and setext (underlined) headings count, also inside block
/// quotes and list items. A `#` line in a code block does not, nor does
/// anything in the file's leading YAML frontmatter, and headings written as
/// raw HTML are not found. A byte-order mark at the start of the file is
/// skipped, and no section holds it.
///
/// # Examples
///
/// ```
/// use rdm_kernel::heading::headings;
///
/// let content = "# Guide\n\nIntro.\n\n## What's `new`?\n\nText.\n\n## Usage\n";
/// let found = headings(content);
/// let slugs: Vec<&str> = found.iter().map(|h| h.slug.as_str()).collect();
/// assert_eq!(slugs, ["guide", "whats-new", "usage"]);
/// assert_eq!(found[1].text, "What's new?");
/// assert_eq!(found[1].lines, (5, 8));
/// assert_eq!(&content[found[1].section.clone()], "## What's `new`?\n\nText.\n\n");
/// ```
#[must_use]
pub fn headings(content: &str) -> Vec<Heading> {
    let prefix = if content.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len_utf8()
    } else {
        0
    };
    let body_start = prefix + body_start(&content[prefix..]);
    let lines = LineIndex::new(content);
    let mut slugs = Slugs::default();
    let mut found: Vec<Heading> = Vec::new();
    // The headings whose section is still open, one list per container
    // around the current position, the file itself first.
    let mut open: Vec<Vec<usize>> = vec![Vec::new()];
    // The text of the heading being read, and how many images deep it is.
    let mut text: Option<String> = None;
    let mut images = 0_usize;

    let parser = Parser::new_ext(&content[body_start..], markdown_options());
    for (event, range) in parser.into_offset_iter() {
        let range = range.start + body_start..range.end + body_start;
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::Item) => open.push(Vec::new()),
            Event::End(TagEnd::BlockQuote(_) | TagEnd::Item) => {
                for index in open.pop().unwrap_or_default() {
                    found[index].section.end = range.end;
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level = level as u8;
                let line_start = lines.start_of_line_at(range.start).max(prefix);
                if let Some(open) = open.last_mut() {
                    // A deeper heading is always above a shallower one here,
                    // so the sections this heading ends are the last ones.
                    while let Some(&index) = open.last() {
                        if found[index].level < level {
                            break;
                        }
                        found[index].section.end = line_start;
                        open.pop();
                    }
                    open.push(found.len());
                }
                // An indented heading's section takes in its indentation; a
                // quoted one's starts after the marker.
                let start = if content[line_start..range.start].trim().is_empty() {
                    line_start
                } else {
                    range.start
                };
                found.push(Heading {
                    level,
                    text: String::new(),
                    slug: String::new(),
                    section: start..content.len(),
                    lines: (0, 0),
                });
                text = Some(String::new());
            }
            Event::End(TagEnd::Heading(_)) => {
                if let (Some(text), Some(heading)) = (text.take(), found.last_mut()) {
                    heading.slug = slugs.unique(slug(&text));
                    heading.text = text;
                }
            }
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images = images.saturating_sub(1),
            Event::Text(part) | Event::Code(part) if images == 0 => {
                if let Some(text) = &mut text {
                    text.push_str(&part);
                }
            }
            _ => {}
        }
    }

    for heading in &mut found {
        let last = heading.section.end.saturating_sub(1);
        heading.lines = (
            lines.line_at(heading.section.start),
            lines.line_at(last.max(heading.section.start)),
        );
    }
    found
}

/// The characters a slug keeps, as the inside of a character class: letters,
/// marks, decimal digits, connector punctuation and `-`. A space is kept
/// too, written as `-`.
const KEPT: &str = r"\p{Alphabetic}\p{M}\p{Nd}\p{Pc}\-";

/// GitHub's slug of a heading's `text`, before a repeated one is numbered:
/// lowercase, with everything but the [`KEPT`] characters and spaces dropped,
/// and each space written as `-`.
pub(crate) fn slug(text: &str) -> String {
    static DROPPED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("[^{KEPT} ]")).expect("the pattern is valid"));
    let lower: String = text.chars().flat_map(char::to_lowercase).collect();
    DROPPED.replace_all(&lower, "").replace(' ', "-")
}

/// The longest start of `text` made only of characters a heading's slug can
/// hold (letters, marks, decimal digits, connector punctuation and `-`), so
/// that a slug written in running text ends where the prose goes on. Empty
/// when `text` starts with any other character.
///
/// A capital letter counts, though no slug holds one, so the text taken is
/// the one its author meant.
///
/// # Examples
///
/// ```
/// use rdm_kernel::heading::slug_prefix;
///
/// assert_eq!(slug_prefix("refuse-a-stale-review, because"), "refuse-a-stale-review");
/// assert_eq!(slug_prefix("L5"), "L5");
/// assert_eq!(slug_prefix("(x)"), "");
/// ```
#[must_use]
pub fn slug_prefix(text: &str) -> &str {
    static LEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("^[{KEPT}]*")).expect("the pattern is valid"));
    LEADING.find(text).map_or("", |found| found.as_str())
}

/// Whether `path` names a markdown file: its extension is `md` or
/// `markdown`, in any case.
///
/// # Examples
///
/// ```
/// use rdm_kernel::heading::is_markdown_path;
///
/// assert!(is_markdown_path("docs/landing.md"));
/// assert!(!is_markdown_path("src/lib.rs"));
/// ```
#[must_use]
pub fn is_markdown_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        })
}

/// The byte `content`'s markdown starts at, after any leading frontmatter.
fn body_start(content: &str) -> usize {
    // A longer run of dashes opens no frontmatter: it is a thematic break.
    let opens = content
        .trim_start()
        .lines()
        .next()
        .is_some_and(|line| line.trim_end() == "---");
    match split_frontmatter(content) {
        Ok((_, body)) if opens => content.len() - body.len(),
        _ => 0,
    }
}

/// The slugs given out so far in one file, numbering a repeated one.
#[derive(Default)]
struct Slugs {
    taken: HashSet<String>,
    /// The last suffix given to each repeated slug.
    last: HashMap<String, usize>,
}

impl Slugs {
    /// `slug` itself the first time, then with the next suffix no heading
    /// has yet.
    fn unique(&mut self, slug: String) -> String {
        let mut candidate = slug.clone();
        while self.taken.contains(&candidate) {
            let last = self.last.entry(slug.clone()).or_default();
            *last += 1;
            candidate = format!("{slug}-{last}");
        }
        self.taken.insert(candidate.clone());
        candidate
    }
}

/// Where each line of a file starts.
struct LineIndex(Vec<usize>);

impl LineIndex {
    fn new(content: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(content.match_indices('\n').map(|(at, _)| at + 1));
        LineIndex(starts)
    }

    /// The 1-based line the byte at `offset` is on.
    fn line_at(&self, offset: usize) -> u32 {
        let line = self.0.partition_point(|&start| start <= offset);
        u32::try_from(line).unwrap_or(u32::MAX)
    }

    /// The byte the line of the byte at `offset` starts at.
    fn start_of_line_at(&self, offset: usize) -> usize {
        self.0[self.0.partition_point(|&start| start <= offset) - 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slugs(content: &str) -> Vec<String> {
        headings(content).into_iter().map(|h| h.slug).collect()
    }

    /// Each heading's slug and the lines of its section.
    fn sections(content: &str) -> Vec<(String, (u32, u32))> {
        headings(content)
            .into_iter()
            .map(|h| (h.slug, h.lines))
            .collect()
    }

    fn section(slug: &str, lines: (u32, u32)) -> (String, (u32, u32)) {
        (slug.to_string(), lines)
    }

    #[test]
    fn a_slug_is_the_one_github_gives() {
        for (heading, slug) in [
            (
                "What's new in `rdm link check`?",
                "whats-new-in-rdm-link-check",
            ),
            (
                "Docs & notes: the 2nd pass (v1.2)",
                "docs--notes-the-2nd-pass-v12",
            ),
            ("`foo_bar()` -- a/b", "foo_bar----ab"),
            ("🎉 Launch", "-launch"),
            ("Café ½ Über", "café--über"),
            ("L5", "l5"),
        ] {
            assert_eq!(slugs(&format!("## {heading}\n")), [slug], "{heading}");
        }
    }

    #[test]
    fn a_repeated_heading_takes_the_next_free_suffix() {
        assert_eq!(slugs("# X\n\n## X\n\n# X\n"), ["x", "x-1", "x-2"]);
        assert_eq!(slugs("# Foo 1\n# Foo\n# Foo\n"), ["foo-1", "foo", "foo-2"]);
        assert_eq!(
            slugs("# Foo\n# Foo\n# Foo 1\n"),
            ["foo", "foo-1", "foo-1-1"]
        );
    }

    #[test]
    fn a_heading_is_named_by_its_rendered_text() {
        let found =
            headings("Title *one*\n===\n\nTwo\n---\n\n# A [link](x.md) ![alt](i.png) <b>z</b>\n");
        let seen: Vec<_> = found
            .iter()
            .map(|h| (h.level, h.text.as_str(), h.slug.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (1, "Title one", "title-one"),
                (2, "Two", "two"),
                (1, "A link  z", "a-link--z"),
            ]
        );
    }

    #[test]
    fn a_hash_line_in_a_code_block_is_not_a_heading() {
        assert_eq!(
            slugs("# Real\n\n```sh\n# fenced\n```\n\n~~~\n# tilde\n~~~\n\n    # indented\n"),
            ["real"]
        );
    }

    #[test]
    fn leading_frontmatter_holds_no_heading_and_a_later_block_does() {
        assert_eq!(
            sections("---\ntitle: x\n---\n\n# One\n\ntext\n"),
            [section("one", (5, 7))]
        );
        assert_eq!(
            slugs("# One\n\n---\ntitle: x\n---\n\n# Two\n"),
            ["one", "title-x", "two"]
        );
        assert_eq!(slugs("-----\n\n# One\n\n---\n"), ["one"]);
    }

    #[test]
    fn a_leading_byte_order_mark_hides_no_heading() {
        let content = "\u{feff}# Title\n\n## B\n";
        assert_eq!(
            sections(content),
            [section("title", (1, 3)), section("b", (3, 3))]
        );
        let found = headings(content);
        assert_eq!(&content[found[0].section.clone()], "# Title\n\n## B\n");
        assert_eq!(&content[found[1].section.clone()], "## B\n");

        let indented = "\u{feff}  # Title\ntext\n";
        let found = headings(indented);
        assert_eq!(&indented[found[0].section.clone()], "  # Title\ntext\n");
    }

    #[test]
    fn frontmatter_after_a_byte_order_mark_holds_no_heading() {
        let content = "\u{feff}---\ntitle: x\n---\n\n# A\n\ntext\n\n# B\n";
        assert_eq!(
            sections(content),
            [section("a", (5, 8)), section("b", (9, 9))]
        );
        let found = headings(content);
        assert_eq!(&content[found[0].section.clone()], "# A\n\ntext\n\n");
        assert_eq!(&content[found[1].section.clone()], "# B\n");
    }

    #[test]
    fn a_section_ends_at_the_next_heading_of_its_level_or_a_higher_one() {
        let content = "\
# A

## B

b

### C

## D

# E

end";
        assert_eq!(
            sections(content),
            [
                section("a", (1, 10)),
                section("b", (3, 8)),
                section("c", (7, 8)),
                section("d", (9, 10)),
                section("e", (11, 13)),
            ]
        );
        let found = headings(content);
        assert_eq!(&content[found[1].section.clone()], "## B\n\nb\n\n### C\n\n");
        assert_eq!(&content[found[4].section.clone()], "# E\n\nend");
    }

    #[test]
    fn a_heading_in_a_container_ends_no_section_outside_it() {
        assert_eq!(
            sections("## A\n\n> # Quoted\n> q\n\nafter\n\n- # Item\n\nmore\n\n  ## B\n"),
            [
                section("a", (1, 11)),
                section("quoted", (3, 4)),
                section("item", (8, 9)),
                section("b", (12, 12)),
            ]
        );
    }

    #[test]
    fn a_slug_in_running_text_ends_at_the_first_character_no_slug_holds() {
        for (text, prefix) in [
            ("stale-review. Then", "stale-review"),
            ("a,b", "a"),
            ("a:b", "a"),
            ("a)", "a"),
            ("a — b", "a"),
            ("a—b", "a"),
            ("a b", "a"),
            ("café--über_1/x", "café--über_1"),
            ("Some-Heading", "Some-Heading"),
            ("whole", "whole"),
            ("", ""),
            ("—a", ""),
            ("`a`", ""),
        ] {
            assert_eq!(slug_prefix(text), prefix, "{text}");
        }
    }

    #[test]
    fn a_path_is_markdown_by_its_extension() {
        for path in ["README.md", "docs/a.MD", "a.b.Markdown"] {
            assert!(is_markdown_path(path), "{path}");
        }
        for path in ["a.rs", "md", "a.md.txt", "a.mdx", "docs.md/file"] {
            assert!(!is_markdown_path(path), "{path}");
        }
    }
}
