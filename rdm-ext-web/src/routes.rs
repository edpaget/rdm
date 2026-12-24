//! The one table of the extension's routes: each a page or a resource,
//! with the operation that answers it. The manifest and the dispatch are
//! both read from it.

use rdm_host::http::{request_schema, response_schema};
use rdm_host::{AdapterHints, AssetSpec, OperationSpec, PageOf, RouteMethod, RouteSpec};

use crate::pages::{
    annotations, phases, projects, review_forms, reviews, roadmaps, root, search, tasks,
};
use crate::reads::Reads;
use crate::request::{AUTHOR_COOKIE, Request};
use crate::respond::Answer;

/// What answers a route.
pub(crate) type Handler = fn(&mut Reads<'_>, &Request) -> Answer;

/// What a route answers in, the default first.
#[derive(Clone, Copy)]
enum Answers {
    /// A page, or its resource as HAL or JSON.
    Page,
    /// A resource, as HAL or JSON: it has no page.
    Resource,
    /// A form post: a redirect, or JSON for a script.
    Form,
}

impl Answers {
    fn media_types(self) -> &'static [&'static str] {
        match self {
            Answers::Page => &["text/html", "application/hal+json", "application/json"],
            Answers::Resource => &["application/hal+json", "application/json"],
            Answers::Form => &["text/html", "application/json"],
        }
    }
}

/// One route.
struct Route {
    method: RouteMethod,
    path: &'static str,
    /// The operation is `web.<name>`.
    name: &'static str,
    summary: &'static str,
    answers: Answers,
    handler: Handler,
}

/// A row of [`TABLE`].
macro_rules! route {
    ($method:ident $path:literal $name:literal $answers:ident $handler:path, $summary:literal) => {
        Route {
            method: RouteMethod::$method,
            path: $path,
            name: $name,
            summary: $summary,
            answers: Answers::$answers,
            handler: $handler,
        }
    };
}

/// Every route.
#[rustfmt::skip]
const TABLE: &[Route] = &[
    route!(Get "/" "root" Page root::index,
        "The projects, and where the API starts"),
    route!(Get "/projects" "projects" Page projects::list_projects,
        "The projects"),
    route!(Post "/projects" "project-create" Page projects::create_project,
        "Create a project"),
    route!(Get "/projects/{project}/roadmaps" "roadmaps" Page roadmaps::list_roadmaps,
        "A project's roadmaps"),
    route!(Post "/projects/{project}/roadmaps" "roadmap-create" Page roadmaps::create_roadmap,
        "Create a roadmap"),
    route!(Get "/projects/{project}/roadmaps/{roadmap}" "roadmap" Page roadmaps::get_roadmap,
        "A roadmap and its phases"),
    route!(Patch "/projects/{project}/roadmaps/{roadmap}" "roadmap-update" Page roadmaps::update_roadmap,
        "Update a roadmap"),
    route!(Get "/projects/{project}/roadmaps/{roadmap}/phases" "phases" Page phases::list_phases,
        "A roadmap's phases"),
    route!(Post "/projects/{project}/roadmaps/{roadmap}/phases" "phase-create" Page phases::create_phase,
        "Create a phase"),
    route!(Get "/projects/{project}/roadmaps/{roadmap}/phases/{phase}" "phase" Page phases::get_phase,
        "A phase"),
    route!(Patch "/projects/{project}/roadmaps/{roadmap}/phases/{phase}" "phase-update" Page phases::update_phase,
        "Update a phase"),
    route!(Get "/projects/{project}/tasks" "tasks" Page tasks::list_tasks,
        "A project's tasks"),
    route!(Post "/projects/{project}/tasks" "task-create" Page tasks::create_task,
        "Create a task"),
    route!(Get "/projects/{project}/tasks/{task}" "task" Page tasks::get_task,
        "A task"),
    route!(Patch "/projects/{project}/tasks/{task}" "task-update" Page tasks::update_task,
        "Update a task"),
    route!(Post "/projects/{project}/tasks/{task}/promote" "task-promote" Page tasks::promote_task,
        "Promote a task to a roadmap"),
    route!(Get "/projects/{project}/search" "search" Page search::search_items,
        "Search a project"),
    route!(Get "/projects/{project}/annotations" "annotations" Page annotations::get_annotations,
        "What annotates a source location"),
    route!(Get "/projects/{project}/reviews" "reviews" Resource reviews::list_reviews,
        "A project's reviews"),
    route!(Post "/projects/{project}/reviews" "review-create" Resource reviews::create_review,
        "Start a review"),
    route!(Get "/projects/{project}/reviews/{review_id}" "review" Resource reviews::get_review,
        "A review"),
    route!(Patch "/projects/{project}/reviews/{review_id}" "review-update" Resource reviews::update_review,
        "Close a review"),
    route!(Delete "/projects/{project}/reviews/{review_id}" "review-delete" Resource reviews::delete_review,
        "Delete a draft review"),
    route!(Post "/projects/{project}/reviews/{review_id}/comments" "review-comment-create" Resource reviews::add_comment,
        "Add a comment to a review"),
    route!(Patch "/projects/{project}/reviews/{review_id}/comments/{comment_id}" "review-comment-update" Resource reviews::update_comment,
        "Update a review's comment"),
    route!(Post "/projects/{project}/reviews/{review_id}/submit" "review-submit" Resource reviews::submit_review,
        "Submit a review"),
    route!(Post "/projects/{project}/reviews/form" "review-form-start" Form review_forms::start_review_form,
        "Start or resume the visitor's review"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/comments" "review-form-comment" Form review_forms::add_comment_form,
        "Add a comment to the visitor's review"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/comments/anchor" "review-form-anchor" Form review_forms::anchor_comment_form,
        "Add a comment on selected text"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/comments/{comment_id}/edit" "review-form-edit" Form review_forms::edit_comment_form,
        "Edit a comment of the visitor's review"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/comments/{comment_id}/remove" "review-form-remove" Form review_forms::remove_comment_form,
        "Remove a comment of the visitor's review"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/submit" "review-form-submit" Form review_forms::submit_review_form,
        "Submit the visitor's review"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/dismiss" "review-form-dismiss" Form review_forms::dismiss_review_form,
        "Dismiss a submitted review"),
    route!(Post "/projects/{project}/reviews/{review_id}/form/delete" "review-form-delete" Form review_forms::delete_review_form,
        "Delete the visitor's review"),
];

