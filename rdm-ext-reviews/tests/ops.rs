//! The review operations, the needs-review queue and blocked phases,
//! against an in-memory plan repo. These cases moved here, with their
//! names, from `rdm-core/tests/ops.rs` when review logic left `rdm-core`;
//! their fixtures are copied, not shared.

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::*;
use rdm_ext_reviews::Error;
use rdm_ext_reviews::model::*;
use rdm_ext_reviews::ops::{
    AddComment, AnchorUpdate, CreateReview, DocUpdate, ReviewTransition, UpdateComment,
};
use rdm_extkit::test_support::StoreItems;
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, edit_phase, seed_phase, seed_roadmap, set_phase_status,
};
use rdm_extkit::test_support::seed::{SeedTask, seed_task, set_task_status};
use rdm_kernel::store::{MemoryStore, Store, VersionedStore};

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

fn setup_with_roadmap() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: "fbm",
            slug: "two-way",
            title: "Two-Way Players",
            ..Default::default()
        },
    )
    .unwrap();
    store
}

fn setup_with_project() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    store
}

#[test]
fn blocked_phases_lists_only_parked_phases_with_reasons() {
    let mut store = setup_with_roadmap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "service",
            title: "Service",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();

    // Block phase 1 with a reason; leave phase 2 not-started.
    set_phase_status(
        &mut store,
        kinds(),
        "fbm",
        "two-way",
        "phase-1-core",
        "blocked",
    )
    .unwrap();
    edit_phase(
        &mut store,
        kinds(),
        "fbm",
        "two-way",
        "phase-1-core",
        &[(
            "blocked_reason",
            Some(serde_json::json!("needs an external credential")),
        )],
        None,
    )
    .unwrap();

    let blocked = rdm_ext_reviews::pending::blocked_phases(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        "fbm",
    )
    .unwrap();
    assert_eq!(blocked.len(), 1, "only the blocked phase should be listed");
    assert_eq!(blocked[0].identifier, "two-way/phase-1-core");
    assert_eq!(
        blocked[0].reason.as_deref(),
        Some("needs an external credential")
    );
}

// -- Review tests --

