//! The form routes of the detail pages' review section.

use axum::http::{HeaderValue, Request};
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use tempfile::TempDir;
use tower::ServiceExt;

use rdm_ext_reviews::model::ReviewState;

use rdm_server::router::build_router;
use rdm_server::state::AppState;

/// A plan repo with project `demo`, roadmap `alpha` (one phase,
/// `phase-1-one`), and task `fix-login`.
fn setup() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "alpha",
            title: "Alpha",
            body: Some("Roadmap body.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "alpha",
            slug: "one",
            title: "One",
            number: Some(1),
            body: Some("Phase body.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            body: Some("Task body.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    (dir, state)
}

fn post_form(uri: &str, body: &str) -> Request<axum::body::Body> {
    Request::post(uri)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap()
}

/// A form post from the enhanced client: `Accept: application/json`,
/// carrying the author cookie the browser would send (the returned
/// panel fragment is scoped to the visitor's own draft).
fn post_form_json(uri: &str, body: &str) -> Request<axum::body::Body> {
    Request::post(uri)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .header("cookie", "rdm_author=ed")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap()
}

async fn json_body(response: axum::response::Response) -> serde_json::Value {
    let body = axum::body::to_bytes(response.into_body(), 262144)
        .await
        .unwrap();
    serde_json::from_slice(&body).unwrap()
}

async fn body_text(response: axum::response::Response) -> String {
    let body = axum::body::to_bytes(response.into_body(), 262144)
        .await
        .unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

async fn send(state: &AppState, req: Request<axum::body::Body>) -> axum::response::Response {
    build_router(state.clone()).oneshot(req).await.unwrap()
}

/// The `Location` header, percent-decoded for message assertions.
fn decoded_location(response: &axum::response::Response) -> String {
    let raw = response
        .headers()
        .get("location")
        .expect("redirect must carry Location")
        .to_str()
        .unwrap();
    percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .unwrap()
        .to_string()
}

/// All reviews in the demo project, straight from core.
fn reviews(
    state: &AppState,
) -> Vec<(
    String,
    rdm_core::document::Document<rdm_ext_reviews::model::Review>,
)> {
    rdm_ext_reviews::io::list_reviews(&state.store(), "demo").unwrap()
}

/// Starts a draft on `target` by `author` via the form route; returns
/// its id.
async fn start_draft(state: &AppState, target: &str, author: &str) -> String {
    let body = format!("target={}&author={author}", target.replace('/', "%2F"));
    let response = send(state, post_form("/projects/demo/reviews/form", &body)).await;
    assert_eq!(response.status(), 303);
    reviews(state)
        .into_iter()
        .find(|(_, doc)| {
            doc.frontmatter.author == author
                && doc.frontmatter.state == ReviewState::Draft
                && doc.frontmatter.target.label() == target
        })
        .map(|(id, _)| id)
        .expect("draft created")
}

// -- cookies --

#[tokio::test]
async fn author_cookie_round_trips_through_set_cookie() {
    let (_dir, state) = setup();
    let response = send(
        &state,
        post_form(
            "/projects/demo/reviews/form",
            "target=task%2Ffix-login&author=Ed%20Paget",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let set_cookie = response
        .headers()
        .get("set-cookie")
        .expect("start must set the author cookie")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        set_cookie.starts_with("rdm_author=Ed%20Paget;"),
        "{set_cookie}"
    );
    assert!(set_cookie.contains("SameSite=Lax"), "{set_cookie}");
    // The value read back is the original name: a draft is shown to its own
    // author only.
    let pair = set_cookie.split(';').next().unwrap();
    let page = Request::get("/projects/demo/tasks/fix-login")
        .header("accept", "text/html")
        .header("cookie", pair)
        .body(axum::body::Body::empty())
        .unwrap();
    let html = body_text(send(&state, page).await).await;
    assert!(
        html.contains(r#"aria-label="Your pending review""#),
        "{html}"
    );
    let drafts = reviews(&state);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].1.frontmatter.author, "Ed Paget");
}

// -- start --

#[tokio::test]
async fn start_review_form_creates_draft_and_redirects() {
    let (_dir, state) = setup();
    let response = send(
        &state,
        post_form(
            "/projects/demo/reviews/form",
            "target=task%2Ffix-login&author=ed",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        "/projects/demo/tasks/fix-login#review-draft"
    );
    let all = reviews(&state);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].1.frontmatter.author, "ed");
    assert_eq!(all[0].1.frontmatter.state, ReviewState::Draft);
}

#[tokio::test]
async fn start_review_form_resumes_existing_draft_same_author() {
    let (_dir, state) = setup();
    start_draft(&state, "task/fix-login", "ed").await;
    start_draft(&state, "task/fix-login", "ed").await;
    assert_eq!(reviews(&state).len(), 1, "same author+target must resume");
}

#[tokio::test]
async fn start_review_form_different_author_creates_separate_draft() {
    let (_dir, state) = setup();
    start_draft(&state, "task/fix-login", "ed").await;
    start_draft(&state, "task/fix-login", "bot").await;
    assert_eq!(reviews(&state).len(), 2);
}

#[tokio::test]
async fn start_review_form_blank_author_redirects_with_error() {
    let (_dir, state) = setup();
    let response = send(
        &state,
        post_form(
            "/projects/demo/reviews/form",
            "target=task%2Ffix-login&author=%20%20",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("draft_error="), "{location}");
    assert!(location.contains("your name is required"), "{location}");
    assert!(reviews(&state).is_empty(), "no phantom empty-author draft");
    assert!(
        response.headers().get("set-cookie").is_none(),
        "blank identity must not be remembered"
    );
}

#[tokio::test]
async fn start_review_form_invalid_target_returns_html_error() {
    let (_dir, state) = setup();
    let response = send(
        &state,
        post_form("/projects/demo/reviews/form", "target=widget%2Fx&author=ed"),
    )
    .await;
    assert_eq!(response.status(), 400);
    assert!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );
}

// -- add comment --

#[tokio::test]
async fn add_comment_form_whole_document_succeeds() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=General%20note.&doc_stem=",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        "/projects/demo/tasks/fix-login#review-draft"
    );
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.comments.len(), 1);
    assert_eq!(doc.frontmatter.comments[0].body, "General note.");
    assert!(doc.frontmatter.comments[0].doc.is_none());
}

