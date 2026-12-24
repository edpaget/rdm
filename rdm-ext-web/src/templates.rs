//! The pages' templates.

use askama::Template;
use serde_json::Value;

use crate::chrome::{Chrome, Fragments};
use crate::quick_filters::QuickFilterView;

/// The CSS badge class of phase status `status`: the status itself, which
/// the stylesheet names a class for.
#[must_use]
pub(crate) fn phase_status_class(status: &str) -> String {
    status.to_string()
}

/// The CSS badge class of task status `status`: the status itself, which
/// the stylesheet names a class for.
#[must_use]
pub(crate) fn task_status_class(status: &str) -> String {
    status.to_string()
}

/// One `<option>` in a status `<select>`: `value` is the canonical
/// kebab-case status string, `label` is the human-readable form, and
/// `selected` is true when it matches the current status.
pub(crate) struct StatusOption {
    /// Canonical kebab-case status string used as the `<option value="…">`.
    pub(crate) value: String,
    /// Human-readable text rendered as the `<option>`'s content.
    pub(crate) label: String,
    /// `true` when this option matches the current status.
    pub(crate) selected: bool,
}

/// The sentence-case label of status `value`: `in-progress` is
/// "In progress", `wont-fix` "Won't fix".
#[must_use]
pub(crate) fn status_label(value: &str) -> String {
    if value == "wont-fix" {
        return "Won't fix".to_string();
    }
    let words = value.replace('-', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The option list for a status `<select>`: one per value of `vocabulary`
/// (a kind's, from [`Reads::statuses`](crate::reads::Reads::statuses)), in
/// its order, the
/// one matching `current` selected.
#[must_use]
pub(crate) fn status_options(vocabulary: &[String], current: &str) -> Vec<StatusOption> {
    vocabulary
        .iter()
        .map(|value| StatusOption {
            value: value.clone(),
            label: status_label(value),
            selected: value == current,
        })
        .collect()
}

/// Helper to map a review lifecycle state (`draft`, `submitted`,
/// `addressed`, `dismissed`) to its display label; an unknown state shows
/// as it is.
pub(crate) fn review_state_label(state: &str) -> String {
    match state {
        "draft" => "Draft".to_string(),
        "submitted" => "Submitted".to_string(),
        "addressed" => "Addressed".to_string(),
        "dismissed" => "Dismissed".to_string(),
        other => other.to_string(),
    }
}

/// Helper to map a review lifecycle state to its CSS badge class: the
/// state itself.
pub(crate) fn review_state_class(state: &str) -> String {
    state.to_string()
}

/// Helper to map a review verdict (`approve`, `request-changes`,
/// `comment`) to its display label; an unknown verdict shows as it is.
pub(crate) fn verdict_label(verdict: &str) -> String {
    match verdict {
        "approve" => "Approve".to_string(),
        "request-changes" => "Request changes".to_string(),
        "comment" => "Comment".to_string(),
        other => other.to_string(),
    }
}

/// Helper to map a review verdict to its CSS badge class.
pub(crate) fn verdict_class(verdict: &str) -> String {
    match verdict {
        "comment" => "verdict-comment".to_string(),
        other => other.to_string(),
    }
}

/// Helper to map a review comment status (`open`, `addressed`,
/// `wont-fix`) to its display label; an unknown status shows as it is.
pub(crate) fn comment_status_label(status: &str) -> String {
    match status {
        "open" => "Open".to_string(),
        "addressed" => "Addressed".to_string(),
        "wont-fix" => "Won't fix".to_string(),
        other => other.to_string(),
    }
}

/// Helper to map a review comment status to its CSS badge class: the
/// status itself.
pub(crate) fn comment_status_class(status: &str) -> String {
    status.to_string()
}

/// Formats how long ago `dt` was relative to `now`, coarsely
/// ("just now", "5 minutes ago", "3 hours ago", "2 days ago").
///
/// Future timestamps (clock skew between writer and server) clamp to
/// "just now" rather than rendering a negative duration.
pub(crate) fn relative_time_at(dt: rdm_kernel::Timestamp, now: rdm_kernel::Timestamp) -> String {
    let secs = (now - dt).as_secs().max(0);
    let (n, unit) = match secs {
        0..60 => return "just now".to_string(),
        60..3600 => (secs / 60, "minute"),
        3600..86400 => (secs / 3600, "hour"),
        _ => (secs / 86400, "day"),
    };
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{s} ago")
}

/// [`relative_time_at`] against the current wall clock.
pub(crate) fn relative_time(dt: rdm_kernel::Timestamp) -> String {
    relative_time_at(dt, rdm_kernel::Timestamp::now())
}

/// A link from a review comment to a different document than the page it
/// is rendered on — a roadmap-review comment scoped into a phase links
/// forward to that phase, and the same comment shown on the phase page
/// links back to the roadmap review.
pub(crate) struct DocLink {
    /// Link text.
    pub(crate) label: String,
    /// Link href (detail page plus fragment).
    pub(crate) href: String,
}

/// One review comment prepared for HTML rendering.
pub(crate) struct ReviewCommentView {
    /// Stable per-comment reference (`<review-id>-c<comment-id>`); used as
    /// the comment's DOM id and, when highlightable, mirrored by the
    /// in-body `<mark data-rdm-anchor>` it controls.
    pub(crate) anchor_ref: String,
    /// Display status text.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Commit SHA recorded when the comment was addressed, shown as inert
    /// `<code>` — set only for a plan-document review, whose
    /// `applied_commit` names a plan-repo commit, not a source one.
    pub(crate) applied_commit: Option<String>,
    /// A change review's `applied_commit`, rendered through the body-link
    /// pipeline as `rdm:src@<sha>`: the commit permalink (or span) plus its
    /// annotations link. Set instead of [`Self::applied_commit`].
    pub(crate) applied_commit_html: Option<String>,
    /// Rendered HTML of the comment body.
    pub(crate) body_html: String,
    /// Rendered HTML of the agent reply, when present.
    pub(crate) reply_html: Option<String>,
    /// Cross-document link, when the comment targets a different document
    /// than the page it is rendered on.
    pub(crate) cross_link: Option<DocLink>,
    /// Why an un-anchored comment has no anchor — deliberately whole
    /// document, a lost anchor, or not recorded (see
    /// [`crate::annotation_views::degradation`]); `None` for anchored ones
    /// (which show `quote_text` instead).
    pub(crate) degradation: Option<crate::annotation_views::DegradationView>,
    /// The anchored text (resolved quote, or the stored quote when the
    /// anchor no longer resolves), when the comment is anchored.
    pub(crate) quote_text: Option<String>,
    /// The line range of a line-anchored comment (`line 3`, `lines 3-5`),
    /// rendered beside [`Self::quote_text`]; `None` for any other anchor.
    pub(crate) line_label: Option<String>,
    /// `true` when hovering the quote should light up an in-body highlight
    /// (i.e. an inline `<mark>` with this comment's `anchor_ref` exists in
    /// the rendered body).
    pub(crate) quote_highlightable: bool,
    /// `true` when the anchor is drifted or unresolved — rendered as an
    /// "outdated" badge with the original quote shown instead of a
    /// highlight.
    pub(crate) outdated: bool,
}

/// One review prepared for HTML rendering in a detail page's Reviews
/// section.
pub(crate) struct ReviewView {
    /// Review id (used as the DOM fragment `#review-<id>`).
    pub(crate) id: String,
    /// Review author.
    pub(crate) author: String,
    /// Relative creation time (e.g. "3 hours ago").
    pub(crate) created_relative: String,
    /// Display state text.
    pub(crate) state: String,
    /// CSS class for the state badge.
    pub(crate) state_class: String,
    /// Display verdict text, when stamped.
    pub(crate) verdict: Option<String>,
    /// CSS class for the verdict badge, when stamped.
    pub(crate) verdict_class: Option<String>,
    /// Rendered HTML of the review summary.
    pub(crate) summary_html: String,
    /// The review's comments, in order.
    pub(crate) comments: Vec<ReviewCommentView>,
    /// Form action for the inline Dismiss control; `Some` only while the
    /// review is submitted (drafts never render here, and terminal states
    /// have nothing left to dismiss).
    pub(crate) dismiss_href: Option<String>,
}

/// One phase option for the draft panel's `doc` scope dropdowns (roadmap
/// pages only).
pub(crate) struct DocOption {
    /// Phase file stem — the `doc_stem` form value.
    pub(crate) stem: String,
    /// Display label ("Phase N: Title").
    pub(crate) label: String,
    /// Whether this option is the comment's current scope.
    pub(crate) selected: bool,
}

/// One pending comment rendered in the draft panel with its edit/remove
/// forms.
pub(crate) struct DraftCommentView {
    /// Comment id within the review.
    pub(crate) id: u32,
    /// Raw markdown of the comment body, backing the edit textarea.
    pub(crate) body_md: String,
    /// Display label of the comment's scope ("Whole document" or the
    /// targeted phase).
    pub(crate) doc_label: String,
    /// Phase options for the edit form's scope dropdown, with the current
    /// scope flagged `selected`. Empty on non-roadmap reviews (no dropdown).
    pub(crate) doc_options: Vec<DocOption>,
    /// The quoted text of the comment's stored anchor, when it has one —
    /// rendered as a small preview above the pending comment.
    pub(crate) anchor_preview: Option<String>,
}

/// The visitor's open draft review, rendered in the draft panel.
pub(crate) struct DraftReviewView {
    /// Review id.
    pub(crate) id: String,
    /// Raw markdown of the draft summary, backing the submit-form textarea.
    pub(crate) summary_md: String,
    /// Pending comments, in order.
    pub(crate) comments: Vec<DraftCommentView>,
}

/// The draft-review panel on a detail page: either the visitor's open
/// draft on this document, or a "Start review" form.
pub(crate) struct DraftPanelView {
    /// The page document as a review target reference
    /// (`roadmap/<slug>`, `phase/<roadmap>/<stem>`, or `task/<slug>`) —
    /// the start form's hidden `target` field.
    pub(crate) target_ref: String,
    /// Prefill for the start form's author input (from the `rdm_author`
    /// cookie; empty when absent).
    pub(crate) author_value: String,
    /// The visitor's open draft on this document, if any.
    pub(crate) draft: Option<DraftReviewView>,
    /// Phase options for the add-comment form's scope dropdown (roadmap
    /// pages only; empty elsewhere).
    pub(crate) doc_options: Vec<DocOption>,
}

/// Standalone render of the draft panel (`_draft_panel.html`), returned as
/// an HTML fragment by the JSON responses of the review form endpoints so
/// the select-to-anchor client can refresh the panel without a full page
/// reload.
#[derive(Template)]
#[template(path = "draft_panel_fragment.html")]
pub(crate) struct DraftPanelFragment {
    /// Project name.
    pub(crate) project: String,
    /// The assembled panel state.
    pub(crate) panel: DraftPanelView,
}

/// When an item last changed (`_last_changed.html`), as its operation
/// reports it; the default when that is not known.
#[derive(Default)]
pub(crate) struct LastChangedView {
    /// The date of its last commit, `YYYY-MM-DD`.
    pub(crate) date: Option<String>,
    /// Whether it has changes that are not committed.
    pub(crate) uncommitted: bool,
}

impl LastChangedView {
    /// The last change of `item`, a roadmap, phase or task as an operation
    /// returns it.
    pub(crate) fn of(item: &Value) -> LastChangedView {
        LastChangedView {
            date: item["last_changed"].as_str().map(str::to_string),
            uncommitted: item["uncommitted"] == true,
        }
    }
}

/// A project entry for the index page.
pub(crate) struct ProjectView {
    /// Project slug.
    pub(crate) name: String,
    /// Human-readable title.
    pub(crate) title: String,
}

/// Root index page listing all projects.
#[derive(Template)]
#[template(path = "index.html")]
pub(crate) struct IndexPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// All projects.
    pub(crate) projects: Vec<ProjectView>,
}

/// A roadmap summary for the roadmaps list page.
pub(crate) struct RoadmapSummaryView {
    /// Roadmap slug.
    pub(crate) slug: String,
    /// Human-readable title.
    pub(crate) title: String,
    /// Total number of phases.
    pub(crate) total_phases: usize,
    /// Number of completed phases.
    pub(crate) done_phases: usize,
    /// Computed overall status display text.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Display priority, if set.
    pub(crate) priority: Option<String>,
    /// CSS class for the priority badge, if set.
    pub(crate) priority_class: Option<String>,
    /// Number of open (submitted) reviews on the roadmap, phase-targeted
    /// reviews rolled up.
    pub(crate) open_reviews: usize,
    /// Number of open comments across those reviews.
    pub(crate) open_comments: usize,
    /// When it last changed.
    pub(crate) last_changed: LastChangedView,
}

/// Roadmaps list page for a project.
#[derive(Template)]
#[template(path = "roadmaps.html")]
pub(crate) struct RoadmapsPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// Project name.
    pub(crate) project: String,
    /// All roadmaps with progress.
    pub(crate) roadmaps: Vec<RoadmapSummaryView>,
    /// Whether completed roadmaps are currently shown.
    pub(crate) show_completed: bool,
    /// Quick-filter chips for tag presets.
    pub(crate) quick_filters: Vec<QuickFilterView>,
    /// Currently active `?tag=` filter, if any.
    pub(crate) active_tag: Option<String>,
}

