//! The projects extension's views: what `rdm describe` prints with
//! `--format human` and `--format markdown`, through the shared rendering
//! framework.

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

    #[cfg(test)]
    mod tests {
        use super::*;
        use rdm_host::NoSpell;
        use serde_json::json;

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
