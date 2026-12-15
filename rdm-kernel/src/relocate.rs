//! Moving a document between its kind's layouts — an active roadmap to the
//! archive, say — as one staged change.
//!
//! [`relocate`](crate::relocate::relocate) reads the document where it is
//! now, stages its bytes at the
//! target layout's path and stages the delete of the old path, in the
//! store's open changeset. It never commits or discards, so the move lands
//! with the caller's one flush, beside whatever else the caller staged.
//! [`plan`](crate::relocate::plan) names the move without staging it; the
//! extension host plans
//! through it and stages each half through its own write admission.

use std::fmt;

use crate::kind::{DocRef, KindRegistry};
use crate::store::{RelPath, Store};

/// One planned move: the document's path now and its path in the target
/// layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relocation {
    /// Where the document is stored now.
    pub from: RelPath,
    /// Where it is stored in the target layout.
    pub to: RelPath,
}

/// Why a relocation failed. Nothing is staged on a refusal
/// ([`InvalidDocRef`](Self::InvalidDocRef), [`UnknownLayout`](Self::UnknownLayout),
/// [`NotFound`](Self::NotFound)); a [`Store`](Self::Store) failure can leave
/// part of the move staged — see [`relocate`].
#[derive(Debug)]
pub enum RelocateError {
    /// The reference names no registered kind, or its ID does not fit the
    /// kind's ID shape.
    InvalidDocRef {
        /// The reference, `<kind>/<id>`.
        doc: String,
    },
    /// The kind declares no layout of that name.
    UnknownLayout {
        /// The kind.
        kind: String,
        /// The layout named.
        layout: String,
    },
    /// The document exists in none of its kind's layouts.
    NotFound {
        /// The reference, `<kind>/<id>`.
        doc: String,
    },
    /// The store failed. Whatever was staged before the failure stays
    /// staged.
    Store(crate::Error),
}

impl fmt::Display for RelocateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RelocateError::InvalidDocRef { doc } => write!(
                f,
                "`{doc}` names no document: its kind is not registered or its ID does not \
                 fit the kind's ID shape"
            ),
            RelocateError::UnknownLayout { kind, layout } => {
                write!(f, "kind `{kind}` has no layout named `{layout}`")
            }
            RelocateError::NotFound { doc } => write!(f, "document `{doc}` does not exist"),
            RelocateError::Store(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for RelocateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RelocateError::Store(err) => Some(err),
            _ => None,
        }
    }
}

impl From<crate::Error> for RelocateError {
    fn from(err: crate::Error) -> Self {
        RelocateError::Store(err)
    }
}

/// The move that puts `doc` in layout `to_layout`, or `None` when it is
/// already there. Nothing is read beyond existence checks, and nothing is
/// staged.
///
/// # Errors
///
/// Checked in order: [`RelocateError::InvalidDocRef`] when `doc` names no
/// registered kind's document, [`RelocateError::UnknownLayout`] when the
/// kind has no layout `to_layout`, and [`RelocateError::NotFound`] when the
/// document exists in none of the kind's layouts.
pub fn plan(
    registry: &KindRegistry,
    store: &impl Store,
    project: &str,
    doc: &DocRef,
    to_layout: &str,
) -> Result<Option<Relocation>, RelocateError> {
    let layouts = registry
        .layout_paths(doc, project)
        .ok_or_else(|| RelocateError::InvalidDocRef { doc: doc.label() })?;
    let to = layouts
        .iter()
        .find(|(layout, _)| *layout == to_layout)
        .map(|(_, path)| path.clone())
        .ok_or_else(|| RelocateError::UnknownLayout {
            kind: doc.kind().to_string(),
            layout: to_layout.to_string(),
        })?;
    let from = layouts
        .into_iter()
        .map(|(_, path)| path)
        .find(|path| store.exists(path))
        .ok_or_else(|| RelocateError::NotFound { doc: doc.label() })?;
    Ok((from != to).then_some(Relocation { from, to }))
}

/// Moves `doc` to layout `to_layout`: stages its current bytes at the
/// target path and the delete of its current path, in the store's open
/// changeset, and returns the move — or `None`, staging nothing, when the
/// document is already in `to_layout`. It never commits.
///
/// # Errors
///
/// As [`plan`], with nothing staged; [`RelocateError::Store`] when the
/// store fails to read, write or delete. A failed read or write stages
/// nothing, but a failed delete leaves the target write staged, the
/// document then present at both paths: the caller must discard the
/// changeset rather than flush it. The store has no way to unstage one
/// write, so `relocate` does not try.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::relocate::relocate;
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[
///         Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" },
///         Layout { name: "archive", template: "projects/{project}/old/{widget}.md" },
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
/// store.write(&active, "A widget.\n".to_string()).unwrap();
///
/// relocate(&registry, &mut store, "p", &DocRef::new("widget", "a"), "archive").unwrap();
/// let archived = RelPath::new("projects/p/old/a.md").unwrap();
/// assert_eq!(store.read(&archived).unwrap(), "A widget.\n");
/// assert!(!store.exists(&active));
/// ```
pub fn relocate(
    registry: &KindRegistry,
    store: &mut impl Store,
    project: &str,
    doc: &DocRef,
    to_layout: &str,
) -> Result<Option<Relocation>, RelocateError> {
    let Some(relocation) = plan(registry, store, project, doc, to_layout)? else {
        return Ok(None);
    };
    let text = store.read(&relocation.from)?;
    store.write(&relocation.to, text)?;
    store.delete(&relocation.from)?;
    Ok(Some(relocation))
}