/// One entry in a detail page's "Referenced by" section: a document
/// elsewhere in the plan repo that links to the page's own item via an
/// `rdm:` link, per the links extension's `link.backlinks`.
#[derive(Debug, Clone)]
pub(crate) struct ReferencedByEntry {
    /// Href of the referencing document's own detail (or review) page.
    pub(crate) href: String,
    /// Human-readable title for the referencing document.
    pub(crate) title: String,
    /// Kind label ("Roadmap", "Phase", "Task", "Plan", or "Review"), shown
    /// as a small badge ahead of the title.
    pub(crate) kind_label: String,
}

/// A phase row for the roadmap detail page's per-phase disclosures.
pub(crate) struct PhaseRow {
    /// Phase number.
    pub(crate) phase: u32,
    /// Phase stem (file identifier).
    pub(crate) stem: String,
    /// Human-readable title.
    pub(crate) title: String,
    /// Display status.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Rendered HTML of the phase body, shown inside the collapsed
    /// disclosure. `None` when the body is empty or the page is pinned to
    /// a historical `?at=` revision (no phase bodies render there).
    pub(crate) body_html: Option<String>,
}

/// Roadmap detail page with phase table.
#[derive(Template)]
#[template(path = "roadmap_detail.html")]
pub(crate) struct RoadmapDetailPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// What the extensions put under its title.
    pub(crate) header: Fragments,
    /// Project name.
    pub(crate) project: String,
    /// Roadmap slug.
    pub(crate) slug: String,
    /// Human-readable title.
    pub(crate) title: String,
    /// Computed overall status display text.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Display priority, if set.
    pub(crate) priority: Option<String>,
    /// CSS class for the priority badge, if set.
    pub(crate) priority_class: Option<String>,
    /// Optional dependencies.
    pub(crate) dependencies: Option<Vec<String>>,
    /// Optional roadmap tags.
    pub(crate) tags: Option<Vec<String>>,
    /// Rendered HTML body.
    pub(crate) body_html: String,
    /// Raw markdown source of the body, used to back the inline editor textarea.
    pub(crate) body_md: String,
    /// Phases in this roadmap (filtered by `active_tag` if set).
    pub(crate) phases: Vec<PhaseRow>,
    /// Quick-filter chips for tag presets.
    pub(crate) quick_filters: Vec<QuickFilterView>,
    /// Currently active `?tag=` filter, if any.
    pub(crate) active_tag: Option<String>,
    /// Git revision the body is sourced from, when viewing at a historical SHA.
    pub(crate) revision: Option<String>,
    /// Non-draft reviews of this roadmap, oldest first.
    pub(crate) reviews: Vec<ReviewView>,
    /// Documents elsewhere in the plan repo that link to this roadmap.
    /// Empty when there are none — the "Referenced by" section is omitted.
    pub(crate) referenced_by: Vec<ReferencedByEntry>,
    /// Draft-review panel; `None` when viewing a pinned `?at=` revision.
    pub(crate) draft_panel: Option<DraftPanelView>,
    /// Inline error from a redirected review-form action, if any.
    pub(crate) draft_error: Option<String>,
    /// `true` when the rendered bodies carry `rdm-src` selection
    /// annotations (the viewer has an open draft on this document).
    pub(crate) annotated: bool,
    /// When it last changed.
    pub(crate) last_changed: LastChangedView,
    /// The page of its history (`_history_link.html`), when there is any.
    pub(crate) history: Option<String>,
}

