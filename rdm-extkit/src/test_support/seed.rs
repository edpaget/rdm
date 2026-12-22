//! Roadmaps, phases and tasks written straight to the store, for tests
//! whose subject is not a roadmap, phase or task operation: those
//! operations live in the roadmaps and tasks extensions, which no other
//! extension depends on. Every kind is written as the text its file format
//! holds, through no typed view; an edit goes through the registry the test
//! assembled, which orders the declared keys as the kind's owner does.

use rdm_core::error::{Error, Result};
use rdm_core::model::{Difficulty, ModelTier, Priority};
use rdm_core::vocabulary::{ACTIVE, PHASE};
use rdm_kernel::store::{DirEntryKind, RelPath, Store};

use super::DocEdit;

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
    created: jiff::civil::Date,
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
        created: jiff::ZonedDateTime::now().date(),
        tags: rdm_kernel::tags::normalize_optional_tags(req.tags),
        close_reason: req.close_reason,
    };
    let path = RelPath::new(&format!("projects/{}/tasks/{}.md", req.project, req.slug))?;
    store.write(&path, rendered(&frontmatter, req.body)?)?;
    Ok(path)
}

/// `frontmatter` and `body` (`None` is empty) as the text of a document.
fn rendered(frontmatter: &impl serde::Serialize, body: Option<&str>) -> Result<String> {
    let entries = rdm_kernel::frontmatter::serialized_entries(frontmatter)
        .map_err(Error::FrontmatterParse)?;
    Ok(rdm_kernel::doc::Doc::from_parts(entries, body.unwrap_or_default().to_string()).render()?)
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
    store: &mut impl rdm_kernel::store::Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    slug: &str,
    status: &str,
) -> rdm_core::error::Result<()> {
    let terminal =
        super::task_stage(kinds, status).is_some_and(rdm_kernel::kind::Lifecycle::is_terminal);
    let completed = terminal.then(today);
    let missing = || Error::DocumentNotFound(format!("task/{slug}"));
    let path = super::task_path(kinds, project, slug).ok_or_else(missing)?;
    super::rewrite_doc(
        store,
        kinds,
        rdm_core::vocabulary::TASK,
        &path,
        &[
            ("status", Some(serde_json::json!(status))),
            ("completed", completed),
        ],
        None,
    )?
    .map(drop)
    .ok_or_else(missing)
}

/// Today's date, as a frontmatter value.
fn today() -> serde_json::Value {
    serde_json::json!(jiff::ZonedDateTime::now().date().to_string())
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

/// A seeded roadmap's frontmatter, in the order the roadmap file format
/// writes its keys.
#[derive(serde::Serialize)]
struct SeededRoadmap<'a> {
    project: &'a str,
    roadmap: &'a str,
    title: &'a str,
    phases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<Priority>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
}

/// The directory roadmap `roadmap` of `project` lives in.
fn roadmap_dir(project: &str, roadmap: &str) -> String {
    format!("projects/{project}/roadmaps/{roadmap}")
}

/// Writes `req` as a roadmap with no phases and no dependencies, at
/// `projects/<project>/roadmaps/<slug>/roadmap.md`, as the text the
/// roadmaps extension writes for it, and returns the path. As the
/// roadmaps extension does, it raises `rdm.toml`'s `min_rdm_version` to
/// the first release that reads link-spelled references.
///
/// # Errors
///
/// [`Error::InvalidPath`] for a slug that names no directory,
/// [`Error::FrontmatterParse`] if the frontmatter cannot be written, the
/// `min_rdm_version` raise's, or the write's error.
pub fn seed_roadmap(store: &mut impl Store, req: SeedRoadmap<'_>) -> Result<RelPath> {
    let frontmatter = SeededRoadmap {
        project: req.project,
        roadmap: req.slug,
        title: req.title,
        phases: Vec::new(),
        priority: req.priority,
        tags: rdm_kernel::tags::normalize_optional_tags(req.tags),
    };
    let path = RelPath::new(&format!(
        "{}/roadmap.md",
        roadmap_dir(req.project, req.slug)
    ))?;
    let content = rendered(&frontmatter, req.body)?;
    rdm_core::io::ensure_links_min_rdm_version(store)?;
    store.write(&path, content)?;
    Ok(path)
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

/// A seeded phase's frontmatter, in the order the phase file format writes
/// its keys.
#[derive(serde::Serialize)]
struct SeededPhase<'a> {
    phase: u32,
    title: &'a str,
    status: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    difficulty: Option<Difficulty>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<ModelTier>,
}

/// Writes `req` as a phase under its legacy stem `phase-<number>-<slug>`,
/// the way an existing plan repo holds it, appends a link to it to its
/// roadmap's phase list, and returns the phase's path.
///
/// # Errors
///
/// [`Error::DocumentNotFound`] if the roadmap does not exist, a phase file
/// of the roadmap that does not parse while the number is found, or the
/// write's error.
pub fn seed_phase(store: &mut impl Store, req: SeedPhase<'_>) -> Result<RelPath> {
    seed_phase_as(store, req, legacy_stem)
}

/// The legacy stem `phase-<number>-<slug>` an existing plan repo stores a
/// phase under, and [`seed_phase`] writes.
#[must_use]
pub fn legacy_stem(number: u32, slug: &str) -> String {
    format!("phase-{number}-{slug}")
}

/// The stem of the phase stored at `path`, as [`seed_phase`] and
/// [`seed_bare_phase`] return it: its file name without `.md`.
#[must_use]
pub fn stem_of(path: &RelPath) -> &str {
    path.file_name()
        .and_then(|name| name.strip_suffix(".md"))
        .unwrap_or_default()
}

