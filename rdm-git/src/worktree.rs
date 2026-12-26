//! Git worktree lifecycle management for the **project repo**.
//!
//! These helpers operate on the git repository rdm is invoked in (the project
//! or "code" repo), keeping worktrees and branches keyed to plan items. They
//! are deliberately separate from the plan-repo `GitStore` (in `rdm-store-git`):
//! every function shells out to `git` "at" a path, mirroring the repo-agnostic
//! inspection helpers in [`crate`] ([`discover_git_dir`](crate::discover_git_dir),
//! [`current_branch_at`](crate::current_branch_at), …).
//!
//! An rdm-managed worktree is identified by a marker file `rdm-item` written
//! into the worktree's private admin directory (`$GIT_DIR/worktrees/<name>/`).
//! Because that directory is removed by git whenever the worktree is pruned or
//! removed — by any means — there is no stale registry to maintain: [`list`]
//! and [`remove`] simply enumerate `git worktree list --porcelain` and keep the
//! entries that still carry a marker.

use std::path::{Path, PathBuf};
use std::process::Output;

/// Errors that can occur during worktree operations.
///
/// Variants are matchable so the CLI can map each to an actionable message.
#[derive(Debug, Clone)]
pub enum WorktreeError {
    /// The path is not inside a git repository.
    NotAGitRepo(PathBuf),
    /// The discovered project repo is actually the plan repo — the two must be
    /// distinct directories.
    IsPlanRepo(PathBuf),
    /// The `git` executable could not be found.
    GitMissing,
    /// The working directory to run git in does not exist or is not a directory.
    ///
    /// Distinguished from [`GitMissing`](WorktreeError::GitMissing) so an invalid
    /// or stale working directory is reported actionably instead of being
    /// misclassified as a missing git installation.
    NoSuchDirectory(PathBuf),
    /// The worktree at this path has uncommitted changes.
    Dirty(PathBuf),
    /// The branch has commits not merged into HEAD and was not force-deleted.
    UnmergedBranch(String),
    /// The target path is a worktree but was not created by rdm (no marker).
    NotRdmWorktree(PathBuf),
    /// No rdm worktree matches the given item or path.
    NotFound(String),
    /// The id does not name a throwaway worktree
    /// ([`throwaway`](crate::throwaway)): it is not `[a-z0-9][a-z0-9-]{0,63}`.
    InvalidThrowawayId(String),
    /// The revision a throwaway worktree was asked for is not the full id of a
    /// commit in the repository.
    InvalidThrowawayHead(String),
    /// A throwaway worktree with this id exists, at another commit.
    ThrowawayHeadMismatch {
        /// The worktree's id.
        id: String,
        /// The commit it was created at.
        recorded: String,
        /// The commit it was asked for now.
        requested: String,
    },
    /// Something other than the throwaway worktree is at the path it would use.
    ThrowawayPathOccupied(PathBuf),
    /// A git command failed; carries the trimmed stderr.
    Git(String),
}

impl std::fmt::Display for WorktreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorktreeError::NotAGitRepo(p) => {
                write!(f, "not inside a git repository: {}", p.display())
            }
            WorktreeError::IsPlanRepo(p) => write!(
                f,
                "current repository is the plan repo ({}) — run `rdm worktree` from your project (code) repository instead",
                p.display()
            ),
            WorktreeError::GitMissing => {
                write!(f, "git is not installed — install git to use worktrees")
            }
            WorktreeError::NoSuchDirectory(p) => write!(
                f,
                "directory does not exist: {} — run rdm from inside your project checkout",
                p.display()
            ),
            WorktreeError::Dirty(p) => write!(
                f,
                "worktree has uncommitted changes: {} — commit/stash them or pass --force",
                p.display()
            ),
            WorktreeError::UnmergedBranch(b) => write!(
                f,
                "branch '{b}' has commits not merged into HEAD — pass --force to delete anyway"
            ),
            WorktreeError::NotRdmWorktree(p) => {
                write!(f, "{} is not an rdm-managed worktree", p.display())
            }
            WorktreeError::NotFound(item) => write!(f, "no rdm worktree found for '{item}'"),
            WorktreeError::InvalidThrowawayId(id) => write!(
                f,
                "'{id}' is not a throwaway worktree id — use 1 to 64 lowercase letters, digits and '-', starting with a letter or digit"
            ),
            WorktreeError::InvalidThrowawayHead(head) => write!(
                f,
                "'{head}' is not the full id of a commit in this repository — pass the commit `git rev-parse` prints"
            ),
            WorktreeError::ThrowawayHeadMismatch {
                id,
                recorded,
                requested,
            } => write!(
                f,
                "throwaway worktree '{id}' is at {recorded}, not {requested} — use another id, or remove it first with `rdm worktree throwaway-remove {id}`"
            ),
            WorktreeError::ThrowawayPathOccupied(p) => write!(
                f,
                "{} is not a throwaway worktree rdm created, and was left alone — use another id",
                p.display()
            ),
            WorktreeError::Git(msg) => write!(f, "git error: {msg}"),
        }
    }
}

impl std::error::Error for WorktreeError {}

/// A convenience `Result` alias for worktree operations.
pub type Result<T> = std::result::Result<T, WorktreeError>;

/// A plan-item reference, in the item-reference grammar
/// (`ReviewTarget::item_ref`).
///
/// - `<roadmap>/<phase-stem-or-number>` → [`ItemRef::Phase`]
/// - `task/<slug>` → [`ItemRef::Task`] (`task` is a reserved roadmap prefix)
/// - `<roadmap>` (no `/`) → [`ItemRef::Roadmap`] — the whole roadmap, one
///   worktree shared by all its phases
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemRef {
    /// A roadmap phase.
    Phase {
        /// The roadmap slug.
        roadmap: String,
        /// The phase stem (or number, pre-canonicalization).
        stem: String,
    },
    /// A standalone task.
    Task {
        /// The task slug.
        slug: String,
    },
    /// A whole roadmap — keys the single worktree all of its phases share.
    Roadmap {
        /// The roadmap slug.
        roadmap: String,
    },
}

impl ItemRef {
    /// Parses an item reference of the form `<roadmap>/<phase>`, `task/<slug>`,
    /// or a bare `<roadmap>` (no `/`, keying the whole roadmap).
    ///
    /// # Errors
    ///
    /// Returns [`WorktreeError::NotFound`] if the input is empty or, when a `/`
    /// is present, either side is empty.
    pub fn parse(s: &str) -> Result<ItemRef> {
        let s = s.trim();
        let Some((left, right)) = s.split_once('/') else {
            // No separator → the whole roadmap. Existence is validated later by
            // `resolve_item`.
            if s.is_empty() {
                return Err(WorktreeError::NotFound(
                    "empty item — use <roadmap>, <roadmap>/<phase>, or task/<slug>".to_string(),
                ));
            }
            return Ok(ItemRef::Roadmap {
                roadmap: s.to_string(),
            });
        };
        let left = left.trim();
        let right = right.trim();
        if left.is_empty() || right.is_empty() {
            return Err(WorktreeError::NotFound(format!(
                "'{s}' is not a valid item — use <roadmap>, <roadmap>/<phase>, or task/<slug>"
            )));
        }
        if left.eq_ignore_ascii_case("task") {
            Ok(ItemRef::Task {
                slug: right.to_string(),
            })
        } else {
            Ok(ItemRef::Phase {
                roadmap: left.to_string(),
                stem: right.to_string(),
            })
        }
    }

