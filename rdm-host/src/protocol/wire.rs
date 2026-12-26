//! The wire forms of the kernel types the [`Host`](crate::host_api::Host)
//! speaks, and of the host's errors.
//!
//! Every type here is plain serde data. Each kernel type has an `encode`
//! (the kernel value to its wire form) and a `decode` (back); a decode that
//! needs a `&'static str` — an edge's relation, a tag count's kinds, a kind
//! spec's names — takes it from [`intern`], which leaks each distinct
//! string once.
//!
//! What does not cross: a kind's
//! [`view_check`](rdm_kernel::kind::KindSpec::view_check) and
//! [`hooks`](rdm_kernel::kind::KindSpec::hooks), functions, are absent from
//! a registry decoded from the wire, and a
//! [`ViewRefused`](rdm_kernel::Error::ViewRefused) error keeps only its
//! message.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rdm_kernel::edge::{Edge, FieldPath, Locator, PathSegment};
use rdm_kernel::kind::{
    Alias, AliasForm, Backlink, ContributedField, DocRef, KindHooks, KindRegistry, KindSpec,
    Layout, Lifecycle, Parts, ReferenceField, Roles, StatusValue,
};
use rdm_kernel::link::CodeFragment;
use rdm_kernel::query::ListedDoc;
use rdm_kernel::source::{
    LinkedWorktree, ListedFile, ListedKind, SourceCommit, SourceEntry, SourceHistory, SourceListing,
};
use rdm_kernel::store::{DirEntry, DirEntryKind, RelPath, Revision};
use rdm_kernel::tags::TagUse;
use rdm_kernel::{Doc, FrontmatterError, Link, ParseTimestampError, ViewError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::Error;
use crate::event::{EventFailure, EventName};
use crate::extension::ExtensionError;
use crate::history_index::{LastChange, LastChanges};
use crate::schema::Violation;
use crate::workspace::{RepoFacet, RepoRole};

/// Why a wire form could not be decoded.
pub type DecodeError = String;

/// `text`, as a `&'static str`: the same pointer for the same text every
/// time, leaked once.
///
/// The child of an executable extension decodes kernel values whose
/// fields are `&'static str`; the set of distinct strings is bounded by the
/// one registry it is sent, so leaking each once is bounded too. So it is in
/// the host, whose strings are those of its extensions' manifests.
pub fn intern(text: &str) -> &'static str {
    static INTERNED: LazyLock<Mutex<BTreeSet<&'static str>>> =
        LazyLock::new(|| Mutex::new(BTreeSet::new()));
    let mut interned = INTERNED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = interned.get(text) {
        return found;
    }
    let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
    interned.insert(leaked);
    leaked
}

/// `items`, leaked as a `&'static` slice.
fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

// ---------------------------------------------------------------------------
// Documents and references

/// A document reference as `<kind>/<id>`.
#[must_use]
pub fn encode_doc_ref(doc: &DocRef) -> String {
    doc.label()
}

/// `<kind>/<id>` as a document reference, split at the first `/`; the
/// reference is not checked against any registry.
///
/// # Errors
///
/// When `label` has no `/`.
pub fn decode_doc_ref(label: &str) -> Result<DocRef, DecodeError> {
    label
        .split_once('/')
        .map(|(kind, id)| DocRef::new(kind, id))
        .ok_or_else(|| format!("`{label}` is not a document reference `<kind>/<id>`"))
}

/// A document as its source text.
///
/// # Errors
///
/// As [`Doc::render`].
pub fn encode_doc(doc: &Doc) -> rdm_kernel::Result<String> {
    doc.render()
}

/// A document from its source text.
///
/// # Errors
///
/// As [`Doc::parse`].
pub fn decode_doc(text: &str) -> rdm_kernel::Result<Doc> {
    Doc::parse(text)
}

/// A store-relative path from its wire form.
///
/// # Errors
///
/// When it is not a valid [`RelPath`].
pub fn decode_rel_path(path: &str) -> Result<RelPath, DecodeError> {
    RelPath::new(path).map_err(|err| err.to_string())
}

/// A filesystem path as UTF-8 text.
///
/// # Errors
///
/// When the path is not UTF-8.
pub fn encode_path(path: &Path) -> Result<String, DecodeError> {
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| format!("path {} is not UTF-8", path.display()))
}

/// A filesystem path from its wire form.
#[must_use]
pub fn decode_path(path: &str) -> PathBuf {
    PathBuf::from(path)
}

/// One listed document: `{doc, path, tags, text}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireListedDoc {
    /// The document, `<kind>/<id>`.
    pub doc: String,
    /// Where it is stored.
    pub path: String,
    /// Its tags as stored.
    pub tags: Vec<String>,
    /// Its source text.
    pub text: String,
}

impl WireListedDoc {
    /// `listed` in its wire form.
    ///
    /// # Errors
    ///
    /// As [`Doc::render`].
    pub fn encode(listed: &ListedDoc) -> rdm_kernel::Result<WireListedDoc> {
        Ok(WireListedDoc {
            doc: encode_doc_ref(&listed.doc),
            path: listed.path.as_str().to_string(),
            tags: listed.tags.clone(),
            text: encode_doc(&listed.content)?,
        })
    }

    /// The listed document.
    ///
    /// # Errors
    ///
    /// When a field does not decode.
    pub fn decode(self) -> Result<ListedDoc, DecodeError> {
        Ok(ListedDoc {
            doc: decode_doc_ref(&self.doc)?,
            path: decode_rel_path(&self.path)?,
            tags: self.tags,
            content: decode_doc(&self.text).map_err(|err| err.to_string())?,
        })
    }
}

// ---------------------------------------------------------------------------
// Edges

/// A link target: `{doc}`, `{part: {doc, fragment, number}}`, `{code:
/// {path, rev?, lines?}}`, `{code: {path, rev?, heading?}}` or `{commit:
/// {rev}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum WireLink {
    /// A document, `<kind>/<id>`.
    Doc(String),
    /// One numbered part of a document (protocol 0.1.5).
    Part {
        /// The document, `<kind>/<id>`.
        doc: String,
        /// What its kind names a part with, before the number.
        fragment: String,
        /// The part's number, from 1.
        number: u32,
    },
    /// A source path.
    Code {
        /// The path.
        path: String,
        /// The revision it is resolved against, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
        /// The line range, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<WireLines>,
        /// The slug of the heading it names in a markdown file, if any;
        /// never beside `lines` (protocol 0.1.14).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heading: Option<String>,
    },
    /// A whole commit.
    Commit {
        /// Its revision, as written.
        rev: String,
    },
}

