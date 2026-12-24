//! Every first-party route and asset, by name: each answers for the
//! resource its path names, in every representation it has. The suites
//! beside this one say what the answers hold.

use axum::body::Body;
use axum::http::Request;
use axum::http::response::Parts;
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, SeedTask, seed_phase, seed_roadmap, seed_task,
};
use rdm_server::router::build_router;
use rdm_server::state::AppState;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

const HTML: &str = "text/html";
const HAL: &str = "application/hal+json";
const JSON: &str = "application/json";

/// What a request to a route sends.
enum Sends {
    Nothing,
    Json(Value),
    Form(&'static str),
}
use Sends::{Form, Json, Nothing};

/// One request to a route: `(method, path, body)`, and the answers to it:
/// `(Accept, status, Content-Type, what the body or the Location names)`.
/// `{draft}` and `{submitted}` in a path are reviews of the plan repo.
type Case = (
    (&'static str, &'static str, Sends),
    Vec<(&'static str, u16, &'static str, &'static str)>,
);

/// The answers of a page: itself, and its resource, with its links and
/// without.
fn page(names: &'static str) -> Vec<(&'static str, u16, &'static str, &'static str)> {
    vec![
        (HTML, 200, HTML, names),
        (HAL, 200, HAL, names),
        (JSON, 200, JSON, names),
    ]
}

/// The answers of a write to a page's resource: a redirect to `location`,
/// and the resource with status `status`.
fn write(
    status: u16,
    location: &'static str,
) -> Vec<(&'static str, u16, &'static str, &'static str)> {
    vec![
        (HTML, 303, "", location),
        (HAL, status, HAL, location),
        (JSON, status, JSON, "{"),
    ]
}

/// The answers of a resource without a page: itself, whatever is asked for.
fn resource(
    status: u16,
    names: &'static str,
) -> Vec<(&'static str, u16, &'static str, &'static str)> {
    vec![
        (HTML, status, HAL, names),
        (HAL, status, HAL, names),
        (JSON, status, JSON, names),
    ]
}

/// The answers of a form post whose panel a script can swap in.
fn panel(location: &'static str) -> Vec<(&'static str, u16, &'static str, &'static str)> {
    vec![(HTML, 303, "", location), (JSON, 200, JSON, "panel_html")]
}

/// Every route, requested once per representation.
fn cases() -> Vec<Case> {
    let title = json!({ "title": "New", "slug": "new" });
    let created = |json: &Value| Json(json.clone());
    vec![
        (
            ("GET", "/", Nothing),
            // The API's root holds links only.
            vec![
                (HTML, 200, HTML, "demo"),
                (HAL, 200, HAL, "demo"),
                (JSON, 200, JSON, "{}"),
            ],
        ),
        (("GET", "/projects", Nothing), page("demo")),
        (
            (
                "POST",
                "/projects",
                Json(json!({ "name": "new", "title": "New" })),
            ),
            write(201, "/projects/new/roadmaps"),
        ),
        (("GET", "/projects/demo/roadmaps", Nothing), page("alpha")),
        (
            ("POST", "/projects/demo/roadmaps", created(&title)),
            write(201, "/projects/demo/roadmaps/new"),
        ),
        (
            ("GET", "/projects/demo/roadmaps/alpha", Nothing),
            page("phase-1-one"),
        ),
        (
            (
                "PATCH",
                "/projects/demo/roadmaps/alpha",
                Json(json!({ "priority": "high" })),
            ),
            write(200, "/projects/demo/roadmaps/alpha"),
        ),
        (
            ("GET", "/projects/demo/roadmaps/alpha/phases", Nothing),
            // The roadmap's own page lists its phases.
            vec![
                (HTML, 303, "", "/projects/demo/roadmaps/alpha"),
                (HAL, 200, HAL, "phase-1-one"),
                (JSON, 200, JSON, "phase-1-one"),
            ],
        ),
        (
            (
                "POST",
                "/projects/demo/roadmaps/alpha/phases",
                created(&title),
            ),
            write(201, "/projects/demo/roadmaps/alpha/phases/new"),
        ),
        (
            (
                "GET",
                "/projects/demo/roadmaps/alpha/phases/phase-1-one",
                Nothing,
            ),
            page("Phase body"),
        ),
        (
            (
                "PATCH",
                "/projects/demo/roadmaps/alpha/phases/phase-1-one",
                Json(json!({ "status": "in-progress" })),
            ),
            write(200, "/projects/demo/roadmaps/alpha/phases/phase-1-one"),
        ),
        (("GET", "/projects/demo/tasks", Nothing), page("fix-login")),
        (
            ("POST", "/projects/demo/tasks", created(&title)),
            write(201, "/projects/demo/tasks/new"),
        ),
        (
            ("GET", "/projects/demo/tasks/fix-login", Nothing),
            page("Task body"),
        ),
        (
            (
                "PATCH",
                "/projects/demo/tasks/fix-login",
                Json(json!({ "status": "in-progress" })),
            ),
            write(200, "/projects/demo/tasks/fix-login"),
        ),
        (
            (
                "POST",
                "/projects/demo/tasks/fix-login/promote",
                Json(json!({ "roadmap_slug": "beta" })),
            ),
            write(201, "/projects/demo/roadmaps/beta"),
        ),
        (
            ("GET", "/projects/demo/search?q=login", Nothing),
            page("fix-login"),
        ),
        (
            (
                "GET",
                "/projects/demo/annotations?target=src/src/lib.rs",
                Nothing,
            ),
            page("src/lib.rs"),
        ),
        (
            ("GET", "/projects/demo/reviews", Nothing),
            resource(200, "{submitted}"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews",
                Json(json!({ "target": "roadmap/alpha" })),
            ),
            resource(201, "roadmap/alpha"),
        ),
        (
            ("GET", "/projects/demo/reviews/{draft}", Nothing),
            resource(200, "{draft}"),
        ),
        (
            (
                "PATCH",
                "/projects/demo/reviews/{submitted}",
                Json(json!({ "state": "dismissed" })),
            ),
            resource(200, "dismissed"),
        ),
        (
            ("DELETE", "/projects/demo/reviews/{draft}", Nothing),
            vec![(HTML, 204, "", ""), (HAL, 204, "", ""), (JSON, 204, "", "")],
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/comments",
                Json(json!({ "body": "Another remark" })),
            ),
            resource(201, "Another remark"),
        ),
        (
            (
                "PATCH",
                "/projects/demo/reviews/{draft}/comments/1",
                Json(json!({ "body": "Reworded" })),
            ),
            resource(200, "Reworded"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/submit",
                Json(json!({ "verdict": "comment" })),
            ),
            resource(200, "submitted"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/form",
                Form("target=roadmap%2Falpha&author=ed"),
            ),
            vec![(HTML, 303, "", "/projects/demo/roadmaps/alpha#review-draft")],
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/form/comments",
                Form("body=More"),
            ),
            panel("/projects/demo/tasks/fix-login#review-draft"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/form/comments/anchor",
                Form("body=Here&sel_start=0&sel_end=4&rendered_text=Task"),
            ),
            panel("/projects/demo/tasks/fix-login#review-draft"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/form/comments/1/edit",
                Form("body=Reworded"),
            ),
            panel("/projects/demo/tasks/fix-login#review-draft"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/form/comments/1/remove",
                Form(""),
            ),
            panel("/projects/demo/tasks/fix-login#review-draft"),
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/form/submit",
                Form("verdict=comment"),
            ),
            vec![(
                HTML,
                303,
                "",
                "/projects/demo/tasks/fix-login#review-{draft}",
            )],
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{submitted}/form/dismiss",
                Form(""),
            ),
            vec![(
                HTML,
                303,
                "",
                "/projects/demo/tasks/fix-login#review-{submitted}",
            )],
        ),
        (
            (
                "POST",
                "/projects/demo/reviews/{draft}/form/delete",
                Form(""),
            ),
            vec![(HTML, 303, "", "/projects/demo/tasks/fix-login#review-draft")],
        ),
    ]
}

