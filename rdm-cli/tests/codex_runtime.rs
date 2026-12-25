#[path = "support/codex_bridge.rs"]
mod bridge;
#[path = "support/command.rs"]
mod command;
#[path = "common/sandbox.rs"]
mod sandbox;

use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;

use sandbox::Sandbox;

const RUNTIME: &str = "scripts/lib/codex-runtime.mjs";
const SPIKE: &str = "scripts/lib/codex-spike-review.mjs";

fn git(root: &Path, args: &[&str]) -> String {
    let output = command::bounded_output(
        Sandbox::detached()
            .cleared_command("git")
            .args(args)
            .current_dir(root),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    base: String,
    head: String,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        git(&root, &["init", "-q"]);
        fs::write(root.join("a.js"), "export const a = 1;\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "base"]);
        let base = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join("a.js"), "export const a = 2;\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "head"]);
        let head = git(&root, &["rev-parse", "HEAD"]);
        Self {
            _dir: dir,
            root,
            base,
            head,
        }
    }
    fn ctx(&self) -> Value {
        json!({"identity":{"sourceDir":self.root,"project":"fixture","rdmBin":env!("CARGO_BIN_EXE_rdm")},"runDir":self.root,"record":{"$builtin":"noop"},"rdm":{"$callback":"rdm"}})
    }
    fn spec(&self) -> Value {
        json!({"base":self.base,"head":self.head,"target":"Acceptance criteria: a is 2."})
    }
    fn review(
        &self,
        spec: Value,
        mut callback: impl FnMut(&str, Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        // A worktree is at hand in every case; the spec decides whether it is used.
        let mut deps = deps();
        deps["worktree"] = json!({"create":{"$builtin":"noop"},"reset":{"$builtin":"noop"},"remove":{"$builtin":"noop"}});
        bridge::invoke(
            RUNTIME,
            "reviewCode",
            json!([self.ctx(), spec, deps, {}]),
            |name, args| {
                if name == "rdm" && args[0][0] == "guidance" {
                    return Ok(json!({"documents":[]}));
                }
                callback(name, args)
            },
        )
    }
    /// `reviewPlan` over `spec`, in a project that has no rules.
    fn review_plan(
        &self,
        spec: Value,
        mut callback: impl FnMut(&str, Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        bridge::invoke(
            RUNTIME,
            "reviewPlan",
            json!([self.ctx(), spec, deps(), {}]),
            |name, args| {
                if name == "rdm" && args[0][0] == "guidance" {
                    return Ok(json!({"documents":[]}));
                }
                callback(name, args)
            },
        )
    }
}
fn deps() -> Value {
    json!({"agent":{"$callback":"agent"},"parallel":{"$builtin":"parallel"},"pipeline":{"$builtin":"pipeline"},"log":{"$builtin":"noop"}})
}
fn reply(name: &str, args: Value) -> Result<Value, String> {
    assert_eq!(name, "agent");
    if args[1]["label"] == "find:code:ac" {
        Ok(
            json!({"findings":[],"ac":[{"criterion":"a is 2","verdict":"demonstrated","command":"node --test","output":"ok"}]}),
        )
    } else {
        Ok(json!({"findings":[]}))
    }
}
fn defect() -> Value {
    json!({"id":"fixture-0","kind":"defect","concern":"correctness","what_fails":"Fixture failure","location":"a.js:1",
        "reproduction":{"command":"node a.js","expected":"2","observed":"1"}})
}
/// A code refuter's reply that says `verdict` of the first finding.
fn verdict(verdict: &str) -> Value {
    json!({"verdicts":[{"finding":"c0","verdict":verdict,"found":"ran it"}]})
}

#[test]
fn code_review_allows_intentionally_omitted_ac() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["reviewers"] = json!(["correctness"]);
    let result = fixture.review(spec, reply).unwrap();
    assert_eq!(result["coverage"]["complete"], true);
    assert_eq!(result["outcome"], "reviewed");
}
#[test]
fn code_review_selected_ac_requires_evidence() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["reviewers"] = json!(["ac"]);
    let error = fixture
        .review(spec, |_, _| Ok(json!({"findings":[],"ac":[]})))
        .unwrap_err();
    assert!(error.contains("incomplete"), "{error}");
}
#[test]
fn code_review_clean_range_has_ac_coverage() {
    let fixture = Fixture::new();
    let result = fixture.review(fixture.spec(), reply).unwrap();
    assert_eq!(result["outcome"], "reviewed");
    assert_eq!(result["base"], fixture.base);
    assert_eq!(result["head"], fixture.head);
}
#[test]
fn code_review_rejects_wrong_head_before_judgment() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["head"] = json!(fixture.base);
    let error = fixture
        .review(spec, |_, _| panic!("must not invoke judgment"))
        .unwrap_err();
    assert!(error.contains("HEAD"), "{error}");
}
#[test]
fn code_review_rejects_revision_options() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["base"] = json!("--all");
    let error = fixture
        .review(spec, |_, _| panic!("must not invoke judgment"))
        .unwrap_err();
    assert!(error.contains("revision"), "{error}");
}
#[test]
fn code_review_rejects_dirty_source_after_judgment() {
    let fixture = Fixture::new();
    let error = fixture
        .review(fixture.spec(), |name, args| {
            fs::write(fixture.root.join("a.js"), "changed").unwrap();
            reply(name, args)
        })
        .unwrap_err();
    assert!(
        error.contains("clean") || error.contains("changed"),
        "{error}"
    );
}
#[test]
fn code_review_rejects_clean_head_drift() {
    let fixture = Fixture::new();
    let mut moved = false;
    let error = fixture
        .review(fixture.spec(), |name, args| {
            if !moved {
                moved = true;
                git(
                    &fixture.root,
                    &["commit", "--allow-empty", "-qm", "concurrent"],
                );
            }
            reply(name, args)
        })
        .unwrap_err();
    assert!(error.contains("changed"), "{error}");
    assert!(git(&fixture.root, &["status", "--porcelain"]).is_empty());
}
#[test]
fn code_review_missing_finder_is_incomplete() {
    let fixture = Fixture::new();
    let error = fixture
        .review(fixture.spec(), |name, args| {
            if args[1]["label"] == "find:code:correctness" {
                Err("finder unavailable".into())
            } else {
                reply(name, args)
            }
        })
        .unwrap_err();
    assert!(error.contains("incomplete"), "{error}");
}
#[test]
fn code_review_refuter_failure_is_incomplete() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["executeReproductions"] = json!(true);
    let mut refutations = 0;
    let result = fixture
        .review(spec, |name, args| {
            let label = args[1]["label"].as_str().unwrap();
            if label.starts_with("refute:") {
                refutations += 1;
                return Err("refuter crashed".into());
            }
            if label == "find:code:correctness" {
                return Ok(json!({"findings":[defect()]}));
            }
            reply(name, args)
        })
        .unwrap();
    assert_eq!(result["outcome"], "escalated");
    let reason = result["reason"].as_str().unwrap();
    assert!(
        reason.contains("fixture-0") && reason.contains("refuter crashed"),
        "{reason}"
    );
    assert_eq!(refutations, 2);
}

