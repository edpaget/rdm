use chrono::NaiveDate;
use rdm_core::config::Config;
use rdm_core::document::Document;
use rdm_core::error::Error;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::*;
use rdm_core::store::{MemoryStore, Store, VersionedStore};

fn make_store() -> MemoryStore {
    MemoryStore::new()
}

/// A path an old `rdm index` (now removed) used to write, spelled here rather
/// than built by a `paths::` helper since rdm has no generated-path builders.
/// Used only to assert that nothing writes it any more.
fn index_md() -> rdm_core::store::RelPath {
    rdm_core::store::RelPath::new("INDEX.md").unwrap()
}

/// A project's index path, spelled here for the same reason as [`index_md`].
fn project_index_md(project: &str) -> rdm_core::store::RelPath {
    rdm_core::store::RelPath::new(&format!("projects/{project}/INDEX.md")).unwrap()
}

// -- Write + Load round-trip tests --

#[test]
fn write_and_load_roadmap() {
    let mut store = make_store();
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
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_roadmap(&mut store, "fbm", "two-way-players", &doc).unwrap();
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way-players").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn write_and_load_phase() {
    let mut store = make_store();
    let doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: "Core valuation layer".to_string(),
            status: PhaseStatus::Done,
            tags: None,
            completed: Some(NaiveDate::from_ymd_opt(2026, 3, 13).unwrap()),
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
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_phase(
        &mut store,
        "fbm",
        "two-way-players",
        "phase-1-core-valuation",
        &doc,
    )
    .unwrap();
    let loaded =
        rdm_core::io::load_phase(&store, "fbm", "two-way-players", "phase-1-core-valuation")
            .unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn write_and_load_task() {
    let mut store = make_store();
    let doc = Document {
        frontmatter: Task {
            project: "fbm".to_string(),
            title: "Fix barrel column".to_string(),
            status: TaskStatus::Open,
            priority: Priority::High,
            created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
            tags: Some(vec!["data".to_string()]),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Details.\n".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(&mut store, "fbm", "fix-barrel-nulls", &doc).unwrap();
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-barrel-nulls").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn load_project_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();
    let doc = rdm_core::io::load_project(&store, "fbm").unwrap();
    assert_eq!(doc.frontmatter.name, "fbm");
    assert_eq!(doc.frontmatter.title, "Fantasy Baseball Manager");
}

#[test]
fn load_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::io::load_project(&store, "nonexistent");
    assert!(matches!(result, Err(Error::ProjectNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn load_roadmap_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_roadmap(&store, "fbm", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn load_task_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_task(&store, "fbm", "does-not-exist");
    assert!(matches!(result, Err(Error::TaskNotFound(ref s)) if s == "does-not-exist"));
}

// -- Init tests --

#[test]
fn init_creates_structure() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();

    assert!(store.exists(&rdm_core::paths::config_path()));
    assert!(
        !store.exists(&index_md()),
        "init must not seed a generated INDEX.md — nothing maintains it"
    );

    // Config should be parseable
    let toml_str = store.read(&rdm_core::paths::config_path()).unwrap();
    Config::from_toml(&toml_str).unwrap();
}

#[test]
fn load_config_after_init() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let config = rdm_core::io::load_config(&store).unwrap();
    assert_eq!(config.default_project, None);
}

#[test]
fn load_config_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_config(&store);
    assert!(matches!(result, Err(Error::ConfigNotFound)));
}

// -- Project tests --

#[test]
fn create_project_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();

    // Verify project file exists by loading it
    let doc = rdm_core::io::load_project(&store, "fbm").unwrap();
    assert_eq!(doc.frontmatter.name, "fbm");
}

#[test]
fn create_project_duplicate() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();
    let result = rdm_core::ops::project::create_project(&mut store, "fbm", "Duplicate");
    assert!(matches!(result, Err(Error::DuplicateSlug(ref s)) if s == "fbm"));
}

#[test]
fn list_projects_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    assert_eq!(
        rdm_core::ops::project::list_projects(&store).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn list_projects_sorted() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "zzz", "Last").unwrap();
    rdm_core::ops::project::create_project(&mut store, "aaa", "First").unwrap();
    rdm_core::ops::project::create_project(&mut store, "mmm", "Middle").unwrap();
    let projects = rdm_core::ops::project::list_projects(&store).unwrap();
    assert_eq!(projects, vec!["aaa", "mmm", "zzz"]);
}

// -- Roadmap tests --

#[test]
fn create_roadmap_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let doc = rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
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
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

#[test]
fn create_roadmap_with_body() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let body = "# Description\n\nA roadmap for two-way players.\n";
    let doc = rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            body: Some(body),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.body, body);

    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.body, body);
}

#[test]
fn create_roadmap_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "nope",
            slug: "slug",
            title: "Title",
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ProjectNotFound(_))));
}

#[test]
fn create_roadmap_duplicate() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Dup",
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::DuplicateSlug(_))));
}

#[test]
fn update_roadmap_body_replaces_existing() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Original.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::roadmap::update_roadmap(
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

    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.body, "Replaced.\n");
}

#[test]
fn update_roadmap_none_body_preserves_existing() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Keep this.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::roadmap::update_roadmap(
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
    let result = rdm_core::ops::roadmap::update_roadmap(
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "zzz-road",
            title: "Z",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "aaa-road",
            title: "A",
            ..Default::default()
        },
    )
    .unwrap();
    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    assert_eq!(roadmaps.len(), 2);
    assert_eq!(roadmaps[0].frontmatter.roadmap, "aaa-road");
    assert_eq!(roadmaps[1].frontmatter.roadmap, "zzz-road");
}

#[test]
fn list_roadmaps_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    assert!(roadmaps.is_empty());
}

#[test]
fn list_roadmaps_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::ops::roadmap::list_roadmaps(&store, "nope", None, None);
    assert!(matches!(result, Err(Error::ProjectNotFound(_))));
}

#[test]
fn create_roadmap_with_priority() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    let doc = rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    let doc = rdm_core::ops::roadmap::update_roadmap(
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
    let doc = rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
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
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "tagged").unwrap();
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: None,
            tags: Some(vec!["old".to_string()]),
        },
    )
    .unwrap();
    let doc = rdm_core::ops::roadmap::update_roadmap(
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: None,
            tags: Some(vec!["keep-me".to_string()]),
        },
    )
    .unwrap();
    let doc = rdm_core::ops::roadmap::update_roadmap(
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    let doc = rdm_core::ops::roadmap::update_roadmap(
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "low-pri",
            title: "Low",
            body: None,
            priority: Some(rdm_core::model::Priority::Low),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "high-pri",
            title: "High",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "no-pri",
            title: "None",
            ..Default::default()
        },
    )
    .unwrap();
    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(
        &store,
        "fbm",
        Some(rdm_core::model::RoadmapSort::Priority),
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            body: None,
            priority: Some(rdm_core::model::Priority::High),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            body: None,
            priority: Some(rdm_core::model::Priority::Low),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();
    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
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
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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

    let doc2 = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let roadmap = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(
        roadmap.frontmatter.phases,
        vec!["phase-1-core", "phase-2-service"]
    );
}

#[test]
fn create_phase_explicit_number() {
    let mut store = setup_with_roadmap();
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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

    // Stem should be phase-5-core
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-5-core").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

#[test]
fn create_phase_with_body() {
    let mut store = setup_with_roadmap();
    let body = "## Acceptance Criteria\n\n- [ ] Criterion one\n- [ ] Criterion two\n";
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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

    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.body, body);
}

#[test]
fn create_phase_with_tags() {
    let mut store = setup_with_roadmap();
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(
        loaded.frontmatter.tags,
        Some(vec!["infra".to_string(), "search".to_string()])
    );
}

#[test]
fn update_phase_replace_tags() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let doc = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let doc = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let result = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let phases = rdm_core::ops::phase::list_phases(&store, "fbm", "two-way").unwrap();
    assert_eq!(phases.len(), 2);
    assert_eq!(phases[0].1.frontmatter.phase, 1);
    assert_eq!(phases[1].1.frontmatter.phase, 2);
}

#[test]
fn update_phase_to_done_sets_completed() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.commit, Some("abc123".to_string()));
}

#[test]
fn update_phase_to_needs_review_stamps_review_sha() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("deadbeef".to_string()));
}

#[test]
fn update_phase_leaving_needs_review_clears_review_sha() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    // Initial finalize stamps sha1 / branch-a.
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("sha2".to_string()));
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("branch-b".to_string())
    );
}

#[test]
fn update_phase_status_none_preserves_review_sha() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("feature/x".to_string())
    );
}

#[test]
fn update_phase_leaving_needs_review_clears_review_branch() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let err = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
        rdm_core::error::Error::StartHeadAlreadyRecorded { ref existing } if existing == "deadbeef"
    ));

    // The original value is untouched, both on disk and via a fresh load.
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string()),
        "a refused overwrite must never move an already-recorded started_head"
    );
}

#[test]
fn update_phase_started_head_none_supplied_leaves_field_untouched() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
        let updated = rdm_core::ops::phase::update_phase(
            &mut store,
            "fbm",
            "two-way",
            "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Park the phase as blocked and record the escalation reason.
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let parked = rdm_core::ops::phase::set_phase_blocked_reason(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let resumed = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let cleared = rdm_core::ops::phase::set_phase_blocked_reason(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::ReasonUpdate::Clear,
    )
    .unwrap();
    assert_eq!(cleared.frontmatter.blocked_reason, None);
}

#[test]
fn update_phase_body_replaces_existing() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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

    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.body, "Replaced body.\n");
}

#[test]
fn update_phase_none_body_preserves_existing() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let result = rdm_core::ops::phase::update_phase(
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Large),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Large));

    // Persisted to disk, not just returned.
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Large));
}

