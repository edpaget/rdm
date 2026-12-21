//! Turns a document's `rdm:` links into what the browser needs: a rendering
//! treatment per link ([`RenderAction`], consumed by
//! [`crate::markdown`]'s `_with_links` render entry points) and the raw
//! resolved data the JSON API exposes (via `rdm_core::json`'s already
//! established `link resolve`/`link list` vocabulary).
//!
//! [`resolve_body_links`] is the one entry point: it walks a body's `rdm:`
//! links (via `rdm_kernel::link::extract_links_in`), resolves each against the
//! store (via `rdm_ext_links::ops::resolve_link`), and classifies the
//! result into a [`BodyLink`] carrying both views. Resolution of a repeated
//! link to the same item target is memoized per call, since a body may
//! reference the same target more than once.
//!
//! [`referenced_by`] is the inverse: given a target, it loads
//! `rdm_ext_links::ops::backlinks` and shapes each distinct referencing
//! document into a [`crate::templates::ReferencedByEntry`] for the
//! "Referenced by" section.

use std::ops::Range;

use rdm_core::item_ref::ItemRef;
use rdm_ext_links::Result;
use rdm_ext_links::ops::{ReferringDoc, Resolved};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::link::Link;
use rdm_kernel::store::Store;

use crate::templates::ReferencedByEntry;

/// The rendering treatment for one `rdm:` link occurrence, decoupled from
/// `rdm_ext_links`' exact [`Resolved`] shape so [`crate::markdown`] never has to
/// match on it directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderAction {
    /// A link to a roadmap/phase/task that exists: an anchor to its detail
    /// page, carrying a CSS class (a bare `rdm-link-item` for a roadmap
    /// target, `rdm-link-item rdm-status-<status>` for a phase/task target).
    ItemLink {
        /// Href of the target's detail page.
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
    /// A link that must never render as a live `<a>`: a dangling item
    /// target, or a destination that failed to parse.
    Broken {
        /// Why the link is broken, surfaced as the span's `title` attribute.
        reason: String,
    },
}

/// One `rdm:` link found in a body, resolved and classified.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyLink {
    /// Byte range of the link within the (pristine) body it was found in.
    pub range: Range<usize>,
    /// The raw `rdm:` URI text (reconstructed via [`Link::to_string`] for a
    /// successfully parsed link, or the original text for a malformed one).
    pub uri: String,
    /// The plan-repo-relative path to the target document, for an
    /// [`ItemRef`] link that resolved (mirrors `rdm-cli`'s `link
    /// resolve`/`link list` JSON shape, which needs this alongside
    /// [`Resolved`] — see [`rdm_ext_links::json::resolved_to_json`]'s doc
    /// comment for why `Resolved` itself doesn't carry it).
    pub item_path: Option<String>,
    /// The raw resolution outcome, for JSON serialization via
    /// [`rdm_ext_links::json::resolved_to_json`].
    pub resolved: Resolved,
    /// The rendering treatment for this occurrence.
    pub action: RenderAction,
}