/// Being handed a worktree is no permission to run the range's code in it.
#[test]
fn code_review_runs_nothing_unless_the_spec_opts_in() {
    let fixture = Fixture::new();
    for setting in [None, Some(false)] {
        let mut spec = fixture.spec();
        if let Some(value) = setting {
            spec["executeReproductions"] = json!(value);
        }
        let result = fixture
            .review(spec, |name, args| {
                let label = args[1]["label"].as_str().unwrap();
                assert!(!label.starts_with("refute:"), "{label}");
                if label == "find:code:correctness" {
                    return Ok(json!({"findings":[defect()]}));
                }
                reply(name, args)
            })
            .unwrap();
        assert_eq!(result["outcome"], "escalated", "{setting:?}");
        let reason = result["reason"].as_str().unwrap();
        assert!(reason.contains("executeReproductions"), "{reason}");
    }
}

/// The rules of the project decide what a broken one does, and a list that
/// cannot be read decides nothing.
#[test]
fn code_review_takes_the_kind_of_a_rule_from_the_guidance_at_the_base() {
    let fixture = Fixture::new();
    let violation = json!({"id":"broken","kind":"violation","concern":"tests","what_fails":"it does what the rule forbids","location":"a.js:1",
        "path":"a.js","quote":"a","rule":{"source":"docs/layers.md","anchor":"L-1","text":"Never."}});
    for (listed, outcome) in [
        (
            Ok(json!({"documents":[{"path":"docs/layers.md","kind":"architecture","title":"T"}]})),
            "rework",
        ),
        (Ok(json!({"documents":[]})), "reviewed"),
        (Err("no guidance".to_owned()), "reviewed"),
    ] {
        let result = bridge::invoke(
            RUNTIME,
            "reviewCode",
            json!([fixture.ctx(), fixture.spec(), deps(), {}]),
            |name, args| {
                if name == "rdm" {
                    let asked: Vec<&str> = args[0]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect();
                    assert!(asked.contains(&fixture.base.as_str()), "{asked:?}");
                    return listed.clone();
                }
                match args[1]["label"].as_str().unwrap() {
                    "find:code:tests" => Ok(json!({"findings":[violation]})),
                    "refute:code:reading" => Ok(verdict("confirmed")),
                    _ => reply(name, args),
                }
            },
        )
        .unwrap();
        assert_eq!(result["outcome"], outcome, "{listed:?}");
    }
}

/// The Codex lane files no task, so a broken rule that is older than the change
/// comes back as a remark, with nothing to run.
#[test]
fn code_review_offers_no_command_for_an_old_violation() {
    let fixture = Fixture::new();
    let violation = json!({"id":"broken","kind":"violation","concern":"tests","what_fails":"it does what the rule forbids","location":"a.js:1",
        "path":"a.js","quote":"a","symbol":"","rule":{"source":"docs/layers.md","anchor":"L-1","text":"Never."}});
    let result = bridge::invoke(
        RUNTIME,
        "reviewCode",
        json!([fixture.ctx(), fixture.spec(), deps(), {}]),
        |name, args| {
            if name == "rdm" {
                return Ok(json!({"documents":[{"path":"docs/layers.md","kind":"architecture","title":"T"}]}));
            }
            match args[1]["label"].as_str().unwrap() {
                "find:code:tests" => Ok(json!({"findings":[violation]})),
                "refute:code:reading" => Ok(verdict("pre-existing")),
                _ => reply(name, args),
            }
        },
    )
    .unwrap();
    assert_eq!(result["outcome"], "reviewed", "{result}");
    let finding = &result["survivors"][0];
    assert_eq!(finding["disposition"], "observation", "{result}");
    assert_eq!(finding["claimedKind"], "violation", "{result}");
    for field in ["fileCommand", "notFiled"] {
        assert!(finding.get(field).is_none(), "{field}: {finding}");
    }
}

#[test]
fn plan_review_pins_content_and_detects_drift() {
    let fixture = Fixture::new();
    let plan = fixture.root.join("plan.md");
    fs::write(&plan, "Implement a = 2 and test it.").unwrap();
    let spec = json!({ "planFile": plan });
    assert_eq!(
        fixture.review_plan(spec.clone(), reply).unwrap()["coverage"]["complete"],
        true
    );
    let error = fixture
        .review_plan(spec, |name, args| {
            fs::write(&plan, "changed").unwrap();
            reply(name, args)
        })
        .unwrap_err();
    assert!(error.contains("changed"), "{error}");
}

