//! The `run` kind's declaration: what [`RunsExtension`](crate::RunsExtension)
//! registers on its host.

use std::sync::LazyLock;

use rdm_core::document::DeclaredKeys;
use rdm_core::vocabulary::ACTIVE;
use rdm_kernel::describe::{EntityInfo, FieldInfo};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::store::RelPath;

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
/// use rdm_kernel::kind::KindRegistry;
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
    hooks: KindHooks {
        describe: Some(run_entity),
        declared_keys: Some(<Run as DeclaredKeys>::declared_keys),
        ..KindHooks::NONE
    },
    parts: None,
};

/// The run record's entry in `rdm describe`: the run kind's
/// [`describe`](rdm_kernel::kind::KindHooks::describe) hook.
#[must_use]
pub fn run_entity() -> EntityInfo {
    EntityInfo {
        name: "run",
        description: "A record of one autonomous-lane run: which driver drove which roadmap or task, in which sessions, and each dispatched unit's time window and outcome.",
        fields: vec![
            FieldInfo {
                name: "id",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Timestamp-based identifier, unique within the project (also the file stem under runs/).",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "project",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Project this run belongs to.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "driver",
                type_name: "enum",
                required: true,
                enum_values: &["autopilot", "dispatch-phase"],
                description: "Which lane driver opened the run.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "roadmap",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Slug of the roadmap the run drives. Exactly one of roadmap / task is present; not validated on load, so a run whose roadmap was deleted still loads.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "task",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Slug of the task the run drives. Exactly one of roadmap / task is present.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "session_uuid",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Raw uuid of the Claude Code session that recorded the run (from --session-uuid, else CLAUDE_CODE_SESSION_ID). Absent when neither was set.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "session_uuids",
                type_name: "list of string",
                required: false,
                enum_values: &[],
                description: "Sessions of the run that its host noted (from --session-uuids, else RDM_RUN_SESSION_UUIDS), in the order first seen. One without a transcript of Claude Code is reported as not counted. A run with neither this nor session_uuid cannot be joined to spend.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "args",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Free-form invocation arguments of the driver.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "status",
                type_name: "enum",
                required: true,
                enum_values: &["open", "closed", "abandoned"],
                description: "Lifecycle status. A run is open until closed or abandoned; an open run is reported as incomplete.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "started",
                type_name: "datetime (RFC 3339)",
                required: true,
                enum_values: &[],
                description: "When the run was recorded.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "ended",
                type_name: "datetime (RFC 3339)",
                required: false,
                enum_values: &[],
                description: "When the run was closed or abandoned; absent while open.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "stop_reason",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Why the run stopped; absent while open.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "units",
                type_name: "list of {unit, attempt, started, ended, outcome}",
                required: true,
                enum_values: &[],
                description: "Dispatched units in start order: phase stem (or task slug), 1-based attempt ordinal per unit, start time, and — once ended — end time and free-form outcome. A unit without an end time is incomplete.",
                ..FieldInfo::default()
            },
        ],
    }
}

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
