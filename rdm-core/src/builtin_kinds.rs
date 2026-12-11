//! The kinds rdm itself stores, registered on the generic
//! [kind registry](crate::kind).
//!
//! Each kind of plan document — roadmap, phase, task, plan, review and run —
//! is declared here as a [`KindSpec`](crate::kind::KindSpec): where its files live (an `active`
//! layout, and for roadmaps and their phases an `archive` layout too), its
//! ID, the phase-number alias, its presentation roles and its reference
//! fields. [`builtin`](crate::builtin_kinds::builtin) is the registry holding
//! all six.
//!
//! A project is not a kind: it is the scope every layout binds as
//! `{project}`, and `project.md` and `rdm.toml` stay where
//! [`paths`](crate::paths) puts them.

use std::sync::LazyLock;

use crate::document::DeclaredKeys;
use crate::error::Result;
use crate::kind::{Alias, AliasForm, KindRegistry, KindSpec, Layout, Parts, ReferenceField, Roles};
use crate::model::{Phase, Plan, Review, Roadmap, Run, Task};
use crate::store::RelPath;

/// The roadmap kind's name.
pub const ROADMAP: &str = "roadmap";
/// The phase kind's name.
pub const PHASE: &str = "phase";
/// The task kind's name.
pub const TASK: &str = "task";
/// The implementation-plan kind's name.
pub const PLAN: &str = "plan";
/// The review kind's name.
pub const REVIEW: &str = "review";
/// The run-record kind's name.
pub const RUN: &str = "run";

/// The `implements` reference field of plans and reviews, and the relation
/// its entries express.
pub const IMPLEMENTS: &str = "implements";

/// The name reserved for code-change review targets (`change/<sha>`): never
/// a kind, so never a link.
pub const CHANGE: &str = "change";

/// What [`CHANGE`] names, for a link that names it.
const CHANGE_NOTE: &str = "a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>";

/// The layout of every kind's live documents.
pub const ACTIVE: &str = "active";
/// The layout of archived roadmaps and their phases.
pub const ARCHIVE: &str = "archive";

/// Parses `text`, stored at `path`, as a document of `T`, the check alias
/// resolution runs on every document it reads.
fn view_check<T>(path: &RelPath, text: &str) -> Result<()>
where
    T: for<'de> serde::Deserialize<'de> + DeclaredKeys,
{
    crate::io::parse_stored::<T>(path, text).map(drop)
}

/// Parses `text`, stored at `path`, as a review and checks its stored
/// target identity: what loading a review checks.
fn review_check(path: &RelPath, text: &str) -> Result<()> {
    crate::io::parse_stored::<Review>(path, text)?
        .frontmatter
        .target
        .validate_stored_identity()
}

static ROADMAP_KIND: KindSpec = KindSpec {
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
    },
    references: &[
        ReferenceField {
            field: "phases",
            rel: "contains",
            relative: "phase/{roadmap}/{value}",
        },
        ReferenceField {
            field: "dependencies",
            rel: "depends-on",
            relative: "roadmap/{value}",
        },
    ],
    view_check: Some(view_check::<Roadmap>),
    parts: None,
};

static PHASE_KIND: KindSpec = KindSpec {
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
    aliases: &[Alias {
        var: "stem",
        form: AliasForm::U32,
        field: "phase",
    }],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
    },
    references: &[],
    view_check: Some(view_check::<Phase>),
    parts: None,
};

static TASK_KIND: KindSpec = KindSpec {
    name: TASK,
    id: "{task}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/tasks/{task}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
    },
    references: &[],
    view_check: Some(view_check::<Task>),
    parts: None,
};

static PLAN_KIND: KindSpec = KindSpec {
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
    },
    references: &[
        ReferenceField {
            field: IMPLEMENTS,
            rel: IMPLEMENTS,
            relative: "{value}",
        },
        ReferenceField {
            field: "supersedes",
            rel: "supersedes",
            relative: "{value}",
        },
    ],
    view_check: Some(view_check::<Plan>),
    parts: None,
};

static REVIEW_KIND: KindSpec = KindSpec {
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
    },
    references: &[ReferenceField {
        field: IMPLEMENTS,
        rel: IMPLEMENTS,
        relative: "{value}",
    }],
    view_check: Some(review_check),
    parts: Some(Parts {
        field: "comments",
        number: "id",
        body: "body",
    }),
};

static RUN_KIND: KindSpec = KindSpec {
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
    },
    references: &[],
    view_check: Some(view_check::<Run>),
    parts: None,
};

static BUILTIN: LazyLock<KindRegistry> = LazyLock::new(|| {
    let mut registry = KindRegistry::new();
    for spec in [
        ROADMAP_KIND,
        PHASE_KIND,
        TASK_KIND,
        PLAN_KIND,
        REVIEW_KIND,
        RUN_KIND,
    ] {
        registry
            .register(spec)
            .expect("every builtin kind spec is well formed");
    }
    registry
        .reserve(CHANGE, CHANGE_NOTE)
        .expect("no builtin kind is named change");
    registry
});

