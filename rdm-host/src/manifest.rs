//! What an extension declares about itself: its [`Manifest`], the
//! [`OperationSpec`]s it offers, and their [`AdapterHints`].
//!
//! Every type here is `Serialize + Deserialize`: the same JSON is what an
//! executable extension will answer `initialize` with.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rdm_kernel::edge::{LINKS_TO, REFERS_TO};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::event::{EventName, Subscription};
use crate::http::{AssetSpec, RouteSpec};
use crate::schema::{Schema, SchemaError};
use crate::ui::SlotSpec;

/// The version of the host API this host implements, versioned separately
/// from rdm releases. An extension's [`Manifest::api`] must match it.
pub const API_VERSION: &str = "0.1.15";

/// The host API version as a [`Version`].
///
/// # Panics
///
/// Never: [`API_VERSION`] is a valid semantic version.
#[must_use]
pub fn api_version() -> Version {
    Version::parse(API_VERSION).expect("API_VERSION is a valid semantic version")
}

/// What an extension declares about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The extension's name: lowercase kebab-case (`tasks`, `acme-dag`).
    pub name: String,
    /// The extension's own version.
    pub version: Version,
    /// The host API versions it works with; must match [`API_VERSION`].
    pub api: VersionReq,
    /// Other extensions it needs, by name and version range. It is
    /// registered after them, and refused when one is missing, out of
    /// range or itself refused.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requires: BTreeMap<String, VersionReq>,
    /// The operations it offers.
    #[serde(default)]
    pub operations: Vec<OperationSpec>,
    /// The write-path events it subscribes to, at most one subscription
    /// per event. It must handle each in
    /// [`Extension::event`](crate::extension::Extension::event).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscriptions: Vec<Subscription>,
    /// The HTTP routes it serves, each with one of its operations, below
    /// the mount its embedder gives it ([`http`](crate::http)). An extension
    /// that declares any, or an asset, should require host API `^0.1.8`,
    /// the first that knows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<RouteSpec>,
    /// The static files it serves, below the same mount.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<AssetSpec>,
    /// The places in the server's own pages it fills, each with one of its
    /// operations ([`ui`](crate::ui)). An extension that declares any should
    /// require host API `^0.1.11`, the first that knows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<SlotSpec>,
    /// The frontmatter fields it adds to kinds it does not own. An extension
    /// that declares any should require host API `^0.1.10`, the first that
    /// knows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldSpec>,
}

/// One top-level frontmatter field an extension adds to a kind it does not
/// own ([`Manifest::fields`]).
///
/// The host checks a value against [`schema`](Self::schema) when a write
/// changes it. The field is never required, and a document keeps it when the
/// extension is gone.
///
/// # Examples
///
/// ```
/// use rdm_host::{FieldReference, FieldSpec};
/// use serde_json::json;
///
/// let blocks: FieldSpec = serde_json::from_value(json!({
///     "kind": "task",
///     "field": "acme_blocks",
///     "schema": { "type": "array", "items": { "type": "string" } },
///     "reference": { "rel": "blocks" }
/// }))
/// .unwrap();
/// assert_eq!(blocks.reference, Some(FieldReference { rel: "blocks".to_string() }));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldSpec {
    /// The kind it adds the field to: one kind, so an extension adding it to
    /// several lists it once for each.
    pub kind: String,
    /// The frontmatter key: lowercase snake_case, beginning with the first
    /// word of the extension's name and an underscore (`acme_blocks` for
    /// `acme-dag`).
    pub field: String,
    /// The JSON Schema (the supported subset) its value satisfies.
    pub schema: Value,
    /// Set when the field holds references: every string in its value, at
    /// any depth, is then a whole `rdm:` link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<FieldReference>,
}

/// What a contributed reference field says of its links
/// ([`FieldSpec::reference`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldReference {
    /// The relation of its links' edges: lowercase kebab-case, and neither
    /// `links-to` nor `refers-to`, which are the kernel's.
    pub rel: String,
}