/// A line range: `start`, and `end` for a range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireLines {
    /// The first line.
    pub start: u32,
    /// The last line, for a range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u32>,
}

impl WireLink {
    /// `link` in its wire form.
    #[must_use]
    pub fn encode(link: &Link) -> WireLink {
        match link {
            Link::Doc(doc) => WireLink::Doc(encode_doc_ref(doc)),
            Link::Part {
                doc,
                fragment,
                part,
            } => WireLink::Part {
                doc: encode_doc_ref(doc),
                fragment: (*fragment).to_string(),
                number: *part,
            },
            Link::Code {
                path,
                rev,
                fragment,
            } => {
                let (lines, heading) = match fragment {
                    Some(CodeFragment::Lines(start, end)) => (
                        Some(WireLines {
                            start: *start,
                            end: *end,
                        }),
                        None,
                    ),
                    Some(CodeFragment::Heading(heading)) => (None, Some(heading.clone())),
                    None => (None, None),
                };
                WireLink::Code {
                    path: path.clone(),
                    rev: rev.clone(),
                    lines,
                    heading,
                }
            }
            Link::Commit { rev } => WireLink::Commit { rev: rev.clone() },
        }
    }

    /// The link.
    ///
    /// # Errors
    ///
    /// When a document reference does not decode, a part's number is 0, or a
    /// source path carries both lines and a heading.
    pub fn decode(self) -> Result<Link, DecodeError> {
        Ok(match self {
            WireLink::Doc(doc) => Link::Doc(decode_doc_ref(&doc)?),
            WireLink::Part {
                doc,
                fragment,
                number,
            } => {
                if number == 0 {
                    return Err(format!("a link to part 0 of `{doc}`: parts count from 1"));
                }
                Link::Part {
                    doc: decode_doc_ref(&doc)?,
                    fragment: intern(&fragment),
                    part: number,
                }
            }
            WireLink::Code {
                path,
                rev,
                lines,
                heading,
            } => {
                let fragment = match (lines, heading) {
                    (Some(_), Some(_)) => {
                        return Err(format!(
                            "a link to both lines and a heading of `{path}`: it names one of them"
                        ));
                    }
                    (Some(lines), None) => Some(CodeFragment::Lines(lines.start, lines.end)),
                    (None, heading) => heading.map(CodeFragment::Heading),
                };
                Link::Code {
                    path,
                    rev,
                    fragment,
                }
            }
            WireLink::Commit { rev } => Link::Commit { rev },
        })
    }
}

/// Where an edge is written, as `edge.list` reports it: `{in: "body",
/// start, end}`, `{in: "part", part, start, end}` or `{in: "field", path,
/// part?}`, `path` written as [`FieldPath`] displays it.
#[must_use]
pub fn locator_json(locator: &Locator) -> Value {
    match locator {
        Locator::Body { byte_range } => {
            json!({ "in": "body", "start": byte_range.start, "end": byte_range.end })
        }
        Locator::Part { number, byte_range } => json!({
            "in": "part",
            "part": number,
            "start": byte_range.start,
            "end": byte_range.end
        }),
        Locator::Field { path, part } => match part {
            Some(part) => json!({ "in": "field", "path": path.to_string(), "part": part }),
            None => json!({ "in": "field", "path": path.to_string() }),
        },
    }
}

/// A locator on the wire: [`locator_json`]'s form, a field locator also
/// carrying `segments`, its path's keys (strings) and indexes (integers),
/// so a key holding `.` or `[` decodes exactly.
#[must_use]
pub fn encode_locator(locator: &Locator) -> Value {
    let mut value = locator_json(locator);
    if let (Locator::Field { path, .. }, Value::Object(map)) = (locator, &mut value) {
        let segments: Vec<Value> = path
            .segments()
            .iter()
            .map(|segment| match segment {
                PathSegment::Key(key) => json!(key),
                PathSegment::Index(index) => json!(index),
            })
            .collect();
        map.insert("segments".to_string(), Value::Array(segments));
    }
    value
}

/// A locator from its wire form.
///
/// # Errors
///
/// When it is not one of the three forms.
pub fn decode_locator(value: &Value) -> Result<Locator, DecodeError> {
    let bad = || format!("{value} is not an edge locator");
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    let byte = |key: &str| number(key).and_then(|n| usize::try_from(n).ok());
    let part = || number("part").and_then(|n| u32::try_from(n).ok());
    match value.get("in").and_then(Value::as_str) {
        Some("body") => Ok(Locator::Body {
            byte_range: byte("start").ok_or_else(bad)?..byte("end").ok_or_else(bad)?,
        }),
        Some("part") => Ok(Locator::Part {
            number: part().ok_or_else(bad)?,
            byte_range: byte("start").ok_or_else(bad)?..byte("end").ok_or_else(bad)?,
        }),
        Some("field") => {
            let segments = value
                .get("segments")
                .and_then(Value::as_array)
                .ok_or_else(bad)?
                .iter()
                .map(|segment| match segment {
                    Value::String(key) => Ok(PathSegment::Key(key.clone())),
                    Value::Number(n) => n
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .map(PathSegment::Index)
                        .ok_or_else(bad),
                    _ => Err(bad()),
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Locator::Field {
                path: FieldPath::new(segments),
                part: part(),
            })
        }
        _ => Err(bad()),
    }
}

/// One edge: `{source, target, rel, locator}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireEdge {
    /// The source document, `<kind>/<id>`.
    pub source: String,
    /// The target.
    pub target: WireLink,
    /// The relation.
    pub rel: String,
    /// Where the link is written ([`encode_locator`]).
    pub locator: Value,
}

impl WireEdge {
    /// `edge` in its wire form.
    #[must_use]
    pub fn encode(edge: &Edge) -> WireEdge {
        WireEdge {
            source: encode_doc_ref(&edge.source),
            target: WireLink::encode(&edge.target),
            rel: edge.rel.to_string(),
            locator: encode_locator(&edge.locator),
        }
    }

    /// The edge, its relation [`intern`]ed.
    ///
    /// # Errors
    ///
    /// When a field does not decode.
    pub fn decode(self) -> Result<Edge, DecodeError> {
        Ok(Edge {
            source: decode_doc_ref(&self.source)?,
            target: self.target.decode()?,
            rel: intern(&self.rel),
            locator: decode_locator(&self.locator)?,
        })
    }
}

