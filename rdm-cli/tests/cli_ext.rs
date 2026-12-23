//! Executable extensions under the trust policy: an executable runs only
//! once the user's global config trusts it by path — never because it is on
//! `PATH` or a plan repo names it — replacing it at that path needs no
//! re-trust, and `rdm ext doctor` starts each trusted extension and reports
//! its manifest or why it failed. A plan repo requiring an extension this
//! machine does not provide refuses every command but `rdm ext`.
//!
//! Every test runs `rdm` with its own `HOME` and XDG config, cache and data
//! directories, and its own copies of the fixture executable, each with its
//! own scenario and start log, so no test touches the real user config or
//! cache, or shares a process with another.

#[path = "support/every_command.rs"]
mod every_command;
#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "common/sandbox.rs"]
mod sandbox;

use std::collections::BTreeSet;
use std::fs;
use std::time::{Duration, SystemTime};

use predicates::prelude::*;
use rdm_devtools::ext_fixture::{Misbehave, Scenario};
use rdm_host::{EventDetail, EventName, Subscription};
use serde_json::{Value, json};
use tempfile::TempDir;

use every_command::{listed_subcommands, refusal_table, snapshot, tree};
use ext_fixture::{
    Fixture, acme, fixture_exe, log_of, path_str, starts, trust_acme, trusted_acme, versioned,
    write_scenario,
};

#[test]
fn an_executable_on_path_never_runs_untrusted() {
    let fx = Fixture::new();
    let exe = fx.install("rdm-ext-fx", Scenario::new("fx"));

    let out = fx
        .rdm_with_bin_on_path()
        .args(["op", "list", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        list["operations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|op| !op["name"].as_str().unwrap().starts_with("fx.")),
        "{list}"
    );
    assert_eq!(list["refused"], json!([]));

    fx.rdm_with_bin_on_path()
        .args(["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#])
        .assert()
        .failure()
        .stderr(predicate::str::contains("fx.echo"))
        .stderr(predicate::str::contains("rdm op list"));
    fx.rdm_with_bin_on_path()
        .args(["task", "list", "--project", "p"])
        .assert()
        .success();
    assert!(!log_of(&exe).exists(), "the untrusted executable ran");
}

#[test]
fn a_relative_trusted_path_is_never_looked_up_on_path() {
    let fx = Fixture::new();
    let exe = fx.install("rdm-ext-fx", Scenario::new("fx"));
    fx.write_global("[extensions.trusted.fx]\npath = \"rdm-ext-fx\"\n");

    let out = fx
        .rdm_with_bin_on_path()
        .args(["op", "list", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("warning"), "{stderr}");
    assert!(stderr.contains("extensions.trusted.fx.path"), "{stderr}");
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        list["operations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|op| !op["name"].as_str().unwrap().starts_with("fx.")),
        "{list}"
    );
    assert!(!log_of(&exe).exists(), "a relative path was looked up");

    // `rdm ext trust` makes a relative path absolute against the working
    // directory, and refuses it when nothing is there.
    fs::remove_file(fx.global_config()).unwrap();
    let cwd = TempDir::new().unwrap();
    let checked = fs::canonicalize(cwd.path()).unwrap().join("rdm-ext-fx");
    fx.rdm_with_bin_on_path()
        .current_dir(cwd.path())
        .args(["ext", "trust", "fx", "--path", "rdm-ext-fx"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(path_str(&checked)));
    assert!(!fx.global_config().exists());
    assert!(!log_of(&exe).exists());
}

#[test]
fn trusting_by_path_makes_it_run() {
    let fx = Fixture::new();
    let exe = fx.install("fx", Scenario::new("fx"));

    let out = fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&exe)]);
    assert!(out.contains("Trusted fx"), "{out}");
    assert!(out.contains("your authority"), "{out}");
    let global: toml::Table = fs::read_to_string(fx.global_config())
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        global["extensions"]["trusted"]["fx"]["path"].as_str(),
        Some(path_str(&exe))
    );
    assert_eq!(starts(&exe), 0, "trusting started it");

    assert!(
        fx.operations()
            .contains(&("fx.echo".to_string(), "fx".to_string()))
    );
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(output["text"], "hi");
    let cached: Vec<_> = fs::read_dir(fx.dir("cache").join("rdm").join("extensions"))
        .unwrap()
        .collect();
    assert_eq!(cached.len(), 1, "one cache entry");
    let before = starts(&exe);
    fx.operations();
    assert_eq!(starts(&exe), before, "listing again read the cache");

    let out = fx.run_ok(&["ext", "untrust", "fx"]);
    assert!(out.contains("fx"), "{out}");
    let global: toml::Table = fs::read_to_string(fx.global_config())
        .unwrap()
        .parse()
        .unwrap();
    assert!(global.get("extensions").is_none(), "{global}");
    assert!(
        fx.operations()
            .iter()
            .all(|(name, _)| !name.starts_with("fx."))
    );
    fx.rdm()
        .args(["ext", "untrust", "fx"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("'fx' is not trusted"));
}

#[test]
fn a_hand_written_trust_entry_runs() {
    let fx = Fixture::new();
    let exe = fx.install("fx", Scenario::new("fx"));
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(output["text"], "hi");
    assert!(starts(&exe) >= 1);
}

#[test]
fn trust_records_the_path_as_given() {
    let fx = Fixture::new();
    let target = fx.install("fx-1.0", Scenario::new("fx"));
    let link = fx.dir("bin").join("fx");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    // The fixture reads the scenario beside the path it was run as, which
    // is the link or its target depending on the platform.
    write_scenario(&link, Scenario::new("fx"));

    fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&link)]);
    let list = fx.run_json(&["ext", "list", "--format", "json"]);
    assert_eq!(
        list,
        json!({ "extensions": [{ "name": "fx", "path": path_str(&link), "required": null }] })
    );
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(output["text"], "hi");
}

