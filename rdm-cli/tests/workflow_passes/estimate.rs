//! The phase-estimation pass.
//!
//! Imports the canonical `.claude/workflows/lib/estimate.mjs` for the
//! helpers and `buildEstimatePipeline`, and loads the real
//! `.claude/workflows/rdm-wf-estimate.js` driver for the engine cases. The
//! binary's own `phase list --format json` drives selection, and every
//! returned list/writeback command is executed against the real binary; the
//! claims are about the plan state read back afterwards (the difficulty, the
//! tier rdm-core derives from it, an untouched body, and no commit). Ported
//! from a retired shell harness and a retired Node test of the estimate
//! writeback.

use std::cell::RefCell;
use std::rc::Rc;

use rdm_devtools::workflow::{Host, JsError};
use serde_json::{Value, json};

use crate::generators::Generator;
use crate::plan_fixture::{PlanRepo, Run};
use crate::sandbox::rdm_bin;
use crate::workflow_support::{Agent, Failure, Lib, Module, Reply, run_driver, run_real, strings};

const LIB: &str = ".claude/workflows/lib/estimate.mjs";
const ENGINE: &str = ".claude/workflows/rdm-wf-estimate.js";
const PROJECT: &str = "est-verify";
const ROADMAP: &str = "rm-est";

const GEN: Generator = Generator {
    script: "scripts/gen-workflow-estimate.sh",
    lib: LIB,
    engine: ENGINE,
    template: "rdm-ext-agent-config/src/templates/workflows/rdm-wf-estimate.js",
    plugin: "plugins/rdm/workflows/rdm-wf-estimate.js",
    begin: ">>> estimate-core:begin",
};

/// The rater's profile in the cases below. It is no host's default for the
/// step, so a call that carries it got it from the args.
const RATER_MODEL: &str = "rater-model";
const RATER_EFFORT: &str = "xhigh";

/// `args` with the rater's profile, which every run requires.
fn profiled(mut args: Value) -> Value {
    args["model"] = json!(RATER_MODEL);
    args["effort"] = json!(RATER_EFFORT);
    args
}

fn rejects(r: &Result<Value, JsError>, needle: &str) -> bool {
    r.as_ref().is_err_and(|e| e.message.contains(needle))
}

/// Roadmap `rm-est` with phases a/b/c (bodies `ORIGINAL BODY <X>`); the phase
/// numbered `estimated` is pre-estimated `hard`.
fn seeded(default_project: Option<&str>, estimated: &str) -> Result<PlanRepo, Failure> {
    let repo = match default_project {
        Some(p) => PlanRepo::init(p)?,
        None => PlanRepo::with_decoy(&[PROJECT])?,
    };
    let phase = |slug: &'static str, n: &'static str, body: &'static str| {
        vec![
            "phase",
            "create",
            slug,
            "--title",
            slug,
            "--number",
            n,
            "--body",
            body,
            "--no-edit",
            "--roadmap",
            ROADMAP,
            "--project",
            PROJECT,
        ]
    };
    repo.seed(&[
        &[
            "roadmap",
            "create",
            ROADMAP,
            "--title",
            "Estimate RM",
            "--body",
            "seed",
            "--no-edit",
            "--project",
            PROJECT,
        ],
        &phase("a", "1", "ORIGINAL BODY A"),
        &phase("b", "2", "ORIGINAL BODY B"),
        &phase("c", "3", "ORIGINAL BODY C"),
        &[
            "phase",
            "update",
            estimated,
            "--difficulty",
            "hard",
            "--no-edit",
            "--roadmap",
            ROADMAP,
            "--project",
            PROJECT,
        ],
    ])?;
    Ok(repo)
}

fn phase_list(repo: &PlanRepo) -> Result<Value, Failure> {
    repo.json(&[
        "phase",
        "list",
        "--roadmap",
        ROADMAP,
        "--project",
        PROJECT,
        "--format",
        "json",
    ])
}

fn show(repo: &PlanRepo, stem: &str) -> Result<Value, Failure> {
    repo.phase(PROJECT, ROADMAP, stem)
}

// --- Pure helpers ------------------------------------------------------------------