// ---------------------------------------------------------------------------
// Tags, the source repository and the store

/// One tag in use: `{tag, count, by_kind: [[kind, n]]}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTagUse {
    /// The tag.
    pub tag: String,
    /// How many documents carry it.
    pub count: usize,
    /// How many of each kind read do.
    pub by_kind: Vec<(String, usize)>,
}

impl WireTagUse {
    /// `used` in its wire form.
    #[must_use]
    pub fn encode(used: &TagUse) -> WireTagUse {
        WireTagUse {
            tag: used.tag.clone(),
            count: used.count,
            by_kind: used
                .by_kind
                .iter()
                .map(|(kind, n)| ((*kind).to_string(), *n))
                .collect(),
        }
    }

    /// The tag use, its kinds [`intern`]ed.
    #[must_use]
    pub fn decode(self) -> TagUse {
        TagUse {
            tag: self.tag,
            count: self.count,
            by_kind: self
                .by_kind
                .into_iter()
                .map(|(kind, n)| (intern(&kind), n))
                .collect(),
        }
    }
}

/// What a path holds at a revision: `{entry: "rev-missing" |
/// "path-missing" | "tree" | "gitlink"}`, or `{entry: "blob", base64}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entry", rename_all = "kebab-case")]
pub enum WireSourceEntry {
    /// The revision does not resolve.
    RevMissing,
    /// The revision holds no entry at the path.
    PathMissing,
    /// A file, its bytes in standard base64.
    Blob {
        /// The content.
        base64: String,
    },
    /// A directory.
    Tree,
    /// A submodule.
    Gitlink,
}

impl WireSourceEntry {
    /// `entry` in its wire form.
    #[must_use]
    pub fn encode(entry: &SourceEntry) -> WireSourceEntry {
        match entry {
            SourceEntry::RevMissing => WireSourceEntry::RevMissing,
            SourceEntry::PathMissing => WireSourceEntry::PathMissing,
            SourceEntry::Blob(bytes) => WireSourceEntry::Blob {
                base64: BASE64.encode(bytes),
            },
            SourceEntry::Tree => WireSourceEntry::Tree,
            SourceEntry::Gitlink => WireSourceEntry::Gitlink,
        }
    }

    /// The entry.
    ///
    /// # Errors
    ///
    /// When a blob's content is not base64.
    pub fn decode(self) -> Result<SourceEntry, DecodeError> {
        Ok(match self {
            WireSourceEntry::RevMissing => SourceEntry::RevMissing,
            WireSourceEntry::PathMissing => SourceEntry::PathMissing,
            WireSourceEntry::Blob { base64 } => {
                SourceEntry::Blob(BASE64.decode(base64).map_err(|err| err.to_string())?)
            }
            WireSourceEntry::Tree => SourceEntry::Tree,
            WireSourceEntry::Gitlink => SourceEntry::Gitlink,
        })
    }
}

/// What a listed entry is: `file`, `symlink` or `gitlink`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WireListedKind {
    /// A regular file.
    File,
    /// A symbolic link.
    Symlink,
    /// A submodule.
    Gitlink,
}

/// One entry of a listing: `{path, kind, id?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireListedFile {
    /// The path, from the repository root.
    pub path: String,
    /// What it is.
    pub kind: WireListedKind,
    /// What names its content; absent when the repository does not say
    /// (protocol 0.1.15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// What is beneath a directory at a revision: `{listing: "rev-missing" |
/// "path-missing" | "not-a-directory"}`, or `{listing: "files", files:
/// [{path, kind, id?}]}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "listing", rename_all = "kebab-case")]
pub enum WireSourceListing {
    /// The revision does not resolve.
    RevMissing,
    /// The revision holds nothing at the path.
    PathMissing,
    /// The path names a file, a symlink or a submodule.
    NotADirectory,
    /// Every file beneath the directory.
    Files {
        /// The entries, in path order.
        files: Vec<WireListedFile>,
    },
}

impl WireSourceListing {
    /// `listing` in its wire form.
    #[must_use]
    pub fn encode(listing: &SourceListing) -> WireSourceListing {
        match listing {
            SourceListing::RevMissing => WireSourceListing::RevMissing,
            SourceListing::PathMissing => WireSourceListing::PathMissing,
            SourceListing::NotADirectory => WireSourceListing::NotADirectory,
            SourceListing::Files(files) => WireSourceListing::Files {
                files: files
                    .iter()
                    .map(|file| WireListedFile {
                        path: file.path.clone(),
                        kind: match file.kind {
                            ListedKind::File => WireListedKind::File,
                            ListedKind::Symlink => WireListedKind::Symlink,
                            ListedKind::Gitlink => WireListedKind::Gitlink,
                        },
                        id: file.id.clone(),
                    })
                    .collect(),
            },
        }
    }

    /// The listing.
    #[must_use]
    pub fn decode(self) -> SourceListing {
        match self {
            WireSourceListing::RevMissing => SourceListing::RevMissing,
            WireSourceListing::PathMissing => SourceListing::PathMissing,
            WireSourceListing::NotADirectory => SourceListing::NotADirectory,
            WireSourceListing::Files { files } => SourceListing::Files(
                files
                    .into_iter()
                    .map(|file| ListedFile {
                        path: file.path,
                        kind: match file.kind {
                            WireListedKind::File => ListedKind::File,
                            WireListedKind::Symlink => ListedKind::Symlink,
                            WireListedKind::Gitlink => ListedKind::Gitlink,
                        },
                        id: file.id,
                    })
                    .collect(),
            ),
        }
    }
}

/// One commit of a history: `{id, paths}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSourceCommit {
    /// Its full ID.
    pub id: String,
    /// The paths it changed, from the repository root.
    pub paths: Vec<String>,
}

/// What the commits before a revision changed (protocol 0.1.16): `{history:
/// "rev-missing" | "incomplete"}`, or `{history: "commits", commits: [{id,
/// paths}]}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "history", rename_all = "kebab-case")]
pub enum WireSourceHistory {
    /// The revision does not resolve.
    RevMissing,
    /// The repository lacks a part of the history that was asked for.
    Incomplete,
    /// Every commit that changed something.
    Commits {
        /// The commits, the newest first.
        commits: Vec<WireSourceCommit>,
    },
}

