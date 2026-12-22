//! How a page answers: an HTML page, a resource as HAL or plain JSON, a
//! redirect, or a refusal of the request itself.

use askama::Template;
use rdm_host::{ExtensionError, RouteResponse};
use rdm_html::hal::HalResource;
use serde::Serialize;
use serde_json::{Value, json};

use crate::KIT;
use crate::request::Request;

/// A page's answer, or why it stopped.
pub(crate) type Answer = Result<RouteResponse, Stop>;

/// Why a page stopped before its end.
#[derive(Debug)]
pub(crate) enum Stop {
    /// It answers the request with this: what it was sent cannot be read.
    Answer(Box<RouteResponse>),
    /// An operation failed, or the page refuses: the server renders the
    /// error by its class.
    Failed(ExtensionError),
}

impl From<ExtensionError> for Stop {
    fn from(err: ExtensionError) -> Stop {
        Stop::Failed(err)
    }
}

impl From<RouteResponse> for Stop {
    fn from(response: RouteResponse) -> Stop {
        Stop::Answer(Box::new(response))
    }
}

/// `200 OK` with `page`, rendered.
pub(crate) fn page(page: &impl Template) -> Answer {
    let html = page
        .render()
        .map_err(|err| KIT.internal("render", err.to_string()))?;
    Ok(RouteResponse::new(200).body("text/html; charset=utf-8", html))
}

/// `200 OK` with `resource`: as `application/json`, the resource without
/// its links, when `request` asks for that, else as HAL.
pub(crate) fn data<T: Serialize>(request: &Request, resource: HalResource<T>) -> Answer {
    let mut body = KIT.output(resource)?;
    let media_type = if request.wants_json() {
        strip_links(&mut body);
        "application/json"
    } else {
        "application/hal+json"
    };
    Ok(RouteResponse::new(200).body(media_type, body.to_string()))
}

/// [`data`] as `201 Created`, with the new resource's `location`.
pub(crate) fn created<T: Serialize>(
    request: &Request,
    resource: HalResource<T>,
    location: &str,
) -> Answer {
    let mut answer = data(request, resource)?.header("location", header_value(location));
    answer.status = 201;
    Ok(answer)
}

/// `303 See Other` to `location`.
pub(crate) fn redirect(location: &str) -> RouteResponse {
    RouteResponse::redirect(header_value(location))
}

/// `value` as JSON, with `status`.
pub(crate) fn json(status: u16, value: &Value) -> RouteResponse {
    RouteResponse::new(status).body("application/json", value.to_string())
}

/// The problem details of a request that cannot be read.
pub(crate) fn problem(status: u16, title: &str, detail: impl Into<String>) -> RouteResponse {
    let problem = json!({
        "type": "about:blank",
        "title": title,
        "status": status,
        "detail": detail.into(),
    });
    RouteResponse::new(status).body("application/problem+json", problem.to_string())
}

/// Removes the `_links` of `resource` and of every resource it embeds.
fn strip_links(resource: &mut Value) {
    let Some(fields) = resource.as_object_mut() else {
        return;
    };
    fields.remove("_links");
    let embedded = fields.get_mut("_embedded").and_then(Value::as_object_mut);
    for value in embedded.into_iter().flat_map(|e| e.values_mut()) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(strip_links),
            other => strip_links(other),
        }
    }
}

/// `location` as a header may carry it: every byte that is not visible
/// ASCII percent-encoded.
fn header_value(location: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(location.len());
    for byte in location.bytes() {
        if byte.is_ascii_graphic() {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_location_is_visible_ascii() {
        assert_eq!(header_value("/projects/p?a=%20#x"), "/projects/p?a=%20#x");
        assert_eq!(header_value("/projects/é b"), "/projects/%C3%A9%20b");
    }

    #[test]
    fn links_are_stripped_from_a_resource_and_those_it_embeds_only() {
        let mut resource = json!({
            "title": "T",
            "data": { "_links": "kept" },
            "_links": { "self": { "href": "/" } },
            "_embedded": {
                "tasks": [{ "slug": "a", "_links": {}, "_embedded": { "x": { "_links": {} } } }],
            },
        });
        strip_links(&mut resource);
        assert_eq!(
            resource,
            json!({
                "title": "T",
                "data": { "_links": "kept" },
                "_embedded": { "tasks": [{ "slug": "a", "_embedded": { "x": {} } }] },
            })
        );
    }
}
