//! What an extension contributes over HTTP: the routes ([`RouteSpec`]) and
//! static assets ([`AssetSpec`]) its manifest declares.
//!
//! A manifest says what it offers and never where: a [`RoutePattern`] is
//! relative to the mount the embedder gives the extension. A host that
//! serves no HTTP — a command line's — checks the declarations and mounts
//! none of them.
//!
//! The host knows no HTTP library: these types are plain JSON, the same
//! for a built-in extension and an executable one.

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use rdm_kernel::kind::DocRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::manifest::{Manifest, ManifestError, is_kebab_case, is_operation_name};
use crate::schema::Violation;

/// The method a route answers.
///
/// `HEAD` is answered from a path's `GET` route, and `OPTIONS` by no route:
/// answering a preflight would let another site's page send what the
/// server's request-forgery check relies on it being unable to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RouteMethod {
    /// `GET`: a read. Its operation may not mutate.
    Get,
    /// `POST`.
    Post,
    /// `PUT`.
    Put,
    /// `PATCH`.
    Patch,
    /// `DELETE`.
    Delete,
}

impl RouteMethod {
    /// Every method, in declaration order.
    pub const ALL: [RouteMethod; 5] = [
        RouteMethod::Get,
        RouteMethod::Post,
        RouteMethod::Put,
        RouteMethod::Patch,
        RouteMethod::Delete,
    ];

    /// The method's name (`GET`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RouteMethod::Get => "GET",
            RouteMethod::Post => "POST",
            RouteMethod::Put => "PUT",
            RouteMethod::Patch => "PATCH",
            RouteMethod::Delete => "DELETE",
        }
    }

    /// The method named `name`, in upper case; none when no route can
    /// answer it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::http::RouteMethod;
    ///
    /// assert_eq!(RouteMethod::parse("PATCH"), Some(RouteMethod::Patch));
    /// assert_eq!(RouteMethod::parse("OPTIONS"), None);
    /// ```
    #[must_use]
    pub fn parse(name: &str) -> Option<RouteMethod> {
        RouteMethod::ALL
            .into_iter()
            .find(|method| method.as_str() == name)
    }
}

impl fmt::Display for RouteMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One segment of a [`RoutePattern`].
///
/// The order is that of specificity: a literal is more specific than a
/// parameter, and a parameter than a catch-all.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Segment {
    /// The segment itself: letters, digits and `.`, `_`, `~`, `-`.
    Literal(String),
    /// `{name}`: any one segment that is not empty.
    Param(String),
    /// `{*name}`, only as the last: the rest of the path, one segment or
    /// more.
    Rest(String),
}

impl Segment {
    /// How specific the segment is: lower is more.
    fn rank(&self) -> u8 {
        match self {
            Segment::Literal(_) => 0,
            Segment::Param(_) => 1,
            Segment::Rest(_) => 2,
        }
    }
}

/// A path template: `/`-separated segments, each a literal, a parameter
/// (`{task}`) or, at the end, a catch-all (`{*rest}`). `/` alone is the
/// root.
///
/// It keeps the text it was given, well formed or not, so a manifest that
/// declares a malformed one is read and then refused by name
/// ([`Manifest::check`]); a malformed pattern matches nothing.
///
/// # Examples
///
/// ```
/// use rdm_host::http::RoutePattern;
///
/// let pattern = RoutePattern::new("/tasks/{task}");
/// assert!(pattern.problem().is_none());
/// assert_eq!(pattern.params(), ["task"]);
/// assert!(RoutePattern::new("/tasks/{Task}").problem().is_some());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct RoutePattern {
    text: String,
    segments: Result<Vec<Segment>, String>,
}

impl From<String> for RoutePattern {
    fn from(text: String) -> RoutePattern {
        let segments = parse_pattern(&text);
        RoutePattern { text, segments }
    }
}

impl From<&str> for RoutePattern {
    fn from(text: &str) -> RoutePattern {
        RoutePattern::new(text)
    }
}

impl From<RoutePattern> for String {
    fn from(pattern: RoutePattern) -> String {
        pattern.text
    }
}

impl fmt::Display for RoutePattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// The segments of pattern `text`, or why it is malformed.
fn parse_pattern(text: &str) -> Result<Vec<Segment>, String> {
    let Some(rest) = text.strip_prefix('/') else {
        return Err(format!("its path `{text}` does not start with `/`"));
    };
    if rest.is_empty() {
        return Ok(Vec::new());
    }
    let parts: Vec<&str> = rest.split('/').collect();
    let mut segments = Vec::with_capacity(parts.len());
    let mut names: Vec<&str> = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if let Some(name) = part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            let (name, catch_all) = match name.strip_prefix('*') {
                Some(name) => (name, true),
                None => (name, false),
            };
            let named = name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !named {
                return Err(format!(
                    "its path's parameter `{part}` is not named in lowercase letters, digits \
                     and `_` (e.g. `{{task}}`)"
                ));
            }
            if names.contains(&name) {
                return Err(format!("its path names parameter `{name}` twice"));
            }
            names.push(name);
            if catch_all && index + 1 != parts.len() {
                return Err(format!("its path has a segment after catch-all `{part}`"));
            }
            segments.push(if catch_all {
                Segment::Rest(name.to_string())
            } else {
                Segment::Param(name.to_string())
            });
        } else {
            let literal = !part.is_empty()
                && !matches!(*part, "." | "..")
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '-'));
            if !literal {
                return Err(format!(
                    "its path's segment `{part}` is neither a literal of letters, digits, `.`, \
                     `_`, `~` and `-` nor a parameter `{{name}}`"
                ));
            }
            segments.push(Segment::Literal((*part).to_string()));
        }
    }
    Ok(segments)
}

impl RoutePattern {
    /// The pattern written `text`, well formed or not
    /// ([`problem`](Self::problem)).
    #[must_use]
    pub fn new(text: impl Into<String>) -> RoutePattern {
        RoutePattern::from(text.into())
    }

    /// The pattern as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Why the pattern is malformed, if it is.
    #[must_use]
    pub fn problem(&self) -> Option<&str> {
        self.segments.as_ref().err().map(String::as_str)
    }