#[tokio::test]
async fn add_comment_form_doc_scoped_on_roadmap_review_succeeds() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Phase-scoped.&doc_stem=phase-1-one",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    let comment = &doc.frontmatter.comments[0];
    assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-one");
}

#[tokio::test]
async fn add_comment_form_blank_body_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=%20%20",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("must not be empty"), "{location}");
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert!(doc.frontmatter.comments.is_empty());
}

#[tokio::test]
async fn add_comment_form_doc_scope_on_task_review_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Bad%20scope.&doc_stem=phase-1-one",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("roadmap review"), "{location}");
}

#[tokio::test]
async fn add_comment_form_unknown_review_returns_html_404() {
    let (_dir, state) = setup();
    let response = send(
        &state,
        post_form("/projects/demo/reviews/nope/form/comments", "body=x"),
    )
    .await;
    assert_eq!(response.status(), 404);
    assert!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );
}

// -- edit comment --

#[tokio::test]
async fn edit_comment_form_updates_body_and_scope() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Original.&doc_stem=phase-1-one",
        ),
    )
    .await;
    // Reword and clear the scope back to whole-document.
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
            "body=Reworded.&doc_stem=",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.comments[0].body, "Reworded.");
    assert!(doc.frontmatter.comments[0].doc.is_none());

    // And set a scope again.
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
            "body=Reworded.&doc_stem=phase-1-one",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(
        doc.frontmatter.comments[0].doc.as_ref().unwrap().stem,
        "phase-1-one"
    );
}

