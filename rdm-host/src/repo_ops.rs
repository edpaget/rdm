//! The host's own `repo` extension: the plan repo's version control — the
//! session's changeset, merges, remotes and the session state — as host
//! operations.
//!
//! An adapter registers it with
//! [`ExtensionHostBuilder::repo_operations`](crate::ExtensionHostBuilder::repo_operations).
//! Its operations are *host operations*: [`ExtensionHost::call`](crate::ExtensionHost::call)
//! serves them itself, top-level only, over the plan repo the call's store
//! offers ([`VersionedStore::plan_repo`](rdm_kernel::VersionedStore::plan_repo)),
//! and never through a [`Host`]. A nested call or an event handler that
//! calls one is refused with
//! [`Error::TopLevelOnly`](crate::Error::TopLevelOnly), and a store that
//! keeps no version-control state with
//! [`Error::NoPlanRepo`](crate::Error::NoPlanRepo). The extension itself
//! supplies the manifest and describes each output ([`Extension::view`]).
//!
//! Every operation is read-only as far as the call's changeset goes
//! (`mutates: false`): it stages nothing in the store, and what it changes
//! — a commit, a discard, a remote, a session's journal — it changes in the
//! repository directly. The session is always the store's own: the one its
//! writes journal under, never one named by the input or the context, but
//! for `repo.commit`'s explicit `changeset`.
//!
//! Two call-context entries, set by the adapter through [`with_remotes`],
//! name remotes: `repo.status-remote`, the remote `repo.status` reports
//! sync against, and `repo.default-remote`, the one `remote.fetch`,
//! `remote.push` and `remote.pull` use when the input names none.

use std::collections::BTreeMap;

use rdm_kernel::KindRegistry;
use rdm_kernel::session::journal::{self, ChangesetSummary, JournalEntry, LivenessState};
use rdm_kernel::session::{RealEnv, SessionId, SessionPaths, lease, system_process_table};
use rdm_kernel::store::repo::{
    self, CommitTarget, FileChange, FileStatus, PlanRepo, PullOutcome, StatusReport,
};
use semver::{Version, VersionReq};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::context::CallContext;
use crate::event::CommitInfo;
use crate::extension::{ErrorClass, Extension, ExtensionError, ViewRequest, Warning};
use crate::host_api::Host;
use crate::manifest::{AdapterHints, CommandHint, FlagHint, Manifest, OperationSpec};
use crate::view::View;

/// The call-context entry naming the remote `repo.status` reports sync
/// against.
pub const STATUS_REMOTE: &str = "repo.status-remote";

/// The call-context entry naming the remote `remote.fetch`, `remote.push`
/// and `remote.pull` use when the input names none.
pub const DEFAULT_REMOTE: &str = "repo.default-remote";

/// `context` with the remotes the plan repo's config names: `status` as
/// [`STATUS_REMOTE`] and `default` as [`DEFAULT_REMOTE`], each only when
/// it is named and `context` does not set that entry already.
///
/// Every adapter builds a host operation's context through it, from the
/// remotes rdm-core's `ConfiguredRemotes` resolves, so `rdm status` and
/// `POST /ops/repo.status` report sync against the same remote.
///
/// # Examples
///
/// ```
/// use rdm_host::CallContext;
/// use rdm_host::repo_ops::{DEFAULT_REMOTE, STATUS_REMOTE, with_remotes};
/// use serde_json::json;
///
/// let given = CallContext::new(None)
///     .with_entry(DEFAULT_REMOTE, json!("named"))
///     .unwrap();
/// let context = with_remotes(given, None, Some("origin".to_string()));
/// assert_eq!(context.get(STATUS_REMOTE), None);
/// assert_eq!(context.get(DEFAULT_REMOTE), Some(&json!("named")));
/// ```
#[must_use]
pub fn with_remotes(
    context: CallContext,
    status: Option<String>,
    default: Option<String>,
) -> CallContext {
    [(STATUS_REMOTE, status), (DEFAULT_REMOTE, default)]
        .into_iter()
        .fold(context, |context, (key, remote)| match remote {
            Some(remote) => context.or_entry(key, Value::String(remote)),
            None => context,
        })
}

/// The host's own `repo` extension: see the [module docs](self).
#[derive(Debug, Default)]
pub struct RepoExtension;

impl RepoExtension {
    /// The extension's name.
    pub const NAME: &'static str = "repo";

    /// The extension.
    #[must_use]
    pub fn new() -> RepoExtension {
        RepoExtension
    }

    /// `output`, the output of this extension's operation `op`, as
    /// pretty-printed JSON with each object's keys in the operation's own
    /// field order — the order the `rdm status`, `rdm commit` and `rdm
    /// discard` documents have always had — rather than the sorted order a
    /// [`Value`] prints in. `None` when `op` is not one of its operations
    /// or `output` is not its output.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::RepoExtension;
    /// use serde_json::json;
    ///
    /// let output = json!({
    ///     "advisory": null,
    ///     "changes": { "others": [], "unattributed": [], "user": [] },
    ///     "changeset": "s1",
    ///     "commit": null,
    ///     "skipped": []
    /// });
    /// let text = RepoExtension::document("repo.commit", &output).unwrap();
    /// assert!(text.starts_with("{\n  \"commit\": null,\n  \"changeset\": \"s1\""));
    /// assert_eq!(RepoExtension::document("task.list", &output), None);
    /// ```
    #[must_use]
    pub fn document(op: &str, output: &Value) -> Option<String> {
        fn pretty<T: DeserializeOwned + Serialize>(output: &Value) -> Option<String> {
            let typed: T = serde_json::from_value(output.clone()).ok()?;
            serde_json::to_string_pretty(&typed).ok()
        }
        match op {
            "repo.status" => pretty::<StatusOut>(output),
            "repo.commit" => pretty::<CommitOut>(output),
            "repo.discard" => pretty::<DiscardOut>(output),
            "repo.conflicts" => pretty::<ConflictsOut>(output),
            "repo.resolve" => pretty::<ResolveOut>(output),
            "session.id" => pretty::<SessionIdOut>(output),
            "session.journal" => pretty::<JournalOut>(output),
            "session.list" => pretty::<Vec<ChangesetOut>>(output),
            "session.discard" => pretty::<SessionDiscardOut>(output),
            "session.gc" => pretty::<GcOut>(output),
            "remote.add" => pretty::<RemoteOut>(output),
            "remote.list" => pretty::<Vec<RemoteOut>>(output),
            "remote.fetch" => pretty::<FetchOut>(output),
            "remote.push" => pretty::<PushOut>(output),
            "remote.pull" => pretty::<PullOut>(output),
            "session.adopt" | "remote.remove" => serde_json::to_string_pretty(output).ok(),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Output shapes: today's `--format json` documents, byte for byte.

/// How one path differs from HEAD, spelled as `repo.status` spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    /// HEAD has no such file.
    Added,
    /// Its content is not HEAD's.
    Modified,
    /// HEAD has it and the working tree does not.
    Deleted,
}

impl ChangeKind {
    /// Its spelling: `added`, `modified` or `deleted`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Modified => "modified",
            ChangeKind::Deleted => "deleted",
        }
    }
}

