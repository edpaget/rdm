//! `rdm worktree land-check`: how far a roadmap's branch can land.
//!
//! The phases of a roadmap share a branch, so its tip says nothing about
//! which of its commits were reviewed. [`decide`] works that out from the
//! commits and from what the approving change reviews cover; [`land_check`]
//! reads both.
//!
//! docs/specs/review/land-check.md is what they implement.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use rdm_core::item_ref::ItemRef as PlanItem;
use rdm_extkit::items::{Approval, PhaseRecord, is_unoffered};
use rdm_git::worktree::{self, ItemRef, PatchCommit, WorktreeError, patch_commits};
use rdm_host::ExtensionError;
use serde::{Deserialize, Serialize};

use crate::commands::{ResolveError, resolve_item};
use crate::items::{Calls, PlanItems};

/// Why [`land_check`] gives no answer. One that says what stands in the way
/// is a [`Report`], not an error.
#[derive(Debug)]
pub enum LandCheckError {
    /// `rdm-git`'s error, or an item that does not exist.
    Worktree(WorktreeError),
    /// The plan could not be read: that operation's error.
    Lookup(ExtensionError),
    /// The item is a task, whose branch holds nothing but its own work.
    Task(String),
    /// The repository has no local branch of the default branch's name.
    NoDefaultBranch(String),
    /// A phase of the roadmap could not be read, so nobody can say which
    /// reviews its commits have.
    UnreadablePhases(String),
    /// This build of rdm has no extension that knows the approvals.
    NoGates,
}

impl fmt::Display for LandCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LandCheckError::Worktree(err) => fmt::Display::fmt(err, f),
            LandCheckError::Lookup(err) => f.write_str(&err.message),
            LandCheckError::Task(slug) => write!(
                f,
                "task/{slug} has a branch of its own, which lands whole once the task is \
                 `reviewed` — `land-check` is for a roadmap or one of its phases"
            ),
            LandCheckError::NoDefaultBranch(branch) => write!(
                f,
                "the source repository has no local branch '{branch}' to land on — create it, or \
                 set the project's default branch"
            ),
            LandCheckError::UnreadablePhases(roadmap) => write!(
                f,
                "the phases of roadmap '{roadmap}' cannot all be read, so it is unknown which \
                 commits were reviewed — `rdm phase list --roadmap {roadmap}` says what is wrong"
            ),
            LandCheckError::NoGates => f.write_str(
                "this build of rdm does not have the `gates` extension, which knows the approving \
                 reviews — use one that has it",
            ),
        }
    }
}

impl std::error::Error for LandCheckError {}

impl From<WorktreeError> for LandCheckError {
    fn from(err: WorktreeError) -> Self {
        LandCheckError::Worktree(err)
    }
}

impl From<ResolveError> for LandCheckError {
    fn from(err: ResolveError) -> Self {
        match err {
            ResolveError::Worktree(err) => LandCheckError::Worktree(err),
            ResolveError::Lookup(err) => LandCheckError::Lookup(err),
        }
    }
}

type Result<T> = std::result::Result<T, LandCheckError>;

/// An approving change review and the commits it covers.
#[derive(Debug, Clone)]
pub struct Approved {
    /// The review's id.
    pub review: String,
    /// The commits, oldest first, or why the approval does not count.
    pub commits: std::result::Result<Vec<PatchCommit>, String>,
    /// What rdm cannot tell about the range.
    pub note: Option<String>,
}

/// A phase that is `reviewed` or `done`, or that is to land.
#[derive(Debug, Clone)]
pub struct Phase {
    /// The phase as `<roadmap>/<stem>`.
    pub item: String,
    /// Its status.
    pub status: String,
    /// Its approvals, oldest first; read for a `reviewed` or `done` one.
    pub approvals: Vec<Approved>,
}

/// A commit by its id and subject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// The full id.
    pub sha: String,
    /// The subject.
    pub subject: String,
}