/// Whether the project states a trust model comes from the same list, and one
/// that cannot be read does not say that there is none.
#[test]
fn code_review_takes_the_trust_model_from_the_guidance_at_the_base() {
    let fixture = Fixture::new();
    let marked = |mark: bool| json!({"documents":[{"path":"docs/trust.md","kind":"premise","trust_model":mark}]});
    for (listed, reviewers, security, outcome) in [
        (
            Ok(marked(true)),
            json!(["ac", "security"]),
            true,
            "reviewed",
        ),
        (
            Ok(marked(false)),
            json!(["ac", "security"]),
            false,
            "reviewed",
        ),
        (
            Err("no guidance".to_owned()),
            json!(["ac", "security"]),
            true,
            "reviewed",
        ),
        (Ok(marked(true)), json!(["security"]), true, "reviewed"),
        (Ok(marked(false)), json!(["security"]), false, "escalated"),
    ] {
        let mut spec = fixture.spec();
        spec["reviewers"] = reviewers.clone();
        let mut labels = Vec::new();
        let result = bridge::invoke(
            RUNTIME,
            "reviewCode",
            json!([fixture.ctx(), spec, deps(), {}]),
            |name, args| {
                if name == "rdm" {
                    return listed.clone();
                }
                labels.push(args[1]["label"].as_str().unwrap().to_owned());
                reply(name, args)
            },
        )
        .unwrap();
        let what = format!("{listed:?} {reviewers}: {result}");
        assert_eq!(
            labels.contains(&"find:code:security".to_owned()),
            security,
            "{what}"
        );
        assert_eq!(result["outcome"], outcome, "{what}");
        assert_eq!(labels.is_empty(), outcome == "escalated", "{what}");
        if outcome == "escalated" {
            let reason = result["reason"].as_str().unwrap();
            assert!(reason.contains("states no trust model"), "{reason}");
        }
    }
}

/// A plan review reads the kind of a broken rule from the plan-stage guidance,
/// and the round before from the reviews its caller hands over: an
/// architecture rule that both confirm needs a person.
#[test]
fn plan_review_takes_the_rules_and_the_prior_round_from_its_caller() {
    let fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let plan = dir.path().canonicalize().unwrap().join("plan.md");
    fs::write(&plan, "Implement a = 2.").unwrap();
    let step = json!({"path":"plan.md","quote":"Implement a = 2."});
    let violation = json!({"id":"broken","kind":"violation","concern":"architectural-fit","what_fails":"it does what the rule forbids","location":"Step 1",
        "places":[step],"rule":{"source":"docs/layers.md","anchor":"L-1","text":"Never."}});
    let prior = json!([{"id":"r1","state":"addressed","verdict":"request-changes","created":"2026-01-01T00:00:00Z",
        "body":"Finder outputs: 1 (3 of 3 reviewers ran) - confirmed 1",
        "comments":[{"id":1,"status":"addressed","body":"kind: violation\nverdict: confirmed\ndimension: architectural-fit\nfinding-id: broken\nanchor: no-lines\ndisposition: confirmed\n\nIt broke.\n\nRule: docs/layers.md#L-1 (kind: architecture): Never."}]}]);
    for (kind, prior, outcome) in [
        ("architecture", Value::Null, "rework"),
        ("architecture", json!([]), "rework"),
        ("architecture", prior.clone(), "escalated"),
        ("practice", prior, "rework"),
    ] {
        let mut spec = json!({ "planFile": plan });
        if !prior.is_null() {
            spec["priorReviews"] = prior.clone();
        }
        let result = bridge::invoke(
            RUNTIME,
            "reviewPlan",
            json!([fixture.ctx(), spec, deps(), {}]),
            |name, args| {
                if name == "rdm" {
                    assert_eq!(args[0][0], "guidance");
                    assert_eq!(args[0][3], "plan", "{args}");
                    return Ok(
                        json!({"documents":[{"path":"docs/layers.md","kind":kind,"title":"T"}]}),
                    );
                }
                Ok(match args[1]["label"].as_str().unwrap() {
                    "find:plan:architectural-fit" => json!({"findings":[violation]}),
                    label if label.starts_with("refute:") => {
                        let mut reply = verdict("confirmed");
                        reply["verdicts"][0]["evidence"] =
                            json!([{"path":"docs/layers.md","quote":"Never."}, step]);
                        reply
                    }
                    _ => json!({"findings":[]}),
                })
            },
        )
        .unwrap();
        assert_eq!(result["outcome"], outcome, "{kind} after {prior}");
        assert_eq!(
            result["reason"]
                .as_str()
                .unwrap()
                .contains("docs/layers.md#L-1"),
            outcome == "escalated",
            "{result}"
        );
    }
}

fn spike(blocking: bool) {
    let fixture = Fixture::new();
    let plan = fixture.root.join("plan.md");
    fs::write(&plan, "Implement addition and test add(2,3) == 5.").unwrap();
    let mut labels = Vec::new();
    // Read and not run, so that a refuter is called without a worktree.
    let place = json!({"path":"a.js","quote":"a"});
    let structural = json!({"id":"twice","kind":"structural","concern":"architecture","what_fails":"Fixture failure","location":"a.js:1",
        "problem":"duplicated-logic","places":[place,place]});
    let result=bridge::invoke(SPIKE,"runReviewExperiment",json!([{"agent":{"$callback":"agent"},"target":"a must be 2","model":"fixture-model","planFile":plan}]),|name,args| {
        let label=args[1]["label"].as_str().unwrap().to_owned();labels.push(label.clone());
        if label.starts_with("refute:"){return Ok(verdict("confirmed"));}
        if blocking && label=="find:code:architecture" {return Ok(json!({"findings":[structural]}));}
        reply(name,args)
    }).unwrap();
    assert_eq!(
        result["codeOutcome"],
        if blocking { "rework" } else { "reviewed" }
    );
    assert_eq!(result["plan"]["outcome"], "reviewed");
    if blocking {
        let first = labels
            .iter()
            .position(|s| s.starts_with("refute:"))
            .unwrap();
        assert!(labels[..first].iter().any(|s| s == "find:code:tests"));
        assert_eq!(result["code"]["consolidation"]["units"], 1);
    }
}
#[test]
fn spike_uses_plan_identifier_and_keeps_finder_refuter_barrier() {
    spike(true);
}
#[test]
fn spike_clean_review_requires_actual_plan_round() {
    spike(false);
}
#[test]
fn spike_missing_ac_cannot_report_acceptance() {
    let error = bridge::invoke(
        SPIKE,
        "runReviewExperiment",
        json!([{"agent":{"$callback":"agent"},"target":"adds","model":"fixture-model"}]),
        |_, args| {
            Ok(if args[1]["label"] == "find:code:ac" {
                Value::Null
            } else {
                json!({"findings":[]})
            })
        },
    )
    .unwrap_err();
    assert!(error.contains("incomplete"), "{error}");
}
#[test]
fn spike_rejects_missing_coverage_and_empty_ac() {
    for result in [
        json!({"coverage":{"complete":false},"acTable":[{"verdict":"demonstrated"}]}),
        json!({"coverage":{"complete":true},"acTable":[]}),
    ] {
        let error = bridge::invoke(
            SPIKE,
            "requireCompleteReview",
            json!([result, true]),
            |_, _| panic!(),
        )
        .unwrap_err();
        assert!(error.contains("incomplete"), "{error}");
    }
}