#[tokio::test]
async fn edit_comment_form_after_submit_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Note.",
        ),
    )
    .await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=comment&summary=",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
            "body=Too%20late.",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("not a draft"), "{location}");
}

#[tokio::test]
async fn edit_comment_form_non_numeric_id_returns_html_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/first/edit"),
            "body=x",
        ),
    )
    .await;
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn edit_comment_form_nonexistent_comment_id_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/9/edit"),
            "body=Valid%20text.",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("comment 9 not found"), "{location}");
}

/// Fetches a detail page as the given cookie identity.
async fn get_html_with_cookie(state: &AppState, uri: &str, cookie: &str) -> String {
    let response = send(
        state,
        Request::get(uri)
            .header("accept", "text/html")
            .header("cookie", cookie)
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 262144)
        .await
        .unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

/// A draft comment scoped to a phase that is later deleted must keep
/// its scope: the edit form renders a synthetic selected option for
/// the stale stem, and a body-only edit that posts it back leaves
/// `doc` untouched on disk instead of silently clearing it.
#[tokio::test]
async fn edit_comment_form_preserves_stale_phase_scope_after_phase_deleted() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Scoped%20note.&doc_stem=phase-1-one",
        ),
    )
    .await;

    // Delete the phase out from under the comment.
    {
        let mut store = state.store();
        rdm_kernel::store::Store::delete(
            &mut store,
            &rdm_ext_roadmaps::kind::phase_path("demo", "alpha", "phase-1-one"),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }

    // The edit form renders a synthetic selected option for the stale
    // stem (a select always posts a value; without this the browser
    // would default to "Whole roadmap" and clear the scope).
    let html = get_html_with_cookie(&state, "/projects/demo/roadmaps/alpha", "rdm_author=ed").await;
    assert!(
        html.contains(
            r#"<option value="phase-1-one" selected>Phase phase-1-one (deleted)</option>"#
        ),
        "synthetic stale-stem option must render selected: {html}"
    );

    // A body-only edit (the browser reposts the selected stale stem)
    // succeeds and the scope survives on disk.
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
            "body=Reworded%20note.&doc_stem=phase-1-one",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(
        !location.contains("draft_error="),
        "unchanged stale scope must not error: {location}"
    );
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.comments[0].body, "Reworded note.");
    assert_eq!(
        doc.frontmatter.comments[0].doc.as_ref().unwrap().stem,
        "phase-1-one",
        "stale scope must survive a body-only edit"
    );
}

/// Comment bodies render inside the draft panel's edit textareas:
/// hostile text must not break out of the textarea or inject script.
#[tokio::test]
async fn draft_panel_escapes_textarea_breakout_in_comment_body() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=%3C%2Ftextarea%3E%3Cscript%3Ealert(1)%3C%2Fscript%3E",
        ),
    )
    .await;
    let html =
        get_html_with_cookie(&state, "/projects/demo/tasks/fix-login", "rdm_author=ed").await;
    // Askama escapes with numeric character references.
    assert!(
        html.contains("&#60;/textarea&#62;&#60;script&#62;alert(1)&#60;/script&#62;"),
        "body must render as escaped entities: {html}"
    );
    assert!(
        !html.contains("<script>alert(1)</script>"),
        "no live script injection: {html}"
    );
    assert!(
        !html.contains("</textarea><script>"),
        "no textarea breakout: {html}"
    );
}

// -- remove comment --

#[tokio::test]
async fn remove_comment_form_removes_and_redirects() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Keep.",
        ),
    )
    .await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Drop.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/2/remove"),
            "",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.comments.len(), 1);
    // Remaining ids are not renumbered.
    assert_eq!(doc.frontmatter.comments[0].id, 1);
    assert_eq!(doc.frontmatter.comments[0].body, "Keep.");
}

#[tokio::test]
async fn remove_comment_form_unknown_id_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/9/remove"),
            "",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("comment 9 not found"), "{location}");
}