impl FieldSpec {
    /// Why extension `extension` may not declare the field, if it may not.
    fn problem(&self, extension: &str) -> Option<String> {
        let first = extension.split('-').next().unwrap_or(extension);
        let prefix = format!("{first}_");
        if !is_snake_case(&self.field) {
            return Some("a field name is lowercase snake_case (e.g. `acme_blocks`)".to_string());
        }
        if !self.field.starts_with(&prefix) {
            return Some(format!(
                "its name must begin with `{prefix}`, the first word of the extension's name, so \
                 that no other extension's field is taken for it"
            ));
        }
        let rel = &self.reference.as_ref()?.rel;
        if !is_kebab_case(rel) {
            return Some(format!(
                "its relation `{rel}` is not lowercase kebab-case (e.g. `blocks`)"
            ));
        }
        [LINKS_TO, REFERS_TO]
            .contains(&rel.as_str())
            .then(|| format!("its relation `{rel}` is one rdm gives links itself — name another"))
    }
}

/// One named, schema-described unit of behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationSpec {
    /// `<group>.<verb>`, both lowercase kebab-case (`task.list`).
    pub name: String,
    /// A one-line summary.
    pub summary: String,
    /// The JSON Schema (the supported subset) its input satisfies.
    pub input: Value,
    /// The JSON Schema (the supported subset) its output satisfies.
    pub output: Value,
    /// Whether it may stage writes. A read-only operation that stages a
    /// write fails.
    #[serde(default)]
    pub mutates: bool,
    /// Advisory hints for adapters rendering it.
    #[serde(default)]
    pub hints: AdapterHints,
    /// The output formats the extension renders this operation's output in
    /// itself, through [`Extension::render`](crate::extension::Extension::render).
    /// An adapter asks for these and renders any other format generically.
    ///
    /// Unlike [`hints`](Self::hints), this is a promise the host acts on: it
    /// sends a render request only for a format listed here. An extension
    /// that lists any should require host API `^0.1.1`, the first that
    /// knows it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renders: Vec<RenderFormat>,
    /// Whether the extension describes this operation's output in the
    /// shared rendering vocabulary itself, through
    /// [`Extension::view`](crate::extension::Extension::view). An adapter
    /// asks for a view, and renders it as text or markdown, only when this
    /// is set; otherwise it renders the output generically.
    ///
    /// Like [`renders`](Self::renders), a promise the host acts on. An
    /// extension that sets it should require host API `^0.1.7`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub view: bool,
}

/// An output format other than JSON, which an extension may render an
/// operation's output in itself ([`OperationSpec::renders`]).
///
/// # Examples
///
/// ```
/// use rdm_host::RenderFormat;
///
/// assert_eq!(RenderFormat::Markdown.to_string(), "markdown");
/// assert_eq!(
///     serde_json::from_str::<RenderFormat>("\"human\"").unwrap(),
///     RenderFormat::Human
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RenderFormat {
    /// Text for a person at a terminal.
    Human,
    /// A table.
    Table,
    /// Markdown.
    Markdown,
}

impl fmt::Display for RenderFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RenderFormat::Human => "human",
            RenderFormat::Table => "table",
            RenderFormat::Markdown => "markdown",
        })
    }
}