#[test]
fn set_phase_estimate_clears_one_keeps_other() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Easy),
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Small),
    )
    .unwrap();

    // Clear difficulty, keep model — fields are independent.
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::DifficultyUpdate::Clear,
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, None);
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Small));

    // Inverse: keep difficulty (now None), clear model.
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let result = rdm_core::ops::phase::set_phase_estimate(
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Difficulty set, model left untouched, none recorded yet → tier derived.
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Moderate),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.difficulty, Some(Difficulty::Moderate));
    assert_eq!(doc.frontmatter.model, Some(ModelTier::Medium));

    // Persisted, not just returned.
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Medium));
}

#[test]
fn set_phase_estimate_explicit_model_overrides_derive() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Hard would derive Large, but an explicit Small wins.
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // Seed a human-set model tier.
    rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::DifficultyUpdate::Keep,
        rdm_core::ops::ModelTierUpdate::Set(ModelTier::Small),
    )
    .unwrap();

    // Setting difficulty alone must not clobber the existing model.
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // First difficulty-only update derives Small from Easy.
    rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        rdm_core::ops::DifficultyUpdate::Set(Difficulty::Easy),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();

    // A later difficulty-only update whose recorded model still looks
    // derived from the difficulty being replaced must re-derive, not strand
    // the stale tier.
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let doc = rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let first = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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

    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let first = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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

    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.status, PhaseStatus::WontFix);
    assert!(loaded.frontmatter.completed.is_some());
}

#[test]
fn update_phase_wont_fix_to_not_started_clears_completed() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    let stem = rdm_core::ops::phase::resolve_phase_stem(&store, "fbm", "two-way", "2").unwrap();
    assert_eq!(stem, "phase-2-service");
}

#[test]
fn resolve_by_stem_passthrough() {
    let store = setup_with_roadmap();
    let stem =
        rdm_core::ops::phase::resolve_phase_stem(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(stem, "phase-1-core");
}

#[test]
fn resolve_number_not_found() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_core::ops::phase::resolve_phase_stem(&store, "fbm", "two-way", "99");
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
            &rdm_core::store::RelPath::new(path).unwrap(),
            content.to_string(),
        )
        .unwrap();
}

#[test]
fn a_phase_number_resolves_by_its_frontmatter_number() {
    use rdm_core::ops::phase::resolve_phase_stem;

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
    use rdm_core::ops::phase::resolve_phase_stem;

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

    let result = rdm_core::ops::phase::resolve_phase_stem(&store, "fbm", "two-way", "1");
    let Err(Error::FrontmatterParse(problem)) = result else {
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
    let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 24).unwrap();
    rdm_core::io::write_plan(
        store,
        project,
        slug,
        &Document {
            frontmatter: rdm_core::model::Plan {
                project: project.to_string(),
                plan: slug.to_string(),
                title: title.to_string(),
                implements: rdm_core::item_ref::ItemRef::Task {
                    slug: task.to_string(),
                },
                supersedes: None,
                status: rdm_core::model::PlanStatus::Draft,
                created: day,
                updated: day,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
}

/// Writes task `slug` of `project` at `status` as the task kind's typed view,
/// created today and, at a terminal status, completed today: the task
/// operations live in the tasks extension, outside rdm-core.
fn seed_task(store: &mut MemoryStore, project: &str, slug: &str, title: &str, status: TaskStatus) {
    let today = chrono::Local::now().date_naive();
    rdm_core::io::write_task(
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
                completed: status.is_terminal().then_some(today),
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
}

const PLAN_TEXT: &str = "---\nproject: fbm\nplan: x\ntitle: Impl\nimplements: rdm:phase/auth/phase-1-design\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-15\n---\n";
const REVIEW_TEXT: &str = "---\nid: r\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: draft\ncreated: 2026-07-01T14:30:00Z\ncomments: []\n---\n";

#[test]
fn listing_skips_what_is_not_a_document_of_the_kind() {
    use rdm_core::ops::{phase, roadmap};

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
    let listed: Vec<String> = rdm_core::io::list_tasks(&store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(slug, _)| slug)
        .collect();
    assert_eq!(listed, expected, "io::list_tasks");
    let listed: Vec<String> = rdm_core::io::list_plans(&store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(slug, _)| slug)
        .collect();
    assert_eq!(listed, expected, "io::list_plans");
    let listed: Vec<String> = rdm_core::io::list_reviews(&store, "fbm")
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
        stems(phase::list_phases(&store, "fbm", "two-way").unwrap()),
        ["phase-2-two", "phase-10-ten"]
    );
    assert_eq!(
        stems(roadmap::list_archived_phases(&store, "fbm", "old").unwrap()),
        ["phase-2-two", "phase-10-ten"]
    );
    let archived: Vec<String> = roadmap::list_archived_roadmaps(&store, "fbm")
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

    let tasks: Vec<(String, String)> = rdm_core::io::list_tasks(&store, "p")
        .unwrap()
        .into_iter()
        .map(|(slug, doc)| (slug, doc.frontmatter.title))
        .collect();
    assert_eq!(tasks, [("x.md".to_string(), "X".to_string())]);
    assert_eq!(
        rdm_core::io::load_task(&store, "p", "x.md")
            .unwrap()
            .frontmatter
            .title,
        "X"
    );

    let plans: Vec<(String, String)> = rdm_core::io::list_plans(&store, "p")
        .unwrap()
        .into_iter()
        .map(|(slug, doc)| (slug, doc.frontmatter.title))
        .collect();
    assert_eq!(plans, [("y.md".to_string(), "Y".to_string())]);
    assert_eq!(
        rdm_core::io::load_plan(&store, "p", "y.md")
            .unwrap()
            .frontmatter
            .title,
        "Y"
    );
}

#[test]
fn describe_path_and_classify_path_for_every_path_rdm_writes() {
    use chrono::{TimeZone, Utc};
    use rdm_core::conflict::{ConflictItem, ConflictItemKind, classify_path};
    use rdm_core::ops::{phase, project, roadmap};
    use rdm_core::paths::describe_path;
    use rdm_core::store::{DirEntryKind, RelPath};

    let mut store = MemoryStore::new();
    project::create_project(&mut store, "p", "P").unwrap();
    for slug in ["live", "old"] {
        roadmap::create_roadmap(
            &mut store,
            rdm_core::ops::CreateRoadmap {
                project: "p",
                slug,
                title: "A roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        phase::create_phase(
            &mut store,
            rdm_core::ops::CreatePhase {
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
        frontmatter: rdm_core::model::Review {
            id: review_id.clone(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-it".to_string(),
            }),
            state: rdm_core::model::ReviewState::Draft,
            verdict: None,
            created: Utc.with_ymd_and_hms(2026, 9, 24, 15, 29, 0).unwrap(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            comments: Vec::new(),
        },
        body: String::new(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_review(&mut store, "p", &review_id, &review).unwrap();
    // A run record is written as its kind's typed view: the run operations
    // live in the runs extension, outside rdm-core.
    let run_id = "2026-09-24-1530-a1b2".to_string();
    let run = Document {
        frontmatter: Run {
            id: run_id.clone(),
            project: "p".to_string(),
            driver: RunDriver::Autopilot,
            target: RunTarget::Roadmap("live".to_string()),
            session_uuid: None,
            args: None,
            status: RunStatus::Open,
            started: Utc.with_ymd_and_hms(2026, 9, 24, 15, 30, 12).unwrap(),
            ended: None,
            stop_reason: None,
            units: vec![],
        },
        body: String::new(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    store
        .write(
            &RelPath::new(&format!("projects/p/runs/{run_id}.md")).unwrap(),
            run.render().unwrap(),
        )
        .unwrap();
    roadmap::archive_roadmap(&mut store, "p", "old", true).unwrap();

    let item = |path: &str, kind: ConflictItemKind, roadmap: Option<&str>, slug: Option<&str>| {
        ConflictItem {
            path: path.to_string(),
            project: (kind != ConflictItemKind::Other).then(|| "p".to_string()),
            kind,
            roadmap: roadmap.map(str::to_string),
            slug: slug.map(str::to_string),
        }
    };
    let other = |path: &str| item(path, ConflictItemKind::Other, None, None);
    let expected: Vec<(String, String, ConflictItem)> = vec![
        (
            "projects/p/project.md".to_string(),
            "projects/p/project.md".to_string(),
            other("projects/p/project.md"),
        ),
        (
            "projects/p/roadmaps/live/roadmap.md".to_string(),
            "roadmap/live".to_string(),
            item(
                "projects/p/roadmaps/live/roadmap.md",
                ConflictItemKind::Roadmap,
                Some("live"),
                Some("live"),
            ),
        ),
        (
            "projects/p/roadmaps/live/phase-1-first.md".to_string(),
            "phase/live/phase-1-first".to_string(),
            item(
                "projects/p/roadmaps/live/phase-1-first.md",
                ConflictItemKind::Phase,
                Some("live"),
                Some("phase-1-first"),
            ),
        ),
        (
            "projects/p/archive/roadmaps/old/roadmap.md".to_string(),
            "roadmap/old".to_string(),
            other("projects/p/archive/roadmaps/old/roadmap.md"),
        ),
        (
            "projects/p/archive/roadmaps/old/phase-1-first.md".to_string(),
            "phase/old/phase-1-first".to_string(),
            other("projects/p/archive/roadmaps/old/phase-1-first.md"),
        ),
        (
            "projects/p/tasks/fix-it.md".to_string(),
            "task/fix-it".to_string(),
            item(
                "projects/p/tasks/fix-it.md",
                ConflictItemKind::Task,
                None,
                Some("fix-it"),
            ),
        ),
        (
            "projects/p/plans/fix-it-plan.md".to_string(),
            "plan/fix-it-plan".to_string(),
            other("projects/p/plans/fix-it-plan.md"),
        ),
        (
            format!("projects/p/reviews/{review_id}.md"),
            format!("review/{review_id}"),
            other(&format!("projects/p/reviews/{review_id}.md")),
        ),
        (
            format!("projects/p/runs/{run_id}.md"),
            format!("run/{run_id}"),
            other(&format!("projects/p/runs/{run_id}.md")),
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

    for (path, label, conflict) in expected {
        assert_eq!(describe_path(&path), label, "{path}");
        assert_eq!(classify_path(&path), conflict, "{path}");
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

    let migration = rdm_core::ops::migrate::plan_link_migration(&store).unwrap();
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    let path = rdm_core::paths::phase_path("fbm", "two-way", "phase-1-core");
    assert!(store.exists(&path));

    rdm_core::ops::phase::remove_phase(&mut store, "fbm", "two-way", "phase-1-core").unwrap();
    assert!(!store.exists(&path));
}

#[test]
fn remove_phase_updates_roadmap() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::phase::remove_phase(&mut store, "fbm", "two-way", "phase-1-core").unwrap();

    let roadmap = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(roadmap.frontmatter.phases, vec!["phase-2-service"]);
}

#[test]
fn remove_phase_not_found() {
    let mut store = setup_with_roadmap();
    let result = rdm_core::ops::phase::remove_phase(&mut store, "fbm", "two-way", "phase-99-nope");
    assert!(matches!(result, Err(Error::PhaseNotFound(ref s)) if s == "phase-99-nope"));
}

// -- Task tests --

fn setup_with_project() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    store
}

#[test]
fn create_task_success() {
    let mut store = setup_with_project();
    let doc = rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            priority: Priority::High,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.title, "Fix the bug");
    assert_eq!(doc.frontmatter.status, TaskStatus::Open);
    assert_eq!(doc.frontmatter.priority, Priority::High);
    assert!(doc.frontmatter.tags.is_none());

    // Should be loadable
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

#[test]
fn create_task_default_priority_is_medium() {
    // CreateTask has a hand-written Default (Priority has no Default derive); omitting
    // `priority` must fall back to Medium. Pins that default so a future change to the
    // impl can't silently alter it.
    let mut store = setup_with_project();
    let doc = rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "no-priority",
            title: "No explicit priority",
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.priority, Priority::Medium);
}

#[test]
fn create_task_with_tags() {
    let mut store = setup_with_project();
    let doc = rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            priority: Priority::High,
            tags: Some(vec!["bug".to_string(), "urgent".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.tags,
        Some(vec!["bug".to_string(), "urgent".to_string()])
    );
}

#[test]
fn create_task_with_body() {
    let mut store = setup_with_project();
    let body = "## Notes\n\nSome detailed task notes.\n";
    let doc = rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::High,
            tags: None,
            body: Some(body),
        },
    )
    .unwrap();
    assert_eq!(doc.body, body);

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.body, body);
}

#[test]
fn create_task_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "nope",
            slug: "slug",
            title: "Title",
            priority: Priority::Low,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ProjectNotFound(_))));
}

#[test]
fn create_task_duplicate() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Dup",
            priority: Priority::Low,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::DuplicateSlug(_))));
}

