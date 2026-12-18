//! Conflict classification for merge conflict paths.
//!
//! Maps file paths to rdm item types so conflict output can show
//! rdm-aware context (e.g., "Roadmap: my-roadmap" instead of a raw path).
//!
//! The git backend reports conflicts as raw repository-relative paths
//! (`MergeConflictResult::conflicted_files` from `GitRepo::git_pull`, and
//! `GitRepo::git_list_unmerged`); callers apply [`classify_path`] to them.

use crate::kind::KindRegistry;
use crate::vocabulary::{ACTIVE, PHASE, ROADMAP, TASK};

/// The kind of rdm item a conflicted path belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictItemKind {
    /// A roadmap file (`projects/<proj>/roadmaps/<slug>/roadmap.md`).
    Roadmap,
    /// A phase file (`projects/<proj>/roadmaps/<slug>/<stem>.md`).
    Phase,
    /// A task file (`projects/<proj>/tasks/<slug>.md`).
    Task,
    /// A file that doesn't match any known rdm pattern.
    Other,
}

/// A classified conflict item with path and optional rdm context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictItem {
    /// The relative file path within the repository.
    pub path: String,
    /// The kind of rdm item this path represents.
    pub kind: ConflictItemKind,
    /// The project name, if the path is inside a `projects/<name>/` directory.
    pub project: Option<String>,
    /// The roadmap slug, if applicable.
    pub roadmap: Option<String>,
    /// The item slug or stem (e.g., task slug or phase stem).
    pub slug: Option<String>,
}

/// Classifies a repository-relative file path into an rdm item type.
///
/// The kind comes from `kinds`, the registry the caller's host assembled:
/// an active roadmap, phase or task is classified as one only when its
/// layout renders the path back exactly. Everything else — archived items,
/// plans, reviews, runs, and any path no layout renders, including one
/// with a segment [`RelPath`](crate::store::RelPath) refuses — is
/// [`ConflictItemKind::Other`]. Never panics.
///
/// # Examples
///
/// ```
/// use rdm_core::conflict::{classify_path, ConflictItemKind};
/// use rdm_core::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_core::vocabulary::{ACTIVE, ROADMAP};
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(KindSpec {
///     name: ROADMAP,
///     id: "{roadmap}",
///     layouts: &[Layout { name: ACTIVE, template: "projects/{project}/roadmaps/{roadmap}/roadmap.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     hooks: KindHooks::NONE,
///     parts: None,
/// }).unwrap();
/// let item = classify_path(&kinds, "projects/myproj/roadmaps/auth/roadmap.md");
/// assert_eq!(item.kind, ConflictItemKind::Roadmap);
/// assert_eq!(item.project.as_deref(), Some("myproj"));
/// assert_eq!(item.roadmap.as_deref(), Some("auth"));
/// ```
pub fn classify_path(kinds: &KindRegistry, path: &str) -> ConflictItem {
    let other = ConflictItem {
        path: path.to_string(),
        kind: ConflictItemKind::Other,
        project: None,
        roadmap: None,
        slug: None,
    };
    let Some(at) = kinds.classify(path) else {
        return other;
    };
    let (kind, slug_var) = match (at.kind(), at.layout()) {
        (ROADMAP, ACTIVE) => (ConflictItemKind::Roadmap, "roadmap"),
        (PHASE, ACTIVE) => (ConflictItemKind::Phase, "stem"),
        (TASK, ACTIVE) => (ConflictItemKind::Task, "task"),
        _ => return other,
    };
    // Only a path rdm would write for the item counts: one the layout
    // renders back to exactly, so an unnormalized or unrepresentable
    // spelling (`projects//tasks/x.md`, a `..` segment) stays `Other`.
    let bindings: Vec<(&str, &str)> = at
        .bindings()
        .iter()
        .map(|(var, value)| (*var, value.as_str()))
        .collect();
    let round_trips = kinds
        .path(at.kind(), at.layout(), &bindings)
        .is_some_and(|rendered| rendered.as_str() == path);
    if !round_trips {
        return other;
    }
    ConflictItem {
        path: path.to_string(),
        kind,
        project: at.var("project").map(str::to_string),
        roadmap: at.var("roadmap").map(str::to_string),
        slug: at.var(slug_var).map(str::to_string),
    }
}

impl std::fmt::Display for ConflictItemKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConflictItemKind::Roadmap => write!(f, "Roadmap"),
            ConflictItemKind::Phase => write!(f, "Phase"),
            ConflictItemKind::Task => write!(f, "Task"),
            ConflictItemKind::Other => write!(f, "Other"),
        }
    }
}

impl std::fmt::Display for ConflictItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            ConflictItemKind::Roadmap => {
                write!(
                    f,
                    "{} (project: {}, roadmap: {})",
                    self.kind,
                    self.project.as_deref().unwrap_or("?"),
                    self.slug.as_deref().unwrap_or("?"),
                )
            }
            ConflictItemKind::Phase => {
                write!(
                    f,
                    "{} (project: {}, roadmap: {}, phase: {})",
                    self.kind,
                    self.project.as_deref().unwrap_or("?"),
                    self.roadmap.as_deref().unwrap_or("?"),
                    self.slug.as_deref().unwrap_or("?"),
                )
            }
            ConflictItemKind::Task => {
                write!(
                    f,
                    "{} (project: {}, task: {})",
                    self.kind,
                    self.project.as_deref().unwrap_or("?"),
                    self.slug.as_deref().unwrap_or("?"),
                )
            }
            ConflictItemKind::Other => write!(f, "{}", self.path),
        }
    }
}
