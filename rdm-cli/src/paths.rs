use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rdm_core::config::{GlobalConfig, KNOWN_KEYS, REPO_ONLY_KEYS, ResolvedValue};
use rdm_core::root::GlobalConfigFile;

/// Returns the path to the global config file.
///
/// Delegates to [`rdm_core::root::global_config_path`].
pub fn global_config_path() -> Option<PathBuf> {
    rdm_core::root::global_config_path()
}

/// Returns the default data directory for plan repos.
///
/// Delegates to [`rdm_core::root::default_data_dir`].
#[cfg(feature = "git")]
pub fn default_data_dir() -> Option<PathBuf> {
    rdm_core::root::default_data_dir()
}

/// Loads the global config from disk, returning `Default` if the file is missing.
///
/// Emits a warning to stderr if the config file contains invalid TOML.
pub fn load_global_config() -> GlobalConfig {
    match rdm_core::root::read_global_config() {
        GlobalConfigFile::Loaded(config) => *config,
        GlobalConfigFile::Invalid { path, error } => {
            eprintln!(
                "warning: ignoring malformed config at {}: {}",
                path.display(),
                error
            );
            GlobalConfig::default()
        }
        GlobalConfigFile::Missing | GlobalConfigFile::Unreadable { .. } => GlobalConfig::default(),
    }
}

/// Loads the global config strictly: a missing file is `Default`, but a file
/// that cannot be read, parsed, or validated is an error.
///
/// Used by `rdm ext trust` and `rdm ext untrust`, which rewrite the file:
/// rewriting one that does not parse would lose what it holds.
///
/// # Errors
///
/// Returns an error if the global config file exists but cannot be read,
/// parsed, or validated.
pub fn load_global_config_strict() -> Result<GlobalConfig> {
    match rdm_core::root::read_global_config() {
        GlobalConfigFile::Missing => Ok(GlobalConfig::default()),
        GlobalConfigFile::Unreadable { path, error } => {
            Err(anyhow::Error::new(error).context(format!("failed to read {}", path.display())))
        }
        GlobalConfigFile::Invalid { path, error } => Err(anyhow::anyhow!(
            "invalid config at {}: {error}",
            path.display()
        )),
        GlobalConfigFile::Loaded(config) => Ok(*config),
    }
}

/// Resolves the plan repo root using the priority chain:
///
/// 1. `--root` CLI flag / `RDM_ROOT` env var (passed as `cli_root`)
/// 2. `root` field in global config
/// 3. XDG data dir (`$XDG_DATA_HOME/rdm` or `~/.local/share/rdm`)
///
/// Delegates the chain to [`rdm_core::root::resolve_root`].
///
/// # Errors
///
/// Returns an error if no root can be determined (e.g. `$HOME` is not set
/// and no explicit root was provided).
pub fn resolve_root(cli_root: Option<PathBuf>, global: &GlobalConfig) -> Result<PathBuf> {
    rdm_core::root::resolve_root(cli_root, global).map_err(|_| {
        anyhow::anyhow!(
            "cannot determine plan repo location — set --root, RDM_ROOT, \
             or add root to ~/.config/rdm/config.toml"
        )
    })
}

/// Resolves the default project.
///
/// The `config` should already have global defaults merged via
/// [`Config::with_global_defaults`]. Priority: flag → env → config.
///
/// # Errors
///
/// Returns an error if no project could be determined.
pub fn resolve_project(flag: Option<String>, config: &rdm_core::config::Config) -> Result<String> {
    resolve_project_inner(flag, std::env::var("RDM_PROJECT").ok(), config)
}

fn resolve_project_inner(
    flag: Option<String>,
    env_project: Option<String>,
    config: &rdm_core::config::Config,
) -> Result<String> {
    if let Some(p) = flag {
        return Ok(p);
    }
    if let Some(p) = env_project {
        return Ok(p);
    }
    if let Some(p) = &config.default_project {
        return Ok(p.clone());
    }
    bail!(
        "no project specified — use --project, set RDM_PROJECT, \
         or set default_project in rdm.toml or ~/.config/rdm/config.toml"
    )
}

