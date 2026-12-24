//! The phase list and phase page, and the writes of a phase.

use rdm_host::{ErrorClass, ExtensionError, http};
use rdm_html::hal::{HalLink, HalResource};
use rdm_kernel::kind::DocRef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{conflicting_tags, strings, text};
use crate::reads::Reads;
use crate::request::{Format, Request};
use crate::respond::{self, Answer};
use crate::review_views::{DetailSections, PageDoc, PageSections, page_sections};
use crate::templates::{LastChangedView, PhaseDetailPage, phase_status_class, status_options};

/// Empty data for the phases collection wrapper.
#[derive(Serialize)]
struct PhasesCollection {}

/// Query parameters for filtering the phase list.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct PhaseFilters {
    /// Filter to phases carrying this tag.
    pub(crate) tag: Option<String>,
    /// Filter by phase status.
    pub(crate) status: Option<String>,
}

/// Whether `value`'s `tags` carry `tag`, as a tag filter matches.
pub(crate) fn carries_tag(value: &Value, tag: &str) -> bool {
    rdm_kernel::tags::matches_all_tags(strings(value, "tags").as_deref(), &[tag.to_string()])
}

/// `GET /projects/:project/roadmaps/:roadmap/phases` — list phases for a
/// roadmap with optional tag/status filtering, through `phase.list` and
/// `phase.get` for each phase kept. `status` must be one `phase.update`
/// accepts.
pub(crate) fn list_phases(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let roadmap = request.param("roadmap");
    let filters: PhaseFilters = request.query()?;
    let format = request.format();
    let PhaseFilters { tag, status } = filters;
    if let Some(status) = &status {
        let vocabulary = reads.statuses("phase");
        if !vocabulary.contains(status) {
            return Err(ExtensionError::new(
                "web.invalid-status-filter",
                format!(
                    "invalid status filter: '{status}' (expected one of: {})",
                    vocabulary.join(", ")
                ),
                ErrorClass::InvalidInput,
            )
            .into());
        }
    }
    let listed: Vec<Value> = reads.read(
        "phase.list",
        json!({ "project": project, "roadmap": roadmap }),
    )?;
    let mut phases = Vec::new();
    for summary in listed {
        if status.as_ref().is_some_and(|s| summary["status"] != *s)
            || tag.as_ref().is_some_and(|t| !carries_tag(&summary, t))
        {
            continue;
        }
        let mut phase = reads.call(
            "phase.get",
            json!({
                "project": project,
                "roadmap": roadmap,
                "stem": summary["stem"],
            }),
        )?;
        // `phase.get` does not say when the phase last changed; the listing
        // does.
        for key in ["last_changed", "uncommitted"] {
            if let Some(value) = summary.get(key) {
                phase[key] = value.clone();
            }
        }
        phases.push(phase);
    }

    match format {
        Format::Data => {
            let self_href = format!("/projects/{project}/roadmaps/{roadmap}/phases");
            let embedded = phases
                .into_iter()
                .map(|phase| {
                    let stem = text(&phase, "stem");
                    let resource = HalResource::new(
                        phase,
                        format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}"),
                    )
                    .with_link(
                        "roadmap",
                        HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
                    );
                    serde_json::to_value(&resource).unwrap()
                })
                .collect();
            let resource = HalResource::new(PhasesCollection {}, self_href)
                .with_link(
                    "roadmap",
                    HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
                )
                .with_embedded("phases", embedded);
            respond::data(request, resource)
        }
        Format::Html => {
            // No dedicated HTML phase-list view: redirect to the roadmap
            // detail page, which renders the phase table with the same
            // ?tag=<tag> filter applied.
            let mut redirect = format!("/projects/{project}/roadmaps/{roadmap}");
            if let Some(tag) = &tag {
                redirect.push_str(&format!("?tag={}", http::encode(tag)));
            }
            Ok(respond::redirect(&redirect))
        }
    }
}

/// Query parameters for the phase detail route.
#[derive(Debug, Deserialize, Default)]
pub(crate) struct PhaseDetailFilters {
    /// Read the body as it was at a specific git revision.
    pub(crate) at: Option<String>,
    /// Inline error message from a redirected review-form action.
    pub(crate) draft_error: Option<String>,
}

