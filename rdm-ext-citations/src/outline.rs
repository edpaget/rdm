//! [`Outline`]: a file's items and comments, and which item each comment
//! covers, in any language.
//!
//! # What a comment covers
//!
//! docs/specs/plan-data/citations.md#what-a-comment-covers is decided by the
//! first of these that applies:
//!
//! 1. A comment that documents what is around it (Rust's `//!`) covers the
//!    innermost item around it, else the file.
//! 2. An item takes the comments and attributes directly above it, whatever
//!    their order: upwards while each stands alone on its line, or is followed
//!    on it only by the next one, with no blank line between. A comment just
//!    before the item on the item's own line counts too. A comment taken
//!    this way covers that item.
//! 3. A comment after code on its line covers the innermost item holding the
//!    first code of that line.
//! 4. Any other covers the innermost item around it, else the file.

use std::cmp::Reverse;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::language::{Comment, Parsed, RawItem};
use crate::lines::Lines;

/// How many of an item's ancestors its name is qualified by, the nearest
/// ones. Source text is not trusted, and without a bound the names of a file
/// that only nests would grow with the square of its size.
const QUALIFIED_BY: usize = 32;

/// About how many bytes of a qualified name are its ancestors' at most.
/// Without this bound the names of many small items inside a few with long
/// names would come to hundreds of times the size of the file.
const QUALIFIED_LENGTH: usize = 1000;

/// The first and last line of something, 1-based and inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    /// The first line.
    pub start: u32,
    /// The last line.
    pub end: u32,
}

/// One item of an [`Outline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its name, qualified by those of the items around it.
    pub name: String,
    /// What it is, such as `function`.
    pub kind: String,
    /// Its lines, from the first comment or attribute attached to it.
    pub lines: LineRange,
    /// The line its own text begins on, after what is attached to it.
    pub code: u32,
    /// The item directly around it, as an index into [`Outline::items`].
    pub parent: Option<usize>,
}

/// What a comment covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Covered {
    /// The whole file.
    File,
    /// An item, as an index into [`Outline::items`].
    Item(usize),
}

/// A comment with what it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedComment {
    /// The comment.
    pub comment: Comment,
    /// What it covers.
    pub covers: Covered,
}

/// A file's items and comments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    items: Vec<Item>,
    comments: Vec<PlacedComment>,
    first_error: Option<u32>,
    line_count: u32,
}

impl Outline {
    /// The outline of the file `text`, parsed as `parsed` by a language that
    /// writes `separator` between the parts of a qualified name.
    ///
    /// # Panics
    ///
    /// When a range of `parsed` is not one of `text`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_citations::language::Languages;
    /// use rdm_ext_citations::outline::Outline;
    ///
    /// let text = "struct Landing;\n\nimpl Landing {\n    fn refuse() {}\n}\n";
    /// let languages = Languages::shipped();
    /// let rust = languages.for_path("src/land.rs").unwrap();
    /// let outline = Outline::new(text, rust.parse(text).unwrap(), rust.separator());
    /// let item = &outline.items()[outline.owners()[3].unwrap()];
    /// assert_eq!((item.kind.as_str(), item.name.as_str()), ("function", "Landing::refuse"));
    /// ```
    #[must_use]
    pub fn new(text: &str, parsed: Parsed, separator: &str) -> Outline {
        let Parsed {
            comments,
            mut items,
            attached,
            first_error,
        } = parsed;
        items.sort_by_key(|item| (item.range.start, Reverse(item.range.end)));
        let lines = Lines::new(text);
        let parents = parents(&items);
        let pieces = pieces(&comments, &attached);
        let page = Page {
            text: text.as_bytes(),
            first_code: first_code(text, &lines, &pieces),
            lines,
            pieces,
        };

        let mut above: Vec<Option<usize>> = vec![None; comments.len()];
        let mut starts = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let within = parents[index].map_or(0, |parent| items[parent].range.start);
            let start = page.attached_from(item.range.start, within);
            // A comment inside an attribute goes with it.
            let first = comments.partition_point(|comment| comment.range.start < start);
            for (at, comment) in comments.iter().enumerate().skip(first) {
                if comment.range.start >= item.range.start {
                    break;
                }
                if !comment.inner {
                    above[at].get_or_insert(index);
                }
            }
            starts.push(start);
        }

        let mut around_code = Around::new(&items);
        let mut around_comment = Around::new(&items);
        let comments = comments
            .into_iter()
            .zip(above)
            .map(|(comment, above)| {
                let start = comment.range.start;
                let covers = above.or_else(|| match page.first_code[page.line_index(start)] {
                    Some(code) if code < start && !comment.inner => around_code.innermost(code),
                    _ => around_comment.innermost(start),
                });
                PlacedComment {
                    covers: covers.map_or(Covered::File, Covered::Item),
                    comment,
                }
            })
            .collect();

