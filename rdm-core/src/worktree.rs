//! The read-only **worktree** port.
//!
//! The `reviewed` transition gate (the `gates` extension, `rdm-ext-gates`)
//! has to answer one question about the *source* repository — "is the
//! worktree this item is being implemented in clean?" — without rdm-core
//! depending on git. This is
//! exactly the separation [`SourceRepo`](crate::source::SourceRepo) /
//! [`MemorySourceRepo`](crate::source::MemorySourceRepo) already keep for a
//! `change/<sha>` review's anchors, and this port is shaped verbatim on it.
//!
//! [`WorktreeProbe`] is therefore a trait of **reads only**: given an item,
//! report the worktree rdm knows for it and whether that worktree has
//! uncommitted changes. There is no write method, and there never should be —
//! the invariant that evaluating a gate never mutates the source repository is
//! enforced by this port's shape, not by discipline at each call site.
//! [`RepoWorktreeProbe`] is the production implementation: it holds the
//! review-source policy and asks every git question through the kernel's
//! read-only [`WorktreeRepo`] port, which `rdm-git`'s `GitWorktreeRepo`
//! implements. [`MemoryWorktreeProbe`] is the in-memory double the gate is
//! unit-tested against. [`WorktreeObservation`] is one probe answer kept as
//! data, the form the gate receives it in.
//!
//! [`parse_porcelain`] is the pure `git status --porcelain` reader both
//! implementations share, and core owns its semantics outright: it is
//! deliberately **fail-closed**, so output it cannot parse reads as
//! *unobservable* rather than as clean.
//!
//! The module also holds the plan-item policy `rdm worktree` applies:
//! [`resolve_worktree_item`] validates the item a worktree is keyed to, and
//! [`item_is_done`] decides which worktrees `prune` may remove.

use std::collections::HashMap;
use std::path::Path;

use crate::error::{Error, Result};
use crate::item_ref::ItemRef;
use crate::source::WorktreeRepo;
use crate::store::Store;

/// How many uncommitted paths a refusal names before it truncates.
///
/// Enough to identify what is dirty, few enough that a forgotten `target/`
/// does not bury the message.
pub const WORKTREE_PATH_CAP: usize = 20;

/// What a [`WorktreeProbe`] reports about one item's worktree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorktreeCheck {
    /// Absolute path of the worktree, as the refusal should name it.
    pub path: String,
    /// Observed full source HEAD, when available.
    pub head: Option<String>,
    /// Observed source branch, when available.
    pub branch: Option<String>,
    /// Uncommitted paths, already capped at [`WORKTREE_PATH_CAP`]. Empty
    /// **and** `observable` means clean.
    pub dirty: Vec<String>,
    /// How many further dirty paths were dropped by the cap.
    pub truncated: usize,
    /// Whether the status output could be read at all.
    ///
    /// `false` is the fail-closed branch: `git status` produced text that
    /// yielded no parsable path, so rdm cannot tell whether the worktree is
    /// clean. The gate reports that as *unobservable*, never as clean.
    pub observable: bool,
}

impl WorktreeCheck {
    /// Builds a check for `path` from raw `git status --porcelain` output.
    ///
    /// Fail-closed: output that carries a non-empty line but yields no
    /// parsable path sets [`observable`](WorktreeCheck::observable) to
    /// `false` rather than reading as clean.
    #[must_use]
    pub fn from_porcelain(path: &str, porcelain: &str) -> Self {
        let (dirty, truncated) = parse_porcelain(porcelain);
        let had_text = porcelain.lines().any(|l| !l.trim().is_empty());
        Self {
            path: path.to_string(),
            head: None,
            branch: None,
            observable: !had_text || !dirty.is_empty(),
            dirty,
            truncated,
        }
    }

    /// Whether the worktree was observed to have no uncommitted changes.
    ///
    /// An *unobservable* worktree is never clean.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.observable && self.dirty.is_empty()
    }
}

