//! A trusted executable extension's operations run as `rdm <group> <verb>`:
//! flags and positionals from each operation's schema and hints, listed in
//! `rdm --help`, output in every format, invalid input refused before the
//! extension runs — and every derived command keeps its exact interface
//! and output.
//!
//! Every test runs `rdm` with its own `HOME` and XDG config, cache and data
//! directories and its own copies of the fixture executable (see
//! `support/ext_fixture.rs`), so no test touches the real user config or
//! cache.

#[path = "support/every_command.rs"]
#[allow(dead_code)]
mod every_command;
#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "common/sandbox.rs"]
mod sandbox;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use predicates::prelude::*;
use rdm_devtools::ext_fixture::Scenario;
use serde_json::{Value, json};

use every_command::{listed_subcommands, snapshot};
use ext_fixture::{Fixture, path_str, starts};
use sandbox::git_test_support::git;

/// How the refusal of a repo with unmet required extensions begins.
const HEADING: &str = "this plan repo requires extensions this machine does not provide";

/// Installs the fixture as `name` (scenario `scenario`) and trusts it.
fn trust(fx: &Fixture, name: &str, scenario: Scenario) -> PathBuf {
    let exe = fx.install(name, scenario);
    fx.run_ok(&["ext", "trust", name, "--path", path_str(&exe)]);
    exe
}

/// Runs `args` and returns the output, whatever the status.
fn output(fx: &Fixture, args: &[&str]) -> Output {
    fx.rdm().args(args).output().unwrap()
}

/// `args`' stdout, asserting success.
fn stdout(fx: &Fixture, args: &[&str]) -> String {
    fx.run_ok(args)
}

/// The names in a help text's `Commands:` list.
fn commands_in(help: &str) -> Vec<String> {
    help.lines()
        .skip_while(|line| !line.starts_with("Commands:"))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect()
}

const GREET: &[&str] = &[
    "acme",
    "greet",
    "World",
    "--project",
    "p",
    "--level",
    "high",
    "--count",
    "2",
    "--loud",
    "--tags",
    "a,b",
    "--due-date",
    "2026-12-31",
];

fn greet_with(extra: &[&str]) -> Vec<String> {
    GREET.iter().chain(extra).map(ToString::to_string).collect()
}

fn args(owned: &[String]) -> Vec<&str> {
    owned.iter().map(String::as_str).collect()
}

#[test]
fn a_trusted_operation_runs_as_group_verb_and_is_listed_in_help() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    let help = stdout(&fx, &["--help"]);
    let line = help
        .lines()
        .find(|line| line.trim_start().starts_with("acme "))
        .unwrap_or_else(|| panic!("no acme in\n{help}"));
    assert!(line.contains("Operations of extension `acme`"), "{line}");
    assert!(commands_in(&help).contains(&"acme".to_string()));

    let group = stdout(&fx, &["acme", "--help"]);
    let verbs = commands_in(&group);
    for verb in ["greet", "note", "items", "echo"] {
        assert!(verbs.contains(&verb.to_string()), "{verb} not in\n{group}");
    }

    let greet = stdout(&fx, &["acme", "greet", "--help"]);
    for expected in [
        "<NAME>",
        "--level <LEVEL>",
        "[possible values: low, high]",
        "--project <PROJECT>",
        "[env: RDM_PROJECT=]",
        "--due-date <DUE_DATE>",
        "--count <COUNT>",
        "--loud",
        "--tags <TAGS>",
        "Who to greet",
    ] {
        assert!(greet.contains(expected), "{expected:?} not in\n{greet}");
    }

    let out = fx.run_json(&args(&greet_with(&["--format", "json"])));
    assert_eq!(
        out,
        json!({
            "name": "World", "project": "p", "level": "high", "count": 2, "loud": true,
            "tags": ["a", "b"], "due_date": "2026-12-31"
        })
    );
    // A list flag repeats as well as splitting on commas.
    let out = fx.run_json(&[
        "acme",
        "greet",
        "World",
        "--project",
        "p",
        "--tags",
        "a",
        "--tags",
        "b,c",
        "--format",
        "json",
    ]);
    assert_eq!(out["tags"], json!(["a", "b", "c"]));

    // An env hint stands in for the flag.
    let out = fx
        .rdm()
        .env("RDM_PROJECT", "q")
        .args(["acme", "greet", "World", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out, json!({ "name": "World", "project": "q" }));

    // The body, from `--body` or piped stdin.
    let out = fx.run_json(&["acme", "note", "n1", "--body", "hi", "--format", "json"]);
    assert_eq!(out, json!({ "id": "n1", "text": "hi" }));
    let out = fx
        .rdm()
        .args(["acme", "note", "n1", "--format", "json"])
        .write_stdin("from stdin\n")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out, json!({ "id": "n1", "text": "from stdin" }));

    // An operation with no hints takes flags.
    let out = fx.run_json(&["acme", "echo", "--text", "hi", "--format", "json"]);
    assert_eq!(out["text"], "hi");

    // A mutating operation stages its writes, as `rdm op call` does.
    fx.rdm()
        .args(["acme", "store-write", "--id", "z"])
        .assert()
        .success()
        .stderr(predicate::str::contains("rdm commit"));
    let status = stdout(&fx, &["status", "--format", "json"]);
    assert!(status.contains("notes/z.txt"), "{status}");
}

