//! `rdm model show` and `rdm model resolve`, and the other surfaces that
//! read or carry the `[models]` policy (`rdm agent-config claude --agents`
//! and `--skills`, `rdm op call model.*`, and `rdm config set` rewriting a
//! config that holds a `[models]` table), pinned byte for byte against
//! goldens under `tests/fixtures/model-render/expected/`.
//!
//! Each case runs the binary once in its own plan root and its own
//! `XDG_CONFIG_HOME`, with `RDM_MODEL_PRESET` unset unless the case sets it,
//! and its golden records the exit status, stdout and stderr, then any files
//! the case reads back. The temporary paths in the output are replaced by
//! `<root>` and `<config>`. The goldens are written only by the ignored
//! [`bless_model_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_model_render --run-ignored only -E 'test(=bless_model_render_goldens)'";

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
];

/// A file or directory a case reads back after the run.
enum Dump {
    /// A file under the plan root.
    Root(&'static str),
    /// A file under `XDG_CONFIG_HOME`.
    Config(&'static str),
    /// Every file under a directory of the plan root, sorted by path.
    Tree(&'static str),
}

/// One pinned run of the binary.
struct Case {
    /// The golden's file stem.
    name: String,
    /// The arguments after `rdm --root <root>`; `<root>` in an argument is
    /// the plan root.
    args: Vec<String>,
    /// The plan root's `rdm.toml`, if any.
    repo: Option<&'static str>,
    /// The global config's text, if any.
    global: Option<&'static str>,
    /// `RDM_MODEL_PRESET`, if set.
    preset_env: Option<&'static str>,
    /// Whether the plan root is made a plan repo (`rdm init`) first.
    init: bool,
    /// Keep only the stdout lines containing this, when set.
    stdout_filter: Option<&'static str>,
    /// What to read back after the run.
    dumps: Vec<Dump>,
}

impl Case {
    fn new(name: impl Into<String>, args: &[&str]) -> Case {
        Case {
            name: name.into(),
            args: args.iter().map(ToString::to_string).collect(),
            repo: None,
            global: None,
            preset_env: None,
            init: false,
            stdout_filter: None,
            dumps: Vec::new(),
        }
    }

    fn init(mut self) -> Case {
        self.init = true;
        self
    }

    fn stdout_filter(mut self, needle: &'static str) -> Case {
        self.stdout_filter = Some(needle);
        self
    }

    fn dump(mut self, dump: Dump) -> Case {
        self.dumps.push(dump);
        self
    }

    fn repo(mut self, text: &'static str) -> Case {
        self.repo = Some(text);
        self
    }

    fn global(mut self, text: &'static str) -> Case {
        self.global = Some(text);
        self
    }

    fn preset_env(mut self, name: &'static str) -> Case {
        self.preset_env = Some(name);
        self
    }
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/model-render/expected")
}

/// Replaces each temporary path in `text` with its placeholder, the
/// canonical form too, longest first.
fn normalize(text: &str, paths: &[(&Path, &str)]) -> String {
    let mut pairs: Vec<(String, &str)> = Vec::new();
    for (path, placeholder) in paths {
        pairs.push((path.display().to_string(), placeholder));
        if let Ok(canonical) = path.canonicalize() {
            pairs.push((canonical.display().to_string(), placeholder));
        }
    }
    pairs.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    let mut text = text.to_string();
    for (path, placeholder) in pairs {
        text = text.replace(&path, placeholder);
    }
    text
}

/// `rdm` with the case environment: the host's plan-repo, format, preset
/// and session variables cleared, and state and config in temp dirs.
fn rdm(root: &Path, config: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("RDM_MODEL_PRESET")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env("RDM_SESSION", "cli-model-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// Every file under `dir`, relative to it, sorted.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).expect("read dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path.strip_prefix(dir).expect("under dir").to_path_buf());
            }
        }
    }
    files.sort();
    files
}

/// Renders one read-back file, or notes that it is absent.
fn dump_file(text: &mut String, label: &str, path: &Path) {
    match fs::read_to_string(path) {
        Ok(contents) => text.push_str(&format!("--- file {label}\n{contents}")),
        Err(_) => text.push_str(&format!("--- file {label}: absent\n")),
    }
}

