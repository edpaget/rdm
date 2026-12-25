//! The estimator-history corpus: one JSONL record per finished phase
//! or task, carrying the body as it was when work began and the outcome that
//! followed.

use std::path::Path;

use rdm_ext_reviews::model::Verdict;
use rdm_kernel::Timestamp;
use serde::{Deserialize, Serialize};

use super::dispatch_index::Profile;
use super::score::{burden, stage_burden};

/// The eras the corpus is analysed within, oldest first.
pub const ERAS: [&str; 3] = ["pre-tier", "tier", "effort"];

/// The difficulty ratings, in ordinal order.
pub const DIFFICULTIES: [&str; 4] = ["trivial", "easy", "moderate", "hard"];

/// The observed outcome of one item after it was dispatched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// Submitted reviews of the item's implementation plans.
    pub plan_review_rounds: u32,
    /// Of those, the ones whose verdict was `request-changes`.
    pub plan_changes_requested: u32,
    /// Implementation plans of the item that ended `superseded`.
    pub superseded_plans: u32,
    /// Submitted code reviews: change reviews implementing one of the item's
    /// plans, or (for an item with no plan) document reviews of the item.
    pub code_review_rounds: u32,
    /// Of those, the ones whose verdict was `request-changes`.
    pub code_changes_requested: u32,
    /// Comments on the item's `request-changes` reviews (plan and code): the
    /// gating findings that survived.
    pub blocking_findings: u32,
    /// `needs-review` → `in-progress` transitions in the item's history.
    pub review_bounces: u32,
    /// Entries into `blocked` in the item's history.
    pub parks: u32,
    /// Run units for the item whose outcome was `escalated`.
    pub escalations: u32,
    /// The highest run-unit attempt for the item, when any run recorded it.
    pub dispatch_attempts: Option<u32>,
    /// Verify-gate failures: never recorded in plan data, so always `null`.
    pub verify_failures: Option<u32>,
    /// Input + output tokens over the item's dispatch units, from those that
    /// have a value ([`CorpusItem::dispatch_units_with_tokens`]); `None` when
    /// none has.
    pub tokens: Option<u64>,
}

/// What happened to an item while it was planned, or while it was
/// implemented.
///
/// A stage is observed when a review of it was submitted. Without one nothing
/// says how it went, so its burden is unknown, not zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StageOutcome {
    /// Whether the stage has a submitted review.
    pub observed: bool,
    /// Its submitted reviews.
    pub review_rounds: u32,
    /// Of those, the ones whose verdict was `request-changes`.
    pub changes_requested: u32,
    /// Comments on those.
    pub blocking_findings: u32,
    /// `needs-review` → `in-progress` transitions; always 0 for planning.
    pub review_bounces: u32,
    /// Entries into `blocked` during the stage.
    pub parks: u32,
    /// Run units that ended `escalated` during the stage.
    pub escalations: u32,
    /// [`stage_burden`] of the above; `None` when not observed.
    pub burden: Option<u32>,
}

/// When an item's implementation began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImplementationStart {
    /// The instant.
    pub at: Timestamp,
    /// What it was read from.
    pub source: StartSource,
}

/// What an [`ImplementationStart`] was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartSource {
    /// The launch of the first implementer, in the dispatch index.
    DispatchIndex,
    /// The first approval of one of the item's plans.
    PlanApproval,
    /// The dispatch revision of an item without a plan.
    Dispatch,
}

/// The plan an item was implemented from, as it stood when that began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanSnapshot {
    /// The plan's slug.
    pub slug: String,
    /// When it was last approved before the implementation began.
    pub approved_at: Timestamp,
    /// The plan-repo revision the text is from.
    pub sha: String,
    /// The plan's text.
    pub body: String,
}

/// Why an item has no [`PlanSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanAbsent {
    /// The item has no plan.
    NoPlan,
    /// None of its plans had been approved by then.
    NotApproved,
    /// The approved plan had not been committed by then.
    NotCommitted,
}

/// One submitted review of a plan, with what it said then. What was written
/// later (replies, comment statuses, applied commits) is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanRound {
    /// The review id.
    pub review: String,
    /// The slug of the plan reviewed.
    pub plan: String,
    /// When it was submitted.
    pub submitted: Timestamp,
    /// Its verdict.
    pub verdict: Verdict,
    /// Its summary.
    pub summary: String,
    /// The text of each comment.
    pub comments: Vec<String>,
}

