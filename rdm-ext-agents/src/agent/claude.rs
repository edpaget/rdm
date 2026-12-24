//! Claude Code as an [`Agent`].

use std::ffi::OsString;

use serde_json::Value;

use super::{
    Activity, Agent, BackgroundMode, Entry, LaunchOption, LaunchRequest, ListedState, Reports,
    StartAnswer, Store,
};
use crate::place::{background::Background, tmux::Tmux};
use crate::{Environment, Error, Result};

/// Claude Code, the `claude` program.
#[derive(Debug, Default, Clone, Copy)]
pub struct Claude;

impl Claude {
    /// The name `--agent` takes.
    pub const NAME: &'static str = "claude";

    /// `<own> [--name …] [--model …] [--permission-mode …] -- <prompt>`. The
    /// `--` makes a prompt that begins with `-` arrive as the prompt. It does
    /// not keep Claude from reading a prompt that is exactly a subcommand's
    /// name as that subcommand, so one lowercase word is refused.
    fn command_line(self, own: &[&str], request: &LaunchRequest<'_>) -> Result<Vec<OsString>> {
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
        let mut arguments: Vec<OsString> = own.iter().map(OsString::from).collect();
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
        &[Tmux::NAME, Background::NAME]
    }

    /// The id is rdm's own, so the session is found again by it.
    fn arguments(&self, request: &LaunchRequest<'_>) -> Result<Vec<OsString>> {
        self.command_line(&["--session-id", request.id], request)
    }

    fn background(&self) -> Option<&dyn BackgroundMode> {
        Some(self)
    }

    fn reports(&self) -> Option<&dyn Reports> {
        Some(self)
    }
}

/// `claude --bg`: Claude hands the session to a service of its own, which
/// runs every background session of the user, and prints an id for it.
impl BackgroundMode for Claude {
    fn arguments(&self, request: &LaunchRequest<'_>) -> Result<Vec<OsString>> {
        self.command_line(&["--bg"], request)
    }

    /// Claude marks its own children with this one, and an interactive
    /// session that inherits it saves no transcript.
    fn removed_variables(&self) -> &[&str] {
        &["CLAUDE_CODE_CHILD_SESSION"]
    }

    /// The line `backgrounded · <id> · <name>` is a start, whatever stands
    /// around it. A message may hold both that the directory is gone and that
    /// it is not trusted, and then accepting trust does not help.
    fn read_start(&self, printed: &str) -> StartAnswer {
        let id = printed.lines().find_map(|line| {
            let mut parts = line.split('·').map(str::trim);
            (parts.next() == Some("backgrounded"))
                .then(|| parts.next())
                .flatten()
        });
        if let Some(id) = id {
            return StartAnswer::Started(id.to_string());
        }
        let said = printed.to_lowercase();
        if said.contains("could not be resolved on disk") {
            StartAnswer::DirectoryMissing
        } else if said.contains("trusted one session at a time") {
            StartAnswer::NotTrusted { remembered: false }
        } else if said.contains("workspace not trusted") {
            StartAnswer::NotTrusted { remembered: true }
        } else {
            StartAnswer::Other
        }
    }

    fn stop_arguments(&self, id: &str) -> Vec<OsString> {
        vec!["stop".into(), id.into()]
    }

    fn attach_command(&self, id: &str) -> String {
        format!("claude attach {id}")
    }

    fn log_command(&self, id: &str) -> String {
        format!("claude logs {id}")
    }

    fn lookup_command(&self) -> &str {
        "claude agents"
    }

    fn store(&self, environment: &Environment) -> Option<Store> {
        Some(Store {
            variable: "CLAUDE_CONFIG_DIR",
            value: environment
                .claude_config_dir
                .as_ref()
                .map(|dir| dir.to_string_lossy().into_owned()),
        })
    }
}

/// `claude agents --json --all`: an array with an object for each session,
/// those that ended included.
impl Reports for Claude {
    fn arguments(&self) -> Vec<OsString> {
        ["agents", "--json", "--all"].map(OsString::from).to_vec()
    }

