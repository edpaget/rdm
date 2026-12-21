//! `GET /projects/:project/annotations?target=<reference>` — what annotates a
//! code location.
//!
//! The one path-keyed resource: given a commit (`rdm:src@<sha>`) or a source
//! path (`rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`), it lists the documents and
//! review comments that annotate it, exactly as `rdm backlinks <reference>`
//! does, from one call of the links extension's `link.annotations`. It
//! returns annotations only — never file contents: nothing here reads a file
//! through the source repository.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use rdm_kernel::link::Link;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::content_type::ResponseFormat;
use crate::error::problem_response;
use crate::extract::hal_response;
use crate::hal::{HalLink, HalResource};
use crate::host::{RequestCall, request_actor};
use crate::problem::ProblemDetail;
use crate::state::AppState;
use crate::templates::{AnnotationsPage, ReferencedByEntry, WidenLink};

/// Query parameters of the annotations resource.
#[derive(Debug, Deserialize, Default)]
pub struct AnnotationsQuery {
    /// The code location: `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` or
    /// `rdm:src@<sha>`, the `rdm:` prefix optional — the argument
    /// `rdm backlinks` takes for a source-side target.
    pub target: Option<String>,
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

/// What the annotations page reads in one session.
struct Read {
    output: Value,
    referenced_by: Vec<ReferencedByEntry>,
    views: Vec<crate::annotation_views::AnnotationView>,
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
pub async fn get_annotations(
    format: ResponseFormat,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Query(query): Query<AnnotationsQuery>,
) -> Result<Response, Response> {
    let Some(raw) = query.target.filter(|t| !t.trim().is_empty()) else {
        return Err(problem_response(
            ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(
                    "target query parameter is required: rdm:src/<path>[@<rev>][#L<a>-L<b>] or rdm:src@<sha>"
                        .to_string(),
                ),
                instance: None,
            },
            format,
        ));
    };
    let request = RequestCall::new(&project, request_actor(&headers));
    let (session_project, reference) = (project.clone(), raw.clone());
    let read = state
        .run(format, request, move |session| {
            let project = session_project;
            let output = session
                .call(
                    "link.annotations",
                    json!({ "project": project, "reference": reference }),
                )?
                .output;
            let annotations = output["annotations"].as_array().cloned();
            let referenced_by = match &annotations {
                Some(a) => crate::link_render::referenced_by(session, &project, a)?,
                None => Vec::new(),
            };
            let views = match (&annotations, format) {
                (Some(a), ResponseFormat::Html) => {
                    crate::annotation_views::annotation_page(session, &project, a)?
                }
                _ => Vec::new(),
            };
            Ok(Read {
                output,
                referenced_by,
                views,
            })
        })
        .await?;
    let target = read.output["target"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let source_note = read.output["source_note"].as_str().map(str::to_string);
    let annotations = read.output["annotations"].as_array().cloned();

    match format {
        ResponseFormat::HalJson => {
            let backlinks = read
                .referenced_by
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
                        href: crate::link_render::navigable_web_url(
                            annotation["web_url"].as_str(),
                        )?,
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
                crate::link_render::annotations_href_for(&project, &raw),
            )
            .with_link("project", HalLink::new(format!("/projects/{project}")))
            .with_links("rdm:backlink", backlinks)
            .with_links("rdm:code", code_links);
            if let Some(annotations) = annotations {
                resource = resource.with_embedded("annotations", annotations);
            }
            Ok(hal_response(resource))
        }
        ResponseFormat::Html => {
            let widen = code_location(state.kinds(), &raw)
                .map(|link| widen_links(&project, &link))
                .unwrap_or_default();
            let page = AnnotationsPage {
                target_label: target,
                widen,
                source_note,
                listed: annotations.is_some(),
                annotations: read.views,
                referenced_by: read.referenced_by,
                project,
            };
            Ok((
                [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                page.render().expect("template rendering cannot fail"),
            )
                .into_response())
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

/// Links that widen a path query: "any revision" drops a `@rev`, "whole
/// file" drops a line range. A commit query has nothing to widen.
fn widen_links(project: &str, target: &Link) -> Vec<WidenLink> {
    let Link::Code { path, rev, lines } = target else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if rev.is_some() {
        out.push(WidenLink {
            label: "any revision",
            href: crate::link_render::annotations_href(
                project,
                &Link::Code {
                    path: path.clone(),
                    rev: None,
                    lines: *lines,
                },
            ),
        });
    }
    if lines.is_some() {
        out.push(WidenLink {
            label: "whole file",
            href: crate::link_render::annotations_href(
                project,
                &Link::Code {
                    path: path.clone(),
                    rev: rev.clone(),
                    lines: None,
                },
            ),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(href: &str) -> String {
        let (_, query) = href.split_once("?target=").unwrap();
        percent_encoding::percent_decode_str(query)
            .decode_utf8()
            .unwrap()
            .into_owned()
    }

    fn widened(target: &Link) -> Vec<(&'static str, String)> {
        widen_links("demo", target)
            .into_iter()
            .map(|w| (w.label, decoded(&w.href)))
            .collect()
    }

    fn code(rev: Option<&str>, lines: Option<(u32, Option<u32>)>) -> Link {
        Link::Code {
            path: "src/lib.rs".to_string(),
            rev: rev.map(str::to_string),
            lines,
        }
    }

    #[test]
    fn widen_links_commit_target_has_nothing_to_widen() {
        let target = Link::Commit {
            rev: "abc1234".to_string(),
        };
        assert!(widen_links("demo", &target).is_empty());
    }

    #[test]
    fn a_query_value_without_the_rdm_prefix_names_its_code_location() {
        assert_eq!(
            code_location(crate::test_kinds(), "src/src/lib.rs@abc1234"),
            Some(code(Some("abc1234"), None))
        );
        assert_eq!(code_location(crate::test_kinds(), "task/t"), None);
    }

    #[test]
    fn widen_links_whole_file_at_head_has_nothing_to_widen() {
        assert!(widen_links("demo", &code(None, None)).is_empty());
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
}
