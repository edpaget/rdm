//! Revision history of a document, parsed through its kind's typed view.
//!
//! [`history`] lists every committed revision that changed a document's
//! file, oldest first, across every layout of its kind (see
//! [`rdm_kernel::history`], which reads them), and parses each one with the
//! same parser a load at that revision uses ([`crate::io::parse_stored_at`]).
//! This is how a caller recovers a phase's or a task's status, difficulty
//! and body as they were at every step: the needs-review → in-progress
//! bounces, the `blocked` parks, the body as written when work began.
//!
//! A revision whose stored text no longer parses (an old frontmatter format)
//! is reported as [`HistoryEntry::Unparseable`] with the matchable core
//! [`Error`] rather than aborting the whole history, and a revision that
//! deleted the file is [`HistoryEntry::Removed`].
//!
//! Renames are not followed (see [`VersionedStore::revisions_of`]): a phase
//! that was renumbered has no history from before the rename. A move between
//! the layouts of a kind (an archived roadmap's phases) is followed: the
//! history joins the revisions in every layout.

use crate::document::Document;
use crate::error::{Error, Result};
use rdm_kernel::history::{RevisionText, revisions};
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::store::{Revision, VersionedStore};

/// One revision of a document's history.
#[derive(Debug)]
pub enum HistoryEntry<T> {
    /// The revision's stored text parsed.
    Parsed {
        /// The revision.
        revision: Revision,
        /// The document as it was at that revision.
        document: Document<T>,
    },
    /// The revision's stored text did not parse (for example a frontmatter
    /// format that predates the current model).
    Unparseable {
        /// The revision.
        revision: Revision,
        /// Why it did not parse — usually [`Error::FrontmatterParse`] or
        /// [`Error::FrontmatterMissing`], naming the path and revision.
        error: Error,
    },
    /// The revision deleted the document (or moved it away).
    Removed {
        /// The revision.
        revision: Revision,
    },
}

impl<T> HistoryEntry<T> {
    /// The revision this entry describes.
    #[must_use]
    pub fn revision(&self) -> &Revision {
        match self {
            Self::Parsed { revision, .. }
            | Self::Unparseable { revision, .. }
            | Self::Removed { revision } => revision,
        }
    }

    /// The parsed document, when this revision parsed.
    #[must_use]
    pub fn document(&self) -> Option<&Document<T>> {
        match self {
            Self::Parsed { document, .. } => Some(document),
            _ => None,
        }
    }
}

/// Lists every committed revision of `doc` in project `project`, oldest
/// first, each parsed as a `T` — the kind's typed view.
///
/// The history covers every layout of the document's kind in `kinds`: a
/// phase's live path and, for an archived roadmap, its archive path, merged
/// by commit time. A revision that moved the file into another layout
/// appears once, as the parsed copy there, not also as a removal from the
/// primary layout. Renumbered or renamed documents have no history from
/// before the rename.
///
/// An empty list means no revision ever touched the document (for example
/// it exists only as a staged change, or its ID does not fit its kind's ID
/// template).
///
/// # Errors
///
/// Returns [`Error::HistoryUnavailable`] when the backend has no history,
/// [`Error::InvalidPath`] when `doc` names a kind `kinds` does not register,
/// or any other store error while reading it.
/// A revision that fails to parse is not an error: it is a
/// [`HistoryEntry::Unparseable`] entry.
///
/// # Examples
///
/// ```
/// use rdm_core::document::{DeclaredKeys, Document};
/// use rdm_kernel::frontmatter::UnknownKeys;
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_core::ops::history::history;
/// use rdm_kernel::store::{MemoryStore, RelPath, Store, VersionedStore};
///
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Widget {
///     title: String,
///     status: String,
/// }
///
/// impl DeclaredKeys for Widget {
///     fn declared_keys() -> &'static [&'static str] {
///         &["title", "status"]
///     }
/// }
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     hooks: KindHooks::NONE,
///     parts: None,
/// }).unwrap();
///
/// let mut store = MemoryStore::new();
/// let path = RelPath::new("projects/acme/widgets/bolt.md").unwrap();
/// for status in ["open", "done"] {
///     let widget = Document {
///         frontmatter: Widget { title: "Bolt".into(), status: status.into() },
///         body: String::new(),
///         unknown: UnknownKeys::default(),
///     };
///     store.write(&path, widget.render().unwrap()).unwrap();
///     store.commit().unwrap();
/// }
///
/// let doc = DocRef::new("widget", "bolt");
/// let history = history::<Widget>(&kinds, &store, "acme", &doc).unwrap();
/// let statuses: Vec<_> = history
///     .iter()
///     .map(|e| e.document().unwrap().frontmatter.status.clone())
///     .collect();
/// assert_eq!(statuses, ["open", "done"]);
/// ```
pub fn history<T>(
    kinds: &KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    doc: &DocRef,
) -> Result<Vec<HistoryEntry<T>>>
where
    T: for<'de> serde::Deserialize<'de> + crate::document::DeclaredKeys,
{
    Ok(revisions(kinds, store, project, doc)?
        .into_iter()
        .map(|entry| match entry {
            RevisionText::Text {
                revision,
                path,
                text,
            } => match crate::io::parse_stored_at::<T>(&path, &revision.sha, &text) {
                Ok(document) => HistoryEntry::Parsed { revision, document },
                Err(error) => HistoryEntry::Unparseable { revision, error },
            },
            RevisionText::Removed { revision } => HistoryEntry::Removed { revision },
        })
        .collect())
}
