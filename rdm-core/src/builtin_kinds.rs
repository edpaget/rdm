//! The kinds rdm itself stores, registered on the generic
//! [kind registry](crate::kind).
//!
//! Each kind of plan document — roadmap, phase, task, plan, review and run —
//! is declared here as a [`KindSpec`](crate::kind::KindSpec): where its files live (an `active`
//! layout, and for roadmaps and their phases an `archive` layout too), its
//! ID, its aliases, its presentation roles and its reference fields.
//! [`builtin`](crate::builtin_kinds::builtin) is the registry holding all
//! six.
//!
//! The phase kind declares two aliases on its `stem`: a phase number, which
//! stands for the phase whose `phase:` field holds it, and a legacy
//! `phase-<n>-<slug>` spelling, which stands for the phase stored under it,
//! else for the bare `<slug>` phase ([`legacy_phase_remainder`]), else for
//! itself. The legacy alias runs one way: `<slug>` never finds a
//! `phase-<n>-<slug>` file.
//!
//! A project is not a kind: it is the scope every layout binds as
//! `{project}`, and `project.md` and `rdm.toml` stay where
//! [`paths`](crate::paths) puts them.

use std::sync::LazyLock;

use crate::document::DeclaredKeys;
use crate::error::{Error, Result};
use crate::kernel::error::ViewError;
use crate::kind::DocRef;
use crate::kind::{
    Alias, AliasForm, Backlink, KindRegistry, KindSpec, Layout, Parts, ReferenceField, Roles,
};
use crate::kind_links::LinkHooks;
use crate::model::{Phase, Plan, Review, Roadmap, Run, Task};
use crate::store::RelPath;

/// The roadmap kind's name.
pub const ROADMAP: &str = "roadmap";
/// The phase kind's name.
pub const PHASE: &str = "phase";
/// The task kind's name.
pub const TASK: &str = "task";
/// The implementation-plan kind's name.
pub const PLAN: &str = "plan";
/// The review kind's name.
pub const REVIEW: &str = "review";
/// The run-record kind's name.
pub const RUN: &str = "run";

/// The `implements` reference field of plans and reviews, and the relation
/// its entries express.
pub const IMPLEMENTS: &str = "implements";

/// The name reserved for code-change review targets (`change/<sha>`): never
/// a kind, so never a link.
pub const CHANGE: &str = "change";

/// What [`CHANGE`] names, for a link that names it.
const CHANGE_NOTE: &str = "a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>";

/// Roadmap slugs reserved for rdm's own use — never a valid roadmap slug.
///
/// `task` is the `task/<slug>` item-reference prefix (`rdm worktree`,
/// `rdm review --on task/<slug>`); `plan` is the implementation-plan
/// reference kind (`rdm:plan/<slug>`, `rdm review --on plan/<slug>`); `src` is
/// the `rdm:src/` code-link and `rdm:src@<sha>` commit-link prefix; `change` is the code-change review-target kind
/// (`rdm review --on change/<sha>`), which is deliberately *not* a link kind
/// (see [`CHANGE`]). They are part of the roadmap kind's ID grammar, which
/// item-reference parsing and `rdm verify` read too; creating a roadmap
/// refuses them.
pub const RESERVED_ROADMAP_SLUGS: &[&str] = &["task", "plan", "src", "change"];

/// Whether `slug` is reserved and therefore invalid as a roadmap slug.
#[must_use]
pub fn is_reserved_roadmap_slug(slug: &str) -> bool {
    RESERVED_ROADMAP_SLUGS.contains(&slug)
}

/// The layout of every kind's live documents.
pub const ACTIVE: &str = "active";
/// The layout of archived roadmaps and their phases.
pub const ARCHIVE: &str = "archive";

/// Parses `text`, stored at `path`, as a document of `T`, the check alias
/// resolution runs on every document it reads. A refusal carries the
/// [`Error`](crate::error::Error) loading the document would raise.
fn view_check<T>(path: &RelPath, text: &str) -> std::result::Result<(), ViewError>
where
    T: for<'de> serde::Deserialize<'de> + DeclaredKeys,
{
    crate::io::parse_stored::<T>(path, text)
        .map(drop)
        .map_err(ViewError::new)
}

/// Parses `text`, stored at `path`, as a review and checks its stored
/// target identity: what loading a review checks.
fn review_check(path: &RelPath, text: &str) -> std::result::Result<(), ViewError> {
    review_identity(path, text).map_err(ViewError::new)
}

/// What [`review_check`] checks, raising the error loading the review would.
fn review_identity(path: &RelPath, text: &str) -> Result<()> {
    crate::io::parse_stored::<Review>(path, text)?
        .frontmatter
        .target
        .validate_stored_identity()
}

static ROADMAP_KIND: KindSpec = KindSpec {
    name: ROADMAP,
    id: "{roadmap}",
    layouts: &[
        Layout {
            name: ACTIVE,
            template: "projects/{project}/roadmaps/{roadmap}/roadmap.md",
        },
        Layout {
            name: ARCHIVE,
            template: "projects/{project}/archive/roadmaps/{roadmap}/roadmap.md",
        },
    ],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: None,
        searchable: true,
        ref_keys: &[],
        commit: None,
    },
    references: &[
        ReferenceField {
            field: "phases",
            rel: "contains",
            relative: "phase/{roadmap}/{value}",
            backlinks: Backlink::Hidden,
            link_floor: true,
        },
        ReferenceField {
            field: "dependencies",
            rel: "depends-on",
            relative: "roadmap/{value}",
            backlinks: Backlink::Hidden,
            link_floor: true,
        },
    ],
    view_check: Some(view_check::<Roadmap>),
    parts: None,
};

static PHASE_KIND: KindSpec = KindSpec {
    name: PHASE,
    id: "{roadmap}/{stem}",
    layouts: &[
        Layout {
            name: ACTIVE,
            template: "projects/{project}/roadmaps/{roadmap}/{stem}.md",
        },
        Layout {
            name: ARCHIVE,
            template: "projects/{project}/archive/roadmaps/{roadmap}/{stem}.md",
        },
    ],
    aliases: &[
        Alias {
            var: "stem",
            form: AliasForm::U32 { field: "phase" },
        },
        Alias {
            var: "stem",
            form: AliasForm::NumberedPrefix { prefix: "phase-" },
        },
    ],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
        ref_keys: &[],
        commit: Some("commit"),
    },
    references: &[],
    view_check: Some(view_check::<Phase>),
    parts: None,
};

