//! The environment variables the launcher reads.

use std::ffi::OsString;

/// The caller's environment, as far as the launcher reads it. It is passed
/// in, so that nothing below the extension reads the process's own.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// `PATH`, where programs are looked for and which a session gets.
    pub path: Option<OsString>,
    /// `HOME`, for the default state directory.
    pub home: Option<OsString>,
    /// `XDG_STATE_HOME`, for the state directory.
    pub xdg_state_home: Option<OsString>,
    /// `TMUX`, which tmux sets in every pane: `<socket>,<pid>,<session>`.
    pub tmux: Option<OsString>,
    /// `TMUX_PANE`, the id of the pane the caller runs in.
    pub tmux_pane: Option<OsString>,
    /// `CLAUDE_CONFIG_DIR`, which selects the sessions Claude knows of.
    pub claude_config_dir: Option<OsString>,
}

impl Environment {
    /// The environment of this process.
    #[must_use]
    pub fn of_process() -> Environment {
        Environment {
            path: std::env::var_os("PATH"),
            home: std::env::var_os("HOME"),
            xdg_state_home: std::env::var_os("XDG_STATE_HOME"),
            tmux: std::env::var_os("TMUX"),
            tmux_pane: std::env::var_os("TMUX_PANE"),
            // Claude takes a relative one from where it runs, so the same
            // value means another directory elsewhere.
            claude_config_dir: std::env::var_os("CLAUDE_CONFIG_DIR").map(|dir| {
                std::path::absolute(&dir).map_or(dir, std::path::PathBuf::into_os_string)
            }),
        }
    }
}
