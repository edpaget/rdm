//! Claude Code as an [`Agent`].

use std::ffi::OsString;

use super::{Agent, LaunchOption, LaunchRequest};
use crate::{Error, Result};

/// Claude Code, the `claude` program.
#[derive(Debug, Default, Clone, Copy)]
pub struct Claude;

impl Claude {
    /// The name `--agent` takes.
    pub const NAME: &'static str = "claude";
}

impl Agent for Claude {
    fn name(&self) -> &str {
        Claude::NAME
    }

    fn program(&self) -> &str {
        "claude"
    }

    fn options(&self) -> &[LaunchOption] {
        &[LaunchOption::Model, LaunchOption::PermissionMode]
    }

    /// The choices of `claude --help`. Claude exits on any other, and its
    /// window with it.
    fn permission_modes(&self) -> &[&str] {
        &[
            "acceptEdits",
            "auto",
            "bypassPermissions",
            "manual",
            "dontAsk",
            "plan",
        ]
    }

    fn places(&self) -> &[&str] {
        &[crate::place::tmux::Tmux::NAME]
    }

    /// `--session-id <id> [--name …] [--model …] [--permission-mode …] --
    /// <prompt>`. The `--` makes a prompt that begins with `-` arrive as the
    /// prompt. It does not keep Claude from reading a prompt that is exactly
    /// a subcommand's name as that subcommand, so one lowercase word is
    /// refused.
    fn arguments(&self, request: &LaunchRequest<'_>) -> Result<Vec<OsString>> {
        if is_single_word(request.prompt) {
            return Err(Error::SingleWordPrompt {
                agent: Claude::NAME.to_string(),
                prompt: request.prompt.to_string(),
            });
        }
        if let Some(mode) = request.permission_mode
            && !self.permission_modes().contains(&mode)
        {
            return Err(Error::UnknownPermissionMode {
                agent: Claude::NAME.to_string(),
                mode: mode.to_string(),
                modes: self
                    .permission_modes()
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            });
        }
        let mut arguments: Vec<OsString> = vec!["--session-id".into(), request.id.into()];
        for (flag, value) in [
            ("--name", request.name),
            ("--model", request.model),
            ("--permission-mode", request.permission_mode),
        ] {
            if let Some(value) = value {
                arguments.extend([flag.into(), value.into()]);
            }
        }
        arguments.extend(["--".into(), request.prompt.into()]);
        Ok(arguments)
    }
}

/// Whether `prompt` has the form of a subcommand's name: `[a-z][a-z-]*`.
fn is_single_word(prompt: &str) -> bool {
    prompt.starts_with(|c: char| c.is_ascii_lowercase())
        && prompt.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(prompt: &str) -> LaunchRequest<'_> {
        LaunchRequest {
            id: "the-id",
            prompt,
            name: None,
            model: None,
            permission_mode: None,
        }
    }

    #[test]
    fn a_bare_launch_passes_only_the_id_and_the_prompt() {
        let arguments = Claude.arguments(&request("fix the bug")).unwrap();
        assert_eq!(arguments, ["--session-id", "the-id", "--", "fix the bug"]);
    }

    #[test]
    fn every_option_comes_before_the_prompt() {
        let arguments = Claude
            .arguments(&LaunchRequest {
                name: Some("Fixer"),
                model: Some("opus"),
                permission_mode: Some("plan"),
                ..request("fix it")
            })
            .unwrap();
        assert_eq!(
            arguments,
            [
                "--session-id",
                "the-id",
                "--name",
                "Fixer",
                "--model",
                "opus",
                "--permission-mode",
                "plan",
                "--",
                "fix it"
            ]
        );
    }

    #[test]
    fn a_prompt_that_begins_with_a_dash_follows_the_separator() {
        let arguments = Claude.arguments(&request("--help me")).unwrap();
        assert_eq!(arguments[2..], ["--", "--help me"]);
    }

    #[test]
    fn a_prompt_that_could_be_a_subcommand_is_refused() {
        for prompt in ["mcp", "setup-token"] {
            assert!(matches!(
                Claude.arguments(&request(prompt)),
                Err(Error::SingleWordPrompt { prompt: refused, .. }) if refused == prompt
            ));
        }
        for prompt in ["mcp now", "Fix", "/review", "-x", "fix!"] {
            assert!(Claude.arguments(&request(prompt)).is_ok(), "{prompt}");
        }
    }

    #[test]
    fn an_unknown_permission_mode_is_refused_with_the_known_ones() {
        let err = Claude
            .arguments(&LaunchRequest {
                permission_mode: Some("yolo"),
                ..request("fix it")
            })
            .unwrap_err();
        let message = err.to_string();
        assert!(matches!(err, Error::UnknownPermissionMode { .. }));
        assert!(
            message.contains("yolo") && message.contains("acceptEdits"),
            "{message}"
        );
    }
}
