//! The handlers of the extension's routes, one module per resource.

pub(crate) mod annotations;
pub(crate) mod layout;
pub(crate) mod phases;
pub(crate) mod projects;
pub(crate) mod review_forms;
pub(crate) mod reviews;
pub(crate) mod roadmaps;
pub(crate) mod root;
pub(crate) mod search;
pub(crate) mod tasks;

use rdm_host::{ErrorClass, ExtensionError};
use serde_json::Value;

/// The string at `key` of `value`, or empty.
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

/// The string list at `key` of `value`, when it has one.
fn strings(value: &Value, key: &str) -> Option<Vec<String>> {
    value[key].as_array().map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

/// The refusal of an update that both sets a document's tags and clears
/// them.
fn conflicting_tags() -> ExtensionError {
    ExtensionError::new(
        "web.conflicting-update",
        "cannot set both 'tags' and 'clear_tags'",
        ErrorClass::InvalidInput,
    )
}
