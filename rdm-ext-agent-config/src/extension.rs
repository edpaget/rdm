//! The `agent-config` extension: its manifest and its one operation,
//! `agent-config.emit`, which `rdm agent-config` runs.

use std::path::PathBuf;

use rdm_core::config::resolve_guidance_documents;
use rdm_extkit::Kit;
use rdm_extkit::schema::{boolean, described, object, string};
use rdm_extkit::status::{global_config, repo_config};
use rdm_host::adapter::COMMANDS_CONTEXT;
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec,
    View, ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::write::{
    Emission, EmitError, write_guidance_starters, write_instruction, write_model_agents,
    write_plugin, write_skills,
};
use crate::{
    CODEX_SUPPORT_NOTE, CommandReference, ModelAgent, ModelAgentFile, Platform, ReferenceEntry,
    SUPERSEDED_WORKFLOWS, SkillOptions, render_model_agents, starter_directory,
};

/// The built-in `agent-config` extension.
///
/// It offers `agent-config.emit`, a local operation: it writes the
/// instruction guide, skill files, plugin tree, model-specific agent
/// definitions or starter guidance documents into a consumer's repo (or the
/// user's config directory), not the plan repo, from the adapter's process. Its guide's
/// `## Command reference` is the adapter's: the operation reads it from
/// the call context ([`COMMANDS_CONTEXT`]).
#[derive(Debug, Default)]
pub struct AgentConfigExtension;

impl AgentConfigExtension {
    /// The extension's name.
    pub const NAME: &'static str = "agent-config";

    /// The extension.
    #[must_use]
    pub fn new() -> AgentConfigExtension {
        AgentConfigExtension
    }
}

const KIT: Kit = Kit::new(AgentConfigExtension::NAME);

fn operations() -> Vec<OperationSpec> {
    vec![OperationSpec {
        name: "agent-config.emit".to_string(),
        summary: "Generate agent configuration for AI coding assistants".to_string(),
        input: object(
            &[],
            json!({
                "platform": described(
                    json!({ "type": "string", "default": "agents-md" }),
                    "Target platform (claude, agents-md, codex, cursor, copilot, pi)"
                ),
                "project": described(string(), "Project name to embed in generated examples"),
                "out": described(
                    string(),
                    "Write to platform-conventional path within this directory"
                ),
                "skills": described(
                    boolean(),
                    "Generate skill files instead of instructions (Claude, Codex manual lane, \
                     or Pi)"
                ),
                "user": described(
                    boolean(),
                    "Write to the user-level config directory (e.g. ~/.claude/) instead of a \
                     project directory. Mutually exclusive with --out"
                ),
                "plugin": described(
                    boolean(),
                    "Generate a Claude Code plugin tree (manifest + skills/ + workflows/) \
                     instead of an instruction file or raw skills. Claude-only, and mutually \
                     exclusive with --skills. Requires --out (not --user — a plugin is \
                     installed into ~/.claude, not written there)"
                ),
                "agents": described(
                    boolean(),
                    "Write only the model-specific agent definitions the plan repo's \
                     `[models]` policy needs, into `<out>/.claude/agents/` (Claude only; \
                     requires --out). For a plugin-channel install, which never runs \
                     --skills; re-run after changing `[models]`"
                ),
                "guidance": described(
                    boolean(),
                    "Write starter guidance documents, practices.md and threat-model.md, for \
                     the project to edit, where its `guidance.documents` config key looks \
                     (docs/guidance/ by default) under --out, which it requires. A file that \
                     exists is kept. Once the project has a guidance document, `rdm guidance` \
                     no longer hands out its docs/principles.md, CLAUDE.md or AGENTS.md"
                )
            }),
        ),
        output: json!({
            "type": "object",
            "required": ["written", "cleanup"],
            "properties": {
                "written": { "type": "array", "items": string() },
                "kept": { "type": "array", "items": string() },
                "cleanup": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["path", "outcome"],
                        "properties": {
                            "path": string(),
                            "outcome": {
                                "enum": ["removed", "skipped-modified", "failed", "invalid-name"]
                            },
                            "error": string()
                        }
                    }
                },
                "content": string(),
                "withheld": { "type": "array", "items": string() },
                "leftover": { "type": "array", "items": string() },
                "settings": { "type": "object" }
            }
        }),
        mutates: false,
        hints: AdapterHints::default()
            .positional(&["platform"])
            .conflict("skills", "plugin")
            .conflict("user", "out")
            .conflict("agents", "skills")
            .conflict("agents", "plugin")
            .conflict("agents", "user")
            .conflict("guidance", "skills")
            .conflict("guidance", "plugin")
            .conflict("guidance", "agents")
            .conflict("guidance", "user")
            .command(
                CommandHint::default()
                    .path(&["agent-config"])
                    .without_plan_repo()
                    .with_command_reference()
                    .warnings_on_stderr(),
            )
            .local(),
        renders: Vec::new(),
        view: true,
    }]
}

