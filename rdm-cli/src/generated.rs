//! The generated command surface: each operation of a trusted executable
//! extension as `rdm <group> <verb>` (or wherever its `command` hint places
//! it), and each built-in operation that opts in, mapped onto clap from the
//! adapter-neutral [`CommandShape`] `rdm_host::adapter` builds.
//!
//! Only this mapping lives here — the schema-to-command rules are the
//! host's. A built-in operation is generated exactly when its spec carries
//! a `command` hint that gives it words; it is then a **first-party**
//! command, and takes the place of the derived command of the same name —
//! the whole derived group, for a first-party group, or the derived verb,
//! for a first-party top-level verb ([`without`]). A built-in operation
//! without a `command` hint is the derived CLI's to expose, or `rdm op
//! call`'s.
//!
//! An executable's operation never changes a derived or first-party
//! command: a group or top-level verb named like one, or like a reserved
//! name, is never generated, and a verb is never added to such a group.
//! What cannot be generated is reported by `rdm ext doctor`
//! ([`Surface::skipped`]) and stays callable through `rdm op call`; an
//! operation whose `command` hint gives it no words is no command, by its
//! extension's choice, and is not reported.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command, CommandFactory};
use rdm_core::config::GlobalConfig;
use rdm_host::adapter::{
    BODY_FLAG, CommandShape, Conflicting, NO_EDIT_FLAG, Param, ParamKind, ParamSource, Raw,
    ShapeError,
};
use rdm_host::{AdapterAction, AdapterFlag, BodyInput, ExtensionHost, OperationSpec, Spell};
use serde_json::Value;

use crate::{Cli, OutputFormat};

/// Command groups never generated, whatever the derived CLI holds: clap
/// reserves `help`, and rdm reserves `ext` and `op`. See
/// `docs/specs/extensions/generated-commands.md#names-that-are-taken`.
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
    /// Whether that extension is built in: the command is a first-party
    /// one, parsed against the built-in host and run on the one
    /// [`Invoked::run`] chooses.
    pub(crate) first_party: bool,
    /// Its spec.
    pub(crate) spec: OperationSpec,
    /// Its shape.
    pub(crate) shape: CommandShape,
}

impl GeneratedOp {
    /// Whether its output carries the fields extensions contribute to a
    /// document: its output schema has the property `contributed`.
    fn shows_contributed_fields(&self) -> bool {
        self.spec
            .output
            .pointer("/properties/contributed")
            .is_some()
    }
}

/// One generated group: `rdm <name> …`.
struct Group {
    name: String,
    /// Whether it is a first-party group: a built-in extension's.
    first_party: bool,
    extensions: BTreeSet<String>,
    /// The group's own command: the operation whose command is the group's
    /// name alone, which `rdm <name>` runs when no verb follows.
    own: Option<GeneratedOp>,
    ops: Vec<GeneratedOp>,
}

