//! What a Workflow of rdm's autonomous lane does, told from its name.
//!
//! The one table of those names for the tools that split a session's spend by
//! what it was for: [`super::scbench::stages`] and
//! [`super::estimate_history::dispatch_index`].

/// What a Workflow does for the lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneWorkflow {
    /// Reviews a plan.
    PlanReview,
    /// Reviews a change.
    CodeReview,
    /// Rates the difficulty of phases.
    Estimate,
    /// Anything else.
    Other,
}

impl LaneWorkflow {
    /// The workflow called `name`, with or without a plugin prefix.
    #[must_use]
    pub fn named(name: &str) -> Self {
        match bare(name) {
            "rdm-wf-plan-review" => Self::PlanReview,
            "rdm-wf-review-refute-fix" => Self::CodeReview,
            "rdm-wf-estimate" => Self::Estimate,
            _ => Self::Other,
        }
    }
}

/// The name of a workflow, agent type or skill without the plugin it comes
/// from: what follows the last `:` (`rdm:rdm-effort-medium` ->
/// `rdm-effort-medium`).
#[must_use]
pub fn bare(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workflow_is_known_by_its_name_with_or_without_a_plugin() {
        for (name, want) in [
            ("rdm-wf-plan-review", LaneWorkflow::PlanReview),
            ("rdm-wf-review-refute-fix", LaneWorkflow::CodeReview),
            ("rdm-wf-estimate", LaneWorkflow::Estimate),
            ("rdm-wf-backlog", LaneWorkflow::Other),
            ("rdm-wf-plan-review-2", LaneWorkflow::Other),
            ("", LaneWorkflow::Other),
        ] {
            assert_eq!(LaneWorkflow::named(name), want, "{name}");
            let prefixed = format!("rdm:{name}");
            assert_eq!(LaneWorkflow::named(&prefixed), want, "{prefixed}");
        }
    }
}