    /// Returns the canonical item string (`<roadmap>/<stem>`, `task/<slug>`, or
    /// a bare `<roadmap>`).
    ///
    /// The strings are the same ones rdm-core's `ItemRef::item_ref` renders
    /// for a roadmap, phase or task, so a worktree marker and a plan item
    /// agree on what an item is called.
    pub fn canonical(&self) -> String {
        match self {
            ItemRef::Phase { roadmap, stem } => format!("{roadmap}/{stem}"),
            ItemRef::Task { slug } => format!("task/{slug}"),
            ItemRef::Roadmap { roadmap } => roadmap.clone(),
        }
    }

    /// Returns the git branch name for this item.
    ///
    /// Phases map to `phase/<roadmap>/<stem>`; tasks to `task/<slug>`; whole
    /// roadmaps to `roadmap/<slug>`.
    pub fn branch_name(&self) -> String {
        match self {
            ItemRef::Phase { roadmap, stem } => format!("phase/{roadmap}/{stem}"),
            ItemRef::Task { slug } => format!("task/{slug}"),
            ItemRef::Roadmap { roadmap } => format!("roadmap/{roadmap}"),
        }
    }

    /// Returns the worktree directory name (the branch with `/` → `-`).
    pub fn dir_name(&self) -> String {
        self.branch_name().replace('/', "-")
    }

    /// Inverts [`branch_name`](ItemRef::branch_name): parses a git branch name
    /// back into the item it keys, or `None` when the branch does not follow the
    /// `phase/<roadmap>/<stem>`, `task/<slug>`, or `roadmap/<slug>` convention.
    ///
    /// This is the signal that lets [`current`] recognize a hand-made worktree —
    /// or the main checkout sitting on an item branch — without a marker.
    pub fn from_branch(branch: &str) -> Option<ItemRef> {
        let branch = branch.trim();
        if let Some(rest) = branch.strip_prefix("phase/") {
            let (roadmap, stem) = rest.split_once('/')?;
            if roadmap.is_empty() || stem.is_empty() {
                return None;
            }
            Some(ItemRef::Phase {
                roadmap: roadmap.to_string(),
                stem: stem.to_string(),
            })
        } else if let Some(slug) = branch.strip_prefix("task/") {
            let slug = slug.trim();
            if slug.is_empty() {
                return None;
            }
            Some(ItemRef::Task {
                slug: slug.to_string(),
            })
        } else if let Some(roadmap) = branch.strip_prefix("roadmap/") {
            let roadmap = roadmap.trim();
            if roadmap.is_empty() {
                return None;
            }
            Some(ItemRef::Roadmap {
                roadmap: roadmap.to_string(),
            })
        } else {
            None
        }
    }
}

/// Information about an rdm-managed worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    /// The canonical item reference (`<roadmap>/<stem>`, `task/<slug>`, or a
    /// bare `<roadmap>`).
    pub item: String,
    /// The git branch checked out in the worktree.
    pub branch: String,
    /// The absolute path to the worktree.
    pub path: PathBuf,
    /// Whether [`add`] created the worktree (`false` for an idempotent hit).
    /// Not meaningful for entries returned by [`list`].
    pub created: bool,
    /// Whether the worktree has uncommitted changes. Populated by [`list`];
    /// always `false` from [`add`].
    pub dirty: bool,
}

impl WorktreeInfo {
    /// Parses the stored [`item`](WorktreeInfo::item) string, or `None` when
    /// it is not a valid item reference (a corrupt marker).
    #[must_use]
    pub fn item_ref(&self) -> Option<ItemRef> {
        ItemRef::parse(&self.item).ok()
    }
}

/// The outcome of [`remove`]: the worktree that was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    /// The removed worktree, as [`list`] reported it before removal.
    pub info: WorktreeInfo,
    /// Whether the worktree's branch was deleted
    /// ([`RemoveOptions::delete_branch`]).
    pub branch_deleted: bool,
}

/// The plan-item context of the current checkout, as reported by [`current`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentWorktree {
    /// Canonical item reference (`<roadmap>/<stem>`, `task/<slug>`, or a bare
    /// `<roadmap>`).
    pub item: String,
    /// The branch checked out in the current working tree.
    pub branch: String,
    /// Absolute path to the current working tree's top level.
    pub path: PathBuf,
    /// `true` when an `rdm-item` marker is present (an rdm-created worktree);
    /// `false` when the item was inferred from the branch name alone — a
    /// hand-made worktree, or the main checkout sitting on an item branch. In
    /// both cases the item *is* recognized; the flag only distinguishes how.
    pub rdm_managed: bool,
}

impl CurrentWorktree {
    /// Parses the stored [`item`](CurrentWorktree::item) string, or `None`
    /// when it is not a valid item reference (a corrupt marker).
    #[must_use]
    pub fn item_ref(&self) -> Option<ItemRef> {
        ItemRef::parse(&self.item).ok()
    }
}

/// Options for [`remove`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveOptions {
    /// Remove even if the worktree is dirty (and force-delete the branch).
    pub force: bool,
    /// Also delete the worktree's branch after removal.
    pub delete_branch: bool,
}

/// Options for [`prune`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PruneOptions {
    /// Also delete each pruned worktree's branch.
    pub delete_branch: bool,
    /// Remove (and force-delete the branch of) even a dirty worktree.
    pub force: bool,
    /// Report what would be removed without removing anything.
    pub dry_run: bool,
}

/// What [`prune`] did (or would do) for a single candidate worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PruneAction {
    /// The worktree was removed.
    Removed,
    /// `dry_run` was set; the worktree is a candidate but was left in place.
    WouldRemove,
    /// The worktree was dirty and `force` was not set, so it was skipped.
    SkippedDirty,
    /// The worktree was removed, but its branch was retained because it is not
    /// merged into HEAD (branch deletion was requested without `force`). The
    /// worktree removal itself succeeded — this is a partial success, not a
    /// failure. Carries a human-readable `reason` naming the retained branch.
    RemovedBranchKept {
        /// Why the branch was kept (e.g. `branch '<name>' not merged into HEAD`).
        reason: String,
    },
    /// Removal was attempted but failed; carries the error message.
    Failed(String),
}

/// The outcome of [`prune`] for one done-item worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PruneResult {
    /// The canonical item reference the worktree keys to.
    pub item: String,
    /// The git branch the worktree had checked out.
    pub branch: String,
    /// The path of the worktree.
    pub path: PathBuf,
    /// What happened to it.
    pub action: PruneAction,
}

