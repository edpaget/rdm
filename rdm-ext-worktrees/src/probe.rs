//! The read-only **worktree probe**: which worktree rdm knows for a plan
//! item, and whether it is clean.
//!
//! The `reviewed` transition gate (the `gates` extension) has to know one
//! thing about the *source* repository — "is the worktree this item is
//! being implemented in clean?" — and this module is what looks. The answer
//! is handed to the gate as data (`rdm_core::worktree::WorktreeObservation`),
//! never as the probe, so the two extensions stay independent.
//!
//! [`WorktreeProbe`] is a trait of **reads only**: given an item, report the
//! worktree rdm knows for it and whether that worktree has uncommitted
//! changes. There is no write method, and there never should be — the
//! invariant that evaluating a gate never mutates the source repository is
//! enforced by this port's shape, not by discipline at each call site.
//! [`RepoWorktreeProbe`] is the production implementation: it holds the
//! review-source policy and asks every git question through the kernel's
//! read-only [`WorktreeRepo`] port, which `rdm-git`'s `GitWorktreeRepo` and
//! the host's `HostWorktreeRepo` implement. [`MemoryWorktreeProbe`] is an
//! in-memory double for tests. [`observe`] takes one probe answer as data.
//!
//! [`parse_porcelain`] is the pure `git status --porcelain` reader both
//! implementations share, and it is deliberately **fail-closed**, so output
//! it cannot parse reads as *unobservable* rather than as clean.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rdm_core::item_ref::ItemRef;
use rdm_core::source::{LinkedWorktree, WorktreeRepo};
use rdm_core::worktree::{WorktreeCheck, WorktreeObservation};

use crate::error::{Error, Result};
use crate::source::{ReviewSource, ReviewSourceRequest, resolve_review_source};

/// How many uncommitted paths a refusal names before it truncates.
///
/// Enough to identify what is dirty, few enough that a forgotten `target/`
/// does not bury the message.
pub const WORKTREE_PATH_CAP: usize = 20;

/// Builds a [`WorktreeCheck`] for `path` from raw `git status --porcelain` output.
///
/// Fail-closed: output that carries a non-empty line but yields no
/// parsable path sets [`WorktreeCheck::observable`] to
/// `false` rather than reading as clean.
#[must_use]
pub fn check_from_porcelain(path: &str, porcelain: &str) -> WorktreeCheck {
    let (dirty, truncated) = parse_porcelain(porcelain);
    let had_text = porcelain.lines().any(|l| !l.trim().is_empty());
    WorktreeCheck {
        path: path.to_string(),
        head: None,
        branch: None,
        observable: !had_text || !dirty.is_empty(),
        dirty,
        truncated,
    }
}

/// `probe`'s answer for `item` as a [`WorktreeObservation`], taken now with one probe call. An
/// error is kept as its text.
#[must_use]
pub fn observe(probe: &dyn WorktreeProbe, item: &ItemRef) -> WorktreeObservation {
    match probe.worktree_for(item) {
        Ok(None) => WorktreeObservation::None,
        Ok(Some(check)) => WorktreeObservation::Check(check),
        Err(err) => WorktreeObservation::Error {
            message: err.to_string(),
        },
    }
}

/// The single source-selection policy for probes and standalone reviews.
/// Phases always use the shared roadmap checkout, never an obsolete phase branch.
#[must_use]
pub fn review_worktree_item(item: &ItemRef) -> Option<String> {
    match item {
        ItemRef::Phase { roadmap, .. } | ItemRef::Roadmap { roadmap } => Some(roadmap.clone()),
        ItemRef::Task { slug } => Some(format!("task/{slug}")),
        _ => None,
    }
}

/// A read-only view of the worktrees rdm manages for plan items.
pub trait WorktreeProbe {
    /// The worktree rdm knows for `item`, and whether it is clean.
    ///
    /// `Ok(None)` is a *benign* miss — rdm manages no worktree for this item,
    /// which is the "if `rdm worktree` knows one" escape clause the gate's
    /// worktree precondition carries. [`Err`] never means "no worktree"; the
    /// gate treats every error as a refusal, never as a clean worktree.
    ///
    /// # Errors
    ///
    /// Returns `rdm_core::error::Error::Git` (as [`Error::Core`]) when the
    /// repository cannot be queried at all (git missing, the repo unreadable, a failing
    /// `git status`) — that variant is reserved for exactly that condition.
    ///
    /// Returns [`Error::ReviewSourceItemMismatch`] when the
    /// probe is bound to one item and asked about another (a caller bug),
    /// [`Error::ReviewSourceBranchChanged`] when the
    /// registered checkout has been switched off the branch it was
    /// registered on, and [`Error::ReviewSourceDetached`]
    /// when it is on no branch at all. All three are caller- or
    /// operator-visible conditions, not query failures, which is why they
    /// are matchable apart from `rdm_core::error::Error::Git`.
    fn worktree_for(&self, item: &ItemRef) -> Result<Option<WorktreeCheck>>;