// -- submit --

#[tokio::test]
async fn submit_review_form_missing_verdict_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Note.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=&summary=Looks%20fine.",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(
        location.contains("provide approve, request-changes, or comment"),
        "{location}"
    );
    assert!(!location.contains("review.submit"), "{location}");
    assert!(!location.contains("/verdict"), "{location}");
    assert!(location.ends_with("#review-draft"), "{location}");
    // The refused submit keeps nothing of the form, its summary included.
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Draft);
    assert_eq!(doc.body, "");
}

#[tokio::test]
async fn submit_review_form_succeeds_and_redirects_to_public_anchor() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Note.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=request-changes&summary=Overall%20summary.",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        format!("/projects/demo/tasks/fix-login#review-{id}")
    );
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
    assert_eq!(
        doc.frontmatter.verdict,
        Some(rdm_ext_reviews::model::Verdict::RequestChanges)
    );
    assert_eq!(doc.body, "Overall summary.\n");
}

#[tokio::test]
async fn submit_review_form_blank_summary_keeps_existing_summary() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    // Seed a summary through core, then submit with a blank textarea.
    {
        let mut store = state.store();
        rdm_ext_reviews::ops::set_summary(
            &mut store,
            "demo",
            &id,
            rdm_core::ops::BodyUpdate::Set("Existing notes.".to_string()),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=approve&summary=%20%20",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
    assert_eq!(doc.body, "Existing notes.\n");
}

#[tokio::test]
async fn submit_review_form_invalid_verdict_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=bogus&summary=x",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("/verdict"), "{location}");
    assert!(location.contains("bogus"), "{location}");
    assert!(location.contains("approve"), "{location}");
}

/// The plan file `slug` in the demo project, as on disk.
fn plan_file(dir: &TempDir, slug: &str) -> std::path::PathBuf {
    dir.path().join(format!("projects/demo/plans/{slug}.md"))
}

/// The review file `id` in the demo project, as on disk.
fn review_file(dir: &TempDir, id: &str) -> std::path::PathBuf {
    dir.path().join(format!("projects/demo/reviews/{id}.md"))
}

#[tokio::test]
async fn submit_review_form_on_a_plan_applies_the_verdict_to_the_plan() {
    let (dir, state) = setup();
    {
        let mut store = state.store();
        rdm_ext_plans::ops::create_plan(
            &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_plans::ops::CreatePlan {
                project: "demo",
                slug: "p1",
                title: "P1",
                implements: rdm_core::model::ReviewTarget::from(
                    rdm_core::item_ref::ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                ),
                supersedes: None,
                body: None,
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }
    let id = start_draft(&state, "plan/p1", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=approve&summary=Looks%20right.",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        format!("/projects/demo/docs/plan/p1#review-{id}")
    );
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
    let plan_md = std::fs::read_to_string(plan_file(&dir, "p1")).unwrap();
    assert!(plan_md.contains("status: approved"), "{plan_md}");
}

#[tokio::test]
async fn submit_review_form_whose_plan_cannot_be_read_changes_neither_file() {
    let (dir, state) = setup();
    {
        let mut store = state.store();
        rdm_kernel::store::Store::write(
            &mut store,
            &rdm_ext_plans::kind::plan_path("demo", "p1"),
            "---\nplan: [unclosed\n---\n".to_string(),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }
    let id = start_draft(&state, "plan/p1", "ed").await;
    let plan_before = std::fs::read(plan_file(&dir, "p1")).unwrap();
    let review_before = std::fs::read(review_file(&dir, &id)).unwrap();
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=approve&summary=Looks%20right.",
        ),
    )
    .await;
    // The submit failed after it had staged the review, which fails the whole
    // request: there is no redirect to keep.
    assert_eq!(response.status(), 500);
    assert_eq!(std::fs::read(plan_file(&dir, "p1")).unwrap(), plan_before);
    assert_eq!(
        std::fs::read(review_file(&dir, &id)).unwrap(),
        review_before
    );
}

// -- dismiss --

#[tokio::test]
async fn dismiss_review_form_transitions_submitted_to_dismissed() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=comment&summary=Notes.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form(&format!("/projects/demo/reviews/{id}/form/dismiss"), ""),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        format!("/projects/demo/tasks/fix-login#review-{id}")
    );
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Dismissed);
}