    /// The pattern's segments: none for the root, or for a malformed one.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        self.segments.as_deref().unwrap_or_default()
    }

    /// The names of its parameters and catch-all, in order.
    #[must_use]
    pub fn params(&self) -> Vec<&str> {
        self.segments()
            .iter()
            .filter_map(|segment| match segment {
                Segment::Literal(_) => None,
                Segment::Param(name) | Segment::Rest(name) => Some(name.as_str()),
            })
            .collect()
    }

    /// The catch-all's name, when it ends in one.
    fn catch_all(&self) -> Option<&str> {
        match self.segments().last() {
            Some(Segment::Rest(name)) => Some(name),
            _ => None,
        }
    }

    /// Whether `other` has this pattern's shape: the same segments, however
    /// their parameters are named. Two such patterns match the same paths.
    #[must_use]
    pub fn same_shape(&self, other: &RoutePattern) -> bool {
        let (Ok(a), Ok(b)) = (&self.segments, &other.segments) else {
            return false;
        };
        a.len() == b.len()
            && a.iter().zip(b).all(|pair| match pair {
                (Segment::Literal(a), Segment::Literal(b)) => a == b,
                (a, b) => a.rank() == b.rank(),
            })
    }

    /// Whether some path matches both this pattern and `other`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::http::RoutePattern;
    ///
    /// let form = RoutePattern::new("/reviews/form");
    /// assert!(form.overlaps(&RoutePattern::new("/reviews/{id}")));
    /// assert!(form.overlaps(&RoutePattern::new("/{*rest}")));
    /// assert!(!form.overlaps(&RoutePattern::new("/tasks/{id}")));
    /// assert!(!form.overlaps(&RoutePattern::new("/reviews")));
    /// ```
    #[must_use]
    pub fn overlaps(&self, other: &RoutePattern) -> bool {
        let (Ok(a), Ok(b)) = (&self.segments, &other.segments) else {
            return false;
        };
        for index in 0.. {
            match (a.get(index), b.get(index)) {
                (None, None) => return true,
                (None, Some(_)) | (Some(_), None) => return false,
                (Some(Segment::Rest(_)), Some(_)) | (Some(_), Some(Segment::Rest(_))) => {
                    return true;
                }
                (Some(Segment::Literal(a)), Some(Segment::Literal(b))) if a != b => return false,
                _ => {}
            }
        }
        true
    }

    /// The values `path`, already [split](split_path), gives this pattern's
    /// parameters, or none when it does not match.
    #[must_use]
    pub fn matches(&self, path: &[String]) -> Option<BTreeMap<String, String>> {
        let segments = self.segments.as_ref().ok()?;
        let mut params = BTreeMap::new();
        for (index, segment) in segments.iter().enumerate() {
            let value = path.get(index)?;
            match segment {
                Segment::Literal(literal) if literal == value => {}
                Segment::Literal(_) => return None,
                Segment::Param(name) => {
                    if value.is_empty() {
                        return None;
                    }
                    params.insert(name.clone(), value.clone());
                }
                Segment::Rest(name) => {
                    if value.is_empty() {
                        return None;
                    }
                    params.insert(name.clone(), path[index..].join("/"));
                    return Some(params);
                }
            }
        }
        (path.len() == segments.len()).then_some(params)
    }

    /// Orders two patterns that match one path, the more specific first:
    /// at the first segment where they differ in kind, a literal comes
    /// before a parameter and a parameter before a catch-all. Equal only
    /// when they have the same shape.
    #[must_use]
    pub fn by_specificity(&self, other: &RoutePattern) -> std::cmp::Ordering {
        let ranks = |pattern: &RoutePattern| -> Vec<u8> {
            pattern.segments().iter().map(Segment::rank).collect()
        };
        ranks(self).cmp(&ranks(other))
    }
}

/// The segments of request path `path`, each percent-decoded after the
/// split, so an encoded `/` never makes a segment of its own.
///
/// # Errors
///
/// The first segment, as given, that does not decode to UTF-8.
///
/// # Examples
///
/// ```
/// use rdm_host::http::split_path;
///
/// assert_eq!(split_path("/tasks/a%2Fb").unwrap(), ["tasks", "a/b"]);
/// assert!(split_path("/tasks/%FF").is_err());
/// ```
pub fn split_path(path: &str) -> Result<Vec<String>, String> {
    let path = path.strip_prefix('/').unwrap_or(path);
    if path.is_empty() {
        return Ok(Vec::new());
    }
    path.split('/')
        .map(|segment| {
            percent_decode_str(segment)
                .decode_utf8()
                .map(std::borrow::Cow::into_owned)
                .map_err(|_| segment.to_string())
        })
        .collect()
}

/// What a `GET` route is the page of, so other pages can link to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PageOf {
    /// The page of one document of the kind named, which its `{project}`
    /// and its other parameters identify: they take the document's id, a
    /// segment each, in order.
    Document(String),
    /// The page showing a location in the project's source code, given as
    /// the query parameter `target`.
    Source,
}

/// The media type of a page.
const HTML: &str = "text/html";

/// The media types a route answers in when it does not say: a page, HAL and
/// JSON.
fn default_produces() -> Vec<String> {
    [HTML, "application/hal+json", "application/json"]
        .map(str::to_string)
        .to_vec()
}

/// One route an extension serves: a method and a path, and the operation
/// that answers it.
///
/// The operation takes the request as its input and returns the response as
/// its output, so a request is an ordinary call.
///
/// # Examples
///
/// ```
/// use rdm_host::http::{PageOf, RouteMethod, RouteSpec};
///
/// let route = RouteSpec::new(
///     RouteMethod::Get,
///     "/projects/{project}/widgets/{widget}",
///     "acme.widget",
/// )
/// .page(PageOf::Document("widget".to_string()));
/// assert_eq!(route.to_string(), "GET /projects/{project}/widgets/{widget}");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSpec {
    /// The method it answers.
    pub method: RouteMethod,
    /// Its path, below the extension's mount.
    pub path: RoutePattern,
    /// The operation that answers it, one of the same manifest's.
    pub op: String,
    /// The media types it answers in, the first the default.
    #[serde(default = "default_produces")]
    pub produces: Vec<String>,
    /// The cookies it reads, and the only ones it may set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cookies: Vec<String>,
    /// Call-context entries taken from the request: the entry's key, to the
    /// top-level string property of a JSON body that gives its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub context: BTreeMap<String, String>,
    /// What it is the page of, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageOf>,
    /// The title of the page it answers with. A server puts the HTML of a
    /// titled `GET` route inside its own layout, and lists the route in its
    /// navigation when it can link to it: when its path has no parameter, or
    /// `{project}` alone, and it is no [`page`](Self::page). An extension
    /// that declares any should require host API `^0.1.11`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl fmt::Display for RouteSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.method, self.path)
    }
}

