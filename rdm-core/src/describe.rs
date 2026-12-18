/// Model introspection: discover what rdm tracks and the shape of each entity.
///
/// The supporting types are the kernel's ([`rdm_kernel::describe`]),
/// re-exported here. Each kind declares its entry through its
/// [`KindHooks::describe`](crate::kind::KindHooks::describe) hook, and
/// [`all_entities`] lists the project and then every registered kind's
/// entry, so agents and tools inspect rdm's data model at runtime without
/// reading source code.
use crate::kind::KindRegistry;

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

    /// A fixture entry with a status field carrying status metadata beside
    /// fields that carry none.
    fn sprocket() -> EntityInfo {
        EntityInfo {
            name: "sprocket",
            description: "A sprocket.",
            fields: vec![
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
                    enum_values: &["open", "parked", "done"],
                    description: "Current status.",
                    ..FieldInfo::default()
                }
                .with_status_metadata(|s: &String| {
                    (s == "done", (s == "parked").then_some("reason"))
                }),
                FieldInfo {
                    name: "size",
                    type_name: "enum",
                    required: false,
                    enum_values: &["small", "large"],
                    description: "How big it is.",
                    ..FieldInfo::default()
                },
            ],
        }
    }

    /// A registry of fixture kinds whose `describe` hooks give
    /// [`widget`], [`sprocket`] and [`gadget`].
    fn described_kinds() -> KindRegistry {
        use crate::kind::Layout;
        static W: [Layout; 1] = [Layout {
            name: "active",
            template: "projects/{project}/w/{id}.md",
        }];
        static S: [Layout; 1] = [Layout {
            name: "active",
            template: "projects/{project}/s/{id}.md",
        }];
        static G: [Layout; 1] = [Layout {
            name: "active",
            template: "projects/{project}/g/{id}.md",
        }];
        let mut kinds = KindRegistry::new();
        for spec in [
            fixture("widget", &W, Some(widget)),
            fixture("sprocket", &S, Some(sprocket)),
            fixture("gadget", &G, Some(gadget)),
        ] {
            kinds.register(spec).unwrap();
        }
        kinds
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
        let entities = all_entities(&described_kinds());
        let output = format_entity_list(&entities);
        for e in &entities {
            assert!(output.contains(e.name), "missing entity: {}", e.name);
        }
    }

    #[test]
    fn non_status_fields_carry_no_status_metadata() {
        for entity in all_entities(&described_kinds()) {
            for f in &entity.fields {
                if (entity.name, f.name) == ("sprocket", "status") {
                    assert_eq!(f.terminal_values, ["done"]);
                    assert_eq!(f.value_flags.len(), 1);
                    continue;
                }
                assert!(f.terminal_values.is_empty(), "{}.{}", entity.name, f.name);
                assert!(f.value_flags.is_empty(), "{}.{}", entity.name, f.name);
            }
        }
    }

    #[test]
    fn format_entity_list_md_has_heading() {
        let entities = all_entities(&described_kinds());
        let output = format_entity_list_md(&entities);
        assert!(output.contains("## Entity Types"));
        assert!(output.contains("**project**"));
    }

    #[test]
    fn format_entity_detail_md_has_table() {
        let output = format_entity_detail_md(&sprocket());
        assert!(output.contains("## sprocket"));
        assert!(output.contains("| Field |"));
        assert!(output.contains("open, parked, done"));
    }
}
