//! Promoting a task to a roadmap, and consolidating one into a roadmap as a
//! phase. The task is real in the store, and its operations are served from
//! the store's typed view by the `test-support` stand-in
//! ([`StoreItems`]), as a host with the tasks extension would serve them —
//! so these exercise promote reading the task through `task.get` and
//! writing the consolidated one through `task.fold-into`.

use jiff::civil::date;
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::model::Priority;
use rdm_ext_roadmaps::Error;
use rdm_ext_roadmaps::promote::{consolidate_task, promote_task};
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_extkit::test_support::StoreItems;
use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::store::{MemoryStore, RelPath, Store};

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

const PROJECT: &str = "fbm";

/// Top-level keys no frontmatter type declares, as another tool might
/// write them.
const BLOCK: &str = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

fn setup() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "FBM").unwrap();
    store
}

fn task(title: &str, status: TaskStatus, tags: Option<Vec<String>>, body: &str) -> Document<Task> {
    Document {
        frontmatter: Task {
            project: PROJECT.to_string(),
            title: title.to_string(),
            status,
            priority: Priority::High,
            created: date(2026, 3, 15),
            tags,
            fingerprints: None,
            completed: status.is_terminal().then(|| date(2026, 3, 16)),
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: body.to_string(),
        unknown: UnknownKeys::default(),
    }
}

fn write_task(store: &mut MemoryStore, slug: &str, doc: &Document<Task>) {
    rdm_ext_tasks::io::write_task(store, PROJECT, slug, doc).unwrap();
}

fn roadmap(store: &mut MemoryStore, slug: &str) {
    seed_roadmap(
        store,
        SeedRoadmap {
            project: PROJECT,
            slug,
            title: "Theme Roadmap",
            body: None,
            priority: None,
            tags: None,
        },
    )
    .unwrap();
}

/// Where the frontmatter of `content` ends: the start of the line of its
/// closing `---`.
fn frontmatter_end(content: &str) -> usize {
    content[3..].find("\n---\n").unwrap() + 4
}

/// The frontmatter of the document stored at `path`, without its
/// delimiters.
fn stored_frontmatter(store: &impl Store, path: &RelPath) -> String {
    let content = store.read(path).unwrap();
    content[4..frontmatter_end(&content)].to_string()
}

// -- promote --

#[test]
fn promote_task_to_roadmap() {
    let mut store = setup();
    write_task(
        &mut store,
        "big-feature",
        &task(
            "Big Feature",
            TaskStatus::Open,
            Some(vec!["infra".to_string()]),
            "Task body content.\n",
        ),
    );

    let roadmap_doc = promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "big-feature",
        "big-feature-rm",
    )
    .unwrap();
    assert_eq!(roadmap_doc.frontmatter.title, "Big Feature");
    assert_eq!(roadmap_doc.frontmatter.roadmap, "big-feature-rm");
    assert_eq!(roadmap_doc.frontmatter.phases, vec!["big-feature"]);

    // The task file is removed.
    assert!(!store.exists(&rdm_ext_tasks::kind::task_path(PROJECT, "big-feature")));

    // The roadmap keeps the task's metadata in its body.
    let loaded_rm = rdm_ext_roadmaps::io::load_roadmap(&store, PROJECT, "big-feature-rm").unwrap();
    assert_eq!(loaded_rm.frontmatter.title, "Big Feature");
    assert!(loaded_rm.body.contains("priority: high"));
    assert!(loaded_rm.body.contains("created: 2026-03-15"));
    assert!(loaded_rm.body.contains("tags: infra"));

    let loaded_phase =
        rdm_ext_roadmaps::io::load_phase(&store, PROJECT, "big-feature-rm", "big-feature").unwrap();
    assert_eq!(loaded_phase.frontmatter.title, "Big Feature");
    assert_eq!(loaded_phase.body, "Task body content.\n");
    // The task's tags carry onto the seed phase too.
    assert_eq!(
        loaded_phase.frontmatter.tags,
        Some(vec!["infra".to_string()])
    );
}

#[test]
fn promote_task_not_found() {
    let mut store = setup();
    let result = promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "nope",
        "rm-slug",
    );
    assert!(matches!(result, Err(Error::TaskNotFound(_))));
}

#[test]
fn promote_task_duplicate_roadmap() {
    let mut store = setup();
    write_task(
        &mut store,
        "my-task",
        &task("Task", TaskStatus::Open, None, ""),
    );
    roadmap(&mut store, "existing-rm");
    let result = promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "my-task",
        "existing-rm",
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::DuplicateSlug(_)))
    ));
}

