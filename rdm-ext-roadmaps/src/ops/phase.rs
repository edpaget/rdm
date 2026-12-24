//! Phase operations.

use crate::error::{Error, Result};
use crate::io::{list_phases, resolve_phase_stem};
use crate::model::{Phase, PhaseStatus};
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::ops::update::{
    BodyUpdate, DifficultyUpdate, GateOverrideUpdate, ModelTierUpdate, ReasonUpdate, TagsUpdate,
    TitleUpdate,
};
use rdm_kernel::store::Store;

/// Returns `true` for the "active work" group: `in-progress`,
/// `needs-review`, or `reviewed`.
///
/// These are the phases someone has started and not yet landed — the set
/// `rdm tree --active` and `rdm phase list --active` show. The tasks
/// extension's `rdm_ext_tasks::ops::is_active` mirrors it for tasks.
#[must_use]
pub fn is_active(status: PhaseStatus) -> bool {
    matches!(
        status,
        PhaseStatus::InProgress | PhaseStatus::NeedsReview | PhaseStatus::Reviewed
    )
}

/// The stem a new phase named `slug` is created under: the slug itself, so
/// its file is `<slug>.md` and its number lives only in its `phase:` field.
/// A phase created before this rule keeps its `phase-<n>-<slug>` stem.
#[must_use]
pub fn phase_stem(slug: &str) -> String {
    slug.to_string()
}

/// Checks that a new phase may be created under `slug` in `roadmap`, which
/// need not exist yet: what [`create_phase`] and promoting a task check
/// before anything is written.
///
/// # Errors
///
/// [`Error::NestedPhaseSlug`] when `slug` is not a single path segment, so
/// the phase's file would not be `<slug>.md` directly in the roadmap's
/// directory; [`Error::ReservedPhaseSlug`] when the phase's file would be
/// one another kind stores a document in — the roadmap's own `roadmap.md`,
/// for the slug `roadmap`; when `slug` is in a form of the phase kind's
/// `stem` alias, so the new file could not be named by its own stem:
/// [`Error::NumericPhaseSlug`] for a phase number, which names the phase
/// whose `phase:` field holds it, and [`Error::LegacyShapedPhaseSlug`] for
/// a slug spelled `phase-<n>-<rest>`, which would capture identifiers that
/// already name the bare `<rest>` phase;
/// [`Error::PhaseSlugShadowsLegacyStem`] when a phase of the roadmap is
/// stored under a legacy `phase-<n>-<slug>` stem, which `slug` would then
/// shadow; or a store error listing the roadmap's phases.
pub fn validate_new_phase_slug(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &impl Store,
    project: &str,
    roadmap: &str,
    slug: &str,
) -> Result<()> {
    use rdm_core::vocabulary::{ACTIVE, PHASE, legacy_phase_remainder, phase_stem_alias_form};
    use rdm_kernel::kind::AliasForm;
    let stem = phase_stem(slug);
    let at = kinds
        .path(
            PHASE,
            ACTIVE,
            &[("project", project), ("roadmap", roadmap), ("stem", &stem)],
        )
        .and_then(|path| kinds.classify(path.as_str()));
    match at {
        Some(at) if at.kind() != PHASE => {
            return Err(Error::ReservedPhaseSlug {
                slug: slug.to_string(),
                document: at.label(),
            });
        }
        // The phase kind holds the file only when the stem it reads back
        // is the slug itself: a leading `/` collapses away in the path.
        Some(at) if at.layout() == ACTIVE && at.var("stem") == Some(stem.as_str()) => {}
        _ => return Err(Error::NestedPhaseSlug(slug.to_string())),
    }
    match phase_stem_alias_form(slug) {
        Some(AliasForm::U32 { .. }) => return Err(Error::NumericPhaseSlug(slug.to_string())),
        Some(AliasForm::NumberedPrefix { .. }) => {
            return Err(Error::LegacyShapedPhaseSlug(slug.to_string()));
        }
        None => {}
    }
    for found in kinds.enumerate(
        store,
        PHASE,
        Some(ACTIVE),
        &[("project", project), ("roadmap", roadmap)],
    )? {
        let Some(stem) = found.at.var("stem") else {
            continue;
        };
        if legacy_phase_remainder(stem) == Some(slug) {
            return Err(Error::PhaseSlugShadowsLegacyStem {
                slug: slug.to_string(),
                stem: stem.to_string(),
            });
        }
    }
    Ok(())
}