impl WireSourceHistory {
    /// `history` in its wire form.
    #[must_use]
    pub fn encode(history: SourceHistory) -> WireSourceHistory {
        match history {
            SourceHistory::RevMissing => WireSourceHistory::RevMissing,
            SourceHistory::Incomplete => WireSourceHistory::Incomplete,
            SourceHistory::Commits(commits) => WireSourceHistory::Commits {
                commits: commits
                    .into_iter()
                    .map(|SourceCommit { id, paths }| WireSourceCommit { id, paths })
                    .collect(),
            },
        }
    }

    /// The history.
    #[must_use]
    pub fn decode(self) -> SourceHistory {
        match self {
            WireSourceHistory::RevMissing => SourceHistory::RevMissing,
            WireSourceHistory::Incomplete => SourceHistory::Incomplete,
            WireSourceHistory::Commits { commits } => SourceHistory::Commits(
                commits
                    .into_iter()
                    .map(|WireSourceCommit { id, paths }| SourceCommit { id, paths })
                    .collect(),
            ),
        }
    }
}

/// One linked worktree: `{key, branch, path}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireLinkedWorktree {
    /// Its registration key.
    pub key: String,
    /// Its branch.
    pub branch: String,
    /// Where it is checked out.
    pub path: String,
}

impl WireLinkedWorktree {
    /// `worktree` in its wire form.
    ///
    /// # Errors
    ///
    /// When its path is not UTF-8.
    pub fn encode(worktree: &LinkedWorktree) -> Result<WireLinkedWorktree, DecodeError> {
        Ok(WireLinkedWorktree {
            key: worktree.key.clone(),
            branch: worktree.branch.clone(),
            path: encode_path(&worktree.path)?,
        })
    }

    /// The worktree.
    #[must_use]
    pub fn decode(self) -> LinkedWorktree {
        LinkedWorktree {
            key: self.key,
            branch: self.branch,
            path: decode_path(&self.path),
        }
    }
}

/// One directory entry: `{name, kind: "file" | "dir"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireDirEntry {
    /// Its name.
    pub name: String,
    /// `file` or `dir`.
    pub kind: WireDirEntryKind,
}

/// A directory entry's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WireDirEntryKind {
    /// A file.
    File,
    /// A directory.
    Dir,
}

impl WireDirEntry {
    /// `entry` in its wire form.
    #[must_use]
    pub fn encode(entry: &DirEntry) -> WireDirEntry {
        WireDirEntry {
            name: entry.name.clone(),
            kind: match entry.kind {
                DirEntryKind::File => WireDirEntryKind::File,
                DirEntryKind::Dir => WireDirEntryKind::Dir,
            },
        }
    }

    /// The entry.
    #[must_use]
    pub fn decode(self) -> DirEntry {
        DirEntry {
            name: self.name,
            kind: match self.kind {
                WireDirEntryKind::File => DirEntryKind::File,
                WireDirEntryKind::Dir => DirEntryKind::Dir,
            },
        }
    }
}

/// One revision: `{sha, committed_at, summary}`, `committed_at` in RFC
/// 3339.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRevision {
    /// Its id.
    pub sha: String,
    /// When it was committed, RFC 3339.
    pub committed_at: String,
    /// Its summary.
    pub summary: String,
}

impl WireRevision {
    /// `revision` in its wire form.
    #[must_use]
    pub fn encode(revision: &Revision) -> WireRevision {
        WireRevision {
            sha: revision.sha.clone(),
            committed_at: revision.committed_at.to_numeric_offset_string(),
            summary: revision.summary.clone(),
        }
    }

    /// The revision.
    ///
    /// # Errors
    ///
    /// When `committed_at` is not RFC 3339.
    pub fn decode(self) -> Result<Revision, DecodeError> {
        Ok(Revision {
            sha: self.sha,
            committed_at: self
                .committed_at
                .parse()
                .map_err(|err: ParseTimestampError| err.to_string())?,
            summary: self.summary,
        })
    }
}

/// What `host/last-changes` answers: `{state: "not-indexed"}`, `{state:
/// "reading"}`, or `{state: "known", docs: [{commit?, uncommitted}]}`, one for
/// each document asked, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum WireLastChanges {
    /// The host keeps no index of the history.
    NotIndexed,
    /// The host is still reading the history.
    Reading,
    /// The answers.
    Known {
        /// One for each document asked, in order.
        docs: Vec<WireLastChange>,
    },
}

/// The last change of one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireLastChange {
    /// The last commit that changed it, absent when none did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<WireRevision>,
    /// Whether it has changes that are not committed.
    pub uncommitted: bool,
}

impl WireLastChanges {
    /// `changes` in its wire form.
    #[must_use]
    pub fn encode(changes: &LastChanges) -> WireLastChanges {
        match changes {
            LastChanges::NotIndexed => WireLastChanges::NotIndexed,
            LastChanges::Reading => WireLastChanges::Reading,
            LastChanges::Known(changes) => WireLastChanges::Known {
                docs: changes
                    .iter()
                    .map(|change| WireLastChange {
                        commit: change.commit.as_ref().map(WireRevision::encode),
                        uncommitted: change.uncommitted,
                    })
                    .collect(),
            },
        }
    }

    /// The answer.
    ///
    /// # Errors
    ///
    /// When a commit's time is not RFC 3339.
    pub fn decode(self) -> Result<LastChanges, DecodeError> {
        Ok(match self {
            WireLastChanges::NotIndexed => LastChanges::NotIndexed,
            WireLastChanges::Reading => LastChanges::Reading,
            WireLastChanges::Known { docs } => LastChanges::Known(
                docs.into_iter()
                    .map(|change| {
                        Ok(LastChange {
                            commit: change.commit.map(WireRevision::decode).transpose()?,
                            uncommitted: change.uncommitted,
                        })
                    })
                    .collect::<Result<_, DecodeError>>()?,
            ),
        })
    }
}

// ---------------------------------------------------------------------------
// The registry

/// The kind registry: its kinds in registration order, and its reserved
/// names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRegistry {
    /// The kinds.
    pub kinds: Vec<WireKind>,
    /// The names reserved against registration, with their notes.
    #[serde(default)]
    pub reserved: Vec<WireReserved>,
}

/// A reserved kind name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireReserved {
    /// The name.
    pub name: String,
    /// What it stands for.
    pub note: String,
}