/// Runs `case` and renders its golden: the command, the exit status,
/// stdout and stderr, then each file read back.
fn run(case: &Case) -> String {
    let root = TempDir::new().expect("temp plan root");
    let config = TempDir::new().expect("temp config home");
    let state = TempDir::new().expect("temp state dir");
    if case.init {
        let out = rdm(root.path(), config.path(), state.path())
            .arg("init")
            .output()
            .expect("run rdm init");
        assert!(
            out.status.success(),
            "rdm init failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    if let Some(text) = case.repo {
        fs::write(root.path().join("rdm.toml"), text).expect("write rdm.toml");
    }
    if let Some(text) = case.global {
        let dir = config.path().join("rdm");
        fs::create_dir_all(&dir).expect("create global config dir");
        fs::write(dir.join("config.toml"), text).expect("write global config");
    }
    let mut cmd = rdm(root.path(), config.path(), state.path());
    let root_text = root.path().display().to_string();
    cmd.args(
        case.args
            .iter()
            .map(|arg| arg.replace("<root>", &root_text)),
    );
    if let Some(preset) = case.preset_env {
        cmd.env("RDM_MODEL_PRESET", preset);
    }
    let out = cmd.output().expect("run rdm");
    let status = out
        .status
        .code()
        .map_or_else(|| "signal".to_string(), |code| code.to_string());
    let mut env = String::new();
    if let Some(preset) = case.preset_env {
        env = format!("RDM_MODEL_PRESET={preset} ");
    }
    let mut stdout = String::from_utf8(out.stdout).expect("stdout is UTF-8");
    if let Some(needle) = case.stdout_filter {
        stdout = stdout
            .lines()
            .filter(|line| line.contains(needle))
            .map(|line| format!("{line}\n"))
            .collect();
    }
    let mut text = format!(
        "$ {env}rdm {}\nstatus: {status}\n--- stdout\n{stdout}--- stderr\n{}",
        case.args.join(" "),
        String::from_utf8(out.stderr).expect("stderr is UTF-8"),
    );
    for dump in &case.dumps {
        match dump {
            Dump::Root(rel) => dump_file(&mut text, rel, &root.path().join(rel)),
            Dump::Config(rel) => dump_file(
                &mut text,
                &format!("<config>/{rel}"),
                &config.path().join(rel),
            ),
            Dump::Tree(rel) => {
                let dir = root.path().join(rel);
                if dir.is_dir() {
                    for file in files_under(&dir) {
                        let label = format!("{rel}/{}", file.display());
                        dump_file(&mut text, &label, &dir.join(&file));
                    }
                } else {
                    text.push_str(&format!("--- tree {rel}: absent\n"));
                }
            }
        }
    }
    normalize(
        &text,
        &[(root.path(), "<root>"), (config.path(), "<config>")],
    )
}

/// A `model show` golden stem, the plan root's `rdm.toml`,
/// `RDM_MODEL_PRESET` and the arguments added to the command.
type ShowConfig = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    &'static [&'static str],
);