impl RouteSpec {
    /// A route answering `method` at `path` with operation `op`, in the
    /// default media types.
    #[must_use]
    pub fn new(
        method: RouteMethod,
        path: impl Into<RoutePattern>,
        op: impl Into<String>,
    ) -> RouteSpec {
        RouteSpec {
            method,
            path: path.into(),
            op: op.into(),
            produces: default_produces(),
            cookies: Vec::new(),
            context: BTreeMap::new(),
            page: None,
            title: None,
        }
    }

    /// The route answering in `media_types` only, the first the default.
    #[must_use]
    pub fn produces(mut self, media_types: &[&str]) -> RouteSpec {
        self.produces = media_types.iter().map(ToString::to_string).collect();
        self
    }

    /// The route reading, and allowed to set, one more cookie.
    #[must_use]
    pub fn cookie(mut self, name: impl Into<String>) -> RouteSpec {
        self.cookies.push(name.into());
        self
    }

    /// The route with call-context entry `key` taken from its JSON body's
    /// string property `property`.
    #[must_use]
    pub fn context(mut self, key: impl Into<String>, property: impl Into<String>) -> RouteSpec {
        self.context.insert(key.into(), property.into());
        self
    }

    /// The route as the page of `page`.
    #[must_use]
    pub fn page(mut self, page: PageOf) -> RouteSpec {
        self.page = Some(page);
        self
    }

    /// The route answering with a page titled `title`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::http::{RouteMethod, RouteSpec};
    ///
    /// let board = RouteSpec::new(RouteMethod::Get, "/board", "acme.board").titled("Board");
    /// assert_eq!(board.title.as_deref(), Some("Board"));
    /// ```
    #[must_use]
    pub fn titled(mut self, title: impl Into<String>) -> RouteSpec {
        self.title = Some(title.into());
        self
    }

    /// Whether a server's navigation can link to the route and nothing else
    /// already does.
    fn is_listed(&self) -> bool {
        self.title.is_some()
            && self.page.is_none()
            && self.path.catch_all().is_none()
            && self.path.params().iter().all(|name| *name == "project")
    }

    /// Why the route is not one `manifest` may declare, if it is not,
    /// leaving other routes aside.
    fn problem(&self, manifest: &Manifest) -> Option<String> {
        if let Some(problem) = self.path.problem() {
            return Some(problem.to_string());
        }
        let Some(op) = manifest.operations.iter().find(|op| op.name == self.op) else {
            return Some(format!(
                "its operation `{}` is not one this manifest declares",
                self.op
            ));
        };
        if op.hints.local {
            return Some(format!(
                "its operation `{}` is local: it acts on the machine it runs on, so it is not \
                 served to remote callers",
                self.op
            ));
        }
        if self.method == RouteMethod::Get && op.mutates {
            return Some(format!(
                "its operation `{}` mutates, and a GET route only reads — answer another method",
                self.op
            ));
        }
        if self.produces.is_empty() {
            return Some("it produces no media type".to_string());
        }
        if let Some(bad) = self.produces.iter().find(|given| !is_media_type(given)) {
            return Some(format!(
                "it produces `{bad}`, which is not a media type `type/subtype`"
            ));
        }
        if let Some(bad) = self.cookies.iter().find(|name| !is_token(name)) {
            return Some(format!("its cookie `{bad}` is not a cookie name"));
        }
        for key in self.context.keys() {
            if !is_operation_name(key) {
                return Some(format!(
                    "its context key `{key}` is not `<namespace>.<name>` in lowercase kebab-case"
                ));
            }
            if key.starts_with("repo.") || key.starts_with("adapter.") {
                return Some(format!(
                    "its context key `{key}` is in a namespace only the host sets"
                ));
            }
        }
        if let Some(title) = &self.title {
            if title.trim().is_empty() {
                return Some("its title is blank".to_string());
            }
            if title.chars().any(char::is_control) {
                return Some("its title holds a control character".to_string());
            }
            if self.method != RouteMethod::Get {
                return Some("it has a title, which only a GET route can".to_string());
            }
            if !self.produces.iter().any(|given| given == HTML) {
                return Some(format!(
                    "it has a title, and does not answer in `{HTML}`, which a titled page is"
                ));
            }
        }
        let page = self.page.as_ref()?;
        if self.method != RouteMethod::Get {
            return Some("it is a page, which only a GET route can be".to_string());
        }
        if let Some(name) = self.path.catch_all() {
            return Some(format!(
                "it is a page, and its path ends in catch-all `{{*{name}}}`, which no link can \
                 fill"
            ));
        }
        let params = self.path.params();
        if !params.contains(&"project") {
            return Some("it is a page, and its path has no `{project}` parameter".to_string());
        }
        match page {
            PageOf::Document(kind) if !is_kebab_case(kind) => Some(format!(
                "it is the page of kind `{kind}`, which is not a kind's name"
            )),
            PageOf::Document(_) if params.len() == 1 => Some(
                "it is a document's page, and its path has no parameter for the document".to_string(),
            ),
            PageOf::Source if params.len() > 1 => Some(
                "it is the source page, whose only path parameter may be `{project}`: the location \
                 is the query parameter `target`"
                    .to_string(),
            ),
            _ => None,
        }
    }
}

/// One static file an extension serves, its content in the manifest: a
/// server answers it without calling the extension.
///
/// # Examples
///
/// ```
/// use rdm_host::http::AssetSpec;
///
/// let asset = AssetSpec::text("/app.js", "text/javascript", "let x = 1;").max_age(3600);
/// assert_eq!(asset.content().unwrap(), b"let x = 1;");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSpec {
    /// Its path, below the extension's mount; literal segments only.
    pub path: RoutePattern,
    /// Its media type, parameters allowed (`text/css; charset=utf-8`).
    pub media_type: String,
    /// Its content as text. Exactly one of this and `base64` is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Its content in base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    /// How long a client may use it without asking again, in seconds; absent,
    /// a client asks each time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_age: Option<u32>,
}

