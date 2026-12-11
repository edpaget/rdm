//! The `rdm:` link scheme: document references (`rdm:<kind>/<id>`, for any
//! kind registered in a [kind registry](crate::kind)), code references
//! (`rdm:src/<path>[@<rev>][#L<start>[-L<end>]]`), and commit references
//! (`rdm:src@<sha>`), plus [`extract_links`] to find them inside a markdown
//! body.
//!
//! A document reference is checked against a
//! [`KindRegistry`]: its kind must be registered there and its ID must
//! match that kind's ID template. [`parse_in`] and [`extract_links_in`] take
//! the registry; [`parse`] and [`extract_links`] use the
//! [builtin registry](crate::builtin_kinds::builtin). A name the registry
//! [reserves](KindRegistry::reserve) is never a link.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};
use serde::Serialize;

use crate::kind::{DocRef, KindRegistry, SRC};

/// A parsed `rdm:` link destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// A reference to a document of a registered kind.
    Doc(DocRef),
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

/// Parses an `rdm:` URI into a [`Link`] against the
/// [builtin registry](crate::builtin_kinds::builtin) — [`parse_in`] with
/// that registry.
///
/// # Errors
///
/// See [`parse_in`].
pub fn parse(uri: &str) -> Result<Link, LinkParseError> {
    parse_in(crate::builtin_kinds::builtin(), uri)
}

/// Parses an `rdm:` URI into a [`Link`], checking a document reference
/// against `registry`.
///
/// Document form: `rdm:<kind>/<id>`, where `<kind>` is registered on
/// `registry` and `<id>` matches its ID template (see
/// [`KindRegistry::doc_ref`]).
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
/// use rdm_core::kind::{DocRef, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_core::link::{Link, parse_in};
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
    registry
        .doc_ref(kind, remainder)
        .map(Link::Doc)
        .ok_or_else(|| LinkParseError::InvalidDocRef {
            uri: uri.to_string(),
            kind: kind.to_string(),
            expected: format!("{kind}/{}", found.id_shape()),
        })
}

/// Parses the `<path>[@<rev>][#fragment]` remainder of an `rdm:src/` URI.
fn parse_code(uri: &str, rest: &str) -> Result<Link, LinkParseError> {
    // Path is everything up to the first of `@` or `#`; whichever comes
    // first ends it. Nothing in the grammar escapes either character, so
    // the intake guard is what keeps this lossless:
    // `rdm_core::change::normalize_source_path` refuses a `--path`
    // carrying one, which is the only writer of the anchors
    // `change::permalink_for` renders into this form.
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

/// The outcome of resolving a [`Link`] against a project's store — what a
/// consumer (CLI/server) needs to act on it.
///
/// Produced by [`crate::ops::links::resolve_link`] and its narrower
/// [`crate::ops::links::resolve_item_link`] /
/// [`crate::ops::links::resolve_code_link`] entry points.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Resolved {
    /// A resolved item reference.
    Item {
        /// The document reference that was resolved.
        target: DocRef,
        /// Whether the target currently exists in the store. `false` for a
        /// dangling reference (never an error — see
        /// [`crate::ops::links::resolve_item_link`]'s doc comment).
        exists: bool,
    },
    /// A resolved code reference.
    Code {
        /// Path to the file, relative to the source repository root.
        path: String,
        /// The resolved revision, per the precedence documented on
        /// [`crate::ops::links::resolve_code_link`]. `None` when neither an
        /// explicit `@rev` nor a stamped commit was available (the web URL,
        /// if any, then falls back further to the project's default branch).
        rev: Option<String>,
        /// The line range carried over from the link, unvalidated.
        lines: Option<(u32, Option<u32>)>,
        /// The GitHub-style web URL for this reference, or `None` when the
        /// project has no `source` configured.
        web_url: Option<String>,
    },
    /// A resolved commit reference (`rdm:src@<sha>`).
    Commit {
        /// The commit SHA exactly as the link wrote it.
        rev: String,
        /// The GitHub-style `/commit/<sha>` web URL, or `None` when the
        /// project has no `source` configured.
        web_url: Option<String>,
    },
    /// A link that could not be resolved for a reason other than "the
    /// target doesn't exist" (that case is [`Resolved::Item`] with
    /// `exists: false`): a document reference whose kind the
    /// [builtin registry](crate::builtin_kinds::builtin) does not know, so
    /// it has no path to look for.
    Broken {
        /// Why resolution could not proceed.
        reason: String,
    },
}

