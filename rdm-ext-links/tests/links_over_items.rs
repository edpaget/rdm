//! The link operations of `rdm_ext_links::ops` over the real kinds:
//! resolving, backlinks, code annotations and link check, read through the
//! registry the extensions that declare the kinds assemble.

mod support;

use std::ops::Range;

use rdm_core::error::Error as CoreError;
use rdm_core::kind_links::{AnnotationQuery, PartAnnotation, TargetLevel};
use rdm_core::model::{Project, revs_match};
use rdm_ext_links::ops::*;
use rdm_ext_links::{Error, Result};
use rdm_kernel::edge::EdgeTable;
use rdm_kernel::kind::DocRef;
use rdm_kernel::link::{CodeFragment, Link};
use rdm_kernel::source::{SourceObjectKind, SourceRepo};
use rdm_kernel::store::Store;
use support::kinds;

use rdm_core::item_ref::ItemRef;
use rdm_core::kind_links::TargetReason;
use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::model::Anchor;

// The operations over the builtin registry, in the shape these tests
// were written against.

fn resolve_item_link(store: &impl Store, project: &str, target: &DocRef) -> Result<Resolved> {
    rdm_ext_links::ops::resolve_item_link(kinds(), store, project, target)
}

fn resolve_link(
    store: &impl Store,
    project: &str,
    containing_commit: Option<&str>,
    link: &Link,
) -> Result<Resolved> {
    rdm_ext_links::ops::resolve_link(kinds(), store, project, containing_commit, link)
}

fn item_ref_path(
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<rdm_kernel::store::RelPath> {
    rdm_ext_links::ops::item_ref_path(kinds(), store, project, target)
}

fn backlinks(
    store: &impl Store,
    project: &str,
    target: &BacklinkTarget,
) -> Result<Vec<BacklinkEntry>> {
    let table = project_edges(store, project)?;
    rdm_ext_links::ops::backlinks(kinds(), store, &table, project, target)
}

fn code_annotations(
    store: &impl Store,
    source: &impl SourceRepo,
    project: &str,
    target: &BacklinkTarget,
    parts: Vec<PartAnnotation>,
) -> Result<Vec<CodeAnnotation>> {
    let table = project_edges(store, project)?;
    rdm_ext_links::ops::code_annotations(kinds(), store, &table, source, project, target, parts)
}

/// [`rdm_ext_links::ops::parse_backlink_target`] with the review-target parser the
/// adapters pass.
fn parse_backlink_target(
    store: &impl Store,
    project: &str,
    reference: &str,
) -> Result<BacklinkTarget> {
    rdm_ext_links::ops::parse_backlink_target(kinds(), reference, |item| {
        Ok(
            rdm_core::model::parse_review_target_ref(kinds(), store, project, item)?
                .document()?
                .doc_ref(),
        )
    })
}

fn check_project(store: &impl Store, project: &str) -> Result<LinkCheckReport> {
    rdm_ext_links::ops::check_project(kinds(), store, project)
}

fn check_document(store: &impl Store, project: &str, target: &ItemRef) -> Result<LinkCheckReport> {
    rdm_ext_links::ops::check_document(kinds(), store, project, &target.doc_ref())
}

fn load_document_body(
    store: &impl Store,
    project: &str,
    target: &ItemRef,
) -> Result<(ReferringDoc, String, Option<String>)> {
    rdm_ext_links::ops::load_document_body(kinds(), store, project, &target.doc_ref())
}

fn project_edges(store: &impl Store, project: &str) -> Result<EdgeTable> {
    rdm_ext_links::ops::project_edges(kinds(), store, project)
}

/// The referring document of builtin kind `kind`, or its part `part`.
fn builtin_referring(kind: &str, id: impl Into<String>, part: Option<u32>) -> ReferringDoc {
    ReferringDoc::new(kinds(), &DocRef::new(kind, id), part).unwrap()
}

use rdm_core::document::Document;
use rdm_core::model::{Priority, Source};
use rdm_ext_reviews::model::{
    CommentDoc, CommentDocKind, Review, ReviewComment, ReviewCommentStatus, ReviewState,
};
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use rdm_kernel::source::MemorySourceRepo;
use rdm_kernel::store::MemoryStore;

/// [`backlinks`] over an item target — what every pre-commit-target
/// test called directly.
fn backlinks_to_item(
    store: &impl Store,
    project: &str,
    target: &ItemRef,
) -> Result<Vec<BacklinkEntry>> {
    backlinks(
        store,
        project,
        &BacklinkTarget::Item(target.clone().doc_ref()),
    )
}

fn setup() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    store
}

// --- BacklinkTarget ---

#[test]
fn backlink_target_label_for_item_and_commit() {
    let item: BacklinkTarget = DocRef::new("task", "fix-login").into();
    assert_eq!(item.label(), "task/fix-login");
    let commit = BacklinkTarget::Commit {
        rev: "a1b2c3d".to_string(),
    };
    assert_eq!(commit.label(), "src@a1b2c3d");
    let code = BacklinkTarget::Code {
        path: "src/lib.rs".to_string(),
        rev: Some("main".to_string()),
        fragment: Some(CodeFragment::Lines(3, Some(4))),
    };
    assert_eq!(code.label(), "src/src/lib.rs@main#L3-L4");
    let bare = BacklinkTarget::Code {
        path: "src/lib.rs".to_string(),
        rev: None,
        fragment: None,
    };
    assert_eq!(bare.label(), "src/src/lib.rs");
}

#[test]
fn an_anchor_reference_has_no_range_and_sorts_after_body_and_field() {
    let body = BacklinkRef::Body { byte_range: 9..20 };
    let field = BacklinkRef::Field {
        field: "head".into(),
        via: None,
    };
    assert_eq!(BacklinkRef::Anchor.byte_range(), None);
    assert!(body.sort_key() < field.sort_key());
    assert!(field.sort_key() < BacklinkRef::Anchor.sort_key());
}

// --- The edge table over the builtin kinds ---

/// A change review implementing plan `fix-it-plan`, written by hand: a
/// change review needs a source repository to start.
const EDGE_CHANGE_REVIEW: &str = "---
id: 2026-07-01-1430-c0de
author: ed
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  base: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
state: draft
created: 2026-07-01T14:30:00Z
implements: rdm:plan/fix-it-plan
comments:
- id: 1
  status: open
  body: First.
- id: 2
  status: open
  document: rdm:plan/fix-it-plan
  body: See [it](rdm:task/fix-it).
---

Summary.
";

/// `path` of `store` rewritten by `edit`.
fn edit_file(store: &mut MemoryStore, path: &str, edit: impl FnOnce(String) -> String) {
    let path = rdm_kernel::store::RelPath::new(path).unwrap();
    let text = store.read(&path).unwrap();
    store.write(&path, edit(text)).unwrap();
}

/// The byte range of `link` within the body of the document at `path`.
fn body_range(store: &MemoryStore, path: &str, link: &str) -> Range<usize> {
    let text = store
        .read(&rdm_kernel::store::RelPath::new(path).unwrap())
        .unwrap();
    let (_, body) = rdm_kernel::markdown::split_frontmatter(&text).unwrap();
    let start = body.find(link).unwrap();
    start..start + link.len()
}

fn field_path(segments: &[&str]) -> rdm_kernel::edge::FieldPath {
    use rdm_kernel::edge::PathSegment;
    rdm_kernel::edge::FieldPath::new(
        segments
            .iter()
            .map(|s| match s.parse::<usize>() {
                Ok(index) => PathSegment::Index(index),
                Err(_) => PathSegment::Key((*s).to_string()),
            })
            .collect(),
    )
}

fn doc(kind: &str, id: &str) -> DocRef {
    DocRef::new(kind, id)
}