/// Removes every rdm worktree whose plan item is already `done`, in one pass.
///
/// Enumerates [`list`], keeps only worktrees whose `item` parses as an
/// [`ItemRef`] that `is_done` accepts (a worktree whose marker does not parse
/// is never a candidate), and for each such
/// candidate: skips it as [`PruneAction::SkippedDirty`] if it is dirty and
/// `opts.force` is unset; records [`PruneAction::WouldRemove`] without touching
/// it when `opts.dry_run` is set; otherwise removes it (via the internal
/// `remove_info`, reusing this single [`list`] pass rather than re-scanning)
/// honoring `opts.delete_branch` / `opts.force`, and maps the outcome:
/// [`PruneAction::Removed`] on full success; [`PruneAction::RemovedBranchKept`]
/// when the worktree was removed but its unmerged branch was retained
/// ([`WorktreeError::UnmergedBranch`], force off); [`PruneAction::SkippedDirty`]
/// if it went dirty between the scan and removal; [`PruneAction::Failed`] on any
/// other error. Non-done worktrees are not candidates and are omitted from the
/// returned vector entirely.
///
/// A single worktree's removal failure is captured in its [`PruneResult`]
/// rather than aborting the whole batch.
///
/// # Errors
///
/// Returns [`WorktreeError::Git`] if `git worktree list` fails, or
/// [`WorktreeError::GitMissing`] if `git` is not installed. Propagates
/// [`WorktreeError::NoSuchDirectory`] from the [`list`] pass if `repo_root` does
/// not exist (or is not a directory).
pub fn prune(
    repo_root: &Path,
    mut is_done: impl FnMut(&ItemRef) -> bool,
    opts: PruneOptions,
) -> Result<Vec<PruneResult>> {
    let worktrees = list(repo_root)?;
    let mut results = Vec::new();
    for wt in worktrees {
        if !wt.item_ref().is_some_and(|item| is_done(&item)) {
            continue;
        }
        let action = if wt.dirty && !opts.force {
            PruneAction::SkippedDirty
        } else if opts.dry_run {
            PruneAction::WouldRemove
        } else {
            match remove_info(
                repo_root,
                &wt,
                RemoveOptions {
                    force: opts.force,
                    delete_branch: opts.delete_branch,
                },
            ) {
                Ok(_) => PruneAction::Removed,
                // The worktree WAS removed; only the unmerged-branch cleanup was
                // declined. Report the partial success distinctly so counts stay
                // accurate and the orphaned branch is visible.
                Err(WorktreeError::UnmergedBranch(b)) => PruneAction::RemovedBranchKept {
                    reason: format!("branch '{b}' not merged into HEAD — pass --force to delete"),
                },
                // The worktree went dirty between the scan and removal: treat it
                // like the scan-time dirty skip, not an opaque failure.
                Err(WorktreeError::Dirty(_)) => PruneAction::SkippedDirty,
                // NOTE: a branch-delete failure for any OTHER reason (e.g. a raw
                // Git error) still maps to Failed even though the worktree was
                // removed — a narrower latent misreport class intentionally left
                // out of this phase's scope.
                Err(e) => PruneAction::Failed(e.to_string()),
            }
        };
        results.push(PruneResult {
            item: wt.item,
            branch: wt.branch,
            path: wt.path,
            action,
        });
    }
    Ok(results)
}

/// Where a directory is, as [`discover`] finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredRepo {
    /// The repository's **main** working tree, or its git directory when it is
    /// bare.
    pub root: PathBuf,
    /// The top level of the working tree the directory is in: `root`, or a
    /// linked worktree's own. `None` inside a bare repository.
    pub toplevel: Option<PathBuf>,
}

/// Discovers the project repo's **main** working tree from `cwd`:
/// [`discover`]'s [`root`](DiscoveredRepo::root).
///
/// # Errors
///
/// As [`discover`].
pub fn discover_project_repo(cwd: &Path) -> Result<PathBuf> {
    discover(cwd).map(|repo| repo.root)
}

/// Discovers the repository `cwd` is in: its **main** working tree, and the
/// working tree `cwd` itself is in.
///
/// Runs `git rev-parse --show-toplevel` to confirm `cwd` is inside a working
/// tree, then resolves the primary working tree via `main_worktree`.
/// Anchoring on the main working tree means `rdm worktree` invoked from inside a
/// *linked* worktree still places new worktrees as siblings of the primary
/// checkout rather than nesting them under the current worktree.
///
/// When the canonical repo is **bare** (no working tree of its own),
/// `--show-toplevel` fails; this falls back to `--is-bare-repository` +
/// `--absolute-git-dir` and anchors on the bare git dir, so worktree operations
/// work both from a linked worktree of a bare repo and from inside the bare dir
/// itself.
///
/// # Errors
///
/// Returns [`WorktreeError::NotAGitRepo`] if `cwd` is not inside a git
/// repository (and is not a bare repository), [`WorktreeError::GitMissing`] if
/// `git` is not installed, [`WorktreeError::NoSuchDirectory`] if `cwd` does not
/// exist, or [`WorktreeError::Git`] if the `git` process cannot be spawned.
pub fn discover(cwd: &Path) -> Result<DiscoveredRepo> {
    let output = run_git_at(cwd, &["rev-parse", "--show-toplevel"])?;
    if output.status.success() {
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !path.is_empty() {
            // From a linked worktree, `--show-toplevel` is that worktree's own
            // root; anchor on the main working tree instead, falling back to the
            // toplevel. For a bare-canonical repo the first `git worktree list`
            // entry is the bare dir itself — exactly the dir we run git in.
            let toplevel = PathBuf::from(path);
            return Ok(DiscoveredRepo {
                root: main_worktree(cwd).unwrap_or_else(|| toplevel.clone()),
                toplevel: Some(toplevel),
            });
        }
    }
    // `--show-toplevel` fails inside a *bare* repository (no working tree).
    // Detect that case and anchor on the bare git dir so worktree ops still work
    // when the canonical repo is bare.
    let is_bare = run_git_at(cwd, &["rev-parse", "--is-bare-repository"])?;
    if is_bare.status.success() && String::from_utf8_lossy(&is_bare.stdout).trim() == "true" {
        let git_dir = run_git_at(cwd, &["rev-parse", "--absolute-git-dir"])?;
        if git_dir.status.success() {
            let dir = String::from_utf8_lossy(&git_dir.stdout).trim().to_string();
            if !dir.is_empty() {
                return Ok(DiscoveredRepo {
                    root: PathBuf::from(dir),
                    toplevel: None,
                });
            }
        }
    }
    Err(WorktreeError::NotAGitRepo(cwd.to_path_buf()))
}

/// Returns the path of the repository's main (primary) working tree, as listed
/// first by `git worktree list --porcelain`.
///
/// Returns `None` on any failure so callers can fall back to the current
/// top-level directory.
fn main_worktree(cwd: &Path) -> Option<PathBuf> {
    let output = run_git_at(cwd, &["worktree", "list", "--porcelain"]).ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Git always lists the primary working tree first.
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(|rest| PathBuf::from(rest.trim()))
}

/// Computes the sibling worktree path for `item` relative to `repo_root`.
///
/// `<parent-of-repo>/<repo-dir-name>__worktrees/<branch-with-slashes-as-dashes>`.
fn worktree_path(repo_root: &Path, item: &ItemRef) -> PathBuf {
    worktrees_dir(repo_root).join(item.dir_name())
}

/// The directory beside `repo_root` that holds its worktrees,
/// `<parent-of-repo>/<repo-dir-name>__worktrees`.
///
/// A bare canonical repo's directory usually carries a `.git`/`.bare` suffix (or
/// is literally `.bare`); the suffix is stripped so siblings are named after the
/// project, not the git dir. If stripping empties the name (the `<repo>/.bare`
/// layout), the anchor falls back to the parent directory's name.
///
/// The `unwrap_or` fallbacks guard the degenerate case of a repo at the
/// filesystem root (no parent / no file name); they never trigger for a real
/// project checkout.
pub(crate) fn worktrees_dir(repo_root: &Path) -> PathBuf {
    let raw_name = repo_root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());
    let stem = raw_name
        .strip_suffix(".git")
        .or_else(|| raw_name.strip_suffix(".bare"))
        .unwrap_or(raw_name.as_str());
    let repo_name = if stem.is_empty() {
        repo_root
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "repo".to_string())
    } else {
        stem.to_string()
    };
    let parent = repo_root.parent().unwrap_or(repo_root);
    parent.join(format!("{repo_name}__worktrees"))
}

