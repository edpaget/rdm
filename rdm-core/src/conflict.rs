//! Conflict classification for merge conflict paths.
//!
//! Maps file paths to rdm item types so conflict output can show
//! rdm-aware context (e.g., "Roadmap: my-roadmap" instead of a raw path).
//!
//! The git backend reports conflicts as raw repository-relative paths
//! (`MergeConflictResult::conflicted_files` from `GitRepo::git_pull`, and
//! `GitRepo::git_list_unmerged`); callers apply [`classify_path`] to them.

use crate::builtin_kinds::{ACTIVE, PHASE, ROADMAP, TASK, builtin};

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
/// The kind comes from the [kind registry](crate::builtin_kinds::builtin):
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
///
/// let item = classify_path("projects/myproj/roadmaps/auth/roadmap.md");
/// assert_eq!(item.kind, ConflictItemKind::Roadmap);
/// assert_eq!(item.project.as_deref(), Some("myproj"));
/// assert_eq!(item.roadmap.as_deref(), Some("auth"));
/// ```
pub fn classify_path(path: &str) -> ConflictItem {
    let other = ConflictItem {
        path: path.to_string(),
        kind: ConflictItemKind::Other,
        project: None,
        roadmap: None,
        slug: None,
    };
    let Some(at) = builtin().classify(path) else {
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
    let round_trips = builtin()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths;

    #[test]
    fn classify_roadmap_path() {
        let item = classify_path(paths::roadmap_path("myproj", "auth").as_str());
        assert_eq!(item.kind, ConflictItemKind::Roadmap);
        assert_eq!(item.project.as_deref(), Some("myproj"));
        assert_eq!(item.roadmap.as_deref(), Some("auth"));
        assert_eq!(item.slug.as_deref(), Some("auth"));
    }

    #[test]
    fn classify_phase_path() {
        let item = classify_path(paths::phase_path("myproj", "auth", "01-design").as_str());
        assert_eq!(item.kind, ConflictItemKind::Phase);
        assert_eq!(item.project.as_deref(), Some("myproj"));
        assert_eq!(item.roadmap.as_deref(), Some("auth"));
        assert_eq!(item.slug.as_deref(), Some("01-design"));
    }

    #[test]
    fn classify_task_path() {
        let item = classify_path(paths::task_path("myproj", "fix-login").as_str());
        assert_eq!(item.kind, ConflictItemKind::Task);
        assert_eq!(item.project.as_deref(), Some("myproj"));
        assert_eq!(item.roadmap, None);
        assert_eq!(item.slug.as_deref(), Some("fix-login"));
    }

    #[test]
    fn classify_other_path() {
        let item = classify_path("rdm.toml");
        assert_eq!(item.kind, ConflictItemKind::Other);
        assert_eq!(item.project, None);
        assert_eq!(item.roadmap, None);
        assert_eq!(item.slug, None);
    }

    #[test]
    fn roadmap_md_is_roadmap_not_phase() {
        // `paths::phase_path(p, r, "roadmap")` reconstructs the same `roadmap.md`
        // path as `paths::roadmap_path`, so the roadmap arm must win. This pins
        // the roadmap-before-phase ordering invariant.
        let item = classify_path(paths::phase_path("p", "r", "roadmap").as_str());
        assert_eq!(item.kind, ConflictItemKind::Roadmap);
        assert_eq!(item.roadmap.as_deref(), Some("r"));
    }

    #[test]
    fn classify_archived_roadmap_path() {
        // Archived roadmaps live under an `archive/` segment that no classify arm
        // reconstructs, so they fall through to `Other`.
        let item = classify_path(paths::archived_roadmap_path("p", "old").as_str());
        assert_eq!(item.kind, ConflictItemKind::Other);
        assert_eq!(item.project, None);
    }

    #[test]
    fn classify_index_file_is_an_ordinary_unrecognized_path() {
        // `Other` is correct here for a structural reason, not because rdm
        // treats an index specially: `projects/<p>/INDEX.md` round-trips
        // through none of the roadmap/phase/task builders, so it is not a
        // plan item. Now that rdm has no generated-path class, an `INDEX.md`
        // someone committed is an ordinary user file that can genuinely
        // conflict — and `rdm conflicts` showing it as a plain path is
        // exactly right for one.
        let item = classify_path("projects/myproj/INDEX.md");
        assert_eq!(item.kind, ConflictItemKind::Other);
        assert_eq!(item.project, None);
    }

    #[test]
    fn a_path_no_layout_renders_back_is_other_and_never_panics() {
        for path in [
            "projects/../roadmaps/r/roadmap.md",
            "projects/p/roadmaps/../phase-1-a.md",
            "projects/p/tasks/a\\b.md",
            "projects//tasks/x.md",
            "projects/p/roadmaps/./x.md",
            "",
        ] {
            assert_eq!(classify_path(path).kind, ConflictItemKind::Other, "{path}");
        }
    }

    #[test]
    fn display_roadmap() {
        let item = classify_path(paths::roadmap_path("p", "r").as_str());
        assert_eq!(format!("{item}"), "Roadmap (project: p, roadmap: r)");
    }

    #[test]
    fn display_phase() {
        let item = classify_path(paths::phase_path("p", "r", "01-foo").as_str());
        assert_eq!(
            format!("{item}"),
            "Phase (project: p, roadmap: r, phase: 01-foo)"
        );
    }

    #[test]
    fn display_task() {
        let item = classify_path(paths::task_path("p", "fix-bug").as_str());
        assert_eq!(format!("{item}"), "Task (project: p, task: fix-bug)");
    }

    #[test]
    fn display_other() {
        let item = classify_path("README.md");
        assert_eq!(format!("{item}"), "README.md");
    }
}
