//! The generated command surface: each operation of a trusted executable
//! extension as `rdm <group> <verb>` (or wherever its `command` hint places
//! it), mapped onto clap from the adapter-neutral [`CommandShape`]
//! `rdm_host::adapter` builds.
//!
//! Only this mapping lives here — the schema-to-command rules are the
//! host's. Built-in operations are never generated (the derived CLI is
//! rdm's first-party surface), a group or top-level verb named like a
//! derived command or a reserved name is never generated, and a verb is
//! never added to a derived group, so no derived command's interface
//! changes. What cannot be generated is reported by `rdm ext doctor`
//! ([`Surface::skipped`]) and stays callable through `rdm op call`; an
//! operation whose `command` hint gives it no words is no command, by its
//! extension's choice, and is not reported.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, ArgMatches, Command, CommandFactory};
use rdm_core::config::GlobalConfig;
use rdm_host::adapter::{
    BODY_FLAG, CommandShape, Conflicting, NO_EDIT_FLAG, Param, ParamKind, ParamSource, Raw,
    ShapeError,
};
use rdm_host::{AdapterAction, AdapterFlag, BodyInput, ExtensionHost, OperationSpec, Spell};
use serde_json::Value;

use crate::{Cli, OutputFormat};

/// Command groups never generated, whatever the derived CLI holds: clap
/// reserves `help`, and `docs/extension-host.md` reserves `ext` and `op`.
const RESERVED_GROUPS: &[&str] = &["help", "ext", "op"];

/// The verb clap reserves inside every group.
const RESERVED_VERB: &str = "help";

/// Whether the command line `args` (without the program name) may name a
/// generated command, so the extension host is worth building before it is
/// parsed.
///
/// It reads `args` with `derived`'s own argument metadata, so a global
/// option's value (`--root <path>`, `--format json`) is never taken for a
/// command. It is false when the first command is a derived one (and for
/// `help <derived>`), and when `-V`/`--version` or an option the derived
/// CLI does not know comes first: those parse exactly as they always have.
/// It is true with no command (bare `rdm`, `--help`, `-h`, `help`), and
/// for a command — or `help <command>` — the derived CLI does not know.
pub(crate) fn wants_generated(args: &[OsString], derived: &Command) -> bool {
    let mut tokens = args.iter().map(|arg| arg.to_string_lossy());
    while let Some(token) = tokens.next() {
        if token == "--" {
            return false;
        }
        if let Some(long) = token.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((name, _)) => (name, true),
                None => (long, false),
            };
            match name {
                "help" => return true,
                "version" => return false,
                _ => {}
            }
            let Some(arg) = derived
                .get_arguments()
                .find(|arg| arg.get_long() == Some(name))
            else {
                return false;
            };
            if !inline && takes_value(arg) {
                tokens.next();
            }
            continue;
        }
        if let Some(shorts) = token.strip_prefix('-')
            && let Some(short) = shorts.chars().next()
        {
            match short {
                'h' => return true,
                'V' => return false,
                _ => {}
            }
            let Some(arg) = derived
                .get_arguments()
                .find(|arg| arg.get_short() == Some(short))
            else {
                return false;
            };
            if shorts.len() == 1 && takes_value(arg) {
                tokens.next();
            }
            continue;
        }
        if token == "help" {
            return match tokens.find(|token| !token.starts_with('-')) {
                Some(name) => derived.find_subcommand(name.as_ref()).is_none(),
                None => true,
            };
        }
        return derived.find_subcommand(token.as_ref()).is_none();
    }
    true
}

/// Whether `arg` takes a value after it.
fn takes_value(arg: &Arg) -> bool {
    arg.get_num_args().map_or_else(
        || arg.get_action().takes_values(),
        |range| range.takes_values(),
    )
}

/// One generated command: an operation, the extension that offers it, and
/// its shape.
pub(crate) struct GeneratedOp {
    /// The extension that offers it.
    pub(crate) extension: String,
    /// Its spec.
    pub(crate) spec: OperationSpec,
    /// Its shape.
    pub(crate) shape: CommandShape,
}

/// One generated group: `rdm <name> …`.
struct Group {
    name: String,
    extensions: BTreeSet<String>,
    ops: Vec<GeneratedOp>,
}