/// One corpus record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusItem {
    /// The project the item belongs to.
    pub project: String,
    /// `phase/<roadmap>/<stem>` or `task/<slug>`, unique within the project.
    pub id: String,
    /// `phase` or `task`.
    pub kind: String,
    /// The item's title.
    pub title: String,
    /// The first revision whose status left `not-started` / `open`.
    pub dispatch_sha: String,
    /// When that revision was committed (RFC 3339, UTC).
    pub dispatched_at: String,
    /// `pre-tier`, `tier` or `effort` (see [`ERAS`]).
    pub era: String,
    /// `dev` or `heldout`, derived from the id's sha256.
    pub split: String,
    /// The body as it was in the revision before dispatch.
    pub pre_dispatch_body: String,
    /// The difficulty recorded on the item at dispatch, if any.
    pub recorded_difficulty: Option<String>,
    /// The item's current (terminal) status.
    pub final_status: String,
    /// What happened after dispatch.
    pub outcome: Outcome,
    /// [`burden`] of [`outcome`](Self::outcome), stored so the corpus is
    /// self-describing.
    pub burden: u32,
    /// The run-unit entries recorded for the item.
    pub dispatch_units: u32,
    /// Of those, the ones [`Outcome::tokens`] is summed over.
    pub dispatch_units_with_tokens: u32,
    /// What the item's planner ran on, where known.
    pub planner: Option<Profile>,
    /// What the item's implementer ran on, where known.
    pub implementer: Option<Profile>,
    /// When the implementation began; `None` when nothing says.
    pub implementation_start: Option<ImplementationStart>,
    /// The approved plan as it stood then.
    pub plan: Option<PlanSnapshot>,
    /// Why [`plan`](Self::plan) is `None`; `None` when it is not.
    pub plan_absent: Option<PlanAbsent>,
    /// The plan reviews submitted by then, oldest first.
    pub plan_rounds: Vec<PlanRound>,
    /// How planning went.
    pub planning: StageOutcome,
    /// How the implementation went.
    pub implementation: StageOutcome,
}

/// An item named with its project, `<project> <id>`: two projects may hold
/// the same id, so an id alone does not say which item is meant.
#[must_use]
pub fn item_label(project: &str, id: &str) -> String {
    format!("{project} {id}")
}

/// Why a corpus record is invalid. An `item` is named as [`item_label`] does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorpusError {
    /// A line is not a JSON corpus record.
    Malformed {
        /// 1-based line number.
        line: usize,
        /// The parser's message.
        message: String,
    },
    /// The pre-dispatch body is empty.
    EmptyBody(String),
    /// The era is not one of [`ERAS`].
    UnknownEra {
        /// The item.
        item: String,
        /// The era found.
        era: String,
    },
    /// The stored burden does not match the outcome's components.
    BurdenMismatch {
        /// The item.
        item: String,
        /// The stored value.
        stored: u32,
        /// The value the components give.
        computed: u32,
    },
    /// The recorded difficulty is not one of [`DIFFICULTIES`].
    UnknownDifficulty {
        /// The item.
        item: String,
        /// The value found.
        difficulty: String,
    },
    /// A stage's `observed`, its review count and its burden disagree.
    StageMismatch {
        /// The item.
        item: String,
        /// `planning` or `implementation`.
        stage: &'static str,
    },
    /// Not exactly one of a plan and a reason for its absence is given.
    PlanMismatch(String),
    /// A plan review round is later than the start of the implementation, or
    /// that start is unknown.
    LateRound {
        /// The item.
        item: String,
        /// The review.
        review: String,
    },
}

impl std::fmt::Display for CorpusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed { line, message } => {
                write!(f, "corpus line {line} is not a corpus record: {message}")
            }
            Self::EmptyBody(item) => write!(f, "{item}: the pre-dispatch body is empty"),
            Self::UnknownEra { item, era } => write!(
                f,
                "{item}: unknown era {era:?} (expected one of {})",
                ERAS.join(", ")
            ),
            Self::BurdenMismatch {
                item,
                stored,
                computed,
            } => write!(
                f,
                "{item}: stored burden {stored} does not match its components ({computed})"
            ),
            Self::UnknownDifficulty { item, difficulty } => {
                write!(f, "{item}: unknown recorded difficulty {difficulty:?}")
            }
            Self::StageMismatch { item, stage } => write!(
                f,
                "{item}: the {stage} outcome is observed, reviewed and given a burden only in part, or its burden does not match its components"
            ),
            Self::PlanMismatch(item) => write!(
                f,
                "{item}: expected either a plan or the reason there is none"
            ),
            Self::LateRound { item, review } => write!(
                f,
                "{item}: plan review {review} is not known to precede the implementation"
            ),
        }
    }
}

impl std::error::Error for CorpusError {}