impl From<&FileChange> for ChangeKind {
    fn from(change: &FileChange) -> ChangeKind {
        match change {
            FileChange::Added => ChangeKind::Added,
            FileChange::Modified => ChangeKind::Modified,
            FileChange::Deleted => ChangeKind::Deleted,
        }
    }
}

/// One uncommitted path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileChangeOut {
    path: String,
    change: ChangeKind,
}

/// The uncommitted tree, partitioned by who authored each path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ChangesOut {
    user: Vec<FileChangeOut>,
    others: Vec<FileChangeOut>,
    unattributed: Vec<FileChangeOut>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct MergeOut {
    unmerged: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SyncOut {
    remote: String,
    branch: String,
    ahead: usize,
    behind: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StatusOut {
    changes: ChangesOut,
    merge: Option<MergeOut>,
    sync: Option<SyncOut>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CommitOut {
    commit: Option<String>,
    changeset: Option<String>,
    skipped: Vec<String>,
    advisory: Option<String>,
    changes: ChangesOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DiscardOut {
    merge_aborted: bool,
    restored: Vec<String>,
    skipped: Vec<String>,
    changes: ChangesOut,
}

/// A conflicted path, with the document it is when the kind registry
/// places it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConflictedOut {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ConflictsOut {
    merge: bool,
    unmerged: Vec<ConflictedOut>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ResolveOut {
    path: String,
    remaining: usize,
    merge_completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SessionIdOut {
    id: String,
    rung: u8,
    resolve_micros: u64,
    lease_bootstrapped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct JournalOut {
    id: String,
    paths: Vec<JournalEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ChangesetOut {
    id: String,
    paths: usize,
    liveness: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SessionDiscardOut {
    id: String,
    discarded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct GcOut {
    leases: usize,
    journals: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RemoteOut {
    name: String,
    url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FetchOut {
    remote: String,
    sync: Option<CountsOut>,
}

/// How far the current branch is from the one it was synchronised with,
/// afterwards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CountsOut {
    branch: String,
    ahead: usize,
    behind: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PushOut {
    remote: String,
    branch: String,
    commits_pushed: usize,
    changed: bool,
    sync: Option<CountsOut>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PullOut {
    remote: String,
    branch: String,
    changed: bool,
    commits_merged: usize,
    conflict: bool,
    /// Whether the conflicting merge was left in the working tree.
    merge_started: bool,
    conflicted: Vec<ConflictedOut>,
    sync: Option<CountsOut>,
}

fn change_out(file: &FileStatus) -> FileChangeOut {
    FileChangeOut {
        path: file.path.clone(),
        change: ChangeKind::from(&file.change),
    }
}

fn changes_out(report: &StatusReport) -> ChangesOut {
    let list = |files: &[FileStatus]| files.iter().map(change_out).collect();
    ChangesOut {
        user: list(&report.user),
        others: list(&report.others),
        unattributed: list(&report.unattributed),
    }
}

// ---------------------------------------------------------------------------
// Schemas.

fn strings() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

fn changes_schema() -> Value {
    let files = json!({
        "type": "array",
        "items": {
            "type": "object",
            "required": ["path", "change"],
            "properties": {
                "path": { "type": "string" },
                "change": { "enum": ["added", "modified", "deleted"] }
            }
        }
    });
    json!({
        "type": "object",
        "required": ["user", "others", "unattributed"],
        "properties": { "user": files, "others": files, "unattributed": files }
    })
}

fn conflicted_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "required": ["path"],
            "properties": {
                "path": { "type": "string" },
                "kind": { "type": "string" },
                "id": { "type": "string" },
                "project": { "type": "string" }
            }
        }
    })
}

fn counts_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "required": ["branch", "ahead", "behind"],
        "properties": {
            "branch": { "type": "string" },
            "ahead": { "type": "integer", "minimum": 0 },
            "behind": { "type": "integer", "minimum": 0 }
        }
    })
}

fn nullable_string() -> Value {
    json!({ "type": ["string", "null"] })
}

/// An object schema of `properties`, none of them required but `required`,
/// and nothing else allowed.
fn input(required: &[&str], properties: Value) -> Value {
    json!({
        "type": "object",
        "required": required,
        "additionalProperties": false,
        "properties": properties
    })
}

/// An object output schema requiring every one of `properties`.
fn output(properties: Value) -> Value {
    let required: Vec<String> = properties
        .as_object()
        .map(|props| props.keys().cloned().collect())
        .unwrap_or_default();
    json!({ "type": "object", "required": required, "properties": properties })
}

fn op(
    name: &str,
    summary: &str,
    input: Value,
    output: Value,
    hints: AdapterHints,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input,
        output,
        mutates: false,
        hints,
        renders: Vec::new(),
        view: true,
    }
}

fn remote_name() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "description": "Remote name (defaults to the configured default remote)."
    })
}

/// The help line of `rdm session`.
const SESSION_ABOUT: &str = "Inspect this session's changeset identity and journal.";

fn operations() -> Vec<OperationSpec> {
    let none = || input(&[], json!({}));
    vec![
        op(
            "repo.status",
            "Show this session's uncommitted changes and sync status in the plan repo",
            input(
                &[],
                json!({
                    "fetch": {
                        "type": "boolean",
                        "description": "Fetch from the default remote before checking sync status."
                    },
                    "all": {
                        "type": "boolean",
                        "description": "Show every uncommitted change in the plan repo, including other sessions' — not just this session's changeset."
                    }
                }),
            ),
            output(json!({
                "changes": changes_schema(),
                "merge": {
                    "type": ["object", "null"],
                    "required": ["unmerged"],
                    "properties": { "unmerged": { "type": "integer", "minimum": 0 } }
                },
                "sync": {
                    "type": ["object", "null"],
                    "required": ["remote", "branch", "ahead", "behind"],
                    "properties": {
                        "remote": { "type": "string" },
                        "branch": { "type": "string" },
                        "ahead": { "type": "integer", "minimum": 0 },
                        "behind": { "type": "integer", "minimum": 0 }
                    }
                }
            })),
            AdapterHints::default().command(
                CommandHint::default()
                    .path(&["status"])
                    .warnings_on_stderr(),
            ),
        ),
        op(
            "repo.commit",
            "Commit this session's changeset to git",
            input(
                &[],
                json!({
                    "message": {
                        "type": "string",
                        "description": "Commit message (auto-generated if omitted)."
                    },
                    "all": {
                        "type": "boolean",
                        "description": "Commit the whole working tree, including other sessions' changes."
                    },
                    "changeset": {
                        "type": "string",
                        "description": "Commit a specific changeset instead of this session's — the recovery path for an orphaned changeset (`rdm session list`)."
                    }
                }),
            ),
            output(json!({
                "commit": nullable_string(),
                "changeset": nullable_string(),
                "skipped": strings(),
                "advisory": nullable_string(),
                "changes": changes_schema()
            })),
            AdapterHints::default()
                .flag("message", FlagHint::default().short('m'))
                .flag("changeset", FlagHint::default().value_name("ID"))
                .conflict("all", "changeset")
                .command(
                    CommandHint::default()
                        .path(&["commit"])
                        .about(
                            "By default the commit contains only the paths this session wrote. \
                             Another session's uncommitted work is never swept in.",
                        )
                        .warnings_on_stderr(),
                ),
        ),
        op(
            "repo.discard",
            "Discard this session's uncommitted changes, restoring them to HEAD",
            input(
                &[],
                json!({
                    "force": {
                        "type": "boolean",
                        "description": "Confirm the destructive operation."
                    },
                    "all": {
                        "type": "boolean",
                        "description": "Discard the whole working tree, destroying every session's uncommitted work. Requires --force as well."
                    }
                }),
            ),
            output(json!({
                "merge_aborted": { "type": "boolean" },
                "restored": strings(),
                "skipped": strings(),
                "changes": changes_schema()
            })),
            AdapterHints::default().command(
                CommandHint::default()
                    .path(&["discard"])
                    .about(
                        "Other sessions' uncommitted work — and their rows in the shared \
                         indexes — survive.",
                    )
                    .warnings_on_stderr(),
            ),
        ),
        op(
            "repo.conflicts",
            "List unresolved merge conflicts with rdm item context",
            none(),
            output(json!({
                "merge": { "type": "boolean" },
                "unmerged": conflicted_schema()
            })),
            AdapterHints::default().command(CommandHint::default().path(&["conflicts"])),
        ),
        op(
            "repo.resolve",
            "Mark a conflicted file as resolved and auto-complete the merge when all are resolved",
            input(
                &["file"],
                json!({
                    "file": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Path of the file to mark as resolved."
                    }
                }),
            ),
            output(json!({
                "path": { "type": "string" },
                "remaining": { "type": "integer", "minimum": 0 },
                "merge_completed": { "type": "boolean" }
            })),
            AdapterHints::default()
                .positional(&["file"])
                .command(CommandHint::default().path(&["resolve"])),
        ),
        op(
            "session.id",
            "Print this session's changeset id (add `--format json` for the rung and resolution cost)",
            none(),
            output(json!({
                "id": { "type": "string" },
                "rung": { "type": "integer", "minimum": 1, "maximum": 4 },
                "resolve_micros": { "type": "integer", "minimum": 0 },
                "lease_bootstrapped": { "type": "boolean" }
            })),
            AdapterHints::default().command(
                CommandHint::default()
                    .group_about(SESSION_ABOUT)
                    .warnings_on_stderr(),
            ),
        ),
        op(
            "session.journal",
            "Print the paths a changeset has journaled",
            input(
                &[],
                json!({
                    "id": {
                        "type": "string",
                        "description": "Changeset to read. Defaults to this session's own."
                    }
                }),
            ),
            output(json!({
                "id": { "type": "string" },
                "paths": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["path", "kind"],
                        "properties": {
                            "path": { "type": "string" },
                            "kind": { "enum": ["write", "delete"] },
                            "digest": { "type": "string" }
                        }
                    }
                }
            })),
            AdapterHints::default().command(CommandHint::default().warnings_on_stderr()),
        ),
        op(
            "session.list",
            "List every changeset on disk, flagging orphans",
            none(),
            json!({
                "type": "array",
                "items": output(json!({
                    "id": { "type": "string" },
                    "paths": { "type": "integer", "minimum": 0 },
                    "liveness": { "enum": ["current", "live", "unleased", "orphaned"] }
                }))
            }),
            AdapterHints::default().command(CommandHint::default()),
        ),
        op(
            "session.adopt",
            "Re-point this session at an existing (usually orphaned) changeset",
            input(
                &["id"],
                json!({ "id": { "type": "string", "description": "Changeset id to adopt." } }),
            ),
            output(json!({ "id": { "type": "string" } })),
            AdapterHints::default()
                .positional(&["id"])
                .command(CommandHint::default()),
        ),
        op(
            "session.discard",
            "Delete a changeset's journal",
            input(
                &["id"],
                json!({
                    "id": { "type": "string", "description": "Changeset id to discard." },
                    "force": {
                        "type": "boolean",
                        "description": "Confirm the deletion. Required — discarding a journal is irreversible."
                    }
                }),
            ),
            output(json!({
                "id": { "type": "string" },
                "discarded": { "type": "boolean" }
            })),
            AdapterHints::default()
                .positional(&["id"])
                .command(CommandHint::default()),
        ),
        op(
            "session.gc",
            "Remove leases whose owning process is gone or whose pid was recycled",
            none(),
            output(json!({
                "leases": { "type": "integer", "minimum": 0 },
                "journals": { "type": "integer", "minimum": 0 }
            })),
            AdapterHints::default().command(CommandHint::default()),
        ),
        op(
            "remote.add",
            "Add a new remote",
            input(
                &["name", "url"],
                json!({
                    "name": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Remote name (e.g., \"origin\")."
                    },
                    "url": { "type": "string", "minLength": 1, "description": "Remote URL." }
                }),
            ),
            output(json!({ "name": { "type": "string" }, "url": { "type": "string" } })),
            AdapterHints::default()
                .positional(&["name", "url"])
                .command(CommandHint::default().group_about("Manage git remotes.")),
        ),
        op(
            "remote.remove",
            "Remove a remote",
            input(
                &["name"],
                json!({
                    "name": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Remote name to remove."
                    }
                }),
            ),
            output(json!({ "name": { "type": "string" } })),
            AdapterHints::default()
                .positional(&["name"])
                .command(CommandHint::default()),
        ),
        op(
            "remote.list",
            "List all remotes",
            none(),
            json!({
                "type": "array",
                "items": output(json!({ "name": { "type": "string" }, "url": { "type": "string" } }))
            }),
            AdapterHints::default().command(CommandHint::default()),
        ),
        op(
            "remote.fetch",
            "Fetch from a remote",
            input(&[], json!({ "name": remote_name() })),
            output(json!({ "remote": { "type": "string" }, "sync": counts_schema() })),
            AdapterHints::default()
                .positional(&["name"])
                .command(CommandHint::default()),
        ),
        op(
            "remote.push",
            "Push local commits to a remote",
            input(
                &[],
                json!({
                    "name": remote_name(),
                    "force": {
                        "type": "boolean",
                        "description": "Force push (overwrite remote history)."
                    }
                }),
            ),
            output(json!({
                "remote": { "type": "string" },
                "branch": { "type": "string" },
                "commits_pushed": { "type": "integer", "minimum": 0 },
                "changed": { "type": "boolean" },
                "sync": counts_schema()
            })),
            AdapterHints::default()
                .positional(&["name"])
                .command(CommandHint::default()),
        ),
        op(
            "remote.pull",
            "Pull (fetch and merge) from a remote",
            input(&[], json!({ "name": remote_name() })),
            output(json!({
                "remote": { "type": "string" },
                "branch": { "type": "string" },
                "changed": { "type": "boolean" },
                "commits_merged": { "type": "integer", "minimum": 0 },
                "conflict": { "type": "boolean" },
                "merge_started": { "type": "boolean" },
                "conflicted": conflicted_schema(),
                "sync": counts_schema()
            })),
            AdapterHints::default()
                .positional(&["name"])
                .command(CommandHint::default().fails_when("conflict")),
        ),
    ]
}