#[test]
fn parse_estimate_args() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        for args in [
            json!({}),
            json!({ "roadmap": "" }),
            json!("not json"),
            json!("null"),
        ] {
            let r = m.try_call("parseEstimateArgs", vec![args.clone()])?;
            check!(rejects(&r, "roadmap slug is required"), "{args}: {r:?}");
        }
        check_eq!(
            m.call(
                "parseEstimateArgs",
                vec![profiled(json!({ "roadmap": "rm", "rdmBin": "rdm" }))]
            )?,
            json!({ "roadmap": "rm", "phase": null, "rdmBin": "rdm", "project": "",
                    "model": RATER_MODEL, "effort": RATER_EFFORT }),
            "defaults: no narrowing, no project flag"
        );
        for (phase, want) in [(json!(3), 3), (json!("2"), 2)] {
            check_eq!(
                m.call(
                    "parseEstimateArgs",
                    vec![profiled(
                        json!({ "roadmap": "rm", "phase": phase, "rdmBin": "rdm" })
                    )]
                )?["phase"],
                json!(want),
                "phase {phase}"
            );
        }
        for bad in [0, -1] {
            let r = m.try_call(
                "parseEstimateArgs",
                vec![json!({ "roadmap": "rm", "phase": bad, "rdmBin": "rdm" })],
            )?;
            check!(rejects(&r, "positive integer"), "phase {bad}: {r:?}");
        }
        check_eq!(
            m.call(
                "parseEstimateArgs",
                vec![json!(
                    profiled(json!({ "roadmap": "rm", "rdmBin": "rdm" })).to_string()
                )]
            )?["roadmap"],
            json!("rm"),
            "a stringified payload is coerced"
        );
        Ok(())
    });
}

#[test]
fn parse_requires_the_rater_profile() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let refusal = |m: &mut Module, args: Value| -> Result<String, Failure> {
            match m.try_call("parseEstimateArgs", vec![args.clone()])? {
                Ok(v) => Err(Failure::Check(format!("{args} was accepted: {v}"))),
                Err(e) => Ok(e.message),
            }
        };
        let base = json!({ "roadmap": "rm", "rdmBin": "/opt/x/rdm" });
        for (field, other) in [("model", "effort"), ("effort", "model")] {
            let mut unset = profiled(base.clone());
            unset.as_object_mut().unwrap().remove(field);
            let mut cases = vec![unset];
            for bad in [json!(null), json!(""), json!("  "), json!(7)] {
                let mut args = profiled(base.clone());
                args[field] = bad;
                cases.push(args);
            }
            for args in cases {
                for args in [args.clone(), json!(args.to_string())] {
                    let msg = refusal(&mut m, args.clone())?;
                    check!(
                        msg.contains(&format!("`{field}`")) && !msg.contains(&format!("`{other}`")),
                        "{args}: names {field} alone: {msg}"
                    );
                    check!(
                        msg.contains("/opt/x/rdm model resolve estimate --format json"),
                        "{args}: names the command that yields it: {msg}"
                    );
                }
            }
        }
        let msg = refusal(&mut m, base.clone())?;
        check!(
            msg.contains("`model`") && msg.contains("`effort`"),
            "both are named when both are absent: {msg}"
        );

        let mut args = profiled(base.clone());
        args["effort"] = json!("minimal");
        let msg = refusal(&mut m, args)?;
        check!(
            msg.contains("minimal") && msg.contains("low, medium, high, xhigh, max"),
            "an unknown effort is refused with the valid ones: {msg}"
        );

        for effort in ["low", "medium", "high", "xhigh", "max"] {
            let mut args = base.clone();
            args["model"] = json!(" acp/claude/opus ");
            args["effort"] = json!(format!(" {effort} "));
            let parsed = m.call("parseEstimateArgs", vec![args])?;
            check_eq!(parsed["model"], json!("acp/claude/opus"), "{effort}: model");
            check_eq!(parsed["effort"], json!(effort), "effort");
        }

        // The earlier refusals still come first.
        for (args, needle) in [
            (json!({}), "roadmap slug is required"),
            (json!({ "roadmap": "rm", "phase": 0 }), "positive integer"),
            (json!({ "roadmap": "rm", "rdmBin": 42 }), "rdmBin"),
            (
                json!({ "roadmap": "rm", "project": "a b" }),
                "plain project name",
            ),
        ] {
            let msg = refusal(&mut m, args.clone())?;
            check!(msg.contains(needle), "{args}: {msg}");
        }
        Ok(())
    });
}

