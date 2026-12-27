//! `rdm worktree land-check`: whether the branch of a roadmap or a task can
//! land.
//!
//! It lands whole, so each of its commits has to be approved. [`decide`]
//! works that out from the ids of the commits and from the approving change
//! reviews; [`land_check`] reads both. [`landed`] makes the same check of a
//! branch that is on the default branch already, for `rdm worktree
//! land-record`.
//!
//! docs/specs/review/land-check.md is what they implement.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;

use rdm_core::item_ref::ItemRef as PlanItem;
use rdm_extkit::items::{Approval, is_unoffered};
use rdm_git::worktree::{self, Commit, ItemRef, WorktreeError};
use rdm_host::{ExtensionError, HostStore};
use rdm_kernel::kind::Lifecycle;
use serde::{Deserialize, Serialize};

use crate::commands::{ResolveError, resolve_item};
use crate::items::{Calls, PlanItems, to_core};

/// Why [`land_check`] gives no answer. One that says what stands in the way
/// is a [`Report`], not an error.
#[derive(Debug)]
pub enum LandCheckError {
    /// `rdm-git`'s error, or an item that does not exist.
    Worktree(WorktreeError),
    /// The plan could not be read: that operation's error.
    Lookup(ExtensionError),
    /// The repository has no local branch of the default branch's name.
    NoDefaultBranch(String),
    /// Neither the task nor any phase of the roadmap is `reviewed`.
    NothingReviewed(String),
    /// The repository has no local branch of the item.
    NoBranch(String),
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
            LandCheckError::NoDefaultBranch(branch) => write!(
                f,
                "the source repository has no local branch '{branch}' to land on — create it, or \
                 set the project's default branch"
            ),
            LandCheckError::NothingReviewed(item) => write!(
                f,
                "nothing is `reviewed` in '{item}', so nothing can land — finish the code review \
                 first"
            ),
            LandCheckError::NoBranch(branch) => write!(
                f,
                "the source repository has no local branch '{branch}' to land — if the work is on \
                 the default branch already, set its items to `done` with `--commit <sha>`"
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

/// An approving change review, and what git has of it.
#[derive(Debug, Clone)]
pub struct Approved {
    /// The review's id.
    pub review: String,
    /// The base of the full review its chain ends at. `None` when that
    /// records none, or the chain is broken.
    pub base: Option<String>,
    /// The commit it approves up to.
    pub head: String,
    /// The ids of the commits it covers, or why it does not count.
    pub commits: std::result::Result<HashSet<String>, String>,
    /// Whether `head` is in the history of the branch.
    pub on_branch: bool,
}

/// An item whose approvals matter: one that lands, or a phase that is `done`.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// The item, as a worktree names it: `<roadmap>/<stem>` or `task/<slug>`.
    pub item: String,
    /// Whether it lands with the branch, as a `reviewed` one does.
    pub lands: bool,
    /// Its approvals, oldest first.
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

/// An approving review, and the range that it approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    /// The review's id.
    pub review: String,
    /// Where the range begins.
    pub base: String,
    /// Where it ends.
    pub head: String,
}

/// An item that lands with the branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landing {
    /// The item.
    pub item: String,
    /// Its approving reviews that record a range, oldest first.
    pub reviews: Vec<Reviewed>,
    /// The review that approves the branch as it is: that of the roadmap
    /// after a rebase, else the newest of the item. `None` when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<String>,
}

/// An item that was to land and may not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unapproved {
    /// The item.
    pub item: String,
    /// Why it may not.
    pub reason: String,
}

/// What [`decide`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// Whether something is in the way.
    pub blocked: bool,
    /// The items that land with the branch.
    pub items: Vec<Landing>,
    /// Whether the newest approved head of one of `items` is not on the
    /// branch, as after a rebase or an amend.
    pub rebased: bool,
    /// Commits that no approval covers.
    pub unreviewed: Vec<Named>,
    /// Items that were to land and may not.
    pub unapproved: Vec<Unapproved>,
    /// Why an approval does not count.
    pub notes: Vec<String>,
}