#[test]
fn replacing_a_trusted_executable_needs_no_retrust() {
    let fx = Fixture::new();
    let exe = fx.install("fx", versioned("fx", "1.0.0"));
    fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&exe)]);
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"one"}"#]);
    assert_eq!(output["text"], "one");
    let config = fs::read(fx.global_config()).unwrap();

    // A package manager's upgrade: a new file renamed over the old one,
    // with a later modification time.
    let staged = fx.dir("bin").join("fx.new");
    fs::copy(fixture_exe(), &staged).unwrap();
    let later = fs::metadata(&exe).unwrap().modified().unwrap() + Duration::from_secs(10);
    fs::File::options()
        .write(true)
        .open(&staged)
        .unwrap()
        .set_modified(later.max(SystemTime::now() + Duration::from_secs(10)))
        .unwrap();
    write_scenario(&exe, versioned("fx", "1.1.0"));
    fs::rename(&staged, &exe).unwrap();

    let report = fx.run_json(&["ext", "doctor", "--format", "json"]);
    let entry = &report["extensions"][0];
    assert_eq!(entry["name"], "fx", "{report}");
    assert_eq!(entry["ok"], true, "{report}");
    assert_eq!(entry["manifest"]["version"], "1.1.0", "{report}");
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"two"}"#]);
    assert_eq!(output["text"], "two");
    assert_eq!(fs::read(fx.global_config()).unwrap(), config);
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
fn doctor_reports_each_manifest_or_failure() {
    let fx = Fixture::new();
    let good = fx.install("good", versioned("good", "1.0.0"));
    let broken = fx.install(
        "broken",
        Scenario {
            fail_start: true,
            ..Scenario::new("broken")
        },
    );
    let gone = fx.install("gone", Scenario::new("gone"));
    let mismatch = fx.install("mismatch", Scenario::new("other"));
    for (name, exe) in [
        ("good", &good),
        ("broken", &broken),
        ("gone", &gone),
        ("mismatch", &mismatch),
    ] {
        fx.run_ok(&["ext", "trust", name, "--path", path_str(exe)]);
    }
    fs::remove_file(&gone).unwrap();

    let out = fx
        .rdm()
        .args(["ext", "doctor", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["extensions"].as_array().unwrap().len(), 4);

    let entry = doctor_entry(&report, "good");
    assert_eq!(entry["ok"], true, "{entry}");
    assert_eq!(entry["path"], path_str(&good));
    assert_eq!(entry["manifest"]["name"], "good");
    assert_eq!(entry["manifest"]["version"], "1.0.0");
    assert!(
        entry["manifest"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["name"] == "good.echo"),
        "{entry}"
    );

    let entry = doctor_entry(&report, "broken");
    assert_eq!(entry["ok"], false, "{entry}");
    assert_eq!(entry["refusal"]["reason"], "manifest-failed", "{entry}");
    assert_eq!(
        entry["refusal"]["code"], "host.initialize-failed",
        "{entry}"
    );
    assert!(entry["message"].as_str().is_some(), "{entry}");

    let entry = doctor_entry(&report, "gone");
    assert_eq!(entry["ok"], false, "{entry}");
    assert_eq!(entry["refusal"]["reason"], "manifest-failed", "{entry}");
    assert_eq!(
        entry["refusal"]["code"], "host.executable-not-found",
        "{entry}"
    );

    let entry = doctor_entry(&report, "mismatch");
    assert_eq!(entry["ok"], false, "{entry}");
    assert_eq!(entry["refusal"]["reason"], "name-mismatch", "{entry}");
    assert_eq!(entry["refusal"]["found"], "other", "{entry}");

    let out = fx.rdm().args(["ext", "doctor"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let human = String::from_utf8(out.stdout).unwrap();
    for line in [
        "good  ok  1.0.0",
        "broken  failed",
        "gone  failed",
        "was not found",
        "mismatch  failed",
        "names it `other`",
        "rename it in its manifest",
    ] {
        assert!(human.contains(line), "{line:?} not in\n{human}");
    }

    for name in ["broken", "gone", "mismatch"] {
        fx.run_ok(&["ext", "untrust", name]);
    }
    fx.run_ok(&["ext", "doctor"]);
}

#[test]
fn doctor_starts_an_extension_even_when_its_manifest_is_cached() {
    let fx = Fixture::new();
    let good = fx.install("good", Scenario::new("good"));
    fx.run_ok(&["ext", "trust", "good", "--path", path_str(&good)]);
    assert!(
        fx.operations()
            .contains(&("good.echo".to_string(), "good".to_string()))
    );
    // The executable is untouched, so its cache entry still matches; only
    // what it does when started changes.
    write_scenario(
        &good,
        Scenario {
            fail_start: true,
            ..Scenario::new("good")
        },
    );
    assert!(
        fx.operations()
            .contains(&("good.echo".to_string(), "good".to_string())),
        "listing serves the cached manifest"
    );
    let before = starts(&good);

    let out = fx
        .rdm()
        .args(["ext", "doctor", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let entry = doctor_entry(&report, "good");
    assert_eq!(entry["ok"], false, "{report}");
    assert_eq!(entry["refusal"]["code"], "host.initialize-failed");
    assert_eq!(starts(&good), before + 1, "doctor started it");
}

/// The refusal's heading, which `rdm ext` never prints.
const HEADING: &str = "requires extensions this machine does not provide";

/// Asserts `stderr` is the refusal for `fx` (untrusted), `gone` (trusted
/// at a deleted path) and `old` (trusted at 1.0.0), all `^1` but `old`'s
/// `^2`.
fn assert_refusal(stderr: &str, args: &[String]) {
    assert!(stderr.contains(HEADING), "{args:?}: {stderr}");
    for (name, range) in [("fx", "^1"), ("gone", "^1"), ("old", "^2")] {
        assert!(
            stderr.contains(&format!("{name} {range}: ")),
            "{args:?}: no {name} {range} in {stderr}"
        );
        assert!(
            stderr.contains(&format!("rdm ext trust {name} --path")),
            "{args:?}: no trust command for {name} in {stderr}"
        );
    }
    assert!(
        stderr.contains("fx ^1: not trusted on this machine"),
        "{args:?}: {stderr}"
    );
    assert!(stderr.contains("1.0.0"), "{args:?}: {stderr}");
    assert!(stderr.contains("not found"), "{args:?}: {stderr}");
}

#[test]
fn every_command_but_ext_refuses_unmet_requirements() {
    let fx = Fixture::new();
    let gone = fx.install("gone", Scenario::new("gone"));
    let old = fx.install("old", versioned("old", "1.0.0"));
    fx.run_ok(&["ext", "trust", "gone", "--path", path_str(&gone)]);
    fx.run_ok(&["ext", "trust", "old", "--path", path_str(&old)]);
    fs::remove_file(&gone).unwrap();
    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"^1\"\ngone = \"^1\"\nold = \"^2\"\n");

    let other = TempDir::new().unwrap();
    let mut table = refusal_table(&other.path().join("clone"));
    let covered: BTreeSet<String> = table.iter().map(|(c, _)| c.to_string()).collect();
    let uncovered: BTreeSet<String> = listed_subcommands().difference(&covered).cloned().collect();
    assert_eq!(uncovered, BTreeSet::from(["ext".to_string()]));
    // `op` is hidden from `--help`, so the completeness check cannot see
    // it; it builds the extension host itself, so it is covered here.
    table.push(("op", vec!["op".into(), "list".into()]));
    table.push((
        "op",
        vec![
            "op".into(),
            "call".into(),
            "fx.echo".into(),
            "--input".into(),
            r#"{"text":"hi"}"#.into(),
        ],
    ));

    let before = snapshot(fx.root.path());
    for (_, args) in &table {
        let out = fx.rdm().args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?} succeeded");
        assert_refusal(&String::from_utf8(out.stderr).unwrap(), args);
    }
    assert_eq!(snapshot(fx.root.path()), before, "a refused command wrote");
    assert!(!other.path().join("clone").exists(), "bootstrap cloned");

    // Commands that never open a plan repo, and `rdm ext`, are exempt.
    fx.rdm().arg("--version").assert().success();
    fx.rdm().arg("--help").assert().success();
    fx.rdm().args(["task", "--help"]).assert().success();
    fx.rdm()
        .args(["ext", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("fx"))
        .stdout(predicate::str::contains("not trusted"));
    let out = fx.rdm().args(["ext", "doctor"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    for (name, range) in [("fx", "^1"), ("gone", "^1"), ("old", "^2")] {
        assert!(
            stdout.contains(&format!("required {name} {range}: ")),
            "{stdout}"
        );
        assert!(
            stdout.contains(&format!("rdm ext trust {name} --path")),
            "{stdout}"
        );
    }
    assert!(!stderr.contains(HEADING), "{stderr}");
    // Bare `cost` needs no plan repo, but a generated command opens the
    // root it resolves, so an unmet requirement refuses it too, even with a
    // session to report.
    let out = fx
        .rdm()
        .env(
            "CLAUDE_CODE_SESSION_ID",
            "00000000-0000-4000-8000-000000000000",
        )
        .arg("cost")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_refusal(&String::from_utf8(out.stderr).unwrap(), &["cost".into()]);
    assert_eq!(snapshot(fx.root.path()), before, "an exempt command wrote");
}

#[test]
fn a_repo_naming_an_extension_cannot_make_it_run() {
    let fx = Fixture::new();
    let on_path = fx.install("rdm-ext-fx", Scenario::new("fx"));
    let at_bin = fx.install("fx", Scenario::new("fx"));
    let ran = || log_of(&on_path).exists() || log_of(&at_bin).exists();

    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"^1\"\n");
    fx.rdm_with_bin_on_path()
        .args(["task", "list", "--project", "p"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "fx ^1: not trusted on this machine",
        ))
        .stderr(predicate::str::contains("rdm ext trust fx --path"));
    assert!(!ran(), "a required extension ran untrusted");

    for (extra, error) in [
        (
            format!("[extensions.trusted.fx]\npath = {:?}\n", path_str(&at_bin)),
            "'extensions.trusted' is not allowed in rdm.toml",
        ),
        (
            format!(
                "[extensions.required]\nfx = {{ path = {:?} }}\n",
                path_str(&at_bin)
            ),
            "for 'extensions.required.fx'",
        ),
    ] {
        fx.set_rdm_toml_extra(&extra);
        for args in [&["task", "list", "--project", "p"][..], &["op", "list"][..]] {
            fx.rdm_with_bin_on_path()
                .args(args)
                .assert()
                .failure()
                .stderr(predicate::str::contains(error))
                .stderr(predicate::str::contains("rdm ext trust"));
        }
        fx.rdm_with_bin_on_path()
            .args(["ext", "list"])
            .assert()
            .success()
            .stderr(predicate::str::contains("warning"));
        assert!(!ran(), "a repo's path ran: {extra}");
    }
}

/// Runs a reading and a writing command, returning each one's success and
/// stdout.
fn read_and_write(fx: &Fixture) -> Vec<(bool, String)> {
    [
        &["task", "list", "--format", "json", "--project", "p"][..],
        &[
            "task",
            "create",
            "new",
            "--title",
            "N",
            "--body",
            "B",
            "--no-edit",
            "--format",
            "json",
            "--project",
            "p",
        ][..],
        &["task", "list", "--format", "json", "--project", "p"][..],
    ]
    .iter()
    .map(|args| {
        let out = fx.rdm().args(*args).output().unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(!stderr.contains(HEADING), "{args:?}: {stderr}");
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    })
    .collect()
}

#[test]
fn trusting_a_required_extension_lifts_the_refusal() {
    let plain = Fixture::new();
    let fx = Fixture::new();
    let exe = fx.install("fx", Scenario::new("fx"));
    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"^1\"\n");
    fx.rdm()
        .args(["task", "list", "--project", "p"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(HEADING));

    fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&exe)]);
    let expected = read_and_write(&plain);
    assert!(expected.iter().all(|(ok, _)| *ok), "{expected:?}");
    assert_eq!(read_and_write(&fx), expected);
}

#[test]
fn a_malformed_requirement_refuses() {
    let fx = Fixture::new();
    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"latest\"\n");
    let before = snapshot(fx.root.path());
    fx.rdm()
        .args(["roadmap", "list", "--project", "p"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "invalid value 'latest' for 'extensions.required.fx'",
        ));
    fx.rdm()
        .args(["ext", "list"])
        .assert()
        .success()
        .stderr(predicate::str::contains("extensions.required.fx"));
    assert_eq!(snapshot(fx.root.path()), before);
}

/// What `ext doctor --format json` reports for required extension `name`;
/// the doctor fails, since a requirement is unmet.
fn doctor_requirement(fx: &Fixture, name: &str) -> Value {
    let out = fx
        .rdm()
        .args(["ext", "doctor", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    report["required"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("no requirement {name} in {report}"))
        .clone()
}

#[test]
fn a_builtin_out_of_range_is_named_as_the_cause() {
    let fx = Fixture::new();
    fx.set_rdm_toml_extra("[extensions.required]\ntasks = \"^99\"\n");
    let out = fx
        .rdm()
        .args(["roadmap", "list", "--project", "p"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains(HEADING), "{stderr}");
    assert!(
        stderr.contains("tasks ^99: the built-in is version "),
        "{stderr}"
    );
    assert!(stderr.contains("a built-in wins"), "{stderr}");
    assert!(!stderr.contains("rdm ext trust tasks"), "{stderr}");

    let entry = doctor_requirement(&fx, "tasks");
    assert_eq!(entry["ok"], false);
    assert!(
        entry["message"]
            .as_str()
            .unwrap()
            .contains("the built-in is version "),
        "{entry}"
    );
    assert_eq!(entry["trust"], Value::Null);
}

#[test]
fn a_builtin_shadowing_a_trusted_executable_is_named_as_the_cause() {
    let fx = Fixture::new();
    // The trusted executable would meet the requirement, were it started.
    let exe = fx.install("tasks", versioned("tasks", "99.0.0"));
    fx.rdm()
        .args(["ext", "trust", "tasks", "--path", path_str(&exe)])
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "warning: `tasks` is a built-in extension of this rdm",
        ));
    let fx_exe = fx.install("fx", Scenario::new("fx"));
    fx.rdm()
        .args(["ext", "trust", "fx", "--path", path_str(&fx_exe)])
        .assert()
        .success()
        .stderr(predicate::str::contains("warning").not());
    fx.set_rdm_toml_extra("[extensions.required]\ntasks = \"^99\"\n");

    let out = fx
        .rdm()
        .args(["roadmap", "list", "--project", "p"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("tasks ^99: the built-in is version "),
        "{stderr}"
    );
    assert!(!stderr.contains(path_str(&exe)), "{stderr}");
    assert!(!stderr.contains("trusted at"), "{stderr}");
    assert!(!stderr.contains("rdm ext trust tasks"), "{stderr}");

    let entry = doctor_requirement(&fx, "tasks");
    let message = entry["message"].as_str().unwrap();
    assert!(message.contains("the built-in is version "), "{entry}");
    assert!(!message.contains(path_str(&exe)), "{entry}");
    assert_eq!(entry["trust"], Value::Null);
    assert_eq!(starts(&exe), 0, "the shadowed executable was started");
}

#[cfg(feature = "ext-agent-config")]
#[test]
fn trusting_an_executable_as_agent_config_warns_it_is_a_builtin() {
    let fx = Fixture::new();
    let exe = fx.install("agent-config", Scenario::new("agent-config"));
    fx.rdm()
        .args(["ext", "trust", "agent-config", "--path", path_str(&exe)])
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "warning: `agent-config` is a built-in extension of this rdm",
        ));
}

/// `rdm ext list --format json`'s entry for `name`, if it lists one.
fn listed_extension(fx: &Fixture, name: &str) -> Option<Value> {
    let mut cmd = fx.rdm();
    cmd.args(["ext", "list", "--format", "json"]);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    list["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .cloned()
}

#[test]
fn a_gates_enabled_repo_requires_the_gates_extension() {
    let fx = Fixture::new();
    assert_eq!(
        listed_extension(&fx, "gates"),
        None,
        "a repo with the gate off requires no gates extension"
    );

    fx.set_rdm_toml_extra("[gates]\nreviewed = true\n");
    assert_eq!(
        listed_extension(&fx, "gates"),
        Some(json!({ "name": "gates", "path": null, "required": "*" }))
    );
    // The compiled-in built-in meets the requirement, so commands run.
    fx.rdm().args(["project", "list"]).assert().success();
}

/// The input of `acme-dag.set-field` giving `field` of task `t` the value
/// `value`.
fn set_field(field: &str, value: Value) -> String {
    set_field_of("task/t", field, value)
}

/// [`set_field`], of document `doc`.
fn set_field_of(doc: &str, field: &str, value: Value) -> String {
    json!({ "project": "p", "doc": doc, "field": field, "value": value }).to_string()
}

/// Has the trusted `acme-dag` give `field` of task `t` the value `value`.
fn acme_sets(fx: &Fixture, field: &str, value: Value) {
    acme_sets_of(fx, "task/t", field, value);
}

/// [`acme_sets`], of document `doc`.
fn acme_sets_of(fx: &Fixture, doc: &str, field: &str, value: Value) {
    let input = set_field_of(doc, field, value);
    fx.run_json(&["op", "call", "acme-dag.set-field", "--input", &input]);
}

/// The text of task `t`'s file.
fn task_text(fx: &Fixture) -> String {
    fs::read_to_string(fx.root.path().join("projects/p/tasks/t.md")).unwrap()
}

#[test]
fn an_invalid_contributed_value_is_refused() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    acme_sets(&fx, "acme_weight", json!(3));
    let before = task_text(&fx);
    for (field, value, problem) in [
        ("acme_weight", json!("soon"), "expected integer"),
        ("acme_blocks", json!(["rdm:task/t", "t2"]), "t2"),
    ] {
        fx.rdm()
            .args(["op", "call", "acme-dag.set-field", "--input"])
            .arg(set_field(field, value))
            .assert()
            .failure()
            .stderr(
                predicate::str::contains(field)
                    .and(predicate::str::contains("acme-dag"))
                    .and(predicate::str::contains(problem)),
            );
        assert_eq!(task_text(&fx), before, "{field}");
    }
}

#[test]
fn task_show_includes_contributed_fields_in_every_format() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    acme_sets(&fx, "acme_blocks", json!(["rdm:task/t", "rdm:phase/r/one"]));
    acme_sets(&fx, "acme_weight", json!(3));
    // An undeclared key, written by hand.
    let path = fx.root.path().join("projects/p/tasks/t.md");
    let text = task_text(&fx).replacen("---\n", "---\nmystery: enigma\n", 1);
    fs::write(&path, text).unwrap();

    let show = |format: &str| {
        let shown = fx.run_ok(&["task", "show", "t", "--project", "p", "--format", format]);
        assert!(!shown.contains("mystery"), "{format}: {shown}");
        assert!(!shown.contains("enigma"), "{format}: {shown}");
        shown
    };
    for format in ["human", "table", "markdown"] {
        let shown = show(format);
        for part in [
            "acme_blocks (acme-dag)",
            "rdm:task/t, rdm:phase/r/one",
            "acme_weight (acme-dag)",
        ] {
            assert!(shown.contains(part), "{format}: {shown}");
        }
    }
    let shown: Value = serde_json::from_str(&show("json")).unwrap();
    assert_eq!(
        shown["contributed"],
        json!([
            { "extension": "acme-dag", "field": "acme_blocks",
              "value": ["rdm:task/t", "rdm:phase/r/one"] },
            { "extension": "acme-dag", "field": "acme_weight", "value": 3 },
        ])
    );
}

