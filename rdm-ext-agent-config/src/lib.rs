#![warn(missing_docs)]
//! rdm-ext-agent-config: rdm's built-in `agent-config` extension, and the
//! emitter `rdm agent-config` runs.
//!
//! The crate owns everything `rdm agent-config` writes: the platform
//! instruction guide ([`generate_agent_config`]), the skills
//! ([`generate_skills`], [`generate_codex_skills`], [`generate_pi_skills`]),
//! the Workflow-tool scripts ([`generate_workflows`]), the custom agent
//! definitions ([`generate_agents`], [`render_model_agents`]), the Codex
//! runtime ([`generate_codex_runtime`]), the pi extension and the scripts it
//! runs ([`generate_pi_extension`], [`generate_pi_workflows`]), the Claude
//! Code plugin tree ([`generate_plugin_files`]) and the starter guidance
//! documents ([`generate_guidance_starters`]), together with every template
//! they embed.
//! The guide's `## Command reference` section lists the operations
//! registered with the running rdm beside the commands that run them
//! ([`CommandReference`]); the adapter knows that pairing and hands it to
//! the operation in the call context.
//!
//! This is the consumer-repo emitter of PRINCIPLE-1
//! (`docs/standards/layering.md`): what it produces is files for a
//! consumer's source repo, not plan-repo data.
//! Its generators return content; its one operation, `agent-config.emit`
//! ([`AgentConfigExtension`]), which `rdm agent-config` runs, is local: it
//! writes that content with `std::fs` from the adapter's process, then
//! runs [`resolve_superseded_workflows`], which removes the workflow files
//! an earlier emission wrote under names a newer one superseded.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-agent-config` cargo feature.

mod emit;
mod extension;
mod reference;
mod starters;
mod write;

pub use emit::*;
pub use extension::AgentConfigExtension;
pub use reference::{CommandReference, ReferenceEntry};
pub use starters::{GuidanceStarter, generate_guidance_starters, starter_directory};
