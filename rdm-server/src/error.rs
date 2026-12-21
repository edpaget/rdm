//! Error handling: core errors to RFC 9457 Problem Details responses or HTML error pages.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::problem::ProblemDetail;

use axum::extract::rejection::JsonRejection;

use crate::content_type::ResponseFormat;
use crate::templates::ErrorPage;

/// Content type for RFC 9457 Problem Details responses.
const PROBLEM_JSON: &str = "application/problem+json";

/// Converts a [`ProblemDetail`] into an axum [`Response`] with JSON body.
pub(crate) fn problem_detail_into_response(pd: ProblemDetail) -> Response {
    let status = StatusCode::from_u16(pd.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = serde_json::to_string(&pd).expect("ProblemDetail serialization cannot fail");

    (
        status,
        [(axum::http::header::CONTENT_TYPE, PROBLEM_JSON)],
        body,
    )
        .into_response()
}

/// Returns an error response in the appropriate format (JSON Problem Details or HTML error page).
pub fn error_response(err: rdm_core::error::Error, format: ResponseFormat) -> Response {
    problem_response(ProblemDetail::from(&err), format)
}

/// Returns an extension's error in the appropriate format (JSON Problem
/// Details or HTML error page), its HTTP status from the error's class as
/// [`ProblemDetail`]'s `From<&ExtensionError>` maps it.
pub fn extension_error_response(err: rdm_host::ExtensionError, format: ResponseFormat) -> Response {
    problem_response(ProblemDetail::from(&err), format)
}

/// Returns a reviews-extension error in the appropriate format: a wrapped
/// core error as [`error_response`] answers it, and a review refusal through
/// its class as [`extension_error_response`] answers it.
pub fn review_error_response(err: rdm_ext_reviews::Error, format: ResponseFormat) -> Response {
    match err {
        rdm_ext_reviews::Error::Core(err) => error_response(err, format),
        err => extension_error_response(err.into_extension_error(), format),
    }
}

/// Returns a links-extension error in the appropriate format: a wrapped core
/// error as [`error_response`] answers it, a directory or submodule named
/// as a source path as `422 Unprocessable Content` (it exists, but is not a
/// lookup target the request could ever name as given), and every other
/// links refusal through its class as [`extension_error_response`] answers
/// it.
pub fn link_error_response(err: rdm_ext_links::Error, format: ResponseFormat) -> Response {
    match err {
        rdm_ext_links::Error::Core(err) => error_response(err, format),
        err @ rdm_ext_links::Error::SourcePathNotAFile { .. } => problem_response(
            ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Unprocessable Content".to_string(),
                status: 422,
                detail: Some(err.to_string()),
                instance: None,
            },
            format,
        ),
        err => extension_error_response(err.into_extension_error(), format),
    }
}

/// An error of a server read that goes through more than one of core, the
/// links extension and the reviews extension: a body's links resolved, a
/// code location's annotations composed from document links and review
/// comments.
#[derive(Debug)]
pub enum ServeError {
    /// A core error.
    Core(rdm_core::error::Error),
    /// A links-extension error.
    Links(rdm_ext_links::Error),
    /// A reviews-extension error.
    Reviews(rdm_ext_reviews::Error),
}

impl std::fmt::Display for ServeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServeError::Core(err) => err.fmt(f),
            ServeError::Links(err) => err.fmt(f),
            ServeError::Reviews(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for ServeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ServeError::Core(err) => std::error::Error::source(err),
            ServeError::Links(err) => std::error::Error::source(err),
            ServeError::Reviews(err) => std::error::Error::source(err),
        }
    }
}

impl From<rdm_core::error::Error> for ServeError {
    fn from(err: rdm_core::error::Error) -> Self {
        ServeError::Core(err)
    }
}

impl From<rdm_ext_links::Error> for ServeError {
    fn from(err: rdm_ext_links::Error) -> Self {
        ServeError::Links(err)
    }
}

