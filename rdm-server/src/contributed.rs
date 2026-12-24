//! Serves the routes and assets the host's extensions declare: the handler
//! of every path the server does not route itself.
//!
//! A host is built per request, and a trusted executable's manifest can
//! change while the server runs, so the path is resolved on the request's
//! own host ([`ExtensionHost::resolve`]) and never added to the axum
//! router. When an authorization hook was asked about the request first, that
//! is the host the question was made from ([`BuiltHost`]).
//!
//! - A **route** runs as one top-level call of its operation
//!   ([`Session::serve_route`]): one changeset, one `validate`, one commit.
//!   The call gets the request's [`Access`], the workspace of the project
//!   the path's `{project}` parameter — else the query's `project` — names,
//!   and the context entries the route takes from its JSON body. Its
//!   operation, and every one that calls, is held to the policy of `/ops`
//!   ([`crate::handlers::ops`]). A response of status 400 or more has
//!   written nothing, and an operation's failure is problem details, or the
//!   HTML error page when the request asked for HTML. A request whose
//!   `Content-Type` cannot be told — unreadable, or sent twice — is 400,
//!   never one passed on as having none.
//! - A route with a **title** is a page of its extension's own: its HTML is
//!   put in the layout of the other pages ([`in_layout`]), by a second
//!   top-level call, so the extension is free to fill a slot on it too.
//! - A `GET` answered in HTML makes a **page**, so its calls, the layout's
//!   too, are told which files the server has staged and not committed
//!   ([`Session::note_uncommitted`]), and how far the plan repo is from its
//!   remote when requests may sync ([`Session::note_sync`]), read once before
//!   the route runs. No other request pays for that.
//! - An **asset** is answered from the manifest, with a strong `ETag`.
//! - `HEAD` is the `GET` without its body. A path answered by other methods
//!   only is 405 with `Allow`, which is also what `OPTIONS` gets: the server
//!   answers no CORS preflight.
//!
//! The router's layers — the request-forgery check and [`crate::access`]
//! among them — stand in front of it as in front of every handler. A write a
//! route's operation may not make is refused by the host, whatever the route's
//! method and its operation's declaration say.
//!
//! [`ExtensionHost::resolve`]: rdm_host::ExtensionHost::resolve

use std::collections::BTreeMap;

use askama::Template;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use percent_encoding::percent_decode_str;
use rdm_host::adapter::AccessLevel;
use rdm_host::ui::{LayoutAnswer, LayoutRequest};
use rdm_host::{
    AssetSpec, ExtensionHost, HttpBody, Resolved, RouteMethod, RouteRequest, RouteResponse,
    RouteSpec, SetCookie, http,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::access::Access;
use crate::content_type::{self, ResponseFormat, negotiate};
use crate::error::problem_response;
use crate::hook::Question;
use crate::host::{BuiltHost, RequestCall, Session, home};
use crate::problem::ProblemDetail;
use crate::router::OpMutates;
use crate::state::AppState;
use crate::templates::ExtensionPage;

/// Where an error page links home when no host was built for its request: a
/// page every server has.
const OPS: &str = "/ops";

/// Serves `request` with what the host's extensions declare at its path, as
/// the [module](self) says; 404 when nothing is.
pub(crate) async fn serve(
    State(state): State<AppState>,
    access: Access,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let head = parts.method == Method::HEAD;
    let format = format_of(negotiate(
        &parts.headers,
        &["text/html", "application/hal+json", "application/json"],
    ));
    // The extractor's limit is the one every other handler's body has.
    let body = match Bytes::from_request(Request::from_parts(parts.clone(), body), &()).await {
        Ok(body) => body,
        Err(rejection) => {
            let status = rejection.status();
            return unwritten(problem(status, rejection.body_text(), format, OPS));
        }
    };
    let answered =
        tokio::task::spawn_blocking(move || answer(&state, access, &parts, &body, format)).await;
    let mut response = answered.unwrap_or_else(|err| {
        unwritten(problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the call failed: {err}"),
            format,
            OPS,
        ))
    });
    if head {
        let body = std::mem::replace(response.body_mut(), Body::empty());
        if let Some(length) = http_body_length(&body) {
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
        }
    }
    response
}