#[test]
fn promote_task_moves_unknown_frontmatter_onto_the_phase() {
    let mut store = setup();
    write_task(
        &mut store,
        "fix",
        &task("fix", TaskStatus::Open, None, "Body.\n"),
    );
    let path = rdm_ext_tasks::kind::task_path(PROJECT, "fix");
    // A key a task does not declare and a phase does: the phase reads it
    // itself, so it is not carried over.
    let content = store.read(&path).unwrap();
    let end = frontmatter_end(&content);
    let content = format!(
        "{}difficulty: hard\n{BLOCK}{}",
        &content[..end],
        &content[end..]
    );
    store.write(&path, content).unwrap();

    promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "fix",
        "fix-map",
    )
    .unwrap();

    let phase_path = rdm_ext_roadmaps::kind::phase_path(PROJECT, "fix-map", "fix");
    let frontmatter = stored_frontmatter(&store, &phase_path);
    assert!(frontmatter.starts_with("phase: 1\n"), "{frontmatter}");
    assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    assert!(!frontmatter.contains("difficulty"), "{frontmatter}");
    let phase = rdm_ext_roadmaps::io::load_phase(&store, PROJECT, "fix-map", "fix").unwrap();
    assert_eq!(phase.frontmatter.difficulty, None);
}

#[test]
fn promoting_a_task_leaves_its_fingerprints_behind() {
    let mut store = setup();
    let mut doc = task("fix", TaskStatus::Open, None, "Body.\n");
    doc.frontmatter.fingerprints = Some(vec!["RULE-1:src/a.rs:f".to_string()]);
    write_task(&mut store, "fix", &doc);

    promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "fix",
        "fix-map",
    )
    .unwrap();

    let phase_path = rdm_ext_roadmaps::kind::phase_path(PROJECT, "fix-map", "fix");
    let frontmatter = stored_frontmatter(&store, &phase_path);
    assert!(!frontmatter.contains("fingerprints"), "{frontmatter}");
    assert!(!store.exists(&rdm_ext_tasks::kind::task_path(PROJECT, "fix")));
}

#[test]
fn promote_task_writes_links_and_raises_min_rdm_version() {
    let mut store = setup();
    write_task(
        &mut store,
        "fix",
        &task("fix", TaskStatus::Open, None, "Body.\n"),
    );

    promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "fix",
        "fix-map",
    )
    .unwrap();

    let roadmap = store
        .read(&rdm_ext_roadmaps::kind::roadmap_path(PROJECT, "fix-map"))
        .unwrap();
    assert!(roadmap.contains("- rdm:phase/fix-map/fix\n"), "{roadmap}");
    let config = rdm_core::io::load_config(&store).unwrap();
    assert_eq!(
        config.min_rdm_version,
        Some(rdm_core::config::links_min_rdm_version().to_string())
    );
}

#[test]
fn promote_task_refuses_an_unknown_alias_to_a_key_the_phase_declares_and_writes_nothing() {
    let mut store = setup();
    write_task(
        &mut store,
        "fix",
        &task("fix", TaskStatus::Open, None, "Body.\n"),
    );
    let path = rdm_ext_tasks::kind::task_path(PROJECT, "fix");
    // Both keys are unknown to a task; `difficulty` is a phase's own, which
    // rdm writes without its anchor, so `copy` cannot follow it.
    let content = store.read(&path).unwrap();
    let close = frontmatter_end(&content);
    let content = format!(
        "{}difficulty: &d hard\ncopy: *d\n{}",
        &content[..close],
        &content[close..]
    );
    store.write(&path, content.clone()).unwrap();
    store.commit().unwrap();

    let Err(Error::Core(CoreError::FrontmatterParse(err))) = promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "fix",
        "fix-map",
    ) else {
        panic!("expected a FrontmatterParse error");
    };
    assert!(err.problem().contains("`copy`"), "{err}");
    assert!(err.problem().contains("`*d`"), "{err}");

    assert!(!store.exists(&rdm_ext_roadmaps::kind::roadmap_path(PROJECT, "fix-map")));
    assert!(!store.exists(&rdm_ext_roadmaps::kind::phase_path(
        PROJECT, "fix-map", "fix"
    )));
    assert_eq!(store.read(&path).unwrap(), content);
}