#[test]
fn pending_review_items_lists_phases_and_tasks_in_needs_review() {
    let mut store = setup_with_roadmap();
    // Two phases: one needs-review (stamped), one in-progress (excluded).
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "svc",
            title: "Service",
            ..Default::default()
        },
    )
    .unwrap();
    edit_phase(
        &mut store,
        kinds(),
        "fbm",
        "two-way",
        "phase-1-core",
        &[
            ("status", Some(serde_json::json!("needs-review"))),
            ("review_sha", Some(serde_json::json!("sha-phase"))),
            ("review_branch", Some(serde_json::json!("branch-phase"))),
        ],
        None,
    )
    .unwrap();

    // Two tasks: one needs-review (unstamped), one open (excluded).
    seed_task(
        &mut store,
        SeedTask {
            project: "fbm",
            slug: "t1",
            title: "T1",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "fbm",
            slug: "t2",
            title: "T2",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    set_task_status(&mut store, kinds(), "fbm", "t1", "needs-review").unwrap();

    let items = rdm_ext_reviews::pending::pending_review_items(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        "fbm",
    )
    .unwrap();
    assert_eq!(items.len(), 2);

    let phase = items
        .iter()
        .find(|i| i.kind == rdm_ext_reviews::pending::PendingReviewKind::Phase)
        .unwrap();
    assert_eq!(phase.identifier, "two-way/phase-1-core");
    assert_eq!(phase.review_sha, Some("sha-phase".to_string()));
    assert_eq!(phase.review_branch, Some("branch-phase".to_string()));

    let task = items
        .iter()
        .find(|i| i.kind == rdm_ext_reviews::pending::PendingReviewKind::Task)
        .unwrap();
    assert_eq!(task.identifier, "t1");
    assert_eq!(task.review_sha, None);
    assert_eq!(task.review_branch, None);
}

// -- Review operations (rdm_ext_reviews::ops) --

fn add_task_fix_login(store: &mut MemoryStore) {
    seed_task(
        store,
        SeedTask {
            project: "fbm",
            slug: "fix-login",
            title: "Fix login",
            ..Default::default()
        },
    )
    .unwrap();
}

fn add_roadmap_alpha_with_phase(store: &mut MemoryStore) {
    seed_roadmap(
        store,
        SeedRoadmap {
            project: "fbm",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    seed_phase(
        store,
        SeedPhase {
            project: "fbm",
            roadmap: "alpha",
            slug: "core",
            title: "Core",
            ..Default::default()
        },
    )
    .unwrap();
}

fn task_review_target() -> ReviewTarget {
    ReviewTarget::Item(ItemRef::Task {
        slug: "fix-login".to_string(),
    })
}

#[test]
fn create_review_records_the_guidance_it_is_given_on_any_target() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    for target in [
        task_review_target(),
        ReviewTarget::Change {
            head: "b".repeat(40),
            base: Some("a".repeat(40)),
        },
    ] {
        for guidance in [
            None,
            Some(ReviewGuidance {
                revision: "a".repeat(40),
                documents: vec!["docs/guidance/testing.md".to_string()],
            }),
        ] {
            let doc = rdm_ext_reviews::ops::create_review(
                &mut StoreItems::new(&mut store, kinds()),
                CreateReview {
                    project: "fbm",
                    author: "ed",
                    target: target.clone(),
                    body: None,
                    implements: None,
                    change_branch: None,
                    follows: None,
                    rechecked: &[],
                    guidance: guidance.clone(),
                },
            )
            .unwrap();
            let loaded =
                rdm_ext_reviews::ops::get_review(&store, "fbm", &doc.frontmatter.id).unwrap();
            assert_eq!(loaded.frontmatter.guidance, guidance, "{target:?}");
        }
    }
}

/// Creates a draft review of the `fix-login` task with a summary body,
/// returning its id.
fn draft_task_review(store: &mut MemoryStore) -> String {
    rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: task_review_target(),
            body: Some("Summary."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap()
    .frontmatter
    .id
}

/// Adds one plain open comment to a draft review, returning its comment id.
fn add_plain_comment(store: &mut MemoryStore, review_id: &str, body: &str) -> u32 {
    rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        AddComment {
            project: "fbm",
            review_id,
            body,
            doc: None,
            anchor: None,
            ..Default::default()
        },
    )
    .unwrap()
    .frontmatter
    .comments
    .last()
    .unwrap()
    .id
}

#[test]
fn create_review_stamps_draft_state_and_created_commit() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    store.commit().unwrap();
    let head = store.head_sha().unwrap();

    let doc = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: task_review_target(),
            body: Some("Looks solid overall."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();

    assert_eq!(doc.frontmatter.state, ReviewState::Draft);
    assert_eq!(doc.frontmatter.verdict, None);
    assert_eq!(doc.frontmatter.submitted, None);
    assert_eq!(doc.frontmatter.author, "ed");
    assert_eq!(doc.frontmatter.created_commit, Some(head));
    assert!(doc.frontmatter.comments.is_empty());
    // The file round-trips under its generated id.
    let loaded = rdm_ext_reviews::ops::get_review(&store, "fbm", &doc.frontmatter.id).unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

#[test]
fn create_review_created_commit_reflects_head_before_pending_writes() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    store.commit().unwrap();
    let head_at_creation = store.head_sha().unwrap();

    // No commit after create_review: writes are never auto-committed, so the
    // review write is still staged. The stamp must be the HEAD the reviewer
    // saw.
    let id = draft_task_review(&mut store);
    let doc = rdm_ext_reviews::ops::get_review(&store, "fbm", &id).unwrap();
    assert_eq!(
        doc.frontmatter.created_commit,
        Some(head_at_creation.clone())
    );

    // Committing later advances HEAD but never rewrites the stamp.
    store.commit().unwrap();
    assert_ne!(store.head_sha().unwrap(), head_at_creation);
    let reloaded = rdm_ext_reviews::ops::get_review(&store, "fbm", &id).unwrap();
    assert_eq!(reloaded.frontmatter.created_commit, Some(head_at_creation));
}

#[test]
fn create_review_target_missing_for_roadmap_phase_and_task() {
    let mut store = setup_with_project();
    add_roadmap_alpha_with_phase(&mut store);

    let missing_roadmap = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "ghost".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    );
    assert!(matches!(
        missing_roadmap,
        Err(Error::ReviewTargetMissing(_))
    ));

    let missing_phase = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-9-ghost".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    );
    assert!(matches!(missing_phase, Err(Error::ReviewTargetMissing(_))));

    let missing_task = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "ghost".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    );
    assert!(matches!(missing_task, Err(Error::ReviewTargetMissing(_))));
}

/// Starts a draft review on `on`, parsed as `rdm review start --on` parses
/// it, by `ed` in project `fbm`.
fn start_review_on(store: &mut MemoryStore, on: &str) -> Result<Document<Review>, Error> {
    let target = rdm_core::model::parse_review_target_ref(kinds(), &*store, "fbm", on)?;
    rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target,
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
}

#[test]
fn a_review_on_a_legacy_phase_stem_targets_the_bare_phase() {
    let mut store = setup_with_roadmap();
    rdm_extkit::test_support::seed::seed_bare_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "foo",
            title: "Foo",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let review = start_review_on(&mut store, "phase/two-way/phase-1-foo").unwrap();
    assert_eq!(
        review.frontmatter.target,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "two-way".to_string(),
            stem: "foo".to_string(),
        })
    );
}

#[test]
fn a_review_on_an_existing_legacy_phase_file_still_validates() {
    let mut store = setup_with_roadmap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "fbm",
            roadmap: "two-way",
            slug: "foo",
            title: "Foo",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    let review = start_review_on(&mut store, "phase/two-way/phase-1-foo").unwrap();
    assert_eq!(
        review.frontmatter.target,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "two-way".to_string(),
            stem: "phase-1-foo".to_string(),
        })
    );
}

#[test]
fn a_review_on_the_roadmap_file_as_a_phase_is_refused() {
    let mut store = setup_with_roadmap();
    for on in ["phase/two-way/roadmap", "phase/two-way/phase-1-roadmap"] {
        assert!(
            matches!(
                start_review_on(&mut store, on),
                Err(Error::ReviewTargetMissing(_))
            ),
            "{on}"
        );
    }
}

#[test]
fn create_review_project_not_found() {
    let mut store = MemoryStore::new();
    let result = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "nope",
            author: "ed",
            target: task_review_target(),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::ProjectNotFound(_)))
    ));
}

