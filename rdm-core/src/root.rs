//! Plan repo root resolution: locating the plan repo directory (env-derived
//! override, global config, or XDG data dir) and expanding path shorthand
//! (`~`, `.`, `..`).
//!
//! These helpers are shared by every interface (CLI, server) so the plan
//! repo is located identically no matter how rdm is invoked. Binary crates
//! cannot import each other, so this logic lives in the core library.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::GlobalConfig;
use crate::error::{Error, Result};

/// Returns the path to the global config file.
///
/// Resolution: `$XDG_CONFIG_HOME/rdm/config.toml` or `~/.config/rdm/config.toml`.
/// Returns `None` if neither `$XDG_CONFIG_HOME` nor `$HOME` is set.
pub fn global_config_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        Some(PathBuf::from(xdg).join("rdm").join("config.toml"))
    } else {
        std::env::var("HOME").ok().map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("rdm")
                .join("config.toml")
        })
    }
}

/// Returns the default data directory for plan repos.
///
/// Resolution: `$XDG_DATA_HOME/rdm` or `~/.local/share/rdm`.
/// Returns `None` if neither `$XDG_DATA_HOME` nor `$HOME` is set.
pub fn default_data_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        Some(PathBuf::from(xdg).join("rdm"))
    } else {
        std::env::var("HOME")
            .ok()
            .map(|home| PathBuf::from(home).join(".local").join("share").join("rdm"))
    }
}

/// Returns the directory executable extensions' manifests are cached in.
///
/// Resolution: `$XDG_CACHE_HOME/rdm/extensions` or
/// `~/.cache/rdm/extensions`. Returns `None` if neither `$XDG_CACHE_HOME`
/// nor `$HOME` is set: there is then no cache. It only computes the path;
/// nothing is created.
pub fn extension_cache_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        Some(PathBuf::from(xdg).join("rdm").join("extensions"))
    } else {
        std::env::var("HOME").ok().map(|home| {
            PathBuf::from(home)
                .join(".cache")
                .join("rdm")
                .join("extensions")
        })
    }
}

/// What reading the global config file ([`global_config_path`]) found.
#[derive(Debug)]
pub enum GlobalConfigFile {
    /// No global config path can be determined, or nothing is at it.
    Missing,
    /// The file could not be read, or not told to be missing.
    Unreadable {
        /// The file's path.
        path: PathBuf,
        /// Why it could not be read.
        error: std::io::Error,
    },
    /// The file was read but is not a valid global config.
    Invalid {
        /// The file's path.
        path: PathBuf,
        /// Why it was rejected ([`GlobalConfig::from_toml`]'s error).
        error: Error,
    },
    /// The parsed global config, boxed: it dwarfs the other variants.
    Loaded(Box<GlobalConfig>),
}

impl GlobalConfigFile {
    /// The loaded config, or [`GlobalConfig::default`] when the file is
    /// missing, unreadable or invalid.
    #[must_use]
    pub fn or_default(self) -> GlobalConfig {
        match self {
            GlobalConfigFile::Loaded(config) => *config,
            _ => GlobalConfig::default(),
        }
    }
}

/// What reading the global config file's text ([`read_global_config_text`])
/// found.
#[derive(Debug)]
pub enum GlobalConfigText {
    /// No global config path can be determined, or nothing is at it.
    Missing,
    /// The file could not be read, or not told to be missing.
    Unreadable {
        /// The file's path.
        path: PathBuf,
        /// Why it could not be read.
        error: std::io::Error,
    },
    /// The file's path and text, not yet parsed.
    Read {
        /// The file's path.
        path: PathBuf,
        /// The file's text.
        text: String,
    },
}

/// Reads the global config file ([`global_config_path`]) as text, without
/// parsing it.
///
/// [`read_global_config`] parses what this reads, so a caller that reads a
/// section core does not interpret (the `[models]` table, which core keeps
/// opaque) reads the same file the same way.
///
/// A file is [`Missing`](GlobalConfigText::Missing) only when that is known:
/// one in a directory that may not be searched, or behind a link to nothing,
/// is [`Unreadable`](GlobalConfigText::Unreadable).
pub fn read_global_config_text() -> GlobalConfigText {
    let Some(path) = global_config_path() else {
        return GlobalConfigText::Missing;
    };
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::read_to_string(&path) {
        Ok(text) => GlobalConfigText::Read { path, text },
        Err(error)
            if matches!(error.kind(), NotFound | NotADirectory)
                && !path.ancestors().any(|at| at.is_symlink() && !at.exists()) =>
        {
            GlobalConfigText::Missing
        }
        Err(error) => GlobalConfigText::Unreadable { path, error },
    }
}

