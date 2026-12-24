//! An operation as an adapter sees it: the command it is
//! ([`CommandShape`]), its arguments' values turned into the operation's
//! input ([`CommandShape::input`]), and its output described for a person
//! when the extension does not describe it itself ([`Generic`], a
//! [`View`]).
//!
//! Nothing here is tied to a command-line parser: an adapter maps a
//! [`CommandShape`]'s [`Param`]s onto its own arguments (rdm's CLI onto
//! clap), hands their raw text back as [`Raw`] values, and prints a
//! [`Generic`] in its own formats.
//!
//! # How a schema and its hints become a command
//!
//! - **Parameters.** Every property under the input schema's `properties`
//!   is one [`Param`], and so is every name in `required` that
//!   `properties` does not declare (untyped). The root schema must be an
//!   object schema, or have no `type`.
//! - **Sources.** A property the hints name `body` is read from `--body`,
//!   whatever its name ([`ParamSource::Body`]); those the hints name
//!   `positional` are positionals, in hint order; every other one is a flag
//!   `--<property>`, `_` read as `-` (`due_date` is `--due-date`).
//! - **Kinds**, from the property's `type` (`null` removed), `enum` and
//!   `items`: an optional `boolean` flag with no env hint is a switch;
//!   any other `boolean` takes `true` or `false`; `integer` and `number`
//!   are parsed as JSON numbers; `string` is taken as given; an `enum`
//!   gives the possible values; an `array` of a scalar item is a list;
//!   anything else is JSON text, and a property with no `type` is JSON when
//!   it parses and text otherwise.
//! - **Required.** A property in `required` is required — except the
//!   body, which an adapter may read from elsewhere (rdm reads a required
//!   body from piped stdin) and which the host's validation then requires,
//!   the `project` hint's property, which the adapter resolves itself (one
//!   the schema does not require is filled in only when its resolution
//!   finds a project, and otherwise left out for the operation to judge),
//!   and a property whose schema gives a `default`, which stands in for it.
//!   An env hint names the variable whose value stands in for an absent
//!   argument — but for a property that is one side of a `conflicts` pair,
//!   whose variable stands in only when neither it nor any partner it
//!   conflicts with is given, an empty variable counting as unset
//!   ([`Param::env_yields`]).
//! - **Spelling.** A `flags` hint respells a property's flag (`long`), names
//!   its value in help (`value_name`), keeps a list flag's commas in its
//!   values (`comma_separated: false`), lets one occurrence take several
//!   values (`multiple_values`), lets a value start with `-`
//!   (`hyphen_values`) and gives it a one-character spelling (`short`: an
//!   ASCII letter or digit, not `h` or `V`, no two parameters sharing one). A schema `default` is the parameter's default value,
//!   as text.
//! - **Body input.** The `body_input` hint says where the body comes from
//!   besides `--body`: `flag` (nowhere), `piped` (piped stdin), `editor`
//!   (piped stdin, else an editor, which the adapter's `--no-edit`
//!   suppresses) or `flag-or-editor` (an editor, which `--no-edit`
//!   suppresses; stdin is never read). Absent, a required body is `piped`
//!   and an optional one `flag`. A body that a `requires` pair lets be given
//!   only together with another parameter is read from elsewhere only when
//!   that parameter is given.
//! - **Adapter flags and conflicts.** `adapter_flags` are flags of the
//!   adapter's own, which set no property ([`AdapterAction`]); `conflicts`
//!   are pairs of parameters — properties or adapter flags — that may not be
//!   given together ([`Conflicting`]).
//! - **Requires and required-unless.** A `requires` pair `[a, b]` lets `a`
//!   be given only together with `b`; a `required_unless` pair `[a, b]`
//!   makes `a` required unless `b` is given, so `a` must be a property the
//!   schema does not require. Each side is a property or an adapter flag,
//!   as a conflict's is. A `requires_one_of` entry `(a, [b, …])` lets `a`
//!   be given only together with at least one of the others. Beside an
//!   editor body, any of these may name its `no-edit` switch
//!   ([`NO_EDIT_FLAG`]), as an adapter flag.
//! - **Place.** The `command` hint's `path` is the command's words:
//!   `<group> <verb>` when absent, one word for a top-level verb, none for
//!   an operation that is no command ([`CommandShape::is_command`]); its
//!   `aliases` name the last word too, `about` is long help and
//!   `group_about` the parent group's help line.
//! - **Running.** The `command` hint's `fails_when` names a boolean output
//!   property: when the output has it `true`, the command prints the output
//!   and then fails. Its `without_plan_repo` lets the command run with no
//!   plan repo, and its `warnings_on_stderr` keeps the command's warnings
//!   out of a structured output format, on stderr. Its `exits_with` names
//!   an integer output property whose nonzero value is the command's exit
//!   status once the output is printed, and its `command_reference` asks
//!   the adapter for its command reference in the call context. The
//!   `local` hint marks an operation that acts on the adapter's own machine
//!   ([`CommandShape::local`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use rdm_kernel::store::repo::FileStatus;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::context::CallContext;
use crate::contributed::Contributed;
use crate::manifest::{
    AdapterAction, AdapterFlag, BodyInput, FlagHint, OperationSpec, RenderFormat, is_kebab_case,
};
use crate::repo_ops::ChangeKind;
use crate::view::{NoSpell, View};

/// The flag a required or optional body is always read from.
pub const BODY_FLAG: &str = "body";

/// The switch an editor body ([`BodyInput::Editor`],
/// [`BodyInput::FlagOrEditor`]) adds, suppressing the editor.
pub const NO_EDIT_FLAG: &str = "no-edit";

/// The call-context entry an adapter sets for a command whose `command`
/// hint asks for its command reference
/// ([`CommandHint::command_reference`](crate::CommandHint::command_reference)):
/// `[{"operation", "command"}]`, `command` `null` for an operation no
/// command runs.
pub const COMMANDS_CONTEXT: &str = "adapter.commands";

/// The call-context entry an adapter sets to say how it prints an
/// operation's output: `{"operation", "format"}`, the top-level operation it
/// runs and `human`, `json`, `table` or `markdown`.
///
/// The context belongs to the whole top-level call, so an operation called by
/// another sees the outer command's entry. Read it with [`printed_format`],
/// which tells the two apart.
pub const FORMAT_CONTEXT: &str = "adapter.format";

