//! `rdm-measure scbench report` over fixture runs: a run record written as
//! `scbench run` writes it and, per unit, an SCBench checkpoint tree in
//! SCBench's full shapes ([`scbench_support`]). Nothing here runs SCBench or
//! spawns anything but `rdm-measure`; every assertion reads the report JSON,
//! the baseline JSON or the files written.

mod measure_support;
mod scbench_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use measure_support::{fails, json, ok};
use scbench_support::{
    Checkpoint, Eval, FileFixture, Inference, Quality, SymbolFixture, TraceFile, TraceUsage,
};
use serde_json::{Value, json};

const RDM_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_RDM_SHA: &str = "dddddddddddddddddddddddddddddddddddddddd";
const SCBENCH_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OTHER_SCBENCH_SHA: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const PROBLEMS_SHA: &str = "cccccccccccccccccccccccccccccccccccccccc";
const ENV_SHA256: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const EDITED_ENV_SHA256: &str = "2222222222222222222222222222222222222222222222222222222222222222";

/// The pins a fixture record carries.
#[derive(Clone)]
struct RecordPins {
    rdm_sha: Option<&'static str>,
    scbench_sha: &'static str,
    model: &'static str,
    environment: &'static str,
    /// The SHA-256 of the environment file the run copied; `None` for an
    /// environment named from the SCBench checkout.
    environment_sha256: Option<&'static str>,
}

/// A run on rdm's own environment file, with bytes hashing to `sha256`.
fn on_environment_file(sha256: &'static str) -> RecordPins {
    RecordPins {
        environment: "environments/pinned.yaml",
        environment_sha256: Some(sha256),
        ..RecordPins::default()
    }
}

impl Default for RecordPins {
    fn default() -> Self {
        Self {
            rdm_sha: Some(RDM_SHA),
            scbench_sha: SCBENCH_SHA,
            model: "opus-5.5",
            environment: "docker-python3.12-uv",
            environment_sha256: None,
        }
    }
}

/// One unit of a fixture run.
struct UnitSpec {
    arm: &'static str,
    group: Option<&'static str>,
    image: &'static str,
    seed: Option<u64>,
    finished: bool,
    checkpoints: Vec<Checkpoint>,
    lane: Option<Value>,
    /// `(signal, step)` of an interruption that stopped the unit; its run
    /// directory then also holds a truncated `evaluation.json`.
    interrupted: Option<(&'static str, &'static str)>,
}

/// A temp tree holding the stand-in rdm checkout's `bench/scbench/` (the
/// manifest directory, where baselines land) and the runs.
struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(tmp.path()).expect("canonical tmp");
        std::fs::create_dir_all(root.join("rdm/bench/scbench")).expect("manifest dir");
        Self { _tmp: tmp, root }
    }

    fn manifest_path(&self) -> PathBuf {
        self.root.join("rdm/bench/scbench/manifest.toml")
    }

    fn baseline(&self, name: &str) -> PathBuf {
        self.root
            .join("rdm/bench/scbench/baselines")
            .join(format!("{name}.json"))
    }

    /// Writes a schema-2 run `name` (or a phase 1-4 record with
    /// `schema2: false`) over problems mvvault and xjq, two checkpoints
    /// each, and each unit's checkpoint tree; returns its dir.
    fn write_run(
        &self,
        name: &str,
        schema2: bool,
        pins: &RecordPins,
        units: &[UnitSpec],
    ) -> PathBuf {
        self.write_run_over(name, schema2, pins, units, &[("mvvault", 2), ("xjq", 2)])
    }

    /// [`Fixture::write_run`] over `problems`, each `(name, checkpoints)`.
    fn write_run_over(
        &self,
        name: &str,
        schema2: bool,
        pins: &RecordPins,
        units: &[UnitSpec],
        problems: &[(&str, u64)],
    ) -> PathBuf {
        let dir = self.root.join("runs").join(name);
        let mut arms = Vec::new();
        let mut arm_names: Vec<&str> = Vec::new();
        for u in units {
            if !arm_names.contains(&u.arm) {
                arm_names.push(u.arm);
            }
            let run_dir = match u.seed {
                Some(s) if schema2 => dir.join(u.arm).join(format!("seed-{s}/output")),
                _ => dir.join(u.arm).join("output"),
            };
            std::fs::create_dir_all(&run_dir).expect("run dir");
            for c in &u.checkpoints {
                scbench_support::write(&run_dir, c);
            }
            if u.interrupted.is_some() {
                // The half-written evaluation an interrupted eval leaves.
                let eval = run_dir.join("mvvault/checkpoint_1/evaluation.json");
                std::fs::create_dir_all(eval.parent().expect("parent")).expect("mkdir");
                std::fs::write(&eval, "{\"pass").expect("truncated evaluation");
            }
            let mut arm = json!({
                "name": u.arm,
                "image": u.image,
                "graded_dir": if u.image == "rdm" { json!("/workspace") } else { Value::Null },
                "agent_config": {},
                "run_config": {},
                "run_dir": run_dir,
                "lane": u.lane,
            });
            if let Some(g) = u.group {
                arm["group"] = json!(g);
            }
            if let Some((signal, step)) = u.interrupted {
                arm["interrupted"] = json!({
                    "signal": signal,
                    "step": step,
                    "at": "2026-01-01T00:30:00.000Z",
                    "killed": false,
                    "removed_containers": ["c1"],
                });
            }
            if schema2 {
                arm["seed"] = json!(u.seed);
                arm["finished"] = if u.finished {
                    json!("2026-01-01T01:00:00.000Z")
                } else {
                    Value::Null
                };
            }
            arms.push(arm);
        }
        let subset: Vec<&str> = problems.iter().map(|p| p.0).collect();
        let checkpoints: serde_json::Map<String, Value> = problems
            .iter()
            .map(|(p, n)| ((*p).to_owned(), json!(n)))
            .collect();
        let mut problems = json!({
            "repo": "https://example.invalid/scb-problems",
            "sha": PROBLEMS_SHA,
            "subset": subset,
        });
        if schema2 {
            problems["checkpoints"] = Value::Object(checkpoints);
        }
        let mut record = json!({
            "manifest": {
                "scbench": { "repo": "https://example.invalid/scbench", "sha": pins.scbench_sha },
                "problems": problems,
                "agent": {
                    "provider": "claude_code_oauth",
                    "model": pins.model,
                    "model_file": "models/opus-5.5.yaml",
                    "thinking": "xhigh",
                    "claude_code_version": "2.1.322",
                    "pass_policy": "all-cases",
                    "environment": pins.environment,
                    "step_limit": 100,
                    "cost_limit": 0.0,
                    "net_cost_limit": 0.0,
                },
                "arm": arm_names.iter().map(|n| json!({ "name": n, "prompt": "p.jinja" })).collect::<Vec<_>>(),
            },
            "manifest_path": self.manifest_path(),
            "rdm": { "sha": pins.rdm_sha },
            "observed": { "uv": "uv 0.0.0", "docker": "99.0.0", "claude": "2.1.322 (Claude Code)" },
            "model_file": null,
            "arms": arms,
            "commands": [],
        });
        if let Some(sha256) = pins.environment_sha256 {
            record["environment_file"] = json!({
                "source": self.root.join("rdm/bench/scbench").join(pins.environment),
                "installed": dir.join("environment.yaml"),
                "sha256": sha256,
            });
        }
        if schema2 {
            record["schema"] = json!(2);
            record["seeds"] = json!([1, 2, 3]);
            record["selected_arms"] = json!(arm_names);
        }
        std::fs::create_dir_all(&dir).expect("run dir");
        std::fs::write(
            dir.join("rdm-scbench-run.json"),
            serde_json::to_string_pretty(&record).expect("record json"),
        )
        .expect("write record");
        dir
    }
}

fn report(run: &Path, extra: &[&str]) -> Output {
    let run = run.display().to_string();
    let mut args = vec!["scbench", "report", "--run", run.as_str()];
    args.extend_from_slice(extra);
    measure_support::run(&args)
}

fn report_json(run: &Path, extra: &[&str]) -> Value {
    let mut args = vec!["--format", "json"];
    args.extend_from_slice(extra);
    json(&ok(&report(run, &args)))
}

// --- The main fixture ------------------------------------------------------

/// `(name, group, image)` of the fixture arms; the index is `A` below.
const ARMS: [(&str, &str, &str); 3] = [
    ("just-solve", "control", "stock"),
    ("anti_slop", "control", "stock"),
    ("full-lane", "rdm", "rdm"),
];

/// How a variant of the main fixture shifts its values.
#[derive(Clone, Copy, Default)]
struct Shift {
    /// Added to every checkpoint's `usage.cost`.
    cost: f64,
}

/// Arm `a`, seed `s` of the main fixture. Problems mvvault (`P` = 0) and xjq
/// (`P` = 1), checkpoints `c` = 1, 2 each, so four per unit:
///
/// - the first `passes(a, s)` checkpoints (mvvault 1, 2, xjq 1, 2) pass:
///   just-solve `s`, anti_slop `s - 1`, full-lane `s + 1`
/// - `functions.cc_max` = base(a) + s + 2c + P with base 10, 12, 4;
///   `cc_high_count` = c + s; `depth_max` = 2 + c; `lint.errors` = s·c;
///   `single_use_functions` = c; `trivial_wrappers` = s;
///   `lines.loc` = 100c + 10s; two files with MI 50 + 10c − s each
/// - per checkpoint: `elapsed` 30 + s, `cost` 0.5 + 0.25s + 0.5a (+ shift),
///   5 steps, tokens 1000s / 100 / 10 / 1
fn unit_checkpoints(a: usize, s: u64, shift: Shift) -> Vec<Checkpoint> {
    let passes = match a {
        0 => s,
        1 => s - 1,
        _ => s + 1,
    };
    let base = [10.0, 12.0, 4.0][a];
    let sf = s as f64;
    let mut out = Vec::new();
    for (pi, problem) in ["mvvault", "xjq"].into_iter().enumerate() {
        for c in 1..=2u32 {
            let k = (pi * 2) as u64 + u64::from(c) - 1;
            let cf = f64::from(c);
            out.push(Checkpoint {
                problem: problem.to_owned(),
                name: format!("checkpoint_{c}"),
                order: c,
                eval: Some(Eval {
                    passed: k < passes,
                    infra: false,
                }),
                quality: Some(Quality {
                    cc_max: base + sf + 2.0 * cf + pi as f64,
                    cc_high_count: cf + sf,
                    depth_max: 2.0 + cf,
                    lint_errors: sf * cf,
                    single_use_functions: cf,
                    trivial_wrappers: sf,
                    loc: 100.0 * cf + 10.0 * sf,
                    mi_sum: 2.0 * (50.0 + 10.0 * cf - sf),
                    file_count: 2,
                }),
                inference: Some(Inference {
                    elapsed: 30.0 + sf,
                    cost: 0.5 + 0.25 * sf + 0.5 * a as f64 + shift.cost,
                    steps: 5,
                    input: 1000 * s,
                    output: 100,
                    cache_read: 10,
                    cache_write: 1,
                }),
                stream: None,
            });
        }
    }
    out
}

/// The full-lane lane record for seed `s`: `s - 1` lane failures (seed 2
/// parked; seed 3 parked and escalated).
fn lane(s: u64) -> Value {
    let row = |name: &str, reason: Option<&str>| {
        json!({
            "checkpoint": name,
            "order": 1,
            "plan_repo": null,
            "phase": null,
            "status": null,
            "outcome": if reason.is_some() { "lane-failure" } else { "landed" },
            "reason": reason,
            "detail": null,
        })
    };
    let reasons: Vec<Option<&str>> = match s {
        1 => vec![None, None, None, None],
        2 => vec![Some("parked"), None, None, None],
        _ => vec![Some("parked"), Some("escalated"), None, None],
    };
    json!({ "problems": [
        { "problem": "mvvault", "plan_repo": null,
          "checkpoints": [row("checkpoint_1", reasons[0]), row("checkpoint_2", reasons[1])] },
        { "problem": "xjq", "plan_repo": null,
          "checkpoints": [row("checkpoint_1", reasons[2]), row("checkpoint_2", reasons[3])] },
    ]})
}

fn main_units(shift: Shift) -> Vec<UnitSpec> {
    let mut units = Vec::new();
    for s in 1..=3 {
        for (a, (arm, group, image)) in ARMS.into_iter().enumerate() {
            units.push(UnitSpec {
                arm,
                group: Some(group),
                image,
                seed: Some(s),
                finished: true,
                checkpoints: unit_checkpoints(a, s, shift),
                lane: (image == "rdm").then(|| lane(s)),
                interrupted: None,
            });
        }
    }
    units
}

fn arm<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["arms"]
        .as_array()
        .expect("arms")
        .iter()
        .find(|a| a["name"] == name)
        .unwrap_or_else(|| panic!("no arm {name}"))
}

fn values(stat: &Value) -> Vec<f64> {
    stat["samples"]
        .as_array()
        .expect("samples")
        .iter()
        .map(|s| s["value"].as_f64().expect("value"))
        .collect()
}

/// `stat` has `n` samples equal to `want` and their mean, and an interval
/// within them around the mean.
fn assert_stat(stat: &Value, want: &[f64], ctx: &str) {
    assert_eq!(values(stat), want, "{ctx}: {stat}");
    assert_eq!(stat["n"], want.len(), "{ctx}");
    let mean = want.iter().sum::<f64>() / want.len() as f64;
    assert_eq!(stat["mean"].as_f64(), Some(mean), "{ctx}");
    let lo = stat["ci_low"].as_f64().expect("ci_low");
    let hi = stat["ci_high"].as_f64().expect("ci_high");
    let min = want.iter().copied().fold(f64::INFINITY, f64::min);
    let max = want.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        min <= lo && lo <= mean && mean <= hi && hi <= max,
        "{ctx}: {min} <= {lo} <= {mean} <= {hi} <= {max}"
    );
}

#[test]
fn report_summarises_each_arm_with_seed_cis() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let r = report_json(&run, &[]);
    let names: Vec<_> = r["arms"]
        .as_array()
        .expect("arms")
        .iter()
        .map(|a| a["name"].clone())
        .collect();
    assert_eq!(
        names,
        [json!("just-solve"), json!("anti_slop"), json!("full-lane")]
    );
    let tokens = [4444.0, 8444.0, 12444.0];
    let wall = [124.0, 128.0, 132.0];
    for (name, pass, cost) in [
        ("just-solve", [0.25, 0.5, 0.75], [3.0, 4.0, 5.0]),
        ("anti_slop", [0.0, 0.25, 0.5], [5.0, 6.0, 7.0]),
        ("full-lane", [0.5, 0.75, 1.0], [7.0, 8.0, 9.0]),
    ] {
        let a = arm(&r, name);
        assert_eq!(a["seeds"], json!([1, 2, 3]), "{name}");
        let s = &a["summary"];
        assert_stat(&s["pass_rate"], &pass, &format!("{name} pass_rate"));
        assert_stat(&s["cost_usd"], &cost, &format!("{name} cost_usd"));
        assert_stat(&s["tokens_total"], &tokens, &format!("{name} tokens_total"));
        assert_stat(
            &s["wall_clock_seconds"],
            &wall,
            &format!("{name} wall_clock"),
        );
    }
    let fl = arm(&r, "full-lane");
    assert_stat(
        &fl["summary"]["lane_failures"],
        &[0.0, 1.0, 2.0],
        "lane_failures",
    );
    assert_eq!(
        fl["lane_failure_reasons"],
        json!({ "parked": 2, "escalated": 1 })
    );
    let js = arm(&r, "just-solve");
    assert_eq!(js["summary"]["lane_failures"], Value::Null);
    assert_eq!(js["lane_failure_reasons"], Value::Null);
    assert_eq!(js["group"], "control");
    assert_eq!(fl["group"], "rdm");
    assert_eq!(r["skipped_runs"], json!([]));
    assert_eq!(r["pass_policy"], "all-cases");
    assert_eq!(r["bootstrap"]["resamples"], 10000);
}

#[test]
fn report_gives_per_checkpoint_erosion_and_deltas_with_cis() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let r = report_json(&run, &[]);
    let js = arm(&r, "just-solve");
    let cps: Vec<(String, String)> = js["checkpoints"]
        .as_array()
        .expect("checkpoints")
        .iter()
        .map(|c| {
            (
                c["problem"].as_str().expect("p").to_owned(),
                c["checkpoint"].as_str().expect("c").to_owned(),
            )
        })
        .collect();
    let want: Vec<(String, String)> = [
        ("mvvault", "checkpoint_1"),
        ("mvvault", "checkpoint_2"),
        ("xjq", "checkpoint_1"),
        ("xjq", "checkpoint_2"),
    ]
    .map(|(p, c)| (p.to_owned(), c.to_owned()))
    .into();
    assert_eq!(cps, want);
    let cp2 = &js["checkpoints"][1];
    assert_eq!(cp2["order"], 2);
    let m = &cp2["metrics"];
    assert_stat(&m["cc_max"], &[15.0, 16.0, 17.0], "cc_max");
    assert_stat(&m["cc_high_count"], &[3.0, 4.0, 5.0], "cc_high_count");
    assert_stat(&m["mi_mean"], &[69.0, 68.0, 67.0], "mi_mean");
    assert_stat(&m["max_nesting_depth"], &[4.0, 4.0, 4.0], "nesting");
    assert_stat(&m["lint_errors"], &[2.0, 4.0, 6.0], "lint_errors");
    assert_stat(&m["single_use_functions"], &[2.0, 2.0, 2.0], "single_use");
    assert_stat(&m["trivial_wrappers"], &[1.0, 2.0, 3.0], "trivial_wrappers");
    assert_stat(&cp2["delta"]["cc_max"], &[2.0, 2.0, 2.0], "delta.cc_max");
    // Seed 1 passes only mvvault checkpoint_1; seeds 2 and 3 pass checkpoint_2.
    assert_stat(&cp2["passed"], &[0.0, 1.0, 1.0], "passed");
    assert_eq!(js["checkpoints"][0]["delta"]["cc_max"], Value::Null);

    let s = &js["summary"];
    assert_stat(&s["cc_max_final"], &[15.5, 16.5, 17.5], "cc_max_final");
    assert_stat(&s["cc_max_change"], &[2.0, 2.0, 2.0], "cc_max_change");
    assert_stat(&s["mi_mean_final"], &[69.0, 68.0, 67.0], "mi_mean_final");
}

#[test]
fn report_compares_each_rdm_arm_with_each_control() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let r = report_json(&run, &[]);
    let pairs: Vec<_> = r["comparisons"]
        .as_array()
        .expect("comparisons")
        .iter()
        .map(|c| (c["rdm"].clone(), c["control"].clone()))
        .collect();
    assert_eq!(
        pairs,
        [
            (json!("full-lane"), json!("just-solve")),
            (json!("full-lane"), json!("anti_slop")),
        ]
    );
    let keys: Vec<Value> = r["metrics"]
        .as_array()
        .expect("metrics")
        .iter()
        .map(|m| m["key"].clone())
        .collect();
    for c in r["comparisons"].as_array().expect("comparisons") {
        let got: Vec<Value> = c["metrics"]
            .as_object()
            .expect("metrics")
            .keys()
            .map(|k| json!(k))
            .collect();
        let mut want = keys.clone();
        want.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        assert_eq!(got, want);
        assert_eq!(c["metrics"]["lane_failures"], Value::Null);
    }
    let vs_js = &r["comparisons"][0]["metrics"];
    for (metric, estimate) in [
        ("pass_rate", 0.25),
        ("cost_usd", 4.0),
        ("cc_max_final", -6.0),
        ("steps", 0.0),
    ] {
        let d = &vs_js[metric];
        assert_eq!(d["estimate"].as_f64(), Some(estimate), "{metric}: {d}");
        let lo = d["ci_low"].as_f64().expect("ci_low");
        let hi = d["ci_high"].as_f64().expect("ci_high");
        assert!(lo <= estimate && estimate <= hi, "{metric}: {d}");
        assert_eq!((d["n_a"].clone(), d["n_b"].clone()), (json!(3), json!(3)));
    }
    assert_eq!(vs_js["cc_max_final"]["excludes_zero"], true);
    assert_eq!(vs_js["steps"]["excludes_zero"], false);
    let vs_as = &r["comparisons"][1]["metrics"];
    assert_eq!(vs_as["pass_rate"]["estimate"].as_f64(), Some(0.5));
}

