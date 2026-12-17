//! Roadmap operations.

use std::fmt;
use std::str::FromStr;

use crate::error::{Error, Result};
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::model::{ParseError, Phase, PhaseStatus, Priority, Roadmap};
use rdm_core::ops::update::{BodyUpdate, PriorityUpdate, TagsUpdate, TitleUpdate};
use rdm_core::store::{DirEntryKind, RelPath, Store};
use rdm_core::vocabulary::{ACTIVE, ARCHIVE, PHASE, ROADMAP, is_reserved_roadmap_slug};

/// Sort order for roadmap listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoadmapSort {
    /// Sort alphabetically by slug (default).
    Alphabetical,
    /// Sort by priority descending (Critical → High → Medium → Low → None).
    Priority,
}

impl fmt::Display for RoadmapSort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoadmapSort::Alphabetical => write!(f, "alphabetical"),
            RoadmapSort::Priority => write!(f, "priority"),
        }
    }
}

impl FromStr for RoadmapSort {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "alphabetical" => Ok(RoadmapSort::Alphabetical),
            "priority" => Ok(RoadmapSort::Priority),
            other => Err(ParseError::new("sort", other, "alphabetical or priority")),
        }
    }
}

/// Overall status of a roadmap, aggregated from its phase statuses.
///
/// This is a coarser view than [`PhaseStatus`]: a roadmap is `Done` only when
/// every phase is terminal, `InProgress` when work has begun or partially
/// completed, and `NotStarted` otherwise (including when it has no phases).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoadmapStatus {
    /// No phases, or all phases not yet started (or only blocked).
    NotStarted,
    /// At least one phase in-progress, needs-review, or reviewed, or a mix of terminal and non-terminal phases.
    InProgress,
    /// Every phase is in a terminal state (`done` or `wont-fix`).
    Done,
}

impl RoadmapStatus {
    /// Returns the kebab-case string for this status (`not-started`,
    /// `in-progress`, or `done`).
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            RoadmapStatus::NotStarted => "not-started",
            RoadmapStatus::InProgress => "in-progress",
            RoadmapStatus::Done => "done",
        }
    }
}

impl fmt::Display for RoadmapStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Computes a roadmap's overall status from its phase statuses.
///
/// - No phases → [`RoadmapStatus::NotStarted`].
/// - All phases terminal (`done` or `wont-fix`) → [`RoadmapStatus::Done`].
/// - Any phase active (in-progress, needs-review, or reviewed), or any terminal
///   phase mixed with non-terminal phases → [`RoadmapStatus::InProgress`].
/// - Otherwise (all not-started, or all blocked) → [`RoadmapStatus::NotStarted`].
#[must_use]
pub fn computed_status(phases: &[PhaseStatus]) -> RoadmapStatus {
    if phases.is_empty() {
        return RoadmapStatus::NotStarted;
    }
    if phases.iter().all(PhaseStatus::is_terminal) {
        return RoadmapStatus::Done;
    }
    let has_terminal = phases.iter().any(PhaseStatus::is_terminal);
    let has_active = phases.iter().any(|p| {
        matches!(
            p,
            PhaseStatus::InProgress | PhaseStatus::NeedsReview | PhaseStatus::Reviewed
        )
    });
    if has_active || has_terminal {
        return RoadmapStatus::InProgress;
    }
    RoadmapStatus::NotStarted
}

/// Returns the most recent modification time across a roadmap's `roadmap.md`
/// and each of its phase files, or `None` when the store does not track
/// modification times (e.g. the in-memory or git backends) or none of the
/// files exist.
///
/// Modification-time lookup errors are treated as "no information" and folded
/// into `None`, matching the best-effort nature of a last-changed timestamp.
#[must_use]
pub fn last_modified(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phases: &[(String, Document<Phase>)],
) -> Option<std::time::SystemTime> {
    let mut latest = store
        .modified(&rdm_core::paths::roadmap_path(project, roadmap))
        .ok()
        .flatten();
    for (stem, _) in phases {
        if let Some(modified) = store
            .modified(&rdm_core::paths::phase_path(project, roadmap, stem))
            .ok()
            .flatten()
        {
            latest = Some(match latest {
                Some(prev) if prev >= modified => prev,
                _ => modified,
            });
        }
    }
    latest
}

/// Request describing a new roadmap to create.
///
/// Only `project`, `slug`, and `title` are meaningful for a minimal roadmap;
/// the remaining fields default to empty via [`Default`], so callers can write
/// `CreateRoadmap { project, slug, title, ..Default::default() }`.
#[derive(Debug, Clone, Default)]
pub struct CreateRoadmap<'a> {
    /// Project the roadmap belongs to.
    pub project: &'a str,
    /// Slug (directory name) for the new roadmap.
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// Markdown body below the frontmatter. `None` yields an empty body.
    pub body: Option<&'a str>,
    /// Optional priority level.
    pub priority: Option<Priority>,
    /// Optional tags for categorization. Normalized with
    /// [`rdm_core::tags::normalize_tags`] (trimmed, empties dropped, de-duplicated);
    /// a list that normalizes to empty is stored as no tags.
    pub tags: Option<Vec<String>>,
}

