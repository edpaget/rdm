//! The roadmap and phase kinds: their [`KindSpec`]s, which
//! [`RoadmapsExtension`](crate::RoadmapsExtension) declares, the view checks
//! that refuse a malformed file, their `rdm describe` entries, and the paths
//! their files live at.
//!
//! The phase kind declares two aliases on its `stem`: a phase number, which
//! stands for the phase whose `phase:` field holds it, and a legacy
//! `phase-<n>-<slug>` spelling, which stands for the phase stored under it,
//! else for the bare `<slug>` phase
//! ([`legacy_phase_remainder`](rdm_core::vocabulary::legacy_phase_remainder)),
//! else for itself. The legacy alias runs one way: `<slug>` never finds a
//! `phase-<n>-<slug>` file.

use std::sync::LazyLock;

use rdm_core::document::DeclaredKeys;
use rdm_core::model::StatusNote;
use rdm_core::vocabulary::{ACTIVE, ARCHIVE, PHASE, PHASE_LEGACY, PHASE_NUMBER, ROADMAP};
use rdm_kernel::describe::{EntityInfo, FieldInfo};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{
    Alias, Backlink, KindHooks, KindRegistry, KindSpec, Layout, ReferenceField, Roles,
};
use rdm_kernel::store::RelPath;

use crate::model::{PHASE_STATUSES, Phase, PhaseStatus, Roadmap};

/// Parses `text`, stored at `path`, as a document of `T`, the check alias
/// resolution runs on every document it reads. A refusal carries the
/// [`rdm_core::error::Error`] loading the document would raise.
fn view_check<T>(path: &RelPath, text: &str) -> Result<(), ViewError>
where
    T: for<'de> serde::Deserialize<'de> + DeclaredKeys,
{
    rdm_core::io::parse_stored::<T>(path, text)
        .map(drop)
        .map_err(ViewError::new)
}

/// The roadmap kind: a roadmap file, active or archived, holding its
/// phases and dependencies as references.
pub const ROADMAP_KIND: KindSpec = KindSpec {
    name: ROADMAP,
    id: "{roadmap}",
    layouts: &[
        Layout {
            name: ACTIVE,
            template: "projects/{project}/roadmaps/{roadmap}/roadmap.md",
        },
        Layout {
            name: ARCHIVE,
            template: "projects/{project}/archive/roadmaps/{roadmap}/roadmap.md",
        },
    ],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: None,
        searchable: true,
        ref_keys: &[],
        commit: None,
        statuses: &[],
    },
    references: &[
        ReferenceField {
            field: "phases",
            rel: "contains",
            relative: "phase/{roadmap}/{value}",
            backlinks: Backlink::Hidden,
            link_floor: true,
        },
        ReferenceField {
            field: "dependencies",
            rel: "depends-on",
            relative: "roadmap/{value}",
            backlinks: Backlink::Hidden,
            link_floor: true,
        },
    ],
    view_check: Some(view_check::<Roadmap>),
    hooks: KindHooks {
        describe: Some(roadmap_entity),
        declared_keys: Some(<Roadmap as DeclaredKeys>::declared_keys),
        ..KindHooks::NONE
    },
    parts: None,
};

/// The phase kind: a phase file beside its roadmap's, named by its stem,
/// a phase number or a legacy `phase-<n>-<slug>` stem.
pub const PHASE_KIND: KindSpec = KindSpec {
    name: PHASE,
    id: "{roadmap}/{stem}",
    layouts: &[
        Layout {
            name: ACTIVE,
            template: "projects/{project}/roadmaps/{roadmap}/{stem}.md",
        },
        Layout {
            name: ARCHIVE,
            template: "projects/{project}/archive/roadmaps/{roadmap}/{stem}.md",
        },
    ],
    aliases: &[
        Alias {
            var: "stem",
            form: PHASE_NUMBER,
        },
        Alias {
            var: "stem",
            form: PHASE_LEGACY,
        },
    ],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
        ref_keys: &[],
        commit: Some("commit"),
        statuses: PHASE_STATUSES,
    },
    references: &[],
    view_check: Some(view_check::<Phase>),
    hooks: KindHooks {
        describe: Some(phase_entity),
        declared_keys: Some(<Phase as DeclaredKeys>::declared_keys),
        ..KindHooks::NONE
    },
    parts: None,
};

/// The roadmap kind's entry in `rdm describe`: its
/// [`KindHooks::describe`] hook.
#[must_use]
pub fn roadmap_entity() -> EntityInfo {
    EntityInfo {
        name: "roadmap",
        description: "An ordered sequence of phases tracking a multi-step initiative.",
        fields: vec![
            FieldInfo {
                name: "project",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Project this roadmap belongs to.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "roadmap",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Roadmap slug identifier.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "title",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Human-readable title.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "phases",
                type_name: "list of strings",
                required: true,
                enum_values: &[],
                description: "Ordered list of phase file stems.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "dependencies",
                type_name: "list of strings",
                required: false,
                enum_values: &[],
                description: "Roadmap slugs that must complete before this one.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "priority",
                type_name: "string",
                required: false,
                enum_values: &["low", "medium", "high", "critical"],
                description: "Optional priority level for the roadmap.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "tags",
                type_name: "list of strings",
                required: false,
                enum_values: &[],
                description: "Optional tags for categorization.",
                ..FieldInfo::default()
            },
        ],
    }
}