fn host() -> Value {
    json!({"capabilities":{"gpt-6-astra":["medium","high"]}})
}
/// A core `rdm model resolve --host codex --format json` reply for `step`.
fn codex_profile(step: &Value, tier: &str, model: &str, effort: &str) -> Value {
    json!({"step":step,"host":"codex","tier":tier,"model":model,"effort":effort})
}
#[test]
fn models_take_model_and_effort_from_the_core_codex_profile() {
    let fixture = Fixture::new();
    let mut calls = Vec::new();
    let result = bridge::invoke(
        RUNTIME,
        "resolveModels",
        json!([
            fixture.ctx(),
            host(),
            ["review-find", "review-verify"],
            "small"
        ]),
        |name, args| {
            assert_eq!(name, "rdm");
            calls.push(args[0].clone());
            let effort = if args[0][2] == "review-find" {
                "medium"
            } else {
                "high"
            };
            Ok(codex_profile(&args[0][2], "large", "gpt-6-astra", effort))
        },
    )
    .unwrap();
    assert_eq!(calls.len(), 2);
    for call in calls {
        assert_eq!(call[3], "--tier");
        assert_eq!(call[4], "small");
        let argv: Vec<&str> = call
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(
            argv.windows(2).any(|w| w == ["--host", "codex"]),
            "resolution must ask core for the codex host: {argv:?}"
        );
    }
    assert_eq!(result["review-find"]["tier"], "large");
    assert_eq!(result["review-find"]["model"], "gpt-6-astra");
    assert_eq!(result["review-find"]["effort"], "medium");
    assert_eq!(result["review-verify"]["effort"], "high");
}
#[test]
fn models_need_no_host_configuration() {
    let fixture = Fixture::new();
    let result = bridge::invoke(
        RUNTIME,
        "resolveModels",
        json!([fixture.ctx(), null, ["plan"], "frontier"]),
        |_, args| {
            Ok(codex_profile(
                &args[0][2],
                "frontier",
                "gpt-6-astra",
                "xhigh",
            ))
        },
    )
    .unwrap();
    assert_eq!(result["plan"]["tier"], "frontier");
    assert_eq!(result["plan"]["effort"], "xhigh");
}
#[test]
fn models_refuse_host_tiers_and_steps_with_the_core_remedy() {
    let fixture = Fixture::new();
    for (key, value) in [
        (
            "tiers",
            json!({"large":{"model":"gpt-6-astra","effort":"high"}}),
        ),
        (
            "steps",
            json!({"review-find":{"tier":"large","model":"gpt-6-astra","effort":"high"}}),
        ),
    ] {
        let mut configured = host();
        configured[key] = value;
        let error = bridge::invoke(
            RUNTIME,
            "resolveModels",
            json!([fixture.ctx(), configured, ["review-find"]]),
            |_, _| panic!("a refused host config must not reach core resolution"),
        )
        .unwrap_err();
        assert!(error.contains(&format!("host.{key}")), "{error}");
        assert!(error.contains("rdm model resolve --host codex"), "{error}");
        assert!(error.contains("[models.profiles.codex."), "{error}");
    }
}
#[test]
fn models_reject_unusable_core_profiles_and_undeclared_capabilities() {
    let fixture = Fixture::new();
    for (reply, configured) in [
        // A Claude alias can never reach a Codex process.
        (
            json!({"tier":"large","model":"opus","effort":"high"}),
            Value::Null,
        ),
        // `max` is a Claude-only effort the Codex process guard refuses.
        (
            json!({"tier":"large","model":"gpt-6-astra","effort":"max"}),
            Value::Null,
        ),
        // No effort at all.
        (json!({"tier":"large","model":"gpt-6-astra"}), Value::Null),
        // A declared capability list that omits the resolved effort / model.
        (
            json!({"tier":"large","model":"gpt-6-astra","effort":"low"}),
            host(),
        ),
        (
            json!({"tier":"large","model":"gpt-6-sol","effort":"high"}),
            host(),
        ),
    ] {
        let error = bridge::invoke(
            RUNTIME,
            "resolveModels",
            json!([fixture.ctx(), configured, ["review-find"]]),
            |_, _| {
                let mut profile = reply.clone();
                profile["step"] = json!("review-find");
                profile["host"] = json!("codex");
                Ok(profile)
            },
        )
        .unwrap_err();
        assert!(error.contains("Unsupported"), "{error}");
    }
}
#[test]
fn run_codex_requires_an_explicit_effort() {
    let fixture = Fixture::new();
    let error = bridge::invoke(
        "scripts/lib/codex-process.mjs",
        "runCodex",
        json!([{"bin":"/nonexistent-codex","cwd":fixture.root,"prompt":"fixture","schema":{"type":"object","properties":{},"required":[],"additionalProperties":false},"model":"fixture-model"}]),
        |_, _| panic!(),
    )
    .unwrap_err();
    assert!(error.contains("effort"), "{error}");
}
#[test]
fn judgment_rejects_mechanical_and_unknown_roles_without_processes() {
    let fixture = Fixture::new();
    for role in ["mechanical", "unrecognized"] {
        let error=bridge::invoke_request(json!({"module":bridge::repository().join(RUNTIME),"export":"createJudgmentAgent","args":[fixture.ctx(),{},{}],"callArgs":["x",{"agentType":role}]}),|_,_|panic!()).unwrap_err();
        assert!(error.contains("role"), "{error}");
    }
    assert!(!fixture.root.join("call-1").exists());
}
#[test]
fn judgment_preaborted_signal_creates_no_child_evidence() {
    let fixture = Fixture::new();
    let mut context = fixture.ctx();
    context["record"] = json!({"$callback":"record"});
    let error=bridge::invoke_request(json!({"module":bridge::repository().join(RUNTIME),"export":"createJudgmentAgent","args":[context,{"estimate":{"model":"gpt-6-astra","effort":"medium"}},{"signal":{"$builtin":"abortedSignal"}}],"callArgs":["Rate fixture",{"agentType":"estimator","label":"estimate:rate:fixture","schema":{"type":"object","additionalProperties":false,"properties":{},"required":[]}}]}),|_,_|panic!("preaborted call must not record agent-started")).unwrap_err();
    assert!(
        error.contains("cancel") || error.contains("abort"),
        "{error}"
    );
    assert!(!fixture.root.join("call-1").exists());
}

