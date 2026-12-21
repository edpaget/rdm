use std::str::FromStr;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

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
        let accept_header = parts
            .headers
            .get(axum::http::header::ACCEPT)
            .and_then(|v| v.to_str().ok());

        let Some(accept_str) = accept_header else {
            return Ok(ResponseFormat::Html);
        };

        let Ok(accept) = headers_accept::Accept::from_str(accept_str) else {
            return Ok(ResponseFormat::Html);
        };

        let hal_json: mediatype::MediaType =
            mediatype::MediaType::parse("application/hal+json").expect("valid media type");
        let text_html: mediatype::MediaType =
            mediatype::MediaType::parse("text/html").expect("valid media type");
        // text/html listed first so it wins on wildcard ties (browser-friendly default)
        let available = [text_html, hal_json.clone()];

        match accept.negotiate(&available) {
            Some(matched) if *matched == hal_json => Ok(ResponseFormat::HalJson),
            _ => Ok(ResponseFormat::Html),
        }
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
        let Some(accept) = parts
            .headers
            .get(axum::http::header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| headers_accept::Accept::from_str(v).ok())
        else {
            return Ok(Representation::Html);
        };
        let parse = |t: &'static str| mediatype::MediaType::parse(t).expect("valid media type");
        let html = parse("text/html");
        let hal = parse("application/hal+json");
        let json = parse("application/json");
        let available = [html, hal.clone(), json.clone()];
        Ok(match accept.negotiate(&available) {
            Some(matched) if *matched == hal => Representation::Hal,
            Some(matched) if *matched == json => Representation::Json,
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
