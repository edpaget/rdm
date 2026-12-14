//! Phase operations.

use chrono::Local;

use crate::builtin_kinds::{ACTIVE, PHASE, builtin};
use crate::document::Document;
use crate::error::{Error, Result};
use crate::model::{Phase, PhaseStatus};
use crate::ops::update::{
    BodyUpdate, DifficultyUpdate, GateOverrideUpdate, ModelTierUpdate, ReasonUpdate, TagsUpdate,
    TitleUpdate,
};
use crate::store::Store;

/// Lists all phases in a roadmap, sorted by phase number.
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
    let roadmap_file = crate::paths::roadmap_path(project, roadmap);
    if !store.exists(&roadmap_file) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }

    let mut phases: Vec<(String, Document<Phase>)> = Vec::new();
    for found in builtin().enumerate(
        store,
        PHASE,
        Some(ACTIVE),
        &[("project", project), ("roadmap", roadmap)],
    )? {
        let stem = found.at.var("stem").unwrap_or_default().to_string();
        let doc = crate::io::load_phase(store, project, roadmap, &stem)?;
        phases.push((stem, doc));
    }
    phases.sort_by_key(|(_, doc)| doc.frontmatter.phase);
    Ok(phases)
}

/// Criteria for narrowing a roadmap's phase list (e.g. [`list_phases`]
/// output).
///
/// The default value keeps every phase.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhaseFilter {
    /// Keep only the "active work" group — phases whose status
    /// [`is_active`](PhaseStatus::is_active) (in-progress, needs-review, or
    /// reviewed). `false` keeps every status.
    pub active: bool,
}

/// Returns whether `phase` satisfies every populated criterion in `filter`.
pub fn phase_matches(phase: &Phase, filter: &PhaseFilter) -> bool {
    !filter.active || phase.status.is_active()
}

/// Filters `phases` to those satisfying `filter`, preserving order.
///
/// An owned convenience wrapper over [`phase_matches`] for callers holding
/// [`list_phases`] output.
pub fn filter_phases(
    phases: Vec<(String, Document<Phase>)>,
    filter: &PhaseFilter,
) -> Vec<(String, Document<Phase>)> {
    phases
        .into_iter()
        .filter(|(_, doc)| phase_matches(&doc.frontmatter, filter))
        .collect()
}

/// Request describing a new phase to create.
///
/// Only `project`, `roadmap`, `slug`, and `title` are required for a minimal
/// phase; the remaining fields default via [`Default`] (`number` auto-assigns,
/// `body`/`tags` are empty, and `difficulty`/`model` default to
/// [`DifficultyUpdate::Keep`]/[`ModelTierUpdate::Keep`]), so callers can write
/// `CreatePhase { project, roadmap, slug, title, ..Default::default() }`.
///
/// When `difficulty` and `model` are left at their `Keep` defaults, creation is
/// identical to a plain phase create; setting them applies a difficulty/model
/// estimate (including the difficulty→tier auto-derive documented on
/// [`set_phase_estimate`]) as part of the same single write.
#[derive(Debug, Clone, Default)]
pub struct CreatePhase<'a> {
    /// Project the phase's roadmap belongs to.
    pub project: &'a str,
    /// Roadmap the phase belongs to.
    pub roadmap: &'a str,
    /// Slug suffix for the phase stem (`phase-{number}-{slug}`).
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// Explicit phase number. `None` auto-assigns the next number.
    pub number: Option<u32>,
    /// Markdown body below the frontmatter. `None` yields an empty body.
    pub body: Option<&'a str>,
    /// Optional tags for categorization. Normalized with
    /// [`crate::tags::normalize_tags`] (trimmed, empties dropped, de-duplicated);
    /// a list that normalizes to empty is stored as no tags.
    pub tags: Option<Vec<String>>,
    /// Difficulty estimate to apply on creation.
    pub difficulty: DifficultyUpdate,
    /// Model-tier estimate to apply on creation.
    pub model: ModelTierUpdate,
}

