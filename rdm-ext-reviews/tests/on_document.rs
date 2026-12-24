//! `review.on-document`: the reviews a document's page shows.

mod support;

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::model::{Review, ReviewState, Verdict};
use rdm_kernel::Timestamp;
use rdm_kernel::store::Store;
use serde_json::{Value, json};
use support::{PROJECT, Repo};

/// The ids of `reviews`, in order.
fn ids(reviews: &Value) -> Vec<String> {
    reviews
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect()
}

/// Roadmap `r` with phase `one`, and a task `t`.
fn repo() -> Repo {
    let mut repo = Repo::new();
    repo.call("roadmap.create", json!({ "slug": "r", "title": "R" }));
    repo.call(
        "phase.create",
        json!({ "roadmap": "r", "slug": "one", "title": "One", "body": "Phase text." }),
    );
    repo.task("t", "Task text.");
    repo
}

/// Submits review `id` with a comment verdict.
fn submit(repo: &mut Repo, id: &str) {
    repo.call(
        "review.submit",
        json!({ "review_id": id, "verdict": "comment", "body": "Summary." }),
    );
}

/// Writes a submitted change review `id` implementing plan `plan`.
fn change_review(repo: &mut Repo, id: &str, plan: &str) {
    rdm_ext_reviews::io::write_review(
        &mut repo.store,
        PROJECT,
        id,
        &Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Change {
                    head: "b".repeat(40),
                    base: Some("a".repeat(40)),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Approve),
                created: Timestamp::now(),
                submitted: Some(Timestamp::now()),
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: plan.to_string(),
                }),
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: Vec::new(),
            },
            body: "Looks right.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    repo.store.commit().unwrap();
}

#[test]
fn a_phase_sees_its_reviews_its_roadmaps_scoped_reviews_and_change_reviews_of_its_plan() {
    let mut repo = repo();
    let phase_review = repo.start("phase/r/one");
    submit(&mut repo, &phase_review);
    let scoped = repo.start("roadmap/r");
    repo.call(
        "review.add-comment",
        json!({ "review_id": scoped, "body": "About phase one.", "doc": "phase/one" }),
    );
    submit(&mut repo, &scoped);
    let unscoped = repo.start("roadmap/r");
    submit(&mut repo, &unscoped);
    let task_review = repo.start("task/t");
    submit(&mut repo, &task_review);
    repo.call(
        "plan.create",
        json!({ "slug": "p", "title": "P", "implements": "phase/r/one" }),
    );
    change_review(&mut repo, "2099-01-01-0000-chng", "p");
    change_review(&mut repo, "2099-01-01-0001-othr", "elsewhere");

    let phase = repo.call("review.on-document", json!({ "on": "phase/r/1" }));
    assert_eq!(
        ids(&phase),
        [
            phase_review.as_str(),
            scoped.as_str(),
            "2099-01-01-0000-chng"
        ],
        "{phase}"
    );
    let roadmap = repo.call("review.on-document", json!({ "on": "roadmap/r" }));
    assert_eq!(
        ids(&roadmap),
        [scoped.as_str(), unscoped.as_str()],
        "{roadmap}"
    );
    let task = repo.call("review.on-document", json!({ "on": "task/t" }));
    assert_eq!(ids(&task), [task_review.as_str()], "{task}");
    // Each is the review as `review.show` reports it.
    assert_eq!(phase[0], repo.show(&phase_review));
}

#[test]
fn drafts_are_excluded_unless_asked() {
    let mut repo = repo();
    let draft = repo.start("task/t");
    let submitted = repo.start("task/t");
    submit(&mut repo, &submitted);
    let shown = repo.call("review.on-document", json!({ "on": "task/t" }));
    assert_eq!(ids(&shown), [submitted.as_str()], "{shown}");
    let all = repo.call(
        "review.on-document",
        json!({ "on": "task/t", "drafts": true }),
    );
    assert_eq!(ids(&all), [draft.as_str(), submitted.as_str()], "{all}");
}
