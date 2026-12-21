//! The models extension's views: what `rdm model resolve` and `rdm model
//! show` print with `--format human`, `table` and `markdown`, through the
//! shared rendering framework, decoded from the JSON the operations return
//! ([`crate::json`]).

use rdm_host::View;
use serde::Deserialize;
use serde_json::Value;

/// `model.resolve`, as far as its view reads it.
#[derive(Deserialize)]
struct Resolved {
    model: Option<String>,
}

/// `model.resolve`: the bare model id, which `model=$(rdm model resolve …)`
/// captures, or nothing at all for an unset step.
///
/// # Errors
///
/// The decode error, when `output` is not a resolved step.
pub fn resolve(output: &Value) -> Result<View, serde_json::Error> {
    let resolved: Resolved = serde_json::from_value(output.clone())?;
    Ok(match resolved.model {
        Some(model) => View::new().paragraph(model),
        None => View::new(),
    })
}

/// A tier profile.
#[derive(Deserialize)]
struct Profile {
    model: String,
    effort: String,
}

/// The four tiers' profiles.
#[derive(Deserialize)]
struct Profiles {
    small: Profile,
    medium: Profile,
    large: Profile,
    frontier: Profile,
}

/// One dispatch step.
#[derive(Deserialize)]
struct Step {
    step: String,
    model: Option<String>,
    effort: Option<String>,
}

/// `model.show`, as far as its view reads it.
#[derive(Deserialize)]
struct Policy {
    host: String,
    preset: Option<String>,
    preset_source: Option<String>,
    presets: Vec<String>,
    review_floor: String,
    plan_floor: String,
    escalation_cap: String,
    escalation_enabled: bool,
    profiles: Profiles,
    steps: Vec<Step>,
}

/// `model.show`: the active preset and where it came from, the selectable
/// presets, the host, the four tiers' profiles, the floors and the cap,
/// then each step's profile.
///
/// # Errors
///
/// The decode error, when `output` is not a policy.
pub fn show(output: &Value) -> Result<View, serde_json::Error> {
    let policy: Policy = serde_json::from_value(output.clone())?;
    let preset = match (policy.preset, policy.preset_source) {
        (Some(name), Some(source)) => format!("{name} (from {source})"),
        (Some(name), None) => name,
        (None, _) => "none".to_string(),
    };
    let profile = |profile: &Profile| format!("{} @ {}", profile.model, profile.effort);
    let p = &policy.profiles;
    let fields = vec![
        ("preset", preset),
        ("presets", policy.presets.join(", ")),
        ("host", policy.host),
        ("small", profile(&p.small)),
        ("medium", profile(&p.medium)),
        ("large", profile(&p.large)),
        ("frontier", profile(&p.frontier)),
        ("review_floor", policy.review_floor),
        ("plan_floor", policy.plan_floor),
        ("escalation_cap", policy.escalation_cap),
        ("escalation_enabled", policy.escalation_enabled.to_string()),
    ];
    let rows = policy
        .steps
        .into_iter()
        .map(|step| match (step.model, step.effort) {
            (Some(model), Some(effort)) => vec![step.step, model, effort],
            _ => vec![step.step, "unset".to_string(), String::new()],
        })
        .collect();
    Ok(View::new().fields(fields).table(
        ["Step", "Model", "Effort"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        rows,
        Some("No steps.".to_string()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::NoSpell;
    use serde_json::json;

    #[test]
    fn a_resolved_step_is_its_bare_model_and_an_unset_one_nothing() {
        assert_eq!(
            resolve(&json!({ "model": "opus" })).unwrap().text(&NoSpell),
            "opus\n"
        );
        let unset = resolve(&json!({ "model": null })).unwrap();
        assert_eq!(unset.text(&NoSpell), "");
        assert!(resolve(&json!([])).is_err());
    }

    #[test]
    fn a_policy_shows_its_preset_tiers_and_steps() {
        let profile = json!({ "model": "opus", "effort": "low" });
        let policy = json!({
            "host": "claude",
            "preset": "fable",
            "preset_source": "flag",
            "presets": ["fable", "fable-build"],
            "review_floor": "medium",
            "plan_floor": "large",
            "escalation_cap": "frontier",
            "escalation_enabled": true,
            "profiles": {
                "small": profile, "medium": profile, "large": profile, "frontier": profile
            },
            "steps": [
                { "step": "plan", "model": "opus", "effort": "high" },
                { "step": "review-find-cross", "model": null, "effort": null }
            ]
        });
        let text = show(&policy).unwrap().text(&NoSpell);
        assert!(text.contains("fable (from flag)"), "{text}");
        assert!(text.contains("opus @ low"), "{text}");
        assert!(text.contains("review-find-cross  unset"), "{text}");
        assert!(text.contains("escalation_enabled: true"), "{text}");
        let mut none = policy.clone();
        none["preset"] = Value::Null;
        none.as_object_mut().unwrap().remove("preset_source");
        assert!(
            show(&none).unwrap().text(&NoSpell).contains("none"),
            "no preset"
        );
    }
}
