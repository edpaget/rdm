use predicates::prelude::*;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::rdm;

fn write_review_floor_override(dir: &TempDir) {
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models]\nreview_floor = \"large\"\n",
    )
    .unwrap();
}

fn resolve_json(dir: &TempDir, args: &[&str]) -> serde_json::Value {
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve"])
        .args(args)
        .args(["--format", "json"])
        .assert()
        .success();
    serde_json::from_slice(&assert.get_output().stdout).unwrap()
}

/// The `agent` core names for a Claude dispatch on `model` at `effort`.
fn agent(model: &str, effort: &str) -> String {
    rdm_ext_models::policy::dispatch_agent_name(&rdm_ext_models::policy::Profile {
        model: model.to_string(),
        effort: effort.parse().unwrap(),
    })
}

#[test]
fn resolve_json_exposes_default_step_tier_and_model() {
    let dir = TempDir::new().unwrap();
    for (step, tier, model, effort) in [
        ("plan", "medium", "opus", "medium"),
        ("implement", "medium", "opus", "medium"),
        ("review-find", "medium", "opus", "medium"),
        ("review-verify", "large", "opus", "high"),
        ("mechanical", "small", "opus", "low"),
        ("review-consolidate", "large", "opus", "high"),
        ("estimate", "small", "opus", "low"),
    ] {
        assert_eq!(
            resolve_json(&dir, &[step]),
            serde_json::json!({
                "step": step, "host": "claude", "preset": null, "tier": tier, "model": model, "provider": model, "effort": effort,
                "agent": format!("rdm-effort-{effort}")
            })
        );
    }
    // The escalating steps also report their escalation count, even at 0.
    for step in ["plan-revise", "implement-rework"] {
        assert_eq!(
            resolve_json(&dir, &[step]),
            serde_json::json!({
                "step": step, "host": "claude", "preset": null, "tier": "medium", "model": "opus", "provider": "opus",
                "effort": "medium", "agent": "rdm-effort-medium", "escalations": 0
            })
        );
    }
}

#[test]
fn resolve_json_implement_rework_reports_escalations() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(
            &dir,
            &["implement-rework", "--tier", "medium", "--blocking-finding"]
        ),
        serde_json::json!({
            "step": "implement-rework", "host": "claude", "preset": null, "tier": "medium",
            "model": "opus", "provider": "opus", "effort": "high", "agent": "rdm-effort-high", "escalations": 1
        })
    );
    assert_eq!(
        resolve_json(
            &dir,
            &[
                "implement-rework",
                "--tier",
                "medium",
                "--prior-escalations",
                "2",
                "--verify-failed",
            ]
        ),
        serde_json::json!({
            "step": "implement-rework", "host": "claude", "preset": null, "tier": "large",
            "model": "opus", "provider": "opus", "effort": "xhigh", "agent": "rdm-effort-xhigh",
            "escalations": 3
        })
    );
    // Text output stays the bare model id.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan-revise", "--blocking-finding"])
        .assert()
        .success()
        .stdout("opus\n");
}

/// `model resolve <step> [extra] --format <format>` stdout under `dir`.
fn resolve_stdout(dir: &TempDir, step: &str, extra: &[&str], format: Option<&str>) -> Vec<u8> {
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", step])
        .args(extra);
    if let Some(f) = format {
        cmd.args(["--format", f]);
    }
    cmd.assert().success().get_output().stdout.clone()
}

const ESCALATED_ROUND: [&str; 3] = ["--prior-escalations", "2", "--blocking-finding"];

/// The resolved-profile fields an escalation could change.
fn profile_fields(v: &serde_json::Value) -> serde_json::Value {
    serde_json::json!([
        v["tier"],
        v["model"],
        v["effort"],
        v["provider"],
        v["agent"]
    ])
}

#[test]
fn escalation_disabled_resolves_the_count_zero_profile() {
    let dir = TempDir::new().unwrap();
    write_config(&dir, "[models.escalation]\nenabled = false\n");
    for step in ["implement-rework", "plan-revise"] {
        let escalated = resolve_json(
            &dir,
            &[step, "--prior-escalations", "2", "--blocking-finding"],
        );
        let zero = resolve_json(&dir, &[step, "--prior-escalations", "0"]);
        assert_eq!(profile_fields(&escalated), profile_fields(&zero), "{step}");
        assert_eq!(escalated["escalations"], 3, "{step}");
        assert_eq!(zero["escalations"], 0, "{step}");
    }
}

