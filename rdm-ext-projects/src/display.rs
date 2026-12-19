//! The projects extension's views: what `rdm describe`, `rdm project …` and
//! `rdm config …` print with `--format human`, `table` and `markdown`,
//! through the shared rendering framework.

/// Each command operation's output in the shared rendering vocabulary
/// ([`rdm_host::view`]), decoded from the JSON the operation returns.
pub mod view {
    use rdm_host::View;
    use serde::Deserialize;
    use serde_json::Value;

    /// One entity of `describe.show`, as far as its view reads it.
    #[derive(Deserialize)]
    struct Entity {
        name: String,
        description: String,
        #[serde(default)]
        fields: Vec<Field>,
    }

    /// One field of an entity.
    #[derive(Deserialize)]
    struct Field {
        name: String,
        type_name: String,
        required: bool,
        #[serde(default)]
        enum_values: Vec<String>,
        description: String,
        #[serde(default)]
        terminal_values: Vec<String>,
        #[serde(default)]
        value_flags: Vec<ValueFlag>,
    }

    /// A status value and the flag recording its note.
    #[derive(Deserialize)]
    struct ValueFlag {
        value: String,
        flag: String,
    }

    /// The values a field takes, with which of them are terminal and which
    /// record a note through which flag.
    fn values(field: &Field) -> String {
        let mut parts = Vec::new();
        if !field.enum_values.is_empty() {
            parts.push(field.enum_values.join(", "));
        }
        if !field.terminal_values.is_empty() {
            parts.push(format!("terminal: {}", field.terminal_values.join(", ")));
        }
        if !field.value_flags.is_empty() {
            let flags: Vec<String> = field
                .value_flags
                .iter()
                .map(|flag| format!("{} → --{}", flag.value, flag.flag))
                .collect();
            parts.push(format!("flags: {}", flags.join(", ")));
        }
        parts.join("; ")
    }

    /// `describe.show`: every entity with its description, or one entity's
    /// description over a table of its fields.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is neither an entity nor a list of
    /// them.
    pub fn describe(output: &Value) -> Result<View, serde_json::Error> {
        if output.is_array() {
            let entities: Vec<Entity> = serde_json::from_value(output.clone())?;
            return Ok(View::new().table(
                vec!["Entity".to_string(), "Description".to_string()],
                entities
                    .into_iter()
                    .map(|entity| vec![entity.name, entity.description])
                    .collect(),
                Some("No entities.".to_string()),
            ));
        }
        let entity: Entity = serde_json::from_value(output.clone())?;
        let rows = entity
            .fields
            .iter()
            .map(|field| {
                let required = if field.required {
                    "required"
                } else {
                    "optional"
                };
                vec![
                    field.name.clone(),
                    format!("{}, {required}", field.type_name),
                    values(field),
                    field.description.clone(),
                ]
            })
            .collect();
        Ok(View::new()
            .heading(1, entity.name)
            .paragraph(entity.description)
            .table(
                ["Field", "Type", "Values", "Description"]
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                rows,
                Some("No fields.".to_string()),
            ))
    }

    /// A project, as far as its views read it.
    #[derive(Deserialize)]
    struct Project {
        name: String,
        title: String,
        #[serde(default)]
        body: String,
        source: Option<Source>,
    }

    /// A project's source repository.
    #[derive(Deserialize)]
    struct Source {
        repo: String,
        default_branch: Option<String>,
    }