/// Creates a new roadmap within a project.
///
/// See [`CreateRoadmap`] for the field semantics: `body` of `None` yields an
/// empty body, and `priority`/`tags` are optional metadata.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`Error::ReservedRoadmapSlug`] if `slug` is a reserved prefix (see
/// [`is_reserved_roadmap_slug`]),
/// [`CoreError::DuplicateSlug`] if the roadmap already exists,
/// [`CoreError::Io`] if file creation fails, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn create_roadmap(store: &mut impl Store, req: CreateRoadmap<'_>) -> Result<Document<Roadmap>> {
    let CreateRoadmap {
        project,
        slug,
        title,
        body,
        priority,
        tags,
    } = req;
    let tags = rdm_core::tags::normalize_optional_tags(tags);
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    if is_reserved_roadmap_slug(slug) {
        return Err(Error::ReservedRoadmapSlug(slug.to_string()));
    }
    let roadmap_file = rdm_core::paths::roadmap_path(project, slug);
    if store.exists(&roadmap_file) {
        return Err(CoreError::DuplicateSlug(slug.to_string()).into());
    }

    let doc = Document {
        frontmatter: Roadmap {
            project: project.to_string(),
            roadmap: slug.to_string(),
            title: title.to_string(),
            phases: Vec::new(),
            dependencies: None,
            priority,
            tags,
        },
        body: body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_roadmap(store, project, slug, &doc)?;
    Ok(doc)
}

/// Updates a roadmap's title, body, priority, and/or tags.
///
/// Each field is described by a request type: [`TitleUpdate`], [`BodyUpdate`],
/// [`PriorityUpdate`], and [`TagsUpdate`], whose `Keep` variants leave the field
/// unchanged. A [`TitleUpdate::Set`] renames the roadmap in place — the `slug`
/// that identifies it is never changed.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`CoreError::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an empty or
/// whitespace-only value,
/// [`CoreError::BodyClobberRefused`] if `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set)
/// over a non-empty body (use [`BodyUpdate::Clear`] to confirm),
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// existing roadmap file has invalid frontmatter.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn update_roadmap(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    body: BodyUpdate,
    priority: PriorityUpdate,
    tags: TagsUpdate,
    title: TitleUpdate,
) -> Result<Document<Roadmap>> {
    let path = rdm_core::paths::roadmap_path(project, slug);
    if !store.exists(&path) {
        return Err(CoreError::RoadmapNotFound(slug.to_string()).into());
    }

    let mut doc = rdm_core::io::load_roadmap(store, project, slug)?;
    title.apply(&mut doc.frontmatter.title)?;
    body.apply(&mut doc.body)?;
    priority.apply(&mut doc.frontmatter.priority);
    tags.apply(&mut doc.frontmatter.tags);
    rdm_core::io::write_roadmap(store, project, slug, &doc)?;
    Ok(doc)
}

/// Criteria for filtering a list of roadmaps.
///
/// Mirrors the tasks extension's `rdm_ext_tasks::ops::TaskFilter`: loading
/// and filtering stay separable, so [`list_roadmaps`] never applies tag
/// filtering itself and callers can filter before paying for any
/// per-roadmap phase I/O. The default value (all fields empty) keeps every
/// roadmap.
#[derive(Debug, Clone, Default)]
pub struct RoadmapFilter {
    /// Tag criterion. Empty keeps roadmaps regardless of tags; otherwise a
    /// roadmap is kept only if it carries **all** of these tags (logical
    /// AND, exact and case-sensitive).
    pub tags: Vec<String>,
}

/// Returns whether `roadmap` satisfies every populated criterion in `filter`.
///
/// Tags are matched as a logical AND via [`rdm_core::tags::matches_all_tags`] —
/// every tag in `filter.tags` must be present on the roadmap, and an empty
/// list imposes no constraint.
#[must_use]
pub fn roadmap_matches(roadmap: &Roadmap, filter: &RoadmapFilter) -> bool {
    rdm_core::tags::matches_all_tags(roadmap.tags.as_deref(), &filter.tags)
}

/// Filters `roadmaps` to those satisfying `filter`, preserving order.
///
/// An owned convenience wrapper over [`roadmap_matches`] for callers that
/// hold the `Vec<Document<Roadmap>>` produced by [`list_roadmaps`] or
/// [`rdm_core::io::list_archived_roadmaps`].
#[must_use]
pub fn filter_roadmaps(
    roadmaps: Vec<Document<Roadmap>>,
    filter: &RoadmapFilter,
) -> Vec<Document<Roadmap>> {
    roadmaps
        .into_iter()
        .filter(|doc| roadmap_matches(&doc.frontmatter, filter))
        .collect()
}

