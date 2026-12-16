/// Serializable JSON output types for CLI and API consumers.
///
/// These structs combine frontmatter fields with contextual identifiers
/// (slug, stem, project, roadmap) and optional body content, producing
/// a stable JSON contract for scripts and agents.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::ResolvedValue;
use crate::document::Document;
use crate::model::{Plan, PlanStatus, Project, ReviewTarget};
use crate::ops::links::{BacklinkEntry, ReferringDoc, Resolved};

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
    /// Current status.
    pub status: PlanStatus,
}

// ---------------------------------------------------------------------------
// Project types
// ---------------------------------------------------------------------------

/// Full project detail with body.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectJson {
    /// Project slug.
    pub name: String,
    /// Human-readable title.
    pub title: String,
    /// Markdown body content.
    pub body: String,
    /// The code repository this project's `rdm:src/` links and `change/<ref>`
    /// reviews resolve against, when one is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::model::Source>,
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

/// Build a [`PlanRefJson`] back-reference from a plan document and its slug,
/// for embedding in the phase or task the plan implements.
pub fn plan_ref_to_json(slug: &str, doc: &Document<Plan>) -> PlanRefJson {
    PlanRefJson {
        slug: slug.to_string(),
        title: doc.frontmatter.title.clone(),
        status: doc.frontmatter.status,
    }
}

/// Build a [`ProjectJson`] from a project document.
pub fn project_to_json(doc: &Document<Project>) -> ProjectJson {
    let fm = &doc.frontmatter;
    ProjectJson {
        name: fm.name.clone(),
        title: fm.title.clone(),
        body: doc.body.clone(),
        source: fm.source.clone(),
    }
}

/// The JSON `(reason, reason_note)` pair for a target's
/// [`TargetReason`](crate::kind_links::TargetReason) — the one mapping
/// shared by `rdm_ext_reviews::json::CommentTargetJson` and
/// [`CodeAnnotationJson`], so a review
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

// ---------------------------------------------------------------------------
// Link types
// ---------------------------------------------------------------------------