#[test]
fn create_review_ids_are_unique_across_calls() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let a = draft_task_review(&mut store);
    let b = draft_task_review(&mut store);
    assert_ne!(a, b);
    assert_eq!(
        rdm_ext_reviews::io::list_reviews(&store, "fbm")
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn create_review_body_defaults_to_empty() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let doc = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: task_review_target(),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let loaded = rdm_ext_reviews::ops::get_review(&store, "fbm", &doc.frontmatter.id).unwrap();
    assert!(loaded.body.trim().is_empty());
}

// -- add_comment --

#[test]
fn add_comment_appends_with_auto_incrementing_id() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    assert_eq!(add_plain_comment(&mut store, &id, "First."), 1);
    assert_eq!(add_plain_comment(&mut store, &id, "Second."), 2);
    let doc = rdm_ext_reviews::ops::get_review(&store, "fbm", &id).unwrap();
    assert_eq!(doc.frontmatter.comments.len(), 2);
    assert_eq!(
        doc.frontmatter.comments[0].status,
        ReviewCommentStatus::Open
    );
}

#[test]
fn add_comment_id_after_removal_uses_max_plus_one() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "First.");
    add_plain_comment(&mut store, &id, "Second.");

    // Removing a non-highest id: survivors keep their ids and the next add
    // continues from the highest surviving id.
    rdm_ext_reviews::ops::remove_comment(&mut store, "fbm", &id, 1).unwrap();
    assert_eq!(add_plain_comment(&mut store, &id, "Third."), 3);

    // Removing the highest id frees it for reuse: max+1 semantics, pinned.
    rdm_ext_reviews::ops::remove_comment(&mut store, "fbm", &id, 3).unwrap();
    assert_eq!(add_plain_comment(&mut store, &id, "Reused."), 3);
}

#[test]
fn add_comment_rejects_when_not_draft() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    let result = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &id,
            body: "Too late.",
            doc: None,
            anchor: None,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ReviewNotDraft(_))));
}

#[test]
fn add_comment_review_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: "ghost",
            body: "Hello?",
            doc: None,
            anchor: None,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ReviewNotFound(_))));
}

#[test]
fn add_comment_doc_valid_phase_in_roadmap_review() {
    let mut store = setup_with_project();
    add_roadmap_alpha_with_phase(&mut store);
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let doc = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &review.frontmatter.id,
            body: "Scope this phase tighter.",
            doc: Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-1-core".to_string(),
            }),
            anchor: None,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.comments[0].doc.as_ref().unwrap().stem,
        "phase-1-core"
    );
}

#[test]
fn add_comment_doc_out_of_scope_phase_not_in_roadmap() {
    let mut store = setup_with_project();
    add_roadmap_alpha_with_phase(&mut store);
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let result = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &review.frontmatter.id,
            body: "Points nowhere.",
            doc: Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-9-ghost".to_string(),
            }),
            anchor: None,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::CommentDocOutOfScope(_))));
}

#[test]
fn add_comment_doc_rejected_on_phase_review() {
    let mut store = setup_with_project();
    add_roadmap_alpha_with_phase(&mut store);
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-1-core".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let result = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &review.frontmatter.id,
            body: "Doc scoping is roadmap-only.",
            doc: Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-1-core".to_string(),
            }),
            anchor: None,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::CommentDocNotApplicable)));
}

#[test]
fn add_comment_doc_rejected_on_task_review() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    add_roadmap_alpha_with_phase(&mut store);
    let id = draft_task_review(&mut store);
    let result = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &id,
            body: "Doc scoping is roadmap-only.",
            doc: Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-1-core".to_string(),
            }),
            anchor: None,
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::CommentDocNotApplicable)));
}

#[test]
fn add_comment_unresolvable_anchor_does_not_block_creation() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    // This quote appears nowhere in the task body — drift is expected and
    // must not block comment creation.
    let doc = rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &id,
            body: "Anchored to nothing.",
            doc: None,
            anchor: Some(Anchor::TextQuote {
                quote: "text that does not exist in the target".to_string(),
                prefix: String::new(),
                suffix: String::new(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(doc.frontmatter.comments[0].anchor.is_some());
}

// -- update_comment --

#[test]
fn update_comment_body_anchor_doc_while_draft() {
    let mut store = setup_with_project();
    add_roadmap_alpha_with_phase(&mut store);
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = review.frontmatter.id.clone();
    add_plain_comment(&mut store, &id, "Original.");

    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            body: Some("Rewritten."),
            anchor: AnchorUpdate::Set(Anchor::TextQuote {
                quote: "q".to_string(),
                prefix: "p".to_string(),
                suffix: "s".to_string(),
            }),
            doc: DocUpdate::Set(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-1-core".to_string(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let comment = &doc.frontmatter.comments[0];
    assert_eq!(comment.body, "Rewritten.");
    assert!(comment.anchor.is_some());
    assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-core");
}

#[test]
fn update_comment_structure_rejected_after_submit() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Original.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Comment),
    )
    .unwrap();

    let body_change = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            body: Some("Rewritten."),
            ..Default::default()
        },
    );
    assert!(matches!(body_change, Err(Error::ReviewNotDraft(_))));

    let anchor_change = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            anchor: AnchorUpdate::Clear,
            ..Default::default()
        },
    );
    assert!(matches!(anchor_change, Err(Error::ReviewNotDraft(_))));

    let doc_change = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            doc: DocUpdate::Clear,
            ..Default::default()
        },
    );
    assert!(matches!(doc_change, Err(Error::ReviewNotDraft(_))));
}

