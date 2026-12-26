//! The JSON `rdm guidance list`, `rdm guidance show` and `rdm guidance units`
//! print with `--format json`, and the operations `guidance.list`,
//! `guidance.show` and `guidance.units` return.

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

/// One rule in a [`DocumentJson`] or a [`SweepJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorJson {
    /// Its ID.
    pub id: String,
    /// Its title.
    pub title: String,
}

/// What a sweep for violations looks at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SweepJson {
    /// The full SHA of the revision the documents and files were read at.
    pub revision: String,
    /// The guidance location, as `guidance.documents` configures it.
    pub location: String,
    /// Whether no file is at the location, so that there is no rule to look
    /// for.
    pub fallback: bool,
    /// How many days before the revision a commit counts.
    pub days: u32,
    /// How many directories of a path name its module.
    pub depth: usize,
    /// How many lines a unit may have, unless it is one file; always
    /// serialized, `null` when units were not cut.
    pub max_lines: Option<u64>,
    /// Whether the units were taken from different modules and rules.
    pub spread: bool,
    /// How many units there are, those that were not taken included.
    pub total: usize,
    /// The units, the most promising first.
    pub units: Vec<UnitJson>,
    /// The rules looked at that have no unit, by document path and in the
    /// order of the document.
    pub left_out: Vec<LeftOutJson>,
}

/// One rule to look for in one module, in a [`SweepJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitJson {
    /// Its place in the ranking of all units, from 1.
    pub rank: usize,
    /// The rule.
    pub rule: AnchorJson,
    /// The document that states it.
    pub document: RuleDocumentJson,
    /// The directory all its files are beneath, or `.` for files at the
    /// repository root.
    pub module: String,
    /// Which part of the module it has, from 1.
    pub part: usize,
    /// How many parts the module was cut into; 1 when it was not.
    pub parts: usize,
    /// The files: in the order to read them when units were cut, and in path
    /// order otherwise.
    pub files: Vec<String>,
    /// How many commits of the window changed one of the files.
    pub commits: u64,
    /// How many lines the files have together.
    pub lines: u64,
    /// `commits` times `lines`.
    pub score: u64,
}

/// The document of a rule in a [`SweepJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleDocumentJson {
    /// Its path, from the source repository's root.
    pub path: String,
    /// Its title.
    pub title: String,
    /// `architecture` or `practice`.
    pub kind: String,
}

/// One rule in a [`SweepJson`] that has no unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOutJson {
    /// The rule.
    pub rule: AnchorJson,
    /// The document that states it.
    pub document: RuleDocumentJson,
    /// Why it has none.
    pub reason: LeftOutReason,
}

/// Why a rule has no unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LeftOutReason {
    /// Its document names no scope, and the rule was not asked for by name.
    NoScope,
    /// The scope of its document matches no file.
    NoFile,
}

impl From<&Anchor> for AnchorJson {
    fn from(anchor: &Anchor) -> AnchorJson {
        AnchorJson {
            id: anchor.id.clone(),
            title: anchor.title.clone(),
        }
    }
}

impl From<&GuidanceDocument> for RuleDocumentJson {
    fn from(document: &GuidanceDocument) -> RuleDocumentJson {
        RuleDocumentJson {
            path: document.path.clone(),
            title: document.title.clone(),
            kind: document.kind.to_string(),
        }
    }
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
            anchors: document.anchors.iter().map(AnchorJson::from).collect(),
            body: with_body.then_some(document.body),
        }
    }
}