#[test]
fn list_tasks_sorted() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "zzz-task",
            title: "Z",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "aaa-task",
            title: "A",
            priority: Priority::High,
            ..Default::default()
        },
    )
    .unwrap();
    let tasks = rdm_core::io::list_tasks(&store, "fbm").unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].0, "aaa-task");
    assert_eq!(tasks[1].0, "zzz-task");
}

#[test]
fn list_tasks_empty() {
    let store = setup_with_project();
    let tasks = rdm_core::io::list_tasks(&store, "fbm").unwrap();
    assert!(tasks.is_empty());
}

#[test]
fn list_tasks_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::io::list_tasks(&store, "nonexistent");
    assert!(matches!(result, Err(Error::ProjectNotFound(_))));
}

#[test]
fn update_task_status() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::Done);

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.status, TaskStatus::Done);
}

#[test]
fn update_task_priority() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        Some(Priority::Critical),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.priority, Priority::Critical);
}

#[test]
fn update_task_tags() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Set(vec!["new-tag".to_string()]),
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.tags, Some(vec!["new-tag".to_string()]));
}

#[test]
fn update_task_body_replaces_existing() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            tags: None,
            body: Some("Original.\n"),
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set("Replaced.\n".to_string()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Replaced.\n");

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.body, "Replaced.\n");
}

#[test]
fn update_task_none_body_preserves_existing() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            tags: None,
            body: Some("Keep this.\n"),
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Keep this.\n");
}

#[test]
fn update_task_not_found() {
    let mut store = setup_with_project();
    let result = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "nope",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::TaskNotFound(_))));
}

#[test]
fn update_task_done_sets_completed_and_commit() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::Done);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, Some("abc123".to_string()));

    // Verify persisted
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.commit, Some("abc123".to_string()));
    assert!(loaded.frontmatter.completed.is_some());
}

#[test]
fn update_task_to_needs_review_stamps_review_sha() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::NeedsReview);
    assert_eq!(updated.frontmatter.review_sha, Some("deadbeef".to_string()));

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("deadbeef".to_string()));
}

#[test]
fn update_task_leaving_needs_review_clears_review_sha() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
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
fn update_task_already_needs_review_restamps_on_reapply() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("sha1".to_string()),
        Some("branch-a".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // Re-applying NeedsReview overwrites the stamp (the restamp refresh path).
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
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
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("sha2".to_string()));
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("branch-b".to_string())
    );
}

#[test]
fn update_task_status_none_preserves_review_sha() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        Some(Priority::High),
        rdm_core::ops::TagsUpdate::Keep,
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
fn update_task_to_needs_review_stamps_review_branch() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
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
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("feature/x".to_string())
    );
}

#[test]
fn update_task_leaving_needs_review_clears_review_branch() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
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
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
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
fn update_task_start_commit_records_started_head_independent_of_status() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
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
    assert_eq!(updated.frontmatter.status, TaskStatus::Open);

    // Verify persistence.
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
}

/// `--start-commit` may also be combined with a `--status` transition in the
/// same call — both apply.
#[test]
fn update_task_start_commit_combines_with_status_transition() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::InProgress),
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
    assert_eq!(updated.frontmatter.status, TaskStatus::InProgress);
    assert_eq!(
        updated.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
}

/// A second `--start-commit` against an item that already has a recorded
/// value is refused with the write-once error, and the original value is
/// left completely unchanged.
#[test]
fn update_task_start_commit_refuses_to_overwrite() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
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
    let err = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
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
        rdm_core::error::Error::StartHeadAlreadyRecorded { ref existing } if existing == "deadbeef"
    ));

    // The original value is untouched, both on disk and via a fresh load.
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string()),
        "a refused overwrite must never move an already-recorded started_head"
    );
}

#[test]
fn update_task_started_head_none_supplied_leaves_field_untouched() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::InProgress);
    assert_eq!(updated.frontmatter.started_head, None);
}

/// No status transition records `started_head` on its own: cycling a task
/// through every transition that used to be coupled to the write (the first
/// `open -> in-progress` entry, a `reviewed -> in-progress` rework, a
/// `blocked -> in-progress` unpark, and a plain `in-progress -> in-progress`
/// re-stamp such as the dispatch skill's step 3) with no `--start-commit`
/// leaves the field `None` throughout.
#[test]
fn update_task_status_transitions_alone_never_touch_started_head() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    for status in [
        TaskStatus::InProgress, // first entry, from open
        TaskStatus::InProgress, // plain re-stamp
        TaskStatus::NeedsReview,
        TaskStatus::Reviewed,
        TaskStatus::InProgress, // reviewed -> in-progress rework
        TaskStatus::Blocked,
        TaskStatus::InProgress, // blocked -> in-progress unpark
    ] {
        let updated = rdm_core::ops::task::update_task(
            &mut store,
            "fbm",
            "fix-bug",
            Some(status),
            None,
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
fn update_task_done_sets_completed_without_commit() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::Done);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, None);
}

#[test]
fn update_task_idempotent_done_updates_commit() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let first = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("sha1".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let first_completed = first.frontmatter.completed;

    // Re-mark as done with a new commit
    let second = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("sha2".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(second.frontmatter.status, TaskStatus::Done);
    assert_eq!(second.frontmatter.commit, Some("sha2".to_string()));
    // completed date preserved
    assert_eq!(second.frontmatter.completed, first_completed);
}

#[test]
fn update_task_reopen_clears_completed_and_commit() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // Reopen the task
    let reopened = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(reopened.frontmatter.status, TaskStatus::InProgress);
    assert_eq!(reopened.frontmatter.completed, None);
    assert_eq!(reopened.frontmatter.commit, None);
}

#[test]
fn update_task_wont_fix_sets_completed() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("sha-wf".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::WontFix);
    // WontFix is terminal, so it must stamp a completed date and the commit.
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, Some("sha-wf".to_string()));
}

#[test]
fn promote_task_to_roadmap() {
    let mut store = setup_with_project();
    let task = Document {
        frontmatter: Task {
            project: "fbm".to_string(),
            title: "Big Feature".to_string(),
            status: TaskStatus::Open,
            priority: Priority::High,
            created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
            tags: Some(vec!["infra".to_string()]),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Task body content.\n".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(&mut store, "fbm", "big-feature", &task).unwrap();

    let roadmap_doc =
        rdm_core::ops::task::promote_task(&mut store, "fbm", "big-feature", "big-feature-rm")
            .unwrap();
    assert_eq!(roadmap_doc.frontmatter.title, "Big Feature");
    assert_eq!(roadmap_doc.frontmatter.roadmap, "big-feature-rm");
    assert_eq!(roadmap_doc.frontmatter.phases, vec!["phase-1-big-feature"]);

    // Task file should be removed
    assert!(!store.exists(&rdm_core::paths::task_path("fbm", "big-feature")));

    // Roadmap should preserve task metadata in body
    let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "big-feature-rm").unwrap();
    assert_eq!(loaded_rm.frontmatter.title, "Big Feature");
    assert!(loaded_rm.body.contains("priority: high"));
    assert!(loaded_rm.body.contains("created: 2026-03-15"));
    assert!(loaded_rm.body.contains("tags: infra"));

    let loaded_phase =
        rdm_core::io::load_phase(&store, "fbm", "big-feature-rm", "phase-1-big-feature").unwrap();
    assert_eq!(loaded_phase.frontmatter.title, "Big Feature");
    assert_eq!(loaded_phase.body, "Task body content.\n");
    // Promotion should also carry task tags onto the seed phase frontmatter.
    assert_eq!(
        loaded_phase.frontmatter.tags,
        Some(vec!["infra".to_string()])
    );
}

#[test]
fn promote_task_not_found() {
    let mut store = setup_with_project();
    let result = rdm_core::ops::task::promote_task(&mut store, "fbm", "nope", "rm-slug");
    assert!(matches!(result, Err(Error::TaskNotFound(_))));
}

#[test]
fn promote_task_duplicate_roadmap() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "my-task",
            title: "Task",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "existing-rm",
            title: "Existing",
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_core::ops::task::promote_task(&mut store, "fbm", "my-task", "existing-rm");
    assert!(matches!(result, Err(Error::DuplicateSlug(_))));
}

