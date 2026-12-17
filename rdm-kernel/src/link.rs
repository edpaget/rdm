//! The `rdm:` link grammar: document references (`rdm:<kind>/<id>`, for
//! any kind registered in a [kind registry](crate::kind), and
//! `rdm:<kind>/<id>#<fragment><n>` for one numbered part of a document whose
//! kind makes its parts linkable), code references
//! (`rdm:src/<path>[@<rev>][#L<start>[-L<end>]]`), and commit references
//! (`rdm:src@<sha>`), plus [`extract_links_in`] to find them inside a
//! markdown body.
//!
//! A document reference is checked against a
//! [`KindRegistry`]: its kind must be registered there and its ID must
//! match that kind's ID template. [`parse_in`] and [`extract_links_in`] take
//! the registry. A name the registry [reserves](KindRegistry::reserve) is
//! never a link.
//!
//! This module is the grammar only. What a link resolves to, and which
//! documents link to a target, are answered over the
//! [edge table](crate::edge).

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};

use crate::kind::{DocRef, KindRegistry, SRC};

/// A parsed `rdm:` link destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// A reference to a document of a registered kind.
    Doc(DocRef),
    /// A reference to one numbered part of a document, whose kind declares
    /// what a link names its parts with
    /// ([`Parts::fragment`](crate::kind::Parts::fragment)).
    Part {
        /// The document.
        doc: DocRef,
        /// The kind's fragment, what the link writes before the number.
        fragment: &'static str,
        /// The part's number, never zero.
        part: u32,
    },
    /// A reference to a location in the source repository.
    Code {
        /// Path to the file, relative to the source repository root.
        path: String,
        /// Optional revision (commit SHA, branch, or tag) the path is
        /// resolved against. `None` means the project's configured default
        /// branch.
        rev: Option<String>,
        /// Optional line range within the file: `(start, None)` for a
        /// single line, `(start, Some(end))` for an inclusive range.
        lines: Option<(u32, Option<u32>)>,
    },
    /// A reference to a whole commit in the source repository:
    /// `rdm:src@<sha>`, the path-less rung of the `src` ladder.
    ///
    /// The revision is mandatory and always a 7–64 character hex object
    /// name, written back by `Display` exactly as authored. Unlike
    /// [`Link::Code`] it never falls back to a document's
    /// `containing_commit` — the link *is* the commit.
    Commit {
        /// The commit SHA (abbreviated or full) exactly as written.
        rev: String,
    },
}

impl Link {
    /// The document the link names, itself or one part of it; `None` for a
    /// source path or a commit.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::DocRef;
    /// use rdm_kernel::link::Link;
    ///
    /// let doc = DocRef::new("note", "n1");
    /// let part = Link::Part { doc: doc.clone(), fragment: "r", part: 2 };
    /// assert_eq!(part.doc(), Some(&doc));
    /// assert_eq!(Link::Commit { rev: "abc1234".to_string() }.doc(), None);
    /// ```
    #[must_use]
    pub fn doc(&self) -> Option<&DocRef> {
        match self {
            Link::Doc(doc) | Link::Part { doc, .. } => Some(doc),
            Link::Code { .. } | Link::Commit { .. } => None,
        }
    }

    /// The label of what a document link names: the document's,
    /// `<kind>/<id>`, with `#<fragment><n>` after it for one part; `None`
    /// for a source path or a commit.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::DocRef;
    /// use rdm_kernel::link::Link;
    ///
    /// let doc = DocRef::new("note", "n1");
    /// assert_eq!(Link::Doc(doc.clone()).doc_label().as_deref(), Some("note/n1"));
    /// let part = Link::Part { doc, fragment: "r", part: 2 };
    /// assert_eq!(part.doc_label().as_deref(), Some("note/n1#r2"));
    /// ```
    #[must_use]
    pub fn doc_label(&self) -> Option<String> {
        match self {
            Link::Doc(doc) => Some(doc.label()),
            Link::Part {
                doc,
                fragment,
                part,
            } => Some(format!("{}#{fragment}{part}", doc.label())),
            Link::Code { .. } | Link::Commit { .. } => None,
        }
    }
}

