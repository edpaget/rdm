//! Anchor resolution: locating a review comment's quoted span within a
//! target body, including after the body has been edited.
//!
//! Two layers:
//!
//! - [`resolve`](crate::anchor::resolve) is pure text resolution: given a
//!   body and an [`Anchor`](rdm_core::model::Anchor), find the byte range the
//!   anchor points at.
//! - [`resolve_against_history`](crate::anchor::resolve_against_history)
//!   is history-aware: it resolves against the body the reviewer actually
//!   saw (at the review's `created_commit`), checks whether the span has
//!   since drifted, and degrades gracefully — to a current-body match, and
//!   finally to [`Resolution::Unresolved`](crate::anchor::Resolution) —
//!   when history or the target document is unreachable. It never fails.
//!
//! # Resolution algorithm
//!
//! For an [`Anchor::TextQuote`](rdm_core::model::Anchor) `{ quote, prefix,
//! suffix }`, [`resolve`](crate::anchor::resolve) walks a decision ladder:
//!
//! 1. **Exact, unique** — if `quote` occurs exactly once in the body, that
//!    occurrence wins.
//! 2. **Exact, context-disambiguated** — if `quote` occurs multiple times,
//!    each occurrence is scored by how many bytes of its surrounding text
//!    agree with the anchor's `prefix` (compared right-to-left against the
//!    text before the occurrence) and `suffix` (compared left-to-right
//!    against the text after it). The highest-scoring occurrence wins;
//!    ties go to the earliest occurrence.
//! 3. **Fuzzy context bracketing** — if `quote` does not occur at all (the
//!    body drifted), the span is inferred from the surviving context: the
//!    longest tail of `prefix` found in the body marks the start, and the
//!    longest head of `suffix` found after it marks the end; the text
//!    between them is the drifted span. Among all such prefix/suffix
//!    occurrence pairs, non-empty spans are preferred (an empty span —
//!    surviving context runs that merely abut — is chosen only when no
//!    non-empty pair exists), and within that the pair bracketing the
//!    **shortest** span is chosen (ties go to the earliest), which keeps
//!    compound drift from bracketing a span covering most of the document.
//!    The shortest-span rule is relative, not an absolute cap: when only a
//!    single surviving pair exists it can still bracket most of the
//!    document. Both context sides are
//!    required, and each surviving run must keep at least 3 chars (or the
//!    anchor's full context, if shorter) — a quote whose surrounding
//!    context was also deleted, or an anchor captured with empty context,
//!    cannot be recovered and yields `None`. The inferred span can still
//!    be wrong when the surviving context is short and repeats elsewhere
//!    in the document; callers should treat fuzzy matches as best-effort.
//! 4. **None** — nothing above matched.
//!
//! All offsets come from matching `&str` patterns and trimming on
//! [`char_indices`](str::char_indices), so returned ranges always land on
//! `char` boundaries — resolution never panics on multi-byte UTF-8
//! content.
//!
//! # Line-range anchors
//!
//! An [`Anchor::LineRange`](rdm_core::model::Anchor) names 1-based lines of a
//! document body (frontmatter excluded) as numbered by [`body_lines`] — the
//! one line model shared by capture ([`derive_line_range`]), resolution and
//! the `show --numbered` renderer
//! ([`render_numbered_body`](rdm_core::display::render_numbered_body)). It is
//! never remapped through edits: [`resolve`] returns the span of lines
//! `start_line..=end_line` if and only if those lines exist in the body
//! **and** their text still equals the captured `snippet`. At the review's
//! `created_commit` that holds by construction; against a later body it
//! holds only while the same-numbered lines are unchanged, so an insertion
//! above the range (or an edit inside it) reads as drift rather than being
//! followed.

use std::fmt;
use std::ops::Range;
use std::str::FromStr;

use crate::error::{Error, Result};
use rdm_core::display::body_lines;
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::kind::KindRegistry;
use rdm_core::model::{
    Anchor, CommentDoc, CommentDocKind, ParseError, Review, ReviewComment, ReviewTarget,
};
use rdm_core::store::VersionedStore;

/// The byte span of lines `start..=end` (1-based) of `body`: from the start
/// of line `start` to the end of line `end`, interior terminators kept and
/// the final one dropped. `None` when the range is malformed or runs past
/// the last line.
fn line_span(body: &str, start: u32, end: u32) -> Option<Range<usize>> {
    if start == 0 || end < start {
        return None;
    }
    let lines = body_lines(body);
    let first = lines.get(usize::try_from(start).ok()? - 1)?;
    let last = lines.get(usize::try_from(end).ok()? - 1)?;
    Some(first.start..last.end)
}

/// A requested range of 1-based body lines, `N` or `N-M`, as a reviewer
/// writes it on `rdm review comment --line` or in the REST add-comment
/// `line` field.
///
/// Always well-formed: `1 <= start <= end`. Parsing (via [`FromStr`]) is
/// the one grammar every surface shares.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::anchor::LineRange;
///
/// let range: LineRange = "3-5".parse().unwrap();
/// assert_eq!((range.start(), range.end()), (3, 5));
/// assert_eq!("7".parse::<LineRange>().unwrap().to_string(), "7");
/// assert!("5-3".parse::<LineRange>().is_err());
/// assert!("0".parse::<LineRange>().is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineRange {
    start: u32,
    end: u32,
}

/// The accepted-values text for a [`LineRange`] parse error.
const LINE_RANGE_EXPECTED: &str =
    "<start> or <start>-<end>, 1-based with start <= end, e.g. 3 or 3-5";

impl LineRange {
    /// Builds the range of lines `start..=end`.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] when `start` is 0 or `end < start`.
    pub fn new(start: u32, end: u32) -> std::result::Result<Self, ParseError> {
        if start == 0 || end < start {
            return Err(ParseError::new(
                "line range",
                &format!("{start}-{end}"),
                LINE_RANGE_EXPECTED,
            ));
        }
        Ok(Self { start, end })
    }

    /// The 1-based first line.
    #[must_use]
    pub fn start(self) -> u32 {
        self.start
    }

    /// The 1-based last line (inclusive).
    #[must_use]
    pub fn end(self) -> u32 {
        self.end
    }
}

impl fmt::Display for LineRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.start == self.end {
            write!(f, "{}", self.start)
        } else {
            write!(f, "{}-{}", self.start, self.end)
        }
    }
}

impl FromStr for LineRange {
    type Err = ParseError;

    /// Parses `N` or `N-M` (decimal, no whitespace).
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] for anything else, including `0`, a range
    /// whose end precedes its start, and non-numeric input.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let bad = || ParseError::new("line range", s, LINE_RANGE_EXPECTED);
        let number = |part: &str| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            part.parse::<u32>().map_err(|_| bad())
        };
        let (start, end) = match s.split_once('-') {
            Some((a, b)) => (number(a)?, number(b)?),
            None => {
                let n = number(s)?;
                (n, n)
            }
        };
        Self::new(start, end).map_err(|_| bad())
    }
}

/// Derives an [`Anchor::LineRange`] for lines `range` of `body`, capturing
/// their text as the anchor's `snippet`.
///
/// The snippet is exactly the body slice from the start of the first line
/// to the end of the last (see [`body_lines`]): interior newlines kept, the
/// final line terminator dropped.
///
/// `commit` names the revision `body` was read at and is used only to make
/// the error actionable; pass `None` when `body` is the current document.
///
/// # Errors
///
/// Returns [`Error::LineRangeOutOfRange`] when `range` runs past the last
/// line of `body`.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::anchor::derive_line_range;
/// use rdm_core::model::Anchor;
///
/// let body = "one\ntwo\nthree\n";
/// let anchor = derive_line_range(body, "2-3".parse().unwrap(), None).unwrap();
/// assert_eq!(
///     anchor,
///     Anchor::LineRange {
///         start_line: 2,
///         end_line: 3,
///         snippet: "two\nthree".to_string(),
///     }
/// );
/// ```
pub fn derive_line_range(body: &str, range: LineRange, commit: Option<&str>) -> Result<Anchor> {
    let span =
        line_span(body, range.start, range.end).ok_or_else(|| Error::LineRangeOutOfRange {
            start: range.start,
            end: range.end,
            line_count: body_lines(body).len(),
            commit: commit.map(str::to_string),
        })?;
    Ok(Anchor::LineRange {
        start_line: range.start,
        end_line: range.end,
        snippet: body[span].to_string(),
    })
}

/// Maximum context captured on each side of a derived text-quote anchor,
/// in `char`s.
const DERIVE_CONTEXT_CHARS: usize = 32;

/// One occurrence of a quote within a body, reported when a quote is
/// ambiguous so the caller can disambiguate with a 1-based selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteOccurrence {
    /// 1-based position of this occurrence within the body.
    pub occurrence: usize,
    /// The occurrence with up to 16 chars of surrounding context on each
    /// side (`…before[QUOTE]after…`), newlines flattened for display.
    pub context: String,
}

/// Which occurrence of a repeated quote a comment anchors to.
///
/// A quote that occurs exactly once anchors to that occurrence whatever the
/// selector (except that [`QuoteSelector::Occurrence`] must then be `1`). The
/// selector only matters when the quote occurs more than once: without one,
/// the derivers fail with [`Error::QuoteAmbiguous`]. Occurrences are counted
/// **without overlap**, via [`str::match_indices`].
///
/// The two variants are the CLI's `--occurrence <n>` and `--near-line <line>`
/// flags; being one enum, they cannot both reach core.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::anchor::{derive_text_quote, QuoteSelector};
/// use rdm_core::model::Anchor;
///
/// let body = "dup\nother\nother\ndup\n";
/// // Line 3 is nearer the second `dup` (line 4) than the first (line 1).
/// let anchor = derive_text_quote(body, "dup", Some(QuoteSelector::NearLine(3)), None).unwrap();
/// let Anchor::TextQuote { prefix, .. } = anchor else { unreachable!() };
/// assert_eq!(prefix, "dup\nother\nother\n");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteSelector {
    /// The 1-based nth non-overlapping match (`--occurrence <n>`). Out of
    /// range — `0`, or more than the match count — is an error.
    Occurrence(usize),
    /// The match whose **start line** is nearest this 1-based line
    /// (`--near-line <line>`), the earlier match on a tie. Lines are counted
    /// as `1 +` the newlines before the match start — the numbering
    /// `show --numbered` uses for a document and
    /// [`crate::change::line_range_of`] uses for a file. Never an error once
    /// the quote matches: a line past the end picks the last match and `0`
    /// the first.
    NearLine(u32),
}