/// The documented JSON shape for a resolved `rdm:` link: `kind` is always
/// present, every other field is present only when it applies to that kind
/// (`path`/`exists` for `"item"`; `path`/`rev`/`line`/`end_line`/`web_url`
/// for `"code"`; `rev`/`web_url` for `"commit"`) — see [`resolved_to_json`].
#[derive(Debug, Clone, Serialize)]
pub struct ResolvedLinkJson {
    /// `"item"`, `"code"`, `"commit"`, or `"broken"`.
    pub kind: &'static str,
    /// Item kind: the plan-repo-relative path to the target document.
    /// Code kind: the source path, relative to the source repository root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Code and commit kinds: the resolved revision (for a commit, the SHA
    /// exactly as the link wrote it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// Code kind only: the start line, if the link named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Code kind only: the end line, if the link named a range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// Code and commit kinds: the GitHub-style web URL (`/blob/…` for code,
    /// `/commit/<sha>` for a commit), if the project has a `source`
    /// configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    /// Item kind only: whether the target currently exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
    /// Broken kind only: why resolution could not proceed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Builds the documented flat JSON shape for a [`Resolved`] link.
///
/// `item_path` is supplied by the caller for [`Resolved::Item`] — core's
/// [`Resolved`] type doesn't carry a path (see `resolve_item_link`'s doc
/// comment), so a caller that wants one (`rdm-cli`'s `link resolve`/`link
/// list`) computes it via [`crate::paths::roadmap_path`]/`phase_path`/
/// `task_path`, resolving a numeric phase stem first, and passes it through
/// here. Ignored for `Resolved::Code`/`Resolved::Commit`/`Resolved::Broken`.
#[must_use]
pub fn resolved_to_json(resolved: &Resolved, item_path: Option<&str>) -> ResolvedLinkJson {
    match resolved {
        Resolved::Item { exists, .. } => ResolvedLinkJson {
            kind: "item",
            path: item_path.map(str::to_string),
            rev: None,
            line: None,
            end_line: None,
            web_url: None,
            exists: Some(*exists),
            reason: None,
        },
        Resolved::Code {
            path,
            rev,
            lines,
            web_url,
        } => ResolvedLinkJson {
            kind: "code",
            path: Some(path.clone()),
            rev: rev.clone(),
            line: lines.map(|(start, _)| start),
            end_line: lines.and_then(|(_, end)| end),
            web_url: web_url.clone(),
            exists: None,
            reason: None,
        },
        Resolved::Commit { rev, web_url } => ResolvedLinkJson {
            kind: "commit",
            path: None,
            rev: Some(rev.clone()),
            line: None,
            end_line: None,
            web_url: web_url.clone(),
            exists: None,
            reason: None,
        },
        Resolved::Broken { reason } => ResolvedLinkJson {
            kind: "broken",
            path: None,
            rev: None,
            line: None,
            end_line: None,
            web_url: None,
            exists: None,
            reason: Some(reason.clone()),
        },
    }
}

/// One outgoing link from a document, resolved — the JSON shape `rdm-cli`'s
/// `link list` emits per entry.
#[derive(Debug, Clone, Serialize)]
pub struct OutgoingLinkJson {
    /// The raw `rdm:` URI text, as written in the document.
    pub uri: String,
    /// The resolved link.
    #[serde(flatten)]
    pub resolved: ResolvedLinkJson,
}

/// Builds an [`OutgoingLinkJson`] from a link's raw URI text and its already
/// [`resolved_to_json`]-mapped resolution.
#[must_use]
pub fn outgoing_link_to_json(uri: &str, resolved: ResolvedLinkJson) -> OutgoingLinkJson {
    OutgoingLinkJson {
        uri: uri.to_string(),
        resolved,
    }
}

/// One document referencing a backlink target, in JSON.
///
/// `range_start`/`range_end` are present for a body link and omitted for a
/// frontmatter reference, which carries `field` (and `via`, for a
/// transitive one) instead — see [`crate::ops::links::BacklinkRef`].
#[derive(Debug, Clone, Serialize)]
pub struct BacklinkEntryJson {
    /// The referencing document.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_start: Option<usize>,
    /// Byte offset of the link's end within that document's body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_end: Option<usize>,
    /// The frontmatter field the reference lives in, for a structural
    /// backlink.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// The intermediate document a transitive reference was reached
    /// through, as a `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// The JSON provenance keys of one [`crate::ops::links::BacklinkRef`]: a body
/// link's `range_start`/`range_end`, or a frontmatter reference's `field`
/// and (for a transitive one) `via` URI. Shared by every JSON shape that
/// carries a `BacklinkRef`.
struct BacklinkRefJsonParts {
    range_start: Option<usize>,
    range_end: Option<usize>,
    field: Option<&'static str>,
    via: Option<String>,
}

fn backlink_ref_json_parts(reference: &crate::ops::links::BacklinkRef) -> BacklinkRefJsonParts {
    match reference {
        crate::ops::links::BacklinkRef::Body { byte_range } => BacklinkRefJsonParts {
            range_start: Some(byte_range.start),
            range_end: Some(byte_range.end),
            field: None,
            via: None,
        },
        crate::ops::links::BacklinkRef::Field { field, via } => BacklinkRefJsonParts {
            range_start: None,
            range_end: None,
            field: Some(*field),
            via: via.as_ref().map(|r| format!("rdm:{}", r.label())),
        },
        crate::ops::links::BacklinkRef::Anchor => BacklinkRefJsonParts {
            range_start: None,
            range_end: None,
            field: None,
            via: None,
        },
    }
}

/// An inclusive line range in JSON: a single line has `end == start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LineRangeJson {
    /// First line (1-based).
    pub start: u32,
    /// Last line (1-based, inclusive).
    pub end: u32,
}

/// One document or review comment annotating a code location, in JSON —
/// an entry of `rdm backlinks rdm:src…`'s array, shaped for a UI consumer:
/// every key's presence is stated rather than inferred.
///
/// Built by [`code_annotation_to_json`] from a
/// [`CodeAnnotation`](crate::ops::links::CodeAnnotation).
#[derive(Debug, Clone, Serialize)]
pub struct CodeAnnotationJson {
    /// The annotating document (`kind` plus its identity; a review comment
    /// carries `id` and `comment`).
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Where in that document the annotation was found: `body` (an
    /// `rdm:src` link in its markdown), `field` (a change review's
    /// `head`/`base`/`applied_commit`) or `anchor` (a review comment's own
    /// anchor). Always present.
    pub found_in: &'static str,
    /// Byte offset of a body link's start. Body only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_start: Option<usize>,
    /// Byte offset of a body link's end. Body only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_end: Option<usize>,
    /// The frontmatter field a structural reference lives in. Field only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// The intermediate document a transitive reference was reached
    /// through, as an `rdm:` URI. Never set on a code annotation today.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The annotated location as an `rdm:src` link `rdm link resolve`
    /// accepts. Always present.
    pub link: String,
    /// Repo-relative path. Absent at commit level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The revision the annotation is pinned to. Absent for a floating
    /// document link (no `@rev` and no stamped commit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// The annotated line range. Present exactly when the annotation has
    /// one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineRangeJson>,
    /// `range`, `file` or `commit`. Always present.
    pub level: &'static str,
    /// Why a review comment's target is coarser than an intact anchor: its
    /// stored `anchor_state`, `not-recorded`, or `ineligible`. Absent when
    /// intact, and for every document link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The read-time ineligibility note. Only with `reason: "ineligible"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_note: Option<String>,
    /// Whether the comment's rung was chosen fail-open because the source
    /// repository could not say whether its path exists. Always present.
    pub unverified: bool,
}

/// The JSON spelling of a [`BacklinkRef`](crate::ops::links::BacklinkRef)'s kind.
fn found_in(reference: &crate::ops::links::BacklinkRef) -> &'static str {
    match reference {
        crate::ops::links::BacklinkRef::Body { .. } => "body",
        crate::ops::links::BacklinkRef::Field { .. } => "field",
        crate::ops::links::BacklinkRef::Anchor => "anchor",
    }
}

/// Builds a [`CodeAnnotationJson`] from a
/// [`CodeAnnotation`](crate::ops::links::CodeAnnotation).
#[must_use]
pub fn code_annotation_to_json(
    annotation: &crate::ops::links::CodeAnnotation,
) -> CodeAnnotationJson {
    let BacklinkRefJsonParts {
        range_start,
        range_end,
        field,
        via,
    } = backlink_ref_json_parts(&annotation.reference);
    let (path, rev, lines) = match &annotation.link {
        crate::link::Link::Code { path, rev, lines } => (
            Some(path.clone()),
            rev.clone(),
            lines.map(|(start, end)| LineRangeJson {
                start,
                end: end.unwrap_or(start),
            }),
        ),
        crate::link::Link::Commit { rev } => (None, Some(rev.clone()), None),
        crate::link::Link::Doc(_) | crate::link::Link::Part { .. } => (None, None, None),
    };
    let (reason, reason_note) = target_reason_json(annotation.reason.as_ref());
    CodeAnnotationJson {
        document: annotation.document.clone(),
        found_in: found_in(&annotation.reference),
        range_start,
        range_end,
        field,
        via,
        link: annotation.link.to_string(),
        path,
        rev,
        lines,
        level: annotation.level.as_str(),
        reason,
        reason_note,
        unverified: annotation.unverified,
    }
}

/// Builds a [`BacklinkEntryJson`] from a [`BacklinkEntry`].
#[must_use]
pub fn backlink_entry_to_json(entry: &BacklinkEntry) -> BacklinkEntryJson {
    let BacklinkRefJsonParts {
        range_start,
        range_end,
        field,
        via,
    } = backlink_ref_json_parts(&entry.reference);
    BacklinkEntryJson {
        document: entry.document.clone(),
        range_start,
        range_end,
        field,
        via,
    }
}

/// One dangling item link, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct DanglingLinkJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// The raw `rdm:` URI text, as written in the document.
    pub uri: String,
    /// The missing target, in `<kind>/<id>` reference syntax.
    pub target: String,
}