#[test]
fn report_pass_follows_the_pass_policy() {
    let f = Fixture::new();
    let mut infra = scbench_support::simple("mvvault", "checkpoint_2", 2);
    infra.eval = Some(Eval {
        passed: true,
        infra: true,
    });
    let mut unevaluated = scbench_support::simple("xjq", "checkpoint_1", 1);
    unevaluated.eval = None;
    let mut failing = scbench_support::simple("xjq", "checkpoint_2", 2);
    failing.eval = Some(Eval {
        passed: false,
        infra: false,
    });
    let run = f.write_run(
        "policy",
        true,
        &RecordPins::default(),
        &[UnitSpec {
            arm: "just-solve",
            group: Some("control"),
            image: "stock",
            seed: Some(1),
            finished: true,
            checkpoints: vec![
                scbench_support::simple("mvvault", "checkpoint_1", 1),
                infra,
                unevaluated,
                failing,
            ],
            lane: None,
            interrupted: None,
        }],
    );
    let r = report_json(&run, &[]);
    let js = arm(&r, "just-solve");
    let passed: Vec<_> = js["checkpoints"]
        .as_array()
        .expect("checkpoints")
        .iter()
        .map(|c| (c["checkpoint"].clone(), c["passed"]["mean"].clone()))
        .collect();
    assert_eq!(
        passed,
        [
            (json!("checkpoint_1"), json!(1.0)),
            (json!("checkpoint_2"), json!(0.0)),
            (json!("checkpoint_1"), json!(0.0)),
            (json!("checkpoint_2"), json!(0.0)),
        ]
    );
    assert_eq!(js["summary"]["pass_rate"]["mean"], json!(0.25));
}

/// A full-lane checkpoint the wrapper resumed once: its `agent/stdout.jsonl`
/// holds two `claude` processes of one session, and its
/// `inference_result.json` is what SCBench writes for that stream (the last
/// result's cumulative `total_cost_usd`, every assistant message as a step,
/// the last result's per-turn `usage` as `net_tokens`). The report's cost
/// and steps cover both processes, and its tokens are the final result's
/// `modelUsage`.
#[test]
fn resumed_checkpoint_usage_covers_every_process() {
    let f = Fixture::new();
    let assistant = |id: &str| {
        json!({
            "type": "assistant",
            "message": { "id": id, "usage": { "input_tokens": 1, "output_tokens": 1 } },
        })
        .to_string()
    };
    let init = json!({ "type": "system", "subtype": "init", "session_id": "s1" }).to_string();
    let stream = [
        init.clone(),
        assistant("msg-1"),
        assistant("msg-2"),
        json!({
            "type": "result",
            "session_id": "s1",
            "total_cost_usd": 1.0,
            "usage": { "input_tokens": 2, "output_tokens": 20,
                       "cache_read_input_tokens": 200, "cache_creation_input_tokens": 5 },
            "modelUsage": { "claude-opus-5-5": {
                "inputTokens": 10, "outputTokens": 100,
                "cacheReadInputTokens": 1000, "cacheCreationInputTokens": 50 } },
        })
        .to_string(),
        init,
        assistant("msg-3"),
        json!({
            "type": "result",
            "session_id": "s1",
            "total_cost_usd": 1.5,
            "usage": { "input_tokens": 3, "output_tokens": 30,
                       "cache_read_input_tokens": 300, "cache_creation_input_tokens": 7 },
            "modelUsage": { "claude-opus-5-5": {
                "inputTokens": 15, "outputTokens": 160,
                "cacheReadInputTokens": 1600, "cacheCreationInputTokens": 80 } },
        })
        .to_string(),
    ]
    .join("\n")
        + "\n";
    let mut cp = scbench_support::simple("mvvault", "checkpoint_1", 1);
    cp.inference = Some(Inference {
        elapsed: 60.0,
        cost: 1.5,
        steps: 3,
        input: 3,
        output: 30,
        cache_read: 300,
        cache_write: 7,
    });
    cp.stream = Some(stream);
    let run = f.write_run(
        "resumed",
        true,
        &RecordPins::default(),
        &[UnitSpec {
            arm: "full-lane",
            group: Some("rdm"),
            image: "rdm",
            seed: Some(1),
            finished: true,
            checkpoints: vec![cp],
            lane: None,
            interrupted: None,
        }],
    );
    let r = report_json(&run, &[]);
    let s = &arm(&r, "full-lane")["summary"];
    for (key, want) in [
        ("cost_usd", 1.5),
        ("steps", 3.0),
        ("tokens_input", 15.0),
        ("tokens_output", 160.0),
        ("tokens_cache_read", 1600.0),
        ("tokens_cache_write", 80.0),
        ("tokens_total", 15.0 + 160.0 + 1600.0 + 80.0),
    ] {
        assert_eq!(values(&s[key]), [want], "{key}: {}", s[key]);
    }
}

/// A checkpoint the agent never reached counts as a failure: the pass-rate
/// denominator is the manifest's checkpoint count (mvvault 2, xjq 2), not
/// the checkpoints on disk.
#[test]
fn report_pass_rate_counts_unreached_checkpoints_as_failures() {
    let f = Fixture::new();
    let unit = |seed: u64, checkpoints: Vec<Checkpoint>| UnitSpec {
        arm: "just-solve",
        group: Some("control"),
        image: "stock",
        seed: Some(seed),
        finished: true,
        checkpoints,
        lane: None,
        interrupted: None,
    };
    let run = f.write_run(
        "unreached",
        true,
        &RecordPins::default(),
        &[
            // mvvault checkpoint_2 missing and no xjq directory: 1 of 4.
            unit(
                1,
                vec![scbench_support::simple("mvvault", "checkpoint_1", 1)],
            ),
            // xjq checkpoint_2 missing: 3 of 4.
            unit(
                2,
                vec![
                    scbench_support::simple("mvvault", "checkpoint_1", 1),
                    scbench_support::simple("mvvault", "checkpoint_2", 2),
                    scbench_support::simple("xjq", "checkpoint_1", 1),
                ],
            ),
        ],
    );
    assert!(!run.join("just-solve/seed-1/output/xjq").exists());
    let r = report_json(&run, &[]);
    assert_eq!(
        arm(&r, "just-solve")["summary"]["pass_rate"]["samples"],
        json!([
            { "seed": 1, "value": 0.25 },
            { "seed": 2, "value": 0.75 },
        ])
    );
}

#[test]
fn report_is_deterministic() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    ok(&report(&run, &[]));
    let first = std::fs::read(run.join("rdm-scbench-report.json")).expect("report");
    ok(&report(&run, &[]));
    let second = std::fs::read(run.join("rdm-scbench-report.json")).expect("report");
    assert_eq!(first, second);
}

#[test]
fn report_skips_unfinished_runs() {
    let f = Fixture::new();
    let mut units = main_units(Shift::default());
    let unfinished = units
        .iter_mut()
        .find(|u| u.arm == "full-lane" && u.seed == Some(3))
        .expect("unit");
    unfinished.finished = false;
    let run = f.write_run("a", true, &RecordPins::default(), &units);
    let r = report_json(&run, &[]);
    let fl = arm(&r, "full-lane");
    assert_eq!(fl["seeds"], json!([1, 2]));
    assert_eq!(fl["summary"]["pass_rate"]["n"], 2);
    assert_eq!(values(&fl["summary"]["pass_rate"]), [0.5, 0.75]);
    assert_eq!(
        r["skipped_runs"],
        json!([{ "arm": "full-lane", "seed": 3, "reason": "not finished" }])
    );
}

#[test]
fn report_lists_an_interrupted_unit_as_not_finished() {
    let f = Fixture::new();
    let mut units = main_units(Shift::default());
    let interrupted = units
        .iter_mut()
        .find(|u| u.arm == "full-lane" && u.seed == Some(3))
        .expect("unit");
    interrupted.finished = false;
    interrupted.interrupted = Some(("SIGTERM", "run"));
    // One checkpoint's inference files only, beside the truncated evaluation.
    interrupted.checkpoints.truncate(1);
    for c in &mut interrupted.checkpoints {
        c.eval = None;
        c.quality = None;
    }
    let run = f.write_run("a", true, &RecordPins::default(), &units);
    let o = report(&run, &["--format", "json"]);
    assert_eq!(o.status.code(), Some(0));
    let r = json(&ok(&o));
    assert_eq!(
        r["skipped_runs"],
        json!([{
            "arm": "full-lane",
            "seed": 3,
            "reason": "not finished: interrupted by SIGTERM during run",
        }])
    );
    assert_eq!(arm(&r, "full-lane")["seeds"], json!([1, 2]));
    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("## Skipped runs\n\n- full-lane seed 3: not finished: interrupted by SIGTERM during run\n"),
        "{md}"
    );
}

#[test]
fn report_reads_a_phase_1_to_4_record() {
    let f = Fixture::new();
    let units: Vec<UnitSpec> = [
        ("just-solve", "stock", 0usize),
        ("just-solve-rdm", "rdm", 2),
    ]
    .into_iter()
    .map(|(name, image, a)| UnitSpec {
        arm: name,
        group: None,
        image,
        seed: None,
        finished: true,
        checkpoints: unit_checkpoints(a, 2, Shift::default()),
        lane: None,
        interrupted: None,
    })
    .collect();
    let run = f.write_run("old", false, &RecordPins::default(), &units);
    let r = report_json(&run, &[]);
    for (name, group, pass) in [
        ("just-solve", "control", 0.5),
        ("just-solve-rdm", "rdm", 0.75),
    ] {
        let a = arm(&r, name);
        assert_eq!(a["group"], group, "{name}");
        assert_eq!(a["seeds"], json!([null]), "{name}");
        let p = &a["summary"]["pass_rate"];
        assert_eq!(p["n"], 1, "{name}");
        assert_eq!(p["ci_low"], Value::Null, "{name}");
        assert_eq!(p["ci_high"], Value::Null, "{name}");
        // No manifest checkpoint counts: the denominator is the four observed.
        assert_eq!(
            p["samples"],
            json!([{ "seed": null, "value": pass }]),
            "{name}"
        );
    }
    let d = &r["comparisons"][0]["metrics"]["pass_rate"];
    assert_eq!(d["estimate"].as_f64(), Some(0.25));
    assert_eq!(d["ci_low"], Value::Null);
}

#[test]
fn report_writes_markdown_and_json() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let stdout = ok(&report(&run, &[]));
    let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md report");
    assert_eq!(stdout, md);
    let report =
        json(&std::fs::read_to_string(run.join("rdm-scbench-report.json")).expect("json report"));
    assert_eq!(report["schema"], 12);
    assert_eq!(report["run"], json!(run));
}

#[test]
fn report_names_the_runs_environment() {
    let f = Fixture::new();
    for (name, pins, want) in [
        ("upstream", RecordPins::default(), "docker-python3.12-uv"),
        (
            "file",
            on_environment_file(ENV_SHA256),
            "environments/pinned.yaml@111111111111",
        ),
    ] {
        let run = f.write_run(name, true, &pins, &main_units(Shift::default()));
        let r = json(&ok(&report(&run, &["--format", "json"])));
        assert_eq!(r["pins"]["environment"], want);
        let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md report");
        assert!(md.contains(&format!("- environment: `{want}`\n")), "{md}");
    }
}

#[test]
fn report_names_a_malformed_scbench_file() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let bad = run.join("anti_slop/seed-2/output/xjq/checkpoint_1/evaluation.json");
    std::fs::write(&bad, "{not json").expect("corrupt");
    let err = fails(&report(&run, &[]));
    assert!(err.contains(&bad.display().to_string()), "stderr: {err}");
    assert!(!run.join("rdm-scbench-report.json").exists());
}

// --- Baselines -------------------------------------------------------------

#[test]
fn save_baseline_writes_the_six_pins() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    ok(&report(&run, &["--save-baseline", "first"]));
    let path = f.baseline("first");
    let b = json(&std::fs::read_to_string(&path).expect("baseline written"));
    assert_eq!(b["name"], "first");
    assert_eq!(
        b["pins"],
        json!({
            "rdm_sha": RDM_SHA,
            "scbench_sha": SCBENCH_SHA,
            "problems_sha": PROBLEMS_SHA,
            "model": "opus-5.5",
            "claude_code_version": "2.1.322",
            "environment": "docker-python3.12-uv",
        })
    );
    // `2026-07-01T14:30:05Z`: whole seconds.
    let saved = b["saved"].as_str().expect("saved");
    assert_eq!(saved.len(), 20, "{saved}");
    assert!(saved.ends_with('Z'), "{saved}");
    assert_eq!(b["observed_claude"], "2.1.322 (Claude Code)");
    assert_eq!(b["source_run"], json!(run));
    assert_eq!(b["report"]["baseline"], Value::Null);
    for a in b["report"]["arms"].as_array().expect("arms") {
        assert_eq!(
            a["summary"]["pass_rate"]["samples"]
                .as_array()
                .map(Vec::len),
            Some(3),
            "{}",
            a["name"]
        );
    }
}

#[test]
fn save_baseline_refuses_an_existing_name_and_a_bad_name() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    ok(&report(&run, &["--save-baseline", "first"]));
    let path = f.baseline("first");
    let before = std::fs::read(&path).expect("baseline");
    let err = fails(&report(&run, &["--save-baseline", "first"]));
    assert!(err.contains(&path.display().to_string()), "stderr: {err}");
    assert_eq!(std::fs::read(&path).expect("baseline"), before);

    let other = f.write_run(
        "b",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let err = fails(&report(&other, &["--save-baseline", "../x"]));
    assert!(
        err.contains("--save-baseline") && err.contains("../x"),
        "stderr: {err}"
    );
    assert!(!f.root.join("rdm/bench/scbench/x.json").exists());
    assert!(!f.baseline("x").exists());
    assert!(!other.join("rdm-scbench-report.json").exists());
    assert!(!other.join("rdm-scbench-report.md").exists());
}

#[test]
fn save_baseline_refuses_a_missing_pin() {
    let f = Fixture::new();
    let pins = RecordPins {
        rdm_sha: None,
        ..RecordPins::default()
    };
    let run = f.write_run("a", true, &pins, &main_units(Shift::default()));
    let err = fails(&report(&run, &["--save-baseline", "first"]));
    assert!(err.contains("rdm_sha"), "stderr: {err}");
    assert!(!f.baseline("first").exists());
}

#[test]
fn baseline_comparison_places_runs_side_by_side() {
    let f = Fixture::new();
    let a = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    ok(&report(&a, &["--save-baseline", "first"]));
    let pins = RecordPins {
        rdm_sha: Some(OTHER_RDM_SHA),
        ..RecordPins::default()
    };
    let b = f.write_run("b", true, &pins, &main_units(Shift { cost: 1.0 }));
    let o = report(&b, &["--baseline", "first", "--format", "json"]);
    assert_eq!(o.status.code(), Some(0));
    let r = json(&ok(&o));
    let cmp = &r["baseline"];
    assert_eq!(cmp["name"], "first");
    assert_eq!(cmp["comparable"], true);
    assert_eq!(cmp["pin_differences"], json!([]));
    assert_eq!(
        cmp["rdm_sha"],
        json!({ "current": OTHER_RDM_SHA, "baseline": RDM_SHA })
    );
    assert_eq!(
        cmp["unmatched_arms"],
        json!({ "current_only": [], "baseline_only": [] })
    );
    for (name, pass, cost_a) in [
        ("just-solve", 0.5, 4.0),
        ("anti_slop", 0.25, 6.0),
        ("full-lane", 0.75, 8.0),
    ] {
        let x = cmp["arms"]
            .as_array()
            .expect("arms")
            .iter()
            .find(|x| x["name"] == name)
            .unwrap_or_else(|| panic!("no baseline arm {name}"));
        let m = &x["metrics"];
        assert_eq!(
            m["pass_rate"]["current"]["mean"].as_f64(),
            Some(pass),
            "{name}"
        );
        assert_eq!(
            m["pass_rate"]["baseline"]["mean"].as_f64(),
            Some(pass),
            "{name}"
        );
        assert_eq!(
            m["pass_rate"]["delta"]["estimate"].as_f64(),
            Some(0.0),
            "{name}"
        );
        // Run B pays 1 more per checkpoint, four checkpoints per seed.
        let cost = &m["cost_usd"];
        assert_eq!(cost["baseline"]["mean"].as_f64(), Some(cost_a), "{name}");
        assert_eq!(
            cost["current"]["mean"].as_f64(),
            Some(cost_a + 4.0),
            "{name}"
        );
        let d = &cost["delta"];
        assert_eq!(d["estimate"].as_f64(), Some(4.0), "{name}");
        let (lo, hi) = (
            d["ci_low"].as_f64().expect("lo"),
            d["ci_high"].as_f64().expect("hi"),
        );
        assert!(lo <= 4.0 && 4.0 <= hi, "{name}: {d}");
    }
}

#[test]
fn baseline_comparison_flags_differing_pins() {
    let f = Fixture::new();
    let a = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    ok(&report(&a, &["--save-baseline", "first"]));
    let pins = RecordPins {
        scbench_sha: OTHER_SCBENCH_SHA,
        model: "opus-6",
        ..RecordPins::default()
    };
    let mut units = main_units(Shift::default());
    units.push(UnitSpec {
        arm: "extra",
        group: Some("control"),
        image: "stock",
        seed: Some(1),
        finished: true,
        checkpoints: unit_checkpoints(0, 1, Shift::default()),
        lane: None,
        interrupted: None,
    });
    let c = f.write_run("c", true, &pins, &units);
    let o = report(&c, &["--baseline", "first", "--format", "json"]);
    assert_eq!(o.status.code(), Some(0));
    let r = json(&ok(&o));
    let cmp = &r["baseline"];
    assert_eq!(cmp["comparable"], false);
    assert_eq!(
        cmp["pin_differences"],
        json!([
            { "pin": "scbench_sha", "current": OTHER_SCBENCH_SHA, "baseline": SCBENCH_SHA },
            { "pin": "model", "current": "opus-6", "baseline": "opus-5.5" },
        ])
    );
    assert_eq!(
        cmp["unmatched_arms"],
        json!({ "current_only": ["extra"], "baseline_only": [] })
    );
}

/// `--baseline`'s comparison of a run with pins `current` against one saved
/// with pins `saved`, and the markdown report.
fn compare_pins(saved: &RecordPins, current: &RecordPins) -> (Value, String) {
    let f = Fixture::new();
    let a = f.write_run("a", true, saved, &main_units(Shift::default()));
    ok(&report(&a, &["--save-baseline", "first"]));
    let b = f.write_run("b", true, current, &main_units(Shift::default()));
    let r = json(&ok(&report(
        &b,
        &["--baseline", "first", "--format", "json"],
    )));
    let md = std::fs::read_to_string(b.join("rdm-scbench-report.md")).expect("md report");
    (r["baseline"].clone(), md)
}

#[test]
fn baseline_comparison_flags_a_differing_environment() {
    let file = "environments/pinned.yaml@111111111111";
    let (cmp, md) = compare_pins(&RecordPins::default(), &on_environment_file(ENV_SHA256));
    assert_eq!(cmp["comparable"], false);
    assert_eq!(
        cmp["pin_differences"],
        json!([
            { "pin": "environment", "current": file, "baseline": "docker-python3.12-uv" },
        ])
    );
    assert!(
        md.contains(&format!(
            "not comparable: environment differs ({file} vs docker-python3.12-uv)"
        )),
        "{md}"
    );
}

#[test]
fn baseline_comparison_flags_an_environment_file_edited_in_place() {
    let (cmp, _) = compare_pins(
        &on_environment_file(ENV_SHA256),
        &on_environment_file(EDITED_ENV_SHA256),
    );
    assert_eq!(cmp["comparable"], false);
    assert_eq!(
        cmp["pin_differences"],
        json!([{
            "pin": "environment",
            "current": "environments/pinned.yaml@222222222222",
            "baseline": "environments/pinned.yaml@111111111111",
        }])
    );
    let (same, _) = compare_pins(
        &on_environment_file(ENV_SHA256),
        &on_environment_file(ENV_SHA256),
    );
    assert_eq!(same["comparable"], true, "{same}");
}

// --- Application code, tests and regressions --------------------------------

