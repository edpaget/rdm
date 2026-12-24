//! The error naming a missing document of any registered kind
//! ([`missing`]), and the vocabulary of the code annotations a kind's parts
//! carry.
//!
//! A kind declares its own not-found error, and its documents' structural
//! source-commit references, as its [`KindHooks`](rdm_kernel::kind::KindHooks).
//! The parts anchored on a code location are not a hook: deriving them is
//! the owning extension's logic (a review comment's anchor, say), so the
//! caller of `rdm_ext_links::ops::code_annotations` supplies them as
//! [`PartAnnotation`]s, computed by the extension (`rdm_ext_reviews` answers
//! them, in-process or as the `review.annotations` operation).

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::model::AnchorState;
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::link::Link;

/// The code location a [`PartAnnotation`] lookup is asked about.
///
/// Serialized as the `query` of the `review.annotations` operation:
/// `{"commit": "<full sha>"}`, or `{"path": "<path>"}` with an optional
/// `"pinned": "<sha>"`.
///
/// # Examples
///
/// ```
/// use rdm_core::kind_links::AnnotationQuery;
///
/// let query: AnnotationQuery =
///     serde_json::from_value(serde_json::json!({ "path": "src/lib.rs" })).unwrap();
/// assert_eq!(
///     query,
///     AnnotationQuery::Path { path: "src/lib.rs".to_string(), pinned: None }
/// );
/// assert_eq!(
///     serde_json::to_value(AnnotationQuery::Commit { rev: "a".repeat(40) }).unwrap(),
///     serde_json::json!({ "commit": "a".repeat(40) })
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "AnnotationQueryWire", try_from = "AnnotationQueryWire")]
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

/// [`AnnotationQuery`] as it crosses the extension wire.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationQueryWire {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned: Option<String>,
}

impl From<AnnotationQuery> for AnnotationQueryWire {
    fn from(query: AnnotationQuery) -> Self {
        match query {
            AnnotationQuery::Commit { rev } => AnnotationQueryWire {
                commit: Some(rev),
                path: None,
                pinned: None,
            },
            AnnotationQuery::Path { path, pinned } => AnnotationQueryWire {
                commit: None,
                path: Some(path),
                pinned,
            },
        }
    }
}

impl TryFrom<AnnotationQueryWire> for AnnotationQuery {
    type Error = String;

    fn try_from(wire: AnnotationQueryWire) -> std::result::Result<Self, String> {
        match wire {
            AnnotationQueryWire {
                commit: Some(rev),
                path: None,
                pinned: None,
            } => Ok(AnnotationQuery::Commit { rev }),
            AnnotationQueryWire {
                commit: None,
                path: Some(path),
                pinned,
            } => Ok(AnnotationQuery::Path { path, pinned }),
            _ => Err(
                "an annotation query is either `commit`, or `path` with an optional `pinned`"
                    .to_string(),
            ),
        }
    }
}

/// How specific a [`CommentTarget`] is, from finest to coarsest.
///
/// Serialized as its [`as_str`](Self::as_str) spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetLevel {
    /// A line range of a source file at the reviewed head.
    Range,
    /// A heading of a markdown source file: the level of a document's link
    /// to one, never of a review comment.
    Heading,
    /// A whole source file at the reviewed head.
    File,
    /// The reviewed head commit itself.
    Commit,
    /// The plan-repo document a comment is about: the target of a
    /// plan-document review (or the phase a roadmap review's comment is
    /// scoped to), or the document a `change/` review comment stores.
    PlanItem,
}

impl TargetLevel {
    /// The level's JSON/text spelling: `range`, `heading`, `file`, `commit`
    /// or `plan-item`.
    ///
    /// ```
    /// use rdm_core::kind_links::TargetLevel;
    ///
    /// assert_eq!(TargetLevel::PlanItem.as_str(), "plan-item");
    /// ```
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TargetLevel::Range => "range",
            TargetLevel::Heading => "heading",
            TargetLevel::File => "file",
            TargetLevel::Commit => "commit",
            TargetLevel::PlanItem => "plan-item",
        }
    }
}

