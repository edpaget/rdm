//! Codex as an [`Agent`].

use std::ffi::OsString;

use super::{Agent, LaunchOption, LaunchRequest, Misreading};
use crate::place::{editor::Editor, tmux::Tmux};

/// Keeps a session in the process of its own window.
///
/// Codex can have one shared server on a machine, and while that is running an
/// ordinary `codex` attaches to it. The window is then only a client: closing it
/// would leave the agent working after `stop` had reported its end, and the
/// agent's commands would get the server's `PATH` and not the one a launch
/// hands to the window. Codex does not attach when any setting is overridden
/// on its command line, and this one changes none: `desktop` is a table that
/// Codex itself does not interpret, and an empty one is merged into the user's.
/// Codex does not document this;
/// `docs/decisions/codex-sessions-stay-in-their-window.md#why` names the
/// versions whose source was read.
///
/// The option that says so, `--no-daemon`, exists from 0.156.0 on. An older
/// Codex ends at once on it.
const OWN_PROCESS: [&str; 2] = ["-c", "desktop={}"];

/// Codex, the `codex` program.
///
/// It runs in a window only, tmux's or an editor's. Nothing it has starts an interactive session
/// without a terminal and finds and ends it again, so there is no
/// [`BackgroundMode`](super::BackgroundMode) here, as
/// `docs/decisions/codex-has-no-background-place.md#why` explains. What a
/// session is doing can be asked only over an experimental protocol, so there
/// are no [`Reports`](super::Reports) either.
#[derive(Debug, Default, Clone, Copy)]
pub struct Codex;

impl Codex {
    /// The name `--agent` takes.
    pub const NAME: &'static str = "codex";
}

impl Agent for Codex {
    fn name(&self) -> &str {
        Codex::NAME
    }

    fn program(&self) -> &str {
        "codex"
    }

    /// `docs/specs/agents/places.md#what-each-agent-takes` refuses
    /// `--permission-mode` for Codex, and leaving it out here does that: Codex
    /// has a sandbox and an approval policy, two settings of which no pair is
    /// known to equal a mode.
    fn options(&self) -> &[LaunchOption] {
        &[LaunchOption::Model]
    }

    fn places(&self) -> &[&str] {
        &[Tmux::NAME, Editor::NAME]
    }

    /// The `--` before the prompt only ends Codex's options. Codex submits the
    /// prompt by the same function as typed text, which runs one that begins
    /// with `!` in the user's shell. That is the refusal
    /// `docs/specs/agents/prompts.md#refusals` names. Only the first character
    /// counts, so the prompt is not trimmed here: after a blank, `!` is text
    /// for the model.
    fn misreads(&self, prompt: &str) -> Option<Misreading> {
        prompt.starts_with('!').then_some(Misreading {
            form: "begins with `!`",
            taken_for: "a shell command to run at once, outside its sandbox",
            remedy: "put a word before it",
        })
    }

    /// `-c desktop={} [--model …] -- <prompt>`. Codex can be told neither an
    /// id nor a name for the session, so both stay with rdm. After the `--` it
    /// looks for no option and no subcommand.
    fn arguments(&self, request: &LaunchRequest<'_>) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = OWN_PROCESS.iter().map(OsString::from).collect();
        if let Some(model) = request.model {
            arguments.extend(["--model".into(), model.into()]);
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
    fn a_bare_launch_passes_only_the_prompt_to_a_process_of_its_own() {
        let arguments = Codex.arguments(&request("fix the bug"));
        assert_eq!(arguments, ["-c", "desktop={}", "--", "fix the bug"]);
    }

    #[test]
    fn the_model_comes_before_the_prompt_and_the_name_is_not_passed() {
        let arguments = Codex.arguments(&LaunchRequest {
            name: Some("Fixer"),
            model: Some("some-model"),
            ..request("fix it")
        });
        assert_eq!(
            arguments,
            ["-c", "desktop={}", "--model", "some-model", "--", "fix it"]
        );
    }

    #[test]
    fn a_prompt_that_begins_with_a_dash_follows_the_separator() {
        let arguments = Codex.arguments(&request("--help me"));
        assert_eq!(arguments[2..], ["--", "--help me"]);
    }

    #[test]
    fn a_prompt_that_begins_like_a_shell_command_is_refused() {
        for prompt in ["!ls", "!!ls", "!"] {
            assert!(
                matches!(
                    check(&Codex, &request(prompt)),
                    Err(Error::MisreadPrompt { agent, .. }) if agent == "codex"
                ),
                "{prompt}"
            );
        }
    }

    #[test]
    fn a_prompt_it_does_not_misread_passes() {
        for prompt in [
            "exec",
            "--help",
            "@file",
            "/review",
            "$skill do it",
            " !ls",
            "\n!ls",
            "run !ls",
        ] {
            assert!(check(&Codex, &request(prompt)).is_ok(), "{prompt:?}");
        }
    }
}
