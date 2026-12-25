//! The two things an estimate can predict: how planning went, and how the
//! implementation went. They are scored apart, and each has items of its own.

use serde::{Deserialize, Serialize};

use super::corpus::CorpusItem;
use crate::measure::refuter_agreement::dispatch::EFFORTS;

/// The effort of an item when nothing says what it was.
pub const UNKNOWN_EFFORT: &str = "unknown";

/// What a rating is held against.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    /// The rework of the item's plan.
    Planning,
    /// The rework of its implementation.
    Implementation,
}

impl Target {
    /// Both, in the order every output gives them.
    pub const ALL: [Self; 2] = [Self::Planning, Self::Implementation];

    /// The targets of a command that was given `given`: those, or all when it
    /// was given none.
    #[must_use]
    pub fn chosen(given: &[Self]) -> Vec<Self> {
        let chosen = |t: &Self| given.is_empty() || given.contains(t);
        Self::ALL.into_iter().filter(chosen).collect()
    }

    /// `planning` or `implementation`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Planning => "planning",
            Self::Implementation => "implementation",
        }
    }

    /// The burden of `item` that counts for this target; `None` when the item
    /// is not eligible for it.
    // docs/estimator-history-eval.md#two-targets: an item whose stage nobody
    // reviewed is left out here, never counted as clean.
    #[must_use]
    pub fn burden(self, item: &CorpusItem) -> Option<u32> {
        match self {
            // From its parts: the stage's own burden also counts parks and
            // escalations, and knows nothing of superseded plans.
            Self::Planning => item
                .planning
                .observed
                .then(|| item.planning.changes_requested + item.outcome.superseded_plans),
            // Without the plan the implementation prompt has nothing to read.
            Self::Implementation => item.plan.as_ref().and(item.implementation.burden),
        }
    }

    /// The effort the target's agent was given: one of [`EFFORTS`], else
    /// [`UNKNOWN_EFFORT`].
    #[must_use]
    pub fn effort(self, item: &CorpusItem) -> &'static str {
        let profile = match self {
            Self::Planning => &item.planner,
            Self::Implementation => &item.implementer,
        };
        let given = profile.as_ref().and_then(|p| p.effort.as_deref());
        EFFORTS
            .into_iter()
            .find(|e| Some(*e) == given)
            .unwrap_or(UNKNOWN_EFFORT)
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Whether `item` counts as planning without rework although its planning was
/// parked or escalated.
#[must_use]
pub fn planning_stopped_without_rework(item: &CorpusItem) -> bool {
    Target::Planning.burden(item) == Some(0) && item.planning.parks + item.planning.escalations > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::corpus::tests::{item, plan_snapshot};
    use crate::measure::estimate_history::corpus::{Outcome, StageOutcome};
    use crate::measure::estimate_history::dispatch_index::Profile;
    use crate::measure::estimate_history::score::stage_burden;

    fn stage(changes_requested: u32, parks: u32) -> StageOutcome {
        let mut s = StageOutcome {
            observed: true,
            review_rounds: changes_requested + 1,
            changes_requested,
            parks,
            ..StageOutcome::default()
        };
        s.burden = stage_burden(&s);
        s
    }

    #[test]
    fn planning_rework_is_a_change_request_or_a_superseded_plan() {
        let burden = |planning, superseded_plans| {
            let mut it = item("task/t", "effort", Outcome::default());
            it.outcome.superseded_plans = superseded_plans;
            it.planning = planning;
            (
                Target::Planning.burden(&it),
                planning_stopped_without_rework(&it),
            )
        };
        assert_eq!(burden(stage(2, 0), 1), (Some(3), false));
        assert_eq!(burden(stage(0, 0), 0), (Some(0), false));
        assert_eq!(burden(stage(0, 1), 0), (Some(0), true));
        assert_eq!(burden(stage(1, 1), 0), (Some(1), false));
        assert_eq!(burden(StageOutcome::default(), 1), (None, false));
    }

    #[test]
    fn an_implementation_counts_when_it_was_reviewed_and_its_plan_is_recorded() {
        let mut it = item("task/t", "effort", Outcome::default());
        it.implementation = stage(1, 1);
        assert_eq!(Target::Implementation.burden(&it), None, "no plan");
        it.plan = Some(plan_snapshot("the plan"));
        assert_eq!(Target::Implementation.burden(&it), Some(3));
        it.implementation = StageOutcome::default();
        assert_eq!(Target::Implementation.burden(&it), None, "not reviewed");
    }

    #[test]
    fn each_target_has_the_effort_of_its_own_agent() {
        let ran_at = |effort: Option<&str>| {
            Some(Profile {
                model: "opus".to_owned(),
                effort: effort.map(str::to_owned),
                source: "run-round".to_owned(),
            })
        };
        let mut it = item("task/t", "effort", Outcome::default());
        it.planner = ran_at(Some("high"));
        it.implementer = ran_at(Some("low"));
        assert_eq!(Target::Planning.effort(&it), "high");
        assert_eq!(Target::Implementation.effort(&it), "low");
        for unknown in [None, ran_at(None), ran_at(Some("extreme"))] {
            it.planner = unknown;
            assert_eq!(Target::Planning.effort(&it), UNKNOWN_EFFORT);
        }
    }
}
