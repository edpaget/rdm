//! `tour.page`: the page of a tour, over a source repository held in memory.

mod support;

use rdm_host::ErrorClass;
use rdm_host::http::{HttpBody, PageOf, Pages, RouteResponse};
use serde_json::{Value, json};
use support::{BASE, HEAD, PROJECT, Tour};

/// The request for the page with `query`, answered in `media_type`.
fn request(media_type: &str, query: &[(&str, &str)]) -> Value {
    json!({
        // The support would add it: every other operation takes one.
        "project": null,
        "method": "GET",
        "path": "/x/citations/projects/demo/tour",
        "mount": "/x/citations",
        "params": { "project": PROJECT },
        "query": query,
        "media_type": media_type,
        "pages": pages(),
    })
}

/// The pages of a server with one for the source.
fn pages() -> Pages {
    Pages::fallback("/docs/{project}/{kind}/{id}")
        .page(&PageOf::Source, "/projects/{project}/source")
}

/// The status and the text of the answer to `request`.
fn answered(tour: &Tour, request: Value) -> (u16, String) {
    let output = tour.call("tour.page", request).unwrap().output;
    let answer: RouteResponse = serde_json::from_value(output).unwrap();
    let HttpBody { text, .. } = answer.body.unwrap();
    (answer.status, text.unwrap())
}

fn html(tour: &Tour, query: &[(&str, &str)]) -> (u16, String) {
    answered(tour, request("text/html", query))
}

const LANDING: &str = "\n# Landing\n\n## Refuse\n\nStale ones.\n";
const LAND: &str =
    "// docs/landing.md#refuse\n// Compares the heads.\nfn refuse() { 1 }\nfn other() { 1 }\n";

fn landing() -> Tour {
    Tour::new(
        &[("docs/landing.md", LANDING), ("src/land.rs", LAND)],
        &[
            ("docs/landing.md", LANDING),
            ("src/land.rs", &LAND.replace("{ 1 }", "{ 2 }")),
        ],
    )
}

#[test]
fn without_a_range_it_is_a_form_and_nothing_is_read() {
    let tour = Tour {
        merge_bases: Vec::new(),
        ..landing()
    };
    let (status, page) = html(&tour, &[]);
    assert_eq!(status, 200);
    assert!(page.contains("<h1>Tour of a change</h1>"), "{page}");
    assert!(page.contains("action=\"/x/citations/projects/demo/tour\""));
    assert!(!page.contains("role=\"alert\""), "{page}");
    assert!(!page.contains("not-explained"), "{page}");
}

#[test]
fn a_blank_revision_is_the_one_the_command_takes() {
    let tour = landing();
    let (status, page) = html(&tour, &[("base", ""), ("head", " ")]);
    assert_eq!(status, 200);
    assert!(page.contains(BASE) && page.contains(HEAD), "{page}");
    let (status, json) = answered(&tour, request("application/json", &[]));
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), tour.show());
}

#[test]
fn it_leads_to_the_source_and_the_documents() {
    let mut tour = landing();
    let link = "---\ntitle: A\n---\n\n[one](rdm:src/docs/landing.md#refuse)\n";
    tour.notes = vec![("a", link.to_string())];
    let (_, page) = html(&tour, &[("base", BASE), ("head", "HEAD")]);
    let source = |target: String| {
        let page = pages().source(PROJECT, &target).unwrap();
        format!("href=\"{page}\"")
    };
    for (line, target) in [
        (
            "the section",
            format!("rdm:src/docs/landing.md@{HEAD}#L4-L6"),
        ),
        ("the citation", format!("rdm:src/src/land.rs@{HEAD}#L1")),
        ("the code", format!("rdm:src/src/land.rs@{HEAD}#L1-L3")),
        ("the deleted line", format!("rdm:src/src/land.rs@{BASE}#L3")),
        ("the added line", format!("rdm:src/src/land.rs@{HEAD}#L3")),
        ("the item", format!("rdm:src/src/land.rs@{HEAD}#L4")),
    ] {
        let href = source(target);
        assert!(page.contains(&href), "{line}: {href}: {page}");
    }
    assert!(page.contains("<a href=\"/docs/demo/note/a\">note/a</a>"));
    assert!(page.contains("value=\"HEAD\""), "{page}");

    // Without a page for the source the same is there as text.
    let mut bare = request("text/html", &[("base", BASE)]);
    bare["pages"] = json!(Pages::fallback("/docs/{project}/{kind}/{id}"));
    let (_, page) = answered(&tour, bare);
    assert!(!page.contains("target="), "{page}");
    assert!(
        page.contains("-3  fn refuse() { 1 }\n+3  fn refuse() { 2 }\n"),
        "{page}"
    );
}

#[test]
fn what_the_source_repository_holds_is_text() {
    let evil = "<script>alert(1)</script>";
    let document = format!("# {evil}\n\n</pre>{evil}\n");
    let code = |body: &str| {
        format!(
            "// docs/a.md#scriptalert1script {evil}\n\
             fn a() {{ \"{evil}\u{1b}[2J\"; {body} }}\n\
             fn b() {{ \"{evil}\"; {body} }}\n"
        )
    };
    let path = format!("src/{evil}.rs");
    let txt = format!("{evil}.txt");
    let tour = Tour::new(
        &[("docs/a.md", "x\n"), (&path, &code("1"))],
        &[("docs/a.md", &document), (&path, &code("2")), (&txt, "a\n")],
    );
    let (status, page) = html(&tour, &[("base", BASE)]);
    assert_eq!(status, 200);
    assert!(!page.contains("<script"), "{page}");
    assert_eq!(
        page.matches("<pre>").count(),
        page.matches("</pre>").count()
    );
    assert!(page.contains("script"), "{page}");
    assert!(
        page.contains("\\u{1b}[2J") && !page.contains('\u{1b}'),
        "{page}"
    );

    // As is what the client sent.
    let named = format!("\"{evil}");
    let (status, page) = html(&tour, &[("base", &named), ("head", &named)]);
    assert_eq!(status, 404);
    assert!(!page.contains("<script"), "{page}");
    assert!(!page.contains("value=\"\""), "{page}");
}

#[test]
fn a_range_that_cannot_be_shown_is_said_beside_the_form() {
    let mut tour = landing();
    tour.merge_bases = Vec::new();
    for (query, status, message) in [
        (&[("base", "nowhere")][..], 404, "nowhere"),
        (&[("base", "")][..], 409, "no commit to start from"),
    ] {
        let (answered_with, page) = html(&tour, query);
        assert_eq!(answered_with, status, "{page}");
        assert!(
            page.contains("role=\"alert\"") && page.contains(message),
            "{page}"
        );
        assert!(page.contains("<form"), "{page}");
        let refused = tour
            .call("tour.page", request("application/json", query))
            .unwrap_err();
        assert!(refused.code.starts_with("citations."), "{}", refused.code);
    }

    let mut unknown = request("text/html", &[("base", BASE)]);
    unknown["params"]["project"] = json!("nobody");
    let refused = tour.call("tour.page", unknown).unwrap_err();
    assert_eq!(refused.class, ErrorClass::NotFound);
}
