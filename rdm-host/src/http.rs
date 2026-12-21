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
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};

use crate::manifest::{Manifest, ManifestError, is_kebab_case, is_operation_name};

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

/// The media types a route answers in when it does not say: a page, HAL and
/// JSON.
fn default_produces() -> Vec<String> {
    ["text/html", "application/hal+json", "application/json"]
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
