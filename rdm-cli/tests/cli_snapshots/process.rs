//! How this suite starts a process.

use std::process::Command;

use crate::sandbox::Sandbox;

/// `program` with nothing inherited but `PATH`, and with no user directory
/// and no global or system git config to read.
pub fn isolated(program: &str) -> Command {
    Sandbox::detached().cleared_command(program)
}
