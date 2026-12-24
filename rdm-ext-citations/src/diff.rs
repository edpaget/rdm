//! [`Changes`]: which lines of a file a change deletes and which it adds.
//!
//! A line ends after its line feed, and is compared by its bytes, so a last
//! line that gains or loses its line feed is a changed one.
//!
//! # The work on one range
//!
//! Source text is not trusted, and finding the fewest changed lines of two
//! files takes time with the product of their lengths when they are made for
//! it. So a pair of files has a [`cost`], what a range may spend is
//! [`BUDGET`], and [`beyond`] says which files that does not reach. A file it
//! does not reach is still [compared](Changes::between), without looking for
//! what stayed between its first and its last changed line.

use std::ops::Range;

use gix_imara_diff::{Algorithm, Diff, InternedInput, TokenSource};
use serde::{Deserialize, Serialize};

/// What the files of one range may cost together.
pub const BUDGET: u64 = 10_000_000_000;

/// The most a file may cost to be compared by its rarest lines, which reads
/// better but takes up to five times as long as the budget allows for on files
/// made of alternating changed and unchanged lines. Nearly every change to
/// code costs less.
const BY_RAREST_LINES: u64 = 10_000_000;

/// The most bytes a side of a compared file may have: `gix-imara-diff` counts
/// fewer lines than that.
const LARGEST: usize = 2_000_000_000;

fn too_large(base: &[u8], head: &[u8]) -> bool {
    base.len().max(head.len()) > LARGEST
}

/// The lines of `content`, each with its line feed.
pub(crate) fn lines(content: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    content.split_inclusive(|byte| *byte == b'\n')
}

/// How many lines `content` has.
pub(crate) fn count(content: &[u8]) -> u32 {
    u32::try_from(lines(content).count()).unwrap_or(u32::MAX)
}

/// One of the two versions compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    /// The older one, whose lines are deleted.
    Base,
    /// The newer one, whose lines are added.
    Head,
}

/// Lines replaced by others in the same place, as 0-based ranges of both
/// sides. One of them may be empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The lines deleted, or where the added ones go.
    pub base: Range<u32>,
    /// The lines added, or where the deleted ones were.
    pub head: Range<u32>,
}

impl Hunk {
    /// The lines it changes on `side`.
    #[must_use]
    pub fn on(&self, side: Side) -> &Range<u32> {
        match side {
            Side::Base => &self.base,
            Side::Head => &self.head,
        }
    }
}

/// What is between the lines two files start with alike and those they end
/// with alike.
struct Middle {
    before: u32,
    base: u32,
    head: u32,
}

impl Middle {
    fn of(base: &[u8], head: &[u8]) -> Middle {
        let same = |(a, b): &(&[u8], &[u8])| a == b;
        let mut before = 0;
        let mut at = 0;
        for (line, _) in lines(base).zip(lines(head)).take_while(same) {
            before += 1;
            at += line.len();
        }
        let (mut base, mut head) = (&base[at..], &head[at..]);
        let after: usize = lines(base)
            .rev()
            .zip(lines(head).rev())
            .take_while(same)
            .map(|(line, _)| line.len())
            .sum();
        base = &base[..base.len() - after];
        head = &head[..head.len() - after];
        Middle {
            before,
            base: count(base),
            head: count(head),
        }
    }
}

/// What comparing `base` with `head` costs: the lines one has between what
/// both start and end with, times those the other has there. More than any
/// budget when they are too large to compare.
///
/// # Examples
///
/// ```
/// use rdm_ext_citations::diff::cost;
///
/// assert_eq!(cost(b"a\nb\nc\n", b"a\nx\ny\nc\n"), 2);
/// assert_eq!(cost(b"a\nc\n", b"a\nb\nc\n"), 0);
/// ```
#[must_use]
pub fn cost(base: &[u8], head: &[u8]) -> u64 {
    if too_large(base, head) {
        return u64::MAX;
    }
    let middle = Middle::of(base, head);
    u64::from(middle.base) * u64::from(middle.head)
}

/// Which of the files with these costs `budget` does not reach, as their
/// places in `costs`, when it is spent on the cheapest first and, among equals,
/// on the first.
///
/// # Examples
///
/// ```
/// use rdm_ext_citations::diff::beyond;
///
/// assert_eq!(beyond(&[5, 3, 5], 9), [2]);
/// assert!(beyond(&[5, 3, 5], 13).is_empty());
/// ```
#[must_use]
pub fn beyond(costs: &[u64], budget: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..costs.len()).collect();
    order.sort_by_key(|&at| costs[at]);
    let mut left = budget;
    let reached = order
        .iter()
        .take_while(|&&at| match left.checked_sub(costs[at]) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        })
        .count();
    let mut beyond = order.split_off(reached);
    beyond.sort_unstable();
    beyond
}