/// Advisory hints for an adapter rendering an operation, each naming a
/// top-level property of the input schema (or, for
/// [`conflicts`](Self::conflicts), [`requires`](Self::requires) and
/// [`required_unless`](Self::required_unless), one of its
/// [`adapter_flags`](Self::adapter_flags)). A transport that ignores them
/// still works.
///
/// Together they state a whole command interface: its positionals, where
/// its body comes from, its flags' spellings, which of them may not be
/// given together, which need another or stand in for another, the flags
/// that are the adapter's own, and where the
/// command sits. Every hint but `positional`, `env` and `body` was added in
/// host API `0.1.7`; an extension using one should require `^0.1.7`.
///
/// # Examples
///
/// ```
/// use rdm_host::{AdapterFlag, AdapterHints, BodyInput, CommandHint, FlagHint};
///
/// let hints = AdapterHints::default()
///     .positional(&["slug"])
///     .project("project")
///     .body("body", BodyInput::Editor)
///     .flag("tags", FlagHint::default().long("tag"))
///     .conflict("tags", "add_tag")
///     .adapter_flag(AdapterFlag::ignored("no-plan-review", None))
///     .command(CommandHint::default().group_about("Manage tasks"));
/// assert_eq!(hints.positional, ["slug"]);
/// assert_eq!(hints.body_input, Some(BodyInput::Editor));
/// assert_eq!(hints.flags["tags"].long.as_deref(), Some("tag"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterHints {
    /// Properties taken positionally on a command line, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positional: Vec<String>,
    /// Properties that take their default from an environment variable:
    /// property name to variable name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The property that is the document body, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Where the body comes from besides `--body`. Absent, the adapter's
    /// default: a required body may be piped on stdin, an optional one is
    /// `--body` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_input: Option<BodyInput>,
    /// The property naming the project: an optional flag the adapter fills,
    /// when it is not given, from its own project resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Per-property flag spelling and value handling, by property.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub flags: BTreeMap<String, FlagHint>,
    /// Pairs of parameters that may not be given together, each an input
    /// property or the name of one of [`adapter_flags`](Self::adapter_flags)
    /// — or, beside an editor body ([`BodyInput::edits`]), the `no-edit`
    /// switch it adds. So may the names in [`requires`](Self::requires),
    /// [`required_unless`](Self::required_unless) and
    /// [`requires_one_of`](Self::requires_one_of).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<[String; 2]>,
    /// Pairs `[a, b]`: `a` may be given only together with `b`. Each an
    /// input property or the name of one of
    /// [`adapter_flags`](Self::adapter_flags).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<[String; 2]>,
    /// Pairs `[a, b]`: `a` must be given unless `b` is. Each an input
    /// property or the name of one of [`adapter_flags`](Self::adapter_flags);
    /// `a` is one the input schema does not require.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_unless: Vec<[String; 2]>,
    /// Entries `(a, [b, …])`: `a` may be given only together with at least
    /// one of the others. Each name an input property or the name of one of
    /// [`adapter_flags`](Self::adapter_flags).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_one_of: Vec<(String, Vec<String>)>,
    /// Flags that are the adapter's, not input properties.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adapter_flags: Vec<AdapterFlag>,
    /// Where the operation sits on a command line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandHint>,
    /// Whether the operation acts on the machine the adapter runs on: it
    /// writes files outside the plan repo, mutates a git repository or
    /// spawns a process. It runs in the adapter's working directory and
    /// environment, which it reads from the process, and resolves the paths
    /// it is given there; the plan root is a workspace fact. Its
    /// effects are not part of the call's changeset and are not undone
    /// when the call fails. An adapter serving remote callers never offers
    /// a local operation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
}

/// Where an operation's body comes from besides `--body`
/// ([`AdapterHints::body_input`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BodyInput {
    /// `--body` only: stdin is never read and no editor opens.
    Flag,
    /// `--body`, else piped stdin; no editor opens.
    Piped,
    /// `--body`, else piped stdin, else an editor at a terminal unless the
    /// adapter's `--no-edit` is given (which the adapter adds).
    Editor,
    /// `--body`, else an editor at a terminal unless the adapter's
    /// `--no-edit` is given (which the adapter adds); stdin is never read.
    FlagOrEditor,
}

impl BodyInput {
    /// Whether the body may come from an editor, so the adapter adds
    /// `--no-edit` to suppress it.
    #[must_use]
    pub fn edits(self) -> bool {
        matches!(self, BodyInput::Editor | BodyInput::FlagOrEditor)
    }
}

/// How one property is spelled and read as a flag
/// ([`AdapterHints::flags`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagHint {
    /// The flag's spelling, without `--` (`tags` as `tag`); the property's
    /// name, `_` read as `-`, when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long: Option<String>,
    /// A one-character spelling beside the long one (`m`, read as `-m`,
    /// `-m v` and `-mv`); none when absent. ASCII alphanumeric, not `h` or
    /// `V` (help and version), and not shared with another parameter of the
    /// operation. Since API `0.1.7`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<char>,
    /// The name of its value in help (`SHA`); the flag upper-cased when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_name: Option<String>,
    /// Whether a list flag's value is split at commas (`--tags a,b`); true
    /// when absent. False keeps `--tag a,b` one value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comma_separated: Option<bool>,
    /// Whether one occurrence of a list flag takes several values
    /// (`--from a b`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple_values: bool,
    /// Whether the flag's value may start with `-` (`--body "- a list"`),
    /// rather than being read as another flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hyphen_values: bool,
}