/// [`store_with_every_kind`](support::store_with_every_kind) plus roadmap
/// `next` (phase `phase-1-second`, depending on `live`), plan
/// `second-plan` superseding `fix-it-plan`, a hand-written change review,
/// `live`'s `phases` and `next`'s `dependencies` respelled bare, and a
/// link to `task/fix-it` appended to every body.
fn store_with_every_reference() -> (MemoryStore, String) {
    use rdm_extkit::test_support::seed::{seed_phase, seed_roadmap};
    use support::write_plan;
    let (mut store, ids) = support::store_with_every_kind();
    seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "p",
            slug: "next",
            title: "Next",
            body: Some("Next.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "p",
            roadmap: "next",
            slug: "second",
            title: "Second",
            number: Some(1),
            body: Some("Second.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    let mut next = rdm_ext_roadmaps::io::load_roadmap(&store, "p", "next").unwrap();
    next.frontmatter.dependencies = Some(vec!["live".to_string()]);
    rdm_ext_roadmaps::io::write_roadmap(&mut store, "p", "next", &next).unwrap();
    // `second-plan` supersedes `fix-it-plan`, which is marked so.
    let mut first = rdm_ext_plans::io::load_plan(&store, "p", "fix-it-plan").unwrap();
    first.frontmatter.status = rdm_ext_plans::model::PlanStatus::Superseded;
    rdm_ext_plans::io::write_plan(&mut store, "p", "fix-it-plan", &first).unwrap();
    write_plan(
        &mut store,
        "p",
        "second-plan",
        "Second plan",
        rdm_core::item_ref::ItemRef::Task {
            slug: "fix-it".to_string(),
        },
        Some(rdm_core::item_ref::ItemRef::Plan {
            slug: "fix-it-plan".to_string(),
        }),
        "Again.\n",
    );
    store
        .write(
            &rdm_kernel::store::RelPath::new("projects/p/reviews/2026-07-01-1430-c0de.md").unwrap(),
            EDGE_CHANGE_REVIEW.to_string(),
        )
        .unwrap();
    edit_file(&mut store, "projects/p/roadmaps/live/roadmap.md", |t| {
        t.replacen("- rdm:phase/live/phase-1-first", "- phase-1-first", 1)
    });
    edit_file(&mut store, "projects/p/roadmaps/next/roadmap.md", |t| {
        t.replacen("- rdm:roadmap/live", "- live", 1)
    });
    let review = format!("projects/p/reviews/{}.md", ids.review);
    for path in [
        "projects/p/roadmaps/live/roadmap.md",
        "projects/p/roadmaps/live/phase-1-first.md",
        "projects/p/tasks/fix-it.md",
        "projects/p/plans/fix-it-plan.md",
        review.as_str(),
    ] {
        edit_file(&mut store, path, |t| {
            format!("{t}\nSee [x](rdm:task/fix-it).\n")
        });
    }
    (store, ids.review)
}

#[test]
fn project_edges_cover_every_builtin_reference_source() {
    use rdm_core::vocabulary::IMPLEMENTS;
    use rdm_kernel::edge::{Edge, LINKS_TO, Locator, REFERS_TO};
    let (store, review) = store_with_every_reference();
    let to_task = || Link::Doc(doc("task", "fix-it"));
    let see = "[x](rdm:task/fix-it)";
    let body = |kind: &str, id: &str, path: &str| Edge {
        source: doc(kind, id),
        target: to_task(),
        rel: LINKS_TO,
        locator: Locator::Body {
            byte_range: body_range(&store, path, see),
        },
    };
    let field = |kind: &str, id: &str, rel: &'static str, path: &[&str], target: DocRef| Edge {
        source: doc(kind, id),
        target: Link::Doc(target),
        rel,
        locator: Locator::Field {
            path: field_path(path),
            part: None,
        },
    };
    let change = "2026-07-01-1430-c0de";
    let change_path = format!("projects/p/reviews/{change}.md");
    let comment_link = {
        let text = store
            .read(&rdm_kernel::store::RelPath::new(&change_path).unwrap())
            .unwrap();
        assert!(text.contains("See [it](rdm:task/fix-it)."));
        let body = "See [it](rdm:task/fix-it).";
        4..body.len() - 1
    };
    let expected = vec![
        body("task", "fix-it", "projects/p/tasks/fix-it.md"),
        body("roadmap", "live", "projects/p/roadmaps/live/roadmap.md"),
        field(
            "roadmap",
            "live",
            "contains",
            &["phases", "0"],
            doc("phase", "live/phase-1-first"),
        ),
        field(
            "roadmap",
            "next",
            "contains",
            &["phases", "0"],
            doc("phase", "next/phase-1-second"),
        ),
        field(
            "roadmap",
            "next",
            "depends-on",
            &["dependencies", "0"],
            doc("roadmap", "live"),
        ),
        body(
            "phase",
            "live/phase-1-first",
            "projects/p/roadmaps/live/phase-1-first.md",
        ),
        body("plan", "fix-it-plan", "projects/p/plans/fix-it-plan.md"),
        field(
            "plan",
            "fix-it-plan",
            IMPLEMENTS,
            &["implements"],
            doc("task", "fix-it"),
        ),
        field(
            "plan",
            "second-plan",
            IMPLEMENTS,
            &["implements"],
            doc("task", "fix-it"),
        ),
        field(
            "plan",
            "second-plan",
            "supersedes",
            &["supersedes"],
            doc("plan", "fix-it-plan"),
        ),
        field(
            "review",
            change,
            IMPLEMENTS,
            &["implements"],
            doc("plan", "fix-it-plan"),
        ),
        Edge {
            source: doc("review", change),
            target: Link::Doc(doc("plan", "fix-it-plan")),
            rel: REFERS_TO,
            locator: Locator::Field {
                path: field_path(&["comments", "1", "document"]),
                part: Some(2),
            },
        },
        Edge {
            source: doc("review", change),
            target: to_task(),
            rel: LINKS_TO,
            locator: Locator::Part {
                number: 2,
                byte_range: comment_link,
            },
        },
        body(
            "review",
            &review,
            &format!("projects/p/reviews/{review}.md"),
        ),
    ];
    let table = project_edges(&store, "p").unwrap();
    assert_eq!(table.edges(), expected.as_slice());

    assert!(matches!(
        project_edges(&store, "no-such-project"),
        Err(Error::Core(CoreError::ProjectNotFound(name))) if name == "no-such-project"
    ));
}

#[test]
fn an_undeclared_link_on_a_builtin_task_is_an_edge() {
    use rdm_kernel::edge::{Edge, EdgeFilter, Locator, REFERS_TO};
    let (mut store, _) = support::store_with_every_kind();
    edit_file(&mut store, "projects/p/tasks/fix-it.md", |t| {
        t.replacen(
            "\n---\n",
            "\nsee_also: rdm:phase/live/1\nextra:\n  refs:\n  - rdm:task/fix-it\n---\n",
            1,
        )
    });
    let table = project_edges(&store, "p").unwrap();
    let undeclared = |path: &[&str], target: DocRef| Edge {
        source: doc("task", "fix-it"),
        target: Link::Doc(target),
        rel: REFERS_TO,
        locator: Locator::Field {
            path: field_path(path),
            part: None,
        },
    };
    let expected = [
        undeclared(&["see_also"], doc("phase", "live/1")),
        undeclared(&["extra", "refs", "0"], doc("task", "fix-it")),
    ];
    let read: Vec<Edge> = table
        .read(&EdgeFilter::new().rel(REFERS_TO))
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(read, expected);

    // And a backlink of what it names, under its top-level key.
    for (target, key) in [
        ("phase/live/phase-1-first", "see_also"),
        ("task/fix-it", "extra"),
    ] {
        let (kind, id) = target.split_once('/').unwrap();
        let found = backlinks(&store, "p", &BacklinkTarget::Item(doc(kind, id))).unwrap();
        let found: Vec<&BacklinkRef> = found
            .iter()
            .filter(|e| e.document == builtin_referring("task", "fix-it".to_string(), None))
            .map(|e| &e.reference)
            .collect();
        assert_eq!(found, [&field_ref(key)], "{target}");
    }
}

#[test]
fn a_review_with_a_corrupt_target_fails_a_backlinks_read() {
    let (mut store, _) = support::store_with_every_kind();
    store
        .write(
            &rdm_kernel::store::RelPath::new("projects/p/reviews/2026-07-01-1430-c0de.md").unwrap(),
            EDGE_CHANGE_REVIEW.replacen("head: aaaa", "head: zzzz", 1),
        )
        .unwrap();
    let err = backlinks(&store, "p", &BacklinkTarget::Item(doc("task", "fix-it"))).unwrap_err();
    assert!(
        matches!(
            err,
            Error::Core(CoreError::InvalidStoredChangeRevision { field: "head", .. })
        ),
        "{err:?}"
    );
}

#[test]
fn review_comment_edges_carry_the_comment_number() {
    use rdm_kernel::edge::EdgeFilter;
    let (mut store, _) = support::store_with_every_kind();
    store
        .write(
            &rdm_kernel::store::RelPath::new("projects/p/reviews/2026-07-01-1430-c0de.md").unwrap(),
            EDGE_CHANGE_REVIEW.to_string(),
        )
        .unwrap();
    let table = project_edges(&store, "p").unwrap();
    let from_change = EdgeFilter::new().source_kind("review");
    let locators: Vec<(&str, Option<u32>, String)> = table
        .read(&from_change)
        .into_iter()
        .filter(|edge| edge.source.id() == "2026-07-01-1430-c0de")
        .map(|edge| {
            (
                edge.rel,
                edge.part(),
                edge.field().map(str::to_string).unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        locators,
        [
            ("implements", None, "implements".to_string()),
            ("refers-to", Some(2), "comments".to_string()),
            ("links-to", Some(2), String::new()),
        ]
    );
    let document = table
        .read(&from_change.clone().field("comments"))
        .into_iter()
        .next()
        .unwrap()
        .clone();
    assert_eq!(
        document.locator,
        rdm_kernel::edge::Locator::Field {
            path: field_path(&["comments", "1", "document"]),
            part: Some(2),
        }
    );
    let in_body = table
        .read(&from_change.rel(rdm_kernel::edge::LINKS_TO))
        .into_iter()
        .find(|edge| edge.source.id() == "2026-07-01-1430-c0de")
        .unwrap()
        .clone();
    assert_eq!(
        in_body.locator,
        rdm_kernel::edge::Locator::Part {
            number: 2,
            byte_range: 4..25,
        }
    );
}

// --- AC1: resolve_item_link never errors on a dangling target ---

#[test]
fn resolve_item_link_existing_task() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: true
        }
    );
}

#[test]
fn resolve_item_link_dangling_task_never_errors() {
    let store = setup();
    let target = ItemRef::Task {
        slug: "never-existed".to_string(),
    };
    // .unwrap() here, not .is_ok() — proves the Ok path is a real
    // Resolved::Item, not merely that no panic occurred.
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: false
        }
    );
}

#[test]
fn resolve_item_link_existing_roadmap() {
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    let target = ItemRef::Roadmap {
        roadmap: "auth".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: true
        }
    );
}

#[test]
fn resolve_item_link_dangling_roadmap_never_errors() {
    let store = setup();
    let target = ItemRef::Roadmap {
        roadmap: "ghost".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: false
        }
    );
}

#[test]
fn resolve_item_link_dangling_phase_in_unknown_roadmap_never_errors() {
    let store = setup();
    let target = ItemRef::Phase {
        roadmap: "ghost".to_string(),
        stem: "phase-1-design".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: false
        }
    );
}

#[test]
fn resolve_item_link_dangling_phase_numeric_stem_unknown_roadmap_never_errors() {
    // Mirrors the test above but with a *numeric* stem, which is the
    // one shape that actually drives execution into
    // `resolve_phase_stem`'s `Err(RoadmapNotFound)` arm — a non-numeric
    // stem short-circuits before ever calling `list_phases`.
    let store = setup();
    let target = ItemRef::Phase {
        roadmap: "ghost".to_string(),
        stem: "1".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: false
        }
    );
}

#[test]
fn resolve_item_link_dangling_phase_numeric_stem_not_found_in_known_roadmap_never_errors() {
    // The roadmap exists and has a phase 1, but phase 99 does not —
    // this drives `resolve_phase_stem`'s `Err(PhaseNotFound)` arm,
    // which `resolve_item_link` must also fold into `exists: false`
    // rather than propagating.
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    let target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "99".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: false
        }
    );
}

#[test]
fn resolve_item_link_numeric_phase_stem_propagates_frontmatter_parse_error() {
    // A corrupted phase file discovered while resolving a numeric
    // stem is a genuine store failure, not a "doesn't exist" case —
    // it must propagate rather than fold into `exists: false` the way
    // RoadmapNotFound/PhaseNotFound do (see the two tests above).
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    // Overwrite the phase file with a `phase` field of the wrong
    // type — valid YAML syntax, invalid for `Phase::phase: u32` — so
    // `list_phases` (which `resolve_phase_stem` calls to resolve a
    // numeric stem) fails with a real `FrontmatterParse`, not a
    // not-found variant.
    store
        .write(
            &rdm_ext_roadmaps::kind::phase_path("demo", "auth", "phase-1-design"),
            "---\nphase: not-a-number\ntitle: Design\nstatus: not-started\n---\n\nBody.\n"
                .to_string(),
        )
        .unwrap();
    let target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "1".to_string(),
    };
    let err = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap_err();
    assert!(matches!(
        err,
        rdm_ext_links::Error::Core(CoreError::FrontmatterParse(_))
    ));
}

#[test]
fn normalize_item_ref_numeric_phase_stem_propagates_frontmatter_parse_error() {
    // Mirrors the `resolve_item_link` test above for the alias resolution
    // backlinks apply to a target (`normalize_item_ref`): its identical
    // `Err(e) => Err(e)` fallthrough.
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    store
        .write(
            &rdm_ext_roadmaps::kind::phase_path("demo", "auth", "phase-1-design"),
            "---\nphase: not-a-number\ntitle: Design\nstatus: not-started\n---\n\nBody.\n"
                .to_string(),
        )
        .unwrap();
    let item_ref = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "1".to_string(),
    };
    let err = backlinks_to_item(&store, "demo", &item_ref).unwrap_err();
    assert!(matches!(
        err,
        rdm_ext_links::Error::Core(CoreError::FrontmatterParse(_))
    ));
}