/// As [`seed_phase`], but under the bare stem `<slug>`, the way a newly
/// created phase is stored.
///
/// # Errors
///
/// As [`seed_phase`].
pub fn seed_bare_phase(store: &mut impl Store, req: SeedPhase<'_>) -> Result<RelPath> {
    seed_phase_as(store, req, |_, slug| slug.to_string())
}

/// A phase's number, the one field [`next_number`] reads.
#[derive(serde::Deserialize)]
struct Numbered {
    phase: u32,
}

/// A roadmap's phase list, the one field [`seed_phase_as`] edits.
#[derive(serde::Deserialize)]
struct Phases {
    phases: Vec<String>,
}

/// One past the highest `phase:` among the phase files of the roadmap in
/// `dir` (every `.md` file beside its `roadmap.md`), or 1 when it has none.
fn next_number(store: &impl Store, dir: &RelPath) -> Result<u32> {
    let mut last = 0;
    for entry in store.list(dir)? {
        if entry.kind != DirEntryKind::File
            || !entry.name.ends_with(".md")
            || entry.name == "roadmap.md"
        {
            continue;
        }
        let path = dir.join(&entry.name)?;
        let doc = super::read_doc(store, &path)?.expect("a listed file exists");
        let numbered: Numbered = super::read_fields(&doc)?;
        last = last.max(numbered.phase);
    }
    Ok(last + 1)
}

/// Writes `req` as a phase under the stem `stem` makes of its number and
/// slug.
fn seed_phase_as(
    store: &mut impl Store,
    req: SeedPhase<'_>,
    stem: impl FnOnce(u32, &str) -> String,
) -> Result<RelPath> {
    let dir = RelPath::new(&roadmap_dir(req.project, req.roadmap))?;
    let roadmap_path = dir.join("roadmap.md")?;
    let roadmap = super::read_doc(&*store, &roadmap_path)?
        .ok_or_else(|| Error::DocumentNotFound(format!("roadmap/{}", req.roadmap)))?;
    let number = match req.number {
        Some(number) => number,
        None => next_number(&*store, &dir)?,
    };
    let stem = stem(number, req.slug);
    let frontmatter = SeededPhase {
        phase: number,
        title: req.title,
        status: "not-started",
        tags: rdm_kernel::tags::normalize_optional_tags(req.tags),
        difficulty: req.difficulty,
        model: req.model,
    };
    let path = dir.join(&format!("{stem}.md"))?;
    store.write(&path, rendered(&frontmatter, req.body)?)?;

    // The roadmap's `phases` entry gains a link to the phase, in place;
    // every other entry keeps its source text.
    let mut phases = super::read_fields::<Phases>(&roadmap)?.phases;
    phases.push(format!("rdm:phase/{}/{stem}", req.roadmap));
    let mut one = serde_json::Map::new();
    one.insert("phases".to_string(), serde_json::json!(phases));
    let mut replacement =
        rdm_kernel::frontmatter::serialized_entries(&one).map_err(Error::FrontmatterParse)?;
    let (mut entries, body) = roadmap.into_parts();
    let at = entries
        .iter()
        .position(|entry| entry.key() == "phases")
        .expect("a roadmap read with its phases has a phases entry");
    entries[at] = replacement.remove(0);
    let content = rdm_kernel::doc::Doc::from_parts(entries, body).render()?;
    rdm_core::io::ensure_links_min_rdm_version(store)?;
    store.write(&roadmap_path, content)?;
    Ok(path)
}

/// Where phase `stem` of active roadmap `roadmap` of `project` lives, as
/// `kinds` places it, or [`Error::DocumentNotFound`] when no phase is
/// there.
fn existing_phase(
    store: &impl Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
    stem: &str,
) -> Result<RelPath> {
    kinds
        .path(
            PHASE,
            ACTIVE,
            &[("project", project), ("roadmap", roadmap), ("stem", stem)],
        )
        .filter(|path| kinds.holds(PHASE, ACTIVE, path) && store.exists(path))
        .ok_or_else(|| Error::DocumentNotFound(format!("phase/{roadmap}/{stem}")))
}

/// Rewrites phase `stem` of `roadmap` in place, at the path `kinds` places
/// it, with `edits` applied to its frontmatter and, with `body`, its body
/// replaced by what `body` makes of the old one; the declared keys are laid
/// out as `kinds`' phase kind declares them. Returns the phase's path.
///
/// # Errors
///
/// [`Error::DocumentNotFound`] if the phase does not exist, or the read's,
/// the parse's or the write's error.
pub fn edit_phase(
    store: &mut impl Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
    stem: &str,
    edits: &[DocEdit<'_>],
    body: Option<&dyn Fn(&str) -> String>,
) -> Result<RelPath> {
    let path = existing_phase(&*store, kinds, project, roadmap, stem)?;
    super::rewrite_doc(store, kinds, PHASE, &path, edits, body)?;
    Ok(path)
}

/// Moves phase `stem` of `roadmap` to `status`, stamping `completed` today
/// on a status whose stage `kinds`' phase kind declares terminal, and
/// otherwise clearing it and `commit`.
///
/// # Errors
///
/// As [`edit_phase`].
pub fn set_phase_status(
    store: &mut impl Store,
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    roadmap: &str,
    stem: &str,
    status: &str,
) -> Result<()> {
    let terminal = kinds
        .kind(PHASE)
        .and_then(|kind| kind.stage_of(status))
        .is_some_and(rdm_kernel::kind::Lifecycle::is_terminal);
    let mut edits: Vec<DocEdit<'_>> = vec![("status", Some(serde_json::json!(status)))];
    if terminal {
        edits.push(("completed", Some(today())));
    } else {
        edits.extend([("completed", None), ("commit", None)]);
    }
    edit_phase(store, kinds, project, roadmap, stem, &edits, None).map(drop)
}