/// The phase kind's entry in `rdm describe`: its
/// [`KindHooks::describe`] hook.
#[must_use]
pub fn phase_entity() -> EntityInfo {
    EntityInfo {
        name: "phase",
        description: "A single step within a roadmap, tracked by status.",
        fields: vec![
            FieldInfo {
                name: "phase",
                type_name: "integer",
                required: true,
                enum_values: &[],
                description: "Phase number (1-based ordering).",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "title",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Human-readable title.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "status",
                type_name: "enum",
                required: true,
                enum_values: &[
                    "not-started",
                    "in-progress",
                    "needs-review",
                    "reviewed",
                    "done",
                    "blocked",
                    "wont-fix",
                ],
                description: "Current status.",
                ..FieldInfo::default()
            }
            .with_status_metadata(|s: &PhaseStatus| {
                (s.is_terminal(), s.note().map(StatusNote::flag))
            }),
            FieldInfo {
                name: "tags",
                type_name: "list of strings",
                required: false,
                enum_values: &[],
                description: "Optional tags for categorization.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "completed",
                type_name: "date (YYYY-MM-DD)",
                required: false,
                enum_values: &[],
                description: "Date the phase was completed, if applicable.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "commit",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Git commit SHA associated with phase completion, if any.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "difficulty",
                type_name: "enum",
                required: false,
                enum_values: &["trivial", "easy", "moderate", "hard"],
                description: "Estimated difficulty of the phase, if assessed.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "model",
                type_name: "enum",
                required: false,
                enum_values: &["small", "medium", "large", "frontier"],
                description: "Model tier that should run the phase, if assigned.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "blocked_reason",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Reason the phase was parked as blocked (an escalation note), if any.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "gate_override",
                type_name: "object",
                required: false,
                enum_values: &[],
                description: "An operator's recorded bypass of the reviewed transition gate (reason, actor, date), if one authorized this phase's current status.",
                ..FieldInfo::default()
            },
        ],
    }
}

/// The registry of the roadmap and phase kinds alone, over core's base
/// registry: what [`crate::io`] enumerates and places files through.
pub(crate) fn registry() -> &'static KindRegistry {
    static REGISTRY: LazyLock<KindRegistry> = LazyLock::new(|| {
        let mut registry = rdm_core::vocabulary::base_registry().clone();
        for spec in [ROADMAP_KIND, PHASE_KIND] {
            registry
                .register(spec)
                .expect("the roadmap and phase kind specs are well formed");
        }
        registry
    });
    &REGISTRY
}

/// Returns the path to a specific roadmap directory.
pub fn roadmap_dir(project: &str, roadmap: &str) -> RelPath {
    roadmap_path(project, roadmap)
        .parent()
        .expect("a roadmap file has a directory")
}

/// Returns the path to a roadmap's `roadmap.md` file.
pub fn roadmap_path(project: &str, roadmap: &str) -> RelPath {
    registry()
        .path(
            ROADMAP,
            ACTIVE,
            &[("project", project), ("roadmap", roadmap)],
        )
        .expect("a roadmap or phase path is a valid path")
}

/// Returns the path to a phase file within a roadmap directory.
pub fn phase_path(project: &str, roadmap: &str, phase_stem: &str) -> RelPath {
    registry()
        .path(
            PHASE,
            ACTIVE,
            &[
                ("project", project),
                ("roadmap", roadmap),
                ("stem", phase_stem),
            ],
        )
        .expect("a roadmap or phase path is a valid path")
}

/// Returns the path to a specific archived roadmap directory.
pub fn archived_roadmap_dir(project: &str, roadmap: &str) -> RelPath {
    archived_roadmap_path(project, roadmap)
        .parent()
        .expect("a roadmap file has a directory")
}

/// Returns the path to an archived roadmap's `roadmap.md` file.
pub fn archived_roadmap_path(project: &str, roadmap: &str) -> RelPath {
    registry()
        .path(
            ROADMAP,
            ARCHIVE,
            &[("project", project), ("roadmap", roadmap)],
        )
        .expect("a roadmap or phase path is a valid path")
}

/// Returns the path to a phase file within an archived roadmap directory.
pub fn archived_phase_path(project: &str, roadmap: &str, phase_stem: &str) -> RelPath {
    registry()
        .path(
            PHASE,
            ARCHIVE,
            &[
                ("project", project),
                ("roadmap", roadmap),
                ("stem", phase_stem),
            ],
        )
        .expect("a roadmap or phase path is a valid path")
}
