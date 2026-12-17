//! Implementation-plan operations: create (with supersede), filter, show
//! assembly, update and delete.
//!
//! Listing is the plan kind's typed-view reader,
//! [`rdm_core::io::list_plans`]; a plan's status is derived from the
//! verdicts of the reviews on it, which the reviews extension applies
//! through `plan.apply-verdict` ([`apply_verdict`]), and from a later plan's
//! `supersedes`, which [`create_plan`] writes.

use chrono::Local;

use crate::error::{Error, Result};
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::item_ref::canonical_item_ref;
use rdm_core::kind::KindRegistry;
use rdm_core::model::{Plan, PlanStatus, ReviewTarget};
use rdm_core::ops::{BodyUpdate, TitleUpdate};
use rdm_core::store::Store;
use rdm_extkit::items::{Calls, PlanItems, ReviewRecord, is_unoffered};

/// Request describing a new implementation plan to create.
///
/// There is no [`Default`] impl: `implements` has no sensible default (a
/// plan that implements nothing is meaningless), so every field is supplied
/// explicitly.
#[derive(Debug, Clone)]
pub struct CreatePlan<'a> {
    /// Project the plan belongs to.
    pub project: &'a str,
    /// Slug (file name) for the new plan.
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// The phase or task this plan implements, as the CLI's reference
    /// grammar names it. Must exist at creation time, and must be an
    /// [`ItemRef::Phase`] or [`ItemRef::Task`].
    pub implements: ReviewTarget,
    /// The earlier plan this one replaces, as the CLI's reference grammar
    /// names it. Must exist at creation time, and must be an
    /// [`ItemRef::Plan`] naming a different plan. Creating the new plan
    /// flips the named one to [`PlanStatus::Superseded`].
    pub supersedes: Option<ReviewTarget>,
    /// Markdown body below the frontmatter. `None` yields an empty body.
    pub body: Option<&'a str>,
}

/// Criteria for filtering a list of plans.
///
/// Each field narrows the result set independently; a plan is kept only if
/// it satisfies all populated criteria. The default value (all fields empty)
/// keeps every plan.
#[derive(Debug, Clone, Default)]
pub struct PlanFilter {
    /// Implemented-item criterion, as the CLI's reference grammar names it.
    /// `None` keeps plans implementing anything; `Some(r)` keeps only plans
    /// whose `implements` equals `r` after numeric-phase-stem normalization,
    /// so a `change/<sha>` criterion keeps none.
    pub implements: Option<ReviewTarget>,
    /// Status criterion. `None` keeps plans of any status; `Some(s)` keeps
    /// only plans with exactly status `s`.
    pub status: Option<PlanStatus>,
}