/// The format the adapter describes `op`'s output in for a person, or `None`
/// when the whole output is used.
///
/// An operation passes its own name, and may leave out work whose result its
/// output's description does not show. It is `None` when the adapter set no
/// [`FORMAT_CONTEXT`] entry or a malformed one, when it prints the output as
/// JSON or in a format unknown here, and when the entry names another
/// operation: a nested call sees the outer command's entry, and its own
/// output goes to its caller whole.
///
/// # Examples
///
/// ```
/// use rdm_host::adapter::{FORMAT_CONTEXT, printed_format};
/// use rdm_host::{CallContext, RenderFormat};
/// use serde_json::json;
///
/// let context = CallContext::new(None)
///     .with_entry(
///         FORMAT_CONTEXT,
///         json!({ "operation": "acme.list", "format": "table" }),
///     )
///     .unwrap();
/// assert_eq!(printed_format(&context, "acme.list"), Some(RenderFormat::Table));
/// assert_eq!(printed_format(&context, "acme.show"), None);
/// ```
#[must_use]
pub fn printed_format(context: &CallContext, op: &str) -> Option<RenderFormat> {
    let entry = context.get(FORMAT_CONTEXT)?;
    if entry.get("operation")?.as_str()? != op {
        return None;
    }
    RenderFormat::deserialize(entry.get("format")?).ok()
}

/// The call-context entry an adapter sets for a call that makes a page, to
/// say what the changeset it writes to holds that is not committed: an
/// [`Uncommitted`]. Read it with [`uncommitted`].
pub const UNCOMMITTED_CONTEXT: &str = "adapter.uncommitted";

/// What the adapter's changeset holds that is not committed, as it was when
/// the call began: the value of [`UNCOMMITTED_CONTEXT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Uncommitted {
    /// These files, by path; none when everything is committed.
    Files(Vec<UncommittedFile>),
    /// Unknown: they could not be read.
    Unreadable,
}

/// One uncommitted file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncommittedFile {
    /// Its path in the plan repo.
    pub path: String,
    /// How it differs from the last commit.
    pub change: ChangeKind,
}

impl From<Vec<FileStatus>> for Uncommitted {
    fn from(files: Vec<FileStatus>) -> Uncommitted {
        let files = files.into_iter().map(|file| UncommittedFile {
            change: ChangeKind::from(&file.change),
            path: file.path,
        });
        Uncommitted::Files(files.collect())
    }
}

/// What the adapter's changeset holds that is not committed, or `None` when
/// the adapter set no [`UNCOMMITTED_CONTEXT`] entry — it has no plan repo to
/// commit to, or makes no page — or a malformed one.
///
/// # Examples
///
/// ```
/// use rdm_host::CallContext;
/// use rdm_host::adapter::{UNCOMMITTED_CONTEXT, Uncommitted, UncommittedFile, uncommitted};
/// use rdm_host::repo_ops::ChangeKind;
/// use serde_json::json;
///
/// let given = |entry| CallContext::new(None).with_entry(UNCOMMITTED_CONTEXT, entry).unwrap();
/// let files = json!({ "files": [{ "path": "rdm.toml", "change": "modified" }] });
/// assert_eq!(
///     uncommitted(&given(files)),
///     Some(Uncommitted::Files(vec![UncommittedFile {
///         path: "rdm.toml".to_string(),
///         change: ChangeKind::Modified,
///     }]))
/// );
/// assert_eq!(uncommitted(&given(json!("unreadable"))), Some(Uncommitted::Unreadable));
/// assert_eq!(uncommitted(&given(json!(3))), None);
/// assert_eq!(uncommitted(&CallContext::new(None)), None);
/// ```
#[must_use]
pub fn uncommitted(context: &CallContext) -> Option<Uncommitted> {
    Uncommitted::deserialize(context.get(UNCOMMITTED_CONTEXT)?).ok()
}

/// The call-context entry an adapter that lets its requests synchronise the
/// plan repo sets for a call that makes a page, to say how far it is from its
/// default remote: a [`Sync`]. Read it with [`sync`].
pub const SYNC_CONTEXT: &str = "adapter.sync";

/// How far the plan repo is from its default remote, as of the last fetch:
/// the value of [`SYNC_CONTEXT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sync {
    /// The remote's branch of the current name is known.
    Known {
        /// The remote.
        remote: String,
        /// The branch, here and there.
        branch: String,
        /// How many commits only the plan repo has.
        ahead: usize,
        /// How many commits only the remote has.
        behind: usize,
    },
    /// Nothing is known of it: the remote was never fetched, it has no such
    /// branch, or the plan repo is on none.
    Unknown {
        /// The remote.
        remote: String,
    },
    /// The configuration names no default remote.
    NoDefault,
    /// It could not be read, a default remote that does not exist included.
    Unreadable,
}

/// How far the plan repo is from its default remote, or `None` when the
/// adapter set no [`SYNC_CONTEXT`] entry — it lets no request synchronise, has
/// no plan repo to, or makes no page — or a malformed one.
///
/// # Examples
///
/// ```
/// use rdm_host::CallContext;
/// use rdm_host::adapter::{SYNC_CONTEXT, Sync, sync};
/// use serde_json::json;
///
/// let given = |entry| CallContext::new(None).with_entry(SYNC_CONTEXT, entry).unwrap();
/// let known = json!({ "known": { "remote": "origin", "branch": "main", "ahead": 2, "behind": 1 } });
/// assert_eq!(
///     sync(&given(known)),
///     Some(Sync::Known {
///         remote: "origin".to_string(),
///         branch: "main".to_string(),
///         ahead: 2,
///         behind: 1,
///     })
/// );
/// assert_eq!(sync(&given(json!("no-default"))), Some(Sync::NoDefault));
/// assert_eq!(sync(&given(json!(3))), None);
/// assert_eq!(sync(&CallContext::new(None)), None);
/// ```
#[must_use]
pub fn sync(context: &CallContext) -> Option<Sync> {
    Sync::deserialize(context.get(SYNC_CONTEXT)?).ok()
}

/// What a request to an adapter that serves many callers may do. The levels
/// are a ladder: each includes the ones before it.
///
/// # Examples
///
/// ```
/// use rdm_host::adapter::AccessLevel;
///
/// assert!(AccessLevel::Commit > AccessLevel::Write);
/// assert_eq!("write".parse(), Ok(AccessLevel::Write));
/// assert_eq!(AccessLevel::Sync.to_string(), "sync");
/// assert!("Write".parse::<AccessLevel>().is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessLevel {
    /// Everything that changes nothing.
    Read,
    /// Staging a change too.
    Write,
    /// Committing and discarding what is staged too.
    Commit,
    /// Exchanging commits with a remote too.
    Sync,
}

impl AccessLevel {
    /// Every level, the lowest first.
    pub const ALL: [AccessLevel; 4] = [
        AccessLevel::Read,
        AccessLevel::Write,
        AccessLevel::Commit,
        AccessLevel::Sync,
    ];

    /// The level as it is written: `read`, `write`, `commit` or `sync`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AccessLevel::Read => "read",
            AccessLevel::Write => "write",
            AccessLevel::Commit => "commit",
            AccessLevel::Sync => "sync",
        }
    }
}