/// Reads and parses the global config file, reporting what it found.
///
/// The single reader of the global config: [`load_global_config`] and every
/// interface's loaders (lenient or strict) decide from its answer, and it
/// reads the file through [`read_global_config_text`], so they all read the
/// same file the same way.
pub fn read_global_config() -> GlobalConfigFile {
    let (path, contents) = match read_global_config_text() {
        GlobalConfigText::Missing => return GlobalConfigFile::Missing,
        GlobalConfigText::Unreadable { path, error } => {
            return GlobalConfigFile::Unreadable { path, error };
        }
        GlobalConfigText::Read { path, text } => (path, text),
    };
    match GlobalConfig::from_toml(&contents) {
        Ok(config) => GlobalConfigFile::Loaded(Box::new(config)),
        Err(error) => GlobalConfigFile::Invalid { path, error },
    }
}

/// Loads the global config from disk, returning [`GlobalConfig::default`] if
/// the file is missing, unreadable, or fails to parse.
pub fn load_global_config() -> GlobalConfig {
    read_global_config().or_default()
}

/// Writes `config` to the global config file ([`global_config_path`]),
/// creating its directory when it does not exist, and returns the path
/// written.
///
/// The writer beside [`read_global_config`]: the file is the user's, outside
/// every plan repo, so it is written directly, never through a store.
///
/// # Errors
///
/// [`Error::Io`] when neither `$XDG_CONFIG_HOME` nor `$HOME` is set, or when
/// the directory or the file cannot be written (naming the path), and
/// [`Error::ConfigSerialize`] when `config` does not serialize.
pub fn write_global_config(config: &GlobalConfig) -> Result<PathBuf> {
    let path = global_config_path().ok_or_else(|| {
        Error::Io(std::io::Error::other(
            "cannot determine global config path — is $HOME set?",
        ))
    })?;
    let failed = |target: &Path, e: std::io::Error| {
        Error::Io(std::io::Error::new(
            e.kind(),
            format!("failed to write {}: {e}", target.display()),
        ))
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| failed(parent, e))?;
    }
    std::fs::write(&path, config.to_toml()?).map_err(|e| failed(&path, e))?;
    Ok(path)
}

/// Resolves the plan repo root using the priority chain:
///
/// 1. `explicit` — a caller-supplied override (e.g. an already-merged `--root`
///    flag or `RDM_ROOT` env var)
/// 2. `root` field in the global config
/// 3. XDG data dir (`$XDG_DATA_HOME/rdm` or `~/.local/share/rdm`)
///
/// The returned path is *not* expanded; pass it through [`expand_root`] to
/// resolve `~` and normalize `.`/`..` segments.
///
/// # Errors
///
/// Returns [`Error::RootNotDetermined`] if none of the priority sources yields
/// a root (e.g. `$HOME` is not set and no explicit or global root was
/// provided).
pub fn resolve_root(explicit: Option<PathBuf>, global: &GlobalConfig) -> Result<PathBuf> {
    if let Some(root) = explicit {
        return Ok(root);
    }
    if let Some(root) = &global.root {
        return Ok(root.clone());
    }
    if let Some(data_dir) = default_data_dir() {
        return Ok(data_dir);
    }
    Err(Error::RootNotDetermined)
}

/// Expands `~` and resolves `.`/`..` in a path.
///
/// # Errors
///
/// Returns [`Error::HomeNotSet`] if `~` is used but `$HOME` is not set.
/// Returns [`Error::PathResolutionFailed`] if the path cannot be made
/// absolute.
pub fn expand_root(path: PathBuf) -> Result<PathBuf> {
    let path = if let Ok(rest) = path.strip_prefix("~") {
        let home = std::env::var("HOME").map_err(|source| Error::HomeNotSet { source })?;
        PathBuf::from(home).join(rest)
    } else {
        path
    };
    let abs = std::path::absolute(&path).map_err(|source| Error::PathResolutionFailed {
        path: path.clone(),
        source,
    })?;
    let mut normalized = PathBuf::new();
    for component in abs.components() {
        match component {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            c => normalized.push(c),
        }
    }
    Ok(normalized)
}