/// Resolves and classifies every `rdm:` link in `body`, in document order.
///
/// `containing_commit` is the containing document's stamped `commit` (a
/// `Phase`/`Task`'s `commit` field) — `None` for a roadmap or review body,
/// neither of which carries one — used only for a code link's revision
/// default, per [`rdm_ext_links::ops::resolve_code_link`].
///
/// Resolution of a repeated link to the same item target is memoized by the
/// link's whole URI, so a body linking the same task twice does not load it
/// twice, and a link to a review and a link to one of its comments are
/// resolved apart: the comment can be missing from a review that exists.
///
/// # Errors
///
/// Propagates any error from `rdm_ext_links::ops::resolve_link` — see its
/// documentation (a project-load failure for a code link; a store failure
/// while normalizing a numeric phase stem for an item link).
pub fn resolve_body_links(
    kinds: &'static KindRegistry,
    store: &impl Store,
    project: &str,
    containing_commit: Option<&str>,
    body: &str,
) -> Result<Vec<BodyLink>> {
    let (links, diagnostics) = rdm_kernel::link::extract_links_in(kinds, body);

    let mut item_cache: std::collections::HashMap<
        String,
        (Option<String>, Resolved, RenderAction),
    > = std::collections::HashMap::new();

    let mut out = Vec::with_capacity(links.len() + diagnostics.len());
    for (range, link) in links {
        let uri = link.to_string();
        let (item_path, resolved, action) = match &link {
            Link::Doc(target) | Link::Part { doc: target, .. } => {
                if let Some(cached) = item_cache.get(&uri) {
                    cached.clone()
                } else {
                    let resolved = rdm_ext_links::ops::resolve_link(
                        kinds,
                        store,
                        project,
                        containing_commit,
                        &link,
                    )?;
                    let item_path =
                        rdm_ext_links::ops::item_ref_path(kinds, store, project, target)
                            .ok()
                            .map(|p| p.to_string());
                    let action = classify_item(store, project, &link, &resolved);
                    let entry = (item_path, resolved, action);
                    item_cache.insert(uri.clone(), entry.clone());
                    entry
                }
            }
            Link::Code { .. } => {
                let resolved = rdm_ext_links::ops::resolve_link(
                    kinds,
                    store,
                    project,
                    containing_commit,
                    &link,
                )?;
                let action = classify_code(project, &resolved);
                (None, resolved, action)
            }
            Link::Commit { .. } => {
                let resolved = rdm_ext_links::ops::resolve_link(
                    kinds,
                    store,
                    project,
                    containing_commit,
                    &link,
                )?;
                let action = classify_commit(project, &resolved);
                (None, resolved, action)
            }
        };
        out.push(BodyLink {
            range,
            uri,
            item_path,
            resolved,
            action,
        });
    }

    for diag in diagnostics {
        let reason = diag.error.to_string();
        out.push(BodyLink {
            range: diag.range,
            uri: diag.uri,
            item_path: None,
            resolved: Resolved::Broken {
                reason: reason.clone(),
            },
            action: RenderAction::Broken { reason },
        });
    }

    out.sort_by_key(|l| l.range.start);
    Ok(out)
}

/// [`resolve_body_links`] for a generic document page: every `rdm:`
/// document link (and part link) points at its target's generic document
/// page, `/projects/{project}/docs/{kind}/{id}`, or is
/// [`RenderAction::Broken`] when the target does not exist; a code or
/// commit link renders as it does on every other page.
///
/// # Errors
///
/// As [`resolve_body_links`].
pub fn docs_body_links(
    kinds: &'static KindRegistry,
    store: &impl Store,
    project: &str,
    body: &str,
) -> Result<Vec<BodyLink>> {
    let (links, diagnostics) = rdm_kernel::link::extract_links_in(kinds, body);
    let mut out = Vec::with_capacity(links.len() + diagnostics.len());
    for (range, link) in links {
        let resolved = rdm_ext_links::ops::resolve_link(kinds, store, project, None, &link)?;
        let action = match (&link, &resolved) {
            (Link::Code { .. }, _) => classify_code(project, &resolved),
            (Link::Commit { .. }, _) => classify_commit(project, &resolved),
            (
                _,
                Resolved::Item {
                    target,
                    exists: true,
                },
            ) => RenderAction::ItemLink {
                href: crate::review_views::docs_href(project, target.kind(), target.id()),
                class: "rdm-link-item".to_string(),
            },
            (_, Resolved::Item { target, .. }) => RenderAction::Broken {
                reason: format!(
                    "target not found: {}",
                    link.doc_label().unwrap_or_else(|| target.label())
                ),
            },
            _ => RenderAction::Broken {
                reason: "internal error: expected an item resolution".to_string(),
            },
        };
        out.push(BodyLink {
            range,
            uri: link.to_string(),
            item_path: None,
            resolved,
            action,
        });
    }
    for diag in diagnostics {
        let reason = diag.error.to_string();
        out.push(BodyLink {
            range: diag.range,
            uri: diag.uri,
            item_path: None,
            resolved: Resolved::Broken {
                reason: reason.clone(),
            },
            action: RenderAction::Broken { reason },
        });
    }
    out.sort_by_key(|l| l.range.start);
    Ok(out)
}