impl AssetSpec {
    /// An asset of text.
    #[must_use]
    pub fn text(
        path: impl Into<RoutePattern>,
        media_type: impl Into<String>,
        text: impl Into<String>,
    ) -> AssetSpec {
        AssetSpec {
            path: path.into(),
            media_type: media_type.into(),
            text: Some(text.into()),
            base64: None,
            max_age: None,
        }
    }

    /// An asset of `content`, kept in base64.
    #[must_use]
    pub fn bytes(
        path: impl Into<RoutePattern>,
        media_type: impl Into<String>,
        content: &[u8],
    ) -> AssetSpec {
        AssetSpec {
            path: path.into(),
            media_type: media_type.into(),
            text: None,
            base64: Some(BASE64.encode(content)),
            max_age: None,
        }
    }

    /// The asset, usable for `seconds` without asking again.
    #[must_use]
    pub fn max_age(mut self, seconds: u32) -> AssetSpec {
        self.max_age = Some(seconds);
        self
    }

    /// The asset's bytes.
    ///
    /// # Errors
    ///
    /// Why it has none: neither content or both are given, or its base64
    /// does not decode. An asset of a registered extension has bytes.
    pub fn content(&self) -> Result<Vec<u8>, String> {
        decode_content(self.text.as_deref(), self.base64.as_deref())
    }

    /// Why the asset cannot be declared, if it cannot, leaving other
    /// declarations aside.
    fn problem(&self) -> Option<String> {
        if let Some(problem) = self.path.problem() {
            return Some(problem.to_string());
        }
        if let Some(name) = self.path.params().first() {
            return Some(format!(
                "its path has parameter `{name}`, and an asset's path is literal"
            ));
        }
        if !is_media_type_with_params(&self.media_type) {
            return Some(format!(
                "`{}` is not a media type `type/subtype`",
                self.media_type
            ));
        }
        self.content().err()
    }
}

/// The bytes of a body given as exactly one of `text` and `base64`.
pub(crate) fn decode_content(text: Option<&str>, base64: Option<&str>) -> Result<Vec<u8>, String> {
    match (text, base64) {
        (Some(text), None) => Ok(text.as_bytes().to_vec()),
        (None, Some(encoded)) => BASE64
            .decode(encoded)
            .map_err(|err| format!("its `base64` content does not decode: {err}")),
        _ => Err("its content is not given as exactly one of `text` and `base64`".to_string()),
    }
}

/// Whether `name` is an HTTP token, which a cookie's name is.
fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}

/// Whether `text` is a media type `type/subtype` with no parameter.
fn is_media_type(text: &str) -> bool {
    let named = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "!#$&-^_.+".contains(c))
    };
    text.split_once('/')
        .is_some_and(|(top, sub)| named(top) && named(sub))
}

/// Whether `text` is a media type, parameters allowed, that can be sent as
/// a header.
pub(crate) fn is_media_type_with_params(text: &str) -> bool {
    let essence = text.split(';').next().unwrap_or_default().trim_end();
    is_media_type(essence) && is_visible_ascii(text)
}

/// Whether `text` holds only visible ASCII and spaces, as a header's value
/// must.
pub(crate) fn is_visible_ascii(text: &str) -> bool {
    text.chars().all(|c| matches!(c, ' '..='~'))
}

/// Checks the routes and assets `manifest` declares: each on its own, then
/// that no two of them answer the same request.
pub(crate) fn check(manifest: &Manifest) -> Result<(), ManifestError> {
    for (index, route) in manifest.routes.iter().enumerate() {
        let twin = manifest.routes[..index]
            .iter()
            .find(|other| other.method == route.method && other.path.same_shape(&route.path));
        let why = route
            .problem(manifest)
            .or_else(|| twin.map(|twin| format!("`{twin}` is declared too, for the same paths")));
        if let Some(why) = why {
            return Err(ManifestError::InvalidRoute {
                route: route.to_string(),
                why,
            });
        }
    }
    for (index, asset) in manifest.assets.iter().enumerate() {
        let taken = || {
            let route = manifest.routes.iter().find(|route| {
                route.method == RouteMethod::Get && route.path.same_shape(&asset.path)
            });
            let twin = manifest.assets[..index]
                .iter()
                .any(|other| other.path.same_shape(&asset.path));
            route
                .map(|route| format!("route `{route}` answers its path"))
                .or_else(|| twin.then(|| "another asset has its path".to_string()))
        };
        if let Some(why) = asset.problem().or_else(taken) {
            return Err(ManifestError::InvalidAsset {
                path: asset.path.to_string(),
                why,
            });
        }
    }
    Ok(())
}

/// Everything outside RFC 3986's unreserved set, which a path segment or a
/// query value is percent-encoded over.
const ENCODED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// [`ENCODED`], but for `/`, which a query value may hold as it is.
const ENCODED_PATH: &AsciiSet = &ENCODED.remove(b'/');

/// `text` percent-encoded as one path segment or query value.
///
/// # Examples
///
/// ```
/// use rdm_host::http::encode;
///
/// assert_eq!(encode("a b/c"), "a%20b%2Fc");
/// ```
#[must_use]
pub fn encode(text: &str) -> String {
    utf8_percent_encode(text, ENCODED).to_string()
}

/// The canonical pages of a server's documents, by kind — how one page links
/// a document whoever renders it — and the extensions' own pages a
/// [`navigation`](Self::navigation) lists.
///
/// Built from the routes the mounted extensions declare
/// ([`ExtensionHost::pages`](crate::ExtensionHost::pages)), and part of
/// every [`RouteRequest`].
///
/// # Examples
///
/// ```
/// use rdm_host::http::Pages;
/// use rdm_kernel::kind::DocRef;
///
/// let pages = Pages::fallback("/projects/{project}/docs/{kind}/{id}");
/// assert_eq!(
///     pages.document("rdm", &DocRef::new("task", "fix")),
///     "/projects/rdm/docs/task/fix"
/// );
/// assert_eq!(pages.source("rdm", "src/lib.rs"), None);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pages {
    /// The page contributed for each kind: its whole path template, mount
    /// included.
    #[serde(default)]
    documents: BTreeMap<String, String>,
    /// The page contributed for a source location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    /// The page of a document whose kind has none, over `{project}`,
    /// `{kind}` and `{id}`.
    fallback: String,
    /// The extensions' own pages a navigation lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    navigation: Vec<NavEntry>,
}

