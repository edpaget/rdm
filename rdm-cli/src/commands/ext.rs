//! `rdm ext list|trust|untrust|doctor`: the executable extensions the
//! user's global config trusts, by path.
//!
//! These commands work on a plan repo whose required extensions are unmet —
//! they are how the requirement is met — so `main` dispatches them before
//! that check.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use rdm_core::config::GlobalConfig;
use rdm_host::semver::VersionReq;
use serde_json::{Value, json};

use clap::CommandFactory;

use crate::extensions::{builtin_names, describe_unmet, doctor_host, is_builtin, trust_hint};
use crate::generated::Surface;
use crate::{Cli, ExtCommand, OutputFormat, paths};

/// The reminder printed when an executable is trusted.
const AUTHORITY: &str = "An executable extension runs with your authority: as you, with your \
                         environment, files and credentials, unsandboxed.";

/// Runs `command`. `cli_root` is the `--root`/`RDM_ROOT` value, when given;
/// the plan repo, when one resolves, supplies the required extensions
/// and its `default_format`.
pub fn run(
    command: ExtCommand,
    cli_root: Option<PathBuf>,
    global: &GlobalConfig,
    format: Option<OutputFormat>,
) -> Result<()> {
    let root = plan_root(cli_root, global);
    let repo_config = root
        .as_deref()
        .map(paths::load_repo_config)
        .unwrap_or_default()
        .with_global_defaults(global);
    let format: OutputFormat = paths::resolve_format(format.map(|f| f.to_string()), &repo_config)
        .parse()
        .map_err(|e| anyhow!("{e}"))?;
    match command {
        ExtCommand::List => list(root.as_deref(), global, format),
        ExtCommand::Trust { name, path } => trust(&name, &path, format),
        ExtCommand::Untrust { name } => untrust(&name, format),
        ExtCommand::Doctor => doctor(root.as_deref(), global, format),
    }
}

/// The plan repo root, when one resolves and holds an `rdm.toml`.
fn plan_root(cli_root: Option<PathBuf>, global: &GlobalConfig) -> Option<PathBuf> {
    let root = paths::resolve_root(cli_root, global).ok()?;
    let root = paths::expand_root(root).ok()?;
    root.join("rdm.toml").exists().then_some(root)
}

/// The plan repo's required extensions; a malformed `[extensions]` table is
/// returned as the error, for the caller to report.
fn required(root: Option<&Path>) -> Result<BTreeMap<String, VersionReq>> {
    match root {
        Some(root) => Ok(rdm_core::root::required_extensions(root)?),
        None => Ok(BTreeMap::new()),
    }
}

/// Lists every trusted extension and every extension the plan repo
/// requires, starting none of them.
fn list(root: Option<&Path>, global: &GlobalConfig, format: OutputFormat) -> Result<()> {
    let required = required(root).unwrap_or_else(|err| {
        eprintln!("warning: {err}");
        BTreeMap::new()
    });
    let mut rows: BTreeMap<&str, (Option<&Path>, Option<&VersionReq>)> = BTreeMap::new();
    for (name, path) in global.trusted_extensions() {
        rows.entry(name).or_default().0 = Some(path);
    }
    for (name, range) in &required {
        rows.entry(name).or_default().1 = Some(range);
    }
    if format == OutputFormat::Json {
        let extensions: Vec<Value> = rows
            .iter()
            .map(|(name, (path, range))| {
                json!({
                    "name": name,
                    "path": path.map(|p| p.display().to_string()),
                    "required": range.map(ToString::to_string),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "extensions": extensions }))
                .context("failed to serialize extensions")?
        );
        return Ok(());
    }
    if rows.is_empty() {
        println!("No executable extension is trusted, and this plan repo requires none.");
        return Ok(());
    }
    let width = rows.keys().map(|name| name.len()).max().unwrap_or(0);
    for (name, (path, range)) in &rows {
        let path = path.map_or_else(|| "not trusted".to_string(), |p| p.display().to_string());
        match range {
            Some(range) => println!("{name:<width$}  {path}  (required {range})"),
            None => println!("{name:<width$}  {path}"),
        }
    }
    Ok(())
}

/// Trusts the executable at `path` as `name`, recording its absolute path
/// as given — symlinks are not resolved — in the global config. Starts
/// nothing. Warns, on stderr, when `name` is a built-in's: the built-in
/// wins, so the executable will not be started.
fn trust(name: &str, path: &Path, format: OutputFormat) -> Result<()> {
    let mut global = paths::load_global_config_strict()?;
    let path = std::path::absolute(path)
        .with_context(|| format!("cannot make {} absolute", path.display()))?;
    if !path.is_file() {
        bail!(
            "no executable at {} — pass the path to an existing executable file",
            path.display()
        );
    }
    let replaced = global.trust(name, &path).map_err(|e| anyhow!("{e}"))?;
    paths::save_global_config(&global)?;
    if is_builtin(name) {
        eprintln!(
            "warning: `{name}` is a built-in extension of this rdm, and a built-in wins over a \
             trusted executable — {} will not be started while this rdm compiles `{name}` in",
            path.display()
        );
    }
    if format == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "name": name,
                "path": path.display().to_string(),
                "replaced": replaced.map(|p| p.display().to_string()),
            }))
            .context("failed to serialize the trust entry")?
        );
        return Ok(());
    }
    match replaced {
        Some(old) => println!(
            "Re-trusted {name} at {} (was {})",
            path.display(),
            old.display()
        ),
        None => println!("Trusted {name} at {}", path.display()),
    }
    println!("  {AUTHORITY}");
    println!("  Check that it starts with `rdm ext doctor`.");
    Ok(())
}

