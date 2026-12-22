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