/// Refuses a plan repo whose `rdm.toml` requires a newer rdm.
///
/// Reads `<plan_root>/rdm.toml` and applies
/// [`check_min_rdm_version`](crate::config::check_min_rdm_version). A missing
/// or unreadable file is accepted: the regular config loaders report it.
///
/// # Errors
///
/// Returns [`Error::RepoRequiresNewerRdm`] or [`Error::InvalidConfigValue`]
/// as [`check_min_rdm_version`](crate::config::check_min_rdm_version) does.
pub fn ensure_supported_repo(plan_root: &Path) -> Result<()> {
    match std::fs::read_to_string(plan_root.join("rdm.toml")) {
        Ok(contents) => crate::config::check_min_rdm_version(&contents),
        Err(_) => Ok(()),
    }
}

/// The extensions a plan repo requires: the `[extensions.required]` table
/// of `<plan_root>/rdm.toml`, by name, each with its version range, merged
/// with the requirements the repo implies
/// ([`implied_requirements`](crate::config::implied_requirements)) under the
/// process environment.
///
/// [`required_extensions_with_env`] with `std::env::var`. A missing or
/// unreadable file requires nothing, as in [`ensure_supported_repo`].
///
/// # Errors
///
/// Returns [`Error::RepoExtensionKeyNotAllowed`] or
/// [`Error::InvalidConfigValue`] as
/// [`required_extensions`](crate::config::required_extensions) does.
pub fn required_extensions(plan_root: &Path) -> Result<BTreeMap<String, semver::VersionReq>> {
    required_extensions_with_env(plan_root, |k| std::env::var(k).ok())
}

/// [`required_extensions`] with the environment injected: the
/// `[extensions.required]` table merged with the requirements the repo
/// implies under `env`. An explicitly declared range wins over an implied
/// one.
///
/// # Errors
///
/// As [`required_extensions`].
pub fn required_extensions_with_env(
    plan_root: &Path,
    env: impl Fn(&str) -> Option<String>,
) -> Result<BTreeMap<String, semver::VersionReq>> {
    let Ok(contents) = std::fs::read_to_string(plan_root.join("rdm.toml")) else {
        return Ok(BTreeMap::new());
    };
    let mut required = crate::config::required_extensions(&contents)?;
    for (name, range) in crate::config::implied_requirements(&contents, env) {
        required.entry(name).or_insert(range);
    }
    Ok(required)
}

