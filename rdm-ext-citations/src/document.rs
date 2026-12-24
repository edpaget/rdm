//! [`Document`]: the sections of a markdown file.

use std::collections::HashMap;

use rdm_kernel::heading::{Heading, headings};

use crate::outline::{LineRange, innermost};

/// How many characters of a heading's text are kept: every citation of it
/// repeats them.
const TITLE_LENGTH: usize = 200;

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
}
