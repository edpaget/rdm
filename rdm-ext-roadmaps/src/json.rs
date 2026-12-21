//! The roadmap and phase JSON: what `rdm roadmap show|list` and `rdm phase
//! show|list` print with `--format json`, and what the roadmap and phase
//! operations return.
//!
//! [`PlanRefJson`] and the item references ([`refs`]) are shared with the other kinds' JSON and
//! stay in `rdm-core`.

use crate::model::{Phase, PhaseStatus, Roadmap};
use chrono::NaiveDate;
use rdm_core::document::Document;
use rdm_core::item_ref::{ItemKind, ItemRef};
use rdm_core::json::{PlanRefJson, refs};
use rdm_core::model::{Difficulty, GateOverride, ModelTier, Priority, ReviewTarget};
use serde::Serialize;

/// Full roadmap detail, including nested phase summaries and body.
#[derive(Debug, Clone, Serialize)]
pub struct RoadmapJson {
    /// The item kind — always [`ItemKind::Roadmap`] (`"roadmap"`), the
    /// spelling tree, search and worktree JSON use.
    pub kind: ItemKind,
    /// Project the roadmap belongs to.
    pub project: String,
    /// Roadmap slug identifier.
    pub slug: String,
    /// The item reference (`<roadmap>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`roadmap/<roadmap>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Total number of phases.
    pub total_phases: usize,
    /// Number of terminal (`done` or `wont-fix`) phases.
    pub done_phases: usize,
    /// Progress as a human-readable string (e.g. "2/5 done").
    pub progress: String,
    /// The roadmap's status, computed from its phases'
    /// ([`computed_status`](crate::ops::roadmap::computed_status)):
    /// `not-started`, `in-progress` or `done`.
    pub status: &'static str,
    /// Phase summaries in order (without body content — use `phase show` for full details).
    pub phases: Vec<PhaseSummaryJson>,
    /// Roadmap slugs this depends on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<Vec<String>>,
    /// Priority level, if set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Markdown body content.
    pub body: String,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// Full phase detail with body.
#[derive(Debug, Clone, Serialize)]
pub struct PhaseJson {
    /// The item kind — always [`ItemKind::Phase`] (`"phase"`).
    pub kind: ItemKind,
    /// Project the phase's roadmap belongs to.
    pub project: String,
    /// File-stem (e.g. `phase-1-design`).
    pub stem: String,
    /// Phase number.
    pub phase: u32,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PhaseStatus,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Completion date, if done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    /// Git commit SHA associated with phase completion, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The commit the phase's worktree was at when the phase's own work
    /// began, recorded by an explicit `--start-commit`. Write-once; see
    /// [`crate::model::Phase::started_head`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    /// Estimated difficulty of the phase, if assessed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Difficulty>,
    /// Model tier that should run the phase, if assigned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelTier>,
    /// Reason the phase was parked as `blocked` (an escalation note), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    /// An operator's recorded bypass of the `reviewed` transition gate, if
    /// one authorized this phase's current status. Omitted when absent, so a
    /// never-overridden phase serializes exactly as it did before the gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_override: Option<GateOverride>,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Parent roadmap slug.
    pub roadmap: String,
    /// The item reference (`<roadmap>/<stem>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`phase/<roadmap>/<stem>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Stem of the previous phase, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prev_phase: Option<String>,
    /// Stem of the next phase, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_phase: Option<String>,
    /// Implementation plans that implement this phase. Omitted entirely when
    /// empty, so a phase with no plan serializes exactly as it did before
    /// plans existed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<PlanRefJson>,
    /// Markdown body content.
    pub body: String,
}

impl PhaseJson {
    /// Attaches the plans implementing this phase.
    ///
    /// A builder rather than a `phase_to_json` parameter so every existing
    /// caller stays untouched and the common no-plan case keeps the exact
    /// bytes it had.
    #[must_use]
    pub fn with_plans(mut self, plans: Vec<PlanRefJson>) -> Self {
        self.plans = plans;
        self
    }
}

/// Roadmap summary for list output.
#[derive(Debug, Clone, Serialize)]
pub struct RoadmapSummaryJson {
    /// Roadmap slug.
    pub slug: String,
    /// The item reference (`<roadmap>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`roadmap/<roadmap>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Total number of phases.
    pub total_phases: usize,
    /// Number of completed phases.
    pub done_phases: usize,
    /// Progress as a human-readable string (e.g. "2/5 done").
    pub progress: String,
    /// The roadmap's status, computed from its phases'
    /// ([`computed_status`](crate::ops::roadmap::computed_status)):
    /// `not-started`, `in-progress` or `done`.
    pub status: &'static str,
    /// Priority level, if set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// Phase summary for list output.
#[derive(Debug, Clone, Serialize)]
pub struct PhaseSummaryJson {
    /// Phase number.
    pub number: u32,
    /// File-stem (e.g. `phase-1-design`).
    pub stem: String,
    /// The item reference (`<roadmap>/<stem>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`phase/<roadmap>/<stem>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PhaseStatus,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Estimated difficulty of the phase, if assessed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Difficulty>,
    /// Model tier that should run the phase, if assigned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelTier>,
}

/// Formats a roadmap progress label from done/total phase counts.
///
/// Returns `no phases` when `total` is zero, `complete` when every phase is
/// done, and `{done}/{total} done` otherwise. This is the shared wording used
/// by the JSON summary and (with an extra `not started` special-case at the
/// call site) the roadmap list.
#[must_use]
pub fn roadmap_progress_label(done: usize, total: usize) -> String {
    if total == 0 {
        "no phases".to_string()
    } else if done == total {
        "complete".to_string()
    } else {
        format!("{done}/{total} done")
    }
}

/// A roadmap's phase counts, under core's terminal-phase rule: a phase
/// counts as done when its status [`is_terminal`](PhaseStatus::is_terminal)
/// (`done` or `wont-fix`).
struct PhaseProgress {
    total: usize,
    done: usize,
    label: String,
    status: &'static str,
}

impl PhaseProgress {
    fn of(phases: &[(String, Document<Phase>)]) -> Self {
        let total = phases.len();
        let done = phases
            .iter()
            .filter(|(_, pd)| pd.frontmatter.status.is_terminal())
            .count();
        let statuses: Vec<PhaseStatus> =
            phases.iter().map(|(_, pd)| pd.frontmatter.status).collect();
        PhaseProgress {
            total,
            done,
            label: roadmap_progress_label(done, total),
            status: crate::ops::roadmap::computed_status(&statuses).as_str(),
        }
    }
}

/// Build a [`RoadmapJson`] from a roadmap document and its loaded phases.
///
/// When `revision` is `Some`, the resulting JSON surfaces the historical
/// SHA in the `revision` field so callers can tell that `body` was read
/// from history rather than HEAD.
pub fn roadmap_to_json(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
    revision: Option<&str>,
) -> RoadmapJson {
    let rm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Roadmap {
        roadmap: rm.roadmap.clone(),
    }));
    let progress = PhaseProgress::of(phases);
    RoadmapJson {
        kind: ItemKind::Roadmap,
        project: rm.project.clone(),
        slug: rm.roadmap.clone(),
        item_ref,
        review_ref,
        title: rm.title.clone(),
        total_phases: progress.total,
        done_phases: progress.done,
        progress: progress.label,
        status: progress.status,
        phases: phases
            .iter()
            .map(|(stem, pd)| phase_summary_to_json(&rm.roadmap, stem, pd))
            .collect(),
        dependencies: rm.dependencies.clone(),
        priority: rm.priority,
        tags: rm.tags.clone(),
        body: doc.body.clone(),
        revision: revision.map(String::from),
    }
}

