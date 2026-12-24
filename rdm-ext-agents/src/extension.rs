//! The `agents` extension: the launcher's commands as host operations.

use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, described, object, object_with, string};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, Manifest, OperationSpec,
    View, ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Environment;
use crate::agent::claude::Claude;
use crate::place::tmux::Tmux;
use crate::registry::Registry;
use crate::sessions::{LOCK_WAIT, Launch, Session, Sessions};
use crate::state::StateDirectory;

/// The built-in `agents` extension.
///
/// Its four operations, `agent.launch`, `agent.list`, `agent.focus` and
/// `agent.stop`, are **local**: they start and find programs on the machine
/// the adapter runs on, in the environment it was invoked in, so a server
/// refuses them. They stage no plan-repo write and need no plan repo.
#[derive(Debug, Default)]
pub struct AgentsExtension;

impl AgentsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "agents";

    /// The extension.
    #[must_use]
    pub fn new() -> AgentsExtension {
        AgentsExtension
    }
}

const KIT: Kit = Kit::new(AgentsExtension::NAME);

/// The keys every session in an output has.
const SESSION: [&str; 8] = [
    "id",
    "agent",
    "place",
    "directory",
    "name",
    "label",
    "state",
    "started_at",
];

fn operations() -> Vec<OperationSpec> {
    let text = |hints: AdapterHints, property: &str| {
        hints.flag(property, FlagHint::default().hyphen_values())
    };
    let launch_hints = ["prompt", "name", "label", "model"]
        .into_iter()
        .fold(AdapterHints::default(), text);
    let selector = |verb: &str| {
        object(
            &["session"],
            json!({
                "session": described(
                    string(),
                    &format!("Id, label or name of the session to {verb}")
                )
            }),
        )
    };
    vec![
        local(
            "agent.launch",
            "Open an interactive coding agent on a prompt, in a directory",
            object(
                &["dir", "prompt"],
                json!({
                    "dir": described(string(), "Directory to run the agent in"),
                    "prompt": described(
                        string(),
                        "What the agent is to do; it arrives as one unchanged argument"
                    ),
                    "name": described(string(), "Name to show for the session and its window"),
                    "label": described(
                        string(),
                        "Label that makes the launch safe to repeat: while a session with it is \
                         running, that session is the answer and nothing is started"
                    ),
                    "model": described(string(), "Model the agent is to use"),
                    "permission_mode": described(
                        string(),
                        "Permission mode the agent starts in; its own default when not given"
                    ),
                    "agent": described(
                        json!({ "type": "string", "default": Claude::NAME }),
                        "Agent to start"
                    ),
                    "place": described(
                        json!({ "type": "string", "default": Tmux::NAME }),
                        "Where to show it"
                    )
                }),
            ),
            object_with(&["session", "started"]),
            launch_hints,
            "launch",
            "Run it from a tmux window: the agent gets a new window of that tmux session, and \
             you stay where you are. `rdm agent focus` goes there.",
        ),
        local(
            "agent.list",
            "List the launched agent sessions and whether each is alive",
            object(&[], json!({})),
            object(
                &["sessions"],
                json!({ "sessions": array_of(object_with(&SESSION)) }),
            ),
            AdapterHints::default(),
            "list",
            "A session is `alive`, `gone` once its window or its program ended, or `unknown` \
             when that cannot be found out. One that is gone stays in the list until `rdm agent \
             stop` or a new launch with its label removes it.",
        ),
        local(
            "agent.focus",
            "Go to the window of a launched agent session",
            selector("go to"),
            object_with(&SESSION),
            text(AdapterHints::default(), "session").positional(&["session"]),
            "focus",
            "Ids are looked at first, then labels, then names.",
        ),
        local(
            "agent.stop",
            "End a launched agent session, leaving its directory as it is",
            selector("end"),
            object_with(&[&SESSION[..], &["stopped"]].concat()),
            text(AdapterHints::default(), "session").positional(&["session"]),
            "stop",
            "It ends only sessions that `rdm agent launch` started. Ids are looked at first, \
             then labels, then names.",
        ),
    ]
}

