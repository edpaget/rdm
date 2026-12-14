//! Document I/O primitives for plan repo data.
//!
//! These functions read and write plan repo documents (configs, roadmaps,
//! phases, tasks) through a [`Store`].  They have no dependency on
//! a [`Store`] and can be used standalone.

use crate::config::Config;
use crate::document::Document;
use crate::error::{Error, Result};
use crate::kind::AliasForm;
use crate::model::{Phase, Plan, Project, Review, Roadmap, Task};
use crate::store::{RelPath, Store, VersionedStore};

/// Parses the text of the document stored at `path`, so a frontmatter
/// failure names the document it came from.
///
/// For a kind whose loader lives outside `rdm-core` and reads the file
/// through its own path builder.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] naming `path` when the frontmatter is
/// malformed or does not fit `T`, or any other parse error
/// [`Document::parse`] reports.
pub fn parse_stored<T>(path: &RelPath, content: &str) -> Result<Document<T>>
where
    T: for<'de> serde::Deserialize<'de> + crate::document::DeclaredKeys,
{
    Document::parse(content).map_err(|err| match err {
        Error::FrontmatterParse(problem) => {
            Error::FrontmatterParse(problem.in_document(path.as_str()))
        }
        other => other,
    })
}

/// Parses the text the document stored at `path` had at revision `sha`, so a
/// frontmatter failure names that revision and not only a file that may be
/// fine as it stands now.
pub(crate) fn parse_stored_at<T>(path: &RelPath, sha: &str, content: &str) -> Result<Document<T>>
where
    T: for<'de> serde::Deserialize<'de> + crate::document::DeclaredKeys,
{
    parse_stored(path, content).map_err(|err| match err {
        Error::FrontmatterParse(problem) => Error::FrontmatterParse(problem.at_revision(sha)),
        other => other,
    })
}

/// Loads and parses `rdm.toml` from the plan repo root.
///
/// # Errors
///
/// Returns [`Error::ConfigNotFound`] if `rdm.toml` does not exist,
/// [`Error::Io`] on read failure, or [`Error::ConfigParse`] if the file
/// is not valid TOML.
pub fn load_config(store: &impl Store) -> Result<Config> {
    let path = crate::paths::config_path();
    if !store.exists(&path) {
        return Err(Error::ConfigNotFound);
    }
    let content = store.read(&path)?;
    Config::from_toml(&content)
}

/// Writes `rdm.toml` **through the store**, so the write is journaled like
/// any other.
///
/// This exists because `rdm.toml` used to be written by a raw `fs::write`
/// that bypassed the `Store` entirely. Under session-scoped committing a
/// store-bypassing write belongs to no changeset, so `rdm init --remote`'s
/// config commit would have become a silent no-op. Routing the write is the
/// fix; an exemption list is not.
///
/// Flushes immediately via [`Store::commit`], so the caller's very next
/// scoped commit carries the file.
///
/// # Errors
///
/// Returns [`Error::ConfigParse`] if the config cannot be serialized, or
/// [`Error::Io`] if the write or flush fails.
pub fn save_config(store: &mut impl Store, config: &Config) -> Result<()> {
    let toml_str = config.to_toml()?;
    store.write(&crate::paths::config_path(), toml_str)?;
    Ok(store.commit()?)
}

