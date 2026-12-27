//! The `worktrees` extension: the review-source pin and the worktree side
//! of a status write as host operations.

use std::path::{Path, PathBuf};

use rdm_core::config::ResolvedValue;
use rdm_core::item_ref::ItemRef;
use rdm_core::ops::status_write::SourceBinding;
use rdm_extkit::Kit;
use rdm_extkit::schema::{boolean, described, object, object_with, project, slug, string};
use rdm_git::worktree::{PruneOptions, RemoveOptions, WorktreeError};
use rdm_host::{
    AdapterHints, CommandHint, ErrorClass, Event, EventDetail, EventName, Extension,
    ExtensionError, Host, HostStore, Manifest, OperationSpec, Subscription, Verdict, View,
    ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::items::PlanItems;
use crate::json::{ThrowawayJson, WorktreeJson, prune_json};
use crate::landing::{self, LandCheckError, LandRecordError};
use crate::status::{HostWorktrees, StatusRequest, worktree_status};
use crate::verify::{
    EXIT_ITEM_UNRESOLVED, EXIT_UNRESOLVED, EXIT_UNRUNNABLE, item_worktree, multi_line_refusal,
};

/// The built-in `worktrees` extension.
///
/// It offers two read-only operations over the host's workspace ports:
///
/// - **`review.source`**: the committed source identity a review of an item
///   binds — the registered checkout, its branch, the base and head, the
///   changed files and the diff. It is the `rdm review source` command,
///   generated from its spec and printed through its view
///   ([`crate::display::review_source`]).
/// - **`worktree.status`**: the worktree side of one `phase.update` or
///   `task.update` status write — the explicit source binding's identity,
///   the validated `start_commit`, and the `reviewed` gate's observation of
///   the item's worktree — which those writers call.
///
/// Both read the repositories through the host's workspace ports. Ten
/// **local** operations act on the machine the adapter runs on, in the
/// directory it was invoked in, through `rdm-git` ([`crate::commands`]):
/// `worktree.add`, `worktree.list`, `worktree.current`,
/// `worktree.land-check`, `worktree.land-record`, `worktree.remove`,
/// `worktree.prune`, `worktree.throwaway` and `worktree.throwaway-remove`
/// (the `rdm worktree` commands), and `verify.run`, which spawns the
/// project's verification command (`rdm verify run`, its exit status the
/// command's). Only `worktree.land-record` stages a plan-repo write: it
/// sets items to `done` through `phase.update` and `task.update`, and adds
/// the fields that the extension contributes to them. Every operation reads plan
/// items only through the item operations (`phase.get`, `task.get`,
/// `roadmap.get`, `roadmap.show` for a roadmap's progress, and
/// `roadmap.records` for all its phases; see [`crate::items`]), and their
/// approvals through `gate.approvals`. Only the landing record goes to the
/// documents themselves, to add its fields.
///
/// It subscribes to `post-write` for reviews, to keep the commits of a
/// submitted change review in the source repository.
#[derive(Debug, Default)]
pub struct WorktreesExtension;

impl WorktreesExtension {
    /// The extension's name.
    pub const NAME: &'static str = "worktrees";

    /// The extension.
    #[must_use]
    pub fn new() -> WorktreesExtension {
        WorktreesExtension
    }
}

pub(crate) const KIT: Kit = Kit::new(WorktreesExtension::NAME);

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "review.source".to_string(),
            summary: "The source identity a review of an item binds: checkout, branch, base, head"
                .to_string(),
            input: object(
                &["project", "on"],
                json!({
                    "project": described(project(), "Project the item belongs to"),
                    "on": described(slug(), "Intended phase/<roadmap>/<stem> or task/<slug>"),
                    "source": described(
                        string(),
                        "Existing registered source checkout (task bindings also require --base)"
                    ),
                    "base": described(string(), "Explicit committed review base"),
                    "expected_head": described(
                        string(),
                        "Full expected source HEAD; refuse a moved checkout. The one exception \
                         is `--no-code`, which reports a moved head as `headMovedFrom` and \
                         exits 0"
                    ),
                    "expected_branch": described(string(), "Expected source branch"),
                    "no_code": described(
                        boolean(),
                        "Declare an intentional review with no committed code diff. It also \
                         turns a HEAD that differs from `--expected-head` into a \
                         `headMovedFrom` field on the report instead of a refusal"
                    )
                }),
            ),
            output: object_with(&["item", "repository", "path", "branch", "base", "head"]),
            mutates: false,
            hints: AdapterHints::default().project("project").command(
                CommandHint::default().about(
                    "Never creates or changes a worktree: it reads the registered checkout's \
                     committed range.",
                ),
            ),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "worktree.status".to_string(),
            summary: "The worktree side of a status write: source binding, start commit, \
                      worktree observation"
                .to_string(),
            input: object(
                &["project", "item"],
                json!({
                    "project": project(),
                    "item": { "type": "object" },
                    "source": { "type": "object" },
                    "start_commit": string(),
                    "started_head": string(),
                    "observe": boolean()
                }),
            ),
            output: json!({ "type": "object" }),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
        },
    ]
    .into_iter()
    .chain(local_operations())
    .collect()
}

/// `rdm worktree`'s help line.
const WORKTREE_ABOUT: &str = "Manage git worktrees keyed to plan items in the project (code) repo";

