//! Reading and writing roadmap and phase files: the roadmap and phase
//! kinds' typed view over the store, placed and enumerated through
//! [`crate::kind::registry`].

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::io::{ensure_links_min_rdm_version, parse_stored, parse_stored_at};
use rdm_kernel::kind::AliasForm;
use rdm_kernel::store::{RelPath, Store, VersionedStore};

use crate::model::{Phase, Roadmap};
use crate::{Error, Result};

/// Loads and parses a roadmap document from the store.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the roadmap file does not exist,
/// [`CoreError::Io`] on read failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_roadmap(store: &impl Store, project: &str, roadmap: &str) -> Result<Document<Roadmap>> {
    let path = crate::kind::roadmap_path(project, roadmap);
    if !store.exists(&path) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let content = store.read(&path)?;
    Ok(parse_stored(&path, &content)?)
}

/// Whether phase `phase_stem` of active roadmap `roadmap` exists: its file
/// is there and the phase kind holds that path
/// ([`KindRegistry::holds`](rdm_kernel::kind::KindRegistry::holds)). The stem
/// `roadmap` therefore never names a phase: its path is the roadmap's own
/// `roadmap.md`, which the roadmap kind holds.
#[must_use]
pub fn phase_exists(store: &impl Store, project: &str, roadmap: &str, phase_stem: &str) -> bool {
    let path = crate::kind::phase_path(project, roadmap, phase_stem);
    phase_stored_at(store, rdm_core::vocabulary::ACTIVE, &path)
}

/// Whether `path` exists and is where a phase is stored in `layout`.
fn phase_stored_at(store: &impl Store, layout: &str, path: &RelPath) -> bool {
    store.exists(path) && crate::kind::registry().holds(rdm_core::vocabulary::PHASE, layout, path)
}