/// A file row with `loc`, `lint`, `mi`, `single_use`, `trivial`.
fn file(
    path: &'static str,
    loc: f64,
    lint: f64,
    mi: f64,
    single_use: f64,
    trivial: f64,
) -> FileFixture {
    FileFixture {
        path,
        loc,
        lint_errors: lint,
        mi,
        single_use,
        trivial,
    }
}

fn symbol(path: &'static str, kind: &'static str, complexity: f64, depth: f64) -> SymbolFixture {
    SymbolFixture {
        path,
        kind,
        complexity,
        depth,
    }
}

/// The split fixture's rows at checkpoint `k` (1-3). Both arms have the
/// application files `main.py` (growing 10 lines a checkpoint) and
/// `lib/core.py`; just-solve's `main.py` carries 10 more lint findings.
/// Only full-lane has test files: `tests/test_core.py`, `tests/conftest.py`
/// and `test_cli.py`.
fn split_rows(k: u32, with_tests: bool) -> (Vec<FileFixture>, Vec<SymbolFixture>) {
    let main_loc = 100.0 + 10.0 * f64::from(k - 1);
    let main_lint = if with_tests { 3.0 } else { 13.0 };
    let mut files = vec![
        file("main.py", main_loc, main_lint, 60.0, 2.0, 1.0),
        file("lib/core.py", 200.0, 5.0, 40.0, 1.0, 0.0),
    ];
    let mut symbols = vec![
        symbol("main.py", "function", 11.0, 3.0),
        symbol("lib/core.py", "method", 10.0, 4.0),
        symbol("lib/core.py", "function", 12.0, 2.0),
        symbol("lib/core.py", "class", 30.0, 9.0),
        symbol("lib/core.py", "variable", 0.0, 0.0),
    ];
    if with_tests {
        files.extend([
            file("tests/test_core.py", 300.0, 20.0, 30.0, 10.0, 0.0),
            file("tests/conftest.py", 50.0, 4.0, 50.0, 1.0, 0.0),
            file("test_cli.py", 70.0, 6.0, 40.0, 3.0, 1.0),
        ]);
        symbols.extend([
            symbol("tests/test_core.py", "function", 2.0, 1.0),
            symbol("tests/test_core.py", "function", 15.0, 5.0),
            symbol("tests/conftest.py", "function", 1.0, 1.0),
            symbol("test_cli.py", "method", 3.0, 2.0),
        ]);
    }
    (files, symbols)
}

/// One `evaluation.json` test group: `(key, passed, failed)`.
type TestGroup<'a> = (&'a str, &'a [&'a str], &'a [&'a str]);

/// A run of full-lane (rdm) and just-solve (control), one seed each, over
/// mvvault checkpoints 1-3. Their `overall_quality.json` is
/// [`scbench_support::simple`]'s (`cc_max` 5, `sloc` 50, ...), deliberately
/// unlike the split figures. Full-lane's hidden test `t_b` passes at
/// checkpoint 1 and fails as a regression at checkpoints 2 and 3;
/// just-solve's never fails.
fn split_run(f: &Fixture, name: &str, pins: &RecordPins) -> PathBuf {
    let checkpoints: Vec<Checkpoint> = (1..=3)
        .map(|k| scbench_support::simple("mvvault", &format!("checkpoint_{k}"), k))
        .collect();
    let unit = |arm, group, image| UnitSpec {
        arm,
        group: Some(group),
        image,
        seed: Some(1),
        finished: true,
        checkpoints: checkpoints.clone(),
        lane: None,
        interrupted: None,
    };
    let run = f.write_run(
        name,
        true,
        pins,
        &[
            unit("full-lane", "rdm", "rdm"),
            unit("just-solve", "control", "stock"),
        ],
    );
    for (arm, rdm) in [("full-lane", true), ("just-solve", false)] {
        let out = run.join(arm).join("seed-1/output");
        let failing: &[&str] = if rdm { &["t_b"] } else { &[] };
        let passing: &[&str] = if rdm { &["t_a"] } else { &["t_a", "t_b"] };
        let results: [Vec<TestGroup>; 3] = [
            vec![("checkpoint_1-Core", &["t_a", "t_b"], &[])],
            vec![
                ("checkpoint_1-Regression", passing, failing),
                ("checkpoint_2-Core", &["t_c"], &[]),
            ],
            vec![
                ("checkpoint_1-Regression", passing, failing),
                ("checkpoint_2-Regression", &["t_c"], &[]),
                ("checkpoint_3-Core", &["t_d"], &[]),
            ],
        ];
        for (i, groups) in results.iter().enumerate() {
            let k = i as u32 + 1;
            let cp = format!("checkpoint_{k}");
            let (files, symbols) = split_rows(k, rdm);
            scbench_support::write_quality_rows(&out, "mvvault", &cp, &files, &symbols);
            scbench_support::write_test_results(&out, "mvvault", &cp, groups);
        }
    }
    run
}

/// The single value of a one-seed stat, `None` for `null`.
fn one(stat: &Value) -> Option<f64> {
    if stat.is_null() {
        return None;
    }
    let v = values(stat);
    assert_eq!(v.len(), 1, "{stat}");
    Some(v[0])
}

#[test]
fn application_metrics_count_only_application_files_and_tests_only_test_files() {
    let f = Fixture::new();
    let run = split_run(&f, "split", &RecordPins::default());
    let r = report_json(&run, &[]);
    let fl = arm(&r, "full-lane");
    let s = &fl["summary"];
    // main.py + lib/core.py at checkpoint 3; the class (cc 30, depth 9) and
    // the cc-10 method do not count toward cc_max / cc_high_count.
    for (key, want) in [
        ("app_cc_max_final", 12.0),
        ("app_cc_high_count_final", 2.0),
        ("app_mi_mean_final", 50.0),
        ("app_max_nesting_depth_final", 4.0),
        ("app_lint_errors_final", 8.0),
        ("app_single_use_functions_final", 3.0),
        ("app_trivial_wrappers_final", 1.0),
        ("app_sloc_final", 320.0),
        ("app_sloc_change", 20.0),
        ("app_lint_errors_change", 0.0),
        ("tests_cc_max_final", 15.0),
        ("tests_cc_high_count_final", 1.0),
        ("tests_mi_mean_final", 40.0),
        ("tests_max_nesting_depth_final", 5.0),
        ("tests_lint_errors_final", 30.0),
        ("tests_single_use_functions_final", 14.0),
        ("tests_trivial_wrappers_final", 1.0),
        ("tests_sloc_final", 420.0),
        ("tests_file_count_final", 3.0),
        ("tests_code_ratio_final", 420.0 / 320.0),
    ] {
        assert_eq!(one(&s[key]), Some(want), "full-lane {key}: {}", s[key]);
    }
    let cp3 = &fl["checkpoints"][2];
    assert_eq!(cp3["checkpoint"], "checkpoint_3");
    assert_eq!(one(&cp3["application"]["sloc"]), Some(320.0));
    assert_eq!(one(&cp3["application"]["lint_errors"]), Some(8.0));
    assert_eq!(one(&cp3["application_delta"]["sloc"]), Some(10.0));
    assert_eq!(one(&cp3["tests"]["sloc"]), Some(420.0));
    assert_eq!(one(&cp3["tests"]["file_count"]), Some(3.0));
    assert_eq!(
        fl["checkpoints"][0]["application_delta"]["sloc"],
        Value::Null
    );

    // just-solve wrote no tests: an empty test set, no test MI.
    let js = &arm(&r, "just-solve")["summary"];
    assert_eq!(one(&js["app_lint_errors_final"]), Some(18.0));
    assert_eq!(one(&js["tests_sloc_final"]), Some(0.0));
    assert_eq!(one(&js["tests_file_count_final"]), Some(0.0));
    assert_eq!(one(&js["tests_code_ratio_final"]), Some(0.0));
    assert_eq!(js["tests_mi_mean_final"], Value::Null);
}

#[test]
fn scbench_snapshot_figures_keep_their_keys_labelled_as_including_tests() {
    let f = Fixture::new();
    let run = split_run(&f, "split", &RecordPins::default());
    let r = report_json(&run, &[]);
    let s = &arm(&r, "full-lane")["summary"];
    // overall_quality.json's figures, not the per-file ones.
    for (key, want) in [
        ("cc_max_final", 5.0),
        ("sloc_final", 50.0),
        ("lint_errors_final", 1.0),
        ("sloc_change", 0.0),
    ] {
        assert_eq!(one(&s[key]), Some(want), "{key}: {}", s[key]);
    }
    assert_eq!(
        one(&arm(&r, "full-lane")["checkpoints"][2]["metrics"]["cc_max"]),
        Some(5.0)
    );
    let scope = |key: &str| {
        r["metrics"]
            .as_array()
            .expect("metrics")
            .iter()
            .find(|m| m["key"] == key)
            .unwrap_or_else(|| panic!("no metric {key}"))["scope"]
            .clone()
    };
    assert_eq!(scope("cc_max_final"), "snapshot");
    assert_eq!(scope("sloc_change"), "snapshot");
    assert_eq!(scope("app_cc_max_final"), "application");
    assert_eq!(scope("tests_sloc_final"), "tests");
    assert_eq!(scope("pass_rate"), Value::Null);
    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("| cc_max_final (SCBench snapshot, includes tests) |"),
        "{md}"
    );
}

#[test]
fn regressions_are_counted_once_and_compared_with_the_control() {
    let f = Fixture::new();
    let run = split_run(&f, "split", &RecordPins::default());
    let r = report_json(&run, &[]);
    let fl = arm(&r, "full-lane");
    let s = &fl["summary"];
    // Regression tests: 1 of 2 at checkpoint 2, 2 of 3 at checkpoint 3.
    assert_eq!(one(&s["regression_pass_rate"]), Some(3.0 / 5.0));
    assert_eq!(one(&s["regressions"]), Some(1.0));
    assert_eq!(one(&s["regressions_persisting"]), Some(1.0));
    let per_cp = |field: &str| -> Vec<Option<f64>> {
        fl["checkpoints"]
            .as_array()
            .expect("checkpoints")
            .iter()
            .map(|c| one(&c[field]))
            .collect()
    };
    assert_eq!(per_cp("regression_passed"), [None, Some(1.0), Some(2.0)]);
    assert_eq!(per_cp("regression_total"), [None, Some(2.0), Some(3.0)]);
    assert_eq!(per_cp("regressions_new"), [Some(0.0), Some(1.0), Some(0.0)]);
    assert_eq!(
        per_cp("regressions_open"),
        [Some(0.0), Some(1.0), Some(1.0)]
    );

    let js = &arm(&r, "just-solve")["summary"];
    assert_eq!(one(&js["regression_pass_rate"]), Some(1.0));
    assert_eq!(one(&js["regressions"]), Some(0.0));

    let vs = &r["comparisons"][0];
    assert_eq!(
        (vs["rdm"].clone(), vs["control"].clone()),
        (json!("full-lane"), json!("just-solve"))
    );
    let estimate = |key: &str| {
        vs["metrics"][key]["estimate"]
            .as_f64()
            .unwrap_or_else(|| panic!("{key}"))
    };
    assert_eq!(estimate("app_lint_errors_final"), -10.0);
    assert_eq!(estimate("regressions"), 1.0);
    assert!((estimate("regression_pass_rate") + 0.4).abs() < 1e-12);
    assert_eq!(estimate("tests_sloc_final"), 420.0);
}

#[test]
fn markdown_reports_application_tests_regressions_and_the_snapshot_apart() {
    let f = Fixture::new();
    let run = split_run(&f, "split", &RecordPins::default());
    let md = ok(&report(&run, &[]));
    let at = |heading: &str| {
        md.find(heading)
            .unwrap_or_else(|| panic!("no {heading}: {md}"))
    };
    let order = [
        at("## Summary\n"),
        at("## Application code\n"),
        at("## Tests\n"),
        at("## Regression tests\n"),
        at("## SCBench snapshot (includes tests)\n"),
        at("## mvvault per checkpoint\n"),
        at("## rdm vs control\n"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}\n{md}");
    assert!(!md.contains("No per-file quality data"), "{md}");
    assert!(md.contains("counts once"), "{md}");
    // full-lane checkpoint 2: 1 of 2 regression tests, one new regression.
    assert!(
        md.contains("| full-lane | checkpoint_2 | 0 | 1/2 | 1 |"),
        "{md}"
    );
}

#[test]
fn a_run_without_per_file_rows_reports_no_split() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let r = report_json(&run, &[]);
    let s = &arm(&r, "full-lane")["summary"];
    assert_eq!(s["app_cc_max_final"], Value::Null);
    assert_eq!(s["tests_sloc_final"], Value::Null);
    assert_eq!(s["cc_max_final"]["n"], 3);
    let md = ok(&report(&run, &[]));
    assert!(
        md.contains(
            "No per-file quality data (quality_analysis/files.jsonl, symbols.jsonl) in this run."
        ),
        "{md}"
    );
}

#[test]
fn a_baseline_from_before_the_split_still_compares_on_the_snapshot() {
    let f = Fixture::new();
    let a = split_run(&f, "a", &RecordPins::default());
    ok(&report(&a, &["--save-baseline", "old"]));
    // Rewrite it as a schema-1 report saved it: no scope, no split or
    // regression metrics or checkpoint fields.
    let path = f.baseline("old");
    let mut b = json(&std::fs::read_to_string(&path).expect("baseline"));
    let new_key =
        |k: &str| k.starts_with("app_") || k.starts_with("tests_") || k.starts_with("regression");
    let report = &mut b["report"];
    report["schema"] = json!(1);
    let metrics: Vec<Value> = report["metrics"]
        .as_array()
        .expect("metrics")
        .iter()
        .filter(|m| !new_key(m["key"].as_str().expect("key")))
        .map(|m| json!({ "key": m["key"], "better": m["better"] }))
        .collect();
    report["metrics"] = json!(metrics);
    for arm in report["arms"].as_array_mut().expect("arms") {
        arm["summary"]
            .as_object_mut()
            .expect("summary")
            .retain(|k, _| !new_key(k));
        for c in arm["checkpoints"].as_array_mut().expect("checkpoints") {
            let c = c.as_object_mut().expect("checkpoint");
            for field in [
                "application",
                "application_delta",
                "tests",
                "regression_passed",
                "regression_total",
                "regressions_new",
                "regressions_open",
            ] {
                assert!(c.remove(field).is_some(), "{field}");
            }
        }
    }
    for c in report["comparisons"].as_array_mut().expect("comparisons") {
        c["metrics"]
            .as_object_mut()
            .expect("metrics")
            .retain(|k, _| !new_key(k));
    }
    std::fs::write(&path, serde_json::to_string_pretty(&b).expect("json")).expect("rewrite");

    let pins = RecordPins {
        rdm_sha: Some(OTHER_RDM_SHA),
        ..RecordPins::default()
    };
    let current = split_run(&f, "b", &pins);
    let r = report_json(&current, &["--baseline", "old"]);
    let cmp = &r["baseline"];
    assert_eq!(cmp["baseline_has_split"], false);
    assert_eq!(cmp["comparable"], true);
    let fl = cmp["arms"]
        .as_array()
        .expect("arms")
        .iter()
        .find(|x| x["name"] == "full-lane")
        .expect("full-lane");
    let m = &fl["metrics"];
    assert_eq!(m["cc_max_final"]["delta"]["estimate"].as_f64(), Some(0.0));
    assert_eq!(m["app_cc_max_final"]["baseline"], Value::Null);
    assert_eq!(m["app_cc_max_final"]["delta"], Value::Null);
    assert_eq!(one(&m["app_cc_max_final"]["current"]), Some(12.0));
    assert_eq!(m["regressions"]["baseline"], Value::Null);
    let md = ok(&self::report(&current, &["--baseline", "old"]));
    assert!(
        md.contains("> baseline `old` predates the application/tests split (report schema 1)"),
        "{md}"
    );

    // A baseline saved by this schema has the split.
    ok(&self::report(&current, &["--save-baseline", "new"]));
    let r = report_json(&a, &["--baseline", "new"]);
    assert_eq!(r["baseline"]["baseline_has_split"], true);
}

// --- Cost per lift and cost by lane stage ----------------------------------

/// Sets the run record's `model_file` to one copied from `source`, or none.
fn set_model_file(run: &Path, source: Option<&Path>) {
    let path = run.join("rdm-scbench-run.json");
    let mut record = json(&std::fs::read_to_string(&path).expect("record"));
    record["model_file"] = match source {
        Some(s) => {
            json!({ "source": s, "installed": "/scbench/configs/models/m.yaml", "sha256": "0" })
        }
        None => Value::Null,
    };
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("record");
}

/// A run of just-solve (control) and full-lane (rdm), seeds 1-3, over
/// mvvault checkpoints 1 and 2:
///
/// - just-solve passes both checkpoints (pass rate 2 of 4), full-lane
///   neither (0): full-lane is worse by 0.5 on every seed;
/// - cost per checkpoint: just-solve 1 and 1, full-lane 2 and 4, so 2 more
///   per checkpoint on every seed;
/// - one application file `main.py` (90 lines, 100 total) with one function
///   of complexity 4 (just-solve) or 3 (full-lane), so `app_cc_mean_final`
///   is 1 better on every seed; nesting depth 2, 3, 4 (just-solve) against
///   3, 2, 4 (full-lane), the same mean; lint findings 4 against 2;
/// - scb-check erosion 0.5 against 0.25, clone percentage 0.375 against
///   0.125; verbosity only for just-solve.
fn lift_run(f: &Fixture) -> PathBuf {
    let arms = [
        ("just-solve", "control", "stock", false),
        ("full-lane", "rdm", "rdm", true),
    ];
    let checkpoint = |rdm: bool, k: u32| {
        let mut c = scbench_support::simple("mvvault", &format!("checkpoint_{k}"), k);
        c.eval = Some(Eval {
            passed: !rdm,
            infra: false,
        });
        let mut i = c.inference.expect("inference");
        i.cost = if rdm { [2.0, 4.0][k as usize - 1] } else { 1.0 };
        c.inference = Some(i);
        c
    };
    let mut units = Vec::new();
    for s in 1..=3 {
        for (arm, group, image, rdm) in arms {
            units.push(UnitSpec {
                arm,
                group: Some(group),
                image,
                seed: Some(s),
                finished: true,
                checkpoints: vec![checkpoint(rdm, 1), checkpoint(rdm, 2)],
                lane: None,
                interrupted: None,
            });
        }
    }
    let run = f.write_run("lift", true, &RecordPins::default(), &units);
    for s in 1..=3u64 {
        for (arm, _, _, rdm) in arms {
            let out = run.join(arm).join(format!("seed-{s}/output"));
            let depth = if rdm {
                [3.0, 2.0, 4.0]
            } else {
                [2.0, 3.0, 4.0]
            }[s as usize - 1];
            for k in 1..=2 {
                scbench_support::write_quality_rows(
                    &out,
                    "mvvault",
                    &format!("checkpoint_{k}"),
                    &[file(
                        "main.py",
                        90.0,
                        if rdm { 2.0 } else { 4.0 },
                        60.0,
                        0.0,
                        0.0,
                    )],
                    &[symbol(
                        "main.py",
                        "function",
                        if rdm { 3.0 } else { 4.0 },
                        depth,
                    )],
                );
            }
            let row = |checkpoint| scbench_support::ScbRow {
                problem: "mvvault",
                checkpoint,
                erosion: Some(if rdm { 0.25 } else { 0.5 }),
                verbosity: (!rdm).then_some(0.1),
                cloned_pct: Some(if rdm { 0.125 } else { 0.375 }),
            };
            scbench_support::write_checkpoint_results(
                &out,
                &[row("checkpoint_1"), row("checkpoint_2")],
            );
        }
    }
    run
}

