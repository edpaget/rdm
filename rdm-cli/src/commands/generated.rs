//! `rdm <group> <verb>`: one generated command — an operation of a trusted
//! executable extension, or a built-in's first-party one — run as a repo
//! command, its input refused before
//! anything runs when it is invalid, and its output printed in the
//! requested format.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use rdm_core::config::GlobalConfig;
use rdm_host::adapter::{CommandShape, Generic, NO_EDIT_FLAG, ParamSource, Raw};
use rdm_host::{
    AdapterAction, Block, BodyInput, ExtensionHost, RenderFormat, Spell, View, Warning,
};
use serde_json::Value;

use crate::OutputFormat;
use crate::generated::GeneratedOp;

/// What the command line gave a generated command.
pub(crate) struct Invocation {
    /// Each parameter's raw value, by property.
    pub(crate) raw: BTreeMap<String, Raw>,
    /// The adapter flags given, by flag: `None` for a switch (the editor
    /// body's `--no-edit` among them), the value for a context flag.
    pub(crate) adapter_flags: BTreeMap<String, Option<String>>,
    /// `--root` / `RDM_ROOT`.
    pub(crate) root: Option<PathBuf>,
    /// `--format`.
    pub(crate) format: Option<OutputFormat>,
}

/// Runs `op` with `invocation` against the plan repo, opened as every
/// repo command opens it ([`crate::paths::open_repo`]), and prints its
/// output.
///
/// Before the call it fills in what the adapter resolves: the project, when
/// the operation hints one and it was not given (`RDM_PROJECT`, else the
/// repo's `default_project`), the body as the operation's body input says,
/// and each context flag's call-context entry. A numbered flag prints only
/// the output property it names, numbered, and is refused with an explicit
/// `--format json` or `table`. After a read-only operation the uncommitted
/// hint is printed, as every read command prints it.
pub(crate) fn run(
    host: &mut ExtensionHost<'_>,
    op: &GeneratedOp,
    invocation: Invocation,
    global: &GlobalConfig,
    spell: &dyn Spell,
) -> Result<()> {
    let Invocation {
        mut raw,
        adapter_flags,
        root,
        format,
    } = invocation;
    // A first-party command opens the repo as a derived command does: its
    // requirements checked with the full host only when it requires
    // extensions, so no trusted executable starts otherwise.
    let checking = (!op.first_party).then_some(&*host);
    let repo = crate::paths::open_repo(root, format, global, checking)?;
    repo.require_plan_repo()?;

    let numbered = op
        .shape
        .numbered()
        .filter(|(flag, _)| adapter_flags.contains_key(&flag.flag));
    if let Some((flag, _)) = numbered
        && let Some(explicit @ (OutputFormat::Json | OutputFormat::Table)) = format
    {
        bail!(
            "--{} prints the plain numbered body and cannot be combined with --format {explicit}; \
             drop --format (or use --format human/markdown)",
            flag.flag
        );
    }
    if let Some(project) = &op.shape.project
        && !raw.contains_key(project)
    {
        let resolved = crate::paths::resolve_project(None, &repo.config)?;
        raw.insert(project.clone(), Raw::Values(vec![resolved]));
    }
    resolve_body(
        &op.shape,
        &mut raw,
        adapter_flags.contains_key(NO_EDIT_FLAG),
    )?;
    let input = checked_input(host, &op.shape, &raw)?;

    let mut context = super::op::call_context(&[])?;
    for flag in &op.shape.adapter_flags {
        if let AdapterAction::Context { key, .. } = &flag.action
            && let Some(Some(value)) = adapter_flags.get(&flag.flag)
        {
            context = context
                .with_entry(key, Value::String(value.clone()))
                .map_err(|err| anyhow!("--{}: {err}", flag.flag))?;
        }
    }
    let outcome = super::op::invoke(host, &repo.root, &op.spec.name, input, &context)?;
    if let Some((_, property)) = numbered {
        super::op::print_warnings(&outcome.warnings);
        let body = outcome.output.get(property).and_then(Value::as_str);
        print!(
            "{}",
            rdm_core::display::render_numbered_body(body.unwrap_or_default())
        );
    } else {
        print_output(
            host,
            op,
            &outcome.output,
            &outcome.warnings,
            repo.format,
            spell,
        )?;
    }
    if !op.spec.mutates {
        super::maybe_print_uncommitted_hint(&super::make_store(&repo.root)?);
    }
    super::op::report(&outcome, op.spec.mutates);
    Ok(())
}

