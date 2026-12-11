//! Revision history of a phase or task document.
//!
//! [`phase_history`] and [`task_history`] list every committed revision that
//! changed an item's file, oldest first, and parse each one with the same
//! parser [`crate::io::load_phase_at`] / [`crate::io::load_task_at`] use. This
//! is how a caller recovers the item's status, difficulty and body as they
//! were at every step: the needs-review → in-progress bounces, the `blocked`
//! parks, the body as written when work began.
//!
//! A revision whose stored text no longer parses (an old frontmatter format)
//! is reported as [`HistoryEntry::Unparseable`] with the matchable core
//! [`Error`] rather than aborting the whole history, and a revision that
//! deleted the file is [`HistoryEntry::Removed`].
//!
//! Renames are not followed (see [`VersionedStore::revisions_of`]): a phase
//! that was renumbered has no history from before the rename. An archived
//! roadmap's phases are the one move this module knows about: their history
//! joins the revisions at the live path with those at the archive path.

use crate::document::Document;
use crate::error::{Error, Result};
use crate::model::{Phase, Task};
use crate::store::{RelPath, Revision, VersionedStore};

/// One revision of a document's history.
#[derive(Debug)]
pub enum HistoryEntry<T> {
    /// The revision's stored text parsed.
    Parsed {
        /// The revision.
        revision: Revision,
        /// The document as it was at that revision.
        document: Document<T>,
    },
    /// The revision's stored text did not parse (for example a frontmatter
    /// format that predates the current model).
    Unparseable {
        /// The revision.
        revision: Revision,
        /// Why it did not parse — usually [`Error::FrontmatterParse`] or
        /// [`Error::FrontmatterMissing`], naming the path and revision.
        error: Error,
    },
    /// The revision deleted the document (or moved it away).
    Removed {
        /// The revision.
        revision: Revision,
    },
}

impl<T> HistoryEntry<T> {
    /// The revision this entry describes.
    #[must_use]
    pub fn revision(&self) -> &Revision {
        match self {
            Self::Parsed { revision, .. }
            | Self::Unparseable { revision, .. }
            | Self::Removed { revision } => revision,
        }
    }

    /// The parsed document, when this revision parsed.
    #[must_use]
    pub fn document(&self) -> Option<&Document<T>> {
        match self {
            Self::Parsed { document, .. } => Some(document),
            _ => None,
        }
    }
}

/// Reads and parses every revision of `path`, oldest first.
fn history_at<T>(store: &impl VersionedStore, path: &RelPath) -> Result<Vec<HistoryEntry<T>>>
where
    T: for<'de> serde::Deserialize<'de> + crate::document::DeclaredKeys,
{
    let mut entries = Vec::new();
    for revision in store.revisions_of(path)? {
        let entry = match store.fetch_body_at(path, &revision.sha) {
            Ok(text) => match crate::io::parse_stored_at::<T>(path, &revision.sha, &text) {
                Ok(document) => HistoryEntry::Parsed { revision, document },
                Err(error) => HistoryEntry::Unparseable { revision, error },
            },
            Err(rdm_kernel::Error::BodyAtRevisionMissing { .. }) => {
                HistoryEntry::Removed { revision }
            }
            Err(other) => return Err(other.into()),
        };
        entries.push(entry);
    }
    Ok(entries)
}