/// Creates a new implementation plan within a project.
///
/// Validation runs in a fixed order so the first failure is the most
/// specific one: the project must exist, the slug must be free, `implements`
/// must name a phase or a task (never a roadmap or another plan), a numeric
/// phase stem is normalized to the roadmap's canonical stem, and the named
/// item must exist on disk. A `supersedes` reference must name a *different*,
/// existing plan.
///
/// The predecessor's flip to [`PlanStatus::Superseded`] is written **before**
/// the new plan, so a validation failure leaves nothing half-written. Both
/// writes land in the same session changeset, so one `rdm commit` captures
/// the pair.
///
/// The new plan is always created [`PlanStatus::Draft`]: a plan's status is
/// derived from reviews ([`apply_verdict`]), never chosen at creation.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`Error::PlanExists`] if a plan with the same slug already exists,
/// [`Error::PlanImplementsInvalidKind`] if `implements` names a reference
/// kind that cannot be implemented by a plan,
/// [`Error::PlanImplementsMissing`] if the implemented phase or task does
/// not exist, [`Error::PlanSupersedesInvalidKind`] if `supersedes` names
/// anything other than a `plan/<slug>` reference,
/// [`Error::PlanSupersedesSelf`] if the plan names itself,
/// [`Error::PlanSupersedesMissing`] if the superseded plan does not exist,
/// [`Error::Host`] if the host's `phase.get` or `task.get` fails for a
/// reason other than the item's absence, [`CoreError::Io`] if file
/// creation fails, or [`CoreError::FrontmatterParse`] if frontmatter
/// serialization fails.
pub fn create_plan<S: Store + Calls>(store: &mut S, req: CreatePlan<'_>) -> Result<Document<Plan>> {
    let CreatePlan {
        project,
        slug,
        title,
        implements,
        supersedes,
        body,
    } = req;

    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let path = rdm_core::paths::plan_path(project, slug);
    if store.exists(&path) {
        return Err(Error::PlanExists(slug.to_string()));
    }

    // (iii) `implements` must be a phase or a task, (iv) normalized, and
    // (v) present on disk.
    let implements = match implements {
        ReviewTarget::Item(item @ (ItemRef::Phase { .. } | ItemRef::Task { .. })) => {
            canonical_item_ref(store.kinds(), store, project, &item)?
        }
        other => return Err(Error::PlanImplementsInvalidKind(other.label())),
    };
    // A phase is read through the host's `phase.get`, a task through its
    // `task.get`, whoever serves them.
    let implements_exists = match &implements {
        ItemRef::Phase { roadmap, stem } => {
            PlanItems::new(&mut *store).phase_exists(project, roadmap, stem)?
        }
        ItemRef::Task { slug } => PlanItems::new(&mut *store).task_exists(project, slug)?,
        // Unreachable: the match above admits only Phase and Task.
        other => return Err(Error::PlanImplementsInvalidKind(other.label())),
    };
    if !implements_exists {
        return Err(Error::PlanImplementsMissing(implements.label()));
    }

    // `supersedes` must name a different, existing plan.
    let supersedes = match supersedes {
        None => None,
        Some(ReviewTarget::Item(ItemRef::Plan { slug: predecessor })) => {
            if predecessor == slug {
                return Err(Error::PlanSupersedesSelf(slug.to_string()));
            }
            if !store.exists(&rdm_core::paths::plan_path(project, &predecessor)) {
                return Err(Error::PlanSupersedesMissing(predecessor));
            }
            // Predecessor first: every validation above has passed, so this
            // write can no longer be followed by a rejection.
            mark_superseded(store, project, &predecessor)?;
            Some(ItemRef::Plan { slug: predecessor })
        }
        Some(other) => return Err(Error::PlanSupersedesInvalidKind(other.label())),
    };

    let today = Local::now().date_naive();
    let doc = Document {
        frontmatter: Plan {
            project: project.to_string(),
            plan: slug.to_string(),
            title: title.to_string(),
            implements,
            supersedes,
            status: PlanStatus::Draft,
            created: today,
            updated: today,
        },
        body: body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_plan(store, project, slug, &doc)?;
    Ok(doc)
}

/// Flips plan `slug` to [`PlanStatus::Superseded`], bumping its `updated`
/// date. Superseded is terminal, so the flip is the same whatever status
/// the plan had.
///
/// # Errors
///
/// As [`rdm_core::io::load_plan`] and [`rdm_core::io::write_plan`].
fn mark_superseded(store: &mut impl Store, project: &str, slug: &str) -> Result<()> {
    let mut doc = rdm_core::io::load_plan(store, project, slug)?;
    doc.frontmatter.status = PlanStatus::Superseded;
    doc.frontmatter.updated = Local::now().date_naive();
    rdm_core::io::write_plan(store, project, slug, &doc)?;
    Ok(())
}

/// Returns whether `plan` satisfies every populated criterion in `filter`.
///
/// `filter.implements` is compared against the plan's own `implements` with
/// both sides folded by [`canonical_item_ref`] (as
/// [`rdm_core::io::plans_implementing`] folds them), so the numeric and
/// canonical phase forms match each other.
///
/// # Errors
///
/// Returns an error only for a genuine store failure while normalizing a
/// numeric phase stem — see [`rdm_core::item_ref::resolve_phase_stem_in`].
pub fn plan_matches(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    plan: &Plan,
    filter: &PlanFilter,
) -> Result<bool> {
    let status_ok = filter.status.is_none_or(|s| plan.status == s);
    if !status_ok {
        return Ok(false);
    }
    match &filter.implements {
        None => Ok(true),
        // A plan implements a phase or task, never a change.
        Some(ReviewTarget::Change { .. }) => Ok(false),
        Some(ReviewTarget::Item(target)) => {
            let wanted = canonical_item_ref(kinds, store, project, target)?;
            let actual = canonical_item_ref(kinds, store, project, &plan.implements)?;
            Ok(wanted == actual)
        }
    }
}

/// Filters `plans` to those satisfying `filter`, preserving order.
///
/// An owned convenience wrapper over [`plan_matches`] for callers holding a
/// `Vec` of `(slug, Document<Plan>)` pairs (e.g.
/// [`rdm_core::io::list_plans`] output).
///
/// # Errors
///
/// Same as [`plan_matches`].
pub fn filter_plans(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    plans: Vec<(String, Document<Plan>)>,
    filter: &PlanFilter,
) -> Result<Vec<(String, Document<Plan>)>> {
    let mut kept = Vec::new();
    for (slug, doc) in plans {
        if plan_matches(kinds, store, project, &doc.frontmatter, filter)? {
            kept.push((slug, doc));
        }
    }
    Ok(kept)
}

/// The reviews of plan `slug`, as `plan show` lists them: first the reviews
/// *on* the plan document (targeting `plan/<slug>`), then the `change/`
/// reviews of the code written against it
/// ([`ReviewRecord::is_change_review_of_plan`]), each in id order.
///
/// Both come from one `review.records` read through `calls`, without
/// bodies. With no extension offering it, the plan has no reviews to list.
///
/// # Errors
///
/// [`Error::Host`] with `review.records`' error: a review that does not
/// parse, or a project that does not exist.
pub fn plan_reviews(
    calls: &mut impl Calls,
    project: &str,
    slug: &str,
) -> Result<(Vec<ReviewRecord>, Vec<ReviewRecord>)> {
    let records = match PlanItems::new(calls).reviews(project, false) {
        Ok(records) => records,
        Err(err) if is_unoffered(&err) => Vec::new(),
        Err(err) => return Err(Error::Host(err)),
    };
    let on_plan = ReviewTarget::Item(ItemRef::Plan {
        slug: slug.to_string(),
    });
    let (reviews, rest): (Vec<_>, Vec<_>) = records
        .into_iter()
        .partition(|review| review.target.same_item(&on_plan));
    let change_reviews = rest
        .into_iter()
        .filter(|review| review.is_change_review_of_plan(slug))
        .collect();
    Ok((reviews, change_reviews))
}

/// What `plan show` reports for plan `slug`: the plan as it is now or, with
/// `at`, its body as it was at revision `at`; its body emptied under
/// `no_body`; and, always as they are now, the reviews on it and the
/// `change/` reviews of the code written against it ([`plan_reviews`], read
/// through `store`'s host).
///
/// # Errors
///
/// As [`rdm_core::io::load_plan`] / [`rdm_core::io::load_plan_at`] and
/// [`plan_reviews`].
pub fn plan_view<S: rdm_core::store::VersionedStore + Calls>(
    store: &mut S,
    project: &str,
    slug: &str,
    at: Option<&str>,
    no_body: bool,
) -> Result<crate::json::PlanJson> {
    let mut doc = match at {
        Some(sha) => rdm_core::io::load_plan_at(&*store, project, slug, sha)?,
        None => rdm_core::io::load_plan(&*store, project, slug)?,
    };
    if no_body {
        doc.body = String::new();
    }
    let (reviews, change_reviews) = plan_reviews(store, project, slug)?;
    Ok(crate::json::plan_detail_to_json(
        slug,
        &doc,
        &reviews,
        &change_reviews,
        at,
    ))
}

/// Updates a plan's title and/or body, bumping its `updated` date.
///
/// There is deliberately no status parameter: a plan's status is derived
/// from reviews ([`apply_verdict`]), never set with a flag.
///
/// # Errors
///
/// Returns [`CoreError::PlanNotFound`] if the plan doesn't exist,
/// [`CoreError::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an
/// empty or whitespace-only value, [`CoreError::BodyClobberRefused`] if
/// `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set) over a non-empty body
/// (use [`BodyUpdate::Clear`] to confirm), [`CoreError::Io`] if reading or
/// writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// existing plan file has invalid frontmatter.
pub fn update_plan(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    title: TitleUpdate,
    body: BodyUpdate,
) -> Result<Document<Plan>> {
    let mut doc = rdm_core::io::load_plan(store, project, slug)?;
    title.apply(&mut doc.frontmatter.title)?;
    body.apply(&mut doc.body)?;
    doc.frontmatter.updated = Local::now().date_naive();
    rdm_core::io::write_plan(store, project, slug, &doc)?;
    Ok(doc)
}

/// Sets a plan's status, bumping its `updated` date: the write a review's
/// verdict makes through [`apply_verdict`].
///
/// It enforces the two rules the verdict-derived status depends on:
///
/// - **`superseded` is terminal.** A plan already
///   [`PlanStatus::Superseded`] is never downgraded — a later `approve` on a
///   stale plan leaves it superseded. The only exception is re-setting
///   `Superseded` itself, which is a no-op.
/// - **Idempotent.** Setting the status a plan already has rewrites the file
///   (refreshing `updated`) rather than erroring.
///
/// # Errors
///
/// Returns [`CoreError::PlanNotFound`] if the plan doesn't exist,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// existing plan file has invalid frontmatter.
pub fn set_plan_status(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    status: PlanStatus,
) -> Result<Document<Plan>> {
    let mut doc = rdm_core::io::load_plan(store, project, slug)?;
    if doc.frontmatter.status == PlanStatus::Superseded && status != PlanStatus::Superseded {
        // Terminal: reviewing a stale plan must never resurrect it.
        return Ok(doc);
    }
    doc.frontmatter.status = status;
    doc.frontmatter.updated = Local::now().date_naive();
    rdm_core::io::write_plan(store, project, slug, &doc)?;
    Ok(doc)
}

/// A review verdict, as `plan.apply-verdict` takes it: the operation's own
/// input vocabulary, spelled as a review stores its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanVerdict {
    /// `approve`: the plan is approved.
    Approve,
    /// `request-changes`: changes are requested.
    RequestChanges,
    /// `comment`: the plan's status is left alone.
    Comment,
}

