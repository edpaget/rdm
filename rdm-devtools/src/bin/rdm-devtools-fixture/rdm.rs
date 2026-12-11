//! Fake `rdm` (argv0 `rdm`): records its call, then plays one of two parts.
//!
//! - The coexistence flow: for `agent-config codex --skills … --out <dir>`,
//!   writes one repository skill carrying a plan-review gate line. Real
//!   emission bytes are covered by `codex_distribution.rs`; this fake covers
//!   only the coexistence contract.
//! - The refuter-precision miner's reads, answered from the scenario's
//!   `projects[<p>]` for the call's `--project <p>` (an unknown project
//!   exits 1 with `project not found`):
//!   - `review list --on <ref> --format json` prints `reviewList[<ref>]`
//!     (default `[]`);
//!   - `review show <id> --format json` prints `reviewShow[<id>]` (exit 1
//!     when absent);
//!   - `<plan|roadmap|task> show <slug> --at <c> --format json` and
//!     `phase show <stem> --roadmap <r> --at <c> --format json` print
//!     `documents["<ref>@<c>"]` (exit 1 when absent).
//!
//! - The refuter replay's preset arms: `model resolve review-verify --format
//!   json --preset <P>` (or `--no-preset`) prints `modelResolve[<P>]`
//!   (`modelResolve["none"]` for `--no-preset`; exit 1 when absent).
//!
//! Anything else is an unsupported invocation (exit 2).

use std::process::ExitCode;

use serde_json::{Value, json};

use crate::scenario;

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn print_or_missing(value: Option<&Value>, what: &str) -> ExitCode {
    match value {
        Some(v) => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("Error: {what} not found");
            ExitCode::from(1)
        }
    }
}

/// The document ref a `show … --at` call names, when `args` is one.
fn document_ref(args: &[String]) -> Option<String> {
    let kind = args.first()?.as_str();
    if args.get(1).map(String::as_str) != Some("show") {
        return None;
    }
    let name = args.get(2)?;
    match kind {
        "plan" | "roadmap" | "task" => Some(format!("{kind}/{name}")),
        "phase" => Some(format!("phase/{}/{name}", flag(args, "--roadmap")?)),
        _ => None,
    }
}

/// The miner's reads, or `None` when `args` is none of them.
fn miner_read(scenario: &Value, args: &[String]) -> Option<ExitCode> {
    if flag(args, "--format") != Some("json") {
        return None;
    }
    let is_review = args.first().map(String::as_str) == Some("review");
    let doc = if is_review {
        None
    } else {
        Some(document_ref(args).zip(flag(args, "--at"))?)
    };
    let project_name = flag(args, "--project")?;
    let Some(project) = scenario.get("projects").and_then(|p| p.get(project_name)) else {
        eprintln!("Error: project not found: {project_name}");
        return Some(ExitCode::from(1));
    };
    if let Some((doc_ref, at)) = doc {
        let key = format!("{doc_ref}@{at}");
        return Some(print_or_missing(
            project.get("documents").and_then(|d| d.get(&key)),
            &format!("document {key}"),
        ));
    }
    match args.get(1).map(String::as_str) {
        Some("list") => {
            let on = flag(args, "--on")?;
            let reviews = project
                .get("reviewList")
                .and_then(|l| l.get(on))
                .cloned()
                .unwrap_or_else(|| json!([]));
            println!("{reviews}");
            Some(ExitCode::SUCCESS)
        }
        Some("show") => {
            let id = args.get(2)?;
            Some(print_or_missing(
                project.get("reviewShow").and_then(|s| s.get(id.as_str())),
                &format!("review {id}"),
            ))
        }
        _ => None,
    }
}

/// `model resolve <step> --format json (--preset P | --no-preset)`, or
/// `None` when `args` is not one.
fn model_resolve(scenario: &Value, args: &[String]) -> Option<ExitCode> {
    if args.first().map(String::as_str) != Some("model")
        || args.get(1).map(String::as_str) != Some("resolve")
    {
        return None;
    }
    let preset = if args.iter().any(|a| a == "--no-preset") {
        "none"
    } else {
        flag(args, "--preset")?
    };
    Some(print_or_missing(
        scenario.get("modelResolve").and_then(|m| m.get(preset)),
        &format!("preset {preset}"),
    ))
}

pub fn run() -> ExitCode {
    let scenario = scenario::load("rdm");
    scenario::record(&scenario, "rdm", json!({}));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = model_resolve(&scenario, &args) {
        return code;
    }
    if let Some(code) = miner_read(&scenario, &args) {
        return code;
    }
    let is_emit = args.first().map(String::as_str) == Some("agent-config")
        && args.get(1).map(String::as_str) == Some("codex")
        && args.iter().any(|a| a == "--skills");
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1));
    let (true, Some(out)) = (is_emit, out) else {
        eprintln!("fake rdm: unsupported invocation {args:?}");
        return ExitCode::from(2);
    };
    let skill = std::path::Path::new(out).join(".agents/skills/rdm-roadmap/SKILL.md");
    let body = "---\nname: rdm-roadmap\ndescription: Create an rdm roadmap (repository copy).\n---\n\nHand every item you create to an independent plan review before implementation.\n";
    let written = skill
        .parent()
        .map(std::fs::create_dir_all)
        .transpose()
        .and_then(|_| std::fs::write(&skill, body));
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fake rdm: {e}");
            ExitCode::from(3)
        }
    }
}
