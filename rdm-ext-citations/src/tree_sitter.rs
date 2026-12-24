//! [`Grammar`]: a language read through its tree-sitter grammar, described by
//! data alone ([`Definition`]).
//!
//! # The query
//!
//! A definition's query picks a file's comments and items out of its syntax
//! tree, by these captures:
//!
//! | Capture | Marks |
//! |---|---|
//! | `@comment` | a comment |
//! | `@comment.inner` | a comment that documents what is around it; it may be a `@comment` too |
//! | `@attached` | what may stand between a comment and the item it is above, such as an attribute |
//! | `@item.<kind>`, with `@name` | an item of that kind, and its name |
//!
//! Where several patterns match one item, the first in the query names it.
//!
//! # The work on one file
//!
//! Source text is not trusted, and tree-sitter takes time with the square of
//! the size of some texts, such as one of brackets nobody closes. So the steps
//! a file takes are counted, and a file that takes more than its size allows
//! is [`ParseError::TooComplex`]. The steps are those of the parser and of the
//! query, not the time they take, so the answer for a file is the same on
//! every machine.
//!
//! tree-sitter reports its steps to the callbacks given to it, but not all of
//! them. What it leaves out is counted here ([`Budget`]) or avoided
//! ([`LEVELS`]).

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::{ControlFlow, Range};
use std::sync::OnceLock;

use tree_sitter_language::LanguageFn;

use ::tree_sitter::{
    Node, ParseOptions, ParseState, Parser, Point, Query, QueryCursor, QueryCursorOptions,
    QueryCursorState, StreamingIterator, Tree,
};

use crate::language::{Comment, CommentLine, Language, ParseError, Parsed, RawItem};
use crate::lines::Lines;

/// How many characters of an item's own name are kept. Source text is not
/// trusted, and a name is repeated with every citation the item holds.
const NAME_LENGTH: usize = 200;

/// How many steps a file may take for each of its bytes. Of 45,000 Rust files,
/// this repository's and those of the crates one machine had downloaded, none
/// took 20.
const STEPS_PER_BYTE: u64 = 100;

/// How many steps any file may take beside those for its size, so that a few
/// odd lines do not cost a small file its answer.
const STEPS: u64 = 100_000;

/// How many bytes the parser is given at a time. A token can be read again
/// from its start, at worst to the end of the file, and only what the parser
/// asks for anew is counted.
const CHUNK: usize = 1024;

/// How many operations the parser does between two calls of its callback.
const PARSER_CALL: u64 = 100;

/// How many steps the query takes between two calls of its callback, or more:
/// a step goes through every match that is not finished.
const QUERY_CALL: u64 = 1000;

/// How many levels of the syntax tree one run of the query starts its matches
/// in; a deeper tree takes several. A match can wait for more children of a
/// node until the node ends, so in one run over a deep tree their number, and
/// with it the time of each step, would grow with the depth.
const LEVELS: u32 = 64;

/// Everything that makes a language: data, and no code.
#[derive(Clone, Copy)]
pub struct Definition {
    /// The language's name.
    pub name: &'static str,
    /// The file extensions of its files, without the dot.
    pub extensions: &'static [&'static str],
    /// Its tree-sitter grammar.
    pub grammar: LanguageFn,
    /// What picks its comments and items out of a syntax tree: see [the
    /// module](self#the-query).
    pub query: &'static str,
    /// What opens a comment that runs to the end of its line.
    pub line_comments: &'static [&'static str],
    /// What opens and closes any other comment.
    pub block_comments: &'static [(&'static str, &'static str)],
    /// What stands between the parts of a qualified name.
    pub separator: &'static str,
}

