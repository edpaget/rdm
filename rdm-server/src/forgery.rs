//! The request-forgery check: one router layer in front of every route.
//!
//! It refuses (403, as problem details):
//!
//! - while the server is bound to loopback ([`AppState::loopback_only`]), a
//!   request of any method that names a host, in a `Host` header or its URI's
//!   authority, that is neither a loopback one nor one of
//!   [`AppState::allowed_hosts`], or that names none. The port does not
//!   matter. This defeats DNS rebinding: a page on `evil.example` whose name
//!   was re-pointed at `127.0.0.1` still sends `Host: evil.example`, and
//!   the browser would let its script read the answer.
//! - whether bound to loopback or not, a cross-site request with an unsafe
//!   method (anything but `GET`, `HEAD` and `OPTIONS`) that does not declare
//!   a JSON body. It is cross-site when `Sec-Fetch-Site` is present
//!   and neither `same-origin` nor `none`, or, without that header, when
//!   `Origin` is present and its authority is not the `Host` header
//!   (`Origin: null` included). A request carrying neither header — `curl`,
//!   a script — is not a browser's, and passes. An allowed host is no
//!   trusted origin: a page on one cannot post a form to another.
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
//! [`AppState::allowed_hosts`]: crate::state::AppState::allowed_hosts

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};
use std::str::FromStr;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::content_type;
use crate::error::problem_detail_into_response;
use crate::problem::ProblemDetail;
use crate::state::AppState;

/// A hostname a server bound to loopback answers for besides its loopback
/// ones ([`AppState::allowed_hosts`]), whatever its case or port.
///
/// Made by parsing a plain hostname: no scheme, port, path, wildcard or IPv6
/// address. It is kept in lowercase and without a trailing dot, as
/// [`Display`](fmt::Display) gives it.
///
/// ```
/// use rdm_server::forgery::AllowedHost;
///
/// let host: AllowedHost = "Rdm.Example.ts.net".parse()?;
/// assert_eq!(host.to_string(), "rdm.example.ts.net");
/// assert!("rdm.example:8443".parse::<AllowedHost>().is_err());
/// # Ok::<(), rdm_server::forgery::InvalidAllowedHost>(())
/// ```
///
/// [`AppState::allowed_hosts`]: crate::state::AppState::allowed_hosts
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedHost(String);

/// The refusal of a value that is no plain hostname, which it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidAllowedHost(String);

impl fmt::Display for InvalidAllowedHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a plain hostname such as `rdm.example`: give it without a scheme, \
             port, path or wildcard, and a non-ASCII name in its `xn--` form",
            self.0
        )
    }
}

impl std::error::Error for InvalidAllowedHost {}

impl fmt::Display for AllowedHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for AllowedHost {
    type Err = InvalidAllowedHost;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let name = normalise(value);
        let plain = name.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        });
        if plain {
            Ok(AllowedHost(name))
        } else {
            Err(InvalidAllowedHost(value.to_string()))
        }
    }
}

/// The layer: refuses a forged request as the [module](self) says, and
/// passes every other one on.
pub(crate) async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if state.loopback_only
        && let Some(why) = refused_host(&req, &state.allowed_hosts)
    {
        return forbidden(why);
    }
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

/// Why a server bound to loopback refuses `req` for a host it names, or
/// `None` when it names at least one and each is accepted. Its hosts are
/// every `Host` header and its URI's authority, when it has one.
fn refused_host(req: &Request, allowed: &[AllowedHost]) -> Option<String> {
    let headers = req.headers().get_all(header::HOST).iter();
    let mut hosts = headers
        .map(|value| value.to_str().unwrap_or_default())
        .chain(req.uri().authority().map(|a| a.as_str()))
        .peekable();
    let refused = if hosts.peek().is_none() {
        ""
    } else {
        hosts.find(|host| !accepts(host, allowed))?
    };
    Some(if refused.is_empty() {
        "this server is bound to loopback and answers only a request that names its host; this \
         one has a Host header that is missing, empty or unreadable"
            .to_string()
    } else {
        format!(
            "this server is bound to loopback and does not answer for the host `{}`; if rdm is \
             served under that name, restart `rdm serve` with `--allowed-host` and the name",
            host_name(refused).as_deref().unwrap_or(refused)
        )
    })
}