/// A [`WorktreeProbe`]'s one answer about one item, kept as data.
///
/// The `reviewed` gate observes an item's worktree once per write. A writer
/// whose probe is bound to an explicit source checkout takes that answer
/// before the write and hands it to the gate as this value, so the gate
/// never needs the probe itself — and a gate reached through the extension
/// host receives it as JSON, tagged by `kind`:
/// `{"kind": "none"}`, `{"kind": "check", …}` or
/// `{"kind": "error", "message": …}`.
///
/// ```
/// use rdm_core::item_ref::ItemRef;
/// use rdm_core::worktree::{MemoryWorktreeProbe, WorktreeObservation};
///
/// let item = ItemRef::Task { slug: "fix".to_string() };
/// let clean = MemoryWorktreeProbe::new().with_worktree(&item, "/wt/fix", &[]);
/// let seen = WorktreeObservation::observe(&clean, &item);
/// assert!(seen.clone().into_result().unwrap().unwrap().is_clean());
///
/// let json = serde_json::to_value(&seen).unwrap();
/// assert_eq!(json["kind"], "check");
/// let back: WorktreeObservation = serde_json::from_value(json).unwrap();
/// assert_eq!(back, seen);
///
/// let none = WorktreeObservation::observe(&MemoryWorktreeProbe::new(), &item);
/// assert_eq!(none, WorktreeObservation::None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum WorktreeObservation {
    /// rdm manages no worktree for the item: the probe's benign miss.
    None,
    /// The worktree the probe found, and what it saw there.
    Check(WorktreeCheck),
    /// The probe failed; the error's text.
    Error {
        /// What went wrong, as the probe's error displays.
        message: String,
    },
}

impl WorktreeObservation {
    /// `probe`'s answer for `item`, taken now with one probe call. An
    /// error is kept as its text.
    #[must_use]
    pub fn observe(probe: &dyn WorktreeProbe, item: &ItemRef) -> Self {
        match probe.worktree_for(item) {
            Ok(None) => Self::None,
            Ok(Some(check)) => Self::Check(check),
            Err(err) => Self::Error {
                message: err.to_string(),
            },
        }
    }

    /// The answer in the shape [`WorktreeProbe::worktree_for`] gives it,
    /// with an error as its text.
    ///
    /// # Errors
    ///
    /// The probe error's text, for [`WorktreeObservation::Error`].
    pub fn into_result(self) -> std::result::Result<Option<WorktreeCheck>, String> {
        match self {
            Self::None => Ok(None),
            Self::Check(check) => Ok(Some(check)),
            Self::Error { message } => Err(message),
        }
    }
}

/// Explicit inputs for a source-bound review. Resolution never creates a checkout.
#[derive(Debug, Clone, Default)]
pub struct ReviewSourceRequest {
    /// Optional registered checkout; tasks require an explicit base with this binding.
    pub path: Option<String>,
    /// Base revision. An explicit `base` always wins, with no ancestry check.
    /// Otherwise the item's recorded `started_head` is used if it is an
    /// ancestor of `head`. Otherwise the merge-base with the configured
    /// default branch is used, and that fallback is reported in
    /// [`ReviewSource::base_note`].
    pub base: Option<String>,
    /// Expected full HEAD; refusal on drift, unless
    /// [`report_moved_head`](Self::report_moved_head) is set.
    pub expected_head: Option<String>,
    /// Expected branch; refusal on drift.
    pub expected_branch: Option<String>,
    /// Configured source default branch.
    pub default_branch: String,
    /// Deliberate declaration that an empty committed diff is reviewable.
    pub no_code: bool,
    /// The item's recorded [`crate::model::Phase::started_head`] /
    /// [`crate::model::Task::started_head`], when one has been recorded via
    /// an explicit `--start-commit`.
    ///
    /// When `base` is `None`, this is preferred over the merge-base with
    /// `default_branch`: a phase in a shared roadmap worktree is reviewed as
    /// its own diff, starting at the commit `--start-commit` recorded,
    /// rather than as every earlier phase's changes too. `base` still
    /// overrides both when the caller supplies it explicitly. A resolvable
    /// `started_head` that is no longer an ancestor of `head` (e.g. the
    /// branch was rebased) is not used as-is — the resolver falls back to
    /// the merge-base with `default_branch` and reports it via
    /// [`ReviewSource::base_note`].
    pub started_head: Option<String>,
    /// When `true`, an observed HEAD that differs from
    /// [`expected_head`](Self::expected_head) is reported on the result as
    /// [`ReviewSource::head_moved_from`] instead of refused.
    ///
    /// Only the read-only report command sets it, and only for a no-code
    /// run: no committed range is under review there, so a head that moved
    /// (a neighbouring phase committing in the shared roadmap worktree) is
    /// information, not a wrong range. Defaults to `false`, the strict
    /// behaviour every status write keeps.
    pub report_moved_head: bool,
}

