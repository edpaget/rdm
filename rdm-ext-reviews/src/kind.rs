//! The review kind: its [`KindSpec`], which
//! [`ReviewsExtension`](crate::ReviewsExtension) declares, the view check
//! that refuses a malformed review file, its commit-reference hook, its
//! `rdm describe` entry, and the path a review file lives at.

use std::sync::LazyLock;

use rdm_core::document::DeclaredKeys;
use rdm_core::model::StatusNote;
use rdm_core::vocabulary::{ACTIVE, IMPLEMENTS, REVIEW};
use rdm_kernel::describe::{EntityInfo, FieldInfo};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{
    Backlink, FieldCommit, KindHooks, KindRegistry, KindSpec, Layout, Parts, ReferenceField, Roles,
};
use rdm_kernel::store::RelPath;

use crate::model::{Review, ReviewCommentStatus};

/// Parses `text`, stored at `path`, as a review and checks its stored
/// target identity: what loading a review checks.
fn review_check(path: &RelPath, text: &str) -> Result<(), ViewError> {
    review_identity(path, text).map_err(ViewError::new)
}

/// What [`review_check`] checks, raising the error loading the review would.
fn review_identity(path: &RelPath, text: &str) -> rdm_core::error::Result<()> {
    rdm_core::io::parse_stored::<Review>(path, text)?
        .frontmatter
        .target
        .validate_stored_identity()
}

/// The review kind: a review file under the project's `reviews/`, named by
/// its id, whose comments are its parts and whose `implements` is a
/// reference to the plan its change implements, or to the roadmap whose
/// rebased commits it reviews.
pub const REVIEW_KIND: KindSpec = KindSpec {
    name: REVIEW,
    id: "{review}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/reviews/{review}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: Some("state"),
        searchable: true,
        ref_keys: &["id"],
        commit: None,
        statuses: &[],
    },
    references: &[ReferenceField {
        field: IMPLEMENTS,
        rel: IMPLEMENTS,
        relative: "{value}",
        backlinks: Backlink::Onward,
        link_floor: false,
    }],
    view_check: Some(review_check),
    hooks: KindHooks {
        commit_refs: Some(review_field_commits),
        describe: Some(review_entity),
        declared_keys: Some(<Review as DeclaredKeys>::declared_keys),
        ..KindHooks::NONE
    },
    parts: Some(Parts {
        field: "comments",
        name: "comment",
        number: "id",
        body: "body",
        fragment: Some("c"),
    }),
};

/// The review kind's [`KindHooks::commit_refs`]:
/// [`Review::commit_refs`] of the review stored at `path` as `text`, each a
/// [`FieldCommit`] on the comment carrying it, or on the review itself.
///
/// # Errors
///
/// What loading the review would raise when its text does not parse.
fn review_field_commits(path: &RelPath, text: &str) -> Result<Vec<FieldCommit>, ViewError> {
    let review = rdm_core::io::parse_stored::<Review>(path, text)
        .map_err(ViewError::new)?
        .frontmatter;
    Ok(review
        .commit_refs()
        .into_iter()
        .map(|found| FieldCommit {
            field: found.field,
            part: found.comment,
            rev: found.rev,
        })
        .collect())
}