impl Group {
    /// Its help line: the first of its operations' `group_about` hints,
    /// else which extensions' operations it holds.
    fn about(&self) -> String {
        if let Some(about) = self.ops.iter().find_map(|op| op.shape.group_about.clone()) {
            return about;
        }
        let names: Vec<String> = self
            .extensions
            .iter()
            .map(|name| format!("`{name}`"))
            .collect();
        if names.len() == 1 {
            format!("Operations of extension {}", names[0])
        } else {
            format!("Operations of extensions {}", names.join(", "))
        }
    }
}

/// An operation of a trusted extension that is not a command.
pub(crate) struct Skipped {
    /// The operation.
    pub(crate) op: String,
    /// The extension that offers it.
    pub(crate) extension: String,
    /// Why it is not a command.
    pub(crate) reason: SkipReason,
}

/// Why an operation is not a command.
pub(crate) enum SkipReason {
    /// Its group is a derived command.
    DerivedGroup(String),
    /// Its group is a reserved name.
    ReservedGroup(String),
    /// Its verb is `help`, which clap reserves.
    ReservedVerb,
    /// Its command, or one of its aliases, is another generated
    /// operation's.
    Taken(String),
    /// Its spec cannot be shaped as a command.
    Shape(ShapeError),
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkipReason::DerivedGroup(group) => write!(
                f,
                "its group `{group}` is the rdm command `rdm {group}`, which an extension never \
                 extends"
            ),
            SkipReason::ReservedGroup(group) => {
                write!(f, "its group `{group}` is a reserved command name")
            }
            SkipReason::ReservedVerb => {
                write!(f, "its verb `{RESERVED_VERB}` is a reserved command name")
            }
            SkipReason::Taken(command) => {
                write!(f, "`rdm {command}` is already another operation's command")
            }
            SkipReason::Shape(error) => error.fmt(f),
        }
    }
}

impl fmt::Display for Skipped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is not a command: {} — call it with rdm op call {} --input '…'",
            self.op, self.reason, self.op
        )
    }
}

/// The generated commands of a host's trusted extensions, and the
/// operations that could not be generated.
pub(crate) struct Surface {
    groups: Vec<Group>,
    /// The top-level verbs: operations whose command is one word.
    top: Vec<GeneratedOp>,
    /// The operations of non-built-in extensions that are not commands,
    /// in registration order.
    pub(crate) skipped: Vec<Skipped>,
}

/// The flags a generated command may not declare: the derived root's
/// global options, `help`, and `body` for any property but the body.
fn reserved_flags(derived: &Command) -> Vec<String> {
    let mut reserved: Vec<String> = derived
        .get_arguments()
        .filter(|arg| arg.is_global_set())
        .filter_map(|arg| arg.get_long().map(str::to_string))
        .collect();
    reserved.push("help".to_string());
    reserved.push(BODY_FLAG.to_string());
    reserved
}

impl Surface {
    /// The commands `host`'s operations generate beside the `derived` CLI,
    /// leaving out every operation of an extension in `builtin`.
    pub(crate) fn new(
        host: &ExtensionHost<'_>,
        derived: &Command,
        builtin: &BTreeSet<&str>,
    ) -> Surface {
        let reserved = reserved_flags(derived);
        let reserved: Vec<&str> = reserved.iter().map(String::as_str).collect();
        let mut surface = Surface {
            groups: Vec::new(),
            top: Vec::new(),
            skipped: Vec::new(),
        };
        for (extension, spec) in host.operations() {
            if builtin.contains(extension) {
                continue;
            }
            let skip = |reason| Skipped {
                op: spec.name.clone(),
                extension: extension.to_string(),
                reason,
            };
            let shape = match CommandShape::new(spec, &reserved) {
                Ok(shape) => shape,
                Err(error) => {
                    surface.skipped.push(skip(SkipReason::Shape(error)));
                    continue;
                }
            };
            if !shape.is_command() {
                continue;
            }
            let op = GeneratedOp {
                extension: extension.to_string(),
                spec: spec.clone(),
                shape,
            };
            if let Err(reason) = surface.place(op, derived) {
                surface.skipped.push(skip(reason));
            }
        }
        surface.groups.sort_by(|a, b| a.name.cmp(&b.name));
        for group in &mut surface.groups {
            group.ops.sort_by(|a, b| a.shape.verb.cmp(&b.shape.verb));
        }
        surface.top.sort_by(|a, b| a.shape.verb.cmp(&b.shape.verb));
        surface
    }

