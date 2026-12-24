//! The task list and task pages, and the writes of a task.

use rdm_html::hal::{HalLink, HalResource};
use rdm_kernel::kind::DocRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{strings, text};
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer};
use crate::review_views::{DetailSections, PageDoc, PageSections, page_sections};
use crate::templates::{
    LastChangedView, TaskDetailPage, TaskListPage, TaskRow, status_options, task_status_class,
};

/// Query parameters for filtering the task list.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct TaskFilters {
    /// Filter by task status, as `task.list` takes it (`all` for every
    /// status).
    pub(crate) status: Option<String>,
    /// Filter by priority.
    pub(crate) priority: Option<String>,
    /// Filter by tag.
    pub(crate) tag: Option<String>,
    /// With no `status`, include completed (done/wont-fix) tasks in the
    /// list.
    pub(crate) show_completed: Option<bool>,
}

/// Empty data for the tasks collection wrapper.
#[derive(Serialize)]
struct TasksCollection {}

/// Query parameters for the task detail route.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct TaskDetailFilters {
    /// Read the body as it was at a specific git revision.
    pub(crate) at: Option<String>,
    /// Inline error message from a redirected review-form action.
    pub(crate) draft_error: Option<String>,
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
pub(crate) fn list_tasks(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let filters: TaskFilters = request.query()?;
    let format = request.format();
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
    let tasks: Vec<Value> = reads.read("task.list", input)?;
    let counts = if format == Format::Html {
        reads.optional("review.counts", json!({ "project": project }))?
    } else {
        None
    };

    match format {
        Format::Data => {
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
            respond::data(request, resource)
        }
        Format::Html => {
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
                        last_changed: LastChangedView::of(task),
                        slug,
                    }
                })
                .collect();
            let task_list_path = format!("/projects/{project}/tasks");
            let quick_filters = reads.quick_filter_views(&task_list_path, filters.tag.as_deref());
            let page = TaskListPage {
                chrome: reads.chrome(Some(&project))?,
                project,
                tasks: rows,
                show_completed,
                quick_filters,
                active_tag: filters.tag,
            };
            respond::page(&page)
        }
    }
}

/// `GET /projects/:project/tasks/:task` — task detail, through `task.show`.
pub(crate) fn get_task(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let task_slug = request.param("task");
    let filters: TaskDetailFilters = request.query()?;
    let format = request.format();
    let mut input = json!({ "project": project, "slug": task_slug });
    if let Some(at) = &filters.at {
        input["at"] = json!(at);
    }
    let author = request.author();
    let task = reads.call("task.show", input)?;
    let vocabulary = reads.statuses("task");
    let sections = page_sections(
        reads,
        &project,
        format,
        &PageDoc::Task {
            slug: task_slug.clone(),
        },
        &text(&task, "body"),
        task["commit"].as_str(),
        filters.at.is_none(),
        author.as_deref(),
    )?;
    let body = text(&task, "body");
    let history = reads.history(&project, &DocRef::new("task", task_slug.as_str()));

    match sections {
        PageSections::Hal(sections) => {
            let self_href = format!("/projects/{project}/tasks/{task_slug}");
            let mut resource = sections.apply(
                HalResource::new(task, self_href)
                    .with_link("project", HalLink::new(format!("/projects/{project}"))),
            );
            if let Some(history) = history {
                resource = resource.with_link("rdm:history", HalLink::new(history));
            }
            respond::data(request, resource)
        }
        PageSections::Html(sections) => {
            let DetailSections {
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
            let doc = format!("task/{task_slug}");
            let aside = reads.document_slot("task.aside", &project, doc, filters.at.as_deref())?;
            let page = TaskDetailPage {
                chrome: reads.chrome(Some(&project))?,
                aside,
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
                last_changed: LastChangedView::of(&task),
                history,
            };
            respond::page(&page)
        }
    }
}

/// Request body for `POST /projects/:project/tasks`.
#[derive(Deserialize)]
pub(crate) struct CreateTaskRequest {
    slug: String,
    title: String,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    body: Option<String>,
}

/// `POST /projects/:project/tasks` — create a new task, through
/// `task.create`.
pub(crate) fn create_task(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let req: CreateTaskRequest = request.json()?;
    let format = request.format();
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
    let task = reads.call("task.create", input)?;

    let location = format!("/projects/{project}/tasks/{}", text(&task, "slug"));
    match format {
        Format::Data => {
            let resource = HalResource::new(task, &location)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            respond::created(request, resource, &location)
        }
        Format::Html => Ok(respond::redirect(&location)),
    }
}

/// Request body for `PATCH /projects/:project/tasks/:task`.
#[derive(Deserialize)]
pub(crate) struct UpdateTaskRequest {
    status: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    body: Option<String>,
    clear_body: Option<bool>,
    /// Why the `reviewed` gate is overridden. The server makes it the call's
    /// `gate.override` entry, as the route declares; here it is only held to
    /// be a string.
    #[serde(rename = "override_gate")]
    _override_gate: Option<String>,
}

/// `PATCH /projects/:project/tasks/:task` — update a task, through
/// `task.update`.
pub(crate) fn update_task(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let task_slug = request.param("task");
    let req: UpdateTaskRequest = request.json()?;
    let format = request.format();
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
    let task = reads.call("task.update", input)?["task"].take();

    let self_href = format!("/projects/{project}/tasks/{task_slug}");
    match format {
        Format::Data => {
            let resource = HalResource::new(task, &self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            respond::data(request, resource)
        }
        Format::Html => Ok(respond::redirect(&self_href)),
    }
}

/// Request body for `POST /projects/:project/tasks/:task/promote`.
#[derive(Deserialize)]
pub(crate) struct PromoteTaskRequest {
    roadmap_slug: String,
}

/// `POST /projects/:project/tasks/:task/promote` — promote a task to a
/// roadmap, through `roadmap.promote`.
pub(crate) fn promote_task(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let task_slug = request.param("task");
    let req: PromoteTaskRequest = request.json()?;
    let format = request.format();
    let input = json!({
        "project": project,
        "task_slug": task_slug,
        "roadmap_slug": req.roadmap_slug,
    });
    let roadmap = reads.call("roadmap.promote", input)?;

    let location = format!("/projects/{project}/roadmaps/{}", text(&roadmap, "slug"));
    match format {
        Format::Data => {
            let resource = HalResource::new(roadmap, &location)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            respond::created(request, resource, &location)
        }
        Format::Html => Ok(respond::redirect(&location)),
    }
}
