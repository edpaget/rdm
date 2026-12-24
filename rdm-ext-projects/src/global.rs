//! The user's global config file, as `config.set` with `global` writes it:
//! which keys it may hold, and setting one by name.

use std::path::PathBuf;

use rdm_core::config::{GlobalAccessConfig, GlobalConfig, KNOWN_KEYS, REPO_ONLY_KEYS};
use rdm_host::adapter::AccessLevel;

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
        "server.access.user_header" => {
            access(config).user_header = Some(header_name(key, value)?);
        }
        "server.access.capability_header" => {
            access(config).capability_header = Some(header_name(key, value)?);
        }
        "server.access.capability" => {
            if value.trim().is_empty() {
                return Err(format!("{key} must name a capability"));
            }
            access(config).capability = Some(value.to_string());
        }
        "server.access.level" => {
            let level: AccessLevel = value.parse().map_err(|e| format!("invalid {key}: {e}"))?;
            access(config).level = Some(level.to_string());
        }
        "server.access.cloudflare" => {
            let on = rdm_core::config::parse_switch(key, value).map_err(|e| e.to_string())?;
            access(config).cloudflare = Some(on);
        }
        "server.access.hook" => {
            // The value is not repeated: it may hold a secret.
            if value.trim().is_empty() {
                return Err(format!("{key} must be the URL of the hook"));
            }
            access(config).hook = Some(value.to_string().into());
        }
        "server.access.hook_headers" => {
            if !value.split(',').map(str::trim).all(is_header_name) {
                return Err(format!(
                    "invalid {key}: it must hold names of headers, such as `Authorization`, \
                     with commas between them"
                ));
            }
            access(config).hook_headers = Some(value.to_string());
        }
        "server.access.hook_timeout" => {
            let secs =
                rdm_core::config::parse_hook_timeout(key, value).map_err(|e| e.to_string())?;
            access(config).hook_timeout = Some(secs);
        }
        "server.allow_sync" => {
            let on = rdm_core::config::parse_switch(key, value).map_err(|e| e.to_string())?;
            config
                .server
                .get_or_insert_with(Default::default)
                .allow_sync = Some(on);
        }
        "server.sync_timeout" => {
            let secs =
                rdm_core::config::parse_sync_timeout(key, value).map_err(|e| e.to_string())?;
            config
                .server
                .get_or_insert_with(Default::default)
                .sync_timeout = Some(secs);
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

/// The `[server.access]` table of `config`, made when it has none.
fn access(config: &mut GlobalConfig) -> &mut GlobalAccessConfig {
    let server = config.server.get_or_insert_with(Default::default);
    server.access.get_or_insert_with(Default::default)
}

/// `value`, when it is written as the name of an HTTP header.
///
/// `rdm serve` refuses more: a header clients send for a purpose of its own.
fn header_name(key: &str, value: &str) -> Result<String, String> {
    if !is_header_name(value) {
        return Err(format!(
            "invalid {key}: `{value}` is not the name of a header, such as `Tailscale-User-Login`"
        ));
    }
    Ok(value.to_string())
}

/// Whether `value` is written as the name of an HTTP header.
fn is_header_name(value: &str) -> bool {
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    !value.is_empty() && value.bytes().all(token)
}
