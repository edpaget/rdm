//! Turns a document's `rdm:` links into what the browser needs: a rendering
//! treatment per link ([`RenderAction`], consumed by
//! [`crate::markdown`]'s `_with_links` render entry points) and the raw
//! resolved data the JSON API exposes (the `link resolve`/`link list`
//! vocabulary).
//!
//! The resolution is the links extension's: [`resolve_texts`] hands every
//! text of a page to one `link.resolve-text` call and classifies what comes
//! back into [`BodyLink`]s. Classification — which link becomes an anchor,
//! a permalink or a broken span, and which page it points at — is
//! presentation, and stays here.
//!
//! [`referenced_by`] is the inverse: given a target, it reads
//! `link.backlinks` and shapes each distinct referencing document into a
//! [`crate::templates::ReferencedByEntry`] for the "Referenced by"
//! section, titling each from `doc.get` (or `review.show`).

use std::ops::Range;

use rdm_core::item_ref::ItemRef;
use rdm_host::ExtensionError;
use rdm_kernel::kind::DocRef;
use rdm_kernel::link::Link;
use serde_json::{Value, json};

use crate::host::Session;
use crate::templates::ReferencedByEntry;

/// The rendering treatment for one `rdm:` link occurrence, decoupled from
/// the resolution's JSON shape so [`crate::markdown`] never has to read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderAction {
    /// A link to a document that exists: an anchor to its page, carrying a
    /// CSS class (a bare `rdm-link-item`, or `rdm-link-item
    /// rdm-status-<status>` for a phase or task target).
    ItemLink {
        /// Href of the target's page.
        href: String,
        /// CSS class(es) for the anchor.
        class: String,
    },
    /// A `rdm:src/...` code reference or `rdm:src@<sha>` commit reference.
    CodeLink {
        /// GitHub-style permalink, when the project has a `source`
        /// configured whose locator is an `http(s)` URL. `None` renders as a
        /// non-navigable styled span (see [`navigable_web_url`]).
        web_url: Option<String>,
        /// Display text for the non-navigable span (`path@rev`, or bare
        /// `path` when no revision resolved) — unused when `web_url` is
        /// `Some`, since the original link text is kept in that case.
        no_link_display: String,
        /// Href of the code-location annotations page for the link *as
        /// resolved* (see [`annotations_href`]), rendered as a trailing
        /// `annotations` anchor. `None` emits no such anchor.
        annotations_href: Option<String>,
    },
    /// A link that must never render as a live `<a>`: a dangling target, or
    /// a destination that failed to parse.
    Broken {
        /// Why the link is broken, surfaced as the span's `title` attribute.
        reason: String,
    },
}

/// One `rdm:` link found in a text, resolved and classified.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyLink {
    /// Byte range of the link within the (pristine) text it was found in.
    pub range: Range<usize>,
    /// The raw `rdm:` URI text.
    pub uri: String,
    /// The resolution `link.resolve-text` gave: `link resolve`'s JSON.
    pub resolved: Value,
    /// The rendering treatment for this occurrence.
    pub action: RenderAction,
}

/// Which pages a document link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPages {
    /// A roadmap, phase or task's own detail page, or the generic document
    /// page of a kind with none.
    Detail,
    /// Every document's generic document page,
    /// `/projects/{project}/docs/{kind}/{id}`.
    Docs,
}