#[test]
fn resolve_item_link_existing_phase_by_stem() {
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    let target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "phase-1-design".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: true
        }
    );
}

#[test]
fn resolve_item_link_existing_phase_by_number() {
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    // The link's raw `stem` field is the bare number, unresolved — the
    // way a `Link::Doc` phase id looks when the author
    // wrote `rdm:phase/auth/1` rather than the real stem.
    let target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "1".to_string(),
    };
    let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(
        resolved,
        Resolved::Item {
            target: target.doc_ref(),
            exists: true
        }
    );
}

/// A store whose roadmap `r` holds one phase `foo` (number 3), stored
/// under its bare stem when `bare`, else as `phase-3-foo`.
fn store_with_foo(bare: bool) -> MemoryStore {
    use rdm_extkit::test_support::seed::{
        SeedPhase, SeedRoadmap, seed_bare_phase, seed_phase, seed_roadmap,
    };
    let mut store = setup();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: "demo",
            slug: "r",
            title: "R",
            ..Default::default()
        },
    )
    .unwrap();
    let req = SeedPhase {
        project: "demo",
        roadmap: "r",
        slug: "foo",
        title: "Foo",
        number: Some(3),
        ..Default::default()
    };
    if bare {
        seed_bare_phase(&mut store, req).unwrap();
    } else {
        seed_phase(&mut store, req).unwrap();
    }
    store
}

/// Whether `phase/r/<stem>` exists, per [`resolve_item_link`].
fn phase_link_exists(store: &MemoryStore, stem: &str) -> bool {
    let target = DocRef::new("phase", format!("r/{stem}"));
    match resolve_item_link(store, "demo", &target).unwrap() {
        Resolved::Item { exists, .. } => exists,
        other => panic!("{other:?}"),
    }
}

#[test]
fn resolve_item_link_finds_a_bare_phase_by_its_legacy_stem_and_never_the_reverse() {
    let bare = store_with_foo(true);
    for stem in ["foo", "phase-1-foo", "phase-3-foo", "3"] {
        assert!(phase_link_exists(&bare, stem), "{stem}");
    }
    let legacy = store_with_foo(false);
    assert!(phase_link_exists(&legacy, "phase-3-foo"));
    assert!(!phase_link_exists(&legacy, "foo"));
}

#[test]
fn resolve_item_link_never_finds_the_roadmap_file_as_a_phase() {
    let store = store_with_foo(true);
    assert!(store.exists(&rdm_ext_roadmaps::kind::roadmap_path("demo", "r")));
    for stem in ["roadmap", "phase-1-roadmap"] {
        assert!(!phase_link_exists(&store, stem), "{stem}");
    }
}

#[test]
fn backlinks_of_a_bare_phase_include_its_legacy_and_numeric_spellings() {
    let mut store = store_with_foo(true);
    for (slug, link) in [
        ("by-legacy", "rdm:phase/r/phase-2-foo"),
        ("by-number", "rdm:phase/r/3"),
        ("by-stem", "rdm:phase/r/foo"),
    ] {
        let body = format!("See [the phase]({link}).");
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug,
                title: slug,
                priority: Priority::Medium,
                tags: None,
                body: Some(&body),
                close_reason: None,
            },
        )
        .unwrap();
    }
    let target = ItemRef::Phase {
        roadmap: "r".to_string(),
        stem: "foo".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    let docs: Vec<&ReferringDoc> = entries.iter().map(|e| &e.document).collect();
    for slug in ["by-legacy", "by-number", "by-stem"] {
        assert!(
            docs.contains(&&builtin_referring("task", slug.to_string(), None)),
            "{slug}: {docs:?}"
        );
    }
}

// --- item_ref_path: the shared path-lookup `resolve_item_link` and
// `rdm-cli`'s `link resolve`/`link list` both build on ---

#[test]
fn item_ref_path_roadmap_and_task() {
    let store = setup();
    assert_eq!(
        item_ref_path(
            &store,
            "demo",
            &ItemRef::Roadmap {
                roadmap: "auth".to_string()
            }
            .doc_ref()
        )
        .unwrap()
        .as_str(),
        "projects/demo/roadmaps/auth/roadmap.md"
    );
    assert_eq!(
        item_ref_path(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-login".to_string()
            }
            .doc_ref()
        )
        .unwrap()
        .as_str(),
        "projects/demo/tasks/fix-login.md"
    );
}

#[test]
fn item_ref_path_normalizes_a_numeric_phase_stem_to_the_canonical_one() {
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    // Same path whether the caller names the phase by its canonical
    // stem or by its bare number — mirrors `resolve_item_link`'s own
    // existence check treating the two forms as equivalent.
    let by_number = item_ref_path(
        &store,
        "demo",
        &ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        }
        .doc_ref(),
    )
    .unwrap();
    let by_stem = item_ref_path(
        &store,
        "demo",
        &ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-1-design".to_string(),
        }
        .doc_ref(),
    )
    .unwrap();
    assert_eq!(by_number, by_stem);
    assert_eq!(
        by_stem.as_str(),
        "projects/demo/roadmaps/auth/phase-1-design.md"
    );
}

#[test]
fn item_ref_path_falls_back_to_the_stem_as_written_for_a_dangling_phase_reference() {
    let store = setup();
    // Unknown roadmap: never an error, per `resolve_item_link`'s
    // never-errors-on-dangling contract, which this shares.
    let path = item_ref_path(
        &store,
        "demo",
        &ItemRef::Phase {
            roadmap: "ghost".to_string(),
            stem: "3".to_string(),
        }
        .doc_ref(),
    )
    .unwrap();
    assert_eq!(path.as_str(), "projects/demo/roadmaps/ghost/3.md");
}

// --- resolve_link: the single dispatch entry point ---

#[test]
fn resolve_link_dispatches_item_links_to_resolve_item_link() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let via_resolve_link =
        resolve_link(&store, "demo", None, &Link::Doc(target.doc_ref())).unwrap();
    let via_resolve_item_link = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
    assert_eq!(via_resolve_link, via_resolve_item_link);
    assert_eq!(
        via_resolve_link,
        Resolved::Item {
            target: target.doc_ref(),
            exists: true
        }
    );
}

#[test]
fn resolve_link_dispatches_code_links_and_threads_containing_commit() {
    let store = setup();
    let link = Link::Code {
        path: "src/a.rs".to_string(),
        rev: None,
        fragment: Some(CodeFragment::Lines(5, Some(12))),
    };
    let resolved = resolve_link(&store, "demo", Some("abc123"), &link).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "src/a.rs".to_string(),
            rev: Some("abc123".to_string()),
            fragment: Some(CodeFragment::Lines(5, Some(12))),
            web_url: None,
        }
    );
}

#[test]
fn resolve_link_dispatches_code_links_and_lets_explicit_rev_win_over_containing_commit() {
    let store = setup();
    let link = Link::Code {
        path: "src/a.rs".to_string(),
        rev: Some("def456".to_string()),
        fragment: None,
    };
    let resolved = resolve_link(&store, "demo", Some("abc123"), &link).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "src/a.rs".to_string(),
            rev: Some("def456".to_string()),
            fragment: None,
            web_url: None,
        }
    );
}

#[test]
fn resolve_link_code_link_errors_project_not_found() {
    let store = setup();
    let link = Link::Code {
        path: "src/a.rs".to_string(),
        rev: None,
        fragment: None,
    };
    let err = resolve_link(&store, "no-such-project", None, &link).unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::Core(CoreError::ProjectNotFound(name)) if name == "no-such-project")
    );
}

// --- AC2: code link rev-default precedence ---

#[test]
fn resolve_code_link_falls_back_to_containing_commit() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: None,
    };
    let resolved = resolve_code_link(&project, Some("abc123"), "a/b.rs", None, None).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "a/b.rs".to_string(),
            rev: Some("abc123".to_string()),
            fragment: None,
            web_url: None,
        }
    );
}

#[test]
fn resolve_code_link_explicit_rev_overrides_stamp() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: None,
    };
    let resolved =
        resolve_code_link(&project, Some("abc123"), "a/b.rs", Some("def456"), None).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "a/b.rs".to_string(),
            rev: Some("def456".to_string()),
            fragment: None,
            web_url: None,
        }
    );
}

#[test]
fn resolve_code_link_no_stamp_no_explicit_rev_is_none() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: None,
    };
    let resolved = resolve_code_link(&project, None, "a/b.rs", None, None).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "a/b.rs".to_string(),
            rev: None,
            fragment: None,
            web_url: None,
        }
    );
}

// --- AC3: web_url construction ---

#[test]
fn build_web_url_trailing_slash_is_normalized() {
    let with_slash = build_web_url("https://github.com/org/repo/", "main", "a/b.rs", None);
    let without_slash = build_web_url("https://github.com/org/repo", "main", "a/b.rs", None);
    assert_eq!(with_slash, without_slash);
    assert_eq!(with_slash, "https://github.com/org/repo/blob/main/a/b.rs");
}

#[test]
fn build_web_url_line_fragment_formats() {
    assert_eq!(
        build_web_url(
            "https://github.com/org/repo",
            "main",
            "a.rs",
            Some(&CodeFragment::Lines(5, None))
        ),
        "https://github.com/org/repo/blob/main/a.rs#L5"
    );
    assert_eq!(
        build_web_url(
            "https://github.com/org/repo",
            "main",
            "a.rs",
            Some(&CodeFragment::Lines(5, Some(5)))
        ),
        "https://github.com/org/repo/blob/main/a.rs#L5"
    );
    assert_eq!(
        build_web_url(
            "https://github.com/org/repo",
            "main",
            "a.rs",
            Some(&CodeFragment::Lines(5, Some(12)))
        ),
        "https://github.com/org/repo/blob/main/a.rs#L5-L12"
    );
}

#[test]
fn resolve_code_link_to_a_heading_ends_its_url_with_the_slug() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: Some(Source {
            repo: "https://github.com/org/repo".to_string(),
            default_branch: None,
        }),
    };
    let heading = CodeFragment::Heading("getting-started-1".to_string());
    assert_eq!(
        resolve_code_link(
            &project,
            Some("abc123"),
            "docs/guide.md",
            None,
            Some(&heading)
        )
        .unwrap(),
        Resolved::Code {
            path: "docs/guide.md".to_string(),
            rev: Some("abc123".to_string()),
            fragment: Some(heading),
            web_url: Some(
                "https://github.com/org/repo/blob/abc123/docs/guide.md#getting-started-1"
                    .to_string()
            ),
        }
    );
}

#[test]
fn resolve_code_link_no_source_yields_no_web_url() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: None,
    };
    let resolved = resolve_code_link(&project, Some("abc123"), "a/b.rs", None, None).unwrap();
    assert!(matches!(resolved, Resolved::Code { web_url: None, .. }));
}