/// Which lines two versions of a file do not share.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    hunks: Vec<Hunk>,
    /// How many unchanged lines are before each hunk.
    unchanged: Vec<u32>,
}

/// The lines of a file as `gix-imara-diff` reads them.
struct Tokens<'a>(&'a [u8]);

impl<'a> TokenSource for Tokens<'a> {
    type Token = &'a [u8];
    type Tokenizer = Box<dyn Iterator<Item = &'a [u8]> + 'a>;

    fn tokenize(&self) -> Self::Tokenizer {
        Box::new(lines(self.0))
    }

    fn estimate_tokens(&self) -> u32 {
        // Only what is set aside before the lines are known.
        0
    }
}

impl Changes {
    /// The changes that turn `base` into `head`. Unless `exact`, all that is
    /// between what both start and end with counts as changed.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_citations::diff::{Changes, Hunk};
    ///
    /// let (base, head) = (b"a\nb\nc\nd\n", b"A\nb\nc\nD\nE\n");
    /// assert_eq!(
    ///     Changes::between(base, head, true).hunks(),
    ///     [Hunk { base: 0..1, head: 0..1 }, Hunk { base: 3..4, head: 3..5 }]
    /// );
    /// assert_eq!(
    ///     Changes::between(base, head, false).hunks(),
    ///     [Hunk { base: 0..4, head: 0..5 }]
    /// );
    /// ```
    #[must_use]
    pub fn between(base: &[u8], head: &[u8], exact: bool) -> Changes {
        let middle = Middle::of(base, head);
        let cost = u64::from(middle.base) * u64::from(middle.head);
        if !exact || base.is_empty() || head.is_empty() || too_large(base, head) {
            let whole = Hunk {
                base: middle.before..middle.before + middle.base,
                head: middle.before..middle.before + middle.head,
            };
            return Changes::of([whole]);
        }
        let input = InternedInput::new(Tokens(base), Tokens(head));
        let algorithm = if cost > BY_RAREST_LINES {
            Algorithm::Myers
        } else {
            Algorithm::Histogram
        };
        let mut diff = Diff::compute(algorithm, &input);
        diff.postprocess_lines(&input);
        Changes::of(diff.hunks().map(|hunk| Hunk {
            base: hunk.before,
            head: hunk.after,
        }))
    }

    /// The deletion of a whole file of `lines` lines.
    #[must_use]
    pub fn deletion(lines: u32) -> Changes {
        Changes::of([Hunk {
            base: 0..lines,
            head: 0..0,
        }])
    }

    /// The addition of a whole file of `lines` lines.
    #[must_use]
    pub fn addition(lines: u32) -> Changes {
        Changes::of([Hunk {
            base: 0..0,
            head: 0..lines,
        }])
    }

    fn of(hunks: impl IntoIterator<Item = Hunk>) -> Changes {
        let hunks: Vec<Hunk> = hunks
            .into_iter()
            .filter(|hunk| !hunk.base.is_empty() || !hunk.head.is_empty())
            .collect();
        let mut deleted = 0;
        let unchanged = hunks
            .iter()
            .map(|hunk| {
                let before = hunk.base.start - deleted;
                deleted += hunk.base.end - hunk.base.start;
                before
            })
            .collect();
        Changes { hunks, unchanged }
    }

    /// The changed lines, in file order. Between two of them is at least one
    /// line both sides have.
    #[must_use]
    pub fn hunks(&self) -> &[Hunk] {
        &self.hunks
    }

