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
use crate::handlers::tasks::gated_call;
use crate::host::{RequestCall, request_actor};
use crate::state::AppState;
use crate::templates::{PhaseDetailPage, phase_status_class, status_options, status_vocabulary};

/// Empty data for the phases collection wrapper.
#[derive(Serialize)]
struct PhasesCollection {}

/// Query parameters for filtering the phase list.
#[derive(Debug, Deserialize, Default)]
pub struct PhaseFilters {
    /// Filter to phases carrying this tag.
    pub tag: Option<String>,
    /// Filter by phase status.
    pub status: Option<String>,
}

/// The string at `key` of `value`, or empty.
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

/// Whether `value`'s `tags` carry `tag`, as a tag filter matches.
pub(crate) fn carries_tag(value: &Value, tag: &str) -> bool {
    let tags: Option<Vec<String>> = value["tags"].as_array().map(|tags| {
        tags.iter()
            .filter_map(|tag| tag.as_str().map(str::to_string))
            .collect()
    });
    rdm_kernel::tags::matches_all_tags(tags.as_deref(), &[tag.to_string()])
}

/// `GET /projects/:project/roadmaps/:roadmap/phases` — list phases for a
/// roadmap with optional tag/status filtering, through `phase.list` and
/// `phase.get` for each phase kept. `status` must be one `phase.update`
/// accepts.
pub async fn list_phases(
    format: ResponseFormat,
    State(state): State<AppState>,
    Path((project, roadmap)): Path<(String, String)>,
    Query(filters): Query<PhaseFilters>,
) -> Result<Response, Response> {
    let list_project = project.clone();
    let list_roadmap = roadmap.clone();
    let status = filters.status.clone();
    let tag = filters.tag.clone();
    let phases = state
        .run(format, RequestCall::new(&project, None), move |session| {
            if let Some(status) = &status {
                let vocabulary = status_vocabulary(session.spec("phase.update"));
                if !vocabulary.contains(status) {
                    return Err(ExtensionError::new(
                        "server.invalid-status-filter",
                        format!(
                            "invalid status filter: '{status}' (expected one of: {})",
                            vocabulary.join(", ")
                        ),
                        ErrorClass::InvalidInput,
                    ));
                }
            }
            let listed: Vec<Value> = session.read(
                "phase.list",
                json!({ "project": list_project, "roadmap": list_roadmap }),
            )?;
            let mut phases = Vec::new();
            for summary in listed {
                if status.as_ref().is_some_and(|s| summary["status"] != *s)
                    || tag.as_ref().is_some_and(|t| !carries_tag(&summary, t))
                {
                    continue;
                }
                phases.push(
                    session
                        .call(
                            "phase.get",
                            json!({
                                "project": list_project,
                                "roadmap": list_roadmap,
                                "stem": summary["stem"],
                            }),
                        )?
                        .output,
                );
            }
            Ok(phases)
        })
        .await?;

    match format {
        ResponseFormat::HalJson => {
            let self_href = format!("/projects/{project}/roadmaps/{roadmap}/phases");
            let embedded = phases
                .into_iter()
                .map(|phase| {
                    let stem = text(&phase, "stem");
                    let resource = HalResource::new(
                        phase,
                        format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}"),
                    )
                    .with_link(
                        "roadmap",
                        HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
                    );
                    serde_json::to_value(&resource).unwrap()
                })
                .collect();
            let resource = HalResource::new(PhasesCollection {}, self_href)
                .with_link(
                    "roadmap",
                    HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
                )
                .with_embedded("phases", embedded);
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            // No dedicated HTML phase-list view: redirect to the roadmap
            // detail page, which renders the phase table with the same
            // ?tag=<tag> filter applied.
            let mut redirect = format!("/projects/{project}/roadmaps/{roadmap}");
            if let Some(ref tag) = filters.tag {
                redirect.push_str(&format!("?tag={}", crate::templates::encode_tag_value(tag)));
            }
            Ok(see_other_response(&redirect))
        }
    }
}

/// Query parameters for the phase detail route.
#[derive(Debug, Deserialize, Default)]
pub struct PhaseDetailFilters {
    /// Read the body as it was at a specific git revision.
    pub at: Option<String>,
    /// Inline error message from a redirected review-form action.
    pub draft_error: Option<String>,
}