fn phase_spec(fixture: &Fixture) -> Value {
    let mut spec = fixture.spec();
    spec["item"] = json!({"type":"phase","roadmap":"example","phase":"phase-3-runtime"});
    spec
}
fn phase_item() -> Value {
    json!({"roadmap":"example","body":"Acceptance criteria: a is 2.","model":"medium","tags":[]})
}
#[test]
fn phase_review_scopes_reads_and_checks_checkout_identity() {
    let fixture = Fixture::new();
    let branch = git(&fixture.root, &["symbolic-ref", "--short", "HEAD"]);
    for identity_case in ["valid", "wrong-branch", "wrong-path"] {
        let valid = identity_case == "valid";
        let mut agent_calls = 0;
        let result=fixture.review(phase_spec(&fixture),|name,args|{
            if name=="rdm" {
                if args[0][0]=="phase" {let argv=args[0].as_array().unwrap();let index=argv.iter().position(|x|x=="--project").unwrap();assert_eq!(argv[index+1],"fixture");return Ok(phase_item());}
                return Ok(json!([{"item":"example","path":if identity_case == "wrong-path" {fixture.root.parent().unwrap()} else {&fixture.root},"branch":if identity_case == "wrong-branch" {"wrong-branch"}else{&branch}}]));
            }
            agent_calls+=1;reply(name,args)
        });
        if valid {
            assert_eq!(result.unwrap()["outcome"], "reviewed");
            assert!(agent_calls > 0);
        } else {
            assert!(result.unwrap_err().contains("worktree identity"));
            assert_eq!(agent_calls, 0);
        }
    }
}
#[test]
fn phase_review_rejects_body_drift() {
    let fixture = Fixture::new();
    let mut item = phase_item();
    let branch = git(&fixture.root, &["symbolic-ref", "--short", "HEAD"]);
    let error = fixture
        .review(phase_spec(&fixture), |name, args| {
            if name == "rdm" {
                return Ok(if args[0][0] == "phase" {
                    item.clone()
                } else {
                    json!([{"item":"example","path":fixture.root,"branch":branch}])
                });
            }
            item["body"] = json!("Changed acceptance criteria");
            reply(name, args)
        })
        .unwrap_err();
    assert!(error.contains("changed"), "{error}");
}
#[test]
fn phase_review_rejects_policy_drift_before_judgment() {
    let fixture = Fixture::new();
    let mut initial = phase_item();
    initial["model"] = json!("small");
    let branch = git(&fixture.root, &["symbolic-ref", "--short", "HEAD"]);
    let error = bridge::invoke(
        RUNTIME,
        "reviewCode",
        json!([fixture.ctx(), phase_spec(&fixture), deps(), {}, initial]),
        |name, args| {
            assert_eq!(name, "rdm", "policy drift must reject before judgment");
            Ok(if args[0][0] == "phase" {
                phase_item()
            } else {
                json!([{"item":"example","path":fixture.root,"branch":branch}])
            })
        },
    )
    .unwrap_err();
    assert!(error.contains("changed during model resolution"), "{error}");
}
#[test]
fn plan_review_forwards_selected_reviewers_and_parent_intent() {
    let fixture = Fixture::new();
    let plan = fixture.root.join("plan.md");
    fs::write(&plan, "Implement a = 2.").unwrap();
    let mut labels = Vec::new();
    let result = fixture
        .review_plan(
            json!({"planFile":plan,"roadmap":"example","reviewers":["intent-alignment"]}),
            |name, args| {
                labels.push(args[1]["label"].as_str().unwrap().to_owned());
                let prompt = args[0].as_str().unwrap();
                assert!(prompt.contains("roadmap show example"), "{prompt}");
                assert!(prompt.contains(env!("CARGO_BIN_EXE_rdm")), "{prompt}");
                assert!(prompt.contains("fixture"), "{prompt}");
                reply(name, args)
            },
        )
        .unwrap();
    assert_eq!(result["coverage"]["complete"], true);
    assert_eq!(labels, vec!["find:plan:intent-alignment"]);
}
#[test]
fn code_review_empty_reviewer_selection_cannot_approve() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["reviewers"] = json!([]);
    let error = fixture
        .review(spec, |_, _| {
            panic!("empty selection must not invoke agents")
        })
        .unwrap_err();
    assert!(error.contains("empty") || error.contains("ZERO"), "{error}");
}

#[test]
fn code_review_supplies_approved_plan_scope_to_independent_refuter() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["planSlug"] = json!("approved-slice");
    spec["executeReproductions"] = json!(true);
    let mut read = false;
    let mut refuted = false;
    let result=fixture.review(spec,|name,args|{
        if name=="rdm" {assert_eq!(args[0][0],"plan");assert_eq!(args[0][1],"show");assert_eq!(args[0][2],"approved-slice");read=true;return Ok(json!({"project":"fixture","slug":"approved-slice","status":"approved","body":"Implement a = 2.","implements":"rdm:phase/example/phase-3-runtime"}));}
        let label=args[1]["label"].as_str().unwrap();
        if label.starts_with("refute:") {refuted=true;let prompt=args[0].as_str().unwrap();assert!(prompt.contains("plan show 'approved-slice'"),"{prompt}");assert!(prompt.contains("`inScope: false`"),"{prompt}");assert!(prompt.contains(env!("CARGO_BIN_EXE_rdm")),"{prompt}");assert!(prompt.contains("fixture"),"{prompt}");return Ok(verdict("not-reproduced"));}
        if label=="find:code:correctness" {return Ok(json!({"findings":[defect()]}));}
        reply(name,args)
    }).unwrap();
    assert!(read);
    assert!(refuted);
    assert_eq!(result["outcome"], "reviewed");
}