/// Stops trusting `name`.
fn untrust(name: &str, format: OutputFormat) -> Result<()> {
    let mut global = paths::load_global_config_strict()?;
    let path = global.untrust(name).map_err(|e| anyhow!("{e}"))?;
    paths::save_global_config(&global)?;
    if format == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "name": name,
                "path": path.display().to_string(),
            }))
            .context("failed to serialize the trust entry")?
        );
        return Ok(());
    }
    println!("Untrusted {name} (was at {})", path.display());
    Ok(())
}

/// Starts every trusted extension — no cached manifest is used — and
/// reports its manifest or why it failed, then the state of each extension
/// the plan repo requires. Fails when anything did.
fn doctor(root: Option<&Path>, global: &GlobalConfig, format: OutputFormat) -> Result<()> {
    let host = doctor_host(global);
    let surface = Surface::new(&host, &Cli::command(), &builtin_names());
    let mut problems = 0;

    let mut extensions = Vec::new();
    let mut lines = Vec::new();
    for (name, path) in global.trusted_extensions() {
        let refusal = host.refusals().iter().find(|r| r.extension == name);
        let manifest = host.extensions().iter().find(|m| m.name == name);
        match (refusal, manifest) {
            (None, Some(manifest)) => {
                let operations: Vec<&str> = manifest
                    .operations
                    .iter()
                    .map(|op| op.name.as_str())
                    .collect();
                lines.push(format!(
                    "{name}  ok  {}  api {}  {}  {}",
                    manifest.version,
                    manifest.api,
                    operations.join(", "),
                    path.display()
                ));
                // What each operation is on the command line. A skip is no
                // problem: the operation stays callable by name.
                let commands: Vec<Value> = surface
                    .commands()
                    .filter(|(op, _)| op.extension == name)
                    .map(|(op, command)| json!({ "op": op.spec.name, "command": command }))
                    .collect();
                let mut skipped = Vec::new();
                for skip in surface.skipped.iter().filter(|skip| skip.extension == name) {
                    lines.push(format!("  {skip}"));
                    skipped.push(json!({ "op": skip.op, "message": skip.to_string() }));
                }
                extensions.push(json!({
                    "name": name,
                    "path": path.display().to_string(),
                    "ok": true,
                    "manifest": manifest,
                    "commands": commands,
                    "skipped": skipped,
                }));
            }
            (refusal, _) => {
                problems += 1;
                let message = refusal.map_or_else(
                    || "it was not registered".to_string(),
                    |refusal| refusal.reason.to_string(),
                );
                lines.push(format!("{name}  failed  {message}  {}", path.display()));
                extensions.push(json!({
                    "name": name,
                    "path": path.display().to_string(),
                    "ok": false,
                    "refusal": refusal.map(|refusal| &refusal.reason),
                    "message": message,
                }));
            }
        }
    }

    let mut requirements = Vec::new();
    let mut hints = Vec::new();
    match required(root) {
        Ok(required) => {
            let unmet = host.unmet_requirements(&required);
            for (name, range) in &required {
                match unmet.iter().find(|unmet| &unmet.name == name) {
                    None => {
                        lines.push(format!("required {name} {range}  ok"));
                        requirements.push(json!({
                            "name": name,
                            "range": range.to_string(),
                            "ok": true,
                        }));
                    }
                    Some(unmet) => {
                        problems += 1;
                        let message = describe_unmet(unmet, global, &host);
                        let hint = trust_hint(unmet, global, &host);
                        lines.push(format!("required {message}"));
                        hints.extend(hint.clone());
                        requirements.push(json!({
                            "name": name,
                            "range": range.to_string(),
                            "ok": false,
                            "message": message,
                            "trust": hint,
                        }));
                    }
                }
            }
        }
        Err(err) => {
            problems += 1;
            lines.push(format!("required: {err}"));
            requirements.push(json!({ "ok": false, "message": err.to_string() }));
        }
    }

    if format == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "extensions": extensions,
                "required": requirements,
            }))
            .context("failed to serialize the report")?
        );
    } else {
        if lines.is_empty() {
            println!("No executable extension is trusted, and this plan repo requires none.");
        }
        for line in &lines {
            println!("{line}");
        }
        if !hints.is_empty() {
            println!("Trust an executable for each unmet requirement:");
            for hint in &hints {
                println!("  {hint}");
            }
        }
    }
    if problems > 0 {
        bail!("rdm ext doctor found {problems} problem(s)");
    }
    Ok(())
}
