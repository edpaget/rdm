//! `review.add-comment`, `review.edit-comment` and `review.remove-comment`:
//! the comment edits an adapter's forms and REST routes make, each
//! returning the review.

mod support;

use rdm_kernel::store::Store;
use serde_json::json;
use support::Repo;

/// A task with a two-line body and a draft review of it.
fn draft() -> (Repo, String) {
    let mut repo = Repo::new();
    repo.task("fix", "First line.\nSecond line.\n");
    let id = repo.start("task/fix");
    (repo, id)
}

#[test]
fn add_comment_stores_a_given_anchor_and_refuses_a_line_range_one() {
    let (mut repo, id) = draft();
    let anchor = json!({
        "anchor_type": "text-quote",
        "quote": "Second",
        "prefix": "First line.\n",
        "suffix": " line.",
    });
    let review = repo.call(
        "review.add-comment",
        json!({ "review_id": id, "body": "Why?", "anchor": anchor }),
    );
    let comment = &review["comments"][0];
    assert_eq!(comment["anchor"]["quote"], "Second", "{review}");
    assert_eq!(comment["body"], "Why?");
    assert_eq!(review["id"], id.as_str());

    let refused = repo
        .try_call(
            "review.add-comment",
            json!({
                "review_id": id,
                "body": "Lines?",
                "anchor": { "anchor_type": "line-range", "start_line": 1, "end_line": 1, "snippet": "x" },
            }),
        )
        .unwrap_err();
    assert_eq!(
        refused.class,
        rdm_host::ErrorClass::InvalidInput,
        "{refused}"
    );
    let blank = repo
        .try_call(
            "review.add-comment",
            json!({ "review_id": id, "body": "  " }),
        )
        .unwrap_err();
    assert!(blank.message.contains("must not be empty"), "{blank}");
    let both = repo
        .try_call(
            "review.add-comment",
            json!({ "review_id": id, "body": "x", "anchor": anchor, "line": "1" }),
        )
        .unwrap_err();
    assert!(
        both.message.contains("anchor cannot be combined with line"),
        "{both}"
    );
    assert_eq!(repo.show(&id)["comments"].as_array().unwrap().len(), 1);
}

#[test]
fn add_comment_anchors_by_line() {
    let (mut repo, id) = draft();
    let review = repo.call(
        "review.add-comment",
        json!({ "review_id": id, "body": "This one.", "line": "2" }),
    );
    let anchor = &review["comments"][0]["anchor"];
    assert_eq!(anchor["anchor_type"], "line-range", "{review}");
    assert_eq!(anchor["snippet"], "Second line.", "{review}");
    let past_the_end = repo
        .try_call(
            "review.add-comment",
            json!({ "review_id": id, "body": "x", "line": "9" }),
        )
        .unwrap_err();
    assert_eq!(
        past_the_end.class,
        rdm_host::ErrorClass::InvalidInput,
        "{past_the_end}"
    );
}

#[test]
fn edit_comment_edits_a_draft_comment_and_resolves_a_submitted_one() {
    let (mut repo, id) = draft();
    repo.call(
        "review.add-comment",
        json!({ "review_id": id, "body": "Before." }),
    );
    let review = repo.call(
        "review.edit-comment",
        json!({ "review_id": id, "comment": 1, "body": "After." }),
    );
    assert_eq!(review["comments"][0]["body"], "After.", "{review}");
    let resolution_on_a_draft = repo
        .try_call(
            "review.edit-comment",
            json!({ "review_id": id, "comment": 1, "status": "addressed" }),
        )
        .unwrap_err();
    assert!(
        resolution_on_a_draft.message.contains("not been submitted")
            || resolution_on_a_draft.message.contains("not submitted"),
        "{resolution_on_a_draft}"
    );

    repo.call(
        "review.submit",
        json!({ "review_id": id, "verdict": "request-changes" }),
    );
    let review = repo.call(
        "review.edit-comment",
        json!({ "review_id": id, "comment": 1, "status": "wont-fix", "reply": "No." }),
    );
    assert_eq!(review["comments"][0]["status"], "wont-fix", "{review}");
    assert_eq!(review["comments"][0]["reply"], "No.");
    let structure_once_submitted = repo
        .try_call(
            "review.edit-comment",
            json!({ "review_id": id, "comment": 1, "body": "Again." }),
        )
        .unwrap_err();
    assert!(
        structure_once_submitted.message.contains("draft"),
        "{structure_once_submitted}"
    );
}