/// Lists all roadmaps for a project.
///
/// Results are sorted by `sort` (defaults to alphabetical by slug).
/// When `priority_filter` is `Some`, only roadmaps with that exact
/// priority are returned.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a
/// roadmap file has invalid frontmatter.
pub fn list_roadmaps(
    store: &impl Store,
    project: &str,
    sort: Option<RoadmapSort>,
    priority_filter: Option<Priority>,
) -> Result<Vec<Document<Roadmap>>> {
    let mut roadmaps: Vec<Document<Roadmap>> = rdm_core::io::list_roadmaps(store, project)?
        .into_iter()
        .filter(|doc| priority_filter.is_none() || doc.frontmatter.priority == priority_filter)
        .collect();

    if sort == Some(RoadmapSort::Priority) {
        roadmaps.sort_by(|a, b| {
            // Descending by priority: Critical > High > Medium > Low > None
            let pa = a.frontmatter.priority;
            let pb = b.frontmatter.priority;
            pb.cmp(&pa)
                .then_with(|| a.frontmatter.roadmap.cmp(&b.frontmatter.roadmap))
        });
    }

    Ok(roadmaps)
}

/// Adds a dependency from one roadmap to another.
///
/// Appends `depends_on` to the `dependencies` list of the roadmap
/// identified by `slug`. Validates that both roadmaps exist, the
/// dependency is not already present, and adding it would not create
/// a cycle.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if either roadmap doesn't exist,
/// [`Error::CyclicDependency`] if adding the dependency would create a cycle,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterParse`] if frontmatter is invalid.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn add_dependency(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    depends_on: &str,
) -> Result<Document<Roadmap>> {
    // Verify both roadmaps exist
    let mut doc = rdm_core::io::load_roadmap(store, project, slug)?;
    let _target = rdm_core::io::load_roadmap(store, project, depends_on)?;

    // Check for self-dependency
    if slug == depends_on {
        return Err(Error::CyclicDependency(format!(
            "{slug} cannot depend on itself"
        )));
    }

    // Check for duplicate
    let deps = doc.frontmatter.dependencies.get_or_insert_with(Vec::new);
    if deps.contains(&depends_on.to_string()) {
        return Ok(doc);
    }

    // Check for cycles: build adjacency list, add proposed edge, then DFS
    let all_roadmaps = list_roadmaps(store, project, None, None)?;
    let mut adj: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for rm in &all_roadmaps {
        let s = rm.frontmatter.roadmap.as_str();
        if let Some(ref d) = rm.frontmatter.dependencies {
            for dep in d {
                adj.entry(s).or_default().push(dep.as_str());
            }
        }
    }
    // Add the proposed edge
    adj.entry(slug).or_default().push(depends_on);

    if has_cycle(&adj, slug) {
        return Err(Error::CyclicDependency(format!(
            "adding {slug} → {depends_on} would create a cycle"
        )));
    }

    deps.push(depends_on.to_string());
    rdm_core::io::write_roadmap(store, project, slug, &doc)?;
    Ok(doc)
}

/// Removes a dependency from a roadmap.
///
/// Removes `depends_on` from the `dependencies` list. If the dependency
/// is not present, this is a no-op.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterParse`] if frontmatter is invalid.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn remove_dependency(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    depends_on: &str,
) -> Result<Document<Roadmap>> {
    let mut doc = rdm_core::io::load_roadmap(store, project, slug)?;

    if let Some(ref mut deps) = doc.frontmatter.dependencies {
        deps.retain(|d| d != depends_on);
        if deps.is_empty() {
            doc.frontmatter.dependencies = None;
        }
    }

    rdm_core::io::write_roadmap(store, project, slug, &doc)?;
    Ok(doc)
}

/// Returns the dependency graph for all roadmaps in a project.
///
/// Each entry is `(roadmap_slug, vec_of_dependency_slugs)`.
/// Only roadmaps with at least one dependency are included.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`CoreError::Io`] if directory reads fail, or frontmatter errors if
/// any roadmap file is malformed.
pub fn dependency_graph(store: &impl Store, project: &str) -> Result<Vec<(String, Vec<String>)>> {
    let roadmaps = list_roadmaps(store, project, None, None)?;
    let mut graph = Vec::new();
    for rm in roadmaps {
        if let Some(deps) = rm.frontmatter.dependencies
            && !deps.is_empty()
        {
            graph.push((rm.frontmatter.roadmap, deps));
        }
    }
    Ok(graph)
}

/// Deletes a roadmap and all its phase files.
///
/// Also removes this roadmap from the dependency lists of any other
/// roadmaps in the same project.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`CoreError::Io`] if file removal or writes fail, or
/// frontmatter errors if any roadmap file is malformed.
///
/// Rewriting a dependent roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn delete_roadmap(store: &mut impl Store, project: &str, slug: &str) -> Result<()> {
    let roadmap_file = rdm_core::paths::roadmap_path(project, slug);
    if !store.exists(&roadmap_file) {
        return Err(CoreError::RoadmapNotFound(slug.to_string()).into());
    }

    // Remove this slug from dependency lists of all other roadmaps
    let roadmaps = list_roadmaps(store, project, None, None)?;
    for rm in roadmaps {
        if rm.frontmatter.roadmap == slug {
            continue;
        }
        if let Some(ref deps) = rm.frontmatter.dependencies
            && deps.contains(&slug.to_string())
        {
            remove_dependency(store, project, &rm.frontmatter.roadmap, slug)?;
        }
    }

    // Remove all files in the roadmap directory
    let dir = rdm_core::paths::roadmap_dir(project, slug);
    delete_tree(store, &dir)?;
    Ok(())
}