/// One extension page a server's navigation lists: a
/// [titled](RouteSpec::title) route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavEntry {
    /// The extension that serves it.
    pub extension: String,
    /// Its title.
    pub title: String,
    /// Its whole path template, mount included; its only parameter, if any,
    /// is `{project}`.
    pub path: String,
}

/// One link of a navigation ([`Pages::navigation`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavLink {
    /// The extension that serves the page.
    pub extension: String,
    /// The page's title.
    pub title: String,
    /// The page's path.
    pub href: String,
}

impl Pages {
    /// No contributed page: every document is at `template`, over
    /// `{project}`, `{kind}` and `{id}`.
    #[must_use]
    pub fn fallback(template: impl Into<String>) -> Pages {
        Pages {
            documents: BTreeMap::new(),
            source: None,
            fallback: template.into(),
            navigation: Vec::new(),
        }
    }

    /// The pages with `path`, mount included, as that of `page`, unless it
    /// has one already.
    #[must_use]
    pub fn page(mut self, page: &PageOf, path: impl Into<String>) -> Pages {
        match page {
            PageOf::Document(kind) => {
                self.documents
                    .entry(kind.clone())
                    .or_insert_with(|| path.into());
            }
            PageOf::Source => {
                self.source.get_or_insert_with(|| path.into());
            }
        }
        self
    }

    /// The pages with `route`, which `extension` serves at `path`, mount
    /// included, listed in the navigation when it is one to list.
    pub(crate) fn listing(mut self, extension: &str, route: &RouteSpec, path: &str) -> Pages {
        if let Some(title) = route.title.as_ref().filter(|_| route.is_listed()) {
            self.navigation.push(NavEntry {
                extension: extension.to_string(),
                title: title.clone(),
                path: path.to_string(),
            });
        }
        self
    }

    /// The extensions' own pages, as links for a page of project `project`,
    /// or of none, in the order the extensions were given: those of no
    /// project, and, where there is one, those of the project.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::http::Pages;
    /// use serde_json::json;
    ///
    /// let pages: Pages = serde_json::from_value(json!({
    ///     "fallback": "/docs/{project}/{kind}/{id}",
    ///     "navigation": [
    ///         { "extension": "acme", "title": "Board", "path": "/x/acme/{project}/board" },
    ///     ],
    /// }))
    /// .unwrap();
    /// assert_eq!(pages.navigation(Some("rdm"))[0].href, "/x/acme/rdm/board");
    /// assert!(pages.navigation(None).is_empty());
    /// ```
    #[must_use]
    pub fn navigation(&self, project: Option<&str>) -> Vec<NavLink> {
        self.navigation
            .iter()
            .filter_map(|entry| {
                let href = if entry.path.contains("{project}") {
                    entry.path.replace("{project}", &encode(project?))
                } else {
                    entry.path.clone()
                };
                Some(NavLink {
                    extension: entry.extension.clone(),
                    title: entry.title.clone(),
                    href,
                })
            })
            .collect()
    }

    /// Whether an extension contributes a page for kind `kind`.
    #[must_use]
    pub fn contributes(&self, kind: &str) -> bool {
        self.documents.contains_key(kind)
    }

    /// The path of document `doc` of project `project`: the page
    /// contributed for its kind, the page's parameters after `{project}`
    /// filled from the segments of the document's id in order; or the
    /// fallback page, when its kind has none or the id has another number
    /// of segments.
    #[must_use]
    pub fn document(&self, project: &str, doc: &DocRef) -> String {
        self.contributed(project, doc)
            .unwrap_or_else(|| self.generic(project, doc))
    }

    /// The path of the history of document `doc` of project `project`: the
    /// commits that changed it, each with its diff. It is a view of the
    /// document's generic page, whatever page is contributed for its kind.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::http::{PageOf, Pages};
    /// use rdm_kernel::kind::DocRef;
    ///
    /// let pages = Pages::fallback("/projects/{project}/docs/{kind}/{id}")
    ///     .page(&PageOf::Document("task".to_string()), "/projects/{project}/tasks/{task}");
    /// assert_eq!(
    ///     pages.history("rdm", &DocRef::new("task", "fix")),
    ///     "/projects/rdm/docs/task/fix?view=history"
    /// );
    /// assert_eq!(
    ///     pages.history("rdm", &DocRef::new("phase", "road/one")),
    ///     "/projects/rdm/docs/phase/road/one?view=history"
    /// );
    /// ```
    #[must_use]
    pub fn history(&self, project: &str, doc: &DocRef) -> String {
        format!("{}?view=history", self.generic(project, doc))
    }

    /// The fallback page of document `doc` of project `project`.
    fn generic(&self, project: &str, doc: &DocRef) -> String {
        let id: Vec<String> = doc.id().split('/').map(encode).collect();
        self.fallback
            .replace("{project}", &encode(project))
            .replace("{kind}", &encode(doc.kind()))
            .replace("{id}", &id.join("/"))
    }

    /// The page contributed for document `doc`, when there is one its id
    /// fits.
    #[must_use]
    pub fn contributed(&self, project: &str, doc: &DocRef) -> Option<String> {
        let pattern = RoutePattern::new(self.documents.get(doc.kind())?.as_str());
        let id: Vec<&str> = doc.id().split('/').collect();
        if pattern.params().len() != id.len() + 1 {
            return None;
        }
        let mut id = id.into_iter();
        let mut path = String::new();
        for segment in pattern.segments() {
            path.push('/');
            match segment {
                Segment::Literal(literal) => path.push_str(literal),
                Segment::Param(name) if name == "project" => path.push_str(&encode(project)),
                Segment::Param(_) | Segment::Rest(_) => path.push_str(&encode(id.next()?)),
            }
        }
        Some(path)
    }