    /// Reads a registered source checkout and its committed range.
    ///
    /// # Errors
    ///
    /// Returns `rdm_core::error::Error::Git` (as [`Error::Core`]) when
    /// source inspection is unavailable or fails.
    ///
    /// Returns [`Error::ReviewSourceDetached`] when the
    /// registered checkout is on no branch at all — an operator-visible
    /// condition, not a query failure, which is why it is matchable apart
    /// from `rdm_core::error::Error::Git`.
    fn review_source(
        &self,
        _item: &ItemRef,
        _request: &ReviewSourceRequest,
    ) -> Result<ReviewSource> {
        Err(Error::git(
            "review source inspection unavailable".to_string(),
        ))
    }
}

/// The production [`WorktreeProbe`]: reports the registered worktree of a
/// source repository that corresponds to a plan item, and whether it is
/// clean, asking every repository question through a [`WorktreeRepo`].
///
/// Worktrees are keyed per **roadmap**, shared by all of that roadmap's
/// phases, so a phase resolves to its roadmap's worktree — never selecting
/// the obsolete per-phase worktree, which is the shape
/// `rdm worktree add <roadmap>/<phase>` produces. A sibling phase's
/// uncommitted edit therefore blocks this phase's `reviewed` transition; that
/// is deliberate (`docs/verify-gate.md` § 8), and the refusal names the dirty
/// paths so an operator can tell instantly that the dirt was not theirs.
#[derive(Debug, Clone)]
pub struct RepoWorktreeProbe<R> {
    repo: R,
    selected: Option<(ItemRef, ReviewSourceRequest)>,
}

impl<R> RepoWorktreeProbe<R> {
    /// Builds a probe over the source repository `repo` answers for.
    #[must_use]
    pub fn new(repo: R) -> Self {
        Self {
            repo,
            selected: None,
        }
    }

    /// Bind subsequent gate probes to the validated explicit review context.
    #[must_use]
    pub fn with_source(mut self, item: ItemRef, request: ReviewSourceRequest) -> Self {
        self.selected = Some((item, request));
        self
    }
}

impl<R: WorktreeRepo> RepoWorktreeProbe<R> {
    /// The branch the registered checkout at `path` is on.
    ///
    /// A checkout on no branch (detached HEAD) is refused as
    /// [`Error::ReviewSourceDetached`], naming `path` and the `registered`
    /// branch, rather than surfacing git's own `ref HEAD is not a symbolic
    /// ref`.
    fn branch_or_detached(&self, path: &Path, registered: &str) -> Result<String> {
        self.repo
            .current_branch(path)
            .map_err(|e| Error::git(e.to_string()))?
            .ok_or_else(|| Error::ReviewSourceDetached {
                path: path.display().to_string(),
                expected: registered.to_string(),
            })
    }
}