/// Archives a completed roadmap, moving it from active to archive.
///
/// Unless `force` is true, all phases must be in a terminal state
/// (`done` or `wont-fix`). Dependency references from other active
/// roadmaps are cleaned up.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`Error::RoadmapHasIncompletePhases`] if any phase is not in a
/// terminal state and `force` is false, or [`CoreError::Io`] on file I/O
/// failures.
///
/// Rewriting a dependent roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
pub fn archive_roadmap(
    kinds: &rdm_core::kind::KindRegistry,
    store: &mut impl Store,
    project: &str,
    slug: &str,
    force: bool,
) -> Result<()> {
    let roadmap_file = rdm_core::paths::roadmap_path(project, slug);
    if !store.exists(&roadmap_file) {
        return Err(CoreError::RoadmapNotFound(slug.to_string()).into());
    }

    if !force {
        let phases = rdm_core::io::list_phases(store, project, slug)?;
        let all_terminal = phases
            .iter()
            .all(|(_, doc)| doc.frontmatter.status.is_terminal());
        if !all_terminal {
            return Err(Error::RoadmapHasIncompletePhases(slug.to_string()));
        }
    }

    // Clean up dependency refs from other active roadmaps
    let roadmaps = list_roadmaps(store, project, None, None)?;
    for rm in roadmaps {
        if rm.frontmatter.roadmap == slug {
            continue;
        }
        if let Some(ref deps) = rm.frontmatter.dependencies
            && deps.contains(&slug.to_string())
        {
            remove_dependency(store, project, &rm.frontmatter.roadmap, slug)?;
        }
    }

    move_roadmap(kinds, store, project, slug, ACTIVE, ARCHIVE)
}

/// Restores an archived roadmap back to active status.
///
/// Does not restore dependency references — the user must re-add them.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if the archived roadmap doesn't exist,
/// [`CoreError::DuplicateSlug`] if an active roadmap with the same slug exists,
/// or [`CoreError::Io`] on file I/O failures.
pub fn unarchive_roadmap(
    kinds: &rdm_core::kind::KindRegistry,
    store: &mut impl Store,
    project: &str,
    slug: &str,
) -> Result<()> {
    let archived_file = rdm_core::paths::archived_roadmap_path(project, slug);
    if !store.exists(&archived_file) {
        return Err(CoreError::RoadmapNotFound(slug.to_string()).into());
    }

    let active_file = rdm_core::paths::roadmap_path(project, slug);
    if store.exists(&active_file) {
        return Err(CoreError::DuplicateSlug(slug.to_string()).into());
    }

    move_roadmap(kinds, store, project, slug, ARCHIVE, ACTIVE)
}

/// Moves roadmap `slug` from layout `from` to layout `to`, staged in the
/// store's open changeset: each of its phases, then the roadmap itself,
/// through the kernel's relocate primitive
/// ([`rdm_core::kernel::relocate::relocate`]), then whatever else its
/// directory holds (a file no kind declares, say) with a path-level move.
/// Nothing is committed; the whole move lands with the caller's one flush.
fn move_roadmap(
    kinds: &rdm_core::kind::KindRegistry,
    store: &mut impl Store,
    project: &str,
    slug: &str,
    from: &str,
    to: &str,
) -> Result<()> {
    let registry = kinds;
    let phases = registry.enumerate(
        store,
        PHASE,
        Some(from),
        &[("project", project), ("roadmap", slug)],
    )?;
    let roadmap = rdm_core::kind::DocRef::new(ROADMAP, slug);
    for doc in phases
        .iter()
        .map(|found| found.at.doc_ref())
        .chain(std::iter::once(roadmap))
    {
        rdm_core::kernel::relocate::relocate(registry, store, project, &doc, to)?;
    }
    let dir = |layout: &str| {
        registry
            .path(ROADMAP, layout, &[("project", project), ("roadmap", slug)])
            .and_then(|path| path.parent())
            .expect("a roadmap file has a directory")
    };
    let (src, dst) = (dir(from), dir(to));
    copy_tree(store, &src, &dst)?;
    delete_tree(store, &src)
}

