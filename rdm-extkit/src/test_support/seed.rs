//! Roadmaps, phases and tasks written straight to the store, for tests
//! whose subject is not a roadmap, phase or task operation: those
//! operations live in the roadmaps and tasks extensions, which no other
//! extension depends on. Roadmaps and phases are written through their
//! kinds' typed view (`rdm_core::io`); a task is written as the text the
//! task kind's file format holds, through no typed view.

use rdm_core::document::{Document, UnknownKeys};
use rdm_core::error::Result;
use rdm_core::model::{Difficulty, ModelTier, Phase, PhaseStatus, Priority, Roadmap};
use rdm_core::store::{RelPath, Store};

/// A task [`seed_task`] writes. `priority` defaults to medium, `tags` and
/// `close_reason` to none and `body` to empty.
#[derive(Debug, Clone)]
pub struct SeedTask<'a> {
    /// Project the task belongs to.
    pub project: &'a str,
    /// Slug (file name) of the task.
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// Priority level.
    pub priority: Priority,
    /// Tags, normalized on write.
    pub tags: Option<Vec<String>>,
    /// Markdown body; `None` is empty.
    pub body: Option<&'a str>,
    /// Why the task was closed, if it was.
    pub close_reason: Option<&'a str>,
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
            close_reason: None,
        }
    }
}

/// A seeded task's frontmatter, in the order the task file format writes
/// its keys.
#[derive(serde::Serialize)]
struct SeededTask<'a> {
    project: &'a str,
    title: &'a str,
    status: &'a str,
    priority: Priority,
    created: chrono::NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    close_reason: Option<&'a str>,
}

/// Writes `req` as an open task created today, at
/// `projects/<project>/tasks/<slug>.md`, as the text the tasks extension
/// writes for it, and returns the path.
///
/// # Errors
///
/// [`rdm_core::error::Error::InvalidPath`] for a slug that names no file,
/// [`rdm_core::error::Error::FrontmatterParse`] if the frontmatter cannot be
/// written, or the write's error.
pub fn seed_task(store: &mut impl Store, req: SeedTask<'_>) -> Result<RelPath> {
    let frontmatter = SeededTask {
        project: req.project,
        title: req.title,
        status: "open",
        priority: req.priority,
        created: chrono::Local::now().date_naive(),
        tags: rdm_core::tags::normalize_optional_tags(req.tags),
        close_reason: req.close_reason,
    };
    let entries = rdm_core::kernel::frontmatter::serialized_entries(&frontmatter)
        .map_err(rdm_core::error::Error::FrontmatterParse)?;
    let doc = rdm_core::doc::Doc::from_parts(entries, req.body.unwrap_or_default().to_string());
    let path = RelPath::new(&format!("projects/{}/tasks/{}.md", req.project, req.slug))?;
    store.write(&path, doc.render()?)?;
    Ok(path)
}

/// Moves task `slug` of `project`, at the path `kinds` places it, to
/// `status`, stamping `completed` today on a status whose stage the task
/// kind declares terminal and clearing it otherwise. The file is edited in
/// place, as the tasks extension writes it.
///
/// # Errors
///
/// [`rdm_core::error::Error::DocumentNotFound`] if the task does not exist,
/// or the read's, the parse's or the write's error.
pub fn set_task_status(
    store: &mut impl rdm_core::store::Store,
    kinds: &rdm_core::kind::KindRegistry,
    project: &str,
    slug: &str,
    status: &str,
) -> rdm_core::error::Result<()> {
    let terminal =
        super::task_stage(kinds, status).is_some_and(rdm_core::kind::Lifecycle::is_terminal);
    let completed =
        terminal.then(|| serde_json::json!(chrono::Local::now().date_naive().to_string()));
    super::rewrite_task(
        store,
        kinds,
        project,
        slug,
        &[
            ("status", Some(serde_json::json!(status))),
            ("completed", completed),
        ],
        None,
    )?
    .map(drop)
    .ok_or_else(|| rdm_core::error::Error::DocumentNotFound(format!("task/{slug}")))
}

/// A roadmap [`seed_roadmap`] writes; every optional field defaults to
/// none and `body` to empty.
#[derive(Debug, Clone, Default)]
pub struct SeedRoadmap<'a> {
    /// Project the roadmap belongs to.
    pub project: &'a str,
    /// Slug (directory name) of the roadmap.
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// Markdown body; `None` is empty.
    pub body: Option<&'a str>,
    /// Priority level.
    pub priority: Option<Priority>,
    /// Tags, normalized on write.
    pub tags: Option<Vec<String>>,
}

