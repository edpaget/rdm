use chrono::NaiveDate;
use rdm_core::config::Config;
use rdm_core::document::Document;
use rdm_core::error::Error;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::*;
use rdm_core::store::{MemoryStore, Store};

fn make_store() -> MemoryStore {
    MemoryStore::new()
}

/// A path an old `rdm index` (now removed) used to write, spelled here rather
/// than built by a `paths::` helper since rdm has no generated-path builders.
/// Used only to assert that nothing writes it any more.
fn index_md() -> rdm_core::store::RelPath {
    rdm_core::store::RelPath::new("INDEX.md").unwrap()
}

// -- Write + Load round-trip tests --

#[test]
fn write_and_load_roadmap() {
    let mut store = make_store();
    let doc = Document {
        frontmatter: Roadmap {
            project: "fbm".to_string(),
            roadmap: "two-way-players".to_string(),
            title: "Two-Way Player Identity".to_string(),
            phases: vec![
                "phase-1-core-valuation".to_string(),
                "phase-2-keeper-service".to_string(),
            ],
            dependencies: Some(vec!["keeper-surplus-value".to_string()]),
            priority: None,
            tags: None,
        },
        body: "Summary here.\n".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_roadmap(&mut store, "fbm", "two-way-players", &doc).unwrap();
    let loaded = rdm_core::io::load_roadmap(&store, "fbm", "two-way-players").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn write_and_load_phase() {
    let mut store = make_store();
    let doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: "Core valuation layer".to_string(),
            status: PhaseStatus::Done,
            tags: None,
            completed: Some(NaiveDate::from_ymd_opt(2026, 3, 13).unwrap()),
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: None,
            model: None,
            blocked_reason: None,
            gate_override: None,
        },
        body: "## Steps\n\n1. Do things.\n".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_phase(
        &mut store,
        "fbm",
        "two-way-players",
        "phase-1-core-valuation",
        &doc,
    )
    .unwrap();
    let loaded =
        rdm_core::io::load_phase(&store, "fbm", "two-way-players", "phase-1-core-valuation")
            .unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn write_and_load_task() {
    let mut store = make_store();
    let doc = Document {
        frontmatter: Task {
            project: "fbm".to_string(),
            title: "Fix barrel column".to_string(),
            status: TaskStatus::Open,
            priority: Priority::High,
            created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
            tags: Some(vec!["data".to_string()]),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Details.\n".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(&mut store, "fbm", "fix-barrel-nulls", &doc).unwrap();
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-barrel-nulls").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, doc.body);
}

#[test]
fn load_project_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();
    let doc = rdm_core::io::load_project(&store, "fbm").unwrap();
    assert_eq!(doc.frontmatter.name, "fbm");
    assert_eq!(doc.frontmatter.title, "Fantasy Baseball Manager");
}

#[test]
fn load_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::io::load_project(&store, "nonexistent");
    assert!(matches!(result, Err(Error::ProjectNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn load_roadmap_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_roadmap(&store, "fbm", "nonexistent");
    assert!(matches!(result, Err(Error::RoadmapNotFound(ref s)) if s == "nonexistent"));
}

#[test]
fn load_task_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_task(&store, "fbm", "does-not-exist");
    assert!(matches!(result, Err(Error::TaskNotFound(ref s)) if s == "does-not-exist"));
}

// -- Init tests --

#[test]
fn init_creates_structure() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();

    assert!(store.exists(&rdm_core::paths::config_path()));
    assert!(
        !store.exists(&index_md()),
        "init must not seed a generated INDEX.md — nothing maintains it"
    );

    // Config should be parseable
    let toml_str = store.read(&rdm_core::paths::config_path()).unwrap();
    Config::from_toml(&toml_str).unwrap();
}

#[test]
fn load_config_after_init() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let config = rdm_core::io::load_config(&store).unwrap();
    assert_eq!(config.default_project, None);
}

#[test]
fn load_config_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_config(&store);
    assert!(matches!(result, Err(Error::ConfigNotFound)));
}

#[test]
fn init_already_initialized() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::ops::init::init(&mut store);
    assert!(matches!(result, Err(Error::AlreadyInitialized)));
}

// -- Project tests --

#[test]
fn create_project_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();

    // Verify project file exists by loading it
    let doc = rdm_core::io::load_project(&store, "fbm").unwrap();
    assert_eq!(doc.frontmatter.name, "fbm");
}

#[test]
fn create_project_duplicate() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();
    let result = rdm_core::ops::project::create_project(&mut store, "fbm", "Duplicate");
    assert!(matches!(result, Err(Error::DuplicateSlug(ref s)) if s == "fbm"));
}

