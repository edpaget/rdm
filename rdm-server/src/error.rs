//! Error responses: RFC 9457 Problem Details, or the HTML error page.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::problem::ProblemDetail;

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

/// Returns `pd` in the negotiated format: Problem Details JSON, or the HTML
/// error page carrying the same status, title and detail, whose links home go
/// to `home`.
pub(crate) fn problem_response(
    pd: ProblemDetail,
    format: ResponseFormat,
    home: &'static str,
) -> Response {
    match format {
        ResponseFormat::HalJson => problem_detail_into_response(pd),
        ResponseFormat::Html => {
            let status =
                StatusCode::from_u16(pd.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let page = ErrorPage {
                home,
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
    async fn error_response_html_returns_html() {
        let err = rdm_core::error::Error::ProjectNotFound("demo".to_string());
        let response = problem_response(ProblemDetail::from(&err), ResponseFormat::Html, "/ops");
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
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let html = String::from_utf8(body.to_vec()).unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("404"));
        assert!(html.contains("Not Found"));
        assert!(html.contains(r#"<a href="/ops">Return to home</a>"#));
    }

    #[tokio::test]
    async fn error_response_json_returns_problem_details() {
        let err = rdm_core::error::Error::ProjectNotFound("demo".to_string());
        let response = problem_response(ProblemDetail::from(&err), ResponseFormat::HalJson, "/ops");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
    }
}
