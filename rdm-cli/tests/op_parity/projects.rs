//! The projects family (`rdm-ext-projects`): project documents, the plan
//! repo's configuration, the model policy, the verification command and
//! the data model.
//!
//! `config get` and `config list` print text only, so their rows compare
//! the operation's values with that text: `config get <key> --raw` prints
//! the bare value, `config get <key>` the value and `(source: …)`, and
//! `config list` one `<key>  <value>  (source: …)` line per key.

use serde_json::{Value, json};

use crate::harness::{Opts, Repo, fresh};

read_rows! {
    project_show: ["project", "show", "fbm"] => "project.show" { "name": "fbm" },
    project_list: ["project", "list"] => "project.list" {},
    model_show: ["model", "show"] => "model.show" {},
    model_show_preset: ["model", "show", "--preset", "fable-build"]
        => "model.show" { "preset": "fable-build" },
    model_show_codex_host: ["model", "show", "--host", "codex"]
        => "model.show" { "host": "codex" },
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
    verify_resolve_set: ["verify", "resolve", "--project", "fbm"]
        => "verify.resolve" { "project": "fbm" },
    verify_resolve_unresolved: ["verify", "resolve", "--project", "other"]
        => "verify.resolve" { "project": "other" },
    describe_all: ["describe"] => "describe.show" {},
    describe_entity: ["describe", "task"] => "describe.show" { "entity": "task" },
}

write_rows! {
    project_create(staged): ["project", "create", "newproj", "--title", "New Project"]
        => "project.create" { "name": "newproj", "title": "New Project" },
    project_update_source(output): [
        "project", "update", "fbm", "--source-repo", "https://example.com/fbm.git",
        "--source-branch", "develop"
    ] => "project.update" {
        "name": "fbm", "source_repo": "https://example.com/fbm.git", "source_branch": "develop"
    },
    project_update_clear_source(output): ["project", "update", "fbm", "--clear-source"]
        => "project.update" { "name": "fbm", "clear_source": true },
    config_set_repo(staged): ["config", "set", "max_refutations", "7"]
        => "config.set" { "key": "max_refutations", "value": "7" },
    config_set_project(staged): ["config", "set", "max_refutations", "3", "--project", "fbm"]
        => "config.set" { "key": "max_refutations", "value": "3", "project": "fbm" },
}

refusal_rows! {
    model_show_preset_and_no_preset: ["model", "show", "--preset", "fable-build", "--no-preset"]
        => "model.show" { "preset": "fable-build", "no_preset": true },
    model_resolve_preset_and_no_preset: [
        "model", "resolve", "plan", "--preset", "fable-build", "--no-preset"
    ] => "model.resolve" { "step": "plan", "preset": "fable-build", "no_preset": true },
    project_update_source_and_clear_source: [
        "project", "update", "fbm", "--source-repo", "https://example.com/fbm.git",
        "--clear-source"
    ] => "project.update" {
        "name": "fbm", "source_repo": "https://example.com/fbm.git", "clear_source": true
    },
    project_update_branch_and_clear_source: [
        "project", "update", "fbm", "--source-branch", "develop", "--clear-source"
    ] => "project.update" { "name": "fbm", "source_branch": "develop", "clear_source": true },
    describe_unknown_entity: ["describe", "nonsense"]
        => "describe.show" { "entity": "nonsense" },
}

fn args(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn op_json(repo: &Repo, op: &str, input: &Value) -> Value {
    let out = repo.op(op, input, &Opts::default());
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("`{op}` printed no JSON ({e}):\n{out}"))
}

/// `config get <key> [--project <p>]`, raw and annotated, against
/// `config.get`: the same value, the same source.
fn config_get_parity(key: &str, project: Option<&str>) {
    let repo = fresh();
    let mut cli = vec!["config", "get", key];
    let mut input = json!({ "key": key });
    if let Some(project) = project {
        cli.extend(["--project", project]);
        input["project"] = json!(project);
    }
    let raw = repo.ok(
        &args(&[cli.as_slice(), &["--raw"]].concat()),
        &Opts::default(),
    );
    let annotated = repo.ok(&args(&cli), &Opts::default());
    let got = op_json(&repo, "config.get", &input);
    assert_eq!(got["key"], json!(key), "{got}");
    assert_eq!(
        got["value"].as_str(),
        Some(raw.trim_end_matches('\n')),
        "`config.get` {input} differs from `rdm {} --raw`",
        cli.join(" ")
    );
    let source = got["source"].as_str().expect("a set key has a source");
    assert_eq!(
        annotated.trim_end_matches('\n'),
        format!("{}  (source: {source})", raw.trim_end_matches('\n')),
        "`config.get` {input} differs from `rdm {}`",
        cli.join(" ")
    );
}

#[test]
fn config_get() {
    config_get_parity("min_rdm_version", None);
}

#[test]
fn config_get_scoped() {
    config_get_parity("dispatch.verify", Some("fbm"));
}

/// One `config list` line as the entry `config.list` should return.
fn list_line_entry(line: &str) -> Value {
    let (key, rest) = line
        .split_once(' ')
        .unwrap_or_else(|| panic!("a config list line: {line:?}"));
    let rest = rest.trim_start();
    if rest == "(not set)" {
        return json!({ "key": key });
    }
    if let Some(error) = rest.strip_prefix("(error: ") {
        return json!({ "key": key, "error": error.strip_suffix(')').expect("a closing paren") });
    }
    let (value, source) = rest
        .rsplit_once("  (source: ")
        .unwrap_or_else(|| panic!("a value and a source: {line:?}"));
    json!({
        "key": key,
        "value": value,
        "source": source.strip_suffix(')').expect("a closing paren"),
    })
}

#[test]
fn config_list() {
    let repo = fresh();
    for project in [None, Some("fbm")] {
        let mut cli = vec!["config", "list"];
        let mut input = json!({});
        if let Some(project) = project {
            cli.extend(["--project", project]);
            input["project"] = json!(project);
        }
        let text = repo.ok(&args(&cli), &Opts::default());
        let expected: Vec<Value> = text.lines().map(list_line_entry).collect();
        let got = op_json(&repo, "config.list", &input);
        assert_eq!(
            got,
            Value::Array(expected),
            "`config.list` {input} differs from `rdm {}`:\n{text}",
            cli.join(" ")
        );
    }
}
