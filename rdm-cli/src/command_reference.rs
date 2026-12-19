//! Which command runs each registered operation: the adapter's command
//! reference, which a generated command whose `command` hint asks for it
//! receives in the call context ([`rdm_host::adapter::COMMANDS_CONTEXT`]),
//! and which the CLI usage guide's `## Command reference` lists (`rdm
//! agent-config` in instruction mode).
//!
//! An operation cannot know this: it is the adapter's knowledge. An
//! operation [`generated::Surface`] generates a command for — a trusted
//! executable's, or a built-in's that opts in — is that command; any other
//! built-in operation is served by the derived CLI, as `rdm <group> <verb>`.

use clap::Command;
use rdm_host::ExtensionHost;
use serde::Serialize;

use crate::{extensions, generated};

/// One registered operation and the command that runs it: `None` (`null`)
/// when no command does, so it is reached only through `rdm op call`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    /// The operation's name, such as `roadmap.create`.
    pub(crate) operation: String,
    /// The command words after `rdm` that run it, such as `"roadmap
    /// create"` or `"list"`.
    pub(crate) command: Option<String>,
}

/// Every operation registered with `host`, in registration order, with the
/// command that runs it beside the `derived` CLI.
///
/// An operation the surface generates runs as its generated command. Any
/// other built-in extension's operation runs as `<group> <verb>` when the
/// derived CLI — with the first-party commands in place — has that
/// command, else through `rdm op call` only, as does an executable's
/// operation that is not generated.
pub(crate) fn command_reference(host: &ExtensionHost<'_>, derived: &Command) -> Vec<Entry> {
    let builtin = extensions::builtin_names();
    let surface = generated::Surface::new(host, derived, &builtin);
    let augmented = surface.augment(derived.clone());
    host.operations()
        .into_iter()
        .map(|(extension, spec)| {
            let generated = surface
                .commands()
                .find(|(op, _)| op.extension == extension && op.spec.name == spec.name)
                .map(|(_, command)| command);
            let command = match generated {
                Some(command) => Some(command),
                None if builtin.contains(extension) => derived_command(&spec.name, &augmented),
                None => None,
            };
            Entry {
                operation: spec.name.clone(),
                command,
            }
        })
        .collect()
}

/// The derived command that serves the built-in operation `name`.
fn derived_command(name: &str, derived: &Command) -> Option<String> {
    let (group, verb) = name.split_once('.')?;
    derived
        .find_subcommand(group)?
        .find_subcommand(verb)
        .map(|_| format!("{group} {verb}"))
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;
    use crate::Cli;

    /// The built-in operations no derived command serves: the kernel's
    /// queries, and the models, gates, reviews, worktrees, roadmaps and
    /// tasks extensions' operations other extensions call through the host.
    const OPERATION_ONLY: [&str; 19] = [
        "doc.list",
        "doc.get",
        "edge.list",
        "doc.tags",
        "model.agents",
        "model.step",
        "gate.check",
        "review.annotations",
        "review.records",
        "plan.apply-verdict",
        "worktree.status",
        "roadmap.get",
        "roadmap.records",
        "phase.get",
        "phase.stamp-review",
        "task.get",
        "task.records",
        "task.stamp-review",
        "task.fold-into",
    ];

    /// The top-level verbs as `docs/extension-host.md` § "First-party
    /// operations" lists them, as `(command, operation)`.
    const DOCUMENTED_TOP_LEVEL: [(&str, &str); 8] = [
        ("list", "roadmap.overview"),
        ("next", "phase.next"),
        ("tree", "tree.show"),
        ("search", "search.query"),
        ("describe", "describe.show"),
        ("backlinks", "link.backlinks"),
        ("promote", "roadmap.promote"),
        ("cost", "cost.session"),
    ];

    /// The command documented to run built-in operation `name`: its
    /// top-level verb, none for an operation-only one, else `<group> <verb>`.
    fn documented(name: &str) -> Option<String> {
        if let Some((command, _)) = DOCUMENTED_TOP_LEVEL.iter().find(|(_, op)| *op == name) {
            return Some((*command).to_string());
        }
        if OPERATION_ONLY.contains(&name) {
            return None;
        }
        Some(name.replacen('.', " ", 1))
    }

    /// Whether `command`'s words are a command path in the augmented
    /// `derived` CLI.
    fn is_command(derived: &Command, command: &str) -> bool {
        let mut at = derived;
        for word in command.split(' ') {
            match at.find_subcommand(word) {
                Some(sub) => at = sub,
                None => return false,
            }
        }
        true
    }

    #[test]
    fn every_builtin_operation_is_paired_with_its_documented_command() {
        let host = extensions::host(&rdm_core::config::GlobalConfig::default());
        let derived = Cli::command();
        let reference = command_reference(&host, &derived);
        let derived =
            generated::Surface::new(&host, &derived, &extensions::builtin_names()).augment(derived);
        assert_eq!(reference.len(), host.operations().len());
        assert!(!reference.is_empty());
        for entry in &reference {
            assert_eq!(
                entry.command,
                documented(&entry.operation),
                "{}",
                entry.operation
            );
            if let Some(command) = &entry.command {
                assert!(is_command(&derived, command), "rdm {command}");
            }
        }
    }
}