/// Classifies `link`, an item reference resolved to `resolved`, into its
/// [`RenderAction`].
///
/// A dangling target (`exists: false`) is always [`RenderAction::Broken`],
/// its reason naming what the link does: the document, or the one part of
/// it (`review/<id>#c<n>`).
/// An existing target gets an [`RenderAction::ItemLink`] whose class
/// carries the target's status (`rdm-status-<status>`) for a phase or task;
/// a roadmap target has no status field, and a plan, review or run target
/// has no page of its own (it links to its generic document page), so
/// their class is the bare `rdm-link-item`.
fn classify_item(
    store: &impl Store,
    project: &str,
    link: &Link,
    resolved: &Resolved,
) -> RenderAction {
    let Resolved::Item { target, exists } = resolved else {
        // `resolve_link` only ever returns `Resolved::Item` for a
        // `Link::Doc` or `Link::Part` — see its doc comment.
        return RenderAction::Broken {
            reason: "internal error: expected an item resolution".to_string(),
        };
    };
    if !exists {
        return RenderAction::Broken {
            reason: format!(
                "target not found: {}",
                link.doc_label().unwrap_or_else(|| target.label())
            ),
        };
    }
    let href = crate::review_views::doc_detail_href(project, target);
    let class = match ItemRef::from_doc_ref(target) {
        Some(ItemRef::Roadmap { .. }) => "rdm-link-item".to_string(),
        Some(ItemRef::Phase { roadmap, stem }) => item_status_class(
            rdm_ext_roadmaps::io::resolve_phase_stem(store, project, &roadmap, &stem)
                .ok()
                .and_then(|resolved_stem| {
                    rdm_ext_roadmaps::io::load_phase(store, project, &roadmap, &resolved_stem).ok()
                })
                .map(|doc| doc.frontmatter.status.to_string()),
        ),
        Some(ItemRef::Task { slug }) => item_status_class(
            rdm_ext_tasks::io::load_task(store, project, &slug)
                .ok()
                .map(|doc| doc.frontmatter.status.to_string()),
        ),
        // A plan has a status, but no page of its own: it links to its
        // generic document page with the bare item class, as a review or a
        // run does.
        Some(ItemRef::Plan { .. }) | None => "rdm-link-item".to_string(),
    };
    RenderAction::ItemLink { href, class }
}

/// Builds an item link's CSS class from an optional status string:
/// `rdm-link-item rdm-status-<status>` when known, else the bare
/// `rdm-link-item` (a load failure between the existence check and here, or
/// a target kind with no status field).
fn item_status_class(status: Option<String>) -> String {
    match status {
        Some(status) => format!("rdm-link-item rdm-status-{status}"),
        None => "rdm-link-item".to_string(),
    }
}

/// Classifies a resolved code reference into its [`RenderAction`].
///
/// No filesystem/git verification happens here — a syntactically valid
/// code link always gets a permalink (when the project's `source` names a
/// forge URL) or the non-navigable styled span (otherwise), never a broken
/// span; path existence at that revision is `rdm link check`'s job. Either
/// way it carries the href of the annotations page for the location it
/// resolves to.
fn classify_code(project: &str, resolved: &Resolved) -> RenderAction {
    let Resolved::Code {
        path,
        rev,
        lines,
        web_url,
    } = resolved
    else {
        return RenderAction::Broken {
            reason: "internal error: expected a code resolution".to_string(),
        };
    };
    let no_link_display = match rev {
        Some(rev) => format!("{path}@{rev}"),
        None => path.clone(),
    };
    let as_resolved = Link::Code {
        path: path.clone(),
        rev: rev.clone(),
        lines: *lines,
    };
    RenderAction::CodeLink {
        web_url: navigable_web_url(web_url.as_deref()),
        no_link_display,
        annotations_href: Some(annotations_href(project, &as_resolved)),
    }
}

/// Classifies a resolved commit reference (`rdm:src@<sha>`) into its
/// [`RenderAction`]: a `/commit/<sha>` permalink when the project's
/// `source` names a forge URL, else a non-navigable `commit <sha>` span.
/// As with [`classify_code`], no git verification happens here.
fn classify_commit(project: &str, resolved: &Resolved) -> RenderAction {
    let Resolved::Commit { rev, web_url } = resolved else {
        return RenderAction::Broken {
            reason: "internal error: expected a commit resolution".to_string(),
        };
    };
    RenderAction::CodeLink {
        web_url: navigable_web_url(web_url.as_deref()),
        no_link_display: format!("commit {rev}"),
        annotations_href: Some(annotations_href(
            project,
            &Link::Commit { rev: rev.clone() },
        )),
    }
}