#[tokio::test]
async fn dismiss_review_form_on_terminal_review_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    // Draft → dismissed is a legal transition (abandoning a draft), so
    // dismiss twice: the second hits the terminal-state guard.
    let uri = format!("/projects/demo/reviews/{id}/form/dismiss");
    let response = send(&state, post_form(&uri, "")).await;
    assert_eq!(response.status(), 303);
    let response = send(&state, post_form(&uri, "")).await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("cannot move"), "{location}");
    assert!(location.contains("draft_error="), "{location}");
}

// -- delete --

#[tokio::test]
async fn delete_review_form_removes_draft_and_redirects() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(&format!("/projects/demo/reviews/{id}/form/delete"), ""),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        "/projects/demo/tasks/fix-login#review-draft"
    );
    assert!(reviews(&state).is_empty());
}

/// A form that takes no body does not look at what it was sent as, so only
/// the server's request-forgery check keeps another site from posting it.
#[tokio::test]
async fn delete_review_form_posted_from_another_site_deletes_nothing() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let uri = format!("/projects/demo/reviews/{id}/form/delete");
    let post = |site: (&str, &str), content_type: Option<&[u8]>| {
        let mut request = Request::post(&uri)
            .header("host", "127.0.0.1:3000")
            .header(site.0, site.1);
        if let Some(given) = content_type {
            request = request.header("content-type", HeaderValue::from_bytes(given).unwrap());
        }
        request.body(axum::body::Body::empty()).unwrap()
    };
    let sent: [Option<&[u8]>; 7] = [
        None,
        Some(b""),
        Some(b"text/plain"),
        Some(b"text/plain;a=\xe9"),
        Some(b"text/ping"),
        Some(b"application/csp-report"),
        Some(b"application/x-www-form-urlencoded"),
    ];
    for site in [
        ("sec-fetch-site", "cross-site"),
        ("origin", "http://evil.example"),
    ] {
        for content_type in sent {
            let response = send(&state, post(site, content_type)).await;
            let content_type = content_type.map(|given| given.escape_ascii().to_string());
            assert_eq!(response.status(), 403, "{site:?} {content_type:?}");
            assert_eq!(reviews(&state).len(), 1, "{site:?} {content_type:?}");
        }
    }
    // The page's own form still does.
    let own = post(
        ("sec-fetch-site", "same-origin"),
        Some(b"application/x-www-form-urlencoded"),
    );
    assert_eq!(send(&state, own).await.status(), 303);
    assert!(reviews(&state).is_empty());
}

#[tokio::test]
async fn delete_review_form_on_submitted_redirects_with_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=approve&summary=Fine.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form(&format!("/projects/demo/reviews/{id}/form/delete"), ""),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("not a draft"), "{location}");
    // Still there.
    assert!(rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).is_ok());
}

// -- full loop (acceptance criteria sequence, zero JS) --