/// Picks one non-overlapping occurrence of `quote` in `content` by
/// `selector`, returning its byte start and its 1-based index.
///
/// This is the single occurrence-selection routine both quote derivers
/// ([`derive_text_quote`] and [`crate::change::derive_file_quote`]) share, so
/// a document review and a change review disambiguate with one vocabulary.
/// `commit` is used only to make errors actionable.
///
/// # Errors
///
/// [`Error::QuoteNotFound`] when `quote` is empty or absent,
/// [`Error::QuoteAmbiguous`] when it occurs more than once and `selector` is
/// `None`, or [`Error::QuoteOccurrenceOutOfRange`] when a
/// [`QuoteSelector::Occurrence`] exceeds the match count (or is `0`).
pub(crate) fn select_occurrence(
    content: &str,
    quote: &str,
    selector: Option<QuoteSelector>,
    commit: Option<&str>,
) -> Result<(usize, usize)> {
    let not_found = || Error::QuoteNotFound {
        quote: quote.to_string(),
        commit: commit.map(str::to_string),
    };
    if quote.is_empty() {
        return Err(not_found());
    }
    let starts: Vec<usize> = content.match_indices(quote).map(|(i, _)| i).collect();
    match (starts.as_slice(), selector) {
        ([], _) => Err(not_found()),
        ([only], None | Some(QuoteSelector::NearLine(_))) => Ok((*only, 1)),
        (many, None) => Err(Error::QuoteAmbiguous {
            quote: quote.to_string(),
            commit: commit.map(str::to_string),
            occurrences: many
                .iter()
                .enumerate()
                .map(|(i, &s)| QuoteOccurrence {
                    occurrence: i + 1,
                    context: occurrence_context(content, s, quote.len()),
                })
                .collect(),
        }),
        (many, Some(QuoteSelector::Occurrence(n))) => {
            if n == 0 || n > many.len() {
                return Err(Error::QuoteOccurrenceOutOfRange {
                    quote: quote.to_string(),
                    occurrence: n,
                    available: many.len(),
                });
            }
            Ok((many[n - 1], n))
        }
        (many, Some(QuoteSelector::NearLine(line))) => {
            // Walk the matches in order, counting newlines incrementally so a
            // long file is scanned once. `min_by_key` keeps the first minimum,
            // and the key's index breaks ties toward the earlier match anyway.
            let mut line_at = 1u64;
            let mut scanned = 0usize;
            let picked = many
                .iter()
                .enumerate()
                .map(|(i, &s)| {
                    line_at += content[scanned..s].matches('\n').count() as u64;
                    scanned = s;
                    (line_at.abs_diff(u64::from(line)), i, s)
                })
                .min_by_key(|&(distance, i, _)| (distance, i))
                .map(|(_, i, s)| (s, i + 1));
            picked.ok_or_else(not_found)
        }
    }
}

/// Derives an [`Anchor::TextQuote`] for `quote` within `body`.
///
/// The quote must occur in `body` exactly (byte-for-byte). When it occurs
/// once, that occurrence is used. When it occurs multiple times, `selector`
/// picks one — [`QuoteSelector::Occurrence`] by 1-based index, or
/// [`QuoteSelector::NearLine`] by the start line nearest a given line (the
/// earlier one on a tie); omitting it fails with the full occurrence list so
/// the caller can disambiguate. Occurrences are counted **without overlap**
/// (via [`str::match_indices`]): the quote `"aa"` occurs twice in `"aaaa"`,
/// not three times. The anchor's `prefix`/`suffix` capture up to
/// 32 `char`s immediately before/after the selected occurrence (shorter at a
/// body boundary), trimmed on `char` boundaries so multi-byte UTF-8 content
/// never splits.
///
/// `commit` names the revision `body` was read at and is used only to make
/// errors actionable (it tells the caller *which* version of the document
/// was searched); pass `None` when `body` is the current document.
///
/// # Errors
///
/// Returns [`Error::QuoteNotFound`] when `quote` is empty or absent from
/// `body`, [`Error::QuoteAmbiguous`] when `quote` occurs more than once and
/// `selector` is `None`, or [`Error::QuoteOccurrenceOutOfRange`] when a
/// [`QuoteSelector::Occurrence`] exceeds the number of matches.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::anchor::{derive_text_quote, QuoteSelector};
/// use rdm_core::model::Anchor;
///
/// let body = "Alpha beta gamma.";
/// let anchor = derive_text_quote(body, "beta", None, None).unwrap();
/// assert_eq!(
///     anchor,
///     Anchor::TextQuote {
///         quote: "beta".to_string(),
///         prefix: "Alpha ".to_string(),
///         suffix: " gamma.".to_string(),
///     }
/// );
///
/// // A repeated quote needs a selector.
/// let body = "call foo() here, then call foo() there";
/// let anchor =
///     derive_text_quote(body, "call foo()", Some(QuoteSelector::Occurrence(2)), None).unwrap();
/// let Anchor::TextQuote { suffix, .. } = anchor else { unreachable!() };
/// assert_eq!(suffix, " there");
/// ```
pub fn derive_text_quote(
    body: &str,
    quote: &str,
    selector: Option<QuoteSelector>,
    commit: Option<&str>,
) -> Result<Anchor> {
    let (start, _) = select_occurrence(body, quote, selector, commit)?;
    let end = start + quote.len();
    Ok(Anchor::TextQuote {
        quote: quote.to_string(),
        prefix: last_chars(&body[..start], DERIVE_CONTEXT_CHARS).to_string(),
        suffix: first_chars(&body[end..], DERIVE_CONTEXT_CHARS).to_string(),
    })
}

/// Returns the trailing slice of `s` containing at most `n` `char`s.
///
/// `n` must be non-zero (callers pass compile-time constants).
fn last_chars(s: &str, n: usize) -> &str {
    match s.char_indices().rev().nth(n - 1) {
        Some((i, _)) => &s[i..],
        None => s,
    }
}

/// Returns the leading slice of `s` containing at most `n` `char`s.
fn first_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Builds the display context for one quote occurrence: up to 16 chars of
/// surrounding text on each side, newlines flattened to spaces.
fn occurrence_context(body: &str, start: usize, quote_len: usize) -> String {
    let before = last_chars(&body[..start], 16);
    let after = first_chars(&body[start + quote_len..], 16);
    format!(
        "…{}[{}]{}…",
        before.replace('\n', " "),
        body[start..start + quote_len].replace('\n', " "),
        after.replace('\n', " ")
    )
}

/// Resolves an anchor to a byte range within `body`.
///
/// See the [module documentation](self) for the full decision ladder
/// (exact → context-disambiguated → fuzzy context bracketing → `None`).
///
/// An [`Anchor::LineRange`] resolves to the span of its lines only when
/// those lines exist in `body` and their text equals the stored snippet —
/// it is never remapped (see the module documentation).
///
/// The returned range is valid for slicing `body` (`&body[range]`) and its
/// endpoints always fall on `char` boundaries. Returns `None` for
/// [`Anchor::Unknown`] and [`Anchor::FileQuote`], for an empty quote, when
/// neither the quote nor enough of its context can be found, and for a line
/// range whose lines are gone or changed.
///
/// # Panics
///
/// Never panics, including on multi-byte UTF-8 content: all candidate
/// offsets come from `&str` pattern matches and `char`-boundary trimming.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::anchor::resolve;
/// use rdm_core::model::Anchor;
///
/// let body = "Alpha beta gamma.";
/// let anchor = Anchor::TextQuote {
///     quote: "beta".to_string(),
///     prefix: "Alpha ".to_string(),
///     suffix: " gamma".to_string(),
/// };
/// let range = resolve(body, &anchor).unwrap();
/// assert_eq!(&body[range], "beta");
/// ```
pub fn resolve(body: &str, anchor: &Anchor) -> Option<Range<usize>> {
    if let Anchor::LineRange {
        start_line,
        end_line,
        snippet,
    } = anchor
    {
        let span = line_span(body, *start_line, *end_line)?;
        return (body[span.clone()] == **snippet).then_some(span);
    }
    let Anchor::TextQuote {
        quote,
        prefix,
        suffix,
    } = anchor
    else {
        return None;
    };
    if quote.is_empty() {
        return None;
    }

    let candidates: Vec<usize> = body.match_indices(quote.as_str()).map(|(i, _)| i).collect();
    match candidates.as_slice() {
        [] => fuzzy_bracket(body, prefix, suffix),
        [start] => Some(*start..*start + quote.len()),
        starts => {
            // Score each occurrence by surrounding-context agreement; the
            // highest score wins, ties go to the earliest occurrence.
            let mut best_start = starts[0];
            let mut best_score = 0usize;
            for (i, &start) in starts.iter().enumerate() {
                let end = start + quote.len();
                let score = common_suffix_len(&body[..start], prefix)
                    + common_prefix_len(&body[end..], suffix);
                if i == 0 || score > best_score {
                    best_start = start;
                    best_score = score;
                }
            }
            Some(best_start..best_start + quote.len())
        }
    }
}