/// `rdm verify`'s help line, shared with the projects extension's
/// `verify.resolve`.
const VERIFY_ABOUT: &str = "Resolve and run the project's configured verification command";

/// `rdm worktree <verb>`: a local command whose warnings stay on stderr,
/// with long help `about` when it has one.
fn worktree_command(verb: &str, about: Option<&str>) -> CommandHint {
    let command = CommandHint::default()
        .path(&["worktree", verb])
        .group_about(WORKTREE_ABOUT)
        .warnings_on_stderr();
    match about {
        Some(about) => command.about(about),
        None => command,
    }
}

/// A local operation: it acts on the adapter's machine — a git repository,
/// or a process it spawns — and stages nothing, printed through its view.
/// `worktree.land-record` is the one that does stage a write.
fn local(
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
        hints: hints.local(),
        renders: Vec::new(),
        view: true,
    }
}

/// One worktree, as the worktree operations answer it ([`WorktreeJson`]).
fn worktree_output() -> Value {
    object_with(&["item", "branch", "path"])
}

/// The `source` property of the throwaway operations.
fn throwaway_source() -> Value {
    described(
        string(),
        "A checkout of the project repo the worktree belongs to (defaults to the current \
         directory)",
    )
}

/// What `worktree.land-check` answers with: [`landing::Report`].
fn land_check_output() -> Value {
    let list_of = |fields: &[&str]| json!({ "type": "array", "items": object_with(fields) });
    json!({
        "type": "object",
        "required": [
            "branch", "default_branch", "base", "head", "rebase", "blocked", "items", "rebased",
            "unreviewed", "unapproved", "notes"
        ],
        "properties": {
            "branch": string(),
            "default_branch": string(),
            "base": string(),
            "head": string(),
            "rebase": boolean(),
            "blocked": boolean(),
            "items": list_of(&["item", "reviews"]),
            "rebased": boolean(),
            "unreviewed": list_of(&["sha", "subject"]),
            "unapproved": list_of(&["item", "reason"]),
            "notes": { "type": "array", "items": string() }
        }
    })
}