/// `rdm model show` and `rdm model resolve` over each config and input.
fn model_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let show_configs: [ShowConfig; 8] = [
        ("default", None, None, &[]),
        ("preset-fable", None, None, &["--preset", "fable"]),
        (
            "preset-fable-build",
            None,
            None,
            &["--preset", "fable-build"],
        ),
        ("host-codex", None, None, &["--host", "codex"]),
        ("env-fable-build", None, Some("fable-build"), &[]),
        ("config-preset", Some(PRESET_KEY), None, &[]),
        ("rich", Some(RICH), None, &[]),
        ("rich-codex", Some(RICH), None, &["--host", "codex"]),
    ];
    for (stem, repo, preset_env, extra) in show_configs {
        for format in ["human", "markdown", "json"] {
            let mut args = vec!["model", "show"];
            args.extend_from_slice(extra);
            args.extend_from_slice(&["--format", format]);
            let mut case = Case::new(format!("show-{stem}.{format}"), &args);
            case.repo = repo;
            case.preset_env = preset_env;
            cases.push(case);
        }
    }
    cases.push(Case::new(
        "show-table-refused",
        &["model", "show", "--format", "table"],
    ));

    for (stem, repo) in [("default", None), ("rich", Some(RICH))] {
        for step in STEPS {
            for format in ["human", "json"] {
                let mut case = Case::new(
                    format!("resolve-{stem}-{step}.{format}"),
                    &["model", "resolve", step, "--format", format],
                );
                case.repo = repo;
                cases.push(case);
            }
        }
    }
    let resolve_inputs: [(&str, Option<&'static str>, &[&str]); 12] = [
        ("tier", None, &["implement", "--tier", "large"]),
        (
            "item-tier",
            None,
            &["review-verify", "--item-tier", "frontier"],
        ),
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
        ("codex", None, &["implement", "--host", "codex"]),
        (
            "codex-cross",
            None,
            &["review-find-cross", "--host", "codex"],
        ),
        ("rich-codex", Some(RICH), &["implement", "--host", "codex"]),
    ];
    for (stem, repo, input) in resolve_inputs {
        for format in ["human", "json"] {
            let mut args = vec!["model", "resolve"];
            args.extend_from_slice(input);
            args.extend_from_slice(&["--format", format]);
            let mut case = Case::new(format!("resolve-{stem}.{format}"), &args);
            case.repo = repo;
            cases.push(case);
        }
    }

    cases.extend([
        Case::new("error-step", &["model", "resolve", "bogus"]),
        Case::new(
            "error-tier",
            &["model", "resolve", "implement", "--tier", "huge"],
        ),
        Case::new(
            "error-item-tier",
            &["model", "resolve", "review-verify", "--item-tier", "huge"],
        ),
        Case::new(
            "error-host",
            &["model", "resolve", "implement", "--host", "gemini"],
        ),
        Case::new(
            "error-not-escalating",
            &["model", "resolve", "plan", "--blocking-finding"],
        ),
        Case::new(
            "error-item-tier-step",
            &["model", "resolve", "implement", "--item-tier", "large"],
        ),
        Case::new("error-preset-flag", &["model", "show", "--preset", "nope"]),
        Case::new("error-preset-env", &["model", "show"]).preset_env("nope"),
        Case::new("error-preset-config", &["model", "show"]).repo(UNKNOWN_PRESET_KEY),
        Case::new(
            "error-preset-conflict",
            &["model", "show", "--preset", "fable", "--no-preset"],
        ),
        Case::new("error-repo-type", &["model", "show"]).repo(BAD_TYPE),
        Case::new("error-repo-codex", &["model", "show"]).repo(BAD_CODEX),
        Case::new("error-repo-codex-resolve", &["model", "resolve", "plan"]).repo(BAD_CODEX),
        Case::new("error-global-type", &["model", "show"]).global(BAD_TYPE),
        Case::new("error-global-codex", &["model", "show"]).global(BAD_CODEX),
        Case::new("error-not-table", &["model", "show"]).repo(NOT_TABLE),
        Case::new("error-with-project", &["model", "show"]).repo(BAD_WITH_PROJECT),
    ]);

    // A valid global `[models]` table applies when the repo sets none, and a
    // repo table replaces it wholesale.
    let show = ["model", "show", "--format", "human"];
    cases.extend([
        Case::new("show-global-rich.human", &show).global(RICH),
        Case::new("show-repo-over-global.human", &show)
            .repo(PRESET_KEY)
            .global(RICH),
    ]);
    cases
}