/// Task `slug` of project `p`, created with nothing in it.
fn create_task(fx: &Fixture, slug: &str) {
    let create = ["task", "create", slug, "--title", slug, "--body", "Task."];
    fx.run_ok(&[&create[..], &["--no-edit", "--project", "p"]].concat());
}

#[test]
fn each_show_command_includes_its_documents_contributed_field() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    let json = |args: &[&str]| {
        let scope = ["--project", "p", "--format", "json"];
        fx.run_json(&[args, &scope].concat())
    };
    let plan = ["plan", "create", "how", "--implements", "phase/r/one"];
    json(&[&plan[..], &["--title", "How", "--body", "So.", "--no-edit"]].concat());
    let start = ["review", "start", "--on", "task/t", "--author", "ann"];
    let review = json(&[&start[..], &["--no-edit"]].concat())["id"].take();
    let review = review.as_str().unwrap();
    let record = ["run", "record", "--driver", "autopilot", "--task", "t"];
    let run = json(&record)["id"].take();
    let run = run.as_str().unwrap();

    let shows: [(String, &[&str]); 6] = [
        ("task/t".to_string(), &["task", "show", "t"]),
        ("roadmap/r".to_string(), &["roadmap", "show", "r"]),
        (
            "phase/r/one".to_string(),
            &["phase", "show", "1", "--roadmap", "r"],
        ),
        ("plan/how".to_string(), &["plan", "show", "how"]),
        (format!("review/{review}"), &["review", "show", review]),
        (format!("run/{run}"), &["run", "show", run]),
    ];
    // A weight of its own for each, so none can show another's.
    for (weight, (doc, _)) in shows.iter().enumerate() {
        acme_sets_of(&fx, doc, "acme_weight", json!(weight));
    }
    let shown: Vec<(&str, Value)> = shows
        .iter()
        .map(|(doc, show)| (doc.as_str(), json(show)["contributed"].take()))
        .collect();
    let expected: Vec<(&str, Value)> = shows
        .iter()
        .enumerate()
        .map(|(weight, (doc, _))| {
            let field = json!({ "extension": "acme-dag", "field": "acme_weight", "value": weight });
            (doc.as_str(), json!([field]))
        })
        .collect();
    assert_eq!(shown, expected);
}

