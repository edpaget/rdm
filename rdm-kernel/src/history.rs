//! The committed history of one document, read across every layout of its
//! kind.
//!
//! [`revisions`] lists each committed revision that changed the document's
//! file in any of its kind's layouts, with the text it stored, or
//! [`RevisionText::Removed`] when the revision deleted it there. Parsing that
//! text is the caller's: the kernel knows no kind's typed view.
//!
//! A document that moved between layouts (a live document archived, then
//! perhaps brought back) has a revision in each layout for the commit that
//! moved it. The kind's first-declared layout is its primary one; when any
//! other layout has revisions, the histories are merged by commit time: each
//! revision's place is given by the earliest commit time from it to the end
//! of its own layout's list, so clocks that run backwards never reorder one
//! layout's revisions, and the last entry is the last one of the layout whose
//! last commit is the latest (the later-declared layout's when two are equal).
//! A removal from the primary layout by a commit that also appears in another
//! layout is the move: it is listed once, as the other layout's entry, at the
//! later of the two places. A document whose only revisions are in its primary
//! layout keeps the store's order.
//!
//! [`commits`] lists the commits alone, each once and in the same order,
//! reading no text; [`stored_at`] reads the document as it was after one of
//! them, wherever its kind's layouts put it. Together they are the history of
//! the document rather than of its files: a move, in either direction, is one
//! commit after which the document is somewhere else.
//!
//! Renames within a layout are not followed (see
//! [`VersionedStore::revisions_of`]).

use std::collections::{HashMap, HashSet};

use crate::error::{Error, Result};
use crate::kind::{DocRef, KindRegistry};
use crate::store::{RelPath, Revision, VersionedStore};
use crate::timestamp::Timestamp;

/// One revision of a document's history, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevisionText {
    /// The revision stored the document.
    Text {
        /// The revision.
        revision: Revision,
        /// Where it stored it: the path in one of the kind's layouts.
        path: RelPath,
        /// The stored text.
        text: String,
    },
    /// The revision deleted the document from a layout (or moved it away).
    Removed {
        /// The revision.
        revision: Revision,
    },
}

impl RevisionText {
    /// The revision this entry describes.
    #[must_use]
    pub fn revision(&self) -> &Revision {
        match self {
            RevisionText::Text { revision, .. } | RevisionText::Removed { revision } => revision,
        }
    }
}

/// Every committed revision of `doc` in project `project`, across its kind's
/// layouts, oldest first — merged as the [module docs](self) describe.
///
/// An empty list means no revision ever touched the document. An ID that
/// does not fit its kind's ID template, or that makes no path in one of its
/// layouts, names no stored document, so its list is empty too: the caller
/// reports the document not found as it does any other.
///
/// # Errors
///
/// Returns [`Error::InvalidPath`] naming `doc` when its kind is not
/// registered, [`Error::HistoryUnavailable`] when the store has no history,
/// or any other store error while reading it.
///
/// # Examples
///
/// ```
/// use rdm_kernel::history::{RevisionText, revisions};
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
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
/// let mut store = MemoryStore::new();
/// let path = RelPath::new("projects/p/widgets/a.md").unwrap();
/// store.write(&path, "---\nn: 1\n---\n".to_string()).unwrap();
/// store.commit().unwrap();
///
/// let history = revisions(&registry, &store, "p", &DocRef::new("widget", "a")).unwrap();
/// assert!(matches!(&history[..], [RevisionText::Text { text, .. }] if text == "---\nn: 1\n---\n"));
/// ```
pub fn revisions(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    doc: &DocRef,
) -> Result<Vec<RevisionText>> {
    let mut layouts = Vec::new();
    for path in layout_paths(kinds, project, doc)? {
        layouts.push(revisions_at(store, &path)?);
    }
    Ok(merged(layouts))
}

/// The commits that changed `doc` in project `project` in any of its kind's
/// layouts, each once, oldest first, in the order [`revisions`] lists them. A
/// commit that changed it in two layouts is at the later of its two places.
/// No text is read.
///
/// An empty list means what [`revisions`]' does.
///
/// # Errors
///
/// Returns [`Error::InvalidPath`] naming `doc` when its kind is not
/// registered, [`Error::HistoryUnavailable`] when the store has no history,
/// or any other store error while reading it.
///
/// # Examples
///
/// ```
/// use rdm_kernel::history::{commits, stored_at};
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[
///         Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" },
///         Layout { name: "archive", template: "projects/{project}/archive/{widget}.md" },
///     ],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     hooks: KindHooks::default(),
///     parts: None,
/// }).unwrap();
/// let mut store = MemoryStore::new();
/// let active = RelPath::new("projects/p/widgets/a.md").unwrap();
/// let archived = RelPath::new("projects/p/archive/a.md").unwrap();
/// store.write(&active, "text".to_string()).unwrap();
/// store.commit().unwrap();
/// store.delete(&active).unwrap();
/// store.write(&archived, "text".to_string()).unwrap();
/// store.commit().unwrap();
///
/// // The archiving changed two files and is one commit.
/// let doc = DocRef::new("widget", "a");
/// let history = commits(&registry, &store, "p", &doc).unwrap();
/// assert_eq!(history.len(), 2);
/// let stored = stored_at(&registry, &store, "p", &doc, &history[1].sha).unwrap().unwrap();
/// assert_eq!(stored.path, archived);
/// ```
pub fn commits(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    doc: &DocRef,
) -> Result<Vec<Revision>> {
    let mut layouts = Vec::new();
    for path in layout_paths(kinds, project, doc)? {
        layouts.push(store.revisions_of(&path)?);
    }
    if only_primary(&layouts) {
        return Ok(layouts.into_iter().next().unwrap_or_default());
    }
    let mut listed = HashSet::new();
    let mut commits: Vec<Revision> = placed(layouts, |revision| revision)
        .into_iter()
        .rev()
        .map(|place| place.entry)
        .filter(|revision| listed.insert(revision.sha.clone()))
        .collect();
    commits.reverse();
    Ok(commits)
}

/// A document as a revision stored it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDoc {
    /// Where: the path in one of its kind's layouts.
    pub path: RelPath,
    /// Its text.
    pub text: String,
}