/// Resolves and classifies every `rdm:` link in each of `texts` (a text and
/// the stamped `commit` a code link in it defaults to), in one
/// `link.resolve-text` call: one list per text, in document order.
///
/// A host without the links extension resolves nothing: every list is
/// empty, so each text renders as plain markdown.
///
/// # Errors
///
/// The call's failure.
pub fn resolve_texts(
    session: &mut Session,
    project: &str,
    texts: &[(String, Option<String>)],
    pages: LinkPages,
) -> Result<Vec<Vec<BodyLink>>, ExtensionError> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let input: Vec<Value> = texts
        .iter()
        .map(|(text, commit)| match commit {
            Some(commit) => json!({ "text": text, "commit": commit }),
            None => json!({ "text": text }),
        })
        .collect();
    let Some(output) = session.optional(
        "link.resolve-text",
        json!({ "project": project, "texts": input }),
    )?
    else {
        return Ok(vec![Vec::new(); texts.len()]);
    };
    let kinds = session.kinds();
    let entries = output.as_array().cloned().unwrap_or_default();
    Ok((0..texts.len())
        .map(|index| {
            entries
                .get(index)
                .and_then(|entry| entry["links"].as_array())
                .map(|links| {
                    links
                        .iter()
                        .map(|link| classify(kinds, project, link, pages))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect())
}

/// [`resolve_texts`] for one text.
///
/// # Errors
///
/// As [`resolve_texts`].
pub fn resolve_body_links(
    session: &mut Session,
    project: &str,
    commit: Option<&str>,
    body: &str,
) -> Result<Vec<BodyLink>, ExtensionError> {
    Ok(resolve_texts(
        session,
        project,
        &[(body.to_string(), commit.map(str::to_string))],
        LinkPages::Detail,
    )?
    .pop()
    .unwrap_or_default())
}

/// [`resolve_body_links`] for a generic document page: every `rdm:`
/// document link (and part link) points at its target's generic document
/// page, or is [`RenderAction::Broken`] when the target does not exist; a
/// code or commit link renders as it does on every other page.
///
/// # Errors
///
/// As [`resolve_texts`].
pub fn docs_body_links(
    session: &mut Session,
    project: &str,
    body: &str,
) -> Result<Vec<BodyLink>, ExtensionError> {
    Ok(resolve_texts(
        session,
        project,
        &[(body.to_string(), None)],
        LinkPages::Docs,
    )?
    .pop()
    .unwrap_or_default())
}

/// The document `<kind>/<id>` names.
fn doc_ref(label: &str) -> Option<DocRef> {
    let (kind, id) = label.split_once('/')?;
    Some(DocRef::new(kind, id))
}

/// Classifies one `link.resolve-text` entry into its [`BodyLink`].
fn classify(
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    entry: &Value,
    pages: LinkPages,
) -> BodyLink {
    let start = entry["start"].as_u64().unwrap_or_default() as usize;
    let end = entry["end"].as_u64().unwrap_or_default() as usize;
    let uri = entry["uri"].as_str().unwrap_or_default().to_string();
    let resolved = entry["resolved"].clone();
    let action = match resolved["kind"].as_str() {
        Some("item") => classify_item(kinds, project, &uri, entry, pages),
        Some("code") => classify_code(project, &resolved),
        Some("commit") => classify_commit(project, &resolved),
        _ => RenderAction::Broken {
            reason: resolved["reason"]
                .as_str()
                .unwrap_or("the link does not resolve")
                .to_string(),
        },
    };
    BodyLink {
        range: start..end,
        uri,
        resolved,
        action,
    }
}

/// Classifies a resolved document link into its [`RenderAction`].
///
/// A dangling target (`exists: false`) is always [`RenderAction::Broken`],
/// its reason naming what the link does: the document, or the one part of
/// it (`review/<id>#c<n>`). An existing target gets an
/// [`RenderAction::ItemLink`] whose class carries the target's status
/// (`rdm-status-<status>`) for a phase or task on a detail page; any other
/// target's class is the bare `rdm-link-item`.
fn classify_item(
    kinds: &rdm_kernel::kind::KindRegistry,
    project: &str,
    uri: &str,
    entry: &Value,
    pages: LinkPages,
) -> RenderAction {
    let Some(target) = entry["target"].as_str().and_then(doc_ref) else {
        return RenderAction::Broken {
            reason: "internal error: expected a document resolution".to_string(),
        };
    };
    if entry["resolved"]["exists"] != Value::Bool(true) {
        let label = rdm_kernel::link::parse_in(kinds, uri)
            .ok()
            .and_then(|link| link.doc_label())
            .unwrap_or_else(|| target.label());
        return RenderAction::Broken {
            reason: format!("target not found: {label}"),
        };
    }
    match pages {
        LinkPages::Docs => RenderAction::ItemLink {
            href: crate::review_views::docs_href(project, target.kind(), target.id()),
            class: "rdm-link-item".to_string(),
        },
        LinkPages::Detail => {
            let status = matches!(target.kind(), "phase" | "task")
                .then(|| entry["status"].as_str())
                .flatten();
            RenderAction::ItemLink {
                href: crate::review_views::doc_detail_href(project, &target),
                class: match status {
                    Some(status) => format!("rdm-link-item rdm-status-{status}"),
                    None => "rdm-link-item".to_string(),
                },
            }
        }
    }
}

/// The code link a code resolution (`link resolve`'s JSON) names.
fn code_link(resolved: &Value) -> Option<Link> {
    let path = resolved["path"].as_str()?.to_string();
    let rev = resolved["rev"].as_str().map(str::to_string);
    let lines = resolved["line"].as_u64().map(|start| {
        (
            u32::try_from(start).unwrap_or(u32::MAX),
            resolved["end_line"]
                .as_u64()
                .map(|end| u32::try_from(end).unwrap_or(u32::MAX)),
        )
    });
    Some(Link::Code { path, rev, lines })
}

/// Classifies a resolved code reference into its [`RenderAction`].
///
/// No filesystem/git verification happens here — a syntactically valid
/// code link always gets a permalink (when the project's `source` names a
/// forge URL) or the non-navigable styled span (otherwise), never a broken
/// span; path existence at that revision is `rdm link check`'s job. Either
/// way it carries the href of the annotations page for the location it
/// resolves to.
fn classify_code(project: &str, resolved: &Value) -> RenderAction {
    let Some(link) = code_link(resolved) else {
        return RenderAction::Broken {
            reason: "internal error: expected a code resolution".to_string(),
        };
    };
    code_action(project, &link, resolved["web_url"].as_str())
}

/// The [`RenderAction`] of code or commit link `link` whose resolved
/// permalink is `web_url`.
#[must_use]
pub fn code_action(project: &str, link: &Link, web_url: Option<&str>) -> RenderAction {
    let no_link_display = match link {
        Link::Code { path, rev, .. } => match rev {
            Some(rev) => format!("{path}@{rev}"),
            None => path.clone(),
        },
        Link::Commit { rev } => format!("commit {rev}"),
        Link::Doc(_) | Link::Part { .. } => link.to_string(),
    };
    RenderAction::CodeLink {
        web_url: navigable_web_url(web_url),
        no_link_display,
        annotations_href: Some(annotations_href(project, link)),
    }
}

/// Classifies a resolved commit reference (`rdm:src@<sha>`) into its
/// [`RenderAction`]: a `/commit/<sha>` permalink when the project's
/// `source` names a forge URL, else a non-navigable `commit <sha>` span.
/// As with [`classify_code`], no git verification happens here.
fn classify_commit(project: &str, resolved: &Value) -> RenderAction {
    let Some(rev) = resolved["rev"].as_str() else {
        return RenderAction::Broken {
            reason: "internal error: expected a commit resolution".to_string(),
        };
    };
    code_action(
        project,
        &Link::Commit {
            rev: rev.to_string(),
        },
        resolved["web_url"].as_str(),
    )
}

/// A resolved permalink the browser can actually follow, or `None`.
///
/// The links extension builds a permalink by concatenating the project's
/// `source.repo` with `/blob/…` or `/commit/…`. The server can only *read*
/// a source repository that is a local directory, and then that
/// concatenation is a filesystem path — an `href` that would 404 against
/// the server's own origin. So anything that is not an `http://` or
/// `https://` URL renders as the non-navigable span instead. This is
/// presentation only: the raw `_embedded.links` JSON keeps the value as is.
#[must_use]
pub fn navigable_web_url(web_url: Option<&str>) -> Option<String> {
    web_url
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(str::to_string)
}

/// The characters percent-encoded in an annotations `target` query value:
/// everything but the RFC 3986 unreserved set and `/`, so `@`, `#`, `:`
/// and `+` all survive the query-string decoding the handler's `Query`
/// extractor applies.
const TARGET_QUERY: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b'/');

/// The href of the code-location annotations page for `link`:
/// `/projects/{project}/annotations?target=<link, percent-encoded>`.
///
/// `link` is a `rdm:src/…` or `rdm:src@…` link; its `Display` form is the
/// reference `rdm backlinks` (and the annotations handler) accepts.
#[must_use]
pub fn annotations_href(project: &str, link: &Link) -> String {
    annotations_href_for(project, &link.to_string())
}

/// [`annotations_href`] for a raw reference string, encoded verbatim.
#[must_use]
pub fn annotations_href_for(project: &str, reference: &str) -> String {
    format!(
        "/projects/{project}/annotations?target={}",
        percent_encoding::utf8_percent_encode(reference, TARGET_QUERY)
    )
}

/// The `rdm:annotations` HAL links of a body: one per code or commit link
/// occurrence, deduplicated by href, titled with the occurrence's `rdm:`
/// URI.
#[must_use]
pub fn annotations_links(body_links: &[BodyLink]) -> Vec<crate::hal::HalLink> {
    let mut out: Vec<crate::hal::HalLink> = Vec::new();
    for link in body_links {
        if let RenderAction::CodeLink {
            annotations_href: Some(href),
            ..
        } = &link.action
            && !out.iter().any(|l| &l.href == href)
        {
            out.push(crate::hal::HalLink {
                href: href.clone(),
                title: Some(link.uri.clone()),
                templated: None,
            });
        }
    }
    out
}

/// Builds the JSON-API views of a body's resolved outgoing links: a HAL
/// link per occurrence that has a navigable href (an item link, or a code
/// link with a `web_url`; a broken link or a no-source code link is omitted
/// from this array, since there is nothing sensible to navigate to), and
/// the raw per-occurrence JSON in `rdm link list`'s vocabulary (`uri` plus
/// the resolution), for every occurrence including broken ones.
#[must_use]
pub fn outgoing_link_views(body_links: &[BodyLink]) -> (Vec<crate::hal::HalLink>, Vec<Value>) {
    let mut hal = Vec::new();
    let mut json = Vec::new();
    for link in body_links {
        let mut entry = json!({ "uri": link.uri });
        if let (Some(entry), Some(resolved)) = (entry.as_object_mut(), link.resolved.as_object()) {
            for (key, value) in resolved {
                entry.insert(key.clone(), value.clone());
            }
        }
        json.push(entry);
        let href = match &link.action {
            RenderAction::ItemLink { href, .. } => Some(href.clone()),
            RenderAction::CodeLink {
                web_url: Some(url), ..
            } => Some(url.clone()),
            _ => None,
        };
        if let Some(href) = href {
            hal.push(crate::hal::HalLink {
                href,
                title: Some(link.uri.clone()),
                templated: None,
            });
        }
    }
    (hal, json)
}

/// The backlinks `link.backlinks` gives for `reference` (`<kind>/<id>`):
/// one entry per occurrence, as `rdm backlinks --format json` prints them;
/// none when the host has no links extension.
///
/// # Errors
///
/// The call's failure.
pub fn backlinks(
    session: &mut Session,
    project: &str,
    reference: &str,
) -> Result<Vec<Value>, ExtensionError> {
    Ok(session
        .optional(
            "link.backlinks",
            json!({ "project": project, "reference": reference }),
        )?
        .and_then(|output| output.as_array().cloned())
        .unwrap_or_default())
}

/// The HAL `rdm:backlink` links of `entries` (backlinks or annotations,
/// each labelled with its `document`): one per distinct referencing
/// document, as [`referenced_by`] shapes them.
///
/// # Errors
///
/// As [`referenced_by`].
pub fn backlink_hal(
    session: &mut Session,
    project: &str,
    entries: &[Value],
) -> Result<Vec<crate::hal::HalLink>, ExtensionError> {
    Ok(referenced_by(session, project, entries)?
        .into_iter()
        .map(|view| crate::hal::HalLink {
            href: view.href,
            title: Some(view.title),
            templated: None,
        })
        .collect())
}

/// Shapes every distinct document behind `entries` (backlinks or code
/// annotations, each labelled with its `document`, `<kind>/<id>` with
/// `#<part>-<n>` for one part) into a "Referenced by" entry, in their
/// order.
///
/// Occurrences are deduplicated by referencing document, so a document
/// linking the target more than once appears once. A document that no
/// longer reads is skipped.
///
/// # Errors
///
/// A failing read of a referencing document.
pub fn referenced_by(
    session: &mut Session,
    project: &str,
    entries: &[Value],
) -> Result<Vec<ReferencedByEntry>, ExtensionError> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for entry in entries {
        let Some(label) = entry["document"].as_str() else {
            continue;
        };
        if seen.contains(&label) {
            continue;
        }
        seen.push(label);
        if let Some(view) = doc_ref_view(session, project, label)? {
            out.push(view);
        }
    }
    Ok(out)
}

/// The document a referring label names, and the part of it, if one:
/// `review/<id>#comment-2` is `(review/<id>, Some(2))`.
pub(crate) fn referring(label: &str) -> Option<(DocRef, Option<u32>)> {
    let (doc, part) = match label.split_once('#') {
        Some((doc, part)) => (doc, part.rsplit('-').next()?.parse().ok()),
        None => (label, None),
    };
    Some((doc_ref(doc)?, part))
}

/// The value of entry `key` of document `doc` (as `doc.get` gives it).
fn entry_value<'a>(doc: &'a Value, key: &str) -> Option<&'a str> {
    doc["entries"]
        .as_array()?
        .iter()
        .find(|entry| entry["key"] == key)?["value"]
        .as_str()
}

