//! The machine-local records of launched and registered sessions: one JSON
//! file for each, in a directory only the user can read.
//!
//! This is no plan data. A session exists on one machine, in no project, and
//! its record outlives no reinstall, so it is not in the plan repo and goes
//! through no `Store`.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rdm_kernel::Timestamp;
use rdm_kernel::lock::FileLock;
use serde::{Deserialize, Serialize};

use crate::place::Handle;
use crate::{Environment, Error, Result};

/// The version of the record format this code writes, and the newest it
/// reads.
pub const RECORD_VERSION: u64 = 1;

/// What is recorded of a session. Neither its prompt nor whether it is alive
/// is: the one may be private, the other is asked each time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// [`RECORD_VERSION`].
    pub version: u64,
    /// The session's id, and the name of its file.
    pub id: String,
    /// The agent's name.
    pub agent: String,
    /// The place's name.
    pub place: String,
    /// The directory it was started in.
    pub directory: String,
    /// Its name.
    pub name: Option<String>,
    /// Its label.
    pub label: Option<String>,
    /// When it was launched.
    pub started_at: Timestamp,
    /// What its place finds it by.
    pub handle: Handle,
}

/// A record that was left out, because it cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The file.
    pub path: PathBuf,
    /// Why it cannot be read.
    pub reason: String,
}

/// The directory of the records.
#[derive(Debug, Clone)]
pub struct StateDirectory {
    dir: PathBuf,
}

impl StateDirectory {
    /// `$XDG_STATE_HOME/rdm/agents`, else `$HOME/.local/state/rdm/agents`. A
    /// variable that holds no absolute path counts as unset: a session
    /// launched in one directory must be found from another. Nothing is
    /// created.
    ///
    /// # Errors
    ///
    /// [`Error::NoStateDirectory`] when neither variable holds an absolute
    /// path.
    pub fn locate(environment: &Environment) -> Result<StateDirectory> {
        let absolute = |value: &Option<std::ffi::OsString>| {
            value
                .as_ref()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let root = absolute(&environment.xdg_state_home)
            .or_else(|| absolute(&environment.home).map(|home| home.join(".local/state")))
            .ok_or(Error::NoStateDirectory)?;
        Ok(StateDirectory {
            dir: root.join("rdm/agents"),
        })
    }

    /// Where the directory is, or would be.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Takes the lock that keeps two launches, or a launch and a stop, apart,
    /// waiting up to `wait` for another holder.
    ///
    /// # Errors
    ///
    /// - [`Error::Busy`] when another holder still has the lock after `wait`;
    /// - [`Error::State`] when the directory cannot be created, or the lock
    ///   file cannot be opened or locked.
    pub fn lock(&self, wait: Duration) -> Result<FileLock> {
        self.create()?;
        let path = self.dir.join("lock");
        FileLock::acquire(&path, wait)
            .map_err(|source| Error::State { path, source })?
            .ok_or(Error::Busy)
    }

    /// Every record, oldest first, and the files that could not be read as
    /// one.
    ///
    /// # Errors
    ///
    /// [`Error::State`] when the directory exists but cannot be listed.
    pub fn read(&self) -> Result<(Vec<Record>, Vec<Skipped>)> {
        let failed = |source| Error::State {
            path: self.dir.clone(),
            source,
        };
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok((Vec::new(), Vec::new())),
            Err(err) => return Err(failed(err)),
        };
        let mut records = Vec::new();
        let mut skipped = Vec::new();
        for entry in entries {
            let path = entry.map_err(failed)?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            match read_record(&path) {
                Ok(Some(record)) => records.push(record),
                Ok(None) => {}
                Err(reason) => skipped.push(Skipped { path, reason }),
            }
        }
        records.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
        skipped.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((records, skipped))
    }

    /// Writes `record`, whole or not at all.
    ///
    /// # Errors
    ///
    /// [`Error::State`] when the directory cannot be created, or the file
    /// cannot be written. No part of the record is then left under its name.
    pub fn write(&self, record: &Record) -> Result<()> {
        self.create()?;
        let path = self.file(&record.id);
        let temporary = self.dir.join(format!(".{}.tmp", record.id));
        let write = || -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(&serde_json::to_vec_pretty(record)?)?;
            file.write_all(b"\n")?;
            std::fs::rename(&temporary, &path)
        };
        write().map_err(|source| {
            // Best effort: the write's own error is the one to report.
            let _ = std::fs::remove_file(&temporary);
            Error::State { path, source }
        })
    }

    /// Removes the record of the session `id`, if there is one.
    ///
    /// # Errors
    ///
    /// [`Error::State`] when the file is there and cannot be removed.
    pub fn remove(&self, id: &str) -> Result<()> {
        let path = self.file(id);
        match std::fs::remove_file(&path) {
            Err(source) if source.kind() != ErrorKind::NotFound => {
                Err(Error::State { path, source })
            }
            _ => Ok(()),
        }
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn create(&self) -> Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(|source| Error::State {
                path: self.dir.clone(),
                source,
            })
    }
}