    /// Whether `name` is a root command already: a derived one, a reserved
    /// name, a generated group or a generated top-level verb (or an alias
    /// of one).
    fn root_reason(&self, name: &str, derived: &Command) -> Option<SkipReason> {
        if RESERVED_GROUPS.contains(&name) {
            return Some(SkipReason::ReservedGroup(name.to_string()));
        }
        if derived.find_subcommand(name).is_some() {
            return Some(SkipReason::DerivedGroup(name.to_string()));
        }
        let top = self
            .top
            .iter()
            .any(|op| op.shape.verb == name || op.shape.aliases.iter().any(|a| a == name));
        if top {
            return Some(SkipReason::Taken(name.to_string()));
        }
        None
    }

    /// Adds `op` where its path puts it, or says why it cannot go there.
    fn place(&mut self, op: GeneratedOp, derived: &Command) -> Result<(), SkipReason> {
        let names = || std::iter::once(&op.shape.verb).chain(op.shape.aliases.iter());
        if op.shape.path.len() == 1 {
            for name in names() {
                if let Some(reason) = self.root_reason(name, derived) {
                    return Err(reason);
                }
                if self.groups.iter().any(|group| &group.name == name) {
                    return Err(SkipReason::Taken(name.clone()));
                }
            }
            self.top.push(op);
            return Ok(());
        }
        let group = op.shape.path[0].clone();
        if let Some(reason) = self.root_reason(&group, derived) {
            return Err(reason);
        }
        if names().any(|name| name == RESERVED_VERB) {
            return Err(SkipReason::ReservedVerb);
        }
        let known = self.groups.iter_mut().find(|known| known.name == group);
        if let Some(known) = &known {
            for name in names() {
                let taken = known.ops.iter().any(|other| {
                    &other.shape.verb == name || other.shape.aliases.iter().any(|a| a == name)
                });
                if taken {
                    return Err(SkipReason::Taken(format!("{group} {name}")));
                }
            }
        }
        match known {
            Some(known) => {
                known.extensions.insert(op.extension.clone());
                known.ops.push(op);
            }
            None => self.groups.push(Group {
                name: group,
                extensions: BTreeSet::from([op.extension.clone()]),
                ops: vec![op],
            }),
        }
        Ok(())
    }

    /// Every generated command, as `(operation, "<its words>")`.
    pub(crate) fn commands(&self) -> impl Iterator<Item = (&GeneratedOp, String)> {
        self.groups
            .iter()
            .flat_map(|group| group.ops.iter())
            .chain(self.top.iter())
            .map(|op| (op, op.shape.path.join(" ")))
    }

    /// `derived` with one subcommand per generated group, one per verb
    /// under it, and one per top-level verb.
    pub(crate) fn augment(&self, derived: Command) -> Command {
        let mut command = derived;
        for group in &self.groups {
            let mut sub = Command::new(group.name.clone())
                .about(group.about())
                .subcommand_required(true)
                .arg_required_else_help(true);
            for op in &group.ops {
                sub = sub.subcommand(verb_command(&op.shape));
            }
            command = command.subcommand(sub);
        }
        for op in &self.top {
            command = command.subcommand(verb_command(&op.shape));
        }
        command
    }

    /// The generated command `matches` chose, with its own matches.
    pub(crate) fn matched<'m>(
        &self,
        matches: &'m ArgMatches,
    ) -> Option<(&GeneratedOp, &'m ArgMatches)> {
        let (name, sub_matches) = matches.subcommand()?;
        if let Some(op) = self.top.iter().find(|op| op.shape.verb == name) {
            return Some((op, sub_matches));
        }
        let group = self.groups.iter().find(|known| known.name == name)?;
        let (verb, verb_matches) = sub_matches.subcommand()?;
        let op = group.ops.iter().find(|op| op.shape.verb == verb)?;
        Some((op, verb_matches))
    }
}