/// The "Referenced by" entry of the document `label` names, or `None` when
/// it no longer reads or is no roadmap, phase, task, plan or review.
///
/// # Errors
///
/// A failing read other than "not found".
pub(crate) fn doc_ref_view(
    session: &mut Session,
    project: &str,
    label: &str,
) -> Result<Option<ReferencedByEntry>, ExtensionError> {
    let Some((doc, part)) = referring(label) else {
        return Ok(None);
    };
    if doc.kind() == "review" {
        return review_ref_view(session, project, doc.id(), part);
    }
    let Some(item) = ItemRef::from_doc_ref(&doc) else {
        return Ok(None);
    };
    let read = session.optional(
        "doc.get",
        json!({ "project": project, "kind": doc.kind(), "id": doc.id() }),
    )?;
    let Some(read) = read.filter(|read| !read.is_null()) else {
        return Ok(None);
    };
    let kinds = session.kinds();
    let title = kinds
        .kind(doc.kind())
        .and_then(|kind| kind.roles().title)
        .and_then(|field| entry_value(&read, field))
        .unwrap_or(doc.id())
        .to_string();
    let (title, kind_label) = match &item {
        ItemRef::Roadmap { .. } => (title, "Roadmap"),
        ItemRef::Phase { .. } => (
            format!(
                "Phase {}: {title}",
                entry_value(&read, "phase").unwrap_or_default()
            ),
            "Phase",
        ),
        ItemRef::Task { .. } => (title, "Task"),
        ItemRef::Plan { .. } => (title, "Plan"),
    };
    Ok(Some(ReferencedByEntry {
        href: crate::review_views::item_detail_href(project, &item),
        title,
        kind_label: kind_label.to_string(),
    }))
}

