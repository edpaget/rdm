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
//! other layout has revisions, the histories are merged: a removal from the
//! primary layout by a commit that also appears in another layout is the
//! move, so it is dropped in favour of the other layout's entry, and the
//! merged list is ordered by commit time. A document whose only revisions
//! are in its primary layout keeps the store's order.
//!
//! Renames within a layout are not followed (see
//! [`VersionedStore::revisions_of`]).

use std::collections::BTreeSet;

use crate::error::{Error, Result};
use crate::kind::{DocRef, KindRegistry};
use crate::store::{RelPath, Revision, VersionedStore};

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
    let kind = kinds
        .kind(doc.kind())
        .ok_or_else(|| Error::InvalidPath(doc.label()))?;
    let Some(bindings) = kind.bind_id(doc.id()) else {
        return Ok(Vec::new());
    };
    let mut pairs: Vec<(&str, &str)> = vec![("project", project)];
    pairs.extend(bindings.iter().map(|(var, value)| (*var, value.as_str())));
    let Some(paths) = kind
        .layouts()
        .iter()
        .map(|layout| kinds.path(kind.name(), layout.name, &pairs))
        .collect::<Option<Vec<RelPath>>>()
    else {
        return Ok(Vec::new());
    };

    let mut layouts = Vec::new();
    for path in &paths {
        layouts.push(revisions_at(store, path)?);
    }
    let mut layouts = layouts.into_iter();
    let primary = layouts.next().unwrap_or_default();
    let others: Vec<RevisionText> = layouts.flatten().collect();
    if others.is_empty() {
        return Ok(primary);
    }
    let moved: BTreeSet<String> = others.iter().map(|e| e.revision().sha.clone()).collect();
    let mut merged: Vec<RevisionText> = primary
        .into_iter()
        .filter(|e| {
            !(matches!(e, RevisionText::Removed { .. }) && moved.contains(&e.revision().sha))
        })
        .collect();
    merged.extend(others);
    // Stable: equal times keep the layouts' declaration order.
    merged.sort_by_key(|e| e.revision().committed_at);
    Ok(merged)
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