#[test]
fn escalation_enabled_by_default_climbs_the_ladder() {
    let dir = TempDir::new().unwrap();
    for step in ["implement-rework", "plan-revise"] {
        let escalated = resolve_json(
            &dir,
            &[step, "--prior-escalations", "2", "--blocking-finding"],
        );
        let zero = resolve_json(&dir, &[step, "--prior-escalations", "0"]);
        assert_eq!(
            (
                &escalated["tier"],
                &escalated["model"],
                &escalated["effort"],
                &escalated["agent"],
                &escalated["escalations"],
            ),
            (
                &serde_json::json!("large"),
                &serde_json::json!("opus"),
                &serde_json::json!("xhigh"),
                &serde_json::json!("rdm-effort-xhigh"),
                &serde_json::json!(3),
            ),
            "{step}"
        );
        assert_ne!(profile_fields(&escalated), profile_fields(&zero), "{step}");
    }
}

/// Text output prints only the model id, so it can show the switch only when
/// the rung a climb reaches binds a different model.
#[test]
fn escalation_switch_shows_in_text_output_when_rungs_differ_in_model() {
    let large_model = "[models.profiles.claude.large]\nmodel = \"big-model\"\n";
    let on = TempDir::new().unwrap();
    write_config(&on, large_model);
    let off = TempDir::new().unwrap();
    write_config(
        &off,
        &format!("{large_model}[models.escalation]\nenabled = false\n"),
    );
    for step in ["implement-rework", "plan-revise"] {
        assert_eq!(
            resolve_stdout(&on, step, &ESCALATED_ROUND, None),
            b"big-model\n",
            "{step}"
        );
        assert_eq!(
            resolve_stdout(&off, step, &ESCALATED_ROUND, None),
            resolve_stdout(&off, step, &["--prior-escalations", "0"], None),
            "{step}"
        );
        assert_eq!(
            resolve_stdout(&off, step, &ESCALATED_ROUND, None),
            b"opus\n",
            "{step}"
        );
    }
}

#[test]
fn show_reports_escalation_enabled() {
    let dir = TempDir::new().unwrap();
    let on = json_of(model_cmd(&dir, None, &["show", "--format", "json"]));
    assert_eq!(on["escalation_enabled"], true);
    model_cmd(&dir, None, &["show"])
        .success()
        .stdout(predicate::str::contains("escalation_enabled: true\n"));
    write_config(&dir, "[models.escalation]\nenabled = false\n");
    let off = json_of(model_cmd(&dir, None, &["show", "--format", "json"]));
    assert_eq!(off["escalation_enabled"], false);
    model_cmd(&dir, None, &["show"])
        .success()
        .stdout(predicate::str::contains("escalation_enabled: false\n"));
}

#[test]
fn resolve_escalation_flags_rejected_on_non_escalating_step() {
    let dir = TempDir::new().unwrap();
    for flags in [
        &["--blocking-finding"][..],
        &["--verify-failed"][..],
        &["--prior-escalations", "1"][..],
    ] {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(["model", "resolve", "plan"])
            .args(flags)
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "step 'plan' does not escalate — only plan-revise and implement-rework take an escalation count",
            ));
    }
}

#[test]
fn resolve_plan_honors_configured_plan_floor() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(&dir, &["plan", "--tier", "small"]),
        serde_json::json!({
            "step": "plan", "host": "claude", "preset": null, "tier": "medium", "model": "opus", "provider": "opus", "effort": "medium",
            "agent": "rdm-effort-medium"
        })
    );
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models]\nplan_floor = \"small\"\n",
    )
    .unwrap();
    assert_eq!(
        resolve_json(&dir, &["plan", "--tier", "small"]),
        serde_json::json!({
            "step": "plan", "host": "claude", "preset": null, "tier": "small", "model": "opus", "provider": "opus", "effort": "low",
            "agent": "rdm-effort-low"
        })
    );
}

#[test]
fn resolve_json_reports_effective_review_floor() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(&dir, &["review-find", "--tier", "small"]),
        serde_json::json!({
            "step": "review-find", "host": "claude", "preset": null, "tier": "medium", "model": "opus", "provider": "opus", "effort": "medium",
            "agent": "rdm-effort-medium"
        })
    );
    write_review_floor_override(&dir);
    assert_eq!(
        resolve_json(&dir, &["review-find", "--tier", "small"]),
        serde_json::json!({
            "step": "review-find", "host": "claude", "preset": null, "tier": "large", "model": "opus", "provider": "opus", "effort": "high",
            "agent": "rdm-effort-high"
        })
    );
}

#[test]
fn resolve_json_honors_configured_step_and_model_with_hint_precedence() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models]\nsmall = \"custom-small\"\nlarge = \"custom-large\"\n[models.steps]\nimplement = \"large\"\n",
    )
    .unwrap();
    assert_eq!(
        resolve_json(&dir, &["implement"]),
        serde_json::json!({
            "step": "implement", "host": "claude", "preset": null, "tier": "large", "model": "custom-large", "provider": "custom-large", "effort": "high",
            "agent": agent("custom-large", "high")
        })
    );
    assert_eq!(
        resolve_json(&dir, &["implement", "--tier", "small"]),
        serde_json::json!({
            "step": "implement", "host": "claude", "preset": null, "tier": "small", "model": "custom-small", "provider": "custom-small", "effort": "low",
            "agent": agent("custom-small", "low")
        })
    );
    // Legacy keys never touch the codex host.
    assert_eq!(
        resolve_json(&dir, &["implement", "--tier", "small", "--host", "codex"]),
        serde_json::json!({
            "step": "implement", "host": "codex", "preset": null, "tier": "small", "model": "gpt-6-sol", "provider": "gpt-6-sol", "effort": "medium"
        })
    );
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "implement"])
        .assert()
        .success()
        .stdout("custom-large\n");
}

