//! [`ModelsExtension`]: the model policy as host operations.

use std::collections::BTreeMap;

use rdm_core::model::{ModelTier, ParseError};
use rdm_core::root::{GlobalConfigText, read_global_config_text};
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, boolean, described, object, object_with, string};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, Host as HostApi, HostStore, Manifest,
    OperationSpec, View, ViewRequest, Warning,
};
use rdm_kernel::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::{LoadError, ModelsConfig, load_strict};
use crate::policy::{
    DispatchStep, Escalation, Host, PresetRequest, ResolveRequest, available_presets, model_agents,
    resolve_view, select_policy, show_view,
};

/// The built-in `models` extension.
#[derive(Debug)]
pub struct ModelsExtension {
    /// Reads the global config file the `[models]` table falls back to.
    global_config: fn() -> GlobalConfigText,
}

impl ModelsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "models";

    /// The extension, reading the machine's global config file
    /// ([`read_global_config_text`]).
    #[must_use]
    pub fn new() -> ModelsExtension {
        ModelsExtension::with_global_config(read_global_config_text)
    }

    /// The extension, reading the global config through `global_config`
    /// instead of the machine's file, so a caller (a test) decides what the
    /// `[models]` table falls back to.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::root::GlobalConfigText;
    /// use rdm_ext_models::ModelsExtension;
    ///
    /// let extension = ModelsExtension::with_global_config(|| GlobalConfigText::Missing);
    /// # let _ = extension;
    /// ```
    #[must_use]
    pub fn with_global_config(global_config: fn() -> GlobalConfigText) -> ModelsExtension {
        ModelsExtension { global_config }
    }
}

impl Default for ModelsExtension {
    fn default() -> ModelsExtension {
        ModelsExtension::new()
    }
}

const KIT: Kit = Kit::new(ModelsExtension::NAME);

const TIERS: &[&str] = &["small", "medium", "large", "frontier"];

const HOSTS: &[&str] = &["claude", "codex", "pi"];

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

/// The keys `model resolve --format json` always carries.
fn resolved_model_schema() -> Value {
    object_with(&[
        "step", "host", "preset", "tier", "model", "effort", "provider",
    ])
}

/// The keys `model show --format json` always carries.
fn model_policy_schema() -> Value {
    object_with(&[
        "host",
        "preset",
        "presets",
        "small",
        "medium",
        "large",
        "frontier",
        "review_floor",
        "plan_floor",
        "escalation_cap",
        "escalation_enabled",
        "profiles",
        "steps",
    ])
}

/// The preset-selection inputs `model resolve` and `model show` share,
/// `verb` naming what each does with the preset.
fn preset_properties(properties: &mut Value, verb: &str) {
    properties["preset"] = described(
        string(),
        &format!(
            "Model preset to {verb} with; overrides RDM_MODEL_PRESET and the `[models] preset` \
             key"
        ),
    );
    properties["no_preset"] = described(
        boolean(),
        &format!(
            "{} with no preset, ignoring RDM_MODEL_PRESET and the `[models] preset` key",
            if verb == "resolve" {
                "Resolve"
            } else {
                "Show the policy"
            }
        ),
    );
}

/// A tier, host or similar name the operation parses itself, so a bad value
/// is the operation's refusal (exit 1), not the command line's.
fn named(values: &[&str], description: &str) -> Value {
    described(string(), &format!("{description} ({})", values.join(", ")))
}

/// `rdm model`'s help line.
const MODEL_ABOUT: &str = "Resolve or inspect the model-tier sizing policy for dispatch steps";

/// `rdm model <verb>`: runs with or without a plan repo, its warnings on
/// stderr so its JSON stays the bare object scripts read.
fn model_command(verb: &str, about: &str) -> CommandHint {
    CommandHint::default()
        .path(&["model", verb])
        .about(about)
        .group_about(MODEL_ABOUT)
        .without_plan_repo()
        .warnings_on_stderr()
}