/// Writes `req` as a roadmap with no phases and no dependencies.
///
/// # Errors
///
/// The write's error.
pub fn seed_roadmap(store: &mut impl Store, req: SeedRoadmap<'_>) -> Result<Document<Roadmap>> {
    let doc = Document {
        frontmatter: Roadmap {
            project: req.project.to_string(),
            roadmap: req.slug.to_string(),
            title: req.title.to_string(),
            phases: Vec::new(),
            dependencies: None,
            priority: req.priority,
            tags: rdm_core::tags::normalize_optional_tags(req.tags),
        },
        body: req.body.unwrap_or_default().to_string(),
        unknown: UnknownKeys::default(),
    };
    rdm_core::io::write_roadmap(store, req.project, req.slug, &doc)?;
    Ok(doc)
}

/// A phase [`seed_phase`] writes, `not-started`; every optional field
/// defaults to none and `body` to empty.
#[derive(Debug, Clone, Default)]
pub struct SeedPhase<'a> {
    /// Project the phase's roadmap belongs to.
    pub project: &'a str,
    /// Roadmap the phase belongs to.
    pub roadmap: &'a str,
    /// Slug suffix of the phase's stem (`phase-<number>-<slug>`).
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// The phase number; `None` is one past the roadmap's last phase.
    pub number: Option<u32>,
    /// Markdown body; `None` is empty.
    pub body: Option<&'a str>,
    /// Tags, normalized on write.
    pub tags: Option<Vec<String>>,
    /// Difficulty estimate.
    pub difficulty: Option<Difficulty>,
    /// Model-tier estimate.
    pub model: Option<ModelTier>,
}

/// Writes `req` as a phase under its legacy stem `phase-<number>-<slug>`,
/// the way an existing plan repo holds it, and appends the stem to its
/// roadmap's phase list.
///
/// # Errors
///
/// [`rdm_core::error::Error::RoadmapNotFound`] if the roadmap does not exist, or the
/// write's error.
pub fn seed_phase(store: &mut impl Store, req: SeedPhase<'_>) -> Result<Document<Phase>> {
    seed_phase_as(store, req, legacy_stem)
}

/// The legacy stem `phase-<number>-<slug>` an existing plan repo stores a
/// phase under, and [`seed_phase`] writes.
#[must_use]
pub fn legacy_stem(number: u32, slug: &str) -> String {
    format!("phase-{number}-{slug}")
}

/// As [`seed_phase`], but under the bare stem `<slug>`, the way a newly
/// created phase is stored.
///
/// # Errors
///
/// As [`seed_phase`].
pub fn seed_bare_phase(store: &mut impl Store, req: SeedPhase<'_>) -> Result<Document<Phase>> {
    seed_phase_as(store, req, |_, slug| slug.to_string())
}

/// Writes `req` as a phase under the stem `stem` makes of its number and
/// slug.
fn seed_phase_as(
    store: &mut impl Store,
    req: SeedPhase<'_>,
    stem: impl FnOnce(u32, &str) -> String,
) -> Result<Document<Phase>> {
    let mut roadmap = rdm_core::io::load_roadmap(store, req.project, req.roadmap)?;
    let number = match req.number {
        Some(number) => number,
        None => rdm_core::io::list_phases(store, req.project, req.roadmap)?
            .last()
            .map_or(1, |(_, doc)| doc.frontmatter.phase + 1),
    };
    let stem = stem(number, req.slug);
    let doc = Document {
        frontmatter: Phase {
            phase: number,
            title: req.title.to_string(),
            status: PhaseStatus::NotStarted,
            tags: rdm_core::tags::normalize_optional_tags(req.tags),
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
    rdm_core::io::write_phase(store, req.project, req.roadmap, &stem, &doc)?;
    roadmap.frontmatter.phases.push(stem);
    rdm_core::io::write_roadmap(store, req.project, req.roadmap, &roadmap)?;
    Ok(doc)
}

/// Rewrites phase `stem` of `roadmap` with `edit` applied to it.
///
/// # Errors
///
/// [`rdm_core::error::Error::PhaseNotFound`] if the phase does not exist, or the write's
/// error.
pub fn edit_phase(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    stem: &str,
    edit: impl FnOnce(&mut Document<Phase>),
) -> Result<Document<Phase>> {
    let mut doc = rdm_core::io::load_phase(store, project, roadmap, stem)?;
    edit(&mut doc);
    rdm_core::io::write_phase(store, project, roadmap, stem, &doc)?;
    Ok(doc)
}

/// Moves phase `stem` of `roadmap` to `status`, stamping `completed` today
/// on a terminal status and clearing it (and `commit`) otherwise.
///
/// # Errors
///
/// As [`edit_phase`].
pub fn set_phase_status(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    stem: &str,
    status: PhaseStatus,
) -> Result<Document<Phase>> {
    edit_phase(store, project, roadmap, stem, |doc| {
        let phase = &mut doc.frontmatter;
        phase.status = status;
        if status.is_terminal() {
            phase.completed = Some(chrono::Local::now().date_naive());
        } else {
            phase.completed = None;
            phase.commit = None;
        }
    })
}
