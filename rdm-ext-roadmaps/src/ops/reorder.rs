//! Reorganizing a roadmap's phases in place.
//!
//! A phase's identity is its stem (its file name) and its order is its
//! `phase:` field, so reordering a roadmap rewrites only `phase:` fields
//! and the roadmap's `phases` list: no file is renamed or deleted, and
//! every stem-spelled reference — a `phases` entry, an `rdm:phase/…` link,
//! a review's target — keeps naming the same phase. See
//! `docs/phase-identity.md`.

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::io::list_phases;
use rdm_core::model::{Phase, PhaseStatus};
use rdm_core::ops::update::BodyUpdate;
use rdm_core::store::Store;

use crate::error::{Error, Result};

/// Numbers every phase of `roadmap` as `numbering` says and lists them in
/// that order: the one write every reorganizing operation ends with.
///
/// `numbering` is every phase of the roadmap, in the order it is to be
/// listed, with its number. Each phase is rewritten (under its own stem)
/// only when its `phase:` differs, and the roadmap's `phases` list is set
/// to the stems in that order, its file rewritten only when the list
/// differs — so the list mirrors the phase files, and an entry naming no
/// phase file is dropped. Every other field, unknown frontmatter keys and
/// the body ride through untouched. Nothing is ever deleted.
///
/// Returns the phases in order, as they now are.
///
/// # Errors
///
/// A store or frontmatter error reading or writing a phase or the roadmap,
/// or what [`rdm_core::io::write_roadmap`] returns.
pub(crate) fn apply_numbering(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    numbering: &[(String, u32)],
) -> Result<Vec<(String, Document<Phase>)>> {
    let mut phases = Vec::with_capacity(numbering.len());
    for (stem, number) in numbering {
        let mut doc = rdm_core::io::load_phase(store, project, roadmap, stem)?;
        if doc.frontmatter.phase != *number {
            doc.frontmatter.phase = *number;
            rdm_core::io::write_phase(store, project, roadmap, stem, &doc)?;
        }
        phases.push((stem.clone(), doc));
    }
    let stems: Vec<String> = numbering.iter().map(|(stem, _)| stem.clone()).collect();
    let mut roadmap_doc = rdm_core::io::load_roadmap(store, project, roadmap)?;
    if roadmap_doc.frontmatter.phases != stems {
        roadmap_doc.frontmatter.phases = stems;
        rdm_core::io::write_roadmap(store, project, roadmap, &roadmap_doc)?;
    }
    Ok(phases)
}

/// `order` numbered `1..=N` in turn.
pub(crate) fn contiguous(order: Vec<String>) -> Vec<(String, u32)> {
    order.into_iter().zip(1..).collect()
}

/// How [`renumber_phases`] reorders a roadmap. Every stem is a phase's
/// resolved stem: callers resolve a number or a legacy `phase-<n>-<slug>`
/// identifier through [`rdm_core::io::resolve_phase_stem`] first.
#[derive(Debug, Clone, Copy)]
pub enum Renumber<'a> {
    /// Move one phase to a 1-based position, shifting the phases between.
    To {
        /// The phase to move.
        stem: &'a str,
        /// Its new position, `1..=N`.
        to: u32,
    },
    /// Set the whole order: every phase of the roadmap exactly once.
    Order(&'a [String]),
}

