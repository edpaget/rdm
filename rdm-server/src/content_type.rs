use std::str::FromStr;

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;

/// The one of `available`, media types in order of preference, that the
/// request's `Accept` header asks for: the first on a tie, and when there is
/// no header, it does not parse or it accepts none of them.
///
/// # Panics
///
/// When `available` is empty.
pub(crate) fn negotiate<'a>(headers: &HeaderMap, available: &[&'a str]) -> &'a str {
    let types: Vec<mediatype::MediaType<'a>> = available
        .iter()
        .filter_map(|text| mediatype::MediaType::parse(text).ok())
        .collect();
    headers
        .get(axum::http::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| headers_accept::Accept::from_str(value).ok())
        .and_then(|accept| accept.negotiate(&types).cloned())
        .and_then(|matched| {
            available
                .iter()
                .find(|text| mediatype::MediaType::parse(text).is_ok_and(|given| given == matched))
        })
        .copied()
        .unwrap_or(available[0])
}

/// The response format negotiated from the `Accept` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseFormat {
    /// `application/hal+json`
    HalJson,
    /// `text/html`
    Html,
}

impl<S: Send + Sync> FromRequestParts<S> for ResponseFormat {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        // text/html listed first so it wins on wildcard ties (browser-friendly default)
        Ok(
            match negotiate(&parts.headers, &["text/html", "application/hal+json"]) {
                "application/hal+json" => ResponseFormat::HalJson,
                _ => ResponseFormat::Html,
            },
        )
    }
}

/// The representation a generic route answers in, negotiated from the
/// `Accept` header among `text/html`, `application/hal+json` and
/// `application/json`.
///
/// `text/html` wins a tie and is the default — a browser's `*/*`, no
/// `Accept` at all, or one that does not parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Representation {
    /// `application/json`: the plain value.
    Json,
    /// `application/hal+json`: the value with `_links`.
    Hal,
    /// `text/html`: a page.
    Html,
}

impl<S: Send + Sync> FromRequestParts<S> for Representation {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let available = ["text/html", "application/hal+json", "application/json"];
        Ok(match negotiate(&parts.headers, &available) {
            "application/hal+json" => Representation::Hal,
            "application/json" => Representation::Json,
            _ => Representation::Html,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request;

    async fn representation(accept: Option<&str>) -> Representation {
        let mut builder = Request::builder().method("GET").uri("/");
        if let Some(val) = accept {
            builder = builder.header("accept", val);
        }
        let (mut parts, _) = builder.body(()).unwrap().into_parts();
        Representation::from_request_parts(&mut parts, &())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn representation_negotiates_json_hal_and_html() {
        assert_eq!(
            representation(Some("application/json")).await,
            Representation::Json
        );
        assert_eq!(
            representation(Some("application/hal+json")).await,
            Representation::Hal
        );
        assert_eq!(
            representation(Some("text/html")).await,
            Representation::Html
        );
        assert_eq!(representation(None).await, Representation::Html);
        assert_eq!(representation(Some("*/*")).await, Representation::Html);
        assert_eq!(
            representation(Some("application/json, application/hal+json;q=0.5")).await,
            Representation::Json
        );
    }

    async fn negotiate(accept: Option<&str>) -> ResponseFormat {
        let mut builder = Request::builder().method("GET").uri("/");
        if let Some(val) = accept {
            builder = builder.header("accept", val);
        }
        let req = builder.body(()).unwrap();
        let (mut parts, _) = req.into_parts();
        ResponseFormat::from_request_parts(&mut parts, &())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn accept_hal_json() {
        assert_eq!(
            negotiate(Some("application/hal+json")).await,
            ResponseFormat::HalJson
        );
    }

    #[tokio::test]
    async fn accept_text_html() {
        assert_eq!(negotiate(Some("text/html")).await, ResponseFormat::Html);
    }

    #[tokio::test]
    async fn accept_missing() {
        assert_eq!(negotiate(None).await, ResponseFormat::Html);
    }

    #[tokio::test]
    async fn accept_wildcard() {
        assert_eq!(negotiate(Some("*/*")).await, ResponseFormat::Html);
    }

    #[tokio::test]
    async fn accept_hal_json_with_quality() {
        assert_eq!(
            negotiate(Some("application/hal+json;q=1, text/html;q=0.9")).await,
            ResponseFormat::HalJson
        );
    }

    #[tokio::test]
    async fn accept_html_preferred() {
        assert_eq!(
            negotiate(Some("text/html, application/hal+json;q=0.5")).await,
            ResponseFormat::Html
        );
    }
}
