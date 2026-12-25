//! Corpus items of projects that do not exist, for the tests that need no plan
//! repo.

#![allow(
    dead_code,
    reason = "each test binary that includes this uses a part of it"
)]

use rdm_devtools::measure::estimate_history::corpus::{
    CorpusItem, Outcome, PlanSnapshot, StageOutcome,
};
use rdm_devtools::measure::estimate_history::score::{burden, stage_burden};

/// A stage reviewed until it was approved after `changes` change requests, or
/// one that nobody reviewed.
pub fn stage(changes: Option<u32>) -> StageOutcome {
    let mut stage = StageOutcome::default();
    if let Some(changes_requested) = changes {
        stage.observed = true;
        stage.review_rounds = changes_requested + 1;
        stage.changes_requested = changes_requested;
        stage.burden = stage_burden(&stage);
    }
    stage
}

/// A finished item of the `effort` era with a recorded plan, whose planning
/// and implementation met with that many change requests (`None`: nobody
/// reviewed the stage).
pub fn item(
    project: &str,
    id: &str,
    split: &str,
    planning: Option<u32>,
    implementation: Option<u32>,
) -> CorpusItem {
    let outcome = Outcome {
        plan_changes_requested: planning.unwrap_or(0),
        code_changes_requested: implementation.unwrap_or(0),
        ..Outcome::default()
    };
    CorpusItem {
        project: project.to_owned(),
        id: id.to_owned(),
        kind: id.split('/').next().unwrap_or("task").to_owned(),
        title: format!("Title of {id}"),
        dispatch_sha: "abc".to_owned(),
        dispatched_at: "2026-10-01T00:00:00Z".to_owned(),
        era: "effort".to_owned(),
        split: split.to_owned(),
        pre_dispatch_body: format!("The body of {id}."),
        recorded_difficulty: None,
        final_status: "done".to_owned(),
        burden: burden(&outcome),
        outcome,
        dispatch_units: 0,
        dispatch_units_with_tokens: 0,
        planner: None,
        implementer: None,
        implementation_start: None,
        plan: Some(PlanSnapshot {
            slug: "a-plan".to_owned(),
            approved_at: "2026-10-01T00:00:00Z".parse().expect("time"),
            sha: "abc".to_owned(),
            body: format!("The plan of {id}."),
        }),
        plan_absent: None,
        plan_rounds: Vec::new(),
        planning: stage(planning),
        implementation: stage(implementation),
    }
}

/// `rework` tasks of `project` that were reworked in both stages and `clean`
/// that were not, of which every fourth is held out.
pub fn tasks(project: &str, rework: usize, clean: usize) -> Vec<CorpusItem> {
    (0..rework + clean)
        .map(|i| {
            let n = Some(u32::from(i < rework));
            let split = if i % 4 == 0 { "heldout" } else { "dev" };
            item(
                project,
                &format!("task/plain-{project}-job-{i}"),
                split,
                n,
                n,
            )
        })
        .collect()
}
