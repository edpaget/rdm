//! The generated command surface: each operation of a trusted executable
//! extension as `rdm <group> <verb>`, mapped onto clap from the
//! adapter-neutral [`CommandShape`] `rdm_host::adapter` builds.
//!
//! Only this mapping lives here — the schema-to-command rules are the
//! host's. Built-in operations are never generated (the derived CLI is
//! rdm's first-party surface), a group named like a derived command or a
//! reserved name is never generated, and a verb is never added to a
//! derived group, so no derived command's interface changes. What cannot
//! be generated is reported by `rdm ext doctor` ([`Surface::skipped`]) and
//! stays callable through `rdm op call`.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, ArgMatches, Command, CommandFactory};
use rdm_core::config::GlobalConfig;
use rdm_host::adapter::{BODY_FLAG, CommandShape, Param, ParamKind, ParamSource, Raw, ShapeError};
use rdm_host::{ExtensionHost, OperationSpec};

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
        let mut groups: Vec<Group> = Vec::new();
        let mut skipped = Vec::new();
        for (extension, spec) in host.operations() {
            if builtin.contains(extension) {
                continue;
            }
            let (group, verb) = spec
                .name
                .split_once('.')
                .unwrap_or((spec.name.as_str(), ""));
            let skip = |reason| Skipped {
                op: spec.name.clone(),
                extension: extension.to_string(),
                reason,
            };
            if RESERVED_GROUPS.contains(&group) {
                skipped.push(skip(SkipReason::ReservedGroup(group.to_string())));
                continue;
            }
            if derived.find_subcommand(group).is_some() {
                skipped.push(skip(SkipReason::DerivedGroup(group.to_string())));
                continue;
            }
            if verb == RESERVED_VERB {
                skipped.push(skip(SkipReason::ReservedVerb));
                continue;
            }
            let shape = match CommandShape::new(spec, &reserved) {
                Ok(shape) => shape,
                Err(error) => {
                    skipped.push(skip(SkipReason::Shape(error)));
                    continue;
                }
            };
            let op = GeneratedOp {
                extension: extension.to_string(),
                spec: spec.clone(),
                shape,
            };
            match groups.iter_mut().find(|known| known.name == group) {
                Some(known) => {
                    known.extensions.insert(extension.to_string());
                    known.ops.push(op);
                }
                None => groups.push(Group {
                    name: group.to_string(),
                    extensions: BTreeSet::from([extension.to_string()]),
                    ops: vec![op],
                }),
            }
        }
        groups.sort_by(|a, b| a.name.cmp(&b.name));
        for group in &mut groups {
            group.ops.sort_by(|a, b| a.shape.verb.cmp(&b.shape.verb));
        }
        Surface { groups, skipped }
    }

    /// Every generated command, as `(operation, "<group> <verb>")`.
    pub(crate) fn commands(&self) -> impl Iterator<Item = (&GeneratedOp, String)> {
        self.groups.iter().flat_map(|group| {
            group
                .ops
                .iter()
                .map(|op| (op, format!("{} {}", op.shape.group, op.shape.verb)))
        })
    }

    /// `derived` with one subcommand per generated group, and one per verb
    /// under it.
    pub(crate) fn augment(&self, derived: Command) -> Command {
        let mut command = derived;
        for group in &self.groups {
            let names: Vec<String> = group
                .extensions
                .iter()
                .map(|name| format!("`{name}`"))
                .collect();
            let about = if names.len() == 1 {
                format!("Operations of extension {}", names[0])
            } else {
                format!("Operations of extensions {}", names.join(", "))
            };
            let mut sub = Command::new(group.name.clone())
                .about(about)
                .subcommand_required(true)
                .arg_required_else_help(true);
            for op in &group.ops {
                let mut verb = Command::new(op.shape.verb.clone()).about(op.shape.summary.clone());
                for param in &op.shape.params {
                    verb = verb.arg(arg(param));
                }
                sub = sub.subcommand(verb);
            }
            command = command.subcommand(sub);
        }
        command
    }

    /// The generated command `matches` chose, with its own matches.
    pub(crate) fn matched<'m>(
        &self,
        matches: &'m ArgMatches,
    ) -> Option<(&GeneratedOp, &'m ArgMatches)> {
        let (group, group_matches) = matches.subcommand()?;
        let group = self.groups.iter().find(|known| known.name == group)?;
        let (verb, verb_matches) = group_matches.subcommand()?;
        let op = group.ops.iter().find(|op| op.shape.verb == verb)?;
        Some((op, verb_matches))
    }
}

/// The clap id of `param`, namespaced so it never clashes with a global
/// option's.
fn id(param: &Param) -> String {
    format!("prop:{}", param.property)
}

/// `param` as a clap argument.
fn arg(param: &Param) -> Arg {
    let mut arg = Arg::new(id(param)).value_name(param.value_name());
    arg = match param.source {
        ParamSource::Flag | ParamSource::Body => arg.long(param.flag.clone()),
        ParamSource::Positional(index) => arg.index(index + 1),
    };
    arg = match (&param.kind, param.source) {
        (ParamKind::Switch, _) => arg.action(ArgAction::SetTrue),
        (ParamKind::List(_), ParamSource::Positional(_)) => {
            arg.action(ArgAction::Append).num_args(1..)
        }
        (ParamKind::List(_), _) => arg.action(ArgAction::Append).value_delimiter(','),
        _ => arg.action(ArgAction::Set),
    };
    if let Some(values) = &param.possible_values {
        arg = arg.value_parser(PossibleValuesParser::new(values.clone()));
    }
    if let Some(var) = &param.env {
        arg = arg.env(var.clone());
    }
    // A required body may come from piped stdin, so clap never requires it;
    // the host's validation does, after the body is resolved.
    arg = arg.required(param.required && param.source != ParamSource::Body);
    let help = match (param.source, param.required, &param.help) {
        (ParamSource::Body, true, Some(help)) => Some(format!("{help} (or piped on stdin)")),
        (ParamSource::Body, true, None) => Some("The body (or piped on stdin)".to_string()),
        (_, _, help) => help.clone(),
    };
    if let Some(help) = help {
        arg = arg.help(help);
    }
    arg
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
        if matches.get_flag("no_index") {
            eprintln!(
                "warning: --no-index is deprecated and has no effect; INDEX.md is no longer regenerated on mutation."
            );
        }
        let invocation = crate::commands::generated::Invocation {
            raw: raw_values(&op.shape, verb_matches),
            root: matches.get_one::<PathBuf>("root").cloned(),
            format: matches.get_one::<OutputFormat>("format").copied(),
        };
        crate::commands::generated::run(&mut host, op, invocation, &global)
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
        let mut builder = ExtensionHost::builder(rdm_core::builtin_kinds::builtin());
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