/// Lists every committed revision of a phase, oldest first, each parsed.
///
/// The history covers the phase's live path and, for an archived roadmap,
/// its archive path, merged by commit time. A revision that moved the file
/// into the archive appears once, as the parsed archive copy, not also as a
/// removal of the live copy. Renumbered or renamed phases have no history
/// from before the rename.
///
/// An empty list means no revision ever touched the phase (for example it
/// exists only as a staged change).
///
/// # Errors
///
/// Returns [`Error::HistoryUnavailable`] when the backend has no history, or
/// any other store error while reading it. A revision that fails to parse is
/// not an error: it is a [`HistoryEntry::Unparseable`] entry.
///
/// # Examples
///
/// ```
/// use rdm_core::model::PhaseStatus;
/// use rdm_core::ops::history::phase_history;
/// use rdm_core::ops::{self, BodyUpdate, CreatePhase, CreateRoadmap, TagsUpdate, TitleUpdate};
/// use rdm_core::store::{MemoryStore, Store};
///
/// let mut store = MemoryStore::new();
/// ops::init::init(&mut store).unwrap();
/// ops::project::create_project(&mut store, "acme", "Acme").unwrap();
/// ops::roadmap::create_roadmap(&mut store, CreateRoadmap {
///     project: "acme", slug: "auth", title: "Auth", ..Default::default()
/// }).unwrap();
/// ops::phase::create_phase(&mut store, CreatePhase {
///     project: "acme", roadmap: "auth", slug: "core", title: "Core", ..Default::default()
/// }).unwrap();
/// store.commit().unwrap();
/// ops::phase::update_phase(
///     &mut store, "acme", "auth", "phase-1-core", Some(PhaseStatus::Done),
///     TagsUpdate::Keep, BodyUpdate::Keep, None, None, None, None, TitleUpdate::Keep,
/// ).unwrap();
/// store.commit().unwrap();
///
/// let history = phase_history(&store, "acme", "auth", "phase-1-core").unwrap();
/// let statuses: Vec<_> = history
///     .iter()
///     .map(|e| e.document().unwrap().frontmatter.status)
///     .collect();
/// assert_eq!(statuses, [PhaseStatus::NotStarted, PhaseStatus::Done]);
/// ```
pub fn phase_history(
    store: &impl VersionedStore,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<Vec<HistoryEntry<Phase>>> {
    let live = history_at::<Phase>(
        store,
        &crate::paths::phase_path(project, roadmap, phase_stem),
    )?;
    let archived = history_at::<Phase>(
        store,
        &crate::paths::archived_phase_path(project, roadmap, phase_stem),
    )?;
    if archived.is_empty() {
        return Ok(live);
    }
    let archived_shas: std::collections::BTreeSet<String> =
        archived.iter().map(|e| e.revision().sha.clone()).collect();
    let mut merged: Vec<HistoryEntry<Phase>> = live
        .into_iter()
        .filter(|e| {
            !(matches!(e, HistoryEntry::Removed { .. })
                && archived_shas.contains(&e.revision().sha))
        })
        .collect();
    merged.extend(archived);
    // Stable: equal times keep live-before-archive order.
    merged.sort_by_key(|e| e.revision().committed_at);
    Ok(merged)
}

/// Lists every committed revision of a task, oldest first, each parsed.
///
/// # Errors
///
/// As for [`phase_history`].
pub fn task_history(
    store: &impl VersionedStore,
    project: &str,
    task_slug: &str,
) -> Result<Vec<HistoryEntry<Task>>> {
    history_at::<Task>(store, &crate::paths::task_path(project, task_slug))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Difficulty, PhaseStatus, Priority, TaskStatus};
    use crate::ops::{
        BodyUpdate, CreatePhase, CreateRoadmap, CreateTask, DifficultyUpdate, ModelTierUpdate,
        TagsUpdate, TitleUpdate,
    };
    use crate::store::{MemoryStore, Store, VersionedStore};

    fn setup() -> MemoryStore {
        let mut store = MemoryStore::new();
        crate::ops::init::init(&mut store).unwrap();
        crate::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            CreateRoadmap {
                project: "acme",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            CreatePhase {
                project: "acme",
                roadmap: "auth",
                slug: "core",
                title: "Core",
                body: Some("original body"),
                ..Default::default()
            },
        )
        .unwrap();
        store.commit().unwrap();
        store
    }

    fn set(store: &mut MemoryStore, status: PhaseStatus, body: BodyUpdate) {
        crate::ops::phase::update_phase(
            store,
            "acme",
            "auth",
            "phase-1-core",
            Some(status),
            TagsUpdate::Keep,
            body,
            None,
            None,
            None,
            None,
            TitleUpdate::Keep,
        )
        .unwrap();
        store.commit().unwrap();
    }

    #[test]
    fn phase_history_records_every_status_body_and_difficulty_in_order() {
        let mut store = setup();
        crate::ops::phase::set_phase_estimate(
            &mut store,
            "acme",
            "auth",
            "phase-1-core",
            DifficultyUpdate::Set(Difficulty::Easy),
            ModelTierUpdate::Keep,
        )
        .unwrap();
        store.commit().unwrap();
        set(&mut store, PhaseStatus::InProgress, BodyUpdate::Keep);
        set(
            &mut store,
            PhaseStatus::NeedsReview,
            BodyUpdate::Set("edited mid-flight".to_string()),
        );
        set(&mut store, PhaseStatus::InProgress, BodyUpdate::Keep);
        set(&mut store, PhaseStatus::Done, BodyUpdate::Keep);

        let history = phase_history(&store, "acme", "auth", "phase-1-core").unwrap();
        let docs: Vec<_> = history.iter().map(|e| e.document().unwrap()).collect();
        let statuses: Vec<_> = docs.iter().map(|d| d.frontmatter.status).collect();
        assert_eq!(
            statuses,
            [
                PhaseStatus::NotStarted,
                PhaseStatus::NotStarted,
                PhaseStatus::InProgress,
                PhaseStatus::NeedsReview,
                PhaseStatus::InProgress,
                PhaseStatus::Done,
            ]
        );
        let difficulties: Vec<_> = docs.iter().map(|d| d.frontmatter.difficulty).collect();
        assert_eq!(difficulties[0], None);
        assert!(
            difficulties[1..]
                .iter()
                .all(|d| *d == Some(Difficulty::Easy))
        );
        assert_eq!(docs[2].body.trim(), "original body");
        assert_eq!(docs[3].body.trim(), "edited mid-flight");
        assert_eq!(docs[5].body.trim(), "edited mid-flight");
        let times: Vec<_> = history.iter().map(|e| e.revision().committed_at).collect();
        assert!(times.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn an_unparseable_revision_is_an_entry_not_a_failure() {
        let mut store = setup();
        let path = crate::paths::phase_path("acme", "auth", "phase-1-core");
        let good = store.read(&path).unwrap();
        store
            .write(&path, "---\nphase: [not a number\n---\nbody\n".to_string())
            .unwrap();
        store.commit().unwrap();
        let bad_sha = store.head_sha().unwrap();
        store.write(&path, good).unwrap();
        store
            .write(&path, store.read(&path).unwrap() + "\nmore\n")
            .unwrap();
        store.commit().unwrap();

        let history = phase_history(&store, "acme", "auth", "phase-1-core").unwrap();
        assert_eq!(history.len(), 3);
        assert!(matches!(history[0], HistoryEntry::Parsed { .. }));
        match &history[1] {
            HistoryEntry::Unparseable { error, revision } => {
                assert!(matches!(error, Error::FrontmatterParse(_)), "{error:?}");
                assert_eq!(revision.sha, bad_sha);
            }
            other => panic!("expected Unparseable, got {other:?}"),
        }
        assert!(matches!(history[2], HistoryEntry::Parsed { .. }));
    }

    #[test]
    fn archived_phase_history_joins_live_and_archive_paths() {
        let mut store = setup();
        set(&mut store, PhaseStatus::Done, BodyUpdate::Keep);
        crate::ops::roadmap::archive_roadmap(&mut store, "acme", "auth", false).unwrap();
        store.commit().unwrap();

        let history = phase_history(&store, "acme", "auth", "phase-1-core").unwrap();
        let statuses: Vec<_> = history
            .iter()
            .map(|e| e.document().expect("no removal entry").frontmatter.status)
            .collect();
        assert_eq!(
            statuses,
            [
                PhaseStatus::NotStarted,
                PhaseStatus::Done,
                PhaseStatus::Done
            ]
        );
    }

    #[test]
    fn a_deleted_task_ends_with_a_removed_entry() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "acme",
                slug: "fix",
                title: "Fix",
                priority: Priority::Low,
                tags: None,
                body: None,
            },
        )
        .unwrap();
        store.commit().unwrap();
        store
            .delete(&crate::paths::task_path("acme", "fix"))
            .unwrap();
        store.commit().unwrap();

        let history = task_history(&store, "acme", "fix").unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(
            history[0].document().unwrap().frontmatter.status,
            TaskStatus::Open
        );
        assert!(matches!(history[1], HistoryEntry::Removed { .. }));
    }

    #[test]
    fn an_untouched_item_has_no_history() {
        let store = setup();
        assert!(task_history(&store, "acme", "nope").unwrap().is_empty());
    }
}