/// A resolved permalink the browser can actually follow, or `None`.
///
/// Core builds a permalink by concatenating the project's `source.repo`
/// with `/blob/…` or `/commit/…`. The server can only *read* a source
/// repository that is a local directory, and then that concatenation is a
/// filesystem path — an `href` that would 404 against the server's own
/// origin. So anything that is not an `http://` or `https://` URL renders
/// as the non-navigable span instead. This is presentation only: core's
/// [`Resolved`], and the raw `_embedded.links` JSON, keep the value as is.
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

/// The navigable forge permalink of one code location, when the project's
/// `source` names a forge URL — the same resolution and the same
/// [`navigable_web_url`] rule body links get.
///
/// # Errors
///
/// Propagates `rdm_ext_links::ops::resolve_link` failures (a project
/// that fails to load).
pub fn code_permalink(
    kinds: &'static KindRegistry,
    store: &impl Store,
    project: &str,
    link: &Link,
) -> Result<Option<String>> {
    let resolved = rdm_ext_links::ops::resolve_link(kinds, store, project, None, link)?;
    Ok(match resolved {
        Resolved::Code { web_url, .. } | Resolved::Commit { web_url, .. } => {
            navigable_web_url(web_url.as_deref())
        }
        _ => None,
    })
}

/// Shapes the distinct documents behind a list of code annotations into
/// "Referenced by" entries, in core's order — the document-level view of
/// the annotations page, and the source of its HAL `rdm:backlink` links.
///
/// A document that no longer loads is skipped, like [`referenced_by`].
#[must_use]
pub fn annotators_referenced_by(
    store: &impl Store,
    project: &str,
    annotations: &[rdm_ext_links::ops::CodeAnnotation],
) -> Vec<ReferencedByEntry> {
    let mut seen: Vec<&ReferringDoc> = Vec::new();
    let mut out = Vec::new();
    for annotation in annotations {
        if seen.contains(&&annotation.document) {
            continue;
        }
        seen.push(&annotation.document);
        if let Some(view) = doc_ref_view(store, project, &annotation.document) {
            out.push(view);
        }
    }
    out
}