/// Criteria for narrowing a roadmap's phase list (e.g. [`list_phases`]
/// output).
///
/// The default value keeps every phase.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhaseFilter {
    /// Keep only the "active work" group — phases whose status
    /// [`is_active`] (in-progress, needs-review, or
    /// reviewed). `false` keeps every status.
    pub active: bool,
}

/// Returns whether `phase` satisfies every populated criterion in `filter`.
pub fn phase_matches(phase: &Phase, filter: &PhaseFilter) -> bool {
    !filter.active || is_active(phase.status)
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
    /// The phase's slug, which is its stem ([`phase_stem`]); see
    /// [`validate_new_phase_slug`] for the slugs refused.
    pub slug: &'a str,
    /// Human-readable title.
    pub title: &'a str,
    /// Explicit phase number. `None` auto-assigns the next number. A
    /// number an existing phase holds inserts the new phase there: every
    /// phase numbered at or above it moves up one.
    pub number: Option<u32>,
    /// Markdown body below the frontmatter. `None` yields an empty body.
    pub body: Option<&'a str>,
    /// Optional tags for categorization. Normalized with
    /// [`rdm_kernel::tags::normalize_tags`] (trimmed, empties dropped, de-duplicated);
    /// a list that normalizes to empty is stored as no tags.
    pub tags: Option<Vec<String>>,
    /// Difficulty estimate to apply on creation.
    pub difficulty: DifficultyUpdate,
    /// Model-tier estimate to apply on creation.
    pub model: ModelTierUpdate,
}

/// Creates a new phase within a roadmap, stored under its bare slug
/// ([`phase_stem`]): its file is `<slug>.md` and its number is its
/// `phase:` field.
///
/// See [`CreatePhase`] for the field semantics: if `number` is `None` the next
/// phase number is auto-assigned, `body` of `None` yields an empty body, and
/// `difficulty`/`model` apply an estimate in the same single write (leaving them
/// at their [`DifficultyUpdate::Keep`]/[`ModelTierUpdate::Keep`] defaults is
/// behaviorally identical to a plain create). The difficulty→tier auto-derive
/// follows the rule documented on [`set_phase_estimate`].
///
/// A new phase is appended to the roadmap's `phases` list — unless `number`
/// is one an existing phase already holds. Then the new phase is inserted
/// there: it takes `number`, every phase numbered at or above it moves up
/// one (the phases below are not rewritten), and the `phases` list is
/// rewritten to mirror the phase files in number order. Only `phase:`
/// fields and that list change; no file is renamed.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the roadmap doesn't exist,
/// what [`validate_new_phase_slug`] refuses (a slug holding a `/`, a
/// `roadmap` slug, a number, a `phase-<n>-…` slug, or one an existing
/// `phase-<n>-<slug>` phase claims),
/// [`CoreError::DuplicateSlug`] if a phase with the same stem already exists,
/// [`Error::PhasePositionOutOfRange`] if inserting would move a phase
/// numbered `u32::MAX`, a phase of the roadmap that cannot be read,
/// [`CoreError::Io`] if file creation fails, or
/// [`CoreError::FrontmatterParse`] if frontmatter serialization fails.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`crate::io::write_roadmap`]).
pub fn create_phase(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &mut impl Store,
    req: CreatePhase<'_>,
) -> Result<Document<Phase>> {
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
    let tags = rdm_kernel::tags::normalize_optional_tags(tags);
    let roadmap_file = crate::kind::roadmap_path(project, roadmap);
    if !store.exists(&roadmap_file) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    validate_new_phase_slug(kinds, store, project, roadmap, slug)?;

    let stem = phase_stem(slug);
    let existing = list_phases(store, project, roadmap)?;
    let number = match phase_number {
        Some(n) => n,
        None => existing
            .last()
            .map(|(_, doc)| doc.frontmatter.phase + 1)
            .unwrap_or(1),
    };

    if crate::io::phase_exists(store, project, roadmap, &stem) {
        return Err(CoreError::DuplicateSlug(stem).into());
    }
    // An occupied number is an insertion: the new phase takes it and every
    // phase numbered at or above it moves up one, decided before any write.
    let insertion = if existing
        .iter()
        .any(|(_, doc)| doc.frontmatter.phase == number)
    {
        Some(inserted_numbering(&existing, &stem, number, roadmap)?)
    } else {
        None
    };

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
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    apply_phase_estimate(&mut doc, difficulty, model);
    crate::io::write_phase(store, project, roadmap, &stem, &doc)?;

    match insertion {
        Some(numbering) => {
            crate::ops::reorder::apply_numbering(store, project, roadmap, &numbering)?;
        }
        None => {
            // Update roadmap's phases list
            let mut roadmap_doc = crate::io::load_roadmap(store, project, roadmap)?;
            roadmap_doc.frontmatter.phases.push(stem);
            crate::io::write_roadmap(store, project, roadmap, &roadmap_doc)?;
        }
    }

    Ok(doc)
}