/// A next step spelled as the generated command that runs it: `rdm`, the
/// command's words, each positional's value in order, then `--<flag>
/// <value>` for every other property the input gives — a list
/// comma-joined (or repeated, when its flag keeps commas), a `true` switch
/// bare — each word quoted for a POSIX shell when it needs to be.
impl Spell for Surface {
    fn spell(&self, op: &str, input: &Value) -> Option<String> {
        let (generated, _) = self.commands().find(|(known, _)| known.spec.name == op)?;
        let shape = &generated.shape;
        let given = input.as_object()?;
        let mut words: Vec<String> = std::iter::once("rdm".to_string())
            .chain(shape.path.iter().cloned())
            .collect();
        let text = |value: &Value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        // The positionals first, in order, then every other parameter.
        let mut params: Vec<_> = shape.params.iter().collect();
        params.sort_by_key(|param| match param.source {
            ParamSource::Positional(index) => index,
            _ => usize::MAX,
        });
        for param in params {
            let Some(value) = given.get(&param.property) else {
                continue;
            };
            let flag = format!("--{}", param.flag);
            match (param.source, &param.kind, value) {
                (ParamSource::Positional(_), _, Value::Array(items)) => {
                    words.extend(items.iter().map(text));
                }
                (ParamSource::Positional(_), _, value) => words.push(text(value)),
                (_, ParamKind::Switch, Value::Bool(true)) => words.push(flag),
                (_, ParamKind::Switch, _) => {}
                (_, _, Value::Array(items)) if param.comma_separated => {
                    words.push(flag);
                    words.push(items.iter().map(text).collect::<Vec<_>>().join(","));
                }
                (_, _, Value::Array(items)) => {
                    for item in items {
                        words.push(flag.clone());
                        words.push(text(item));
                    }
                }
                (_, _, value) => {
                    words.push(flag);
                    words.push(text(value));
                }
            }
        }
        Some(
            words
                .iter()
                .map(|word| shell_word(word))
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

/// `word` as one POSIX shell word: as it is when it is made of characters
/// no shell treats specially, else single-quoted.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=,@%+".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The clap command of one generated operation: its last word, its
/// aliases, help, parameters, adapter flags and conflicts.
fn verb_command(shape: &CommandShape) -> Command {
    let mut verb = Command::new(shape.verb.clone())
        .about(shape.summary.clone())
        .visible_aliases(shape.aliases.clone());
    if let Some(about) = &shape.about {
        verb = verb.long_about(format!("{}\n\n{about}", shape.summary));
    }
    let mut args: Vec<Arg> = shape
        .params
        .iter()
        .map(|param| arg(param, shape.body_input))
        .collect();
    if shape.body_input == BodyInput::Editor {
        args.push(
            Arg::new(flag_id(NO_EDIT_FLAG))
                .long(NO_EDIT_FLAG)
                .action(ArgAction::SetTrue)
                .help("Suppress interactive editor for body content"),
        );
    }
    args.extend(shape.adapter_flags.iter().map(adapter_arg));
    for [a, b] in &shape.conflicts {
        let (a, b) = (conflict_id(a), conflict_id(b));
        if let Some(arg) = args.iter_mut().find(|arg| arg.get_id() == a.as_str()) {
            *arg = arg.clone().conflicts_with(b);
        }
    }
    verb.args(args)
}

/// The clap id of adapter flag `flag`.
fn flag_id(flag: &str) -> String {
    format!("flag:{flag}")
}

/// The clap id one side of a conflict names.
fn conflict_id(side: &Conflicting) -> String {
    match side {
        Conflicting::Property(property) => format!("prop:{property}"),
        Conflicting::AdapterFlag(flag) => flag_id(flag),
    }
}

/// An adapter flag as a clap argument: a switch, or a value for a context
/// flag.
fn adapter_arg(flag: &AdapterFlag) -> Arg {
    let mut arg = Arg::new(flag_id(&flag.flag)).long(flag.flag.clone());
    arg = match &flag.action {
        AdapterAction::Context { value_name, .. } => arg.action(ArgAction::Set).value_name(
            value_name
                .clone()
                .unwrap_or_else(|| flag.flag.replace('-', "_").to_uppercase()),
        ),
        AdapterAction::Ignored | AdapterAction::Numbered { .. } => arg.action(ArgAction::SetTrue),
    };
    if let Some(help) = &flag.help {
        arg = arg.help(help.clone());
    }
    arg
}

/// The clap id of `param`, namespaced so it never clashes with a global
/// option's.
fn id(param: &Param) -> String {
    format!("prop:{}", param.property)
}

/// `param` as a clap argument, a body read as `body_input` says.
fn arg(param: &Param, body_input: BodyInput) -> Arg {
    let mut arg = Arg::new(id(param)).value_name(param.value_name());
    arg = match param.source {
        ParamSource::Flag | ParamSource::Body => arg.long(param.flag.clone()),
        ParamSource::Positional(index) => arg.index(index + 1),
    };
    arg = match &param.kind {
        ParamKind::Switch => arg.action(ArgAction::SetTrue),
        ParamKind::List(_) => {
            let mut arg = arg.action(ArgAction::Append);
            if param.multiple_values {
                arg = arg.num_args(1..);
            }
            if param.comma_separated {
                arg = arg.value_delimiter(',');
            }
            arg
        }
        _ => arg.action(ArgAction::Set),
    };
    if let Some(values) = &param.possible_values {
        arg = arg.value_parser(PossibleValuesParser::new(values.clone()));
    }
    if let Some(var) = &param.env {
        arg = arg.env(var.clone());
    }
    if let Some(default) = &param.default {
        arg = arg.default_value(default.clone());
    }
    // A required body may come from piped stdin, so clap never requires it;
    // the host's validation does, after the body is resolved.
    arg = arg.required(param.required && param.source != ParamSource::Body);
    let suffix = match body_input {
        BodyInput::Flag => None,
        BodyInput::Piped => Some("or piped on stdin"),
        BodyInput::Editor => Some("or piped on stdin, else written in an editor"),
    };
    let help = match (param.source, suffix, &param.help) {
        (ParamSource::Body, Some(suffix), Some(help)) => Some(format!("{help} ({suffix})")),
        (ParamSource::Body, Some(suffix), None) => Some(format!("The body ({suffix})")),
        (_, _, help) => help.clone(),
    };
    if let Some(help) = help {
        arg = arg.help(help);
    }
    arg
}

/// The adapter flags the command line gave, by flag: `None` for a switch,
/// the value for a context flag — and the editor body's `--no-edit` under
/// [`NO_EDIT_FLAG`].
pub(crate) fn adapter_values(
    shape: &CommandShape,
    matches: &ArgMatches,
) -> BTreeMap<String, Option<String>> {
    let mut given = BTreeMap::new();
    if shape.body_input == BodyInput::Editor && matches.get_flag(&flag_id(NO_EDIT_FLAG)) {
        given.insert(NO_EDIT_FLAG.to_string(), None);
    }
    for flag in &shape.adapter_flags {
        let id = flag_id(&flag.flag);
        if flag.takes_value() {
            if let Some(value) = matches.get_one::<String>(&id) {
                given.insert(flag.flag.clone(), Some(value.clone()));
            }
        } else if matches.get_flag(&id) {
            given.insert(flag.flag.clone(), None);
        }
    }
    given
}

/// The raw value of each parameter the command line gave, by property.
pub(crate) fn raw_values(shape: &CommandShape, matches: &ArgMatches) -> BTreeMap<String, Raw> {
    let mut raw = BTreeMap::new();
    for param in &shape.params {
        let id = id(param);
        if param.kind == ParamKind::Switch {
            if matches.get_flag(&id) {
                raw.insert(param.property.clone(), Raw::Switch);
            }
            continue;
        }
        if let Some(values) = matches.get_many::<String>(&id) {
            raw.insert(
                param.property.clone(),
                Raw::Values(values.cloned().collect()),
            );
        }
    }
    raw
}

/// Parses `args` (the program name first) against the derived CLI with
/// the generated commands of the extensions `global` trusts beside it: a
/// generated command to run, or a derived command's matches.
pub(crate) fn parse(args: &[OsString], global: GlobalConfig) -> crate::Parsed {
    let host = crate::extensions::host(&global);
    let surface = Surface::new(&host, &Cli::command(), &crate::extensions::builtin_names());
    let matches = surface.augment(Cli::command()).get_matches_from(args);
    if surface.matched(&matches).is_none() {
        return crate::Parsed::Derived(matches);
    }
    crate::Parsed::Generated(Box::new(Invoked {
        host,
        surface,
        matches,
        global,
    }))
}

/// A generated command the command line chose, ready to run.
pub(crate) struct Invoked {
    host: ExtensionHost<'static>,
    surface: Surface,
    matches: ArgMatches,
    global: GlobalConfig,
}

impl Invoked {
    /// Runs it: see [`commands::generated::run`](crate::commands::generated::run).
    pub(crate) fn run(self) -> anyhow::Result<()> {
        let Invoked {
            mut host,
            surface,
            matches,
            global,
        } = self;
        let (op, verb_matches) = surface
            .matched(&matches)
            .expect("parse returns only a matched generated command");
        crate::paths::warn_no_index(matches.get_flag("no_index"));
        let invocation = crate::commands::generated::Invocation {
            raw: raw_values(&op.shape, verb_matches),
            adapter_flags: adapter_values(&op.shape, verb_matches),
            root: matches.get_one::<PathBuf>("root").cloned(),
            format: matches.get_one::<OutputFormat>("format").copied(),
        };
        crate::commands::generated::run(&mut host, op, invocation, &global, &surface)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rdm_devtools::ext_fixture::{Scenario, ScenarioExtension};
    use rdm_host::semver::{Version, VersionReq};
    use rdm_host::{AdapterHints, Extension, ExtensionError, Host, Manifest};
    use serde_json::{Value, json};

    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    fn wants(args: &[&str]) -> bool {
        wants_generated(&os(args), &Cli::command())
    }

    #[test]
    fn a_derived_command_never_wants_the_generated_surface() {
        let derived = Cli::command();
        let names: Vec<String> = derived
            .get_subcommands()
            .flat_map(|sub| {
                std::iter::once(sub.get_name().to_string())
                    .chain(sub.get_all_aliases().map(str::to_string))
            })
            .collect();
        assert!(names.iter().any(|name| name == "task"));
        assert!(names.iter().any(|name| name == "op"));
        for name in &names {
            let name = name.as_str();
            for args in [
                vec![name],
                vec![name, "--help"],
                vec!["--root", "x", name],
                vec!["--root=x", name],
                vec!["--format", "json", name],
                vec!["--no-index", "--format=json", name],
                vec!["help", name],
                vec!["--root", "acme", "help", name],
            ] {
                assert!(!wants(&args), "{args:?}");
            }
        }
        for args in [
            vec!["--version"],
            vec!["-V"],
            vec!["-V", "acme"],
            vec!["--nope", "acme"],
        ] {
            assert!(!wants(&args), "{args:?}");
        }
    }

    #[test]
    fn no_command_or_an_unknown_one_wants_the_generated_surface() {
        for args in [
            vec![],
            vec!["--help"],
            vec!["-h"],
            vec!["help"],
            vec!["help", "acme"],
            vec!["acme", "greet"],
            vec!["--root", "task", "acme", "greet"],
            vec!["--format", "json", "acme"],
        ] {
            assert!(wants(&args), "{args:?}");
        }
    }

    /// An extension offering the operations `specs`.
    struct Specs(String, Vec<OperationSpec>);

    impl Extension for Specs {
        fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
            Ok(Manifest {
                name: self.0.clone(),
                version: Version::new(1, 0, 0),
                api: VersionReq::parse("^0.1").unwrap(),
                requires: BTreeMap::new(),
                operations: self.1.clone(),
                subscriptions: Vec::new(),
            })
        }

        fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
            Ok(json!({}))
        }
    }

    fn spec(name: &str, input: Value, hints: AdapterHints) -> OperationSpec {
        OperationSpec {
            name: name.to_string(),
            summary: format!("{name} summary"),
            input,
            output: json!({}),
            mutates: false,
            hints,
            renders: Vec::new(),
            view: false,
        }
    }

    fn object(properties: Value, required: &[&str]) -> Value {
        json!({ "type": "object", "properties": properties, "required": required })
    }

    fn positional(names: &[&str]) -> AdapterHints {
        AdapterHints {
            positional: names.iter().map(ToString::to_string).collect(),
            ..AdapterHints::default()
        }
    }

    /// Specs that cannot be commands, and some that can, every shape the
    /// host checks for — none of which may make clap panic.
    fn adversarial() -> Vec<OperationSpec> {
        vec![
            spec(
                "zz.task-like",
                json!({ "type": "array" }),
                AdapterHints::default(),
            ),
            spec(
                "zz.unflaggable",
                object(json!({ "Bad": {} }), &[]),
                AdapterHints::default(),
            ),
            spec(
                "zz.clash",
                object(json!({ "a-b": {}, "a_b": {} }), &[]),
                AdapterHints::default(),
            ),
            spec(
                "zz.format",
                object(json!({ "format": {} }), &[]),
                AdapterHints::default(),
            ),
            spec(
                "zz.no-index",
                object(json!({ "no_index": {} }), &[]),
                AdapterHints::default(),
            ),
            spec(
                "zz.helpflag",
                object(json!({ "help": {} }), &[]),
                AdapterHints::default(),
            ),
            spec(
                "zz.bodyflag",
                object(json!({ "body": {} }), &[]),
                AdapterHints::default(),
            ),
            spec(
                "zz.order",
                object(json!({ "a": {}, "b": {} }), &["b"]),
                positional(&["a", "b"]),
            ),
            spec(
                "zz.list-first",
                object(
                    json!({ "a": { "type": "array", "items": { "type": "string" } }, "b": {} }),
                    &[],
                ),
                positional(&["a", "b"]),
            ),
            spec(
                "zz.body-positional",
                object(json!({ "t": {} }), &[]),
                AdapterHints {
                    positional: vec!["t".to_string()],
                    body: Some("t".to_string()),
                    ..AdapterHints::default()
                },
            ),
            spec(
                "zz.fine",
                object(
                    json!({
                        "Odd": { "type": "boolean" },
                        "rest": { "type": "array", "items": { "enum": [1, 2] } },
                        "body": { "type": "integer" },
                        "flag": { "type": "boolean" },
                        "env_bool": { "type": "boolean" },
                        "req": { "type": ["string", "null"] },
                        "any": {}
                    }),
                    &["Odd", "req", "body"],
                ),
                AdapterHints {
                    positional: vec!["Odd".to_string(), "rest".to_string()],
                    env: BTreeMap::from([
                        ("env_bool".to_string(), "ZZ_ENV_BOOL".to_string()),
                        ("req".to_string(), "ZZ_REQ".to_string()),
                    ]),
                    body: Some("body".to_string()),
                    ..AdapterHints::default()
                },
            ),
            spec("zz.help", object(json!({}), &[]), AdapterHints::default()),
            spec(
                "task.extra",
                object(json!({}), &[]),
                AdapterHints::default(),
            ),
            spec("help.me", object(json!({}), &[]), AdapterHints::default()),
            spec("ext.me", object(json!({}), &[]), AdapterHints::default()),
            spec("op.me", object(json!({}), &[]), AdapterHints::default()),
            spec("init.me", object(json!({}), &[]), AdapterHints::default()),
        ]
    }

    fn host_of(extensions: Vec<Box<dyn Extension>>) -> ExtensionHost<'static> {
        let mut builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry());
        for extension in extensions {
            builder = builder.extension(extension);
        }
        let host = builder.build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        host
    }