/// The command a finder is handed prints the project's guidance as it was at
/// the reviewed base, and the refuter of its finding is handed one that prints
/// the same.
#[test]
#[cfg(unix)]
fn code_review_hands_finder_and_refuter_the_guidance_at_the_base() {
    let mut fixture = Fixture::new();
    let guidance = |text: &str| {
        let dir = fixture.root.join("docs/guidance");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("trust.md"),
            format!("---\ntitle: Trust\nkind: premise\nstages: [review]\n---\n\n{text}\n"),
        )
        .unwrap();
        git(&fixture.root, &["add", "."]);
        git(&fixture.root, &["commit", "-qm", text]);
        git(&fixture.root, &["rev-parse", "HEAD"])
    };
    let base = guidance("Trusted at the base.");
    let head = guidance("Trusted at the head.");
    fixture.base = base;
    fixture.head = head;
    let plan = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let output = command::bounded_output(
            Sandbox::detached()
                .cleared_command(args[0])
                .args(&args[1..])
                .current_dir(plan.path())
                .env("RDM_ROOT", plan.path().join("plan"))
                .env("RDM_SESSION", "codex-guidance"),
        )
        .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let rdm = env!("CARGO_BIN_EXE_rdm");
    run(&[rdm, "init"]);
    run(&[rdm, "project", "create", "fixture"]);
    let mut spec = fixture.spec();
    spec["reviewers"] = json!(["correctness"]);
    let broken = json!({"id":"broken","kind":"violation","concern":"correctness","what_fails":"Fixture failure","location":"a.js:1",
        "path":"a.js","quote":"a","rule":{"source":"docs/guidance/trust.md","anchor":"T","text":"Never."}});
    let mut commands = Vec::new();
    fixture
        .review(spec, |name, args| {
            let prompt = args[0].as_str().unwrap();
            commands.extend(
                prompt
                    .lines()
                    .filter(|line| line.contains(" guidance show "))
                    .map(|line| line.trim().to_owned()),
            );
            match args[1]["label"].as_str().unwrap() {
                "find:code:correctness" => Ok(json!({"findings":[broken]})),
                label if label.starts_with("refute:") => Ok(verdict("confirmed")),
                _ => reply(name, args),
            }
        })
        .unwrap();
    assert_eq!(commands.len(), 2, "{commands:?}");
    for command in &commands {
        let printed = run(&["sh", "-c", command]);
        assert!(
            printed.contains("Trusted at the base.") && !printed.contains("Trusted at the head."),
            "{command}: {printed}"
        );
    }
}

#[test]
#[cfg(unix)]
fn judgment_process_receives_selected_plan_and_session_identity() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let binary = fixture.root.join("codex");
    fs::write(
        &binary,
        "#!/bin/sh\ncat >/dev/null\nenv > captured-env\nexit 99\n",
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let mut ctx = fixture.ctx();
    ctx["identity"]["planRoot"] = json!(fixture.root.join("plan"));
    ctx["session"] = json!("owned-session");
    let error=bridge::invoke_request(json!({"module":bridge::repository().join(RUNTIME),"export":"createJudgmentAgent","args":[ctx,{"estimate":{"model":"gpt-6-astra","effort":"medium"}},{}],"callArgs":["Rate fixture",{"agentType":"estimator","label":"estimate:rate:fixture","schema":{"type":"object","additionalProperties":false,"properties":{},"required":[]}}],"env":{"PATH":format!("{}:{}",fixture.root.display(),std::env::var("PATH").unwrap()),"RDM_ROOT":"/wrong-root","RDM_PROJECT":"wrong-project","RDM_SESSION":"wrong-session","RDM_BIN":"wrong-binary","RDM_EXTRA":"must-remove"}}),|_,_|panic!()).unwrap_err();
    assert!(error.contains("exit 99"), "{error}");
    let env = fs::read_to_string(fixture.root.join("captured-env")).unwrap();
    assert!(
        env.lines()
            .any(|line| line == format!("RDM_ROOT={}", fixture.root.join("plan").display())),
        "{env}"
    );
    assert!(
        env.lines().any(|line| line == "RDM_PROJECT=fixture"),
        "{env}"
    );
    assert!(
        env.lines().any(|line| line == "RDM_SESSION=owned-session"),
        "{env}"
    );
    assert!(
        env.lines()
            .any(|line| line == format!("RDM_BIN={}", env!("CARGO_BIN_EXE_rdm"))),
        "{env}"
    );
    assert!(!env.contains("RDM_EXTRA="), "{env}");
}

