use askama::Template;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use rdm_host::{ErrorClass, ExtensionError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hal::{HalLink, HalResource};

use crate::content_type::ResponseFormat;
use crate::error::{json_rejection_response, link_error_response};
use crate::extract::{hal_created_response, hal_response, see_other_response};
use crate::handlers::phases::carries_tag;
use crate::handlers::tasks::open_counts;
use crate::host::{RequestCall, request_actor};
use crate::state::AppState;
use crate::templates::{
    PhaseRow, RoadmapDetailPage, RoadmapSummaryView, RoadmapsPage, phase_status_class,
};
use rdm_core::item_ref::ItemRef;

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
    let (mut detail, phases) = state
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
            Ok((detail, phases))
        })
        .await?;
    let body = text(&detail, "body");
    let status = text(&detail, "status");

    match format {
        ResponseFormat::HalJson => {
            // The body's links and backlinks still read the store here.
            let store = state.store();
            let target = ItemRef::Roadmap {
                roadmap: roadmap.clone(),
            };
            // A roadmap body carries no stamped commit (only phases/tasks
            // do), so a code link in it always falls back to the project's
            // default branch.
            let body_links = crate::link_render::resolve_body_links(
                state.kinds(),
                &store,
                &project,
                None,
                &body,
            )
            .map_err(|e| link_error_response(e, format))?;
            let (outgoing_hal, outgoing_json) =
                crate::link_render::outgoing_link_views(&body_links);
            let annotations_hal = crate::link_render::annotations_links(&body_links);
            let (backlink_hal, backlink_json) =
                crate::link_render::backlink_views(state.kinds(), &store, &project, &target)
                    .map_err(|e| link_error_response(e, format))?;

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
            let resource = HalResource::new(detail, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_links("rdm:link", outgoing_hal)
                .with_links("rdm:backlink", backlink_hal)
                .with_links("rdm:annotations", annotations_hal)
                .with_embedded("phases", phase_embedded)
                .with_embedded("links", outgoing_json)
                .with_embedded("backlinks", backlink_json);

            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            // The body's links, backlinks, reviews and draft panel still
            // read the store here, the reviews' phases included.
            let store = state.store();
            let all_phases = rdm_ext_roadmaps::io::list_phases(&store, &project, &roadmap)
                .map_err(|e| {
                    crate::error::extension_error_response(e.into_extension_error(), format)
                })?;
            let shown: Vec<String> = phases.iter().map(|phase| text(phase, "stem")).collect();
            let shown_phases: Vec<_> = all_phases
                .iter()
                .filter(|(stem, _)| shown.contains(stem))
                .cloned()
                .collect();
            let priority = optional_text(&detail, "priority");
            let detail_path = format!("/projects/{project}/roadmaps/{roadmap}");
            let quick_filters =
                state.quick_filter_views_for_path(&detail_path, filters.tag.as_deref());
            let body_links = crate::link_render::resolve_body_links(
                state.kinds(),
                &store,
                &project,
                None,
                &body,
            )
            .map_err(|e| link_error_response(e, format))?;
            let referenced_by = crate::link_render::referenced_by(
                state.kinds(),
                &store,
                &project,
                &ItemRef::Roadmap {
                    roadmap: roadmap.clone(),
                },
            )
            .map_err(|e| link_error_response(e, format))?;
            // Inline highlights index the *current* body; a pinned `?at=`
            // view disables them (quote previews still render). Doc-scoped
            // comments never highlight here — they link through to their
            // phase instead. Note: the phases may be tag-filtered; a
            // comment scoped to a filtered-out phase degrades to a
            // stem-only link label.
            let page_reviews = crate::review_views::page_reviews(
                state.kinds(),
                &store,
                &project,
                &crate::review_views::PageDoc::Roadmap {
                    roadmap: &roadmap,
                    phases: &shown_phases,
                },
                filters.at.is_none(),
            )
            .map_err(|e| crate::error::serve_error_response(e, format))?;
            // The draft panel's `doc` dropdowns list the *unfiltered*
            // phases.
            let draft_panel = if filters.at.is_none() {
                Some(
                    crate::review_views::draft_panel(
                        &store,
                        &project,
                        &rdm_core::model::ReviewTarget::Item(ItemRef::Roadmap {
                            roadmap: roadmap.clone(),
                        }),
                        &all_phases,
                        crate::handlers::review_forms::read_author_cookie(&headers).as_deref(),
                    )
                    .map_err(|e| crate::error::review_error_response(e, format))?,
                )
            } else {
                None
            };
            // Exclusive render modes: selection annotations while the
            // viewer's draft is open, inline review highlights otherwise.
            let annotated = draft_panel.as_ref().is_some_and(|p| p.draft.is_some());
            let body_html = page_reviews.render_body(&body, annotated, &body_links);
            // Each phase body renders into its collapsed disclosure, one
            // markdown render per phase per request; collapsed-by-default
            // keeps the browser cost off the initial view. Inline
            // highlights deliberately do NOT extend into these bodies —
            // doc-scoped comments keep linking through to the phase page —
            // so annotations are the only instrumentation here. Each phase
            // gets its OWN resolved-link list, using ITS OWN containing
            // commit — a shared context would mis-resolve rev-less code
            // links inside phase bodies.
            let mut phase_rows: Vec<PhaseRow> = Vec::with_capacity(phases.len());
            for phase in &phases {
                let phase_body = text(phase, "body");
                let body_html = if filters.at.is_none() && !phase_body.is_empty() {
                    let phase_links = crate::link_render::resolve_body_links(
                        state.kinds(),
                        &store,
                        &project,
                        phase["commit"].as_str(),
                        &phase_body,
                    )
                    .map_err(|e| link_error_response(e, format))?;
                    Some(if annotated {
                        crate::markdown::render_markdown_annotated_with_links(
                            &phase_body,
                            &phase_links,
                        )
                    } else {
                        crate::markdown::render_markdown_with_links(&phase_body, &phase_links)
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

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::Request;
    use rdm_core::item_ref::ItemRef;
    use rdm_extkit::test_support::seed::{SeedTask, seed_task};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use crate::router::build_router;
    use crate::state::AppState;

    fn setup() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "alpha",
                title: "Alpha Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "alpha",
                slug: "first",
                title: "First Phase",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "alpha",
                slug: "second",
                title: "Second Phase",
                number: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::set_phase_status(
            &mut store,
            crate::test_kinds(),
            "demo",
            "alpha",
            "phase-1-first",
            "done",
        )
        .unwrap();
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

    /// Create a setup with an additional completed roadmap ("beta") for filter tests.
    fn setup_with_completed() -> (TempDir, AppState) {
        let (dir, state) = setup();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "beta",
                title: "Beta Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "beta",
                slug: "only",
                title: "Only Phase",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::set_phase_status(
            &mut store,
            crate::test_kinds(),
            "demo",
            "beta",
            "phase-1-only",
            "done",
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        (dir, state)
    }

    #[tokio::test]
    async fn list_roadmaps_hides_completed_by_default_html() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("Alpha Roadmap"));
        assert!(!html.contains("Beta Roadmap"));
        assert!(html.contains("Show completed roadmaps"));
    }

    #[tokio::test]
    async fn list_roadmaps_shows_completed_when_requested_html() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps?show_completed=true")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("Alpha Roadmap"));
        assert!(html.contains("Beta Roadmap"));
        assert!(html.contains("Hide completed roadmaps"));
    }

    #[tokio::test]
    async fn list_roadmaps_hides_completed_by_default_hal_json() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
        assert_eq!(roadmaps.len(), 1);
        assert_eq!(roadmaps[0]["slug"], "alpha");
    }

    #[tokio::test]
    async fn list_roadmaps_shows_completed_when_requested_hal_json() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps?show_completed=true")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
        assert_eq!(roadmaps.len(), 2);
    }

    #[tokio::test]
    async fn list_roadmaps_returns_summaries() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
        assert_eq!(roadmaps.len(), 1);
        assert_eq!(roadmaps[0]["slug"], "alpha");
        assert_eq!(roadmaps[0]["total_phases"], 2);
        assert_eq!(roadmaps[0]["done_phases"], 1);
    }

    #[tokio::test]
    async fn get_roadmap_returns_detail_with_phases() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["slug"], "alpha");
        assert_eq!(json["title"], "Alpha Roadmap");
        assert_eq!(json["_links"]["project"]["href"], "/projects/demo");
        let phases = json["_embedded"]["phases"].as_array().unwrap();
        assert_eq!(phases.len(), 2);
        assert_eq!(phases[0]["number"], 1);
    }

    #[tokio::test]
    async fn get_roadmap_not_found() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/nonexistent")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn list_roadmaps_project_not_found() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/nonexistent/roadmaps")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn list_roadmaps_returns_html() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Alpha Roadmap"));
        assert!(html.contains("1/2 phases done"));
    }

    #[tokio::test]
    async fn get_roadmap_returns_html() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Alpha Roadmap"));
        assert!(html.contains("First Phase"));
        assert!(html.contains("badge-done"));
    }

    fn post_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn create_roadmap_returns_201() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/roadmaps",
                r#"{"slug":"beta","title":"Beta Roadmap"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/roadmaps/beta"
        );
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["slug"], "beta");
        assert_eq!(json["title"], "Beta Roadmap");
    }

    #[tokio::test]
    async fn create_roadmap_missing_project_returns_404() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/nonexistent/roadmaps",
                r#"{"slug":"beta","title":"Beta"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn create_roadmap_duplicate_returns_409() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/roadmaps",
                r#"{"slug":"alpha","title":"Alpha Again"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
    }

    #[tokio::test]
    async fn create_roadmap_html_returns_303() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::post("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(r#"{"slug":"beta","title":"Beta"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/roadmaps/beta"
        );
    }

    #[tokio::test]
    async fn list_roadmaps_hal_json_includes_status() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
        assert_eq!(roadmaps[0]["status"], "in-progress");
    }

    #[tokio::test]
    async fn list_roadmaps_html_includes_status_badge() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("badge-in-progress"));
    }

    #[tokio::test]
    async fn get_roadmap_hal_json_includes_status() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "in-progress");
    }

    /// Create a setup with a roadmap that has priority set.
    fn setup_with_priority() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "alpha",
                title: "Alpha Roadmap",
                body: None,
                priority: Some(rdm_core::model::Priority::High),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "alpha",
                slug: "first",
                title: "First Phase",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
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
    async fn list_roadmaps_html_includes_priority_badge() {
        let (_dir, state) = setup_with_priority();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            html.contains("Priority"),
            "should have Priority column header"
        );
        assert!(
            html.contains("badge-high"),
            "should have priority badge class"
        );
        assert!(html.contains(">high<"), "should display priority text");
    }

    #[tokio::test]
    async fn list_roadmaps_html_no_priority_shows_dash() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            html.contains("Priority"),
            "should have Priority column header"
        );
        assert!(
            html.contains("\u{2014}"),
            "should show em-dash when no priority set"
        );
        // Verify no priority badge markup is rendered (CSS definitions contain
        // "badge-low" etc. so we check for the actual badge span pattern).
        assert!(
            !html.contains(r#"class="badge badge-low"#)
                && !html.contains(r#"class="badge badge-high"#),
            "should not render any priority badge span"
        );
    }

    #[tokio::test]
    async fn get_roadmap_html_no_priority_omits_badge() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        // Verify no priority badge markup is rendered (CSS definitions contain
        // "badge-low" etc. so we check for the actual badge span pattern).
        assert!(
            !html.contains(r#"class="badge badge-low"#)
                && !html.contains(r#"class="badge badge-medium"#)
                && !html.contains(r#"class="badge badge-high"#)
                && !html.contains(r#"class="badge badge-critical"#),
            "should not render any priority badge span"
        );
    }

    #[tokio::test]
    async fn get_roadmap_html_includes_priority_badge() {
        let (_dir, state) = setup_with_priority();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            html.contains("badge-high"),
            "should have priority badge class"
        );
        assert!(html.contains(">high<"), "should display priority text");
    }

    #[tokio::test]
    async fn get_roadmap_html_includes_status_badge() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("badge-in-progress"));
    }

    /// Setup with two roadmaps: `tagged` (tags: foo, bar) and `untagged-rm`.
    /// `tagged` has phase 1 with tag foo, phase 2 with no tag.
    fn setup_with_tags() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "tagged",
                title: "Tagged Roadmap",
                body: None,
                priority: None,
                tags: Some(vec!["foo".to_string(), "bar".to_string()]),
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "tagged",
                slug: "first",
                title: "First",
                number: Some(1),
                body: None,
                tags: Some(vec!["foo".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "tagged",
                slug: "second",
                title: "Second",
                number: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "untagged-rm",
                title: "Untagged Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "untagged-rm",
                slug: "only",
                title: "Only",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            quick_filters: vec![rdm_core::config::QuickFilter {
                label: "Foo".to_string(),
                tag: "foo".to_string(),
            }],
            ..Default::default()
        };
        (dir, state)
    }

    #[tokio::test]
    async fn list_roadmaps_filter_by_tag_hal() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps?tag=foo")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
        assert_eq!(roadmaps.len(), 1);
        assert_eq!(roadmaps[0]["slug"], "tagged");
        // tags appear in the summary
        let tags = roadmaps[0]["tags"].as_array().unwrap();
        assert_eq!(tags.len(), 2);
    }

    #[tokio::test]
    async fn list_roadmaps_unknown_tag_returns_empty() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps?tag=does-not-exist")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["_embedded"]["roadmaps"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn get_roadmap_returns_tags_in_detail() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/tagged")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tags = json["tags"].as_array().unwrap();
        assert!(tags.iter().any(|t| t == "foo"));
    }

    #[tokio::test]
    async fn create_roadmap_persists_tags() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::post("/projects/demo/roadmaps")
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        r#"{"slug":"new","title":"New","tags":["x","y"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tags = json["tags"].as_array().unwrap();
        assert_eq!(tags.len(), 2);
    }

    #[tokio::test]
    async fn update_roadmap_replaces_tags() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::patch("/projects/demo/roadmaps/tagged")
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(r#"{"tags":["only"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tags = json["tags"].as_array().unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0], "only");
    }

    #[tokio::test]
    async fn update_roadmap_clear_tags() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::patch("/projects/demo/roadmaps/tagged")
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(r#"{"clear_tags":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json.get("tags").is_none() || json["tags"].is_null());
    }

    #[tokio::test]
    async fn get_roadmap_html_tag_edit_form_renders_when_no_tags() {
        // `untagged-rm` in setup_with_tags has no tags; the editor should still
        // render with an empty input value and the Clear button.
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/untagged-rm")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            !html.contains("class=\"tags\""),
            "tags paragraph should be absent in:\n{html}"
        );
        assert!(html.contains("id=\"roadmap-tags-edit\""));
        assert!(
            html.contains("value=\"\""),
            "empty tag input value missing in:\n{html}"
        );
        assert!(html.contains("name=\"clear_tags\""));
    }

    #[tokio::test]
    async fn get_roadmap_html_includes_tag_edit_form() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/tagged")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<details"));
        assert!(html.contains("<summary"));
        assert!(html.contains("data-rdm-edit"));
        assert!(html.contains("data-rdm-method=\"PATCH\""));
        assert!(html.contains("action=\"/projects/demo/roadmaps/tagged\""));
        assert!(html.contains("name=\"tags\""));
        assert!(
            html.contains("value=\"foo, bar\""),
            "missing pre-populated tag input value in:\n{html}"
        );
        assert!(
            html.contains("name=\"clear_tags\"") && html.contains("value=\"true\""),
            "missing clear_tags submitter in:\n{html}"
        );
    }

    #[tokio::test]
    async fn update_roadmap_conflicting_tag_fields_returns_400() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::patch("/projects/demo/roadmaps/tagged")
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        r#"{"tags":["x"],"clear_tags":true}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
    }

    #[tokio::test]
    async fn patch_roadmap_clears_body_with_empty_string() {
        let (_dir, state) = setup();
        // First seed a body so we have something to clear.
        let app = build_router(state.clone());
        let response = app
            .oneshot(
                Request::patch("/projects/demo/roadmaps/alpha")
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        r#"{"body":"Initial roadmap body."}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);

        // Now clear it.
        let app2 = build_router(state.clone());
        let response = app2
            .oneshot(
                Request::patch("/projects/demo/roadmaps/alpha")
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(r#"{"clear_body":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);

        let app3 = build_router(state);
        let response = app3
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            !html.contains(r#"<div class="body-content">"#),
            "body-content div should be gone after clearing"
        );
    }

    #[tokio::test]
    async fn list_roadmaps_html_renders_quick_filter_chips() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            html.contains("quick-filter-chips"),
            "should render chip nav"
        );
        assert!(
            html.contains(r#"href="/projects/demo/roadmaps?tag=foo""#),
            "chip href should target the page with ?tag=<tag>"
        );
        assert!(html.contains(">Foo</a>"));
        // No active highlight when no tag selected.
        assert!(!html.contains(r#"class="quick-filter-chip active""#));
        // No "All" link without active filter.
        assert!(!html.contains(r#"class="quick-filter-clear""#));
    }

    #[tokio::test]
    async fn list_roadmaps_html_active_chip_highlighted() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps?tag=foo")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains(r#"class="quick-filter-chip active""#));
        assert!(html.contains(r#"aria-current="true""#));
        assert!(
            html.contains(r#"class="quick-filter-clear""#),
            "should render All link"
        );
    }

    #[tokio::test]
    async fn get_roadmap_html_includes_body_edit_form() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<details"));
        assert!(html.contains("<summary"));
        assert!(html.contains("data-rdm-edit"));
        assert!(html.contains("data-rdm-method=\"PATCH\""));
        assert!(html.contains("action=\"/projects/demo/roadmaps/alpha\""));
        assert!(html.contains("<textarea"));
        assert!(html.contains("name=\"body\""));
    }

    #[tokio::test]
    async fn get_roadmap_html_filters_phases_by_tag() {
        let (_dir, state) = setup_with_tags();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/roadmaps/tagged?tag=foo")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        // First phase has tag foo and should appear; second has no tags and should not.
        assert!(html.contains("phase-1-first"));
        assert!(!html.contains("phase-2-second"));
    }

    // -- reviews section & open-review counts --

    use rdm_core::model::ReviewTarget;
    use rdm_ext_reviews::model::{Anchor, CommentDoc, CommentDocKind, Verdict};

    /// Text-quote anchor with empty context (fine for unique quotes).
    fn tq(quote: &str) -> Anchor {
        Anchor::TextQuote {
            quote: quote.to_string(),
            prefix: String::new(),
            suffix: String::new(),
        }
    }

    /// Authors a submitted review with the given comments via core ops;
    /// returns the review id.
    fn author_submitted_review(
        state: &AppState,
        target: ReviewTarget,
        comments: &[(Option<Anchor>, Option<CommentDoc>, &str)],
    ) -> String {
        let mut store = state.store();
        let doc = rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "reviewer",
                target,
                body: Some("Summary."),
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        for (anchor, doc_scope, body) in comments {
            rdm_ext_reviews::ops::add_comment(
                &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
                rdm_ext_reviews::ops::AddComment {
                    project: "demo",
                    review_id: &id,
                    body,
                    doc: doc_scope.clone(),
                    anchor: anchor.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        rdm_ext_reviews::ops::submit_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            "demo",
            &id,
            Some(Verdict::Comment),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        id
    }

    async fn get_html(state: &AppState, uri: &str) -> String {
        let response = build_router(state.clone())
            .oneshot(
                Request::get(uri)
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 262144).await.unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    /// A `setup()` variant whose roadmap has body text to anchor into.
    fn setup_with_roadmap_body() -> (TempDir, AppState) {
        let (dir, state) = setup();
        let mut store = state.store();
        let mut roadmap_doc = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "alpha").unwrap();
        roadmap_doc.body = "Intro paragraph. The roadmap span here. Outro.\n".to_string();
        rdm_ext_roadmaps::io::write_roadmap(&mut store, "demo", "alpha", &roadmap_doc).unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        (dir, state)
    }

    #[tokio::test]
    async fn get_roadmap_html_renders_reviews_section_with_highlight() {
        let (_dir, state) = setup_with_roadmap_body();
        let id = author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            &[(Some(tq("roadmap span")), None, "About this span.")],
        );
        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        assert!(html.contains(r#"<section id="reviews""#), "got: {html}");
        assert!(html.contains(r#"badge-verdict-comment">Comment</span>"#));
        assert!(html.contains(&format!(
            r#"<mark class="rdm-anchor" data-rdm-anchor="{id}-c1">roadmap span</mark>"#
        )));
    }

    #[tokio::test]
    async fn get_roadmap_html_doc_scoped_comment_links_through_to_phase() {
        let (_dir, state) = setup_with_roadmap_body();
        let id = author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            &[(
                None,
                Some(CommentDoc {
                    kind: CommentDocKind::Phase,
                    stem: "phase-2-second".to_string(),
                }),
                "Scoped into the phase.",
            )],
        );
        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        assert!(html.contains("Scoped into the phase."), "got: {html}");
        assert!(
            html.contains("View in Phase 2: Second Phase"),
            "cross-link label must name the phase: {html}"
        );
        assert!(html.contains(&format!(
            r#"href="/projects/demo/roadmaps/alpha/phases/phase-2-second#comment-{id}-c1""#
        )));
        // Doc-scoped comments never highlight in the roadmap body.
        assert!(!html.contains("<mark"), "got: {html}");
    }

    #[tokio::test]
    async fn list_roadmaps_html_shows_rolled_up_review_counts() {
        let (_dir, state) = setup();
        // One roadmap-targeted review with 1 open comment, one
        // phase-targeted review with 2 — the roadmap row must roll them up
        // to 2 open reviews / 3 open comments.
        author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            &[(None, None, "Roadmap note.")],
        );
        author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-1-first".to_string(),
            }),
            &[(None, None, "First."), (None, None, "Second.")],
        );

        let html = get_html(&state, "/projects/demo/roadmaps?show_completed=true").await;
        assert!(
            html.contains(
                r#"<a href="/projects/demo/roadmaps/alpha#reviews">2 open (3 comments)</a>"#
            ),
            "got: {html}"
        );
    }

    #[tokio::test]
    async fn list_roadmaps_html_dash_when_no_open_reviews() {
        let (_dir, state) = setup();
        let html = get_html(&state, "/projects/demo/roadmaps").await;
        assert!(
            html.contains(r#"<th scope="col">Reviews</th>"#),
            "got: {html}"
        );
        assert!(
            !html.contains("#reviews\">"),
            "no count link without open reviews"
        );
    }

    // -- draft panel --

    /// The roadmap draft panel's `doc` dropdowns list every phase — even
    /// when a `?tag=` filter narrows the phase table on the same page.
    #[tokio::test]
    async fn get_roadmap_html_draft_panel_doc_dropdown_lists_all_phases() {
        let (_dir, state) = setup();
        let mut store = state.store();
        rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "ed",
                target: rdm_core::model::ReviewTarget::Item(ItemRef::Roadmap {
                    roadmap: "alpha".to_string(),
                }),
                body: None,
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let response = build_router(state.clone())
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha?tag=no-phase-has-this")
                    .header("accept", "text/html")
                    .header("cookie", "rdm_author=ed")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 262144).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("Your pending review"), "got: {html}");
        assert!(
            html.contains(r#"id="draft-new-comment-doc""#),
            "roadmap pages carry the doc dropdown: {html}"
        );
        assert!(html.contains(r#"<option value="phase-1-first">Phase 1: First Phase</option>"#));
        assert!(html.contains(r#"<option value="phase-2-second">Phase 2: Second Phase</option>"#));
        assert!(html.contains(">Whole roadmap</option>"));
    }

    // -- per-phase disclosures & selection annotations --

    /// Like [`setup`] but with markdown bodies on the roadmap and both
    /// phases, so disclosure/annotation content is observable.
    fn setup_with_bodies() -> (TempDir, AppState) {
        let (dir, state) = setup();
        let mut store = state.store();
        let mut roadmap_doc = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "alpha").unwrap();
        roadmap_doc.body = "Roadmap body with a roadmap span here.\n".to_string();
        rdm_ext_roadmaps::io::write_roadmap(&mut store, "demo", "alpha", &roadmap_doc).unwrap();
        for (stem, body) in [
            ("phase-1-first", "First phase body with **bold** text.\n"),
            ("phase-2-second", "Second phase body plain.\n"),
        ] {
            rdm_extkit::test_support::seed::edit_phase(
                &mut store,
                crate::test_kinds(),
                "demo",
                "alpha",
                stem,
                &[],
                Some(&|_: &str| body.to_string()),
            )
            .unwrap();
        }
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        (dir, state)
    }

    /// Starts a draft roadmap review by "ed" (the cookie identity the
    /// annotation tests browse with).
    fn start_roadmap_draft(state: &AppState) {
        let mut store = state.store();
        rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Roadmap {
                    roadmap: "alpha".to_string(),
                }),
                body: None,
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }

    async fn get_html_with_cookie(state: &AppState, uri: &str, cookie: &str) -> String {
        let response = build_router(state.clone())
            .oneshot(
                Request::get(uri)
                    .header("accept", "text/html")
                    .header("cookie", cookie)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 262144).await.unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    /// Under `FsStore` (no history) a pinned `?at=` view fails cleanly at
    /// the handler boundary with the HTML error page — it never reaches
    /// the disclosure/annotation rendering path. The full pinned-render
    /// handler test is deferred to the git-backed-server task; the
    /// template-level behavior is pinned by
    /// `templates::tests::roadmap_detail_pinned_revision_renders_summary_only_disclosures`.
    #[tokio::test]
    async fn get_roadmap_html_at_revision_with_fs_store_surfaces_error_page() {
        let (_dir, state) = setup_with_bodies();
        let response = build_router(state.clone())
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha?at=deadbeef")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        let ct = response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(ct.contains("text/html"), "{ct}");
        let body = to_bytes(response.into_body(), 262144).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"), "{html}");
        assert!(
            !html.contains("phase-disclosure"),
            "error page, not the detail view: {html}"
        );
        assert!(!html.contains("rdm-src"), "{html}");
    }

    #[tokio::test]
    async fn get_roadmap_html_renders_collapsed_details_per_phase() {
        let (_dir, state) = setup_with_bodies();
        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        for stem in ["phase-1-first", "phase-2-second"] {
            assert!(
                html.contains(&format!(
                    r#"<details class="phase-disclosure" id="phase-{stem}">"#
                )),
                "disclosure for {stem}: {html}"
            );
        }
        // Collapsed by default: never an `open` attribute on disclosures.
        assert!(
            !html.contains(r#"<details class="phase-disclosure" open"#)
                && !html.contains(r#"id="phase-phase-1-first" open"#),
            "disclosures must be collapsed: {html}"
        );
        // Summary carries number, title, and status badge.
        assert!(html.contains(r#"<span class="phase-number">1</span>"#));
        assert!(html.contains(r#"<span class="phase-title">First Phase</span>"#));
        assert!(html.contains(r#"badge-done">done</span>"#), "{html}");
        // Phase bodies render inside.
        assert!(html.contains("First phase body with <strong>bold</strong> text."));
        assert!(html.contains("Second phase body plain."));
        // The phase-page link lives in the disclosure body, after the
        // summary (not inside it, where a link would split the toggle's
        // click target).
        let summary_end = html.find("</summary>").unwrap();
        let link = html
            .find(r#"href="/projects/demo/roadmaps/alpha/phases/phase-1-first">Open phase page"#)
            .expect("phase-page link present");
        assert!(summary_end < link, "link must follow the summary");
    }

    /// Native `<details>/<summary>` is the disclosure widget (keyboard-
    /// and screen-reader-accessible with zero JS): the summary is the
    /// element's first child, and the old phase `<table>` is gone.
    #[tokio::test]
    async fn get_roadmap_html_phase_disclosure_structure_is_accessible() {
        let (_dir, state) = setup_with_bodies();
        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        let details = html
            .find(r#"<details class="phase-disclosure" id="phase-phase-1-first">"#)
            .unwrap();
        let after = &html[details..];
        let summary = after.find("<summary>").unwrap();
        assert!(
            after[..summary].trim_end().ends_with('>'),
            "summary must be the details' first child"
        );
        assert!(
            !html.contains("<th scope=\"col\">Phase</th>"),
            "the phase table is replaced by disclosures: {html}"
        );
    }

    #[tokio::test]
    async fn get_roadmap_html_phase_body_carries_doc_attr_when_draft_open() {
        let (_dir, state) = setup_with_bodies();
        start_roadmap_draft(&state);
        let html =
            get_html_with_cookie(&state, "/projects/demo/roadmaps/alpha", "rdm_author=ed").await;
        // Phase bodies: annotated, and stamped with THEIR doc stem.
        assert!(
            html.contains(
                r#"<div class="body-content" data-rdm-doc="phase-1-first" data-rdm-annotated>"#
            ),
            "{html}"
        );
        assert!(
            html.contains(
                r#"<div class="body-content" data-rdm-doc="phase-2-second" data-rdm-annotated>"#
            ),
            "{html}"
        );
        // Annotation spans present, with per-document offsets: the first
        // phase's body ("First phase body with " = bytes 0..22 of ITS OWN
        // document) starts at source offset 0.
        assert!(
            html.contains(
                r#"<span class="rdm-src" data-so="0" data-se="22">First phase body with"#
            ),
            "{html}"
        );
        // The roadmap's own body: annotated, but with NO doc attr.
        assert!(
            html.contains(r#"<div class="body-content" data-rdm-annotated>"#),
            "{html}"
        );
    }

    /// The exclusive-mode boundary, pinned: phase-6 inline highlights do
    /// NOT extend into roadmap-page phase bodies (doc-scoped comments keep
    /// linking through to the phase page), and without an open draft no
    /// annotation spans render anywhere.
    #[tokio::test]
    async fn get_roadmap_html_phase_bodies_plain_when_no_draft() {
        let (_dir, state) = setup_with_bodies();
        author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            &[(
                Some(tq("First phase body")),
                Some(CommentDoc {
                    kind: CommentDocKind::Phase,
                    stem: "phase-1-first".to_string(),
                }),
                "Phase-scoped remark.",
            )],
        );
        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        // Phase body renders in the disclosure, plain.
        assert!(html.contains("First phase body with <strong>bold</strong> text."));
        assert!(!html.contains("rdm-src"), "no annotations without a draft");
        assert!(
            !html.contains("<mark"),
            "doc-scoped comments never highlight inline on the roadmap page: {html}"
        );
        // The cross-link to the phase page remains the way to the highlight.
        assert!(
            html.contains("#comment-") && html.contains("phases/phase-1-first"),
            "{html}"
        );
    }

    /// With a submitted review anchored to the ROADMAP body and no open
    /// draft, the phase-6 inline highlight still renders (regression for
    /// the exclusive-mode split).
    #[tokio::test]
    async fn get_roadmap_html_highlight_renders_when_no_draft() {
        let (_dir, state) = setup_with_bodies();
        let id = author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            &[(Some(tq("roadmap span")), None, "About this span.")],
        );
        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        assert!(
            html.contains(&format!(
                r#"<mark class="rdm-anchor" data-rdm-anchor="{id}-c1">roadmap span</mark>"#
            )),
            "{html}"
        );
        assert!(!html.contains("rdm-src"), "no annotations without a draft");
    }

    /// With an open draft the same page swaps to annotations: no `<mark>`
    /// renders even though a submitted review's anchor resolves.
    #[tokio::test]
    async fn get_roadmap_html_draft_open_annotates_instead_of_highlighting() {
        let (_dir, state) = setup_with_bodies();
        author_submitted_review(
            &state,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            &[(Some(tq("roadmap span")), None, "About this span.")],
        );
        start_roadmap_draft(&state);
        let html =
            get_html_with_cookie(&state, "/projects/demo/roadmaps/alpha", "rdm_author=ed").await;
        assert!(!html.contains("<mark"), "exclusive modes: {html}");
        assert!(html.contains("rdm-src"), "annotations active: {html}");
        // The quote preview in the reviews section still renders.
        assert!(html.contains("roadmap span"), "{html}");
    }

    /// AC1/AC5: a phase body's `rdm:` link renders on the roadmap detail
    /// page (each phase disclosure gets its own resolved-link context), and
    /// a roadmap referenced by another document shows a "Referenced by"
    /// section.
    #[tokio::test]
    async fn get_roadmap_html_renders_phase_link_and_referenced_by() {
        let (_dir, state) = setup();
        let mut store = state.store();
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug: "fix-bug",
                title: "Fix bug",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::edit_phase(
            &mut store,
            crate::test_kinds(),
            "demo",
            "alpha",
            "phase-2-second",
            &[],
            Some(&|_: &str| "See [the bug](rdm:task/fix-bug).".to_string()),
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "beta",
                title: "Beta Roadmap",
                body: Some("See [alpha](rdm:roadmap/alpha)."),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let html = get_html(&state, "/projects/demo/roadmaps/alpha").await;
        assert!(
            html.contains(
                r#"<a class="rdm-link-item rdm-status-open" href="/projects/demo/tasks/fix-bug">the bug</a>"#
            ),
            "got: {html}"
        );
        assert!(html.contains("Referenced by"), "got: {html}");
        assert!(
            html.contains(r#"<a href="/projects/demo/roadmaps/beta">Beta Roadmap</a>"#),
            "got: {html}"
        );
    }

    #[tokio::test]
    async fn get_roadmap_json_includes_link_relations() {
        let (_dir, state) = setup();
        let mut store = state.store();
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug: "referenced",
                title: "Referenced",
                ..Default::default()
            },
        )
        .unwrap();
        let mut roadmap_doc = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "alpha").unwrap();
        roadmap_doc.body = "See [the task](rdm:task/referenced).".to_string();
        rdm_ext_roadmaps::io::write_roadmap(&mut store, "demo", "alpha", &roadmap_doc).unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "beta",
                title: "Beta Roadmap",
                body: Some("See [alpha](rdm:roadmap/alpha)."),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let response = build_router(state.clone())
            .oneshot(
                Request::get("/projects/demo/roadmaps/alpha")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(
            json["_links"]["rdm:link"]["href"],
            "/projects/demo/tasks/referenced"
        );
        let links_embedded = json["_embedded"]["links"].as_array().unwrap();
        assert_eq!(links_embedded.len(), 1);
        assert_eq!(links_embedded[0]["kind"], "item");
        assert_eq!(links_embedded[0]["exists"], true);

        assert_eq!(
            json["_links"]["rdm:backlink"]["href"],
            "/projects/demo/roadmaps/beta"
        );
        let backlinks_embedded = json["_embedded"]["backlinks"].as_array().unwrap();
        assert_eq!(backlinks_embedded.len(), 1);
        assert_eq!(backlinks_embedded[0]["kind"], "roadmap");
    }
}