impl FlagHint {
    /// The hint with flag spelling `long`.
    #[must_use]
    pub fn long(mut self, long: impl Into<String>) -> FlagHint {
        self.long = Some(long.into());
        self
    }

    /// The hint with the one-character spelling `short` (`-m`).
    #[must_use]
    pub fn short(mut self, short: char) -> FlagHint {
        self.short = Some(short);
        self
    }

    /// The hint with value name `name`.
    #[must_use]
    pub fn value_name(mut self, name: impl Into<String>) -> FlagHint {
        self.value_name = Some(name.into());
        self
    }

    /// The hint with commas splitting a list flag's values or not.
    #[must_use]
    pub fn comma_separated(mut self, split: bool) -> FlagHint {
        self.comma_separated = Some(split);
        self
    }

    /// The hint with one occurrence taking several values.
    #[must_use]
    pub fn multiple_values(mut self) -> FlagHint {
        self.multiple_values = true;
        self
    }

    /// The hint with the flag's value allowed to start with `-`.
    #[must_use]
    pub fn hyphen_values(mut self) -> FlagHint {
        self.hyphen_values = true;
        self
    }
}

/// A flag that is the adapter's, not an input property
/// ([`AdapterHints::adapter_flags`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterFlag {
    /// The flag, without `--` (`no-edit`).
    pub flag: String,
    /// Its help text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// What the adapter does with it.
    #[serde(flatten)]
    pub action: AdapterAction,
}

impl AdapterFlag {
    /// A flag accepted for callers that still pass it, with no effect.
    #[must_use]
    pub fn ignored(flag: impl Into<String>, help: Option<&str>) -> AdapterFlag {
        AdapterFlag {
            flag: flag.into(),
            help: help.map(str::to_string),
            action: AdapterAction::Ignored,
        }
    }

    /// A flag whose value becomes call-context entry `key`.
    #[must_use]
    pub fn context(
        flag: impl Into<String>,
        key: impl Into<String>,
        value_name: Option<&str>,
        help: Option<&str>,
    ) -> AdapterFlag {
        AdapterFlag {
            flag: flag.into(),
            help: help.map(str::to_string),
            action: AdapterAction::Context {
                key: key.into(),
                value_name: value_name.map(str::to_string),
            },
        }
    }

    /// A switch printing only output property `property`, its lines
    /// numbered.
    #[must_use]
    pub fn numbered(
        flag: impl Into<String>,
        property: impl Into<String>,
        help: Option<&str>,
    ) -> AdapterFlag {
        AdapterFlag {
            flag: flag.into(),
            help: help.map(str::to_string),
            action: AdapterAction::Numbered {
                property: property.into(),
            },
        }
    }

    /// A switch printing only output property `property`, as given, on one
    /// line — nothing when it is `null` or absent — whatever the format.
    #[must_use]
    pub fn value(
        flag: impl Into<String>,
        property: impl Into<String>,
        help: Option<&str>,
    ) -> AdapterFlag {
        AdapterFlag {
            flag: flag.into(),
            help: help.map(str::to_string),
            action: AdapterAction::Value {
                property: property.into(),
            },
        }
    }

    /// Whether the flag takes a value.
    #[must_use]
    pub fn takes_value(&self) -> bool {
        matches!(self.action, AdapterAction::Context { .. })
    }
}

/// What an adapter does with one of its own flags ([`AdapterFlag`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum AdapterAction {
    /// Nothing: a switch accepted and ignored.
    Ignored,
    /// The flag's value becomes call-context entry `key`.
    Context {
        /// The call-context key.
        key: String,
        /// The name of its value in help.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_name: Option<String>,
    },
    /// A switch: print only output property `property`, each line numbered;
    /// refused with a structured output format.
    Numbered {
        /// The output property printed.
        property: String,
    },
    /// A switch: print only output property `property`, as given, on one
    /// line, or nothing when the output or the property is `null` or
    /// absent. It takes precedence over the output format, so it is never
    /// refused with one (`config get --raw`).
    Value {
        /// The output property printed.
        property: String,
    },
}

