use askama::Template;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use rdm_host::{ErrorClass, ExtensionError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use rdm_html::hal::{HalLink, HalResource};

use crate::content_type::ResponseFormat;
use crate::error::json_rejection_response;
use crate::extract::{hal_created_response, hal_response, see_other_response};
use crate::handlers::phases::carries_tag;
use crate::handlers::tasks::open_counts;
use crate::host::{RequestCall, request_actor};
use crate::state::AppState;
use crate::templates::{
    PhaseRow, RoadmapDetailPage, RoadmapSummaryView, RoadmapsPage, phase_status_class,
};

/// Query parameters for filtering the roadmap list.
#[derive(Debug, Deserialize, Default)]
pub struct RoadmapFilters {
    /// When true, include completed roadmaps (all phases done) in the list.
    pub show_completed: Option<bool>,
    /// Filter by priority level (low, medium, high, critical).
    pub priority: Option<String>,
    /// Sort order (alphabetical or priority).
    pub sort: Option<String>,
    /// Filter to roadmaps carrying this tag.
    pub tag: Option<String>,
}

/// Empty data for the roadmaps collection wrapper.
#[derive(Serialize)]
struct RoadmapsCollection {}

/// The string at `key` of `value`, or empty.
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

/// The string at `key` of `value`, when it is one.
fn optional_text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_string)
}

