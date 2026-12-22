//! What a page reads of its request: the path's parameters, the query, a
//! JSON or form body, the visitor's cookie and the representation asked
//! for.

use rdm_host::{Pages, RouteRequest};
use serde::de::DeserializeOwned;

use crate::respond::{Stop, problem};

/// Name of the cookie remembering the visitor's review-author identity.
pub(crate) const AUTHOR_COOKIE: &str = "rdm_author";

/// How a page answers: as HTML, or as data
/// ([`respond::data`](crate::respond::data)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// `text/html`.
    Html,
    /// `application/hal+json`, or the same without its links as
    /// `application/json`.
    Data,
}

/// One request to a page.
pub(crate) struct Request(RouteRequest);

impl Request {
    /// The page's reading of `request`.
    pub(crate) fn new(request: RouteRequest) -> Request {
        Request(request)
    }

    /// The canonical pages to link documents to.
    pub(crate) fn pages(&self) -> &Pages {
        &self.0.pages
    }

    /// The path's parameter `name`, or empty when the route has none.
    pub(crate) fn param(&self, name: &str) -> String {
        self.0.params.get(name).cloned().unwrap_or_default()
    }

    /// Whether the answer is a page or data.
    pub(crate) fn format(&self) -> Format {
        match self.0.media_type.as_str() {
            "text/html" => Format::Html,
            _ => Format::Data,
        }
    }

    /// Whether `application/json` was asked for: a resource without its
    /// links, or a form's answer to a script.
    pub(crate) fn wants_json(&self) -> bool {
        self.0.media_type == "application/json"
    }

    /// The query, as `T`.
    ///
    /// # Errors
    ///
    /// The 400 answer, when it is no `T`.
    pub(crate) fn query<T: DeserializeOwned>(&self) -> Result<T, Stop> {
        pairs(&self.0.query).map_err(|why| {
            let detail = format!("Failed to deserialize query string: {why}");
            problem(400, "Bad Request", detail).into()
        })
    }

    /// The body, a JSON document, as `T`.
    ///
    /// # Errors
    ///
    /// The 422 answer, when it is not typed as JSON, is no JSON or is no
    /// `T`.
    pub(crate) fn json<T: DeserializeOwned>(&self) -> Result<T, Stop> {
        let refused = |detail: String| Stop::from(problem(422, "Unprocessable Content", detail));
        let essence = self.body_type();
        if !(essence == "application/json"
            || (essence.starts_with("application/") && essence.ends_with("+json")))
        {
            return Err(refused(
                "Expected request with `Content-Type: application/json`".to_string(),
            ));
        }
        serde_json::from_slice(&self.body()).map_err(|err| {
            let what = if err.is_data() {
                "Failed to deserialize the JSON body into the target type"
            } else {
                "Failed to parse the request body as JSON"
            };
            refused(format!("{what}: {err}"))
        })
    }

    /// The body, an HTML form's, as `T`.
    ///
    /// # Errors
    ///
    /// The 415 answer, when it is not typed as a form, and the 422 one, when
    /// it is no `T`.
    pub(crate) fn form<T: DeserializeOwned>(&self) -> Result<T, Stop> {
        const FORM: &str = "application/x-www-form-urlencoded";
        if self.body_type() != FORM {
            let detail = format!("Form requests must have `Content-Type: {FORM}`");
            return Err(problem(415, "Unsupported Media Type", detail).into());
        }
        serde_urlencoded::from_bytes(&self.body()).map_err(|err| {
            let detail = format!("Failed to deserialize form body: {err}");
            problem(422, "Unprocessable Content", detail).into()
        })
    }

    /// The visitor's author identity, from the [`AUTHOR_COOKIE`]: trimmed,
    /// and none when that leaves nothing, so it is never an empty author.
    pub(crate) fn author(&self) -> Option<String> {
        let author = self.0.cookies.get(AUTHOR_COOKIE)?.trim();
        (!author.is_empty()).then(|| author.to_string())
    }

    /// The media type of the body, without its parameters, in lower case;
    /// empty when none was sent.
    fn body_type(&self) -> String {
        let sent = self.0.body.as_ref().and_then(|b| b.media_type.as_deref());
        let essence = sent.and_then(|sent| sent.split(';').next());
        essence.unwrap_or_default().trim().to_ascii_lowercase()
    }

    /// The body's bytes; none without a body.
    fn body(&self) -> Vec<u8> {
        let body = self.0.body.as_ref();
        body.and_then(|body| body.bytes().ok()).unwrap_or_default()
    }
}