// ---------------------------------------------------------------------------
// Serving.

/// What serving one host operation produced.
pub(crate) struct Served {
    /// The operation's output.
    pub(crate) output: Value,
    /// What it worked around.
    pub(crate) warnings: Vec<Warning>,
    /// The commit it landed, for `post-commit`.
    pub(crate) commit: Option<CommitInfo>,
}

impl Served {
    fn new(output: impl Serialize) -> Result<Served, ExtensionError> {
        Ok(Served {
            output: to_value(output)?,
            warnings: Vec::new(),
            commit: None,
        })
    }
}

fn to_value(output: impl Serialize) -> Result<Value, ExtensionError> {
    serde_json::to_value(output).map_err(|err| {
        ExtensionError::new(
            "repo.output",
            format!("could not serialise the output: {err}"),
            ErrorClass::Internal,
        )
    })
}

fn decode<T: DeserializeOwned>(raw: Value) -> Result<T, ExtensionError> {
    serde_json::from_value(raw).map_err(|err| {
        ExtensionError::new(
            "repo.invalid-input",
            format!("invalid input: {err}"),
            ErrorClass::InvalidInput,
        )
    })
}

/// `err` with `what` before its message, its code and class kept.
fn failed(what: &str) -> impl FnOnce(rdm_kernel::Error) -> ExtensionError + '_ {
    move |err| {
        let err = ExtensionError::from(err);
        ExtensionError {
            message: format!("{what}: {}", err.message),
            ..err
        }
    }
}