// -- consolidate_task_into_roadmap tests --

#[test]
fn consolidate_appends_phase_with_number_body_tags_and_provenance() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "theme-rm",
            slug: "existing",
            title: "Existing Phase",
            ..Default::default()
        },
    )
    .unwrap();

    let task = Document {
        frontmatter: Task {
            project: "fbm".to_string(),
            title: "Fold Me".to_string(),
            status: TaskStatus::Open,
            priority: Priority::Medium,
            created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
            tags: Some(vec!["infra".to_string()]),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Original task body.".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(&mut store, "fbm", "fold-me", &task).unwrap();

    let (phase_doc, task_doc) = rdm_core::ops::task::consolidate_task_into_roadmap(
        &mut store, "fbm", "fold-me", "theme-rm", None,
    )
    .unwrap();

    assert_eq!(phase_doc.frontmatter.phase, 2);
    assert_eq!(phase_doc.frontmatter.title, "Fold Me");
    assert_eq!(phase_doc.frontmatter.tags, Some(vec!["infra".to_string()]));
    assert!(phase_doc.body.contains("Consolidated from task `fold-me`"));
    assert!(phase_doc.body.contains("Original task body."));

    let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "theme-rm").unwrap();
    assert_eq!(
        loaded_rm.frontmatter.phases,
        vec![
            "phase-1-existing".to_string(),
            "phase-2-fold-me".to_string()
        ]
    );

    assert_eq!(task_doc.frontmatter.status, TaskStatus::Done);
    assert!(task_doc.frontmatter.completed.is_some());
    assert!(task_doc.body.contains("Original task body."));
    assert!(task_doc.body.contains("phase-2-fold-me"));
    assert!(task_doc.body.contains("theme-rm"));

    let reloaded_task = rdm_core::io::load_task(&store, "fbm", "fold-me").unwrap();
    assert_eq!(reloaded_task.frontmatter.status, TaskStatus::Done);
    assert!(reloaded_task.frontmatter.completed.is_some());
    assert!(reloaded_task.body.contains("Original task body."));
    assert!(reloaded_task.body.contains("phase-2-fold-me"));
}

#[test]
fn consolidate_into_empty_roadmap_creates_phase_1() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "empty-rm",
            title: "Empty Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "solo-task",
            title: "Solo Task",
            priority: Priority::Low,
            body: Some("Body."),
            ..Default::default()
        },
    )
    .unwrap();

    let (phase_doc, _) = rdm_core::ops::task::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "solo-task",
        "empty-rm",
        None,
    )
    .unwrap();
    assert_eq!(phase_doc.frontmatter.phase, 1);
}

#[test]
fn consolidate_with_body_override() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "override-task",
            title: "Override Task",
            priority: Priority::Low,
            body: Some("Original body."),
            ..Default::default()
        },
    )
    .unwrap();

    let (phase_doc, _) = rdm_core::ops::task::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "override-task",
        "theme-rm",
        Some("Custom."),
    )
    .unwrap();
    assert!(phase_doc.body.contains("Custom."));
    assert!(!phase_doc.body.contains("Original body."));
    assert!(
        phase_doc
            .body
            .contains("Consolidated from task `override-task`")
    );
}

#[test]
fn consolidate_preserves_no_tags() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "no-tags-task",
            title: "No Tags Task",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();

    let (phase_doc, _) = rdm_core::ops::task::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "no-tags-task",
        "theme-rm",
        None,
    )
    .unwrap();
    assert_eq!(phase_doc.frontmatter.tags, None);
}

#[test]
fn consolidate_missing_task_errors() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::task::consolidate_task_into_roadmap(
        &mut store, "fbm", "nope", "theme-rm", None,
    );
    assert!(matches!(result, Err(Error::TaskNotFound(_))));

    let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "theme-rm").unwrap();
    assert!(loaded_rm.frontmatter.phases.is_empty());
}

#[test]
fn consolidate_missing_roadmap_errors() {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "untouched-task",
            title: "Untouched Task",
            priority: Priority::Low,
            body: Some("Keep me."),
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::task::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "untouched-task",
        "does-not-exist",
        None,
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));

    let reloaded = rdm_core::io::load_task(&store, "fbm", "untouched-task").unwrap();
    assert_eq!(reloaded.frontmatter.status, TaskStatus::Open);
    assert!(reloaded.body.contains("Keep me."));
}

#[test]
fn consolidate_already_terminal_task_errors() {
    for status in [TaskStatus::Done, TaskStatus::WontFix] {
        let mut store = setup_with_project();
        rdm_core::ops::roadmap::create_roadmap(
            &mut store,
            rdm_core::ops::roadmap::CreateRoadmap {
                project: "fbm",
                slug: "theme-rm",
                title: "Theme Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        let task = Document {
            frontmatter: Task {
                project: "fbm".to_string(),
                title: "Terminal Task".to_string(),
                status,
                priority: Priority::Medium,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                tags: None,
                completed: Some(NaiveDate::from_ymd_opt(2026, 3, 16).unwrap()),
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: "Body.".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        rdm_core::io::write_task(&mut store, "fbm", "terminal-task", &task).unwrap();

        let result = rdm_core::ops::task::consolidate_task_into_roadmap(
            &mut store,
            "fbm",
            "terminal-task",
            "theme-rm",
            None,
        );
        assert!(
            matches!(result, Err(Error::TaskAlreadyConsolidated(_))),
            "expected TaskAlreadyConsolidated for status {status:?}, got {result:?}"
        );

        let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "theme-rm").unwrap();
        assert!(loaded_rm.frontmatter.phases.is_empty());
        assert!(!store.exists(&rdm_core::paths::phase_path(
            "fbm",
            "theme-rm",
            "phase-1-terminal-task"
        )));
    }
}

// -- Dependency tests --

#[test]
fn add_dependency_success() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    assert_eq!(
        doc.frontmatter.dependencies,
        Some(vec!["alpha".to_string()])
    );

    // Verify persisted
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(
        loaded.frontmatter.dependencies,
        Some(vec!["alpha".to_string()])
    );
}

#[test]
fn add_dependency_multiple() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    let doc = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();
    assert_eq!(
        doc.frontmatter.dependencies,
        Some(vec!["alpha".to_string(), "beta".to_string()])
    );
}

#[test]
fn add_dependency_duplicate_is_noop() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    let doc = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    assert_eq!(
        doc.frontmatter.dependencies,
        Some(vec!["alpha".to_string()])
    );
}

#[test]
fn add_dependency_self_cycle() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "alpha");
    assert!(matches!(result, Err(Error::CyclicDependency(_))));
}

#[test]
fn add_dependency_direct_cycle() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    let result = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "beta");
    assert!(matches!(result, Err(Error::CyclicDependency(_))));
}

#[test]
fn add_dependency_transitive_cycle() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();
    // gamma -> beta -> alpha, now alpha -> gamma would create a cycle
    let result = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "gamma");
    assert!(matches!(result, Err(Error::CyclicDependency(_))));
}

#[test]
fn add_dependency_target_not_found() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "alpha", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn add_dependency_source_not_found() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "nonexistent", "alpha");
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
}

#[test]
fn remove_dependency_success() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    let doc =
        rdm_core::ops::roadmap::remove_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    assert_eq!(doc.frontmatter.dependencies, None);

    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(loaded.frontmatter.dependencies, None);
}

#[test]
fn remove_dependency_not_present_is_noop() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_core::ops::roadmap::remove_dependency(&mut store, "fbm", "alpha", "nonexistent")
        .unwrap();
    assert_eq!(doc.frontmatter.dependencies, None);
}

#[test]
fn remove_dependency_preserves_others() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();
    let doc =
        rdm_core::ops::roadmap::remove_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    assert_eq!(doc.frontmatter.dependencies, Some(vec!["beta".to_string()]));
}

#[test]
fn dependency_graph_returns_entries() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();

    let graph = rdm_core::ops::roadmap::dependency_graph(&store, "fbm").unwrap();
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    let graph = rdm_core::ops::roadmap::dependency_graph(&store, "fbm").unwrap();
    assert!(graph.is_empty());
}

// -- Delete roadmap tests --

#[test]
fn delete_roadmap_removes_files() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let roadmap_file = rdm_core::paths::roadmap_path("fbm", "alpha");
    assert!(store.exists(&roadmap_file));

    rdm_core::ops::roadmap::delete_roadmap(&mut store, "fbm", "alpha").unwrap();
    assert!(!store.exists(&roadmap_file));
}

#[test]
fn delete_roadmap_not_found() {
    let mut store = setup_with_project();
    let result = rdm_core::ops::roadmap::delete_roadmap(&mut store, "fbm", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn delete_roadmap_cleans_up_dependencies() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();

    rdm_core::ops::roadmap::delete_roadmap(&mut store, "fbm", "alpha").unwrap();

    // beta should have no dependencies left
    let beta = rdm_core::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(beta.frontmatter.dependencies, None);

    // gamma should still depend on beta but not alpha
    let gamma = rdm_core::io::load_roadmap(&store, "fbm", "gamma").unwrap();
    assert_eq!(
        gamma.frontmatter.dependencies,
        Some(vec!["beta".to_string()])
    );
}

#[test]
fn delete_roadmap_not_in_list() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::delete_roadmap(&mut store, "fbm", "alpha").unwrap();

    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    let slugs: Vec<_> = roadmaps
        .iter()
        .map(|r| r.frontmatter.roadmap.as_str())
        .collect();
    assert_eq!(slugs, vec!["beta"]);
}