impl<R: WorktreeRepo> WorktreeProbe for RepoWorktreeProbe<R> {
    fn worktree_for(&self, item: &ItemRef) -> Result<Option<WorktreeCheck>> {
        if let Some((selected_item, request)) = &self.selected {
            if selected_item != item {
                // A caller bug, not a repository failure: this probe was
                // bound to one item and asked about another. Reported
                // through its own variant so a caller can tell the two
                // apart (`Error::Git` means "the repository cannot be
                // queried").
                return Err(Error::ReviewSourceItemMismatch {
                    expected: selected_item.label(),
                    found: item.label(),
                });
            }
            let source = resolve_review_source(self, item, request)?;
            let porcelain = self
                .repo
                .status_porcelain(Path::new(&source.path))
                .map_err(|e| Error::git(e.to_string()))?;
            let mut check = check_from_porcelain(&source.path, &porcelain);
            check.head = Some(source.head);
            check.branch = Some(source.branch);
            return Ok(Some(check));
        }
        let wanted: Vec<String> = review_worktree_item(item).into_iter().collect();
        if wanted.is_empty() {
            return Ok(None);
        }
        let entries = self.repo.linked_worktrees()?;
        // Shared selection policy: phase reviews use the roadmap checkout.
        for want in &wanted {
            let Some(info) = entries.iter().find(|w| &w.key == want) else {
                continue;
            };
            let porcelain = self
                .repo
                .status_porcelain(&info.path)
                .map_err(|e| Error::git(e.to_string()))?;
            let mut check = check_from_porcelain(&info.path.display().to_string(), &porcelain);
            check.head = Some(self.repo.head(&info.path)?);
            check.branch = Some(self.branch_or_detached(&info.path, &info.branch)?);
            if check.branch.as_deref() != Some(info.branch.as_str()) {
                // The checkout moved off its registered branch since
                // registration — an operator-fixable state, not an
                // unqueryable repository.
                return Err(Error::ReviewSourceBranchChanged {
                    path: info.path.display().to_string(),
                    expected: info.branch.clone(),
                    found: check.branch.clone().unwrap_or_default(),
                });
            }
            return Ok(Some(check));
        }
        // rdm manages no worktree for this item — a benign miss, which the
        // gate treats as "no worktree to check" rather than as a failure.
        Ok(None)
    }

    fn review_source(&self, item: &ItemRef, request: &ReviewSourceRequest) -> Result<ReviewSource> {
        let fail = |message: &str| Error::git(format!("review source: {message}"));
        let entries = self.repo.linked_worktrees().map_err(|e| match e {
            rdm_core::kernel::Error::Git(message) => fail(&message),
            other => fail(&other.to_string()),
        })?;
        let wanted = review_worktree_item(item).ok_or_else(|| fail("unsupported item"))?;
        let explicit = request
            .path
            .as_ref()
            .map(|path| self.repo.canonical_path(Path::new(path)))
            .transpose()
            .map_err(|e| fail(&e.to_string()))?;
        let info = entries.iter().find(|entry| match &explicit {
            Some(path) => self.repo.canonical_path(&entry.path).ok().as_ref() == Some(path),
            None => entry.key == wanted,
        }).ok_or_else(|| fail("no matching registered checkout in project source repository; create the intended shared roadmap or task checkout first"))?;
        if matches!(item, ItemRef::Phase { .. }) && info.key != wanted {
            return Err(fail("phase requires its shared roadmap checkout"));
        }
        let path = self
            .repo
            .canonical_path(&info.path)
            .map_err(|e| fail(&e.to_string()))?;
        let branch = self.branch_or_detached(&path, &info.branch)?;
        if branch != info.branch {
            return Err(fail("registered branch differs from observed branch"));
        }
        let head = self.repo.resolve_commit(&path, "HEAD")?;
        // Merge-base with the default branch, computed on demand: both the
        // "no started_head recorded" fallback and the "recorded started_head
        // is no longer an ancestor of HEAD" fallback below land here.
        let merge_base_with_default = |head: &str| -> Result<String> {
            let default = self.repo.resolve_commit(&path, &request.default_branch)?;
            Ok(self.repo.merge_base(&path, &default, head)?)
        };
        // Base precedence: an explicit `--base` always wins, with no
        // ancestry check — it was named deliberately, and refusing it would
        // remove the one escape hatch an operator has after history
        // changes. Otherwise prefer the item's recorded `started_head` — a
        // phase in a shared roadmap worktree is then reviewed as its own
        // diff, starting where its explicit `--start-commit` recorded,
        // rather than as every earlier phase's changes too. A recorded
        // `started_head` is resolved/verified exactly like an explicit
        // `--base`; an unreachable (e.g. garbage-collected) SHA still fails
        // closed at that resolution. But a *resolvable* `started_head` that
        // is no longer an ancestor of HEAD (the branch was rebased, or an
        // earlier commit amended/rebased) would otherwise silently drive a
        // wrong, unscoped diff from `started_head` to HEAD — every change
        // main picked up, plus reverse diffs of the rewritten commits — with
        // nothing to say so. Check ancestry and, on a miss, fall back to the
        // merge-base with the default branch rather than erroring: that
        // merge-base diff is a strict superset of the intended range (safe,
        // if noisier), whereas refusing would block the `reviewed` gate
        // outright for every later review of an item that merely sits on a
        // rebased branch — worse than the fallback it would refuse to make.
        // `base_note` says so either way, so the caller knows the range
        // widened. With neither `--base` nor `started_head` present, fall
        // back to the merge-base directly and say so in `base_note`.
        let (base, base_note) = match request.base.as_ref() {
            Some(base) => (self.repo.resolve_commit(&path, base)?, None),
            None => match request.started_head.as_ref() {
                Some(started_head) => {
                    let resolved = self.repo.resolve_commit(&path, started_head)?;
                    if self.repo.is_ancestor(&path, &resolved, &head)? {
                        (resolved, None)
                    } else {
                        let merge_base = merge_base_with_default(&head)?;
                        (
                            merge_base,
                            Some(format!(
                                "recorded started_head '{resolved}' is not an ancestor of HEAD \
                                 (the branch may have been rebased, or an earlier commit \
                                 amended/rebased); base fell back to the merge-base with '{}'",
                                request.default_branch
                            )),
                        )
                    }
                }
                None => {
                    let merge_base = merge_base_with_default(&head)?;
                    (
                        merge_base,
                        Some(format!(
                            "no started_head recorded for this item; base defaulted to the merge-base with '{}'",
                            request.default_branch
                        )),
                    )
                }
            },
        };
        let changed_files = self.repo.changed_paths(&path, &base, &head)?;
        let diff_text = self.repo.diff(&path, &base, &head)?;
        let common = self.repo.common_dir(&path)?;
        let repository = self
            .repo
            .canonical_path(&common)
            .map_err(|e| fail(&e.to_string()))?
            .display()
            .to_string();
        Ok(ReviewSource {
            item: item.label(),
            repository,
            path: path.display().to_string(),
            branch,
            base,
            head,
            changed_files,
            diff_text,
            no_code: request.no_code,
            base_note,
            head_moved_from: None,
        })
    }
}

