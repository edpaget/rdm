//! The documents a page names: where its text's links go, and which
//! documents link to it.
//!
//! [`referenced_by`] is the inverse of a link: given a target, it reads
//! `link.backlinks` and shapes each distinct referencing document into a
//! [`ReferencedByEntry`] for the "Referenced by" section, titling each from
//! `doc.get` (or `review.show`).

use rdm_core::item_ref::ItemRef;
use rdm_host::{ErrorClass, ExtensionError};
use rdm_html::hal::HalLink;
use rdm_html::links::{resolve_text, resolve_texts};
use rdm_html::markdown::BodyLink;
use rdm_kernel::kind::DocRef;
use serde_json::{Value, json};

use crate::reads::Reads;
use crate::templates::ReferencedByEntry;

/// [`resolve_texts`] over the request's canonical pages.
///
/// # Errors
///
/// The call's failure.
pub(crate) fn resolve_page_texts(
    reads: &mut Reads<'_>,
    project: &str,
    texts: &[(String, Option<String>)],
) -> Result<Vec<Vec<BodyLink>>, ExtensionError> {
    let pages = reads.pages();
    resolve_texts(reads, project, texts, pages)
}

/// [`resolve_page_texts`] for one text.
///
/// # Errors
///
/// The call's failure.
pub(crate) fn resolve_body_links(
    reads: &mut Reads<'_>,
    project: &str,
    commit: Option<&str>,
    body: &str,
) -> Result<Vec<BodyLink>, ExtensionError> {
    let pages = reads.pages();
    resolve_text(reads, project, body, commit, pages)
}

/// The document `<kind>/<id>` names.
fn doc_ref(label: &str) -> Option<DocRef> {
    let (kind, id) = label.split_once('/')?;
    Some(DocRef::new(kind, id))
}

/// The backlinks `link.backlinks` gives for `reference` (`<kind>/<id>`):
/// one entry per occurrence, as `rdm backlinks --format json` prints them;
/// none when the host has no links extension.
///
/// # Errors
///
/// The call's failure.
pub(crate) fn backlinks(
    reads: &mut Reads<'_>,
    project: &str,
    reference: &str,
) -> Result<Vec<Value>, ExtensionError> {
    Ok(reads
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
pub(crate) fn backlink_hal(
    reads: &mut Reads<'_>,
    project: &str,
    entries: &[Value],
) -> Result<Vec<HalLink>, ExtensionError> {
    Ok(referenced_by(reads, project, entries)?
        .into_iter()
        .map(|view| HalLink {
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
pub(crate) fn referenced_by(
    reads: &mut Reads<'_>,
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
        if let Some(view) = doc_ref_view(reads, project, label)? {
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
    reads: &mut Reads<'_>,
    project: &str,
    label: &str,
) -> Result<Option<ReferencedByEntry>, ExtensionError> {
    let Some((doc, part)) = referring(label) else {
        return Ok(None);
    };
    if doc.kind() == "review" {
        return review_ref_view(reads, project, doc.id(), part);
    }
    let Some(item) = ItemRef::from_doc_ref(&doc) else {
        return Ok(None);
    };
    let read = reads.optional(
        "doc.get",
        json!({ "project": project, "kind": doc.kind(), "id": doc.id() }),
    )?;
    let Some(read) = read.filter(|read| !read.is_null()) else {
        return Ok(None);
    };
    let title = reads
        .kinds()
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
        href: reads.pages().document(project, &doc),
        title,
        kind_label: kind_label.to_string(),
    }))
}

/// [`doc_ref_view`] for a review, or one of its comments.
///
/// Reviews render inline on their *target*'s detail page, never at a
/// page of their own — `/projects/{project}/reviews/{id}` has no HTML.
/// So the entry points at the page the review appears on, anchored to the
/// comment or the review's own summary. A change review has no document of
/// its own: it renders on the page of the item its plan implements
/// ([`crate::review_views::implemented_item`]), falling back to the project
/// page when no plan resolves.
fn review_ref_view(
    reads: &mut Reads<'_>,
    project: &str,
    id: &str,
    comment: Option<u32>,
) -> Result<Option<ReferencedByEntry>, ExtensionError> {
    let review = match reads.call(
        "review.show",
        json!({ "project": project, "review_id": id, "no_body": true }),
    ) {
        Ok(review) => review,
        Err(err) if err.class == ErrorClass::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let page = crate::review_views::review_page_target(reads, project, &review)?;
    let mut href = page.map_or_else(
        || format!("/projects/{project}"),
        |target| crate::review_views::target_href(reads.pages(), project, &target),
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