        let items = items
            .iter()
            .enumerate()
            .map(|(index, item)| Item {
                name: qualified(&items, &parents, index, separator),
                kind: item.kind.clone(),
                lines: LineRange {
                    start: page.lines.number(starts[index]),
                    end: page
                        .lines
                        .number(item.range.end.saturating_sub(1).max(item.range.start)),
                },
                code: page.lines.number(item.range.start),
                parent: parents[index],
            })
            .collect();
        Outline {
            items,
            comments,
            first_error,
            line_count: u32::try_from(text.lines().count()).unwrap_or(u32::MAX),
        }
    }

    /// The items, in file order, each after the one around it.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The comments, in file order.
    #[must_use]
    pub fn comments(&self) -> &[PlacedComment] {
        &self.comments
    }

    /// The first line the parser could not read, when there is one.
    #[must_use]
    pub fn first_error(&self) -> Option<u32> {
        self.first_error
    }

    /// How many lines the file has.
    #[must_use]
    pub fn line_count(&self) -> u32 {
        self.line_count
    }

    /// For each line of the file, in order, the innermost item holding it, as
    /// an index into [`items`](Self::items): the first of them when several
    /// share the line, and `None` between items.
    #[must_use]
    pub fn owners(&self) -> Vec<Option<usize>> {
        let ranges: Vec<_> = self
            .items
            .iter()
            .map(|item| (item.lines, item.parent))
            .collect();
        innermost(&ranges, self.line_count)
    }
}

/// For each of the lines 1 to `lines`, the innermost of `ranges` holding it,
/// the first of them when several share the line. Each range comes with the
/// one directly around it, which is before it and holds all its lines.
pub(crate) fn innermost(ranges: &[(LineRange, Option<usize>)], lines: u32) -> Vec<Option<usize>> {
    let mut next = 0;
    // The ranges around the line, the outermost first.
    let mut open: Vec<usize> = Vec::new();
    (1..=lines)
        .map(|line| {
            while open.last().is_some_and(|&last| ranges[last].0.end < line) {
                open.pop();
            }
            while let Some((range, around)) = ranges.get(next)
                && range.start <= line
            {
                if range.end >= line {
                    // It starts on the line a range beside it ends on: that
                    // one has the line, and this one the next.
                    if *around != open.last().copied() {
                        break;
                    }
                    open.push(next);
                }
                next += 1;
            }
            open.last().copied()
        })
        .collect()
}

/// The item directly around each of `items`, which are sorted.
fn parents(items: &[RawItem]) -> Vec<Option<usize>> {
    let mut around = Around::new(items);
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            around.innermost(item.range.start);
            let open = around.open.iter().rposition(|&open| open == index);
            open.and_then(|at| at.checked_sub(1))
                .map(|at| around.open[at])
        })
        .collect()
}

/// The items around a place, for places asked about in file order.
struct Around<'a> {
    items: &'a [RawItem],
    next: usize,
    open: Vec<usize>,
}

impl<'a> Around<'a> {
    fn new(items: &'a [RawItem]) -> Around<'a> {
        Around {
            items,
            next: 0,
            open: Vec::new(),
        }
    }

    /// The innermost item holding the byte at `offset`, which is no earlier
    /// than the last one asked about.
    fn innermost(&mut self, offset: usize) -> Option<usize> {
        while let Some(item) = self.items.get(self.next)
            && item.range.start <= offset
        {
            self.close(item.range.start);
            self.open.push(self.next);
            self.next += 1;
        }
        self.close(offset);
        self.open.last().copied()
    }

    /// Leaves the items that end at or before `offset`.
    fn close(&mut self, offset: usize) {
        while let Some(&last) = self.open.last()
            && self.items[last].range.end <= offset
        {
            self.open.pop();
        }
    }
}

/// The name of item `index`, after those of the items around it.
fn qualified(
    items: &[RawItem],
    parents: &[Option<usize>],
    index: usize,
    separator: &str,
) -> String {
    let mut names = vec![items[index].name.as_str()];
    let mut room = QUALIFIED_LENGTH;
    names.extend(
        std::iter::successors(parents[index], |&at| parents[at])
            .take(QUALIFIED_BY)
            .map(|at| items[at].name.as_str())
            .take_while(|name| {
                let within = room > 0;
                room = room.saturating_sub(name.len());
                within
            }),
    );
    names.reverse();
    names.join(separator)
}

/// What can be attached to an item below it: the comments that do not
/// document what is around them, and `attached`, none inside another.
fn pieces(comments: &[Comment], attached: &[Range<usize>]) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = comments
        .iter()
        .map(|comment| Piece {
            range: comment.range.clone(),
            attaches: !comment.inner,
        })
        .chain(attached.iter().map(|range| Piece {
            range: range.clone(),
            attaches: true,
        }))
        .collect();
    pieces.sort_by_key(|piece| (piece.range.start, Reverse(piece.range.end)));
    let mut end = 0;
    pieces.retain(|piece| {
        let outside = piece.range.start >= end;
        end = end.max(piece.range.end);
        outside
    });
    pieces
}