#[tokio::test]
async fn full_form_loop_start_comment_edit_remove_submit() {
    let (_dir, state) = setup();
    // Start on the roadmap page.
    let id = start_draft(&state, "roadmap/alpha", "reviewer").await;
    let comments_uri = format!("/projects/demo/reviews/{id}/form/comments");
    // Add a general (whole-document) comment.
    send(&state, post_form(&comments_uri, "body=General%20remark.")).await;
    // Add a doc-scoped comment targeting the phase.
    send(
        &state,
        post_form(&comments_uri, "body=Phase%20remark.&doc_stem=phase-1-one"),
    )
    .await;
    // Edit the first pending comment.
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
            "body=General%20remark%2C%20reworded.&doc_stem=",
        ),
    )
    .await;
    // Add a third and remove it again.
    send(&state, post_form(&comments_uri, "body=Scratch%20that.")).await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/3/remove"),
            "",
        ),
    )
    .await;
    // Submit with request-changes and a summary.
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/submit"),
            "verdict=request-changes&summary=Needs%20work.",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);

    // The file on disk matches: submitted, request-changes, two
    // comments with the edited body and the doc scope intact.
    let store = state.store();
    let doc = rdm_ext_reviews::ops::get_review(&store, "demo", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
    assert_eq!(
        doc.frontmatter.verdict,
        Some(rdm_ext_reviews::model::Verdict::RequestChanges)
    );
    assert_eq!(doc.body, "Needs work.\n");
    assert_eq!(doc.frontmatter.comments.len(), 2);
    assert_eq!(
        doc.frontmatter.comments[0].body,
        "General remark, reworded."
    );
    assert!(doc.frontmatter.comments[0].doc.is_none());
    assert_eq!(
        doc.frontmatter.comments[1].doc.as_ref().unwrap().stem,
        "phase-1-one"
    );

    // `rdm review requests` lists submitted request-changes reviews:
    // pin the same filter the CLI applies.
    let requests = rdm_ext_reviews::ops::filter_reviews(
        rdm_ext_reviews::io::list_reviews(&store, "demo").unwrap(),
        &rdm_ext_reviews::ops::ReviewFilter {
            state: Some(ReviewState::Submitted),
            verdict: Some(rdm_ext_reviews::model::Verdict::RequestChanges),
            ..Default::default()
        },
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, id);
}

// -- anchored comments (select-to-anchor) --

use rdm_ext_reviews::model::Anchor;

/// The one comment of review `id`, straight from core.
fn only_comment(state: &AppState, id: &str) -> rdm_ext_reviews::model::ReviewComment {
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", id).unwrap();
    assert_eq!(doc.frontmatter.comments.len(), 1);
    doc.frontmatter.comments[0].clone()
}

/// A valid selection over the task body ("Task body.\n"): the
/// "Task body" span at bytes 0..9.
const TASK_SEL: &str = "sel_start=0&sel_end=9&rendered_text=Task%20body";

#[tokio::test]
async fn anchor_comment_form_stores_text_quote_anchor() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            &format!("body=Tighten%20this.&doc_stem=&{TASK_SEL}"),
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        "/projects/demo/tasks/fix-login#review-draft"
    );
    let comment = only_comment(&state, &id);
    assert_eq!(comment.body, "Tighten this.");
    assert!(comment.doc.is_none());
    let anchor = comment.anchor.expect("anchor stored");
    assert_eq!(
        anchor,
        Anchor::TextQuote {
            quote: "Task body".to_string(),
            prefix: String::new(),
            suffix: ".\n".to_string(),
        }
    );
    // The stored anchor re-resolves to the exact selected span.
    assert_eq!(
        rdm_ext_reviews::anchor::resolve("Task body.\n", &anchor),
        Some(0..9)
    );
}

#[tokio::test]
async fn anchor_comment_form_unmappable_degrades_to_general_comment() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            "body=About%20this.&doc_stem=&sel_start=0&sel_end=999&rendered_text=Task%20body",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(
        !location.contains("draft_error="),
        "fallback is a success, not an error: {location}"
    );
    let comment = only_comment(&state, &id);
    assert!(comment.anchor.is_none(), "no anchor may be stored");
    assert!(comment.body.contains("> Task body"), "{}", comment.body);
    assert!(
        comment.body.contains("No anchor attached"),
        "{}",
        comment.body
    );
    assert!(comment.body.contains("About this."), "{}", comment.body);
}

#[tokio::test]
async fn anchor_comment_form_missing_offsets_degrade_to_general_comment() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            "body=No%20offsets.&rendered_text=Task%20body",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let comment = only_comment(&state, &id);
    assert!(comment.anchor.is_none());
    assert!(comment.body.contains("No anchor attached"));
}

