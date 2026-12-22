use askama::Template;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use rdm_html::hal::{HalLink, HalResource};

use crate::content_type::ResponseFormat;
use crate::error::json_rejection_response;
use crate::extract::{hal_created_response, hal_response, see_other_response};
use crate::host::{RequestCall, request_actor};
use crate::state::AppState;
use crate::templates::{
    TaskDetailPage, TaskListPage, TaskRow, status_options, status_vocabulary, task_status_class,
};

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
    let author = crate::handlers::review_forms::read_author_cookie(&headers);
    let (session_project, slug, current) =
        (project.clone(), task_slug.clone(), filters.at.is_none());
    let (task, vocabulary, sections) = state
        .run(format, RequestCall::new(&project, None), move |session| {
            let task = session.call("task.show", input)?.output;
            let vocabulary = status_vocabulary(session.spec("task.update"));
            let sections = crate::review_views::page_sections(
                session,
                &session_project,
                format,
                &crate::review_views::PageDoc::Task { slug },
                &text(&task, "body"),
                task["commit"].as_str(),
                current,
                author.as_deref(),
            )?;
            Ok((task, vocabulary, sections))
        })
        .await?;
    let body = text(&task, "body");

    match sections {
        crate::review_views::PageSections::Hal(sections) => {
            let self_href = format!("/projects/{project}/tasks/{task_slug}");
            let resource = sections.apply(
                HalResource::new(task, self_href)
                    .with_link("project", HalLink::new(format!("/projects/{project}"))),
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
            let body_links = links.into_iter().next().unwrap_or_default();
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
