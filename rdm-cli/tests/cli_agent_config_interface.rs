//! What the generated `rdm agent-config` keeps of the derived command:
//! the bytes it writes. Every emission — `--skills` for Claude, Codex and
//! Pi, `--plugin`, `--agents` over a `[models]` policy that needs
//! agents, and the instruction guide for each platform — writes exactly
//! the files the `rdm_ext_agent_config` generators produce for the same
//! options, byte for byte, and its `Wrote` lines name exactly those files;
//! `--format json` writes the same files; an unknown platform exits 1.

#![cfg(feature = "ext-agent-config")]

use std::collections::BTreeMap;
use std::path::Path;

use assert_cmd::Command;
use rdm_ext_agent_config::{
    AgentConfigOptions, CommandReference, ModelAgent, Platform, SkillOptions,
    generate_agent_config, generate_agents, generate_codex_runtime, generate_codex_skills,
    generate_pi_extension, generate_pi_skills, generate_pi_workflows, generate_plugin_files,
    generate_skills, generate_workflows, render_model_agents,
};
use serde_json::{Value, json};
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

/// A `[models]` policy whose steps use two non-alias ids, so it needs
/// model-specific agent definitions.
const TWO_IDS: &str = "\n[models.profiles.claude.medium]\nmodel = \"openai/gpt-x\"\n\
                       [models.profiles.claude.frontier]\nmodel = \"google/gemini-y\"\n";

/// A plan repo, a home and config directory of its own, and a working
/// directory every emission writes under.
struct Emit {
    plan: TempDir,
    home: TempDir,
    work: TempDir,
}

impl Emit {
    fn new() -> Emit {
        let emit = Emit {
            plan: TempDir::new().unwrap(),
            home: TempDir::new().unwrap(),
            work: TempDir::new().unwrap(),
        };
        emit.ok(&["init"]);
        emit
    }

    /// `rdm <args>` at the plan repo, run in the working directory.
    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = sandbox::rdm();
        cmd.env("RDM_SESSION", "cli-agent-config-interface-test")
            .env("HOME", self.home.path())
            .env("XDG_CONFIG_HOME", self.home.path().join(".config"))
            .env("XDG_STATE_HOME", self.home.path().join(".state"))
            .current_dir(self.work.path())
            .arg("--root")
            .arg(self.plan.path())
            .args(args);
        cmd
    }

    /// `rdm <args>`, asserting success: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd(args).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Every file under `dir` (relative to the working directory), by its
    /// path relative to `dir`, with its bytes.
    fn tree(&self, dir: &str) -> BTreeMap<String, Vec<u8>> {
        fn walk(base: &Path, at: &Path, into: &mut BTreeMap<String, Vec<u8>>) {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(base, &path, into);
                } else {
                    let rel = path
                        .strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    into.insert(rel, std::fs::read(&path).unwrap());
                }
            }
        }
        let base = self.work.path().join(dir);
        let mut tree = BTreeMap::new();
        walk(&base, &base, &mut tree);
        tree
    }
}

fn options() -> SkillOptions {
    SkillOptions {
        project: Some("demo".to_string()),
    }
}

/// `files` as a tree: each `(relative path, content)` under `dir`.
fn under(
    dir: &str,
    files: impl IntoIterator<Item = (String, Vec<u8>)>,
) -> BTreeMap<String, Vec<u8>> {
    files
        .into_iter()
        .map(|(rel, bytes)| {
            let path = if dir.is_empty() {
                rel
            } else {
                format!("{dir}/{rel}")
            };
            (path, bytes)
        })
        .collect()
}

/// The `Wrote <path>` lines of `stdout`, each path relative to `out`.
fn wrote(stdout: &str, out: &str) -> Vec<String> {
    let mut paths: Vec<String> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("Wrote "))
        .map(|path| {
            path.strip_prefix(&format!("{out}/"))
                .unwrap_or_else(|| panic!("{path} is not under {out}"))
                .to_string()
        })
        .collect();
    paths.sort();
    paths
}

/// Asserts `rdm agent-config <args> --out <out>` writes `expected`, and
/// names each file it wrote in a `Wrote` line.
fn assert_writes(emit: &Emit, args: &[&str], out: &str, expected: &BTreeMap<String, Vec<u8>>) {
    let mut argv = vec!["agent-config"];
    argv.extend_from_slice(args);
    argv.extend(["--out", out]);
    let stdout = emit.ok(&argv);
    let written = emit.tree(out);
    let differing: Vec<&String> = expected
        .keys()
        .chain(written.keys())
        .filter(|path| expected.get(*path) != written.get(*path))
        .collect();
    assert!(differing.is_empty(), "{args:?}: {differing:?}");
    assert_eq!(
        wrote(&stdout, out),
        written.keys().cloned().collect::<Vec<_>>(),
        "{args:?}"
    );
}