/// One malformed `rdm:` link destination, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct LinkDiagnosticJson {
    /// The document the malformed link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// The raw, unparsed `rdm:` destination text.
    pub uri: String,
    /// Why the destination failed to parse.
    pub error: String,
}

/// One code link found missing at its pinned revision, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct MissingAtRevJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// Path to the file, relative to the source repository root.
    pub path: String,
    /// The revision the path was checked at.
    pub rev: String,
}

/// One commit link (`rdm:src@<sha>`) whose revision did not resolve in the
/// verifying checkout, in JSON. Reported, never failing.
///
/// `range_start`/`range_end` are present for a link written in a body; a
/// change review's structural reference (`head`, `base`, `applied_commit`)
/// carries `field` instead — the same split as [`BacklinkEntryJson`].
#[derive(Debug, Clone, Serialize)]
pub struct UnresolvedCommitJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body, for a
    /// body link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_start: Option<usize>,
    /// Byte offset of the link's end within that document's body, for a
    /// body link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_end: Option<usize>,
    /// The review frontmatter field (`head`, `base`, `applied_commit`) the
    /// reference lives in, for a structural reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// The `rdm:` URI text.
    pub uri: String,
    /// The commit SHA exactly as the link wrote it.
    pub rev: String,
}

/// The full `link check` report, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct LinkCheckReportJson {
    /// The document reference the check was scoped to, or absent for a
    /// project-wide check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Count of successfully-parsed links resolved.
    pub links_checked: usize,
    /// Count of code links found (a caller's path-verification worklist
    /// size).
    pub code_links_checked: usize,
    /// Count of commit links (`rdm:src@<sha>`) found (a caller's
    /// commit-verification worklist size).
    pub commit_links_checked: usize,
    /// Item links whose target does not exist.
    pub dangling: Vec<DanglingLinkJson>,
    /// Malformed `rdm:` destinations found while parsing.
    pub diagnostics: Vec<LinkDiagnosticJson>,
    /// Code links found missing at their pinned revision, distinct from
    /// `dangling` (an item-link concern) and `diagnostics` (a parse-error
    /// concern).
    pub missing_at_rev: Vec<MissingAtRevJson>,
    /// Commit links whose revision did not resolve in the verifying checkout.
    /// Always serialized (empty when none). Non-fatal: never counted toward
    /// the check's exit status.
    pub unresolved_commits: Vec<UnresolvedCommitJson>,
    /// Set when checkout-aware path verification did not run (not inside a
    /// checkout, or built without git support).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_verification_skipped: Option<String>,
}

