//! An operation as an adapter sees it: the command it is
//! ([`CommandShape`]), its arguments' values turned into the operation's
//! input ([`CommandShape::input`]), and its output rendered for a person
//! when the extension does not render it itself ([`Generic`]).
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
//!   body from piped stdin) and which the host's validation then requires.
//!   An env hint names the variable whose value stands in for an absent
//!   argument.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value};

use crate::manifest::OperationSpec;

/// The flag a required or optional body is always read from.
pub const BODY_FLAG: &str = "body";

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
/// };
/// let shape = CommandShape::new(&spec, &["help"]).unwrap();
/// assert_eq!((shape.group.as_str(), shape.verb.as_str()), ("acme", "greet"));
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
    /// The verb: the operation name's part after the dot.
    pub verb: String,
    /// The operation's summary.
    pub summary: String,
    /// The parameters: the positionals in hint order, then the body, then
    /// the flags in property-name order.
    pub params: Vec<Param>,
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
    /// Its help text: the property's `description`.
    pub help: Option<String>,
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

    /// The name of its value in help: the flag upper-cased, `-` as `_`.
    #[must_use]
    pub fn value_name(&self) -> String {
        self.flag.replace('-', "_").to_uppercase()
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
    /// order, or the body is also positional.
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
        let body = hints.body.as_deref();
        if let Some(body) = body
            && hints.positional.iter().any(|name| name == body)
        {
            return Err(ShapeError::BodyIsPositional {
                op,
                property: body.to_string(),
            });
        }
        let make = |name: &str, source: ParamSource| {
            let schema = properties.get(name).unwrap_or(&untyped);
            let required = required.contains(name);
            let env = hints.env.get(name).cloned();
            let (kind, possible_values) = kind_of(schema, source, required, env.is_some());
            Param {
                property: name.to_string(),
                flag: match source {
                    ParamSource::Body => BODY_FLAG.to_string(),
                    _ => name.replace('_', "-"),
                },
                source,
                kind,
                required,
                possible_values,
                env,
                help: schema
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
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
        Ok(CommandShape {
            op: spec.name.clone(),
            group: group.to_string(),
            verb: verb.to_string(),
            summary: spec.summary.clone(),
            params,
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

/// `text` safe in a markdown table cell: `|` escaped, line breaks as
/// spaces.
fn markdown_cell(text: &str) -> String {
    text.replace('|', "\\|")
        .replace("\r\n", " ")
        .replace(['\n', '\r'], " ")
}

/// `rows` as a pipe table under `header`.
fn pipe_table(header: &[String], rows: &[Vec<String>]) -> String {
    let line = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|cell| markdown_cell(cell)).collect();
        format!("| {} |\n", cells.join(" | "))
    };
    let mut out = line(header);
    out.push_str(&format!("|{}\n", vec![" --- |"; header.len()].concat()));
    for row in rows {
        out.push_str(&line(row));
    }
    out
}

impl Generic {
    /// `output` rendered generically, with `output_schema` (the
    /// operation's) supplying a table's columns.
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
                    .map(|(key, value)| (key.clone(), cell(value)))
                    .collect(),
            ),
            scalar => Generic::Text(cell(scalar)),
        }
    }

    /// For a person at a terminal: a table's header and rows, columns
    /// padded and separated by two spaces, the last unpadded; a record's
    /// `key: value` lines; a list's items, one per line; `(none)` when
    /// empty. Every line ends with a line feed.
    #[must_use]
    pub fn human(&self) -> String {
        match self {
            Generic::Table { columns, rows } => {
                let widths: Vec<usize> = (0..columns.len())
                    .map(|index| {
                        std::iter::once(&columns[index])
                            .chain(rows.iter().map(|row| &row[index]))
                            .map(|text| text.chars().count())
                            .max()
                            .unwrap_or(0)
                    })
                    .collect();
                let line = |cells: &[String]| {
                    let mut out = String::new();
                    for (index, text) in cells.iter().enumerate() {
                        if index + 1 == cells.len() {
                            out.push_str(text);
                        } else {
                            let pad = widths[index] - text.chars().count();
                            out.push_str(text);
                            out.push_str(&" ".repeat(pad + 2));
                        }
                    }
                    format!("{}\n", out.trim_end())
                };
                let mut out = line(columns);
                for row in rows {
                    out.push_str(&line(row));
                }
                out
            }
            Generic::Record(pairs) => pairs
                .iter()
                .map(|(key, value)| format!("{key}: {value}\n"))
                .collect(),
            Generic::List(items) => items.iter().map(|item| format!("{item}\n")).collect(),
            Generic::Text(text) => format!("{text}\n"),
            Generic::Empty => "(none)\n".to_string(),
        }
    }

    /// Markdown: a GFM pipe table for a table, a `| Field | Value |` table
    /// for a record, `- item` lines for a list, the text for a scalar, and
    /// `(none)` when empty. In a cell `|` is escaped as `\|` and a line
    /// break is a space.
    #[must_use]
    pub fn markdown(&self) -> String {
        match self {
            Generic::Table { columns, rows } => pipe_table(columns, rows),
            Generic::Record(pairs) => {
                let rows: Vec<Vec<String>> = pairs
                    .iter()
                    .map(|(key, value)| vec![key.clone(), value.clone()])
                    .collect();
                pipe_table(&["Field".to_string(), "Value".to_string()], &rows)
            }
            Generic::List(items) => items.iter().map(|item| format!("- {item}\n")).collect(),
            Generic::Text(text) => format!("{text}\n"),
            Generic::Empty => "(none)\n".to_string(),
        }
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