/// Build a [`PhaseJson`] from a phase's project, stem, document and parent
/// roadmap slug.
///
/// `prev` and `next` are optional stems of adjacent phases. When `revision`
/// is `Some`, the resulting JSON surfaces the historical SHA in the
/// `revision` field.
pub fn phase_to_json(
    project: &str,
    stem: &str,
    doc: &Document<Phase>,
    roadmap: &str,
    prev: Option<&str>,
    next: Option<&str>,
    revision: Option<&str>,
) -> PhaseJson {
    let fm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }));
    PhaseJson {
        kind: ItemKind::Phase,
        project: project.to_string(),
        stem: stem.to_string(),
        phase: fm.phase,
        title: fm.title.clone(),
        status: fm.status,
        tags: fm.tags.clone(),
        completed: fm.completed,
        commit: fm.commit.clone(),
        started_head: fm.started_head.clone(),
        difficulty: fm.difficulty,
        model: fm.model,
        blocked_reason: fm.blocked_reason.clone(),
        gate_override: fm.gate_override.clone(),
        revision: revision.map(String::from),
        roadmap: roadmap.to_string(),
        item_ref,
        review_ref,
        prev_phase: prev.map(String::from),
        next_phase: next.map(String::from),
        plans: Vec::new(),
        body: doc.body.clone(),
    }
}

/// Build a [`RoadmapSummaryJson`] from a roadmap document and its phases.
pub fn roadmap_summary_to_json(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
) -> RoadmapSummaryJson {
    let rm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Roadmap {
        roadmap: rm.roadmap.clone(),
    }));
    let progress = PhaseProgress::of(phases);
    RoadmapSummaryJson {
        slug: rm.roadmap.clone(),
        item_ref,
        review_ref,
        title: rm.title.clone(),
        total_phases: progress.total,
        done_phases: progress.done,
        progress: progress.label,
        status: progress.status,
        priority: rm.priority,
        tags: rm.tags.clone(),
    }
}