/// [`failed`] for a synchronisation: an error that already says which part
/// of it went wrong stays as it is.
fn sync_failed(what: &str) -> impl FnOnce(rdm_kernel::Error) -> ExtensionError + '_ {
    move |err| match err {
        rdm_kernel::Error::Sync(_) => err.into(),
        err => failed(what)(err),
    }
}

/// How far the current branch is from `remote`'s now. The operation has been
/// done, so not knowing is no failure of it.
fn counts(repo: &dyn PlanRepo, remote: &str) -> Option<CountsOut> {
    let found = repo.sync_status(remote).ok().flatten()?;
    Some(CountsOut {
        branch: found.branch,
        ahead: found.ahead,
        behind: found.behind,
    })
}

fn refused(code: &str, message: impl Into<String>) -> ExtensionError {
    ExtensionError::new(code, message, ErrorClass::Refused)
}

fn invalid(code: &str, message: impl Into<String>) -> ExtensionError {
    ExtensionError::new(code, message, ErrorClass::InvalidInput)
}

/// `raw` as a changeset id, or today's refusal.
fn session_id(raw: &str, why: &str) -> Result<SessionId, ExtensionError> {
    SessionId::new(raw).ok_or_else(|| {
        invalid(
            "repo.invalid-changeset-id",
            format!("'{raw}' is not a usable changeset id — {why}"),
        )
    })
}

/// Why a malformed id given to a session operation is not one.
const ID_CHARS: &str = "ids are limited to letters, digits, '.', '_' and '-'";

fn session_paths(repo: &dyn PlanRepo) -> Result<SessionPaths, ExtensionError> {
    repo.session_paths().cloned().ok_or_else(|| {
        refused(
            "repo.no-session-state",
            "this plan repo keeps no session state — run it in a git plan repo",
        )
    })
}

/// The remote `name` names, else the call context's `key` entry, else
/// today's refusal.
fn remote_of(name: Option<String>, context: &CallContext) -> Result<String, ExtensionError> {
    name.or_else(|| context_remote(context, DEFAULT_REMOTE))
        .ok_or_else(|| {
            invalid(
                "repo.no-remote",
                "no remote specified — pass a remote name or set remote.default in rdm.toml",
            )
        })
}