#[test]
fn a_changed_tasks_output_includes_its_contributed_field() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    create_task(&fx, "twin");
    acme_sets(&fx, "acme_weight", json!(3));
    acme_sets_of(&fx, "task/twin", "acme_weight", json!(5));
    let call =
        |op: &str, input: Value| fx.run_json(&["op", "call", op, "--input", &input.to_string()]);
    let weighs =
        |weight: u32| json!([{ "extension": "acme-dag", "field": "acme_weight", "value": weight }]);

    let update = json!({ "project": "p", "slug": "t", "priority": "high" });
    let updated = call("task.update", update);
    assert_eq!(updated["task"]["contributed"], weighs(3), "{updated}");
    // The survivor's own value, not the merged task's.
    let merge = json!({ "project": "p", "survivor": "t", "from": ["twin"] });
    let merged = call("task.merge", merge);
    assert_eq!(merged["survivor"]["contributed"], weighs(3), "{merged}");
}

#[test]
fn a_promoted_tasks_contributed_value_is_checked_as_the_phases() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    let path = fx.root.path().join("projects/p/tasks/t.md");
    let weighing = |weight: &str| {
        let text = task_text(&fx);
        let lines = text.lines().filter(|line| !line.starts_with("acme_weight"));
        let text: String = lines.map(|line| format!("{line}\n")).collect();
        let entry = format!("---\nacme_weight: {weight}\n");
        fs::write(&path, text.replacen("---\n", &entry, 1)).unwrap();
    };
    let promote = ["promote", "t", "--roadmap-slug", "r2", "--project", "p"];
    weighing("soon");
    let refused = fx.rdm().args(promote).assert().failure();
    refused.stderr(predicate::str::contains("acme_weight"));
    assert!(path.exists());
    weighing("3");
    fx.run_ok(&promote);
    let phase = ["phase", "show", "1", "--roadmap", "r2", "--project", "p"];
    let shown = fx.run_ok(&phase);
    assert!(shown.contains("acme_weight (acme-dag)"), "{shown}");
}