/// Whether `host`, a `Host` header's value or an authority, names a loopback
/// host or one of `allowed`, on any port. An address is loopback in all of
/// `127.0.0.0/8`, as for `rdm serve --bind`: no DNS answer re-points one.
fn accepts(host: &str, allowed: &[AllowedHost]) -> bool {
    host_name(host).is_some_and(|name| {
        name == "localhost"
            || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
            || allowed.iter().any(|allowed| allowed.0 == name)
    })
}

/// The [normalised](normalise) name in `host`, `<name>[:<port>]` with an IPv6
/// address in brackets. `None` when it is anything else, user info included:
/// the host of the authority `localhost:x@evil.example` is `evil.example`.
fn host_name(host: &str) -> Option<String> {
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        let (name, port) = rest.split_once(']')?;
        name.parse::<Ipv6Addr>().ok()?;
        match port {
            "" => (name, port),
            _ => (name, port.strip_prefix(':')?),
        }
    } else {
        host.split_once(':').unwrap_or((host, ""))
    };
    let plain = !name.is_empty() && !name.contains('@') && port.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| normalise(name))
}

/// A hostname in the one form names are compared in: ASCII lowercase,
/// without the trailing dot of a fully qualified name.
fn normalise(name: &str) -> String {
    name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase()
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
    use crate::router::build_router;
    use axum::body::Body;
    use axum::http::HeaderValue;
    use tower::ServiceExt;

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
            "localhost:",
            "localhost.",
            "localhost.:3000",
            "127.0.0.2",
        ] {
            assert!(accepts(host, &[]), "{host}");
        }
        for host in [
            "",
            "evil.example",
            "evil.example:3000",
            "localhost.evil.example",
            "127.0.0.1.evil.example",
            "0.0.0.0",
            "[::2]",
            "[::2]:3000",
            "[::1]x",
            "[::1",
            "[localhost]",
            "localhost:x",
            "localhost:80:80",
            ":3000",
            // User info: the host is what follows the `@`.
            "localhost@evil.example",
            "localhost:x@evil.example",
            "localhost:80@evil.example",
            "127.0.0.1:x@evil.example",
            "[::1]:x@evil.example",
        ] {
            assert!(!accepts(host, &[]), "{host}");
        }
    }

    #[test]
    fn an_allowed_host_is_a_plain_hostname() {
        for (value, name) in [
            ("Rdm.Example.ts.net.", "rdm.example.ts.net"),
            ("devbox", "devbox"),
            ("192.168.1.10", "192.168.1.10"),
            ("my_box", "my_box"),
            ("xn--bcher-kva.example", "xn--bcher-kva.example"),
        ] {
            let host: AllowedHost = value.parse().unwrap();
            assert_eq!(host.to_string(), name);
        }
        for value in [
            "",
            ".",
            "a..b",
            "a..",
            " a",
            "rdm.example:8443",
            "http://rdm.example",
            "rdm.example/x",
            "*",
            "*.ts.net",
            "[::1]",
            "fd7a::1",
            "ed@rdm.example",
            "b\u{fc}cher.example",
        ] {
            let refused = value.parse::<AllowedHost>().unwrap_err().to_string();
            assert!(refused.contains(&format!("`{value}`")), "{refused}");
        }
    }

    #[test]
    fn an_allowed_host_matches_whatever_its_case_trailing_dot_or_port() {
        let allowed = [allow("Rdm.Example")];
        for host in [
            "rdm.example",
            "RDM.example:8443",
            "rdm.example.",
            "rdm.example.:443",
            "localhost:3000",
        ] {
            assert!(accepts(host, &allowed), "{host}");
        }
        for host in [
            "evil.example",
            "sub.rdm.example",
            "example",
            "rdm.example.evil.example",
            "rdm.example:x@evil.example",
            "[rdm.example]",
        ] {
            assert!(!accepts(host, &allowed), "{host}");
        }
    }

    fn allow(host: &str) -> AllowedHost {
        host.parse().unwrap()
    }

    /// A loopback server's answer to `method uri` with one `Host` header per
    /// value of `hosts`, while `rdm.example` is allowed: its status, media
    /// type and body.
    async fn ask(method: Method, uri: &str, hosts: &[&[u8]]) -> (StatusCode, String, Vec<u8>) {
        let state = AppState {
            allowed_hosts: vec![allow("rdm.example")],
            ..Default::default()
        };
        let mut request = Request::builder().method(method).uri(uri);
        for host in hosts {
            request = request.header("host", HeaderValue::from_bytes(host).unwrap());
        }
        let request = request.body(Body::empty()).unwrap();
        let response = build_router(state).oneshot(request).await.unwrap();
        let status = response.status();
        let media_type = response.headers().get("content-type");
        let media_type = media_type.map_or("", |value| value.to_str().unwrap());
        let media_type = media_type.to_string();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX);
        (status, media_type, body.await.unwrap().to_vec())
    }

    /// The `detail` of a loopback server's refusal of a `GET` with `host`.
    async fn refusal(host: &[u8]) -> String {
        let (status, media_type, body) = ask(Method::GET, "/healthz", &[host]).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(media_type, "application/problem+json");
        let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
        problem["detail"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn every_host_a_request_names_must_be_accepted() {
        let refused: &[(&str, &[&[u8]])] = &[
            ("/healthz", &[]),
            ("/healthz", &[b""]),
            ("/healthz", &[b"evil.example"]),
            ("/healthz", &[b"localhost", b"evil.example"]),
            ("/healthz", &[b"evil.example", b"localhost"]),
            ("/healthz", &[b"localhost", b""]),
            ("/healthz", &[b"localhost\xe9"]),
            ("/healthz", &[b"localhost", b"\xe9"]),
            ("/healthz", &[b"localhost:x@evil.example"]),
            ("/healthz", &[b"127.0.0.1:x@evil.example"]),
            ("/healthz", &[b"[::1]:x@evil.example"]),
            ("http://evil.example/healthz", &[]),
            ("http://evil.example/healthz", &[b"localhost"]),
            ("http://localhost/healthz", &[b"evil.example"]),
            ("http://ed@localhost/healthz", &[b"localhost"]),
            ("http://localhost:x@evil.example/healthz", &[b"localhost"]),
        ];
        let accepted: &[(&str, &[&[u8]])] = &[
            ("/healthz", &[b"localhost"]),
            ("/healthz", &[b"rdm.example"]),
            ("/healthz", &[b"localhost", b"rdm.example:8443"]),
            ("http://localhost:3000/healthz", &[]),
            ("http://rdm.example/healthz", &[]),
            ("http://rdm.example/healthz", &[b"localhost"]),
            ("http://localhost/healthz", &[b"127.0.0.1:3000"]),
        ];
        for method in [Method::GET, Method::HEAD, Method::OPTIONS, Method::PATCH] {
            for (uri, hosts) in refused {
                let (status, ..) = ask(method.clone(), uri, hosts).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri} {hosts:?}");
            }
            for (uri, hosts) in accepted {
                let (status, ..) = ask(method.clone(), uri, hosts).await;
                let answered = match method {
                    Method::GET | Method::HEAD => StatusCode::OK,
                    _ => StatusCode::METHOD_NOT_ALLOWED,
                };
                assert_eq!(status, answered, "{method} {uri} {hosts:?}");
            }
        }
    }

    #[tokio::test]
    async fn the_refusal_names_the_host_and_the_flag() {
        let detail = refusal(b"evil.example:3000").await;
        assert!(detail.contains("`evil.example`"), "{detail}");
        assert!(!detail.contains("3000"), "{detail}");
        assert!(detail.contains("--allowed-host"), "{detail}");
    }

    #[tokio::test]
    async fn a_refused_host_is_only_ever_json_text() {
        let host = r#"<script>"x"</script>"#;
        let detail = refusal(host.as_bytes()).await;
        assert!(detail.contains(host), "{detail}");

        let detail = refusal(b"evil\xe9.example").await;
        assert!(!detail.contains("evil"), "{detail}");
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