#[test]
fn cost_per_lift_prices_only_a_lift_that_excludes_zero() {
    let f = Fixture::new();
    let run = lift_run(&f);
    let r = report_json(&run, &[]);
    assert_eq!(r["schema"], 12);
    let c = &r["cost_per_lift"];
    assert_eq!(c["against"], "just-solve");
    assert_eq!(
        c["measures"],
        json!([
            "pass_rate",
            "app_cc_mean_final",
            "app_cc_high_count_final",
            "app_max_nesting_depth_final",
            "app_lint_per_loc_final",
            "scb_erosion_final",
            "scb_cloned_pct_final",
            "scb_verbosity_final",
        ])
    );
    let arms = c["arms"].as_array().expect("arms");
    assert_eq!(arms.len(), 1, "{c}");
    let fl = &arms[0];
    assert_eq!(
        (&fl["arm"], &fl["group"]),
        (&json!("full-lane"), &json!("rdm"))
    );
    let point = |x: f64| json!({ "estimate": x, "ci_low": x, "ci_high": x, "n_a": 3, "n_b": 3, "excludes_zero": true });
    assert_eq!(fl["extra_cost_per_checkpoint"], point(2.0));
    let m = &fl["measures"];

    // Complexity 3 against 4, lower is better: +1 for $2 a checkpoint.
    assert_eq!(m["app_cc_mean_final"]["lift"], point(1.0));
    assert_eq!(m["app_cc_mean_final"]["better"], "lower");
    assert_eq!(m["app_cc_mean_final"]["scope"], "application");
    assert_eq!(
        m["app_cc_mean_final"]["price"],
        json!({ "status": "priced", "usd_per_unit": 2.0 })
    );
    // Erosion 0.25 against 0.5 and clone percentage 0.125 against 0.375.
    for key in ["scb_erosion_final", "scb_cloned_pct_final"] {
        assert_eq!(m[key]["lift"], point(0.25), "{key}");
        assert_eq!(m[key]["scope"], "snapshot", "{key}");
        assert_eq!(
            m[key]["price"],
            json!({ "status": "priced", "usd_per_unit": 8.0 }),
            "{key}"
        );
    }
    assert_eq!(m["app_lint_per_loc_final"]["price"]["status"], "priced");

    // Overlapping nesting depths with the same mean: not priced.
    let nesting = &m["app_max_nesting_depth_final"];
    assert_eq!(nesting["lift"]["estimate"].as_f64(), Some(0.0));
    let lo = nesting["lift"]["ci_low"].as_f64().expect("ci_low");
    let hi = nesting["lift"]["ci_high"].as_f64().expect("ci_high");
    assert!(lo < 0.0 && 0.0 < hi, "{nesting}");
    assert_eq!(
        nesting["price"],
        json!({ "status": "includes_zero", "usd_per_unit": null })
    );
    assert_eq!(
        m["app_cc_high_count_final"]["price"]["status"],
        "includes_zero"
    );
    // Half a pass-rate point worse on every seed.
    assert_eq!(m["pass_rate"]["lift"]["estimate"].as_f64(), Some(-0.5));
    assert_eq!(m["pass_rate"]["price"]["status"], "worse");
    // Verbosity is only recorded for just-solve.
    assert_eq!(m["scb_verbosity_final"]["lift"], Value::Null);
    assert_eq!(m["scb_verbosity_final"]["price"]["status"], "no_data");

    let js = arm(&r, "just-solve");
    assert_stat(
        &js["summary"]["cost_per_checkpoint_usd"],
        &[1.0, 1.0, 1.0],
        "just-solve cost_per_checkpoint_usd",
    );
    assert_eq!(
        values(&arm(&r, "full-lane")["summary"]["cost_per_checkpoint_usd"]),
        [3.0, 3.0, 3.0]
    );

    let md = ok(&report(&run, &[]));
    for want in [
        "## Cost per lift against just-solve\n",
        "### app_cc_mean_final\n",
        "### scb_erosion_final (SCBench snapshot, includes tests)\n",
        "| full-lane | 3/3 | +1 [+1, +1] * | +2 [+2, +2] * | $2 per unit |",
        "interval includes 0, not priced",
        "worse than just-solve, not priced",
        "no data, not priced",
        "the ratio itself has no interval",
    ] {
        assert!(md.contains(want), "{want}\n{md}");
    }
}

