//! The `plan` kind's declaration: what [`PlansExtension`](crate::PlansExtension)
//! registers on its host, and where a plan file lives.

use std::sync::LazyLock;

use rdm_core::document::DeclaredKeys;
use rdm_core::vocabulary::PLAN;
use rdm_core::vocabulary::{ACTIVE, IMPLEMENTS};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{
    Backlink, KindHooks, KindRegistry, KindSpec, Layout, ReferenceField, Roles,
};
use rdm_kernel::store::RelPath;

use crate::model::Plan;

/// The plan kind: one layout, `projects/{project}/plans/{plan}.md`, a title
/// and a status, and two reference fields — `implements` (the phase or task
/// the plan implements, a waypoint for backlinks) and `supersedes` (the
/// earlier plan it replaces). Its view check reads a document as a
/// [`Plan`].
///
/// It declares no `missing` hook: a missing plan reached by reference is a
/// missing document (`document not found: plan/<slug>`). The plan readers in
/// [`io`](crate::io) still raise [`Error::PlanNotFound`](crate::Error::PlanNotFound).
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::KindRegistry;
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(rdm_ext_plans::kind::PLAN_KIND).unwrap();
/// let at = kinds.classify("projects/p/plans/impl-auth.md").unwrap();
/// assert_eq!(at.label(), "plan/impl-auth");
/// ```
pub const PLAN_KIND: KindSpec = KindSpec {
    name: PLAN,
    id: "{plan}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/plans/{plan}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: false,
        ref_keys: &["slug"],
        commit: None,
        statuses: &[],
    },
    references: &[
        ReferenceField {
            field: IMPLEMENTS,
            rel: IMPLEMENTS,
            relative: "{value}",
            backlinks: Backlink::Waypoint,
            link_floor: false,
        },
        ReferenceField {
            field: "supersedes",
            rel: "supersedes",
            relative: "{value}",
            backlinks: Backlink::Hidden,
            link_floor: false,
        },
    ],
    view_check: Some(plan_check),
    hooks: KindHooks {
        declared_keys: Some(<Plan as DeclaredKeys>::declared_keys),
        ..KindHooks::NONE
    },
    parts: None,
};

/// Parses `text`, stored at `path`, as a plan: the check every read of a
/// plan file through a registry runs. A refusal carries the error loading
/// the plan would raise.
fn plan_check(path: &RelPath, text: &str) -> Result<(), ViewError> {
    rdm_core::io::parse_stored::<Plan>(path, text)
        .map(drop)
        .map_err(ViewError::new)
}

/// A registry of the plan kind alone: where this crate's own functions find
/// plan files, whatever else the host registers.
///
/// # Panics
///
/// Only if [`PLAN_KIND`] is malformed, which every test of this crate rules
/// out.
pub(crate) fn registry() -> &'static KindRegistry {
    static REGISTRY: LazyLock<KindRegistry> = LazyLock::new(|| {
        let mut registry = KindRegistry::new();
        registry
            .register(PLAN_KIND)
            .expect("the plan kind's spec is well formed");
        registry
    });
    &REGISTRY
}

/// Where plan `slug` of `project` lives: `projects/{project}/plans/{slug}.md`.
///
/// # Panics
///
/// Panics if `project` or `slug` is not a single path segment.
///
/// # Examples
///
/// ```
/// let path = rdm_ext_plans::kind::plan_path("rdm", "impl-auth");
/// assert_eq!(path.as_str(), "projects/rdm/plans/impl-auth.md");
/// ```
#[must_use]
pub fn plan_path(project: &str, slug: &str) -> RelPath {
    registry()
        .path(PLAN, ACTIVE, &[("project", project), ("plan", slug)])
        .expect("a plan path is a valid path")
}