/// What `rdm backlinks` searches for references to: a plan item, a commit
/// in the project's source repository, or a source path.
///
/// This is the backlinks target's single home. An item is answered by the
/// store-only [`crate::ops::links::backlinks`]; a commit or a path is a code
/// location, answered by [`crate::ops::links::code_annotations`], which also
/// reads the source repository. The enum stays `#[non_exhaustive]` so a
/// further target kind is not a breaking change for downstream matchers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BacklinkTarget {
    /// A plan-repo document (`roadmap/…`, `phase/…`, `task/…`, `plan/…`).
    Item(DocRef),
    /// A source-repository commit, as named by an `rdm:src@<sha>` link —
    /// abbreviated or full, exactly as the caller wrote it.
    Commit {
        /// The commit SHA as given (7–64 hex characters).
        rev: String,
    },
    /// A source path, optionally at a revision, optionally a line range —
    /// the `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` grammar, reused verbatim.
    ///
    /// A missing `rev` or `lines` means "no narrowing": any revision, and
    /// the whole file.
    Code {
        /// Repo-relative path, normalized by
        /// [`crate::change::normalize_source_path`].
        path: String,
        /// Revision (SHA, branch or tag) to narrow to, as written.
        rev: Option<String>,
        /// Line range to narrow to: `(start, None)` for a single line,
        /// `(start, Some(end))` for an inclusive range.
        lines: Option<(u32, Option<u32>)>,
    },
}

impl From<DocRef> for BacklinkTarget {
    fn from(doc: DocRef) -> Self {
        BacklinkTarget::Item(doc)
    }
}

impl BacklinkTarget {
    /// A human label for the target: [`DocRef::label`] for a document
    /// (`task/<slug>`, …), `src@<rev>` for a commit, and
    /// `src/<path>[@<rev>][#L<a>[-L<b>]]` for a path — each the same
    /// reference syntax `rdm backlinks` accepts.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            BacklinkTarget::Item(doc) => doc.label(),
            BacklinkTarget::Commit { rev } => format!("src@{rev}"),
            BacklinkTarget::Code { path, rev, lines } => {
                let link = Link::Code {
                    path: path.clone(),
                    rev: rev.clone(),
                    lines: *lines,
                }
                .to_string();
                link.strip_prefix("rdm:").unwrap_or(&link).to_string()
            }
        }
    }
}

/// A document that references a [`BacklinkTarget`], found by
/// [`crate::ops::links::backlinks`] or
/// [`crate::ops::links::code_annotations`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ReferringDoc {
    /// A roadmap body.
    Roadmap {
        /// Roadmap slug.
        roadmap: String,
    },
    /// A phase body.
    Phase {
        /// Roadmap the phase belongs to.
        roadmap: String,
        /// Phase file stem.
        stem: String,
    },
    /// A task body.
    Task {
        /// Task slug.
        slug: String,
    },
    /// An implementation-plan body.
    Plan {
        /// Plan slug.
        slug: String,
    },
    /// A review's whole-document summary, or one of its comments.
    Review {
        /// Review id.
        id: String,
        /// Ordinal id of the comment the reference is in, or `None` for the
        /// review's own summary body.
        comment: Option<u32>,
    },
}

/// One reference to a target found while scanning a project for backlinks.
///
/// Ordered (via [`ReferringDoc`]'s derived [`Ord`]) by document kind (roadmap <
/// phase < task < plan < review), then by the document's own identity (slug/id,
/// and comment index within a review), then — as a tiebreaker within the
/// very same document — body links by their byte offset, and frontmatter
/// references after them by field name, so output is deterministic across
/// runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BacklinkEntry {
    /// The document the reference was found in.
    pub document: ReferringDoc,
    /// Where in that document the reference lives, and how it got there.
    pub reference: BacklinkRef,
}

