//! The command reference the CLI usage guide ends with: each registered
//! operation beside the command that runs it.

/// The operations registered with an rdm, each with the command that runs
/// it, for the CLI usage guide's `## Command reference` section.
///
/// The emitter does not know which command runs an operation; the adapter
/// that built the host does, and fills this in. An empty reference (the
/// [`Default`]) renders no section, so the guide is what the template alone
/// renders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandReference {
    /// One entry per registered operation, in any order: the section sorts
    /// them.
    pub entries: Vec<ReferenceEntry>,
}

/// One registered operation and the command that runs it, as the
/// adapter's command reference hands it over in the call context
/// ([`rdm_host::adapter::COMMANDS_CONTEXT`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ReferenceEntry {
    /// The operation's name, such as `roadmap.create`.
    pub operation: String,
    /// The command words after `rdm` that run it, such as `"roadmap create"`
    /// or `"list"`; `None` when no command runs it, so it is reached only
    /// through `rdm op call`.
    pub command: Option<String>,
}

impl CommandReference {
    /// The `## Command reference` section, ending with a newline, or the
    /// empty string when there are no entries.
    ///
    /// One line per entry with a command, sorted by command, then one line
    /// naming every operation with no command, sorted (left out when there
    /// is none).
    pub(crate) fn render(&self) -> String {
        if self.entries.is_empty() {
            return String::new();
        }
        let mut commands: Vec<(&str, &str)> = Vec::new();
        let mut uncommanded: Vec<&str> = Vec::new();
        for entry in &self.entries {
            match &entry.command {
                Some(command) => commands.push((command, &entry.operation)),
                None => uncommanded.push(&entry.operation),
            }
        }
        commands.sort_unstable();
        uncommanded.sort_unstable();
        let mut out = String::from(
            "## Command reference\n\nGenerated from the operations registered with this rdm, each \
             beside the command that runs it; `rdm <command> --help` lists a command's \
             arguments.\n\n",
        );
        for (command, operation) in commands {
            out.push_str(&format!("- `rdm {command}` — `{operation}`\n"));
        }
        if !uncommanded.is_empty() {
            let names: Vec<String> = uncommanded.iter().map(|op| format!("`{op}`")).collect();
            out.push_str(&format!(
                "- No command of its own; run with `rdm op call <operation> --input '<json>'`: {}\n",
                names.join(", ")
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(operation: &str, command: Option<&str>) -> ReferenceEntry {
        ReferenceEntry {
            operation: operation.to_string(),
            command: command.map(str::to_string),
        }
    }

    #[test]
    fn an_empty_reference_renders_nothing() {
        assert_eq!(CommandReference::default().render(), "");
    }

    #[test]
    fn entries_render_in_command_order_with_the_op_call_line_last() {
        let reference = CommandReference {
            entries: vec![
                entry("task.list", Some("task list")),
                entry("doc.list", None),
                entry("roadmap.overview", Some("list")),
                entry("edge.list", None),
                entry("roadmap.create", Some("roadmap create")),
            ],
        };
        let rendered = reference.render();
        let lines: Vec<&str> = rendered.lines().skip(4).collect();
        assert_eq!(
            lines,
            [
                "- `rdm list` — `roadmap.overview`",
                "- `rdm roadmap create` — `roadmap.create`",
                "- `rdm task list` — `task.list`",
                "- No command of its own; run with `rdm op call <operation> --input '<json>'`: \
                 `doc.list`, `edge.list`",
            ]
        );
        assert!(rendered.ends_with("`edge.list`\n"));
    }

    #[test]
    fn every_entry_having_a_command_renders_no_op_call_line() {
        let reference = CommandReference {
            entries: vec![entry("task.list", Some("task list"))],
        };
        assert_eq!(
            reference.render().lines().last(),
            Some("- `rdm task list` — `task.list`")
        );
    }
}