/// The record at `path`, or `None` when it was removed since the directory
/// was listed. The error says why the file is no record this code can use.
fn read_record(path: &Path) -> std::result::Result<Option<Record>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.to_string()),
    };
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|err| format!("not valid JSON: {err}"))?;
    if let Some(version) = value.get("version").and_then(serde_json::Value::as_u64)
        && version > RECORD_VERSION
    {
        return Err(format!(
            "written by a newer rdm, in version {version} of the format"
        ));
    }
    let record: Record =
        serde_json::from_value(value).map_err(|err| format!("not a session record: {err}"))?;
    // The id names the file to remove later, so it must be this one.
    if path.file_stem().is_none_or(|stem| *stem != *record.id) {
        return Err(format!("it records another session, {}", record.id));
    }
    Ok(Some(record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn environment(xdg_state_home: Option<&str>, home: Option<&str>) -> Environment {
        Environment {
            xdg_state_home: xdg_state_home.map(Into::into),
            home: home.map(Into::into),
            ..Environment::default()
        }
    }

    fn state_in(dir: &Path) -> StateDirectory {
        StateDirectory::locate(&environment(dir.to_str(), None)).unwrap()
    }

    fn record(id: &str, started_at: &str) -> Record {
        Record {
            version: RECORD_VERSION,
            id: id.to_string(),
            agent: "claude".to_string(),
            place: "tmux".to_string(),
            directory: "/work".to_string(),
            name: Some("Fixer".to_string()),
            label: None,
            started_at: started_at.parse().unwrap(),
            handle: Handle::Tmux {
                socket: "/tmp/tmux/default".to_string(),
            },
        }
    }

    #[test]
    fn the_directory_comes_from_the_first_variable_with_an_absolute_path() {
        let located = |xdg, home| {
            StateDirectory::locate(&environment(xdg, home)).map(|s| s.path().to_path_buf())
        };
        assert_eq!(
            located(Some("/state"), Some("/home/me")).unwrap(),
            Path::new("/state/rdm/agents")
        );
        for unset in [None, Some(""), Some("relative/state")] {
            assert_eq!(
                located(unset, Some("/home/me")).unwrap(),
                Path::new("/home/me/.local/state/rdm/agents")
            );
            assert!(matches!(located(unset, None), Err(Error::NoStateDirectory)));
            assert!(matches!(
                located(unset, Some("me")),
                Err(Error::NoStateDirectory)
            ));
        }
    }

    #[test]
    fn records_read_back_oldest_first_and_only_the_user_can_read_them() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_in(dir.path());
        assert_eq!(state.read().unwrap(), (vec![], vec![]));
        assert!(!state.path().exists());

        let later = record("b", "2026-12-24T10:00:00Z");
        let earlier = record("c", "2026-12-24T09:00:00Z");
        state.write(&later).unwrap();
        state.write(&earlier).unwrap();
        let _lock = state.lock(Duration::ZERO).unwrap();
        assert_eq!(state.read().unwrap(), (vec![earlier, later], vec![]));

        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(state.path()), 0o700);
        assert_eq!(mode(&state.path().join("b.json")), 0o600);

        state.remove("b").unwrap();
        state.remove("b").unwrap();
        assert_eq!(state.read().unwrap().0.len(), 1);
    }

    #[test]
    fn a_session_in_an_editor_reads_back_with_and_without_a_focus_command() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_in(dir.path());
        let hosted = |id: &str, started_at: &str, focus: Option<Vec<String>>| Record {
            place: "editor".to_string(),
            handle: Handle::Editor { focus },
            ..record(id, started_at)
        };
        let words = ["show", "-x", "$HOME"].map(str::to_string).to_vec();
        let with = hosted("a", "2026-12-24T09:00:00Z", Some(words));
        let without = hosted("b", "2026-12-24T10:00:00Z", None);
        state.write(&with).unwrap();
        state.write(&without).unwrap();
        assert_eq!(state.read().unwrap(), (vec![with, without], vec![]));
    }

    #[test]
    fn a_file_that_is_no_usable_record_is_skipped_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_in(dir.path());
        let good = record("good", "2026-12-24T10:00:00Z");
        state.write(&good).unwrap();
        let put = |name: &str, text: &str| std::fs::write(state.path().join(name), text).unwrap();
        put("broken.json", "{");
        put("newer.json", r#"{"version": 2, "id": "newer"}"#);
        put("partial.json", r#"{"version": 1, "id": "partial"}"#);
        put("renamed.json", &serde_json::to_string(&good).unwrap());

        let (records, skipped) = state.read().unwrap();
        assert_eq!(records, [good]);
        let reason = |name: &str| {
            &skipped
                .iter()
                .find(|s| s.path.ends_with(name))
                .unwrap_or_else(|| panic!("{name} was not skipped"))
                .reason
        };
        assert_eq!(skipped.len(), 4);
        assert!(reason("broken.json").contains("JSON"));
        assert!(reason("newer.json").contains("newer rdm"));
        assert!(reason("partial.json").contains("agent"));
        assert!(reason("renamed.json").contains("good"));
    }

    #[test]
    fn a_held_lock_refuses_a_second_holder_once_the_wait_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_in(dir.path());
        let held = state.lock(Duration::ZERO).unwrap();
        assert!(matches!(state.lock(Duration::ZERO), Err(Error::Busy)));
        drop(held);
        state.lock(Duration::ZERO).unwrap();
    }
}