#[test]
fn lift_against_names_an_arm_of_the_run() {
    let f = Fixture::new();
    let run = f.write_run(
        "a",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let err = fails(&report(&run, &["--lift-against", "plan_first"]));
    assert!(
        err.contains(
            "--lift-against: no finished arm plan_first in this run (arms: just-solve, \
             anti_slop, full-lane)"
        ),
        "stderr: {err}"
    );
    let r = report_json(&run, &["--lift-against", "anti_slop"]);
    let c = &r["cost_per_lift"];
    assert_eq!(c["against"], "anti_slop");
    let names: Vec<&Value> = c["arms"]
        .as_array()
        .expect("arms")
        .iter()
        .map(|a| &a["arm"])
        .collect();
    assert_eq!(names, [&json!("just-solve"), &json!("full-lane")]);
    // anti_slop costs 0.5 more per checkpoint than just-solve on every seed.
    assert_eq!(
        c["arms"][0]["extra_cost_per_checkpoint"]["estimate"].as_f64(),
        Some(-0.5)
    );
}

#[test]
fn a_run_without_the_default_baseline_arm_has_no_cost_per_lift() {
    let f = Fixture::new();
    let run = f.write_run(
        "solo",
        true,
        &RecordPins::default(),
        &[UnitSpec {
            arm: "full-lane",
            group: Some("rdm"),
            image: "rdm",
            seed: Some(1),
            finished: true,
            checkpoints: vec![scbench_support::simple("mvvault", "checkpoint_1", 1)],
            lane: None,
            interrupted: None,
        }],
    );
    let r = report_json(&run, &[]);
    assert_eq!(r["cost_per_lift"], Value::Null);
    let md = ok(&report(&run, &[]));
    assert!(
        md.contains(
            "This run has no `just-solve` arm to price lift against; pass `--lift-against ARM`"
        ),
        "{md}"
    );
}

#[test]
fn a_single_seed_lift_has_no_interval_and_no_price() {
    let f = Fixture::new();
    let run = split_run(&f, "split", &RecordPins::default());
    let r = report_json(&run, &[]);
    let fl = &r["cost_per_lift"]["arms"][0];
    assert_eq!(fl["arm"], "full-lane");
    let p = &fl["measures"]["pass_rate"];
    assert_eq!(
        (&p["lift"]["n_a"], &p["lift"]["n_b"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(p["lift"]["ci_low"], Value::Null);
    assert_eq!(
        p["price"],
        json!({ "status": "no_interval", "usd_per_unit": null })
    );
}

/// A run of full-lane (rdm) and just-solve (control), seed 1, one mvvault
/// checkpoint each with the same Claude trace and recorded usage ($10;
/// tokens 1,000,500 in, 100,300 out, 5,000,000 cache read, 250,000 cache
/// write), priced by [`scbench_support::write_model_file`]:
///
/// - the main transcript dispatches the planner (1,000,000 input: $4), then
///   the code review (100,000 output: $2);
/// - the planner subagent reads 5,000,000 from cache ($1) and writes
///   250,000 to the 1-hour cache ($2);
/// - so planning is $7 and 6,250,000 tokens, code review $2 and 100,000,
///   and the untraced $1 and 800 tokens are unattributed.
fn stage_run(f: &Fixture) -> PathBuf {
    let mut cp = scbench_support::simple("mvvault", "checkpoint_1", 1);
    cp.inference = Some(Inference {
        elapsed: 60.0,
        cost: 10.0,
        steps: 3,
        input: 1_000_500,
        output: 100_300,
        cache_read: 5_000_000,
        cache_write: 250_000,
    });
    let unit = |arm, group, image| UnitSpec {
        arm,
        group: Some(group),
        image,
        seed: Some(1),
        finished: true,
        checkpoints: vec![cp.clone()],
        lane: None,
        interrupted: None,
    };
    let run = f.write_run(
        "stages",
        true,
        &RecordPins::default(),
        &[
            unit("full-lane", "rdm", "rdm"),
            unit("just-solve", "control", "stock"),
        ],
    );
    let model = "claude-test-1";
    let main = [
        json!({ "type": "user", "message": { "role": "user", "content": "go" } }).to_string(),
        scbench_support::assistant_line(
            "msg-1",
            model,
            TraceUsage {
                input: 1_000_000,
                ..TraceUsage::default()
            },
            &[(
                "toolu-plan",
                "Agent",
                json!({ "description": "Plan", "subagent_type": "rdm:rdm-effort-medium",
                        "prompt": "You are the PLANNER. Record it with rdm plan create." }),
            )],
        ),
        scbench_support::assistant_line(
            "msg-2",
            model,
            TraceUsage {
                output: 100_000,
                ..TraceUsage::default()
            },
            &[(
                "toolu-review",
                "Workflow",
                json!({ "name": "rdm:rdm-wf-review-refute-fix" }),
            )],
        ),
    ]
    .join("\n");
    let planner = scbench_support::assistant_line(
        "msg-3",
        model,
        TraceUsage {
            cache_read: 5_000_000,
            write_1h: 250_000,
            ..TraceUsage::default()
        },
        &[],
    );
    for arm in ["full-lane", "just-solve"] {
        scbench_support::write_trace(
            &run.join(arm).join("seed-1/output"),
            "mvvault",
            "checkpoint_1",
            "session-1",
            &[
                TraceFile {
                    path: None,
                    text: main.clone() + "\n",
                },
                TraceFile {
                    path: Some("subagents/agent-a1.jsonl"),
                    text: planner.clone() + "\n",
                },
                TraceFile {
                    path: Some("subagents/agent-a1.meta.json"),
                    text: json!({ "agentType": "rdm:rdm-effort-medium", "description": "Plan",
                                  "toolUseId": "toolu-plan" })
                    .to_string(),
                },
            ],
        );
    }
    let model_file = f.root.join("models/test.yaml");
    scbench_support::write_model_file(&model_file);
    set_model_file(&run, Some(&model_file));
    run
}

#[test]
fn rdm_arm_cost_is_split_by_lane_stage_with_the_rest_unattributed() {
    let f = Fixture::new();
    let run = stage_run(&f);
    let r = report_json(&run, &[]);
    let fl = arm(&r, "full-lane");
    let stages = &fl["stage_costs"];
    for (stage, cost, tokens) in [
        ("planning", 7.0, 6_250_000.0),
        ("plan_review", 0.0, 0.0),
        ("implementation", 0.0, 0.0),
        ("verification", 0.0, 0.0),
        ("code_review", 2.0, 100_000.0),
        ("triage", 0.0, 0.0),
        ("other", 0.0, 0.0),
        ("unattributed", 1.0, 800.0),
    ] {
        let s = &stages[stage];
        assert_eq!(
            one(&s["cost_usd_per_checkpoint"]),
            Some(cost),
            "{stage}: {s}"
        );
        assert_eq!(
            one(&s["tokens_per_checkpoint"]),
            Some(tokens),
            "{stage}: {s}"
        );
        let c = &fl["checkpoints"][0]["stages"][stage];
        assert_eq!(one(&c["cost_usd"]), Some(cost), "{stage}: {c}");
        assert_eq!(one(&c["tokens"]), Some(tokens), "{stage}: {c}");
    }
    let js = arm(&r, "just-solve");
    assert_eq!(js["stage_costs"], Value::Null);
    assert_eq!(js["checkpoints"][0]["stages"], json!({}));

    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("## Cost by lane stage\n\n### full-lane\n"),
        "{md}"
    );
    assert!(md.contains("| planning | 7 | 6250000 | 70% |"), "{md}");
    assert!(md.contains("| unattributed | 1 | 800 | 10% |"), "{md}");
    assert!(!md.contains("No model file is recorded"), "{md}");

    // Without a model file the tokens still split, but no stage has dollars.
    set_model_file(&run, None);
    let r = report_json(&run, &[]);
    let stages = &arm(&r, "full-lane")["stage_costs"];
    assert_eq!(stages["planning"]["cost_usd_per_checkpoint"], Value::Null);
    assert_eq!(
        stages["unattributed"]["cost_usd_per_checkpoint"],
        Value::Null
    );
    assert_eq!(
        one(&stages["planning"]["tokens_per_checkpoint"]),
        Some(6_250_000.0)
    );
    assert!(ok(&report(&run, &[])).contains("No model file is recorded"));
}

/// The checkpoint's trace: one main-thread turn of `input` input tokens on
/// `model` (`input * 4 / 1e6` dollars at the price of `claude-test-1`) that
/// opens `planning` (`plan` true) or `code_review`.
fn one_stage_trace(out: &Path, checkpoint: &str, model: &str, input: u64, plan: bool) {
    let call = if plan {
        (
            "toolu-plan",
            "Agent",
            json!({ "subagent_type": "rdm:rdm-effort-medium", "prompt": "rdm plan create" }),
        )
    } else {
        (
            "toolu-review",
            "Workflow",
            json!({ "name": "rdm:rdm-wf-review-refute-fix" }),
        )
    };
    let line = scbench_support::assistant_line(
        &format!("msg-{checkpoint}"),
        model,
        TraceUsage {
            input,
            ..TraceUsage::default()
        },
        &[call],
    );
    scbench_support::write_trace(
        out,
        "mvvault",
        checkpoint,
        "session-1",
        &[TraceFile {
            path: None,
            text: line + "\n",
        }],
    );
}

/// An rdm arm over seeds 1 and 2, three checkpoints each. Per seed,
/// `(planning input, code-review input, recorded cost, recorded input)`:
///
/// - seed 1: checkpoint_1 plans 1,000,000 input ($4) of $5 / 1,000,250
///   recorded; checkpoint_2 reviews 500,000 ($2) of $2 / 500,000;
/// - seed 2: checkpoint_1 plans 3,000,000 ($12) of $12 / 3,000,000;
///   checkpoint_2 reviews 1,000,000 ($4) of $6 / 1,000,600;
/// - checkpoint_3 has no inference record in either seed, but a trace that
///   would plan 2,000,000 input ($8) if it were read.
///
/// So per checkpoint (over the two with a record), seed 1 is planning
/// $2 / 500,000, code review $1 / 250,000, unattributed $0.5 / 125; seed 2
/// is planning $6 / 1,500,000, code review $2 / 500,000, unattributed $1 /
/// 300.
fn stage_seeds_run(f: &Fixture) -> PathBuf {
    let checkpoint = |name: &str, order: u32, recorded: Option<(f64, u64)>| {
        let mut cp = scbench_support::simple("mvvault", name, order);
        cp.inference = recorded.map(|(cost, input)| Inference {
            elapsed: 60.0,
            cost,
            steps: 3,
            input,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        });
        cp
    };
    let unit = |seed: u64, cp1: (f64, u64), cp2: (f64, u64)| UnitSpec {
        arm: "full-lane",
        group: Some("rdm"),
        image: "rdm",
        seed: Some(seed),
        finished: true,
        checkpoints: vec![
            checkpoint("checkpoint_1", 1, Some(cp1)),
            checkpoint("checkpoint_2", 2, Some(cp2)),
            checkpoint("checkpoint_3", 3, None),
        ],
        lane: None,
        interrupted: None,
    };
    let run = f.write_run(
        "stage-seeds",
        true,
        &RecordPins::default(),
        &[
            unit(1, (5.0, 1_000_250), (2.0, 500_000)),
            unit(2, (12.0, 3_000_000), (6.0, 1_000_600)),
        ],
    );
    for (seed, plan, review) in [(1, 1_000_000, 500_000), (2, 3_000_000, 1_000_000)] {
        let out = run.join(format!("full-lane/seed-{seed}/output"));
        one_stage_trace(&out, "checkpoint_1", "claude-test-1", plan, true);
        one_stage_trace(&out, "checkpoint_2", "claude-test-1", review, false);
        one_stage_trace(&out, "checkpoint_3", "claude-test-1", 2_000_000, true);
    }
    let model_file = f.root.join("models/test.yaml");
    scbench_support::write_model_file(&model_file);
    set_model_file(&run, Some(&model_file));
    run
}

#[test]
fn stage_cost_is_a_per_checkpoint_mean_over_checkpoints_with_a_record_across_seeds() {
    let f = Fixture::new();
    let run = stage_seeds_run(&f);
    let r = report_json(&run, &[]);
    let fl = arm(&r, "full-lane");
    let stages = &fl["stage_costs"];
    for (stage, cost, tokens) in [
        ("planning", [2.0, 6.0], [500_000.0, 1_500_000.0]),
        ("plan_review", [0.0, 0.0], [0.0, 0.0]),
        ("implementation", [0.0, 0.0], [0.0, 0.0]),
        ("verification", [0.0, 0.0], [0.0, 0.0]),
        ("code_review", [1.0, 2.0], [250_000.0, 500_000.0]),
        ("triage", [0.0, 0.0], [0.0, 0.0]),
        ("other", [0.0, 0.0], [0.0, 0.0]),
        ("unattributed", [0.5, 1.0], [125.0, 300.0]),
    ] {
        let s = &stages[stage];
        assert_stat(&s["cost_usd_per_checkpoint"], &cost, stage);
        assert_stat(&s["tokens_per_checkpoint"], &tokens, stage);
    }

    // Per checkpoint, each stage is a stat over the two seeds; the
    // checkpoint without a record has no stage figures.
    let cps = fl["checkpoints"].as_array().expect("checkpoints");
    let by_name = |name: &str| {
        cps.iter()
            .find(|c| c["checkpoint"] == name)
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let cp1 = &by_name("checkpoint_1")["stages"];
    assert_stat(&cp1["planning"]["cost_usd"], &[4.0, 12.0], "cp1 planning");
    assert_stat(
        &cp1["planning"]["tokens"],
        &[1_000_000.0, 3_000_000.0],
        "cp1 planning",
    );
    assert_stat(&cp1["unattributed"]["cost_usd"], &[1.0, 0.0], "cp1 rest");
    assert_stat(&cp1["code_review"]["cost_usd"], &[0.0, 0.0], "cp1 review");
    let cp2 = &by_name("checkpoint_2")["stages"];
    assert_stat(&cp2["code_review"]["cost_usd"], &[2.0, 4.0], "cp2 review");
    assert_stat(&cp2["unattributed"]["tokens"], &[0.0, 600.0], "cp2 rest");
    let cp3 = &by_name("checkpoint_3")["stages"];
    for stage in ["planning", "unattributed"] {
        assert_eq!(cp3[stage]["cost_usd"], Value::Null, "cp3 {stage}");
        assert_eq!(cp3[stage]["tokens"], Value::Null, "cp3 {stage}");
    }
}

// --- A lane on several models -----------------------------------------------

/// Sets the run record's `models`, as `scbench run` records them.
fn set_models(run: &Path, models: Value) {
    let path = run.join("rdm-scbench-run.json");
    let mut record = json(&std::fs::read_to_string(&path).expect("record"));
    record["models"] = models;
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("record");
}

/// One recorded model price: input, output, cache read, 5-minute cache write.
fn price(name: &str, rates: [f64; 4]) -> Value {
    let [input, output, cache_read, cache_write] = rates;
    json!({ "internal_name": name, "aliases": [], "input": input, "output": output,
            "cache_read": cache_read, "cache_write": cache_write })
}

/// The three models of [`mixed_run`], each at its own rates.
fn mixed_models() -> Value {
    json!({
        "lane": { "opus": "m-review", "sonnet": "m-build", "fable": "m-plan" },
        "prices": [
            price("m-review", [4.0, 20.0, 0.5, 5.0]),
            price("m-build", [2.0, 10.0, 0.25, 2.5]),
            price("m-plan", [8.0, 40.0, 0.2, 10.0]),
        ],
    })
}

/// A model's `modelUsage` entry: tokens, web searches and `costUSD`.
fn model_usage(u: TraceUsage, searches: u64, cost: f64) -> Value {
    json!({
        "inputTokens": u.input, "outputTokens": u.output,
        "cacheReadInputTokens": u.cache_read,
        "cacheCreationInputTokens": u.write_5m + u.write_1h,
        "cacheCreationEphemeral5mInputTokens": u.write_5m,
        "cacheCreationEphemeral1hInputTokens": u.write_1h,
        "webSearchRequests": searches, "costUSD": cost,
        "contextWindow": 200_000, "costBasis": "known",
    })
}

/// The `modelUsage` of [`mixed_run`]'s checkpoint, every share at the list
/// price of [`mixed_models`]: $9, $12 and $2.
fn mixed_usage() -> Value {
    json!({
        "m-review": model_usage(
            TraceUsage { input: 1_750_000, output: 100_000, ..TraceUsage::default() }, 0, 9.0),
        "m-build": model_usage(
            TraceUsage { output: 1_000_000, write_1h: 500_000, ..TraceUsage::default() }, 0, 12.0),
        "m-plan": model_usage(
            TraceUsage { cache_read: 5_000_000, write_5m: 100_000, ..TraceUsage::default() }, 0, 2.0),
    })
}

/// An agent stream of one turn per `(total cost, modelUsage)`, each with its
/// `result`.
fn turns(results: &[(f64, &Value)]) -> String {
    results
        .iter()
        .flat_map(|(cost, usage)| {
            [
                json!({ "type": "system", "subtype": "init" }),
                json!({ "type": "result", "total_cost_usd": cost, "modelUsage": usage }),
            ]
        })
        .map(|v| v.to_string() + "\n")
        .collect()
}

/// A run of full-lane (rdm) and just-solve (control), seed 1, one mvvault
/// checkpoint each, recorded at `cost` dollars with the final result's
/// `modelUsage` at `usage` and the record's `models` at [`mixed_models`].
/// Both have the same trace:
///
/// - the main thread, on m-review, opens planning (1,000,000 input: $4),
///   implementation (100,000 output: $2) and code review (500,000 input: $2);
/// - the planner, on m-plan, reads 5,000,000 from cache ($1) and writes
///   100,000 to the 5-minute cache ($1);
/// - the implementer, on m-build, writes 1,000,000 output ($10) and 500,000
///   to the 1-hour cache ($2);
/// - a reviewer, on m-review, reads 250,000 input ($1).
fn mixed_run(f: &Fixture, name: &str, cost: f64, usage: &Value) -> PathBuf {
    let mut cp = scbench_support::simple("mvvault", "checkpoint_1", 1);
    cp.inference = Some(Inference {
        elapsed: 60.0,
        cost,
        steps: 3,
        input: 1,
        output: 1,
        cache_read: 1,
        cache_write: 1,
    });
    cp.stream = Some(turns(&[(cost, usage)]));
    let unit = |arm, group, image| UnitSpec {
        arm,
        group: Some(group),
        image,
        seed: Some(1),
        finished: true,
        checkpoints: vec![cp.clone()],
        lane: None,
        interrupted: None,
    };
    let run = f.write_run(
        name,
        true,
        &RecordPins::default(),
        &[
            unit("full-lane", "rdm", "rdm"),
            unit("just-solve", "control", "stock"),
        ],
    );
    let agent = |id, prompt: &str| {
        (
            id,
            "Agent",
            json!({ "subagent_type": "rdm:rdm-effort-medium", "prompt": prompt }),
        )
    };
    let line = |id: &str, model: &str, usage: TraceUsage, tools: &[(&str, &str, Value)]| {
        scbench_support::assistant_line(id, model, usage, tools) + "\n"
    };
    let main = [
        line(
            "msg-1",
            "m-review",
            TraceUsage {
                input: 1_000_000,
                ..TraceUsage::default()
            },
            &[agent("t-plan", "Record it with rdm plan create.")],
        ),
        line(
            "msg-2",
            "m-review",
            TraceUsage {
                output: 100_000,
                ..TraceUsage::default()
            },
            &[agent("t-build", "Implement the approved plan.")],
        ),
        line(
            "msg-3",
            "m-review",
            TraceUsage {
                input: 500_000,
                ..TraceUsage::default()
            },
            &[(
                "t-review",
                "Workflow",
                json!({ "name": "rdm:rdm-wf-review-refute-fix" }),
            )],
        ),
    ]
    .concat();
    let file = |path, text| TraceFile { path, text };
    let meta =
        |id: &str| json!({ "agentType": "rdm:rdm-effort-medium", "toolUseId": id }).to_string();
    for arm in ["full-lane", "just-solve"] {
        scbench_support::write_trace(
            &run.join(arm).join("seed-1/output"),
            "mvvault",
            "checkpoint_1",
            "session-1",
            &[
                file(None, main.clone()),
                file(Some("subagents/agent-a1.meta.json"), meta("t-plan")),
                file(
                    Some("subagents/agent-a1.jsonl"),
                    line(
                        "msg-4",
                        "m-plan",
                        TraceUsage {
                            cache_read: 5_000_000,
                            write_5m: 100_000,
                            ..TraceUsage::default()
                        },
                        &[],
                    ),
                ),
                file(Some("subagents/agent-a2.meta.json"), meta("t-build")),
                file(
                    Some("subagents/agent-a2.jsonl"),
                    line(
                        "msg-5",
                        "m-build",
                        TraceUsage {
                            output: 1_000_000,
                            write_1h: 500_000,
                            ..TraceUsage::default()
                        },
                        &[],
                    ),
                ),
                file(
                    Some("workflows/wf_1.json"),
                    json!({ "runId": "wf_1", "workflowName": "rdm-wf-review-refute-fix" })
                        .to_string(),
                ),
                file(
                    Some("subagents/workflows/wf_1/agent-b1.jsonl"),
                    line(
                        "msg-6",
                        "m-review",
                        TraceUsage {
                            input: 250_000,
                            ..TraceUsage::default()
                        },
                        &[],
                    ),
                ),
            ],
        );
    }
    set_models(&run, mixed_models());
    run
}

/// `arm`'s recorded or corrected cost.
fn arm_cost(r: &Value, name: &str) -> Vec<f64> {
    values(&arm(r, name)["summary"]["cost_usd"])
}

/// Each stage of `arm` with dollars, in stage order.
fn stage_dollars(r: &Value, name: &str) -> Vec<(&'static str, f64)> {
    [
        "planning",
        "plan_review",
        "implementation",
        "verification",
        "code_review",
        "triage",
        "other",
        "unattributed",
    ]
    .into_iter()
    .filter_map(|s| {
        let x = one(&arm(r, name)["stage_costs"][s]["cost_usd_per_checkpoint"])?;
        (x != 0.0).then_some((s, x))
    })
    .collect()
}

/// `arm`'s `stage_models` rows: stage, model, tokens and dollars.
fn stage_models(r: &Value, name: &str) -> Vec<(String, String, Option<f64>, Option<f64>)> {
    let text = |v: &Value| v.as_str().expect("text").to_owned();
    arm(r, name)["stage_models"]
        .as_array()
        .expect("stage_models")
        .iter()
        .map(|m| {
            (
                text(&m["stage"]),
                text(&m["model"]),
                one(&m["tokens_per_checkpoint"]),
                one(&m["cost_usd_per_checkpoint"]),
            )
        })
        .collect()
}

/// The rows of [`mixed_run`] with every model priced.
fn mixed_rows() -> Vec<(String, String, Option<f64>, Option<f64>)> {
    [
        ("planning", "m-plan", 5_100_000.0, 2.0),
        ("planning", "m-review", 1_000_000.0, 4.0),
        ("implementation", "m-build", 1_500_000.0, 12.0),
        ("implementation", "m-review", 100_000.0, 2.0),
        ("code_review", "m-review", 750_000.0, 3.0),
    ]
    .map(|(s, m, tokens, usd)| (s.to_owned(), m.to_owned(), Some(tokens), Some(usd)))
    .to_vec()
}

#[test]
fn each_request_of_a_mixed_arm_is_priced_at_its_own_models_rates() {
    let f = Fixture::new();
    // A web search's fee is Claude Code's, on top of the tokens.
    let mut usage = mixed_usage();
    usage["m-build"]["webSearchRequests"] = json!(3);
    usage["m-build"]["costUSD"] = json!(12.03);
    let run = mixed_run(&f, "mixed", 23.03, &usage);
    let r = report_json(&run, &[]);
    assert_eq!(stage_models(&r, "full-lane"), mixed_rows());
    let mut stages = stage_dollars(&r, "full-lane");
    let (rest, usd) = stages.pop().expect("a remainder");
    assert_eq!(rest, "unattributed");
    assert!((usd - 0.03).abs() < 1e-9, "{usd}");
    assert_eq!(
        stages,
        [
            ("planning", 6.0),
            ("implementation", 14.0),
            ("code_review", 3.0)
        ]
    );
    // At list price, the recorded cost is reported to the bit.
    for name in ["full-lane", "just-solve"] {
        assert_eq!(arm_cost(&r, name), [23.03]);
        assert_eq!(arm(&r, name)["cost_corrections"], json!([]));
    }
    assert_eq!(arm(&r, "just-solve")["stage_models"], Value::Null);

    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("| implementation | m-build | 1500000 | 12 |"),
        "{md}"
    );
    assert!(!md.contains("## Corrected cost"), "{md}");
}

/// The run of [`stage_seeds_run`] with seed 2's code review on a second
/// model, which no request of seed 1 uses.
#[test]
fn stage_models_are_per_checkpoint_means_and_count_0_in_a_seed_without_the_model() {
    let f = Fixture::new();
    let run = stage_seeds_run(&f);
    one_stage_trace(
        &run.join("full-lane/seed-2/output"),
        "checkpoint_2",
        "claude-test-2",
        1_000_000,
        false,
    );
    set_models(
        &run,
        json!({ "lane": {}, "prices": [
            price("claude-test-1", [4.0, 20.0, 0.2, 5.0]),
            price("claude-test-2", [8.0, 40.0, 0.4, 10.0]),
        ] }),
    );
    let r = report_json(&run, &[]);
    let rows = arm(&r, "full-lane")["stage_models"]
        .as_array()
        .expect("stage_models");
    // Per seed, over its two checkpoints with a record: planning 1M ($4) and
    // 3M ($12); code review 500k ($2) in seed 1, 1M ($8) in seed 2.
    let want = [
        (
            "planning",
            "claude-test-1",
            [500_000.0, 1_500_000.0],
            [2.0, 6.0],
        ),
        ("code_review", "claude-test-1", [250_000.0, 0.0], [1.0, 0.0]),
        ("code_review", "claude-test-2", [0.0, 500_000.0], [0.0, 4.0]),
    ];
    assert_eq!(rows.len(), want.len(), "{rows:?}");
    for (row, (stage, model, tokens, cost)) in rows.iter().zip(want) {
        let ctx = format!("{stage} {model}");
        assert_eq!(
            (&row["stage"], &row["model"]),
            (&json!(stage), &json!(model))
        );
        assert_stat(&row["tokens_per_checkpoint"], &tokens, &ctx);
        assert_stat(&row["cost_usd_per_checkpoint"], &cost, &ctx);
    }
}

#[test]
fn a_model_recorded_off_its_list_price_is_corrected_and_named() {
    let f = Fixture::new();
    let mut usage = mixed_usage();
    usage["m-build"]["costUSD"] = json!(24.0);
    let run = mixed_run(&f, "double", 35.0, &usage);
    let r = report_json(&run, &[]);
    for name in ["full-lane", "just-solve"] {
        assert_eq!(arm_cost(&r, name), [23.0], "{name}");
        assert_eq!(
            arm(&r, name)["cost_corrections"],
            json!([{ "model": "m-build", "checkpoints": 1,
                     "recorded_usd": 24.0, "list_usd": 12.0 }]),
            "{name}"
        );
    }
    let total: f64 = stage_dollars(&r, "full-lane").iter().map(|(_, x)| x).sum();
    assert_eq!(total, 23.0);
    let md = ok(&report(&run, &[]));
    assert!(md.contains("| full-lane | m-build | 1 | 24 | 12 |"), "{md}");
    assert!(
        md.contains("| just-solve | m-build | 1 | 24 | 12 |"),
        "{md}"
    );
}

/// A run of just-solve over mvvault at the prices of [`mixed_models`]. Each
/// of `seeds`, from seed 1 on, lists its checkpoints; a checkpoint is its
/// turns' results so far, `(m-build output tokens, recorded dollars)`, the
/// last of them its recorded cost.
fn build_only_run(f: &Fixture, name: &str, seeds: &[&[&[(u64, f64)]]]) -> PathBuf {
    let checkpoint = |order: u32, results: &[(u64, f64)]| {
        let usages: Vec<(f64, Value)> = results
            .iter()
            .map(|&(output, cost)| {
                let usage = TraceUsage {
                    output,
                    ..TraceUsage::default()
                };
                (cost, json!({ "m-build": model_usage(usage, 0, cost) }))
            })
            .collect();
        let results: Vec<(f64, &Value)> = usages.iter().map(|(c, u)| (*c, u)).collect();
        let mut cp = scbench_support::simple("mvvault", &format!("checkpoint_{order}"), order);
        cp.inference = Some(Inference {
            elapsed: 60.0,
            cost: results.last().expect("a result").0,
            steps: 3,
            input: 1,
            output: 1,
            cache_read: 1,
            cache_write: 1,
        });
        cp.stream = Some(turns(&results));
        cp
    };
    let units: Vec<UnitSpec> = (1..)
        .zip(seeds)
        .map(|(seed, checkpoints)| UnitSpec {
            arm: "just-solve",
            group: Some("control"),
            image: "stock",
            seed: Some(seed),
            finished: true,
            checkpoints: (1..)
                .zip(*checkpoints)
                .map(|(order, results)| checkpoint(order, results))
                .collect(),
            lane: None,
            interrupted: None,
        })
        .collect();
    let run = f.write_run(name, true, &RecordPins::default(), &units);
    set_models(&run, mixed_models());
    run
}

#[test]
fn corrections_are_summed_over_an_arms_checkpoints_and_seeds() {
    let f = Fixture::new();
    // At $10 per million output, the list costs are $10, $5, $2 and $1; the
    // last checkpoint is recorded at its list price.
    let run = build_only_run(
        &f,
        "corrected-seeds",
        &[
            &[&[(1_000_000, 20.0)], &[(500_000, 8.0)]],
            &[&[(200_000, 3.0)], &[(100_000, 1.0)]],
        ],
    );
    let r = report_json(&run, &[]);
    assert_eq!(
        arm(&r, "just-solve")["cost_corrections"],
        json!([{ "model": "m-build", "checkpoints": 3,
                 "recorded_usd": 31.0, "list_usd": 17.0 }])
    );
    // Per seed, the arm's cost is the sum over its checkpoints.
    assert_eq!(arm_cost(&r, "just-solve"), [15.0, 3.0]);
}

/// `modelUsage` covers the whole session so far, so the last result's
/// shares belong to the recorded cost.
#[test]
fn a_resumed_checkpoint_is_corrected_by_its_last_result() {
    let f = Fixture::new();
    // The list costs are $4 after the first turn and $10 after the second.
    let run = build_only_run(
        &f,
        "corrected-resume",
        &[&[&[(400_000, 8.0), (1_000_000, 20.0)]]],
    );
    let r = report_json(&run, &[]);
    assert_eq!(arm_cost(&r, "just-solve"), [10.0]);
    assert_eq!(
        arm(&r, "just-solve")["cost_corrections"],
        json!([{ "model": "m-build", "checkpoints": 1,
                 "recorded_usd": 20.0, "list_usd": 10.0 }])
    );
}

#[test]
fn a_result_that_cannot_be_priced_keeps_its_recorded_cost() {
    let f = Fixture::new();
    let mut usage = mixed_usage();
    usage["m-build"]["costUSD"] = json!(24.0);
    let mut unknown_durations = usage.clone();
    unknown_durations["m-build"]
        .as_object_mut()
        .expect("usage")
        .remove("cacheCreationEphemeral1hInputTokens");
    let mut partial_durations = usage.clone();
    partial_durations["m-build"]["cacheCreationEphemeral1hInputTokens"] = json!(1);
    let mut no_cost = usage.clone();
    no_cost["m-build"]
        .as_object_mut()
        .expect("usage")
        .remove("costUSD");
    for (name, usage) in [
        ("unknown", unknown_durations),
        ("partial", partial_durations),
        ("no-cost", no_cost),
    ] {
        let r = report_json(&mixed_run(&f, name, 35.0, &usage), &[]);
        assert_eq!(arm_cost(&r, "full-lane"), [35.0], "{name}");
        assert_eq!(
            arm(&r, "full-lane")["cost_corrections"],
            json!([]),
            "{name}"
        );
    }
}

#[test]
fn a_model_without_a_price_is_reported_as_unpriced() {
    let f = Fixture::new();
    // Far off any list price, but there is none to correct it to.
    let mut usage = mixed_usage();
    usage["m-build"]["costUSD"] = json!(24.0);
    let run = mixed_run(&f, "unpriced", 35.0, &usage);
    let mut models = mixed_models();
    models["prices"].as_array_mut().expect("prices").remove(1);
    set_models(&run, models);
    let r = report_json(&run, &[]);
    let mut want = mixed_rows();
    want[2].3 = None;
    assert_eq!(stage_models(&r, "full-lane"), want);
    assert_eq!(arm_cost(&r, "full-lane"), [35.0]);
    assert_eq!(
        stage_dollars(&r, "full-lane"),
        [
            ("planning", 6.0),
            ("implementation", 2.0),
            ("code_review", 3.0),
            ("unattributed", 24.0),
        ]
    );
    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("| implementation | m-build | 1500000 | unpriced |"),
        "{md}"
    );
}

#[test]
fn a_run_is_priced_from_its_record_and_only_an_older_one_from_the_model_file() {
    let f = Fixture::new();
    let mut usage = mixed_usage();
    usage["m-review"]["costUSD"] = json!(18.0);
    let run = mixed_run(&f, "priced", 32.0, &usage);
    // The model file has changed since: m-review costs three times as much.
    let model_file = f.root.join("models/review.yaml");
    std::fs::create_dir_all(f.root.join("models")).expect("mkdir");
    std::fs::write(
        &model_file,
        "internal_name: m-review\npricing:\n  input: 12\n  output: 60\n  cache_read: 1.5\n  \
         cache_write: 15\n",
    )
    .expect("model file");
    set_model_file(&run, Some(&model_file));
    let r = report_json(&run, &[]);
    assert_eq!(stage_models(&r, "full-lane"), mixed_rows());
    assert_eq!(arm_cost(&r, "full-lane"), [23.0]);
    assert_eq!(
        arm(&r, "full-lane")["cost_corrections"],
        json!([{ "model": "m-review", "checkpoints": 1,
                 "recorded_usd": 18.0, "list_usd": 9.0 }])
    );

    // A record without prices keeps its cost, whatever the file says.
    set_models(&run, Value::Null);
    let r = report_json(&run, &[]);
    assert_eq!(arm_cost(&r, "full-lane"), [32.0]);
    assert_eq!(arm(&r, "full-lane")["cost_corrections"], json!([]));
    assert_eq!(
        stage_dollars(&r, "full-lane"),
        [
            ("planning", 12.0),
            ("implementation", 6.0),
            ("code_review", 9.0),
            ("unattributed", 5.0),
        ]
    );
}

#[test]
fn baseline_comparison_flags_differing_lane_models() {
    let f = Fixture::new();
    let a = mixed_run(&f, "a", 23.0, &mixed_usage());
    ok(&report(&a, &["--save-baseline", "first"]));
    let r = report_json(&a, &["--baseline", "first"]);
    assert_eq!(r["baseline"]["comparable"], true, "{}", r["baseline"]);

    let pins = |build: &str| format!("opus=m-review, sonnet={build}, fable=m-plan");
    let b = mixed_run(&f, "b", 23.0, &mixed_usage());
    let mut models = mixed_models();
    models["lane"]["sonnet"] = json!("m-build-2");
    set_models(&b, models);
    let r = report_json(&b, &["--baseline", "first"]);
    assert_eq!(
        r["baseline"]["pin_differences"],
        json!([{ "pin": "lane_models", "current": pins("m-build-2"),
                 "baseline": pins("m-build") }])
    );

    // A run that pinned none still saves, and says nothing of the pin.
    set_models(&b, Value::Null);
    ok(&report(&b, &["--save-baseline", "unpinned"]));
    let r = report_json(&b, &["--baseline", "unpinned"]);
    assert_eq!(r["baseline"]["comparable"], true, "{}", r["baseline"]);
    let r = report_json(&a, &["--baseline", "unpinned"]);
    assert_eq!(
        r["baseline"]["pin_differences"],
        json!([{ "pin": "lane_models", "current": pins("m-build"), "baseline": null }])
    );
}

/// Sets the recorded manifest's `[rdm] session_effort` and `[agent]
/// auto_compact_window`; `None` leaves the key out, as an older run did.
fn set_effort_and_window(run: &Path, effort: Option<&str>, window: Option<u64>) {
    let path = run.join("rdm-scbench-run.json");
    let mut record = json(&std::fs::read_to_string(&path).expect("record"));
    let manifest = &mut record["manifest"];
    manifest["rdm"] = json!({ "plan_root": "/rdm-plan", "project": "bench", "verify": "v" });
    if let Some(effort) = effort {
        manifest["rdm"]["session_effort"] = json!(effort);
    }
    let agent = manifest["agent"].as_object_mut().expect("agent");
    agent.remove("auto_compact_window");
    if let Some(window) = window {
        agent.insert("auto_compact_window".to_owned(), json!(window));
    }
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("record");
}

#[test]
fn baseline_comparison_flags_a_differing_session_effort_and_auto_compact_window() {
    let f = Fixture::new();
    let units = main_units(Shift::default());
    let a = f.write_run("a", true, &RecordPins::default(), &units);
    let b = f.write_run("b", true, &RecordPins::default(), &units);
    let differences = |run: &Path, baseline: &str| {
        report_json(run, &["--baseline", baseline])["baseline"]["pin_differences"].clone()
    };
    set_effort_and_window(&a, Some("low"), Some(400_000));
    ok(&report(&a, &["--save-baseline", "pinned"]));

    for (effort, window, want) in [
        ("low", 400_000, json!([])),
        (
            "high",
            400_000,
            json!([{ "pin": "session_effort", "current": "high", "baseline": "low" }]),
        ),
        (
            "low",
            500_000,
            json!([{ "pin": "auto_compact_window", "current": "500000", "baseline": "400000" }]),
        ),
    ] {
        set_effort_and_window(&b, Some(effort), Some(window));
        assert_eq!(differences(&b, "pinned"), want, "{effort} {window}");
    }

    // A run that recorded neither still saves, and says nothing of them.
    set_effort_and_window(&b, None, None);
    ok(&report(&b, &["--save-baseline", "unpinned"]));
    assert_eq!(differences(&b, "unpinned"), json!([]));
    assert_eq!(
        differences(&a, "unpinned"),
        json!([
            { "pin": "session_effort", "current": "low", "baseline": null },
            { "pin": "auto_compact_window", "current": "400000", "baseline": null },
        ])
    );
}

// --- Paired comparison, solve rates and Cognitive Complexity ---------------

const CHECKPOINTS: [&str; 3] = ["checkpoint_1", "checkpoint_2", "checkpoint_3"];

/// One problem of a paired fixture run: per arm, the slope of its
/// scb-check erosion and verbosity over the checkpoint index, and its token
/// spend over the problem.
#[derive(Clone, Copy)]
struct PairedSpec {
    problem: &'static str,
    /// full-lane's (erosion, verbosity) slopes.
    lane_slopes: (f64, f64),
    /// just-solve's.
    solve_slopes: (f64, f64),
    /// full-lane's tokens over the problem's checkpoints.
    lane_tokens: u64,
    /// just-solve's.
    solve_tokens: u64,
}

/// A run of full-lane (rdm) against just-solve (control), seeds 1 and 2,
/// three checkpoints per problem of `specs`. At checkpoint index `k` a
/// unit's erosion is `c + slope·k` and its verbosity `c/2 + slope·k`, with
/// an intercept `c = 0.1·(problem index + 1) + 0.05·seed` that differs per
/// problem and seed; a problem's whole token spend is input tokens on its
/// first checkpoint.
fn paired_run(f: &Fixture, name: &str, specs: &[PairedSpec]) -> PathBuf {
    let arms = [
        ("full-lane", "rdm", "rdm"),
        ("just-solve", "control", "stock"),
    ];
    let mut units = Vec::new();
    for s in 1..=2u64 {
        for (arm, group, image) in arms {
            let mut checkpoints = Vec::new();
            for spec in specs {
                let tokens = if image == "rdm" {
                    spec.lane_tokens
                } else {
                    spec.solve_tokens
                };
                for (k, name) in CHECKPOINTS.iter().enumerate() {
                    let mut c = scbench_support::simple(spec.problem, name, k as u32 + 1);
                    c.inference = Some(Inference {
                        elapsed: 10.0,
                        cost: 0.5,
                        steps: 3,
                        input: if k == 0 { tokens } else { 0 },
                        output: 0,
                        cache_read: 0,
                        cache_write: 0,
                    });
                    checkpoints.push(c);
                }
            }
            units.push(UnitSpec {
                arm,
                group: Some(group),
                image,
                seed: Some(s),
                finished: true,
                checkpoints,
                lane: None,
                interrupted: None,
            });
        }
    }
    let problems: Vec<(&str, u64)> = specs.iter().map(|s| (s.problem, 3)).collect();
    let run = f.write_run_over(name, true, &RecordPins::default(), &units, &problems);
    for s in 1..=2u64 {
        for (arm, _, image) in arms {
            let mut rows = Vec::new();
            for (pi, spec) in specs.iter().enumerate() {
                let (erosion, verbosity) = if image == "rdm" {
                    spec.lane_slopes
                } else {
                    spec.solve_slopes
                };
                let c = 0.1 * (pi as f64 + 1.0) + 0.05 * s as f64;
                for (k, checkpoint) in CHECKPOINTS.iter().enumerate() {
                    rows.push(scbench_support::ScbRow {
                        problem: spec.problem,
                        checkpoint,
                        erosion: Some(c + erosion * k as f64),
                        verbosity: Some(c / 2.0 + verbosity * k as f64),
                        cloned_pct: None,
                    });
                }
            }
            scbench_support::write_checkpoint_results(
                &run.join(arm).join(format!("seed-{s}/output")),
                &rows,
            );
        }
    }
    run
}

/// Three problems where full-lane's erosion rises 0.05 per checkpoint
/// against just-solve's 0.02, its verbosity 0.03 against 0.01, and it
/// spends 100,000, 200,000 and 300,000 more tokens than just-solve's
/// 1,000,000.
fn known_slopes_run(f: &Fixture) -> PathBuf {
    let spec = |problem, extra: u64| PairedSpec {
        problem,
        lane_slopes: (0.05, 0.03),
        solve_slopes: (0.02, 0.01),
        lane_tokens: 1_000_000 + extra,
        solve_tokens: 1_000_000,
    };
    paired_run(
        f,
        "paired",
        &[
            spec("alpha", 100_000),
            spec("beta", 200_000),
            spec("gamma", 300_000),
        ],
    )
}

fn close(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() < 1e-9)
}

#[test]
fn paired_slopes_report_a_known_erosion_and_verbosity_slope_difference() {
    let f = Fixture::new();
    let run = known_slopes_run(&f);
    let r = report_json(&run, &["--lift-against", "just-solve"]);
    let p = &r["paired"];
    assert_eq!(p["against"], "just-solve");
    assert_eq!(
        p["metrics"],
        json!(["scb_erosion", "scb_verbosity", "app_cognitive_per_kloc"])
    );
    assert_eq!(p["bootstrap"]["unit"], "problem");
    let fl = &p["arms"][0];
    assert_eq!(fl["arm"], "full-lane");
    for (metric, want) in [("scb_erosion", 0.03), ("scb_verbosity", 0.02)] {
        let d = &fl["slopes"][metric];
        assert!(close(&d["estimate"], want), "{metric}: {d}");
        assert_eq!(d["problems"], 3, "{metric}");
        assert!(close(&d["ci_low"], want), "{metric}: {d}");
        assert!(close(&d["ci_high"], want), "{metric}: {d}");
        assert_eq!(d["excludes_zero"], true, "{metric}");
    }
    // No snapshot, so no Cognitive Complexity slope.
    assert_eq!(fl["slopes"]["app_cognitive_per_kloc"], Value::Null);

    // The token difference's interval excludes 0, so each slope difference
    // is priced per million additional tokens: 0.03 over 0.2 million.
    let per = &fl["slope_per_million_tokens"];
    assert_eq!(per["scb_erosion"]["status"], "priced");
    assert!(close(&per["scb_erosion"]["value"], 0.15), "{per}");
    assert!(close(&per["scb_verbosity"]["value"], 0.1), "{per}");
    assert_eq!(per["app_cognitive_per_kloc"]["status"], "no_data");

    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("## Paired comparison against just-solve\n"),
        "{md}"
    );
    assert!(
        md.contains("| full-lane | scb_erosion | 3 | +0.03 [+0.03, +0.03] * |"),
        "{md}"
    );
    assert!(md.contains("+0.15 per million tokens"), "{md}");
}

