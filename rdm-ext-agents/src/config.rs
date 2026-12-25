//! The `[agents]` table of the user's global configuration file.

use std::path::{Path, PathBuf};

use rdm_core::config::GlobalConfig;
use rdm_core::root::GlobalConfigText;

use crate::{Error, Result};

const TABLE: &str = "agents";
const DEFAULT_AGENT: &str = "default_agent";
const DEFAULT_PLACE: &str = "default_place";
const EDITOR_COMMAND: &str = "editor_command";
const EDITOR_FOCUS_COMMAND: &str = "editor_focus_command";
const KEYS: [&str; 4] = [
    DEFAULT_AGENT,
    DEFAULT_PLACE,
    EDITOR_COMMAND,
    EDITOR_FOCUS_COMMAND,
];

/// The file `text` is of, and its `[agents]` table, unless there is no such
/// file or table. `flags_suffice` says whether the launch gets by without it
/// when it names its agent and its place.
fn agents_table(
    text: &GlobalConfigText,
    flags_suffice: bool,
) -> Result<Option<(&Path, toml::Table)>> {
    let unreadable = |path: &Path, reason: String| Error::UnreadableConfig {
        path: path.to_path_buf(),
        reason,
        flags_suffice,
    };
    match text {
        GlobalConfigText::Missing => Ok(None),
        GlobalConfigText::Unreadable { path, error } => Err(unreadable(path, error.to_string())),
        GlobalConfigText::Read { path, text } => {
            let config =
                GlobalConfig::from_toml(text).map_err(|err| unreadable(path, err.to_string()))?;
            match config.agents {
                None => Ok(None),
                Some(toml::Value::Table(table)) => Ok(Some((path, table))),
                Some(_) => Err(unreadable(path, format!("`{TABLE}` is not a table"))),
            }
        }
    }
}

/// The user's commands for sessions in an editor: each a program and its
/// arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorCommands {
    /// `editor_command`, which opens a session.
    pub open: Vec<String>,
    /// `editor_focus_command`, which shows one.
    pub focus: Option<Vec<String>>,
}

impl EditorCommands {
    /// Reads them from `text`, the user's configuration file, which is at
    /// `path` if there is none yet.
    ///
    /// # Errors
    ///
    /// - [`Error::UnreadableConfig`] when the file cannot be read or parsed, or
    ///   its `agents` is no table;
    /// - [`Error::EditorCommandNotSet`] when it has no `editor_command`;
    /// - [`Error::UnusableEditorCommand`] when either value is no array of
    ///   strings, names no program that can be looked up, or holds a NUL
    ///   character in any of its words.
    pub fn read(text: &GlobalConfigText, path: &Path) -> Result<EditorCommands> {
        let not_set = |path: &Path| Error::EditorCommandNotSet {
            path: path.to_path_buf(),
            key: full(EDITOR_COMMAND),
        };
        let path = match text {
            GlobalConfigText::Read { path, .. } => path,
            _ => path,
        };
        let Some((path, table)) = agents_table(text, false)? else {
            return Err(not_set(path));
        };
        let command = |key: &str| {
            let Some(value) = table.get(key) else {
                return Ok(None);
            };
            let refuse = |reason: String| Error::UnusableEditorCommand {
                path: path.to_path_buf(),
                key: full(key),
                reason,
            };
            let words = value
                .as_array()
                .and_then(|words| {
                    words
                        .iter()
                        .map(|word| word.as_str().map(str::to_string))
                        .collect::<Option<Vec<String>>>()
                })
                .ok_or_else(|| refuse("it is not an array of strings".to_string()))?;
            match unusable_command(&words) {
                Some(reason) => Err(refuse(reason)),
                None => Ok(Some(words)),
            }
        };
        Ok(EditorCommands {
            open: command(EDITOR_COMMAND)?.ok_or_else(|| not_set(path))?,
            focus: command(EDITOR_FOCUS_COMMAND)?,
        })
    }
}

/// Why `words`, a program and its arguments, cannot be run as they stand. No
/// shell reads them, so nothing in them is expanded, and a path that depends
/// on the directory rdm happens to run in is refused.
pub(crate) fn unusable_command(words: &[String]) -> Option<String> {
    let Some(program) = words.first() else {
        return Some("it is empty, so it names no program".to_string());
    };
    if program.trim().is_empty() {
        return Some("its program is empty".to_string());
    }
    if program.contains('/') && !Path::new(program).is_absolute() {
        return Some(format!(
            "`{program}` is neither a name on PATH nor an absolute path"
        ));
    }
    words
        .iter()
        .any(|word| word.contains('\0'))
        .then(|| "it holds a NUL character".to_string())
}

