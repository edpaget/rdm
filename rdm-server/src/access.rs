//! What each request may do, decided in one place.
//!
//! [`AccessPolicy::decide`] reads a request's headers and gives its
//! [`Access`]: the highest [`AccessLevel`] it has, and who is calling. The
//! router asks it in one layer in front of every route but `/healthz`, and
//! refuses (403) a request that has not even `read`. Nothing else makes an
//! [`Access`], and no [`Session`](crate::host::Session) opens without one, so
//! a route added later cannot forget to ask.
//!
//! What a level allows is decided by what a request goes on to do, not by its
//! path or its method:
//!
//! - to write takes [`AppState::write_level`], checked by the host where a
//!   write is staged ([`rdm_host::Ports::without_writes`]);
//! - an operation of the host's own (`repo.*`) takes the level of its row in
//!   the policy of [`/ops`](crate::handlers::ops);
//! - everything else takes `read`.
//!
//! Under [`AccessPolicy::ProxyHeaders`] the headers of a trusted proxy decide:
//! Tailscale Serve's, say. They are believed only while the server is bound
//! to loopback, since whoever can reach it directly could write them.
//! Whatever is unclear in them is refused, never guessed at, and no refusal
//! and no warning repeats a header's value.

use std::fmt;
use std::str::FromStr;

use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use rdm_host::adapter::AccessLevel;
use serde_json::Value;

use crate::content_type::{ResponseFormat, negotiate};
use crate::error::problem_response;
use crate::problem::ProblemDetail;
use crate::state::{AppState, MutationPolicy};

/// The header naming who is making a request, by the caller's own word: the
/// actor of every host call the request makes under [`AccessPolicy::Open`].
/// [`AccessPolicy::ProxyHeaders`] ignores it.
pub const ACTOR_HEADER: &str = "x-rdm-actor";

/// The longest user header read, in bytes as sent.
const MAX_USER_HEADER: usize = 1024;

/// The longest user name taken, in bytes once decoded.
const MAX_USER: usize = 256;

/// The longest permissions header read, in bytes as sent.
const MAX_CAPABILITIES: usize = 16 * 1024;

/// How a server tells what a request may do ([`AppState::access`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessPolicy {
    /// Every request has this level; its actor is what it says in
    /// [`ACTOR_HEADER`]. The default, with [`AccessLevel::Commit`].
    Open(AccessLevel),
    /// A trusted proxy in front of the server says who is calling. A request
    /// it names no user for has no access.
    ProxyHeaders {
        /// The header that names the user, who is the request's actor.
        user_header: ProxyHeader,
        /// What a named user may do.
        grant: Grant,
    },
}

/// What a user the proxy names may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    /// Every user has this level.
    Level(AccessLevel),
    /// The proxy says, in a header holding a JSON object of each capability
    /// the user was granted to an array of what it was granted with:
    /// `{"example.com/cap/rdm": [{"level": "write"}]}`. A user has the
    /// highest level of the entries of one capability.
    Capability {
        /// The header.
        header: ProxyHeader,
        /// The capability's name.
        name: String,
    },
}

impl Default for AccessPolicy {
    fn default() -> Self {
        AccessPolicy::Open(AccessLevel::Commit)
    }
}

/// The name of a header the proxy sets, shown as it was given.
///
/// Made by parsing: a valid header name, and none that rdm or HTTP uses
/// itself, which a client sets and a proxy passes on.
///
/// ```
/// use rdm_server::access::ProxyHeader;
///
/// let header: ProxyHeader = "Tailscale-User-Login".parse()?;
/// assert_eq!(header.to_string(), "Tailscale-User-Login");
/// assert_eq!(header, "tailscale-user-login".parse()?);
/// assert!("Host".parse::<ProxyHeader>().is_err());
/// # Ok::<(), rdm_server::access::InvalidProxyHeader>(())
/// ```
#[derive(Debug, Clone)]
pub struct ProxyHeader {
    name: HeaderName,
    given: String,
}

impl PartialEq for ProxyHeader {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for ProxyHeader {}

impl fmt::Display for ProxyHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.given)
    }
}

