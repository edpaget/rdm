//! The JSON Schema subset operation inputs and outputs are written in.
//!
//! The host owns exactly what it enforces, so the subset is small and
//! documented, and [`Schema::compile`] refuses any keyword outside it: no
//! constraint is ever silently left unenforced.
//!
//! Supported keywords:
//!
//! - `type`: a type name or an array of them, from `object`, `array`,
//!   `string`, `integer`, `number`, `boolean` and `null`;
//! - `properties`, `required`, `additionalProperties` (a boolean or a
//!   schema);
//! - `items` (one schema every element satisfies);
//! - `enum`, `const`;
//! - `minLength`, `minItems`, `minimum`, `maximum`.
//!
//! Annotations accepted and ignored: `title`, `description`, `default`,
//! `examples`, `$comment`, `$schema`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Keywords that only annotate a schema; they constrain nothing.
const ANNOTATIONS: &[&str] = &[
    "title",
    "description",
    "default",
    "examples",
    "$comment",
    "$schema",
];

/// Why a schema cannot be compiled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "kebab-case")]
pub enum SchemaError {
    /// A schema (the whole one, or one nested in it) is not a JSON object.
    NotAnObject {
        /// Where the offending schema sits, as a JSON pointer into the
        /// schema document.
        pointer: String,
    },
    /// A keyword outside the supported subset.
    UnsupportedKeyword {
        /// Where the schema holding it sits.
        pointer: String,
        /// The keyword.
        keyword: String,
    },
    /// A supported keyword whose value has the wrong shape.
    InvalidKeyword {
        /// Where the schema holding it sits.
        pointer: String,
        /// The keyword.
        keyword: String,
        /// What its value must be.
        expected: String,
    },
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaError::NotAnObject { pointer } => {
                write!(f, "{}: a schema must be a JSON object", show(pointer))
            }
            SchemaError::UnsupportedKeyword { pointer, keyword } => write!(
                f,
                "{}: keyword `{keyword}` is not in the supported JSON Schema subset \
                 (type, properties, required, additionalProperties, items, enum, const, \
                 minLength, minItems, minimum, maximum, and annotations)",
                show(pointer)
            ),
            SchemaError::InvalidKeyword {
                pointer,
                keyword,
                expected,
            } => write!(f, "{}: `{keyword}` must be {expected}", show(pointer)),
        }
    }
}

impl std::error::Error for SchemaError {}

/// One way a value fails a schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
    /// Where in the value, as a JSON pointer (`/tags/0`); empty for the
    /// value itself.
    pub pointer: String,
    /// What is wrong there.
    pub problem: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", show(&self.pointer), self.problem)
    }
}

/// A pointer as a message shows it: the root as `(root)`.
fn show(pointer: &str) -> &str {
    if pointer.is_empty() {
        "(root)"
    } else {
        pointer
    }
}

/// A JSON type name the `type` keyword accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JsonType {
    Object,
    Array,
    String,
    Integer,
    Number,
    Boolean,
    Null,
}

impl JsonType {
    fn parse(name: &str) -> Option<JsonType> {
        Some(match name {
            "object" => JsonType::Object,
            "array" => JsonType::Array,
            "string" => JsonType::String,
            "integer" => JsonType::Integer,
            "number" => JsonType::Number,
            "boolean" => JsonType::Boolean,
            "null" => JsonType::Null,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            JsonType::Object => "object",
            JsonType::Array => "array",
            JsonType::String => "string",
            JsonType::Integer => "integer",
            JsonType::Number => "number",
            JsonType::Boolean => "boolean",
            JsonType::Null => "null",
        }
    }

    fn admits(self, value: &Value) -> bool {
        match (self, value) {
            (JsonType::Object, Value::Object(_))
            | (JsonType::Array, Value::Array(_))
            | (JsonType::String, Value::String(_))
            | (JsonType::Number, Value::Number(_))
            | (JsonType::Boolean, Value::Bool(_))
            | (JsonType::Null, Value::Null) => true,
            (JsonType::Integer, Value::Number(n)) => {
                n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.fract() == 0.0)
            }
            _ => false,
        }
    }
}

/// The JSON type name of `value`, for a message.
fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// What an object's properties outside `properties` may be.
#[derive(Debug, Clone, PartialEq)]
enum Additional {
    Allowed,
    Refused,
    Schema(Box<Node>),
}

