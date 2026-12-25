use rdm_core::config::Config;
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::*;
use rdm_ext_roadmaps::Error;
use rdm_ext_roadmaps::model::*;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_kernel::store::{MemoryStore, Store, VersionedStore};

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

/// A path an old `rdm index` (now removed) used to write, spelled here rather
/// than built by a `paths::` helper since rdm has no generated-path builders.
/// Used only to assert that nothing writes it any more.
fn index_md() -> rdm_kernel::store::RelPath {
    rdm_kernel::store::RelPath::new("INDEX.md").unwrap()
}

/// A project's index path, spelled here for the same reason as [`index_md`].
fn project_index_md(project: &str) -> rdm_kernel::store::RelPath {
    rdm_kernel::store::RelPath::new(&format!("projects/{project}/INDEX.md")).unwrap()
}

// -- Roadmap tests --

#[test]
fn create_roadmap_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.project, "fbm");
    assert_eq!(doc.frontmatter.roadmap, "two-way");
    assert_eq!(doc.frontmatter.title, "Two-Way Players");
    assert!(doc.frontmatter.phases.is_empty());

    // Should be loadable
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

#[test]
fn create_roadmap_with_body() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let body = "# Description\n\nA roadmap for two-way players.\n";
    let doc = rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            body: Some(body),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.body, body);

    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.body, body);
}

#[test]
fn create_roadmap_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "nope",
            slug: "slug",
            title: "Title",
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::ProjectNotFound(_)))
    ));
}

#[test]
fn create_roadmap_duplicate() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Dup",
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::DuplicateSlug(_)))
    ));
}

#[test]
fn update_roadmap_body_replaces_existing() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Original.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Set("Replaced.\n".to_string()),
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Replaced.\n");

    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.body, "Replaced.\n");
}

#[test]
fn update_roadmap_none_body_preserves_existing() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Keep this.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Keep this.\n");
}

#[test]
fn update_roadmap_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let result = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "nope",
        rdm_core::ops::BodyUpdate::Set("body".to_string()),
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn list_roadmaps_sorted() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "zzz-road",
            title: "Z",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "aaa-road",
            title: "A",
            ..Default::default()
        },
    )
    .unwrap();
    let roadmaps =
        rdm_ext_roadmaps::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    assert_eq!(roadmaps.len(), 2);
    assert_eq!(roadmaps[0].frontmatter.roadmap, "aaa-road");
    assert_eq!(roadmaps[1].frontmatter.roadmap, "zzz-road");
}

#[test]
fn list_roadmaps_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let roadmaps =
        rdm_ext_roadmaps::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    assert!(roadmaps.is_empty());
}

#[test]
fn list_roadmaps_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_ext_roadmaps::ops::roadmap::list_roadmaps(&store, "nope", None, None);
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::ProjectNotFound(_)))
    ));
}

#[test]
fn create_roadmap_with_priority() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "urgent",
            title: "Urgent Fix",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.priority,
        Some(rdm_core::model::Priority::High)
    );
}

#[test]
fn update_roadmap_priority() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "alpha",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Set(rdm_core::model::Priority::Critical),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.priority,
        Some(rdm_core::model::Priority::Critical)
    );
}

#[test]
fn create_roadmap_with_tags() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "tagged",
            title: "Tagged",
            body: None,
            priority: None,
            tags: Some(vec!["api".to_string(), "cli".to_string()]),
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.tags,
        Some(vec!["api".to_string(), "cli".to_string()])
    );
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "tagged").unwrap();
    assert_eq!(
        loaded.frontmatter.tags,
        Some(vec!["api".to_string(), "cli".to_string()])
    );
}

#[test]
fn update_roadmap_replace_tags() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: None,
            tags: Some(vec!["old".to_string()]),
        },
    )
    .unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "alpha",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Set(vec!["new".to_string(), "fresh".to_string()]),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.tags,
        Some(vec!["new".to_string(), "fresh".to_string()])
    );
}

#[test]
fn update_roadmap_clear_tags() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: None,
            tags: Some(vec!["keep-me".to_string()]),
        },
    )
    .unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "alpha",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Set(vec![]),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.tags, None);
}

#[test]
fn update_roadmap_clear_priority() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "alpha",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Clear,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.priority, None);
}

#[test]
fn list_roadmaps_sort_by_priority() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "low-pri",
            title: "Low",
            body: None,
            priority: Some(rdm_core::model::Priority::Low),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "high-pri",
            title: "High",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "no-pri",
            title: "None",
            ..Default::default()
        },
    )
    .unwrap();
    let roadmaps = rdm_ext_roadmaps::ops::roadmap::list_roadmaps(
        &store,
        "fbm",
        Some(rdm_ext_roadmaps::ops::roadmap::RoadmapSort::Priority),
        None,
    )
    .unwrap();
    assert_eq!(roadmaps.len(), 3);
    assert_eq!(roadmaps[0].frontmatter.roadmap, "high-pri");
    assert_eq!(roadmaps[1].frontmatter.roadmap, "low-pri");
    assert_eq!(roadmaps[2].frontmatter.roadmap, "no-pri");
}

#[test]
fn list_roadmaps_filter_by_priority() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            body: None,
            priority: Some(rdm_core::model::Priority::Low),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();
    let roadmaps = rdm_ext_roadmaps::ops::roadmap::list_roadmaps(
        &store,
        "fbm",
        None,
        Some(rdm_core::model::Priority::High),
    )
    .unwrap();
    assert_eq!(roadmaps.len(), 1);
    assert_eq!(roadmaps[0].frontmatter.roadmap, "alpha");
}

// -- Phase tests --

fn setup_with_roadmap() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            ..Default::default()
        },
    )
    .unwrap();
    store
}

#[test]
fn create_phase_auto_number() {
    let mut store = setup_with_roadmap();
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core Valuation",
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.phase, 1);
    assert_eq!(doc.frontmatter.status, PhaseStatus::NotStarted);

    let doc2 = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Keeper Service",
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc2.frontmatter.phase, 2);

    // Verify roadmap phases list was updated
    let roadmap = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(roadmap.frontmatter.phases, vec!["core", "service"]);
}

#[test]
fn create_phase_explicit_number() {
    let mut store = setup_with_roadmap();
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(5),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.phase, 5);

    // The stem is the bare slug; the number lives in frontmatter.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

/// Creates phase `slug` (numbered `number`, or the next) in `fbm/two-way`.
fn create_in_two_way(
    store: &mut MemoryStore,
    slug: &str,
    number: Option<u32>,
) -> Result<Document<Phase>, Error> {
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug,
            title: slug,
            number,
            ..Default::default()
        },
    )
}

#[test]
fn a_new_phase_is_stored_under_its_bare_slug_with_its_number_in_frontmatter() {
    for (number, expected) in [(None, 1), (Some(7), 7)] {
        let mut store = setup_with_roadmap();
        create_in_two_way(&mut store, "foo", number).unwrap();
        let path = rdm_ext_roadmaps::kind::phase_path("fbm", "two-way", "foo");
        let text = store.read(&path).unwrap();
        assert!(
            text.starts_with(&format!("---\nphase: {expected}\n")),
            "{text}"
        );
        let roadmap = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
        assert_eq!(roadmap.frontmatter.phases, ["foo"]);
    }
}

#[test]
fn a_new_phase_slug_that_is_reserved_legacy_shaped_shadowing_or_taken_is_refused() {
    use rdm_extkit::test_support::seed::{SeedPhase, seed_phase};
    let mut store = setup_with_roadmap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "foo",
            title: "Foo",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    create_in_two_way(&mut store, "bar", None).unwrap();
    let dir = rdm_kernel::store::RelPath::new("projects/fbm").unwrap();
    let before = files_beneath(&store, &dir);

    let reserved = create_in_two_way(&mut store, "roadmap", None);
    assert!(
        matches!(
            reserved,
            Err(Error::ReservedPhaseSlug { ref slug, ref document })
                if slug == "roadmap" && document == "roadmap/two-way"
        ),
        "{reserved:?}"
    );
    assert_eq!(
        reserved.unwrap_err().to_string(),
        "'roadmap' cannot be a phase slug: the phase's file would be the one roadmap/two-way is \
         stored in, so choose another slug"
    );
    let legacy = create_in_two_way(&mut store, "phase-2-baz", None);
    assert!(
        matches!(legacy, Err(Error::LegacyShapedPhaseSlug(ref s)) if s == "phase-2-baz"),
        "{legacy:?}"
    );
    let shadow = create_in_two_way(&mut store, "foo", None);
    assert!(
        matches!(
            shadow,
            Err(Error::PhaseSlugShadowsLegacyStem { ref slug, ref stem })
                if slug == "foo" && stem == "phase-1-foo"
        ),
        "{shadow:?}"
    );
    let duplicate = create_in_two_way(&mut store, "bar", None);
    assert!(
        matches!(duplicate, Err(Error::Core(CoreError::DuplicateSlug(ref s))) if s == "bar"),
        "{duplicate:?}"
    );
    assert_eq!(files_beneath(&store, &dir), before);
}

#[test]
fn a_new_phase_slug_that_is_not_one_path_segment_is_refused() {
    // Each would name a file other than `<slug>.md` directly in the
    // roadmap's directory: nested beneath it, out of it, or not a path.
    let mut store = setup_with_roadmap();
    let dir = rdm_kernel::store::RelPath::new("projects/fbm").unwrap();
    let before = files_beneath(&store, &dir);
    for slug in ["a/b", "/a", "a/", "../a", "a\\b"] {
        let refused = create_in_two_way(&mut store, slug, None);
        assert!(
            matches!(refused, Err(Error::NestedPhaseSlug(ref s)) if s == slug),
            "{slug}: {refused:?}"
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "'{slug}' cannot be a phase slug: a phase's slug is the name of its file in the \
                 roadmap's directory, so it must be a single path segment, with no `/` or `\\`"
            )
        );
    }
    assert_eq!(files_beneath(&store, &dir), before);
}

#[test]
fn a_number_is_never_a_new_phase_slug() {
    // `7` names no phase and `1` names an existing one: stored bare, either
    // file would be unreachable by its own stem, which reads as a number.
    let mut store = setup_with_roadmap();
    create_in_two_way(&mut store, "first", Some(1)).unwrap();
    let dir = rdm_kernel::store::RelPath::new("projects/fbm").unwrap();
    let before = files_beneath(&store, &dir);
    for slug in ["7", "1"] {
        let refused = create_in_two_way(&mut store, slug, None);
        assert!(
            matches!(refused, Err(Error::NumericPhaseSlug(ref s)) if s == slug),
            "{slug}: {refused:?}"
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "'{slug}' cannot be a phase slug: a number names the phase whose `phase:` \
                 field holds it, so choose a slug with a non-digit"
            )
        );
    }
    assert_eq!(files_beneath(&store, &dir), before);
}

#[test]
fn an_archived_mixed_roadmap_resolves_both_stem_shapes_and_survives_unarchive() {
    use rdm_extkit::test_support::seed::{SeedPhase, seed_phase};
    let mut store = setup_with_roadmap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "a",
            title: "A",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    create_in_two_way(&mut store, "b", None).unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "two-way", true)
        .unwrap();
    for stem in ["phase-1-a", "b"] {
        assert!(store.exists(&rdm_ext_roadmaps::kind::archived_phase_path(
            "fbm", "two-way", stem
        )));
        assert!(!store.exists(&rdm_ext_roadmaps::kind::phase_path("fbm", "two-way", stem)));
    }
    let archived = |id: &str| {
        rdm_ext_roadmaps::io::resolve_archived_phase_stem(&store, "fbm", "two-way", id).unwrap()
    };
    assert_eq!(archived("phase-4-b"), "b");
    assert_eq!(archived("b"), "b");
    assert_eq!(archived("2"), "b");
    assert_eq!(archived("1"), "phase-1-a");
    let either = |id: &str| {
        rdm_ext_roadmaps::ops::phase::resolve_phase_stem_or_archived(&store, "fbm", "two-way", id)
            .unwrap()
    };
    assert_eq!(either("phase-4-b"), "b");
    assert_eq!(either("2"), "b");
    assert_eq!(either("phase-1-a"), "phase-1-a");

    rdm_ext_roadmaps::ops::roadmap::unarchive_roadmap(kinds(), &mut store, "fbm", "two-way")
        .unwrap();
    let active =
        |id: &str| rdm_ext_roadmaps::io::resolve_phase_stem(&store, "fbm", "two-way", id).unwrap();
    assert_eq!(active("phase-4-b"), "b");
    assert_eq!(active("1"), "phase-1-a");
    assert_eq!(
        rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "b")
            .unwrap()
            .frontmatter
            .phase,
        2
    );
}

#[test]
fn create_phase_with_body() {
    let mut store = setup_with_roadmap();
    let body = "## Acceptance Criteria\n\n- [ ] Criterion one\n- [ ] Criterion two\n";
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: Some(body),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.body, body);

    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.body, body);
}