/// The provenance of one reference (a backlink, a code annotation, or a
/// `link check` finding): an `rdm:` link written in a document's markdown
/// body, a structural reference carried in its frontmatter, or a review
/// comment's own anchor.
///
/// Frontmatter references (a plan's `implements`, a change review's
/// `implements`, and a change review's `head`/`base`/`applied_commit`
/// commits) are just as real as body links but have no byte range —
/// modeling them as a variant rather than a synthetic `0..0` range keeps
/// consumers from rendering a meaningless offset. The same holds for
/// [`BacklinkRef::Anchor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "via_kind", rename_all = "kebab-case")]
pub enum BacklinkRef {
    /// An `rdm:` link found in the document's markdown body.
    Body {
        /// The byte range of the link within that body.
        byte_range: Range<usize>,
    },
    /// A reference carried in the document's frontmatter.
    Field {
        /// The frontmatter field name (`"implements"`, or a change review's
        /// `"head"`, `"base"`, or `"applied_commit"`).
        field: &'static str,
        /// The intermediate document this reference was reached *through*,
        /// for a transitive backlink. `None` for a direct one.
        via: Option<DocRef>,
    },
    /// The review comment's own anchor, i.e. its coarsest true target (see
    /// [`crate::comment_target::comment_target`]). Only a code annotation
    /// ([`CodeAnnotation`]) carries it; it is distinct from an `rdm:src`
    /// link written in that comment's body, and both can occur on one
    /// comment as two entries.
    Anchor,
}

impl BacklinkRef {
    /// The byte range of a body link, or `None` for a frontmatter reference
    /// or an anchor.
    #[must_use]
    pub fn byte_range(&self) -> Option<Range<usize>> {
        match self {
            BacklinkRef::Body { byte_range } => Some(byte_range.clone()),
            BacklinkRef::Field { .. } | BacklinkRef::Anchor => None,
        }
    }

    /// A stable sort key within one document: body links order by their
    /// offset and precede frontmatter references, which order by field name
    /// then by the `via` document's label; an anchor comes last.
    #[must_use]
    pub fn sort_key(&self) -> (usize, usize, String, String) {
        match self {
            BacklinkRef::Body { byte_range } => (0, byte_range.start, String::new(), String::new()),
            BacklinkRef::Field { field, via } => (
                1,
                0,
                (*field).to_string(),
                via.as_ref().map(DocRef::label).unwrap_or_default(),
            ),
            BacklinkRef::Anchor => (2, 0, String::new(), String::new()),
        }
    }
}

impl BacklinkEntry {
    /// The byte range of a body link, or `None` for a frontmatter
    /// reference — see [`BacklinkRef::byte_range`].
    #[must_use]
    pub fn byte_range(&self) -> Option<Range<usize>> {
        self.reference.byte_range()
    }

    /// A stable sort key within one document — see
    /// [`BacklinkRef::sort_key`].
    #[must_use]
    pub fn sort_key(&self) -> (usize, usize, String, String) {
        self.reference.sort_key()
    }
}

/// One document or review comment annotating a code location, found by
/// [`crate::ops::links::code_annotations`].
///
/// The level, reason and unverified fields reuse
/// [`crate::comment_target`]'s vocabulary, so a document link and a review
/// comment's anchor are described in the same terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeAnnotation {
    /// The document (or review comment) that annotates the location.
    pub document: ReferringDoc,
    /// Where in that document: a body link ([`BacklinkRef::Body`]), a
    /// change review's structural commit field ([`BacklinkRef::Field`]), or
    /// a review comment's own anchor ([`BacklinkRef::Anchor`]).
    pub reference: BacklinkRef,
    /// The code location it annotates, always a resolvable `rdm:src` link.
    /// A document link carries the revision it resolves at (its own `@rev`,
    /// else its document's stamped commit), or none when it is floating.
    pub link: Link,
    /// How specific the annotation is: [`TargetLevel::Range`],
    /// [`TargetLevel::File`] or [`TargetLevel::Commit`] — never
    /// [`TargetLevel::PlanItem`].
    ///
    /// [`TargetLevel::Range`]: crate::comment_target::TargetLevel::Range
    /// [`TargetLevel::File`]: crate::comment_target::TargetLevel::File
    /// [`TargetLevel::Commit`]: crate::comment_target::TargetLevel::Commit
    /// [`TargetLevel::PlanItem`]: crate::comment_target::TargetLevel::PlanItem
    pub level: crate::comment_target::TargetLevel,
    /// Why a review comment's target is coarser than an intact anchor;
    /// `None` for an intact anchor and for every document link.
    pub reason: Option<crate::comment_target::TargetReason>,
    /// `true` when the comment's rung was chosen fail-open because the
    /// source repository could not say whether its path exists at the head.
    pub unverified: bool,
}

