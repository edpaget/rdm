//! Search and the backlog report read tasks only through the host's
//! `task.records`, and roadmaps with their phases only through its
//! `roadmap.records`: each item here exists only in the `test-support`
//! stand-in, never in the store. A host that offers no such operations
//! leaves those items out rather than failing.

use rdm_ext_search::backlog::{ReportOptions, report};
use rdm_ext_search::search::{SearchFilter, search};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::MemoryStore;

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

fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    store
}

fn hosted_task() -> Task {
    let mut task = Task::new("lantern", "open");
    task.title = "Polish the brass";
    task.body = "The lantern needs a new wick.";
    task
}

fn every_hit() -> SearchFilter {
    SearchFilter {
        min_score_ratio: Some(0.0),
        ..SearchFilter::default()
    }
}

#[test]
fn search_finds_a_task_only_the_host_knows_by_its_body() {
    let (stub, calls) = ItemsStub::new(Items::tasks(vec![hosted_task()]));
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let results = search(&mut hosted, kinds(), "wick", &every_hit()).unwrap();
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].kind, "task");
    assert_eq!(results[0].identifier, "lantern");
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.records {"project":"demo"}"#,
            r#"roadmap.records {"lenient":true,"project":"demo"}"#
        ]
    );
}

#[test]
fn the_backlog_reports_a_task_only_the_host_knows_as_stale() {
    let (stub, calls) = ItemsStub::new(Items::tasks(vec![hosted_task()]));
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let report = report(&mut hosted, kinds(), "demo", &ReportOptions::default()).unwrap();
    assert_eq!(report.stale_tasks.len(), 1, "{report:?}");
    assert_eq!(report.stale_tasks[0].slug, "lantern");
    assert_eq!(report.stale_tasks[0].title, "Polish the brass");
    // One read serves the stale, duplicate and tag sections alike.
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.records {"project":"demo"}"#,
            r#"roadmap.records {"project":"demo"}"#
        ]
    );
}

#[test]
fn a_host_without_task_operations_searches_and_reports_no_tasks() {
    let mut host = ExtensionHost::builder(kinds()).build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    assert!(
        search(&mut hosted, kinds(), "", &every_hit())
            .unwrap()
            .is_empty()
    );
    let report = report(&mut hosted, kinds(), "demo", &ReportOptions::default()).unwrap();
    assert!(report.stale_tasks.is_empty());
    assert!(report.tag_clusters.is_empty());
}

#[test]
fn a_failing_task_read_fails_the_backlog_with_the_operation_s_error() {
    let mut items = Items::tasks(vec![hosted_task()]);
    items.unreadable.push("task/lantern");
    let (stub, _) = ItemsStub::new(items);
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = report(&mut hosted, kinds(), "demo", &ReportOptions::default()).unwrap_err();
    let rdm_ext_search::Error::Host(err) = err else {
        panic!("a host error, not {err:?}");
    };
    assert_eq!(err.code, "items-stub.frontmatter-parse");
}

fn phase(roadmap: &'static str, number: u32, stem: &'static str, status: &'static str) -> Phase {
    Phase {
        roadmap,
        number,
        stem,
        status,
        started_head: None,
    }
}

#[test]
fn search_finds_a_roadmap_and_phase_only_the_host_knows_by_their_bodies() {
    let (mut stub, calls) = ItemsStub::new(Items {
        phases: vec![phase("harbor", 1, "phase-1-lamp", "in-progress")],
        ..Items::default()
    });
    stub.bodies = vec![
        ("roadmap/harbor", "Keep the lighthouse wick trimmed."),
        ("phase/harbor/phase-1-lamp", "Trim the wick before dusk."),
    ];
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let results = search(&mut hosted, kinds(), "wick", &every_hit()).unwrap();
    let mut hits: Vec<(&str, &str, Option<&str>)> = results
        .iter()
        .map(|r| (r.kind.as_str(), r.identifier.as_str(), r.status.as_deref()))
        .collect();
    hits.sort_unstable();
    assert_eq!(
        hits,
        [
            ("phase", "harbor/phase-1-lamp", Some("in-progress")),
            ("roadmap", "harbor", None)
        ]
    );
    // One read serves the roadmap and phase searches alike.
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.records {"project":"demo"}"#,
            r#"roadmap.records {"lenient":true,"project":"demo"}"#
        ]
    );
}

#[test]
fn a_roadmap_whose_phases_cannot_be_read_is_searched_without_them() {
    let (mut stub, _) = ItemsStub::new(Items {
        phases: vec![phase("harbor", 1, "phase-1-lamp", "in-progress")],
        unreadable: vec!["phase/harbor/phase-1-lamp"],
        ..Items::default()
    });
    stub.bodies = vec![
        ("roadmap/harbor", "Keep the lighthouse wick trimmed."),
        ("phase/harbor/phase-1-lamp", "Trim the wick before dusk."),
    ];
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let results = search(&mut hosted, kinds(), "wick", &every_hit()).unwrap();
    let hits: Vec<(&str, &str)> = results
        .iter()
        .map(|r| (r.kind.as_str(), r.identifier.as_str()))
        .collect();
    assert_eq!(hits, [("roadmap", "harbor")]);
}