#[test]
fn resolve_text_formats_preserve_plain_model_output() {
    let dir = TempDir::new().unwrap();
    for format in ["human", "markdown"] {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(["model", "resolve", "review-find", "--format", format])
            .assert()
            .success()
            .stdout("opus\n");
    }
}

#[test]
fn resolve_review_find_hint_small_prints_opus() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-find", "--tier", "small"])
        .assert()
        .success()
        .stdout("opus\n");
}

#[test]
fn resolve_review_find_hint_large_prints_opus() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-find", "--tier", "large"])
        .assert()
        .success()
        .stdout("opus\n");
}

#[test]
fn resolve_mechanical_no_hint_prints_opus() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "mechanical"])
        .assert()
        .success()
        .stdout("opus\n");
}

#[test]
fn resolve_review_verify_no_hint_prints_opus() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-verify"])
        .assert()
        .success()
        .stdout("opus\n");
}

#[test]
fn resolve_honors_repo_review_floor_override() {
    let dir = TempDir::new().unwrap();
    write_review_floor_override(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-find"])
        .assert()
        .success()
        .stdout("opus\n");
}

#[test]
fn resolve_invalid_step_errors_once() {
    let dir = TempDir::new().unwrap();
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "bogus-step"])
        .assert()
        .failure();
    let output = assert.get_output();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("invalid dispatch step: 'bogus-step'"),
        "stderr should mention the invalid step, got: {stderr}"
    );
    let occurrences = stderr.matches("invalid dispatch step").count();
    assert_eq!(
        occurrences, 1,
        "error message should not be doubled, got: {stderr}"
    );
}

#[test]
fn resolve_invalid_tier_errors_once() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan", "--tier", "bogus-tier"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid model tier: 'bogus-tier'"));
}

#[test]
fn resolve_both_invalid_reports_step_error_only() {
    // `step` is parsed before `tier`, so when both are invalid the step error
    // is the one surfaced.
    let dir = TempDir::new().unwrap();
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "bogus-step", "--tier", "bogus-tier"])
        .assert()
        .failure();
    let output = assert.get_output();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("invalid dispatch step: 'bogus-step'"),
        "step error should win when both step and tier are invalid, got: {stderr}"
    );
    assert!(
        !stderr.contains("invalid model tier"),
        "tier is never parsed once step fails, got: {stderr}"
    );
}

#[test]
fn resolve_step_is_case_sensitive() {
    // Dispatch-step tokens are matched exactly; a capitalized variant is rejected.
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "Review-Find"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "invalid dispatch step: 'Review-Find'",
        ));
}

#[test]
fn show_human_lists_bindings_floor_and_steps() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "show"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("host: claude")
                .and(predicate::str::contains("small: opus @ low"))
                .and(predicate::str::contains("medium: opus @ medium"))
                .and(predicate::str::contains("large: opus @ high"))
                .and(predicate::str::contains("frontier: opus @ xhigh"))
                .and(predicate::str::contains("review_floor: medium"))
                .and(predicate::str::contains("plan_floor: medium"))
                .and(predicate::str::contains("escalation_cap: xhigh"))
                .and(predicate::str::is_match(r"(?m)^plan-revise +opus +medium$").unwrap())
                .and(predicate::str::is_match(r"(?m)^implement-rework +opus +medium$").unwrap())
                .and(predicate::str::is_match(r"(?m)^plan +opus +medium$").unwrap())
                .and(predicate::str::is_match(r"(?m)^review-verify +opus +high$").unwrap())
                .and(predicate::str::is_match(r"(?m)^mechanical +opus +low$").unwrap())
                .and(predicate::str::is_match(r"(?m)^review-consolidate +opus +high$").unwrap())
                .and(predicate::str::is_match(r"(?m)^estimate +opus +low$").unwrap())
                .and(predicate::str::is_match(r"(?m)^review-find-cross +unset *$").unwrap()),
        );
}

