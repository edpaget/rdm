use askama::Template;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hal::{HalLink, HalResource};

use crate::content_type::ResponseFormat;
use crate::error::{json_rejection_response, link_error_response};
use crate::extract::{hal_created_response, hal_response, see_other_response};
use crate::host::{RequestCall, request_actor};
use crate::state::AppState;
use crate::templates::{
    TaskDetailPage, TaskListPage, TaskRow, status_options, status_vocabulary, task_status_class,
};
use rdm_core::item_ref::ItemRef;

/// Query parameters for filtering the task list.
#[derive(Debug, Deserialize, Default)]
pub struct TaskFilters {
    /// Filter by task status, as `task.list` takes it (`all` for every
    /// status).
    pub status: Option<String>,
    /// Filter by priority.
    pub priority: Option<String>,
    /// Filter by tag.
    pub tag: Option<String>,
    /// With no `status`, include completed (done/wont-fix) tasks in the
    /// list.
    pub show_completed: Option<bool>,
}

/// Empty data for the tasks collection wrapper.
#[derive(Serialize)]
struct TasksCollection {}

/// Query parameters for the task detail route.
#[derive(Debug, Deserialize, Default)]
pub struct TaskDetailFilters {
    /// Read the body as it was at a specific git revision.
    pub at: Option<String>,
    /// Inline error message from a redirected review-form action.
    pub draft_error: Option<String>,
}

/// The string at `key` of `value`, or empty.
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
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