/// The surfaces outside `rdm model` that read or carry `[models]`:
/// agent-config's model agents, the `model.*` operations, and config
/// rewrites over a `[models]` table.
fn surface_cases() -> Vec<Case> {
    let mut cases = vec![
        Case::new(
            "agents-rich",
            &["agent-config", "claude", "--agents", "--out", "<root>/out"],
        )
        .repo(RICH)
        .dump(Dump::Tree("out")),
        Case::new(
            "agents-global-rich",
            &["agent-config", "claude", "--agents", "--out", "<root>/out"],
        )
        .global(RICH)
        .dump(Dump::Tree("out")),
        Case::new(
            "agents-default",
            &["agent-config", "claude", "--agents", "--out", "<root>/out"],
        )
        .dump(Dump::Tree("out")),
        Case::new(
            "skills-default",
            &["agent-config", "claude", "--skills", "--out", "<root>/out"],
        )
        .stdout_filter("/.claude/agents/rdm-m-"),
        Case::new(
            "skills-rich",
            &["agent-config", "claude", "--skills", "--out", "<root>/out"],
        )
        .repo(RICH)
        .stdout_filter("/.claude/agents/rdm-m-"),
    ];
    for flag in ["--agents", "--skills"] {
        let stem = flag.trim_start_matches('-');
        for (bad, text) in [("type", BAD_TYPE), ("codex", BAD_CODEX)] {
            let args = ["agent-config", "claude", flag, "--out", "<root>/out"];
            cases.push(
                Case::new(format!("{stem}-repo-{bad}"), &args)
                    .repo(text)
                    .dump(Dump::Tree("out")),
            );
            cases.push(
                Case::new(format!("{stem}-global-{bad}"), &args)
                    .global(text)
                    .dump(Dump::Tree("out")),
            );
        }
    }

    let ops: [(&str, &str, &str); 2] = [
        ("op-resolve", "model.resolve", r#"{"step":"review-verify"}"#),
        ("op-show", "model.show", "{}"),
    ];
    for (stem, op, input) in ops {
        let args = ["op", "call", op, "--input", input];
        cases.push(Case::new(format!("{stem}-rich"), &args).init().repo(RICH));
        cases.push(
            Case::new(format!("{stem}-global-rich"), &args)
                .init()
                .global(RICH),
        );
        cases.push(
            Case::new(format!("{stem}-repo-over-global"), &args)
                .init()
                .repo(PRESET_KEY)
                .global(RICH),
        );
        for (bad, text) in [
            ("type", BAD_TYPE),
            ("codex", BAD_CODEX),
            ("not-table", NOT_TABLE),
        ] {
            cases.push(
                Case::new(format!("{stem}-repo-{bad}"), &args)
                    .init()
                    .repo(text),
            );
        }
        for (bad, text) in [("type", BAD_TYPE), ("codex", BAD_CODEX)] {
            cases.push(
                Case::new(format!("{stem}-global-{bad}"), &args)
                    .init()
                    .global(text),
            );
        }
    }

    // An unknown `[models]` key is a warning, not an error, wherever an
    // operation reads the table.
    let show = ["op", "call", "model.show", "--input", "{}"];
    cases.extend([
        Case::new("op-show-repo-unknown-key", &show)
            .init()
            .repo(UNKNOWN_KEY),
        Case::new("op-show-global-unknown-key", &show)
            .init()
            .global(UNKNOWN_KEY),
        Case::new(
            "agents-repo-unknown-key",
            &["agent-config", "claude", "--agents", "--out", "<root>/out"],
        )
        .repo(UNKNOWN_KEY)
        .dump(Dump::Tree("out")),
    ]);

    cases.extend([
        Case::new(
            "config-set-rich",
            &["config", "set", "default_project", "x"],
        )
        .init()
        .repo(RICH)
        .dump(Dump::Root("rdm.toml")),
        Case::new(
            "config-set-unordered",
            &["config", "set", "default_project", "x"],
        )
        .init()
        .repo(UNORDERED)
        .dump(Dump::Root("rdm.toml")),
        Case::new(
            "config-set-global-rich",
            &["config", "set", "--global", "default_format", "json"],
        )
        .init()
        .global(GLOBAL_RICH)
        .dump(Dump::Config("rdm/config.toml")),
    ]);
    cases
}

/// Every case's golden, by file name.
fn capture() -> Vec<(String, String)> {
    model_cases()
        .into_iter()
        .chain(surface_cases())
        .collect::<Vec<_>>()
        .iter()
        .map(|case| (format!("{}.txt", case.name), run(case)))
        .collect()
}

#[test]
fn output_matches_committed_goldens() {
    for (name, captured) in capture() {
        let path = expected_dir().join(&name);
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            captured == committed,
            "rdm model output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/model-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/model-render/expected/; run deliberately to re-bless"]
fn bless_model_render_goldens() {
    fs::create_dir_all(expected_dir()).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(expected_dir().join(name), text).expect("write golden");
    }
}
