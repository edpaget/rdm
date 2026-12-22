//! Support shared by the tests that run the links operations over real
//! kinds: the registry they read, assembled from the extensions that
//! declare the kinds, and a store holding a document of every kind.

#![allow(dead_code)]

use std::sync::LazyLock;

use chrono::{TimeZone, Utc};
use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::vocabulary::{ARCHIVE, PHASE, ROADMAP};
use rdm_ext_reviews::model::Verdict;
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, SeedTask, edit_phase, seed_phase, seed_roadmap, seed_task,
};
use rdm_host::ExtensionHost;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::store::MemoryStore;

/// The registry of the kinds the tasks, roadmaps, plans and reviews
/// extensions declare, over the host builder's base: the registry `rdm`
/// reads them through.
pub fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| {
        ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .build()
            .into_kinds()
    });
    &KINDS
}

/// The minted ids of the documents [`store_with_every_kind`] writes.
pub struct Ids {
    /// The review's id.
    pub review: String,
}

/// Writes draft plan `slug` of `project` as the plan kind's typed view,
/// dated 2026-09-24.
pub fn write_plan(
    store: &mut MemoryStore,
    project: &str,
    slug: &str,
    title: &str,
    implements: ItemRef,
    supersedes: Option<ItemRef>,
    body: &str,
) {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 24).unwrap();
    rdm_ext_plans::io::write_plan(
        store,
        project,
        slug,
        &Document {
            frontmatter: rdm_ext_plans::model::Plan {
                project: project.to_string(),
                plan: slug.to_string(),
                title: title.to_string(),
                implements,
                supersedes,
                status: rdm_ext_plans::model::PlanStatus::Draft,
                created: day,
                updated: day,
            },
            body: body.to_string(),
            unknown: UnknownKeys::default(),
        },
    )
    .unwrap();
}

/// A store holding project `p`; roadmap `live` with phase
/// `phase-1-first`; roadmap `old`, with the same phase, archived; task
/// `fix-it`; plan `fix-it-plan`; and a submitted review with a comment.
pub fn store_with_every_kind() -> (MemoryStore, Ids) {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    for slug in ["live", "old"] {
        seed_roadmap(
            &mut store,
            SeedRoadmap {
                project: "p",
                slug,
                title: "A roadmap",
                body: Some("Summary.\n"),
                tags: Some(vec!["x".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();
        seed_phase(
            &mut store,
            SeedPhase {
                project: "p",
                roadmap: slug,
                slug: "first",
                title: "First",
                number: Some(1),
                body: Some("## Context\n\nDetails.\n"),
                ..Default::default()
            },
        )
        .unwrap();
    }
    edit_phase(
        &mut store,
        kinds(),
        "p",
        "live",
        "phase-1-first",
        &[(
            "blocked_reason",
            Some(serde_json::json!("waiting on\nanother team\n")),
        )],
        None,
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "p",
            slug: "fix-it",
            title: "Fix it: now",
            body: Some("Details.\n"),
            close_reason: Some("done\nhere"),
            ..Default::default()
        },
    )
    .unwrap();
    write_plan(
        &mut store,
        "p",
        "fix-it-plan",
        "Plan",
        ItemRef::Task {
            slug: "fix-it".to_string(),
        },
        None,
        "## Approach\n\nSteps.\n",
    );
    let review_id = "2026-09-24-1529-c3d4".to_string();
    let written_at = Utc.with_ymd_and_hms(2026, 9, 24, 15, 29, 0).unwrap();
    let review = Document {
        frontmatter: rdm_ext_reviews::model::Review {
            id: review_id.clone(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-it".to_string(),
            }),
            state: rdm_ext_reviews::model::ReviewState::Submitted,
            verdict: Some(Verdict::Comment),
            created: written_at,
            submitted: Some(written_at),
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            guidance: None,
            comments: vec![rdm_ext_reviews::model::ReviewComment {
                id: 1,
                doc: None,
                status: rdm_ext_reviews::model::ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: None,
                anchor_state: Some(rdm_core::model::AnchorState::WholeDocument),
                intended_path: None,
                document: None,
                body: "Line one.\nLine two.\n".to_string(),
                reply: None,
            }],
        },
        body: "Summary.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut store, "p", &review_id, &review).unwrap();
    for doc in [
        DocRef::new(PHASE, "old/phase-1-first"),
        DocRef::new(ROADMAP, "old"),
    ] {
        rdm_kernel::relocate::relocate(kinds(), &mut store, "p", &doc, ARCHIVE).unwrap();
    }
    (store, Ids { review: review_id })
}