/// An approved commit that is neither on the branch nor on the default
/// branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// The phase it was approved for.
    pub phase: String,
    /// The review that approved it.
    pub review: String,
    /// The full id.
    pub sha: String,
    /// The subject.
    pub subject: String,
}

/// A commit that stands for an approved one with another content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// The phase the old one was approved for.
    pub phase: String,
    /// The approved commit.
    pub old: String,
    /// The commit on the branch.
    pub new: String,
    /// Their subject.
    pub subject: String,
}

/// The range that one review of the roadmap has to cover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    /// Where the branch leaves the default branch.
    pub base: String,
    /// The last commit that belongs to a `reviewed` or `done` phase.
    pub head: String,
}

/// A phase that was to land and may not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unapproved {
    /// The phase.
    pub phase: String,
    /// Its status.
    pub status: String,
    /// Why it may not.
    pub reason: String,
}

/// What [`decide`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// The commit to land up to; `None` when there is none to land, or
    /// something is in the way.
    pub commit: Option<String>,
    /// Whether no commit that still has to land follows.
    pub tip: bool,
    /// The phases that are `done` once `commit` has landed.
    pub phases: Vec<String>,
    /// How many commits stay on the branch.
    pub remaining: usize,
    /// Whether something is in the way.
    pub blocked: bool,
    /// Commits in the way that no approved review covers.
    pub unreviewed: Vec<Named>,
    /// Approved commits that are gone.
    pub missing: Vec<Missing>,
    /// Each commit that stands for an approved one, when a review of the
    /// roadmap is needed.
    pub changed: Vec<Changed>,
    /// The last commit that a review of the roadmap has to cover, when one
    /// is needed.
    #[serde(skip)]
    pub review_head: Option<String>,
    /// Phases that were to land and may not.
    pub unapproved: Vec<Unapproved>,
    /// What rdm could not tell.
    pub notes: Vec<String>,
}

/// What a rebase and an amend keep of a commit.
type Identity = [String; 3];

fn identity(commit: &PatchCommit) -> Identity {
    [&commit.author, &commit.author_date, &commit.subject].map(String::clone)
}

fn is_empty(commit: &PatchCommit) -> bool {
    commit.patch.is_none() && !commit.merge
}

/// Commits, found by id, patch, or author, author date and subject.
#[derive(Default)]
struct Index<'a> {
    ids: HashSet<&'a str>,
    patches: HashSet<&'a str>,
    identities: HashMap<Identity, Vec<&'a PatchCommit>>,
}

impl<'a> Index<'a> {
    fn new(commits: impl IntoIterator<Item = &'a PatchCommit>) -> Index<'a> {
        let mut index = Index::default();
        for commit in commits {
            index.ids.insert(&commit.sha);
            index.patches.extend(commit.patch.as_deref());
            index
                .identities
                .entry(identity(commit))
                .or_default()
                .push(commit);
        }
        index
    }

    /// By id or patch. A merge and an empty commit have no patch, and so go
    /// by their id alone.
    fn has(&self, commit: &PatchCommit) -> bool {
        self.ids.contains(commit.sha.as_str())
            || commit
                .patch
                .as_deref()
                .is_some_and(|patch| self.patches.contains(patch))
    }

    fn alike(&self, commit: &PatchCommit) -> &[&'a PatchCommit] {
        self.identities
            .get(&identity(commit))
            .map_or(&[], Vec::as_slice)
    }
}

/// The approvals of a phase as [`decide`] looks things up in them.
struct Covered<'a> {
    phase: &'a Phase,
    /// The counting ones, oldest first. Empty when the newest does not
    /// count.
    counting: Vec<(&'a str, &'a [PatchCommit], Index<'a>)>,
}

impl<'a> Covered<'a> {
    // docs/specs/review/land-check.md#which-approvals-count
    // An older approval may leave out commits of the phase, so it does not
    // take the place of a newest one that does not count.
    fn new(phase: &'a Phase) -> Covered<'a> {
        let counts = phase.approvals.last().is_some_and(|a| a.commits.is_ok());
        let counting = phase
            .approvals
            .iter()
            .filter(|_| counts)
            .filter_map(|a| {
                let commits = a.commits.as_deref().ok()?;
                Some((a.review.as_str(), commits, Index::new(commits)))
            })
            .collect();
        Covered { phase, counting }
    }

    fn has(&self, commit: &PatchCommit) -> bool {
        self.counting.iter().any(|(_, _, index)| index.has(commit))
    }
}

/// The branch against what was approved for its phases.
struct Matching<'a> {
    /// What still has to land, oldest first, by author, date and subject.
    ahead: Index<'a>,
    branch: Index<'a>,
    default: Index<'a>,
}

impl<'a> Matching<'a> {
    fn known(&self, commit: &PatchCommit) -> bool {
        self.branch.has(commit) || self.default.has(commit)
    }