    /// The path of the page showing source location `target` of project
    /// `project`, when an extension contributes one.
    #[must_use]
    pub fn source(&self, project: &str, target: &str) -> Option<String> {
        let path = self.source.as_ref()?;
        Some(format!(
            "{}?target={}",
            path.replace("{project}", &encode(project)),
            utf8_percent_encode(target, ENCODED_PATH)
        ))
    }
}

/// A request's or a response's body: `text` when its bytes are UTF-8, else
/// `base64`; exactly one of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpBody {
    /// Its media type: a request's as its client sent it, none when it sent
    /// none; a response's is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Its content, as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Its content, in base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
}

impl HttpBody {
    /// The body `bytes` make.
    #[must_use]
    pub fn from_bytes(media_type: Option<&str>, bytes: &[u8]) -> HttpBody {
        let (text, base64) = match std::str::from_utf8(bytes) {
            Ok(text) => (Some(text.to_string()), None),
            Err(_) => (None, Some(BASE64.encode(bytes))),
        };
        HttpBody {
            media_type: media_type.map(str::to_string),
            text,
            base64,
        }
    }

    /// Its bytes.
    ///
    /// # Errors
    ///
    /// Why it has none: not exactly one of `text` and `base64` is given, or
    /// the base64 does not decode.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        decode_content(self.text.as_deref(), self.base64.as_deref())
    }
}

/// A request to one of an extension's routes: the input of the route's
/// operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteRequest {
    /// The method (`PATCH`); a `HEAD` is a `GET`.
    pub method: String,
    /// The path as the client sent it, mount included.
    pub path: String,
    /// Where the extension is mounted, which its own links start with;
    /// empty at the root.
    pub mount: String,
    /// The path's parameters, decoded.
    pub params: BTreeMap<String, String>,
    /// The query's pairs, decoded, in order; a repeated name is kept.
    pub query: Vec<(String, String)>,
    /// The media type to answer in: one the route produces.
    pub media_type: String,
    /// The cookies the route declares that the request has, decoded.
    #[serde(default)]
    pub cookies: BTreeMap<String, String>,
    /// The body, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<HttpBody>,
    /// The canonical pages to link documents to.
    pub pages: Pages,
}

/// A cookie a response sets, for the paths below the extension's mount. It
/// is sent on same-site requests only, and no script reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetCookie {
    /// Its name, one the route declares.
    pub name: String,
    /// Its value, any text.
    pub value: String,
    /// How long it is kept, in seconds; absent, until the browser closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_age: Option<u32>,
}

/// The headers a route may set, in lower case. The rest are the server's:
/// a route can grant another site no access, claim nothing about staging,
/// and set a cookie only as a [`SetCookie`].
pub const RESPONSE_HEADERS: [&str; 9] = [
    "cache-control",
    "content-disposition",
    "content-language",
    "etag",
    "last-modified",
    "link",
    "location",
    "retry-after",
    "vary",
];

/// The answer to a [`RouteRequest`]: the output of the route's operation.
///
/// A status of 400 or more discards every write the operation staged, so an
/// error page never lands a change.
///
/// # Examples
///
/// ```
/// use rdm_host::http::RouteResponse;
///
/// let page = RouteResponse::new(200).body("text/html; charset=utf-8", "<p>Hi</p>");
/// assert_eq!(
///     serde_json::to_value(&page).unwrap(),
///     serde_json::json!({
///         "status": 200,
///         "body": { "media_type": "text/html; charset=utf-8", "text": "<p>Hi</p>" },
///     })
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteResponse {
    /// The status, 200 to 599. A 301, 302, 303, 307 or 308 needs a
    /// `location` among the [`headers`](Self::headers).
    pub status: u16,
    /// Headers, each one of [`RESPONSE_HEADERS`] in any case, its value
    /// visible ASCII and spaces.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// The cookies it sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cookies: Vec<SetCookie>,
    /// The body, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<HttpBody>,
}

impl RouteResponse {
    /// An answer of `status`, with no body. For a redirect that is not a
    /// `303` ([`redirect`](Self::redirect)), add its `location`.
    #[must_use]
    pub fn new(status: u16) -> RouteResponse {
        RouteResponse {
            status,
            headers: BTreeMap::new(),
            cookies: Vec::new(),
            body: None,
        }
    }

    /// A `303 See Other` to `location`.
    #[must_use]
    pub fn redirect(location: impl Into<String>) -> RouteResponse {
        RouteResponse::new(303).header("location", location)
    }

    /// The answer with header `name` set to `value`.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> RouteResponse {
        self.headers.insert(name.into(), value.into());
        self
    }

    /// The answer setting one more cookie.
    #[must_use]
    pub fn cookie(mut self, cookie: SetCookie) -> RouteResponse {
        self.cookies.push(cookie);
        self
    }

    /// The answer with body `text` of `media_type`.
    #[must_use]
    pub fn body(mut self, media_type: impl Into<String>, text: impl Into<String>) -> RouteResponse {
        self.body = Some(HttpBody {
            media_type: Some(media_type.into()),
            text: Some(text.into()),
            base64: None,
        });
        self
    }

    /// Every way the answer to a request to `route` cannot be sent.
    pub(crate) fn violations(&self, route: &RouteSpec) -> Vec<Violation> {
        let mut found = Vec::new();
        let mut add = |pointer: String, problem: String| found.push(Violation { pointer, problem });
        if !(200..600).contains(&self.status) {
            add(
                "/status".to_string(),
                format!("{} is not a status from 200 to 599", self.status),
            );
        }
        for (name, value) in &self.headers {
            if !RESPONSE_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
                add(
                    format!("/headers/{name}"),
                    format!(
                        "a route may not set this header, only {}",
                        RESPONSE_HEADERS.join(", ")
                    ),
                );
            } else if !is_visible_ascii(value) {
                add(
                    format!("/headers/{name}"),
                    "a header's value is visible ASCII".to_string(),
                );
            }
        }
        let has = |wanted: &str| {
            self.headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case(wanted))
        };
        if matches!(self.status, 301 | 302 | 303 | 307 | 308) && !has("location") {
            add(
                "/headers/location".to_string(),
                format!("a {} says where it redirects to", self.status),
            );
        }
        for (index, cookie) in self.cookies.iter().enumerate() {
            if !route.cookies.contains(&cookie.name) {
                add(
                    format!("/cookies/{index}"),
                    format!("the route does not declare cookie `{}`", cookie.name),
                );
            }
        }
        if let Some(body) = &self.body {
            match &body.media_type {
                None => add(
                    "/body/media_type".to_string(),
                    "a response's body has a media type".to_string(),
                ),
                Some(given) if !is_media_type_with_params(given) => add(
                    "/body/media_type".to_string(),
                    "it is not a media type `type/subtype`".to_string(),
                ),
                Some(_) => {}
            }
            if let Err(why) = body.bytes() {
                add("/body".to_string(), why);
            }
        }
        found
    }
}