/// Phase detail page with rendered markdown body.
#[derive(Template)]
#[template(path = "phase_detail.html")]
pub(crate) struct PhaseDetailPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// What the extensions put beside it.
    pub(crate) aside: Fragments,
    /// Project name.
    pub(crate) project: String,
    /// Roadmap slug.
    pub(crate) roadmap: String,
    /// Phase stem.
    pub(crate) stem: String,
    /// Phase number.
    pub(crate) phase_number: u32,
    /// Human-readable title.
    pub(crate) title: String,
    /// Display status.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Completion date, if any.
    pub(crate) completed: Option<String>,
    /// Rendered HTML body.
    pub(crate) body_html: String,
    /// Raw markdown source of the body, used to back the inline editor textarea.
    pub(crate) body_md: String,
    /// Optional phase tags.
    pub(crate) tags: Option<Vec<String>>,
    /// URL for the previous phase, if any.
    pub(crate) prev_href: Option<String>,
    /// URL for the next phase, if any.
    pub(crate) next_href: Option<String>,
    /// Options for the inline status `<select>`. Lifecycle-ordered; the entry
    /// matching the current status is flagged `selected`.
    pub(crate) status_options: Vec<StatusOption>,
    /// Git revision the body is sourced from, when viewing at a historical SHA.
    pub(crate) revision: Option<String>,
    /// Non-draft reviews of this phase (including roadmap-review comments
    /// scoped into it), oldest first.
    pub(crate) reviews: Vec<ReviewView>,
    /// Documents elsewhere in the plan repo that link to this phase. Empty
    /// when there are none — the "Referenced by" section is omitted.
    pub(crate) referenced_by: Vec<ReferencedByEntry>,
    /// Draft-review panel; `None` when viewing a pinned `?at=` revision.
    pub(crate) draft_panel: Option<DraftPanelView>,
    /// Inline error from a redirected review-form action, if any.
    pub(crate) draft_error: Option<String>,
    /// `true` when the rendered body carries `rdm-src` selection
    /// annotations (the viewer has an open draft on this document).
    pub(crate) annotated: bool,
    /// When it last changed.
    pub(crate) last_changed: LastChangedView,
    /// The page of its history (`_history_link.html`), when there is any.
    pub(crate) history: Option<String>,
}