/// Builds a [`LinkCheckReportJson`] from a
/// [`LinkCheckReport`](crate::ops::links::LinkCheckReport).
///
/// `on` is the `--on` reference the check was scoped to (as passed on the
/// command line), or `None` for a project-wide check.
#[must_use]
pub fn link_check_report_to_json(
    report: &crate::ops::links::LinkCheckReport,
    on: Option<&str>,
) -> LinkCheckReportJson {
    LinkCheckReportJson {
        on: on.map(str::to_string),
        links_checked: report.links_checked,
        code_links_checked: report.code_links.len(),
        commit_links_checked: report.commit_links.len(),
        dangling: report
            .dangling
            .iter()
            .map(|d| DanglingLinkJson {
                document: d.document.clone(),
                range_start: d.byte_range.start,
                range_end: d.byte_range.end,
                uri: d.uri.clone(),
                target: d.target.clone(),
            })
            .collect(),
        diagnostics: report
            .diagnostics
            .iter()
            .map(|d| LinkDiagnosticJson {
                document: d.document.clone(),
                range_start: d.diagnostic.range.start,
                range_end: d.diagnostic.range.end,
                uri: d.diagnostic.uri.clone(),
                error: d.diagnostic.error.to_string(),
            })
            .collect(),
        missing_at_rev: report
            .missing_at_rev
            .iter()
            .map(|m| MissingAtRevJson {
                document: m.document.clone(),
                range_start: m.byte_range.start,
                range_end: m.byte_range.end,
                path: m.path.clone(),
                rev: m.rev.clone(),
            })
            .collect(),
        unresolved_commits: report
            .unresolved_commits
            .iter()
            .map(|c| {
                let parts = backlink_ref_json_parts(&c.reference);
                UnresolvedCommitJson {
                    document: c.document.clone(),
                    range_start: parts.range_start,
                    range_end: parts.range_end,
                    field: parts.field,
                    uri: c.uri.clone(),
                    rev: c.rev.clone(),
                }
            })
            .collect(),
        path_verification_skipped: report.path_verification_skipped.clone(),
    }
}

// ---------------------------------------------------------------------------
// Working-tree types (`rdm status` / `rdm commit` / `rdm discard`)
// ---------------------------------------------------------------------------

/// The kind of an uncommitted change to one path, relative to HEAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChangeKindJson {
    /// A new file not present in HEAD.
    Added,
    /// An existing file whose content differs from HEAD.
    Modified,
    /// A file present in HEAD but missing from the working directory.
    Deleted,
}