#[test]
fn select_unestimated() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        check_eq!(
            m.call(
                "selectUnestimated",
                vec![json!([{ "stem": "a" }, { "stem": "b", "difficulty": "hard" }, { "stem": "c", "model": "small" },
                            { "stem": "d", "difficulty": "easy", "model": "small" }])]
            )?,
            json!(["a"]),
            "only a phase with neither difficulty nor model"
        );
        check_eq!(
            m.call("selectUnestimated", vec![json!([])])?,
            json!([]),
            "empty"
        );
        check_eq!(
            m.call("selectUnestimated", vec![Value::Null])?,
            json!([]),
            "non-array"
        );
        Ok(())
    });
}

#[test]
fn summary_text() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let summary = json!({ "roadmap": "rm", "skipped": ["phase-3-c"], "estimated": [
            { "stem": "phase-1-a", "difficulty": "easy", "justification": "small" },
            { "stem": "phase-2-b", "difficulty": "hard", "justification": "big" }] });
        let text = m.call("buildEstimateSummaryText", vec![summary])?;
        let text = text.as_str().unwrap_or_default();
        for part in [
            "roadmap/rm",
            "phase-1-a: easy — small",
            "phase-2-b: hard — big",
            "(1): phase-3-c",
        ] {
            check!(text.contains(part), "the summary renders {part:?}: {text}");
        }
        let empty = json!({ "roadmap": "rm", "estimated": [], "skipped": [] });
        check_eq!(
            m.call("buildEstimateSummaryText", vec![empty.clone()])?,
            m.call("buildEstimateSummaryText", vec![empty])?,
            "deterministic"
        );
        Ok(())
    });
}

#[test]
fn estimator_prompt_embeds_phase_body() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let body = "SENTINEL phase body 3e9a: rewrite the parser";
        let p = m.call("buildEstimatorPrompt", vec![json!(body)])?;
        check!(
            p.as_str().is_some_and(|p| p.contains(body)),
            "the injected body reaches the rater"
        );
        Ok(())
    });
}

#[test]
fn rdm_bin_resolution_and_refusals() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        for absent in [
            Host::undefined(),
            Value::Null,
            json!(""),
            json!("   "),
            json!("\t"),
        ] {
            check_eq!(
                m.call("resolveRdmBin", vec![absent.clone()])?,
                json!("rdm"),
                "{absent} defaults"
            );
            check_eq!(
                m.call(
                    "parseEstimateArgs",
                    vec![profiled(json!({ "roadmap": "rm", "rdmBin": absent }))]
                )?["rdmBin"],
                json!("rdm"),
                "{absent} defaults through parse"
            );
        }
        check_eq!(
            m.call(
                "parseEstimateArgs",
                vec![profiled(json!({ "roadmap": "rm" }))]
            )?["rdmBin"],
            json!("rdm"),
            "a missing key defaults"
        );
        check_eq!(
            m.call(
                "parseEstimateArgs",
                vec![json!(profiled(json!({ "roadmap": "rm" })).to_string())]
            )?["rdmBin"],
            json!("rdm"),
            "and through a stringified payload"
        );
        for bad in [json!(42), json!({}), json!([]), json!(true)] {
            let r = m.try_call(
                "parseEstimateArgs",
                vec![json!({ "roadmap": "rm", "rdmBin": bad })],
            )?;
            check!(
                rejects(&r, "rdmBin"),
                "a non-string rdmBin {bad} is refused: {r:?}"
            );
        }
        for args in [json!({}), json!({ "rdmBin": "rdm" })] {
            let r = m.try_call("parseEstimateArgs", vec![args.clone()])?;
            check!(
                rejects(&r, "roadmap slug is required"),
                "the roadmap is checked first: {args}"
            );
        }
        let r = m.try_call(
            "parseEstimateArgs",
            vec![json!({ "roadmap": "rm", "rdmBin": 42 })],
        )?;
        let msg = r.err().map(|e| e.message).unwrap_or_default();
        check!(
            msg.contains("rdmBin must be a string")
                && msg.contains("\"rdm\"")
                && msg.contains("PATH"),
            "the refusal names the requirement, the sentinel and the default: {msg}"
        );
        for (v, want) in [("rdm", "rdm"), ("/opt/x/rdm", "/opt/x/rdm")] {
            check_eq!(
                m.call(
                    "parseEstimateArgs",
                    vec![profiled(json!({ "roadmap": "rm", "rdmBin": v }))]
                )?["rdmBin"],
                json!(want),
                "{v} is kept verbatim"
            );
        }
        check_eq!(
            m.call("resolveRdmBin", vec![json!("rdm ")])?,
            json!("rdm "),
            "a present value is verbatim, not the default branch"
        );
        Ok(())
    });
}