/// A comment or an attribute: anything on a line that is not code.
struct Piece {
    range: Range<usize>,
    /// Whether it can belong to an item below it.
    attaches: bool,
}

/// The first byte of code of each line: neither white space nor in a piece.
fn first_code(text: &str, lines: &Lines, pieces: &[Piece]) -> Vec<Option<usize>> {
    let bytes = text.as_bytes();
    let starts = lines.starts();
    let mut piece = pieces.iter().peekable();
    let mut found = Vec::with_capacity(starts.len());
    for (line, &start) in starts.iter().enumerate() {
        let end = starts.get(line + 1).copied().unwrap_or(bytes.len());
        let mut at = start;
        let mut code = None;
        while at < end {
            while piece.peek().is_some_and(|piece| piece.range.end <= at) {
                piece.next();
            }
            match piece.peek() {
                Some(piece) if piece.range.start <= at => at = piece.range.end,
                _ if bytes[at].is_ascii_whitespace() => at += 1,
                _ => {
                    code = Some(at);
                    break;
                }
            }
        }
        found.push(code);
    }
    found
}

/// A file as the comments and attributes on it lie.
struct Page<'a> {
    text: &'a [u8],
    lines: Lines,
    pieces: Vec<Piece>,
    first_code: Vec<Option<usize>>,
}