/// The string list at `key` of `value`, when it has one.
fn strings(value: &Value, key: &str) -> Option<Vec<String>> {
    value[key].as_array().map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

/// The count at `key` of `value`, or zero.
fn count(value: &Value, key: &str) -> usize {
    value[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

/// `GET /projects/:project/roadmaps` — list roadmaps with progress
/// summaries, through `roadmap.list`; the HTML page adds `review.counts`.
pub async fn list_roadmaps(
    format: ResponseFormat,
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(filters): Query<RoadmapFilters>,
) -> Result<Response, Response> {
    let mut input = json!({ "project": project });
    if let Some(sort) = &filters.sort {
        input["sort"] = json!(sort);
    }
    if let Some(priority) = &filters.priority {
        input["priority"] = json!(priority);
    }
    if let Some(tag) = &filters.tag {
        input["tag"] = json!([tag]);
    }
    let html = format == ResponseFormat::Html;
    let counts_project = project.clone();
    let (mut roadmaps, counts) = state
        .run(format, RequestCall::new(&project, None), move |session| {
            let roadmaps: Vec<Value> = session.read("roadmap.list", input)?;
            let counts = if html {
                session.optional("review.counts", json!({ "project": counts_project }))?
            } else {
                None
            };
            Ok((roadmaps, counts))
        })
        .await?;

    let show_completed = filters.show_completed.unwrap_or(false);
    if !show_completed {
        roadmaps.retain(|roadmap| roadmap["status"] != "done");
    }

    match format {
        ResponseFormat::HalJson => {
            let embedded = roadmaps
                .into_iter()
                .map(|roadmap| {
                    let slug = text(&roadmap, "slug");
                    let resource =
                        HalResource::new(roadmap, format!("/projects/{project}/roadmaps/{slug}"))
                            .with_link("project", HalLink::new(format!("/projects/{project}")));
                    serde_json::to_value(&resource).unwrap()
                })
                .collect();
            let self_href = format!("/projects/{project}/roadmaps");
            let resource = HalResource::new(RoadmapsCollection {}, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_embedded("roadmaps", embedded);
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            // Phase-targeted reviews roll up into their parent roadmap so
            // the roadmap row reports a single combined count.
            let views: Vec<RoadmapSummaryView> = roadmaps
                .iter()
                .map(|roadmap| {
                    let slug = text(roadmap, "slug");
                    let (open_reviews, open_comments) =
                        open_counts(counts.as_ref(), "roadmaps", &slug);
                    let status = text(roadmap, "status");
                    let priority = optional_text(roadmap, "priority");
                    RoadmapSummaryView {
                        title: text(roadmap, "title"),
                        total_phases: count(roadmap, "total_phases"),
                        done_phases: count(roadmap, "done_phases"),
                        status_class: status.clone(),
                        status,
                        priority_class: priority.clone(),
                        priority,
                        open_reviews,
                        open_comments,
                        slug,
                    }
                })
                .collect();
            let quick_filters = state.quick_filter_views_for_path(
                &format!("/projects/{project}/roadmaps"),
                filters.tag.as_deref(),
            );
            let page = RoadmapsPage {
                project,
                roadmaps: views,
                show_completed,
                quick_filters,
                active_tag: filters.tag,
            };
            Ok((
                [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                page.render().expect("template rendering cannot fail"),
            )
                .into_response())
        }
    }
}

/// Query parameters for the roadmap detail page (filters the embedded phases).
#[derive(Debug, Deserialize, Default)]
pub struct RoadmapDetailFilters {
    /// Filter the embedded phases section to phases carrying this tag.
    pub tag: Option<String>,
    /// Read the body as it was at a specific git revision.
    pub at: Option<String>,
    /// Inline error message from a redirected review-form action.
    pub draft_error: Option<String>,
}

/// `GET /projects/:project/roadmaps/:roadmap` — roadmap detail with
/// embedded phases, through `roadmap.show`; the HTML page reads each
/// shown phase's body with `phase.get`.
pub async fn get_roadmap(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, roadmap)): Path<(String, String)>,
    Query(filters): Query<RoadmapDetailFilters>,
) -> Result<Response, Response> {
    let mut input = json!({ "project": project, "slug": roadmap });
    if let Some(at) = &filters.at {
        input["at"] = json!(at);
    }
    let read_bodies = format == ResponseFormat::Html && filters.at.is_none();
    let tag = filters.tag.clone();
    let read_project = project.clone();
    let read_roadmap = roadmap.clone();
    let current = filters.at.is_none();
    let author = crate::handlers::review_forms::read_author_cookie(&headers);
    let (mut detail, phases, sections) = state
        .run(format, RequestCall::new(&project, None), move |session| {
            let detail = session.call("roadmap.show", input)?.output;
            let mut phases = Vec::new();
            for summary in detail["phases"].as_array().cloned().unwrap_or_default() {
                if tag.as_ref().is_some_and(|tag| !carries_tag(&summary, tag)) {
                    continue;
                }
                let phase = if read_bodies {
                    session
                        .call(
                            "phase.get",
                            json!({
                                "project": read_project,
                                "roadmap": read_roadmap,
                                "stem": summary["stem"],
                            }),
                        )?
                        .output
                } else {
                    summary
                };
                phases.push(phase);
            }
            let body = text(&detail, "body");
            let sections = match format {
                // A roadmap body carries no stamped commit (only
                // phases/tasks do), so a code link in it always falls back
                // to the project's default branch.
                ResponseFormat::HalJson => {
                    crate::review_views::PageSections::Hal(crate::review_views::hal_sections(
                        session,
                        &read_project,
                        &format!("roadmap/{read_roadmap}"),
                        &body,
                        None,
                    )?)
                }
                ResponseFormat::Html => {
                    // The draft panel's `doc` dropdowns list the
                    // *unfiltered* phases; the reviews' cross-link labels
                    // the shown ones (a comment scoped to a filtered-out
                    // phase degrades to a stem-only link label).
                    let all_phases = crate::review_views::phases_of(&detail);
                    let shown: Vec<String> =
                        phases.iter().map(|phase| text(phase, "stem")).collect();
                    let shown_phases = all_phases
                        .iter()
                        .filter(|phase| shown.contains(&phase.stem))
                        .cloned()
                        .collect();
                    // Each phase body gets its OWN resolved-link list,
                    // using ITS OWN containing commit — a shared context
                    // would mis-resolve rev-less code links inside phase
                    // bodies. All of them resolve in the page's one call.
                    let mut texts = vec![(body, None)];
                    texts.extend(phases.iter().map(|phase| {
                        (
                            text(phase, "body"),
                            phase["commit"].as_str().map(str::to_string),
                        )
                    }));
                    crate::review_views::PageSections::Html(crate::review_views::detail_sections(
                        session,
                        &read_project,
                        &crate::review_views::PageDoc::Roadmap {
                            roadmap: read_roadmap,
                            phases: shown_phases,
                        },
                        texts,
                        current,
                        author.as_deref(),
                        &all_phases,
                    )?)
                }
            };
            Ok((detail, phases, sections))
        })
        .await?;
    let body = text(&detail, "body");
    let status = text(&detail, "status");

    match sections {
        crate::review_views::PageSections::Hal(sections) => {
            let phase_embedded = phases
                .into_iter()
                .map(|phase| {
                    let stem = text(&phase, "stem");
                    serde_json::to_value(HalResource::new(
                        phase,
                        format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}"),
                    ))
                    .unwrap()
                })
                .collect();
            // The phases are embedded, each with its own link.
            if let Some(fields) = detail.as_object_mut() {
                fields.remove("phases");
            }
            let self_href = format!("/projects/{project}/roadmaps/{roadmap}");
            let resource = sections.apply(
                HalResource::new(detail, self_href)
                    .with_link("project", HalLink::new(format!("/projects/{project}")))
                    .with_embedded("phases", phase_embedded),
            );

            Ok(hal_response(resource))
        }
        crate::review_views::PageSections::Html(sections) => {
            let crate::review_views::DetailSections {
                links,
                reviews: page_reviews,
                referenced_by,
                draft_panel,
            } = sections;
            let mut links = links.into_iter();
            let body_links = links.next().unwrap_or_default();
            let priority = optional_text(&detail, "priority");
            let detail_path = format!("/projects/{project}/roadmaps/{roadmap}");
            let quick_filters =
                state.quick_filter_views_for_path(&detail_path, filters.tag.as_deref());
            // Exclusive render modes: selection annotations while the
            // viewer's draft is open, inline review highlights otherwise.
            let annotated = draft_panel.as_ref().is_some_and(|p| p.draft.is_some());
            let body_html = page_reviews.render_body(&body, annotated, &body_links);
            // Each phase body renders into its collapsed disclosure, one
            // markdown render per phase per request; collapsed-by-default
            // keeps the browser cost off the initial view. Inline
            // highlights deliberately do NOT extend into these bodies —
            // doc-scoped comments keep linking through to the phase page —
            // so annotations are the only instrumentation here.
            let mut phase_rows: Vec<PhaseRow> = Vec::with_capacity(phases.len());
            for phase in &phases {
                let phase_body = text(phase, "body");
                let phase_links = links.next().unwrap_or_default();
                let body_html = if filters.at.is_none() && !phase_body.is_empty() {
                    Some(if annotated {
                        rdm_html::markdown::render_markdown_annotated_with_links(
                            &phase_body,
                            &phase_links,
                        )
                    } else {
                        rdm_html::markdown::render_markdown_with_links(&phase_body, &phase_links)
                    })
                } else {
                    None
                };
                let phase_status = text(phase, "status");
                let number = phase["phase"].as_u64().or_else(|| phase["number"].as_u64());
                phase_rows.push(PhaseRow {
                    phase: number
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or_default(),
                    stem: text(phase, "stem"),
                    title: text(phase, "title"),
                    status_class: phase_status_class(&phase_status),
                    status: phase_status,
                    body_html,
                });
            }
            let page = RoadmapDetailPage {
                project,
                slug: text(&detail, "slug"),
                title: text(&detail, "title"),
                status_class: status.clone(),
                status,
                priority_class: priority.clone(),
                priority,
                dependencies: strings(&detail, "dependencies"),
                tags: strings(&detail, "tags"),
                body_html,
                body_md: body,
                phases: phase_rows,
                quick_filters,
                active_tag: filters.tag,
                revision: filters.at,
                reviews: page_reviews.reviews,
                referenced_by,
                draft_panel,
                // A bare `?draft_error=` must not render an empty alert banner.
                draft_error: filters.draft_error.filter(|s| !s.trim().is_empty()),
                annotated,
            };
            Ok((
                [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                page.render().expect("template rendering cannot fail"),
            )
                .into_response())
        }
    }
}

/// Request body for `POST /projects/:project/roadmaps`.
#[derive(Deserialize)]
pub struct CreateRoadmapRequest {
    slug: String,
    title: String,
    body: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
}

/// `POST /projects/:project/roadmaps` — create a new roadmap, through
/// `roadmap.create`.
pub async fn create_roadmap(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path(project): Path<String>,
    payload: Result<axum::Json<CreateRoadmapRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "slug": req.slug, "title": req.title });
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    if let Some(priority) = req.priority {
        input["priority"] = json!(priority);
    }
    if let Some(tags) = req.tags {
        input["tags"] = json!(tags);
    }
    let roadmap = state
        .run(
            format,
            RequestCall::new(&project, request_actor(&headers)),
            move |session| Ok(session.call("roadmap.create", input)?.output),
        )
        .await?;

    let location = format!("/projects/{project}/roadmaps/{}", text(&roadmap, "slug"));
    match format {
        ResponseFormat::HalJson => {
            let resource = HalResource::new(roadmap, &location)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            Ok(hal_created_response(resource, &location))
        }
        ResponseFormat::Html => Ok(see_other_response(&location)),
    }
}

/// Request body for `PATCH /projects/:project/roadmaps/:roadmap`.
#[derive(Deserialize)]
pub struct UpdateRoadmapRequest {
    priority: Option<String>,
    clear_priority: Option<bool>,
    body: Option<String>,
    clear_body: Option<bool>,
    tags: Option<Vec<String>>,
    clear_tags: Option<bool>,
}

/// `PATCH /projects/:project/roadmaps/:roadmap` — update a roadmap,
/// through `roadmap.update`.
pub async fn update_roadmap(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, roadmap)): Path<(String, String)>,
    payload: Result<axum::Json<UpdateRoadmapRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "slug": roadmap });
    if let Some(priority) = req.priority {
        input["priority"] = json!(priority);
    }
    if req.clear_priority == Some(true) {
        input["clear_priority"] = json!(true);
    }
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    if req.clear_body == Some(true) {
        input["clear_body"] = json!(true);
    }
    match (req.tags, req.clear_tags == Some(true)) {
        (Some(tags), false) => input["tags"] = json!(tags),
        (None, true) => input["tags"] = json!([]),
        (Some(_), true) => {
            return Err(crate::error::extension_error_response(
                ExtensionError::new(
                    "server.conflicting-update",
                    "cannot set both 'tags' and 'clear_tags'",
                    ErrorClass::InvalidInput,
                ),
                format,
            ));
        }
        (None, false) => {}
    }
    let updated = state
        .run(
            format,
            RequestCall::new(&project, request_actor(&headers)),
            move |session| Ok(session.call("roadmap.update", input)?.output),
        )
        .await?;

    let self_href = format!("/projects/{project}/roadmaps/{roadmap}");
    match format {
        ResponseFormat::HalJson => {
            let resource = HalResource::new(updated, &self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => Ok(see_other_response(&self_href)),
    }
}