/// `GET /projects/:project/roadmaps/:roadmap/phases/:phase` — phase detail
/// with sibling links, through `phase.show`.
pub async fn get_phase(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, roadmap, phase_id)): Path<(String, String, String)>,
    Query(filters): Query<PhaseDetailFilters>,
) -> Result<Response, Response> {
    let mut input = json!({ "project": project, "roadmap": roadmap, "stem": phase_id });
    if let Some(at) = &filters.at {
        input["at"] = json!(at);
    }
    let author = crate::handlers::review_forms::read_author_cookie(&headers);
    let (session_project, session_roadmap, current) =
        (project.clone(), roadmap.clone(), filters.at.is_none());
    let (phase, vocabulary, sections) = state
        .run(format, RequestCall::new(&project, None), move |session| {
            let phase = session.call("phase.show", input)?.output;
            let vocabulary = status_vocabulary(session.spec("phase.update"));
            let sections = crate::review_views::page_sections(
                session,
                &session_project,
                format,
                &crate::review_views::PageDoc::Phase {
                    roadmap: session_roadmap,
                    stem: text(&phase, "stem"),
                },
                &text(&phase, "body"),
                phase["commit"].as_str(),
                current,
                author.as_deref(),
            )?;
            Ok((phase, vocabulary, sections))
        })
        .await?;
    let stem = text(&phase, "stem");
    let body = text(&phase, "body");
    let sibling = |key: &str| {
        phase[key]
            .as_str()
            .map(|sibling| format!("/projects/{project}/roadmaps/{roadmap}/phases/{sibling}"))
    };
    let prev_href = sibling("prev_phase");
    let next_href = sibling("next_phase");

    match sections {
        crate::review_views::PageSections::Hal(sections) => {
            let self_href = format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}");
            let mut resource = sections.apply(HalResource::new(phase, self_href).with_link(
                "roadmap",
                HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
            ));

            if let Some(ref prev) = prev_href {
                resource = resource.with_link("prev", HalLink::new(prev.clone()));
            }
            if let Some(ref next) = next_href {
                resource = resource.with_link("next", HalLink::new(next.clone()));
            }

            Ok(hal_response(resource))
        }
        crate::review_views::PageSections::Html(sections) => {
            let crate::review_views::DetailSections {
                links,
                reviews: page_reviews,
                referenced_by,
                draft_panel,
            } = sections;
            let body_links = links.into_iter().next().unwrap_or_default();
            // Exclusive render modes: selection annotations while the
            // viewer's draft is open, inline review highlights otherwise.
            let annotated = draft_panel.as_ref().is_some_and(|p| p.draft.is_some());
            let body_html = page_reviews.render_body(&body, annotated, &body_links);
            let status = text(&phase, "status");
            let page = PhaseDetailPage {
                project,
                roadmap,
                stem,
                phase_number: phase["phase"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or_default(),
                title: text(&phase, "title"),
                status_class: phase_status_class(&status),
                status_options: status_options(&vocabulary, &status),
                status,
                completed: phase["completed"].as_str().map(str::to_string),
                body_html,
                body_md: body,
                tags: phase["tags"].as_array().map(|tags| {
                    tags.iter()
                        .filter_map(|tag| tag.as_str().map(str::to_string))
                        .collect()
                }),
                prev_href,
                next_href,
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

/// Request body for `POST /projects/:project/roadmaps/:roadmap/phases`.
#[derive(Deserialize)]
pub struct CreatePhaseRequest {
    slug: String,
    title: String,
    number: Option<u32>,
    body: Option<String>,
    tags: Option<Vec<String>>,
}

/// `POST /projects/:project/roadmaps/:roadmap/phases` — create a new
/// phase, through `phase.create`.
pub async fn create_phase(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, roadmap)): Path<(String, String)>,
    payload: Result<axum::Json<CreatePhaseRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({
        "project": project,
        "roadmap": roadmap,
        "slug": req.slug,
        "title": req.title,
    });
    if let Some(number) = req.number {
        input["number"] = json!(number);
    }
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    if let Some(tags) = req.tags {
        input["tags"] = json!(tags);
    }
    let phase = state
        .run(
            format,
            RequestCall::new(&project, request_actor(&headers)),
            move |session| Ok(session.call("phase.create", input)?.output),
        )
        .await?;

    let location = format!(
        "/projects/{project}/roadmaps/{roadmap}/phases/{}",
        text(&phase, "stem")
    );
    match format {
        ResponseFormat::HalJson => {
            let resource = HalResource::new(phase, &location).with_link(
                "roadmap",
                HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
            );
            Ok(hal_created_response(resource, &location))
        }
        ResponseFormat::Html => Ok(see_other_response(&location)),
    }
}

/// Request body for `PATCH /projects/:project/roadmaps/:roadmap/phases/:phase`.
#[derive(Deserialize)]
pub struct UpdatePhaseRequest {
    status: Option<String>,
    body: Option<String>,
    clear_body: Option<bool>,
    tags: Option<Vec<String>>,
    clear_tags: Option<bool>,
    /// Why the `reviewed` gate is overridden: the call's `gate.override`
    /// entry.
    override_gate: Option<String>,
}

/// `PATCH /projects/:project/roadmaps/:roadmap/phases/:phase` — update a
/// phase, through `phase.update`.
pub async fn update_phase(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, roadmap, phase_id)): Path<(String, String, String)>,
    payload: Result<axum::Json<UpdatePhaseRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "roadmap": roadmap, "stem": phase_id });
    if let Some(status) = req.status {
        input["status"] = json!(status);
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
    let request = gated_call(&project, &headers, req.override_gate);
    let phase = state
        .run(format, request, move |session| {
            Ok(session.call("phase.update", input)?.output["phase"].take())
        })
        .await?;

    let self_href = format!(
        "/projects/{project}/roadmaps/{roadmap}/phases/{}",
        text(&phase, "stem")
    );
    match format {
        ResponseFormat::HalJson => {
            let resource = HalResource::new(phase, &self_href).with_link(
                "roadmap",
                HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
            );
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => Ok(see_other_response(&self_href)),
    }
}