/// Loads and parses a project document from the store.
///
/// # Errors
///
/// Returns [`Error::ProjectNotFound`] if the project directory or
/// `project.md` does not exist, [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_project(store: &impl Store, name: &str) -> Result<Document<Project>> {
    let path = crate::paths::project_md_path(name);
    if !store.exists(&path) {
        return Err(Error::ProjectNotFound(name.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Loads and parses a roadmap document from the store.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the roadmap file does not exist,
/// [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_roadmap(store: &impl Store, project: &str, roadmap: &str) -> Result<Document<Roadmap>> {
    let path = crate::paths::roadmap_path(project, roadmap);
    if !store.exists(&path) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Whether phase `phase_stem` of active roadmap `roadmap` exists: its file
/// is there and the phase kind holds that path
/// ([`KindRegistry::holds`](crate::kind::KindRegistry::holds)). The stem
/// `roadmap` therefore never names a phase: its path is the roadmap's own
/// `roadmap.md`, which the roadmap kind holds.
#[must_use]
pub fn phase_exists(store: &impl Store, project: &str, roadmap: &str, phase_stem: &str) -> bool {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    phase_stored_at(store, crate::builtin_kinds::ACTIVE, &path)
}

/// Whether `path` exists and is where a phase is stored in `layout`.
fn phase_stored_at(store: &impl Store, layout: &str, path: &RelPath) -> bool {
    store.exists(path)
        && crate::builtin_kinds::builtin().holds(crate::builtin_kinds::PHASE, layout, path)
}

/// Loads and parses a phase document from the store.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase does not exist
/// ([`phase_exists`]; `roadmap` is never a phase), [`Error::Io`] on read
/// failure, or [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`]
/// if the YAML is invalid.
pub fn load_phase(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<Document<Phase>> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !phase_stored_at(store, crate::builtin_kinds::ACTIVE, &path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Loads and parses a task document from the store.
///
/// # Errors
///
/// Returns [`Error::TaskNotFound`] if the task file does not exist,
/// [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_task(store: &impl Store, project: &str, task_slug: &str) -> Result<Document<Task>> {
    let path = crate::paths::task_path(project, task_slug);
    if !store.exists(&path) {
        return Err(Error::TaskNotFound(task_slug.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Loads and parses an implementation-plan document from the store.
///
/// Parsing never validates the plan's `implements`/`supersedes` targets: a
/// plan whose implemented phase or task has been renamed or deleted (a
/// dangling reference) still loads, so renames never corrupt the plan store.
///
/// # Errors
///
/// Returns [`Error::PlanNotFound`] if the plan file does not exist,
/// [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_plan(store: &impl Store, project: &str, plan_slug: &str) -> Result<Document<Plan>> {
    let path = crate::paths::plan_path(project, plan_slug);
    if !store.exists(&path) {
        return Err(Error::PlanNotFound(plan_slug.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Loads and parses a review document from the store.
///
/// Loading validates stored change identity syntax without source access.
/// It does not check target existence: a review whose target
/// roadmap/phase/task has been renamed or deleted (a dangling target) still
/// loads successfully.
///
/// # Errors
///
/// Returns [`Error::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review file does not exist,
/// [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_review(store: &impl Store, project: &str, review_id: &str) -> Result<Document<Review>> {
    let path = crate::paths::review_path(project, review_id);
    if !store.exists(&path) {
        return Err(Error::ReviewNotFound(review_id.to_string()));
    }
    let content = store.read(&path)?;
    let doc: Document<Review> = parse_stored(&path, &content)?;
    doc.frontmatter.target.validate_stored_identity()?;
    Ok(doc)
}

/// Lists all reviews for a project, sorted by review id.
///
/// Returns `(id, Document<Review>)` tuples. Returns an empty vec if the
/// reviews directory doesn't exist. The readers of the review kind's typed
/// view (gates, plans, search, links) list with it; the reviews extension
/// filters it (`rdm_ext_reviews::ops::filter_reviews`).
///
/// # Errors
///
/// Returns [`Error::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ProjectNotFound`] if the project does not exist,
/// [`Error::Io`] if the directory cannot be read, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if a
/// review file has invalid frontmatter.
pub fn list_reviews(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Review>)>> {
    if !store.exists(&crate::paths::project_md_path(project)) {
        return Err(Error::ProjectNotFound(project.to_string()));
    }
    let mut reviews: Vec<(String, Document<Review>)> = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::REVIEW,
        Some(crate::builtin_kinds::ACTIVE),
        &[("project", project)],
    )? {
        let id = found.at.id().to_string();
        let doc = load_review(store, project, &id)?;
        reviews.push((id, doc));
    }
    reviews.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(reviews)
}

/// Lists all implementation plans for a project, sorted by slug.
///
/// Returns `(slug, Document<Plan>)` tuples. Returns an empty vec when the
/// project has no `plans/` directory yet, mirroring
/// [`list_tasks`] — a project that has never
/// had a plan is not an error. The readers of the plan kind's typed view
/// (phases, tasks, gates, reviews) list with it; the plans extension
/// filters it (`rdm_ext_plans::ops::filter_plans`).
///
/// # Errors
///
/// Returns [`Error::ProjectNotFound`] if the project doesn't exist,
/// [`Error::Io`] if the directory cannot be read, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if a plan file
/// has invalid frontmatter.
pub fn list_plans(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Plan>)>> {
    if !store.exists(&crate::paths::project_md_path(project)) {
        return Err(Error::ProjectNotFound(project.to_string()));
    }
    let mut plans: Vec<(String, Document<Plan>)> = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::PLAN,
        Some(crate::builtin_kinds::ACTIVE),
        &[("project", project)],
    )? {
        let slug = found.at.id().to_string();
        let doc = load_plan(store, project, &slug)?;
        plans.push((slug, doc));
    }
    plans.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(plans)
}

/// Lists all tasks for a project, sorted by slug: the task kind's typed
/// view, with no filter. The tasks extension filters it
/// (`rdm_ext_tasks::ops::filter_tasks`).
///
/// Returns `(slug, Document<Task>)` tuples. Returns an empty vec if the
/// tasks directory doesn't exist.
///
/// # Errors
///
/// Returns [`Error::Io`] if the directory cannot be read, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if a
/// task file has invalid frontmatter.
pub fn list_tasks(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Task>)>> {
    if !store.exists(&crate::paths::project_md_path(project)) {
        return Err(Error::ProjectNotFound(project.to_string()));
    }
    let mut tasks: Vec<(String, Document<Task>)> = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::TASK,
        Some(crate::builtin_kinds::ACTIVE),
        &[("project", project)],
    )? {
        let slug = found.at.id().to_string();
        let doc = load_task(store, project, &slug)?;
        tasks.push((slug, doc));
    }
    tasks.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(tasks)
}

/// Lists every active roadmap of a project, in slug order: the roadmap
/// kind's typed view, with no filter and no sort. The roadmaps extension
/// filters and sorts it (`rdm_ext_roadmaps::ops::roadmap::list_roadmaps`).
///
/// A directory without a `roadmap.md` (a leftover empty one, say) holds no
/// roadmap, so it is not listed.
///
/// # Errors
///
/// Returns [`Error::ProjectNotFound`] if the project doesn't exist,
/// [`Error::Io`] if the directory cannot be read, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if a
/// roadmap file has invalid frontmatter.
pub fn list_roadmaps(store: &impl Store, project: &str) -> Result<Vec<Document<Roadmap>>> {
    if !store.exists(&crate::paths::project_md_path(project)) {
        return Err(Error::ProjectNotFound(project.to_string()));
    }
    let mut roadmaps = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::ROADMAP,
        Some(crate::builtin_kinds::ACTIVE),
        &[("project", project)],
    )? {
        roadmaps.push(load_roadmap(store, project, found.at.id())?);
    }
    Ok(roadmaps)
}

/// Lists all phases of an active roadmap, sorted by phase number: the phase
/// kind's typed view.
///
/// Returns `(stem, Document<Phase>)` tuples.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`Error::Io`] if the directory cannot be read, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if a
/// phase file has invalid frontmatter.
pub fn list_phases(
    store: &impl Store,
    project: &str,
    roadmap: &str,
) -> Result<Vec<(String, Document<Phase>)>> {
    if !store.exists(&crate::paths::roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let mut phases: Vec<(String, Document<Phase>)> = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::PHASE,
        Some(crate::builtin_kinds::ACTIVE),
        &[("project", project), ("roadmap", roadmap)],
    )? {
        let stem = found.at.var("stem").unwrap_or_default().to_string();
        let doc = load_phase(store, project, roadmap, &stem)?;
        phases.push((stem, doc));
    }
    phases.sort_by_key(|(_, doc)| doc.frontmatter.phase);
    Ok(phases)
}

/// Lists archived roadmaps in a project.
///
/// Returns an empty vec if the archive directory doesn't exist.
///
/// # Errors
///
/// Returns [`Error::Io`] on read failure, or frontmatter errors
/// if any archived roadmap file is malformed.
pub fn list_archived_roadmaps(store: &impl Store, project: &str) -> Result<Vec<Document<Roadmap>>> {
    let mut roadmaps = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::ROADMAP,
        Some(crate::builtin_kinds::ARCHIVE),
        &[("project", project)],
    )? {
        roadmaps.push(load_archived_roadmap(store, project, found.at.id())?);
    }
    Ok(roadmaps)
}

/// Lists phases in an archived roadmap, sorted by phase number.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the archived roadmap doesn't exist,
/// or frontmatter/IO errors if phase files are malformed or unreadable.
pub fn list_archived_phases(
    store: &impl Store,
    project: &str,
    roadmap: &str,
) -> Result<Vec<(String, Document<Phase>)>> {
    if !store.exists(&crate::paths::archived_roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let mut phases: Vec<(String, Document<Phase>)> = Vec::new();
    for found in crate::builtin_kinds::builtin().enumerate(
        store,
        crate::builtin_kinds::PHASE,
        Some(crate::builtin_kinds::ARCHIVE),
        &[("project", project), ("roadmap", roadmap)],
    )? {
        let stem = found.at.var("stem").unwrap_or_default().to_string();
        let doc = load_archived_phase(store, project, roadmap, &stem)?;
        phases.push((stem, doc));
    }
    phases.sort_by_key(|(_, doc)| doc.frontmatter.phase);
    Ok(phases)
}

/// Resolves a phase identifier of an active roadmap to a file stem, through
/// the phase kind's `stem` aliases, in this order:
///
/// 1. **A phase number** looks the phase up by number: every phase file of
///    the roadmap is read, and the first in file-name order whose `phase`
///    field holds the number gives the stem.
/// 2. **An exact stem**: an identifier naming a phase file stands for it.
/// 3. **A legacy remainder**: a `phase-<n>-<slug>` identifier naming no
///    file stands for the bare `<slug>` phase when that one exists,
///    whatever `<n>` is.
/// 4. **Pass-through**: anything else is returned as-is for downstream
///    validation, so a stem that names no phase is not an error here.
///
/// Only a number or a `phase-<n>-<slug>` identifier reads the store. The
/// legacy alias runs one way: `<slug>` never finds a `phase-<n>-<slug>`
/// file. Neither `roadmap` nor `phase-<n>-roadmap` ever resolves to the
/// roadmap's own `roadmap.md`, which is never a phase ([`phase_exists`]).
///
/// # Errors
///
/// Only a numeric `identifier` can fail. Returns
/// [`Error::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`Error::Io`] if the roadmap's directory or one of its phase files
/// cannot be read,
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if any phase
/// file of the roadmap — before or after the match — has no frontmatter
/// or frontmatter that does not parse as a phase (the
/// [`Error::FrontmatterParse`] names the file), or
/// [`Error::PhaseNotFound`] if no phase of the roadmap has that number.
pub fn resolve_phase_stem(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    identifier: &str,
) -> Result<String> {
    match phase_alias_form(identifier) {
        None => return Ok(identifier.to_string()),
        Some(AliasForm::U32 { .. }) => {
            if !store.exists(&crate::paths::roadmap_path(project, roadmap)) {
                return Err(Error::RoadmapNotFound(roadmap.to_string()));
            }
        }
        Some(AliasForm::NumberedPrefix { .. }) => {}
    }
    resolve_alias_in(
        store,
        project,
        roadmap,
        crate::builtin_kinds::ACTIVE,
        identifier,
    )
}

/// Resolves a phase identifier of an archived roadmap to a file stem,
/// through the phase kind's `stem` alias over the archive layout — the
/// same alias [`resolve_phase_stem`] reads over the active one.
///
/// The resolution order is [`resolve_phase_stem`]'s: a number by `phase:`,
/// an exact stem, a legacy `phase-<n>-<slug>` remainder, then
/// pass-through; `roadmap` is never a phase.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the archived roadmap doesn't
/// exist; for a number, as [`resolve_phase_stem`] over the archived
/// roadmap's phases, or [`Error::PhaseNotFound`] if none holds it.
pub fn resolve_archived_phase_stem(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    identifier: &str,
) -> Result<String> {
    if !store.exists(&crate::paths::archived_roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    if phase_alias_form(identifier).is_none() {
        return Ok(identifier.to_string());
    }
    resolve_alias_in(
        store,
        project,
        roadmap,
        crate::builtin_kinds::ARCHIVE,
        identifier,
    )
}

/// The form of the phase kind's `stem` alias `identifier` is spelled in — a
/// phase number or a legacy `phase-<n>-<slug>` stem — or `None` for an
/// identifier that stands for itself.
fn phase_alias_form(identifier: &str) -> Option<AliasForm> {
    crate::builtin_kinds::builtin()
        .kind(crate::builtin_kinds::PHASE)
        .and_then(|kind| kind.alias_for("stem", identifier))
        .map(|alias| alias.form)
}

/// The stem the phase kind's `stem` alias resolves `identifier` to among
/// `roadmap`'s phases in `layout`, or [`Error::PhaseNotFound`].
fn resolve_alias_in(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    layout: &str,
    identifier: &str,
) -> Result<String> {
    crate::builtin_kinds::builtin()
        .resolve_alias(
            store,
            crate::builtin_kinds::PHASE,
            layout,
            &[("project", project), ("roadmap", roadmap)],
            "stem",
            identifier,
        )?
        .ok_or_else(|| Error::PhaseNotFound(identifier.to_string()))
}

/// Lists the plans implementing `target`, slug-sorted.
///
/// Both the caller's `target` and each plan's stored `implements` are
/// folded by [`crate::item_ref::canonical_item_ref`] first, so
/// `phase/auth/2` and `phase/auth/phase-2-ship` name the same item here
/// exactly as they do for `rdm backlinks`. This is the back-reference
/// `phase show` and `task show` list under `plans`.
///
/// Returns an empty vec (never an `Io` error) when the project has no
/// `plans/` directory yet.
///
/// # Errors
///
/// Same as [`list_plans`], plus any genuine store failure while folding a
/// numeric phase stem.
pub fn plans_implementing(
    store: &impl Store,
    project: &str,
    target: &crate::item_ref::ItemRef,
) -> Result<Vec<(String, Document<Plan>)>> {
    let wanted = crate::item_ref::canonical_item_ref(store, project, target)?;
    let mut kept = Vec::new();
    for (slug, doc) in list_plans(store, project)? {
        let actual =
            crate::item_ref::canonical_item_ref(store, project, &doc.frontmatter.implements)?;
        if actual == wanted {
            kept.push((slug, doc));
        }
    }
    Ok(kept)
}

/// Lists the `change/<sha>` reviews whose `implements` names `plan/<slug>`,
/// in review-id order.
///
/// This is the plan-side view of the link a change review records: `rdm
/// plan show` surfaces it as `change_reviews`, kept distinct from the
/// reviews *on* the plan document itself, and the `reviewed` gate reads it
/// for its precondition (b).
///
/// # Errors
///
/// Returns [`Error::ProjectNotFound`] if the project doesn't exist,
/// [`Error::Io`] if the reviews directory cannot be read, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if a review
/// file has invalid frontmatter.
pub fn change_reviews_for_plan(
    store: &impl Store,
    project: &str,
    slug: &str,
) -> Result<Vec<(String, Document<Review>)>> {
    let wanted = crate::item_ref::ItemRef::Plan {
        slug: slug.to_string(),
    };
    let mut out: Vec<(String, Document<Review>)> = list_reviews(store, project)?
        .into_iter()
        .filter(|(_, doc)| {
            matches!(
                doc.frontmatter.target,
                crate::model::ReviewTarget::Change { .. }
            ) && doc
                .frontmatter
                .implements
                .as_ref()
                .is_some_and(|r| r == &wanted)
        })
        .collect();
    out.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(out)
}

/// Loads and parses an archived roadmap document from the store.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the archived roadmap file does not
/// exist, [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_archived_roadmap(
    store: &impl Store,
    project: &str,
    roadmap: &str,
) -> Result<Document<Roadmap>> {
    let path = crate::paths::archived_roadmap_path(project, roadmap);
    if !store.exists(&path) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Loads and parses a phase document within an archived roadmap.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the archived phase file does not
/// exist or is not a phase's (`roadmap` is never a phase), [`Error::Io`]
/// on read failure, or [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`]
/// if the YAML is invalid.
pub fn load_archived_phase(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<Document<Phase>> {
    let path = crate::paths::archived_phase_path(project, roadmap, phase_stem);
    if !phase_stored_at(store, crate::builtin_kinds::ARCHIVE, &path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Loads a roadmap document with its body read at a specific git revision.
///
/// Metadata (frontmatter) reflects the current state, but the body is the
/// content that was present at `sha`. Use this to inspect "what did this
/// look like back then" without rewriting the rest of the document.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the roadmap does not currently
/// exist, [`Error::RevisionUnknown`] if `sha` is not a known revision,
/// [`Error::BodyAtRevisionMissing`] if `sha` exists but the roadmap file
/// is not present at that revision, [`Error::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_roadmap_at(
    store: &impl VersionedStore,
    project: &str,
    roadmap: &str,
    sha: &str,
) -> Result<Document<Roadmap>> {
    let mut doc = load_roadmap(store, project, roadmap)?;
    let path = crate::paths::roadmap_path(project, roadmap);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Roadmap>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Loads a phase document with its body read at a specific git revision.
///
/// Metadata reflects the current state; only the body is replaced with the
/// version from `sha`.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase does not currently exist,
/// [`Error::RevisionUnknown`] if `sha` is not a known revision,
/// [`Error::BodyAtRevisionMissing`] if `sha` exists but the phase file is
/// not present at that revision, [`Error::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_phase_at(
    store: &impl VersionedStore,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    sha: &str,
) -> Result<Document<Phase>> {
    let mut doc = load_phase(store, project, roadmap, phase_stem)?;
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Phase>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Loads a task document with its body read at a specific git revision.
///
/// Metadata reflects the current state; only the body is replaced with the
/// version from `sha`.
///
/// # Errors
///
/// Returns [`Error::TaskNotFound`] if the task does not currently exist,
/// [`Error::RevisionUnknown`] if `sha` is not a known revision,
/// [`Error::BodyAtRevisionMissing`] if `sha` exists but the task file is
/// not present at that revision, [`Error::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_task_at(
    store: &impl VersionedStore,
    project: &str,
    task_slug: &str,
    sha: &str,
) -> Result<Document<Task>> {
    let mut doc = load_task(store, project, task_slug)?;
    let path = crate::paths::task_path(project, task_slug);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Task>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Loads a plan document with its body read at a specific git revision.
///
/// Metadata reflects the current state; only the body is replaced with the
/// version from `sha`.
///
/// # Errors
///
/// Returns [`Error::PlanNotFound`] if the plan does not currently exist,
/// [`Error::RevisionUnknown`] if `sha` is not a known revision,
/// [`Error::BodyAtRevisionMissing`] if `sha` exists but the plan file is
/// not present at that revision, [`Error::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_plan_at(
    store: &impl VersionedStore,
    project: &str,
    plan_slug: &str,
    sha: &str,
) -> Result<Document<Plan>> {
    let mut doc = load_plan(store, project, plan_slug)?;
    let path = crate::paths::plan_path(project, plan_slug);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Plan>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Writes a roadmap document to the store.
///
/// A roadmap is written with its `phases` and `dependencies` spelled as
/// `rdm:` links, so the write also raises the repo's `min_rdm_version` to
/// [`links_min_rdm_version`](crate::config::links_min_rdm_version), staged
/// alongside the roadmap.
///
/// # Errors
///
/// Returns [`Error::Io`] if writing fails,
/// [`Error::FrontmatterParse`] if the frontmatter cannot be serialized,
/// [`Error::LinksFloorConfigParse`] if `rdm.toml` is not valid TOML, so its
/// `min_rdm_version` cannot be raised, or [`Error::InvalidConfigValue`] if
/// its `min_rdm_version` is malformed. Nothing is staged on either refusal.
pub fn write_roadmap(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    doc: &Document<Roadmap>,
) -> Result<()> {
    let path = crate::paths::roadmap_path(project, roadmap);
    let content = doc.render()?;
    ensure_links_min_rdm_version(store)?;
    store.write(&path, content)?;
    Ok(())
}

/// Raises `rdm.toml`'s `min_rdm_version` to the first release that reads
/// link-spelled references, staging the edit through `store` only when the
/// declared value is lower. A store without `rdm.toml` is left alone.
///
/// # Errors
///
/// Returns [`Error::LinksFloorConfigParse`] if `rdm.toml` is not valid
/// TOML, [`Error::InvalidConfigValue`] if its `min_rdm_version` is
/// malformed, or [`Error::Io`] if reading or writing it fails.
///
/// Public so the tasks extension's `promote_task` (`rdm_ext_tasks::ops`),
/// which writes a link-spelled roadmap directly, raises the floor exactly
/// as [`write_roadmap`] does.
pub fn ensure_links_min_rdm_version(store: &mut impl Store) -> Result<()> {
    if let Some(raised) = links_floor_raise(store)? {
        store.write(&crate::paths::config_path(), raised)?;
    }
    Ok(())
}

/// The text `rdm.toml` takes once its `min_rdm_version` is raised to the
/// first release that reads link-spelled references, or `None` when the
/// store has no `rdm.toml` or its value is that high already. Nothing is
/// written.
///
/// # Errors
///
/// Returns [`Error::LinksFloorConfigParse`] if `rdm.toml` is not valid
/// TOML, [`Error::InvalidConfigValue`] if its `min_rdm_version` is
/// malformed, or [`Error::Io`] if reading it fails.
pub(crate) fn links_floor_raise(store: &impl Store) -> Result<Option<String>> {
    let path = crate::paths::config_path();
    if !store.exists(&path) {
        return Ok(None);
    }
    let current = store.read(&path)?;
    let floor = crate::config::links_min_rdm_version();
    crate::config::raise_min_rdm_version(&current, &floor).map_err(|err| match err {
        Error::ConfigParse(source) => Error::LinksFloorConfigParse {
            path: path.as_str().to_string(),
            source,
        },
        other => other,
    })
}

/// Writes a phase document to the store.
///
/// # Errors
///
/// Returns [`Error::Io`] if writing fails, or
/// [`Error::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_phase(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    doc: &Document<Phase>,
) -> Result<()> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

/// Writes a task document to the store.
///
/// # Errors
///
/// Returns [`Error::Io`] if writing fails, or
/// [`Error::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_task(
    store: &mut impl Store,
    project: &str,
    task_slug: &str,
    doc: &Document<Task>,
) -> Result<()> {
    let path = crate::paths::task_path(project, task_slug);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

/// Writes an implementation-plan document to the store.
///
/// # Errors
///
/// Returns [`Error::Io`] if writing fails, or
/// [`Error::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_plan(
    store: &mut impl Store,
    project: &str,
    plan_slug: &str,
    doc: &Document<Plan>,
) -> Result<()> {
    let path = crate::paths::plan_path(project, plan_slug);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

/// Writes a review document to the store.
///
/// # Errors
///
/// Returns [`Error::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::Io`] if writing fails, or
/// [`Error::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_review(
    store: &mut impl Store,
    project: &str,
    review_id: &str,
    doc: &Document<Review>,
) -> Result<()> {
    doc.frontmatter.target.validate_stored_identity()?;
    let path = crate::paths::review_path(project, review_id);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_ref::ItemRef;
    use crate::model::{PhaseStatus, TaskStatus};
    use crate::store::MemoryStore;

    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        // Write a minimal config
        store
            .write(
                &crate::paths::config_path(),
                "default_project = \"test\"\n".to_string(),
            )
            .unwrap();
        // Write a project file
        let project_doc = Document {
            frontmatter: Project {
                name: "test".to_string(),
                title: "Test Project".to_string(),
                source: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        };
        store
            .write(
                &crate::paths::project_md_path("test"),
                project_doc.render().unwrap(),
            )
            .unwrap();
        store
    }

    #[test]
    fn load_config_returns_parsed_config() {
        let store = setup_store();
        let config = load_config(&store).unwrap();
        assert_eq!(config.default_project.as_deref(), Some("test"));
    }

    #[test]
    fn load_config_not_found() {
        let store = MemoryStore::new();
        assert!(matches!(load_config(&store), Err(Error::ConfigNotFound)));
    }

    #[test]
    fn load_project_returns_parsed_project() {
        let store = setup_store();
        let doc = load_project(&store, "test").unwrap();
        assert_eq!(doc.frontmatter.title, "Test Project");
    }

    #[test]
    fn load_project_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_project(&store, "nonexistent"),
            Err(Error::ProjectNotFound(_))
        ));
    }

    #[test]
    fn write_and_load_roadmap_round_trip() {
        let mut store = setup_store();
        let doc = Document {
            frontmatter: Roadmap {
                project: "test".to_string(),
                roadmap: "alpha".to_string(),
                title: "Alpha".to_string(),
                phases: vec![],
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: "Roadmap body.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_roadmap(&mut store, "test", "alpha", &doc).unwrap();
        let loaded = load_roadmap(&store, "test", "alpha").unwrap();
        assert_eq!(loaded.frontmatter.title, "Alpha");
        assert_eq!(loaded.body, "Roadmap body.\n");
    }

    fn linked_roadmap() -> Document<Roadmap> {
        Document {
            frontmatter: Roadmap {
                project: "test".to_string(),
                roadmap: "alpha".to_string(),
                title: "Alpha".to_string(),
                phases: vec!["phase-1-a".to_string()],
                dependencies: Some(vec!["beta".to_string()]),
                priority: None,
                tags: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    fn rdm_toml(store: &MemoryStore) -> String {
        store.read(&crate::paths::config_path()).unwrap()
    }

    #[test]
    fn writing_a_roadmap_stamps_the_links_min_rdm_version_once() {
        let mut store = setup_store();
        store.commit().unwrap();
        write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap();

        let stamped = format!(
            "min_rdm_version = \"{}\"\ndefault_project = \"test\"\n",
            crate::config::links_min_rdm_version()
        );
        assert_eq!(rdm_toml(&store), stamped);
        let written = store
            .read(&crate::paths::roadmap_path("test", "alpha"))
            .unwrap();
        assert!(
            written.contains("- rdm:phase/alpha/phase-1-a\n"),
            "{written}"
        );
        assert!(written.contains("- rdm:roadmap/beta\n"), "{written}");
        store.commit().unwrap();

        // A second write leaves rdm.toml unstaged: only the roadmap changes.
        let mut doc = linked_roadmap();
        doc.frontmatter.title = "Alpha 2".to_string();
        write_roadmap(&mut store, "test", "alpha", &doc).unwrap();
        store.commit().unwrap();
        let last = store.revisions_of(&crate::paths::config_path()).unwrap();
        assert_eq!(
            last.len(),
            2,
            "rdm.toml committed by setup and first write only"
        );
    }

    #[test]
    fn writing_a_roadmap_never_lowers_min_rdm_version() {
        let mut store = setup_store();
        let higher = "min_rdm_version = \"9.0.0\"\n# keep\n".to_string();
        store
            .write(&crate::paths::config_path(), higher.clone())
            .unwrap();
        write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap();
        assert_eq!(rdm_toml(&store), higher);
    }

    #[test]
    fn writing_a_roadmap_into_a_repo_with_unparseable_rdm_toml_is_refused_and_stages_nothing() {
        let mut store = setup_store();
        let broken = "default_project = \"test\"\ninvalid = [\n".to_string();
        store
            .write(&crate::paths::config_path(), broken.clone())
            .unwrap();
        store.commit().unwrap();
        let head = store.head_sha().unwrap();

        let err = write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap_err();
        let Error::LinksFloorConfigParse { ref path, .. } = err else {
            panic!("expected LinksFloorConfigParse, got {err:?}");
        };
        assert_eq!(path, "rdm.toml");
        let message = err.to_string();
        for needle in ["rdm.toml", "min_rdm_version", "fix the TOML syntax"] {
            assert!(message.contains(needle), "{needle} missing from: {message}");
        }

        assert!(!store.exists(&crate::paths::roadmap_path("test", "alpha")));
        assert_eq!(rdm_toml(&store), broken);
        store.commit().unwrap();
        assert_eq!(
            store.head_sha().unwrap(),
            head,
            "the refusal staged a change"
        );
    }

    #[test]
    fn writing_a_roadmap_without_rdm_toml_creates_none() {
        let mut store = MemoryStore::new();
        write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap();
        assert!(!store.exists(&crate::paths::config_path()));
    }

    #[test]
    fn reading_a_bare_spelled_roadmap_stages_nothing() {
        let mut store = setup_store();
        store
            .write(
                &crate::paths::roadmap_path("test", "alpha"),
                "---\nproject: test\nroadmap: alpha\ntitle: Alpha\nphases:\n- phase-1-a\ndependencies:\n- beta\n---\n"
                    .to_string(),
            )
            .unwrap();
        store.commit().unwrap();
        let head = store.head_sha().unwrap();

        let loaded = load_roadmap(&store, "test", "alpha").unwrap();
        assert_eq!(loaded.frontmatter.phases, vec!["phase-1-a".to_string()]);
        assert_eq!(
            loaded.frontmatter.dependencies,
            Some(vec!["beta".to_string()])
        );
        crate::io::list_roadmaps(&store, "test").unwrap();
        crate::io::list_phases(&store, "test", "alpha").unwrap();

        store.commit().unwrap();
        assert_eq!(store.head_sha().unwrap(), head, "a read staged a change");
    }

    #[test]
    fn load_roadmap_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_roadmap(&store, "test", "nonexistent"),
            Err(Error::RoadmapNotFound(_))
        ));
    }

    #[test]
    fn write_and_load_phase_round_trip() {
        let mut store = setup_store();
        let doc = Document {
            frontmatter: Phase {
                phase: 1,
                title: "Phase One".to_string(),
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
            body: "Phase body.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_phase(&mut store, "test", "alpha", "phase-1-one", &doc).unwrap();
        let loaded = load_phase(&store, "test", "alpha", "phase-1-one").unwrap();
        assert_eq!(loaded.frontmatter.title, "Phase One");
        assert_eq!(loaded.frontmatter.phase, 1);
        assert_eq!(loaded.body, "Phase body.\n");
    }

    #[test]
    fn load_phase_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_phase(&store, "test", "alpha", "phase-99-nope"),
            Err(Error::PhaseNotFound(_))
        ));
    }

    #[test]
    fn write_and_load_task_round_trip() {
        let mut store = setup_store();
        let doc = Document {
            frontmatter: Task {
                project: "test".to_string(),
                title: "Fix bug".to_string(),
                status: TaskStatus::Open,
                priority: crate::model::Priority::Medium,
                created: chrono::Local::now().date_naive(),
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: "Task body.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_task(&mut store, "test", "fix-bug", &doc).unwrap();
        let loaded = load_task(&store, "test", "fix-bug").unwrap();
        assert_eq!(loaded.frontmatter.title, "Fix bug");
        assert_eq!(loaded.body, "Task body.\n");
    }

    #[test]
    fn load_task_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_task(&store, "test", "nonexistent"),
            Err(Error::TaskNotFound(_))
        ));
    }

    fn sample_review(id: &str) -> Document<crate::model::Review> {
        use crate::model::{
            Anchor, Review, ReviewComment, ReviewCommentStatus, ReviewState, ReviewTarget, Verdict,
        };
        use chrono::TimeZone;
        Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Phase {
                    roadmap: "alpha".to_string(),
                    stem: "phase-1-one".to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: chrono::Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: Some(chrono::Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
                created_commit: Some("a1b2c3d".to_string()),
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::TextQuote {
                        quote: "quoted".to_string(),
                        prefix: "before ".to_string(),
                        suffix: " after".to_string(),
                    }),
                    body: "Tighten this.".to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: "Review summary.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    #[test]
    fn write_and_load_review_round_trip() {
        let mut store = setup_store();
        let doc = sample_review("2026-07-01-1430-a1b2");
        write_review(&mut store, "test", "2026-07-01-1430-a1b2", &doc).unwrap();
        let loaded = load_review(&store, "test", "2026-07-01-1430-a1b2").unwrap();
        assert_eq!(loaded.frontmatter, doc.frontmatter);
        assert_eq!(loaded.body, "Review summary.\n");
    }

    fn run_time(s: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .with_timezone(&chrono::Utc)
    }

    #[test]
    fn load_review_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_review(&store, "test", "nonexistent"),
            Err(Error::ReviewNotFound(_))
        ));
    }

    #[test]
    fn load_archived_roadmap_returns_parsed_roadmap() {
        let mut store = setup_store();
        let doc = Document {
            frontmatter: Roadmap {
                project: "test".to_string(),
                roadmap: "alpha".to_string(),
                title: "Alpha".to_string(),
                phases: vec![],
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: "Archived roadmap body.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let path = crate::paths::archived_roadmap_path("test", "alpha");
        store.write(&path, doc.render().unwrap()).unwrap();

        let loaded = load_archived_roadmap(&store, "test", "alpha").unwrap();
        assert_eq!(loaded.frontmatter.title, "Alpha");
        assert_eq!(loaded.body, "Archived roadmap body.\n");
    }

    #[test]
    fn load_archived_roadmap_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_archived_roadmap(&store, "test", "nonexistent"),
            Err(Error::RoadmapNotFound(_))
        ));
    }

    #[test]
    fn load_archived_phase_returns_parsed_phase() {
        let mut store = setup_store();
        let doc = Document {
            frontmatter: Phase {
                phase: 1,
                title: "Phase One".to_string(),
                status: PhaseStatus::Done,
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
            body: "Archived phase body.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let path = crate::paths::archived_phase_path("test", "alpha", "phase-1-one");
        store.write(&path, doc.render().unwrap()).unwrap();

        let loaded = load_archived_phase(&store, "test", "alpha", "phase-1-one").unwrap();
        assert_eq!(loaded.frontmatter.title, "Phase One");
        assert_eq!(loaded.frontmatter.phase, 1);
        assert_eq!(loaded.body, "Archived phase body.\n");
    }

    #[test]
    fn load_archived_phase_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_archived_phase(&store, "test", "alpha", "phase-99-nope"),
            Err(Error::PhaseNotFound(_))
        ));
    }

    // -- the roadmap and phase kinds' readers --

    /// Writes roadmap `slug` and its phases `(number, stem)` in `layout`.
    fn seed_layout(store: &mut MemoryStore, layout: &str, slug: &str, phases: &[(u32, &str)]) {
        use crate::builtin_kinds::{PHASE, ROADMAP, builtin};
        let roadmap = Document {
            frontmatter: Roadmap {
                project: "test".to_string(),
                roadmap: slug.to_string(),
                title: slug.to_string(),
                phases: phases.iter().map(|(_, stem)| (*stem).to_string()).collect(),
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let bound = [("project", "test"), ("roadmap", slug)];
        let path = builtin().path(ROADMAP, layout, &bound).unwrap();
        store.write(&path, roadmap.render().unwrap()).unwrap();
        for (number, stem) in phases {
            let phase = Document {
                frontmatter: Phase {
                    phase: *number,
                    title: (*stem).to_string(),
                    status: PhaseStatus::Done,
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
                unknown: crate::document::UnknownKeys::default(),
            };
            let path = builtin()
                .path(PHASE, layout, &[bound[0], bound[1], ("stem", stem)])
                .unwrap();
            store.write(&path, phase.render().unwrap()).unwrap();
        }
    }

    fn stems(phases: Vec<(String, Document<Phase>)>) -> Vec<String> {
        phases.into_iter().map(|(stem, _)| stem).collect()
    }

    #[test]
    fn list_roadmaps_lists_every_active_roadmap_in_slug_order() {
        let mut store = setup_store();
        seed_layout(&mut store, crate::builtin_kinds::ACTIVE, "beta", &[]);
        seed_layout(&mut store, crate::builtin_kinds::ACTIVE, "alpha", &[]);
        seed_layout(&mut store, crate::builtin_kinds::ARCHIVE, "old", &[]);
        let slugs: Vec<String> = list_roadmaps(&store, "test")
            .unwrap()
            .into_iter()
            .map(|doc| doc.frontmatter.roadmap)
            .collect();
        assert_eq!(slugs, ["alpha", "beta"]);
        assert!(matches!(
            list_roadmaps(&store, "nope"),
            Err(Error::ProjectNotFound(_))
        ));
    }

    #[test]
    fn list_phases_and_archived_phases_sort_by_number() {
        let mut store = setup_store();
        let phases = [(2, "phase-2-b"), (10, "phase-10-c"), (1, "phase-1-a")];
        seed_layout(&mut store, crate::builtin_kinds::ACTIVE, "alpha", &phases);
        seed_layout(&mut store, crate::builtin_kinds::ARCHIVE, "old", &phases);
        let order = ["phase-1-a", "phase-2-b", "phase-10-c"];
        assert_eq!(stems(list_phases(&store, "test", "alpha").unwrap()), order);
        assert_eq!(
            stems(list_archived_phases(&store, "test", "old").unwrap()),
            order
        );
        let archived: Vec<String> = list_archived_roadmaps(&store, "test")
            .unwrap()
            .into_iter()
            .map(|doc| doc.frontmatter.roadmap)
            .collect();
        assert_eq!(archived, ["old"]);
        assert!(matches!(
            list_phases(&store, "test", "old"),
            Err(Error::RoadmapNotFound(_))
        ));
        assert!(matches!(
            list_archived_phases(&store, "test", "alpha"),
            Err(Error::RoadmapNotFound(_))
        ));
    }

    #[test]
    fn an_archived_phase_number_resolves_through_the_alias() {
        let mut store = setup_store();
        seed_layout(
            &mut store,
            crate::builtin_kinds::ARCHIVE,
            "old",
            &[(1, "phase-1-a"), (2, "phase-2-b")],
        );
        assert_eq!(
            resolve_archived_phase_stem(&store, "test", "old", "2").unwrap(),
            "phase-2-b"
        );
    }

    #[test]
    fn an_unknown_archived_phase_number_is_not_found() {
        let mut store = setup_store();
        seed_layout(
            &mut store,
            crate::builtin_kinds::ARCHIVE,
            "old",
            &[(1, "phase-1-a")],
        );
        assert!(matches!(
            resolve_archived_phase_stem(&store, "test", "old", "9"),
            Err(Error::PhaseNotFound(id)) if id == "9"
        ));
    }

    #[test]
    fn a_missing_archived_roadmap_is_not_found() {
        let mut store = setup_store();
        seed_layout(
            &mut store,
            crate::builtin_kinds::ACTIVE,
            "alpha",
            &[(1, "phase-1-a")],
        );
        for identifier in ["1", "phase-1-a"] {
            assert!(matches!(
                resolve_archived_phase_stem(&store, "test", "alpha", identifier),
                Err(Error::RoadmapNotFound(slug)) if slug == "alpha"
            ));
        }
    }

    #[test]
    fn an_archived_phase_stem_passes_through() {
        let mut store = setup_store();
        seed_layout(
            &mut store,
            crate::builtin_kinds::ARCHIVE,
            "old",
            &[(1, "phase-1-a")],
        );
        assert_eq!(
            resolve_archived_phase_stem(&store, "test", "old", "phase-9-unknown").unwrap(),
            "phase-9-unknown"
        );
    }

    #[test]
    fn an_active_phase_number_resolves_and_a_stem_passes_through() {
        let mut store = setup_store();
        seed_layout(
            &mut store,
            crate::builtin_kinds::ACTIVE,
            "alpha",
            &[(1, "phase-1-a")],
        );
        assert_eq!(
            resolve_phase_stem(&store, "test", "alpha", "1").unwrap(),
            "phase-1-a"
        );
        assert_eq!(
            resolve_phase_stem(&store, "test", "nope", "phase-1-a").unwrap(),
            "phase-1-a"
        );
        assert!(matches!(
            resolve_phase_stem(&store, "test", "nope", "1"),
            Err(Error::RoadmapNotFound(_))
        ));
        assert!(matches!(
            resolve_phase_stem(&store, "test", "alpha", "2"),
            Err(Error::PhaseNotFound(_))
        ));
    }

    /// The stem `identifier` resolves to in `layout`'s roadmap `slug`.
    fn resolved_in(store: &MemoryStore, layout: &str, slug: &str, identifier: &str) -> String {
        if layout == crate::builtin_kinds::ACTIVE {
            resolve_phase_stem(store, "test", slug, identifier).unwrap()
        } else {
            resolve_archived_phase_stem(store, "test", slug, identifier).unwrap()
        }
    }

    /// Loads phase `stem` of `layout`'s roadmap `slug`.
    fn loaded_in(
        store: &MemoryStore,
        layout: &str,
        slug: &str,
        stem: &str,
    ) -> Result<Document<Phase>> {
        if layout == crate::builtin_kinds::ACTIVE {
            load_phase(store, "test", slug, stem)
        } else {
            load_archived_phase(store, "test", slug, stem)
        }
    }

    #[test]
    fn a_legacy_identifier_names_a_bare_phase_and_never_the_reverse() {
        use crate::builtin_kinds::{ACTIVE, ARCHIVE};
        for layout in [ACTIVE, ARCHIVE] {
            // Only the bare file: every spelling names it.
            let mut store = setup_store();
            seed_layout(&mut store, layout, "bare", &[(3, "foo")]);
            for identifier in ["foo", "phase-1-foo", "phase-9-foo", "3"] {
                let stem = resolved_in(&store, layout, "bare", identifier);
                assert_eq!(stem, "foo", "{layout} {identifier}");
                assert_eq!(
                    loaded_in(&store, layout, "bare", &stem)
                        .unwrap()
                        .frontmatter
                        .phase,
                    3
                );
            }

            // Only the legacy file: the bare slug does not find it.
            let mut store = setup_store();
            seed_layout(&mut store, layout, "legacy", &[(1, "phase-1-foo")]);
            for identifier in ["phase-1-foo", "1"] {
                assert_eq!(
                    resolved_in(&store, layout, "legacy", identifier),
                    "phase-1-foo",
                    "{layout} {identifier}"
                );
            }
            assert_eq!(resolved_in(&store, layout, "legacy", "foo"), "foo");
            assert!(matches!(
                loaded_in(&store, layout, "legacy", "foo"),
                Err(Error::PhaseNotFound(stem)) if stem == "foo"
            ));

            // Both files: each spelling names its own.
            let mut store = setup_store();
            seed_layout(
                &mut store,
                layout,
                "both",
                &[(1, "phase-1-foo"), (2, "foo")],
            );
            assert_eq!(
                resolved_in(&store, layout, "both", "phase-1-foo"),
                "phase-1-foo"
            );
            assert_eq!(resolved_in(&store, layout, "both", "foo"), "foo");

            // A mixed roadmap.
            let mut store = setup_store();
            seed_layout(&mut store, layout, "mixed", &[(1, "phase-1-a"), (2, "b")]);
            assert_eq!(resolved_in(&store, layout, "mixed", "phase-4-b"), "b");
            assert_eq!(resolved_in(&store, layout, "mixed", "2"), "b");
            assert_eq!(resolved_in(&store, layout, "mixed", "1"), "phase-1-a");
            assert_eq!(
                resolved_in(&store, layout, "mixed", "phase-1-a"),
                "phase-1-a"
            );
        }
    }

    #[test]
    fn roadmap_is_never_a_phase() {
        use crate::builtin_kinds::{ACTIVE, ARCHIVE};
        for layout in [ACTIVE, ARCHIVE] {
            let mut store = setup_store();
            seed_layout(&mut store, layout, "alpha", &[(1, "phase-1-a")]);
            for identifier in ["roadmap", "phase-1-roadmap"] {
                let stem = resolved_in(&store, layout, "alpha", identifier);
                assert!(
                    matches!(
                        loaded_in(&store, layout, "alpha", &stem),
                        Err(Error::PhaseNotFound(_))
                    ),
                    "{layout} {identifier}"
                );
            }
        }
        let mut store = setup_store();
        seed_layout(&mut store, ACTIVE, "alpha", &[(1, "phase-1-a")]);
        assert!(!phase_exists(&store, "test", "alpha", "roadmap"));
        assert!(phase_exists(&store, "test", "alpha", "phase-1-a"));
        assert!(!phase_exists(&store, "test", "alpha", "phase-2-b"));
        // The roadmap's own file is still there.
        assert!(store.exists(&crate::paths::roadmap_path("test", "alpha")));
    }

    #[test]
    fn a_legacy_identifier_on_a_missing_roadmap_passes_through() {
        let store = setup_store();
        assert_eq!(
            resolve_phase_stem(&store, "test", "nope", "phase-1-a").unwrap(),
            "phase-1-a"
        );
    }

    // -- load_*_at history-aware loaders --

    fn seed_roadmap(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Roadmap {
                project: "test".to_string(),
                roadmap: "alpha".to_string(),
                title: "Alpha".to_string(),
                phases: Vec::new(),
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: body.to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_roadmap(store, "test", "alpha", &doc).unwrap();
    }

    fn seed_phase(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Phase {
                phase: 1,
                title: "One".to_string(),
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
            body: body.to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_phase(store, "test", "alpha", "phase-1-one", &doc).unwrap();
    }

    fn seed_task(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Task {
                project: "test".to_string(),
                title: "Fix".to_string(),
                status: TaskStatus::Open,
                priority: crate::model::Priority::Medium,
                created: chrono::NaiveDate::from_ymd_opt(2026, 5, 1).unwrap(),
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: body.to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_task(store, "test", "fix", &doc).unwrap();
    }

    #[test]
    fn load_roadmap_at_returns_historical_body() {
        let mut store = setup_store();
        seed_roadmap(&mut store, "v1-body");
        store.commit().unwrap();
        let old = store.head_sha().unwrap();
        seed_roadmap(&mut store, "v2-body");
        store.commit().unwrap();

        let loaded = load_roadmap_at(&store, "test", "alpha", &old).unwrap();
        assert_eq!(loaded.frontmatter.title, "Alpha");
        assert_eq!(loaded.body, "v1-body\n");
    }

    #[test]
    fn load_roadmap_at_revision_unknown() {
        let mut store = setup_store();
        seed_roadmap(&mut store, "body");
        store.commit().unwrap();
        let err = load_roadmap_at(&store, "test", "alpha", "mem-nope").unwrap_err();
        assert!(matches!(err, Error::RevisionUnknown { .. }), "got {err:?}");
    }

    #[test]
    fn load_roadmap_at_missing_at_revision() {
        let mut store = setup_store();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_roadmap(&mut store, "body");
        store.commit().unwrap();
        let err = load_roadmap_at(&store, "test", "alpha", &pre).unwrap_err();
        assert!(
            matches!(err, Error::BodyAtRevisionMissing { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn load_phase_at_returns_historical_body() {
        let mut store = setup_store();
        seed_phase(&mut store, "v1-phase");
        store.commit().unwrap();
        let old = store.head_sha().unwrap();
        seed_phase(&mut store, "v2-phase");
        store.commit().unwrap();
        let loaded = load_phase_at(&store, "test", "alpha", "phase-1-one", &old).unwrap();
        assert_eq!(loaded.body, "v1-phase\n");
    }

    #[test]
    fn load_phase_at_revision_unknown() {
        let mut store = setup_store();
        seed_phase(&mut store, "body");
        store.commit().unwrap();
        let err = load_phase_at(&store, "test", "alpha", "phase-1-one", "mem-nope").unwrap_err();
        assert!(matches!(err, Error::RevisionUnknown { .. }));
    }

    #[test]
    fn load_phase_at_missing_at_revision() {
        let mut store = setup_store();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_phase(&mut store, "body");
        store.commit().unwrap();
        let err = load_phase_at(&store, "test", "alpha", "phase-1-one", &pre).unwrap_err();
        assert!(matches!(err, Error::BodyAtRevisionMissing { .. }));
    }

    #[test]
    fn load_task_at_returns_historical_body() {
        let mut store = setup_store();
        seed_task(&mut store, "v1-task");
        store.commit().unwrap();
        let old = store.head_sha().unwrap();
        seed_task(&mut store, "v2-task");
        store.commit().unwrap();
        let loaded = load_task_at(&store, "test", "fix", &old).unwrap();
        assert_eq!(loaded.body, "v1-task\n");
    }

    #[test]
    fn load_task_at_revision_unknown() {
        let mut store = setup_store();
        seed_task(&mut store, "body");
        store.commit().unwrap();
        let err = load_task_at(&store, "test", "fix", "mem-nope").unwrap_err();
        assert!(matches!(err, Error::RevisionUnknown { .. }));
    }

    #[test]
    fn load_task_at_missing_at_revision() {
        let mut store = setup_store();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_task(&mut store, "body");
        store.commit().unwrap();
        let err = load_task_at(&store, "test", "fix", &pre).unwrap_err();
        assert!(matches!(err, Error::BodyAtRevisionMissing { .. }));
    }

    fn seed_plan(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Plan {
                project: "test".to_string(),
                plan: "design".to_string(),
                title: "Design".to_string(),
                implements: ItemRef::Task {
                    slug: "fix".to_string(),
                },
                supersedes: None,
                status: crate::model::PlanStatus::Draft,
                created: chrono::NaiveDate::from_ymd_opt(2026, 5, 1).unwrap(),
                updated: chrono::NaiveDate::from_ymd_opt(2026, 5, 1).unwrap(),
            },
            body: body.to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        write_plan(store, "test", "design", &doc).unwrap();
    }

    #[test]
    fn load_plan_at_returns_historical_body() {
        let mut store = setup_store();
        seed_plan(&mut store, "v1-plan");
        store.commit().unwrap();
        let old = store.head_sha().unwrap();
        seed_plan(&mut store, "v2-plan");
        let mut current = load_plan(&store, "test", "design").unwrap();
        current.frontmatter.title = "Design v2".to_string();
        write_plan(&mut store, "test", "design", &current).unwrap();
        store.commit().unwrap();
        let loaded = load_plan_at(&store, "test", "design", &old).unwrap();
        // Metadata stays current; only the body is historical.
        assert_eq!(loaded.frontmatter.title, "Design v2");
        assert_eq!(loaded.body, "v1-plan\n");
    }

    #[test]
    fn load_plan_at_revision_unknown() {
        let mut store = setup_store();
        seed_plan(&mut store, "body");
        store.commit().unwrap();
        let err = load_plan_at(&store, "test", "design", "mem-nope").unwrap_err();
        assert!(matches!(err, Error::RevisionUnknown { .. }), "got {err:?}");
    }

    #[test]
    fn load_plan_at_missing_at_revision() {
        let mut store = setup_store();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_plan(&mut store, "body");
        store.commit().unwrap();
        let err = load_plan_at(&store, "test", "design", &pre).unwrap_err();
        assert!(
            matches!(err, Error::BodyAtRevisionMissing { .. }),
            "got {err:?}"
        );
    }

    // -- malformed frontmatter names the document and the problem --

    const PHASE_FILE: &str = "projects/test/roadmaps/alpha/phase-1-one.md";

    /// A phase whose `status` is not a phase status: a type error on line 4
    /// of the file.
    const MISTYPED_PHASE: &str = "---\nphase: 1\ntitle: One\nstatus: nearly\n---\n\nBody.\n";

    /// A phase whose title opens a quote that never closes: a syntax error
    /// the reader places at the opening quote, on line 3 of the file.
    const UNTERMINATED_PHASE: &str = "---\nphase: 1\ntitle: \"One\nstatus: done\n---\n\nBody.\n";

    fn write_phase_file(store: &mut MemoryStore, content: &str) {
        store
            .write(
                &crate::paths::phase_path("test", "alpha", "phase-1-one"),
                content.to_string(),
            )
            .unwrap();
    }

    fn frontmatter_error(err: Error) -> crate::error::FrontmatterError {
        match err {
            Error::FrontmatterParse(problem) => problem,
            other => panic!("expected Error::FrontmatterParse, got {other:?}"),
        }
    }

    #[test]
    fn a_mistyped_phase_names_its_document_the_problem_and_the_line() {
        let mut store = setup_store();
        write_phase_file(&mut store, MISTYPED_PHASE);

        let err = load_phase(&store, "test", "alpha", "phase-1-one").unwrap_err();
        let message = err.to_string();
        let problem = frontmatter_error(err);

        assert_eq!(problem.document(), Some(PHASE_FILE));
        assert_eq!(problem.revision(), None);
        assert!(
            problem.problem().contains("unknown variant `nearly`"),
            "{problem:?}"
        );
        assert_eq!(problem.line(), Some(4));
        assert_eq!(problem.column(), Some(9));
        assert!(
            message.starts_with(&format!("failed to parse frontmatter in {PHASE_FILE}: ")),
            "{message}"
        );
        assert!(message.contains(problem.problem()), "{message}");
        assert!(message.ends_with(" at line 4, column 9"), "{message}");
    }

    #[test]
    fn a_phase_with_broken_yaml_names_its_document_the_problem_and_the_line() {
        let mut store = setup_store();
        write_phase_file(&mut store, UNTERMINATED_PHASE);

        let err = load_phase(&store, "test", "alpha", "phase-1-one").unwrap_err();
        let message = err.to_string();
        let problem = frontmatter_error(err);

        assert_eq!(problem.document(), Some(PHASE_FILE));
        assert!(!problem.problem().is_empty());
        assert_eq!(problem.line(), Some(3));
        assert!(problem.column().is_some());
        assert!(message.contains(PHASE_FILE), "{message}");
        assert!(message.contains(problem.problem()), "{message}");
        assert!(message.contains(" at line 3, column "), "{message}");
    }

    #[test]
    fn a_bare_string_parse_names_no_document() {
        for (content, line) in [(MISTYPED_PHASE, 4), (UNTERMINATED_PHASE, 3)] {
            let err = Document::<Phase>::parse(content).unwrap_err();
            let message = err.to_string();
            let problem = frontmatter_error(err);

            assert_eq!(problem.document(), None);
            assert_eq!(problem.line(), Some(line));
            assert!(
                message.starts_with("failed to parse frontmatter: "),
                "{message}"
            );
        }
    }

    #[test]
    fn a_malformed_historical_revision_names_its_document() {
        let mut store = setup_store();
        write_phase_file(&mut store, MISTYPED_PHASE);
        store.commit().unwrap();
        let broken = store.head_sha().unwrap();
        seed_phase(&mut store, "repaired");
        store.commit().unwrap();

        let err = load_phase_at(&store, "test", "alpha", "phase-1-one", &broken).unwrap_err();
        let message = err.to_string();
        let problem = frontmatter_error(err);

        assert_eq!(problem.document(), Some(PHASE_FILE));
        // The file as it stands is fine: the revision says where to look.
        assert_eq!(problem.revision(), Some(broken.as_str()));
        assert!(
            problem.problem().contains("unknown variant `nearly`"),
            "{problem:?}"
        );
        assert_eq!(problem.line(), Some(4));
        assert!(
            message.starts_with(&format!(
                "failed to parse frontmatter in {PHASE_FILE} at {broken}: "
            )),
            "{message}"
        );
    }

    #[test]
    fn a_frontmatter_line_counts_from_the_top_of_the_file() {
        // Blank lines ahead of the opening delimiter push every line down.
        let content = format!("\n\n{MISTYPED_PHASE}");
        let problem = frontmatter_error(Document::<Phase>::parse(&content).unwrap_err());
        assert_eq!(problem.line(), Some(6));
    }

    #[test]
    fn a_frontmatter_position_is_a_place_in_the_file_as_it_is_written() {
        // The reader is handed a rewritten text in both: a raw U+2028 read
        // as a line break, and a bare word quoted. Neither moves the place.
        let cases = [
            (
                "---\nphase: 1\ntitle: 'a\u{2028}  b'\nstatus: nearly\n---\n",
                " at line 4, column 9",
            ),
            (
                "---\n{phase: 1, title: 0X1F, status: nearly}\n---\n",
                " at line 2, column 33",
            ),
        ];
        for (content, position) in cases {
            let mut store = setup_store();
            write_phase_file(&mut store, content);

            let message = load_phase(&store, "test", "alpha", "phase-1-one")
                .unwrap_err()
                .to_string();
            assert!(message.contains("unknown variant `nearly`"), "{message}");
            assert!(message.ends_with(position), "{message}");
        }
    }

    // -- files the previous writer wrote --
    //
    // Each constant is a whole file as `serde_yaml` wrote it: the text was
    // generated once, while that writer was the one in use, and is kept as
    // written. It is never generated again; the writer in use now lays the
    // same documents out differently. `\u{2028}` stands for the raw
    // character, which that writer put in the file unescaped.

    const PREVIOUS_PROJECT: &str = "\
---
name: rdm
title: 'Roadmaps: the tool'
source:
  repo: https://example.com/rdm.git
  default_branch: main
---

The project.
";

    const PREVIOUS_ROADMAP: &str = "\
---
project: rdm
roadmap: alpha
title: 'Writer''s block: a roadmap'
phases:
- phase-1-one
- phase-2-two
dependencies:
- 1_000
priority: high
tags:
- yes
- on
- nan
- 'true'
- 0X1F
- ''
---

The roadmap.
";

    const PREVIOUS_PHASE: &str = "\
---
phase: 3
title: |2-
   Indented first line
  and a second
status: blocked
tags:
- '0755'
- 1e999
completed: 2026-03-13
commit: abc1234
difficulty: hard
model: large
blocked_reason: |
  Waiting on upstream.
  See the tracker.
gate_override:
  reason: |+
    Reviewed by hand.

  actor: ed
  at: 2026-01-02
---

## Context

Details.
";

    const PREVIOUS_TASK: &str = "\
---
project: rdm
title: 'Split the\u{2028}  parser'
status: wont-fix
priority: high
created: 2026-03-14
tags:
- parser
close_reason: |
  Superseded by the roadmap.
---

The task.
";

    const PREVIOUS_PLAN: &str = "\
---
project: rdm
plan: impl-parser
title: \"Ends in a space \\nthen goes on\"
implements: rdm:phase/alpha/phase-3-three
supersedes: rdm:plan/impl-parser-v1
status: approved
created: 2026-03-14
updated: 2026-03-15
---

## Approach

Details.
";

    const PREVIOUS_REVIEW: &str = "\
---
id: 2026-11-11-2018-af41
author: ed@example.com
target:
  kind: change
  head: 12345e6789012345678901234567890123456789
  base: abcdef0123456789abcdef0123456789abcdef01
state: submitted
verdict: request-changes
created: 2026-09-24T15:30:12Z
submitted: 2026-09-24T15:31:00Z
created_commit: abc1234
implements: rdm:plan/impl-parser
change_branch: roadmap/alpha
comments:
- id: 1
  doc:
    kind: phase
    stem: phase-3-three
  status: open
  anchor:
    anchor_type: text-quote
    quote: '## Acceptance Criteria'
    prefix: |+
      right?

    suffix: |2-


      - [ ] Criterion
  body: |
    Tighten this.

    It contradicts step 3.
  reply: |-
    Done.
    See the next commit.
- id: 2
  status: addressed
  applied_commit: beefcafe
  anchor:
    anchor_type: line-range
    start_line: 3
    end_line: 9
    snippet: |
      let x = 1;
      let y\u{2028}      = 2;
  anchor_state: relocated
  intended_path: src/lib.rs
  body: A one-line body.
  reply: \"Tab\\there, next-line\\Nthere.\"
- id: 3
  status: open
  anchor:
    anchor_type: file-quote
    path: rdm-core/src/io.rs
    quote: fn main() {}
    occurrence: 2
    start_line: 1
    end_line: 4
  body: Another one.
- id: 4
  status: open
  anchor:
    anchor_type: heading-path
    depth: 3
    extra: {}
    label: a string
    parent: null
    path: []
    pinned: true
    ratio: 1.0
    span:
      from: 2
      note: kept
    weight: 1e300
  body: |
    The last comment.
---

Overall summary.
";

    const PREVIOUS_REVIEW_WITHOUT_COMMENTS: &str = "\
---
id: 2026-07-01-0900-c3d4
author: '@ed'
target:
  kind: task
  slug: fix-login
state: draft
created: 2026-07-01T09:00:00Z
comments: []
---

Draft in progress.
";

    fn day(date: &str) -> chrono::NaiveDate {
        date.parse().unwrap()
    }

    fn strings<const N: usize>(values: [&str; N]) -> Vec<String> {
        values.map(str::to_string).to_vec()
    }

    /// What [`PREVIOUS_PROJECT`] holds.
    fn previous_project() -> Document<Project> {
        Document {
            frontmatter: Project {
                name: "rdm".to_string(),
                title: "Roadmaps: the tool".to_string(),
                source: Some(crate::model::Source {
                    repo: "https://example.com/rdm.git".to_string(),
                    default_branch: Some("main".to_string()),
                }),
            },
            body: "The project.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_ROADMAP`] holds.
    fn previous_roadmap() -> Document<Roadmap> {
        Document {
            frontmatter: Roadmap {
                project: "rdm".to_string(),
                roadmap: "alpha".to_string(),
                title: "Writer's block: a roadmap".to_string(),
                phases: strings(["phase-1-one", "phase-2-two"]),
                dependencies: Some(strings(["1_000"])),
                priority: Some(crate::model::Priority::High),
                tags: Some(strings(["yes", "on", "nan", "true", "0X1F", ""])),
            },
            body: "The roadmap.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_PHASE`] holds.
    fn previous_phase() -> Document<Phase> {
        use crate::model::{Difficulty, GateOverride, ModelTier};
        Document {
            frontmatter: Phase {
                phase: 3,
                title: " Indented first line\nand a second".to_string(),
                status: PhaseStatus::Blocked,
                tags: Some(strings(["0755", "1e999"])),
                completed: Some(day("2026-03-13")),
                commit: Some("abc1234".to_string()),
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: Some(Difficulty::Hard),
                model: Some(ModelTier::Large),
                blocked_reason: Some("Waiting on upstream.\nSee the tracker.\n".to_string()),
                gate_override: Some(GateOverride {
                    reason: "Reviewed by hand.\n\n".to_string(),
                    actor: "ed".to_string(),
                    at: day("2026-01-02"),
                }),
            },
            body: "## Context\n\nDetails.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_TASK`] is read to. Two readings are inherited and
    /// differ from what was written: the U+2028 in the title is a line
    /// break, which a quoted scalar folds to a space, and `close_reason`,
    /// the last value of the frontmatter, has lost its final line break.
    fn previous_task() -> Document<Task> {
        Document {
            frontmatter: Task {
                project: "rdm".to_string(),
                title: "Split the parser".to_string(),
                status: TaskStatus::WontFix,
                priority: crate::model::Priority::High,
                created: day("2026-03-14"),
                tags: Some(strings(["parser"])),
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: Some("Superseded by the roadmap.".to_string()),
                gate_override: None,
            },
            body: "The task.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_PLAN`] holds.
    fn previous_plan() -> Document<Plan> {
        use crate::model::PlanStatus;
        Document {
            frontmatter: Plan {
                project: "rdm".to_string(),
                plan: "impl-parser".to_string(),
                title: "Ends in a space \nthen goes on".to_string(),
                implements: ItemRef::Phase {
                    roadmap: "alpha".to_string(),
                    stem: "phase-3-three".to_string(),
                },
                supersedes: Some(ItemRef::Plan {
                    slug: "impl-parser-v1".to_string(),
                }),
                status: PlanStatus::Approved,
                created: day("2026-03-14"),
                updated: day("2026-03-15"),
            },
            body: "## Approach\n\nDetails.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_REVIEW`] is read to. Two readings are inherited and
    /// differ from what was written: the U+2028 in the second comment's
    /// snippet is a line break, and the last comment's body, the last value
    /// of the frontmatter, has lost its final line break.
    fn previous_review() -> Document<Review> {
        use crate::model::{
            Anchor, AnchorState, CommentDoc, CommentDocKind, ReviewComment, ReviewCommentStatus,
            ReviewState, ReviewTarget, Verdict,
        };
        let comment = |id: u32, anchor: Anchor, body: &str| ReviewComment {
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: Some(anchor),
            anchor_state: None,
            intended_path: None,
            document: None,
            body: body.to_string(),
            reply: None,
        };
        Document {
            frontmatter: Review {
                id: "2026-11-11-2018-af41".to_string(),
                author: "ed@example.com".to_string(),
                target: ReviewTarget::Change {
                    head: "12345e6789012345678901234567890123456789".to_string(),
                    base: Some("abcdef0123456789abcdef0123456789abcdef01".to_string()),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: run_time("2026-09-24T15:30:12Z"),
                submitted: Some(run_time("2026-09-24T15:31:00Z")),
                created_commit: Some("abc1234".to_string()),
                implements: Some(ItemRef::Plan {
                    slug: "impl-parser".to_string(),
                }),
                change_branch: Some("roadmap/alpha".to_string()),
                follows: None,
                comments: vec![
                    ReviewComment {
                        doc: Some(CommentDoc {
                            kind: CommentDocKind::Phase,
                            stem: "phase-3-three".to_string(),
                        }),
                        reply: Some("Done.\nSee the next commit.".to_string()),
                        ..comment(
                            1,
                            Anchor::TextQuote {
                                quote: "## Acceptance Criteria".to_string(),
                                prefix: "right?\n\n".to_string(),
                                suffix: "\n\n- [ ] Criterion".to_string(),
                            },
                            "Tighten this.\n\nIt contradicts step 3.\n",
                        )
                    },
                    ReviewComment {
                        status: ReviewCommentStatus::Addressed,
                        applied_commit: Some("beefcafe".to_string()),
                        anchor_state: Some(AnchorState::Unknown("relocated".to_string())),
                        intended_path: Some("src/lib.rs".to_string()),
                        reply: Some("Tab\there, next-line\u{85}there.".to_string()),
                        ..comment(
                            2,
                            Anchor::LineRange {
                                start_line: 3,
                                end_line: 9,
                                snippet: "let x = 1;\nlet y\n= 2;\n".to_string(),
                            },
                            "A one-line body.",
                        )
                    },
                    comment(
                        3,
                        Anchor::FileQuote {
                            path: "rdm-core/src/io.rs".to_string(),
                            quote: "fn main() {}".to_string(),
                            occurrence: 2,
                            start_line: 1,
                            end_line: 4,
                        },
                        "Another one.",
                    ),
                    comment(
                        4,
                        Anchor::Unknown {
                            anchor_type: "heading-path".to_string(),
                            raw: serde_json::json!({
                                "anchor_type": "heading-path",
                                "depth": 3,
                                "extra": {},
                                "label": "a string",
                                "parent": null,
                                "path": [],
                                "pinned": true,
                                "ratio": 1.0,
                                "span": {"from": 2, "note": "kept"},
                                "weight": 1e300,
                            }),
                        },
                        "The last comment.",
                    ),
                ],
            },
            body: "Overall summary.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_REVIEW_WITHOUT_COMMENTS`] holds.
    fn previous_review_without_comments() -> Document<Review> {
        use crate::model::{ReviewState, ReviewTarget};
        Document {
            frontmatter: Review {
                id: "2026-07-01-0900-c3d4".to_string(),
                author: "@ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: run_time("2026-07-01T09:00:00Z"),
                submitted: None,
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                comments: vec![],
            },
            body: "Draft in progress.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    /// Whether a file the previous writer wrote holds a string in single
    /// quotes, which the writer in use now puts in double quotes.
    #[derive(Clone, Copy, PartialEq)]
    enum Quotes {
        Single,
        DoubleOnly,
    }

    /// Stores `file`, a file the previous writer wrote, at `path` and
    /// asserts that it is read to `expected`, that writing what was read
    /// and reading it again gives the same document, and that writing that
    /// a second time leaves the stored bytes as the first write left them.
    /// A file that holds single quotes is not written back as it was: the
    /// first write reformats it, and only the first.
    fn assert_previous_file_keeps_its_document<T>(
        path: &RelPath,
        file: &str,
        quotes: Quotes,
        expected: &Document<T>,
        load: impl Fn(&MemoryStore) -> Result<Document<T>>,
        write: impl Fn(&mut MemoryStore, &Document<T>) -> Result<()>,
    ) where
        T: PartialEq + std::fmt::Debug,
    {
        let mut store = MemoryStore::new();
        store.write(path, file.to_string()).unwrap();

        let loaded = load(&store).unwrap();
        assert_eq!(&loaded, expected, "{path}: as the previous writer left it");

        write(&mut store, &loaded).unwrap();
        let first = store.read(path).unwrap();
        let reloaded = load(&store).unwrap();
        assert_eq!(&reloaded, expected, "{path}: once rewritten\n{first}");
        if quotes == Quotes::Single {
            assert_ne!(first, file, "{path}: rewritten as it was");
        }

        write(&mut store, &reloaded).unwrap();
        let second = store.read(path).unwrap();
        assert_eq!(second, first, "{path}: written a second time");
    }

    #[test]
    fn a_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        // A project has no `write_project`: its row renders the document
        // and stores the text itself.
        let project = crate::paths::project_md_path("rdm");
        assert_previous_file_keeps_its_document(
            &project,
            PREVIOUS_PROJECT,
            Quotes::Single,
            &previous_project(),
            |store| Document::parse(&store.read(&project)?),
            |store, doc| Ok(store.write(&project, doc.render()?)?),
        );
        assert_previous_file_keeps_its_document(
            &crate::paths::roadmap_path("rdm", "alpha"),
            PREVIOUS_ROADMAP,
            Quotes::Single,
            &previous_roadmap(),
            |store| load_roadmap(store, "rdm", "alpha"),
            |store, doc| write_roadmap(store, "rdm", "alpha", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::paths::phase_path("rdm", "alpha", "phase-3-three"),
            PREVIOUS_PHASE,
            Quotes::Single,
            &previous_phase(),
            |store| load_phase(store, "rdm", "alpha", "phase-3-three"),
            |store, doc| write_phase(store, "rdm", "alpha", "phase-3-three", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::paths::task_path("rdm", "split-the-parser"),
            PREVIOUS_TASK,
            Quotes::Single,
            &previous_task(),
            |store| load_task(store, "rdm", "split-the-parser"),
            |store, doc| write_task(store, "rdm", "split-the-parser", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::paths::plan_path("rdm", "impl-parser"),
            PREVIOUS_PLAN,
            Quotes::DoubleOnly,
            &previous_plan(),
            |store| load_plan(store, "rdm", "impl-parser"),
            |store, doc| write_plan(store, "rdm", "impl-parser", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::paths::review_path("rdm", "2026-11-11-2018-af41"),
            PREVIOUS_REVIEW,
            Quotes::Single,
            &previous_review(),
            |store| load_review(store, "rdm", "2026-11-11-2018-af41"),
            |store, doc| write_review(store, "rdm", "2026-11-11-2018-af41", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::paths::review_path("rdm", "2026-07-01-0900-c3d4"),
            PREVIOUS_REVIEW_WITHOUT_COMMENTS,
            Quotes::Single,
            &previous_review_without_comments(),
            |store| load_review(store, "rdm", "2026-07-01-0900-c3d4"),
            |store, doc| write_review(store, "rdm", "2026-07-01-0900-c3d4", doc),
        );
    }

    /// The plan kind's typed-view readers: [`list_plans`] and
    /// [`plans_implementing`], over plans written as typed views.
    mod plan_readers {
        use super::*;
        use crate::model::PlanStatus;

        /// The `test` project with roadmap `auth` (phase 2 `phase-2-ship`),
        /// the item a plan below implements.
        fn setup_store() -> MemoryStore {
            let mut store = super::setup_store();
            write_roadmap(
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
                    unknown: crate::document::UnknownKeys::default(),
                },
            )
            .unwrap();
            write_phase(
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
                    unknown: crate::document::UnknownKeys::default(),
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

        /// Writes draft plan `slug` implementing `implements`, as stored.
        fn create(store: &mut MemoryStore, slug: &str, implements: ItemRef) -> Result<()> {
            let day = chrono::NaiveDate::from_ymd_opt(2026, 7, 1).unwrap();
            write_plan(
                store,
                "test",
                slug,
                &Document {
                    frontmatter: Plan {
                        project: "test".to_string(),
                        plan: slug.to_string(),
                        title: "A plan".to_string(),
                        implements,
                        supersedes: None,
                        status: PlanStatus::Draft,
                        created: day,
                        updated: day,
                    },
                    body: "## Approach\n\nDetails.\n".to_string(),
                    unknown: crate::document::UnknownKeys::default(),
                },
            )
        }

        #[test]
        fn list_plans_missing_dir_is_empty() {
            let store = setup_store();
            assert!(list_plans(&store, "test").unwrap().is_empty());
        }

        #[test]
        fn list_plans_is_slug_sorted() {
            let mut store = setup_store();
            for slug in ["zz-last", "aa-first", "mm-middle"] {
                create(&mut store, slug, task_ref()).unwrap();
            }
            let slugs: Vec<String> = list_plans(&store, "test")
                .unwrap()
                .into_iter()
                .map(|(s, _)| s)
                .collect();
            assert_eq!(slugs, ["aa-first", "mm-middle", "zz-last"]);
        }

        #[test]
        fn plans_implementing_matches_across_numeric_and_canonical_stems() {
            let mut store = setup_store();
            // Stored in the numeric form...
            create(
                &mut store,
                "impl-numeric",
                ItemRef::Phase {
                    roadmap: "auth".to_string(),
                    stem: "2".to_string(),
                },
            )
            .unwrap();
            // ...and via the canonical form.
            create(
                &mut store,
                "impl-canonical",
                ItemRef::Phase {
                    roadmap: "auth".to_string(),
                    stem: "phase-2-ship".to_string(),
                },
            )
            .unwrap();
            // A plan on an unrelated item must not match.
            create(&mut store, "impl-login", task_ref()).unwrap();

            for query in ["2", "phase-2-ship"] {
                let found = plans_implementing(
                    &store,
                    "test",
                    &ItemRef::Phase {
                        roadmap: "auth".to_string(),
                        stem: query.to_string(),
                    },
                )
                .unwrap();
                let slugs: Vec<String> = found.into_iter().map(|(s, _)| s).collect();
                assert_eq!(slugs, ["impl-canonical", "impl-numeric"], "query {query}");
            }
        }

        #[test]
        fn plans_implementing_is_empty_for_an_unimplemented_item() {
            let mut store = setup_store();
            create(&mut store, "impl-login", task_ref()).unwrap();
            let found = plans_implementing(
                &store,
                "test",
                &ItemRef::Phase {
                    roadmap: "auth".to_string(),
                    stem: "phase-2-ship".to_string(),
                },
            )
            .unwrap();
            assert!(found.is_empty());
        }
    }
}
