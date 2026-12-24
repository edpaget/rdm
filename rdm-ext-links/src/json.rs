//! The JSON shapes of the link commands: a resolved `rdm:` link
//! (`link resolve`, `link list`), a backlink and a code annotation
//! (`backlinks`), the `link check` report, and what `migrate links`
//! changed. A stable contract for scripts and agents.

use std::borrow::Cow;

use serde::Serialize;

use crate::ops::{BacklinkEntry, ReferringDoc, Resolved};
use rdm_core::json::target_reason_json;
use rdm_kernel::link::CodeFragment;

/// The documented JSON shape for a resolved `rdm:` link: `kind` is always
/// present, every other field is present only when it applies to that kind
/// (`path`/`exists` for `"item"`; `path`/`rev`/`line`/`end_line`/`heading`/
/// `web_url` for `"code"`; `rev`/`web_url` for `"commit"`) — see [`resolved_to_json`].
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
    /// Code kind only: the slug of the heading, if the link named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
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
/// list`) computes it from the kind registry's `doc_path`, resolving a numeric phase stem first, and passes it through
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
            heading: None,
            web_url: None,
            exists: Some(*exists),
            reason: None,
        },
        Resolved::Code {
            path,
            rev,
            fragment,
            web_url,
        } => {
            let lines = fragment.as_ref().and_then(CodeFragment::lines);
            ResolvedLinkJson {
                kind: "code",
                path: Some(path.clone()),
                rev: rev.clone(),
                line: lines.map(|(start, _)| start),
                end_line: lines.and_then(|(_, end)| end),
                heading: heading_of(fragment.as_ref()),
                web_url: web_url.clone(),
                exists: None,
                reason: None,
            }
        }
        Resolved::Commit { rev, web_url } => ResolvedLinkJson {
            kind: "commit",
            path: None,
            rev: Some(rev.clone()),
            line: None,
            end_line: None,
            heading: None,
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
            heading: None,
            web_url: None,
            exists: None,
            reason: Some(reason.clone()),
        },
    }
}

