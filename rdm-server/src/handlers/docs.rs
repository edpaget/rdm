//! Generic document routes: every kind the server's host registers, read
//! through the kernel's `doc.list`, `doc.get`, `doc.history` and `edge.list`
//! operations.
//!
//! - `GET /projects/{project}/docs` — the registered kinds, each linking
//!   its collection ([`docs_index`]).
//! - `GET /projects/{project}/docs/{kind}` — a kind's documents
//!   ([`list_docs`]).
//! - `GET /projects/{project}/docs/{kind}/{*id}` — one document
//!   ([`get_doc`]); the id may hold slashes, as a phase's
//!   `<roadmap>/<stem>` does. `?at=<revision>` reads it as it was then, and
//!   `?view=history` lists the commits that changed it, each with its diff,
//!   a page at a time (`&before=<sha>` is the next). The view is a query, not
//!   a path, because `<id>/history` is itself the id of a phase named
//!   `history`.
//!
//! Each answers in JSON (the operation's output as it is), HAL (that, with
//! `_links`) and HTML ([`Representation`]). An unregistered kind, or a
//! document that does not exist, is 404 problem details.
//!
//! A link to another document, or to a source location, goes to the page an
//! extension contributes for it ([`Pages`]): the `web` extension's page of a
//! task, say. A document without one is linked at its page here, and a
//! source location without one not at all. A document with a contributed page
//! names it as its canonical one (`_links.canonical`); `self`, the
//! collections and what they list stay here.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use rdm_html::links::resolve_text;
use rdm_kernel::Timestamp;
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::link::Link;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::access::Access;
use crate::content_type::Representation;
use crate::error::problem_detail_into_response;
use crate::host::{DOCS_PAGE, RequestCall, Session, home};
use crate::problem::ProblemDetail;
use crate::state::AppState;
use crate::templates::{
    DiffRun, DocDetailPage, DocEntryView, DocHistoryPage, DocLinkView, DocListPage, DocsIndexPage,
    RevisionView,
};
use rdm_host::http::encode;
use rdm_host::{ErrorClass, ExtensionError, Pages};
use rdm_html::hal::{HalLink, HalResource};

/// The query a document read takes.
#[derive(Debug, Default, Deserialize)]
pub struct DocQuery {
    /// The revision to read the document at; now when absent.
    pub at: Option<String>,
    /// `history` for the document's history instead of the document.
    pub view: Option<String>,
    /// With `view=history`, the commit to list the older ones of; the newest
    /// are listed when absent.
    pub before: Option<String>,
}

/// A 404 problem details carrying `detail`.
fn not_found(detail: String) -> Response {
    problem_detail_into_response(ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Not Found".to_string(),
        status: StatusCode::NOT_FOUND.as_u16(),
        detail: Some(detail),
        instance: None,
    })
}

/// The 400 for a query the route does not take, for the reason `detail`.
fn invalid_query(detail: &str) -> Response {
    problem_detail_into_response(ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Bad Request".to_string(),
        status: StatusCode::BAD_REQUEST.as_u16(),
        detail: Some(detail.to_string()),
        instance: None,
    })
}

/// The 404 for a kind `kinds` does not register.
fn unknown_kind(kinds: &KindRegistry, kind: &str) -> Response {
    let known: Vec<&str> = kinds.kinds().map(|kind| kind.name()).collect();
    not_found(format!(
        "no kind of document named `{kind}` is registered — expected one of: {}",
        known.join(", ")
    ))
}

/// `body` as `content_type`.
fn typed(content_type: &'static str, body: String) -> Response {
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

/// `value` as `application/json`.
fn json_body(value: &impl Serialize) -> Response {
    typed(
        "application/json",
        serde_json::to_string(value).unwrap_or_default(),
    )
}

/// `value` as `application/hal+json`.
fn hal_body(value: &impl Serialize) -> Response {
    typed(
        "application/hal+json",
        serde_json::to_string(value).unwrap_or_default(),
    )
}

/// `page` rendered as `text/html`.
fn html_body(page: &impl Template) -> Response {
    typed(
        "text/html; charset=utf-8",
        page.render().expect("template rendering cannot fail"),
    )
}

/// The error's problem details.
fn failed(err: &ExtensionError) -> Response {
    problem_detail_into_response(ProblemDetail::from(err))
}

/// Runs `f` over one session of `access` for a read of `project`, answering what it
/// returns, or the error's problem details.
async fn read<T: Send + 'static>(
    state: &AppState,
    access: Access,
    project: &str,
    f: impl FnOnce(&mut Session) -> Result<T, ExtensionError> + Send + 'static,
) -> Result<T, Box<Response>> {
    state
        .session(RequestCall::new(project, access), f)
        .await
        .and_then(|result| result)
        .map_err(|err| Box::new(failed(&err)))
}

