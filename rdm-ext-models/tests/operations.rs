//! The models extension's operations through the extension host: the
//! manifest it registers, `model.agents` (the agents the policy dispatches
//! through, what agent-config renders) and `model.step` (the dispatch-step
//! check the runs extension calls).

use rdm_core::root::GlobalConfigText;
use rdm_ext_models::ModelsExtension;
use rdm_ext_models::config::ModelsConfig;
use rdm_ext_models::policy::{DispatchStep, model_agents};
use rdm_host::{CallContext, ErrorClass, ExtensionHost, Ports, Warning};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

/// A `[models]` table that reaches non-alias models on the Claude host
/// under no preset and under a configured preset.
const RICH: &str = r#"[models]
preset = "team"

[models.profiles.claude.small]
model = "claude-haiku-4-5"
effort = "low"

[models.presets.team.claude.tiers.medium]
model = "claude-sonnet-4-6"
effort = "high"

[models.cross_find]
model = "openai/gpt-5"
effort = "high"
"#;

/// A global config holding only a `[models]` table, which applies when the
/// repo `rdm.toml` has none.
const GLOBAL: &str = r#"[models.profiles.claude.small]
model = "claude-haiku-4-5"
effort = "low"
"#;

/// No global config file, whatever the machine running the tests has.
fn no_global_config() -> GlobalConfigText {
    GlobalConfigText::Missing
}

/// A global config file whose text is [`GLOBAL`].
fn global_config() -> GlobalConfigText {
    GlobalConfigText::Read {
        path: "config.toml".into(),
        text: GLOBAL.to_string(),
    }
}

/// A global config file that exists but cannot be read.
fn unreadable_global_config() -> GlobalConfigText {
    GlobalConfigText::Unreadable {
        path: "config.toml".into(),
        error: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission denied"),
    }
}

/// A host whose models extension reads the global config through `global`.
fn host_with(global: fn() -> GlobalConfigText) -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(ModelsExtension::with_global_config(global)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn host() -> ExtensionHost<'static> {
    host_with(no_global_config)
}

/// Calls `op` with `input` over a plan repo whose `rdm.toml` is `config`,
/// with the global config `global` reads.
fn call_with(
    global: fn() -> GlobalConfigText,
    config: &str,
    op: &str,
    input: Value,
) -> Result<Value, rdm_host::Error> {
    let mut store = MemoryStore::with_contents(vec![("rdm.toml", config)]);
    let context = CallContext::new(None);
    host_with(global)
        .call(Ports::new(&mut store, &context), op, input)
        .map(|outcome| outcome.output)
}

/// Calls `op` with `input` over a plan repo whose `rdm.toml` is `config`,
/// with no global config.
fn call(config: &str, op: &str, input: Value) -> Result<Value, rdm_host::Error> {
    call_with(no_global_config, config, op, input)
}

/// The `model.agents` output for the `[models]` table `document` holds.
fn agents_of(document: &str) -> Value {
    let models = ModelsConfig::from_document(document).unwrap().unwrap();
    let agents: Vec<Value> = model_agents(&models)
        .unwrap()
        .into_iter()
        .map(|(name, profile)| {
            json!({ "name": name, "model": profile.model, "effort": profile.effort.to_string() })
        })
        .collect();
    assert!(!agents.is_empty());
    json!({ "agents": agents })
}

#[test]
fn the_manifest_registers_exactly_the_model_operations() {
    let host = host();
    let mut ops: Vec<(&str, &str)> = host
        .operations()
        .into_iter()
        .map(|(extension, spec)| (spec.name.as_str(), extension))
        .filter(|(_, extension)| *extension != "kernel")
        .collect();
    ops.sort_unstable();
    assert_eq!(
        ops,
        vec![
            ("model.agents", "models"),
            ("model.resolve", "models"),
            ("model.show", "models"),
            ("model.step", "models"),
        ]
    );
    // `model resolve` and `model show` are commands that run with or
    // without a plan repo, their warnings on stderr, printed through their
    // views; `model.agents` and `model.step` are no command.
    let reserved = ["root", "format", "no-index", "help", "body"];
    for (op, path) in [
        ("model.resolve", ["model", "resolve"]),
        ("model.show", ["model", "show"]),
    ] {
        let (_, spec) = host.operation(op).unwrap();
        let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
        assert_eq!(shape.path, path, "{op}");
        assert_eq!(shape.project, None, "{op}");
        assert!(shape.without_plan_repo && shape.warnings_on_stderr, "{op}");
        assert!(!shape.local, "{op}");
        assert!(spec.view, "{op}");
    }
    for op in ["model.agents", "model.step"] {
        let (_, spec) = host.operation(op).unwrap();
        assert!(spec.hints.command.is_none() && !spec.view, "{op}");
    }
}