/// Loads and parses a phase document from the store.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the phase does not exist
/// ([`phase_exists`]; `roadmap` is never a phase), [`CoreError::Io`] on read
/// failure, or [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`]
/// if the YAML is invalid.
pub fn load_phase(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<Document<Phase>> {
    let path = crate::kind::phase_path(project, roadmap, phase_stem);
    if !phase_stored_at(store, rdm_core::vocabulary::ACTIVE, &path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    let content = store.read(&path)?;
    Ok(parse_stored(&path, &content)?)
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
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a
/// roadmap file has invalid frontmatter.
pub fn list_roadmaps(store: &impl Store, project: &str) -> Result<Vec<Document<Roadmap>>> {
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let mut roadmaps = Vec::new();
    for found in crate::kind::registry().enumerate(
        store,
        rdm_core::vocabulary::ROADMAP,
        Some(rdm_core::vocabulary::ACTIVE),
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
/// [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a
/// phase file has invalid frontmatter.
pub fn list_phases(
    store: &impl Store,
    project: &str,
    roadmap: &str,
) -> Result<Vec<(String, Document<Phase>)>> {
    if !store.exists(&crate::kind::roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let mut phases: Vec<(String, Document<Phase>)> = Vec::new();
    for found in crate::kind::registry().enumerate(
        store,
        rdm_core::vocabulary::PHASE,
        Some(rdm_core::vocabulary::ACTIVE),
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
/// Returns [`CoreError::Io`] on read failure, or frontmatter errors
/// if any archived roadmap file is malformed.
pub fn list_archived_roadmaps(store: &impl Store, project: &str) -> Result<Vec<Document<Roadmap>>> {
    let mut roadmaps = Vec::new();
    for found in crate::kind::registry().enumerate(
        store,
        rdm_core::vocabulary::ROADMAP,
        Some(rdm_core::vocabulary::ARCHIVE),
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
    if !store.exists(&crate::kind::archived_roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let mut phases: Vec<(String, Document<Phase>)> = Vec::new();
    for found in crate::kind::registry().enumerate(
        store,
        rdm_core::vocabulary::PHASE,
        Some(rdm_core::vocabulary::ARCHIVE),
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
/// [`CoreError::Io`] if the roadmap's directory or one of its phase files
/// cannot be read,
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if any phase
/// file of the roadmap — before or after the match — has no frontmatter
/// or frontmatter that does not parse as a phase (the
/// [`CoreError::FrontmatterParse`] names the file), or
/// [`Error::PhaseNotFound`] if no phase of the roadmap has that number.
pub fn resolve_phase_stem(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    identifier: &str,
) -> Result<String> {
    match rdm_core::vocabulary::phase_stem_alias_form(identifier) {
        None => return Ok(identifier.to_string()),
        Some(AliasForm::U32 { .. }) => {
            if !store.exists(&crate::kind::roadmap_path(project, roadmap)) {
                return Err(Error::RoadmapNotFound(roadmap.to_string()));
            }
        }
        Some(AliasForm::NumberedPrefix { .. }) => {}
    }
    resolve_alias_in(
        store,
        project,
        roadmap,
        rdm_core::vocabulary::ACTIVE,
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
    if !store.exists(&crate::kind::archived_roadmap_path(project, roadmap)) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    if rdm_core::vocabulary::phase_stem_alias_form(identifier).is_none() {
        return Ok(identifier.to_string());
    }
    resolve_alias_in(
        store,
        project,
        roadmap,
        rdm_core::vocabulary::ARCHIVE,
        identifier,
    )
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
    crate::kind::registry()
        .resolve_alias(
            store,
            rdm_core::vocabulary::PHASE,
            layout,
            &[("project", project), ("roadmap", roadmap)],
            "stem",
            identifier,
        )?
        .ok_or_else(|| Error::PhaseNotFound(identifier.to_string()))
}

/// Loads and parses an archived roadmap document from the store.
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the archived roadmap file does not
/// exist, [`CoreError::Io`] on read failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_archived_roadmap(
    store: &impl Store,
    project: &str,
    roadmap: &str,
) -> Result<Document<Roadmap>> {
    let path = crate::kind::archived_roadmap_path(project, roadmap);
    if !store.exists(&path) {
        return Err(Error::RoadmapNotFound(roadmap.to_string()));
    }
    let content = store.read(&path)?;
    Ok(parse_stored(&path, &content)?)
}

/// Loads and parses a phase document within an archived roadmap.
///
/// # Errors
///
/// Returns [`Error::PhaseNotFound`] if the archived phase file does not
/// exist or is not a phase's (`roadmap` is never a phase), [`CoreError::Io`]
/// on read failure, or [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`]
/// if the YAML is invalid.
pub fn load_archived_phase(
    store: &impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
) -> Result<Document<Phase>> {
    let path = crate::kind::archived_phase_path(project, roadmap, phase_stem);
    if !phase_stored_at(store, rdm_core::vocabulary::ARCHIVE, &path) {
        return Err(Error::PhaseNotFound(phase_stem.to_string()));
    }
    let content = store.read(&path)?;
    Ok(parse_stored(&path, &content)?)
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
/// exist, [`CoreError::RevisionUnknown`] if `sha` is not a known revision,
/// [`CoreError::BodyAtRevisionMissing`] if `sha` exists but the roadmap file
/// is not present at that revision, [`CoreError::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_roadmap_at(
    store: &impl VersionedStore,
    project: &str,
    roadmap: &str,
    sha: &str,
) -> Result<Document<Roadmap>> {
    let mut doc = load_roadmap(store, project, roadmap)?;
    let path = crate::kind::roadmap_path(project, roadmap);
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
/// [`CoreError::RevisionUnknown`] if `sha` is not a known revision,
/// [`CoreError::BodyAtRevisionMissing`] if `sha` exists but the phase file is
/// not present at that revision, [`CoreError::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_phase_at(
    store: &impl VersionedStore,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    sha: &str,
) -> Result<Document<Phase>> {
    let mut doc = load_phase(store, project, roadmap, phase_stem)?;
    let path = crate::kind::phase_path(project, roadmap, phase_stem);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Phase>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Writes a roadmap document to the store.
///
/// A roadmap is written with its `phases` and `dependencies` spelled as
/// `rdm:` links, so the write also raises the repo's `min_rdm_version` to
/// [`links_min_rdm_version`](rdm_core::config::links_min_rdm_version), staged
/// alongside the roadmap.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if writing fails,
/// [`CoreError::FrontmatterParse`] if the frontmatter cannot be serialized,
/// [`CoreError::LinksFloorConfigParse`] if `rdm.toml` is not valid TOML, so its
/// `min_rdm_version` cannot be raised, or [`CoreError::InvalidConfigValue`] if
/// its `min_rdm_version` is malformed. Nothing is staged on either refusal.
pub fn write_roadmap(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    doc: &Document<Roadmap>,
) -> Result<()> {
    let path = crate::kind::roadmap_path(project, roadmap);
    let content = doc.render()?;
    ensure_links_min_rdm_version(store)?;
    store.write(&path, content)?;
    Ok(())
}

/// Writes a phase document to the store.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if writing fails, or
/// [`CoreError::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_phase(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    phase_stem: &str,
    doc: &Document<Phase>,
) -> Result<()> {
    let path = crate::kind::phase_path(project, roadmap, phase_stem);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PhaseStatus;
    use rdm_core::model::Project;
    use rdm_kernel::store::MemoryStore;

    fn strings<'a>(items: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        items.into_iter().map(ToString::to_string).collect()
    }

    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        // Write a minimal config
        store
            .write(
                &rdm_core::paths::config_path(),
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        store
            .write(
                &rdm_core::paths::project_md_path("test"),
                project_doc.render().unwrap(),
            )
            .unwrap();
        store
    }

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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    fn rdm_toml(store: &MemoryStore) -> String {
        store.read(&rdm_core::paths::config_path()).unwrap()
    }

    #[test]
    fn writing_a_roadmap_stamps_the_links_min_rdm_version_once() {
        let mut store = setup_store();
        store.commit().unwrap();
        write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap();

        let stamped = format!(
            "min_rdm_version = \"{}\"\ndefault_project = \"test\"\n",
            rdm_core::config::links_min_rdm_version()
        );
        assert_eq!(rdm_toml(&store), stamped);
        let written = store
            .read(&crate::kind::roadmap_path("test", "alpha"))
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
        let last = store.revisions_of(&rdm_core::paths::config_path()).unwrap();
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
            .write(&rdm_core::paths::config_path(), higher.clone())
            .unwrap();
        write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap();
        assert_eq!(rdm_toml(&store), higher);
    }

    #[test]
    fn writing_a_roadmap_into_a_repo_with_unparseable_rdm_toml_is_refused_and_stages_nothing() {
        let mut store = setup_store();
        let broken = "default_project = \"test\"\ninvalid = [\n".to_string();
        store
            .write(&rdm_core::paths::config_path(), broken.clone())
            .unwrap();
        store.commit().unwrap();
        let head = store.head_sha().unwrap();

        let err = write_roadmap(&mut store, "test", "alpha", &linked_roadmap()).unwrap_err();
        let Error::Core(CoreError::LinksFloorConfigParse { ref path, .. }) = err else {
            panic!("expected LinksFloorConfigParse, got {err:?}");
        };
        assert_eq!(path, "rdm.toml");
        let message = err.to_string();
        for needle in ["rdm.toml", "min_rdm_version", "fix the TOML syntax"] {
            assert!(message.contains(needle), "{needle} missing from: {message}");
        }

        assert!(!store.exists(&crate::kind::roadmap_path("test", "alpha")));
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
        assert!(!store.exists(&rdm_core::paths::config_path()));
    }

    #[test]
    fn reading_a_bare_spelled_roadmap_stages_nothing() {
        let mut store = setup_store();
        store
            .write(
                &crate::kind::roadmap_path("test", "alpha"),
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
        list_roadmaps(&store, "test").unwrap();
        list_phases(&store, "test", "alpha").unwrap();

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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let path = crate::kind::archived_roadmap_path("test", "alpha");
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let path = crate::kind::archived_phase_path("test", "alpha", "phase-1-one");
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

    /// Writes roadmap `slug` and its phases `(number, stem)` in `layout`.
    fn seed_layout(store: &mut MemoryStore, layout: &str, slug: &str, phases: &[(u32, &str)]) {
        use crate::kind::registry;
        use rdm_core::vocabulary::{PHASE, ROADMAP};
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let bound = [("project", "test"), ("roadmap", slug)];
        let path = registry().path(ROADMAP, layout, &bound).unwrap();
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
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            };
            let path = registry()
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
        seed_layout(&mut store, rdm_core::vocabulary::ACTIVE, "beta", &[]);
        seed_layout(&mut store, rdm_core::vocabulary::ACTIVE, "alpha", &[]);
        seed_layout(&mut store, rdm_core::vocabulary::ARCHIVE, "old", &[]);
        let slugs: Vec<String> = list_roadmaps(&store, "test")
            .unwrap()
            .into_iter()
            .map(|doc| doc.frontmatter.roadmap)
            .collect();
        assert_eq!(slugs, ["alpha", "beta"]);
        assert!(matches!(
            list_roadmaps(&store, "nope"),
            Err(Error::Core(CoreError::ProjectNotFound(_)))
        ));
    }

    #[test]
    fn list_phases_and_archived_phases_sort_by_number() {
        let mut store = setup_store();
        let phases = [(2, "phase-2-b"), (10, "phase-10-c"), (1, "phase-1-a")];
        seed_layout(&mut store, rdm_core::vocabulary::ACTIVE, "alpha", &phases);
        seed_layout(&mut store, rdm_core::vocabulary::ARCHIVE, "old", &phases);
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
            rdm_core::vocabulary::ARCHIVE,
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
            rdm_core::vocabulary::ARCHIVE,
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
            rdm_core::vocabulary::ACTIVE,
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
            rdm_core::vocabulary::ARCHIVE,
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
            rdm_core::vocabulary::ACTIVE,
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
        if layout == rdm_core::vocabulary::ACTIVE {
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
        if layout == rdm_core::vocabulary::ACTIVE {
            load_phase(store, "test", slug, stem)
        } else {
            load_archived_phase(store, "test", slug, stem)
        }
    }

    #[test]
    fn a_legacy_identifier_names_a_bare_phase_and_never_the_reverse() {
        use rdm_core::vocabulary::{ACTIVE, ARCHIVE};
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
        use rdm_core::vocabulary::{ACTIVE, ARCHIVE};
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
        assert!(store.exists(&crate::kind::roadmap_path("test", "alpha")));
    }

    #[test]
    fn a_legacy_identifier_on_a_missing_roadmap_passes_through() {
        let store = setup_store();
        assert_eq!(
            resolve_phase_stem(&store, "test", "nope", "phase-1-a").unwrap(),
            "phase-1-a"
        );
    }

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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        write_phase(store, "test", "alpha", "phase-1-one", &doc).unwrap();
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
        assert!(
            matches!(err, Error::Core(CoreError::RevisionUnknown { .. })),
            "got {err:?}"
        );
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
            matches!(err, Error::Core(CoreError::BodyAtRevisionMissing { .. })),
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
        assert!(matches!(
            err,
            Error::Core(CoreError::RevisionUnknown { .. })
        ));
    }

    #[test]
    fn load_phase_at_missing_at_revision() {
        let mut store = setup_store();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_phase(&mut store, "body");
        store.commit().unwrap();
        let err = load_phase_at(&store, "test", "alpha", "phase-1-one", &pre).unwrap_err();
        assert!(matches!(
            err,
            Error::Core(CoreError::BodyAtRevisionMissing { .. })
        ));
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
                priority: Some(rdm_core::model::Priority::High),
                tags: Some(strings(["yes", "on", "nan", "true", "0X1F", ""])),
            },
            body: "The roadmap.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_PHASE`] holds.
    fn previous_phase() -> Document<Phase> {
        use rdm_core::model::{Difficulty, GateOverride, ModelTier};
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
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// Stores `file`, a file the previous writer wrote, at `path` and
    /// asserts that it is read to `expected`, that writing what was read
    /// and reading it again gives the same document, and that writing that
    /// a second time leaves the stored bytes as the first write left them.
    /// Each file holds single quotes, so it is not written back as it was:
    /// the first write reformats it, and only the first.
    fn assert_previous_file_keeps_its_document<T>(
        path: &RelPath,
        file: &str,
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
        assert_ne!(first, file, "{path}: rewritten as it was");

        write(&mut store, &reloaded).unwrap();
        let second = store.read(path).unwrap();
        assert_eq!(second, first, "{path}: written a second time");
    }

    fn day(date: &str) -> jiff::civil::Date {
        date.parse().unwrap()
    }

    #[test]
    fn a_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        assert_previous_file_keeps_its_document(
            &crate::kind::roadmap_path("rdm", "alpha"),
            PREVIOUS_ROADMAP,
            &previous_roadmap(),
            |store| load_roadmap(store, "rdm", "alpha"),
            |store, doc| write_roadmap(store, "rdm", "alpha", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::kind::phase_path("rdm", "alpha", "phase-3-three"),
            PREVIOUS_PHASE,
            &previous_phase(),
            |store| load_phase(store, "rdm", "alpha", "phase-3-three"),
            |store, doc| write_phase(store, "rdm", "alpha", "phase-3-three", doc),
        );
    }
}
