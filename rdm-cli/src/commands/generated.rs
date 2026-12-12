//! `rdm <group> <verb>`: one generated command — an operation of a trusted
//! executable extension — run as a repo command, its input refused before
//! anything opens when it is invalid, and its output printed in the
//! requested format.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use rdm_core::config::GlobalConfig;
use rdm_host::adapter::{CommandShape, Generic, ParamSource, Raw};
use rdm_host::{ExtensionHost, RenderFormat};
use serde_json::Value;

use crate::OutputFormat;
use crate::generated::GeneratedOp;

/// What the command line gave a generated command.
pub(crate) struct Invocation {
    /// Each parameter's raw value, by property.
    pub(crate) raw: BTreeMap<String, Raw>,
    /// `--root` / `RDM_ROOT`.
    pub(crate) root: Option<PathBuf>,
    /// `--format`.
    pub(crate) format: Option<OutputFormat>,
}

/// Runs `op` with `invocation` against the plan repo, after the checks
/// every repo command passes, and prints its output.
pub(crate) fn run(
    host: &mut ExtensionHost<'_>,
    op: &GeneratedOp,
    invocation: Invocation,
    global: &GlobalConfig,
) -> Result<()> {
    let Invocation {
        mut raw,
        root,
        format,
    } = invocation;
    let root = crate::paths::resolve_root(root, global)?;
    let root = crate::paths::expand_root(root)?;
    rdm_core::root::ensure_supported_repo(&root)?;
    crate::extensions::ensure_requirements_in(&root, global, host)?;
    if !root.join("rdm.toml").exists() {
        bail!(
            "no plan repo found at {} — run `rdm init` to create one",
            root.display()
        );
    }
    let repo_config = crate::paths::load_repo_config(&root).with_global_defaults(global);
    let format: OutputFormat =
        crate::paths::resolve_format(format.map(|format| format.to_string()), &repo_config)
            .parse::<OutputFormat>()
            .map_err(|err| anyhow!("{err}"))?;

    resolve_body(&op.shape, &mut raw)?;
    let input = checked_input(host, &op.shape, &raw)?;

    let context = super::op::call_context(&[])?;
    let outcome = super::op::invoke(host, &root, &op.spec.name, input, &context)?;
    print_output(host, op, &outcome.output, format)?;
    super::op::report(&outcome, op.spec.mutates);
    Ok(())
}

/// Fills in a required body that `--body` did not give from piped stdin —
/// the create family's rule: `--body` is authoritative, trailing newlines
/// are trimmed, and no editor opens. An optional body is `--body` only, so
/// stdin is never read.
fn resolve_body(shape: &CommandShape, raw: &mut BTreeMap<String, Raw>) -> Result<()> {
    let Some(body) = shape
        .params
        .iter()
        .find(|param| param.source == ParamSource::Body && param.required)
    else {
        return Ok(());
    };
    let given = match raw.remove(&body.property) {
        Some(Raw::Values(values)) => values.into_iter().last(),
        _ => None,
    };
    if let Some(text) = super::resolve_body(given, true)? {
        raw.insert(body.property.clone(), Raw::Values(vec![text]));
    }
    Ok(())
}

/// The operation's input from `raw`, refused — naming each argument at
/// fault — when it does not convert or does not satisfy the operation's
/// input schema, before anything is opened or started.
fn checked_input(
    host: &ExtensionHost<'_>,
    shape: &CommandShape,
    raw: &BTreeMap<String, Raw>,
) -> Result<Value> {
    let problems: Vec<String> = match shape.input(raw) {
        Err(errors) => errors.iter().map(ToString::to_string).collect(),
        Ok(input) => match host.check_input(&shape.op, &input) {
            Ok(()) => return Ok(input),
            Err(rdm_host::Error::InvalidInput { violations, .. }) => violations
                .iter()
                .map(|violation| match shape.param_for(&violation.pointer) {
                    Some(param) => {
                        let mut named = param.argument();
                        if param.flag != param.property {
                            named.push_str(&format!(" (property `{}`)", param.property));
                        }
                        let top = format!("/{}", param.property);
                        if violation.pointer != top {
                            named.push_str(&format!(" at {}", violation.pointer));
                        }
                        format!("{named}: {}", violation.problem)
                    }
                    None => violation.to_string(),
                })
                .collect(),
            Err(other) => return Err(anyhow!("{other}")),
        },
    };
    let mut message = format!(
        "invalid input for `rdm {} {}` — nothing ran:",
        shape.group, shape.verb
    );
    for problem in problems {
        message.push_str(&format!("\n  {problem}"));
    }
    bail!(message)
}

/// The render format an output format asks an extension for; `None` for
/// JSON, which is the output itself.
fn render_format(format: OutputFormat) -> Option<RenderFormat> {
    match format {
        OutputFormat::Json => None,
        OutputFormat::Human => Some(RenderFormat::Human),
        OutputFormat::Table => Some(RenderFormat::Table),
        OutputFormat::Markdown => Some(RenderFormat::Markdown),
    }
}

/// Prints `output` in `format`: JSON as `rdm op call` prints it; otherwise
/// the extension's own rendering when its spec declares the format, and
/// the generic rendering when it does not — or when the extension fails to
/// render, which is warned about and does not fail the command: the
/// operation has already succeeded.
fn print_output(
    host: &mut ExtensionHost<'_>,
    op: &GeneratedOp,
    output: &Value,
    format: OutputFormat,
) -> Result<()> {
    let Some(render) = render_format(format) else {
        println!(
            "{}",
            serde_json::to_string_pretty(output).context("failed to serialize the output")?
        );
        return Ok(());
    };
    if op.spec.renders.contains(&render) {
        match host.render(&op.spec.name, render, output) {
            Ok(Some(text)) => {
                print!("{text}");
                if !text.ends_with('\n') {
                    println!();
                }
                return Ok(());
            }
            Ok(None) => {}
            Err(err) => eprintln!(
                "warning: extension `{}` could not render `{}` as {render}: {err} — showing the \
                 generic rendering",
                op.extension, op.spec.name
            ),
        }
    }
    let generic = Generic::from_output(&op.spec.output, output);
    match render {
        RenderFormat::Human => print!("{}", generic.human()),
        RenderFormat::Markdown => print!("{}", generic.markdown()),
        RenderFormat::Table => {
            let (columns, rows) = generic.columns_and_rows();
            print!(
                "{}",
                crate::table::build_table_dyn(columns.iter().map(String::as_str).collect(), rows)
            );
        }
    }
    Ok(())
}