#[test]
fn create_phase_with_tags() {
    let mut store = setup_with_roadmap();
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: None,
            tags: Some(vec!["infra".to_string(), "search".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.tags,
        Some(vec!["infra".to_string(), "search".to_string()])
    );
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(
        loaded.frontmatter.tags,
        Some(vec!["infra".to_string(), "search".to_string()])
    );
}

#[test]
fn update_phase_replace_tags() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: None,
            tags: Some(vec!["old".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();
    let doc = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Set(vec!["new".to_string(), "fresh".to_string()]),
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.tags,
        Some(vec!["new".to_string(), "fresh".to_string()])
    );
}

#[test]
fn update_phase_clear_tags() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: None,
            tags: Some(vec!["drop-me".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();
    let doc = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Set(vec![]),
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.tags, None);
}

#[test]
fn create_phase_roadmap_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let result = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "nope",
            slug: "s",
            title: "T",
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn list_phases_sorted() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let phases = rdm_ext_roadmaps::io::list_phases(&store, "fbm", "two-way").unwrap();
    assert_eq!(phases.len(), 2);
    assert_eq!(phases[0].1.frontmatter.phase, 1);
    assert_eq!(phases[1].1.frontmatter.phase, 2);
}

#[test]
fn update_phase_to_done_sets_completed() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::Done);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, None);
}

#[test]
fn update_phase_to_done_with_commit_stores_sha() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::Done);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, Some("abc123".to_string()));

    // Verify persistence
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.commit, Some("abc123".to_string()));
}

#[test]
fn update_phase_to_needs_review_stamps_review_sha() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::NeedsReview);
    assert_eq!(updated.frontmatter.review_sha, Some("deadbeef".to_string()));

    // Verify persistence
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("deadbeef".to_string()));
}

#[test]
fn update_phase_leaving_needs_review_clears_review_sha() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // Transition to a different status clears the stamp.
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_sha, None);
}

#[test]
fn update_phase_already_needs_review_restamps_on_reapply() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    // Initial finalize stamps sha1 / branch-a.
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("sha1".to_string()),
        Some("branch-a".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // Re-applying NeedsReview while already in that status OVERWRITES the
    // stamp — this is the refresh path rdm review restamp depends on.
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("sha2".to_string()),
        Some("branch-b".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_sha, Some("sha2".to_string()));
    assert_eq!(
        updated.frontmatter.review_branch,
        Some("branch-b".to_string())
    );
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("sha2".to_string()));
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("branch-b".to_string())
    );
}

#[test]
fn update_phase_status_none_preserves_review_sha() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // A metadata-only update (status None) leaves both stamps intact.
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Set(vec!["x".to_string()]),
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_sha, Some("deadbeef".to_string()));
    assert_eq!(
        updated.frontmatter.review_branch,
        Some("feature/x".to_string())
    );
}

#[test]
fn update_phase_to_needs_review_stamps_review_branch() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        updated.frontmatter.review_branch,
        Some("feature/x".to_string())
    );

    // Verify persistence
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("feature/x".to_string())
    );
}

#[test]
fn update_phase_leaving_needs_review_clears_review_branch() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // Transition to a different status clears the branch stamp in lockstep.
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_branch, None);
}

/// `--start-commit`'s core primitive: `started_head` is recorded whenever
/// `Some` is supplied, independent of `status` — here with no `status` at
/// all (the CLI's "`--start-commit` alone" form).
#[test]
fn update_phase_start_commit_records_started_head_independent_of_status() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("deadbeef".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        updated.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
    // The phase's status is untouched by a bare `--start-commit`.
    assert_eq!(updated.frontmatter.status, PhaseStatus::NotStarted);

    // Verify persistence.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
}

/// `--start-commit` may also be combined with a `--status` transition in the
/// same call — both apply.
#[test]
fn update_phase_start_commit_combines_with_status_transition() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("deadbeef".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::InProgress);
    assert_eq!(
        updated.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
}

/// A second `--start-commit` against an item that already has a recorded
/// value is refused with the write-once error, and the original value is
/// left completely unchanged.
#[test]
fn update_phase_start_commit_refuses_to_overwrite() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("deadbeef".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let err = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("cafef00d".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        rdm_ext_roadmaps::Error::StartHeadAlreadyRecorded { ref existing } if existing == "deadbeef"
    ));

    // The original value is untouched, both on disk and via a fresh load.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string()),
        "a refused overwrite must never move an already-recorded started_head"
    );
}

#[test]
fn update_phase_started_head_none_supplied_leaves_field_untouched() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    // No `--start-commit` given: the phase still transitions to in-progress
    // successfully with nothing recorded.
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::InProgress);
    assert_eq!(updated.frontmatter.started_head, None);
}

/// No status transition records `started_head` on its own: cycling a phase
/// through every transition that used to be coupled to the write (the first
/// `not-started -> in-progress` entry, a `reviewed -> in-progress` rework, a
/// `blocked -> in-progress` unpark, and a plain `in-progress -> in-progress`
/// re-stamp such as the dispatch skill's step 3) with no `--start-commit`
/// leaves the field `None` throughout.
#[test]
fn update_phase_status_transitions_alone_never_touch_started_head() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    for status in [
        PhaseStatus::InProgress, // first entry, from not-started
        PhaseStatus::InProgress, // plain re-stamp
        PhaseStatus::NeedsReview,
        PhaseStatus::Reviewed,
        PhaseStatus::InProgress, // reviewed -> in-progress rework
        PhaseStatus::Blocked,
        PhaseStatus::InProgress, // blocked -> in-progress unpark
    ] {
        let updated = rdm_ext_roadmaps::ops::phase::update_phase(
            &mut store,
            "fbm",
            "two-way",
            "core",
            Some(status),
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
        .unwrap();
        assert_eq!(
            updated.frontmatter.started_head, None,
            "transitioning to {status} with no --start-commit must never touch started_head"
        );
    }
}

#[test]
fn update_phase_from_done_clears_completed() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::InProgress);
    assert_eq!(updated.frontmatter.completed, None);
    assert_eq!(updated.frontmatter.commit, None);
}

#[test]
fn blocked_reason_is_recorded_then_preserved_across_resume_then_clearable() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Park the phase as blocked and record the escalation reason.
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Blocked),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let parked = rdm_ext_roadmaps::ops::phase::set_phase_blocked_reason(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::ReasonUpdate::Set("AC 2 is ambiguous: which crate owns this?".to_string()),
    )
    .unwrap();
    assert_eq!(parked.frontmatter.status, PhaseStatus::Blocked);
    assert_eq!(
        parked.frontmatter.blocked_reason.as_deref(),
        Some("AC 2 is ambiguous: which crate owns this?")
    );

    // Resuming the phase must NOT lose the recorded reason — a plain status
    // change leaves blocked_reason untouched.
    let resumed = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(resumed.frontmatter.status, PhaseStatus::InProgress);
    assert_eq!(
        resumed.frontmatter.blocked_reason.as_deref(),
        Some("AC 2 is ambiguous: which crate owns this?"),
        "resuming a phase must preserve the recorded blocked reason"
    );

    // The reason can be explicitly cleared.
    let cleared = rdm_ext_roadmaps::ops::phase::set_phase_blocked_reason(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::ReasonUpdate::Clear,
    )
    .unwrap();
    assert_eq!(cleared.frontmatter.blocked_reason, None);
}

#[test]
fn update_phase_body_replaces_existing() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: Some("Original body.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set("Replaced body.\n".to_string()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Replaced body.\n");

    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.body, "Replaced body.\n");
}

#[test]
fn update_phase_none_body_preserves_existing() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: Some("Keep this body.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Keep this body.\n");
}

#[test]
fn update_phase_not_found() {
    let mut store = setup_with_roadmap();
    let result = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-99-nope",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::PhaseNotFound(_))));
}

#[test]
fn set_phase_estimate_sets_and_persists_both() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Large),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Large));

    // Persisted to disk, not just returned.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Large));
}

#[test]
fn set_phase_estimate_clears_one_keeps_other() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Easy),
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Small),
    )
    .unwrap();

    // Clear difficulty, keep model — fields are independent.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Clear,
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, None);
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Small));

    // Inverse: keep difficulty (now None), clear model.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Keep,
        rdm_core::ops::ModelTierUpdate::Clear,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, None);
    assert_eq!(doc.frontmatter.model, None);
}

#[test]
fn set_phase_estimate_not_found() {
    let mut store = setup_with_roadmap();
    let result = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-99-nope",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::PhaseNotFound(_))));
}

#[test]
fn set_phase_estimate_difficulty_only_derives_model_tier() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Difficulty set, model left untouched, none recorded yet → tier derived.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Moderate),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Moderate));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Medium));

    // Persisted, not just returned.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Medium));
}

#[test]
fn set_phase_estimate_explicit_model_overrides_derive() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Hard would derive Large, but an explicit Small wins.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Small),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Small));
}

#[test]
fn set_phase_estimate_preserves_existing_model_on_difficulty_change() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Seed a human-set model tier.
    rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Keep,
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Small),
    )
    .unwrap();

    // Setting difficulty alone must not clobber the existing model.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Small));
}

#[test]
fn set_phase_estimate_rederives_stale_tier_on_repeated_difficulty_change() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // First difficulty-only update derives Small from Easy.
    rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Easy),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();

    // A later difficulty-only update whose recorded model still looks
    // derived from the difficulty being replaced must re-derive, not strand
    // the stale tier.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Large));
}

#[test]
fn set_phase_estimate_clear_model_prevents_derive() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Explicitly clearing the model wins over the difficulty derive: setting a
    // difficulty in the same call must NOT re-populate the just-cleared model.
    let doc = rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Clear,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, None);
}

#[test]
fn update_phase_done_to_done_with_new_commit_updates_sha() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let first = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let first_completed = first.frontmatter.completed;

    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("def456".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::Done);
    assert_eq!(updated.frontmatter.commit, Some("def456".to_string()));
    assert_eq!(updated.frontmatter.completed, first_completed);
}

#[test]
fn update_phase_done_to_done_without_commit_is_noop() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let first = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let first_completed = first.frontmatter.completed;

    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::Done);
    assert_eq!(updated.frontmatter.commit, Some("abc123".to_string()));
    assert_eq!(updated.frontmatter.completed, first_completed);
}

#[test]
fn update_phase_to_wont_fix_sets_completed() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::WontFix),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::WontFix);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, None);

    // Verify persistence
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.status, PhaseStatus::WontFix);
    assert!(loaded.frontmatter.completed.is_some());
}

#[test]
fn update_phase_wont_fix_to_not_started_clears_completed() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::WontFix),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NotStarted),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, PhaseStatus::NotStarted);
    assert_eq!(updated.frontmatter.completed, None);
    assert_eq!(updated.frontmatter.commit, None);
}

#[test]
fn resolve_by_number() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    let stem = rdm_ext_roadmaps::io::resolve_phase_stem(&store, "fbm", "two-way", "2").unwrap();
    assert_eq!(stem, "service");
}

#[test]
fn resolve_by_stem_passthrough() {
    let store = setup_with_roadmap();
    let stem = rdm_ext_roadmaps::io::resolve_phase_stem(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(stem, "core");
}

#[test]
fn resolve_number_not_found() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_ext_roadmaps::io::resolve_phase_stem(&store, "fbm", "two-way", "99");
    assert!(matches!(result, Err(Error::PhaseNotFound(ref s)) if s == "99"));
}

// -- Pins: locating, listing and resolving by number --

/// A phase file's text whose frontmatter says `phase: number`.
fn phase_text(number: u32, status: &str) -> String {
    format!("---\nphase: {number}\ntitle: Phase {number}\nstatus: {status}\n---\n")
}

/// Writes `content` at `path` in `store`.
fn put(store: &mut MemoryStore, path: &str, content: &str) {
    store
        .write(
            &rdm_kernel::store::RelPath::new(path).unwrap(),
            content.to_string(),
        )
        .unwrap();
}

