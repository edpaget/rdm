//! The operation context map: who is calling, plus keyed entries an
//! adapter sets, carried unchanged to every operation and event subscriber
//! of one top-level call.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::manifest::is_operation_name;

/// What the caller of one top-level operation says about the call: the
/// actor, and keyed entries.
///
/// Every operation of the call reads it through
/// [`Host::context`](crate::host_api::Host::context), and every event
/// subscriber through [`Event::context`](crate::event::Event::context) as
/// well. Nothing in the call can change it.
///
/// A key is `<namespace>.<name>`, both lowercase kebab-case, the namespace
/// naming who reads it (`gate.override`). By convention, an adapter turns
/// `--override-gate <reason>` into the string entry `gate.override`.
///
/// # Examples
///
/// ```
/// use rdm_host::CallContext;
/// use serde_json::json;
///
/// let context = CallContext::new(Some("ed".to_string()))
///     .with_entry("gate.override", json!("hotfix"))
///     .unwrap();
/// assert_eq!(context.actor(), Some("ed"));
/// assert_eq!(context.get("gate.override"), Some(&json!("hotfix")));
/// assert!(CallContext::new(None).with_entry("Override", json!(1)).is_err());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    actor: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    entries: BTreeMap<String, Value>,
}

impl CallContext {
    /// A context of `actor`, with no entries.
    #[must_use]
    pub fn new(actor: Option<String>) -> CallContext {
        CallContext {
            actor,
            entries: BTreeMap::new(),
        }
    }

    /// The context with entry `key` set to `value`, replacing any value it
    /// had.
    ///
    /// # Errors
    ///
    /// [`ContextError::InvalidKey`] when `key` is not `<namespace>.<name>`
    /// in lowercase kebab-case.
    pub fn with_entry(
        mut self,
        key: impl Into<String>,
        value: Value,
    ) -> Result<CallContext, ContextError> {
        let key = key.into();
        if !is_operation_name(&key) {
            return Err(ContextError::InvalidKey { key });
        }
        self.entries.insert(key, value);
        Ok(self)
    }

    /// The context with entry `key`, one the host itself defines, set to
    /// `value` unless it is set already.
    pub(crate) fn or_entry(mut self, key: &str, value: Value) -> CallContext {
        self.entries.entry(key.to_string()).or_insert(value);
        self
    }

    /// Who is calling, when the adapter knows.
    #[must_use]
    pub fn actor(&self) -> Option<&str> {
        self.actor.as_deref()
    }

    /// The value of entry `key`, if set.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.get(key)
    }

    /// Every entry, by key.
    #[must_use]
    pub fn entries(&self) -> &BTreeMap<String, Value> {
        &self.entries
    }
}

/// Why a context entry was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "kebab-case")]
pub enum ContextError {
    /// The key is not `<namespace>.<name>` in lowercase kebab-case.
    InvalidKey {
        /// The key given.
        key: String,
    },
}

impl fmt::Display for ContextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContextError::InvalidKey { key } => write!(
                f,
                "context key `{key}` is not `<namespace>.<name>` in lowercase kebab-case \
                 (e.g. `gate.override`)"
            ),
        }
    }
}

impl std::error::Error for ContextError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_well_formed_key_is_kept_and_a_repeat_replaces_it() {
        let context = CallContext::new(None)
            .with_entry("test.flag", json!("on"))
            .unwrap()
            .with_entry("test.flag", json!(2))
            .unwrap();
        assert_eq!(context.get("test.flag"), Some(&json!(2)));
        assert_eq!(context.entries().len(), 1);
        assert_eq!(context.actor(), None);
    }

    #[test]
    fn a_malformed_key_is_refused_by_name() {
        for key in [
            "flag",
            "Test.flag",
            "test.flag.more",
            "test.",
            ".flag",
            "a_b.c",
        ] {
            let err = CallContext::new(None)
                .with_entry(key, json!(true))
                .unwrap_err();
            assert_eq!(
                err,
                ContextError::InvalidKey {
                    key: key.to_string()
                }
            );
            assert!(err.to_string().contains(key));
        }
    }

    #[test]
    fn it_round_trips_through_json() {
        let context = CallContext::new(Some("ed".to_string()))
            .with_entry("gate.override", json!("hotfix"))
            .unwrap();
        let text = serde_json::to_string(&context).unwrap();
        assert_eq!(
            text,
            r#"{"actor":"ed","entries":{"gate.override":"hotfix"}}"#
        );
        assert_eq!(serde_json::from_str::<CallContext>(&text).unwrap(), context);
        assert_eq!(
            serde_json::from_str::<CallContext>("{}").unwrap(),
            CallContext::default()
        );
    }
}
