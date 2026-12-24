//! `GET /projects/:project/annotations?target=<reference>` — what annotates a
//! code location.
//!
//! The one path-keyed resource: given a commit (`rdm:src@<sha>`) or a source
//! path (`rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`, or `#<heading>` in a
//! markdown file), it lists the documents and review comments that annotate it, exactly as `rdm backlinks <reference>`
//! does, from one call of the links extension's `link.annotations`. It
//! returns annotations only — never file contents: nothing here reads a file
//! through the source repository.

use rdm_host::{ErrorClass, ExtensionError, Pages};
use rdm_html::hal::{HalLink, HalResource};
use rdm_html::links::navigable_web_url;
use rdm_kernel::link::Link;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::annotation_views::annotation_page;
use crate::documents::referenced_by;
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer};
use crate::templates::{AnnotationsPage, WidenLink};

/// Query parameters of the annotations resource.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct AnnotationsQuery {
    /// The code location: `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`,
    /// `rdm:src/<path>.md[@<rev>]#<heading>` or `rdm:src@<sha>`, the `rdm:`
    /// prefix optional — the argument `rdm backlinks` takes for a
    /// source-side target.
    pub(crate) target: Option<String>,
}

/// The HAL data fields of the annotations resource.
#[derive(Serialize)]
struct AnnotationsData {
    /// The queried location, as `link.annotations` labels it.
    target: String,
    /// Why no source repository was read; absent when one was.
    #[serde(skip_serializing_if = "Option::is_none")]
    source_verification_skipped: Option<String>,
}

/// `GET /projects/:project/annotations?target=<reference>` — the documents
/// and review comments annotating a code location.
///
/// One content-negotiated handler over one `link.annotations` call:
/// HAL+JSON embeds its entries under `_embedded.annotations`; HTML lists
/// each with its pinned permalink, level and degradation, plus a
/// Referenced-by section.
///
/// With no readable source repository the response is still `200`, with
/// `source_verification_skipped` (HAL) or a notice (HTML) and no list.
pub(crate) fn get_annotations(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let query: AnnotationsQuery = request.query()?;
    let format = request.format();
    let Some(raw) = query.target.filter(|t| !t.trim().is_empty()) else {
        return Err(ExtensionError::new(
            "web.missing-target",
            "target query parameter is required: rdm:src/<path>[@<rev>][#L<a>-L<b>], rdm:src/<path>.md[@<rev>]#<heading> or rdm:src@<sha>",
            ErrorClass::InvalidInput,
        )
        .into());
    };
    let output = reads.call(
        "link.annotations",
        json!({ "project": project, "reference": raw }),
    )?;
    let annotations = output["annotations"].as_array().cloned();
    let referenced_by = match &annotations {
        Some(annotations) => referenced_by(reads, &project, annotations)?,
        None => Vec::new(),
    };
    let target = output["target"].as_str().unwrap_or_default().to_string();
    let source_note = output["source_note"].as_str().map(str::to_string);

    match format {
        Format::Data => {
            let backlinks = referenced_by
                .into_iter()
                .map(|r| HalLink {
                    href: r.href,
                    title: Some(r.title),
                    templated: None,
                })
                .collect();
            let code_links = annotations
                .iter()
                .flatten()
                .filter_map(|annotation| {
                    Some(HalLink {
                        href: navigable_web_url(annotation["web_url"].as_str())?,
                        title: annotation["link"].as_str().map(str::to_string),
                        templated: None,
                    })
                })
                .collect();
            let mut resource = HalResource::new(
                AnnotationsData {
                    target,
                    source_verification_skipped: source_note,
                },
                href(reads.pages(), &project, &raw),
            )
            .with_link("project", HalLink::new(format!("/projects/{project}")))
            .with_links("rdm:backlink", backlinks)
            .with_links("rdm:code", code_links);
            if let Some(annotations) = annotations {
                resource = resource.with_embedded("annotations", annotations);
            }
            respond::data(request, resource)
        }
        Format::Html => {
            let views = match &annotations {
                Some(annotations) => annotation_page(reads, &project, annotations)?,
                None => Vec::new(),
            };
            let widen = code_location(reads.kinds(), &raw)
                .map(|link| widen_links(reads.pages(), &project, &link))
                .unwrap_or_default();
            let page = AnnotationsPage {
                chrome: reads.chrome(Some(&project))?,
                target_label: target,
                widen,
                source_note,
                listed: annotations.is_some(),
                annotations: views,
                referenced_by,
                project,
            };
            respond::page(&page)
        }
    }
}