#[test]
fn show_json_is_structured() {
    let dir = TempDir::new().unwrap();
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "show", "--format", "json"])
        .assert()
        .success();
    let output = assert.get_output();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(value["host"], "claude");
    assert_eq!(value["small"], "opus");
    assert_eq!(value["medium"], "opus");
    assert_eq!(value["large"], "opus");
    assert_eq!(value["frontier"], "opus");
    assert_eq!(value["review_floor"], "medium");
    assert_eq!(value["plan_floor"], "medium");
    assert_eq!(value["escalation_cap"], "xhigh");
    assert_eq!(
        value["profiles"],
        serde_json::json!({
            "small": {"model": "opus", "effort": "low"},
            "medium": {"model": "opus", "effort": "medium"},
            "large": {"model": "opus", "effort": "high"},
            "frontier": {"model": "opus", "effort": "xhigh"},
        })
    );
    let steps = value["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 10);
    for s in steps.iter().filter(|s| s["step"] != "review-find-cross") {
        assert_eq!(s["provider"], s["model"], "{s}");
    }
    assert_eq!(
        steps[8],
        serde_json::json!({
            "step": "review-find-cross", "tier": "medium", "model": null, "effort": null,
            "provider": null
        })
    );
    for step in ["plan-revise", "implement-rework"] {
        let s = steps.iter().find(|s| s["step"] == step).unwrap();
        assert_eq!(
            (&s["tier"], &s["model"], &s["effort"]),
            (
                &serde_json::json!("medium"),
                &serde_json::json!("opus"),
                &serde_json::json!("medium")
            )
        );
    }
    assert_eq!(
        steps[9],
        serde_json::json!({
            "step": "estimate", "tier": "small", "model": "opus", "effort": "low",
            "provider": "opus"
        })
    );
    let review_verify = steps.iter().find(|s| s["step"] == "review-verify").unwrap();
    assert_eq!(review_verify["model"], "opus");
    assert_eq!(review_verify["tier"], "large");
    assert_eq!(review_verify["effort"], "high");
    let review_consolidate = steps
        .iter()
        .find(|s| s["step"] == "review-consolidate")
        .unwrap();
    assert_eq!(review_consolidate["model"], "opus");
    assert_eq!(review_consolidate["tier"], "large");
    assert_eq!(review_consolidate["effort"], "high");
}

#[test]
fn show_json_codex_host() {
    let dir = TempDir::new().unwrap();
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "show", "--host", "codex", "--format", "json"])
        .assert()
        .success();
    let value: serde_json::Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(value["host"], "codex");
    assert_eq!(value["small"], "gpt-6-sol");
    assert_eq!(value["large"], "gpt-6-astra");
    assert_eq!(
        value["profiles"]["frontier"],
        serde_json::json!({"model": "gpt-6-astra", "effort": "xhigh"})
    );
}

fn valid_efforts(host: &str) -> &'static [&'static str] {
    match host {
        "claude" => &["low", "medium", "high", "xhigh", "max"],
        "codex" => &["low", "medium", "high", "xhigh"],
        "pi" => &["low", "medium", "high", "xhigh", "max"],
        other => panic!("unknown host {other}"),
    }
}

#[test]
fn resolve_json_covers_every_step_and_tier() {
    let dir = TempDir::new().unwrap();
    for host in ["claude", "codex", "pi"] {
        for step in [
            "plan",
            "implement",
            "review-find",
            "review-verify",
            "review-consolidate",
            "mechanical",
            "plan-revise",
            "implement-rework",
            "estimate",
        ] {
            for tier in [
                None,
                Some("small"),
                Some("medium"),
                Some("large"),
                Some("frontier"),
            ] {
                let mut args = vec![step, "--host", host];
                if let Some(t) = tier {
                    args.extend(["--tier", t]);
                }
                let v = resolve_json(&dir, &args);
                assert_eq!(v["step"], step);
                assert_eq!(v["host"], host);
                assert!(v["model"].as_str().is_some_and(|m| !m.is_empty()), "{v}");
                // No `[models.providers]` map: the provider is the model id.
                assert_eq!(v["provider"], v["model"], "{v}");
                assert!(v["tier"].is_string(), "{v}");
                let effort = v["effort"].as_str().expect("effort present");
                assert!(
                    valid_efforts(host).contains(&effort),
                    "{host} {step} {tier:?}: effort {effort} not valid"
                );
                if tier.is_none() {
                    assert_ne!(v["tier"], "frontier", "no default reaches frontier: {v}");
                }
            }
        }
    }
}

#[test]
fn resolve_json_frontier_hint_resolves_frontier_profile() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(&dir, &["implement", "--tier", "frontier"]),
        serde_json::json!({
            "step": "implement", "host": "claude", "preset": null, "tier": "frontier", "model": "opus", "provider": "opus", "effort": "xhigh",
            "agent": "rdm-effort-xhigh"
        })
    );
    assert_eq!(
        resolve_json(
            &dir,
            &["implement", "--tier", "frontier", "--host", "codex"]
        ),
        serde_json::json!({
            "step": "implement", "host": "codex", "preset": null, "tier": "frontier", "model": "gpt-6-astra", "provider": "gpt-6-astra", "effort": "xhigh"
        })
    );
}