    /// The approved commit of `phase` that `commit` stands for.
    // docs/specs/review/land-check.md#after-a-rebase
    fn stands_for(&self, commit: &PatchCommit, phase: &Covered<'a>) -> Option<&'a PatchCommit> {
        if commit.merge || self.ahead.alike(commit).len() != 1 {
            return None;
        }
        let alike = phase
            .counting
            .iter()
            .rev()
            .map(|(_, _, index)| index.alike(commit))
            .find(|alike| !alike.is_empty())?;
        match alike {
            [old] if old.patch.is_some() && !self.known(old) => Some(old),
            _ => None,
        }
    }

    /// Whether an approved commit is gone, so that its phase would land in
    /// part.
    fn is_missing(&self, approved: &PatchCommit) -> bool {
        if is_empty(approved) || self.known(approved) {
            return false;
        }
        if approved.merge {
            return true;
        }
        let here = self.branch.alike(approved);
        let found = !self.default.alike(approved).is_empty()
            || here.iter().any(|c| !is_empty(c))
            // More than one empty commit of the name stands for nothing.
            || here.len() == 1;
        !found
    }
}

/// Decides how far a branch can land.
///
/// `phases` are those of the roadmap that are `reviewed` or `done`, and each
/// of `targets`, the phases to land. `roadmap_reviews` are the approving
/// reviews that name the roadmap. `branch` and `default` are the commits of
/// the two branches, oldest first, from a common ancestor on that lies
/// before every approved commit.
#[must_use]
pub fn decide(
    phases: &[Phase],
    targets: &[String],
    roadmap_reviews: &[Approved],
    branch: &[PatchCommit],
    default: &[PatchCommit],
) -> Decision {
    let branch_ids: HashSet<&str> = branch.iter().map(|c| c.sha.as_str()).collect();
    let default_ids: HashSet<&str> = default.iter().map(|c| c.sha.as_str()).collect();
    // Only what the default branch got since they parted: a change that was
    // reverted there before that, and made again here, still has to land.
    let landed: HashSet<&str> = default
        .iter()
        .filter(|c| !branch_ids.contains(c.sha.as_str()))
        .filter_map(|c| c.patch.as_deref())
        .collect();
    let ahead: Vec<&PatchCommit> = branch
        .iter()
        .filter(|c| !default_ids.contains(c.sha.as_str()))
        .filter(|c| c.patch.as_deref().is_none_or(|p| !landed.contains(p)))
        .collect();
    let matching = Matching {
        ahead: Index::new(ahead.iter().copied()),
        branch: Index::new(branch),
        default: Index::new(default),
    };
    let covered: Vec<Covered<'_>> = phases.iter().map(Covered::new).collect();
    let vouching: Vec<Index<'_>> = roadmap_reviews
        .iter()
        .filter_map(|r| r.commits.as_deref().ok())
        .map(Index::new)
        .collect();

    // What becomes of each commit that still has to land.
    struct Judged<'a> {
        commit: &'a PatchCommit,
        /// The phases it belongs to, as places in `phases`.
        phases: Vec<usize>,
        /// The first phase and approved commit it stands for, if no
        /// approval covers the commit itself.
        old: Option<(usize, &'a PatchCommit)>,
        vouched: bool,
    }
    let judged: Vec<Judged<'_>> = ahead
        .iter()
        .filter_map(|&commit| {
            let direct: Vec<usize> = (0..covered.len())
                .filter(|&i| covered[i].has(commit))
                .collect();
            let stands: Vec<(usize, &PatchCommit)> = (0..covered.len())
                .filter(|i| !direct.contains(i))
                .filter_map(|i| Some((i, matching.stands_for(commit, &covered[i])?)))
                .collect();
            // An empty commit has nothing to review, unless it is what is
            // left of an approved one.
            if is_empty(commit) && stands.is_empty() {
                return None;
            }
            let old = stands.first().copied().filter(|_| direct.is_empty());
            // docs/specs/review/roadmap-reviews.md#what-it-vouches-for
            // Asked only of a commit that stands for an approved one, so
            // that no other gets in with the range of the review.
            let vouched = old.is_none()
                || vouching.iter().any(|range| {
                    range.has(commit)
                        || (is_empty(commit) && range.alike(commit).iter().any(|c| is_empty(c)))
                });
            let mut phases = direct;
            phases.extend(stands.iter().map(|(i, _)| *i));
            phases.sort_unstable();
            Some(Judged {
                commit,
                phases,
                old,
                vouched,
            })
        })
        .collect();

    // docs/specs/review/land-check.md#the-landing-point
    let is_target = |i: usize| targets.contains(&phases[i].item);
    let landing = judged
        .iter()
        .rposition(|j| j.phases.iter().any(|&i| is_target(i)));
    let up_to = landing.map_or(0, |i| i + 1);
    let mut decision = Decision::default();

    for phase in phases.iter().filter(|p| targets.contains(&p.item)) {
        let reason = if phase.status == "reviewed" {
            match phase.approvals.last() {
                None => "no approving change review implements a plan of it".to_string(),
                Some(Approved {
                    review,
                    commits: Err(why),
                    ..
                }) => format!("its newest approval, review {review}, does not count: {why}"),
                Some(_) => continue,
            }
        } else {
            format!(
                "it is `{}`, and only a `reviewed` phase lands",
                phase.status
            )
        };
        decision.unapproved.push(Unapproved {
            phase: phase.item.clone(),
            status: phase.status.clone(),
            reason,
        });
    }

    let missing_of = |covered: &Covered<'_>| -> Vec<Missing> {
        let Some((review, commits, _)) = covered.counting.last() else {
            return Vec::new();
        };
        commits
            .iter()
            .filter(|c| matching.is_missing(c))
            .map(|c| Missing {
                phase: covered.phase.item.clone(),
                review: (*review).to_string(),
                sha: c.sha.clone(),
                subject: c.subject.clone(),
            })
            .collect()
    };
    for (i, phase) in covered.iter().enumerate() {
        if is_target(i) && phase.phase.status == "reviewed" {
            decision.missing.extend(missing_of(phase));
        }
    }
    decision.unreviewed = judged[..up_to]
        .iter()
        .filter(|j| j.phases.is_empty())
        .map(|j| Named {
            sha: j.commit.sha.clone(),
            subject: j.commit.subject.clone(),
        })
        .collect();
    if judged[..up_to].iter().any(|j| !j.vouched) {
        // Every pair, not only those that land now, so that one review is
        // enough for all phases of the branch.
        decision.changed = judged
            .iter()
            .filter_map(|j| {
                let (i, old) = j.old?;
                Some(Changed {
                    phase: phases[i].item.clone(),
                    old: old.sha.clone(),
                    new: j.commit.sha.clone(),
                    subject: j.commit.subject.clone(),
                })
            })
            .collect();
        decision.review_head = judged
            .iter()
            .rfind(|j| !j.phases.is_empty())
            .map(|j| j.commit.sha.clone());
    }