#[test]
fn project_arg_validation() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        check_eq!(
            m.call(
                "parseEstimateArgs",
                vec![profiled(json!({ "roadmap": "rm", "rdmBin": "rdm" }))]
            )?["project"],
            json!(""),
            "absent means no flag"
        );
        for falsy in [
            Host::undefined(),
            Value::Null,
            json!(""),
            json!(0),
            json!(false),
        ] {
            let p = m.call("parseProjectArg", vec![falsy.clone()])?;
            check_eq!(p, json!(""), "{falsy} means no project");
            check_eq!(
                m.call("projectFlag", vec![json!({ "project": p })])?,
                json!(""),
                "and no flag"
            );
        }
        for cfg in [json!({}), Value::Null] {
            check_eq!(
                m.call("projectFlag", vec![cfg.clone()])?,
                json!(""),
                "{cfg}: no flag"
            );
        }
        check_eq!(
            m.call("projectFlag", vec![json!({ "project": "demo" })])?,
            json!(" --project demo"),
            "a configured project"
        );
        for hostile in [
            json!("a b"),
            json!("a;rm -rf /"),
            json!("$(x)"),
            json!("`x`"),
            json!("a\nb"),
            json!("a|b"),
            json!(7),
            json!({}),
        ] {
            let r = m.try_call("parseProjectArg", vec![hostile.clone()])?;
            check!(
                rejects(&r, "project must be a plain project name"),
                "{hostile}: {r:?}"
            );
        }
        check_eq!(
            m.call(
                "parseEstimateArgs",
                vec![profiled(
                    json!({ "roadmap": "rm", "rdmBin": "rdm", "project": "rdm-atlas.v2_x" })
                )]
            )?["project"],
            json!("rdm-atlas.v2_x"),
            "a plain name survives"
        );
        Ok(())
    });
}

// --- Executed commands -------------------------------------------------------------

#[test]
fn list_command_executes() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let repo = seeded(None, "phase-3-c")?;
        let cmd = m.call(
            "estimateListCommand",
            vec![
                json!(ROADMAP),
                json!({ "rdmBin": rdm_bin(), "project": PROJECT }),
            ],
        )?;
        let out = repo.run_ok(&Run::bare(), cmd.as_str().unwrap_or_default())?;
        let listed: Value =
            serde_json::from_str(&out).map_err(|e| Failure::Check(format!("{e}: {out}")))?;
        check_eq!(
            listed,
            phase_list(&repo)?,
            "the returned command lists the roadmap's phases"
        );
        check_eq!(listed.as_array().map(Vec::len), Some(3), "all three");

        let home = seeded(Some(PROJECT), "phase-3-c")?;
        let plain = m.call("estimateListCommand", vec![json!(ROADMAP), json!({})])?;
        let plain = plain.as_str().unwrap_or_default();
        check!(
            !home.run(&Run::bare(), plain)?.status.success(),
            "a plain `rdm` needs one on PATH"
        );
        let out = home.run_ok(&Run::bare().path_prepend(&home.rdm_on_path()?), plain)?;
        let listed: Value =
            serde_json::from_str(&out).map_err(|e| Failure::Check(format!("{e}: {out}")))?;
        check_eq!(
            listed,
            phase_list(&home)?,
            "and lists the default project's roadmap"
        );
        Ok(())
    });
}