#[test]
fn an_optional_body_comes_only_from_the_body_flag() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    let out = fx.run_json(&["acme", "amend", "a1", "--body", "hi", "--format", "json"]);
    assert_eq!(out, json!({ "id": "a1", "text": "hi" }));

    // Without `--body`, piped stdin is not the body: the property is left
    // out rather than read from the pipe.
    let out = fx
        .rdm()
        .args(["acme", "amend", "a1", "--format", "json"])
        .write_stdin("ignored\n")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out, json!({ "id": "a1" }));
}

#[test]
fn json_prints_the_output_and_other_formats_render() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    let generated = fx.run_json(&args(&greet_with(&["--format", "json"])));
    let input = json!({
        "name": "World", "project": "p", "level": "high", "count": 2, "loud": true,
        "tags": ["a", "b"], "due_date": "2026-12-31"
    })
    .to_string();
    let called = fx.run_json(&["op", "call", "acme.greet", "--input", &input]);
    assert_eq!(generated, called);

    // The extension's own renderings.
    let human = stdout(
        &fx,
        &["acme", "note", "n1", "--body", "hi", "--format", "human"],
    );
    assert_eq!(human, "Note n1: hi\n");
    let markdown = stdout(
        &fx,
        &["acme", "note", "n1", "--body", "hi", "--format", "markdown"],
    );
    assert_eq!(markdown, "### Note n1\n\nhi\n");
    // `table` is not one it declares: the generic record table.
    let table = stdout(
        &fx,
        &["acme", "note", "n1", "--body", "hi", "--format", "table"],
    );
    for cell in ["Field", "Value", "n1", "hi"] {
        assert!(table.contains(cell), "{cell} not in\n{table}");
    }

    // The generic renderings.
    let human = stdout(
        &fx,
        &[
            "acme",
            "greet",
            "World",
            "--project",
            "p",
            "--level",
            "high",
            "--format",
            "human",
        ],
    );
    assert_eq!(human, "level: high\nname: World\nproject: p\n");
    let markdown = stdout(&fx, &["acme", "items", "--format", "markdown"]);
    assert_eq!(
        markdown,
        "| done | id | title |\n| --- | --- | --- |\n| false | item-1 | Item 1 |\n\
         | true | item-2 | Item 2 |\n"
    );
    let table = stdout(&fx, &["acme", "items", "--format", "table"]);
    for header in ["done", "id", "title", "item-2"] {
        assert!(table.contains(header), "{header} not in\n{table}");
    }

    // With no `--format`, the output is human.
    assert_eq!(
        stdout(&fx, &["acme", "note", "n1", "--body", "hi"]),
        "Note n1: hi\n"
    );
    assert_eq!(
        stdout(&fx, &["acme", "items"]),
        stdout(&fx, &["acme", "items", "--format", "human"])
    );
}

#[test]
fn a_generated_commands_warnings_print_before_its_output_and_into_json() {
    let fx = Fixture::new();
    trust(
        &fx,
        "acme",
        Scenario {
            warnings: vec!["w1".to_string(), "w2".to_string()],
            ..Scenario::new("acme")
        },
    );

    let out = output(&fx, &["acme", "echo", "--text", "hi", "--format", "human"]);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("warning:"))
        .collect();
    assert_eq!(warnings, ["warning: w1", "warning: w2"], "{stderr}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.lines().any(|line| line == "text: hi"), "{stdout}");
    assert!(!stdout.contains("w1"), "{stdout}");

    let out = output(&fx, &["acme", "echo", "--text", "hi", "--format", "json"]);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!stderr.contains("warning:"), "{stderr}");
    let document: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(document["output"]["text"], "hi", "{document}");
    assert_eq!(
        document["warnings"],
        json!([
            { "code": "acme.fixture-warning", "message": "w1" },
            { "code": "acme.fixture-warning", "message": "w2" },
        ])
    );
}

#[test]
fn a_failed_rendering_falls_back_to_the_generic_one() {
    let fx = Fixture::new();
    trust(
        &fx,
        "acme",
        Scenario {
            fail_render: true,
            ..Scenario::new("acme")
        },
    );
    let out = output(
        &fx,
        &["acme", "note", "n1", "--body", "hi", "--format", "human"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "id: n1\ntext: hi\n");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("warning: extension `acme` could not render `acme.note` as human"),
        "{stderr}"
    );
    assert!(stderr.contains("generic rendering"), "{stderr}");
}

#[test]
fn an_operation_that_describes_its_output_is_rendered_through_its_view() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    // The view, its tree drawn and its next step spelled as the generated
    // command that runs it.
    assert_eq!(
        stdout(&fx, &["acme", "card", "c1"]),
        "## Card c1\n\nId: c1\n\n\
         └── c1 [card]\n    ├── front\n    └── back\n        └── corner\n\n\
         Next: rdm acme compose c1 --project p\n"
    );
    assert_eq!(
        stdout(&fx, &["acme", "card", "c1", "--format", "markdown"]),
        "## Card c1\n\n- **Id:** c1\n\n\
         - **c1** `card`\n  - **front**\n  - **back**\n    - **corner**\n\n\
         > **Next:** `rdm acme compose c1 --project p`\n"
    );
    // JSON is the output, and a table the generic one: neither is a view.
    assert_eq!(
        fx.run_json(&["acme", "card", "c1", "--format", "json"]),
        json!({ "id": "c1" })
    );
    let table = stdout(&fx, &["acme", "card", "c1", "--format", "table"]);
    for cell in ["Field", "Value", "id", "c1"] {
        assert!(table.contains(cell), "{cell} not in\n{table}");
    }

    // A view the extension fails falls back to the generic one.
    let fx = Fixture::new();
    trust(
        &fx,
        "acme",
        Scenario {
            fail_render: true,
            ..Scenario::new("acme")
        },
    );
    let out = output(&fx, &["acme", "card", "c1"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "id: c1\n");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("warning: extension `acme` could not describe `acme.card`'s output"),
        "{stderr}"
    );
}