/// Where an operation sits on a command line ([`AdapterHints::command`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandHint {
    /// The command's words. Absent, `<group> <verb>`; one word, a top-level
    /// verb; none, no command at all (the operation is callable by name
    /// only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<Vec<String>>,
    /// Other names of the command's last word.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// Long help, shown under the summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// The help line of the command's parent group (`Manage tasks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_about: Option<String>,
    /// A boolean output property: when the output has it `true`, the
    /// adapter prints the output as usual and then exits with a failure
    /// status (`link check` on a broken link).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fails_when: Option<String>,
    /// Whether the command runs with or without a plan repo: without one,
    /// the operation is called over an empty store (`describe`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_plan_repo: bool,
    /// Whether the command's warnings stay on stderr under a structured
    /// output format: it prints its output alone, never wrapped with its
    /// warnings, for commands whose JSON scripts read as a fixed shape.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub warnings_on_stderr: bool,
    /// An integer output property: once the output is printed, in any
    /// format, the command exits with its value when it is nonzero (`verify
    /// run`, whose status is its command's). Never set together with
    /// `fails_when`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exits_with: Option<String>,
    /// Whether the adapter puts its command reference in the call context
    /// (entry `adapter.commands`): every operation registered with its full
    /// host, in registration order, each with the command that runs it in
    /// this adapter, or `null` for none, as `[{operation, command}]`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub command_reference: bool,
}

impl CommandHint {
    /// The hint with command words `path`.
    #[must_use]
    pub fn path(mut self, path: &[&str]) -> CommandHint {
        self.path = Some(path.iter().map(ToString::to_string).collect());
        self
    }

    /// The hint with one more alias.
    #[must_use]
    pub fn alias(mut self, alias: impl Into<String>) -> CommandHint {
        self.aliases.push(alias.into());
        self
    }

    /// The hint with long help `about`.
    #[must_use]
    pub fn about(mut self, about: impl Into<String>) -> CommandHint {
        self.about = Some(about.into());
        self
    }

    /// The hint with parent-group help line `about`.
    #[must_use]
    pub fn group_about(mut self, about: impl Into<String>) -> CommandHint {
        self.group_about = Some(about.into());
        self
    }

    /// The hint with the command failing when output property `property`
    /// is `true`.
    #[must_use]
    pub fn fails_when(mut self, property: impl Into<String>) -> CommandHint {
        self.fails_when = Some(property.into());
        self
    }

    /// The hint with the command running with or without a plan repo.
    #[must_use]
    pub fn without_plan_repo(mut self) -> CommandHint {
        self.without_plan_repo = true;
        self
    }

    /// The hint with the command's warnings kept on stderr under every
    /// output format.
    #[must_use]
    pub fn warnings_on_stderr(mut self) -> CommandHint {
        self.warnings_on_stderr = true;
        self
    }

    /// The hint with the command exiting with integer output property
    /// `property`'s value when it is nonzero.
    #[must_use]
    pub fn exits_with(mut self, property: impl Into<String>) -> CommandHint {
        self.exits_with = Some(property.into());
        self
    }

    /// The hint with the adapter's command reference in the call context
    /// ([`command_reference`](Self::command_reference)).
    #[must_use]
    pub fn with_command_reference(mut self) -> CommandHint {
        self.command_reference = true;
        self
    }
}

impl AdapterHints {
    /// The hints with positionals `names`, in order.
    #[must_use]
    pub fn positional(mut self, names: &[&str]) -> AdapterHints {
        self.positional = names.iter().map(ToString::to_string).collect();
        self
    }

    /// The hints with property `property` defaulting from variable `var`.
    #[must_use]
    pub fn env(mut self, property: impl Into<String>, var: impl Into<String>) -> AdapterHints {
        self.env.insert(property.into(), var.into());
        self
    }

    /// The hints with property `property` naming the project.
    #[must_use]
    pub fn project(mut self, property: impl Into<String>) -> AdapterHints {
        self.project = Some(property.into());
        self
    }

    /// The hints with property `property` the body, read as `input` says.
    #[must_use]
    pub fn body(mut self, property: impl Into<String>, input: BodyInput) -> AdapterHints {
        self.body = Some(property.into());
        self.body_input = Some(input);
        self
    }

    /// The hints with property `property`'s flag spelt and read as `hint`.
    #[must_use]
    pub fn flag(mut self, property: impl Into<String>, hint: FlagHint) -> AdapterHints {
        self.flags.insert(property.into(), hint);
        self
    }