// -- Split roadmap tests --

fn setup_with_four_phases() -> MemoryStore {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "big-rm",
            title: "Big Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "design",
            title: "Design",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "impl",
            title: "Implementation",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "big-rm",
            slug: "test",
            title: "Testing",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let target = rdm_core::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "big-rm-v2",
        "Big Roadmap V2",
        &["phase-3-test".to_string(), "phase-4-deploy".to_string()],
        None,
    )
    .unwrap();

    assert_eq!(target.frontmatter.roadmap, "big-rm-v2");
    assert_eq!(target.frontmatter.title, "Big Roadmap V2");
    assert_eq!(
        target.frontmatter.phases,
        vec!["phase-1-test", "phase-2-deploy"]
    );

    // Source should have remaining 2 phases
    let source = rdm_core::io::load_roadmap(&store, "fbm", "big-rm").unwrap();
    assert_eq!(
        source.frontmatter.phases,
        vec!["phase-1-design", "phase-2-impl"]
    );
}

#[test]
fn split_roadmap_renumbers_source() {
    let mut store = setup_with_four_phases();

    // Extract phase 1 (design), leaving phases 2,3,4 which should renumber to 1,2,3
    rdm_core::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "design-rm",
        "Design Roadmap",
        &["phase-1-design".to_string()],
        None,
    )
    .unwrap();

    let source = rdm_core::io::load_roadmap(&store, "fbm", "big-rm").unwrap();
    assert_eq!(
        source.frontmatter.phases,
        vec!["phase-1-impl", "phase-2-test", "phase-3-deploy"]
    );

    // Verify phase files have correct numbers
    let p1 = rdm_core::io::load_phase(&store, "fbm", "big-rm", "phase-1-impl").unwrap();
    assert_eq!(p1.frontmatter.phase, 1);
    assert_eq!(p1.frontmatter.title, "Implementation");

    let p2 = rdm_core::io::load_phase(&store, "fbm", "big-rm", "phase-2-test").unwrap();
    assert_eq!(p2.frontmatter.phase, 2);

    let p3 = rdm_core::io::load_phase(&store, "fbm", "big-rm", "phase-3-deploy").unwrap();
    assert_eq!(p3.frontmatter.phase, 3);
}

#[test]
fn split_roadmap_renumbers_target() {
    let mut store = setup_with_four_phases();

    // Extract phases 2 and 4 -- they should renumber to 1, 2
    let target = rdm_core::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New Roadmap",
        &["phase-2-impl".to_string(), "phase-4-deploy".to_string()],
        None,
    )
    .unwrap();

    assert_eq!(
        target.frontmatter.phases,
        vec!["phase-1-impl", "phase-2-deploy"]
    );

    let p1 = rdm_core::io::load_phase(&store, "fbm", "new-rm", "phase-1-impl").unwrap();
    assert_eq!(p1.frontmatter.phase, 1);
    assert_eq!(p1.frontmatter.title, "Implementation");

    let p2 = rdm_core::io::load_phase(&store, "fbm", "new-rm", "phase-2-deploy").unwrap();
    assert_eq!(p2.frontmatter.phase, 2);
    assert_eq!(p2.frontmatter.title, "Deployment");
}

#[test]
fn split_roadmap_with_dependency() {
    let mut store = setup_with_four_phases();

    let target = rdm_core::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New Roadmap",
        &["phase-3-test".to_string()],
        Some("big-rm"),
    )
    .unwrap();

    assert_eq!(
        target.frontmatter.dependencies,
        Some(vec!["big-rm".to_string()])
    );
}

#[test]
fn split_roadmap_target_exists() {
    let mut store = setup_with_four_phases();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "existing",
            title: "Existing",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "existing",
        "Existing",
        &["phase-1-design".to_string()],
        None,
    );
    assert!(matches!(result, Err(Error::DuplicateSlug(ref s)) if s == "existing"));
}

#[test]
fn split_roadmap_source_not_found() {
    let mut store = setup_with_project();

    let result = rdm_core::ops::roadmap::split_roadmap(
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

    let result = rdm_core::ops::roadmap::split_roadmap(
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

    let result = rdm_core::ops::roadmap::split_roadmap(
        &mut store,
        "fbm",
        "big-rm",
        "new-rm",
        "New",
        &[
            "phase-1-design".to_string(),
            "phase-2-impl".to_string(),
            "phase-3-test".to_string(),
            "phase-4-deploy".to_string(),
        ],
        None,
    );
    assert!(matches!(result, Err(Error::InvalidPhaseSelection(_))));
}

#[test]
fn init_already_initialized() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::ops::init::init(&mut store);
    assert!(matches!(result, Err(Error::AlreadyInitialized)));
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

    let doc = rdm_core::ops::mutate(&mut store, |s| {
        rdm_core::ops::roadmap::create_roadmap(
            s,
            rdm_core::ops::roadmap::CreateRoadmap {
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

#[test]
fn mutate_writes_only_the_entity_path() {
    let mut store = CountingStore::new(setup_with_project());
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            ..Default::default()
        },
    )
    .unwrap();
    store.commit().unwrap();

    // Measure only the transaction under test.
    store.writes.clear();

    rdm_core::ops::mutate(&mut store, |s| {
        rdm_core::ops::task::update_task(
            s,
            "fbm",
            "fix-bug",
            Some(TaskStatus::InProgress),
            None,
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
    })
    .unwrap();

    assert_eq!(
        store.writes,
        vec!["projects/fbm/tasks/fix-bug.md".to_string()],
        "a status-only task update must write exactly the one task file; writes: {:?}",
        store.writes
    );
    assert_eq!(
        store.writes_matching("INDEX.md"),
        0,
        "ops::mutate must write no INDEX.md path; writes: {:?}",
        store.writes
    );
}

// -- Archive roadmap tests --

#[test]
fn archive_roadmap_moves_files() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "phase-1-core",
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

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", false).unwrap();

    // Gone from active
    assert!(!store.exists(&rdm_core::paths::roadmap_path("fbm", "alpha")));
    // Present in archive
    assert!(store.exists(&rdm_core::paths::archived_roadmap_path("fbm", "alpha")));
}

#[test]
fn archive_roadmap_not_found() {
    let mut store = setup_with_project();
    let result = rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "nonexistent", false);
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn archive_roadmap_rejects_incomplete_phases() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", false);
    assert!(matches!(
        result,
        Err(Error::RoadmapHasIncompletePhases(ref s)) if s == "alpha"
    ));
}

#[test]
fn archive_roadmap_force_overrides_check() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    // force=true succeeds even with incomplete phases
    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();
    assert!(store.exists(&rdm_core::paths::archived_roadmap_path("fbm", "alpha")));
}

#[test]
fn archive_roadmap_all_done_no_force_needed() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "phase-1-core",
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
    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", false).unwrap();
    assert!(store.exists(&rdm_core::paths::archived_roadmap_path("fbm", "alpha")));
}

#[test]
fn archive_succeeds_with_mixed_done_and_wont_fix() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "skip",
            title: "Skip",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "phase-1-core",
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
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "alpha",
        "phase-2-skip",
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
    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", false).unwrap();
    assert!(store.exists(&rdm_core::paths::archived_roadmap_path("fbm", "alpha")));
}

#[test]
fn archive_roadmap_cleans_up_dependencies() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "gamma",
            title: "Gamma",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "beta", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "alpha").unwrap();
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "gamma", "beta").unwrap();

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();

    // beta should have no dependencies left
    let beta = rdm_core::io::load_roadmap(&store, "fbm", "beta").unwrap();
    assert_eq!(beta.frontmatter.dependencies, None);

    // gamma should still depend on beta but not alpha
    let gamma = rdm_core::io::load_roadmap(&store, "fbm", "gamma").unwrap();
    assert_eq!(
        gamma.frontmatter.dependencies,
        Some(vec!["beta".to_string()])
    );
}

#[test]
fn archive_roadmap_not_in_active_list() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "beta",
            title: "Beta",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();

    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(&store, "fbm", None, None).unwrap();
    let slugs: Vec<_> = roadmaps
        .iter()
        .map(|r| r.frontmatter.roadmap.as_str())
        .collect();
    assert_eq!(slugs, vec!["beta"]);
}

#[test]
fn list_archived_roadmaps_returns_archived() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();

    let archived = rdm_core::ops::roadmap::list_archived_roadmaps(&store, "fbm").unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].frontmatter.roadmap, "alpha");
}

#[test]
fn list_archived_roadmaps_empty() {
    let store = setup_with_project();
    let archived = rdm_core::ops::roadmap::list_archived_roadmaps(&store, "fbm").unwrap();
    assert!(archived.is_empty());
}

#[test]
fn list_archived_phases_returns_archived_phases() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "polish",
            title: "Polish",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();

    let phases = rdm_core::ops::roadmap::list_archived_phases(&store, "fbm", "alpha").unwrap();
    assert_eq!(phases.len(), 2);
    // Sorted by phase number.
    assert_eq!(phases[0].0, "phase-1-core");
    assert_eq!(phases[0].1.frontmatter.phase, 1);
    assert_eq!(phases[0].1.frontmatter.title, "Core");
    assert_eq!(phases[1].0, "phase-2-polish");
    assert_eq!(phases[1].1.frontmatter.phase, 2);
    assert_eq!(phases[1].1.frontmatter.title, "Polish");
}

#[test]
fn unarchive_roadmap_restores_files() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();
    assert!(!store.exists(&rdm_core::paths::roadmap_path("fbm", "alpha")));

    rdm_core::ops::roadmap::unarchive_roadmap(&mut store, "fbm", "alpha").unwrap();
    assert!(store.exists(&rdm_core::paths::roadmap_path("fbm", "alpha")));
    assert!(!store.exists(&rdm_core::paths::archived_roadmap_path("fbm", "alpha")));
}