#[test]
fn a_command_fails_once_its_output_is_printed_when_the_output_says_so() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    for format in ["human", "json", "table", "markdown"] {
        let out = output(&fx, &["acme", "verdict", "--bad", "--format", format]);
        assert_eq!(out.status.code(), Some(1), "{format}: {out:?}");
        let printed = String::from_utf8(out.stdout).unwrap();
        assert!(printed.contains("true"), "{format}: {printed}");
        if format == "json" {
            let printed: Value = serde_json::from_str(&printed).unwrap();
            assert_eq!(printed, json!({ "bad": true }));
        }
        assert!(
            !String::from_utf8(out.stderr).unwrap().contains("error"),
            "{format}: the failure is the status alone"
        );

        let out = output(&fx, &["acme", "verdict", "--format", format]);
        assert_eq!(out.status.code(), Some(0), "{format}: {out:?}");
        assert!(
            String::from_utf8(out.stdout).unwrap().contains("false"),
            "{format}"
        );
    }
}

#[test]
fn a_command_that_runs_without_a_plan_repo_needs_none() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    // A root that is not even a git repository.
    let bare = tempfile::TempDir::new().unwrap();
    let out = fx
        .rdm_at(bare.path())
        .args(["acme", "about", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed, json!({ "about": "fixture" }));
    // Every other command still needs one.
    let out = fx
        .rdm_at(bare.path())
        .args(["acme", "echo", "--text", "hi"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("no plan repo found"), "{stderr}");

    // In a plan repo it runs as any command does; in one too new for this
    // rdm it is refused.
    assert_eq!(
        fx.run_json(&["acme", "about", "--format", "json"]),
        json!({ "about": "fixture" })
    );
    set_min_rdm_version(fx.root.path(), "999.0.0");
    fx.rdm()
        .args(["acme", "about"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("999.0.0"));
}

#[test]
fn a_groups_own_command_runs_with_no_verb_and_its_env_default_yields() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    let json = |env: Option<&str>, args: &[&str]| {
        let mut cmd = fx.rdm();
        if let Some(value) = env {
            cmd.env("FIXTURE_SINCE", value);
        } else {
            cmd.env_remove("FIXTURE_SINCE");
        }
        let out = cmd.args(args).args(["--format", "json"]).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };

    // With neither flag, the variable stands in; with the flag it conflicts
    // with, it yields; an empty variable is unset.
    assert_eq!(
        json(Some("monday"), &["acme-meter"]),
        json!({ "since": "monday" })
    );
    assert_eq!(
        json(Some("monday"), &["acme-meter", "--span", "week"]),
        json!({ "span": "week" })
    );
    assert_eq!(
        json(Some("monday"), &["acme-meter", "--since", "friday"]),
        json!({ "since": "friday" })
    );
    assert_eq!(json(Some(""), &["acme-meter"]), json!({}));
    assert_eq!(json(None, &["acme-meter"]), json!({}));
    // The group's verbs still run.
    assert_eq!(
        json(Some("monday"), &["acme-meter", "report", "--name", "n"]),
        json!({ "name": "n" })
    );
    // Both conflicting flags, or the group's own flags before a verb, are
    // command-line errors.
    for args in [
        &["acme-meter", "--since", "a", "--span", "b"][..],
        &["acme-meter", "--span", "b", "report", "--name", "n"][..],
    ] {
        let out = output(&fx, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
    let help = stdout(&fx, &["acme-meter", "--help"]);
    assert!(help.contains("[env: FIXTURE_SINCE]"), "{help}");
    assert!(commands_in(&help).contains(&"report".to_string()), "{help}");
    assert!(
        commands_in(&stdout(&fx, &["--help"])).contains(&"acme-meter".to_string()),
        "rdm --help lists the group"
    );
}

#[test]
fn warnings_kept_on_stderr_leave_the_json_output_bare() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    for format in ["json", "human"] {
        let out = output(&fx, &["acme", "chirp", "--format", format]);
        assert!(out.status.success(), "{format}: {out:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.contains("warning: the fixture chirps"),
            "{format}: {stderr}"
        );
        if format == "json" {
            let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(printed, json!({ "chirp": "chirp" }));
        }
    }
}

#[test]
fn a_command_exits_with_its_outputs_status_once_it_is_printed() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    for format in ["human", "json", "table", "markdown"] {
        for status in [0, 3, 7] {
            let status_arg = status.to_string();
            let out = output(
                &fx,
                &["acme", "gauge", "--status", &status_arg, "--format", format],
            );
            assert_eq!(out.status.code(), Some(status), "{format}: {out:?}");
            let printed = String::from_utf8(out.stdout).unwrap();
            assert!(printed.contains(&status_arg), "{format}: {printed}");
            if format == "json" {
                let printed: Value = serde_json::from_str(&printed).unwrap();
                assert_eq!(printed, json!({ "status": status }));
            }
            assert!(
                !String::from_utf8(out.stderr).unwrap().contains("error"),
                "{format}: the status is the exit status alone"
            );
        }
    }
}

#[test]
fn a_command_asking_for_the_command_reference_receives_it() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    let printed = fx.run_json(&["acme", "catalog", "--format", "json"]);
    let commands = printed["commands"].as_array().expect("adapter.commands");
    let command_of = |operation: &str| {
        commands
            .iter()
            .find(|entry| entry["operation"] == operation)
            .unwrap_or_else(|| panic!("{operation} in {commands:?}"))["command"]
            .clone()
    };
    // The fixture's own operations, beside the commands that run them.
    assert_eq!(command_of("acme.catalog"), json!("acme catalog"));
    assert_eq!(command_of("acme.gauge"), json!("acme gauge"));
    assert_eq!(command_of("acme.meter-read"), json!("acme-meter"));
    assert_eq!(command_of("acme.hidden"), Value::Null);
    // And the built-ins'.
    assert_eq!(command_of("task.create"), json!("task create"));
    assert_eq!(command_of("doc.list"), Value::Null);
}

