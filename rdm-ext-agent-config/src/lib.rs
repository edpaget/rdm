#![warn(missing_docs)]
//! rdm-ext-agent-config: rdm's built-in `agent-config` extension, and the
//! emitter `rdm agent-config` runs.
//!
//! The crate owns everything `rdm agent-config` writes: the platform
//! instruction guide ([`generate_agent_config`]), the skills
//! ([`generate_skills`], [`generate_codex_skills`]), the Workflow-tool
//! scripts ([`generate_workflows`]), the custom agent definitions
//! ([`generate_agents`], [`generate_model_agents`]), the Codex runtime
//! ([`generate_codex_runtime`]) and the Claude Code plugin tree
//! ([`generate_plugin_files`]), together with every template they embed.
//! The `rdm agent-config` command calls these functions directly. The
//! guide's `## Command reference` section lists the operations registered
//! with the running rdm beside the commands that run them; the command
//! resolves that list from its extension host ([`CommandReference`]).
//!
//! This is the consumer-repo emitter of `docs/principles.md` §1(c): what it
//! produces is files for a consumer's source repo, not plan-repo data. Its
//! one direct filesystem path is [`resolve_superseded_workflows`], which
//! removes the workflow files an earlier emission wrote under names a newer
//! one superseded; every other function returns content for the caller to
//! write.
//!
//! [`AgentConfigExtension`] registers the extension with the host. It
//! offers no operations, so it adds nothing to `rdm op list`.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-agent-config` cargo feature.

mod emit;
mod extension;
mod reference;

pub use emit::*;
pub use extension::AgentConfigExtension;
pub use reference::{CommandReference, ReferenceEntry};
