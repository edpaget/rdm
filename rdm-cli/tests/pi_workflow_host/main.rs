//! rdm's extension for pi, as `rdm agent-config pi --skills` writes it.
//!
//! - [`scripted`]: the emitted `workflow.mjs` runs workflow scripts under
//!   Node, with a stand-in for pi (`pi.mjs`) that speaks its RPC protocol and
//!   does what the test tells it. It shows how the extension treats that
//!   protocol, not that pi speaks it.
//! - [`real_pi`]: the real pi loads the emitted files, with a model that the
//!   test plays.
//! - [`skills`]: what the emitted skills tell the model to use exists.

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/node_process.rs"]
mod node_process;

#[path = "../common/skill_commands.rs"]
mod skill_commands;

mod real_pi;
mod scripted;
mod skills;