/// A language read through its tree-sitter grammar.
///
/// # Examples
///
/// ```
/// use rdm_ext_citations::language::Language;
/// use rdm_ext_citations::tree_sitter::{Definition, Grammar};
///
/// let rust = Grammar::new(Definition {
///     name: "Rust, functions only",
///     extensions: &["rs"],
///     grammar: tree_sitter_rust::LANGUAGE,
///     query: "(line_comment) @comment
///             (function_item name: (_) @name) @item.function",
///     line_comments: &["//"],
///     block_comments: &[],
///     separator: "::",
/// });
/// let parsed = rust.parse("// Says hello.\nfn hello() {}\n").unwrap();
/// assert_eq!(parsed.comments[0].lines[0].text, "Says hello.");
/// assert_eq!(parsed.items[0].name, "hello");
/// ```
pub struct Grammar {
    definition: Definition,
    extensions: Vec<String>,
    /// Compiled when the first file is parsed: every `rdm` command builds the
    /// language, and few parse anything.
    query: OnceLock<Result<Captures, ParseError>>,
}

/// A compiled query and what each of its captures marks.
struct Captures {
    query: Query,
    marks: Vec<Mark>,
}

/// What a capture marks.
enum Mark {
    Comment { inner: bool },
    Attached,
    Item(String),
    Name,
    Nothing,
}

impl Grammar {
    /// The language `definition` describes.
    #[must_use]
    pub fn new(definition: Definition) -> Grammar {
        Grammar {
            extensions: definition
                .extensions
                .iter()
                .map(ToString::to_string)
                .collect(),
            definition,
            query: OnceLock::new(),
        }
    }

    /// `err`, naming the language.
    fn unusable(&self, err: impl std::fmt::Display) -> ParseError {
        ParseError::Unusable(format!(
            "the definition of {} cannot be used: {err}",
            self.definition.name
        ))
    }

