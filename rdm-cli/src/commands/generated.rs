//! `rdm <group> <verb>`: one generated command — an operation of a trusted
//! executable extension, or a built-in's first-party one — run as a repo
//! command, its input refused before
//! anything runs when it is invalid, and its output printed in the
//! requested format.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use rdm_core::config::GlobalConfig;
use rdm_host::adapter::{CommandShape, Conflicting, Generic, NO_EDIT_FLAG, ParamSource, Raw};
use rdm_host::{
    AdapterAction, Block, BodyInput, ExtensionHost, Ports, RenderFormat, RepoExtension, Spell,
    View, Warning,
};
use rdm_kernel::store::{DirEntry, Revision};
use rdm_kernel::{RelPath, Store, VersionedStore};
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
/// `on_full_host` says `host` holds the executable extensions the user
/// trusts. The extensions the repo requires are then checked against it, so
/// one that counts as registered is registered where the command runs;
/// otherwise against a host built for the check, only when the repo requires
/// any.
///
/// Before the call it fills in what the adapter resolves: the project, when
/// the operation hints one and it was not given (`RDM_PROJECT`, else the
/// repo's `default_project`; one the input schema does not require only
/// when that finds one), the body as the operation's body input says, and
/// each context flag's call-context entry. A numbered flag prints only
/// the output property it names, numbered, and is refused with an explicit
/// `--format json` or `table`. A value flag prints only the output property
/// it names, alone on one line, or nothing when it is `null` or absent,
/// whatever the format.
///
/// Every operation is told how its output is printed, as call-context entry
/// `adapter.format` ([`rdm_host::adapter::FORMAT_CONTEXT`]): its own name and
/// the format resolved from `--format`, the environment and the config.
///
/// A command whose `command` hint says it runs without a plan repo is not
/// refused for a root with no `rdm.toml`: it is called, with no workspace,
/// over the root's store when one opens (a git checkout). At a root whose
/// store does not open, with or without an `rdm.toml`, it is called over the
/// root's files read-only, and a write fails the command, as nothing can be
/// written there. One whose hint names a `fails_when` output property exits
/// with status 1, once everything is printed, when its output has that
/// property `true`; one whose hint names an `exits_with` property exits, once
/// everything is printed, with that property's value when it is nonzero. One
/// whose hint asks for the command reference is called with it as
/// call-context entry `adapter.commands`.
pub(crate) fn run(
    host: &mut ExtensionHost<'_>,
    on_full_host: bool,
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
    let checking = on_full_host.then_some(&*host);
    let repo = crate::paths::open_repo(root, format, global, checking)?;
    let in_repo = match repo.require_plan_repo() {
        Ok(()) => true,
        Err(_) if op.shape.without_plan_repo => false,
        Err(err) => return Err(err),
    };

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
        // A project the operation requires must resolve; an optional one is
        // filled in only when it does, and otherwise left to the operation.
        let resolved = crate::paths::resolve_project(None, &repo.config);
        let resolved = if requires(&op.spec.input, project) {
            Some(resolved?)
        } else {
            resolved.ok()
        };
        if let Some(resolved) = resolved {
            raw.insert(project.clone(), Raw::Values(vec![resolved]));
        }
    }
    resolve_body(&op.shape, &mut raw, &adapter_flags)?;
    let input = checked_input(host, &op.shape, &raw)?;

    let mut context =
        super::op::with_remotes(super::op::call_context(&[])?, &repo.raw_config, global);
    context = context
        .with_entry(
            rdm_host::adapter::FORMAT_CONTEXT,
            serde_json::json!({
                "operation": op.spec.name,
                "format": repo.format.to_string(),
            }),
        )
        .map_err(|err| anyhow!("{err}"))?;
    for flag in &op.shape.adapter_flags {
        if let AdapterAction::Context { key, .. } = &flag.action
            && let Some(Some(value)) = adapter_flags.get(&flag.flag)
        {
            context = context
                .with_entry(key, Value::String(value.clone()))
                .map_err(|err| anyhow!("--{}: {err}", flag.flag))?;
        }
    }
    if op.shape.command_reference {
        // Every operation of the full host — trusted executables' too — with
        // the command that runs it here.
        let reference = crate::command_reference::command_reference(
            &crate::extensions::host(global),
            &<crate::Cli as clap::CommandFactory>::command(),
        );
        context = context
            .with_entry(
                rdm_host::adapter::COMMANDS_CONTEXT,
                serde_json::to_value(reference)
                    .context("failed to encode the command reference")?,
            )
            .map_err(|err| anyhow!("{err}"))?;
    }
    // A command that runs without a plan repo runs over the root's own store
    // when one opens (a git checkout), with no workspace when the root holds
    // no `rdm.toml`; else over the root's files, read-only.
    let store_opens = !op.shape.without_plan_repo || super::make_store(&repo.root).is_ok();
    let (outcome, staged) = if in_repo && store_opens {
        let outcome = super::op::invoke(host, &repo.root, &op.spec.name, input, &context)?;
        (outcome, op.spec.mutates)
    } else if store_opens {
        let mut store = super::make_store(&repo.root)?;
        let outcome =
            super::op::invoke_on(host, Ports::new(&mut store, &context), &op.spec.name, input)?;
        (outcome, op.spec.mutates)
    } else {
        let mut store = RootFiles::new(&repo.root);
        let outcome =
            super::op::invoke_on(host, Ports::new(&mut store, &context), &op.spec.name, input)?;
        (outcome, false)
    };
    let value = op
        .shape
        .value()
        .filter(|(flag, _)| adapter_flags.contains_key(&flag.flag));
    if let Some((_, property)) = value {
        super::op::print_warnings(&outcome.warnings);
        match outcome.output.get(property) {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => println!("{text}"),
            Some(other) => println!("{other}"),
        }
    } else if let Some((_, property)) = numbered {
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
    super::op::report(&outcome, staged);
    let status = match (&op.shape.fails_when, &op.shape.exits_with) {
        (Some(property), _) if outcome.output.get(property) == Some(&Value::Bool(true)) => 1,
        (_, Some(property)) => exit_status(outcome.output.get(property)),
        _ => 0,
    };
    if status != 0 {
        std::io::stdout()
            .flush()
            .context("failed to flush the output")?;
        std::process::exit(status);
    }
    Ok(())
}