/// The editor commands that `text`, the `rdm.toml` of a plan repo, sets,
/// each with its table. Text that is not TOML sets none.
#[must_use]
pub fn plan_repo_editor_commands(text: &str) -> Vec<String> {
    let table: toml::Table = text.parse().unwrap_or_default();
    let agents = table.get(TABLE).and_then(toml::Value::as_table);
    [EDITOR_COMMAND, EDITOR_FOCUS_COMMAND]
        .into_iter()
        .filter(|key| agents.is_some_and(|agents| agents.contains_key(*key)))
        .map(full)
        .collect()
}

/// `key` with its table.
fn full(key: &str) -> String {
    format!("{TABLE}.{key}")
}

/// Where the settings of sessions in an editor come from.
pub struct EditorSettings {
    /// Reads the user's configuration file.
    pub user: Box<dyn Fn() -> GlobalConfigText>,
    /// Where that file is, or would be.
    pub user_path: PathBuf,
    /// The text of the plan repo's `rdm.toml`, if there is one.
    pub plan_repo: Option<String>,
}

impl EditorSettings {
    /// The user's commands, once it is certain that the plan repo sets none.
    ///
    /// # Errors
    ///
    /// - [`Error::EditorCommandInPlanRepo`] when the plan repo sets one,
    ///   whatever the user's file holds;
    /// - those of [`EditorCommands::read`].
    pub fn commands(&self) -> Result<EditorCommands> {
        // docs/specs/agents/editors.md#the-commands: a plan repo is shared,
        // and these keys name programs that rdm runs. A plan repo's is
        // therefore refused before the user's commands are looked at, so the
        // outcome does not depend on them. (The same file may have been read
        // before this for `default_place`.)
        let keys = self
            .plan_repo
            .as_deref()
            .map(plan_repo_editor_commands)
            .unwrap_or_default();
        if !keys.is_empty() {
            return Err(Error::EditorCommandInPlanRepo {
                keys,
                path: self.user_path.clone(),
            });
        }
        EditorCommands::read(&(self.user)(), &self.user_path)
    }
}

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
    /// `flags_suffice` says whether the launch needs nothing more from the
    /// file once it names its agent and its place; one in an editor does.
    ///
    /// # Errors
    ///
    /// - [`Error::UnreadableConfig`] when the file cannot be read or parsed, or
    ///   its `agents` is no table;
    /// - [`Error::UnusableDefault`] when a value is no string or none of the
    ///   names.
    pub fn read(
        text: &GlobalConfigText,
        flags_suffice: bool,
        agents: &[&str],
        places: &[&str],
    ) -> Result<Defaults> {
        let Some((path, table)) = agents_table(text, flags_suffice)? else {
            return Ok(Defaults::default());
        };
        let name = |key: &str, names: &[&str]| {
            let Some(value) = table.get(key) else {
                return Ok(None);
            };
            let refuse = |reason: String| Error::UnusableDefault {
                path: path.to_path_buf(),
                key: full(key),
                reason,
            };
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
                .filter(|key| !KEYS.contains(&key.as_str()))
                .map(|key| full(key))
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
        Defaults::read(&text, true, &["claude", "other"], &["tmux", "background"])
    }

    #[test]
    fn a_missing_file_table_or_key_chooses_nothing() {
        let missing = Defaults::read(&GlobalConfigText::Missing, true, &[], &[]).unwrap();
        assert_eq!(missing, Defaults::default());
        assert_eq!(read("").unwrap(), Defaults::default());
        assert_eq!(read("[agents]\n").unwrap(), Defaults::default());
    }

    #[test]
    fn both_keys_are_read_and_unknown_ones_are_named() {
        // A bad editor command troubles only a launch that would run it.
        let defaults = read(
            "[agents]\ndefault_agent = \"other\"\ndefault_place = \"tmux\"\nzeta = 1\n\
             editor_command = 3\neditor_focus_command = []\n",
        )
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
            Defaults::read(&unreadable, true, &[], &[]).unwrap_err(),
            read("[agents\n").unwrap_err(),
            read("agents = 3\n").unwrap_err(),
        ] {
            assert!(matches!(&err, Error::UnreadableConfig { .. }));
            assert!(err.to_string().contains("/c/config.toml"), "{err}");
        }
        for (text, key) in [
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

    fn commands(text: &str, plan_repo: Option<&str>) -> Result<EditorCommands> {
        let text = text.to_string();
        EditorSettings {
            user: Box::new(move || GlobalConfigText::Read {
                path: "/c/config.toml".into(),
                text: text.clone(),
            }),
            user_path: "/c/config.toml".into(),
            plan_repo: plan_repo.map(str::to_string),
        }
        .commands()
    }

    #[test]
    fn the_editor_commands_are_read_word_by_word() {
        let read = commands(
            "[agents]\neditor_command = [\"/bin/ed\", \"--\", \"$HOME ~\"]\n\
             editor_focus_command = [\"show\", \"\"]\n",
            Some("[agents]\ndefault_agent = \"claude\"\n"),
        )
        .unwrap();
        assert_eq!(read.open, ["/bin/ed", "--", "$HOME ~"]);
        assert_eq!(read.focus.unwrap(), ["show", ""]);
        let read = commands("[agents]\neditor_command = [\"ed\"]\n", None).unwrap();
        assert_eq!(read.focus, None);
    }

    #[test]
    fn an_editor_command_that_cannot_be_run_is_refused_by_file_and_key() {
        for value in [
            "3",
            "\"ed --wait\"",
            "[]",
            "[\"\"]",
            "[\" \"]",
            "[\"ed\", 3]",
            "[\"./ed\"]",
            "[\"bin/ed\"]",
            "[\"~/bin/ed\"]",
            "[\"ed\", \"a\\u0000b\"]",
        ] {
            for (text, key) in [
                (format!("editor_command = {value}\n"), "editor_command"),
                (
                    format!("editor_command = [\"ed\"]\neditor_focus_command = {value}\n"),
                    "editor_focus_command",
                ),
            ] {
                let err = commands(&format!("[agents]\n{text}"), None).unwrap_err();
                assert!(
                    matches!(&err, Error::UnusableEditorCommand { key: named, .. }
                        if *named == format!("agents.{key}")),
                    "{text}: {err}"
                );
                let message = err.to_string();
                assert!(message.contains("/c/config.toml") && message.contains(key));
            }
        }
    }

    #[test]
    fn a_missing_editor_command_and_a_broken_file_say_what_to_do() {
        let missing = EditorCommands::read(&GlobalConfigText::Missing, "/c/config.toml".as_ref())
            .unwrap_err();
        for err in [
            missing,
            commands("[agents]\neditor_focus_command = [\"show\"]\n", None).unwrap_err(),
        ] {
            assert!(matches!(err, Error::EditorCommandNotSet { .. }), "{err}");
            let message = err.to_string();
            assert!(
                message.contains("/c/config.toml") && message.contains("agents.editor_command")
            );
        }
        // Naming both does not help here: the command would still be missing.
        for broken in ["[agents\n", "agents = 3\n"] {
            let message = commands(broken, None).unwrap_err().to_string();
            assert!(message.contains("/c/config.toml"), "{message}");
            assert!(!message.contains("--place"), "{message}");
        }
    }

    #[test]
    fn a_plan_repo_that_sets_an_editor_command_is_refused_whatever_the_user_has() {
        let own = "[agents]\neditor_command = [\"ed\"]\n";
        for user in [own, "", "[agents\n", "[agents]\neditor_command = 3\n"] {
            for (plan_repo, named) in [
                (
                    "[agents]\neditor_command = [\"ed\"]\n",
                    "agents.editor_command",
                ),
                (
                    "agents.editor_focus_command = 3\n",
                    "agents.editor_focus_command",
                ),
            ] {
                let err = commands(user, Some(plan_repo)).unwrap_err();
                assert!(
                    matches!(&err, Error::EditorCommandInPlanRepo { keys, .. } if *keys == [named]),
                    "{user} {plan_repo}: {err}"
                );
            }
        }
        for plan_repo in ["", "agents = 3\n", "[agents\neditor_command = 1\n"] {
            commands(own, Some(plan_repo)).unwrap();
        }
    }
}