/// `kinds` with its `task` kind declaring no frontmatter keys.
fn without_task_keys(kinds: &rdm_kernel::kind::KindRegistry) -> rdm_kernel::kind::KindRegistry {
    let mut out = rdm_kernel::kind::KindRegistry::new();
    for kind in kinds.kinds() {
        let mut spec = *kind.spec();
        if spec.name == rdm_core::vocabulary::TASK {
            spec.hooks.declared_keys = None;
        }
        out.register(spec).unwrap();
    }
    out
}

#[test]
fn promote_task_refuses_a_task_kind_that_declares_no_keys() {
    let mut store = setup();
    write_task(
        &mut store,
        "fix",
        &task("fix", TaskStatus::Open, None, "Body.\n"),
    );
    store.commit().unwrap();
    let path = rdm_ext_tasks::kind::task_path(PROJECT, "fix");
    let content = store.read(&path).unwrap();
    let kinds = without_task_keys(kinds());

    let result = promote_task(
        &mut StoreItems::new(&mut store, &kinds),
        PROJECT,
        "fix",
        "fix-map",
    );
    assert!(
        matches!(result, Err(Error::TaskKeysUndeclared)),
        "{result:?}"
    );

    assert!(!store.exists(&rdm_ext_roadmaps::kind::roadmap_path(PROJECT, "fix-map")));
    assert!(!store.exists(&rdm_ext_roadmaps::kind::phase_path(
        PROJECT, "fix-map", "fix"
    )));
    assert_eq!(store.read(&path).unwrap(), content);
}

// -- consolidate --

#[test]
fn consolidate_appends_phase_with_number_body_tags_and_provenance() {
    let mut store = setup();
    roadmap(&mut store, "theme-rm");
    seed_phase(
        &mut store,
        SeedPhase {
            project: PROJECT,
            roadmap: "theme-rm",
            slug: "existing",
            title: "Existing Phase",
            ..Default::default()
        },
    )
    .unwrap();
    write_task(
        &mut store,
        "fold-me",
        &task(
            "Fold Me",
            TaskStatus::Open,
            Some(vec!["infra".to_string()]),
            "Original task body.",
        ),
    );

    let mut items = StoreItems::new(&mut store, kinds());
    let (phase_doc, task_record) =
        consolidate_task(&mut items, PROJECT, "fold-me", "theme-rm", None).unwrap();
    // The task's write is the host's `task.fold-into`, and the last call.
    assert_eq!(
        items.calls.last().map(String::as_str),
        Some(
            r#"task.fold-into {"project":"fbm","roadmap":"theme-rm","slug":"fold-me","stem":"fold-me"}"#
        )
    );

    assert_eq!(phase_doc.frontmatter.phase, 2);
    assert_eq!(phase_doc.frontmatter.title, "Fold Me");
    assert_eq!(phase_doc.frontmatter.tags, Some(vec!["infra".to_string()]));
    assert!(phase_doc.body.contains("Consolidated from task `fold-me`"));
    assert!(phase_doc.body.contains("Original task body."));

    let loaded_rm = rdm_ext_roadmaps::io::load_roadmap(&store, PROJECT, "theme-rm").unwrap();
    assert_eq!(
        loaded_rm.frontmatter.phases,
        vec!["phase-1-existing".to_string(), "fold-me".to_string()]
    );

    assert_eq!(task_record.status, TaskStatus::Done.to_string());
    assert!(task_record.completed.is_some());
    assert!(task_record.body.contains("Original task body."));
    assert!(task_record.body.contains("as `fold-me`"));
    assert!(task_record.body.contains("theme-rm"));

    let reloaded_task = rdm_ext_tasks::io::load_task(&store, PROJECT, "fold-me").unwrap();
    assert_eq!(reloaded_task.frontmatter.status, TaskStatus::Done);
    assert!(reloaded_task.frontmatter.completed.is_some());
    assert!(reloaded_task.body.contains("Original task body."));
    assert!(reloaded_task.body.contains("as `fold-me`"));
}

#[test]
fn consolidate_into_empty_roadmap_creates_phase_1() {
    let mut store = setup();
    roadmap(&mut store, "empty-rm");
    write_task(
        &mut store,
        "solo-task",
        &task("Solo Task", TaskStatus::Open, None, "Body."),
    );

    let (phase_doc, _) = consolidate_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "solo-task",
        "empty-rm",
        None,
    )
    .unwrap();
    assert_eq!(phase_doc.frontmatter.phase, 1);
}

