//! The request-forgery check: one router layer in front of every route
//! that can change the plan repo.
//!
//! It acts only on an unsafe method (anything but `GET`, `HEAD` and
//! `OPTIONS`), and refuses (403, as problem details):
//!
//! - while the server is bound to loopback ([`AppState::loopback_only`]),
//!   a request whose `Host` header — else its URI's authority — does not
//!   name a loopback host, on any port. This defeats DNS rebinding: a page
//!   on `evil.example` whose name was re-pointed at `127.0.0.1` still sends
//!   `Host: evil.example`.
//! - whether bound to loopback or not, a cross-site request whose body is
//!   one a page on another site can send without a CORS preflight: a
//!   `Content-Type` of `application/x-www-form-urlencoded`,
//!   `multipart/form-data` or `text/plain`, or none. It is cross-site when
//!   `Sec-Fetch-Site` is present and neither `same-origin` nor `none`, or,
//!   without that header, when `Origin` is present and its authority is
//!   not the `Host` header (`Origin: null` included). A request carrying
//!   neither header — `curl`, a script — is not a browser's, and passes.
//!
//! A JSON body needs no such check: a cross-origin JSON request is
//! preflighted, and the server answers no preflight.
//!
//! [`AppState::loopback_only`]: crate::state::AppState::loopback_only

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::problem_detail_into_response;
use crate::problem::ProblemDetail;

/// The layer: refuses a forged request as the [module](self) says, and
/// passes every other one on. Its state is whether the server is bound to
/// loopback.
pub(crate) async fn guard(State(loopback_only): State<bool>, req: Request, next: Next) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(req).await;
    }
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .or_else(|| req.uri().authority().map(|a| a.as_str().to_string()))
        .unwrap_or_default();
    if loopback_only && !is_loopback_host(&host) {
        return forbidden(format!(
            "this server is bound to loopback and accepts a {} only for a loopback Host \
             header, not `{host}`",
            req.method()
        ));
    }
    if form_encodable(req.headers())
        && let Some(why) = cross_site(req.headers(), &host)
    {
        return forbidden(format!(
            "a cross-site {} with a form-encodable body is refused: {why}",
            req.method()
        ));
    }
    next.run(req).await
}

/// Whether the request's body is one a cross-site page can send without a
/// preflight: form-encoded, multipart, plain text, or none at all.
fn form_encodable(headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::CONTENT_TYPE) else {
        return true;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let essence = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        essence.as_str(),
        "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
    )
}

/// Why the request is cross-site, or `None` when it is not (or says
/// nothing either way).
fn cross_site(headers: &HeaderMap, host: &str) -> Option<String> {
    let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    if let Some(site) = text("sec-fetch-site") {
        return (!matches!(site, "same-origin" | "none"))
            .then(|| format!("its Sec-Fetch-Site is `{site}`"));
    }
    let origin = text(header::ORIGIN.as_str())?;
    let authority = origin
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default());
    match authority {
        Some(authority) if !authority.is_empty() && authority.eq_ignore_ascii_case(host) => None,
        _ => Some(format!(
            "its Origin `{origin}` is not this server's `{host}`"
        )),
    }
}

/// Whether `host`, a `Host` header's value, names a loopback host, on any
/// port: `localhost`, `127.0.0.1` or `[::1]`.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((name, port)) if port.is_empty() || port.starts_with(':') => name,
            _ => return false,
        }
    } else {
        host.split_once(':').map_or(host, |(name, _)| name)
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// A 403 problem details carrying `detail`.
fn forbidden(detail: String) -> Response {
    problem_detail_into_response(ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Forbidden".to_string(),
        status: StatusCode::FORBIDDEN.as_u16(),
        detail: Some(detail),
        instance: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_hosts_are_recognised_on_any_port() {
        for host in [
            "localhost",
            "localhost:3000",
            "LOCALHOST:1",
            "127.0.0.1",
            "127.0.0.1:8080",
            "[::1]",
            "[::1]:3000",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
        for host in [
            "",
            "evil.example",
            "evil.example:3000",
            "localhost.evil.example",
            "127.0.0.2",
            "[::2]:3000",
            "[::1]x",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn only_bodies_a_cross_site_page_can_send_unpreflighted_are_form_encodable() {
        for value in [
            "application/x-www-form-urlencoded",
            "multipart/form-data; boundary=x",
            "text/plain;charset=utf-8",
            "Application/X-WWW-Form-Urlencoded",
        ] {
            assert!(
                form_encodable(&headers(&[("content-type", value)])),
                "{value}"
            );
        }
        assert!(form_encodable(&headers(&[])), "no body type at all");
        for value in ["application/json", "application/merge-patch+json"] {
            assert!(
                !form_encodable(&headers(&[("content-type", value)])),
                "{value}"
            );
        }
    }

    #[test]
    fn a_request_is_cross_site_by_its_fetch_metadata_else_its_origin() {
        let host = "127.0.0.1:3000";
        for pairs in [
            vec![],
            vec![("sec-fetch-site", "same-origin")],
            vec![("sec-fetch-site", "none")],
            vec![("origin", "http://127.0.0.1:3000")],
            // Fetch metadata wins over a mismatched origin.
            vec![
                ("sec-fetch-site", "same-origin"),
                ("origin", "http://evil.example"),
            ],
        ] {
            assert_eq!(cross_site(&headers(&pairs), host), None, "{pairs:?}");
        }
        for pairs in [
            vec![("sec-fetch-site", "cross-site")],
            vec![("sec-fetch-site", "same-site")],
            vec![("origin", "http://evil.example")],
            vec![("origin", "http://127.0.0.1:4000")],
            vec![("origin", "null")],
        ] {
            assert!(cross_site(&headers(&pairs), host).is_some(), "{pairs:?}");
        }
    }
}