/// One kind's spec: `{name, id, layouts, aliases, roles, references,
/// parts?, contributed?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireKind {
    /// The kind's name.
    pub name: String,
    /// The ID template.
    pub id: String,
    /// The layouts, `{name, template}`, in declaration order.
    pub layouts: Vec<WireLayout>,
    /// The aliases.
    #[serde(default)]
    pub aliases: Vec<WireAlias>,
    /// The presentation roles.
    #[serde(default)]
    pub roles: WireRoles,
    /// The reference fields.
    #[serde(default)]
    pub references: Vec<WireReference>,
    /// The numbered sub-documents, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<WireParts>,
    /// The fields extensions contribute to the kind (protocol 0.1.10);
    /// absent from the encoding when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contributed: Vec<WireContributedField>,
}

/// A field an extension contributes to a kind: `{extension, field, rel?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireContributedField {
    /// The extension contributing it.
    pub extension: String,
    /// The frontmatter key.
    pub field: String,
    /// The relation of its links; absent unless it is a reference field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
}

/// A layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireLayout {
    /// Its name.
    pub name: String,
    /// Its path template.
    pub template: String,
}

/// An alias: `{var, form: "u32", field}` or `{var, form:
/// "numbered-prefix", prefix}`. The `numbered-prefix` form is protocol
/// 0.1.4's; a 0.1.3 peer knows only `u32`, with `field` required, so it
/// cannot decode a registry declaring the other form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireAlias {
    /// The ID variable.
    pub var: String,
    /// The spellings it accepts: `u32` or `numbered-prefix`.
    pub form: String,
    /// The frontmatter field of a `u32` alias; required for that form
    /// only, and absent from the other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The prefix of a `numbered-prefix` alias (protocol 0.1.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

/// Presentation roles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRoles {
    /// The title field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The status field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Whether the kind is searched.
    #[serde(default)]
    pub searchable: bool,
    /// The keys a reference spells the ID variables under; empty for their
    /// own names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ref_keys: Vec<String>,
    /// The stamped-commit field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The status values the kind declares, each with its lifecycle stage
    /// (protocol 0.1.6); empty, and absent from the encoding, when it
    /// declares none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statuses: Vec<WireStatusValue>,
}

/// One declared status value and its lifecycle stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireStatusValue {
    /// The value as the status field stores it.
    pub value: String,
    /// Its stage, spelled kebab-case (`pending`, `in-progress`, ...).
    pub stage: Lifecycle,
}

/// A reference field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireReference {
    /// The frontmatter key.
    pub field: String,
    /// The relation.
    pub rel: String,
    /// The relative template.
    pub relative: String,
    /// How its entries show in backlinks: `hidden`, `waypoint` or
    /// `onward`.
    #[serde(default = "hidden", skip_serializing_if = "is_hidden")]
    pub backlinks: String,
    /// Whether respelling an entry as a link raises the links floor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub link_floor: bool,
}

/// [`WireReference::backlinks`]' default.
fn hidden() -> String {
    "hidden".to_string()
}

/// Whether `backlinks` is the default, `hidden`.
fn is_hidden(backlinks: &str) -> bool {
    backlinks == "hidden"
}

/// Numbered sub-documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireParts {
    /// The list field.
    pub field: String,
    /// What one part is called; absent, the list field's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The number key.
    pub number: String,
    /// The body key.
    pub body: String,
    /// What a link names one part with (protocol 0.1.5); absent when parts
    /// are not linkable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragment: Option<String>,
}

impl WireRegistry {
    /// `registry` in its wire form. View checks and hooks do not cross.
    #[must_use]
    pub fn encode(registry: &KindRegistry) -> WireRegistry {
        WireRegistry {
            kinds: registry
                .kinds()
                .map(|kind| WireKind {
                    contributed: kind
                        .contributed()
                        .iter()
                        .map(|field| WireContributedField {
                            extension: field.extension.to_string(),
                            field: field.field.to_string(),
                            rel: field.rel.map(str::to_string),
                        })
                        .collect(),
                    ..WireKind::encode(kind.spec())
                })
                .collect(),
            reserved: registry
                .reservations()
                .map(|(name, note)| WireReserved {
                    name: name.to_string(),
                    note: note.to_string(),
                })
                .collect(),
        }
    }

    /// The registry, its strings [`intern`]ed and its slices leaked: done
    /// once per process.
    ///
    /// # Errors
    ///
    /// When a kind does not register, a contributed field cannot be added to
    /// it, or a name does not reserve.
    pub fn decode(self) -> Result<KindRegistry, DecodeError> {
        let mut registry = KindRegistry::new();
        for mut kind in self.kinds {
            let contributed = std::mem::take(&mut kind.contributed);
            let spec = kind.decode()?;
            registry
                .register(spec)
                .map_err(|err| format!("kind `{}` does not register: {err}", spec.name))?;
            for field in contributed {
                let added = ContributedField {
                    extension: intern(&field.extension),
                    field: intern(&field.field),
                    rel: field.rel.as_deref().map(intern),
                };
                registry
                    .contribute(spec.name, added)
                    .map_err(|err| format!("field `{}` is not contributed: {err}", field.field))?;
            }
        }
        for reserved in self.reserved {
            registry
                .reserve(intern(&reserved.name), intern(&reserved.note))
                .map_err(|err| format!("`{}` does not reserve: {err}", reserved.name))?;
        }
        Ok(registry)
    }
}

