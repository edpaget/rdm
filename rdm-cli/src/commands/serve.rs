use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{Context, Result};
use rdm_server::forgery::AllowedHost;
use rdm_server::state::ServerOptions;

/// The environment variable of the allowed hosts, comma-separated.
const ALLOWED_HOSTS_ENV: &str = "RDM_SERVER_ALLOWED_HOSTS";

/// What `rdm serve` was asked for on its command line.
pub struct ServeOptions {
    /// The port to listen on.
    pub port: u16,
    /// The address to bind to.
    pub bind: String,
    /// The `--allowed-host` names.
    pub allowed_host: Vec<String>,
    /// The `--quick-filter` chips.
    pub quick_filter: Vec<String>,
    /// `--autocommit`.
    pub autocommit: bool,
    /// `--changeset <ID>`.
    pub changeset: Option<String>,
}

/// Starts the rdm REST API server over the CLI's host — every compiled
/// built-in, then the trusted executables `global` names
/// ([`crate::extensions::server_host`]).
///
/// The repo's `[extensions.required]` was checked against the CLI's host
/// when the repo was opened. It is checked again against the server's,
/// which also refuses an extension for a route or asset it cannot serve, so
/// a repo requiring an absent one never starts a server. An extension the
/// server's host refused and the repo does not require is named on stderr.
///
/// # Errors
///
/// Returns an error if an allowed host or a quick filter is invalid, the
/// repo requires an extension the server's host does not have, the tokio
/// runtime cannot be created, the listener cannot bind, or the server errors.
pub fn run(
    root: PathBuf,
    global: &rdm_core::config::GlobalConfig,
    options: ServeOptions,
) -> Result<()> {
    let ServeOptions {
        port,
        bind,
        allowed_host,
        quick_filter,
        autocommit,
        changeset,
    } = options;
    let loopback_only = is_loopback(&bind);
    let env = std::env::var(ALLOWED_HOSTS_ENV).ok();
    let allowed_hosts = allowed_hosts(&allowed_host, env.as_deref())?;
    if let Some(notice) = allowed_hosts_notice(loopback_only, &allowed_hosts) {
        eprintln!("{notice}");
    }
    let quick_filters = quick_filter_override(&quick_filter).context("invalid quick filter")?;
    if quick_filters.is_some() && cfg!(not(feature = "ext-web")) {
        eprintln!(
            "WARN: this rdm is built without its web extension, so no page shows the quick filters"
        );
    }
    // The operator decision, wired: staging-only by default, autocommit as
    // an explicit opt-in. The precedence rules live in
    // `ServerOptions::resolve`. See `docs/scoping-model-decision.md`.
    let options = ServerOptions::resolve(autocommit, changeset, |key| std::env::var(key).ok());
    let host = crate::extensions::server_host(global, quick_filters);
    let serving = host.host();
    crate::extensions::ensure_requirements_in(&root, global, &serving)?;
    for refusal in serving.refusals() {
        eprintln!("WARN: {refusal}");
    }
    drop(serving);
    let rt = tokio::runtime::Runtime::new().context("failed to create tokio runtime")?;
    rt.block_on(async {
        // The changeset every HTTP mutation journals to, and the one
        // `POST /ops/repo.commit` lands: `--changeset`, else `RDM_SESSION`,
        // else the rung chain, resolved once here and advertised as
        // `X-Rdm-Changeset`.
        let state = rdm_server::state::AppState {
            plan_root: root.clone(),
            loopback_only,
            allowed_hosts,
            mutation_policy: options.mutation_policy,
            host,
            ..Default::default()
        }
        .with_resolved_changeset(options.changeset)
        .with_history_index();
        if let Some(notice) = state.boot_notice() {
            eprintln!("{notice}");
        }
        let app = rdm_server::router::build_router(state);
        let addr = format!("{bind}:{port}");
        let listener = tokio::net::TcpListener::bind(&addr)
            .await
            .with_context(|| format!("failed to bind to {addr}"))?;
        let local_addr = listener.local_addr()?;
        eprintln!("rdm serve listening on http://{local_addr}");
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown_signal())
            .await
            .context("server error")?;
        Ok::<(), anyhow::Error>(())
    })?;
    Ok(())
}