/// Notes on those of `approvals` that do not count for `whose`.
fn not_counting<'a>(
    whose: &'a str,
    approvals: &'a [Approved],
) -> impl Iterator<Item = String> + 'a {
    approvals.iter().filter_map(move |a| {
        let why = a.commits.as_ref().err()?;
        Some(format!(
            "{whose}: review {} does not count: {why}",
            a.review
        ))
    })
}

/// Whether the branch at `head` can land on `base`, the tip of the default
/// branch. `ahead` are the commits that it has and `base` has not,
/// `candidates` the items whose approvals can cover them, and
/// `roadmap_reviews` the approving reviews that name the roadmap, oldest
/// first.
// docs/specs/review/land-check.md#when-the-branch-may-land
#[must_use]
pub fn decide(
    ahead: &[Commit],
    candidates: &[Candidate],
    roadmap_reviews: &[Approved],
    base: &str,
    head: &str,
) -> Decision {
    let landing = || candidates.iter().filter(|c| c.lands);
    let mut decision = Decision {
        rebased: landing()
            .filter_map(|c| c.approvals.last())
            .any(|newest| !newest.on_branch),
        ..Decision::default()
    };

    for candidate in landing() {
        let newest = candidate.approvals.last();
        // The review after a rebase needs a range to compare with, and does
        // not need git to have it.
        let recorded = candidate.approvals.iter().any(|a| a.base.is_some());
        let reason = match newest.map(|a| &a.commits) {
            None => "no approving change review implements a plan of it",
            Some(Err(why)) if !(decision.rebased && recorded) => why,
            Some(_) => continue,
        };
        decision.unapproved.push(Unapproved {
            item: candidate.item.clone(),
            reason: reason.to_string(),
        });
    }

    // Only after a rebase: before it, the commits of an unfinished phase can
    // still be told from the approved ones, and no review may hide them.
    let covers_it =
        |a: &&Approved| a.commits.is_ok() && a.base.as_deref() == Some(base) && a.head == head;
    let of_roadmap = (decision.rebased && decision.unapproved.is_empty())
        .then(|| roadmap_reviews.iter().rfind(covers_it))
        .flatten();
    if of_roadmap.is_none() {
        let covered: HashSet<&String> = candidates
            .iter()
            .flat_map(|c| &c.approvals)
            .filter_map(|a| a.commits.as_ref().ok())
            .flatten()
            .collect();
        decision.unreviewed = ahead
            .iter()
            .filter(|commit| !covered.contains(&commit.sha))
            .map(|commit| Named {
                sha: commit.sha.clone(),
                subject: commit.subject.clone(),
            })
            .collect();
        decision.blocked =
            decision.rebased || !decision.unapproved.is_empty() || !decision.unreviewed.is_empty();
    }

    decision.items = landing()
        .map(|candidate| Landing {
            item: candidate.item.clone(),
            reviews: candidate
                .approvals
                .iter()
                .filter_map(|a| {
                    Some(Reviewed {
                        review: a.review.clone(),
                        base: a.base.clone()?,
                        head: a.head.clone(),
                    })
                })
                .collect(),
            approved_by: of_roadmap
                .or(candidate.approvals.last())
                .map(|a| a.review.clone()),
        })
        .collect();
    decision.notes = candidates
        .iter()
        .flat_map(|c| not_counting(&c.item, &c.approvals))
        .collect();
    if decision.blocked && !roadmap_reviews.is_empty() {
        decision
            .notes
            .extend(not_counting("the roadmap", roadmap_reviews));
        for review in roadmap_reviews.iter().filter(|a| a.commits.is_ok()) {
            let why = if !decision.rebased {
                "a review of the roadmap is for a branch that was rebased, and the approved \
                 commits are still on this one"
            } else if review.base.as_deref() == Some(base) && review.head == head {
                continue;
            } else {
                "it covers another range than the one that would land"
            };
            decision.notes.push(format!(
                "the roadmap: review {} does not count: {why}",
                review.review
            ));
        }
    }
    decision
}