/// Parses `git status --porcelain` (v1) output into the uncommitted paths it
/// names, capped at [`WORKTREE_PATH_CAP`].
///
/// Returns `(paths, truncated)` where `truncated` is how many further paths
/// the cap dropped. An empty return means genuinely clean.
///
/// Behavior:
///
/// - Porcelain v1 lines are `XY <path>`: two status characters and one space.
///   The path is taken by *offset*, never by splitting on whitespace, so a
///   path containing spaces survives intact.
/// - A rename/copy entry reads `old -> new`; the **destination** is reported,
///   because that is the path that exists now.
/// - Untracked (`??`) entries count as dirty.
/// - A trailing newline must not manufacture a phantom path: empty lines are
///   dropped before parsing.
///
/// # Examples
///
/// ```
/// use rdm_ext_worktrees::probe::parse_porcelain;
///
/// let (paths, truncated) = parse_porcelain(" M src/a b.rs\nR  old.rs -> new.rs\n?? junk\n");
/// assert_eq!(paths, vec!["src/a b.rs", "new.rs", "junk"]);
/// assert_eq!(truncated, 0);
/// assert_eq!(parse_porcelain("\n\n"), (Vec::new(), 0));
/// ```
#[must_use]
pub fn parse_porcelain(text: &str) -> (Vec<String>, usize) {
    let mut paths: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        // `XY <path>`: take by offset, never by whitespace splitting — a path
        // may contain spaces (and may be quoted).
        // `get` (not a bare index) so a garbage line that happens to split a
        // multi-byte character at byte 3 yields nothing instead of panicking.
        let mut rest = line.get(3..).unwrap_or("");
        // `old -> new`: the destination is the path that exists now.
        if let Some(idx) = rest.find(" -> ") {
            rest = &rest[idx + 4..];
        }
        let rest = rest.trim();
        if !rest.is_empty() {
            paths.push(rest.to_string());
        }
    }
    let truncated = paths.len().saturating_sub(WORKTREE_PATH_CAP);
    paths.truncate(WORKTREE_PATH_CAP);
    (paths, truncated)
}

/// An in-memory [`WorktreeProbe`] for tests, with no git dependency.
///
/// Every item's answer is seeded explicitly, so a test can construct exactly
/// the shape it needs — including an *unobservable* worktree, which is awkward
/// to produce with real git but is precisely the fail-closed branch the gate
/// must get right.
#[derive(Debug, Default, Clone)]
pub struct MemoryWorktreeProbe {
    /// `item.label()` → the check to report.
    known: HashMap<String, WorktreeCheck>,
    /// `item.label()`s whose probe fails outright.
    errors: Vec<String>,
}