#[test]
fn a_first_party_command_knows_a_trusted_extensions_fields_without_starting_it() {
    let fx = Fixture::new();
    let exe = trusted_acme(&fx);
    let path = fx.root.path().join("projects/p/tasks/t.md");
    let text = task_text(&fx).replacen("---\n", "---\nacme_weight: 3\n", 1);
    fs::write(&path, text).unwrap();
    // The first reads the manifest from the extension, the rest from the
    // cache.
    for _ in 0..2 {
        let shown = fx.run_ok(&["task", "show", "t", "--project", "p"]);
        assert!(shown.contains("acme_weight (acme-dag)"), "{shown}");
        assert_eq!(starts(&exe), 1);
    }
    let update = ["task", "update", "t", "--priority", "high"];
    fx.run_ok(&[&update[..], &["--no-edit", "--project", "p"]].concat());
    assert_eq!(starts(&exe), 1);

    // One that is gone costs its fields, not the command.
    fs::remove_file(&exe).unwrap();
    let shown = fx.run_ok(&["task", "show", "t", "--project", "p"]);
    assert!(!shown.contains("acme"), "{shown}");
}

/// Asserts that a trusted `acme-dag` of `scenario` is refused, for a reason
/// containing `reason`, and that no command knows its fields then: `rdm task
/// show` leaves `acme_weight` out, as `task.show` called on the full host
/// does, and `rdm promote` writes a value its schema would refuse.
fn assert_refused_with_its_fields(scenario: Scenario, reason: &str) {
    let fx = Fixture::new();
    trust_acme(&fx, scenario);
    let refused = fx.run_json(&["op", "list", "--format", "json"])["refused"].take();
    assert_eq!(refused[0]["extension"], "acme-dag", "{refused}");
    assert!(refused.to_string().contains(reason), "{refused}");

    let path = fx.root.path().join("projects/p/tasks/t.md");
    let text = task_text(&fx).replacen("---\n", "---\nacme_weight: soon\n", 1);
    fs::write(&path, text).unwrap();
    for format in ["human", "json"] {
        let shown = fx.run_ok(&["task", "show", "t", "--project", "p", "--format", format]);
        assert!(!shown.contains("acme"), "{reason}: {format}: {shown}");
    }
    let input = r#"{"project":"p","slug":"t"}"#;
    let called = fx.run_json(&["op", "call", "task.show", "--input", input]);
    assert_eq!(called["contributed"], Value::Null, "{reason}");

    // The value is new to the phase, so its schema would be asked.
    fx.run_ok(&["promote", "t", "--roadmap-slug", "r2", "--project", "p"]);
    assert!(!path.exists(), "{reason}");
}