#[test]
fn resolve_text_output_is_bare_model_id() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan"])
        .assert()
        .success()
        .stdout("opus\n");
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-verify", "--host", "codex"])
        .assert()
        .success()
        .stdout("gpt-6-astra\n");
}

#[test]
fn resolve_invalid_host_errors() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan", "--host", "gemini"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "invalid host: 'gemini' (expected claude, codex or pi)",
        ));
}

#[test]
fn resolve_rejects_invalid_effort_config() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models.profiles.claude.small]\neffort = \"ultra\"\n",
    )
    .unwrap();
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan"])
        .assert()
        .failure();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(stderr.contains("ultra"), "{stderr}");
    for valid in ["low", "medium", "high", "xhigh", "max"] {
        assert!(stderr.contains(&format!("`{valid}`")), "{stderr}");
    }
}

#[test]
fn resolve_rejects_invalid_effort_in_global_config() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    std::fs::create_dir_all(xdg.path().join("rdm")).unwrap();
    std::fs::write(
        xdg.path().join("rdm").join("config.toml"),
        "[models.profiles.codex.large]\neffort = \"max\"\n",
    )
    .unwrap();
    rdm()
        .env("XDG_CONFIG_HOME", xdg.path())
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan", "--host", "codex"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("gpt").not())
        .stderr(
            predicate::str::contains("models.profiles.codex.large.effort")
                .and(predicate::str::contains("low, medium, high, xhigh")),
        );
}

#[test]
fn resolve_rejects_codex_max_effort_config() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models.profiles.codex.large]\neffort = \"max\"\n",
    )
    .unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "plan", "--host", "codex"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("models.profiles.codex.large.effort")
                .and(predicate::str::contains("low, medium, high, xhigh")),
        );
}

#[test]
fn resolve_for_pi_reads_its_profile_else_the_default() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(&dir, &["review-verify", "--host", "pi"]),
        serde_json::json!({
            "step": "review-verify", "host": "pi", "preset": null, "tier": "large", "model": "acp/claude/opus", "provider": "acp/claude/opus", "effort": "high"
        })
    );
    // The legacy `medium` key holds a Claude name, so it does not reach pi.
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models]\nmedium = \"sonnet\"\n[models.profiles.pi.large]\nmodel = \"openai/gpt-x\"\neffort = \"max\"\n",
    )
    .unwrap();
    assert_eq!(
        resolve_json(&dir, &["review-verify", "--host", "pi"]),
        serde_json::json!({
            "step": "review-verify", "host": "pi", "preset": null, "tier": "large", "model": "openai/gpt-x", "provider": "openai/gpt-x", "effort": "max"
        })
    );
    assert_eq!(
        resolve_json(&dir, &["implement", "--host", "pi"]),
        serde_json::json!({
            "step": "implement", "host": "pi", "preset": null, "tier": "medium", "model": "acp/claude/opus", "provider": "acp/claude/opus", "effort": "medium"
        })
    );
}

#[test]
fn an_effort_pi_does_not_have_is_refused() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models.profiles.pi.large]\neffort = \"minimal\"\n",
    )
    .unwrap();
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-verify", "--host", "pi"])
        .assert()
        .failure()
        .stdout("");
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(stderr.contains("effort = \"minimal\""), "{stderr}");
    for valid in ["low", "medium", "high", "xhigh", "max"] {
        assert!(stderr.contains(&format!("`{valid}`")), "{stderr}");
    }
}

#[test]
fn resolve_honors_configured_profile() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("rdm.toml"),
        "[models.profiles.codex.medium]\nmodel = \"gpt-6-astra\"\neffort = \"low\"\n[models.profiles.claude.large]\neffort = \"max\"\n",
    )
    .unwrap();
    assert_eq!(
        resolve_json(&dir, &["implement", "--host", "codex"]),
        serde_json::json!({
            "step": "implement", "host": "codex", "preset": null, "tier": "medium", "model": "gpt-6-astra", "provider": "gpt-6-astra", "effort": "low"
        })
    );
    assert_eq!(
        resolve_json(&dir, &["review-verify"]),
        serde_json::json!({
            "step": "review-verify", "host": "claude", "preset": null, "tier": "large", "model": "opus", "provider": "opus", "effort": "max",
            "agent": "rdm-effort-max"
        })
    );
}

#[test]
fn resolve_review_find_cross_unset_by_default() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(&dir, &["review-find-cross"]),
        serde_json::json!({
            "step": "review-find-cross", "host": "claude", "preset": null, "tier": "medium",
            "model": null, "effort": null, "provider": null
        })
    );
    // Text output: nothing on stdout, a note on stderr, exit 0.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-find-cross"])
        .assert()
        .success()
        .stdout("")
        .stderr(predicate::str::contains("[models.cross_find]"));
}

