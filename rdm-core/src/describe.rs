/// Model introspection: discover what rdm tracks and the shape of each entity.
///
/// The supporting types are the kernel's ([`rdm_kernel::describe`]),
/// re-exported here. Each kind declares its entry through its
/// [`KindHooks::describe`](crate::kind::KindHooks::describe) hook, and
/// [`all_entities`] lists the project and then every registered kind's
/// entry, so agents and tools inspect rdm's data model at runtime without
/// reading source code.
use crate::kind::KindRegistry;
use crate::model::{PhaseStatus, ReviewCommentStatus, StatusNote, TaskStatus};

pub use rdm_kernel::describe::{EntityInfo, FieldInfo, ValueFlagInfo};

/// Trait for types that can describe their schema.
pub trait Describe {
    /// Returns metadata about this entity's fields and structure.
    fn describe() -> EntityInfo;
}

impl Describe for crate::model::Project {
    fn describe() -> EntityInfo {
        EntityInfo {
            name: "project",
            description: "A project directory grouping roadmaps and tasks.",
            fields: vec![
                FieldInfo {
                    name: "name",
                    type_name: "string",
                    required: true,
                    enum_values: &[],
                    description: "Project slug identifier (used in directory names and references).",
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
                    name: "source",
                    type_name: "object",
                    required: false,
                    enum_values: &[],
                    description: "Optional source repo ({ repo, default_branch }) that rdm:src/ links in this project's documents resolve against.",
                    ..FieldInfo::default()
                },
            ],
        }
    }
}