#[test]
fn real_phase_list_selects_unestimated() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let repo = seeded(None, "phase-2-b")?;
        let mut picked = strings(&m.call("selectUnestimated", vec![phase_list(&repo)?])?);
        picked.sort();
        check_eq!(
            picked,
            vec!["a".to_owned(), "c".to_owned()],
            "the real JSON omits difficulty/model on an unestimated phase"
        );
        Ok(())
    });
}

/// One pass of `buildEstimatePipeline` over the binary's real phase list;
/// the rater returns `ratings[stem]`. Returns the summary and every stem list
/// the rater was handed.
fn pass(m: &mut Module, repo: &PlanRepo, ratings: Value) -> Result<(Value, Vec<Value>), Failure> {
    let rated = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&rated);
    let agent = Agent::scripted(|_| Reply::Throw("no agent may run".into()));
    let mut deps = agent.install(&mut m.host);
    deps["parallelRate"] = m.host.register_fn(move |a| {
        let stems = a.first().cloned().unwrap_or(Value::Null);
        seen.borrow_mut().push(stems.clone());
        Ok(json!(strings(&stems)
            .into_iter()
            .map(|s| json!({ "stem": s, "difficulty": ratings[&s],
                             "justification": format!("touches `{s}` — costs $HOME and a \"quoted\" clause") }))
            .collect::<Vec<_>>()))
    });
    let run = m.call("buildEstimatePipeline", vec![deps])?;
    let summary = m
        .try_invoke(
            &run,
            vec![json!({ "roadmap": ROADMAP, "project": PROJECT, "rdmBin": rdm_bin(), "phaseList": phase_list(repo)? })],
        )?
        .map_err(Failure::Js)?;
    let rated = rated.borrow().clone();
    Ok((summary, rated))
}

fn run_writebacks(repo: &PlanRepo, summary: &Value) -> Result<(), Failure> {
    for e in summary["estimated"].as_array().into_iter().flatten() {
        check_eq!(
            e["writebackCommands"].as_array().map(Vec::len),
            Some(1),
            "{}: one command per phase",
            e["stem"]
        );
        repo.run_ok(
            &Run::bare(),
            e["writebackScript"].as_str().unwrap_or_default(),
        )?;
    }
    Ok(())
}

fn ratings() -> Value {
    json!({ "a": "easy", "b": "moderate" })
}

#[test]
fn writeback_sets_difficulty_and_core_tier() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let repo = seeded(None, "phase-3-c")?;
        let head = repo.head();
        let (summary, rated) = pass(&mut m, &repo, ratings())?;
        check_eq!(
            rated,
            vec![json!(["a", "b"])],
            "exactly the unestimated phases are rated, once"
        );
        check_eq!(
            summary["estimated"]
                .as_array()
                .map(|a| a.iter().map(|e| e["stem"].clone()).collect::<Vec<_>>()),
            Some(vec![json!("a"), json!("b")]),
            "both come back with a writeback"
        );
        check_eq!(
            summary["skipped"],
            json!(["c"]),
            "the estimated phase is never rated"
        );
        run_writebacks(&repo, &summary)?;
        for (stem, difficulty, model, body) in [
            ("a", "easy", "small", "ORIGINAL BODY A"),
            ("b", "moderate", "medium", "ORIGINAL BODY B"),
        ] {
            let p = show(&repo, stem)?;
            check_eq!(
                p["difficulty"],
                json!(difficulty),
                "{stem}: the rating was persisted"
            );
            check_eq!(
                p["model"],
                json!(model),
                "{stem}: rdm-core derived the tier from the difficulty"
            );
            check!(
                p["body"].as_str().is_some_and(|b| b.trim() == body),
                "{stem}: the body is untouched: {}",
                p["body"]
            );
        }
        check_eq!(repo.head(), head, "the writeback commits nothing");
        Ok(())
    });
}