/// Why a text names no header a proxy could set; each holds the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidProxyHeader {
    /// It is no header name.
    Malformed(String),
    /// It is a header with a meaning of its own.
    Reserved(String),
}

impl fmt::Display for InvalidProxyHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvalidProxyHeader::Malformed(name) => write!(
                f,
                "`{name}` is not the name of a header, such as `Tailscale-User-Login`"
            ),
            InvalidProxyHeader::Reserved(name) => write!(
                f,
                "`{name}` has a meaning of its own, and a client can set it: name a header the \
                 proxy sets, such as `Tailscale-User-Login`"
            ),
        }
    }
}

impl std::error::Error for InvalidProxyHeader {}

/// The headers clients send that mean something to rdm or to HTTP, besides
/// those beginning with `x-rdm-` or `sec-`.
const RESERVED: &[&str] = &[
    "accept",
    "accept-charset",
    "accept-encoding",
    "accept-language",
    "access-control-request-headers",
    "access-control-request-method",
    "authorization",
    "cache-control",
    "connection",
    "content-encoding",
    "content-length",
    "content-type",
    "cookie",
    "date",
    "expect",
    "forwarded",
    "host",
    "if-match",
    "if-modified-since",
    "if-none-match",
    "if-range",
    "if-unmodified-since",
    "keep-alive",
    "origin",
    "pragma",
    "proxy-authorization",
    "proxy-connection",
    "range",
    "referer",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "user-agent",
    "via",
];

impl FromStr for ProxyHeader {
    type Err = InvalidProxyHeader;

    fn from_str(given: &str) -> Result<Self, Self::Err> {
        let name = HeaderName::from_bytes(given.as_bytes())
            .map_err(|_| InvalidProxyHeader::Malformed(given.to_string()))?;
        let known = name.as_str();
        if RESERVED.contains(&known) || known.starts_with("x-rdm-") || known.starts_with("sec-") {
            return Err(InvalidProxyHeader::Reserved(given.to_string()));
        }
        Ok(ProxyHeader {
            name,
            given: given.to_string(),
        })
    }
}

/// What one request may do and who makes it. Only [`AccessPolicy::decide`]
/// makes one.
///
/// A handler takes it as an extractor, which refuses (403) a request the
/// router's layer never saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    level: AccessLevel,
    actor: Option<String>,
}

impl Access {
    /// The highest level the request has.
    #[must_use]
    pub fn level(&self) -> AccessLevel {
        self.level
    }

    /// Who is calling: under [`AccessPolicy::Open`] who the request says, if
    /// it says; under [`AccessPolicy::ProxyHeaders`] who the proxy says.
    #[must_use]
    pub fn actor(&self) -> Option<&str> {
        self.actor.as_deref()
    }
}

/// Why a request has no access at all. Its text is what the caller is told,
/// and holds no header's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denied {
    /// The proxy named no user: a tagged device, say, or a request that did
    /// not come through it.
    NoUser,
    /// One of the proxy's headers could not be read.
    Unreadable {
        /// The header.
        header: ProxyHeader,
        /// What is wrong with it, for the operator.
        why: &'static str,
    },
    /// The user was granted nothing.
    NoLevel,
    /// The server is not bound to loopback, so its proxy's headers prove
    /// nothing.
    Exposed,
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Denied::NoUser => f.write_str(
                "The proxy in front of this server named no user, so this request has no access.",
            ),
            Denied::Unreadable { header, .. } => write!(
                f,
                "This server could not read the proxy's `{header}` header, so this request has \
                 no access."
            ),
            Denied::NoLevel => f.write_str(&sentence(&lacks(AccessLevel::Read))),
            Denied::Exposed => f.write_str(
                "This server is not bound to loopback, so it does not believe its proxy's \
                 headers and this request has no access.",
            ),
        }
    }
}

impl std::error::Error for Denied {}

/// That a request needs `level` and does not have it.
pub(crate) fn lacks(level: AccessLevel) -> String {
    format!("this request needs the `{level}` level, which it does not have")
}