#[test]
fn edit_comment_keeps_clears_and_sets_anchor_and_doc() {
    let mut repo = Repo::new();
    repo.call("roadmap.create", json!({ "slug": "r", "title": "R" }));
    repo.call(
        "phase.create",
        json!({ "roadmap": "r", "slug": "one", "title": "One", "body": "Phase text." }),
    );
    let id = repo.start("roadmap/r");
    repo.call(
        "review.add-comment",
        json!({
            "review_id": id,
            "body": "Scoped.",
            "doc": "phase/1",
            "anchor": { "anchor_type": "text-quote", "quote": "Phase", "prefix": "", "suffix": " text." },
        }),
    );
    // Absent keeps both.
    let review = repo.call(
        "review.edit-comment",
        json!({ "review_id": id, "comment": 1, "body": "Still scoped." }),
    );
    let comment = &review["comments"][0];
    assert_eq!(comment["doc"]["stem"], "one", "{review}");
    assert_eq!(comment["anchor"]["quote"], "Phase", "{review}");
    // `null` clears both.
    let review = repo.call(
        "review.edit-comment",
        json!({ "review_id": id, "comment": 1, "anchor": null, "doc": null }),
    );
    let comment = &review["comments"][0];
    assert!(comment.get("doc").is_none(), "{review}");
    assert!(comment.get("anchor").is_none(), "{review}");
    assert_eq!(comment["anchor_state"], "whole-document", "{review}");
    // A value sets each.
    let review = repo.call(
        "review.edit-comment",
        json!({
            "review_id": id,
            "comment": 1,
            "doc": "phase/one",
            "anchor": { "anchor_type": "text-quote", "quote": "text", "prefix": "Phase ", "suffix": "." },
        }),
    );
    let comment = &review["comments"][0];
    assert_eq!(comment["doc"]["stem"], "one", "{review}");
    assert_eq!(comment["anchor"]["quote"], "text", "{review}");
}

#[test]
fn remove_comment_removes_a_draft_comment_and_refuses_a_submitted_review() {
    let (mut repo, id) = draft();
    for body in ["One.", "Two."] {
        repo.call(
            "review.add-comment",
            json!({ "review_id": id, "body": body }),
        );
    }
    let review = repo.call(
        "review.remove-comment",
        json!({ "review_id": id, "comment": 1 }),
    );
    let comments = review["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1, "{review}");
    assert_eq!(comments[0]["id"], 2, "ids are not renumbered: {review}");

    repo.call(
        "review.submit",
        json!({ "review_id": id, "verdict": "comment" }),
    );
    let refused = repo
        .try_call(
            "review.remove-comment",
            json!({ "review_id": id, "comment": 2 }),
        )
        .unwrap_err();
    assert!(refused.message.contains("draft"), "{refused}");
    assert_eq!(repo.show(&id)["comments"].as_array().unwrap().len(), 1);
}

#[test]
fn keys_nested_in_a_comment_survive_every_edit_of_the_review() {
    let (mut repo, id) = draft();
    repo.call(
        "review.add-comment",
        json!({
            "review_id": id,
            "body": "Why?",
            "anchor": { "anchor_type": "text-quote", "quote": "Second", "prefix": "a", "suffix": "b" },
        }),
    );
    let path = rdm_ext_reviews::kind::review_path(support::PROJECT, &id);
    let content = repo.store.read(&path).unwrap();
    let content = content
        .replace("  slug: fix\n", "  slug: fix\n  seen: 0123\n")
        .replace("    suffix: b\n", "    suffix: b\n    score: 1.10\n")
        .replace("  body: Why?\n", "  body: Why?\n  labels: [yes, 0123]\n");
    repo.store.write(&path, content).unwrap();
    repo.store.commit().unwrap();
    let frontmatter = |repo: &Repo| repo.store.read(&path).unwrap();

    repo.call(
        "review.add-comment",
        json!({ "review_id": id, "body": "Another." }),
    );
    repo.call(
        "review.submit",
        json!({ "review_id": id, "verdict": "request-changes" }),
    );
    repo.call(
        "review.edit-comment",
        json!({ "review_id": id, "comment": 1, "status": "wont-fix", "reply": "No." }),
    );
    let written = frontmatter(&repo);
    assert!(written.contains("  slug: fix\n  seen: 0123\n"), "{written}");
    assert!(
        written.contains(
            "    suffix: b\n    score: 1.10\n  body: Why?\n  reply: No.\n  labels: [yes, 0123]\n- id: 2\n"
        ),
        "{written}"
    );
}

#[test]
fn a_comment_moved_to_another_anchor_drops_the_old_anchor_s_keys() {
    let (mut repo, id) = draft();
    repo.call(
        "review.add-comment",
        json!({
            "review_id": id,
            "body": "Why?",
            "anchor": { "anchor_type": "text-quote", "quote": "Second", "prefix": "a", "suffix": "b" },
        }),
    );
    let path = rdm_ext_reviews::kind::review_path(support::PROJECT, &id);
    let content = repo
        .store
        .read(&path)
        .unwrap()
        .replace("    suffix: b\n", "    suffix: b\n    score: 1.10\n")
        .replace("  body: Why?\n", "  body: Why?\n  mine: 1\n");
    repo.store.write(&path, content).unwrap();
    repo.store.commit().unwrap();
    repo.call(
        "review.edit-comment",
        json!({
            "review_id": id,
            "comment": 1,
            "anchor": { "anchor_type": "text-quote", "quote": "First", "prefix": "", "suffix": "" },
        }),
    );
    let written = repo.store.read(&path).unwrap();
    assert!(!written.contains("score"), "{written}");
    assert!(written.contains("  body: Why?\n  mine: 1\n"), "{written}");
}
