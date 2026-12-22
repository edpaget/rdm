use askama::Template;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use rdm_html::hal::{HalLink, HalResource};

use crate::content_type::ResponseFormat;
use crate::extract::hal_response;
use crate::handlers::projects::{listed_projects, project_views};
use crate::host::RequestCall;
use crate::state::AppState;
use crate::templates::IndexPage;

/// Empty data for the root resource.
#[derive(Serialize)]
struct RootData {}

/// `GET /` — API root with discovery links (HAL+JSON) or project listing
/// (HTML), through `project.list` and `project.show`.
pub async fn index(
    format: ResponseFormat,
    State(state): State<AppState>,
) -> Result<Response, Response> {
    match format {
        ResponseFormat::HalJson => {
            let names: Vec<String> = state
                .run(format, RequestCall::default(), |session| {
                    session.read("project.list", serde_json::json!({}))
                })
                .await?;
            let mut resource =
                HalResource::new(RootData {}, "/").with_link("projects", HalLink::new("/projects"));
            for name in &names {
                resource =
                    resource.with_link(name.as_str(), HalLink::new(format!("/projects/{name}")));
            }
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            let projects = state
                .run(format, RequestCall::default(), listed_projects)
                .await?;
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
