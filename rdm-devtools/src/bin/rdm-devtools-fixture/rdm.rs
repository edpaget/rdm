//! Fake `rdm` (argv0 `rdm`): records its call, then plays one of two parts.
//!
//! - The coexistence flow: for `agent-config codex --skills … --out <dir>`,
//!   writes one repository skill carrying a plan-review gate line. Real
//!   emission bytes are covered by `codex_distribution.rs`; this fake covers
//!   only the coexistence contract.
//! - The refuter-precision miner's review reads: `review list --on <ref>
//!   --format json …` prints the scenario's `reviewList[<ref>]` (default
//!   `[]`), and `review show <id> --format json …` prints
//!   `reviewShow[<id>]` (exit 1 when the scenario has no such review).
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

/// `review list` / `review show`, or `None` when `args` is neither.
fn review(scenario: &Value, args: &[String]) -> Option<ExitCode> {
    if args.first().map(String::as_str) != Some("review") || flag(args, "--format") != Some("json")
    {
        return None;
    }
    match args.get(1).map(String::as_str) {
        Some("list") => {
            let on = flag(args, "--on")?;
            let reviews = scenario
                .get("reviewList")
                .and_then(|l| l.get(on))
                .cloned()
                .unwrap_or_else(|| json!([]));
            println!("{reviews}");
            Some(ExitCode::SUCCESS)
        }
        Some("show") => {
            let id = args.get(2)?;
            match scenario.get("reviewShow").and_then(|s| s.get(id.as_str())) {
                Some(review) => {
                    println!("{review}");
                    Some(ExitCode::SUCCESS)
                }
                None => {
                    eprintln!("Error: review not found: {id}");
                    Some(ExitCode::from(1))
                }
            }
        }
        _ => None,
    }
}

pub fn run() -> ExitCode {
    let scenario = scenario::load("rdm");
    scenario::record(&scenario, "rdm", json!({}));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = review(&scenario, &args) {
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