/// Canonical committed source identity shared by every review stage.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSource {
    /// Canonical reviewed item.
    pub item: String,
    /// Canonical common git directory identifying the source repository.
    pub repository: String,
    /// Canonical registered source checkout.
    pub path: String,
    /// Observed branch.
    pub branch: String,
    /// Full resolved base SHA.
    pub base: String,
    /// Full observed HEAD SHA.
    pub head: String,
    /// Committed changed paths relative to the repository root.
    pub changed_files: Vec<String>,
    /// Exact committed diff, with external diff drivers disabled.
    pub diff_text: String,
    /// Explicit empty-diff declaration.
    pub no_code: bool,
    /// Set only when `base` fell back to the merge-base with the default
    /// branch instead of a recorded `started_head` — either because no
    /// `started_head` was available, or because one was recorded but is no
    /// longer an ancestor of `head` (e.g. the branch was rebased onto an
    /// advanced default branch) — naming that fallback so a caller can
    /// surface it rather than silently reviewing a merge-base range. Never
    /// set when the caller supplied an explicit `--base`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_note: Option<String>,
    /// The pinned [`ReviewSourceRequest::expected_head`], set only when the
    /// observed [`head`](Self::head) differs from it and the request asked
    /// for a moved head to be reported rather than refused
    /// ([`ReviewSourceRequest::report_moved_head`]). Absent when the head
    /// did not move, so existing output is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_moved_from: Option<String>,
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

/// Whether the plan item a worktree keys to is already `done`.
///
/// A phase is done when its status is [`PhaseStatus::Done`]; a task when its
/// status is [`TaskStatus::Done`]; a whole roadmap when every one of its
/// phases is terminal ([`computed_status`] is [`RoadmapStatus::Done`]). An
/// item that does not exist or cannot be read, and an [`ItemRef::Plan`]
/// (which keys no worktree), is not done — so `rdm worktree prune` never
/// removes a worktree on a read error.
///
/// [`PhaseStatus::Done`]: crate::model::PhaseStatus::Done
/// [`TaskStatus::Done`]: crate::model::TaskStatus::Done
/// [`computed_status`]: crate::ops::roadmap::computed_status
/// [`RoadmapStatus::Done`]: crate::ops::roadmap::RoadmapStatus::Done
#[must_use]
pub fn item_is_done(store: &impl Store, project: &str, item: &ItemRef) -> bool {
    match item {
        ItemRef::Phase { roadmap, stem } => crate::io::load_phase(store, project, roadmap, stem)
            .map(|d| d.frontmatter.status == crate::model::PhaseStatus::Done)
            .unwrap_or(false),
        ItemRef::Task { slug } => crate::io::load_task(store, project, slug)
            .map(|d| d.frontmatter.status == crate::model::TaskStatus::Done)
            .unwrap_or(false),
        ItemRef::Roadmap { roadmap } => {
            match crate::ops::phase::list_phases(store, project, roadmap) {
                Ok(phases) => {
                    let statuses: Vec<_> =
                        phases.iter().map(|(_, d)| d.frontmatter.status).collect();
                    crate::ops::roadmap::computed_status(&statuses)
                        == crate::ops::roadmap::RoadmapStatus::Done
                }
                Err(_) => false,
            }
        }
        ItemRef::Plan { .. } => false,
    }
}

/// Why [`resolve_worktree_item`] refused an item reference.
///
/// Each variant's message names the listing command that shows what does
/// exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeItemError {
    /// A phase identifier (a number or stem) did not resolve against the
    /// roadmap's phases.
    UnknownPhase {
        /// The roadmap slug.
        roadmap: String,
        /// The phase identifier as given.
        stem: String,
    },
    /// The phase identifier resolved to a stem, but no such phase exists.
    PhaseNotFound {
        /// The roadmap slug.
        roadmap: String,
        /// The resolved phase stem.
        stem: String,
    },
    /// No such task exists.
    TaskNotFound {
        /// The task slug.
        slug: String,
    },
    /// No such roadmap exists.
    RoadmapNotFound {
        /// The roadmap slug.
        roadmap: String,
    },
    /// The item is of a kind no worktree is ever keyed to.
    NoWorktree {
        /// The item's kind-prefixed label.
        item: String,
    },
}

