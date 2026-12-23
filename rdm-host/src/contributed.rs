//! The fields extensions contribute to kinds they do not own: their values
//! checked when a write changes them, and read back for display.

use rdm_kernel::Doc;
use rdm_kernel::frontmatter::{Entry, FieldValue};
use rdm_kernel::kind::{Kind, KindRegistry};
use rdm_kernel::link;
use serde_json::Value;

use crate::registry::FieldSchemas;
use crate::schema::{Schema, Violation, child};

/// A contributed field a write would set to a value it may not hold.
pub(crate) struct InvalidField {
    /// The field.
    pub(crate) field: String,
    /// The extension that contributes it.
    pub(crate) extension: String,
    /// Every way the value is invalid.
    pub(crate) violations: Vec<Violation>,
}

/// The first contributed field of `new`, a document of `kind`, that a write
/// changes and that is invalid.
///
/// A field changes when its text is not what one of `before` holds; a line
/// break ending it, which depends on what follows it, does not count.
/// Removing one is no change to check. Nothing is read, and so nothing is
/// refused, when a value of `new` cannot be read as YAML at all.
pub(crate) fn invalid_change(
    kinds: &KindRegistry,
    schemas: &FieldSchemas,
    kind: &Kind,
    new: &Doc,
    before: impl FnOnce() -> Vec<Doc>,
) -> Option<InvalidField> {
    let mut changed: Vec<_> = schemas
        .of(kind)
        .map(|(field, schema)| (field, schema, texts(new, field.field)))
        .filter(|(_, _, text)| !text.is_empty())
        .collect();
    if changed.is_empty() {
        return None;
    }
    let before = before();
    changed.retain(|(field, _, text)| !before.iter().any(|doc| texts(doc, field.field) == *text));
    let values = new.values().ok()?;
    changed.into_iter().find_map(|(field, schema, _)| {
        let (_, violations) = checked(kinds, schema, field.rel.is_some(), &values, field.field)?;
        (!violations.is_empty()).then(|| InvalidField {
            field: field.field.to_string(),
            extension: field.extension.to_string(),
            violations,
        })
    })
}

/// The text of each entry of `doc` whose key is `field`.
fn texts<'d>(doc: &'d Doc, field: &str) -> Vec<&'d str> {
    doc.entries()
        .iter()
        .filter(|entry| entry.key() == field)
        .map(Entry::text)
        .map(|text| text.trim_end_matches('\n'))
        .collect()
}

/// A document's values, as [`Doc::values`] reads them.
type Values = [(String, Result<FieldValue, rdm_kernel::FrontmatterError>)];

/// The value of `field` among `values`, typed by `schema`, and everything
/// wrong with it; `None` when the document does not have the field.
fn checked(
    kinds: &KindRegistry,
    schema: &Schema,
    reference: bool,
    values: &Values,
    field: &str,
) -> Option<(Value, Vec<Violation>)> {
    let mut written = values.iter().filter(|(key, _)| key == field);
    let (_, value) = written.next()?;
    let root = |problem: String| Violation {
        pointer: String::new(),
        problem,
    };
    let (value, mut violations) = match value {
        Ok(value) => {
            let value = schema.read(value);
            let mut violations = schema.validate(&value);
            if reference {
                bare_links(kinds, &value, "", &mut violations);
            }
            (value, violations)
        }
        Err(err) => (Value::Null, vec![root(err.problem().to_string())]),
    };
    if written.next().is_some() {
        violations.push(root("the field is written more than once".to_string()));
    }
    Some((value, violations))
}

/// Adds to `out` each string in `value`, at any depth, that is not a whole
/// `rdm:` link.
fn bare_links(kinds: &KindRegistry, value: &Value, pointer: &str, out: &mut Vec<Violation>) {
    match value {
        Value::String(text) => {
            if let Err(err) = link::parse_in(kinds, text) {
                out.push(Violation {
                    pointer: pointer.to_string(),
                    problem: format!("expected a whole `rdm:<kind>/<id>` link: {err}"),
                });
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                bare_links(kinds, item, &child(pointer, &index.to_string()), out);
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                bare_links(kinds, value, &child(pointer, key), out);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}