impl WireKind {
    /// `spec` in its wire form, with no contributed field: they are the
    /// registry's ([`WireRegistry::encode`]), not the spec's.
    #[must_use]
    pub fn encode(spec: &KindSpec) -> WireKind {
        WireKind {
            contributed: Vec::new(),
            name: spec.name.to_string(),
            id: spec.id.to_string(),
            layouts: spec
                .layouts
                .iter()
                .map(|layout| WireLayout {
                    name: layout.name.to_string(),
                    template: layout.template.to_string(),
                })
                .collect(),
            aliases: spec
                .aliases
                .iter()
                .map(|alias| {
                    let var = alias.var.to_string();
                    match alias.form {
                        AliasForm::U32 { field } => WireAlias {
                            var,
                            form: "u32".to_string(),
                            field: Some(field.to_string()),
                            prefix: None,
                        },
                        AliasForm::NumberedPrefix { prefix } => WireAlias {
                            var,
                            form: "numbered-prefix".to_string(),
                            field: None,
                            prefix: Some(prefix.to_string()),
                        },
                    }
                })
                .collect(),
            roles: WireRoles {
                title: spec.roles.title.map(str::to_string),
                status: spec.roles.status.map(str::to_string),
                searchable: spec.roles.searchable,
                ref_keys: spec
                    .roles
                    .ref_keys
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
                commit: spec.roles.commit.map(str::to_string),
                statuses: spec
                    .roles
                    .statuses
                    .iter()
                    .map(|status| WireStatusValue {
                        value: status.value.to_string(),
                        stage: status.stage,
                    })
                    .collect(),
            },
            references: spec
                .references
                .iter()
                .map(|reference| WireReference {
                    field: reference.field.to_string(),
                    rel: reference.rel.to_string(),
                    relative: reference.relative.to_string(),
                    backlinks: match reference.backlinks {
                        Backlink::Hidden => "hidden",
                        Backlink::Waypoint => "waypoint",
                        Backlink::Onward => "onward",
                    }
                    .to_string(),
                    link_floor: reference.link_floor,
                })
                .collect(),
            parts: spec.parts.map(|parts| WireParts {
                field: parts.field.to_string(),
                name: Some(parts.name.to_string()),
                number: parts.number.to_string(),
                body: parts.body.to_string(),
                fragment: parts.fragment.map(str::to_string),
            }),
        }
    }

    /// The kind spec, with no view check and no hooks, and without the
    /// contributed fields ([`WireRegistry::decode`] adds them).
    ///
    /// # Errors
    ///
    /// When an alias form is not `u32` or `numbered-prefix`, a `u32` alias
    /// has no `field` or a `numbered-prefix` one no `prefix`, or a reference
    /// field's backlinks role is not `hidden`, `waypoint` or `onward`.
    pub fn decode(self) -> Result<KindSpec, DecodeError> {
        let aliases = self
            .aliases
            .into_iter()
            .map(|alias| {
                let form = match alias.form.as_str() {
                    "u32" => AliasForm::U32 {
                        field: intern(alias.field.as_deref().ok_or_else(|| {
                            format!("alias on `{}`: form `u32` needs a `field`", alias.var)
                        })?),
                    },
                    "numbered-prefix" => AliasForm::NumberedPrefix {
                        prefix: intern(alias.prefix.as_deref().ok_or_else(|| {
                            format!(
                                "alias on `{}`: form `numbered-prefix` needs a `prefix`",
                                alias.var
                            )
                        })?),
                    },
                    other => return Err(format!("unknown alias form `{other}`")),
                };
                Ok(Alias {
                    var: intern(&alias.var),
                    form,
                })
            })
            .collect::<Result<Vec<_>, DecodeError>>()?;
        let references = self
            .references
            .into_iter()
            .map(|reference| {
                let backlinks = match reference.backlinks.as_str() {
                    "hidden" => Backlink::Hidden,
                    "waypoint" => Backlink::Waypoint,
                    "onward" => Backlink::Onward,
                    other => return Err(format!("unknown backlinks role `{other}`")),
                };
                Ok(ReferenceField {
                    field: intern(&reference.field),
                    rel: intern(&reference.rel),
                    relative: intern(&reference.relative),
                    backlinks,
                    link_floor: reference.link_floor,
                })
            })
            .collect::<Result<Vec<_>, DecodeError>>()?;
        Ok(KindSpec {
            name: intern(&self.name),
            id: intern(&self.id),
            layouts: leak(
                self.layouts
                    .into_iter()
                    .map(|layout| Layout {
                        name: intern(&layout.name),
                        template: intern(&layout.template),
                    })
                    .collect(),
            ),
            aliases: leak(aliases),
            roles: Roles {
                title: self.roles.title.as_deref().map(intern),
                status: self.roles.status.as_deref().map(intern),
                searchable: self.roles.searchable,
                ref_keys: leak(self.roles.ref_keys.iter().map(|key| intern(key)).collect()),
                commit: self.roles.commit.as_deref().map(intern),
                statuses: leak(
                    self.roles
                        .statuses
                        .iter()
                        .map(|status| StatusValue {
                            value: intern(&status.value),
                            stage: status.stage,
                        })
                        .collect(),
                ),
            },
            references: leak(references),
            view_check: None,
            hooks: KindHooks::default(),
            parts: self.parts.map(|parts| Parts {
                field: intern(&parts.field),
                name: intern(parts.name.as_deref().unwrap_or(&parts.field)),
                number: intern(&parts.number),
                body: intern(&parts.body),
                fragment: parts.fragment.as_deref().map(intern),
            }),
        })
    }
}

// ---------------------------------------------------------------------------
// Errors

/// A host [`Error`] as data: every variant, tagged by its
/// [`code`](Error::code), the kernel's as [`WireKernelError`] (tagged by
/// `error`). It converts both ways, exhaustively, so a decoded
/// error is the same variant with the same message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "kebab-case")]
#[allow(missing_docs)] // Each variant and field is the `Error` variant's.
pub enum WireError {
    UnknownOperation {
        op: String,
    },
    InvalidInput {
        op: String,
        violations: Vec<Violation>,
    },
    InvalidOutput {
        op: String,
        violations: Vec<Violation>,
    },
    Reentrant {
        op: String,
        extension: String,
        stack: Vec<String>,
    },
    NestedCallFailed {
        op: String,
        nested: String,
        source: ExtensionError,
    },
    ReadOnlyOperationWrote {
        op: String,
        paths: Vec<String>,
    },
    Extension {
        extension: String,
        op: String,
        error: ExtensionError,
    },
    InvalidDocRef {
        doc: String,
    },
    DocumentNotFound {
        doc: String,
    },
    UnknownLayout {
        kind: String,
        layout: String,
    },
    NoRepository {
        role: RepoRole,
        facet: RepoFacet,
    },
    Refused {
        op: String,
        event: EventName,
        failures: Vec<EventFailure>,
    },
    WriteRefused {
        path: String,
        doc: Option<String>,
    },
    InvalidField {
        doc: String,
        field: String,
        extension: String,
        violations: Vec<Violation>,
    },
    WriteInEvent {
        event: EventName,
    },
    WriteInFragment,
    UnknownSlot {
        slot: String,
    },
    ExtensionUnavailable {
        extension: String,
        op: String,
    },
    DeadlineExceeded {
        extension: String,
        op: String,
        deadline_ms: u64,
        elapsed_ms: u64,
    },
    ExtensionCrashed {
        extension: String,
        op: String,
        message: String,
    },
    NoPlanRepo {
        op: String,
    },
    TopLevelOnly {
        op: String,
    },
    CallNotServed {
        op: String,
        reason: String,
    },
    Kernel {
        kernel: WireKernelError,
    },
}