/// Resolves the review author. Priority: `--author` flag →
/// `RDM_REVIEW_AUTHOR` env var → `$USER` / `$USERNAME`.
///
/// Deliberately **not** `git`-gated: it reads only the environment, and the
/// `reviewed` gate's `--override-gate` actor is resolved through it on every
/// `phase update` / `task update`, in both the `git` and non-`git` builds.
///
/// # Errors
///
/// Returns an error when none of the sources yield a non-empty value.
pub fn resolve_review_author(flag: Option<String>) -> Result<String> {
    resolve_review_author_inner(
        flag,
        std::env::var("RDM_REVIEW_AUTHOR").ok(),
        std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok(),
    )
}

fn resolve_review_author_inner(
    flag: Option<String>,
    env_author: Option<String>,
    os_user: Option<String>,
) -> Result<String> {
    for candidate in [flag, env_author, os_user].into_iter().flatten() {
        if !candidate.trim().is_empty() {
            return Ok(candidate);
        }
    }
    bail!("cannot determine review author — pass --author <name> or set RDM_REVIEW_AUTHOR")
}

/// Resolves a remote name from an explicit argument or config.
///
/// The `config` should already have global defaults merged via
/// [`Config::with_global_defaults`].
///
/// # Errors
///
/// Returns an error if no remote name could be determined.
#[cfg(feature = "git")]
pub fn resolve_remote_name(
    name: Option<String>,
    config: &rdm_core::config::Config,
) -> Result<String> {
    if let Some(n) = name {
        return Ok(n);
    }
    if let Some(ref remote) = config.remote
        && let Some(ref d) = remote.default
    {
        return Ok(d.clone());
    }
    bail!("no remote specified — pass a remote name or set remote.default in rdm.toml")
}

/// Loads the `[models]` table the policy is read from, strictly: the repo
/// `<root>/rdm.toml`'s, else the global config's, else the default
/// ([`rdm_ext_models::config::effective`]).
///
/// Each file is checked whole: a missing file counts as no table, but one
/// that cannot be read, or whose keys (any key, `[models]` included) do not
/// parse or validate, is an error naming the file. Shared by `rdm model`
/// and `rdm agent-config claude --skills` / `--agents`, whose output feeds a
/// host runtime directly — silently resolving built-in defaults over a
/// rejected table would hide the error naming the valid values — so the
/// definitions agent-config generates are for the same policy
/// `rdm model resolve` reports.
///
/// # Errors
///
/// Returns an error if either config file exists but cannot be read,
/// parsed, or validated.
#[cfg(feature = "ext-models")]
pub fn load_model_config_strict(root: &Path) -> Result<rdm_ext_models::config::ModelsConfig> {
    use rdm_ext_models::config::{ModelsConfig, effective};
    let config_path = root.join("rdm.toml");
    let repo = match std::fs::read_to_string(&config_path) {
        Ok(text) => {
            let invalid = |e: rdm_core::error::Error| {
                anyhow::anyhow!("invalid config at {}: {e}", config_path.display())
            };
            rdm_core::config::Config::from_toml(&text).map_err(invalid)?;
            ModelsConfig::from_document(&text).map_err(invalid)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(e).with_context(|| format!("failed to read {}", config_path.display()));
        }
    };
    let global = match rdm_core::root::read_global_config_text() {
        rdm_core::root::GlobalConfigText::Missing => None,
        rdm_core::root::GlobalConfigText::Unreadable { path, error } => {
            return Err(
                anyhow::Error::new(error).context(format!("failed to read {}", path.display()))
            );
        }
        rdm_core::root::GlobalConfigText::Read { path, text } => {
            let invalid = |e: rdm_core::error::Error| {
                anyhow::anyhow!("invalid config at {}: {e}", path.display())
            };
            GlobalConfig::from_toml(&text).map_err(invalid)?;
            ModelsConfig::from_document(&text).map_err(invalid)?
        }
    };
    Ok(effective(repo, global))
}