#[test]
fn a_phase_number_resolves_by_its_frontmatter_number() {
    use rdm_ext_roadmaps::io::resolve_phase_stem;

    let mut store = setup_with_roadmap();
    let dir = "projects/fbm/roadmaps/two-way";
    // The file name says 1, the frontmatter says 2: the frontmatter wins.
    put(
        &mut store,
        &format!("{dir}/phase-1-a.md"),
        &phase_text(2, "done"),
    );
    // Two phases share a number, one stem a prefix of the other. Today the
    // first in file-name order wins, and `phase-3-x-y.md` sorts before
    // `phase-3-x.md` ('-' < '.'), although the stem `phase-3-x` sorts first.
    put(
        &mut store,
        &format!("{dir}/phase-3-x.md"),
        &phase_text(3, "done"),
    );
    put(
        &mut store,
        &format!("{dir}/phase-3-x-y.md"),
        &phase_text(3, "done"),
    );

    assert_eq!(
        resolve_phase_stem(&store, "fbm", "two-way", "2").unwrap(),
        "phase-1-a"
    );
    assert!(matches!(
        resolve_phase_stem(&store, "fbm", "two-way", "1"),
        Err(Error::PhaseNotFound(ref s)) if s == "1"
    ));
    assert_eq!(
        resolve_phase_stem(&store, "fbm", "two-way", "3").unwrap(),
        "phase-3-x-y"
    );
    assert_eq!(
        resolve_phase_stem(&store, "fbm", "two-way", "+2").unwrap(),
        "phase-1-a"
    );
    for passthrough in ["4294967296", "phase-9-nope"] {
        assert_eq!(
            resolve_phase_stem(&store, "fbm", "two-way", passthrough).unwrap(),
            passthrough
        );
    }
    assert!(matches!(
        resolve_phase_stem(&store, "fbm", "two-way", "99"),
        Err(Error::PhaseNotFound(ref s)) if s == "99"
    ));
}

#[test]
fn a_phase_number_on_a_missing_roadmap_is_roadmap_not_found() {
    use rdm_ext_roadmaps::io::resolve_phase_stem;

    let mut store = setup_with_roadmap();
    assert!(matches!(
        resolve_phase_stem(&store, "fbm", "nope", "1"),
        Err(Error::RoadmapNotFound(ref s)) if s == "nope"
    ));
    // A directory of phase files with no `roadmap.md` is not a roadmap.
    put(
        &mut store,
        "projects/fbm/roadmaps/orphan/phase-1-a.md",
        &phase_text(1, "done"),
    );
    assert!(matches!(
        resolve_phase_stem(&store, "fbm", "orphan", "1"),
        Err(Error::RoadmapNotFound(ref s)) if s == "orphan"
    ));
    // A stem is passed through without looking at the roadmap at all.
    assert_eq!(
        resolve_phase_stem(&store, "fbm", "nope", "phase-1-a").unwrap(),
        "phase-1-a"
    );
}

#[test]
fn a_malformed_sibling_phase_fails_a_number_lookup_naming_that_file() {
    let mut store = setup_with_roadmap();
    let dir = "projects/fbm/roadmaps/two-way";
    // A valid phase satisfies the lookup and sorts before the malformed one:
    // the lookup still reads every sibling, so it still fails.
    put(
        &mut store,
        &format!("{dir}/phase-1-a.md"),
        &phase_text(1, "done"),
    );
    put(
        &mut store,
        &format!("{dir}/phase-3-bad.md"),
        &phase_text(3, "bogus"),
    );

    let result = rdm_ext_roadmaps::io::resolve_phase_stem(&store, "fbm", "two-way", "1");
    let Err(Error::Core(CoreError::FrontmatterParse(problem))) = result else {
        panic!("expected a FrontmatterParse error, got {result:?}");
    };
    assert_eq!(
        problem.document(),
        Some("projects/fbm/roadmaps/two-way/phase-3-bad.md")
    );
}

const TASK_TEXT: &str =
    "---\nproject: fbm\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n---\n";
/// Writes draft plan `slug` of `project`, implementing task `task`, as the
/// plan kind's typed view: the plan operations live in the plans
/// extension, outside rdm-core.
fn write_plan(store: &mut MemoryStore, project: &str, slug: &str, title: &str, task: &str) {
    let day = jiff::civil::date(2026, 9, 24);
    rdm_ext_plans::io::write_plan(
        store,
        project,
        slug,
        &Document {
            frontmatter: rdm_ext_plans::model::Plan {
                project: project.to_string(),
                plan: slug.to_string(),
                title: title.to_string(),
                implements: rdm_core::item_ref::ItemRef::Task {
                    slug: task.to_string(),
                },
                supersedes: None,
                status: rdm_ext_plans::model::PlanStatus::Draft,
                created: day,
                updated: day,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
}

/// Writes task `slug` of `project` at `status` as the task kind's typed view,
/// created today and, at a terminal status, completed today: the task
/// operations live in the tasks extension, outside rdm-core.
fn seed_task(store: &mut MemoryStore, project: &str, slug: &str, title: &str, status: TaskStatus) {
    let today = jiff::ZonedDateTime::now().date();
    rdm_ext_tasks::io::write_task(
        store,
        project,
        slug,
        &Document {
            frontmatter: Task {
                project: project.to_string(),
                title: title.to_string(),
                status,
                priority: Priority::Medium,
                created: today,
                tags: None,
                fingerprints: None,
                completed: status.is_terminal().then_some(today),
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
}

const PLAN_TEXT: &str = "---\nproject: fbm\nplan: x\ntitle: Impl\nimplements: rdm:phase/auth/phase-1-design\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-15\n---\n";
const REVIEW_TEXT: &str = "---\nid: r\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: draft\ncreated: 2026-07-01T14:30:00Z\ncomments: []\n---\n";

#[test]
fn listing_skips_what_is_not_a_document_of_the_kind() {
    use rdm_ext_roadmaps::ops::roadmap;

    let mut store = setup_with_roadmap();
    let p = "projects/fbm";

    // A roadmap directory without `roadmap.md` is not a roadmap.
    put(
        &mut store,
        &format!("{p}/roadmaps/orphan/phase-1-a.md"),
        &phase_text(1, "done"),
    );
    put(&mut store, &format!("{p}/roadmaps/notes.md"), TASK_TEXT);
    let roadmaps: Vec<String> = roadmap::list_roadmaps(&store, "fbm", None, None)
        .unwrap()
        .into_iter()
        .map(|doc| doc.frontmatter.roadmap)
        .collect();
    assert_eq!(roadmaps, ["two-way"]);

    // Slugs sort byte-wise by slug, so `foo` comes before `foo-bar` (whose
    // file name sorts first) and `B` before `a`.
    for (dir, text) in [
        ("tasks", TASK_TEXT),
        ("plans", PLAN_TEXT),
        ("reviews", REVIEW_TEXT),
    ] {
        for slug in ["foo-bar", "foo", "a", "B"] {
            put(&mut store, &format!("{p}/{dir}/{slug}.md"), text);
        }
        put(
            &mut store,
            &format!("{p}/{dir}/notes.txt"),
            "not a document",
        );
        put(&mut store, &format!("{p}/{dir}/sub/nested.md"), text);
    }
    let expected = ["B", "a", "foo", "foo-bar"];
    let listed: Vec<String> = rdm_ext_tasks::io::list_tasks(&store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(slug, _)| slug)
        .collect();
    assert_eq!(listed, expected, "io::list_tasks");
    let listed: Vec<String> = rdm_ext_plans::io::list_plans(&store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(slug, _)| slug)
        .collect();
    assert_eq!(listed, expected, "io::list_plans");
    let listed: Vec<String> = rdm_ext_reviews::io::list_reviews(&store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(listed, expected, "reviews::list_reviews");

    // Phases: `roadmap.md`, non-`.md` files and subdirectories are not
    // phases, and phases sort by their frontmatter number.
    for (dir, roadmap) in [
        (format!("{p}/roadmaps/two-way"), "two-way"),
        (format!("{p}/archive/roadmaps/old"), "old"),
    ] {
        if roadmap == "old" {
            put(
                &mut store,
                &format!("{dir}/roadmap.md"),
                "---\nproject: fbm\nroadmap: old\ntitle: Old\nphases: []\n---\n",
            );
        }
        put(
            &mut store,
            &format!("{dir}/phase-10-ten.md"),
            &phase_text(10, "done"),
        );
        put(
            &mut store,
            &format!("{dir}/phase-2-two.md"),
            &phase_text(2, "done"),
        );
        put(&mut store, &format!("{dir}/notes.txt"), "not a document");
        put(
            &mut store,
            &format!("{dir}/sub/phase-1-deep.md"),
            &phase_text(1, "done"),
        );
    }
    let stems = |list: Vec<(String, Document<Phase>)>| -> Vec<String> {
        list.into_iter().map(|(stem, _)| stem).collect()
    };
    assert_eq!(
        stems(rdm_ext_roadmaps::io::list_phases(&store, "fbm", "two-way").unwrap()),
        ["phase-2-two", "phase-10-ten"]
    );
    assert_eq!(
        stems(rdm_ext_roadmaps::io::list_archived_phases(&store, "fbm", "old").unwrap()),
        ["phase-2-two", "phase-10-ten"]
    );
    let archived: Vec<String> = rdm_ext_roadmaps::io::list_archived_roadmaps(&store, "fbm")
        .unwrap()
        .into_iter()
        .map(|doc| doc.frontmatter.roadmap)
        .collect();
    assert_eq!(archived, ["old"]);
}

#[test]
fn a_document_whose_slug_ends_in_md_lists_and_resolves_under_that_slug() {
    use rdm_core::ops::project;

    // Before the kind registry, listing these failed: the lister stripped
    // every `.md` off `x.md.md` and then could not load task `x`.
    let mut store = MemoryStore::new();
    project::create_project(&mut store, "p", "P").unwrap();
    seed_task(&mut store, "p", "x.md", "X", TaskStatus::Open);
    // A plan is written as its kind's typed view: the plan operations live
    // in the plans extension, outside rdm-core, whose
    // `create_plan_keeps_a_slug_ending_in_md` covers `create_plan`.
    write_plan(&mut store, "p", "y.md", "Y", "x.md");

    let tasks: Vec<(String, String)> = rdm_ext_tasks::io::list_tasks(&store, "p")
        .unwrap()
        .into_iter()
        .map(|(slug, doc)| (slug, doc.frontmatter.title))
        .collect();
    assert_eq!(tasks, [("x.md".to_string(), "X".to_string())]);
    assert_eq!(
        rdm_ext_tasks::io::load_task(&store, "p", "x.md")
            .unwrap()
            .frontmatter
            .title,
        "X"
    );

    let plans: Vec<(String, String)> = rdm_ext_plans::io::list_plans(&store, "p")
        .unwrap()
        .into_iter()
        .map(|(slug, doc)| (slug, doc.frontmatter.title))
        .collect();
    assert_eq!(plans, [("y.md".to_string(), "Y".to_string())]);
    assert_eq!(
        rdm_ext_plans::io::load_plan(&store, "p", "y.md")
            .unwrap()
            .frontmatter
            .title,
        "Y"
    );
}

#[test]
fn the_registry_labels_every_path_rdm_writes() {
    use rdm_core::ops::project;
    use rdm_ext_roadmaps::ops::{phase, roadmap};
    use rdm_kernel::store::{DirEntryKind, RelPath};

    let mut store = MemoryStore::new();
    project::create_project(&mut store, "p", "P").unwrap();
    for slug in ["live", "old"] {
        roadmap::create_roadmap(
            &mut store,
            rdm_ext_roadmaps::ops::CreateRoadmap {
                project: "p",
                slug,
                title: "A roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        phase::create_phase(
            kinds(),
            &mut store,
            rdm_ext_roadmaps::ops::CreatePhase {
                project: "p",
                roadmap: slug,
                slug: "first",
                title: "First",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
    }
    seed_task(&mut store, "p", "fix-it", "Fix it", TaskStatus::Open);
    write_plan(&mut store, "p", "fix-it-plan", "Plan", "fix-it");
    // A review is written as its kind's typed view: the review operations
    // live in the reviews extension, outside rdm-core.
    let review_id = "2026-09-24-1529-c3d4".to_string();
    let review = Document {
        frontmatter: rdm_ext_reviews::model::Review {
            id: review_id.clone(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-it".to_string(),
            }),
            state: rdm_ext_reviews::model::ReviewState::Draft,
            verdict: None,
            created: "2026-09-24T15:29:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments: Vec::new(),
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut store, "p", &review_id, &review).unwrap();
    roadmap::archive_roadmap(kinds(), &mut store, "p", "old", true).unwrap();

    let expected: Vec<(String, String)> = vec![
        (
            "projects/p/project.md".to_string(),
            "projects/p/project.md".to_string(),
        ),
        (
            "projects/p/roadmaps/live/roadmap.md".to_string(),
            "roadmap/live".to_string(),
        ),
        (
            "projects/p/roadmaps/live/first.md".to_string(),
            "phase/live/first".to_string(),
        ),
        (
            "projects/p/archive/roadmaps/old/roadmap.md".to_string(),
            "roadmap/old".to_string(),
        ),
        (
            "projects/p/archive/roadmaps/old/first.md".to_string(),
            "phase/old/first".to_string(),
        ),
        (
            "projects/p/tasks/fix-it.md".to_string(),
            "task/fix-it".to_string(),
        ),
        (
            "projects/p/plans/fix-it-plan.md".to_string(),
            "plan/fix-it-plan".to_string(),
        ),
        (
            format!("projects/p/reviews/{review_id}.md"),
            format!("review/{review_id}"),
        ),
    ];

    fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<String>) {
        for entry in store.list(dir).unwrap() {
            let path = dir.join(&entry.name).unwrap();
            match entry.kind {
                DirEntryKind::Dir => files_under(store, &path, files),
                DirEntryKind::File => files.push(path.as_str().to_string()),
            }
        }
    }
    let mut written = Vec::new();
    files_under(&store, &RelPath::new("projects").unwrap(), &mut written);
    written.retain(|path| path.ends_with(".md"));
    written.sort();
    let mut expected_paths: Vec<String> = expected.iter().map(|(path, ..)| path.clone()).collect();
    expected_paths.sort();
    assert_eq!(written, expected_paths);

    for (path, label) in expected {
        assert_eq!(kinds().label_path(&path), label, "{path}");
    }
}

#[test]
fn migrate_links_lists_documents_in_file_name_order() {
    let mut store = setup_with_roadmap();
    let plan = |slug: &str| {
        format!(
            "---\nproject: fbm\nplan: {slug}\ntitle: Plan\nimplements: task/x\nstatus: draft\ncreated: 2026-07-01\nupdated: 2026-07-01\n---\n"
        )
    };
    let roadmap = |slug: &str| {
        format!("---\nproject: fbm\nroadmap: {slug}\ntitle: R\nphases:\n- phase-1-a\n---\n")
    };
    // `foo-bar.md` sorts before `foo.md` ('-' < '.'), although the slug
    // `foo` sorts before `foo-bar`.
    for slug in ["foo", "foo-bar"] {
        put(
            &mut store,
            &format!("projects/fbm/plans/{slug}.md"),
            &plan(slug),
        );
        put(
            &mut store,
            &format!("projects/fbm/archive/roadmaps/{slug}/roadmap.md"),
            &roadmap(slug),
        );
    }
    put(
        &mut store,
        "projects/fbm/roadmaps/two-way/roadmap.md",
        &roadmap("two-way"),
    );

    let migration = rdm_ext_links::migrate::plan_link_migration(kinds(), &store).unwrap();
    let documents: Vec<String> = migration
        .documents
        .iter()
        .map(|doc| doc.path.as_str().to_string())
        .collect();
    assert_eq!(
        documents,
        [
            "projects/fbm/roadmaps/two-way/roadmap.md",
            "projects/fbm/archive/roadmaps/foo/roadmap.md",
            "projects/fbm/archive/roadmaps/foo-bar/roadmap.md",
            "projects/fbm/plans/foo-bar.md",
            "projects/fbm/plans/foo.md",
        ]
    );
}

// -- Remove phase tests --

#[test]
fn remove_phase_deletes_file() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let path = rdm_ext_roadmaps::kind::phase_path("fbm", "two-way", "core");
    assert!(store.exists(&path));

    rdm_ext_roadmaps::ops::phase::remove_phase(&mut store, "fbm", "two-way", "core").unwrap();
    assert!(!store.exists(&path));
}

#[test]
fn remove_phase_updates_roadmap() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::phase::remove_phase(&mut store, "fbm", "two-way", "core").unwrap();

    let roadmap = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(roadmap.frontmatter.phases, vec!["service"]);
}

#[test]
fn remove_phase_not_found() {
    let mut store = setup_with_roadmap();
    let result =
        rdm_ext_roadmaps::ops::phase::remove_phase(&mut store, "fbm", "two-way", "phase-99-nope");
    assert!(matches!(result, Err(Error::PhaseNotFound(ref s)) if s == "phase-99-nope"));
}

#[test]
fn the_roadmap_file_is_never_a_phase() {
    let mut store = setup_with_roadmap();
    let roadmap_md = rdm_ext_roadmaps::kind::roadmap_path("fbm", "two-way");
    let before = store.read(&roadmap_md).unwrap();
    let not_found = |result: Result<(), Error>| matches!(result, Err(Error::PhaseNotFound(ref s)) if s == "roadmap");

    let removed =
        rdm_ext_roadmaps::ops::phase::remove_phase(&mut store, "fbm", "two-way", "roadmap");
    assert!(not_found(removed));
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "roadmap",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(not_found(updated.map(drop)));
    for identifier in ["roadmap", "phase-1-roadmap"] {
        // A host of no extension: the phase is refused before its plans
        // are read.
        let mut host = rdm_host::ExtensionHost::builder(kinds()).build();
        let shown = rdm_ext_roadmaps::ops::phase::phase_view(
            &mut rdm_extkit::items::Hosted::new(
                &mut store.clone(),
                &mut host,
                rdm_host::CallContext::new(None),
            ),
            "fbm",
            "two-way",
            identifier,
            None,
            false,
        );
        assert!(
            matches!(shown, Err(Error::PhaseNotFound(_))),
            "{identifier}: {shown:?}"
        );
    }
    assert_eq!(store.read(&roadmap_md).unwrap(), before);
}

fn setup_with_project() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    store
}

// -- Dependency tests --

#[test]
fn add_dependency_success() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    let doc =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    assert_eq!(
        doc.frontmatter.dependencies,
        Some(vec!["alpha".to_string()])
    );

    // Verify persisted
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(
        loaded.frontmatter.dependencies,
        Some(vec!["alpha".to_string()])
    );
}

#[test]
fn add_dependency_multiple() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    let doc =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();
    assert_eq!(
        doc.frontmatter.dependencies,
        Some(vec!["alpha".to_string(), "beta".to_string()])
    );
}

#[test]
fn add_dependency_duplicate_is_noop() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    let doc =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    assert_eq!(
        doc.frontmatter.dependencies,
        Some(vec!["alpha".to_string()])
    );
}

#[test]
fn add_dependency_self_cycle() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let result =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "alpha");
    assert!(matches!(result, Err(Error::CyclicDependency(_))));
}

#[test]
fn add_dependency_direct_cycle() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    let result = rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "beta");
    assert!(matches!(result, Err(Error::CyclicDependency(_))));
}