/// Errors returned by [`parse_in`] for a malformed `rdm:` URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkParseError {
    /// The URI did not start with the `rdm:` scheme prefix.
    MissingScheme(String),
    /// The URI's first path segment is neither `src` nor a registered or
    /// reserved kind name.
    UnknownKind {
        /// The full URI that failed to parse.
        uri: String,
        /// The unrecognized first path segment.
        kind: String,
        /// The registered kind names, in registration order.
        known: Vec<String>,
    },
    /// The URI's first path segment is a name the registry reserves: it
    /// names something that is not a linkable document.
    NotLinkable {
        /// The full URI that failed to parse.
        uri: String,
        /// The reserved first path segment.
        kind: String,
        /// What the reserved name stands for, as the registry notes it.
        note: String,
    },
    /// An `rdm:src/` URI had no path after the `src/` prefix.
    EmptyPath(String),
    /// An `rdm:src@<rev>` commit link whose revision is not a plausible
    /// commit object name (7–64 ASCII hex characters) — empty, too short or
    /// long, a branch/tag name, or containing `/`.
    InvalidCommitRev {
        /// The full URI that failed to parse.
        uri: String,
        /// The offending revision text (everything after `src@`).
        rev: String,
    },
    /// An `rdm:src@<rev>` commit link carrying a `#`-fragment — a line
    /// range needs a file, so any fragment on the path-less form is
    /// refused.
    CommitLineRange {
        /// The full URI that failed to parse.
        uri: String,
        /// The offending fragment (the text after `#`).
        fragment: String,
    },
    /// A document reference whose ID does not match its kind's ID
    /// template.
    InvalidDocRef {
        /// The full URI that failed to parse.
        uri: String,
        /// The kind the URI names.
        kind: String,
        /// The shape a reference to that kind takes, `<kind>/<id-shape>`.
        expected: String,
    },
    /// A document reference to a kind with linkable parts whose
    /// `#`-fragment is not one part's, written canonically: the kind's
    /// fragment and a number from 1 with no sign or leading zero.
    InvalidPartFragment {
        /// The full URI that failed to parse.
        uri: String,
        /// The offending fragment (the text after `#`).
        fragment: String,
        /// The shape a fragment takes, such as `c<n>`.
        expected: String,
    },
    /// An `rdm:src/` URI's `#`-fragment was not a valid `L<n>` or
    /// `L<n>-L<n>` line range.
    InvalidLineRange {
        /// The full URI that failed to parse.
        uri: String,
        /// The offending fragment (the text after `#`).
        fragment: String,
    },
    /// An `rdm:src/` URI's line range had its end before its start.
    InvertedLineRange {
        /// The full URI that failed to parse.
        uri: String,
        /// The range's start line.
        start: u32,
        /// The range's end line.
        end: u32,
    },
}

impl std::fmt::Display for LinkParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkParseError::MissingScheme(uri) => {
                write!(f, "'{uri}' is not an rdm: link — missing the rdm: scheme")
            }
            LinkParseError::UnknownKind { uri, kind, known } => {
                write!(f, "unknown link kind '{kind}' in '{uri}' — expected ")?;
                if known.is_empty() {
                    write!(f, "src")
                } else {
                    write!(f, "{}, or src", known.join(", "))
                }
            }
            LinkParseError::NotLinkable { uri, note, .. } => {
                write!(f, "'{uri}' names {note}")
            }
            LinkParseError::EmptyPath(uri) => {
                write!(f, "'{uri}' has an empty src path")
            }
            LinkParseError::InvalidCommitRev { uri, rev } => {
                write!(
                    f,
                    "'{uri}' is not a commit link — rdm:src@<rev> takes a 7–64 character hex commit SHA, got '{rev}' (git rev-parse <rev>); to link a branch or tag tip, link a file with rdm:src/<path>@<rev>"
                )
            }
            LinkParseError::CommitLineRange { uri, fragment } => {
                write!(
                    f,
                    "'{uri}' puts a line range '#{fragment}' on a commit link — a line range needs a file: rdm:src/<path>@<rev>#{fragment}"
                )
            }
            LinkParseError::InvalidDocRef { uri, expected, .. } => {
                write!(f, "invalid item reference in '{uri}': expected {expected}")
            }
            LinkParseError::InvalidPartFragment {
                uri,
                fragment,
                expected,
            } => {
                write!(
                    f,
                    "invalid fragment '#{fragment}' in '{uri}' — expected #{expected}, with <n> a number from 1, or no fragment"
                )
            }
            LinkParseError::InvalidLineRange { uri, fragment } => {
                write!(
                    f,
                    "invalid line range '{fragment}' in '{uri}' — expected L<n> or L<n>-L<n>"
                )
            }
            LinkParseError::InvertedLineRange { uri, start, end } => {
                write!(
                    f,
                    "line range {start}-{end} in '{uri}' is inverted — end must be >= start"
                )
            }
        }
    }
}

