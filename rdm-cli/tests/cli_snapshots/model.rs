//! `rdm model show` and `rdm model resolve`, and the other surfaces that
//! read or carry the `[models]` policy: `rdm agent-config claude --agents`
//! and `--skills`, `rdm op call model.*`, and `rdm config set` rewriting a
//! config that holds a `[models]` table. Also what `rdm agent-config`
//! refuses, and `rdm config get --raw`.
//!
//! The plan root is an empty directory unless the case makes it a plan repo.

use crate::harness::{ALL_FORMATS, Case, Step, Suite, file, rdm, tree, write};

const SUITE: Suite = Suite {
    name: "model",
    env: &[],
    template: |_, _| {},
    masks: |world| world.mask_paths(&[("{plan}", "<root>"), ("{config}", "<config>")]),
};

/// A `[models]` table setting every part of the schema: the legacy tier
/// keys, both floors, a configured preset selected by key, the escalation
/// cap, step tiers, profiles for both hosts, two configured presets, the
/// cross-provider finder and provider labels.
///
/// It is written in the order `ModelsConfig` serializes it (its scalar keys,
/// then its sub-tables, each in field order), so a config rewrite leaves its
/// bytes as written.
const RICH: &str = r#"[models]
small = "haiku"
medium = "sonnet"
large = "opus"
review_floor = "large"
plan_floor = "medium"
preset = "team"

[models.escalation]
cap = "high"

[models.steps]
plan = "large"
implement = "small"
mechanical = "small"
implement-rework = "medium"

[models.profiles.claude.small]
model = "claude-haiku-4-5"
effort = "low"

[models.profiles.claude.frontier]
model = "fable"
effort = "max"

[models.profiles.codex.small]
model = "gpt-5-mini"
effort = "low"

[models.profiles.codex.large]
effort = "xhigh"

[models.presets.team.claude.tiers.medium]
model = "claude-sonnet-4-6"
effort = "high"

[models.presets.team.claude.steps.review-verify]
effort = "xhigh"

[models.presets.team.codex.steps.implement]
model = "gpt-5-codex"

[models.presets.zeta.claude.tiers.large]
model = "opus"
effort = "medium"

[models.cross_find]
model = "openai/gpt-5"
effort = "high"

[models.providers]
claude- = "anthropic"
"openai/" = "openai"
"#;

/// A global config carrying a `[models]` table beside other keys, in the
/// order `GlobalConfig` and `ModelsConfig` serialize them.
const GLOBAL_RICH: &str = r#"default_project = "home"

[models]
medium = "sonnet"
review_floor = "large"

[models.profiles.claude.large]
model = "claude-opus-4-7"
effort = "high"

[models.presets.night.codex.tiers.small]
model = "gpt-5-mini"
"#;

/// A `[models]` table out of `ModelsConfig`'s serialization order, its
/// provider names out of sorted order, carrying a key rdm does not read.
const UNORDERED: &str = r#"[models]
zeta = 1
preset = "team"
small = "haiku"

[models.providers]
"openai/" = "openai"
claude- = "anthropic"

[models.escalation]
cap = "high"
"#;

/// A `[models]` table selecting a built-in preset by key.
const PRESET_KEY: &str = "[models]\npreset = \"fable\"\n";

/// A `[models]` table selecting a preset nothing defines.
const UNKNOWN_PRESET_KEY: &str = "[models]\npreset = \"nope\"\n";

/// A `[models]` type error: no host accepts `ultra`.
const BAD_TYPE: &str = "[models.profiles.claude.small]\neffort = \"ultra\"\n";

/// A `[models]` validation error: `max` is not a codex effort.
const BAD_CODEX: &str = "[models.profiles.codex.small]\neffort = \"max\"\n";

/// A `[models]` table with two keys rdm does not know: one at its top,
/// one in a profile. Each is ignored and warned of.
const UNKNOWN_KEY: &str =
    "[models]\nsmal = \"haiku\"\n\n[models.profiles.claude.small]\nmodle = \"x\"\n";