/// The numbering of `existing` with a new phase `stem` inserted at the
/// occupied `number`: the phases below `number` keep theirs, `stem` takes
/// `number` just ahead of the first phase it displaces, and every phase at
/// or above `number` moves up one.
///
/// # Errors
///
/// [`Error::PhasePositionOutOfRange`] when a phase that would move up
/// already holds `u32::MAX`.
fn inserted_numbering(
    existing: &[(String, Document<Phase>)],
    stem: &str,
    number: u32,
    roadmap: &str,
) -> Result<Vec<(String, u32)>> {
    let mut numbering = Vec::with_capacity(existing.len() + 1);
    let mut placed = false;
    for (other, doc) in existing {
        let current = doc.frontmatter.phase;
        if current < number {
            numbering.push((other.clone(), current));
            continue;
        }
        if !placed {
            numbering.push((stem.to_string(), number));
            placed = true;
        }
        let shifted = current
            .checked_add(1)
            .ok_or_else(|| Error::PhasePositionOutOfRange {
                to: number,
                count: existing.len(),
                roadmap: roadmap.to_string(),
            })?;
        numbering.push((other.clone(), shifted));
    }
    Ok(numbering)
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
/// [`CoreError::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an empty or
/// whitespace-only value,
/// [`CoreError::BodyClobberRefused`] if `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set)
/// over a non-empty body (use [`BodyUpdate::Clear`] to confirm),
/// [`Error::StartHeadAlreadyRecorded`] if `started_head` is `Some` and the
/// phase already has a recorded value,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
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
/// optimistic-concurrency precondition
/// (`docs/decisions/refuse-stale-writes-by-content.md`).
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
    if !crate::io::phase_exists(store, project, roadmap, phase_stem) {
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
/// Returns [`CoreError::EmptyTitle`] when `title` is [`TitleUpdate::Set`] with an
/// empty or whitespace-only value, [`CoreError::BodyClobberRefused`] when `body`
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
                doc.frontmatter.completed = Some(jiff::ZonedDateTime::now().date());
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
/// [`CoreError::EmptyTitle`] if `title` is [`TitleUpdate::Set`] with an empty or
/// whitespace-only value,
/// [`CoreError::BodyClobberRefused`] if `body` is [`BodyUpdate::Set("")`](BodyUpdate::Set)
/// over a non-empty body (use [`BodyUpdate::Clear`] to confirm),
/// [`Error::StartHeadAlreadyRecorded`] if `started_head` is `Some` and the
/// phase already has a recorded value,
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the existing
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
/// [`update_phase`] — both call `apply_phase_update` independently — so each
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
    if !crate::io::phase_exists(store, project, roadmap, phase_stem) {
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
/// Returns [`CoreError::FrontmatterParse`] if serializing the phase fails.
pub fn phase_estimate_snapshot(doc: &Document<Phase>) -> Result<String> {
    Ok(rdm_kernel::store::content_digest(&doc.render()?))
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
/// is already set, [`CoreError::BodyClobberRefused`] if a nonempty body would be
/// replaced with an empty string, [`CoreError::Io`] for Store I/O failures, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] for invalid
/// frontmatter or serialization failures. Store commit may subsequently reject
/// a concurrent write with [`CoreError::StaleWrite`].
pub fn apply_unset_phase_estimate(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    expected_snapshot: &str,
    difficulty: rdm_core::model::Difficulty,
    body: BodyUpdate,
) -> Result<Document<Phase>> {
    if !crate::io::phase_exists(store, project, roadmap, phase_stem) {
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
/// The difficulty→tier mapping ([`model_tier`](rdm_core::model::Difficulty::model_tier))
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
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the existing
/// phase file has invalid frontmatter.
pub fn set_phase_estimate(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    difficulty: DifficultyUpdate,
    model: ModelTierUpdate,
) -> Result<Document<Phase>> {
    if !crate::io::phase_exists(store, project, roadmap, phase_stem) {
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
/// [`CoreError::Io`] if reading or writing fails, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the existing
/// phase file has invalid frontmatter.
pub fn set_phase_blocked_reason(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    reason: ReasonUpdate,
) -> Result<Document<Phase>> {
    if !crate::io::phase_exists(store, project, roadmap, phase_stem) {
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
/// [`CoreError::Io`] if the file cannot be deleted or the roadmap cannot be
/// updated, or [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`]
/// if the roadmap file has invalid frontmatter.
///
/// Writing the roadmap also returns [`CoreError::LinksFloorConfigParse`] if
/// `rdm.toml` is not valid TOML, so its `min_rdm_version` cannot be raised
/// for the link-spelled roadmap, or [`CoreError::InvalidConfigValue`] if its
/// `min_rdm_version` is malformed (see [`crate::io::write_roadmap`]).
pub fn remove_phase(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<()> {
    if !crate::io::phase_exists(store, project, roadmap, phase_stem) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    store.delete(&crate::kind::phase_path(project, roadmap, phase_stem))?;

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

/// The stamps of phase `phase_stem`'s siblings — the other phases of
/// `roadmap`, in phase order — that a status write's needs-review warning
/// measures the stamped head against: each one's `review_sha`, or else its
/// landed `commit`. Both `rdm phase update` and the `phase.update` host
/// operation read them here.
///
/// A roadmap whose phases cannot be read gives
/// [`Siblings::Unreadable`](rdm_core::ops::status_write::Siblings::Unreadable),
/// which warns of nothing.
#[must_use]
pub fn sibling_stamps(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> rdm_core::ops::status_write::Siblings {
    use rdm_core::ops::status_write::Siblings;
    match list_phases(store, project, roadmap) {
        Ok(phases) => Siblings::Stamped(
            phases
                .into_iter()
                .filter(|(stem, _)| stem != phase_stem)
                .filter_map(|(_, doc)| doc.frontmatter.review_sha.or(doc.frontmatter.commit))
                .collect(),
        ),
        Err(_) => Siblings::Unreadable,
    }
}

/// Resolves a phase identifier as [`crate::io::resolve_phase_stem`] does,
/// and when the roadmap is not an active one, as
/// [`crate::io::resolve_archived_phase_stem`] does against the archived
/// roadmap: both through the phase kind's one `stem` alias, so a number
/// names the phase of that number and a legacy `phase-<n>-<slug>` stem a
/// bare `<slug>.md` in either layout, and anything else passes through as
/// a stem.
///
/// The layout is chosen by which roadmap file exists, not by the active
/// resolution failing: a legacy stem on a missing active roadmap passes
/// through rather than failing, so it would never reach the archive.
///
/// # Errors
///
/// As [`crate::io::resolve_phase_stem`]; for a roadmap that is only
/// archived, as [`crate::io::resolve_archived_phase_stem`].
pub fn resolve_phase_stem_or_archived(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    identifier: &str,
) -> Result<String> {
    let active = store.exists(&crate::kind::roadmap_path(project, roadmap));
    let archived = store.exists(&crate::kind::archived_roadmap_path(project, roadmap));
    if !active && archived {
        return crate::io::resolve_archived_phase_stem(store, project, roadmap, identifier);
    }
    crate::io::resolve_phase_stem(store, project, roadmap, identifier)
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
/// [`CoreError::Io`].
#[allow(clippy::too_many_arguments)]
pub fn phase_detail_json(
    project: &str,
    stem: &str,
    doc: &Document<Phase>,
    roadmap: &str,
    neighbours: (Option<&str>, Option<&str>),
    at: Option<&str>,
    no_body: bool,
    plans: &[rdm_core::json::PlanRefJson],
) -> Result<serde_json::Value> {
    let (prev, next) = neighbours;
    let j = crate::json::phase_to_json(project, stem, doc, roadmap, prev, next, at)
        .with_plans(plans.to_vec());
    let mut j = serde_json::to_value(j).map_err(|e| CoreError::Io(std::io::Error::other(e)))?;
    if !no_body && at.is_none() {
        j["estimate_snapshot"] = serde_json::Value::String(phase_estimate_snapshot(doc)?);
    }
    Ok(j)
}

/// The plans implementing phase `stem` of `roadmap`, in slug order, as the
/// plans extension's `plan.list` reports them through `calls`; none when
/// no extension offers it.
///
/// # Errors
///
/// [`Error::Host`] with `plan.list`'s error: a plan that does not parse, or
/// a project that does not exist.
pub fn phase_plans(
    calls: &mut impl rdm_extkit::items::Calls,
    project: &str,
    roadmap: &str,
    stem: &str,
) -> Result<Vec<rdm_core::json::PlanRefJson>> {
    let item = rdm_core::item_ref::ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    };
    match rdm_extkit::items::PlanItems::new(calls).plans_implementing(project, &item, None) {
        Ok(plans) => Ok(plans),
        Err(err) if rdm_extkit::items::is_unoffered(&err) => Ok(Vec::new()),
        Err(err) => Err(Error::Host(err)),
    }
}

/// What `rdm phase show --format json` prints for phase `identifier` (a
/// stem or number) of `roadmap`: [`phase_detail_json`] over the phase now
/// or, with `at`, its body as it was at revision `at`, its body emptied
/// under `no_body`; its neighbours and plans ([`phase_plans`], through
/// `store`'s host) are always as they are now.
///
/// # Errors
///
/// As [`resolve_phase_stem`], [`crate::io::load_phase`] /
/// [`crate::io::load_phase_at`], [`list_phases`], [`phase_plans`] and
/// [`phase_detail_json`].
pub fn phase_view<S: rdm_kernel::store::VersionedStore + rdm_extkit::items::Calls>(
    store: &mut S,
    project: &str,
    roadmap: &str,
    identifier: &str,
    at: Option<&str>,
    no_body: bool,
) -> Result<serde_json::Value> {
    let stem = resolve_phase_stem(&*store, project, roadmap, identifier)?;
    let mut doc = match at {
        Some(sha) => crate::io::load_phase_at(&*store, project, roadmap, &stem, sha)?,
        None => crate::io::load_phase(&*store, project, roadmap, &stem)?,
    };
    if no_body {
        doc.body = String::new();
    }
    let phases = list_phases(&*store, project, roadmap)?;
    let plans = phase_plans(store, project, roadmap, &stem)?;
    phase_detail_json(
        project,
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
    #[test]
    fn is_active_is_the_started_unlanded_group() {
        let active = [
            PhaseStatus::InProgress,
            PhaseStatus::NeedsReview,
            PhaseStatus::Reviewed,
        ];
        for s in [
            PhaseStatus::NotStarted,
            PhaseStatus::InProgress,
            PhaseStatus::NeedsReview,
            PhaseStatus::Reviewed,
            PhaseStatus::Done,
            PhaseStatus::Blocked,
            PhaseStatus::WontFix,
        ] {
            assert_eq!(is_active(s), active.contains(&s), "{s}");
        }
    }

    use super::*;
    use crate::ops::unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};
    use rdm_kernel::store::MemoryStore;

    #[test]
    fn update_phase_keeps_unknown_frontmatter() {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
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
            crate::test_kinds(),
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
        let path = crate::kind::phase_path("acme", "r", "a");
        add_unknown_keys(&mut store, &path);

        update_phase(
            &mut store,
            "acme",
            "r",
            "a",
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
    fn keys_nested_in_a_gate_override_live_as_long_as_it_does() {
        const OVERRIDE: &str =
            "gate_override:\n  reason: r\n  actor: ed\n  at: 2026-03-14\n  ticket: 0123\n";
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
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
            crate::test_kinds(),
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
        let path = crate::kind::phase_path("acme", "r", "a");
        let content = store.read(&path).unwrap();
        let end = content[3..].find("\n---\n").unwrap() + 4;
        let content = format!("{}{OVERRIDE}{}", &content[..end], &content[end..]);
        store
            .write(
                &path,
                content.replace("status: not-started", "status: reviewed"),
            )
            .unwrap();

        update_phase(
            &mut store,
            "acme",
            "r",
            "a",
            None,
            TagsUpdate::Set(vec!["t".to_string()]),
            BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            TitleUpdate::Keep,
        )
        .unwrap();
        let frontmatter = stored_frontmatter(&store, &path);
        assert!(frontmatter.contains("tags:\n- t\n"), "{frontmatter}");
        assert!(frontmatter.contains(OVERRIDE), "{frontmatter}");

        update_phase(
            &mut store,
            "acme",
            "r",
            "a",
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
        assert!(!frontmatter.contains("gate_override"), "{frontmatter}");
        assert!(!frontmatter.contains("ticket"), "{frontmatter}");
    }

    #[test]
    fn recorded_started_head_reads_the_phase_and_is_none_when_it_cannot() {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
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
            crate::test_kinds(),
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
        assert_eq!(recorded_started_head(&store, "acme", "r", "a"), None);

        let head = "c".repeat(40);
        update_phase(
            &mut store,
            "acme",
            "r",
            "a",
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
        assert_eq!(recorded_started_head(&store, "acme", "r", "a"), Some(head));
        assert_eq!(
            recorded_started_head(&store, "acme", "r", "phase-9-x"),
            None
        );
    }
}
