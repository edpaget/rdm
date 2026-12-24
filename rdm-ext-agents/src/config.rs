//! The `[agents]` table of the user's global configuration file.

use rdm_core::config::GlobalConfig;
use rdm_core::root::GlobalConfigText;

use crate::{Error, Result};

const TABLE: &str = "agents";
const DEFAULT_AGENT: &str = "default_agent";
const DEFAULT_PLACE: &str = "default_place";

/// The agent and the place the user has chosen for launches that name none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Defaults {
    /// `default_agent`.
    pub agent: Option<String>,
    /// `default_place`.
    pub place: Option<String>,
    /// The keys of the table that this rdm does not know.
    pub unknown_keys: Vec<String>,
}

impl Defaults {
    /// Reads them from `text`. A file that is missing, or has no such table,
    /// chooses nothing. `agents` and `places` are the names there are.
    ///
    /// # Errors
    ///
    /// - [`Error::UnreadableConfig`] when the file cannot be read or parsed;
    /// - [`Error::UnusableDefault`] when the table is no table, or a value is
    ///   no string or none of the names.
    pub fn read(text: &GlobalConfigText, agents: &[&str], places: &[&str]) -> Result<Defaults> {
        let unreadable = |path: &std::path::Path, reason: String| Error::UnreadableConfig {
            path: path.to_path_buf(),
            reason,
        };
        let (path, text) = match text {
            GlobalConfigText::Missing => return Ok(Defaults::default()),
            GlobalConfigText::Unreadable { path, error } => {
                return Err(unreadable(path, error.to_string()));
            }
            GlobalConfigText::Read { path, text } => (path, text),
        };
        let config =
            GlobalConfig::from_toml(text).map_err(|err| unreadable(path, err.to_string()))?;
        let Some(table) = config.agents else {
            return Ok(Defaults::default());
        };
        let unusable = |key: String, reason: String| Error::UnusableDefault {
            path: path.clone(),
            key,
            reason,
        };
        let table = table
            .as_table()
            .ok_or_else(|| unusable(TABLE.to_string(), "it is not a table".to_string()))?;
        let name = |key: &str, names: &[&str]| {
            let Some(value) = table.get(key) else {
                return Ok(None);
            };
            let refuse = |reason| unusable(format!("{TABLE}.{key}"), reason);
            let value = value
                .as_str()
                .ok_or_else(|| refuse("it is not a string".to_string()))?;
            if names.contains(&value) {
                Ok(Some(value.to_string()))
            } else {
                Err(refuse(format!("`{value}` is none of {}", names.join(", "))))
            }
        };
        Ok(Defaults {
            agent: name(DEFAULT_AGENT, agents)?,
            place: name(DEFAULT_PLACE, places)?,
            unknown_keys: table
                .keys()
                .filter(|key| ![DEFAULT_AGENT, DEFAULT_PLACE].contains(&key.as_str()))
                .map(|key| format!("{TABLE}.{key}"))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Defaults> {
        let text = GlobalConfigText::Read {
            path: "/c/config.toml".into(),
            text: text.to_string(),
        };
        Defaults::read(&text, &["claude", "other"], &["tmux", "background"])
    }

    #[test]
    fn a_missing_file_table_or_key_chooses_nothing() {
        let missing = Defaults::read(&GlobalConfigText::Missing, &[], &[]).unwrap();
        assert_eq!(missing, Defaults::default());
        assert_eq!(read("").unwrap(), Defaults::default());
        assert_eq!(read("[agents]\n").unwrap(), Defaults::default());
    }

    #[test]
    fn both_keys_are_read_and_others_are_named() {
        let defaults =
            read("[agents]\ndefault_agent = \"other\"\ndefault_place = \"tmux\"\nzeta = 1\n")
                .unwrap();
        assert_eq!(defaults.agent.as_deref(), Some("other"));
        assert_eq!(defaults.place.as_deref(), Some("tmux"));
        assert_eq!(defaults.unknown_keys, ["agents.zeta"]);
    }

    #[test]
    fn a_broken_file_or_value_is_refused_by_file_and_key() {
        let unreadable = GlobalConfigText::Unreadable {
            path: "/c/config.toml".into(),
            error: std::io::Error::other("denied"),
        };
        for err in [
            Defaults::read(&unreadable, &[], &[]).unwrap_err(),
            read("[agents\n").unwrap_err(),
        ] {
            assert!(matches!(&err, Error::UnreadableConfig { .. }));
            assert!(err.to_string().contains("/c/config.toml"), "{err}");
        }
        for (text, key) in [
            ("agents = 3\n", "agents"),
            ("[agents]\ndefault_agent = 3\n", "agents.default_agent"),
            ("[agents]\ndefault_agent = \"x\"\n", "agents.default_agent"),
            ("[agents]\ndefault_place = \"x\"\n", "agents.default_place"),
        ] {
            let err = read(text).unwrap_err();
            assert!(
                matches!(&err, Error::UnusableDefault { key: named, .. } if named == key),
                "{text}: {err}"
            );
            let message = err.to_string();
            assert!(message.contains("/c/config.toml") && message.contains(key));
        }
    }
}