#[test]
fn estimated_phase_left_untouched() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let repo = seeded(None, "phase-3-c")?;
        let before = show(&repo, "phase-3-c")?;
        check_eq!(before["difficulty"], json!("hard"), "seeded hard");
        check_eq!(before["model"], json!("large"), "with its core tier");
        let (summary, _) = pass(&mut m, &repo, ratings())?;
        run_writebacks(&repo, &summary)?;
        check_eq!(
            show(&repo, "phase-3-c")?,
            before,
            "the pre-estimated phase is exactly as it was"
        );
        Ok(())
    });
}

#[test]
fn second_pass_idempotent() {
    run_real(|lib| {
        let mut m = Module::open(lib, LIB)?;
        let repo = seeded(None, "phase-3-c")?;
        let (first, _) = pass(&mut m, &repo, ratings())?;
        run_writebacks(&repo, &first)?;
        let (second, rated) = pass(&mut m, &repo, ratings())?;
        check!(
            rated.is_empty(),
            "nothing to rate means no fan-out: {rated:?}"
        );
        check_eq!(second["estimated"], json!([]), "no writeback on a re-run");
        check_eq!(
            second["skipped"],
            json!(["a", "b", "c"]),
            "every phase now reads back as estimated"
        );
        Ok(())
    });
}

// --- The engine --------------------------------------------------------------------

fn rater() -> Agent {
    Agent::scripted(|call| match call.label.strip_prefix("estimate:rate:") {
        Some(stem) => {
            Reply::Value(json!({ "stem": stem, "difficulty": "moderate", "justification": "j" }))
        }
        None => Reply::Throw(format!("unexpected agent {}", call.label)),
    })
}

/// The caller's side: run the engine without `phaseList`, execute the list
/// command it names, and return the parsed list.
fn listed_by_engine(lib: &Lib, repo: &PlanRepo, args: &Value, run: &Run) -> Result<Value, Failure> {
    let agent = rater();
    let r = run_driver(lib, ENGINE, args.clone(), &agent)?.map_err(Failure::Js)?;
    check_eq!(r["fetchError"], json!(true), "no phase list, no run: {r}");
    check!(agent.calls().is_empty(), "no agent without the list");
    let out = repo.run_ok(run, r["listCommand"].as_str().unwrap_or_default())?;
    serde_json::from_str(&out).map_err(|e| Failure::Check(format!("{e}: {out}")))
}

fn engine_args() -> Value {
    profiled(json!({ "roadmap": ROADMAP, "rdmBin": rdm_bin(), "project": PROJECT }))
}

fn with_list(args: &Value, list: Value) -> Value {
    let mut a = args.clone();
    a["phaseList"] = list;
    a
}

#[test]
fn engine_commands_use_injected_axes() {
    run_real(|lib| {
        let repo = seeded(None, "phase-3-c")?;
        let args = engine_args();
        let list = listed_by_engine(lib, &repo, &args, &Run::bare())?;
        let agent = rater();
        let r = run_driver(lib, ENGINE, with_list(&args, list), &agent)?.map_err(Failure::Js)?;
        let rated: Vec<String> = agent.labels();
        check_eq!(
            rated,
            vec!["estimate:rate:a".to_owned(), "estimate:rate:b".to_owned()],
            "one rater per unestimated phase"
        );
        for c in agent.calls() {
            let stem = c.label.trim_start_matches("estimate:rate:");
            check!(
                c.prompt.contains(rdm_bin()) && c.prompt.contains(stem),
                "{}: the rater is told how to read its phase with the injected binary",
                c.label
            );
        }
        run_writebacks(&repo, &r)?;
        for stem in ["a", "b"] {
            check_eq!(
                show(&repo, stem)?["difficulty"],
                json!("moderate"),
                "{stem}: the executed writeback reached the target project"
            );
        }
        Ok(())
    });
}