/// A kernel [`rdm_kernel::Error`] as data. Every variant is rebuilt
/// exactly but two, which keep their message: `Io` (rebuilt as
/// [`std::io::Error::other`]) and `ViewRefused` (rebuilt as
/// [`ViewError::new`] over the message, since the check's own error
/// cannot cross).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "kebab-case")]
#[allow(missing_docs)] // Each variant and field is the kernel variant's.
pub enum WireKernelError {
    Io {
        message: String,
    },
    InvalidPath {
        message: String,
    },
    Git {
        message: String,
    },
    BodyAtRevisionMissing {
        path: String,
        sha: String,
    },
    RevisionUnknown {
        sha: String,
    },
    HistoryUnavailable,
    StaleWrite {
        item: String,
        path: String,
    },
    ChangesetPathOverwritten {
        item: String,
        path: String,
    },
    ChangesetDeletePathRecreated {
        item: String,
        path: String,
    },
    FrontmatterParse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<String>,
        problem: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u64>,
    },
    FrontmatterMissing,
    InvalidTag {
        tag: String,
    },
    ViewRefused {
        message: String,
    },
    InvalidRevisionInput {
        value: String,
    },
    WriteRefused {
        path: String,
        reason: String,
    },
    PlanRepoBusy {
        waited_secs: u64,
    },
}

impl From<&rdm_kernel::Error> for WireKernelError {
    fn from(err: &rdm_kernel::Error) -> Self {
        use rdm_kernel::Error as K;
        match err {
            K::Io(err) => WireKernelError::Io {
                message: err.to_string(),
            },
            K::InvalidPath(message) => WireKernelError::InvalidPath {
                message: message.clone(),
            },
            K::Git(message) => WireKernelError::Git {
                message: message.clone(),
            },
            K::BodyAtRevisionMissing { path, sha } => WireKernelError::BodyAtRevisionMissing {
                path: path.clone(),
                sha: sha.clone(),
            },
            K::RevisionUnknown { sha } => WireKernelError::RevisionUnknown { sha: sha.clone() },
            K::HistoryUnavailable => WireKernelError::HistoryUnavailable,
            K::StaleWrite { item, path } => WireKernelError::StaleWrite {
                item: item.clone(),
                path: path.clone(),
            },
            K::ChangesetPathOverwritten { item, path } => {
                WireKernelError::ChangesetPathOverwritten {
                    item: item.clone(),
                    path: path.clone(),
                }
            }
            K::ChangesetDeletePathRecreated { item, path } => {
                WireKernelError::ChangesetDeletePathRecreated {
                    item: item.clone(),
                    path: path.clone(),
                }
            }
            K::FrontmatterParse(err) => WireKernelError::FrontmatterParse {
                document: err.document().map(str::to_string),
                revision: err.revision().map(str::to_string),
                problem: err.problem().to_string(),
                line: err.line(),
                column: err.column(),
            },
            K::FrontmatterMissing => WireKernelError::FrontmatterMissing,
            K::InvalidTag(tag) => WireKernelError::InvalidTag { tag: tag.clone() },
            K::ViewRefused(err) => WireKernelError::ViewRefused {
                message: err.to_string(),
            },
            K::InvalidRevisionInput(value) => WireKernelError::InvalidRevisionInput {
                value: value.clone(),
            },
            K::WriteRefused { path, reason } => WireKernelError::WriteRefused {
                path: path.clone(),
                reason: reason.clone(),
            },
            K::PlanRepoBusy { waited_secs } => WireKernelError::PlanRepoBusy {
                waited_secs: *waited_secs,
            },
            // No call an executable extension can make synchronises, so the
            // wire has no form of its own for it.
            K::Sync(err) => WireKernelError::Git {
                message: err.to_string(),
            },
        }
    }
}

impl From<WireKernelError> for rdm_kernel::Error {
    fn from(err: WireKernelError) -> Self {
        use rdm_kernel::Error as K;
        match err {
            WireKernelError::Io { message } => K::Io(std::io::Error::other(message)),
            WireKernelError::InvalidPath { message } => K::InvalidPath(message),
            WireKernelError::Git { message } => K::Git(message),
            WireKernelError::BodyAtRevisionMissing { path, sha } => {
                K::BodyAtRevisionMissing { path, sha }
            }
            WireKernelError::RevisionUnknown { sha } => K::RevisionUnknown { sha },
            WireKernelError::HistoryUnavailable => K::HistoryUnavailable,
            WireKernelError::StaleWrite { item, path } => K::StaleWrite { item, path },
            WireKernelError::ChangesetPathOverwritten { item, path } => {
                K::ChangesetPathOverwritten { item, path }
            }
            WireKernelError::ChangesetDeletePathRecreated { item, path } => {
                K::ChangesetDeletePathRecreated { item, path }
            }
            WireKernelError::FrontmatterParse {
                document,
                revision,
                problem,
                line,
                column,
            } => {
                let mut err = FrontmatterError::new(problem, line.zip(column));
                if let Some(document) = document {
                    err = err.in_document(document);
                }
                if let Some(revision) = revision {
                    err = err.at_revision(revision);
                }
                K::FrontmatterParse(err)
            }
            WireKernelError::FrontmatterMissing => K::FrontmatterMissing,
            WireKernelError::InvalidTag { tag } => K::InvalidTag(tag),
            WireKernelError::ViewRefused { message } => K::ViewRefused(ViewError::new(message)),
            WireKernelError::InvalidRevisionInput { value } => K::InvalidRevisionInput(value),
            WireKernelError::WriteRefused { path, reason } => K::WriteRefused { path, reason },
            WireKernelError::PlanRepoBusy { waited_secs } => K::PlanRepoBusy { waited_secs },
        }
    }
}