static TASK_KIND: KindSpec = KindSpec {
    name: TASK,
    id: "{task}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/tasks/{task}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
        ref_keys: &["slug"],
        commit: Some("commit"),
    },
    references: &[],
    view_check: Some(view_check::<Task>),
    parts: None,
};

static PLAN_KIND: KindSpec = KindSpec {
    name: PLAN,
    id: "{plan}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/plans/{plan}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: false,
        ref_keys: &["slug"],
        commit: None,
    },
    references: &[
        ReferenceField {
            field: IMPLEMENTS,
            rel: IMPLEMENTS,
            relative: "{value}",
            backlinks: Backlink::Waypoint,
            link_floor: false,
        },
        ReferenceField {
            field: "supersedes",
            rel: "supersedes",
            relative: "{value}",
            backlinks: Backlink::Hidden,
            link_floor: false,
        },
    ],
    view_check: Some(view_check::<Plan>),
    parts: None,
};

static REVIEW_KIND: KindSpec = KindSpec {
    name: REVIEW,
    id: "{review}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/reviews/{review}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: Some("state"),
        searchable: true,
        ref_keys: &["id"],
        commit: None,
    },
    references: &[ReferenceField {
        field: IMPLEMENTS,
        rel: IMPLEMENTS,
        relative: "{value}",
        backlinks: Backlink::Onward,
        link_floor: false,
    }],
    view_check: Some(review_check),
    parts: Some(Parts {
        field: "comments",
        name: "comment",
        number: "id",
        body: "body",
    }),
};

static RUN_KIND: KindSpec = KindSpec {
    name: RUN,
    id: "{run}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/runs/{run}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: Some("status"),
        searchable: false,
        ref_keys: &[],
        commit: None,
    },
    references: &[],
    view_check: Some(view_check::<Run>),
    parts: None,
};

/// The link hooks of the builtin kinds (see [`crate::kind_links`]), read
/// through [`crate::kind_links::link_hooks`].
pub(crate) static LINK_HOOKS: &[(&str, LinkHooks)] = &[
    (
        ROADMAP,
        LinkHooks {
            commit_refs: None,
            missing: Some(roadmap_missing),
        },
    ),
    (
        PHASE,
        LinkHooks {
            commit_refs: None,
            missing: Some(phase_missing),
        },
    ),
    (
        TASK,
        LinkHooks {
            commit_refs: None,
            missing: Some(task_missing),
        },
    ),
    (
        PLAN,
        LinkHooks {
            commit_refs: None,
            missing: Some(plan_missing),
        },
    ),
    (
        REVIEW,
        LinkHooks {
            commit_refs: Some(review_field_commits),
            missing: Some(review_missing),
        },
    ),
];

/// A missing roadmap: what [`crate::io::load_roadmap`] raises.
fn roadmap_missing(doc: &DocRef) -> Error {
    Error::RoadmapNotFound(doc.id().to_string())
}

/// A missing phase: what [`crate::io::load_phase`] raises, naming its stem.
fn phase_missing(doc: &DocRef) -> Error {
    let stem = doc.id().rsplit_once('/').map_or(doc.id(), |(_, stem)| stem);
    Error::PhaseNotFound(stem.to_string())
}

/// A missing task: what [`crate::io::load_task`] raises.
fn task_missing(doc: &DocRef) -> Error {
    Error::TaskNotFound(doc.id().to_string())
}

/// A missing plan: what [`crate::io::load_plan`] raises.
fn plan_missing(doc: &DocRef) -> Error {
    Error::PlanNotFound(doc.id().to_string())
}

/// The review kind's [`CommitRefs`](crate::kind_links::CommitRefs) hook:
/// [`Review::commit_refs`](crate::model::Review::commit_refs) of the review
/// stored at `path` as `text`, each a
/// [`FieldCommit`](crate::kind_links::FieldCommit) on the comment carrying
/// it, or on the review itself.
///
/// # Errors
///
/// What loading the review would raise when its text does not parse.
fn review_field_commits(
    path: &RelPath,
    text: &str,
) -> crate::error::Result<Vec<crate::kind_links::FieldCommit>> {
    let review = crate::io::parse_stored::<crate::model::Review>(path, text)?.frontmatter;
    Ok(review
        .commit_refs()
        .into_iter()
        .map(|found| crate::kind_links::FieldCommit {
            field: found.field,
            part: found.comment,
            rev: found.rev,
        })
        .collect())
}

/// A missing review: what [`crate::io::load_review`] raises.
fn review_missing(doc: &DocRef) -> Error {
    Error::ReviewNotFound(doc.id().to_string())
}

static BUILTIN: LazyLock<KindRegistry> = LazyLock::new(|| {
    let mut registry = KindRegistry::new();
    for spec in [
        ROADMAP_KIND,
        PHASE_KIND,
        TASK_KIND,
        PLAN_KIND,
        REVIEW_KIND,
        RUN_KIND,
    ] {
        registry
            .register(spec)
            .expect("every builtin kind spec is well formed");
    }
    registry
        .reserve(CHANGE, CHANGE_NOTE)
        .expect("no builtin kind is named change");
    registry
});

/// The registry of the kinds rdm stores, built once per process, with
/// [`CHANGE`] reserved.
///
/// To register another kind alongside them, register it on a clone.
///
/// # Panics
///
/// Only if a builtin kind spec is malformed, which a unit test rules out.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::{ACTIVE, PHASE, builtin};
///
/// let path = builtin()
///     .path(PHASE, ACTIVE, &[("project", "p"), ("roadmap", "r"), ("stem", "phase-1-a")])
///     .unwrap();
/// assert_eq!(path.as_str(), "projects/p/roadmaps/r/phase-1-a.md");
/// assert_eq!(builtin().classify(path.as_str()).unwrap().label(), "phase/r/phase-1-a");
/// ```
#[must_use]
pub fn builtin() -> &'static KindRegistry {
    &BUILTIN
}