#[test]
fn unarchive_roadmap_not_found() {
    let mut store = setup_with_project();
    let result = rdm_core::ops::roadmap::unarchive_roadmap(&mut store, "fbm", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn unarchive_roadmap_duplicate_slug() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    rdm_core::ops::roadmap::archive_roadmap(&mut store, "fbm", "alpha", true).unwrap();

    // Create a new active roadmap with the same slug
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha 2",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_core::ops::roadmap::unarchive_roadmap(&mut store, "fbm", "alpha");
    assert!(matches!(result, Err(Error::DuplicateSlug(ref s)) if s == "alpha"));
}

// -- Body-clobber guard tests for update_phase / update_task / update_roadmap --

#[test]
fn update_phase_empty_body_refused_when_existing_nonempty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let result = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set(String::new()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::BodyClobberRefused)));
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.body, "Existing body.\n");
}

#[test]
fn update_phase_empty_body_allowed_when_existing_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
fn update_task_empty_body_refused_when_existing_nonempty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix Bug",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: Some("Existing body."),
        },
    )
    .unwrap();
    let result = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set(String::new()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::BodyClobberRefused)));
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.body, "Existing body.\n");
}

#[test]
fn update_task_empty_body_allowed_with_flag() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix Bug",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: Some("Existing body."),
        },
    )
    .unwrap();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Existing body."),
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_core::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Set(String::new()),
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(result, Err(Error::BodyClobberRefused)));
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.body, "Existing body.\n");
}

#[test]
fn update_roadmap_empty_body_allowed_with_flag() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way",
            body: Some("Existing body."),
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_core::ops::roadmap::update_roadmap(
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

use rdm_core::ops::next::{NextActionable, next_actionable};

/// Creates `count` phases in a roadmap, returning nothing. Phases are numbered
/// 1..=count with stems `phase-N-pN`.
fn make_phases(store: &mut MemoryStore, roadmap: &str, count: u32) {
    for n in 1..=count {
        rdm_core::ops::phase::create_phase(
            store,
            rdm_core::ops::phase::CreatePhase {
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
    rdm_core::ops::phase::update_phase(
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

#[test]
fn next_actionable_fresh_roadmap_returns_phase_one() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 3);
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => {
            assert_eq!(p.number, 1);
            assert_eq!(p.stem, "phase-1-p1");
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
    set_status(&mut store, "two-way", "phase-1-p1", PhaseStatus::Done);
    set_status(&mut store, "two-way", "phase-2-p2", PhaseStatus::InProgress);
    // phase 3 left not-started
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    match result {
        NextActionable::Phase(p) => {
            assert_eq!(p.number, 2);
            assert_eq!(p.stem, "phase-2-p2");
            assert_eq!(p.status, PhaseStatus::InProgress);
        }
        other => panic!("expected Phase 2, got {other:?}"),
    }
}

#[test]
fn next_actionable_all_terminal_returns_nothing() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 2);
    set_status(&mut store, "two-way", "phase-1-p1", PhaseStatus::Done);
    set_status(&mut store, "two-way", "phase-2-p2", PhaseStatus::WontFix);
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    assert_eq!(result, NextActionable::Nothing);
}

#[test]
fn next_actionable_skips_non_actionable_non_terminal() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 3);
    set_status(
        &mut store,
        "two-way",
        "phase-1-p1",
        PhaseStatus::NeedsReview,
    );
    set_status(&mut store, "two-way", "phase-2-p2", PhaseStatus::Reviewed);
    set_status(&mut store, "two-way", "phase-3-p3", PhaseStatus::Blocked);
    let result = next_actionable(&store, "fbm", "two-way").unwrap();
    assert_eq!(result, NextActionable::Nothing);
}

#[test]
fn next_actionable_reviewed_phase_is_skipped_for_later_not_started() {
    let mut store = setup_with_roadmap();
    make_phases(&mut store, "two-way", 2);
    set_status(&mut store, "two-way", "phase-1-p1", PhaseStatus::Reviewed);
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "dep",
            title: "Dep",
            ..Default::default()
        },
    )
    .unwrap();
    make_phases(&mut store, "dep", 1);
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "two-way", "dep").unwrap();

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
    let mut doc = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    doc.frontmatter.dependencies = Some(vec!["ghost".to_string()]);
    rdm_core::io::write_roadmap(&mut store, "fbm", "two-way", &doc).unwrap();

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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "dep",
            title: "Dep",
            ..Default::default()
        },
    )
    .unwrap();
    make_phases(&mut store, "dep", 1);
    set_status(&mut store, "dep", "phase-1-p1", PhaseStatus::Done);
    rdm_core::ops::roadmap::add_dependency(&mut store, "fbm", "two-way", "dep").unwrap();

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
    rdm_core::ops::phase::set_phase_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-p1",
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
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
    assert_eq!(loaded.frontmatter.difficulty, Some(Difficulty::Hard));
    assert_eq!(loaded.frontmatter.model, Some(ModelTier::Large));
    assert_eq!(loaded.frontmatter.status, PhaseStatus::NotStarted);
}

#[test]
fn create_phase_with_estimate_explicit_model_wins_over_derive() {
    let mut store = setup_with_roadmap();
    // Hard would derive Large, but an explicit Small wins.
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let doc = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();

    let doc = rdm_core::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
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
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "svc",
            title: "Service",
            ..Default::default()
        },
    )
    .unwrap();

    let plain = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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

    let consolidated = rdm_core::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-2-svc",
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
    fn read(&self, path: &rdm_core::store::RelPath) -> rdm_core::kernel::Result<String> {
        self.inner.read(path)
    }

    fn exists(&self, path: &rdm_core::store::RelPath) -> bool {
        self.inner.exists(path)
    }

    fn list(
        &self,
        path: &rdm_core::store::RelPath,
    ) -> rdm_core::kernel::Result<Vec<rdm_core::store::DirEntry>> {
        self.inner.list(path)
    }

    fn write(
        &mut self,
        path: &rdm_core::store::RelPath,
        content: String,
    ) -> rdm_core::kernel::Result<()> {
        self.writes.push(path.as_str().to_string());
        self.inner.write(path, content)
    }

    fn delete(&mut self, path: &rdm_core::store::RelPath) -> rdm_core::kernel::Result<()> {
        self.inner.delete(path)
    }

    fn commit(&mut self) -> rdm_core::kernel::Result<()> {
        self.inner.commit()
    }

    fn discard(&mut self) {
        self.inner.discard();
    }
}

#[test]
fn update_phase_with_estimate_writes_phase_file_exactly_once() {
    let mut store = CountingStore::new(setup_with_roadmap());
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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

    rdm_core::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-1-core",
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
        store.writes_matching("phase-1-core"),
        1,
        "update_phase_with_estimate must write the phase file exactly once; writes: {:?}",
        store.writes
    );
}

#[test]
fn conditional_estimate_checks_entire_snapshot_and_unset_fields_before_writing() {
    use rdm_core::ops::phase::{apply_unset_phase_estimate, phase_estimate_snapshot};
    for change in ["body", "tags", "title", "difficulty", "model", "review_sha"] {
        let mut store = CountingStore::new(setup_with_roadmap());
        let original = rdm_core::ops::phase::create_phase(
            &mut store,
            rdm_core::ops::phase::CreatePhase {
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
        rdm_core::io::write_phase(&mut store, "fbm", "two-way", "phase-1-core", &changed).unwrap();
        let changed = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap();
        store.writes.clear();
        let result = apply_unset_phase_estimate(
            &mut store,
            "fbm",
            "two-way",
            "phase-1-core",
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
            rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-1-core").unwrap(),
            changed
        );
        if matches!(change, "difficulty" | "model") {
            let fresh = phase_estimate_snapshot(&changed).unwrap();
            assert!(matches!(
                apply_unset_phase_estimate(
                    &mut store,
                    "fbm",
                    "two-way",
                    "phase-1-core",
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
    use rdm_core::ops::phase::{apply_unset_phase_estimate, phase_estimate_snapshot};
    let mut store = CountingStore::new(setup_with_roadmap());
    let original = rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
        "phase-1-core",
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
    assert_eq!(store.writes_matching("phase-1-core"), 1);
}

// -- Title rename on update (Phase 5) --

#[test]
fn update_roadmap_title_updates_in_place() {
    let mut store = setup_with_roadmap();
    let updated = rdm_core::ops::roadmap::update_roadmap(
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
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter.title, "Renamed Roadmap");
    assert_eq!(loaded.frontmatter.roadmap, "two-way");
}

#[test]
fn update_roadmap_title_empty_rejected_leaves_title_untouched() {
    let mut store = setup_with_roadmap();
    let err = rdm_core::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Keep,
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Set("   ".to_string()),
    )
    .unwrap_err();
    assert!(matches!(err, Error::EmptyTitle));
    // Hard reject: the on-disk title is untouched.
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter.title, "Two-Way Players");
}

#[test]
fn update_roadmap_keep_title_preserves_existing() {
    let mut store = setup_with_roadmap();
    rdm_core::ops::roadmap::update_roadmap(
        &mut store,
        "fbm",
        "two-way",
        rdm_core::ops::BodyUpdate::Set("New body.\n".to_string()),
        rdm_core::ops::PriorityUpdate::Keep,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way").unwrap();
    assert_eq!(loaded.frontmatter.title, "Two-Way Players");
}

fn setup_with_phase() -> MemoryStore {
    let mut store = setup_with_roadmap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let updated = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-3-core",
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
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-3-core").unwrap();
    assert_eq!(loaded.frontmatter.title, "Renamed Phase");
    assert_eq!(loaded.frontmatter.phase, 3);
}

#[test]
fn update_phase_title_empty_rejected_leaves_title_untouched() {
    let mut store = setup_with_phase();
    let err = rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-3-core",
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
    assert!(matches!(err, Error::EmptyTitle));
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-3-core").unwrap();
    assert_eq!(loaded.frontmatter.title, "Core Valuation");
}

#[test]
fn update_phase_keep_title_preserves_existing() {
    let mut store = setup_with_phase();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "fbm",
        "two-way",
        "phase-3-core",
        Some(rdm_core::model::PhaseStatus::InProgress),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let loaded = rdm_core::io::load_phase(&store, "fbm", "two-way", "phase-3-core").unwrap();
    assert_eq!(loaded.frontmatter.title, "Core Valuation");
    assert_eq!(loaded.frontmatter.phase, 3);
}

#[test]
fn update_phase_with_estimate_title_updates_in_place() {
    let mut store = setup_with_phase();
    let updated = rdm_core::ops::phase::update_phase_with_estimate(
        &mut store,
        "fbm",
        "two-way",
        "phase-3-core",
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

fn setup_with_task() -> MemoryStore {
    let mut store = setup_with_project();
    rdm_core::ops::task::create_task(
        &mut store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            priority: Priority::High,
            ..Default::default()
        },
    )
    .unwrap();
    store
}

#[test]
fn update_task_title_updates_in_place() {
    let mut store = setup_with_task();
    let updated = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Set("Renamed Task".to_string()),
    )
    .unwrap();
    assert_eq!(updated.frontmatter.title, "Renamed Task");
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.title, "Renamed Task");
}

#[test]
fn update_task_title_empty_rejected_leaves_title_untouched() {
    let mut store = setup_with_task();
    let err = rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Set("\t\n ".to_string()),
    )
    .unwrap_err();
    assert!(matches!(err, Error::EmptyTitle));
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.title, "Fix the bug");
}

#[test]
fn update_task_keep_title_preserves_existing() {
    let mut store = setup_with_task();
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(rdm_core::model::TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.title, "Fix the bug");
}

// -- Review model write/load tests --

fn sample_review_doc(id: &str) -> Document<Review> {
    use chrono::TimeZone;
    Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }),
            state: ReviewState::Submitted,
            verdict: Some(Verdict::RequestChanges),
            created: chrono::Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
            submitted: Some(chrono::Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
            created_commit: Some("a1b2c3d".to_string()),
            comments: vec![ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                id: 1,
                doc: None,
                status: ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: Some(Anchor::TextQuote {
                    quote: "## Acceptance Criteria".to_string(),
                    prefix: "right?\n\n".to_string(),
                    suffix: "\n\n- [ ] Criterion".to_string(),
                }),
                body: "Tighten this section.".to_string(),
                reply: None,
            }],
            implements: None,
            change_branch: None,
            follows: None,
        },
        body: "Overall review summary.".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    }
}