    /// How many unchanged lines come before the 0-based `line` of `side`: the
    /// same number for an unchanged line and the one it is on the other side.
    #[must_use]
    pub fn unchanged_before(&self, side: Side, line: u32) -> u32 {
        let after = self
            .hunks
            .partition_point(|hunk| hunk.on(side).start <= line);
        match after.checked_sub(1) {
            None => line,
            Some(at) => self.unchanged[at] + line.saturating_sub(self.hunks[at].on(side).end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small generator of the same numbers on every run.
    struct Seeded(u64);

    impl Seeded {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % limit
        }

        /// Up to 12 lines of a few different ones, the last with or without
        /// its line feed.
        fn file(&mut self) -> Vec<u8> {
            let words = ["", "a", "b", "  a", "}", "\r", "\u{e9}"];
            let mut text = String::new();
            for _ in 0..self.below(13) {
                text.push_str(words[usize::try_from(self.below(7)).unwrap()]);
                text.push('\n');
            }
            if self.below(3) == 0 {
                text.pop();
            }
            text.into_bytes()
        }
    }

    /// The lines of `content` that are in none of `changed`.
    fn kept(content: &[u8], changed: impl Iterator<Item = Range<u32>>) -> Vec<&[u8]> {
        let mut lines: Vec<Option<&[u8]>> = lines(content).map(Some).collect();
        for range in changed {
            for line in range {
                let line = lines[usize::try_from(line).unwrap()].take();
                assert!(line.is_some(), "a line changed twice");
            }
        }
        lines.into_iter().flatten().collect()
    }

    #[test]
    fn what_no_hunk_holds_is_the_same_on_both_sides() {
        let mut seeded = Seeded(0x9e37_79b9_7f4a_7c15);
        for _ in 0..4000 {
            let (base, head) = (seeded.file(), seeded.file());
            for exact in [true, false] {
                let changes = Changes::between(&base, &head, exact);
                let hunks = || changes.hunks().iter();
                let of_base = kept(&base, hunks().map(|hunk| hunk.base.clone()));
                let of_head = kept(&head, hunks().map(|hunk| hunk.head.clone()));
                assert_eq!(of_base, of_head, "{exact}: {base:?} {head:?}");
                assert_eq!(changes.hunks().is_empty(), base == head);
                for pair in changes.hunks().windows(2) {
                    assert!(pair[0].base.end < pair[1].base.start);
                    assert!(pair[0].head.end < pair[1].head.start);
                }
            }
        }
    }

    #[test]
    fn an_unchanged_line_has_as_many_before_it_on_either_side() {
        let changes = Changes::between(b"a\nb\nc\nd\ne\n", b"x\na\nc\ny\nz\ne\n", true);
        let base = |line| changes.unchanged_before(Side::Base, line);
        let head = |line| changes.unchanged_before(Side::Head, line);
        assert_eq!([0, 1, 2, 3, 4, 5].map(base), [0, 1, 1, 2, 2, 3]);
        assert_eq!([0, 1, 2, 3, 4, 5, 6].map(head), [0, 0, 1, 2, 2, 2, 3]);
        assert_eq!(Changes::default().unchanged_before(Side::Base, 7), 7);
    }

    #[test]
    fn gaining_or_losing_the_last_line_feed_changes_the_last_line() {
        let last = [Hunk {
            base: 1..2,
            head: 1..2,
        }];
        assert_eq!(Changes::between(b"a\nb", b"a\nb\n", true).hunks(), last);
        assert_eq!(Changes::between(b"a\nb\n", b"a\nb", true).hunks(), last);
        assert!(Changes::between(b"a\nb", b"a\nb", true).hunks().is_empty());
    }

    // Its first line and the one after it are the same, so it could as well
    // start with the end of the function above.
    #[test]
    fn an_added_function_is_its_own_lines() {
        let base = b"fn a() {\n    1\n}\n\nfn c() {\n    3\n}\n";
        let head = b"fn a() {\n    1\n}\n\nfn b() {\n    2\n}\n\nfn c() {\n    3\n}\n";
        let changes = Changes::between(base, head, true);
        assert_eq!(changes.hunks()[0].head, 4..8);
        assert_eq!(changes.hunks().len(), 1);
    }

    #[test]
    fn a_whole_file_is_one_hunk() {
        let (whole, none) = (0..3, 0..0);
        assert_eq!(
            Changes::between(b"", b"a\n\nb", true).hunks(),
            [Hunk {
                base: none.clone(),
                head: whole.clone()
            }]
        );
        assert_eq!(
            Changes::deletion(3).hunks(),
            [Hunk {
                base: whole,
                head: none
            }]
        );
        assert!(Changes::addition(0).hunks().is_empty());
    }

    #[test]
    fn the_budget_goes_to_the_cheapest_files() {
        assert_eq!(beyond(&[9, 1, 0, 4, 1], 6), [0]);
        assert_eq!(beyond(&[9, 1, 0, 4, 1], 5), [0, 3]);
        assert_eq!(beyond(&[2, 2, 2], 4), [2]);
        assert_eq!(beyond(&[0, 1, 0], 0), [1]);
        assert_eq!(beyond(&[u64::MAX, u64::MAX], u64::MAX), [1]);
        assert!(beyond(&[], 0).is_empty());
    }

    #[test]
    fn a_costly_file_is_compared_as_exactly_as_a_cheap_one() {
        let base: String = (0..8000).map(|line| format!("{line}\n")).collect();
        let head: String = (0..8000)
            .map(|line| format!("{}{line}\n", if line % 2 == 0 { "x" } else { "" }))
            .collect();
        assert!(cost(base.as_bytes(), head.as_bytes()) > BY_RAREST_LINES);
        let changes = Changes::between(base.as_bytes(), head.as_bytes(), true);
        assert_eq!(changes.hunks().len(), 4000);
    }
}