/// What `rdm worktree land-check` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The branch of the item.
    pub branch: String,
    /// The branch it lands on.
    pub default_branch: String,
    /// The tip of the default branch.
    pub base: String,
    /// The tip of the branch.
    pub head: String,
    /// Whether the branch has to be rebased first: `base` is not in the
    /// history of `head`.
    pub rebase: bool,
    /// The answer.
    #[serde(flatten)]
    pub decision: Decision,
}

/// `rdm worktree land-check`: whether the branch of the task or roadmap that
/// `raw` names, or whose phase it does, can land in the project repo `cwd`
/// is in, which must not be the plan repo at `plan_root`.
///
/// The branches are read by their names, so it needs no worktree.
///
/// # Errors
///
/// None of these says that something is in the way, which a [`Report`] does.
///
/// - [`LandCheckError::Worktree`] when `raw` is no reference to a roadmap,
///   phase or task or there is no such item, `cwd` is in no git repository
///   or in the plan repo, or git fails;
/// - [`LandCheckError::Lookup`] when the item, its roadmap or the approvals
///   cannot be read;
/// - [`LandCheckError::NoDefaultBranch`] when there is no local branch
///   `default_branch`;
/// - [`LandCheckError::NothingReviewed`] when the task, or each phase of the
///   roadmap, has another status than `reviewed`;
/// - [`LandCheckError::NoBranch`] when the item has no local branch;
/// - [`LandCheckError::UnreadablePhases`] when the document of a phase of
///   the roadmap is damaged;
/// - [`LandCheckError::NoGates`] when no extension offers `gate.approvals`.
pub fn land_check<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    cwd: &Path,
    plan_root: &Path,
    default_branch: &str,
    raw: &str,
) -> Result<Report> {
    ItemRef::parse(raw)?;
    let repo = worktree::discover_distinct_project_repo(cwd, plan_root)?;
    let git = Git { repo: &repo };
    let base = git.default_tip(default_branch)?;
    let checked = check(items, project, git, default_branch, base, raw)?;
    Ok(checked.report)
}

/// Why [`landed`] refuses to have a landing recorded.
#[derive(Debug)]
pub enum LandRecordError {
    /// As for the check itself.
    Check(LandCheckError),
    /// The base names no commit in the repository.
    UnknownBase(String),
    /// The tip of the branch is not on the default branch.
    NotLanded {
        /// The branch of the item.
        branch: String,
        /// The branch it lands on.
        default_branch: String,
    },
    /// The base is not in the history of the branch.
    NotBefore {
        /// The base.
        base: String,
        /// The branch of the item.
        branch: String,
    },
    /// The base is a commit that was approved for an item that landed, so
    /// the range would leave out reviewed work.
    Inside {
        /// The base.
        base: String,
        /// The item.
        item: String,
        /// The review that approved it.
        review: String,
    },
    /// The range from the base was not approved.
    Blocked {
        /// The base.
        base: String,
        /// The branch of the item.
        branch: String,
        /// What is in the way.
        decision: Box<Decision>,
    },
}