impl From<&Error> for WireError {
    fn from(err: &Error) -> Self {
        match err {
            Error::UnknownOperation { op } => WireError::UnknownOperation { op: op.clone() },
            Error::InvalidInput { op, violations } => WireError::InvalidInput {
                op: op.clone(),
                violations: violations.clone(),
            },
            Error::InvalidOutput { op, violations } => WireError::InvalidOutput {
                op: op.clone(),
                violations: violations.clone(),
            },
            Error::Reentrant {
                op,
                extension,
                stack,
            } => WireError::Reentrant {
                op: op.clone(),
                extension: extension.clone(),
                stack: stack.clone(),
            },
            Error::NestedCallFailed { op, nested, source } => WireError::NestedCallFailed {
                op: op.clone(),
                nested: nested.clone(),
                source: source.clone(),
            },
            Error::ReadOnlyOperationWrote { op, paths } => WireError::ReadOnlyOperationWrote {
                op: op.clone(),
                paths: paths.clone(),
            },
            Error::Extension {
                extension,
                op,
                error,
            } => WireError::Extension {
                extension: extension.clone(),
                op: op.clone(),
                error: error.clone(),
            },
            Error::InvalidDocRef { doc } => WireError::InvalidDocRef { doc: doc.clone() },
            Error::DocumentNotFound { doc } => WireError::DocumentNotFound { doc: doc.clone() },
            Error::UnknownLayout { kind, layout } => WireError::UnknownLayout {
                kind: kind.clone(),
                layout: layout.clone(),
            },
            Error::NoRepository { role, facet } => WireError::NoRepository {
                role: *role,
                facet: *facet,
            },
            Error::NoPlanRepo { op } => WireError::NoPlanRepo { op: op.clone() },
            Error::TopLevelOnly { op } => WireError::TopLevelOnly { op: op.clone() },
            Error::CallNotServed { op, reason } => WireError::CallNotServed {
                op: op.clone(),
                reason: reason.clone(),
            },
            Error::Refused {
                op,
                event,
                failures,
            } => WireError::Refused {
                op: op.clone(),
                event: *event,
                failures: failures.clone(),
            },
            Error::WriteRefused { path, doc } => WireError::WriteRefused {
                path: path.clone(),
                doc: doc.clone(),
            },
            Error::InvalidField {
                doc,
                field,
                extension,
                violations,
            } => WireError::InvalidField {
                doc: doc.clone(),
                field: field.clone(),
                extension: extension.clone(),
                violations: violations.clone(),
            },
            Error::WriteInEvent { event } => WireError::WriteInEvent { event: *event },
            Error::WriteInFragment => WireError::WriteInFragment,
            Error::UnknownSlot { slot } => WireError::UnknownSlot { slot: slot.clone() },
            Error::ExtensionUnavailable { extension, op } => WireError::ExtensionUnavailable {
                extension: extension.clone(),
                op: op.clone(),
            },
            Error::DeadlineExceeded {
                extension,
                op,
                deadline_ms,
                elapsed_ms,
            } => WireError::DeadlineExceeded {
                extension: extension.clone(),
                op: op.clone(),
                deadline_ms: *deadline_ms,
                elapsed_ms: *elapsed_ms,
            },
            Error::ExtensionCrashed {
                extension,
                op,
                message,
            } => WireError::ExtensionCrashed {
                extension: extension.clone(),
                op: op.clone(),
                message: message.clone(),
            },
            Error::Kernel(err) => WireError::Kernel {
                kernel: WireKernelError::from(err),
            },
        }
    }
}

impl From<WireError> for Error {
    fn from(err: WireError) -> Self {
        match err {
            WireError::UnknownOperation { op } => Error::UnknownOperation { op },
            WireError::InvalidInput { op, violations } => Error::InvalidInput { op, violations },
            WireError::InvalidOutput { op, violations } => Error::InvalidOutput { op, violations },
            WireError::Reentrant {
                op,
                extension,
                stack,
            } => Error::Reentrant {
                op,
                extension,
                stack,
            },
            WireError::NestedCallFailed { op, nested, source } => {
                Error::NestedCallFailed { op, nested, source }
            }
            WireError::ReadOnlyOperationWrote { op, paths } => {
                Error::ReadOnlyOperationWrote { op, paths }
            }
            WireError::Extension {
                extension,
                op,
                error,
            } => Error::Extension {
                extension,
                op,
                error,
            },
            WireError::InvalidDocRef { doc } => Error::InvalidDocRef { doc },
            WireError::DocumentNotFound { doc } => Error::DocumentNotFound { doc },
            WireError::UnknownLayout { kind, layout } => Error::UnknownLayout { kind, layout },
            WireError::NoRepository { role, facet } => Error::NoRepository { role, facet },
            WireError::NoPlanRepo { op } => Error::NoPlanRepo { op },
            WireError::TopLevelOnly { op } => Error::TopLevelOnly { op },
            WireError::CallNotServed { op, reason } => Error::CallNotServed { op, reason },
            WireError::Refused {
                op,
                event,
                failures,
            } => Error::Refused {
                op,
                event,
                failures,
            },
            WireError::WriteRefused { path, doc } => Error::WriteRefused { path, doc },
            WireError::InvalidField {
                doc,
                field,
                extension,
                violations,
            } => Error::InvalidField {
                doc,
                field,
                extension,
                violations,
            },
            WireError::WriteInEvent { event } => Error::WriteInEvent { event },
            WireError::WriteInFragment => Error::WriteInFragment,
            WireError::UnknownSlot { slot } => Error::UnknownSlot { slot },
            WireError::ExtensionUnavailable { extension, op } => {
                Error::ExtensionUnavailable { extension, op }
            }
            WireError::DeadlineExceeded {
                extension,
                op,
                deadline_ms,
                elapsed_ms,
            } => Error::DeadlineExceeded {
                extension,
                op,
                deadline_ms,
                elapsed_ms,
            },
            WireError::ExtensionCrashed {
                extension,
                op,
                message,
            } => Error::ExtensionCrashed {
                extension,
                op,
                message,
            },
            WireError::Kernel { kernel } => Error::Kernel(kernel.into()),
        }
    }
}

impl From<&rdm_kernel::Error> for WireError {
    fn from(err: &rdm_kernel::Error) -> Self {
        WireError::Kernel {
            kernel: WireKernelError::from(err),
        }
    }
}

/// A host error decoded for a store-port method, which fails with a
/// kernel error: a kernel error as itself, anything else as an I/O error
/// carrying its message.
impl From<WireError> for rdm_kernel::Error {
    fn from(err: WireError) -> Self {
        match err {
            WireError::Kernel { kernel } => kernel.into(),
            other => rdm_kernel::Error::Io(std::io::Error::other(Error::from(other).to_string())),
        }
    }
}

#[cfg(test)]
mod tests;