#[test]
fn resolve_code_link_with_source_and_rev_builds_url() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: Some(Source {
            repo: "https://github.com/org/repo".to_string(),
            default_branch: None,
        }),
    };
    let resolved = resolve_code_link(
        &project,
        Some("abc123"),
        "a/b.rs",
        None,
        Some(&CodeFragment::Lines(5, Some(12))),
    )
    .unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "a/b.rs".to_string(),
            rev: Some("abc123".to_string()),
            fragment: Some(CodeFragment::Lines(5, Some(12))),
            web_url: Some("https://github.com/org/repo/blob/abc123/a/b.rs#L5-L12".to_string()),
        }
    );
}

#[test]
fn resolve_code_link_with_source_no_rev_falls_back_to_default_branch() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: Some(Source {
            repo: "https://github.com/org/repo".to_string(),
            default_branch: Some("develop".to_string()),
        }),
    };
    let resolved = resolve_code_link(&project, None, "a/b.rs", None, None).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "a/b.rs".to_string(),
            rev: None,
            fragment: None,
            web_url: Some("https://github.com/org/repo/blob/develop/a/b.rs".to_string()),
        }
    );
}

#[test]
fn resolve_code_link_with_source_no_rev_no_default_branch_falls_back_to_main() {
    let project = Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: Some(Source {
            repo: "https://github.com/org/repo".to_string(),
            default_branch: None,
        }),
    };
    let resolved = resolve_code_link(&project, None, "a/b.rs", None, None).unwrap();
    assert_eq!(
        resolved,
        Resolved::Code {
            path: "a/b.rs".to_string(),
            rev: None,
            fragment: None,
            web_url: Some("https://github.com/org/repo/blob/main/a/b.rs".to_string()),
        }
    );
}

// --- AC4: backlinks across roadmap/phase/task/review bodies ---

fn write_review_fixture(store: &mut MemoryStore, project: &str, id: &str, target_body: &str) {
    let doc = Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            state: ReviewState::Draft,
            verdict: None,
            created: "2026-07-01T14:30:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            comments: vec![ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                gating: false,
                id: 1,
                doc: None,
                status: ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: None,
                body: target_body.to_string(),
                reply: None,
            }],
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
        },
        body: "Whole-document summary, no link here.".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(store, project, id, &doc).unwrap();
}

#[test]
fn backlinks_finds_references_across_all_document_kinds_with_stable_order() {
    let mut store = setup();

    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            body: Some("See [the fix](rdm:task/fix-login) for background."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("Depends on [fix](rdm:task/fix-login)."),
            tags: None,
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
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "other-task",
            title: "Other",
            priority: Priority::Medium,
            tags: None,
            body: Some("Also mentions [fix](rdm:task/fix-login) in passing."),
            close_reason: None,
        },
    )
    .unwrap();
    write_review_fixture(
        &mut store,
        "demo",
        "2026-07-01-1430-a1b2",
        "Please see [the fix](rdm:task/fix-login) before merging.",
    );

    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let first = backlinks_to_item(&store, "demo", &target).unwrap();
    assert_eq!(first.len(), 4);

    let docs: Vec<&ReferringDoc> = first.iter().map(|e| &e.document).collect();
    assert_eq!(
        docs,
        vec![
            &builtin_referring("task", "other-task".to_string(), None),
            &builtin_referring("roadmap", "auth".to_string(), None),
            &builtin_referring("phase", "auth/phase-1-design", None),
            &builtin_referring("review", "2026-07-01-1430-a1b2".to_string(), Some(1)),
        ]
    );

    // Stability: calling again yields the identical order.
    let second = backlinks_to_item(&store, "demo", &target).unwrap();
    assert_eq!(first, second);
}

#[test]
fn backlinks_does_not_deduplicate_repeated_references_in_one_document() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "twice",
            title: "Twice",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [fix](rdm:task/fix-login) and again [fix](rdm:task/fix-login)."),
            close_reason: None,
        },
    )
    .unwrap();
    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    assert_eq!(entries.len(), 2);
    assert_ne!(entries[0].byte_range(), entries[1].byte_range());
}

#[test]
fn backlinks_scopes_a_comment_doc_pointer_without_error() {
    // A comment's `doc` field (roadmap-review phase scoping) is
    // orthogonal to backlink scanning, which reads only comment bodies —
    // confirm a comment carrying `doc` doesn't trip anything.
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    let doc = Document {
        frontmatter: Review {
            id: "2026-07-01-0800-cccc".to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            state: ReviewState::Draft,
            verdict: None,
            created: "2026-07-01T08:00:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            comments: vec![ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                gating: false,
                id: 3,
                doc: Some(CommentDoc {
                    kind: CommentDocKind::Phase,
                    stem: "phase-1-design".to_string(),
                }),
                status: ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: Some(Anchor::TextQuote {
                    quote: "quoted".to_string(),
                    prefix: String::new(),
                    suffix: String::new(),
                }),
                body: "See [fix](rdm:task/fix-login).".to_string(),
                reply: None,
            }],
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut store, "demo", "2026-07-01-0800-cccc", &doc).unwrap();

    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].document,
        builtin_referring("review", "2026-07-01-0800-cccc".to_string(), Some(3))
    );
}

#[test]
fn backlinks_finds_reference_in_review_summary_body() {
    // The doc comment on `backlinks` promises a scan of "every ...
    // review body (and review comment)" — this covers the review's own
    // top-level body (`ReferringDoc::Review { comment: None, .. }`), which
    // every other review fixture in this file leaves link-free in
    // favor of putting the link in a comment.
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    let doc = Document {
        frontmatter: Review {
            id: "2026-07-01-0900-dddd".to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            state: ReviewState::Draft,
            verdict: None,
            created: "2026-07-01T09:00:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            comments: vec![ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                gating: false,
                id: 1,
                doc: None,
                status: ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: None,
                body: "No link in this comment.".to_string(),
                reply: None,
            }],
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
        },
        body: "Summary references [the fix](rdm:task/fix-login) directly.".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut store, "demo", "2026-07-01-0900-dddd", &doc).unwrap();

    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].document,
        builtin_referring("review", "2026-07-01-0900-dddd".to_string(), None)
    );
}

#[test]
fn backlinks_matches_bare_number_phase_link_against_canonical_stem_target() {
    // Mirrors `resolve_item_link_existing_phase_by_number`: a link
    // written with rdm's bare-number phase shorthand
    // (`rdm:phase/auth/1`) must be found when querying with the
    // phase's canonical stem, which is the form any real caller
    // holding an actual Phase document will have.
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "references-by-number",
            title: "References by number",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [the phase](rdm:phase/auth/1) for background."),
            close_reason: None,
        },
    )
    .unwrap();

    let target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "phase-1-design".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].document,
        builtin_referring("task", "references-by-number".to_string(), None)
    );

    // And the reverse: querying with the bare-number form still finds
    // a link written with the canonical stem.
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "references-by-stem",
            title: "References by stem",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [the phase](rdm:phase/auth/phase-1-design) for background."),
            close_reason: None,
        },
    )
    .unwrap();
    let numeric_target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "1".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &numeric_target).unwrap();
    assert_eq!(entries.len(), 2);
    let docs: Vec<&ReferringDoc> = entries.iter().map(|e| &e.document).collect();
    assert!(docs.contains(&&builtin_referring(
        "task",
        "references-by-number".to_string(),
        None
    )));
    assert!(docs.contains(&&builtin_referring(
        "task",
        "references-by-stem".to_string(),
        None
    )));
}

#[test]
fn backlinks_numeric_target_in_unknown_roadmap_degrades_gracefully() {
    // Mirrors `resolve_item_link_dangling_phase_numeric_stem_unknown_roadmap_never_errors`
    // for `normalize_item_ref`'s identical fold-to-unchanged branch: a
    // numeric stem against a roadmap that doesn't exist must not error
    // out of `backlinks`, and (having nothing to normalize to) simply
    // finds no matches.
    let store = setup();
    let target = ItemRef::Phase {
        roadmap: "ghost".to_string(),
        stem: "1".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    assert!(entries.is_empty());
}

#[test]
fn backlinks_numeric_target_not_found_in_known_roadmap_degrades_gracefully() {
    // Mirrors `resolve_item_link_dangling_phase_numeric_stem_not_found_in_known_roadmap_never_errors`:
    // the roadmap exists but has no phase 99, so `normalize_item_ref`
    // folds to the input unchanged instead of erroring, and `backlinks`
    // still completes successfully with no matches.
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: None,
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    let target = ItemRef::Phase {
        roadmap: "auth".to_string(),
        stem: "99".to_string(),
    };
    let entries = backlinks_to_item(&store, "demo", &target).unwrap();
    assert!(entries.is_empty());
}

#[test]
fn backlinks_errors_project_not_found() {
    // Mirrors `resolve_link_code_link_errors_project_not_found`: a
    // genuine store failure (here, from `list_roadmaps`'s own
    // project-existence check) must propagate, not fold into an empty
    // result the way a dangling target does.
    let store = setup();
    let target = ItemRef::Task {
        slug: "fix-login".to_string(),
    };
    let err = backlinks_to_item(&store, "no-such-project", &target).unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::Core(CoreError::ProjectNotFound(name)) if name == "no-such-project")
    );
}

#[test]
fn backlinks_rejects_a_change_target() {
    // A change/<sha> target names source-repository commits, not a
    // plan-repo document — `rdm_kernel::link::parse` already refuses to
    // build a linkable `Link::Doc` for one (`NotLinkable`), and the
    // sibling `link check`/`link list` commands reject it the same
    // actionable way. `backlinks` refuses it at the reference.
    let store = setup();
    let reference = format!("change/{}", "a".repeat(40));
    let err = parse_backlink_target(&store, "demo", &reference).unwrap_err();
    assert!(
        matches!(
            err,
            rdm_ext_links::Error::Core(CoreError::ChangeTargetHasNoDocument(_))
        ),
        "expected ChangeTargetHasNoDocument, got {err:?}"
    );
    assert!(
        err.to_string()
            .contains("names commits in the source repository")
    );
}

// --- structural `implements` backlinks and the one-hop rule ---

/// Seeds `demo` with a task, a plan implementing it, a change review
/// implementing that plan, and a second plan that supersedes the first —
/// the shape the one-hop and dedup rules are about.
fn seed_implements_chain(store: &mut MemoryStore) {
    seed_task(
        store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    support::write_plan(
        store,
        "demo",
        "plan-one",
        "Plan one",
        ItemRef::Task {
            slug: "fix-login".to_string(),
        },
        None,
        "Plan body.",
    );
}

fn write_change_review(store: &mut MemoryStore, id: &str, implements: Option<ItemRef>) {
    let doc = Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "tester".to_string(),
            target: ReviewTarget::Change {
                head: "a".repeat(40),
                base: Some("b".repeat(40)),
            },
            state: ReviewState::Draft,
            verdict: None,
            created: rdm_kernel::Timestamp::now(),
            submitted: None,
            created_commit: None,
            implements,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments: Vec::new(),
        },
        body: "Summary.".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(store, "demo", id, &doc).unwrap();
}