impl Group {
    /// Its help line: the first of its operations' `group_about` hints (its
    /// own command's first), else its own command's summary, else which
    /// extensions' operations it holds.
    fn about(&self) -> String {
        if let Some(about) = self
            .own
            .iter()
            .chain(&self.ops)
            .find_map(|op| op.shape.group_about.clone())
        {
            return about;
        }
        if let Some(own) = &self.own {
            return own.shape.summary.clone();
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

    /// Why `op`, whose command is the group's name alone, cannot be the
    /// group's own command: the group has one already, or `op` takes a
    /// positional, which would be read as a verb.
    fn own_reason(&self, op: &GeneratedOp) -> Option<SkipReason> {
        if self.own.is_some() {
            return Some(SkipReason::Taken(self.name.clone()));
        }
        let positional = op
            .shape
            .params
            .iter()
            .any(|param| matches!(param.source, ParamSource::Positional(_)));
        positional.then(|| SkipReason::OwnCommandPositional(self.name.clone()))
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
    /// Its group is a first-party generated group.
    FirstPartyGroup(String),
    /// Its group is a reserved name.
    ReservedGroup(String),
    /// Its verb is `help`, which clap reserves.
    ReservedVerb,
    /// Its command, or one of its aliases, is another generated
    /// operation's.
    Taken(String),
    /// Its command is a group's name alone, so it would be the group's own
    /// command, but it takes a positional, which would be read as a verb.
    OwnCommandPositional(String),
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
            SkipReason::FirstPartyGroup(group) => write!(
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
            SkipReason::OwnCommandPositional(group) => write!(
                f,
                "`rdm {group}` would be the group `{group}`'s own command, which takes no \
                 positional (it would be read as a verb)"
            ),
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
    /// The operations that are not commands, in registration order: an
    /// executable's, and a built-in's that opts in but cannot be one.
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
    /// The commands `host`'s operations generate beside the `derived` CLI:
    /// first those of the extensions in `builtin` that opt in with a
    /// `command` hint, which take the place of derived commands, then every
    /// other extension's.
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
        let operations = host.operations();
        let first_party = operations.iter().filter(|(extension, spec)| {
            builtin.contains(extension) && spec.hints.command.is_some()
        });
        let executable = operations
            .iter()
            .filter(|(extension, _)| !builtin.contains(extension));
        for &(extension, spec) in first_party.chain(executable) {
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
                first_party: builtin.contains(extension),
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

    /// Whether `name` is a root command already for `op`: a reserved name,
    /// a generated top-level verb (or an alias of one), or — for an
    /// executable's operation — a derived command. A first-party command
    /// takes a derived one's place instead.
    fn root_reason(&self, name: &str, op: &GeneratedOp, derived: &Command) -> Option<SkipReason> {
        if RESERVED_GROUPS.contains(&name) {
            return Some(SkipReason::ReservedGroup(name.to_string()));
        }
        if !op.first_party {
            if self
                .groups
                .iter()
                .any(|group| group.first_party && group.name == name)
            {
                return Some(SkipReason::FirstPartyGroup(name.to_string()));
            }
            if derived.find_subcommand(name).is_some() {
                return Some(SkipReason::DerivedGroup(name.to_string()));
            }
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
    ///
    /// A one-word path that names a generated group of the same party is
    /// that group's own command, whichever is placed first: a group created
    /// after a top-level verb of its name adopts it (reporting it skipped
    /// when it cannot be the group's own command).
    fn place(&mut self, op: GeneratedOp, derived: &Command) -> Result<(), SkipReason> {
        let names = || std::iter::once(&op.shape.verb).chain(op.shape.aliases.iter());
        if op.shape.path.len() == 1 {
            for name in names() {
                if let Some(reason) = self.root_reason(name, &op, derived) {
                    return Err(reason);
                }
            }
            if let Some(group) = self
                .groups
                .iter_mut()
                .find(|group| group.name == op.shape.verb && group.first_party == op.first_party)
            {
                if let Some(reason) = group.own_reason(&op) {
                    return Err(reason);
                }
                group.extensions.insert(op.extension.clone());
                group.own = Some(op);
                return Ok(());
            }
            for name in names() {
                if self.groups.iter().any(|group| &group.name == name) {
                    return Err(SkipReason::Taken(name.clone()));
                }
            }
            self.top.push(op);
            return Ok(());
        }
        let group = op.shape.path[0].clone();
        // A top-level verb of the group's name, placed before the group
        // existed, is the group's own command.
        let adopted = if self.groups.iter().any(|known| known.name == group) {
            None
        } else {
            self.top
                .iter()
                .position(|top| top.shape.verb == group && top.first_party == op.first_party)
                .map(|index| self.top.remove(index))
        };
        let refused = self.root_reason(&group, &op, derived).or_else(|| {
            names()
                .any(|name| name == RESERVED_VERB)
                .then_some(SkipReason::ReservedVerb)
        });
        if let Some(reason) = refused {
            self.top.extend(adopted);
            return Err(reason);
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
            None => {
                let mut created = Group {
                    name: group,
                    first_party: op.first_party,
                    extensions: BTreeSet::from([op.extension.clone()]),
                    own: None,
                    ops: vec![op],
                };
                if let Some(own) = adopted {
                    match created.own_reason(&own) {
                        Some(reason) => self.skipped.push(Skipped {
                            op: own.spec.name.clone(),
                            extension: own.extension.clone(),
                            reason,
                        }),
                        None => {
                            created.extensions.insert(own.extension.clone());
                            created.own = Some(own);
                        }
                    }
                }
                self.groups.push(created);
            }
        }
        Ok(())
    }

    /// Every generated command, as `(operation, "<its words>")`: each
    /// group's own command, then its verbs, then the top-level verbs.
    pub(crate) fn commands(&self) -> impl Iterator<Item = (&GeneratedOp, String)> {
        self.groups
            .iter()
            .flat_map(|group| group.own.iter().chain(group.ops.iter()))
            .chain(self.top.iter())
            .map(|op| (op, op.shape.path.join(" ")))
    }

    /// `derived` with one subcommand per generated group, one per verb
    /// under it, and one per top-level verb, each first-party one in place
    /// of the derived command of its name (listed where that one was).
    pub(crate) fn augment(&self, derived: Command) -> Command {
        let mut command = derived;
        let replace = |command: Command, name: &str, generated: Command| match command
            .find_subcommand(name)
            .map(Command::get_display_order)
        {
            Some(order) => without(command, name).subcommand(generated.display_order(order)),
            None => command.subcommand(generated),
        };
        for group in &self.groups {
            let about = group.about();
            let mut sub = Command::new(group.name.clone()).about(about.clone());
            sub = match &group.own {
                // A group with its own command runs it when no verb follows,
                // and refuses its own arguments before a verb.
                Some(own) => {
                    let sub = with_params(sub, &own.shape).args_conflicts_with_subcommands(true);
                    match &own.shape.about {
                        Some(long) => sub.long_about(format!("{about}\n\n{long}")),
                        None => sub,
                    }
                }
                None => sub.subcommand_required(true).arg_required_else_help(true),
            };
            for op in &group.ops {
                sub = sub.subcommand(verb_command(&op.shape));
            }
            command = if group.first_party {
                replace(command, &group.name, sub)
            } else {
                command.subcommand(sub)
            };
        }
        for op in &self.top {
            command = if op.first_party {
                replace(command, &op.shape.verb, verb_command(&op.shape))
            } else {
                command.subcommand(verb_command(&op.shape))
            };
        }
        command
    }

    /// Whether the surface generates any first-party command.
    pub(crate) fn has_first_party(&self) -> bool {
        self.commands().any(|(op, _)| op.first_party)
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
        let Some((verb, verb_matches)) = sub_matches.subcommand() else {
            return group.own.as_ref().map(|own| (own, sub_matches));
        };
        let op = group.ops.iter().find(|op| op.shape.verb == verb)?;
        Some((op, verb_matches))
    }
}

/// `command` without its subcommand `name`, every other part of it kept:
/// clap has no subcommand removal, so it is rebuilt from its parts — name,
/// help texts, version, settings, arguments and groups, and its other
/// subcommands, in order and unchanged.
pub(crate) fn without(command: Command, name: &str) -> Command {
    let mut rebuilt = Command::new(command.get_name().to_string())
        .display_order(command.get_display_order())
        .subcommand_required(command.is_subcommand_required_set())
        .arg_required_else_help(command.is_arg_required_else_help_set())
        .hide(command.is_hide_set())
        .propagate_version(command.is_propagate_version_set())
        .disable_help_subcommand(command.is_disable_help_subcommand_set())
        .disable_help_flag(command.is_disable_help_flag_set())
        .disable_version_flag(command.is_disable_version_flag_set())
        .args_conflicts_with_subcommands(command.is_args_conflicts_with_subcommands_set())
        .subcommand_negates_reqs(command.is_subcommand_negates_reqs_set())
        .allow_external_subcommands(command.is_allow_external_subcommands_set())
        .next_line_help(command.is_next_line_help_set())
        .flatten_help(command.is_flatten_help_set())
        .aliases(
            command
                .get_aliases()
                .map(str::to_string)
                .collect::<Vec<_>>(),
        )
        .visible_aliases(
            command
                .get_visible_aliases()
                .map(str::to_string)
                .collect::<Vec<_>>(),
        )
        .color(command.get_color())
        .styles(command.get_styles().clone())
        .args(command.get_arguments().cloned())
        .groups(command.get_groups().cloned());
    if let Some(text) = command.get_display_name() {
        rebuilt = rebuilt.display_name(text.to_string());
    }
    if let Some(text) = command.get_bin_name() {
        rebuilt = rebuilt.bin_name(text.to_string());
    }
    if let Some(text) = command.get_version() {
        rebuilt = rebuilt.version(text.to_string());
    }
    if let Some(text) = command.get_long_version() {
        rebuilt = rebuilt.long_version(text.to_string());
    }
    if let Some(text) = command.get_author() {
        rebuilt = rebuilt.author(text.to_string());
    }
    if let Some(text) = command.get_about() {
        rebuilt = rebuilt.about(text.clone());
    }
    if let Some(text) = command.get_long_about() {
        rebuilt = rebuilt.long_about(text.clone());
    }
    if let Some(text) = command.get_before_help() {
        rebuilt = rebuilt.before_help(text.clone());
    }
    if let Some(text) = command.get_before_long_help() {
        rebuilt = rebuilt.before_long_help(text.clone());
    }
    if let Some(text) = command.get_after_help() {
        rebuilt = rebuilt.after_help(text.clone());
    }
    if let Some(text) = command.get_after_long_help() {
        rebuilt = rebuilt.after_long_help(text.clone());
    }
    if let Some(text) = command.get_overridden_usage() {
        rebuilt = rebuilt.override_usage(text.clone());
    }
    if let Some(text) = command.get_next_help_heading() {
        rebuilt = rebuilt.next_help_heading(text.to_string());
    }
    if let Some(text) = command.get_subcommand_help_heading() {
        rebuilt = rebuilt.subcommand_help_heading(text.to_string());
    }
    if let Some(text) = command.get_subcommand_value_name() {
        rebuilt = rebuilt.subcommand_value_name(text.to_string());
    }
    rebuilt.subcommands(
        command
            .get_subcommands()
            .filter(|sub| sub.get_name() != name)
            .cloned(),
    )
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
/// aliases, help, parameters, adapter flags, conflicts and requirements.
fn verb_command(shape: &CommandShape) -> Command {
    let mut verb = Command::new(shape.verb.clone())
        .about(shape.summary.clone())
        .visible_aliases(shape.aliases.clone());
    if let Some(about) = &shape.about {
        verb = verb.long_about(format!("{}\n\n{about}", shape.summary));
    }
    with_params(verb, shape)
}

/// `command` with one generated operation's parameters, adapter flags,
/// conflicts and requirements as its arguments.
fn with_params(command: Command, shape: &CommandShape) -> Command {
    let mut args: Vec<Arg> = shape
        .params
        .iter()
        .map(|param| arg(param, shape.body_input))
        .collect();
    if shape.body_input.edits() {
        args.push(
            Arg::new(flag_id(NO_EDIT_FLAG))
                .long(NO_EDIT_FLAG)
                .action(ArgAction::SetTrue)
                .help("Suppress interactive editor for body content"),
        );
    }
    args.extend(shape.adapter_flags.iter().map(adapter_arg));
    let mut relate = |pairs: &[[Conflicting; 2]], rule: fn(Arg, String) -> Arg| {
        for [a, b] in pairs {
            let (a, b) = (conflict_id(a), conflict_id(b));
            if let Some(arg) = args.iter_mut().find(|arg| arg.get_id() == a.as_str()) {
                *arg = rule(arg.clone(), b);
            }
        }
    };
    relate(&shape.conflicts, Arg::conflicts_with);
    relate(&shape.requires, Arg::requires);
    relate(&shape.required_unless, Arg::required_unless_present);
    // `a` needs at least one of the others: a group of them, which `a`
    // requires.
    let mut groups = Vec::new();
    for (a, others) in &shape.requires_one_of {
        let a = conflict_id(a);
        let group = format!("any:{a}");
        if let Some(arg) = args.iter_mut().find(|arg| arg.get_id() == a.as_str()) {
            *arg = arg.clone().requires(group.clone());
        }
        groups.push(
            ArgGroup::new(group)
                .multiple(true)
                .args(others.iter().map(conflict_id)),
        );
    }
    command.args(args).groups(groups)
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
        AdapterAction::Ignored | AdapterAction::Numbered { .. } | AdapterAction::Value { .. } => {
            arg.action(ArgAction::SetTrue)
        }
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
    if param.hyphen_values {
        arg = arg.allow_hyphen_values(true);
    }
    if let Some(short) = param.short {
        arg = arg.short(short);
    }
    // A variable that yields to a conflicting argument is read after
    // parsing ([`raw_values`]): clap would count it as given.
    if let Some(var) = param.env.as_ref().filter(|_| !param.env_yields) {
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
        BodyInput::FlagOrEditor => Some("else written in an editor; stdin is never read"),
    };
    let help = match (param.source, suffix, &param.help) {
        (ParamSource::Body, Some(suffix), Some(help)) => Some(format!("{help} ({suffix})")),
        (ParamSource::Body, Some(suffix), None) => Some(format!("The body ({suffix})")),
        (_, _, help) => help.clone(),
    };
    let help = match param.env.as_ref().filter(|_| param.env_yields) {
        Some(var) => Some(match help {
            Some(help) => format!("{help} [env: {var}]"),
            None => format!("[env: {var}]"),
        }),
        None => help,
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
    if shape.body_input.edits() && matches.get_flag(&flag_id(NO_EDIT_FLAG)) {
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

/// The raw value of each parameter the command line gave, by property —
/// and, for a parameter whose env default yields to a conflicting argument
/// ([`Param::env_yields`]), its variable's value when neither it nor any
/// parameter it conflicts with was given and the variable is set and not
/// empty.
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
    let given = |id: &str| matches.value_source(id) == Some(clap::parser::ValueSource::CommandLine);
    for param in shape.params.iter().filter(|param| param.env_yields) {
        let Some(var) = &param.env else { continue };
        let partners = shape.conflicts.iter().filter_map(|[a, b]| {
            let me = Conflicting::Property(param.property.clone());
            if *a == me {
                Some(b)
            } else if *b == me {
                Some(a)
            } else {
                None
            }
        });
        if given(&id(param)) || partners.map(conflict_id).any(|partner| given(&partner)) {
            continue;
        }
        if let Some(value) = std::env::var(var).ok().filter(|value| !value.is_empty()) {
            raw.insert(param.property.clone(), Raw::Values(vec![value]));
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
    let Some((op, _)) = surface.matched(&matches) else {
        return crate::Parsed::Derived(matches);
    };
    // A first-party command is handed the built-in host whichever way it was
    // parsed; [`Invoked::run`] replaces it when the command writes or shows
    // the fields trusted executables contribute.
    let host = if op.first_party {
        crate::extensions::builtin_host()
    } else {
        host
    };
    crate::Parsed::Generated(Box::new(Invoked {
        host,
        surface,
        matches,
        global: Some(global),
    }))
}

/// The first-party commands — the built-in operations that opt in — over
/// the derived CLI, built from the built-in host alone: what every command
/// line is parsed against ([`Surface::augment`]) before any trusted
/// executable is considered.
pub(crate) fn first_party() -> (ExtensionHost<'static>, Surface) {
    let host = crate::extensions::builtin_host();
    let surface = Surface::new(&host, &Cli::command(), &crate::extensions::builtin_names());
    (host, surface)
}

/// The command line `matches`, parsed against `surface`'s augmented CLI:
/// the first-party command it chose, ready to run — on `host` (the built-in
/// one), unless [`Invoked::run`] chooses another — or the derived command's
/// matches.
pub(crate) fn first_party_parsed(
    host: ExtensionHost<'static>,
    surface: Surface,
    matches: ArgMatches,
) -> crate::Parsed {
    if surface.matched(&matches).is_none() {
        return crate::Parsed::Derived(matches);
    }
    crate::Parsed::Generated(Box::new(Invoked {
        host,
        surface,
        matches,
        global: None,
    }))
}

/// A generated command the command line chose, ready to run.
pub(crate) struct Invoked {
    host: ExtensionHost<'static>,
    surface: Surface,
    matches: ArgMatches,
    /// The global config the parse read; `None` for a first-party command
    /// parsed without it, which reads it as a derived command does.
    global: Option<GlobalConfig>,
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
        let global = global.unwrap_or_else(crate::paths::load_global_config);
        // Whether `host` holds the trusted executables, and so answers for the
        // extensions the repo requires: an executable's command always runs on
        // the full host.
        let mut on_full_host = !op.first_party;
        if op.first_party {
            // A command that writes runs on the full host, so its events reach
            // the trusted executables that subscribe to them, and the fields
            // they contribute are checked; so does a host operation, for
            // `repo.commit`'s `post-commit`. An executable whose manifest is
            // cached starts only for an event it subscribes to. One that only
            // shows contributed fields needs no more than those.
            let other = if op.spec.mutates || op.extension == rdm_host::RepoExtension::NAME {
                let full = crate::extensions::trusted_host(&global);
                on_full_host = full.is_some();
                full
            } else if op.shows_contributed_fields() {
                crate::extensions::fields_host(&global)
            } else {
                None
            };
            if let Some(other) = other {
                if op.spec.mutates {
                    crate::extensions::warn_unregistered(&other, &global);
                }
                host = other;
            }
        }
        let invocation = crate::commands::generated::Invocation {
            raw: raw_values(&op.shape, verb_matches),
            adapter_flags: adapter_values(&op.shape, verb_matches),
            root: matches.get_one::<PathBuf>("root").cloned(),
            format: matches.get_one::<OutputFormat>("format").copied(),
        };
        crate::commands::generated::run(&mut host, on_full_host, op, invocation, &global, &surface)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rdm_devtools::ext_fixture::{Scenario, ScenarioExtension};
    use rdm_host::semver::{Version, VersionReq};
    use rdm_host::{
        AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, Manifest,
    };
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
        assert!(names.iter().any(|name| name == "info"));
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
                routes: Vec::new(),
                assets: Vec::new(),
                slots: Vec::new(),
                fields: Vec::new(),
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
                "info.extra",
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
        for op in ["info.extra", "init.me"] {
            assert!(matches!(skipped[op], SkipReason::DerivedGroup(_)), "{op}");
        }
        assert!(!skipped.contains_key("zz.fine"));
        // Built-in operations — the kernel's here — are never generated, nor
        // reported.
        assert!(skipped.keys().all(|op| !op.starts_with("doc.")));
        let message = surface
            .skipped
            .iter()
            .find(|skipped| skipped.op == "info.extra")
            .unwrap()
            .to_string();
        assert!(message.contains("rdm info"), "{message}");
        assert!(
            message.contains("rdm op call info.extra --input"),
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

    #[test]
    fn a_groups_own_command_runs_with_no_verb_whichever_is_placed_first() {
        use clap::error::ErrorKind;
        let own = |name: &str, path: &str, hints: AdapterHints| {
            spec(
                name,
                object(json!({ "since": { "type": "string" }, "x": {} }), &[]),
                hints.command(CommandHint::default().path(&[path])),
            )
        };
        let verb = |name: &str| spec(name, object(json!({}), &[]), AdapterHints::default());
        let host = host_of(vec![Box::new(Specs(
            "zz".to_string(),
            vec![
                // The group first, then its own command, then a second one.
                verb("zz.report"),
                own("zz.read", "zz", AdapterHints::default()),
                own("zz.again", "zz", AdapterHints::default()),
                // Its own command first: the group adopts it.
                own("yy.read", "yy", AdapterHints::default()),
                verb("yy.report"),
                // An own command with a positional, before and after its
                // group.
                own("ww.pos", "ww", AdapterHints::default().positional(&["x"])),
                verb("ww.go"),
                verb("vv.go"),
                own("vv.pos", "vv", AdapterHints::default().positional(&["x"])),
            ],
        ))]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &BTreeSet::from(["kernel"]));
        let skipped: BTreeMap<&str, &SkipReason> = surface
            .skipped
            .iter()
            .map(|skipped| (skipped.op.as_str(), &skipped.reason))
            .collect();
        assert_eq!(skipped.len(), 3, "{:?}", skipped.keys());
        assert!(matches!(skipped["zz.again"], SkipReason::Taken(_)));
        for op in ["ww.pos", "vv.pos"] {
            assert!(
                matches!(skipped[op], SkipReason::OwnCommandPositional(_)),
                "{op}"
            );
        }
        let commands: BTreeMap<String, String> = surface
            .commands()
            .map(|(op, words)| (words, op.spec.name.clone()))
            .collect();
        for (words, op) in [
            ("zz", "zz.read"),
            ("zz report", "zz.report"),
            ("yy", "yy.read"),
            ("yy report", "yy.report"),
            ("ww go", "ww.go"),
            ("vv go", "vv.go"),
        ] {
            assert_eq!(commands.get(words).map(String::as_str), Some(op), "{words}");
        }
        assert!(!commands.contains_key("ww") && !commands.contains_key("vv"));

        let augmented = surface.augment(derived);
        augmented.clone().debug_assert();
        let parse = |args: &[&str]| {
            augmented
                .clone()
                .try_get_matches_from(std::iter::once("rdm").chain(args.iter().copied()))
        };
        for group in ["zz", "yy"] {
            let matches = parse(&[group, "--since", "s"]).unwrap();
            let (op, own) = surface.matched(&matches).unwrap();
            assert_eq!(op.spec.name, format!("{group}.read"));
            assert_eq!(
                op.shape.input(&raw_values(&op.shape, own)).unwrap(),
                json!({ "since": "s" })
            );
            let matches = parse(&[group]).unwrap();
            assert_eq!(
                surface.matched(&matches).unwrap().0.spec.name,
                format!("{group}.read")
            );
            let matches = parse(&[group, "report"]).unwrap();
            assert_eq!(
                surface.matched(&matches).unwrap().0.spec.name,
                format!("{group}.report")
            );
            // Its own flags are refused before a verb.
            assert_eq!(
                parse(&[group, "--since", "s", "report"])
                    .unwrap_err()
                    .kind(),
                ErrorKind::ArgumentConflict
            );
        }
        // A group with no own command still needs a verb.
        assert!(parse(&["ww"]).is_err());
        assert_eq!(
            surface
                .spell("zz.read", &json!({ "since": "s" }))
                .as_deref(),
            Some("rdm zz --since s")
        );
    }

    #[test]
    fn an_env_default_that_yields_is_read_only_without_its_conflicts() {
        const VAR: &str = "RDM_GENERATED_TEST_YIELDING_SESSION";
        let cost = spec(
            "zz.cost",
            object(
                json!({
                    "session": { "type": "string", "description": "The session" },
                    "run": { "type": "string" }
                }),
                &[],
            ),
            AdapterHints::default()
                .env("session", VAR)
                .conflict("session", "run"),
        );
        let host = host_of(vec![Box::new(Specs("zz".to_string(), vec![cost]))]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &crate::extensions::builtin_names());
        let augmented = surface.augment(derived);
        augmented.clone().debug_assert();
        let input = |args: &[&str]| {
            let matches = augmented
                .clone()
                .try_get_matches_from(["rdm", "zz", "cost"].iter().chain(args))
                .unwrap();
            let (op, verb) = surface.matched(&matches).unwrap();
            op.shape.input(&raw_values(&op.shape, verb)).unwrap()
        };
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::set_var(VAR, "from-env") };
        assert_eq!(input(&[]), json!({ "session": "from-env" }));
        assert_eq!(input(&["--run", "r"]), json!({ "run": "r" }));
        assert_eq!(input(&["--session", "s"]), json!({ "session": "s" }));
        // SAFETY: as above.
        unsafe { std::env::set_var(VAR, "") };
        assert_eq!(input(&[]), json!({}));
        // SAFETY: as above.
        unsafe { std::env::remove_var(VAR) };
        assert_eq!(input(&[]), json!({}));
        // Both given is still a conflict.
        assert!(
            augmented
                .clone()
                .try_get_matches_from(["rdm", "zz", "cost", "--session", "s", "--run", "r"])
                .is_err()
        );
        let help = help_of(
            augmented
                .find_subcommand("zz")
                .unwrap()
                .find_subcommand("cost")
                .unwrap(),
        );
        assert!(
            help.contains(&format!("The session [env: {VAR}]")),
            "{help}"
        );
    }

    #[test]
    fn a_flag_or_editor_body_hyphen_values_and_requires_one_of_satisfy_clap() {
        use clap::error::ErrorKind;
        let comment = spec(
            "zz.comment",
            object(
                json!({
                    "quote": { "type": "string" },
                    "line": { "type": "string" },
                    "mode": { "type": "string" },
                    "body": { "type": "string" }
                }),
                &[],
            ),
            AdapterHints::default()
                .body("body", BodyInput::FlagOrEditor)
                .flag("body", FlagHint::default().hyphen_values())
                .flag("quote", FlagHint::default().hyphen_values())
                .requires_one_of("mode", &["quote", "line"]),
        );
        let host = host_of(vec![Box::new(Specs("zz".to_string(), vec![comment]))]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &crate::extensions::builtin_names());
        let augmented = surface.augment(derived);
        augmented.clone().debug_assert();
        let parse = |args: &[&str]| {
            augmented
                .clone()
                .try_get_matches_from(["rdm", "zz", "comment"].iter().chain(args))
        };
        // A value starting with `-` is the flag's one value.
        let matches = parse(&["--quote", "-q", "--body", "- a list", "--no-edit"]).unwrap();
        let (op, verb) = surface.matched(&matches).unwrap();
        assert_eq!(
            op.shape.input(&raw_values(&op.shape, verb)).unwrap(),
            json!({ "quote": "-q", "body": "- a list" })
        );
        assert_eq!(
            adapter_values(&op.shape, verb),
            BTreeMap::from([("no-edit".to_string(), None)])
        );
        // `--line` takes no hyphen value.
        assert!(parse(&["--line", "-1"]).is_err());
        // `--mode` needs `--quote` or `--line`.
        assert_eq!(
            parse(&["--mode", "m"]).unwrap_err().kind(),
            ErrorKind::MissingRequiredArgument
        );
        parse(&["--mode", "m", "--quote", "q"]).unwrap();
        parse(&["--mode", "m", "--line", "1"]).unwrap();
        parse(&["--mode", "m", "--line", "1", "--quote", "q"]).unwrap();
        parse(&["--quote", "q"]).unwrap();
        let generated = augmented.find_subcommand("zz").unwrap();
        let help = help_of(generated.find_subcommand("comment").unwrap());
        assert!(help.contains("stdin is never read"), "{help}");
    }

    #[test]
    fn an_editor_bodys_no_edit_may_require_another_argument() {
        use clap::error::ErrorKind;
        let host = host_of(vec![Box::new(ScenarioExtension::new(Scenario::new(
            "acme",
        )))]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &crate::extensions::builtin_names());
        let augmented = surface.augment(derived);
        augmented.clone().debug_assert();
        let parse = |args: &[&str]| {
            augmented
                .clone()
                .try_get_matches_from(["rdm", "acme", "fold"].iter().chain(args))
        };
        for alone in [&["--no-edit"][..], &["--body", "b"][..]] {
            assert_eq!(
                parse(alone).unwrap_err().kind(),
                ErrorKind::MissingRequiredArgument,
                "{alone:?}"
            );
        }
        let matches = parse(&["--into", "i", "--no-edit", "--body", "b"]).unwrap();
        let (op, verb) = surface.matched(&matches).unwrap();
        assert_eq!(
            op.shape.input(&raw_values(&op.shape, verb)).unwrap(),
            json!({ "into": "i", "body": "b" })
        );
        assert_eq!(
            adapter_values(&op.shape, verb),
            BTreeMap::from([("no-edit".to_string(), None)])
        );
        parse(&[]).unwrap();
    }

    /// The help `command` renders, as text.
    fn help_of(command: &Command) -> String {
        command.clone().render_long_help().to_string()
    }

    #[test]
    fn without_removes_one_subcommand_and_keeps_the_rest() {
        let derived = Cli::command();
        let rebuilt = without(Cli::command(), "init");
        assert!(rebuilt.find_subcommand("init").is_none());
        rebuilt.clone().debug_assert();
        // The root's help loses only the removed command's line.
        let kept: Vec<String> = help_of(&derived)
            .lines()
            .filter(|line| !line.trim_start().starts_with("init "))
            .map(str::to_string)
            .collect();
        let after: Vec<String> = help_of(&rebuilt).lines().map(str::to_string).collect();
        assert_eq!(after, kept);
        assert_eq!(rebuilt.get_version(), derived.get_version());
        // Every other command is unchanged.
        for sub in derived
            .get_subcommands()
            .filter(|sub| sub.get_name() != "init")
        {
            let same = rebuilt.find_subcommand(sub.get_name()).unwrap();
            assert_eq!(help_of(same), help_of(sub), "{}", sub.get_name());
        }
    }

    /// A built-in extension `fake`: `fake.init` placed at `rdm init`,
    /// `session.peek` at `rdm session peek` (a whole derived group's place),
    /// `fake.go` at `rdm fake go`, and `fake.quiet`, which opts out.
    fn fake_builtin() -> Specs {
        let hinted = |name: &str, command: CommandHint| {
            spec(
                name,
                object(json!({}), &[]),
                AdapterHints::default().command(command),
            )
        };
        Specs(
            "fake".to_string(),
            vec![
                hinted("fake.init", CommandHint::default().path(&["init"])),
                hinted("session.peek", CommandHint::default()),
                hinted("fake.go", CommandHint::default()),
                spec(
                    "fake.quiet",
                    object(json!({}), &[]),
                    AdapterHints::default(),
                ),
            ],
        )
    }

    #[test]
    fn a_first_party_command_takes_the_place_of_the_derived_one() {
        let host = host_of(vec![
            Box::new(fake_builtin()),
            Box::new(Specs(
                "acme".to_string(),
                vec![
                    spec("fake.more", object(json!({}), &[]), AdapterHints::default()),
                    spec(
                        "session.more",
                        object(json!({}), &[]),
                        AdapterHints::default(),
                    ),
                    spec("acme.ok", object(json!({}), &[]), AdapterHints::default()),
                ],
            )),
        ]);
        let derived = Cli::command();
        let surface = Surface::new(&host, &derived, &BTreeSet::from(["kernel", "fake"]));
        let commands: BTreeMap<String, (String, bool)> = surface
            .commands()
            .map(|(op, command)| (command, (op.spec.name.clone(), op.first_party)))
            .collect();
        assert_eq!(
            commands,
            BTreeMap::from([
                ("init".to_string(), ("fake.init".to_string(), true)),
                (
                    "session peek".to_string(),
                    ("session.peek".to_string(), true),
                ),
                ("fake go".to_string(), ("fake.go".to_string(), true)),
                ("acme ok".to_string(), ("acme.ok".to_string(), false)),
            ])
        );
        assert!(surface.has_first_party());
        // An executable never extends a first-party group, nor a derived one.
        let skipped: BTreeMap<&str, &SkipReason> = surface
            .skipped
            .iter()
            .map(|skipped| (skipped.op.as_str(), &skipped.reason))
            .collect();
        assert_eq!(skipped.len(), 2, "{:?}", skipped.keys());
        assert!(matches!(
            skipped["fake.more"],
            SkipReason::FirstPartyGroup(_)
        ));
        assert!(matches!(
            skipped["session.more"],
            SkipReason::FirstPartyGroup(_)
        ));

        let augmented = surface.augment(Cli::command());
        augmented.clone().debug_assert();
        let named = |name: &str| {
            augmented
                .get_subcommands()
                .filter(|sub| sub.get_name() == name)
                .count()
        };
        assert_eq!(named("init"), 1);
        assert_eq!(named("session"), 1);
        let init = augmented.find_subcommand("init").unwrap();
        assert_eq!(init.get_about().unwrap().to_string(), "fake.init summary");
        assert_eq!(
            init.get_display_order(),
            derived.find_subcommand("init").unwrap().get_display_order()
        );
        let peek: Vec<&str> = augmented
            .find_subcommand("session")
            .unwrap()
            .get_subcommands()
            .map(Command::get_name)
            .collect();
        assert_eq!(peek, ["peek"]);
        // A derived command no first-party one replaces is unchanged.
        for sub in derived
            .get_subcommands()
            .filter(|sub| !["init", "session"].contains(&sub.get_name()))
        {
            let same = augmented.find_subcommand(sub.get_name()).unwrap();
            assert_eq!(help_of(same), help_of(sub), "{}", sub.get_name());
        }

        // The command line reaches the first-party command, not the derived.
        let matches = augmented
            .clone()
            .try_get_matches_from(["rdm", "init"])
            .unwrap();
        let (op, _) = surface.matched(&matches).unwrap();
        assert_eq!(op.spec.name, "fake.init");
        assert!(op.first_party);
        let matches = augmented
            .clone()
            .try_get_matches_from(["rdm", "info"])
            .unwrap();
        assert!(surface.matched(&matches).is_none());
        assert!(
            augmented
                .clone()
                .try_get_matches_from(["rdm", "session", "id"])
                .is_err()
        );
        assert!(!wants_generated(&os(&["init"]), &augmented));
    }

    #[test]
    fn every_builtin_operation_with_a_command_hint_shapes() {
        let host = crate::extensions::host(&GlobalConfig::default());
        let builtin = crate::extensions::builtin_names();
        let surface = Surface::new(&host, &Cli::command(), &builtin);
        let failed: Vec<String> = surface
            .skipped
            .iter()
            .filter(|skipped| builtin.contains(skipped.extension.as_str()))
            .map(ToString::to_string)
            .collect();
        assert!(failed.is_empty(), "{failed:#?}");
        let hinted = host
            .operations()
            .into_iter()
            .filter(|(extension, spec)| {
                builtin.contains(extension)
                    && spec.hints.command.as_ref().is_some_and(|command| {
                        command.path.as_ref().is_none_or(|path| !path.is_empty())
                    })
            })
            .count();
        assert_eq!(
            surface.commands().filter(|(op, _)| op.first_party).count(),
            hinted
        );
        surface.augment(Cli::command()).debug_assert();
    }

    #[cfg(feature = "ext-tasks")]
    #[test]
    fn every_task_command_is_generated_by_the_tasks_extension() {
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        let group = augmented.find_subcommand("task").unwrap();
        let verbs: Vec<&str> = group.get_subcommands().map(Command::get_name).collect();
        assert!(!verbs.is_empty());
        for verb in verbs {
            let command = format!("task {verb}");
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "tasks"),
                "rdm {command}"
            );
        }
    }

    #[cfg(feature = "ext-roadmaps")]
    #[test]
    fn every_roadmap_command_is_generated_by_the_roadmaps_extension() {
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        let group = augmented.find_subcommand("roadmap").unwrap();
        let verbs: Vec<&str> = group.get_subcommands().map(Command::get_name).collect();
        assert!(!verbs.is_empty());
        for verb in verbs {
            let command = format!("roadmap {verb}");
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "roadmaps"),
                "rdm {command}"
            );
        }
    }

    /// What a user can observe of `arg`, as one line: how it is named
    /// (`--<long>`, or `#<index>` for a positional), whether it is required,
    /// how many values it takes, whether it repeats, how its values split,
    /// whether a value may start with `-`, its default and the values it
    /// accepts.
    #[cfg(any(
        feature = "ext-tasks",
        feature = "ext-roadmaps",
        feature = "ext-plans",
        feature = "ext-reviews",
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees",
        feature = "git"
    ))]
    fn arg_fact(arg: &Arg) -> String {
        let mut fact = arg
            .get_long()
            .map(|long| format!("--{long}"))
            .or_else(|| arg.get_index().map(|index| format!("#{index}")))
            .unwrap_or_default();
        if let Some(short) = arg.get_short() {
            fact.push_str(&format!(" short -{short}"));
        }
        if arg.is_required_set() {
            fact.push_str(" required");
        }
        if takes_value(arg) {
            let range = arg.get_num_args().expect("a built argument's arity");
            let arity = match (range.min_values(), range.max_values()) {
                (min, max) if min == max => format!(" takes {min}"),
                (min, usize::MAX) => format!(" takes {min}.."),
                (min, max) => format!(" takes {min}..={max}"),
            };
            fact.push_str(&arity);
            if matches!(arg.get_action(), ArgAction::Append) {
                fact.push_str(" repeatable");
            }
            if let Some(delimiter) = arg.get_value_delimiter() {
                fact.push_str(&format!(" split '{delimiter}'"));
            }
            if arg.is_allow_hyphen_values_set() {
                fact.push_str(" hyphen-values");
            }
            for default in arg.get_default_values() {
                fact.push_str(&format!(" default {}", default.to_string_lossy()));
            }
            let accepted: Vec<String> = arg
                .get_possible_values()
                .iter()
                .map(|value| value.get_name().to_string())
                .collect();
            if !accepted.is_empty() {
                fact.push_str(&format!(" one of {}", accepted.join("|")));
            }
        }
        fact
    }

    /// The interface of the built `verb` command: one [`arg_fact`] line per
    /// argument but the global ones and `--help`, sorted, then one `a × b`
    /// line per conflicting pair.
    #[cfg(any(
        feature = "ext-tasks",
        feature = "ext-roadmaps",
        feature = "ext-plans",
        feature = "ext-reviews",
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees",
        feature = "ext-agent-config",
        feature = "git"
    ))]
    fn interface_of(verb: &Command) -> Vec<String> {
        let own = |arg: &&Arg| !arg.is_global_set() && arg.get_long() != Some("help");
        let mut facts: Vec<String> = verb.get_arguments().filter(own).map(arg_fact).collect();
        facts.sort();
        let key = |arg: &Arg| {
            arg_fact(arg)
                .split(' ')
                .next()
                .unwrap_or_default()
                .to_string()
        };
        let mut conflicts: BTreeSet<String> = BTreeSet::new();
        for arg in verb.get_arguments().filter(own) {
            for other in verb.get_arg_conflicts_with(arg) {
                let (a, b) = (key(arg), key(other));
                let (a, b) = if a < b { (a, b) } else { (b, a) };
                conflicts.insert(format!("{a} × {b}"));
            }
        }
        facts.extend(conflicts);
        facts
    }

    /// The interface every `rdm task` command had as a derived command, which
    /// the generated ones keep: see [`interface_of`]. `--fingerprint` is the
    /// one flag no derived command had.
    #[cfg(feature = "ext-tasks")]
    const TASK_INTERFACE: &[(&str, &[&str])] = &[
        (
            "create",
            &[
                "#1 required takes 1",
                "--body takes 1",
                "--fingerprint takes 1 repeatable",
                "--no-edit",
                "--no-plan-review",
                "--priority takes 1 default medium one of low|medium|high|critical",
                "--project takes 1",
                "--tags takes 1 repeatable split ','",
                "--title takes 1",
            ],
        ),
        ("history", &["#1 required takes 1", "--project takes 1"]),
        (
            "list",
            &[
                "--active",
                "--priority takes 1 one of low|medium|high|critical",
                "--project takes 1",
                "--status takes 1 one of open|in-progress|needs-review|reviewed|done|blocked|wont-fix|all",
                "--tag takes 1 repeatable",
                "--active × --status",
            ],
        ),
        (
            "merge",
            &[
                "#1 required takes 1",
                "--from required takes 1.. repeatable split ','",
                "--no-edit",
                "--project takes 1",
            ],
        ),
        (
            "show",
            &[
                "#1 required takes 1",
                "--at takes 1",
                "--no-body",
                "--numbered",
                "--project takes 1",
                "--no-body × --numbered",
            ],
        ),
        (
            "update",
            &[
                "#1 required takes 1",
                "--add-tag takes 1 repeatable split ','",
                "--base takes 1",
                "--body takes 1",
                "--clear-body",
                "--clear-reason",
                "--commit takes 1",
                "--expected-branch takes 1",
                "--expected-head takes 1",
                "--no-code",
                "--no-edit",
                "--override-gate takes 1",
                "--priority takes 1 one of low|medium|high|critical",
                "--project takes 1",
                "--reason takes 1",
                "--remove-tag takes 1 repeatable split ','",
                "--source takes 1",
                "--start-commit takes 1",
                "--status takes 1 one of open|in-progress|needs-review|reviewed|done|blocked|wont-fix",
                "--tags takes 1 repeatable split ','",
                "--title takes 1",
                "--add-tag × --tags",
                "--body × --clear-body",
                "--clear-reason × --reason",
                "--remove-tag × --tags",
            ],
        ),
    ];

    /// The generated `rdm <group>` commands, built.
    #[cfg(any(
        feature = "ext-tasks",
        feature = "ext-roadmaps",
        feature = "ext-plans",
        feature = "ext-reviews",
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees"
    ))]
    fn generated_group(group: &str) -> Command {
        let (_, surface) = first_party();
        let mut augmented = surface.augment(Cli::command());
        augmented.build();
        augmented.find_subcommand(group).unwrap().clone()
    }

    /// Asserts that the built `rdm <name>` group has exactly the verbs of
    /// `expected`, each with its interface ([`interface_of`]).
    #[cfg(any(
        feature = "ext-tasks",
        feature = "ext-roadmaps",
        feature = "ext-plans",
        feature = "ext-reviews",
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees",
        feature = "git"
    ))]
    fn assert_interface<V: AsRef<str>, F: AsRef<str>>(
        name: &str,
        group: &Command,
        expected: &[(V, Vec<F>)],
    ) {
        let verbs: BTreeSet<&str> = group
            .get_subcommands()
            .map(Command::get_name)
            .filter(|name| *name != "help")
            .collect();
        let pinned: BTreeSet<&str> = expected.iter().map(|(verb, _)| verb.as_ref()).collect();
        assert_eq!(verbs, pinned, "rdm {name}");
        for (verb, facts) in expected {
            let verb = verb.as_ref();
            let actual = interface_of(group.find_subcommand(verb).unwrap());
            let facts: Vec<&str> = facts.iter().map(AsRef::as_ref).collect();
            assert_eq!(actual, facts, "{name} {verb}: {actual:#?}");
        }
    }

    /// Asserts that each top-level verb of `expected` is a command of the
    /// built `root` with its interface ([`interface_of`]); the root's other
    /// verbs are not checked.
    #[cfg(any(
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-roadmaps",
        feature = "ext-agent-config",
        feature = "git"
    ))]
    fn assert_top_level_interface<V: AsRef<str>, F: AsRef<str>>(
        root: &Command,
        expected: &[(V, Vec<F>)],
    ) {
        for (verb, facts) in expected {
            let verb = verb.as_ref();
            let command = root
                .find_subcommand(verb)
                .unwrap_or_else(|| panic!("rdm {verb}"));
            let actual = interface_of(command);
            let facts: Vec<&str> = facts.iter().map(AsRef::as_ref).collect();
            assert_eq!(actual, facts, "{verb}: {actual:#?}");
        }
    }

    /// Asserts that the built `rdm <group>` has, as its own command's
    /// arguments, exactly `facts` ([`interface_of`] of the group itself).
    #[cfg(any(
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees"
    ))]
    fn assert_own_interface<F: AsRef<str>>(root: &Command, group: &str, facts: &[F]) {
        let command = root
            .find_subcommand(group)
            .unwrap_or_else(|| panic!("rdm {group}"));
        let actual = interface_of(command);
        let facts: Vec<&str> = facts.iter().map(AsRef::as_ref).collect();
        assert_eq!(actual, facts, "rdm {group}: {actual:#?}");
    }

    /// The augmented `rdm` command, built.
    #[cfg(any(
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-roadmaps",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees",
        feature = "ext-agent-config",
        feature = "git"
    ))]
    fn generated_root() -> Command {
        let (_, surface) = first_party();
        let mut augmented = surface.augment(Cli::command());
        augmented.build();
        augmented
    }

    /// What one argv comes to on the `root` command: each argument the
    /// command line gave, by how a user names it (`--<long>`, or `#<index>`
    /// for a positional), with how many values it took — or the kind of
    /// clap error that refuses it.
    #[cfg(any(
        feature = "ext-roadmaps",
        feature = "ext-reviews",
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees",
        feature = "ext-agent-config",
        feature = "git"
    ))]
    type Probed = Result<Vec<(String, usize)>, clap::error::ErrorKind>;

    /// [`Probed`] for each of `argvs` on `root`.
    #[cfg(any(
        feature = "ext-roadmaps",
        feature = "ext-reviews",
        feature = "ext-links",
        feature = "ext-search",
        feature = "ext-runs",
        feature = "ext-models",
        feature = "ext-projects",
        feature = "ext-worktrees",
        feature = "ext-agent-config",
        feature = "git"
    ))]
    fn probe(root: &Command, argvs: &[&[&str]]) -> Vec<Probed> {
        let mut built = root.clone();
        built.build();
        argvs
            .iter()
            .map(|argv| {
                let matches = root
                    .clone()
                    .try_get_matches_from(std::iter::once("rdm").chain(argv.iter().copied()))
                    .map_err(|err| err.kind())?;
                let (mut matches, mut command) = (&matches, &built);
                while let Some((name, sub)) = matches.subcommand() {
                    matches = sub;
                    command = command.find_subcommand(name).unwrap();
                }
                let mut given: Vec<(String, usize)> = command
                    .get_arguments()
                    .filter(|arg| {
                        matches.value_source(arg.get_id().as_str())
                            == Some(clap::parser::ValueSource::CommandLine)
                    })
                    .map(|arg| {
                        let count = matches
                            .get_raw(arg.get_id().as_str())
                            .map_or(0, |values| values.count());
                        let name = arg
                            .get_long()
                            .map(|long| format!("--{long}"))
                            .or_else(|| arg.get_index().map(|index| format!("#{index}")))
                            .unwrap_or_default();
                        (name, count)
                    })
                    .collect();
                given.sort();
                Ok(given)
            })
            .collect()
    }

    #[cfg(feature = "ext-roadmaps")]
    #[test]
    fn every_phase_command_is_generated_by_the_roadmaps_extension() {
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        let group = augmented.find_subcommand("phase").unwrap();
        let verbs: Vec<&str> = group.get_subcommands().map(Command::get_name).collect();
        assert!(!verbs.is_empty());
        for verb in verbs {
            let command = format!("phase {verb}");
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "roadmaps"),
                "rdm {command}"
            );
        }
    }

    #[cfg(feature = "ext-links")]
    #[test]
    fn every_link_command_is_generated_by_the_links_extension() {
        let (_, surface) = first_party();
        let root = generated_root();
        let mut commands: Vec<String> = ["link", "migrate"]
            .iter()
            .flat_map(|group| {
                root.find_subcommand(group)
                    .unwrap()
                    .get_subcommands()
                    .map(Command::get_name)
                    .filter(|verb| *verb != "help")
                    .map(move |verb| format!("{group} {verb}"))
                    .collect::<Vec<_>>()
            })
            .collect();
        commands.push("backlinks".to_string());
        assert_eq!(
            commands,
            [
                "link check",
                "link list",
                "link resolve",
                "migrate links",
                "backlinks"
            ]
        );
        for command in commands {
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "links"),
                "rdm {command}"
            );
        }
    }

    /// What `interface_of` cannot see of the link commands: which argument
    /// a command needs.
    #[cfg(feature = "ext-links")]
    const LINK_PROBES: &[&[&str]] = &[
        &["link", "check"],
        &["link", "check", "--on", "task/t"],
        &["link", "list"],
        &["link", "resolve"],
        &["backlinks"],
        &["migrate", "links", "--dry-run"],
    ];

    /// The interface every `rdm link` and `rdm migrate` command, and `rdm
    /// backlinks`, had as a derived command, which the generated ones keep:
    /// see [`interface_of`].
    #[cfg(feature = "ext-links")]
    const LINK_INTERFACE: &[(&str, &str, &[&str])] = &[
        ("link", "check", &["--on takes 1", "--project takes 1"]),
        (
            "link",
            "list",
            &["--on required takes 1", "--project takes 1"],
        ),
        (
            "link",
            "resolve",
            &["#1 required takes 1", "--project takes 1"],
        ),
        ("migrate", "links", &["--dry-run"]),
        (
            "",
            "backlinks",
            &["#1 required takes 1", "--project takes 1"],
        ),
    ];

    #[cfg(feature = "ext-links")]
    #[test]
    fn every_link_command_keeps_its_interface() {
        use clap::error::ErrorKind::MissingRequiredArgument;
        let pinned = |group: &str| -> Vec<(&str, Vec<&str>)> {
            LINK_INTERFACE
                .iter()
                .filter(|(g, _, _)| *g == group)
                .map(|(_, verb, facts)| (*verb, facts.to_vec()))
                .collect()
        };
        for group in ["link", "migrate"] {
            assert_interface(group, &generated_group(group), &pinned(group));
        }
        assert_top_level_interface(&generated_root(), &pinned(""));
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), LINK_PROBES),
            [
                given(&[]),
                given(&[("--on", 1)]),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                given(&[("--dry-run", 1)]),
            ]
        );
    }

    #[cfg(feature = "ext-search")]
    #[test]
    fn every_search_command_is_generated_by_the_search_extension() {
        let (_, surface) = first_party();
        let root = generated_root();
        let mut commands: Vec<String> = ["backlog", "tag"]
            .iter()
            .flat_map(|group| {
                root.find_subcommand(group)
                    .unwrap()
                    .get_subcommands()
                    .map(Command::get_name)
                    .filter(|verb| *verb != "help")
                    .map(move |verb| format!("{group} {verb}"))
                    .collect::<Vec<_>>()
            })
            .collect();
        commands.push("search".to_string());
        assert_eq!(commands, ["backlog report", "tag list", "search"]);
        for command in commands {
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "search"),
                "rdm {command}"
            );
        }
    }

    /// What `interface_of` cannot see of the search commands: how many
    /// values a list flag's argument splits into, and which values a flag
    /// refuses.
    #[cfg(feature = "ext-search")]
    const SEARCH_PROBES: &[&[&str]] = &[
        &["search", ""],
        &["search", "q", "--type", "roadmap,task"],
        &["search", "q", "--type", "task", "--type", "phase"],
        &["search", "q", "--tag", "a,b"],
        &["search", "q", "--type", "bogus"],
        &["search", "q", "--limit", "5", "--min-score-ratio", "0"],
        &["backlog", "report", "--older-than", "30", "--tag", "x"],
    ];

    /// The interface `rdm search`, `rdm tag list` and `rdm backlog report`
    /// had as derived commands, which the generated ones keep: see
    /// [`interface_of`].
    #[cfg(feature = "ext-search")]
    const SEARCH_INTERFACE: &[(&str, &str, &[&str])] = &[
        ("tag", "list", &["--project takes 1"]),
        (
            "backlog",
            "report",
            &[
                "--older-than takes 1 default 60",
                "--project takes 1",
                "--tag takes 1",
            ],
        ),
        (
            "",
            "search",
            &[
                "#1 required takes 1",
                "--limit takes 1 default 20",
                "--min-score-ratio takes 1 default 0.25",
                "--project takes 1",
                "--status takes 1",
                "--tag takes 1 repeatable",
                "--type takes 1 repeatable split ',' one of roadmap|phase|task|review",
            ],
        ),
    ];

    #[cfg(feature = "ext-search")]
    #[test]
    fn every_search_command_keeps_its_interface() {
        use clap::error::ErrorKind::InvalidValue;
        let pinned = |group: &str| -> Vec<(&str, Vec<&str>)> {
            SEARCH_INTERFACE
                .iter()
                .filter(|(g, _, _)| *g == group)
                .map(|(_, verb, facts)| (*verb, facts.to_vec()))
                .collect()
        };
        for group in ["tag", "backlog"] {
            assert_interface(group, &generated_group(group), &pinned(group));
        }
        assert_top_level_interface(&generated_root(), &pinned(""));
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), SEARCH_PROBES),
            [
                given(&[("#1", 1)]),
                given(&[("#1", 1), ("--type", 2)]),
                given(&[("#1", 1), ("--type", 2)]),
                given(&[("#1", 1), ("--tag", 1)]),
                Err(InvalidValue),
                given(&[("#1", 1), ("--limit", 1), ("--min-score-ratio", 1)]),
                given(&[("--older-than", 1), ("--tag", 1)]),
            ]
        );
    }

    /// The top-level listing verbs and the extension each is generated
    /// from.
    #[cfg(all(feature = "ext-roadmaps", feature = "ext-projects"))]
    const LISTING_VERBS: [(&str, &str); 5] = [
        ("tree", "roadmaps"),
        ("next", "roadmaps"),
        ("list", "roadmaps"),
        ("promote", "roadmaps"),
        ("describe", "projects"),
    ];

    #[cfg(all(feature = "ext-roadmaps", feature = "ext-projects"))]
    #[test]
    fn every_listing_command_is_generated_by_a_builtin_extension() {
        let (_, surface) = first_party();
        let root = generated_root();
        for (verb, extension) in LISTING_VERBS {
            assert!(root.find_subcommand(verb).is_some(), "rdm {verb}");
            assert!(
                surface.commands().any(|(op, words)| words == verb
                    && op.first_party
                    && op.extension == extension),
                "rdm {verb}"
            );
        }
    }

    /// What `interface_of` cannot see of the listing commands: which
    /// argument a command needs, the conflicts, and how many values a list
    /// flag's argument splits into.
    #[cfg(all(feature = "ext-roadmaps", feature = "ext-projects"))]
    const LISTING_PROBES: &[&[&str]] = &[
        &["list", "--all", "--project", "p"],
        &["list", "--tag", "a,b"],
        &["next"],
        &["tree", "--active"],
        &["describe"],
        &["describe", "task"],
        &["promote", "t", "--roadmap-slug", "r", "--into", "i"],
        &["promote", "t", "--into", "i", "--body", "b", "--no-edit"],
    ];

    /// The probes on which the generated `rdm promote` differs from the
    /// derived one on purpose: its body and `--no-edit` conflict with
    /// `--roadmap-slug`, so clap refuses them beside it (exit 2) where the
    /// derived command accepted them and refused them itself (exit 1).
    #[cfg(all(feature = "ext-roadmaps", feature = "ext-projects"))]
    const PROMOTE_PROBES: &[&[&str]] = &[
        &["promote", "t", "--roadmap-slug", "r", "--body", "b"],
        &["promote", "t", "--roadmap-slug", "r", "--no-edit"],
    ];

    /// The interface `rdm tree`, `rdm next`, `rdm list`, `rdm promote` and
    /// `rdm describe` had as derived commands, which the generated ones
    /// keep — but for promote's `--body` and `--no-edit`, which conflict
    /// with `--roadmap-slug` ([`PROMOTE_PROBES`]): see [`interface_of`].
    #[cfg(all(feature = "ext-roadmaps", feature = "ext-projects"))]
    const LISTING_INTERFACE: &[(&str, &[&str])] = &[
        ("tree", &["--active", "--project takes 1"]),
        ("next", &["--project takes 1", "--roadmap required takes 1"]),
        (
            "list",
            &["--all", "--project takes 1", "--tag takes 1 repeatable"],
        ),
        (
            "promote",
            &[
                "#1 required takes 1",
                "--body takes 1",
                "--into takes 1",
                "--no-edit",
                "--project takes 1",
                "--roadmap-slug takes 1",
                "--body × --roadmap-slug",
                "--into × --roadmap-slug",
                "--no-edit × --roadmap-slug",
            ],
        ),
        ("describe", &["#1 takes 1"]),
    ];

    #[cfg(all(feature = "ext-roadmaps", feature = "ext-projects"))]
    #[test]
    fn every_listing_command_keeps_its_interface() {
        use clap::error::ErrorKind::{ArgumentConflict, MissingRequiredArgument};
        let pinned: Vec<(&str, Vec<&str>)> = LISTING_INTERFACE
            .iter()
            .map(|(verb, facts)| (*verb, facts.to_vec()))
            .collect();
        assert_top_level_interface(&generated_root(), &pinned);
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        assert_eq!(
            probe(&augmented, LISTING_PROBES),
            [
                given(&[("--all", 1), ("--project", 1)]),
                given(&[("--tag", 1)]),
                Err(MissingRequiredArgument),
                given(&[("--active", 1)]),
                given(&[]),
                given(&[("#1", 1)]),
                Err(ArgumentConflict),
                given(&[("#1", 1), ("--body", 1), ("--into", 1), ("--no-edit", 1)]),
            ]
        );
        assert_eq!(
            probe(&augmented, PROMOTE_PROBES),
            [Err(ArgumentConflict), Err(ArgumentConflict)]
        );
    }

    /// What `interface_of` cannot see of the phase commands: which
    /// arguments require or stand in for another, the conflicts of a
    /// positional, and how many values a flag's argument splits into.
    #[cfg(feature = "ext-roadmaps")]
    const PHASE_PROBES: &[&[&str]] = &[
        &["phase", "renumber", "--roadmap", "r"],
        &["phase", "renumber", "1", "--roadmap", "r"],
        &["phase", "renumber", "--to", "2", "--roadmap", "r"],
        &[
            "phase",
            "renumber",
            "1",
            "--to",
            "2",
            "--order",
            "a",
            "--roadmap",
            "r",
        ],
        &["phase", "renumber", "--order", "a,b", "c", "--roadmap", "r"],
        &[
            "phase",
            "update",
            "1",
            "--roadmap",
            "r",
            "--expected-estimate-snapshot",
            "x",
        ],
        &[
            "phase",
            "update",
            "1",
            "--roadmap",
            "r",
            "--expected-estimate-snapshot",
            "x",
            "--difficulty",
            "easy",
            "--status",
            "done",
        ],
        &[
            "phase",
            "show",
            "1",
            "--roadmap",
            "r",
            "--numbered",
            "--no-body",
        ],
    ];

    /// The interface every `rdm phase` command had as a derived command,
    /// which the generated ones keep: see [`interface_of`]. The derived
    /// `--status`, `--difficulty` and `--model` parsed with a `FromStr`
    /// accepting exactly the values listed here.
    #[cfg(feature = "ext-roadmaps")]
    const PHASE_INTERFACE: &[(&str, &[&str])] = &[
        (
            "create",
            &[
                "#1 required takes 1",
                "--body takes 1",
                "--difficulty takes 1 one of trivial|easy|moderate|hard",
                "--model takes 1 one of small|medium|large|frontier",
                "--no-edit",
                "--number takes 1",
                "--project takes 1",
                "--roadmap required takes 1",
                "--tags takes 1 repeatable split ','",
                "--title takes 1",
            ],
        ),
        (
            "history",
            &[
                "#1 required takes 1",
                "--project takes 1",
                "--roadmap required takes 1",
            ],
        ),
        (
            "list",
            &[
                "--active",
                "--project takes 1",
                "--roadmap required takes 1",
            ],
        ),
        (
            "remove",
            &[
                "#1 required takes 1",
                "--project takes 1",
                "--roadmap required takes 1",
            ],
        ),
        (
            "renumber",
            &[
                "#1 takes 1",
                "--order takes 1.. repeatable split ','",
                "--project takes 1",
                "--roadmap required takes 1",
                "--to takes 1",
                "#1 × --order",
            ],
        ),
        (
            "show",
            &[
                "#1 required takes 1",
                "--at takes 1",
                "--no-body",
                "--numbered",
                "--project takes 1",
                "--roadmap required takes 1",
                "--no-body × --numbered",
            ],
        ),
        (
            "split",
            &[
                "#1 required takes 1",
                "--before",
                "--body takes 1",
                "--no-edit",
                "--project takes 1",
                "--roadmap required takes 1",
                "--slug required takes 1",
                "--source-body takes 1",
                "--title required takes 1",
            ],
        ),
        (
            "update",
            &[
                "#1 required takes 1",
                "--add-tag takes 1 repeatable split ','",
                "--base takes 1",
                "--body takes 1",
                "--clear-body",
                "--clear-difficulty",
                "--clear-model",
                "--clear-reason",
                "--commit takes 1",
                "--difficulty takes 1 one of trivial|easy|moderate|hard",
                "--expected-branch takes 1",
                "--expected-estimate-snapshot takes 1",
                "--expected-head takes 1",
                "--model takes 1 one of small|medium|large|frontier",
                "--no-code",
                "--no-edit",
                "--override-gate takes 1",
                "--project takes 1",
                "--reason takes 1",
                "--remove-tag takes 1 repeatable split ','",
                "--roadmap required takes 1",
                "--source takes 1",
                "--start-commit takes 1",
                "--status takes 1 one of not-started|in-progress|needs-review|reviewed|done|blocked|wont-fix",
                "--tags takes 1 repeatable split ','",
                "--title takes 1",
                "--add-tag × --expected-estimate-snapshot",
                "--add-tag × --tags",
                "--body × --clear-body",
                "--clear-body × --expected-estimate-snapshot",
                "--clear-difficulty × --difficulty",
                "--clear-difficulty × --expected-estimate-snapshot",
                "--clear-model × --expected-estimate-snapshot",
                "--clear-model × --model",
                "--clear-reason × --expected-estimate-snapshot",
                "--clear-reason × --reason",
                "--commit × --expected-estimate-snapshot",
                "--expected-estimate-snapshot × --model",
                "--expected-estimate-snapshot × --reason",
                "--expected-estimate-snapshot × --remove-tag",
                "--expected-estimate-snapshot × --start-commit",
                "--expected-estimate-snapshot × --status",
                "--expected-estimate-snapshot × --tags",
                "--expected-estimate-snapshot × --title",
                "--remove-tag × --tags",
            ],
        ),
    ];

    #[cfg(feature = "ext-roadmaps")]
    #[test]
    fn every_phase_command_keeps_its_interface() {
        use clap::error::ErrorKind::{ArgumentConflict, MissingRequiredArgument};
        let pinned: Vec<(&str, Vec<&str>)> = PHASE_INTERFACE
            .iter()
            .map(|(verb, facts)| (*verb, facts.to_vec()))
            .collect();
        assert_interface("phase", &generated_group("phase"), &pinned);
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), PHASE_PROBES),
            [
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                Err(ArgumentConflict),
                given(&[("--order", 3), ("--roadmap", 1)]),
                Err(MissingRequiredArgument),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
            ]
        );
    }

    /// What `interface_of` cannot see of the roadmap commands: how many
    /// values a flag's argument splits into.
    #[cfg(feature = "ext-roadmaps")]
    const ROADMAP_PROBES: &[&[&str]] = &[
        &[
            "roadmap", "split", "a", "--phases", "1", "2", "--into", "b", "--title", "t",
        ],
        &["roadmap", "split", "a", "--into", "b", "--title", "t"],
        &["roadmap", "list", "--tag", "a,b"],
        &["roadmap", "deps"],
        &["roadmap", "show", "a", "--numbered", "--no-body"],
    ];

    #[cfg(feature = "ext-tasks")]
    #[test]
    fn every_task_command_keeps_its_interface() {
        let pinned: Vec<(&str, Vec<&str>)> = TASK_INTERFACE
            .iter()
            .map(|(verb, facts)| (*verb, facts.to_vec()))
            .collect();
        assert_interface("task", &generated_group("task"), &pinned);
    }

    /// The interface every `rdm roadmap` command had as a derived command,
    /// which the generated ones keep: see [`interface_of`]. The derived
    /// `--priority` and `--sort` parsed with a `FromStr` accepting exactly
    /// the values listed here.
    #[cfg(feature = "ext-roadmaps")]
    const ROADMAP_INTERFACE: &[(&str, &[&str])] = &[
        (
            "archive",
            &["#1 required takes 1", "--force", "--project takes 1"],
        ),
        (
            "create",
            &[
                "#1 required takes 1",
                "--body takes 1",
                "--no-edit",
                "--priority takes 1 one of low|medium|high|critical",
                "--project takes 1",
                "--tags takes 1 repeatable split ','",
                "--title takes 1",
            ],
        ),
        (
            "delete",
            &["#1 required takes 1", "--force", "--project takes 1"],
        ),
        (
            "depend",
            &[
                "#1 required takes 1",
                "--on required takes 1",
                "--project takes 1",
            ],
        ),
        ("deps", &["--project takes 1"]),
        (
            "list",
            &[
                "--archived",
                "--priority takes 1 one of low|medium|high|critical",
                "--project takes 1",
                "--sort takes 1 one of alphabetical|priority",
                "--tag takes 1 repeatable",
            ],
        ),
        (
            "show",
            &[
                "#1 required takes 1",
                "--at takes 1",
                "--no-body",
                "--numbered",
                "--project takes 1",
                "--no-body × --numbered",
            ],
        ),
        (
            "split",
            &[
                "#1 required takes 1",
                "--depends-on",
                "--into required takes 1",
                "--phases required takes 1.. repeatable",
                "--project takes 1",
                "--title required takes 1",
            ],
        ),
        ("unarchive", &["#1 required takes 1", "--project takes 1"]),
        (
            "undepend",
            &[
                "#1 required takes 1",
                "--on required takes 1",
                "--project takes 1",
            ],
        ),
        (
            "update",
            &[
                "#1 required takes 1",
                "--add-tag takes 1 repeatable split ','",
                "--body takes 1",
                "--clear-body",
                "--clear-priority",
                "--no-edit",
                "--priority takes 1 one of low|medium|high|critical",
                "--project takes 1",
                "--remove-tag takes 1 repeatable split ','",
                "--tags takes 1 repeatable split ','",
                "--title takes 1",
                "--add-tag × --tags",
                "--body × --clear-body",
                "--clear-priority × --priority",
                "--remove-tag × --tags",
            ],
        ),
    ];

    #[cfg(feature = "ext-roadmaps")]
    #[test]
    fn every_roadmap_command_keeps_its_interface() {
        let pinned: Vec<(&str, Vec<&str>)> = ROADMAP_INTERFACE
            .iter()
            .map(|(verb, facts)| (*verb, facts.to_vec()))
            .collect();
        assert_interface("roadmap", &generated_group("roadmap"), &pinned);
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), ROADMAP_PROBES),
            [
                given(&[("#1", 1), ("--into", 1), ("--phases", 2), ("--title", 1)]),
                Err(clap::error::ErrorKind::MissingRequiredArgument),
                given(&[("--tag", 1)]),
                given(&[]),
                Err(clap::error::ErrorKind::ArgumentConflict),
            ]
        );
    }

    #[cfg(feature = "ext-plans")]
    #[test]
    fn every_plan_command_is_generated_by_the_plans_extension() {
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        let group = augmented.find_subcommand("plan").unwrap();
        let verbs: Vec<&str> = group.get_subcommands().map(Command::get_name).collect();
        assert!(!verbs.is_empty());
        for verb in verbs {
            let command = format!("plan {verb}");
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "plans"),
                "rdm {command}"
            );
        }
    }

    /// The interface every `rdm plan` command had as a derived command, which
    /// the generated ones keep: see [`interface_of`]. The derived `--status`
    /// of `plan list` parsed with a `FromStr` accepting exactly the values
    /// listed here.
    #[cfg(feature = "ext-plans")]
    const PLAN_INTERFACE: &[(&str, &[&str])] = &[
        (
            "create",
            &[
                "#1 required takes 1",
                "--body takes 1",
                "--implements required takes 1",
                "--no-edit",
                "--project takes 1",
                "--supersedes takes 1",
                "--title takes 1",
            ],
        ),
        (
            "delete",
            &["#1 required takes 1", "--force", "--project takes 1"],
        ),
        (
            "list",
            &[
                "--implements takes 1",
                "--project takes 1",
                "--status takes 1 one of draft|approved|changes-requested|superseded",
            ],
        ),
        (
            "show",
            &[
                "#1 required takes 1",
                "--at takes 1",
                "--no-body",
                "--numbered",
                "--project takes 1",
                "--no-body × --numbered",
            ],
        ),
        (
            "update",
            &[
                "#1 required takes 1",
                "--body takes 1",
                "--clear-body",
                "--no-edit",
                "--project takes 1",
                "--title takes 1",
                "--body × --clear-body",
            ],
        ),
    ];

    #[cfg(feature = "ext-plans")]
    #[test]
    fn every_plan_command_keeps_its_interface() {
        let pinned: Vec<(&str, Vec<&str>)> = PLAN_INTERFACE
            .iter()
            .map(|(verb, facts)| (*verb, facts.to_vec()))
            .collect();
        assert_interface("plan", &generated_group("plan"), &pinned);
    }

    #[cfg(feature = "ext-reviews")]
    #[test]
    fn every_review_command_is_generated_by_a_builtin_extension() {
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        let group = augmented.find_subcommand("review").unwrap();
        let verbs: Vec<&str> = group.get_subcommands().map(Command::get_name).collect();
        assert!(!verbs.is_empty());
        for verb in verbs {
            let command = format!("review {verb}");
            // `review source` is the worktrees extension's; every other
            // review command the reviews extension's.
            let owner = if verb == "source" {
                "worktrees"
            } else {
                "reviews"
            };
            assert!(
                surface
                    .commands()
                    .any(|(op, words)| words == command && op.first_party && op.extension == owner),
                "rdm {command}"
            );
        }
    }

    /// The interface every `rdm review` command had as a derived command,
    /// which the generated ones keep: see [`interface_of`]. The derived
    /// `--anchor-state`, `--on-anchor-failure`, `--status` and `--verdict`
    /// parsed with a `FromStr` accepting exactly the values listed here.
    #[cfg(feature = "ext-reviews")]
    const REVIEW_INTERFACE: &[(&str, &[&str])] = &[
        ("blocked", &["--project takes 1"]),
        (
            "comment",
            &[
                "#1 required takes 1",
                "--anchor-state takes 1 one of whole-document|quote-not-found|ambiguous|occurrence-out-of-range|outside-hunk|path-missing|path-not-a-file|path-not-linkable|head-not-in-source|start-fallback|line-out-of-range",
                "--body takes 1 hyphen-values",
                "--doc takes 1",
                "--document takes 1",
                "--gating",
                "--intended-path takes 1",
                "--line takes 1",
                "--near-line takes 1",
                "--no-edit",
                "--occurrence takes 1",
                "--on-anchor-failure takes 1 one of refuse|whole-document",
                "--path takes 1",
                "--project takes 1",
                "--quote takes 1 hyphen-values",
                "--anchor-state × --line",
                "--anchor-state × --on-anchor-failure",
                "--anchor-state × --quote",
                "--document × --intended-path",
                "--document × --line",
                "--document × --on-anchor-failure",
                "--document × --path",
                "--document × --quote",
                "--intended-path × --line",
                "--intended-path × --quote",
                "--line × --quote",
                "--near-line × --occurrence",
            ],
        ),
        (
            "delete",
            &["#1 required takes 1", "--force", "--project takes 1"],
        ),
        (
            "gating",
            &["--no-body", "--on required takes 1", "--project takes 1"],
        ),
        (
            "list",
            &[
                "--author takes 1",
                "--mine",
                "--on takes 1",
                "--open-comments",
                "--project takes 1",
                "--state takes 1 one of draft|submitted|addressed|dismissed",
                "--verdict takes 1 one of approve|request-changes|comment",
                "--author × --mine",
            ],
        ),
        ("pending", &["--project takes 1"]),
        ("requests", &["--project takes 1"]),
        ("restamp", &["--project takes 1"]),
        (
            "settled",
            &["--no-body", "--on required takes 1", "--project takes 1"],
        ),
        (
            "show",
            &["#1 required takes 1", "--no-body", "--project takes 1"],
        ),
        (
            "source",
            &[
                "--base takes 1",
                "--expected-branch takes 1",
                "--expected-head takes 1",
                "--no-code",
                "--on required takes 1",
                "--project takes 1",
                "--source takes 1",
            ],
        ),
        (
            "start",
            &[
                "--author takes 1",
                "--base takes 1",
                "--body takes 1 hyphen-values",
                "--follows takes 1",
                "--guidance takes 1",
                "--implements takes 1",
                "--no-edit",
                "--on required takes 1",
                "--project takes 1",
                "--rechecked takes 1 repeatable split ','",
                "--base × --follows",
            ],
        ),
        (
            "submit",
            &[
                "#1 required takes 1",
                "--body takes 1 hyphen-values",
                "--no-edit",
                "--project takes 1",
                "--verdict required takes 1 one of approve|request-changes|comment",
            ],
        ),
        (
            "update",
            &[
                "#1 required takes 1",
                "--applied-commit takes 1",
                "--comment takes 1",
                "--no-edit",
                "--project takes 1",
                "--reply takes 1 hyphen-values",
                "--state takes 1 one of addressed|dismissed",
                "--status takes 1 one of open|addressed|wont-fix",
            ],
        ),
    ];

    /// What `interface_of` cannot see of the review commands: which
    /// arguments require another, or one of several, and that a value
    /// starting with `-` is one value.
    #[cfg(feature = "ext-reviews")]
    const REVIEW_PROBES: &[&[&str]] = &[
        &[
            "review",
            "comment",
            "r",
            "--on-anchor-failure",
            "refuse",
            "--body",
            "b",
        ],
        &[
            "review",
            "comment",
            "r",
            "--line",
            "1",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "b",
        ],
        &[
            "review",
            "comment",
            "r",
            "--quote",
            "q",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "b",
        ],
        &["review", "comment", "r", "--path", "p", "--body", "b"],
        &["review", "comment", "r", "--occurrence", "2", "--body", "b"],
        &["review", "comment", "r", "--near-line", "3", "--body", "b"],
        &["review", "comment", "r", "--quote", "-q", "--body", "-b"],
        &["review", "start", "--on", "task/t", "--body", "-x"],
        &[
            "review",
            "submit",
            "r",
            "--verdict",
            "approve",
            "--body",
            "-x",
        ],
        &["review", "update", "r", "--comment", "1", "--reply", "-x"],
        &["review", "update", "r", "--status", "addressed"],
        &["review", "update", "r", "--applied-commit", "abc"],
        &["review", "update", "r", "--reply", "x"],
    ];

    #[cfg(feature = "ext-reviews")]
    #[test]
    fn every_review_command_keeps_its_interface() {
        use clap::error::ErrorKind::MissingRequiredArgument;
        let pinned: Vec<(&str, Vec<&str>)> = REVIEW_INTERFACE
            .iter()
            .map(|(verb, facts)| (*verb, facts.to_vec()))
            .collect();
        assert_interface("review", &generated_group("review"), &pinned);
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), REVIEW_PROBES),
            [
                Err(MissingRequiredArgument),
                given(&[
                    ("#1", 1),
                    ("--body", 1),
                    ("--line", 1),
                    ("--on-anchor-failure", 1)
                ]),
                given(&[
                    ("#1", 1),
                    ("--body", 1),
                    ("--on-anchor-failure", 1),
                    ("--quote", 1)
                ]),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                given(&[("#1", 1), ("--body", 1), ("--quote", 1)]),
                given(&[("--body", 1), ("--on", 1)]),
                given(&[("#1", 1), ("--body", 1), ("--verdict", 1)]),
                given(&[("#1", 1), ("--comment", 1), ("--reply", 1)]),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
                Err(MissingRequiredArgument),
            ]
        );
    }

    #[test]
    fn a_next_step_is_spelled_as_the_command_that_runs_it() {
        let note = spec(
            "acme.note",
            object(
                json!({
                    "title": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" } },
                    "count": { "type": "integer" },
                    "labels": { "type": "array", "items": { "type": "string" } },
                    "meta": { "type": "object" },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "urgent": { "type": "boolean" },
                }),
                &["title"],
            ),
            positional(&["title", "paths"]).flag(
                "labels",
                FlagHint::default().long("label").comma_separated(false),
            ),
        );
        let host = host_of(vec![Box::new(Specs("acme".to_string(), vec![note]))]);
        let surface = Surface::new(&host, &Cli::command(), &BTreeSet::from(["kernel"]));
        assert!(surface.skipped.is_empty());
        let spell = |input: Value| surface.spell("acme.note", &input);

        // Positionals in order, a positional list expanded, then the flags:
        // a non-string scalar as JSON text, a comma-keeping list repeated
        // under its respelled flag, a splitting list comma-joined, and a
        // `true` switch bare. A property the command has no parameter for
        // is not spelled.
        assert_eq!(
            spell(json!({
                "title": "Fix it",
                "paths": ["a.rs", "b c.rs"],
                "count": 3,
                "labels": ["p,q", "r"],
                "meta": { "k": 1 },
                "tags": ["x", "y"],
                "urgent": true,
                "nope": "ignored",
            }))
            .as_deref(),
            Some(
                r#"rdm acme note 'Fix it' a.rs 'b c.rs' --count 3 --label p,q --label r --meta '{"k":1}' --tags x,y --urgent"#
            )
        );
        // A word a shell would read specially is single-quoted — a quote
        // closed, escaped and reopened, `$` kept literal, the empty string
        // as `''` — and a `false` switch is dropped.
        assert_eq!(
            spell(json!({ "title": "it's", "paths": ["", "$HOME"], "urgent": false })).as_deref(),
            Some(r#"rdm acme note 'it'\''s' '' '$HOME'"#)
        );
        assert_eq!(
            spell(json!({ "title": "t" })).as_deref(),
            Some("rdm acme note t")
        );
        // An operation with no command, or an input that is not an object,
        // cannot be spelled.
        assert_eq!(surface.spell("acme.other", &json!({ "title": "t" })), None);
        assert_eq!(spell(json!(["t"])), None);
    }

    #[cfg(feature = "ext-runs")]
    #[test]
    fn every_run_command_is_generated_by_the_runs_extension() {
        let (_, surface) = first_party();
        let root = generated_root();
        let mut commands: Vec<String> = root
            .find_subcommand("run")
            .unwrap()
            .get_subcommands()
            .map(Command::get_name)
            .filter(|verb| *verb != "help")
            .map(|verb| format!("run {verb}"))
            .collect();
        assert_eq!(commands.len(), 7, "{commands:?}");
        commands.extend(["cost".to_string(), "cost report".to_string()]);
        for command in commands {
            assert!(
                surface.commands().any(|(op, words)| words == command
                    && op.first_party
                    && op.extension == "runs"),
                "rdm {command}"
            );
        }
    }

    /// What `interface_of` cannot see of the run and cost commands: which
    /// target `run record` needs, the conflicts, a value starting with `-`,
    /// and the `cost` group's own arguments beside its verb.
    #[cfg(feature = "ext-runs")]
    const RUN_PROBES: &[&[&str]] = &[
        &["run", "record", "--driver", "autopilot"],
        &[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "r",
            "--task",
            "t",
        ],
        &["run", "close", "x", "--stop-reason", "-why"],
        &[
            "run",
            "close",
            "x",
            "--stop-reason",
            "y",
            "--status",
            "bogus",
        ],
        &[
            "run", "round", "x", "--step", "s", "--model", "m", "--effort", "e", "--round", "0",
        ],
        &["cost"],
        &["cost", "--session", "a", "--workflow-run", "b"],
        &["cost", "--session", "a", "report", "--roadmap", "r"],
        &["cost", "report"],
    ];

    /// The interface of every `rdm run` command, see [`interface_of`]: that of
    /// the derived commands, and `--session-uuids` on those that write. The
    /// derived `--driver` parsed with a `FromStr` accepting exactly the values
    /// listed here, and `--roadmap` and `--task` formed one required group,
    /// which the generated `run record` states as a conflict.
    #[cfg(feature = "ext-runs")]
    const RUN_INTERFACE: &[(&str, &[&str])] = &[
        (
            "close",
            &[
                "#1 required takes 1",
                "--project takes 1",
                "--session-uuids takes 1 repeatable split ','",
                "--status takes 1 default closed one of closed|abandoned",
                "--stop-reason required takes 1 hyphen-values",
            ],
        ),
        (
            "list",
            &["--project takes 1", "--roadmap takes 1", "--task takes 1"],
        ),
        (
            "record",
            &[
                "--args takes 1 hyphen-values",
                "--driver required takes 1 one of autopilot|dispatch-phase",
                "--project takes 1",
                "--roadmap takes 1",
                "--session-uuid takes 1",
                "--session-uuids takes 1 repeatable split ','",
                "--task takes 1",
                "--roadmap × --task",
            ],
        ),
        (
            "round",
            &[
                "#1 required takes 1",
                "--effort required takes 1",
                "--model required takes 1",
                "--project takes 1",
                "--provider takes 1",
                "--round required takes 1",
                "--session-uuids takes 1 repeatable split ','",
                "--step required takes 1",
            ],
        ),
        ("show", &["#1 required takes 1", "--project takes 1"]),
        (
            "unit-end",
            &[
                "#1 required takes 1",
                "--outcome required takes 1",
                "--project takes 1",
                "--session-uuids takes 1 repeatable split ','",
            ],
        ),
        (
            "unit-start",
            &[
                "#1 required takes 1",
                "--project takes 1",
                "--session-uuids takes 1 repeatable split ','",
                "--unit required takes 1",
            ],
        ),
    ];

    /// The interface `rdm cost` had as a derived command: its own arguments
    /// (`""`) and its one verb's.
    #[cfg(feature = "ext-runs")]
    const COST_INTERFACE: &[(&str, &[&str])] = &[
        (
            "",
            &[
                "--session takes 1",
                "--workflow-run takes 1",
                "--session × --workflow-run",
            ],
        ),
        (
            "report",
            &["--project takes 1", "--roadmap required takes 1"],
        ),
    ];

    #[cfg(feature = "ext-runs")]
    #[test]
    fn every_run_command_keeps_its_interface() {
        use clap::error::ErrorKind::{ArgumentConflict, InvalidValue, MissingRequiredArgument};
        let pinned = |table: &[(&'static str, &'static [&'static str])]| {
            table
                .iter()
                .filter(|(verb, _)| !verb.is_empty())
                .map(|(verb, facts)| (*verb, facts.to_vec()))
                .collect::<Vec<_>>()
        };
        assert_interface("run", &generated_group("run"), &pinned(RUN_INTERFACE));
        assert_interface("cost", &generated_group("cost"), &pinned(COST_INTERFACE));
        assert_own_interface(&generated_root(), "cost", COST_INTERFACE[0].1);
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        let augmented = surface.augment(Cli::command());
        assert_eq!(
            probe(&augmented, RUN_PROBES),
            [
                Err(MissingRequiredArgument),
                Err(ArgumentConflict),
                given(&[("#1", 1), ("--stop-reason", 1)]),
                Err(InvalidValue),
                given(&[
                    ("#1", 1),
                    ("--effort", 1),
                    ("--model", 1),
                    ("--round", 1),
                    ("--step", 1),
                ]),
                given(&[]),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(MissingRequiredArgument),
            ]
        );
        // An unknown driver is a usage error (exit 2), as it was derived.
        let bogus: &[&[&str]] = &[&["run", "record", "--driver", "bogus", "--roadmap", "r"]];
        assert_eq!(probe(&augmented, bogus), [Err(InvalidValue)]);
    }

    #[cfg(all(feature = "ext-models", feature = "ext-projects"))]
    #[test]
    fn every_model_project_and_config_command_is_generated() {
        let (_, surface) = first_party();
        let root = generated_root();
        for (group, extension, count) in [
            ("model", "models", 2),
            ("project", "projects", 4),
            ("config", "projects", 3),
        ] {
            let verbs: Vec<&str> = root
                .find_subcommand(group)
                .unwrap()
                .get_subcommands()
                .map(Command::get_name)
                .filter(|verb| *verb != "help")
                .collect();
            assert_eq!(verbs.len(), count, "{group}: {verbs:?}");
            for verb in verbs {
                let command = format!("{group} {verb}");
                assert!(
                    surface.commands().any(|(op, words)| words == command
                        && op.first_party
                        && op.extension == extension),
                    "rdm {command}"
                );
            }
        }
    }

    /// What `interface_of` cannot see of the model, project and config
    /// commands: a missing positional, the conflicts, the escalation flags
    /// together, `--raw` beside a project.
    #[cfg(all(feature = "ext-models", feature = "ext-projects"))]
    const MODEL_CONFIG_PROBES: &[&[&str]] = &[
        &["model", "resolve"],
        &["model", "resolve", "plan", "--preset", "p", "--no-preset"],
        &[
            "model",
            "resolve",
            "plan",
            "--prior-escalations",
            "2",
            "--blocking-finding",
            "--verify-failed",
            "--tier",
            "small",
        ],
        &["model", "show", "--no-preset"],
        &[
            "project",
            "update",
            "p",
            "--source-repo",
            "r",
            "--clear-source",
        ],
        &[
            "project",
            "update",
            "p",
            "--source-branch",
            "b",
            "--clear-source",
        ],
        &["config", "get", "k", "--raw", "--project", "p"],
        &["config", "set", "k", "v", "--global", "--project", "p"],
        &["config", "set", "k"],
    ];

    /// The interface every `rdm model` command had as a derived command.
    #[cfg(feature = "ext-models")]
    const MODEL_INTERFACE: &[(&str, &[&str])] = &[
        (
            "resolve",
            &[
                "#1 required takes 1",
                "--blocking-finding",
                "--host takes 1",
                "--item-tier takes 1",
                "--no-preset",
                "--preset takes 1",
                "--prior-escalations takes 1 default 0",
                "--tier takes 1",
                "--verify-failed",
                "--no-preset × --preset",
            ],
        ),
        (
            "show",
            &[
                "--host takes 1",
                "--no-preset",
                "--preset takes 1",
                "--no-preset × --preset",
            ],
        ),
    ];

    /// The interface every `rdm project` command had as a derived command.
    #[cfg(feature = "ext-projects")]
    const PROJECT_INTERFACE: &[(&str, &[&str])] = &[
        ("create", &["#1 required takes 1", "--title takes 1"]),
        ("list", &[]),
        ("show", &["#1 required takes 1"]),
        (
            "update",
            &[
                "#1 required takes 1",
                "--clear-source",
                "--source-branch takes 1",
                "--source-repo takes 1",
                "--clear-source × --source-branch",
                "--clear-source × --source-repo",
            ],
        ),
    ];

    /// The interface every `rdm config` command had as a derived command.
    #[cfg(feature = "ext-projects")]
    const CONFIG_INTERFACE: &[(&str, &[&str])] = &[
        (
            "get",
            &["#1 required takes 1", "--project takes 1", "--raw"],
        ),
        ("list", &["--project takes 1"]),
        (
            "set",
            &[
                "#1 required takes 1",
                "#2 required takes 1",
                "--global",
                "--project takes 1",
                "--global × --project",
            ],
        ),
    ];

    #[cfg(all(feature = "ext-models", feature = "ext-projects"))]
    #[test]
    fn every_model_project_and_config_command_keeps_its_interface() {
        use clap::error::ErrorKind::{ArgumentConflict, MissingRequiredArgument};
        let pinned = |table: &[(&'static str, &'static [&'static str])]| {
            table
                .iter()
                .map(|(verb, facts)| (*verb, facts.to_vec()))
                .collect::<Vec<_>>()
        };
        for (group, table) in [
            ("model", MODEL_INTERFACE),
            ("project", PROJECT_INTERFACE),
            ("config", CONFIG_INTERFACE),
        ] {
            assert_interface(group, &generated_group(group), &pinned(table));
            assert_own_interface(&generated_root(), group, &[] as &[&str]);
        }
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), MODEL_CONFIG_PROBES),
            [
                Err(MissingRequiredArgument),
                Err(ArgumentConflict),
                given(&[
                    ("#1", 1),
                    ("--blocking-finding", 1),
                    ("--prior-escalations", 1),
                    ("--tier", 1),
                    ("--verify-failed", 1),
                ]),
                given(&[("--no-preset", 1)]),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                given(&[("#1", 1), ("--project", 1), ("--raw", 1)]),
                Err(ArgumentConflict),
                Err(MissingRequiredArgument),
            ]
        );
    }

    #[cfg(all(feature = "ext-worktrees", feature = "ext-projects"))]
    #[test]
    fn every_worktree_and_verify_command_is_generated() {
        let (_, surface) = first_party();
        let root = generated_root();
        for (group, verbs) in [
            (
                "worktree",
                &[
                    ("add", "worktrees"),
                    ("current", "worktrees"),
                    ("land-check", "worktrees"),
                    ("land-record", "worktrees"),
                    ("list", "worktrees"),
                    ("prune", "worktrees"),
                    ("remove", "worktrees"),
                    ("throwaway", "worktrees"),
                    ("throwaway-remove", "worktrees"),
                ][..],
            ),
            ("verify", &[("resolve", "projects"), ("run", "worktrees")]),
        ] {
            let mut listed: Vec<&str> = root
                .find_subcommand(group)
                .unwrap()
                .get_subcommands()
                .map(Command::get_name)
                .filter(|verb| *verb != "help")
                .collect();
            listed.sort_unstable();
            let expected: Vec<&str> = verbs.iter().map(|(verb, _)| *verb).collect();
            assert_eq!(listed, expected, "rdm {group}");
            for (verb, extension) in verbs {
                let command = format!("{group} {verb}");
                assert!(
                    surface.commands().any(|(op, words)| words == command
                        && op.first_party
                        && op.extension == *extension),
                    "rdm {command}"
                );
            }
        }
    }

    /// What `interface_of` cannot see of the worktree and verify commands:
    /// a missing positional, an unknown flag, the switches together.
    #[cfg(all(feature = "ext-worktrees", feature = "ext-projects"))]
    const WORKTREE_PROBES: &[&[&str]] = &[
        &["worktree", "add"],
        &["worktree", "list", "--project", "p"],
        &["worktree", "remove", "t", "--delete-branch", "--force"],
        &[
            "worktree",
            "prune",
            "--dry-run",
            "--force",
            "--delete-branch",
        ],
        &["verify", "run", "--item", "x"],
        &["verify", "resolve", "--project", "p"],
    ];

    /// The interface of every `rdm worktree` command: what it had as a derived
    /// command, for each that was one.
    #[cfg(all(feature = "ext-worktrees", feature = "ext-projects"))]
    const WORKTREE_INTERFACE: &[(&str, &[&str])] = &[
        (
            "add",
            &["#1 required takes 1", "--base takes 1", "--project takes 1"],
        ),
        ("list", &[]),
        ("current", &["--project takes 1"]),
        ("land-check", &["#1 required takes 1", "--project takes 1"]),
        (
            "land-record",
            &[
                "#1 required takes 1",
                "--base required takes 1",
                "--project takes 1",
            ],
        ),
        (
            "remove",
            &[
                "#1 required takes 1",
                "--delete-branch",
                "--force",
                "--project takes 1",
            ],
        ),
        (
            "prune",
            &[
                "--delete-branch",
                "--dry-run",
                "--force",
                "--project takes 1",
            ],
        ),
        (
            "throwaway",
            &[
                "#1 required takes 1",
                "--head required takes 1",
                "--source takes 1",
            ],
        ),
        (
            "throwaway-remove",
            &["#1 required takes 1", "--source takes 1"],
        ),
    ];

    /// The interface every `rdm verify` command had as a derived command.
    #[cfg(all(feature = "ext-worktrees", feature = "ext-projects"))]
    const VERIFY_INTERFACE: &[(&str, &[&str])] = &[
        ("resolve", &["--project takes 1"]),
        ("run", &["--item takes 1", "--project takes 1"]),
    ];

    #[cfg(all(feature = "ext-worktrees", feature = "ext-projects"))]
    #[test]
    fn every_worktree_and_verify_command_keeps_its_interface() {
        use clap::error::ErrorKind::{MissingRequiredArgument, UnknownArgument};
        let pinned = |table: &[(&'static str, &'static [&'static str])]| {
            table
                .iter()
                .map(|(verb, facts)| (*verb, facts.to_vec()))
                .collect::<Vec<_>>()
        };
        for (group, table) in [
            ("worktree", WORKTREE_INTERFACE),
            ("verify", VERIFY_INTERFACE),
        ] {
            assert_interface(group, &generated_group(group), &pinned(table));
            assert_own_interface(&generated_root(), group, &[] as &[&str]);
        }
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), WORKTREE_PROBES),
            [
                Err(MissingRequiredArgument),
                Err(UnknownArgument),
                given(&[("#1", 1), ("--delete-branch", 1), ("--force", 1)]),
                given(&[("--delete-branch", 1), ("--dry-run", 1), ("--force", 1)]),
                given(&[("--item", 1)]),
                given(&[("--project", 1)]),
            ]
        );
    }

    #[cfg(feature = "ext-agent-config")]
    #[test]
    fn agent_config_is_generated_by_the_agent_config_extension() {
        let (_, surface) = first_party();
        assert!(
            surface.commands().any(|(op, words)| words == "agent-config"
                && op.first_party
                && op.extension == "agent-config"
                && op.spec.name == "agent-config.emit"),
            "rdm agent-config"
        );
    }

    /// What `interface_of` cannot see of `rdm agent-config`: no platform,
    /// and each pair of switches that conflict, with a platform that
    /// parses and the op refuses.
    #[cfg(feature = "ext-agent-config")]
    const AGENT_CONFIG_PROBES: &[&[&str]] = &[
        &["agent-config"],
        &["agent-config", "claude", "--skills", "--plugin"],
        &["agent-config", "--user", "--out", "d"],
        &["agent-config", "--agents", "--skills"],
        &["agent-config", "--agents", "--plugin"],
        &["agent-config", "--agents", "--user"],
        &["agent-config", "--guidance", "--skills"],
        &["agent-config", "--guidance", "--plugin"],
        &["agent-config", "--guidance", "--agents"],
        &["agent-config", "--guidance", "--user"],
        &["agent-config", "pi", "--plugin", "--out", "d"],
    ];

    /// The interface `rdm agent-config` had as a derived command.
    #[cfg(feature = "ext-agent-config")]
    const AGENT_CONFIG_INTERFACE: &[&str] = &[
        "#1 takes 1 default agents-md",
        "--agents",
        "--guidance",
        "--out takes 1",
        "--plugin",
        "--project takes 1",
        "--skills",
        "--user",
        "--agents × --guidance",
        "--agents × --plugin",
        "--agents × --skills",
        "--agents × --user",
        "--guidance × --plugin",
        "--guidance × --skills",
        "--guidance × --user",
        "--out × --user",
        "--plugin × --skills",
    ];

    #[cfg(feature = "ext-agent-config")]
    #[test]
    fn agent_config_keeps_its_interface() {
        use clap::error::ErrorKind::ArgumentConflict;
        assert_top_level_interface(
            &generated_root(),
            &[("agent-config", AGENT_CONFIG_INTERFACE.to_vec())],
        );
        // What the derived command made of the probes; `pi --plugin`
        // parses, and the operation refuses it.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), AGENT_CONFIG_PROBES),
            [
                given(&[]),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                Err(ArgumentConflict),
                given(&[("#1", 1), ("--out", 1), ("--plugin", 1)]),
            ]
        );
    }

    /// Each host plan-repo operation, with the command it is generated as.
    #[cfg(feature = "git")]
    const REPO_COMMANDS: &[(&str, &str)] = &[
        ("status", "repo.status"),
        ("commit", "repo.commit"),
        ("discard", "repo.discard"),
        ("conflicts", "repo.conflicts"),
        ("resolve", "repo.resolve"),
        ("session id", "session.id"),
        ("session journal", "session.journal"),
        ("session list", "session.list"),
        ("session adopt", "session.adopt"),
        ("session discard", "session.discard"),
        ("session gc", "session.gc"),
        ("remote add", "remote.add"),
        ("remote remove", "remote.remove"),
        ("remote list", "remote.list"),
        ("remote fetch", "remote.fetch"),
        ("remote push", "remote.push"),
        ("remote pull", "remote.pull"),
    ];

    #[cfg(feature = "git")]
    #[test]
    fn every_repo_command_is_generated_by_the_host() {
        let (_, surface) = first_party();
        for (words, name) in REPO_COMMANDS {
            assert!(
                surface.commands().any(|(op, command)| command == *words
                    && op.first_party
                    && op.extension == rdm_host::RepoExtension::NAME
                    && op.spec.name == *name),
                "rdm {words}"
            );
        }
    }

    /// What `interface_of` cannot see of the repo, session and remote
    /// commands: the short flag's spellings, a conflict, missing
    /// positionals and bare groups.
    #[cfg(feature = "git")]
    const REPO_PROBES: &[&[&str]] = &[
        &["commit", "-m", "x"],
        &["commit", "-mx"],
        &["commit", "--message", "x", "--all"],
        &["commit", "--all", "--changeset", "x"],
        &["status", "--fetch", "--all"],
        &["discard", "--force", "--all"],
        &["resolve"],
        &["remote"],
        &["remote", "add", "o"],
        &["remote", "push", "--force"],
        &["remote", "fetch", "o"],
        &["session"],
        &["session", "discard"],
        &["session", "journal", "--id", "x"],
        &["session", "adopt"],
    ];

    /// The interface the five top-level repo commands had as derived
    /// commands, which the generated ones keep: see [`interface_of`].
    #[cfg(feature = "git")]
    const REPO_INTERFACE: &[(&str, &[&str])] = &[
        ("status", &["--all", "--fetch"]),
        (
            "commit",
            &[
                "--all",
                "--changeset takes 1",
                "--message short -m takes 1",
                "--all × --changeset",
            ],
        ),
        ("discard", &["--all", "--force"]),
        ("conflicts", &[]),
        ("resolve", &["#1 required takes 1"]),
    ];

    /// The interface every `rdm session` command had as a derived command.
    #[cfg(feature = "git")]
    const SESSION_INTERFACE: &[(&str, &[&str])] = &[
        ("adopt", &["#1 required takes 1"]),
        ("discard", &["#1 required takes 1", "--force"]),
        ("gc", &[]),
        ("id", &[]),
        ("journal", &["--id takes 1"]),
        ("list", &[]),
    ];

    /// The interface every `rdm remote` command had as a derived command.
    #[cfg(feature = "git")]
    const REMOTE_INTERFACE: &[(&str, &[&str])] = &[
        ("add", &["#1 required takes 1", "#2 required takes 1"]),
        ("fetch", &["#1 takes 1"]),
        ("list", &[]),
        ("pull", &["#1 takes 1"]),
        ("push", &["#1 takes 1", "--force"]),
        ("remove", &["#1 required takes 1"]),
    ];

    #[cfg(feature = "git")]
    #[test]
    fn every_repo_command_keeps_its_interface() {
        use clap::error::ErrorKind::{
            ArgumentConflict, DisplayHelpOnMissingArgumentOrSubcommand, MissingRequiredArgument,
        };
        let pinned = |table: &[(&'static str, &'static [&'static str])]| {
            table
                .iter()
                .map(|(verb, facts)| (*verb, facts.to_vec()))
                .collect::<Vec<_>>()
        };
        let generated = generated_root();
        assert_top_level_interface(&generated, &pinned(REPO_INTERFACE));
        for (group, table) in [("session", SESSION_INTERFACE), ("remote", REMOTE_INTERFACE)] {
            assert_interface(
                group,
                generated.find_subcommand(group).unwrap(),
                &pinned(table),
            );
        }
        // What the derived commands made of the probes.
        let given = |args: &[(&str, usize)]| -> Probed {
            Ok(args
                .iter()
                .map(|(name, count)| ((*name).to_string(), *count))
                .collect())
        };
        let (_, surface) = first_party();
        assert_eq!(
            probe(&surface.augment(Cli::command()), REPO_PROBES),
            [
                given(&[("--message", 1)]),
                given(&[("--message", 1)]),
                given(&[("--all", 1), ("--message", 1)]),
                Err(ArgumentConflict),
                given(&[("--all", 1), ("--fetch", 1)]),
                given(&[("--all", 1), ("--force", 1)]),
                Err(MissingRequiredArgument),
                Err(DisplayHelpOnMissingArgumentOrSubcommand),
                Err(MissingRequiredArgument),
                given(&[("--force", 1)]),
                given(&[("#1", 1)]),
                Err(DisplayHelpOnMissingArgumentOrSubcommand),
                Err(MissingRequiredArgument),
                given(&[("--id", 1)]),
                Err(MissingRequiredArgument),
            ]
        );
    }

    /// The CLI's own commands, which no operation generates:
    /// `docs/specs/extensions/generated-commands.md#the-clis-own-commands`
    /// lists them. Each runs before an extension host exists or outside
    /// one, but for `op`, which is the entry point to the operations
    /// themselves.
    #[cfg(all(feature = "git", feature = "server"))]
    #[test]
    fn the_cli_s_own_commands_are_exactly_the_documented_list() {
        let cli = Cli::command();
        let own: BTreeSet<&str> = cli.get_subcommands().map(Command::get_name).collect();
        assert_eq!(
            own,
            BTreeSet::from(["init", "bootstrap", "op", "ext", "hook", "serve", "info"])
        );
        let mut built = Cli::command();
        built.build();
        assert!(built.find_subcommand("help").is_some(), "clap's help");
    }
}