/// Checks one record's invariants.
///
/// # Errors
///
/// The first invariant the record breaks.
pub fn validate_item(item: &CorpusItem) -> Result<(), CorpusError> {
    let label = || item_label(&item.project, &item.id);
    if item.pre_dispatch_body.trim().is_empty() {
        return Err(CorpusError::EmptyBody(label()));
    }
    if !ERAS.contains(&item.era.as_str()) {
        return Err(CorpusError::UnknownEra {
            item: label(),
            era: item.era.clone(),
        });
    }
    if let Some(d) = &item.recorded_difficulty
        && !DIFFICULTIES.contains(&d.as_str())
    {
        return Err(CorpusError::UnknownDifficulty {
            item: label(),
            difficulty: d.clone(),
        });
    }
    let computed = burden(&item.outcome);
    if computed != item.burden {
        return Err(CorpusError::BurdenMismatch {
            item: label(),
            stored: item.burden,
            computed,
        });
    }
    // docs/estimator-history-eval.md#planning-and-implementation-outcomes: a
    // stage without a review is unknown, and never reads as clean.
    for (stage, s) in [
        ("planning", &item.planning),
        ("implementation", &item.implementation),
    ] {
        if s.observed != (s.review_rounds > 0) || s.burden != stage_burden(s) {
            return Err(CorpusError::StageMismatch {
                item: label(),
                stage,
            });
        }
    }
    if item.plan.is_some() == item.plan_absent.is_some() {
        return Err(CorpusError::PlanMismatch(label()));
    }
    // docs/estimator-history-eval.md#when-implementation-began: a record must
    // not hold what came after.
    let start = item.implementation_start.map(|s| s.at);
    if let Some(late) = item
        .plan_rounds
        .iter()
        .find(|r| start.is_none_or(|at| r.submitted > at))
    {
        return Err(CorpusError::LateRound {
            item: label(),
            review: late.review.clone(),
        });
    }
    Ok(())
}

/// Parses corpus JSONL text and validates every record.
///
/// # Errors
///
/// The first malformed or invalid record.
pub fn parse_corpus(text: &str) -> Result<Vec<CorpusItem>, CorpusError> {
    let mut items = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let item: CorpusItem = serde_json::from_str(line).map_err(|e| CorpusError::Malformed {
            line: i + 1,
            message: e.to_string(),
        })?;
        validate_item(&item)?;
        items.push(item);
    }
    Ok(items)
}

/// Reads and validates a corpus file.
///
/// # Errors
///
/// When the file cannot be read, or as for [`parse_corpus`].
pub fn load_corpus(path: &Path) -> Result<Vec<CorpusItem>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read corpus {}: {e}", path.display()))?;
    parse_corpus(&text).map_err(|e| e.to_string())
}

/// Renders records as JSONL, one per line, in the given order.
///
/// # Errors
///
/// When a record cannot be serialized.
pub fn to_jsonl<T: Serialize>(items: &[T]) -> Result<String, String> {
    let mut out = String::new();
    for item in items {
        out.push_str(&serde_json::to_string(item).map_err(|e| e.to_string())?);
        out.push('\n');
    }
    Ok(out)
}

