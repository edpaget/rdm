//! Promoting a task to a roadmap, or consolidating it into one as a phase.
//!
//! The roadmaps extension owns the roadmap and phase these create, and
//! reaches the task only through the host: its fields through `task.get`
//! ([`PlanItems::task`]), and the consolidated task's write through
//! `task.fold-into` ([`PlanItems::fold_task_into`]). Promoting carries the
//! task's unknown frontmatter onto the new phase and deletes the task's
//! file, both kind-generically: the task's document is read and deleted at
//! the path the kind registry gives it, never through the task kind's typed
//! view.

use rdm_core::doc::Doc;
use rdm_core::document::{DeclaredKeys, Document, UnknownKeys};
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::kind::KindRegistry;
use rdm_core::model::{Phase, PhaseStatus, Roadmap};
use rdm_core::store::{RelPath, Store};
use rdm_extkit::items::{Calls, PlanItems, TaskRecord};

use crate::error::{Error, Result};

/// The task `slug`, read through `task.get`; a missing one is
/// [`CoreError::TaskNotFound`].
fn read_task<S: Store + Calls>(store: &mut S, project: &str, slug: &str) -> Result<TaskRecord> {
    PlanItems::new(&mut *store)
        .task(project, slug)?
        .ok_or_else(|| CoreError::TaskNotFound(slug.to_string()).into())
}

/// Where the task `slug`'s document lives, as the host's kind registry
/// places it.
fn task_path(kinds: &KindRegistry, project: &str, slug: &str) -> Result<RelPath> {
    let doc = ItemRef::Task {
        slug: slug.to_string(),
    }
    .doc_ref();
    kinds
        .doc_path(&doc, project)
        .ok_or_else(|| rdm_core::kind_links::missing(kinds, &doc).into())
}

/// Every frontmatter key the host's task kind declares, through its
/// [`declared_keys`](rdm_core::kind::KindHooks::declared_keys) hook: what
/// tells the task's own keys from the unknown ones promote carries onto the
/// phase. [`Error::TaskKeysUndeclared`] when the host does not know the
/// kind, or its task kind declares no keys.
fn task_keys(kinds: &KindRegistry) -> Result<&'static [&'static str]> {
    kinds
        .kind(rdm_core::vocabulary::TASK)
        .and_then(|kind| kind.hooks().declared_keys)
        .map(|keys| keys())
        .ok_or(Error::TaskKeysUndeclared)
}

/// The task's document, read raw at `path`.
fn read_doc(store: &impl Store, path: &RelPath) -> Result<Doc> {
    let content = store.read(path)?;
    Doc::parse(&content).map_err(|err| match CoreError::from(err) {
        CoreError::FrontmatterParse(problem) => {
            CoreError::FrontmatterParse(problem.in_document(path.as_str())).into()
        }
        other => other.into(),
    })
}

/// Promotes a task to a roadmap.
///
/// Creates a new roadmap directory, writes `roadmap.md` from task metadata,
/// creates phase 1 as `<task-slug>.md` from the task body, and removes the
/// original task file. The task's frontmatter keys neither a task nor a
/// phase declares move onto the phase.
///
/// # Errors
///
/// [`CoreError::TaskNotFound`] if the task doesn't exist,
/// [`CoreError::DuplicateSlug`] if the roadmap already exists,
/// what [`crate::ops::phase::validate_new_phase_slug`] refuses for the
/// task's slug (one holding a `/`, `roadmap`, a number, or a `phase-<n>-…`
/// slug) before anything is written,
/// [`CoreError::Io`] if file operations fail, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails —
/// among others when a task key the phase does not declare aliases an
/// anchor on one it does. Serialization fails before anything is written.
/// `task.get`'s error ([`Error::Host`]) when it fails for any reason but
/// the task's absence. [`Error::TaskKeysUndeclared`] before anything is
/// written when the host's task kind declares no frontmatter keys.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn promote_task<S: Store + Calls>(
    store: &mut S,
    project: &str,
    task_slug: &str,
    roadmap_slug: &str,
) -> Result<Document<Roadmap>> {
    let task = read_task(store, project, task_slug)?;
    let task_keys = task_keys(store.kinds())?;
    let task_path = task_path(store.kinds(), project, task_slug)?;
    let task_doc = read_doc(store, &task_path)?;

    let roadmap_file = rdm_core::paths::roadmap_path(project, roadmap_slug);
    if store.exists(&roadmap_file) {
        return Err(CoreError::DuplicateSlug(roadmap_slug.to_string()).into());
    }

    // The task's slug is the phase's: refused before anything is written.
    crate::ops::phase::validate_new_phase_slug(
        store.kinds(),
        store,
        project,
        roadmap_slug,
        task_slug,
    )?;
    let phase_slug = crate::ops::phase::phase_stem(task_slug);

    let mut roadmap_body = String::new();
    roadmap_body.push_str(&format!(
        "Promoted from task `{task_slug}` (priority: {}, created: {})",
        task.priority, task.created
    ));
    if let Some(ref tags) = task.tags {
        roadmap_body.push_str(&format!(", tags: {}", tags.join(", ")));
    }
    roadmap_body.push('\n');

    let roadmap_doc = Document {
        frontmatter: Roadmap {
            project: project.to_string(),
            roadmap: roadmap_slug.to_string(),
            title: task.title.clone(),
            phases: vec![phase_slug.clone()],
            dependencies: None,
            priority: None,
            tags: None,
        },
        body: roadmap_body,
        unknown: UnknownKeys::default(),
    };

    let phase_doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: task.title,
            status: PhaseStatus::NotStarted,
            tags: task.tags,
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
        body: task.body,
        // The phase succeeds the task, whose file is deleted below: its
        // unknown keys move onto the phase, but for any a phase declares.
        unknown: UnknownKeys::undeclared_in(task_doc.entries(), task_keys)
            .undeclared_by(Phase::declared_keys()),
    };

    // Both documents are rendered before either is written, so one that
    // cannot be — an unknown key aliasing an anchor the phase drops —
    // leaves the store as it was.
    let roadmap_content = roadmap_doc.render()?;
    let phase_content = phase_doc.render()?;
    rdm_core::io::ensure_links_min_rdm_version(store)?;
    store.write(&roadmap_file, roadmap_content)?;
    store.write(
        &rdm_core::paths::phase_path(project, roadmap_slug, &phase_slug),
        phase_content,
    )?;

    store.delete(&task_path)?;

    Ok(roadmap_doc)
}