impl Describe for crate::model::Roadmap {
    fn describe() -> EntityInfo {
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
}

impl Describe for crate::model::Phase {
    fn describe() -> EntityInfo {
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
}

impl Describe for crate::model::Task {
    fn describe() -> EntityInfo {
        EntityInfo {
            name: "task",
            description: "A standalone work item tracked by status and priority.",
            fields: vec![
                FieldInfo {
                    name: "project",
                    type_name: "string",
                    required: true,
                    enum_values: &[],
                    description: "Project this task belongs to.",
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
                        "open",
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
                .with_status_metadata(|s: &TaskStatus| {
                    (s.is_terminal(), s.note().map(StatusNote::flag))
                }),
                FieldInfo {
                    name: "priority",
                    type_name: "enum",
                    required: true,
                    enum_values: &["low", "medium", "high", "critical"],
                    description: "Priority level.",
                    ..FieldInfo::default()
                },
                FieldInfo {
                    name: "created",
                    type_name: "date (YYYY-MM-DD)",
                    required: true,
                    enum_values: &[],
                    description: "Date the task was created.",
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
                FieldInfo {
                    name: "completed",
                    type_name: "date (YYYY-MM-DD)",
                    required: false,
                    enum_values: &[],
                    description: "Date the task was completed.",
                    ..FieldInfo::default()
                },
                FieldInfo {
                    name: "commit",
                    type_name: "string",
                    required: false,
                    enum_values: &[],
                    description: "Git commit SHA that completed this task.",
                    ..FieldInfo::default()
                },
                FieldInfo {
                    name: "close_reason",
                    type_name: "string",
                    required: false,
                    enum_values: &[],
                    description: "Reason the task was closed (a retire/supersede note), if any.",
                    ..FieldInfo::default()
                },
                FieldInfo {
                    name: "gate_override",
                    type_name: "object",
                    required: false,
                    enum_values: &[],
                    description: "An operator's recorded bypass of the reviewed transition gate (reason, actor, date), if one authorized this task's current status.",
                    ..FieldInfo::default()
                },
            ],
        }
    }
}

impl Describe for crate::model::Review {
    fn describe() -> EntityInfo {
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
                    name: "comments",
                    type_name: "list of comment objects",
                    required: true,
                    enum_values: &[],
                    description: "Inline comments: id, optional doc scope (roadmap reviews only), status (see comments.status), optional applied_commit with applied_commit_repo (source or plan: the repository that commit lives in), optional text-quote anchor (quote/prefix/suffix), optional anchor_state on an anchorless comment (whole-document, or why the anchor was lost; absent means not recorded), optional intended_path (the source file an anchorless change-review comment was about), optional document (the plan-repo document an anchorless change-review comment is about, as rdm:<kind>/<id>), body, and optional reply; JSON output adds target (every comment's coarsest true link: link, level, reason, reason_note, unverified) and the review-level anchors_degraded (how many comments lost their anchor).",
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
                .with_status_metadata(|s: &ReviewCommentStatus| (s.is_terminal(), s.note().map(StatusNote::flag))),
            ],
        }
    }
}

/// The entity descriptions `rdm describe` lists: the project, then each
/// kind registered in `kinds` that declares a
/// [`describe`](crate::kind::KindHooks::describe) hook, in registry order.
///
/// # Examples
///
/// ```
/// use rdm_core::describe::{EntityInfo, all_entities};
/// use rdm_core::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
///
/// fn widget() -> EntityInfo {
///     EntityInfo { name: "widget", description: "A widget.", fields: Vec::new() }
/// }
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     hooks: KindHooks { describe: Some(widget), ..KindHooks::NONE },
///     parts: None,
/// }).unwrap();
/// let names: Vec<&str> = all_entities(&kinds).iter().map(|e| e.name).collect();
/// assert_eq!(names, ["project", "widget"]);
/// ```
#[must_use]
pub fn all_entities(kinds: &KindRegistry) -> Vec<EntityInfo> {
    std::iter::once(crate::model::Project::describe())
        .chain(
            kinds
                .kinds()
                .filter_map(|kind| kind.hooks().describe.map(|describe| describe())),
        )
        .collect()
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

/// Formats all entities as a human-readable list.
#[must_use]
pub fn format_entity_list(entities: &[EntityInfo]) -> String {
    let mut out = String::new();
    out.push_str("Entity types:\n\n");
    for e in entities {
        out.push_str(&format!("  {} — {}\n", e.name, e.description));
    }
    out.push_str("\nUse `rdm describe <entity>` to see fields.\n");
    out
}

/// Formats a single entity as a human-readable field table.
#[must_use]
pub fn format_entity_detail(entity: &EntityInfo) -> String {
    let mut out = String::new();
    out.push_str(&format!("{} — {}\n\n", entity.name, entity.description));
    out.push_str("Fields:\n\n");
    for f in &entity.fields {
        let req = if f.required { "required" } else { "optional" };
        out.push_str(&format!("  {} ({}, {})\n", f.name, f.type_name, req));
        out.push_str(&format!("    {}\n", f.description));
        if !f.enum_values.is_empty() {
            out.push_str(&format!("    values: {}\n", f.enum_values.join(", ")));
        }
        if !f.terminal_values.is_empty() {
            out.push_str(&format!("    terminal: {}\n", f.terminal_values.join(", ")));
        }
        if !f.value_flags.is_empty() {
            out.push_str(&format!(
                "    flags: {}\n",
                format_value_flags(&f.value_flags)
            ));
        }
    }
    out
}

/// Renders value flags as `blocked → --reason, …`.
fn format_value_flags(flags: &[ValueFlagInfo]) -> String {
    flags
        .iter()
        .map(|vf| format!("{} → --{}", vf.value, vf.flag))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Formats all entities as a Markdown list.
#[must_use]
pub fn format_entity_list_md(entities: &[EntityInfo]) -> String {
    let mut out = String::new();
    out.push_str("## Entity Types\n\n");
    for e in entities {
        out.push_str(&format!("- **{}** — {}\n", e.name, e.description));
    }
    out
}

/// Formats a single entity as a Markdown field table.
#[must_use]
pub fn format_entity_detail_md(entity: &EntityInfo) -> String {
    let mut out = String::new();
    out.push_str(&format!("## {}\n\n", entity.name));
    out.push_str(&format!("{}\n\n", entity.description));
    out.push_str("| Field | Type | Required | Values | Description |\n");
    out.push_str("|-------|------|----------|--------|-------------|\n");
    for f in &entity.fields {
        let req = if f.required { "yes" } else { "no" };
        let mut vals = if f.enum_values.is_empty() {
            "—".to_string()
        } else {
            f.enum_values.join(", ")
        };
        if !f.terminal_values.is_empty() {
            vals.push_str(&format!("<br>terminal: {}", f.terminal_values.join(", ")));
        }
        if !f.value_flags.is_empty() {
            vals.push_str(&format!(
                "<br>flags: {}",
                format_value_flags(&f.value_flags)
            ));
        }
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            f.name, f.type_name, req, vals, f.description
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_ref::ItemRef;
    use std::collections::HashSet;

    /// Asserts that the field names returned by `Describe` match the keys
    /// serde produces when serializing a sample value.
    ///
    /// This is a compile-time drift test: if a field is added to the struct
    /// but not to the `Describe` impl (or vice versa), this test fails.
    /// Only top-level `Describe` names are compared: a dotted name (e.g.
    /// `comments.status`) documents a nested field, which serde reports
    /// under its parent key rather than at the top level.
    fn assert_fields_match<T: serde::Serialize + Describe>(sample: &T) {
        let value = serde_json::to_value(sample).expect("sample should serialize");
        let serde_keys: HashSet<&str> = value
            .as_object()
            .expect("sample should serialize to a mapping")
            .keys()
            .map(String::as_str)
            .collect();

        let describe_keys: HashSet<&str> = T::describe()
            .fields
            .iter()
            .map(|f| f.name)
            .filter(|name| !name.contains('.'))
            .collect();

        assert_eq!(
            serde_keys,
            describe_keys,
            "serde keys and Describe fields must match for {}",
            std::any::type_name::<T>()
        );
    }

    #[test]
    fn drift_project() {
        let sample = crate::model::Project {
            name: "test".to_string(),
            title: "Test".to_string(),
            source: Some(crate::model::Source {
                repo: "https://github.com/acme/repo".to_string(),
                default_branch: Some("main".to_string()),
            }),
        };
        assert_fields_match(&sample);
    }

    #[test]
    fn drift_roadmap() {
        let sample = crate::model::Roadmap {
            project: "test".to_string(),
            roadmap: "test-roadmap".to_string(),
            title: "Test Roadmap".to_string(),
            phases: vec!["phase-1-foo".to_string()],
            dependencies: Some(vec!["other".to_string()]),
            priority: Some(crate::model::Priority::High),
            tags: Some(vec!["api".to_string()]),
        };
        assert_fields_match(&sample);
    }

    #[test]
    fn drift_phase() {
        let sample = crate::model::Phase {
            phase: 1,
            title: "Test Phase".to_string(),
            status: crate::model::PhaseStatus::Done,
            tags: Some(vec!["infra".to_string()]),
            completed: Some(chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()),
            commit: Some("abc123".to_string()),
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: Some(crate::model::Difficulty::Hard),
            model: Some(crate::model::ModelTier::Large),
            blocked_reason: Some("ambiguous acceptance criterion".to_string()),
            gate_override: Some(crate::model::GateOverride {
                reason: "operator: hotfix".to_string(),
                actor: "alice".to_string(),
                at: chrono::NaiveDate::from_ymd_opt(2026, 9, 13).unwrap(),
            }),
        };
        assert_fields_match(&sample);
    }

    #[test]
    fn drift_task() {
        let sample = crate::model::Task {
            project: "test".to_string(),
            title: "Test Task".to_string(),
            status: crate::model::TaskStatus::Open,
            priority: crate::model::Priority::High,
            created: chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            tags: Some(vec!["tag1".to_string()]),
            completed: Some(chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()),
            commit: Some("abc123".to_string()),
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: Some("superseded by task/other".to_string()),
            gate_override: Some(crate::model::GateOverride {
                reason: "operator: hotfix".to_string(),
                actor: "alice".to_string(),
                at: chrono::NaiveDate::from_ymd_opt(2026, 9, 13).unwrap(),
            }),
        };
        assert_fields_match(&sample);
    }

    // Not named `drift_review` like its siblings: in the review domain
    // "drift" means anchor drift, and this test checks serde/Describe
    // field agreement, not anchors.
    #[test]
    fn describe_review_fields_match() {
        let sample = crate::model::Review {
            id: "2026-07-01-1430-a1b2".to_string(),
            author: "ed".to_string(),
            target: crate::model::ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            state: crate::model::ReviewState::Submitted,
            verdict: Some(crate::model::Verdict::RequestChanges),
            created: chrono::Utc::now(),
            submitted: Some(chrono::Utc::now()),
            created_commit: Some("abc123".to_string()),
            comments: vec![],
            implements: None,
            change_branch: None,
            // Set so the optional key is serialized and compared against
            // the described `follows` field.
            follows: Some("2026-06-30-0900-c3d4".to_string()),
        };
        assert_fields_match(&sample);
    }

    #[test]
    fn describe_review_comment_status_covers_every_variant() {
        use crate::model::ReviewCommentStatus;
        use std::str::FromStr;
        let entity = crate::model::Review::describe();
        let field = entity
            .fields
            .iter()
            .find(|f| f.name == "comments.status")
            .expect("review describes comments.status");
        let parsed: Vec<ReviewCommentStatus> = field
            .enum_values
            .iter()
            .map(|v| ReviewCommentStatus::from_str(v).expect("value parses"))
            .collect();
        // Exhaustive: adding a variant fails to compile this match until it
        // is added to the list below, and so must be described.
        let variants = |s: ReviewCommentStatus| match s {
            ReviewCommentStatus::Open
            | ReviewCommentStatus::Addressed
            | ReviewCommentStatus::WontFix => {}
        };
        for status in [
            ReviewCommentStatus::Open,
            ReviewCommentStatus::Addressed,
            ReviewCommentStatus::WontFix,
        ] {
            variants(status);
            assert!(parsed.contains(&status), "{status} missing");
        }
        assert_eq!(parsed.len(), 3, "no duplicate or extra values");
    }

    /// A kind named `name`, stored under `layouts`, whose `describe` hook
    /// is `describe`.
    fn fixture(
        name: &'static str,
        layouts: &'static [crate::kind::Layout],
        describe: Option<fn() -> EntityInfo>,
    ) -> crate::kind::KindSpec {
        use crate::kind::{KindHooks, KindSpec, Roles};
        KindSpec {
            name,
            id: "{id}",
            layouts,
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks {
                describe,
                ..KindHooks::NONE
            },
            parts: None,
        }
    }

    fn gadget() -> EntityInfo {
        EntityInfo {
            name: "gadget",
            description: "A gadget.",
            fields: Vec::new(),
        }
    }

    fn widget() -> EntityInfo {
        EntityInfo {
            name: "widget",
            description: "A widget.",
            fields: Vec::new(),
        }
    }

    #[test]
    fn all_entities_lists_the_project_then_each_kind_hook_in_registry_order() {
        use crate::kind::Layout;
        static W: [Layout; 1] = [Layout {
            name: "active",
            template: "projects/{project}/w/{id}.md",
        }];
        static SILENT: [Layout; 1] = [Layout {
            name: "active",
            template: "projects/{project}/silent/{id}.md",
        }];
        static G: [Layout; 1] = [Layout {
            name: "active",
            template: "projects/{project}/g/{id}.md",
        }];
        let mut kinds = KindRegistry::new();
        // Registered widget-first under other names, so the order read back
        // is the registry's, not the entries' names.
        for spec in [
            fixture("w", &W, Some(widget)),
            fixture("silent", &SILENT, None),
            fixture("g", &G, Some(gadget)),
        ] {
            kinds.register(spec).unwrap();
        }
        let names: Vec<&str> = all_entities(&kinds).iter().map(|e| e.name).collect();
        assert_eq!(names, ["project", "widget", "gadget"]);
        let names: Vec<&str> = all_entities(&KindRegistry::new())
            .iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["project"]);
    }

    #[test]
    fn format_entity_list_contains_all_names() {
        let entities = all_entities(crate::builtin_kinds::builtin());
        let output = format_entity_list(&entities);
        for e in &entities {
            assert!(output.contains(e.name), "missing entity: {}", e.name);
        }
    }

    #[test]
    fn format_entity_detail_shows_fields() {
        let entity = crate::model::Task::describe();
        let output = format_entity_detail(&entity);
        assert!(output.contains("task"));
        assert!(output.contains("status"));
        assert!(output.contains("priority"));
        assert!(
            output.contains("open, in-progress, needs-review, reviewed, done, blocked, wont-fix")
        );
        assert!(output.contains("    terminal: done, wont-fix\n"));
        assert!(output.contains("    flags: blocked → --reason, wont-fix → --reason\n"));
    }

    /// The field `name` of `entity`.
    fn field(entity: &EntityInfo, name: &str) -> FieldInfo {
        entity
            .fields
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("{} describes {name}", entity.name))
            .clone()
    }

    /// Asserts `field`'s enum values are exactly `variants` (as strings), its
    /// `terminal_values` exactly the terminal ones, and its `value_flags`
    /// exactly the ones with a note.
    fn assert_status_metadata<S: std::fmt::Display>(
        field: &FieldInfo,
        variants: &[S],
        meta: impl Fn(&S) -> (bool, Option<crate::model::StatusNote>),
    ) {
        let names: Vec<String> = variants.iter().map(ToString::to_string).collect();
        assert_eq!(field.enum_values, names.as_slice(), "{}", field.name);
        let terminal: Vec<String> = variants
            .iter()
            .filter(|s| meta(s).0)
            .map(ToString::to_string)
            .collect();
        assert_eq!(field.terminal_values, terminal, "{}", field.name);
        let flags: Vec<(String, &str)> = variants
            .iter()
            .filter_map(|s| meta(s).1.map(|n| (s.to_string(), n.flag())))
            .collect();
        let got: Vec<(String, &str)> = field
            .value_flags
            .iter()
            .map(|vf| (vf.value.to_string(), vf.flag))
            .collect();
        assert_eq!(got, flags, "{}", field.name);
    }

    #[test]
    fn phase_status_metadata_matches_the_status_type() {
        use crate::model::PhaseStatus as S;
        // Exhaustive: a new variant fails to compile here until listed.
        let _ = |s: S| match s {
            S::NotStarted
            | S::InProgress
            | S::NeedsReview
            | S::Reviewed
            | S::Done
            | S::Blocked
            | S::WontFix => {}
        };
        let all = [
            S::NotStarted,
            S::InProgress,
            S::NeedsReview,
            S::Reviewed,
            S::Done,
            S::Blocked,
            S::WontFix,
        ];
        let f = field(&crate::model::Phase::describe(), "status");
        assert_status_metadata(&f, &all, |s| (s.is_terminal(), s.note()));
        assert_eq!(f.terminal_values, vec!["done", "wont-fix"]);
    }

    #[test]
    fn task_status_metadata_matches_the_status_type() {
        use crate::model::TaskStatus as S;
        let _ = |s: S| match s {
            S::Open
            | S::InProgress
            | S::NeedsReview
            | S::Reviewed
            | S::Done
            | S::Blocked
            | S::WontFix => {}
        };
        let all = [
            S::Open,
            S::InProgress,
            S::NeedsReview,
            S::Reviewed,
            S::Done,
            S::Blocked,
            S::WontFix,
        ];
        let f = field(&crate::model::Task::describe(), "status");
        assert_status_metadata(&f, &all, |s| (s.is_terminal(), s.note()));
    }

    #[test]
    fn review_comment_status_metadata_matches_the_status_type() {
        use crate::model::ReviewCommentStatus as S;
        let _ = |s: S| match s {
            S::Open | S::Addressed | S::WontFix => {}
        };
        let all = [S::Open, S::Addressed, S::WontFix];
        let f = field(&crate::model::Review::describe(), "comments.status");
        assert_status_metadata(&f, &all, |s| (s.is_terminal(), s.note()));
        assert_eq!(
            f.value_flags,
            vec![ValueFlagInfo {
                value: "addressed",
                flag: "applied-commit"
            }]
        );
    }

    #[test]
    fn non_status_fields_carry_no_status_metadata() {
        for entity in all_entities(crate::builtin_kinds::builtin()) {
            for f in &entity.fields {
                if matches!(
                    (entity.name, f.name),
                    ("phase" | "task", "status") | ("review", "comments.status")
                ) {
                    continue;
                }
                assert!(f.terminal_values.is_empty(), "{}.{}", entity.name, f.name);
                assert!(f.value_flags.is_empty(), "{}.{}", entity.name, f.name);
            }
        }
    }

    #[test]
    fn format_entity_list_md_has_heading() {
        let entities = all_entities(crate::builtin_kinds::builtin());
        let output = format_entity_list_md(&entities);
        assert!(output.contains("## Entity Types"));
        assert!(output.contains("**project**"));
    }

    #[test]
    fn format_entity_detail_md_has_table() {
        let entity = crate::model::Phase::describe();
        let output = format_entity_detail_md(&entity);
        assert!(output.contains("## phase"));
        assert!(output.contains("| Field |"));
        assert!(
            output.contains(
                "not-started, in-progress, needs-review, reviewed, done, blocked, wont-fix"
            )
        );
    }
}