/// A task row for the task list page.
pub(crate) struct TaskRow {
    /// Task slug.
    pub(crate) slug: String,
    /// Human-readable title.
    pub(crate) title: String,
    /// Display status.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Display priority.
    pub(crate) priority: String,
    /// CSS class for the priority badge.
    pub(crate) priority_class: String,
    /// Number of open (submitted) reviews on the task.
    pub(crate) open_reviews: usize,
    /// Number of open comments across those reviews.
    pub(crate) open_comments: usize,
    /// When it last changed.
    pub(crate) last_changed: LastChangedView,
}

/// Task list page for a project.
#[derive(Template)]
#[template(path = "task_list.html")]
pub(crate) struct TaskListPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// Project name.
    pub(crate) project: String,
    /// Filtered tasks.
    pub(crate) tasks: Vec<TaskRow>,
    /// Whether completed tasks are currently shown.
    pub(crate) show_completed: bool,
    /// Quick-filter chips for tag presets.
    pub(crate) quick_filters: Vec<QuickFilterView>,
    /// Currently active `?tag=` filter, if any.
    pub(crate) active_tag: Option<String>,
}

/// Task detail page with rendered markdown body.
#[derive(Template)]
#[template(path = "task_detail.html")]
pub(crate) struct TaskDetailPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// What the extensions put beside it.
    pub(crate) aside: Fragments,
    /// Project name.
    pub(crate) project: String,
    /// Task slug.
    pub(crate) slug: String,
    /// Human-readable title.
    pub(crate) title: String,
    /// Display status.
    pub(crate) status: String,
    /// CSS class for the status badge.
    pub(crate) status_class: String,
    /// Display priority.
    pub(crate) priority: String,
    /// CSS class for the priority badge.
    pub(crate) priority_class: String,
    /// Creation date.
    pub(crate) created: String,
    /// Optional tags.
    pub(crate) tags: Option<Vec<String>>,
    /// Rendered HTML body.
    pub(crate) body_html: String,
    /// Raw markdown source of the body, used to back the inline editor textarea.
    pub(crate) body_md: String,
    /// Options for the inline status `<select>`. Lifecycle-ordered; the entry
    /// matching the current status is flagged `selected`.
    pub(crate) status_options: Vec<StatusOption>,
    /// Git revision the body is sourced from, when viewing at a historical SHA.
    pub(crate) revision: Option<String>,
    /// Non-draft reviews of this task, oldest first.
    pub(crate) reviews: Vec<ReviewView>,
    /// Documents elsewhere in the plan repo that link to this task. Empty
    /// when there are none — the "Referenced by" section is omitted.
    pub(crate) referenced_by: Vec<ReferencedByEntry>,
    /// Draft-review panel; `None` when viewing a pinned `?at=` revision.
    pub(crate) draft_panel: Option<DraftPanelView>,
    /// Inline error from a redirected review-form action, if any.
    pub(crate) draft_error: Option<String>,
    /// `true` when the rendered body carries `rdm-src` selection
    /// annotations (the viewer has an open draft on this document).
    pub(crate) annotated: bool,
    /// When it last changed.
    pub(crate) last_changed: LastChangedView,
    /// The page of its history (`_history_link.html`), when there is any.
    pub(crate) history: Option<String>,
}

