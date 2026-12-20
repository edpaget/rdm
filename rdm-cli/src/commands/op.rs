//! `rdm op list` / `rdm op call`: the hidden entry point to the operations
//! rdm's extensions register — the compiled-in ones and the executable
//! extensions the user trusts.

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use rdm_core::config::GlobalConfig;
use rdm_host::{CallContext, CallOutcome, ExtensionHost, Ports, Warning};
use rdm_kernel::VersionedStore;
use serde_json::{Value, json};

use crate::{OpCommand, OutputFormat};

pub fn run(command: OpCommand, repo: &crate::paths::OpenRepo, global: &GlobalConfig) -> Result<()> {
    let mut host = crate::extensions::host(global);
    match command {
        OpCommand::List => list(&host, repo.format),
        OpCommand::Call {
            name,
            input,
            context,
        } => {
            let context = call_context(&context)?;
            let context = with_remotes(context, &repo.raw_config, &repo.config)?;
            call(&mut host, &repo.root, &name, &input, &context, repo.format)
        }
    }
}

/// Prints every registered operation; refusals go to stderr, or into the
/// JSON document as `refused`.
fn list(host: &ExtensionHost<'_>, format: OutputFormat) -> Result<()> {
    if format == OutputFormat::Json {
        let operations = host
            .operations()
            .into_iter()
            .map(|(extension, spec)| {
                let mut entry = serde_json::to_value(spec)?;
                entry["extension"] = json!(extension);
                Ok(entry)
            })
            .collect::<Result<Vec<Value>, serde_json::Error>>()
            .context("failed to serialize operations")?;
        let refused = host
            .refusals()
            .iter()
            .map(|refusal| {
                let mut entry = serde_json::to_value(refusal)?;
                entry["message"] = json!(refusal.to_string());
                Ok(entry)
            })
            .collect::<Result<Vec<Value>, serde_json::Error>>()
            .context("failed to serialize refusals")?;
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "operations": operations,
                "refused": refused,
            }))
            .context("failed to serialize operations")?
        );
        return Ok(());
    }
    let rows: Vec<(&str, &str, &str, &str)> = host
        .operations()
        .into_iter()
        .map(|(extension, spec)| {
            let access = if spec.mutates { "mutates" } else { "read-only" };
            (spec.name.as_str(), extension, access, spec.summary.as_str())
        })
        .collect();
    let width =
        |column: fn(&(&str, &str, &str, &str)) -> usize| rows.iter().map(column).max().unwrap_or(0);
    let (name_width, extension_width, access_width) = (
        width(|r| r.0.len()),
        width(|r| r.1.len()),
        width(|r| r.2.len()),
    );
    for (name, extension, access, summary) in &rows {
        println!(
            "{name:<name_width$}  {extension:<extension_width$}  {access:<access_width$}  {summary}"
        );
    }
    for refusal in host.refusals() {
        eprintln!("warning: {refusal}");
    }
    Ok(())
}

/// The call context: the resolved author as the actor, plus each
/// `--context KEY=VALUE` entry, VALUE parsed as JSON when it parses.
pub(crate) fn call_context(entries: &[String]) -> Result<CallContext> {
    let mut context = CallContext::new(crate::paths::resolve_review_author(None).ok());
    for entry in entries {
        let (key, value) = entry
            .split_once('=')
            .ok_or_else(|| anyhow!("--context `{entry}` is not KEY=VALUE"))?;
        let value =
            serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_string()));
        context = context
            .with_entry(key, value)
            .map_err(|err| anyhow!("--context `{entry}`: {err}"))?;
    }
    Ok(context)
}

/// `context` with the two remotes the host's plan-repo operations read, as
/// the plan repo's config names them, each only when it does and the
/// context does not already set it: `repo.status-remote`, the repo
/// `rdm.toml`'s own `remote.default` (`raw`), which `rdm status` reports
/// sync against, so a global default never changes it; and
/// `repo.default-remote`, the `remote.default` of the config with the
/// global one filling in (`merged`), which `rdm remote fetch|push|pull`
/// use when no remote is named.
pub(crate) fn with_remotes(
    mut context: CallContext,
    raw: &rdm_core::config::Config,
    merged: &rdm_core::config::Config,
) -> Result<CallContext> {
    let default = |config: &rdm_core::config::Config| {
        config
            .remote
            .as_ref()
            .and_then(|remote| remote.default.clone())
    };
    for (key, remote) in [
        (rdm_host::repo_ops::STATUS_REMOTE, default(raw)),
        (rdm_host::repo_ops::DEFAULT_REMOTE, default(merged)),
    ] {
        if let Some(remote) = remote
            && context.get(key).is_none()
        {
            context = context
                .with_entry(key, Value::String(remote))
                .map_err(|err| anyhow!("{err}"))?;
        }
    }
    Ok(context)
}