#[test]
fn an_extension_refused_for_a_subscription_contributes_no_field() {
    let subscribing = Scenario {
        subscriptions: vec![Subscription {
            event: EventName::Validate,
            kinds: vec!["nope".to_string()],
            detail: EventDetail::Refs,
        }],
        ..acme()
    };
    assert_refused_with_its_fields(subscribing, "unknown-kind");
}

#[test]
fn an_extension_refused_for_an_operation_contributes_no_field() {
    let clashing = Scenario {
        echo_as: vec!["task.show".to_string()],
        ..acme()
    };
    assert_refused_with_its_fields(clashing, "operation-conflict");
}

/// The relation of each edge from task `t`, as `edge.list` lists them, and
/// the documents `rdm backlinks` lists for phase `r/one`, each with the
/// field.
fn links_of_t(fx: &Fixture) -> (Vec<Value>, Value) {
    let input = r#"{"project":"p","from":"task/t"}"#;
    let edges = fx.run_json(&["op", "call", "edge.list", "--input", input]);
    let rels = edges
        .as_array()
        .unwrap()
        .iter()
        .map(|edge| json!([edge["rel"], edge["target"]]))
        .collect();
    let args = ["--project", "p", "--format", "json"];
    let backlinks = fx.run_json(&[&["backlinks", "phase/r/one"][..], &args].concat());
    (rels, backlinks)
}

#[test]
fn a_contributed_reference_field_names_its_edges() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    acme_sets(&fx, "acme_blocks", json!(["rdm:phase/r/one"]));
    let (rels, backlinks) = links_of_t(&fx);
    assert_eq!(rels, [json!(["blocks", "rdm:phase/r/one"])]);
    assert_eq!(
        backlinks,
        json!([{ "document": "task/t", "kind": "task", "slug": "t", "field": "acme_blocks" }])
    );
}

#[test]
fn an_uninstalled_extensions_fields_and_edges_stay() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    acme_sets(&fx, "acme_blocks", json!(["rdm:phase/r/one"]));
    // As a hand would write it, which rdm never respells.
    let path = fx.root.path().join("projects/p/tasks/t.md");
    let entry = "acme_blocks: [ \"rdm:phase/r/one\" ]\n";
    let text = task_text(&fx).replacen("acme_blocks:\n- rdm:phase/r/one\n", entry, 1);
    assert!(text.contains(entry), "{text}");
    fs::write(&path, text).unwrap();

    fx.run_ok(&["ext", "untrust", "acme-dag"]);
    let update = ["task", "update", "t", "--priority", "high"];
    fx.run_ok(&[&update[..], &["--no-edit", "--project", "p"]].concat());
    let text = task_text(&fx);
    assert!(text.contains("priority: high\n"), "{text}");
    assert!(text.contains(entry), "{text}");

    let (rels, backlinks) = links_of_t(&fx);
    assert_eq!(rels, [json!(["refers-to", "rdm:phase/r/one"])]);
    assert_eq!(backlinks[0]["document"], "task/t", "{backlinks}");
    let shown = fx.run_ok(&["task", "show", "t", "--project", "p", "--format", "json"]);
    assert!(!shown.contains("acme"), "{shown}");
}