    fn captures(&self) -> Result<&Captures, ParseError> {
        self.query
            .get_or_init(|| {
                let query = Query::new(&self.definition.grammar.into(), self.definition.query)
                    .map_err(|err| self.unusable(err))?;
                let marks = query
                    .capture_names()
                    .iter()
                    .map(|name| match *name {
                        "comment" => Mark::Comment { inner: false },
                        "comment.inner" => Mark::Comment { inner: true },
                        "attached" => Mark::Attached,
                        "name" => Mark::Name,
                        other => other
                            .strip_prefix("item.")
                            .map_or(Mark::Nothing, |kind| Mark::Item(kind.to_string())),
                    })
                    .collect();
                Ok(Captures { query, marks })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The syntax tree of `text`. The parser is made for it alone, so one that
    /// was stopped leaves nothing behind for the next file.
    fn tree(&self, text: &str, budget: &Budget) -> Result<Tree, ParseError> {
        let mut parser = Parser::new();
        parser
            .set_language(&self.definition.grammar.into())
            .map_err(|err| self.unusable(err))?;
        // The callback is not called within a token, but the text ends there
        // once the budget does.
        let mut read = |at: usize, _: Point| {
            let end = text.len().min(at + CHUNK);
            let chunk = text.as_bytes().get(at..end).unwrap_or_default();
            match budget.spend(chunk.len() as u64) {
                ControlFlow::Continue(()) => chunk,
                ControlFlow::Break(()) => &[],
            }
        };
        let mut go_on = |_: &ParseState| budget.spend(PARSER_CALL);
        let options = ParseOptions::new().progress_callback(&mut go_on);
        let tree = parser.parse_with_options(&mut read, None, Some(options));
        budget.check()?;
        tree.ok_or_else(|| self.unusable("the parser gave no tree"))
    }

    /// The comment at `range` of `text`.
    fn comment(&self, text: &str, lines: &Lines, range: Range<usize>, inner: bool) -> Written {
        let written = &text[range.clone()];
        let (marker, close, line) = self.marker(written);
        let body = &written[marker.len()..written.len() - close.len()];
        let first = lines.number(range.start);
        let comment = Comment {
            marker: marker.to_string(),
            inner,
            lines: (first..)
                .zip(body.split('\n'))
                .map(|(number, text)| {
                    let text = text.trim();
                    let text = if line {
                        text
                    } else {
                        text.strip_prefix('*').unwrap_or(text).trim_start()
                    };
                    CommentLine {
                        number,
                        text: text.to_string(),
                    }
                })
                .collect(),
            range,
        };
        let before = &text[lines.start(comment.range.start)..comment.range.start];
        Written {
            comment,
            groups: line && before.trim().is_empty(),
        }
    }

    /// What opens and closes the comment `written`, the longest that does,
    /// and whether it is a line comment.
    fn marker(&self, written: &str) -> (&'static str, &'static str, bool) {
        let definition = &self.definition;
        let line = definition
            .line_comments
            .iter()
            .filter(|open| written.starts_with(**open))
            .map(|open| (*open, "", true));
        let block = definition
            .block_comments
            .iter()
            .filter(|(open, close)| {
                written.len() >= open.len() + close.len()
                    && written.starts_with(open)
                    && written.ends_with(close)
            })
            .map(|(open, close)| (*open, *close, false));
        line.chain(block)
            .max_by_key(|(open, _, _)| open.len())
            .unwrap_or(("", "", false))
    }
}

/// The steps the work on one file may still take.
struct Budget(Cell<u64>);

impl Budget {
    fn new(text: &str) -> Budget {
        let size = u64::try_from(text.len()).unwrap_or(u64::MAX);
        Budget(Cell::new(
            size.saturating_mul(STEPS_PER_BYTE).saturating_add(STEPS),
        ))
    }

    /// Takes `steps`, and says whether to go on.
    fn spend(&self, steps: u64) -> ControlFlow<()> {
        self.0.set(self.0.get().saturating_sub(steps));
        if self.0.get() == 0 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    /// Refuses the file once the work was, or should have been, broken off.
    fn check(&self) -> Result<(), ParseError> {
        match self.spend(0) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(ParseError::TooComplex),
        }
    }
}

/// What a walk over a whole syntax tree finds.
struct Walked<'tree> {
    /// The nodes the query is run from: the root and, every [`LEVELS`] levels
    /// below it, those with children.
    from: Vec<Node<'tree>>,
    /// The first line with something the grammar does not know.
    first_error: Option<u32>,
}

/// Walks over `tree`, and spends the steps the query takes there without
/// counting them: for every node it looks for the next named one beside it.
fn walk<'tree>(tree: &'tree Tree, budget: &Budget) -> Result<Walked<'tree>, ParseError> {
    let line = |node: Node<'_>| {
        let row = node.start_position().row;
        u32::try_from(row).map_or(u32::MAX, |row| row.saturating_add(1))
    };
    let root = tree.root_node();
    let mut from = vec![root];
    let mut first_error = None;
    let mut cursor = tree.walk();
    let mut depth: u32 = 0;
    // How many nodes without a name are directly before the next one, on each
    // level from the root to the current node.
    let mut unnamed: Vec<u64> = vec![0];
    loop {
        let node = cursor.node();
        // A file the parser gave up on is one error around everything it
        // could read, so the place is the first one inside.
        if first_error.is_none() && depth > 0 && (node.is_error() || node.is_missing()) {
            first_error = Some(line(node));
        }
        if let Some(before) = unnamed.last_mut() {
            let _ = budget.spend(1 + *before);
            *before = if node.is_named() { 0 } else { *before + 1 };
        }
        budget.check()?;
        if cursor.goto_first_child() {
            if depth > 0 && depth.is_multiple_of(LEVELS) {
                from.push(node);
            }
            depth += 1;
            unnamed.push(0);
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                let whole = || root.is_error().then(|| line(root));
                return Ok(Walked {
                    from,
                    first_error: first_error.or_else(whole),
                });
            }
            depth -= 1;
            unnamed.pop();
        }
    }
}

/// A comment as one node of the syntax tree writes it.
struct Written {
    comment: Comment,
    /// Whether it can be one comment with the line comments next to it: a
    /// line comment alone on its line.
    groups: bool,
}