#[test]
fn skills_write_the_generators_files() {
    let emit = Emit::new();
    let opts = options();
    let skills = |platform: Platform| platform.project_skills_subdir().unwrap().to_string();

    let mut claude = under(
        &skills(Platform::Claude),
        generate_skills(&opts)
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    );
    claude.extend(under(
        ".claude/workflows",
        generate_workflows()
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    ));
    claude.extend(under(
        ".claude/agents",
        generate_agents()
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    ));
    assert_writes(
        &emit,
        &["claude", "--skills", "--project", "demo"],
        "claude",
        &claude,
    );

    let codex_skills = skills(Platform::Codex);
    let runtime = Path::new(&codex_skills)
        .parent()
        .unwrap()
        .join("rdm-runtime")
        .to_string_lossy()
        .into_owned();
    let mut codex = under(
        &codex_skills,
        generate_codex_skills(&opts)
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    );
    codex.extend(under(
        &runtime,
        generate_codex_runtime()
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    ));
    assert_writes(
        &emit,
        &["codex", "--skills", "--project", "demo"],
        "codex",
        &codex,
    );

    let mut pi = under(
        &skills(Platform::Pi),
        generate_pi_skills(&opts)
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    );
    pi.extend(under(
        ".pi/extensions/rdm",
        generate_pi_extension()
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    ));
    pi.extend(under(
        ".pi/extensions/rdm/workflows",
        generate_pi_workflows()
            .into_iter()
            .map(|f| (f.relative_path.to_string(), f.content.as_bytes().to_vec())),
    ));
    assert_writes(&emit, &["pi", "--skills", "--project", "demo"], "pi", &pi);
}

#[test]
fn the_plugin_tree_is_the_generators() {
    let emit = Emit::new();
    let files = generate_plugin_files(&options());
    let plugin = under(
        "",
        files
            .iter()
            .map(|f| (f.relative_path.clone(), f.content.as_bytes().to_vec())),
    );
    assert_writes(
        &emit,
        &["claude", "--plugin", "--project", "demo"],
        "plugin",
        &plugin,
    );
}

#[test]
fn agents_are_the_rendered_model_agents() {
    let emit = Emit::new();
    let config = emit.plan.path().join("rdm.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(TWO_IDS);
    std::fs::write(&config, text).unwrap();

    let called = emit.ok(&["op", "call", "model.agents", "--input", "{}"]);
    let called: Value = serde_json::from_str(&called).unwrap();
    let agents: Vec<ModelAgent> = serde_json::from_value(called["agents"].clone()).unwrap();
    let rendered = render_model_agents(&agents);
    assert!(!rendered.is_empty(), "the policy needs agents");
    let expected = under(
        ".claude/agents",
        rendered
            .iter()
            .map(|f| (f.relative_path.clone(), f.content.as_bytes().to_vec())),
    );
    assert_writes(&emit, &["claude", "--agents"], "agents", &expected);
}

/// `guide` with its `## Command reference` section cut out — the blank
/// line before it through its last `- ` line: the guide an empty reference
/// renders.
fn without_reference(guide: &str) -> String {
    let Some(start) = guide.find("\n## Command reference\n") else {
        return guide.to_string();
    };
    let mut end = start + 1;
    let mut listed = false;
    for line in guide[start + 1..].split_inclusive('\n') {
        if line.starts_with("- ") {
            listed = true;
        } else if listed {
            break;
        }
        end += line.len();
    }
    format!("{}{}", &guide[..start], &guide[end..])
}

#[test]
fn each_platforms_guide_is_the_generators_with_the_command_reference() {
    let emit = Emit::new();
    for (name, platform) in [
        ("claude", Platform::Claude),
        ("agents-md", Platform::AgentsMd),
        ("codex", Platform::Codex),
        ("cursor", Platform::Cursor),
        ("copilot", Platform::Copilot),
        ("pi", Platform::Pi),
    ] {
        let generated = generate_agent_config(&AgentConfigOptions {
            platform,
            project: Some("demo".to_string()),
            reference: CommandReference::default(),
        });
        let stdout = emit.ok(&["agent-config", name, "--project", "demo"]);
        assert!(stdout.contains("\n## Command reference\n"), "{name}");
        assert_eq!(without_reference(&stdout), generated, "{name}");

        let out = format!("instr-{name}");
        let written = emit.ok(&["agent-config", name, "--project", "demo", "--out", &out]);
        let tree = emit.tree(&out);
        assert_eq!(
            tree.keys().collect::<Vec<_>>(),
            [platform.conventional_path()],
            "{name}"
        );
        assert_eq!(
            tree[platform.conventional_path()],
            stdout.as_bytes(),
            "{name}"
        );
        assert_eq!(wrote(&written, &out), [platform.conventional_path()]);
    }
}

#[test]
fn json_writes_the_same_files_and_names_them() {
    let emit = Emit::new();
    let text = {
        emit.ok(&["agent-config", "claude", "--skills", "--out", "text"]);
        emit.tree("text")
    };
    let json = emit.ok(&[
        "agent-config",
        "claude",
        "--skills",
        "--out",
        "json",
        "--format",
        "json",
    ]);
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(emit.tree("json"), text);
    let mut named: Vec<String> = json["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| {
            path.as_str()
                .unwrap()
                .strip_prefix("json/")
                .unwrap()
                .to_string()
        })
        .collect();
    named.sort();
    assert_eq!(named, text.keys().cloned().collect::<Vec<_>>());
    assert_eq!(json["cleanup"], json!([]));
}

#[test]
fn an_unknown_platform_exits_1() {
    let emit = Emit::new();
    let out = emit.cmd(&["agent-config", "emacs"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown platform 'emacs'"));
}