/// A single search result row for the search results page.
pub(crate) struct SearchResultRow {
    /// What the extensions put with it.
    pub(crate) fragments: Fragments,
    /// Item kind ("roadmap", "phase", or "task").
    pub(crate) kind: String,
    /// Human-readable title.
    pub(crate) title: String,
    /// Short text snippet.
    pub(crate) snippet: String,
    /// Link to the item detail page.
    pub(crate) href: String,
}

/// Search results page.
#[derive(Template)]
#[template(path = "search_results.html")]
pub(crate) struct SearchResultsPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// The notices of the extensions that failed to add to the hits.
    pub(crate) notices: Fragments,
    /// Project name.
    pub(crate) project: String,
    /// The search query.
    pub(crate) query: String,
    /// Search results.
    pub(crate) results: Vec<SearchResultRow>,
}

/// A link widening the annotations page's query ("any revision", "whole
/// file").
pub(crate) struct WidenLink {
    /// Link text.
    pub(crate) label: &'static str,
    /// Href of the widened annotations query.
    pub(crate) href: String,
}

/// The code-location annotations page: what annotates a commit or a source
/// path.
#[derive(Template)]
#[template(path = "annotations.html")]
pub(crate) struct AnnotationsPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// Project name.
    pub(crate) project: String,
    /// The queried location (`src/<path>…` or `src@<sha>`).
    pub(crate) target_label: String,
    /// Links widening the query.
    pub(crate) widen: Vec<WidenLink>,
    /// Why no source repository was read, when none was.
    pub(crate) source_note: Option<String>,
    /// `true` when a source was read, so an empty list means "nothing
    /// annotates this" rather than "could not look".
    pub(crate) listed: bool,
    /// One entry per annotation, in core's order.
    pub(crate) annotations: Vec<crate::annotation_views::AnnotationView>,
    /// The distinct annotating documents.
    pub(crate) referenced_by: Vec<ReferencedByEntry>,
}