/// Reorders the phases of `roadmap` and numbers them `1..=N` in the new
/// order, closing any gap or duplicate number the roadmap had.
///
/// The current order is the phase files sorted by their `phase:` field
/// ([`list_phases`]), never the roadmap's possibly stale `phases` list.
/// Only `phase:` fields and the `phases` list are rewritten (see
/// [`apply_numbering`]); no file is renamed or deleted. A renumber that
/// changes nothing writes nothing. Every refusal is decided before the
/// first write.
///
/// Returns the roadmap's phases in their new order.
///
/// # Errors
///
/// [`CoreError::RoadmapNotFound`] when the roadmap does not exist;
/// for [`Renumber::To`], [`CoreError::PhaseNotFound`] when `stem` is not a
/// phase of the roadmap and [`Error::PhasePositionOutOfRange`] when `to` is
/// not in `1..=N`; for [`Renumber::Order`], [`Error::PhaseOrderUnknownStem`],
/// [`Error::PhaseOrderDuplicateStem`] or [`Error::PhaseOrderMissingStem`]
/// (checked in that order) when it is not exactly the roadmap's phases; or
/// a store or frontmatter error reading or writing a phase or the roadmap.
pub fn renumber_phases(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    how: Renumber<'_>,
) -> Result<Vec<(String, Document<Phase>)>> {
    let current: Vec<String> = list_phases(store, project, roadmap)?
        .into_iter()
        .map(|(stem, _)| stem)
        .collect();
    let order = match how {
        Renumber::To { stem, to } => {
            let Some(at) = current.iter().position(|s| s == stem) else {
                return Err(CoreError::PhaseNotFound(stem.to_string()).into());
            };
            let count = current.len();
            let index = usize::try_from(to).unwrap_or(usize::MAX);
            if index == 0 || index > count {
                return Err(Error::PhasePositionOutOfRange {
                    to,
                    count,
                    roadmap: roadmap.to_string(),
                });
            }
            let mut order = current;
            let moved = order.remove(at);
            order.insert(index - 1, moved);
            order
        }
        Renumber::Order(order) => {
            validate_order(&current, order, roadmap)?;
            order.to_vec()
        }
    };
    apply_numbering(store, project, roadmap, &contiguous(order))
}

/// Checks that `order` names each of `current` exactly once: first that it
/// names no other stem, then that it repeats none, then that it leaves
/// none out.
fn validate_order(current: &[String], order: &[String], roadmap: &str) -> Result<()> {
    if let Some(stem) = order.iter().find(|stem| !current.contains(stem)) {
        return Err(Error::PhaseOrderUnknownStem {
            stem: stem.clone(),
            roadmap: roadmap.to_string(),
        });
    }
    let mut seen = std::collections::BTreeSet::new();
    if let Some(stem) = order.iter().find(|stem| !seen.insert(stem.as_str())) {
        return Err(Error::PhaseOrderDuplicateStem(stem.clone()));
    }
    if let Some(stem) = current.iter().find(|stem| !order.contains(stem)) {
        return Err(Error::PhaseOrderMissingStem {
            stem: stem.clone(),
            roadmap: roadmap.to_string(),
        });
    }
    Ok(())
}

/// A phase to add beside an existing one: what [`split_phase`] writes.
///
/// rdm never decides where to cut a phase's prose: the caller supplies the
/// new phase's body and, optionally, the source's replacement body.
#[derive(Debug, Clone)]
pub struct SplitPhase<'a> {
    /// Project the roadmap belongs to.
    pub project: &'a str,
    /// Roadmap holding the source phase.
    pub roadmap: &'a str,
    /// The source phase's resolved stem.
    pub source: &'a str,
    /// The new phase's slug, which is its stem; refused as
    /// [`create_phase`](crate::ops::phase::create_phase) refuses it.
    pub slug: &'a str,
    /// The new phase's title.
    pub title: &'a str,
    /// The new phase's body, verbatim (`None` is empty).
    pub body: Option<&'a str>,
    /// What happens to the source's body: [`BodyUpdate::Keep`] leaves it.
    pub source_body: BodyUpdate,
    /// Insert the new phase ahead of the source instead of after it.
    pub before: bool,
}

/// Written by hand: [`BodyUpdate`] has no default, and the source's body is
/// kept unless the caller says otherwise.
impl Default for SplitPhase<'_> {
    fn default() -> Self {
        SplitPhase {
            project: "",
            roadmap: "",
            source: "",
            slug: "",
            title: "",
            body: None,
            source_body: BodyUpdate::Keep,
            before: false,
        }
    }
}

