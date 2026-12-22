use std::str::FromStr;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};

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
        .get(header::ACCEPT)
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

/// The `Content-Type` the request was sent with, as sent; none when it has
/// none.
///
/// # Errors
///
/// Why it cannot be told: the header is there more than once, or holds
/// something other than visible ASCII. A caller refuses such a request
/// rather than take it for one without a type.
pub(crate) fn sent(headers: &HeaderMap) -> Result<Option<&str>, &'static str> {
    let mut given = headers.get_all(header::CONTENT_TYPE).iter();
    let Some(value) = given.next() else {
        return Ok(None);
    };
    if given.next().is_some() {
        return Err("the request has more than one `Content-Type` header");
    }
    value
        .to_str()
        .map(Some)
        .map_err(|_| "the request's `Content-Type` holds a byte that is not visible ASCII")
}

/// Whether `content_type`, parameters allowed, is JSON's:
/// `application/json`, or a type with the suffix `+json`.
pub(crate) fn is_json(content_type: &str) -> bool {
    let essence = content_type.split(';').next().unwrap_or_default().trim();
    mediatype::MediaType::parse(essence).is_ok_and(|given| {
        (given.ty == "application" && given.subty == "json" && given.suffix.is_none())
            || given.suffix.is_some_and(|suffix| suffix == "json")
    })
}

/// The format of an error response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseFormat {
    /// `application/hal+json`
    HalJson,
    /// `text/html`
    Html,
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

    #[test]
    fn json_is_told_by_its_essence() {
        for given in [
            "application/json",
            " Application/JSON ; charset=utf-8",
            "application/json;",
            "application/merge-patch+json",
            "application/vnd.acme.v1+json;a=b",
        ] {
            assert!(is_json(given), "{given}");
        }
        for given in [
            "",
            "json",
            "+json",
            "text/plain;a=b, application/json",
            "text/plain, application/hal+json",
            "text/plain;a=+json",
            "application/jsonp",
            "application/json+xml",
        ] {
            assert!(!is_json(given), "{given}");
        }
    }

    /// The one of HTML and HAL the `Accept` header `accept` asks for.
    fn negotiated(accept: Option<&str>) -> &'static str {
        let mut headers = HeaderMap::new();
        if let Some(accept) = accept {
            headers.insert("accept", accept.parse().unwrap());
        }
        negotiate(&headers, &["text/html", "application/hal+json"])
    }

    #[test]
    fn accept_hal_json() {
        assert_eq!(
            negotiated(Some("application/hal+json")),
            "application/hal+json"
        );
    }

    #[test]
    fn accept_text_html() {
        assert_eq!(negotiated(Some("text/html")), "text/html");
    }

    #[test]
    fn accept_missing() {
        assert_eq!(negotiated(None), "text/html");
    }

    #[test]
    fn accept_wildcard() {
        assert_eq!(negotiated(Some("*/*")), "text/html");
    }

    #[test]
    fn accept_hal_json_with_quality() {
        assert_eq!(
            negotiated(Some("application/hal+json;q=1, text/html;q=0.9")),
            "application/hal+json"
        );
    }

    #[test]
    fn accept_html_preferred() {
        assert_eq!(
            negotiated(Some("text/html, application/hal+json;q=0.5")),
            "text/html"
        );
    }
}
