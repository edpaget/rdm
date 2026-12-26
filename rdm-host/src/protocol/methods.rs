//! Each method's params and result.
//!
//! Host to extension: [`InitializeParams`] answered by
//! [`InitializeResult`], [`OpCallParams`] answered by the operation's
//! output value, [`EventParams`] answered by a
//! [`Verdict`](crate::event::Verdict), and [`OpRenderParams`] answered by
//! [`OpRenderResult`].
//!
//! Extension to host: one params struct per `host/*` method, named after
//! it; the result of each is documented on its params. A method that takes
//! no params ([`method::KINDS`](super::method::KINDS),
//! [`method::PLAN_LOCATION`](super::method::PLAN_LOCATION),
//! [`method::HEAD`](super::method::HEAD)) takes [`NoParams`], `{}`.
//! References travel as `<kind>/<id>`, documents as their source text,
//! paths as UTF-8 strings, and the kernel types in their [`wire`](super::wire)
//! forms.

use rdm_kernel::query::DocQuery;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::context::CallContext;
use crate::event::Event;
use crate::manifest::{Manifest, RenderFormat};
use crate::ui::SlotQuery;
use crate::view::View;
use crate::workspace::{RepoFacet, RepoRole};

/// `initialize`: the host API version the host implements, so the child
/// can refuse early.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeParams {
    /// The host's [`API_VERSION`](crate::manifest::API_VERSION).
    pub api: String,
}

/// The result of `initialize`: the extension's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeResult {
    /// The manifest.
    pub manifest: Manifest,
}

/// `op/call`: run operation `op` on `input`. The result is the operation's
/// output; the response may carry `warnings` beside it (protocol 0.1.2):
/// those the operation recorded through
/// [`Host::warn`](crate::host_api::Host::warn).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpCallParams {
    /// The operation.
    pub op: String,
    /// Its input, already validated against its input schema.
    pub input: Value,
    /// The call's context.
    pub context: CallContext,
    /// How long the child has to answer, in milliseconds.
    pub deadline_ms: u64,
}

/// `event`: handle `event`. The result is a
/// [`Verdict`](crate::event::Verdict).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventParams {
    /// The event.
    pub event: Event,
    /// How long the child has to answer, in milliseconds.
    pub deadline_ms: u64,
}

/// `op/render`: render operation `op`'s `output` in `format`, one its spec
/// declares in [`renders`](crate::manifest::OperationSpec::renders). Sent
/// only after the operation succeeded; the child may make no `host/*`
/// request while it answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpRenderParams {
    /// The operation.
    pub op: String,
    /// The format.
    pub format: RenderFormat,
    /// The operation's output.
    pub output: Value,
    /// How long the child has to answer, in milliseconds.
    pub deadline_ms: u64,
}

/// The result of `op/render`: the rendered text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpRenderResult {
    /// The text, printed as given.
    pub text: String,
}

/// `op/view`: describe operation `op`'s `output` in the shared rendering
/// vocabulary, for an operation whose spec declares
/// [`view`](crate::manifest::OperationSpec::view). Sent, like
/// `op/render`, only after the operation succeeded; the child may make no
/// `host/*` request while it answers (protocol 0.1.7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpViewParams {
    /// The operation.
    pub op: String,
    /// The operation's output.
    pub output: Value,
    /// How long the child has to answer, in milliseconds.
    pub deadline_ms: u64,
}

/// The result of `op/view`: the view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpViewResult {
    /// The view, which the adapter renders.
    pub view: View,
}

/// A method with no params: `{}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoParams {}

/// `host/list`. Result: `[`[`WireListedDoc`](super::wire::WireListedDoc)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListParams {
    /// The query.
    pub query: DocQuery,
}

/// `host/get`. Result: the document's source text, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetParams {
    /// The project.
    pub project: String,
    /// The document, `<kind>/<id>`.
    pub doc: String,
    /// The revision to read it at; now when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// `host/put`. Result: `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutParams {
    /// The project.
    pub project: String,
    /// The document, `<kind>/<id>`.
    pub doc: String,
    /// Its new source text.
    pub content: String,
}