/// Creates a new phase within a roadmap.
///
/// See [`CreatePhase`] for the field semantics: if `number` is `None` the next
/// phase number is auto-assigned, `body` of `None` yields an empty body, and
/// `difficulty`/`model` apply an estimate in the same single write (leaving them
/// at their [`DifficultyUpdate::Keep`]/[`ModelTierUpdate::Keep`] defaults is
/// behaviorally identical to a plain create). The difficulty→tier auto-derive
/// follows the rule documented on [`set_phase_estimate`].
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the roadmap doesn't exist,
/// [`Error::DuplicateSlug`] if a phase with the same stem already exists,
/// [`Error::Io`] if file creation fails, or
/// [`Error::FrontmatterParse`] if frontmatter serialization fails.
///
/// Writing the roadmap also returns [`Error::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`Error::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`crate::io::write_roadmap`]).
pub fn create_phase(store: &mut impl Store, req: CreatePhase<'_>) -> Result<Document<Phase>> {
    let CreatePhase {
        project,
        roadmap,
        slug,
        title,
        number: phase_number,
        body,
        tags,
        difficulty,
        model,
    } = req;
    let tags = crate::tags::normalize_optional_tags(tags);
    let roadmap_file = crate::paths::roadmap_path(project, roadmap);
    if !store.exists(&roadmap_file) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }

    let number = match phase_number {
        Some(n) => n,
        None => {
            let existing = list_phases(store, project, roadmap)?;
            existing
                .last()
                .map(|(_, doc)| doc.frontmatter.phase + 1)
                .unwrap_or(1)
        }
    };

    let stem = crate::model::phase_stem(number, slug);
    let path = crate::paths::phase_path(project, roadmap, &stem);
    if store.exists(&path) {
        return Err(Error::DuplicateSlug(stem));
    }

    let mut doc = Document {
        frontmatter: Phase {
            phase: number,
            title: title.to_string(),
            status: PhaseStatus::NotStarted,
            tags,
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
        body: body.unwrap_or_default().to_string(),
        unknown: crate::document::UnknownKeys::default(),
    };
    apply_phase_estimate(&mut doc, difficulty, model);
    crate::io::write_phase(store, project, roadmap, &stem, &doc)?;

    // Update roadmap's phases list
    let mut roadmap_doc = crate::io::load_roadmap(store, project, roadmap)?;
    roadmap_doc.frontmatter.phases.push(stem);
    crate::io::write_roadmap(store, project, roadmap, &roadmap_doc)?;

    Ok(doc)
}