#[test]
fn session_records_owned_identity_and_refuses_reusing_evidence() {
    let source = Fixture::new();
    let plan = Fixture::new();
    let run = plan.root.join("run");
    let args = json!([{"sourceDir":source.root,"planRoot":plan.root,"rdmBin":env!("CARGO_BIN_EXE_rdm"),"project":"fixture","session":"parent-session","runDir":run,"operation":"estimate"}]);
    let result=bridge::invoke_request(json!({"module":bridge::repository().join("scripts/lib/codex-runtime-state.mjs"),"export":"createRun","args":args,"steps":[{"method":"finish","args":[{"approved":false}]},{"method":"rdm","args":[["status"]]}]}),|_,_|panic!()).unwrap();
    assert!(result[1]["error"].as_str().unwrap().contains("closed"));
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(run.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["status"], "completed");
    assert_eq!(manifest["identity"]["parentSession"], "parent-session");
    assert!(
        manifest["identity"]["session"]
            .as_str()
            .unwrap()
            .starts_with("codex-")
    );
    let error = bridge::invoke(
        "scripts/lib/codex-runtime-state.mjs",
        "createRun",
        args,
        |_, _| panic!(),
    )
    .unwrap_err();
    assert!(error.to_lowercase().contains("exist"), "{error}");
}
#[test]
fn session_uncertain_write_prevents_success_and_records_recovery_evidence() {
    let source = Fixture::new();
    let plan = Fixture::new();
    let run = plan.root.join("run");
    let result=bridge::invoke_request(json!({"module":bridge::repository().join("scripts/lib/codex-runtime-state.mjs"),"export":"createRun","args":[{"sourceDir":source.root,"planRoot":plan.root,"rdmBin":env!("CARGO_BIN_EXE_rdm"),"project":"fixture","session":"parent-session","runDir":run,"operation":"estimate"}],"steps":[{"method":"rdm","args":[["nonexistent-command"],{"mutating":true}]},{"method":"finish","args":[{}]},{"method":"fail","args":[{"message":"interrupted"}]}]}),|_,_|panic!()).unwrap();
    assert!(result[0]["error"].is_string());
    assert!(result[1]["error"].as_str().unwrap().contains("uncertain"));
    let journal = fs::read_to_string(run.join("journal.jsonl")).unwrap();
    assert!(journal.contains("write-intent"));
    assert!(journal.contains("write-uncertain"));
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(run.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["status"], "failed");
}
#[test]
fn session_forbids_all_session_commit_and_identity_overrides() {
    let source = Fixture::new();
    let plan = Fixture::new();
    let run = plan.root.join("run");
    let result=bridge::invoke_request(json!({"module":bridge::repository().join("scripts/lib/codex-runtime-state.mjs"),"export":"createRun","args":[{"sourceDir":source.root,"planRoot":plan.root,"rdmBin":env!("CARGO_BIN_EXE_rdm"),"project":"fixture","session":"parent-session","runDir":run,"operation":"estimate"}],"steps":[{"method":"rdm","args":[["commit","--all"],{"mutating":true}]},{"method":"rdm","args":[["--root","/other","status"]]},{"method":"fail","args":[{"message":"test complete"}]}]}),|_,_|panic!()).unwrap();
    assert!(result[0]["error"].as_str().unwrap().contains("--all"));
    assert!(result[1]["error"].as_str().unwrap().contains("override"));
}
#[test]
fn runtime_invalid_specs_fail_before_creating_evidence() {
    let fixture = Fixture::new();
    let run = fixture.root.join("evidence");
    for spec in [
        json!({"operation":"unknown","runDir":run}),
        json!({"operation":"estimate","concurrency":0,"runDir":run}),
        json!({"operation":"code-review","executeReproductions":"true","runDir":run}),
    ] {
        assert!(bridge::invoke(RUNTIME, "runRuntime", json!([spec]), |_, _| panic!()).is_err());
        assert!(!run.exists());
    }
}

#[test]
fn runtime_cli_invalid_specs_have_no_success_output_or_run_evidence() {
    let fixture = Fixture::new();
    let run = fixture.root.join("evidence");
    let file = fixture.root.join("spec.json");
    for content in [
        "{bad json".to_owned(),
        json!({"operation":"unknown","runDir":run}).to_string(),
        json!({"operation":"estimate","concurrency":0,"runDir":run}).to_string(),
    ] {
        fs::write(&file, content).unwrap();
        let mut command = assert_cmd::Command::new("node");
        command
            .arg(bridge::repository().join("scripts/rdm-codex.mjs"))
            .arg(&file)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &fixture.root)
            .env("CODEX_HOME", fixture.root.join("codex-home"))
            .timeout(std::time::Duration::from_secs(5));
        command
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicates::str::contains("Codex runtime failed:"));
        assert!(!run.exists());
    }
}