/// Why a [`CommentTarget`] is coarser than an intact anchor.
///
/// Serialized externally tagged in kebab-case: `{"stored": "<state>"}`,
/// `{"ineligible": "<note>"}` or `"not-recorded"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetReason {
    /// The comment's stored [`AnchorState`]: whole-document on purpose, or a
    /// reason recorded when the comment was written.
    Stored(AnchorState),
    /// Read time: the anchor's path is not a file at the reviewed head (a
    /// directory, a submodule, or absent) — the note
    /// `rdm_ext_reviews::change::change_anchor_ineligibility` reports.
    Ineligible(String),
    /// An anchorless comment with no stored anchor state (a review written
    /// before the field existed).
    NotRecorded,
}

/// A part's coarsest true target: what a review comment can honestly link
/// to, as `rdm_ext_reviews::comment_target::comment_target` derives it.
///
/// Serialized with `link` as its `rdm:` string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommentTarget {
    /// The `rdm:` link to the target.
    #[serde(with = "link_string")]
    pub link: Link,
    /// How specific the target is.
    pub level: TargetLevel,
    /// Why the target is not an intact anchor. `None` only for an intact
    /// [`TargetLevel::Range`] or an anchored [`TargetLevel::PlanItem`]
    /// comment. A change-review comment about a stored document carries its
    /// stored state (`whole-document`).
    pub reason: Option<TargetReason>,
    /// `true` only when the rung was chosen fail-open, because the source
    /// repository could not say whether the path exists at the head.
    pub unverified: bool,
}

/// `serde` for a [`Link`] as its `rdm:` string. A target is a source
/// link or a plan item, so it is parsed back with no registry: an item by
/// the item-reference grammar ([`crate::item_ref::ItemRef::from_uri`]), a
/// code or commit link by the link grammar over the
/// [base registry](crate::vocabulary::base_registry).
mod link_string {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::item_ref::ItemRef;
    use rdm_kernel::link::Link;

    pub(super) fn serialize<S: Serializer>(link: &Link, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(link)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Link, D::Error> {
        let text = String::deserialize(deserializer)?;
        if let Some(item) = ItemRef::from_uri(&text) {
            return Ok(Link::Doc(item.doc_ref()));
        }
        rdm_kernel::link::parse_in(crate::vocabulary::base_registry(), &text)
            .map_err(serde::de::Error::custom)
    }
}

/// A part of a document anchored on a code location, as the part's owner
/// reports it: the document, the part's number, and its coarsest true
/// target. `rdm_ext_links::ops::code_annotations` takes these as data and
/// labels each `<document>#<part-name>-<part>`.
#[derive(Debug, Clone, PartialEq)]
pub struct PartAnnotation {
    /// The document the part belongs to.
    pub document: DocRef,
    /// The part's number.
    pub part: u32,
    /// The part's target.
    pub target: CommentTarget,
}

/// The error naming missing document `doc`: what its kind in `kinds`
/// declares as [`KindHooks::missing`](rdm_kernel::kind::KindHooks::missing), or
/// [`Error::DocumentNotFound`] for a kind that declares none or that `kinds`
/// does not register.
///
/// # Examples
///
/// ```
/// use rdm_core::error::Error;
/// use rdm_kernel::error::ViewError;
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_core::kind_links::missing;
///
/// fn no_widget(doc: &DocRef) -> ViewError {
///     ViewError::new(Error::DocumentNotFound(format!("no widget called {}", doc.id())))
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
///     hooks: KindHooks { missing: Some(no_widget), ..KindHooks::NONE },
///     parts: None,
/// }).unwrap();
/// let widget = missing(&kinds, &DocRef::new("widget", "bolt"));
/// assert!(matches!(widget, Error::DocumentNotFound(text) if text == "no widget called bolt"));
/// let gadget = missing(&kinds, &DocRef::new("gadget", "g"));
/// assert!(matches!(gadget, Error::DocumentNotFound(label) if label == "gadget/g"));
/// ```
#[must_use]
pub fn missing(kinds: &KindRegistry, doc: &DocRef) -> Error {
    match kinds.kind(doc.kind()).and_then(|kind| kind.hooks().missing) {
        Some(missing) => rdm_kernel::Error::ViewRefused(missing(doc)).into(),
        None => Error::DocumentNotFound(doc.label()),
    }
}