/// `host/delete`. Result: `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteParams {
    /// The project.
    pub project: String,
    /// The document, `<kind>/<id>`.
    pub doc: String,
}

/// `host/relocate`. Result: `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelocateParams {
    /// The project.
    pub project: String,
    /// The document, `<kind>/<id>`.
    pub doc: String,
    /// The layout to move it to.
    pub to_layout: String,
}

/// `host/edges`. Result: `[`[`WireEdge`](super::wire::WireEdge)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgesParams {
    /// The project.
    pub project: String,
    /// The kernel's edge filter: `{source_kinds, target_kinds, rels,
    /// fields}`, each a list, empty accepting every edge.
    #[serde(default)]
    pub filter: rdm_kernel::edge::EdgeFilter,
    /// Only edges from this document, `<kind>/<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Only edges to this document, `<kind>/<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// `host/tag-counts`. Result: `[`[`WireTagUse`](super::wire::WireTagUse)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagCountsParams {
    /// The project.
    pub project: String,
    /// The kinds read; every kind when empty.
    #[serde(default)]
    pub kinds: Vec<String>,
}

/// `host/last-changes`. Result: a
/// [`WireLastChanges`](super::wire::WireLastChanges).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastChangesParams {
    /// The project.
    pub project: String,
    /// The documents, each `<kind>/<id>`.
    pub docs: Vec<String>,
}

/// `host/fragments`. Result: `[`[`Fragment`](crate::ui::Fragment)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FragmentsParams {
    /// The slot, and what the page shows there.
    pub query: SlotQuery,
}

/// `host/contributed`. Result: `[`[`Contributed`](crate::contributed::Contributed)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributedParams {
    /// The document's kind.
    pub kind: String,
    /// The document's source text.
    pub content: String,
}

/// `host/repo-attached`. Result: a boolean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoAttachedParams {
    /// The role.
    pub role: RepoRole,
    /// The facet.
    pub facet: RepoFacet,
}

/// `host/repo-location`. Result: `null`, `{ok: {path, git_checkout}}` or
/// `{err: <message>}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoLocationParams {
    /// The role.
    pub role: RepoRole,
}

/// `host/repo-distinct-error`. Result: a string or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoDistinctErrorParams {
    /// The role.
    pub role: RepoRole,
}

/// `host/repo-item`. Result: `null`, `{ok: "<kind>/<id>"}` or
/// `{err: <message>}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoItemParams {
    /// The role.
    pub role: RepoRole,
}

/// `host/repo-rev-parse`. Result: the resolved revision, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRevParseParams {
    /// The role.
    pub role: RepoRole,
    /// The revision.
    pub rev: String,
}

/// `host/repo-read`. Result: a
/// [`WireSourceEntry`](super::wire::WireSourceEntry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoReadParams {
    /// The role.
    pub role: RepoRole,
    /// The revision.
    pub rev: String,
    /// The path.
    pub path: String,
}

/// `host/repo-list`. Result: a
/// [`WireSourceListing`](super::wire::WireSourceListing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoListParams {
    /// The role.
    pub role: RepoRole,
    /// The revision.
    pub rev: String,
    /// The directory, from the repository root; empty for the root itself.
    pub dir: String,
}

/// `host/repo-read-object`. Result: the blob of a
/// [`WireSourceEntry`](super::wire::WireSourceEntry), or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoReadObjectParams {
    /// The role.
    pub role: RepoRole,
    /// The ID, as a listing gives it.
    pub id: String,
}

/// `host/repo-diff`. Result: the diff, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoDiffParams {
    /// The role.
    pub role: RepoRole,
    /// The base revision.
    pub base: String,
    /// The head revision.
    pub head: String,
    /// The path.
    pub path: String,
}

/// `host/repo-history`. Result: a
/// [`WireSourceHistory`](super::wire::WireSourceHistory).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoHistoryParams {
    /// The role.
    pub role: RepoRole,
    /// The revision whose history it is.
    pub rev: String,
    /// How many days before that revision count.
    pub days: u32,
}

