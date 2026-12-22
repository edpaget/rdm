use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::problem::ProblemDetail;
use rdm_core::vocabulary::{PHASE, REVIEW, ROADMAP, TASK};
use rdm_html::hal::{HalLink, HalResource};
use serde_json::{Value, json};

use crate::content_type::ResponseFormat;
use crate::error::problem_detail_into_response;
use crate::extract::hal_response;
use crate::host::RequestCall;
use crate::state::AppState;
use crate::templates::{SearchResultRow, SearchResultsPage};

/// Query parameters for the search endpoint.
#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    /// The search query string (required).
    pub q: Option<String>,
    /// Filter by item kind: roadmap, phase, task, or review, or a
    /// comma-separated list of them (e.g. `roadmap,phase`).
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// Filter by status.
    pub status: Option<String>,
    /// Maximum number of results (default 20).
    pub limit: Option<usize>,
    /// Minimum score ratio (0.0–1.0). Results below this fraction of the top
    /// score are dropped. Defaults to 0.25. Use 0 to disable.
    pub min_score_ratio: Option<f64>,
}

/// HAL data for the search results collection.
#[derive(Serialize)]
struct SearchResultsCollection {
    query: String,
    total: usize,
}

/// Builds the detail page href for a search result of the kind registered
/// as `kind`.
///
/// A kind without its own page here falls back to
/// `/projects/{project}/{kind}/{identifier}`.
fn result_href(project: &str, kind: &str, identifier: &str) -> String {
    match kind {
        ROADMAP => format!("/projects/{project}/roadmaps/{identifier}"),
        PHASE => {
            // identifier is "roadmap-slug/phase-stem"
            if let Some((roadmap, phase)) = identifier.split_once('/') {
                format!("/projects/{project}/roadmaps/{roadmap}/phases/{phase}")
            } else {
                format!("/projects/{project}/roadmaps/{identifier}")
            }
        }
        TASK => format!("/projects/{project}/tasks/{identifier}"),
        // No review detail page exists yet; this is the conventional slot
        // one would live at.
        REVIEW => format!("/projects/{project}/reviews/{identifier}"),
        other => format!("/projects/{project}/{other}/{identifier}"),
    }
}

/// The string at `key` of `value`, or empty.
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

/// `GET /projects/:project/search` — search across all items in a project,
/// through `search.query`.
pub async fn search_items(
    format: ResponseFormat,
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(params): Query<SearchQuery>,
) -> Result<Response, Response> {
    let query = match params.q {
        Some(ref q) if !q.trim().is_empty() => q.trim().to_string(),
        _ => {
            return Err(problem_detail_into_response(ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some("missing required query parameter: q".to_string()),
                instance: None,
            }));
        }
    };

    let mut input = json!({
        "query": query,
        "project": project,
        "limit": params.limit.unwrap_or(20),
    });
    if let Some(kinds) = &params.kind {
        input["type"] = json!(
            kinds
                .split(',')
                .map(str::trim)
                .filter(|kind| !kind.is_empty())
                .collect::<Vec<_>>()
        );
    }
    if let Some(status) = &params.status {
        input["status"] = json!(status);
    }
    if let Some(ratio) = params.min_score_ratio {
        input["min_score_ratio"] = json!(ratio);
    }
    let results: Vec<Value> = state
        .run(format, RequestCall::new(&project, None), move |session| {
            session.read("search.query", input)
        })
        .await?;

    match format {
        ResponseFormat::HalJson => {
            let total = results.len();
            let embedded: Vec<_> = results
                .into_iter()
                .map(|result| {
                    let href = result_href(
                        &project,
                        &text(&result, "kind"),
                        &text(&result, "identifier"),
                    );
                    serde_json::to_value(HalResource::new(result, &href)).unwrap()
                })
                .collect();

            let self_href = format!("/projects/{project}/search?q={query}");
            let resource = HalResource::new(SearchResultsCollection { query, total }, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_embedded("results", embedded);

            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            let rows: Vec<SearchResultRow> = results
                .iter()
                .map(|result| {
                    let kind = text(result, "kind");
                    let identifier = text(result, "identifier");
                    SearchResultRow {
                        href: result_href(&project, &kind, &identifier),
                        kind,
                        title: text(result, "title"),
                        identifier,
                        snippet: text(result, "snippet"),
                    }
                })
                .collect();
            let page = SearchResultsPage {
                project,
                query,
                results: rows,
            };
            Ok((
                [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                page.render().expect("template rendering cannot fail"),
            )
                .into_response())
        }
    }
}