#[test]
fn list_projects_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    assert_eq!(
        rdm_core::ops::project::list_projects(&store).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn list_projects_sorted() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "zzz", "Last").unwrap();
    rdm_core::ops::project::create_project(&mut store, "aaa", "First").unwrap();
    rdm_core::ops::project::create_project(&mut store, "mmm", "Middle").unwrap();
    let projects = rdm_core::ops::project::list_projects(&store).unwrap();
    assert_eq!(projects, vec!["aaa", "mmm", "zzz"]);
}

// -- Task tests --

fn setup_with_project() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    store
}

#[test]
fn list_tasks_empty() {
    let store = setup_with_project();
    let tasks = rdm_core::io::list_tasks(&store, "fbm").unwrap();
    assert!(tasks.is_empty());
}

#[test]
fn list_tasks_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::io::list_tasks(&store, "nonexistent");
    assert!(matches!(result, Err(Error::ProjectNotFound(_))));
}

// -- Review model write/load tests --

fn sample_review_doc(id: &str) -> Document<Review> {
    use chrono::TimeZone;
    Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }),
            state: ReviewState::Submitted,
            verdict: Some(Verdict::RequestChanges),
            created: chrono::Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
            submitted: Some(chrono::Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
            created_commit: Some("a1b2c3d".to_string()),
            comments: vec![ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                id: 1,
                doc: None,
                status: ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: Some(Anchor::TextQuote {
                    quote: "## Acceptance Criteria".to_string(),
                    prefix: "right?\n\n".to_string(),
                    suffix: "\n\n- [ ] Criterion".to_string(),
                }),
                body: "Tighten this section.".to_string(),
                reply: None,
            }],
            implements: None,
            change_branch: None,
            follows: None,
        },
        body: "Overall review summary.".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    }
}

#[test]
fn write_and_load_review() {
    let mut store = setup_with_project();
    let doc = sample_review_doc("2026-07-01-1430-a1b2");
    rdm_core::io::write_review(&mut store, "fbm", "2026-07-01-1430-a1b2", &doc).unwrap();
    let loaded = rdm_core::io::load_review(&store, "fbm", "2026-07-01-1430-a1b2").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
    assert_eq!(loaded.body, "Overall review summary.\n");
}

#[test]
fn list_reviews_returns_sorted() {
    let mut store = setup_with_project();
    for id in [
        "2026-07-01-1430-zz99",
        "2026-06-30-0900-aa11",
        "2026-07-01-0800-mm55",
    ] {
        let doc = sample_review_doc(id);
        rdm_core::io::write_review(&mut store, "fbm", id, &doc).unwrap();
    }
    let reviews = rdm_core::io::list_reviews(&store, "fbm").unwrap();
    assert_eq!(reviews.len(), 3);
    assert_eq!(reviews[0].0, "2026-06-30-0900-aa11");
    assert_eq!(reviews[1].0, "2026-07-01-0800-mm55");
    assert_eq!(reviews[2].0, "2026-07-01-1430-zz99");
    assert_eq!(reviews[0].1.frontmatter.id, "2026-06-30-0900-aa11");
}

// -- Pin: review targets and plan references read and render byte for byte
// as they did before review targets got their own type --