/// One uncommitted path and how it differs from HEAD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChangeJson {
    /// Repo-relative path of the file.
    pub path: String,
    /// How the file differs from HEAD.
    pub change: FileChangeKindJson,
}

/// The uncommitted working tree, partitioned by who authored each path.
///
/// Shared by `rdm status`, `rdm commit` and `rdm discard`, so all three
/// describe the same tree the same way. In the whole-tree (`--all`) view
/// every path is in `user` and the other two lists are empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ChangesJson {
    /// Paths this session's changeset authored.
    pub user: Vec<FileChangeJson>,
    /// Dirty paths another live or orphaned changeset claims.
    pub others: Vec<FileChangeJson>,
    /// Dirty paths no changeset claims at all.
    pub unattributed: Vec<FileChangeJson>,
}

/// A merge in progress in the plan repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MergeStateJson {
    /// Number of paths still carrying unresolved conflicts.
    pub unmerged: usize,
}

/// How the local branch compares with its remote tracking branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncStatusJson {
    /// The remote name (e.g. `"origin"`).
    pub remote: String,
    /// The local branch name (e.g. `"main"`).
    pub branch: String,
    /// Commits the local branch has that the remote tracking branch lacks.
    pub ahead: usize,
    /// Commits the remote tracking branch has that the local branch lacks.
    pub behind: usize,
}

/// `rdm status --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusJson {
    /// The uncommitted working tree.
    pub changes: ChangesJson,
    /// The merge in progress, or `null` when there is none.
    pub merge: Option<MergeStateJson>,
    /// The sync state against `remote.default`, or `null` when no default
    /// remote is configured, there is no tracking ref, or it could not be
    /// determined.
    pub sync: Option<SyncStatusJson>,
}

/// `rdm commit --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitJson {
    /// The new commit's full SHA, or `null` when nothing was committed.
    pub commit: Option<String>,
    /// The changeset that was committed, or `null` for a whole-tree
    /// (`--all`) commit.
    pub changeset: Option<String>,
    /// Journaled paths skipped because their file no longer exists; they stay
    /// in the changeset's journal.
    pub skipped: Vec<String>,
    /// The harness-continuity advisory, when this commit is a symptom of a
    /// fragmented session.
    pub advisory: Option<String>,
    /// The working tree as it was before the commit.
    pub changes: ChangesJson,
}

/// `rdm discard --force --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscardJson {
    /// Whether an in-progress merge was aborted first.
    pub merge_aborted: bool,
    /// Paths restored to HEAD (or removed, for a path that was added).
    pub restored: Vec<String>,
    /// Paths left in place because another session changed them since this
    /// changeset last wrote them.
    pub skipped: Vec<String>,
    /// The working tree as it was before the discard.
    pub changes: ChangesJson,
}

// ---------------------------------------------------------------------------
// Link migration
// ---------------------------------------------------------------------------

/// What `rdm migrate links` changed, or would change under `--dry-run`.
#[derive(Debug, Clone, Serialize)]
pub struct MigrateLinksJson {
    /// Whether this is a dry run, which stages nothing.
    pub dry_run: bool,
    /// Every document respelled, in report order.
    pub documents: Vec<MigratedDocumentJson>,
    /// The `min_rdm_version` `rdm.toml` is raised to, or `null` when it is
    /// not raised.
    pub min_rdm_version: Option<String>,
    /// Every bare reference left as written, to be respelled by hand; empty
    /// when there is none.
    pub skipped: Vec<SkippedReferenceJson>,
}

/// One bare reference `rdm migrate links` leaves as written.
#[derive(Debug, Clone, Serialize)]
pub struct SkippedReferenceJson {
    /// The document's path in the plan repo.
    pub path: String,
    /// The project it belongs to.
    pub project: String,
    /// `roadmap`, `plan` or `review`.
    pub kind: &'static str,
    /// The roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference field the entry is in.
    pub field: &'static str,
    /// The entry's bare value, as read.
    pub value: String,
    /// Why it is left: `anchored`, `alias` or `multi-line-block`.
    pub reason: &'static str,
}