/// `text`, which begins with an ASCII letter, as a sentence.
pub(crate) fn sentence(text: &str) -> String {
    let (first, rest) = text.split_at(1);
    format!("{}{rest}.", first.to_ascii_uppercase())
}

impl AccessPolicy {
    /// What a request with `headers` may do, on a server that is bound to
    /// loopback when `loopback_only`.
    ///
    /// # Errors
    ///
    /// Never under [`AccessPolicy::Open`]. Under
    /// [`AccessPolicy::ProxyHeaders`], the first of these that holds:
    ///
    /// - [`Denied::Exposed`] when `loopback_only` is false, whatever the
    ///   headers say.
    /// - [`Denied::NoUser`] when the user header is absent.
    /// - [`Denied::Unreadable`] when the user header is there more than once,
    ///   is empty or too long, is not visible ASCII, or names no user in a
    ///   form the server takes.
    /// - Under [`Grant::Capability`], [`Denied::Unreadable`] when the
    ///   permissions header is there more than once, is empty or too long, is
    ///   not visible ASCII, or is not the JSON [`Grant::Capability`]
    ///   describes. Under [`Grant::Level`] no such header is read.
    /// - Under [`Grant::Capability`], [`Denied::NoLevel`] when the permissions
    ///   header is absent or holds no entry for the capability.
    ///
    /// A header that cannot be read refuses the request rather than grant
    /// nothing, so that a mistake in the proxy's configuration shows.
    pub fn decide(&self, headers: &HeaderMap, loopback_only: bool) -> Result<Access, Denied> {
        let (user_header, grant) = match self {
            AccessPolicy::Open(level) => {
                return Ok(Access {
                    level: *level,
                    actor: claimed_actor(headers),
                });
            }
            AccessPolicy::ProxyHeaders { user_header, grant } => (user_header, grant),
        };
        if !loopback_only {
            return Err(Denied::Exposed);
        }
        let user = read(headers, user_header, user)?.ok_or(Denied::NoUser)?;
        let level = match grant {
            Grant::Level(level) => Some(*level),
            Grant::Capability { header, name } => {
                read(headers, header, |value| granted(value, name))?.flatten()
            }
        };
        Ok(Access {
            level: level.ok_or(Denied::NoLevel)?,
            actor: Some(user),
        })
    }
}

/// The actor [`ACTOR_HEADER`] names, trimmed; a blank or unreadable value is
/// none.
fn claimed_actor(headers: &HeaderMap) -> Option<String> {
    headers
        .get(ACTOR_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|actor| !actor.is_empty())
        .map(str::to_string)
}

/// What `parse` makes of the value of `header`, or `None` when it is absent.
fn read<T>(
    headers: &HeaderMap,
    header: &ProxyHeader,
    parse: impl FnOnce(&[u8]) -> Result<T, &'static str>,
) -> Result<Option<T>, Denied> {
    let mut values = headers.get_all(&header.name).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let parsed = if values.next().is_some() {
        Err("it is there more than once")
    } else {
        parse(value.as_bytes())
    };
    parsed.map(Some).map_err(|why| Denied::Unreadable {
        header: header.clone(),
        why,
    })
}

/// The user `value` names.
fn user(value: &[u8]) -> Result<String, &'static str> {
    let user = decode(value, MAX_USER_HEADER)?;
    if user.encoded && user.text.bytes().all(|b| matches!(b, b' '..=b'~')) {
        // A proxy encodes only what needs it, so this is no name it encoded:
        // it is one that looks like it, and decoding it names someone else.
        return Err("it encodes text that needs no encoding");
    }
    let name = user.text.trim();
    if name.is_empty() {
        return Err("it is empty");
    }
    if name.len() > MAX_USER {
        return Err("the user it names is too long");
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("it holds a control character or a line break");
    }
    Ok(name.to_string())
}