impl std::error::Error for LinkParseError {}

/// Parses an `rdm:` URI into a [`Link`], checking a document reference
/// against `registry`.
///
/// Document form: `rdm:<kind>/<id>`, where `<kind>` is registered on
/// `registry` and `<id>` matches its ID template (see
/// [`KindRegistry::doc_ref`]).
///
/// Part form: `rdm:<kind>/<id>#<fragment><n>`, for a kind whose parts are
/// linkable ([`Parts::fragment`](crate::kind::Parts::fragment)). The ID of
/// such a kind ends at the first `#`; for any other kind a `#` is part of
/// the ID.
///
/// Code form: `rdm:src/<path>[@<rev>][#L<start>[-L<end>]]`. The split
/// assumes a source path never itself contains a literal `@` or `#` — the
/// path is everything up to the first of either character.
///
/// Commit form: `rdm:src@<rev>`, where `<rev>` is a 7–64 character hex
/// commit SHA. It takes no `#`-fragment.
///
/// # Errors
///
/// Returns [`LinkParseError::MissingScheme`] if `uri` does not start with
/// `rdm:`, [`LinkParseError::NotLinkable`] if the first path segment is a
/// name `registry` reserves, [`LinkParseError::UnknownKind`] if it is
/// neither `src` nor a registered kind, [`LinkParseError::InvalidDocRef`]
/// if a document form's ID does not match its kind's ID template,
/// [`LinkParseError::InvalidPartFragment`] if the text after a `#` names no
/// part in a kind with linkable parts,
/// [`LinkParseError::EmptyPath`] if a `src` form has no path,
/// [`LinkParseError::InvalidLineRange`] if a `src` form's `#`-fragment is
/// not `L<n>` or `L<n>-L<n>`, or [`LinkParseError::InvertedLineRange`] if
/// the range's end is before its start. A commit form returns
/// [`LinkParseError::CommitLineRange`] if it carries any `#`-fragment, or
/// [`LinkParseError::InvalidCommitRev`] if its revision is not 7–64 hex
/// characters.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::link::{Link, parse_in};
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     hooks: KindHooks::default(),
///     parts: None,
/// }).unwrap();
/// assert_eq!(
///     parse_in(&registry, "rdm:widget/a"),
///     Ok(Link::Doc(DocRef::new("widget", "a")))
/// );
/// assert!(parse_in(&registry, "rdm:widget/a/b").is_err());
/// ```
pub fn parse_in(registry: &KindRegistry, uri: &str) -> Result<Link, LinkParseError> {
    let rest = uri
        .strip_prefix("rdm:")
        .ok_or_else(|| LinkParseError::MissingScheme(uri.to_string()))?;
    // `src@` cannot collide with any other form: every code link has `/`
    // right after `src`, and document kinds are split on `/`.
    if let Some(after) = rest.strip_prefix(SRC).and_then(|r| r.strip_prefix('@')) {
        return parse_commit(uri, after);
    }
    let (kind, remainder) = rest.split_once('/').unwrap_or((rest, ""));
    if kind == SRC {
        return parse_code(uri, remainder);
    }
    if let Some(note) = registry.reserved(kind) {
        return Err(LinkParseError::NotLinkable {
            uri: uri.to_string(),
            kind: kind.to_string(),
            note: note.to_string(),
        });
    }
    let Some(found) = registry.kind(kind) else {
        return Err(LinkParseError::UnknownKind {
            uri: uri.to_string(),
            kind: kind.to_string(),
            known: registry
                .kinds()
                .map(|kind| kind.name().to_string())
                .collect(),
        });
    };
    let linkable = found
        .parts()
        .and_then(|parts| parts.fragment)
        .and_then(|prefix| Some((prefix, remainder.split_once('#')?)));
    let id = linkable.map_or(remainder, |(_, (id, _))| id);
    let doc = registry
        .doc_ref(kind, id)
        .ok_or_else(|| LinkParseError::InvalidDocRef {
            uri: uri.to_string(),
            kind: kind.to_string(),
            expected: format!("{kind}/{}", found.id_shape()),
        })?;
    let Some((prefix, (_, fragment))) = linkable else {
        return Ok(Link::Doc(doc));
    };
    let part = parse_part(prefix, fragment).ok_or_else(|| LinkParseError::InvalidPartFragment {
        uri: uri.to_string(),
        fragment: fragment.to_string(),
        expected: format!("{prefix}<n>"),
    })?;
    Ok(Link::Part {
        doc,
        fragment: prefix,
        part,
    })
}