/// The open review and comment counts `review.counts` gives for entry
/// `slug` of its `group` (`roadmaps` or `tasks`); none without counts.
pub(crate) fn open_counts(counts: Option<&Value>, group: &str, slug: &str) -> (usize, usize) {
    let entry = counts.map(|counts| &counts[group][slug]);
    let count = |key: &str| {
        entry
            .and_then(|entry| entry[key].as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
    };
    (count("open_reviews"), count("open_comments"))
}

/// `GET /projects/:project/tasks` — list tasks through `task.list`.
///
/// `status` is passed as given. With none, `show_completed=true` lists
/// every status, and otherwise `task.list`'s default (the non-terminal
/// statuses) applies.
pub async fn list_tasks(
    format: ResponseFormat,
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(filters): Query<TaskFilters>,
) -> Result<Response, Response> {
    let show_completed = filters.show_completed.unwrap_or(false);
    let mut input = json!({ "project": project });
    match &filters.status {
        Some(status) => input["status"] = json!(status),
        None if show_completed => input["status"] = json!("all"),
        None => {}
    }
    if let Some(priority) = &filters.priority {
        input["priority"] = json!(priority);
    }
    if let Some(tag) = &filters.tag {
        input["tags"] = json!([tag]);
    }
    let html = format == ResponseFormat::Html;
    let counts_project = project.clone();
    let (tasks, counts) = state
        .run(format, RequestCall::new(&project, None), move |session| {
            let tasks: Vec<Value> = session.read("task.list", input)?;
            let counts = if html {
                session.optional("review.counts", json!({ "project": counts_project }))?
            } else {
                None
            };
            Ok((tasks, counts))
        })
        .await?;

    match format {
        ResponseFormat::HalJson => {
            let embedded = tasks
                .into_iter()
                .map(|task| {
                    let slug = text(&task, "slug");
                    let resource =
                        HalResource::new(task, format!("/projects/{project}/tasks/{slug}"))
                            .with_link("project", HalLink::new(format!("/projects/{project}")));
                    serde_json::to_value(&resource).unwrap()
                })
                .collect();
            let self_href = format!("/projects/{project}/tasks");
            let resource = HalResource::new(TasksCollection {}, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_embedded("tasks", embedded);
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            let rows: Vec<TaskRow> = tasks
                .iter()
                .map(|task| {
                    let slug = text(task, "slug");
                    let (open_reviews, open_comments) =
                        open_counts(counts.as_ref(), "tasks", &slug);
                    let status = text(task, "status");
                    let priority = text(task, "priority");
                    TaskRow {
                        title: text(task, "title"),
                        status_class: task_status_class(&status),
                        status,
                        priority_class: priority.clone(),
                        priority,
                        open_reviews,
                        open_comments,
                        slug,
                    }
                })
                .collect();
            let task_list_path = format!("/projects/{project}/tasks");
            let quick_filters =
                state.quick_filter_views_for_path(&task_list_path, filters.tag.as_deref());
            let page = TaskListPage {
                project,
                tasks: rows,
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

/// `GET /projects/:project/tasks/:task` — task detail, through `task.show`.
pub async fn get_task(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, task_slug)): Path<(String, String)>,
    Query(filters): Query<TaskDetailFilters>,
) -> Result<Response, Response> {
    let mut input = json!({ "project": project, "slug": task_slug });
    if let Some(at) = &filters.at {
        input["at"] = json!(at);
    }
    let (task, vocabulary) = state
        .run(format, RequestCall::new(&project, None), move |session| {
            let task = session.call("task.show", input)?.output;
            Ok((task, status_vocabulary(session.spec("task.update"))))
        })
        .await?;
    let body = text(&task, "body");
    let commit = task["commit"].as_str().map(str::to_string);

    // The body's links, backlinks, reviews and draft panel still read the
    // store here.
    let store = state.store();
    match format {
        ResponseFormat::HalJson => {
            let target = ItemRef::Task {
                slug: task_slug.clone(),
            };
            let body_links = crate::link_render::resolve_body_links(
                state.kinds(),
                &store,
                &project,
                commit.as_deref(),
                &body,
            )
            .map_err(|e| link_error_response(e, format))?;
            let (outgoing_hal, outgoing_json) =
                crate::link_render::outgoing_link_views(&body_links);
            let annotations_hal = crate::link_render::annotations_links(&body_links);
            let (backlink_hal, backlink_json) =
                crate::link_render::backlink_views(state.kinds(), &store, &project, &target)
                    .map_err(|e| link_error_response(e, format))?;

            let self_href = format!("/projects/{project}/tasks/{task_slug}");
            let resource = HalResource::new(task, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_links("rdm:link", outgoing_hal)
                .with_links("rdm:backlink", backlink_hal)
                .with_links("rdm:annotations", annotations_hal)
                .with_embedded("links", outgoing_json)
                .with_embedded("backlinks", backlink_json);

            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            let body_links = crate::link_render::resolve_body_links(
                state.kinds(),
                &store,
                &project,
                commit.as_deref(),
                &body,
            )
            .map_err(|e| link_error_response(e, format))?;
            let referenced_by = crate::link_render::referenced_by(
                state.kinds(),
                &store,
                &project,
                &ItemRef::Task {
                    slug: task_slug.clone(),
                },
            )
            .map_err(|e| link_error_response(e, format))?;
            // Inline highlights index the *current* body; a pinned `?at=`
            // view disables them (quote previews still render).
            let page_reviews = crate::review_views::page_reviews(
                state.kinds(),
                &store,
                &project,
                &crate::review_views::PageDoc::Task { slug: &task_slug },
                filters.at.is_none(),
            )
            .map_err(|e| crate::error::serve_error_response(e, format))?;
            let draft_panel = if filters.at.is_none() {
                Some(
                    crate::review_views::draft_panel(
                        &store,
                        &project,
                        &rdm_core::model::ReviewTarget::Item(ItemRef::Task {
                            slug: task_slug.clone(),
                        }),
                        &[],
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
            let status = text(&task, "status");
            let priority = text(&task, "priority");
            let page = TaskDetailPage {
                project,
                slug: task_slug,
                title: text(&task, "title"),
                status_class: task_status_class(&status),
                status_options: status_options(&vocabulary, &status),
                status,
                priority_class: priority.clone(),
                priority,
                created: text(&task, "created"),
                tags: strings(&task, "tags"),
                body_html,
                body_md: body,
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

/// Request body for `POST /projects/:project/tasks`.
#[derive(Deserialize)]
pub struct CreateTaskRequest {
    slug: String,
    title: String,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    body: Option<String>,
}

/// `POST /projects/:project/tasks` — create a new task, through
/// `task.create`.
pub async fn create_task(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path(project): Path<String>,
    payload: Result<axum::Json<CreateTaskRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "slug": req.slug, "title": req.title });
    if let Some(priority) = req.priority {
        input["priority"] = json!(priority);
    }
    if let Some(tags) = req.tags {
        input["tags"] = json!(tags);
    }
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    let task = state
        .run(
            format,
            RequestCall::new(&project, request_actor(&headers)),
            move |session| Ok(session.call("task.create", input)?.output),
        )
        .await?;

    let location = format!("/projects/{project}/tasks/{}", text(&task, "slug"));
    match format {
        ResponseFormat::HalJson => {
            let resource = HalResource::new(task, &location)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            Ok(hal_created_response(resource, &location))
        }
        ResponseFormat::Html => Ok(see_other_response(&location)),
    }
}

/// Request body for `PATCH /projects/:project/tasks/:task`.
#[derive(Deserialize)]
pub struct UpdateTaskRequest {
    status: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    body: Option<String>,
    clear_body: Option<bool>,
    /// Why the `reviewed` gate is overridden: the call's `gate.override`
    /// entry.
    override_gate: Option<String>,
}

/// The request's calls on `project`, by the request's actor, with the
/// `gate.override` entry `override_gate` gives.
pub(crate) fn gated_call(
    project: &str,
    headers: &axum::http::HeaderMap,
    override_gate: Option<String>,
) -> RequestCall {
    let request = RequestCall::new(project, request_actor(headers));
    match override_gate {
        Some(reason) => request.with_entry("gate.override", json!(reason)),
        None => request,
    }
}

/// `PATCH /projects/:project/tasks/:task` — update a task, through
/// `task.update`.
pub async fn update_task(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, task_slug)): Path<(String, String)>,
    payload: Result<axum::Json<UpdateTaskRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "slug": task_slug });
    for (key, value) in [
        ("status", req.status),
        ("priority", req.priority),
        ("body", req.body),
    ] {
        if let Some(value) = value {
            input[key] = json!(value);
        }
    }
    if let Some(tags) = req.tags {
        input["tags"] = json!(tags);
    }
    if req.clear_body == Some(true) {
        input["clear_body"] = json!(true);
    }
    let request = gated_call(&project, &headers, req.override_gate);
    let task = state
        .run(format, request, move |session| {
            Ok(session.call("task.update", input)?.output["task"].take())
        })
        .await?;

    let self_href = format!("/projects/{project}/tasks/{task_slug}");
    match format {
        ResponseFormat::HalJson => {
            let resource = HalResource::new(task, &self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => Ok(see_other_response(&self_href)),
    }
}

/// Request body for `POST /projects/:project/tasks/:task/promote`.
#[derive(Deserialize)]
pub struct PromoteTaskRequest {
    roadmap_slug: String,
}

/// `POST /projects/:project/tasks/:task/promote` — promote a task to a
/// roadmap, through `roadmap.promote`.
pub async fn promote_task(
    format: ResponseFormat,
    headers: axum::http::HeaderMap,
    State(state): State<AppState>,
    Path((project, task_slug)): Path<(String, String)>,
    payload: Result<axum::Json<PromoteTaskRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let input = json!({
        "project": project,
        "task_slug": task_slug,
        "roadmap_slug": req.roadmap_slug,
    });
    let roadmap = state
        .run(
            format,
            RequestCall::new(&project, request_actor(&headers)),
            move |session| Ok(session.call("roadmap.promote", input)?.output),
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

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::Request;
    use rdm_core::item_ref::ItemRef;
    use tempfile::TempDir;
    use tower::ServiceExt;

    use rdm_core::model::Priority;
    use rdm_ext_tasks::model::TaskStatus;

    use crate::router::build_router;
    use crate::state::AppState;

    fn setup() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_ext_tasks::ops::create_task(
            &mut store,
            rdm_ext_tasks::ops::CreateTask {
                project: "demo",
                slug: "bug-fix",
                title: "Fix the Bug",
                priority: Priority::High,
                tags: Some(vec!["bug".to_string()]),
                body: Some("Bug details.\n"),
            },
        )
        .unwrap();
        rdm_ext_tasks::ops::create_task(
            &mut store,
            rdm_ext_tasks::ops::CreateTask {
                project: "demo",
                slug: "feature",
                title: "New Feature",
                priority: Priority::Low,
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
    async fn list_tasks_returns_all() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tasks = json["_embedded"]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
    }

    #[tokio::test]
    async fn list_tasks_filter_by_priority() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks?priority=high")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tasks = json["_embedded"]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0]["priority"], "high");
    }

    #[tokio::test]
    async fn list_tasks_filter_by_tag() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks?tag=bug")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tasks = json["_embedded"]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0]["title"], "Fix the Bug");
    }

    #[tokio::test]
    async fn list_tasks_invalid_status_returns_400() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks?status=bogus")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("expected one of"), "{detail}");
        assert!(detail.contains("bogus"));
        assert!(detail.contains("needs-review"));
        assert!(detail.contains("reviewed"));
    }

    #[tokio::test]
    async fn list_tasks_invalid_priority_returns_400() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks?priority=bogus")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
    }

    #[tokio::test]
    async fn get_task_returns_detail() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["slug"], "bug-fix");
        assert_eq!(json["title"], "Fix the Bug");
        assert_eq!(json["body"], "Bug details.\n");
        assert_eq!(json["_links"]["project"]["href"], "/projects/demo");
    }

    #[tokio::test]
    async fn get_task_not_found() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/nonexistent")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn list_tasks_project_not_found() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/nonexistent/tasks")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn list_tasks_returns_html() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks")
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
        assert!(html.contains("Fix the Bug"));
        assert!(html.contains("New Feature"));
        assert!(html.contains("badge-high"));
    }

    #[tokio::test]
    async fn get_task_returns_html() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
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
        assert!(html.contains("Fix the Bug"));
        assert!(html.contains("Bug details."));
        assert!(html.contains("badge-high"));
        assert!(html.contains("#main-content"));
        assert!(html.contains("aria-current=\"page\""));
    }

    #[tokio::test]
    async fn get_task_html_includes_status_edit_form() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("data-rdm-edit"));
        assert!(html.contains("data-rdm-method=\"PATCH\""));
        assert!(html.contains("action=\"/projects/demo/tasks/bug-fix\""));
        assert!(html.contains("<select id=\"task-status-edit\" name=\"status\">"));
        for s in [
            "open",
            "in-progress",
            "needs-review",
            "reviewed",
            "done",
            "wont-fix",
        ] {
            assert!(
                html.contains(&format!("value=\"{s}\"")),
                "missing option value={s} in:\n{html}"
            );
        }
        // Freshly created task — its status is "open"; verify it is marked selected.
        assert!(html.contains("value=\"open\" selected"));
    }

    #[tokio::test]
    async fn get_task_html_includes_body_edit_form() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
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
        assert!(html.contains("action=\"/projects/demo/tasks/bug-fix\""));
        assert!(html.contains("<textarea"));
        assert!(html.contains("name=\"body\""));
        // The raw markdown body must appear inside the textarea.
        assert!(
            html.contains("Bug details."),
            "raw markdown body missing in:\n{html}"
        );
    }

    #[tokio::test]
    async fn get_task_html_tag_edit_form_renders_when_no_tags() {
        // `feature` task in setup() has no tags; tag editor should still render
        // with an empty input value and the Clear button still present.
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/feature")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(!html.contains("<dt>Tags</dt>"), "Tags row should be absent");
        assert!(html.contains("id=\"task-tags-edit\""));
        assert!(
            html.contains("value=\"\""),
            "empty tag input value missing in:\n{html}"
        );
        assert!(html.contains("name=\"clear_tags\""));
    }

    #[tokio::test]
    async fn get_task_html_includes_tag_edit_form() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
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
        assert!(html.contains("action=\"/projects/demo/tasks/bug-fix\""));
        assert!(html.contains("name=\"tags\""));
        assert!(
            html.contains("value=\"bug\""),
            "missing pre-populated tag input value in:\n{html}"
        );
        assert!(
            html.contains("name=\"clear_tags\"") && html.contains("value=\"true\""),
            "missing clear_tags submitter in:\n{html}"
        );
    }

    #[tokio::test]
    async fn get_task_404_returns_html_error() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks/nonexistent")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Not Found"));
    }

    fn post_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    fn patch_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::patch(uri)
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn create_task_returns_201() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks",
                r#"{"slug":"new-task","title":"New Task","priority":"high","tags":["ui"]}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/tasks/new-task"
        );
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["slug"], "new-task");
        assert_eq!(json["title"], "New Task");
        assert_eq!(json["priority"], "high");
    }

    #[tokio::test]
    async fn create_task_defaults_to_medium_priority() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks",
                r#"{"slug":"bare","title":"Bare Task"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["priority"], "medium");
    }

    #[tokio::test]
    async fn create_task_duplicate_returns_409() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks",
                r#"{"slug":"bug-fix","title":"Duplicate"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
    }

    #[tokio::test]
    async fn create_task_missing_project_returns_404() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/nonexistent/tasks",
                r#"{"slug":"x","title":"X"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn create_task_invalid_priority_returns_400() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks",
                r#"{"slug":"x","title":"X","priority":"bogus"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
    }

    #[tokio::test]
    async fn create_task_html_returns_303() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::post("/projects/demo/tasks")
                    .header("accept", "text/html")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        r#"{"slug":"new-task","title":"New Task"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/tasks/new-task"
        );
    }

    #[tokio::test]
    async fn update_task_status() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(patch_json(
                "/projects/demo/tasks/bug-fix",
                r#"{"status":"done"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "done");
    }

    #[tokio::test]
    async fn update_task_priority() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(patch_json(
                "/projects/demo/tasks/bug-fix",
                r#"{"priority":"critical"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["priority"], "critical");
    }

    #[tokio::test]
    async fn update_task_multiple_fields() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(patch_json(
                "/projects/demo/tasks/bug-fix",
                r#"{"status":"done","priority":"low","tags":["fixed"]}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "done");
        assert_eq!(json["priority"], "low");
        assert_eq!(json["tags"][0], "fixed");
    }

    #[tokio::test]
    async fn update_task_not_found_returns_404() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(patch_json(
                "/projects/demo/tasks/nonexistent",
                r#"{"status":"done"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn update_task_invalid_status_returns_400() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(patch_json(
                "/projects/demo/tasks/bug-fix",
                r#"{"status":"bogus"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("expected one of"), "{detail}");
        assert!(detail.contains("bogus"));
        assert!(detail.contains("needs-review"));
        assert!(detail.contains("reviewed"));
    }

    #[tokio::test]
    async fn patch_task_clears_body_with_empty_string() {
        let (_dir, state) = setup();
        let app = build_router(state.clone());
        let response = app
            .oneshot(patch_json(
                "/projects/demo/tasks/bug-fix",
                r#"{"clear_body":true}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 200);

        let app2 = build_router(state);
        let response = app2
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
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
    async fn update_task_html_returns_303() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::patch("/projects/demo/tasks/bug-fix")
                    .header("accept", "text/html")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(r#"{"status":"done"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/tasks/bug-fix"
        );
    }

    #[tokio::test]
    async fn promote_task_returns_201() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks/bug-fix/promote",
                r#"{"roadmap_slug":"bug-fix-roadmap"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 201);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/roadmaps/bug-fix-roadmap"
        );
    }

    #[tokio::test]
    async fn promote_task_old_task_gone() {
        let (_dir, state) = setup();
        let app = build_router(state.clone());
        // Promote the task
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks/bug-fix/promote",
                r#"{"roadmap_slug":"bug-fix-rm"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 201);

        // Original task should be gone
        let app2 = build_router(state);
        let response = app2
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn promote_task_not_found_returns_404() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(post_json(
                "/projects/demo/tasks/nonexistent/promote",
                r#"{"roadmap_slug":"x"}"#,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn promote_task_html_returns_303() {
        let (_dir, state) = setup();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::post("/projects/demo/tasks/bug-fix/promote")
                    .header("accept", "text/html")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(r#"{"roadmap_slug":"bug-fix-rm"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers().get("location").unwrap(),
            "/projects/demo/roadmaps/bug-fix-rm"
        );
    }

    /// Helper to set up a project with tasks in various statuses (open, done, wont-fix).
    fn setup_with_completed() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_ext_tasks::ops::create_task(
            &mut store,
            rdm_ext_tasks::ops::CreateTask {
                project: "demo",
                slug: "open-task",
                title: "Open Task",
                priority: Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_ext_tasks::ops::create_task(
            &mut store,
            rdm_ext_tasks::ops::CreateTask {
                project: "demo",
                slug: "done-task",
                title: "Done Task",
                priority: Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_ext_tasks::ops::update_task(
            &mut store,
            "demo",
            "done-task",
            Some(TaskStatus::Done),
            None,
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
        .unwrap();
        rdm_ext_tasks::ops::create_task(
            &mut store,
            rdm_ext_tasks::ops::CreateTask {
                project: "demo",
                slug: "wontfix-task",
                title: "Wont Fix Task",
                priority: Priority::Low,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_ext_tasks::ops::update_task(
            &mut store,
            "demo",
            "wontfix-task",
            Some(TaskStatus::WontFix),
            None,
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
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
    async fn list_tasks_hides_completed_by_default_html() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("Open Task"));
        assert!(!html.contains("Done Task"));
        assert!(!html.contains("Wont Fix Task"));
        assert!(html.contains("Show completed tasks"));
    }

    #[tokio::test]
    async fn list_tasks_shows_completed_when_requested_html() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks?show_completed=true")
                    .header("accept", "text/html")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("Open Task"));
        assert!(html.contains("Done Task"));
        assert!(html.contains("Wont Fix Task"));
        assert!(html.contains("Hide completed tasks"));
    }

    #[tokio::test]
    async fn list_tasks_hides_completed_by_default_hal() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tasks = json["_embedded"]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0]["title"], "Open Task");
    }

    #[tokio::test]
    async fn list_tasks_shows_completed_when_requested_hal() {
        let (_dir, state) = setup_with_completed();
        let app = build_router(state);
        let response = app
            .oneshot(
                Request::get("/projects/demo/tasks?show_completed=true")
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let tasks = json["_embedded"]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 3);
    }

    // -- reviews section & open-review counts --

    use rdm_core::model::ReviewTarget;
    use rdm_ext_reviews::model::{Anchor, Verdict};

    /// Authors a review of the `bug-fix` task via core ops; returns its id.
    fn author_review(state: &AppState, anchor: Option<Anchor>, submit: bool) -> String {
        let mut store = state.store();
        let doc = rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "reviewer",
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "bug-fix".to_string(),
                }),
                body: Some("Task review summary."),
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        rdm_ext_reviews::ops::add_comment(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &id,
                body: "Look at this.",
                doc: None,
                anchor,
                ..Default::default()
            },
        )
        .unwrap();
        if submit {
            rdm_ext_reviews::ops::submit_review(
                &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
                "demo",
                &id,
                Some(Verdict::Approve),
            )
            .unwrap();
        }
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

    #[tokio::test]
    async fn get_task_html_renders_reviews_section_with_highlight() {
        let (_dir, state) = setup();
        let id = author_review(
            &state,
            Some(Anchor::TextQuote {
                quote: "Bug details.".to_string(),
                prefix: String::new(),
                suffix: String::new(),
            }),
            true,
        );
        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(html.contains(r#"<section id="reviews""#), "got: {html}");
        assert!(html.contains(r#"badge-approve">Approve</span>"#));
        assert!(html.contains("Task review summary."));
        assert!(html.contains("Look at this."));
        assert!(html.contains(&format!(
            r#"<mark class="rdm-anchor" data-rdm-anchor="{id}-c1">Bug details.</mark>"#
        )));
    }

    /// Sends a JSON `POST` through the router, asserting `status`, and
    /// returns the parsed response body.
    async fn post_json_ok(
        state: &AppState,
        uri: &str,
        body: serde_json::Value,
        status: u16,
    ) -> serde_json::Value {
        let response = build_router(state.clone())
            .oneshot(
                Request::post(uri)
                    .header("accept", "application/hal+json")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{uri}");
        let bytes = to_bytes(response.into_body(), 262144).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    /// A comment added over REST with `line` renders its range label and the
    /// captured snippet in the task page's Reviews section once submitted.
    #[tokio::test]
    async fn get_task_html_renders_a_line_anchored_comment_range_and_snippet() {
        let (_dir, state) = setup();
        {
            let mut store = rdm_store_fs::FsStore::new(&state.plan_root);
            let mut task = rdm_ext_tasks::io::load_task(&store, "demo", "bug-fix").unwrap();
            task.body = "Bug details.\nStep two.\nStep three.\n".to_string();
            rdm_ext_tasks::io::write_task(&mut store, "demo", "bug-fix", &task).unwrap();
            rdm_kernel::store::Store::commit(&mut store).unwrap();
        }
        let review = post_json_ok(
            &state,
            "/projects/demo/reviews",
            serde_json::json!({ "target": "task/bug-fix", "author": "reviewer" }),
            201,
        )
        .await;
        let id = review["id"].as_str().unwrap().to_string();
        post_json_ok(
            &state,
            &format!("/projects/demo/reviews/{id}/comments"),
            serde_json::json!({ "body": "Look at these lines.", "line": "2-3" }),
            201,
        )
        .await;
        post_json_ok(
            &state,
            &format!("/projects/demo/reviews/{id}/submit"),
            serde_json::json!({ "verdict": "approve" }),
            200,
        )
        .await;

        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(
            html.contains(r#"<p class="anchor-label anchor-lines">lines 2-3</p>"#),
            "got: {html}"
        );
        assert!(
            html.contains("Step two.\nStep three.</blockquote>"),
            "got: {html}"
        );
        assert!(html.contains("Look at these lines."), "got: {html}");
    }

    /// An `rdm:` link written inside a review summary or comment body must
    /// get the same item/broken rewrite as roadmap/phase/task bodies, never
    /// a raw `rdm:`-scheme href (which no browser can navigate).
    #[tokio::test]
    async fn get_task_html_renders_rdm_links_in_review_bodies() {
        let (_dir, state) = setup();
        let mut store = state.store();
        let doc = rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "reviewer",
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "bug-fix".to_string(),
                }),
                body: Some("See [the other task](rdm:task/feature) for context."),
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        rdm_ext_reviews::ops::add_comment(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &id,
                body: "Also see [a ghost](rdm:task/does-not-exist).",
                doc: None,
                anchor: None,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_ext_reviews::ops::submit_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            "demo",
            &id,
            Some(Verdict::Comment),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(
            html.contains(
                r#"<a class="rdm-link-item rdm-status-open" href="/projects/demo/tasks/feature">the other task</a>"#
            ),
            "review summary link did not get item-link markup: {html}"
        );
        assert!(
            html.contains(r#"<span class="rdm-link-broken" title="target not found: task/does-not-exist">a ghost</span>"#),
            "review comment link did not get broken-link markup: {html}"
        );
        assert!(
            !html.contains("href=\"rdm:"),
            "a raw, non-navigable rdm: href leaked into the rendered page: {html}"
        );
    }

    /// Reviewer-controlled fields (author, anchor quote) must render
    /// entity-escaped: Askama auto-escaping is the XSS boundary for review
    /// content, so pin it.
    #[tokio::test]
    async fn get_task_html_escapes_reviewer_controlled_fields() {
        let (_dir, state) = setup();
        let mut store = state.store();
        let doc = rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "<script>alert(1)</script>",
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "bug-fix".to_string(),
                }),
                body: Some("Summary."),
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        // The quote does not occur in the task body, so it renders through
        // the unresolved stored-quote preview path.
        rdm_ext_reviews::ops::add_comment(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &id,
                body: "Hostile quote.",
                doc: None,
                anchor: Some(Anchor::TextQuote {
                    quote: "<b>x</b>".to_string(),
                    prefix: String::new(),
                    suffix: String::new(),
                }),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_ext_reviews::ops::submit_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            "demo",
            &id,
            Some(Verdict::Comment),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        // Askama escapes with numeric character references.
        assert!(
            html.contains("&#60;script&#62;alert(1)&#60;/script&#62;"),
            "author must render entity-escaped: {html}"
        );
        assert!(
            !html.contains("<script>alert(1)</script>"),
            "raw author markup must never reach the page: {html}"
        );
        assert!(
            html.contains("&#60;b&#62;x&#60;/b&#62;"),
            "quote must render entity-escaped: {html}"
        );
        assert!(
            !html.contains("<b>x</b>"),
            "raw quote markup must never reach the page: {html}"
        );
    }

    #[tokio::test]
    async fn get_task_html_hides_draft_reviews() {
        let (_dir, state) = setup();
        author_review(&state, None, false);
        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(!html.contains(r#"<section id="reviews""#), "got: {html}");
        assert!(!html.contains("Look at this."));
    }

    #[tokio::test]
    async fn list_tasks_html_shows_open_review_counts() {
        let (_dir, state) = setup();
        author_review(&state, None, true);
        let html = get_html(&state, "/projects/demo/tasks").await;
        assert!(
            html.contains(r#"<th scope="col">Reviews</th>"#),
            "got: {html}"
        );
        assert!(
            html.contains(
                r#"<a href="/projects/demo/tasks/bug-fix#reviews">1 open (1 comments)</a>"#
            ),
            "got: {html}"
        );
    }

    #[tokio::test]
    async fn list_tasks_html_dash_when_no_open_reviews() {
        let (_dir, state) = setup();
        let html = get_html(&state, "/projects/demo/tasks").await;
        assert!(
            !html.contains("#reviews\">"),
            "no count link without open reviews: {html}"
        );
    }

    // -- draft panel --

    #[tokio::test]
    async fn get_task_html_shows_start_review_form_when_no_draft() {
        let (_dir, state) = setup();
        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(html.contains(r#"id="review-draft""#), "got: {html}");
        assert!(html.contains(r#"action="/projects/demo/reviews/form""#));
        assert!(html.contains(r#"value="task/bug-fix""#));
        assert!(html.contains(r#"<label for="review-author""#));
        // Task pages have no doc-scope dropdown.
        assert!(!html.contains("draft-new-comment-doc"));
    }

    /// Exclusive render modes on the task page: an open draft switches
    /// the body from phase-6 inline highlights to `rdm-src` selection
    /// annotations; without a draft (pinned by
    /// `get_task_html_renders_reviews_section_with_highlight`) the
    /// highlight renders and no annotations do.
    #[tokio::test]
    async fn get_task_html_annotates_body_when_draft_open() {
        let (_dir, state) = setup();
        // A submitted review whose anchor resolves...
        author_review(
            &state,
            Some(Anchor::TextQuote {
                quote: "Bug details.".to_string(),
                prefix: String::new(),
                suffix: String::new(),
            }),
            true,
        );
        // ...and the viewer's own open draft.
        author_review(&state, None, false);
        let response = build_router(state.clone())
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
                    .header("accept", "text/html")
                    .header("cookie", "rdm_author=reviewer")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 262144).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(
            html.contains(r#"<div class="body-content" data-rdm-annotated>"#),
            "{html}"
        );
        assert!(html.contains(r#"<span class="rdm-src" data-so="#), "{html}");
        assert!(!html.contains("<mark"), "exclusive modes: {html}");
        assert!(html.contains("data-rdm-anchor-action="), "{html}");
    }

    /// AC5: a task referenced by a phase's `rdm:` link shows a "Referenced
    /// by" section listing that phase.
    #[tokio::test]
    async fn get_task_html_shows_referenced_by_section() {
        let (_dir, state) = setup();
        let mut store = state.store();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "alpha",
                title: "Alpha",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "alpha",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("See [the bug](rdm:task/bug-fix)."),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(html.contains("Referenced by"), "got: {html}");
        assert!(
            html.contains(
                r#"<a href="/projects/demo/roadmaps/alpha/phases/phase-1-design">Phase 1: Design</a>"#
            ),
            "got: {html}"
        );
    }

    /// AC5: the section is absent entirely when there are no backlinks.
    #[tokio::test]
    async fn get_task_html_omits_referenced_by_when_no_backlinks() {
        let (_dir, state) = setup();
        let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
        assert!(!html.contains("Referenced by"), "got: {html}");
        assert!(!html.contains("referenced-by-section"), "got: {html}");
    }

    /// AC6: the JSON detail response carries resolved outgoing links and
    /// backlinks as HAL `_links`/`_embedded`.
    #[tokio::test]
    async fn get_task_json_includes_link_relations() {
        let (_dir, state) = setup();
        let mut store = state.store();
        rdm_ext_tasks::ops::update_task(
            &mut store,
            "demo",
            "bug-fix",
            None,
            None,
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Set("See [the feature](rdm:task/feature) too.".to_string()),
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "alpha",
                title: "Alpha",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "alpha",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("See [the bug](rdm:task/bug-fix)."),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        let response = build_router(state.clone())
            .oneshot(
                Request::get("/projects/demo/tasks/bug-fix")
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
            "/projects/demo/tasks/feature"
        );
        let links_embedded = json["_embedded"]["links"].as_array().unwrap();
        assert_eq!(links_embedded.len(), 1);
        assert_eq!(links_embedded[0]["kind"], "item");
        assert_eq!(links_embedded[0]["exists"], true);

        assert_eq!(
            json["_links"]["rdm:backlink"]["href"],
            "/projects/demo/roadmaps/alpha/phases/phase-1-design"
        );
        let backlinks_embedded = json["_embedded"]["backlinks"].as_array().unwrap();
        assert_eq!(backlinks_embedded.len(), 1);
        assert_eq!(backlinks_embedded[0]["kind"], "phase");
    }
}