/// Updates a phase's status, tags, body, and/or commit SHA.
///
/// When `status` is `Some` of a terminal state (`Done` or `WontFix`),
/// auto-sets `completed` to today and stores the optional `commit` SHA.
/// Re-setting the same terminal state preserves the existing `completed`
/// date and only updates `commit` if a new value is provided. When `status`
/// transitions to a non-terminal state, both `completed` and `commit` are
/// cleared. When `status` is `None`, the existing status, `completed`, and
/// `commit` are preserved.
///
/// The `review_sha` parameter stamps the source-repo HEAD SHA that produced
/// the item. When `status` transitions to [`PhaseStatus::NeedsReview`], the
/// provided `review_sha` is stored on the phase; any other status change clears
/// it to `None`; when `status` is `None`, the existing `review_sha` is
/// preserved.
/// The `review_branch` parameter mirrors `review_sha`: the branch name of the
/// checkout that produced the review, stamped and cleared in lockstep so
/// `review pending` can scope by branch identity.
/// Re-applying [`PhaseStatus::NeedsReview`] while the phase is already in that
/// status re-stamps `review_sha`/`review_branch` to the newly provided values
/// (rather than preserving the existing ones the way `status: None` does) —
/// this is the refresh path `rdm review restamp` uses to keep a stamp from
/// going stale after a commit is amended or rebased mid-review.
///
/// The `started_head` parameter is **write-once** and independent of
/// `status`: a `Some` value is recorded when the phase has no `started_head`
/// yet, or rejected with [`Error::StartHeadAlreadyRecorded`] when one is
/// already recorded — the CLI's `--start-commit` flag, which may be passed
/// alone or combined with any `--status` transition. No status transition
/// records this field on its own; `started_head: None` always leaves the
/// existing value untouched. See [`crate::model::Phase::started_head`].
/// When `tags`/`body`/`title` are `Keep`, the existing values are preserved;
/// otherwise see [`TagsUpdate`], [`BodyUpdate`], and [`TitleUpdate`]. A
/// [`TitleUpdate::Set`] renames the phase in place — its stem and number are
/// never changed.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase file doesn't exist,
/// [`Error::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an empty or
/// whitespace-only value,
/// [`Error::BodyClobberRefused`] if `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set)
/// over a non-empty body (use [`BodyUpdate::Clear`] to confirm),
/// [`Error::StartHeadAlreadyRecorded`] if `started_head` is `Some` and the
/// phase already has a recorded value,
/// [`Error::Io`] if reading or writing fails, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// existing phase file has invalid frontmatter.
#[allow(clippy::too_many_arguments)]
pub fn update_phase(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
) -> Result<Document<Phase>> {
    update_phase_inner(
        store,
        project,
        roadmap,
        phase_stem,
        status,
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

/// [`update_phase`], applying the `reviewed` gate's decision in the same
/// write.
///
/// `gate_override` is what the gate decided for this write (the `gates`
/// extension's `decide` gives it): stamp an operator's override, clear a
/// stale one, or clear it only when the phase leaves `reviewed`. Every
/// surface that can receive a *user-supplied* status decides the gate first
/// and writes through this entry. [`update_phase`] itself stays unchecked on
/// purpose: the restamp path and core's own consolidate/merge writes all
/// write statuses that can never be `reviewed`, and must never acquire a gate
/// failure mode. Keeping that ungated set from silently growing is a
/// convention held by code review, not an automated check.
///
/// The gate is decided **before** this call, so a refusal leaves the phase
/// file untouched. Exactly one store write happens per call — a second write
/// would journal the path twice and trip the store's content-digest
/// optimistic-concurrency precondition (`docs/lost-update-evaluation.md`).
///
/// # Errors
///
/// Everything [`update_phase`] returns.
#[allow(clippy::too_many_arguments)]
pub fn update_phase_with_gate_override(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<Document<Phase>> {
    update_phase_inner(
        store,
        project,
        roadmap,
        phase_stem,
        status,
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

/// The shared body of [`update_phase`] and [`update_phase_with_gate_override`]:
/// exactly one load and one write.
#[allow(clippy::too_many_arguments)]
fn update_phase_inner(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<Document<Phase>> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !store.exists(&path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }

    let mut doc = crate::io::load_phase(store, project, roadmap, phase_stem)?;
    apply_phase_update(
        &mut doc,
        status,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        title,
        gate_override,
    )?;
    crate::io::write_phase(store, project, roadmap, phase_stem, &doc)?;
    Ok(doc)
}

/// Applies a status/tags/body/commit/review update to an already-loaded phase
/// document in memory, performing no I/O.
///
/// This is the I/O-free core of [`update_phase`]; it exists so that
/// [`update_phase_with_estimate`] can compose it with
/// [`apply_phase_estimate`] under a single load+write. The status/terminal,
/// `completed`, `commit`, and `review_sha`/`review_branch` semantics are exactly
/// those documented on [`update_phase`].
///
/// # Errors
///
/// Returns [`Error::EmptyTitle`] when `title` is [`TitleUpdate::Set`] with an
/// empty or whitespace-only value, [`Error::BodyClobberRefused`] when `body`
/// is [`BodyUpdate::Set("")`](BodyUpdate::Set) over a non-empty body (use
/// [`BodyUpdate::Clear`] to confirm), or [`Error::StartHeadAlreadyRecorded`]
/// when `started_head` is `Some` and the phase already has a recorded value.
#[allow(clippy::too_many_arguments)]
fn apply_phase_update(
    doc: &mut Document<Phase>,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<()> {
    // Stamp/clear the recorded gate override in lockstep with the status, so
    // an override authorizes exactly the `reviewed` write it was made for.
    gate_override.apply(
        &mut doc.frontmatter.gate_override,
        status.is_some(),
        status == Some(PhaseStatus::Reviewed),
    );
    if let Some(status) = status {
        if status.is_terminal() && doc.frontmatter.status == status {
            // Already at this terminal state: only update commit if a new one is provided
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
            if status == PhaseStatus::NeedsReview {
                doc.frontmatter.review_sha = review_sha;
                doc.frontmatter.review_branch = review_branch;
            } else {
                doc.frontmatter.review_sha = None;
                doc.frontmatter.review_branch = None;
            }
        }
    }
    // Write-once, independent of `status`: a `Some` value is recorded only
    // if the phase has no `started_head` yet — an accidental second
    // `--start-commit` is a real error, not a silent no-op, since it would
    // otherwise look like it succeeded while leaving the original (correct)
    // value in place. `None` never touches an existing value.
    if let Some(head) = started_head {
        if let Some(existing) = doc.frontmatter.started_head.clone() {
            return Err(Error::StartHeadAlreadyRecorded { existing });
        }
        doc.frontmatter.started_head = Some(head);
    }
    title.apply(&mut doc.frontmatter.title)?;
    tags.apply(&mut doc.frontmatter.tags);
    body.apply(&mut doc.body)?;
    Ok(())
}

/// Applies a status/tags/body/commit/review update **and** a difficulty/model
/// estimate to a phase in a single load+write.
///
/// This is the consolidated entry point behind the CLI's `phase update`: it
/// composes [`update_phase`]'s status/tags/body/review logic with
/// [`set_phase_estimate`]'s difficulty/model logic (including the same
/// difficulty→tier auto-derive) so the phase file is read once and written
/// once, rather than re-loaded and re-written for the estimate. Passing
/// [`DifficultyUpdate::Keep`] and [`ModelTierUpdate::Keep`] makes this
/// behaviorally identical to [`update_phase`].
///
/// See [`update_phase`] for the status/`completed`/`commit`/`review_sha` rules
/// and [`set_phase_estimate`] for the model-tier auto-derive rules.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase file doesn't exist,
/// [`Error::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an empty or
/// whitespace-only value,
/// [`Error::BodyClobberRefused`] if `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set)
/// over a non-empty body (use [`BodyUpdate::Clear`] to confirm),
/// [`Error::StartHeadAlreadyRecorded`] if `started_head` is `Some` and the
/// phase already has a recorded value,
/// [`Error::Io`] if reading or writing fails, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the existing
/// phase file has invalid frontmatter.
#[allow(clippy::too_many_arguments)]
pub fn update_phase_with_estimate(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    difficulty: DifficultyUpdate,
    model: ModelTierUpdate,
    title: TitleUpdate,
) -> Result<Document<Phase>> {
    update_phase_with_estimate_inner(
        store,
        project,
        roadmap,
        phase_stem,
        status,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        difficulty,
        model,
        title,
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
}

/// [`update_phase_with_estimate`], applying the `reviewed` gate's decision in
/// the same write.
///
/// This is the entry point the CLI's `phase update` and the `phase.update`
/// operation use. See [`update_phase_with_gate_override`] for what
/// `gate_override` is and why the ungated primitive stays unchecked, and
/// note that [`update_phase_with_estimate`] does **not** delegate to
/// [`update_phase`] — both call [`apply_phase_update`] independently — so each
/// needs its own sibling.
///
/// # Errors
///
/// Everything [`update_phase_with_estimate`] returns.
#[allow(clippy::too_many_arguments)]
pub fn update_phase_with_estimate_and_gate_override(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    difficulty: DifficultyUpdate,
    model: ModelTierUpdate,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<Document<Phase>> {
    update_phase_with_estimate_inner(
        store,
        project,
        roadmap,
        phase_stem,
        status,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        difficulty,
        model,
        title,
        gate_override,
    )
}

/// The shared body of [`update_phase_with_estimate`] and
/// [`update_phase_with_estimate_and_gate_override`]:
/// exactly one load and one write.
#[allow(clippy::too_many_arguments)]
fn update_phase_with_estimate_inner(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    status: Option<PhaseStatus>,
    tags: TagsUpdate,
    body: BodyUpdate,
    commit: Option<String>,
    review_sha: Option<String>,
    review_branch: Option<String>,
    started_head: Option<String>,
    difficulty: DifficultyUpdate,
    model: ModelTierUpdate,
    title: TitleUpdate,
    gate_override: GateOverrideUpdate,
) -> Result<Document<Phase>> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !store.exists(&path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }

    let mut doc = crate::io::load_phase(store, project, roadmap, phase_stem)?;
    apply_phase_update(
        &mut doc,
        status,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        title,
        gate_override,
    )?;
    apply_phase_estimate(&mut doc, difficulty, model);
    crate::io::write_phase(store, project, roadmap, phase_stem, &doc)?;
    Ok(doc)
}

/// Returns an opaque content token for conditional estimate application.
///
/// Covers the full typed frontmatter and body, excluding presentation-only
/// navigation fields. Callers pass this token back unchanged; they must not
/// derive it from a partial or edited document.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] if serializing the phase fails.
pub fn phase_estimate_snapshot(doc: &Document<Phase>) -> Result<String> {
    Ok(crate::store::content_digest(&doc.render()?))
}

/// Applies an estimate only to the exact, still-unestimated phase snapshot.
///
/// The precondition and update share one loaded document and the Store's
/// ordinary read/write conflict tracking. Body, tags, status and other metadata
/// changes invalidate the token. Both difficulty and model must be unset.
/// The caller may replace the body with an audit note; other metadata is kept.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase does not exist,
/// [`Error::PhaseEstimateConflict`] if the token differs or difficulty/model
/// is already set, [`Error::BodyClobberRefused`] if a nonempty body would be
/// replaced with an empty string, [`Error::Io`] for Store I/O failures, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] for invalid
/// frontmatter or serialization failures. Store commit may subsequently reject
/// a concurrent write with [`Error::StaleWrite`].
pub fn apply_unset_phase_estimate(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    expected_snapshot: &str,
    difficulty: crate::model::Difficulty,
    body: BodyUpdate,
) -> Result<Document<Phase>> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !store.exists(&path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    let mut doc = crate::io::load_phase(store, project, roadmap, phase_stem)?;
    if phase_estimate_snapshot(&doc)? != expected_snapshot
        || doc.frontmatter.difficulty.is_some()
        || doc.frontmatter.model.is_some()
    {
        return Err(Error::PhaseEstimateConflict(phase_stem.to_string()));
    }
    body.apply(&mut doc.body)?;
    apply_phase_estimate(
        &mut doc,
        DifficultyUpdate::Set(difficulty),
        ModelTierUpdate::Keep,
    );
    crate::io::write_phase(store, project, roadmap, phase_stem, &doc)?;
    Ok(doc)
}

/// Sets (or clears) a phase's difficulty and/or model-tier estimate.
///
/// This is the dedicated entry point for difficulty-aware model selection
/// metadata, kept separate from [`update_phase`] so the status/tags/body
/// signature stays untouched. `difficulty` and `model` each follow the
/// keep/set/clear protocol via [`DifficultyUpdate`] and [`ModelTierUpdate`].
///
/// # Model-tier auto-derive
///
/// The difficulty→tier mapping ([`model_tier`](crate::model::Difficulty::model_tier))
/// is authoritative:
/// when `difficulty` is [`DifficultyUpdate::Set`], `model` is
/// [`ModelTierUpdate::Keep`], and no model is already recorded, the model tier
/// is derived from the difficulty. An explicit [`ModelTierUpdate::Set`] or
/// [`ModelTierUpdate::Clear`] always wins. A previously set model is preserved
/// *unless* it matches what the difficulty being replaced would itself have
/// derived — in that case it looks auto-derived rather than explicitly
/// chosen, so it is treated as stale and re-derived from the new difficulty
/// instead of being stranded.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase file doesn't exist,
/// [`Error::Io`] if reading or writing fails, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the existing
/// phase file has invalid frontmatter.
pub fn set_phase_estimate(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    difficulty: DifficultyUpdate,
    model: ModelTierUpdate,
) -> Result<Document<Phase>> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !store.exists(&path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }

    let mut doc = crate::io::load_phase(store, project, roadmap, phase_stem)?;
    apply_phase_estimate(&mut doc, difficulty, model);
    crate::io::write_phase(store, project, roadmap, phase_stem, &doc)?;
    Ok(doc)
}

/// Applies a difficulty/model estimate to an already-loaded phase document in
/// memory, performing no I/O.
///
/// This is the I/O-free core of [`set_phase_estimate`]; it exists so that
/// [`create_phase`] and [`update_phase_with_estimate`] can apply
/// the estimate as part of their single write. The difficulty→tier auto-derive
/// rule is exactly the one documented on [`set_phase_estimate`]: when
/// `difficulty` is [`DifficultyUpdate::Set`] and `model` is
/// [`ModelTierUpdate::Keep`], the model tier is derived from the difficulty
/// unless a pre-existing model is recorded and doesn't match what the
/// difficulty being replaced would itself have derived — that model is an
/// explicit choice and is preserved; an explicit model update always wins
/// regardless.
fn apply_phase_estimate(
    doc: &mut Document<Phase>,
    difficulty: DifficultyUpdate,
    model: ModelTierUpdate,
) {
    let previous_difficulty = doc.frontmatter.difficulty;
    difficulty.apply(&mut doc.frontmatter.difficulty);
    model.apply(&mut doc.frontmatter.model);
    // Auto-derive the model tier from the difficulty when the caller set a
    // difficulty but left the model untouched. An explicit Set/Clear model
    // (applied above) always wins. A pre-existing model is preserved unless
    // it looks derived from the difficulty being replaced — i.e. it equals
    // what `previous_difficulty` itself would have derived — in which case
    // it is stale and re-derived from the new difficulty instead of
    // stranding the old tier.
    if let (DifficultyUpdate::Set(d), ModelTierUpdate::Keep) = (difficulty, model) {
        let stale = match doc.frontmatter.model {
            None => true,
            Some(existing) => previous_difficulty.is_some_and(|prev| prev.model_tier() == existing),
        };
        if stale {
            doc.frontmatter.model = Some(d.model_tier());
        }
    }
}

/// Sets (or clears) a phase's blocked reason — the escalation note recorded
/// when a phase is parked as [`PhaseStatus::Blocked`].
///
/// Kept separate from [`update_phase`] (like [`set_phase_estimate`]) so the
/// status/tags/body signature stays untouched. The reason follows the
/// keep/set/clear protocol via [`ReasonUpdate`]: it is preserved across status
/// transitions unless explicitly cleared, so resuming a blocked phase never
/// loses the record of why it stalled. This function does not itself change the
/// phase status — callers set `--status blocked` via [`update_phase`] and record
/// the reason here in the same mutation.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase file doesn't exist,
/// [`Error::Io`] if reading or writing fails, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the existing
/// phase file has invalid frontmatter.
pub fn set_phase_blocked_reason(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    reason: ReasonUpdate,
) -> Result<Document<Phase>> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !store.exists(&path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }

    let mut doc = crate::io::load_phase(store, project, roadmap, phase_stem)?;
    reason.apply(&mut doc.frontmatter.blocked_reason);
    crate::io::write_phase(store, project, roadmap, phase_stem, &doc)?;
    Ok(doc)
}

/// Removes a phase from a roadmap.
///
/// Deletes the phase file and removes its stem from the roadmap's `phases`
/// list.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase file doesn't exist,
/// [`Error::Io`] if the file cannot be deleted or the roadmap cannot be
/// updated, or [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`]
/// if the roadmap file has invalid frontmatter.
///
/// Writing the roadmap also returns [`Error::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`Error::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`crate::io::write_roadmap`]).
pub fn remove_phase(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<()> {
    let path = crate::paths::phase_path(project, roadmap, phase_stem);
    if !store.exists(&path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    store.delete(&path)?;

    // Remove stem from roadmap's phases list
    let mut roadmap_doc = crate::io::load_roadmap(store, project, roadmap)?;
    roadmap_doc.frontmatter.phases.retain(|s| s != phase_stem);
    crate::io::write_roadmap(store, project, roadmap, &roadmap_doc)?;
    Ok(())
}

/// The `started_head` recorded on phase `phase_stem` of `roadmap`, if any:
/// what a status write passes to `rdm_extkit::status::prepare_write` as the
/// recorded value. Both `rdm phase update` and the `phase.update` host
/// operation read it here.
///
/// A phase that cannot be read records nothing here; the write that follows
/// reports why.
#[must_use]
pub fn recorded_started_head(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Option<String> {
    crate::io::load_phase(store, project, roadmap, phase_stem)
        .ok()
        .and_then(|doc| doc.frontmatter.started_head)
}

/// Resolves a phase identifier to a file stem.
///
/// If `identifier` parses as a `u32`, looks up the phase by number: every
/// phase file of the roadmap is read, and the first in file-name order
/// whose `phase` field holds the number gives the stem. Otherwise,
/// returns `identifier` as-is, without reading the store, for downstream
/// validation, so a stem that names no phase is not an error here.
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
    let aliased = builtin()
        .kind(PHASE)
        .and_then(|kind| kind.alias_for("stem", identifier))
        .is_some();
    if !aliased {
        return Ok(identifier.to_string());
    }
    if !store.exists(&crate::paths::roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    builtin()
        .resolve_alias(
            store,
            PHASE,
            ACTIVE,
            &[("project", project), ("roadmap", roadmap)],
            "stem",
            identifier,
        )?
        .ok_or_else(|| Error::PhaseNotFound(identifier.to_string()))
}

/// Folds an [`ItemRef`](crate::item_ref::ItemRef) to the form references
/// compare in, resolving a numeric phase identifier (`phase/auth/2`) to the
/// roadmap's canonical stem.
///
/// Mirrors [`crate::ops::links::backlinks`]'s own normalization policy so
/// `phase/auth/2` and `phase/auth/phase-2-ship` are one target. An
/// unresolvable roadmap or phase number folds to the input unchanged — it
/// simply will not equal a canonical stem. Every other kind is returned as
/// it is.
///
/// # Errors
///
/// Returns an error only for a genuine store failure while resolving a
/// numeric phase stem — see [`resolve_phase_stem`].
pub fn canonical_item_ref(
    store: &impl Store,
    project: &str,
    item: &crate::item_ref::ItemRef,
) -> Result<crate::item_ref::ItemRef> {
    use crate::item_ref::ItemRef;
    match item {
        ItemRef::Phase { roadmap, stem } => {
            match resolve_phase_stem(store, project, roadmap, stem) {
                Ok(resolved) => Ok(ItemRef::Phase {
                    roadmap: roadmap.clone(),
                    stem: resolved,
                }),
                Err(Error::RoadmapNotFound(_) | Error::PhaseNotFound(_)) => Ok(item.clone()),
                Err(e) => Err(e),
            }
        }
        other => Ok(other.clone()),
    }
}

/// Resolves a phase identifier as [`resolve_phase_stem`] does, and when the
/// roadmap is not an active one, against the archived roadmap's phases: a
/// number names the archived phase of that number, anything else passes
/// through as a stem.
///
/// # Errors
///
/// As [`resolve_phase_stem`]; for an archived roadmap, as
/// [`crate::ops::roadmap::list_archived_phases`], or
/// [`Error::PhaseNotFound`] for a number no archived phase has.
pub fn resolve_phase_stem_or_archived(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    identifier: &str,
) -> Result<String> {
    match resolve_phase_stem(store, project, roadmap, identifier) {
        Err(Error::RoadmapNotFound(_)) => {
            let phases = crate::ops::roadmap::list_archived_phases(store, project, roadmap)?;
            let Ok(num) = identifier.parse::<u32>() else {
                return Ok(identifier.to_string());
            };
            phases
                .into_iter()
                .find(|(_, doc)| doc.frontmatter.phase == num)
                .map(|(stem, _)| stem)
                .ok_or_else(|| Error::PhaseNotFound(identifier.to_string()))
        }
        other => other,
    }
}

/// The stems before and after `stem` in `phases` (in roadmap order).
#[must_use]
pub fn neighbours<'a>(
    phases: &'a [(String, Document<Phase>)],
    stem: &str,
) -> (Option<&'a str>, Option<&'a str>) {
    let pos = phases.iter().position(|(s, _)| s == stem);
    let prev = pos.and_then(|i| {
        if i > 0 {
            Some(phases[i - 1].0.as_str())
        } else {
            None
        }
    });
    let next = pos.and_then(|i| phases.get(i + 1).map(|(s, _)| s.as_str()));
    (prev, next)
}

/// The JSON `rdm phase show --format json` prints: the phase with its
/// neighbours and the plans implementing it, and — for the current phase
/// with its body — its `estimate_snapshot`.
///
/// # Errors
///
/// As [`phase_estimate_snapshot`], or a serialisation error as
/// [`Error::Io`].
#[allow(clippy::too_many_arguments)]
pub fn phase_detail_json(
    stem: &str,
    doc: &Document<Phase>,
    roadmap: &str,
    neighbours: (Option<&str>, Option<&str>),
    at: Option<&str>,
    no_body: bool,
    plans: &[(String, Document<crate::model::Plan>)],
) -> Result<serde_json::Value> {
    let (prev, next) = neighbours;
    let j = crate::json::phase_to_json(stem, doc, roadmap, prev, next, at).with_plans(
        plans
            .iter()
            .map(|(s, d)| crate::json::plan_ref_to_json(s, d))
            .collect(),
    );
    let mut j = serde_json::to_value(j).map_err(|e| Error::Io(std::io::Error::other(e)))?;
    if !no_body && at.is_none() {
        j["estimate_snapshot"] = serde_json::Value::String(phase_estimate_snapshot(doc)?);
    }
    Ok(j)
}

/// What `rdm phase show --format json` prints for phase `identifier` (a
/// stem or number) of `roadmap`: [`phase_detail_json`] over the phase now
/// or, with `at`, its body as it was at revision `at`, its body emptied
/// under `no_body`; its neighbours and plans are always as they are now.
///
/// # Errors
///
/// As [`resolve_phase_stem`], [`crate::io::load_phase`] /
/// [`crate::io::load_phase_at`], [`list_phases`],
/// [`crate::io::plans_implementing`] and [`phase_detail_json`].
pub fn phase_view(
    store: &impl crate::store::VersionedStore,
    project: &str,
    roadmap: &str,
    identifier: &str,
    at: Option<&str>,
    no_body: bool,
) -> Result<serde_json::Value> {
    let stem = resolve_phase_stem(store, project, roadmap, identifier)?;
    let mut doc = match at {
        Some(sha) => crate::io::load_phase_at(store, project, roadmap, &stem, sha)?,
        None => crate::io::load_phase(store, project, roadmap, &stem)?,
    };
    if no_body {
        doc.body = String::new();
    }
    let phases = list_phases(store, project, roadmap)?;
    let plans = crate::io::plans_implementing(
        store,
        project,
        &crate::item_ref::ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: stem.clone(),
        },
    )?;
    phase_detail_json(
        &stem,
        &doc,
        roadmap,
        neighbours(&phases, &stem),
        at,
        no_body,
        &plans,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};
    use crate::store::MemoryStore;

    #[test]
    fn update_phase_keeps_unknown_frontmatter() {
        let mut store = MemoryStore::new();
        crate::ops::init::init(&mut store).unwrap();
        crate::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::roadmap::CreateRoadmap {
                project: "acme",
                slug: "r",
                title: "R",
                ..Default::default()
            },
        )
        .unwrap();
        create_phase(
            &mut store,
            CreatePhase {
                project: "acme",
                roadmap: "r",
                slug: "a",
                title: "A",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        let path = crate::paths::phase_path("acme", "r", "phase-1-a");
        add_unknown_keys(&mut store, &path);

        update_phase(
            &mut store,
            "acme",
            "r",
            "phase-1-a",
            Some(PhaseStatus::InProgress),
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
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    }

    #[test]
    fn recorded_started_head_reads_the_phase_and_is_none_when_it_cannot() {
        let mut store = MemoryStore::new();
        crate::ops::init::init(&mut store).unwrap();
        crate::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::roadmap::CreateRoadmap {
                project: "acme",
                slug: "r",
                title: "R",
                ..Default::default()
            },
        )
        .unwrap();
        create_phase(
            &mut store,
            CreatePhase {
                project: "acme",
                roadmap: "r",
                slug: "a",
                title: "A",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            recorded_started_head(&store, "acme", "r", "phase-1-a"),
            None
        );

        let head = "c".repeat(40);
        update_phase(
            &mut store,
            "acme",
            "r",
            "phase-1-a",
            None,
            TagsUpdate::Keep,
            BodyUpdate::Keep,
            None,
            None,
            None,
            Some(head.clone()),
            TitleUpdate::Keep,
        )
        .unwrap();
        assert_eq!(
            recorded_started_head(&store, "acme", "r", "phase-1-a"),
            Some(head)
        );
        assert_eq!(
            recorded_started_head(&store, "acme", "r", "phase-9-x"),
            None
        );
    }
}