#[test]
fn add_dependency_transitive_cycle() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();
    // gamma -> beta -> alpha, now alpha -> gamma would create a cycle
    let result =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "gamma");
    assert!(matches!(result, Err(Error::CyclicDependency(_))));
}

#[test]
fn add_dependency_target_not_found() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let result =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn add_dependency_source_not_found() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let result =
        rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "nonexistent", "alpha");
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn remove_dependency_success() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    let doc = rdm_ext_roadmaps::ops::roadmap::remove_dependency(&mut store, "fbm", "beta", "alpha")
        .unwrap();
    assert_eq!(doc.frontmatter.dependencies, None);

    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(loaded.frontmatter.dependencies, None);
}

#[test]
fn remove_dependency_not_present_is_noop() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_ext_roadmaps::ops::roadmap::remove_dependency(
        &mut store,
        "fbm",
        "alpha",
        "nonexistent",
    )
    .unwrap();
    assert_eq!(doc.frontmatter.dependencies, None);
}

#[test]
fn remove_dependency_preserves_others() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();
    let doc =
        rdm_ext_roadmaps::ops::roadmap::remove_dependency(&mut store, "fbm", "gamma", "alpha")
            .unwrap();
    assert_eq!(doc.frontmatter.dependencies, Some(vec!["beta".to_string()]));
}

#[test]
fn dependency_graph_returns_entries() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();

    let graph = rdm_ext_roadmaps::ops::roadmap::dependency_graph(&store, "fbm").unwrap();
    assert_eq!(graph.len(), 2);
    // sorted by slug
    assert_eq!(graph[0].0, "beta");
    assert_eq!(graph[0].1, vec!["alpha"]);
    assert_eq!(graph[1].0, "gamma");
    assert_eq!(graph[1].1, vec!["alpha", "beta"]);
}

#[test]
fn dependency_graph_empty() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    let graph = rdm_ext_roadmaps::ops::roadmap::dependency_graph(&store, "fbm").unwrap();
    assert!(graph.is_empty());
}

// -- Delete roadmap tests --

#[test]
fn delete_roadmap_removes_files() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let roadmap_file = rdm_ext_roadmaps::kind::roadmap_path("fbm", "alpha");
    assert!(store.exists(&roadmap_file));

    rdm_ext_roadmaps::ops::roadmap::delete_roadmap(&mut store, "fbm", "alpha").unwrap();
    assert!(!store.exists(&roadmap_file));
}

#[test]
fn delete_roadmap_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_roadmaps::ops::roadmap::delete_roadmap(&mut store, "fbm", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn delete_roadmap_cleans_up_dependencies() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();

    rdm_ext_roadmaps::ops::roadmap::delete_roadmap(&mut store, "fbm", "alpha").unwrap();

    // beta should have no dependencies left
    let beta = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(beta.frontmatter.dependencies, None);

    // gamma should still depend on beta but not alpha
    let gamma = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "gamma").unwrap();
    assert_eq!(
        gamma.frontmatter.dependencies,
        Some(vec!["beta".to_string()])
    );
}

#[test]
fn delete_roadmap_not_in_list() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::delete_roadmap(&mut store, "fbm", "alpha").unwrap();

    let roadmaps =
        rdm_ext_roadmaps::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    let slugs: Vec<_> = roadmaps
        .iter()
        .map(|r| r.frontmatter.roadmap.as_str())
        .collect();
    assert_eq!(slugs, vec!["beta"]);
}

// -- Split roadmap tests --

fn setup_with_four_phases() -> MemoryStore {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "big-rm",
            title: "Big Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "design",
            title: "Design",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "impl",
            title: "Implementation",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "test",
            title: "Testing",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "deploy",
            title: "Deployment",
            ..Default::default()
        },
    )
    .unwrap();
    store
}

#[test]
fn split_roadmap_basic() {
    let mut store = setup_with_four_phases();

    // Extract phases 3 and 4 (test + deploy) into a new roadmap
    let target = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "big-rm-v2",
        "Big Roadmap V2",
        &["test".to_string(), "deploy".to_string()],
        None,
    )
    .unwrap();

    assert_eq!(target.frontmatter.roadmap, "big-rm-v2");
    assert_eq!(target.frontmatter.title, "Big Roadmap V2");
    assert_eq!(target.frontmatter.phases, vec!["test", "deploy"]);

    // Source should have remaining 2 phases
    let source = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "big-rm").unwrap();
    assert_eq!(source.frontmatter.phases, vec!["design", "impl"]);
}

#[test]
fn split_roadmap_renumbers_source() {
    let mut store = setup_with_four_phases();

    // Extract phase 1 (design), leaving phases 2,3,4 which renumber to
    // 1,2,3 under their own stems
    rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "design-rm",
        "Design Roadmap",
        &["design".to_string()],
        None,
    )
    .unwrap();

    let source = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "big-rm").unwrap();
    assert_eq!(source.frontmatter.phases, vec!["impl", "test", "deploy"]);

    // Verify phase files have correct numbers
    let p1 = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "big-rm", "impl").unwrap();
    assert_eq!(p1.frontmatter.phase, 1);
    assert_eq!(p1.frontmatter.title, "Implementation");

    let p2 = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "big-rm", "test").unwrap();
    assert_eq!(p2.frontmatter.phase, 2);

    let p3 = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "big-rm", "deploy").unwrap();
    assert_eq!(p3.frontmatter.phase, 3);
}

#[test]
fn split_roadmap_renumbers_target() {
    let mut store = setup_with_four_phases();

    // Extract phases 2 and 4 -- they should renumber to 1, 2
    let target = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New Roadmap",
        &["impl".to_string(), "deploy".to_string()],
        None,
    )
    .unwrap();

    assert_eq!(target.frontmatter.phases, vec!["impl", "deploy"]);

    let p1 = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "new-rm", "impl").unwrap();
    assert_eq!(p1.frontmatter.phase, 1);
    assert_eq!(p1.frontmatter.title, "Implementation");

    let p2 = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "new-rm", "deploy").unwrap();
    assert_eq!(p2.frontmatter.phase, 2);
    assert_eq!(p2.frontmatter.title, "Deployment");
}

#[test]
fn split_roadmap_with_dependency() {
    let mut store = setup_with_four_phases();

    let target = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New Roadmap",
        &["test".to_string()],
        Some("big-rm"),
    )
    .unwrap();

    assert_eq!(
        target.frontmatter.dependencies,
        Some(vec!["big-rm".to_string()])
    );
}

/// Every file beneath `dir` in `store`, at any depth, by path, with its
/// text.
fn files_beneath(
    store: &MemoryStore,
    dir: &rdm_kernel::store::RelPath,
) -> std::collections::BTreeMap<String, String> {
    let mut files = std::collections::BTreeMap::new();
    for entry in store.list(dir).unwrap() {
        let path = dir.join(&entry.name).unwrap();
        match entry.kind {
            rdm_kernel::store::DirEntryKind::File => {
                files.insert(path.as_str().to_string(), store.read(&path).unwrap());
            }
            rdm_kernel::store::DirEntryKind::Dir => files.extend(files_beneath(store, &path)),
        }
    }
    files
}

