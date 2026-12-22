//! What the pages' templates read from the host.

use rdm_server::templates::status_vocabulary;

/// A vocabulary as an update operation's spec lists it.
fn vocabulary(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

#[test]
fn the_status_vocabulary_is_the_update_operations_status_enum() {
    let host = crate::test_host().host();
    let (_, spec) = host.operation("task.update").unwrap();
    assert_eq!(
        status_vocabulary(Some(spec)),
        vocabulary(&[
            "open",
            "in-progress",
            "needs-review",
            "reviewed",
            "done",
            "blocked",
            "wont-fix"
        ])
    );
    assert!(status_vocabulary(None).is_empty());
}