/// What an authorization hook is asked about a request for `path` that no
/// route of the server's own answers: the level of the operation that serves
/// it on `host`, and, when that makes a [page](makes_page), what else the page
/// could offer. Anything but a route is a read of nothing.
pub(crate) fn question(
    state: &AppState,
    host: &ExtensionHost<'_>,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> (Question, Vec<AccessLevel>) {
    let Resolved::Route { route, .. } = host.resolve(method.as_str(), path) else {
        return (Question::read(), Vec::new());
    };
    let mutates = host.operation(&route.op).is_none_or(|(_, op)| op.mutates);
    let question = Question {
        level: state.operation_level(mutates),
        operation: Some(route.op.clone()),
    };
    let mut offers = Vec::new();
    if makes_page(route, media_type(route, headers)) {
        if host.operation("repo.commit").is_some() {
            offers.push(AccessLevel::Commit);
        }
        if state.sync.is_some() && host.operation("remote.fetch").is_some() {
            offers.push(AccessLevel::Sync);
        }
    }
    (question, offers)
}

/// The media type `route` answers a request with `headers` in.
fn media_type<'r>(route: &'r RouteSpec, headers: &HeaderMap) -> &'r str {
    let produces: Vec<&str> = route.produces.iter().map(String::as_str).collect();
    negotiate(headers, &produces)
}

/// Whether `route`, answering in `media_type`, makes a page.
fn makes_page(route: &RouteSpec, media_type: &str) -> bool {
    route.method == RouteMethod::Get && media_type == "text/html"
}

/// How long `body` is, when it is known.
fn http_body_length(body: &Body) -> Option<u64> {
    axum::body::HttpBody::size_hint(body).exact()
}

/// The answer to the request of `parts` and `body`, on the calling thread;
/// `format` is that of a refusal no route has negotiated for.
fn answer(
    state: &AppState,
    access: Access,
    parts: &Parts,
    body: &Bytes,
    format: ResponseFormat,
) -> Response {
    let built = parts
        .extensions
        .get::<BuiltHost>()
        .and_then(BuiltHost::take);
    let host = built.unwrap_or_else(|| state.host());
    let home = home(&host);
    let path = parts.uri.path();
    let (extension, route, params, mount) = match host.resolve(parts.method.as_str(), path) {
        Resolved::Route {
            extension,
            route,
            params,
            mount,
        } => (
            extension.to_string(),
            route.clone(),
            params,
            mount.to_string(),
        ),
        Resolved::Asset(asset) => return unwritten(asset_response(asset, &parts.headers)),
        Resolved::MethodNotAllowed(allowed) => {
            let allowed = allowed.join(", ");
            let mut response = problem(
                StatusCode::METHOD_NOT_ALLOWED,
                format!("`{path}` answers {allowed}, not {}", parts.method),
                format,
                home,
            );
            if let Ok(value) = HeaderValue::from_str(&allowed) {
                response.headers_mut().insert(header::ALLOW, value);
            }
            return unwritten(response);
        }
        Resolved::NotFound => {
            let detail = format!("nothing is served at `{path}`");
            return unwritten(problem(StatusCode::NOT_FOUND, detail, format, home));
        }
        Resolved::Malformed(segment) => {
            let detail = format!("the path's segment `{segment}` is not percent-encoded UTF-8");
            return unwritten(problem(StatusCode::BAD_REQUEST, detail, format, home));
        }
    };
    let media_type = media_type(&route, &parts.headers);
    let format = format_of(media_type);
    let query = match query_pairs(&parts.uri) {
        Ok(query) => query,
        Err(why) => return unwritten(problem(StatusCode::BAD_REQUEST, why, format, home)),
    };
    let content_type = match content_type::sent(&parts.headers) {
        Ok(content_type) => content_type,
        Err(why) => {
            return unwritten(problem(
                StatusCode::BAD_REQUEST,
                why.to_string(),
                format,
                home,
            ));
        }
    };
    let project = params.get("project").or_else(|| {
        let named = query.iter().find(|(name, _)| name == "project");
        named.map(|(_, project)| project)
    });
    let project = project.cloned();
    let call = RequestCall {
        project: project.clone(),
        access,
        entries: context_entries(&route, content_type, body),
    };
    let request = RouteRequest {
        method: route.method.as_str().to_string(),
        path: path.to_string(),
        mount: mount.clone(),
        params,
        query,
        media_type: media_type.to_string(),
        cookies: cookies(&parts.headers, &route.cookies),
        body: (!body.is_empty()).then(|| HttpBody::from_bytes(content_type, body)),
        pages: host.pages().clone(),
    };
    let mut session = Session::over(state, host, call);
    if makes_page(&route, media_type) {
        session.note_uncommitted();
        session.note_sync();
    }
    match session.serve_route(&route, &request) {
        Ok(outcome) => {
            if outcome.wrote {
                state.post_mutate();
            }
            let mut answer = outcome.response;
            if let Some(title) = route.title
                && let Some(content) = html_of(&answer)
            {
                let page = LayoutRequest {
                    title,
                    extension,
                    content,
                    path: request.path,
                    project,
                    pages: request.pages,
                };
                let html = in_layout(&mut session, state.host.layout_op(), page, home);
                put_html(&mut answer, html);
            }
            let mut response = route_response(answer, &mount);
            response.extensions_mut().insert(OpMutates(outcome.wrote));
            response
        }
        Err(err) => unwritten(problem_response(ProblemDetail::from(&err), format, home)),
    }
}