impl Page<'_> {
    /// The 0-based line of the byte at `offset`.
    fn line_index(&self, offset: usize) -> usize {
        self.lines
            .starts()
            .partition_point(|&start| start <= offset)
            - 1
    }

    /// Where the comments and attributes attached to the item at `item`
    /// begin, not before `within`; `item` itself when there are none.
    fn attached_from(&self, item: usize, within: usize) -> usize {
        let mut start = item;
        let mut above = self.pieces.partition_point(|piece| piece.range.end <= item);
        while let Some(piece) = above.checked_sub(1).map(|at| &self.pieces[at]) {
            let Some(breaks) = self.breaks_between(piece.range.end, start) else {
                break;
            };
            let trails = breaks
                && self.first_code[self.line_index(piece.range.start)]
                    .is_some_and(|code| code < piece.range.start);
            if !piece.attaches || piece.range.start < within || trails {
                break;
            }
            start = piece.range.start;
            above -= 1;
        }
        start
    }

    /// Whether a line break is between a piece that ends at `end` and what
    /// starts at `start`; `None` when code or a blank line is, so that the two
    /// are apart.
    ///
    /// Read backwards from `start`, only as far as the answer takes: the
    /// nearest piece above an item can be the whole file away, and every item
    /// below it asks.
    fn breaks_between(&self, end: usize, start: usize) -> Option<bool> {
        let mut breaks = false;
        for byte in self.text[end..start].iter().rev() {
            if !byte.is_ascii_whitespace() || (breaks && *byte == b'\n') {
                return None;
            }
            breaks |= *byte == b'\n';
        }
        Some(breaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::CommentLine;

    /// A file of a made-up language: `#` opens a comment to the end of the
    /// line and `#!` one about what is around it, `@name` alone or before
    /// other text is an attribute, and `items` are its items' whole texts.
    fn outline(text: &str, items: &[&str]) -> Outline {
        let lines = Lines::new(text);
        let mut comments = Vec::new();
        let mut attached = Vec::new();
        for &start in lines.starts() {
            let line = text[start..].lines().next().unwrap_or_default();
            let code = line.find('#').unwrap_or(line.len());
            if code < line.len() {
                let range = start + code..start + line.len();
                comments.push(Comment {
                    marker: "#".to_string(),
                    inner: line[code..].starts_with("#!"),
                    lines: vec![CommentLine {
                        number: lines.number(range.start),
                        text: line[code..].trim_matches(['#', '!', ' ']).to_string(),
                    }],
                    range,
                });
            }
            for word in line[..code].split(' ').filter(|word| word.starts_with('@')) {
                let at = start + line.find(word).unwrap();
                attached.push(at..at + word.len());
            }
        }
        let items = items
            .iter()
            .map(|item| {
                let start = text.find(item).unwrap();
                RawItem {
                    range: start..start + item.len(),
                    kind: "item".to_string(),
                    name: item.split([' ', '{']).next().unwrap().to_string(),
                }
            })
            .collect();
        let parsed = Parsed {
            comments,
            items,
            attached,
            first_error: Some(7),
        };
        Outline::new(text, parsed, ".")
    }

    /// Each comment's text with the name of what it covers.
    fn covered(outline: &Outline) -> Vec<(&str, &str)> {
        outline
            .comments()
            .iter()
            .map(|placed| {
                let covers = match placed.covers {
                    Covered::File => "the file",
                    Covered::Item(index) => outline.items()[index].name.as_str(),
                };
                (placed.comment.lines[0].text.as_str(), covers)
            })
            .collect()
    }

    fn lines(outline: &Outline) -> Vec<(&str, u32, u32)> {
        outline
            .items()
            .iter()
            .map(|item| (item.name.as_str(), item.lines.start, item.lines.end))
            .collect()
    }

    #[test]
    fn an_inner_comment_covers_what_is_around_it() {
        let outline = outline(
            "#! top\na{\n  #! in\n  b{ }\n}\n",
            &["a{\n  #! in\n  b{ }\n}", "b{ }"],
        );
        assert_eq!(covered(&outline), [("top", "the file"), ("in", "a")]);
        assert_eq!(lines(&outline), [("a", 2, 5), ("a.b", 4, 4)]);
    }

    #[test]
    fn an_item_takes_comments_and_attributes_above_it_in_any_order() {
        for text in [
            "# c\n@x\na{ }\n",
            "@x\n# c\na{ }\n",
            "@x # c\na{ }\n",
            "# c\n@x a{ }\n",
        ] {
            let outline = outline(text, &["a{ }"]);
            assert_eq!(covered(&outline), [("c", "a")], "{text}");
            assert_eq!(outline.items()[0].lines.start, 1, "{text}");
        }
    }

    #[test]
    fn the_code_of_an_item_begins_after_what_is_above_it() {
        let outline = outline(
            "# c\n@x\n# d\na{\n  b{ }\n}\n@y c{ }\n",
            &["a{\n  b{ }\n}", "b{ }", "c{ }"],
        );
        let begins: Vec<(u32, u32)> = outline
            .items()
            .iter()
            .map(|item| (item.lines.start, item.code))
            .collect();
        assert_eq!(begins, [(1, 4), (5, 5), (7, 7)]);
    }

    #[test]
    fn a_blank_line_ends_what_is_above_an_item() {
        for text in ["# c\n\na{ }\n", "# c\n\n@x\na{ }\n", "# c\n \t\r\na{ }\n"] {
            let outline = outline(text, &["a{ }"]);
            assert_eq!(covered(&outline), [("c", "the file")], "{text:?}");
        }
        let apart = outline("# c\n\n@x\na{ }\n", &["a{ }"]);
        assert_eq!(lines(&apart), [("a", 3, 4)]);
    }

    #[test]
    fn a_trailing_comment_goes_with_its_own_line() {
        let outline = outline(
            "a{ # first\n  b{ } # second\n  c{ }\n} # third\nd{ }\nx # fourth\n",
            &[
                "a{ # first\n  b{ } # second\n  c{ }\n}",
                "b{ }",
                "c{ }",
                "d{ }",
            ],
        );
        assert_eq!(
            covered(&outline),
            [
                ("first", "a"),
                ("second", "a.b"),
                ("third", "a"),
                ("fourth", "the file")
            ]
        );
        assert_eq!(
            lines(&outline),
            [("a", 1, 4), ("a.b", 2, 2), ("a.c", 3, 3), ("d", 5, 5)]
        );
    }

    #[test]
    fn any_other_comment_covers_what_is_around_it() {
        let outline = outline(
            "a{\n  # in\n  x\n  b{\n    x\n    # deep\n  }\n}\n# after\n",
            &[
                "a{\n  # in\n  x\n  b{\n    x\n    # deep\n  }\n}",
                "b{\n    x\n    # deep\n  }",
            ],
        );
        assert_eq!(
            covered(&outline),
            [("in", "a"), ("deep", "a.b"), ("after", "the file")]
        );
    }

    #[test]
    fn a_line_is_in_the_innermost_item_holding_it() {
        let outline = outline(
            "x\n# above\na{\n  x\n  # in\n  b{ } c{ }\n}\n",
            &["a{\n  x\n  # in\n  b{ } c{ }\n}", "b{ }", "c{ }"],
        );
        let name = |item: Option<usize>| item.map(|item| outline.items()[item].name.as_str());
        let found: Vec<Option<&str>> = outline.owners().into_iter().map(name).collect();
        assert_eq!(
            found,
            [
                None,
                Some("a"),
                Some("a"),
                Some("a"),
                Some("a.b"),
                Some("a.b"),
                Some("a"),
            ]
        );
        let parents: Vec<Option<usize>> = outline.items().iter().map(|item| item.parent).collect();
        assert_eq!(parents, [None, Some(0), Some(0)]);
        assert_eq!(outline.first_error(), Some(7));
    }

    #[test]
    fn a_line_several_items_share_is_the_first_ones() {
        let range = |start, end| LineRange { start, end };
        // `1` ends where `2` starts, and `2` holds `3`, which ends where `4`
        // starts and ends.
        let ranges = [
            (range(1, 9), None),
            (range(2, 4), Some(0)),
            (range(4, 7), Some(0)),
            (range(4, 6), Some(2)),
            (range(6, 6), Some(2)),
            (range(9, 10), None),
        ];
        assert_eq!(
            innermost(&ranges, 11),
            [0, 1, 1, 1, 3, 3, 2, 0, 0, 5]
                .map(Some)
                .into_iter()
                .chain([None])
                .collect::<Vec<_>>()
        );
        assert_eq!(innermost(&[], 2), [None, None]);
    }

    // Filling in each item's lines in turn would take longer here than a test
    // may run.
    #[test]
    fn the_lines_of_many_nested_items_are_found_in_one_pass() {
        let depth: u32 = 200_000;
        let ranges: Vec<(LineRange, Option<usize>)> = (0..depth)
            .map(|at| {
                let lines = LineRange {
                    start: at + 1,
                    end: 2 * depth - at,
                };
                (lines, usize::try_from(at).unwrap().checked_sub(1))
            })
            .collect();
        let owners = innermost(&ranges, 2 * depth);
        assert_eq!(owners.first(), owners.last());
        assert_eq!(owners[ranges.len()], Some(ranges.len() - 1));
    }

    // Reading back to the one comment from every item would take longer here
    // than a test may run.
    #[test]
    fn a_comment_far_above_many_items_covers_none_of_them() {
        let head = "# apart\nx\n";
        let count = 200_000;
        let text = head.to_string() + &"a{ }\n".repeat(count);
        let items = (0..count)
            .map(|at| head.len() + at * 5)
            .map(|start| RawItem {
                range: start..start + 4,
                kind: "item".to_string(),
                name: "a".to_string(),
            })
            .collect();
        let comment = Comment {
            range: 0..7,
            marker: "#".to_string(),
            inner: false,
            lines: vec![CommentLine {
                number: 1,
                text: "apart".to_string(),
            }],
        };
        let parsed = Parsed {
            comments: vec![comment],
            items,
            ..Parsed::default()
        };
        let outline = Outline::new(&text, parsed, ".");
        assert_eq!(covered(&outline), [("apart", "the file")]);
        let last = u32::try_from(count).unwrap() + 2;
        assert_eq!(lines(&outline)[count - 1], ("a", last, last));
    }

    #[test]
    fn a_deep_name_keeps_the_nearest_items_around_it() {
        let depth = QUALIFIED_BY * 4;
        let text = "a{".repeat(depth) + &"}".repeat(depth);
        let items = (0..depth)
            .map(|at| RawItem {
                range: at * 2..text.len() - at,
                kind: "item".to_string(),
                name: at.to_string(),
            })
            .collect();
        let parsed = Parsed {
            items,
            ..Parsed::default()
        };
        let outline = Outline::new(&text, parsed, ".");
        let last = &outline.items()[depth - 1];
        assert_eq!(last.name.split('.').count(), QUALIFIED_BY + 1);
        assert!(last.name.ends_with(&format!(".{}", depth - 1)));
    }

    #[test]
    fn long_names_around_an_item_are_not_all_part_of_its_name() {
        let long = "n".repeat(QUALIFIED_LENGTH / 2);
        let text = "a{".repeat(9) + &"}".repeat(9);
        let items = (0..9)
            .map(|at| RawItem {
                range: at * 2..text.len() - at,
                kind: "item".to_string(),
                name: if at == 8 {
                    "last".to_string()
                } else {
                    long.clone()
                },
            })
            .collect();
        let parsed = Parsed {
            items,
            ..Parsed::default()
        };
        let outline = Outline::new(&text, parsed, ".");
        assert_eq!(outline.items()[8].name, format!("{long}.{long}.last"));
    }
}