/// Adds (or reuses) a worktree for `item` on `branch`, based on `base`.
///
/// Idempotent: if a marker-matched worktree for `item` already exists, returns
/// it with `created: false` instead of erroring. If `branch` already exists
/// without a worktree, it is reused; otherwise it is created from `base`
/// (defaulting to current `HEAD`).
///
/// # Errors
///
/// Returns [`WorktreeError::Git`] if any git command fails or the marker
/// cannot be written, [`WorktreeError::GitMissing`] if `git` is not installed,
/// or [`WorktreeError::NoSuchDirectory`] if `repo_root` does not exist (or is
/// not a directory). Also propagates errors from the [`list`] call used for the
/// idempotency check.
pub fn add(
    repo_root: &Path,
    item: &ItemRef,
    branch: &str,
    base: Option<&str>,
) -> Result<WorktreeInfo> {
    // Idempotency: an existing rdm worktree for this item short-circuits.
    let canonical = item.canonical();
    for existing in list(repo_root)? {
        if existing.item == canonical {
            return Ok(WorktreeInfo {
                created: false,
                ..existing
            });
        }
    }

    let path = worktree_path(repo_root, item);
    let path_str = path.to_string_lossy().to_string();

    let branch_exists = run_git_at(
        repo_root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .map(|o| o.status.success())
    .unwrap_or(false);

    let output = if branch_exists {
        // Reuse the existing branch (e.g. after a manual `git worktree remove`).
        run_git_at(repo_root, &["worktree", "add", &path_str, branch])?
    } else {
        let base = base.unwrap_or("HEAD");
        run_git_at(
            repo_root,
            &["worktree", "add", "-b", branch, &path_str, base],
        )?
    };
    if !output.status.success() {
        return Err(WorktreeError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    write_marker(&path, &canonical, branch)?;

    Ok(WorktreeInfo {
        item: canonical,
        branch: branch.to_string(),
        path,
        created: true,
        dirty: false,
    })
}

/// A commit with what tells it from others once a rebase has given it a new
/// id. See [`patch_commits`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PatchCommit {
    /// The full id.
    pub sha: String,
    /// The author, as `name <email>`.
    pub author: String,
    /// The author date, which a rebase and an amend keep.
    pub author_date: String,
    /// The subject.
    pub subject: String,
    /// The id of what it changes, from `git patch-id`. `None` for a commit
    /// that changes nothing, and for a merge, which has no single patch.
    pub patch: Option<String>,
    /// Whether it has more than one parent.
    pub merge: bool,
}

/// The commits reachable from `include` and from none of `exclude`, oldest
/// first in topological order, each with the id of its patch.
///
/// The patch is taken without context lines, so a change beside it does not
/// alter its id, and with no regard to the user's diff settings. Two things
/// leave the id as it is: the place of the change in its file, and white
/// space, which `git patch-id --stable` passes over.
///
/// # Errors
///
/// [`WorktreeError::Git`] if a revision names no commit or git fails,
/// [`WorktreeError::GitMissing`] if `git` is not installed, or
/// [`WorktreeError::NoSuchDirectory`] if `repo_root` does not exist.
pub fn patch_commits(
    repo_root: &Path,
    include: &str,
    exclude: &[&str],
) -> Result<Vec<PatchCommit>> {
    let mut revisions = vec!["--end-of-options".to_string(), include.to_string()];
    revisions.extend(exclude.iter().map(|rev| format!("^{rev}")));
    revisions.push("--".to_string());
    let log = |options: &[&str]| -> Result<Vec<u8>> {
        let mut args = vec![
            "-c",
            "log.showRoot=true",
            "log",
            "--topo-order",
            "--reverse",
            "--no-show-signature",
            "--no-color",
            "--encoding=UTF-8",
        ];
        args.extend(options);
        args.extend(revisions.iter().map(String::as_str));
        let output = run_git_at(repo_root, &args)?;
        if !output.status.success() {
            return Err(WorktreeError::Git(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        Ok(output.stdout)
    };
    let listed = log(&[
        "--no-patch",
        "--format=tformat:%H%x00%P%x00%an <%ae>%x00%aI%x00%s",
    ])?;
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let patches = log(&[
        "--no-merges",
        "--format=tformat:commit %H",
        "--patch",
        "--unified=0",
        "--inter-hunk-context=0",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-relative",
        "--full-index",
        "--binary",
        "--submodule=short",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ])?;
    let output = crate::run_git_at_with_input(repo_root, &["patch-id", "--stable"], &patches)
        .map_err(|err| WorktreeError::Git(err.to_string()))?;
    if !output.status.success() {
        return Err(WorktreeError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let ids = String::from_utf8_lossy(&output.stdout);
    let ids: std::collections::HashMap<&str, &str> = ids
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(patch, sha)| (sha, patch))
        .collect();
    String::from_utf8_lossy(&listed)
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.splitn(5, '\0').collect();
            let [sha, parents, author, author_date, subject] = fields[..] else {
                return Err(WorktreeError::Git(format!(
                    "`git log` printed an entry rdm cannot read: {line}"
                )));
            };
            Ok(PatchCommit {
                sha: sha.to_string(),
                author: author.to_string(),
                author_date: author_date.to_string(),
                subject: subject.to_string(),
                patch: ids.get(sha).map(ToString::to_string),
                merge: parents.contains(' '),
            })
        })
        .collect()
}

/// Lists all rdm-managed worktrees of the project repo at `repo_root`.
///
/// Only worktrees carrying an `rdm-item` marker are returned. The `dirty` flag
/// reflects whether each worktree has uncommitted changes.
///
/// # Errors
///
/// Returns [`WorktreeError::Git`] if `git worktree list` fails,
/// [`WorktreeError::GitMissing`] if `git` is not installed, or
/// [`WorktreeError::NoSuchDirectory`] if `repo_root` does not exist (or is not a
/// directory).
pub fn list(repo_root: &Path) -> Result<Vec<WorktreeInfo>> {
    let output = run_git_at(repo_root, &["worktree", "list", "--porcelain"])?;
    if !output.status.success() {
        return Err(WorktreeError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);

    let mut infos = Vec::new();
    for block in stdout.split("\n\n") {
        let mut wt_path: Option<PathBuf> = None;
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("worktree ") {
                wt_path = Some(PathBuf::from(rest.trim()));
            }
        }
        let Some(wt_path) = wt_path else { continue };
        let Some((item, branch)) = read_marker(&wt_path) else {
            continue;
        };
        let dirty = is_dirty(&wt_path);
        infos.push(WorktreeInfo {
            item,
            branch,
            path: wt_path,
            created: false,
            dirty,
        });
    }
    Ok(infos)
}

/// Reports the plan item the checkout containing `cwd` corresponds to, if any.
///
/// Detection prefers the `rdm-item` marker written by [`add`]; failing that, it
/// inverts the checked-out branch name via [`ItemRef::from_branch`]
/// (`phase/<roadmap>/<stem>`, `task/<slug>`, or `roadmap/<slug>`) so a hand-made
/// worktree — or the main checkout sitting on an item branch — is still
/// recognized. Returns
/// `Ok(None)` when the checkout carries no marker and is not on an item branch
/// (e.g. the main checkout on `main`).
///
/// Read-only: never mutates the repository. This is the detection primitive the
/// `rdm-do` skill uses to decide whether to reuse the current worktree or create
/// a new one.
///
/// # Errors
///
/// Returns [`WorktreeError::NotAGitRepo`] if `cwd` is not inside a git working
/// tree, [`WorktreeError::GitMissing`] if `git` is not installed,
/// [`WorktreeError::NoSuchDirectory`] if `cwd` does not exist (or is not a
/// directory), or [`WorktreeError::Git`] if a git command fails.
pub fn current(cwd: &Path) -> Result<Option<CurrentWorktree>> {
    // NOTE: unlike `discover_project_repo`, `current` is intentionally NOT
    // bare-repo aware — it reports the checkout `cwd` sits in, so from inside a
    // bare dir (no working tree) it returns `NotAGitRepo`. That case is out of
    // this phase's AC scope (add/list/remove only); from a linked worktree it
    // works. Tracked as a follow-up task.
    let output = run_git_at(cwd, &["rev-parse", "--show-toplevel"])?;
    if !output.status.success() {
        return Err(WorktreeError::NotAGitRepo(cwd.to_path_buf()));
    }
    let toplevel = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if toplevel.is_empty() {
        return Err(WorktreeError::NotAGitRepo(cwd.to_path_buf()));
    }
    current_in(&PathBuf::from(toplevel))
}

/// [`current`] for the working tree whose top level is `toplevel`, for a
/// caller that has already found it ([`DiscoveredRepo::toplevel`]).
///
/// # Errors
///
/// Returns [`WorktreeError::Git`] if the checked-out branch cannot be read.
pub fn current_in(toplevel: &Path) -> Result<Option<CurrentWorktree>> {
    let branch =
        crate::current_branch_at(toplevel).map_err(|e| WorktreeError::Git(e.to_string()))?;

    // Prefer the rdm marker (an rdm-created worktree).
    if let Some((item, marker_branch)) = read_marker(toplevel) {
        return Ok(Some(CurrentWorktree {
            item,
            branch: branch.unwrap_or(marker_branch),
            path: toplevel.to_path_buf(),
            rdm_managed: true,
        }));
    }

    // Fall back to inverting the branch-name convention.
    if let Some(branch) = branch
        && let Some(item) = ItemRef::from_branch(&branch)
    {
        return Ok(Some(CurrentWorktree {
            item: item.canonical(),
            branch,
            path: toplevel.to_path_buf(),
            rdm_managed: false,
        }));
    }

    Ok(None)
}

/// Removes the rdm worktree identified by `target` (a canonical item ref or a
/// path), returning the removed worktree.
///
/// Refuses a dirty worktree unless `opts.force`. When `opts.delete_branch` is
/// set, deletes the branch afterward (`git branch -d`, escalating to `-D` when
/// `opts.force`).
///
/// # Errors
///
/// Returns [`WorktreeError::NotFound`] if no rdm worktree matches `target`,
/// [`WorktreeError::NotRdmWorktree`] if `target` resolves to a worktree without
/// a marker, [`WorktreeError::Dirty`] if the worktree is dirty and `force` is
/// not set, [`WorktreeError::UnmergedBranch`] if the branch is unmerged and
/// `force` is not set, [`WorktreeError::Git`] on a git failure, or
/// [`WorktreeError::NoSuchDirectory`] if `repo_root` does not exist (or is not a
/// directory).
pub fn remove(repo_root: &Path, target: &str, opts: RemoveOptions) -> Result<Removed> {
    let worktrees = list(repo_root)?;
    let target_path = Path::new(target);
    // Canonicalize the target once so a user-supplied path matches git's
    // reported worktree path even when they differ only by symlinks (e.g. the
    // path printed by `add` vs. the `/private`-resolved path on macOS).
    let target_canon = target_path.canonicalize().ok();
    let info = worktrees.iter().find(|w| {
        w.item == target
            || w.path == target_path
            || w.path.ends_with(target)
            || target_canon
                .as_deref()
                .zip(w.path.canonicalize().ok())
                .is_some_and(|(tc, wc)| tc == wc)
    });

    let info = match info {
        Some(i) => i,
        None => {
            // Distinguish "a worktree at this path but not ours" from "unknown".
            if target_path.exists() && target_path.join(".git").exists() {
                return Err(WorktreeError::NotRdmWorktree(target_path.to_path_buf()));
            }
            return Err(WorktreeError::NotFound(target.to_string()));
        }
    };

    remove_info(repo_root, info, opts)
}

/// Removes an already-resolved worktree, given its [`WorktreeInfo`].
///
/// This is the removal primitive shared by [`remove`] (which resolves a target
/// string to a `WorktreeInfo` first) and [`prune`] (which passes each candidate
/// straight from its single [`list`] pass, avoiding an O(n²) re-scan). It
/// re-checks dirtiness against `info.path` at removal time rather than trusting
/// the possibly-stale `info.dirty` from an earlier scan, narrowing the
/// time-of-check/time-of-use window and letting callers categorize a worktree
/// that went dirty since the scan as dirty rather than as an opaque failure.
///
/// Refuses a dirty worktree unless `opts.force`. When `opts.delete_branch` is
/// set, deletes the branch afterward (`git branch -d`, escalating to `-D` when
/// `opts.force`).
///
/// # Errors
///
/// Returns [`WorktreeError::Dirty`] if the worktree is dirty and `force` is not
/// set, [`WorktreeError::UnmergedBranch`] if the branch is unmerged and `force`
/// is not set (raised only *after* the worktree itself was successfully
/// removed — a partial success), or [`WorktreeError::Git`] on a git failure.
fn remove_info(repo_root: &Path, info: &WorktreeInfo, opts: RemoveOptions) -> Result<Removed> {
    if is_dirty(&info.path) && !opts.force {
        return Err(WorktreeError::Dirty(info.path.clone()));
    }

    let path_str = info.path.to_string_lossy().to_string();
    let mut args = vec!["worktree", "remove"];
    if opts.force {
        args.push("--force");
    }
    args.push(&path_str);
    let output = run_git_at(repo_root, &args)?;
    if !output.status.success() {
        return Err(WorktreeError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    if opts.delete_branch {
        let flag = if opts.force { "-D" } else { "-d" };
        let output = run_git_at(repo_root, &["branch", flag, &info.branch])?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("not fully merged") {
                return Err(WorktreeError::UnmergedBranch(info.branch.clone()));
            }
            return Err(WorktreeError::Git(stderr.trim().to_string()));
        }
    }

    Ok(Removed {
        info: info.clone(),
        branch_deleted: opts.delete_branch,
    })
}

/// Resolves the private admin directory for the worktree at `wt_path`.
///
/// Linked worktrees have a `.git` *file* containing `gitdir: <admin-dir>`. The
/// main worktree has a `.git` *directory* and is never rdm-managed, so this
/// returns `None` for it.
fn admin_dir(wt_path: &Path) -> Option<PathBuf> {
    let dot_git = wt_path.join(".git");
    let contents = std::fs::read_to_string(&dot_git).ok()?;
    let line = contents.lines().next()?;
    let path = line.strip_prefix("gitdir:")?.trim();
    Some(PathBuf::from(path))
}

/// Writes the `rdm-item` marker into the worktree's admin directory.
fn write_marker(wt_path: &Path, item: &str, branch: &str) -> Result<()> {
    let Some(admin) = admin_dir(wt_path) else {
        return Err(WorktreeError::Git(format!(
            "could not locate admin directory for worktree {}",
            wt_path.display()
        )));
    };
    let marker = admin.join("rdm-item");
    std::fs::write(&marker, format!("{item}\n{branch}\n"))
        .map_err(|e| WorktreeError::Git(format!("failed to write marker: {e}")))?;
    Ok(())
}

/// Reads the `rdm-item` marker for the worktree at `wt_path`, returning
/// `(item, branch)` when present.
fn read_marker(wt_path: &Path) -> Option<(String, String)> {
    let admin = admin_dir(wt_path)?;
    let contents = std::fs::read_to_string(admin.join("rdm-item")).ok()?;
    let mut lines = contents.lines();
    let item = lines.next()?.trim().to_string();
    let branch = lines.next().unwrap_or("").trim().to_string();
    if item.is_empty() {
        return None;
    }
    Some((item, branch))
}

/// Returns `true` if the worktree at `path` has uncommitted changes.
///
/// Fails open: if `git status` cannot be run the worktree is reported clean.
/// This only relaxes the rdm-level [`remove`] guard, never data safety — the
/// underlying `git worktree remove` (invoked without `--force` unless the
/// caller forces) refuses a dirty worktree on its own.
fn is_dirty(path: &Path) -> bool {
    match run_git_at(path, &["status", "--porcelain"]) {
        Ok(output) => !output.stdout.is_empty(),
        Err(_) => false,
    }
}

/// Runs a git command in `path`, mapping a missing `git` binary to
/// [`WorktreeError::GitMissing`] and a missing/invalid working directory to
/// [`WorktreeError::NoSuchDirectory`].
pub(crate) fn run_git_at(path: &Path, args: &[&str]) -> Result<Output> {
    match crate::process::git_command(Some(path), args) {
        Ok(o) => Ok(o),
        Err(e) => {
            // A spawn failure against an invalid working directory is reported
            // differently per platform, so disambiguate by inspecting the path
            // itself rather than the errno. A nonexistent cwd is ENOENT
            // (`NotFound`) everywhere; a cwd that is a *file* surfaces as
            // `NotFound` on macOS but `NotADirectory` (errno 20) on Linux. In
            // either case `is_dir` is false, so an invalid cwd is always
            // reported actionably rather than as a missing git install.
            // (`exists()` is insufficient — a file cwd exists but is not a dir.)
            if !path.is_dir() {
                Err(WorktreeError::NoSuchDirectory(path.to_path_buf()))
            } else if e.kind() == std::io::ErrorKind::NotFound {
                // Real directory, but `git` itself could not be spawned.
                Err(WorktreeError::GitMissing)
            } else {
                Err(WorktreeError::Git(format!("failed to run git: {e}")))
            }
        }
    }
}

/// The registered worktree at `repo_root` whose stored item string is exactly
/// `key`, or `None` when no registered entry carries it.
///
/// The key is the caller's: rdm-core's `review_worktree_item` computes it (a
/// phase collapses to its roadmap's shared worktree; a task keys
/// `task/<slug>`), and this looks it up against [`list`].
///
/// # Errors
///
/// Returns any error from listing the registered worktrees at `repo_root`.
pub fn registered_worktree(repo_root: &Path, key: &str) -> Result<Option<WorktreeInfo>> {
    let entries = list(repo_root)?;
    Ok(entries.into_iter().find(|w| w.item == key))
}

/// Discovers the project (code) repo from `cwd` and refuses if it is the plan
/// repo at `plan_root` — the two must be distinct directories.
///
/// # Errors
///
/// Returns [`WorktreeError::IsPlanRepo`] if the discovered repo is the plan repo,
/// or any error propagated from [`discover_project_repo`].
pub fn discover_distinct_project_repo(cwd: &Path, plan_root: &Path) -> Result<PathBuf> {
    distinct_from_plan(discover_project_repo(cwd)?, plan_root)
}

/// `repo`, a discovered repository's root, unless it is the plan repo at
/// `plan_root`.
///
/// Compares canonicalized paths so symlinks (e.g. macOS `/private`) don't mask a
/// match between the project repo and the plan repo.
///
/// # Errors
///
/// Returns [`WorktreeError::IsPlanRepo`] if `repo` is the plan repo.
pub fn distinct_from_plan(repo: PathBuf, plan_root: &Path) -> Result<PathBuf> {
    let repo_canon = repo.canonicalize().unwrap_or_else(|_| repo.clone());
    let root_canon = plan_root
        .canonicalize()
        .unwrap_or_else(|_| plan_root.to_path_buf());
    if repo_canon == root_canon {
        return Err(WorktreeError::IsPlanRepo(repo));
    }
    Ok(repo)
}

/// The git-backed [`WorktreeRepo`](rdm_kernel::source::WorktreeRepo): answers
/// the kernel port's read-only questions about the project (code) repo rooted
/// at `repo_root` — its rdm-managed worktrees (as [`list`] reports them) and
/// the checkouts they hold.
///
/// Every answer comes from one read-only git command (or, for
/// `canonical_path`, `std::fs::canonicalize`); the review-source policy built
/// on these answers lives in rdm-core's `RepoWorktreeProbe`.
#[derive(Debug, Clone)]
pub struct GitWorktreeRepo {
    repo_root: PathBuf,
}

impl GitWorktreeRepo {
    /// Builds the port over the project (code) repo rooted at `repo_root`.
    #[must_use]
    pub fn new(repo_root: PathBuf) -> Self {
        Self { repo_root }
    }

    /// Runs git in `path` and returns its stdout as text: a spawn failure,
    /// a non-zero exit (its trimmed stderr) and non-UTF-8 output are each
    /// [`rdm_kernel::error::Error::Git`].
    fn git_text(path: &Path, args: &[&str]) -> rdm_kernel::Result<String> {
        let output =
            run_git_at(path, args).map_err(|e| rdm_kernel::error::Error::Git(e.to_string()))?;
        if !output.status.success() {
            return Err(rdm_kernel::error::Error::Git(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        String::from_utf8(output.stdout).map_err(|e| rdm_kernel::error::Error::Git(e.to_string()))
    }
}

impl rdm_kernel::source::WorktreeRepo for GitWorktreeRepo {
    fn linked_worktrees(&self) -> rdm_kernel::Result<Vec<rdm_kernel::source::LinkedWorktree>> {
        Ok(list(&self.repo_root)
            .map_err(|e| rdm_kernel::error::Error::Git(e.to_string()))?
            .into_iter()
            .map(|w| rdm_kernel::source::LinkedWorktree {
                key: w.item,
                branch: w.branch,
                path: w.path,
            })
            .collect())
    }

    fn status_porcelain(&self, checkout: &Path) -> rdm_kernel::Result<String> {
        crate::status_porcelain_at(checkout)
    }

    fn current_branch(&self, checkout: &Path) -> rdm_kernel::Result<Option<String>> {
        crate::current_branch_at(checkout)
    }

    fn head(&self, checkout: &Path) -> rdm_kernel::Result<String> {
        Ok(
            Self::git_text(checkout, &["rev-parse", "--verify", "HEAD"])?
                .trim()
                .to_string(),
        )
    }

    fn resolve_commit(&self, checkout: &Path, rev: &str) -> rdm_kernel::Result<String> {
        Ok(Self::git_text(
            checkout,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{rev}^{{commit}}"),
            ],
        )?
        .trim()
        .to_string())
    }

    fn is_ancestor(
        &self,
        checkout: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> rdm_kernel::Result<bool> {
        crate::is_ancestor_at(checkout, ancestor, descendant)
    }

    fn merge_base(&self, checkout: &Path, a: &str, b: &str) -> rdm_kernel::Result<String> {
        Ok(Self::git_text(checkout, &["merge-base", a, b])?
            .trim()
            .to_string())
    }

    fn changed_paths(
        &self,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> rdm_kernel::Result<Vec<String>> {
        let files = Self::git_text(
            checkout,
            &[
                "diff",
                "--no-ext-diff",
                "--no-relative",
                "--no-renames",
                "--name-only",
                "-z",
                base,
                head,
                "--",
            ],
        )?;
        Ok(files
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect())
    }

    fn diff(&self, checkout: &Path, base: &str, head: &str) -> rdm_kernel::Result<String> {
        Self::git_text(
            checkout,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-relative",
                base,
                head,
                "--",
            ],
        )
    }

    fn common_dir(&self, checkout: &Path) -> rdm_kernel::Result<PathBuf> {
        let common = Self::git_text(
            checkout,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        Ok(PathBuf::from(common.trim()))
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_test_support;

    #[test]
    fn parse_phase_item() {
        let item = ItemRef::parse("agent-worktree-runs/phase-1-foo").unwrap();
        assert_eq!(
            item,
            ItemRef::Phase {
                roadmap: "agent-worktree-runs".to_string(),
                stem: "phase-1-foo".to_string(),
            }
        );
    }

    #[test]
    fn parse_task_item() {
        let item = ItemRef::parse("task/fix-bug").unwrap();
        assert_eq!(
            item,
            ItemRef::Task {
                slug: "fix-bug".to_string()
            }
        );
    }

    #[test]
    fn parse_task_prefix_case_insensitive() {
        assert_eq!(
            ItemRef::parse("TASK/fix-bug").unwrap(),
            ItemRef::Task {
                slug: "fix-bug".to_string()
            }
        );
    }

    #[test]
    fn parse_phase_number_kept_verbatim() {
        // Numeric stems pass through; the CLI canonicalizes against the plan repo.
        assert_eq!(
            ItemRef::parse("my-roadmap/2").unwrap(),
            ItemRef::Phase {
                roadmap: "my-roadmap".to_string(),
                stem: "2".to_string(),
            }
        );
    }

    #[test]
    fn parse_bare_slug_is_roadmap() {
        // A reference with no `/` keys the whole roadmap (one worktree per
        // roadmap). Existence is validated later by `resolve_item`.
        assert_eq!(
            ItemRef::parse("fix-worktree-review-firing").unwrap(),
            ItemRef::Roadmap {
                roadmap: "fix-worktree-review-firing".to_string(),
            }
        );
    }

    #[test]
    fn parse_rejects_empty_side() {
        assert!(ItemRef::parse("foo/").is_err());
        assert!(ItemRef::parse("/bar").is_err());
    }

    #[test]
    fn parse_rejects_empty_input() {
        // An empty (or whitespace-only) ref is not a roadmap — it errors.
        assert!(matches!(
            ItemRef::parse(""),
            Err(WorktreeError::NotFound(_))
        ));
        assert!(matches!(
            ItemRef::parse("   "),
            Err(WorktreeError::NotFound(_))
        ));
    }

    #[test]
    fn phase_branch_and_dir_names() {
        let item = ItemRef::Phase {
            roadmap: "agent-worktree-runs".to_string(),
            stem: "phase-1-worktree-lifecycle".to_string(),
        };
        assert_eq!(
            item.branch_name(),
            "phase/agent-worktree-runs/phase-1-worktree-lifecycle"
        );
        assert_eq!(
            item.dir_name(),
            "phase-agent-worktree-runs-phase-1-worktree-lifecycle"
        );
        assert_eq!(
            item.canonical(),
            "agent-worktree-runs/phase-1-worktree-lifecycle"
        );
    }

    #[test]
    fn task_branch_and_dir_names() {
        let item = ItemRef::Task {
            slug: "fix-bug".to_string(),
        };
        assert_eq!(item.branch_name(), "task/fix-bug");
        assert_eq!(item.dir_name(), "task-fix-bug");
        assert_eq!(item.canonical(), "task/fix-bug");
    }

    #[test]
    fn roadmap_branch_and_dir_names() {
        let item = ItemRef::Roadmap {
            roadmap: "fix-worktree-review-firing".to_string(),
        };
        assert_eq!(item.branch_name(), "roadmap/fix-worktree-review-firing");
        assert_eq!(item.dir_name(), "roadmap-fix-worktree-review-firing");
        assert_eq!(item.canonical(), "fix-worktree-review-firing");
    }

    #[test]
    fn from_branch_inverts_phase_and_task() {
        assert_eq!(
            ItemRef::from_branch("phase/agent-worktree-runs/phase-1-foo"),
            Some(ItemRef::Phase {
                roadmap: "agent-worktree-runs".to_string(),
                stem: "phase-1-foo".to_string(),
            })
        );
        assert_eq!(
            ItemRef::from_branch("task/fix-bug"),
            Some(ItemRef::Task {
                slug: "fix-bug".to_string()
            })
        );
    }

    #[test]
    fn from_branch_roundtrips_branch_name() {
        for item in [
            ItemRef::Phase {
                roadmap: "rm".to_string(),
                stem: "phase-2-x".to_string(),
            },
            ItemRef::Task {
                slug: "do-thing".to_string(),
            },
        ] {
            assert_eq!(ItemRef::from_branch(&item.branch_name()), Some(item));
        }
    }

    #[test]
    fn from_branch_inverts_roadmap() {
        assert_eq!(
            ItemRef::from_branch("roadmap/fix-worktree-review-firing"),
            Some(ItemRef::Roadmap {
                roadmap: "fix-worktree-review-firing".to_string(),
            })
        );
    }

    #[test]
    fn from_branch_roadmap_roundtrips() {
        let item = ItemRef::Roadmap {
            roadmap: "my-roadmap".to_string(),
        };
        assert_eq!(ItemRef::from_branch(&item.branch_name()), Some(item));
    }

    #[test]
    fn from_branch_rejects_non_convention() {
        assert_eq!(ItemRef::from_branch("main"), None);
        assert_eq!(ItemRef::from_branch("feature/foo"), None);
        // `phase/` with no stem segment.
        assert_eq!(ItemRef::from_branch("phase/only-two"), None);
        assert_eq!(ItemRef::from_branch("task/"), None);
        // `roadmap/` with no slug.
        assert_eq!(ItemRef::from_branch("roadmap/"), None);
    }

    #[test]
    fn worktree_path_is_sibling() {
        let item = ItemRef::Task {
            slug: "fix-bug".to_string(),
        };
        let path = worktree_path(Path::new("/home/me/Projects/rdm"), &item);
        assert_eq!(
            path,
            PathBuf::from("/home/me/Projects/rdm__worktrees/task-fix-bug")
        );
    }

    #[test]
    fn worktree_path_strips_git_suffix() {
        let item = ItemRef::Task {
            slug: "fix-bug".to_string(),
        };
        // A bare canonical repo `<name>.git`: the `.git` suffix is stripped so the
        // sibling anchor is named after the project, not the git dir.
        assert_eq!(
            worktree_path(Path::new("/p/canonical.git"), &item),
            PathBuf::from("/p/canonical__worktrees/task-fix-bug")
        );
        // The `<repo>/.bare` layout: stripping `.bare` empties the name, so the
        // anchor falls back to the parent directory's name (`foo`), never empty.
        assert_eq!(
            worktree_path(Path::new("/p/foo/.bare"), &item),
            PathBuf::from("/p/foo/foo__worktrees/task-fix-bug")
        );
    }

    // ---------- prune ----------

    fn git_available() -> bool {
        git_test_support::git_command()
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn run_git(dir: &Path, args: &[&str]) {
        git_test_support::git(dir, args);
    }

    /// A project git repo (nested under a tempdir so its sibling
    /// `__worktrees` dir is cleaned up). Returns `(repo_root, repo_parent)`;
    /// keep the tempdir alive.
    fn prune_fixture() -> (PathBuf, tempfile::TempDir) {
        let repo_parent = tempfile::tempdir().unwrap();
        let repo = repo_parent.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        run_git(&repo, &["init", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "# project").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-m", "initial"]);
        (repo, repo_parent)
    }

    /// [`prune`]'s predicate over a fixed done-set: [`done_item`] is done,
    /// everything else is not. Which plan items are done is the worktrees
    /// extension's question (`rdm-ext-worktrees`' `PlanItems::is_done`),
    /// tested there; here only the git mechanics are.
    fn done_in() -> impl FnMut(&ItemRef) -> bool {
        |item| *item == done_item()
    }

    fn done_item() -> ItemRef {
        ItemRef::Phase {
            roadmap: "my-roadmap".to_string(),
            stem: "phase-1-done-phase".to_string(),
        }
    }

    fn open_item() -> ItemRef {
        ItemRef::Phase {
            roadmap: "my-roadmap".to_string(),
            stem: "phase-2-open-phase".to_string(),
        }
    }

    #[test]
    fn prune_removes_done_keeps_open() {
        if !git_available() {
            return;
        }
        let (repo, _parent) = prune_fixture();
        let done = done_item();
        let open = open_item();
        add(&repo, &done, &done.branch_name(), None).unwrap();
        add(&repo, &open, &open.branch_name(), None).unwrap();

        let results = prune(&repo, done_in(), PruneOptions::default()).unwrap();
        // Only the done worktree is a candidate, and it was removed.
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].item, done.canonical());
        assert_eq!(results[0].action, PruneAction::Removed);

        // The open worktree survives; the done one is gone.
        let remaining = list(&repo).unwrap();
        let items: Vec<&str> = remaining.iter().map(|w| w.item.as_str()).collect();
        assert!(items.contains(&open.canonical().as_str()));
        assert!(!items.contains(&done.canonical().as_str()));
    }

    #[test]
    fn prune_skips_dirty_done_without_force() {
        if !git_available() {
            return;
        }
        let (repo, _parent) = prune_fixture();
        let done = done_item();
        let info = add(&repo, &done, &done.branch_name(), None).unwrap();
        std::fs::write(info.path.join("scratch.txt"), "wip").unwrap();

        let results = prune(&repo, done_in(), PruneOptions::default()).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].action, PruneAction::SkippedDirty);
        // Still present.
        assert_eq!(list(&repo).unwrap().len(), 1);

        // With --force it is removed.
        let results = prune(
            &repo,
            done_in(),
            PruneOptions {
                force: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(results[0].action, PruneAction::Removed);
        assert!(list(&repo).unwrap().is_empty());
    }

    #[test]
    fn prune_dry_run_removes_nothing() {
        if !git_available() {
            return;
        }
        let (repo, _parent) = prune_fixture();
        let done = done_item();
        add(&repo, &done, &done.branch_name(), None).unwrap();

        let results = prune(
            &repo,
            done_in(),
            PruneOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].action, PruneAction::WouldRemove);
        // Nothing was actually removed.
        assert_eq!(list(&repo).unwrap().len(), 1);
    }

    #[test]
    fn prune_removes_worktree_keeps_unmerged_branch() {
        if !git_available() {
            return;
        }
        let (repo, _parent) = prune_fixture();
        let done = done_item();
        let info = add(&repo, &done, &done.branch_name(), None).unwrap();

        // Make an unmerged commit on the worktree's branch so `git branch -d`
        // (force off) will refuse it after the worktree is removed.
        std::fs::write(info.path.join("feature.txt"), "work").unwrap();
        run_git(&info.path, &["add", "."]);
        run_git(&info.path, &["commit", "-m", "feature work"]);

        let results = prune(
            &repo,
            done_in(),
            PruneOptions {
                delete_branch: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(results.len(), 1);
        // Partial success: worktree removed, branch retained (unmerged).
        match &results[0].action {
            PruneAction::RemovedBranchKept { reason } => {
                assert!(!reason.is_empty(), "reason should explain the retention");
            }
            other => panic!("expected RemovedBranchKept, got {other:?}"),
        }

        // The worktree is gone from the list, so a later prune can't re-clean it.
        assert!(list(&repo).unwrap().is_empty());

        // The branch survives — it was not deleted.
        let out = git_test_support::git(&repo, &["branch", "--list", &done.branch_name()]);
        assert!(
            !String::from_utf8_lossy(&out.stdout).trim().is_empty(),
            "unmerged branch should be retained"
        );
    }

    #[test]
    fn remove_info_rechecks_dirty_returns_dirty() {
        if !git_available() {
            return;
        }
        let (repo, _parent) = prune_fixture();
        let done = done_item();
        add(&repo, &done, &done.branch_name(), None).unwrap();

        // Re-resolve the worktree via `list`, then dirty it *after* that scan.
        let info = list(&repo)
            .unwrap()
            .into_iter()
            .find(|w| w.item == done.canonical())
            .unwrap();
        std::fs::write(info.path.join("scratch.txt"), "wip").unwrap();

        // `remove_info` must re-check dirtiness at removal time (not trust the
        // stale `info.dirty` from the scan) and refuse without force.
        let err = remove_info(&repo, &info, RemoveOptions::default()).unwrap_err();
        assert!(matches!(err, WorktreeError::Dirty(_)));
        assert_eq!(list(&repo).unwrap().len(), 1, "worktree must survive");
    }

    #[test]
    fn discover_distinct_project_repo_refuses_plan_repo() {
        let dir = tempfile::tempdir().unwrap();
        // A real git repo so `git rev-parse --show-toplevel` succeeds. The
        // `git init` is a tolerant probe (unlike `git_test_support::git`,
        // which panics on failure) so this test still skips gracefully on a
        // machine with no `git` binary at all, rather than assuming it exists.
        let initialized = git_test_support::git_command()
            .args(["init"])
            .current_dir(dir.path())
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !initialized {
            return; // git not available — nothing to assert.
        }
        let root = dir.path();
        let err = discover_distinct_project_repo(root, root).unwrap_err();
        assert!(matches!(err, WorktreeError::IsPlanRepo(_)));
    }

    #[test]
    fn status_porcelain_at_errors_outside_a_git_repo() {
        if !git_available() {
            return;
        }
        // Fail-closed: the gate must never read "could not inspect" as clean,
        // so the git call has to surface an Err rather than empty output.
        let dir = tempfile::tempdir().unwrap();
        assert!(crate::status_porcelain_at(dir.path()).is_err());
    }
}