#[test]
fn consolidate_with_body_override() {
    let mut store = setup();
    roadmap(&mut store, "theme-rm");
    write_task(
        &mut store,
        "override-task",
        &task("Override Task", TaskStatus::Open, None, "Original body."),
    );

    let (phase_doc, _) = consolidate_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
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
    let mut store = setup();
    roadmap(&mut store, "theme-rm");
    write_task(
        &mut store,
        "no-tags-task",
        &task("No Tags Task", TaskStatus::Open, None, ""),
    );

    let (phase_doc, _) = consolidate_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "no-tags-task",
        "theme-rm",
        None,
    )
    .unwrap();
    assert_eq!(phase_doc.frontmatter.tags, None);
}

#[test]
fn consolidate_missing_task_errors() {
    let mut store = setup();
    roadmap(&mut store, "theme-rm");

    let result = consolidate_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "nope",
        "theme-rm",
        None,
    );
    assert!(matches!(result, Err(Error::TaskNotFound(_))));

    let loaded_rm = rdm_ext_roadmaps::io::load_roadmap(&store, PROJECT, "theme-rm").unwrap();
    assert!(loaded_rm.frontmatter.phases.is_empty());
}

#[test]
fn consolidate_missing_roadmap_errors() {
    let mut store = setup();
    write_task(
        &mut store,
        "untouched-task",
        &task("Untouched Task", TaskStatus::Open, None, "Keep me."),
    );

    let mut items = StoreItems::new(&mut store, kinds());
    let result = consolidate_task(
        &mut items,
        PROJECT,
        "untouched-task",
        "does-not-exist",
        None,
    );
    assert!(matches!(result, Err(Error::RoadmapNotFound(_))));
    assert!(!items.calls.iter().any(|c| c.starts_with("task.fold-into")));

    let reloaded = rdm_ext_tasks::io::load_task(&store, PROJECT, "untouched-task").unwrap();
    assert_eq!(reloaded.frontmatter.status, TaskStatus::Open);
    assert!(reloaded.body.contains("Keep me."));
}

#[test]
fn consolidate_already_terminal_task_errors() {
    for status in [TaskStatus::Done, TaskStatus::WontFix] {
        let mut store = setup();
        roadmap(&mut store, "theme-rm");
        write_task(
            &mut store,
            "terminal-task",
            &task("Terminal Task", status, None, "Body."),
        );

        let mut items = StoreItems::new(&mut store, kinds());
        let result = consolidate_task(&mut items, PROJECT, "terminal-task", "theme-rm", None);
        assert!(
            matches!(result, Err(Error::TaskAlreadyConsolidated(_))),
            "expected TaskAlreadyConsolidated for status {status:?}, got {result:?}"
        );
        assert!(!items.calls.iter().any(|c| c.starts_with("task.fold-into")));

        let loaded_rm = rdm_ext_roadmaps::io::load_roadmap(&store, PROJECT, "theme-rm").unwrap();
        assert!(loaded_rm.frontmatter.phases.is_empty());
        assert!(!store.exists(&rdm_ext_roadmaps::kind::phase_path(
            PROJECT,
            "theme-rm",
            "terminal-task"
        )));
    }
}

#[test]
fn promote_writes_the_phase_under_the_task_slug() {
    let mut store = setup();
    write_task(
        &mut store,
        "big-feature",
        &task("Big Feature", TaskStatus::Open, None, "Body.\n"),
    );
    let doc = promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "big-feature",
        "rm",
    )
    .unwrap();
    assert_eq!(doc.frontmatter.phases, ["big-feature"]);
    let path = rdm_ext_roadmaps::kind::phase_path(PROJECT, "rm", "big-feature");
    assert!(store.read(&path).unwrap().starts_with("---\nphase: 1\n"));
}

#[test]
fn promoting_a_task_named_roadmap_is_refused_and_writes_nothing() {
    let mut store = setup();
    write_task(
        &mut store,
        "roadmap",
        &task("Roadmap", TaskStatus::Open, None, "Body.\n"),
    );
    let result = promote_task(
        &mut StoreItems::new(&mut store, kinds()),
        PROJECT,
        "roadmap",
        "rm",
    );
    assert!(
        matches!(
            result,
            Err(Error::ReservedPhaseSlug { ref slug, ref document })
                if slug == "roadmap" && document == "roadmap/rm"
        ),
        "{result:?}"
    );
    assert!(store.exists(&rdm_ext_tasks::kind::task_path(PROJECT, "roadmap")));
    assert!(!store.exists(&rdm_ext_roadmaps::kind::roadmap_path(PROJECT, "rm")));
}

