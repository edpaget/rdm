//! The project list, which is also the index page, and creating a project.

use rdm_host::ExtensionError;
use rdm_html::hal::{HalLink, HalResource};
use serde::Deserialize;
use serde_json::{Value, json};

use super::text;
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer};
use crate::templates::{IndexPage, ProjectView};

/// Empty data for the projects collection wrapper.
#[derive(serde::Serialize)]
struct ProjectsCollection {}

/// Every project's name (`project.list`) and, for each one `project.show`
/// reads, its document as it returns it. A project that does not read is
/// left out of the listing rather than failing it.
pub(crate) fn listed_projects(reads: &mut Reads<'_>) -> Result<Vec<Value>, ExtensionError> {
    let names: Vec<String> = reads.read("project.list", json!({}))?;
    Ok(names
        .iter()
        .filter_map(|name| reads.call("project.show", json!({ "name": name })).ok())
        .collect())
}

/// The index page's project entries, from [`listed_projects`].
pub(crate) fn project_views(projects: &[Value]) -> Vec<ProjectView> {
    projects
        .iter()
        .map(|project| ProjectView {
            name: text(project, "name"),
            title: text(project, "title"),
        })
        .collect()
}

/// `project` (as `project.show` returns it) as a HAL resource.
fn project_resource(project: Value) -> HalResource<Value> {
    let name = text(&project, "name");
    HalResource::new(project, format!("/projects/{name}"))
        .with_link(
            "roadmaps",
            HalLink::new(format!("/projects/{name}/roadmaps")),
        )
        .with_link("tasks", HalLink::new(format!("/projects/{name}/tasks")))
}

/// `GET /projects` — list all projects.
pub(crate) fn list_projects(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let format = request.format();
    let projects = listed_projects(reads)?;

    match format {
        Format::Data => {
            let embedded = projects
                .into_iter()
                .map(|project| serde_json::to_value(project_resource(project)).unwrap())
                .collect();
            let resource = HalResource::new(ProjectsCollection {}, "/projects")
                .with_embedded("projects", embedded);
            respond::data(request, resource)
        }
        Format::Html => {
            let page = IndexPage {
                projects: project_views(&projects),
                chrome: reads.chrome(None)?,
            };
            respond::page(&page)
        }
    }
}

/// Request body for `POST /projects`.
#[derive(Deserialize)]
pub(crate) struct CreateProjectRequest {
    name: String,
    title: String,
}

/// `POST /projects` — create a new project, through `project.create`.
pub(crate) fn create_project(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let req: CreateProjectRequest = request.json()?;
    let format = request.format();
    let input = json!({ "name": req.name, "title": req.title });
    let project = reads.call("project.create", input)?;

    let name = text(&project, "name");
    let location = format!("/projects/{name}/roadmaps");
    match format {
        Format::Data => respond::created(request, project_resource(project), &location),
        Format::Html => Ok(respond::redirect(&location)),
    }
}