/// Whether `bind` names a loopback address: `localhost`, or an IP address
/// that is loopback. Anything else is the operator opting into network
/// exposure.
fn is_loopback(bind: &str) -> bool {
    bind.eq_ignore_ascii_case("localhost")
        || bind
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();

    #[cfg(unix)]
    {
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler");
        tokio::select! {
            _ = ctrl_c => {},
            _ = sigterm.recv() => {},
        }
    }

    #[cfg(not(unix))]
    {
        ctrl_c.await.ok();
    }

    eprintln!("\nShutting down gracefully...");
}

/// The hostnames the operator allows a loopback server to answer for: the
/// `--allowed-host` flags, else `env`, the value of
/// `RDM_SERVER_ALLOWED_HOSTS`; they do not merge. Never the plan repo's
/// `rdm.toml`, which a pull could change to widen access.
///
/// # Errors
///
/// A value of either that is no plain hostname, a blank one in the
/// variable's list included. A blank variable counts as unset.
fn allowed_hosts(flags: &[String], env: Option<&str>) -> Result<Vec<AllowedHost>> {
    let (source, values): (_, Vec<&str>) = match env {
        _ if !flags.is_empty() => ("--allowed-host", flags.iter().map(String::as_str).collect()),
        Some(list) if !list.trim().is_empty() => {
            (ALLOWED_HOSTS_ENV, list.split(',').map(str::trim).collect())
        }
        _ => return Ok(Vec::new()),
    };
    values
        .into_iter()
        .map(|value| AllowedHost::from_str(value).with_context(|| format!("invalid {source}")))
        .collect()
}

/// The warning that `allowed` does nothing, for a server that is not bound to
/// loopback and so checks no hostname; `None` when there is nothing to say.
fn allowed_hosts_notice(loopback_only: bool, allowed: &[AllowedHost]) -> Option<String> {
    if loopback_only || allowed.is_empty() {
        return None;
    }
    let names: Vec<String> = allowed.iter().map(AllowedHost::to_string).collect();
    Some(format!(
        "WARN: the allowed hosts ({}) have no effect: this server is not bound to loopback, so \
         it answers for any host",
        names.join(", ")
    ))
}

/// The quick filters the operator gave the server, which replace the plan
/// repo's `[server.quick_filters]`: the `--quick-filter` flags, else
/// `RDM_SERVER_QUICK_FILTERS`; they do not merge. `None` when neither is
/// given, and each page then shows the plan repo's.
///
/// # Errors
///
/// A flag that is no `Label:tag`, or a variable that does not parse.
fn quick_filter_override(
    cli_flags: &[String],
) -> Result<Option<Vec<rdm_core::config::QuickFilter>>> {
    use rdm_core::config::{QuickFilter, parse_quick_filters_env};

    if !cli_flags.is_empty() {
        let mut out = Vec::with_capacity(cli_flags.len());
        for raw in cli_flags {
            let (label, tag) = raw
                .split_once(':')
                .with_context(|| format!("--quick-filter '{raw}': expected 'Label:tag'"))?;
            let label = label.trim();
            let tag = tag.trim();
            if label.is_empty() || tag.is_empty() {
                anyhow::bail!("--quick-filter '{raw}': label and tag must be non-empty");
            }
            out.push(QuickFilter {
                label: label.to_string(),
                tag: tag.to_string(),
            });
        }
        return Ok(Some(out));
    }

    if let Ok(env_value) = std::env::var("RDM_SERVER_QUICK_FILTERS")
        && !env_value.trim().is_empty()
    {
        return parse_quick_filters_env(&env_value)
            .map(Some)
            .context("RDM_SERVER_QUICK_FILTERS");
    }

    Ok(None)
}

#[cfg(test)]
mod loopback {
    use super::is_loopback;

    #[test]
    fn loopback_binds_are_recognised() {
        for bind in [
            "127.0.0.1",
            "127.0.0.2",
            "::1",
            "[::1]",
            "localhost",
            "LocalHost",
        ] {
            assert!(is_loopback(bind), "{bind}");
        }
        for bind in ["0.0.0.0", "::", "192.168.1.10", "example.com"] {
            assert!(!is_loopback(bind), "{bind}");
        }
    }
}

#[cfg(test)]
mod allowed_hosts {
    use super::{allowed_hosts, allowed_hosts_notice};