impl From<rdm_ext_reviews::Error> for ServeError {
    fn from(err: rdm_ext_reviews::Error) -> Self {
        ServeError::Reviews(err)
    }
}

/// Returns a [`ServeError`] in the appropriate format, each variant as
/// [`error_response`], [`link_error_response`] or [`review_error_response`]
/// answers it.
pub fn serve_error_response(err: ServeError, format: ResponseFormat) -> Response {
    match err {
        ServeError::Core(err) => error_response(err, format),
        ServeError::Links(err) => link_error_response(err, format),
        ServeError::Reviews(err) => review_error_response(err, format),
    }
}

/// Returns a tasks-extension error in the appropriate format: a wrapped core
/// error as [`error_response`] answers it, and a task refusal through its
/// class as [`extension_error_response`] answers it.
pub fn task_error_response(err: rdm_ext_tasks::Error, format: ResponseFormat) -> Response {
    match err {
        rdm_ext_tasks::Error::Core(err) => error_response(err, format),
        err => extension_error_response(err.into_extension_error(), format),
    }
}

/// Returns a roadmaps-extension error in the appropriate format: a wrapped
/// core error as [`error_response`] answers it, and a host error or a
/// roadmap refusal through its class as [`extension_error_response`]
/// answers it.
pub fn roadmap_error_response(err: rdm_ext_roadmaps::Error, format: ResponseFormat) -> Response {
    match err {
        rdm_ext_roadmaps::Error::Core(err) => error_response(err, format),
        err => extension_error_response(err.into_extension_error(), format),
    }
}

/// Returns `pd` in the negotiated format: Problem Details JSON, or the HTML
/// error page carrying the same status, title and detail.
pub(crate) fn problem_response(pd: ProblemDetail, format: ResponseFormat) -> Response {
    match format {
        ResponseFormat::HalJson => problem_detail_into_response(pd),
        ResponseFormat::Html => {
            let status =
                StatusCode::from_u16(pd.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let page = ErrorPage {
                status: pd.status,
                title: pd.title.clone(),
                detail: pd.detail.clone(),
            };
            match page.render() {
                Ok(html) => (
                    status,
                    [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    html,
                )
                    .into_response(),
                Err(_) => problem_detail_into_response(pd),
            }
        }
    }
}

/// Returns a `422 Unprocessable Content` response with the given detail message.
pub fn validation_error(detail: String) -> Response {
    problem_detail_into_response(ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Unprocessable Content".to_string(),
        status: 422,
        detail: Some(detail),
        instance: None,
    })
}

/// Wraps an axum [`JsonRejection`] as a `422 Unprocessable Content` Problem Details response.
pub fn json_rejection_response(rejection: JsonRejection) -> Response {
    validation_error(rejection.body_text())
}

/// Wrapper around [`rdm_core::error::Error`] that implements [`IntoResponse`].
///
/// Defaults to JSON Problem Details. For format-aware errors, use [`error_response`] directly.
pub struct AppError(pub rdm_core::error::Error);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let problem = ProblemDetail::from(&self.0);
        problem_detail_into_response(problem)
    }
}