#[test]
fn resolve_review_find_cross_uses_cross_find_table() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models.cross_find]\nmodel = \"openai/gpt-x\"\neffort = \"high\"\n\
         [models.steps]\nreview-find = \"large\"\n\
         [models.providers]\n\"openai/\" = \"openai\"\n",
    );
    assert_eq!(
        resolve_json(&dir, &["review-find-cross"]),
        serde_json::json!({
            "step": "review-find-cross", "host": "claude", "preset": null, "tier": "large",
            "model": "openai/gpt-x", "effort": "high", "provider": "openai",
            "agent": agent("openai/gpt-x", "high")
        })
    );
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-find-cross"])
        .assert()
        .success()
        .stdout("openai/gpt-x\n");
}

#[test]
fn resolve_json_reports_provider_from_prefix_map() {
    let dir = TempDir::new().unwrap();
    write_config(&dir, "[models.providers]\n\"op\" = \"anthropic\"\n");
    let v = resolve_json(&dir, &["implement"]);
    assert_eq!(v["model"], "opus");
    assert_eq!(v["provider"], "anthropic");
    // An unmapped id reports the full model id.
    let v = resolve_json(&dir, &["implement", "--host", "codex"]);
    assert_eq!(v["model"], "gpt-6-sol");
    assert_eq!(v["provider"], "gpt-6-sol");
}

#[test]
fn resolve_review_verify_item_tier_clamps_to_implementer() {
    let dir = TempDir::new().unwrap();
    let v = resolve_json(&dir, &["review-verify", "--item-tier", "frontier"]);
    assert_eq!(
        (&v["tier"], &v["effort"]),
        (&"frontier".into(), &"xhigh".into())
    );
    write_config(
        &dir,
        "[models]\nreview_floor = \"small\"\n[models.steps]\nreview-verify = \"small\"\n",
    );
    assert_eq!(resolve_json(&dir, &["review-verify"])["tier"], "small");
    assert_eq!(
        resolve_json(&dir, &["review-verify", "--item-tier", "large"])["tier"],
        "large"
    );
}

#[test]
fn resolve_item_tier_rejected_on_other_steps() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "implement", "--item-tier", "large"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "--item-tier applies only to review-verify, not 'implement'",
        ));
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "resolve", "review-verify", "--item-tier", "huge"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("huge"));
}

#[test]
fn show_takes_the_table_format() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "show", "--format", "table"])
        .assert()
        .success()
        .stdout(predicate::str::contains("escalation_cap"));
}

#[test]
fn show_json_reflects_repo_override() {
    let dir = TempDir::new().unwrap();
    write_review_floor_override(&dir);
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["model", "show", "--format", "json"])
        .assert()
        .success();
    let output = assert.get_output();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(value["review_floor"], "large");
    let steps = value["steps"].as_array().unwrap();
    let review_find = steps.iter().find(|s| s["step"] == "review-find").unwrap();
    assert_eq!(review_find["model"], "opus");
}

// ---- Preset selection (flag, env var, config key, --no-preset) ----

fn write_config(dir: &TempDir, toml: &str) {
    std::fs::write(dir.path().join("rdm.toml"), toml).unwrap();
}

/// Runs `rdm model <args>` in `dir` with `RDM_MODEL_PRESET` set to `env`
/// (unset when `None`).
fn model_cmd(dir: &TempDir, env: Option<&str>, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = rdm();
    if let Some(v) = env {
        cmd.env("RDM_MODEL_PRESET", v);
    }
    cmd.arg("--root")
        .arg(dir.path())
        .arg("model")
        .args(args)
        .assert()
}

fn json_of(assert: assert_cmd::assert::Assert) -> serde_json::Value {
    let assert = assert.success();
    serde_json::from_slice(&assert.get_output().stdout).unwrap()
}

fn step_model(show: &serde_json::Value, step: &str) -> String {
    show["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == step)
        .unwrap()["model"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn preset_flag_selects_preset_and_absence_keeps_configured_model() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models.profiles.claude.medium]\nmodel = \"custom-medium\"\n",
    );
    model_cmd(&dir, None, &["resolve", "implement", "--preset", "fable"])
        .success()
        .stdout("fable\n");
    model_cmd(&dir, None, &["resolve", "implement"])
        .success()
        .stdout("custom-medium\n");
}

#[test]
fn a_presets_pi_side_applies_to_pi_only() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models.presets.mine.pi.tiers.medium]\nmodel = \"acp/x/medium\"\neffort = \"low\"\n\
         [models.presets.mine.pi.steps.plan]\nmodel = \"acp/x/plan\"\n",
    );
    let profile = |step: &str, args: &[&str]| {
        let resolved = resolve_json(&dir, &[&[step], args].concat());
        ["model", "effort"].map(|field| resolved[field].as_str().unwrap().to_owned())
    };
    let on_pi = ["--host", "pi", "--preset", "mine"];
    assert_eq!(profile("implement", &on_pi), ["acp/x/medium", "low"]);
    assert_eq!(profile("plan", &on_pi), ["acp/x/plan", "low"]);
    for step in ["implement", "plan"] {
        let default = profile(step, &["--host", "pi"]);
        assert_eq!(default, ["acp/claude/opus", "medium"]);
        let claude = profile(step, &["--host", "claude", "--preset", "mine"]);
        assert_eq!(claude, ["opus", "medium"]);
    }
}