#[test]
fn write_and_load_review() {
    let mut store = setup_with_project();
    let doc = sample_review_doc("2026-07-01-1430-a1b2");
    rdm_core::io::write_review(&mut store, "fbm", "2026-07-01-1430-a1b2", &doc).unwrap();
    let loaded = rdm_core::io::load_review(&store, "fbm", "2026-07-01-1430-a1b2").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, "Overall review summary.\n");
}

#[test]
fn list_reviews_returns_sorted() {
    let mut store = setup_with_project();
    for id in [
        "2026-07-01-1430-zz99",
        "2026-06-30-0900-aa11",
        "2026-07-01-0800-mm55",
    ] {
        let doc = sample_review_doc(id);
        rdm_core::io::write_review(&mut store, "fbm", id, &doc).unwrap();
    }
    let reviews = rdm_core::io::list_reviews(&store, "fbm").unwrap();
    assert_eq!(reviews.len(), 3);
    assert_eq!(reviews[0].0, "2026-06-30-0900-aa11");
    assert_eq!(reviews[1].0, "2026-07-01-0800-mm55");
    assert_eq!(reviews[2].0, "2026-07-01-1430-zz99");
    assert_eq!(reviews[0].1.frontmatter.id, "2026-06-30-0900-aa11");
}

// -- merge_tasks / set_task_close_reason tests --

/// Seeds a task in project `fbm` with the given tags and body via the create op.
fn seed_merge_task(store: &mut MemoryStore, slug: &str, tags: &[&str], body: &str) {
    rdm_core::ops::task::create_task(
        store,
        rdm_core::ops::task::CreateTask {
            project: "fbm",
            slug,
            title: slug,
            priority: Priority::Medium,
            tags: if tags.is_empty() {
                None
            } else {
                Some(tags.iter().map(|s| s.to_string()).collect())
            },
            body: Some(body),
        },
    )
    .unwrap();
}

#[test]
fn merge_unions_tags_appends_bodies_and_closes_sources() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &["bug"], "Survivor body.");
    seed_merge_task(&mut store, "dup-a", &["bug", "ui"], "Dup A body.");
    seed_merge_task(&mut store, "dup-b", &["backend"], "Dup B body.");

    let (survivor, closed) = rdm_core::ops::task::merge_tasks(
        &mut store,
        "fbm",
        "survivor",
        &["dup-a".to_string(), "dup-b".to_string()],
    )
    .unwrap();

    // Tags union survivor-first, then encounter order, no duplicates.
    assert_eq!(
        survivor.frontmatter.tags,
        Some(vec![
            "bug".to_string(),
            "ui".to_string(),
            "backend".to_string()
        ])
    );
    // Attributed bodies appended in --from order.
    assert!(survivor.frontmatter.status == TaskStatus::Open);
    assert!(survivor.body.contains("Survivor body."));
    assert!(survivor.body.contains("## Merged from task `dup-a`"));
    assert!(survivor.body.contains("Dup A body."));
    assert!(survivor.body.contains("## Merged from task `dup-b`"));
    assert!(survivor.body.contains("Dup B body."));
    let a_pos = survivor.body.find("Merged from task `dup-a`").unwrap();
    let b_pos = survivor.body.find("Merged from task `dup-b`").unwrap();
    assert!(a_pos < b_pos, "sources appended in --from order");

    // Sources closed wont-fix with superseded pointer + close_reason.
    assert_eq!(closed.len(), 2);
    for (doc, slug) in closed.iter().zip(["dup-a", "dup-b"]) {
        assert_eq!(doc.frontmatter.status, TaskStatus::WontFix);
        assert_eq!(
            doc.frontmatter.close_reason.as_deref(),
            Some("superseded by task/survivor")
        );
        assert!(doc.body.contains("Superseded by task `survivor`."));
        let reloaded = rdm_core::io::load_task(&store, "fbm", slug).unwrap();
        assert_eq!(reloaded.frontmatter.status, TaskStatus::WontFix);
        assert_eq!(
            reloaded.frontmatter.close_reason.as_deref(),
            Some("superseded by task/survivor")
        );
    }
}

#[test]
fn merge_single_source() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "dup", &["x"], "Dup.");

    let (survivor, closed) =
        rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()])
            .unwrap();
    assert_eq!(survivor.frontmatter.tags, Some(vec!["x".to_string()]));
    assert_eq!(closed.len(), 1);
    assert!(survivor.body.contains("## Merged from task `dup`"));
}

#[test]
fn merge_empty_source_body_appends_heading_only() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "empty", &[], "");

    let (survivor, _) =
        rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["empty".to_string()])
            .unwrap();
    assert!(survivor.body.contains("## Merged from task `empty`"));
    // Only the heading, no trailing body content section for the empty source.
    let after = survivor
        .body
        .split("## Merged from task `empty`")
        .nth(1)
        .unwrap();
    assert!(after.trim().is_empty());
}

#[test]
fn update_wont_fix_with_reason_persists() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "retire-me", &[], "Body.");

    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "retire-me",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let doc = rdm_core::ops::task::set_task_close_reason(
        &mut store,
        "fbm",
        "retire-me",
        rdm_core::ops::ReasonUpdate::Set("obsolete after redesign".to_string()),
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.close_reason.as_deref(),
        Some("obsolete after redesign")
    );

    let reloaded = rdm_core::io::load_task(&store, "fbm", "retire-me").unwrap();
    assert_eq!(reloaded.frontmatter.status, TaskStatus::WontFix);
    assert_eq!(
        reloaded.frontmatter.close_reason.as_deref(),
        Some("obsolete after redesign")
    );
}

#[test]
fn merge_into_self_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Body.");
    seed_merge_task(&mut store, "dup", &[], "Body.");
    let err = rdm_core::ops::task::merge_tasks(
        &mut store,
        "fbm",
        "survivor",
        &["dup".to_string(), "survivor".to_string()],
    )
    .unwrap_err();
    assert!(matches!(err, Error::TaskMergeIntoSelf(ref s) if s == "survivor"));
}

#[test]
fn merge_unknown_survivor_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "dup", &[], "Body.");
    let err = rdm_core::ops::task::merge_tasks(&mut store, "fbm", "ghost", &["dup".to_string()])
        .unwrap_err();
    assert!(matches!(err, Error::TaskNotFound(ref s) if s == "ghost"));
}

#[test]
fn merge_unknown_source_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Body.");
    let err =
        rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["ghost".to_string()])
            .unwrap_err();
    assert!(matches!(err, Error::TaskNotFound(ref s) if s == "ghost"));
    // Validate-before-mutate: the survivor is untouched.
    let survivor = rdm_core::io::load_task(&store, "fbm", "survivor").unwrap();
    assert_eq!(survivor.frontmatter.status, TaskStatus::Open);
}

#[test]
fn merge_empty_sources_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Body.");
    let err = rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &[]).unwrap_err();
    assert!(matches!(err, Error::TaskMergeNoSources));
}

#[test]
fn merged_sources_leave_active_list() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "dup", &[], "Dup.");
    rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()]).unwrap();

    let all = rdm_core::io::list_tasks(&store, "fbm").unwrap();
    let active =
        rdm_core::ops::task::filter_tasks(all.clone(), &rdm_core::ops::task::TaskFilter::default());
    let active_slugs: Vec<&str> = active.iter().map(|(s, _)| s.as_str()).collect();
    assert!(active_slugs.contains(&"survivor"));
    assert!(!active_slugs.contains(&"dup"));
    // But the retired source remains inspectable with provenance intact.
    let dup = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    assert_eq!(dup.frontmatter.status, TaskStatus::WontFix);
    assert_eq!(
        dup.frontmatter.close_reason.as_deref(),
        Some("superseded by task/survivor")
    );
}

