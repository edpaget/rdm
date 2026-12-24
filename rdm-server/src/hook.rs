//! The authorization hook: a service of the operator's on this machine that
//! says what each request may do ([`AccessPolicy::Hook`]).
//!
//! The server asks it once per request, before it runs anything
//! ([`crate::access`]). A question is a `POST` to the hook's URL that carries
//! the request's headers the operator named, unchanged, and the body
//! `{"level": "write", "operation": "web.task-update"}`. The answer is `200`
//! and `{"allow": true, "user": "ed@example.com"}`, where `user` may be left
//! out or `null`; or `{"allow": false}`; or status `401` or `403`. Everything
//! else, no answer in time included, is a refusal
//! ([`Denied::HookFailed`]). Nothing is cached.
//!
//! The forwarded headers hold credentials, and so may the URL's path and
//! query. So no refusal, no log line and no [`Debug`](fmt::Debug) output holds
//! any of them, or anything the hook or a library said of them: a failure is
//! one of a few ([`HookFailure`]), each with a text of its own.
//!
//! [`AccessPolicy::Hook`]: crate::access::AccessPolicy::Hook

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;
use std::time::Duration;

use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use rdm_host::adapter::AccessLevel;
use reqwest::{Client, Url, redirect};
use serde::{Deserialize, Serialize};

use crate::access::{Denied, is_reserved, json_object, user_name};

/// The longest answer read, in bytes.
const MAX_ANSWER: usize = 4 * 1024;

/// The hook a server asks, which headers of a request it is sent, and how long
/// it may take.
///
/// Two are equal when these are. Its [`Debug`](fmt::Debug) output leaves out
/// the path and query of the URL.
#[derive(Clone)]
pub struct AuthorizationHook {
    url: Url,
    headers: Vec<ForwardedHeader>,
    timeout: Duration,
    client: Client,
}

impl PartialEq for AuthorizationHook {
    fn eq(&self, other: &Self) -> bool {
        (&self.url, &self.headers, self.timeout) == (&other.url, &other.headers, other.timeout)
    }
}

impl Eq for AuthorizationHook {}

impl fmt::Debug for AuthorizationHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizationHook")
            .field("origin", &self.origin())
            .field("headers", &self.headers)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

/// The name of a header of a request that the hook is sent, shown as it was
/// given.
///
/// Made by parsing: a valid header name, and none that rdm or HTTP uses
/// itself, but for `Authorization` and `Cookie`.
///
/// ```
/// use rdm_server::hook::ForwardedHeader;
///
/// let header: ForwardedHeader = "Authorization".parse()?;
/// assert_eq!(header.to_string(), "Authorization");
/// assert_eq!(header, "authorization".parse()?);
/// assert!("Content-Type".parse::<ForwardedHeader>().is_err());
/// # Ok::<(), rdm_server::hook::InvalidForwardedHeader>(())
/// ```
#[derive(Debug, Clone)]
pub struct ForwardedHeader {
    name: HeaderName,
    given: String,
}

impl PartialEq for ForwardedHeader {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for ForwardedHeader {}

impl fmt::Display for ForwardedHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.given)
    }
}

impl FromStr for ForwardedHeader {
    type Err = InvalidForwardedHeader;

    fn from_str(given: &str) -> Result<Self, Self::Err> {
        let name = HeaderName::from_bytes(given.as_bytes())
            .map_err(|_| InvalidForwardedHeader::Malformed)?;
        let credentials = name == header::AUTHORIZATION || name == header::COOKIE;
        if is_reserved(&name) && !credentials {
            return Err(InvalidForwardedHeader::Reserved(given.to_string()));
        }
        Ok(ForwardedHeader {
            name,
            given: given.to_string(),
        })
    }
}

/// Why a text names no header the hook can be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidForwardedHeader {
    /// It is no header name. It is not repeated: a header given with its
    /// value is one.
    Malformed,
    /// It is a header rdm or HTTP uses itself, which this names.
    Reserved(String),
}