/// [`doc_ref_view`] for a review, or one of its comments.
///
/// Reviews render inline on their *target*'s detail page, never at a
/// standalone HTML route — `/projects/{project}/reviews/{id}` is JSON-only.
/// So the entry points at the page the review appears on, anchored to the
/// comment or the review's own summary. A change review has no document of
/// its own: it renders on the page of the item its plan implements
/// ([`crate::review_views::implemented_item`]), falling back to the project
/// page when no plan resolves.
fn review_ref_view(
    session: &mut Session,
    project: &str,
    id: &str,
    comment: Option<u32>,
) -> Result<Option<ReferencedByEntry>, ExtensionError> {
    let review = match session.call(
        "review.show",
        json!({ "project": project, "review_id": id, "no_body": true }),
    ) {
        Ok(outcome) => outcome.output,
        Err(err) if err.class == rdm_host::ErrorClass::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let page = crate::review_views::review_page_target(session, project, &review)?;
    let mut href = page.map_or_else(
        || format!("/projects/{project}"),
        |target| crate::review_views::target_detail_href(project, &target),
    );
    match comment {
        Some(c) => href.push_str(&format!("#comment-{id}-c{c}")),
        None => href.push_str(&format!("#review-{id}")),
    }
    Ok(Some(ReferencedByEntry {
        href,
        title: format!(
            "Review by {}",
            review["author"].as_str().unwrap_or_default()
        ),
        kind_label: "Review".to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::model::Priority;
    use rdm_extkit::test_support::seed::SeedTask;
    use rdm_store_fs::FsStore;

    /// A session over `store`'s plan repo.
    fn session(store: &FsStore) -> Session {
        crate::test_session_at(store.root())
    }

    /// Starts a review of `task/reviewed-task` holding one comment, `body`:
    /// the review's id.
    fn review_with_comment(store: &FsStore, body: &str) -> String {
        let review = crate::test_call(
            store.root(),
            "review.start",
            serde_json::json!({ "project": "demo", "on": "task/reviewed-task", "author": "ed" }),
        );
        let id = review["id"].as_str().unwrap().to_string();
        crate::test_call(
            store.root(),
            "review.add-comment",
            serde_json::json!({ "project": "demo", "review_id": id, "body": body }),
        );
        id
    }

    /// The "Referenced by" entries of `reference`.
    fn referencing(store: &FsStore, reference: &str) -> Vec<ReferencedByEntry> {
        let mut session = session(store);
        let backlinks = backlinks(&mut session, "demo", reference).unwrap();
        referenced_by(&mut session, "demo", &backlinks).unwrap()
    }

    fn tmp_store() -> (tempfile::TempDir, FsStore) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        (dir, store)
    }

    fn seed_task(store: &mut FsStore, slug: &str, title: &str) {
        rdm_extkit::test_support::seed::seed_task(
            store,
            SeedTask {
                project: "demo",
                slug,
                title,
                priority: Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(store).unwrap();
    }

    fn seed_roadmap_with_phase(store: &mut FsStore, roadmap: &str, stem_title: &str, body: &str) {
        rdm_extkit::test_support::seed::seed_roadmap(
            store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: roadmap,
                title: "Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap,
                slug: "design",
                title: stem_title,
                number: Some(1),
                body: Some(body),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(store).unwrap();
    }

    /// Seeds a plan implementing `task/<implements_task>` with `body`. Plans
    /// have no page of their own, only a generic document page, so this
    /// exists to exercise the `Plan` arms of `classify_item` and
    /// `doc_ref_view`, which the shared rendering module reaches today
    /// through any body that links to a plan and through `referenced_by` on
    /// anything a plan body links to.
    fn seed_plan(store: &mut FsStore, slug: &str, title: &str, implements_task: &str, body: &str) {
        crate::test_call(
            store.root(),
            "plan.create",
            serde_json::json!({
                "project": "demo",
                "slug": slug,
                "title": title,
                "implements": format!("task/{implements_task}"),
                "body": body,
            }),
        );
    }

    #[test]
    fn item_link_to_existing_task_gets_status_class() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        let body = "See [the task](rdm:task/fix-bug) for details.";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].action,
            RenderAction::ItemLink {
                href: "/projects/demo/tasks/fix-bug".to_string(),
                class: "rdm-link-item rdm-status-open".to_string(),
            }
        );
    }

    #[test]
    fn item_link_to_dangling_task_is_broken() {
        let (_dir, store) = tmp_store();
        let body = "See [gone](rdm:task/does-not-exist).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(
            matches!(&links[0].action, RenderAction::Broken { reason } if reason.contains("does-not-exist"))
        );
    }

    #[test]
    fn malformed_link_is_broken() {
        let (_dir, store) = tmp_store();
        let body = "See [bad](rdm:foo/bar).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(matches!(&links[0].action, RenderAction::Broken { .. }));
    }

    #[test]
    fn code_link_without_source_has_no_web_url() {
        let (_dir, store) = tmp_store();
        let body = "See [src](rdm:src/a/b.rs#L5).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        let RenderAction::CodeLink {
            web_url,
            no_link_display,
            annotations_href,
        } = &links[0].action
        else {
            panic!("expected a code link: {:?}", links[0].action);
        };
        assert_eq!(web_url, &None);
        assert_eq!(no_link_display, "a/b.rs");
        assert_eq!(
            decoded_target(annotations_href.as_deref().unwrap()),
            "rdm:src/a/b.rs#L5"
        );
    }

    /// The `target` a rendered annotations href carries, decoded the way the
    /// handler's `Query` extractor decodes it.
    fn decoded_target(href: &str) -> String {
        let (path, query) = href.split_once("?target=").expect("a target query");
        assert_eq!(path, "/projects/demo/annotations");
        assert!(
            !query.contains(['#', '&', ' ', '+']),
            "the query value must be fully encoded: {query}"
        );
        percent_encoding::percent_decode_str(query)
            .decode_utf8()
            .unwrap()
            .into_owned()
    }

    fn annotations_href_of(action: &RenderAction) -> Option<String> {
        match action {
            RenderAction::CodeLink {
                annotations_href, ..
            } => annotations_href.clone(),
            _ => None,
        }
    }

    #[test]
    fn code_link_annotations_href_folds_in_the_containing_commit() {
        let (_dir, store) = tmp_store();
        let sha = "c".repeat(40);
        let body = "See [src](rdm:src/src/lib.rs#L2-L4).";
        let links = resolve_body_links(&mut session(&store), "demo", Some(&sha), body).unwrap();
        let href = annotations_href_of(&links[0].action).expect("an annotations href");
        assert_eq!(
            decoded_target(&href),
            format!("rdm:src/src/lib.rs@{sha}#L2-L4")
        );
    }

    #[test]
    fn code_link_annotations_href_keeps_an_explicit_rev_over_the_containing_commit() {
        let (_dir, store) = tmp_store();
        let body = "See [src](rdm:src/a+b/c.rs@v1.0).";
        let links =
            resolve_body_links(&mut session(&store), "demo", Some(&"c".repeat(40)), body).unwrap();
        let href = annotations_href_of(&links[0].action).expect("an annotations href");
        assert_eq!(decoded_target(&href), "rdm:src/a+b/c.rs@v1.0");
    }

    #[test]
    fn commit_link_gets_an_annotations_href() {
        let (_dir, store) = tmp_store();
        let body = "Landed in [c](rdm:src@a1b2c3d).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        let href = annotations_href_of(&links[0].action).expect("an annotations href");
        assert_eq!(decoded_target(&href), "rdm:src@a1b2c3d");
    }

    #[test]
    fn broken_link_gets_no_annotations_href() {
        let (_dir, store) = tmp_store();
        let body = "Landed in [c](rdm:src@).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert!(matches!(links[0].action, RenderAction::Broken { .. }));
        assert_eq!(annotations_href_of(&links[0].action), None);
    }

    /// A local-directory `source.repo` is the only kind this server can read,
    /// and core's permalink for it is a filesystem path: rendering it as an
    /// `href` would 404 against the server's own origin, so it is the
    /// non-navigable span instead — for code and commit links alike.
    #[test]
    fn local_path_source_yields_no_live_permalink() {
        let (_dir, mut store) = tmp_store();
        seed_project_source(&mut store, "demo", "/srv/checkouts/demo");
        let body = "[a](rdm:src/a.rs@abc1234#L1) [b](rdm:src@abc1234)";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 2);
        for link in &links {
            assert!(
                matches!(&link.action, RenderAction::CodeLink { web_url: None, .. }),
                "{:?}",
                link.action
            );
            // The raw resolution keeps the extension's value untouched.
            assert!(link.resolved["web_url"].is_string(), "{}", link.resolved);
        }
    }

    #[test]
    fn annotations_links_dedupe_by_href() {
        let (_dir, store) = tmp_store();
        let body = "[a](rdm:src@a1b2c3d) [b](rdm:src@a1b2c3d) [c](rdm:src/x.rs) [d](rdm:task/nope)";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        let hal = annotations_links(&links);
        assert_eq!(hal.len(), 2);
        assert_eq!(decoded_target(&hal[0].href), "rdm:src@a1b2c3d");
        assert_eq!(hal[0].title.as_deref(), Some("rdm:src@a1b2c3d"));
        assert_eq!(decoded_target(&hal[1].href), "rdm:src/x.rs");
    }

    /// Configures `project`'s `source` field directly on disk (there is no
    /// public ops-level setter for it yet -- `Project::source` is written
    /// only by `rdm project create`'s hardcoded `None`), so this end-to-end
    /// test can drive a real `rdm:src/...@rev#L5-L12` link through the full
    /// store-config -> resolve -> render pipeline the AC requires, rather
    /// than a fabricated `RenderAction::CodeLink`.
    fn seed_project_source(store: &mut FsStore, project: &str, repo: &str) {
        let doc = rdm_core::document::Document {
            frontmatter: rdm_core::model::Project {
                name: project.to_string(),
                title: "Demo".to_string(),
                source: Some(rdm_core::model::Source {
                    repo: repo.to_string(),
                    default_branch: None,
                }),
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let content = doc.render().unwrap();
        let path =
            rdm_kernel::store::RelPath::new(&format!("projects/{project}/project.md")).unwrap();
        rdm_kernel::store::Store::write(store, &path, content).unwrap();
        rdm_kernel::store::Store::commit(store).unwrap();
    }

    #[test]
    fn code_link_with_source_resolves_to_live_github_permalink_html() {
        let (_dir, mut store) = tmp_store();
        seed_project_source(&mut store, "demo", "https://github.com/acme/demo");

        let body = "See [src](rdm:src/a/b.rs@abc123#L5-L12) for details.";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(matches!(
            &links[0].action,
            RenderAction::CodeLink { web_url: Some(url), no_link_display, annotations_href: Some(_) }
                if url == "https://github.com/acme/demo/blob/abc123/a/b.rs#L5-L12"
                    && no_link_display == "a/b.rs@abc123"
        ));

        // Drive the resolved action through the actual render pipeline, so
        // the whole chain -- store config, resolution, and the rendered
        // `<a>` markup a browser would follow -- is proven live, not
        // asserted piecemeal.
        let html = crate::markdown::render_markdown_with_links(body, &links);
        assert!(
            html.contains(
                r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://github.com/acme/demo/blob/abc123/a/b.rs#L5-L12">src</a>"#
            ),
            "got: {html}"
        );
    }

    #[test]
    fn commit_link_with_source_renders_commit_permalink() {
        let (_dir, mut store) = tmp_store();
        seed_project_source(&mut store, "demo", "https://github.com/acme/demo");

        let body = "Landed in [landed](rdm:src@a1b2c3d).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(matches!(
            &links[0].action,
            RenderAction::CodeLink { web_url: Some(url), no_link_display, annotations_href: Some(_) }
                if url == "https://github.com/acme/demo/commit/a1b2c3d"
                    && no_link_display == "commit a1b2c3d"
        ));
        let html = crate::markdown::render_markdown_with_links(body, &links);
        assert!(
            html.contains(r#"href="https://github.com/acme/demo/commit/a1b2c3d""#),
            "got: {html}"
        );
    }

    #[test]
    fn repeated_item_link_is_memoized() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        let body = "[a](rdm:task/fix-bug) and [b](rdm:task/fix-bug)";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].action, links[1].action);
    }

    #[test]
    fn a_review_and_each_of_its_comments_are_resolved_apart() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "reviewed-task", "Reviewed task");
        let id = review_with_comment(&store, "A comment.");

        let found = RenderAction::ItemLink {
            href: format!("/projects/demo/docs/review/{id}"),
            class: "rdm-link-item".to_string(),
        };
        let missing = RenderAction::Broken {
            reason: format!("target not found: review/{id}#c9"),
        };
        // In either order: the first answer must not stand for the others.
        for (order, expected) in [
            (
                ["", "#c1", "#c9"],
                [found.clone(), found.clone(), missing.clone()],
            ),
            (["#c9", "#c1", ""], [missing, found.clone(), found]),
        ] {
            let body: String = order
                .iter()
                .map(|fragment| format!("[x](rdm:review/{id}{fragment}) "))
                .collect();
            let links = resolve_body_links(&mut session(&store), "demo", None, &body).unwrap();
            let actions: Vec<RenderAction> = links.into_iter().map(|l| l.action).collect();
            assert_eq!(actions, expected, "{body}");
        }
    }

    #[test]
    fn referenced_by_finds_phase_linking_task() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        seed_roadmap_with_phase(
            &mut store,
            "auth",
            "Design",
            "See [the task](rdm:task/fix-bug).",
        );
        let entries = referencing(&store, "task/fix-bug");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].href,
            "/projects/demo/roadmaps/auth/phases/phase-1-design"
        );
        assert!(entries[0].title.contains("Design"));
    }

    #[test]
    fn referenced_by_finds_review_comment_link_with_working_html_href() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        seed_task(&mut store, "reviewed-task", "Reviewed task");

        let review_id = review_with_comment(&store, "See [the other task](rdm:task/fix-bug).");

        // The review targets `reviewed-task`, so its comment must show up
        // as a "Referenced by" entry on `fix-bug`'s page, pointing at a
        // real HTML anchor on the REVIEW'S TARGET's detail page -- never
        // the JSON-only `/reviews/{id}` route.
        let entries = referencing(&store, "task/fix-bug");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].href,
            format!("/projects/demo/tasks/reviewed-task#comment-{review_id}-c1")
        );
        assert!(entries[0].title.contains("Review by"));
    }

    #[test]
    fn referenced_by_empty_when_no_backlinks() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "lonely", "Lonely");
        let entries = referencing(&store, "task/lonely");
        assert!(entries.is_empty());
    }

    /// A roadmap target has no status field, so unlike the phase/task arms
    /// of `classify_item`, it must get the bare `rdm-link-item` class with
    /// no `rdm-status-*` suffix -- proven end to end through resolve AND
    /// render, since a roadmap-target `rdm:` link is never actually
    /// rendered on any page in the rest of the test suite (every occurrence
    /// elsewhere is used only as a backlink *source*, never fetched via
    /// `get_html`/a HAL request).
    #[test]
    fn item_link_to_roadmap_gets_bare_item_class() {
        let (_dir, mut store) = tmp_store();
        seed_roadmap_with_phase(&mut store, "auth", "Design", "Phase body.");
        let body = "See [the roadmap](rdm:roadmap/auth) for details.";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].action,
            RenderAction::ItemLink {
                href: "/projects/demo/roadmaps/auth".to_string(),
                class: "rdm-link-item".to_string(),
            }
        );

        let html = crate::markdown::render_markdown_with_links(body, &links);
        assert!(
            html.contains(
                r#"<a class="rdm-link-item" href="/projects/demo/roadmaps/auth">the roadmap</a>"#
            ),
            "got: {html}"
        );
    }

    /// [`outgoing_link_views`]'s doc comment promises a broken link and a
    /// no-`source` code link are omitted from the HAL array while still
    /// appearing in the raw per-occurrence JSON -- pin both halves of that
    /// contract, since neither was covered anywhere else (every handler
    /// test that inspects `_links["rdm:link"]`/`_embedded["links"]` uses
    /// exactly one, always-navigable item link).
    #[test]
    fn outgoing_link_views_omits_broken_and_no_url_links_from_hal_but_keeps_them_in_json() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        let body = "[ok](rdm:task/fix-bug) [gone](rdm:task/does-not-exist) [src](rdm:src/a/b.rs)";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 3);
        assert!(matches!(links[0].action, RenderAction::ItemLink { .. }));
        assert!(matches!(links[1].action, RenderAction::Broken { .. }));
        assert!(matches!(
            &links[2].action,
            RenderAction::CodeLink { web_url: None, no_link_display, .. } if no_link_display == "a/b.rs"
        ));

        let (hal, json) = outgoing_link_views(&links);
        // Every occurrence, navigable or not, gets a raw JSON entry.
        assert_eq!(json.len(), 3);
        // Only the navigable item link makes it into the HAL array.
        assert_eq!(hal.len(), 1);
        assert_eq!(hal[0].href, "/projects/demo/tasks/fix-bug");
    }

    #[test]
    fn item_link_to_plan_gets_bare_item_class() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        seed_plan(
            &mut store,
            "impl-fix-bug",
            "Implement fix",
            "fix-bug",
            "Plan body.",
        );
        let body = "See [the plan](rdm:plan/impl-fix-bug) for details.";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].action,
            RenderAction::ItemLink {
                // A plan has no page of its own: its generic document page.
                href: "/projects/demo/docs/plan/impl-fix-bug".to_string(),
                class: "rdm-link-item".to_string(),
            }
        );

        let html = crate::markdown::render_markdown_with_links(body, &links);
        assert!(
            html.contains(
                r#"<a class="rdm-link-item" href="/projects/demo/docs/plan/impl-fix-bug">the plan</a>"#
            ),
            "got: {html}"
        );
    }

    #[test]
    fn item_link_to_dangling_plan_is_broken() {
        let (_dir, store) = tmp_store();
        let body = "See [gone](rdm:plan/does-not-exist).";
        let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(
            matches!(&links[0].action, RenderAction::Broken { reason } if reason.contains("does-not-exist"))
        );
    }

    #[test]
    fn referenced_by_finds_plan_linking_task() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        seed_task(&mut store, "other-task", "Other task");
        seed_plan(
            &mut store,
            "impl-fix-bug",
            "Implement fix",
            "other-task",
            "Depends on [the task](rdm:task/fix-bug).",
        );
        let entries = referencing(&store, "task/fix-bug");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind_label, "Plan");
        assert_eq!(entries[0].title, "Implement fix");
        assert_eq!(entries[0].href, "/projects/demo/docs/plan/impl-fix-bug");
    }
}