/// The code link `raw` (a `target` query value, the `rdm:` prefix
/// optional) names, when it names one.
fn code_location(kinds: &rdm_kernel::kind::KindRegistry, raw: &str) -> Option<Link> {
    let raw = raw.trim();
    let uri = if raw.starts_with("rdm:") {
        raw.to_string()
    } else {
        format!("rdm:{raw}")
    };
    rdm_kernel::link::parse_in(kinds, &uri)
        .ok()
        .filter(|link| matches!(link, Link::Code { .. }))
}

/// The page of source location `target`: this one.
fn href(pages: &Pages, project: &str, target: &str) -> String {
    pages.source(project, target).unwrap_or_default()
}

/// Links that widen a path query: "any revision" drops a `@rev`, "whole
/// file" drops a line range or a heading. A commit query has nothing to
/// widen.
fn widen_links(pages: &Pages, project: &str, target: &Link) -> Vec<WidenLink> {
    let Link::Code {
        path,
        rev,
        fragment,
    } = target
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if rev.is_some() {
        out.push(WidenLink {
            label: "any revision",
            href: href(
                pages,
                project,
                &Link::Code {
                    path: path.clone(),
                    rev: None,
                    fragment: fragment.clone(),
                }
                .to_string(),
            ),
        });
    }
    if fragment.is_some() {
        out.push(WidenLink {
            label: "whole file",
            href: href(
                pages,
                project,
                &Link::Code {
                    path: path.clone(),
                    rev: rev.clone(),
                    fragment: None,
                }
                .to_string(),
            ),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::PageOf;
    use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    use rdm_kernel::link::CodeFragment;

    fn pages() -> Pages {
        Pages::fallback("/docs/{kind}/{id}")
            .page(&PageOf::Source, "/projects/{project}/annotations")
    }

    fn decoded(href: &str) -> String {
        let (_, query) = href.split_once("?target=").unwrap();
        percent_encoding::percent_decode_str(query)
            .decode_utf8()
            .unwrap()
            .into_owned()
    }

    fn widened(target: &Link) -> Vec<(&'static str, String)> {
        widen_links(&pages(), "demo", target)
            .into_iter()
            .map(|w| (w.label, decoded(&w.href)))
            .collect()
    }

    fn code(rev: Option<&str>, lines: Option<(u32, Option<u32>)>) -> Link {
        Link::Code {
            path: "src/lib.rs".to_string(),
            rev: rev.map(str::to_string),
            fragment: lines.map(|(start, end)| CodeFragment::Lines(start, end)),
        }
    }

    #[test]
    fn widen_links_commit_target_has_nothing_to_widen() {
        let target = Link::Commit {
            rev: "abc1234".to_string(),
        };
        assert!(widen_links(&pages(), "demo", &target).is_empty());
    }

    #[test]
    fn a_query_value_without_the_rdm_prefix_names_its_code_location() {
        let mut kinds = KindRegistry::new();
        let task = KindSpec {
            name: "task",
            id: "{slug}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/tasks/{slug}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        };
        kinds.register(task).unwrap();
        assert_eq!(
            code_location(&kinds, "src/src/lib.rs@abc1234"),
            Some(code(Some("abc1234"), None))
        );
        assert_eq!(code_location(&kinds, "task/t"), None);
    }

    #[test]
    fn widen_links_whole_file_at_head_has_nothing_to_widen() {
        assert!(widen_links(&pages(), "demo", &code(None, None)).is_empty());
    }

    #[test]
    fn widen_links_rev_only_offers_any_revision() {
        assert_eq!(
            widened(&code(Some("abc1234"), None)),
            vec![("any revision", "rdm:src/src/lib.rs".to_string())]
        );
    }

    #[test]
    fn widen_links_lines_only_offers_whole_file() {
        assert_eq!(
            widened(&code(None, Some((2, Some(4))))),
            vec![("whole file", "rdm:src/src/lib.rs".to_string())]
        );
    }

    #[test]
    fn widen_links_rev_and_lines_drop_one_each() {
        assert_eq!(
            widened(&code(Some("abc1234"), Some((2, None)))),
            vec![
                ("any revision", "rdm:src/src/lib.rs#L2".to_string()),
                ("whole file", "rdm:src/src/lib.rs@abc1234".to_string()),
            ]
        );
    }

    #[test]
    fn widen_links_rev_and_heading_drop_one_each() {
        let target = Link::Code {
            path: "docs/guide.md".to_string(),
            rev: Some("abc1234".to_string()),
            fragment: Some(CodeFragment::Heading("usage".to_string())),
        };
        assert_eq!(
            widened(&target),
            vec![
                ("any revision", "rdm:src/docs/guide.md#usage".to_string()),
                ("whole file", "rdm:src/docs/guide.md@abc1234".to_string()),
            ]
        );
    }
}