/// `pairs`, decoded names and values, as `T`.
fn pairs<T: DeserializeOwned>(pairs: &[(String, String)]) -> Result<T, String> {
    let text = serde_urlencoded::to_string(pairs).map_err(|err| err.to_string())?;
    serde_urlencoded::from_str(&text).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::{HttpBody, RouteResponse};
    use serde::Deserialize;
    use serde_json::{Value, json};

    /// A request with query `query`, `author`'s cookie and a body `(type,
    /// text)`.
    fn request(query: &str, author: Option<&str>, body: Option<(&str, &str)>) -> Request {
        Request::new(RouteRequest {
            method: "GET".to_string(),
            path: "/t".to_string(),
            mount: String::new(),
            params: [("project".to_string(), "demo".to_string())].into(),
            query: serde_urlencoded::from_str(query).unwrap(),
            media_type: "text/html".to_string(),
            cookies: author
                .map(|author| (AUTHOR_COOKIE.to_string(), author.to_string()))
                .into_iter()
                .collect(),
            body: body.map(|(media_type, text)| {
                HttpBody::from_bytes(Some(media_type).filter(|t| !t.is_empty()), text.as_bytes())
            }),
            pages: Pages::fallback("/docs/{kind}/{id}"),
        })
    }

    #[derive(Debug, PartialEq, Deserialize)]
    struct Fields {
        name: String,
        limit: Option<u32>,
    }

    /// The status and the problem details a request was refused with.
    fn refused(stop: Stop) -> (u16, String) {
        let Stop::Answer(response) = stop else {
            panic!("the request itself is refused: {stop:?}");
        };
        let RouteResponse { status, body, .. } = *response;
        let body = body.unwrap();
        assert_eq!(body.media_type.as_deref(), Some("application/problem+json"));
        let problem: Value = serde_json::from_str(&body.text.unwrap()).unwrap();
        assert_eq!(problem["status"], status);
        assert_eq!(problem["type"], "about:blank");
        (status, problem["detail"].as_str().unwrap().to_string())
    }

    #[test]
    fn a_query_is_read_as_its_fields_or_refused_as_400() {
        let read: Fields = request("name=a%20%26b&limit=3&other=x", None, None)
            .query()
            .unwrap();
        assert_eq!(
            read,
            Fields {
                name: "a &b".to_string(),
                limit: Some(3),
            }
        );
        for query in ["limit=3", "name=a&limit=many", "name=a&name=b"] {
            let refusal = request(query, None, None).query::<Fields>().unwrap_err();
            assert_eq!(refused(refusal).0, 400, "{query}");
        }
    }

    #[test]
    fn a_json_body_is_read_as_its_fields_or_refused_as_422() {
        for media_type in [
            "application/json",
            "Application/JSON; charset=utf-8",
            "application/hal+json",
        ] {
            let body = json!({ "name": "a" }).to_string();
            let read: Fields = request("", None, Some((media_type, &body))).json().unwrap();
            assert_eq!(read.name, "a", "{media_type}");
        }
        for (body, says) in [
            (Some(("application/json", "{")), "Failed to parse"),
            (Some(("application/json", "")), "Failed to parse"),
            (Some(("application/json", "{}")), "missing field `name`"),
            (Some(("text/plain", "{\"name\":\"a\"}")), "Content-Type"),
            (Some(("", "{\"name\":\"a\"}")), "Content-Type"),
            (None, "Content-Type"),
        ] {
            let refusal = request("", None, body).json::<Fields>().unwrap_err();
            let (status, detail) = refused(refusal);
            assert_eq!(status, 422, "{body:?}");
            assert!(detail.contains(says), "{body:?}: {detail}");
        }
    }

    #[test]
    fn a_form_is_read_as_its_fields_or_refused_as_415_or_422() {
        const FORM: &str = "application/x-www-form-urlencoded";
        let read: Fields = request("", None, Some((FORM, "name=a+b"))).form().unwrap();
        assert_eq!(read.name, "a b");
        for (body, status) in [
            (Some((FORM, "limit=1")), 422),
            (Some(("application/json", "{}")), 415),
            (None, 415),
        ] {
            let refusal = request("", None, body).form::<Fields>().unwrap_err();
            assert_eq!(refused(refusal).0, status, "{body:?}");
        }
    }

    #[test]
    fn read_author_cookie_blank_value_is_absent() {
        for blank in [None, Some(""), Some("  ")] {
            assert_eq!(request("", blank, None).author(), None, "{blank:?}");
        }
        let author = request("", Some(" Ed Paget "), None).author();
        assert_eq!(author.as_deref(), Some("Ed Paget"));
    }
}
