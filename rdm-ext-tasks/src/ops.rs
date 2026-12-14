//! Task operations: create, update (with the transition stamping), close
//! reasons, merge, promote and consolidate, and the list filter.
//!
//! These moved here from `rdm_core::ops::task`. They read and write the
//! task kind through `rdm-core`'s typed view (`rdm_core::io::{load_task,
//! write_task, list_tasks}`), which stays in core with the kind's
//! declaration.

use std::fmt;
use std::str::FromStr;

use chrono::Local;

use rdm_core::document::{DeclaredKeys, Document};
use rdm_core::error::Error as CoreError;
use rdm_core::model::{ParseError, Phase, PhaseStatus, Priority, Roadmap, Task, TaskStatus};
use rdm_core::ops::update::{
    BodyUpdate, GateOverrideUpdate, ReasonUpdate, TagsUpdate, TitleUpdate,
};
use rdm_core::store::Store;

use crate::error::{Error, Result};

/// Filter value for task list status filtering.
///
/// Wraps the special `"all"` keyword alongside real [`TaskStatus`] values,
/// giving clap proper validation without a raw `String`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatusFilter {
    /// Show tasks of all statuses.
    All,
    /// Show tasks matching this specific status.
    Status(TaskStatus),
}

impl fmt::Display for TaskStatusFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TaskStatusFilter::All => write!(f, "all"),
            TaskStatusFilter::Status(s) => write!(f, "{s}"),
        }
    }
}

impl FromStr for TaskStatusFilter {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "all" => Ok(TaskStatusFilter::All),
            other => other.parse::<TaskStatus>().map(TaskStatusFilter::Status),
        }
    }
}

/// Returns `true` for the "active work" group: `InProgress`,
/// `NeedsReview`, or `Reviewed`.
///
/// These are the tasks someone has started and not yet landed — the set
/// `rdm tree --active` and `rdm task list --active` show. Mirrors
/// [`PhaseStatus::is_active`].
#[must_use]
pub fn is_active(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::InProgress | TaskStatus::NeedsReview | TaskStatus::Reviewed
    )
}

/// The `started_head` recorded on task `slug`, if any: what a status write
/// passes to `rdm_extkit::status::prepare_write` as the recorded value.
///
/// A task that cannot be read records nothing here; the write that follows
/// reports why.
#[must_use]
pub fn recorded_started_head(store: &impl Store, project: &str, slug: &str) -> Option<String> {
    rdm_core::io::load_task(store, project, slug)
        .ok()
        .and_then(|doc| doc.frontmatter.started_head)
}

/// Criteria for filtering a list of tasks.
///
/// Each field narrows the result set independently; a task is kept only if it
/// satisfies all populated criteria. The default value (all fields empty) keeps
/// every non-terminal task (open, in-progress, needs-review, reviewed, or
/// blocked) of any priority and tags.
#[derive(Debug, Clone, Default)]
pub struct TaskFilter {
    /// Status criterion. `None` keeps every non-terminal task (open,
    /// in-progress, needs-review, reviewed, or blocked; the default);
    /// `Some(All)` keeps any status; `Some(Status(s))` keeps only tasks with
    /// exactly status `s`. Ignored when [`Self::active`] is set.
    pub status: Option<TaskStatusFilter>,
    /// Priority criterion. `None` keeps tasks of any priority; `Some(p)` keeps
    /// only tasks with exactly priority `p`.
    pub priority: Option<Priority>,
    /// Tag criterion. Empty keeps tasks regardless of tags; otherwise a task is
    /// kept only if it carries **all** of these tags (logical AND).
    pub tags: Vec<String>,
    /// Keep only the "active work" group — tasks whose status
    /// [`is_active`] (in-progress,
    /// needs-review, or reviewed). Takes the place of [`Self::status`].
    pub active: bool,
}

/// Returns whether `task` satisfies every populated criterion in `filter`.
///
/// Status semantics match the CLI's `task list`: `filter.active` keeps the
/// "active work" group (in-progress, needs-review, or reviewed); otherwise
/// `filter.status` of `None` keeps every non-terminal task (open, in-progress,
/// needs-review, reviewed, or blocked), `Some(All)` keeps any status, and
/// `Some(Status(s))` keeps an exact match. Priority of
/// `None` matches any. Tags are matched as a logical AND — every tag in
/// `filter.tags` must be present on the task (an empty list imposes no tag constraint).
pub fn task_matches(task: &Task, filter: &TaskFilter) -> bool {
    let status_ok = if filter.active {
        is_active(task.status)
    } else {
        match filter.status {
            Some(TaskStatusFilter::All) => true,
            Some(TaskStatusFilter::Status(s)) => task.status == s,
            None => !task.status.is_terminal(),
        }
    };
    let priority_ok = filter.priority.is_none_or(|p| task.priority == p);
    let tags_ok = rdm_core::tags::matches_all_tags(task.tags.as_deref(), &filter.tags);
    status_ok && priority_ok && tags_ok
}