#[test]
fn update_comment_status_applied_commit_reply_while_submitted() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Fix the guard clause.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();

    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::Addressed),
            applied_commit: Some("c2d9db220824277d2518d7cbeab8560ddd7f9448"),
            reply: Some("Fixed in c2d9db2."),
            ..Default::default()
        },
    )
    .unwrap();
    let comment = &doc.frontmatter.comments[0];
    assert_eq!(comment.status, ReviewCommentStatus::Addressed);
    assert_eq!(
        comment.applied_commit.as_deref(),
        Some("c2d9db220824277d2518d7cbeab8560ddd7f9448")
    );
    assert_eq!(comment.reply.as_deref(), Some("Fixed in c2d9db2."));
}

/// The repository travels with the commit: it is stored beside it, and a
/// correction replaces both, so a corrected commit never keeps the previous
/// commit's repository.
#[test]
fn update_comment_stores_the_applied_commit_repo_and_overwrites_it_on_correction() {
    use rdm_ext_reviews::model::CommitRepo;

    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Fix the guard clause.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();

    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::Addressed),
            applied_commit: Some("c2d9db220824277d2518d7cbeab8560ddd7f9448"),
            applied_commit_repo: Some(CommitRepo::Source),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.comments[0].applied_commit_repo,
        Some(CommitRepo::Source)
    );

    // A reply-only update leaves the stored repository alone.
    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            reply: Some("Fixed."),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.comments[0].applied_commit_repo,
        Some(CommitRepo::Source)
    );

    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            applied_commit: Some("ebae919bd5f67e4a707abfba9182ad451328c86f"),
            applied_commit_repo: Some(CommitRepo::Plan),
            ..Default::default()
        },
    )
    .unwrap();
    let comment = &doc.frontmatter.comments[0];
    assert_eq!(
        comment.applied_commit.as_deref(),
        Some("ebae919bd5f67e4a707abfba9182ad451328c86f")
    );
    assert_eq!(comment.applied_commit_repo, Some(CommitRepo::Plan));
}

#[test]
fn update_comment_status_fields_rejected_while_draft() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Open question.");
    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::Addressed),
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ReviewNotSubmitted(_))));
}

#[test]
fn update_comment_applied_commit_rejects_non_full_sha() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Fix the guard clause.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();

    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            applied_commit: Some("abc123"),
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::InvalidAppliedCommit(sha)) if sha == "abc123"));
}

#[test]
fn update_comment_applied_commit_reply_correction_while_draft_rejected() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Open question.");

    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            applied_commit: Some("c2d9db220824277d2518d7cbeab8560ddd7f9448"),
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ReviewNotSubmitted(_))));

    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            reply: Some("A reply."),
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::ReviewNotSubmitted(_))));
}

#[test]
fn update_comment_applied_commit_and_reply_correctable_after_addressed() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Fix the guard clause.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();
    rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::Addressed),
            applied_commit: Some("c2d9db220824277d2518d7cbeab8560ddd7f9448"),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Addressed)
        .unwrap();

    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            applied_commit: Some("ebae919bd5f67e4a707abfba9182ad451328c86f"),
            reply: Some("Corrected: actually fixed in ebae919."),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Addressed);
    let comment = &doc.frontmatter.comments[0];
    assert_eq!(
        comment.applied_commit.as_deref(),
        Some("ebae919bd5f67e4a707abfba9182ad451328c86f")
    );
    assert_eq!(
        comment.reply.as_deref(),
        Some("Corrected: actually fixed in ebae919.")
    );
    assert_eq!(comment.status, ReviewCommentStatus::Addressed);
}

#[test]
fn update_comment_status_rejected_after_addressed() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Fix the guard clause.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();
    rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::Addressed),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Addressed)
        .unwrap();

    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::WontFix),
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(Error::ReviewClosed { state, .. }) if state == ReviewState::Addressed
    ));
}

#[test]
fn update_comment_applied_commit_and_reply_correctable_after_dismissed() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Fix the guard clause.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();
    rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Dismissed)
        .unwrap();

    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            applied_commit: Some("c2d9db220824277d2518d7cbeab8560ddd7f9448"),
            reply: Some("Not going to fix, corrected note."),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Dismissed);
    let comment = &doc.frontmatter.comments[0];
    assert_eq!(
        comment.applied_commit.as_deref(),
        Some("c2d9db220824277d2518d7cbeab8560ddd7f9448")
    );
    assert_eq!(
        comment.reply.as_deref(),
        Some("Not going to fix, corrected note.")
    );
    // The comment's status was never set before dismissing (Dismissed is
    // reachable straight from Submitted, unlike Addressed, which requires
    // every comment already terminal) — a provenance correction must not
    // silently change it from its pre-correction value.
    assert_eq!(comment.status, ReviewCommentStatus::Open);
}

#[test]
fn update_comment_doc_clear_and_set_validation() {
    let mut store = setup_with_project();
    add_roadmap_alpha_with_phase(&mut store);
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string(),
            }),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = review.frontmatter.id.clone();
    rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        AddComment {
            project: "fbm",
            review_id: &id,
            body: "Scoped.",
            doc: Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-1-core".to_string(),
            }),
            anchor: None,
            ..Default::default()
        },
    )
    .unwrap();

    // Clear drops the existing scope.
    let doc = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            doc: DocUpdate::Clear,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(doc.frontmatter.comments[0].doc.is_none());

    // Set is validated: an out-of-scope stem is rejected and nothing changes.
    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            doc: DocUpdate::Set(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-9-ghost".to_string(),
            }),
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(Error::CommentDocOutOfScope(_))));
    let reloaded = rdm_ext_reviews::ops::get_review(&store, "fbm", &id).unwrap();
    assert!(reloaded.frontmatter.comments[0].doc.is_none());
}