/// The assets, `(path, Content-Type, Cache-Control)`.
const ASSETS: [(&str, &str, &str); 7] = [
    ("/static/edit.js", SCRIPT, "no-cache"),
    ("/static/review-highlight.js", SCRIPT, "no-cache"),
    ("/static/review-anchor.js", SCRIPT, "no-cache"),
    ("/static/uncommitted.js", SCRIPT, "no-cache"),
    ("/static/sync.js", SCRIPT, "no-cache"),
    ("/static/styles.css", "text/css; charset=utf-8", "no-cache"),
    (
        "/favicon.ico",
        "image/svg+xml; charset=utf-8",
        "public, max-age=86400",
    ),
];

const SCRIPT: &str = "application/javascript; charset=utf-8";

/// A plan repo with project `demo`: roadmap `alpha` with one phase, task
/// `fix-login`, and on the task a draft review with one comment and a
/// submitted one. Answers with the reviews' ids too.
fn plan_repo() -> (TempDir, String, String) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let roadmap = SeedRoadmap {
        project: "demo",
        slug: "alpha",
        title: "Alpha",
        ..Default::default()
    };
    seed_roadmap(&mut store, roadmap).unwrap();
    let phase = SeedPhase {
        project: "demo",
        roadmap: "alpha",
        slug: "one",
        title: "One",
        number: Some(1),
        body: Some("Phase body.\n"),
        ..Default::default()
    };
    seed_phase(&mut store, phase).unwrap();
    let task = SeedTask {
        project: "demo",
        slug: "fix-login",
        title: "Fix login",
        body: Some("Task body.\n"),
        ..Default::default()
    };
    seed_task(&mut store, task).unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let start = |author: &str| {
        let on = json!({ "project": "demo", "on": "task/fix-login", "author": author });
        let review = crate::test_call(dir.path(), "review.start", on);
        review["id"].as_str().unwrap().to_string()
    };
    let (draft, submitted) = (start("ann"), start("bob"));
    crate::test_call(
        dir.path(),
        "review.add-comment",
        json!({ "project": "demo", "review_id": draft, "body": "A remark" }),
    );
    crate::test_call(
        dir.path(),
        "review.submit",
        json!({ "project": "demo", "review_id": submitted, "verdict": "comment", "body": "Fine" }),
    );
    (dir, draft, submitted)
}