impl From<rdm_core::error::Error> for AppError {
    fn from(err: rdm_core::error::Error) -> Self {
        AppError(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[tokio::test]
    async fn problem_detail_response_status() {
        let pd = ProblemDetail {
            problem_type: "about:blank".to_string(),
            title: "Not Found".to_string(),
            status: 404,
            detail: Some("gone".to_string()),
            instance: None,
        };
        let response = problem_detail_into_response(pd);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn problem_detail_response_content_type() {
        let pd = ProblemDetail {
            problem_type: "about:blank".to_string(),
            title: "Bad Request".to_string(),
            status: 400,
            detail: None,
            instance: None,
        };
        let response = problem_detail_into_response(pd);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
    }

    #[tokio::test]
    async fn app_error_from_core_error() {
        let err = rdm_core::error::Error::ProjectNotFound("demo".to_string());
        let app_err = AppError::from(err);
        let response = app_err.into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], 404);
        assert!(json["detail"].as_str().unwrap().contains("demo"));
    }

    #[tokio::test]
    async fn error_response_html_returns_html() {
        let err = rdm_core::error::Error::ProjectNotFound("demo".to_string());
        let response = error_response(err, ResponseFormat::Html);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains("text/html")
        );
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("404"));
        assert!(html.contains("Not Found"));
    }

    #[tokio::test]
    async fn validation_error_returns_422() {
        let response = validation_error("field is required".to_string());
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], 422);
        assert_eq!(json["title"], "Unprocessable Content");
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("field is required")
        );
    }

    #[tokio::test]
    async fn error_response_json_returns_problem_details() {
        let err = rdm_core::error::Error::ProjectNotFound("demo".to_string());
        let response = error_response(err, ResponseFormat::HalJson);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
    }

    /// A reverse lookup from a code location that names a revision or a path
    /// the source repository does not have answers 404; a directory or
    /// submodule named as a source path answers 422. Every one carries its
    /// message as the detail.
    #[tokio::test]
    async fn source_lookup_refusals_keep_their_status() {
        let cases = [
            (
                rdm_ext_links::Error::SourceRevisionNotFound {
                    rev: "deadbeef".to_string(),
                    location: None,
                },
                StatusCode::NOT_FOUND,
                "Not Found",
            ),
            (
                rdm_ext_links::Error::SourcePathNotFound {
                    path: "src/nope.rs".to_string(),
                    rev: "a".repeat(40),
                },
                StatusCode::NOT_FOUND,
                "Not Found",
            ),
            (
                rdm_ext_links::Error::SourcePathNotAFile {
                    path: "src".to_string(),
                    rev: "a".repeat(40),
                    found: rdm_kernel::source::SourceObjectKind::Tree,
                },
                StatusCode::UNPROCESSABLE_ENTITY,
                "Unprocessable Content",
            ),
        ];
        for (err, status, title) in cases {
            let message = err.to_string();
            let response = link_error_response(err, ResponseFormat::HalJson);
            assert_eq!(response.status(), status, "{message}");
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let pd: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(pd["status"], status.as_u16(), "{message}");
            assert_eq!(pd["title"], title, "{message}");
            assert_eq!(pd["detail"], message.as_str());
        }
    }

    /// The reviews extension's refusals reach a response through their
    /// class: one per status, `LineRangeOutOfRange` now 400 (it was 422
    /// while it was a core error), and a wrapped core error as core maps it.
    #[tokio::test]
    async fn moved_review_refusals_keep_their_status() {
        let cases = [
            (
                rdm_ext_reviews::Error::CommentNotFound {
                    review_id: "r1".to_string(),
                    comment_id: 3,
                },
                StatusCode::NOT_FOUND,
            ),
            (
                rdm_ext_reviews::Error::ReviewNotDraft("r1".to_string()),
                StatusCode::CONFLICT,
            ),
            (
                rdm_ext_reviews::Error::QuoteNotFound {
                    quote: "q".to_string(),
                    commit: None,
                },
                StatusCode::BAD_REQUEST,
            ),
            (
                rdm_ext_reviews::Error::LineRangeOutOfRange {
                    start: 9,
                    end: 9,
                    line_count: 1,
                    commit: None,
                },
                StatusCode::BAD_REQUEST,
            ),
            (
                rdm_ext_reviews::Error::ReviewNotFound("r1".to_string()),
                StatusCode::NOT_FOUND,
            ),
            (
                rdm_ext_reviews::Error::ReviewImplementsNoApprovedPlan("task/t".to_string()),
                StatusCode::BAD_REQUEST,
            ),
        ];
        for (err, status) in cases {
            let message = err.to_string();
            let response = review_error_response(err, ResponseFormat::HalJson);
            assert_eq!(response.status(), status, "{message}");
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let pd: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(pd["status"], status.as_u16(), "{message}");
            if status != StatusCode::NOT_FOUND || message.starts_with("comment") {
                assert_eq!(pd["detail"], message.as_str());
            }
        }
    }
}