fn operations() -> Vec<OperationSpec> {
    let mut resolve_properties = json!({
        "step": described(
            string(),
            "Dispatch step: plan, implement, review-find, review-verify, review-consolidate, \
             mechanical, the escalating plan-revise / implement-rework, review-find-cross \
             (the cross-provider finder; unset unless `[models.cross_find]` or a preset names \
             a model), or estimate (rating a phase's difficulty)"
        ),
        "tier": named(
            TIERS,
            "Caller tier hint overriding the step's configured/default tier"
        ),
        "item_tier": named(
            TIERS,
            "The item's tier; review-verify only: raises the refuter to at least the \
             implementer's tier for that item"
        ),
        "host": named(
            HOSTS,
            "Host whose profile table to resolve against; claude by default"
        ),
        "prior_escalations": {
            "type": "integer",
            "minimum": 0,
            "default": 0,
            "description": "Escalating rounds before this one (plan-revise / implement-rework \
                            only)"
        },
        "blocking_finding": described(
            boolean(),
            "This round follows a surviving blocking review finding (escalates one rung)"
        ),
        "verify_failed": described(
            boolean(),
            "This round follows a failed verification gate (escalates one rung; with \
             --blocking-finding the round still counts once)"
        )
    });
    preset_properties(&mut resolve_properties, "resolve");
    let mut show_properties = json!({
        "host": named(HOSTS, "Host whose profile table to show; claude by default")
    });
    preset_properties(&mut show_properties, "show");
    vec![
        OperationSpec {
            name: "model.resolve".to_string(),
            summary: "Resolve a dispatch step to a model and effort".to_string(),
            input: object(&["step"], resolve_properties),
            output: resolved_model_schema(),
            mutates: false,
            hints: positional(&["step"])
                .conflict("preset", "no_preset")
                .command(model_command(
                    "resolve",
                    "Prints the concrete model id (text), or with `--format json` a `{step, \
                     host, preset, tier, model, effort, provider, agent}` profile (the \
                     escalating steps add `escalations`; `agent`, the agent definition to \
                     dispatch through, is claude-host only). An unset review-find-cross prints \
                     nothing (text) or null model/effort/provider and no agent (JSON).",
                )),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "model.show".to_string(),
            summary: "Show the resolved model policy for a host".to_string(),
            input: object(&[], show_properties),
            output: model_policy_schema(),
            mutates: false,
            hints: positional(&[])
                .conflict("preset", "no_preset")
                .command(model_command(
                    "show",
                    "The active preset, the selectable presets, the tier profiles, the review \
                     and plan floors, the escalation cap, and each step's no-hint profile.",
                )),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "model.agents".to_string(),
            summary: "List the model-specific agents the model policy dispatches through"
                .to_string(),
            input: object(&[], json!({})),
            output: json!({
                "type": "object",
                "required": ["agents"],
                "properties": {
                    "agents": array_of(object_with(&["name", "model", "effort"]))
                }
            }),
            mutates: false,
            hints: positional(&[]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "model.step".to_string(),
            summary: "Check a dispatch step name and return its canonical form".to_string(),
            input: object(&["step"], json!({ "step": string() })),
            output: object_with(&["step"]),
            mutates: false,
            hints: positional(&["step"]),
            renders: Vec::new(),
            view: false,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelResolveInput {
    step: String,
    tier: Option<String>,
    item_tier: Option<String>,
    host: Option<String>,
    preset: Option<String>,
    #[serde(default)]
    no_preset: bool,
    #[serde(default)]
    prior_escalations: u32,
    #[serde(default)]
    blocking_finding: bool,
    #[serde(default)]
    verify_failed: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelShowInput {
    host: Option<String>,
    preset: Option<String>,
    #[serde(default)]
    no_preset: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelStepInput {
    step: String,
}

/// The process environment, as the preset selection reads it.
fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// The `[models]` table the `model.*` operations run on, loaded by
/// [`load_strict`] as `rdm model` loads it, with the repo `rdm.toml` read
/// through the host's store and the global config as `global` read it.
///
/// A refused repo file is core's error; a refused global file is an
/// `internal` error naming the file (`models.global-config-unreadable` or
/// `models.global-config-invalid`). Each key in either file's `[models]`
/// table the schema does not know comes back as a `models.unknown-key`
/// warning, for the operation to record once it has succeeded.
fn strict_models(
    store: &impl Store,
    global: GlobalConfigText,
) -> Result<(ModelsConfig, Vec<Warning>), ExtensionError> {
    let path = rdm_core::paths::config_path();
    let repo = if store.exists(&path) {
        Some(store.read(&path).map_err(|e| KIT.core(e.into()))?)
    } else {
        None
    };
    let loaded = load_strict(repo.as_deref(), global).map_err(|err| match err {
        LoadError::Repo(e) => KIT.core(e),
        LoadError::GlobalUnreadable { .. } => {
            KIT.internal("global-config-unreadable", err.to_string())
        }
        LoadError::GlobalInvalid { .. } => KIT.internal("global-config-invalid", err.to_string()),
    })?;
    let warnings = loaded
        .unknown_keys
        .iter()
        .map(|key| KIT.warning("unknown-key", key.to_string()))
        .collect();
    Ok((loaded.models, warnings))
}

/// Records each of `warnings` through the store's host, and returns
/// `output`: what an operation does once it has succeeded.
fn warned(store: &mut HostStore<'_>, warnings: Vec<Warning>, output: Value) -> Value {
    for warning in warnings {
        store.host().warn(warning);
    }
    output
}

/// The preset request the `preset`/`no_preset` inputs make, refusing both
/// at once as the command's flags conflict.
fn preset_request(
    preset: Option<&str>,
    no_preset: bool,
) -> Result<PresetRequest<'_>, ExtensionError> {
    match (preset, no_preset) {
        (Some(_), true) => Err(KIT.invalid_input("`preset` and `no_preset` conflict")),
        (_, true) => Ok(PresetRequest::NoPreset),
        (Some(name), false) => Ok(PresetRequest::Named(name)),
        (None, false) => Ok(PresetRequest::Unspecified),
    }
}

/// Parses a dispatch step, refusing an unknown one as invalid input with
/// the step vocabulary's own message.
fn parse_step(step: &str) -> Result<DispatchStep, ExtensionError> {
    step.parse()
        .map_err(|e: ParseError| KIT.invalid_input(e.to_string()))
}

impl Extension for ModelsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        let built = match request.op {
            "model.resolve" => crate::display::resolve(request.output),
            "model.show" => crate::display::show(request.output),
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
            "model.resolve" => {
                let ModelResolveInput {
                    step,
                    tier,
                    item_tier,
                    host,
                    preset,
                    no_preset,
                    prior_escalations,
                    blocking_finding,
                    verify_failed,
                } = KIT.input(raw)?;
                let request = preset_request(preset.as_deref(), no_preset)?;
                let (models, warnings) = strict_models(&store, (self.global_config)())?;
                let (policy, selected) = select_policy(request, &models, env)
                    .map_err(|e| e.into_extension_error(KIT))?;
                let step = parse_step(&step)?;
                let hint = KIT.parse::<ModelTier>(tier)?;
                let item_tier = KIT.parse::<ModelTier>(item_tier)?;
                let host = KIT.parse::<Host>(host)?.unwrap_or_default();
                let view = resolve_view(
                    &policy,
                    selected.as_ref(),
                    &ResolveRequest {
                        step,
                        hint,
                        host,
                        escalation: Escalation {
                            prior: prior_escalations,
                            blocking_finding,
                            verify_failed,
                        },
                        item_tier,
                    },
                )
                .map_err(|e| e.into_extension_error(KIT))?;
                let mut warnings = warnings;
                if view.model.is_none() {
                    warnings.push(KIT.warning(
                        "step-unset",
                        format!(
                            "{step} is unset — configure a model in [models.cross_find] or a \
                             preset's steps.{step} to turn it on"
                        ),
                    ));
                }
                Ok(warned(&mut store, warnings, KIT.output(view)?))
            }
            "model.show" => {
                let ModelShowInput {
                    host,
                    preset,
                    no_preset,
                } = KIT.input(raw)?;
                let request = preset_request(preset.as_deref(), no_preset)?;
                let (models, warnings) = strict_models(&store, (self.global_config)())?;
                let (policy, selected) = select_policy(request, &models, env)
                    .map_err(|e| e.into_extension_error(KIT))?;
                let host = KIT.parse::<Host>(host)?.unwrap_or_default();
                let output = KIT.output(show_view(
                    &policy,
                    selected.as_ref(),
                    available_presets(&models),
                    host,
                ))?;
                Ok(warned(&mut store, warnings, output))
            }
            "model.agents" => {
                let NoInput {} = KIT.input(raw)?;
                let (models, warnings) = strict_models(&store, (self.global_config)())?;
                let agents: Vec<Value> = model_agents(&models)
                    .map_err(|e| e.into_extension_error(KIT))?
                    .into_iter()
                    .map(|(name, profile)| {
                        json!({
                            "name": name,
                            "model": profile.model,
                            "effort": profile.effort.to_string(),
                        })
                    })
                    .collect();
                let output = KIT.output(json!({ "agents": agents }))?;
                Ok(warned(&mut store, warnings, output))
            }
            "model.step" => {
                let ModelStepInput { step } = KIT.input(raw)?;
                KIT.output(json!({ "step": parse_step(&step)?.to_string() }))
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}