/// The exit status an `exits_with` output property's `value` gives: the
/// integer itself, 0 when it is absent or not an integer, and 1 for one no
/// exit status can carry.
fn exit_status(value: Option<&Value>) -> i32 {
    value
        .and_then(Value::as_i64)
        .map_or(0, |status| i32::try_from(status).unwrap_or(1))
}

/// The files at a root whose store does not open (no git checkout), as a
/// command that runs without a plan repo reads them: every read is the
/// file's, and every write is refused, as nothing can be written there.
struct RootFiles {
    files: rdm_store_fs::FsStore,
    root: PathBuf,
}

impl RootFiles {
    fn new(root: &Path) -> RootFiles {
        RootFiles {
            files: rdm_store_fs::FsStore::new(root).with_kinds(crate::extensions::kinds()),
            root: root.to_path_buf(),
        }
    }

    /// The refusal of every write.
    fn refused(&self) -> rdm_kernel::Error {
        rdm_kernel::Error::Io(std::io::Error::other(format!(
            "no plan repo at {}: nothing was written",
            self.root.display()
        )))
    }
}

impl Store for RootFiles {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.files.read(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.files.exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.files.list(path)
    }

    fn write(&mut self, _path: &RelPath, _content: String) -> rdm_kernel::Result<()> {
        Err(self.refused())
    }

    fn delete(&mut self, _path: &RelPath) -> rdm_kernel::Result<()> {
        Err(self.refused())
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        Ok(())
    }

    fn discard(&mut self) {}

    fn modified(&self, path: &RelPath) -> rdm_kernel::Result<Option<std::time::SystemTime>> {
        self.files.modified(path)
    }
}

impl VersionedStore for RootFiles {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.files.head_sha()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.files.fetch_body_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.files.revisions_of(path)
    }
}

/// Whether input schema `input` requires property `property`.
fn requires(input: &Value, property: &str) -> bool {
    input
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|required| required.iter().any(|name| name == property))
}

/// Fills in a body that `--body` did not give, as the operation's body input
/// says: from piped stdin (`piped`), or from piped stdin and else an editor
/// unless `--no-edit` was given (`editor`) — the create family's rule:
/// `--body` is authoritative and trailing newlines are trimmed — or from an
/// editor at a terminal unless `--no-edit`, never reading stdin
/// (`flag-or-editor`). A `flag` body is `--body` only, so stdin is never
/// read; nor is it, and no editor opens, for a body a `requires` pair lets be
/// given only with another parameter that was not given.
fn resolve_body(
    shape: &CommandShape,
    raw: &mut BTreeMap<String, Raw>,
    adapter_flags: &BTreeMap<String, Option<String>>,
) -> Result<()> {
    let no_edit = adapter_flags.contains_key(NO_EDIT_FLAG);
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
    let given = |side: &Conflicting| match side {
        Conflicting::Property(property) => raw.contains_key(property),
        Conflicting::AdapterFlag(flag) => adapter_flags.contains_key(flag),
    };
    let partnerless = shape.requires.iter().any(|[a, b]| {
        matches!(a, Conflicting::Property(property) if *property == body.property) && !given(b)
    });
    if partnerless {
        return Ok(());
    }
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
/// operation's `warnings` in the document ([`super::op::json_document`]) —
/// unless its `command` hint keeps them on stderr (`warnings_on_stderr`),
/// when they are printed there first and the output alone follows;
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
        // A command whose JSON scripts read as a fixed shape prints its
        // output alone, its warnings on stderr as in every other format.
        let document = if op.shape.warnings_on_stderr {
            super::op::print_warnings(warnings);
            output.clone()
        } else {
            super::op::json_document(output, warnings)
        };
        // A host operation's bare document keeps the key order its command
        // has always printed (`rdm commit`'s `commit` first).
        let ordered = (op.extension == RepoExtension::NAME && document == *output)
            .then(|| RepoExtension::document(&op.spec.name, output))
            .flatten();
        let text = match ordered {
            Some(text) => text,
            None => {
                serde_json::to_string_pretty(&document).context("failed to serialize the output")?
            }
        };
        println!("{text}");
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