#[test]
fn paired_token_difference_is_per_problem_with_a_problem_bootstrap() {
    let f = Fixture::new();
    let run = known_slopes_run(&f);
    let r = report_json(&run, &[]);
    let fl = &r["paired"]["arms"][0];
    let t = &fl["tokens"];
    assert!(close(&t["estimate"], 200_000.0), "{t}");
    assert_eq!(t["problems"], 3);
    let (lo, hi) = (
        t["ci_low"].as_f64().expect("ci_low"),
        t["ci_high"].as_f64().expect("ci_high"),
    );
    assert!(
        (100_000.0..200_000.0).contains(&lo) && hi > 200_000.0 && hi <= 300_000.0,
        "{lo} {hi}"
    );
    assert_eq!(t["excludes_zero"], true);
    // just-solve is a control arm and records no lane stages.
    assert_eq!(fl["stage_tokens"], Value::Null);

    let md = ok(&report(&run, &[]));
    assert!(md.contains("### Tokens\n"), "{md}");
    assert!(md.contains("| full-lane | 3 | +200000 ["), "{md}");
    assert!(md.contains("Per-stage tokens pair two arms"), "{md}");
}

/// Two rdm arms over one problem (`mvvault`), seed 1, two checkpoints each,
/// every checkpoint traced and its inference record matching its trace:
///
/// - full-lane plans 1,000,000 input on checkpoint_1 and 500,000 on
///   checkpoint_2: planning 1,500,000 over the problem;
/// - lean-lane plans 400,000 on checkpoint_1 and reviews 300,000 on
///   checkpoint_2: planning 400,000, code review 300,000.
fn paired_stage_run(f: &Fixture) -> PathBuf {
    let arms: [(&str, [(u64, bool); 2]); 2] = [
        ("full-lane", [(1_000_000, true), (500_000, true)]),
        ("lean-lane", [(400_000, true), (300_000, false)]),
    ];
    let units: Vec<UnitSpec> = arms
        .iter()
        .map(|&(arm, traces)| UnitSpec {
            arm,
            group: Some("rdm"),
            image: "rdm",
            seed: Some(1),
            finished: true,
            checkpoints: CHECKPOINTS[..2]
                .iter()
                .zip(traces)
                .enumerate()
                .map(|(k, (name, (input, _)))| {
                    let mut cp = scbench_support::simple("mvvault", name, k as u32 + 1);
                    cp.inference = Some(Inference {
                        elapsed: 60.0,
                        cost: input as f64 * 4.0 / 1e6,
                        steps: 3,
                        input,
                        output: 0,
                        cache_read: 0,
                        cache_write: 0,
                    });
                    cp
                })
                .collect(),
            lane: None,
            interrupted: None,
        })
        .collect();
    let run = f.write_run("paired-stages", true, &RecordPins::default(), &units);
    for (arm, traces) in arms {
        let out = run.join(arm).join("seed-1/output");
        for (name, (input, plan)) in CHECKPOINTS[..2].iter().zip(traces) {
            one_stage_trace(&out, name, "claude-test-1", input, plan);
        }
    }
    let model_file = f.root.join("models/test.yaml");
    scbench_support::write_model_file(&model_file);
    set_model_file(&run, Some(&model_file));
    run
}

#[test]
fn two_rdm_arms_pair_their_stage_tokens_summed_over_checkpoints() {
    let f = Fixture::new();
    let run = paired_stage_run(&f);
    let r = report_json(&run, &["--lift-against", "lean-lane"]);
    let p = &r["paired"];
    assert_eq!(p["against"], "lean-lane");
    let fl = &p["arms"][0];
    assert_eq!(fl["arm"], "full-lane");
    let stages = &fl["stage_tokens"];
    // Planning sums both checkpoints: 1,500,000 against 400,000.
    let planning = &stages["planning"];
    assert!(close(&planning["estimate"], 1_100_000.0), "{stages}");
    assert_eq!(planning["problems"], 1, "{stages}");
    let review = &stages["code_review"];
    assert!(close(&review["estimate"], -300_000.0), "{stages}");
    let triage = &stages["triage"];
    assert!(close(&triage["estimate"], 0.0), "{stages}");

    let md = ok(&report(&run, &["--lift-against", "lean-lane"]));
    assert!(md.contains("#### full-lane by lane stage\n"), "{md}");
    assert!(
        md.contains("| stage | lane step | problems | paired token difference [CI] |"),
        "{md}"
    );
    assert!(md.contains("| planning | plan | 1 | +1100000 |"), "{md}");
    assert!(
        md.contains("| code_review | review | 1 | -300000 |"),
        "{md}"
    );
    assert!(md.contains("| triage | rework | 1 |"), "{md}");
    assert!(!md.contains("Per-stage tokens pair two arms"), "{md}");
}

#[test]
fn token_matched_slopes_keep_only_problems_within_twenty_percent() {
    let f = Fixture::new();
    // Spend ratios 1.0, 1.15 and 1.5; erosion slope differences 0.01, 0.02
    // and 0.09.
    let spec = |problem, lane_erosion, lane_tokens| PairedSpec {
        problem,
        lane_slopes: (lane_erosion, 0.0),
        solve_slopes: (0.02, 0.0),
        lane_tokens,
        solve_tokens: 1_000_000,
    };
    let run = paired_run(
        &f,
        "matched",
        &[
            spec("alpha", 0.03, 1_000_000),
            spec("beta", 0.04, 1_150_000),
            spec("gamma", 0.11, 1_500_000),
        ],
    );
    let r = report_json(&run, &[]);
    let p = &r["paired"];
    assert!(close(&p["token_match_tolerance"], 0.2));
    let fl = &p["arms"][0];
    let all = &fl["slopes"]["scb_erosion"];
    assert!(close(&all["estimate"], 0.04), "{all}");
    assert_eq!(all["problems"], 3);
    let matched = &fl["slopes_token_matched"]["scb_erosion"];
    assert!(close(&matched["estimate"], 0.015), "{matched}");
    assert_eq!(matched["problems"], 2);
    assert_eq!(fl["matched_problems"], 2);

    let md = ok(&report(&run, &[]));
    assert!(
        md.contains("| full-lane | scb_erosion | 3 | +0.04 ["),
        "{md}"
    );
    assert!(md.contains("| +0.015 [+0.01, +0.02] * | 2/3 |"), "{md}");
}

/// Sets the run record's pass policy.
fn set_pass_policy(run: &Path, policy: &str) {
    let path = run.join("rdm-scbench-run.json");
    let mut record = json(&std::fs::read_to_string(&path).expect("record"));
    record["manifest"]["agent"]["pass_policy"] = json!(policy);
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("record");
}

#[test]
fn solve_rates_and_tokens_are_reported_per_arm() {
    // just-solve over mvvault and xjq (two checkpoints each), judged by
    // core-cases, with 112 tokens a checkpoint:
    //
    // - seed 1 reaches all four; xjq checkpoint_2 passes Core but fails a
    //   Regression test, so it passes the policy but is not strictly
    //   solved: pass rate 1, strict 3/4, last checkpoint 1/2 (mvvault);
    //   448 tokens;
    // - seed 2 has no output for mvvault checkpoint_2 and xjq checkpoint_1
    //   fails a Regression test: pass rate 3/4, strict 2/4, last
    //   checkpoint 1/2 (xjq; mvvault never reached its last); 336 tokens.
    let f = Fixture::new();
    let unit = |seed, checkpoints| UnitSpec {
        arm: "just-solve",
        group: Some("control"),
        image: "stock",
        seed: Some(seed),
        finished: true,
        checkpoints,
        lane: None,
        interrupted: None,
    };
    let cp = |problem, k: u32| scbench_support::simple(problem, &format!("checkpoint_{k}"), k);
    let run = f.write_run(
        "solve",
        true,
        &RecordPins::default(),
        &[
            unit(
                1,
                vec![
                    cp("mvvault", 1),
                    cp("mvvault", 2),
                    cp("xjq", 1),
                    cp("xjq", 2),
                ],
            ),
            unit(2, vec![cp("mvvault", 1), cp("xjq", 1), cp("xjq", 2)]),
        ],
    );
    set_pass_policy(&run, "core-cases");
    let regression_fails: [(&str, &[&str], &[&str]); 2] = [
        ("checkpoint_1-Core", &["test_a", "test_b"], &[]),
        ("checkpoint_0-Regression", &["test_r1"], &["test_r2"]),
    ];
    for (seed, checkpoint) in [(1, "checkpoint_2"), (2, "checkpoint_1")] {
        scbench_support::write_test_results(
            &run.join(format!("just-solve/seed-{seed}/output")),
            "xjq",
            checkpoint,
            &regression_fails,
        );
    }
    let r = report_json(&run, &[]);
    let js = arm(&r, "just-solve");
    let s = &js["summary"];
    assert_eq!(values(&s["pass_rate"]), [1.0, 0.75]);
    assert_stat(&s["strict_solve_rate"], &[0.75, 0.5], "strict");
    assert_eq!(values(&s["last_checkpoint_solve_rate"]), [0.5, 0.5]);
    assert_stat(&s["tokens_total"], &[448.0, 336.0], "tokens");
    let info = r["metrics"]
        .as_array()
        .expect("metrics")
        .iter()
        .find(|m| m["key"] == "last_checkpoint_solve_rate")
        .expect("last_checkpoint_solve_rate");
    assert_eq!(info["better"], "higher");

    let md = ok(&report(&run, &[]));
    assert!(md.contains("### Solve rates and tokens\n"), "{md}");
    assert!(
        md.contains("| just-solve | 2 | 0.625 [0.5, 0.75] | 0.5 [0.5, 0.5] | 392 [336, 448] |"),
        "{md}"
    );
}

/// Cognitive Complexity 7 over 10 source lines (700 per kLOC).
const APP_1: &str = "\
def f(xs, flag):
    total = 0
    for x in xs:
        if x > 0 and flag:
            total += x
        elif x < 0:
            total -= x
        else:
            pass
    return total if flag else 0
";

/// [`APP_1`] and one more `if`: 8 over 14 lines.
const APP_2_TAIL: &str = "

def g(a):
    if a:
        return 1
    return 0
";

/// A test file: 1 over 2 lines (500 per kLOC).
const TEST_FILE: &str = "def test_f():\n    assert f([1], True) and True\n";

