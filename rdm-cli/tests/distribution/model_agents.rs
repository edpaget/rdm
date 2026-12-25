//! The model-specific agent definitions `agent-config claude` emits from the
//! plan repo's `[models]` policy (`--skills` and `--agents`), checked against
//! what `rdm model resolve` reports under the same root: every non-alias
//! (model, effort) pair the policy can resolve to has a definition, and
//! every `agent` name resolve reports names an emitted definition.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rdm_ext_models::policy::is_claude_agent_alias;

use crate::support::{Emit, entries, frontmatter, tree};

/// A `[models]` policy whose steps use two non-alias ids: one through the
/// medium tier profile, one through the frontier profile and a configured
/// preset's `implement` role override.
const TWO_IDS: &str = "[models.profiles.claude.medium]\n\
model = \"openai/gpt-x\"\n\
[models.profiles.claude.frontier]\n\
model = \"google/gemini-y\"\n\
[models.presets.gw.claude.steps.implement]\n\
model = \"google/gemini-y\"\n\
effort = \"low\"\n";

/// Every dispatch step `rdm model resolve` takes.
const STEPS: [&str; 10] = [
    "plan",
    "implement",
    "review-find",
    "review-verify",
    "review-consolidate",
    "mechanical",
    "plan-revise",
    "implement-rework",
    "review-find-cross",
    "estimate",
];

/// The steps that take an escalation count.
const ESCALATING: [&str; 2] = ["plan-revise", "implement-rework"];

const TIERS: [&str; 4] = ["small", "medium", "large", "frontier"];

/// The static definitions `--skills` always ships.
const STATIC_AGENTS: [&str; 6] = [
    "rdm-effort-high.md",
    "rdm-effort-low.md",
    "rdm-effort-max.md",
    "rdm-effort-medium.md",
    "rdm-effort-xhigh.md",
    "rdm-mechanical.md",
];

/// A plan repo root under `emit` holding `rdm.toml` = `toml`.
fn plan_root(emit: &Emit, toml: &str) -> PathBuf {
    let root = emit.path("plan");
    std::fs::create_dir_all(&root).expect("create plan root");
    std::fs::write(root.join("rdm.toml"), toml).expect("write rdm.toml");
    root
}

/// `rdm --root <root> agent-config claude <mode> --out <emit>/<rel>`.
fn emit_agents(emit: &Emit, root: &Path, mode: &str, rel: &str) -> PathBuf {
    let out = emit.path(rel);
    emit.ok(&[
        "--root",
        &root.to_string_lossy(),
        "agent-config",
        "claude",
        mode,
        "--out",
        &out.to_string_lossy(),
    ]);
    out
}