/// Loads the repo config from `<root>/rdm.toml`, returning `Default` if missing.
///
/// Emits a warning to stderr if the config file contains invalid TOML.
pub fn load_repo_config(root: &Path) -> rdm_core::config::Config {
    let config_path = root.join("rdm.toml");
    let Ok(contents) = std::fs::read_to_string(&config_path) else {
        return rdm_core::config::Config::default();
    };
    match rdm_core::config::Config::from_toml(&contents) {
        Ok(config) => config,
        Err(e) => {
            eprintln!(
                "warning: ignoring malformed config at {}: {}",
                config_path.display(),
                e
            );
            rdm_core::config::Config::default()
        }
    }
}

/// Resolves the output format from the CLI flag, `RDM_FORMAT` env var, and config.
///
/// Priority: flag → env → config `default_format` → Human (as string `"human"`).
pub fn resolve_format(flag: Option<String>, config: &rdm_core::config::Config) -> String {
    resolve_format_inner(flag, std::env::var("RDM_FORMAT").ok(), config)
}

fn resolve_format_inner(
    flag: Option<String>,
    env_format: Option<String>,
    config: &rdm_core::config::Config,
) -> String {
    if let Some(f) = flag {
        return f;
    }
    if let Some(f) = env_format {
        return f;
    }
    if let Some(f) = &config.default_format {
        return f.clone();
    }
    "human".to_string()
}

/// Resolves a config value by key across repo and global config.
///
/// Returns `None` if the key is not set in either config. Delegates to
/// [`rdm_core::config::resolve_unscoped`].
pub fn resolve_config_value(
    key: &str,
    repo: &rdm_core::config::Config,
    global: &GlobalConfig,
) -> Option<ResolvedValue<String>> {
    rdm_core::config::resolve_unscoped(key, repo, global)
}