    for (i, phase) in phases.iter().enumerate() {
        if judged.iter().any(|j| j.phases.contains(&i)) {
            let notes = phase.approvals.iter().filter_map(|a| a.note.as_ref());
            decision
                .notes
                .extend(notes.map(|note| format!("{}: {note}", phase.item)));
        }
    }
    let not_counting = |of: &str, approvals: &[Approved]| -> Vec<String> {
        approvals
            .iter()
            .filter_map(|a| {
                let why = a.commits.as_ref().err()?;
                Some(format!("{of}: review {} does not count: {why}", a.review))
            })
            .collect()
    };
    if !decision.unreviewed.is_empty() || !decision.changed.is_empty() {
        for phase in phases {
            let told = decision.unapproved.iter().any(|u| u.phase == phase.item);
            if !told {
                decision
                    .notes
                    .extend(not_counting(&phase.item, &phase.approvals));
            }
        }
    }
    if !decision.changed.is_empty() {
        decision
            .notes
            .extend(not_counting("the roadmap", roadmap_reviews));
    }
    if targets.is_empty() {
        decision
            .notes
            .push("no phase of the roadmap is `reviewed`, so nothing can land".to_string());
    }

    decision.blocked = targets.is_empty()
        || !(decision.unapproved.is_empty()
            && decision.missing.is_empty()
            && decision.unreviewed.is_empty()
            && decision.changed.is_empty());
    if decision.blocked {
        decision.remaining = judged.len();
        return decision;
    }
    decision.commit = landing.map(|i| judged[i].commit.sha.clone());
    decision.remaining = judged.len() - up_to;
    decision.tip = decision.remaining == 0;
    // docs/specs/review/landing.md#which-items-become-done
    decision.phases = covered
        .iter()
        .enumerate()
        .filter(|&(i, phase)| {
            let last = judged.iter().rposition(|j| j.phases.contains(&i));
            is_target(i)
                || (phase.phase.status == "reviewed"
                    && last.is_some_and(|last| last < up_to)
                    && missing_of(phase).is_empty())
        })
        .map(|(_, phase)| phase.phase.item.clone())
        .collect();
    decision
}

/// What `rdm worktree land-check` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The roadmap's branch.
    pub branch: String,
    /// The branch it lands on.
    pub default_branch: String,
    /// The answer.
    #[serde(flatten)]
    pub decision: Decision,
    /// The range that one review of the roadmap has to cover, when
    /// [`Decision::changed`] asks for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Range>,
}