/// `response`, marked as one that wrote nothing.
fn unwritten(mut response: Response) -> Response {
    response.extensions_mut().insert(OpMutates(false));
    response
}

/// The format of an error answering a request for `media_type`.
fn format_of(media_type: &str) -> ResponseFormat {
    if media_type == "text/html" {
        ResponseFormat::Html
    } else {
        ResponseFormat::HalJson
    }
}

/// A refusal of `status` carrying `detail`, in `format`; its page links home
/// to `home`.
fn problem(
    status: StatusCode,
    detail: String,
    format: ResponseFormat,
    home: &'static str,
) -> Response {
    let detail = ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: status.canonical_reason().unwrap_or("Error").to_string(),
        status: status.as_u16(),
        detail: Some(detail),
        instance: None,
    };
    problem_response(detail, format, home)
}

/// The pairs of `uri`'s query, decoded, in order.
fn query_pairs(uri: &Uri) -> Result<Vec<(String, String)>, String> {
    Query::try_from_uri(uri)
        .map(|Query(pairs)| pairs)
        .map_err(|rejection| rejection.body_text())
}

/// The first of each of the `declared` cookies `headers` hold, decoded; one
/// that is not percent-encoded UTF-8 is absent, whatever follows it.
fn cookies(headers: &HeaderMap, declared: &[String]) -> BTreeMap<String, String> {
    let mut first: BTreeMap<&str, &str> = BTreeMap::new();
    let pairs = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='));
    for (name, value) in pairs {
        if declared.iter().any(|known| known == name) {
            first.entry(name).or_insert(value);
        }
    }
    first
        .into_iter()
        .filter_map(|(name, value)| {
            let value = percent_decode_str(value).decode_utf8().ok()?;
            Some((name.to_string(), value.into_owned()))
        })
        .collect()
}

/// The context entries `route` takes from a JSON body: the string
/// properties it names.
fn context_entries(
    route: &RouteSpec,
    content_type: Option<&str>,
    body: &Bytes,
) -> Vec<(String, Value)> {
    if route.context.is_empty() || !content_type.is_some_and(content_type::is_json) {
        return Vec::new();
    }
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    route
        .context
        .iter()
        .filter_map(|(key, property)| Some((key.clone(), json!(body.get(property)?.as_str()?))))
        .collect()
}

/// The HTML `answer` shows, when it is a page to put in a layout: no
/// redirect, and `text/html` in UTF-8.
fn html_of(answer: &RouteResponse) -> Option<String> {
    let body = answer.body.as_ref()?;
    let media_type = body.media_type.as_deref()?;
    let essence = media_type.split(';').next().unwrap_or_default().trim();
    if (300..400).contains(&answer.status) || !essence.eq_ignore_ascii_case("text/html") {
        return None;
    }
    String::from_utf8(body.bytes().ok()?).ok()
}

/// The whole document of `page`: in the layout operation `layout` answers
/// with, else — there is none, or it failed, which is a `WARN:` line — in a
/// frame of the server's own that links home to `home`.
fn in_layout(
    session: &mut Session,
    layout: Option<&str>,
    page: LayoutRequest,
    home: &'static str,
) -> String {
    if let Some(op) = layout {
        let answered = session
            .call(op, json!(page))
            .map_err(|err| err.message)
            .and_then(|outcome| {
                serde_json::from_value(outcome.output).map_err(|err| err.to_string())
            });
        match answered {
            Ok(LayoutAnswer { html }) => return html,
            Err(why) => eprintln!("WARN: {op} did not lay out `{}`: {why}", page.path),
        }
    }
    let LayoutRequest {
        title,
        extension,
        content,
        ..
    } = page;
    let framed = ExtensionPage {
        home,
        title,
        extension,
        content,
    };
    // Rendering to a string fails only when a value's `Display` does.
    framed.render().unwrap_or(framed.content)
}