/// Counts the bytes of the longest common trailing run between `text` and
/// `context`, comparing `char` by `char` from the right.
fn common_suffix_len(text: &str, context: &str) -> usize {
    text.chars()
        .rev()
        .zip(context.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

/// Counts the bytes of the longest common leading run between `text` and
/// `context`, comparing `char` by `char` from the left.
fn common_prefix_len(text: &str, context: &str) -> usize {
    text.chars()
        .zip(context.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

/// Minimum surviving context (in chars) the fuzzy fallback accepts.
///
/// Trimming context below this would match near-arbitrary text (a lone
/// space occurs almost everywhere), so shorter runs are treated as "context
/// did not survive" — unless the anchor's full context is itself shorter,
/// in which case an exact full-context match is still accepted.
const MIN_FUZZY_CONTEXT_CHARS: usize = 3;

/// Returns the longest tail of `prefix` (trimming leading chars) that
/// occurs somewhere in `body` and is at least
/// [`MIN_FUZZY_CONTEXT_CHARS`] long (or the full `prefix`, if shorter).
fn longest_matching_tail<'a>(body: &str, prefix: &'a str) -> Option<&'a str> {
    let total = prefix.chars().count();
    let min_chars = total.min(MIN_FUZZY_CONTEXT_CHARS);
    if min_chars == 0 {
        return None;
    }
    for (trimmed, (i, _)) in prefix.char_indices().enumerate() {
        if total - trimmed < min_chars {
            break;
        }
        let tail = &prefix[i..];
        if body.contains(tail) {
            return Some(tail);
        }
    }
    None
}

/// Returns the longest head of `suffix` (trimming trailing chars) that
/// occurs somewhere in `body` and is at least
/// [`MIN_FUZZY_CONTEXT_CHARS`] long (or the full `suffix`, if shorter).
fn longest_matching_head<'a>(body: &str, suffix: &'a str) -> Option<&'a str> {
    let total = suffix.chars().count();
    let min_chars = total.min(MIN_FUZZY_CONTEXT_CHARS);
    if min_chars == 0 {
        return None;
    }
    let mut end = suffix.len();
    let mut chars = total;
    while chars >= min_chars {
        let head = &suffix[..end];
        if body.contains(head) {
            return Some(head);
        }
        end = suffix[..end]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        chars -= 1;
    }
    None
}

/// Fuzzy fallback: infer the drifted span from the surviving context.
///
/// Finds the longest tail of `prefix` and the longest head of `suffix`
/// present in `body`, then, over every (prefix occurrence, first suffix
/// occurrence after it) pair, prefers non-empty spans — an empty span
/// (context runs that merely abut, a coincidental adjacency) is chosen
/// only when no non-empty pair exists — and within that picks the pair
/// bracketing the shortest span (ties: earliest). The shortest-span rule
/// is relative, not an absolute cap: a single surviving pair can still
/// bracket most of the document. Requires both context sides; returns
/// `None` otherwise.
fn fuzzy_bracket(body: &str, prefix: &str, suffix: &str) -> Option<Range<usize>> {
    let ptail = longest_matching_tail(body, prefix)?;
    let shead = longest_matching_head(body, suffix)?;

    let mut best: Option<Range<usize>> = None;
    for (i, _) in body.match_indices(ptail) {
        let p_end = i + ptail.len();
        if let Some(rel) = body[p_end..].find(shead) {
            let s_start = p_end + rel;
            let len = s_start - p_end;
            // Lexicographic (is_empty, len): non-empty beats empty, then
            // shorter beats longer; ties keep the earliest (iteration is
            // in ascending position order and the comparison is strict).
            let better = match &best {
                None => true,
                Some(b) => (len == 0, len) < (b.is_empty(), b.len()),
            };
            if better {
                best = Some(p_end..s_start);
            }
        }
    }
    best
}

/// Outcome of resolving a review comment's anchor against history and the
/// current plan repo state.
///
/// The two resolved variants index **different bodies**: callers must
/// reload the matching body before slicing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// The anchor resolved in the body as it existed at the review's
    /// `created_commit` — the version the reviewer actually saw.
    Original {
        /// Byte range into the *historical* body — the document's body as
        /// it existed at the review's `created_commit` (what
        /// [`rdm_core::io::load_roadmap_at`] / [`rdm_core::io::load_phase_at`]
        /// return while the document still exists — for any kind, the body
        /// of the document [`rdm_core::store::VersionedStore::fetch_body_at`]
        /// returns, regardless). Not valid against the current body.
        range: Range<usize>,
        /// `true` when the current body no longer resolves the same anchor
        /// to text identical to the span the reviewer saw — because the
        /// span was edited, deleted, or the target document is gone.
        drifted: bool,
        /// Byte range into the *current* body where the same anchor
        /// resolves today — the range [`resolve_against_history`] already
        /// computes to decide `drifted`, kept rather than discarded. When
        /// `drifted` is `false` it slices to text identical to the
        /// historical span; when `drifted` is `true` it may be a
        /// fuzzy-bracketed (edited) span. `None` when the current body
        /// cannot be loaded (target deleted or renamed), the anchor no
        /// longer resolves there (span and context gone, or a line-range
        /// anchor whose lines changed — line anchors are never remapped),
        /// or the resolution indexes non-document content (a change
        /// review's file-quote anchor).
        current: Option<Range<usize>>,
    },
    /// History was unreachable (unknown revision, file absent at that
    /// revision, or a backend without history), so the anchor was resolved
    /// against the current body instead.
    Current {
        /// Byte range into the *current* body: the body of its document as
        /// the store holds it, for every kind alike.
        range: Range<usize>,
    },
    /// The anchor could not be resolved in any available body: the comment
    /// has no anchor, the anchor type is unrecognized, the target document
    /// is dangling, or the quoted span (and its context) is gone.
    Unresolved,
}

impl Resolution {
    /// The anchor's placement in the *current* body, whichever variant
    /// carries it: [`Resolution::Original`]'s `current`,
    /// [`Resolution::Current`]'s `range`, or `None` for
    /// [`Resolution::Unresolved`].
    ///
    /// The one accessor every consumer reads the current-body placement
    /// through — no caller re-resolves the anchor itself.
    #[must_use]
    pub fn current_range(&self) -> Option<Range<usize>> {
        match self {
            Resolution::Original { current, .. } => current.clone(),
            Resolution::Current { range } => Some(range.clone()),
            Resolution::Unresolved => None,
        }
    }
}

/// The document a comment's anchor should be resolved against.
///
/// Adding a kind here requires arms in exactly three places —
/// [`doc_selector_for`], `DocSelector::doc_ref`, and [`load_body_current`].
/// [`load_body_at`] deliberately needs none: it reads history generically
/// through [`doc_path`] (the kind registry's path), so a new kind's
/// historical-body reads (and therefore `body_for_comment`,
/// `current_body_for_comment`, and `resolve_against_history`) light up for
/// free.
#[derive(Clone, Copy)]
enum DocSelector<'a> {
    Roadmap { roadmap: &'a str },
    Phase { roadmap: &'a str, stem: &'a str },
    Task { slug: &'a str },
    Plan { slug: &'a str },
}

/// Picks the document a comment points at: its `doc` selector when it
/// scopes a roadmap review to one of the roadmap's phases, otherwise the
/// review's own target. A `doc` on a non-roadmap review (which the ops
/// layer rejects at write time) is ignored defensively.
fn doc_selector<'a>(review: &'a Review, comment: &'a ReviewComment) -> Option<DocSelector<'a>> {
    doc_selector_for(&review.target, comment.doc.as_ref())
}

/// [`doc_selector`] over a bare target and optional doc scope, for callers
/// that don't yet hold a stored [`ReviewComment`] (e.g. deriving the anchor
/// for a comment about to be added).
///
/// `None` for a [`ReviewTarget::Change`]: its anchors live in the project's
/// *source* repository, which this module cannot reach, so there is no
/// plan-repo document to select. Callers resolve those through
/// [`crate::change::resolve_change_comments`] instead; returning `None`
/// here (rather than picking some plausible plan document) is what stops a
/// change anchor from silently resolving against unrelated content.
fn doc_selector_for<'a>(
    target: &'a ReviewTarget,
    doc: Option<&'a CommentDoc>,
) -> Option<DocSelector<'a>> {
    if let (
        Some(CommentDoc {
            kind: CommentDocKind::Phase,
            stem,
        }),
        ReviewTarget::Item(ItemRef::Roadmap { roadmap }),
    ) = (doc, target)
    {
        return Some(DocSelector::Phase { roadmap, stem });
    }
    Some(match target {
        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => DocSelector::Roadmap { roadmap },
        ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
            DocSelector::Phase { roadmap, stem }
        }
        ReviewTarget::Item(ItemRef::Task { slug }) => DocSelector::Task { slug },
        ReviewTarget::Item(ItemRef::Plan { slug }) => DocSelector::Plan { slug },
        ReviewTarget::Change { .. } => return None,
    })
}

impl DocSelector<'_> {
    /// The selected document's generic reference.
    fn doc_ref(self) -> rdm_core::kind::DocRef {
        match self {
            DocSelector::Roadmap { roadmap } => ItemRef::Roadmap {
                roadmap: roadmap.to_string(),
            },
            DocSelector::Phase { roadmap, stem } => ItemRef::Phase {
                roadmap: roadmap.to_string(),
                stem: stem.to_string(),
            },
            DocSelector::Task { slug } => ItemRef::Task {
                slug: slug.to_string(),
            },
            DocSelector::Plan { slug } => ItemRef::Plan {
                slug: slug.to_string(),
            },
        }
        .doc_ref()
    }
}

/// Store path of the selected document, located through the kind registry
/// (its kind's first-declared layout), as for every kind alike.
///
/// # Errors
///
/// The kind's not-found error when the reference locates no path.
fn doc_path(
    kinds: &KindRegistry,
    project: &str,
    selector: DocSelector<'_>,
) -> rdm_core::error::Result<rdm_core::store::RelPath> {
    let doc = selector.doc_ref();
    kinds
        .doc_path(&doc, project)
        .ok_or_else(|| rdm_core::kind_links::missing(kinds, &doc))
}

/// Loads the selected document's body as it existed at `sha`, reading
/// purely from history via [`VersionedStore::fetch_body_at`].
///
/// Deliberately does not require the document to *currently* exist (unlike
/// [`rdm_core::io::load_roadmap_at`] and friends, which also load the current
/// frontmatter): a review's anchor must still resolve against the body the
/// reviewer saw even after the target document has been deleted.
fn load_body_at(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    selector: DocSelector<'_>,
    sha: &str,
) -> rdm_core::error::Result<String> {
    let content = store.fetch_body_at(&doc_path(kinds, project, selector)?, sha)?;
    let (_, body) = rdm_core::markdown::split_frontmatter(&content)?;
    Ok(body.to_string())
}

/// Loads the selected document's current body.
///
/// The raw body is read kind-generically, through the kernel registry's
/// path for the document, never through its kind's typed view, for a plan
/// as for a roadmap, phase or task.
fn load_body_current(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    selector: DocSelector<'_>,
) -> rdm_core::error::Result<String> {
    let path = doc_path(kinds, project, selector)?;
    if !store.exists(&path) {
        return Err(rdm_core::kind_links::missing(kinds, &selector.doc_ref()));
    }
    let content = store.read(&path)?;
    Ok(rdm_core::doc::Doc::parse(&content)
        .map_err(|err| match rdm_core::error::Error::from(err) {
            rdm_core::error::Error::FrontmatterParse(problem) => {
                rdm_core::error::Error::FrontmatterParse(problem.in_document(path.as_str()))
            }
            other => other,
        })?
        .body()
        .to_string())
}