#[test]
fn an_unset_step_resolves_to_no_model_and_warns() {
    let mut host = host();
    let mut store = MemoryStore::new();
    let context = CallContext::new(None);
    let outcome = host
        .call(
            Ports::new(&mut store, &context),
            "model.resolve",
            json!({ "step": "review-find-cross" }),
        )
        .unwrap();
    assert_eq!(outcome.output["model"], Value::Null);
    assert_eq!(
        outcome
            .warnings
            .iter()
            .map(|warning| warning.code.as_str())
            .collect::<Vec<_>>(),
        ["models.step-unset"]
    );
    assert!(
        outcome.warnings[0]
            .message
            .contains("review-find-cross is unset"),
        "{:?}",
        outcome.warnings
    );
    // A tier that is no tier is the operation's refusal, not a schema one.
    let err = host
        .call(
            Ports::new(&mut store, &context),
            "model.resolve",
            json!({ "step": "plan", "tier": "bogus" }),
        )
        .unwrap_err();
    assert_eq!(err.class(), ErrorClass::InvalidInput, "{err}");
}

#[test]
fn model_agents_are_the_policys_reachable_agents() {
    assert_eq!(
        call(RICH, "model.agents", json!({})).unwrap(),
        agents_of(RICH)
    );
}

#[test]
fn model_agents_fall_back_to_the_global_models_table() {
    assert_eq!(
        call_with(global_config, "", "model.agents", json!({})).unwrap(),
        agents_of(GLOBAL)
    );
}

#[test]
fn a_repo_models_table_replaces_the_global_one() {
    assert_eq!(
        call_with(global_config, RICH, "model.agents", json!({})).unwrap(),
        agents_of(RICH)
    );
}

#[test]
fn an_unreadable_global_config_is_an_internal_error_naming_the_file() {
    let err = call_with(unreadable_global_config, "", "model.agents", json!({})).unwrap_err();
    let rdm_host::Error::Extension { error, .. } = &err else {
        panic!("expected an extension error, got {err:?}");
    };
    assert_eq!(error.code, "models.global-config-unreadable");
    assert_eq!(error.class, ErrorClass::Internal);
    assert_eq!(
        error.message,
        "failed to read config.toml: permission denied"
    );
}

#[test]
fn model_agents_of_the_default_policy_is_empty() {
    assert_eq!(
        call("", "model.agents", json!({})).unwrap(),
        json!({ "agents": [] })
    );
}

#[test]
fn model_step_canonicalises_every_dispatch_step() {
    for step in DispatchStep::ALL {
        let name = step.to_string();
        assert_eq!(
            call("", "model.step", json!({ "step": name })).unwrap(),
            json!({ "step": name })
        );
    }
}

#[test]
fn model_step_refuses_an_unknown_step_with_the_step_list() {
    let err = call("", "model.step", json!({ "step": "bogus" })).unwrap_err();
    assert_eq!(err.class(), ErrorClass::InvalidInput, "{err}");
    let message = "bogus".parse::<DispatchStep>().unwrap_err().to_string();
    assert!(err.to_string().contains(&message), "{err}");
}

/// A global config file with an unknown `[models]` key.
fn global_config_with_an_unknown_key() -> GlobalConfigText {
    GlobalConfigText::Read {
        path: "config.toml".into(),
        text: "[models]\nlarge = \"opus\"\nlrage = \"opus\"\n".to_string(),
    }
}

#[test]
fn model_show_warns_of_an_unknown_key() {
    let mut store = MemoryStore::with_contents(vec![("rdm.toml", "[models]\nsmal = \"haiku\"\n")]);
    let context = CallContext::new(None);
    let outcome = host_with(global_config_with_an_unknown_key)
        .call(Ports::new(&mut store, &context), "model.show", json!({}))
        .unwrap();
    assert_eq!(
        outcome.warnings,
        vec![
            Warning::new(
                "models.unknown-key",
                "unknown key `models.smal` in rdm.toml is ignored — check its spelling"
            ),
            Warning::new(
                "models.unknown-key",
                "unknown key `models.lrage` in config.toml is ignored — check its spelling"
            ),
        ]
    );
}