/// The highest level the entries of `capability` grant in `value`, a JSON
/// object of capabilities; `None` when there is no such entry.
fn granted(value: &[u8], capability: &str) -> Result<Option<AccessLevel>, &'static str> {
    let text = decode(value, MAX_CAPABILITIES)?.text;
    let capabilities: Value = serde_json::from_str(&text).map_err(|_| "it is not JSON")?;
    let capabilities = capabilities
        .as_object()
        .ok_or("its JSON is not an object of capabilities")?;
    let Some(entries) = capabilities.get(capability) else {
        return Ok(None);
    };
    let entries = entries
        .as_array()
        .ok_or("what it grants the capability with is not an array")?;
    let mut highest = None;
    for entry in entries {
        let level = entry
            .as_object()
            .ok_or("an entry of the capability is not an object")?
            .get("level")
            .ok_or("an entry of the capability has no `level`")?
            .as_str()
            .and_then(|level| level.parse().ok())
            .ok_or("an entry's `level` is not one of read, write, commit and sync")?;
        highest = highest.max(Some(level));
    }
    Ok(highest)
}

/// The text of a header's value.
struct Decoded {
    text: String,
    /// Whether the value was in RFC 2047's encoding.
    encoded: bool,
}

/// The text of `value`, at most `limit` bytes of visible ASCII and spaces,
/// that is not blank. One that begins as an RFC 2047 encoded word does must
/// be made of them.
fn decode(value: &[u8], limit: usize) -> Result<Decoded, &'static str> {
    if value.len() > limit {
        return Err("it is too long");
    }
    if !value.iter().all(|byte| matches!(byte, b' '..=b'~')) {
        return Err("it holds a byte that is not visible ASCII");
    }
    let text = String::from_utf8_lossy(value);
    let text = text.trim();
    if text.is_empty() {
        return Err("it is empty");
    }
    let encoded = text.starts_with("=?");
    let text = if encoded {
        let mut bytes = Vec::with_capacity(text.len());
        for word in text.split(' ').filter(|word| !word.is_empty()) {
            decode_word(word, &mut bytes)
                .ok_or("it is not made of RFC 2047 encoded words of UTF-8 in the `Q` encoding")?;
        }
        String::from_utf8(bytes).map_err(|_| "it does not decode to UTF-8")?
    } else {
        text.to_string()
    };
    Ok(Decoded { text, encoded })
}

/// Appends the bytes of `word`, `=?utf-8?q?<text>?=`, to `bytes`; `None`
/// when it is no such word.
fn decode_word(word: &str, bytes: &mut Vec<u8>) -> Option<()> {
    let word = word.strip_prefix("=?")?.strip_suffix("?=")?;
    let (charset, rest) = word.split_once('?')?;
    let (encoding, text) = rest.split_once('?')?;
    if !charset.eq_ignore_ascii_case("utf-8")
        || !encoding.eq_ignore_ascii_case("q")
        || text.is_empty()
        || text.contains('?')
    {
        return None;
    }
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'_' => b' ',
            b'=' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                u8::try_from(digit()? * 16 + digit()?).ok()?
            }
            other => other,
        });
    }
    Some(())
}

impl AppState {
    /// The level a write takes: [`AccessLevel::Write`], or
    /// [`AccessLevel::Commit`] when the server commits every write.
    #[must_use]
    pub fn write_level(&self) -> AccessLevel {
        match self.mutation_policy {
            MutationPolicy::StagingOnly => AccessLevel::Write,
            MutationPolicy::Autocommit => AccessLevel::Commit,
        }
    }

    /// Why a request of `access` may not write, or `None` when it may.
    pub(crate) fn refuses_writes(&self, access: &Access) -> Option<String> {
        let level = self.write_level();
        if access.level >= level {
            return None;
        }
        let lacks = lacks(level);
        Some(match self.mutation_policy {
            MutationPolicy::StagingOnly => lacks,
            MutationPolicy::Autocommit => format!("{lacks}: this server commits every write"),
        })
    }

    /// The highest level a request of `access` can use: one that has `write`
    /// but not `commit` can only read where every write is committed, and
    /// none goes beyond `commit` where no request may sync.
    pub(crate) fn usable_level(&self, access: &Access) -> AccessLevel {
        if access.level < self.write_level() {
            AccessLevel::Read
        } else if self.sync.is_none() {
            access.level.min(AccessLevel::Commit)
        } else {
            access.level
        }
    }
}