impl MemoryWorktreeProbe {
    /// A probe that knows no worktrees: every lookup is a benign miss.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds `item` as having a worktree at `path` with these `dirty` paths
    /// (an empty slice = clean).
    #[must_use]
    pub fn with_worktree(mut self, item: &ItemRef, path: &str, dirty: &[&str]) -> Self {
        self.known.insert(
            item.label(),
            WorktreeCheck {
                path: path.to_string(),
                head: None,
                branch: None,
                dirty: dirty.iter().map(|s| (*s).to_string()).collect(),
                truncated: 0,
                observable: true,
            },
        );
        self
    }

    /// Sets the observed HEAD of a seeded worktree.
    #[must_use]
    pub fn with_head(mut self, item: &ItemRef, head: &str) -> Self {
        if let Some(check) = self.known.get_mut(&item.label()) {
            check.head = Some(head.to_string());
        }
        self
    }

    /// Seeds `item` as unobservable — the probe returns [`Err`].
    #[must_use]
    pub fn with_error(mut self, item: &ItemRef) -> Self {
        self.errors.push(item.label());
        self
    }
}

impl WorktreeProbe for MemoryWorktreeProbe {
    fn worktree_for(&self, item: &ItemRef) -> Result<Option<WorktreeCheck>> {
        let label = item.label();
        if self.errors.contains(&label) {
            return Err(Error::git(format!("simulated probe failure for {label}")));
        }
        Ok(self.known.get(&label).cloned())
    }
}

/// A [`WorktreeRepo`] trait object as a sized [`WorktreeRepo`], so a
/// [`RepoWorktreeProbe`] can run over one.
#[derive(Clone, Copy)]
pub struct DynWorktreeRepo<'a>(pub &'a dyn WorktreeRepo);

impl WorktreeRepo for DynWorktreeRepo<'_> {
    fn linked_worktrees(&self) -> rdm_core::kernel::Result<Vec<LinkedWorktree>> {
        self.0.linked_worktrees()
    }

    fn status_porcelain(&self, checkout: &Path) -> rdm_core::kernel::Result<String> {
        self.0.status_porcelain(checkout)
    }

    fn current_branch(&self, checkout: &Path) -> rdm_core::kernel::Result<Option<String>> {
        self.0.current_branch(checkout)
    }

    fn head(&self, checkout: &Path) -> rdm_core::kernel::Result<String> {
        self.0.head(checkout)
    }

    fn resolve_commit(&self, checkout: &Path, rev: &str) -> rdm_core::kernel::Result<String> {
        self.0.resolve_commit(checkout, rev)
    }

    fn is_ancestor(&self, checkout: &Path, a: &str, d: &str) -> rdm_core::kernel::Result<bool> {
        self.0.is_ancestor(checkout, a, d)
    }

    fn merge_base(&self, checkout: &Path, a: &str, b: &str) -> rdm_core::kernel::Result<String> {
        self.0.merge_base(checkout, a, b)
    }

    fn changed_paths(
        &self,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> rdm_core::kernel::Result<Vec<String>> {
        self.0.changed_paths(checkout, base, head)
    }

    fn diff(&self, checkout: &Path, base: &str, head: &str) -> rdm_core::kernel::Result<String> {
        self.0.diff(checkout, base, head)
    }

    fn common_dir(&self, checkout: &Path) -> rdm_core::kernel::Result<PathBuf> {
        self.0.common_dir(checkout)
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.0.canonical_path(path)
    }
}

