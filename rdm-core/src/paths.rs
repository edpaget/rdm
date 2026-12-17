//! Path builders for plan repo layout.
//!
//! These are pure functions that produce [`RelPath`] values for the
//! well-known locations inside a plan repo.  They have no dependency on
//! the store and can be used with any [`Store`] implementation.
//!
//! A document's path comes from its kind's layout in the
//! [kind registry](crate::kind); the builders here are thin wrappers over
//! [`builtin`](crate::builtin_kinds::builtin). Only the scope paths — `rdm.toml` and a project's directory
//! and `project.md` — are spelled here, because a project is the scope
//! documents live in, not a kind.

use crate::builtin_kinds::{ACTIVE, ARCHIVE, PHASE, PLAN, REVIEW, ROADMAP, TASK, builtin};
use crate::store::RelPath;

/// The path of the document of `kind` in `layout` that `bindings` names.
///
/// # Panics
///
/// Panics if the bindings do not make a valid [`RelPath`]: a `.` or `..`
/// component, a `\\`, or a leading `/`.
fn document_path(kind: &str, layout: &str, bindings: &[(&str, &str)]) -> RelPath {
    builtin().path(kind, layout, bindings).expect("valid path")
}

/// Returns the path to `rdm.toml`.
pub fn config_path() -> RelPath {
    RelPath::new("rdm.toml").expect("valid path")
}

/// Returns the path to a project's directory.
pub fn project_path(project: &str) -> RelPath {
    RelPath::new(&format!("projects/{project}")).expect("valid path")
}

/// Names the plan item a store path holds, in the `<kind>/<id>` vocabulary the
/// CLI already uses everywhere else.
///
/// The inverse of the builders below, for the one situation that needs it: an
/// error message about a path. Users address items as `task/fix-bug`, not as
/// `projects/rdm/tasks/fix-bug.md`, and an error naming only the raw path
/// makes them translate it themselves.
///
/// The spellings are deliberately identical to
/// [`ReviewTarget::label`](crate::model::ReviewTarget::label) so the two
/// surfaces cannot drift into two vocabularies. A path is described by the
/// kind and layout the [kind registry](crate::builtin_kinds::builtin)
/// assigns it, as `<kind>/<id>`: `projects/<p>/tasks/<slug>.md` is
/// `task/<slug>` and `projects/<p>/roadmaps/<r>/<stem>.md` is
/// `phase/<r>/<stem>`.
///
/// Archived roadmaps and phases (`projects/<p>/archive/roadmaps/…`) map to
/// the same roadmap/phase spellings — an archived roadmap is still that
/// roadmap. No other kind has an archive layout, so a file under
/// `projects/<p>/archive/tasks/` (or `plans/`, `reviews/`) is not one rdm
/// wrote and is described by its path. Anything matching no layout returns
/// the path unchanged, which is the honest answer for `rdm.toml` or a file
/// rdm does not own. The registry is core's own: a document of a kind an
/// extension declares is described by its path here, and by
/// [`KindRegistry::label_path`](crate::kind::KindRegistry::label_path) of
/// the registry holding that kind.
///
/// # Panics
///
/// Never. This function is **total** over arbitrary `&str` input, and that
/// totality is load-bearing: it is applied to paths that arrive from a
/// filesystem walk or a journal line — where a segment can be empty, `.`,
/// `..`, or contain a literal `\` (an ordinary filename character on Unix
/// that [`RelPath`] rejects) — while building the `ChangesetPathOverwritten`,
/// `ChangesetDeletePathRecreated` and `StaleWrite` error messages, so a panic
/// here would take out the very commands reporting the problem. It is total
/// by construction rather than by assertion: it only matches the input
/// against the registry's layouts with
/// [`KindRegistry::classify`](crate::kind::KindRegistry::classify), which
/// splits and compares and never builds a [`RelPath`], so an unrecognized
/// shape falls back to the raw path instead of panicking.
///
/// # Examples
///
/// ```
/// use rdm_core::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_core::paths::describe_path;
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     hooks: KindHooks::NONE,
///     parts: None,
/// }).unwrap();
/// assert_eq!(describe_path(&kinds, "projects/rdm/widgets/bolt.md"), "widget/bolt");
/// assert_eq!(describe_path(&kinds, "rdm.toml"), "rdm.toml");
/// ```
#[must_use]
pub fn describe_path(kinds: &crate::kind::KindRegistry, path: &str) -> String {
    kinds.label_path(path)
}