/// One document `rdm migrate links` respells.
#[derive(Debug, Clone, Serialize)]
pub struct MigratedDocumentJson {
    /// The document's path in the plan repo.
    pub path: String,
    /// The project it belongs to.
    pub project: String,
    /// `roadmap`, `plan` or `review`.
    pub kind: &'static str,
    /// The roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference fields respelled in it.
    pub fields: Vec<String>,
}

impl MigrateLinksJson {
    /// The JSON report of `migration`; `dry_run` says whether it was staged.
    pub fn new(migration: &crate::ops::migrate::LinkMigration, dry_run: bool) -> Self {
        MigrateLinksJson {
            dry_run,
            documents: migration
                .documents
                .iter()
                .map(|doc| MigratedDocumentJson {
                    path: doc.path.as_str().to_string(),
                    project: doc.project.clone(),
                    kind: doc.kind,
                    id: doc.id.clone(),
                    fields: doc.fields.iter().map(|f| f.to_string()).collect(),
                })
                .collect(),
            min_rdm_version: migration.min_rdm_version.as_ref().map(|v| v.to_string()),
            skipped: migration
                .skipped
                .iter()
                .map(|skip| SkippedReferenceJson {
                    path: skip.path.as_str().to_string(),
                    project: skip.project.clone(),
                    kind: skip.kind,
                    id: skip.id.clone(),
                    field: skip.field,
                    value: skip.value.clone(),
                    reason: skip.reason.as_str(),
                })
                .collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// Configuration: `rdm config get`/`list`, `rdm verify resolve`
// ---------------------------------------------------------------------------

/// One resolved configuration key (`config.get`): its value and where it
/// came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigValueJson {
    /// The configuration key.
    pub key: String,
    /// The resolved value, in the string form `rdm config get` prints.
    pub value: String,
    /// Where the value came from, as `rdm config get` names it
    /// (`repo config`, `environment variable`, …).
    pub source: String,
}

/// Build a [`ConfigValueJson`] from a resolved key.
pub fn config_value_to_json(key: &str, resolved: &ResolvedValue<String>) -> ConfigValueJson {
    ConfigValueJson {
        key: key.to_string(),
        value: resolved.value.clone(),
        source: resolved.source.to_string(),
    }
}

/// One row of `rdm config list` (`config.list`): a set key carries `value`
/// and `source`, an unset key neither, and a key whose resolution failed
/// (an invalid environment override) carries `error` instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigEntryJson {
    /// The configuration key.
    pub key: String,
    /// The resolved value, when the key is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Where the value came from, when the key is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Why the key could not be resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Build a [`ConfigEntryJson`] from one key's resolution, as
/// [`crate::config::resolve_keys`] returns it.
pub fn config_entry_to_json(
    key: &str,
    resolved: &crate::error::Result<Option<ResolvedValue<String>>>,
) -> ConfigEntryJson {
    let (value, source, error) = match resolved {
        Ok(Some(resolved)) => (
            Some(resolved.value.clone()),
            Some(resolved.source.to_string()),
            None,
        ),
        Ok(None) => (None, None, None),
        Err(e) => (None, None, Some(e.to_string())),
    };
    ConfigEntryJson {
        key: key.to_string(),
        value,
        source,
        error,
    }
}

/// `rdm verify resolve --format json`: whether a verification command is
/// configured for the project, and the command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyResolveJson {
    /// The configured command; `null` when none is.
    pub command: Option<String>,
    /// Whether a command is configured — the field callers key off.
    pub resolved: bool,
}

/// Build a [`VerifyResolveJson`] from [`crate::config::resolve_verify`]'s
/// answer.
pub fn verify_resolve_to_json(resolved: Option<&ResolvedValue<String>>) -> VerifyResolveJson {
    let command = resolved.map(|r| r.value.clone());
    VerifyResolveJson {
        resolved: command.is_some(),
        command,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The referring document of builtin kind `kind`, or its part `part`.
    fn referring(
        kind: &str,
        id: impl Into<String>,
        part: Option<u32>,
    ) -> crate::ops::links::ReferringDoc {
        crate::ops::links::ReferringDoc::new(
            crate::builtin_kinds::builtin(),
            &crate::kind::DocRef::new(kind, id),
            part,
        )
        .unwrap()
    }
    #[test]
    fn project_to_json_fields() {
        let doc = Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: None,
            },
            body: "Project description.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let json = project_to_json(&doc);
        assert_eq!(json.name, "acme");
        assert_eq!(json.title, "Acme Corp");
        assert_eq!(json.body, "Project description.");
    }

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

    #[test]
    fn link_check_report_to_json_maps_diagnostics_distinctly_from_dangling() {
        use crate::link::LinkParseError;
        use crate::ops::links::{CheckDiagnostic, LinkCheckReport};

        let report = LinkCheckReport {
            links_checked: 0,
            dangling: Vec::new(),
            code_links: Vec::new(),
            diagnostics: vec![CheckDiagnostic {
                document: referring("task", "malformed".to_string(), None),
                diagnostic: crate::link::LinkDiagnostic {
                    range: 5..20,
                    uri: "rdm:foo/bar".to_string(),
                    error: LinkParseError::UnknownKind {
                        uri: "rdm:foo/bar".to_string(),
                        kind: "foo".to_string(),
                        known: vec!["task".to_string()],
                    },
                },
            }],
            missing_at_rev: Vec::new(),
            commit_links: Vec::new(),
            unresolved_commits: Vec::new(),
            path_verification_skipped: None,
        };

        let json = link_check_report_to_json(&report, None);
        assert_eq!(json.diagnostics.len(), 1);
        assert!(json.dangling.is_empty());
        assert!(json.missing_at_rev.is_empty());
        let diag = &json.diagnostics[0];
        assert_eq!(diag.uri, "rdm:foo/bar");
        assert_eq!(diag.range_start, 5);
        assert_eq!(diag.range_end, 20);
        assert!(
            !diag.error.is_empty(),
            "diagnostic error message must not be empty"
        );

        let v = serde_json::to_value(&json).unwrap();
        assert_eq!(v["diagnostics"][0]["uri"], "rdm:foo/bar");
        assert_eq!(v["dangling"], serde_json::json!([]));
        assert_eq!(v["missing_at_rev"], serde_json::json!([]));
        assert_eq!(v["unresolved_commits"], serde_json::json!([]));
    }

    #[test]
    fn link_check_report_to_json_carries_unresolved_commits() {
        use crate::ops::links::{CommitLinkFinding, LinkCheckReport};

        let finding = CommitLinkFinding {
            document: referring("task", "landed".to_string(), None),
            reference: crate::ops::links::BacklinkRef::Body { byte_range: 3..30 },
            uri: "rdm:src@a1b2c3d".to_string(),
            rev: "a1b2c3d".to_string(),
        };
        let report = LinkCheckReport {
            links_checked: 1,
            commit_links: vec![finding.clone()],
            unresolved_commits: vec![finding],
            ..LinkCheckReport::default()
        };

        let v = serde_json::to_value(link_check_report_to_json(&report, None)).unwrap();
        assert_eq!(v["commit_links_checked"], 1);
        let entry = &v["unresolved_commits"][0];
        assert_eq!(entry["uri"], "rdm:src@a1b2c3d");
        assert_eq!(entry["rev"], "a1b2c3d");
        assert_eq!(entry["kind"], "task");
        assert_eq!(entry["slug"], "landed");
        assert_eq!(entry["range_start"], 3);
        assert_eq!(entry["range_end"], 30);
        assert!(entry.get("field").is_none(), "{entry}");
    }

    #[test]
    fn link_check_report_to_json_carries_a_structural_commit_ref_by_field() {
        use crate::ops::links::{CommitLinkFinding, LinkCheckReport};

        let finding = CommitLinkFinding {
            document: referring("review", "2026-07-01-1430-a1b2".to_string(), None),
            reference: crate::ops::links::BacklinkRef::Field {
                field: "base",
                via: None,
            },
            uri: format!("rdm:src@{}", "b".repeat(40)),
            rev: "b".repeat(40),
        };
        let report = LinkCheckReport {
            links_checked: 1,
            commit_links: vec![finding.clone()],
            unresolved_commits: vec![finding],
            ..LinkCheckReport::default()
        };

        let v = serde_json::to_value(link_check_report_to_json(&report, None)).unwrap();
        let entry = &v["unresolved_commits"][0];
        assert_eq!(entry["kind"], "review");
        assert_eq!(entry["id"], "2026-07-01-1430-a1b2");
        assert_eq!(entry["field"], "base");
        assert!(entry.get("range_start").is_none(), "{entry}");
        assert!(entry.get("range_end").is_none(), "{entry}");
    }

    #[test]
    fn resolved_to_json_maps_commit_kind() {
        let v = serde_json::to_value(resolved_to_json(
            &Resolved::Commit {
                rev: "a1b2c3d".to_string(),
                web_url: Some("https://github.com/org/repo/commit/a1b2c3d".to_string()),
            },
            None,
        ))
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "commit",
                "rev": "a1b2c3d",
                "web_url": "https://github.com/org/repo/commit/a1b2c3d",
            })
        );
    }

    /// A review-comment anchor annotation on `src/lib.rs` at an all-`a`
    /// head, with the given lines, level and reason.
    fn anchor_annotation(
        lines: Option<(u32, Option<u32>)>,
        level: crate::kind_links::TargetLevel,
        reason: Option<crate::kind_links::TargetReason>,
    ) -> crate::ops::links::CodeAnnotation {
        crate::ops::links::CodeAnnotation {
            document: referring("review", "r1".to_string(), Some(2)),
            reference: crate::ops::links::BacklinkRef::Anchor,
            link: crate::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: Some("a".repeat(40)),
                lines,
            },
            level,
            reason,
            unverified: false,
        }
    }

    #[test]
    fn code_annotation_to_json_describes_every_level_and_reason() {
        use crate::kind_links::{TargetLevel, TargetReason};
        let head = "a".repeat(40);

        let range = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            Some((2, Some(3))),
            TargetLevel::Range,
            None,
        )))
        .unwrap();
        assert_eq!(
            range,
            serde_json::json!({
                "kind": "review",
                "id": "r1",
                "comment": 2,
                "found_in": "anchor",
                "link": format!("rdm:src/src/lib.rs@{head}#L2-L3"),
                "path": "src/lib.rs",
                "rev": head,
                "lines": { "start": 2, "end": 3 },
                "level": "range",
                "unverified": false,
            })
        );

        let single = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            Some((7, None)),
            TargetLevel::Range,
            None,
        )))
        .unwrap();
        assert_eq!(single["lines"], serde_json::json!({ "start": 7, "end": 7 }));

        let file = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            None,
            TargetLevel::File,
            Some(TargetReason::Stored(crate::model::AnchorState::OutsideHunk)),
        )))
        .unwrap();
        assert_eq!(file["level"], "file");
        assert_eq!(file["reason"], "outside-hunk");
        assert!(file.get("lines").is_none(), "{file}");
        assert!(file.get("reason_note").is_none(), "{file}");

        let not_recorded = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            None,
            TargetLevel::File,
            Some(TargetReason::NotRecorded),
        )))
        .unwrap();
        assert_eq!(not_recorded["reason"], "not-recorded");

        let mut ineligible = anchor_annotation(
            None,
            TargetLevel::Commit,
            Some(TargetReason::Ineligible(
                "'src' is a directory, not a file".to_string(),
            )),
        );
        ineligible.link = crate::link::Link::Commit { rev: head.clone() };
        let ineligible = serde_json::to_value(code_annotation_to_json(&ineligible)).unwrap();
        assert_eq!(ineligible["level"], "commit");
        assert_eq!(ineligible["reason"], "ineligible");
        assert_eq!(
            ineligible["reason_note"],
            "'src' is a directory, not a file"
        );
        assert_eq!(ineligible["rev"], head.as_str());
        assert!(ineligible.get("path").is_none(), "{ineligible}");
    }

    #[test]
    fn code_annotation_to_json_marks_a_body_entry_with_its_range() {
        let body = crate::ops::links::CodeAnnotation {
            document: referring("task", "t".to_string(), None),
            reference: crate::ops::links::BacklinkRef::Body { byte_range: 4..30 },
            link: crate::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: None,
                lines: Some((1, None)),
            },
            level: crate::kind_links::TargetLevel::Range,
            reason: None,
            unverified: false,
        };
        let v = serde_json::to_value(code_annotation_to_json(&body)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "task",
                "slug": "t",
                "found_in": "body",
                "range_start": 4,
                "range_end": 30,
                "link": "rdm:src/src/lib.rs#L1",
                "path": "src/lib.rs",
                "lines": { "start": 1, "end": 1 },
                "level": "range",
                "unverified": false,
            })
        );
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