#[test]
fn update_comment_not_found() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    let result = rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 42,
            body: Some("Nobody home."),
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(Error::CommentNotFound { comment_id: 42, .. })
    ));
}

// -- remove_comment --

#[test]
fn remove_comment_draft_only() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "First.");
    add_plain_comment(&mut store, &id, "Second.");
    let doc = rdm_ext_reviews::ops::remove_comment(&mut store, "fbm", &id, 1).unwrap();
    assert_eq!(doc.frontmatter.comments.len(), 1);
    // The survivor keeps its id.
    assert_eq!(doc.frontmatter.comments[0].id, 2);
}

#[test]
fn remove_comment_rejected_after_submit() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "First.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    let result = rdm_ext_reviews::ops::remove_comment(&mut store, "fbm", &id, 1);
    assert!(matches!(result, Err(Error::ReviewNotDraft(_))));
}

#[test]
fn remove_comment_not_found() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    let result = rdm_ext_reviews::ops::remove_comment(&mut store, "fbm", &id, 7);
    assert!(matches!(
        result,
        Err(Error::CommentNotFound { comment_id: 7, .. })
    ));
}

// -- submit_review --

#[test]
fn submit_review_requires_verdict() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    let result = rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        None,
    );
    assert!(matches!(result, Err(Error::ReviewMissingVerdict(_))));
    // The review stays a draft.
    let doc = rdm_ext_reviews::ops::get_review(&store, "fbm", &id).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Draft);
}

#[test]
fn submit_review_rejects_empty_review() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    // No comments and no summary body.
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: task_review_target(),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let result = rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &review.frontmatter.id,
        Some(Verdict::Approve),
    );
    assert!(matches!(result, Err(Error::ReviewEmpty(_))));
}

#[test]
fn submit_review_with_only_a_summary_is_not_empty() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store); // has a summary body, no comments
    let doc = rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
}

#[test]
fn submit_review_with_only_comments_is_not_empty() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let review = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: task_review_target(),
            body: None, // empty summary
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = review.frontmatter.id.clone();
    add_plain_comment(&mut store, &id, "One inline note.");
    let doc = rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Comment),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
}

#[test]
fn submit_review_stamps_verdict_state_and_submitted() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    let doc = rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
    assert_eq!(doc.frontmatter.verdict, Some(Verdict::RequestChanges));
    assert!(doc.frontmatter.submitted.is_some());
}

#[test]
fn submit_review_rejects_non_draft() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    let again = rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    );
    assert!(matches!(again, Err(Error::ReviewNotDraft(_))));
}

// -- update_review (state machine) --

#[test]
fn update_review_addressed_requires_all_comments_terminal() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    add_plain_comment(&mut store, &id, "Must be resolved first.");
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();

    let blocked =
        rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Addressed);
    assert!(matches!(
        blocked,
        Err(Error::ReviewOpenComments { open_count: 1, .. })
    ));

    // Resolving the comment (wont-fix counts as terminal) unblocks it.
    rdm_ext_reviews::ops::update_comment(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        UpdateComment {
            project: "fbm",
            review_id: &id,
            comment_id: 1,
            status: Some(ReviewCommentStatus::WontFix),
            ..Default::default()
        },
    )
    .unwrap();
    let doc =
        rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Addressed)
            .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Addressed);
}

#[test]
fn update_review_addressed_requires_submitted() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    let result =
        rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Addressed);
    assert!(matches!(
        result,
        Err(Error::ReviewInvalidTransition {
            from: ReviewState::Draft,
            to: ReviewState::Addressed,
            ..
        })
    ));
}

#[test]
fn update_review_dismissed_from_draft() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    let doc =
        rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Dismissed)
            .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Dismissed);
}

#[test]
fn update_review_dismissed_from_submitted() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();
    let doc =
        rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Dismissed)
            .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Dismissed);
}

#[test]
fn update_review_terminal_states_reject_further_transitions() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);

    // Addressed is terminal.
    let addressed = draft_task_review(&mut store);
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &addressed,
        Some(Verdict::Approve),
    )
    .unwrap();
    rdm_ext_reviews::ops::update_review(&mut store, "fbm", &addressed, ReviewTransition::Addressed)
        .unwrap();
    let result = rdm_ext_reviews::ops::update_review(
        &mut store,
        "fbm",
        &addressed,
        ReviewTransition::Dismissed,
    );
    assert!(matches!(
        result,
        Err(Error::ReviewInvalidTransition {
            from: ReviewState::Addressed,
            ..
        })
    ));

    // Dismissed is terminal.
    let dismissed = draft_task_review(&mut store);
    rdm_ext_reviews::ops::update_review(&mut store, "fbm", &dismissed, ReviewTransition::Dismissed)
        .unwrap();
    let result = rdm_ext_reviews::ops::update_review(
        &mut store,
        "fbm",
        &dismissed,
        ReviewTransition::Addressed,
    );
    assert!(matches!(
        result,
        Err(Error::ReviewInvalidTransition {
            from: ReviewState::Dismissed,
            ..
        })
    ));
}

#[test]
fn update_review_addressed_with_zero_comments_succeeds() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store); // summary only, no comments
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    let doc =
        rdm_ext_reviews::ops::update_review(&mut store, "fbm", &id, ReviewTransition::Addressed)
            .unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Addressed);
}