#[allow(clippy::too_many_lines)]
fn local_operations() -> Vec<OperationSpec> {
    vec![
        local(
            "worktree.add",
            "Create (or reuse) a worktree for a plan item",
            object(
                &["project", "item"],
                json!({
                    "item": described(string(), "Plan item to key the worktree/branch to"),
                    "base": described(
                        string(),
                        "Base ref to branch from (defaults to the invoking checkout's current \
                         branch, falling back to HEAD if detached)"
                    ),
                    "project": described(project(), "Project to resolve the item against")
                }),
            ),
            worktree_output(),
            AdapterHints::default()
                .positional(&["item"])
                .project("project")
                .command(worktree_command(
                    "add",
                    Some(
                        "The item is `<roadmap>/<phase-stem-or-number>`, `task/<slug>`, or a \
                         bare `<roadmap>` (one worktree on `roadmap/<slug>` shared by all its \
                         phases).",
                    ),
                )),
        ),
        local(
            "worktree.list",
            "List rdm-managed worktrees in the current project repo",
            object(&[], json!({})),
            json!({ "type": "array", "items": worktree_output() }),
            AdapterHints::default().command(worktree_command("list", None)),
        ),
        local(
            "worktree.current",
            "Report the plan item the current checkout corresponds to",
            object(
                &[],
                json!({
                    "project": described(
                        project(),
                        "Project to load the item's status from (best-effort: without one, the \
                         status is omitted)"
                    )
                }),
            ),
            json!({ "type": ["object", "null"] }),
            AdapterHints::default()
                .project("project")
                .command(worktree_command(
                    "current",
                    Some(
                        "Detection prefers the rdm worktree marker; otherwise the item is \
                         inferred from the branch name (`phase/<roadmap>/<stem>`, \
                         `task/<slug>`, or `roadmap/<slug>`), so a hand-made worktree or the \
                         main checkout sitting on an item branch is also recognized. Prints \
                         \"Not in an rdm worktree.\" (text) / `null` (JSON) and exits 0 when \
                         the checkout is on neither — e.g. the main checkout on `main`. The \
                         `rdm-do` skill uses this to decide whether to reuse the current \
                         worktree or create a new one. With a resolvable project, the JSON \
                         also carries the item's `status` (or a roadmap's progress).",
                    ),
                )),
        ),
        local(
            "worktree.land-check",
            "Check whether the branch of a roadmap or a task can land",
            object(
                &["project", "item"],
                json!({
                    "item": described(
                        string(),
                        "What to land: `<roadmap>`, `<roadmap>/<phase-stem-or-number>` for the \
                         same branch, or `task/<slug>`"
                    ),
                    "project": described(project(), "Project the item belongs to")
                }),
            ),
            land_check_output(),
            AdapterHints::default()
                .positional(&["item"])
                .project("project")
                .command(
                    worktree_command(
                        "land-check",
                        Some(
                            "A branch lands whole, with every `reviewed` phase of the roadmap. \
                             Each of its commits has to be covered by an approving change review \
                             of such a phase, or of one that is `done`. After a rebase the \
                             commits have other ids, and one approving review of the roadmap over \
                             the whole branch is needed, or for a task a new one of its plan. \
                             Prints the items that would land, and exits with 1 when something is \
                             in the way. Changes nothing.",
                        ),
                    )
                    .fails_when("blocked"),
                ),
        ),
        OperationSpec {
            mutates: true,
            ..local(
                "worktree.land-record",
                "Record that the branch of a roadmap or a task has landed",
                object(
                    &["project", "item", "base"],
                    json!({
                        "item": described(
                            string(),
                            "What landed: `<roadmap>`, `<roadmap>/<phase-stem-or-number>` for the \
                             same branch, or `task/<slug>`"
                        ),
                        "base": described(
                            string(),
                            "Commit that the default branch was at before the merge"
                        ),
                        "project": described(project(), "Project the item belongs to")
                    }),
                ),
                land_check_output(),
                AdapterHints::default()
                    .positional(&["item"])
                    .project("project")
                    .command(worktree_command(
                        "land-record",
                        Some(
                            "Run it after the merge, with `base` of the last `land-check`. It \
                             checks the landing once more from there, and refuses when the branch \
                             is not on the default branch or its commits were not approved. Then \
                             it sets each item that landed to `done`, with the landed commit, \
                             what was reviewed, what landed, and the review that approved it: \
                             all of them or none.",
                        ),
                    )),
            )
        },
        local(
            "worktree.remove",
            "Remove an rdm-managed worktree by item or path",
            object(
                &["project", "target"],
                json!({
                    "target": described(
                        string(),
                        "Item (`<roadmap>/<phase-stem-or-number>`, `task/<slug>`, or \
                         `<roadmap>`) or worktree path"
                    ),
                    "delete_branch": described(boolean(), "Also delete the worktree's branch"),
                    "force": described(
                        boolean(),
                        "Remove even if dirty (and force-delete the branch)"
                    ),
                    "project": described(
                        project(),
                        "Project to resolve a phase-number item against"
                    )
                }),
            ),
            object_with(&["item", "branch", "path", "target"]),
            AdapterHints::default()
                .positional(&["target"])
                .project("project")
                .command(worktree_command(
                    "remove",
                    Some(
                        "The phases of a roadmap share its worktree. `<roadmap>/<phase>` removes \
                         it too, once the branch has landed and no other phase is `in-progress` \
                         or `needs-review`; until then it is refused, also with `--force`. \
                         `<roadmap>` removes it whatever its phases are at.",
                    ),
                )),
        ),
        local(
            "worktree.prune",
            "Remove every worktree whose plan item is already `done`, in one pass",
            object(
                &["project"],
                json!({
                    "project": described(
                        project(),
                        "Project to resolve worktree items against"
                    ),
                    "delete_branch": described(
                        boolean(),
                        "Also delete each pruned worktree's branch"
                    ),
                    "force": described(
                        boolean(),
                        "Prune even dirty worktrees (and force-delete their branches)"
                    ),
                    "dry_run": described(
                        boolean(),
                        "Report what would be pruned without removing anything"
                    )
                }),
            ),
            object_with(&["results", "dry_run"]),
            AdapterHints::default()
                .project("project")
                .command(worktree_command(
                    "prune",
                    Some(
                        "Enumerates rdm-managed worktrees, keeps only those whose item \
                         resolves to a `done` status, and removes them. Dirty worktrees are \
                         skipped unless `--force`; `--delete-branch` also deletes each pruned \
                         branch; `--dry-run` reports what would be removed without removing \
                         anything.",
                    ),
                )),
        ),
        local(
            "worktree.throwaway",
            "Create, or reset, a disposable worktree at a commit",
            object(
                &["id", "head"],
                json!({
                    "id": described(
                        string(),
                        "Id to name the worktree by: 1 to 64 lowercase letters, digits and `-`, \
                         starting with a letter or digit"
                    ),
                    "head": described(string(), "Full id of the commit to check out, detached"),
                    "source": throwaway_source()
                }),
            ),
            object_with(&["id", "head", "path", "created"]),
            AdapterHints::default()
                .positional(&["id"])
                .command(worktree_command(
                    "throwaway",
                    Some(
                        "Prints the worktree's path. Running it again with the same id and \
                         commit resets the worktree: tracked files are restored and untracked \
                         ones deleted, while ignored build output is kept. It never resets or \
                         deletes a worktree it did not create, and no other `rdm worktree` \
                         command lists or removes this one: use `rdm worktree \
                         throwaway-remove <ID>`. Creating one also deletes the repository's \
                         throwaway worktrees created more than a day ago. A linked worktree \
                         shares its branches and its stash with the repository, so a branch, \
                         commit or stash made in it stays.",
                    ),
                )),
        ),
        local(
            "worktree.throwaway-remove",
            "Delete a disposable worktree, whatever its state",
            object(
                &["id"],
                json!({
                    "id": described(string(), "Id the worktree was created with"),
                    "source": throwaway_source()
                }),
            ),
            object_with(&["id", "removed"]),
            AdapterHints::default()
                .positional(&["id"])
                .command(worktree_command(
                    "throwaway-remove",
                    Some(
                        "Deletes the worktree `rdm worktree throwaway <ID>` created, with \
                         everything uncommitted in it. Succeeds when there is none.",
                    ),
                )),
        ),
        local(
            "verify.run",
            "Run the configured verification command and report its result",
            object(
                &["project"],
                json!({
                    "item": described(
                        string(),
                        "Plan item whose worktree to run in. Accepts the `rdm worktree add` \
                         grammar (`<roadmap>/<phase>`, `task/<slug>`, or a bare `<roadmap>`) \
                         as well as the kind-prefixed `phase/<roadmap>/<stem>`, \
                         `roadmap/<slug>`, or `task/<slug>` grammar `--on`/`--implements` use \
                         — a phase always resolves to its roadmap's shared worktree. \
                         `plan/<slug>` and `change/<sha>` name no worktree and are refused. \
                         Omit to run in the current directory"
                    ),
                    "project": described(
                        project(),
                        "Project the item belongs to; the command is resolved for it \
                         (`RDM_DISPATCH_VERIFY` first, then that project's override, then the \
                         plan-repo-wide value)"
                    )
                }),
            ),
            json!({
                "type": "object",
                "required": ["resolved", "command", "exit", "tail", "status"],
                "properties": {
                    "resolved": boolean(),
                    "command": { "type": ["string", "null"] },
                    "exit": { "type": ["integer", "null"] },
                    "tail": { "type": ["string", "null"] },
                    "status": { "type": "integer" }
                }
            }),
            AdapterHints::default().project("project").command(
                CommandHint::default()
                    .path(&["verify", "run"])
                    .group_about(VERIFY_ABOUT)
                    .about(
                        "Exit codes: 2 when no command is configured; the command's own exit \
                         code once it runs (so `rdm verify run && …` composes); 1 when the \
                         command was killed by a signal — fail-closed, because an unrunnable \
                         verification is never a pass; 3 when `--item` names no worktree. A \
                         command that legitimately exits 2 is indistinguishable from \
                         `unresolved` by exit code alone, which is why the JSON payload's \
                         `resolved` field is the contract.",
                    )
                    .warnings_on_stderr()
                    .exits_with("status"),
            ),
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceInput {
    project: String,
    on: String,
    source: Option<String>,
    base: Option<String>,
    expected_head: Option<String>,
    expected_branch: Option<String>,
    #[serde(default)]
    no_code: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusInput {
    project: String,
    item: ItemRef,
    #[serde(default)]
    source: SourceBinding,
    start_commit: Option<String>,
    started_head: Option<String>,
    #[serde(default)]
    observe: bool,
}

fn fail(err: crate::Error) -> ExtensionError {
    err.into_extension_error()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddInput {
    project: String,
    item: String,
    base: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CurrentInput {
    project: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LandCheckInput {
    project: String,
    item: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LandRecordInput {
    project: String,
    item: String,
    base: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveInput {
    project: String,
    target: String,
    #[serde(default)]
    delete_branch: bool,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PruneInput {
    project: String,
    #[serde(default)]
    delete_branch: bool,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThrowawayInput {
    id: String,
    head: String,
    source: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThrowawayRemoveInput {
    id: String,
    source: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyRunInput {
    project: String,
    item: Option<String>,
}

/// The directory the adapter was invoked in: where a local operation runs.
///
/// Read from the process rather than from the workspace's checkout facts: a
/// local operation finds the repository around it itself, so reading those
/// would only have the adapter find it a second time.
fn invoking_dir() -> Result<PathBuf, ExtensionError> {
    std::env::current_dir().map_err(|err| {
        KIT.internal(
            "no-invoking-directory",
            format!("cannot determine current directory: {err}"),
        )
    })
}

/// The default branch of `project`'s source repository: the project's own
/// `source.default_branch`, else the configured one.
fn source_default_branch(store: &HostStore<'_>, project: &str) -> Result<String, ExtensionError> {
    let configured = rdm_extkit::status::default_branch(KIT, store, project)?;
    Ok(rdm_extkit::status::source_default_branch(
        store,
        project,
        Some(&configured),
    ))
}

/// The plan repo's root, as the adapter records it.
fn plan_root(host: &dyn Host) -> Result<PathBuf, ExtensionError> {
    host.plan_location()
        .map(|location| PathBuf::from(location.path))
        .ok_or_else(|| {
            KIT.internal(
                "no-plan-location",
                "cannot locate the plan repo: the adapter records none",
            )
        })
}

/// `rdm-git`'s worktree error as the operation's failure, its message kept.
fn worktree_error(err: &WorktreeError) -> ExtensionError {
    let (code, class) = match err {
        WorktreeError::NotAGitRepo(_) => ("not-a-git-repo", ErrorClass::InvalidInput),
        WorktreeError::NoSuchDirectory(_) => ("no-such-directory", ErrorClass::InvalidInput),
        WorktreeError::IsPlanRepo(_) => ("is-plan-repo", ErrorClass::Refused),
        WorktreeError::Dirty(_) => ("dirty", ErrorClass::Refused),
        WorktreeError::UnmergedBranch(_) => ("unmerged-branch", ErrorClass::Refused),
        WorktreeError::NotRdmWorktree(_) => ("not-rdm-worktree", ErrorClass::Refused),
        WorktreeError::NotFound(_) => ("worktree-not-found", ErrorClass::NotFound),
        WorktreeError::InvalidThrowawayId(_) => ("invalid-throwaway-id", ErrorClass::InvalidInput),
        WorktreeError::InvalidThrowawayHead(_) => {
            ("invalid-throwaway-head", ErrorClass::InvalidInput)
        }
        WorktreeError::ThrowawayHeadMismatch { .. } => {
            ("throwaway-head-mismatch", ErrorClass::Refused)
        }
        WorktreeError::ThrowawayPathOccupied(_) => ("throwaway-path-occupied", ErrorClass::Refused),
        WorktreeError::GitMissing => ("git-missing", ErrorClass::Internal),
        WorktreeError::Git(_) => ("git", ErrorClass::Internal),
    };
    ExtensionError::new(format!("{}.{code}", KIT.ns()), err.to_string(), class)
}

/// [`crate::commands::ResolveError`] as the operation's failure: an item
/// operation's own failure as it is, else `rdm-git`'s.
fn resolve_error(err: crate::commands::ResolveError) -> ExtensionError {
    match err {
        crate::commands::ResolveError::Worktree(err) => worktree_error(&err),
        crate::commands::ResolveError::Lookup(err) => err,
    }
}

/// [`crate::commands::RemoveError`] as the operation's failure: a failed
/// lookup as it is, a worktree that is still needed as
/// `worktrees.worktree-needed`, a missing default branch as
/// `worktrees.no-default-branch`, else `rdm-git`'s.
fn remove_error(err: crate::commands::RemoveError) -> ExtensionError {
    use crate::commands::RemoveError;
    match err {
        RemoveError::Worktree(err) => worktree_error(&err),
        RemoveError::Lookup(err) => err,
        refusal @ (RemoveError::Needed { .. } | RemoveError::NoDefaultBranch(_)) => {
            let code = match &refusal {
                RemoveError::NoDefaultBranch(_) => "no-default-branch",
                _ => "worktree-needed",
            };
            ExtensionError::new(
                format!("{}.{code}", KIT.ns()),
                refusal.to_string(),
                ErrorClass::Refused,
            )
        }
    }
}

/// [`LandCheckError`] as the operation's failure: a failed lookup as it is,
/// a worktree error as [`worktree_error`] has it, else a code of its own.
fn land_check_error(err: LandCheckError) -> ExtensionError {
    let (code, class) = match &err {
        LandCheckError::Worktree(err) => return worktree_error(err),
        LandCheckError::Lookup(err) => return err.clone(),
        LandCheckError::NoDefaultBranch(_) => ("no-default-branch", ErrorClass::Refused),
        LandCheckError::NothingReviewed(_) => ("nothing-reviewed", ErrorClass::Refused),
        LandCheckError::NoBranch(_) => ("no-branch", ErrorClass::Refused),
        LandCheckError::UnreadablePhases(_) => ("unreadable-phases", ErrorClass::Refused),
        LandCheckError::NoGates => ("no-gates", ErrorClass::Refused),
    };
    ExtensionError::new(format!("{}.{code}", KIT.ns()), err.to_string(), class)
}

/// [`LandRecordError`] as the operation's failure: a failed check as
/// [`land_check_error`] has it, else a code of its own.
fn land_record_error(err: LandRecordError) -> ExtensionError {
    let (code, class) = match err {
        LandRecordError::Check(err) => return land_check_error(err),
        LandRecordError::UnknownBase(_) => ("unknown-base", ErrorClass::InvalidInput),
        LandRecordError::NotLanded { .. } => ("not-landed", ErrorClass::Refused),
        LandRecordError::NotBefore { .. } => ("wrong-base", ErrorClass::Refused),
        LandRecordError::Blocked { .. } => ("landing-not-approved", ErrorClass::Refused),
    };
    ExtensionError::new(format!("{}.{code}", KIT.ns()), err.to_string(), class)
}

/// `worktree.add`, `worktree.list`, `worktree.current`,
/// `worktree.land-check`, `worktree.land-record`, `worktree.remove`,
/// `worktree.prune`, `worktree.throwaway`, `worktree.throwaway-remove` and
/// `verify.run`: the local operations, each running in the directory the
/// adapter was invoked in, which a throwaway's `source` is relative to.
fn call_local(op: &str, raw: Value, store: &mut HostStore<'_>) -> Result<Value, ExtensionError> {
    let cwd = invoking_dir()?;
    match op {
        "worktree.add" => {
            let AddInput {
                project,
                item,
                base,
            } = KIT.input(raw)?;
            let plan_root = plan_root(store.host_ref())?;
            let info = crate::commands::add(
                &mut PlanItems::new(&mut *store),
                &project,
                &cwd,
                &plan_root,
                &item,
                base.as_deref(),
            )
            .map_err(resolve_error)?;
            if !info.created {
                store
                    .host()
                    .warn(KIT.warning("existing", "(existing worktree — nothing to create)"));
            }
            KIT.output(WorktreeJson {
                created: Some(info.created),
                ..WorktreeJson::of(&info)
            })
        }
        "worktree.list" => {
            let NoInput {} = KIT.input(raw)?;
            let worktrees = crate::commands::list(&cwd).map_err(|e| worktree_error(&e))?;
            KIT.output(
                worktrees
                    .iter()
                    .map(|w| WorktreeJson {
                        dirty: Some(w.dirty),
                        ..WorktreeJson::of(w)
                    })
                    .collect::<Vec<_>>(),
            )
        }
        "worktree.current" => {
            let CurrentInput { project } = KIT.input(raw)?;
            let current = crate::commands::current(&cwd).map_err(|e| worktree_error(&e))?;
            let Some(current) = current else {
                return Ok(Value::Null);
            };
            let target = current
                .item_ref()
                .map(|item| rdm_core::model::ReviewTarget::from(crate::items::to_core(&item)));
            // Best-effort: no project, or an unreadable item, leaves the
            // state out rather than failing the command.
            let state = match (&target, &project) {
                (Some(target), Some(project)) => {
                    crate::items::state(&mut PlanItems::new(&mut *store), project, target)
                }
                _ => None,
            };
            KIT.output(WorktreeJson {
                rdm_managed: Some(current.rdm_managed),
                state,
                ..WorktreeJson::new(&current.item, &current.branch, &current.path, target)
            })
        }
        "worktree.land-check" => {
            let LandCheckInput { project, item } = KIT.input(raw)?;
            let default_branch = source_default_branch(store, &project)?;
            let plan_root = plan_root(store.host_ref())?;
            let report = landing::land_check(
                &mut PlanItems::new(&mut *store),
                &project,
                &cwd,
                &plan_root,
                &default_branch,
                &item,
            )
            .map_err(land_check_error)?;
            KIT.output(report)
        }
        "worktree.land-record" => {
            let LandRecordInput {
                project,
                item,
                base,
            } = KIT.input(raw)?;
            let default_branch = source_default_branch(store, &project)?;
            let plan_root = plan_root(store.host_ref())?;
            let report = landing::landed(
                &mut PlanItems::new(&mut *store),
                &project,
                &cwd,
                &plan_root,
                &default_branch,
                &item,
                &base,
            )
            .map_err(land_record_error)?;
            crate::record::write(store.host(), &project, &report)?;
            KIT.output(report)
        }
        "worktree.remove" => {
            let RemoveInput {
                project,
                target,
                delete_branch,
                force,
            } = KIT.input(raw)?;
            let default_branch = source_default_branch(store, &project);
            let removed = crate::commands::remove(
                &mut PlanItems::new(&mut *store),
                &project,
                &cwd,
                &target,
                default_branch,
                RemoveOptions {
                    force,
                    delete_branch,
                },
            )
            .map_err(remove_error)?;
            let mut output = KIT.output(WorktreeJson {
                branch_deleted: Some(removed.branch_deleted),
                ..WorktreeJson::of(&removed.info)
            })?;
            output["target"] = Value::String(target);
            Ok(output)
        }
        "worktree.prune" => {
            let PruneInput {
                project,
                delete_branch,
                force,
                dry_run,
            } = KIT.input(raw)?;
            let results = crate::commands::prune(
                &mut PlanItems::new(&mut *store),
                &project,
                &cwd,
                PruneOptions {
                    delete_branch,
                    force,
                    dry_run,
                },
            )
            .map_err(|e| worktree_error(&e))?;
            let mut output = prune_json(&results);
            output["dry_run"] = Value::Bool(dry_run);
            Ok(output)
        }
        "worktree.throwaway" => {
            let ThrowawayInput { id, head, source } = KIT.input(raw)?;
            let source = source.map_or_else(|| cwd.clone(), |dir| cwd.join(dir));
            let plan_root = plan_root(store.host_ref())?;
            let made = crate::commands::throwaway(&source, &plan_root, &id, &head)
                .map_err(|e| worktree_error(&e))?;
            KIT.output(ThrowawayJson::from(made))
        }
        "worktree.throwaway-remove" => {
            let ThrowawayRemoveInput { id, source } = KIT.input(raw)?;
            let source = source.map_or_else(|| cwd.clone(), |dir| cwd.join(dir));
            let plan_root = plan_root(store.host_ref())?;
            let removed = crate::commands::throwaway_remove(&source, &plan_root, &id)
                .map_err(|e| worktree_error(&e))?;
            Ok(json!({ "id": id, "removed": removed }))
        }
        "verify.run" => {
            let VerifyRunInput { project, item } = KIT.input(raw)?;
            verify_run(store, &cwd, &project, item.as_deref())
        }
        other => Err(KIT.unknown_operation(other)),
    }
}

/// `verify.run`: resolves `project`'s verification command as
/// `verify.resolve` does and runs it in `item`'s worktree, else in `cwd`.
/// Its `status` is the command's exit status: [`EXIT_UNRESOLVED`] when no
/// command is configured, [`EXIT_ITEM_UNRESOLVED`] when `item` names no
/// worktree (warned, with why), the command's own once it ran, and
/// [`EXIT_UNRUNNABLE`] when it was killed by a signal.
fn verify_run(
    store: &mut HostStore<'_>,
    cwd: &Path,
    project: &str,
    item: Option<&str>,
) -> Result<Value, ExtensionError> {
    let report = |resolved: bool,
                  command: Option<&str>,
                  exit: Option<i32>,
                  tail: Option<&str>,
                  status: i32| {
        json!({
            "resolved": resolved,
            "command": command,
            "exit": exit,
            "tail": tail,
            "status": status,
        })
    };
    let repo = rdm_extkit::status::repo_config(store);
    let global = rdm_extkit::status::global_config();
    let resolved =
        rdm_core::config::resolve_verify(project, &repo, &global, |key| std::env::var(key).ok())
            .map_err(|e| KIT.core(e))?;
    let Some(ResolvedValue {
        value: command,
        source,
    }) = resolved
    else {
        return Ok(report(false, None, None, None, EXIT_UNRESOLVED));
    };
    if command.contains('\n') {
        return Err(KIT.invalid_input(multi_line_refusal(source, project)));
    }
    let dir = match item {
        Some(raw) => {
            let plan_root = plan_root(store.host_ref())?;
            match item_worktree(
                &mut PlanItems::new(&mut *store),
                project,
                cwd,
                &plan_root,
                raw,
            ) {
                Ok(dir) => dir,
                Err(why) => {
                    // `resolved: true`, because the command IS configured —
                    // only its checkout is unknown, so it never ran.
                    store.host().warn(KIT.warning("item-unresolved", why));
                    return Ok(report(
                        true,
                        Some(&command),
                        None,
                        None,
                        EXIT_ITEM_UNRESOLVED,
                    ));
                }
            }
        }
        None => cwd.to_path_buf(),
    };
    let ran = crate::verify::run(&command, &dir).map_err(|err| {
        KIT.internal(
            "verify-unrunnable",
            format!(
                "failed to run the configured verification command in {}: {err}",
                dir.display()
            ),
        )
    })?;
    Ok(report(
        true,
        Some(&command),
        ran.exit,
        Some(&ran.tail),
        ran.exit.unwrap_or(EXIT_UNRUNNABLE),
    ))
}

impl Extension for WorktreesExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest_with(
            env!("CARGO_PKG_VERSION"),
            operations(),
            vec![Subscription {
                event: EventName::PostWrite,
                kinds: vec![rdm_core::vocabulary::REVIEW.to_string()],
                detail: EventDetail::Refs,
            }],
        )?;
        manifest.fields = crate::record::fields();
        Ok(manifest)
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        if event.event == EventName::PostWrite {
            crate::keeping::keep_submitted(event, host)?;
        }
        Ok(Verdict::Accept)
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let built = match request.op {
            "review.source" => crate::display::review_source(request.output),
            "worktree.add" => view::add(request.output),
            "worktree.list" => view::list(request.output),
            "worktree.current" => view::current(request.output),
            "worktree.land-check" => view::land_check(request.output),
            "worktree.land-record" => view::land_record(request.output),
            "worktree.remove" => view::remove(request.output),
            "worktree.prune" => view::prune(request.output),
            "worktree.throwaway" => view::throwaway(request.output),
            "worktree.throwaway-remove" => view::throwaway_remove(request.output),
            "verify.run" => view::verify_run(request.output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "review.source" => {
                let SourceInput {
                    project,
                    on,
                    source,
                    base,
                    expected_head,
                    expected_branch,
                    no_code,
                } = KIT.input(raw)?;
                let (item, started_head) =
                    crate::source::resolve_target(&mut PlanItems::new(&mut store), &project, &on)
                        .map_err(fail)?;
                let default_branch = rdm_extkit::status::default_branch(KIT, &store, &project)?;
                let bridges = HostWorktrees::new(store.host_ref());
                let (_, identity) = crate::source::bind_source(
                    &bridges.review_source_worktrees(),
                    &item,
                    &SourceBinding {
                        path: source,
                        base,
                        expected_head,
                        expected_branch,
                        no_code,
                    },
                    &default_branch,
                    started_head,
                    no_code,
                )
                .map_err(fail)?;
                KIT.output(identity)
            }
            "worktree.status" => {
                let StatusInput {
                    project,
                    item,
                    source,
                    start_commit,
                    started_head,
                    observe,
                } = KIT.input(raw)?;
                let default_branch = rdm_extkit::status::default_branch(KIT, &store, &project)?;
                let bridges = HostWorktrees::new(store.host_ref());
                let status = worktree_status(
                    &bridges.ports(),
                    &StatusRequest {
                        item,
                        source,
                        default_branch,
                        started_head,
                        start_commit,
                        observe,
                    },
                )
                .map_err(fail)?;
                KIT.output(status)
            }
            other => call_local(other, raw, &mut store),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .extension(Box::new(WorktreesExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        // `review.source` is `rdm review source`, with `--on` a required
        // flag and no positional, described through the shared vocabulary;
        // `worktree.status`, which the status writers call, is no command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        let (_, spec) = host.operation("review.source").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
        assert_eq!(shape.path, ["review", "source"]);
        assert_eq!(shape.project.as_deref(), Some("project"));
        assert!(spec.view);
        let (_, spec) = host.operation("worktree.status").unwrap();
        assert!(spec.hints.command.is_none());
        assert!(!spec.view);
        assert!(!spec.hints.local);

        // The local operations are the `rdm worktree` and `rdm verify run`
        // commands: each stages nothing, keeps its warnings on stderr and
        // prints through its view; `verify run` exits with its `status`.
        let local = [
            ("worktree.add", &["worktree", "add"][..], Some("project")),
            ("worktree.list", &["worktree", "list"], None),
            (
                "worktree.current",
                &["worktree", "current"],
                Some("project"),
            ),
            (
                "worktree.land-check",
                &["worktree", "land-check"],
                Some("project"),
            ),
            (
                "worktree.land-record",
                &["worktree", "land-record"],
                Some("project"),
            ),
            ("worktree.remove", &["worktree", "remove"], Some("project")),
            ("worktree.prune", &["worktree", "prune"], Some("project")),
            ("worktree.throwaway", &["worktree", "throwaway"], None),
            (
                "worktree.throwaway-remove",
                &["worktree", "throwaway-remove"],
                None,
            ),
            ("verify.run", &["verify", "run"], Some("project")),
        ];
        for (op, path, project) in local {
            let (extension, spec) = host.operation(op).unwrap();
            assert_eq!(extension, "worktrees", "{op}");
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
            assert_eq!(shape.path, path, "{op}");
            assert_eq!(shape.project.as_deref(), project, "{op}");
            assert!(shape.local && shape.warnings_on_stderr, "{op}");
            assert!(!shape.without_plan_repo, "{op}");
            assert!(spec.view, "{op}");
            assert_eq!(spec.mutates, op == "worktree.land-record", "{op}");
            let expected = (op == "verify.run").then_some("status");
            assert_eq!(shape.exits_with.as_deref(), expected, "{op}");
            let expected = (op == "worktree.land-check").then_some("blocked");
            assert_eq!(shape.fails_when.as_deref(), expected, "{op}");
        }
    }

    #[test]
    fn a_worktree_reads_as_its_path_and_a_list_as_a_table() {
        use rdm_host::view::NoSpell;
        let worktree = json!({ "item": "alpha", "branch": "roadmap/alpha", "path": "/w/alpha" });
        assert_eq!(
            crate::display::view::add(&worktree).unwrap().text(&NoSpell),
            "/w/alpha\n"
        );
        let mut dirty = worktree.clone();
        dirty["dirty"] = json!(true);
        let listed = crate::display::view::list(&json!([dirty])).unwrap();
        assert!(matches!(
            listed.blocks.as_slice(),
            [rdm_host::Block::Table { rows, .. }]
                if rows == &[vec!["alpha", "roadmap/alpha", "yes", "/w/alpha"]]
        ));
        assert_eq!(
            crate::display::view::list(&json!([]))
                .unwrap()
                .text(&NoSpell),
            "No rdm worktrees.\n"
        );
    }

    #[test]
    fn the_current_checkout_reads_as_its_item_or_none() {
        use rdm_host::view::NoSpell;
        let current = |output: Value| {
            crate::display::view::current(&output)
                .unwrap()
                .text(&NoSpell)
        };
        assert_eq!(current(Value::Null), "Not in an rdm worktree.\n");
        assert_eq!(
            current(json!({
                "item": "task/fix", "branch": "task/fix", "path": "/w", "rdm_managed": false
            })),
            "task/fix  task/fix  /w  (inferred from branch)\n"
        );
        assert_eq!(
            current(json!({
                "item": "task/fix", "branch": "task/fix", "path": "/w", "rdm_managed": true
            })),
            "task/fix  task/fix  /w\n"
        );
    }

    #[test]
    fn a_removal_and_a_prune_read_as_what_they_did() {
        use rdm_host::view::NoSpell;
        assert_eq!(
            crate::display::view::remove(&json!({
                "item": "alpha", "branch": "roadmap/alpha", "path": "/w", "target": "alpha"
            }))
            .unwrap()
            .text(&NoSpell),
            "Removed worktree for alpha (branch roadmap/alpha)\n"
        );
        let report = |results: Value, dry_run: bool| {
            json!({
                "results": results, "dry_run": dry_run, "removed": 1, "would_remove": 0,
                "skipped_dirty": 0, "branch_kept": 0, "failed": 1
            })
        };
        assert_eq!(
            crate::display::view::prune(&report(json!([]), false))
                .unwrap()
                .text(&NoSpell),
            "No done worktrees to prune.\n"
        );
        let pruned = crate::display::view::prune(&report(
            json!([
                { "item": "a", "branch": "b", "path": "/a", "action": "removed" },
                { "item": "c", "branch": "d", "path": "/c", "action": "failed", "error": "boom" }
            ]),
            false,
        ))
        .unwrap()
        .text(&NoSpell);
        assert!(pruned.contains("failed: boom  /c\n"), "{pruned}");
        assert!(
            pruned.ends_with("1 removed, 0 branch kept, 0 skipped (dirty), 1 failed.\n"),
            "{pruned}"
        );
    }

    #[test]
    fn a_throwaway_reads_as_its_path_and_its_removal_as_what_it_did() {
        use rdm_host::view::NoSpell;
        let made = json!({
            "id": "review-1", "head": "a".repeat(40), "path": "/w/throwaway-review-1",
            "created": true
        });
        assert_eq!(
            crate::display::view::throwaway(&made)
                .unwrap()
                .text(&NoSpell),
            "/w/throwaway-review-1\n"
        );
        for (removed, text) in [
            (true, "Removed throwaway worktree review-1\n"),
            (false, "No throwaway worktree review-1.\n"),
        ] {
            let output = json!({ "id": "review-1", "removed": removed });
            assert_eq!(
                crate::display::view::throwaway_remove(&output)
                    .unwrap()
                    .text(&NoSpell),
                text
            );
        }
    }

    #[test]
    fn a_verification_reads_as_its_tail_and_its_outcome() {
        use rdm_host::view::NoSpell;
        let verified = |output: Value| {
            crate::display::view::verify_run(&output)
                .unwrap()
                .text(&NoSpell)
        };
        let report = |exit: Value, tail: Value, status: i32| json!({ "resolved": true, "command": "make", "exit": exit, "tail": tail, "status": status });
        assert_eq!(
            verified(json!({
                "resolved": false, "command": null, "exit": null, "tail": null, "status": 2
            })),
            "unresolved\n"
        );
        assert_eq!(
            verified(report(json!(0), json!("ok\n"), 0)),
            "ok\n\nverify: passed (make)\n"
        );
        assert_eq!(
            verified(report(json!(7), json!(""), 7)),
            "verify: FAILED with exit 7 (make)\n"
        );
        assert_eq!(
            verified(report(Value::Null, Value::Null, 3)),
            "verify: FAILED — the command was not run to completion (make)\n"
        );
    }
}