/// The pulldown-cmark options this module parses markdown bodies with.
///
/// Mirrors the GFM flags `rdm-server`'s `markdown` module enables
/// (`ENABLE_TABLES | ENABLE_STRIKETHROUGH | ENABLE_TASKLISTS |
/// ENABLE_GFM`). Duplicated locally rather than shared, since
/// `rdm-server` depends on `rdm-core`, not the reverse.
fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
}

/// Walks a markdown body and finds every `rdm:` link destination, parsing
/// each against the [builtin registry](crate::builtin_kinds::builtin) —
/// [`extract_links_in`] with that registry.
#[must_use]
pub fn extract_links(body: &str) -> (Vec<(Range<usize>, Link)>, Vec<LinkDiagnostic>) {
    extract_links_in(crate::builtin_kinds::builtin(), body)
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

    // --- AC1: item refs parse + Display round-trip ---

    #[test]
    fn parse_roadmap_item_ref() {
        let link = parse("rdm:roadmap/auth").unwrap();
        assert_eq!(link, Link::Doc(DocRef::new("roadmap", "auth")));
    }

    #[test]
    fn parse_phase_item_ref_with_stem() {
        let link = parse("rdm:phase/auth/phase-1-design").unwrap();
        assert_eq!(link, Link::Doc(DocRef::new("phase", "auth/phase-1-design")));
    }

    #[test]
    fn parse_task_item_ref() {
        let link = parse("rdm:task/fix-login").unwrap();
        assert_eq!(link, Link::Doc(DocRef::new("task", "fix-login")));
    }

    #[test]
    fn display_round_trips_item_refs() {
        for uri in [
            "rdm:roadmap/auth",
            "rdm:phase/auth/phase-1-design",
            "rdm:task/fix-login",
        ] {
            let link = parse(uri).unwrap();
            assert_eq!(link.to_string(), uri);
            assert_eq!(parse(&link.to_string()).unwrap(), link);
        }
    }

    // --- AC2: code refs parse + Display round-trip ---

    #[test]
    fn parse_code_link_bare_path() {
        let link = parse("rdm:src/a/b.rs").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: None,
            }
        );
        assert_eq!(parse(&link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_code_link_with_rev() {
        let link = parse("rdm:src/a/b.rs@abc123").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: None,
            }
        );
        assert_eq!(parse(&link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_code_link_with_single_line() {
        let link = parse("rdm:src/a/b.rs#L5").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: Some((5, None)),
            }
        );
        assert_eq!(parse(&link.to_string()).unwrap(), link);
    }

    #[test]
    fn parse_code_link_with_rev_and_line_range() {
        let link = parse("rdm:src/a/b.rs@abc123#L5-L12").unwrap();
        assert_eq!(
            link,
            Link::Code {
                path: "a/b.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: Some((5, Some(12))),
            }
        );
        assert_eq!(parse(&link.to_string()).unwrap(), link);
    }

    // --- AC3: malformed URIs -> matchable errors ---

    #[test]
    fn parse_rejects_missing_scheme() {
        let err = parse("roadmap/auth").unwrap_err();
        assert!(matches!(err, LinkParseError::MissingScheme(_)));
        assert!(err.to_string().contains("roadmap/auth"));
    }

    #[test]
    fn parse_rejects_unknown_kind() {
        let err = parse("rdm:foo/bar").unwrap_err();
        assert!(matches!(err, LinkParseError::UnknownKind { .. }));
        assert_eq!(
            err.to_string(),
            "unknown link kind 'foo' in 'rdm:foo/bar' — expected roadmap, phase, task, plan, review, run, or src"
        );
        let empty = parse_in(&KindRegistry::new(), "rdm:foo/bar").unwrap_err();
        assert_eq!(
            empty.to_string(),
            "unknown link kind 'foo' in 'rdm:foo/bar' — expected src"
        );
    }

    #[test]
    fn parse_rejects_an_id_its_kind_does_not_bind() {
        for (uri, expected) in [
            ("rdm:roadmap/", "roadmap/<roadmap>"),
            ("rdm:roadmap/a/b", "roadmap/<roadmap>"),
            ("rdm:phase/auth", "phase/<roadmap>/<stem>"),
            ("rdm:phase/auth/", "phase/<roadmap>/<stem>"),
            ("rdm:task/a/b", "task/<task>"),
            ("rdm:plan/", "plan/<plan>"),
        ] {
            let err = parse(uri).unwrap_err();
            assert!(
                matches!(&err, LinkParseError::InvalidDocRef { expected: e, .. } if e == expected),
                "{uri}: {err:?}"
            );
            assert_eq!(
                err.to_string(),
                format!("invalid item reference in '{uri}': expected {expected}")
            );
        }
    }

    #[test]
    fn every_builtin_kind_is_linkable() {
        let registry = crate::builtin_kinds::builtin();
        for kind in registry.kinds() {
            let id = kind
                .id_template()
                .split('/')
                .map(|_| "v")
                .collect::<Vec<_>>()
                .join("/");
            let uri = format!("rdm:{}/{id}", kind.name());
            let link = parse(&uri).unwrap();
            assert_eq!(
                link,
                Link::Doc(registry.doc_ref(kind.name(), &id).unwrap()),
                "{uri}"
            );
            assert_eq!(link.to_string(), uri);
        }
    }

    #[test]
    fn a_numeric_phase_stem_stays_syntactic() {
        assert_eq!(
            parse("rdm:phase/a/2").unwrap(),
            Link::Doc(DocRef::new("phase", "a/2"))
        );
    }

    #[test]
    fn parse_rejects_empty_src_path() {
        let err = parse("rdm:src/").unwrap_err();
        assert!(matches!(err, LinkParseError::EmptyPath(_)));
        assert!(err.to_string().contains("rdm:src/"));
    }

    #[test]
    fn parse_rejects_malformed_line_range() {
        for uri in ["rdm:src/a.rs#5", "rdm:src/a.rs#Lx"] {
            let err = parse(uri).unwrap_err();
            assert!(
                matches!(err, LinkParseError::InvalidLineRange { .. }),
                "expected InvalidLineRange for {uri}, got {err:?}"
            );
            assert!(err.to_string().contains(uri.rsplit('#').next().unwrap()));
        }
    }

    #[test]
    fn parse_rejects_inverted_line_range() {
        let err = parse("rdm:src/a.rs#L12-L5").unwrap_err();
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

    // --- AC4: extract_links coverage + exclusions ---

    #[test]
    fn extract_links_in_paragraph() {
        let body = "See [the auth roadmap](rdm:roadmap/auth) for details.";
        let (links, diagnostics) = extract_links(body);
        assert_eq!(links.len(), 1);
        assert!(diagnostics.is_empty());
        assert_eq!(links[0].1, Link::Doc(DocRef::new("roadmap", "auth")));
        assert_eq!(
            &body[links[0].0.clone()],
            "[the auth roadmap](rdm:roadmap/auth)"
        );
    }

    #[test]
    fn extract_links_in_list_item() {
        let body = "- see [fix](rdm:task/fix-login)\n- other item\n";
        let (links, diagnostics) = extract_links(body);
        assert_eq!(links.len(), 1);
        assert!(diagnostics.is_empty());
        assert_eq!(links[0].1, Link::Doc(DocRef::new("task", "fix-login")));
    }

    #[test]
    fn extract_links_in_table_cell() {
        let body = "| item | link |\n| --- | --- |\n| auth | [x](rdm:roadmap/auth) |\n";
        let (links, diagnostics) = extract_links(body);
        assert_eq!(links.len(), 1);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn extract_links_in_review_comment_snippet() {
        let body =
            "Please also see [phase 1](rdm:phase/auth/phase-1-design) before merging.\n\nThanks!";
        let (links, diagnostics) = extract_links(body);
        assert_eq!(links.len(), 1);
        assert!(diagnostics.is_empty());
        assert_eq!(
            links[0].1,
            Link::Doc(DocRef::new("phase", "auth/phase-1-design"))
        );
    }

    #[test]
    fn extract_links_ignores_https_and_relative_destinations() {
        let body = "[external](https://example.com) and [relative](./other.md)";
        let (links, diagnostics) = extract_links(body);
        assert!(links.is_empty());
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn extract_links_ignores_code_span_and_fence() {
        let body = "inline `rdm:task/x` code\n\n```\n[link](rdm:task/x)\n```\n";
        let (links, diagnostics) = extract_links(body);
        assert!(links.is_empty(), "expected no links, got {links:?}");
        assert!(
            diagnostics.is_empty(),
            "expected no diagnostics, got {diagnostics:?}"
        );
    }

    #[test]
    fn extract_links_collects_malformed_rdm_destinations_as_diagnostics() {
        let body = "[bad](rdm:foo/bar)";
        let (links, diagnostics) = extract_links(body);
        assert!(links.is_empty());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].uri, "rdm:foo/bar");
        assert!(matches!(
            diagnostics[0].error,
            LinkParseError::UnknownKind { .. }
        ));
    }

    #[test]
    fn parse_plan_item_ref() {
        let link = parse("rdm:plan/impl-auth-v2").unwrap();
        assert_eq!(link, Link::Doc(DocRef::new("plan", "impl-auth-v2")));
        assert_eq!(link.to_string(), "rdm:plan/impl-auth-v2");
    }

    // --- commit link form: rdm:src@<sha> ---

    #[test]
    fn parse_commit_link_abbrev_and_full() {
        let full = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        for rev in ["a1b2c3d", full] {
            let uri = format!("rdm:src@{rev}");
            let link = parse(&uri).unwrap();
            assert_eq!(
                link,
                Link::Commit {
                    rev: rev.to_string()
                }
            );
            assert_eq!(link.to_string(), uri);
            assert_eq!(parse(&link.to_string()).unwrap(), link);
        }
    }

    #[test]
    fn parse_rejects_line_range_on_commit_link() {
        for uri in [
            "rdm:src@a1b2c3d#L5",
            "rdm:src@a1b2c3d#L5-L9",
            "rdm:src@a1b2c3d#bogus",
        ] {
            let err = parse(uri).unwrap_err();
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
            let err = parse(uri).unwrap_err();
            assert!(
                matches!(err, LinkParseError::InvalidCommitRev { .. }),
                "expected InvalidCommitRev for {uri}, got {err:?}"
            );
            assert!(err.to_string().contains("rdm:src/<path>@<rev>"));
        }
    }

    #[test]
    fn parse_change_still_not_linkable_and_names_commit_form() {
        let err = parse("rdm:change/abc1234").unwrap_err();
        assert!(matches!(err, LinkParseError::NotLinkable { .. }));
        assert_eq!(
            err.to_string(),
            "'rdm:change/abc1234' names a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>"
        );
    }

    #[test]
    fn extract_links_finds_commit_link() {
        let body = "Shipped in [landed](rdm:src@a1b2c3d).";
        let (links, diagnostics) = extract_links(body);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].1,
            Link::Commit {
                rev: "a1b2c3d".to_string()
            }
        );
    }

    // --- BacklinkTarget ---

    #[test]
    fn backlink_target_label_for_item_and_commit() {
        let item: BacklinkTarget = DocRef::new("task", "fix-login").into();
        assert_eq!(item.label(), "task/fix-login");
        let commit = BacklinkTarget::Commit {
            rev: "a1b2c3d".to_string(),
        };
        assert_eq!(commit.label(), "src@a1b2c3d");
        let code = BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: Some("main".to_string()),
            lines: Some((3, Some(4))),
        };
        assert_eq!(code.label(), "src/src/lib.rs@main#L3-L4");
        let bare = BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: None,
            lines: None,
        };
        assert_eq!(bare.label(), "src/src/lib.rs");
    }

    #[test]
    fn an_anchor_reference_has_no_range_and_sorts_after_body_and_field() {
        let body = BacklinkRef::Body { byte_range: 9..20 };
        let field = BacklinkRef::Field {
            field: "head",
            via: None,
        };
        assert_eq!(BacklinkRef::Anchor.byte_range(), None);
        assert!(body.sort_key() < field.sort_key());
        assert!(field.sort_key() < BacklinkRef::Anchor.sort_key());
    }
}