#[test]
fn an_operation_is_told_the_format_its_output_is_printed_in() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    let entry =
        |format: &str| json!({ "operation": "acme.output-format", "format": format }).to_string();
    for format in ["human", "json", "table", "markdown"] {
        let printed = stdout(&fx, &["acme", "output-format", "--format", format]);
        if format == "json" {
            let printed: Value = serde_json::from_str(&printed).unwrap();
            assert_eq!(printed["format"].to_string(), entry(format));
        } else {
            assert!(printed.contains(&entry(format)), "{format}: {printed}");
        }
    }
    // With no flag, the format the config resolves to.
    let printed = stdout(&fx, &["acme", "output-format"]);
    assert!(printed.contains(&entry("human")), "{printed}");
    fx.write_global("default_format = \"markdown\"\n");
    fx.run_ok(&[
        "ext",
        "trust",
        "acme",
        "--path",
        path_str(&fx.dir("bin").join("acme")),
    ]);
    let printed = stdout(&fx, &["acme", "output-format"]);
    assert!(printed.contains(&entry("markdown")), "{printed}");
}

/// The outer command's format says nothing about the output of an operation
/// it calls, so a review listed for another extension has its comments
/// located however the outer command prints.
#[test]
fn a_nested_review_list_is_located_whatever_the_outer_format() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    let started = fx.run_json(&[
        "review",
        "start",
        "--on",
        "task/t",
        "--no-edit",
        "--project",
        "p",
        "--format",
        "json",
    ]);
    let id = started["id"].as_str().unwrap();
    fx.run_ok(&[
        "review",
        "comment",
        id,
        "--quote",
        "Task.",
        "--body",
        "Say more.",
        "--no-edit",
        "--project",
        "p",
    ]);
    fx.run_ok(&[
        "review",
        "submit",
        id,
        "--verdict",
        "request-changes",
        "--no-edit",
        "--project",
        "p",
    ]);

    let nested = |format: &[&str]| -> Value {
        let mut argv = vec![
            "acme",
            "nested",
            "--op",
            "review.requests",
            "--input",
            r#"{"project":"p"}"#,
        ];
        argv.extend(format);
        let printed = stdout(&fx, &argv);
        if format.contains(&"json") {
            let printed: Value = serde_json::from_str(&printed).unwrap();
            return printed["ok"].clone();
        }
        let printed = printed
            .strip_prefix("ok: ")
            .unwrap_or_else(|| panic!("{printed}"));
        serde_json::from_str(printed).unwrap_or_else(|err| panic!("{err}: {printed}"))
    };
    let default = nested(&[]);
    assert_eq!(
        default[0]["comments"][0]["resolution"]["state"], "resolved",
        "{default}"
    );
    for format in ["human", "json"] {
        assert_eq!(nested(&["--format", format]), default, "{format}");
    }

    let called = fx.run_json(&[
        "op",
        "call",
        "review.requests",
        "--input",
        r#"{"project":"p"}"#,
    ]);
    assert_eq!(
        called[0]["comments"][0]["resolution"]["state"], "resolved",
        "{called}"
    );
}

#[test]
fn a_value_flag_prints_the_value_alone_in_every_format() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    for format in ["human", "json", "table", "markdown"] {
        let bare = |value: &[&str]| {
            let mut argv = vec!["acme", "pick-value", "--bare", "--format", format];
            argv.extend(value);
            stdout(&fx, &argv)
        };
        assert_eq!(bare(&["--value", "hi"]), "hi\n", "{format}");
        assert_eq!(bare(&["--value", "3"]), "3\n", "{format}");
        assert_eq!(bare(&["--value", "null"]), "", "{format}");
        assert_eq!(bare(&[]), "", "{format}");
    }
    // Without it, the output prints as usual.
    assert_eq!(
        fx.run_json(&["acme", "pick-value", "--value", "hi", "--format", "json"]),
        json!({ "value": "hi" })
    );
}