/// The part number `fragment` (the text after `#`) names: `prefix` and a
/// number from 1, spelled as `Display` spells it, so a parsed link is
/// written back as it was.
fn parse_part(prefix: &str, fragment: &str) -> Option<u32> {
    let digits = fragment.strip_prefix(prefix)?;
    let part: u32 = digits.parse().ok()?;
    (part > 0 && part.to_string() == digits).then_some(part)
}

/// Parses the `<path>[@<rev>][#fragment]` remainder of an `rdm:src/` URI.
fn parse_code(uri: &str, rest: &str) -> Result<Link, LinkParseError> {
    // Path is everything up to the first of `@` or `#`; whichever comes
    // first ends it. Nothing in the grammar escapes either character, so
    // whoever writes a code link into this form must refuse a path
    // carrying either one, which is what keeps this lossless.
    let split_at = rest.find(['@', '#']).unwrap_or(rest.len());
    let path = &rest[..split_at];
    let after_path = &rest[split_at..];

    if path.is_empty() {
        return Err(LinkParseError::EmptyPath(uri.to_string()));
    }

    let (rev, fragment) = if let Some(after_at) = after_path.strip_prefix('@') {
        match after_at.find('#') {
            Some(hash_idx) => (Some(&after_at[..hash_idx]), Some(&after_at[hash_idx + 1..])),
            None => (Some(after_at), None),
        }
    } else if let Some(after_hash) = after_path.strip_prefix('#') {
        (None, Some(after_hash))
    } else {
        (None, None)
    };

    let lines = match fragment {
        Some(fragment) => Some(parse_line_range(uri, fragment)?),
        None => None,
    };

    Ok(Link::Code {
        path: path.to_string(),
        rev: rev.map(str::to_string),
        lines,
    })
}

/// Parses the `<rev>[#fragment]` remainder of an `rdm:src@` commit URI.
///
/// Any fragment is refused first, so a line range on a commit link always
/// reports [`LinkParseError::CommitLineRange`] regardless of the rev.
fn parse_commit(uri: &str, rest: &str) -> Result<Link, LinkParseError> {
    let (rev, fragment) = match rest.split_once('#') {
        Some((rev, fragment)) => (rev, Some(fragment)),
        None => (rest, None),
    };
    if let Some(fragment) = fragment {
        return Err(LinkParseError::CommitLineRange {
            uri: uri.to_string(),
            fragment: fragment.to_string(),
        });
    }
    if !(7..=64).contains(&rev.len()) || !rev.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(LinkParseError::InvalidCommitRev {
            uri: uri.to_string(),
            rev: rev.to_string(),
        });
    }
    Ok(Link::Commit {
        rev: rev.to_string(),
    })
}