/// Fills in a body that `--body` did not give, as the operation's body input
/// says: from piped stdin (`piped`), or from piped stdin and else an editor
/// unless `no_edit` (`editor`) — the create family's rule: `--body` is
/// authoritative and trailing newlines are trimmed — or from an editor at a
/// terminal unless `no_edit`, never reading stdin (`flag-or-editor`). A
/// `flag` body is `--body` only, so stdin is never read.
fn resolve_body(
    shape: &CommandShape,
    raw: &mut BTreeMap<String, Raw>,
    no_edit: bool,
) -> Result<()> {
    let (no_edit, reads_stdin) = match shape.body_input {
        BodyInput::Flag => return Ok(()),
        BodyInput::Piped => (true, true),
        BodyInput::Editor => (no_edit, true),
        BodyInput::FlagOrEditor => (no_edit, false),
    };
    let Some(body) = shape
        .params
        .iter()
        .find(|param| param.source == ParamSource::Body)
    else {
        return Ok(());
    };
    let given = match raw.remove(&body.property) {
        Some(Raw::Values(values)) => values.into_iter().last(),
        _ => None,
    };
    let resolved = if reads_stdin {
        super::resolve_body(given, no_edit)?
    } else {
        super::resolve_terminal_body(given, no_edit)?
    };
    if let Some(text) = resolved {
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
        "invalid input for `rdm {}` — nothing ran:",
        shape.path.join(" ")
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

/// Prints `output` in `format`: JSON as `rdm op call` prints it, the
/// operation's `warnings` in the document ([`super::op::json_document`]);
/// otherwise the warnings on stderr first ([`super::op::print_warnings`]),
/// then:
///
/// - `human` and `markdown`: the extension's [`View`](rdm_host::View) of the
///   output when its spec declares `view`, rendered as text or markdown with
///   next steps spelled by `spell`; else its own rendering when its spec
///   declares the format in `renders`; else the generic view of the output.
/// - `table`: the extension's own rendering when its spec declares the
///   format in `renders`; else, when its spec declares `view` and the view
///   is one table, that table (its `empty` text when it has no rows); else
///   the generic table of the output (`(none)` when the output is empty).
///
/// A view or rendering the extension fails is warned about and replaced by
/// the generic one; it does not fail the command: the operation has already
/// succeeded.
fn print_output(
    host: &mut ExtensionHost<'_>,
    op: &GeneratedOp,
    output: &Value,
    warnings: &[Warning],
    format: OutputFormat,
    spell: &dyn Spell,
) -> Result<()> {
    let Some(render) = render_format(format) else {
        println!(
            "{}",
            serde_json::to_string_pretty(&super::op::json_document(output, warnings))
                .context("failed to serialize the output")?
        );
        return Ok(());
    };
    super::op::print_warnings(warnings);
    let table = render == RenderFormat::Table;
    let as_text = |view: &View| match render {
        RenderFormat::Markdown => view.markdown(spell),
        _ => view.text(spell),
    };
    if op.spec.renders.contains(&render) && (table || !op.spec.view) {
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
    } else if op.spec.view {
        match host.view(&op.spec.name, output) {
            Ok(Some(view)) if !table => {
                print!("{}", as_text(&view));
                return Ok(());
            }
            Ok(Some(view)) => {
                if let [
                    Block::Table {
                        columns,
                        rows,
                        empty,
                    },
                ] = view.blocks.as_slice()
                {
                    print_table(columns, rows, empty.as_deref());
                    return Ok(());
                }
            }
            Ok(None) => {}
            Err(err) => eprintln!(
                "warning: extension `{}` could not describe `{}`'s output: {err} — showing the \
                 generic rendering",
                op.extension, op.spec.name
            ),
        }
    }
    let generic = Generic::from_output(&op.spec.output, output);
    if !table || generic == Generic::Empty {
        print!("{}", as_text(&generic.view()));
    } else {
        let (columns, rows) = generic.columns_and_rows();
        print_table(&columns, &rows, None);
    }
    Ok(())
}

/// Draws `rows` under `columns` as a table, or prints `empty` (else
/// nothing) when there are no rows.
fn print_table(columns: &[String], rows: &[Vec<String>], empty: Option<&str>) {
    if rows.is_empty() {
        if let Some(empty) = empty {
            println!("{empty}");
        }
        return;
    }
    print!(
        "{}",
        crate::table::build_table_dyn(columns.iter().map(String::as_str).collect(), rows.to_vec())
    );
}
