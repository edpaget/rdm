//! The pieces of link checking and backlinks a kind supplies as code
//! rather than as [declarations](crate::kind::KindSpec): its documents'
//! structural source-commit references, the code locations its parts are
//! anchored to, and the error naming a missing document of the kind.
//!
//! Each is a [`LinkHooks`] entry, registered beside the kind's
//! [`KindSpec`](crate::kind::KindSpec) in [`crate::builtin_kinds`] and read
//! by name with [`link_hooks`]. They are hooks rather than `KindSpec`
//! fields because their signatures use core types
//! ([`CommentTarget`], [`Error`]) the kernel cannot name, and, like a view
//! check, they would not cross the extension wire anyway. A kind with no
//! hooks has no structural commit references and no anchored parts, and a
//! missing document of it is [`Error::DocumentNotFound`].

use crate::comment_target::CommentTarget;
use crate::error::{Error, Result};
use crate::kind::DocRef;
use crate::source::SourceRepo;
use crate::store::RelPath;

/// One source-repository commit a document references in its frontmatter,
/// outside its declared reference fields (a change review's `head`, say).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldCommit {
    /// The frontmatter field the value lives in.
    pub field: &'static str,
    /// The number of the part carrying it, or `None` for the document's own
    /// field.
    pub part: Option<u32>,
    /// The stored revision, verbatim.
    pub rev: String,
}

/// The code location an [`Annotations`] hook is asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnotationQuery {
    /// A commit, already resolved to its full SHA: the parts whose coarsest
    /// true target is that commit.
    Commit {
        /// The full SHA.
        rev: String,
    },
    /// A source path: the parts whose range- or file-level target is that
    /// path.
    Path {
        /// The normalized source path.
        path: String,
        /// The resolved revision the query is pinned to, if any.
        pinned: Option<String>,
    },
}

/// The structural source-commit references of the document stored at a
/// path with the given text, in a fixed order.
pub type CommitRefs = fn(&RelPath, &str) -> Result<Vec<FieldCommit>>;

/// The parts of the document stored at a path with the given text that
/// annotate the queried code location, each with its number and target.
pub type Annotations =
    fn(&RelPath, &str, &dyn SourceRepo, &AnnotationQuery) -> Result<Vec<(u32, CommentTarget)>>;

/// The error naming a missing document of the kind.
pub type Missing = fn(&DocRef) -> Error;

/// What a kind supplies as code to link checking and backlinks.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinkHooks {
    /// Its documents' structural source-commit references.
    pub commit_refs: Option<CommitRefs>,
    /// Its parts' anchors on code locations.
    pub annotations: Option<Annotations>,
    /// The error a missing document of it raises.
    pub missing: Option<Missing>,
}

/// The hooks registered for kind `kind`, if any.
///
/// # Examples
///
/// ```
/// use rdm_core::kind_links::link_hooks;
///
/// assert!(link_hooks("review").is_some_and(|hooks| hooks.commit_refs.is_some()));
/// assert!(link_hooks("gadget").is_none());
/// ```
#[must_use]
pub fn link_hooks(kind: &str) -> Option<&'static LinkHooks> {
    crate::builtin_kinds::LINK_HOOKS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, hooks)| hooks)
}

/// The error naming missing document `doc`: its kind's [`Missing`] hook's,
/// or [`Error::DocumentNotFound`] for a kind with none.
#[must_use]
pub fn missing(doc: &DocRef) -> Error {
    match link_hooks(doc.kind()).and_then(|hooks| hooks.missing) {
        Some(missing) => missing(doc),
        None => Error::DocumentNotFound(doc.label()),
    }
}
