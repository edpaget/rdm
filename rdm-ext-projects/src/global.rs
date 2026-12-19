//! The user's global config file, as `config.set` with `global` writes it:
//! which keys it may hold, and setting one by name.

use std::path::PathBuf;

use rdm_core::config::{GlobalConfig, KNOWN_KEYS, REPO_ONLY_KEYS};

/// Whether `key` may be set only in a plan repo's `rdm.toml`, never in the
/// global config.
///
/// # Examples
///
/// ```
/// assert!(rdm_ext_projects::global::is_repo_only("dispatch.verify"));
/// assert!(!rdm_ext_projects::global::is_repo_only("default_project"));
/// ```
#[must_use]
pub fn is_repo_only(key: &str) -> bool {
    REPO_ONLY_KEYS.contains(&key)
}

/// Sets field `key` of `config` to `value`, validating the value as the
/// field reads it.
///
/// # Errors
///
/// The refusal's message, when `key` is repo-only or unknown, or `value` is
/// not valid for it.
///
/// # Examples
///
/// ```
/// use rdm_core::config::GlobalConfig;
/// use rdm_ext_projects::global::set_field;
///
/// let mut config = GlobalConfig::default();
/// set_field(&mut config, "default_project", "fbm").unwrap();
/// assert_eq!(config.default_project.as_deref(), Some("fbm"));
/// assert!(set_field(&mut config, "dispatch.verify", "make").is_err());
/// ```
pub fn set_field(config: &mut GlobalConfig, key: &str, value: &str) -> Result<(), String> {
    match key {
        "root" => config.root = Some(PathBuf::from(value)),
        "default_project" => config.default_project = Some(value.to_string()),
        "default_format" => {
            config.default_format = Some(value.to_string());
            config.validate().map_err(|e| e.to_string())?;
        }
        "remote.default" => {
            config.remote.get_or_insert_with(Default::default).default = Some(value.to_string());
        }
        "default_branch" => config.default_branch = Some(value.to_string()),
        "max_refutations" => {
            config.max_refutations = Some(
                rdm_core::config::parse_max_refutations(key, value).map_err(|e| e.to_string())?,
            );
        }
        _ if is_repo_only(key) => {
            return Err(format!(
                "'{key}' can only be set in repo config — omit --global"
            ));
        }
        _ => {
            return Err(format!(
                "unknown config key: {key} — valid keys: {}",
                KNOWN_KEYS.join(", ")
            ));
        }
    }
    Ok(())
}