/// The answer to `request` of a server over the plan repo at `dir`, bound to
/// loopback or not: its status and headers, and its body.
async fn answer(dir: &TempDir, loopback_only: bool, request: Request<Body>) -> (Parts, String) {
    let state = AppState {
        host: crate::test_host(),
        loopback_only,
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    let response = build_router(state).oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    (parts, String::from_utf8(body.to_vec()).unwrap())
}

/// A `method` of `path` accepting `accept`, sending `sends`, as made to
/// `host`.
fn request(method: &str, path: &str, accept: &str, sends: &Sends, host: &str) -> Request<Body> {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host)
        .header("accept", accept);
    let request = match sends {
        Nothing => request.body(Body::empty()),
        Json(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        Form(body) => request
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(*body)),
    };
    request.unwrap()
}

/// The value of response header `name`; empty when it has none.
fn header<'p>(parts: &'p Parts, name: &str) -> &'p str {
    let value = parts.headers.get(name);
    value.map_or("", |value| value.to_str().unwrap())
}

#[tokio::test]
async fn every_route_answers_for_its_resource() {
    let cases = cases();
    assert_eq!(cases.len(), 34);
    for ((method, path, sends), answers) in cases {
        for (accept, status, media_type, names) in answers {
            let (dir, draft, submitted) = plan_repo();
            let named = |text: &str| {
                text.replace("{draft}", &draft)
                    .replace("{submitted}", &submitted)
            };
            let request = request(method, &named(path), accept, &sends, "localhost");
            let (got, body) = answer(&dir, false, request).await;
            let (typed, location) = (header(&got, "content-type"), header(&got, "location"));
            let at = format!("{method} {path} as {accept}: {body}");
            assert_eq!(got.status, status, "{at}");
            assert_eq!(typed.split(';').next(), Some(media_type), "{at}");
            let names = named(names);
            if status == 303 {
                assert_eq!(location, names, "{at}");
            } else {
                assert!(body.contains(&names), "{at}");
            }
            if status == 201 {
                assert!(!location.is_empty(), "{at}");
            }
            if accept == JSON {
                assert!(!body.contains("_links"), "{at}");
            }
        }
    }

    let (dir, _, _) = plan_repo();
    for (path, media_type, caching) in ASSETS {
        let ask = |tag: &str| {
            let request = Request::builder().uri(path).header("if-none-match", tag);
            request.body(Body::empty()).unwrap()
        };
        let (got, body) = answer(&dir, false, ask("\"other\"")).await;
        assert_eq!(got.status, 200, "{path}");
        assert_eq!(header(&got, "content-type"), media_type, "{path}");
        assert_eq!(header(&got, "cache-control"), caching, "{path}");
        assert!(!body.is_empty(), "{path}");
        let (kept, body) = answer(&dir, false, ask(header(&got, "etag"))).await;
        assert_eq!((kept.status.as_u16(), body.as_str()), (304, ""), "{path}");
    }
}

#[tokio::test]
async fn no_route_answers_a_foreign_host_while_bound_to_loopback() {
    // A refused request writes nothing, so all share one plan repo.
    let (dir, draft, submitted) = plan_repo();
    let routes = cases()
        .into_iter()
        .map(|((method, path, sends), _)| (method, path, sends));
    let assets = ASSETS.map(|(path, ..)| ("GET", path, Nothing));
    for (method, path, sends) in routes.chain(assets) {
        let path = path
            .replace("{draft}", &draft)
            .replace("{submitted}", &submitted);
        let request = request(method, &path, HTML, &sends, "evil.example");
        let (got, body) = answer(&dir, true, request).await;
        let at = format!("{method} {path}: {body}");
        assert_eq!(got.status, 403, "{at}");
        assert_eq!(
            header(&got, "content-type"),
            "application/problem+json",
            "{at}"
        );
    }
}