#[test]
fn backlinks_emit_a_plans_implements_field_as_a_structural_reference() {
    let mut store = setup();
    seed_implements_chain(&mut store);
    let entries = backlinks_to_item(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "fix-login".to_string(),
        },
    )
    .unwrap();
    assert_eq!(
        entries,
        vec![BacklinkEntry {
            document: builtin_referring("plan", "plan-one".to_string(), None),
            reference: BacklinkRef::Field {
                field: "implements".into(),
                via: None
            },
        }]
    );
    // A frontmatter reference has no byte range, by construction.
    assert_eq!(entries[0].byte_range(), None);
}

#[test]
fn backlinks_follow_exactly_one_hop_from_an_item_to_its_change_reviews() {
    let mut store = setup();
    seed_implements_chain(&mut store);
    write_change_review(
        &mut store,
        "2026-07-01-1200-aaaa",
        Some(ItemRef::Plan {
            slug: "plan-one".to_string(),
        }),
    );
    // A second-level chain: a review implementing a plan that
    // implements... a plan. Never followed.
    support::write_plan(
        &mut store,
        "demo",
        "plan-two",
        "Plan two",
        ItemRef::Task {
            slug: "fix-login".to_string(),
        },
        Some(ItemRef::Plan {
            slug: "plan-one".to_string(),
        }),
        "Plan body.",
    );

    let entries = backlinks_to_item(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "fix-login".to_string(),
        },
    )
    .unwrap();
    let review_entries: Vec<_> = entries
        .iter()
        .filter(|e| e.document.doc().kind() == "review")
        .collect();
    assert_eq!(
        review_entries.len(),
        1,
        "expected exactly one review entry, got {review_entries:?}"
    );
    assert_eq!(
        review_entries[0].reference,
        BacklinkRef::Field {
            field: "implements".into(),
            via: Some(
                ItemRef::Plan {
                    slug: "plan-one".to_string()
                }
                .doc_ref()
            ),
        }
    );
}

#[test]
fn backlinks_to_a_plan_name_its_change_reviews_directly() {
    let mut store = setup();
    seed_implements_chain(&mut store);
    write_change_review(
        &mut store,
        "2026-07-01-1200-aaaa",
        Some(ItemRef::Plan {
            slug: "plan-one".to_string(),
        }),
    );
    let entries = backlinks_to_item(
        &store,
        "demo",
        &ItemRef::Plan {
            slug: "plan-one".to_string(),
        },
    )
    .unwrap();
    // Direct: `via` is None, because the review names the plan itself.
    assert_eq!(
        entries,
        vec![BacklinkEntry {
            document: builtin_referring("review", "2026-07-01-1200-aaaa".to_string(), None),
            reference: BacklinkRef::Field {
                field: "implements".into(),
                via: None
            },
        }]
    );
}

#[test]
fn backlinks_never_emit_the_same_review_twice_through_two_plans() {
    let mut store = setup();
    seed_implements_chain(&mut store);
    // A second plan implementing the SAME task; the review implements
    // only the first, so it must still appear exactly once.
    support::write_plan(
        &mut store,
        "demo",
        "plan-two",
        "Plan two",
        ItemRef::Task {
            slug: "fix-login".to_string(),
        },
        None,
        "Plan body.",
    );
    write_change_review(
        &mut store,
        "2026-07-01-1200-aaaa",
        Some(ItemRef::Plan {
            slug: "plan-one".to_string(),
        }),
    );
    let entries = backlinks_to_item(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "fix-login".to_string(),
        },
    )
    .unwrap();
    let reviews = entries
        .iter()
        .filter(|e| e.document.doc().kind() == "review")
        .count();
    assert_eq!(
        reviews, 1,
        "expected no duplicate review entries: {entries:?}"
    );
    // Deterministic across repeated calls.
    let again = backlinks_to_item(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "fix-login".to_string(),
        },
    )
    .unwrap();
    assert_eq!(entries, again);
}

#[test]
fn a_change_review_without_implements_contributes_no_backlink() {
    let mut store = setup();
    seed_implements_chain(&mut store);
    write_change_review(&mut store, "2026-07-01-1200-aaaa", None);
    let entries = backlinks_to_item(
        &store,
        "demo",
        &ItemRef::Plan {
            slug: "plan-one".to_string(),
        },
    )
    .unwrap();
    assert!(entries.is_empty(), "{entries:?}");
}

#[test]
fn a_change_target_has_no_plan_repo_document() {
    let target = rdm_core::model::ReviewTarget::Change {
        head: "a".repeat(40),
        base: None,
    };
    assert!(matches!(
        target.document().unwrap_err(),
        CoreError::ChangeTargetHasNoDocument(_)
    ));
}

#[test]
fn a_doc_ref_of_an_unregistered_kind_resolves_broken() {
    let store = setup();
    let target = DocRef::new("change", "a".repeat(40));
    assert!(matches!(
        resolve_item_link(&store, "demo", &target).unwrap(),
        Resolved::Broken { .. }
    ));
    assert!(matches!(
        item_ref_path(&store, "demo", &target).unwrap_err(),
        rdm_ext_links::Error::UnregisteredKind(label) if label == target.label()
    ));
}

// --- commit links: rdm:src@<sha> ---

fn project_with_source(repo: Option<&str>) -> Project {
    Project {
        name: "demo".to_string(),
        title: "Demo".to_string(),
        source: repo.map(|repo| Source {
            repo: repo.to_string(),
            default_branch: None,
        }),
    }
}

#[test]
fn resolve_link_commit_with_source_builds_commit_url() {
    for repo in [
        "https://github.com/org/repo",
        "https://github.com/org/repo/",
    ] {
        let resolved = resolve_commit_link(&project_with_source(Some(repo)), "a1b2c3d").unwrap();
        assert_eq!(
            resolved,
            Resolved::Commit {
                rev: "a1b2c3d".to_string(),
                web_url: Some("https://github.com/org/repo/commit/a1b2c3d".to_string()),
            }
        );
    }
}

#[test]
fn resolve_link_commit_without_source_has_no_web_url() {
    let store = setup();
    let link = Link::Commit {
        rev: "a1b2c3d".to_string(),
    };
    let resolved = resolve_link(&store, "demo", None, &link).unwrap();
    assert_eq!(
        resolved,
        Resolved::Commit {
            rev: "a1b2c3d".to_string(),
            web_url: None,
        }
    );
    assert_eq!(
        resolve_commit_link(&project_with_source(None), "a1b2c3d").unwrap(),
        resolved
    );
}

#[test]
fn resolve_link_commit_ignores_containing_commit() {
    let store = setup();
    let link = Link::Commit {
        rev: "a1b2c3d".to_string(),
    };
    let resolved = resolve_link(&store, "demo", Some("fffffff"), &link).unwrap();
    assert_eq!(
        resolved,
        Resolved::Commit {
            rev: "a1b2c3d".to_string(),
            web_url: None,
        }
    );
}

#[test]
fn check_document_collects_commit_links_separately() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "has-commit",
            title: "Has commit",
            priority: Priority::Medium,
            tags: None,
            body: Some("Landed in [landed](rdm:src@a1b2c3d)."),
            close_reason: None,
        },
    )
    .unwrap();
    let report = check_document(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "has-commit".to_string(),
        },
    )
    .unwrap();
    assert_eq!(report.commit_links.len(), 1);
    let finding = &report.commit_links[0];
    assert_eq!(finding.uri, "rdm:src@a1b2c3d");
    assert_eq!(finding.rev, "a1b2c3d");
    assert_eq!(
        finding.document,
        builtin_referring("task", "has-commit".to_string(), None)
    );
    assert!(report.code_links.is_empty());
    assert!(report.dangling.is_empty());
    assert!(report.diagnostics.is_empty());
    assert!(report.unresolved_commits.is_empty());
    assert_eq!(report.links_checked, 1);
    assert!(
        matches!(finding.reference, BacklinkRef::Body { ref byte_range } if byte_range.start < byte_range.end),
        "{:?}",
        finding.reference
    );
}

// --- a review's structural commit references: link check + backlinks ---

const HEAD_SHA: &str = "aaaaaaa1aaaaaaa1aaaaaaa1aaaaaaa1aaaaaaa1";
const BASE_SHA: &str = "bbbbbbb2bbbbbbb2bbbbbbb2bbbbbbb2bbbbbbb2";
const FIX_SHA: &str = "ccccccc3ccccccc3ccccccc3ccccccc3ccccccc3";

fn comment(id: u32, applied_commit: Option<&str>, body: &str) -> ReviewComment {
    ReviewComment {
        anchor_state: None,
        intended_path: None,
        document: None,
        gating: false,
        id,
        doc: None,
        status: if applied_commit.is_some() {
            ReviewCommentStatus::Addressed
        } else {
            ReviewCommentStatus::Open
        },
        applied_commit: applied_commit.map(str::to_string),
        applied_commit_repo: None,
        anchor: None,
        body: body.to_string(),
        reply: None,
    }
}

fn write_review_with(
    store: &mut MemoryStore,
    id: &str,
    target: ReviewTarget,
    comments: Vec<ReviewComment>,
) {
    let doc = Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "tester".to_string(),
            target,
            state: ReviewState::Submitted,
            verdict: None,
            created: "2026-07-01T14:30:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments,
        },
        body: "Summary.".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(store, "demo", id, &doc).unwrap();
}