/// The spec of one local operation, the command `rdm agent <verb>`.
fn local(
    name: &str,
    summary: &str,
    input: Value,
    output: Value,
    hints: AdapterHints,
    verb: &str,
    about: &str,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input,
        output,
        mutates: false,
        hints: hints
            .command(
                CommandHint::default()
                    .path(&["agent", verb])
                    .group_about("Launch interactive coding-agent sessions and find them again")
                    .about(about)
                    .without_plan_repo()
                    .warnings_on_stderr(),
            )
            .local(),
        renders: Vec::new(),
        view: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchInput {
    dir: String,
    prompt: String,
    name: Option<String>,
    label: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
    agent: Option<String>,
    place: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionInput {
    session: String,
}

/// Runs the operation `op` for a caller with `environment`.
fn run(op: &str, raw: Value, sessions: &mut Sessions<'_>) -> Result<Value, ExtensionError> {
    let fail = crate::Error::into_extension_error;
    match op {
        "agent.launch" => {
            let input: LaunchInput = KIT.input(raw)?;
            let cwd = std::env::current_dir().map_err(|err| {
                KIT.internal(
                    "no-invoking-directory",
                    format!("cannot determine current directory: {err}"),
                )
            })?;
            let launch = Launch {
                directory: input.dir,
                prompt: input.prompt,
                name: input.name,
                label: input.label,
                model: input.model,
                permission_mode: input.permission_mode,
                agent: input.agent.unwrap_or_else(|| Claude::NAME.to_string()),
                place: input.place.unwrap_or_else(|| Tmux::NAME.to_string()),
            };
            let (session, started) = sessions.launch(&cwd, &launch).map_err(fail)?;
            Ok(json!({ "session": KIT.output(session)?, "started": started }))
        }
        "agent.list" => {
            let ListInput {} = KIT.input(raw)?;
            let sessions: Vec<Session> = sessions.list().map_err(fail)?;
            Ok(json!({ "sessions": KIT.output(sessions)? }))
        }
        "agent.focus" => {
            let SessionInput { session } = KIT.input(raw)?;
            KIT.output(sessions.focus(&session).map_err(fail)?)
        }
        "agent.stop" => {
            let SessionInput { session } = KIT.input(raw)?;
            let (session, stopped) = sessions.stop(&session).map_err(fail)?;
            let mut output = KIT.output(session)?;
            output["stopped"] = Value::Bool(stopped);
            Ok(output)
        }
        other => Err(KIT.unknown_operation(other)),
    }
}

impl Extension for AgentsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        let built = match request.op {
            "agent.launch" => crate::display::launch(request.output),
            "agent.list" => crate::display::list(request.output),
            "agent.focus" => crate::display::focus(request.output),
            "agent.stop" => crate::display::stop(request.output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let environment = Environment::of_process();
        let registry = Registry::builtin(&environment);
        let state =
            StateDirectory::locate(&environment).map_err(crate::Error::into_extension_error)?;
        let mut sessions = Sessions::new(&registry, &state, &environment, LOCK_WAIT);
        let answer = run(op, raw, &mut sessions);
        for notice in sessions.into_notices() {
            host.warn(KIT.warning(notice.code, notice.message));
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers_four_local_commands() {
        let host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(AgentsExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        let reserved = ["root", "format", "no-index", "help", "body"];
        for verb in ["launch", "list", "focus", "stop"] {
            let (extension, spec) = host.operation(&format!("agent.{verb}")).unwrap();
            assert_eq!(extension, "agents", "{verb}");
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
            assert_eq!(shape.path, ["agent", verb]);
            assert_eq!(shape.project, None, "{verb}");
            assert!(shape.local && shape.warnings_on_stderr, "{verb}");
            assert!(shape.without_plan_repo, "{verb}");
            assert!(spec.view && !spec.mutates, "{verb}");
        }
    }
}
