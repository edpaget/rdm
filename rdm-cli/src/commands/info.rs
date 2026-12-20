//! `rdm info` — reports what rdm actually resolved for the current
//! environment, plus the running binary's identity:
//! `{root, project, default_branch, default_format, version, binary}`.
//!
//! This is the single-call discovery contract an editor or plugin
//! integration needs to map its working directory to a plan repo location,
//! without scraping `rdm config list` (which checks the wrong env var for
//! `default_project` — see below) or reading `rdm.toml`/`config.toml`
//! directly.

use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::parser::ValueSource;
use rdm_core::config::{Config, ConfigSource, GlobalConfig};
use serde::Serialize;

use crate::OutputFormat;
use crate::paths;

/// What `rdm` actually resolved for the current environment: the plan repo
/// root, the selected project (if any), the defaults that would govern an
/// unqualified command, and the running binary's version and path. Powers
/// `rdm info --format json`, the single-call discovery contract an editor or
/// plugin integration resolves
/// `{root, project, default_branch, default_format, version, binary}`
/// against.
#[derive(Debug, Clone, Serialize)]
pub struct InfoJson {
    /// The resolved plan repo root path.
    pub root: String,
    /// The resolved project, if one could be determined. Omitted (not
    /// `null`) when no project resolves, so a plugin can detect "no project
    /// selected here" by the key's absence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The default branch that would govern review- and land-time behavior.
    pub default_branch: String,
    /// The default output format that would govern an unqualified command.
    pub default_format: String,
    /// The running rdm binary's crate version (e.g. `0.22.2`).
    pub version: String,
    /// The running rdm binary's path, as reported by the OS. Omitted (not
    /// `null`) when the OS cannot report it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
}

/// One resolved field, paired with the source it came from. `source` is
/// `None` for an unresolved `project`, and for `version`/`binary`, which
/// describe the running binary rather than any configuration.
struct InfoField {
    key: &'static str,
    value: Option<String>,
    source: Option<ConfigSource>,
}

/// Resolves and prints
/// `{root, project, default_branch, default_format, version, binary}`.
///
/// `version` is this binary's crate version and `binary` its
/// [`std::env::current_exe`] path (omitted/`(not set)` when the OS cannot
/// report it — never an error).
///
/// `root` and `root_source` are already resolved by the caller (`main.rs`)
/// — `root_source` distinguishes the `--root` flag from the `RDM_ROOT` env
/// var, which clap merges into a single value before this function ever
/// sees it, via `ArgMatches::value_source("root")`. `global_config` is
/// already loaded. `raw_repo_config` is the repo config as loaded from
/// `rdm.toml` by the caller — *not* yet merged with `global_config` — so
/// this function derives its own merged view via `with_global_defaults`
/// for resolution, while using the unmerged one to tell a repo-sourced
/// value apart from a global-sourced one (which the merge collapses) via
/// [`paths::resolve_config_value`], the same repo/global precedence helper
/// `rdm config get`/`config list` use. This way `rdm.toml` is parsed only
/// once per invocation (by the caller), not a second time here.
///
/// `format` is the fully-resolved output format governing *this command's*
/// own rendering (flag → `RDM_FORMAT` env → config → human default).
/// `cli_format_flag` is the raw, un-resolved `--format` flag alone (`None`
/// unless the flag was passed literally on the command line) — it is used
/// only to compute the *reported* `default_format` field's source, since
/// the same global `--format` flag does double duty as the value a plugin
/// would see for "what default_format would other commands use".
///
/// Project resolution deliberately goes through [`paths::resolve_project`]
/// (which reads `RDM_PROJECT`), never the `config list`/`config get` code
/// path (which checks `RDM_DEFAULT_PROJECT` for the `default_project` key)
/// — those are two different env vars, and `info` must report what the CLI
/// would really use.
///
/// # Errors
///
/// Returns an error if `--format table` is requested (not supported for
/// this command). Never errors on an unresolved project — it is reported
/// with the `project` field absent (JSON) or `(not set)` (human/markdown)
/// instead.
pub fn run(
    root: &Path,
    root_source: Option<ValueSource>,
    global_config: &GlobalConfig,
    raw_repo_config: &Config,
    format: OutputFormat,
    cli_format_flag: Option<OutputFormat>,
    project_flag: Option<String>,
) -> Result<()> {
    let repo_config = raw_repo_config.clone().with_global_defaults(global_config);
    let repo_config = &repo_config;

    let root_str = root.display().to_string();
    let root_source_label = match root_source {
        Some(ValueSource::CommandLine) => ConfigSource::Flag,
        Some(ValueSource::EnvVariable) => ConfigSource::Env,
        _ if global_config.root.is_some() => ConfigSource::Global,
        _ => ConfigSource::Default,
    };

    let project = paths::resolve_project(project_flag.clone(), repo_config).ok();
    let project_source = if project_flag.is_some() {
        Some(ConfigSource::Flag)
    } else if std::env::var("RDM_PROJECT").is_ok() {
        Some(ConfigSource::Env)
    } else {
        paths::resolve_config_value("default_project", raw_repo_config, global_config)
            .map(|resolved| resolved.source)
    };

    let rdm_core::config::ResolvedValue {
        value: default_branch,
        source: default_branch_source,
    } = rdm_core::config::resolve_default_branch(
        project.as_deref(),
        raw_repo_config,
        global_config,
        |k| std::env::var(k).ok(),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    // The global `--format` flag does double duty here: it selects info's
    // own rendering AND supplies the "flag" source/value for the reported
    // `default_format` field. There is no separate flag to represent "what
    // default_format would other commands use" — using the same one is
    // intentional, not an oversight.
    let cli_format = cli_format_flag.map(|f| f.to_string());
    let default_format = paths::resolve_format(cli_format.clone(), repo_config);
    let default_format_source = if cli_format.is_some() {
        ConfigSource::Flag
    } else if std::env::var("RDM_FORMAT").is_ok() {
        ConfigSource::Env
    } else {
        paths::resolve_config_value("default_format", raw_repo_config, global_config)
            .map_or(ConfigSource::Default, |resolved| resolved.source)
    };

    let version = env!("CARGO_PKG_VERSION").to_string();
    let binary = std::env::current_exe()
        .ok()
        .map(|path| path.display().to_string());

    let fields = vec![
        InfoField {
            key: "root",
            value: Some(root_str.clone()),
            source: Some(root_source_label),
        },
        InfoField {
            key: "project",
            value: project.clone(),
            source: project_source,
        },
        InfoField {
            key: "default_branch",
            value: Some(default_branch.clone()),
            source: Some(default_branch_source),
        },
        InfoField {
            key: "default_format",
            value: Some(default_format.clone()),
            source: Some(default_format_source),
        },
        InfoField {
            key: "version",
            value: Some(version.clone()),
            source: None,
        },
        InfoField {
            key: "binary",
            value: binary.clone(),
            source: None,
        },
    ];

    match format {
        OutputFormat::Json => {
            let info = InfoJson {
                root: root_str,
                project,
                default_branch,
                default_format,
                version,
                binary,
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&info).context("failed to serialize info result")?
            );
        }
        OutputFormat::Human => {
            print!("{}", render_human(&fields));
        }
        OutputFormat::Markdown => {
            print!("{}", render_markdown(&fields));
        }
        OutputFormat::Table => bail!(
            "--format table is not supported for 'info'; use --format human, --format json, --format markdown, or omit --format"
        ),
    }
    Ok(())
}

