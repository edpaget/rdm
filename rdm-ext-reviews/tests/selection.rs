//! `review.anchor-selection`: the anchor a client's selection of a
//! review's document derives, only when it is verified.

mod support;

use serde_json::json;
use support::Repo;

#[test]
fn a_verified_selection_derives_a_text_quote_anchor() {
    let mut repo = Repo::new();
    repo.task("fix", "Original paragraph.");
    let id = repo.start("task/fix");
    // The document gains a sentence after the review started: the offsets
    // index the current body, so the new text anchors.
    repo.call(
        "task.update",
        json!({ "slug": "fix", "body": "Original paragraph. Added **since** review." }),
    );
    let body = "Original paragraph. Added **since** review.";
    let start = body.find("Added").unwrap();
    let end = body.find(" review").unwrap();
    let out = repo.call(
        "review.anchor-selection",
        json!({ "review_id": id, "start": start, "end": end, "text": "Added since" }),
    );
    let anchor = &out["anchor"];
    assert_eq!(anchor["anchor_type"], "text-quote", "{out}");
    assert_eq!(anchor["quote"], "Added **since**", "{out}");
}

#[test]
fn an_unverifiable_selection_is_no_anchor() {
    let mut repo = Repo::new();
    repo.task("fix", "Some body text.");
    let id = repo.start("task/fix");
    for (start, end, text) in [
        (0, 4, "Body"), // the visible text does not match
        (9, 4, "x"),    // a reversed range
        (0, 999, "x"),  // out of bounds
    ] {
        let out = repo.call(
            "review.anchor-selection",
            json!({ "review_id": id, "start": start, "end": end, "text": text }),
        );
        assert_eq!(out["anchor"], json!(null), "{start}..{end}: {out}");
    }
    let unknown_phase_scope = repo
        .try_call(
            "review.anchor-selection",
            json!({ "review_id": id, "doc": "phase/one", "start": 0, "end": 4, "text": "Some" }),
        )
        .unwrap_err();
    assert_eq!(
        unknown_phase_scope.class,
        rdm_host::ErrorClass::InvalidInput,
        "{unknown_phase_scope}"
    );
}
