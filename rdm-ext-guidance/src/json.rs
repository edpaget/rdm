//! The JSON `rdm guidance list` and `rdm guidance show` print with
//! `--format json`, and the `guidance.list` and `guidance.show` operations
//! return.

use serde::{Deserialize, Serialize};

use crate::document::{Anchor, GuidanceDocument};

/// The guidance documents a selection picked out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionJson {
    /// The full SHA of the revision the documents were read at.
    pub revision: String,
    /// The guidance location, as `guidance.documents` configures it.
    pub location: String,
    /// Whether no file is at the location, so that the one document, if
    /// any, is the project's instructions file instead.
    pub fallback: bool,
    /// The documents, in path order.
    pub documents: Vec<DocumentJson>,
}

/// One document in a [`SelectionJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentJson {
    /// Its path, from the source repository's root.
    pub path: String,
    /// Its title.
    pub title: String,
    /// `architecture`, `practice` or `premise`.
    pub kind: String,
    /// Whether it is marked as the project's trust model; always serialized,
    /// so a reader can tell an unmarked document from an rdm that knows no
    /// mark.
    #[serde(default)]
    pub trust_model: bool,
    /// The stages it applies to.
    pub stages: Vec<String>,
    /// The globs of the paths it applies to; always serialized, `null` when
    /// it applies to the whole repository.
    pub scope: Option<Vec<String>>,
    /// The reviewers it is routed to, the defaults filled in.
    pub reviewers: Vec<String>,
    /// The rules it names.
    pub anchors: Vec<AnchorJson>,
    /// Its text after the frontmatter; `guidance.show` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// One rule in a [`DocumentJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorJson {
    /// Its ID.
    pub id: String,
    /// Its title.
    pub title: String,
}

impl DocumentJson {
    /// `document`, with its text under `with_body`.
    #[must_use]
    pub fn new(document: GuidanceDocument, with_body: bool) -> DocumentJson {
        let strings = |patterns: Vec<&str>| patterns.into_iter().map(str::to_string).collect();
        DocumentJson {
            path: document.path,
            title: document.title,
            kind: document.kind.to_string(),
            trust_model: document.trust_model,
            stages: document.stages.iter().map(ToString::to_string).collect(),
            scope: document.scope.map(|scope| strings(scope.patterns())),
            reviewers: document.reviewers.iter().map(ToString::to_string).collect(),
            anchors: document
                .anchors
                .into_iter()
                .map(|Anchor { id, title }| AnchorJson { id, title })
                .collect(),
            body: with_body.then_some(document.body),
        }
    }
}
