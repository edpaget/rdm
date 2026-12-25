//! Pi as an [`Agent`].

use std::ffi::OsString;

use super::{Agent, LaunchOption, LaunchRequest, Misreading};
use crate::place::{editor::Editor, tmux::Tmux};

/// Pi, the `pi` program.
///
/// It has no background mode, and says what a session is doing only in a
/// terminal sequence that tmux does not pass on. So it runs in a window only,
/// tmux's or an editor's, and has no [`Reports`](super::Reports).
#[derive(Debug, Default, Clone, Copy)]
pub struct Pi;

impl Pi {
    /// The name `--agent` takes.
    pub const NAME: &'static str = "pi";
}

impl Agent for Pi {
    fn name(&self) -> &str {
        Pi::NAME
    }

    fn program(&self) -> &str {
        "pi"
    }

    /// `docs/specs/agents/places.md#what-each-agent-takes` refuses
    /// `--permission-mode` for Pi, and leaving it out here does that: Pi never
    /// asks before it uses a tool, so it has no modes. Its `--approve` is about
    /// trust in a project's files.
    fn options(&self) -> &[LaunchOption] {
        &[LaunchOption::Model]
    }

    fn places(&self) -> &[&str] {
        &[Tmux::NAME, Editor::NAME]
    }

    /// The `--` before the prompt does not keep Pi from reading one that
    /// begins with `@` as the name of a file, and it ends if there is none.
    /// That is the refusal `docs/specs/agents/prompts.md#refusals` names.
    fn misreads(&self, prompt: &str) -> Option<Misreading> {
        prompt.starts_with('@').then_some(Misreading {
            form: "begins with `@`",
            taken_for: "the name of a file to include",
            remedy: "put a word before it",
        })
    }

    /// `--session-id <id> [--name …] [--model …] -- <prompt>`. Pi creates the
    /// session under that id when it has none. After the `--` it looks for no
    /// option, and it looks for a subcommand only in the first argument.
    fn arguments(&self, request: &LaunchRequest<'_>) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = vec!["--session-id".into(), request.id.into()];
        for (flag, value) in [("--name", request.name), ("--model", request.model)] {
            if let Some(value) = value {
                arguments.extend([flag.into(), value.into()]);
            }
        }
        arguments.extend(["--".into(), request.prompt.into()]);
        arguments
    }
}

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;
    use crate::Error;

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
        let arguments = Pi.arguments(&request("fix the bug"));
        assert_eq!(arguments, ["--session-id", "the-id", "--", "fix the bug"]);
    }

    #[test]
    fn every_option_comes_before_the_prompt() {
        let arguments = Pi.arguments(&LaunchRequest {
            name: Some("Fixer"),
            model: Some("some/model:high"),
            ..request("fix it")
        });
        assert_eq!(
            arguments,
            [
                "--session-id",
                "the-id",
                "--name",
                "Fixer",
                "--model",
                "some/model:high",
                "--",
                "fix it"
            ]
        );
    }

    #[test]
    fn a_prompt_that_begins_with_a_dash_follows_the_separator() {
        let arguments = Pi.arguments(&request("--help me"));
        assert_eq!(arguments[2..], ["--", "--help me"]);
    }

    #[test]
    fn a_prompt_that_begins_like_a_file_is_refused() {
        for prompt in ["@file", "@file has the plan"] {
            assert!(matches!(
                check(&Pi, &request(prompt)),
                Err(Error::MisreadPrompt { agent, .. }) if agent == "pi"
            ));
        }
        for prompt in ["list", "look at @file", " @file"] {
            assert!(check(&Pi, &request(prompt)).is_ok(), "{prompt}");
        }
    }
}