/// The `<slug>` a legacy `phase-<n>-<slug>` phase stem stands for, or `None`
/// when `stem` is not spelled that way: the remainder of the phase kind's
/// numbered-prefix alias ([`AliasForm::remainder`]), so nothing outside
/// the kind declaration spells the prefix.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::legacy_phase_remainder;
///
/// assert_eq!(legacy_phase_remainder("phase-3-ship"), Some("ship"));
/// assert_eq!(legacy_phase_remainder("ship"), None);
/// assert_eq!(legacy_phase_remainder("3"), None);
/// ```
#[must_use]
pub fn legacy_phase_remainder(stem: &str) -> Option<&str> {
    PHASE_KIND
        .aliases
        .iter()
        .find_map(|alias| alias.form.remainder(stem))
}

/// The form of the phase kind's `stem` alias `identifier` is spelled in —
/// [`AliasForm::U32`] for a phase number, which stands for the phase whose
/// `phase:` field holds it, [`AliasForm::NumberedPrefix`] for a legacy
/// `phase-<n>-<slug>` stem — or `None` for an identifier that stands for
/// itself. The one reading of which alias a phase identifier is in, so
/// nothing outside the kind declaration asks the phase kind for its `stem`
/// alias.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::phase_stem_alias_form;
/// use rdm_core::kind::AliasForm;
///
/// assert!(matches!(phase_stem_alias_form("3"), Some(AliasForm::U32 { .. })));
/// assert!(matches!(
///     phase_stem_alias_form("phase-3-ship"),
///     Some(AliasForm::NumberedPrefix { .. })
/// ));
/// assert_eq!(phase_stem_alias_form("ship"), None);
/// ```
#[must_use]
pub fn phase_stem_alias_form(identifier: &str) -> Option<AliasForm> {
    builtin()
        .kind(PHASE)
        .and_then(|kind| kind.alias_for("stem", identifier))
        .map(|alias| alias.form)
}

/// Task documents written straight through the task kind's typed view, for
/// tests whose subject is not a task operation.
#[cfg(test)]
pub(crate) mod task_seed_support {
    use crate::document::{Document, UnknownKeys};
    use crate::error::Result;
    use crate::model::{Priority, Task, TaskStatus};
    use crate::store::Store;

    /// A task [`seed_task`] writes. `priority` defaults to medium, `tags` to
    /// none and `body` to empty.
    #[derive(Debug, Clone)]
    pub(crate) struct SeedTask<'a> {
        /// Project the task belongs to.
        pub(crate) project: &'a str,
        /// Slug (file name) of the task.
        pub(crate) slug: &'a str,
        /// Human-readable title.
        pub(crate) title: &'a str,
        /// Priority level.
        pub(crate) priority: Priority,
        /// Tags, normalized on write.
        pub(crate) tags: Option<Vec<String>>,
        /// Markdown body; `None` is empty.
        pub(crate) body: Option<&'a str>,
    }

    impl Default for SeedTask<'_> {
        fn default() -> Self {
            SeedTask {
                project: "",
                slug: "",
                title: "",
                priority: Priority::Medium,
                tags: None,
                body: None,
            }
        }
    }

    /// Writes `req` as an open task created today.
    pub(crate) fn seed_task(store: &mut impl Store, req: SeedTask<'_>) -> Result<Document<Task>> {
        let doc = Document {
            frontmatter: Task {
                project: req.project.to_string(),
                title: req.title.to_string(),
                status: TaskStatus::Open,
                priority: req.priority,
                created: chrono::Local::now().date_naive(),
                tags: crate::tags::normalize_optional_tags(req.tags),
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: req.body.unwrap_or_default().to_string(),
            unknown: UnknownKeys::default(),
        };
        crate::io::write_task(store, req.project, req.slug, &doc)?;
        Ok(doc)
    }

    /// Moves task `slug` of `project` to `status`, stamping `completed`
    /// today on a terminal status and clearing it otherwise.
    pub(crate) fn set_task_status(
        store: &mut impl Store,
        project: &str,
        slug: &str,
        status: TaskStatus,
    ) -> Result<Document<Task>> {
        let mut doc = crate::io::load_task(store, project, slug)?;
        doc.frontmatter.status = status;
        doc.frontmatter.completed = status
            .is_terminal()
            .then(|| chrono::Local::now().date_naive());
        crate::io::write_task(store, project, slug, &doc)?;
        Ok(doc)
    }
}

/// Roadmaps and phases written straight through their kinds' typed view,
/// for tests whose subject is not a roadmap or phase operation (the same
/// helpers `rdm_extkit::test_support::seed` offers other crates).
#[cfg(test)]
pub(crate) mod roadmap_seed_support {
    use crate::document::{Document, UnknownKeys};
    use crate::error::Result;
    use crate::model::{Difficulty, ModelTier, Phase, PhaseStatus, Priority, Roadmap};
    use crate::store::Store;