/// The worktree probe the `reviewed` gate reads: over a [`WorktreeRepo`]
/// trait object.
pub type StatusGateProbe<'a> = RepoWorktreeProbe<DynWorktreeRepo<'a>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_newline_only_porcelain_is_clean() {
        assert_eq!(parse_porcelain(""), (Vec::new(), 0));
        assert_eq!(parse_porcelain("\n"), (Vec::new(), 0));
        assert_eq!(parse_porcelain("\n\n\n"), (Vec::new(), 0));
    }

    #[test]
    fn a_path_with_spaces_is_never_split() {
        let (paths, _) = parse_porcelain(" M docs/my notes.md\n");
        assert_eq!(paths, vec!["docs/my notes.md"]);
    }

    #[test]
    fn a_rename_reports_the_destination() {
        let (paths, _) = parse_porcelain("R  old/name.rs -> new/name.rs\n");
        assert_eq!(paths, vec!["new/name.rs"]);
    }

    #[test]
    fn untracked_entries_count_as_dirty() {
        let (paths, _) = parse_porcelain("?? scratch.txt\n");
        assert_eq!(paths, vec!["scratch.txt"]);
    }

    #[test]
    fn crlf_line_endings_do_not_leak_into_paths() {
        let (paths, _) = parse_porcelain(" M a.rs\r\n M b.rs\r\n");
        assert_eq!(paths, vec!["a.rs", "b.rs"]);
    }

    #[test]
    fn the_path_cap_truncates_and_reports_the_remainder() {
        let mut raw = String::new();
        for i in 0..25 {
            raw.push_str(&format!(" M f{i}.rs\n"));
        }
        let (paths, truncated) = parse_porcelain(&raw);
        assert_eq!(paths.len(), WORKTREE_PATH_CAP);
        assert_eq!(truncated, 5);
        assert_eq!(paths[0], "f0.rs");
        assert_eq!(paths[19], "f19.rs");
    }

    #[test]
    fn memory_probe_reports_miss_hit_and_error() {
        let clean = ItemRef::Task {
            slug: "clean".to_string(),
        };
        let dirty = ItemRef::Task {
            slug: "dirty".to_string(),
        };
        let broken = ItemRef::Task {
            slug: "broken".to_string(),
        };
        let unknown = ItemRef::Task {
            slug: "unknown".to_string(),
        };
        let probe = MemoryWorktreeProbe::new()
            .with_worktree(&clean, "/wt/clean", &[])
            .with_worktree(&dirty, "/wt/dirty", &["src/a.rs"])
            .with_error(&broken);

        assert!(probe.worktree_for(&unknown).unwrap().is_none());
        assert!(probe.worktree_for(&clean).unwrap().unwrap().is_clean());
        let d = probe.worktree_for(&dirty).unwrap().unwrap();
        assert_eq!(d.path, "/wt/dirty");
        assert_eq!(d.dirty, vec!["src/a.rs"]);
        assert!(probe.worktree_for(&broken).is_err());
    }

    #[test]
    fn from_porcelain_builds_a_check() {
        let c = check_from_porcelain("/wt/x", " M a.rs\n");
        assert_eq!(c.path, "/wt/x");
        assert!(!c.is_clean());
        assert_eq!(c.dirty, vec!["a.rs"]);
        assert!(check_from_porcelain("/wt/x", "").is_clean());
        assert!(check_from_porcelain("/wt/x", "   \n").is_clean());
    }

    #[test]
    fn text_that_yields_no_path_is_unobservable_not_clean() {
        // Fail-closed: `git status` said *something* rdm could not read, so
        // the worktree's state is unknown rather than clean.
        let c = check_from_porcelain("/wt/x", "??\n");
        assert!(!c.observable);
        assert!(!c.is_clean());
        assert!(c.dirty.is_empty());
    }

    #[test]
    fn a_line_whose_byte_3_splits_a_character_does_not_panic() {
        // "ab" is 2 bytes, so the following multi-byte character spans bytes
        // 2..5 and byte 3 lands *inside* it. A bare `&line[3..]` would panic
        // here; the parser must yield nothing instead.
        let (paths, _) = parse_porcelain("ab\u{65e5}\u{672c}\n");
        assert!(paths.is_empty(), "got {paths:?}");
        // A non-ASCII path whose status prefix is well-formed still parses.
        let (paths, _) = parse_porcelain(" M \u{65e5}\u{672c}.md\n");
        assert_eq!(paths, vec!["\u{65e5}\u{672c}.md"]);
    }

    #[test]
    fn an_observation_keeps_each_probe_answer_as_data() {
        let item = ItemRef::Task {
            slug: "fix".to_string(),
        };
        let clean = MemoryWorktreeProbe::new().with_worktree(&item, "/wt/fix", &[]);
        let seen = observe(&clean, &item);
        assert!(seen.clone().into_result().unwrap().unwrap().is_clean());
        assert_eq!(
            observe(&MemoryWorktreeProbe::new(), &item),
            WorktreeObservation::None
        );
        let broken = MemoryWorktreeProbe::new().with_error(&item);
        assert_eq!(
            observe(&broken, &item),
            WorktreeObservation::Error {
                message: "git error: simulated probe failure for task/fix".to_string()
            }
        );
    }
}