/// Consolidates a task into an existing roadmap as a new trailing phase.
///
/// Unlike [`promote_task`] (which creates a brand-new 1:1 roadmap), this
/// folds a task into an already-existing roadmap: a new phase is appended
/// (auto-numbered after the roadmap's current last phase) carrying the
/// task's title, tags, and body — prefixed with a provenance line naming
/// the source task. The source task is **not** deleted; `task.fold-into`
/// marks it done with a pointer to the new phase, so it reads as "folded"
/// rather than abandoned and drops out of the active `task list`. That
/// write is the last one, so a failure there fails the whole call.
///
/// `body_override`, when `Some`, replaces the task's own body as the phase
/// content (still prefixed with the provenance line); when `None`, the
/// task's existing body is used.
///
/// A task can only be consolidated once: if it is already in a terminal
/// status, this returns [`Error::TaskAlreadyConsolidated`] before any phase
/// is created or the task is touched.
///
/// # Errors
///
/// [`CoreError::TaskNotFound`] if the task doesn't exist,
/// [`Error::TaskAlreadyConsolidated`] if the task is already `done` or
/// `wont-fix`,
/// [`CoreError::RoadmapNotFound`] if the target roadmap doesn't exist,
/// [`CoreError::DuplicateSlug`] if a phase with the task's slug already
/// exists in the roadmap, what
/// [`crate::ops::phase::validate_new_phase_slug`] refuses for the task's
/// slug (including a legacy `phase-<n>-<task-slug>` phase already claiming
/// it),
/// [`CoreError::Io`] if file operations fail, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails.
/// `task.get`'s or `task.fold-into`'s error ([`Error::Host`]) when it
/// fails for any reason but the task's absence.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn consolidate_task<S: Store + Calls>(
    store: &mut S,
    project: &str,
    task_slug: &str,
    roadmap_slug: &str,
    body_override: Option<&str>,
) -> Result<(Document<Phase>, TaskRecord)> {
    let task = read_task(store, project, task_slug)?;
    if task.lifecycle.is_terminal() {
        return Err(Error::TaskAlreadyConsolidated(task_slug.to_string()));
    }

    let source_body = body_override.unwrap_or(&task.body);
    let phase_body = format!("Consolidated from task `{task_slug}`.\n\n{source_body}");

    let kinds = store.kinds().clone();
    let phase_doc = crate::ops::phase::create_phase(
        &kinds,
        store,
        crate::ops::phase::CreatePhase {
            project,
            roadmap: roadmap_slug,
            slug: task_slug,
            title: &task.title,
            body: Some(&phase_body),
            tags: task.tags.clone(),
            ..Default::default()
        },
    )?;

    let stem = crate::ops::phase::phase_stem(task_slug);
    let task =
        PlanItems::new(&mut *store).fold_task_into(project, task_slug, roadmap_slug, &stem)?;

    Ok((phase_doc, task))
}