impl std::str::FromStr for PlanVerdict {
    type Err = rdm_core::model::ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "approve" => Ok(PlanVerdict::Approve),
            "request-changes" => Ok(PlanVerdict::RequestChanges),
            "comment" => Ok(PlanVerdict::Comment),
            other => Err(rdm_core::model::ParseError::new(
                "verdict",
                other,
                "approve, request-changes, or comment",
            )),
        }
    }
}

/// Applies a submitted review's `verdict` to plan `slug`'s status — the
/// `plan.apply-verdict` operation, which the reviews extension calls when
/// an `approve` or `request-changes` review of `plan/<slug>` is submitted.
///
/// [`PlanVerdict::Approve`] sets [`PlanStatus::Approved`],
/// [`PlanVerdict::RequestChanges`] sets [`PlanStatus::ChangesRequested`],
/// and [`PlanVerdict::Comment`] writes nothing; a superseded plan is never
/// changed ([`set_plan_status`]). Returns the plan as it now is.
///
/// # Errors
///
/// As [`set_plan_status`]; for [`PlanVerdict::Comment`], as
/// [`rdm_core::io::load_plan`].
pub fn apply_verdict(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    verdict: PlanVerdict,
) -> Result<Document<Plan>> {
    match verdict {
        PlanVerdict::Approve => set_plan_status(store, project, slug, PlanStatus::Approved),
        PlanVerdict::RequestChanges => {
            set_plan_status(store, project, slug, PlanStatus::ChangesRequested)
        }
        PlanVerdict::Comment => Ok(rdm_core::io::load_plan(store, project, slug)?),
    }
}