/// A change review with head, base, an open comment and an addressed
/// one, plus a task review whose addressed comment carries a plan-repo
/// SHA equal to the change review's fix commit.
fn seed_commit_reviews(store: &mut MemoryStore) {
    write_review_with(
        store,
        "2026-07-01-1430-chng",
        ReviewTarget::Change {
            head: HEAD_SHA.to_string(),
            base: Some(BASE_SHA.to_string()),
        },
        vec![
            comment(1, None, "Open."),
            comment(2, Some(FIX_SHA), "Fixed."),
        ],
    );
    seed_task(
        store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    write_review_with(
        store,
        "2026-07-01-1431-task",
        ReviewTarget::Item(ItemRef::Task {
            slug: "fix-login".to_string(),
        }),
        vec![comment(1, Some(FIX_SHA), "Plan-repo fix.")],
    );
}

fn field_ref(field: &'static str) -> BacklinkRef {
    BacklinkRef::Field {
        field: field.into(),
        via: None,
    }
}

fn review_doc(id: &str, comment: Option<u32>) -> ReferringDoc {
    builtin_referring("review", id.to_string(), comment)
}

#[test]
fn check_project_collects_change_review_commit_refs_as_field_findings() {
    let mut store = setup();
    seed_commit_reviews(&mut store);
    let report = check_project(&store, "demo").unwrap();
    let found: Vec<(ReferringDoc, BacklinkRef, String, String)> = report
        .commit_links
        .iter()
        .map(|f| {
            (
                f.document.clone(),
                f.reference.clone(),
                f.uri.clone(),
                f.rev.clone(),
            )
        })
        .collect();
    let id = "2026-07-01-1430-chng";
    assert_eq!(
        found,
        vec![
            (
                review_doc(id, None),
                field_ref("head"),
                format!("rdm:src@{HEAD_SHA}"),
                HEAD_SHA.to_string()
            ),
            (
                review_doc(id, None),
                field_ref("base"),
                format!("rdm:src@{BASE_SHA}"),
                BASE_SHA.to_string()
            ),
            (
                review_doc(id, Some(2)),
                field_ref("applied_commit"),
                format!("rdm:src@{FIX_SHA}"),
                FIX_SHA.to_string()
            ),
        ]
    );
    // No body links anywhere: every checked link is a structural ref.
    assert_eq!(report.links_checked, 3);
    assert!(report.dangling.is_empty());
    assert!(report.diagnostics.is_empty());
}

#[test]
fn check_project_ignores_plan_document_review_applied_commit() {
    let mut store = setup();
    seed_commit_reviews(&mut store);
    let report = check_project(&store, "demo").unwrap();
    assert!(
        report
            .commit_links
            .iter()
            .all(|f| f.document.doc() != &DocRef::new("review", "2026-07-01-1431-task")),
        "{:?}",
        report.commit_links
    );
}

/// [`seed_commit_reviews`], with the task review's applied commit
/// re-recorded as a source-repository commit.
fn seed_commit_reviews_with_source_fix_on_task_review(store: &mut MemoryStore) {
    seed_commit_reviews(store);
    write_review_with(
        store,
        "2026-07-01-1431-task",
        ReviewTarget::Item(ItemRef::Task {
            slug: "fix-login".to_string(),
        }),
        vec![ReviewComment {
            applied_commit_repo: Some(rdm_ext_reviews::model::CommitRepo::Source),
            ..comment(1, Some(FIX_SHA), "Source fix.")
        }],
    );
}

#[test]
fn check_project_collects_a_source_applied_commit_on_a_plan_document_review() {
    let mut store = setup();
    seed_commit_reviews_with_source_fix_on_task_review(&mut store);
    let report = check_project(&store, "demo").unwrap();
    assert!(
        report.commit_links.iter().any(|f| {
            f.document == review_doc("2026-07-01-1431-task", Some(1))
                && f.reference == field_ref("applied_commit")
        }),
        "{:?}",
        report.commit_links
    );
}

#[test]
fn backlinks_commit_target_finds_a_source_applied_commit_on_a_plan_document_review() {
    let mut store = setup();
    seed_commit_reviews_with_source_fix_on_task_review(&mut store);
    let entries = backlinks(&store, "demo", &commit_target(FIX_SHA)).unwrap();
    assert!(
        entries.contains(&BacklinkEntry {
            document: review_doc("2026-07-01-1431-task", Some(1)),
            reference: field_ref("applied_commit"),
        }),
        "{entries:?}"
    );
}

fn commit_target(rev: &str) -> BacklinkTarget {
    BacklinkTarget::Commit {
        rev: rev.to_string(),
    }
}

#[test]
fn backlinks_commit_target_finds_change_review_head_base_and_applied_commit() {
    let mut store = setup();
    seed_commit_reviews(&mut store);
    let id = "2026-07-01-1430-chng";
    for (rev, doc, field) in [
        (HEAD_SHA, review_doc(id, None), "head"),
        (BASE_SHA, review_doc(id, None), "base"),
        (FIX_SHA, review_doc(id, Some(2)), "applied_commit"),
    ] {
        let entries = backlinks(&store, "demo", &commit_target(rev)).unwrap();
        assert_eq!(
            entries,
            vec![BacklinkEntry {
                document: doc,
                reference: field_ref(field),
            }],
            "for {field}"
        );
    }
}

#[test]
fn backlinks_commit_target_matches_abbreviations_case_insensitively() {
    let mut store = setup();
    seed_commit_reviews(&mut store);
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "abbrev",
            title: "Abbrev",
            priority: Priority::Medium,
            tags: None,
            body: Some("Landed in [fix](rdm:src@ccccccc3)."),
            close_reason: None,
        },
    )
    .unwrap();

    // A 7-char, upper-cased query matches the full stored head.
    let entries = backlinks(&store, "demo", &commit_target("AAAAAAA")).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].reference, field_ref("head"));

    // A full query matches an abbreviated body link and the stored SHA.
    let entries = backlinks(&store, "demo", &commit_target(FIX_SHA)).unwrap();
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(
        entries[0].document,
        builtin_referring("task", "abbrev".to_string(), None)
    );
    assert!(matches!(entries[0].reference, BacklinkRef::Body { .. }));
    assert_eq!(entries[1].reference, field_ref("applied_commit"));

    // A commit sharing no prefix matches nothing.
    let entries = backlinks(&store, "demo", &commit_target("ddddddd4")).unwrap();
    assert!(entries.is_empty(), "{entries:?}");
}

#[test]
fn backlinks_commit_target_finds_body_commit_links() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "landed",
            title: "Landed",
            priority: Priority::Medium,
            tags: None,
            body: Some("Landed in [c](rdm:src@a1b2c3d)."),
            close_reason: None,
        },
    )
    .unwrap();
    write_review_with(
        &mut store,
        "2026-07-01-1432-body",
        ReviewTarget::Item(ItemRef::Task {
            slug: "landed".to_string(),
        }),
        vec![comment(1, None, "See [c](rdm:src@a1b2c3d4).")],
    );
    let entries = backlinks(&store, "demo", &commit_target("a1b2c3d")).unwrap();
    let docs: Vec<&ReferringDoc> = entries.iter().map(|e| &e.document).collect();
    assert_eq!(
        docs,
        vec![
            &builtin_referring("task", "landed".to_string(), None),
            &review_doc("2026-07-01-1432-body", Some(1)),
        ]
    );
    assert!(
        entries
            .iter()
            .all(|e| matches!(e.reference, BacklinkRef::Body { .. }))
    );
}

#[test]
fn backlinks_commit_target_ignores_plan_document_review_applied_commit() {
    let mut store = setup();
    seed_commit_reviews(&mut store);
    let entries = backlinks(&store, "demo", &commit_target(FIX_SHA)).unwrap();
    assert!(
        entries
            .iter()
            .all(|e| e.document.doc() != &DocRef::new("review", "2026-07-01-1431-task")),
        "{entries:?}"
    );
}

#[test]
fn revs_match_is_prefix_and_case_insensitive() {
    assert!(revs_match("a1b2c3d", "A1B2C3D4E5"));
    assert!(revs_match("A1B2C3D4E5", "a1b2c3d"));
    assert!(!revs_match("a1b2c3e", "a1b2c3d4e5"));
}

#[test]
fn parse_backlink_target_accepts_commit_and_item_forms() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "x",
            title: "X",
            priority: Priority::Medium,
            tags: None,
            body: None,
            close_reason: None,
        },
    )
    .unwrap();
    for reference in ["rdm:src@a1b2c3d", "src@a1b2c3d"] {
        assert_eq!(
            parse_backlink_target(&store, "demo", reference).unwrap(),
            commit_target("a1b2c3d"),
            "{reference}"
        );
    }
    for reference in ["task/x", "rdm:task/x"] {
        assert_eq!(
            parse_backlink_target(&store, "demo", reference).unwrap(),
            BacklinkTarget::Item(
                ItemRef::Task {
                    slug: "x".to_string()
                }
                .doc_ref()
            ),
            "{reference}"
        );
    }
}

#[test]
fn parse_backlink_target_names_a_document_of_any_kind_but_not_one_part() {
    let store = setup();
    for reference in ["review/r1", "rdm:review/r1"] {
        assert_eq!(
            parse_backlink_target(&store, "demo", reference).unwrap(),
            BacklinkTarget::Item(DocRef::new("review", "r1")),
            "{reference}"
        );
    }
    for reference in ["review/r1#c1", "rdm:review/r1#c1", "review/r1#x"] {
        let err = parse_backlink_target(&store, "demo", reference).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!(
                "invalid backlinks target '{reference}': a target is a whole document — use review/r1, whose backlinks include the links to its parts"
            )
        );
    }
    // A kind nobody registers is still the caller's parser's to refuse.
    assert!(matches!(
        parse_backlink_target(&store, "demo", "widget/w").unwrap_err(),
        rdm_ext_links::Error::Core(CoreError::InvalidReviewTargetRef(_))
    ));
}

#[test]
fn parse_backlink_target_accepts_normalized_code_links() {
    let store = setup();
    assert_eq!(
        parse_backlink_target(&store, "demo", "rdm:src/src/lib.rs@main#L3-L4").unwrap(),
        BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: Some("main".to_string()),
            fragment: Some(CodeFragment::Lines(3, Some(4))),
        }
    );
    assert_eq!(
        parse_backlink_target(&store, "demo", "src/./src/lib.rs").unwrap(),
        BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: None,
            fragment: None,
        }
    );
    let heading = parse_backlink_target(&store, "demo", "src/./docs/guide.md@main#usage").unwrap();
    assert_eq!(
        heading,
        BacklinkTarget::Code {
            path: "docs/guide.md".to_string(),
            rev: Some("main".to_string()),
            fragment: Some(CodeFragment::Heading("usage".to_string())),
        }
    );
    assert_eq!(heading.label(), "src/docs/guide.md@main#usage");
}

#[test]
fn parse_backlink_target_rejects_unnormalizable_code_links_and_bad_commit_revs() {
    let store = setup();
    for reference in ["rdm:src/../x", "src/a.rs@"] {
        let err = parse_backlink_target(&store, "demo", reference).unwrap_err();
        assert!(
            matches!(&err, rdm_ext_links::Error::InvalidBacklinkTarget { reference: r, .. } if r == reference),
            "{reference}: {err:?}"
        );
    }
    let err = parse_backlink_target(&store, "demo", "src/a.rs@").unwrap_err();
    assert!(err.to_string().contains("empty revision"), "{err}");

    let err = parse_backlink_target(&store, "demo", "src@main").unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::InvalidBacklinkTarget { .. }),
        "{err:?}"
    );
    // Carries phase 1's rev hint.
    assert!(err.to_string().contains("git rev-parse"), "{err}");
}

// --- verify_source_links: link check's verification over the port ---

/// The code-link finding for `path` in `report`, by path and revision.
fn code_link<'a>(
    report: &'a LinkCheckReport,
    path: &str,
    rev: Option<&str>,
) -> &'a CodeLinkFinding {
    report
        .code_links
        .iter()
        .find(|l| l.path == path && l.rev.as_deref() == rev)
        .unwrap_or_else(|| panic!("no code link {path}@{rev:?}"))
}

fn missing(link: &CodeLinkFinding, rev: &str) -> MissingAtRevFinding {
    MissingAtRevFinding {
        document: link.document.clone(),
        byte_range: link.byte_range.clone(),
        path: link.path.clone(),
        rev: rev.to_string(),
    }
}

