//! What each request may do, decided in one place.
//!
//! [`AccessPolicy::decide`] reads a request's headers and gives its
//! [`Access`]: the highest [`AccessLevel`] it has, and who is calling. The
//! router asks it, or the operator's hook ([below](#an-authorization-hook)), in
//! one layer in front of every route but `/healthz`, and refuses (403) a
//! request that has not even `read`. Nothing else makes an [`Access`], and no
//! [`Session`](crate::host::Session) opens without one, so a route added later
//! cannot forget to ask.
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
//! Tailscale Serve's, say. Under [`AccessPolicy::CloudflareAccess`] the token
//! Cloudflare Access adds to a request names the user. Both are believed only
//! while the server is bound to loopback, since whoever can reach it directly
//! could write them. Whatever is unclear in them is refused, never guessed at,
//! and no refusal and no warning repeats a header's value.
//!
//! **The token's signature is not checked**, nor when it expires, who issued
//! it or for whom: `cloudflared` does that before it passes the request on,
//! when its `access.required` is set. Looking at one of them here, without the
//! signature, would stop nobody who can write the header.
//!
//! # An authorization hook
//!
//! Under [`AccessPolicy::Hook`] a service of the operator's decides
//! ([`crate::hook`]). The layer asks it once per request, before the body is
//! read, a lock is taken or anything runs, whether the request may have the
//! level that what it asks for takes:
//!
//! | The request | The level | The operation |
//! |---|---|---|
//! | `POST /ops/{name}` of an operation that is served | the operation's | `name` |
//! | an extension's route, the web pages' included | what its operation takes | the route's |
//! | anything else | `read` | none |
//!
//! It then has exactly that level, so an operation that does more than it
//! declares is refused where it does it, as for everybody. To tell the
//! operation, the layer builds the request's host, which the handler then
//! runs it on ([`BuiltHost`]).
//!
//! A page is told what it may offer ([`AppState::usable_level`]). So for one
//! that may be read the layer also asks for `commit`, and for `sync` when the
//! server lets requests sync, with no operation. The answers decide what the
//! page offers, and nothing about what the request may do.

use std::fmt;
use std::str::FromStr;

use axum::RequestPartsExt;
use axum::extract::{FromRequestParts, MatchedPath, Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rdm_host::ExtensionError;
use rdm_host::adapter::AccessLevel;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::content_type::{ResponseFormat, negotiate};
use crate::contributed;
use crate::error::problem_response;
use crate::handlers::ops;
use crate::hook::{AuthorizationHook, HookFailure, Question};
use crate::host::BuiltHost;
use crate::problem::ProblemDetail;
use crate::router::OPERATION;
use crate::state::{AppState, MutationPolicy};

/// The header naming who is making a request, by the caller's own word: the
/// actor of every host call the request makes under [`AccessPolicy::Open`].
/// The other policies ignore it.
pub const ACTOR_HEADER: &str = "x-rdm-actor";

/// The header Cloudflare Access passes its token in.
const TOKEN_HEADER: &str = "Cf-Access-Jwt-Assertion";

/// The longest token read, in bytes. Cloudflare keeps the same token in a
/// browser's cookie, which holds about a quarter of that.
const MAX_TOKEN: usize = 16 * 1024;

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
    /// The user is the `email` of the token Cloudflare Access adds to a
    /// request, and has this level. The token is taken as `cloudflared` has
    /// validated it: see the [module](self). A request without one, or whose
    /// token names no user, has no access.
    CloudflareAccess(AccessLevel),
    /// A service of the operator's says, for each request, whether it may run
    /// and whose it is: see [below](self#an-authorization-hook). It judges the
    /// request's credentials itself, so the server need not be bound to
    /// loopback.
    Hook(AuthorizationHook),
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

/// Whether header `name` has a meaning of its own.
pub(crate) fn is_reserved(name: &HeaderName) -> bool {
    let name = name.as_str();
    RESERVED.contains(&name) || name.starts_with("x-rdm-") || name.starts_with("sec-")
}

impl FromStr for ProxyHeader {
    type Err = InvalidProxyHeader;

    fn from_str(given: &str) -> Result<Self, Self::Err> {
        let name = HeaderName::from_bytes(given.as_bytes())
            .map_err(|_| InvalidProxyHeader::Malformed(given.to_string()))?;
        if is_reserved(&name) {
            return Err(InvalidProxyHeader::Reserved(given.to_string()));
        }
        Ok(ProxyHeader {
            name,
            given: given.to_string(),
        })
    }
}

/// What one request may do and who makes it. Only [`AccessPolicy::decide`] and
/// the router's layer make one.
///
/// A handler takes it as an extractor, which refuses (403) a request the
/// router's layer never saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    level: AccessLevel,
    actor: Option<String>,
    /// The highest level a page may offer its reader, above `level`, which
    /// alone says what the request may do.
    offers: Option<AccessLevel>,
}