#[test]
#[cfg(unix)]
fn runtime_model_resolution_process_cannot_change_phase_policy_silently() {
    use std::os::unix::fs::PermissionsExt;
    let source = Fixture::new();
    let plan = Fixture::new();
    let run = plan.root.join("run");
    let binary = plan.root.join("fake-rdm");
    let mut initial = phase_item();
    initial["model"] = json!("small");
    let mut changed = phase_item();
    changed["model"] = json!("large");
    let worktrees = json!([{"item":"example","path":source.root,"branch":git(&source.root,&["symbolic-ref","--short","HEAD"])}]);
    // Scripted process replies are fixture data owned by this Rust test. The
    // production adapter still launches each request and rereads real files.
    for (name, value) in [
        ("initial.json", initial),
        ("changed.json", changed),
        ("worktrees.json", worktrees),
    ] {
        fs::write(plan.root.join(name), value.to_string()).unwrap();
    }
    fs::write(&binary,"#!/bin/sh\ncase \"$1\" in\nphase) if test -f \"$RDM_ROOT/policy-changed\"; then cat \"$RDM_ROOT/changed.json\"; else cat \"$RDM_ROOT/initial.json\"; fi;;\nworktree) cat \"$RDM_ROOT/worktrees.json\";;\nmodel) touch \"$RDM_ROOT/policy-changed\"; printf '{\"step\":\"%s\",\"host\":\"codex\",\"tier\":\"medium\",\"model\":\"gpt-6-astra\",\"effort\":\"medium\"}\\n' \"$3\";;\nconfig) ;;\n*) exit 1;;\nesac\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let codex = plan.root.join("codex");
    fs::write(&codex, "#!/bin/sh\ntouch unexpected-agent\nexit 99\n").unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
    let mut spec = phase_spec(&source);
    spec["operation"] = json!("code-review");
    spec["sourceDir"] = json!(source.root);
    spec["planRoot"] = json!(plan.root);
    spec["rdmBin"] = json!(binary);
    spec["project"] = json!("fixture");
    spec["session"] = json!("parent");
    spec["runDir"] = json!(run);
    spec["host"] = host();
    let error=bridge::invoke_request(json!({"module":bridge::repository().join(RUNTIME),"export":"runRuntime","args":[spec],"env":{"PATH":format!("{}:{}",plan.root.display(),std::env::var("PATH").unwrap())}}),|_,_|panic!()).unwrap_err();
    assert!(error.contains("changed during model resolution"), "{error}");
    assert!(!source.root.join("unexpected-agent").exists());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(run.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["status"], "failed");
    assert!(
        !fs::read_to_string(run.join("journal.jsonl"))
            .unwrap()
            .contains("agent-started")
    );
}

#[test]
#[cfg(unix)]
fn process_timeout_reaps_descendants_before_late_effects() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let fixture = Fixture::new();
    let binary = fixture.root.join("fake-codex");
    // The descendant's late effect is gated on a `release` marker the test
    // creates only after the runtime has timed out, not on a clock, so the
    // only timing assumption left is that `sh` records the descendant within
    // the (generous) timeout. The poll is bounded so a leaked descendant
    // cannot outlive the test by more than ~10 s.
    fs::write(
        &binary,
        "#!/bin/sh\ncat >/dev/null\n\
         (i=0; while [ ! -f release ] && [ $i -lt 200 ]; do sleep 0.05; i=$((i+1)); done; touch late-effect) &\n\
         echo $! > descendant-pid\nwait\n",
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let error = bridge::invoke(
        "scripts/lib/codex-process.mjs",
        "runCodex",
        json!([{"bin":binary,"cwd":fixture.root,"prompt":"fixture","schema":{"type":"object","properties":{},"required":[],"additionalProperties":false},"model":"fixture-model","effort":"medium","timeoutMs":1500}]),
        |_, _| panic!(),
    )
    .unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    let pid: u32 = fs::read_to_string(fixture.root.join("descendant-pid"))
        .expect("the fake records its descendant well inside the 1.5 s timeout")
        .trim()
        .parse()
        .unwrap();
    let alive = || {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    while alive() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let survived = alive();
    if survived {
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status();
    }
    assert!(!survived, "descendant {pid} survived the timeout");
    // Positive control: a descendant that survived would now land its effect
    // within one 50 ms poll; a reaped one never can.
    fs::write(fixture.root.join("release"), "").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!fixture.root.join("late-effect").exists());
}

fn approved_plan() -> Value {
    json!({"project":"fixture","slug":"approved-slice","status":"approved","body":"Implement a = 2.","implements":"rdm:phase/example/phase-3-runtime"})
}
fn rejects_plan_field(field: &str, value: Value) {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["planSlug"] = json!("approved-slice");
    let mut plan = approved_plan();
    plan[field] = value;
    let error = fixture
        .review(spec, |name, args| {
            assert_eq!(name, "rdm", "invalid plan must reject before judgment");
            assert_eq!(args[0][0], "plan");
            Ok(plan.clone())
        })
        .unwrap_err();
    assert!(
        error.contains("approved plan in the selected project"),
        "{error}"
    );
}
#[test]
fn code_review_rejects_unapproved_plan() {
    rejects_plan_field("status", json!("draft"));
}
#[test]
fn code_review_rejects_plan_from_wrong_project() {
    rejects_plan_field("project", json!("other"));
}
#[test]
fn code_review_rejects_wrong_plan_slug() {
    rejects_plan_field("slug", json!("other"));
}
#[test]
fn code_review_rejects_empty_approved_plan() {
    rejects_plan_field("body", json!("  "));
}
#[test]
fn code_review_rejects_plan_implementing_another_item() {
    let fixture = Fixture::new();
    let mut spec = phase_spec(&fixture);
    spec["planSlug"] = json!("approved-slice");
    let branch = git(&fixture.root, &["symbolic-ref", "--short", "HEAD"]);
    let mut plan = approved_plan();
    plan["implements"] = json!("rdm:phase/other/phase-3-runtime");
    let error = fixture
        .review(spec, |name, args| {
            assert_eq!(name, "rdm", "unrelated plan must reject before judgment");
            Ok(match args[0][0].as_str().unwrap() {
                "phase" => phase_item(),
                "plan" => plan.clone(),
                "worktree" => json!([{"item":"example","path":fixture.root,"branch":branch}]),
                other => panic!("unexpected command {other}"),
            })
        })
        .unwrap_err();
    assert!(error.contains("does not implement"), "{error}");
}
#[test]
fn code_review_rejects_approved_plan_drift() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec();
    spec["planSlug"] = json!("approved-slice");
    let mut plan = approved_plan();
    let error = fixture
        .review(spec, |name, args| {
            if name == "rdm" {
                return Ok(plan.clone());
            }
            plan["body"] = json!("Changed scope while reviewing");
            reply(name, args)
        })
        .unwrap_err();
    assert!(error.contains("Approved plan changed"), "{error}");
}
#[test]
fn plan_review_phase_context_pins_source_range_and_checkout() {
    let fixture = Fixture::new();
    let plan_dir = tempfile::tempdir().unwrap();
    let plan = plan_dir.path().canonicalize().unwrap().join("plan.md");
    fs::write(&plan, "Implement a = 2.").unwrap();
    let branch = git(&fixture.root, &["symbolic-ref", "--short", "HEAD"]);
    let mut prompts = Vec::new();
    let result=fixture.review_plan(json!({"planFile":plan,"item":{"type":"phase","roadmap":"example","phase":"phase-3-runtime"},"base":fixture.base,"head":fixture.head,"reviewers":["code-change"]}),|name,args|{
        if name=="rdm" {return Ok(if args[0][0]=="phase" {phase_item()}else{json!([{"item":"example","path":fixture.root,"branch":branch}])});}
        prompts.push(args[0].as_str().unwrap().to_owned());reply(name,args)
    }).unwrap();
    assert_eq!(result["coverage"]["complete"], true);
    assert_eq!(prompts.len(), 1);
    let prompt = &prompts[0];
    assert!(prompt.contains("review source"), "{prompt}");
    assert!(prompt.contains(fixture.root.to_str().unwrap()), "{prompt}");
    assert!(prompt.contains(&fixture.base), "{prompt}");
    assert!(prompt.contains(&fixture.head), "{prompt}");
    assert!(prompt.contains("phase-3-runtime"), "{prompt}");
    assert!(prompt.contains(&branch), "{prompt}");
}

#[test]
fn plan_review_rejects_source_revisions_without_item() {
    let fixture = Fixture::new();
    let plan_dir = tempfile::tempdir().unwrap();
    let plan = plan_dir.path().canonicalize().unwrap().join("plan.md");
    fs::write(&plan, "Implement a = 2.").unwrap();
    let error = fixture
        .review_plan(
            json!({"planFile": plan, "base": fixture.base, "head": fixture.head}),
            |_, _| panic!("an unbound source pin must fail before judgment"),
        )
        .unwrap_err();
    assert!(error.contains("require an explicit item"), "{error}");
}