/// One compiled schema.
#[derive(Debug, Clone, PartialEq)]
struct Node {
    types: Option<Vec<JsonType>>,
    properties: BTreeMap<String, Node>,
    required: Vec<String>,
    additional: Additional,
    items: Option<Box<Node>>,
    allowed: Option<Vec<Value>>,
    constant: Option<Value>,
    min_length: Option<u64>,
    min_items: Option<u64>,
    minimum: Option<f64>,
    maximum: Option<f64>,
}

/// A compiled schema from the supported subset.
///
/// # Examples
///
/// ```
/// use rdm_host::schema::Schema;
/// use serde_json::json;
///
/// let schema = Schema::compile(&json!({
///     "type": "object",
///     "required": ["tags"],
///     "properties": { "tags": { "type": "array", "items": { "type": "string" } } },
///     "additionalProperties": false
/// }))
/// .unwrap();
/// assert!(schema.validate(&json!({ "tags": ["a"] })).is_empty());
/// let violations = schema.validate(&json!({ "tags": [3] }));
/// assert_eq!(violations[0].to_string(), "/tags/0: expected string, found number");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Schema {
    root: Node,
}

impl Schema {
    /// Compiles `schema`.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::NotAnObject`] when the schema, or one nested
    /// in it, is not an object; [`SchemaError::UnsupportedKeyword`] for a
    /// keyword outside the supported subset; and
    /// [`SchemaError::InvalidKeyword`] for a supported keyword whose value
    /// has the wrong shape.
    pub fn compile(schema: &Value) -> Result<Schema, SchemaError> {
        Ok(Schema {
            root: compile_node(schema, "")?,
        })
    }

    /// The top-level property names the schema declares under
    /// `properties`, in name order.
    #[must_use]
    pub fn property_names(&self) -> Vec<&str> {
        self.root.properties.keys().map(String::as_str).collect()
    }

    /// Every way `value` fails the schema; empty when it satisfies it.
    #[must_use]
    pub fn validate(&self, value: &Value) -> Vec<Violation> {
        let mut out = Vec::new();
        validate_node(&self.root, value, "", &mut out);
        out
    }
}

/// `pointer` extended by one reference token, escaped as RFC 6901 says.
fn child(pointer: &str, token: &str) -> String {
    format!("{pointer}/{}", token.replace('~', "~0").replace('/', "~1"))
}

fn invalid(pointer: &str, keyword: &str, expected: &str) -> SchemaError {
    SchemaError::InvalidKeyword {
        pointer: pointer.to_string(),
        keyword: keyword.to_string(),
        expected: expected.to_string(),
    }
}

