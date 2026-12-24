//! The `agents` extension: the launcher's commands as host operations.

use rdm_core::root::GlobalConfigText;
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, described, object, object_with, string};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, HostStore, Manifest,
    OperationSpec, View, ViewRequest,
};
use rdm_kernel::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Environment;
use crate::config::EditorSettings;
use crate::registry::Registry;
use crate::sessions::{LOCK_WAIT, Launch, Register, Session, Sessions};
use crate::state::StateDirectory;

/// The built-in `agents` extension.
///
/// Its operations, `agent.launch`, `agent.list`, `agent.focus`, `agent.stop`,
/// `agent.register` and `agent.unregister`, are **local**: they start and find programs on the
/// machine the adapter runs on, in the environment it was invoked in, so a
/// server refuses them. They stage no plan-repo write and need no plan repo;
/// a launch reads the `rdm.toml` of one, only to refuse editor commands in it.
#[derive(Debug)]
pub struct AgentsExtension {
    /// Reads the global config file, which holds the user's defaults.
    global_config: fn() -> GlobalConfigText,
}

impl Default for AgentsExtension {
    fn default() -> AgentsExtension {
        AgentsExtension::new()
    }
}

impl AgentsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "agents";

    /// The extension, with the process's own global config file.
    #[must_use]
    pub fn new() -> AgentsExtension {
        AgentsExtension::with_global_config(rdm_core::root::read_global_config_text)
    }

    /// [`new`](Self::new), with the global config that `read` gives.
    #[must_use]
    pub fn with_global_config(read: fn() -> GlobalConfigText) -> AgentsExtension {
        AgentsExtension {
            global_config: read,
        }
    }
}

const KIT: Kit = Kit::new(AgentsExtension::NAME);

