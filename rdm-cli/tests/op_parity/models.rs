//! The models family (`rdm-ext-models`): the model policy.

read_rows! {
    model_show: ["model", "show"] => "model.show" {},
    model_show_preset: ["model", "show", "--preset", "fable-build"]
        => "model.show" { "preset": "fable-build" },
    model_show_codex_host: ["model", "show", "--host", "codex"]
        => "model.show" { "host": "codex" },
    model_show_pi_host: ["model", "show", "--host", "pi"]
        => "model.show" { "host": "pi" },
    model_resolve_plan: ["model", "resolve", "plan"] => "model.resolve" { "step": "plan" },
    model_resolve_tier_hint: ["model", "resolve", "implement", "--tier", "large"]
        => "model.resolve" { "step": "implement", "tier": "large" },
    model_resolve_escalation: [
        "model", "resolve", "plan-revise", "--prior-escalations", "1", "--blocking-finding"
    ] => "model.resolve" {
        "step": "plan-revise", "prior_escalations": 1, "blocking_finding": true
    },
    model_resolve_cross_unset: ["model", "resolve", "review-find-cross"]
        => "model.resolve" { "step": "review-find-cross" },
}

refusal_rows! {
    model_show_preset_and_no_preset: ["model", "show", "--preset", "fable-build", "--no-preset"]
        => "model.show" { "preset": "fable-build", "no_preset": true },
    model_resolve_preset_and_no_preset: [
        "model", "resolve", "plan", "--preset", "fable-build", "--no-preset"
    ] => "model.resolve" { "step": "plan", "preset": "fable-build", "no_preset": true },
}