#[test]
fn split_roadmap_renumbers_a_mixed_roadmap_in_place_and_never_renames_a_phase() {
    use rdm_extkit::test_support::seed::{
        SeedPhase, SeedRoadmap, seed_bare_phase, seed_phase, seed_roadmap,
    };
    let mut store = setup_with_project();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: "fbm",
            slug: "src",
            title: "Source",
            ..Default::default()
        },
    )
    .unwrap();
    for (number, slug, bare) in [
        (1, "a", false),
        (2, "b-c-d", true),
        (3, "e", false),
        (4, "f", true),
    ] {
        let req = SeedPhase {
            project: "fbm",
            roadmap: "src",
            slug,
            title: slug,
            number: Some(number),
            ..Default::default()
        };
        if bare {
            seed_bare_phase(&mut store, req).unwrap();
        } else {
            seed_phase(&mut store, req).unwrap();
        }
    }
    let projects = rdm_kernel::store::RelPath::new("projects/fbm").unwrap();
    let before = files_beneath(&store, &projects);

    rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "src",
        "t",
        "Target",
        &["b-c-d".to_string(), "f".to_string()],
        None,
    )
    .unwrap();

    let after = files_beneath(&store, &projects);
    let changed: Vec<&str> = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(
        changed,
        [
            "projects/fbm/roadmaps/src/b-c-d.md",
            "projects/fbm/roadmaps/src/f.md",
            "projects/fbm/roadmaps/src/phase-3-e.md",
            "projects/fbm/roadmaps/src/roadmap.md",
            "projects/fbm/roadmaps/t/b-c-d.md",
            "projects/fbm/roadmaps/t/f.md",
            "projects/fbm/roadmaps/t/roadmap.md",
        ]
    );
    // The source keeps its two phases under their own names, the unchanged
    // one untouched; the extracted ones move under theirs.
    for (path, present) in [
        ("projects/fbm/roadmaps/src/phase-1-a.md", true),
        ("projects/fbm/roadmaps/src/phase-3-e.md", true),
        ("projects/fbm/roadmaps/src/b-c-d.md", false),
        ("projects/fbm/roadmaps/src/f.md", false),
        ("projects/fbm/roadmaps/t/b-c-d.md", true),
        ("projects/fbm/roadmaps/t/f.md", true),
    ] {
        assert_eq!(after.contains_key(path), present, "{path}");
    }
    let number = |roadmap: &str, stem: &str| {
        rdm_ext_roadmaps::io::load_phase(&store, "fbm", roadmap, stem)
            .unwrap()
            .frontmatter
            .phase
    };
    assert_eq!(number("src", "phase-1-a"), 1);
    assert_eq!(number("src", "phase-3-e"), 2);
    assert_eq!(number("t", "b-c-d"), 1);
    assert_eq!(number("t", "f"), 2);
    let phases = |roadmap: &str| {
        rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", roadmap)
            .unwrap()
            .frontmatter
            .phases
    };
    assert_eq!(phases("src"), ["phase-1-a", "phase-3-e"]);
    assert_eq!(phases("t"), ["b-c-d", "f"]);

    // Numbers are positional, stems are stable.
    let resolve = |identifier: &str| {
        rdm_ext_roadmaps::io::resolve_phase_stem(&store, "fbm", "src", identifier)
    };
    assert_eq!(resolve("phase-3-e").unwrap(), "phase-3-e");
    assert_eq!(resolve("2").unwrap(), "phase-3-e");
    assert!(matches!(resolve("3"), Err(Error::PhaseNotFound(_))));

    // An extracted phase is named under its new roadmap; the old
    // reference is not rewritten and no longer resolves.
    let exists = |id: &str| {
        let target = rdm_kernel::kind::DocRef::new("phase", id);
        match rdm_ext_links::ops::resolve_item_link(kinds(), &store, "fbm", &target).unwrap() {
            rdm_ext_links::ops::Resolved::Item { exists, .. } => exists,
            other => panic!("{other:?}"),
        }
    };
    assert!(!exists("src/b-c-d"));
    assert!(exists("t/b-c-d"));
    assert!(exists("src/phase-3-e"));
}

#[test]
fn split_roadmap_target_exists() {
    let mut store = setup_with_four_phases();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "existing",
            title: "Existing",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "existing",
        "Existing",
        &["design".to_string()],
        None,
    );
    assert!(matches!(result, Err(Error::Core(CoreError::DuplicateSlug(ref s))) if s == "existing"));
}

#[test]
fn split_roadmap_source_not_found() {
    let mut store = setup_with_project();

    let result = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "nonexistent",
        "new-rm",
        "New",
        &["phase-1-foo".to_string()],
        None,
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn split_roadmap_invalid_phase() {
    let mut store = setup_with_four_phases();

    let result = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New",
        &["phase-99-nope".to_string()],
        None,
    );
    assert!(matches!(result, Err(Error::InvalidPhaseSelection(_))));
}

#[test]
fn split_roadmap_all_phases() {
    let mut store = setup_with_four_phases();

    let result = rdm_ext_roadmaps::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New",
        &[
            "design".to_string(),
            "impl".to_string(),
            "test".to_string(),
            "deploy".to_string(),
        ],
        None,
    );
    assert!(matches!(result, Err(Error::InvalidPhaseSelection(_))));
}

#[test]
fn init_with_config_writes_custom_config() {
    let config = Config {
        default_project: Some("myproj".to_string()),
        ..Default::default()
    };
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init_with_config(&mut store, config).unwrap();
    let loaded = rdm_core::io::load_config(&store).unwrap();
    assert_eq!(loaded.default_project, Some("myproj".to_string()));
}

#[test]
fn init_with_config_validates_format() {
    let config = Config {
        default_format: Some("xml".to_string()),
        ..Default::default()
    };
    let mut store = MemoryStore::new();
    let result = rdm_core::ops::init::init_with_config(&mut store, config);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("xml"));
}

#[test]
fn init_delegates_to_init_with_config() {
    let mut store_plain = MemoryStore::new();
    rdm_core::ops::init::init(&mut store_plain).unwrap();
    let mut store_config = MemoryStore::new();
    rdm_core::ops::init::init_with_config(&mut store_config, Config::default()).unwrap();

    let config_plain = rdm_core::io::load_config(&store_plain).unwrap();
    let config_via = rdm_core::io::load_config(&store_config).unwrap();
    assert_eq!(config_plain, config_via);

    // Neither creates INDEX.md.
    assert!(!store_plain.exists(&index_md()));
    assert!(!store_config.exists(&index_md()));
}

#[test]
fn mutate_commits_once_and_regenerates_no_index() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::mutate(&mut store, |s| {
        rdm_core::ops::project::create_project(s, "fbm", "FBM")
    })
    .unwrap();

    // Snapshot the commit identifier before the mutation under test. The
    // MemoryStore exposes a monotonic `mem-N` token that advances once per
    // commit, so it doubles as a commit counter.
    let before = store.head_sha().unwrap();

    let doc = rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_roadmaps::ops::roadmap::create_roadmap(
            s,
            rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
                project: "fbm",
                slug: "alpha",
                title: "Alpha",
                ..Default::default()
            },
        )
    })
    .unwrap();
    assert_eq!(doc.frontmatter.roadmap, "alpha");

    // The entity write and the flush collapse into exactly ONE commit.
    let after = store.head_sha().unwrap();
    let counter = |sha: &str| sha.strip_prefix("mem-").unwrap().parse::<u32>().unwrap();
    assert_eq!(
        counter(&after),
        counter(&before) + 1,
        "ops::mutate must produce exactly one commit (before={before}, after={after})"
    );

    // No INDEX.md was produced by the mutation: the project has never
    // had an index generated for it, and `mutate` does not create one.
    assert!(
        !store.exists(&project_index_md("fbm")),
        "ops::mutate must not regenerate the project INDEX.md"
    );
}

// -- Archive roadmap tests --

#[test]
fn archive_roadmap_moves_files() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", false)
        .unwrap();

    // Gone from active
    assert!(!store.exists(&rdm_ext_roadmaps::kind::roadmap_path("fbm", "alpha")));
    // Present in archive
    assert!(store.exists(&rdm_ext_roadmaps::kind::archived_roadmap_path(
        "fbm", "alpha"
    )));
}

/// A [`MemoryStore`] that counts its commits and records every path a
/// commit lands.
#[derive(Default)]
struct Flushes {
    inner: MemoryStore,
    commits: usize,
    staged: std::collections::BTreeSet<String>,
    landed: Vec<std::collections::BTreeSet<String>>,
}

impl Store for Flushes {
    fn read(&self, path: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<String> {
        self.inner.read(path)
    }
    fn exists(&self, path: &rdm_kernel::store::RelPath) -> bool {
        self.inner.exists(path)
    }
    fn list(
        &self,
        path: &rdm_kernel::store::RelPath,
    ) -> rdm_kernel::Result<Vec<rdm_kernel::store::DirEntry>> {
        self.inner.list(path)
    }
    fn write(
        &mut self,
        path: &rdm_kernel::store::RelPath,
        content: String,
    ) -> rdm_kernel::Result<()> {
        self.staged.insert(path.as_str().to_string());
        self.inner.write(path, content)
    }
    fn delete(&mut self, path: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<()> {
        self.staged.insert(path.as_str().to_string());
        self.inner.delete(path)
    }
    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.commits += 1;
        self.landed.push(std::mem::take(&mut self.staged));
        self.inner.commit()
    }
    fn discard(&mut self) {
        self.staged.clear();
        self.inner.discard();
    }
}

/// Project `fbm` with roadmap `alpha` (phases one and two, both done, and a
/// stray `notes.txt`), committed.
fn archivable() -> Flushes {
    let mut store = Flushes {
        inner: setup_with_project(),
        ..Default::default()
    };
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: Some("The alpha roadmap.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    for slug in ["one", "two"] {
        let doc = rdm_ext_roadmaps::ops::phase::create_phase(
            kinds(),
            &mut store,
            rdm_ext_roadmaps::ops::phase::CreatePhase {
                project: "fbm",
                roadmap: "alpha",
                slug,
                title: slug,
                body: Some("Details.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(doc.frontmatter.status, PhaseStatus::NotStarted);
        rdm_ext_roadmaps::ops::phase::update_phase(
            &mut store,
            "fbm",
            "alpha",
            slug,
            Some(PhaseStatus::Done),
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
        .unwrap();
    }
    let notes = rdm_kernel::store::RelPath::new("projects/fbm/roadmaps/alpha/notes.txt").unwrap();
    store.write(&notes, "Notes.\n".to_string()).unwrap();
    store.commit().unwrap();
    store.commits = 0;
    store.landed.clear();
    store
}

/// Every file under `dir`, with its text.
fn files_under(store: &impl Store, dir: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    let dir = rdm_kernel::store::RelPath::new(dir).unwrap();
    for entry in store.list(&dir).unwrap() {
        let path = dir.join(&entry.name).unwrap();
        files.push((entry.name.clone(), store.read(&path).unwrap()));
    }
    files
}

#[test]
fn archiving_a_roadmap_is_one_changeset_the_caller_flushes() {
    let mut store = archivable();
    let before = files_under(&store, "projects/fbm/roadmaps/alpha");
    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", false)
        .unwrap();
    assert_eq!(store.commits, 0, "archiving stages; it never commits");
    store.commit().unwrap();
    assert_eq!(store.commits, 1);
    let landed: Vec<&str> = store.landed[0].iter().map(String::as_str).collect();
    assert_eq!(
        landed,
        [
            "projects/fbm/archive/roadmaps/alpha/notes.txt",
            "projects/fbm/archive/roadmaps/alpha/one.md",
            "projects/fbm/archive/roadmaps/alpha/roadmap.md",
            "projects/fbm/archive/roadmaps/alpha/two.md",
            "projects/fbm/roadmaps/alpha/notes.txt",
            "projects/fbm/roadmaps/alpha/one.md",
            "projects/fbm/roadmaps/alpha/roadmap.md",
            "projects/fbm/roadmaps/alpha/two.md",
        ]
    );
    assert_eq!(
        files_under(&store, "projects/fbm/archive/roadmaps/alpha"),
        before,
        "every file, the stray one included, moves byte for byte"
    );
    assert!(files_under(&store, "projects/fbm/roadmaps/alpha").is_empty());
}

#[test]
fn unarchiving_a_roadmap_is_one_changeset_the_caller_flushes() {
    let mut store = archivable();
    let before = files_under(&store, "projects/fbm/roadmaps/alpha");
    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", false)
        .unwrap();
    store.commit().unwrap();
    store.commits = 0;
    store.landed.clear();
    rdm_ext_roadmaps::ops::roadmap::unarchive_roadmap(kinds(), &mut store, "fbm", "alpha").unwrap();
    assert_eq!(store.commits, 0, "unarchiving stages; it never commits");
    store.commit().unwrap();
    assert_eq!(store.landed.len(), 1);
    assert_eq!(store.landed[0].len(), 8);
    assert_eq!(files_under(&store, "projects/fbm/roadmaps/alpha"), before);
    assert!(files_under(&store, "projects/fbm/archive/roadmaps/alpha").is_empty());
}

#[test]
fn archive_roadmap_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_roadmaps::ops::roadmap::archive_roadmap(
        kinds(),
        &mut store,
        "fbm",
        "nonexistent",
        false,
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn archive_roadmap_rejects_incomplete_phases() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let result =
        rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", false);
    assert!(matches!(
        result,
        Err(Error::RoadmapHasIncompletePhases(ref s)) if s == "alpha"
    ));
}

#[test]
fn archive_roadmap_force_overrides_check() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // force=true succeeds even with incomplete phases
    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();
    assert!(store.exists(&rdm_ext_roadmaps::kind::archived_roadmap_path(
        "fbm", "alpha"
    )));
}

#[test]
fn archive_roadmap_all_done_no_force_needed() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // All phases done, force=false should succeed
    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", false)
        .unwrap();
    assert!(store.exists(&rdm_ext_roadmaps::kind::archived_roadmap_path(
        "fbm", "alpha"
    )));
}

#[test]
fn archive_succeeds_with_mixed_done_and_wont_fix() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "skip",
            title: "Skip",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "core",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "skip",
        Some(PhaseStatus::WontFix),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // Mixed done + wont-fix is all-terminal; force=false should succeed
    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", false)
        .unwrap();
    assert!(store.exists(&rdm_ext_roadmaps::kind::archived_roadmap_path(
        "fbm", "alpha"
    )));
}

#[test]
fn archive_roadmap_cleans_up_dependencies() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();

    // beta should have no dependencies left
    let beta = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(beta.frontmatter.dependencies, None);

    // gamma should still depend on beta but not alpha
    let gamma = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "gamma").unwrap();
    assert_eq!(
        gamma.frontmatter.dependencies,
        Some(vec!["beta".to_string()])
    );
}