/// The keys every session in an output has.
const SESSION: [&str; 9] = [
    "id",
    "agent",
    "place",
    "directory",
    "name",
    "label",
    "state",
    "activity",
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
            "Start an interactive coding agent on a prompt, in a directory",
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
                    "model": described(
                        string(),
                        "Model the agent is to use, as its own `--model` takes it"
                    ),
                    "permission_mode": described(
                        string(),
                        "Permission mode the agent starts in; its own default when not given. \
                         Only `claude` has these: another agent refuses the option, and \
                         nothing is started"
                    ),
                    "agent": described(string(), "Agent to start: `claude`, `codex` or `pi`"),
                    "place": described(
                        string(),
                        "Where to run it: `tmux`, a new window; `background`, without a \
                         terminal, which only `claude` can do; or `editor`, through your \
                         `editor_command`"
                    )
                }),
            ),
            object_with(&["session", "started"]),
            launch_hints,
            "launch",
            "In a tmux window the agent gets a new window of that tmux session, and elsewhere \
             it runs in the background; `--place` chooses. You stay where you are, and `rdm \
             agent focus` goes there or says how to attach. `default_agent` and `default_place` \
             under `[agents]` in the global configuration file change what is used without \
             `--agent` and `--place`. `--place editor` runs `editor_command` from the same \
             table, which opens the session in your editor; it passes on neither `--model` nor \
             `--permission-mode`.",
        ),
        local(
            "agent.list",
            "List the agent sessions, whether each is alive and what it is doing",
            object(&[], json!({})),
            object(
                &["sessions"],
                json!({ "sessions": array_of(object_with(&SESSION)) }),
            ),
            AdapterHints::default(),
            "list",
            "A session is `alive`, `gone` once its window, its program or its work ended, or \
             `unknown` when that cannot be found out. What an alive one is doing is `busy`, \
             `waiting` for an answer, `idle`, or `unknown` when its agent does not say. One that \
             is gone stays in the list until `rdm agent stop` or a new launch with its label \
             removes it. One in an editor is always `unknown`, because only the editor knows, \
             and stays until `rdm agent unregister`.",
        ),
        local(
            "agent.focus",
            "Go to the window of an agent session, or say how to attach to it",
            selector("go to"),
            object_with(&[&SESSION[..], &["command"]].concat()),
            text(AdapterHints::default(), "session").positional(&["session"]),
            "focus",
            "A session in the background has no window: the answer is the command that attaches \
             to it, for you to run. For one in an editor, the command that was recorded with it \
             asks the editor to show it. Ids are looked at first, then labels, then names.",
        ),
        local(
            "agent.stop",
            "End a launched agent session, leaving its directory as it is",
            selector("end"),
            object_with(&[&SESSION[..], &["stopped"]].concat()),
            text(AdapterHints::default(), "session").positional(&["session"]),
            "stop",
            "It ends only sessions that `rdm agent launch` started, and none in an editor: end \
             that one there. Ids are looked at first, then labels, then names.",
        ),
        local(
            "agent.register",
            "Put an agent session that an editor started on the list",
            object(
                &["dir", "agent"],
                json!({
                    "dir": described(string(), "Directory the agent runs in"),
                    "agent": described(string(), "Agent that runs, such as `claude`; any name"),
                    "name": described(string(), "Name to show for the session"),
                    "label": described(
                        string(),
                        "Label that says what the session is for; no other session on the list \
                         may have it"
                    ),
                    "focus": described(
                        array_of(string()),
                        "Program that shows the session, and its arguments, after `--`; `rdm \
                         agent focus` runs it as it is, without a shell"
                    )
                }),
            ),
            object_with(&SESSION),
            ["name", "label"]
                .into_iter()
                .fold(AdapterHints::default(), text)
                .positional(&["focus"]),
            "register",
            "Editors run this for a session they start by themselves, and keep the id it \
             answers with for `rdm agent unregister`. A session that `rdm agent launch` opened \
             is on the list already. Nothing is started.",
        ),
        local(
            "agent.unregister",
            "Take an agent session in an editor off the list, once it has ended",
            selector("take off the list"),
            object_with(&SESSION),
            text(AdapterHints::default(), "session").positional(&["session"]),
            "unregister",
            "Editors run this when a session ends, because rdm cannot see that. Nothing is \
             stopped. A session in another place is refused: `rdm agent stop` takes that off \
             the list. Ids are looked at first, then labels, then names.",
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
struct RegisterInput {
    dir: String,
    agent: String,
    name: Option<String>,
    label: Option<String>,
    #[serde(default)]
    focus: Vec<String>,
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
    let cwd = || {
        std::env::current_dir().map_err(|err| {
            KIT.internal(
                "no-invoking-directory",
                format!("cannot determine current directory: {err}"),
            )
        })
    };
    match op {
        "agent.launch" => {
            let input: LaunchInput = KIT.input(raw)?;
            let cwd = cwd()?;
            let launch = Launch {
                directory: input.dir,
                prompt: input.prompt,
                name: input.name,
                label: input.label,
                model: input.model,
                permission_mode: input.permission_mode,
                agent: input.agent,
                place: input.place,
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
            let (session, command) = sessions.focus(&session).map_err(fail)?;
            let mut output = KIT.output(session)?;
            output["command"] = json!(command);
            Ok(output)
        }
        "agent.stop" => {
            let SessionInput { session } = KIT.input(raw)?;
            let (session, stopped) = sessions.stop(&session).map_err(fail)?;
            let mut output = KIT.output(session)?;
            output["stopped"] = Value::Bool(stopped);
            Ok(output)
        }
        "agent.register" => {
            let input: RegisterInput = KIT.input(raw)?;
            let register = Register {
                directory: input.dir,
                agent: input.agent,
                name: input.name,
                label: input.label,
                focus: input.focus,
            };
            KIT.output(sessions.register(&cwd()?, &register).map_err(fail)?)
        }
        "agent.unregister" => {
            let SessionInput { session } = KIT.input(raw)?;
            KIT.output(sessions.unregister(&session).map_err(fail)?)
        }
        other => Err(KIT.unknown_operation(other)),
    }
}

/// The text of the plan repo's `rdm.toml`, if there is one and it can be read.
/// It is only looked through for editor commands, which are refused there and
/// never run, so a file that cannot be read stops no launch.
fn plan_repo_config(host: &mut dyn Host) -> Option<String> {
    let store = HostStore::new(host);
    let path = rdm_core::paths::config_path();
    store
        .exists(&path)
        .then(|| store.read(&path).ok())
        .flatten()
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
            "agent.register" => crate::display::register(request.output),
            "agent.unregister" => crate::display::unregister(request.output),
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
        let editor = EditorSettings {
            user: Box::new(self.global_config),
            user_path: rdm_core::root::global_config_path()
                .unwrap_or_else(|| "~/.config/rdm/config.toml".into()),
            plan_repo: (op == "agent.launch")
                .then(|| plan_repo_config(host))
                .flatten(),
        };
        let registry = Registry::builtin(&environment, editor);
        let state =
            StateDirectory::locate(&environment).map_err(crate::Error::into_extension_error)?;
        let mut sessions = Sessions::new(
            &registry,
            &state,
            &environment,
            &self.global_config,
            LOCK_WAIT,
        );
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
    fn the_manifest_registers_every_command_as_local() {
        let host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(AgentsExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        let reserved = ["root", "format", "no-index", "help", "body"];
        for verb in ["launch", "list", "focus", "stop", "register", "unregister"] {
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