/// The registry of the kinds rdm stores, built once per process, with
/// [`CHANGE`] reserved.
///
/// To register another kind alongside them, register it on a clone.
///
/// # Panics
///
/// Only if a builtin kind spec is malformed, which a unit test rules out.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::{ACTIVE, PHASE, builtin};
///
/// let path = builtin()
///     .path(PHASE, ACTIVE, &[("project", "p"), ("roadmap", "r"), ("stem", "phase-1-a")])
///     .unwrap();
/// assert_eq!(path.as_str(), "projects/p/roadmaps/r/phase-1-a.md");
/// assert_eq!(builtin().classify(path.as_str()).unwrap().label(), "phase/r/phase-1-a");
/// ```
#[must_use]
pub fn builtin() -> &'static KindRegistry {
    &BUILTIN
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::doc::every_kind_support::store_with_every_kind;
    use crate::store::{DirEntryKind, MemoryStore, Store};

    /// Every file under `dir` in `store`, recursively.
    fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<String>) {
        for entry in store.list(dir).unwrap() {
            let path = dir.join(&entry.name).unwrap();
            match entry.kind {
                DirEntryKind::Dir => files_under(store, &path, files),
                DirEntryKind::File => files.push(path.as_str().to_string()),
            }
        }
    }

    #[test]
    fn every_builtin_name_constant_is_registered() {
        let names: Vec<&str> = builtin().kinds().map(|kind| kind.name()).collect();
        assert_eq!(names, [ROADMAP, PHASE, TASK, PLAN, REVIEW, RUN]);
        for kind in builtin().kinds() {
            let layouts: Vec<&str> = kind.layouts().iter().map(|l| l.name).collect();
            let expected: &[&str] = if matches!(kind.name(), ROADMAP | PHASE) {
                &[ACTIVE, ARCHIVE]
            } else {
                &[ACTIVE]
            };
            assert_eq!(layouts, expected, "{}", kind.name());
        }
    }

    #[test]
    fn every_builtin_kind_registers_with_its_parts() {
        for kind in builtin().kinds() {
            let expected = (kind.name() == REVIEW).then_some(Parts {
                field: "comments",
                number: "id",
                body: "body",
            });
            assert_eq!(kind.parts().copied(), expected, "{}", kind.name());
        }
        for name in [PLAN, REVIEW] {
            let implements = builtin().kind(name).unwrap().reference(IMPLEMENTS).unwrap();
            assert_eq!(implements.rel, IMPLEMENTS, "{name}");
        }
    }

    #[test]
    fn builtin_paths_round_trip_through_classify() {
        let values = [
            ("project", "p"),
            ("roadmap", "r"),
            ("stem", "phase-1-a"),
            ("task", "t"),
            ("plan", "pl"),
            ("review", "2026-07-01-1430-a1b2"),
            ("run", "2026-09-24-1530-a1b2"),
        ];
        for kind in builtin().kinds() {
            for layout in kind.layouts() {
                let path = builtin()
                    .path(kind.name(), layout.name, &values)
                    .unwrap_or_else(|| panic!("{} {}", kind.name(), layout.name));
                let at = builtin().classify(path.as_str()).unwrap();
                assert_eq!(at.kind(), kind.name(), "{path}");
                assert_eq!(at.layout(), layout.name, "{path}");
                for (var, value) in at.bindings() {
                    assert_eq!(Some(value.as_str()), values_of(&values, var), "{path}");
                }
            }
        }
    }

    fn values_of<'a>(values: &[(&str, &'a str)], var: &str) -> Option<&'a str> {
        values.iter().find(|(k, _)| *k == var).map(|(_, v)| *v)
    }

    #[test]
    fn every_document_rdm_writes_is_enumerated_through_a_registered_kind() {
        use crate::ops::{phase, plan, reviews, roadmap, runs, task};

        let (store, ids_written) = store_with_every_kind();
        let p = [("project", "p")];
        let labels = |kind: &str, layout: &str, bound: &[(&str, &str)]| -> Vec<String> {
            builtin()
                .enumerate(&store, kind, Some(layout), bound)
                .unwrap()
                .into_iter()
                .map(|found| found.at.label())
                .collect()
        };
        let live = [("project", "p"), ("roadmap", "live")];
        let old = [("project", "p"), ("roadmap", "old")];
        assert_eq!(labels(ROADMAP, ACTIVE, &p), ["roadmap/live"]);
        assert_eq!(labels(ROADMAP, ARCHIVE, &p), ["roadmap/old"]);
        assert_eq!(labels(PHASE, ACTIVE, &live), ["phase/live/phase-1-first"]);
        assert_eq!(labels(PHASE, ARCHIVE, &old), ["phase/old/phase-1-first"]);
        assert_eq!(labels(TASK, ACTIVE, &p), ["task/fix-it"]);
        assert_eq!(labels(PLAN, ACTIVE, &p), ["plan/fix-it-plan"]);
        assert_eq!(
            labels(REVIEW, ACTIVE, &p),
            [format!("review/{}", ids_written.review)]
        );
        assert_eq!(
            labels(RUN, ACTIVE, &p),
            [format!("run/{}", ids_written.run)]
        );

        // Together the kinds account for every document but `project.md`.
        let mut enumerated = BTreeSet::new();
        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                assert!(enumerated.insert(found.path.as_str().to_string()));
            }
        }
        let mut written = Vec::new();
        files_under(&store, &RelPath::new("projects").unwrap(), &mut written);
        let written: BTreeSet<String> = written
            .into_iter()
            .filter(|path| path.ends_with(".md") && path != "projects/p/project.md")
            .collect();
        assert_eq!(enumerated, written);

        // The typed lists return the same documents.
        let roadmaps = |docs: Vec<crate::document::Document<crate::model::Roadmap>>| {
            docs.into_iter()
                .map(|doc| doc.frontmatter.roadmap)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            roadmaps(roadmap::list_roadmaps(&store, "p", None, None).unwrap()),
            ["live"]
        );
        assert_eq!(
            roadmaps(roadmap::list_archived_roadmaps(&store, "p").unwrap()),
            ["old"]
        );
        assert_eq!(
            ids(phase::list_phases(&store, "p", "live").unwrap()),
            ["phase-1-first"]
        );
        assert_eq!(
            ids(roadmap::list_archived_phases(&store, "p", "old").unwrap()),
            ["phase-1-first"]
        );
        assert_eq!(ids(task::list_tasks(&store, "p").unwrap()), ["fix-it"]);
        assert_eq!(ids(plan::list_plans(&store, "p").unwrap()), ["fix-it-plan"]);
        assert_eq!(
            ids(reviews::list_reviews(&store, "p").unwrap()),
            [ids_written.review]
        );
        assert_eq!(
            ids(runs::list_runs(&store, "p").unwrap()),
            [ids_written.run]
        );
    }

    /// The ids of a typed list.
    fn ids<T>(list: Vec<(String, T)>) -> Vec<String> {
        list.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn every_builtin_document_classifies_to_a_doc_ref_its_kind_accepts() {
        let (store, _) = store_with_every_kind();
        let mut seen = 0;
        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                let at = &found.at;
                let doc = at.doc_ref();
                assert_eq!(builtin().doc_ref(at.kind(), at.id()), Some(doc.clone()));
                if at.layout() == kind.layouts()[0].name {
                    let project = at.var("project").unwrap();
                    assert_eq!(builtin().doc_path(&doc, project), Some(found.path.clone()));
                }
                seen += 1;
            }
        }
        assert!(seen >= 8, "{seen}");
    }

    #[test]
    fn change_is_reserved_and_never_a_kind() {
        assert!(builtin().kind(CHANGE).is_none());
        assert_eq!(builtin().reserved(CHANGE), Some(CHANGE_NOTE));
    }

    #[test]
    fn declared_reference_fields_expand_bare_entries() {
        let roadmap = builtin().kind(ROADMAP).unwrap();
        let r = [("roadmap", "auth")];
        assert_eq!(
            roadmap
                .reference("phases")
                .unwrap()
                .relative_ref(&r, "phase-1-a")
                .as_deref(),
            Some("phase/auth/phase-1-a")
        );
        assert_eq!(roadmap.reference("phases").unwrap().rel, "contains");
        assert_eq!(
            roadmap
                .reference("dependencies")
                .unwrap()
                .relative_ref(&r, "beta")
                .as_deref(),
            Some("roadmap/beta")
        );
        for kind in [PLAN, REVIEW] {
            let implements = builtin().kind(kind).unwrap().reference("implements");
            assert_eq!(
                implements.unwrap().relative_ref(&[], "task/fix").as_deref(),
                Some("task/fix"),
                "{kind}"
            );
        }
        assert!(
            builtin()
                .kind(REVIEW)
                .unwrap()
                .reference("target")
                .is_none()
        );
    }

    #[test]
    fn the_phase_alias_is_a_u32_on_the_stem() {
        let phase = builtin().kind(PHASE).unwrap();
        for value in ["1", "+2", "0"] {
            assert_eq!(
                phase.alias_for("stem", value).map(|a| a.field),
                Some("phase"),
                "{value}"
            );
        }
        for value in ["4294967296", "phase-1-a", "-1", ""] {
            assert!(phase.alias_for("stem", value).is_none(), "{value}");
        }
    }
}