/// The review kind's entry in `rdm describe`: its
/// [`KindHooks::describe`] hook.
#[must_use]
pub fn review_entity() -> EntityInfo {
    EntityInfo {
        name: "review",
        description: "A structured review of a roadmap, phase, or task, with anchored inline comments.",
        fields: vec![
            FieldInfo {
                name: "id",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Timestamp-based identifier, unique within the project (also the file stem under reviews/).",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "author",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Who authored the review (free-form: email, agent name, etc.).",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "target",
                type_name: "tagged mapping (kind: roadmap | phase | task | plan | change)",
                required: true,
                enum_values: &[],
                description: "The plan item, or source-repo change, under review. The CLI reference syntax is roadmap/<slug>, phase/<roadmap-slug>/<stem>, task/<slug>, plan/<slug>, or change/<head-sha>.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "state",
                type_name: "enum",
                required: true,
                enum_values: &["draft", "submitted", "addressed", "dismissed"],
                description: "Lifecycle state. Drafts accept comments; submission locks comment structure; addressed and dismissed are terminal.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "verdict",
                type_name: "enum",
                required: false,
                enum_values: &["approve", "request-changes", "comment"],
                description: "Overall verdict stamped on submit; absent while the review is a draft.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "created",
                type_name: "datetime (RFC 3339)",
                required: true,
                enum_values: &[],
                description: "When the review was started.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "submitted",
                type_name: "datetime (RFC 3339)",
                required: false,
                enum_values: &[],
                description: "When the review was submitted; absent on drafts.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "created_commit",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Plan-repo HEAD when the review started — the version of the target the reviewer saw. Quote anchors are derived against this version.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "follows",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Id of the change review this one follows (change reviews only). A follow-up covers the commits from the followed review's head, recorded as its target base, to its own head. Set with `rdm review start --follows <id>` and never changed afterwards; absent on a review that follows nothing.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "rechecked",
                type_name: "list of strings",
                required: false,
                enum_values: &[],
                description: "The gating comments of earlier reviews that this follow-up checked again, each as rdm:review/<id>#c<n>. The reviewed gate accepts an approving follow-up only when it names every gating comment of the reviews behind it. Set with `rdm review start --follows <id> --rechecked <links>` and never changed afterwards; absent when there is none.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "guidance",
                type_name: "object",
                required: false,
                enum_values: &[],
                description: "The project guidance the review was judged by: revision (the source commit the documents were read at, a full SHA) and documents (their paths). Set with `rdm review start --guidance <json>` and never changed afterwards; absent when none was recorded.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "comments",
                type_name: "list of comment objects",
                required: true,
                enum_values: &[],
                description: "Inline comments: id, optional doc scope (roadmap reviews only), status (see comments.status), optional applied_commit with applied_commit_repo (source or plan: the repository that commit lives in), optional text-quote anchor (quote/prefix/suffix), optional anchor_state on an anchorless comment (whole-document, or why the anchor was lost; absent means not recorded), optional intended_path (the source file an anchorless change-review comment was about), optional document (the plan-repo document an anchorless change-review comment is about, as rdm:<kind>/<id>), optional gating (true on a change-review comment that holds the change back until a later review checks it again), body, and optional reply; JSON output adds target (every comment's coarsest true link: link, level, reason, reason_note, unverified) and the review-level anchors_degraded (how many comments lost their anchor).",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "comments.status",
                type_name: "enum",
                required: true,
                enum_values: &["open", "addressed", "wont-fix"],
                description: "Each comment's resolution status. addressed and wont-fix are terminal (the comment is closed); each comment's JSON carries closed: true for them, false for open.",
                ..FieldInfo::default()
            }
            .with_status_metadata(|s: &ReviewCommentStatus| {
                (s.is_terminal(), s.note().map(StatusNote::flag))
            }),
        ],
    }
}

/// The registry of the review kind alone, over core's base registry: what
/// [`crate::io`] enumerates and places files through.
pub(crate) fn registry() -> &'static KindRegistry {
    static REGISTRY: LazyLock<KindRegistry> = LazyLock::new(|| {
        let mut registry = rdm_core::vocabulary::base_registry().clone();
        registry
            .register(REVIEW_KIND)
            .expect("the review kind spec is well formed");
        registry
    });
    &REGISTRY
}

/// Returns the path to a review file.
#[must_use]
pub fn review_path(project: &str, review_id: &str) -> RelPath {
    registry()
        .path(
            REVIEW,
            ACTIVE,
            &[("project", project), ("review", review_id)],
        )
        .expect("a review path is a valid path")
}