/// A `[models]` key that is not a table.
const NOT_TABLE: &str = "models = 3\n";

/// A `[models]` validation error beside a valid non-model key.
const BAD_WITH_PROJECT: &str =
    "default_project = \"test\"\n\n[models.profiles.codex.small]\neffort = \"max\"\n";

/// Every dispatch step `rdm model resolve` accepts.
const STEPS: &[&str] = &[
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

/// One run of the binary.
fn case(name: &str, args: &[&str]) -> Case {
    Case::new(name, vec![rdm("{outside}", args).into()])
}

/// One run of the binary with `RDM_MODEL_PRESET` set.
fn preset_env_case(name: &str, preset: &str, args: &[&str]) -> Case {
    let heading = format!("$ RDM_MODEL_PRESET={preset} rdm {}", args.join(" "));
    let run = rdm("{outside}", args)
        .env("RDM_MODEL_PRESET", preset)
        .heading(heading);
    Case::new(name, vec![run.into()])
}

/// Makes the plan root a plan repo.
fn init() -> Step {
    rdm("{outside}", &["init"]).unrecorded().into()
}

/// Writes the plan root's `rdm.toml`.
fn repo(text: &str) -> Step {
    write("{plan}/rdm.toml", text)
}

/// Writes the global config.
fn global(text: &str) -> Step {
    write("{config}/rdm/config.toml", text)
}

/// `model show` in every format, one case each, with each config.
fn show(configs: &[(&str, Option<&str>, &[&str])]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (stem, config, extra) in configs {
        for format in ["human", "markdown", "json"] {
            let mut args = vec!["model", "show"];
            args.extend_from_slice(extra);
            args.extend_from_slice(&["--format", format]);
            let mut case = case(&format!("show-{stem}.{format}"), &args);
            if let Some(config) = config {
                case = case.after(repo(config));
            }
            cases.push(case);
        }
    }
    cases
}

#[test]
fn show_built_in() {
    let mut cases = show(&[
        ("default", None, &[]),
        ("preset-fable", None, &["--preset", "fable"]),
        ("preset-fable-build", None, &["--preset", "fable-build"]),
    ]);
    cases.push(case(
        "show-table-refused",
        &["model", "show", "--format", "table"],
    ));
    SUITE.check(&cases);
}

#[test]
fn show_host_and_preset_env() {
    let mut cases = show(&[
        ("host-codex", None, &["--host", "codex"]),
        ("host-pi", None, &["--host", "pi"]),
    ]);
    for format in ["human", "markdown", "json"] {
        cases.push(preset_env_case(
            &format!("show-env-fable-build.{format}"),
            "fable-build",
            &["model", "show", "--format", format],
        ));
    }
    SUITE.check(&cases);
}

#[test]
fn show_configured() {
    SUITE.check(&show(&[
        ("config-preset", Some(PRESET_KEY), &[]),
        ("rich", Some(RICH), &[]),
        ("rich-codex", Some(RICH), &["--host", "codex"]),
    ]));
}

/// A valid global `[models]` table applies when the repo sets none, and a
/// repo table replaces it wholesale.
#[test]
fn show_global() {
    let show = ["model", "show", "--format", "human"];
    SUITE.check(&[
        case("show-global-rich.human", &show).after(global(RICH)),
        case("show-repo-over-global.human", &show)
            .after(repo(PRESET_KEY))
            .after(global(RICH)),
    ]);
}

/// Compares `model resolve` of every step in `format`, without and with a
/// configured policy.
fn check_steps(stem: &str, config: Option<&str>, format: &str) {
    let mut cases = Vec::new();
    for step in STEPS {
        let mut case = case(
            &format!("resolve-{stem}-{step}.{format}"),
            &["model", "resolve", step, "--format", format],
        );
        if let Some(config) = config {
            case = case.after(repo(config));
        }
        cases.push(case);
    }
    SUITE.check(&cases);
}

#[test]
fn resolve_default_human() {
    check_steps("default", None, "human");
}

#[test]
fn resolve_default_json() {
    check_steps("default", None, "json");
}

#[test]
fn resolve_rich_human() {
    check_steps("rich", Some(RICH), "human");
}

#[test]
fn resolve_rich_json() {
    check_steps("rich", Some(RICH), "json");
}

/// Compares `model resolve` of each input in `human` and `json`.
fn check_inputs(inputs: &[(&str, Option<&str>, &[&str])]) {
    let mut cases = Vec::new();
    for (stem, config, input) in inputs {
        for format in ["human", "json"] {
            let mut args = vec!["model", "resolve"];
            args.extend_from_slice(input);
            args.extend_from_slice(&["--format", format]);
            let mut case = case(&format!("resolve-{stem}.{format}"), &args);
            if let Some(config) = config {
                case = case.after(repo(config));
            }
            cases.push(case);
        }
    }
    SUITE.check(&cases);
}

#[test]
fn resolve_tiers_and_hosts() {
    check_inputs(&[
        ("tier", None, &["implement", "--tier", "large"]),
        (
            "item-tier",
            None,
            &["review-verify", "--item-tier", "frontier"],
        ),
        ("codex", None, &["implement", "--host", "codex"]),
        (
            "codex-cross",
            None,
            &["review-find-cross", "--host", "codex"],
        ),
        ("rich-codex", Some(RICH), &["implement", "--host", "codex"]),
        ("pi", None, &["implement", "--host", "pi"]),
    ]);
}

#[test]
fn resolve_plan_revise() {
    check_inputs(&[
        (
            "plan-revise-prior",
            None,
            &["plan-revise", "--prior-escalations", "1"],
        ),
        (
            "plan-revise-blocking",
            None,
            &["plan-revise", "--blocking-finding"],
        ),
        (
            "plan-revise-verify",
            None,
            &["plan-revise", "--verify-failed"],
        ),
    ]);
}

#[test]
fn resolve_rework() {
    check_inputs(&[
        (
            "rework-blocking",
            None,
            &["implement-rework", "--blocking-finding"],
        ),
        (
            "rework-verify",
            None,
            &["implement-rework", "--verify-failed"],
        ),
        (
            "rework-both",
            None,
            &[
                "implement-rework",
                "--prior-escalations",
                "2",
                "--blocking-finding",
                "--verify-failed",
            ],
        ),
        (
            "rich-rework-capped",
            Some(RICH),
            &[
                "implement-rework",
                "--prior-escalations",
                "3",
                "--blocking-finding",
            ],
        ),
    ]);
}

/// Markdown prints the bare id, as human does, and a `[models]` key rdm does
/// not know leaves the JSON an object.
#[test]
fn resolve_markdown_and_unknown_key() {
    SUITE.check(&[
        case(
            "resolve-default-plan.markdown",
            &["model", "resolve", "plan", "--format", "markdown"],
        ),
        case(
            "resolve-unknown-key.json",
            &["model", "resolve", "plan", "--format", "json"],
        )
        .after(repo(UNKNOWN_KEY)),
    ]);
}

#[test]
fn error_in_arguments() {
    SUITE.check(&[
        case("error-step", &["model", "resolve", "bogus"]),
        case(
            "error-tier",
            &["model", "resolve", "implement", "--tier", "huge"],
        ),
        case(
            "error-item-tier",
            &["model", "resolve", "review-verify", "--item-tier", "huge"],
        ),
        case(
            "error-host",
            &["model", "resolve", "implement", "--host", "gemini"],
        ),
        case(
            "error-not-escalating",
            &["model", "resolve", "plan", "--blocking-finding"],
        ),
        case(
            "error-item-tier-step",
            &["model", "resolve", "implement", "--item-tier", "large"],
        ),
        case("error-preset-flag", &["model", "show", "--preset", "nope"]),
        case(
            "error-preset-conflict",
            &["model", "show", "--preset", "fable", "--no-preset"],
        ),
        preset_env_case("error-preset-env", "nope", &["model", "show"]),
    ]);
}

#[test]
fn error_in_config() {
    let show = ["model", "show"];
    SUITE.check(&[
        case("error-preset-config", &show).after(repo(UNKNOWN_PRESET_KEY)),
        case("error-repo-type", &show).after(repo(BAD_TYPE)),
        case("error-repo-codex", &show).after(repo(BAD_CODEX)),
        case("error-repo-codex-resolve", &["model", "resolve", "plan"]).after(repo(BAD_CODEX)),
        case("error-global-type", &show).after(global(BAD_TYPE)),
        case("error-global-codex", &show).after(global(BAD_CODEX)),
        case("error-not-table", &show).after(repo(NOT_TABLE)),
        case("error-with-project", &show).after(repo(BAD_WITH_PROJECT)),
    ]);
}

/// `agent-config claude <flag>`, writing to `out` in the plan root.
fn emit(flag: &str) -> [&str; 5] {
    ["agent-config", "claude", flag, "--out", "{plan}/out"]
}

/// Records every file `agent-config` wrote.
fn emitted() -> Step {
    tree("out", "{plan}/out")
}

#[test]
fn agent_config() {
    let skills = |name| {
        let run = rdm("{outside}", &emit("--skills")).only_lines_with("/.claude/agents/rdm-m-");
        Case::new(name, vec![run.into()])
    };
    SUITE.check(&[
        case("agents-rich", &emit("--agents"))
            .after(repo(RICH))
            .then(emitted()),
        case("agents-global-rich", &emit("--agents"))
            .after(global(RICH))
            .then(emitted()),
        case("agents-default", &emit("--agents")).then(emitted()),
        // An unknown `[models]` key is a warning, not an error.
        case("agents-repo-unknown-key", &emit("--agents"))
            .after(repo(UNKNOWN_KEY))
            .then(emitted()),
        skills("skills-default"),
        skills("skills-rich").after(repo(RICH)),
    ]);
}

#[test]
fn agent_config_errors() {
    let mut cases = Vec::new();
    for (stem, flag) in [("agents", "--agents"), ("skills", "--skills")] {
        for (bad, text) in [("type", BAD_TYPE), ("codex", BAD_CODEX)] {
            for (place, config) in [("repo", repo(text)), ("global", global(text))] {
                cases.push(
                    case(&format!("{stem}-{place}-{bad}"), &emit(flag))
                        .after(config)
                        .then(emitted()),
                );
            }
        }
    }
    SUITE.check(&cases);
}

/// `agent-config` with each set of arguments, in order.
fn refused_agent_config(name: &str, runs: &[&[&str]]) -> Case {
    let run = |args: &&[&str]| rdm("{outside}", &[&["agent-config"], *args].concat()).into();
    Case::new(name, runs.iter().map(run).collect())
}

#[test]
fn refuse_agent_config_flags() {
    let out = "{plan}/out";
    SUITE.check(&[
        refused_agent_config(
            "refuse-agent-config-destination",
            &[
                &["claude", "--skills"],
                &["claude", "--plugin"],
                &["claude", "--user", "--out", out],
                &["claude", "--plugin", "--user"],
                &["claude", "--plugin", "--skills", "--out", out],
            ],
        ),
        refused_agent_config(
            "refuse-agent-config-unknown-flag",
            &[
                &["claude", "--principles-file", "x"],
                &["claude", "--skills", "--hooks", "--out", out],
                &["claude", "--skills", "--mcp", "--out", out],
                &["pi", "--mcp"],
            ],
        ),
    ]);
}

#[test]
fn refuse_agent_config_platforms() {
    let out = "{plan}/out";
    SUITE.check(&[
        refused_agent_config("refuse-agent-config-platform", &[&["vim"]]),
        refused_agent_config(
            "refuse-agent-config-skills-platform",
            &[
                &["agents-md", "--skills", "--out", out],
                &["cursor", "--skills", "--out", out],
            ],
        ),
        refused_agent_config(
            "refuse-agent-config-plugin-platform",
            &[
                &["agents-md", "--plugin", "--out", out],
                &["cursor", "--plugin", "--out", out],
                &["copilot", "--plugin", "--out", out],
                &["pi", "--plugin", "--out", out],
            ],
        ),
    ]);
}

/// `op call <op>` in a plan repo.
fn op(name: &str, op: &str, input: &str) -> Case {
    case(name, &["op", "call", op, "--input", input]).after(init())
}

/// The input `model.resolve` is called with.
const RESOLVE_INPUT: &str = r#"{"step":"review-verify"}"#;

/// `op` with a valid policy in the repo's config, the global one, and both.
fn op_configured(stem: &str, name: &str, input: &str) -> Vec<Case> {
    vec![
        op(&format!("{stem}-rich"), name, input).after(repo(RICH)),
        op(&format!("{stem}-global-rich"), name, input).after(global(RICH)),
        op(&format!("{stem}-repo-over-global"), name, input)
            .after(repo(PRESET_KEY))
            .after(global(RICH)),
    ]
}

/// `op` with each refused policy.
fn op_errors(stem: &str, name: &str, input: &str) -> Vec<Case> {
    [
        ("repo-type", repo(BAD_TYPE)),
        ("repo-codex", repo(BAD_CODEX)),
        ("repo-not-table", repo(NOT_TABLE)),
        ("global-type", global(BAD_TYPE)),
        ("global-codex", global(BAD_CODEX)),
    ]
    .into_iter()
    .map(|(bad, config)| op(&format!("{stem}-{bad}"), name, input).after(config))
    .collect()
}

#[test]
fn op_resolve() {
    SUITE.check(&op_configured("op-resolve", "model.resolve", RESOLVE_INPUT));
}

#[test]
fn op_resolve_errors() {
    SUITE.check(&op_errors("op-resolve", "model.resolve", RESOLVE_INPUT));
}

#[test]
fn op_show() {
    let mut cases = op_configured("op-show", "model.show", "{}");
    cases.extend([
        op("op-show-repo-unknown-key", "model.show", "{}").after(repo(UNKNOWN_KEY)),
        op("op-show-global-unknown-key", "model.show", "{}").after(global(UNKNOWN_KEY)),
    ]);
    SUITE.check(&cases);
}

#[test]
fn op_show_errors() {
    SUITE.check(&op_errors("op-show", "model.show", "{}"));
}

/// `config get --raw` prints a set key's value alone, and nothing for an
/// unset one, in every format.
#[test]
fn config_get_raw() {
    let mut steps = Vec::new();
    for key in ["default_branch", "remote.default"] {
        for format in ALL_FORMATS {
            let args = ["config", "get", key, "--raw", "--format", format];
            steps.push(rdm("{outside}", &args).into());
        }
    }
    SUITE.check(&[Case::new("config-get-raw", steps)
        .after(init())
        .after(repo("default_branch = \"trunk\"\n"))]);
}

/// `config set` keeps the `[models]` table it rewrites.
#[test]
fn config_set() {
    let set = ["config", "set", "default_project", "x"];
    let rdm_toml = || file("rdm.toml", "{plan}/rdm.toml");
    SUITE.check(&[
        case("config-set-rich", &set)
            .after(init())
            .after(repo(RICH))
            .then(rdm_toml()),
        case("config-set-unordered", &set)
            .after(init())
            .after(repo(UNORDERED))
            .then(rdm_toml()),
        case(
            "config-set-global-rich",
            &["config", "set", "--global", "default_format", "json"],
        )
        .after(init())
        .after(global(GLOBAL_RICH))
        .then(file("<config>/rdm/config.toml", "{config}/rdm/config.toml")),
    ]);
}