/// `doc` in project `project` as it was at revision `sha`: in the first of
/// its kind's layouts that held it then, or `None` when none did. An ID that
/// does not fit its kind names no stored document, as for [`revisions`].
///
/// # Errors
///
/// Returns [`Error::InvalidPath`] naming `doc` when its kind is not
/// registered, [`Error::RevisionUnknown`] when `sha` names no revision,
/// [`Error::HistoryUnavailable`] when the store has no history, or any other
/// store error while reading it.
pub fn stored_at(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    doc: &DocRef,
    sha: &str,
) -> Result<Option<StoredDoc>> {
    for path in layout_paths(kinds, project, doc)? {
        match store.fetch_body_at(&path, sha) {
            Ok(text) => return Ok(Some(StoredDoc { path, text })),
            Err(Error::BodyAtRevisionMissing { .. }) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(None)
}

/// The path each of its kind's layouts gives `doc`, in declaration order;
/// none when its ID does not fit the kind.
///
/// # Errors
///
/// Returns [`Error::InvalidPath`] naming `doc` when its kind is not
/// registered.
fn layout_paths(kinds: &KindRegistry, project: &str, doc: &DocRef) -> Result<Vec<RelPath>> {
    if kinds.kind(doc.kind()).is_none() {
        return Err(Error::InvalidPath(doc.label()));
    }
    let paths = kinds.layout_paths(doc, project).unwrap_or_default();
    Ok(paths.into_iter().map(|(_, path)| path).collect())
}

/// Whether no layout but the primary one, the first, has an entry.
fn only_primary<T>(layouts: &[Vec<T>]) -> bool {
    layouts.iter().skip(1).all(Vec::is_empty)
}

/// An entry of one layout's history, with its place among those of all.
struct Placed<T> {
    at: Timestamp,
    layout: usize,
    entry: T,
}

/// The entries of every layout, given in declaration order and each oldest
/// first, in one order, each placed by the earliest commit time from it to
/// the end of its own layout, as the [module docs](self) describe.
/// `revision` gives the revision of an entry.
fn placed<T>(layouts: Vec<Vec<T>>, revision: impl Fn(&T) -> &Revision) -> Vec<Placed<T>> {
    let mut placed = Vec::new();
    for (layout, entries) in layouts.into_iter().enumerate() {
        let start = placed.len();
        placed.extend(entries.into_iter().map(|entry| Placed {
            at: revision(&entry).committed_at,
            layout,
            entry,
        }));
        let mut earliest = None;
        for place in placed[start..].iter_mut().rev() {
            place.at = earliest.map_or(place.at, |earliest| place.at.min(earliest));
            earliest = Some(place.at);
        }
    }
    // Stable: equal times keep the layouts' declaration order.
    placed.sort_by_key(|place| place.at);
    placed
}

/// The entries of every layout, given in declaration order and each oldest
/// first, merged as the [module docs](self) describe.
fn merged(layouts: Vec<Vec<RevisionText>>) -> Vec<RevisionText> {
    if only_primary(&layouts) {
        return layouts.into_iter().next().unwrap_or_default();
    }
    let placed = placed(layouts, RevisionText::revision);

    // Where each commit's entry in another layout than the primary is, the
    // last one if it has several.
    let elsewhere: HashMap<String, usize> = placed
        .iter()
        .enumerate()
        .filter(|(_, place)| place.layout > 0)
        .map(|(at, place)| (place.entry.revision().sha.clone(), at))
        .collect();
    let mut entries: Vec<Option<RevisionText>> = Vec::with_capacity(placed.len());
    for (at, place) in placed.into_iter().enumerate() {
        let moved = (place.layout == 0 && matches!(place.entry, RevisionText::Removed { .. }))
            .then(|| elsewhere.get(&place.entry.revision().sha))
            .flatten();
        let entry = match moved {
            // Its other entry is still to come.
            Some(&other) if other > at => None,
            Some(&other) => entries[other].take(),
            None => Some(place.entry),
        };
        entries.push(entry);
    }
    entries.into_iter().flatten().collect()
}

/// Every revision of `path`, oldest first, each with its stored text or as
/// a removal.
fn revisions_at(store: &impl VersionedStore, path: &RelPath) -> Result<Vec<RevisionText>> {
    let mut entries = Vec::new();
    for revision in store.revisions_of(path)? {
        let entry = match store.fetch_body_at(path, &revision.sha) {
            Ok(text) => RevisionText::Text {
                revision,
                path: path.clone(),
                text,
            },
            Err(Error::BodyAtRevisionMissing { .. }) => RevisionText::Removed { revision },
            Err(other) => return Err(other),
        };
        entries.push(entry);
    }
    Ok(entries)
}