impl Route {
    /// The name of its operation.
    fn op(&self) -> String {
        format!("web.{}", self.name)
    }

    /// The document its page shows, when it is one's own.
    fn page(&self) -> Option<PageOf> {
        match self.name {
            "roadmap" | "phase" | "task" => Some(PageOf::Document(self.name.to_string())),
            "annotations" => Some(PageOf::Source),
            _ => None,
        }
    }
}

/// The handler of operation `op`, when it is one of the extension's.
pub(crate) fn handler(op: &str) -> Option<Handler> {
    let route = TABLE.iter().find(|route| route.op() == op)?;
    Some(route.handler)
}

/// One operation per route. Each is a request answered with a response, so
/// none is a command.
pub(crate) fn operations() -> Vec<OperationSpec> {
    TABLE
        .iter()
        .map(|route| OperationSpec {
            name: route.op(),
            summary: route.summary.to_string(),
            input: request_schema(),
            output: response_schema(),
            mutates: route.method != RouteMethod::Get,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        })
        .collect()
}

/// The routes, as the manifest declares them.
pub(crate) fn routes() -> Vec<RouteSpec> {
    TABLE
        .iter()
        .map(|route| {
            let mut spec = RouteSpec::new(route.method, route.path, route.op())
                .produces(route.answers.media_types());
            if route.page().is_some() || matches!(route.answers, Answers::Form) {
                spec = spec.cookie(AUTHOR_COOKIE);
            }
            if matches!(route.name, "task-update" | "phase-update") {
                spec = spec.context("gate.override", "override_gate");
            }
            match route.page() {
                Some(page) => spec.page(page),
                None => spec,
            }
        })
        .collect()
}

/// The pages' scripts, stylesheet and icon.
pub(crate) fn assets() -> Vec<AssetSpec> {
    const SCRIPT: &str = "application/javascript; charset=utf-8";
    vec![
        AssetSpec::text("/static/edit.js", SCRIPT, include_str!("../assets/edit.js")),
        AssetSpec::text(
            "/static/review-highlight.js",
            SCRIPT,
            include_str!("../assets/review-highlight.js"),
        ),
        AssetSpec::text(
            "/static/review-anchor.js",
            SCRIPT,
            include_str!("../assets/review-anchor.js"),
        ),
        AssetSpec::text(
            "/static/uncommitted.js",
            SCRIPT,
            include_str!("../assets/uncommitted.js"),
        ),
        AssetSpec::text("/static/sync.js", SCRIPT, include_str!("../assets/sync.js")),
        AssetSpec::text(
            "/static/styles.css",
            "text/css; charset=utf-8",
            rdm_html::STYLES_CSS,
        ),
        // `.ico` is the path browsers ask for; the icon is SVG.
        AssetSpec::text(
            "/favicon.ico",
            "image/svg+xml; charset=utf-8",
            include_str!("../assets/logo.svg"),
        )
        .max_age(86_400),
    ]
}