#[test]
fn engine_rates_every_phase_on_the_supplied_profile() {
    run_real(|lib| {
        let repo = seeded(None, "phase-3-c")?;
        let args = with_list(&engine_args(), phase_list(&repo)?);
        let mut narrowed = args.clone();
        narrowed["phase"] = json!(2);
        for (args, labels, deferred) in [
            (args, vec!["estimate:rate:a", "estimate:rate:b"], json!([])),
            (narrowed, vec!["estimate:rate:b"], json!(["a"])),
        ] {
            let agent = rater();
            let r = run_driver(lib, ENGINE, args, &agent)?.map_err(Failure::Js)?;
            check_eq!(agent.labels(), labels, "the phases rated");
            check_eq!(r["deferred"], deferred, "the phases left for a later run");
            for c in agent.calls() {
                check_eq!(c.opts["model"], json!(RATER_MODEL), "{}: model", c.label);
                check_eq!(c.opts["effort"], json!(RATER_EFFORT), "{}: effort", c.label);
            }
        }

        // With nothing to rate, no agent runs.
        let estimated = json!([{ "stem": "a", "number": 1, "difficulty": "easy" }]);
        let agent = rater();
        let r = run_driver(lib, ENGINE, with_list(&engine_args(), estimated), &agent)?
            .map_err(Failure::Js)?;
        check!(
            agent.calls().is_empty(),
            "an agent ran with nothing to rate"
        );
        check_eq!(r["estimated"], json!([]), "nothing rated");
        check_eq!(r["skipped"], json!(["a"]), "already estimated");
        Ok(())
    });
}

#[test]
fn engine_refuses_half_a_profile_before_any_agent() {
    run_real(|lib| {
        let list = json!([{ "stem": "a", "number": 1 }]);
        for field in ["model", "effort"] {
            let mut args = with_list(&engine_args(), list.clone());
            args.as_object_mut().unwrap().remove(field);
            let agent = rater();
            let r = run_driver(lib, ENGINE, args, &agent)?;
            check!(rejects(&r, &format!("`{field}`")), "no {field}: {r:?}");
            check!(agent.calls().is_empty(), "no {field}: an agent ran");
        }
        Ok(())
    });
}

#[test]
fn engine_output_deterministic() {
    run_real(|lib| {
        let repo = seeded(None, "phase-3-c")?;
        let args = with_list(&engine_args(), phase_list(&repo)?);
        let a_agent = rater();
        let a = run_driver(lib, ENGINE, args.clone(), &a_agent)?.map_err(Failure::Js)?;
        let b_agent = rater();
        let b = run_driver(lib, ENGINE, args, &b_agent)?.map_err(Failure::Js)?;
        check_eq!(a, b, "identical inputs, identical result");
        let prompts = |ag: &Agent| ag.calls().into_iter().map(|c| c.prompt).collect::<Vec<_>>();
        check_eq!(
            prompts(&a_agent),
            prompts(&b_agent),
            "and identical prompts"
        );
        Ok(())
    });
}

#[test]
fn engine_without_rdm_bin_uses_plain_rdm() {
    run_real(|lib| {
        // The default project is the target project; no axes are passed.
        let repo = seeded(Some(PROJECT), "phase-3-c")?;
        let shim = Run::bare().path_prepend(&repo.rdm_on_path()?);
        let args = profiled(json!({ "roadmap": ROADMAP }));
        let list = listed_by_engine(lib, &repo, &args, &shim)?;
        let agent = rater();
        let r = run_driver(lib, ENGINE, with_list(&args, list), &agent)?.map_err(Failure::Js)?;
        check!(!agent.calls().is_empty(), "the run dispatched raters");
        let first = r["estimated"][0]["writebackScript"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        check!(
            !repo.run(&Run::bare(), &first)?.status.success(),
            "without `rdm` on PATH the returned writeback cannot run"
        );
        run_writebacks_with(&repo, &r, &shim)?;
        check_eq!(
            show(&repo, "phase-1-a")?["difficulty"],
            json!("moderate"),
            "it ran through PATH"
        );
        Ok(())
    });
}

fn run_writebacks_with(repo: &PlanRepo, summary: &Value, run: &Run) -> Result<(), Failure> {
    for e in summary["estimated"].as_array().into_iter().flatten() {
        repo.run_ok(run, e["writebackScript"].as_str().unwrap_or_default())?;
    }
    Ok(())
}

#[test]
fn generator_in_sync() {
    GEN.in_sync();
}

#[test]
fn generator_drift_detected_then_healed() {
    GEN.drift_detected_then_healed();
}