/// A fresh git repository with no `rdm.toml`.
fn git_root() -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    git(dir.path(), &["init", "-q"]);
    dir
}

#[test]
fn a_command_without_a_plan_repo_writes_through_the_roots_store() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    // A git root with no `rdm.toml`: the write lands there.
    let git = git_root();
    let out = fx
        .rdm_at(git.path())
        .args(["acme", "touch", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(git.path().join("notes/touch.txt")).unwrap(),
        "touched\n"
    );

    // A root that is not a git repository: nothing is written, and the
    // command fails.
    let bare = tempfile::TempDir::new().unwrap();
    let out = fx
        .rdm_at(bare.path())
        .args(["acme", "touch"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("nothing was written"), "{stderr}");
    assert_eq!(fs::read_dir(bare.path()).unwrap().count(), 0);
}

#[test]
fn an_optional_project_is_filled_in_only_when_one_resolves() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    // No `--project`, no `RDM_PROJECT` and no `default_project`: left out.
    assert_eq!(
        fx.run_json(&["acme", "pick", "--format", "json"]),
        json!({})
    );
    assert_eq!(
        fx.run_json(&["acme", "pick", "--project", "q", "--format", "json"]),
        json!({ "project": "q" })
    );
    let out = fx
        .rdm()
        .env("RDM_PROJECT", "r")
        .args(["acme", "pick", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed, json!({ "project": "r" }));
}

#[test]
fn a_body_that_requires_another_argument_is_read_only_with_it() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    // Without `--into`, piped stdin is never read as the body.
    let out = piped(&fx, &["acme", "fold", "--format", "json"], "piped\n");
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), json!({}));
    // With it, the body is read from stdin, and `--body` wins over stdin.
    let out = piped(
        &fx,
        &["acme", "fold", "--into", "i", "--format", "json"],
        "piped\n",
    );
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({ "into": "i", "body": "piped" })
    );
    let out = piped(
        &fx,
        &[
            "acme", "fold", "--into", "i", "--body", "given", "--format", "json",
        ],
        "piped\n",
    );
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({ "into": "i", "body": "given" })
    );
    // `--body` and `--no-edit` are refused without `--into`.
    for args in [
        &["acme", "fold", "--no-edit"][..],
        &["acme", "fold", "--body", "b"][..],
    ] {
        let out = output(&fx, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(
            String::from_utf8(out.stderr).unwrap().contains("--into"),
            "{args:?}"
        );
    }
    fx.run_json(&[
        "acme",
        "fold",
        "--into",
        "i",
        "--no-edit",
        "--format",
        "json",
    ]);
}

/// `rdm <args>` with `stdin` piped, asserting success: its stdout.
fn piped(fx: &Fixture, args: &[&str], stdin: &str) -> String {
    let out = fx.rdm().args(args).write_stdin(stdin).output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn an_operations_hints_state_its_whole_command_line() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    // Respelled flags, kept commas, a schema default, a value name, an
    // ignored flag and a context flag; then several values to one flag.
    let out = fx.run_json(&[
        "acme",
        "compose",
        "s1",
        "--project",
        "p",
        "--body",
        "hi",
        "--label",
        "a,b",
        "--label",
        "c",
        "--since",
        "abc",
        "--legacy",
        "--reason",
        "why",
        "--format",
        "json",
    ]);
    assert_eq!(
        out,
        json!({
            "input": {
                "project": "p", "slug": "s1", "body": "hi", "labels": ["a,b", "c"],
                "level": "low", "since": "abc"
            },
            "reason": "why",
            "body": "hi"
        })
    );
    let out = fx.run_json(&[
        "acme",
        "compose",
        "s1",
        "--project",
        "p",
        "--from",
        "x",
        "y",
        "--from",
        "z,w",
        "--level",
        "high",
        "--format",
        "json",
    ]);
    assert_eq!(out["input"]["from"], json!(["x", "y", "z", "w"]));
    assert_eq!(out["input"]["level"], "high");

    // The alias, the project from `RDM_PROJECT`, and the editor body's
    // `--no-edit`: with no `--body` and nothing piped, there is none.
    let out = fx
        .rdm()
        .env("RDM_PROJECT", "q")
        .args(["acme", "mk", "s2", "--no-edit", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        out["input"],
        json!({ "project": "q", "slug": "s2", "level": "low" })
    );
    assert_eq!(out["reason"], Value::Null);

    // An editor body is read from piped stdin when `--body` is not given,
    // and `--body` is authoritative when it is.
    let out = piped(
        &fx,
        &[
            "acme",
            "compose",
            "s3",
            "--project",
            "p",
            "--format",
            "json",
        ],
        "piped text\n",
    );
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["body"], "piped text");
    let out = piped(
        &fx,
        &[
            "acme",
            "compose",
            "s3",
            "--project",
            "p",
            "--body",
            "given",
            "--format",
            "json",
        ],
        "ignored\n",
    );
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["body"], "given");

    // A numbered flag prints only the property it names, numbered, and is
    // refused beside a structured format.
    let numbered = stdout(
        &fx,
        &[
            "acme",
            "compose",
            "s4",
            "--project",
            "p",
            "--body",
            "one\ntwo",
            "--numbered",
        ],
    );
    assert_eq!(numbered, "     1\tone\n     2\ttwo\n");
    for format in ["json", "table"] {
        let out = output(
            &fx,
            &[
                "acme",
                "compose",
                "s4",
                "--project",
                "p",
                "--numbered",
                "--format",
                format,
            ],
        );
        assert_eq!(out.status.code(), Some(1), "{format}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.contains("--numbered prints the plain numbered body"),
            "{stderr}"
        );
    }

    // Conflicting parameters are the command line's error.
    for args in [
        &[
            "acme",
            "compose",
            "s5",
            "--project",
            "p",
            "--label",
            "a",
            "--from",
            "b",
        ][..],
        &[
            "acme",
            "compose",
            "s5",
            "--project",
            "p",
            "--numbered",
            "--since",
            "x",
        ][..],
    ] {
        let out = output(&fx, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("cannot be used with")
        );
    }

    let help = stdout(&fx, &["acme", "compose", "--help"]);
    for expected in [
        "Composes a thing from its parts.",
        "<SLUG>",
        "--label <LABEL>",
        "--from <FROM>...",
        "--since <SHA>",
        "--reason <REASON>",
        "--legacy",
        "--no-edit",
        "--numbered",
        "[default: low]",
        "or piped on stdin, else written in an editor",
    ] {
        assert!(help.contains(expected), "{expected:?} not in\n{help}");
    }
    assert!(stdout(&fx, &["acme", "--help"]).contains("[alias: mk]"));
}