/// Builds the JSON-API views of a body's resolved outgoing links: a HAL
/// link per occurrence that has a navigable href (an item link, or a code
/// link with a `web_url`; a broken link or a no-source code link is omitted
/// from this array, since there is nothing sensible to navigate to), and
/// the raw per-occurrence JSON in `rdm-cli`'s `link resolve`/`link list`
/// vocabulary (via `rdm_ext_links::json::resolved_to_json`), for every
/// occurrence including broken ones.
#[must_use]
pub fn outgoing_link_views(
    body_links: &[BodyLink],
) -> (Vec<crate::hal::HalLink>, Vec<serde_json::Value>) {
    let mut hal = Vec::new();
    let mut json = Vec::new();
    for link in body_links {
        let resolved_json =
            rdm_ext_links::json::resolved_to_json(&link.resolved, link.item_path.as_deref());
        json.push(
            serde_json::to_value(rdm_ext_links::json::outgoing_link_to_json(
                &link.uri,
                resolved_json,
            ))
            .expect("OutgoingLinkJson always serializes"),
        );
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

/// Builds the JSON-API views of `target`'s backlinks: a HAL link per
/// distinct referencing document (reusing [`referenced_by`]'s href/title),
/// and the raw per-occurrence JSON in `rdm-cli`'s `backlinks` vocabulary
/// (via `rdm_ext_links::json::backlink_entry_to_json`) — one entry per
/// occurrence, undeduplicated, matching the CLI.
///
/// # Errors
///
/// Propagates `rdm_ext_links::ops::backlinks` failures — see its
/// documentation.
pub fn backlink_views(
    kinds: &'static KindRegistry,
    store: &impl Store,
    project: &str,
    target: &ItemRef,
) -> Result<(Vec<crate::hal::HalLink>, Vec<serde_json::Value>)> {
    let entries = rdm_ext_links::ops::backlinks(
        kinds,
        store,
        project,
        &rdm_ext_links::ops::BacklinkTarget::Item(target.doc_ref()),
    )?;
    let json = entries
        .iter()
        .map(|e| {
            serde_json::to_value(rdm_ext_links::json::backlink_entry_to_json(e))
                .expect("BacklinkEntryJson always serializes")
        })
        .collect();
    let hal = referenced_by(kinds, store, project, target)?
        .into_iter()
        .map(|v| crate::hal::HalLink {
            href: v.href,
            title: Some(v.title),
            templated: None,
        })
        .collect();
    Ok((hal, json))
}

/// Loads, resolves, and shapes every distinct document referencing `target`
/// into a "Referenced by" entry, in [`ReferringDoc`]'s canonical order.
///
/// Occurrences are deduplicated by referencing document, so a document
/// linking `target` more than once appears once. A referencing document
/// that fails to load (deleted between the backlink scan and now) is
/// silently skipped.
///
/// # Errors
///
/// Propagates `rdm_ext_links::ops::backlinks` failures — see its
/// documentation.
pub fn referenced_by(
    kinds: &'static KindRegistry,
    store: &impl Store,
    project: &str,
    target: &ItemRef,
) -> Result<Vec<ReferencedByEntry>> {
    let entries = rdm_ext_links::ops::backlinks(
        kinds,
        store,
        project,
        &rdm_ext_links::ops::BacklinkTarget::Item(target.doc_ref()),
    )?;
    let mut seen: Vec<ReferringDoc> = Vec::new();
    let mut out = Vec::new();
    for entry in entries {
        if seen.contains(&entry.document) {
            continue;
        }
        seen.push(entry.document.clone());
        if let Some(view) = doc_ref_view(store, project, &entry.document) {
            out.push(view);
        }
    }
    Ok(out)
}

/// Loads `doc` and builds its "Referenced by" entry, or `None` if it no
/// longer exists/loads.
pub(crate) fn doc_ref_view(
    store: &impl Store,
    project: &str,
    doc: &ReferringDoc,
) -> Option<ReferencedByEntry> {
    match doc.doc().kind() {
        "review" => review_ref_view(store, project, doc),
        _ => item_ref_view(store, project, doc),
    }
}

/// [`doc_ref_view`] for a roadmap, phase, task or plan.
fn item_ref_view(
    store: &impl Store,
    project: &str,
    doc: &ReferringDoc,
) -> Option<ReferencedByEntry> {
    match ItemRef::from_doc_ref(doc.doc())? {
        ItemRef::Roadmap { roadmap } => {
            let d = rdm_ext_roadmaps::io::load_roadmap(store, project, &roadmap).ok()?;
            Some(ReferencedByEntry {
                href: crate::review_views::item_detail_href(
                    project,
                    &ItemRef::Roadmap {
                        roadmap: roadmap.clone(),
                    },
                ),
                title: d.frontmatter.title,
                kind_label: "Roadmap".to_string(),
            })
        }
        ItemRef::Phase { roadmap, stem } => {
            let d = rdm_ext_roadmaps::io::load_phase(store, project, &roadmap, &stem).ok()?;
            Some(ReferencedByEntry {
                href: crate::review_views::item_detail_href(
                    project,
                    &ItemRef::Phase {
                        roadmap: roadmap.clone(),
                        stem: stem.clone(),
                    },
                ),
                title: format!("Phase {}: {}", d.frontmatter.phase, d.frontmatter.title),
                kind_label: "Phase".to_string(),
            })
        }
        ItemRef::Task { slug } => {
            let d = rdm_ext_tasks::io::load_task(store, project, &slug).ok()?;
            Some(ReferencedByEntry {
                href: crate::review_views::item_detail_href(
                    project,
                    &ItemRef::Task { slug: slug.clone() },
                ),
                title: d.frontmatter.title,
                kind_label: "Task".to_string(),
            })
        }
        ItemRef::Plan { slug } => {
            let d = rdm_ext_plans::io::load_plan(store, project, &slug).ok()?;
            Some(ReferencedByEntry {
                href: crate::review_views::item_detail_href(
                    project,
                    &ItemRef::Plan { slug: slug.clone() },
                ),
                title: d.frontmatter.title,
                kind_label: "Plan".to_string(),
            })
        }
    }
}

/// [`doc_ref_view`] for a review, or one of its comments.
fn review_ref_view(
    store: &impl Store,
    project: &str,
    doc: &ReferringDoc,
) -> Option<ReferencedByEntry> {
    let id = doc.doc().id();
    let comment = doc.part();
    let d = rdm_ext_reviews::io::load_review(store, project, id).ok()?;
    // Reviews render inline on their *target*'s detail page (see
    // `review_views::cross_link`), never at a standalone HTML
    // route -- `/projects/{project}/reviews/{id}` is JSON-only
    // (`handlers::reviews::get_review`). Point at the page the
    // review actually appears on, anchored to the comment or the
    // review's own summary. A change review has no document of its
    // own: it renders on the page of the item its plan implements
    // (`review_views::implemented_item`), falling back to the
    // project page when no plan resolves.
    let page_target = match &d.frontmatter.target {
        rdm_core::model::ReviewTarget::Change { .. } => {
            crate::review_views::implemented_item(store, project, &d.frontmatter)
                .unwrap_or_else(|| d.frontmatter.target.clone())
        }
        other => other.clone(),
    };
    let mut href = crate::review_views::target_detail_href(project, &page_target);
    match comment {
        Some(c) => href.push_str(&format!("#comment-{id}-c{c}")),
        None => href.push_str(&format!("#review-{id}")),
    }
    Some(ReferencedByEntry {
        href,
        title: format!("Review by {}", d.frontmatter.author),
        kind_label: "Review".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::Priority;
    use rdm_extkit::test_support::seed::SeedTask;
    use rdm_store_fs::FsStore;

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
        rdm_ext_plans::ops::create_plan(
            &mut crate::host::hosted(store, &mut crate::test_host().host()),
            rdm_ext_plans::ops::CreatePlan {
                project: "demo",
                slug,
                title,
                implements: rdm_core::model::ReviewTarget::from(ItemRef::Task {
                    slug: implements_task.to_string(),
                }),
                supersedes: None,
                body: Some(body),
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(store).unwrap();
    }

    #[test]
    fn item_link_to_existing_task_gets_status_class() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "fix-bug", "Fix bug");
        let body = "See [the task](rdm:task/fix-bug) for details.";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(
            matches!(&links[0].action, RenderAction::Broken { reason } if reason.contains("does-not-exist"))
        );
    }

    #[test]
    fn malformed_link_is_broken() {
        let (_dir, store) = tmp_store();
        let body = "See [bad](rdm:foo/bar).";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
        assert_eq!(links.len(), 1);
        assert!(matches!(&links[0].action, RenderAction::Broken { .. }));
    }

    #[test]
    fn code_link_without_source_has_no_web_url() {
        let (_dir, store) = tmp_store();
        let body = "See [src](rdm:src/a/b.rs#L5).";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links =
            resolve_body_links(crate::test_kinds(), &store, "demo", Some(&sha), body).unwrap();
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
        let links = resolve_body_links(
            crate::test_kinds(),
            &store,
            "demo",
            Some(&"c".repeat(40)),
            body,
        )
        .unwrap();
        let href = annotations_href_of(&links[0].action).expect("an annotations href");
        assert_eq!(decoded_target(&href), "rdm:src/a+b/c.rs@v1.0");
    }

    #[test]
    fn commit_link_gets_an_annotations_href() {
        let (_dir, store) = tmp_store();
        let body = "Landed in [c](rdm:src@a1b2c3d).";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
        let href = annotations_href_of(&links[0].action).expect("an annotations href");
        assert_eq!(decoded_target(&href), "rdm:src@a1b2c3d");
    }

    #[test]
    fn broken_link_gets_no_annotations_href() {
        let (_dir, store) = tmp_store();
        let body = "Landed in [c](rdm:src@).";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
        assert_eq!(links.len(), 2);
        for link in &links {
            assert!(
                matches!(&link.action, RenderAction::CodeLink { web_url: None, .. }),
                "{:?}",
                link.action
            );
            // The raw resolution keeps core's value untouched.
            assert!(
                rdm_ext_links::json::resolved_to_json(&link.resolved, None)
                    .web_url
                    .is_some()
            );
        }
    }

    #[test]
    fn annotations_links_dedupe_by_href() {
        let (_dir, store) = tmp_store();
        let body = "[a](rdm:src@a1b2c3d) [b](rdm:src@a1b2c3d) [c](rdm:src/x.rs) [d](rdm:task/nope)";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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

    /// `code_permalink` — the source of the annotations resource's HAL
    /// `rdm:code` relation — yields the forge blob/commit URL for an
    /// `https://` `source.repo`.
    #[test]
    fn code_permalink_with_forge_source_yields_blob_and_commit_urls() {
        let (_dir, mut store) = tmp_store();
        seed_project_source(&mut store, "demo", "https://github.com/acme/demo");
        let code = Link::Code {
            path: "src/lib.rs".to_string(),
            rev: Some("abc1234".to_string()),
            lines: Some((2, Some(4))),
        };
        assert_eq!(
            code_permalink(crate::test_kinds(), &store, "demo", &code)
                .unwrap()
                .as_deref(),
            Some("https://github.com/acme/demo/blob/abc1234/src/lib.rs#L2-L4")
        );
        let commit = Link::Commit {
            rev: "abc1234".to_string(),
        };
        assert_eq!(
            code_permalink(crate::test_kinds(), &store, "demo", &commit)
                .unwrap()
                .as_deref(),
            Some("https://github.com/acme/demo/commit/abc1234")
        );
    }

    /// A local-directory `source.repo` yields a filesystem path from core,
    /// which is not navigable: `code_permalink` gives `None` for both kinds.
    #[test]
    fn code_permalink_with_local_path_source_yields_none() {
        let (_dir, mut store) = tmp_store();
        seed_project_source(&mut store, "demo", "/srv/checkouts/demo");
        for link in [
            Link::Code {
                path: "src/lib.rs".to_string(),
                rev: Some("abc1234".to_string()),
                lines: Some((2, None)),
            },
            Link::Commit {
                rev: "abc1234".to_string(),
            },
        ] {
            assert_eq!(
                code_permalink(crate::test_kinds(), &store, "demo", &link).unwrap(),
                None
            );
        }
    }

    #[test]
    fn code_link_with_source_resolves_to_live_github_permalink_html() {
        let (_dir, mut store) = tmp_store();
        seed_project_source(&mut store, "demo", "https://github.com/acme/demo");

        let body = "See [src](rdm:src/a/b.rs@abc123#L5-L12) for details.";
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].action, links[1].action);
    }

    #[test]
    fn a_review_and_each_of_its_comments_are_resolved_apart() {
        let (_dir, mut store) = tmp_store();
        seed_task(&mut store, "reviewed-task", "Reviewed task");
        let review = rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "ed",
                target: rdm_core::model::ReviewTarget::from(ItemRef::Task {
                    slug: "reviewed-task".to_string(),
                }),
                body: None,
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let id = review.frontmatter.id.clone();
        rdm_ext_reviews::ops::add_comment(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &id,
                body: "A comment.",
                doc: None,
                anchor: None,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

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
            let links =
                resolve_body_links(crate::test_kinds(), &store, "demo", None, &body).unwrap();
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
        let entries = referenced_by(
            crate::test_kinds(),
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-bug".to_string(),
            },
        )
        .unwrap();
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

        let review = rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::CreateReview {
                project: "demo",
                author: "ed",
                target: rdm_core::model::ReviewTarget::from(ItemRef::Task {
                    slug: "reviewed-task".to_string(),
                }),
                body: None,
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let review_id = review.frontmatter.id.clone();
        rdm_ext_reviews::ops::add_comment(
            &mut crate::host::hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &review_id,
                body: "See [the other task](rdm:task/fix-bug).",
                doc: None,
                anchor: None,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        // The review targets `reviewed-task`, so its comment must show up
        // as a "Referenced by" entry on `fix-bug`'s page, pointing at a
        // real HTML anchor on the REVIEW'S TARGET's detail page -- never
        // the JSON-only `/reviews/{id}` route.
        let entries = referenced_by(
            crate::test_kinds(),
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-bug".to_string(),
            },
        )
        .unwrap();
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
        let entries = referenced_by(
            crate::test_kinds(),
            &store,
            "demo",
            &ItemRef::Task {
                slug: "lonely".to_string(),
            },
        )
        .unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let links = resolve_body_links(crate::test_kinds(), &store, "demo", None, body).unwrap();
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
        let entries = referenced_by(
            crate::test_kinds(),
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-bug".to_string(),
            },
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind_label, "Plan");
        assert_eq!(entries[0].title, "Implement fix");
        assert_eq!(entries[0].href, "/projects/demo/docs/plan/impl-fix-bug");
    }
}