impl std::fmt::Display for WorktreeItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorktreeItemError::UnknownPhase { roadmap, stem } => write!(
                f,
                "unknown item '{roadmap}/{stem}' — check `rdm phase list`"
            ),
            WorktreeItemError::PhaseNotFound { roadmap, stem } => write!(
                f,
                "phase '{roadmap}/{stem}' not found — check `rdm phase list`"
            ),
            WorktreeItemError::TaskNotFound { slug } => {
                write!(f, "task '{slug}' not found — check `rdm task list`")
            }
            WorktreeItemError::RoadmapNotFound { roadmap } => {
                write!(
                    f,
                    "roadmap '{roadmap}' not found — check `rdm roadmap list`"
                )
            }
            WorktreeItemError::NoWorktree { item } => write!(
                f,
                "'{item}' has no worktree — use <roadmap>, <roadmap>/<phase>, or task/<slug>"
            ),
        }
    }
}

impl std::error::Error for WorktreeItemError {}

/// Validates that the item a worktree is to be keyed to exists, resolving a
/// phase number to its stem.
///
/// A phase identifier resolves through
/// [`resolve_phase_stem`](crate::ops::phase::resolve_phase_stem), then the
/// phase, task or roadmap must load. The returned item is the canonical one:
/// a phase carries its resolved stem.
///
/// # Errors
///
/// Returns [`WorktreeItemError::UnknownPhase`] when a phase identifier does
/// not resolve, [`WorktreeItemError::PhaseNotFound`],
/// [`WorktreeItemError::TaskNotFound`] or
/// [`WorktreeItemError::RoadmapNotFound`] when the item does not exist, and
/// [`WorktreeItemError::NoWorktree`] for an [`ItemRef::Plan`].
pub fn resolve_worktree_item(
    store: &impl Store,
    project: &str,
    item: ItemRef,
) -> std::result::Result<ItemRef, WorktreeItemError> {
    match item {
        ItemRef::Phase { roadmap, stem } => {
            let Ok(resolved) =
                crate::ops::phase::resolve_phase_stem(store, project, &roadmap, &stem)
            else {
                return Err(WorktreeItemError::UnknownPhase { roadmap, stem });
            };
            // `resolve_phase_stem` passes a non-numeric stem through
            // unverified, so confirm the phase exists.
            if crate::io::load_phase(store, project, &roadmap, &resolved).is_err() {
                return Err(WorktreeItemError::PhaseNotFound {
                    roadmap,
                    stem: resolved,
                });
            }
            Ok(ItemRef::Phase {
                roadmap,
                stem: resolved,
            })
        }
        ItemRef::Task { slug } => {
            if crate::io::load_task(store, project, &slug).is_err() {
                return Err(WorktreeItemError::TaskNotFound { slug });
            }
            Ok(ItemRef::Task { slug })
        }
        ItemRef::Roadmap { roadmap } => {
            if crate::io::load_roadmap(store, project, &roadmap).is_err() {
                return Err(WorktreeItemError::RoadmapNotFound { roadmap });
            }
            Ok(ItemRef::Roadmap { roadmap })
        }
        ItemRef::Plan { .. } => Err(WorktreeItemError::NoWorktree { item: item.label() }),
    }
}

