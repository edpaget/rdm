//! rdm's extension for pi, as `rdm agent-config pi --skills` writes it.
//!
//! - [`scripted`]: the emitted `workflow.mjs` runs workflow scripts under
//!   Node, with a stand-in for pi (`pi.mjs`) that speaks its RPC protocol and
//!   does what the test tells it. It shows how the extension treats that
//!   protocol, not that pi speaks it.

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/node_process.rs"]
mod node_process;

mod scripted;