/// A page of another extension, in the layout.
#[derive(Template)]
#[template(path = "extension_page.html")]
pub(crate) struct ExtensionPage {
    /// What the extensions add to every page.
    pub(crate) chrome: Chrome,
    /// The page's title.
    pub(crate) title: String,
    /// The extension whose page it is.
    pub(crate) extension: String,
    /// The page's HTML, as the extension gave it.
    pub(crate) content: String,
    /// The project of the page, when it has one.
    pub(crate) project: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The statuses a kind declares.
    fn vocabulary(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn status_options_follow_the_vocabulary_and_mark_the_current_one() {
        let values = vocabulary(&["not-started", "in-progress", "wont-fix"]);
        let opts = status_options(&values, "in-progress");
        let listed: Vec<(&str, &str, bool)> = opts
            .iter()
            .map(|o| (o.value.as_str(), o.label.as_str(), o.selected))
            .collect();
        assert_eq!(
            listed,
            vec![
                ("not-started", "Not started", false),
                ("in-progress", "In progress", true),
                ("wont-fix", "Won't fix", false),
            ]
        );
    }

    // -- Revision badge a11y tests --

    fn revision_page_html(revision: Option<String>) -> String {
        let page = TaskDetailPage {
            last_changed: LastChangedView::default(),
            history: None,
            chrome: Chrome::default(),
            aside: Fragments::default(),
            project: "demo".to_string(),
            slug: "fix-bug".to_string(),
            title: "Fix the bug".to_string(),
            status: "open".to_string(),
            status_class: "open".to_string(),
            priority: "medium".to_string(),
            priority_class: "medium".to_string(),
            created: "2026-05-01".to_string(),
            tags: None,
            body_html: String::new(),
            body_md: String::new(),
            status_options: status_options(&vocabulary(&["open", "done"]), "open"),
            revision,
            reviews: Vec::new(),
            referenced_by: Vec::new(),
            draft_panel: None,
            draft_error: None,
            annotated: false,
        };
        page.render().unwrap()
    }

    #[test]
    fn task_detail_renders_revision_badge_with_aria_live() {
        let html = revision_page_html(Some("abcdef1234".to_string()));
        assert!(
            html.contains(r#"class="revision-badge""#),
            "expected revision-badge container class, got:\n{html}"
        );
        assert!(
            html.contains(r#"aria-live="polite""#),
            "expected aria-live=polite on revision badge"
        );
        assert!(
            html.contains(r#"aria-label="Viewing historical revision""#),
            "expected aria-label on revision badge"
        );
        assert!(
            html.contains("Viewing revision abcdef1234"),
            "expected revision text to include sha"
        );
    }

    #[test]
    fn task_detail_omits_revision_badge_when_none() {
        let html = revision_page_html(None);
        assert!(
            !html.contains(r#"class="revision-badge""#),
            "revision badge must not render without revision"
        );
    }

    fn roadmap_detail_html(revision: Option<String>) -> String {
        let page = RoadmapDetailPage {
            last_changed: LastChangedView::default(),
            history: None,
            chrome: Chrome::default(),
            header: Fragments::default(),
            project: "demo".to_string(),
            slug: "alpha".to_string(),
            title: "Alpha Roadmap".to_string(),
            status: "in-progress".to_string(),
            status_class: "in-progress".to_string(),
            priority: None,
            priority_class: None,
            dependencies: None,
            tags: None,
            body_html: String::new(),
            body_md: String::new(),
            phases: Vec::new(),
            quick_filters: Vec::new(),
            active_tag: None,
            revision,
            reviews: Vec::new(),
            referenced_by: Vec::new(),
            draft_panel: None,
            draft_error: None,
            annotated: false,
        };
        page.render().unwrap()
    }

    /// The pinned-`?at=` view matches the existing revision gates: phase
    /// disclosures render summary-only (no body markup, no doc attrs, no
    /// annotations in the DOM flow at all).
    #[test]
    fn roadmap_detail_pinned_revision_renders_summary_only_disclosures() {
        let page = RoadmapDetailPage {
            last_changed: LastChangedView::default(),
            history: None,
            chrome: Chrome::default(),
            header: Fragments::default(),
            project: "demo".to_string(),
            slug: "alpha".to_string(),
            title: "Alpha Roadmap".to_string(),
            status: "in-progress".to_string(),
            status_class: "in-progress".to_string(),
            priority: None,
            priority_class: None,
            dependencies: None,
            tags: None,
            body_html: String::new(),
            body_md: String::new(),
            phases: vec![PhaseRow {
                phase: 1,
                stem: "phase-1-first".to_string(),
                title: "First".to_string(),
                status: "done".to_string(),
                status_class: "done".to_string(),
                // The handler passes None for every phase when ?at= is set.
                body_html: None,
            }],
            quick_filters: Vec::new(),
            active_tag: None,
            revision: Some("abcdef1".to_string()),
            reviews: Vec::new(),
            referenced_by: Vec::new(),
            draft_panel: None,
            draft_error: None,
            annotated: false,
        };
        let html = page.render().unwrap();
        assert!(
            html.contains(r#"<details class="phase-disclosure" id="phase-phase-1-first">"#),
            "summary-only disclosure still renders: {html}"
        );
        assert!(
            !html.contains("data-rdm-doc"),
            "no phase body markup on a pinned revision: {html}"
        );
        assert!(!html.contains("data-rdm-annotated"), "{html}");
    }

    #[test]
    fn roadmap_detail_renders_revision_badge_with_aria_live() {
        let html = roadmap_detail_html(Some("abcdef1234".to_string()));
        assert!(html.contains(r#"class="revision-badge""#));
        assert!(html.contains(r#"aria-live="polite""#));
        assert!(html.contains(r#"aria-label="Viewing historical revision""#));
        assert!(html.contains("Viewing revision abcdef1234"));
    }

    #[test]
    fn roadmap_detail_omits_revision_badge_when_none() {
        let html = roadmap_detail_html(None);
        assert!(!html.contains(r#"class="revision-badge""#));
    }

    fn phase_detail_html(revision: Option<String>) -> String {
        let page = PhaseDetailPage {
            last_changed: LastChangedView::default(),
            history: None,
            chrome: Chrome::default(),
            aside: Fragments::default(),
            project: "demo".to_string(),
            roadmap: "alpha".to_string(),
            stem: "phase-1-core".to_string(),
            phase_number: 1,
            title: "Core".to_string(),
            status: "in-progress".to_string(),
            status_class: "in-progress".to_string(),
            completed: None,
            body_html: String::new(),
            body_md: String::new(),
            tags: None,
            prev_href: None,
            next_href: None,
            status_options: status_options(&vocabulary(&["in-progress", "done"]), "in-progress"),
            revision,
            reviews: Vec::new(),
            referenced_by: Vec::new(),
            draft_panel: None,
            draft_error: None,
            annotated: false,
        };
        page.render().unwrap()
    }

    #[test]
    fn phase_detail_renders_revision_badge_with_aria_live() {
        let html = phase_detail_html(Some("abcdef1234".to_string()));
        assert!(html.contains(r#"class="revision-badge""#));
        assert!(html.contains(r#"aria-live="polite""#));
        assert!(html.contains(r#"aria-label="Viewing historical revision""#));
        assert!(html.contains("Viewing revision abcdef1234"));
    }

    #[test]
    fn phase_detail_omits_revision_badge_when_none() {
        let html = phase_detail_html(None);
        assert!(!html.contains(r#"class="revision-badge""#));
    }

    #[test]
    fn task_detail_renders_revision_badge_class_is_styled() {
        // Render a page with a revision and confirm the badge class is on the
        // element so the external `styles.css` rule applies. The CSS rule
        // itself is verified by `styles_css_defines_badge_revision_rule`.
        let html = revision_page_html(Some("deadbeef".to_string()));
        assert!(
            html.contains(r#"class="badge badge-revision""#),
            "badge element must carry the badge-revision class"
        );
    }

    #[test]
    fn styles_css_defines_badge_revision_rule() {
        // The historical-view badge needs a distinctive style. The external
        // stylesheet must define a `.badge-revision` rule so the class on
        // the badge element actually picks up colors.
        let css = rdm_html::STYLES_CSS;
        assert!(
            css.contains(".badge-revision {"),
            "styles.css must define a .badge-revision rule"
        );
        assert!(
            css.contains(".revision-badge {"),
            "styles.css must define a .revision-badge rule for the wrapper"
        );
        assert!(
            css.contains("--badge-revision-bg"),
            "styles.css must define --badge-revision-bg CSS variable"
        );
    }

    // -- review display helpers --

    #[test]
    fn review_state_labels_and_classes_cover_all_variants() {
        for (state, label, class) in [
            ("draft", "Draft", "draft"),
            ("submitted", "Submitted", "submitted"),
            ("addressed", "Addressed", "addressed"),
            ("dismissed", "Dismissed", "dismissed"),
        ] {
            assert_eq!(review_state_label(state), label);
            assert_eq!(review_state_class(state), class);
        }
    }

    #[test]
    fn verdict_labels_and_classes_cover_all_variants() {
        for (verdict, label, class) in [
            ("approve", "Approve", "approve"),
            ("request-changes", "Request changes", "request-changes"),
            ("comment", "Comment", "verdict-comment"),
        ] {
            assert_eq!(verdict_label(verdict), label);
            assert_eq!(verdict_class(verdict), class);
        }
    }

    #[test]
    fn comment_status_labels_and_classes_cover_all_variants() {
        for (status, label, class) in [
            ("open", "Open", "open"),
            ("addressed", "Addressed", "addressed"),
            ("wont-fix", "Won't fix", "wont-fix"),
        ] {
            assert_eq!(comment_status_label(status), label);
            assert_eq!(comment_status_class(status), class);
        }
    }

    #[test]
    fn relative_time_buckets() {
        use jiff::SignedDuration;
        use rdm_kernel::Timestamp;
        let now = Timestamp::now();
        assert_eq!(relative_time_at(now, now), "just now");
        assert_eq!(
            relative_time_at(now - SignedDuration::from_secs(59), now),
            "just now"
        );
        assert_eq!(
            relative_time_at(now - SignedDuration::from_mins(1), now),
            "1 minute ago"
        );
        assert_eq!(
            relative_time_at(now - SignedDuration::from_mins(5), now),
            "5 minutes ago"
        );
        assert_eq!(
            relative_time_at(now - SignedDuration::from_hours(3), now),
            "3 hours ago"
        );
        assert_eq!(
            relative_time_at(now - SignedDuration::from_hours(24), now),
            "1 day ago"
        );
        assert_eq!(
            relative_time_at(now - SignedDuration::from_hours(40 * 24), now),
            "40 days ago"
        );
    }

    #[test]
    fn relative_time_future_clamps_to_just_now() {
        use jiff::SignedDuration;
        use rdm_kernel::Timestamp;
        let now = Timestamp::now();
        assert_eq!(
            relative_time_at(now + SignedDuration::from_hours(2), now),
            "just now"
        );
    }

    #[test]
    fn styles_css_defines_review_section_rules() {
        // The reviews section introduces new badge classes (review state,
        // verdict, outdated) and the inline-anchor mark styling; all must
        // exist in the stylesheet, in both theme variable blocks.
        let css = rdm_html::STYLES_CSS;
        for class in [
            ".badge-submitted {",
            ".badge-addressed {",
            ".badge-dismissed {",
            ".badge-approve {",
            ".badge-request-changes {",
            ".badge-verdict-comment {",
            ".badge-outdated {",
            "mark.rdm-anchor {",
            "mark.rdm-anchor.is-active {",
            ".reviews-section {",
            ".anchor-quote {",
        ] {
            assert!(css.contains(class), "styles.css must define a {class} rule");
        }
        for var in [
            "--badge-submitted-bg",
            "--badge-outdated-bg",
            "--anchor-highlight-bg",
        ] {
            assert_eq!(
                css.matches(&format!("{var}:")).count(),
                2,
                "{var} must be defined in both the light and dark blocks"
            );
        }
    }

    #[test]
    fn styles_css_defines_select_to_anchor_and_disclosure_rules() {
        // The select-to-anchor affordance/composer, the draft panel's
        // anchor-quote preview, the no-anchor fallback note, and the
        // roadmap page's per-phase disclosures all carry classes that
        // must be styled by the shipped stylesheet.
        let css = rdm_html::STYLES_CSS;
        for class in [
            ".phase-disclosures {",
            ".phase-disclosure {",
            ".phase-disclosure summary {",
            ".rdm-anchor-affordance {",
            ".rdm-anchor-form {",
            ".rdm-anchor-form-quote,",
            ".draft-anchor-quote {",
            ".rdm-no-anchor-note {",
        ] {
            assert!(css.contains(class), "styles.css must define a {class} rule");
        }
    }

    #[test]
    fn styles_css_defines_review_status_badge_rules() {
        // The `needs-review` and `reviewed` statuses render as
        // `.badge-needs-review` / `.badge-reviewed`; the stylesheet must
        // define matching rules (and their CSS variables) so these badges
        // are styled rather than falling back to the bare `.badge` rule.
        let css = rdm_html::STYLES_CSS;
        for class in [".badge-needs-review {", ".badge-reviewed {"] {
            assert!(css.contains(class), "styles.css must define a {class} rule");
        }
        for var in ["--badge-needs-review-bg", "--badge-reviewed-bg"] {
            assert!(
                css.contains(var),
                "styles.css must define the {var} CSS variable"
            );
        }
    }
}