/// Resolves a review comment's anchor against the body the reviewer saw,
/// falling back to the current body, and degrading to
/// [`Resolution::Unresolved`] instead of failing.
///
/// The ladder:
///
/// 1. If the review records a `created_commit`, load the comment's document
///    (its `doc` selector, or the review target) at that revision — purely
///    from history via [`VersionedStore::fetch_body_at`], so a document
///    that has since been deleted still resolves — and [`resolve`] there.
///    On success, returns [`Resolution::Original`] with `drifted`
///    reporting whether the *current* body still resolves the same anchor
///    to identical text (a deleted or renamed target counts as drifted),
///    and `current` carrying the range that current-body resolution
///    produced (`None` when it produced none).
/// 2. Otherwise — no recorded commit, unknown revision, document absent at
///    that revision (including a dangling `doc` selector), historyless
///    backend, or the anchor simply not found in the historical body —
///    resolve against the current body and return [`Resolution::Current`].
/// 3. Otherwise, [`Resolution::Unresolved`]. Whole-document comments
///    (no anchor) and [`Anchor::Unknown`] are always `Unresolved`, as is
///    every comment on a [`ReviewTarget::Change`] review (and every
///    [`Anchor::FileQuote`]): those anchors point into the project's
///    *source* repository, which a plan-repo store cannot see — resolve
///    them with [`crate::change::resolve_change_comments`] instead.
///
/// Store errors are classified rather than propagated: benign history
/// errors ([`CoreError::RevisionUnknown`], [`CoreError::BodyAtRevisionMissing`],
/// [`CoreError::HistoryUnavailable`]) and unparseable historical content
/// degrade down the ladder, and any failure to load the current body
/// (e.g. a dangling target) degrades the current-body attempt. This
/// function is deliberately infallible, so unexpected failures (e.g.
/// [`CoreError::Io`]) also degrade; a fallible sibling that surfaces them can
/// be added later without changing this contract.
///
/// # Panics
///
/// Never panics.
pub fn resolve_against_history(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
    comment: &ReviewComment,
) -> Resolution {
    let Some(anchor) = &comment.anchor else {
        return Resolution::Unresolved;
    };
    if matches!(anchor, Anchor::Unknown { .. } | Anchor::FileQuote { .. }) {
        return Resolution::Unresolved;
    }
    let Some(selector) = doc_selector(review, comment) else {
        return Resolution::Unresolved;
    };

    if let Some(sha) = &review.created_commit {
        match load_body_at(kinds, store, project, selector, sha) {
            Ok(orig_body) => {
                if let Some(range) = resolve(&orig_body, anchor) {
                    let quote_text = &orig_body[range.clone()];
                    let (drifted, current) =
                        match load_body_current(kinds, store, project, selector) {
                            Ok(cur_body) => match resolve(&cur_body, anchor) {
                                Some(cur_range) => {
                                    (&cur_body[cur_range.clone()] != quote_text, Some(cur_range))
                                }
                                None => (true, None),
                            },
                            // Target deleted or renamed since the review: the
                            // span the reviewer saw no longer exists as-is.
                            Err(_) => (true, None),
                        };
                    return Resolution::Original {
                        range,
                        drifted,
                        current,
                    };
                }
                // Anchor not found in the historical body: fall through to
                // the current body.
            }
            // Benign history errors: the recorded revision is unknown, the
            // document was absent at it (including a dangling `doc`
            // selector), or the backend has no history.
            Err(
                CoreError::RevisionUnknown { .. }
                | CoreError::BodyAtRevisionMissing { .. }
                | CoreError::HistoryUnavailable,
            ) => {}
            // Corrupt historical content: degrade rather than fail.
            Err(CoreError::FrontmatterMissing | CoreError::FrontmatterParse(_)) => {}
            // Unexpected failures (e.g. `CoreError::Io`) would ideally surface,
            // but this resolver is contractually infallible; degrade here
            // and leave propagation to a future fallible sibling.
            Err(_) => {}
        }
    }

    match load_body_current(kinds, store, project, selector) {
        Ok(cur_body) => match resolve(&cur_body, anchor) {
            Some(range) => Resolution::Current { range },
            None => Resolution::Unresolved,
        },
        Err(_) => Resolution::Unresolved,
    }
}

/// Loads the body a **new** comment's quote should be searched against: the
/// comment's document (`doc` scope for roadmap reviews, otherwise the
/// review's own target) as it existed at the review's `created_commit` — the
/// version the reviewer is looking at — falling back to the current body
/// when history is unavailable (no recorded commit, unknown revision,
/// document absent at that revision, or a historyless backend).
///
/// Returns the body together with the commit it was actually read at:
/// `Some(sha)` for a historical read, `None` when the current body was used.
/// Callers thread that commit into [`derive_text_quote`] so quote errors
/// name the version that was searched.
///
/// Unlike [`resolve_against_history`], this is fallible: the caller is about
/// to *write* a new anchor, so a document that cannot be found anywhere must
/// surface as an error rather than degrade silently.
///
/// # Which body a new anchor derives against: CLI vs. web
///
/// This pinned-to-`created_commit` load is the **CLI** semantics: a quote
/// typed blind on the command line refers to the document the reviewer
/// checked out when they started the review, so it is searched at that
/// commit. The **web** selection flow deliberately does *not* use this
/// function — a browser selection is made against the *rendered current
/// body*, so it validates against [`current_body_for_comment`] instead,
/// and any later divergence surfaces through [`resolve_against_history`]'s
/// drift detection rather than at capture time.
///
/// # Errors
///
/// Returns [`CoreError::ChangeTargetHasNoDocument`] before any store lookup
/// when `review.target` is [`ReviewTarget::Change`]: a change review's
/// anchors live in the source repository, not in a plan-repo document, so
/// there is no body here to derive against (see
/// [`crate::change::derive_file_quote`]).
///
/// Otherwise propagates the current-body load failure (e.g.
/// [`CoreError::RoadmapNotFound`], [`CoreError::PhaseNotFound`],
/// [`CoreError::TaskNotFound`]) when no body can be found at all.
/// [`CoreError::FrontmatterMissing`] can arise from either path (content with
/// no frontmatter delimiters); [`CoreError::FrontmatterParse`] only from the
/// current-body fallback — the historical path splits the frontmatter off
/// without deserializing it.
pub fn body_for_comment(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
    doc: Option<&CommentDoc>,
) -> Result<(String, Option<String>)> {
    let selector = doc_selector_for(&review.target, doc)
        .ok_or_else(|| CoreError::ChangeTargetHasNoDocument(review.target.label()))?;
    if let Some(sha) = &review.created_commit {
        match load_body_at(kinds, store, project, selector, sha) {
            Ok(body) => return Ok((body, Some(sha.clone()))),
            // Benign history gaps: fall back to the current body.
            Err(
                CoreError::RevisionUnknown { .. }
                | CoreError::BodyAtRevisionMissing { .. }
                | CoreError::HistoryUnavailable,
            ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok((load_body_current(kinds, store, project, selector)?, None))
}

/// Loads the **current** body of the comment's document (`doc` scope for
/// roadmap reviews, otherwise the review's own target), ignoring the
/// review's `created_commit` entirely.
///
/// This is the **web** selection flow's seam (see the CLI-vs-web note on
/// [`body_for_comment`]): browser selection offsets index the rendered
/// *current* body, so anchors captured from a selection must be derived
/// and validated against exactly that body — under a history-capable
/// store, pinning to `created_commit` would make every selection on a
/// document edited since the review started fail its round-trip and
/// degrade needlessly. Drift relative to the review's start point is
/// [`resolve_against_history`]'s job at *display* time, not a capture-time
/// concern.
///
/// # Errors
///
/// Returns [`CoreError::ChangeTargetHasNoDocument`] before any store lookup
/// when `review.target` is [`ReviewTarget::Change`]: a change review's
/// anchors live in the source repository, not in a plan-repo document, so
/// there is no body here to validate against (see
/// [`crate::change::derive_file_quote`]).
///
/// Otherwise propagates the current-body load failure (e.g.
/// [`CoreError::RoadmapNotFound`], [`CoreError::PhaseNotFound`],
/// [`CoreError::TaskNotFound`], [`CoreError::FrontmatterMissing`],
/// [`CoreError::FrontmatterParse`]).
pub fn current_body_for_comment(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
    doc: Option<&CommentDoc>,
) -> Result<String> {
    let selector = doc_selector_for(&review.target, doc)
        .ok_or_else(|| CoreError::ChangeTargetHasNoDocument(review.target.label()))?;
    Ok(load_body_current(kinds, store, project, selector)?)
}

/// A comment's resolved anchor paired with the literal text at the resolved
/// range, sliced from whichever body the resolution indexes — so callers
/// (JSON serialization, display rendering) never need a second store
/// round-trip to show the anchored text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedComment {
    /// The resolution outcome (see [`Resolution`]).
    pub resolution: Resolution,
    /// The text at the resolved range, from the body the resolution indexes
    /// (the historical body for [`Resolution::Original`], the current body
    /// for [`Resolution::Current`]). `None` when unresolved.
    pub quote: Option<String>,
}

/// Resolves a comment's anchor via [`resolve_against_history`] and bundles
/// the text at the resolved range.
///
/// Infallible, like [`resolve_against_history`]: any failure to re-load the
/// resolved body degrades to [`Resolution::Unresolved`].
///
/// # Panics
///
/// Never panics.
pub fn resolve_comment(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
    comment: &ReviewComment,
) -> ResolvedComment {
    let resolution = resolve_against_history(kinds, store, project, review, comment);
    let Some(selector) = doc_selector(review, comment) else {
        return ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        };
    };
    let quote = match &resolution {
        Resolution::Original { range, .. } => review.created_commit.as_ref().and_then(|sha| {
            load_body_at(kinds, store, project, selector, sha)
                .ok()
                .and_then(|body| body.get(range.clone()).map(str::to_string))
        }),
        Resolution::Current { range } => load_body_current(kinds, store, project, selector)
            .ok()
            .and_then(|body| body.get(range.clone()).map(str::to_string)),
        Resolution::Unresolved => None,
    };
    match quote {
        Some(q) => ResolvedComment {
            resolution,
            quote: Some(q),
        },
        // Unresolved, or the resolved body vanished between resolution and
        // re-load (or the range no longer slices cleanly): degrade.
        None => ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        },
    }
}