/// `rdm worktree land-check`: how far the branch of the roadmap that `raw`
/// names, or whose phase it does, can land in the project repo `cwd` is in,
/// which must not be the plan repo at `plan_root`.
///
/// The branches are read by their names, so it needs no worktree.
///
/// # Errors
///
/// [`LandCheckError`], when that cannot be told. That something is in the
/// way is no error.
pub fn land_check<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    cwd: &Path,
    plan_root: &Path,
    default_branch: &str,
    raw: &str,
) -> Result<Report> {
    let named = ItemRef::parse(raw)?;
    if let ItemRef::Task { slug } = named {
        return Err(LandCheckError::Task(slug));
    }
    let repo = worktree::discover_distinct_project_repo(cwd, plan_root)?;
    let (roadmap, phase) = match resolve_item(items, project, raw)? {
        ItemRef::Task { slug } => return Err(LandCheckError::Task(slug)),
        ItemRef::Roadmap { roadmap } => (roadmap, None),
        ItemRef::Phase { roadmap, stem } => (roadmap, Some(stem)),
    };
    let git = Git {
        repo: &repo,
        default: format!("refs/heads/{default_branch}"),
    };
    if !git.exists(&git.default)? {
        return Err(LandCheckError::NoDefaultBranch(default_branch.to_string()));
    }
    let branch = ItemRef::Roadmap {
        roadmap: roadmap.clone(),
    }
    .branch_name();
    let tip = format!("refs/heads/{branch}");
    let tip = if git.exists(&tip)? { Some(tip) } else { None };

    let records = items
        .roadmaps(project, true)
        .map_err(LandCheckError::Lookup)?
        .into_iter()
        .find(|r| r.slug == roadmap)
        .and_then(|r| r.phases)
        .ok_or_else(|| LandCheckError::UnreadablePhases(roadmap.clone()))?;
    let item = |stem: &str| format!("{roadmap}/{stem}");
    let targets: Vec<String> = records
        .iter()
        .filter(|p| match &phase {
            Some(stem) => p.stem == *stem,
            None => p.status == "reviewed",
        })
        .map(|p| item(&p.stem))
        .collect();
    let records: Vec<PhaseRecord> = records
        .into_iter()
        .filter(|p| {
            matches!(p.status.as_str(), "reviewed" | "done") || targets.contains(&item(&p.stem))
        })
        .collect();
    let mut asked: Vec<PlanItem> = records
        .iter()
        .map(|p| PlanItem::Phase {
            roadmap: roadmap.clone(),
            stem: p.stem.clone(),
        })
        .collect();
    asked.push(PlanItem::Roadmap {
        roadmap: roadmap.clone(),
    });
    let mut approvals = items.approvals(project, &asked).map_err(|err| {
        if is_unoffered(&err) {
            LandCheckError::NoGates
        } else {
            LandCheckError::Lookup(err)
        }
    })?;
    let roadmap_reviews = approvals
        .pop()
        .unwrap_or_default()
        .iter()
        .map(|a| git.approved(a, None))
        .collect::<Result<Vec<_>>>()?;
    let phases = records
        .iter()
        .zip(&approvals)
        .map(|(record, approvals)| {
            let started = record.started_head.as_deref();
            Ok(Phase {
                item: item(&record.stem),
                status: record.status.clone(),
                approvals: approvals
                    .iter()
                    .map(|a| git.approved(a, Some(started)))
                    .collect::<Result<_>>()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let ahead = match &tip {
        Some(tip) => patch_commits(&repo, tip, &[&git.default])?,
        None => Vec::new(),
    };
    let base = match &tip {
        Some(tip) => git.merge_base(&[tip, &git.default])?,
        None => None,
    };
    // The history that `decide` looks approved commits up in: from before
    // each approval that it has to do so for. What landed long ago is left
    // out, since reading its patches takes time.
    let by_name = Index::new(&ahead);
    let bases = phases
        .iter()
        .zip(&approvals)
        .flat_map(|(phase, approvals)| {
            let reviewed = phase.status == "reviewed";
            let by_name = &by_name;
            phase
                .approvals
                .iter()
                .zip(approvals)
                .filter(move |(approved, _)| {
                    approved.commits.as_ref().is_ok_and(|commits| {
                        reviewed || commits.iter().any(|c| !by_name.alike(c).is_empty())
                    })
                })
                .filter_map(|(_, approval)| approval.base.as_deref())
        });
    let ends: Vec<&str> = [tip.as_deref().unwrap_or(&git.default), &git.default]
        .into_iter()
        .chain(bases)
        .collect();
    let from = git.merge_base(&ends)?;
    let from: Vec<&str> = from.as_deref().into_iter().collect();
    let on_branch = match &tip {
        Some(tip) => patch_commits(&repo, tip, &from)?,
        None => Vec::new(),
    };
    let on_default = patch_commits(&repo, &git.default, &from)?;
    let decision = decide(&phases, &targets, &roadmap_reviews, &on_branch, &on_default);
    let review = match (base, &decision.review_head) {
        (Some(base), Some(head)) => Some(Range {
            base,
            head: head.clone(),
        }),
        _ => None,
    };
    Ok(Report {
        branch,
        default_branch: default_branch.to_string(),
        decision,
        review,
    })
}

/// The commits an approval covers and a note on them, or why it does not
/// count.
type Covers = std::result::Result<(Vec<PatchCommit>, Option<String>), String>;

/// The repository, and the default branch as a full reference.
struct Git<'a> {
    repo: &'a Path,
    default: String,
}

impl Git<'_> {
    fn exists(&self, rev: &str) -> Result<bool> {
        rdm_git::commit_exists_at(self.repo, rev).map_err(git_error)
    }

    /// Whether git has the commit that a document names by its id.
    fn has(&self, sha: &str) -> Result<bool> {
        Ok(sha.bytes().all(|b| b.is_ascii_hexdigit()) && self.exists(sha)?)
    }

    fn commits(&self, include: &str, exclude: &[&str]) -> Result<Vec<PatchCommit>> {
        Ok(patch_commits(self.repo, include, exclude)?)
    }

    /// The best commit that all of `revs` have in common, if any.
    fn merge_base(&self, revs: &[&str]) -> Result<Option<String>> {
        let args = [&["merge-base", "--octopus"], revs].concat();
        let output = rdm_git::run_git_at(self.repo, &args).map_err(git_error)?;
        match output.status.code() {
            Some(0) => {
                let found = String::from_utf8_lossy(&output.stdout);
                Ok(found.lines().next().map(str::to_string))
            }
            Some(1) => Ok(None),
            _ => Err(WorktreeError::Git(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            )
            .into()),
        }
    }

    /// The commits that `approval` covers. `started` is where the work on
    /// its phase began, if that was recorded; it is `None` for a review of a
    /// roadmap, which is of no single phase.
    fn approved(&self, approval: &Approval, started: Option<Option<&str>>) -> Result<Approved> {
        let (commits, note) = match self.range(approval, started)? {
            Ok((commits, note)) => (Ok(commits), note),
            Err(why) => (Err(why), None),
        };
        Ok(Approved {
            review: approval.review.clone(),
            commits,
            note,
        })
    }

    /// What [`approved`](Self::approved) says of the commits.
    // docs/specs/review/land-check.md#what-an-approval-covers
    fn range(&self, approval: &Approval, started: Option<Option<&str>>) -> Result<Covers> {
        if let Some(broken) = &approval.broken {
            return Ok(Err(broken.clone()));
        }
        let Some(base) = approval.base.as_deref() else {
            return Ok(Err("it records no base".to_string()));
        };
        let head = approval.head.as_str();
        for sha in [base, head] {
            if !self.has(sha)? {
                return Ok(Err(format!("git no longer has its commit {sha}")));
            }
        }
        let range = self.commits(head, &[base])?;
        let Some(started) = started.filter(|_| !range.is_empty()) else {
            return Ok(Ok((range, None)));
        };
        let Some(start) = started else {
            // The base that a review gets by default. It may well be the
            // right one, so this is a note.
            let wide = self.merge_base(&[head, &self.default])?.as_deref() == Some(base);
            let note = wide.then(|| {
                format!(
                    "it records no start, and review {} covers all since the default branch, \
                     which may include commits of other phases",
                    approval.review
                )
            });
            return Ok(Ok((range, note)));
        };
        if !self.has(start)? {
            return Ok(Err(format!(
                "git no longer has {start}, where the phase started"
            )));
        }
        let mut range = self.commits(head, &[base, start])?;
        // Empty when the start is in the history of the head.
        let before = self.commits(start, &[head, &self.default])?;
        if before.is_empty() {
            return Ok(Ok((range, None)));
        }
        let mut now = self.commits(head, &[start])?;
        now.extend(self.commits(&self.default, &[start])?);
        let now = Index::new(&now);
        for earlier in before.iter().filter(|c| !is_empty(c)) {
            if !now.has(earlier) && (earlier.merge || now.alike(earlier).is_empty()) {
                return Ok(Err(format!(
                    "the branch was rebased since the phase started, and commit {} ({}) from \
                     before that start is not found any more, so it may be part of the range",
                    earlier.sha, earlier.subject
                )));
            }
            // By both, since the default branch may have the patch while the
            // copy in the range was changed by a conflict.
            range.retain(|c| {
                (c.patch.is_none() || c.patch != earlier.patch) && identity(c) != identity(earlier)
            });
        }
        Ok(Ok((range, None)))
    }
}

fn git_error(err: impl fmt::Display) -> LandCheckError {
    LandCheckError::Worktree(WorktreeError::Git(err.to_string()))
}
