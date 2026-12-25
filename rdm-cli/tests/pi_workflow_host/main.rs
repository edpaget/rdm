//! rdm's extension for pi, as `rdm agent-config pi --skills` writes it.
//!
//! - [`scripted`]: the emitted `workflow.mjs` runs workflow scripts under
//!   Node, with a stand-in for pi (`pi.mjs`) that speaks its RPC protocol and
//!   does what the test tells it. It shows how the extension treats that
//!   protocol, not that pi speaks it.
//! - [`real_pi`]: the real pi loads the emitted files, with a model that the
//!   test plays.
//! - [`gate`]: a review that `Workflow` ran, saved in a real plan repo, and
//!   the `reviewed` gate.
//! - [`skills`]: what the emitted skills tell the model to use exists.

#[macro_use]
#[path = "../common/workflow_support.rs"]
mod workflow_support;

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/node_process.rs"]
mod node_process;

#[path = "../common/skill_commands.rs"]
mod skill_commands;

#[path = "../common/plan_fixture.rs"]
mod plan_fixture;

mod gate;
mod real_pi;
mod scripted;
mod skills;