#[test]
fn requires_and_required_unless_hints_are_command_line_rules() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    let out = fx.run_json(&["acme", "renumber", "s1", "--to", "2", "--format", "json"]);
    assert_eq!(out, json!({ "stem": "s1", "to": 2 }));
    let out = fx.run_json(&["acme", "renumber", "--order", "a,b", "--format", "json"]);
    assert_eq!(out, json!({ "order": ["a", "b"] }));

    for (args, says) in [
        // The stem is required unless `--order` is given.
        (&["acme", "renumber"][..], "required"),
        // The stem requires `--to`, and `--to` the stem.
        (&["acme", "renumber", "s1"][..], "required"),
        (&["acme", "renumber", "--to", "2"][..], "required"),
        (
            &["acme", "renumber", "s1", "--to", "2", "--order", "a"][..],
            "cannot be used with",
        ),
    ] {
        let out = output(&fx, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains(says), "{args:?}: {stderr}");
    }
}

#[test]
fn a_command_hint_places_an_operation_at_the_top_or_nowhere() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));

    let help = stdout(&fx, &["--help"]);
    assert!(
        commands_in(&help).contains(&"acme-hello".to_string()),
        "{help}"
    );
    let out = fx.run_json(&["acme-hello", "--name", "x", "--format", "json"]);
    assert_eq!(out, json!({ "name": "x" }));
    // A flag's short spelling, apart from or joined to its value.
    for args in [["-n", "v"].as_slice(), &["-nv"], &["--name", "v"]] {
        let mut args = args.to_vec();
        args.insert(0, "acme-hello");
        args.extend(["--format", "json"]);
        assert_eq!(fx.run_json(&args), json!({ "name": "v" }), "{args:?}");
    }
    // Not a verb of its group as well.
    assert!(!commands_in(&stdout(&fx, &["acme", "--help"])).contains(&"hello".to_string()));

    // An operation placed nowhere is no command, and callable by name.
    let out = output(&fx, &["acme", "hidden"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        fx.run_json(&["op", "call", "acme.hidden", "--input", "{}"]),
        json!({})
    );
}

/// An invalid invocation: its arguments, its stdin, the exit code it
/// fails with, and what its stderr must contain.
type Case = (
    Vec<&'static str>,
    Option<&'static str>,
    i32,
    Vec<&'static str>,
);

#[test]
fn invalid_input_is_refused_naming_the_property_before_the_extension_runs() {
    let fx = Fixture::new();
    let exe = trust(&fx, "acme", Scenario::new("acme"));
    // Warm the manifest cache, so a command that does not call the
    // extension never starts it.
    fx.run_ok(&["op", "list"]);
    let started = starts(&exe);
    let before = snapshot(fx.root.path());

    let cases: Vec<Case> = vec![
        (
            vec!["acme", "greet", "World", "--project", "p", "--count", "0"],
            None,
            1,
            vec!["--count", "expected at least 1", "nothing ran"],
        ),
        (
            vec!["acme", "greet", "World", "--project", "p", "--count", "abc"],
            None,
            1,
            vec!["--count: `abc` is not an integer"],
        ),
        (
            vec![
                "acme",
                "greet",
                "World",
                "--project",
                "p",
                "--level",
                "medium",
            ],
            None,
            2,
            vec!["--level", "medium"],
        ),
        (
            vec!["acme", "greet", "--project", "p"],
            None,
            2,
            vec!["<NAME>"],
        ),
        (vec!["acme", "greet", "World"], None, 2, vec!["--project"]),
        (
            vec!["acme", "note", "n1"],
            Some(""),
            1,
            vec!["--body (property `text`)", "required property is missing"],
        ),
        (
            vec!["acme", "note", "n1", "--body", ""],
            None,
            1,
            vec!["--body (property `text`)", "at least 1 character"],
        ),
    ];
    for (args, stdin, code, expected) in cases {
        let mut cmd = fx.rdm();
        cmd.args(&args);
        if let Some(stdin) = stdin {
            cmd.write_stdin(stdin);
        }
        let out = cmd.output().unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}: {stderr}");
        for expected in expected {
            assert!(
                stderr.contains(expected),
                "{args:?}: {expected:?} not in {stderr}"
            );
        }
    }
    assert_eq!(starts(&exe), started, "the extension was started");
    assert_eq!(snapshot(fx.root.path()), before, "a refused command wrote");
}