#[test]
fn verify_source_links_records_missing_paths_and_unresolved_commits() {
    let mut store = setup();
    let good = "1".repeat(40);
    let unknown = "2".repeat(40);
    let failing = "3".repeat(40);
    let body = format!(
        "[a](rdm:src/src/lib.rs@main) [b](rdm:src/src@main) \
         [c](rdm:src/vendor/lib@main) [d](rdm:src/gone.rs@main) \
         [e](rdm:src/src/lib.rs@gone-branch) \
         [f](rdm:src@{good}) [g](rdm:src@{unknown}) [h](rdm:src@{failing})"
    );
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "kinds",
            title: "Kinds",
            priority: Priority::Medium,
            tags: None,
            body: Some(&body),
            close_reason: None,
        },
    )
    .unwrap();
    let source = MemorySourceRepo::new()
        .with_rev("main", &good)
        .with_file("main", "src/lib.rs", "fn main() {}\n")
        .with_object_kind("main", "src", SourceObjectKind::Tree)
        .with_object_kind("main", "vendor/lib", SourceObjectKind::Gitlink)
        .with_failing_rev_parse(&failing);

    let mut report = check_project(&store, "demo").unwrap();
    assert!(report.missing_at_rev.is_empty());
    assert!(report.unresolved_commits.is_empty());
    verify_source_links(&source, "main", &mut report);

    assert_eq!(
        report.missing_at_rev,
        vec![
            missing(code_link(&report, "vendor/lib", Some("main")), "main"),
            missing(code_link(&report, "gone.rs", Some("main")), "main"),
        ],
        "a file and a directory are present, an unresolvable rev is skipped"
    );
    let unknown_link = report
        .commit_links
        .iter()
        .find(|l| l.rev == unknown)
        .unwrap()
        .clone();
    assert_eq!(
        report.unresolved_commits,
        vec![unknown_link],
        "a resolvable commit verifies and a failing lookup is skipped"
    );
}

#[test]
fn verify_source_links_uses_the_default_rev_only_for_unpinned_links() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "unpinned",
            title: "Unpinned",
            priority: Priority::Medium,
            tags: None,
            body: Some("[a](rdm:src/gone.rs) [b](rdm:src/gone.rs@main)"),
            close_reason: None,
        },
    )
    .unwrap();
    let source = MemorySourceRepo::new()
        .with_rev("main", &"1".repeat(40))
        .with_rev("topic", &"2".repeat(40))
        .with_file("main", "gone.rs", "gone\n");

    let mut report = check_project(&store, "demo").unwrap();
    verify_source_links(&source, "main", &mut report);
    assert!(
        report.missing_at_rev.is_empty(),
        "{:?}",
        report.missing_at_rev
    );

    let mut report = check_project(&store, "demo").unwrap();
    verify_source_links(&source, "topic", &mut report);
    assert_eq!(
        report.missing_at_rev,
        vec![missing(code_link(&report, "gone.rs", None), "topic")],
        "only the unpinned link is read at the default revision"
    );
}

#[test]
fn verify_source_links_looks_a_heading_up_at_the_links_revision() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "headings",
            title: "Headings",
            priority: Priority::Medium,
            tags: None,
            body: Some(
                "[a](rdm:src/docs/g.md#usage) [b](rdm:src/docs/g.md#usage-1) \
                 [c](rdm:src/docs/g.md#usage-2) [d](rdm:src/docs/g.md@old#usage-1) \
                 [e](rdm:src/docs/gone.md#usage) [f](rdm:src/docs/g.md@no-such-rev#nope) \
                 [g](rdm:src/docs/dir.md#usage) [h](rdm:src/vendor/sub.md#usage)",
            ),
            close_reason: None,
        },
    )
    .unwrap();
    let source = MemorySourceRepo::new()
        .with_file("main", "docs/g.md", "# Usage\n\n# Usage\n")
        .with_file("old", "docs/g.md", "# Usage\n")
        .with_object_kind("main", "docs/dir.md", SourceObjectKind::Tree)
        .with_object_kind("main", "vendor/sub.md", SourceObjectKind::Gitlink);

    let mut report = check_project(&store, "demo").unwrap();
    verify_source_links(&source, "main", &mut report);
    let missing_headings: Vec<(&str, &str, &str)> = report
        .missing_headings
        .iter()
        .map(|m| (m.path.as_str(), m.heading.as_str(), m.rev.as_str()))
        .collect();
    assert_eq!(
        missing_headings,
        [
            ("docs/g.md", "usage-2", "main"),
            ("docs/g.md", "usage-1", "old"),
            ("docs/dir.md", "usage", "main"),
        ],
        "a directory is there and has no heading; an unreadable revision proves nothing"
    );
    assert_eq!(
        report.missing_at_rev,
        [
            missing(code_link(&report, "docs/gone.md", None), "main"),
            missing(code_link(&report, "vendor/sub.md", None), "main"),
        ],
        "a missing file or a submodule is reported once, as a file"
    );
}

// --- reverse lookup from a code location: `code_annotations` ---
//
// The review comments anchored on a location are computed by the
// reviews extension and handed in as parts; its cases live in
// `rdm-ext-reviews/tests/code_annotations.rs`. Here the parts are
// stand-ins, to pin how they are merged with document links.

const H1: &str = "1111111111111111111111111111111111111111";
const LIB: &str = "src/lib.rs";

/// `src/lib.rs` at `H1`, which is `HEAD` and `main`.
fn code_source() -> MemorySourceRepo {
    MemorySourceRepo::new()
        .with_rev("main", H1)
        .with_file(H1, LIB, "fn main() {}\n")
        .with_head(H1)
}

fn code_target(path: &str, rev: Option<&str>, lines: Option<(u32, Option<u32>)>) -> BacklinkTarget {
    BacklinkTarget::Code {
        path: path.to_string(),
        rev: rev.map(str::to_string),
        fragment: lines.map(|(start, end)| CodeFragment::Lines(start, end)),
    }
}

/// A stand-in part: comment `part` of review `id`, at `level` on
/// `link`.
fn stand_in(id: &str, part: u32, link: Link, level: TargetLevel) -> PartAnnotation {
    PartAnnotation {
        document: DocRef::new("review", id),
        part,
        target: rdm_core::kind_links::CommentTarget {
            link,
            level,
            reason: Some(TargetReason::NotRecorded),
            unverified: true,
        },
    }
}

#[test]
fn code_annotations_labels_each_given_part_and_sorts_it_among_document_links() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "linking",
            title: "Linking",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [x](rdm:src/src/lib.rs#L10)."),
            close_reason: None,
        },
    )
    .unwrap();
    let range = Link::Code {
        path: LIB.to_string(),
        rev: Some(H1.to_string()),
        fragment: Some(CodeFragment::Lines(3, Some(4))),
    };
    let parts = vec![
        stand_in("r2", 1, range.clone(), TargetLevel::Range),
        stand_in("r1", 2, range.clone(), TargetLevel::Range),
    ];
    let entries = code_annotations(
        &store,
        &code_source(),
        "demo",
        &code_target(LIB, None, None),
        parts,
    )
    .unwrap();
    let summary: Vec<(String, bool)> = entries
        .iter()
        .map(|e| {
            (
                e.document.label(),
                matches!(e.reference, BacklinkRef::Anchor),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("task/linking".to_string(), false),
            ("review/r1#comment-2".to_string(), true),
            ("review/r2#comment-1".to_string(), true),
        ]
    );
    assert_eq!(entries[1].link, range);
    assert_eq!(entries[1].reason, Some(TargetReason::NotRecorded));
    assert!(entries[1].unverified);

    // A line query keeps a range part only where it overlaps.
    let parts = vec![stand_in("r1", 2, range.clone(), TargetLevel::Range)];
    let entries = code_annotations(
        &store,
        &code_source(),
        "demo",
        &code_target(LIB, None, Some((10, None))),
        parts,
    )
    .unwrap();
    let docs: Vec<String> = entries.iter().map(|e| e.document.label()).collect();
    assert_eq!(docs, ["task/linking"]);
}

#[test]
fn code_annotations_with_no_parts_and_no_links_checks_the_path() {
    let store = setup();
    let source = code_source();
    let entries = code_annotations(
        &store,
        &source,
        "demo",
        &code_target(LIB, None, None),
        Vec::new(),
    )
    .unwrap();
    assert!(entries.is_empty());
    let err = code_annotations(
        &store,
        &source,
        "demo",
        &code_target("src/nope.rs", None, None),
        Vec::new(),
    )
    .unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::SourcePathNotFound { .. }),
        "{err:?}"
    );
}

const H0: &str = "0000000000000000000000000000000000000000";
const GUIDE: &str = "docs/guide.md";

/// `docs/guide.md` at `H1`, which is `HEAD`, with `## Usage` on lines 3 to
/// 5; and at `H0`, with `# Usage` on lines 1 to 2 and nothing after it.
fn guide_source() -> MemorySourceRepo {
    let guide = "# Guide\nintro\n## Usage\nrun it\nand again\n## Other\nlast\n";
    MemorySourceRepo::new()
        .with_file(H1, GUIDE, guide)
        .with_file("HEAD", GUIDE, guide)
        .with_rev(H0, H0)
        .with_file(H0, GUIDE, "# Usage\nrun it\n")
        .with_head(H1)
}

/// The documents annotating `target` when one task per `links` entry, named
/// by its slug, links its URI, and `parts` annotate too.
fn annotating(
    source: &MemorySourceRepo,
    links: &[(&str, &str)],
    target: &str,
    parts: Vec<PartAnnotation>,
) -> Result<Vec<String>> {
    let mut store = setup();
    for (slug, uri) in links {
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug,
                title: slug,
                priority: Priority::Medium,
                tags: None,
                body: Some(&format!("See [it]({uri}).")),
                close_reason: None,
            },
        )
        .unwrap();
    }
    let target = parse_backlink_target(&store, "demo", target).unwrap();
    let mut documents: Vec<String> = code_annotations(&store, source, "demo", &target, parts)?
        .iter()
        .map(|entry| entry.document.label())
        .collect();
    documents.sort();
    Ok(documents)
}

#[test]
fn code_annotations_narrow_lines_and_headings_against_each_other() {
    let links = [
        ("whole", "rdm:src/docs/guide.md"),
        ("usage-line", "rdm:src/docs/guide.md#L4"),
        ("last-line", "rdm:src/docs/guide.md#L7"),
        ("usage", "rdm:src/docs/guide.md#usage"),
        ("other", "rdm:src/docs/guide.md#other"),
    ];
    let part = |number, lines| {
        let link = Link::Code {
            path: GUIDE.to_string(),
            rev: Some(H1.to_string()),
            fragment: Some(CodeFragment::Lines(lines, None)),
        };
        stand_in("r", number, link, TargetLevel::Range)
    };
    let found = |target: &str| {
        let parts = vec![part(1, 5), part(2, 7)];
        annotating(&guide_source(), &links, target, parts).unwrap()
    };
    assert_eq!(
        found("src/docs/guide.md"),
        [
            "review/r#comment-1",
            "review/r#comment-2",
            "task/last-line",
            "task/other",
            "task/usage",
            "task/usage-line",
            "task/whole",
        ]
    );
    assert_eq!(
        found("src/docs/guide.md#L4"),
        ["task/usage", "task/usage-line", "task/whole"]
    );
    assert_eq!(
        found("src/docs/guide.md#L5-L6"),
        [
            "review/r#comment-1",
            "task/other",
            "task/usage",
            "task/whole"
        ]
    );
    assert_eq!(
        found("src/docs/guide.md#usage"),
        [
            "review/r#comment-1",
            "task/usage",
            "task/usage-line",
            "task/whole",
        ]
    );
    // An outer heading holds the lines of every section in it, but it is not
    // those sections' heading.
    assert_eq!(
        found("src/docs/guide.md#guide"),
        [
            "review/r#comment-1",
            "review/r#comment-2",
            "task/last-line",
            "task/usage-line",
            "task/whole",
        ]
    );
}