// -- get_review / delete_review --

#[test]
fn delete_review_draft_succeeds() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    rdm_ext_reviews::ops::delete_review(&mut store, "fbm", &id, false).unwrap();
    let result = rdm_ext_reviews::ops::get_review(&store, "fbm", &id);
    assert!(matches!(result, Err(Error::ReviewNotFound(_))));
}

#[test]
fn delete_review_non_draft_rejected_without_force() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    let result = rdm_ext_reviews::ops::delete_review(&mut store, "fbm", &id, false);
    assert!(matches!(result, Err(Error::ReviewNotDraft(_))));
    // Still there.
    assert!(rdm_ext_reviews::ops::get_review(&store, "fbm", &id).is_ok());
}

#[test]
fn delete_review_non_draft_succeeds_with_force() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    let id = draft_task_review(&mut store);
    rdm_ext_reviews::ops::submit_review(
        &mut StoreItems::new(&mut store, kinds()),
        "fbm",
        &id,
        Some(Verdict::Approve),
    )
    .unwrap();
    rdm_ext_reviews::ops::delete_review(&mut store, "fbm", &id, true).unwrap();
    let result = rdm_ext_reviews::ops::get_review(&store, "fbm", &id);
    assert!(matches!(result, Err(Error::ReviewNotFound(_))));
}

#[test]
fn delete_review_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_reviews::ops::delete_review(&mut store, "fbm", "ghost", false);
    assert!(matches!(result, Err(Error::ReviewNotFound(_))));
}

/// `implements` records the plan a reviewed *change* realizes, so it is
/// meaningless on a review of a plan-repo document. Every non-change target
/// must be refused by [`Error::ReviewImplementsNotApplicable`] naming that
/// target, even when the plan it points at really exists — otherwise the
/// field would quietly accumulate a second meaning per target kind.
#[test]
fn create_review_rejects_implements_on_every_non_change_target() {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    add_roadmap_alpha_with_phase(&mut store);
    write_plan(&mut store, "the-plan");
    let existing_plan = rdm_core::item_ref::ItemRef::Plan {
        slug: "the-plan".to_string(),
    };

    for target in [
        task_review_target(),
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-1-core".to_string(),
        }),
        ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".to_string(),
        }),
        ReviewTarget::Item(ItemRef::Plan {
            slug: "the-plan".to_string(),
        }),
    ] {
        let label = target.label();
        let err = rdm_ext_reviews::ops::create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
            CreateReview {
                project: "fbm",
                author: "ed",
                target,
                body: None,
                implements: Some(ReviewTarget::from(existing_plan.clone())),
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap_err();
        match &err {
            Error::ReviewImplementsNotApplicable(named) => {
                assert_eq!(named, &label)
            }
            other => panic!("expected ReviewImplementsNotApplicable for {label}, got {other:?}"),
        }
        // The message names the flag and the one target kind it applies to.
        let text = err.to_string();
        assert!(text.contains("`implements`"), "for {label}: {text}");
        assert!(text.contains("change/<sha>"), "for {label}: {text}");
    }
}

// -- Follow-up change reviews (CreateReview::follows) --

