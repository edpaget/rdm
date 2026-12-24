#![warn(missing_docs)]
//! rdm-ext-agents: rdm's built-in `agents` extension, which starts
//! interactive coding-agent sessions on this machine and finds them again.
//!
//! It offers four **local** operations, the `rdm agent …` commands:
//! `agent.launch` opens an agent on a prompt in a directory, `agent.list`
//! says which launched sessions are alive, `agent.focus` brings one to the
//! front and `agent.stop` ends one. None of them reads or writes the plan
//! repo, and none needs one.
//!
//! Two interfaces keep the commands apart from what they drive:
//!
//! - an [`Agent`](agent::Agent) is a program to talk to
//!   ([`Claude`](agent::claude::Claude)): which options it takes and how its
//!   command line is written;
//! - a [`Place`](place::Place) is where a session is shown
//!   ([`Tmux`](place::tmux::Tmux)): how one is started, asked about, brought
//!   to the front and ended.
//!
//! The [`Registry`](registry::Registry) holds both and says which pairs
//! work; [`Sessions`](sessions::Sessions) is the four commands over it, over
//! the machine-local records ([`state`]) and over the caller's
//! [`Environment`]. A session is told apart by the id rdm gave it, never by a
//! window or pane id, which a place reuses.
//!
//! It depends on `rdm-host`, `rdm-kernel` and the shared `rdm-extkit`, and on
//! no other extension crate; only its tests use `rdm-core`. The `rdm` binary
//! compiles it in behind its default `ext-agents` cargo feature.

pub mod agent;
pub mod display;
mod environment;
pub mod error;
mod extension;
mod path;
pub mod place;
pub mod registry;
pub mod sessions;
pub mod state;

pub use environment::Environment;
pub use error::{Error, Result};
pub use extension::AgentsExtension;
