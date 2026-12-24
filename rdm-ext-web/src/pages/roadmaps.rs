//! The roadmap list and roadmap page, and the writes of a roadmap.

use rdm_html::hal::{HalLink, HalResource};
use rdm_html::markdown::{render_markdown_annotated_with_links, render_markdown_with_links};
use rdm_kernel::kind::DocRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::phases::carries_tag;
use super::tasks::open_counts;
use super::{conflicting_tags, strings, text};
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer};
use crate::review_views::{
    DetailSections, PageDoc, PageSections, detail_sections, hal_sections, phases_of,
};
use crate::templates::{
    LastChangedView, PhaseRow, RoadmapDetailPage, RoadmapSummaryView, RoadmapsPage,
    phase_status_class,
};

/// The string at `key` of `value`, when it is one.
fn optional_text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_string)
}

/// The count at `key` of `value`, or zero.
fn count(value: &Value, key: &str) -> usize {
    value[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

/// Query parameters for filtering the roadmap list.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct RoadmapFilters {
    /// When true, include completed roadmaps (all phases done) in the list.
    pub(crate) show_completed: Option<bool>,
    /// Filter by priority level (low, medium, high, critical).
    pub(crate) priority: Option<String>,
    /// Sort order (alphabetical or priority).
    pub(crate) sort: Option<String>,
    /// Filter to roadmaps carrying this tag.
    pub(crate) tag: Option<String>,
}

/// Empty data for the roadmaps collection wrapper.
#[derive(Serialize)]
struct RoadmapsCollection {}

/// `GET /projects/:project/roadmaps` — list roadmaps with progress
/// summaries, through `roadmap.list`; the HTML page adds `review.counts`.
pub(crate) fn list_roadmaps(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let filters: RoadmapFilters = request.query()?;
    let format = request.format();
    let mut input = json!({ "project": project });
    if let Some(sort) = &filters.sort {
        input["sort"] = json!(sort);
    }
    if let Some(priority) = &filters.priority {
        input["priority"] = json!(priority);
    }
    if let Some(tag) = &filters.tag {
        input["tag"] = json!([tag]);
    }
    let mut roadmaps: Vec<Value> = reads.read("roadmap.list", input)?;
    let counts = if format == Format::Html {
        reads.optional("review.counts", json!({ "project": project }))?
    } else {
        None
    };

    let show_completed = filters.show_completed.unwrap_or(false);
    if !show_completed {
        roadmaps.retain(|roadmap| roadmap["status"] != "done");
    }

    match format {
        Format::Data => {
            let embedded = roadmaps
                .into_iter()
                .map(|roadmap| {
                    let slug = text(&roadmap, "slug");
                    let resource =
                        HalResource::new(roadmap, format!("/projects/{project}/roadmaps/{slug}"))
                            .with_link("project", HalLink::new(format!("/projects/{project}")));
                    serde_json::to_value(&resource).unwrap()
                })
                .collect();
            let self_href = format!("/projects/{project}/roadmaps");
            let resource = HalResource::new(RoadmapsCollection {}, self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")))
                .with_embedded("roadmaps", embedded);
            respond::data(request, resource)
        }
        Format::Html => {
            // Phase-targeted reviews roll up into their parent roadmap so
            // the roadmap row reports a single combined count.
            let views: Vec<RoadmapSummaryView> = roadmaps
                .iter()
                .map(|roadmap| {
                    let slug = text(roadmap, "slug");
                    let (open_reviews, open_comments) =
                        open_counts(counts.as_ref(), "roadmaps", &slug);
                    let status = text(roadmap, "status");
                    let priority = optional_text(roadmap, "priority");
                    RoadmapSummaryView {
                        title: text(roadmap, "title"),
                        total_phases: count(roadmap, "total_phases"),
                        done_phases: count(roadmap, "done_phases"),
                        status_class: status.clone(),
                        status,
                        priority_class: priority.clone(),
                        priority,
                        open_reviews,
                        open_comments,
                        last_changed: LastChangedView::of(roadmap),
                        slug,
                    }
                })
                .collect();
            let quick_filters = reads.quick_filter_views(
                &format!("/projects/{project}/roadmaps"),
                filters.tag.as_deref(),
            );
            let page = RoadmapsPage {
                chrome: reads.chrome(Some(&project))?,
                project,
                roadmaps: views,
                show_completed,
                quick_filters,
                active_tag: filters.tag,
            };
            respond::page(&page)
        }
    }
}

/// Query parameters for the roadmap detail page (filters the embedded phases).
#[derive(Debug, Deserialize, Default)]
pub(crate) struct RoadmapDetailFilters {
    /// Filter the embedded phases section to phases carrying this tag.
    pub(crate) tag: Option<String>,
    /// Read the body as it was at a specific git revision.
    pub(crate) at: Option<String>,
    /// Inline error message from a redirected review-form action.
    pub(crate) draft_error: Option<String>,
}

/// `GET /projects/:project/roadmaps/:roadmap` — roadmap detail with
/// embedded phases, through `roadmap.show`; the HTML page reads each
/// shown phase's body with `phase.get`.
pub(crate) fn get_roadmap(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let roadmap = request.param("roadmap");
    let filters: RoadmapDetailFilters = request.query()?;
    let format = request.format();
    let mut input = json!({ "project": project, "slug": roadmap });
    if let Some(at) = &filters.at {
        input["at"] = json!(at);
    }
    let read_bodies = format == Format::Html && filters.at.is_none();
    let author = request.author();
    let mut detail = reads.call("roadmap.show", input)?;
    let mut phases = Vec::new();
    for summary in detail["phases"].as_array().cloned().unwrap_or_default() {
        if filters
            .tag
            .as_ref()
            .is_some_and(|tag| !carries_tag(&summary, tag))
        {
            continue;
        }
        let phase = if read_bodies {
            reads.call(
                "phase.get",
                json!({
                    "project": project,
                    "roadmap": roadmap,
                    "stem": summary["stem"],
                }),
            )?
        } else {
            summary
        };
        phases.push(phase);
    }
    let body = text(&detail, "body");
    let sections = match format {
        // A roadmap body carries no stamped commit (only
        // phases/tasks do), so a code link in it always falls back
        // to the project's default branch.
        Format::Data => PageSections::Hal(hal_sections(
            reads,
            &project,
            &format!("roadmap/{roadmap}"),
            &body,
            None,
        )?),
        Format::Html => {
            // The draft panel's `doc` dropdowns list the
            // *unfiltered* phases; the reviews' cross-link labels
            // the shown ones (a comment scoped to a filtered-out
            // phase degrades to a stem-only link label).
            let all_phases = phases_of(&detail);
            let shown: Vec<String> = phases.iter().map(|phase| text(phase, "stem")).collect();
            let shown_phases = all_phases
                .iter()
                .filter(|phase| shown.contains(&phase.stem))
                .cloned()
                .collect();
            // Each phase body gets its OWN resolved-link list,
            // using ITS OWN containing commit — a shared context
            // would mis-resolve rev-less code links inside phase
            // bodies. All of them resolve in the page's one call.
            let mut texts = vec![(body, None)];
            texts.extend(phases.iter().map(|phase| {
                (
                    text(phase, "body"),
                    phase["commit"].as_str().map(str::to_string),
                )
            }));
            PageSections::Html(detail_sections(
                reads,
                &project,
                &PageDoc::Roadmap {
                    roadmap: roadmap.clone(),
                    phases: shown_phases,
                },
                texts,
                filters.at.is_none(),
                author.as_deref(),
                &all_phases,
            )?)
        }
    };
    let body = text(&detail, "body");
    let status = text(&detail, "status");
    let history = reads.history(&project, &DocRef::new("roadmap", roadmap.as_str()));

    match sections {
        PageSections::Hal(sections) => {
            let phase_embedded = phases
                .into_iter()
                .map(|phase| {
                    let stem = text(&phase, "stem");
                    serde_json::to_value(HalResource::new(
                        phase,
                        format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}"),
                    ))
                    .unwrap()
                })
                .collect();
            // The phases are embedded, each with its own link.
            if let Some(fields) = detail.as_object_mut() {
                fields.remove("phases");
            }
            let self_href = format!("/projects/{project}/roadmaps/{roadmap}");
            let mut resource = sections.apply(
                HalResource::new(detail, self_href)
                    .with_link("project", HalLink::new(format!("/projects/{project}")))
                    .with_embedded("phases", phase_embedded),
            );
            if let Some(history) = history {
                resource = resource.with_link("rdm:history", HalLink::new(history));
            }

            respond::data(request, resource)
        }
        PageSections::Html(sections) => {
            let DetailSections {
                links,
                reviews: page_reviews,
                referenced_by,
                draft_panel,
            } = sections;
            let mut links = links.into_iter();
            let body_links = links.next().unwrap_or_default();
            let priority = optional_text(&detail, "priority");
            let detail_path = format!("/projects/{project}/roadmaps/{roadmap}");
            let quick_filters = reads.quick_filter_views(&detail_path, filters.tag.as_deref());
            // Exclusive render modes: selection annotations while the
            // viewer's draft is open, inline review highlights otherwise.
            let annotated = draft_panel.as_ref().is_some_and(|p| p.draft.is_some());
            let body_html = page_reviews.render_body(&body, annotated, &body_links);
            // Each phase body renders into its collapsed disclosure, one
            // markdown render per phase per request; collapsed-by-default
            // keeps the browser cost off the initial view. Inline
            // highlights deliberately do NOT extend into these bodies —
            // doc-scoped comments keep linking through to the phase page —
            // so annotations are the only instrumentation here.
            let mut phase_rows: Vec<PhaseRow> = Vec::with_capacity(phases.len());
            for phase in &phases {
                let phase_body = text(phase, "body");
                let phase_links = links.next().unwrap_or_default();
                let body_html = if filters.at.is_none() && !phase_body.is_empty() {
                    Some(if annotated {
                        render_markdown_annotated_with_links(&phase_body, &phase_links)
                    } else {
                        render_markdown_with_links(&phase_body, &phase_links)
                    })
                } else {
                    None
                };
                let phase_status = text(phase, "status");
                let number = phase["phase"].as_u64().or_else(|| phase["number"].as_u64());
                phase_rows.push(PhaseRow {
                    phase: number
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or_default(),
                    stem: text(phase, "stem"),
                    title: text(phase, "title"),
                    status_class: phase_status_class(&phase_status),
                    status: phase_status,
                    body_html,
                });
            }
            let slug = text(&detail, "slug");
            let doc = format!("roadmap/{slug}");
            let header =
                reads.document_slot("roadmap.header", &project, doc, filters.at.as_deref())?;
            let page = RoadmapDetailPage {
                chrome: reads.chrome(Some(&project))?,
                header,
                project,
                slug,
                title: text(&detail, "title"),
                status_class: status.clone(),
                status,
                priority_class: priority.clone(),
                priority,
                dependencies: strings(&detail, "dependencies"),
                tags: strings(&detail, "tags"),
                body_html,
                body_md: body,
                phases: phase_rows,
                quick_filters,
                active_tag: filters.tag,
                revision: filters.at,
                reviews: page_reviews.reviews,
                referenced_by,
                draft_panel,
                // A bare `?draft_error=` must not render an empty alert banner.
                draft_error: filters.draft_error.filter(|s| !s.trim().is_empty()),
                annotated,
                last_changed: LastChangedView::of(&detail),
                history,
            };
            respond::page(&page)
        }
    }
}

/// Request body for `POST /projects/:project/roadmaps`.
#[derive(Deserialize)]
pub(crate) struct CreateRoadmapRequest {
    slug: String,
    title: String,
    body: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
}

/// `POST /projects/:project/roadmaps` — create a new roadmap, through
/// `roadmap.create`.
pub(crate) fn create_roadmap(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let req: CreateRoadmapRequest = request.json()?;
    let format = request.format();
    let mut input = json!({ "project": project, "slug": req.slug, "title": req.title });
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    if let Some(priority) = req.priority {
        input["priority"] = json!(priority);
    }
    if let Some(tags) = req.tags {
        input["tags"] = json!(tags);
    }
    let roadmap = reads.call("roadmap.create", input)?;

    let location = format!("/projects/{project}/roadmaps/{}", text(&roadmap, "slug"));
    match format {
        Format::Data => {
            let resource = HalResource::new(roadmap, &location)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            respond::created(request, resource, &location)
        }
        Format::Html => Ok(respond::redirect(&location)),
    }
}

/// Request body for `PATCH /projects/:project/roadmaps/:roadmap`.
#[derive(Deserialize)]
pub(crate) struct UpdateRoadmapRequest {
    priority: Option<String>,
    clear_priority: Option<bool>,
    body: Option<String>,
    clear_body: Option<bool>,
    tags: Option<Vec<String>>,
    clear_tags: Option<bool>,
}

/// `PATCH /projects/:project/roadmaps/:roadmap` — update a roadmap,
/// through `roadmap.update`.
pub(crate) fn update_roadmap(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let roadmap = request.param("roadmap");
    let req: UpdateRoadmapRequest = request.json()?;
    let format = request.format();
    let mut input = json!({ "project": project, "slug": roadmap });
    if let Some(priority) = req.priority {
        input["priority"] = json!(priority);
    }
    if req.clear_priority == Some(true) {
        input["clear_priority"] = json!(true);
    }
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    if req.clear_body == Some(true) {
        input["clear_body"] = json!(true);
    }
    match (req.tags, req.clear_tags == Some(true)) {
        (Some(tags), false) => input["tags"] = json!(tags),
        (None, true) => input["tags"] = json!([]),
        (Some(_), true) => return Err(conflicting_tags().into()),
        (None, false) => {}
    }
    let updated = reads.call("roadmap.update", input)?;

    let self_href = format!("/projects/{project}/roadmaps/{roadmap}");
    match format {
        Format::Data => {
            let resource = HalResource::new(updated, &self_href)
                .with_link("project", HalLink::new(format!("/projects/{project}")));
            respond::data(request, resource)
        }
        Format::Html => Ok(respond::redirect(&self_href)),
    }
}