/// Writes draft plan `slug` of project `fbm`, implementing task
/// `fix-login`, as the plan kind's typed view.
fn write_plan(store: &mut MemoryStore, slug: &str) {
    let day = jiff::civil::date(2026, 7, 1);
    rdm_ext_plans::io::write_plan(
        store,
        "fbm",
        slug,
        &rdm_core::document::Document {
            frontmatter: rdm_ext_plans::model::Plan {
                project: "fbm".to_string(),
                plan: slug.to_string(),
                title: "A plan".to_string(),
                implements: ItemRef::Task {
                    slug: "fix-login".to_string(),
                },
                supersedes: None,
                status: rdm_ext_plans::model::PlanStatus::Draft,
                created: day,
                updated: day,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .expect("write the plan");
}

fn plan_ref(slug: &str) -> ReviewTarget {
    ReviewTarget::Item(ItemRef::Plan {
        slug: slug.to_string(),
    })
}

fn change_target(head: char, base: Option<char>) -> ReviewTarget {
    ReviewTarget::Change {
        head: head.to_string().repeat(40),
        base: base.map(|digit| digit.to_string().repeat(40)),
    }
}

/// A project with the `fix-login` task, two plans implementing it, and a
/// full change review at `a…` implementing `the-plan`. Returns the store and
/// that review's id.
fn store_with_a_full_change_review() -> (MemoryStore, String) {
    let mut store = setup_with_project();
    add_task_fix_login(&mut store);
    for slug in ["the-plan", "other-plan"] {
        write_plan(&mut store, slug);
    }
    let full = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: change_target('a', Some('9')),
            body: None,
            implements: Some(plan_ref("the-plan")),
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    (store, full.frontmatter.id)
}

/// Starts a follow-up of `followed` at `b…`, passing `base` and `implements`
/// through as a caller would.
fn start_follow_up(
    store: &mut MemoryStore,
    followed: &str,
    base: Option<char>,
    implements: Option<ReviewTarget>,
) -> rdm_ext_reviews::Result<Document<Review>> {
    rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: change_target('b', base),
            body: None,
            implements,
            change_branch: Some("topic".to_string()),
            follows: Some(followed),
            rechecked: &[],
            guidance: None,
        },
    )
}

#[test]
fn create_review_records_follows_and_inherits_the_followed_reviews_plan() {
    let (mut store, full) = store_with_a_full_change_review();
    let doc = start_follow_up(&mut store, &full, Some('a'), None).unwrap();
    let review = &doc.frontmatter;
    assert_eq!(review.follows.as_deref(), Some(full.as_str()));
    assert_eq!(review.target, change_target('b', Some('a')));
    assert_eq!(review.implements.as_ref(), plan_ref("the-plan").item());
    assert_eq!(review.state, ReviewState::Draft);

    // What was written is what was returned.
    let stored = rdm_ext_reviews::io::load_review(&store, "fbm", &review.id).unwrap();
    assert_eq!(&stored.frontmatter, review);
}

#[test]
fn create_review_stamps_a_follow_ups_base_from_the_followed_head_whatever_the_caller_passed() {
    let (mut store, full) = store_with_a_full_change_review();
    for passed in [None, Some('c')] {
        let doc = start_follow_up(&mut store, &full, passed, None).unwrap();
        assert_eq!(
            doc.frontmatter.target,
            change_target('b', Some('a')),
            "a caller-supplied base of {passed:?} must be overwritten"
        );
    }
}

#[test]
fn create_review_accepts_an_explicit_implements_that_names_the_followed_reviews_plan() {
    let (mut store, full) = store_with_a_full_change_review();
    let doc = start_follow_up(&mut store, &full, None, Some(plan_ref("the-plan"))).unwrap();
    assert_eq!(
        doc.frontmatter.implements.as_ref(),
        plan_ref("the-plan").item()
    );
}

#[test]
fn create_review_refuses_a_follow_up_implementing_a_different_plan() {
    let (mut store, full) = store_with_a_full_change_review();
    let err = start_follow_up(&mut store, &full, None, Some(plan_ref("other-plan"))).unwrap_err();
    match &err {
        Error::ReviewFollowsImplementsMismatch {
            followed,
            given,
            recorded,
        } => {
            assert_eq!(followed, &full);
            assert_eq!(given, "plan/other-plan");
            assert_eq!(recorded.as_deref(), Some("plan/the-plan"));
        }
        other => panic!("expected ReviewFollowsImplementsMismatch, got {other:?}"),
    }
    let text = err.to_string();
    assert!(
        text.contains("plan/other-plan") && text.contains("plan/the-plan"),
        "both plans must be named: {text}"
    );
}

#[test]
fn create_review_refuses_an_explicit_implements_when_the_followed_review_implements_nothing() {
    let (mut store, _) = store_with_a_full_change_review();
    let bare = rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: change_target('a', None),
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap()
    .frontmatter
    .id;
    let err = start_follow_up(&mut store, &bare, None, Some(plan_ref("the-plan"))).unwrap_err();
    assert!(
        matches!(
            &err,
            Error::ReviewFollowsImplementsMismatch { recorded: None, .. }
        ),
        "{err:?}"
    );
    // With no explicit plan the follow-up inherits "none", truthfully.
    let doc = start_follow_up(&mut store, &bare, None, None).unwrap();
    assert_eq!(doc.frontmatter.implements, None);
}

#[test]
fn create_review_refuses_follows_on_every_non_change_target() {
    let (mut store, full) = store_with_a_full_change_review();
    add_roadmap_alpha_with_phase(&mut store);
    for target in [
        task_review_target(),
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-1-core".to_string(),
        }),
        ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".to_string(),
        }),
        plan_ref("the-plan"),
    ] {
        let label = target.label();
        let err = rdm_ext_reviews::ops::create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
            CreateReview {
                project: "fbm",
                author: "ed",
                target,
                body: None,
                implements: None,
                change_branch: None,
                follows: Some(&full),
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap_err();
        match &err {
            Error::ReviewFollowsNotApplicable(named) => assert_eq!(named, &label),
            other => panic!("expected ReviewFollowsNotApplicable for {label}, got {other:?}"),
        }
        assert!(err.to_string().contains("`follows`"), "{err}");
    }
}

#[test]
fn create_review_refuses_to_follow_a_missing_review() {
    let (mut store, _) = store_with_a_full_change_review();
    for missing in ["2026-01-01-0000-nope", "../escape", ""] {
        let err = start_follow_up(&mut store, missing, None, None).unwrap_err();
        assert!(
            matches!(&err, Error::ReviewNotFound(id) if id == missing),
            "for {missing:?}: {err:?}"
        );
    }
}

#[test]
fn create_review_refuses_to_follow_a_review_that_is_not_a_change_review() {
    let (mut store, _) = store_with_a_full_change_review();
    let task_review = draft_task_review(&mut store);
    let err = start_follow_up(&mut store, &task_review, None, None).unwrap_err();
    match &err {
        Error::ReviewFollowsNotAChange { followed, target } => {
            assert_eq!(followed, &task_review);
            assert_eq!(target, "task/fix-login");
        }
        other => panic!("expected ReviewFollowsNotAChange, got {other:?}"),
    }
    let text = err.to_string();
    assert!(
        text.contains(&task_review) && text.contains("task/fix-login"),
        "{text}"
    );
}

/// Starts a review at `b…` that names `rechecked`, following `followed`.
fn start_rechecking(
    store: &mut MemoryStore,
    followed: Option<&str>,
    rechecked: &[String],
) -> rdm_ext_reviews::Result<Document<Review>> {
    rdm_ext_reviews::ops::create_review(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        CreateReview {
            project: "fbm",
            author: "ed",
            target: change_target('b', None),
            body: None,
            implements: followed.is_none().then(|| plan_ref("the-plan")),
            change_branch: None,
            follows: followed,
            rechecked,
            guidance: None,
        },
    )
}