/// The generic page of document `<kind>/<id>`.
fn docs_href(project: &str, kind: &str, id: &str) -> String {
    Pages::fallback(DOCS_PAGE).document(project, &DocRef::new(kind, id))
}

/// The title of document `doc` (as `doc.get` gives it): the decoded value
/// of its kind's title field, else its id.
fn title_of(kinds: &KindRegistry, doc: &Value) -> String {
    let id = doc["id"].as_str().unwrap_or_default();
    let field = doc["kind"]
        .as_str()
        .and_then(|kind| kinds.kind(kind))
        .and_then(|kind| kind.roles().title);
    field
        .and_then(|field| {
            doc["entries"]
                .as_array()?
                .iter()
                .find(|entry| entry["key"] == field)?["value"]
                .as_str()
                .map(str::to_string)
        })
        .unwrap_or_else(|| id.to_string())
}

/// What the page shows for an entry (`{key, text, value}`, as `doc.get`
/// gives it): its decoded value when it is a single scalar, else its
/// source after the `key:` that opens it, with the block's common
/// indentation removed.
fn entry_shown(entry: &Value) -> String {
    if let Some(value) = entry["value"].as_str() {
        return value.to_string();
    }
    let key = entry["key"].as_str().unwrap_or_default();
    let text = entry["text"].as_str().unwrap_or_default();
    let Some(rest) = text
        .strip_prefix(key)
        .and_then(|rest| rest.strip_prefix(':'))
    else {
        return text.trim().to_string();
    };
    let (head, tail) = rest.split_once('\n').unwrap_or((rest, ""));
    let indent = tail
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    std::iter::once(head.trim())
        .chain(tail.lines().map(|line| line.get(indent..).unwrap_or("")))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// `GET /projects/{project}/docs` — the registered kinds.
pub async fn docs_index(
    State(state): State<AppState>,
    access: Access,
    Path(project): Path<String>,
    representation: Representation,
) -> Response {
    let home = match read(&state, access, &project, |session| Ok(home(session.host()))).await {
        Ok(home) => home,
        Err(response) => return *response,
    };
    let kinds: Vec<&str> = state.kinds().kinds().map(|kind| kind.name()).collect();
    let value = json!({ "project": project, "kinds": kinds });
    let collection = |kind: &str| format!("/projects/{project}/docs/{kind}");
    match representation {
        Representation::Json => json_body(&value),
        Representation::Hal => {
            let links = kinds
                .iter()
                .map(|kind| HalLink {
                    href: collection(kind),
                    title: Some((*kind).to_string()),
                    templated: None,
                })
                .collect();
            hal_body(
                &HalResource::new(value, format!("/projects/{project}/docs"))
                    .with_links("rdm:kind", links),
            )
        }
        Representation::Html => html_body(&DocsIndexPage {
            home,
            project: project.clone(),
            kinds: kinds
                .iter()
                .map(|kind| DocLinkView {
                    href: collection(kind),
                    label: (*kind).to_string(),
                })
                .collect(),
        }),
    }
}

/// `GET /projects/{project}/docs/{kind}` — the kind's documents, through
/// `doc.list`.
pub async fn list_docs(
    State(state): State<AppState>,
    access: Access,
    Path((project, kind)): Path<(String, String)>,
    representation: Representation,
) -> Response {
    let kinds = state.kinds();
    if kinds.kind(&kind).is_none() {
        return unknown_kind(kinds, &kind);
    }
    let input = json!({ "project": project, "kinds": [kind] });
    let (listed, home) = match read(&state, access, &project, move |session| {
        Ok((
            session.call("doc.list", input)?.output,
            home(session.host()),
        ))
    })
    .await
    {
        Ok(read) => read,
        Err(response) => return *response,
    };
    let docs = listed.as_array().cloned().unwrap_or_default();
    let href = |doc: &Value| {
        docs_href(
            &project,
            doc["kind"].as_str().unwrap_or_default(),
            doc["id"].as_str().unwrap_or_default(),
        )
    };
    match representation {
        Representation::Json => json_body(&listed),
        Representation::Html => html_body(&DocListPage {
            home,
            project: project.clone(),
            kind: kind.clone(),
            docs: docs
                .iter()
                .map(|doc| DocLinkView {
                    href: href(doc),
                    label: title_of(kinds, doc),
                })
                .collect(),
        }),
        Representation::Hal => {
            let embedded = docs
                .iter()
                .map(|doc| {
                    serde_json::to_value(HalResource::new(doc.clone(), href(doc)))
                        .unwrap_or(Value::Null)
                })
                .collect();
            hal_body(
                &HalResource::new(json!({}), format!("/projects/{project}/docs/{kind}"))
                    .with_link("project", HalLink::new(format!("/projects/{project}/docs")))
                    .with_embedded("docs", embedded),
            )
        }
    }
}

/// The edges `edge.list` gives for document `label` in `direction`
/// (`from` or `to`).
fn edges(
    session: &mut Session,
    project: &str,
    direction: &str,
    label: &str,
) -> Result<Vec<Value>, ExtensionError> {
    Ok(session
        .call("edge.list", json!({ "project": project, direction: label }))?
        .output
        .as_array()
        .cloned()
        .unwrap_or_default())
}

/// The page of an edge's target `uri` in `pages`: a document's, or the one
/// showing a code location or commit, when there is one.
fn target_href(kinds: &KindRegistry, pages: &Pages, project: &str, uri: &str) -> Option<String> {
    match rdm_kernel::link::parse_in(kinds, uri).ok()? {
        Link::Doc(doc) | Link::Part { doc, .. } => Some(pages.document(project, &doc)),
        link @ (Link::Code { .. } | Link::Commit { .. }) => {
            pages.source(project, &link.to_string())
        }
    }
}

/// The page in `pages` of the document `label` (`<kind>/<id>`) names.
fn source_href(pages: &Pages, project: &str, label: &str) -> Option<String> {
    let (kind, id) = label.split_once('/')?;
    Some(pages.document(project, &DocRef::new(kind, id)))
}

/// One document, and what its page and its HAL resource say about it.
struct ReadDoc {
    /// The document, as `doc.get` gives it; null when there is none.
    doc: Value,
    /// The edges to it, and those from it.
    backlinks: Vec<Value>,
    outgoing: Vec<Value>,
    /// Its body, rendered.
    body_html: String,
    /// The pages its links go to.
    pages: Pages,
    /// The page of its history, when the plan repo has any.
    history: Option<String>,
    /// Where its page links home.
    home: &'static str,
}

/// `GET /projects/{project}/docs/{kind}/{*id}` — one document, through
/// `doc.get`, with its links and backlinks from `edge.list`; with
/// `?view=history`, its history ([`doc_history`]).
pub async fn get_doc(
    State(state): State<AppState>,
    access: Access,
    Path((project, kind, id)): Path<(String, String, String)>,
    Query(query): Query<DocQuery>,
    representation: Representation,
) -> Response {
    let kinds = state.kinds();
    if kinds.kind(&kind).is_none() {
        return unknown_kind(kinds, &kind);
    }
    match query.view.as_deref() {
        Some("history") if query.at.is_some() => {
            return invalid_query(
                "`at` does not go with `view=history`, which lists every revision — leave out one \
                 of the two",
            );
        }
        Some("history") => {
            let doc = DocRef::new(kind, id);
            return doc_history(&state, access, project, doc, query.before, representation).await;
        }
        Some(_) => return invalid_query("the only `view` of a document is `history`"),
        None if query.before.is_some() => {
            return invalid_query("`before` goes with `view=history` only");
        }
        None => {}
    }
    let mut input = json!({ "project": project, "kind": kind, "id": id });
    if let Some(at) = &query.at {
        input["at"] = json!(at);
    }
    let label = format!("{kind}/{id}");
    let (read_project, read_label) = (project.clone(), label.clone());
    let doc_ref = DocRef::new(kind.as_str(), id.as_str());
    let read_doc = read(&state, access, &project, move |session| {
        let pages = session.host().pages().clone();
        let history = session
            .has_history()
            .then(|| pages.history(&read_project, &doc_ref));
        let mut read = ReadDoc {
            doc: session.call("doc.get", input)?.output,
            backlinks: Vec::new(),
            outgoing: Vec::new(),
            body_html: String::new(),
            pages,
            history,
            home: home(session.host()),
        };
        if read.doc.is_null() || representation == Representation::Json {
            return Ok(read);
        }
        read.backlinks = edges(session, &read_project, "to", &read_label)?;
        if representation == Representation::Hal {
            read.outgoing = edges(session, &read_project, "from", &read_label)?;
        } else {
            let body = read.doc["body"].as_str().unwrap_or_default();
            let links = resolve_text(session, &read_project, body, None, &read.pages)?;
            read.body_html = rdm_html::markdown::render_markdown_with_links(body, &links);
        }
        Ok(read)
    })
    .await;
    let ReadDoc {
        doc,
        backlinks,
        outgoing,
        body_html,
        pages,
        history,
        home,
    } = match read_doc {
        Ok(read) if read.doc.is_null() => {
            return not_found(format!(
                "no {kind} `{id}` in project `{project}`{}",
                query
                    .at
                    .as_deref()
                    .map(|at| format!(" at revision {at}"))
                    .unwrap_or_default()
            ));
        }
        Ok(read) => read,
        Err(response) => return *response,
    };
    if representation == Representation::Json {
        return json_body(&doc);
    }
    let canonical = pages.contributed(&project, &DocRef::new(kind.as_str(), id.as_str()));
    let mut sources: Vec<&str> = Vec::new();
    for edge in &backlinks {
        if let Some(source) = edge["source"].as_str()
            && !sources.contains(&source)
        {
            sources.push(source);
        }
    }
    if representation == Representation::Hal {
        let links = outgoing
            .iter()
            .filter_map(|edge| {
                let uri = edge["target"].as_str()?;
                Some(HalLink {
                    href: target_href(kinds, &pages, &project, uri)?,
                    title: Some(uri.to_string()),
                    templated: None,
                })
            })
            .collect();
        let backlinks = sources
            .iter()
            .filter_map(|source| {
                Some(HalLink {
                    href: source_href(&pages, &project, source)?,
                    title: Some((*source).to_string()),
                    templated: None,
                })
            })
            .collect();
        let mut resource = HalResource::new(doc, docs_href(&project, &kind, &id))
            .with_link("project", HalLink::new(format!("/projects/{project}/docs")))
            .with_link(
                "collection",
                HalLink::new(format!("/projects/{project}/docs/{kind}")),
            )
            .with_links("rdm:link", links)
            .with_links("rdm:backlink", backlinks);
        if let Some(canonical) = canonical {
            resource = resource.with_link("canonical", HalLink::new(canonical));
        }
        if let Some(history) = history {
            resource = resource.with_link("rdm:history", HalLink::new(history));
        }
        return hal_body(&resource);
    }
    let page = DocDetailPage {
        home,
        project: project.clone(),
        kind: kind.clone(),
        id: id.clone(),
        title: title_of(kinds, &doc),
        at: query.at.clone(),
        canonical,
        history,
        entries: doc["entries"]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| DocEntryView {
                        key: entry["key"].as_str().unwrap_or_default().to_string(),
                        text: entry_shown(entry),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        body_html,
        backlinks: sources
            .iter()
            .filter_map(|source| {
                Some(DocLinkView {
                    href: source_href(&pages, &project, source)?,
                    label: (*source).to_string(),
                })
            })
            .collect(),
    };
    html_body(&page)
}

/// A page of a document's history, as `doc.history` gives it.
#[derive(Deserialize)]
struct History {
    path: Option<String>,
    uncommitted: bool,
    revisions: Vec<HistoryRevision>,
    next: Option<String>,
}

/// One revision of a [`History`].
#[derive(Deserialize)]
struct HistoryRevision {
    sha: String,
    committed_at: Timestamp,
    summary: String,
    path: Option<String>,
    moved_from: Option<String>,
    problem: Option<String>,
    diff: String,
}

impl HistoryRevision {
    /// The page of `doc` at this revision. There is none when the commit
    /// removed the document, or left it so that it cannot be read.
    fn href(&self, project: &str, doc: &DocRef) -> Option<String> {
        (self.path.is_some() && self.problem.is_none()).then(|| {
            let page = docs_href(project, doc.kind(), doc.id());
            format!("{page}?at={}", encode(&self.sha))
        })
    }

    /// What the page shows of it.
    fn view(self, project: &str, doc: &DocRef) -> RevisionView {
        let committed_at = self.committed_at.to_string();
        RevisionView {
            href: self.href(project, doc),
            short_sha: self.sha.chars().take(7).collect(),
            sha: self.sha,
            date: format!("{:.0}", self.committed_at)
                .replace('T', " ")
                .replace('Z', " UTC"),
            committed_at,
            summary: self.summary,
            removed: self.path.is_none(),
            moved: self.moved_from.zip(self.path),
            problem: self.problem,
            diff: diff_runs(&self.diff),
        }
    }
}

/// The lines of the unified diff `diff`, those that follow one another and
/// are of one sort together.
fn diff_runs(diff: &str) -> Vec<DiffRun> {
    let mut runs: Vec<DiffRun> = Vec::new();
    // Not `lines`, which would drop a carriage return.
    for line in diff.split_inclusive('\n') {
        let class = match line.as_bytes().first() {
            Some(b'+') => "diff-added",
            Some(b'-') => "diff-removed",
            Some(b'@') => "diff-hunk",
            Some(b'\\') => "diff-note",
            _ => "diff-context",
        };
        match runs.last_mut() {
            Some(run) if run.class == class => run.text.push_str(line),
            _ => runs.push(DiffRun {
                class,
                text: line.to_string(),
            }),
        }
    }
    runs
}

/// `GET /projects/{project}/docs/{kind}/{*id}?view=history` — the commits
/// that changed the document, through `doc.history`: the newest, or those
/// older than `before`. A document that is gone still has its history.
async fn doc_history(
    state: &AppState,
    access: Access,
    project: String,
    doc: DocRef,
    before: Option<String>,
    representation: Representation,
) -> Response {
    let mut input = json!({ "project": project, "kind": doc.kind(), "id": doc.id() });
    if let Some(before) = &before {
        input["before"] = json!(before);
    }
    let answer = read(state, access, &project, move |session| {
        let output = session.call("doc.history", input)?.output;
        Ok((output, home(session.host())))
    })
    .await;
    let (output, home) = match answer {
        Ok(answer) => answer,
        Err(response) => return *response,
    };
    if output.is_null() {
        return not_found(format!(
            "no {} `{}` in project `{project}`, and no commit ever had one",
            doc.kind(),
            doc.id()
        ));
    }
    if representation == Representation::Json {
        return json_body(&output);
    }
    let history: History = match serde_json::from_value(output.clone()) {
        Ok(history) => history,
        Err(err) => {
            return failed(&ExtensionError::new(
                "server.unexpected-output",
                format!("operation `doc.history` answered output the page cannot read: {err}"),
                ErrorClass::Internal,
            ));
        }
    };
    let page_after = |before: Option<&str>| {
        let first = Pages::fallback(DOCS_PAGE).history(&project, &doc);
        match before {
            Some(before) => format!("{first}&before={}", encode(before)),
            None => first,
        }
    };
    let document = history
        .path
        .is_some()
        .then(|| docs_href(&project, doc.kind(), doc.id()));
    let next = history.next.as_deref().map(|next| page_after(Some(next)));
    if representation == Representation::Hal {
        let revisions = history
            .revisions
            .iter()
            .filter_map(|revision| {
                Some(HalLink {
                    href: revision.href(&project, &doc)?,
                    title: Some(revision.sha.clone()),
                    templated: None,
                })
            })
            .collect();
        let mut resource = HalResource::new(output, page_after(before.as_deref()))
            .with_link(
                "collection",
                HalLink::new(format!("/projects/{project}/docs/{}", doc.kind())),
            )
            .with_links("rdm:revision", revisions);
        for (rel, href) in [("rdm:document", document), ("next", next)] {
            if let Some(href) = href {
                resource = resource.with_link(rel, HalLink::new(href));
            }
        }
        return hal_body(&resource);
    }
    html_body(&DocHistoryPage {
        home,
        kind: doc.kind().to_string(),
        id: doc.id().to_string(),
        document,
        uncommitted: history.uncommitted,
        later_page: before.is_some(),
        revisions: history
            .revisions
            .into_iter()
            .map(|revision| revision.view(&project, &doc))
            .collect(),
        next,
        project,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_is_split_where_the_sort_of_its_lines_changes() {
        let diff =
            "@@ -1,3 +1,3 @@\n +kept\r\n--gone\n-gone\n+@@ new\n\\ No newline at end of file\n";
        let runs = diff_runs(diff);
        let runs: Vec<(&str, &str)> = runs
            .iter()
            .map(|run| (run.class, run.text.as_str()))
            .collect();
        assert_eq!(
            runs,
            [
                ("diff-hunk", "@@ -1,3 +1,3 @@\n"),
                ("diff-context", " +kept\r\n"),
                ("diff-removed", "--gone\n-gone\n"),
                ("diff-added", "+@@ new\n"),
                ("diff-note", "\\ No newline at end of file\n"),
            ]
        );
        assert_eq!(diff_runs(""), []);
    }
}
