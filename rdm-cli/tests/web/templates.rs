//! What the pages' templates read from the host.

use axum::body::Body;
use axum::http::Request;
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, SeedTask, seed_phase, seed_roadmap, seed_task,
};
use rdm_server::router::build_router;
use rdm_server::state::AppState;
use tower::ServiceExt;

/// The options of the `status` select of `html`, in order.
fn status_options(html: &str) -> Vec<&str> {
    let select = html.split_once(r#"name="status""#).expect(html).1;
    let select = select.split_once("</select>").unwrap().0;
    select
        .split(r#"<option value=""#)
        .skip(1)
        .map(|option| option.split_once('"').unwrap().0)
        .collect()
}

/// A task's and a phase's edit forms offer the statuses their update
/// operation takes, in its order.
#[tokio::test]
async fn the_status_vocabulary_is_the_update_operations_status_enum() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let task = SeedTask {
        project: "demo",
        slug: "t",
        title: "T",
        ..Default::default()
    };
    seed_task(&mut store, task).unwrap();
    let roadmap = SeedRoadmap {
        project: "demo",
        slug: "r",
        title: "R",
        ..Default::default()
    };
    seed_roadmap(&mut store, roadmap).unwrap();
    let phase = SeedPhase {
        project: "demo",
        roadmap: "r",
        slug: "p",
        title: "P",
        number: Some(1),
        ..Default::default()
    };
    seed_phase(&mut store, phase).unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    let host = crate::test_host().host();
    for (op, path, first) in [
        ("task.update", "/projects/demo/tasks/t", "open"),
        (
            "phase.update",
            "/projects/demo/roadmaps/r/phases/phase-1-p",
            "not-started",
        ),
    ] {
        let request = Request::get(path)
            .header("host", "localhost")
            .header("accept", "text/html")
            .body(Body::empty())
            .unwrap();
        let response = build_router(state.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200, "{path}");
        let html = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let html = String::from_utf8(html.to_vec()).unwrap();
        let (_, spec) = host.operation(op).unwrap();
        let statuses = spec.input["properties"]["status"]["enum"].as_array();
        let statuses: Vec<&str> = statuses
            .unwrap()
            .iter()
            .map(|status| status.as_str().unwrap())
            .collect();
        assert_eq!(statuses[0], first, "{op}");
        assert_eq!(statuses.len(), 7, "{op}");
        assert_eq!(status_options(&html), statuses, "{op}");
    }
}
