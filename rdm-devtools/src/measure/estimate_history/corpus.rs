//! The frozen estimator-history corpus: one JSONL record per finished phase
//! or task, carrying the body as it was when work began and the outcome that
//! followed.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::score::burden;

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
    /// Input + output tokens from `rdm cost report`, when mined with
    /// `--with-tokens` and the item's runs joined to transcripts.
    pub tokens: Option<u64>,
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