/// The events of a document write.
const WRITE_EVENTS: [EventName; 3] = [
    EventName::PreWrite,
    EventName::Validate,
    EventName::PostWrite,
];

/// The events whose subscriber can refuse a write, by name.
const REFUSING_EVENTS: [(EventName, &str); 2] = [
    (EventName::PreWrite, "pre-write"),
    (EventName::Validate, "validate"),
];

/// The scenario of extension `acme-dag` subscribed to `events` for documents
/// of `kinds`, contributing no field. It refuses a document titled
/// `forbidden`.
fn subscribing(events: &[EventName], kinds: &[&str]) -> Scenario {
    let subscription = |event: &EventName| Subscription {
        event: *event,
        kinds: kinds.iter().map(ToString::to_string).collect(),
        detail: EventDetail::Full,
    };
    Scenario {
        subscriptions: events.iter().map(subscription).collect(),
        ..Scenario::new("acme-dag")
    }
}

/// `args` without an editor, in project `p`.
fn in_p<'a>(args: &[&'a str]) -> Vec<&'a str> {
    [args, &["--no-edit", "--project", "p"]].concat()
}

/// Runs a built-in command that writes, which must fail with every one of
/// `parts` on stderr and leave the plan repo as it was.
fn refuses_to_write(fx: &Fixture, args: &[&str], parts: &[&str]) {
    let before = snapshot(fx.root.path());
    let out = fx.rdm().args(in_p(args)).output().unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success(), "{args:?} succeeded: {stderr}");
    for part in parts {
        assert!(stderr.contains(part), "{args:?}: no {part:?} in {stderr}");
    }
    assert!(snapshot(fx.root.path()) == before, "{args:?} wrote");
}

#[test]
fn a_subscriber_refuses_a_built_in_commands_task_write() {
    for (event, name) in REFUSING_EVENTS {
        let fx = Fixture::new();
        trust_acme(&fx, subscribing(&[event], &["task"]));
        let before = task_text(&fx);
        refuses_to_write(
            &fx,
            &["task", "update", "t", "--title", "forbidden"],
            &["acme-dag", name, "a task may not be titled `forbidden`"],
        );
        assert_eq!(task_text(&fx), before, "{name}");
    }
}

#[test]
fn a_subscriber_refuses_built_in_phase_and_roadmap_writes() {
    let titled = ["--title", "forbidden"];
    for (event, name) in REFUSING_EVENTS {
        let fx = Fixture::new();
        trust_acme(&fx, subscribing(&[event], &["phase", "roadmap"]));
        let writes: [(&str, &[&str]); 4] = [
            ("phase", &["phase", "update", "1", "--roadmap", "r"]),
            (
                "phase",
                &["phase", "create", "two", "--body", "B.", "--roadmap", "r"],
            ),
            ("roadmap", &["roadmap", "update", "r"]),
            ("roadmap", &["roadmap", "create", "r2", "--body", "B."]),
        ];
        for (kind, write) in writes {
            let reason = format!("a {kind} may not be titled `forbidden`");
            refuses_to_write(
                &fx,
                &[write, &titled].concat(),
                &["acme-dag", name, &reason],
            );
        }
    }
}

#[test]
fn an_accepting_subscriber_changes_nothing_a_built_in_command_does() {
    let plain = Fixture::new();
    let watched = Fixture::new();
    let kinds = ["task", "phase", "roadmap"];
    let exe = trust_acme(&watched, subscribing(&WRITE_EVENTS, &kinds));
    watched.operations();
    let writes: [&[&str]; 8] = [
        &["task", "update", "t", "--priority", "high"],
        &["task", "update", "t", "--title", "T2", "--format", "json"],
        &["phase", "update", "1", "--roadmap", "r", "--title", "P2"],
        &[
            "phase",
            "update",
            "1",
            "--roadmap",
            "r",
            "--status",
            "in-progress",
            "--format",
            "json",
        ],
        &["roadmap", "update", "r", "--title", "R2"],
        &[
            "roadmap",
            "update",
            "r",
            "--priority",
            "high",
            "--format",
            "json",
        ],
        &["task", "create", "a", "--title", "A", "--body", "B."],
        &[
            "task", "create", "b", "--title", "B", "--body", "B.", "--format", "json",
        ],
    ];
    for write in writes {
        let before = starts(&exe);
        let [expected, got] =
            [&plain, &watched].map(|fx| fx.rdm().args(in_p(write)).output().unwrap());
        assert!(expected.status.success(), "{write:?}: {expected:?}");
        assert_eq!(got, expected, "{write:?}");
        assert_eq!(starts(&exe), before + 1, "{write:?}: it was not asked");
    }
    assert!(
        tree(watched.root.path()) == tree(plain.root.path()),
        "the documents differ"
    );
}

#[test]
fn a_failed_post_write_warns_and_keeps_a_built_in_commands_write() {
    let plain = Fixture::new();
    let fx = Fixture::new();
    let failing = Scenario {
        fail_post_write: true,
        ..subscribing(&[EventName::PostWrite], &["task"])
    };
    trust_acme(&fx, failing);
    let update = in_p(&["task", "update", "t", "--priority", "high"]);
    let out = fx.rdm().args(&update).output().unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        plain.run_ok(&update)
    );
    let warned = stderr.lines().any(|line| {
        line.starts_with("warning:")
            && line.contains("acme-dag")
            && line.contains("the fixture fails post-write on purpose")
    });
    assert!(warned, "{stderr}");
    assert!(task_text(&fx).contains("priority: high\n"));
}

