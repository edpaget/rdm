//! The first-party extensions' errors as problem details: each keeps the
//! status its class gives.

use rdm_server::problem::ProblemDetail;

#[test]
fn from_invalid_applied_commit() {
    let err = rdm_ext_reviews::Error::InvalidAppliedCommit("abc123".to_string());
    let pd = ProblemDetail::from(&err.into_extension_error());
    assert_eq!(pd.status, 400);
    assert_eq!(pd.title, "Bad Request");
    assert!(pd.detail.as_ref().unwrap().contains("abc123"));
}

/// Consolidating a terminal task, now the roadmaps extension's refusal,
/// reaches the server by class with the status it had as a core error:
/// 409.
#[test]
fn consolidating_a_terminal_task_is_a_conflict() {
    let err = rdm_ext_roadmaps::Error::TaskAlreadyConsolidated("fix".to_string());
    let message = err.to_string();
    let pd = ProblemDetail::from(&err.into_extension_error());
    assert_eq!(pd.status, 409, "{message}");
    assert_eq!(pd.title, "Conflict", "{message}");
    assert_eq!(pd.detail.as_deref(), Some(message.as_str()));
}

/// The tasks extension's errors reach the server by class, with the
/// statuses they had as core errors: 404 for a missing task, 400 for a
/// self-merge or a merge with no sources.
#[test]
fn task_refusals_keep_their_statuses() {
    for (err, status, title) in [
        (
            rdm_ext_tasks::Error::TaskNotFound("fix".to_string()),
            404,
            "Not Found",
        ),
        (
            rdm_ext_tasks::Error::TaskMergeIntoSelf("fix".to_string()),
            400,
            "Bad Request",
        ),
        (rdm_ext_tasks::Error::TaskMergeNoSources, 400, "Bad Request"),
    ] {
        let message = err.to_string();
        let pd = ProblemDetail::from(&err.into_extension_error());
        assert_eq!(pd.status, status, "{message}");
        assert_eq!(pd.title, title, "{message}");
        assert_eq!(pd.detail.as_deref(), Some(message.as_str()));
    }
}

#[test]
fn from_review_closed() {
    let err = rdm_ext_reviews::Error::ReviewClosed {
        review_id: "2026-09-23-1234-abcd".to_string(),
        state: rdm_ext_reviews::model::ReviewState::Addressed,
    };
    let pd = ProblemDetail::from(&err.into_extension_error());
    assert_eq!(pd.status, 409);
    assert_eq!(pd.title, "Conflict");
    let detail = pd.detail.unwrap();
    assert!(detail.contains("2026-09-23-1234-abcd"));
    assert!(detail.contains("addressed"));
}