/// `host/repo-merge-base`. Result: the merge base, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoMergeBaseParams {
    /// The role.
    pub role: RepoRole,
    /// One revision.
    pub a: String,
    /// The other.
    pub b: String,
}

/// `host/repo-current-branch`. Result: the branch, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoCurrentBranchParams {
    /// The role.
    pub role: RepoRole,
}

/// `host/repo-reachable`. Result: a boolean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoReachableParams {
    /// The role.
    pub role: RepoRole,
    /// The commit, a full SHA.
    pub commit: String,
}

/// `host/worktree-list`. Result:
/// `[`[`WireLinkedWorktree`](super::wire::WireLinkedWorktree)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeListParams {
    /// The role.
    pub role: RepoRole,
}

/// `host/worktree-status`. Result: the porcelain status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeStatusParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
}

/// `host/worktree-branch`. Result: the branch, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeBranchParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
}

/// `host/worktree-head`. Result: the HEAD commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeHeadParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
}

/// `host/worktree-resolve-commit`. Result: the commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeResolveCommitParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
    /// The revision.
    pub rev: String,
}

/// `host/worktree-is-ancestor`. Result: a boolean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeIsAncestorParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
    /// The candidate ancestor.
    pub ancestor: String,
    /// The descendant.
    pub descendant: String,
}

/// `host/worktree-merge-base`. Result: the merge base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeMergeBaseParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
    /// One revision.
    pub a: String,
    /// The other.
    pub b: String,
}

/// `host/worktree-changed-paths`. Result: the paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeChangedPathsParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
    /// The base revision.
    pub base: String,
    /// The head revision.
    pub head: String,
}

/// `host/worktree-diff`. Result: the diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeDiffParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
    /// The base revision.
    pub base: String,
    /// The head revision.
    pub head: String,
}

/// `host/worktree-common-dir`. Result: the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeCommonDirParams {
    /// The role.
    pub role: RepoRole,
    /// The checkout.
    pub checkout: String,
}

/// `host/worktree-canonical-path`. Result: the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeCanonicalPathParams {
    /// The role.
    pub role: RepoRole,
    /// The path.
    pub path: String,
}

/// `host/read-path`. Result: the content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadPathParams {
    /// The store-relative path.
    pub path: String,
}

/// `host/path-exists`. Result: a boolean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathExistsParams {
    /// The store-relative path.
    pub path: String,
}

/// `host/list-dir`. Result: `[`[`WireDirEntry`](super::wire::WireDirEntry)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDirParams {
    /// The store-relative path.
    pub path: String,
}

/// `host/write-path`. Result: `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritePathParams {
    /// The store-relative path.
    pub path: String,
    /// The content.
    pub content: String,
}

/// `host/delete-path`. Result: `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletePathParams {
    /// The store-relative path.
    pub path: String,
}

/// `host/read-path-at`. Result: the content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadPathAtParams {
    /// The store-relative path.
    pub path: String,
    /// The revision.
    pub rev: String,
}

/// `host/resolve-revision`. Result: the full revision id, or `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveRevisionParams {
    /// The revision.
    pub rev: String,
}

/// `host/path-revisions`. Result:
/// `[`[`WireRevision`](super::wire::WireRevision)`]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRevisionsParams {
    /// The store-relative path.
    pub path: String,
}

/// `host/call`. Result: the operation's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallParams {
    /// The operation.
    pub op: String,
    /// Its input.
    pub input: Value,
}

/// A `Result<T, String>` as the wire carries it: `{ok: T}` or
/// `{err: <message>}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WireResult<T> {
    /// It succeeded.
    Ok(T),
    /// It failed, saying why.
    Err(String),
}

impl<T> From<Result<T, String>> for WireResult<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(value) => WireResult::Ok(value),
            Err(message) => WireResult::Err(message),
        }
    }
}

impl<T> From<WireResult<T>> for Result<T, String> {
    fn from(result: WireResult<T>) -> Self {
        match result {
            WireResult::Ok(value) => Ok(value),
            WireResult::Err(message) => Err(message),
        }
    }
}
