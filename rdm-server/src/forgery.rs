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
//! - whether bound to loopback or not, a cross-site request that does not
//!   declare a JSON body. It is cross-site when `Sec-Fetch-Site` is present
//!   and neither `same-origin` nor `none`, or, without that header, when
//!   `Origin` is present and its authority is not the `Host` header
//!   (`Origin: null` included). A request carrying neither header — `curl`,
//!   a script — is not a browser's, and passes.
//!
//! A JSON body needs no such check: a cross-origin JSON request is
//! preflighted, and the server answers no preflight. No other type proves a
//! preflight, since a browser sends many without one: a form's
//! (`application/x-www-form-urlencoded`, `multipart/form-data`,
//! `text/plain`), none at all, a link's `ping` (`text/ping`) and a content
//! security policy's report (`application/csp-report`). Nor does a type the
//! server cannot tell — repeated, unparsable, or not visible ASCII, as a
//! parameter of `text/plain` may be.
//!
//! [`AppState::loopback_only`]: crate::state::AppState::loopback_only

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::content_type;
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
    if !declares_json(req.headers())
        && let Some(why) = cross_site(req.headers(), &host)
    {
        return forbidden(format!(
            "a cross-site {} is refused unless its body is JSON: {why}",
            req.method()
        ));
    }
    next.run(req).await
}

/// Whether the request has one `Content-Type` and it is JSON's, which a page
/// on another site cannot send without a preflight. One that cannot be told
/// is not.
fn declares_json(headers: &HeaderMap) -> bool {
    matches!(content_type::sent(headers), Ok(Some(given)) if content_type::is_json(given))
}

/// Why the request is cross-site, or `None` when it is not (or says
/// nothing either way). A header that does not read as text says something,
/// and it is not this server's name.
fn cross_site(headers: &HeaderMap, host: &str) -> Option<String> {
    let text = |name: &str| {
        let value = headers.get(name)?;
        Some(String::from_utf8_lossy(value.as_bytes()))
    };
    if let Some(site) = text("sec-fetch-site") {
        return (!matches!(&*site, "same-origin" | "none"))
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
    use axum::http::HeaderValue;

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

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_bytes(value.as_bytes()).unwrap());
        }
        map
    }

    #[test]
    fn only_one_readable_json_content_type_declares_json() {
        let declares = |given: &[&str]| {
            let pairs: Vec<_> = given.iter().map(|given| ("content-type", *given)).collect();
            declares_json(&headers(&pairs))
        };
        for value in [
            "application/json",
            "Application/JSON; charset=utf-8",
            "application/merge-patch+json",
        ] {
            assert!(declares(&[value]), "{value}");
        }
        for value in [
            "application/x-www-form-urlencoded",
            "multipart/form-data; boundary=x",
            "text/plain;charset=utf-8",
            "Application/X-WWW-Form-Urlencoded",
            "text/ping",
            "application/csp-report",
            "application/octet-stream",
            "",
            "json",
            "application/json;a=\u{e9}",
            "text/plain;a=b, application/json",
        ] {
            assert!(!declares(&[value]), "{value}");
        }
        assert!(!declares(&[]), "no body type at all");
        assert!(!declares(&["application/json", "text/plain"]));
        assert!(!declares(&["application/json", "application/json"]));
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
            // Unreadable is not the same as absent.
            vec![("sec-fetch-site", "\u{e9}")],
            vec![("origin", "http://127.0.0.1:3000\u{e9}")],
        ] {
            assert!(cross_site(&headers(&pairs), host).is_some(), "{pairs:?}");
        }
    }
}