/// The requirements `<plan_root>/rdm.toml` implies under `env` (see
/// [`implied_requirements`](crate::config::implied_requirements)) that its
/// `[extensions.required]` table does not declare: the ones a refusal must
/// explain, since the repo never names them. A missing or unreadable file
/// implies nothing.
#[must_use]
pub fn implied_requirements(
    plan_root: &Path,
    env: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, semver::VersionReq> {
    let Ok(contents) = std::fs::read_to_string(plan_root.join("rdm.toml")) else {
        return BTreeMap::new();
    };
    let declared = crate::config::required_extensions(&contents).unwrap_or_default();
    crate::config::implied_requirements(&contents, env)
        .into_iter()
        .filter(|(name, _)| !declared.contains_key(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serializes tests that read or mutate process-global env vars (`HOME`,
    /// `XDG_DATA_HOME`), which race under the threaded test runner.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn ensure_supported_repo_checks_rdm_toml() {
        let dir = tempfile::TempDir::new().unwrap();
        ensure_supported_repo(dir.path()).unwrap();
        std::fs::write(dir.path().join("rdm.toml"), "default_format = \"json\"\n").unwrap();
        ensure_supported_repo(dir.path()).unwrap();
        std::fs::write(
            dir.path().join("rdm.toml"),
            "min_rdm_version = \"999.0.0\"\n",
        )
        .unwrap();
        assert!(matches!(
            ensure_supported_repo(dir.path()),
            Err(Error::RepoRequiresNewerRdm { .. })
        ));
    }

    /// Restores the captured env vars when dropped, so a panic mid-test cannot
    /// leak removed vars to the rest of the process.
    struct EnvGuard(Vec<(&'static str, Option<String>)>);

    impl EnvGuard {
        /// Captures the current values of `keys` for later restoration.
        fn capture(keys: &[&'static str]) -> Self {
            Self(keys.iter().map(|k| (*k, std::env::var(k).ok())).collect())
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (k, v) in &self.0 {
                // SAFETY: the test owning this guard holds ENV_LOCK for the
                // guard's whole lifetime, so no other thread reads or writes
                // these vars while we restore them.
                unsafe {
                    match v {
                        Some(val) => std::env::set_var(k, val),
                        None => std::env::remove_var(k),
                    }
                }
            }
        }
    }

    #[test]
    fn required_extensions_reads_rdm_toml() {
        let dir = tempfile::TempDir::new().unwrap();
        assert!(required_extensions(dir.path()).unwrap().is_empty());
        std::fs::write(
            dir.path().join("rdm.toml"),
            "[extensions.required]\nacme = \"^1\"\n",
        )
        .unwrap();
        let required = required_extensions(dir.path()).unwrap();
        assert_eq!(required.keys().collect::<Vec<_>>(), ["acme"]);
        std::fs::write(
            dir.path().join("rdm.toml"),
            "[extensions.trusted.acme]\npath = \"/opt/acme\"\n",
        )
        .unwrap();
        assert!(matches!(
            required_extensions(dir.path()),
            Err(Error::RepoExtensionKeyNotAllowed { .. })
        ));
    }

    #[test]
    fn required_extensions_merges_the_implied_gates_requirement() {
        let none = |_: &str| None;
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("rdm.toml"),
            "[gates]\nreviewed = true\n\n[extensions.required]\nacme = \"^1\"\n",
        )
        .unwrap();
        let required = required_extensions_with_env(dir.path(), none).unwrap();
        assert_eq!(required.keys().collect::<Vec<_>>(), ["acme", "gates"]);
        assert_eq!(required["gates"], semver::VersionReq::STAR);
        assert_eq!(
            implied_requirements(dir.path(), none)
                .keys()
                .collect::<Vec<_>>(),
            ["gates"]
        );

        std::fs::write(
            dir.path().join("rdm.toml"),
            "[gates]\nreviewed = true\n\n[extensions.required]\ngates = \"^0.25\"\n",
        )
        .unwrap();
        let required = required_extensions_with_env(dir.path(), none).unwrap();
        assert_eq!(
            required["gates"],
            semver::VersionReq::parse("^0.25").unwrap(),
            "an explicitly declared range wins"
        );
        assert!(
            implied_requirements(dir.path(), none).is_empty(),
            "a declared requirement is not reported as implied"
        );

        let off = |k: &str| (k == "RDM_REVIEWED_GATE").then(|| "false".to_string());
        std::fs::write(dir.path().join("rdm.toml"), "[gates]\nreviewed = true\n").unwrap();
        assert!(
            required_extensions_with_env(dir.path(), off)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn extension_cache_dir_follows_xdg_then_home() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = EnvGuard::capture(&["HOME", "XDG_CACHE_HOME"]);
        // SAFETY: ENV_LOCK is held above, so no other thread reads or writes
        // these vars while they are changed; the guard restores them.
        unsafe {
            std::env::set_var("XDG_CACHE_HOME", "/xdg/cache");
            std::env::set_var("HOME", "/home/me");
        }
        assert_eq!(
            extension_cache_dir(),
            Some(PathBuf::from("/xdg/cache/rdm/extensions"))
        );
        // SAFETY: as above.
        unsafe {
            std::env::remove_var("XDG_CACHE_HOME");
        }
        assert_eq!(
            extension_cache_dir(),
            Some(PathBuf::from("/home/me/.cache/rdm/extensions"))
        );
        // SAFETY: as above.
        unsafe {
            std::env::remove_var("HOME");
        }
        assert_eq!(extension_cache_dir(), None);
    }

    /// What reading the global config finds with `XDG_CONFIG_HOME` at `dir`.
    fn global_config_in(dir: &Path) -> GlobalConfigFile {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = EnvGuard::capture(&["XDG_CONFIG_HOME"]);
        // SAFETY: ENV_LOCK is held above, so no other thread reads or writes
        // the variable while it is changed; the guard restores it.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", dir) };
        read_global_config()
    }

    #[test]
    fn a_global_config_is_missing_only_where_nothing_is() {
        let dir = tempfile::TempDir::new().unwrap();
        assert!(matches!(
            global_config_in(dir.path()),
            GlobalConfigFile::Missing
        ));
        // A parent that is a file holds nothing.
        std::fs::write(dir.path().join("rdm"), "").unwrap();
        assert!(matches!(
            global_config_in(dir.path()),
            GlobalConfigFile::Missing
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_global_config_behind_a_link_to_nothing_is_unreadable() {
        for (link, inside) in [("rdm/config.toml", true), ("rdm", false)] {
            let dir = tempfile::TempDir::new().unwrap();
            if inside {
                std::fs::create_dir(dir.path().join("rdm")).unwrap();
            }
            std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join(link)).unwrap();
            assert!(
                matches!(
                    global_config_in(dir.path()),
                    GlobalConfigFile::Unreadable { .. }
                ),
                "{link}"
            );
        }
    }

    /// As root, which may search every directory, the file is simply read.
    #[cfg(unix)]
    #[test]
    fn a_global_config_that_cannot_be_told_to_exist_is_unreadable() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let shut = dir.path().join("rdm");
        std::fs::create_dir(&shut).unwrap();
        std::fs::write(shut.join("config.toml"), "").unwrap();
        let mode = |bits| std::fs::set_permissions(&shut, PermissionsExt::from_mode(bits)).unwrap();
        mode(0o000);
        let searchable = std::fs::metadata(shut.join("config.toml")).is_ok();
        let found = global_config_in(dir.path());
        mode(0o700);
        if searchable {
            assert!(matches!(found, GlobalConfigFile::Loaded(_)), "{found:?}");
        } else {
            assert!(
                matches!(found, GlobalConfigFile::Unreadable { .. }),
                "{found:?}"
            );
        }
    }

    #[test]
    fn resolve_root_explicit_wins() {
        let global = GlobalConfig {
            root: Some(PathBuf::from("/global/root")),
            ..Default::default()
        };
        let result = resolve_root(Some(PathBuf::from("/explicit/root")), &global).unwrap();
        assert_eq!(result, PathBuf::from("/explicit/root"));
    }

    #[test]
    fn resolve_root_global_config_wins() {
        let global = GlobalConfig {
            root: Some(PathBuf::from("/global/root")),
            ..Default::default()
        };
        let result = resolve_root(None, &global).unwrap();
        assert_eq!(result, PathBuf::from("/global/root"));
    }

    #[test]
    fn resolve_root_xdg_fallback() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let global = GlobalConfig::default();
        // As long as HOME is set, we get the XDG data dir fallback.
        let result = resolve_root(None, &global).unwrap();
        assert!(result.to_string_lossy().ends_with("/rdm"));
    }

    #[test]
    fn resolve_root_error_when_nothing() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Simulate no HOME and no XDG so default_data_dir() returns None. The
        // EnvGuard restores both vars on drop, even if the assertion panics.
        let global = GlobalConfig::default();
        let _restore = EnvGuard::capture(&["HOME", "XDG_DATA_HOME"]);
        // SAFETY: ENV_LOCK is held above, so no other thread reads or writes
        // these vars while they are unset.
        unsafe {
            std::env::remove_var("HOME");
            std::env::remove_var("XDG_DATA_HOME");
        }
        let result = resolve_root(None, &global);
        assert!(matches!(result, Err(Error::RootNotDetermined)));
    }

    #[test]
    fn expand_root_tilde_expands_to_home() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = std::env::var("HOME").unwrap();
        let result = expand_root(PathBuf::from("~")).unwrap();
        assert_eq!(result, PathBuf::from(&home));
    }

    #[test]
    fn expand_root_absolute_path_unchanged() {
        let result = expand_root(PathBuf::from("/tmp/plans")).unwrap();
        assert_eq!(result, PathBuf::from("/tmp/plans"));
    }

    #[test]
    fn expand_root_tilde_without_home_preserves_source() {
        use std::error::Error as _;
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Unset HOME so the `~` expansion fails. The EnvGuard restores it on
        // drop, even if an assertion panics.
        let _restore = EnvGuard::capture(&["HOME"]);
        // SAFETY: ENV_LOCK is held above, so no other thread reads or writes
        // HOME while it is unset.
        unsafe {
            std::env::remove_var("HOME");
        }
        let err = expand_root(PathBuf::from("~/plans")).unwrap_err();
        assert!(matches!(err, Error::HomeNotSet { .. }));
        // The underlying VarError must be preserved as the error source so the
        // anyhow chain (`{:#}`) still prints the ": environment variable not
        // found" tail, matching pre-refactor behavior.
        assert!(err.source().is_some());
    }
}
