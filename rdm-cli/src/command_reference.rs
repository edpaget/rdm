//! Which command runs each registered operation: the adapter's command
//! reference, which a generated command whose `command` hint asks for it
//! receives in the call context ([`rdm_host::adapter::COMMANDS_CONTEXT`]),
//! and which the CLI usage guide's `## Command reference` lists (`rdm
//! agent-config` in instruction mode).
//!
//! An operation cannot know this: it is the adapter's knowledge. An
//! operation [`generated::Surface`] generates a command for — a trusted
//! executable's, or a built-in's — is that command; any other operation is
//! reached only through `rdm op call`.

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
/// command the surface generates for it beside the `derived` CLI, if any.
pub(crate) fn command_reference(host: &ExtensionHost<'_>, derived: &Command) -> Vec<Entry> {
    let surface = generated::Surface::new(host, derived, &extensions::builtin_names());
    host.operations()
        .into_iter()
        .map(|(extension, spec)| Entry {
            operation: spec.name.clone(),
            command: surface
                .commands()
                .find(|(op, _)| op.extension == extension && op.spec.name == spec.name)
                .map(|(_, command)| command),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;
    use crate::Cli;

    /// The built-in operations with no command: the kernel's queries, the
    /// models, gates, reviews, worktrees, roadmaps and tasks extensions'
    /// operations other extensions call through the host, the reviews and
    /// links operations only an adapter such as the server calls, and the
    /// citations extension's page.
    const OPERATION_ONLY: [&str; 30] = [
        "doc.list",
        "doc.get",
        "doc.history",
        "edge.list",
        "doc.tags",
        "model.agents",
        "model.step",
        "gate.check",
        "gate.approvals",
        "review.annotations",
        "review.records",
        "review.add-comment",
        "review.edit-comment",
        "review.remove-comment",
        "review.anchor-selection",
        "review.counts",
        "review.on-document",
        "link.resolve-text",
        "link.annotations",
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
        "tour.page",
    ];

    /// The top-level verbs as
    /// `docs/specs/extensions/generated-commands.md#top-level-commands`
    /// lists them, as `(command, operation)`.
    const DOCUMENTED_TOP_LEVEL: [(&str, &str); 15] = [
        ("list", "roadmap.overview"),
        ("next", "phase.next"),
        ("tree", "tree.show"),
        ("search", "search.query"),
        ("describe", "describe.show"),
        ("backlinks", "link.backlinks"),
        ("promote", "roadmap.promote"),
        ("cost", "cost.session"),
        ("tour", "tour.show"),
        ("agent-config", "agent-config.emit"),
        ("status", "repo.status"),
        ("commit", "repo.commit"),
        ("discard", "repo.discard"),
        ("conflicts", "repo.conflicts"),
        ("resolve", "repo.resolve"),
    ];

    /// The command documented to run built-in operation `name`: its
    /// top-level verb, none for an operation-only one, else `<group> <verb>`.
    fn documented(name: &str) -> Option<String> {
        if let Some((command, _)) = DOCUMENTED_TOP_LEVEL.iter().find(|(_, op)| *op == name) {
            return Some((*command).to_string());
        }
        // Every operation of `web` answers an HTTP route.
        if OPERATION_ONLY.contains(&name) || name.starts_with("web.") {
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