/// The slug of the heading `fragment` names, if it names one.
fn heading_of(fragment: Option<&CodeFragment>) -> Option<String> {
    fragment.and_then(CodeFragment::heading).map(str::to_string)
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
/// transitive one) instead — see [`crate::ops::BacklinkRef`].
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
    pub field: Option<Cow<'static, str>>,
    /// The intermediate document a transitive reference was reached
    /// through, as a `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// The JSON provenance keys of one [`crate::ops::BacklinkRef`]: a body
/// link's `range_start`/`range_end`, or a frontmatter reference's `field`
/// and (for a transitive one) `via` URI. Shared by every JSON shape that
/// carries a `BacklinkRef`.
struct BacklinkRefJsonParts {
    range_start: Option<usize>,
    range_end: Option<usize>,
    field: Option<Cow<'static, str>>,
    via: Option<String>,
}

fn backlink_ref_json_parts(reference: &crate::ops::BacklinkRef) -> BacklinkRefJsonParts {
    match reference {
        crate::ops::BacklinkRef::Body { byte_range } => BacklinkRefJsonParts {
            range_start: Some(byte_range.start),
            range_end: Some(byte_range.end),
            field: None,
            via: None,
        },
        crate::ops::BacklinkRef::Field { field, via } => BacklinkRefJsonParts {
            range_start: None,
            range_end: None,
            field: Some(field.clone()),
            via: via.as_ref().map(|r| format!("rdm:{}", r.label())),
        },
        crate::ops::BacklinkRef::Anchor => BacklinkRefJsonParts {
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
/// [`CodeAnnotation`](crate::ops::CodeAnnotation).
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
    pub field: Option<Cow<'static, str>>,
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
    /// The slug of the annotated heading. Present exactly when the
    /// annotation names one, never beside `lines`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// `range`, `heading`, `file` or `commit`. Always present.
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

/// The JSON spelling of a [`BacklinkRef`](crate::ops::BacklinkRef)'s kind.
fn found_in(reference: &crate::ops::BacklinkRef) -> &'static str {
    match reference {
        crate::ops::BacklinkRef::Body { .. } => "body",
        crate::ops::BacklinkRef::Field { .. } => "field",
        crate::ops::BacklinkRef::Anchor => "anchor",
    }
}

/// Builds a [`CodeAnnotationJson`] from a
/// [`CodeAnnotation`](crate::ops::CodeAnnotation).
#[must_use]
pub fn code_annotation_to_json(annotation: &crate::ops::CodeAnnotation) -> CodeAnnotationJson {
    let BacklinkRefJsonParts {
        range_start,
        range_end,
        field,
        via,
    } = backlink_ref_json_parts(&annotation.reference);
    let (path, rev, fragment) = match &annotation.link {
        rdm_kernel::link::Link::Code {
            path,
            rev,
            fragment,
        } => (Some(path.clone()), rev.clone(), fragment.as_ref()),
        rdm_kernel::link::Link::Commit { rev } => (None, Some(rev.clone()), None),
        rdm_kernel::link::Link::Doc(_) | rdm_kernel::link::Link::Part { .. } => (None, None, None),
    };
    let lines = fragment
        .and_then(CodeFragment::lines)
        .map(|(start, end)| LineRangeJson {
            start,
            end: end.unwrap_or(start),
        });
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
        heading: heading_of(fragment),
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

/// One code link to a heading its file lacks at its pinned revision, in
/// JSON.
#[derive(Debug, Clone, Serialize)]
pub struct MissingHeadingJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// Path to the file, relative to the source repository root.
    pub path: String,
    /// The slug of the heading the link names.
    pub heading: String,
    /// The revision the file was read at.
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
    pub field: Option<Cow<'static, str>>,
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
    /// Code links to a heading their file lacks at the pinned revision.
    /// Always serialized (empty when none).
    pub missing_headings: Vec<MissingHeadingJson>,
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
/// [`LinkCheckReport`](crate::ops::LinkCheckReport).
///
/// `on` is the `--on` reference the check was scoped to (as passed on the
/// command line), or `None` for a project-wide check.
#[must_use]
pub fn link_check_report_to_json(
    report: &crate::ops::LinkCheckReport,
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
        missing_headings: report
            .missing_headings
            .iter()
            .map(|m| MissingHeadingJson {
                document: m.document.clone(),
                range_start: m.byte_range.start,
                range_end: m.byte_range.end,
                path: m.path.clone(),
                heading: m.heading.clone(),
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
    pub fn new(migration: &crate::migrate::LinkMigration, dry_run: bool) -> Self {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A registry of made-up kinds: `ticket`, referred to by `slug`, and
    /// `note`, whose `comments` are parts. Nothing here names a kind rdm
    /// itself stores.
    fn fixture_kinds() -> &'static rdm_kernel::kind::KindRegistry {
        use rdm_core::vocabulary::ACTIVE;
        use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Parts, Roles};

        static KINDS: std::sync::LazyLock<KindRegistry> = std::sync::LazyLock::new(|| {
            let mut kinds = rdm_core::vocabulary::base_registry().clone();
            for spec in [
                KindSpec {
                    name: "ticket",
                    id: "{ticket}",
                    layouts: &[Layout {
                        name: ACTIVE,
                        template: "projects/{project}/tickets/{ticket}.md",
                    }],
                    aliases: &[],
                    roles: Roles {
                        ref_keys: &["slug"],
                        ..Roles::default()
                    },
                    references: &[],
                    view_check: None,
                    hooks: KindHooks::NONE,
                    parts: None,
                },
                KindSpec {
                    name: "note",
                    id: "{note}",
                    layouts: &[Layout {
                        name: ACTIVE,
                        template: "projects/{project}/notes/{note}.md",
                    }],
                    aliases: &[],
                    roles: Roles {
                        ref_keys: &["id"],
                        ..Roles::default()
                    },
                    references: &[],
                    view_check: None,
                    hooks: KindHooks::NONE,
                    parts: Some(Parts {
                        field: "comments",
                        name: "comment",
                        number: "id",
                        body: "body",
                        fragment: Some("c"),
                    }),
                },
            ] {
                kinds
                    .register(spec)
                    .expect("the fixture kinds are well formed");
            }
            kinds
        });
        &KINDS
    }

    /// The referring document of fixture kind `kind`, or its part `part`.
    fn referring(kind: &str, id: impl Into<String>, part: Option<u32>) -> ReferringDoc {
        ReferringDoc::new(
            fixture_kinds(),
            &rdm_kernel::kind::DocRef::new(kind, id),
            part,
        )
        .unwrap()
    }

    #[test]
    fn link_check_report_to_json_maps_diagnostics_distinctly_from_dangling() {
        use crate::ops::{CheckDiagnostic, LinkCheckReport};
        use rdm_kernel::link::LinkParseError;

        let report = LinkCheckReport {
            links_checked: 0,
            dangling: Vec::new(),
            code_links: Vec::new(),
            diagnostics: vec![CheckDiagnostic {
                document: referring("ticket", "malformed".to_string(), None),
                diagnostic: rdm_kernel::link::LinkDiagnostic {
                    range: 5..20,
                    uri: "rdm:foo/bar".to_string(),
                    error: LinkParseError::UnknownKind {
                        uri: "rdm:foo/bar".to_string(),
                        kind: "foo".to_string(),
                        known: vec!["ticket".to_string()],
                    },
                },
            }],
            missing_at_rev: Vec::new(),
            missing_headings: Vec::new(),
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
        use crate::ops::{CommitLinkFinding, LinkCheckReport};

        let finding = CommitLinkFinding {
            document: referring("ticket", "landed".to_string(), None),
            reference: crate::ops::BacklinkRef::Body { byte_range: 3..30 },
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
        assert_eq!(entry["kind"], "ticket");
        assert_eq!(entry["slug"], "landed");
        assert_eq!(entry["range_start"], 3);
        assert_eq!(entry["range_end"], 30);
        assert!(entry.get("field").is_none(), "{entry}");
    }

    #[test]
    fn link_check_report_to_json_carries_a_structural_commit_ref_by_field() {
        use crate::ops::{CommitLinkFinding, LinkCheckReport};

        let finding = CommitLinkFinding {
            document: referring("note", "2026-07-01-1430-a1b2".to_string(), None),
            reference: crate::ops::BacklinkRef::Field {
                field: "base".into(),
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
        assert_eq!(entry["kind"], "note");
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
        level: rdm_core::kind_links::TargetLevel,
        reason: Option<rdm_core::kind_links::TargetReason>,
    ) -> crate::ops::CodeAnnotation {
        crate::ops::CodeAnnotation {
            document: referring("note", "r1".to_string(), Some(2)),
            reference: crate::ops::BacklinkRef::Anchor,
            link: rdm_kernel::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: Some("a".repeat(40)),
                fragment: lines.map(|(start, end)| CodeFragment::Lines(start, end)),
            },
            level,
            reason,
            unverified: false,
        }
    }

    #[test]
    fn code_annotation_to_json_describes_every_level_and_reason() {
        use rdm_core::kind_links::{TargetLevel, TargetReason};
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
                "kind": "note",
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
            Some(TargetReason::Stored(
                rdm_core::model::AnchorState::OutsideHunk,
            )),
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
        ineligible.link = rdm_kernel::link::Link::Commit { rev: head.clone() };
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
        let body = crate::ops::CodeAnnotation {
            document: referring("ticket", "t".to_string(), None),
            reference: crate::ops::BacklinkRef::Body { byte_range: 4..30 },
            link: rdm_kernel::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: None,
                fragment: Some(CodeFragment::Lines(1, None)),
            },
            level: rdm_core::kind_links::TargetLevel::Range,
            reason: None,
            unverified: false,
        };
        let v = serde_json::to_value(code_annotation_to_json(&body)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "ticket",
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

        let heading = crate::ops::CodeAnnotation {
            link: rdm_kernel::link::Link::Code {
                path: "docs/guide.md".to_string(),
                rev: None,
                fragment: Some(CodeFragment::Heading("usage".to_string())),
            },
            level: rdm_core::kind_links::TargetLevel::Heading,
            ..body
        };
        assert_eq!(
            serde_json::to_value(code_annotation_to_json(&heading)).unwrap(),
            serde_json::json!({
                "kind": "ticket",
                "slug": "t",
                "found_in": "body",
                "range_start": 4,
                "range_end": 30,
                "link": "rdm:src/docs/guide.md#usage",
                "path": "docs/guide.md",
                "heading": "usage",
                "level": "heading",
                "unverified": false,
            })
        );
    }
}