/// Splits a roadmap by extracting selected phases into a new roadmap.
///
/// The selected phases are moved to the target roadmap and numbered from 1
/// in their order; the phases that stay behind are renumbered from 1 in
/// place. Every phase keeps its file name (its stem), so references and
/// reviews pointing at a phase that stays behind keep resolving, and a
/// phase whose number does not change is not written at all. An extracted
/// phase's identifier changes from `phase/<source>/<stem>` to
/// `phase/<target>/<stem>`: a reference to it under the source roadmap is
/// not rewritten and no longer resolves. If `depends_on` is `Some`, a
/// dependency from the target roadmap on the specified slug is added.
///
/// # Errors
///
/// Returns [`CoreError::RoadmapNotFound`] if the source roadmap doesn't exist,
/// [`CoreError::DuplicateSlug`] if the target roadmap already exists (so the
/// target is always a new roadmap, and no extracted phase can land on an
/// existing file), [`Error::InvalidPhaseSelection`] if any phase stem is not
/// in the source roadmap or if all phases would be extracted (leaving the
/// source empty), [`CoreError::PhaseNotFound`] or a frontmatter error if a
/// listed phase cannot be loaded, or [`CoreError::Io`] on file I/O failures.
///
/// Writing the roadmaps also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`rdm_core::io::write_roadmap`]).
#[allow(clippy::too_many_arguments)]
pub fn split_roadmap(
    store: &mut impl Store,
    project: &str,
    source_slug: &str,
    target_slug: &str,
    target_title: &str,
    phase_stems: &[String],
    depends_on: Option<&str>,
) -> Result<Document<Roadmap>> {
    // Validate source exists
    let source_doc = rdm_core::io::load_roadmap(store, project, source_slug)?;

    // Validate target doesn't exist
    let target_roadmap_path = rdm_core::paths::roadmap_path(project, target_slug);
    if store.exists(&target_roadmap_path) {
        return Err(CoreError::DuplicateSlug(target_slug.to_string()).into());
    }

    let source_phases = &source_doc.frontmatter.phases;

    // Validate all phase_stems exist in source
    for stem in phase_stems {
        if !source_phases.contains(stem) {
            return Err(Error::InvalidPhaseSelection(format!(
                "phase '{stem}' is not in roadmap '{source_slug}'"
            )));
        }
    }

    // Cannot extract all phases
    if phase_stems.len() == source_phases.len() {
        return Err(Error::InvalidPhaseSelection(
            "cannot extract all phases — source roadmap would be empty".to_string(),
        ));
    }

    // Cannot extract zero phases
    if phase_stems.is_empty() {
        return Err(Error::InvalidPhaseSelection(
            "no phases specified to extract".to_string(),
        ));
    }

    // Partition source phases into extracted and remaining, preserving order
    let mut extracted: Vec<String> = Vec::new();
    let mut remaining: Vec<String> = Vec::new();
    for stem in source_phases {
        if phase_stems.contains(stem) {
            extracted.push(stem.clone());
        } else {
            remaining.push(stem.clone());
        }
    }

    // Move the extracted phases, numbered from 1, under their own stems.
    renumber_group(store, project, source_slug, target_slug, &extracted)?;

    // Renumber the remaining source phases from 1, in place.
    renumber_group(store, project, source_slug, source_slug, &remaining)?;

    // Update source roadmap phases list
    let mut updated_source = source_doc;
    updated_source.frontmatter.phases = remaining;
    rdm_core::io::write_roadmap(store, project, source_slug, &updated_source)?;

    // Create target roadmap
    let target_doc = Document {
        frontmatter: Roadmap {
            project: project.to_string(),
            roadmap: target_slug.to_string(),
            title: target_title.to_string(),
            phases: extracted,
            dependencies: None,
            priority: None,
            tags: None,
        },
        body: String::new(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_roadmap(store, project, target_slug, &target_doc)?;

    // Add dependency if requested
    if let Some(dep_slug) = depends_on {
        add_dependency(store, project, target_slug, dep_slug)?;
    }

    // Reload to return the final state
    Ok(rdm_core::io::load_roadmap(store, project, target_slug)?)
}

// -- Private helpers --

/// Gives each of `stems`, one group of `src_slug`'s phases in order, the
/// number `i + 1` under its unchanged stem in `dst_slug`.
///
/// Moving a group (`src_slug != dst_slug`), each phase is written to
/// `dst_slug` and its source file deleted. Renumbering a group in place, a
/// phase is rewritten only when its number changes, so one whose number
/// stays is not touched at all. Nothing guards against an existing file in
/// `dst_slug`: [`split_roadmap`], the only caller, refuses a target roadmap
/// that exists, so a moved group always lands in a new roadmap.
fn renumber_group(
    store: &mut impl Store,
    project: &str,
    src_slug: &str,
    dst_slug: &str,
    stems: &[String],
) -> Result<()> {
    for (i, stem) in stems.iter().enumerate() {
        let number = u32::try_from(i + 1).expect("a roadmap holds fewer than u32::MAX phases");
        let mut doc = rdm_core::io::load_phase(store, project, src_slug, stem)?;
        let moving = src_slug != dst_slug;
        if !moving && doc.frontmatter.phase == number {
            continue;
        }
        doc.frontmatter.phase = number;
        rdm_core::io::write_phase(store, project, dst_slug, stem, &doc)?;
        if moving {
            store.delete(&rdm_core::paths::phase_path(project, src_slug, stem))?;
        }
    }
    Ok(())
}

/// Recursively copies all files from `src` to `dst` in the store.
fn copy_tree(store: &mut impl Store, src: &RelPath, dst: &RelPath) -> Result<()> {
    let entries = store.list(src)?;
    for entry in entries {
        let src_child = src.join(&entry.name).expect("valid path");
        let dst_child = dst.join(&entry.name).expect("valid path");
        match entry.kind {
            DirEntryKind::File => {
                let content = store.read(&src_child)?;
                store.write(&dst_child, content)?;
            }
            DirEntryKind::Dir => copy_tree(store, &src_child, &dst_child)?,
        }
    }
    Ok(())
}

/// Recursively deletes all files under a directory path in the store.
fn delete_tree(store: &mut impl Store, path: &RelPath) -> Result<()> {
    let entries = store.list(path)?;
    for entry in entries {
        let child = path.join(&entry.name).expect("valid path");
        match entry.kind {
            DirEntryKind::File => store.delete(&child)?,
            DirEntryKind::Dir => delete_tree(store, &child)?,
        }
    }
    Ok(())
}

/// Detects whether `start` participates in a cycle in the adjacency list.
fn has_cycle(adj: &std::collections::HashMap<&str, Vec<&str>>, start: &str) -> bool {
    let mut visited = std::collections::HashSet::new();
    let mut stack = vec![start];
    // Skip the start node on first visit — we want to detect if we
    // can reach `start` again by following edges.
    let mut is_first = true;
    while let Some(node) = stack.pop() {
        if !is_first && node == start {
            return true;
        }
        is_first = false;
        if visited.contains(node) {
            continue;
        }
        visited.insert(node);
        if let Some(neighbors) = adj.get(node) {
            for &n in neighbors {
                stack.push(n);
            }
        }
    }
    false
}

/// Which roadmaps [`roadmaps_with_phases`] lists, as `rdm roadmap list` and
/// `rdm list` select them.
#[derive(Debug, Clone, Default)]
pub struct RoadmapQuery {
    /// List the archived roadmaps rather than the active ones. `sort` and
    /// `priority` do not apply to archived roadmaps.
    pub archived: bool,
    /// The order of active roadmaps.
    pub sort: Option<RoadmapSort>,
    /// Keep only active roadmaps of this priority.
    pub priority: Option<Priority>,
    /// Keep only roadmaps carrying every one of these tags.
    pub tags: Vec<String>,
}

/// Why [`roadmaps_with_phases`] failed: the core error, and the step it
/// failed at, so a caller can say which roadmap it was listing.
#[derive(Debug)]
pub struct ListWithPhasesError {
    /// Whether the archived roadmaps were being listed.
    pub archived: bool,
    /// The roadmap whose phases failed to list; `None` when listing the
    /// roadmaps themselves failed.
    pub roadmap: Option<String>,
    /// The error.
    pub error: Box<Error>,
}

/// Every roadmap `query` selects in `project`, each with its phases, in
/// list order: what `rdm roadmap list` and `rdm list` print.
///
/// # Errors
///
/// A [`ListWithPhasesError`] carrying the error of
/// [`list_roadmaps`]/[`rdm_core::io::list_archived_roadmaps`] (no
/// `roadmap`), or of
/// [`rdm_core::io::list_phases`]/[`rdm_core::io::list_archived_phases`] for
/// the named roadmap.
pub fn roadmaps_with_phases(
    store: &impl Store,
    project: &str,
    query: &RoadmapQuery,
) -> std::result::Result<Vec<crate::display::RoadmapWithPhases>, ListWithPhasesError> {
    let fail = |roadmap: Option<&str>, error: Error| ListWithPhasesError {
        archived: query.archived,
        roadmap: roadmap.map(str::to_string),
        error: Box::new(error),
    };
    let roadmaps = if query.archived {
        rdm_core::io::list_archived_roadmaps(store, project).map_err(Error::from)
    } else {
        list_roadmaps(store, project, query.sort, query.priority)
    }
    .map_err(|e| fail(None, e))?;
    let roadmaps = filter_roadmaps(
        roadmaps,
        &RoadmapFilter {
            tags: query.tags.clone(),
        },
    );
    let mut entries = Vec::new();
    for roadmap_doc in roadmaps {
        let slug = roadmap_doc.frontmatter.roadmap.clone();
        let phases = if query.archived {
            rdm_core::io::list_archived_phases(store, project, &slug)
        } else {
            rdm_core::io::list_phases(store, project, &slug)
        }
        .map_err(|e| fail(Some(&slug), e.into()))?;
        entries.push((roadmap_doc, phases));
    }
    Ok(entries)
}

/// What `rdm roadmap show --format json` prints for roadmap `slug`: the
/// roadmap now or, with `at`, its body as it was at revision `at`, its body
/// emptied under `no_body`, with its phases as they are now.
///
/// # Errors
///
/// As [`rdm_core::io::load_roadmap`]/[`rdm_core::io::load_roadmap_at`] and
/// [`rdm_core::io::list_phases`].
pub fn roadmap_view(
    store: &impl rdm_core::store::VersionedStore,
    project: &str,
    slug: &str,
    at: Option<&str>,
    no_body: bool,
) -> Result<crate::json::RoadmapJson> {
    let mut doc = match at {
        Some(sha) => rdm_core::io::load_roadmap_at(store, project, slug, sha)?,
        None => rdm_core::io::load_roadmap(store, project, slug)?,
    };
    let phases = rdm_core::io::list_phases(store, project, slug)?;
    if no_body {
        doc.body = String::new();
    }
    Ok(crate::json::roadmap_to_json(&doc, &phases, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn src_is_reserved() {
        assert!(is_reserved_roadmap_slug("src"));
    }

    #[test]
    fn task_is_reserved() {
        assert!(is_reserved_roadmap_slug("task"));
    }

    #[test]
    fn plan_is_reserved() {
        // A roadmap literally named `plan` would shadow the `plan/<slug>`
        // reference kind, exactly as `task` would shadow `task/<slug>`.
        assert!(is_reserved_roadmap_slug("plan"));
    }

    #[test]
    fn other_slugs_are_not_reserved() {
        assert!(!is_reserved_roadmap_slug("auth"));
    }

    fn roadmap_doc(slug: &str, tags: Option<&[&str]>) -> Document<Roadmap> {
        Document {
            frontmatter: Roadmap {
                project: "p".to_string(),
                roadmap: slug.to_string(),
                title: slug.to_string(),
                phases: Vec::new(),
                dependencies: None,
                priority: None,
                tags: tags.map(|t| t.iter().map(|s| (*s).to_string()).collect()),
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    fn slugs(docs: &[Document<Roadmap>]) -> Vec<String> {
        docs.iter().map(|d| d.frontmatter.roadmap.clone()).collect()
    }

    fn setup_store() -> rdm_core::store::MemoryStore {
        let mut store = rdm_core::store::MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "acme", "Acme Corp").unwrap();
        store
    }

    #[test]
    fn create_roadmap_rejects_src_slug() {
        let mut store = setup_store();
        let err = create_roadmap(
            &mut store,
            CreateRoadmap {
                project: "acme",
                slug: "src",
                title: "Src",
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::ReservedRoadmapSlug(ref s) if s == "src"));
        assert!(err.to_string().contains("src"));
    }

    #[test]
    fn create_roadmap_rejects_task_slug() {
        let mut store = setup_store();
        let err = create_roadmap(
            &mut store,
            CreateRoadmap {
                project: "acme",
                slug: "task",
                title: "Task",
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::ReservedRoadmapSlug(ref s) if s == "task"));
        assert!(err.to_string().contains("task"));
    }

    #[test]
    fn filter_roadmaps_empty_filter_is_identity() {
        let docs = vec![
            roadmap_doc("a", Some(&["bug"])),
            roadmap_doc("b", None),
            roadmap_doc("c", Some(&[])),
        ];
        let out = filter_roadmaps(docs, &RoadmapFilter::default());
        assert_eq!(slugs(&out), vec!["a", "b", "c"]);
    }

    #[test]
    fn filter_roadmaps_single_tag() {
        let docs = vec![
            roadmap_doc("auth-rm", Some(&["auth"])),
            roadmap_doc("misc-rm", None),
        ];
        let out = filter_roadmaps(
            docs,
            &RoadmapFilter {
                tags: vec!["auth".to_string()],
            },
        );
        assert_eq!(slugs(&out), vec!["auth-rm"]);
    }

    #[test]
    fn filter_roadmaps_multiple_tags_are_anded() {
        let docs = vec![
            roadmap_doc("both", Some(&["bug", "ui", "perf"])),
            roadmap_doc("one", Some(&["bug"])),
        ];
        let out = filter_roadmaps(
            docs,
            &RoadmapFilter {
                tags: vec!["bug".to_string(), "ui".to_string()],
            },
        );
        assert_eq!(slugs(&out), vec!["both"]);
    }

    #[test]
    fn filter_roadmaps_drops_untagged() {
        let docs = vec![
            roadmap_doc("untagged", None),
            roadmap_doc("empty", Some(&[])),
        ];
        let out = filter_roadmaps(
            docs,
            &RoadmapFilter {
                tags: vec!["bug".to_string()],
            },
        );
        assert!(
            out.is_empty(),
            "expected no roadmaps, got {:?}",
            slugs(&out)
        );
    }

    #[test]
    fn filter_roadmaps_no_match_yields_empty() {
        let docs = vec![roadmap_doc("a", Some(&["bug"]))];
        let out = filter_roadmaps(
            docs,
            &RoadmapFilter {
                tags: vec!["nope".to_string()],
            },
        );
        assert!(out.is_empty());
    }

    #[test]
    fn computed_status_empty_is_not_started() {
        assert_eq!(computed_status(&[]), RoadmapStatus::NotStarted);
    }

    #[test]
    fn computed_status_all_done_is_done() {
        let statuses = [PhaseStatus::Done, PhaseStatus::Done];
        assert_eq!(computed_status(&statuses), RoadmapStatus::Done);
    }

    #[test]
    fn computed_status_done_and_wont_fix_is_done() {
        let statuses = [PhaseStatus::Done, PhaseStatus::WontFix];
        assert_eq!(computed_status(&statuses), RoadmapStatus::Done);
    }

    #[test]
    fn computed_status_mixed_terminal_and_not_started_is_in_progress() {
        let statuses = [PhaseStatus::Done, PhaseStatus::NotStarted];
        assert_eq!(computed_status(&statuses), RoadmapStatus::InProgress);
    }

    #[test]
    fn computed_status_any_in_progress_is_in_progress() {
        let statuses = [PhaseStatus::NotStarted, PhaseStatus::InProgress];
        assert_eq!(computed_status(&statuses), RoadmapStatus::InProgress);
    }

    #[test]
    fn computed_status_all_not_started_is_not_started() {
        let statuses = [PhaseStatus::NotStarted, PhaseStatus::NotStarted];
        assert_eq!(computed_status(&statuses), RoadmapStatus::NotStarted);
    }

    #[test]
    fn computed_status_only_blocked_is_not_started() {
        let statuses = [PhaseStatus::Blocked, PhaseStatus::Blocked];
        assert_eq!(computed_status(&statuses), RoadmapStatus::NotStarted);
    }

    #[test]
    fn computed_status_lone_needs_review_is_in_progress() {
        let statuses = [PhaseStatus::NeedsReview];
        assert_eq!(computed_status(&statuses), RoadmapStatus::InProgress);
    }

    #[test]
    fn computed_status_lone_reviewed_is_in_progress() {
        let statuses = [PhaseStatus::Reviewed];
        assert_eq!(computed_status(&statuses), RoadmapStatus::InProgress);
    }

    #[test]
    fn computed_status_not_started_and_needs_review_is_in_progress() {
        let statuses = [PhaseStatus::NotStarted, PhaseStatus::NeedsReview];
        assert_eq!(computed_status(&statuses), RoadmapStatus::InProgress);
    }

    #[test]
    fn computed_status_not_started_and_reviewed_is_in_progress() {
        let statuses = [PhaseStatus::NotStarted, PhaseStatus::Reviewed];
        assert_eq!(computed_status(&statuses), RoadmapStatus::InProgress);
    }

    #[test]
    fn roadmap_status_as_str_and_display() {
        assert_eq!(RoadmapStatus::NotStarted.as_str(), "not-started");
        assert_eq!(RoadmapStatus::InProgress.as_str(), "in-progress");
        assert_eq!(RoadmapStatus::Done.as_str(), "done");
        assert_eq!(RoadmapStatus::InProgress.to_string(), "in-progress");
    }

    #[test]
    fn update_roadmap_keeps_unknown_frontmatter() {
        use crate::ops::unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};

        let mut store = setup_store();
        create_roadmap(
            &mut store,
            CreateRoadmap {
                project: "acme",
                slug: "r",
                title: "R",
                ..Default::default()
            },
        )
        .unwrap();
        let path = rdm_core::paths::roadmap_path("acme", "r");
        add_unknown_keys(&mut store, &path);

        update_roadmap(
            &mut store,
            "acme",
            "r",
            BodyUpdate::Keep,
            PriorityUpdate::Set(Priority::High),
            TagsUpdate::Keep,
            TitleUpdate::Keep,
        )
        .unwrap();

        let frontmatter = stored_frontmatter(&store, &path);
        assert!(frontmatter.contains("priority: high\n"), "{frontmatter}");
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    }

    #[test]
    fn split_roadmap_keeps_unknown_frontmatter_on_renumbered_phases() {
        use crate::ops::unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};

        let mut store = setup_store();
        create_roadmap(
            &mut store,
            CreateRoadmap {
                project: "acme",
                slug: "src-map",
                title: "Source",
                ..Default::default()
            },
        )
        .unwrap();
        for (number, slug) in [(1, "a"), (2, "b"), (3, "c")] {
            crate::ops::phase::create_phase(
                rdm_core::builtin_kinds::builtin(),
                &mut store,
                crate::ops::phase::CreatePhase {
                    project: "acme",
                    roadmap: "src-map",
                    slug,
                    title: slug,
                    number: Some(number),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        for path in [
            rdm_core::paths::roadmap_path("acme", "src-map"),
            rdm_core::paths::phase_path("acme", "src-map", "b"),
            rdm_core::paths::phase_path("acme", "src-map", "c"),
        ] {
            add_unknown_keys(&mut store, &path);
        }

        // `b` moves to the new roadmap as phase 1; `c` stays, as phase 2,
        // both under their own stems.
        split_roadmap(
            &mut store,
            "acme",
            "src-map",
            "dst-map",
            "Destination",
            &["b".to_string()],
            None,
        )
        .unwrap();

        let moved =
            stored_frontmatter(&store, &rdm_core::paths::phase_path("acme", "dst-map", "b"));
        assert!(moved.starts_with("phase: 1\n"), "{moved}");
        assert!(moved.ends_with(BLOCK), "{moved}");
        let stayed =
            stored_frontmatter(&store, &rdm_core::paths::phase_path("acme", "src-map", "c"));
        assert!(stayed.starts_with("phase: 2\n"), "{stayed}");
        assert!(stayed.ends_with(BLOCK), "{stayed}");
        let source = stored_frontmatter(&store, &rdm_core::paths::roadmap_path("acme", "src-map"));
        assert!(source.contains("- rdm:phase/src-map/c\n"), "{source}");
        assert!(source.ends_with(BLOCK), "{source}");
    }
}