/// Adds a comment to the review `id`, gating or not.
fn add_gating_comment(
    store: &mut MemoryStore,
    id: &str,
    gating: bool,
) -> rdm_ext_reviews::Result<u32> {
    rdm_ext_reviews::ops::add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        AddComment {
            project: "fbm",
            review_id: id,
            body: "It fails.",
            gating,
            ..Default::default()
        },
    )
    .map(|doc| doc.frontmatter.comments.last().unwrap().id)
}

#[test]
fn a_follow_up_records_the_comments_it_rechecked() {
    let (mut store, full) = store_with_a_full_change_review();
    assert_eq!(add_gating_comment(&mut store, &full, true).unwrap(), 1);
    assert_eq!(add_gating_comment(&mut store, &full, false).unwrap(), 2);
    let link = format!("rdm:review/{full}#c1");
    let doc = start_rechecking(&mut store, Some(&full), std::slice::from_ref(&link)).unwrap();
    assert_eq!(doc.frontmatter.rechecked, [link]);

    let stored = rdm_ext_reviews::io::load_review(&store, "fbm", &doc.frontmatter.id).unwrap();
    assert_eq!(stored.frontmatter, doc.frontmatter);
    let full = rdm_ext_reviews::io::load_review(&store, "fbm", &full).unwrap();
    assert_eq!(
        full.frontmatter
            .comments
            .iter()
            .map(|c| c.gating)
            .collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn rechecked_is_refused_without_follows_and_for_what_is_no_comment() {
    let (mut store, full) = store_with_a_full_change_review();
    add_gating_comment(&mut store, &full, true).unwrap();
    let link = format!("rdm:review/{full}#c1");
    let count = |store: &MemoryStore| {
        rdm_ext_reviews::io::list_reviews(store, "fbm")
            .unwrap()
            .len()
    };
    let before = count(&store);

    let err = start_rechecking(&mut store, None, std::slice::from_ref(&link)).unwrap_err();
    assert!(
        matches!(err, Error::ReviewRecheckedWithoutFollows),
        "{err:?}"
    );
    for malformed in [
        "",
        "c1",
        "rdm:task/fix-login",
        &format!("rdm:review/{full}"),
        &format!("review/{full}#c1"),
        &format!("rdm:review/{full}#c0"),
    ] {
        let err = start_rechecking(&mut store, Some(&full), &[malformed.to_string()]).unwrap_err();
        assert!(
            matches!(&err, Error::ReviewRecheckedInvalidLink(raw) if raw == malformed),
            "{malformed:?}: {err:?}"
        );
    }
    let err = start_rechecking(
        &mut store,
        Some(&full),
        &["rdm:review/2026-01-01-0000-nope#c1".to_string()],
    )
    .unwrap_err();
    assert!(
        matches!(&err, Error::ReviewNotFound(id) if id == "2026-01-01-0000-nope"),
        "{err:?}"
    );
    let err = start_rechecking(
        &mut store,
        Some(&full),
        &[link, format!("rdm:review/{full}#c9")],
    )
    .unwrap_err();
    assert!(
        matches!(&err, Error::CommentNotFound { review_id, comment_id: 9 } if review_id == &full),
        "{err:?}"
    );
    assert_eq!(count(&store), before, "a refused start wrote a review");
}

#[test]
fn a_gating_comment_is_refused_on_a_review_that_is_not_of_a_change() {
    let (mut store, _) = store_with_a_full_change_review();
    let task_review = draft_task_review(&mut store);
    let err = add_gating_comment(&mut store, &task_review, true).unwrap_err();
    assert!(
        matches!(&err, Error::CommentGatingNotApplicable(label) if label == "task/fix-login"),
        "{err:?}"
    );
    let stored = rdm_ext_reviews::io::load_review(&store, "fbm", &task_review).unwrap();
    assert!(stored.frontmatter.comments.is_empty());
}

#[test]
fn a_refused_follow_up_writes_no_review() {
    let (mut store, full) = store_with_a_full_change_review();
    let before = rdm_ext_reviews::io::list_reviews(&store, "fbm")
        .unwrap()
        .len();
    start_follow_up(&mut store, &full, None, Some(plan_ref("other-plan"))).unwrap_err();
    start_follow_up(&mut store, "2026-01-01-0000-nope", None, None).unwrap_err();
    let after = rdm_ext_reviews::io::list_reviews(&store, "fbm")
        .unwrap()
        .len();
    assert_eq!(before, after);
}

#[test]
fn followed_review_head_reports_the_head_a_follow_up_starts_from() {
    let (mut store, full) = store_with_a_full_change_review();
    assert_eq!(
        rdm_ext_reviews::ops::followed_review_head(&store, "fbm", &full).unwrap(),
        "a".repeat(40)
    );
    assert!(matches!(
        rdm_ext_reviews::ops::followed_review_head(&store, "fbm", "2026-01-01-0000-nope"),
        Err(Error::ReviewNotFound(_))
    ));
    let task_review = draft_task_review(&mut store);
    assert!(matches!(
        rdm_ext_reviews::ops::followed_review_head(&store, "fbm", &task_review),
        Err(Error::ReviewFollowsNotAChange { .. })
    ));
}