impl fmt::Display for AccessLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The refusal of a text that names no [`AccessLevel`], which it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownAccessLevel(pub String);

impl fmt::Display for UnknownAccessLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let known = AccessLevel::ALL.map(AccessLevel::as_str).join(", ");
        write!(f, "`{}` is no access level: use one of {known}", self.0)
    }
}

impl std::error::Error for UnknownAccessLevel {}

impl FromStr for AccessLevel {
    type Err = UnknownAccessLevel;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        AccessLevel::ALL
            .into_iter()
            .find(|level| level.as_str() == name)
            .ok_or_else(|| UnknownAccessLevel(name.to_string()))
    }
}

/// The call-context entry an adapter that decides what each request may do
/// sets, to say so: the highest [`AccessLevel`] the request can use. Read it
/// with [`access`].
///
/// The level is only what a page leaves a control out by: the adapter refuses
/// what the request may not do, whatever a page offers.
///
/// That the entry is there, whatever it holds, says that the call answers
/// somebody other than the user of this machine. By it, operations hold back
/// source commits that no branch or tag leads to, answering as if there were
/// none, and without it they do not. So an adapter that serves others must set
/// it on every call.
pub const ACCESS_CONTEXT: &str = "adapter.access";

/// The highest level the request the call serves can use, or `None` when the
/// adapter set no [`ACCESS_CONTEXT`] entry, or a malformed one.
///
/// # Examples
///
/// ```
/// use rdm_host::CallContext;
/// use rdm_host::adapter::{ACCESS_CONTEXT, AccessLevel, access};
/// use serde_json::json;
///
/// let given = |entry| CallContext::new(None).with_entry(ACCESS_CONTEXT, entry).unwrap();
/// assert_eq!(access(&given(json!("write"))), Some(AccessLevel::Write));
/// assert_eq!(access(&given(json!("all"))), None);
/// assert_eq!(access(&CallContext::new(None)), None);
/// ```
#[must_use]
pub fn access(context: &CallContext) -> Option<AccessLevel> {
    AccessLevel::deserialize(context.get(ACCESS_CONTEXT)?).ok()
}

/// An operation as an adapter-neutral command: `<group> <verb>` and its
/// parameters, built by [`CommandShape::new`].
///
/// # Examples
///
/// ```
/// use rdm_host::adapter::{CommandShape, ParamKind, ParamSource};
/// use rdm_host::{AdapterHints, OperationSpec};
/// use serde_json::json;
///
/// let spec = OperationSpec {
///     name: "acme.greet".to_string(),
///     summary: "Greet someone".to_string(),
///     input: json!({
///         "type": "object",
///         "required": ["name"],
///         "properties": {
///             "name": { "type": "string" },
///             "count": { "type": "integer" }
///         }
///     }),
///     output: json!({}),
///     mutates: false,
///     hints: AdapterHints {
///         positional: vec!["name".to_string()],
///         ..AdapterHints::default()
///     },
///     renders: Vec::new(),
///     view: false,
/// };
/// let shape = CommandShape::new(&spec, &["help"]).unwrap();
/// assert_eq!((shape.group.as_str(), shape.verb.as_str()), ("acme", "greet"));
/// assert_eq!(shape.path, ["acme", "greet"]);
/// let name = shape.param("name").unwrap();
/// assert_eq!(name.source, ParamSource::Positional(0));
/// assert!(name.required);
/// let count = shape.param("count").unwrap();
/// assert_eq!((count.flag.as_str(), &count.kind), ("count", &ParamKind::Integer));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandShape {
    /// The operation, `<group>.<verb>`.
    pub op: String,
    /// The command group: the operation name's part before the dot.
    pub group: String,
    /// The verb: the command's last word, or the operation name's part
    /// after the dot when it is no command.
    pub verb: String,
    /// The command's words: `[group, verb]` unless the `command` hint
    /// places it elsewhere — one word for a top-level verb, none when it is
    /// no command.
    pub path: Vec<String>,
    /// Other names of the command's last word.
    pub aliases: Vec<String>,
    /// Long help, under the summary.
    pub about: Option<String>,
    /// The help line of the command's parent group.
    pub group_about: Option<String>,
    /// The operation's summary.
    pub summary: String,
    /// The parameters: the positionals in hint order, then the body, then
    /// the flags in property-name order.
    pub params: Vec<Param>,
    /// Where the body comes from besides `--body`, resolved: the hint, or
    /// [`BodyInput::Piped`] for a required body and [`BodyInput::Flag`]
    /// otherwise.
    pub body_input: BodyInput,
    /// The property naming the project, which the adapter fills when it is
    /// not given.
    pub project: Option<String>,
    /// The adapter's own flags.
    pub adapter_flags: Vec<AdapterFlag>,
    /// The pairs of parameters that may not be given together.
    pub conflicts: Vec<[Conflicting; 2]>,
    /// The pairs `[a, b]` where `a` may be given only together with `b`.
    pub requires: Vec<[Conflicting; 2]>,
    /// The pairs `[a, b]` where `a` is required unless `b` is given.
    pub required_unless: Vec<[Conflicting; 2]>,
    /// The entries `(a, [b, …])` where `a` may be given only together with
    /// at least one of the others.
    pub requires_one_of: Vec<(Conflicting, Vec<Conflicting>)>,
    /// The boolean output property whose `true` makes the command fail
    /// after printing its output.
    pub fails_when: Option<String>,
    /// Whether the command runs with or without a plan repo.
    pub without_plan_repo: bool,
    /// Whether the command's warnings stay on stderr under a structured
    /// output format, its output printed alone.
    pub warnings_on_stderr: bool,
    /// Whether the operation acts on the adapter's own machine
    /// ([`AdapterHints::local`](crate::AdapterHints::local)).
    pub local: bool,
    /// The integer output property whose nonzero value is the command's
    /// exit status, once its output is printed.
    pub exits_with: Option<String>,
    /// Whether the adapter puts its command reference in the call context
    /// ([`CommandHint::command_reference`](crate::CommandHint::command_reference)).
    pub command_reference: bool,
}

/// One side of a pair of parameters: a conflict
/// ([`CommandShape::conflicts`]), a requirement
/// ([`CommandShape::requires`], [`CommandShape::requires_one_of`]) or a
/// stand-in ([`CommandShape::required_unless`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflicting {
    /// The parameter of this input property.
    Property(String),
    /// The adapter flag of this name.
    AdapterFlag(String),
}