#[test]
fn archive_roadmap_not_in_active_list() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();

    let roadmaps =
        rdm_ext_roadmaps::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    let slugs: Vec<_> = roadmaps
        .iter()
        .map(|r| r.frontmatter.roadmap.as_str())
        .collect();
    assert_eq!(slugs, vec!["beta"]);
}

#[test]
fn list_archived_roadmaps_returns_archived() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();

    let archived = rdm_ext_roadmaps::io::list_archived_roadmaps(&store, "fbm").unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].frontmatter.roadmap, "alpha");
}

#[test]
fn list_archived_roadmaps_empty() {
    let store = setup_with_project();
    let archived = rdm_ext_roadmaps::io::list_archived_roadmaps(&store, "fbm").unwrap();
    assert!(archived.is_empty());
}

#[test]
fn list_archived_phases_returns_archived_phases() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "polish",
            title: "Polish",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();

    let phases = rdm_ext_roadmaps::io::list_archived_phases(&store, "fbm", "alpha").unwrap();
    assert_eq!(phases.len(), 2);
    // Sorted by phase number.
    assert_eq!(phases[0].0, "core");
    assert_eq!(phases[0].1.frontmatter.phase, 1);
    assert_eq!(phases[0].1.frontmatter.title, "Core");
    assert_eq!(phases[1].0, "polish");
    assert_eq!(phases[1].1.frontmatter.phase, 2);
    assert_eq!(phases[1].1.frontmatter.title, "Polish");
}

#[test]
fn unarchive_roadmap_restores_files() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();
    assert!(!store.exists(&rdm_ext_roadmaps::kind::roadmap_path("fbm", "alpha")));

    rdm_ext_roadmaps::ops::roadmap::unarchive_roadmap(kinds(), &mut store, "fbm", "alpha").unwrap();
    assert!(store.exists(&rdm_ext_roadmaps::kind::roadmap_path("fbm", "alpha")));
    assert!(
        !store.exists(&rdm_ext_roadmaps::kind::archived_roadmap_path(
            "fbm", "alpha"
        ))
    );
}

#[test]
fn unarchive_roadmap_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_roadmaps::ops::roadmap::unarchive_roadmap(
        kinds(),
        &mut store,
        "fbm",
        "nonexistent",
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn unarchive_roadmap_duplicate_slug() {
    let mut store = setup_with_project();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_ext_roadmaps::ops::roadmap::archive_roadmap(kinds(), &mut store, "fbm", "alpha", true)
        .unwrap();

    // Create a new active roadmap with the same slug
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha 2",
            ..Default::default()
        },
    )
    .unwrap();

    let result =
        rdm_ext_roadmaps::ops::roadmap::unarchive_roadmap(kinds(), &mut store, "fbm", "alpha");
    assert!(matches!(result, Err(Error::Core(CoreError::DuplicateSlug(ref s))) if s == "alpha"));
}

// -- Body-clobber guard tests for update_phase / update_task / update_roadmap --

#[test]
fn update_phase_empty_body_refused_when_existing_nonempty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            body: Some("Existing body."),
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set(String::new()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::BodyClobberRefused))
    ));
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.body, "Existing body.\n");
}

#[test]
fn update_phase_empty_body_allowed_when_existing_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set(String::new()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert!(updated.body.is_empty());
}

#[test]
fn update_phase_empty_body_allowed_with_flag() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            body: Some("Existing body."),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Clear,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert!(updated.body.is_empty());
}

#[test]
fn update_roadmap_empty_body_refused_when_existing_nonempty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Existing body."),
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Set(String::new()),
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::BodyClobberRefused))
    ));
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.body, "Existing body.\n");
}

#[test]
fn update_roadmap_empty_body_allowed_with_flag() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Existing body."),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Clear,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert!(updated.body.is_empty());
}

// -- next_actionable tests --

use rdm_ext_roadmaps::ops::next::{NextActionable, ParkedPhase, next_actionable};

/// Creates `count` phases in a roadmap, returning nothing. Phases are numbered
/// 1..=count with stems `phase-N-pN`.
fn make_phases(store: &mut MemoryStore, roadmap: &str, count: u32) {
    for n in 1..=count {
        rdm_ext_roadmaps::ops::phase::create_phase(
            kinds(),
            store,
            rdm_ext_roadmaps::ops::phase::CreatePhase {
                project: "fbm",
                roadmap,
                slug: &format!("p{n}"),
                title: &format!("Phase {n}"),
                number: Some(n),
                ..Default::default()
            },
        )
        .unwrap();
    }
}

fn set_status(store: &mut MemoryStore, roadmap: &str, stem: &str, status: PhaseStatus) {
    rdm_ext_roadmaps::ops::phase::update_phase(
        store,
        "fbm",
        roadmap,
        stem,
        Some(status),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
}

/// The entry of a parked phase that [`make_phases`] made.
fn parked_phase(number: u32, blocked_reason: Option<&str>) -> ParkedPhase {
    ParkedPhase {
        number,
        stem: format!("p{number}"),
        blocked_reason: blocked_reason.map(str::to_string),
    }
}

/// Parks a phase with a reason.
fn park(store: &mut MemoryStore, roadmap: &str, stem: &str, reason: &str) {
    let mut phase = rdm_ext_roadmaps::io::load_phase(store, "fbm", roadmap, stem).unwrap();
    phase.frontmatter.status = PhaseStatus::Blocked;
    phase.frontmatter.blocked_reason = Some(reason.to_string());
    rdm_ext_roadmaps::io::write_phase(store, "fbm", roadmap, stem, &phase).unwrap();
}

#[test]
fn next_actionable_fresh_roadmap_returns_phase_one() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 3);
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => {
            assert_eq!(p.number, 1);
            assert_eq!(p.stem, "p1");
            assert_eq!(p.status, PhaseStatus::NotStarted);
            assert_eq!(p.roadmap, "two-way");
        }
        other => panic!("expected Phase, got {other:?}"),
    }
}

#[test]
fn next_actionable_in_progress_outranks_later_not_started() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 3);
    set_status(&mut store, "two-way", "p1", PhaseStatus::Done);
    set_status(&mut store, "two-way", "p2", PhaseStatus::InProgress);
    // phase 3 left not-started
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => {
            assert_eq!(p.number, 2);
            assert_eq!(p.stem, "p2");
            assert_eq!(p.status, PhaseStatus::InProgress);
        }
        other => panic!("expected Phase 2, got {other:?}"),
    }
}

#[test]
fn next_actionable_all_terminal_returns_nothing() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 2);
    set_status(&mut store, "two-way", "p1", PhaseStatus::Done);
    set_status(&mut store, "two-way", "p2", PhaseStatus::WontFix);
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    assert_eq!(result, NextActionable::Nothing);
}

#[test]
fn next_actionable_stops_when_only_parked_phases_are_left() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 4);
    set_status(&mut store, "two-way", "p1", PhaseStatus::NeedsReview);
    set_status(&mut store, "two-way", "p2", PhaseStatus::Blocked);
    set_status(&mut store, "two-way", "p3", PhaseStatus::Reviewed);
    set_status(&mut store, "two-way", "p4", PhaseStatus::Blocked);
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    assert_eq!(
        result,
        NextActionable::StoppedAtParkedPhase {
            parked: vec![parked_phase(2, None), parked_phase(4, None)]
        }
    );
}

#[test]
fn next_actionable_stops_at_the_parked_phases_before_the_next_one() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 5);
    park(&mut store, "two-way", "p1", "[code] two tests fail");
    set_status(&mut store, "two-way", "p2", PhaseStatus::Reviewed);
    set_status(&mut store, "two-way", "p3", PhaseStatus::Blocked);
    set_status(&mut store, "two-way", "p5", PhaseStatus::Blocked);

    assert_eq!(
        next_actionable(&store, "fbm", "two-way").unwrap(),
        NextActionable::StoppedAtParkedPhase {
            parked: vec![
                parked_phase(1, Some("[code] two tests fail")),
                parked_phase(3, None),
            ]
        }
    );
}

#[test]
fn next_actionable_goes_on_once_the_parked_phase_is_dealt_with() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 2);
    park(&mut store, "two-way", "p1", "[code] two tests fail");

    set_status(&mut store, "two-way", "p1", PhaseStatus::WontFix);
    match next_actionable(&store, "fbm", "two-way").unwrap() {
        NextActionable::Phase(p) => assert_eq!(p.number, 2),
        other => panic!("expected Phase 2, got {other:?}"),
    }

    // Resumed: the reason is still recorded, but the phase is not parked.
    set_status(&mut store, "two-way", "p1", PhaseStatus::InProgress);
    let resumed = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "p1").unwrap();
    assert!(resumed.frontmatter.blocked_reason.is_some());
    match next_actionable(&store, "fbm", "two-way").unwrap() {
        NextActionable::Phase(p) => assert_eq!(p.number, 1),
        other => panic!("expected Phase 1, got {other:?}"),
    }
}

#[test]
fn next_actionable_ignores_a_parked_phase_after_the_next_one() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 3);
    set_status(&mut store, "two-way", "p1", PhaseStatus::Done);
    set_status(&mut store, "two-way", "p3", PhaseStatus::Blocked);

    match next_actionable(&store, "fbm", "two-way").unwrap() {
        NextActionable::Phase(p) => assert_eq!(p.number, 2),
        other => panic!("expected Phase 2, got {other:?}"),
    }
}

/// Makes `two-way` depend on a new roadmap `dep` with one phase.
fn depend_on_open_roadmap(store: &mut MemoryStore) {
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "dep",
            title: "Dep",
            ..Default::default()
        },
    )
    .unwrap();
    make_phases(store, "dep", 1);
    rdm_ext_roadmaps::ops::roadmap::add_dependency(store, "fbm", "two-way", "dep").unwrap();
}

#[test]
fn next_actionable_names_a_parked_phase_before_an_unmet_dependency() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 2);
    depend_on_open_roadmap(&mut store);
    set_status(&mut store, "two-way", "p1", PhaseStatus::Blocked);

    assert_eq!(
        next_actionable(&store, "fbm", "two-way").unwrap(),
        NextActionable::StoppedAtParkedPhase {
            parked: vec![parked_phase(1, None)]
        }
    );

    set_status(&mut store, "two-way", "p1", PhaseStatus::InProgress);
    assert_eq!(
        next_actionable(&store, "fbm", "two-way").unwrap(),
        NextActionable::BlockedOnDependencies {
            unmet: vec!["dep".to_string()]
        }
    );
}

#[test]
fn next_actionable_dependency_with_a_parked_phase_is_unmet() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 1);
    depend_on_open_roadmap(&mut store);
    set_status(&mut store, "dep", "p1", PhaseStatus::Blocked);

    assert_eq!(
        next_actionable(&store, "fbm", "two-way").unwrap(),
        NextActionable::BlockedOnDependencies {
            unmet: vec!["dep".to_string()]
        }
    );
}