/// Parses a `L<n>` or `L<n>-L<n>` line-range fragment (the text after `#`).
fn parse_line_range(uri: &str, fragment: &str) -> Result<(u32, Option<u32>), LinkParseError> {
    let invalid = || LinkParseError::InvalidLineRange {
        uri: uri.to_string(),
        fragment: fragment.to_string(),
    };

    match fragment.split_once('-') {
        None => {
            let start_str = fragment.strip_prefix('L').ok_or_else(invalid)?;
            let start: u32 = start_str.parse().map_err(|_| invalid())?;
            Ok((start, None))
        }
        Some((start_part, end_part)) => {
            let start_str = start_part.strip_prefix('L').ok_or_else(invalid)?;
            let end_str = end_part.strip_prefix('L').ok_or_else(invalid)?;
            let start: u32 = start_str.parse().map_err(|_| invalid())?;
            let end: u32 = end_str.parse().map_err(|_| invalid())?;
            if end < start {
                return Err(LinkParseError::InvertedLineRange {
                    uri: uri.to_string(),
                    start,
                    end,
                });
            }
            Ok((start, Some(end)))
        }
    }
}

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Link::Doc(doc) => write!(f, "rdm:{}", doc.label()),
            Link::Part {
                doc,
                fragment,
                part,
            } => write!(f, "rdm:{}#{fragment}{part}", doc.label()),
            Link::Code { path, rev, lines } => {
                write!(f, "rdm:src/{path}")?;
                if let Some(rev) = rev {
                    write!(f, "@{rev}")?;
                }
                if let Some((start, end)) = lines {
                    write!(f, "#L{start}")?;
                    if let Some(end) = end {
                        write!(f, "-L{end}")?;
                    }
                }
                Ok(())
            }
            Link::Commit { rev } => write!(f, "rdm:src@{rev}"),
        }
    }
}

/// A malformed `rdm:` link destination found while walking a markdown body,
/// kept for a later `link check` feature to surface to the author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDiagnostic {
    /// The byte range of the link (start of the markdown link syntax to its
    /// end) within the body.
    pub range: Range<usize>,
    /// The raw, unparsed `rdm:` destination text.
    pub uri: String,
    /// Why the destination failed to parse.
    pub error: LinkParseError,
}

/// The pulldown-cmark options this module parses markdown bodies with.
///
/// The GFM flags (`ENABLE_TABLES | ENABLE_STRIKETHROUGH |
/// ENABLE_TASKLISTS | ENABLE_GFM`), so a link is found wherever a
/// GFM renderer of the same body would render one.
fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
}