/// One input property as a command parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    /// The input property it sets.
    pub property: String,
    /// Its flag name, without the leading `--`: the property with `_` read
    /// as `-`, or [`BODY_FLAG`] for the body. A positional's names its
    /// value (`<NAME>`, see [`Param::argument`]).
    pub flag: String,
    /// Where its value comes from.
    pub source: ParamSource,
    /// What its value is.
    pub kind: ParamKind,
    /// Whether the input schema requires the property. An adapter requires
    /// the argument too, except for the body (see the
    /// [module docs](self)).
    pub required: bool,
    /// The values it accepts, as text, when the schema enumerates them (or
    /// `true` and `false` for a boolean that takes a value).
    pub possible_values: Option<Vec<String>>,
    /// The environment variable whose value stands in for an absent
    /// argument, from the operation's `env` hint.
    pub env: Option<String>,
    /// Whether that variable yields to a conflicting argument: the
    /// parameter is one side of a `conflicts` pair, so the variable is read
    /// only when neither it nor any parameter it conflicts with is given,
    /// and an empty variable counts as unset. An adapter applies this
    /// itself rather than handing the variable to its parser, which would
    /// count the variable's value as given.
    pub env_yields: bool,
    /// Its help text: the property's `description`.
    pub help: Option<String>,
    /// Whether a list flag's value is split at commas.
    pub comma_separated: bool,
    /// Whether one occurrence takes several values: a list positional, or a
    /// list flag its hint says does.
    pub multiple_values: bool,
    /// Its default value, as text, from the property schema's `default`: a
    /// string as given, anything else as its JSON.
    pub default: Option<String>,
    /// The name of its value in help, when a hint names it.
    pub value_name_hint: Option<String>,
    /// Whether its value may start with `-`, from its `flags` hint.
    pub hyphen_values: bool,
    /// Its one-character spelling (`m` for `-m`), from its `flags` hint; a
    /// flag's only, never a positional's or the body's.
    pub short: Option<char>,
}

/// Where a parameter's value comes from on a command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamSource {
    /// A flag, `--<flag>`.
    Flag,
    /// The positional at this index.
    Positional(usize),
    /// The body: `--body`, or wherever the adapter reads a body from.
    Body,
}

/// What a parameter's value is, and how its text becomes JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamKind {
    /// A flag with no value: present is `true`, absent leaves it out.
    Switch,
    /// A string, taken as given.
    Text,
    /// A JSON integer.
    Integer,
    /// A JSON number.
    Number,
    /// `true` or `false`.
    Boolean,
    /// JSON text, which must parse.
    Json,
    /// JSON when the text parses as JSON, the text as a string otherwise.
    JsonOrText,
    /// Several values, each of the inner kind: a JSON array.
    List(Box<ParamKind>),
}

impl ParamKind {
    /// Whether it takes several values.
    #[must_use]
    pub fn is_list(&self) -> bool {
        matches!(self, ParamKind::List(_))
    }
}

/// A parameter's raw value, as the adapter read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Raw {
    /// A switch that was given.
    Switch,
    /// The text given, one entry per value (one for a single-valued
    /// parameter).
    Values(Vec<String>),
}

/// Why an operation cannot be shaped as a command. Each says what to
/// rename or reorder in the operation's spec; the operation stays callable
/// by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapeError {
    /// The input schema is not an object schema.
    InputNotObject {
        /// The operation.
        op: String,
    },
    /// A property that would be a flag is not a usable flag name.
    UnflaggableProperty {
        /// The operation.
        op: String,
        /// The property.
        property: String,
    },
    /// Two properties would be the same flag.
    FlagClash {
        /// The operation.
        op: String,
        /// The flag.
        flag: String,
        /// The first property.
        first: String,
        /// The second property.
        second: String,
    },
    /// A property would be a flag the adapter reserves for itself.
    ReservedFlag {
        /// The operation.
        op: String,
        /// The property.
        property: String,
        /// The flag.
        flag: String,
    },
    /// An optional positional comes before a required one.
    OptionalBeforeRequired {
        /// The operation.
        op: String,
        /// The optional positional.
        optional: String,
        /// The required positional after it.
        required: String,
    },
    /// A list positional is not the last positional.
    ListPositionalNotLast {
        /// The operation.
        op: String,
        /// The list positional.
        property: String,
    },
    /// The body is also hinted positional.
    BodyIsPositional {
        /// The operation.
        op: String,
        /// The property.
        property: String,
    },
    /// An adapter flag is not a usable flag name.
    InvalidAdapterFlag {
        /// The operation.
        op: String,
        /// The flag.
        flag: String,
    },
    /// An adapter flag is already a flag of the command: a property's,
    /// another adapter flag's, the editor body's `--no-edit`, or one the
    /// adapter reserves.
    AdapterFlagClash {
        /// The operation.
        op: String,
        /// The flag.
        flag: String,
    },
    /// A property would be `--no-edit`, which an editor body adds.
    NoEditClash {
        /// The operation.
        op: String,
        /// The property.
        property: String,
    },
    /// A conflict, requires, required-unless or requires-one-of hint names
    /// neither a parameter nor an adapter flag.
    UnknownConflict {
        /// The operation.
        op: String,
        /// The name.
        name: String,
    },
    /// A required-unless pair's first side is a property the input schema
    /// requires, so nothing could stand in for it.
    RequiredUnlessRequired {
        /// The operation.
        op: String,
        /// The property.
        property: String,
    },
    /// A flag's one-character spelling is not an ASCII letter or digit, is
    /// `h` or `V` (help and version), or is another parameter's.
    UnusableShort {
        /// The operation.
        op: String,
        /// The property.
        property: String,
        /// The short spelling.
        short: char,
    },
    /// The command hint's path has more than two words, or a word that is
    /// not lowercase kebab-case.
    InvalidPath {
        /// The operation.
        op: String,
        /// The path given.
        path: Vec<String>,
    },
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShapeError::InputNotObject { op } => write!(
                f,
                "operation `{op}`'s input schema is not an object schema — give it \
                 `\"type\": \"object\"` and properties to take arguments"
            ),
            ShapeError::UnflaggableProperty { op, property } => write!(
                f,
                "operation `{op}`'s input property `{property}` cannot be a flag: a flag is \
                 lowercase letters, digits, `-` and `_`, starting with a letter — rename it, \
                 or hint it positional or the body"
            ),
            ShapeError::FlagClash {
                op,
                flag,
                first,
                second,
            } => write!(
                f,
                "operation `{op}`'s input properties `{first}` and `{second}` would both be \
                 `--{flag}` — rename one"
            ),
            ShapeError::ReservedFlag { op, property, flag } => write!(
                f,
                "operation `{op}`'s input property `{property}` would be `--{flag}`, which the \
                 command line reserves — rename it, or hint it positional"
            ),
            ShapeError::OptionalBeforeRequired {
                op,
                optional,
                required,
            } => write!(
                f,
                "operation `{op}` hints optional positional `{optional}` before required \
                 positional `{required}` — put the required ones first"
            ),
            ShapeError::ListPositionalNotLast { op, property } => write!(
                f,
                "operation `{op}` hints list positional `{property}` before another positional \
                 — make it the last positional"
            ),
            ShapeError::BodyIsPositional { op, property } => write!(
                f,
                "operation `{op}` hints `{property}` as both the body and a positional — hint \
                 it as one"
            ),
            ShapeError::InvalidAdapterFlag { op, flag } => write!(
                f,
                "operation `{op}`'s adapter flag `{flag}` is not a flag name: lowercase \
                 letters, digits and `-`, starting with a letter — rename it"
            ),
            ShapeError::AdapterFlagClash { op, flag } => write!(
                f,
                "operation `{op}`'s adapter flag `--{flag}` is already a flag of the command \
                 (a property's, another adapter flag's, the editor body's `--no-edit`, or one \
                 the command line reserves) — rename it"
            ),
            ShapeError::NoEditClash { op, property } => write!(
                f,
                "operation `{op}`'s input property `{property}` would be `--no-edit`, which its \
                 editor body adds — respell its flag"
            ),
            ShapeError::UnknownConflict { op, name } => write!(
                f,
                "operation `{op}` names `{name}` in a conflicts, requires, required-unless or \
                 requires-one-of hint, but it is neither an input property nor one of its \
                 adapter flags"
            ),
            ShapeError::RequiredUnlessRequired { op, property } => write!(
                f,
                "operation `{op}` makes `{property}` required unless another is given, but its \
                 input schema requires `{property}` — drop it from `required`"
            ),
            ShapeError::UnusableShort {
                op,
                property,
                short,
            } => write!(
                f,
                "operation `{op}`'s input property `{property}` cannot be `-{short}`: a short \
                 flag is one ASCII letter or digit, not `h` or `V`, and no other parameter's — \
                 respell or drop it"
            ),
            ShapeError::InvalidPath { op, path } => write!(
                f,
                "operation `{op}`'s command path `{}` is not at most two lowercase kebab-case \
                 words",
                path.join(" ")
            ),
        }
    }
}