/// The JSON Schema of a body.
fn body_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "description": "The body: exactly one of `text` and `base64`.",
        "properties": {
            "media_type": { "type": ["string", "null"] },
            "text": { "type": ["string", "null"] },
            "base64": { "type": ["string", "null"] },
        },
        "additionalProperties": false,
    })
}

/// The JSON Schema of [`Pages`].
pub(crate) fn pages_schema() -> Value {
    json!({
        "type": "object",
        "description": "The canonical page of each kind of document, and the extensions' own \
                        pages.",
        "properties": {
            "documents": { "type": "object", "additionalProperties": { "type": "string" } },
            "source": { "type": ["string", "null"] },
            "fallback": { "type": "string" },
            "navigation": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "extension": { "type": "string" },
                        "title": { "type": "string" },
                        "path": { "type": "string" },
                    },
                    "required": ["extension", "title", "path"],
                },
            },
        },
        "required": ["fallback"],
    })
}

/// The JSON Schema of a [`RouteRequest`]: the input schema of an operation
/// that answers a route. An extension may declare a tighter one.
#[must_use]
pub fn request_schema() -> Value {
    let strings = json!({ "type": "object", "additionalProperties": { "type": "string" } });
    json!({
        "type": "object",
        "description": "An HTTP request to one of the extension's routes.",
        "properties": {
            "method": { "type": "string" },
            "path": { "type": "string" },
            "mount": { "type": "string" },
            "params": strings,
            "query": {
                "type": "array",
                "items": { "type": "array", "items": { "type": "string" }, "minItems": 2 },
            },
            "media_type": { "type": "string" },
            "cookies": strings,
            "body": body_schema(),
            "pages": pages_schema(),
        },
        "required": ["method", "path", "mount", "params", "query", "media_type", "pages"],
    })
}

/// The JSON Schema of a [`RouteResponse`]: the output schema of an operation
/// that answers a route. The host checks the response itself as well,
/// whatever schema the operation declares.
#[must_use]
pub fn response_schema() -> Value {
    json!({
        "type": "object",
        "description": "The HTTP response.",
        "properties": {
            "status": { "type": "integer" },
            "headers": { "type": "object", "additionalProperties": { "type": "string" } },
            "cookies": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "value": { "type": "string" },
                        "max_age": { "type": ["integer", "null"] },
                    },
                    "required": ["name", "value"],
                    "additionalProperties": false,
                },
            },
            "body": body_schema(),
        },
        "required": ["status"],
        "additionalProperties": false,
    })
}

/// Where an adapter serves the extensions' routes and assets: its own paths,
/// which no extension may answer, and each extension's mount.
///
/// An extension is mounted at `<prefix>/<its name>` unless
/// [`mount`](Self::mount) says otherwise. Paths belong to whoever claims
/// them first: the adapter its reserved ones, then the extensions in the
/// order they were given. An extension declaring a path that could also be
/// someone else's is refused whole
/// ([`RefusalReason::RouteConflict`](crate::RefusalReason::RouteConflict)).
#[derive(Debug, Clone)]
pub struct HttpMounts {
    reserved: Vec<RoutePattern>,
    explicit: BTreeMap<String, String>,
    prefix: String,
    fallback: String,
}

impl HttpMounts {
    /// Every extension below `prefix` (`/x`), and a document with no
    /// contributed page at `document_page`, a template over `{project}`,
    /// `{kind}` and `{id}`.
    #[must_use]
    pub fn new(prefix: impl Into<String>, document_page: impl Into<String>) -> HttpMounts {
        HttpMounts {
            reserved: Vec::new(),
            explicit: BTreeMap::new(),
            prefix: prefix.into(),
            fallback: document_page.into(),
        }
    }

    /// Keeps the paths `pattern` matches for the adapter.
    #[must_use]
    pub fn reserve(mut self, pattern: impl Into<RoutePattern>) -> HttpMounts {
        self.reserved.push(pattern.into());
        self
    }

    /// Mounts extension `extension` at `at` (`/` for the root).
    #[must_use]
    pub fn mount(mut self, extension: impl Into<String>, at: impl Into<String>) -> HttpMounts {
        self.explicit.insert(extension.into(), at.into());
        self
    }

    /// The mount of `extension`, empty at the root.
    pub(crate) fn mount_of(&self, extension: &str) -> String {
        match self.explicit.get(extension) {
            Some(at) => at.trim_end_matches('/').to_string(),
            None => format!("{}/{extension}", self.prefix),
        }
    }

    /// Whether the adapter keeps some path `pattern` of `extension` matches:
    /// a reserved one, or, for an extension mounted explicitly, one below
    /// the prefix.
    pub(crate) fn keeps(&self, extension: &str, pattern: &RoutePattern) -> bool {
        self.reserved.iter().any(|kept| kept.overlaps(pattern))
            || (self.explicit.contains_key(extension)
                && RoutePattern::new(format!("{}/{{*rest}}", self.prefix)).overlaps(pattern))
    }

    /// The pages of a host with no contribution.
    pub(crate) fn pages(&self) -> Pages {
        Pages::fallback(self.fallback.clone())
    }
}

/// `path`, declared by an extension mounted at `mount`, as a whole path.
pub(crate) fn mounted(mount: &str, path: &RoutePattern) -> RoutePattern {
    match (mount, path.as_str()) {
        ("", path) => RoutePattern::new(path),
        (mount, "/") => RoutePattern::new(mount),
        (mount, path) => RoutePattern::new(format!("{mount}{path}")),
    }
}