/// Saves the global config to the XDG config path.
///
/// Creates the parent directory if it does not exist.
///
/// **Audit exemption:** this writes `$XDG_CONFIG_HOME`, never `$RDM_ROOT`,
/// so it never needs to go through the plan repo's `Store` and is one of the
/// allowlisted raw `fs::write` sites in `no_raw_fs_write_audit`.
///
/// # Errors
///
/// Returns an error if the global config path cannot be determined, or if
/// serialization or file I/O fails.
pub fn save_global_config(config: &GlobalConfig) -> Result<()> {
    let path = global_config_path()
        .ok_or_else(|| anyhow::anyhow!("cannot determine global config path — is $HOME set?"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let toml_str = config
        .to_toml()
        .map_err(|e| anyhow::anyhow!("{e}"))
        .context("failed to serialize global config")?;
    std::fs::write(&path, toml_str)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

/// Sets a field on a global config by key name, with validation.
///
/// # Errors
///
/// Returns an error if the key is unknown or the value is invalid.
pub fn set_global_config_field(config: &mut GlobalConfig, key: &str, value: &str) -> Result<()> {
    match key {
        "root" => config.root = Some(PathBuf::from(value)),
        "default_project" => config.default_project = Some(value.to_string()),
        "default_format" => {
            config.default_format = Some(value.to_string());
            config.validate().map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        "remote.default" => {
            config.remote.get_or_insert_with(Default::default).default = Some(value.to_string());
        }
        "default_branch" => config.default_branch = Some(value.to_string()),
        "max_refutations" => {
            config.max_refutations = Some(rdm_core::config::parse_max_refutations(key, value)?);
        }
        "server.quick_filters" | "dispatch.verify" | "gates.reviewed" => {
            bail!("'{key}' can only be set in repo config — omit --global")
        }
        _ => bail!(
            "unknown config key: {key} — valid keys: {}",
            KNOWN_KEYS.join(", ")
        ),
    }
    Ok(())
}

/// Checks if a key is repo-only (cannot be set with `--global`).
pub fn is_repo_only(key: &str) -> bool {
    REPO_ONLY_KEYS.contains(&key)
}

/// Expands `~` and resolves `.`/`..` in a path.
///
/// Delegates to [`rdm_core::root::expand_root`].
///
/// # Errors
///
/// Returns an error if `~` is used but `$HOME` is not set, or if the path
/// cannot be made absolute.
pub fn expand_root(path: PathBuf) -> Result<PathBuf> {
    Ok(rdm_core::root::expand_root(path)?)
}

/// Warns, on stderr only, that `--no-index` is deprecated when it was given.
///
/// It is accepted for one release so no existing script breaks, but rdm no
/// longer generates an index at all (the `rdm index` command itself is
/// gone), so it has nothing to suppress. `--format json` stdout must stay
/// clean, hence stderr.
pub(crate) fn warn_no_index(no_index: bool) {
    if no_index {
        eprintln!(
            "warning: --no-index is deprecated and has no effect; INDEX.md is no longer regenerated on mutation."
        );
    }
}

/// Refuses the plan repo `cli_root` resolves to when its `rdm.toml`
/// requires a newer rdm, before any command reads or writes it. A root
/// that cannot be resolved is not refused here: the command that needs it
/// reports it ([`open_repo`]).
///
/// # Errors
///
/// [`rdm_core::root::ensure_supported_repo`]'s refusal.
pub(crate) fn ensure_supported(cli_root: Option<PathBuf>, global: &GlobalConfig) -> Result<()> {
    if let Some(root) = resolvable_root(cli_root, global) {
        rdm_core::root::ensure_supported_repo(&root)?;
    }
    Ok(())
}

/// [`ensure_supported`], then refuses a plan repo that requires an
/// extension this machine does not provide — reads included — checked
/// against `host` when one is already built, or a host built for the
/// check ([`crate::extensions::ensure_requirements`]).
///
/// # Errors
///
/// Either refusal.
pub(crate) fn ensure_openable(
    cli_root: Option<PathBuf>,
    global: &GlobalConfig,
    host: Option<&rdm_host::ExtensionHost<'_>>,
) -> Result<()> {
    ensure_supported(cli_root.clone(), global)?;
    if let Some(root) = resolvable_root(cli_root, global) {
        match host {
            Some(host) => crate::extensions::ensure_requirements_in(&root, global, host)?,
            None => crate::extensions::ensure_requirements(&root, global)?,
        }
    }
    Ok(())
}

/// The expanded root `cli_root` resolves to, or `None` when it cannot be
/// resolved.
fn resolvable_root(cli_root: Option<PathBuf>, global: &GlobalConfig) -> Option<PathBuf> {
    resolve_root(cli_root, global).and_then(expand_root).ok()
}

/// A plan repo a repo command has opened: see [`open_repo`].
pub(crate) struct OpenRepo {
    /// The expanded plan repo root.
    pub(crate) root: PathBuf,
    /// `<root>/rdm.toml` as written ([`load_repo_config`]).
    pub(crate) raw_config: rdm_core::config::Config,
    /// [`Self::raw_config`] with the global config filling the fields it
    /// leaves unset.
    pub(crate) config: rdm_core::config::Config,
    /// The output format: `--format`, then `RDM_FORMAT`, then the config's
    /// `default_format`, then human ([`resolve_format`]).
    pub(crate) format: crate::OutputFormat,
}

/// Opens the plan repo a repo command runs against, after every check
/// that refuses one, in order: [`ensure_openable`] (against `host`, as
/// there), then the root, which must resolve, then its config and the
/// output format `cli_format` resolves to.
///
/// The repo need not be initialized yet: [`OpenRepo::require_plan_repo`]
/// refuses one that is not, separately, so a command's own usage errors
/// are reported first and the commands that work before `rdm init` can
/// skip it.
///
/// # Errors
///
/// A refusal of [`ensure_openable`], a root that cannot be resolved, or a
/// format that is not one rdm knows.
pub(crate) fn open_repo(
    cli_root: Option<PathBuf>,
    cli_format: Option<crate::OutputFormat>,
    global: &GlobalConfig,
    host: Option<&rdm_host::ExtensionHost<'_>>,
) -> Result<OpenRepo> {
    ensure_openable(cli_root.clone(), global, host)?;
    let root = expand_root(resolve_root(cli_root, global)?)?;
    let raw_config = load_repo_config(&root);
    let config = raw_config.clone().with_global_defaults(global);
    let format = resolve_format(cli_format.map(|format| format.to_string()), &config)
        .parse::<crate::OutputFormat>()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(OpenRepo {
        root,
        raw_config,
        config,
        format,
    })
}

impl OpenRepo {
    /// Refuses a root that holds no plan repo: one without `rdm.toml`.
    ///
    /// # Errors
    ///
    /// That refusal, naming the root and `rdm init`.
    pub(crate) fn require_plan_repo(&self) -> Result<()> {
        if !self.root.join("rdm.toml").exists() {
            bail!(
                "no plan repo found at {} — run `rdm init` to create one",
                self.root.display()
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_project_flag_wins() {
        let config = rdm_core::config::Config {
            default_project: Some("config".to_string()),
            ..Default::default()
        };
        let result =
            resolve_project_inner(Some("flag".to_string()), Some("env".to_string()), &config)
                .unwrap();
        assert_eq!(result, "flag");
    }

    #[test]
    fn resolve_project_env_wins_over_config() {
        let config = rdm_core::config::Config {
            default_project: Some("config".to_string()),
            ..Default::default()
        };
        let result = resolve_project_inner(None, Some("env".to_string()), &config).unwrap();
        assert_eq!(result, "env");
    }

    #[test]
    fn resolve_project_config_fallback() {
        let config = rdm_core::config::Config {
            default_project: Some("config".to_string()),
            ..Default::default()
        };
        let result = resolve_project_inner(None, None, &config).unwrap();
        assert_eq!(result, "config");
    }

    #[test]
    fn resolve_project_error_when_nothing() {
        let config = rdm_core::config::Config::default();
        let result = resolve_project_inner(None, None, &config);
        assert!(result.is_err());
    }

    #[test]
    fn resolve_remote_name_flag_wins() {
        let config = rdm_core::config::Config::default();
        let result = resolve_remote_name(Some("origin".to_string()), &config).unwrap();
        assert_eq!(result, "origin");
    }

    #[test]
    fn resolve_remote_name_config_fallback() {
        let config = rdm_core::config::Config {
            remote: Some(rdm_core::config::RemoteConfig {
                default: Some("my-remote".to_string()),
            }),
            ..Default::default()
        };
        let result = resolve_remote_name(None, &config).unwrap();
        assert_eq!(result, "my-remote");
    }

    #[test]
    fn resolve_format_flag_wins() {
        let config = rdm_core::config::Config {
            default_format: Some("json".to_string()),
            ..Default::default()
        };
        let result = resolve_format_inner(
            Some("table".to_string()),
            Some("markdown".to_string()),
            &config,
        );
        assert_eq!(result, "table");
    }

    #[test]
    fn resolve_format_env_wins_over_config() {
        let config = rdm_core::config::Config {
            default_format: Some("json".to_string()),
            ..Default::default()
        };
        let result = resolve_format_inner(None, Some("markdown".to_string()), &config);
        assert_eq!(result, "markdown");
    }

    #[test]
    fn resolve_format_config_fallback() {
        let config = rdm_core::config::Config {
            default_format: Some("json".to_string()),
            ..Default::default()
        };
        let result = resolve_format_inner(None, None, &config);
        assert_eq!(result, "json");
    }

    #[test]
    fn resolve_format_default_human() {
        let config = rdm_core::config::Config::default();
        let result = resolve_format_inner(None, None, &config);
        assert_eq!(result, "human");
    }

    #[test]
    fn resolve_config_value_repo_wins() {
        let repo = rdm_core::config::Config {
            default_project: Some("repo-proj".to_string()),
            ..Default::default()
        };
        let global = GlobalConfig {
            default_project: Some("global-proj".to_string()),
            ..Default::default()
        };
        let resolved = resolve_config_value("default_project", &repo, &global).unwrap();
        assert_eq!(resolved.value, "repo-proj");
        assert_eq!(resolved.source, rdm_core::config::ConfigSource::Repo);
    }

    #[test]
    fn resolve_config_value_global_fallback() {
        let repo = rdm_core::config::Config::default();
        let global = GlobalConfig {
            default_project: Some("global-proj".to_string()),
            ..Default::default()
        };
        let resolved = resolve_config_value("default_project", &repo, &global).unwrap();
        assert_eq!(resolved.value, "global-proj");
        assert_eq!(resolved.source, rdm_core::config::ConfigSource::Global);
    }

    #[test]
    fn resolve_config_value_not_set() {
        let repo = rdm_core::config::Config::default();
        let global = GlobalConfig::default();
        let resolved = resolve_config_value("default_project", &repo, &global);
        assert!(resolved.is_none());
    }

    #[test]
    fn resolve_review_author_priority_chain() {
        // Flag wins over env and OS user.
        let author = resolve_review_author_inner(
            Some("flag".to_string()),
            Some("env".to_string()),
            Some("os".to_string()),
        )
        .unwrap();
        assert_eq!(author, "flag");
        // Env wins over OS user.
        let author =
            resolve_review_author_inner(None, Some("env".to_string()), Some("os".to_string()))
                .unwrap();
        assert_eq!(author, "env");
        // OS user is the last fallback.
        let author = resolve_review_author_inner(None, None, Some("os".to_string())).unwrap();
        assert_eq!(author, "os");
        // Empty/whitespace values are skipped, not returned.
        let author = resolve_review_author_inner(
            Some("  ".to_string()),
            Some(String::new()),
            Some("os".to_string()),
        )
        .unwrap();
        assert_eq!(author, "os");
        // Nothing available → actionable error.
        let err = resolve_review_author_inner(None, None, None).unwrap_err();
        assert!(err.to_string().contains("--author"));
    }

    #[test]
    fn load_repo_config_falls_back_on_malformed_toml() {
        let temp = tempfile::TempDir::new().unwrap();
        let config_path = temp.path().join("rdm.toml");
        // Write malformed TOML
        std::fs::write(&config_path, "invalid = [").unwrap();

        let config = load_repo_config(temp.path());
        assert_eq!(config, rdm_core::config::Config::default());
    }

    #[test]
    fn load_repo_config_silent_on_missing_file() {
        let temp = tempfile::TempDir::new().unwrap();
        // Don't create rdm.toml

        let config = load_repo_config(temp.path());
        assert_eq!(config, rdm_core::config::Config::default());
    }

    #[test]
    fn load_repo_config_silent_on_valid_toml() {
        let temp = tempfile::TempDir::new().unwrap();
        let config_path = temp.path().join("rdm.toml");
        let valid_toml = "default_project = \"my-proj\"\n";
        std::fs::write(&config_path, valid_toml).unwrap();

        let config = load_repo_config(temp.path());
        assert_eq!(config.default_project, Some("my-proj".to_string()));
    }
    #[test]
    fn dispatch_verify_is_repo_only() {
        assert!(is_repo_only("dispatch.verify"));
        assert!(!rdm_core::config::is_global_only("dispatch.verify"));
        let mut global = GlobalConfig::default();
        let err = set_global_config_field(&mut global, "dispatch.verify", "bash scripts/ci.sh")
            .expect_err("the global config must refuse dispatch.verify");
        assert!(
            err.to_string().contains("omit --global"),
            "the global rejection reuses the repo-only message: {err}"
        );
        assert_eq!(
            rdm_core::config::global_value(&global, "dispatch.verify"),
            None,
            "the global config has no dispatch.verify to read"
        );
    }

    #[test]
    fn resolve_config_value_dispatch_verify_reports_repo_source() {
        let mut repo = rdm_core::config::Config::default();
        rdm_core::config::set_key(&mut repo, "dispatch.verify", "bash scripts/ci.sh", None)
            .unwrap();
        let global = GlobalConfig::default();
        let resolved = resolve_config_value("dispatch.verify", &repo, &global).unwrap();
        assert_eq!(resolved.value, "bash scripts/ci.sh");
        assert_eq!(resolved.source, rdm_core::config::ConfigSource::Repo);
    }
}