/// The layer: refuses a request without access, and gives every other one
/// its [`Access`].
pub(crate) async fn guard(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    match state.access.decide(request.headers(), state.loopback_only) {
        Ok(access) => {
            request.extensions_mut().insert(access);
            next.run(request).await
        }
        Err(denied) => {
            if let Denied::Unreadable { header, why } = &denied {
                eprintln!(
                    "WARN: refused a request whose `{header}` header could not be read: {why}"
                );
            }
            forbidden(request.headers(), denied.to_string())
        }
    }
}

/// The 403 saying `detail`, in the format `headers` ask for. Nothing in it
/// depends on what is served, and its page links to one that every server
/// has.
fn forbidden(headers: &HeaderMap, detail: String) -> Response {
    let available = ["text/html", "application/hal+json", "application/json"];
    let format = match negotiate(headers, &available) {
        "text/html" => ResponseFormat::Html,
        _ => ResponseFormat::HalJson,
    };
    let detail = ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Forbidden".to_string(),
        status: StatusCode::FORBIDDEN.as_u16(),
        detail: Some(detail),
        instance: None,
    };
    problem_response(detail, format, "/ops")
}

impl<S: Send + Sync> FromRequestParts<S> for Access {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<Access>().cloned().ok_or_else(|| {
            let detail = "This server did not decide what this request may do, so it may do \
                          nothing.";
            forbidden(&parts.headers, detail.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    const USER: &str = "Tailscale-User-Login";
    const CAPABILITIES: &str = "Tailscale-App-Capabilities";
    const CAPABILITY: &str = "example.com/cap/rdm";

    fn proxied(grant: Grant) -> AccessPolicy {
        AccessPolicy::ProxyHeaders {
            user_header: USER.parse().unwrap(),
            grant,
        }
    }

    fn by_capability() -> AccessPolicy {
        proxied(Grant::Capability {
            header: CAPABILITIES.parse().unwrap(),
            name: CAPABILITY.to_string(),
        })
    }

    fn headers(sent: &[(&str, &[u8])]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in sent {
            headers.append(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_bytes(value).unwrap(),
            );
        }
        headers
    }

    /// Who the user headers `sent` name, everyone being given `read`.
    fn user_of(sent: &[&[u8]]) -> Result<String, Denied> {
        let sent: Vec<(&str, &[u8])> = sent.iter().map(|value| (USER, *value)).collect();
        proxied(Grant::Level(AccessLevel::Read))
            .decide(&headers(&sent), true)
            .map(|access| access.actor.unwrap())
    }

    /// What the permissions headers `sent` give the user `ed`.
    fn level_of(sent: &[&[u8]]) -> Result<AccessLevel, Denied> {
        let mut all: Vec<(&str, &[u8])> = vec![(USER, b"ed@example.com")];
        all.extend(sent.iter().map(|value| (CAPABILITIES, *value)));
        by_capability()
            .decide(&headers(&all), true)
            .map(|access| access.level)
    }

    #[track_caller]
    fn assert_unreadable<T: fmt::Debug>(result: Result<T, Denied>, header: &str, sent: &str) {
        match result {
            Err(Denied::Unreadable { header: named, .. }) => {
                assert_eq!(named, header.parse().unwrap(), "{sent}");
            }
            other => panic!("{sent}: {other:?}"),
        }
    }

    #[test]
    fn an_open_server_gives_every_request_its_level_and_believes_its_actor() {
        assert_eq!(
            AccessPolicy::default(),
            AccessPolicy::Open(AccessLevel::Commit)
        );
        for loopback_only in [true, false] {
            for (sent, actor) in [
                (&[][..], None),
                (&[("x-rdm-actor", &b"  ed  "[..])], Some("ed")),
                (&[("x-rdm-actor", b" ")], None),
                (&[("x-rdm-actor", b"\xff")], None),
                (&[(USER, b"someone@example.com")], None),
            ] {
                let access = AccessPolicy::Open(AccessLevel::Write)
                    .decide(&headers(sent), loopback_only)
                    .unwrap();
                assert_eq!(access.level(), AccessLevel::Write);
                assert_eq!(access.actor(), actor, "{sent:?}");
            }
        }
    }

    #[test]
    fn the_proxy_s_headers_are_believed_on_loopback_only() {
        let sent = headers(&[(USER, b"ed@example.com")]);
        let policy = proxied(Grant::Level(AccessLevel::Sync));
        assert!(policy.decide(&sent, true).is_ok());
        assert_eq!(policy.decide(&sent, false), Err(Denied::Exposed));
    }

    #[test]
    fn the_user_is_who_the_proxy_names_whatever_the_request_claims() {
        let sent = headers(&[(USER, b"ed@example.com"), (ACTOR_HEADER, b"mallory")]);
        let access = proxied(Grant::Level(AccessLevel::Commit))
            .decide(&sent, true)
            .unwrap();
        assert_eq!(access.actor(), Some("ed@example.com"));
        assert_eq!(access.level(), AccessLevel::Commit);
        // The claim names nobody by itself.
        let claimed = headers(&[(ACTOR_HEADER, b"mallory")]);
        let policy = proxied(Grant::Level(AccessLevel::Commit));
        assert_eq!(policy.decide(&claimed, true), Err(Denied::NoUser));
    }

    #[test]
    fn a_user_header_names_one_user() {
        let long = format!("{}@example.com", "a".repeat(MAX_USER - 12));
        for (sent, user) in [
            ("ed@example.com", "ed@example.com"),
            ("  Ed Paget ", "Ed Paget"),
            (long.as_str(), long.as_str()),
            // Tailscale's documented example of an encoded value.
            ("=?utf-8?q?Ferris_B=C3=BCller?=", "Ferris B\u{fc}ller"),
            ("=?UTF-8?Q?b=c3=bcller?=", "b\u{fc}ller"),
            // Go splits a long value into words.
            (
                "=?utf-8?q?J=C3=BCrgen_?= =?utf-8?q?M=C3=BCller?=",
                "J\u{fc}rgen M\u{fc}ller",
            ),
            // Even within a character, which is still one value.
            ("=?utf-8?q?b=C3?=  =?utf-8?q?=BC?=", "b\u{fc}"),
            // An `=` elsewhere starts no encoded word.
            ("a=?b", "a=?b"),
        ] {
            assert_eq!(user_of(&[sent.as_bytes()]).as_deref(), Ok(user), "{sent}");
        }
    }

    #[test]
    fn a_user_header_that_is_unclear_is_refused() {
        assert_eq!(user_of(&[]), Err(Denied::NoUser));
        assert_unreadable(user_of(&[b"a", b"b"]), USER, "two");
        assert_unreadable(user_of(&[b"a", b"a"]), USER, "the same twice");
        assert_unreadable(user_of(&["b\u{fc}ller".as_bytes()]), USER, "raw UTF-8");
        let too_long = "a".repeat(MAX_USER + 1);
        let long_raw = format!("=?utf-8?q?{}?=", "=C3=BC".repeat(MAX_USER_HEADER / 6));
        for sent in [
            "",
            "   ",
            "a\tb",
            too_long.as_str(),
            long_raw.as_str(),
            // Decodes to a line break, a control character, a separator.
            "=?utf-8?q?=C3=BC=0Aadmin?=",
            "=?utf-8?q?=C3=BC=0Dadmin?=",
            "=?utf-8?q?=C3=BC=00?=",
            "=?utf-8?q?=C3=BC=E2=80=A8admin?=",
            "=?utf-8?q?=C3=BC=E2=80=A9admin?=",
            "=?utf-8?q?=0A?=",
            // Decodes to blank text.
            "=?utf-8?q?=C2=A0?=",
            // Needs no encoding, so it is not the proxy's.
            "=?utf-8?q?admin=40example.com?=",
            "=?utf-8?q?admin?=",
            // Not UTF-8, once decoded or as declared.
            "=?utf-8?q?=FF?=",
            "=?utf-8?q?=C3?=",
            "=?iso-8859-1?q?b=FC?=",
            // The other encoding.
            "=?utf-8?b?YsO8?=",
            // Text outside a word, and words that are none.
            "=?utf-8?q?=C3=BC?= admin",
            "=?utf-8?q?=C3=BC?=admin",
            "=?utf-8?q?=C3=BC",
            "=?utf-8?q??=",
            "=?utf-8?q?=C3=BC?x?=",
            "=?utf-8?q?=C3=B?=",
            "=?utf-8?q?=C3=BG?=",
            "=?utf-8?q?=C3=+C?=",
            "=?utf-8?=",
            "=?=",
            "=?",
        ] {
            assert_unreadable(user_of(&[sent.as_bytes()]), USER, sent);
        }
    }

    #[test]
    fn the_capability_grants_its_highest_level() {
        for (sent, level) in [
            (r#"{"example.com/cap/rdm":[{"level":"read"}]}"#, "read"),
            (r#"{"example.com/cap/rdm":[{"level":"write"}]}"#, "write"),
            (r#"{"example.com/cap/rdm":[{"level":"commit"}]}"#, "commit"),
            (r#"{"example.com/cap/rdm":[{"level":"sync"}]}"#, "sync"),
            (
                r#"{"example.com/cap/rdm":[{"level":"read"},{"level":"commit"},{"level":"write"}]}"#,
                "commit",
            ),
            (
                r#"{"other.com/cap/x":"anything","example.com/cap/rdm":[{"level":"write","for":3}]}"#,
                "write",
            ),
            (
                "=?utf-8?q?{\"o\":[\"=C3=BC\"],?= =?utf-8?q?\"example.com/cap/rdm\":\
                 [{\"level\":\"write\"}]}?=",
                "write",
            ),
        ] {
            assert_eq!(
                level_of(&[sent.as_bytes()]),
                Ok(level.parse().unwrap()),
                "{sent}"
            );
        }
    }

    #[test]
    fn a_user_granted_nothing_has_no_access() {
        assert_eq!(level_of(&[]), Err(Denied::NoLevel));
        for sent in [
            "{}",
            r#"{"other.com/cap/x":[{"level":"sync"}]}"#,
            r#"{"example.com/cap/rdm":[]}"#,
            // The name is the whole name.
            r#"{"EXAMPLE.com/cap/rdm":[{"level":"sync"}]}"#,
        ] {
            assert_eq!(level_of(&[sent.as_bytes()]), Err(Denied::NoLevel), "{sent}");
        }
        assert_eq!(
            Denied::NoLevel.to_string(),
            "This request needs the `read` level, which it does not have."
        );
    }

    #[test]
    fn a_permissions_header_that_is_unclear_is_refused() {
        let good = br#"{"example.com/cap/rdm":[{"level":"write"}]}"#;
        assert_unreadable(level_of(&[good, good]), CAPABILITIES, "two");
        let long = format!(
            r#"{{"example.com/cap/rdm":[{{"level":"write"}}],"x":"{}"}}"#,
            "a".repeat(MAX_CAPABILITIES)
        );
        for sent in [
            "",
            " ",
            "write",
            "{",
            "[]",
            "null",
            r#""write""#,
            r#"{"example.com/cap/rdm":[{"level":"write"}]} {}"#,
            r#"{"example.com/cap/rdm":null}"#,
            r#"{"example.com/cap/rdm":{"level":"write"}}"#,
            r#"{"example.com/cap/rdm":"write"}"#,
            r#"{"example.com/cap/rdm":["write"]}"#,
            r#"{"example.com/cap/rdm":[{}]}"#,
            r#"{"example.com/cap/rdm":[{"level":3}]}"#,
            r#"{"example.com/cap/rdm":[{"level":"Write"}]}"#,
            r#"{"example.com/cap/rdm":[{"level":"admin"}]}"#,
            r#"{"example.com/cap/rdm":[{"level":"write "}]}"#,
            // One bad entry spoils the good one beside it.
            r#"{"example.com/cap/rdm":[{"level":"write"},{"level":"wriet"}]}"#,
            "=?utf-8?b?e30=?=",
            "=?utf-8?q?{=ZZ}?=",
            long.as_str(),
        ] {
            assert_unreadable(level_of(&[sent.as_bytes()]), CAPABILITIES, sent);
        }
        assert_unreadable(
            level_of(&["{\"\u{fc}\":[]}".as_bytes()]),
            CAPABILITIES,
            "raw UTF-8",
        );
    }

    #[test]
    fn a_user_is_needed_whatever_is_granted() {
        let sent = headers(&[(
            CAPABILITIES,
            br#"{"example.com/cap/rdm":[{"level":"sync"}]}"#,
        )]);
        assert_eq!(by_capability().decide(&sent, true), Err(Denied::NoUser));
    }

    #[test]
    fn a_refusal_names_the_header_as_configured_and_no_value() {
        let denied = level_of(&[br#"{"secret"#]).unwrap_err();
        assert_eq!(
            denied.to_string(),
            "This server could not read the proxy's `Tailscale-App-Capabilities` header, so this \
             request has no access."
        );
    }

    #[test]
    fn a_proxy_header_is_one_no_client_sets() {
        for given in ["Tailscale-User-Login", "x-auth-request-user", "Remote-User"] {
            assert_eq!(given.parse::<ProxyHeader>().unwrap().to_string(), given);
        }
        for given in ["", " ", "a b", "a:b", "b\u{fc}ller"] {
            assert_eq!(
                given.parse::<ProxyHeader>(),
                Err(InvalidProxyHeader::Malformed(given.to_string()))
            );
        }
        for given in [
            "Host",
            "X-Rdm-Actor",
            "x-rdm-anything",
            "Cookie",
            "Content-Type",
            "Sec-Fetch-Site",
            "Origin",
            "Authorization",
        ] {
            let refused = given.parse::<ProxyHeader>().unwrap_err();
            assert_eq!(refused, InvalidProxyHeader::Reserved(given.to_string()));
            assert!(refused.to_string().contains(given), "{refused}");
        }
    }

    /// A handler reached without the layer in front of it refuses.
    #[tokio::test]
    async fn a_route_outside_the_layer_is_refused() {
        use axum::body::Body;
        use tower::ServiceExt;

        let app = axum::Router::new().route("/", axum::routing::get(|_: Access| async { "in" }));
        let request = Request::get("/").body(Body::empty()).unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn a_write_takes_commit_where_every_write_is_committed() {
        let has = |level| Access { level, actor: None };
        let staging = AppState::default();
        assert_eq!(staging.write_level(), AccessLevel::Write);
        assert_eq!(staging.refuses_writes(&has(AccessLevel::Write)), None);
        assert_eq!(
            staging.refuses_writes(&has(AccessLevel::Read)).as_deref(),
            Some("this request needs the `write` level, which it does not have")
        );
        assert_eq!(
            staging.usable_level(&has(AccessLevel::Write)),
            AccessLevel::Write
        );

        let committing = AppState {
            mutation_policy: MutationPolicy::Autocommit,
            ..Default::default()
        };
        assert_eq!(committing.write_level(), AccessLevel::Commit);
        assert_eq!(committing.refuses_writes(&has(AccessLevel::Commit)), None);
        assert_eq!(
            committing
                .refuses_writes(&has(AccessLevel::Write))
                .as_deref(),
            Some(
                "this request needs the `commit` level, which it does not have: this server \
                 commits every write"
            )
        );
        assert_eq!(
            committing.usable_level(&has(AccessLevel::Write)),
            AccessLevel::Read
        );
        assert_eq!(
            committing.usable_level(&has(AccessLevel::Sync)),
            AccessLevel::Commit
        );
        let syncing = AppState {
            sync: Some(rdm_kernel::store::repo::Unattended {
                limit: std::time::Duration::from_secs(1),
                stop: Default::default(),
            }),
            ..committing
        };
        for level in [AccessLevel::Commit, AccessLevel::Sync] {
            assert_eq!(syncing.usable_level(&has(level)), level);
        }
        assert_eq!(
            syncing.usable_level(&has(AccessLevel::Write)),
            AccessLevel::Read
        );
    }
}