#[test]
fn reading_commands_and_unsubscribed_writes_start_no_extension() {
    let fx = Fixture::new();
    let exe = trust_acme(&fx, subscribing(&WRITE_EVENTS, &["task"]));
    let list = ["task", "list", "--project", "p"];
    fx.run_ok(&list);
    assert_eq!(starts(&exe), 0, "a list started it with nothing cached");

    fx.operations();
    let cached = starts(&exe);
    fx.run_ok(&list);
    fx.run_ok(&["task", "show", "t", "--project", "p"]);
    assert_eq!(starts(&exe), cached, "a read started it");
    let before = task_text(&fx);
    fx.run_ok(&in_p(&["task", "update", "t", "--title", "T"]));
    assert_eq!(task_text(&fx), before);
    assert_eq!(starts(&exe), cached, "an update of nothing started it");

    let unsubscribed = [
        Scenario::new("acme-dag"),
        subscribing(&WRITE_EVENTS, &["plan"]),
        subscribing(&[EventName::PostCommit], &["task"]),
    ];
    for scenario in unsubscribed {
        let fx = Fixture::new();
        let subscriptions = scenario.subscriptions.clone();
        let exe = trust_acme(&fx, scenario);
        fx.operations();
        let cached = starts(&exe);
        fx.run_ok(&in_p(&["task", "update", "t", "--priority", "high"]));
        assert!(task_text(&fx).contains("priority: high\n"));
        assert_eq!(starts(&exe), cached, "{subscriptions:?}");
    }
}

#[test]
fn a_crashing_subscriber_refuses_a_built_in_commands_write() {
    for (event, name) in REFUSING_EVENTS {
        let scenario = subscribing(&[event], &["task"]);
        let garbled = Scenario {
            misbehave: Some(Misbehave::Garbage),
            ..scenario.clone()
        };
        let unstartable = Scenario {
            fail_start: true,
            ..scenario.clone()
        };
        for crashing in [garbled, unstartable] {
            let fx = Fixture::new();
            let exe = trust_acme(&fx, scenario.clone());
            fx.operations();
            write_scenario(&exe, crashing);
            refuses_to_write(
                &fx,
                &["task", "update", "t", "--priority", "high"],
                &["acme-dag", name, "crashed"],
            );
        }
    }
}

/// Asserts that a subscriber to `event` that answers after its deadline
/// refuses `rdm task update`. It waits the whole deadline.
fn assert_a_late_answer_refuses(event: EventName, name: &str) {
    let fx = Fixture::new();
    let late = Scenario {
        event_sleep_ms: 30_000,
        ..subscribing(&[event], &["task"])
    };
    trust_acme(&fx, late);
    refuses_to_write(
        &fx,
        &["task", "update", "t", "--priority", "high"],
        &["acme-dag", name, "deadline"],
    );
}

#[test]
fn a_late_pre_write_subscriber_refuses_a_built_in_commands_write() {
    assert_a_late_answer_refuses(EventName::PreWrite, "pre-write");
}

#[test]
fn a_late_validate_subscriber_refuses_a_built_in_commands_write() {
    assert_a_late_answer_refuses(EventName::Validate, "validate");
}

#[test]
fn an_unregistered_extension_is_warned_about_by_a_writing_command() {
    let warning = "warning: trusted extension `acme-dag` does not see this write: ";
    let update = in_p(&["task", "update", "t", "--priority", "high"]);
    let show = ["task", "show", "t", "--project", "p"];

    let gone = Fixture::new();
    let exe = trust_acme(&gone, subscribing(&WRITE_EVENTS, &["task"]));
    gone.operations();
    fs::remove_file(&exe).unwrap();
    let unknown = Fixture::new();
    trust_acme(&unknown, subscribing(&WRITE_EVENTS, &["nope"]));
    for (fx, reason) in [(&gone, "was not found"), (&unknown, "nope")] {
        let shown = fx.rdm().args(show).assert().success();
        shown.stderr(predicate::str::contains("acme-dag").not());
        let updated = fx.rdm().args(&update).assert().success();
        updated.stderr(predicate::str::contains(warning).and(predicate::str::contains(reason)));
        assert!(task_text(fx).contains("priority: high\n"), "{reason}");
    }

    let required = Fixture::new();
    let exe = trust_acme(&required, subscribing(&WRITE_EVENTS, &["task"]));
    required.operations();
    fs::remove_file(&exe).unwrap();
    required.set_rdm_toml_extra("[extensions.required]\nacme-dag = \"^1\"\n");
    refuses_to_write(
        &required,
        &["task", "update", "t", "--priority", "high"],
        &["this plan repo requires extensions", "acme-dag"],
    );
}

#[test]
fn a_required_subscriber_that_failed_to_register_refuses_a_built_in_commands_write() {
    let titled = ["task", "update", "t", "--title", "forbidden"];
    for (event, name) in REFUSING_EVENTS {
        let fx = Fixture::new();
        let scenario = Scenario {
            fail_first_start: true,
            ..subscribing(&[event], &["task"])
        };
        let exe = trust_acme(&fx, scenario);
        fx.set_rdm_toml_extra("[extensions.required]\nacme-dag = \"^1\"\n");
        refuses_to_write(
            &fx,
            &titled,
            &["this plan repo requires extensions", "acme-dag"],
        );
        assert_eq!(starts(&exe), 1, "{name}: the check started it again");
        // It starts now, so it is asked, and refuses the write itself.
        refuses_to_write(
            &fx,
            &titled,
            &[name, "a task may not be titled `forbidden`"],
        );
    }
}

#[test]
fn a_built_in_commands_write_starts_an_uncached_required_subscriber_once() {
    let fx = Fixture::new();
    let exe = trust_acme(&fx, subscribing(&WRITE_EVENTS, &["task"]));
    fx.set_rdm_toml_extra("[extensions.required]\nacme-dag = \"^1\"\n");
    fx.run_ok(&in_p(&["task", "update", "t", "--priority", "high"]));
    assert!(task_text(&fx).contains("priority: high\n"));
    assert_eq!(starts(&exe), 1);
}