/// Filters `tasks` to those satisfying `filter`, preserving order.
///
/// An owned convenience wrapper over [`task_matches`] for callers that hold a
/// `Vec` of `(slug, Document<Task>)` pairs (e.g. [`list_tasks`](rdm_core::io::list_tasks) output).
pub fn filter_tasks(
    tasks: Vec<(String, Document<Task>)>,
    filter: &TaskFilter,
) -> Vec<(String, Document<Task>)> {
    tasks
        .into_iter()
        .filter(|(_, doc)| task_matches(&doc.frontmatter, filter))
        .collect()
}

/// Request describing a new task to create.
///
/// Only `project`, `slug`, and `title` are required for a minimal task; the
/// remaining fields default via [`Default`]. The default `priority` is
/// [`Priority::Medium`], matching the conventional mid-priority for new work, so
/// callers can write `CreateTask { project, slug, title, ..Default::default() }`.
#[derive(Debug, Clone)]
pub struct CreateTask<'a> {
    /// Project the task belongs to.
    pub project: &'a str,
    /// Slug (file name) for the new task.
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// Priority level. Required; defaults to [`Priority::Medium`].
    pub priority: Priority,
    /// Optional tags for categorization. Normalized with
    /// [`rdm_core::tags::normalize_tags`] (trimmed, empties dropped, de-duplicated);
    /// a list that normalizes to empty is stored as no tags.
    pub tags: Option<Vec<String>>,
    /// Markdown body below the frontmatter. `None` yields an empty body.
    pub body: Option<&'a str>,
}

impl Default for CreateTask<'_> {
    fn default() -> Self {
        CreateTask {
            project: "",
            slug: "",
            title: "",
            priority: Priority::Medium,
            tags: None,
            body: None,
        }
    }
}