/// Resolves and validates a source identity through the read-only port.
///
/// A HEAD that differs from [`ReviewSourceRequest::expected_head`] is
/// refused, unless the request sets
/// [`ReviewSourceRequest::report_moved_head`]; then the pinned value is
/// reported as [`ReviewSource::head_moved_from`] and resolution continues.
/// The branch and empty-range checks run either way.
///
/// # Errors
///
/// Returns [`crate::error::Error::Git`] for an unavailable, mismatched,
/// moved or unexpectedly empty source. The "moved" refusal applies only
/// when [`ReviewSourceRequest::report_moved_head`] is unset.
///
/// Returns [`crate::error::Error::ReviewSourceDetached`], propagated from
/// the probe, when the registered checkout is on no branch at all.
pub fn resolve_review_source(
    probe: &dyn WorktreeProbe,
    item: &ItemRef,
    request: &ReviewSourceRequest,
) -> Result<ReviewSource> {
    let fail = |message: &str| crate::error::Error::Git(format!("review source: {message}"));
    if !matches!(item, ItemRef::Phase { .. } | ItemRef::Task { .. }) {
        return Err(fail("requires a phase or task"));
    }
    if matches!(item, ItemRef::Task { .. }) && request.path.is_some() && request.base.is_none() {
        return Err(fail("explicit task checkout requires --base"));
    }
    let mut source = probe.review_source(item, request)?;
    if source.item != item.label() {
        return Err(fail("returned item differs from intended item"));
    }
    if let Some(expected) = request
        .expected_head
        .as_ref()
        .filter(|h| *h != &source.head)
    {
        if !request.report_moved_head {
            return Err(fail("HEAD moved; restart review at the new commit"));
        }
        source.head_moved_from = Some(expected.clone());
    }
    if request
        .expected_branch
        .as_ref()
        .is_some_and(|b| b != &source.branch)
    {
        return Err(fail("branch changed; restart review"));
    }
    if source.changed_files.is_empty() && !request.no_code {
        return Err(fail(
            "empty committed range; declare --no-code only for intentional no-code review",
        ));
    }
    Ok(source)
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
    /// Returns [`crate::error::Error::Git`] when the repository cannot be
    /// queried at all (git missing, the repo unreadable, a failing
    /// `git status`) — that variant is reserved for exactly that condition.
    ///
    /// Returns [`crate::error::Error::ReviewSourceItemMismatch`] when the
    /// probe is bound to one item and asked about another (a caller bug),
    /// [`crate::error::Error::ReviewSourceBranchChanged`] when the
    /// registered checkout has been switched off the branch it was
    /// registered on, and [`crate::error::Error::ReviewSourceDetached`]
    /// when it is on no branch at all. All three are caller- or
    /// operator-visible conditions, not query failures, which is why they
    /// are matchable apart from [`crate::error::Error::Git`].
    fn worktree_for(&self, item: &ItemRef) -> Result<Option<WorktreeCheck>>;

    /// Reads a registered source checkout and its committed range.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when source inspection is
    /// unavailable or fails.
    ///
    /// Returns [`crate::error::Error::ReviewSourceDetached`] when the
    /// registered checkout is on no branch at all — an operator-visible
    /// condition, not a query failure, which is why it is matchable apart
    /// from [`crate::error::Error::Git`].
    fn review_source(
        &self,
        _item: &ItemRef,
        _request: &ReviewSourceRequest,
    ) -> Result<ReviewSource> {
        Err(crate::error::Error::Git(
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
            .map_err(|e| Error::Git(e.to_string()))?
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
                .map_err(|e| Error::Git(e.to_string()))?;
            let mut check = WorktreeCheck::from_porcelain(&source.path, &porcelain);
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
                .map_err(|e| Error::Git(e.to_string()))?;
            let mut check =
                WorktreeCheck::from_porcelain(&info.path.display().to_string(), &porcelain);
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
        let fail = |message: &str| Error::Git(format!("review source: {message}"));
        let entries = self.repo.linked_worktrees().map_err(|e| match e {
            rdm_kernel::Error::Git(message) => fail(&message),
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
/// use rdm_core::worktree::parse_porcelain;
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
            return Err(crate::error::Error::Git(format!(
                "simulated probe failure for {label}"
            )));
        }
        Ok(self.known.get(&label).cloned())
    }
}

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

    /// A probe whose `review_source` reports a fixed head and branch.
    struct FixedSource;

    impl WorktreeProbe for FixedSource {
        fn worktree_for(&self, _item: &ItemRef) -> Result<Option<WorktreeCheck>> {
            Ok(None)
        }

        fn review_source(
            &self,
            item: &ItemRef,
            request: &ReviewSourceRequest,
        ) -> Result<ReviewSource> {
            Ok(ReviewSource {
                item: item.label(),
                repository: "/src/.git".to_string(),
                path: "/wt/x".to_string(),
                branch: "task/x".to_string(),
                base: "base".to_string(),
                head: "new-head".to_string(),
                changed_files: Vec::new(),
                diff_text: String::new(),
                no_code: request.no_code,
                base_note: None,
                head_moved_from: None,
            })
        }
    }

    fn task_x() -> ItemRef {
        ItemRef::Task {
            slug: "x".to_string(),
        }
    }

    #[test]
    fn a_moved_head_is_refused_unless_the_request_asks_for_a_report() {
        let strict = ReviewSourceRequest {
            expected_head: Some("old-head".to_string()),
            no_code: true,
            ..Default::default()
        };
        let err = resolve_review_source(&FixedSource, &task_x(), &strict).unwrap_err();
        assert!(err.to_string().contains("HEAD moved"), "{err}");

        let reporting = ReviewSourceRequest {
            report_moved_head: true,
            ..strict
        };
        let source = resolve_review_source(&FixedSource, &task_x(), &reporting).unwrap();
        assert_eq!(source.head, "new-head");
        assert_eq!(source.head_moved_from.as_deref(), Some("old-head"));
        let json = serde_json::to_value(&source).unwrap();
        assert_eq!(json["headMovedFrom"], "old-head");
    }

    #[test]
    fn an_unmoved_head_reports_nothing_and_serializes_no_key() {
        let request = ReviewSourceRequest {
            expected_head: Some("new-head".to_string()),
            no_code: true,
            report_moved_head: true,
            ..Default::default()
        };
        let source = resolve_review_source(&FixedSource, &task_x(), &request).unwrap();
        assert_eq!(source.head_moved_from, None);
        let json = serde_json::to_value(&source).unwrap();
        assert!(json.get("headMovedFrom").is_none(), "{json}");
    }

    #[test]
    fn reporting_a_moved_head_does_not_relax_the_branch_or_empty_range_checks() {
        let wrong_branch = ReviewSourceRequest {
            expected_head: Some("old-head".to_string()),
            expected_branch: Some("task/other".to_string()),
            no_code: true,
            report_moved_head: true,
            ..Default::default()
        };
        let err = resolve_review_source(&FixedSource, &task_x(), &wrong_branch).unwrap_err();
        assert!(err.to_string().contains("branch changed"), "{err}");

        let empty_range = ReviewSourceRequest {
            expected_head: Some("old-head".to_string()),
            report_moved_head: true,
            ..Default::default()
        };
        let err = resolve_review_source(&FixedSource, &task_x(), &empty_range).unwrap_err();
        assert!(err.to_string().contains("empty committed range"), "{err}");
    }

    #[test]
    fn from_porcelain_builds_a_check() {
        let c = WorktreeCheck::from_porcelain("/wt/x", " M a.rs\n");
        assert_eq!(c.path, "/wt/x");
        assert!(!c.is_clean());
        assert_eq!(c.dirty, vec!["a.rs"]);
        assert!(WorktreeCheck::from_porcelain("/wt/x", "").is_clean());
        assert!(WorktreeCheck::from_porcelain("/wt/x", "   \n").is_clean());
    }

    #[test]
    fn text_that_yields_no_path_is_unobservable_not_clean() {
        // Fail-closed: `git status` said *something* rdm could not read, so
        // the worktree's state is unknown rather than clean.
        let c = WorktreeCheck::from_porcelain("/wt/x", "??\n");
        assert!(!c.observable);
        assert!(!c.is_clean());
        assert!(c.dirty.is_empty());
    }

    /// A plan store with roadmap `rm` (phase 1 `phase-1-done` done, phase 2
    /// `phase-2-open` open), roadmap `finished` (its only phase done), a done
    /// task `done-task` and an open task `open-task`.
    fn plan_store() -> crate::store::MemoryStore {
        use crate::ops::update::{BodyUpdate, TagsUpdate, TitleUpdate};
        let mut store = crate::store::MemoryStore::new();
        crate::ops::init::init(&mut store).unwrap();
        crate::ops::project::create_project(&mut store, "proj", "Proj").unwrap();
        for (roadmap, phases) in [
            ("rm", &[(1, "done", true), (2, "open", false)][..]),
            ("finished", &[(1, "only", true)][..]),
        ] {
            crate::ops::roadmap::create_roadmap(
                &mut store,
                crate::ops::roadmap::CreateRoadmap {
                    project: "proj",
                    slug: roadmap,
                    title: roadmap,
                    ..Default::default()
                },
            )
            .unwrap();
            for &(number, slug, done) in phases {
                crate::ops::phase::create_phase(
                    &mut store,
                    crate::ops::phase::CreatePhase {
                        project: "proj",
                        roadmap,
                        slug,
                        title: slug,
                        number: Some(number),
                        ..Default::default()
                    },
                )
                .unwrap();
                if done {
                    crate::ops::phase::update_phase(
                        &mut store,
                        "proj",
                        roadmap,
                        &format!("phase-{number}-{slug}"),
                        Some(crate::model::PhaseStatus::Done),
                        TagsUpdate::Keep,
                        BodyUpdate::Keep,
                        None,
                        None,
                        None,
                        None,
                        TitleUpdate::Keep,
                    )
                    .unwrap();
                }
            }
        }
        for (slug, done) in [("done-task", true), ("open-task", false)] {
            crate::ops::task::create_task(
                &mut store,
                crate::ops::task::CreateTask {
                    project: "proj",
                    slug,
                    title: slug,
                    priority: crate::model::Priority::Medium,
                    ..Default::default()
                },
            )
            .unwrap();
            if done {
                crate::ops::task::update_task(
                    &mut store,
                    "proj",
                    slug,
                    Some(crate::model::TaskStatus::Done),
                    None,
                    TagsUpdate::Keep,
                    BodyUpdate::Keep,
                    None,
                    None,
                    None,
                    None,
                    TitleUpdate::Keep,
                )
                .unwrap();
            }
        }
        store
    }

    fn phase(roadmap: &str, stem: &str) -> ItemRef {
        ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: stem.to_string(),
        }
    }

    fn task(slug: &str) -> ItemRef {
        ItemRef::Task {
            slug: slug.to_string(),
        }
    }

    fn roadmap(slug: &str) -> ItemRef {
        ItemRef::Roadmap {
            roadmap: slug.to_string(),
        }
    }

    #[test]
    fn item_is_done_answers_each_arm() {
        let store = plan_store();
        assert!(item_is_done(&store, "proj", &phase("rm", "phase-1-done")));
        assert!(!item_is_done(&store, "proj", &phase("rm", "phase-2-open")));
        assert!(item_is_done(&store, "proj", &task("done-task")));
        assert!(!item_is_done(&store, "proj", &task("open-task")));
        assert!(item_is_done(&store, "proj", &roadmap("finished")));
        assert!(!item_is_done(&store, "proj", &roadmap("rm")));
    }

    #[test]
    fn item_is_done_is_false_for_a_missing_item_or_a_plan() {
        let store = plan_store();
        assert!(!item_is_done(&store, "proj", &phase("rm", "phase-9-gone")));
        assert!(!item_is_done(&store, "proj", &task("gone")));
        assert!(!item_is_done(&store, "proj", &roadmap("gone")));
        let plan = ItemRef::Plan {
            slug: "p".to_string(),
        };
        assert!(!item_is_done(&store, "proj", &plan));
    }

    #[test]
    fn resolve_worktree_item_resolves_a_phase_number_and_keeps_existing_items() {
        let store = plan_store();
        assert_eq!(
            resolve_worktree_item(&store, "proj", phase("rm", "2")),
            Ok(phase("rm", "phase-2-open"))
        );
        assert_eq!(
            resolve_worktree_item(&store, "proj", phase("rm", "phase-1-done")),
            Ok(phase("rm", "phase-1-done"))
        );
        assert_eq!(
            resolve_worktree_item(&store, "proj", task("open-task")),
            Ok(task("open-task"))
        );
        assert_eq!(
            resolve_worktree_item(&store, "proj", roadmap("rm")),
            Ok(roadmap("rm"))
        );
    }

    #[test]
    fn resolve_worktree_item_refusals_name_the_listing_command() {
        let store = plan_store();
        let refusal = |item: ItemRef| {
            resolve_worktree_item(&store, "proj", item)
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            refusal(phase("rm", "9")),
            "unknown item 'rm/9' — check `rdm phase list`"
        );
        assert_eq!(
            refusal(phase("rm", "no-such-phase")),
            "phase 'rm/no-such-phase' not found — check `rdm phase list`"
        );
        assert_eq!(
            refusal(task("gone")),
            "task 'gone' not found — check `rdm task list`"
        );
        assert_eq!(
            refusal(roadmap("gone")),
            "roadmap 'gone' not found — check `rdm roadmap list`"
        );
        assert_eq!(
            refusal(ItemRef::Plan {
                slug: "p".to_string()
            }),
            "'plan/p' has no worktree — use <roadmap>, <roadmap>/<phase>, or task/<slug>"
        );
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
}
