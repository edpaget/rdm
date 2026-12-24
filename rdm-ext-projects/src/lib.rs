#![warn(missing_docs)]
//! rdm-ext-projects: rdm's built-in `projects` extension.
//!
//! It offers the project-level commands as host operations — the project
//! documents (`project.create`, `project.show`, `project.update`,
//! `project.list`), the plan repo's configuration (`config.get`,
//! `config.list`, `config.set`), the configured verification command
//! (`verify.resolve`) and the data model (`describe.show`) — by wrapping
//! the same functions the matching commands call. Each operation runs them
//! over a [`HostStore`], so every read and write of the plan repo goes
//! through the host, and returns the [`json`](mod@json) value the command
//! prints with `--format json`. A project's source update
//! ([`project`](mod@project)) with its
//! refusals ([`Error`]) and the `describe` listing ([`describe`]) live in
//! this crate; creating and listing projects, and the configuration
//! resolvers, are `rdm_core`'s. The model policy operations belong to the
//! `models` extension.
//!
//! Configuration is resolved as the commands resolve it: `rdm.toml` is read
//! through the host's store, the global config through
//! [`rdm_core::root::read_global_config`] (the reader the CLI's loaders
//! use), and the documented `RDM_*` overrides from the process environment.
//!
//! `config.set` writes the plan repo's `rdm.toml` — repo-wide, or one
//! project's `[projects.<name>]` overrides — or, with `global`, the user's
//! global config file ([`global`]), outside the plan repo and the call's
//! changeset: a local operation.
//!
//! Every project and config operation, and `describe.show`, carries a
//! command hint, so `rdm project …`, `rdm config …` and `rdm describe` are
//! generated from them, printed through their views ([`display::view`]).
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-projects` cargo feature.

use std::collections::BTreeMap;

use rdm_core::config::{Config, GlobalConfig};
use rdm_core::root::GlobalConfigFile;
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, boolean, described, object, project, slug, string, strings};
use rdm_host::{
    AdapterFlag, AdapterHints, CommandHint, Extension, ExtensionError, Host as HostApi, HostStore,
    Manifest, OperationSpec, View, ViewRequest,
};
use rdm_kernel::store::Store;

pub mod describe;
pub mod display;
pub mod error;
pub mod global;
pub mod json;
pub mod project;

pub use error::{Error, Result};

use crate::project::SourceUpdate;
use serde::Deserialize;
use serde_json::{Value, json};

/// The built-in `projects` extension.
#[derive(Debug, Default)]
pub struct ProjectsExtension;

impl ProjectsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "projects";

    /// The extension.
    #[must_use]
    pub fn new() -> ProjectsExtension {
        ProjectsExtension
    }
}

const KIT: Kit = Kit::new(ProjectsExtension::NAME);

/// Hints for an operation that takes `positional` positionally and has no
/// `project` input to default from `RDM_PROJECT`.
fn positional(positional: &[&str]) -> AdapterHints {
    AdapterHints {
        positional: positional.iter().map(ToString::to_string).collect(),
        env: BTreeMap::new(),
        body: None,
        ..AdapterHints::default()
    }
}

/// The keys every project (`project show --format json`) carries.
fn project_schema() -> Value {
    json!({
        "type": "object",
        "required": ["name", "title", "body"],
        "properties": {
            "name": string(),
            "title": string(),
            "body": string(),
            "source": {
                "type": "object",
                "required": ["repo"],
                "properties": { "repo": string(), "default_branch": string() }
            }
        }
    })
}

/// A set configuration key: `{key, value, source}`, and the project whose
/// override it is, when it is one.
fn config_value_schema() -> Value {
    json!({
        "type": "object",
        "required": ["key", "value", "source"],
        "properties": {
            "key": string(),
            "value": string(),
            "source": string(),
            "project": string()
        }
    })
}

/// `rdm project`'s help line.
const PROJECT_ABOUT: &str = "Manage projects";

/// `rdm config`'s help line.
const CONFIG_ABOUT: &str = "View or modify configuration";

/// `rdm verify`'s help line, shared with the worktrees extension's
/// `verify.run`.
const VERIFY_ABOUT: &str = "Resolve and run the project's configured verification command";

/// The `--project` of the `config` commands: a plain flag, never filled in
/// from `RDM_PROJECT` or `default_project`.
const CONFIG_PROJECT: &str = "Resolve the key for this project, reporting a `[projects.<name>]` \
     override when one is set. Only the project-scopable keys (dispatch.verify, gates.reviewed, \
     default_branch, guidance.documents, citations.documents) are accepted. Never taken from \
     RDM_PROJECT or default_project.";

/// `rdm <group> <verb>`, with `group_about` as its group's help line.
fn command(group: &str, verb: &str, group_about: &str) -> CommandHint {
    CommandHint::default()
        .path(&[group, verb])
        .group_about(group_about)
}

/// A spec whose command, when it has one, prints through its view.
fn spec(
    name: &str,
    summary: &str,
    input: Value,
    output: Value,
    mutates: bool,
    hints: AdapterHints,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input,
        output,
        mutates,
        view: hints.command.is_some(),
        hints,
        renders: Vec::new(),
    }
}

fn operations() -> Vec<OperationSpec> {
    let name = || described(slug(), "Project slug");
    vec![
        spec(
            "project.create",
            "Create a project",
            object(
                &["name"],
                json!({
                    "name": described(slug(), "Project slug (used in directory names)"),
                    "title": described(string(), "Human-readable title")
                }),
            ),
            project_schema(),
            true,
            positional(&["name"]).command(command("project", "create", PROJECT_ABOUT)),
        ),
        spec(
            "project.show",
            "Show a project",
            object(&["name"], json!({ "name": name() })),
            project_schema(),
            false,
            positional(&["name"]).command(command("project", "show", PROJECT_ABOUT)),
        ),
        spec(
            "project.update",
            "Set or clear a project's source code repository",
            object(
                &["name"],
                json!({
                    "name": name(),
                    "source_repo": described(
                        string(),
                        "Repository locator (a clone URL or a filesystem path)"
                    ),
                    "source_branch": described(
                        string(),
                        "Branch `rdm:src/` links resolve against when no `@<rev>` is given. \
                         Requires a configured or simultaneously supplied `--source-repo`"
                    ),
                    "clear_source": described(
                        boolean(),
                        "Remove the configured source repository entirely"
                    )
                }),
            ),
            project_schema(),
            true,
            positional(&["name"])
                .conflict("source_repo", "clear_source")
                .conflict("source_branch", "clear_source")
                .command(command("project", "update", PROJECT_ABOUT).about(
                    "This is the only supported way to set `Project::source` — the \
                     repository `rdm:src/` links and `change/<ref>` reviews resolve against. \
                     Editing the plan repo by hand is not a substitute.",
                )),
        ),
        spec(
            "project.list",
            "List every project",
            object(&[], json!({})),
            strings(),
            false,
            positional(&[]).command(command("project", "list", PROJECT_ABOUT)),
        ),
        spec(
            "config.get",
            "Resolve one configuration key, with where its value came from",
            object(
                &["key"],
                json!({
                    "key": described(
                        string(),
                        "Config key (e.g. default_project, default_format, remote.default, \
                         root, server.quick_filters, dispatch.verify)"
                    ),
                    "project": described(project(), CONFIG_PROJECT)
                }),
            ),
            json!({
                "type": ["object", "null"],
                "properties": { "key": string(), "value": string(), "source": string() }
            }),
            false,
            positional(&["key"])
                .adapter_flag(AdapterFlag::value(
                    "raw",
                    "value",
                    Some(
                        "Print only the value, with no `(source: ...)` annotation, and print \
                         nothing at all when the key is unset. Intended for scripts and agents \
                         that consume the value verbatim",
                    ),
                ))
                .command(command("config", "get", CONFIG_ABOUT).without_plan_repo()),
        ),
        spec(
            "config.list",
            "Resolve every configuration key",
            object(
                &[],
                json!({
                    "project": described(
                        project(),
                        "List only the project-scopable keys (dispatch.verify, gates.reviewed, \
                         default_branch, guidance.documents, citations.documents), each \
                         resolved for this project. Never taken from RDM_PROJECT or \
                         default_project"
                    )
                }),
            ),
            array_of(json!({
                "type": "object",
                "required": ["key"],
                "properties": {
                    "key": string(),
                    "value": string(),
                    "source": string(),
                    "error": string()
                }
            })),
            false,
            positional(&[]).command(command("config", "list", CONFIG_ABOUT).without_plan_repo()),
        ),
        spec(
            "config.set",
            "Set a configuration key in the plan repo's rdm.toml, or the global config",
            object(
                &["key", "value"],
                json!({
                    "key": described(string(), "Config key to set"),
                    "value": described(
                        string(),
                        "Value to set. For `server.quick_filters`, use the \
                         `Label:tag,Label2:tag2` form (e.g. `Bug:bug,Refactor:refactor`); an \
                         empty string clears all chips. `dispatch.verify` is repo-only \
                         (rejected with `--global`) and takes one non-empty command string"
                    ),
                    "project": described(
                        project(),
                        "Write a per-project override to `[projects.<name>]` in the repo \
                         config instead of the plan-repo-wide value. Only the project-scopable \
                         keys (dispatch.verify, gates.reviewed, default_branch, \
                         guidance.documents, citations.documents) are accepted. Never taken \
                         from RDM_PROJECT or default_project"
                    ),
                    "global": described(
                        boolean(),
                        "Write to global config instead of repo config"
                    )
                }),
            ),
            config_value_schema(),
            true,
            positional(&["key", "value"])
                .conflict("global", "project")
                .local()
                .command(command("config", "set", CONFIG_ABOUT).without_plan_repo()),
        ),
        OperationSpec {
            name: "verify.resolve".to_string(),
            summary: "Report the configured verification command, or `unresolved`".to_string(),
            input: object(
                &["project"],
                json!({
                    "project": described(
                        project(),
                        "Project whose command to resolve: `RDM_DISPATCH_VERIFY` first, then \
                         that project's override, then the plan-repo-wide value"
                    )
                }),
            ),
            output: json!({
                "type": "object",
                "required": ["command", "resolved"],
                "properties": {
                    "command": { "type": ["string", "null"] },
                    "resolved": boolean()
                }
            }),
            mutates: false,
            hints: positional(&[]).project("project").command(
                CommandHint::default()
                    .path(&["verify", "resolve"])
                    .group_about(VERIFY_ABOUT)
                    .about(
                        "Always exits 0 — this is a query. Callers key off the `resolved` \
                         field of `--format json`, never off the process exit code.",
                    ),
            ),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "describe.show".to_string(),
            summary: "Describe the data model: every entity, or one".to_string(),
            input: object(
                &[],
                json!({
                    "entity": described(
                        string(),
                        "Entity name to describe (project, roadmap, phase, task). Omit to \
                         list all"
                    )
                }),
            ),
            output: json!({ "type": ["array", "object"] }),
            mutates: false,
            // The model is the build's, not a plan repo's: the command runs
            // with or without one.
            hints: positional(&["entity"]).command(
                CommandHint::default()
                    .path(&["describe"])
                    .without_plan_repo()
                    .about(
                        "Lists every entity rdm tracks, or one entity's fields with their \
                         types and values. Needs no plan repo.",
                    ),
            ),
            renders: Vec::new(),
            view: true,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectCreateInput {
    name: String,
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectShowInput {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectUpdateInput {
    name: String,
    source_repo: Option<String>,
    source_branch: Option<String>,
    #[serde(default)]
    clear_source: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigGetInput {
    key: String,
    project: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigListInput {
    project: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigSetInput {
    key: String,
    value: String,
    project: Option<String>,
    #[serde(default)]
    global: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyResolveInput {
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribeInput {
    entity: Option<String>,
}

/// The process environment, as core's resolvers read it.
fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// `config.set` with `global`: sets `key` in the user's global config file,
/// outside the plan repo and the call's changeset, and returns it as set.
///
/// An unknown or retired key, a repo-only one, a value the key refuses and
/// a `project` beside `global` are invalid input, refused before the file is
/// touched. The file is rewritten whole, so one that cannot be read, or is
/// not valid, is left as it is and is internal: what it holds, the server's
/// access settings among it, would be lost. So is one that cannot be written.
fn set_global(
    key: &str,
    value: &str,
    project: Option<&str>,
) -> std::result::Result<Value, ExtensionError> {
    if project.is_some() {
        return Err(KIT.invalid_input("`global` and `project` conflict"));
    }
    rdm_core::config::validate_key(key).map_err(|e| KIT.core(e))?;
    if global::is_repo_only(key) {
        return Err(KIT.invalid_input(format!(
            "'{key}' can only be set in repo config — omit --global"
        )));
    }
    let unreadable = |path: std::path::PathBuf, error: String| {
        let path = path.display();
        KIT.internal(
            "global-config-unreadable",
            format!("{path} was left as it is, because it could not be read: {error}"),
        )
    };
    let mut config = match rdm_core::root::read_global_config() {
        GlobalConfigFile::Missing => GlobalConfig::default(),
        GlobalConfigFile::Loaded(config) => *config,
        GlobalConfigFile::Unreadable { path, error } => {
            return Err(unreadable(path, error.to_string()));
        }
        GlobalConfigFile::Invalid { path, error } => {
            return Err(unreadable(path, error.to_string()));
        }
    };
    global::set_field(&mut config, key, value).map_err(|e| KIT.invalid_input(e))?;
    rdm_core::root::write_global_config(&config)
        .map_err(|e| KIT.internal("global-config-unwritable", e.to_string()))?;
    KIT.output(json::config_value_to_json(
        key,
        &rdm_core::config::ResolvedValue {
            value: rdm_core::config::shown(key, value.to_string()),
            source: rdm_core::config::ConfigSource::Global,
        },
    ))
}

/// `rdm.toml` as the configuration commands read it: missing or malformed
/// counts as the default config.
fn repo_config_lenient(store: &impl Store) -> Config {
    rdm_core::io::load_config(store).unwrap_or_default()
}

impl Extension for ProjectsExtension {
    fn manifest(&mut self) -> std::result::Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> std::result::Result<View, ExtensionError> {
        let output = request.output;
        let built = match request.op {
            "describe.show" => display::view::describe(output),
            "project.create" => display::view::project_created(output),
            "project.update" => display::view::project_updated(output),
            "project.show" => display::view::project(output),
            "project.list" => display::view::projects(output),
            "config.get" => display::view::config_value(output),
            "config.list" => display::view::config_list(output),
            "config.set" => display::view::config_set(output),
            "verify.resolve" => display::view::verify_resolve(output),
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

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        host: &mut dyn HostApi,
    ) -> std::result::Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "project.create" => {
                let ProjectCreateInput { name, title } = KIT.input(raw)?;
                let title = title.as_deref().unwrap_or(&name);
                let doc = rdm_core::ops::project::create_project(&mut store, &name, title)
                    .map_err(|e| KIT.core(e))?;
                KIT.output(json::project_to_json(&doc))
            }
            "project.show" => {
                let ProjectShowInput { name } = KIT.input(raw)?;
                let doc = rdm_core::io::load_project(&store, &name).map_err(|e| KIT.core(e))?;
                KIT.output(json::project_to_json(&doc))
            }
            "project.update" => {
                let ProjectUpdateInput {
                    name,
                    source_repo,
                    source_branch,
                    clear_source,
                } = KIT.input(raw)?;
                let update =
                    SourceUpdate::from_args(&name, source_repo, source_branch, clear_source)
                        .map_err(Error::into_extension_error)?;
                let doc = project::update_project_source(&mut store, &name, update)
                    .map_err(Error::into_extension_error)?;
                KIT.output(json::project_to_json(&doc))
            }
            "project.list" => {
                let NoInput {} = KIT.input(raw)?;
                KIT.output(rdm_core::ops::project::list_projects(&store).map_err(|e| KIT.core(e))?)
            }
            "config.get" => {
                let ConfigGetInput { key, project } = KIT.input(raw)?;
                let global = rdm_core::root::load_global_config();
                let resolved = rdm_core::config::resolve_key(
                    &key,
                    project.as_deref(),
                    || repo_config_lenient(&store),
                    &global,
                    env,
                )
                .map_err(|e| KIT.core(e))?;
                KIT.output(
                    resolved
                        .as_ref()
                        .map(|resolved| json::config_value_to_json(&key, resolved)),
                )
            }
            "config.list" => {
                let ConfigListInput { project } = KIT.input(raw)?;
                let global = rdm_core::root::load_global_config();
                let repo = repo_config_lenient(&store);
                KIT.output(
                    rdm_core::config::resolve_keys(project.as_deref(), &repo, &global, env)
                        .iter()
                        .map(|(key, resolved)| json::config_entry_to_json(key, resolved))
                        .collect::<Vec<_>>(),
                )
            }
            "config.set" => {
                let ConfigSetInput {
                    key,
                    value,
                    project,
                    global,
                } = KIT.input(raw)?;
                if global {
                    return set_global(&key, &value, project.as_deref());
                }
                let mut config = repo_config_lenient(&store);
                rdm_core::config::set_key(&mut config, &key, &value, project.as_deref())
                    .map_err(|e| KIT.core(e))?;
                rdm_core::io::save_config(&mut store, &config).map_err(|e| KIT.core(e))?;
                let (stored, source) = match project.as_deref() {
                    Some(project) => (
                        config.projects.get(project).and_then(|o| o.value(&key)),
                        rdm_core::config::ConfigSource::Project,
                    ),
                    None => (
                        rdm_core::config::repo_value(&config, &key),
                        rdm_core::config::ConfigSource::Repo,
                    ),
                };
                let mut output = KIT.output(json::config_value_to_json(
                    &key,
                    &rdm_core::config::ResolvedValue {
                        value: stored.unwrap_or(value),
                        source,
                    },
                ))?;
                if let Some(project) = project {
                    output["project"] = Value::String(project);
                }
                Ok(output)
            }
            "verify.resolve" => {
                let VerifyResolveInput { project } = KIT.input(raw)?;
                let global = rdm_core::root::load_global_config();
                let repo = repo_config_lenient(&store);
                let resolved = rdm_core::config::resolve_verify(&project, &repo, &global, env)
                    .map_err(|e| KIT.core(e))?;
                KIT.output(json::verify_resolve_to_json(resolved.as_ref()))
            }
            "describe.show" => {
                let DescribeInput { entity } = KIT.input(raw)?;
                let entities = describe::all_entities(store.host_ref().kinds());
                match entity {
                    None => KIT.output(entities),
                    Some(name) => match entities.iter().find(|e| e.name == name) {
                        Some(entity) => KIT.output(entity),
                        None => {
                            let valid: Vec<&str> = entities.iter().map(|e| e.name).collect();
                            Err(KIT.invalid_input(format!(
                                "unknown entity '{name}'. Valid entities: {}",
                                valid.join(", ")
                            )))
                        }
                    },
                }
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(ProjectsExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in [
            "project.create",
            "project.show",
            "project.update",
            "project.list",
            "config.get",
            "config.list",
            "config.set",
            "verify.resolve",
            "describe.show",
        ] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("projects"));
        }
        // `describe.show` is `rdm describe`, a top-level verb, and every
        // project and config operation `rdm <group> <verb>`, each with no
        // project hint and printed through its view; `verify.resolve` is
        // `rdm verify resolve`, its project resolved as every command's.
        let reserved = ["root", "format", "no-index", "help", "body"];
        let commands = [
            ("describe.show", &["describe"][..], true, false),
            ("project.create", &["project", "create"], false, false),
            ("project.show", &["project", "show"], false, false),
            ("project.update", &["project", "update"], false, false),
            ("project.list", &["project", "list"], false, false),
            ("config.get", &["config", "get"], true, false),
            ("config.list", &["config", "list"], true, false),
            ("config.set", &["config", "set"], true, true),
        ];
        for (op, path, without_plan_repo, local) in commands {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
            assert_eq!(shape.path, path, "{op}");
            assert_eq!(shape.project, None, "{op}");
            assert_eq!(shape.without_plan_repo, without_plan_repo, "{op}");
            assert_eq!(shape.local, local, "{op}");
            assert!(spec.view, "{op}");
        }
        let (_, get) = host.operation("config.get").unwrap();
        let get = rdm_host::adapter::CommandShape::new(get, &reserved).unwrap();
        assert_eq!(
            get.value()
                .map(|(flag, property)| (flag.flag.as_str(), property)),
            Some(("raw", "value"))
        );
        let (_, verify) = host.operation("verify.resolve").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(verify, &reserved).unwrap();
        assert_eq!(shape.path, ["verify", "resolve"]);
        assert_eq!(shape.project.as_deref(), Some("project"));
        assert!(!shape.without_plan_repo && !shape.local);
        assert!(verify.view);
    }

    /// `config.set` with `global` and a repo-only key is refused as invalid
    /// input before the global config file or the store is touched.
    #[test]
    fn config_set_refuses_a_repo_only_key_globally_and_stages_nothing() {
        let kinds = rdm_core::vocabulary::base_registry();
        let mut host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(ProjectsExtension::new()))
            .build();
        let mut store = rdm_kernel::store::MemoryStore::with_contents(vec![(
            "rdm.toml",
            "default_branch = \"trunk\"\n",
        )]);
        let context = rdm_host::CallContext::new(None);

        for input in [
            json!({ "key": "dispatch.verify", "value": "make", "global": true }),
            json!({ "key": "max_refutations", "value": "7", "global": true }),
            json!({ "key": "no.such.key", "value": "x", "global": true }),
            json!({ "key": "default_branch", "value": "main", "global": true, "project": "p" }),
        ] {
            let err = host
                .call(
                    rdm_host::Ports::new(&mut store, &context),
                    "config.set",
                    input.clone(),
                )
                .unwrap_err();
            assert_eq!(
                err.class(),
                rdm_host::ErrorClass::InvalidInput,
                "{input}: {err}"
            );
        }
        let err = host
            .call(
                rdm_host::Ports::new(&mut store, &context),
                "config.set",
                json!({ "key": "dispatch.verify", "value": "make", "global": true }),
            )
            .unwrap_err();
        assert!(err.to_string().contains("omit --global"), "{err}");
        let config = rdm_kernel::store::RelPath::new("rdm.toml").unwrap();
        // The one file `config.set` writes is as it was.
        assert_eq!(store.read(&config).unwrap(), "default_branch = \"trunk\"\n");
    }
}