#[test]
fn merge_is_idempotent() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &["bug"], "Survivor.");
    seed_merge_task(&mut store, "dup", &["ui"], "Dup.");

    rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()]).unwrap();
    let after_first = rdm_core::io::load_task(&store, "fbm", "survivor").unwrap();

    // Re-running the same merge is a no-op: no re-append, no tag re-union.
    let (survivor, closed) =
        rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()])
            .unwrap();
    assert!(closed.is_empty(), "already-merged source is skipped");
    assert_eq!(survivor.body, after_first.body);
    assert_eq!(survivor.frontmatter.tags, after_first.frontmatter.tags);
    assert_eq!(
        survivor.body.matches("## Merged from task `dup`").count(),
        1
    );
}

#[test]
fn re_retire_preserves_completed_and_reason() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "dup", &[], "Dup.");
    rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()]).unwrap();
    let first = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    let completed = first.frontmatter.completed;

    // Re-close the already-terminal source: completed date and reason survive.
    rdm_core::ops::task::update_task(
        &mut store,
        "fbm",
        "dup",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let after = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    assert_eq!(after.frontmatter.completed, completed);
    assert_eq!(
        after.frontmatter.close_reason.as_deref(),
        Some("superseded by task/survivor")
    );
}

#[test]
fn merge_source_superseded_by_different_survivor_is_not_skipped() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor-one", &[], "One.");
    seed_merge_task(&mut store, "survivor-two", &[], "Two.");
    seed_merge_task(&mut store, "dup", &["x"], "Dup.");

    // First fold dup into survivor-one.
    rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor-one", &["dup".to_string()])
        .unwrap();
    // Folding the same (now terminal) dup into a different survivor re-closes it
    // with the new pointer rather than skipping.
    let (survivor_two, closed) =
        rdm_core::ops::task::merge_tasks(&mut store, "fbm", "survivor-two", &["dup".to_string()])
            .unwrap();
    assert_eq!(closed.len(), 1);
    assert!(survivor_two.body.contains("## Merged from task `dup`"));
    let dup = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    assert_eq!(
        dup.frontmatter.close_reason.as_deref(),
        Some("superseded by task/survivor-two")
    );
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
        let doc = rdm_core::ops::phase::create_phase(
            &mut store,
            rdm_core::ops::phase::CreatePhase {
                project: "fbm",
                roadmap: "two-way",
                slug: &slug,
                title: &slug,
                number: Some(i as u32 + 1),
                ..Default::default()
            },
        )
        .unwrap();
        let stem = format!("phase-{}-{slug}", doc.frontmatter.phase);
        rdm_core::ops::phase::update_phase(
            &mut store,
            "fbm",
            "two-way",
            &stem,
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
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "idle",
            title: "Idle",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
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
    let all = rdm_core::ops::phase::list_phases(&store, "fbm", "two-way").unwrap();
    let expected: Vec<String> = all
        .iter()
        .filter(|(_, d)| d.frontmatter.status.is_active())
        .map(|(stem, _)| stem.clone())
        .collect();
    assert_eq!(expected.len(), 3);
    let kept: Vec<String> = rdm_core::ops::phase::filter_phases(
        all.clone(),
        &rdm_core::ops::phase::PhaseFilter { active: true },
    )
    .into_iter()
    .map(|(stem, _)| stem)
    .collect();
    assert_eq!(kept, expected);
    let every = rdm_core::ops::phase::filter_phases(
        all.clone(),
        &rdm_core::ops::phase::PhaseFilter::default(),
    );
    assert_eq!(every.len(), all.len());
}

/// Every task in `fbm` as a tree leaf, unfiltered.
fn every_task_leaf(store: &MemoryStore) -> Vec<rdm_core::tree::TaskLeaf> {
    rdm_core::io::list_tasks(store, "fbm")
        .unwrap()
        .into_iter()
        .map(|(slug, doc)| rdm_core::tree::TaskLeaf {
            slug,
            status: doc.frontmatter.status.to_string(),
        })
        .collect()
}

#[test]
fn build_tree_default_keeps_everything_and_carries_refs() {
    use rdm_core::tree::{TreeFilter, TreeNodeKind, build_tree};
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
    use rdm_core::tree::{TreeFilter, TreeNodeKind, build_tree};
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

    let active_phase = |s: &str| s.parse::<PhaseStatus>().unwrap().is_active();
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

// -- Pin: review targets and plan references read and render byte for byte
// as they did before review targets got their own type --

#[test]
fn review_and_plan_reference_frontmatter_renders_back_byte_for_byte() {
    let head = "a".repeat(40);
    let base = "b".repeat(40);
    let change = format!("change/{head}");
    let review = |target: &str, extra: &str, comments: &str| {
        format!(
            "---\nid: 2026-12-11-1200-abcd\nauthor: tester\ntarget:\n{target}state: draft\ncreated: 2026-12-11T12:00:00Z\n{extra}comments:{comments}---\n\nSummary.\n"
        )
    };
    let cases = [
        (
            review("  kind: roadmap\n  roadmap: auth\n", "", " []\n"),
            "roadmap/auth",
        ),
        (
            review(
                "  kind: phase\n  roadmap: auth\n  stem: phase-1-design\n",
                "",
                " []\n",
            ),
            "phase/auth/phase-1-design",
        ),
        (review("  kind: task\n  slug: t\n", "", " []\n"), "task/t"),
        (review("  kind: plan\n  slug: p\n", "", " []\n"), "plan/p"),
        (
            review(
                &format!("  kind: change\n  head: {head}\n  base: {base}\n"),
                "",
                " []\n",
            ),
            change.as_str(),
        ),
        (
            review(&format!("  kind: change\n  head: {head}\n"), "", " []\n"),
            change.as_str(),
        ),
    ];
    for (text, label) in cases {
        let doc = Document::<Review>::parse(&text).unwrap();
        assert_eq!(doc.frontmatter.target.label(), label);
        assert!(doc.frontmatter.implements.is_none());
        assert_eq!(doc.render().unwrap(), text, "{label}");
    }

    // A change review whose `implements` and comment `document` are spelled
    // bare and as a link: both read as plan `p`, and render as links.
    let target = format!("  kind: change\n  head: {head}\n  base: {base}\n");
    let comment = |document: &str| {
        format!(
            "\n- id: 1\n  status: open\n  anchor_state: whole-document\n  document: {document}\n  body: About the plan.\n"
        )
    };
    let bare = review(&target, "implements: plan/p\n", &comment("plan/p"));
    let canonical = review(&target, "implements: rdm:plan/p\n", &comment("rdm:plan/p"));
    for text in [&bare, &canonical] {
        let doc = Document::<Review>::parse(text).unwrap();
        assert_eq!(
            doc.frontmatter.implements.as_ref().map(|i| i.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(
            doc.frontmatter.comments[0]
                .document
                .as_ref()
                .map(|d| d.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(doc.render().unwrap(), canonical);
    }

    // A plan's `implements` and `supersedes`, spelled bare and as links.
    let plan = |implements: &str, supersedes: &str| {
        format!(
            "---\nproject: demo\nplan: p2\ntitle: P2\nimplements: {implements}\nsupersedes: {supersedes}\nstatus: draft\ncreated: 2026-12-11\nupdated: 2026-12-11\n---\n\nPlan.\n"
        )
    };
    let canonical = plan("rdm:phase/auth/phase-2-build", "rdm:plan/p");
    for text in [&plan("phase/auth/phase-2-build", "plan/p"), &canonical] {
        let doc = Document::<Plan>::parse(text).unwrap();
        assert_eq!(
            doc.frontmatter.implements.label(),
            "phase/auth/phase-2-build"
        );
        assert_eq!(
            doc.frontmatter.supersedes.as_ref().map(|s| s.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(doc.render().unwrap(), canonical);
    }
}

#[test]
fn review_and_run_references_are_refused_in_plan_and_review_frontmatter() {
    let head = "a".repeat(40);
    let plan = |implements: &str, supersedes: &str| {
        format!(
            "---\nproject: demo\nplan: p2\ntitle: P2\nimplements: {implements}\nsupersedes: {supersedes}\nstatus: draft\ncreated: 2026-12-11\nupdated: 2026-12-11\n---\n\nPlan.\n"
        )
    };
    let review = |implements: &str, document: &str| {
        format!(
            "---\nid: 2026-12-11-1200-abcd\nauthor: tester\ntarget:\n  kind: change\n  head: {head}\nstate: draft\ncreated: 2026-12-11T12:00:00Z\nimplements: {implements}\ncomments:\n- id: 1\n  status: open\n  anchor_state: whole-document\n  document: {document}\n  body: About the plan.\n---\n\nSummary.\n"
        )
    };
    let refused = |raw: &str, kind: &str| {
        format!(
            "'{raw}' is a {kind} reference; expected an item reference like rdm:phase/<roadmap>/<stem>, rdm:task/<slug>, or rdm:plan/<slug>"
        )
    };
    let problem = |err: Error| match err {
        Error::FrontmatterParse(e) => e.problem().to_string(),
        other => panic!("expected a frontmatter parse error, got {other:?}"),
    };
    for (raw, kind) in [
        ("rdm:review/2026-12-11-1200-abcd", "review"),
        ("review/2026-12-11-1200-abcd", "review"),
        ("rdm:run/2026-12-11-1200-abcd", "run"),
        ("run/2026-12-11-1200-abcd", "run"),
    ] {
        let expected = refused(raw, kind);
        for (field, text) in [
            ("plan implements", plan(raw, "plan/p")),
            ("plan supersedes", plan("task/t", raw)),
        ] {
            let err = Document::<Plan>::parse(&text).unwrap_err();
            assert_eq!(problem(err), expected, "{field}: {raw}");
        }
        for (field, text) in [
            ("review implements", review(raw, "plan/p")),
            ("comment document", review("plan/p", raw)),
        ] {
            let err = Document::<Review>::parse(&text).unwrap_err();
            assert_eq!(problem(err), expected, "{field}: {raw}");
        }
    }
}