impl std::error::Error for ShapeError {}

/// An argument whose text is not a value of its parameter's kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputError {
    /// The input property.
    pub property: String,
    /// How the command line names the argument: `--<flag>` or `<NAME>`.
    pub argument: String,
    /// The text given.
    pub value: String,
    /// What it should have been (`an integer`).
    pub expected: String,
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: `{}` is not {}",
            self.argument, self.value, self.expected
        )
    }
}

impl std::error::Error for InputError {}

impl Param {
    /// How a command line names it: `--<flag>` for a flag or the body,
    /// `<NAME>` (the flag upper-cased, `-` as `_`) for a positional.
    #[must_use]
    pub fn argument(&self) -> String {
        match self.source {
            ParamSource::Flag | ParamSource::Body => format!("--{}", self.flag),
            ParamSource::Positional(_) => format!("<{}>", self.value_name()),
        }
    }

    /// The name of its value in help: the hint's, else the flag
    /// upper-cased, `-` as `_`.
    #[must_use]
    pub fn value_name(&self) -> String {
        match &self.value_name_hint {
            Some(name) => name.clone(),
            None => self.flag.replace('-', "_").to_uppercase(),
        }
    }

    /// The input value `raw` gives it.
    fn value(&self, raw: &Raw) -> Result<Value, InputError> {
        match (raw, &self.kind) {
            (Raw::Switch, _) => Ok(Value::Bool(true)),
            (Raw::Values(values), ParamKind::List(inner)) => values
                .iter()
                .map(|text| self.convert(inner, text))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array),
            (Raw::Values(values), kind) => match values.last() {
                Some(text) => self.convert(kind, text),
                None => Ok(Value::Null),
            },
        }
    }

    fn convert(&self, kind: &ParamKind, text: &str) -> Result<Value, InputError> {
        let fail = |expected: String| InputError {
            property: self.property.clone(),
            argument: self.argument(),
            value: text.to_string(),
            expected,
        };
        match kind {
            ParamKind::Switch | ParamKind::Boolean => match text {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(fail("`true` or `false`".to_string())),
            },
            ParamKind::Text => Ok(Value::String(text.to_string())),
            ParamKind::Integer => match serde_json::from_str::<Value>(text.trim()) {
                Ok(Value::Number(number)) if number.is_i64() || number.is_u64() => {
                    Ok(Value::Number(number))
                }
                _ => Err(fail("an integer".to_string())),
            },
            ParamKind::Number => match serde_json::from_str::<Value>(text.trim()) {
                Ok(number @ Value::Number(_)) => Ok(number),
                _ => Err(fail("a number".to_string())),
            },
            ParamKind::Json => {
                serde_json::from_str(text).map_err(|err| fail(format!("valid JSON ({err})")))
            }
            ParamKind::JsonOrText | ParamKind::List(_) => {
                Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string())))
            }
        }
    }
}

/// The JSON types a schema's `type` names, `null` left out; `None` when it
/// names none.
fn types_of(schema: &Value) -> Option<Vec<&str>> {
    let names: Vec<&str> = match schema.get("type")? {
        Value::String(name) => vec![name.as_str()],
        Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
        _ => return None,
    };
    Some(names.into_iter().filter(|name| *name != "null").collect())
}

/// A schema's `enum` values as text — strings as given, others as their
/// JSON — and the kind that reads them back.
fn enumerated(schema: &Value) -> Option<(Vec<String>, ParamKind)> {
    let values = schema.get("enum")?.as_array()?;
    let texts = values
        .iter()
        .map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .collect();
    let strings = values.iter().filter(|value| value.is_string()).count();
    let kind = if strings == values.len() {
        ParamKind::Text
    } else if strings == 0 {
        ParamKind::Json
    } else {
        ParamKind::JsonOrText
    };
    Some((texts, kind))
}

/// The kind of one value of `schema` (not a list), and its possible
/// values.
fn scalar_kind(schema: &Value) -> Option<(ParamKind, Option<Vec<String>>)> {
    if let Some((values, kind)) = enumerated(schema) {
        return Some((kind, Some(values)));
    }
    match types_of(schema)?.as_slice() {
        ["string"] => Some((ParamKind::Text, None)),
        ["integer"] => Some((ParamKind::Integer, None)),
        ["number"] => Some((ParamKind::Number, None)),
        ["boolean"] => Some((ParamKind::Boolean, Some(booleans()))),
        _ => None,
    }
}

fn booleans() -> Vec<String> {
    vec!["true".to_string(), "false".to_string()]
}