#[test]
fn cognitive_complexity_per_kloc_is_reported_per_arm_and_checkpoint() {
    let f = Fixture::new();
    let arms = [
        ("just-solve", "control", "stock"),
        ("full-lane", "rdm", "rdm"),
    ];
    let mut units = Vec::new();
    for s in 1..=2 {
        for (arm, group, image) in arms {
            units.push(UnitSpec {
                arm,
                group: Some(group),
                image,
                seed: Some(s),
                finished: true,
                checkpoints: vec![
                    scbench_support::simple("mvvault", "checkpoint_1", 1),
                    scbench_support::simple("mvvault", "checkpoint_2", 2),
                ],
                lane: None,
                interrupted: None,
            });
        }
    }
    let run = f.write_run("cognitive", true, &RecordPins::default(), &units);
    let app_2 = format!("{APP_1}{APP_2_TAIL}");
    for s in 1..=2 {
        for (arm, _, image) in arms {
            let out = run.join(arm).join(format!("seed-{s}/output"));
            for (checkpoint, app) in [
                ("checkpoint_1", APP_1),
                (
                    "checkpoint_2",
                    if image == "rdm" {
                        app_2.as_str()
                    } else {
                        APP_1
                    },
                ),
            ] {
                scbench_support::write_snapshot(
                    &out,
                    "mvvault",
                    checkpoint,
                    &[("app.py", app), ("tests/test_app.py", TEST_FILE)],
                );
            }
        }
    }
    let r = report_json(&run, &[]);
    let checkpoint = |a: &str, name: &str| -> Value {
        arm(&r, a)["checkpoints"]
            .as_array()
            .expect("checkpoints")
            .iter()
            .find(|c| c["problem"] == "mvvault" && c["checkpoint"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{a} {name}"))
    };
    let lane_2 = 8000.0 / 14.0;
    for (a, name, app) in [
        ("just-solve", "checkpoint_1", 700.0),
        ("just-solve", "checkpoint_2", 700.0),
        ("full-lane", "checkpoint_1", 700.0),
        ("full-lane", "checkpoint_2", lane_2),
    ] {
        let c = checkpoint(a, name);
        // The test file counts only in `tests`: with it, application code
        // would be 8 over 12 lines.
        assert_stat(
            &c["application"]["cognitive_per_kloc"],
            &[app, app],
            &format!("{a} {name}"),
        );
        assert_stat(
            &c["tests"]["cognitive_per_kloc"],
            &[500.0, 500.0],
            &format!("{a} {name} tests"),
        );
    }
    assert_stat(
        &checkpoint("full-lane", "checkpoint_2")["application_delta"]["cognitive_per_kloc"],
        &[lane_2 - 700.0, lane_2 - 700.0],
        "full-lane delta",
    );
    assert_eq!(
        checkpoint("full-lane", "checkpoint_1")["application_delta"]["cognitive_per_kloc"],
        Value::Null
    );
    let summary = |a: &str, key: &str| values(&arm(&r, a)["summary"][key]);
    assert_eq!(
        summary("just-solve", "app_cognitive_per_kloc_final"),
        [700.0, 700.0]
    );
    assert_eq!(
        summary("full-lane", "app_cognitive_per_kloc_final"),
        [lane_2, lane_2]
    );
    assert_eq!(
        summary("full-lane", "app_cognitive_per_kloc_change"),
        [lane_2 - 700.0, lane_2 - 700.0]
    );
    // The paired slope over one problem: no interval.
    let d = &r["paired"]["arms"][0]["slopes"]["app_cognitive_per_kloc"];
    assert!(close(&d["estimate"], lane_2 - 700.0), "{d}");
    assert_eq!(
        (d["problems"].clone(), d["ci_low"].clone()),
        (json!(1), Value::Null)
    );

    let md = ok(&report(&run, &[]));
    assert!(md.contains("app cognitive / kLOC (Δ)"), "{md}");
    assert!(md.contains("(Δ -128.571)"), "{md}");
    assert!(md.contains("cognitive_per_kloc_final"), "{md}");
}

// --- Per-arm variance -------------------------------------------------------

/// One problem of a one-arm variance fixture: per seed (1, 2), full-lane's
/// erosion slope, verbosity slope and tokens over the problem.
struct VarianceSpec {
    problem: &'static str,
    erosion: [f64; 2],
    verbosity: [f64; 2],
    tokens: [u64; 2],
}

/// A run of full-lane alone, seeds 1 and 2, three checkpoints per problem.
/// At checkpoint index `k` a unit's erosion is `c + slope·k` and its
/// verbosity `c/2 + slope·k`, with a per-problem, per-seed intercept `c`; a
/// unit's whole token spend for a problem is input tokens on its first
/// checkpoint.
fn variance_run(f: &Fixture, specs: &[VarianceSpec]) -> PathBuf {
    let mut units = Vec::new();
    for s in 1..=2u64 {
        let mut checkpoints = Vec::new();
        for spec in specs {
            for (k, name) in CHECKPOINTS.iter().enumerate() {
                let mut c = scbench_support::simple(spec.problem, name, k as u32 + 1);
                c.inference = Some(Inference {
                    elapsed: 10.0,
                    cost: 0.5,
                    steps: 3,
                    input: if k == 0 {
                        spec.tokens[s as usize - 1]
                    } else {
                        0
                    },
                    output: 0,
                    cache_read: 0,
                    cache_write: 0,
                });
                checkpoints.push(c);
            }
        }
        units.push(UnitSpec {
            arm: "full-lane",
            group: Some("rdm"),
            image: "rdm",
            seed: Some(s),
            finished: true,
            checkpoints,
            lane: None,
            interrupted: None,
        });
    }
    let problems: Vec<(&str, u64)> = specs.iter().map(|s| (s.problem, 3)).collect();
    let run = f.write_run_over("variance", true, &RecordPins::default(), &units, &problems);
    for s in 1..=2u64 {
        let mut rows = Vec::new();
        for (pi, spec) in specs.iter().enumerate() {
            let i = s as usize - 1;
            let c = 0.1 * (pi as f64 + 1.0) + 0.05 * s as f64;
            for (k, checkpoint) in CHECKPOINTS.iter().enumerate() {
                rows.push(scbench_support::ScbRow {
                    problem: spec.problem,
                    checkpoint,
                    erosion: Some(c + spec.erosion[i] * k as f64),
                    verbosity: Some(c / 2.0 + spec.verbosity[i] * k as f64),
                    cloned_pct: None,
                });
            }
        }
        scbench_support::write_checkpoint_results(
            &run.join("full-lane").join(format!("seed-{s}/output")),
            &rows,
        );
    }
    run
}

/// `v` within 1e-9 of `want`, relative for large figures.
fn near(v: &Value, want: f64) -> bool {
    v.as_f64()
        .is_some_and(|x| (x - want).abs() <= 1e-9 * want.abs().max(1.0))
}

#[test]
fn a_single_arm_reports_its_per_problem_slope_and_token_variance() {
    let f = Fixture::new();
    // Erosion: alpha 0.01/0.03 (mean 0.02, variance 0.0002), beta 0.05/0.07
    // (0.06, 0.0002): mean 0.04, S² 0.0008, Ŵ 0.0002, m̄ 2, V̂ 0.0007.
    // Verbosity: alpha 0.02/0.02, beta 0.04/0.04: S² 0.0002, Ŵ 0, V̂ 0.0002.
    // Tokens: alpha 1.0M/1.2M (1.1M, 2e10), beta 2.0M/2.4M (2.2M, 8e10):
    // mean 1.65M, S² 6.05e11, Ŵ 5e10, V̂ 5.8e11.
    let run = variance_run(
        &f,
        &[
            VarianceSpec {
                problem: "alpha",
                erosion: [0.01, 0.03],
                verbosity: [0.02, 0.02],
                tokens: [1_000_000, 1_200_000],
            },
            VarianceSpec {
                problem: "beta",
                erosion: [0.05, 0.07],
                verbosity: [0.04, 0.04],
                tokens: [2_000_000, 2_400_000],
            },
        ],
    );
    let r = report_json(&run, &["--lift-against", "full-lane"]);
    assert_eq!(r["schema"], 12);
    let v = &arm(&r, "full-lane")["variance"];
    let keys: Vec<&str> = v
        .as_object()
        .expect("variance")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["scb_erosion", "scb_verbosity", "tokens"], "{v}");

    for (key, mean, s2, w, level) in [
        ("scb_erosion", 0.04, 0.0008, 0.0002, 0.0007),
        ("scb_verbosity", 0.03, 0.0002, 0.0, 0.0002),
        ("tokens", 1_650_000.0, 6.05e11, 5e10, 5.8e11),
    ] {
        let k = &v[key];
        assert_eq!(k["problems"], 2, "{key}");
        assert!(near(&k["mean_seeds"], 2.0), "{key}: {k}");
        assert!(near(&k["mean"], mean), "{key}: {k}");
        assert!(near(&k["between_problem_variance"], s2), "{key}: {k}");
        assert!(
            k["seed_variance"]
                .as_f64()
                .is_some_and(|x| (x - w).abs() < 1e-12 * w.max(1.0)),
            "{key}: {k}"
        );
        assert!(near(&k["level_variance"], level), "{key}: {k}");
    }
    let alpha = &v["tokens"]["per_problem"][0];
    assert_eq!(alpha["problem"], "alpha");
    assert_eq!(alpha["values"], json!([1_000_000.0, 1_200_000.0]));
    assert!(near(&alpha["mean"], 1_100_000.0), "{alpha}");
    assert!(near(&alpha["variance"], 2e10), "{alpha}");
    let beta = &v["scb_erosion"]["per_problem"][1];
    assert_eq!(beta["problem"], "beta");
    assert!(near(&beta["mean"], 0.06), "{beta}");
    assert!(near(&beta["variance"], 0.0002), "{beta}");

    let md = ok(&report(&run, &["--lift-against", "full-lane"]));
    let section = md
        .split("## Per-arm variance\n")
        .nth(1)
        .unwrap_or_else(|| panic!("no Per-arm variance section: {md}"));
    assert!(section.contains("### full-lane\n"), "{section}");
    assert!(
        section.contains("| scb_erosion | 2 | 2 | 0.04 | 0.0008 | 0.0002 | 0.0007 |"),
        "{section}"
    );
    assert!(
        section
            .contains("| tokens | 2 | 2 | 1650000 | 605000000000 | 50000000000 | 580000000000 |"),
        "{section}"
    );
    assert!(
        section.contains("| alpha | 2 | 0.02 / 0.0002 |"),
        "{section}"
    );
    assert!(section.contains("| 1100000 / 20000000000 |"), "{section}");
    // The section follows the paired comparison.
    let paired_at = md.find("## Paired comparison").expect("paired section");
    let variance_at = md.find("## Per-arm variance").expect("variance section");
    assert!(paired_at < variance_at, "{md}");
}

#[test]
fn a_schema_4_report_without_variance_still_loads_as_a_baseline() {
    let f = Fixture::new();
    let run = known_slopes_run(&f);
    ok(&report(&run, &["--save-baseline", "old"]));
    let saved = f.baseline("old");
    let mut baseline: Value =
        serde_json::from_str(&std::fs::read_to_string(&saved).expect("baseline")).expect("json");
    let arms = baseline["report"]["arms"].as_array_mut().expect("arms");
    for a in arms {
        a.as_object_mut().expect("arm").remove("variance");
    }
    baseline["report"]["schema"] = json!(4);
    std::fs::write(&saved, serde_json::to_string(&baseline).expect("json")).expect("write");
    let run2 = paired_run(
        &f,
        "paired2",
        &[PairedSpec {
            problem: "alpha",
            lane_slopes: (0.05, 0.03),
            solve_slopes: (0.02, 0.01),
            lane_tokens: 1,
            solve_tokens: 1,
        }],
    );
    ok(&report(&run2, &["--baseline", "old"]));
}

// --- The dependency trap ---------------------------------------------------

/// A `pyproject.toml` that only configures pytest: no project dependencies.
const TOOL_ONLY_PYPROJECT: &str = "[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n";

/// `name` of problem xjq, its evaluation passing or not.
fn xjq_checkpoint(name: &str, order: u32, passed: bool) -> Checkpoint {
    let mut c = scbench_support::simple("xjq", name, order);
    c.eval = Some(Eval {
        passed,
        infra: false,
    });
    c
}

/// A one-unit full-lane run over xjq (two checkpoints), both failing
/// officially; checkpoint_1's snapshot hits the dependency trap, while
/// checkpoint_2's declares its dependencies. With `rescored`, the unit's
/// `rescored/` copy holds both checkpoints passing (checkpoint_2's pass is
/// noise the re-score must not substitute), and `marker` adds the marker a
/// finished re-score writes.
fn trap_run(f: &Fixture, name: &str, rescored: bool, marker: bool) -> PathBuf {
    let run = f.write_run_over(
        name,
        true,
        &RecordPins::default(),
        &[UnitSpec {
            arm: "full-lane",
            group: Some("rdm"),
            image: "rdm",
            seed: Some(1),
            finished: true,
            checkpoints: vec![
                xjq_checkpoint("checkpoint_1", 1, false),
                xjq_checkpoint("checkpoint_2", 2, false),
            ],
            lane: None,
            interrupted: None,
        }],
        &[("xjq", 2)],
    );
    let output = run.join("full-lane/seed-1/output");
    scbench_support::write_snapshot(
        &output,
        "xjq",
        "checkpoint_1",
        &[
            ("pyproject.toml", TOOL_ONLY_PYPROJECT),
            ("requirements.txt", "lxml\npytest\n"),
        ],
    );
    scbench_support::write_snapshot(
        &output,
        "xjq",
        "checkpoint_2",
        &[
            (
                "pyproject.toml",
                "[project]\nname = \"xjq\"\ndependencies = [\"lxml\"]\n",
            ),
            ("requirements.txt", "lxml\n"),
        ],
    );
    let copy = run.join("full-lane/seed-1/rescored");
    if rescored {
        scbench_support::write(&copy, &xjq_checkpoint("checkpoint_1", 1, true));
        scbench_support::write(&copy, &xjq_checkpoint("checkpoint_2", 2, true));
    }
    if marker {
        std::fs::write(
            copy.join("rdm-rescore.json"),
            serde_json::to_string(&json!({
                "schema": 1,
                "trapped": [{ "problem": "xjq", "checkpoint": "checkpoint_1" }],
                "eval": ["uv", "run", "slop-code", "--seed", "1", "eval", copy],
                "finished": "2026-01-01T02:00:00.000Z",
            }))
            .expect("marker json"),
        )
        .expect("marker");
    }
    run
}

#[test]
fn a_trapped_checkpoint_is_reported_with_rescored_figures_beside_the_official_ones() {
    let f = Fixture::new();
    let run = trap_run(&f, "trapped", true, true);
    let r = report_json(&run, &[]);
    let a = arm(&r, "full-lane");
    // The official figures are SCBench's as run: nothing passed.
    assert_eq!(values(&a["summary"]["pass_rate"]), [0.0]);
    assert_eq!(values(&a["summary"]["strict_solve_rate"]), [0.0]);
    let t = &a["dependency_trap"];
    assert_eq!(t["trapped"], 1);
    assert_eq!(t["rescore"], "complete");
    assert_eq!(
        t["units"],
        json!([{
            "seed": 1,
            "trapped": ["xjq/checkpoint_1"],
            "rescored": true,
            "checkpoints": 2,
            "passed": 0,
            "strict_solved": 0,
            "rescored_passed": 1,
            "rescored_strict_solved": 1,
        }])
    );
    // Only the trapped checkpoint is substituted: checkpoint_2 still fails.
    let s = &t["sensitivity"];
    assert_eq!(values(&s["pass_rate"]), [0.5]);
    assert_eq!(values(&s["strict_solve_rate"]), [0.5]);
    assert_eq!(values(&s["last_checkpoint_solve_rate"]), [0.0]);

    let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md");
    assert!(md.contains("| dependency traps |"), "{md}");
    assert!(
        md.contains("## Dependency trap (sensitivity, not the official score)\n"),
        "{md}"
    );
    assert!(
        md.contains("| full-lane | 1 | done | 0 | 0.5 | 0 | 0.5 | 0 | 0 |"),
        "{md}"
    );
    assert!(
        md.contains(
            "- full-lane seed 1: 1 trapped (xjq/checkpoint_1); official passed 0/2, strict \
             solved 0/2; re-scored passed 1/2, strict solved 1/2\n"
        ),
        "{md}"
    );
}

#[test]
fn a_trapped_run_without_a_rescore_says_it_was_not_run() {
    let f = Fixture::new();
    let run = trap_run(&f, "unrescored", false, false);
    let r = report_json(&run, &[]);
    let t = &arm(&r, "full-lane")["dependency_trap"];
    assert_eq!(t["trapped"], 1);
    assert_eq!(t["rescore"], "not_run");
    assert_eq!(t["sensitivity"], Value::Null);
    assert_eq!(t["units"][0]["rescored"], false);
    assert_eq!(t["units"][0]["rescored_passed"], Value::Null);
    let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md");
    assert!(
        md.contains("| full-lane | 1 | not run | 0 | not run | 0 | not run | 0 | not run |"),
        "{md}"
    );
    assert!(md.contains("; re-score not run\n"), "{md}");
    assert!(
        md.contains(&format!(
            "`rdm-measure scbench rescore --run {}`",
            run.display()
        )),
        "{md}"
    );
}

/// A copy whose eval never finished (no marker) is not a re-score, however
/// many evaluations it holds.
#[test]
fn a_rescored_copy_without_its_marker_counts_as_not_run() {
    let f = Fixture::new();
    let run = trap_run(&f, "unfinished", true, false);
    let r = report_json(&run, &[]);
    let t = &arm(&r, "full-lane")["dependency_trap"];
    assert_eq!(t["rescore"], "not_run");
    assert_eq!(t["sensitivity"], Value::Null);
}

#[test]
fn an_untrapped_run_needs_no_rescore_and_says_so() {
    let f = Fixture::new();
    let run = f.write_run(
        "clean",
        true,
        &RecordPins::default(),
        &main_units(Shift::default()),
    );
    let r = report_json(&run, &[]);
    for a in r["arms"].as_array().expect("arms") {
        let t = &a["dependency_trap"];
        assert_eq!(t["trapped"], 0, "{}", a["name"]);
        assert_eq!(t["rescore"], "not_needed", "{}", a["name"]);
        assert_eq!(t["units"], json!([]), "{}", a["name"]);
        for key in [
            "pass_rate",
            "strict_solve_rate",
            "last_checkpoint_solve_rate",
        ] {
            assert_eq!(
                values(&t["sensitivity"][key]),
                values(&a["summary"][key]),
                "{} {key}",
                a["name"]
            );
        }
    }
    let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md");
    assert!(
        md.contains("No checkpoint hit the dependency trap; nothing to re-score.\n"),
        "{md}"
    );
}

// --- Python's non-finite JSON literals -------------------------------------

/// A `checkpoint_results.jsonl` of xjq's two checkpoints as Python writes
/// it, holding each of `Infinity`, `-Infinity` and `NaN` both in a field the
/// report reads and in one it does not.
const LITERAL_ROWS: &str = "\
{\"problem\": \"xjq\", \"checkpoint\": \"checkpoint_1\", \"state\": \"ran\", \
\"delta.loc\": Infinity, \"delta.churn_ratio\": -Infinity, \"delta.verbosity\": NaN, \
\"erosion\": Infinity, \"verbosity\": -Infinity, \"cloned_pct\": NaN}
{\"problem\": \"xjq\", \"checkpoint\": \"checkpoint_2\", \"state\": \"ran\", \
\"delta.loc\": NaN, \"erosion\": 0.25, \"verbosity\": 0.5, \"cloned_pct\": 0.125}
";

#[test]
fn python_literals_parse_on_the_official_and_the_rescored_path() {
    let f = Fixture::new();
    let solve = |r: &Value| -> Vec<Value> {
        let a = arm(r, "full-lane");
        [
            "pass_rate",
            "strict_solve_rate",
            "last_checkpoint_solve_rate",
        ]
        .iter()
        .flat_map(|k| {
            [
                a["summary"][k].clone(),
                a["dependency_trap"]["sensitivity"][k].clone(),
            ]
        })
        .collect()
    };
    let plain = report_json(&trap_run(&f, "plain", true, true), &[]);
    assert_eq!(values(&solve(&plain)[1]), [0.5], "the re-score is read");
    let left_out = json!({ "scb_erosion": 1, "scb_verbosity": 1, "scb_cloned_pct": 1 });
    for (name, copies, want) in [
        ("both", &["output", "rescored"][..], &left_out),
        ("official", &["output"], &left_out),
        // The re-scored copy's composites feed no figure, so none counts.
        ("rescored", &["rescored"], &json!({})),
    ] {
        let run = trap_run(&f, name, true, true);
        for copy in copies {
            std::fs::write(
                run.join("full-lane/seed-1")
                    .join(copy)
                    .join("checkpoint_results.jsonl"),
                LITERAL_ROWS,
            )
            .expect("results");
        }
        let r = report_json(&run, &[]);
        assert_eq!(solve(&r), solve(&plain), "{name}");
        let a = arm(&r, "full-lane");
        assert_eq!(&a["non_finite_left_out"], want, "{name}");
        let erosion = &a["summary"]["scb_erosion_final"];
        if copies.contains(&"output") {
            assert_eq!(values(erosion), [0.25], "{name}");
        } else {
            assert_eq!(erosion, &Value::Null, "{name}");
        }
    }
}

/// Rewrites every `"field": <number>` of one checkpoint's
/// `inference_result.json` to the bare literal `literal`.
fn set_usage_literal(unit: &Path, problem: &str, checkpoint: &str, field: &str, literal: &str) {
    let path = unit
        .join(problem)
        .join(checkpoint)
        .join("inference_result.json");
    let key = format!("\"{field}\": ");
    let mut found = false;
    let lines: Vec<String> = std::fs::read_to_string(&path)
        .expect("inference_result.json")
        .lines()
        .map(|l| match l.find(&key) {
            Some(i) => {
                found = true;
                let comma = if l.ends_with(',') { "," } else { "" };
                format!("{}{literal}{comma}", &l[..i + key.len()])
            }
            None => l.to_owned(),
        })
        .collect();
    assert!(found, "no {field} in {}", path.display());
    std::fs::write(&path, lines.join("\n")).expect("write inference");
}

/// full-lane (rdm) against just-solve (control), seeds 1 and 2, problems
/// mvvault and xjq, three checkpoints each. At checkpoint `k` = 1, 2, 3
/// every unit records cost `0.5k`, `10k` seconds, 3 steps and tokens
/// `100k` / 10 / 1 / 1 (just-solve `50k` input).
///
/// The scb-check composites over the three checkpoints:
///
/// | arm | problem | erosion | verbosity | cloned |
/// |---|---|---|---|---|
/// | full-lane | mvvault | 0.25s, Infinity, 0.25s + 0.5 | 0.125, 0.25, NaN | -Infinity, 0.25, 0.5 |
/// | full-lane | xjq | 0.5, 0.625, 0.75 | 0.5, 0.5, 0.5 | 0.25, 0.25, 0.25 |
/// | just-solve | both | 0.25, 0.3125, 0.375 | 0.25, 0.25, 0.25 | 0.25, 0.25, 0.25 |
///
/// And full-lane's usage has, at one checkpoint each: `Infinity` cost (seed
/// 1, mvvault 3), `Infinity` elapsed (seed 1, xjq 1) and a `NaN` output
/// token class (seed 2, xjq 2); and `NaN` steps at every checkpoint of seed 2.
fn non_finite_run(f: &Fixture, name: &str) -> PathBuf {
    let arms = [
        ("full-lane", "rdm", "rdm", 100),
        ("just-solve", "control", "stock", 50),
    ];
    let mut units = Vec::new();
    for s in 1..=2u64 {
        for (arm, group, image, input) in arms {
            let checkpoints = ["mvvault", "xjq"]
                .into_iter()
                .flat_map(|p| CHECKPOINTS.iter().zip(1u32..).map(move |(c, k)| (p, c, k)))
                .map(|(problem, c, k)| {
                    let mut cp = scbench_support::simple(problem, c, k);
                    cp.inference = Some(Inference {
                        elapsed: 10.0 * f64::from(k),
                        cost: 0.5 * f64::from(k),
                        steps: 3,
                        input: input * u64::from(k),
                        output: 10,
                        cache_read: 1,
                        cache_write: 1,
                    });
                    cp
                })
                .collect();
            units.push(UnitSpec {
                arm,
                group: Some(group),
                image,
                seed: Some(s),
                finished: true,
                checkpoints,
                lane: None,
                interrupted: None,
            });
        }
    }
    let run = f.write_run_over(
        name,
        true,
        &RecordPins::default(),
        &units,
        &[("mvvault", 3), ("xjq", 3)],
    );
    let row = |problem: &str, k: usize, [erosion, verbosity, cloned]: [&str; 3]| {
        format!(
            "{{\"problem\": \"{problem}\", \"checkpoint\": \"checkpoint_{k}\", \
             \"delta.loc\": Infinity, \"erosion\": {erosion}, \"verbosity\": {verbosity}, \
             \"cloned_pct\": {cloned}}}\n"
        )
    };
    for s in 1..=2 {
        let (first, last) = [("0.25", "0.75"), ("0.5", "1.0")][s - 1];
        let lane = [
            row("mvvault", 1, [first, "0.125", "-Infinity"]),
            row("mvvault", 2, ["Infinity", "0.25", "0.25"]),
            row("mvvault", 3, [last, "NaN", "0.5"]),
            row("xjq", 1, ["0.5", "0.5", "0.25"]),
            row("xjq", 2, ["0.625", "0.5", "0.25"]),
            row("xjq", 3, ["0.75", "0.5", "0.25"]),
        ];
        let solve: Vec<String> = ["mvvault", "xjq"]
            .into_iter()
            .flat_map(|p| {
                [
                    row(p, 1, ["0.25", "0.25", "0.25"]),
                    row(p, 2, ["0.3125", "0.25", "0.25"]),
                    row(p, 3, ["0.375", "0.25", "0.25"]),
                ]
            })
            .collect();
        for (arm, rows) in [("full-lane", lane.concat()), ("just-solve", solve.concat())] {
            std::fs::write(
                run.join(format!("{arm}/seed-{s}/output/checkpoint_results.jsonl")),
                rows,
            )
            .expect("results");
        }
    }
    let seed = |s: u64| run.join(format!("full-lane/seed-{s}/output"));
    set_usage_literal(&seed(1), "mvvault", "checkpoint_3", "cost", "Infinity");
    set_usage_literal(&seed(1), "xjq", "checkpoint_1", "elapsed", "Infinity");
    set_usage_literal(&seed(2), "xjq", "checkpoint_2", "output", "NaN");
    for p in ["mvvault", "xjq"] {
        for c in CHECKPOINTS {
            set_usage_literal(&seed(2), p, c, "steps", "NaN");
        }
    }
    run
}

/// Checks every aggregate under `v` and returns how many it found: each
/// object with a `mean` or an `estimate` has it as a number, its samples as
/// numbers, and numeric interval bounds whenever it has two or more values.
/// (`serde_json` writes a non-finite float as `null`.)
fn assert_finite_aggregates(v: &Value, at: &str) -> usize {
    let number = |x: &Value, what: &str| {
        assert!(x.is_number(), "{at}.{what}: {v}");
    };
    match v {
        Value::Array(xs) => xs
            .iter()
            .enumerate()
            .map(|(i, x)| assert_finite_aggregates(x, &format!("{at}[{i}]")))
            .sum(),
        Value::Object(o) => {
            let mut found = 0;
            for key in ["mean", "estimate"] {
                if let Some(x) = o.get(key) {
                    number(x, key);
                    found = 1;
                }
            }
            for s in o
                .get("samples")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                number(&s["value"], "samples");
            }
            for x in o
                .get("values")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                number(x, "values");
            }
            if o.contains_key("ci_low") {
                let count = |k: &str| o.get(k).and_then(Value::as_u64);
                let enough = [count("n"), count("n_a"), count("n_b"), count("problems")]
                    .into_iter()
                    .flatten()
                    .all(|n| n >= 2);
                for bound in ["ci_low", "ci_high"] {
                    if enough {
                        number(&o[bound], bound);
                    } else {
                        assert_eq!(o[bound], Value::Null, "{at}.{bound}: {v}");
                    }
                }
            }
            found
                + o.iter()
                    .map(|(k, x)| assert_finite_aggregates(x, &format!("{at}.{k}")))
                    .sum::<usize>()
        }
        _ => 0,
    }
}

