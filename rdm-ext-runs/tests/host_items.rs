//! A run reads the item it drives only through the host's item
//! operations — a task through `task.get`, a roadmap through `roadmap.get`
//! and a unit's phase through `phase.get`: each item here exists only in
//! the `test-support` stand-in, never in the store.

use chrono::{TimeZone, Utc};
use rdm_ext_runs::model::{RunDriver, RunTarget};
use rdm_ext_runs::ops::{CreateRun, create_run, start_unit};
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
                .build()
                .into_kinds()
        });
    &KINDS
}

fn run_on(slug: &str) -> CreateRun<'static> {
    CreateRun {
        project: "demo",
        driver: RunDriver::Autopilot,
        target: RunTarget::Task(slug.to_string()),
        session_uuid: None,
        args: None,
        now: Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap(),
    }
}

#[test]
fn a_run_drives_a_task_only_the_host_knows() {
    let (stub, calls) = ItemsStub::new(Items::tasks(vec![Task::new("hosted", "open")]));
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_run(&mut hosted, run_on("gone")).unwrap_err();
    assert_eq!(
        err.to_string(),
        rdm_ext_tasks::Error::TaskNotFound("gone".to_string()).to_string()
    );
    let doc = create_run(&mut hosted, run_on("hosted")).unwrap();
    assert_eq!(
        doc.frontmatter.target,
        RunTarget::Task("hosted".to_string())
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.get {"project":"demo","slug":"gone"}"#,
            r#"task.get {"project":"demo","slug":"hosted"}"#
        ]
    );
}

#[test]
fn a_run_on_a_task_fails_in_a_host_without_task_operations() {
    let mut host = ExtensionHost::builder(kinds()).build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_run(&mut hosted, run_on("hosted")).unwrap_err();
    assert!(matches!(err, rdm_ext_runs::Error::Host(_)), "{err:?}");
    let message = err.to_string();
    let reported = err.into_extension_error(rdm_extkit::Kit::new("runs"));
    assert_eq!(reported.code, "host.unknown-operation");
    assert_eq!(reported.class, rdm_host::ErrorClass::NotFound);
    assert_eq!(reported.message, message);
    assert!(reported.message.contains("`task.get`"), "{reported:?}");
}

fn run_on_roadmap(slug: &str) -> CreateRun<'static> {
    CreateRun {
        target: RunTarget::Roadmap(slug.to_string()),
        ..run_on("unused")
    }
}

#[test]
fn a_run_drives_a_roadmap_and_phase_only_the_host_knows() {
    let (stub, calls) = ItemsStub::new(Items {
        phases: vec![Phase {
            roadmap: "hosted",
            number: 1,
            stem: "phase-1-hosted",
            status: "not-started",
            started_head: None,
        }],
        ..Items::default()
    });
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_run(&mut hosted, run_on_roadmap("gone")).unwrap_err();
    assert_eq!(
        err.to_string(),
        rdm_ext_runs::Error::RoadmapNotFound("gone".to_string()).to_string()
    );
    let run = create_run(&mut hosted, run_on_roadmap("hosted")).unwrap();
    let id = run.frontmatter.id;
    let now = Utc.with_ymd_and_hms(2026, 12, 14, 9, 5, 0).unwrap();
    for bad in ["9", "phase-9-gone"] {
        let err = start_unit(&mut hosted, "demo", &id, bad, now).unwrap_err();
        assert_eq!(
            err.to_string(),
            rdm_ext_runs::Error::PhaseNotFound(bad.to_string()).to_string()
        );
    }
    let doc = start_unit(&mut hosted, "demo", &id, "1", now).unwrap();
    assert_eq!(doc.frontmatter.units[0].unit, "phase-1-hosted");
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"roadmap.get {"project":"demo","slug":"gone"}"#,
            r#"roadmap.get {"project":"demo","slug":"hosted"}"#,
            r#"phase.get {"project":"demo","roadmap":"hosted","stem":"9"}"#,
            r#"roadmap.get {"project":"demo","slug":"hosted"}"#,
            r#"phase.get {"project":"demo","roadmap":"hosted","stem":"phase-9-gone"}"#,
            r#"phase.get {"project":"demo","roadmap":"hosted","stem":"1"}"#
        ]
    );
}