/// Resolves every comment in `review` against history, in comment order.
///
/// One [`resolve_comment`] call per entry in `review.comments`; the result
/// is parallel to that slice and feeds
/// [`review_to_json`](crate::json::review_to_json) and the CLI's human and
/// markdown renderers alike — every consumer performs the same single
/// resolution pass over the same inputs rather than re-deriving it.
///
/// Infallible, like [`resolve_comment`]: comments whose anchors cannot be
/// resolved yield [`Resolution::Unresolved`] entries.
///
/// # Panics
///
/// Never panics.
#[must_use]
pub fn resolve_comments(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
) -> Vec<ResolvedComment> {
    review
        .comments
        .iter()
        .map(|c| resolve_comment(kinds, store, project, review, c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::document::Document;
    use rdm_core::io::{write_phase, write_plan, write_roadmap, write_task};
    use rdm_core::model::{
        Phase, PhaseStatus, Plan, PlanStatus, Priority, ReviewCommentStatus, ReviewState, Roadmap,
        Task, TaskStatus,
    };
    use rdm_core::store::{MemoryStore, Store};

    fn tq(quote: &str, prefix: &str, suffix: &str) -> Anchor {
        Anchor::TextQuote {
            quote: quote.to_string(),
            prefix: prefix.to_string(),
            suffix: suffix.to_string(),
        }
    }

    // -- pure resolve --

    #[test]
    fn resolve_unique_quote_exact() {
        let body = "The quick brown fox jumps over the lazy dog.";
        let range = resolve(body, &tq("brown fox", "quick ", " jumps")).unwrap();
        assert_eq!(&body[range], "brown fox");
    }

    #[test]
    fn resolve_duplicate_quote_disambiguated_by_prefix() {
        let body = "call foo() here, then call foo() there";
        let range = resolve(body, &tq("call foo()", "then ", "")).unwrap();
        assert_eq!(range.start, body.rfind("call foo()").unwrap());
    }

    #[test]
    fn resolve_duplicate_quote_disambiguated_by_suffix() {
        let body = "call foo() here, then call foo() there";
        let range = resolve(body, &tq("call foo()", "", " there")).unwrap();
        assert_eq!(range.start, body.rfind("call foo()").unwrap());
    }

    #[test]
    fn resolve_duplicate_quote_prefix_and_suffix_combined() {
        // Three occurrences of "Q" (offsets 4, 21, 38), scored by summed
        // context agreement against prefix "PPPP" and suffix "SSSS":
        //   #1 (4):  prefix 4 ("PPPP") + suffix 0            = 4
        //   #2 (21): prefix 0          + suffix 4 ("SSSS")   = 4
        //   #3 (38): prefix 3 ("PPP")  + suffix 3 ("SSS")    = 6
        // #3 wins uniquely on the combined score even though neither
        // dimension alone selects it (prefix alone favors #1, suffix alone
        // favors #2).
        let body = "PPPPQnnnn extra1 nnnnQSSSS extra2 zPPPQSSSz extra3";
        let range = resolve(body, &tq("Q", "PPPP", "SSSS")).unwrap();
        assert_eq!(range, 38..39);
        assert_eq!(&body[range], "Q");
    }

    #[test]
    fn resolve_duplicate_no_context_returns_first() {
        let body = "dup text and dup text";
        let range = resolve(body, &tq("dup text", "", "")).unwrap();
        assert_eq!(range, 0.."dup text".len());
    }

    #[test]
    fn resolve_drifted_body_via_fuzzy_bracket() {
        // Anchor captured against: "prefix OLD QUOTE suffix"
        let body = "Some intro. prefix NEW DRIFTED TEXT suffix. Trailing.";
        let range = resolve(body, &tq("OLD QUOTE", "prefix ", " suffix")).unwrap();
        assert_eq!(&body[range], "NEW DRIFTED TEXT");
    }

    #[test]
    fn resolve_fuzzy_prefers_shortest_bracketed_span() {
        // The context pair occurs twice; the second pair brackets a shorter
        // span. Compound drift must not select the document-spanning pair.
        let body = "pre AAAA long long long suf ... pre B suf";
        let range = resolve(body, &tq("GONE", "pre ", " suf")).unwrap();
        assert_eq!(&body[range], "B");
    }

    #[test]
    fn resolve_fuzzy_prefers_non_empty_span_over_coincidental_adjacency() {
        // "presuf" makes the surviving prefix run abut the surviving suffix
        // run — a zero-width span. The genuine drifted span later in the
        // body must win over that coincidental adjacency.
        let body = "intro presuf blah pre DRIFTED suf tail";
        let range = resolve(body, &tq("GONE", "pre", "suf")).unwrap();
        assert_eq!(range, 21..30);
        assert_eq!(&body[range], " DRIFTED ");
    }

    #[test]
    fn resolve_fuzzy_min_context_three_chars_matches() {
        // Only 3 chars of each context side survive — exactly the floor.
        let body = "abc NEW xyz";
        let range = resolve(body, &tq("OLD", "QQQabc", "xyzQQQ")).unwrap();
        assert_eq!(range, 3..8);
        assert_eq!(&body[range], " NEW ");
    }

    #[test]
    fn resolve_fuzzy_min_context_below_floor_returns_none() {
        // Only 2 chars of the prefix survive ("ab") — below the 3-char
        // floor, so the fuzzy fallback refuses even though the suffix is
        // fully present.
        let body = "ab NEW xyz";
        assert_eq!(resolve(body, &tq("OLD", "QQQab", "xyz")), None);
    }

    #[test]
    fn resolve_fuzzy_requires_suffix_context() {
        // The prefix context survives but the suffix context is entirely
        // absent — both sides are required, so no fuzzy match.
        let body = "abc NEW nothing-else";
        assert_eq!(resolve(body, &tq("OLD", "QQQabc", "zzz")), None);
    }

    #[test]
    fn resolve_fuzzy_requires_prefix_context() {
        // Mirror case: the suffix context survives but the prefix context
        // is entirely absent.
        let body = "nothing NEW xyz";
        assert_eq!(resolve(body, &tq("OLD", "qqq", "xyzZZZ")), None);
    }

    #[test]
    fn resolve_quote_deleted_entirely_returns_none() {
        let body = "Completely unrelated content now.";
        assert_eq!(
            resolve(body, &tq("old quote", "old prefix ", " old suffix")),
            None
        );
    }

    #[test]
    fn resolve_absent_quote_no_context_returns_none() {
        let body = "Some body text.";
        assert_eq!(resolve(body, &tq("missing", "", "")), None);
    }

    #[test]
    fn resolve_unknown_anchor_returns_none() {
        let anchor = Anchor::Unknown {
            anchor_type: "heading-path".to_string(),
            raw: serde_json::Value::Null,
        };
        assert_eq!(resolve("any body", &anchor), None);
    }

    #[test]
    fn resolve_empty_quote_returns_none() {
        assert_eq!(resolve("body", &tq("", "pre", "suf")), None);
    }

    #[test]
    fn resolve_multibyte_quote_on_char_boundary() {
        let body = "Café notes: the résumé draft — naïve approach.";
        let range = resolve(body, &tq("résumé", "the ", " draft")).unwrap();
        assert!(body.is_char_boundary(range.start));
        assert!(body.is_char_boundary(range.end));
        assert_eq!(&body[range], "résumé");
    }

    #[test]
    fn resolve_multibyte_fuzzy_bracket_trims_on_char_boundary() {
        // Context is multi-byte and only partially survives, so trimming
        // must walk char boundaries without panicking.
        let body = "…héllo wörld NEW süffix tëxt…";
        // prefix ends with "héllo wörld " (survives partially), suffix
        // starts with " süffix" (survives partially).
        let range = resolve(body, &tq("ÖLD", "gøne héllo wörld ", " süffix gøne")).unwrap();
        assert!(body.is_char_boundary(range.start));
        assert!(body.is_char_boundary(range.end));
        assert_eq!(&body[range], "NEW");
    }

    // -- resolve_against_history --

    fn seed_roadmap(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Roadmap {
                project: "test".to_string(),
                roadmap: "alpha".to_string(),
                title: "Alpha".to_string(),
                phases: vec!["phase-1-one".to_string()],
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: body.to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        write_roadmap(store, "test", "alpha", &doc).unwrap();
    }

    fn seed_phase(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Phase {
                phase: 1,
                title: "One".to_string(),
                status: PhaseStatus::NotStarted,
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: None,
                gate_override: None,
            },
            body: body.to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        write_phase(store, "test", "alpha", "phase-1-one", &doc).unwrap();
    }

    fn seed_task(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Task {
                project: "test".to_string(),
                title: "Fix".to_string(),
                status: TaskStatus::Open,
                priority: Priority::Medium,
                created: chrono::NaiveDate::from_ymd_opt(2026, 7, 1).unwrap(),
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: body.to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        write_task(store, "test", "fix", &doc).unwrap();
    }

    fn seed_plan(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Plan {
                project: "test".to_string(),
                plan: "impl-fix".to_string(),
                title: "Fix implementation plan".to_string(),
                implements: ItemRef::Task {
                    slug: "fix".to_string(),
                },
                supersedes: None,
                status: PlanStatus::Draft,
                created: chrono::NaiveDate::from_ymd_opt(2026, 7, 1).unwrap(),
                updated: chrono::NaiveDate::from_ymd_opt(2026, 7, 1).unwrap(),
            },
            body: body.to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        write_plan(store, "test", "impl-fix", &doc).unwrap();
    }

    fn plan_target() -> ReviewTarget {
        ReviewTarget::Item(ItemRef::Plan {
            slug: "impl-fix".to_string(),
        })
    }

    fn comment(anchor: Option<Anchor>, doc: Option<CommentDoc>) -> ReviewComment {
        ReviewComment {
            anchor_state: None,
            intended_path: None,
            document: None,
            id: 1,
            doc,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor,
            body: "Please reconsider this.".to_string(),
            reply: None,
        }
    }

    fn review(target: ReviewTarget, created_commit: Option<&str>) -> Review {
        Review {
            id: "2026-07-01-1200-abcd".to_string(),
            author: "reviewer".to_string(),
            target,
            state: ReviewState::Submitted,
            verdict: None,
            created: chrono::Utc::now(),
            submitted: None,
            created_commit: created_commit.map(str::to_string),
            implements: None,
            change_branch: None,
            follows: None,
            comments: Vec::new(),
        }
    }

    fn task_target() -> ReviewTarget {
        ReviewTarget::Item(ItemRef::Task {
            slug: "fix".to_string(),
        })
    }

    #[test]
    fn history_resolves_original_not_drifted() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let res =
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        match res {
            Resolution::Original { range, drifted, .. } => {
                assert!(!drifted);
                // Range indexes the historical body, which equals the
                // current body here.
                let body = rdm_core::io::load_task_at(&store, "test", "fix", &sha)
                    .unwrap()
                    .body;
                assert_eq!(&body[range], "quoted span");
            }
            other => panic!("expected Original, got {other:?}"),
        }
    }

    #[test]
    fn history_flags_drift_when_current_changed() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha1 = store.head_sha().unwrap();
        seed_task(&mut store, "intro. the reworded span here. outro.");
        store.commit().unwrap();

        let rev = review(task_target(), Some(&sha1));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Original { range, drifted, .. } => {
                assert!(drifted);
                let orig = rdm_core::io::load_task_at(&store, "test", "fix", &sha1)
                    .unwrap()
                    .body;
                assert_eq!(&orig[range], "quoted span");
            }
            other => panic!("expected Original, got {other:?}"),
        }
    }

    /// A plan-targeted review resolves, drifts, and gives up exactly as a
    /// task-targeted one does — `load_body_at` reads plan history through
    /// `doc_path` with no plan-specific arm of its own.
    #[test]
    fn plan_anchor_reports_resolved_then_drifted() {
        let mut store = MemoryStore::new();
        seed_plan(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha1 = store.head_sha().unwrap();

        let rev = review(plan_target(), Some(&sha1));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);

        // Resolved against the body the reviewer saw, with no drift.
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Original { range, drifted, .. } => {
                assert!(!drifted);
                let body = rdm_core::io::load_plan(&store, "test", "impl-fix")
                    .unwrap()
                    .body;
                assert_eq!(&body[range], "quoted span");
            }
            other => panic!("expected Original, got {other:?}"),
        }

        // Edit the plan body: the same anchor now reports drift.
        seed_plan(&mut store, "intro. the reworded span here. outro.");
        store.commit().unwrap();
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Original { drifted, .. } => assert!(drifted),
            other => panic!("expected Original, got {other:?}"),
        }
    }

    #[test]
    fn plan_anchor_absent_from_every_version_is_unresolved() {
        let mut store = MemoryStore::new();
        seed_plan(&mut store, "nothing matching in here at all.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(plan_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        assert!(matches!(
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c),
            Resolution::Unresolved
        ));
    }

    #[test]
    fn history_falls_back_to_current_on_unknown_sha() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "current body with the quoted span here.");
        store.commit().unwrap();

        let rev = review(task_target(), Some("mem-nope"));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Current { range } => {
                let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
                assert_eq!(&cur[range], "quoted span");
            }
            other => panic!("expected Current, got {other:?}"),
        }
    }

    #[test]
    fn history_unresolved_on_unknown_sha_and_current_miss() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "a body that does not contain the anchor.");
        store.commit().unwrap();

        let rev = review(task_target(), Some("mem-nope"));
        let c = comment(
            Some(tq("vanished quote", "gone prefix ", " gone suffix")),
            None,
        );
        assert_eq!(
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c),
            Resolution::Unresolved
        );
    }

    #[test]
    fn history_falls_back_to_current_on_missing_at_sha() {
        let mut store = MemoryStore::new();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap(); // task not yet created here
        seed_task(&mut store, "now the quoted span here exists.");
        store.commit().unwrap();

        let rev = review(task_target(), Some(&pre));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Current { range } => {
                let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
                assert_eq!(&cur[range], "quoted span");
            }
            other => panic!("expected Current, got {other:?}"),
        }
    }

    #[test]
    fn history_falls_back_to_current_when_created_commit_none() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "the quoted span here.");
        store.commit().unwrap();

        let rev = review(task_target(), None);
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Current { range } => {
                let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
                assert_eq!(&cur[range], "quoted span");
            }
            other => panic!("expected Current, got {other:?}"),
        }
    }

    #[test]
    fn history_drifted_true_when_target_deleted() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        store
            .delete(&rdm_core::paths::task_path("test", "fix"))
            .unwrap();
        store.commit().unwrap();

        // The target is gone from the current state, but the reviewer's
        // span must still resolve from history — flagged as drifted.
        let rev = review(task_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Original { range, drifted, .. } => {
                assert!(drifted);
                let content = store
                    .fetch_body_at(&rdm_core::paths::task_path("test", "fix"), &sha)
                    .unwrap();
                let (_, body) = rdm_core::markdown::split_frontmatter(&content).unwrap();
                assert_eq!(&body[range], "quoted span");
            }
            other => panic!("expected Original, got {other:?}"),
        }
    }

    #[test]
    fn history_unresolved_on_dangling_doc() {
        let mut store = MemoryStore::new();
        seed_roadmap(&mut store, "roadmap body.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            Some(&sha),
        );
        let c = comment(
            Some(tq("anything", "", "")),
            Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "ghost".to_string(),
            }),
        );
        assert_eq!(
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c),
            Resolution::Unresolved
        );
    }

    #[test]
    fn history_unresolved_on_unknown_anchor() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "body.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(
            Some(Anchor::Unknown {
                anchor_type: "heading-path".to_string(),
                raw: serde_json::Value::Null,
            }),
            None,
        );
        assert_eq!(
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c),
            Resolution::Unresolved
        );
    }

    #[test]
    fn history_unresolved_on_whole_document_comment() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "body.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(None, None);
        assert_eq!(
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c),
            Resolution::Unresolved
        );
    }

    #[test]
    fn history_resolves_comment_doc_phase_scope() {
        let mut store = MemoryStore::new();
        seed_roadmap(&mut store, "roadmap body without the quote.");
        seed_phase(&mut store, "phase body: the quoted span here.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            Some(&sha),
        );
        let c = comment(
            Some(tq("quoted span", "the ", " here")),
            Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-1-one".to_string(),
            }),
        );
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Original { range, drifted, .. } => {
                assert!(!drifted);
                let body =
                    rdm_core::io::load_phase_at(&store, "test", "alpha", "phase-1-one", &sha)
                        .unwrap()
                        .body;
                assert_eq!(&body[range], "quoted span");
            }
            other => panic!("expected Original, got {other:?}"),
        }
    }

    #[test]
    fn history_current_fallback_multibyte() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "Café notes: the résumé draft — naïve.");
        store.commit().unwrap();

        let rev = review(task_target(), Some("mem-nope"));
        let c = comment(Some(tq("résumé", "the ", " draft")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Current { range } => {
                let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
                assert!(cur.is_char_boundary(range.start));
                assert!(cur.is_char_boundary(range.end));
                assert_eq!(&cur[range], "résumé");
            }
            other => panic!("expected Current, got {other:?}"),
        }
    }

    // -- current-body placement --

    #[test]
    fn current_range_of_resolved_original_slices_to_the_quote() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let res =
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(res, Resolution::Original { drifted: false, .. }));
        let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
        assert_eq!(&cur[res.current_range().unwrap()], "quoted span");
    }

    #[test]
    fn current_range_of_drifted_original_is_the_fuzzy_bracketed_span() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha1 = store.head_sha().unwrap();
        // Edit the span itself; its prefix/suffix context survives.
        seed_task(
            &mut store,
            "prepended. intro. the reworded span here. outro.",
        );
        store.commit().unwrap();

        let rev = review(task_target(), Some(&sha1));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let res =
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(res, Resolution::Original { drifted: true, .. }));
        let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
        assert_eq!(&cur[res.current_range().unwrap()], "reworded span");
    }

    #[test]
    fn current_range_of_original_on_deleted_target_is_none() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        store
            .delete(&rdm_core::paths::task_path("test", "fix"))
            .unwrap();
        store.commit().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let res =
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(
            res,
            Resolution::Original {
                drifted: true,
                current: None,
                ..
            }
        ));
        assert_eq!(res.current_range(), None);
    }

    #[test]
    fn current_range_of_current_resolution_is_its_range() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "the quoted span here.");
        store.commit().unwrap();

        let rev = review(task_target(), None);
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let res =
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        let Resolution::Current { range } = res.clone() else {
            panic!("expected Current, got {res:?}");
        };
        assert_eq!(res.current_range(), Some(range));
    }

    #[test]
    fn current_range_of_unresolved_whole_document_comment_is_none() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "body.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let resolved = resolve_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            &comment(None, None),
        );
        assert_eq!(resolved.resolution, Resolution::Unresolved);
        assert_eq!(resolved.resolution.current_range(), None);
    }

    // -- derive_text_quote --

    #[test]
    fn derive_unique_quote_captures_context() {
        let body = "The quick brown fox jumps over the lazy dog.";
        let anchor = derive_text_quote(body, "brown fox", None, None).unwrap();
        assert_eq!(
            anchor,
            tq("brown fox", "The quick ", " jumps over the lazy dog.")
        );
    }

    #[test]
    fn derive_caps_context_at_32_chars() {
        let long = "x".repeat(50);
        let body = format!("{long}QUOTE{long}");
        let anchor = derive_text_quote(&body, "QUOTE", None, None).unwrap();
        let Anchor::TextQuote { prefix, suffix, .. } = anchor else {
            panic!("expected TextQuote");
        };
        assert_eq!(prefix.chars().count(), 32);
        assert_eq!(suffix.chars().count(), 32);
    }

    #[test]
    fn derive_near_body_start_takes_shorter_prefix() {
        let body = "abQUOTE and the rest of the line goes on.";
        let anchor = derive_text_quote(body, "QUOTE", None, None).unwrap();
        let Anchor::TextQuote { prefix, .. } = anchor else {
            panic!("expected TextQuote");
        };
        assert_eq!(prefix, "ab");
    }

    #[test]
    fn derive_multibyte_context_on_char_boundaries() {
        // 40 multi-byte chars on each side: the 32-char cap must trim on
        // char boundaries without panicking.
        let side = "é".repeat(40);
        let body = format!("{side}QUOTE{side}");
        let anchor = derive_text_quote(&body, "QUOTE", None, None).unwrap();
        let Anchor::TextQuote { prefix, suffix, .. } = anchor else {
            panic!("expected TextQuote");
        };
        assert_eq!(prefix, "é".repeat(32));
        assert_eq!(suffix, "é".repeat(32));
    }

    #[test]
    fn derive_empty_quote_is_not_found() {
        let err = derive_text_quote("body", "", None, None).unwrap_err();
        assert!(matches!(err, Error::QuoteNotFound { .. }));
    }

    #[test]
    fn derive_absent_quote_not_found_names_commit() {
        let err = derive_text_quote("body text", "missing", None, Some("abc123")).unwrap_err();
        match &err {
            Error::QuoteNotFound { quote, commit } => {
                assert_eq!(quote, "missing");
                assert_eq!(commit.as_deref(), Some("abc123"));
            }
            other => panic!("expected QuoteNotFound, got {other:?}"),
        }
        let msg = err.to_string();
        assert!(msg.contains("abc123"), "must name the commit: {msg}");
        assert!(msg.contains("--at abc123"), "must suggest --at: {msg}");
        assert!(
            msg.contains("may have changed since the review started"),
            "must explain drift: {msg}"
        );
        assert!(
            msg.contains("fresh review"),
            "must suggest a fresh review: {msg}"
        );
    }

    #[test]
    fn derive_absent_quote_without_commit_mentions_current_document() {
        let err = derive_text_quote("body text", "missing", None, None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("current document"), "got: {msg}");
    }

    #[test]
    fn derive_ambiguous_quote_lists_occurrences_and_commit() {
        let body = "call foo() here, then call foo() there";
        let err = derive_text_quote(body, "call foo()", None, Some("beef01")).unwrap_err();
        match &err {
            Error::QuoteAmbiguous {
                quote,
                commit,
                occurrences,
            } => {
                assert_eq!(quote, "call foo()");
                assert_eq!(commit.as_deref(), Some("beef01"));
                assert_eq!(occurrences.len(), 2);
                assert_eq!(occurrences[0].occurrence, 1);
                assert_eq!(occurrences[1].occurrence, 2);
                assert!(occurrences[0].context.contains("[call foo()]"));
            }
            other => panic!("expected QuoteAmbiguous, got {other:?}"),
        }
        let msg = err.to_string();
        assert!(msg.contains("beef01"), "must name the commit: {msg}");
        assert!(msg.contains("--occurrence"), "must suggest fix: {msg}");
        assert!(msg.contains("1:"), "must list positions: {msg}");
        assert!(msg.contains("2:"), "must list positions: {msg}");
    }

    #[test]
    fn derive_occurrence_selects_nth_match() {
        let body = "call foo() here, then call foo() there";
        let anchor =
            derive_text_quote(body, "call foo()", Some(QuoteSelector::Occurrence(2)), None)
                .unwrap();
        let Anchor::TextQuote { prefix, suffix, .. } = anchor else {
            panic!("expected TextQuote");
        };
        assert!(prefix.ends_with("then "), "prefix: {prefix:?}");
        assert_eq!(suffix, " there");
    }

    #[test]
    fn derive_occurrence_out_of_range_errors() {
        let body = "dup and dup";
        let err =
            derive_text_quote(body, "dup", Some(QuoteSelector::Occurrence(3)), None).unwrap_err();
        match &err {
            Error::QuoteOccurrenceOutOfRange {
                occurrence,
                available,
                ..
            } => {
                assert_eq!(*occurrence, 3);
                assert_eq!(*available, 2);
            }
            other => panic!("expected QuoteOccurrenceOutOfRange, got {other:?}"),
        }
        assert!(err.to_string().contains("valid: 1..=2"));
        // Occurrence 0 is also out of range (1-based).
        let err =
            derive_text_quote(body, "dup", Some(QuoteSelector::Occurrence(0)), None).unwrap_err();
        assert!(matches!(err, Error::QuoteOccurrenceOutOfRange { .. }));
    }

    #[test]
    fn derive_occurrence_on_unique_match_allows_one() {
        let body = "only one match here";
        let anchor =
            derive_text_quote(body, "one", Some(QuoteSelector::Occurrence(1)), None).unwrap();
        assert_eq!(anchor, tq("one", "only ", " match here"));
    }

    // -- near-line selection --

    /// The `prefix` of the anchor `NearLine(line)` derives for `quote`.
    fn near_prefix(body: &str, quote: &str, line: u32) -> String {
        match derive_text_quote(body, quote, Some(QuoteSelector::NearLine(line)), None).unwrap() {
            Anchor::TextQuote { prefix, .. } => prefix,
            other => panic!("expected TextQuote, got {other:?}"),
        }
    }

    #[test]
    fn derive_near_line_picks_the_nearest_occurrence() {
        // `Q` on lines 2 and 9.
        let body = "a\nQ\nc\nd\ne\nf\ng\nh\nQ\nj\n";
        assert_eq!(near_prefix(body, "Q", 8), "a\nQ\nc\nd\ne\nf\ng\nh\n");
        assert_eq!(near_prefix(body, "Q", 3), "a\n");
    }

    #[test]
    fn derive_near_line_tie_goes_to_the_earlier() {
        // `Q` on lines 2 and 6; line 4 is two away from both.
        let body = "a\nQ\nc\nd\ne\nQ\n";
        assert_eq!(near_prefix(body, "Q", 4), "a\n");
    }

    #[test]
    fn derive_near_line_on_a_unique_quote_is_ignored() {
        let body = "a\nonly\nc\n";
        assert_eq!(
            derive_text_quote(body, "only", Some(QuoteSelector::NearLine(500)), None).unwrap(),
            derive_text_quote(body, "only", None, None).unwrap()
        );
    }

    #[test]
    fn derive_near_line_past_the_end_and_zero() {
        // `Q` on lines 1, 3 and 5.
        let body = "Q\nb\nQ\nd\nQ\n";
        assert_eq!(near_prefix(body, "Q", 999), "Q\nb\nQ\nd\n");
        assert_eq!(near_prefix(body, "Q", 0), "");
    }

    #[test]
    fn derive_near_line_absent_quote_is_not_found() {
        let err =
            derive_text_quote("a\nb\n", "zzz", Some(QuoteSelector::NearLine(1)), None).unwrap_err();
        assert!(matches!(err, Error::QuoteNotFound { .. }), "got {err:?}");
    }

    #[test]
    fn derive_near_line_uses_the_start_line_of_a_multiline_quote() {
        // "x\ny" starts on lines 1 and 5 and ends on lines 2 and 6. Line 4 is
        // three from the first start and one from the second, so the second
        // wins; were end lines compared, line 4 would tie them (two from each)
        // and the earlier would win instead.
        let body = "x\ny\nm\nn\nx\ny\n";
        assert_eq!(near_prefix(body, "x\ny", 4), "x\ny\nm\nn\n");
        assert_eq!(near_prefix(body, "x\ny", 2), "");
    }

    // -- body_for_comment --

    #[test]
    fn body_for_comment_reads_at_created_commit() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "original body");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        seed_task(&mut store, "edited body");
        store.commit().unwrap();

        let rev = review(task_target(), Some(&sha));
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            None,
        )
        .unwrap();
        assert_eq!(body, "original body\n");
        assert_eq!(at.as_deref(), Some(sha.as_str()));
    }

    #[test]
    fn body_for_comment_falls_back_to_current_on_unknown_sha() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "current body");
        store.commit().unwrap();

        let rev = review(task_target(), Some("mem-nope"));
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            None,
        )
        .unwrap();
        assert_eq!(body, "current body\n");
        assert_eq!(at, None);
    }

    /// The web-selection seam ignores `created_commit` entirely —
    /// contrast [`body_for_comment_reads_at_created_commit`], which pins
    /// to it (the CLI semantics).
    #[test]
    fn current_body_for_comment_ignores_created_commit() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "original body");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        seed_task(&mut store, "edited body");
        store.commit().unwrap();

        let rev = review(task_target(), Some(&sha));
        assert_eq!(
            current_body_for_comment(
                rdm_core::builtin_kinds::builtin(),
                &store,
                "test",
                &rev,
                None
            )
            .unwrap(),
            "edited body\n"
        );
    }

    #[test]
    fn body_for_comment_uses_current_when_no_created_commit() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "current body");
        store.commit().unwrap();

        let rev = review(task_target(), None);
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            None,
        )
        .unwrap();
        assert_eq!(body, "current body\n");
        assert_eq!(at, None);
    }

    #[test]
    fn body_for_comment_doc_scope_reads_phase_body() {
        let mut store = MemoryStore::new();
        seed_roadmap(&mut store, "roadmap body");
        seed_phase(&mut store, "phase body");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            Some(&sha),
        );
        let doc = CommentDoc {
            kind: CommentDocKind::Phase,
            stem: "phase-1-one".to_string(),
        };
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            Some(&doc),
        )
        .unwrap();
        assert_eq!(body, "phase body\n");
        assert_eq!(at.as_deref(), Some(sha.as_str()));
    }

    #[test]
    fn body_for_comment_dangling_target_errors() {
        let mut store = MemoryStore::new();
        store.commit().unwrap();

        let rev = review(task_target(), None);
        let err = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            None,
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::TaskNotFound(_))),
            "got {err:?}"
        );
    }

    // -- resolve_comment --

    #[test]
    fn resolve_comment_bundles_original_quote() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let resolved =
            resolve_comment(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(
            resolved.resolution,
            Resolution::Original { drifted: false, .. }
        ));
        assert_eq!(resolved.quote.as_deref(), Some("quoted span"));
    }

    #[test]
    fn resolve_comment_bundles_drifted_quote_from_history() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        seed_task(&mut store, "intro. the reworded span here. outro.");
        store.commit().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let resolved =
            resolve_comment(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(
            resolved.resolution,
            Resolution::Original { drifted: true, .. }
        ));
        // The bundled quote is the text the reviewer saw (historical body).
        assert_eq!(resolved.quote.as_deref(), Some("quoted span"));
    }

    #[test]
    fn resolve_comment_bundles_current_quote_on_fallback() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "current body with the quoted span here.");
        store.commit().unwrap();

        let rev = review(task_target(), Some("mem-nope"));
        let c = comment(Some(tq("quoted span", "the ", " here")), None);
        let resolved =
            resolve_comment(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(resolved.resolution, Resolution::Current { .. }));
        assert_eq!(resolved.quote.as_deref(), Some("quoted span"));
    }

    #[test]
    fn resolve_comment_unresolved_has_no_quote() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "body.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(task_target(), Some(&sha));
        let c = comment(None, None); // whole-document comment
        let resolved =
            resolve_comment(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert_eq!(resolved.resolution, Resolution::Unresolved);
        assert_eq!(resolved.quote, None);
    }

    // -- resolve_comments (batch pass) --

    #[test]
    fn resolve_comments_preserves_comment_order() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "intro. the quoted span here. outro.");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let mut rev = review(task_target(), Some(&sha));
        let anchored = comment(Some(tq("quoted span", "the ", " here")), None);
        let mut whole_doc = comment(None, None);
        whole_doc.id = 2;
        rev.comments = vec![anchored, whole_doc];

        let resolved = resolve_comments(rdm_core::builtin_kinds::builtin(), &store, "test", &rev);
        assert_eq!(resolved.len(), 2);
        // Parallel to `rev.comments`: the anchored comment first, then the
        // whole-document one.
        assert!(matches!(
            resolved[0].resolution,
            Resolution::Original { drifted: false, .. }
        ));
        assert_eq!(resolved[0].quote.as_deref(), Some("quoted span"));
        assert_eq!(resolved[1].resolution, Resolution::Unresolved);
        assert_eq!(resolved[1].quote, None);
    }

    #[test]
    fn resolve_comments_empty_review_yields_empty_vec() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "body.");
        store.commit().unwrap();

        let rev = review(task_target(), None);
        assert!(
            resolve_comments(rdm_core::builtin_kinds::builtin(), &store, "test", &rev).is_empty()
        );
    }

    // -- line-range anchors --

    fn lr(start: u32, end: u32) -> LineRange {
        LineRange::new(start, end).unwrap()
    }

    fn line_anchor(start_line: u32, end_line: u32, snippet: &str) -> Anchor {
        Anchor::LineRange {
            start_line,
            end_line,
            snippet: snippet.to_string(),
        }
    }

    #[test]
    fn line_range_parses_single_and_ranged_forms() {
        assert_eq!("4".parse::<LineRange>().unwrap(), lr(4, 4));
        assert_eq!("3-5".parse::<LineRange>().unwrap(), lr(3, 5));
        assert_eq!(lr(3, 5).to_string(), "3-5");
        assert_eq!(lr(4, 4).to_string(), "4");
    }

    #[test]
    fn line_range_rejects_malformed_input() {
        for bad in [
            "",
            "0",
            "0-2",
            "5-3",
            "x",
            "3-",
            "-3",
            "3-x",
            " 3",
            "3 - 5",
            "+3",
            "3-5-7",
            "99999999999",
        ] {
            let err = bad.parse::<LineRange>().unwrap_err().to_string();
            assert!(err.contains("line range"), "{bad:?}: {err}");
        }
        assert!(LineRange::new(0, 1).is_err());
        assert!(LineRange::new(2, 1).is_err());
    }

    #[test]
    fn derive_line_range_captures_single_line() {
        let body = "one\ntwo\nthree\n";
        assert_eq!(
            derive_line_range(body, lr(2, 2), None).unwrap(),
            line_anchor(2, 2, "two")
        );
    }

    #[test]
    fn derive_line_range_captures_multi_line_keeping_interior_newlines() {
        let body = "one\r\ntwo\r\nthree\r\nfour\r\n";
        assert_eq!(
            derive_line_range(body, lr(2, 3), None).unwrap(),
            line_anchor(2, 3, "two\r\nthree")
        );
    }

    #[test]
    fn derive_line_range_captures_a_blank_line() {
        let body = "one\n\nthree\n";
        assert_eq!(
            derive_line_range(body, lr(2, 2), None).unwrap(),
            line_anchor(2, 2, "")
        );
    }

    #[test]
    fn derive_line_range_captures_last_line_without_trailing_newline() {
        let body = "one\ntwo";
        assert_eq!(
            derive_line_range(body, lr(1, 2), None).unwrap(),
            line_anchor(1, 2, "one\ntwo")
        );
    }

    #[test]
    fn derive_line_range_captures_multibyte_text() {
        let body = "Café\nrésumé — naïve\nfin";
        assert_eq!(
            derive_line_range(body, lr(2, 2), None).unwrap(),
            line_anchor(2, 2, "résumé — naïve")
        );
    }

    #[test]
    fn derive_line_range_out_of_range_names_line_count_and_commit() {
        let body = "one\ntwo\n";
        let err = derive_line_range(body, lr(2, 50), Some("abc123")).unwrap_err();
        match &err {
            Error::LineRangeOutOfRange {
                start,
                end,
                line_count,
                commit,
            } => {
                assert_eq!((*start, *end, *line_count), (2, 50, 2));
                assert_eq!(commit.as_deref(), Some("abc123"));
            }
            other => panic!("expected LineRangeOutOfRange, got {other:?}"),
        }
        let msg = err.to_string();
        assert!(msg.contains("lines 2-50"), "{msg}");
        assert!(msg.contains("2 line(s)"), "{msg}");
        assert!(msg.contains("abc123"), "{msg}");

        let msg = derive_line_range(body, lr(3, 3), None)
            .unwrap_err()
            .to_string();
        assert!(msg.contains("line 3 out of range"), "{msg}");
        assert!(msg.contains("current document"), "{msg}");
    }

    #[test]
    fn resolve_line_range_requires_same_lines_to_equal_the_snippet() {
        let anchor = line_anchor(2, 3, "two\nthree");
        let body = "one\ntwo\nthree\nfour";
        assert_eq!(&body[resolve(body, &anchor).unwrap()], "two\nthree");
        // Inserting a line above shifts the text; the anchor is not remapped.
        assert_eq!(resolve("zero\none\ntwo\nthree\nfour", &anchor), None);
        // Past the end of a shorter body.
        assert_eq!(resolve("one\ntwo", &anchor), None);
        // Malformed ranges never resolve.
        assert_eq!(resolve(body, &line_anchor(0, 1, "one")), None);
        assert_eq!(resolve(body, &line_anchor(3, 2, "")), None);
    }

    #[test]
    fn history_line_range_unchanged_document_is_original_not_drifted() {
        let mut store = MemoryStore::new();
        seed_plan(&mut store, "# Plan\n\nstep one\nstep two\n");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(plan_target(), Some(&sha));
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            None,
        )
        .unwrap();
        assert_eq!(at.as_deref(), Some(sha.as_str()));
        let anchor = derive_line_range(&body, lr(3, 4), at.as_deref()).unwrap();
        let c = comment(Some(anchor), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Original {
                range,
                drifted,
                current,
            } => {
                assert!(!drifted);
                // Unchanged document: the current placement is the same lines.
                assert_eq!(current, Some(range.clone()));
                assert_eq!(&body[range], "step one\nstep two");
            }
            other => panic!("expected Original, got {other:?}"),
        }
    }

    #[test]
    fn history_line_range_insert_above_drifts_without_remapping() {
        let mut store = MemoryStore::new();
        seed_plan(&mut store, "# Plan\n\nstep one\nstep two\n");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        let rev = review(plan_target(), Some(&sha));
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            None,
        )
        .unwrap();
        let c = comment(
            Some(derive_line_range(&body, lr(3, 3), at.as_deref()).unwrap()),
            None,
        );

        // A line inserted above the range: the same text now sits on line 4,
        // but the anchor still names line 3 and is not followed.
        seed_plan(&mut store, "# Plan\n\ninserted\nstep one\nstep two\n");
        store.commit().unwrap();

        let resolved =
            resolve_comment(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        // Drifted and never remapped: no current placement.
        assert!(matches!(
            resolved.resolution,
            Resolution::Original {
                drifted: true,
                current: None,
                ..
            }
        ));
        assert_eq!(resolved.resolution.current_range(), None);
        assert_eq!(resolved.quote.as_deref(), Some("step one"));
    }

    #[test]
    fn history_line_range_without_history_resolves_current_only_when_lines_match() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "alpha\nbeta\ngamma\n");
        store.commit().unwrap();

        let rev = review(task_target(), None);
        let c = comment(Some(line_anchor(2, 2, "beta")), None);
        match resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c)
        {
            Resolution::Current { range } => {
                let cur = rdm_core::io::load_task(&store, "test", "fix").unwrap().body;
                assert_eq!(&cur[range], "beta");
            }
            other => panic!("expected Current, got {other:?}"),
        }

        seed_task(&mut store, "alpha\nBETA\ngamma\n");
        store.commit().unwrap();
        assert_eq!(
            resolve_against_history(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c),
            Resolution::Unresolved
        );
    }

    #[test]
    fn line_range_doc_phase_scope_captures_from_the_phase_body() {
        let mut store = MemoryStore::new();
        seed_roadmap(&mut store, "roadmap line one\nroadmap line two\n");
        seed_phase(&mut store, "phase line one\nphase line two\n");
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();

        let rev = review(
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            Some(&sha),
        );
        let doc = CommentDoc {
            kind: CommentDocKind::Phase,
            stem: "phase-1-one".to_string(),
        };
        let (body, at) = body_for_comment(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            &rev,
            Some(&doc),
        )
        .unwrap();
        let anchor = derive_line_range(&body, lr(2, 2), at.as_deref()).unwrap();
        assert_eq!(anchor, line_anchor(2, 2, "phase line two"));

        let c = comment(Some(anchor), Some(doc));
        let resolved =
            resolve_comment(rdm_core::builtin_kinds::builtin(), &store, "test", &rev, &c);
        assert!(matches!(
            resolved.resolution,
            Resolution::Original { drifted: false, .. }
        ));
        assert_eq!(resolved.quote.as_deref(), Some("phase line two"));
    }
}
