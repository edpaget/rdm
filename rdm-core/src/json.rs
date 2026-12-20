/// Serializable JSON output types for CLI and API consumers.
///
/// These structs combine frontmatter fields with contextual identifiers
/// (slug, stem, project, roadmap) and optional body content, producing
/// a stable JSON contract for scripts and agents.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::ReviewTarget;

/// A back-reference to a plan, embedded in the phase or task it implements.
///
/// It is also how another extension reads a plan `plan.list` reports: the
/// summary's other keys are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRefJson {
    /// Plan slug.
    pub slug: String,
    /// Human-readable title.
    pub title: String,
    /// Current status, as the plan's document stores it (`draft`,
    /// `approved`, ...).
    pub status: String,
}

// ---------------------------------------------------------------------------
// Info types
// ---------------------------------------------------------------------------

/// What `rdm` actually resolved for the current environment: the plan repo
/// root, the selected project (if any), the defaults that would govern an
/// unqualified command, and the running binary's version and path. Powers
/// `rdm info --format json`, the single-call discovery contract an editor or
/// plugin integration resolves
/// `{root, project, default_branch, default_format, version, binary}`
/// against.
#[derive(Debug, Clone, Serialize)]
pub struct InfoJson {
    /// The resolved plan repo root path.
    pub root: String,
    /// The resolved project, if one could be determined. Omitted (not
    /// `null`) when no project resolves, so a plugin can detect "no project
    /// selected here" by the key's absence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The default branch that would govern review- and land-time behavior.
    pub default_branch: String,
    /// The default output format that would govern an unqualified command.
    pub default_format: String,
    /// The running rdm binary's crate version (e.g. `0.22.2`).
    pub version: String,
    /// The running rdm binary's path, as reported by the OS. Omitted (not
    /// `null`) when the OS cannot report it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

/// The `(ref, review_ref)` pair of a roadmap, phase, or task target: its
/// item reference (the grammar `rdm worktree` accepts) and its review-target
/// label (the form `rdm review --on` accepts).
///
/// Public so the tasks extension's JSON (`rdm_ext_tasks::json`) spells a
/// task's pair exactly as the roadmap and phase JSON here spell theirs.
///
/// # Panics
///
/// Panics if `target` is not a roadmap, phase or task item, which has no
/// item reference.
#[must_use]
pub fn refs(target: &ReviewTarget) -> (String, String) {
    (
        target
            .item_ref()
            .expect("a roadmap, phase, or task always has an item ref"),
        target.label(),
    )
}

/// The JSON `(reason, reason_note)` pair for a target's
/// [`TargetReason`](crate::kind_links::TargetReason) — the one mapping
/// shared by `rdm_ext_reviews::json::CommentTargetJson` and
/// `rdm_ext_links::json::CodeAnnotationJson`, so a review
/// comment's target and a code annotation word a reason identically.
///
/// ```
/// use rdm_core::json::target_reason_json;
/// use rdm_core::kind_links::TargetReason;
///
/// assert_eq!(target_reason_json(None), (None, None));
/// assert_eq!(
///     target_reason_json(Some(&TargetReason::NotRecorded)),
///     (Some("not-recorded".to_string()), None)
/// );
/// ```
#[must_use]
pub fn target_reason_json(
    reason: Option<&crate::kind_links::TargetReason>,
) -> (Option<String>, Option<String>) {
    use crate::kind_links::TargetReason;
    match reason {
        None => (None, None),
        Some(TargetReason::Stored(state)) => (Some(state.as_str().to_string()), None),
        Some(TargetReason::NotRecorded) => (Some(ANCHOR_STATE_NOT_RECORDED.to_string()), None),
        Some(TargetReason::Ineligible(note)) => {
            (Some("ineligible".to_string()), Some(note.clone()))
        }
    }
}

/// The JSON reading of an absent `anchor_state` on an anchorless comment.
///
/// Reserved: it is never an [`AnchorState`](crate::model::AnchorState)
/// value, and `AnchorState::from_str` rejects it.
pub const ANCHOR_STATE_NOT_RECORDED: &str = "not-recorded";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_json_omits_project_when_none() {
        let info = InfoJson {
            root: "/tmp/plan-repo".to_string(),
            project: None,
            default_branch: "main".to_string(),
            default_format: "human".to_string(),
            version: "1.2.3".to_string(),
            binary: None,
        };
        let v = serde_json::to_value(&info).unwrap();
        assert!(
            v.get("project").is_none(),
            "the 'project' key must be absent entirely when unresolved, not present as null: {v}"
        );
        assert_eq!(v["root"], "/tmp/plan-repo");
        assert_eq!(v["default_branch"], "main");
        assert_eq!(v["default_format"], "human");
        assert_eq!(v["version"], "1.2.3", "version is always present: {v}");
        assert!(
            v.get("binary").is_none(),
            "the 'binary' key must be absent entirely when unknown, not present as null: {v}"
        );
    }

    #[test]
    fn info_json_includes_project_when_some() {
        let info = InfoJson {
            root: "/tmp/plan-repo".to_string(),
            project: Some("rdm".to_string()),
            default_branch: "main".to_string(),
            default_format: "json".to_string(),
            version: "1.2.3".to_string(),
            binary: Some("/usr/local/bin/rdm".to_string()),
        };
        let v = serde_json::to_value(&info).unwrap();
        assert_eq!(v["project"], "rdm");
        assert_eq!(v["version"], "1.2.3");
        assert_eq!(v["binary"], "/usr/local/bin/rdm");
    }
}

// ---------------------------------------------------------------------------
// History (`rdm phase history` / `rdm task history`)
// ---------------------------------------------------------------------------

/// Whether a history entry's stored text parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryEntryState {
    /// The revision parsed; `frontmatter` and `body` are present.
    Parsed,
    /// The revision did not parse; `error` says why.
    Unparseable,
    /// The revision deleted (or moved away) the document.
    Removed,
}

/// One revision of a phase's or task's history.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntryJson<T> {
    /// The revision id (a commit SHA).
    pub sha: String,
    /// When the revision was committed.
    pub committed_at: DateTime<Utc>,
    /// The revision's one-line summary.
    pub summary: String,
    /// Whether the stored text parsed.
    pub state: HistoryEntryState,
    /// The frontmatter at that revision, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontmatter: Option<T>,
    /// The body at that revision, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Why the revision did not parse, when it did not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Renders one [`crate::ops::history::HistoryEntry`] for JSON output; the
/// core error becomes its display text only here, at the output boundary.
#[must_use]
pub fn history_entry_to_json<T: Clone>(
    entry: &crate::ops::history::HistoryEntry<T>,
) -> HistoryEntryJson<T> {
    use crate::ops::history::HistoryEntry;
    let rev = entry.revision();
    let (state, frontmatter, body, error) = match entry {
        HistoryEntry::Parsed { document, .. } => (
            HistoryEntryState::Parsed,
            Some(document.frontmatter.clone()),
            Some(document.body.clone()),
            None,
        ),
        HistoryEntry::Unparseable { error, .. } => (
            HistoryEntryState::Unparseable,
            None,
            None,
            Some(error.to_string()),
        ),
        HistoryEntry::Removed { .. } => (HistoryEntryState::Removed, None, None, None),
    };
    HistoryEntryJson {
        sha: rev.sha.clone(),
        committed_at: rev.committed_at,
        summary: rev.summary.clone(),
        state,
        frontmatter,
        body,
        error,
    }
}