/// Every `(model, effort, agent)` `rdm model resolve --format json` reports
/// under `root`, across every step × tier hint × item tier (review-verify
/// only) × escalation count 0..=9 (escalating steps only), for no preset and
/// for each of the built-in presets and the configured `gw`.
fn resolve_grid(emit: &Emit, root: &Path) -> BTreeSet<(String, String, String)> {
    let root = root.to_string_lossy().into_owned();
    let presets: [&[&str]; 4] = [
        &["--no-preset"],
        &["--preset", "fable"],
        &["--preset", "fable-build"],
        &["--preset", "gw"],
    ];
    let tiers_or_none = || std::iter::once(None).chain(TIERS.map(Some));
    std::thread::scope(|scope| {
        let handles: Vec<_> = presets
            .iter()
            .map(|preset| {
                let root = &root;
                scope.spawn(move || {
                    let mut found = BTreeSet::new();
                    for step in STEPS {
                        let item_tiers: Vec<Option<&str>> = if step == "review-verify" {
                            tiers_or_none().collect()
                        } else {
                            vec![None]
                        };
                        let top = if ESCALATING.contains(&step) { 9 } else { 0 };
                        for hint in tiers_or_none() {
                            for &item in &item_tiers {
                                for prior in 0..=top {
                                    let prior = prior.to_string();
                                    let mut args = vec![
                                        "--root",
                                        root.as_str(),
                                        "model",
                                        "resolve",
                                        step,
                                        "--format",
                                        "json",
                                        "--prior-escalations",
                                        &prior,
                                    ];
                                    args.extend_from_slice(preset);
                                    if let Some(t) = hint {
                                        args.extend(["--tier", t]);
                                    }
                                    if let Some(t) = item {
                                        args.extend(["--item-tier", t]);
                                    }
                                    let out = emit.ok(&args);
                                    let v: serde_json::Value =
                                        serde_json::from_slice(&out.stdout).expect("resolve json");
                                    if v["model"].is_null() {
                                        // An unset review-find-cross.
                                        assert!(v.get("agent").is_none(), "{v}");
                                        continue;
                                    }
                                    let field = |k: &str| {
                                        v[k].as_str()
                                            .unwrap_or_else(|| panic!("{k} missing: {v}"))
                                            .to_owned()
                                    };
                                    found.insert((field("model"), field("effort"), field("agent")));
                                }
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("resolve thread"))
            .collect()
    })
}

/// The body of an agent definition: everything after its closing fence.
fn body(text: &str) -> &str {
    text.split_once("\n---\n").expect("closing fence").1
}

/// The `(model, effort)` of every `rdm-m-*.md` under `agents`, checking each
/// file's `name` is its stem and its body is the effort agents' body.
fn generated_pairs(agents: &Path) -> BTreeSet<(String, String)> {
    let effort_body =
        std::fs::read_to_string(agents.join("rdm-effort-high.md")).expect("read effort agent");
    let mut pairs = BTreeSet::new();
    for def in entries(agents) {
        if !def.starts_with("rdm-m-") {
            continue;
        }
        let text = std::fs::read_to_string(agents.join(&def)).expect("read agent");
        let f = frontmatter(&text).unwrap_or_else(|e| panic!("{def}: {e}"));
        assert_eq!(
            f.get("name").map(String::as_str),
            def.strip_suffix(".md"),
            "{def}: the agent's name is its file stem"
        );
        assert_eq!(body(&text), body(&effort_body), "{def}: body");
        let model: String = serde_json::from_str(&f["model"])
            .unwrap_or_else(|e| panic!("{def}: model is not a quoted string: {e}"));
        pairs.insert((model, f["effort"].clone()));
    }
    pairs
}

#[test]
fn skills_emits_a_definition_for_every_reachable_non_alias_profile() {
    let emit = Emit::new();
    let root = plan_root(&emit, TWO_IDS);
    let out = emit_agents(&emit, &root, "--skills", "cli");
    let generated = generated_pairs(&out.join(".claude/agents"));

    let reachable: BTreeSet<(String, String)> = resolve_grid(&emit, &root)
        .into_iter()
        .filter(|(model, _, _)| !is_claude_agent_alias(model))
        .map(|(model, effort, _)| (model, effort))
        .collect();
    assert_eq!(generated, reachable);

    let pair = |m: &str, e: &str| (m.to_owned(), e.to_owned());
    for anchor in [
        pair("openai/gpt-x", "medium"),
        pair("openai/gpt-x", "high"),
        pair("openai/gpt-x", "xhigh"),
        pair("google/gemini-y", "low"),
    ] {
        assert!(generated.contains(&anchor), "{anchor:?} in {generated:?}");
    }
    assert!(
        generated.iter().all(|(_, effort)| effort != "max"),
        "the default escalation cap is xhigh: {generated:?}"
    );
}

#[test]
fn every_resolved_agent_names_an_emitted_definition() {
    let emit = Emit::new();
    let root = plan_root(&emit, TWO_IDS);
    let out = emit_agents(&emit, &root, "--skills", "cli");
    let emitted: BTreeSet<String> = entries(&out.join(".claude/agents"))
        .into_iter()
        .filter_map(|f| f.strip_suffix(".md").map(str::to_owned))
        .collect();
    let agents: BTreeSet<String> = resolve_grid(&emit, &root)
        .into_iter()
        .map(|(_, _, agent)| agent)
        .collect();
    assert!(agents.iter().any(|a| a.starts_with("rdm-m-")), "{agents:?}");
    assert!(
        agents.iter().any(|a| a.starts_with("rdm-effort-")),
        "{agents:?}"
    );
    let missing: Vec<&String> = agents.difference(&emitted).collect();
    assert!(missing.is_empty(), "no definition emitted for {missing:?}");
}

#[test]
fn default_config_skills_emits_no_model_definitions() {
    let emit = Emit::new();
    let root = plan_root(&emit, "");
    let out = emit_agents(&emit, &root, "--skills", "cli");
    assert_eq!(
        entries(&out.join(".claude/agents")),
        STATIC_AGENTS.iter().map(|s| (*s).to_owned()).collect()
    );
}

#[test]
fn agents_mode_emits_only_the_skills_model_definitions() {
    let emit = Emit::new();
    let root = plan_root(&emit, TWO_IDS);
    let agents_out = emit_agents(&emit, &root, "--agents", "agents-only");
    let skills_out = emit_agents(&emit, &root, "--skills", "cli");

    let only = tree(&agents_out);
    assert!(!only.is_empty(), "--agents emitted nothing");
    for key in only.keys() {
        assert!(
            key.starts_with(".claude/agents/rdm-m-") && key.ends_with(".md"),
            "--agents emitted {key}"
        );
    }
    let from_skills: BTreeMap<String, Vec<u8>> = tree(&skills_out.join(".claude/agents"))
        .into_iter()
        .filter(|(name, _)| name.starts_with("rdm-m-"))
        .map(|(name, bytes)| (format!(".claude/agents/{name}"), bytes))
        .collect();
    assert_eq!(only, from_skills);
}

#[test]
fn agents_mode_rejects_non_claude_and_missing_out() {
    let emit = Emit::new();
    let root = plan_root(&emit, TWO_IDS);
    let root = root.to_string_lossy();
    let out = emit.path("out");
    let pi = emit.rdm(&[
        "--root",
        &root,
        "agent-config",
        "pi",
        "--agents",
        "--out",
        &out.to_string_lossy(),
    ]);
    assert!(!pi.status.success(), "--agents for pi succeeded");
    assert!(!out.exists(), "a rejected --agents wrote {}", out.display());
    let no_out = emit.rdm(&["--root", &root, "agent-config", "claude", "--agents"]);
    assert!(!no_out.status.success(), "--agents without --out succeeded");
}

/// A `[models]` table the strict config loader rejects (a non-string model).
const INVALID_MODELS: &str = "[models.profiles.claude.medium]\nmodel = 42\n";

/// `rdm --root <root> agent-config <args…>`, whatever the status.
fn agent_config(emit: &Emit, root: &Path, args: &[&str]) -> std::process::Output {
    let root = root.to_string_lossy();
    let mut full = vec!["--root", root.as_ref(), "agent-config"];
    full.extend_from_slice(args);
    emit.rdm(&full)
}

#[test]
fn skills_with_invalid_models_config_fails_before_writing_anything() {
    let emit = Emit::new();
    let root = plan_root(&emit, INVALID_MODELS);
    let out = emit.path("cli");
    let run = agent_config(
        &emit,
        &root,
        &["claude", "--skills", "--out", &out.to_string_lossy()],
    );
    assert!(
        !run.status.success(),
        "--skills succeeded under an invalid [models] config"
    );
    let written = tree(&out);
    assert!(
        written.is_empty(),
        "a failed --skills wrote {:?}",
        written.keys().collect::<Vec<_>>()
    );
}

#[test]
fn agents_with_invalid_models_config_fails_before_writing_anything() {
    let emit = Emit::new();
    let root = plan_root(&emit, INVALID_MODELS);
    let out = emit.path("agents-only");
    let run = agent_config(
        &emit,
        &root,
        &["claude", "--agents", "--out", &out.to_string_lossy()],
    );
    assert!(
        !run.status.success(),
        "--agents succeeded under an invalid [models] config"
    );
    let written = tree(&out);
    assert!(
        written.is_empty(),
        "a failed --agents wrote {:?}",
        written.keys().collect::<Vec<_>>()
    );
}

#[test]
fn codex_skills_ignores_an_invalid_models_config() {
    let emit = Emit::new();
    let root = plan_root(&emit, INVALID_MODELS);
    let out = emit.path("codex");
    let run = agent_config(
        &emit,
        &root,
        &["codex", "--skills", "--out", &out.to_string_lossy()],
    );
    assert!(
        run.status.success(),
        "codex --skills failed under an invalid [models] config: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(!tree(&out).is_empty(), "codex --skills wrote nothing");
}

#[test]
fn claude_user_skills_ignores_an_invalid_models_config() {
    let emit = Emit::new();
    let root = plan_root(&emit, INVALID_MODELS);
    let run = agent_config(&emit, &root, &["claude", "--skills", "--user"]);
    assert!(
        run.status.success(),
        "claude --skills --user failed under an invalid [models] config: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let claude = emit.sandbox.home.join(".claude");
    assert!(
        !tree(&claude.join("skills")).is_empty(),
        "--user wrote no skills under the sandboxed home"
    );
    assert!(
        !claude.join("agents").exists(),
        "--user emitted agent definitions"
    );
}

#[test]
fn agents_with_default_config_writes_nothing_and_notes_why() {
    let emit = Emit::new();
    let root = plan_root(&emit, "");
    let out = emit.path("agents-only");
    let run = agent_config(
        &emit,
        &root,
        &["claude", "--agents", "--out", &out.to_string_lossy()],
    );
    assert!(
        run.status.success(),
        "--agents failed under the default config: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let written = tree(&out);
    assert!(
        written.is_empty(),
        "--agents wrote {:?} for an alias-only policy",
        written.keys().collect::<Vec<_>>()
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("no model-specific agent definitions are needed"),
        "no empty-policy note on stderr: {stderr}"
    );
}