fn compile_node(schema: &Value, pointer: &str) -> Result<Node, SchemaError> {
    let Value::Object(map) = schema else {
        return Err(SchemaError::NotAnObject {
            pointer: pointer.to_string(),
        });
    };
    let mut node = Node {
        types: None,
        properties: BTreeMap::new(),
        required: Vec::new(),
        additional: Additional::Allowed,
        items: None,
        allowed: None,
        constant: None,
        min_length: None,
        min_items: None,
        minimum: None,
        maximum: None,
    };
    for (keyword, value) in map {
        match keyword.as_str() {
            "type" => node.types = Some(compile_types(value, pointer)?),
            "properties" => node.properties = compile_properties(value, pointer)?,
            "required" => {
                node.required = value
                    .as_array()
                    .and_then(|names| {
                        names
                            .iter()
                            .map(|name| name.as_str().map(str::to_string))
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or_else(|| invalid(pointer, keyword, "an array of strings"))?;
            }
            "additionalProperties" => {
                node.additional = match value {
                    Value::Bool(true) => Additional::Allowed,
                    Value::Bool(false) => Additional::Refused,
                    other => {
                        Additional::Schema(Box::new(compile_node(other, &child(pointer, keyword))?))
                    }
                };
            }
            "items" => {
                node.items = Some(Box::new(compile_node(value, &child(pointer, keyword))?));
            }
            "enum" => {
                node.allowed = Some(
                    value
                        .as_array()
                        .cloned()
                        .ok_or_else(|| invalid(pointer, keyword, "an array"))?,
                );
            }
            "const" => node.constant = Some(value.clone()),
            "minLength" => {
                node.min_length = Some(
                    value
                        .as_u64()
                        .ok_or_else(|| invalid(pointer, keyword, "a non-negative integer"))?,
                );
            }
            "minItems" => {
                node.min_items = Some(
                    value
                        .as_u64()
                        .ok_or_else(|| invalid(pointer, keyword, "a non-negative integer"))?,
                );
            }
            "minimum" => {
                node.minimum = Some(
                    value
                        .as_f64()
                        .ok_or_else(|| invalid(pointer, keyword, "a number"))?,
                );
            }
            "maximum" => {
                node.maximum = Some(
                    value
                        .as_f64()
                        .ok_or_else(|| invalid(pointer, keyword, "a number"))?,
                );
            }
            annotation if ANNOTATIONS.contains(&annotation) => {}
            other => {
                return Err(SchemaError::UnsupportedKeyword {
                    pointer: pointer.to_string(),
                    keyword: other.to_string(),
                });
            }
        }
    }
    Ok(node)
}

fn compile_types(value: &Value, pointer: &str) -> Result<Vec<JsonType>, SchemaError> {
    let expected = "a type name or an array of type names (object, array, string, integer, number, boolean, null)";
    let names: Vec<&Value> = match value {
        Value::Array(names) => names.iter().collect(),
        single => vec![single],
    };
    names
        .into_iter()
        .map(|name| {
            name.as_str()
                .and_then(JsonType::parse)
                .ok_or_else(|| invalid(pointer, "type", expected))
        })
        .collect()
}

fn compile_properties(value: &Value, pointer: &str) -> Result<BTreeMap<String, Node>, SchemaError> {
    let Value::Object(properties) = value else {
        return Err(invalid(pointer, "properties", "an object of schemas"));
    };
    let at = child(pointer, "properties");
    properties
        .iter()
        .map(|(name, schema)| Ok((name.clone(), compile_node(schema, &child(&at, name))?)))
        .collect()
}

fn validate_node(node: &Node, value: &Value, pointer: &str, out: &mut Vec<Violation>) {
    let mut fail = |problem: String| {
        out.push(Violation {
            pointer: pointer.to_string(),
            problem,
        });
    };
    if let Some(types) = &node.types
        && !types.iter().any(|ty| ty.admits(value))
    {
        let names: Vec<&str> = types.iter().map(|ty| ty.name()).collect();
        fail(format!(
            "expected {}, found {}",
            names.join(" or "),
            type_of(value)
        ));
        return;
    }
    if let Some(allowed) = &node.allowed
        && !allowed.contains(value)
    {
        let shown: Vec<String> = allowed.iter().map(Value::to_string).collect();
        fail(format!(
            "expected one of {}, found {value}",
            shown.join(", ")
        ));
    }
    if let Some(constant) = &node.constant
        && constant != value
    {
        fail(format!("expected {constant}, found {value}"));
    }
    match value {
        Value::String(text) => {
            if let Some(min) = node.min_length
                && (text.chars().count() as u64) < min
            {
                fail(format!("expected at least {min} character(s)"));
            }
        }
        Value::Number(number) => {
            if let Some(number) = number.as_f64() {
                if let Some(min) = node.minimum
                    && number < min
                {
                    fail(format!("expected at least {min}, found {number}"));
                }
                if let Some(max) = node.maximum
                    && number > max
                {
                    fail(format!("expected at most {max}, found {number}"));
                }
            }
        }
        Value::Array(elements) => {
            if let Some(min) = node.min_items
                && (elements.len() as u64) < min
            {
                fail(format!(
                    "expected at least {min} item(s), found {}",
                    elements.len()
                ));
            }
            if let Some(items) = &node.items {
                for (index, element) in elements.iter().enumerate() {
                    validate_node(items, element, &child(pointer, &index.to_string()), out);
                }
            }
        }
        Value::Object(map) => validate_object(node, map, pointer, out),
        Value::Null | Value::Bool(_) => {}
    }
}

fn validate_object(node: &Node, map: &Map<String, Value>, pointer: &str, out: &mut Vec<Violation>) {
    for name in &node.required {
        if !map.contains_key(name) {
            out.push(Violation {
                pointer: child(pointer, name),
                problem: "required property is missing".to_string(),
            });
        }
    }
    for (name, value) in map {
        let at = child(pointer, name);
        match node.properties.get(name) {
            Some(schema) => validate_node(schema, value, &at, out),
            None => match &node.additional {
                Additional::Allowed => {}
                Additional::Refused => out.push(Violation {
                    pointer: at,
                    problem: "property is not allowed".to_string(),
                }),
                Additional::Schema(schema) => validate_node(schema, value, &at, out),
            },
        }
    }
}