impl fmt::Display for InvalidForwardedHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvalidForwardedHeader::Malformed => f.write_str(
                "it must hold names of headers, such as `Authorization`, without their values",
            ),
            InvalidForwardedHeader::Reserved(name) => write!(
                f,
                "`{name}` has a meaning of its own and cannot be sent to the hook: name a header \
                 that says who is calling, such as `Authorization`"
            ),
        }
    }
}

impl std::error::Error for InvalidForwardedHeader {}

/// Why there can be no such hook. None repeats the URL, which may hold a
/// secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidHook {
    /// The text is no URL with a host.
    NotAUrl,
    /// The URL's scheme is not `http`.
    NotHttp,
    /// The URL's host is not this machine.
    NotLoopback,
    /// The URL holds a user or a password.
    UserInfo,
    /// The URL holds a fragment, which is never sent.
    Fragment,
    /// No header is named: every request would look alike to the hook.
    NoHeaders,
    /// This header is named twice.
    Repeated(ForwardedHeader),
    /// The HTTP client could not be made.
    NoClient,
}

impl fmt::Display for InvalidHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvalidHook::NotAUrl => {
                f.write_str("it is not a URL such as `http://127.0.0.1:9000/authorize`")
            }
            InvalidHook::NotHttp => f.write_str(
                "its scheme must be `http`: run the hook on this machine, where the credentials \
                 it is sent cross no network, and let it speak TLS to whatever it asks",
            ),
            InvalidHook::NotLoopback => f.write_str(
                "its host must be `localhost` or a loopback address such as `127.0.0.1`, because \
                 the hook is sent credentials, which must not cross a network unencrypted",
            ),
            InvalidHook::UserInfo => f.write_str("it must hold no user and no password"),
            InvalidHook::Fragment => f.write_str("it must hold no fragment (`#`)"),
            InvalidHook::NoHeaders => f.write_str(
                "the hook must be sent at least one header that says who is calling, such as \
                 `Authorization`",
            ),
            InvalidHook::Repeated(header) => write!(f, "the header `{header}` is named twice"),
            InvalidHook::NoClient => f.write_str("the HTTP client that asks it could not be made"),
        }
    }
}

impl std::error::Error for InvalidHook {}

/// Why the hook gave no answer the server can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookFailure {
    /// It could not be connected to, or broke off its answer.
    Unreachable,
    /// Its answer was not complete within this time.
    TimedOut(Duration),
    /// It answered with this status, which is none of `200`, `401` and `403`.
    Status(u16),
    /// Its answer was longer than the server reads.
    TooLong,
    /// Its answer was not the JSON the [module](self) describes.
    NotUnderstood,
}

impl fmt::Display for HookFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HookFailure::Unreachable => {
                f.write_str("it could not be reached, or broke off its answer")
            }
            HookFailure::TimedOut(limit) => {
                write!(f, "it did not answer within {} s", limit.as_secs())
            }
            HookFailure::Status(status) => {
                write!(f, "it answered with status {status}, not 200, 401 or 403")
            }
            HookFailure::TooLong => {
                write!(f, "its answer is longer than {} KiB", MAX_ANSWER / 1024)
            }
            HookFailure::NotUnderstood => f.write_str(
                "its answer is not a JSON object of `allow`, true or false, and at most a `user`, \
                 a name",
            ),
        }
    }
}

/// What the hook is asked: whether a request may have `level`, to run
/// `operation` when it runs one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Question {
    pub(crate) level: AccessLevel,
    pub(crate) operation: Option<String>,
}

impl Question {
    /// Whether a request that runs no operation may read.
    pub(crate) fn read() -> Question {
        Question {
            level: AccessLevel::Read,
            operation: None,
        }
    }
}

/// What the hook answers with status `200`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    allow: bool,
    user: Option<String>,
}

