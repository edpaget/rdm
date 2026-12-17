//! What a kind's documents look like, for agents and tools: each kind
//! declares its entry ([`EntityInfo`]) through its
//! [`KindHooks::describe`](crate::kind::KindHooks::describe) hook, and a
//! reader lists every registered kind's entry without naming the kind.

use std::str::FromStr;

use serde::Serialize;

/// Metadata about a single field on an entity.
///
/// Status fields also carry the kind's declared status metadata —
/// `terminal_values` and `value_flags` — computed from the status type
/// itself ([`FieldInfo::with_status_metadata`]), so a client reads which
/// statuses are terminal and which record a note instead of copying those
/// rules. Every other field leaves both empty (and they are omitted from
/// JSON).
#[derive(Debug, Clone, Default, Serialize)]
pub struct FieldInfo {
    /// Field name (matches the serde/YAML key).
    pub name: &'static str,
    /// Human-readable type description (e.g. "string", "date (YYYY-MM-DD)").
    pub type_name: &'static str,
    /// Whether the field is always present (not optional).
    pub required: bool,
    /// Allowed values for enum fields (empty slice for free-form fields).
    pub enum_values: &'static [&'static str],
    /// Short description of what the field represents.
    pub description: &'static str,
    /// The subset of `enum_values` that are terminal statuses (empty for a
    /// non-status field).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terminal_values: Vec<&'static str>,
    /// For each of `enum_values` that records a note, the CLI flag that
    /// records it (empty for a non-status field).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub value_flags: Vec<ValueFlagInfo>,
}

/// A status value and the CLI flag recording the note it takes (e.g.
/// `blocked` → `reason`, for `--reason`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValueFlagInfo {
    /// The status value (one of the field's `enum_values`).
    pub value: &'static str,
    /// The CLI long flag, without the leading `--`.
    pub flag: &'static str,
}

impl FieldInfo {
    /// Fills `terminal_values` and `value_flags` from the status type `S`:
    /// each of `enum_values` is parsed with `S`'s `FromStr`, and `meta`
    /// reports whether it is terminal and the flag of the note it records,
    /// if any. A value that does not parse gets no metadata.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::describe::{FieldInfo, ValueFlagInfo};
    ///
    /// let field = FieldInfo {
    ///     name: "status",
    ///     type_name: "enum",
    ///     required: true,
    ///     enum_values: &["open", "done"],
    ///     description: "Current status.",
    ///     ..FieldInfo::default()
    /// }
    /// .with_status_metadata(|s: &String| (s == "done", (s == "done").then_some("reason")));
    /// assert_eq!(field.terminal_values, ["done"]);
    /// assert_eq!(field.value_flags, [ValueFlagInfo { value: "done", flag: "reason" }]);
    /// ```
    #[must_use]
    pub fn with_status_metadata<S: FromStr>(
        mut self,
        meta: impl Fn(&S) -> (bool, Option<&'static str>),
    ) -> Self {
        for &value in self.enum_values {
            let Ok(status) = S::from_str(value) else {
                continue;
            };
            let (terminal, flag) = meta(&status);
            if terminal {
                self.terminal_values.push(value);
            }
            if let Some(flag) = flag {
                self.value_flags.push(ValueFlagInfo { value, flag });
            }
        }
        self
    }
}

/// Metadata about an entity type: a kind of document, or the project.
#[derive(Debug, Clone, Serialize)]
pub struct EntityInfo {
    /// Entity name (lowercase, e.g. "project").
    pub name: &'static str,
    /// One-line description of this entity.
    pub description: &'static str,
    /// Fields in the entity's frontmatter.
    pub fields: Vec<FieldInfo>,
}