/// Calls operation `name` with the JSON `input` as one top-level call over
/// the plan repo's store, and prints its output; a `post-write`
/// subscriber's failure is printed as a warning on stderr.
///
/// The operation's own warnings go on stderr before the output
/// ([`print_warnings`]), or — in `--format json` — into the printed
/// document ([`json_document`]).
fn call(
    host: &mut ExtensionHost<'_>,
    root: &Path,
    name: &str,
    input: &str,
    context: &CallContext,
    format: OutputFormat,
) -> Result<()> {
    let input: Value = serde_json::from_str(input)
        .with_context(|| format!("--input is not valid JSON: {input}"))?;
    let mutates = host.operation(name).is_some_and(|(_, spec)| spec.mutates);
    let outcome = invoke(host, root, name, input, context)?;
    let document = if format == OutputFormat::Json {
        json_document(&outcome.output, &outcome.warnings)
    } else {
        print_warnings(&outcome.warnings);
        outcome.output.clone()
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&document).context("failed to serialize the output")?
    );
    report(&outcome, mutates);
    Ok(())
}

/// Prints each of an operation's `warnings` on stderr as
/// `warning: <message>`, in order. A command prints them before anything
/// goes to stdout.
pub(crate) fn print_warnings(warnings: &[Warning]) {
    for warning in warnings {
        eprintln!("warning: {}", warning.message);
    }
}

/// The JSON document a command prints for an operation's `output` under
/// `--format json`: the output itself when there are no `warnings`, so a
/// call without them prints what it always did; otherwise
/// `{"output": <output>, "warnings": [{"code", "message"}, ...]}`.
///
/// The warnings cannot be merged into the output, which may be an array or
/// already carry a `warnings` key of its own.
pub(crate) fn json_document(output: &Value, warnings: &[Warning]) -> Value {
    if warnings.is_empty() {
        return output.clone();
    }
    json!({
        "output": output,
        "warnings": warnings
            .iter()
            .map(|warning| json!({ "code": warning.code, "message": warning.message }))
            .collect::<Vec<_>>(),
    })
}

/// Runs operation `name` on `input` as one top-level call over the plan
/// repo's store at `root`, with `context` and the workspace the invoking
/// environment selects.
pub(crate) fn invoke(
    host: &mut ExtensionHost<'_>,
    root: &Path,
    name: &str,
    input: Value,
    context: &CallContext,
) -> Result<CallOutcome> {
    let mut store = super::make_store(root)?;
    // The repositories the invoking environment selects, discovered as the
    // commands discover them; the source role for the project the input
    // names, when it names one.
    let project = input.get("project").and_then(Value::as_str);
    let workspace = crate::workspace::WorkspaceOwner::discover(&store, root, project);
    invoke_on(
        host,
        Ports::new(&mut store, context).with_workspace(workspace.ports()),
        name,
        input,
    )
}

/// Runs operation `name` on `input` as one top-level call over `ports`.
pub(crate) fn invoke_on<S: VersionedStore>(
    host: &mut ExtensionHost<'_>,
    ports: Ports<'_, S>,
    name: &str,
    input: Value,
) -> Result<CallOutcome> {
    host.call(ports, name, input).map_err(|err| match err {
        rdm_host::Error::UnknownOperation { .. } => {
            anyhow!("{err} — list them with `rdm op list`")
        }
        other => anyhow!("{other}"),
    })
}

/// Reports what a successful call left behind, on stderr: that a mutating
/// operation's writes are staged, and each `post-write` subscriber's
/// failure as a warning.
pub(crate) fn report(outcome: &CallOutcome, mutates: bool) {
    #[cfg(feature = "git")]
    if mutates {
        eprintln!("  (staged in this session's changeset — run `rdm commit` to persist)");
    }
    #[cfg(not(feature = "git"))]
    let _ = mutates;
    for report in &outcome.reports {
        eprintln!("warning: {report}");
    }
}
