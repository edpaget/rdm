use askama::Template;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::response::{IntoResponse, Response};
use rdm_host::ExtensionError;
use serde::Deserialize;
use serde_json::{Value, json};

use rdm_html::hal::{HalLink, HalResource};

use crate::content_type::ResponseFormat;
use crate::error::json_rejection_response;
use crate::extract::{hal_created_response, hal_response, see_other_response};
use crate::host::{RequestCall, Session};
use crate::state::AppState;
use crate::templates::{IndexPage, ProjectView};

/// Empty data for the projects collection wrapper.
#[derive(serde::Serialize)]
struct ProjectsCollection {}

/// Every project's name (`project.list`) and, for each one `project.show`
/// reads, its document as it returns it. A project that does not read is
/// left out of the listing rather than failing it.
pub(crate) fn listed_projects(session: &mut Session) -> Result<Vec<Value>, ExtensionError> {
    let names: Vec<String> = session.read("project.list", json!({}))?;
    Ok(names
        .iter()
        .filter_map(|name| {
            session
                .call("project.show", json!({ "name": name }))
                .ok()
                .map(|outcome| outcome.output)
        })
        .collect())
}

/// The index page's project entries, from [`listed_projects`].
pub(crate) fn project_views(projects: &[Value]) -> Vec<ProjectView> {
    projects
        .iter()
        .map(|project| ProjectView {
            name: project["name"].as_str().unwrap_or_default().to_string(),
            title: project["title"].as_str().unwrap_or_default().to_string(),
        })
        .collect()
}

/// `project` (as `project.show` returns it) as a HAL resource.
fn project_resource(project: Value) -> HalResource<Value> {
    let name = project["name"].as_str().unwrap_or_default().to_string();
    HalResource::new(project, format!("/projects/{name}"))
        .with_link(
            "roadmaps",
            HalLink::new(format!("/projects/{name}/roadmaps")),
        )
        .with_link("tasks", HalLink::new(format!("/projects/{name}/tasks")))
}

/// `GET /projects` — list all projects.
pub async fn list_projects(
    format: ResponseFormat,
    State(state): State<AppState>,
) -> Result<Response, Response> {
    let projects = state
        .run(format, RequestCall::default(), listed_projects)
        .await?;

    match format {
        ResponseFormat::HalJson => {
            let embedded = projects
                .into_iter()
                .map(|project| serde_json::to_value(project_resource(project)).unwrap())
                .collect();
            let resource = HalResource::new(ProjectsCollection {}, "/projects")
                .with_embedded("projects", embedded);
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            let page = IndexPage {
                projects: project_views(&projects),
            };
            Ok((
                [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                page.render().expect("template rendering cannot fail"),
            )
                .into_response())
        }
    }
}

/// Request body for `POST /projects`.
#[derive(Deserialize)]
pub struct CreateProjectRequest {
    name: String,
    title: String,
}

/// `POST /projects` — create a new project, through `project.create`.
pub async fn create_project(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    payload: Result<axum::Json<CreateProjectRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let request = RequestCall {
        actor: crate::host::request_actor(&headers),
        ..RequestCall::default()
    };
    let input = json!({ "name": req.name, "title": req.title });
    let project = state
        .run(format, request, move |session| {
            Ok(session.call("project.create", input)?.output)
        })
        .await?;

    let name = project["name"].as_str().unwrap_or_default().to_string();
    let location = format!("/projects/{name}/roadmaps");
    match format {
        ResponseFormat::HalJson => Ok(hal_created_response(project_resource(project), &location)),
        ResponseFormat::Html => Ok(see_other_response(&location)),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::Request;
    use tempfile::TempDir;
    use tower::ServiceExt;

    use crate::router::build_router;
    use crate::state::AppState;

    fn setup() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "alpha", "Alpha Project").unwrap();
        rdm_core::ops::project::create_project(&mut store, "beta", "Beta Project").unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            quick_filters: Vec::new(),
            ..Default::default()
        };
        (dir, state)
    }

    #[tokio::test]
    async fn list_projects_returns_embedded() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/hal+json"
        );
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let projects = json["_embedded"]["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0]["name"], "alpha");
        assert_eq!(projects[1]["name"], "beta");
        assert_eq!(projects[0]["_links"]["self"]["href"], "/projects/alpha");
        assert_eq!(
            projects[0]["_links"]["roadmaps"]["href"],
            "/projects/alpha/roadmaps"
        );
    }

    #[tokio::test]
    async fn list_projects_empty() {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            quick_filters: Vec::new(),
            ..Default::default()
        };
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["_links"]["self"]["href"], "/projects");
    }

    #[tokio::test]
    async fn list_projects_returns_html() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains("text/html")
        );
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Alpha Project"));
        assert!(html.contains("Beta Project"));
    }

    fn post_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    fn post_json_html(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("accept", "text/html")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn create_project_returns_201() {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            quick_filters: Vec::new(),
            ..Default::default()
        };
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects",
                r#"{"name":"gamma","title":"Gamma Project"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/gamma/roadmaps"
        );
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/hal+json"
        );
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["name"], "gamma");
        assert_eq!(json["title"], "Gamma Project");
    }

    #[tokio::test]
    async fn create_project_duplicate_returns_409() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects",
                r#"{"name":"alpha","title":"Alpha Again"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
    }

    #[tokio::test]
    async fn create_project_malformed_json_returns_422() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json("/projects", r#"{"bad":true}"#))
            .await
            .unwrap();
        assert_eq!(response.status(), 422);
    }

    #[tokio::test]
    async fn create_project_html_returns_303() {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            quick_filters: Vec::new(),
            ..Default::default()
        };
        let app = build_router(state);
        let response = app
            .oneshot(post_json_html(
                "/projects",
                r#"{"name":"gamma","title":"Gamma Project"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/gamma/roadmaps"
        );
    }
}