    fn read(&self, printed: &str) -> std::result::Result<Vec<Entry>, String> {
        let entries: Vec<Value> =
            serde_json::from_str(printed).map_err(|err| format!("it is no JSON array: {err}"))?;
        entries.iter().map(entry).collect()
    }
}

/// One entry of the listing. `pid` and `status` are there only while the
/// session has a process, and `id` and `state` only for one that was started
/// with `--bg`.
fn entry(value: &Value) -> std::result::Result<Entry, String> {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let (session_id, background_id) = (text("sessionId"), text("id"));
    if session_id.is_none() && background_id.is_none() {
        return Err("an entry has neither `id` nor `sessionId`".to_string());
    }
    let has_process = value.get("pid").is_some_and(|pid| !pid.is_null());
    let state = match text("state") {
        // Its service may end the process of one that waits for an answer.
        // Its work is not over then: attaching resumes it.
        Some("working" | "blocked") => ListedState::Alive,
        Some("done") if has_process => ListedState::Alive,
        Some("done") => ListedState::Finished,
        Some("failed" | "stopped") => ListedState::Failed,
        Some(other) => ListedState::Unrecognised(format!("the state `{other}`")),
        None => ListedState::Unrecognised("no state".to_string()),
    };
    let activity = match (text("status"), text("state")) {
        (Some("busy"), _) | (None, Some("working")) => Activity::Busy,
        (Some("waiting"), _) | (None, Some("blocked")) => Activity::Waiting,
        (Some("idle"), _) | (None, Some("done")) => Activity::Idle,
        _ => Activity::Unknown,
    };
    Ok(Entry {
        session_id: session_id.map(str::to_string),
        background_id: background_id.map(str::to_string),
        state,
        activity,
    })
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

    fn launch(request: &LaunchRequest<'_>) -> Result<Vec<OsString>> {
        Agent::arguments(&Claude, request)
    }

    #[test]
    fn a_bare_launch_passes_only_the_id_and_the_prompt() {
        let arguments = launch(&request("fix the bug")).unwrap();
        assert_eq!(arguments, ["--session-id", "the-id", "--", "fix the bug"]);
    }

    #[test]
    fn every_option_comes_before_the_prompt() {
        let arguments = launch(&LaunchRequest {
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
        let arguments = launch(&request("--help me")).unwrap();
        assert_eq!(arguments[2..], ["--", "--help me"]);
    }

    #[test]
    fn a_prompt_that_could_be_a_subcommand_is_refused() {
        for prompt in ["mcp", "setup-token"] {
            assert!(matches!(
                launch(&request(prompt)),
                Err(Error::SingleWordPrompt { prompt: refused, .. }) if refused == prompt
            ));
        }
        for prompt in ["mcp now", "Fix", "/review", "-x", "fix!"] {
            assert!(launch(&request(prompt)).is_ok(), "{prompt}");
        }
    }

    #[test]
    fn an_unknown_permission_mode_is_refused_with_the_known_ones() {
        let err = launch(&LaunchRequest {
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

    #[test]
    fn a_background_start_takes_the_same_options_and_checks() {
        let arguments = BackgroundMode::arguments(
            &Claude,
            &LaunchRequest {
                name: Some("Fixer"),
                model: Some("opus"),
                permission_mode: Some("plan"),
                ..request("--fix it")
            },
        )
        .unwrap();
        assert_eq!(
            arguments,
            [
                "--bg",
                "--name",
                "Fixer",
                "--model",
                "opus",
                "--permission-mode",
                "plan",
                "--",
                "--fix it"
            ]
        );
        assert!(matches!(
            BackgroundMode::arguments(&Claude, &request("mcp")),
            Err(Error::SingleWordPrompt { .. })
        ));
        assert!(matches!(
            BackgroundMode::arguments(
                &Claude,
                &LaunchRequest {
                    permission_mode: Some("yolo"),
                    ..request("fix it")
                }
            ),
            Err(Error::UnknownPermissionMode { .. })
        ));
    }

    #[test]
    fn what_a_start_printed_is_an_id_a_refusal_or_neither() {
        let started = |id: &str| StartAnswer::Started(id.to_string());
        for (printed, answer) in [
            (
                "Starting background service…\nbackgrounded · 0a1b2c3d · Fix it\n  claude attach \
                 0a1b2c3d\n",
                started("0a1b2c3d"),
            ),
            ("backgrounded · 0a1b2c3d\n", started("0a1b2c3d")),
            (
                "Workspace not trusted.\nbackgrounded · 0a1b2c3d · a · b\n",
                started("0a1b2c3d"),
            ),
            (
                "Workspace not trusted. Run `claude` in /w once and accept the trust prompt, then \
                 retry.",
                StartAnswer::NotTrusted { remembered: true },
            ),
            (
                "WORKSPACE NOT TRUSTED",
                StartAnswer::NotTrusted { remembered: true },
            ),
            (
                "Workspace not trusted. The home directory is trusted one session at a time.",
                StartAnswer::NotTrusted { remembered: false },
            ),
            (
                "Workspace not trusted: /w could not be resolved on disk",
                StartAnswer::DirectoryMissing,
            ),
            ("backgrounded", StartAnswer::Other),
            ("it was backgrounded · x", StartAnswer::Other),
            ("", StartAnswer::Other),
        ] {
            assert_eq!(Claude.read_start(printed), answer, "{printed}");
        }
    }

    fn read_one(entry: &str) -> Entry {
        let mut entries = Claude.read(&format!("[{entry}]")).unwrap();
        assert_eq!(entries.len(), 1);
        entries.remove(0)
    }

    #[test]
    fn each_state_is_alive_or_over_with_a_process_and_without() {
        use ListedState::{Alive, Failed, Finished};
        for (state, with_process, without) in [
            ("working", Alive, Alive),
            ("blocked", Alive, Alive),
            ("done", Alive, Finished),
            ("failed", Failed, Failed),
            ("stopped", Failed, Failed),
        ] {
            let read = read_one(&format!(r#"{{"id":"a","state":"{state}","pid":7}}"#));
            assert_eq!(read.state, with_process, "{state} with a process");
            for entry in [
                format!(r#"{{"id":"a","state":"{state}"}}"#),
                format!(r#"{{"id":"a","state":"{state}","pid":null}}"#),
            ] {
                assert_eq!(read_one(&entry).state, without, "{state} without one");
            }
        }
        let unknown = |state: &str| matches!(read_one(state).state, ListedState::Unrecognised(_));
        assert!(unknown(r#"{"id":"a","state":"dreaming","pid":7}"#));
        assert!(unknown(r#"{"id":"a","pid":7}"#));
    }

    #[test]
    fn the_activity_is_the_status_and_otherwise_follows_the_state() {
        for (fields, activity) in [
            (r#""status":"busy""#, Activity::Busy),
            (r#""status":"waiting""#, Activity::Waiting),
            (r#""status":"idle""#, Activity::Idle),
            (r#""status":"idle","state":"working""#, Activity::Idle),
            (
                r#""status":"dreaming","state":"working""#,
                Activity::Unknown,
            ),
            (r#""state":"working""#, Activity::Busy),
            (r#""state":"blocked""#, Activity::Waiting),
            (r#""state":"done""#, Activity::Idle),
            (r#""state":"failed""#, Activity::Unknown),
            (r#""kind":"interactive""#, Activity::Unknown),
        ] {
            let read = read_one(&format!(r#"{{"sessionId":"s",{fields}}}"#));
            assert_eq!(read.activity, activity, "{fields}");
            assert_eq!(read.session_id.as_deref(), Some("s"));
        }
    }

    #[test]
    fn output_that_is_no_listing_is_refused() {
        assert_eq!(Claude.read("[]"), Ok(Vec::new()));
        for printed in ["", "no sessions", "{}", "[3]", r#"[{"name":"x"}]"#] {
            assert!(Claude.read(printed).is_err(), "{printed}");
        }
    }

    #[test]
    fn the_configuration_directory_selects_the_sessions() {
        let store = |dir: Option<&str>| {
            Claude.store(&Environment {
                claude_config_dir: dir.map(Into::into),
                ..Environment::default()
            })
        };
        for value in [None, Some("/c")] {
            assert_eq!(
                store(value),
                Some(Store {
                    variable: "CLAUDE_CONFIG_DIR",
                    value: value.map(str::to_string)
                })
            );
        }
    }
}
