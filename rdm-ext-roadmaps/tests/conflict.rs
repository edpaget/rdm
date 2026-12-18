//! `rdm_core::conflict::classify_path` over the roadmap, phase and task
//! kinds, read through the registry the extensions that declare them
//! assemble.

use std::sync::LazyLock;

use rdm_core::conflict::*;
use rdm_core::kind::KindRegistry;
use rdm_host::ExtensionHost;

/// The registry of the kinds the tasks, roadmaps, plans and reviews
/// extensions declare, over the host builder's base: the registry `rdm`
/// reads them through.
fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| {
        ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .build()
            .into_kinds()
    });
    &KINDS
}

use rdm_ext_roadmaps::kind;

#[test]
fn classify_roadmap_path() {
    let item = classify_path(kinds(), kind::roadmap_path("myproj", "auth").as_str());
    assert_eq!(item.kind, ConflictItemKind::Roadmap);
    assert_eq!(item.project.as_deref(), Some("myproj"));
    assert_eq!(item.roadmap.as_deref(), Some("auth"));
    assert_eq!(item.slug.as_deref(), Some("auth"));
}

#[test]
fn classify_phase_path() {
    let item = classify_path(
        kinds(),
        kind::phase_path("myproj", "auth", "01-design").as_str(),
    );
    assert_eq!(item.kind, ConflictItemKind::Phase);
    assert_eq!(item.project.as_deref(), Some("myproj"));
    assert_eq!(item.roadmap.as_deref(), Some("auth"));
    assert_eq!(item.slug.as_deref(), Some("01-design"));
}

#[test]
fn classify_task_path() {
    let item = classify_path(
        kinds(),
        rdm_ext_tasks::kind::task_path("myproj", "fix-login").as_str(),
    );
    assert_eq!(item.kind, ConflictItemKind::Task);
    assert_eq!(item.project.as_deref(), Some("myproj"));
    assert_eq!(item.roadmap, None);
    assert_eq!(item.slug.as_deref(), Some("fix-login"));
}

#[test]
fn classify_other_path() {
    let item = classify_path(kinds(), "rdm.toml");
    assert_eq!(item.kind, ConflictItemKind::Other);
    assert_eq!(item.project, None);
    assert_eq!(item.roadmap, None);
    assert_eq!(item.slug, None);
}

#[test]
fn roadmap_md_is_roadmap_not_phase() {
    // `kind::phase_path(p, r, "roadmap")` reconstructs the same `roadmap.md`
    // path as `kind::roadmap_path`, so the roadmap arm must win. This pins
    // the roadmap-before-phase ordering invariant.
    let item = classify_path(kinds(), kind::phase_path("p", "r", "roadmap").as_str());
    assert_eq!(item.kind, ConflictItemKind::Roadmap);
    assert_eq!(item.roadmap.as_deref(), Some("r"));
}

#[test]
fn classify_archived_roadmap_path() {
    // Archived roadmaps live under an `archive/` segment that no classify arm
    // reconstructs, so they fall through to `Other`.
    let item = classify_path(kinds(), kind::archived_roadmap_path("p", "old").as_str());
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
    let item = classify_path(kinds(), "projects/myproj/INDEX.md");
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
        assert_eq!(
            classify_path(kinds(), path).kind,
            ConflictItemKind::Other,
            "{path}"
        );
    }
}

#[test]
fn display_roadmap() {
    let item = classify_path(kinds(), kind::roadmap_path("p", "r").as_str());
    assert_eq!(format!("{item}"), "Roadmap (project: p, roadmap: r)");
}

#[test]
fn display_phase() {
    let item = classify_path(kinds(), kind::phase_path("p", "r", "01-foo").as_str());
    assert_eq!(
        format!("{item}"),
        "Phase (project: p, roadmap: r, phase: 01-foo)"
    );
}

#[test]
fn display_task() {
    let item = classify_path(
        kinds(),
        rdm_ext_tasks::kind::task_path("p", "fix-bug").as_str(),
    );
    assert_eq!(format!("{item}"), "Task (project: p, task: fix-bug)");
}

#[test]
fn display_other() {
    let item = classify_path(kinds(), "README.md");
    assert_eq!(format!("{item}"), "README.md");
}