#[test]
fn review_and_plan_reference_frontmatter_renders_back_byte_for_byte() {
    let head = "a".repeat(40);
    let base = "b".repeat(40);
    let change = format!("change/{head}");
    let review = |target: &str, extra: &str, comments: &str| {
        format!(
            "---\nid: 2026-12-11-1200-abcd\nauthor: tester\ntarget:\n{target}state: draft\ncreated: 2026-12-11T12:00:00Z\n{extra}comments:{comments}---\n\nSummary.\n"
        )
    };
    let cases = [
        (
            review("  kind: roadmap\n  roadmap: auth\n", "", " []\n"),
            "roadmap/auth",
        ),
        (
            review(
                "  kind: phase\n  roadmap: auth\n  stem: phase-1-design\n",
                "",
                " []\n",
            ),
            "phase/auth/phase-1-design",
        ),
        (review("  kind: task\n  slug: t\n", "", " []\n"), "task/t"),
        (review("  kind: plan\n  slug: p\n", "", " []\n"), "plan/p"),
        (
            review(
                &format!("  kind: change\n  head: {head}\n  base: {base}\n"),
                "",
                " []\n",
            ),
            change.as_str(),
        ),
        (
            review(&format!("  kind: change\n  head: {head}\n"), "", " []\n"),
            change.as_str(),
        ),
    ];
    for (text, label) in cases {
        let doc = Document::<Review>::parse(&text).unwrap();
        assert_eq!(doc.frontmatter.target.label(), label);
        assert!(doc.frontmatter.implements.is_none());
        assert_eq!(doc.render().unwrap(), text, "{label}");
    }

    // A change review whose `implements` and comment `document` are spelled
    // bare and as a link: both read as plan `p`, and render as links.
    let target = format!("  kind: change\n  head: {head}\n  base: {base}\n");
    let comment = |document: &str| {
        format!(
            "\n- id: 1\n  status: open\n  anchor_state: whole-document\n  document: {document}\n  body: About the plan.\n"
        )
    };
    let bare = review(&target, "implements: plan/p\n", &comment("plan/p"));
    let canonical = review(&target, "implements: rdm:plan/p\n", &comment("rdm:plan/p"));
    for text in [&bare, &canonical] {
        let doc = Document::<Review>::parse(text).unwrap();
        assert_eq!(
            doc.frontmatter.implements.as_ref().map(|i| i.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(
            doc.frontmatter.comments[0]
                .document
                .as_ref()
                .map(|d| d.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(doc.render().unwrap(), canonical);
    }

    // A plan's `implements` and `supersedes`, spelled bare and as links.
    let plan = |implements: &str, supersedes: &str| {
        format!(
            "---\nproject: demo\nplan: p2\ntitle: P2\nimplements: {implements}\nsupersedes: {supersedes}\nstatus: draft\ncreated: 2026-12-11\nupdated: 2026-12-11\n---\n\nPlan.\n"
        )
    };
    let canonical = plan("rdm:phase/auth/phase-2-build", "rdm:plan/p");
    for text in [&plan("phase/auth/phase-2-build", "plan/p"), &canonical] {
        let doc = Document::<Plan>::parse(text).unwrap();
        assert_eq!(
            doc.frontmatter.implements.label(),
            "phase/auth/phase-2-build"
        );
        assert_eq!(
            doc.frontmatter.supersedes.as_ref().map(|s| s.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(doc.render().unwrap(), canonical);
    }
}

#[test]
fn references_that_name_no_item_are_refused_in_plan_and_review_frontmatter() {
    let head = "a".repeat(40);
    let plan = |implements: &str, supersedes: &str| {
        format!(
            "---\nproject: demo\nplan: p2\ntitle: P2\nimplements: {implements}\nsupersedes: {supersedes}\nstatus: draft\ncreated: 2026-12-11\nupdated: 2026-12-11\n---\n\nPlan.\n"
        )
    };
    let review = |implements: &str, document: &str| {
        format!(
            "---\nid: 2026-12-11-1200-abcd\nauthor: tester\ntarget:\n  kind: change\n  head: {head}\nstate: draft\ncreated: 2026-12-11T12:00:00Z\nimplements: {implements}\ncomments:\n- id: 1\n  status: open\n  anchor_state: whole-document\n  document: {document}\n  body: About the plan.\n---\n\nSummary.\n"
        )
    };
    let not_an_item = |raw: &str, kind: &str| {
        format!(
            "'{raw}' is a {kind} reference; expected an item reference like rdm:phase/<roadmap>/<stem>, rdm:task/<slug>, or rdm:plan/<slug>"
        )
    };
    let unknown = |kind: &str, uri: &str| {
        format!(
            "unknown link kind '{kind}' in '{uri}' — expected roadmap, phase, task, plan, review, or src"
        )
    };
    let problem = |err: Error| match err {
        Error::FrontmatterParse(e) => e.problem().to_string(),
        other => panic!("expected a frontmatter parse error, got {other:?}"),
    };
    for (raw, expected) in [
        ("rdm:review/r1", not_an_item("rdm:review/r1", "review")),
        ("review/r1", not_an_item("review/r1", "review")),
        // One comment of a review is no more an item than the review is; a
        // reference that names no comment, or no review, is malformed.
        ("rdm:review/r1#c1", not_an_item("rdm:review/r1#c1", "review")),
        (
            "rdm:review/r1#x",
            "invalid fragment '#x' in 'rdm:review/r1#x' — expected #c<n>, with <n> a number from 1, or no fragment".to_string(),
        ),
        (
            "rdm:review/",
            "invalid item reference in 'rdm:review/': expected review/<review>".to_string(),
        ),
        // A kind core does not declare is unknown to it, whether nothing
        // declares it (a typing mistake) or an extension does (`run`).
        ("my-slug", unknown("my-slug", "rdm:my-slug")),
        ("tasks/foo", unknown("tasks", "rdm:tasks/foo")),
        ("rdm:widget/x", unknown("widget", "rdm:widget/x")),
        ("rdm:run/x", unknown("run", "rdm:run/x")),
        ("run/x", unknown("run", "rdm:run/x")),
    ] {
        for (field, text) in [
            ("plan implements", plan(raw, "plan/p")),
            ("plan supersedes", plan("task/t", raw)),
        ] {
            let err = Document::<Plan>::parse(&text).unwrap_err();
            assert_eq!(problem(err), expected, "{field}: {raw}");
        }
        for (field, text) in [
            ("review implements", review(raw, "plan/p")),
            ("comment document", review("plan/p", raw)),
        ] {
            let err = Document::<Review>::parse(&text).unwrap_err();
            assert_eq!(problem(err), expected, "{field}: {raw}");
        }
    }
}
