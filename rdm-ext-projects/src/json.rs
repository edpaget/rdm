//! The JSON the projects extension's operations return: a project
//! (`project.*`), a resolved configuration key (`config.*`) and the
//! configured verification command (`verify.resolve`).

use serde::Serialize;

use rdm_core::config::ResolvedValue;
use rdm_core::document::Document;
use rdm_core::model::Project;

// ---------------------------------------------------------------------------
// Project types
// ---------------------------------------------------------------------------

/// Full project detail with body.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectJson {
    /// Project slug.
    pub name: String,
    /// Human-readable title.
    pub title: String,
    /// Markdown body content.
    pub body: String,
    /// The code repository this project's `rdm:src/` links and `change/<ref>`
    /// reviews resolve against, when one is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<rdm_core::model::Source>,
}

/// Build a [`ProjectJson`] from a project document.
pub fn project_to_json(doc: &Document<Project>) -> ProjectJson {
    let fm = &doc.frontmatter;
    ProjectJson {
        name: fm.name.clone(),
        title: fm.title.clone(),
        body: doc.body.clone(),
        source: fm.source.clone(),
    }
}

// ---------------------------------------------------------------------------
// Configuration: `rdm config get`/`list`, `rdm verify resolve`
// ---------------------------------------------------------------------------

/// One resolved configuration key (`config.get`): its value and where it
/// came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigValueJson {
    /// The configuration key.
    pub key: String,
    /// The resolved value, in the string form `rdm config get` prints.
    pub value: String,
    /// Where the value came from, as `rdm config get` names it
    /// (`repo config`, `environment variable`, …).
    pub source: String,
}

/// Build a [`ConfigValueJson`] from a resolved key.
pub fn config_value_to_json(key: &str, resolved: &ResolvedValue<String>) -> ConfigValueJson {
    ConfigValueJson {
        key: key.to_string(),
        value: resolved.value.clone(),
        source: resolved.source.to_string(),
    }
}

/// One row of `rdm config list` (`config.list`): a set key carries `value`
/// and `source`, an unset key neither, and a key whose resolution failed
/// (an invalid environment override) carries `error` instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigEntryJson {
    /// The configuration key.
    pub key: String,
    /// The resolved value, when the key is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Where the value came from, when the key is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Why the key could not be resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Build a [`ConfigEntryJson`] from one key's resolution, as
/// [`rdm_core::config::resolve_keys`] returns it.
pub fn config_entry_to_json(
    key: &str,
    resolved: &rdm_core::error::Result<Option<ResolvedValue<String>>>,
) -> ConfigEntryJson {
    let (value, source, error) = match resolved {
        Ok(Some(resolved)) => (
            Some(resolved.value.clone()),
            Some(resolved.source.to_string()),
            None,
        ),
        Ok(None) => (None, None, None),
        Err(e) => (None, None, Some(e.to_string())),
    };
    ConfigEntryJson {
        key: key.to_string(),
        value,
        source,
        error,
    }
}

/// `rdm verify resolve --format json`: whether a verification command is
/// configured for the project, and the command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyResolveJson {
    /// The configured command; `null` when none is.
    pub command: Option<String>,
    /// Whether a command is configured — the field callers key off.
    pub resolved: bool,
}

/// Build a [`VerifyResolveJson`] from [`rdm_core::config::resolve_verify`]'s
/// answer.
pub fn verify_resolve_to_json(resolved: Option<&ResolvedValue<String>>) -> VerifyResolveJson {
    let command = resolved.map(|r| r.value.clone());
    VerifyResolveJson {
        resolved: command.is_some(),
        command,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_to_json_fields() {
        let doc = Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: None,
            },
            body: "Project description.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let json = project_to_json(&doc);
        assert_eq!(json.name, "acme");
        assert_eq!(json.title, "Acme Corp");
        assert_eq!(json.body, "Project description.");
    }
}