/// Walks a markdown body and finds every `rdm:` link destination, parsing
/// each with [`parse_in`] against `registry`.
///
/// Non-`rdm:` destinations (`https:`, relative paths, etc.) are silently
/// skipped. Destinations inside inline code spans or fenced/indented code
/// blocks are never visited — pulldown-cmark's tokenizer treats that
/// content as literal text and never emits a link event for it, so no
/// separate exclusion logic is needed here.
///
/// Returns successfully-parsed links (with their byte range in `body`) and
/// diagnostics for `rdm:`-prefixed destinations that failed to parse, kept
/// for a later `link check` feature.
#[must_use]
pub fn extract_links_in(
    registry: &KindRegistry,
    body: &str,
) -> (Vec<(Range<usize>, Link)>, Vec<LinkDiagnostic>) {
    let mut links = Vec::new();
    let mut diagnostics = Vec::new();

    let parser = Parser::new_ext(body, markdown_options());
    for (event, range) in parser.into_offset_iter() {
        if let Event::Start(Tag::Link { dest_url, .. }) = event {
            if !dest_url.starts_with("rdm:") {
                continue;
            }
            match parse_in(registry, &dest_url) {
                Ok(link) => links.push((range, link)),
                Err(error) => diagnostics.push(LinkDiagnostic {
                    range,
                    uri: dest_url.to_string(),
                    error,
                }),
            }
        }
    }

    (links, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::{KindHooks, KindSpec, Layout, Parts, Roles};

    const WIDGET: KindSpec = KindSpec {
        name: "widget",
        id: "{widget}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        }],
        aliases: &[],
        roles: Roles {
            title: None,
            status: None,
            searchable: false,
            ref_keys: &[],
            commit: None,
            statuses: &[],
        },
        references: &[],
        view_check: None,
        hooks: KindHooks::NONE,
        parts: None,
    };

    /// A registry of one made-up kind, `widget`, which rdm does not ship:
    /// the grammar of code and commit links does not depend on any kind.
    fn registry() -> KindRegistry {
        let mut registry = KindRegistry::new();
        registry.register(WIDGET).unwrap();
        registry
    }

    /// [`registry`] with a kind `note` whose remarks are linkable as
    /// `#r<n>`, and a kind `memo` whose remarks are not linkable.
    fn registry_with_parts() -> KindRegistry {
        let mut registry = registry();
        for (name, id, template, fragment) in [
            (
                "note",
                "{note}",
                "projects/{project}/notes/{note}.md",
                Some("r"),
            ),
            ("memo", "{memo}", "projects/{project}/memos/{memo}.md", None),
        ] {
            let layouts = vec![Layout {
                name: "active",
                template,
            }];
            registry
                .register(KindSpec {
                    name,
                    id,
                    layouts: layouts.leak(),
                    parts: Some(Parts {
                        field: "remarks",
                        name: "remark",
                        number: "n",
                        body: "text",
                        fragment,
                    }),
                    ..WIDGET
                })
                .unwrap();
        }
        registry
    }

    #[test]
    fn a_part_link_round_trips() {
        let registry = registry_with_parts();
        for (uri, part) in [("rdm:note/n1#r1", 1), ("rdm:note/n1#r12", 12)] {
            let link = parse_in(&registry, uri).unwrap();
            assert_eq!(
                link,
                Link::Part {
                    doc: DocRef::new("note", "n1"),
                    fragment: "r",
                    part,
                }
            );
            assert_eq!(link.to_string(), uri);
            assert_eq!(link.doc(), Some(&DocRef::new("note", "n1")));
        }
        assert_eq!(
            parse_in(&registry, "rdm:note/n1"),
            Ok(Link::Doc(DocRef::new("note", "n1")))
        );
    }

    #[test]
    fn a_fragment_naming_no_part_is_refused() {
        let registry = registry_with_parts();
        for fragment in [
            "",
            "r",
            "r0",
            "r01",
            "r+1",
            "r-1",
            "x3",
            "r1x",
            "r 1",
            "r1#r2",
            "R1",
            "3",
            "r4294967296",
        ] {
            let uri = format!("rdm:note/n1#{fragment}");
            let err = parse_in(&registry, &uri).unwrap_err();
            assert_eq!(
                err,
                LinkParseError::InvalidPartFragment {
                    uri: uri.clone(),
                    fragment: fragment.to_string(),
                    expected: "r<n>".to_string(),
                }
            );
            assert_eq!(
                err.to_string(),
                format!(
                    "invalid fragment '#{fragment}' in '{uri}' — expected #r<n>, with <n> a number from 1, or no fragment"
                )
            );
        }
        // The document is judged first.
        assert!(matches!(
            parse_in(&registry, "rdm:note/#r1"),
            Err(LinkParseError::InvalidDocRef { .. })
        ));
    }

    #[test]
    fn a_hash_is_part_of_the_id_of_a_kind_with_no_linkable_parts() {
        let registry = registry_with_parts();
        for kind in ["widget", "memo"] {
            let uri = format!("rdm:{kind}/a#r1");
            assert_eq!(
                parse_in(&registry, &uri),
                Ok(Link::Doc(DocRef::new(kind, "a#r1")))
            );
        }
    }

    #[test]
    fn parse_code_link_bare_path() {
        let link = parse_in(&registry(), "rdm:src/a/b.rs").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: None,
            }
        );
        assert_eq!(parse_in(&registry(), &link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_code_link_with_rev() {
        let link = parse_in(&registry(), "rdm:src/a/b.rs@abc123").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: None,
            }
        );
        assert_eq!(parse_in(&registry(), &link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_code_link_with_single_line() {
        let link = parse_in(&registry(), "rdm:src/a/b.rs#L5").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: Some((5, None)),
            }
        );
        assert_eq!(parse_in(&registry(), &link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_code_link_with_rev_and_line_range() {
        let link = parse_in(&registry(), "rdm:src/a/b.rs@abc123#L5-L12").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: Some((5, Some(12))),
            }
        );
        assert_eq!(parse_in(&registry(), &link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_rejects_missing_scheme() {
        let err = parse_in(&registry(), "roadmap/auth").unwrap_err();
        assert!(matches!(err, LinkParseError::MissingScheme(_)));
        assert!(err.to_string().contains("roadmap/auth"));
    }

    #[test]
    fn parse_rejects_empty_src_path() {
        let err = parse_in(&registry(), "rdm:src/").unwrap_err();
        assert!(matches!(err, LinkParseError::EmptyPath(_)));
        assert!(err.to_string().contains("rdm:src/"));
    }

    #[test]
    fn parse_rejects_malformed_line_range() {
        for uri in ["rdm:src/a.rs#5", "rdm:src/a.rs#Lx"] {
            let err = parse_in(&registry(), uri).unwrap_err();
            assert!(
                matches!(err, LinkParseError::InvalidLineRange { .. }),
                "expected InvalidLineRange for {uri}, got {err:?}"
            );
            assert!(err.to_string().contains(uri.rsplit('#').next().unwrap()));
        }
    }

    #[test]
    fn parse_rejects_inverted_line_range() {
        let err = parse_in(&registry(), "rdm:src/a.rs#L12-L5").unwrap_err();
        assert!(matches!(
            err,
            LinkParseError::InvertedLineRange {
                start: 12,
                end: 5,
                ..
            }
        ));
        let msg = err.to_string();
        assert!(msg.contains("12"));
        assert!(msg.contains("5"));
        assert!(msg.contains("rdm:src/a.rs#L12-L5"));
    }

    #[test]
    fn extract_links_ignores_https_and_relative_destinations() {
        let body = "[external](https://example.com) and [relative](./other.md)";
        let (links, diagnostics) = extract_links_in(&registry(), body);
        assert!(links.is_empty());
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn extract_links_ignores_code_span_and_fence() {
        let body = "inline `rdm:task/x` code\n\n```\n[link](rdm:task/x)\n```\n";
        let (links, diagnostics) = extract_links_in(&registry(), body);
        assert!(links.is_empty(), "expected no links, got {links:?}");
        assert!(
            diagnostics.is_empty(),
            "expected no diagnostics, got {diagnostics:?}"
        );
    }

    #[test]
    fn extract_links_collects_malformed_rdm_destinations_as_diagnostics() {
        let body = "[bad](rdm:foo/bar)";
        let (links, diagnostics) = extract_links_in(&registry(), body);
        assert!(links.is_empty());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].uri, "rdm:foo/bar");
        assert!(matches!(
            diagnostics[0].error,
            LinkParseError::UnknownKind { .. }
        ));
    }

    #[test]
    fn parse_commit_link_abbrev_and_full() {
        let full = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        for rev in ["a1b2c3d", full] {
            let uri = format!("rdm:src@{rev}");
            let link = parse_in(&registry(), &uri).unwrap();
            assert_eq!(
                link,
                Link::Commit {
                    rev: rev.to_string()
                }
            );
            assert_eq!(link.to_string(), uri);
            assert_eq!(parse_in(&registry(), &link.to_string()).unwrap(), link);
        }
    }

    #[test]
    fn parse_rejects_line_range_on_commit_link() {
        for uri in [
            "rdm:src@a1b2c3d#L5",
            "rdm:src@a1b2c3d#L5-L9",
            "rdm:src@a1b2c3d#bogus",
        ] {
            let err = parse_in(&registry(), uri).unwrap_err();
            assert!(
                matches!(err, LinkParseError::CommitLineRange { .. }),
                "expected CommitLineRange for {uri}, got {err:?}"
            );
            assert!(err.to_string().contains("rdm:src/<path>@"));
        }
    }

    #[test]
    fn parse_rejects_implausible_commit_rev() {
        let too_long = "a".repeat(65);
        let too_long_uri = format!("rdm:src@{too_long}");
        for uri in [
            "rdm:src@",
            "rdm:src@main",
            "rdm:src@abc12",
            "rdm:src@a1b2c3d/x",
            too_long_uri.as_str(),
        ] {
            let err = parse_in(&registry(), uri).unwrap_err();
            assert!(
                matches!(err, LinkParseError::InvalidCommitRev { .. }),
                "expected InvalidCommitRev for {uri}, got {err:?}"
            );
            assert!(err.to_string().contains("rdm:src/<path>@<rev>"));
        }
    }

    #[test]
    fn extract_links_finds_commit_link() {
        let body = "Shipped in [landed](rdm:src@a1b2c3d).";
        let (links, diagnostics) = extract_links_in(&registry(), body);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].1,
            Link::Commit {
                rev: "a1b2c3d".to_string()
            }
        );
    }
}