/// What a request's method and path name on a host that mounts routes:
/// [`ExtensionHost::resolve`](crate::ExtensionHost::resolve).
#[derive(Debug, Clone, PartialEq)]
pub enum Resolved<'h> {
    /// A route.
    Route {
        /// The extension that declares it.
        extension: &'h str,
        /// Its declaration.
        route: &'h RouteSpec,
        /// The path's parameters, decoded.
        params: BTreeMap<String, String>,
        /// Where the extension is mounted, empty at the root.
        mount: &'h str,
    },
    /// An asset.
    Asset(&'h AssetSpec),
    /// The path is served, by other methods: those it answers, `HEAD`
    /// included where `GET` is.
    MethodNotAllowed(Vec<&'static str>),
    /// Nothing is served at the path.
    NotFound,
    /// The path is not one: a segment of it, given here, does not decode to
    /// UTF-8.
    Malformed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(pattern: &str, path: &str) -> Option<Vec<(String, String)>> {
        RoutePattern::new(pattern)
            .matches(&split_path(path).unwrap())
            .map(|params| params.into_iter().collect())
    }

    fn pairs(given: &[(&str, &str)]) -> Option<Vec<(String, String)>> {
        Some(
            given
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        )
    }

    #[test]
    fn encoding_keeps_the_unreserved_characters_only() {
        for kept in ["bug", "ui-work", "v1.2_alpha~beta", "AZaz09"] {
            assert_eq!(encode(kept), kept);
        }
        for (text, encoded) in [
            ("a b", "a%20b"),
            ("a&b", "a%26b"),
            ("a/b", "a%2Fb"),
            ("a+b=c?d#e%f", "a%2Bb%3Dc%3Fd%23e%25f"),
            ("caf\u{e9}", "caf%C3%A9"),
        ] {
            assert_eq!(encode(text), encoded);
        }
    }

    #[test]
    fn a_pattern_parses_into_its_segments() {
        assert_eq!(RoutePattern::new("/").segments(), []);
        assert_eq!(
            RoutePattern::new("/a.b/{c_1}/{*d}").segments(),
            [
                Segment::Literal("a.b".to_string()),
                Segment::Param("c_1".to_string()),
                Segment::Rest("d".to_string()),
            ]
        );
        assert_eq!(RoutePattern::new("/a/{c}/{*d}").params(), ["c", "d"]);
        // A malformed one keeps its text and matches nothing.
        let bad = RoutePattern::new("a");
        assert_eq!(bad.as_str(), "a");
        assert!(bad.problem().is_some());
        assert_eq!(bad.matches(&["a".to_string()]), None);
        assert!(!bad.overlaps(&bad) && !bad.same_shape(&bad));
    }

    #[test]
    fn a_path_matches_segment_by_segment() {
        assert_eq!(matched("/", "/"), pairs(&[]));
        assert_eq!(matched("/", "/a"), None);
        assert_eq!(matched("/a", "/a"), pairs(&[]));
        assert_eq!(matched("/a", "/a/"), None, "a trailing slash is a segment");
        assert_eq!(matched("/a/{b}", "/a/x"), pairs(&[("b", "x")]));
        assert_eq!(matched("/a/{b}", "/a/"), None, "a parameter is not empty");
        assert_eq!(matched("/a/{b}", "/a/x/y"), None);
        assert_eq!(matched("/a/{*b}", "/a/x/y"), pairs(&[("b", "x/y")]));
        assert_eq!(matched("/a/{*b}", "/a"), None);
        assert_eq!(matched("/a/{*b}", "/a/"), None);
    }

    #[test]
    fn a_path_is_split_before_it_is_decoded() {
        assert_eq!(
            matched("/a/{b}", "/a/x%2Fy%20z"),
            pairs(&[("b", "x/y z")]),
            "an encoded slash stays in its segment"
        );
        assert_eq!(matched("/a/{b}/{c}", "/a/x%2Fy"), None);
        assert_eq!(split_path("/a/%FF"), Err("%FF".to_string()));
    }

    #[test]
    fn patterns_of_one_shape_differ_only_in_names() {
        let same = |a: &str, b: &str| RoutePattern::new(a).same_shape(&RoutePattern::new(b));
        assert!(same("/a/{b}", "/a/{c}"));
        assert!(same("/a/{*b}", "/a/{*c}"));
        assert!(!same("/a/{b}", "/a/{*b}"));
        assert!(!same("/a/{b}", "/a/b"));
        assert!(!same("/a", "/a/{b}"));
    }

    #[test]
    fn patterns_overlap_when_a_path_matches_both() {
        let overlap = |a: &str, b: &str| {
            let (a, b) = (RoutePattern::new(a), RoutePattern::new(b));
            assert_eq!(a.overlaps(&b), b.overlaps(&a), "{a} {b}");
            a.overlaps(&b)
        };
        for (a, b) in [
            ("/", "/"),
            ("/a/{b}", "/a/c"),
            ("/{a}/c", "/b/{d}"),
            ("/a/{*b}", "/a/c/d/e"),
            ("/a/{*b}", "/{x}/{*y}"),
            ("/{*a}", "/x"),
        ] {
            assert!(overlap(a, b), "{a} {b}");
        }
        for (a, b) in [
            ("/", "/a"),
            ("/", "/{*a}"),
            ("/a/{*b}", "/a"),
            ("/a/{b}", "/a/b/c"),
            ("/a/{b}/x", "/a/{b}/y"),
        ] {
            assert!(!overlap(a, b), "{a} {b}");
        }
    }

    #[test]
    fn the_most_specific_pattern_sorts_first() {
        let mut patterns = ["/{*r}", "/a/{*r}", "/{p}/b", "/a/{p}", "/a/b"]
            .map(RoutePattern::new)
            .to_vec();
        patterns.sort_by(RoutePattern::by_specificity);
        let order: Vec<&str> = patterns.iter().map(RoutePattern::as_str).collect();
        assert_eq!(order, ["/a/b", "/a/{p}", "/a/{*r}", "/{p}/b", "/{*r}"]);
    }
}