    /// The hints with `a` and `b` refused together.
    #[must_use]
    pub fn conflict(mut self, a: impl Into<String>, b: impl Into<String>) -> AdapterHints {
        self.conflicts.push([a.into(), b.into()]);
        self
    }

    /// The hints with `a` given only together with `b`.
    #[must_use]
    pub fn requires(mut self, a: impl Into<String>, b: impl Into<String>) -> AdapterHints {
        self.requires.push([a.into(), b.into()]);
        self
    }

    /// The hints with `a` required unless `b` is given.
    #[must_use]
    pub fn required_unless(mut self, a: impl Into<String>, b: impl Into<String>) -> AdapterHints {
        self.required_unless.push([a.into(), b.into()]);
        self
    }

    /// The hints with `a` given only together with at least one of
    /// `others`.
    #[must_use]
    pub fn requires_one_of(mut self, a: impl Into<String>, others: &[&str]) -> AdapterHints {
        self.requires_one_of
            .push((a.into(), others.iter().map(ToString::to_string).collect()));
        self
    }

    /// The hints with one more adapter flag.
    #[must_use]
    pub fn adapter_flag(mut self, flag: AdapterFlag) -> AdapterHints {
        self.adapter_flags.push(flag);
        self
    }

    /// The hints with the command placed as `command` says.
    #[must_use]
    pub fn command(mut self, command: CommandHint) -> AdapterHints {
        self.command = Some(command);
        self
    }

    /// The hints with the operation acting on the adapter's own machine
    /// ([`local`](Self::local)).
    #[must_use]
    pub fn local(mut self) -> AdapterHints {
        self.local = true;
        self
    }
}

/// Why a manifest is invalid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "kebab-case")]
pub enum ManifestError {
    /// The extension name is not lowercase kebab-case.
    InvalidExtensionName {
        /// The name given.
        name: String,
    },
    /// An operation name is not `<group>.<verb>` in lowercase kebab-case.
    InvalidOperationName {
        /// The name given.
        op: String,
    },
    /// Two operations of the manifest share a name.
    DuplicateOperation {
        /// The repeated name.
        op: String,
    },
    /// An adapter hint names a property the input schema does not declare.
    InvalidHint {
        /// The operation.
        op: String,
        /// The property hinted.
        property: String,
    },
    /// An adapter hint names a property the output schema does not declare
    /// (a numbered or value adapter flag's printed property, or a command's
    /// `fails_when` or `exits_with`).
    InvalidOutputHint {
        /// The operation.
        op: String,
        /// The property hinted.
        property: String,
    },
    /// A `command` hint sets two members that cannot both apply
    /// (`fails_when` and `exits_with`, which each decide the exit status).
    ExclusiveHints {
        /// The operation.
        op: String,
        /// The first member set.
        first: String,
        /// The second member set.
        second: String,
    },
    /// A subscription names no kind.
    EmptySubscription {
        /// The event subscribed to.
        event: EventName,
    },
    /// Two subscriptions name the same event.
    DuplicateSubscription {
        /// The repeated event.
        event: EventName,
    },
    /// A route cannot be declared as it is.
    InvalidRoute {
        /// The route, `<method> <path>`.
        route: String,
        /// Why.
        why: String,
    },
    /// An asset cannot be declared as it is.
    InvalidAsset {
        /// Its path.
        path: String,
        /// Why.
        why: String,
    },
    /// A slot cannot be filled as declared.
    InvalidSlot {
        /// The slot.
        slot: String,
        /// Why.
        why: String,
    },
    /// A contributed field cannot be declared as it is.
    InvalidField {
        /// The kind it is added to.
        kind: String,
        /// The field.
        field: String,
        /// Why.
        why: String,
    },
    /// Two contributed fields share a kind and a name.
    DuplicateField {
        /// The kind.
        kind: String,
        /// The field.
        field: String,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::InvalidExtensionName { name } => write!(
                f,
                "extension name `{name}` is not lowercase kebab-case (e.g. `acme-dag`)"
            ),
            ManifestError::InvalidOperationName { op } => write!(
                f,
                "operation name `{op}` is not `<group>.<verb>` in lowercase kebab-case \
                 (e.g. `task.list`)"
            ),
            ManifestError::DuplicateOperation { op } => {
                write!(f, "operation `{op}` is declared more than once")
            }
            ManifestError::InvalidHint { op, property } => write!(
                f,
                "operation `{op}` hints property `{property}`, which its input schema does \
                 not declare under `properties`"
            ),
            ManifestError::InvalidOutputHint { op, property } => write!(
                f,
                "operation `{op}` hints output property `{property}`, which its output schema \
                 does not declare under `properties`"
            ),
            ManifestError::ExclusiveHints { op, first, second } => write!(
                f,
                "operation `{op}`'s command hint sets both `{first}` and `{second}`; set one"
            ),
            ManifestError::EmptySubscription { event } => write!(
                f,
                "its `{event}` subscription names no kind — list the kinds whose documents \
                 it handles"
            ),
            ManifestError::DuplicateSubscription { event } => write!(
                f,
                "it subscribes to `{event}` more than once — merge the subscriptions' kinds \
                 into one"
            ),
            ManifestError::InvalidRoute { route, why } => write!(f, "route `{route}`: {why}"),
            ManifestError::InvalidAsset { path, why } => write!(f, "asset `{path}`: {why}"),
            ManifestError::InvalidSlot { slot, why } => write!(f, "slot `{slot}`: {why}"),
            ManifestError::InvalidField { kind, field, why } => {
                write!(f, "field `{field}` on kind `{kind}`: {why}")
            }
            ManifestError::DuplicateField { kind, field } => {
                write!(
                    f,
                    "field `{field}` on kind `{kind}` is declared more than once"
                )
            }
        }
    }
}

