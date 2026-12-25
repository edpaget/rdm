//! rdm's distribution boundary, from the consumer's side: what
//! `rdm agent-config` emits for Claude (`--skills` and `--plugin`) and Codex,
//! the checked-in `plugins/rdm/` and `.agents/skills/` trees kept equal to
//! their generators, the retired-engine cleanup, and the emitted review
//! engine executed in a foreign, non-Rust repo.
//!
//! Every emission and every script runs in a sandbox (temp `HOME`/XDG, no
//! inherited `RDM_*`, git config isolated) and writes only under the test's
//! temp directory; generators run from scratch copies. Node is required by
//! [`downstream`] (resolved by `rdm_devtools::workflow`, an actionable error
//! when missing, never a skip). Ported from three retired shell harnesses
//! (agent-config distribution, plugin distribution and plugin install); see
//! `docs/test-migration-inventory.md` § 8.

#[macro_use]
#[path = "../common/workflow_support.rs"]
mod workflow_support;

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/plan_fixture.rs"]
mod plan_fixture;

#[path = "../common/skill_commands.rs"]
mod skill_commands;

mod support;

mod claude_skills;
mod codex;
mod downstream;
mod model_agents;
mod plugin;
mod superseded;