    fn flags(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn resolved(given: &[&str], env: Option<&str>) -> Vec<String> {
        let hosts = allowed_hosts(&flags(given), env).unwrap();
        hosts.iter().map(|host| host.to_string()).collect()
    }

    #[test]
    fn allowed_host_flags_replace_the_variable() {
        let none: [&str; 0] = [];
        assert_eq!(resolved(&[], None), none);
        assert_eq!(resolved(&[], Some("")), none);
        assert_eq!(resolved(&[], Some("  ")), none);
        assert_eq!(
            resolved(&[], Some(" a.example , b.example")),
            ["a.example", "b.example"]
        );
        assert_eq!(
            resolved(&["c.example", "d.example"], Some("a.example")),
            ["c.example", "d.example"]
        );
        // The variable is not even read.
        assert_eq!(resolved(&["c.example"], Some("*")), ["c.example"]);
    }

    #[test]
    fn an_invalid_allowed_host_names_its_source_and_value() {
        for (given, env, source, value) in [
            (&["ok", "a:1"][..], None, "--allowed-host", "`a:1`"),
            (&[""], None, "--allowed-host", "``"),
            (
                &[],
                Some("ok, *.ts.net"),
                "RDM_SERVER_ALLOWED_HOSTS",
                "`*.ts.net`",
            ),
            (&[], Some("a,,b"), "RDM_SERVER_ALLOWED_HOSTS", "``"),
        ] {
            let err = allowed_hosts(&flags(given), env).unwrap_err();
            let said = format!("{err:#}");
            assert!(said.contains(source), "{said}");
            assert!(said.contains(value), "{said}");
        }
    }

    #[test]
    fn allowed_hosts_off_loopback_are_said_to_have_no_effect() {
        let given = allowed_hosts(&flags(&["rdm.example"]), None).unwrap();
        assert_eq!(allowed_hosts_notice(true, &given), None);
        assert_eq!(allowed_hosts_notice(true, &[]), None);
        assert_eq!(allowed_hosts_notice(false, &[]), None);
        let notice = allowed_hosts_notice(false, &given).unwrap();
        assert!(notice.starts_with("WARN: "), "{notice}");
        assert!(notice.contains("rdm.example"), "{notice}");
    }
}

#[cfg(test)]
mod quick_filter_precedence {
    use super::quick_filter_override;

    const ENV_KEY: &str = "RDM_SERVER_QUICK_FILTERS";

    // These tests mutate the process env, so they cannot run in parallel
    // safely. We serialize with a static mutex.
    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        use std::sync::{Mutex, OnceLock};
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    }

    #[test]
    fn no_env_and_no_flags_leave_the_plan_repo_s() {
        let _g = env_lock();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::remove_var(ENV_KEY) };
        let resolved = quick_filter_override(&[]).unwrap();
        assert_eq!(resolved, None);
    }

    #[test]
    fn env_overrides_toml() {
        let _g = env_lock();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::set_var(ENV_KEY, "EnvA:e1,EnvB:e2") };
        let resolved = quick_filter_override(&[]).unwrap().unwrap();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::remove_var(ENV_KEY) };
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].label, "EnvA");
        assert_eq!(resolved[0].tag, "e1");
    }

    #[test]
    fn cli_flags_override_env_and_toml() {
        let _g = env_lock();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::set_var(ENV_KEY, "EnvA:e1") };
        let flags = vec!["FlagA:f1".to_string(), "FlagB:f2".to_string()];
        let resolved = quick_filter_override(&flags).unwrap().unwrap();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::remove_var(ENV_KEY) };
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].label, "FlagA");
        assert_eq!(resolved[1].tag, "f2");
    }

    #[test]
    fn an_empty_env_leaves_the_plan_repo_s() {
        let _g = env_lock();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::set_var(ENV_KEY, "") };
        let resolved = quick_filter_override(&[]).unwrap();
        // SAFETY: tests in this mod serialize on env_lock() above.
        unsafe { std::env::remove_var(ENV_KEY) };
        assert_eq!(resolved, None);
    }

    #[test]
    fn invalid_cli_flag_returns_error() {
        let _g = env_lock();
        let result = quick_filter_override(&["BadFlag".to_string()]);
        assert!(result.is_err());
    }

    #[test]
    fn empty_label_in_cli_flag_rejected() {
        let _g = env_lock();
        let result = quick_filter_override(&[":bug".to_string()]);
        assert!(result.is_err());
    }
}
