//! The host side of the `host/*` methods: one child's request answered
//! through the [`Host`] of the call it is serving.

use rdm_kernel::source::SourceEntry;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::methods::{
    CallParams, ContributedParams, DeleteParams, DeletePathParams, EdgesParams, FragmentsParams,
    GetParams, LastChangesParams, ListDirParams, ListParams, NoParams, PathExistsParams,
    PathRevisionsParams, PutParams, ReadPathAtParams, ReadPathParams, RelocateParams,
    RepoAttachedParams, RepoCurrentBranchParams, RepoDiffParams, RepoDistinctErrorParams,
    RepoHistoryParams, RepoItemParams, RepoListParams, RepoLocationParams, RepoMergeBaseParams,
    RepoReachableParams, RepoReadObjectParams, RepoReadParams, RepoRevParseParams,
    ResolveRevisionParams, TagCountsParams, WireResult, WorktreeBranchParams,
    WorktreeCanonicalPathParams, WorktreeChangedPathsParams, WorktreeCommonDirParams,
    WorktreeDiffParams, WorktreeHeadParams, WorktreeIsAncestorParams, WorktreeListParams,
    WorktreeMergeBaseParams, WorktreeResolveCommitParams, WorktreeStatusParams, WritePathParams,
};
use super::wire::{
    WireDirEntry, WireEdge, WireError, WireLastChanges, WireLinkedWorktree, WireListedDoc,
    WireRegistry, WireRevision, WireSourceEntry, WireSourceHistory, WireSourceListing, WireTagUse,
    decode_doc, decode_doc_ref, decode_path, decode_rel_path, encode_doc, encode_doc_ref,
    encode_path,
};
use super::{RpcError, code, method};
use crate::error::Error;
use crate::host_api::{EdgeQuery, Host};

/// `params`, decoded as `T`.
fn params<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|err| RpcError::invalid_params(err.to_string()))
}

/// `err` as the `-32000` error that carries it.
fn host_error(err: &Error) -> RpcError {
    RpcError::new(code::HOST_ERROR, err.to_string())
        .with_data(serde_json::to_value(WireError::from(err)).unwrap_or(Value::Null))
}

/// A kernel error, for a store-port method, as the `-32000` error that
/// carries it.
fn kernel_error(err: rdm_kernel::Error) -> RpcError {
    host_error(&Error::Kernel(err))
}

/// `value` as a result.
fn result(value: impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|err| RpcError::new(code::INTERNAL_ERROR, err.to_string()))
}

/// A host method's outcome as a result.
fn answered<T: Serialize>(outcome: crate::error::Result<T>) -> Result<Value, RpcError> {
    outcome.map_err(|err| host_error(&err)).and_then(result)
}

/// A store-port method's outcome as a result.
fn answered_kernel<T: Serialize>(outcome: rdm_kernel::Result<T>) -> Result<Value, RpcError> {
    outcome.map_err(kernel_error).and_then(result)
}

/// A filesystem path as UTF-8, or invalid params.
fn utf8(path: &std::path::Path) -> Result<String, RpcError> {
    encode_path(path).map_err(RpcError::invalid_params)
}

