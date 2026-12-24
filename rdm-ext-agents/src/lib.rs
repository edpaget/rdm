#![warn(missing_docs)]
//! rdm-ext-agents: rdm's built-in `agents` extension, which starts
//! interactive coding-agent sessions on this machine and finds them again.
//!
//! It offers **local** operations, the `rdm agent …` commands: `agent.launch`
//! starts an agent on a prompt in a directory, `agent.list` says which
//! sessions are alive and what they are doing, `agent.focus` brings one to the
//! front or says how to attach to it, and `agent.stop` ends one. With
//! `agent.register` an editor puts a session it started on the list, and with
//! `agent.unregister` it takes one that ended there off it. None of them writes to the plan repo, and none needs one. A launch reads the
//! `rdm.toml` of one, through the host, only to refuse editor commands in it.
//!
//! Two interfaces keep the commands apart from what they drive:
//!
//! - an [`Agent`](agent::Agent) is a program to talk to
//!   ([`Claude`](agent::claude::Claude), [`Codex`](agent::codex::Codex),
//!   [`Pi`](agent::pi::Pi)): which options it takes, how its command lines are
//!   written and what its output means;
//! - a [`Place`](place::Place) is where a session runs
//!   ([`Tmux`](place::tmux::Tmux), without a terminal in the
//!   [`Background`](place::background::Background), or in the user's
//!   [`Editor`](place::editor::Editor)): how one is started, asked about,
//!   brought to the front and ended.
//!
//! What an agent says of its own sessions is read through [`reports`], once in
//! a command. The user's defaults and editor commands come from the `[agents]`
//! table of the global configuration file ([`config`]).
//!
//! The [`Registry`](registry::Registry) holds both and says which pairs
//! work; [`Sessions`](sessions::Sessions) is the commands over it, over
//! the machine-local records ([`state`]) and over the caller's
//! [`Environment`]. A session is told apart by the id rdm gave it, never by a
//! window or pane id, which a place reuses.
//!
//! It depends on `rdm-host`, `rdm-kernel`, `rdm-core` (the global
//! configuration file) and the shared `rdm-extkit`, on `rdm-process`, which
//! runs the agents' programs and the editor commands, and on no other
//! extension crate. The `rdm` binary compiles it in behind its default
//! `ext-agents` cargo feature.

pub mod agent;
pub mod config;
pub mod display;
mod environment;
pub mod error;
mod extension;
mod path;
pub mod place;
mod program;
pub mod registry;
pub mod reports;
pub mod sessions;
pub mod state;

pub use environment::Environment;
pub use error::{Error, Result};
pub use extension::AgentsExtension;