    #[test]
    fn what_cannot_be_a_command_is_skipped_with_why() {
        let host = host_of(vec![Box::new(Specs("zz".to_string(), adversarial()))]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &BTreeSet::from(["kernel"]));
        let skipped: BTreeMap<&str, &SkipReason> = surface
            .skipped
            .iter()
            .map(|skipped| (skipped.op.as_str(), &skipped.reason))
            .collect();
        let shape = |op: &str| matches!(skipped.get(op), Some(SkipReason::Shape(_)));
        for op in [
            "zz.task-like",
            "zz.unflaggable",
            "zz.clash",
            "zz.format",
            "zz.no-index",
            "zz.helpflag",
            "zz.bodyflag",
            "zz.order",
            "zz.list-first",
            "zz.body-positional",
        ] {
            assert!(shape(op), "{op}: {:?}", skipped.keys());
        }
        assert!(matches!(skipped["zz.help"], SkipReason::ReservedVerb));
        for op in ["help.me", "ext.me", "op.me"] {
            assert!(matches!(skipped[op], SkipReason::ReservedGroup(_)), "{op}");
        }
        for op in ["task.extra", "init.me"] {
            assert!(matches!(skipped[op], SkipReason::DerivedGroup(_)), "{op}");
        }
        assert!(!skipped.contains_key("zz.fine"));
        // Built-in operations — the kernel's here — are never generated, nor
        // reported.
        assert!(skipped.keys().all(|op| !op.starts_with("doc.")));
        let message = surface
            .skipped
            .iter()
            .find(|skipped| skipped.op == "task.extra")
            .unwrap()
            .to_string();
        assert!(message.contains("rdm task"), "{message}");
        assert!(
            message.contains("rdm op call task.extra --input"),
            "{message}"
        );

        let augmented = surface.augment(derived);
        augmented.clone().debug_assert();
        let zz = augmented.find_subcommand("zz").unwrap();
        let verbs: Vec<&str> = zz.get_subcommands().map(Command::get_name).collect();
        assert_eq!(verbs, ["fine"]);
        assert!(augmented.find_subcommand("help").is_none());
    }