fn render_human(fields: &[InfoField]) -> String {
    let mut out = String::new();
    for field in fields {
        match (&field.value, &field.source) {
            (Some(value), Some(source)) => {
                out.push_str(&format!("{}: {value}  (source: {source})\n", field.key));
            }
            (Some(value), None) => {
                out.push_str(&format!("{}: {value}\n", field.key));
            }
            (None, _) => {
                out.push_str(&format!("{}: (not set)\n", field.key));
            }
        }
    }
    out
}

fn render_markdown(fields: &[InfoField]) -> String {
    let mut out = String::from("| Key | Value | Source |\n| --- | --- | --- |\n");
    for field in fields {
        match (&field.value, &field.source) {
            (Some(value), Some(source)) => {
                out.push_str(&format!("| {} | {value} | {source} |\n", field.key));
            }
            (Some(value), None) => {
                out.push_str(&format!("| {} | {value} | |\n", field.key));
            }
            (None, _) => {
                out.push_str(&format!("| {} | (not set) | |\n", field.key));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_json_omits_project_when_none() {
        let info = InfoJson {
            root: "/tmp/plan-repo".to_string(),
            project: None,
            default_branch: "main".to_string(),
            default_format: "human".to_string(),
            version: "1.2.3".to_string(),
            binary: None,
        };
        let v = serde_json::to_value(&info).unwrap();
        assert!(
            v.get("project").is_none(),
            "the 'project' key must be absent entirely when unresolved, not present as null: {v}"
        );
        assert_eq!(v["root"], "/tmp/plan-repo");
        assert_eq!(v["default_branch"], "main");
        assert_eq!(v["default_format"], "human");
        assert_eq!(v["version"], "1.2.3", "version is always present: {v}");
        assert!(
            v.get("binary").is_none(),
            "the 'binary' key must be absent entirely when unknown, not present as null: {v}"
        );
    }

    #[test]
    fn info_json_includes_project_when_some() {
        let info = InfoJson {
            root: "/tmp/plan-repo".to_string(),
            project: Some("rdm".to_string()),
            default_branch: "main".to_string(),
            default_format: "json".to_string(),
            version: "1.2.3".to_string(),
            binary: Some("/usr/local/bin/rdm".to_string()),
        };
        let v = serde_json::to_value(&info).unwrap();
        assert_eq!(v["project"], "rdm");
        assert_eq!(v["version"], "1.2.3");
        assert_eq!(v["binary"], "/usr/local/bin/rdm");
    }
}