#[test]
fn preset_env_var_selects_preset_and_blank_falls_through_to_config() {
    let dir = TempDir::new().unwrap();
    model_cmd(&dir, Some("fable"), &["resolve", "implement"])
        .success()
        .stdout("fable\n");

    write_config(
        &dir,
        "[models]\npreset = \"fable-build\"\n[models.profiles.claude.large]\nmodel = \"custom-large\"\n",
    );
    // Blank env counts as unset: config's fable-build applies.
    model_cmd(&dir, Some("  "), &["resolve", "implement"])
        .success()
        .stdout("fable\n");
    model_cmd(&dir, Some("  "), &["resolve", "review-verify"])
        .success()
        .stdout("custom-large\n");
}

#[test]
fn preset_config_key_selects_preset() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models]\npreset = \"fable-build\"\n[models.profiles.claude.large]\nmodel = \"custom-large\"\n",
    );
    model_cmd(&dir, None, &["resolve", "implement"])
        .success()
        .stdout("fable\n");
    model_cmd(&dir, None, &["resolve", "review-verify"])
        .success()
        .stdout("custom-large\n");
}

#[test]
fn preset_flag_beats_env_beats_config() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models]\npreset = \"c\"\n\
         [models.presets.a.claude.steps.implement]\nmodel = \"model-a\"\n\
         [models.presets.b.claude.steps.implement]\nmodel = \"model-b\"\n\
         [models.presets.c.claude.steps.implement]\nmodel = \"model-c\"\n",
    );
    model_cmd(&dir, Some("b"), &["resolve", "implement", "--preset", "a"])
        .success()
        .stdout("model-a\n");
    model_cmd(&dir, Some("b"), &["resolve", "implement"])
        .success()
        .stdout("model-b\n");
    model_cmd(&dir, None, &["resolve", "implement"])
        .success()
        .stdout("model-c\n");
}

#[test]
fn preset_json_reports_active_preset_or_null() {
    let dir = TempDir::new().unwrap();
    let v = json_of(model_cmd(
        &dir,
        None,
        &[
            "resolve",
            "implement",
            "--preset",
            "fable",
            "--format",
            "json",
        ],
    ));
    assert_eq!(v["preset"], "fable");
    assert_eq!(v["model"], "fable");
    let v = json_of(model_cmd(
        &dir,
        None,
        &["resolve", "implement", "--format", "json"],
    ));
    assert_eq!(v["preset"], serde_json::Value::Null);

    let show = json_of(model_cmd(
        &dir,
        None,
        &["show", "--preset", "fable-build", "--format", "json"],
    ));
    assert_eq!(show["preset"], "fable-build");
    assert_eq!(step_model(&show, "implement"), "fable");
    assert_eq!(step_model(&show, "review-verify"), "opus");
    let show = json_of(model_cmd(&dir, None, &["show", "--format", "json"]));
    assert_eq!(show["preset"], serde_json::Value::Null);
    assert_eq!(step_model(&show, "implement"), "opus");
}

#[test]
fn show_lists_every_selectable_preset() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models.presets.mine.claude.steps.plan]\nmodel = \"x\"\n",
    );
    let show = json_of(model_cmd(&dir, None, &["show", "--format", "json"]));
    assert_eq!(
        show["presets"],
        serde_json::json!(["fable", "fable-build", "mine"])
    );
    model_cmd(&dir, None, &["show"]).success().stdout(
        predicate::str::contains("presets: fable, fable-build, mine\n")
            .and(predicate::str::contains("preset: none\n")),
    );
    model_cmd(&dir, Some("mine"), &["show"])
        .success()
        .stdout(predicate::str::contains("preset: mine (from env)\n"));
    // The list does not depend on the selection.
    let show = json_of(model_cmd(
        &dir,
        None,
        &["show", "--no-preset", "--format", "json"],
    ));
    assert_eq!(
        show["presets"],
        serde_json::json!(["fable", "fable-build", "mine"])
    );
}

