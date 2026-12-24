//! Turns a document's `rdm:` links into what a page needs: a rendering
//! treatment per link ([`RenderAction`], which [`crate::markdown`]'s
//! `_with_links` entry points take) and the raw resolved data a HAL document
//! exposes (the `link resolve`/`link list` vocabulary).
//!
//! The resolution is the links extension's: [`resolve_texts`] hands every
//! text of a page to one `link.resolve-text` call, made however the caller
//! reaches the host ([`Reads`]), and classifies what comes back into
//! [`BodyLink`]s. Which page a link goes to is the server's to say
//! ([`Pages`]).

use rdm_host::{ExtensionError, Pages};
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::link::{CodeFragment, Link};
use serde_json::{Value, json};

use crate::hal::HalLink;
use crate::markdown::{BodyLink, RenderAction};

/// How a page reaches the host's operations: a server's session, or an
/// extension's nested calls.
pub trait Reads {
    /// Operation `op`'s output on `input`, or `None` when the host does not
    /// register `op`.
    ///
    /// # Errors
    ///
    /// The call's failure.
    fn optional(&mut self, op: &str, input: Value) -> Result<Option<Value>, ExtensionError>;

    /// The kinds of document the host registers.
    fn kinds(&self) -> &KindRegistry;
}

/// Resolves and classifies every `rdm:` link in each of `texts` (a text and
/// the stamped `commit` a code link in it defaults to), in one
/// `link.resolve-text` call: one list per text, in document order. A
/// document link goes to the document's page in `pages`, a code or commit
/// link to its permalink and to the source page of `pages`, if any.
///
/// A host without the links extension resolves nothing: every list is
/// empty, so each text renders as plain markdown.
///
/// # Errors
///
/// The call's failure.
///
/// # Examples
///
/// ```
/// use rdm_host::{ExtensionError, Pages};
/// use rdm_html::links::{Reads, resolve_texts};
/// use rdm_kernel::kind::KindRegistry;
/// use serde_json::Value;
///
/// /// A host without the links extension.
/// struct NoLinks(KindRegistry);
/// impl Reads for NoLinks {
///     fn optional(&mut self, _: &str, _: Value) -> Result<Option<Value>, ExtensionError> {
///         Ok(None)
///     }
///     fn kinds(&self) -> &KindRegistry {
///         &self.0
///     }
/// }
///
/// let pages = Pages::fallback("/projects/{project}/docs/{kind}/{id}");
/// let texts = [("[t](rdm:task/t)".to_string(), None)];
/// let links = resolve_texts(&mut NoLinks(KindRegistry::new()), "p", &texts, &pages).unwrap();
/// assert_eq!(links, [vec![]]);
/// ```
pub fn resolve_texts(
    reads: &mut impl Reads,
    project: &str,
    texts: &[(String, Option<String>)],
    pages: &Pages,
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
    let Some(output) = reads.optional(
        "link.resolve-text",
        json!({ "project": project, "texts": input }),
    )?
    else {
        return Ok(vec![Vec::new(); texts.len()]);
    };
    let kinds = reads.kinds();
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
pub fn resolve_text(
    reads: &mut impl Reads,
    project: &str,
    text: &str,
    commit: Option<&str>,
    pages: &Pages,
) -> Result<Vec<BodyLink>, ExtensionError> {
    let texts = [(text.to_string(), commit.map(str::to_string))];
    Ok(resolve_texts(reads, project, &texts, pages)?
        .pop()
        .unwrap_or_default())
}

/// Classifies one `link.resolve-text` entry into its [`BodyLink`].
fn classify(kinds: &KindRegistry, project: &str, entry: &Value, pages: &Pages) -> BodyLink {
    let offset = |key: &str| {
        entry[key]
            .as_u64()
            .and_then(|offset| usize::try_from(offset).ok())
            .unwrap_or_default()
    };
    let uri = entry["uri"].as_str().unwrap_or_default().to_string();
    let resolved = entry["resolved"].clone();
    let action = match resolved["kind"].as_str() {
        Some("item") => classify_item(kinds, project, &uri, entry, pages),
        Some("code") => classify_code(project, &resolved, pages),
        Some("commit") => classify_commit(project, &resolved, pages),
        _ => RenderAction::Broken {
            reason: resolved["reason"]
                .as_str()
                .unwrap_or("the link does not resolve")
                .to_string(),
        },
    };
    BodyLink {
        range: offset("start")..offset("end"),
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
/// (`rdm-status-<status>`) when it has one and its kind has a page of its
/// own in `pages`; any other target's class is the bare `rdm-link-item`.
fn classify_item(
    kinds: &KindRegistry,
    project: &str,
    uri: &str,
    entry: &Value,
    pages: &Pages,
) -> RenderAction {
    let Some((kind, id)) = entry["target"]
        .as_str()
        .and_then(|label| label.split_once('/'))
    else {
        return RenderAction::Broken {
            reason: "internal error: expected a document resolution".to_string(),
        };
    };
    let target = DocRef::new(kind, id);
    if entry["resolved"]["exists"] != Value::Bool(true) {
        let label = rdm_kernel::link::parse_in(kinds, uri)
            .ok()
            .and_then(|link| link.doc_label())
            .unwrap_or_else(|| target.label());
        return RenderAction::Broken {
            reason: format!("target not found: {label}"),
        };
    }
    let status = pages
        .contributes(kind)
        .then(|| entry["status"].as_str())
        .flatten();
    RenderAction::ItemLink {
        href: pages.document(project, &target),
        class: match status {
            Some(status) => format!("rdm-link-item rdm-status-{status}"),
            None => "rdm-link-item".to_string(),
        },
    }
}

/// The code link a code resolution (`link resolve`'s JSON) names.
fn code_link(resolved: &Value) -> Option<Link> {
    let path = resolved["path"].as_str()?.to_string();
    let rev = resolved["rev"].as_str().map(str::to_string);
    let fragment = match resolved["line"].as_u64() {
        Some(start) => Some(CodeFragment::Lines(
            u32::try_from(start).unwrap_or(u32::MAX),
            resolved["end_line"]
                .as_u64()
                .map(|end| u32::try_from(end).unwrap_or(u32::MAX)),
        )),
        None => resolved["heading"]
            .as_str()
            .map(|heading| CodeFragment::Heading(heading.to_string())),
    };
    Some(Link::Code {
        path,
        rev,
        fragment,
    })
}

/// Classifies a resolved code reference into its [`RenderAction`].
///
/// No filesystem/git verification happens here — a syntactically valid
/// code link always gets a permalink (when the project's `source` names a
/// forge URL) or the non-navigable styled span (otherwise), never a broken
/// span; path existence at that revision is `rdm link check`'s job.
fn classify_code(project: &str, resolved: &Value, pages: &Pages) -> RenderAction {
    let Some(link) = code_link(resolved) else {
        return RenderAction::Broken {
            reason: "internal error: expected a code resolution".to_string(),
        };
    };
    code_action(project, &link, resolved["web_url"].as_str(), pages)
}

/// Classifies a resolved commit reference (`rdm:src@<sha>`) into its
/// [`RenderAction`]: a `/commit/<sha>` permalink when the project's
/// `source` names a forge URL, else a non-navigable `commit <sha>` span.
/// As with [`classify_code`], no git verification happens here.
fn classify_commit(project: &str, resolved: &Value, pages: &Pages) -> RenderAction {
    let Some(rev) = resolved["rev"].as_str() else {
        return RenderAction::Broken {
            reason: "internal error: expected a commit resolution".to_string(),
        };
    };
    let link = Link::Commit {
        rev: rev.to_string(),
    };
    code_action(project, &link, resolved["web_url"].as_str(), pages)
}

/// The [`RenderAction`] of code or commit link `link` whose resolved
/// permalink is `web_url`, with the href of the page `pages` has for the
/// location, if it has one.
#[must_use]
pub fn code_action(
    project: &str,
    link: &Link,
    web_url: Option<&str>,
    pages: &Pages,
) -> RenderAction {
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
        annotations_href: pages.source(project, &link.to_string()),
    }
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

/// The `rdm:annotations` HAL links of a body: one per code or commit link
/// occurrence, deduplicated by href, titled with the occurrence's `rdm:`
/// URI.
#[must_use]
pub fn annotations_links(body_links: &[BodyLink]) -> Vec<HalLink> {
    let mut out: Vec<HalLink> = Vec::new();
    for link in body_links {
        if let RenderAction::CodeLink {
            annotations_href: Some(href),
            ..
        } = &link.action
            && !out.iter().any(|l| &l.href == href)
        {
            out.push(HalLink {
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
pub fn outgoing_link_views(body_links: &[BodyLink]) -> (Vec<HalLink>, Vec<Value>) {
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
            hal.push(HalLink {
                href,
                title: Some(link.uri.clone()),
                templated: None,
            });
        }
    }
    (hal, json)
}

#[cfg(test)]
mod tests {
    use rdm_host::PageOf;

    use super::*;
    use crate::markdown::render_markdown_with_links;

    /// A host answering `link.resolve-text` with `links` for each text.
    struct Canned {
        kinds: KindRegistry,
        links: Value,
        asked: Vec<Value>,
    }

    impl Canned {
        fn new(links: Value) -> Canned {
            Canned {
                kinds: KindRegistry::new(),
                links,
                asked: Vec::new(),
            }
        }
    }

    impl Reads for Canned {
        fn optional(&mut self, op: &str, input: Value) -> Result<Option<Value>, ExtensionError> {
            assert_eq!(op, "link.resolve-text");
            let texts = input["texts"].as_array().unwrap().len();
            self.asked.push(input);
            Ok(Some(json!(vec![json!({ "links": self.links }); texts])))
        }

        fn kinds(&self) -> &KindRegistry {
            &self.kinds
        }
    }

    /// A page for tasks, and for source locations when `source`.
    fn pages(source: bool) -> Pages {
        let pages = Pages::fallback("/any/{project}/{kind}/{id}").page(
            &PageOf::Document("task".to_string()),
            "/x/web/{project}/t/{task}",
        );
        if source {
            pages.page(&PageOf::Source, "/x/web/{project}/code")
        } else {
            pages
        }
    }

    /// The action of the one link `entry` describes.
    fn action(entry: Value, pages: &Pages) -> RenderAction {
        let links = resolve_text(&mut Canned::new(json!([entry])), "p", "", None, pages).unwrap();
        assert_eq!(links.len(), 1);
        links[0].action.clone()
    }

    fn item(target: &str, exists: bool) -> Value {
        json!({
            "start": 0, "end": 3, "uri": format!("rdm:{target}"), "target": target,
            "status": "open", "resolved": { "kind": "item", "exists": exists },
        })
    }

    #[test]
    fn a_document_link_goes_to_the_page_its_kind_has() {
        assert_eq!(
            action(item("task/fix", true), &pages(true)),
            RenderAction::ItemLink {
                href: "/x/web/p/t/fix".to_string(),
                class: "rdm-link-item rdm-status-open".to_string(),
            }
        );
        // No page of its own: the fallback, with no status to style.
        assert_eq!(
            action(item("plan/fix", true), &pages(true)),
            RenderAction::ItemLink {
                href: "/any/p/plan/fix".to_string(),
                class: "rdm-link-item".to_string(),
            }
        );
        assert_eq!(
            action(item("task/gone", false), &pages(true)),
            RenderAction::Broken {
                reason: "target not found: task/gone".to_string(),
            }
        );
    }

    #[test]
    fn a_code_link_without_a_source_page_has_no_annotations_link() {
        let code = json!({
            "start": 0, "end": 3, "uri": "rdm:src/a.rs",
            "resolved": { "kind": "code", "path": "a.rs", "rev": "abc", "line": 2, "web_url": null },
        });
        let commit = json!({
            "start": 0, "end": 3, "uri": "rdm:src@abc",
            "resolved": { "kind": "commit", "rev": "abc", "web_url": "https://e.org/commit/abc" },
        });
        let heading = json!({
            "start": 0, "end": 3, "uri": "rdm:src/g.md#usage",
            "resolved": { "kind": "code", "path": "g.md", "rev": "abc", "heading": "usage" },
        });
        for (entry, target) in [
            (code, "rdm%3Asrc/a.rs%40abc%23L2"),
            (heading, "rdm%3Asrc/g.md%40abc%23usage"),
            (commit, "rdm%3Asrc%40abc"),
        ] {
            let mut reads = Canned::new(json!([entry]));
            let text = "[x](rdm:src)";
            let with = resolve_text(&mut reads, "p", text, None, &pages(true)).unwrap();
            let href = format!("/x/web/p/code?target={target}");
            assert!(render_markdown_with_links(text, &with).contains(&href));
            assert_eq!(annotations_links(&with)[0].href, href);

            let without = resolve_text(&mut reads, "p", text, None, &pages(false)).unwrap();
            assert!(!render_markdown_with_links(text, &without).contains("annotations"));
            assert!(annotations_links(&without).is_empty());
        }
    }

    #[test]
    fn every_text_is_resolved_in_one_call_with_its_commit() {
        let mut reads = Canned::new(json!([item("task/fix", true)]));
        let texts = [
            ("a".to_string(), None),
            ("b".to_string(), Some("abc".to_string())),
        ];
        let links = resolve_texts(&mut reads, "p", &texts, &pages(true)).unwrap();
        assert_eq!(links.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(
            reads.asked,
            [json!({
                "project": "p",
                "texts": [{ "text": "a" }, { "text": "b", "commit": "abc" }],
            })]
        );
        assert!(
            resolve_texts(&mut reads, "p", &[], &pages(true))
                .unwrap()
                .is_empty()
        );
        assert_eq!(reads.asked.len(), 1);
    }
}
