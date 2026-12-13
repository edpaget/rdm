//! The models extension's operations through the extension host: the
//! manifest it registers, `model.agents` (the agents the policy dispatches
//! through, what agent-config renders) and `model.step` (the dispatch-step
//! check the runs extension calls).

use rdm_core::store::MemoryStore;
use rdm_ext_models::ModelsExtension;
use rdm_ext_models::config::ModelsConfig;
use rdm_ext_models::policy::{DispatchStep, model_agents};
use rdm_host::{CallContext, ErrorClass, ExtensionHost, Ports};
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

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(ModelsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// Calls `op` with `input` over a plan repo whose `rdm.toml` is `config`.
fn call(config: &str, op: &str, input: Value) -> Result<Value, rdm_host::Error> {
    let mut store = MemoryStore::with_contents(vec![("rdm.toml", config)]);
    let context = CallContext::new(None);
    host()
        .call(Ports::new(&mut store, &context), op, input)
        .map(|outcome| outcome.output)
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
}

#[test]
fn model_agents_are_the_policys_reachable_agents() {
    let output = call(RICH, "model.agents", json!({})).unwrap();
    let models = ModelsConfig::from_document(RICH).unwrap().unwrap();
    let expected: Vec<Value> = model_agents(&models)
        .unwrap()
        .into_iter()
        .map(|(name, profile)| {
            json!({ "name": name, "model": profile.model, "effort": profile.effort.to_string() })
        })
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(output, json!({ "agents": expected }));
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