#[tokio::test]
async fn anchor_comment_form_mismatched_rendered_text_degrades() {
    // Valid offsets but a rendered_text that does not match the slice:
    // the cross-check refuses the anchor.
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            "body=Wrong%20map.&sel_start=0&sel_end=9&rendered_text=different%20text",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let comment = only_comment(&state, &id);
    assert!(comment.anchor.is_none(), "wrong mapping must not anchor");
}

#[tokio::test]
async fn anchor_comment_form_blank_body_errors() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            &format!("body=%20&{TASK_SEL}"),
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("must not be empty"), "{location}");
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert!(doc.frontmatter.comments.is_empty());
}

#[tokio::test]
async fn anchor_comment_form_json_returns_panel_html_and_outcome() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form_json(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            &format!("body=Tighten%20this.&{TASK_SEL}"),
        ),
    )
    .await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/json"
    );
    let json = json_body(response).await;
    assert_eq!(json["outcome"], "anchored");
    let panel = json["panel_html"].as_str().unwrap();
    assert!(panel.contains(r#"id="review-draft""#), "{panel}");
    // The pending anchored comment lists its quote preview.
    assert!(
        panel.contains(r#"<blockquote class="draft-anchor-quote">Task body</blockquote>"#),
        "{panel}"
    );
}

#[tokio::test]
async fn anchor_comment_form_json_fallback_outcome() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form_json(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            "body=Nope.&sel_start=3&sel_end=2&rendered_text=x",
        ),
    )
    .await;
    assert_eq!(response.status(), 200);
    let json = json_body(response).await;
    assert_eq!(json["outcome"], "fallback");
}

#[tokio::test]
async fn anchor_comment_form_doc_stem_anchors_against_phase_body() {
    // Selection over a toggled-open phase body on the roadmap page:
    // the offsets index the PHASE source ("Phase body.\n"), and the
    // comment lands on the roadmap draft with the phase doc scope.
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Phase%20remark.&doc_stem=phase-1-one&sel_start=0&sel_end=10&rendered_text=Phase%20body",
            ),
        )
        .await;
    assert_eq!(response.status(), 303);
    let comment = only_comment(&state, &id);
    assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-one");
    let anchor = comment.anchor.expect("anchor stored");
    assert_eq!(
        rdm_ext_reviews::anchor::resolve("Phase body.\n", &anchor),
        Some(0..10),
        "anchor must re-resolve against the phase body"
    );
}

#[tokio::test]
async fn anchor_comment_form_doc_stem_offsets_against_wrong_body_degrade() {
    // Offsets that slice the ROADMAP body while doc_stem names the
    // phase: the cross-check against the phase body fails and the
    // comment degrades — keeping the phase scope, storing no anchor.
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Mismatch.&doc_stem=phase-1-one&sel_start=0&sel_end=12&rendered_text=Roadmap%20body",
            ),
        )
        .await;
    assert_eq!(response.status(), 303);
    let comment = only_comment(&state, &id);
    assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-one");
    assert!(comment.anchor.is_none(), "wrong-body anchor must degrade");
    assert!(comment.body.contains("No anchor attached"));
}

#[tokio::test]
async fn anchor_comment_form_unknown_doc_stem_errors_not_fallback() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            "body=Ghost.&doc_stem=ghost&sel_start=0&sel_end=5&rendered_text=x",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("draft_error="), "{location}");
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert!(doc.frontmatter.comments.is_empty(), "no comment stored");
}

#[tokio::test]
async fn anchor_comment_form_doc_stem_on_task_review_rejected() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            &format!("body=Bad%20scope.&doc_stem=phase-1-one&{TASK_SEL}"),
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let location = decoded_location(&response);
    assert!(location.contains("roadmap review"), "{location}");
    let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
    assert!(doc.frontmatter.comments.is_empty(), "no comment stored");
}