#[test]
fn a_section_is_read_at_the_annotating_links_own_revision() {
    const NO_GUIDE: &str = "2222222222222222222222222222222222222222";
    let source = guide_source().with_rev(NO_GUIDE, NO_GUIDE);
    let at = |rev: &str, fragment: &str| format!("rdm:src/docs/guide.md@{rev}#{fragment}");
    let links = [
        ("old-line", at(H0, "L4")),
        ("old-first-line", at(H0, "L1")),
        ("old-usage", at(H0, "usage")),
        // `H0` has no such heading, so it has no lines to overlap.
        ("old-other", at(H0, "other")),
        // `NO_GUIDE` resolves and has no such file, so no section either.
        ("fileless-line", at(NO_GUIDE, "L4")),
        ("unreadable-line", at("no-such-rev", "L7")),
        ("unreadable-usage", at("no-such-rev", "usage")),
    ];
    let links: Vec<(&str, &str)> = links.iter().map(|(s, uri)| (*s, uri.as_str())).collect();
    let found = |target: &str| annotating(&source, &links, target, Vec::new()).unwrap();
    assert_eq!(
        found("src/docs/guide.md#usage"),
        [
            "task/old-first-line",
            "task/old-usage",
            "task/unreadable-line",
            "task/unreadable-usage",
        ]
    );
    assert_eq!(
        found("src/docs/guide.md#L4"),
        [
            "task/fileless-line",
            "task/old-line",
            "task/unreadable-usage"
        ],
        "two line ranges are compared without reading the file"
    );
}

#[test]
fn a_heading_annotation_has_the_heading_level_and_its_link() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "linking",
            title: "Linking",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [x](rdm:src/docs/guide.md#usage)."),
            close_reason: None,
        },
    )
    .unwrap();
    let target = code_target(GUIDE, None, None);
    let entries = code_annotations(&store, &guide_source(), "demo", &target, Vec::new()).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].level, TargetLevel::Heading);
    assert_eq!(entries[0].link.to_string(), "rdm:src/docs/guide.md#usage");
}

#[test]
fn an_unannotated_heading_must_exist_at_the_checked_revision() {
    let found = |target: &str| annotating(&guide_source(), &[], target, Vec::new());
    assert!(found("src/docs/guide.md#other").unwrap().is_empty());
    for (target, rev) in [
        ("src/docs/guide.md#nope".to_string(), H1),
        (format!("src/docs/guide.md@{H0}#other"), H0),
    ] {
        let err = found(&target).unwrap_err();
        let Error::SourceHeadingNotFound {
            path,
            heading,
            rev: at,
        } = &err
        else {
            panic!("{target}: {err:?}");
        };
        assert_eq!((path.as_str(), at.as_str()), (GUIDE, rev), "{heading}");
    }
    let err = found("src/docs/nope.md#other").unwrap_err();
    assert!(matches!(err, Error::SourcePathNotFound { .. }), "{err:?}");
}

#[test]
fn annotation_query_resolves_the_targets_revision() {
    let source = code_source();
    assert_eq!(
        annotation_query(
            &source,
            &BacklinkTarget::Commit {
                rev: H1.to_string()
            }
        )
        .unwrap(),
        AnnotationQuery::Commit {
            rev: H1.to_string()
        }
    );
    assert_eq!(
        annotation_query(&source, &code_target(LIB, Some("main"), Some((2, None)))).unwrap(),
        AnnotationQuery::Path {
            path: LIB.to_string(),
            pinned: Some(H1.to_string()),
        }
    );
    let err = annotation_query(
        &source,
        &BacklinkTarget::Commit {
            rev: "deadbeef".into(),
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::SourceRevisionNotFound { .. }),
        "{err:?}"
    );
}

#[test]
fn item_and_code_targets_are_refused_by_the_other_function() {
    let store = setup();
    let err = backlinks(&store, "demo", &code_target(LIB, None, None)).unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::InvalidBacklinkTarget { .. }),
        "{err:?}"
    );
    let item = BacklinkTarget::Item(
        ItemRef::Task {
            slug: "x".to_string(),
        }
        .doc_ref(),
    );
    let err = code_annotations(&store, &code_source(), "demo", &item, Vec::new()).unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::InvalidBacklinkTarget { .. }),
        "{err:?}"
    );
}

// --- `link check` / `check_project` / `check_document` ---

#[test]
fn check_document_clean_task_reports_zero_broken() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "clean",
            title: "Clean",
            priority: Priority::Medium,
            tags: None,
            body: Some("No links here."),
            close_reason: None,
        },
    )
    .unwrap();
    let report = check_document(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "clean".to_string(),
        },
    )
    .unwrap();
    assert!(report.dangling.is_empty());
    assert!(report.diagnostics.is_empty());
    assert!(report.code_links.is_empty());
    assert_eq!(report.links_checked, 0);
}

#[test]
fn check_document_finds_dangling_link_with_uri_and_target() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "has-dangling",
            title: "Has dangling",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [ghost](rdm:task/does-not-exist) for context."),
            close_reason: None,
        },
    )
    .unwrap();
    let target = ItemRef::Task {
        slug: "has-dangling".to_string(),
    };
    let report = check_document(&store, "demo", &target).unwrap();
    assert_eq!(report.dangling.len(), 1);
    let dangling = &report.dangling[0];
    assert_eq!(
        dangling.document,
        builtin_referring("task", "has-dangling".to_string(), None)
    );
    assert_eq!(dangling.uri, "rdm:task/does-not-exist");
    assert_eq!(dangling.target, "task/does-not-exist");
    assert_eq!(report.links_checked, 1);
}

#[test]
fn check_document_existing_target_is_not_dangling() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix login",
            priority: Priority::Medium,
            tags: None,
            body: Some("Body."),
            close_reason: None,
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "referrer",
            title: "Referrer",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [fix](rdm:task/fix-login)."),
            close_reason: None,
        },
    )
    .unwrap();
    let report = check_document(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "referrer".to_string(),
        },
    )
    .unwrap();
    assert!(report.dangling.is_empty());
    assert_eq!(report.links_checked, 1);
}

#[test]
fn check_document_roadmap_scope_does_not_fan_out_into_phases() {
    // A dangling link in a phase body must not surface when the check
    // is scoped to the roadmap itself — `--on roadmap/<slug>` checks
    // only the roadmap's own body.
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            body: Some("No links in the roadmap body."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("See [ghost](rdm:task/does-not-exist)."),
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    let report = check_document(
        &store,
        "demo",
        &ItemRef::Roadmap {
            roadmap: "auth".to_string(),
        },
    )
    .unwrap();
    assert!(report.dangling.is_empty());
    assert_eq!(report.links_checked, 0);
}

#[test]
fn check_document_numeric_phase_stem_resolves_and_reports_canonical_doc_ref() {
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("See [ghost](rdm:task/does-not-exist)."),
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    let report = check_document(
        &store,
        "demo",
        &ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        },
    )
    .unwrap();
    assert_eq!(report.dangling.len(), 1);
    assert_eq!(
        report.dangling[0].document,
        builtin_referring("phase", "auth/phase-1-design", None)
    );
}

#[test]
fn check_document_task_not_found_errors() {
    let store = setup();
    let err = check_document(
        &store,
        "demo",
        &ItemRef::Task {
            slug: "never-existed".to_string(),
        },
    )
    .unwrap_err();
    assert!(
        matches!(&err, rdm_ext_links::Error::Core(CoreError::DocumentNotFound(doc)) if doc == "task/never-existed"),
        "{err:?}"
    );
}

#[test]
fn check_project_aggregates_dangling_links_and_code_links_across_documents() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "a",
            title: "A",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [ghost](rdm:task/missing) and [src](rdm:src/a/b.rs@abc#L5)."),
            close_reason: None,
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "b",
            title: "B",
            priority: Priority::Medium,
            tags: None,
            body: Some("Also [ghost2](rdm:task/missing2)."),
            close_reason: None,
        },
    )
    .unwrap();

    let report = check_project(&store, "demo").unwrap();
    assert_eq!(report.dangling.len(), 2);
    assert_eq!(report.code_links.len(), 1);
    assert_eq!(report.code_links[0].path, "a/b.rs");
    assert_eq!(report.code_links[0].rev, Some("abc".to_string()));
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.links_checked, 3);
}

#[test]
fn check_project_collects_parse_diagnostics() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "bad-link",
            title: "Bad link",
            priority: Priority::Medium,
            tags: None,
            body: Some("A [bad](rdm:foo/bar) link."),
            close_reason: None,
        },
    )
    .unwrap();
    let report = check_project(&store, "demo").unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].diagnostic.uri, "rdm:foo/bar");
    assert!(report.dangling.is_empty());
}

#[test]
fn check_project_errors_project_not_found() {
    let store = setup();
    let err = check_project(&store, "no-such-project").unwrap_err();
    assert!(
        matches!(err, rdm_ext_links::Error::Core(CoreError::ProjectNotFound(name)) if name == "no-such-project")
    );
}

#[test]
fn load_document_body_resolves_numeric_phase_stem() {
    let mut store = setup();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("Phase body."),
            tags: None,
            ..Default::default()
        },
    )
    .unwrap();
    let (doc_ref, body, _commit) = load_document_body(
        &store,
        "demo",
        &ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        },
    )
    .unwrap();
    assert_eq!(
        doc_ref,
        builtin_referring("phase", "auth/phase-1-design", None)
    );
    assert_eq!(body.trim(), "Phase body.");
}

// --- canonical item references ---

#[test]
fn a_legacy_phase_reference_folds_to_the_bare_stem() {
    use rdm_core::model::{ReviewTarget, parse_review_target_ref};
    use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_bare_phase, seed_roadmap};
    let mut store = rdm_kernel::store::MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: "p",
            slug: "r",
            title: "R",
            ..Default::default()
        },
    )
    .unwrap();
    seed_bare_phase(
        &mut store,
        SeedPhase {
            project: "p",
            roadmap: "r",
            slug: "foo",
            title: "Foo",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let phase = |stem: &str| ItemRef::Phase {
        roadmap: "r".to_string(),
        stem: stem.to_string(),
    };
    assert_eq!(
        rdm_core::item_ref::canonical_item_ref(kinds(), &store, "p", &phase("phase-1-foo"))
            .unwrap(),
        phase("foo")
    );
    assert_eq!(
        parse_review_target_ref(kinds(), &store, "p", "phase/r/phase-1-foo").unwrap(),
        ReviewTarget::Item(phase("foo"))
    );
}