    #[test]
    fn the_fixtures_commands_satisfy_clap() {
        let host = host_of(vec![
            Box::new(ScenarioExtension::new(Scenario::new("acme"))),
            Box::new(ScenarioExtension::new(Scenario {
                echo_as: vec!["acme.help".to_string(), "beta.extra".to_string()],
                ..Scenario::new("beta")
            })),
        ]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &crate::extensions::builtin_names());
        let augmented = surface.augment(derived);
        augmented.clone().debug_assert();
        let acme = augmented.find_subcommand("acme").unwrap();
        for verb in ["greet", "note", "items", "echo", "store-write"] {
            assert!(acme.find_subcommand(verb).is_some(), "{verb}");
        }
        assert_eq!(
            acme.get_about().unwrap().to_string(),
            "Operations of extension `acme`"
        );
        let beta = augmented.find_subcommand("beta").unwrap();
        assert!(beta.find_subcommand("extra").is_some());
        // An alias names its verb; a one-word path is a top-level verb, not
        // one of its group; an empty path is no command.
        assert_eq!(
            acme.find_subcommand("mk").map(Command::get_name),
            Some("compose")
        );
        assert!(augmented.find_subcommand("acme-hello").is_some());
        assert!(acme.find_subcommand("hello").is_none());
        assert!(acme.find_subcommand("hidden").is_none());
        assert!(
            surface
                .skipped
                .iter()
                .all(|skipped| skipped.op != "acme.hidden"),
            "an operation placed nowhere is no command by choice, not skipped"
        );
        let matches = augmented
            .clone()
            .try_get_matches_from(["rdm", "acme-hello", "--name", "x"])
            .unwrap();
        assert_eq!(surface.matched(&matches).unwrap().0.spec.name, "acme.hello");
        let matches = augmented
            .clone()
            .try_get_matches_from([
                "rdm",
                "acme",
                "mk",
                "s",
                "--from",
                "x",
                "y",
                "--reason",
                "r",
                "--no-edit",
            ])
            .unwrap();
        let (op, verb) = surface.matched(&matches).unwrap();
        assert_eq!(op.spec.name, "acme.compose");
        assert_eq!(
            op.shape.input(&raw_values(&op.shape, verb)).unwrap(),
            json!({ "slug": "s", "from": ["x", "y"], "level": "low" })
        );
        assert_eq!(
            adapter_values(&op.shape, verb),
            BTreeMap::from([
                ("no-edit".to_string(), None),
                ("reason".to_string(), Some("r".to_string()))
            ])
        );
        for conflicting in [
            &["rdm", "acme", "compose", "s", "--label", "a", "--from", "b"][..],
            &["rdm", "acme", "compose", "s", "--numbered", "--since", "x"][..],
        ] {
            let err = augmented
                .clone()
                .try_get_matches_from(conflicting)
                .unwrap_err();
            assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
        }
        assert!(
            surface
                .skipped
                .iter()
                .any(|skipped| skipped.op == "acme.help")
        );

        let matches = augmented
            .try_get_matches_from([
                "rdm",
                "--format",
                "json",
                "acme",
                "greet",
                "World",
                "--project",
                "p",
                "--loud",
                "--tags",
                "a,b",
                "--due-date",
                "d",
            ])
            .unwrap();
        let (op, verb) = surface.matched(&matches).unwrap();
        assert_eq!(op.spec.name, "acme.greet");
        assert_eq!(op.extension, "acme");
        let raw = raw_values(&op.shape, verb);
        assert_eq!(
            op.shape.input(&raw).unwrap(),
            json!({ "name": "World", "project": "p", "loud": true, "tags": ["a", "b"], "due_date": "d" })
        );
        assert_eq!(
            matches.get_one::<OutputFormat>("format").copied(),
            Some(OutputFormat::Json)
        );
    }
}