/// Deletes a plan file.
///
/// Reviews targeting the deleted plan are left alone: a review is the
/// durable record of the feedback, and a dangling target is a normal state
/// (see [`rdm_core::model::ReviewTarget`]).
///
/// # Errors
///
/// Returns [`CoreError::PlanNotFound`] if the plan doesn't exist, or
/// [`CoreError::Io`] if removal fails.
pub fn delete_plan(store: &mut impl Store, project: &str, slug: &str) -> Result<()> {
    let path = rdm_core::paths::plan_path(project, slug);
    if !store.exists(&path) {
        return Err(CoreError::PlanNotFound(slug.to_string()).into());
    }
    store.delete(&path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::model::{Phase, PhaseStatus, Priority, Project, Roadmap, Task, TaskStatus};
    use rdm_core::store::MemoryStore;

    /// A project with one roadmap (`auth`, phase 2 `phase-2-ship`) and one
    /// task (`fix-login`) — the two kinds a plan may implement.
    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        store
            .write(
                &rdm_core::paths::project_md_path("test"),
                Document {
                    frontmatter: Project {
                        name: "test".to_string(),
                        title: "Test Project".to_string(),
                        source: None,
                    },
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                }
                .render()
                .unwrap(),
            )
            .unwrap();
        rdm_core::io::write_roadmap(
            &mut store,
            "test",
            "auth",
            &Document {
                frontmatter: Roadmap {
                    project: "test".to_string(),
                    roadmap: "auth".to_string(),
                    title: "Auth".to_string(),
                    phases: vec!["phase-2-ship".to_string()],
                    dependencies: None,
                    priority: None,
                    tags: None,
                },
                body: String::new(),
                unknown: rdm_core::document::UnknownKeys::default(),
            },
        )
        .unwrap();
        rdm_core::io::write_phase(
            &mut store,
            "test",
            "auth",
            "phase-2-ship",
            &Document {
                frontmatter: Phase {
                    phase: 2,
                    title: "Ship".to_string(),
                    status: PhaseStatus::NotStarted,
                    tags: None,
                    completed: None,
                    commit: None,
                    review_sha: None,
                    review_branch: None,
                    started_head: None,
                    difficulty: None,
                    model: None,
                    blocked_reason: None,
                    gate_override: None,
                },
                body: String::new(),
                unknown: rdm_core::document::UnknownKeys::default(),
            },
        )
        .unwrap();
        rdm_core::io::write_task(
            &mut store,
            "test",
            "fix-login",
            &Document {
                frontmatter: Task {
                    project: "test".to_string(),
                    title: "Fix login".to_string(),
                    status: TaskStatus::Open,
                    priority: Priority::Medium,
                    created: chrono::NaiveDate::from_ymd_opt(2026, 7, 1).unwrap(),
                    tags: None,
                    completed: None,
                    commit: None,
                    review_sha: None,
                    review_branch: None,
                    started_head: None,
                    close_reason: None,
                    gate_override: None,
                },
                body: String::new(),
                unknown: rdm_core::document::UnknownKeys::default(),
            },
        )
        .unwrap();
        store
    }

    fn task_ref() -> ItemRef {
        ItemRef::Task {
            slug: "fix-login".to_string(),
        }
    }

    fn create(store: &mut MemoryStore, slug: &str, implements: ItemRef) -> Result<Document<Plan>> {
        create_plan(
            &mut rdm_extkit::test_support::StoreItems::new(store),
            CreatePlan {
                project: "test",
                slug,
                title: "A plan",
                implements: ReviewTarget::from(implements),
                supersedes: None,
                body: Some("## Approach\n\nDetails.\n"),
            },
        )
    }

    // -- AC1: create-time validation --

    #[test]
    fn create_plan_writes_a_draft() {
        let mut store = setup_store();
        let doc = create(&mut store, "impl-login", task_ref()).unwrap();
        assert_eq!(doc.frontmatter.status, PlanStatus::Draft);
        assert_eq!(doc.frontmatter.plan, "impl-login");
        assert_eq!(doc.frontmatter.created, doc.frontmatter.updated);
        // ...and it round-trips off disk.
        let loaded = rdm_core::io::load_plan(&store, "test", "impl-login").unwrap();
        assert_eq!(loaded, doc);
    }

    /// A slug ending in `.md` is kept whole: the plan is written, listed
    /// and loaded under `y.md`, never stripped to `y`.
    #[test]
    fn create_plan_keeps_a_slug_ending_in_md() {
        let mut store = setup_store();
        create(&mut store, "y.md", task_ref()).unwrap();
        let slugs: Vec<String> = rdm_core::io::list_plans(&store, "test")
            .unwrap()
            .into_iter()
            .map(|(slug, _)| slug)
            .collect();
        assert_eq!(slugs, ["y.md"]);
        let loaded = rdm_core::io::load_plan(&store, "test", "y.md").unwrap();
        assert_eq!(loaded.frontmatter.plan, "y.md");
    }

    #[test]
    fn create_plan_rejects_missing_implements_target() {
        let mut store = setup_store();
        let err = create(
            &mut store,
            "impl-ghost",
            ItemRef::Task {
                slug: "no-such-task".to_string(),
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::PlanImplementsMissing(_)), "{err:?}");
        // Nothing was written.
        assert!(!store.exists(&rdm_core::paths::plan_path("test", "impl-ghost")));
    }

    #[test]
    fn create_plan_rejects_roadmap_implements_kind() {
        let mut store = setup_store();
        let err = create(
            &mut store,
            "impl-auth",
            ItemRef::Roadmap {
                roadmap: "auth".to_string(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::PlanImplementsInvalidKind(_)),
            "{err:?}"
        );
    }

    #[test]
    fn create_plan_rejects_plan_implements_kind() {
        let mut store = setup_store();
        create(&mut store, "impl-login", task_ref()).unwrap();
        let err = create(
            &mut store,
            "impl-meta",
            ItemRef::Plan {
                slug: "impl-login".to_string(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::PlanImplementsInvalidKind(_)),
            "{err:?}"
        );
    }

    #[test]
    fn create_plan_normalizes_numeric_phase_stem() {
        let mut store = setup_store();
        let doc = create(
            &mut store,
            "impl-ship",
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "2".to_string(),
            },
        )
        .unwrap();
        assert_eq!(
            doc.frontmatter.implements,
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-2-ship".to_string()
            }
        );
    }

    #[test]
    fn create_plan_rejects_a_duplicate_slug() {
        let mut store = setup_store();
        create(&mut store, "impl-login", task_ref()).unwrap();
        let err = create(&mut store, "impl-login", task_ref()).unwrap_err();
        assert!(matches!(err, Error::PlanExists(_)), "{err:?}");
    }

    #[test]
    fn create_plan_rejects_an_unknown_project() {
        let mut store = MemoryStore::new();
        let err = create(&mut store, "impl-login", task_ref()).unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::ProjectNotFound(_))),
            "{err:?}"
        );
    }

    // -- AC2: supersede-derived status --

    #[test]
    fn create_plan_with_supersedes_flips_only_the_named_predecessor() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        create(&mut store, "plan-b", task_ref()).unwrap();
        create_plan(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store),
            CreatePlan {
                project: "test",
                slug: "plan-c",
                title: "Third attempt",
                implements: ReviewTarget::from(task_ref()),
                supersedes: Some(ReviewTarget::from(ItemRef::Plan {
                    slug: "plan-b".to_string(),
                })),
                body: None,
            },
        )
        .unwrap();

        let a = rdm_core::io::load_plan(&store, "test", "plan-a").unwrap();
        let b = rdm_core::io::load_plan(&store, "test", "plan-b").unwrap();
        let c = rdm_core::io::load_plan(&store, "test", "plan-c").unwrap();
        assert_eq!(a.frontmatter.status, PlanStatus::Draft, "A is untouched");
        assert_eq!(b.frontmatter.status, PlanStatus::Superseded);
        assert_eq!(c.frontmatter.status, PlanStatus::Draft);
    }

    #[test]
    fn create_plan_rejects_self_supersede() {
        let mut store = setup_store();
        let err = create_plan(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store),
            CreatePlan {
                project: "test",
                slug: "plan-a",
                title: "A",
                implements: ReviewTarget::from(task_ref()),
                supersedes: Some(ReviewTarget::from(ItemRef::Plan {
                    slug: "plan-a".to_string(),
                })),
                body: None,
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::PlanSupersedesSelf(_)), "{err:?}");
        assert!(!store.exists(&rdm_core::paths::plan_path("test", "plan-a")));
    }

    #[test]
    fn create_plan_rejects_missing_supersede_target() {
        let mut store = setup_store();
        let err = create_plan(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store),
            CreatePlan {
                project: "test",
                slug: "plan-b",
                title: "B",
                implements: ReviewTarget::from(task_ref()),
                supersedes: Some(ReviewTarget::from(ItemRef::Plan {
                    slug: "no-such-plan".to_string(),
                })),
                body: None,
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::PlanSupersedesMissing(_)), "{err:?}");
        assert!(!store.exists(&rdm_core::paths::plan_path("test", "plan-b")));
    }

    #[test]
    fn create_plan_rejects_a_non_plan_supersede_kind() {
        let mut store = setup_store();
        let err = create_plan(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store),
            CreatePlan {
                project: "test",
                slug: "plan-b",
                title: "B",
                implements: ReviewTarget::from(task_ref()),
                supersedes: Some(ReviewTarget::from(task_ref())),
                body: None,
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::PlanSupersedesInvalidKind(_)),
            "{err:?}"
        );
        // The rendered message must name the flag that was actually wrong:
        // `--implements` was fine here, only `--supersedes` was not.
        let rendered = err.to_string();
        assert!(rendered.contains("--supersedes plan/<slug>"), "{rendered}");
        assert!(!rendered.contains("--implements"), "{rendered}");
    }

    // -- AC3: listing --

    #[test]
    fn filter_plans_narrows_by_status() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        create(&mut store, "plan-b", task_ref()).unwrap();
        let mut b = rdm_core::io::load_plan(&store, "test", "plan-b").unwrap();
        b.frontmatter.status = PlanStatus::Approved;
        rdm_core::io::write_plan(&mut store, "test", "plan-b", &b).unwrap();
        let kept = filter_plans(
            rdm_core::builtin_kinds::builtin(),
            &store,
            "test",
            rdm_core::io::list_plans(&store, "test").unwrap(),
            &PlanFilter {
                implements: None,
                status: Some(PlanStatus::Approved),
            },
        )
        .unwrap();
        let slugs: Vec<String> = kept.into_iter().map(|(s, _)| s).collect();
        assert_eq!(slugs, ["plan-b"]);
    }

    // -- update / delete --

    #[test]
    fn update_plan_sets_title_and_body() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        let doc = update_plan(
            &mut store,
            "test",
            "plan-a",
            TitleUpdate::Set("Renamed".to_string()),
            BodyUpdate::Set("New body.\n".to_string()),
        )
        .unwrap();
        assert_eq!(doc.frontmatter.title, "Renamed");
        assert_eq!(doc.body, "New body.\n");
        // The slug is never renamed by a title change.
        assert_eq!(doc.frontmatter.plan, "plan-a");
    }

    #[test]
    fn update_plan_refuses_an_empty_body_clobber() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        let err = update_plan(
            &mut store,
            "test",
            "plan-a",
            TitleUpdate::Keep,
            BodyUpdate::Set(String::new()),
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::BodyClobberRefused)),
            "{err:?}"
        );
    }

    #[test]
    fn update_plan_clear_body_succeeds() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        let doc = update_plan(
            &mut store,
            "test",
            "plan-a",
            TitleUpdate::Keep,
            BodyUpdate::Clear,
        )
        .unwrap();
        assert!(doc.body.is_empty());
    }

    #[test]
    fn update_plan_unknown_slug_errors() {
        let mut store = setup_store();
        let err = update_plan(
            &mut store,
            "test",
            "nope",
            TitleUpdate::Keep,
            BodyUpdate::Keep,
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::PlanNotFound(_))),
            "{err:?}"
        );
    }

    #[test]
    fn delete_plan_removes_the_file() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        delete_plan(&mut store, "test", "plan-a").unwrap();
        assert!(!store.exists(&rdm_core::paths::plan_path("test", "plan-a")));
        assert!(matches!(
            delete_plan(&mut store, "test", "plan-a"),
            Err(Error::Core(CoreError::PlanNotFound(_)))
        ));
    }

    // -- the verdict-derived status --

    #[test]
    fn set_plan_status_never_downgrades_superseded() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        set_plan_status(&mut store, "test", "plan-a", PlanStatus::Superseded).unwrap();
        let doc = set_plan_status(&mut store, "test", "plan-a", PlanStatus::Approved).unwrap();
        assert_eq!(doc.frontmatter.status, PlanStatus::Superseded);
        // ...and the refusal is persisted, not merely returned.
        let loaded = rdm_core::io::load_plan(&store, "test", "plan-a").unwrap();
        assert_eq!(loaded.frontmatter.status, PlanStatus::Superseded);
    }

    #[test]
    fn set_plan_status_is_idempotent() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        set_plan_status(&mut store, "test", "plan-a", PlanStatus::Approved).unwrap();
        let doc = set_plan_status(&mut store, "test", "plan-a", PlanStatus::Approved).unwrap();
        assert_eq!(doc.frontmatter.status, PlanStatus::Approved);
    }

    #[test]
    fn set_plan_status_keeps_unknown_frontmatter() {
        const BLOCK: &str = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";
        let frontmatter_end = |content: &str| content[3..].find("\n---\n").unwrap() + 4;

        let mut store = setup_store();
        create(&mut store, "impl", task_ref()).unwrap();
        let path = rdm_core::paths::plan_path("test", "impl");
        let content = store.read(&path).unwrap();
        let end = frontmatter_end(&content);
        store
            .write(
                &path,
                format!("{}{BLOCK}{}", &content[..end], &content[end..]),
            )
            .unwrap();

        set_plan_status(&mut store, "test", "impl", PlanStatus::Approved).unwrap();

        let content = store.read(&path).unwrap();
        let frontmatter = &content[4..frontmatter_end(&content)];
        assert!(frontmatter.contains("status: approved\n"), "{frontmatter}");
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    }

    #[test]
    fn apply_verdict_maps_each_verdict_to_its_status() {
        let mut store = setup_store();
        create(&mut store, "plan-a", task_ref()).unwrap();
        let status = |store: &mut MemoryStore, verdict| {
            apply_verdict(store, "test", "plan-a", verdict)
                .unwrap()
                .frontmatter
                .status
        };
        assert_eq!(status(&mut store, PlanVerdict::Comment), PlanStatus::Draft);
        assert_eq!(
            status(&mut store, PlanVerdict::RequestChanges),
            PlanStatus::ChangesRequested
        );
        assert_eq!(
            status(&mut store, PlanVerdict::Approve),
            PlanStatus::Approved
        );
        assert_eq!(
            status(&mut store, PlanVerdict::Comment),
            PlanStatus::Approved
        );
        let err = apply_verdict(&mut store, "test", "gone", PlanVerdict::Approve).unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::PlanNotFound(ref slug)) if slug == "gone"),
            "{err:?}"
        );
    }
}
