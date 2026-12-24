//! The projects family (`rdm-ext-projects`): project documents, the plan
//! repo's configuration, the verification command and the data model.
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
    config_set_repo(staged): ["config", "set", "default_branch", "trunk"]
        => "config.set" { "key": "default_branch", "value": "trunk" },
    config_set_project(staged): ["config", "set", "default_branch", "trunk", "--project", "fbm"]
        => "config.set" { "key": "default_branch", "value": "trunk", "project": "fbm" },
}

refusal_rows! {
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

/// `config get <key> [--project <p>]`, raw and as JSON, against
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
    let printed: Value = serde_json::from_str(&repo.ok(
        &args(&[cli.as_slice(), &["--format", "json"]].concat()),
        &Opts::default(),
    ))
    .expect("`config get --format json` prints JSON");
    let got = op_json(&repo, "config.get", &input);
    assert_eq!(got["key"], json!(key), "{got}");
    assert!(got["source"].is_string(), "a set key has a source: {got}");
    assert_eq!(
        got["value"].as_str(),
        Some(raw.trim_end_matches('\n')),
        "`config.get` {input} differs from `rdm {} --raw`",
        cli.join(" ")
    );
    assert_eq!(
        got,
        printed,
        "`config.get` {input} differs from `rdm {} --format json`",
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

#[test]
fn config_list() {
    let repo = fresh();
    for project in [None, Some("fbm")] {
        let mut cli = vec!["config", "list", "--format", "json"];
        let mut input = json!({});
        if let Some(project) = project {
            cli.extend(["--project", project]);
            input["project"] = json!(project);
        }
        let text = repo.ok(&args(&cli), &Opts::default());
        let printed: Value =
            serde_json::from_str(&text).expect("`config list --format json` prints JSON");
        let got = op_json(&repo, "config.list", &input);
        assert!(
            got.as_array().is_some_and(|entries| !entries.is_empty()),
            "{got}"
        );
        assert_eq!(
            got,
            printed,
            "`config.list` {input} differs from `rdm {}`:\n{text}",
            cli.join(" ")
        );
    }
}
