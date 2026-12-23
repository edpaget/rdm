//! The index: the projects, or where the API starts.

use rdm_html::hal::{HalLink, HalResource};
use serde::Serialize;
use serde_json::json;

use super::projects::{listed_projects, project_views};
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer};
use crate::templates::IndexPage;

/// Empty data for the root resource.
#[derive(Serialize)]
struct RootData {}

/// `GET /` — API root with discovery links (HAL+JSON) or project listing
/// (HTML), through `project.list` and `project.show`.
pub(crate) fn index(reads: &mut Reads<'_>, request: &Request) -> Answer {
    match request.format() {
        Format::Data => {
            let names: Vec<String> = reads.read("project.list", json!({}))?;
            let mut resource =
                HalResource::new(RootData {}, "/").with_link("projects", HalLink::new("/projects"));
            for name in &names {
                resource =
                    resource.with_link(name.as_str(), HalLink::new(format!("/projects/{name}")));
            }
            respond::data(request, resource)
        }
        Format::Html => {
            let projects = listed_projects(reads)?;
            let page = IndexPage {
                projects: project_views(&projects),
                chrome: reads.chrome(None)?,
            };
            respond::page(&page)
        }
    }
}