#[test]
fn next_actionable_reviewed_phase_is_skipped_for_later_not_started() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 2);
    set_status(&mut store, "two-way", "p1", PhaseStatus::Reviewed);
    // phase 2 left not-started: a reviewed phase must not outrank it.
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => {
            assert_eq!(p.number, 2);
            assert_eq!(p.status, PhaseStatus::NotStarted);
        }
        other => panic!("expected Phase 2, got {other:?}"),
    }
}

#[test]
fn next_actionable_unmet_dependency_blocks() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 1);
    // A dependency roadmap with an open (not-started) phase.
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "dep",
            title: "Dep",
            ..Default::default()
        },
    )
    .unwrap();
    make_phases(&mut store, "dep", 1);
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "two-way", "dep").unwrap();

    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    assert_eq!(
        result,
        NextActionable::BlockedOnDependencies {
            unmet: vec!["dep".to_string()]
        }
    );
}

#[test]
fn next_actionable_missing_dependency_roadmap_is_unmet() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 1);
    // Point at a dependency roadmap that does not exist, by writing the
    // dependency directly (add_dependency would reject a missing target).
    let mut doc = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    doc.frontmatter.dependencies = Some(vec!["ghost".to_string()]);
    rdm_ext_roadmaps::io::write_roadmap(&mut store, "fbm", "two-way", &doc).unwrap();

    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    assert_eq!(
        result,
        NextActionable::BlockedOnDependencies {
            unmet: vec!["ghost".to_string()]
        }
    );
}

#[test]
fn next_actionable_met_dependency_proceeds() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 1);
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "dep",
            title: "Dep",
            ..Default::default()
        },
    )
    .unwrap();
    make_phases(&mut store, "dep", 1);
    set_status(&mut store, "dep", "p1", PhaseStatus::Done);
    rdm_ext_roadmaps::ops::roadmap::add_dependency(&mut store, "fbm", "two-way", "dep").unwrap();

    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => assert_eq!(p.number, 1),
        other => panic!("expected Phase, got {other:?}"),
    }
}

#[test]
fn next_actionable_unknown_roadmap_errors() {
    let store = setup_with_roadmap();
    let result = next_actionable(&store, "fbm", "does-not-exist");
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn next_actionable_carries_difficulty_and_model() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 1);
    rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "p1",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Large),
    )
    .unwrap();
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => {
            assert_eq!(p.difficulty, Some(Difficulty::Hard));
            assert_eq!(p.model, Some(ModelTier::Large));
        }
        other => panic!("expected Phase, got {other:?}"),
    }
}

// -- Consolidated single-write create/update-with-estimate entry points --

#[test]
fn create_phase_with_estimate_applies_estimate_in_one_op() {
    let mut store = setup_with_roadmap();
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core Valuation",
            number: None,
            body: Some("Body text."),
            tags: Some(vec!["audit".to_string()]),
            difficulty: rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
            ..Default::default()
        },
    )
    .unwrap();

    // Estimate applied (Hard → Large via auto-derive) alongside the base fields.
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Large));
    assert_eq!(doc.frontmatter.status, PhaseStatus::NotStarted);
    assert_eq!(doc.frontmatter.title, "Core Valuation");
    assert_eq!(doc.frontmatter.tags, Some(vec!["audit".to_string()]));
    assert_eq!(doc.body, "Body text.");

    // Persisted to disk in the same op, not just returned.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Large));
    assert_eq!(loaded.frontmatter.status, PhaseStatus::NotStarted);
}

#[test]
fn create_phase_with_estimate_explicit_model_wins_over_derive() {
    let mut store = setup_with_roadmap();
    // Hard would derive Large, but an explicit Small wins.
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: None,
            body: None,
            tags: None,
            difficulty: rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
            model: rdm_core::ops::ModelTierUpdate::Set(ModelTier::Small),
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Small));
}

#[test]
fn create_phase_with_estimate_keep_keep_matches_plain_create() {
    let mut store = setup_with_roadmap();
    let doc = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core Valuation",
            number: None,
            body: Some("Body text."),
            tags: Some(vec!["audit".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();

    // Behaviorally identical to plain create_phase: no estimate recorded.
    assert_eq!(doc.frontmatter.difficulty, None);
    assert_eq!(doc.frontmatter.model, None);
    assert_eq!(doc.frontmatter.status, PhaseStatus::NotStarted);
    assert_eq!(doc.frontmatter.title, "Core Valuation");
    assert_eq!(doc.frontmatter.tags, Some(vec!["audit".to_string()]));
    assert_eq!(doc.body, "Body text.");
}

#[test]
fn update_phase_with_estimate_applies_status_review_and_estimate_in_one_op() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_ext_roadmaps::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::NeedsReview),
        rdm_core::ops::TagsUpdate::Set(vec!["reviewed".to_string()]),
        rdm_core::ops::BodyUpdate::Set("Updated body.".to_string()),
        None,
        Some("abc123".to_string()),
        Some("roadmap/two-way".to_string()),
        None,
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // Status + review stamp (from update_phase logic).
    assert_eq!(doc.frontmatter.status, PhaseStatus::NeedsReview);
    assert_eq!(doc.frontmatter.review_sha, Some("abc123".to_string()));
    assert_eq!(
        doc.frontmatter.review_branch,
        Some("roadmap/two-way".to_string())
    );
    // NeedsReview is non-terminal: completed/commit cleared, matching update_phase.
    assert_eq!(doc.frontmatter.completed, None);
    assert_eq!(doc.frontmatter.commit, None);
    // Tags + body applied.
    assert_eq!(doc.frontmatter.tags, Some(vec!["reviewed".to_string()]));
    assert_eq!(doc.body, "Updated body.");
    // Estimate applied in the same op (Hard → Large via auto-derive).
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Large));

    // Persisted, not just returned.
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.status, PhaseStatus::NeedsReview);
    assert_eq!(loaded.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Large));
    assert_eq!(loaded.frontmatter.review_sha, Some("abc123".to_string()));
}

#[test]
fn update_phase_with_estimate_keep_keep_matches_plain_update() {
    // Two identical phases; apply plain update_phase to one and
    // update_phase_with_estimate(Keep, Keep, rdm_core::ops::TitleUpdate::Keep) to the other with the same args.
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "svc",
            title: "Service",
            ..Default::default()
        },
    )
    .unwrap();

    let plain = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Set(vec!["x".to_string()]),
        rdm_core::ops::BodyUpdate::Set("Body.".to_string()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    let consolidated = rdm_ext_roadmaps::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "svc",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Set(vec!["x".to_string()]),
        rdm_core::ops::BodyUpdate::Set("Body.".to_string()),
        None,
        None,
        None,
        None,
        rdm_core::ops::DifficultyUpdate::Keep,
        rdm_core::ops::ModelTierUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // Same status/tags/body/estimate outcome (modulo phase number/title/stem).
    assert_eq!(consolidated.frontmatter.status, plain.frontmatter.status);
    assert_eq!(consolidated.frontmatter.tags, plain.frontmatter.tags);
    assert_eq!(consolidated.body, plain.body);
    assert_eq!(
        consolidated.frontmatter.difficulty,
        plain.frontmatter.difficulty
    );
    assert_eq!(consolidated.frontmatter.model, plain.frontmatter.model);
    assert_eq!(
        consolidated.frontmatter.completed,
        plain.frontmatter.completed
    );
    assert_eq!(consolidated.frontmatter.commit, plain.frontmatter.commit);
}

/// A [`Store`] wrapper that records every `write` path, so tests can assert the
/// number of writes a single op performs. Delegates all other behavior to an
/// inner [`MemoryStore`].
struct CountingStore {
    inner: MemoryStore,
    writes: Vec<String>,
}

impl CountingStore {
    fn new(inner: MemoryStore) -> Self {
        Self {
            inner,
            writes: Vec::new(),
        }
    }

    /// Number of `write` calls recorded for paths whose string contains
    /// `needle`.
    fn writes_matching(&self, needle: &str) -> usize {
        self.writes.iter().filter(|p| p.contains(needle)).count()
    }
}

impl Store for CountingStore {
    fn read(&self, path: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<String> {
        self.inner.read(path)
    }

    fn exists(&self, path: &rdm_kernel::store::RelPath) -> bool {
        self.inner.exists(path)
    }

    fn list(
        &self,
        path: &rdm_kernel::store::RelPath,
    ) -> rdm_kernel::Result<Vec<rdm_kernel::store::DirEntry>> {
        self.inner.list(path)
    }

    fn write(
        &mut self,
        path: &rdm_kernel::store::RelPath,
        content: String,
    ) -> rdm_kernel::Result<()> {
        self.writes.push(path.as_str().to_string());
        self.inner.write(path, content)
    }

    fn delete(&mut self, path: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<()> {
        self.inner.delete(path)
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.inner.commit()
    }

    fn discard(&mut self) {
        self.inner.discard();
    }
}

#[test]
fn update_phase_with_estimate_writes_phase_file_exactly_once() {
    let mut store = CountingStore::new(setup_with_roadmap());
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Reset the write log so we only measure the update-with-estimate op.
    store.writes.clear();

    rdm_ext_roadmaps::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // Exactly ONE write to the phase file — the whole point of the consolidation
    // (the old two-op composition wrote it twice: update_phase + set_phase_estimate).
    assert_eq!(
        store.writes_matching("core"),
        1,
        "update_phase_with_estimate must write the phase file exactly once; writes: {:?}",
        store.writes
    );
}

#[test]
fn conditional_estimate_checks_entire_snapshot_and_unset_fields_before_writing() {
    use rdm_ext_roadmaps::ops::phase::{apply_unset_phase_estimate, phase_estimate_snapshot};
    for change in ["body", "tags", "title", "difficulty", "model", "review_sha"] {
        let mut store = CountingStore::new(setup_with_roadmap());
        let original = rdm_ext_roadmaps::ops::phase::create_phase(
            kinds(),
            &mut store,
            rdm_ext_roadmaps::ops::phase::CreatePhase {
                project: "fbm",
                roadmap: "two-way",
                slug: "core",
                title: "Core",
                body: Some("Original body"),
                tags: Some(vec!["keep".into()]),
                ..Default::default()
            },
        )
        .unwrap();
        let token = phase_estimate_snapshot(&original).unwrap();
        let mut changed = original.clone();
        match change {
            "body" => changed.body = "Concurrent body".into(),
            "tags" => changed.frontmatter.tags = Some(vec!["concurrent".into()]),
            "title" => changed.frontmatter.title = "Concurrent title".into(),
            "difficulty" => changed.frontmatter.difficulty = Some(Difficulty::Hard),
            "model" => changed.frontmatter.model = Some(ModelTier::Large),
            "review_sha" => changed.frontmatter.review_sha = Some("concurrent".into()),
            _ => unreachable!(),
        }
        rdm_ext_roadmaps::io::write_phase(&mut store, "fbm", "two-way", "core", &changed).unwrap();
        let changed = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
        store.writes.clear();
        let result = apply_unset_phase_estimate(
            &mut store,
            "fbm",
            "two-way",
            "core",
            &token,
            Difficulty::Easy,
            rdm_core::ops::BodyUpdate::Set("Stale body".into()),
        );
        assert!(
            matches!(result, Err(Error::PhaseEstimateConflict(_))),
            "{change}"
        );
        assert!(
            store.writes.is_empty(),
            "{change} must be rejected before write"
        );
        assert_eq!(
            rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap(),
            changed
        );
        if matches!(change, "difficulty" | "model") {
            let fresh = phase_estimate_snapshot(&changed).unwrap();
            assert!(matches!(
                apply_unset_phase_estimate(
                    &mut store,
                    "fbm",
                    "two-way",
                    "core",
                    &fresh,
                    Difficulty::Easy,
                    rdm_core::ops::BodyUpdate::Keep
                ),
                Err(Error::PhaseEstimateConflict(_))
            ));
            assert!(store.writes.is_empty());
        }
    }
}

#[test]
fn conditional_estimate_preserves_metadata_and_writes_once() {
    use rdm_ext_roadmaps::ops::phase::{apply_unset_phase_estimate, phase_estimate_snapshot};
    let mut store = CountingStore::new(setup_with_roadmap());
    let original = rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            tags: Some(vec!["keep".into()]),
            body: Some("Original body"),
            ..Default::default()
        },
    )
    .unwrap();
    let token = phase_estimate_snapshot(&original).unwrap();
    store.writes.clear();
    let updated = apply_unset_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        &token,
        Difficulty::Easy,
        rdm_core::ops::BodyUpdate::Set("Original body\nEstimate note".into()),
    )
    .unwrap();
    assert_eq!(updated.frontmatter.tags, original.frontmatter.tags);
    assert_eq!(updated.frontmatter.status, original.frontmatter.status);
    assert_eq!(updated.frontmatter.difficulty, Some(Difficulty::Easy));
    assert_eq!(
        updated.frontmatter.model,
        Some(Difficulty::Easy.model_tier())
    );
    assert_eq!(updated.body, "Original body\nEstimate note");
    assert_eq!(store.writes_matching("core"), 1);
}

