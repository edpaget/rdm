#![warn(missing_docs)]
//! rdm-ext-projects: rdm's built-in `projects` extension.
//!
//! It offers the project-level commands as host operations — the project
//! documents (`project.create`, `project.show`, `project.update`,
//! `project.list`), the plan repo's configuration (`config.get`,
//! `config.list`, `config.set`), the configured verification command
//! (`verify.resolve`) and the data model (`describe.show`) — by wrapping
//! the same `rdm_core` functions the matching commands call. Each operation
//! runs them over a [`HostStore`], so every read and write of the plan repo
//! goes through the host, and returns the `rdm_core::json` value the command
//! prints with `--format json`. The model policy operations belong to the
//! `models` extension. `rdm describe` is generated from `describe.show`,
//! printing its text and markdown through its view ([`display::view`]).
//!
//! Configuration is resolved as the commands resolve it: `rdm.toml` is read
//! through the host's store, the global config through
//! [`rdm_core::root::read_global_config`] (the reader the CLI's loaders
//! use), and the documented `RDM_*` overrides from the process environment.
//!
//! `config.set` writes the plan repo's `rdm.toml` — repo-wide, or one
//! project's `[projects.<name>]` overrides. The command's `--global` variant
//! writes the user's global config file, outside the plan repo and the
//! call's changeset, so the operation refuses `global`.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-projects` cargo feature.

use std::collections::BTreeMap;

use rdm_core::config::Config;
use rdm_core::json;
use rdm_core::ops::project::SourceUpdate;
use rdm_core::store::Store;
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, boolean, described, object, project, slug, string, strings};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, Host as HostApi, HostStore, Manifest,
    OperationSpec, View, ViewRequest,
};

pub mod display;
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

/// A resolved configuration key: `{key, value, source}`.
fn config_value_schema() -> Value {
    json!({
        "type": "object",
        "required": ["key", "value", "source"],
        "properties": { "key": string(), "value": string(), "source": string() }
    })
}

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "project.create".to_string(),
            summary: "Create a project".to_string(),
            input: object(&["name"], json!({ "name": slug(), "title": string() })),
            output: project_schema(),
            mutates: true,
            hints: positional(&["name"]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "project.show".to_string(),
            summary: "Show a project".to_string(),
            input: object(&["name"], json!({ "name": slug() })),
            output: project_schema(),
            mutates: false,
            hints: positional(&["name"]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "project.update".to_string(),
            summary: "Set or clear a project's source code repository".to_string(),
            input: object(
                &["name"],
                json!({
                    "name": slug(),
                    "source_repo": string(),
                    "source_branch": string(),
                    "clear_source": boolean()
                }),
            ),
            output: project_schema(),
            mutates: true,
            hints: positional(&["name"]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "project.list".to_string(),
            summary: "List every project".to_string(),
            input: object(&[], json!({})),
            output: strings(),
            mutates: false,
            hints: positional(&[]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "config.get".to_string(),
            summary: "Resolve one configuration key, with where its value came from".to_string(),
            input: object(&["key"], json!({ "key": string(), "project": project() })),
            output: json!({
                "type": ["object", "null"],
                "properties": { "key": string(), "value": string(), "source": string() }
            }),
            mutates: false,
            hints: positional(&["key"]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "config.list".to_string(),
            summary: "Resolve every configuration key".to_string(),
            input: object(&[], json!({ "project": project() })),
            output: array_of(json!({
                "type": "object",
                "required": ["key"],
                "properties": {
                    "key": string(),
                    "value": string(),
                    "source": string(),
                    "error": string()
                }
            })),
            mutates: false,
            hints: positional(&[]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "config.set".to_string(),
            summary: "Set a configuration key in the plan repo's rdm.toml".to_string(),
            input: object(
                &["key", "value"],
                json!({
                    "key": string(),
                    "value": string(),
                    "project": project(),
                    "global": boolean()
                }),
            ),
            output: config_value_schema(),
            mutates: true,
            hints: positional(&["key", "value"]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "verify.resolve".to_string(),
            summary: "Resolve a project's configured verification command".to_string(),
            input: object(&["project"], json!({ "project": project() })),
            output: json!({
                "type": "object",
                "required": ["command", "resolved"],
                "properties": {
                    "command": { "type": ["string", "null"] },
                    "resolved": boolean()
                }
            }),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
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

/// `rdm.toml` as the configuration commands read it: missing or malformed
/// counts as the default config.
fn repo_config_lenient(store: &impl Store) -> Config {
    rdm_core::io::load_config(store).unwrap_or_default()
}

impl Extension for ProjectsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        let built = match request.op {
            "describe.show" => display::view::describe(request.output),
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
    ) -> Result<Value, ExtensionError> {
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
                        .map_err(|e| KIT.core(e))?;
                let doc = rdm_core::ops::project::update_project_source(&mut store, &name, update)
                    .map_err(|e| KIT.core(e))?;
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
                    return Err(KIT.invalid_input(
                        "config.set writes the plan repo's rdm.toml; the global config file is \
                         outside the plan repo, so `global` is not available as an operation \
                         (run `rdm config set --global`)",
                    ));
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
                KIT.output(json::config_value_to_json(
                    &key,
                    &rdm_core::config::ResolvedValue {
                        value: stored.unwrap_or(value),
                        source,
                    },
                ))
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
                let entities = rdm_core::describe::all_entities(store.host_ref().kinds());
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
        // `describe.show` is `rdm describe`, a top-level verb with no
        // project that runs without a plan repo; the other operations are
        // no command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        let (_, spec) = host.operation("describe.show").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
        assert_eq!(shape.path, ["describe"]);
        assert_eq!(shape.project, None);
        assert!(shape.without_plan_repo);
        assert!(spec.view);
        for op in operations().iter().filter(|op| op.name != "describe.show") {
            assert!(op.hints.command.is_none(), "{}", op.name);
            assert!(!op.view, "{}", op.name);
        }
    }

    /// `config.set` with `global` would write outside the plan repo, which
    /// no operation does (the command writes the global config file), so
    /// it is refused as invalid input before anything is staged.
    #[test]
    fn config_set_refuses_global_and_stages_nothing() {
        let kinds = rdm_core::vocabulary::base_registry();
        let mut host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(ProjectsExtension::new()))
            .build();
        let mut store = rdm_core::store::MemoryStore::with_contents(vec![(
            "rdm.toml",
            "max_refutations = 2\n",
        )]);
        let context = rdm_host::CallContext::new(None);

        let err = host
            .call(
                rdm_host::Ports::new(&mut store, &context),
                "config.set",
                json!({ "key": "max_refutations", "value": "7", "global": true }),
            )
            .unwrap_err();

        assert_eq!(err.class(), rdm_host::ErrorClass::InvalidInput, "{err}");
        let config = rdm_core::store::RelPath::new("rdm.toml").unwrap();
        // The one file `config.set` writes is as it was.
        assert_eq!(store.read(&config).unwrap(), "max_refutations = 2\n");
    }
}