/// The deterministic split of an id: `heldout` for a quarter of ids (the
/// first sha256 byte divisible by four), `dev` otherwise. No RNG.
#[must_use]
pub fn split_of(id: &str) -> &'static str {
    use sha2::{Digest, Sha256};
    if Sha256::digest(id.as_bytes())[0] % 4 == 0 {
        "heldout"
    } else {
        "dev"
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An approved plan with the text `body`.
    pub(crate) fn plan_snapshot(body: &str) -> PlanSnapshot {
        PlanSnapshot {
            slug: "a-plan".to_owned(),
            approved_at: "2026-10-01T00:00:00Z".parse().unwrap(),
            sha: "abc".to_owned(),
            body: body.to_owned(),
        }
    }

    /// An item of project `p`.
    pub(crate) fn item(id: &str, era: &str, outcome: Outcome) -> CorpusItem {
        CorpusItem {
            project: "p".to_owned(),
            id: id.to_owned(),
            kind: "phase".to_owned(),
            title: id.to_owned(),
            dispatch_sha: "abc".to_owned(),
            dispatched_at: "2026-10-01T00:00:00Z".to_owned(),
            era: era.to_owned(),
            split: split_of(id).to_owned(),
            pre_dispatch_body: "do the thing".to_owned(),
            recorded_difficulty: None,
            final_status: "done".to_owned(),
            burden: burden(&outcome),
            outcome,
            dispatch_units: 0,
            dispatch_units_with_tokens: 0,
            planner: None,
            implementer: None,
            implementation_start: None,
            plan: None,
            plan_absent: Some(PlanAbsent::NoPlan),
            plan_rounds: Vec::new(),
            planning: StageOutcome::default(),
            implementation: StageOutcome::default(),
        }
    }

    #[test]
    fn a_valid_item_round_trips_through_jsonl() {
        let it = item(
            "phase/a/phase-1-x",
            "effort",
            Outcome {
                review_bounces: 1,
                ..Outcome::default()
            },
        );
        let text = to_jsonl(std::slice::from_ref(&it)).unwrap();
        assert!(text.contains("\"preDispatchBody\""));
        assert_eq!(parse_corpus(&text).unwrap(), vec![it]);
    }

    #[test]
    fn validation_names_each_broken_invariant() {
        let mut it = item("task/t", "tier", Outcome::default());
        it.pre_dispatch_body = "  \n".to_owned();
        assert_eq!(
            validate_item(&it),
            Err(CorpusError::EmptyBody("p task/t".to_owned()))
        );

        let mut it = item("task/t", "bronze-age", Outcome::default());
        it.burden = 0;
        assert!(matches!(
            validate_item(&it),
            Err(CorpusError::UnknownEra { .. })
        ));

        let mut it = item("task/t", "tier", Outcome::default());
        it.burden = 3;
        assert_eq!(
            validate_item(&it),
            Err(CorpusError::BurdenMismatch {
                item: "p task/t".to_owned(),
                stored: 3,
                computed: 0
            })
        );

        let mut it = item("task/t", "tier", Outcome::default());
        it.recorded_difficulty = Some("medium".to_owned());
        assert!(matches!(
            validate_item(&it),
            Err(CorpusError::UnknownDifficulty { .. })
        ));
    }

    #[test]
    fn a_stage_is_observed_exactly_when_it_has_a_review_and_a_burden() {
        let valid = |planning: StageOutcome| {
            let mut it = item("task/t", "tier", Outcome::default());
            it.planning = planning;
            let first = validate_item(&it);
            it.implementation = std::mem::take(&mut it.planning);
            assert_eq!(validate_item(&it).is_ok(), first.is_ok(), "{planning:?}");
            first.is_ok()
        };
        let observed = StageOutcome {
            observed: true,
            review_rounds: 2,
            changes_requested: 1,
            parks: 1,
            burden: Some(3),
            ..StageOutcome::default()
        };
        assert!(valid(StageOutcome::default()));
        assert!(valid(observed));
        // A stage nobody reviewed is not a clean one.
        assert!(!valid(StageOutcome {
            burden: Some(0),
            ..StageOutcome::default()
        }));
        for broken in [
            StageOutcome {
                observed: false,
                ..observed
            },
            StageOutcome {
                review_rounds: 0,
                ..observed
            },
            StageOutcome {
                burden: None,
                ..observed
            },
            StageOutcome {
                burden: Some(2),
                ..observed
            },
        ] {
            assert!(!valid(broken), "{broken:?}");
        }
    }

    #[test]
    fn a_record_holds_nothing_from_after_the_implementation_began() {
        let at = |s: &str| s.parse::<Timestamp>().unwrap();
        let mut it = item("task/t", "tier", Outcome::default());
        it.plan_rounds = vec![PlanRound {
            review: "rev-1".to_owned(),
            plan: "t-plan".to_owned(),
            submitted: at("2026-10-01T12:00:00Z"),
            verdict: Verdict::Approve,
            summary: String::new(),
            comments: Vec::new(),
        }];
        let late = Err(CorpusError::LateRound {
            item: "p task/t".to_owned(),
            review: "rev-1".to_owned(),
        });
        assert_eq!(validate_item(&it), late);
        for (start, want) in [
            ("2026-10-01T11:59:59Z", late),
            ("2026-10-01T12:00:00Z", Ok(())),
        ] {
            it.implementation_start = Some(ImplementationStart {
                at: at(start),
                source: StartSource::PlanApproval,
            });
            assert_eq!(validate_item(&it), want, "{start}");
        }
        it.plan_absent = None;
        assert_eq!(
            validate_item(&it),
            Err(CorpusError::PlanMismatch("p task/t".to_owned()))
        );
    }

    #[test]
    fn a_malformed_line_is_reported_with_its_number() {
        let err = parse_corpus("\n{not json}\n").unwrap_err();
        assert!(matches!(err, CorpusError::Malformed { line: 2, .. }));
    }

    #[test]
    fn split_is_deterministic_and_roughly_a_quarter() {
        assert_eq!(split_of("task/x"), split_of("task/x"));
        let heldout = (0..400)
            .filter(|i| split_of(&format!("task/t{i}")) == "heldout")
            .count();
        assert!((60..140).contains(&heldout), "{heldout}");
    }
}
