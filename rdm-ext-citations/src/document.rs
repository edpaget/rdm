//! [`Document`]: the sections of a markdown file.

use std::collections::HashMap;

use rdm_kernel::heading::{Heading, headings};

use crate::outline::{LineRange, innermost};

/// How many characters of a heading's text are kept: every citation of it
/// repeats them.
const TITLE_LENGTH: usize = 200;

/// What a heading takes in memory beside its text and its slugs, in bytes: it,
/// its place among the others, its own text's, and a place of a tour.
const HEADING: usize = 400;

/// The most a number after a repeated slug adds to it.
const NUMBERED: usize = "-1048576".len();

/// The lines of a section that are in none of its subsections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnText {
    /// The first and the last of them. A subsection in a block quote or a
    /// list item may be between two of them.
    pub lines: LineRange,
    /// How many bytes they have together.
    pub bytes: usize,
}

/// A markdown file's sections.
///
/// A section is named by its place among the file's: 0 is the text above the
/// first heading, and `n` is the section of the `n`th heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    headings: Vec<Heading>,
    by_slug: HashMap<String, usize>,
    /// The heading directly around each heading.
    around: Vec<Option<usize>>,
    own: Vec<Option<OwnText>>,
    line_count: u32,
}

impl Document {
    /// The sections of the markdown file `text`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_citations::document::Document;
    ///
    /// let document = Document::new("# Landing\n\nWhat it does.\n\n## Refuse\n\nWhy.\n");
    /// let refuse = document.find("refuse").unwrap();
    /// assert_eq!(document.heading(refuse).unwrap().text, "Refuse");
    /// assert_eq!(document.sections_by_line(), [1, 1, 1, 1, 2, 2, 2]);
    /// assert_eq!(document.own_text(1).unwrap().lines.end, 4);
    /// assert_eq!(document.own_text(0), None);
    /// ```
    #[must_use]
    pub fn new(text: &str) -> Document {
        let mut headings = headings(text);
        for heading in &mut headings {
            if let Some((end, _)) = heading.text.char_indices().nth(TITLE_LENGTH) {
                heading.text.truncate(end);
                heading.text.push('…');
                // A heading may be a megabyte long.
                heading.text.shrink_to_fit();
            }
        }
        let mut open: Vec<usize> = Vec::new();
        let around = headings
            .iter()
            .enumerate()
            .map(|(at, heading)| {
                while open
                    .last()
                    .is_some_and(|&last| headings[last].section.end <= heading.section.start)
                {
                    open.pop();
                }
                let around = open.last().copied();
                open.push(at);
                around
            })
            .collect();
        let by_slug = headings
            .iter()
            .enumerate()
            // No citation can name a heading without a slug.
            .filter(|(_, heading)| !heading.slug.is_empty())
            .map(|(at, heading)| (heading.slug.clone(), at + 1))
            .collect();
        let mut document = Document {
            own: vec![None; headings.len() + 1],
            headings,
            by_slug,
            around,
            line_count: u32::try_from(text.lines().count()).unwrap_or(u32::MAX),
        };
        let sections = document.sections_by_line();
        for ((number, section), line) in (1..).zip(sections).zip(text.split_inclusive('\n')) {
            let own = document.own[section].get_or_insert(OwnText {
                lines: LineRange {
                    start: number,
                    end: number,
                },
                bytes: 0,
            });
            own.lines.end = number;
            own.bytes += line.len();
        }
        document
    }

    /// What its sections take in memory, in bytes, about: they are held as
    /// long as whatever looks them up.
    #[must_use]
    pub fn size(&self) -> usize {
        let headings = self.headings.iter();
        headings
            // The slug is held twice, to find the heading by it too.
            .map(|heading| HEADING + heading.text.len() + 2 * heading.slug.len())
            .sum()
    }