#[tokio::test]
async fn anchor_comment_form_blank_doc_stem_anchors_roadmap_body() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "roadmap/alpha", "ed").await;
    let response = send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            "body=Roadmap%20note.&doc_stem=&sel_start=0&sel_end=12&rendered_text=Roadmap%20body",
        ),
    )
    .await;
    assert_eq!(response.status(), 303);
    let comment = only_comment(&state, &id);
    assert!(comment.doc.is_none());
    let anchor = comment.anchor.expect("anchor stored");
    assert_eq!(
        rdm_ext_reviews::anchor::resolve("Roadmap body.\n", &anchor),
        Some(0..12)
    );
}

// -- JSON panel updates for the phase-7 forms --

#[tokio::test]
async fn add_comment_form_json_returns_panel_fragment() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form_json(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=General%20note.",
        ),
    )
    .await;
    assert_eq!(response.status(), 200);
    let json = json_body(response).await;
    let panel = json["panel_html"].as_str().unwrap();
    assert!(panel.contains(r#"id="review-draft""#), "{panel}");
    assert!(panel.contains("General note."), "{panel}");
    assert!(json.get("outcome").is_none(), "no outcome on plain adds");
}

#[tokio::test]
async fn add_comment_form_json_blank_body_returns_400_error() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        post_form_json(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=%20%20",
        ),
    )
    .await;
    assert_eq!(response.status(), 400);
    let json = json_body(response).await;
    assert!(
        json["error"]
            .as_str()
            .unwrap()
            .contains("must not be empty"),
        "{json}"
    );
}

#[tokio::test]
async fn edit_comment_form_json_returns_panel_fragment() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Original.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form_json(
            &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
            "body=Reworded.",
        ),
    )
    .await;
    assert_eq!(response.status(), 200);
    let json = json_body(response).await;
    assert!(json["panel_html"].as_str().unwrap().contains("Reworded."));
}

#[tokio::test]
async fn remove_comment_form_json_returns_panel_fragment() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments"),
            "body=Drop%20me.",
        ),
    )
    .await;
    let response = send(
        &state,
        post_form_json(
            &format!("/projects/demo/reviews/{id}/form/comments/1/remove"),
            "",
        ),
    )
    .await;
    assert_eq!(response.status(), 200);
    let json = json_body(response).await;
    let panel = json["panel_html"].as_str().unwrap();
    assert!(!panel.contains("Drop me."), "{panel}");
}

/// Regression: a browser form post (whose Accept lists html/xml
/// wildcards but never application/json) keeps the phase-7 PRG 303 —
/// the no-JS flow is unchanged by the enhancement.
#[tokio::test]
async fn add_comment_form_browser_accept_still_redirects_303() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    let response = send(
        &state,
        Request::post(format!("/projects/demo/reviews/{id}/form/comments"))
            .header("content-type", "application/x-www-form-urlencoded")
            .header(
                "accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .body(axum::body::Body::from("body=Browser%20note.".to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(
        decoded_location(&response),
        "/projects/demo/tasks/fix-login#review-draft"
    );
}

/// The draft panel carries the anchor endpoint for the enhanced client
/// and shows quote previews for pending anchored comments.
#[tokio::test]
async fn draft_panel_carries_anchor_action_and_quote_preview() {
    let (_dir, state) = setup();
    let id = start_draft(&state, "task/fix-login", "ed").await;
    send(
        &state,
        post_form(
            &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
            &format!("body=Tighten.&{TASK_SEL}"),
        ),
    )
    .await;
    let html =
        get_html_with_cookie(&state, "/projects/demo/tasks/fix-login", "rdm_author=ed").await;
    assert!(
        html.contains(&format!(
            r#"data-rdm-anchor-action="/projects/demo/reviews/{id}/form/comments/anchor""#
        )),
        "{html}"
    );
    assert!(
        html.contains(r#"<blockquote class="draft-anchor-quote">Task body</blockquote>"#),
        "{html}"
    );
}