#[test]
fn promoting_or_consolidating_a_task_named_by_a_number_is_refused_and_writes_nothing() {
    let mut store = setup();
    roadmap(&mut store, "theme-rm");
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: PROJECT,
            roadmap: "theme-rm",
            slug: "first",
            title: "First",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    // `7` names no phase of either roadmap and `1` names theme-rm's first.
    for slug in ["7", "1"] {
        write_task(
            &mut store,
            slug,
            &task("T", TaskStatus::Open, None, "Body."),
        );
    }
    for slug in ["7", "1"] {
        let promoted = promote_task(
            &mut StoreItems::new(&mut store, kinds()),
            PROJECT,
            slug,
            "rm",
        );
        assert!(
            matches!(promoted, Err(Error::NumericPhaseSlug(ref s)) if s == slug),
            "promote {slug}: {promoted:?}"
        );
        let mut items = StoreItems::new(&mut store, kinds());
        let consolidated = consolidate_task(&mut items, PROJECT, slug, "theme-rm", None);
        assert!(
            matches!(consolidated, Err(Error::NumericPhaseSlug(ref s)) if s == slug),
            "consolidate {slug}: {consolidated:?}"
        );
        assert!(!items.calls.iter().any(|c| c.starts_with("task.fold-into")));
        assert!(store.exists(&rdm_ext_tasks::kind::task_path(PROJECT, slug)));
        assert!(!store.exists(&rdm_ext_roadmaps::kind::phase_path(
            PROJECT, "theme-rm", slug
        )));
    }
    assert!(!store.exists(&rdm_ext_roadmaps::kind::roadmap_path(PROJECT, "rm")));
    let theme = rdm_ext_roadmaps::io::load_roadmap(&store, PROJECT, "theme-rm").unwrap();
    assert_eq!(theme.frontmatter.phases, ["first"]);
}

#[test]
fn consolidate_writes_the_phase_under_the_task_slug() {
    let mut store = setup();
    roadmap(&mut store, "theme-rm");
    write_task(
        &mut store,
        "fold-me",
        &task("Fold Me", TaskStatus::Open, None, "Body."),
    );
    let mut items = StoreItems::new(&mut store, kinds());
    consolidate_task(&mut items, PROJECT, "fold-me", "theme-rm", None).unwrap();
    assert_eq!(
        items.calls.last().map(String::as_str),
        Some(
            r#"task.fold-into {"project":"fbm","roadmap":"theme-rm","slug":"fold-me","stem":"fold-me"}"#
        )
    );
    let path = rdm_ext_roadmaps::kind::phase_path(PROJECT, "theme-rm", "fold-me");
    assert!(store.read(&path).unwrap().starts_with("---\nphase: 1\n"));
}

#[test]
fn consolidate_refuses_a_taken_slug_and_a_legacy_stem_claiming_it_distinctly() {
    let mut store = setup();
    roadmap(&mut store, "theme-rm");
    seed_phase(
        &mut store,
        SeedPhase {
            project: PROJECT,
            roadmap: "theme-rm",
            slug: "legacy",
            title: "Legacy",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        &mut store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: PROJECT,
            roadmap: "theme-rm",
            slug: "fresh",
            title: "Fresh",
            ..Default::default()
        },
    )
    .unwrap();
    for slug in ["legacy", "fresh"] {
        write_task(
            &mut store,
            slug,
            &task("T", TaskStatus::Open, None, "Body."),
        );
    }
    let mut items = StoreItems::new(&mut store, kinds());

    let taken = consolidate_task(&mut items, PROJECT, "fresh", "theme-rm", None);
    assert!(
        matches!(taken, Err(Error::Core(CoreError::DuplicateSlug(ref s))) if s == "fresh"),
        "{taken:?}"
    );
    let shadowed = consolidate_task(&mut items, PROJECT, "legacy", "theme-rm", None);
    assert!(
        matches!(
            shadowed,
            Err(Error::PhaseSlugShadowsLegacyStem { ref slug, ref stem })
                if slug == "legacy" && stem == "phase-1-legacy"
        ),
        "{shadowed:?}"
    );
    assert!(!items.calls.iter().any(|c| c.starts_with("task.fold-into")));
}
