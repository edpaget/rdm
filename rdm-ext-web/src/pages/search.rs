//! Search across a project.

use rdm_html::hal::{HalLink, HalResource};
use rdm_kernel::kind::DocRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::text;
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer, problem};
use crate::templates::{SearchResultRow, SearchResultsPage};

/// Query parameters for the search endpoint.
#[derive(Debug, Deserialize)]
pub(crate) struct SearchQuery {
    /// The search query string (required).
    pub(crate) q: Option<String>,
    /// Filter by item kind: roadmap, phase, task, or review, or a
    /// comma-separated list of them (e.g. `roadmap,phase`).
    #[serde(rename = "type")]
    pub(crate) kind: Option<String>,
    /// Filter by status.
    pub(crate) status: Option<String>,
    /// Maximum number of results (default 20).
    pub(crate) limit: Option<usize>,
    /// Minimum score ratio (0.0–1.0). Results below this fraction of the top
    /// score are dropped. Defaults to 0.25. Use 0 to disable.
    pub(crate) min_score_ratio: Option<f64>,
}

/// HAL data for the search results collection.
#[derive(Serialize)]
struct SearchResultsCollection {
    query: String,
    total: usize,
}

/// `GET /projects/:project/search` — search across all items in a project,
/// through `search.query`.
pub(crate) fn search_items(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let params: SearchQuery = request.query()?;
    let format = request.format();
    let query = match params.q {
        Some(ref q) if !q.trim().is_empty() => q.trim().to_string(),
        _ => {
            let detail = "missing required query parameter: q";
            return Ok(problem(400, "Bad Request", detail));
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
    let results: Vec<Value> = reads.read("search.query", input)?;
    // The document a result names, and its page.
    let doc = |result: &Value| DocRef::new(text(result, "kind"), text(result, "identifier"));
    let pages = reads.pages();
    let href = |result: &Value| pages.document(&project, &doc(result));

    match format {
        Format::Data => {
            let total = results.len();
            let embedded: Vec<_> = results
                .into_iter()
                .map(|result| {
                    let href = href(&result);
                    serde_json::to_value(HalResource::new(result, &href)).unwrap()
                })
                .collect();

            let self_href = format!("/projects/{project}/search?q={query}");
            let resource = HalResource::new(SearchResultsCollection { query, total }, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_embedded("results", embedded);

            respond::data(request, resource)
        }
        Format::Html => {
            let labels = results.iter().map(|result| doc(result).label()).collect();
            let mut hits = reads.hits(&project, labels)?;
            let rows: Vec<SearchResultRow> = results
                .iter()
                .map(|result| SearchResultRow {
                    fragments: hits.by_doc.remove(&doc(result).label()).unwrap_or_default(),
                    href: href(result),
                    kind: text(result, "kind"),
                    title: text(result, "title"),
                    snippet: text(result, "snippet"),
                })
                .collect();
            let page = SearchResultsPage {
                chrome: reads.chrome(Some(&project))?,
                notices: hits.notices,
                project,
                query,
                results: rows,
            };
            respond::page(&page)
        }
    }
}
