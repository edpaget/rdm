//! The `rdm worktree` compositions: `rdm-git`'s worktree mechanics over the
//! plan items [`PlanItems`] reads through the host.
//!
//! `rdm-git` knows only git and its own worktree naming (`<roadmap>`,
//! `<roadmap>/<phase>`, `task/<slug>`); every rule about which plan items
//! exist and which are done is [`PlanItems`]'. These functions compose the
//! two for the `rdm worktree` and `rdm verify run` commands. Their errors
//! are `rdm-git`'s [`WorktreeError`], whose messages the commands print,
//! and — for those that resolve an item — [`ResolveError`], which adds an
//! item operation's own failure.

use std::fmt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rdm_git::throwaway::{self, Throwaway};
use rdm_git::worktree::{
    self, CurrentWorktree, ItemRef, PruneOptions, PruneResult, RemoveOptions, Removed, Result,
    WorktreeError, WorktreeInfo,
};
use rdm_host::ExtensionError;

use crate::items::{Calls, PlanItems, WorktreeItemError, from_core, resolve, to_core};

/// Why [`resolve_item`] (and so [`add`]) failed.
#[derive(Debug)]
pub enum ResolveError {
    /// `rdm-git`'s error: the reference does not parse, the item does not
    /// exist (as [`WorktreeError::NotFound`], naming the listing command),
    /// or the worktree could not be added.
    Worktree(WorktreeError),
    /// The item could not be read for a reason other than its absence —
    /// its document does not parse, or no extension offers the item
    /// operation: that operation's error, whose message this one prints.
    Lookup(ExtensionError),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::Worktree(err) => fmt::Display::fmt(err, f),
            ResolveError::Lookup(err) => f.write_str(&err.message),
        }
    }
}

impl std::error::Error for ResolveError {}

impl From<WorktreeError> for ResolveError {
    fn from(err: WorktreeError) -> Self {
        ResolveError::Worktree(err)
    }
}

/// Canonicalizes an item reference against the plan items, validating that
/// it exists before any git mutation. A numeric phase identifier is resolved
/// to its stem.
///
/// # Errors
///
/// [`ResolveError::Worktree`] with [`WorktreeError::NotFound`] if `raw` is
/// not a valid item reference, if the roadmap/phase number cannot be
/// resolved, or if the referenced roadmap, phase or task does not exist in
/// `project`; [`ResolveError::Lookup`] if the item cannot be read for any
/// other reason.
pub fn resolve_item<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    raw: &str,
) -> std::result::Result<ItemRef, ResolveError> {
    let item = ItemRef::parse(raw)?;
    let resolved = resolve(items, project, to_core(&item)).map_err(|e| match e {
        WorktreeItemError::Lookup(err) => ResolveError::Lookup(err),
        refusal => ResolveError::Worktree(WorktreeError::NotFound(refusal.to_string())),
    })?;
    Ok(from_core(resolved)?)
}

/// Best-effort canonicalization of a `remove` target.
///
/// An item reference with a phase identifier in an alias form (a number, or
/// a legacy `phase-<n>-<slug>` stem) is resolved to its stem through the
/// plan items ([`PlanItems::resolve_phase_stem`]); anything that does not
/// parse or resolve as an item (a filesystem path, or an item whose phase
/// no longer exists) is returned verbatim — a legacy stem in its canonical
/// spelling — so it can still match by path or stored canonical string.
pub fn resolve_target<C: Calls>(items: &mut PlanItems<C>, project: &str, raw: &str) -> String {
    let Ok(item) = ItemRef::parse(raw) else {
        return raw.to_string();
    };
    if let ItemRef::Phase { roadmap, stem } = &item {
        match items.resolve_phase_stem(project, roadmap, stem) {
            Ok(resolved) => return format!("{roadmap}/{resolved}"),
            // A number that resolves to no stem has no canonical spelling.
            Err(_) if crate::items::is_phase_number(stem) => return raw.to_string(),
            Err(_) => {}
        }
    }
    item.canonical()
}

/// Resolves the single registered worktree at `repo_root` that serves
/// `item`, using the roadmap-collapse policy every review-source reader
/// shares: [`crate::probe::review_worktree_item`] computes the key (a phase
/// collapses to its roadmap's shared worktree; a task keys `task/<slug>`),
/// then `rdm_git::worktree::registered_worktree` looks it up.
///
/// Returns `Ok(None)` both when `item` names no worktree at all (never true
/// for a [`Phase`](ItemRef::Phase)/[`Task`](ItemRef::Task)/[`Roadmap`](ItemRef::Roadmap),
/// which always yield a key) and when no registered entry matches that key —
/// callers that need to distinguish those report the same "no worktree"
/// outcome for both.
///
/// # Errors
///
/// Returns any error from listing the registered worktrees at `repo_root`.
pub fn registered_worktree_for(repo_root: &Path, item: &ItemRef) -> Result<Option<WorktreeInfo>> {
    let Some(key) = crate::probe::review_worktree_item(&to_core(item)) else {
        return Ok(None);
    };
    worktree::registered_worktree(repo_root, &key)
}