fn context_remote(context: &CallContext, key: &str) -> Option<String> {
    context
        .get(key)
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

fn conflicted(kinds: &KindRegistry, path: &str) -> ConflictedOut {
    let located = kinds.classify(path);
    ConflictedOut {
        path: path.to_string(),
        kind: located.as_ref().map(|at| at.kind().to_string()),
        id: located.as_ref().map(|at| at.id().to_string()),
        project: located
            .as_ref()
            .and_then(|at| at.var("project"))
            .map(str::to_string),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusIn {
    #[serde(default)]
    fetch: bool,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitIn {
    message: Option<String>,
    #[serde(default)]
    all: bool,
    changeset: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscardIn {
    #[serde(default)]
    force: bool,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIn {
    file: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionalIdIn {
    id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdIn {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionDiscardIn {
    id: String,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteAddIn {
    name: String,
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameIn {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionalNameIn {
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushIn {
    name: Option<String>,
    #[serde(default)]
    force: bool,
}

/// Runs host operation `op` on `raw` (validated against its input schema)
/// over `repo`, reading `context`, classifying paths with `kinds`.
pub(crate) fn serve(
    op: &str,
    raw: Value,
    repo: &mut dyn PlanRepo,
    context: &CallContext,
    kinds: &KindRegistry,
) -> Result<Served, ExtensionError> {
    match op {
        "repo.status" => status(decode(raw)?, repo, context),
        "repo.commit" => commit(decode(raw)?, repo),
        "repo.discard" => discard(decode(raw)?, repo),
        "repo.conflicts" => {
            let merge = repo
                .merge_in_progress()
                .map_err(failed("failed to check merge state"))?;
            let unmerged = if merge {
                repo.unmerged()
                    .map_err(failed("failed to list unmerged files"))?
                    .iter()
                    .map(|path| conflicted(kinds, path))
                    .collect()
            } else {
                Vec::new()
            };
            Served::new(ConflictsOut { merge, unmerged })
        }
        "repo.resolve" => {
            let FileIn { file } = decode(raw)?;
            let result = repo
                .resolve(&file)
                .map_err(failed("failed to resolve conflict"))?;
            Served::new(ResolveOut {
                path: result.path,
                remaining: result.remaining,
                merge_completed: result.merge_completed,
            })
        }
        "session.id" => {
            let resolved = repo.session().ok_or_else(|| {
                refused(
                    "repo.no-session",
                    "this plan repo resolved no session — set RDM_SESSION to pin one",
                )
            })?;
            Served::new(SessionIdOut {
                id: resolved.id.as_str().to_string(),
                rung: resolved.rung.number(),
                resolve_micros: u64::try_from(resolved.resolve_micros).unwrap_or(u64::MAX),
                lease_bootstrapped: resolved.lease_bootstrapped,
            })
        }
        "session.journal" => {
            let OptionalIdIn { id } = decode(raw)?;
            let paths = session_paths(repo)?;
            let id = match id {
                Some(raw) => session_id(&raw, ID_CHARS)?,
                None => current(repo)?,
            };
            let entries = journal::read_journal(&paths, &id).map_err(failed(&format!(
                "failed to read the journal for changeset {id}"
            )))?;
            Served::new(JournalOut {
                id: id.as_str().to_string(),
                paths: entries,
            })
        }
        "session.list" => {
            let paths = session_paths(repo)?;
            let current = repo.session().map(|session| session.id.clone());
            let summaries =
                journal::list_changesets(&paths, system_process_table(), current.as_ref())
                    .map_err(failed("failed to list changesets"))?;
            Served::new(summaries.iter().map(changeset_out).collect::<Vec<_>>())
        }
        "session.adopt" => {
            let IdIn { id } = decode(raw)?;
            let id = session_id(&id, ID_CHARS)?;
            let paths = session_paths(repo)?;
            journal::adopt_changeset(&paths, system_process_table(), &RealEnv, &id)
                .map_err(failed(&format!("failed to adopt changeset {id}")))?;
            Served::new(json!({ "id": id.as_str() }))
        }
        "session.discard" => {
            let SessionDiscardIn { id, force } = decode(raw)?;
            let id = session_id(&id, ID_CHARS)?;
            if !force {
                return Err(refused(
                    "repo.force-required",
                    format!(
                        "refusing to discard changeset {id} without --force — discarding a \
                         journal is irreversible"
                    ),
                ));
            }
            let paths = session_paths(repo)?;
            let discarded = journal::discard_changeset(&paths, &id)
                .map_err(failed(&format!("failed to discard changeset {id}")))?;
            Served::new(SessionDiscardOut {
                id: id.as_str().to_string(),
                discarded,
            })
        }
        "session.gc" => {
            let paths = session_paths(repo)?;
            let procs = system_process_table();
            let leases = lease::gc(&paths, procs);
            // Sweeping journals is deliberately confined to this operation:
            // truncation is an append-only tombstone, so a fully-committed
            // journal keeps its lines until something rewrites it, and a
            // rewrite is never worth doing on a hot path. It is NOT confined
            // here because no-live-lease proves quiescence — it does not,
            // since an explicit RDM_SESSION and a harness-published id never
            // create a lease, and this operation may well run from a process
            // that shares neither with whoever is appending. The journal lock
            // is what makes the sweep safe: an append in flight holds it
            // shared, so the sweep skips that changeset rather than rewriting
            // under it.
            let current = repo.session().map(|session| session.id.clone());
            let journals = journal::gc_changesets(&paths, procs, current.as_ref());
            Served::new(GcOut { leases, journals })
        }
        "remote.add" => {
            let RemoteAddIn { name, url } = decode(raw)?;
            let added = repo
                .add_remote(&name, &url)
                .map_err(failed("failed to add remote"))?;
            Served::new(RemoteOut {
                name: added.name,
                url: added.url,
            })
        }
        "remote.remove" => {
            let NameIn { name } = decode(raw)?;
            repo.remove_remote(&name)
                .map_err(failed("failed to remove remote"))?;
            Served::new(json!({ "name": name }))
        }
        "remote.list" => {
            let remotes = repo.remotes().map_err(failed("failed to list remotes"))?;
            Served::new(
                remotes
                    .into_iter()
                    .map(|remote| RemoteOut {
                        name: remote.name,
                        url: remote.url,
                    })
                    .collect::<Vec<_>>(),
            )
        }
        "remote.fetch" => {
            let OptionalNameIn { name } = decode(raw)?;
            let remote = remote_of(name, context)?;
            repo.fetch(&remote)
                .map_err(sync_failed("failed to fetch from remote"))?;
            Served::new(FetchOut {
                sync: counts(repo, &remote),
                remote,
            })
        }
        "remote.push" => {
            let PushIn { name, force } = decode(raw)?;
            let remote = remote_of(name, context)?;
            let pushed = repo
                .push(&remote, force)
                .map_err(sync_failed("failed to push"))?;
            Served::new(PushOut {
                remote: pushed.remote,
                branch: pushed.branch,
                commits_pushed: pushed.commits_pushed,
                changed: pushed.changed,
                sync: counts(repo, &remote),
            })
        }
        "remote.pull" => {
            let OptionalNameIn { name } = decode(raw)?;
            let remote = remote_of(name, context)?;
            let pulled = repo.pull(&remote).map_err(sync_failed("failed to pull"))?;
            let sync = counts(repo, &remote);
            let out = match pulled {
                PullOutcome::Success(pulled) => PullOut {
                    remote: pulled.remote,
                    branch: pulled.branch,
                    changed: pulled.changed,
                    commits_merged: pulled.commits_merged,
                    conflict: false,
                    merge_started: false,
                    conflicted: Vec::new(),
                    sync,
                },
                PullOutcome::Conflict(conflict) => PullOut {
                    remote: conflict.remote,
                    branch: conflict.branch,
                    changed: false,
                    commits_merged: 0,
                    conflict: true,
                    merge_started: conflict.merge_started,
                    conflicted: conflict
                        .conflicted_files
                        .iter()
                        .map(|path| conflicted(kinds, path))
                        .collect(),
                    sync,
                },
            };
            Served::new(out)
        }
        other => Err(ExtensionError::new(
            "repo.unknown-operation",
            format!("the repo extension has no operation `{other}`"),
            ErrorClass::NotFound,
        )),
    }
}

/// The store's own session's id.
fn current(repo: &dyn PlanRepo) -> Result<SessionId, ExtensionError> {
    repo.session()
        .map(|session| session.id.clone())
        .ok_or_else(|| {
            refused(
                "repo.no-session",
                "this plan repo resolved no session — set RDM_SESSION to pin one",
            )
        })
}

fn changeset_out(summary: &ChangesetSummary) -> ChangesetOut {
    ChangesetOut {
        id: summary.id.clone(),
        paths: summary.paths,
        liveness: match summary.liveness {
            LivenessState::Current => "current",
            LivenessState::Live => "live",
            LivenessState::Unleased => "unleased",
            LivenessState::Orphaned => "orphaned",
        }
        .to_string(),
    }
}

fn status(
    StatusIn { fetch, all }: StatusIn,
    repo: &mut dyn PlanRepo,
    context: &CallContext,
) -> Result<Served, ExtensionError> {
    let merge = if repo
        .merge_in_progress()
        .map_err(failed("failed to check merge state"))?
    {
        let unmerged = repo
            .unmerged()
            .map_err(failed("failed to list unmerged files"))?;
        Some(MergeOut {
            unmerged: unmerged.len(),
        })
    } else {
        None
    };
    let report = repo
        .status_report(all)
        .map_err(failed("failed to get git status"))?;
    let mut warnings = Vec::new();
    let mut sync = None;
    if let Some(remote) = context_remote(context, STATUS_REMOTE) {
        if fetch && let Err(err) = repo.fetch(&remote) {
            warnings.push(Warning::new(
                "repo.fetch-failed",
                format!("fetch failed: {err}"),
            ));
        }
        match repo.sync_status(&remote) {
            Ok(found) => {
                sync = found.map(|found| SyncOut {
                    remote: found.remote,
                    branch: found.branch,
                    ahead: found.ahead,
                    behind: found.behind,
                });
            }
            Err(err) => warnings.push(Warning::new(
                "repo.sync-unknown",
                format!("could not determine sync status: {err}"),
            )),
        }
    }
    Ok(Served {
        output: to_value(StatusOut {
            changes: changes_out(&report),
            merge,
            sync,
        })?,
        warnings,
        commit: None,
    })
}

fn commit(
    CommitIn {
        message,
        all,
        changeset,
    }: CommitIn,
    repo: &mut dyn PlanRepo,
) -> Result<Served, ExtensionError> {
    let named = match (&changeset, all) {
        (Some(_), true) => {
            return Err(invalid(
                "repo.conflicting-input",
                "`all` and `changeset` cannot be given together — `all` commits every \
                 changeset already",
            ));
        }
        (Some(raw), false) => Some(session_id(raw, "run `rdm session list` to see them")?),
        (None, _) => None,
    };
    let target = match (&named, all) {
        (_, true) => CommitTarget::WholeTree,
        (Some(id), false) => CommitTarget::Changeset(id),
        (None, false) => CommitTarget::Session,
    };
    let outcome = repo
        .commit(target, message.as_deref())
        .map_err(failed("failed to create git commit"))?;
    // The continuity advisory is given only when the outcome is a symptom
    // of a fragmented harness, and never for a whole-tree commit.
    let advisory = if !all && outcome.is_continuity_symptom() {
        repo.continuity_advisory()
    } else {
        None
    };
    let commit = outcome.sha.as_ref().map(|sha| CommitInfo {
        id: sha.clone(),
        paths: outcome.committed.clone(),
    });
    Ok(Served {
        output: to_value(CommitOut {
            commit: outcome.sha.clone(),
            changeset: outcome.changeset.clone(),
            skipped: outcome.skipped_missing.clone(),
            advisory,
            changes: changes_out(&outcome.report),
        })?,
        warnings: Vec::new(),
        commit,
    })
}

fn discard(
    DiscardIn { force, all }: DiscardIn,
    repo: &mut dyn PlanRepo,
) -> Result<Served, ExtensionError> {
    if !force {
        return Err(refused(
            "repo.force-required",
            "discarding changes is irreversible — pass --force to confirm",
        ));
    }
    let merge_aborted = repo
        .merge_in_progress()
        .map_err(failed("failed to check merge state"))?;
    if merge_aborted {
        repo.abort_merge()
            .map_err(failed("failed to abort merge"))?;
    }
    let mut warnings = Vec::new();
    let outcome = (|| {
        if all {
            let report = repo
                .status_report(true)
                .map_err(failed("failed to get git status"))?;
            if !report.is_clean() {
                // Name what is about to be destroyed *before* destroying it.
                warnings.extend(destroyed_changesets(repo));
            }
        }
        repo.discard(all)
            .map_err(failed("failed to discard changes"))
    })();
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(err) if merge_aborted => {
            return Err(ExtensionError {
                message: format!(
                    "aborted the in-progress merge, then the discard failed: {}",
                    err.message
                ),
                ..err
            });
        }
        Err(err) => return Err(err),
    };
    Ok(Served {
        output: to_value(DiscardOut {
            merge_aborted,
            restored: outcome.restored.clone(),
            skipped: outcome.skipped_overwritten.clone(),
            changes: changes_out(&outcome.report),
        })?,
        warnings,
        commit: None,
    })
}

/// The warning naming every other changeset a whole-tree discard destroys,
/// when there is one.
fn destroyed_changesets(repo: &dyn PlanRepo) -> Option<Warning> {
    let paths = repo.session_paths()?;
    let current = repo.session().map(|session| session.id.clone());
    let changesets =
        journal::list_changesets(paths, system_process_table(), current.as_ref()).ok()?;
    let others: Vec<&ChangesetSummary> = changesets
        .iter()
        .filter(|c| current.as_ref().is_none_or(|id| id.as_str() != c.id))
        .collect();
    if others.is_empty() {
        return None;
    }
    let mut message = format!(
        "--all destroys the uncommitted work of {} other changeset(s):",
        others.len()
    );
    for c in others {
        let flag = c
            .liveness
            .label()
            .map(|label| format!(" ({label})"))
            .unwrap_or_default();
        message.push_str(&format!("\n  {} — {} path(s){flag}", c.id, c.paths));
    }
    Some(Warning::new("repo.destroys-changesets", message))
}

// ---------------------------------------------------------------------------
// Views: today's sentences.

fn read<T: DeserializeOwned>(output: &Value) -> Result<T, ExtensionError> {
    serde_json::from_value(output.clone()).map_err(|err| {
        ExtensionError::new(
            "repo.view",
            format!("the output is not this operation's: {err}"),
            ErrorClass::Internal,
        )
    })
}

/// `lines` as one text block, when there are any.
fn block(view: View, lines: Vec<String>) -> View {
    if lines.is_empty() {
        view
    } else {
        view.paragraph(lines.join("\n"))
    }
}

fn notes(changes: &ChangesOut) -> Vec<String> {
    [
        repo::others_summary(changes.others.len()),
        repo::unattributed_summary(changes.unattributed.len()),
    ]
    .into_iter()
    .flatten()
    .map(|note| format!("  {note}"))
    .collect()
}

fn status_view(out: &StatusOut) -> View {
    let mut view = View::new();
    if let Some(merge) = &out.merge {
        view = view.paragraph(if merge.unmerged > 0 {
            format!(
                "Merge in progress — {} conflict(s) remaining. Run `rdm conflicts` for details.",
                merge.unmerged
            )
        } else {
            "Merge in progress — all conflicts resolved. Run `rdm resolve <file>` or `git \
             commit --no-edit` to complete."
                .to_string()
        });
    }
    let user = &out.changes.user;
    let mut tail = Vec::new();
    if user.is_empty() {
        tail.push("No uncommitted changes.".to_string());
    } else {
        let mut lines = vec!["Uncommitted changes:".to_string()];
        for file in user {
            let prefix = match file.change {
                ChangeKind::Added => "  added:    ",
                ChangeKind::Modified => "  modified: ",
                ChangeKind::Deleted => "  deleted:  ",
            };
            lines.push(format!("{prefix}{}", file.path));
        }
        view = block(view, lines);
        tail.push(format!(
            "{} file(s) changed. Run `rdm commit` to persist or `rdm discard --force` to reset.",
            user.len()
        ));
    }
    tail.extend(notes(&out.changes));
    view = block(view, tail);
    if let Some(sync) = &out.sync {
        let (remote, branch) = (&sync.remote, &sync.branch);
        view = view.paragraph(match (sync.ahead, sync.behind) {
            (0, 0) => format!("Up to date with '{remote}/{branch}'."),
            (a, 0) => format!("Your branch is ahead of '{remote}/{branch}' by {a} commit(s)."),
            (0, b) => format!("Your branch is behind '{remote}/{branch}' by {b} commit(s)."),
            (a, b) => {
                format!(
                    "Your branch and '{remote}/{branch}' have diverged ({a} ahead, {b} behind)."
                )
            }
        });
    }
    view
}

fn commit_view(out: &CommitOut) -> View {
    let changes = &out.changes;
    let committed = format!("Committed {} file(s).", changes.user.len());
    let skipped = repo::skipped_missing_summary(&out.skipped);
    let Some(changeset) = &out.changeset else {
        // A whole-tree commit, which no changeset owns.
        return View::new().paragraph(match &out.commit {
            Some(_) => committed,
            None => "Nothing to commit.".to_string(),
        });
    };
    let mut view = View::new();
    match &out.commit {
        Some(sha) => {
            let mut lines = vec![
                committed,
                format!("  commit: {}", &sha[..sha.len().min(12)]),
                format!("  changeset: {changeset}"),
            ];
            lines.extend(skipped.map(|note| format!("  {note}")));
            lines.extend(notes(changes));
            view = block(view, lines);
        }
        // Deliberately NOT `Nothing to commit.` when the tree is dirty: those
        // paths belong to no changeset this process can see (a real other
        // changeset, or none at all), and silently saying nothing (or
        // sweeping them) is how work gets lost.
        None if !changes.others.is_empty() || !changes.unattributed.is_empty() => {
            view = view.paragraph("Nothing in this session's changeset to commit.");
            let paths = |files: &[FileChangeOut]| {
                files
                    .iter()
                    .map(|file| format!("  {}", file.path))
                    .collect::<Vec<_>>()
            };
            if !changes.others.is_empty() {
                let mut lines = vec![format!(
                    "{} uncommitted path(s) belong to another changeset:",
                    changes.others.len()
                )];
                lines.extend(paths(&changes.others));
                view = block(view, lines).paragraph(concat!(
                    "Recover them with one of:\n",
                    "  rdm session list                 # find the owning changeset\n",
                    "  rdm commit --changeset <id>      # commit that changeset\n",
                    "  rdm commit --all                 # commit the whole working tree",
                ));
            }
            if !changes.unattributed.is_empty() {
                let mut lines = vec![format!(
                    "{} uncommitted path(s) are not attributed to any changeset:",
                    changes.unattributed.len()
                )];
                lines.extend(paths(&changes.unattributed));
                view = block(view, lines).paragraph(concat!(
                    "No changeset owns them, so recover them with:\n",
                    "  rdm commit --all                 # commit the whole working tree",
                ));
            }
            if let Some(note) = skipped {
                view = view.paragraph(note);
            }
            if let Some(note) = &out.advisory {
                view = view.paragraph(note.clone());
            }
        }
        // A changeset can reduce to nothing *because* its files vanished, so
        // every path it named was skipped and the tree still matches HEAD.
        None => {
            let mut lines = vec!["Nothing to commit.".to_string()];
            lines.extend(skipped);
            view = block(view, lines);
            if let Some(note) = &out.advisory {
                view = view.paragraph(note.clone());
            }
        }
    }
    view
}

fn discard_view(out: &DiscardOut) -> View {
    let mut lines = Vec::new();
    if out.merge_aborted {
        lines.push("Aborted in-progress merge.".to_string());
    }
    let changes = &out.changes;
    if changes.user.is_empty() {
        lines.push("Nothing in this session's changeset to discard.".to_string());
    } else {
        lines.push(format!("Discarded {} file(s).", out.restored.len()));
        for file in &changes.user {
            if out.skipped.contains(&file.path) {
                lines.push(format!(
                    "  skipped:  {} (changed by another session — left in place)",
                    file.path
                ));
                continue;
            }
            let prefix = match file.change {
                ChangeKind::Added => "  removed:  ",
                ChangeKind::Modified | ChangeKind::Deleted => "  restored: ",
            };
            lines.push(format!("{prefix}{}", file.path));
        }
        lines.extend(
            repo::skipped_overwritten_summary(&out.skipped).map(|note| format!("  {note}")),
        );
    }
    lines.extend(notes(changes));
    block(View::new(), lines)
}

fn conflicted_text(item: &ConflictedOut) -> String {
    match (&item.kind, &item.id) {
        (Some(kind), Some(id)) => format!("{} — {kind}/{id}", item.path),
        _ => item.path.clone(),
    }
}

fn conflicts_view(out: &ConflictsOut) -> View {
    if !out.merge {
        return View::new().paragraph("No merge in progress.");
    }
    if out.unmerged.is_empty() {
        return View::new().paragraph(
            "Merge in progress but all conflicts are resolved.\nRun `rdm resolve <file>` on \
             any remaining file to complete the merge,\nor commit manually with `git commit \
             --no-edit`.",
        );
    }
    let lines = out
        .unmerged
        .iter()
        .map(|item| format!("  {}", conflicted_text(item)))
        .collect();
    block(
        View::new().paragraph(format!(
            "Merge in progress — {} conflict(s) remaining:",
            out.unmerged.len()
        )),
        lines,
    )
    .paragraph(
        "Edit each file to resolve conflicts, then run `rdm resolve <file>`.\nRun `rdm discard \
         --force` to abort the merge.",
    )
}

fn pull_view(out: &PullOut) -> View {
    if out.conflict {
        let lines = out
            .conflicted
            .iter()
            .map(|item| format!("  conflict: {}", conflicted_text(item)))
            .collect();
        return block(
            View::new().paragraph(format!(
                "Merge conflict: {} file(s) need resolution.",
                out.conflicted.len()
            )),
            lines,
        )
        .paragraph(if out.merge_started {
            "Edit the conflicted files, then run `rdm resolve <file>` for each.\nRun `rdm \
             conflicts` to see the full list.\nRun `rdm discard --force` to abort the merge \
             and discard changes."
        } else {
            "Nothing was changed. To resolve the conflict, commit or discard what is \
             uncommitted, then run `rdm remote pull` in the plan repo."
        });
    }
    View::new().paragraph(if out.changed {
        format!(
            "Pulled {} commit(s) from {}/{}.",
            out.commits_merged, out.remote, out.branch
        )
    } else {
        "Already up to date.".to_string()
    })
}

/// Describes host operation `op`'s `output`.
fn view_of(op: &str, output: &Value) -> Result<View, ExtensionError> {
    let field = |name: &str| {
        output
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Ok(match op {
        "repo.status" => status_view(&read(output)?),
        "repo.commit" => commit_view(&read(output)?),
        "repo.discard" => discard_view(&read(output)?),
        "repo.conflicts" => conflicts_view(&read(output)?),
        "repo.resolve" => {
            let out: ResolveOut = read(output)?;
            View::new().paragraph(format!(
                "Resolved: {}\n{}",
                out.path,
                if out.merge_completed {
                    "All conflicts resolved — merge complete.".to_string()
                } else {
                    format!(
                        "{} conflict(s) remaining. Run `rdm conflicts` to see them.",
                        out.remaining
                    )
                }
            ))
        }
        // The bare id, so a shell captures it with `$(rdm session id)`.
        "session.id" => View::new().paragraph(field("id")),
        "session.journal" => {
            let out: JournalOut = read(output)?;
            if out.paths.is_empty() {
                View::new().paragraph(format!("Changeset {} has journaled no paths.", out.id))
            } else {
                let mut lines = vec![format!(
                    "Changeset {} journaled {} path(s):",
                    out.id,
                    out.paths.len()
                )];
                lines.extend(
                    out.paths
                        .iter()
                        .map(|entry| format!("  {:<7} {}", entry.kind.as_str(), entry.path)),
                );
                block(View::new(), lines)
            }
        }
        "session.list" => {
            let out: Vec<ChangesetOut> = read(output)?;
            if out.is_empty() {
                View::new().paragraph("No changesets recorded.")
            } else {
                let lines = out
                    .iter()
                    .map(|summary| {
                        let flag = match summary.liveness.as_str() {
                            "unleased" | "orphaned" => format!(" ({})", summary.liveness),
                            _ => String::new(),
                        };
                        format!("{}  {} path(s){flag}", summary.id, summary.paths)
                    })
                    .collect();
                block(View::new(), lines)
            }
        }
        "session.adopt" => View::new().paragraph(format!(
            "Adopted changeset {}; this session's later mutations join it.",
            field("id")
        )),
        "session.discard" => {
            let out: SessionDiscardOut = read(output)?;
            View::new().paragraph(if out.discarded {
                format!("Discarded changeset {}.", out.id)
            } else {
                format!("No changeset {} to discard.", out.id)
            })
        }
        "session.gc" => {
            let out: GcOut = read(output)?;
            View::new().paragraph(format!(
                "Removed {} stale lease(s).\nRemoved {} fully-committed changeset journal(s).",
                out.leases, out.journals
            ))
        }
        "remote.add" => View::new().paragraph(format!(
            "Added remote '{}' ({})",
            field("name"),
            field("url")
        )),
        "remote.remove" => View::new().paragraph(format!("Removed remote '{}'", field("name"))),
        "remote.list" => {
            let out: Vec<RemoteOut> = read(output)?;
            View::new().table(
                vec!["Name".to_string(), "Url".to_string()],
                out.into_iter()
                    .map(|remote| vec![remote.name, remote.url])
                    .collect(),
                Some("No remotes configured.".to_string()),
            )
        }
        "remote.fetch" => View::new().paragraph(format!("Fetched from '{}'.", field("remote"))),
        "remote.push" => {
            let out: PushOut = read(output)?;
            View::new().paragraph(if !out.changed {
                "Already up to date.".to_string()
            } else {
                format!(
                    "Pushed {} commit(s) to {}/{}.",
                    out.commits_pushed, out.remote, out.branch
                )
            })
        }
        "remote.pull" => pull_view(&read(output)?),
        other => {
            return Err(ExtensionError::new(
                "repo.unknown-operation",
                format!("the repo extension has no operation `{other}`"),
                ErrorClass::NotFound,
            ));
        }
    })
}

impl Extension for RepoExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let internal =
            |err: String| ExtensionError::new("repo.manifest", err, ErrorClass::Internal);
        Ok(Manifest {
            name: RepoExtension::NAME.to_string(),
            version: Version::parse(env!("CARGO_PKG_VERSION"))
                .map_err(|err| internal(err.to_string()))?,
            api: VersionReq::parse("^0.1").map_err(|err| internal(err.to_string()))?,
            requires: BTreeMap::new(),
            operations: operations(),
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    /// Never reached: the host serves its own operations, and refuses one
    /// called through a [`Host`].
    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Err(ExtensionError::new(
            "host.top-level-only",
            format!("`{op}` is a host operation, served by the host at top level only"),
            ErrorClass::Refused,
        ))
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        view_of(request.op, request.output)
    }
}