    /// The most the [`size`](Self::size) of the document `content` can be,
    /// without parsing it, for one of at most a mebibyte. It counts every line
    /// that can end a heading: those with a `#`, and those that end in `=` or
    /// `-` as an underline does. So it is more where such a line is none, as in
    /// a block of code.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_citations::document::Document;
    ///
    /// let text = "# Landing\n\nRefuse\n---\n\nWhy it does.\n";
    /// let most = Document::size_at_most(text.as_bytes());
    /// assert!(Document::new(text).size() <= most);
    /// assert_eq!(Document::size_at_most(b"No heading.\n"), 0);
    /// ```
    #[must_use]
    pub fn size_at_most(content: &[u8]) -> usize {
        // The text of a heading and its two slugs, of `bytes` in the file. A
        // byte that is not UTF-8 becomes three in the text and none in a slug,
        // and no letter grows by more than half in lower case.
        let heading = |bytes: usize| {
            let title = 4 * TITLE_LENGTH + '…'.len_utf8();
            HEADING + 2 * NUMBERED + title.min(3 * bytes) + 3 * bytes
        };
        // Every line ending there is: `\n`, `\r\n` and `\r`.
        let lines = content.split(|byte| *byte == b'\n').flat_map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            line.split(|byte| *byte == b'\r')
        });
        let mut size = 0;
        // The bytes above the line that an underline there would make a
        // heading of.
        let mut paragraph = 0;
        for line in lines {
            if line.iter().all(|byte| matches!(byte, b' ' | b'\t')) {
                paragraph = 0;
                continue;
            }
            paragraph += line.len();
            if matches!(line.trim_ascii_end().last(), Some(b'=' | b'-')) {
                size += heading(paragraph);
                paragraph = 0;
            } else if line.contains(&b'#') {
                size += heading(line.len());
            }
        }
        size
    }

    /// The headings, in file order: the first is section 1's.
    #[must_use]
    pub fn headings(&self) -> &[Heading] {
        &self.headings
    }

    /// The heading of `section`; `None` for the text above the first.
    #[must_use]
    pub fn heading(&self, section: usize) -> Option<&Heading> {
        self.headings.get(section.checked_sub(1)?)
    }

    /// The section whose heading a link names `slug`.
    #[must_use]
    pub fn find(&self, slug: &str) -> Option<usize> {
        self.by_slug.get(slug).copied()
    }

    /// The headings directly beneath each section's. The text above the first
    /// heading has none.
    #[must_use]
    pub fn subsections(&self) -> Vec<Vec<usize>> {
        let mut beneath = vec![Vec::new(); self.headings.len() + 1];
        for (at, around) in self.around.iter().enumerate() {
            if let Some(around) = around {
                beneath[around + 1].push(at + 1);
            }
        }
        beneath
    }

    /// The lines of `section` in none of its subsections; `None` when there
    /// are none, which only the text above the first heading can have.
    #[must_use]
    pub fn own_text(&self, section: usize) -> Option<OwnText> {
        self.own.get(section).copied().flatten()
    }

    /// The innermost section of each line, in order.
    #[must_use]
    pub fn sections_by_line(&self) -> Vec<usize> {
        let ranges: Vec<_> = self
            .headings
            .iter()
            .zip(&self.around)
            .map(|(heading, around)| {
                let (start, end) = heading.lines;
                (LineRange { start, end }, *around)
            })
            .collect();
        innermost(&ranges, self.line_count)
            .into_iter()
            .map(|heading| heading.map_or(0, |heading| heading + 1))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_in_its_innermost_section_and_no_other() {
        let text = "intro\n# A\n\n## B\nb\n> ## Quoted\n> q\n\nafter\n## C\n# D\n";
        let document = Document::new(text);
        let titles: Vec<&str> = document
            .headings()
            .iter()
            .map(|h| h.text.as_str())
            .collect();
        assert_eq!(titles, ["A", "B", "Quoted", "C", "D"]);
        assert_eq!(
            document.sections_by_line(),
            [0, 1, 1, 2, 2, 3, 3, 2, 2, 4, 5]
        );
        let beneath = document.subsections();
        assert_eq!(beneath[0], [0; 0]);
        assert_eq!((&beneath[1], &beneath[2]), (&vec![2, 4], &vec![3]));
        let own = document.own_text(2).unwrap();
        assert_eq!((own.lines.start, own.lines.end), (4, 9));
        assert_eq!(own.bytes, "## B\nb\n\nafter\n".len());
        assert_eq!(document.own_text(0).unwrap().bytes, "intro\n".len());
        assert_eq!(document.own_text(6), None);
    }

    #[test]
    fn a_heading_without_a_slug_is_a_section_that_cannot_be_named() {
        let document = Document::new("# !!!\nx\n# Same\n# Same\n");
        assert_eq!(document.find(""), None);
        assert_eq!(document.find("same-1"), Some(3));
        assert_eq!(document.sections_by_line(), [1, 1, 2, 3]);
        assert_eq!(Document::new("").sections_by_line(), [0; 0]);
    }

    /// What a tour leaves a document out by, before it parses it.
    #[test]
    fn no_document_is_larger_than_its_bytes_say() {
        let most = |content: &[u8]| {
            let document = Document::new(&String::from_utf8_lossy(content));
            let (size, most) = (document.size(), Document::size_at_most(content));
            let shown = String::from_utf8_lossy(&content[..content.len().min(60)]);
            assert!(size <= most, "{size} > {most}: {shown:?}");
            document.headings().len()
        };
        for (heading, count) in [
            ("# a", 1),
            ("#", 1),
            ("###### a # b ##", 1),
            ("a\n=", 1),
            ("a\n-", 1),
            ("a\nb\nc\n---  ", 1),
            ("a-\nb=\nc\n===\t", 1),
            ("a # b\n---", 1),
            ("> # a", 1),
            ("> a\n> ---", 1),
            ("- # a", 1),
            ("- a\n  ---", 1),
            ("1. > a\n   > =", 1),
            ("# \u{130}\u{23a}\u{23a}\u{23a}", 1),
            ("# a\n# a\n# a\n# a", 4),
            ("a\n\n---", 0),
            ("```\n# a\n```", 0),
        ] {
            // Each once and many times, with every line ending there is.
            for (times, end) in [1, 300].into_iter().zip(["\n", "\r\n", "\r"].repeat(2)) {
                let text = format!("{}\n\n", heading).repeat(times).replace('\n', end);
                assert_eq!(most(text.as_bytes()), count * times, "{text:?}");
                most(text.trim_end().as_bytes());
            }
        }
        for long in [100, 199, 200, 201, 5_000] {
            for letter in ["a", "\u{10400}", "\u{130}", "a-"] {
                let title = letter.repeat(long);
                most(format!("# {title}\n").as_bytes());
                most(format!("{title}\n===\n{title}\n---").as_bytes());
            }
            most(&[&b"# "[..], &b"\xe9".repeat(long), b"\n"].concat());
        }
    }
}