impl Access {
    /// The highest level the request has.
    #[must_use]
    pub fn level(&self) -> AccessLevel {
        self.level
    }

    /// Who is calling: under [`AccessPolicy::Open`] who the request says, if
    /// it says; under [`AccessPolicy::ProxyHeaders`] who the proxy says; under
    /// [`AccessPolicy::CloudflareAccess`] who the token says; under
    /// [`AccessPolicy::Hook`] who the hook says, if it says.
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
    /// The request has no Cloudflare Access token: it did not come through
    /// Access, or `cloudflared` does not pass the token on.
    NoToken,
    /// The request's Cloudflare Access token names no user: a service's.
    NoEmail,
    /// A header the request's access depends on could not be read.
    Unreadable {
        /// The header's name.
        header: String,
        /// What is wrong with it, for the operator.
        why: &'static str,
    },
    /// The user was granted nothing.
    NoLevel,
    /// The server is not bound to loopback, so its proxy's headers prove
    /// nothing.
    Exposed,
    /// The authorization hook did not allow the request.
    HookRefused,
    /// The authorization hook gave no answer the server can use.
    HookFailed(HookFailure),
    /// The request was judged by its headers alone, on a server that asks an
    /// authorization hook.
    NotAsked,
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Denied::NoUser => f.write_str(
                "The proxy in front of this server named no user, so this request has no access.",
            ),
            Denied::NoToken => {
                f.write_str("This request carries no Cloudflare Access token, so it has no access.")
            }
            Denied::NoEmail => f.write_str(
                "This request's Cloudflare Access token names no user, so it has no access.",
            ),
            Denied::Unreadable { header, .. } => write!(
                f,
                "This server could not read this request's `{header}` header, so it has no access."
            ),
            Denied::NoLevel => f.write_str(&sentence(&lacks(AccessLevel::Read))),
            Denied::Exposed => f.write_str(
                "This server is not bound to loopback, so it does not believe its proxy's \
                 headers and this request has no access.",
            ),
            Denied::HookRefused => {
                f.write_str("The authorization hook did not allow this request.")
            }
            Denied::HookFailed(_) => f.write_str(
                "The authorization hook gave no answer this server can use, so this request has \
                 no access.",
            ),
            Denied::NotAsked => f.write_str(
                "The authorization hook was not asked about this request, so it has no access.",
            ),
        }
    }
}