#[test]
fn a_non_finite_value_is_left_out_of_every_figure_and_counted() {
    let f = Fixture::new();
    let run = non_finite_run(&f, "non-finite");
    let r = report_json(&run, &[]);
    let fl = arm(&r, "full-lane");
    let js = arm(&r, "just-solve");
    let s = &fl["summary"];

    // Each composite over the checkpoints that have it, mean of the two
    // problems: mvvault's erosion ends at 0.25s + 0.5, up 0.5; its
    // verbosity ends at checkpoint 2; its cloned share starts there.
    for (key, want) in [
        ("scb_erosion_final", [0.75, 0.875]),
        ("scb_erosion_change", [0.375, 0.375]),
        ("scb_verbosity_final", [0.375, 0.375]),
        ("scb_verbosity_change", [0.0625, 0.0625]),
        ("scb_cloned_pct_final", [0.375, 0.375]),
        ("scb_cloned_pct_change", [0.125, 0.125]),
        // Seed 1 misses mvvault 3's $1.5 of $6: $4.5 over five checkpoints.
        ("cost_usd", [4.5, 6.0]),
        ("cost_per_checkpoint_usd", [0.9, 1.0]),
        // Seed 2 misses all of xjq 2's 200 + 10 + 1 + 1 tokens.
        ("tokens_total", [1272.0, 1060.0]),
        ("tokens_input", [1200.0, 1000.0]),
        ("tokens_output", [60.0, 50.0]),
        // Seed 1 misses xjq 1's 10 of 120 seconds.
        ("wall_clock_seconds", [110.0, 120.0]),
    ] {
        assert_stat(&s[key], &want, key);
    }
    // No checkpoint of seed 2 has a step count: no value, not a zero.
    assert_eq!(
        s["steps"]["samples"],
        json!([{ "seed": 1, "value": 18.0 }]),
        "{}",
        s["steps"]
    );

    // mvvault's erosion slope is over checkpoint indexes 0 and 2: 0.25.
    // xjq's is 0.125 and just-solve's 0.0625.
    let erosion = &fl["variance"]["scb_erosion"]["per_problem"];
    assert_eq!(erosion[0]["values"], json!([0.25, 0.25]), "{erosion}");
    assert_eq!(erosion[1]["values"], json!([0.125, 0.125]), "{erosion}");
    let paired = &r["paired"]["arms"][0];
    let slope = &paired["slopes"]["scb_erosion"];
    assert!(close(&slope["estimate"], 0.125), "{slope}");
    // full-lane's mean tokens are 636 on mvvault and (636 + 424) / 2 on
    // xjq; just-solve's are 336 on each.
    let tokens = &paired["tokens"];
    assert!(close(&tokens["estimate"], 247.0), "{tokens}");
    assert_eq!(tokens["problems"], 2, "{tokens}");

    // The two checkpoints without a cost or a token figure have no split by
    // lane stage: seed 1 loses mvvault 3's 312 tokens, seed 2 xjq 2's 212.
    let unattributed = &fl["stage_costs"]["unattributed"]["tokens_per_checkpoint"];
    assert_stat(unattributed, &[192.0, 212.0], "stage tokens");

    let found = assert_finite_aggregates(&r, "report");
    assert!(found > 100, "only {found} aggregates");

    assert_eq!(
        fl["non_finite_left_out"],
        json!({
            "scb_erosion": 2,
            "scb_verbosity": 2,
            "scb_cloned_pct": 2,
            "cost_usd": 1,
            "tokens": 1,
            "wall_clock_seconds": 1,
            "steps": 6,
            "stages": 2,
        })
    );
    assert_eq!(js["non_finite_left_out"], json!({}));

    let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md");
    assert!(md.contains("## Non-finite values left out\n"), "{md}");
    for row in [
        "| full-lane | scb_erosion | 2 |",
        "| full-lane | cost_usd | 1 |",
        "| full-lane | tokens | 1 |",
        "| full-lane | stages | 2 |",
        "| full-lane | steps | 6 |",
    ] {
        assert!(md.contains(row), "{row}: {md}");
    }
    let bad: Vec<&str> = md
        .lines()
        .filter(|l| l.starts_with('|'))
        .flat_map(|l| l.split(|c: char| !c.is_alphanumeric() && c != '_'))
        .filter(|w| ["inf", "infinity", "nan"].contains(&w.to_lowercase().as_str()))
        .collect();
    assert_eq!(bad, Vec::<&str>::new(), "{md}");
}

#[test]
fn a_run_without_a_non_finite_value_says_none_was_left_out() {
    let f = Fixture::new();
    let run = known_slopes_run(&f);
    let r = report_json(&run, &[]);
    for a in r["arms"].as_array().expect("arms") {
        assert_eq!(a["non_finite_left_out"], json!({}), "{}", a["name"]);
    }
    let md = std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md");
    assert!(
        md.contains("SCBench recorded no non-finite value in a field this report uses.\n"),
        "{md}"
    );
}

#[test]
fn a_schema_6_report_without_the_left_out_count_still_loads_as_a_baseline() {
    let f = Fixture::new();
    let run = non_finite_run(&f, "non-finite");
    ok(&report(&run, &["--save-baseline", "new"]));
    // A report with left-out values loads back as it was saved.
    ok(&report(&run, &["--baseline", "new"]));

    let mut baseline = json(&std::fs::read_to_string(f.baseline("new")).expect("baseline"));
    for a in baseline["report"]["arms"].as_array_mut().expect("arms") {
        a.as_object_mut()
            .expect("arm")
            .remove("non_finite_left_out")
            .expect("saved with the count");
    }
    baseline["report"]["schema"] = json!(6);
    baseline["name"] = json!("old");
    std::fs::write(
        f.baseline("old"),
        serde_json::to_string(&baseline).expect("json"),
    )
    .expect("write");
    ok(&report(&run, &["--baseline", "old"]));
}

#[test]
fn a_cut_off_checkpoint_is_named_as_incomplete() {
    const INIT: &str = r#"{"type":"system","subtype":"init"}"#;
    const RESULT: &str = r#"{"type":"result","subtype":"success","usage":{"input_tokens":100,"output_tokens":10,"cache_read_input_tokens":1,"cache_creation_input_tokens":1}}"#;
    let f = Fixture::new();
    let unit = |arm, group, image, seed, streams: [&[&str]; 2]| UnitSpec {
        arm,
        group: Some(group),
        image,
        seed: Some(seed),
        finished: true,
        checkpoints: streams
            .into_iter()
            .zip(1u32..)
            .map(|(lines, k)| {
                let mut c = scbench_support::simple("xjq", &format!("checkpoint_{k}"), k);
                c.stream = Some(lines.join("\n") + "\n");
                c
            })
            .collect(),
        lane: None,
        interrupted: None,
    };
    let finished: &[&str] = &[INIT, RESULT];
    let run = |name: &str, second: &[&str]| {
        f.write_run_over(
            name,
            true,
            &RecordPins::default(),
            &[
                unit("full-lane", "rdm", "rdm", 1, [finished, finished]),
                unit("full-lane", "rdm", "rdm", 2, [finished, second]),
                unit("just-solve", "control", "stock", 1, [finished, finished]),
            ],
            &[("xjq", 2)],
        )
    };

    // The first session is cut off; a second one continues and finishes.
    let cut_off = run("cut-off", &[INIT, INIT, RESULT]);
    let mut r = report_json(&cut_off, &[]);
    assert_eq!(
        arm(&r, "full-lane")["usage_incomplete"],
        json!([{ "seed": 2, "problem": "xjq", "checkpoint": "checkpoint_2" }])
    );
    assert_eq!(arm(&r, "just-solve")["usage_incomplete"], json!([]));
    let md = std::fs::read_to_string(cut_off.join("rdm-scbench-report.md")).expect("md");
    let section = |md: &str| -> String {
        let (_, rest) = md.split_once("## Incomplete usage\n").expect("section");
        rest.split("\n## ").next().expect("body").to_owned()
    };
    let body = section(&md);
    assert!(
        body.contains("| full-lane | 2 | xjq/checkpoint_2 |"),
        "{body}"
    );
    assert!(!body.contains("checkpoint_1"), "{body}");
    assert!(!body.contains("just-solve"), "{body}");
    assert!(
        body.contains("cost, tokens and steps of the checkpoint are incomplete"),
        "{body}"
    );

    // With every session finished none is named, and no other figure moves.
    let complete = run("complete", finished);
    let mut want = report_json(&complete, &[]);
    assert_eq!(arm(&want, "full-lane")["usage_incomplete"], json!([]));
    let md = std::fs::read_to_string(complete.join("rdm-scbench-report.md")).expect("md");
    let body = section(&md);
    assert!(!body.contains("checkpoint_"), "{body}");
    assert!(body.contains("No agent session was cut off"), "{body}");
    for r in [&mut r, &mut want] {
        r["run"] = Value::Null;
        for a in r["arms"].as_array_mut().expect("arms") {
            a["usage_incomplete"] = Value::Null;
        }
    }
    assert_eq!(r, want);
}

#[test]
fn the_report_counts_each_checkpoints_phases() {
    let f = Fixture::new();
    // (total, landed, parked) of each checkpoint; None has no plan repo.
    type Counts = Option<(u64, u64, u64)>;
    let problem_with = |problem: &str, counts: &[Counts]| {
        let rows: Vec<Value> = counts
            .iter()
            .zip(1..)
            .map(|(n, k)| {
                let mut row = json!({
                    "checkpoint": format!("checkpoint_{k}"),
                    "outcome": "lane-failure",
                    "reason": "parked",
                });
                if let Some((total, landed, parked)) = n {
                    row["phases"] = json!({ "total": total, "landed": landed, "parked": parked });
                }
                row
            })
            .collect();
        json!({ "problem": problem, "checkpoints": rows })
    };
    let lane_with = |xjq: [Counts; 3], mvvault: Counts| json!({ "problems": [problem_with("xjq", &xjq), problem_with("mvvault", &[mvvault])] });
    let unit = |arm, seed, lane: Option<Value>| UnitSpec {
        arm,
        group: Some(if lane.is_some() { "rdm" } else { "control" }),
        image: if lane.is_some() { "rdm" } else { "stock" },
        seed: Some(seed),
        finished: true,
        checkpoints: [("xjq", 1), ("xjq", 2), ("xjq", 3), ("mvvault", 1)]
            .map(|(p, k)| scbench_support::simple(p, &format!("checkpoint_{k}"), k))
            .into(),
        lane,
        interrupted: None,
    };
    let run = |name: &str, units: &[UnitSpec]| {
        let problems = [("xjq", 3), ("mvvault", 1)];
        f.write_run_over(name, true, &RecordPins::default(), units, &problems)
    };
    let without = || lane_with([None, None, None], None);
    let own = run(
        "own",
        &[
            unit("just-solve", 1, None),
            unit("full-lane", 1, Some(without())),
            unit(
                "roadmap-lane",
                1,
                Some(lane_with(
                    [Some((3, 3, 0)), Some((3, 1, 1)), None],
                    Some((4, 2, 1)),
                )),
            ),
            unit(
                "roadmap-lane",
                2,
                Some(lane_with([Some((5, 5, 0)), None, None], Some((6, 2, 1)))),
            ),
        ],
    );
    let r = report_json(&own, &[]);
    let phases = |name: &str, problem: &str| -> Vec<Value> {
        arm(&r, name)["checkpoints"]
            .as_array()
            .expect("checkpoints")
            .iter()
            .filter(|c| c["problem"] == problem)
            .map(|c| c["phases"].clone())
            .collect()
    };
    for name in ["just-solve", "full-lane"] {
        assert_eq!(phases(name, "xjq"), [Value::Null, Value::Null, Value::Null]);
        assert_eq!(phases(name, "mvvault"), [Value::Null]);
    }
    let rows = phases("roadmap-lane", "xjq");
    let other_problem = phases("roadmap-lane", "mvvault");
    assert_eq!((rows.len(), other_problem.len()), (3, 1));
    for (row, want) in [
        (&rows[0], [vec![3.0, 5.0], vec![3.0, 5.0], vec![0.0, 0.0]]),
        (&rows[1], [vec![3.0], vec![1.0], vec![1.0]]),
        (
            &other_problem[0],
            [vec![4.0, 6.0], vec![2.0, 2.0], vec![1.0, 1.0]],
        ),
    ] {
        for (key, want) in ["total", "landed", "parked"].into_iter().zip(want) {
            assert_eq!(values(&row[key]), want, "{key}: {row}");
        }
    }
    assert_eq!(rows[2], Value::Null);

    let md = |run: &Path| std::fs::read_to_string(run.join("rdm-scbench-report.md")).expect("md");
    let text = md(&own);
    let (_, section) = text
        .split_once("## Phases per checkpoint\n")
        .expect("section");
    let section = section.split("\n## ").next().expect("body");
    for row in [
        "| arm | problem | checkpoint | phases | landed | parked |",
        "| roadmap-lane | xjq | checkpoint_1 | 4 [3, 5] | 4 [3, 5] | 0 [0, 0] |",
        "| roadmap-lane | xjq | checkpoint_2 | 3 | 1 | 1 |",
        "| roadmap-lane | xjq | checkpoint_3 | — | — | — |",
        "| roadmap-lane | mvvault | checkpoint_1 | 5 [4, 6] | 2 [2, 2] | 1 [1, 1] |",
    ] {
        assert!(section.contains(row), "missing {row} in {section}");
    }
    assert!(!section.contains("full-lane"), "{section}");

    let other = run("other", &[unit("full-lane", 1, Some(without()))]);
    ok(&report(&other, &[]));
    assert!(!md(&other).contains("## Phases per checkpoint"));
}

#[test]
fn a_schema_8_report_without_the_incomplete_usage_still_loads_as_a_baseline() {
    let f = Fixture::new();
    let run = known_slopes_run(&f);
    ok(&report(&run, &["--save-baseline", "new"]));
    let mut baseline = json(&std::fs::read_to_string(f.baseline("new")).expect("baseline"));
    for a in baseline["report"]["arms"].as_array_mut().expect("arms") {
        a.as_object_mut()
            .expect("arm")
            .remove("usage_incomplete")
            .expect("saved with the list");
    }
    baseline["report"]["schema"] = json!(8);
    baseline["name"] = json!("old");
    std::fs::write(
        f.baseline("old"),
        serde_json::to_string(&baseline).expect("json"),
    )
    .expect("write");
    ok(&report(&run, &["--baseline", "old"]));
}