// -- Title rename on update (Phase 5) --

#[test]
fn update_roadmap_title_updates_in_place() {
    let mut store = setup_with_roadmap();
    let updated = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Set("Renamed Roadmap".to_string()),
    )
    .unwrap();
    assert_eq!(updated.frontmatter.title, "Renamed Roadmap");
    // Slug (identity) is unchanged and the file still loads at the same path.
    assert_eq!(updated.frontmatter.roadmap, "two-way");
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter.title, "Renamed Roadmap");
    assert_eq!(loaded.frontmatter.roadmap, "two-way");
}

#[test]
fn update_roadmap_title_empty_rejected_leaves_title_untouched() {
    let mut store = setup_with_roadmap();
    let err = rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Set("   ".to_string()),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Core(CoreError::EmptyTitle)));
    // Hard reject: the on-disk title is untouched.
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter.title, "Two-Way Players");
}

#[test]
fn update_roadmap_keep_title_preserves_existing() {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Set("New body.\n".to_string()),
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter.title, "Two-Way Players");
}

fn setup_with_phase() -> MemoryStore {
    let mut store = setup_with_roadmap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core Valuation",
            number: Some(3),
            ..Default::default()
        },
    )
    .unwrap();
    store
}

#[test]
fn update_phase_title_updates_in_place() {
    let mut store = setup_with_phase();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Set("Renamed Phase".to_string()),
    )
    .unwrap();
    assert_eq!(updated.frontmatter.title, "Renamed Phase");
    // Stem and number (identity) are unchanged.
    assert_eq!(updated.frontmatter.phase, 3);
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.title, "Renamed Phase");
    assert_eq!(loaded.frontmatter.phase, 3);
}

#[test]
fn update_phase_title_empty_rejected_leaves_title_untouched() {
    let mut store = setup_with_phase();
    let err = rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Set(String::new()),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Core(CoreError::EmptyTitle)));
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.title, "Core Valuation");
}

#[test]
fn update_phase_keep_title_preserves_existing() {
    let mut store = setup_with_phase();
    rdm_ext_roadmaps::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "core",
        Some(rdm_ext_roadmaps::model::PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let loaded = rdm_ext_roadmaps::io::load_phase(&store, "fbm", "two-way", "core").unwrap();
    assert_eq!(loaded.frontmatter.title, "Core Valuation");
    assert_eq!(loaded.frontmatter.phase, 3);
}

#[test]
fn update_phase_with_estimate_title_updates_in_place() {
    let mut store = setup_with_phase();
    let updated = rdm_ext_roadmaps::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::DifficultyUpdate::Keep,
        rdm_core::ops::ModelTierUpdate::Keep,
        rdm_core::ops::TitleUpdate::Set("Estimate Renamed".to_string()),
    )
    .unwrap();
    assert_eq!(updated.frontmatter.title, "Estimate Renamed");
    assert_eq!(updated.frontmatter.phase, 3);
}

/// A roadmap with one phase per phase status and one task per task status,
/// each named after its status.
fn seed_every_status() -> MemoryStore {
    let mut store = setup_with_roadmap();
    let phase_statuses = [
        PhaseStatus::NotStarted,
        PhaseStatus::InProgress,
        PhaseStatus::NeedsReview,
        PhaseStatus::Reviewed,
        PhaseStatus::Done,
        PhaseStatus::Blocked,
        PhaseStatus::WontFix,
    ];
    for (i, status) in phase_statuses.iter().enumerate() {
        let slug = status.to_string();
        let doc = rdm_ext_roadmaps::ops::phase::create_phase(
            kinds(),
            &mut store,
            rdm_ext_roadmaps::ops::phase::CreatePhase {
                project: "fbm",
                roadmap: "two-way",
                slug: &slug,
                title: &slug,
                number: Some(i as u32 + 1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(doc.frontmatter.phase, i as u32 + 1);
        rdm_ext_roadmaps::ops::phase::update_phase(
            &mut store,
            "fbm",
            "two-way",
            &slug,
            Some(*status),
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
        .unwrap();
    }
    // A second roadmap with no active phase.
    rdm_ext_roadmaps::ops::roadmap::create_roadmap(
        &mut store,
        rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "idle",
            title: "Idle",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "idle",
            slug: "later",
            title: "Later",
            ..Default::default()
        },
    )
    .unwrap();
    for status in [
        TaskStatus::Open,
        TaskStatus::InProgress,
        TaskStatus::NeedsReview,
        TaskStatus::Reviewed,
        TaskStatus::Done,
        TaskStatus::Blocked,
        TaskStatus::WontFix,
    ] {
        let slug = format!("task-{status}");
        seed_task(&mut store, "fbm", &slug, &slug, status);
    }
    store
}

#[test]
fn filter_phases_active_keeps_exactly_the_active_work_group() {
    let store = seed_every_status();
    let all = rdm_ext_roadmaps::io::list_phases(&store, "fbm", "two-way").unwrap();
    let expected: Vec<String> = all
        .iter()
        .filter(|(_, d)| rdm_ext_roadmaps::ops::phase::is_active(d.frontmatter.status))
        .map(|(stem, _)| stem.clone())
        .collect();
    assert_eq!(expected.len(), 3);
    let kept: Vec<String> = rdm_ext_roadmaps::ops::phase::filter_phases(
        all.clone(),
        &rdm_ext_roadmaps::ops::phase::PhaseFilter { active: true },
    )
    .into_iter()
    .map(|(stem, _)| stem)
    .collect();
    assert_eq!(kept, expected);
    let every = rdm_ext_roadmaps::ops::phase::filter_phases(
        all.clone(),
        &rdm_ext_roadmaps::ops::phase::PhaseFilter::default(),
    );
    assert_eq!(every.len(), all.len());
}

/// Every task in `fbm` as a tree leaf, unfiltered.
fn every_task_leaf(store: &MemoryStore) -> Vec<rdm_extkit::items::TaskLeaf> {
    rdm_ext_tasks::io::list_tasks(store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(slug, doc)| rdm_extkit::items::TaskLeaf {
            slug,
            status: doc.frontmatter.status.to_string(),
        })
        .collect()
}

#[test]
fn build_tree_default_keeps_everything_and_carries_refs() {
    use rdm_ext_roadmaps::tree::{TreeFilter, TreeNodeKind, build_tree};
    let store = seed_every_status();
    let leaves = every_task_leaf(&store);
    let tree = build_tree(&store, "fbm", &TreeFilter::default(), &leaves).unwrap();
    assert_eq!(tree.item_ref, None);
    let roadmaps: Vec<_> = tree
        .children
        .iter()
        .filter(|n| n.kind == TreeNodeKind::Roadmap)
        .collect();
    assert_eq!(roadmaps.len(), 2);
    let two_way = roadmaps.iter().find(|n| n.name == "two-way").unwrap();
    assert_eq!(two_way.item_ref.as_deref(), Some("two-way"));
    assert_eq!(two_way.review_ref.as_deref(), Some("roadmap/two-way"));
    assert_eq!(two_way.children.len(), 7);
    let phase = &two_way.children[0];
    assert_eq!(
        phase.item_ref.as_deref(),
        Some(format!("two-way/{}", phase.name).as_str())
    );
    assert_eq!(
        phase.review_ref.as_deref(),
        Some(format!("phase/two-way/{}", phase.name).as_str())
    );
    let tasks: Vec<_> = tree
        .children
        .iter()
        .filter(|n| n.kind == TreeNodeKind::Task)
        .collect();
    assert_eq!(tasks.len(), 7);
    assert_eq!(
        tasks[0].item_ref.as_deref(),
        Some(format!("task/{}", tasks[0].name).as_str())
    );
}

#[test]
fn build_tree_active_keeps_active_phases_and_the_given_task_leaves() {
    use rdm_ext_roadmaps::tree::{TreeFilter, TreeNodeKind, build_tree};
    let store = seed_every_status();
    // The caller narrows the task leaves; the tree keeps exactly those.
    let leaves: Vec<_> = every_task_leaf(&store).into_iter().take(2).collect();
    let tree = build_tree(&store, "fbm", &TreeFilter { active: true }, &leaves).unwrap();
    let roadmaps: Vec<_> = tree
        .children
        .iter()
        .filter(|n| n.kind == TreeNodeKind::Roadmap)
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(
        roadmaps,
        ["two-way"],
        "a roadmap with no active phase is dropped"
    );

    let active_phase =
        |s: &str| rdm_ext_roadmaps::ops::phase::is_active(s.parse::<PhaseStatus>().unwrap());
    let two_way = &tree.children[0];
    assert_eq!(two_way.children.len(), 3);
    assert!(
        two_way
            .children
            .iter()
            .all(|p| active_phase(p.status.as_deref().unwrap()))
    );
    let tasks: Vec<_> = tree
        .children
        .iter()
        .filter(|n| n.kind == TreeNodeKind::Task)
        .map(|n| (n.name.clone(), n.status.clone().unwrap()))
        .collect();
    let expected: Vec<_> = leaves
        .iter()
        .map(|leaf| (leaf.slug.clone(), leaf.status.clone()))
        .collect();
    assert_eq!(tasks, expected);
}

// -- a roadmap and a phase written and loaded back --

#[test]
fn write_and_load_roadmap() {
    let mut store = MemoryStore::new();
    let doc = Document {
        frontmatter: Roadmap {
            project: "fbm".to_string(),
            roadmap: "two-way-players".to_string(),
            title: "Two-Way Player Identity".to_string(),
            phases: vec![
                "phase-1-core-valuation".to_string(),
                "phase-2-keeper-service".to_string(),
            ],
            dependencies: Some(vec!["keeper-surplus-value".to_string()]),
            priority: None,
            tags: None,
        },
        body: "Summary here.\n".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_roadmaps::io::write_roadmap(&mut store, "fbm", "two-way-players", &doc).unwrap();
    let loaded = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "two-way-players").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn write_and_load_phase() {
    let mut store = MemoryStore::new();
    let doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: "Core valuation layer".to_string(),
            status: PhaseStatus::Done,
            tags: None,
            completed: Some(jiff::civil::date(2026, 3, 13)),
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: None,
            model: None,
            blocked_reason: None,
            gate_override: None,
        },
        body: "## Steps\n\n1. Do things.\n".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_roadmaps::io::write_phase(
        &mut store,
        "fbm",
        "two-way-players",
        "phase-1-core-valuation",
        &doc,
    )
    .unwrap();
    let loaded = rdm_ext_roadmaps::io::load_phase(
        &store,
        "fbm",
        "two-way-players",
        "phase-1-core-valuation",
    )
    .unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn load_roadmap_not_found() {
    let store = MemoryStore::new();
    let result = rdm_ext_roadmaps::io::load_roadmap(&store, "fbm", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

/// `roadmap.list` and `roadmap.show` report each roadmap's status, computed
/// from its phases.
#[test]
fn roadmap_list_and_show_report_the_computed_status() {
    use serde_json::{Value, json};
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    store.commit().unwrap();
    let context = rdm_host::CallContext::new(None);
    let mut call = |op: &str, input: Value| -> Value {
        rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .build()
            .call(rdm_host::Ports::new(&mut store, &context), op, input)
            .unwrap_or_else(|err| panic!("{op}: {err}"))
            .output
    };
    for slug in ["empty", "started", "finished"] {
        call(
            "roadmap.create",
            json!({ "project": "fbm", "slug": slug, "title": slug }),
        );
    }
    for (roadmap, slug) in [("started", "a"), ("started", "b"), ("finished", "a")] {
        call(
            "phase.create",
            json!({ "project": "fbm", "roadmap": roadmap, "slug": slug, "title": slug }),
        );
    }
    call(
        "phase.update",
        json!({ "project": "fbm", "roadmap": "started", "stem": "1", "status": "done" }),
    );
    call(
        "phase.update",
        json!({ "project": "fbm", "roadmap": "finished", "stem": "1", "status": "done" }),
    );

    let listed = call("roadmap.list", json!({ "project": "fbm" }));
    let status_of = |slug: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["slug"] == slug)
            .map(|r| r["status"].clone())
    };
    assert_eq!(status_of("empty"), Some(json!("not-started")), "{listed}");
    assert_eq!(status_of("started"), Some(json!("in-progress")), "{listed}");
    assert_eq!(status_of("finished"), Some(json!("done")), "{listed}");
    let shown = call(
        "roadmap.show",
        json!({ "project": "fbm", "slug": "started" }),
    );
    assert_eq!(shown["status"], "in-progress", "{shown}");
}