/// `rdm <args> --help` for every derived command `rdm --help` lists (and
/// the hidden `op`), and every subcommand each lists, with the output of
/// each.
fn derived_help(fx: &Fixture) -> Vec<(Vec<String>, String)> {
    let mut commands: Vec<String> = listed_subcommands().into_iter().collect();
    commands.push("op".to_string());
    let mut helps = Vec::new();
    for command in commands {
        let help = stdout(fx, &[&command, "--help"]);
        for sub in commands_in(&help) {
            if sub == "help" {
                continue;
            }
            let sub_help = stdout(fx, &[&command, &sub, "--help"]);
            helps.push((vec![command.clone(), sub], sub_help));
        }
        helps.push((vec![command], help));
    }
    helps
}

#[test]
fn help_is_unchanged_by_a_trusted_extension_but_for_its_groups() {
    let fx = Fixture::new();
    let untrusted_root = stdout(&fx, &["--help"]);
    let untrusted = derived_help(&fx);

    trust(&fx, "acme", Scenario::new("acme"));
    let trusted_root = stdout(&fx, &["--help"]);
    assert_ne!(trusted_root, untrusted_root, "acme is listed");
    let without_acme: String = trusted_root
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("acme ")
                && !line.starts_with("acme-hello ")
                && !line.starts_with("acme-meter ")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(without_acme, untrusted_root);
    assert_eq!(derived_help(&fx), untrusted);
}

#[test]
fn derived_commands_never_build_the_host() {
    let fx = Fixture::new();
    let commands: [&[&str]; 5] = [
        &["task", "list", "--format", "json"],
        &["roadmap", "list", "--format", "json", "--project", "p"],
        &["phase", "list", "--roadmap", "r", "--project", "p"],
        &["list", "--project", "p"],
        &["backlinks", "task/t", "--project", "p"],
    ];
    let run_all = |fx: &Fixture| -> Vec<(Option<i32>, Vec<u8>, Vec<u8>)> {
        commands
            .iter()
            .map(|args| {
                let out = fx
                    .rdm()
                    .env("RDM_PROJECT", "p")
                    .args(*args)
                    .output()
                    .unwrap();
                (out.status.code(), out.stdout, out.stderr)
            })
            .collect()
    };
    let untrusted = run_all(&fx);
    assert!(untrusted.iter().all(|(code, ..)| *code == Some(0)));

    let exe = trust(&fx, "acme", Scenario::new("acme"));
    let cache = fx.dir("cache").join("rdm").join("extensions");
    if cache.exists() {
        fs::remove_dir_all(&cache).unwrap();
    }
    assert_eq!(run_all(&fx), untrusted);
    assert_eq!(starts(&exe), 0, "a derived command started the extension");
}