/// Returns the path to a project's `project.md` file.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     rdm_core::paths::project_md_path("fbm").as_str(),
///     "projects/fbm/project.md"
/// );
/// ```
///
/// # Panics
///
/// Panics if `project` contains a `.` or `..` path component or a `\\`, or
/// starts with `/`.
pub fn project_md_path(project: &str) -> RelPath {
    RelPath::new(&format!("projects/{project}/project.md")).expect("valid path")
}

/// Returns the path to a specific roadmap directory.
pub fn roadmap_dir(project: &str, roadmap: &str) -> RelPath {
    roadmap_path(project, roadmap)
        .parent()
        .expect("a roadmap file has a directory")
}

/// Returns the path to a roadmap's `roadmap.md` file.
pub fn roadmap_path(project: &str, roadmap: &str) -> RelPath {
    document_path(
        ROADMAP,
        ACTIVE,
        &[("project", project), ("roadmap", roadmap)],
    )
}

/// Returns the path to a phase file within a roadmap directory.
pub fn phase_path(project: &str, roadmap: &str, phase_stem: &str) -> RelPath {
    document_path(
        PHASE,
        ACTIVE,
        &[
            ("project", project),
            ("roadmap", roadmap),
            ("stem", phase_stem),
        ],
    )
}

/// Returns the path to a task file.
pub fn task_path(project: &str, task_slug: &str) -> RelPath {
    document_path(TASK, ACTIVE, &[("project", project), ("task", task_slug)])
}

/// Returns the path to an implementation-plan file.
pub fn plan_path(project: &str, plan_slug: &str) -> RelPath {
    document_path(PLAN, ACTIVE, &[("project", project), ("plan", plan_slug)])
}

/// Returns the path to a review file.
pub fn review_path(project: &str, review_id: &str) -> RelPath {
    document_path(
        REVIEW,
        ACTIVE,
        &[("project", project), ("review", review_id)],
    )
}

