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
use crate::kernel::history::{RevisionText, revisions};
use crate::kind::{DocRef, KindRegistry};
use crate::store::{Revision, VersionedStore};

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
/// use rdm_core::builtin_kinds::{PHASE, builtin};
/// use rdm_core::document::{Document, UnknownKeys};
/// use rdm_core::kind::DocRef;
/// use rdm_core::model::{Phase, PhaseStatus, Roadmap};
/// use rdm_core::ops::history::history;
/// use rdm_core::store::{MemoryStore, Store};
/// use rdm_core::{io, ops};
///
/// let mut store = MemoryStore::new();
/// ops::init::init(&mut store).unwrap();
/// ops::project::create_project(&mut store, "acme", "Acme").unwrap();
/// let roadmap = Document {
///     frontmatter: Roadmap {
///         project: "acme".into(), roadmap: "auth".into(), title: "Auth".into(),
///         phases: vec!["phase-1-core".into()], dependencies: None, priority: None, tags: None,
///     },
///     body: String::new(),
///     unknown: UnknownKeys::default(),
/// };
/// io::write_roadmap(&mut store, "acme", "auth", &roadmap).unwrap();
/// let mut phase = Document {
///     frontmatter: Phase {
///         phase: 1, title: "Core".into(), status: PhaseStatus::NotStarted, tags: None,
///         completed: None, commit: None, review_sha: None, review_branch: None,
///         started_head: None, difficulty: None, model: None, blocked_reason: None,
///         gate_override: None,
///     },
///     body: String::new(),
///     unknown: UnknownKeys::default(),
/// };
/// io::write_phase(&mut store, "acme", "auth", "phase-1-core", &phase).unwrap();
/// store.commit().unwrap();
/// phase.frontmatter.status = PhaseStatus::Done;
/// io::write_phase(&mut store, "acme", "auth", "phase-1-core", &phase).unwrap();
/// store.commit().unwrap();
///
/// let doc = DocRef::new(PHASE, "auth/phase-1-core");
/// let history = history::<Phase>(builtin(), &store, "acme", &doc).unwrap();
/// let statuses: Vec<_> = history
///     .iter()
///     .map(|e| e.document().unwrap().frontmatter.status)
///     .collect();
/// assert_eq!(statuses, [PhaseStatus::NotStarted, PhaseStatus::Done]);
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