/// Makes `html` what `answer` shows, without the validators of what it
/// showed: the rest of the page changes on its own.
fn put_html(answer: &mut RouteResponse, html: String) {
    answer.body = Some(HttpBody {
        media_type: Some("text/html; charset=utf-8".to_string()),
        text: Some(html),
        base64: None,
    });
    answer.headers.retain(|name, _| {
        !["etag", "last-modified"]
            .iter()
            .any(|validator| name.eq_ignore_ascii_case(validator))
    });
}

/// The HTTP response of `answer`, which the host has checked, from an
/// extension mounted at `mount`.
fn route_response(answer: RouteResponse, mount: &str) -> Response {
    let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = answer.body.unwrap_or_default();
    let content = body.bytes().unwrap_or_default();
    let mut response = (status, content).into_response();
    let headers = response.headers_mut();
    headers.remove(header::CONTENT_TYPE);
    let given = answer
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value));
    let typed = body.media_type.iter().map(|value| ("content-type", value));
    for (name, value) in given.chain(typed) {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(name, value);
        }
    }
    for cookie in &answer.cookies {
        if let Ok(value) = HeaderValue::from_str(&set_cookie(cookie, mount)) {
            headers.append(header::SET_COOKIE, value);
        }
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// The `Set-Cookie` value of `cookie`, for the paths below `mount`.
fn set_cookie(cookie: &SetCookie, mount: &str) -> String {
    let path = if mount.is_empty() { "/" } else { mount };
    let max_age = cookie
        .max_age
        .map(|seconds| format!("; Max-Age={seconds}"))
        .unwrap_or_default();
    format!(
        "{}={}; Path={path}{max_age}; SameSite=Lax; HttpOnly",
        cookie.name,
        http::encode(&cookie.value)
    )
}

/// `asset`, or 304 when the request's `If-None-Match` names what it is now.
fn asset_response(asset: &AssetSpec, headers: &HeaderMap) -> Response {
    let content = asset.content().unwrap_or_default();
    let digest = Sha256::digest(&content);
    let tag: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let tag = format!("\"{tag}\"");
    let caching = match asset.max_age {
        Some(seconds) => format!("public, max-age={seconds}"),
        None => "no-cache".to_string(),
    };
    let unchanged = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|given| given.trim().trim_start_matches("W/"))
        .any(|given| given == "*" || given == tag);
    let kept = [(header::ETAG, tag), (header::CACHE_CONTROL, caching)];
    if unchanged {
        return (StatusCode::NOT_MODIFIED, kept).into_response();
    }
    let typed = [
        (header::CONTENT_TYPE, asset.media_type.clone()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
    ];
    (kept, typed, content).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value of cookie `rdm_author` in the `Cookie` headers `sent`.
    fn author(sent: &[&str]) -> Option<String> {
        let mut headers = HeaderMap::new();
        for value in sent {
            headers.append(header::COOKIE, value.parse().unwrap());
        }
        cookies(&headers, &["rdm_author".to_string()]).remove("rdm_author")
    }

    #[test]
    fn a_cookie_s_first_pair_wins_and_is_decoded() {
        for (sent, value) in [
            (vec![], None),
            (vec!["other=x"], None),
            (
                vec!["rdm_author=first; other=x; rdm_author=second"],
                Some("first"),
            ),
            (vec!["rdm_author=one", "rdm_author=two"], Some("one")),
            (
                vec!["rdm_author=Ed%20Paget%20%F0%9F%8E%89"],
                Some("Ed Paget \u{1F389}"),
            ),
            // `+` is no space in a cookie.
            (vec!["rdm_author=+"], Some("+")),
            // No value, rather than a mangled one or a later pair's.
            (vec!["rdm_author=%ff%fe; rdm_author=second"], None),
        ] {
            assert_eq!(author(&sent).as_deref(), value, "{sent:?}");
        }
    }
}