impl fmt::Display for LandRecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const ADVICE: &str = "give the commit that the default branch was at before the merge";
        match self {
            LandRecordError::Check(err) => fmt::Display::fmt(err, f),
            LandRecordError::UnknownBase(base) => write!(
                f,
                "`base` '{base}' names no commit in the source repository — {ADVICE}"
            ),
            LandRecordError::NotLanded {
                branch,
                default_branch,
            } => write!(
                f,
                "the tip of '{branch}' is not on '{default_branch}', so there is no landing to \
                 record — merge it first"
            ),
            LandRecordError::NotBefore { base, branch } => write!(
                f,
                "`base` {base} is not in the history of '{branch}', so nothing landed from \
                 there — {ADVICE}"
            ),
            LandRecordError::Inside { base, item, review } => write!(
                f,
                "`base` {base} is itself a commit that review {review} approved for {item}, so \
                 the record would leave out what landed before it — {ADVICE}"
            ),
            LandRecordError::Blocked {
                base,
                branch,
                decision,
            } => {
                write!(f, "'{branch}' was not approved from {base} on: ")?;
                let mut reasons: Vec<String> = decision
                    .unapproved
                    .iter()
                    .map(|u| format!("{}: {}", u.item, u.reason))
                    .collect();
                if decision.rebased {
                    reasons.push("it was rebased, and no review covers this range".to_string());
                } else if !decision.unreviewed.is_empty() {
                    let named = decision.unreviewed.iter();
                    let named: Vec<String> =
                        named.map(|c| format!("{} {}", c.sha, c.subject)).collect();
                    reasons.push(format!("no approving review covers {}", named.join(", ")));
                }
                write!(f, "{} — {ADVICE}", reasons.join("; "))
            }
        }
    }
}

impl std::error::Error for LandRecordError {}

impl<E: Into<LandCheckError>> From<E> for LandRecordError {
    fn from(err: E) -> Self {
        LandRecordError::Check(err.into())
    }
}

/// Checks a landing that was made: [`land_check`] with `base`, where the
/// default branch stood before, in place of its tip. The [`Report`] says
/// what landed, and nothing is in the way of it.
///
/// # Errors
///
/// - [`LandRecordError::Check`] for each reason of [`land_check`];
/// - [`LandRecordError::UnknownBase`] when `base` names no commit;
/// - [`LandRecordError::NotLanded`] when the tip of the item's branch is not
///   on the default branch;
/// - [`LandRecordError::NotBefore`] when `base` is not in the history of the
///   item's branch;
/// - [`LandRecordError::Inside`] when `base` is one of the commits that were
///   approved for an item that landed;
/// - [`LandRecordError::Blocked`] when no approvals cover the range.
// docs/specs/review/landing.md#the-record
pub fn landed(
    store: &mut HostStore<'_>,
    project: &str,
    cwd: &Path,
    plan_root: &Path,
    default_branch: &str,
    raw: &str,
    base: &str,
) -> std::result::Result<Report, LandRecordError> {
    ItemRef::parse(raw)?;
    let repo = worktree::discover_distinct_project_repo(cwd, plan_root)?;
    let git = Git { repo: &repo };
    let now = git.default_tip(default_branch)?;
    let base = git
        .commit(base)?
        .ok_or_else(|| LandRecordError::UnknownBase(base.to_string()))?;
    let mut items = PlanItems::new(&mut *store);
    let Checked { report, candidates } =
        check(&mut items, project, git, default_branch, base, raw)?;
    if !git.leads_to(&now, &report.head)? {
        return Err(LandRecordError::NotLanded {
            branch: report.branch,
            default_branch: report.default_branch,
        });
    }
    if report.rebase {
        return Err(LandRecordError::NotBefore {
            base: report.base,
            branch: report.branch,
        });
    }
    // After a rebase the review of the roadmap names the base itself.
    if !report.decision.rebased {
        for candidate in candidates.iter().filter(|c| c.lands) {
            // What an item that was reopened had approved for its landing
            // before is on the default branch, and may end at the base.
            let item = to_core(&ItemRef::parse(&candidate.item)?).doc_ref();
            let earlier = crate::record::landed_head(store.host_ref(), project, &item)
                .map_err(LandCheckError::Lookup)?;
            for approved in &candidate.approvals {
                if !git.is_step_of(&report.base, approved)? {
                    continue;
                }
                let landed_before = match &earlier {
                    Some(earlier) if git.has(earlier)? => git.leads_to(earlier, &approved.head)?,
                    _ => false,
                };
                if !landed_before {
                    return Err(LandRecordError::Inside {
                        base: report.base,
                        item: candidate.item.clone(),
                        review: approved.review.clone(),
                    });
                }
            }
        }
    }
    if report.decision.blocked {
        return Err(LandRecordError::Blocked {
            base: report.base,
            branch: report.branch,
            decision: Box::new(report.decision),
        });
    }
    Ok(report)
}

