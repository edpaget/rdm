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

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::OnceLock;

use tree_sitter_language::LanguageFn;

use ::tree_sitter::{Node, Parser, Query, QueryCursor, StreamingIterator, Tree};

use crate::language::{Comment, CommentLine, Language, ParseError, Parsed, RawItem};
use crate::lines::Lines;

/// How many characters of an item's own name are kept. Source text is not
/// trusted, and a name is repeated with every citation the item holds.
const NAME_LENGTH: usize = 200;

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
        ParseError::new(format!(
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

/// `name` on one line, cut to [`NAME_LENGTH`] characters.
fn item_name(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").chars().take(NAME_LENGTH).collect()
}

/// The first line of `tree` with something the grammar does not know.
fn first_error(tree: &Tree) -> Option<u32> {
    let line = |node: Node<'_>| {
        let row = node.start_position().row;
        u32::try_from(row).map_or(u32::MAX, |row| row.saturating_add(1))
    };
    let root = tree.root_node();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        // A file the parser gave up on is one error around everything it
        // could read, so the place is the first one inside.
        if node != root && (node.is_error() || node.is_missing()) {
            return Some(line(node));
        }
        if node.has_error() && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return root.is_error().then(|| line(root));
            }
        }
    }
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
        let mut parser = Parser::new();
        parser
            .set_language(&self.definition.grammar.into())
            .map_err(|err| self.unusable(err))?;
        let tree = parser
            .parse(text, None)
            .ok_or_else(|| self.unusable("the parser gave no tree"))?;

        // Each found thing by its range, as several patterns may match it.
        let mut comments: BTreeMap<(usize, usize), bool> = BTreeMap::new();
        let mut attached: BTreeMap<(usize, usize), ()> = BTreeMap::new();
        let mut items: BTreeMap<(usize, Reverse<usize>), (usize, RawItem)> = BTreeMap::new();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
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
            first_error: first_error(&tree),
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