    /// A roadmap [`seed_roadmap`] writes; every optional field defaults to
    /// none and `body` to empty.
    #[derive(Debug, Clone, Default)]
    pub(crate) struct SeedRoadmap<'a> {
        /// Project the roadmap belongs to.
        pub(crate) project: &'a str,
        /// Slug (directory name) of the roadmap.
        pub(crate) slug: &'a str,
        /// Human-readable title.
        pub(crate) title: &'a str,
        /// Markdown body; `None` is empty.
        pub(crate) body: Option<&'a str>,
        /// Priority level.
        pub(crate) priority: Option<Priority>,
        /// Tags, normalized on write.
        pub(crate) tags: Option<Vec<String>>,
    }

    /// Writes `req` as a roadmap with no phases and no dependencies.
    ///
    /// # Errors
    ///
    /// The write's error.
    pub(crate) fn seed_roadmap(
        store: &mut impl Store,
        req: SeedRoadmap<'_>,
    ) -> Result<Document<Roadmap>> {
        let doc = Document {
            frontmatter: Roadmap {
                project: req.project.to_string(),
                roadmap: req.slug.to_string(),
                title: req.title.to_string(),
                phases: Vec::new(),
                dependencies: None,
                priority: req.priority,
                tags: crate::tags::normalize_optional_tags(req.tags),
            },
            body: req.body.unwrap_or_default().to_string(),
            unknown: UnknownKeys::default(),
        };
        crate::io::write_roadmap(store, req.project, req.slug, &doc)?;
        Ok(doc)
    }

    /// A phase [`seed_phase`] writes, `not-started`; every optional field
    /// defaults to none and `body` to empty.
    #[derive(Debug, Clone, Default)]
    pub(crate) struct SeedPhase<'a> {
        /// Project the phase's roadmap belongs to.
        pub(crate) project: &'a str,
        /// Roadmap the phase belongs to.
        pub(crate) roadmap: &'a str,
        /// Slug suffix of the phase's stem (`phase-<number>-<slug>`).
        pub(crate) slug: &'a str,
        /// Human-readable title.
        pub(crate) title: &'a str,
        /// The phase number; `None` is one past the roadmap's last phase.
        pub(crate) number: Option<u32>,
        /// Markdown body; `None` is empty.
        pub(crate) body: Option<&'a str>,
        /// Tags, normalized on write.
        pub(crate) tags: Option<Vec<String>>,
        /// Difficulty estimate.
        pub(crate) difficulty: Option<Difficulty>,
        /// Model-tier estimate.
        pub(crate) model: Option<ModelTier>,
    }

    /// Writes `req` as a phase, and appends its stem to its roadmap's phase
    /// list.
    ///
    /// # Errors
    ///
    /// [`crate::error::Error::RoadmapNotFound`] if the roadmap does not exist, or the
    /// write's error.
    pub(crate) fn seed_phase(
        store: &mut impl Store,
        req: SeedPhase<'_>,
    ) -> Result<Document<Phase>> {
        seed_phase_as(store, req, |number, slug| format!("phase-{number}-{slug}"))
    }

    /// As [`seed_phase`], but the phase's stem is its bare slug.
    pub(crate) fn seed_bare_phase(
        store: &mut impl Store,
        req: SeedPhase<'_>,
    ) -> Result<Document<Phase>> {
        seed_phase_as(store, req, |_, slug| slug.to_string())
    }

    /// Writes `req` as a phase under the stem `stem` makes of its number
    /// and slug.
    fn seed_phase_as(
        store: &mut impl Store,
        req: SeedPhase<'_>,
        stem: impl FnOnce(u32, &str) -> String,
    ) -> Result<Document<Phase>> {
        let mut roadmap = crate::io::load_roadmap(store, req.project, req.roadmap)?;
        let number = match req.number {
            Some(number) => number,
            None => crate::io::list_phases(store, req.project, req.roadmap)?
                .last()
                .map_or(1, |(_, doc)| doc.frontmatter.phase + 1),
        };
        let stem = stem(number, req.slug);
        let doc = Document {
            frontmatter: Phase {
                phase: number,
                title: req.title.to_string(),
                status: PhaseStatus::NotStarted,
                tags: crate::tags::normalize_optional_tags(req.tags),
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: req.difficulty,
                model: req.model,
                blocked_reason: None,
                gate_override: None,
            },
            body: req.body.unwrap_or_default().to_string(),
            unknown: UnknownKeys::default(),
        };
        crate::io::write_phase(store, req.project, req.roadmap, &stem, &doc)?;
        roadmap.frontmatter.phases.push(stem);
        crate::io::write_roadmap(store, req.project, req.roadmap, &roadmap)?;
        Ok(doc)
    }

    /// Rewrites phase `stem` of `roadmap` with `edit` applied to it.
    ///
    /// # Errors
    ///
    /// [`crate::error::Error::PhaseNotFound`] if the phase does not exist, or the write's
    /// error.
    pub(crate) fn edit_phase(
        store: &mut impl Store,
        project: &str,
        roadmap: &str,
        stem: &str,
        edit: impl FnOnce(&mut Document<Phase>),
    ) -> Result<Document<Phase>> {
        let mut doc = crate::io::load_phase(store, project, roadmap, stem)?;
        edit(&mut doc);
        crate::io::write_phase(store, project, roadmap, stem, &doc)?;
        Ok(doc)
    }
}

/// A store holding a document of every kind rdm writes, for tests that walk
/// every stored document.
#[cfg(test)]
pub(crate) mod every_kind_support {
    use chrono::{TimeZone, Utc};

    use super::roadmap_seed_support::{
        SeedPhase, SeedRoadmap, edit_phase, seed_phase, seed_roadmap,
    };
    use super::task_seed_support::{SeedTask, seed_task};
    use crate::document::{Document, UnknownKeys};
    use crate::model::{ReviewTarget, Run, RunDriver, RunStatus, RunTarget, RunUnit, Verdict};
    use crate::store::{MemoryStore, Store};

    use super::{ACTIVE, RUN, builtin};

    /// The minted ids of the documents [`store_with_every_kind`] writes.
    pub(crate) struct Ids {
        /// The review's id.
        pub(crate) review: String,
        /// The run's id.
        pub(crate) run: String,
    }

