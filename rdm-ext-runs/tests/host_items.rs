//! A run driving a task reads that task only through the host's
//! `task.get`: the task here exists only in the `test-support` stand-in,
//! never in the store.

use chrono::{TimeZone, Utc};
use rdm_core::model::{RunDriver, RunTarget};
use rdm_core::store::MemoryStore;
use rdm_ext_runs::ops::{CreateRun, create_run};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Task};
use rdm_host::{CallContext, ExtensionHost};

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
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(stub))
        .build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_run(&mut hosted, run_on("gone")).unwrap_err();
    assert_eq!(
        err.to_string(),
        rdm_core::error::Error::TaskNotFound("gone".to_string()).to_string()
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
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin()).build();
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