/// `GET /projects/:project/roadmaps/:roadmap/phases/:phase` — phase detail
/// with sibling links, through `phase.show`.
pub(crate) fn get_phase(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let roadmap = request.param("roadmap");
    let phase_id = request.param("phase");
    let filters: PhaseDetailFilters = request.query()?;
    let format = request.format();
    let mut input = json!({ "project": project, "roadmap": roadmap, "stem": phase_id });
    if let Some(at) = &filters.at {
        input["at"] = json!(at);
    }
    let author = request.author();
    let phase = reads.call("phase.show", input)?;
    let vocabulary = reads.statuses("phase");
    let sections = page_sections(
        reads,
        &project,
        format,
        &PageDoc::Phase {
            roadmap: roadmap.clone(),
            stem: text(&phase, "stem"),
        },
        &text(&phase, "body"),
        phase["commit"].as_str(),
        filters.at.is_none(),
        author.as_deref(),
    )?;
    let stem = text(&phase, "stem");
    let body = text(&phase, "body");
    let sibling = |key: &str| {
        phase[key]
            .as_str()
            .map(|sibling| format!("/projects/{project}/roadmaps/{roadmap}/phases/{sibling}"))
    };
    let prev_href = sibling("prev_phase");
    let next_href = sibling("next_phase");
    let history = reads.history(&project, &DocRef::new("phase", format!("{roadmap}/{stem}")));

    match sections {
        PageSections::Hal(sections) => {
            let self_href = format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}");
            let mut resource = sections.apply(HalResource::new(phase, self_href).with_link(
                "roadmap",
                HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
            ));

            if let Some(ref prev) = prev_href {
                resource = resource.with_link("prev", HalLink::new(prev.clone()));
            }
            if let Some(ref next) = next_href {
                resource = resource.with_link("next", HalLink::new(next.clone()));
            }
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
            let body_links = links.into_iter().next().unwrap_or_default();
            // Exclusive render modes: selection annotations while the
            // viewer's draft is open, inline review highlights otherwise.
            let annotated = draft_panel.as_ref().is_some_and(|p| p.draft.is_some());
            let body_html = page_reviews.render_body(&body, annotated, &body_links);
            let status = text(&phase, "status");
            let doc = format!("phase/{roadmap}/{stem}");
            let aside = reads.document_slot("phase.aside", &project, doc, filters.at.as_deref())?;
            let page = PhaseDetailPage {
                chrome: reads.chrome(Some(&project))?,
                aside,
                project,
                roadmap,
                stem,
                phase_number: phase["phase"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or_default(),
                title: text(&phase, "title"),
                status_class: phase_status_class(&status),
                status_options: status_options(&vocabulary, &status),
                status,
                completed: phase["completed"].as_str().map(str::to_string),
                body_html,
                body_md: body,
                tags: strings(&phase, "tags"),
                prev_href,
                next_href,
                revision: filters.at,
                reviews: page_reviews.reviews,
                referenced_by,
                draft_panel,
                // A bare `?draft_error=` must not render an empty alert banner.
                draft_error: filters.draft_error.filter(|s| !s.trim().is_empty()),
                annotated,
                last_changed: LastChangedView::of(&phase),
                history,
            };
            respond::page(&page)
        }
    }
}

/// Request body for `POST /projects/:project/roadmaps/:roadmap/phases`.
#[derive(Deserialize)]
pub(crate) struct CreatePhaseRequest {
    slug: String,
    title: String,
    number: Option<u32>,
    body: Option<String>,
    tags: Option<Vec<String>>,
}

/// `POST /projects/:project/roadmaps/:roadmap/phases` — create a new
/// phase, through `phase.create`.
pub(crate) fn create_phase(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let roadmap = request.param("roadmap");
    let req: CreatePhaseRequest = request.json()?;
    let format = request.format();
    let mut input = json!({
        "project": project,
        "roadmap": roadmap,
        "slug": req.slug,
        "title": req.title,
    });
    if let Some(number) = req.number {
        input["number"] = json!(number);
    }
    if let Some(body) = req.body {
        input["body"] = json!(body);
    }
    if let Some(tags) = req.tags {
        input["tags"] = json!(tags);
    }
    let phase = reads.call("phase.create", input)?;

    let location = format!(
        "/projects/{project}/roadmaps/{roadmap}/phases/{}",
        text(&phase, "stem")
    );
    match format {
        Format::Data => {
            let resource = HalResource::new(phase, &location).with_link(
                "roadmap",
                HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
            );
            respond::created(request, resource, &location)
        }
        Format::Html => Ok(respond::redirect(&location)),
    }
}

/// Request body for `PATCH /projects/:project/roadmaps/:roadmap/phases/:phase`.
#[derive(Deserialize)]
pub(crate) struct UpdatePhaseRequest {
    status: Option<String>,
    body: Option<String>,
    clear_body: Option<bool>,
    tags: Option<Vec<String>>,
    clear_tags: Option<bool>,
    /// Why the `reviewed` gate is overridden, as a task's update takes it.
    #[serde(rename = "override_gate")]
    _override_gate: Option<String>,
}

/// `PATCH /projects/:project/roadmaps/:roadmap/phases/:phase` — update a
/// phase, through `phase.update`.
pub(crate) fn update_phase(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let roadmap = request.param("roadmap");
    let phase_id = request.param("phase");
    let req: UpdatePhaseRequest = request.json()?;
    let format = request.format();
    let mut input = json!({ "project": project, "roadmap": roadmap, "stem": phase_id });
    if let Some(status) = req.status {
        input["status"] = json!(status);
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
    let phase = reads.call("phase.update", input)?["phase"].take();

    let self_href = format!(
        "/projects/{project}/roadmaps/{roadmap}/phases/{}",
        text(&phase, "stem")
    );
    match format {
        Format::Data => {
            let resource = HalResource::new(phase, &self_href).with_link(
                "roadmap",
                HalLink::new(format!("/projects/{project}/roadmaps/{roadmap}")),
            );
            respond::data(request, resource)
        }
        Format::Html => Ok(respond::redirect(&self_href)),
    }
}
