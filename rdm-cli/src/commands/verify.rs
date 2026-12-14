//! `rdm verify` — the CLI surface over the `dispatch.verify` key, resolved
//! for the command's project (env override, then the project's own override,
//! then the plan-repo-wide value).
//!
//! `docs/verify-gate.md` is canonical for the key itself: one project-supplied
//! command, never decomposed or partially run, whose exit code gates a phase.
//! This module adds two ways to reach it from outside the dispatch pipeline:
//! `rdm verify resolve` (what is configured?) and `rdm verify run` (run it in
//! the item's worktree and report the result). Running it is the worktrees
//! extension's (`rdm_ext_worktrees::verify`); this module is its shell: the
//! configured command, the exit codes, and printing.
//!
//! Discovery — inferring a command from CI config, `docs/principles.md` or
//! `CLAUDE.md` when the key is unset — is deliberately **not** implemented
//! here. It stays an agent step in the orchestrator, whose result is written
//! into the plan document rather than into config, so a guess never silently
//! becomes a project's durable verification contract.

use std::path::Path;

use anyhow::Result;
#[cfg(feature = "ext-worktrees")]
use anyhow::{Context, bail};
use rdm_core::config::{Config, GlobalConfig, ResolvedValue};

use crate::OutputFormat;
use crate::VerifyCommand;
use crate::paths;

/// Dispatches an `rdm verify` subcommand.
///
/// # Errors
///
/// Returns an error when the project cannot be resolved, when the configured
/// command is multi-line, or when the configured command cannot be spawned.
///
/// Two other failure cases exit the process directly rather than returning
/// an error, each after emitting a result payload: no command is configured
/// (exit `EXIT_UNRESOLVED`), and `--item` names an item with no worktree
/// (exit `EXIT_ITEM_UNRESOLVED`).
pub fn run(
    command: VerifyCommand,
    root: &Path,
    repo_config: &Config,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
    format: OutputFormat,
) -> Result<()> {
    let configs = Configs {
        merged: repo_config,
        raw_repo: raw_repo_config,
        global: global_config,
    };
    #[cfg(not(feature = "ext-worktrees"))]
    let _ = root;
    match command {
        VerifyCommand::Resolve { project } => resolve(&configs, format, project),
        #[cfg(feature = "ext-worktrees")]
        VerifyCommand::Run { item, project } => run_command(root, &configs, format, item, project),
    }
}

/// The configs `verify` reads: `merged` (repo + global defaults) only for
/// project resolution, `raw_repo`/`global` for the scoped resolver.
struct Configs<'a> {
    merged: &'a Config,
    raw_repo: &'a Config,
    global: &'a GlobalConfig,
}

/// The configured verification command, if any.
///
/// Reads through `rdm_core::config::resolve_verify` — the same
/// project-aware resolver `rdm config get dispatch.verify --raw --project <p>`
/// uses — so the two surfaces can never disagree about what is configured.
/// The source is returned too, so the multi-line refusal can name the fix.
fn configured_command(project: &str, configs: &Configs) -> Result<Option<ResolvedValue<String>>> {
    Ok(rdm_core::config::resolve_verify(
        project,
        configs.raw_repo,
        configs.global,
        |k| std::env::var(k).ok(),
    )?)
}

fn resolve(configs: &Configs, format: OutputFormat, project: Option<String>) -> Result<()> {
    // Resolving the project also keeps an unknown `--project` an error here,
    // matching every other subcommand's behavior.
    let project = paths::resolve_project(project, configs.merged)?;
    let resolved = configured_command(&project, configs)?;
    match format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&rdm_core::json::verify_resolve_to_json(
                resolved.as_ref()
            ))?
        ),
        _ => match &resolved {
            Some(c) => println!("{}", c.value),
            None => println!("unresolved"),
        },
    }
    Ok(())
}

#[cfg(feature = "ext-worktrees")]
fn run_command(
    root: &Path,
    configs: &Configs,
    format: OutputFormat,
    item: Option<String>,
    project: Option<String>,
) -> Result<()> {
    use rdm_ext_worktrees::verify::{
        EXIT_ITEM_UNRESOLVED, EXIT_UNRESOLVED, EXIT_UNRUNNABLE, item_worktree, multi_line_refusal,
        render,
    };

    let json = matches!(format, OutputFormat::Json);
    // `--item` is resolved in this same project, so the command always comes
    // from the project the item lives in.
    let project = paths::resolve_project(project, configs.merged)?;
    let Some(ResolvedValue { value: cmd, source }) = configured_command(&project, configs)? else {
        print!("{}", render(json, false, None, None, None));
        std::process::exit(EXIT_UNRESOLVED);
    };
    if cmd.contains('\n') {
        bail!("{}", multi_line_refusal(source, &project));
    }

    let dir = match item {
        Some(raw) => {
            let resolved = (|| -> std::result::Result<std::path::PathBuf, String> {
                let mut host = crate::extensions::host(configs.global);
                let mut store = super::make_store(root).map_err(|e| format!("{e:#}"))?;
                let mut items =
                    rdm_ext_worktrees::PlanItems::new(rdm_ext_worktrees::TopLevel::new(
                        &mut host,
                        &mut store,
                        rdm_host::CallContext::new(None),
                    ));
                let cwd = std::env::current_dir()
                    .map_err(|e| format!("cannot determine current directory: {e}"))?;
                item_worktree(&mut items, &project, &cwd, root, &raw)
            })();
            match resolved {
                Ok(dir) => dir,
                Err(e) => {
                    // Mirror `main.rs`'s top-level error formatting so the
                    // actionable `rdm worktree add <item>` message a caller
                    // greps stderr for is preserved verbatim.
                    eprintln!("error: {e}");
                    // `resolved: true` because the command IS configured — only
                    // the checkout is unknown. Combined with a null `exit` this
                    // is the same payload shape `EXIT_UNRUNNABLE` produces for a
                    // different reason (a signal-killed command); the exit
                    // *code* (1 vs 3), not the payload, is what disambiguates
                    // "ran and failed to finish" from "never ran at all".
                    print!("{}", render(json, true, Some(&cmd), None, None));
                    std::process::exit(EXIT_ITEM_UNRESOLVED);
                }
            }
        }
        None => std::env::current_dir().context("cannot determine current directory")?,
    };

    let ran = rdm_ext_worktrees::verify::run(&cmd, &dir).with_context(|| {
        format!(
            "failed to run the configured verification command in {}",
            dir.display()
        )
    })?;
    print!(
        "{}",
        render(json, true, Some(&cmd), ran.exit, Some(&ran.tail))
    );
    std::process::exit(ran.exit.unwrap_or(EXIT_UNRUNNABLE));
}