/// Answers the child's request `method` with `raw` params through `host`.
///
/// # Errors
///
/// `-32601` for a method that is no `host/*` method, `-32602` for params
/// that do not decode (a reference without `/`, a path that is no valid
/// store path, a document that does not parse), and `-32000` carrying the
/// [`WireError`] for a method that failed.
pub(crate) fn answer(
    host: &mut dyn Host,
    method_name: &str,
    raw: Value,
) -> Result<Value, RpcError> {
    match method_name {
        method::KINDS => {
            let NoParams {} = params(raw)?;
            result(WireRegistry::encode(host.kinds()))
        }
        method::LIST => {
            let ListParams { query } = params(raw)?;
            let listed = host.list(&query).map_err(|err| host_error(&err))?;
            let wire = listed
                .iter()
                .map(WireListedDoc::encode)
                .collect::<rdm_kernel::Result<Vec<_>>>()
                .map_err(kernel_error)?;
            result(wire)
        }
        method::GET => {
            let GetParams { project, doc, at } = params(raw)?;
            let doc = decode_doc_ref(&doc).map_err(RpcError::invalid_params)?;
            let found = host
                .get(&project, &doc, at.as_deref())
                .map_err(|err| host_error(&err))?;
            let text = found
                .map(|doc| encode_doc(&doc))
                .transpose()
                .map_err(kernel_error)?;
            result(text)
        }
        method::PUT => {
            let PutParams {
                project,
                doc,
                content,
            } = params(raw)?;
            let doc = decode_doc_ref(&doc).map_err(RpcError::invalid_params)?;
            let content =
                decode_doc(&content).map_err(|err| RpcError::invalid_params(err.to_string()))?;
            answered(host.put(&project, &doc, &content))
        }
        method::DELETE => {
            let DeleteParams { project, doc } = params(raw)?;
            let doc = decode_doc_ref(&doc).map_err(RpcError::invalid_params)?;
            answered(host.delete(&project, &doc))
        }
        method::RELOCATE => {
            let RelocateParams {
                project,
                doc,
                to_layout,
            } = params(raw)?;
            let doc = decode_doc_ref(&doc).map_err(RpcError::invalid_params)?;
            answered(host.relocate(&project, &doc, &to_layout))
        }
        method::EDGES => {
            let EdgesParams {
                project,
                filter,
                from,
                to,
            } = params(raw)?;
            let decode = |label: Option<String>| {
                label
                    .map(|label| decode_doc_ref(&label))
                    .transpose()
                    .map_err(RpcError::invalid_params)
            };
            let query = EdgeQuery {
                filter,
                from: decode(from)?,
                to: decode(to)?,
            };
            let edges = host
                .edges(&project, &query)
                .map_err(|err| host_error(&err))?;
            result(edges.iter().map(WireEdge::encode).collect::<Vec<_>>())
        }
        method::LAST_CHANGES => {
            let LastChangesParams { project, docs } = params(raw)?;
            let docs = docs
                .iter()
                .map(|doc| decode_doc_ref(doc))
                .collect::<Result<Vec<_>, _>>()
                .map_err(RpcError::invalid_params)?;
            let changes = host
                .last_changes(&project, &docs)
                .map_err(|err| host_error(&err))?;
            result(WireLastChanges::encode(&changes))
        }
        method::TAG_COUNTS => {
            let TagCountsParams { project, kinds } = params(raw)?;
            let used = host
                .tag_counts(&project, &kinds)
                .map_err(|err| host_error(&err))?;
            result(used.iter().map(WireTagUse::encode).collect::<Vec<_>>())
        }
        method::FRAGMENTS => {
            let FragmentsParams { query } = params(raw)?;
            answered(host.fragments(&query))
        }
        method::CONTRIBUTED => {
            let ContributedParams { kind, content } = params(raw)?;
            let content =
                decode_doc(&content).map_err(|err| RpcError::invalid_params(err.to_string()))?;
            result(
                host.contributed(&kind, &content)
                    .map_err(|err| host_error(&err))?,
            )
        }
        method::REPO_ATTACHED => {
            let RepoAttachedParams { role, facet } = params(raw)?;
            result(host.repo_attached(role, facet))
        }
        method::REPO_LOCATION => {
            let RepoLocationParams { role } = params(raw)?;
            result(host.repo_location(role).map(WireResult::from))
        }
        method::REPO_DISTINCT_ERROR => {
            let RepoDistinctErrorParams { role } = params(raw)?;
            result(host.repo_distinct_error(role))
        }
        method::REPO_ITEM => {
            let RepoItemParams { role } = params(raw)?;
            result(
                host.repo_item(role)
                    .map(|item| WireResult::from(item.map(|doc| encode_doc_ref(&doc)))),
            )
        }
        method::PLAN_LOCATION => {
            let NoParams {} = params(raw)?;
            result(host.plan_location())
        }
        method::REPO_REV_PARSE => {
            let RepoRevParseParams { role, rev } = params(raw)?;
            answered(host.repo_rev_parse(role, &rev))
        }
        method::REPO_READ => {
            let RepoReadParams { role, rev, path } = params(raw)?;
            answered(
                host.repo_read(role, &rev, &path)
                    .map(|entry| WireSourceEntry::encode(&entry)),
            )
        }
        method::REPO_LIST => {
            let RepoListParams { role, rev, dir } = params(raw)?;
            answered(
                host.repo_list(role, &rev, &dir)
                    .map(|listing| WireSourceListing::encode(&listing)),
            )
        }
        method::REPO_READ_OBJECT => {
            let RepoReadObjectParams { role, id } = params(raw)?;
            answered(host.repo_read_object(role, &id).map(|content| {
                content.map(|content| WireSourceEntry::encode(&SourceEntry::Blob(content)))
            }))
        }
        method::REPO_DIFF => {
            let RepoDiffParams {
                role,
                base,
                head,
                path,
            } = params(raw)?;
            answered(host.repo_diff(role, &base, &head, &path))
        }
        method::REPO_HISTORY => {
            let RepoHistoryParams { role, rev, days } = params(raw)?;
            answered(
                host.repo_history(role, &rev, days)
                    .map(WireSourceHistory::encode),
            )
        }
        method::REPO_MERGE_BASE => {
            let RepoMergeBaseParams { role, a, b } = params(raw)?;
            answered(host.repo_merge_base(role, &a, &b))
        }
        method::REPO_CURRENT_BRANCH => {
            let RepoCurrentBranchParams { role } = params(raw)?;
            answered(host.repo_current_branch(role))
        }
        method::REPO_REACHABLE => {
            let RepoReachableParams { role, commit } = params(raw)?;
            answered(host.repo_reachable(role, &commit))
        }
        method::WORKTREE_LIST => {
            let WorktreeListParams { role } = params(raw)?;
            let listed = host.worktree_list(role).map_err(|err| host_error(&err))?;
            let wire = listed
                .iter()
                .map(WireLinkedWorktree::encode)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|why| RpcError::new(code::INTERNAL_ERROR, why))?;
            result(wire)
        }
        method::WORKTREE_STATUS => {
            let WorktreeStatusParams { role, checkout } = params(raw)?;
            answered(host.worktree_status(role, &decode_path(&checkout)))
        }
        method::WORKTREE_BRANCH => {
            let WorktreeBranchParams { role, checkout } = params(raw)?;
            answered(host.worktree_branch(role, &decode_path(&checkout)))
        }
        method::WORKTREE_HEAD => {
            let WorktreeHeadParams { role, checkout } = params(raw)?;
            answered(host.worktree_head(role, &decode_path(&checkout)))
        }
        method::WORKTREE_RESOLVE_COMMIT => {
            let WorktreeResolveCommitParams {
                role,
                checkout,
                rev,
            } = params(raw)?;
            answered(host.worktree_resolve_commit(role, &decode_path(&checkout), &rev))
        }
        method::WORKTREE_IS_ANCESTOR => {
            let WorktreeIsAncestorParams {
                role,
                checkout,
                ancestor,
                descendant,
            } = params(raw)?;
            answered(host.worktree_is_ancestor(
                role,
                &decode_path(&checkout),
                &ancestor,
                &descendant,
            ))
        }
        method::WORKTREE_MERGE_BASE => {
            let WorktreeMergeBaseParams {
                role,
                checkout,
                a,
                b,
            } = params(raw)?;
            answered(host.worktree_merge_base(role, &decode_path(&checkout), &a, &b))
        }
        method::WORKTREE_CHANGED_PATHS => {
            let WorktreeChangedPathsParams {
                role,
                checkout,
                base,
                head,
            } = params(raw)?;
            answered(host.worktree_changed_paths(role, &decode_path(&checkout), &base, &head))
        }
        method::WORKTREE_DIFF => {
            let WorktreeDiffParams {
                role,
                checkout,
                base,
                head,
            } = params(raw)?;
            answered(host.worktree_diff(role, &decode_path(&checkout), &base, &head))
        }
        method::WORKTREE_COMMON_DIR => {
            let WorktreeCommonDirParams { role, checkout } = params(raw)?;
            let dir = host
                .worktree_common_dir(role, &decode_path(&checkout))
                .map_err(|err| host_error(&err))?;
            result(utf8(&dir)?)
        }
        method::WORKTREE_CANONICAL_PATH => {
            let WorktreeCanonicalPathParams { role, path } = params(raw)?;
            let path = host
                .worktree_canonical_path(role, &decode_path(&path))
                .map_err(|err| host_error(&err))?;
            result(utf8(&path)?)
        }
        method::READ_PATH => {
            let ReadPathParams { path } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            answered_kernel(host.read_path(&path))
        }
        method::PATH_EXISTS => {
            let PathExistsParams { path } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            result(host.path_exists(&path))
        }
        method::LIST_DIR => {
            let ListDirParams { path } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            answered_kernel(
                host.list_dir(&path)
                    .map(|entries| entries.iter().map(WireDirEntry::encode).collect::<Vec<_>>()),
            )
        }
        method::WRITE_PATH => {
            let WritePathParams { path, content } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            answered_kernel(host.write_path(&path, content))
        }
        method::DELETE_PATH => {
            let DeletePathParams { path } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            answered_kernel(host.delete_path(&path))
        }
        method::HEAD => {
            let NoParams {} = params(raw)?;
            answered_kernel(host.head())
        }
        method::READ_PATH_AT => {
            let ReadPathAtParams { path, rev } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            answered_kernel(host.read_path_at(&path, &rev))
        }
        method::RESOLVE_REVISION => {
            let ResolveRevisionParams { rev } = params(raw)?;
            answered_kernel(host.resolve_revision(&rev))
        }
        method::PATH_REVISIONS => {
            let PathRevisionsParams { path } = params(raw)?;
            let path = decode_rel_path(&path).map_err(RpcError::invalid_params)?;
            answered_kernel(host.path_revisions(&path).map(|revisions| {
                revisions
                    .iter()
                    .map(WireRevision::encode)
                    .collect::<Vec<_>>()
            }))
        }
        method::CALL => {
            let CallParams { op, input } = params(raw)?;
            answered(host.call(&op, input))
        }
        other => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("the host has no method `{other}`"),
        )),
    }
}