#[test]
fn a_group_named_like_a_derived_command_is_not_generated() {
    let fx = Fixture::new();
    let task_help = output(&fx, &["task", "--help"]);
    let task_echo = output(&fx, &["task", "echo", "--text", "hi"]);
    let task_list = output(&fx, &["task", "list", "--project", "p", "--format", "json"]);

    trust(&fx, "task", Scenario::new("task"));
    trust(&fx, "op", Scenario::new("op"));
    trust(
        &fx,
        "acme",
        Scenario {
            echo_as: vec!["acme.help".to_string()],
            ..Scenario::new("acme")
        },
    );
    trust(
        &fx,
        "aaa",
        Scenario {
            echo_as: vec!["task.list".to_string()],
            ..Scenario::new("aaa")
        },
    );

    let same = |args: &[&str], before: &Output| {
        let after = output(&fx, args);
        assert_eq!(after.status.code(), before.status.code(), "{args:?}");
        assert_eq!(after.stdout, before.stdout, "{args:?}");
        assert_eq!(after.stderr, before.stderr, "{args:?}");
    };
    same(&["task", "--help"], &task_help);
    same(&["task", "echo", "--text", "hi"], &task_echo);
    same(
        &["task", "list", "--project", "p", "--format", "json"],
        &task_list,
    );

    // Still reachable by name.
    fx.run_ok(&["op", "list"]);
    let out = fx.run_json(&["op", "call", "task.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(out["text"], "hi");
    // `task` and `op` stay the derived commands, listed once (`op` hidden).
    let root = commands_in(&stdout(&fx, &["--help"]));
    assert_eq!(root.iter().filter(|name| *name == "task").count(), 1);
    assert!(!root.contains(&"op".to_string()));

    // No `help` verb beyond clap's own.
    let acme = stdout(&fx, &["acme", "--help"]);
    let verbs = commands_in(&acme);
    assert_eq!(
        verbs.iter().filter(|verb| *verb == "help").count(),
        1,
        "{acme}"
    );
    assert!(verbs.contains(&"echo".to_string()), "{acme}");

    // `aaa` may not take the built-in's operation.
    let list = fx.run_json(&["op", "list", "--format", "json"]);
    let refusal = list["refused"]
        .as_array()
        .unwrap()
        .iter()
        .find(|refusal| refusal["extension"] == "aaa")
        .unwrap_or_else(|| panic!("aaa not refused: {list}"));
    assert_eq!(
        refusal["reason"]["reason"], "operation-conflict",
        "{refusal}"
    );
    assert_eq!(refusal["reason"]["op"], "task.list", "{refusal}");
    assert_eq!(refusal["reason"]["owner"], "tasks", "{refusal}");

    // `rdm ext doctor` names each operation that is not a command, and why.
    let out = output(&fx, &["ext", "doctor", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1), "aaa failed");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let skipped = |name: &str, op: &str| -> String {
        let entry = doctor_entry(&report, name);
        assert_eq!(entry["ok"], true, "{entry}");
        entry["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .find(|skip| skip["op"] == op)
            .unwrap_or_else(|| panic!("{op} not skipped: {entry}"))["message"]
            .as_str()
            .unwrap()
            .to_string()
    };
    for (name, op, why) in [
        ("task", "task.echo", "rdm task"),
        ("op", "op.echo", "`op` is a reserved command name"),
        ("acme", "acme.help", "`help` is a reserved command name"),
    ] {
        let message = skipped(name, op);
        assert!(message.contains(why), "{message}");
        assert!(
            message.contains(&format!("rdm op call {op} --input")),
            "{message}"
        );
    }
    let acme = doctor_entry(&report, "acme");
    assert!(
        acme["commands"]
            .as_array()
            .unwrap()
            .contains(&json!({ "op": "acme.echo", "command": "acme echo" })),
        "{acme}"
    );
    let aaa = doctor_entry(&report, "aaa");
    assert_eq!(aaa["ok"], false, "{aaa}");
    assert_eq!(aaa["refusal"]["reason"], "operation-conflict", "{aaa}");
    assert_eq!(aaa["refusal"]["op"], "task.list", "{aaa}");

    let out = output(&fx, &["ext", "doctor"]);
    let human = String::from_utf8(out.stdout).unwrap();
    assert!(
        human.contains("  acme.help is not a command: its verb `help` is a reserved command name"),
        "{human}"
    );
}

/// `rdm ext doctor --format json`'s entry for extension `name`.
fn doctor_entry<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {report}"))
}

#[test]
fn generated_commands_start_only_their_extension() {
    let fx = Fixture::new();
    let acme = trust(&fx, "acme", Scenario::new("acme"));
    let beta = trust(&fx, "beta", Scenario::new("beta"));
    fx.run_ok(&["op", "list"]);
    let (acme_before, beta_before) = (starts(&acme), starts(&beta));

    fx.run_ok(&["acme", "echo", "--text", "hi"]);
    assert_eq!(starts(&acme), acme_before + 1);
    assert_eq!(starts(&beta), beta_before);

    fx.run_ok(&["--help"]);
    assert_eq!(starts(&acme), acme_before + 1);
    assert_eq!(starts(&beta), beta_before);
}

#[test]
fn a_generated_command_is_refused_like_any_repo_command() {
    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    fx.set_rdm_toml_extra("[extensions.required]\nzzz = \"^1\"\n");
    fx.rdm()
        .args(["acme", "echo", "--text", "hi"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(HEADING))
        .stderr(predicate::str::contains("zzz ^1"));
    fx.rdm()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("acme"));
    fx.rdm()
        .args(["acme", "echo", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--text"));

    let fx = Fixture::new();
    trust(&fx, "acme", Scenario::new("acme"));
    set_min_rdm_version(fx.root.path(), "999.0.0");
    let before = snapshot(fx.root.path());
    fx.rdm()
        .args(["acme", "store-write", "--id", "z"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("999.0.0"));
    assert_eq!(snapshot(fx.root.path()), before);
}

/// Sets the plan repo's `min_rdm_version` to `version`.
fn set_min_rdm_version(root: &Path, version: &str) {
    let path = root.join("rdm.toml");
    let mut contents: String = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with("min_rdm_version"))
        .map(|line| format!("{line}\n"))
        .collect();
    contents.push_str(&format!("\nmin_rdm_version = \"{version}\"\n"));
    fs::write(path, contents).unwrap();
}

#[test]
fn rdm_commit_delivers_post_commit_to_a_subscribed_executable() {
    use rdm_host::{EventDetail, EventName, Subscription};

    let fx = Fixture::new();
    let exe = trust(
        &fx,
        "acme",
        Scenario {
            subscriptions: vec![Subscription {
                event: EventName::PostCommit,
                kinds: vec!["task".to_string()],
                detail: EventDetail::Refs,
            }],
            ..Scenario::new("acme")
        },
    );
    // Cache the manifest, so building the host starts nothing.
    fx.run_ok(&["op", "list"]);
    fx.run_ok(&[
        "task",
        "update",
        "t",
        "--title",
        "T2",
        "--no-edit",
        "--project",
        "p",
    ]);
    let before = starts(&exe);

    fx.run_ok(&["commit", "-m", "land the task"]);
    assert_eq!(
        starts(&exe),
        before + 1,
        "`rdm commit` delivered post-commit to the subscriber"
    );
}