impl AuthorizationHook {
    /// The hook at `url`, which is sent `headers` of each request and has
    /// `timeout` for each answer, connecting and reading it included.
    ///
    /// `url` is `http`, on `localhost` or a loopback address. `localhost` is
    /// always `127.0.0.1` or `::1`: no resolver is asked. No proxy of the
    /// environment applies, and no redirect is followed.
    ///
    /// # Errors
    ///
    /// - [`InvalidHook::NotAUrl`], [`NotHttp`](InvalidHook::NotHttp),
    ///   [`NotLoopback`](InvalidHook::NotLoopback),
    ///   [`UserInfo`](InvalidHook::UserInfo) or
    ///   [`Fragment`](InvalidHook::Fragment) for another `url`.
    /// - [`InvalidHook::NoHeaders`] when `headers` is empty, and
    ///   [`InvalidHook::Repeated`] when it names one twice.
    /// - [`InvalidHook::NoClient`] when the HTTP client could not be made.
    pub fn new(
        url: &str,
        headers: Vec<ForwardedHeader>,
        timeout: Duration,
    ) -> Result<AuthorizationHook, InvalidHook> {
        let url = Url::parse(url).map_err(|_| InvalidHook::NotAUrl)?;
        let host = url.host_str().ok_or(InvalidHook::NotAUrl)?;
        if url.scheme() != "http" {
            return Err(InvalidHook::NotHttp);
        }
        let address = host.trim_start_matches('[').trim_end_matches(']');
        let loopback = address.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if host != LOCALHOST && !loopback {
            return Err(InvalidHook::NotLoopback);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(InvalidHook::UserInfo);
        }
        if url.fragment().is_some() {
            return Err(InvalidHook::Fragment);
        }
        if headers.is_empty() {
            return Err(InvalidHook::NoHeaders);
        }
        for (at, header) in headers.iter().enumerate() {
            if headers[..at].contains(header) {
                return Err(InvalidHook::Repeated(header.clone()));
            }
        }
        // Port 0 stands for the URL's own.
        let here = [
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
        ];
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .resolve_to_addrs(LOCALHOST, &here)
            .timeout(timeout)
            // One kept from before the hook restarted would refuse a request
            // for nothing.
            .pool_max_idle_per_host(0)
            .build()
            .map_err(|_| InvalidHook::NoClient)?;
        Ok(AuthorizationHook {
            url,
            headers,
            timeout,
            client,
        })
    }

    /// The scheme, host and port of its URL, which is what may be shown of it.
    #[must_use]
    pub fn origin(&self) -> String {
        self.url.origin().ascii_serialization()
    }

    /// The headers of a request it is sent.
    #[must_use]
    pub fn headers(&self) -> &[ForwardedHeader] {
        &self.headers
    }

    /// Those of `headers` it is sent. One the request lacks is left out.
    ///
    /// # Errors
    ///
    /// [`Denied::Unreadable`] for one that is there more than once: the
    /// request does not say which counts.
    pub(crate) fn forwarded(&self, headers: &HeaderMap) -> Result<HeaderMap, Denied> {
        let mut forwarded = HeaderMap::new();
        for ForwardedHeader { name, given } in &self.headers {
            let mut values = headers.get_all(name).iter();
            let Some(value) = values.next() else {
                continue;
            };
            if values.next().is_some() {
                return Err(Denied::Unreadable {
                    header: given.clone(),
                    why: "it is there more than once",
                });
            }
            let mut value = value.clone();
            value.set_sensitive(true);
            forwarded.insert(name, value);
        }
        Ok(forwarded)
    }

    /// Asks `question` about a request with the headers `forwarded`, and gives
    /// the user the hook names, if it names one, when it allows it.
    ///
    /// # Errors
    ///
    /// [`Denied::HookRefused`] when it does not allow it, and
    /// [`Denied::HookFailed`] when it gives no answer the server can use.
    pub(crate) async fn ask(
        &self,
        forwarded: &HeaderMap,
        question: &Question,
    ) -> Result<Option<String>, Denied> {
        // Neither error is shown: `reqwest`'s holds the whole URL.
        let failed = |err: reqwest::Error| {
            Denied::HookFailed(if err.is_timeout() {
                HookFailure::TimedOut(self.timeout)
            } else {
                HookFailure::Unreachable
            })
        };
        let request = self
            .client
            .post(self.url.clone())
            .headers(forwarded.clone())
            .header(header::ACCEPT, "application/json")
            .json(question);
        let mut response = request.send().await.map_err(failed)?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(Denied::HookRefused),
            other => return Err(Denied::HookFailed(HookFailure::Status(other.as_u16()))),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if body.len() + chunk.len() > MAX_ANSWER {
                return Err(Denied::HookFailed(HookFailure::TooLong));
            }
            body.extend_from_slice(&chunk);
        }
        answered(&body)
    }
}