/// Returns whether `name` is a single, non-escaping path component — not
/// empty, not `.`/`..`, and free of `/` and `\\`.
///
/// A caller-supplied name (a run id, a phase stem) that fails this check can
/// never name a stored file, so callers map it to their not-found error
/// before handing it to a path builder that would otherwise panic.
///
/// # Examples
///
/// ```
/// use rdm_core::paths::is_single_component;
///
/// assert!(is_single_component("2026-09-24-1530-a1b2"));
/// assert!(!is_single_component("../escape"));
/// assert!(!is_single_component(""));
/// ```
#[must_use]
pub fn is_single_component(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

/// Returns the path to a specific archived roadmap directory.
pub fn archived_roadmap_dir(project: &str, roadmap: &str) -> RelPath {
    archived_roadmap_path(project, roadmap)
        .parent()
        .expect("a roadmap file has a directory")
}

/// Returns the path to an archived roadmap's `roadmap.md` file.
pub fn archived_roadmap_path(project: &str, roadmap: &str) -> RelPath {
    document_path(
        ROADMAP,
        ARCHIVE,
        &[("project", project), ("roadmap", roadmap)],
    )
}

/// Returns the path to a phase file within an archived roadmap directory.
pub fn archived_phase_path(project: &str, roadmap: &str, phase_stem: &str) -> RelPath {
    document_path(
        PHASE,
        ARCHIVE,
        &[
            ("project", project),
            ("roadmap", roadmap),
            ("stem", phase_stem),
        ],
    )
}

/// Normalizes a user-supplied source path into a repo-relative, *linkable*
/// path: the source-path grammar `rdm:src/` links, backlinks and change
/// reviews share.
///
/// Strips a leading `./`, and rejects an absolute path, a `..` segment, or
/// a backslash separator — the stored path has to be repo-relative for the
/// emitted `rdm:src/` permalink to parse.
///
/// It additionally rejects the two characters the
/// `rdm:src/<path>@<rev>#L<n>` grammar reserves for itself, `@` and `#`.
/// [`crate::link::parse`] ends the
/// path at the *first* of either character, while a change review's
/// permalink (`rdm_ext_reviews::change::permalink_for`)
/// interpolates the stored path verbatim, so a path carrying one of them
/// renders a permalink that parses back as a shorter path plus a nonsense
/// revision. Refusal at intake is the only defensible fix: nothing in the
/// grammar escapes them. Other punctuation the grammar does **not** reserve
/// (`?`, `%`, spaces, multi-byte characters) is deliberately still
/// accepted, so the rule stays minimal and explicable.
///
/// # Round-trip invariant
///
/// Every path this function returns re-parses identically through
/// [`Link::Code`](crate::link::Link::Code) → `to_string()` → [`crate::link::parse`]. The guarantee is
/// forward-looking: an anchor *already stored* with a reserved character
/// (written before this check existed, or hand-edited into a review file)
/// is not retracted — the permalink still renders it rather than
/// panicking or silently truncating at render time.
///
/// # Errors
///
/// Returns [`Error::ChangePathNotInRevision`](crate::error::Error::ChangePathNotInRevision) with `rev` set to the literal
/// `"the source repository root"` when the path is not repo-relative; the
/// caller has no better error to map it onto and the message names exactly
/// what to fix.
///
/// Returns [`Error::ChangePathNotLinkable`](crate::error::Error::ChangePathNotLinkable), naming the offending
/// character, when the normalized path contains `@` or `#`.
pub fn normalize_source_path(path: &str) -> crate::error::Result<String> {
    let trimmed = path.trim();
    let stripped = trimmed.strip_prefix("./").unwrap_or(trimmed);
    let bad = stripped.is_empty()
        || stripped.starts_with('/')
        || stripped.contains('\\')
        || stripped.split('/').any(|seg| seg == "..");
    if bad {
        return Err(crate::error::Error::ChangePathNotInRevision {
            path: path.to_string(),
            rev: "the source repository root".to_string(),
        });
    }
    // Checked against the NORMALIZED value, so `./a@b` is reported with the
    // same offending character as `a@b`.
    if let Some(delimiter) = stripped.chars().find(|c| matches!(c, '@' | '#')) {
        return Err(crate::error::Error::ChangePathNotLinkable {
            path: stripped.to_string(),
            delimiter,
        });
    }
    Ok(stripped.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_ref::ItemRef;

    #[test]
    fn config_path_is_correct() {
        assert_eq!(config_path().as_str(), "rdm.toml");
    }

    #[test]
    fn project_path_is_correct() {
        assert_eq!(project_path("fbm").as_str(), "projects/fbm");
    }

    #[test]
    fn describe_path_uses_the_cli_item_vocabulary() {
        use crate::model::ReviewTarget;

        assert_eq!(
            describe_path(builtin(), task_path("rdm", "fix-bug").as_str()),
            "task/fix-bug"
        );
        assert_eq!(
            describe_path(builtin(), roadmap_path("rdm", "auth").as_str()),
            "roadmap/auth"
        );
        assert_eq!(
            describe_path(
                builtin(),
                phase_path("rdm", "auth", "phase-1-design").as_str()
            ),
            "phase/auth/phase-1-design"
        );
        assert_eq!(
            describe_path(builtin(), review_path("rdm", "rv-abc123").as_str()),
            "review/rv-abc123"
        );
        assert_eq!(
            describe_path(builtin(), plan_path("rdm", "impl-auth-v2").as_str()),
            "plan/impl-auth-v2"
        );

        // The spellings must match `ReviewTarget::label` exactly, or the CLI
        // ends up with two vocabularies for the same items.
        assert_eq!(
            describe_path(builtin(), task_path("rdm", "fix-bug").as_str()),
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-bug".to_string()
            })
            .label()
        );
        assert_eq!(
            describe_path(builtin(), roadmap_path("rdm", "auth").as_str()),
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "auth".to_string()
            })
            .label()
        );
        assert_eq!(
            describe_path(
                builtin(),
                phase_path("rdm", "auth", "phase-1-design").as_str()
            ),
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string()
            })
            .label()
        );
        assert_eq!(
            describe_path(builtin(), plan_path("rdm", "impl-auth-v2").as_str()),
            ReviewTarget::Item(ItemRef::Plan {
                slug: "impl-auth-v2".to_string()
            })
            .label()
        );
    }

    #[test]
    fn describe_path_maps_archived_items_to_their_own_names() {
        assert_eq!(
            describe_path(builtin(), archived_roadmap_path("rdm", "auth").as_str()),
            "roadmap/auth"
        );
        assert_eq!(
            describe_path(
                builtin(),
                archived_phase_path("rdm", "auth", "phase-2-ship").as_str()
            ),
            "phase/auth/phase-2-ship"
        );
    }

    #[test]
    fn describe_path_is_total_and_falls_back_to_the_raw_path() {
        // Files rdm does not own, and shapes it does not recognize, answer
        // with the path itself rather than panicking or inventing an item.
        for path in [
            "",
            "rdm.toml",
            ".gitattributes",
            "INDEX.md",
            "projects",
            "projects/rdm",
            "projects/rdm/INDEX.md",
            "projects/rdm/tasks/no-extension",
            "projects/rdm/tasks/nested/deep.md",
            "projects/rdm/roadmaps/auth/nested/deep.md",
            "projects/../rdm/tasks/x.md",
        ] {
            assert_eq!(
                describe_path(builtin(), path),
                path,
                "unrecognized shape: {path:?}"
            );
        }
    }

    #[test]
    fn describe_path_describes_files_no_layout_holds_by_their_path() {
        // Only roadmaps and phases have an archive layout, so a file under
        // another kind's archive directory is not one rdm wrote.
        for path in [
            "projects/rdm/archive/tasks/fix-bug.md",
            "projects/rdm/archive/plans/impl.md",
            "projects/rdm/archive/reviews/rv.md",
        ] {
            assert_eq!(describe_path(builtin(), path), path);
        }
        // A layout's `.md` suffix is stripped once.
        assert_eq!(
            describe_path(builtin(), "projects/rdm/tasks/x.md.md"),
            "task/x.md"
        );
    }

    #[test]
    fn project_md_path_is_correct() {
        assert_eq!(project_md_path("fbm").as_str(), "projects/fbm/project.md");
    }

    #[test]
    fn roadmap_dir_is_correct() {
        assert_eq!(
            roadmap_dir("fbm", "two-way-players").as_str(),
            "projects/fbm/roadmaps/two-way-players"
        );
    }

    #[test]
    fn roadmap_path_is_correct() {
        assert_eq!(
            roadmap_path("fbm", "two-way-players").as_str(),
            "projects/fbm/roadmaps/two-way-players/roadmap.md"
        );
    }

    #[test]
    fn phase_path_is_correct() {
        assert_eq!(
            phase_path("fbm", "two-way-players", "phase-1-core-valuation").as_str(),
            "projects/fbm/roadmaps/two-way-players/phase-1-core-valuation.md"
        );
    }

    #[test]
    fn task_path_is_correct() {
        assert_eq!(
            task_path("fbm", "fix-barrel-nulls").as_str(),
            "projects/fbm/tasks/fix-barrel-nulls.md"
        );
    }

    #[test]
    fn review_path_is_correct() {
        assert_eq!(
            review_path("fbm", "2026-07-01-1430-a1b2").as_str(),
            "projects/fbm/reviews/2026-07-01-1430-a1b2.md"
        );
    }

    #[test]
    fn archived_roadmap_dir_is_correct() {
        assert_eq!(
            archived_roadmap_dir("fbm", "alpha").as_str(),
            "projects/fbm/archive/roadmaps/alpha"
        );
    }

    #[test]
    fn archived_roadmap_path_is_correct() {
        assert_eq!(
            archived_roadmap_path("fbm", "alpha").as_str(),
            "projects/fbm/archive/roadmaps/alpha/roadmap.md"
        );
    }

    #[test]
    fn archived_phase_path_is_correct() {
        assert_eq!(
            archived_phase_path("fbm", "alpha", "phase-1-one").as_str(),
            "projects/fbm/archive/roadmaps/alpha/phase-1-one.md"
        );
    }

    // --- source path normalization ---

    #[test]
    fn normalize_source_path_strips_a_dot_slash_prefix() {
        assert_eq!(normalize_source_path("./src/lib.rs").unwrap(), "src/lib.rs");
        assert_eq!(normalize_source_path(" src/lib.rs ").unwrap(), "src/lib.rs");
    }

    #[test]
    fn normalize_source_path_rejects_non_relative_paths() {
        for bad in [
            "/abs/path.rs",
            "../escape.rs",
            "a/../../b.rs",
            "a\\b.rs",
            "",
        ] {
            assert!(
                normalize_source_path(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    /// AC1: the `rdm:src/<path>@<rev>#L<n>` grammar reserves `@` and `#`,
    /// and nothing escapes them, so a path carrying either is refused at
    /// intake rather than being stored as an anchor whose permalink parses
    /// back to a different file.
    #[test]
    fn normalize_source_path_rejects_permalink_delimiters() {
        for (bad, want) in [
            ("src/a@b.rs", '@'),
            ("src/a#L3.rs", '#'),
            ("a@", '@'),
            ("#x", '#'),
            // Checked against the NORMALIZED value: the `./` prefix is
            // stripped first, so the reported path and character are the
            // ones a reader can act on.
            ("./web/app/@modal/page.tsx", '@'),
        ] {
            let err = normalize_source_path(bad).unwrap_err();
            let crate::error::Error::ChangePathNotLinkable { delimiter, .. } = err else {
                panic!("expected ChangePathNotLinkable for {bad:?}, got {err:?}");
            };
            assert_eq!(delimiter, want, "wrong delimiter reported for {bad:?}");
            let msg = normalize_source_path(bad).unwrap_err().to_string();
            assert!(msg.contains(want), "message must name the character: {msg}");
            assert!(
                msg.contains("rdm:src/<path>@<rev>#L<n>"),
                "message must name the grammar: {msg}"
            );
        }
        let msg = normalize_source_path("./web/app/@modal/page.tsx")
            .unwrap_err()
            .to_string();
        assert!(
            msg.contains("'web/app/@modal/page.tsx'"),
            "the normalized path, not the raw input, is what the message names: {msg}"
        );
    }

    /// AC1: characters the grammar does NOT reserve stay accepted — the
    /// rule is minimal, not a general punctuation ban.
    #[test]
    fn normalize_source_path_accepts_unreserved_punctuation() {
        for good in [
            "src/a?b.rs",
            "src/a%20b.rs",
            "dir with space/x.rs",
            "src/café.rs",
        ] {
            assert!(
                normalize_source_path(good).is_ok(),
                "expected {good:?} to be accepted"
            );
        }
    }
}