#[test]
fn unknown_preset_from_each_source_names_source_and_available_presets() {
    let flag_dir = TempDir::new().unwrap();
    let env_dir = TempDir::new().unwrap();
    let config_dir = TempDir::new().unwrap();
    write_config(&config_dir, "[models]\npreset = \"nope\"\n");
    for (dir, env, args, source) in [
        (
            &flag_dir,
            None,
            &["resolve", "implement", "--preset", "nope"][..],
            "--preset flag",
        ),
        (
            &env_dir,
            Some("nope"),
            &["resolve", "implement"][..],
            "RDM_MODEL_PRESET environment variable",
        ),
        (
            &config_dir,
            None,
            &["resolve", "implement"][..],
            "[models] preset config key",
        ),
    ] {
        let assert = model_cmd(dir, env, args).failure();
        let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
        assert!(stderr.contains("'nope'"), "{source}: {stderr}");
        assert!(stderr.contains(source), "{source}: {stderr}");
        assert!(stderr.contains("fable, fable-build"), "{source}: {stderr}");
        assert!(assert.get_output().stdout.is_empty(), "{source}");
    }
    // A bad config key is never consulted when the flag names a preset.
    model_cmd(
        &config_dir,
        None,
        &["resolve", "implement", "--preset", "fable"],
    )
    .success()
    .stdout("fable\n");
}

#[test]
fn no_preset_overrides_env_and_config() {
    let dir = TempDir::new().unwrap();
    write_config(
        &dir,
        "[models]\npreset = \"fable\"\n[models.profiles.claude.medium]\nmodel = \"custom-medium\"\n",
    );
    // Without --no-preset both layers would pick fable.
    model_cmd(&dir, Some("fable"), &["resolve", "implement"])
        .success()
        .stdout("fable\n");
    model_cmd(
        &dir,
        Some("fable"),
        &["resolve", "implement", "--no-preset"],
    )
    .success()
    .stdout("custom-medium\n");
    let v = json_of(model_cmd(
        &dir,
        Some("fable"),
        &["resolve", "implement", "--no-preset", "--format", "json"],
    ));
    assert_eq!(v["preset"], serde_json::Value::Null);
    assert_eq!(v["model"], "custom-medium");
    let show = json_of(model_cmd(
        &dir,
        Some("fable"),
        &["show", "--no-preset", "--format", "json"],
    ));
    assert_eq!(show["preset"], serde_json::Value::Null);
    assert_eq!(step_model(&show, "implement"), "custom-medium");
    model_cmd(
        &dir,
        None,
        &["resolve", "implement", "--preset", "fable", "--no-preset"],
    )
    .failure()
    .stderr(predicate::str::contains("cannot be used with"));
}

// ---- The `agent` field: the definition a Claude dispatch goes through ----

#[test]
fn resolve_json_reports_generated_agent_for_non_alias_model() {
    // Route 1: the tier profile carries the gateway id.
    let by_profile = TempDir::new().unwrap();
    write_config(
        &by_profile,
        "[models.profiles.claude.medium]\nmodel = \"openai/gpt-x\"\n",
    );
    let v = resolve_json(&by_profile, &["implement"]);
    assert_eq!(
        (v["model"].as_str(), v["effort"].as_str()),
        (Some("openai/gpt-x"), Some("medium"))
    );
    let name = v["agent"].as_str().unwrap().to_string();
    assert!(!name.starts_with("rdm-effort-"), "{name}");
    assert_eq!(name, agent("openai/gpt-x", "medium"));

    // Route 2: a configured preset's role override reaches the same
    // (model, effort); the name is the same.
    let by_preset = TempDir::new().unwrap();
    write_config(
        &by_preset,
        "[models.presets.gw.claude.steps.implement]\nmodel = \"openai/gpt-x\"\n",
    );
    let v = resolve_json(&by_preset, &["implement", "--preset", "gw"]);
    assert_eq!(
        (v["model"].as_str(), v["effort"].as_str()),
        (Some("openai/gpt-x"), Some("medium"))
    );
    assert_eq!(v["agent"].as_str(), Some(name.as_str()));

    // Only the effort differs: a different name.
    let other_effort = TempDir::new().unwrap();
    write_config(
        &other_effort,
        "[models.profiles.claude.medium]\nmodel = \"openai/gpt-x\"\neffort = \"high\"\n",
    );
    let v = resolve_json(&other_effort, &["implement"]);
    assert_eq!(v["effort"], "high");
    let high = v["agent"].as_str().unwrap();
    assert_ne!(high, name);
    assert_eq!(high, agent("openai/gpt-x", "high"));
}

#[test]
fn resolve_json_reports_effort_agent_for_alias_model() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        resolve_json(&dir, &["implement"])["agent"],
        "rdm-effort-medium"
    );
    assert_eq!(
        resolve_json(&dir, &["implement", "--tier", "large"])["agent"],
        "rdm-effort-high"
    );
}

#[test]
fn resolve_json_reports_agent_on_the_claude_host_only() {
    let dir = TempDir::new().unwrap();
    for host in ["codex", "pi"] {
        let v = resolve_json(&dir, &["implement", "--host", host]);
        assert!(v.get("agent").is_none(), "{v}");
    }
}