    /// Writes draft plan `slug` of `project` as the plan kind's typed view,
    /// dated 2026-09-24: the plan operations live in the plans extension,
    /// outside this crate.
    pub(crate) fn write_plan(
        store: &mut MemoryStore,
        project: &str,
        slug: &str,
        title: &str,
        implements: crate::item_ref::ItemRef,
        supersedes: Option<crate::item_ref::ItemRef>,
        body: &str,
    ) {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 24).unwrap();
        crate::io::write_plan(
            store,
            project,
            slug,
            &Document {
                frontmatter: crate::model::Plan {
                    project: project.to_string(),
                    plan: slug.to_string(),
                    title: title.to_string(),
                    implements,
                    supersedes,
                    status: crate::model::PlanStatus::Draft,
                    created: day,
                    updated: day,
                },
                body: body.to_string(),
                unknown: crate::document::UnknownKeys::default(),
            },
        )
        .unwrap();
    }

    /// A store holding project `p`; roadmap `live` with phase
    /// `phase-1-first`; roadmap `old`, with the same phase, archived; task
    /// `fix-it`; plan `fix-it-plan`; a submitted review with a comment; and
    /// a run with an ended unit.
    pub(crate) fn store_with_every_kind() -> (MemoryStore, Ids) {
        use crate::ops::project;

        let mut store = MemoryStore::new();
        project::create_project(&mut store, "p", "P").unwrap();
        for slug in ["live", "old"] {
            seed_roadmap(
                &mut store,
                SeedRoadmap {
                    project: "p",
                    slug,
                    title: "A roadmap",
                    body: Some("Summary.\n"),
                    tags: Some(vec!["x".to_string()]),
                    ..Default::default()
                },
            )
            .unwrap();
            seed_phase(
                &mut store,
                SeedPhase {
                    project: "p",
                    roadmap: slug,
                    slug: "first",
                    title: "First",
                    number: Some(1),
                    body: Some("## Context\n\nDetails.\n"),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        edit_phase(&mut store, "p", "live", "phase-1-first", |doc| {
            doc.frontmatter.blocked_reason = Some("waiting on\nanother team\n".to_string());
        })
        .unwrap();
        let mut fix_it = seed_task(
            &mut store,
            SeedTask {
                project: "p",
                slug: "fix-it",
                title: "Fix it: now",
                body: Some("Details.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        fix_it.frontmatter.close_reason = Some("done\nhere".to_string());
        crate::io::write_task(&mut store, "p", "fix-it", &fix_it).unwrap();
        // A plan is written as its kind's typed view: the plan operations
        // live in the plans extension, outside this crate.
        write_plan(
            &mut store,
            "p",
            "fix-it-plan",
            "Plan",
            crate::item_ref::ItemRef::Task {
                slug: "fix-it".to_string(),
            },
            None,
            "## Approach\n\nSteps.\n",
        );
        // A review is written as its kind's typed view: the review
        // operations live in the reviews extension, outside this crate.
        let review_id = "2026-09-24-1529-c3d4".to_string();
        let written_at = Utc.with_ymd_and_hms(2026, 9, 24, 15, 29, 0).unwrap();
        let review = Document {
            frontmatter: crate::model::Review {
                id: review_id.clone(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(crate::item_ref::ItemRef::Task {
                    slug: "fix-it".to_string(),
                }),
                state: crate::model::ReviewState::Submitted,
                verdict: Some(Verdict::Comment),
                created: written_at,
                submitted: Some(written_at),
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                comments: vec![crate::model::ReviewComment {
                    id: 1,
                    doc: None,
                    status: crate::model::ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: None,
                    anchor_state: Some(crate::model::AnchorState::WholeDocument),
                    intended_path: None,
                    document: None,
                    body: "Line one.\nLine two.\n".to_string(),
                    reply: None,
                }],
            },
            body: "Summary.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(&mut store, "p", &review_id, &review).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 9, 24, 15, 30, 12).unwrap();
        // A run record is written as its kind's typed view: the run
        // operations live in the runs extension, outside this crate.
        let run_id = "2026-09-24-1530-a1b2".to_string();
        let run = Document {
            frontmatter: Run {
                id: run_id.clone(),
                project: "p".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("live".to_string()),
                session_uuid: None,
                args: Some("live".to_string()),
                status: RunStatus::Open,
                started: now,
                ended: None,
                stop_reason: None,
                units: vec![RunUnit {
                    unit: "phase-1-first".to_string(),
                    attempt: 1,
                    started: now,
                    ended: Some(now),
                    outcome: Some("reviewed\nwith notes".to_string()),
                    rounds: Vec::new(),
                }],
            },
            body: String::new(),
            unknown: UnknownKeys::default(),
        };
        let run_path = builtin()
            .path(RUN, ACTIVE, &[("project", "p"), ("run", &run_id)])
            .unwrap();
        store.write(&run_path, run.render().unwrap()).unwrap();
        for doc in [
            crate::kind::DocRef::new(super::PHASE, "old/phase-1-first"),
            crate::kind::DocRef::new(super::ROADMAP, "old"),
        ] {
            crate::kernel::relocate::relocate(builtin(), &mut store, "p", &doc, super::ARCHIVE)
                .unwrap();
        }

        (
            store,
            Ids {
                review: review_id,
                run: run_id,
            },
        )
    }
}

/// Every document rdm writes, of every kind, renders back from a
/// [`Doc`](crate::doc::Doc) byte for byte.
#[cfg(test)]
mod doc_round_trip {
    use std::collections::BTreeSet;

    use super::every_kind_support::store_with_every_kind;
    use crate::doc::Doc;
    use crate::document::unknown_keys_support::{BLOCK, CANONICAL, with_unknown_keys};
    use crate::store::{DirEntryKind, MemoryStore, RelPath, Store};

    /// `content` read into a [`Doc`] and rendered back.
    fn round_trip(content: &str) -> String {
        Doc::parse(content)
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
            .render()
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
    }

    /// Every file under `dir` in `store`, recursively.
    fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<RelPath>) {
        for entry in store.list(dir).unwrap() {
            let path = RelPath::new(&format!("{}/{}", dir.as_str(), entry.name)).unwrap();
            match entry.kind {
                DirEntryKind::Dir => files_under(store, &path, files),
                DirEntryKind::File => files.push(path),
            }
        }
    }

    /// The kind of plan document stored at `path`, as the kind registry
    /// classifies it: a project's `project.md` is the scope, not a kind.
    fn kind_of(path: &str) -> String {
        if path == crate::paths::project_md_path("p").as_str() {
            return "project".to_string();
        }
        let Some(at) = crate::builtin_kinds::builtin().classify(path) else {
            return "other".to_string();
        };
        if at.layout() == crate::builtin_kinds::ARCHIVE {
            format!("archived {}", at.kind())
        } else {
            at.kind().to_string()
        }
    }

    #[test]
    fn every_document_rdm_writes_renders_back_byte_for_byte() {
        let (store, _) = store_with_every_kind();

        let mut files = Vec::new();
        files_under(&store, &RelPath::new("projects").unwrap(), &mut files);
        let mut kinds = BTreeSet::new();
        for path in files.iter().filter(|path| path.as_str().ends_with(".md")) {
            let content = store.read(path).unwrap();
            assert_eq!(round_trip(&content), content, "{}", path.as_str());
            kinds.insert(kind_of(path.as_str()));
        }
        let expected: BTreeSet<String> = [
            "project",
            "roadmap",
            "phase",
            "task",
            "plan",
            "review",
            "run",
            "archived roadmap",
            "archived phase",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(kinds, expected);
    }

    #[test]
    fn the_canonical_document_of_every_kind_renders_back_byte_for_byte() {
        for (kind, content) in CANONICAL {
            assert_eq!(&round_trip(content), content, "{kind}");
            let with_block = with_unknown_keys(content);
            assert!(with_block.contains(BLOCK), "{kind}");
            assert_eq!(
                round_trip(&with_block),
                with_block,
                "{kind} with unknown keys"
            );
        }
    }

    #[test]
    fn every_unknown_spelling_renders_back_byte_for_byte() {
        let task = CANONICAL
            .iter()
            .find(|(kind, _)| *kind == "task")
            .map(|(_, content)| *content)
            .unwrap();
        let close = task[3..].find("\n---\n").unwrap() + 4;
        for block in [
            "ver: 1.10\n",
            "sci: 1e3\n",
            "sha_like: 0123456\n",
            "flag: yes\n",
            "when: 2026-03-14\n",
            "dq: \"quoted: string\"\n",
            "sq: 'it''s quoted'\n",
            "pair: [x, y]\n",
            "meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n",
            // A repeated key, a merge key, an anchor and an alias to it,
            // and an empty value.
            "dup: 1\n<<: {x: 1}\ndup: 2\n",
            "base: &b [p, q]\ncopy: *b\n",
            "empty:\n",
            // A block scalar last, running into the closing delimiter, and
            // followed by the empty line rdm writes after one.
            "note: |\n  two\n  lines\n",
            "note: |-\n  two\n  lines\n",
            "note: |\n  two\n  lines\n\n",
            "note: |+\n  two\n  lines\n\n\n",
        ] {
            let content = format!("{}{block}{}", &task[..close], &task[close..]);
            assert_eq!(round_trip(&content), content, "{block:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::every_kind_support::store_with_every_kind;
    use super::*;
    use crate::store::{DirEntryKind, MemoryStore, Store};

    /// Every file under `dir` in `store`, recursively.
    fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<String>) {
        for entry in store.list(dir).unwrap() {
            let path = dir.join(&entry.name).unwrap();
            match entry.kind {
                DirEntryKind::Dir => files_under(store, &path, files),
                DirEntryKind::File => files.push(path.as_str().to_string()),
            }
        }
    }

    #[test]
    fn every_builtin_name_constant_is_registered() {
        let names: Vec<&str> = builtin().kinds().map(|kind| kind.name()).collect();
        assert_eq!(names, [ROADMAP, PHASE, TASK, PLAN, REVIEW, RUN]);
        for kind in builtin().kinds() {
            let layouts: Vec<&str> = kind.layouts().iter().map(|l| l.name).collect();
            let expected: &[&str] = if matches!(kind.name(), ROADMAP | PHASE) {
                &[ACTIVE, ARCHIVE]
            } else {
                &[ACTIVE]
            };
            assert_eq!(layouts, expected, "{}", kind.name());
        }
    }

    #[test]
    fn every_builtin_kind_registers_with_its_parts() {
        for kind in builtin().kinds() {
            let expected = (kind.name() == REVIEW).then_some(Parts {
                field: "comments",
                name: "comment",
                number: "id",
                body: "body",
            });
            assert_eq!(kind.parts().copied(), expected, "{}", kind.name());
        }
        for name in [PLAN, REVIEW] {
            let implements = builtin().kind(name).unwrap().reference(IMPLEMENTS).unwrap();
            assert_eq!(implements.rel, IMPLEMENTS, "{name}");
        }
    }

    #[test]
    fn builtin_paths_round_trip_through_classify() {
        let values = [
            ("project", "p"),
            ("roadmap", "r"),
            ("stem", "phase-1-a"),
            ("task", "t"),
            ("plan", "pl"),
            ("review", "2026-07-01-1430-a1b2"),
            ("run", "2026-09-24-1530-a1b2"),
        ];
        for kind in builtin().kinds() {
            for layout in kind.layouts() {
                let path = builtin()
                    .path(kind.name(), layout.name, &values)
                    .unwrap_or_else(|| panic!("{} {}", kind.name(), layout.name));
                let at = builtin().classify(path.as_str()).unwrap();
                assert_eq!(at.kind(), kind.name(), "{path}");
                assert_eq!(at.layout(), layout.name, "{path}");
                for (var, value) in at.bindings() {
                    assert_eq!(Some(value.as_str()), values_of(&values, var), "{path}");
                }
            }
        }
    }

    fn values_of<'a>(values: &[(&str, &'a str)], var: &str) -> Option<&'a str> {
        values.iter().find(|(k, _)| *k == var).map(|(_, v)| *v)
    }

    #[test]
    fn every_document_rdm_writes_is_enumerated_through_a_registered_kind() {
        let (store, ids_written) = store_with_every_kind();
        let p = [("project", "p")];
        let labels = |kind: &str, layout: &str, bound: &[(&str, &str)]| -> Vec<String> {
            builtin()
                .enumerate(&store, kind, Some(layout), bound)
                .unwrap()
                .into_iter()
                .map(|found| found.at.label())
                .collect()
        };
        let live = [("project", "p"), ("roadmap", "live")];
        let old = [("project", "p"), ("roadmap", "old")];
        assert_eq!(labels(ROADMAP, ACTIVE, &p), ["roadmap/live"]);
        assert_eq!(labels(ROADMAP, ARCHIVE, &p), ["roadmap/old"]);
        assert_eq!(labels(PHASE, ACTIVE, &live), ["phase/live/phase-1-first"]);
        assert_eq!(labels(PHASE, ARCHIVE, &old), ["phase/old/phase-1-first"]);
        assert_eq!(labels(TASK, ACTIVE, &p), ["task/fix-it"]);
        assert_eq!(labels(PLAN, ACTIVE, &p), ["plan/fix-it-plan"]);
        assert_eq!(
            labels(REVIEW, ACTIVE, &p),
            [format!("review/{}", ids_written.review)]
        );
        assert_eq!(
            labels(RUN, ACTIVE, &p),
            [format!("run/{}", ids_written.run)]
        );

        // Together the kinds account for every document but `project.md`.
        let mut enumerated = BTreeSet::new();
        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                assert!(enumerated.insert(found.path.as_str().to_string()));
            }
        }
        let mut written = Vec::new();
        files_under(&store, &RelPath::new("projects").unwrap(), &mut written);
        let written: BTreeSet<String> = written
            .into_iter()
            .filter(|path| path.ends_with(".md") && path != "projects/p/project.md")
            .collect();
        assert_eq!(enumerated, written);

        // The typed lists return the same documents.
        let roadmaps = |docs: Vec<crate::document::Document<crate::model::Roadmap>>| {
            docs.into_iter()
                .map(|doc| doc.frontmatter.roadmap)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            roadmaps(crate::io::list_roadmaps(&store, "p").unwrap()),
            ["live"]
        );
        assert_eq!(
            roadmaps(crate::io::list_archived_roadmaps(&store, "p").unwrap()),
            ["old"]
        );
        assert_eq!(
            ids(crate::io::list_phases(&store, "p", "live").unwrap()),
            ["phase-1-first"]
        );
        assert_eq!(
            ids(crate::io::list_archived_phases(&store, "p", "old").unwrap()),
            ["phase-1-first"]
        );
        assert_eq!(ids(crate::io::list_tasks(&store, "p").unwrap()), ["fix-it"]);
        assert_eq!(
            ids(crate::io::list_plans(&store, "p").unwrap()),
            ["fix-it-plan"]
        );
        assert_eq!(
            ids(crate::io::list_reviews(&store, "p").unwrap()),
            [ids_written.review]
        );
    }

    /// The ids of a typed list.
    fn ids<T>(list: Vec<(String, T)>) -> Vec<String> {
        list.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn every_builtin_document_classifies_to_a_doc_ref_its_kind_accepts() {
        let (store, _) = store_with_every_kind();
        let mut seen = 0;
        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                let at = &found.at;
                let doc = at.doc_ref();
                assert_eq!(builtin().doc_ref(at.kind(), at.id()), Some(doc.clone()));
                if at.layout() == kind.layouts()[0].name {
                    let project = at.var("project").unwrap();
                    assert_eq!(builtin().doc_path(&doc, project), Some(found.path.clone()));
                }
                seen += 1;
            }
        }
        assert!(seen >= 8, "{seen}");
    }

    #[test]
    fn change_is_reserved_and_never_a_kind() {
        assert!(builtin().kind(CHANGE).is_none());
        assert_eq!(builtin().reserved(CHANGE), Some(CHANGE_NOTE));
    }

    #[test]
    fn declared_reference_fields_expand_bare_entries() {
        let roadmap = builtin().kind(ROADMAP).unwrap();
        let r = [("roadmap", "auth")];
        assert_eq!(
            roadmap
                .reference("phases")
                .unwrap()
                .relative_ref(&r, "phase-1-a")
                .as_deref(),
            Some("phase/auth/phase-1-a")
        );
        assert_eq!(roadmap.reference("phases").unwrap().rel, "contains");
        assert_eq!(
            roadmap
                .reference("dependencies")
                .unwrap()
                .relative_ref(&r, "beta")
                .as_deref(),
            Some("roadmap/beta")
        );
        for kind in [PLAN, REVIEW] {
            let implements = builtin().kind(kind).unwrap().reference("implements");
            assert_eq!(
                implements.unwrap().relative_ref(&[], "task/fix").as_deref(),
                Some("task/fix"),
                "{kind}"
            );
        }
        assert!(
            builtin()
                .kind(REVIEW)
                .unwrap()
                .reference("target")
                .is_none()
        );
    }

    #[test]
    fn the_phase_aliases_are_a_number_and_a_legacy_stem() {
        for value in ["1", "+2", "0"] {
            assert_eq!(
                phase_stem_alias_form(value),
                Some(AliasForm::U32 { field: "phase" }),
                "{value}"
            );
        }
        for value in ["phase-1-a", "phase-10-a-b"] {
            assert_eq!(
                phase_stem_alias_form(value),
                Some(AliasForm::NumberedPrefix { prefix: "phase-" }),
                "{value}"
            );
        }
        for value in ["4294967296", "-1", "", "a", "phase-1-", "phase-x-a"] {
            assert_eq!(phase_stem_alias_form(value), None, "{value}");
        }
    }

    // --- Tags on every builtin kind ---

    use crate::doc::Doc;
    use crate::document::Document;
    use crate::tags;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    /// `text`, a stored document of `kind`, read through the kind's typed
    /// view and rendered back.
    fn typed_round_trip(kind: &str, text: &str) -> String {
        fn through<T>(text: &str) -> String
        where
            T: for<'de> serde::Deserialize<'de> + DeclaredKeys + serde::Serialize,
        {
            Document::<T>::parse(text)
                .unwrap_or_else(|err| panic!("{err}\n{text}"))
                .render()
                .unwrap()
        }
        match kind {
            ROADMAP => through::<Roadmap>(text),
            PHASE => through::<Phase>(text),
            TASK => through::<Task>(text),
            PLAN => through::<Plan>(text),
            REVIEW => through::<Review>(text),
            RUN => through::<Run>(text),
            other => panic!("not a builtin kind: {other}"),
        }
    }

    /// Writes tags `k, x` on every stored document of every builtin kind, in
    /// every layout, returning how many documents of each kind it wrote.
    fn tag_every_document(store: &mut MemoryStore) -> Vec<(&'static str, usize)> {
        let mut written = Vec::new();
        for kind in builtin().kinds() {
            let found = builtin().enumerate(store, kind.name(), None, &[]).unwrap();
            for doc in &found {
                let mut parsed = Doc::parse(&store.read(&doc.path).unwrap()).unwrap();
                tags::write(&mut parsed, Some(strings(&["k", "x"]))).unwrap();
                store.write(&doc.path, parsed.render().unwrap()).unwrap();
            }
            written.push((kind.name(), found.len()));
        }
        written
    }

    #[test]
    fn every_builtin_kind_accepts_and_preserves_tags() {
        let (mut store, _) = store_with_every_kind();
        let written = tag_every_document(&mut store);
        assert!(written.iter().all(|(_, n)| *n > 0), "{written:?}");

        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                let text = store.read(&found.path).unwrap();
                let label = found.path.as_str();
                // (a) The kind's typed view accepts it.
                kind.view_check().unwrap()(&found.path, &text)
                    .unwrap_or_else(|err| panic!("{label}: {err}"));
                // (b) The kernel reads the tags back.
                assert_eq!(
                    tags::read(&Doc::parse(&text).unwrap()).unwrap(),
                    Some(strings(&["k", "x"])),
                    "{label}"
                );
                // (c) A typed rewrite keeps them, with the same value.
                let rewritten = typed_round_trip(kind.name(), &text);
                assert_eq!(
                    tags::read(&Doc::parse(&rewritten).unwrap()).unwrap(),
                    Some(strings(&["k", "x"])),
                    "{label}:\n{rewritten}"
                );
            }
        }
    }

    #[test]
    fn kernel_tags_read_as_the_typed_views_read_them() {
        use crate::document::unknown_keys_support::CANONICAL;

        for kind in [ROADMAP, PHASE, TASK] {
            let canonical = CANONICAL
                .iter()
                .find(|(name, _)| *name == kind)
                .map(|(_, content)| *content)
                .unwrap();
            let mut untagged = Doc::parse(canonical).unwrap();
            tags::write(&mut untagged, None).unwrap();
            let untagged = untagged.render().unwrap();
            let close = untagged[3..].find("\n---\n").unwrap() + 4;
            for spelling in [
                "tags: [a, b]\n",
                "tags:\n- a\n- b\n",
                "tags:\n  - Bug\n  - bug\n  - Bug\n",
                "tags: []\n",
                "tags: ~\n",
                "",
                "base: &b [p, q]\ntags: *b\n",
            ] {
                let text = format!("{}{spelling}{}", &untagged[..close], &untagged[close..]);
                let kernel = tags::read(&Doc::parse(&text).unwrap()).unwrap();
                let typed = match kind {
                    ROADMAP => Document::<Roadmap>::parse(&text).unwrap().frontmatter.tags,
                    PHASE => Document::<Phase>::parse(&text).unwrap().frontmatter.tags,
                    _ => Document::<Task>::parse(&text).unwrap().frontmatter.tags,
                };
                assert_eq!(kernel, typed, "{kind} {spelling:?}");
            }
        }
    }

    #[test]
    fn kernel_tag_write_is_byte_identical_to_a_typed_write() {
        use crate::ops::TagsUpdate;

        let (mut store, _) = store_with_every_kind();
        let raw = || strings(&[" k", "x", "k", ""]);
        let set = |store: &mut MemoryStore, kind: &str, update: TagsUpdate| match kind {
            ROADMAP => {
                let mut doc = crate::io::load_roadmap(store, "p", "live").unwrap();
                update.apply(&mut doc.frontmatter.tags);
                crate::io::write_roadmap(store, "p", "live", &doc).unwrap();
            }
            PHASE => {
                let mut doc = crate::io::load_phase(store, "p", "live", "phase-1-first").unwrap();
                update.apply(&mut doc.frontmatter.tags);
                crate::io::write_phase(store, "p", "live", "phase-1-first", &doc).unwrap();
            }
            _ => {
                let mut doc = crate::io::load_task(store, "p", "fix-it").unwrap();
                update.apply(&mut doc.frontmatter.tags);
                crate::io::write_task(store, "p", "fix-it", &doc).unwrap();
            }
        };
        for (kind, path) in [
            (ROADMAP, "projects/p/roadmaps/live/roadmap.md"),
            (PHASE, "projects/p/roadmaps/live/phase-1-first.md"),
            (TASK, "projects/p/tasks/fix-it.md"),
        ] {
            let path = RelPath::new(path).unwrap();
            // Over a document carrying tags, the entry is rewritten in place:
            // byte for byte what the typed write gives.
            set(&mut store, kind, TagsUpdate::Set(strings(&["old"])));
            let mut kernel = Doc::parse(&store.read(&path).unwrap()).unwrap();
            tags::write(&mut kernel, Some(raw())).unwrap();
            set(&mut store, kind, TagsUpdate::Set(raw()));
            let typed = store.read(&path).unwrap();
            assert_eq!(kernel.render().unwrap(), typed, "{kind}");

            // Over one without, the entry is appended after the last; read
            // back and rewritten through the typed view, it is the same
            // document (key order carries no meaning).
            set(&mut store, kind, TagsUpdate::Clear);
            let mut kernel = Doc::parse(&store.read(&path).unwrap()).unwrap();
            tags::write(&mut kernel, Some(raw())).unwrap();
            assert_eq!(
                typed_round_trip(kind, &kernel.render().unwrap()),
                typed,
                "{kind}"
            );
        }
    }

    #[test]
    fn list_filters_every_builtin_kind_by_tags() {
        let (mut store, ids) = store_with_every_kind();
        let required = strings(&["k"]);
        assert!(
            tags::list(builtin(), &store, "p", &[], &required)
                .unwrap()
                .is_empty()
        );

        tag_every_document(&mut store);
        let listed: Vec<String> = tags::list(builtin(), &store, "p", &[], &required)
            .unwrap()
            .into_iter()
            .map(|tagged| tagged.doc.label())
            .collect();
        assert_eq!(
            listed,
            [
                "roadmap/live".to_string(),
                "phase/live/phase-1-first".to_string(),
                "task/fix-it".to_string(),
                "plan/fix-it-plan".to_string(),
                format!("review/{}", ids.review),
                format!("run/{}", ids.run),
            ]
        );
        assert!(
            tags::list(
                builtin(),
                &store,
                "p",
                &[PLAN, REVIEW, RUN],
                &strings(&["k", "nope"])
            )
            .unwrap()
            .is_empty()
        );
    }
}