impl Denied {
    /// Tells the operator, on stderr, of a refusal that a mistake or a failure
    /// may have caused.
    fn warn(&self) {
        match self {
            Denied::Unreadable { header, why } => {
                eprintln!(
                    "WARN: refused a request whose `{header}` header could not be read: {why}"
                );
            }
            Denied::HookFailed(failure) => {
                eprintln!("WARN: the authorization hook gave no usable answer: {failure}");
            }
            _ => {}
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
    /// Whether it takes what a proxy in front of the server says of a request,
    /// which it does only while the server is bound to loopback.
    #[must_use]
    pub fn believes_proxy(&self) -> bool {
        match self {
            AccessPolicy::Open(_) | AccessPolicy::Hook(_) => false,
            AccessPolicy::ProxyHeaders { .. } | AccessPolicy::CloudflareAccess(_) => true,
        }
    }

    /// What a request with `headers` may do, on a server that is bound to
    /// loopback when `loopback_only`.
    ///
    /// # Errors
    ///
    /// Never under [`AccessPolicy::Open`]. Under one that
    /// [believes a proxy](Self::believes_proxy), [`Denied::Exposed`] when
    /// `loopback_only` is false, whatever the headers say.
    ///
    /// Else, under [`AccessPolicy::ProxyHeaders`], the first of these that
    /// holds:
    ///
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
    /// And under [`AccessPolicy::CloudflareAccess`]:
    ///
    /// - [`Denied::NoToken`] when the token's header is absent.
    /// - [`Denied::Unreadable`] when that header is there more than once, is
    ///   empty or too long, or is no token whose payload can be read; and when
    ///   the token's `email` is no name the server takes.
    /// - [`Denied::NoEmail`] when the token has no `email`.
    ///
    /// [`Denied::NotAsked`], always, under [`AccessPolicy::Hook`]: a hook is
    /// asked by the router's layer, which knows what the request is for, so a
    /// caller that skips the layer is refused.
    ///
    /// A header that cannot be read refuses the request rather than grant
    /// nothing, so that a mistake in the proxy's configuration shows.
    pub fn decide(&self, headers: &HeaderMap, loopback_only: bool) -> Result<Access, Denied> {
        if self.believes_proxy() && !loopback_only {
            return Err(Denied::Exposed);
        }
        let (level, actor) = match self {
            AccessPolicy::Open(level) => (*level, claimed_actor(headers)),
            AccessPolicy::ProxyHeaders { user_header, grant } => {
                let user = user_header.read(headers, user)?.ok_or(Denied::NoUser)?;
                let level = match grant {
                    Grant::Level(level) => Some(*level),
                    Grant::Capability { header, name } => header
                        .read(headers, |value| granted(value, name))?
                        .flatten(),
                };
                (level.ok_or(Denied::NoLevel)?, Some(user))
            }
            AccessPolicy::CloudflareAccess(level) => {
                let token = read(headers, TOKEN_HEADER, token_email)?.ok_or(Denied::NoToken)?;
                (*level, Some(token.ok_or(Denied::NoEmail)?))
            }
            AccessPolicy::Hook(_) => return Err(Denied::NotAsked),
        };
        Ok(Access {
            level,
            actor,
            offers: None,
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

impl ProxyHeader {
    /// What `parse` makes of its value, or `None` when it is absent.
    fn read<T>(
        &self,
        headers: &HeaderMap,
        parse: impl FnOnce(&[u8]) -> Result<T, &'static str>,
    ) -> Result<Option<T>, Denied> {
        read(headers, &self.given, parse)
    }
}

/// What `parse` makes of the value of `header`, or `None` when it is absent.
fn read<T>(
    headers: &HeaderMap,
    header: &str,
    parse: impl FnOnce(&[u8]) -> Result<T, &'static str>,
) -> Result<Option<T>, Denied> {
    let mut values = headers.get_all(header).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let parsed = if values.next().is_some() {
        Err("it is there more than once")
    } else {
        parse(value.as_bytes())
    };
    parsed.map(Some).map_err(|why| Denied::Unreadable {
        header: header.to_string(),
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
    user_name(&user.text)
}

/// The user `text` names, trimmed.
pub(crate) fn user_name(text: &str) -> Result<String, &'static str> {
    let name = text.trim();
    if name.is_empty() {
        return Err("the user it names is empty");
    }
    if name.len() > MAX_USER {
        return Err("the user it names is too long");
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("the user it names holds a control character or a line break");
    }
    Ok(name.to_string())
}

/// The user the `email` of `value`, a JSON Web Token, names; `None` when it
/// has none. Nothing else of the token is looked at: see the [module](self).
fn token_email(value: &[u8]) -> Result<Option<String>, &'static str> {
    /// What is read of a token's payload.
    #[derive(Deserialize)]
    struct Claims {
        email: Option<Value>,
    }

    let mut parts = visible(value, MAX_TOKEN)?.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("it is not three parts with dots between them");
    };
    if [header, payload, signature].contains(&"") {
        return Err("one of its three parts is empty");
    }
    let payload = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| "its second part is not base64url")?;
    let claims: Claims =
        json_object(&payload).ok_or("its second part is no JSON object with one `email`")?;
    match claims.email {
        None => Ok(None),
        Some(Value::String(email)) => user_name(&email).map(Some),
        Some(_) => Err("its `email` is not a string"),
    }
}

/// `json` as a `T`, a struct, when it is one JSON object in UTF-8 that holds
/// none of its properties twice. An array of the struct's fields, which serde
/// takes too, is none.
pub(crate) fn json_object<T: DeserializeOwned>(json: &[u8]) -> Option<T> {
    let json = std::str::from_utf8(json).ok()?;
    let object = json.trim_start_matches([' ', '\t', '\r', '\n']);
    object
        .starts_with('{')
        .then(|| serde_json::from_str(object).ok())?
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

/// The text of `value`, trimmed: at most `limit` bytes of visible ASCII and
/// spaces that are not all blank.
fn visible(value: &[u8], limit: usize) -> Result<&str, &'static str> {
    if value.len() > limit {
        return Err("it is too long");
    }
    let text = std::str::from_utf8(value)
        .ok()
        .filter(|text| text.bytes().all(|byte| matches!(byte, b' '..=b'~')))
        .ok_or("it holds a byte that is not visible ASCII")?
        .trim();
    if text.is_empty() {
        return Err("it is empty");
    }
    Ok(text)
}

/// The text of `value`, [`visible`] and at most `limit` bytes. One that begins
/// as an RFC 2047 encoded word does must be made of them.
fn decode(value: &[u8], limit: usize) -> Result<Decoded, &'static str> {
    let text = visible(value, limit)?;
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

    /// The level an operation takes that the host's own policy does not name:
    /// [`write_level`](Self::write_level) when it `mutates`, else
    /// [`AccessLevel::Read`].
    pub(crate) fn operation_level(&self, mutates: bool) -> AccessLevel {
        if mutates {
            self.write_level()
        } else {
            AccessLevel::Read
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

    /// The highest level the calls of a request of `access` are told of: one
    /// that has `write` but not `commit` can only read where every write is
    /// committed, and none goes beyond `commit` where no request may sync.
    ///
    /// Where an [authorization hook](crate::access#an-authorization-hook)
    /// decides, a page is told what its reader may ask for next, which is more
    /// than the request for the page may do; every other request is told the
    /// level it was allowed.
    pub(crate) fn usable_level(&self, access: &Access) -> AccessLevel {
        let level = access.level.max(access.offers.unwrap_or(access.level));
        if level < self.write_level() {
            AccessLevel::Read
        } else if self.sync.is_none() {
            level.min(AccessLevel::Commit)
        } else {
            level
        }
    }
}

/// The layer: refuses a request without access, and gives every other one
/// its [`Access`].
pub(crate) async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let decided = match &state.access {
        AccessPolicy::Hook(hook) => ask(&state, hook, &mut parts).await,
        policy => policy
            .decide(&parts.headers, state.loopback_only)
            .map_err(Refusal::Denied),
    };
    match decided {
        Ok(access) => {
            parts.extensions.insert(access);
            next.run(Request::from_parts(parts, body)).await
        }
        Err(Refusal::Denied(denied)) => {
            denied.warn();
            forbidden(&parts.headers, denied.to_string())
        }
        Err(Refusal::Failed(err)) => refusal(&parts.headers, ProblemDetail::from(&err)),
    }
}

/// Why a request is not let in.
enum Refusal {
    /// It has no access.
    Denied(Denied),
    /// What it asks for could not be told.
    Failed(ExtensionError),
}

impl From<Denied> for Refusal {
    fn from(denied: Denied) -> Self {
        Refusal::Denied(denied)
    }
}

/// What `hook` lets the request of `parts` do, as the [module](self) says.
async fn ask(
    state: &AppState,
    hook: &AuthorizationHook,
    parts: &mut Parts,
) -> Result<Access, Refusal> {
    let forwarded = hook.forwarded(&parts.headers)?;
    let (question, offers) = question(state, parts).await.map_err(Refusal::Failed)?;
    let actor = hook.ask(&forwarded, &question).await?;
    let may_offer = async |level| {
        if !offers.contains(&level) {
            return false;
        }
        let question = Question {
            level,
            operation: None,
        };
        let answer = hook.ask(&forwarded, &question).await;
        // It hides a control, and refuses nothing.
        answer.inspect_err(Denied::warn).is_ok()
    };
    let (commit, sync) = tokio::join!(may_offer(AccessLevel::Commit), may_offer(AccessLevel::Sync));
    Ok(Access {
        level: question.level,
        actor,
        offers: match (commit, sync) {
            (true, true) => Some(AccessLevel::Sync),
            (true, false) => Some(AccessLevel::Commit),
            // A level includes the ones below it.
            (false, _) => None,
        },
    })
}

/// What a hook is asked about the request of `parts`, and what else for a
/// page. The host that was built to tell goes on with the request.
///
/// # Errors
///
/// An internal one when building the host panicked.
async fn question(
    state: &AppState,
    parts: &mut Parts,
) -> Result<(Question, Vec<AccessLevel>), ExtensionError> {
    let nothing = (Question::read(), Vec::new());
    let route = parts.extensions.get::<MatchedPath>().cloned();
    let (asked, built) = match route.as_ref().map(MatchedPath::as_str) {
        // No route of the server's own: an extension's, or none.
        None => {
            let (method, path) = (parts.method.clone(), parts.uri.path().to_string());
            let headers = parts.headers.clone();
            state
                .blocking(move |state| {
                    let host = state.host();
                    let asked = contributed::question(state, &host, &method, &path, &headers);
                    (asked, BuiltHost::new(host))
                })
                .await?
        }
        Some(OPERATION) if parts.method == Method::POST => {
            // As its handler reads the name, which refuses one that is none.
            let Ok(Path(name)) = parts.extract::<Path<String>>().await else {
                return Ok(nothing);
            };
            state
                .blocking(move |state| {
                    let host = state.host();
                    let asked = ops::question(state, &host, &name);
                    ((asked, Vec::new()), BuiltHost::new(host))
                })
                .await?
        }
        Some(_) => return Ok(nothing),
    };
    parts.extensions.insert(built);
    Ok(asked)
}

/// The 403 saying `detail`, in the format `headers` ask for.
fn forbidden(headers: &HeaderMap, detail: String) -> Response {
    let detail = ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Forbidden".to_string(),
        status: StatusCode::FORBIDDEN.as_u16(),
        detail: Some(detail),
        instance: None,
    };
    refusal(headers, detail)
}

/// The response of `detail`, in the format `headers` ask for. Nothing else in
/// it depends on what is served, and its page links to one that every server
/// has.
fn refusal(headers: &HeaderMap, detail: ProblemDetail) -> Response {
    let available = ["text/html", "application/hal+json", "application/json"];
    let format = match negotiate(headers, &available) {
        "text/html" => ResponseFormat::Html,
        _ => ResponseFormat::HalJson,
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
                assert_eq!(named, header, "{sent}");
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

    /// A token with `payload`; no other part of it is one.
    fn token(payload: impl AsRef<[u8]>) -> String {
        format!("head.{}.signature", URL_SAFE_NO_PAD.encode(payload))
    }

    /// Who the token headers `sent` name, everyone being given `read`.
    fn token_user(sent: &[&[u8]]) -> Result<String, Denied> {
        let sent: Vec<(&str, &[u8])> = sent.iter().map(|value| (TOKEN_HEADER, *value)).collect();
        AccessPolicy::CloudflareAccess(AccessLevel::Read)
            .decide(&headers(&sent), true)
            .map(|access| access.actor.unwrap())
    }

    /// The payload of a user's token, as Cloudflare documents it: it expired
    /// in 2022.
    const USER_TOKEN: &str = r#"{
        "aud": ["32eafc7626e737904c985a5be3a35a49f53c82a57c80e8b89ba5c5ba0dc8ea6c"],
        "email": "user@example.com",
        "exp": 1659474457,
        "iat": 1659474397,
        "nbf": 1659474397,
        "iss": "https://yourteam.cloudflareaccess.com",
        "type": "app",
        "identity_nonce": "6ei69kawdKzMIAPF",
        "sub": "7335d417-61da-459d-899c-0a01c76a2f94",
        "country": "US"
    }"#;

    /// The payload of a service's token, as Cloudflare documents it.
    const SERVICE_TOKEN: &str = r#"{
        "type": "app",
        "aud": "32eafc7626e737904c985a5be3a35a49f53c82a57c80e8b89ba5c5ba0dc8ea6c",
        "exp": 1659474457,
        "iss": "https://yourteam.cloudflareaccess.com",
        "common_name": "e367826f93b8d71185e03fe518aff3b4.access",
        "iat": 1659474397,
        "sub": ""
    }"#;

    #[test]
    fn a_cloudflare_user_has_the_operator_s_level_on_loopback_only() {
        let token = token(USER_TOKEN);
        let sent = headers(&[
            ("cf-access-jwt-assertion", token.as_bytes()),
            (ACTOR_HEADER, b"mallory"),
            (USER, b"mallory"),
        ]);
        for level in AccessLevel::ALL {
            let policy = AccessPolicy::CloudflareAccess(level);
            let access = policy.decide(&sent, true).unwrap();
            assert_eq!(access.level(), level);
            assert_eq!(access.actor(), Some("user@example.com"));
            assert_eq!(policy.decide(&sent, false), Err(Denied::Exposed));
        }
    }

    #[test]
    fn a_token_s_email_names_the_user() {
        let long = format!("{}@example.com", "a".repeat(MAX_USER - 12));
        for (email, user) in [
            ("ed@example.com", "ed@example.com"),
            ("  ed@example.com ", "ed@example.com"),
            ("b\u{fc}ller@example.com", "b\u{fc}ller@example.com"),
            // It is JSON, and no encoded word is looked for in it.
            ("=?utf-8?q?=C3=BC?=", "=?utf-8?q?=C3=BC?="),
            (&long, &long),
        ] {
            let sent = token(serde_json::json!({ "email": email }).to_string());
            assert_eq!(token_user(&[sent.as_bytes()]).as_deref(), Ok(user));
        }
        // However its name is written, whatever stands around it and whatever
        // claims come with it.
        for payload in [
            r#" {"em\u0061il":"ed@example.com"} "#,
            r#"{"email":"ed@example.com","custom":{"email":"mallory"},"exp":"never"}"#,
        ] {
            let sent = format!(" {} ", token(payload));
            assert_eq!(
                token_user(&[sent.as_bytes()]).as_deref(),
                Ok("ed@example.com"),
                "{payload}"
            );
        }
    }

    #[test]
    fn a_request_without_a_token_or_an_email_is_refused() {
        assert_eq!(token_user(&[]), Err(Denied::NoToken));
        for payload in [SERVICE_TOKEN, "{}", r#"{"email":null}"#] {
            let sent = token(payload);
            assert_eq!(token_user(&[sent.as_bytes()]), Err(Denied::NoEmail));
        }
        // A user header is no token.
        let sent = headers(&[(USER, b"ed@example.com")]);
        let policy = AccessPolicy::CloudflareAccess(AccessLevel::Read);
        assert_eq!(policy.decide(&sent, true), Err(Denied::NoToken));
    }

    #[test]
    fn a_token_that_is_unclear_is_refused() {
        let good = token(USER_TOKEN);
        let twice: [&[u8]; 2] = [good.as_bytes(), good.as_bytes()];
        assert_unreadable(token_user(&twice), TOKEN_HEADER, "the same twice");
        let payload = URL_SAFE_NO_PAD.encode(USER_TOKEN);
        for sent in [
            "".to_string(),
            "   ".to_string(),
            "ed@example.com".to_string(),
            payload.clone(),
            format!("a.{payload}"),
            format!("a.{payload}.b.c"),
            format!(".{payload}.b"),
            format!("a.{payload}."),
            "a..b".to_string(),
            format!("a.{payload}.b\t"),
            format!("a.{payload}.\u{fc}"),
            // No base64url: padding, the other alphabet, a space.
            r"a.e30=.b".to_string(),
            "a.e+/w.b".to_string(),
            "a.e3 0.b".to_string(),
            format!("{}.{payload}.b", "a".repeat(MAX_TOKEN)),
        ] {
            assert_unreadable(token_user(&[sent.as_bytes()]), TOKEN_HEADER, &sent);
        }
        let too_long = format!(r#"{{"email":"{}"}}"#, "a".repeat(MAX_USER + 1));
        for payload in [
            &b""[..],
            b"ed@example.com",
            b"null",
            br#""ed@example.com""#,
            br#"["ed@example.com"]"#,
            br#"{"email":"ed@example.com""#,
            br#"{"email":"ed@example.com"} {}"#,
            br#"{"email":"ed@example.com","email":"ed@example.com"}"#,
            br#"{"email":"ed@example.com","em\u0061il":null}"#,
            b"{\"email\":\"ed@example.com\",\"x\":\"\xff\"}",
            br#"{"email":3}"#,
            br#"{"email":["ed@example.com"]}"#,
            br#"{"email":""}"#,
            br#"{"email":"  "}"#,
            br#"{"email":"ed\nadmin"}"#,
            br#"{"email":"ed\u0000"}"#,
            br#"{"email":"ed\u2028admin"}"#,
            br#"{"email":"ed\u2029admin"}"#,
            too_long.as_bytes(),
        ] {
            let what = String::from_utf8_lossy(payload);
            assert_unreadable(
                token_user(&[token(payload).as_bytes()]),
                TOKEN_HEADER,
                &what,
            );
        }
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
            "This server could not read this request's `Tailscale-App-Capabilities` header, so it \
             has no access."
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
        let has = |level| Access {
            level,
            actor: None,
            offers: None,
        };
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

    /// Reports the thread it is dropped on.
    struct Dropped(std::sync::mpsc::Sender<std::thread::ThreadId>);

    impl Drop for Dropped {
        fn drop(&mut self) {
            let _ = self.0.send(std::thread::current().id());
        }
    }

    impl rdm_host::Extension for Dropped {
        fn manifest(&mut self) -> Result<rdm_host::Manifest, ExtensionError> {
            Ok(crate::test_ext::manifest("dropped"))
        }

        fn call(
            &mut self,
            _: &str,
            _: serde_json::Value,
            _: &mut dyn rdm_host::Host,
        ) -> Result<serde_json::Value, ExtensionError> {
            unreachable!("it has no operation")
        }
    }

    /// Dropping a host can wait for an extension's process to end. This
    /// runtime has one thread, which that wait must not take when a refusal
    /// leaves the host the question was made from to nobody.
    #[tokio::test]
    async fn a_refused_request_s_host_is_dropped_on_a_blocking_thread() {
        let (sender, dropped) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let host = crate::test_ext::host_with(move || {
            let sender = sender.lock().unwrap().clone();
            vec![Box::new(Dropped(sender))]
        });
        // Nothing listens on port 1.
        let headers = vec!["Authorization".parse().unwrap()];
        let timeout = std::time::Duration::from_secs(60);
        let hook = AuthorizationHook::new("http://127.0.0.1:1/", headers, timeout).unwrap();
        let app = crate::router::build_router(AppState {
            host,
            access: AccessPolicy::Hook(hook),
            ..Default::default()
        });
        // Those of the hosts built for the kinds.
        while dropped.try_recv().is_ok() {}

        for (method, path) in [("GET", "/x/dropped"), ("POST", "/ops/note.show")] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("host", "localhost")
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{}"))
                .unwrap();
            let refused = tower::ServiceExt::oneshot(app.clone(), request);
            assert_eq!(refused.await.unwrap().status(), StatusCode::FORBIDDEN);
            let on = dropped.recv_timeout(crate::test_ext::WATCHDOG).unwrap();
            assert_ne!(on, std::thread::current().id(), "{method} {path}");
        }
    }
}