#[test]
fn the_backlog_reports_a_done_roadmap_only_the_host_knows_as_archivable() {
    let (stub, _) = ItemsStub::new(Items {
        phases: vec![
            phase("finished", 1, "phase-1-built", "done"),
            phase("finished", 2, "phase-2-dropped", "wont-fix"),
            phase("underway", 1, "phase-1-open", "in-progress"),
        ],
        empty_roadmaps: vec!["empty"],
        ..Items::default()
    });
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let report = report(&mut hosted, kinds(), "demo", &ReportOptions::default()).unwrap();
    assert_eq!(report.archivable_roadmaps.len(), 1, "{report:?}");
    assert_eq!(report.archivable_roadmaps[0].roadmap, "finished");
    assert_eq!(report.archivable_roadmaps[0].title, "finished");
    assert_eq!(report.archivable_roadmaps[0].phase_count, 2);
}

#[test]
fn a_failing_roadmap_read_fails_the_backlog_with_the_operation_s_error() {
    let (stub, _) = ItemsStub::new(Items {
        phases: vec![phase("finished", 1, "phase-1-built", "done")],
        unreadable: vec!["phase/finished/phase-1-built"],
        ..Items::default()
    });
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = report(&mut hosted, kinds(), "demo", &ReportOptions::default()).unwrap_err();
    let rdm_ext_search::Error::Host(err) = err else {
        panic!("a host error, not {err:?}");
    };
    assert_eq!(err.code, "items-stub.frontmatter-parse");
}

#[test]
fn search_finds_a_review_only_the_host_knows_by_a_comment_body() {
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::ReviewTarget;
    use rdm_extkit::test_support::{PlanReviewStub, StubReview};
    let review = StubReview {
        body: "Looks right.",
        comments: vec!["The gasket leaks."],
        ..StubReview::new(
            "2026-09-13-1000-host",
            ReviewTarget::Item(ItemRef::Task {
                slug: "lantern".to_string(),
            }),
        )
    };
    let (stub, calls) = PlanReviewStub::new(Vec::new(), vec![review]);
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let results = search(&mut hosted, kinds(), "gasket", &every_hit()).unwrap();
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].kind, "review");
    assert_eq!(results[0].identifier, "2026-09-13-1000-host");
    assert_eq!(results[0].title, "review of task/lantern");
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"review.records {"project":"demo"}"#]
    );
}

#[test]
fn a_review_that_cannot_be_read_fails_search_query_with_the_reviews_error() {
    use rdm_extkit::test_support::{PlanReviewStub, unreadable_record_error};
    let (mut stub, _) = PlanReviewStub::new(Vec::new(), Vec::new());
    stub.unreadable = vec!["review/2026-09-13-1000-brkn"];
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(rdm_ext_search::SearchExtension::new()))
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let context = CallContext::new(None);
    let err = host
        .call(
            rdm_host::Ports::new(&mut store, &context),
            "search.query",
            serde_json::json!({ "query": "gasket" }),
        )
        .map(|outcome| outcome.output)
        .map_err(rdm_host::ExtensionError::from)
        .unwrap_err();
    assert_eq!(err.code, "reviews.frontmatter-parse", "{err:?}");
    assert_eq!(err, unreadable_record_error("review/2026-09-13-1000-brkn"));
}

#[test]
fn a_filter_that_leaves_reviews_out_never_reads_them() {
    use rdm_core::item_ref::ItemKind;
    use rdm_ext_search::search::ItemStatus;
    use rdm_extkit::test_support::PlanReviewStub;
    // An unreadable review fails every search that reads reviews, so a
    // search whose filter leaves reviews out succeeds only by never reading
    // them.
    let filters = [
        (
            "--type task",
            SearchFilter {
                kinds: vec![ItemKind::Task],
                ..every_hit()
            },
        ),
        (
            "--status open",
            SearchFilter {
                status: Some(ItemStatus {
                    value: "open".to_string(),
                    phase: false,
                    task: true,
                }),
                ..every_hit()
            },
        ),
        (
            "--tag bug",
            SearchFilter {
                tags: Some(vec!["bug".to_string()]),
                ..every_hit()
            },
        ),
    ];
    for (name, filter) in filters {
        let (mut stub, calls) = PlanReviewStub::new(Vec::new(), Vec::new());
        stub.unreadable = vec!["review/2026-09-13-1000-brkn"];
        let mut host = ExtensionHost::builder(kinds())
            .extension(Box::new(stub))
            .build();
        let mut store = store();
        let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
        search(&mut hosted, kinds(), "gasket", &filter)
            .unwrap_or_else(|e| panic!("{name} reads no review, so it must not fail: {e:?}"));
        let calls = calls.lock().unwrap();
        assert!(
            !calls.iter().any(|call| call.starts_with("review.records ")),
            "{name} read reviews: {calls:?}"
        );
    }
}