/// Splits a phase: creates a new phase right after (or, with `before`,
/// right ahead of) the source, and numbers the roadmap's phases `1..=N+1`
/// in that order — the same numbering [`renumber_phases`] writes.
///
/// The new phase is `not-started`, inherits the source's tags, carries no
/// estimate, stamp or completion, and has exactly the given body; the
/// source keeps its body unless `source_body` replaces it. Only the new
/// phase's file is added; the others change only in their `phase:` field
/// (and the source's body when asked), so no file is renamed or deleted,
/// and reviews and links of the source stay on the source. Every refusal is
/// decided before the first write.
///
/// Returns the new phase.
///
/// # Errors
///
/// [`CoreError::RoadmapNotFound`] when the roadmap does not exist;
/// [`CoreError::PhaseNotFound`] when `source` is not one of its phases;
/// [`Error::SplitTerminalPhase`] when the source is `done` or `wont-fix`;
/// what [`validate_new_phase_slug`](crate::ops::phase::validate_new_phase_slug)
/// refuses for `slug`; [`CoreError::DuplicateSlug`] when a phase is already
/// stored under it; [`CoreError::BodyClobberRefused`] when `source_body` is
/// [`BodyUpdate::Set("")`](BodyUpdate::Set) over a non-empty body (use
/// [`BodyUpdate::Clear`]); or a store or frontmatter error reading or
/// writing a phase or the roadmap.
pub fn split_phase(
    kinds: &rdm_core::kind::KindRegistry,
    store: &mut impl Store,
    req: SplitPhase<'_>,
) -> Result<Document<Phase>> {
    let SplitPhase {
        project,
        roadmap,
        source,
        slug,
        title,
        body,
        source_body,
        before,
    } = req;
    let phases = list_phases(store, project, roadmap)?;
    let Some(at) = phases.iter().position(|(stem, _)| stem == source) else {
        return Err(CoreError::PhaseNotFound(source.to_string()).into());
    };
    let source_doc = &phases[at].1;
    let status = source_doc.frontmatter.status;
    if matches!(status, PhaseStatus::Done | PhaseStatus::WontFix) {
        return Err(Error::SplitTerminalPhase {
            stem: source.to_string(),
            status,
        });
    }
    crate::ops::phase::validate_new_phase_slug(kinds, store, project, roadmap, slug)?;
    let stem = crate::ops::phase::phase_stem(slug);
    if rdm_core::io::phase_exists(store, project, roadmap, &stem) {
        return Err(CoreError::DuplicateSlug(stem).into());
    }
    let mut source_after = source_doc.clone();
    source_body.apply(&mut source_after.body)?;

    let mut order: Vec<String> = phases.iter().map(|(stem, _)| stem.clone()).collect();
    order.insert(if before { at } else { at + 1 }, stem.clone());
    let numbering = contiguous(order);
    let number_of = |wanted: &str| {
        numbering
            .iter()
            .find(|(stem, _)| stem == wanted)
            .map(|(_, number)| *number)
            .expect("the numbering holds every phase")
    };

    let doc = Document {
        frontmatter: Phase {
            phase: number_of(&stem),
            title: title.to_string(),
            status: PhaseStatus::NotStarted,
            tags: source_doc.frontmatter.tags.clone(),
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
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_phase(store, project, roadmap, &stem, &doc)?;
    if source_after.body != source_doc.body {
        // Written once, already at its final number, so the numbering
        // below leaves it alone.
        source_after.frontmatter.phase = number_of(source);
        rdm_core::io::write_phase(store, project, roadmap, source, &source_after)?;
    }
    apply_numbering(store, project, roadmap, &numbering)?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};
    use rdm_core::store::MemoryStore;

    #[test]
    fn renumber_keeps_unknown_frontmatter_on_the_phases_and_roadmap_it_rewrites() {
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
        for slug in ["a", "b", "c"] {
            crate::ops::phase::create_phase(
                rdm_core::builtin_kinds::builtin(),
                &mut store,
                crate::ops::phase::CreatePhase {
                    project: "acme",
                    roadmap: "r",
                    slug,
                    title: slug,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let paths = [
            rdm_core::paths::roadmap_path("acme", "r"),
            rdm_core::paths::phase_path("acme", "r", "a"),
            rdm_core::paths::phase_path("acme", "r", "c"),
        ];
        for path in &paths {
            add_unknown_keys(&mut store, path);
        }

        renumber_phases(&mut store, "acme", "r", Renumber::To { stem: "c", to: 1 }).unwrap();

        for path in &paths {
            let frontmatter = stored_frontmatter(&store, path);
            assert!(
                frontmatter.ends_with(BLOCK),
                "{}: {frontmatter}",
                path.as_str()
            );
        }
        assert!(stored_frontmatter(&store, &paths[2]).starts_with("phase: 1\n"));
        assert!(stored_frontmatter(&store, &paths[1]).starts_with("phase: 2\n"));
    }
}
