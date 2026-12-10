//! The roadmap API reports the same document whether the roadmap's
//! `phases` and `dependencies` are spelled as `rdm:` links (as rdm writes
//! them) or as bare stems and slugs (as older rdm wrote them).

use rdm_core::store::Store;
use rdm_store_fs::FsStore;
use reqwest::Client;
use serde_json::Value;
use tempfile::TempDir;

fn seed() -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    for (slug, title) in [("api", "API"), ("base", "Base")] {
        rdm_core::ops::roadmap::create_roadmap(
            &mut store,
            rdm_core::ops::roadmap::CreateRoadmap {
                project: "demo",
                slug,
                title,
                ..Default::default()
            },
        )
        .unwrap();
    }
    for (number, slug) in [(1, "design"), (2, "build")] {
        rdm_core::ops::phase::create_phase(
            &mut store,
            rdm_core::ops::phase::CreatePhase {
                project: "demo",
                roadmap: "api",
                slug,
                title: slug,
                number: Some(number),
                ..Default::default()
            },
        )
        .unwrap();
    }
    rdm_core::ops::roadmap::add_dependency(&mut store, "demo", "api", "base").unwrap();
    store.commit().unwrap();
    dir
}

/// Drops the file-time-derived `last_changed` fields, which a test's own
/// rewrite of the file moves.
fn without_times(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("last_changed");
            map.values_mut().for_each(without_times);
        }
        Value::Array(items) => items.iter_mut().for_each(without_times),
        _ => {}
    }
}

async fn roadmap_json(dir: &TempDir) -> Value {
    let state = rdm_server::state::AppState {
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let resp = Client::new()
        .get(format!("http://{addr}/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let mut json: Value = resp.json().await.unwrap();
    without_times(&mut json);
    json
}

#[tokio::test]
async fn roadmap_json_is_the_same_for_link_and_bare_spellings() {
    let dir = seed();
    let path = dir.path().join("projects/demo/roadmaps/api/roadmap.md");
    let linked = std::fs::read_to_string(&path).unwrap();
    assert!(linked.contains("- rdm:roadmap/base\n"), "{linked}");

    let expected = roadmap_json(&dir).await;
    assert_eq!(expected["dependencies"], serde_json::json!(["base"]));
    assert_eq!(expected["_embedded"]["phases"].as_array().unwrap().len(), 2);

    let bare = linked
        .replace("- rdm:phase/api/", "- ")
        .replace("- rdm:roadmap/", "- ");
    assert_ne!(bare, linked);
    std::fs::write(&path, bare).unwrap();
    assert_eq!(roadmap_json(&dir).await, expected);
}