impl std::error::Error for ManifestError {}

/// Whether `name` is lowercase kebab-case: lowercase ASCII words of
/// letters and digits, starting with a letter, joined by single hyphens.
///
/// # Examples
///
/// ```
/// use rdm_host::manifest::is_kebab_case;
///
/// assert!(is_kebab_case("acme-dag"));
/// assert!(!is_kebab_case("Acme"));
/// assert!(!is_kebab_case("a--b"));
/// assert!(!is_kebab_case("-a"));
/// ```
#[must_use]
pub fn is_kebab_case(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// Whether `name` is lowercase snake_case: lowercase ASCII words of letters
/// and digits, starting with a letter, joined by single underscores.
fn is_snake_case(name: &str) -> bool {
    !name.contains('-') && is_kebab_case(&name.replace('_', "-"))
}

/// Whether `name` is an operation name: `<group>.<verb>`, both
/// [kebab-case](is_kebab_case).
///
/// # Examples
///
/// ```
/// use rdm_host::manifest::is_operation_name;
///
/// assert!(is_operation_name("task.list"));
/// assert!(is_operation_name("graph.topo-sort"));
/// assert!(!is_operation_name("task"));
/// assert!(!is_operation_name("task.list.all"));
/// ```
#[must_use]
pub fn is_operation_name(name: &str) -> bool {
    match name.split_once('.') {
        Some((group, verb)) => is_kebab_case(group) && is_kebab_case(verb),
        None => false,
    }
}

impl Manifest {
    /// Checks the manifest's names, hints and subscriptions: the extension
    /// and every operation are well named, no operation name repeats, every
    /// hinted property is a top-level property of its operation's input
    /// schema (a conflict's, requires' or required-unless' may instead be
    /// one of its adapter flags, or `no-edit` beside an editor body, and a
    /// numbered or value adapter flag's or the command's `fails_when` or
    /// `exits_with` is a top-level property of its output schema, and no
    /// command sets both of those), every subscription names a kind
    /// and an event no other subscription names, and every route and asset
    /// is one it may declare: a well-formed path, a route's operation its
    /// own, not local and, for `GET`, not mutating, an asset's content
    /// given once, and no two for the same method and paths; every slot is
    /// one of [`SLOTS`](crate::ui::SLOTS), filled once, with an operation of
    /// its own that is neither local nor mutating; and every contributed
    /// field and its relation are well named, no field declared twice for one
    /// kind.
    ///
    /// Schemas are not compiled here; see [`OperationSpec::compile`].
    ///
    /// # Errors
    ///
    /// Returns the first [`ManifestError`] found.
    pub fn check(&self) -> Result<(), ManifestError> {
        if !is_kebab_case(&self.name) {
            return Err(ManifestError::InvalidExtensionName {
                name: self.name.clone(),
            });
        }
        let mut seen = BTreeSet::new();
        for op in &self.operations {
            if !is_operation_name(&op.name) {
                return Err(ManifestError::InvalidOperationName {
                    op: op.name.clone(),
                });
            }
            if !seen.insert(op.name.as_str()) {
                return Err(ManifestError::DuplicateOperation {
                    op: op.name.clone(),
                });
            }
            let properties: BTreeSet<&str> = op
                .input
                .get("properties")
                .and_then(Value::as_object)
                .map(|props| props.keys().map(String::as_str).collect())
                .unwrap_or_default();
            let hints = &op.hints;
            let mut adapter_flags: BTreeSet<&str> = hints
                .adapter_flags
                .iter()
                .map(|flag| flag.flag.as_str())
                .collect();
            // An editor body's `--no-edit` is the adapter's, and may be named
            // as one of its flags.
            if hints.body.is_some() && hints.body_input.is_some_and(BodyInput::edits) {
                adapter_flags.insert(crate::adapter::NO_EDIT_FLAG);
            }
            let one_of = hints
                .requires_one_of
                .iter()
                .flat_map(|(a, others)| std::iter::once(a).chain(others));
            let conflicting = hints
                .conflicts
                .iter()
                .chain(&hints.requires)
                .chain(&hints.required_unless)
                .flatten()
                .chain(one_of)
                .filter(|name| !adapter_flags.contains(name.as_str()));
            let hinted = hints
                .positional
                .iter()
                .chain(hints.env.keys())
                .chain(hints.body.iter())
                .chain(hints.project.iter())
                .chain(hints.flags.keys())
                .chain(conflicting);
            for property in hinted {
                if !properties.contains(property.as_str()) {
                    return Err(ManifestError::InvalidHint {
                        op: op.name.clone(),
                        property: property.clone(),
                    });
                }
            }
            let outputs: BTreeSet<&str> = op
                .output
                .get("properties")
                .and_then(Value::as_object)
                .map(|props| props.keys().map(String::as_str).collect())
                .unwrap_or_default();
            let numbered = hints
                .adapter_flags
                .iter()
                .filter_map(|flag| match &flag.action {
                    AdapterAction::Numbered { property } | AdapterAction::Value { property } => {
                        Some(property)
                    }
                    _ => None,
                });
            if let Some(command) = &hints.command
                && command.fails_when.is_some()
                && command.exits_with.is_some()
            {
                return Err(ManifestError::ExclusiveHints {
                    op: op.name.clone(),
                    first: "fails_when".to_string(),
                    second: "exits_with".to_string(),
                });
            }
            let statuses = hints
                .command
                .iter()
                .flat_map(|command| command.fails_when.iter().chain(command.exits_with.iter()));
            for property in numbered.chain(statuses) {
                if !outputs.contains(property.as_str()) {
                    return Err(ManifestError::InvalidOutputHint {
                        op: op.name.clone(),
                        property: property.clone(),
                    });
                }
            }
        }
        let mut events = BTreeSet::new();
        for subscription in &self.subscriptions {
            if subscription.kinds.is_empty() {
                return Err(ManifestError::EmptySubscription {
                    event: subscription.event,
                });
            }
            if !events.insert(subscription.event) {
                return Err(ManifestError::DuplicateSubscription {
                    event: subscription.event,
                });
            }
        }
        let mut fields = BTreeSet::new();
        for spec in &self.fields {
            let FieldSpec { kind, field, .. } = spec;
            if let Some(why) = spec.problem(&self.name) {
                return Err(ManifestError::InvalidField {
                    kind: kind.clone(),
                    field: field.clone(),
                    why,
                });
            }
            if !fields.insert((kind, field)) {
                return Err(ManifestError::DuplicateField {
                    kind: kind.clone(),
                    field: field.clone(),
                });
            }
        }
        crate::http::check(self)?;
        crate::ui::check(self)
    }
}

impl OperationSpec {
    /// Compiles the input and output schemas.
    ///
    /// # Errors
    ///
    /// Returns the [`SchemaError`] of the first schema that does not
    /// compile, input first.
    pub fn compile(&self) -> Result<(Schema, Schema), SchemaError> {
        Ok((
            Schema::compile(&self.input)?,
            Schema::compile(&self.output)?,
        ))
    }
}
