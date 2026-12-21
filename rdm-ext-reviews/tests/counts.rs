//! `review.counts`: open reviews and open comments per roadmap and task.

mod support;

use serde_json::json;
use support::Repo;

#[test]
fn phase_reviews_roll_up_into_their_roadmap_and_only_submitted_reviews_count() {
    let mut repo = Repo::new();
    repo.call("roadmap.create", json!({ "slug": "r", "title": "R" }));
    repo.call(
        "phase.create",
        json!({ "roadmap": "r", "slug": "one", "title": "One" }),
    );
    repo.task("t", "Task.");
    for on in ["roadmap/r", "phase/r/one"] {
        let id = repo.start(on);
        repo.call(
            "review.add-comment",
            json!({ "review_id": id, "body": "Open." }),
        );
        repo.call(
            "review.submit",
            json!({ "review_id": id, "verdict": "request-changes" }),
        );
    }
    // A draft counts for nothing.
    let draft = repo.start("task/t");
    repo.call(
        "review.add-comment",
        json!({ "review_id": draft, "body": "Draft." }),
    );

    let counts = repo.call("review.counts", json!({}));
    assert_eq!(
        counts["roadmaps"]["r"],
        json!({ "open_reviews": 2, "open_comments": 2 }),
        "{counts}"
    );
    assert_eq!(counts["tasks"], json!({}), "{counts}");
}