/// What [`check`] found.
struct Checked {
    report: Report,
    candidates: Vec<Candidate>,
}

/// Whether the branch of the item `raw` names can land on `base`, a commit
/// of `default_branch`.
fn check<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    git: Git<'_>,
    default_branch: &str,
    base: String,
    raw: &str,
) -> Result<Checked> {
    let item = resolve_item(items, project, raw)?;

    // Each item whose approvals matter, and whether it lands.
    let (branch_of, mut asked, named) = match item {
        ItemRef::Task { ref slug } => {
            let task = items.task(project, slug).map_err(LandCheckError::Lookup)?;
            let lands = task.is_some_and(|task| task.lifecycle == Lifecycle::Reviewed);
            let asked = lands.then(|| (item.clone(), true));
            (item, Vec::from_iter(asked), None)
        }
        ItemRef::Roadmap { ref roadmap } | ItemRef::Phase { ref roadmap, .. } => {
            let phases = items
                .roadmaps(project, true)
                .map_err(LandCheckError::Lookup)?
                .into_iter()
                .find(|r| r.slug == *roadmap)
                .and_then(|r| r.phases)
                .ok_or_else(|| LandCheckError::UnreadablePhases(roadmap.clone()))?;
            let mut asked = Vec::new();
            let mut not_reviewed = None;
            for phase in phases {
                let this = ItemRef::Phase {
                    roadmap: roadmap.clone(),
                    stem: phase.stem,
                };
                let lands = phase.lifecycle == Lifecycle::Reviewed;
                if this == item && !lands {
                    not_reviewed = Some(Unapproved {
                        item: this.canonical(),
                        reason: format!("it is `{}`, not `reviewed`", phase.status),
                    });
                }
                if lands || phase.lifecycle.is_done() {
                    asked.push((this, lands));
                }
            }
            let roadmap = ItemRef::Roadmap {
                roadmap: roadmap.clone(),
            };
            (roadmap, asked, not_reviewed)
        }
    };
    if !asked.iter().any(|(_, lands)| *lands) {
        return Err(LandCheckError::NothingReviewed(raw.to_string()));
    }
    let branch = branch_of.branch_name();
    let head = git
        .tip(&branch)?
        .ok_or_else(|| LandCheckError::NoBranch(branch.clone()))?;

    // Those of the roadmap itself come last.
    let of_roadmap = matches!(branch_of, ItemRef::Roadmap { .. });
    if of_roadmap {
        asked.push((branch_of, false));
    }
    let refs: Vec<PlanItem> = asked.iter().map(|(item, _)| to_core(item)).collect();
    let approvals = items.approvals(project, &refs).map_err(|err| {
        if is_unoffered(&err) {
            LandCheckError::NoGates
        } else {
            LandCheckError::Lookup(err)
        }
    })?;
    let mut candidates = asked
        .iter()
        .zip(&approvals)
        .map(|((item, lands), approvals)| {
            Ok(Candidate {
                item: item.canonical(),
                lands: *lands,
                approvals: approvals
                    .iter()
                    .map(|a| git.approved(a, &head))
                    .collect::<Result<_>>()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let roadmap_reviews = of_roadmap
        .then(|| candidates.pop())
        .flatten()
        .map(|c| c.approvals)
        .unwrap_or_default();

    let ahead = worktree::commits(git.repo, &head, &[&base])?;
    let mut decision = decide(&ahead, &candidates, &roadmap_reviews, &base, &head);
    if let Some(named) = named {
        decision.unapproved.insert(0, named);
        decision.blocked = true;
    }
    let report = Report {
        branch,
        default_branch: default_branch.to_string(),
        rebase: !git.leads_to(&head, &base)?,
        base,
        head,
        decision,
    };
    Ok(Checked { report, candidates })
}

/// The repository the branches are in.
#[derive(Clone, Copy)]
struct Git<'a> {
    repo: &'a Path,
}

impl Git<'_> {
    /// The commit that `rev` names, if there is one.
    fn commit(&self, rev: &str) -> Result<Option<String>> {
        if rev.starts_with('-') || !rdm_git::commit_exists_at(self.repo, rev).map_err(git_error)? {
            return Ok(None);
        }
        let rev = format!("{rev}^{{commit}}");
        let newest =
            rdm_git::run_git_at(self.repo, &["rev-parse", "--verify", &rev]).map_err(git_error)?;
        Ok(Some(
            String::from_utf8_lossy(&newest.stdout).trim().to_string(),
        ))
    }

    /// The commit at the tip of the local branch `branch`, if there is one.
    fn tip(&self, branch: &str) -> Result<Option<String>> {
        self.commit(&format!("refs/heads/{branch}"))
    }

    /// [`tip`](Self::tip) of the default branch, which has to be there.
    fn default_tip(&self, branch: &str) -> Result<String> {
        self.tip(branch)?
            .ok_or_else(|| LandCheckError::NoDefaultBranch(branch.to_string()))
    }

    /// Whether `commit` is one that `approved` covers, and was made on its
    /// branch. One that a merge brought in, such as the tip of the default
    /// branch, was not.
    fn is_step_of(&self, commit: &str, approved: &Approved) -> Result<bool> {
        let (Ok(covered), Some(base)) = (&approved.commits, &approved.base) else {
            return Ok(false);
        };
        if !covered.contains(commit) {
            return Ok(false);
        }
        let range = format!("{base}..{}", approved.head);
        let args = ["rev-list", "--first-parent", &range];
        let steps = rdm_git::run_git_at(self.repo, &args).map_err(git_error)?;
        let steps = String::from_utf8_lossy(&steps.stdout);
        Ok(steps.lines().any(|step| step == commit))
    }

    /// Whether git has the commit that a document names by its id.
    fn has(&self, sha: &str) -> Result<bool> {
        Ok(sha.bytes().all(|b| b.is_ascii_hexdigit())
            && rdm_git::commit_exists_at(self.repo, sha).map_err(git_error)?)
    }

    /// Whether `ancestor` is in the history of `descendant`, or the same.
    fn leads_to(&self, descendant: &str, ancestor: &str) -> Result<bool> {
        rdm_git::is_ancestor_at(self.repo, ancestor, descendant).map_err(git_error)
    }

    /// What git has of `approval`, for a branch whose tip is `tip`.
    fn approved(&self, approval: &Approval, tip: &str) -> Result<Approved> {
        let has_head = self.has(&approval.head)?;
        Ok(Approved {
            review: approval.review.clone(),
            base: approval.base.clone(),
            head: approval.head.clone(),
            commits: self.covered(approval, has_head)?,
            on_branch: has_head && self.leads_to(tip, &approval.head)?,
        })
    }

    /// The commits that `approval` covers, or why it does not count.
    // docs/specs/review/land-check.md#which-approvals-count
    fn covered(
        &self,
        approval: &Approval,
        has_head: bool,
    ) -> Result<std::result::Result<HashSet<String>, String>> {
        if let Some(broken) = &approval.broken {
            return Ok(Err(broken.clone()));
        }
        let Some(base) = approval.base.as_deref() else {
            return Ok(Err("it records no base".to_string()));
        };
        let gone = |sha: &str| Ok(Err(format!("git no longer has its commit {sha}")));
        if !self.has(base)? {
            return gone(base);
        }
        if !has_head {
            return gone(&approval.head);
        }
        let range = worktree::commits(self.repo, &approval.head, &[base])?;
        Ok(Ok(range.into_iter().map(|commit| commit.sha).collect()))
    }
}

fn git_error(err: impl fmt::Display) -> LandCheckError {
    LandCheckError::Worktree(WorktreeError::Git(err.to_string()))
}