/// The name a hook on this machine may go by.
const LOCALHOST: &str = "localhost";

/// The user `body`, an answer of status `200`, names, when it allows the
/// request.
fn answered(body: &[u8]) -> Result<Option<String>, Denied> {
    let not_understood = || Denied::HookFailed(HookFailure::NotUnderstood);
    let answer: Answer = json_object(body).ok_or_else(not_understood)?;
    if !answer.allow {
        return Err(Denied::HookRefused);
    }
    let user = answer.user.map(|user| user_name(&user)).transpose();
    user.map_err(|_| not_understood())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(given: &[&str]) -> Vec<ForwardedHeader> {
        given.iter().map(|name| name.parse().unwrap()).collect()
    }

    fn hook(url: &str) -> Result<AuthorizationHook, InvalidHook> {
        AuthorizationHook::new(url, names(&["Authorization"]), Duration::from_secs(5))
    }

    #[test]
    fn a_hook_is_an_http_url_on_this_machine() {
        for (url, origin) in [
            ("http://127.0.0.1:9000", "http://127.0.0.1:9000"),
            ("http://127.0.0.2:9000/a?b=c", "http://127.0.0.2:9000"),
            ("http://[::1]:9000/", "http://[::1]:9000"),
            ("http://localhost:9000/x", "http://localhost:9000"),
            ("HTTP://LocalHost/x", "http://localhost"),
        ] {
            assert_eq!(hook(url).unwrap().origin(), origin, "{url}");
        }
        for (url, why) in [
            ("", InvalidHook::NotAUrl),
            ("  ", InvalidHook::NotAUrl),
            ("127.0.0.1:9000", InvalidHook::NotAUrl),
            ("/authorize", InvalidHook::NotAUrl),
            ("http://", InvalidHook::NotAUrl),
            ("unix:/run/hook.sock", InvalidHook::NotAUrl),
            ("https://127.0.0.1:9000", InvalidHook::NotHttp),
            ("ftp://127.0.0.1", InvalidHook::NotHttp),
            ("http://192.0.2.1:9000", InvalidHook::NotLoopback),
            ("http://0.0.0.0:9000", InvalidHook::NotLoopback),
            ("http://[::]:9000", InvalidHook::NotLoopback),
            ("http://hook.example", InvalidHook::NotLoopback),
            ("http://localhost.evil.example", InvalidHook::NotLoopback),
            ("http://127.0.0.1.evil.example", InvalidHook::NotLoopback),
            ("http://localhost@evil.example", InvalidHook::NotLoopback),
            ("http://ed@127.0.0.1:9000", InvalidHook::UserInfo),
            ("http://:pw@127.0.0.1:9000", InvalidHook::UserInfo),
            ("http://127.0.0.1:9000/#x", InvalidHook::Fragment),
        ] {
            assert_eq!(hook(url), Err(why), "{url}");
        }
    }

    #[test]
    fn a_hook_is_sent_headers_that_say_who_is_calling() {
        for given in [
            "Authorization",
            "cookie",
            "X-Api-Key",
            "Tailscale-User-Login",
        ] {
            let header: ForwardedHeader = given.parse().unwrap();
            assert_eq!(header.to_string(), given);
        }
        for given in ["", " ", "Authorization: Bearer hunter2", "a b"] {
            let refused = given.parse::<ForwardedHeader>().unwrap_err();
            assert_eq!(refused, InvalidForwardedHeader::Malformed);
            assert!(!refused.to_string().contains("hunter2"), "{refused}");
        }
        for given in [
            "Host",
            "Origin",
            "Content-Type",
            "Content-Length",
            "Transfer-Encoding",
            "Accept",
            "Proxy-Authorization",
            "Sec-Fetch-Site",
            "X-Rdm-Actor",
        ] {
            assert_eq!(
                given.parse::<ForwardedHeader>(),
                Err(InvalidForwardedHeader::Reserved(given.to_string()))
            );
        }
        let with =
            |headers| AuthorizationHook::new("http://127.0.0.1:1", headers, Duration::from_secs(5));
        assert_eq!(with(Vec::new()), Err(InvalidHook::NoHeaders));
        assert_eq!(
            with(names(&["Cookie", "X-Key", "cookie"])),
            Err(InvalidHook::Repeated("cookie".parse().unwrap()))
        );
    }

    #[test]
    fn a_header_is_forwarded_as_it_came_once() {
        let hook = AuthorizationHook::new(
            "http://127.0.0.1:1",
            names(&["Authorization", "X-Key"]),
            Duration::from_secs(5),
        )
        .unwrap();
        let mut headers = HeaderMap::new();
        assert_eq!(hook.forwarded(&headers), Ok(HeaderMap::new()));
        headers.insert("x-other", "o".parse().unwrap());
        headers.insert("authorization", "Bearer a  b".parse().unwrap());
        let forwarded = hook.forwarded(&headers).unwrap();
        assert_eq!(forwarded.len(), 1);
        assert_eq!(forwarded["authorization"], "Bearer a  b");
        // Nor does the map show it.
        assert!(!format!("{forwarded:?}").contains("Bearer"));

        headers.append("authorization", "Bearer c".parse().unwrap());
        let refused = hook.forwarded(&headers).unwrap_err();
        assert!(matches!(refused, Denied::Unreadable { .. }), "{refused:?}");
        assert!(!format!("{refused:?} {refused}").contains("Bearer"));
    }

    #[test]
    fn an_answer_is_read_strictly() {
        for (body, user) in [
            (r#"{"allow":true}"#, None),
            (r#"{"allow":true,"user":null}"#, None),
            (
                " {\"user\": \" ed@example.com \", \"allow\": true}\r\n",
                Some("ed@example.com"),
            ),
        ] {
            assert_eq!(answered(body.as_bytes()).unwrap().as_deref(), user);
        }
        for body in [r#"{"allow":false}"#, r#"{"allow":false,"user":"ed"}"#] {
            assert_eq!(answered(body.as_bytes()), Err(Denied::HookRefused));
        }
        for body in [
            &b""[..],
            b"true",
            b"null",
            b"[true]",
            br#"[true,"ed"]"#,
            b"{}",
            br#"{"user":"ed"}"#,
            br#"{"allow":null}"#,
            br#"{"allow":"true"}"#,
            br#"{"allow":1}"#,
            br#"{"Allow":true}"#,
            br#"{"allow":true"#,
            br#"{"allow":true} {}"#,
            br#"{"allow":true,"allow":true}"#,
            br#"{"allow":false,"allow":true}"#,
            br#"{"allow":true,"level":"read"}"#,
            br#"{"allow":true,"user":3}"#,
            br#"{"allow":true,"user":""}"#,
            br#"{"allow":true,"user":"  "}"#,
            br#"{"allow":true,"user":"ed\nadmin"}"#,
            br#"{"allow":true,"user":"ed\u2028admin"}"#,
            br#"{"allow":true,"user":"ed","user":"ed"}"#,
            b"{\"allow\":true,\"user\":\"\xff\"}",
        ] {
            assert_eq!(
                answered(body),
                Err(Denied::HookFailed(HookFailure::NotUnderstood)),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        let long = format!(r#"{{"allow":true,"user":"{}"}}"#, "a".repeat(257));
        assert!(answered(long.as_bytes()).is_err());
    }

    #[test]
    fn a_hook_s_debug_output_holds_no_secret() {
        let hook = hook("http://127.0.0.1:9000/hunter2/x?key=swordfish").unwrap();
        let shown = format!("{hook:?}");
        assert!(shown.contains("http://127.0.0.1:9000\""), "{shown}");
        assert!(shown.contains("Authorization"), "{shown}");
        for secret in ["hunter2", "swordfish"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }

    #[test]
    fn hooks_are_equal_by_their_settings() {
        let one = hook("http://127.0.0.1:9000/a").unwrap();
        assert_eq!(one, hook("http://127.0.0.1:9000/a").unwrap());
        assert_ne!(one, hook("http://127.0.0.1:9000/b").unwrap());
    }
}