/// The kind and possible values of a property of `schema`, taken from
/// `source`, `required`, and whether an env hint names it.
fn kind_of(
    schema: &Value,
    source: ParamSource,
    required: bool,
    env: bool,
) -> (ParamKind, Option<Vec<String>>) {
    if let Some(scalar) = scalar_kind(schema) {
        if scalar.0 == ParamKind::Boolean
            && source == ParamSource::Flag
            && !required
            && !env
            && schema.get("enum").is_none()
        {
            return (ParamKind::Switch, None);
        }
        return scalar;
    }
    match types_of(schema).as_deref() {
        None | Some([]) => (ParamKind::JsonOrText, None),
        Some(["array"]) if source != ParamSource::Body => {
            match schema.get("items").and_then(scalar_kind) {
                Some((ParamKind::Boolean, _)) => (
                    ParamKind::List(Box::new(ParamKind::Boolean)),
                    Some(booleans()),
                ),
                Some((inner, values)) => (ParamKind::List(Box::new(inner)), values),
                None => (ParamKind::Json, None),
            }
        }
        _ => (ParamKind::Json, None),
    }
}

/// Whether `flag` is a usable flag name: a lowercase letter, then lowercase
/// letters, digits and `-`.
fn is_flag_name(flag: &str) -> bool {
    flag.starts_with(|c: char| c.is_ascii_lowercase())
        && flag
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl CommandShape {
    /// The command operation `spec` is, its flags kept clear of
    /// `reserved_flags` (the adapter's own flags, without `--`).
    ///
    /// # Errors
    ///
    /// A [`ShapeError`] when the input cannot be taken as arguments: it is
    /// not an object schema, a property cannot be a flag or would be one the
    /// adapter reserves or another property's, the positionals are out of
    /// order, the body is also positional, an adapter flag is unusable or
    /// taken, a conflicts, requires, required-unless or requires-one-of hint
    /// names nothing, a required-unless pair makes a required property
    /// required unless another is given, a flag's short spelling is
    /// unusable or shared, or the command path is malformed.
    pub fn new(spec: &OperationSpec, reserved_flags: &[&str]) -> Result<CommandShape, ShapeError> {
        let op = spec.name.clone();
        let (group, verb) = spec
            .name
            .split_once('.')
            .map_or((spec.name.as_str(), ""), |(group, verb)| (group, verb));
        if let Some(types) = types_of(&spec.input)
            && !types.contains(&"object")
        {
            return Err(ShapeError::InputNotObject { op });
        }
        let empty = Map::new();
        let properties = spec
            .input
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let required: BTreeSet<&str> = spec
            .input
            .get("required")
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let untyped = Value::Object(Map::new());
        let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
        names.extend(
            required
                .iter()
                .filter(|name| !properties.contains_key(**name)),
        );
        names.sort_unstable();

        let hints = &spec.hints;
        let command = hints.command.clone().unwrap_or_default();
        let path = match &command.path {
            None => vec![group.to_string(), verb.to_string()],
            Some(path) => {
                if path.len() > 2 || !path.iter().all(|word| is_kebab_case(word)) {
                    return Err(ShapeError::InvalidPath {
                        op,
                        path: path.clone(),
                    });
                }
                path.clone()
            }
        };
        let body = hints.body.as_deref();
        if let Some(body) = body
            && hints.positional.iter().any(|name| name == body)
        {
            return Err(ShapeError::BodyIsPositional {
                op,
                property: body.to_string(),
            });
        }
        let no_hint = FlagHint::default();
        let in_conflict = |name: &str| hints.conflicts.iter().flatten().any(|side| side == name);
        let make = |name: &str, source: ParamSource| {
            let schema = properties.get(name).unwrap_or(&untyped);
            let is_project = hints.project.as_deref() == Some(name);
            let env = hints.env.get(name).cloned();
            let env_yields = env.is_some() && in_conflict(name);
            let default = schema.get("default").map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            });
            let required = required.contains(name) && !is_project && default.is_none();
            let (kind, possible_values) = kind_of(schema, source, required, env.is_some());
            let hint = hints.flags.get(name).unwrap_or(&no_hint);
            let list = kind.is_list();
            Param {
                property: name.to_string(),
                flag: match (source, &hint.long) {
                    (ParamSource::Body, _) => BODY_FLAG.to_string(),
                    (ParamSource::Flag, Some(long)) => long.clone(),
                    _ => name.replace('_', "-"),
                },
                source,
                required,
                possible_values,
                env,
                env_yields,
                help: schema
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                comma_separated: list
                    && source == ParamSource::Flag
                    && hint.comma_separated.unwrap_or(true),
                multiple_values: list
                    && (matches!(source, ParamSource::Positional(_)) || hint.multiple_values),
                default: if kind == ParamKind::Switch {
                    None
                } else {
                    default
                },
                value_name_hint: hint.value_name.clone(),
                hyphen_values: hint.hyphen_values,
                short: if source == ParamSource::Flag {
                    hint.short
                } else {
                    None
                },
                kind,
            }
        };

        let mut params = Vec::new();
        let mut optional_seen: Option<&str> = None;
        for (index, name) in hints.positional.iter().enumerate() {
            let param = make(name, ParamSource::Positional(index));
            if param.required
                && let Some(optional) = optional_seen
            {
                return Err(ShapeError::OptionalBeforeRequired {
                    op,
                    optional: optional.to_string(),
                    required: name.clone(),
                });
            }
            if !param.required {
                optional_seen = Some(name);
            }
            if param.kind.is_list() && index + 1 < hints.positional.len() {
                return Err(ShapeError::ListPositionalNotLast {
                    op,
                    property: name.clone(),
                });
            }
            params.push(param);
        }
        if let Some(body) = body {
            params.push(make(body, ParamSource::Body));
        }
        let body_input = match (
            hints.body_input,
            params.iter().find(|p| p.source == ParamSource::Body),
        ) {
            (_, None) => BodyInput::Flag,
            (Some(input), Some(_)) => input,
            (None, Some(param)) if param.required => BodyInput::Piped,
            (None, Some(_)) => BodyInput::Flag,
        };
        let mut flags: BTreeMap<String, String> = BTreeMap::new();
        for name in names {
            if hints.positional.iter().any(|hinted| hinted == name) || body == Some(name) {
                continue;
            }
            let param = make(name, ParamSource::Flag);
            if !is_flag_name(&param.flag) {
                return Err(ShapeError::UnflaggableProperty {
                    op,
                    property: name.to_string(),
                });
            }
            if reserved_flags.contains(&param.flag.as_str()) {
                return Err(ShapeError::ReservedFlag {
                    op,
                    property: name.to_string(),
                    flag: param.flag,
                });
            }
            if body_input.edits() && param.flag == NO_EDIT_FLAG {
                return Err(ShapeError::NoEditClash {
                    op,
                    property: name.to_string(),
                });
            }
            if let Some(first) = flags.insert(param.flag.clone(), name.to_string()) {
                return Err(ShapeError::FlagClash {
                    op,
                    flag: param.flag,
                    first,
                    second: name.to_string(),
                });
            }
            params.push(param);
        }
        let mut shorts: BTreeSet<char> = BTreeSet::new();
        for param in &params {
            let Some(short) = param.short else {
                continue;
            };
            if !short.is_ascii_alphanumeric()
                || short == 'h'
                || short == 'V'
                || !shorts.insert(short)
            {
                return Err(ShapeError::UnusableShort {
                    op,
                    property: param.property.clone(),
                    short,
                });
            }
        }
        let mut taken: BTreeSet<&str> = flags.keys().map(String::as_str).collect();
        taken.extend(reserved_flags.iter().copied());
        if params.iter().any(|param| param.source == ParamSource::Body) {
            taken.insert(BODY_FLAG);
        }
        if body_input.edits() {
            taken.insert(NO_EDIT_FLAG);
        }
        for adapter_flag in &hints.adapter_flags {
            let flag = adapter_flag.flag.as_str();
            if !is_flag_name(flag) {
                return Err(ShapeError::InvalidAdapterFlag {
                    op,
                    flag: flag.to_string(),
                });
            }
            if !taken.insert(flag) {
                return Err(ShapeError::AdapterFlagClash {
                    op,
                    flag: flag.to_string(),
                });
            }
        }
        let side = |name: &String| {
            if params.iter().any(|param| &param.property == name) {
                Some(Conflicting::Property(name.clone()))
            } else if hints.adapter_flags.iter().any(|flag| &flag.flag == name)
                || (body_input.edits() && name == NO_EDIT_FLAG)
            {
                Some(Conflicting::AdapterFlag(name.clone()))
            } else {
                None
            }
        };
        let pairs = |hinted: &[[String; 2]]| {
            hinted
                .iter()
                .map(|[a, b]| match (side(a), side(b)) {
                    (Some(a), Some(b)) => Ok([a, b]),
                    (None, _) => Err(a.clone()),
                    (_, None) => Err(b.clone()),
                })
                .collect::<Result<Vec<_>, String>>()
        };
        let unknown = |name: String| ShapeError::UnknownConflict {
            op: op.clone(),
            name,
        };
        let conflicts = pairs(&hints.conflicts).map_err(unknown)?;
        let requires = pairs(&hints.requires).map_err(unknown)?;
        let required_unless = pairs(&hints.required_unless).map_err(unknown)?;
        let requires_one_of = hints
            .requires_one_of
            .iter()
            .map(|(a, others)| {
                let a = side(a).ok_or_else(|| a.clone())?;
                let others = others
                    .iter()
                    .map(|other| side(other).ok_or_else(|| other.clone()))
                    .collect::<Result<Vec<_>, String>>()?;
                Ok((a, others))
            })
            .collect::<Result<Vec<_>, String>>()
            .map_err(unknown)?;
        if let Some([Conflicting::Property(property), _]) = required_unless.iter().find(
            |[a, _]| matches!(a, Conflicting::Property(name) if required.contains(name.as_str())),
        ) {
            return Err(ShapeError::RequiredUnlessRequired {
                op,
                property: property.clone(),
            });
        }
        Ok(CommandShape {
            op: spec.name.clone(),
            group: group.to_string(),
            verb: path.last().map_or_else(|| verb.to_string(), Clone::clone),
            path,
            aliases: command.aliases,
            about: command.about,
            group_about: command.group_about,
            fails_when: command.fails_when,
            without_plan_repo: command.without_plan_repo,
            warnings_on_stderr: command.warnings_on_stderr,
            local: hints.local,
            exits_with: command.exits_with,
            command_reference: command.command_reference,
            summary: spec.summary.clone(),
            params,
            body_input,
            project: hints.project.clone(),
            adapter_flags: hints.adapter_flags.clone(),
            conflicts,
            requires,
            required_unless,
            requires_one_of,
        })
    }

    /// Whether the operation is a command at all: its path has a word.
    #[must_use]
    pub fn is_command(&self) -> bool {
        !self.path.is_empty()
    }

    /// The adapter flag `flag`.
    #[must_use]
    pub fn adapter_flag(&self, flag: &str) -> Option<&AdapterFlag> {
        self.adapter_flags.iter().find(|known| known.flag == flag)
    }

    /// The numbered adapter flag and the output property it prints, if the
    /// operation has one.
    #[must_use]
    pub fn numbered(&self) -> Option<(&AdapterFlag, &str)> {
        self.adapter_flags
            .iter()
            .find_map(|flag| match &flag.action {
                AdapterAction::Numbered { property } => Some((flag, property.as_str())),
                _ => None,
            })
    }

    /// The value adapter flag and the output property it prints, if the
    /// operation has one.
    #[must_use]
    pub fn value(&self) -> Option<(&AdapterFlag, &str)> {
        self.adapter_flags
            .iter()
            .find_map(|flag| match &flag.action {
                AdapterAction::Value { property } => Some((flag, property.as_str())),
                _ => None,
            })
    }

    /// The parameter for input property `property`.
    #[must_use]
    pub fn param(&self, property: &str) -> Option<&Param> {
        self.params.iter().find(|param| param.property == property)
    }

    /// The operation's input from the arguments given: each parameter's
    /// `raw` value, keyed by property, converted to JSON by its kind. A
    /// parameter with no entry is left out of the input.
    ///
    /// # Errors
    ///
    /// Every argument whose text is not a value of its parameter's kind.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeMap;
    ///
    /// use rdm_host::adapter::{CommandShape, Raw};
    /// use rdm_host::{AdapterHints, OperationSpec};
    /// use serde_json::json;
    ///
    /// let spec = OperationSpec {
    ///     name: "acme.count".to_string(),
    ///     summary: "Count".to_string(),
    ///     input: json!({ "type": "object", "properties": { "n": { "type": "integer" } } }),
    ///     output: json!({}),
    ///     mutates: false,
    ///     hints: AdapterHints::default(),
    ///     renders: Vec::new(),
    ///     view: false,
    /// };
    /// let shape = CommandShape::new(&spec, &[]).unwrap();
    /// let raw = BTreeMap::from([("n".to_string(), Raw::Values(vec!["3".to_string()]))]);
    /// assert_eq!(shape.input(&raw).unwrap(), json!({ "n": 3 }));
    /// let raw = BTreeMap::from([("n".to_string(), Raw::Values(vec!["x".to_string()]))]);
    /// let errors = shape.input(&raw).unwrap_err();
    /// assert_eq!(errors[0].to_string(), "--n: `x` is not an integer");
    /// ```
    pub fn input(&self, raw: &BTreeMap<String, Raw>) -> Result<Value, Vec<InputError>> {
        let mut input = Map::new();
        let mut errors = Vec::new();
        for param in &self.params {
            let Some(raw) = raw.get(&param.property) else {
                continue;
            };
            match param.value(raw) {
                Ok(value) => {
                    input.insert(param.property.clone(), value);
                }
                Err(error) => errors.push(error),
            }
        }
        if errors.is_empty() {
            Ok(Value::Object(input))
        } else {
            Err(errors)
        }
    }

    /// The parameter a JSON pointer into the input falls under — its first
    /// segment's property (`/tags/0` is `tags`'s) — so a schema violation
    /// can name the argument; `None` for the root or a property that is no
    /// parameter.
    #[must_use]
    pub fn param_for(&self, pointer: &str) -> Option<&Param> {
        let first = pointer.strip_prefix('/')?.split('/').next()?;
        let property = first.replace("~1", "/").replace("~0", "~");
        self.param(&property)
    }
}

