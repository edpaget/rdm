//! The `run` kind's declaration: what [`RunsExtension`](crate::RunsExtension)
//! registers on its host.

use std::sync::LazyLock;

use rdm_core::builtin_kinds::ACTIVE;
use rdm_core::kernel::error::ViewError;
use rdm_core::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_core::store::RelPath;

use crate::model::Run;

/// The run-record kind's name.
pub const RUN: &str = "run";

/// The run-record kind: one layout, `projects/{project}/runs/{run}.md`, no
/// title and no reference fields. Its view check reads a document as a
/// [`Run`].
///
/// # Examples
///
/// ```
/// use rdm_core::kind::KindRegistry;
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(rdm_ext_runs::kind::RUN_KIND).unwrap();
/// let at = kinds.classify("projects/p/runs/2026-09-24-1530-a1b2.md").unwrap();
/// assert_eq!(at.label(), "run/2026-09-24-1530-a1b2");
/// ```
pub const RUN_KIND: KindSpec = KindSpec {
    name: RUN,
    id: "{run}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/runs/{run}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: Some("status"),
        searchable: false,
        ref_keys: &[],
        commit: None,
        statuses: &[],
    },
    references: &[],
    view_check: Some(run_check),
    hooks: KindHooks::NONE,
    parts: None,
};

/// Parses `text`, stored at `path`, as a run record. A refusal carries the
/// error loading the run would raise.
fn run_check(path: &RelPath, text: &str) -> Result<(), ViewError> {
    rdm_core::io::parse_stored::<Run>(path, text)
        .map(drop)
        .map_err(ViewError::new)
}

/// A registry of the run kind alone: where this crate's own functions find
/// run files, whatever else the host registers.
///
/// # Panics
///
/// Only if [`RUN_KIND`] is malformed, which every test of this crate rules
/// out.
pub(crate) fn registry() -> &'static KindRegistry {
    static REGISTRY: LazyLock<KindRegistry> = LazyLock::new(|| {
        let mut registry = KindRegistry::new();
        registry
            .register(RUN_KIND)
            .expect("the run kind's spec is well formed");
        registry
    });
    &REGISTRY
}