/// `written` with the line comments of each run as one comment.
fn grouped(written: Vec<Written>) -> Vec<Comment> {
    let mut comments: Vec<Written> = Vec::with_capacity(written.len());
    for next in written {
        if let Some(last) = comments.last_mut()
            && last.groups
            && next.groups
            && last.comment.marker == next.comment.marker
            && last.comment.inner == next.comment.inner
            && last.comment.lines.last().map(|line| line.number + 1)
                == next.comment.lines.first().map(|line| line.number)
        {
            last.comment.range.end = next.comment.range.end;
            last.comment.lines.extend(next.comment.lines);
        } else {
            comments.push(next);
        }
    }
    comments
        .into_iter()
        .map(|written| written.comment)
        .collect()
}

/// `node`'s range in `text`, without white space at its end: a grammar may
/// count the line break after a comment in.
fn trimmed(text: &str, node: Node<'_>) -> Range<usize> {
    let range = node.byte_range();
    let end = range.start + text[range.clone()].trim_end().len();
    range.start..end
}

/// `name` on one line, cut to [`NAME_LENGTH`] characters. No more of it is
/// read: a type an `impl` is for can hold other items, and so be as long as
/// the file.
fn item_name(name: &str) -> String {
    let mut apart = false;
    name.chars()
        .filter_map(|c| {
            // One space for each run of white space.
            let repeated = apart && c.is_whitespace();
            apart = c.is_whitespace();
            (!repeated).then_some(if apart { ' ' } else { c })
        })
        .take(NAME_LENGTH)
        .collect()
}

impl Language for Grammar {
    fn name(&self) -> &str {
        self.definition.name
    }

    fn extensions(&self) -> &[String] {
        &self.extensions
    }

    fn separator(&self) -> &str {
        self.definition.separator
    }

    fn parse(&self, text: &str) -> Result<Parsed, ParseError> {
        let Captures { query, marks } = self.captures()?;
        let budget = Budget::new(text);
        let tree = self.tree(text, &budget)?;
        let Walked { from, first_error } = walk(&tree, &budget)?;

        // Each found thing by its range, as several patterns may match it.
        let mut comments: BTreeMap<(usize, usize), bool> = BTreeMap::new();
        let mut attached: BTreeMap<(usize, usize), ()> = BTreeMap::new();
        let mut items: BTreeMap<(usize, Reverse<usize>), (usize, RawItem)> = BTreeMap::new();
        let mut cursor = QueryCursor::new();
        cursor.set_max_start_depth(Some(LEVELS));
        let mut go_on = |_: &QueryCursorState| budget.spend(QUERY_CALL);
        for node in from {
            let options = QueryCursorOptions::new().progress_callback(&mut go_on);
            let mut matches = cursor.matches_with_options(query, node, text.as_bytes(), options);
            while let Some(found) = matches.next() {
                let mut item = None;
                let mut name = None;
                for capture in found.captures() {
                    let range = trimmed(text, capture.node);
                    match &marks[capture.index as usize] {
                        Mark::Comment { inner } => {
                            *comments.entry((range.start, range.end)).or_default() |= inner;
                        }
                        Mark::Attached => {
                            attached.insert((range.start, range.end), ());
                        }
                        Mark::Item(kind) => item = Some((kind, range)),
                        Mark::Name => name = Some(range),
                        Mark::Nothing => {}
                    }
                }
                if let (Some((kind, range)), Some(name)) = (item, name) {
                    let key = (range.start, Reverse(range.end));
                    let pattern = found.pattern_index;
                    if items.get(&key).is_none_or(|(first, _)| pattern < *first) {
                        let item = RawItem {
                            range,
                            kind: kind.clone(),
                            name: item_name(&text[name]),
                        };
                        items.insert(key, (pattern, item));
                    }
                }
            }
            // A query broken off ends like one that is done.
            budget.check()?;
        }

        let lines = Lines::new(text);
        let written = comments
            .into_iter()
            .map(|((start, end), inner)| self.comment(text, &lines, start..end, inner))
            .collect();
        Ok(Parsed {
            comments: grouped(written),
            items: items.into_values().map(|(_, item)| item).collect(),
            attached: attached
                .into_keys()
                .map(|(start, end)| start..end)
                .collect(),
            first_error,
        })
    }
}

impl std::fmt::Debug for Grammar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Grammar")
            .field(&self.definition.name)
            .finish()
    }
}