/// An operation's output rendered generically, for an extension that does
/// not render it itself. The value's shape decides; the output schema
/// supplies a table's columns.
///
/// # Examples
///
/// ```
/// use rdm_host::adapter::Generic;
/// use serde_json::json;
///
/// let schema = json!({
///     "type": "array",
///     "items": { "type": "object", "properties": { "id": {}, "done": {} } }
/// });
/// let output = json!([{ "id": "a", "done": true }, { "id": "bb" }]);
/// let generic = Generic::from_output(&schema, &output);
/// assert_eq!(generic.human(), "done  id\ntrue  a\n      bb\n");
/// assert_eq!(
///     generic.markdown(),
///     "| done | id |\n| --- | --- |\n| true | a |\n|  | bb |\n"
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Generic {
    /// An array of objects: one row per object, one column per key.
    Table {
        /// The column names: the union of the schema's item properties and
        /// the keys present, sorted.
        columns: Vec<String>,
        /// Each row's cells, one per column.
        rows: Vec<Vec<String>>,
    },
    /// An object: its keys and values, in key order.
    Record(Vec<(String, String)>),
    /// An array of scalars.
    List(Vec<String>),
    /// A scalar.
    Text(String),
    /// `null`, an empty array or an empty object.
    Empty,
}

/// One value as a cell: a string as it is; a number or boolean as its
/// JSON; `null` empty; an array of scalars joined by `, `; anything else as
/// compact JSON.
fn cell(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::Array(items)
            if items
                .iter()
                .all(|item| !item.is_array() && !item.is_object()) =>
        {
            items.iter().map(cell).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

/// The contributed fields an object's entry `key: value` lists, when it is
/// the `contributed` of a document's output.
fn contributed(key: &str, value: &Value) -> Option<Vec<Contributed>> {
    (key == "contributed")
        .then(|| serde_json::from_value(value.clone()).ok())
        .flatten()
}

impl Generic {
    /// `output` rendered generically, with `output_schema` (the
    /// operation's) supplying a table's columns. The fields extensions
    /// contribute to a document, an object's `contributed`, are entries of
    /// their own ([`Contributed::row`]).
    #[must_use]
    pub fn from_output(output_schema: &Value, output: &Value) -> Generic {
        match output {
            Value::Null => Generic::Empty,
            Value::Array(items) if items.is_empty() => Generic::Empty,
            Value::Array(items) if items.iter().all(Value::is_object) => {
                let mut columns: BTreeSet<String> = output_schema
                    .get("items")
                    .and_then(|items| items.get("properties"))
                    .and_then(Value::as_object)
                    .map(|properties| properties.keys().cloned().collect())
                    .unwrap_or_default();
                for item in items {
                    if let Some(object) = item.as_object() {
                        columns.extend(object.keys().cloned());
                    }
                }
                let columns: Vec<String> = columns.into_iter().collect();
                let rows = items
                    .iter()
                    .map(|item| {
                        columns
                            .iter()
                            .map(|column| item.get(column).map(cell).unwrap_or_default())
                            .collect()
                    })
                    .collect();
                Generic::Table { columns, rows }
            }
            Value::Array(items) => Generic::List(items.iter().map(cell).collect()),
            Value::Object(object) if object.is_empty() => Generic::Empty,
            Value::Object(object) => Generic::Record(
                object
                    .iter()
                    .flat_map(|(key, value)| match contributed(key, value) {
                        Some(fields) => fields.iter().map(Contributed::row).collect(),
                        None => vec![(key.clone(), cell(value))],
                    })
                    .collect(),
            ),
            scalar => Generic::Text(cell(scalar)),
        }
    }

    /// The output as a [`View`]: a table as a table, a record as fields, a
    /// list as a list, a scalar as text, and `(none)` when empty.
    #[must_use]
    pub fn view(&self) -> View {
        match self {
            Generic::Table { columns, rows } => {
                View::new().table(columns.clone(), rows.clone(), None)
            }
            Generic::Record(pairs) => View::new().fields(pairs.iter().cloned()),
            Generic::List(items) => View::new().list(items.clone()),
            Generic::Text(text) => View::new().paragraph(text.clone()),
            Generic::Empty => View::new().paragraph("(none)"),
        }
    }

    /// For a person at a terminal: [`view`](Self::view) as text — a table's
    /// header and rows, columns padded and separated by two spaces, the last
    /// unpadded; a record's `key: value` lines; a list's items, one per
    /// line; `(none)` when empty. Every line ends with a line feed.
    #[must_use]
    pub fn human(&self) -> String {
        self.view().text(&NoSpell)
    }

    /// Markdown: [`view`](Self::view) as markdown — a GFM pipe table for a
    /// table, `- **key:** value` lines for a record, `- item` lines for a
    /// list, the text for a scalar, and `(none)` when empty. In a cell `|`
    /// is escaped as `\|` and a line break is a space.
    #[must_use]
    pub fn markdown(&self) -> String {
        self.view().markdown(&NoSpell)
    }

    /// Column names and rows for a table-drawing adapter: a table's own, a
    /// record as `Field`/`Value`, and a list or scalar as `Value`.
    #[must_use]
    pub fn columns_and_rows(&self) -> (Vec<String>, Vec<Vec<String>>) {
        let value = || vec!["Value".to_string()];
        match self {
            Generic::Table { columns, rows } => (columns.clone(), rows.clone()),
            Generic::Record(pairs) => (
                vec!["Field".to_string(), "Value".to_string()],
                pairs
                    .iter()
                    .map(|(key, value)| vec![key.clone(), value.clone()])
                    .collect(),
            ),
            Generic::List(items) => (
                value(),
                items.iter().map(|item| vec![item.clone()]).collect(),
            ),
            Generic::Text(text) => (value(), vec![vec![text.clone()]]),
            Generic::Empty => (value(), Vec::new()),
        }
    }
}