/// Creates a new task within a project.
///
/// See [`CreateTask`] for the field semantics: `body` of `None` yields an empty
/// body and `priority` defaults to [`Priority::Medium`].
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`CoreError::DuplicateSlug`] if a task with the same slug already exists,
/// [`CoreError::Io`] if file creation fails, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails.
pub fn create_task(store: &mut impl Store, req: CreateTask<'_>) -> Result<Document<Task>> {
    let CreateTask {
        project,
        slug,
        title,
        priority,
        tags,
        body,
    } = req;
    let tags = rdm_core::tags::normalize_optional_tags(tags);
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let path = rdm_core::paths::task_path(project, slug);
    if store.exists(&path) {
        return Err(CoreError::DuplicateSlug(slug.to_string()).into());
    }

    let doc = Document {
        frontmatter: Task {
            project: project.to_string(),
            title: title.to_string(),
            status: TaskStatus::Open,
            priority,
            created: Local::now().date_naive(),
            tags,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(store, project, slug, &doc)?;
    Ok(doc)
}

/// Updates a task's status, priority, tags, and/or body.
///
/// `status`/`priority` of `None` and `tags`/`body` of `Keep` leave those
/// fields unchanged; otherwise see [`TagsUpdate`] and [`BodyUpdate`]. A task's
/// priority is required, so it is set-or-keep (`Option<Priority>`) rather than
/// clearable.
///
/// Setting a terminal status ([`TaskStatus::is_terminal`], i.e. `Done` or
/// `WontFix`) stamps `completed` with today's date and stores the optional
/// `commit` SHA. Re-setting the same terminal status preserves the existing
/// `completed` date and only updates `commit` if a new value is provided.
/// Transitioning to a non-terminal status clears both `completed` and `commit`.
///
/// The `review_sha` parameter stamps the source-repo HEAD SHA that produced
/// the item. When `status` transitions to [`TaskStatus::NeedsReview`], the
/// provided `review_sha` is stored on the task; any other status change clears
/// it to `None`; when `status` is `None`, the existing `review_sha` is
/// preserved.
/// The `review_branch` parameter mirrors `review_sha`: the branch name of the
/// checkout that produced the review, stamped and cleared in lockstep so
/// `review pending` can scope by branch identity.
/// Re-applying [`TaskStatus::NeedsReview`] while the task is already in that
/// status re-stamps `review_sha`/`review_branch` to the newly provided values
/// (rather than preserving the existing ones the way `status: None` does) —
/// this is the refresh path `rdm review restamp` uses to keep a stamp from
/// going stale after a commit is amended or rebased mid-review.
///
/// The `started_head` parameter is **write-once** and independent of
/// `status`: a `Some` value is recorded when the task has no `started_head`
/// yet, or rejected with [`CoreError::StartHeadAlreadyRecorded`] when one is
/// already recorded — the CLI's `--start-commit` flag, which may be passed
/// alone or combined with any `--status` transition. No status transition
/// records this field on its own; `started_head: None` always leaves the
/// existing value untouched. See [`rdm_core::model::Task::started_head`].
///
/// A [`TitleUpdate::Set`] renames the task in place — the `slug` that
/// identifies it is never changed; [`TitleUpdate::Keep`] leaves it unchanged.
///
/// # Errors
///
/// Returns [`CoreError::TaskNotFound`] if the task file doesn't exist,
/// [`CoreError::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an empty or
/// whitespace-only value,
/// [`CoreError::BodyClobberRefused`] if `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set)
/// over a non-empty body (use [`BodyUpdate::Clear`] to confirm),
/// [`CoreError::StartHeadAlreadyRecorded`] if `started_head` is `Some` and the
/// task already has a recorded value,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// existing task file has invalid frontmatter.
#[allow(clippy::too_many_arguments)]
pub fn update_task(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    status: Option<TaskStatus>,
    priority: Option<Priority>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
) -> Result<Document<Task>> {
    update_task_inner(
        store,
        project,
        slug,
        status,
        priority,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        title,
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
}

/// [`update_task`], applying the `reviewed` gate's decision in the same
/// write.
///
/// The task-side sibling of
/// [`update_phase_with_gate_override`](rdm_core::ops::phase::update_phase_with_gate_override);
/// see it for what `gate_override` is, why the ungated primitive stays
/// unchecked and why exactly one store write happens per call.
///
/// # Errors
///
/// Everything [`update_task`] returns.
#[allow(clippy::too_many_arguments)]
pub fn update_task_with_gate_override(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    status: Option<TaskStatus>,
    priority: Option<Priority>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<Document<Task>> {
    update_task_inner(
        store,
        project,
        slug,
        status,
        priority,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        title,
        gate_override,
    )
}

/// The shared body of [`update_task`] and [`update_task_with_gate_override`]:
/// exactly one load and one write.
#[allow(clippy::too_many_arguments)]
fn update_task_inner(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    status: Option<TaskStatus>,
    priority: Option<Priority>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<Document<Task>> {
    let path = rdm_core::paths::task_path(project, slug);
    if !store.exists(&path) {
        return Err(CoreError::TaskNotFound(slug.to_string()).into());
    }

    let mut doc = rdm_core::io::load_task(store, project, slug)?;
    title.apply(&mut doc.frontmatter.title)?;
    // Stamp/clear the recorded gate override in lockstep with the status, so
    // an override authorizes exactly the `reviewed` write it was made for.
    gate_override.apply(
        &mut doc.frontmatter.gate_override,
        status.is_some(),
        status == Some(TaskStatus::Reviewed),
    );
    if let Some(status) = status {
        if status.is_terminal() && doc.frontmatter.status == status {
            // Already at this terminal state: only update commit if a new one
            // is provided, preserving the existing completed date.
            if let Some(sha) = commit {
                doc.frontmatter.commit = Some(sha);
            }
        } else {
            doc.frontmatter.status = status;
            if status.is_terminal() {
                doc.frontmatter.completed = Some(Local::now().date_naive());
                doc.frontmatter.commit = commit;
            } else {
                doc.frontmatter.completed = None;
                doc.frontmatter.commit = None;
            }
            // Stamp the source-repo SHA on entry to needs-review; clear it on
            // any other transition so a stale discriminator never lingers.
            if status == TaskStatus::NeedsReview {
                doc.frontmatter.review_sha = review_sha;
                doc.frontmatter.review_branch = review_branch;
            } else {
                doc.frontmatter.review_sha = None;
                doc.frontmatter.review_branch = None;
            }
        }
    }
    // Write-once, independent of `status`: a `Some` value is recorded only
    // if the task has no `started_head` yet — an accidental second
    // `--start-commit` is a real error, not a silent no-op, since it would
    // otherwise look like it succeeded while leaving the original (correct)
    // value in place. `None` never touches an existing value.
    if let Some(head) = started_head {
        if let Some(existing) = doc.frontmatter.started_head.clone() {
            return Err(CoreError::StartHeadAlreadyRecorded { existing }.into());
        }
        doc.frontmatter.started_head = Some(head);
    }
    if let Some(p) = priority {
        doc.frontmatter.priority = p;
    }
    tags.apply(&mut doc.frontmatter.tags);
    body.apply(&mut doc.body)?;
    rdm_core::io::write_task(store, project, slug, &doc)?;
    Ok(doc)
}

/// Promotes a task to a roadmap.
///
/// Creates a new roadmap directory, writes `roadmap.md` from task metadata,
/// creates `phase-1-*.md` from the task body, and removes the original task file.
///
/// # Errors
///
/// Returns [`CoreError::TaskNotFound`] if the task doesn't exist,
/// [`CoreError::DuplicateSlug`] if the roadmap already exists,
/// [`CoreError::Io`] if file operations fail, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails — among
/// others when a task key the phase does not declare aliases an anchor on
/// one it does. Serialization fails before anything is written.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn promote_task(
    store: &mut impl Store,
    project: &str,
    task_slug: &str,
    roadmap_slug: &str,
) -> Result<Document<Roadmap>> {
    let task_path = rdm_core::paths::task_path(project, task_slug);
    if !store.exists(&task_path) {
        return Err(CoreError::TaskNotFound(task_slug.to_string()).into());
    }

    let task_doc = rdm_core::io::load_task(store, project, task_slug)?;

    let roadmap_file = rdm_core::paths::roadmap_path(project, roadmap_slug);
    if store.exists(&roadmap_file) {
        return Err(CoreError::DuplicateSlug(roadmap_slug.to_string()).into());
    }

    let phase_slug = rdm_core::model::phase_stem(1, task_slug);

    let mut roadmap_body = String::new();
    roadmap_body.push_str(&format!(
        "Promoted from task `{task_slug}` (priority: {}, created: {})",
        task_doc.frontmatter.priority, task_doc.frontmatter.created
    ));
    if let Some(ref tags) = task_doc.frontmatter.tags {
        roadmap_body.push_str(&format!(", tags: {}", tags.join(", ")));
    }
    roadmap_body.push('\n');

    let roadmap_doc = Document {
        frontmatter: Roadmap {
            project: project.to_string(),
            roadmap: roadmap_slug.to_string(),
            title: task_doc.frontmatter.title.clone(),
            phases: vec![phase_slug.clone()],
            dependencies: None,
            priority: None,
            tags: None,
        },
        body: roadmap_body,
        unknown: rdm_core::document::UnknownKeys::default(),
    };

    let phase_doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: task_doc.frontmatter.title,
            status: PhaseStatus::NotStarted,
            tags: task_doc.frontmatter.tags.clone(),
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
        body: task_doc.body,
        // The phase succeeds the task, whose file is deleted below: its
        // unknown keys move onto the phase, but for any a phase declares.
        unknown: task_doc.unknown.undeclared_by(Phase::declared_keys()),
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
/// Unlike [`promote_task`] (which creates a brand-new 1:1 roadmap), this folds
/// a task into an already-existing roadmap: a new phase is appended (auto-
/// numbered after the roadmap's current last phase) carrying the task's title,
/// tags, and body — prefixed with a provenance line naming the source task —
/// via [`rdm_core::ops::phase::create_phase`]. The source task is **not** deleted;
/// instead it is marked [`TaskStatus::Done`] and its body gets a pointer note
/// naming the roadmap and the new phase stem, so it reads as "folded" rather
/// than abandoned and drops out of the active `task list`.
///
/// `body_override`, when `Some`, replaces the task's own body as the phase
/// content (still prefixed with the provenance line); when `None`, the task's
/// existing body is used.
///
/// A task can only be consolidated once: if it is already in a terminal
/// status ([`TaskStatus::is_terminal`]), this returns
/// [`Error::TaskAlreadyConsolidated`] before any phase is created or the task
/// is touched, so a rejected call never leaves partial mutation behind.
///
/// # Errors
///
/// Returns [`CoreError::TaskNotFound`] if the task doesn't exist,
/// [`Error::TaskAlreadyConsolidated`] if the task is already `Done` or
/// `WontFix`,
/// [`CoreError::RoadmapNotFound`] if the target roadmap doesn't exist,
/// [`CoreError::DuplicateSlug`] if a phase with the task's slug already exists in
/// the roadmap,
/// [`CoreError::Io`] if file operations fail, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn consolidate_task_into_roadmap(
    store: &mut impl Store,
    project: &str,
    task_slug: &str,
    roadmap_slug: &str,
    body_override: Option<&str>,
) -> Result<(Document<Phase>, Document<Task>)> {
    let task_path = rdm_core::paths::task_path(project, task_slug);
    if !store.exists(&task_path) {
        return Err(CoreError::TaskNotFound(task_slug.to_string()).into());
    }

    let task_doc = rdm_core::io::load_task(store, project, task_slug)?;
    if task_doc.frontmatter.status.is_terminal() {
        return Err(Error::TaskAlreadyConsolidated(task_slug.to_string()));
    }

    let source_body = body_override.unwrap_or(&task_doc.body);
    let phase_body = format!("Consolidated from task `{task_slug}`.\n\n{source_body}");

    let phase_doc = rdm_core::ops::phase::create_phase(
        store,
        rdm_core::ops::phase::CreatePhase {
            project,
            roadmap: roadmap_slug,
            slug: task_slug,
            title: &task_doc.frontmatter.title,
            body: Some(&phase_body),
            tags: task_doc.frontmatter.tags.clone(),
            ..Default::default()
        },
    )?;

    let phase_stem = rdm_core::model::phase_stem(phase_doc.frontmatter.phase, task_slug);
    let pointer_body = format!(
        "{}\n\nConsolidated into roadmap `{roadmap_slug}` as `{phase_stem}`.",
        task_doc.body
    );

    // Deliberately UNGATED: writes `Done`, which the `reviewed` gate never
    // guards, and is a core-internal consolidation rather than a user-supplied
    // status.
    let updated_task = update_task(
        store,
        project,
        task_slug,
        Some(TaskStatus::Done),
        None,
        TagsUpdate::Keep,
        BodyUpdate::Set(pointer_body),
        None,
        None,
        None,
        None,
        TitleUpdate::Keep,
    )?;

    Ok((phase_doc, updated_task))
}

/// Sets (or clears) a task's close reason — the retire/supersede note recorded
/// when a task is closed.
///
/// Kept separate from [`update_task`] (like [`set_phase_blocked_reason`]) so the
/// status/priority/tags/body signature stays untouched. The reason follows the
/// keep/set/clear protocol via [`ReasonUpdate`]: it is preserved across status
/// transitions unless explicitly cleared, so reopening a retired task never
/// loses the record of why it was closed. This function does not itself change
/// the task status — callers set the status via [`update_task`] and record the
/// reason here in the same mutation.
///
/// [`set_phase_blocked_reason`]: rdm_core::ops::phase::set_phase_blocked_reason
///
/// # Errors
///
/// Returns [`CoreError::TaskNotFound`] if the task file doesn't exist,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the existing
/// task file has invalid frontmatter.
pub fn set_task_close_reason(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    reason: ReasonUpdate,
) -> Result<Document<Task>> {
    let path = rdm_core::paths::task_path(project, slug);
    if !store.exists(&path) {
        return Err(CoreError::TaskNotFound(slug.to_string()).into());
    }

    let mut doc = rdm_core::io::load_task(store, project, slug)?;
    reason.apply(&mut doc.frontmatter.close_reason);
    rdm_core::io::write_task(store, project, slug, &doc)?;
    Ok(doc)
}

/// Merges one or more source tasks into a survivor task, then retires the
/// sources with a superseded-by pointer.
///
/// This folds duplicate work items into a single canonical task: the survivor
/// unions in each source's tags, gains an attributed copy of each source body
/// under a `## Merged from task <slug>` heading (in `--from` order), and each
/// source is closed [`TaskStatus::WontFix`] with its `close_reason` set to the
/// machine string `superseded by task/<survivor>` and a
/// `Superseded by task <survivor>.` note appended to its body.
///
/// The operation validates before mutating (like
/// [`consolidate_task_into_roadmap`]): sources are de-duplicated preserving
/// first-seen order, and the survivor plus every source must exist before any
/// write happens, so a rejected call never leaves partial mutation behind.
///
/// It is idempotent. A source that is already terminal **and** already carries
/// `close_reason == "superseded by task/<survivor>"` is skipped entirely — no
/// tag re-union, no survivor body re-append, no re-close — so re-running the
/// same merge is a no-op. A source superseded by a *different* survivor is not
/// skipped: it is merged and re-closed with the new pointer.
///
/// Returns the updated survivor document and the closed source documents (only
/// those actually folded this call, in encounter order).
///
/// # Errors
///
/// Returns [`Error::TaskMergeNoSources`] if `sources` is empty (after dedupe),
/// [`Error::TaskMergeIntoSelf`] if `survivor` appears among `sources`,
/// [`CoreError::TaskNotFound`] if the survivor or any source doesn't exist,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a task file has
/// invalid frontmatter.
pub fn merge_tasks(
    store: &mut impl Store,
    project: &str,
    survivor: &str,
    sources: &[String],
) -> Result<(Document<Task>, Vec<Document<Task>>)> {
    // 1. Dedupe sources, preserving first-seen order.
    let mut deduped: Vec<String> = Vec::new();
    for s in sources {
        if !deduped.iter().any(|d| d == s) {
            deduped.push(s.clone());
        }
    }

    // 2. Empty → error.
    if deduped.is_empty() {
        return Err(Error::TaskMergeNoSources);
    }

    // 3. Self-merge → error.
    if deduped.iter().any(|s| s == survivor) {
        return Err(Error::TaskMergeIntoSelf(survivor.to_string()));
    }

    // 4. Pre-flight existence: survivor first, then every source. No writes
    //    until all pass.
    if !store.exists(&rdm_core::paths::task_path(project, survivor)) {
        return Err(CoreError::TaskNotFound(survivor.to_string()).into());
    }
    for s in &deduped {
        if !store.exists(&rdm_core::paths::task_path(project, s)) {
            return Err(CoreError::TaskNotFound(s.clone()).into());
        }
    }

    // 5. Load survivor; seed the tag and body accumulators from it.
    let survivor_doc = rdm_core::io::load_task(store, project, survivor)?;
    let mut tags: Vec<String> = survivor_doc.frontmatter.tags.clone().unwrap_or_default();
    let mut body = survivor_doc.body.clone();

    // The machine string that marks a source as already folded into *this*
    // survivor — both the close_reason value and the idempotency key.
    let superseded_reason = format!("superseded by task/{survivor}");

    let mut closed: Vec<Document<Task>> = Vec::new();

    // 6. Fold each source in encounter order.
    for source in &deduped {
        let source_doc = rdm_core::io::load_task(store, project, source)?;

        // Idempotency: a source already terminal and already superseded by this
        // exact survivor is skipped entirely.
        if source_doc.frontmatter.status.is_terminal()
            && source_doc.frontmatter.close_reason.as_deref() == Some(superseded_reason.as_str())
        {
            continue;
        }

        // Union the source's tags (append not-already-present, preserve order).
        if let Some(source_tags) = &source_doc.frontmatter.tags {
            for t in source_tags {
                if !tags.iter().any(|existing| existing == t) {
                    tags.push(t.clone());
                }
            }
        }

        // Append the attributed source body under a heading.
        if source_doc.body.trim().is_empty() {
            body.push_str(&format!("\n\n## Merged from task `{source}`"));
        } else {
            body.push_str(&format!(
                "\n\n## Merged from task `{source}`\n\n{}",
                source_doc.body
            ));
        }

        // Close the source: WontFix, keep its tags, append the superseded note
        // to its body, then stamp the close_reason pointer.
        let source_pointer_body =
            format!("{}\n\nSuperseded by task `{survivor}`.", source_doc.body);
        // Deliberately UNGATED: writes `WontFix`.
        update_task(
            store,
            project,
            source,
            Some(TaskStatus::WontFix),
            None,
            TagsUpdate::Keep,
            BodyUpdate::Set(source_pointer_body),
            None,
            None,
            None,
            None,
            TitleUpdate::Keep,
        )?;
        let closed_doc = set_task_close_reason(
            store,
            project,
            source,
            ReasonUpdate::Set(superseded_reason.clone()),
        )?;
        closed.push(closed_doc);
    }

    // 7. Write the survivor once with the unioned tags and accumulated body.
    // Deliberately UNGATED: writes `status: None` (tags/body only).
    let survivor_updated = update_task(
        store,
        project,
        survivor,
        None,
        None,
        TagsUpdate::Set(tags),
        BodyUpdate::Set(body),
        None,
        None,
        None,
        None,
        TitleUpdate::Keep,
    )?;

    // 8. Return survivor + the sources folded this call.
    Ok((survivor_updated, closed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rdm_core::store::MemoryStore;

    /// Test support for keys rdm does not declare: a copy of the few
    /// helpers `rdm_core`'s own (crate-private) test support offers.
    mod unknown_keys_support {
        use rdm_core::store::{RelPath, Store};

        /// Top-level keys no frontmatter type declares, as another tool
        /// might write them.
        pub(super) const BLOCK: &str =
            "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

        /// Where the frontmatter of `content` ends: the start of the line of
        /// its closing `---`.
        fn frontmatter_end(content: &str) -> usize {
            content[3..].find("\n---\n").unwrap() + 4
        }

        /// Adds [`BLOCK`] at the end of the frontmatter of the document
        /// stored at `path`.
        pub(super) fn add_unknown_keys(store: &mut impl Store, path: &RelPath) {
            let content = store.read(path).unwrap();
            let end = frontmatter_end(&content);
            let content = format!("{}{BLOCK}{}", &content[..end], &content[end..]);
            store.write(path, content).unwrap();
        }

        /// The frontmatter of the document stored at `path`, without its
        /// delimiters.
        pub(super) fn stored_frontmatter(store: &impl Store, path: &RelPath) -> String {
            let content = store.read(path).unwrap();
            content[4..frontmatter_end(&content)].to_string()
        }
    }

    #[test]
    fn is_active_is_the_started_unlanded_group() {
        let active = [
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
        ];
        for s in [
            TaskStatus::Open,
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
            TaskStatus::Done,
            TaskStatus::Blocked,
            TaskStatus::WontFix,
        ] {
            assert_eq!(is_active(s), active.contains(&s), "{s}");
        }
    }

    #[test]
    fn task_status_filter_all() {
        let f: TaskStatusFilter = "all".parse().unwrap();
        assert_eq!(f, TaskStatusFilter::All);
        assert_eq!(f.to_string(), "all");
    }

    #[test]
    fn task_status_filter_specific() {
        let f: TaskStatusFilter = "done".parse().unwrap();
        assert_eq!(f, TaskStatusFilter::Status(TaskStatus::Done));
        assert_eq!(f.to_string(), "done");
    }

    #[test]
    fn task_status_filter_invalid() {
        assert!("invalid".parse::<TaskStatusFilter>().is_err());
    }

    fn setup() -> MemoryStore {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        store
    }

    fn seed(store: &mut MemoryStore, slug: &str, tags: &[&str], body: &str) {
        create_task(
            store,
            CreateTask {
                project: "demo",
                slug,
                title: slug,
                priority: Priority::Medium,
                tags: if tags.is_empty() {
                    None
                } else {
                    Some(tags.iter().map(|s| s.to_string()).collect())
                },
                body: Some(body),
            },
        )
        .unwrap();
    }

    #[test]
    fn create_task_normalizes_tags() {
        let mut store = setup();
        seed(&mut store, "norm", &["a", " ", " b ", "a"], "");
        seed(&mut store, "blank", &["", "  "], "");
        let norm = rdm_core::io::load_task(&store, "demo", "norm").unwrap();
        assert_eq!(
            norm.frontmatter.tags,
            Some(vec!["a".to_string(), "b".to_string()])
        );
        let blank = rdm_core::io::load_task(&store, "demo", "blank").unwrap();
        assert_eq!(blank.frontmatter.tags, None);
    }

    #[test]
    fn merge_dedups_overlapping_tags() {
        let mut store = setup();
        seed(&mut store, "survivor", &["a", "b"], "S.");
        seed(&mut store, "dup", &["b", "c"], "D.");
        let (survivor, _) =
            merge_tasks(&mut store, "demo", "survivor", &["dup".to_string()]).unwrap();
        // Union preserves survivor order first, appends only new tags.
        assert_eq!(
            survivor.frontmatter.tags,
            Some(vec!["a".to_string(), "b".to_string(), "c".to_string()])
        );
    }

    #[test]
    fn merge_dedups_repeated_from_slugs() {
        let mut store = setup();
        seed(&mut store, "survivor", &[], "S.");
        seed(&mut store, "dup", &["x"], "D.");
        // The same source named twice folds in exactly once.
        let (survivor, closed) = merge_tasks(
            &mut store,
            "demo",
            "survivor",
            &["dup".to_string(), "dup".to_string()],
        )
        .unwrap();
        assert_eq!(closed.len(), 1);
        assert_eq!(
            survivor.body.matches("## Merged from task `dup`").count(),
            1
        );
    }

    #[test]
    fn set_close_reason_arms() {
        let mut store = setup();
        seed(&mut store, "t", &[], "Body.");

        // Set records a reason.
        let doc = set_task_close_reason(
            &mut store,
            "demo",
            "t",
            ReasonUpdate::Set("retired".to_string()),
        )
        .unwrap();
        assert_eq!(doc.frontmatter.close_reason.as_deref(), Some("retired"));

        // Keep leaves it untouched.
        let doc = set_task_close_reason(&mut store, "demo", "t", ReasonUpdate::Keep).unwrap();
        assert_eq!(doc.frontmatter.close_reason.as_deref(), Some("retired"));

        // Clear drops it.
        let doc = set_task_close_reason(&mut store, "demo", "t", ReasonUpdate::Clear).unwrap();
        assert_eq!(doc.frontmatter.close_reason, None);
    }

    #[test]
    fn set_close_reason_unknown_task_errors() {
        let mut store = setup();
        let err =
            set_task_close_reason(&mut store, "demo", "ghost", ReasonUpdate::Clear).unwrap_err();
        assert!(matches!(err, Error::Core(CoreError::TaskNotFound(ref s)) if s == "ghost"));
    }

    fn task(status: TaskStatus, priority: Priority, tags: &[&str]) -> Task {
        Task {
            project: "demo".to_string(),
            title: "A task".to_string(),
            status,
            priority,
            created: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            tags: if tags.is_empty() {
                None
            } else {
                Some(tags.iter().map(|s| s.to_string()).collect())
            },
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        }
    }

    #[test]
    fn default_filter_keeps_active_tasks() {
        let filter = TaskFilter::default();
        assert!(task_matches(
            &task(TaskStatus::Open, Priority::Medium, &[]),
            &filter
        ));
        assert!(task_matches(
            &task(TaskStatus::InProgress, Priority::Medium, &[]),
            &filter
        ));
        assert!(task_matches(
            &task(TaskStatus::NeedsReview, Priority::Medium, &[]),
            &filter
        ));
        assert!(task_matches(
            &task(TaskStatus::Reviewed, Priority::Medium, &[]),
            &filter
        ));
        assert!(!task_matches(
            &task(TaskStatus::Done, Priority::Medium, &[]),
            &filter
        ));
        assert!(!task_matches(
            &task(TaskStatus::WontFix, Priority::Medium, &[]),
            &filter
        ));
    }

    #[test]
    fn active_filter_keeps_exactly_the_active_work_group() {
        let filter = TaskFilter {
            active: true,
            ..Default::default()
        };
        for status in [
            TaskStatus::Open,
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
            TaskStatus::Done,
            TaskStatus::Blocked,
            TaskStatus::WontFix,
        ] {
            assert_eq!(
                task_matches(&task(status, Priority::Low, &[]), &filter),
                is_active(status),
                "{status}"
            );
        }
    }

    #[test]
    fn all_status_keeps_every_status() {
        let filter = TaskFilter {
            status: Some(TaskStatusFilter::All),
            ..Default::default()
        };
        for status in [
            TaskStatus::Open,
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
            TaskStatus::Done,
            TaskStatus::WontFix,
        ] {
            assert!(task_matches(&task(status, Priority::Low, &[]), &filter));
        }
    }

    #[test]
    fn exact_status_matches_only_that_status() {
        let filter = TaskFilter {
            status: Some(TaskStatusFilter::Status(TaskStatus::Done)),
            ..Default::default()
        };
        assert!(task_matches(
            &task(TaskStatus::Done, Priority::Low, &[]),
            &filter
        ));
        assert!(!task_matches(
            &task(TaskStatus::Open, Priority::Low, &[]),
            &filter
        ));
    }

    #[test]
    fn priority_filter_matches_exactly() {
        let filter = TaskFilter {
            status: Some(TaskStatusFilter::All),
            priority: Some(Priority::High),
            ..Default::default()
        };
        assert!(task_matches(
            &task(TaskStatus::Open, Priority::High, &[]),
            &filter
        ));
        assert!(!task_matches(
            &task(TaskStatus::Open, Priority::Low, &[]),
            &filter
        ));
    }

    #[test]
    fn single_tag_filter() {
        let filter = TaskFilter {
            status: Some(TaskStatusFilter::All),
            tags: vec!["bug".to_string()],
            ..Default::default()
        };
        assert!(task_matches(
            &task(TaskStatus::Open, Priority::Low, &["bug", "ui"]),
            &filter
        ));
        assert!(!task_matches(
            &task(TaskStatus::Open, Priority::Low, &["ui"]),
            &filter
        ));
        assert!(!task_matches(
            &task(TaskStatus::Open, Priority::Low, &[]),
            &filter
        ));
    }

    #[test]
    fn multi_tag_filter_is_and() {
        let filter = TaskFilter {
            status: Some(TaskStatusFilter::All),
            tags: vec!["bug".to_string(), "ui".to_string()],
            ..Default::default()
        };
        assert!(task_matches(
            &task(TaskStatus::Open, Priority::Low, &["bug", "ui", "extra"]),
            &filter
        ));
        // Missing one of the required tags fails the AND.
        assert!(!task_matches(
            &task(TaskStatus::Open, Priority::Low, &["bug"]),
            &filter
        ));
    }

    #[test]
    fn empty_tag_filter_imposes_no_constraint() {
        let filter = TaskFilter {
            status: Some(TaskStatusFilter::All),
            ..Default::default()
        };
        assert!(task_matches(
            &task(TaskStatus::Open, Priority::Low, &[]),
            &filter
        ));
    }

    #[test]
    fn filter_tasks_keeps_matching_in_order() {
        let tasks = vec![
            (
                "a".to_string(),
                Document {
                    frontmatter: task(TaskStatus::Open, Priority::Low, &[]),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
            ),
            (
                "b".to_string(),
                Document {
                    frontmatter: task(TaskStatus::Done, Priority::Low, &[]),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
            ),
            (
                "c".to_string(),
                Document {
                    frontmatter: task(TaskStatus::InProgress, Priority::Low, &[]),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
            ),
        ];
        let kept = filter_tasks(tasks, &TaskFilter::default());
        let slugs: Vec<&str> = kept.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(slugs, vec!["a", "c"]);
    }

    #[test]
    fn update_task_keeps_unknown_frontmatter() {
        use unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};

        let mut store = setup();
        seed(&mut store, "fix", &[], "Body.\n");
        let path = rdm_core::paths::task_path("demo", "fix");
        add_unknown_keys(&mut store, &path);

        update_task(
            &mut store,
            "demo",
            "fix",
            Some(TaskStatus::InProgress),
            Some(Priority::High),
            TagsUpdate::Keep,
            BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            TitleUpdate::Keep,
        )
        .unwrap();

        let frontmatter = stored_frontmatter(&store, &path);
        assert!(
            frontmatter.contains("status: in-progress\n"),
            "{frontmatter}"
        );
        assert!(frontmatter.contains("priority: high\n"), "{frontmatter}");
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    }

    #[test]
    fn promote_task_moves_unknown_frontmatter_onto_the_phase() {
        use unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};

        let mut store = setup();
        seed(&mut store, "fix", &[], "Body.\n");
        let path = rdm_core::paths::task_path("demo", "fix");
        add_unknown_keys(&mut store, &path);
        // A key a task does not declare and a phase does: the phase reads
        // it itself, so it is not carried over.
        let content = store.read(&path).unwrap();
        let content = content.replacen(BLOCK, &format!("difficulty: hard\n{BLOCK}"), 1);
        store.write(&path, content).unwrap();

        promote_task(&mut store, "demo", "fix", "fix-map").unwrap();

        let phase_path = rdm_core::paths::phase_path("demo", "fix-map", "phase-1-fix");
        let frontmatter = stored_frontmatter(&store, &phase_path);
        assert!(frontmatter.starts_with("phase: 1\n"), "{frontmatter}");
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
        assert!(!frontmatter.contains("difficulty"), "{frontmatter}");
        let phase = rdm_core::io::load_phase(&store, "demo", "fix-map", "phase-1-fix").unwrap();
        assert_eq!(phase.frontmatter.difficulty, None);
    }

    #[test]
    fn promote_task_writes_links_and_raises_min_rdm_version() {
        let mut store = setup();
        seed(&mut store, "fix", &[], "Body.\n");

        promote_task(&mut store, "demo", "fix", "fix-map").unwrap();

        let roadmap = store
            .read(&rdm_core::paths::roadmap_path("demo", "fix-map"))
            .unwrap();
        assert!(
            roadmap.contains("- rdm:phase/fix-map/phase-1-fix\n"),
            "{roadmap}"
        );
        let config = rdm_core::io::load_config(&store).unwrap();
        assert_eq!(
            config.min_rdm_version,
            Some(rdm_core::config::links_min_rdm_version().to_string())
        );
    }

    #[test]
    fn promote_task_refuses_an_unknown_alias_to_a_key_the_phase_declares_and_writes_nothing() {
        let mut store = setup();
        seed(&mut store, "fix", &[], "Body.\n");
        let path = rdm_core::paths::task_path("demo", "fix");
        // Both keys are unknown to a task; `difficulty` is a phase's own,
        // which rdm writes without its anchor, so `copy` cannot follow it.
        let content = store.read(&path).unwrap();
        let close = content[3..].find("\n---\n").unwrap() + 4;
        let content = format!(
            "{}difficulty: &d hard\ncopy: *d\n{}",
            &content[..close],
            &content[close..]
        );
        store.write(&path, content.clone()).unwrap();
        store.commit().unwrap();

        let Err(Error::Core(CoreError::FrontmatterParse(err))) =
            promote_task(&mut store, "demo", "fix", "fix-map")
        else {
            panic!("expected a FrontmatterParse error");
        };
        assert!(err.problem().contains("`copy`"), "{err}");
        assert!(err.problem().contains("`*d`"), "{err}");

        assert!(!store.exists(&rdm_core::paths::roadmap_path("demo", "fix-map")));
        assert!(!store.exists(&rdm_core::paths::phase_path(
            "demo",
            "fix-map",
            "phase-1-fix"
        )));
        assert_eq!(store.read(&path).unwrap(), content);
    }
}