/// `agent-config.emit`'s input.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmitInput {
    #[serde(default = "agents_md")]
    platform: String,
    project: Option<String>,
    out: Option<String>,
    #[serde(default)]
    skills: bool,
    #[serde(default)]
    user: bool,
    #[serde(default)]
    plugin: bool,
    #[serde(default)]
    agents: bool,
    #[serde(default)]
    guidance: bool,
}

fn agents_md() -> String {
    "agents-md".to_string()
}

impl Extension for AgentConfigExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        match request.op {
            "agent-config.emit" => view(request.output).map_err(|err| {
                KIT.internal(
                    "unreadable-output",
                    format!(
                        "`{}` returned output its view cannot read: {err}",
                        request.op
                    ),
                )
            }),
            other => Err(KIT.unknown_operation(other)),
        }
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        match op {
            "agent-config.emit" => {
                let input: EmitInput = KIT.input(raw)?;
                KIT.output(emit(input, host)?)
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}

/// The flag pairs that cannot be given together, as the command's flags
/// conflict.
const CONFLICTS: [(&str, &str); 9] = [
    ("skills", "plugin"),
    ("user", "out"),
    ("agents", "skills"),
    ("agents", "plugin"),
    ("agents", "user"),
    ("guidance", "skills"),
    ("guidance", "plugin"),
    ("guidance", "agents"),
    ("guidance", "user"),
];

/// Runs `agent-config.emit`: refuses what no platform supports, then writes
/// the starter guidance documents (`guidance`), the model-specific agents
/// (`agents`), the plugin tree (`plugin`), the skill files (`skills`) or the
/// instruction guide.
fn emit(input: EmitInput, host: &mut dyn Host) -> Result<Emission, ExtensionError> {
    let given = |name: &str| match name {
        "skills" => input.skills,
        "plugin" => input.plugin,
        "agents" => input.agents,
        "guidance" => input.guidance,
        "user" => input.user,
        "out" => input.out.is_some(),
        _ => false,
    };
    if let Some((a, b)) = CONFLICTS.iter().find(|(a, b)| given(a) && given(b)) {
        return Err(KIT.invalid_input(format!("`{a}` and `{b}` conflict")));
    }
    let platform: Platform = input
        .platform
        .parse()
        .map_err(|e: String| KIT.invalid_input(e))?;
    if input.plugin && platform == Platform::Codex {
        return Err(KIT.invalid_input(
            "Codex plugin emission is not implemented; use agent-config codex --skills --out \
             <dir> for the supported manual lane.",
        ));
    }
    if input.plugin && platform != Platform::Claude {
        return Err(KIT.invalid_input("--plugin is only supported for the claude platform by rdm."));
    }
    if input.plugin && input.user {
        return Err(KIT.invalid_input(
            "--plugin cannot be combined with --user: a plugin reaches ~/.claude by \
             installation (`claude plugin marketplace add` / `claude plugin install`), not by \
             rdm writing into the user directory. Use --out <dir> and install the emitted tree \
             instead.",
        ));
    }
    let out: Option<PathBuf> = input.out.map(PathBuf::from);
    let opts = SkillOptions {
        project: input.project.clone(),
    };
    let mut emission = Emission::default();
    let written = if input.guidance {
        let dir = out
            .as_deref()
            .ok_or_else(|| KIT.invalid_input("--guidance requires --out"))?;
        let location = guidance_location(input.project, host)?;
        let directory = starter_directory(&location).ok_or_else(|| {
            KIT.invalid_input(format!(
                "`guidance.documents` is `{location}`, and rdm cannot tell in which directory a \
                 new document would go; write one by hand at a path it matches"
            ))
        })?;
        write_guidance_starters(&mut emission, &dir.join(directory))
    } else if input.agents {
        if platform != Platform::Claude {
            return Err(KIT.invalid_input("--agents is only supported for the claude platform"));
        }
        let dir = out
            .as_deref()
            .ok_or_else(|| KIT.invalid_input("--agents requires --out"))?;
        let model_agents = model_agents(host)?;
        if model_agents.is_empty() {
            host.warn(KIT.warning(
                "no-model-agents",
                "the [models] policy resolves only to Claude aliases; no model-specific agent \
                 definitions are needed",
            ));
        }
        write_model_agents(&mut emission, &dir.join(".claude/agents"), &model_agents)
    } else if input.plugin {
        write_plugin(&mut emission, &opts, out.as_deref(), SUPERSEDED_WORKFLOWS)
    } else if input.skills {
        // Generated before anything is written, so a `[models]` config
        // error aborts the whole emission.
        let model_agents = if platform == Platform::Claude && !input.user {
            model_agents(host)?
        } else {
            Vec::new()
        };
        if platform == Platform::Codex {
            host.warn(KIT.warning("codex-support", CODEX_SUPPORT_NOTE));
        }
        write_skills(
            &mut emission,
            platform,
            &opts,
            input.user,
            out.as_deref(),
            SUPERSEDED_WORKFLOWS,
            &model_agents,
        )
    } else {
        write_instruction(
            &mut emission,
            platform,
            input.project,
            reference(host)?,
            input.user,
            out.as_deref(),
        )
    };
    match written {
        Ok(()) => Ok(emission),
        Err(EmitError::Refused(message)) => Err(KIT.invalid_input(message)),
        Err(EmitError::Failed(message)) => Err(KIT.internal("write-failed", message)),
    }
}

/// The glob the project's guidance documents are at (`guidance.documents`),
/// for the project `rdm guidance` would read: `project`, else `RDM_PROJECT`,
/// else the default project of the plan repo's config, else of the user's.
/// With none of them, or without a plan repo, it is the glob that applies to
/// every project, `docs/guidance/*.md` unless configured.
fn guidance_location(
    project: Option<String>,
    host: &mut dyn Host,
) -> Result<String, ExtensionError> {
    let repo = repo_config(&HostStore::new(host));
    let global = global_config();
    let project = project
        .or_else(|| std::env::var("RDM_PROJECT").ok())
        .or_else(|| repo.with_global_defaults(&global).default_project);
    resolve_guidance_documents(project.as_deref(), &repo, &global, |key| {
        std::env::var(key).ok()
    })
    .map(|resolved| resolved.value)
    .map_err(|e| KIT.core(e))
}

/// The model-specific agent definitions the plan repo's `[models]` policy
/// needs, from the models extension's `model.agents` over the call's
/// store, rendered ([`render_model_agents`]). Its warnings (an unknown
/// `[models]` key) are the call's.
fn model_agents(host: &mut dyn Host) -> Result<Vec<ModelAgentFile>, ExtensionError> {
    let output = host
        .call("model.agents", json!({}))
        .map_err(|err| ExtensionError::from(&err))?;
    let agents: Vec<ModelAgent> =
        serde_json::from_value(output["agents"].clone()).map_err(|e| {
            KIT.internal(
                "bad-model-agents",
                format!("model.agents returned no list of agents: {e}"),
            )
        })?;
    Ok(render_model_agents(&agents))
}

/// The guide's command reference: the call context's [`COMMANDS_CONTEXT`]
/// entry, or none (so the guide renders without the section).
fn reference(host: &dyn Host) -> Result<CommandReference, ExtensionError> {
    let Some(entries) = host.context().get(COMMANDS_CONTEXT) else {
        return Ok(CommandReference::default());
    };
    let entries: Vec<ReferenceEntry> = serde_json::from_value(entries.clone())
        .map_err(|e| KIT.invalid_input(format!("the `{COMMANDS_CONTEXT}` context entry: {e}")))?;
    Ok(CommandReference { entries })
}

/// The view of an emission: the instruction guide itself, when it was not
/// written to a file, else one `Wrote <path>` line per file written, one
/// `Kept <path>` line per file that already existed, one line per
/// superseded-workflow cleanup outcome, one per skill the platform does not
/// get and one per such skill it has all the same, then the settings to add.
fn view(output: &Value) -> Result<View, serde_json::Error> {
    #[derive(Deserialize)]
    struct Cleaned {
        path: String,
        outcome: String,
        error: Option<String>,
    }
    #[derive(Deserialize)]
    struct Emitted {
        written: Vec<String>,
        #[serde(default)]
        kept: Vec<String>,
        cleanup: Vec<Cleaned>,
        content: Option<String>,
        #[serde(default)]
        withheld: Vec<String>,
        #[serde(default)]
        leftover: Vec<String>,
        settings: Option<Value>,
    }
    let emitted: Emitted = serde_json::from_value(output.clone())?;
    if let Some(content) = emitted.content {
        return Ok(View::new().body(content));
    }
    let mut lines: Vec<String> = emitted
        .written
        .iter()
        .map(|path| format!("Wrote {path}"))
        .collect();
    lines.extend(
        emitted
            .kept
            .iter()
            .map(|path| format!("Kept {path} (already exists)")),
    );
    lines.extend(emitted.cleanup.iter().map(|c| match c.outcome.as_str() {
        "removed" => format!("Removed {}", c.path),
        "skipped-modified" => format!(
            "Skipped {} (content modified since emission; left in place)",
            c.path
        ),
        "failed" => format!(
            "Failed to remove {}: {}",
            c.path,
            c.error.as_deref().unwrap_or_default()
        ),
        _ => format!(
            "Skipped {} (invalid superseded-workflow table entry name; not a bare filename)",
            c.path
        ),
    }));
    lines.extend(
        emitted
            .withheld
            .iter()
            .map(|name| format!("Withheld {name} (pi cannot run it yet)")),
    );
    lines.extend(emitted.leftover.iter().map(|path| {
        format!("Left {path} from an older installation: pi still offers it, so remove it unless you need it")
    }));
    let mut view = View::new();
    if !lines.is_empty() {
        view = view.list(lines);
    }
    if let Some(settings) = emitted.settings {
        view = view
            .paragraph(
                "To run Claude in pi over ACP, add this to pi's settings.json. Without the three \
                 time limits, Claude takes every command and workflow longer than a minute for a \
                 failure. See https://github.com/edpaget/rdm/blob/main/docs/guides/pi-support.md",
            )
            .body(serde_json::to_string_pretty(&settings)?);
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use rdm_host::view::NoSpell;
    use rdm_host::{CallContext, ExtensionHost, Ports};
    use rdm_kernel::store::MemoryStore;

    use super::*;

    fn host() -> ExtensionHost<'static> {
        rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(AgentConfigExtension::new()))
            .build()
    }

    #[test]
    fn the_manifest_registers() {
        let host = host();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        // `agent-config.emit` is the top-level `rdm agent-config`: a local
        // operation that needs no plan repo, stages nothing, is handed the
        // command reference, keeps its warnings on stderr and prints
        // through its view.
        let reserved = ["root", "format", "no-index", "help", "body"];
        let (extension, spec) = host.operation("agent-config.emit").unwrap();
        assert_eq!(extension, AgentConfigExtension::NAME);
        let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
        assert_eq!(shape.path, ["agent-config"]);
        assert_eq!(shape.project, None);
        assert!(shape.local && shape.without_plan_repo && shape.warnings_on_stderr);
        assert!(shape.command_reference);
        assert!(spec.view && !spec.mutates);
        assert_eq!(spec.hints.positional, ["platform"]);
        assert_eq!(spec.hints.conflicts.len(), CONFLICTS.len());
    }

    /// `agent-config.emit` called over an empty store with `context`.
    fn emit(input: Value, context: &CallContext) -> Result<Value, rdm_host::Error> {
        let mut store = MemoryStore::new();
        host()
            .call(Ports::new(&mut store, context), "agent-config.emit", input)
            .map(|outcome| outcome.output)
    }

    #[test]
    fn the_guide_ends_with_the_command_reference_the_context_hands_it() {
        let context = CallContext::new(None)
            .with_entry(
                COMMANDS_CONTEXT,
                json!([
                    { "operation": "task.create", "command": "task create" },
                    { "operation": "doc.list", "command": null }
                ]),
            )
            .unwrap();
        let output = emit(json!({ "platform": "claude", "project": "demo" }), &context).unwrap();
        let content = output["content"].as_str().unwrap();
        assert!(
            content.contains("- `rdm task create` — `task.create`\n"),
            "{content}"
        );
        assert!(content.contains("`doc.list`"), "{content}");
        assert_eq!(output["written"], json!([]));

        // With no reference, the guide renders without the section.
        let output = emit(json!({ "platform": "claude" }), &CallContext::new(None)).unwrap();
        let content = output["content"].as_str().unwrap();
        assert!(!content.contains("## Command reference"), "{content}");
    }

    #[test]
    fn an_unknown_platform_or_a_refused_combination_is_invalid_input() {
        let context = CallContext::new(None);
        for input in [
            json!({ "platform": "emacs" }),
            json!({ "platform": "pi", "plugin": true, "out": "d" }),
            json!({ "platform": "codex", "plugin": true, "out": "d" }),
            json!({ "platform": "claude", "plugin": true, "user": true }),
            json!({ "platform": "claude", "skills": true, "plugin": true }),
            json!({ "platform": "cursor", "agents": true, "out": "d" }),
            json!({ "platform": "claude", "agents": true }),
            json!({ "platform": "claude", "plugin": true }),
            json!({ "platform": "claude", "guidance": true }),
            json!({ "platform": "claude", "guidance": true, "out": "d", "skills": true }),
            json!({ "platform": "claude", "guidance": true, "out": "d", "plugin": true }),
            json!({ "platform": "claude", "guidance": true, "out": "d", "agents": true }),
            json!({ "platform": "claude", "guidance": true, "user": true }),
        ] {
            let err = emit(input.clone(), &context).unwrap_err();
            assert_eq!(
                err.class(),
                rdm_host::ErrorClass::InvalidInput,
                "{input}: {err}"
            );
        }
    }

    #[test]
    fn an_emission_reads_as_the_guide_or_what_it_wrote() {
        let guide = view(&json!({ "written": [], "cleanup": [], "content": "# Guide\n" })).unwrap();
        assert_eq!(guide.text(&NoSpell), "# Guide\n");
        let wrote = view(&json!({
            "written": ["d/a.md", "d/b.md"],
            "cleanup": [
                { "path": "d/w/old.js", "outcome": "removed" },
                { "path": "d/w/mine.js", "outcome": "skipped-modified" },
                { "path": "d/w/locked.js", "outcome": "failed", "error": "denied" },
                { "path": "../x.js", "outcome": "invalid-name" }
            ],
            "kept": ["d/mine.md"]
        }))
        .unwrap();
        assert_eq!(
            wrote.text(&NoSpell),
            "Wrote d/a.md\nWrote d/b.md\nKept d/mine.md (already exists)\nRemoved d/w/old.js\n\
             Skipped d/w/mine.js (content modified since emission; left in place)\n\
             Failed to remove d/w/locked.js: denied\n\
             Skipped ../x.js (invalid superseded-workflow table entry name; not a bare filename)\n"
        );
        let nothing = view(&json!({ "written": [], "cleanup": [] })).unwrap();
        assert_eq!(nothing.text(&NoSpell), "");
        let settings = json!({ "acp": { "agents": {} } });
        let pi = view(&json!({
            "written": ["d/a.md"], "cleanup": [], "withheld": ["rdm-do"],
            "leftover": ["d/rdm-do/SKILL.md"], "settings": settings
        }))
        .unwrap();
        let text = pi.text(&NoSpell);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[1].contains("rdm-do"), "{text}");
        assert!(lines[2].contains("d/rdm-do/SKILL.md"), "{text}");
        let printed = &text[text.find('{').unwrap()..];
        assert_eq!(serde_json::from_str::<Value>(printed).unwrap(), settings);
    }
}