/// `rdm worktree add`: creates (or reuses) a worktree for `raw_item` in the
/// project repo `cwd` is in, which must not be the plan repo at
/// `plan_root`.
///
/// When `base` is not supplied, the new branch defaults to the invoking
/// checkout's current branch (resolved via [`rdm_git::current_branch_at`])
/// rather than always basing off `HEAD` at the main working tree. This falls
/// back to the prior `HEAD` default when the invoking checkout is in
/// detached HEAD, or when its branch is the item's own target branch (the
/// self/idempotent case). An explicit `base` always takes precedence.
///
/// # Errors
///
/// [`resolve_item`]'s, discovering the project repo's, or adding the
/// worktree's.
pub fn add<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    cwd: &Path,
    plan_root: &Path,
    raw_item: &str,
    base: Option<&str>,
) -> std::result::Result<WorktreeInfo, ResolveError> {
    let item = resolve_item(items, project, raw_item)?;
    let repo = worktree::discover_distinct_project_repo(cwd, plan_root)?;
    // Default the base to the invoking checkout's current branch rather than
    // always resolving HEAD at the main working tree. `.ok().flatten()`
    // degrades to the prior `HEAD` default on any error (never a git repo,
    // etc.) or detached HEAD; the first `.filter` drops the self-referential
    // case where the invoking branch is already the item's own target branch;
    // the second drops an unborn branch (symbolic-ref reports a branch name
    // before its first commit, but that name is not a usable base ref).
    let resolved_base: Option<String> = match base {
        Some(explicit) => Some(explicit.to_string()),
        None => rdm_git::current_branch_at(cwd)
            .ok()
            .flatten()
            .filter(|b| b != &item.branch_name())
            .filter(|b| {
                rdm_git::run_git_at(
                    cwd,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{b}"),
                    ],
                )
                .map(|out| out.status.success())
                .unwrap_or(false)
            }),
    };
    Ok(worktree::add(
        &repo,
        &item,
        &item.branch_name(),
        resolved_base.as_deref(),
    )?)
}

/// `rdm worktree list`: the rdm worktrees of the project repo `cwd` is in.
///
/// # Errors
///
/// Discovering the project repo's, or listing its worktrees'.
pub fn list(cwd: &Path) -> Result<Vec<WorktreeInfo>> {
    let repo = worktree::discover_project_repo(cwd)?;
    worktree::list(&repo)
}

/// `rdm worktree current`: the plan item the checkout `cwd` is in
/// corresponds to, if any.
///
/// # Errors
///
/// Reading the checkout's.
pub fn current(cwd: &Path) -> Result<Option<CurrentWorktree>> {
    worktree::current(cwd)
}

/// `rdm worktree remove`: removes the worktree `target` (an item, a number
/// phase resolved through the plan items, or a path) names in the project
/// repo `cwd` is in.
///
/// # Errors
///
/// Discovering the project repo's, or removing the worktree's.
pub fn remove<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    cwd: &Path,
    target: &str,
    opts: RemoveOptions,
) -> Result<Removed> {
    let resolved = resolve_target(items, project, target);
    let repo = worktree::discover_project_repo(cwd)?;
    worktree::remove(&repo, &resolved, opts)
}

/// `rdm worktree prune`: removes every rdm worktree of the project repo
/// `cwd` is in whose plan item is already `done` in `project`, as
/// [`PlanItems::is_done`] decides.
///
/// # Errors
///
/// Discovering the project repo's, or `rdm_git::worktree::prune`'s single
/// listing pass; a single worktree's removal failure is reported in its
/// [`PruneResult`] instead.
pub fn prune<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    cwd: &Path,
    opts: PruneOptions,
) -> Result<Vec<PruneResult>> {
    let repo = worktree::discover_project_repo(cwd)?;
    worktree::prune(&repo, |item| items.is_done(project, &to_core(item)), opts)
}

/// `rdm worktree throwaway`: creates the disposable worktree `id` at the
/// commit `head`, or resets it, in the project repo `source` is in, which
/// must not be the plan repo at `plan_root`.
///
/// # Errors
///
/// Discovering the project repo's, or [`throwaway::prepare`]'s.
pub fn throwaway(source: &Path, plan_root: &Path, id: &str, head: &str) -> Result<Throwaway> {
    let repo = worktree::discover_distinct_project_repo(source, plan_root)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    throwaway::prepare(&repo, id, head, now)
}

/// `rdm worktree throwaway-remove`: deletes the disposable worktree `id` of
/// the project repo `source` is in, which must not be the plan repo at
/// `plan_root`, and returns whether there was one.
///
/// # Errors
///
/// Discovering the project repo's, or [`throwaway::remove`]'s.
pub fn throwaway_remove(source: &Path, plan_root: &Path, id: &str) -> Result<bool> {
    let repo = worktree::discover_distinct_project_repo(source, plan_root)?;
    throwaway::remove(&repo, id)
}