/// Build a [`PhaseSummaryJson`] from a phase document, its stem, and its
/// parent roadmap's slug.
pub fn phase_summary_to_json(roadmap: &str, stem: &str, doc: &Document<Phase>) -> PhaseSummaryJson {
    let fm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }));
    PhaseSummaryJson {
        number: fm.phase,
        stem: stem.to_string(),
        item_ref,
        review_ref,
        title: fm.title.clone(),
        status: fm.status,
        tags: fm.tags.clone(),
        difficulty: fm.difficulty,
        model: fm.model,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_phase_doc(num: u32, title: &str, status: PhaseStatus) -> Document<Phase> {
        Document {
            frontmatter: Phase {
                phase: num,
                title: title.to_string(),
                status,
                tags: None,
                completed: if status == PhaseStatus::Done {
                    Some(NaiveDate::from_ymd_opt(2026, 3, 14).unwrap())
                } else {
                    None
                },
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    fn make_roadmap_doc(project: &str, slug: &str, title: &str) -> Document<Roadmap> {
        Document {
            frontmatter: Roadmap {
                project: project.to_string(),
                roadmap: slug.to_string(),
                title: title.to_string(),
                phases: Vec::new(),
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    #[test]
    fn roadmap_to_json_includes_phases() {
        let doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let phases = vec![
            (
                "phase-1-setup".to_string(),
                make_phase_doc(1, "Setup", PhaseStatus::Done),
            ),
            (
                "phase-2-impl".to_string(),
                make_phase_doc(2, "Impl", PhaseStatus::InProgress),
            ),
        ];
        let json = roadmap_to_json(&doc, &phases, None);
        assert_eq!(json.slug, "alpha");
        assert_eq!(json.phases.len(), 2);
        assert_eq!(json.phases[0].stem, "phase-1-setup");
        assert_eq!(json.phases[1].status, PhaseStatus::InProgress);
    }

    #[test]
    fn roadmap_summary_progress_labels() {
        let doc = make_roadmap_doc("acme", "a", "A");
        // No phases
        let s = roadmap_summary_to_json(&doc, &[]);
        assert_eq!(s.progress, "no phases");

        // All done
        let phases = vec![("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done))];
        let s = roadmap_summary_to_json(&doc, &phases);
        assert_eq!(s.progress, "complete");

        // Partial
        let phases = vec![
            ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
            (
                "p2".to_string(),
                make_phase_doc(2, "P2", PhaseStatus::InProgress),
            ),
        ];
        let s = roadmap_summary_to_json(&doc, &phases);
        assert_eq!(s.progress, "1/2 done");
    }

    #[test]
    fn roadmap_summary_to_json_counts_wont_fix_as_done() {
        let doc = make_roadmap_doc("acme", "a", "A");
        let phases = vec![
            ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
            (
                "p2".to_string(),
                make_phase_doc(2, "P2", PhaseStatus::WontFix),
            ),
        ];
        let s = roadmap_summary_to_json(&doc, &phases);
        assert_eq!(s.done_phases, 2);
        assert_eq!(s.progress, "complete");
    }

    #[test]
    fn phase_to_json_carries_started_head() {
        let mut doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        doc.frontmatter.started_head = Some("cafef00d".to_string());
        let json = phase_to_json("acme", "phase-1-setup", &doc, "acme", None, None, None);
        assert_eq!(json.started_head.as_deref(), Some("cafef00d"));
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(serialized.contains("\"started_head\":\"cafef00d\""));
    }

    #[test]
    fn phase_to_json_names_its_project() {
        let doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        let json = phase_to_json("acme", "phase-1-setup", &doc, "alpha", None, None, None);
        assert_eq!(json.project, "acme");
        assert_eq!(serde_json::to_value(&json).unwrap()["project"], "acme");
    }

    #[test]
    fn phase_summary_fields() {
        let doc = make_phase_doc(3, "Review", PhaseStatus::NotStarted);
        let s = phase_summary_to_json("rm", "phase-3-review", &doc);
        assert_eq!(s.number, 3);
        assert_eq!(s.stem, "phase-3-review");
        assert_eq!(s.status, PhaseStatus::NotStarted);
    }

    #[test]
    fn optional_fields_skipped_when_none() {
        let phase_doc = make_phase_doc(1, "X", PhaseStatus::NotStarted);
        let pj = phase_to_json("acme", "phase-1-x", &phase_doc, "rm", None, None, None);
        let serialized = serde_json::to_string(&pj).unwrap();
        assert!(!serialized.contains("completed"));
        assert!(!serialized.contains("tags"));

        let psj = phase_summary_to_json("rm", "phase-1-x", &phase_doc);
        let serialized = serde_json::to_string(&psj).unwrap();
        assert!(!serialized.contains("tags"));

        let rm_doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let rj = roadmap_to_json(&rm_doc, &[], None);
        let serialized = serde_json::to_string(&rj).unwrap();
        assert!(!serialized.contains("tags"));

        let rsj = roadmap_summary_to_json(&rm_doc, &[]);
        let serialized = serde_json::to_string(&rsj).unwrap();
        assert!(!serialized.contains("tags"));
    }

    #[test]
    fn roadmap_and_phase_tags_round_trip_through_json() {
        let mut rm_doc = make_roadmap_doc("acme", "alpha", "Alpha");
        rm_doc.frontmatter.tags = Some(vec!["api".to_string(), "cli".to_string()]);
        let rj = roadmap_to_json(&rm_doc, &[], None);
        assert_eq!(rj.tags, Some(vec!["api".to_string(), "cli".to_string()]));
        let rsj = roadmap_summary_to_json(&rm_doc, &[]);
        assert_eq!(rsj.tags, Some(vec!["api".to_string(), "cli".to_string()]));

        let mut p_doc = make_phase_doc(1, "X", PhaseStatus::NotStarted);
        p_doc.frontmatter.tags = Some(vec!["infra".to_string()]);
        let pj = phase_to_json("acme", "phase-1-x", &p_doc, "rm", None, None, None);
        assert_eq!(pj.tags, Some(vec!["infra".to_string()]));
        let psj = phase_summary_to_json("rm", "phase-1-x", &p_doc);
        assert_eq!(psj.tags, Some(vec!["infra".to_string()]));
    }

    #[test]
    fn item_json_carries_ref_and_review_ref_per_kind() {
        let rm_doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let phase_doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        let phases = vec![("phase-1-setup".to_string(), phase_doc.clone())];
        let rj = roadmap_to_json(&rm_doc, &phases, None);
        assert_eq!(rj.item_ref, "alpha");
        assert_eq!(rj.review_ref, "roadmap/alpha");
        assert_eq!(rj.phases[0].item_ref, "alpha/phase-1-setup");
        assert_eq!(rj.phases[0].review_ref, "phase/alpha/phase-1-setup");
        let rsj = roadmap_summary_to_json(&rm_doc, &phases);
        assert_eq!(
            (rsj.item_ref.as_str(), rsj.review_ref.as_str()),
            ("alpha", "roadmap/alpha")
        );

        let pj = phase_to_json(
            "acme",
            "phase-1-setup",
            &phase_doc,
            "alpha",
            None,
            None,
            None,
        );
        assert_eq!(pj.item_ref, "alpha/phase-1-setup");
        assert_eq!(pj.review_ref, "phase/alpha/phase-1-setup");

        let value = serde_json::to_value(&rj).unwrap();
        assert_eq!(value["ref"], "alpha");
        assert_eq!(value["phases"][0]["ref"], "alpha/phase-1-setup");
    }

    #[test]
    fn roadmap_to_json_progress_counts_wont_fix_as_done() {
        let doc = make_roadmap_doc("acme", "a", "A");
        let phases = vec![
            ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
            (
                "p2".to_string(),
                make_phase_doc(2, "P2", PhaseStatus::WontFix),
            ),
            (
                "p3".to_string(),
                make_phase_doc(3, "P3", PhaseStatus::InProgress),
            ),
        ];
        let json = roadmap_to_json(&doc, &phases, None);
        assert_eq!(json.total_phases, 3);
        assert_eq!(json.done_phases, 2);
        assert_eq!(json.progress, "2/3 done");
    }

    #[test]
    fn roadmap_json_phases_are_summaries_without_body() {
        let doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let mut phase_doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        phase_doc.body = "Detailed phase body content.".to_string();
        let phases = vec![("phase-1-setup".to_string(), phase_doc)];
        let json = roadmap_to_json(&doc, &phases, None);
        let serialized = serde_json::to_string(&json).unwrap();
        // Phase summaries should not contain body content
        assert!(!serialized.contains("Detailed phase body content"));
        // But the roadmap's own body should be present
        assert_eq!(json.phases[0].title, "Setup");
        assert_eq!(json.phases[0].number, 1);
    }

    #[test]
    fn progress_label_no_phases() {
        assert_eq!(roadmap_progress_label(0, 0), "no phases");
    }

    #[test]
    fn progress_label_complete() {
        assert_eq!(roadmap_progress_label(3, 3), "complete");
    }

    #[test]
    fn progress_label_partial() {
        assert_eq!(roadmap_progress_label(1, 3), "1/3 done");
    }

    #[test]
    fn progress_label_zero_done_with_phases() {
        assert_eq!(roadmap_progress_label(0, 3), "0/3 done");
    }
}