    /// `project.create`: the project it created.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a project.
    pub fn project_created(output: &Value) -> Result<View, serde_json::Error> {
        let project: Project = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(format!("Created project '{}'", project.name)))
    }

    /// `project.update`: the project's source as it now stands.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a project.
    pub fn project_updated(output: &Value) -> Result<View, serde_json::Error> {
        let project: Project = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(match project.source {
            Some(source) => format!(
                "Project '{}' source: {}{}",
                project.name,
                source.repo,
                source
                    .default_branch
                    .map(|branch| format!(" (branch: {branch})"))
                    .unwrap_or_default()
            ),
            None => format!("Project '{}' source cleared", project.name),
        }))
    }

    /// `project.show`: the project's title, its name and its body.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a project.
    pub fn project(output: &Value) -> Result<View, serde_json::Error> {
        let project: Project = serde_json::from_value(output.clone())?;
        let view = View::new()
            .heading(1, project.title)
            .fields([("Name", project.name)]);
        Ok(if project.body.is_empty() {
            view
        } else {
            view.body(project.body)
        })
    }

    /// `project.list`: every project's name.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of names.
    pub fn projects(output: &Value) -> Result<View, serde_json::Error> {
        let names: Vec<String> = serde_json::from_value(output.clone())?;
        Ok(if names.is_empty() {
            View::new().paragraph("No projects yet.")
        } else {
            View::new().list(names)
        })
    }

    /// A resolved configuration key.
    #[derive(Deserialize)]
    struct ConfigValue {
        key: String,
        value: String,
        source: String,
        project: Option<String>,
    }

    /// `config.get`: the value with its source, or that it is not set.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is neither a resolved key nor `null`.
    pub fn config_value(output: &Value) -> Result<View, serde_json::Error> {
        let value: Option<ConfigValue> = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(match value {
            Some(value) => format!("{}  (source: {})", value.value, value.source),
            None => "(not set)".to_string(),
        }))
    }

    /// One row of `config.list`.
    #[derive(Deserialize)]
    struct ConfigEntry {
        key: String,
        value: Option<String>,
        source: Option<String>,
        error: Option<String>,
    }

    /// `config.list`: every key, its value and where it came from.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of entries.
    pub fn config_list(output: &Value) -> Result<View, serde_json::Error> {
        let entries: Vec<ConfigEntry> = serde_json::from_value(output.clone())?;
        let rows = entries
            .into_iter()
            .map(|entry| {
                let (value, source) = match (entry.value, entry.error) {
                    (_, Some(error)) => (format!("(error: {error})"), String::new()),
                    (Some(value), None) => (value, entry.source.unwrap_or_default()),
                    (None, None) => ("(not set)".to_string(), String::new()),
                };
                vec![entry.key, value, source]
            })
            .collect();
        Ok(View::new().table(
            ["Key", "Value", "Source"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            rows,
            Some("No keys.".to_string()),
        ))
    }

    /// `config.set`: the key as set, and where.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a set key.
    pub fn config_set(output: &Value) -> Result<View, serde_json::Error> {
        let set: ConfigValue = serde_json::from_value(output.clone())?;
        let place = match &set.project {
            Some(project) => format!("project config for '{project}'"),
            None => set.source,
        };
        Ok(View::new().paragraph(format!("Set {} = {} in {place}", set.key, set.value)))
    }

    /// `verify.resolve`: the configured verification command, or
    /// `unresolved`.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a resolution.
    pub fn verify_resolve(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Resolved {
            command: Option<String>,
        }
        let resolved: Resolved = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(resolved.command.unwrap_or_else(|| "unresolved".to_string())))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rdm_host::NoSpell;
        use serde_json::json;

        #[test]
        fn a_verification_command_reads_as_itself_or_unresolved() {
            assert_eq!(
                verify_resolve(&json!({ "resolved": true, "command": "make ci" }))
                    .unwrap()
                    .text(&NoSpell),
                "make ci\n"
            );
            assert_eq!(
                verify_resolve(&json!({ "resolved": false, "command": null }))
                    .unwrap()
                    .text(&NoSpell),
                "unresolved\n"
            );
        }

        #[test]
        fn a_project_reads_as_its_title_name_and_body() {
            let project = json!({ "name": "fbm", "title": "FBM", "body": "About.\n" });
            assert_eq!(
                project_created(&project).unwrap().text(&NoSpell),
                "Created project 'fbm'\n"
            );
            assert_eq!(
                self::project(&project).unwrap().text(&NoSpell),
                "# FBM\n\nName: fbm\n\nAbout.\n"
            );
            let sourced = json!({
                "name": "fbm", "title": "FBM", "body": "",
                "source": { "repo": "r", "default_branch": "main" }
            });
            assert_eq!(
                project_updated(&sourced).unwrap().text(&NoSpell),
                "Project 'fbm' source: r (branch: main)\n"
            );
            assert_eq!(
                project_updated(&project).unwrap().text(&NoSpell),
                "Project 'fbm' source cleared\n"
            );
            assert_eq!(
                projects(&json!([])).unwrap().text(&NoSpell),
                "No projects yet.\n"
            );
            assert!(self::project(&json!([])).is_err());
        }

        #[test]
        fn a_config_value_reads_with_its_source_or_as_not_set() {
            assert_eq!(
                config_value(&json!({ "key": "k", "value": "v", "source": "repo config" }))
                    .unwrap()
                    .text(&NoSpell),
                "v  (source: repo config)\n"
            );
            assert_eq!(
                config_value(&Value::Null).unwrap().text(&NoSpell),
                "(not set)\n"
            );
            let set = |project: Option<&str>, source: &str| {
                let mut output = json!({ "key": "k", "value": "v", "source": source });
                if let Some(project) = project {
                    output["project"] = json!(project);
                }
                config_set(&output).unwrap().text(&NoSpell)
            };
            assert_eq!(set(None, "global config"), "Set k = v in global config\n");
            assert_eq!(set(None, "repo config"), "Set k = v in repo config\n");
            assert_eq!(
                set(Some("p"), "project config"),
                "Set k = v in project config for 'p'\n"
            );
            let list = config_list(&json!([
                { "key": "a", "value": "1", "source": "default" },
                { "key": "b" },
                { "key": "c", "error": "bad" }
            ]))
            .unwrap()
            .text(&NoSpell);
            assert!(list.contains("(not set)"), "{list}");
            assert!(list.contains("(error: bad)"), "{list}");
        }

        #[test]
        fn every_entity_is_a_row_and_one_is_its_field_table() {
            assert_eq!(
                describe(&json!([
                    { "name": "project", "description": "A project.", "fields": [] },
                    { "name": "task", "description": "A task.", "fields": [] }
                ]))
                .unwrap()
                .text(&NoSpell),
                "Entity   Description\nproject  A project.\ntask     A task.\n"
            );
            let task = describe(&json!({
                "name": "task",
                "description": "A task.",
                "fields": [
                    {
                        "name": "title", "type_name": "string", "required": true,
                        "enum_values": [], "description": "Its title."
                    },
                    {
                        "name": "status", "type_name": "enum", "required": false,
                        "enum_values": ["open", "done", "wont-fix"],
                        "description": "Its status.",
                        "terminal_values": ["done", "wont-fix"],
                        "value_flags": [{ "value": "wont-fix", "flag": "reason" }]
                    }
                ]
            }))
            .unwrap();
            assert_eq!(
                task.text(&NoSpell),
                "# task\n\nA task.\n\n\
                 Field   Type              Values                                                                      Description\n\
                 title   string, required                                                                              Its title.\n\
                 status  enum, optional    open, done, wont-fix; terminal: done, wont-fix; flags: wont-fix → --reason  Its status.\n"
            );
            assert!(describe(&json!("task")).is_err());
        }
    }
}
