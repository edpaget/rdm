//! Plan JSON: the shapes `rdm plan show`, `plan list`, `plan create` and
//! the `plan.*` operations print.
//!
//! Pure mappers, like every `*_to_json` in [`rdm_core::json`]. The `plans`
//! back-reference a phase or task carries
//! ([`rdm_core::json::PlanRefJson`]) is phase and task output and stays
//! there.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use crate::model::{Plan, PlanStatus};
use rdm_core::document::Document;
use rdm_core::model::ReviewTarget;
use rdm_extkit::items::ReviewRecord;

/// Full implementation-plan detail with body and the reviews on it.
#[derive(Debug, Clone, Serialize)]
pub struct PlanJson {
    /// Plan slug.
    pub slug: String,
    /// Project the plan belongs to.
    pub project: String,
    /// Human-readable title.
    pub title: String,
    /// Current status (derived from reviews).
    pub status: PlanStatus,
    /// The phase or task this plan implements, as the canonical `rdm:` URI.
    pub implements: String,
    /// The earlier plan this one replaces, as the canonical `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    /// Creation date.
    pub created: NaiveDate,
    /// Last-modified date.
    pub updated: NaiveDate,
    /// Markdown body content.
    pub body: String,
    /// Reviews targeting this plan, in id order. Omitted when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<PlanReviewRefJson>,
    /// `change/<sha>` reviews whose `implements` names this plan, in id
    /// order. Omitted when empty.
    ///
    /// Deliberately distinct from `reviews`: that list is reviews **on**
    /// this plan document (feedback about the plan), while this one is
    /// reviews of the **code** written against it. Conflating them would
    /// make `rdm plan show`'s verdict summary meaningless.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub change_reviews: Vec<PlanChangeReviewJson>,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

impl PlanJson {
    /// Attaches the change reviews implementing this plan.
    ///
    /// A builder rather than a [`plan_to_json`] parameter so every existing
    /// caller stays untouched and a plan with no change reviews keeps the
    /// exact bytes it had.
    #[must_use]
    pub fn with_change_reviews(mut self, change_reviews: Vec<PlanChangeReviewJson>) -> Self {
        self.change_reviews = change_reviews;
        self
    }
}

/// Plan summary for list output (no body, no reviews).
#[derive(Debug, Clone, Serialize)]
pub struct PlanSummaryJson {
    /// Plan slug.
    pub slug: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PlanStatus,
    /// The phase or task this plan implements, as the canonical `rdm:` URI.
    pub implements: String,
    /// The earlier plan this one replaces, as the canonical `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    /// Creation date.
    pub created: NaiveDate,
    /// Last-modified date.
    pub updated: NaiveDate,
}

/// A back-reference to a review, embedded in the plan it targets.
#[derive(Debug, Clone, Serialize)]
pub struct PlanReviewRefJson {
    /// Review id.
    pub id: String,
    /// Who authored the review.
    pub author: String,
    /// Lifecycle state, as the review stores it.
    pub state: String,
    /// Verdict stamped on submit, as stored; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<String>,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<DateTime<Utc>>,
}

/// A reference to a `change/<sha>` review implementing a plan, embedded in
/// that plan's detail output.
#[derive(Debug, Clone, Serialize)]
pub struct PlanChangeReviewJson {
    /// Review id.
    pub id: String,
    /// The reviewed change's head SHA.
    pub head: String,
    /// Lifecycle state, as the review stores it.
    pub state: String,
    /// Verdict stamped on submit, as stored; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<String>,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<DateTime<Utc>>,
}

/// Maps a review's record into a [`PlanChangeReviewJson`].
///
/// Returns `None` for a review whose target is not a
/// [`ReviewTarget::Change`] — a caller that fed it a plain document review
/// gets nothing rather than a row with an invented head.
#[must_use]
pub fn plan_change_review_to_json(review: &ReviewRecord) -> Option<PlanChangeReviewJson> {
    let ReviewTarget::Change { head, .. } = &review.target else {
        return None;
    };
    Some(PlanChangeReviewJson {
        id: review.id.clone(),
        head: head.clone(),
        state: review.state.clone(),
        verdict: review.verdict.clone(),
        submitted: review.submitted,
    })
}

/// Build a [`PlanJson`] from a plan document, its slug, and the reviews
/// targeting it.
///
/// `reviews` is what the caller already read (see
/// [`crate::ops::plan_reviews`]); a pure mapper, like every other
/// `*_to_json` here. When `revision` is `Some`, the resulting JSON surfaces
/// the historical SHA in the `revision` field.
pub fn plan_to_json(
    slug: &str,
    doc: &Document<Plan>,
    reviews: &[ReviewRecord],
    revision: Option<&str>,
) -> PlanJson {
    let fm = &doc.frontmatter;
    PlanJson {
        slug: slug.to_string(),
        project: fm.project.clone(),
        title: fm.title.clone(),
        status: fm.status,
        implements: format!("rdm:{}", fm.implements.label()),
        supersedes: fm.supersedes.as_ref().map(|r| format!("rdm:{}", r.label())),
        created: fm.created,
        updated: fm.updated,
        body: doc.body.clone(),
        reviews: reviews
            .iter()
            .map(|review| PlanReviewRefJson {
                id: review.id.clone(),
                author: review.author.clone(),
                state: review.state.clone(),
                verdict: review.verdict.clone(),
                submitted: review.submitted,
            })
            .collect(),
        change_reviews: Vec::new(),
        revision: revision.map(String::from),
    }
}

/// Build the [`PlanJson`] `plan show` prints: [`plan_to_json`] with the
/// reviews on the plan, plus the `change/` reviews of the code written
/// against it (those [`plan_change_review_to_json`] maps).
pub fn plan_detail_to_json(
    slug: &str,
    doc: &Document<Plan>,
    reviews: &[ReviewRecord],
    change_reviews: &[ReviewRecord],
    revision: Option<&str>,
) -> PlanJson {
    plan_to_json(slug, doc, reviews, revision).with_change_reviews(
        change_reviews
            .iter()
            .filter_map(plan_change_review_to_json)
            .collect(),
    )
}

/// Build a [`PlanSummaryJson`] from a plan document and its slug.
pub fn plan_summary_to_json(slug: &str, doc: &Document<Plan>) -> PlanSummaryJson {
    let fm = &doc.frontmatter;
    PlanSummaryJson {
        slug: slug.to_string(),
        title: fm.title.clone(),
        status: fm.status,
        implements: format!("rdm:{}", fm.implements.label()),
        supersedes: fm.supersedes.as_ref().map(|r| format!("rdm:{}", r.label())),
        created: fm.created,
        updated: fm.updated,
    }
}
