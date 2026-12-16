//! Which command runs each registered operation, for the CLI usage guide's
//! `## Command reference` (`rdm agent-config` in instruction mode).
//!
//! The emitter cannot know this: it is the adapter's knowledge. A built-in
//! extension's operation is served by the derived CLI, as `rdm <group>
//! <verb>` or as one of the top-level verbs; a trusted executable's
//! operation is the generated command [`generated::Surface`] gives it.

use clap::Command;
use rdm_ext_agent_config::{CommandReference, ReferenceEntry};
use rdm_host::ExtensionHost;

use crate::{extensions, generated};

/// The built-in operations the derived CLI serves as a top-level verb
/// rather than as `rdm <group> <verb>`, each with that verb; the list
/// `docs/extension-host.md` § "First-party operations" documents.
const TOP_LEVEL_VERBS: [(&str, &str); 8] = [
    ("roadmap.overview", "list"),
    ("phase.next", "next"),
    ("tree.show", "tree"),
    ("search.query", "search"),
    ("describe.show", "describe"),
    ("link.backlinks", "backlinks"),
    ("roadmap.promote", "promote"),
    ("cost.session", "cost"),
];

/// Every operation registered with `host`, in registration order, with the
/// command that runs it beside the `derived` CLI.
///
/// A built-in extension's operation runs as its top-level verb
/// ([`TOP_LEVEL_VERBS`]), else as `<group> <verb>` when `derived` has that
/// command, else through `rdm op call` only. A trusted executable's
/// operation runs as the generated command its group and verb name, or
/// through `rdm op call` only when it is not generated.
pub(crate) fn command_reference(host: &ExtensionHost<'_>, derived: &Command) -> CommandReference {
    let builtin = extensions::builtin_names();
    let surface = generated::Surface::new(host, derived, &builtin);
    let entries = host
        .operations()
        .into_iter()
        .map(|(extension, spec)| {
            let command = if builtin.contains(extension) {
                derived_command(&spec.name, derived)
            } else {
                surface
                    .commands()
                    .find(|(op, _)| op.extension == extension && op.spec.name == spec.name)
                    .map(|(_, command)| command)
            };
            ReferenceEntry {
                operation: spec.name.clone(),
                command,
            }
        })
        .collect();
    CommandReference { entries }
}

/// The derived command that serves the built-in operation `name`.
fn derived_command(name: &str, derived: &Command) -> Option<String> {
    if let Some((_, verb)) = TOP_LEVEL_VERBS.iter().find(|(op, _)| *op == name) {
        return Some((*verb).to_string());
    }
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

    /// Whether `command`'s words are a command path in `derived`.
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
        assert_eq!(reference.entries.len(), host.operations().len());
        assert!(!reference.entries.is_empty());
        for entry in &reference.entries {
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
