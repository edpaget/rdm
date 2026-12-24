use std::ffi::OsString;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rdm_core::config::{
    DEFAULT_HOOK_TIMEOUT, DEFAULT_SYNC_TIMEOUT, GlobalAccessConfig, GlobalServerConfig, HookUrl,
    env_key, parse_hook_timeout, parse_switch, parse_sync_timeout, repo_server_keys,
};
use rdm_host::adapter::AccessLevel;
use rdm_kernel::store::repo::Unattended;
use rdm_server::access::{AccessPolicy, Grant, ProxyHeader};
use rdm_server::forgery::AllowedHost;
use rdm_server::hook::{AuthorizationHook, ForwardedHeader, InvalidHook};
use rdm_server::state::ServerOptions;

use crate::cli::{AccessArgs, SyncArgs};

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
    /// The `--access-*` settings.
    pub access: AccessArgs,
    /// `--allow-sync` and `--sync-timeout`.
    pub sync: SyncArgs,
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
/// `global` must have been loaded strictly
/// ([`load_global_config_strict`](crate::paths::load_global_config_strict)):
/// defaults in place of a file that restricts access would lift it.
///
/// # Errors
///
/// Returns an error if an allowed host or a quick filter is invalid, the
/// access settings are not valid together ([`access_policy`]) or believe a
/// proxy on a bind that is not loopback, a sync setting is not valid
/// ([`sync_limit`]), the repo requires an extension the server's host does
/// not have, the tokio runtime cannot be created, the listener cannot bind,
/// or the server errors.
pub fn run(
    root: PathBuf,
    global: &rdm_core::config::GlobalConfig,
    options: ServeOptions,
) -> Result<()> {
    let ServeOptions {
        port,
        bind,
        allowed_host,
        access,
        sync,
        quick_filter,
        autocommit,
        changeset,
    } = options;
    let loopback_only = is_loopback(&bind);
    let configured = global.server.as_ref();
    let env = |key: &str| std::env::var_os(key);
    let sync = sync_limit(&sync, env, configured)?.map(|limit| Unattended {
        limit,
        stop: Arc::new(AtomicBool::new(false)),
    });
    let access = access_policy(&access, env, configured.and_then(|s| s.access.as_ref()))?;
    let access = match access {
        // Nobody says who is calling, so whoever calls may do what the
        // operator let the server do.
        AccessPolicy::Open(_) if sync.is_some() => AccessPolicy::Open(AccessLevel::Sync),
        access => access,
    };
    let proxied = access.believes_proxy();
    if proxied && !loopback_only {
        bail!(PROXY_NEEDS_LOOPBACK);
    }
    // Text that cannot be read sets nothing, here as elsewhere.
    let repo_config = std::fs::read_to_string(root.join(rdm_core::config::REPO_CONFIG_FILE));
    if let Some(notice) = repo_server_notice(&repo_config.unwrap_or_default()) {
        eprintln!("{notice}");
    }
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
            access,
            sync: sync.clone(),
            mutation_policy: options.mutation_policy,
            host,
            ..Default::default()
        }
        .with_resolved_changeset(options.changeset)
        .with_history_index();
        if let Some(notice) = state.boot_notice() {
            eprintln!("{notice}");
        }
        eprintln!("{}", access_notice(&state.access));
        if let Some(sync) = &sync {
            eprintln!("{}", sync_notice(sync.limit));
        }
        let app = rdm_server::router::build_router(state);
        let addr = format!("{bind}:{port}");
        let listener = tokio::net::TcpListener::bind(&addr)
            .await
            .with_context(|| format!("failed to bind to {addr}"))?;
        let local_addr = listener.local_addr()?;
        // `localhost` is whatever this machine resolves it to.
        if proxied && !local_addr.ip().is_loopback() {
            bail!(PROXY_NEEDS_LOOPBACK);
        }
        eprintln!("rdm serve listening on http://{local_addr}");
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                shutdown_signal().await;
                // A request that waits for a remote would hold the server up
                // for as long as the limit is.
                if let Some(sync) = sync {
                    sync.stop.store(true, Ordering::Relaxed);
                }
            })
            .await
            .context("server error")?;
        Ok::<(), anyhow::Error>(())
    })?;
    Ok(())
}

/// Why a server that believes a proxy's headers is bound to loopback only.
const PROXY_NEEDS_LOOPBACK: &str = "the proxy's headers are only believed on a loopback bind, \
     because anyone who can reach this server directly could write them; use --bind 127.0.0.1";

/// A setting: where it was given, and its value.
type Setting = (String, String);

/// What each request may do: every one everything, or what a proxy or an
/// authorization hook says, when any `server.access.*` setting is given. Each
/// setting is its flag, else its environment variable, read with `env`, else
/// `configured`, the user's own configuration. Never the plan repo's
/// `rdm.toml`, which a pull could change to widen access.
///
/// # Errors
///
/// No case that is unclear leaves the server open. Refused are two sources of
/// the user, whichever places they were given in; what [`proxy_policy`],
/// [`cloudflare_policy`] and [`hook_policy`] refuse; any other setting without
/// a source; and a variable that is set but blank, or not UTF-8, even when a
/// flag replaces it.
fn access_policy(
    flags: &AccessArgs,
    env: impl Fn(&str) -> Option<OsString>,
    configured: Option<&GlobalAccessConfig>,
) -> Result<AccessPolicy> {
    let env = &env;
    let setting = |name: &str, flag: &Option<String>, configured: Option<String>| {
        let key = format!("server.access.{name}");
        let variable = env_key(&key);
        let given = match env(&variable) {
            None => None,
            Some(value) => Some(
                value
                    .into_string()
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .with_context(|| {
                        format!("{variable} is set, but blank or not UTF-8: give it a value, or unset it")
                    })?,
            ),
        };
        let flagged = flag.clone().map(|value| {
            let flag = format!("--access-{}", name.replace('_', "-"));
            (flag, value)
        });
        let configured = configured.map(|value| (format!("{key} in your configuration"), value));
        Ok::<_, anyhow::Error>(
            flagged
                .or_else(|| given.map(|value| (variable, value)))
                .or(configured),
        )
    };
    let of = |field: fn(&GlobalAccessConfig) -> Option<String>| configured.and_then(field);
    let user = setting(
        "user_header",
        &flags.user_header,
        of(|a| a.user_header.clone()),
    )?;
    let header = setting(
        "capability_header",
        &flags.capability_header,
        of(|a| a.capability_header.clone()),
    )?;
    let capability = setting(
        "capability",
        &flags.capability,
        of(|a| a.capability.clone()),
    )?;
    let level = setting("level", &flags.level, of(|a| a.level.clone()))?;
    let url = |url: &HookUrl| url.as_str().to_string();
    let hook = setting(
        "hook",
        &flags.hook.as_ref().map(url),
        configured.and_then(|a| a.hook.as_ref()).map(url),
    )?;
    let hook_headers = setting(
        "hook_headers",
        &flags.hook_headers,
        of(|a| a.hook_headers.clone()),
    )?;
    let hook_timeout = setting(
        "hook_timeout",
        &flags.hook_timeout,
        of(|a| a.hook_timeout.map(|secs| secs.to_string())),
    )?;
    let cloudflare = cloudflare(flags.cloudflare, env, configured)?;

    let sources = [
        user.as_ref().map(|(source, _)| source),
        cloudflare.as_ref(),
        hook.as_ref().map(|(source, _)| source),
    ];
    let sources: Vec<&String> = sources.into_iter().flatten().collect();
    if let [one, other, ..] = sources[..] {
        bail!("{one} and {other} each say who is calling, and may disagree: set one of them");
    }
    if let Some(hook) = hook {
        return hook_policy(
            hook,
            hook_headers,
            hook_timeout,
            header.or(capability).or(level),
        );
    }
    if let Some((source, _)) = hook_headers.or(hook_timeout) {
        bail!("{source} is about an authorization hook, and there is none: set --access-hook too");
    }
    if let Some(cloudflare) = cloudflare {
        return cloudflare_policy(&cloudflare, header.or(capability), level);
    }
    if let Some(user) = user {
        return proxy_policy(user, header, capability, level);
    }
    match (header.or(capability), level) {
        (None, None) => Ok(AccessPolicy::default()),
        (Some((source, _)), _) => Err(anyhow!(
            "{source} needs the header the proxy names the user in: set --access-user-header too"
        )),
        (None, Some((source, _))) => Err(anyhow!(
            "{source} says what a user may do, but nothing says who is calling: set \
             --access-user-header or --access-cloudflare too"
        )),
    }
}

/// The policy of a server that asks the authorization hook at `hook`, sending
/// it `headers`; `granting` is a setting that says what a user may do.
///
/// # Errors
///
/// No headers, one that cannot be sent or one named twice; a URL that is none
/// of a hook on this machine, which the error does not repeat, since it may
/// hold a secret; a time that is not from 1 to 60 seconds; and any `granting`.
fn hook_policy(
    (hook, url): Setting,
    headers: Option<Setting>,
    timeout: Option<Setting>,
    granting: Option<Setting>,
) -> Result<AccessPolicy> {
    if let Some((granting, _)) = granting {
        bail!("{granting} does not go with {hook}: the hook decides what each request may do");
    }
    let Some((source, headers)) = headers else {
        bail!(
            "{hook} needs the names of the headers that say who is calling: set \
             --access-hook-headers too"
        );
    };
    let headers = headers
        .split(',')
        .map(|name| ForwardedHeader::from_str(name.trim()))
        .collect::<Result<Vec<_>, _>>()
        .with_context(|| format!("invalid {source}"))?;
    let timeout = match timeout {
        Some((source, secs)) => parse_hook_timeout(&source, &secs)?,
        None => DEFAULT_HOOK_TIMEOUT,
    };
    let made = AuthorizationHook::new(&url, headers, Duration::from_secs(timeout));
    let made = made.map_err(|err| {
        let about = match err {
            InvalidHook::NoHeaders | InvalidHook::Repeated(_) => source,
            _ => hook,
        };
        anyhow::Error::new(err).context(format!("invalid {about}"))
    })?;
    Ok(AccessPolicy::Hook(made))
}

/// Where the user is said to come from Cloudflare Access's token, or `None`
/// when it does not. An off switch counts as none.
///
/// # Errors
///
/// A variable that [`parse_switch`] refuses, even when the flag replaces it.
fn cloudflare(
    flag: bool,
    env: impl Fn(&str) -> Option<OsString>,
    configured: Option<&GlobalAccessConfig>,
) -> Result<Option<String>> {
    let key = "server.access.cloudflare";
    let variable = env_key(key);
    let given = env(&variable)
        // What is not UTF-8 is no switch once it is replaced.
        .map(|value| parse_switch(&variable, &value.to_string_lossy()))
        .transpose()?;
    let (source, on) = match (flag, given) {
        (true, _) => ("--access-cloudflare".to_string(), true),
        (false, Some(on)) => (variable, on),
        (false, None) => (
            format!("{key} in your configuration"),
            configured.and_then(|access| access.cloudflare) == Some(true),
        ),
    };
    Ok(on.then_some(source))
}

/// The level `setting` gives.
fn access_level((source, level): &Setting) -> Result<AccessLevel> {
    AccessLevel::from_str(level).with_context(|| format!("invalid {source}"))
}

/// The policy of a server that takes the user from Cloudflare Access's token,
/// as `cloudflare` says; `granting` is a setting for a proxy that says what a
/// user may do.
///
/// # Errors
///
/// No level, or one that is none, and any `granting`.
fn cloudflare_policy(
    cloudflare: &str,
    granting: Option<Setting>,
    level: Option<Setting>,
) -> Result<AccessPolicy> {
    if let Some((granting, _)) = granting {
        bail!(
            "{granting} does not go with {cloudflare}: Cloudflare sets no such header, so a \
             client could send its own and choose what it may do; set --access-level instead"
        );
    }
    let Some(level) = level else {
        bail!("{cloudflare} says who a user is but not what a user may do: set --access-level too")
    };
    Ok(AccessPolicy::CloudflareAccess(access_level(&level)?))
}

/// The policy of a server that takes the user from the header `user` names.
///
/// # Errors
///
/// Neither a level nor a capability, or both; a capability without its header,
/// or the reverse; a header that is no name a proxy could use, or named for
/// both; an unknown level; and a blank capability.
fn proxy_policy(
    user: Setting,
    header: Option<Setting>,
    capability: Option<Setting>,
    level: Option<Setting>,
) -> Result<AccessPolicy> {
    let user_header = proxy_header(&user)?;
    let grant = match (level, header, capability) {
        (Some(level), None, None) => Grant::Level(access_level(&level)?),
        (None, Some(header), Some((source, name))) => {
            if name.trim().is_empty() {
                bail!("{source} is blank: it must name a capability");
            }
            let header = proxy_header(&header)?;
            if header == user_header {
                bail!(
                    "`{header}` is given both for the user and for the capabilities: they are \
                     two headers"
                );
            }
            Grant::Capability { header, name }
        }
        (None, None, None) => bail!(
            "{} names the user but not what a user may do: set --access-level, or \
             --access-capability-header and --access-capability",
            user.0
        ),
        (None, Some((source, _)), None) => bail!("{source} needs --access-capability too"),
        (None, None, Some((source, _))) => {
            bail!("{source} needs --access-capability-header too")
        }
        (Some((level, _)), Some((other, _)), _) | (Some((level, _)), None, Some((other, _))) => {
            bail!(
                "{level} gives every user one level and {other} takes it from a capability: set \
                 one of them"
            )
        }
    };
    Ok(AccessPolicy::ProxyHeaders { user_header, grant })
}

/// How long a fetch, pull or push may wait for its remote, or `None` when no
/// request may make one. `allow_sync` and `sync_timeout` are each its flag,
/// else its environment variable, read with `env`, else `configured`, the
/// user's own configuration. Never the plan repo's `rdm.toml`, as for
/// [`access_policy`].
///
/// # Errors
///
/// A value of either, wherever it is given and whether or not it is the one
/// that counts, that [`parse_switch`] or [`parse_sync_timeout`] refuses;
/// a variable that is set but blank, or not UTF-8, included.
fn sync_limit(
    flags: &SyncArgs,
    env: impl Fn(&str) -> Option<OsString>,
    configured: Option<&GlobalServerConfig>,
) -> Result<Option<Duration>> {
    let variable = |key: &str| {
        let name = env_key(key);
        // What is not UTF-8 is no value of either once it is replaced.
        env(&name).map(|value| (name, value.to_string_lossy().into_owned()))
    };
    let key = "server.allow_sync";
    let allowed = variable(key)
        .map(|(name, value)| parse_switch(&name, &value))
        .transpose()?;
    let allowed = flags.allow_sync
        || allowed
            .or_else(|| configured.and_then(|server| server.allow_sync))
            .unwrap_or(false);

    let key = "server.sync_timeout";
    let flag = flags.sync_timeout.clone();
    let configured = configured.and_then(|server| server.sync_timeout);
    let given = [
        flag.map(|value| ("--sync-timeout".to_string(), value)),
        variable(key),
        configured.map(|secs| (key.to_string(), secs.to_string())),
    ];
    let given = given
        .into_iter()
        .flatten()
        .map(|(source, value)| parse_sync_timeout(&source, &value))
        .collect::<rdm_core::error::Result<Vec<u64>>>()?;
    let limit = given.first().copied().unwrap_or(DEFAULT_SYNC_TIMEOUT);
    Ok(allowed.then(|| Duration::from_secs(limit)))
}

/// What a server that lets requests sync says of it when it starts.
fn sync_notice(limit: Duration) -> String {
    format!(
        "rdm serve: a request with the `sync` level may fetch, pull and push the plan repo's \
         remotes, waiting at most {} s for one",
        limit.as_secs()
    )
}

/// The header `value` names, which `source` gave.
fn proxy_header((source, value): &Setting) -> Result<ProxyHeader> {
    ProxyHeader::from_str(value).with_context(|| format!("invalid {source}"))
}

/// What the server says of `access` when it starts, whatever it is, so that a
/// misspelled variable shows.
fn access_notice(access: &AccessPolicy) -> String {
    match access {
        AccessPolicy::Open(AccessLevel::Sync) => {
            "rdm serve: every request may read, write, commit and sync".to_string()
        }
        AccessPolicy::Open(_) => "rdm serve: every request may read, write and commit".to_string(),
        AccessPolicy::ProxyHeaders { user_header, grant } => {
            let levels = match grant {
                Grant::Level(level) => format!("level `{level}` for every user"),
                Grant::Capability { header, name } => {
                    format!("levels from capability `{name}` in `{header}`")
                }
            };
            format!("rdm serve: access from the proxy header `{user_header}`, {levels}")
        }
        AccessPolicy::CloudflareAccess(level) => format!(
            "rdm serve: access from the Cloudflare Access token, level `{level}` for every user; \
             rdm does not check the token's signature, so cloudflared must validate it \
             (access.required)"
        ),
        AccessPolicy::Hook(hook) => {
            let headers = hook.headers().iter().map(|header| format!("`{header}`"));
            format!(
                "rdm serve: access from the authorization hook at {}, which is sent {}",
                hook.origin(),
                headers.collect::<Vec<_>>().join(", ")
            )
        }
    }
}

/// The warning that the access and sync settings of `rdm_toml`, the plan
/// repo's configuration, do nothing; `None` when it has none.
fn repo_server_notice(rdm_toml: &str) -> Option<String> {
    let keys = repo_server_keys(rdm_toml);
    if keys.is_empty() {
        return None;
    }
    let (keys, have) = (
        keys.join(", "),
        if keys.len() == 1 { "has" } else { "have" },
    );
    Some(format!(
        "WARN: rdm.toml sets {keys}, which {have} no effect: what a request may do is set with \
         flags of rdm serve, RDM_SERVER_* variables or your own configuration \
         (~/.config/rdm/config.toml), never by the plan repo"
    ))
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
mod access {
    use super::*;

    const USER: &str = "Tailscale-User-Login";
    const CAPABILITIES: &str = "Tailscale-App-Capabilities";

    /// The settings `given`, by the names the configuration has for them.
    fn configured(given: &[(&str, &str)]) -> GlobalAccessConfig {
        let mut config = GlobalAccessConfig::default();
        for (name, value) in given {
            let field = match *name {
                "user_header" => &mut config.user_header,
                "capability_header" => &mut config.capability_header,
                "capability" => &mut config.capability,
                "level" => &mut config.level,
                "hook_headers" => &mut config.hook_headers,
                "cloudflare" => {
                    config.cloudflare = Some(*value == "true");
                    continue;
                }
                "hook" => {
                    config.hook = Some(value.to_string().into());
                    continue;
                }
                "hook_timeout" => {
                    config.hook_timeout = Some(value.parse().unwrap());
                    continue;
                }
                other => panic!("{other}"),
            };
            *field = Some(value.to_string());
        }
        config
    }

    fn flags(given: &[(&str, &str)]) -> AccessArgs {
        let GlobalAccessConfig {
            user_header,
            capability_header,
            capability,
            level,
            cloudflare,
            hook,
            hook_headers,
            hook_timeout,
        } = configured(given);
        AccessArgs {
            user_header,
            capability_header,
            capability,
            level,
            cloudflare: cloudflare == Some(true),
            hook,
            hook_headers,
            hook_timeout: hook_timeout.map(|secs| secs.to_string()),
        }
    }

    /// The policy of the same settings `given` in one place: by flag, by
    /// variable, or in the user's configuration.
    fn everywhere(given: &[(&str, &str)]) -> [Result<AccessPolicy>; 3] {
        let variable = |key: &str| {
            let found = given
                .iter()
                .find(|(name, _)| key == format!("RDM_SERVER_ACCESS_{}", name.to_uppercase()));
            found.map(|(_, value)| OsString::from(value))
        };
        [
            access_policy(&flags(given), |_| None, None),
            access_policy(&flags(&[]), variable, None),
            access_policy(&flags(&[]), |_| None, Some(&configured(given))),
        ]
    }

    fn level(level: AccessLevel) -> AccessPolicy {
        AccessPolicy::ProxyHeaders {
            user_header: USER.parse().unwrap(),
            grant: Grant::Level(level),
        }
    }

    #[test]
    fn settings_are_taken_from_each_of_their_places() {
        for policy in everywhere(&[]) {
            assert_eq!(policy.unwrap(), AccessPolicy::Open(AccessLevel::Commit));
        }
        for policy in everywhere(&[("user_header", USER), ("level", "write")]) {
            let policy = policy.unwrap();
            assert_eq!(policy, level(AccessLevel::Write));
            assert_eq!(
                access_notice(&policy),
                "rdm serve: access from the proxy header `Tailscale-User-Login`, level `write` \
                 for every user"
            );
        }
        for policy in everywhere(&[
            ("user_header", USER),
            ("capability_header", CAPABILITIES),
            ("capability", "example.com/cap/rdm"),
        ]) {
            assert_eq!(
                access_notice(&policy.unwrap()),
                "rdm serve: access from the proxy header `Tailscale-User-Login`, levels from \
                 capability `example.com/cap/rdm` in `Tailscale-App-Capabilities`"
            );
        }
        for policy in everywhere(&[("cloudflare", "true"), ("level", "write")]) {
            let policy = policy.unwrap();
            assert_eq!(policy, AccessPolicy::CloudflareAccess(AccessLevel::Write));
            assert_eq!(
                access_notice(&policy),
                "rdm serve: access from the Cloudflare Access token, level `write` for every \
                 user; rdm does not check the token's signature, so cloudflared must validate it \
                 (access.required)"
            );
        }
        for (timeout, secs) in [(None, 5), (Some("60"), 60)] {
            let mut given = vec![
                ("hook", "http://localhost:9000/hunter2?key=swordfish"),
                ("hook_headers", "Authorization, X-Key"),
            ];
            given.extend(timeout.map(|secs| ("hook_timeout", secs)));
            for policy in everywhere(&given) {
                let policy = policy.unwrap();
                let headers = ["Authorization", "X-Key"].map(|name| name.parse().unwrap());
                let hook =
                    AuthorizationHook::new(given[0].1, headers.into(), Duration::from_secs(secs));
                assert_eq!(policy, AccessPolicy::Hook(hook.unwrap()));
                assert_eq!(
                    access_notice(&policy),
                    "rdm serve: access from the authorization hook at http://localhost:9000, \
                     which is sent `Authorization`, `X-Key`"
                );
            }
        }
        // Off is as if it were not given.
        for policy in everywhere(&[("cloudflare", "false")]) {
            assert_eq!(policy.unwrap(), AccessPolicy::default());
        }
        let user = [
            ("cloudflare", "false"),
            ("user_header", USER),
            ("level", "read"),
        ];
        for policy in everywhere(&user) {
            assert_eq!(policy.unwrap(), level(AccessLevel::Read));
        }
    }

    /// The sources of the user are counted once each is resolved, wherever
    /// they were given.
    #[test]
    fn two_sources_of_the_user_are_refused() {
        let cloudflare = ("cloudflare", "true");
        let user = ("user_header", USER);
        let read = ("level", "read");
        let hook = ("hook", "http://127.0.0.1:9000");
        let headers = ("hook_headers", "Authorization");
        for given in [
            &[cloudflare, user, read][..],
            &[cloudflare, hook, headers],
            &[user, hook, headers],
            &[user, cloudflare, hook, headers],
        ] {
            for policy in everywhere(given) {
                let said = policy.unwrap_err().to_string();
                assert!(said.contains("set one of them"), "{given:?}: {said}");
            }
        }
        let config = configured(&[cloudflare, read]);
        let said = access_policy(&flags(&[user]), |_| None, Some(&config)).unwrap_err();
        for source in [
            "--access-user-header",
            "server.access.cloudflare in your configuration",
        ] {
            assert!(said.to_string().contains(source), "{said}");
        }
        // A variable that turns it off settles it.
        let off = |key: &str| (key == "RDM_SERVER_ACCESS_CLOUDFLARE").then(|| "0".into());
        let resolved = access_policy(&flags(&[user]), off, Some(&config)).unwrap();
        assert_eq!(resolved, level(AccessLevel::Read));
        // The flag turns it on again.
        let resolved = access_policy(&flags(&[cloudflare]), off, Some(&config)).unwrap();
        assert_eq!(resolved, AccessPolicy::CloudflareAccess(AccessLevel::Read));
    }

    #[test]
    fn a_switch_that_is_not_clear_stops_the_start() {
        for value in ["", " ", "yes", "TRUE"] {
            let variable =
                |key: &str| (key == "RDM_SERVER_ACCESS_CLOUDFLARE").then(|| OsString::from(value));
            for flags in [
                flags(&[]),
                flags(&[("cloudflare", "true"), ("level", "read")]),
            ] {
                let said = access_policy(&flags, variable, None)
                    .unwrap_err()
                    .to_string();
                assert!(said.contains("RDM_SERVER_ACCESS_CLOUDFLARE"), "{said}");
            }
        }
    }

    #[test]
    fn a_flag_wins_over_a_variable_over_the_configuration() {
        let config = configured(&[("user_header", USER), ("level", "read")]);
        let variable = |key: &str| (key == "RDM_SERVER_ACCESS_LEVEL").then(|| "write".into());
        let none = flags(&[]);
        let resolved = access_policy(&none, |_| None, Some(&config)).unwrap();
        assert_eq!(resolved, level(AccessLevel::Read));
        let resolved = access_policy(&none, variable, Some(&config)).unwrap();
        assert_eq!(resolved, level(AccessLevel::Write));
        let flag = flags(&[("level", "commit")]);
        let resolved = access_policy(&flag, variable, Some(&config)).unwrap();
        assert_eq!(resolved, level(AccessLevel::Commit));
    }

    #[test]
    fn half_a_configuration_is_refused() {
        let user = ("user_header", USER);
        let header = ("capability_header", CAPABILITIES);
        let capability = ("capability", "example.com/cap/rdm");
        let level = ("level", "read");
        let cloudflare = ("cloudflare", "true");
        let hook = ("hook", "http://127.0.0.1:9000/s3cret");
        let headers = ("hook_headers", "Authorization");
        let timeout = ("hook_timeout", "9");
        for (given, says) in [
            (&[hook][..], "--access-hook-headers too"),
            (&[hook, timeout], "--access-hook-headers too"),
            (&[headers], "--access-hook too"),
            (&[timeout], "--access-hook too"),
            (&[user, level, headers], "--access-hook too"),
            (&[cloudflare, level, timeout], "--access-hook too"),
            (&[hook, headers, level], "does not go with"),
            (&[hook, headers, header], "does not go with"),
            (&[hook, headers, capability], "does not go with"),
            (&[hook, ("hook_headers", "Cookie,cookie")], "named twice"),
            (&[hook, ("hook_headers", "Cookie,")], "names of headers"),
            (&[hook, ("hook_headers", "Cookie, Host")], "of its own"),
            (&[hook, headers, ("hook_timeout", "0")], "from 1 to 60"),
            (&[hook, headers, ("hook_timeout", "61")], "from 1 to 60"),
            (&[level], "nothing says who is calling"),
            (&[cloudflare], "not what a user may do"),
            (&[cloudflare, header, level], "does not go with"),
            (&[cloudflare, capability, level], "does not go with"),
            (&[cloudflare, header, capability], "does not go with"),
            (
                &[cloudflare, ("level", "admin")],
                "read, write, commit, sync",
            ),
            (&[header], "--access-user-header too"),
            (&[capability], "--access-user-header too"),
            (&[header, capability], "--access-user-header too"),
            (&[user], "not what a user may do"),
            (&[user, header], "--access-capability too"),
            (&[user, capability], "--access-capability-header too"),
            (&[user, level, header, capability], "one of them"),
            (&[user, level, header], "one of them"),
            (&[user, level, capability], "one of them"),
            (&[user, ("level", "admin")], "read, write, commit, sync"),
            (&[user, ("level", "Read")], "read, write, commit, sync"),
            (&[("user_header", "User Login"), level], "not the name"),
            (&[("user_header", "Host"), level], "of its own"),
            (&[("user_header", "X-Rdm-Actor"), level], "of its own"),
            (
                &[user, ("capability_header", "Cookie"), capability],
                "of its own",
            ),
            (
                &[
                    user,
                    ("capability_header", "tailscale-user-login"),
                    capability,
                ],
                "two headers",
            ),
        ] {
            for policy in everywhere(given) {
                let said = format!("{:#}", policy.expect_err(says));
                assert!(said.contains(says), "{given:?}: {said}");
                assert!(!said.contains("s3cret"), "{given:?}: {said}");
            }
        }
    }

    /// Its path and query may hold a secret.
    #[test]
    fn an_invalid_hook_names_its_source_and_not_its_url() {
        for url in [
            "s3cret",
            "https://127.0.0.1:9000/s3cret",
            "http://hook.example/s3cret",
            "http://localhost.evil.example/s3cret",
            "http://ed:s3cret@127.0.0.1:9000/",
            "http://127.0.0.1:9000/s3cret#s3cret",
        ] {
            let given = [("hook", url), ("hook_headers", "Authorization")];
            let sources = [
                "invalid --access-hook:",
                "invalid RDM_SERVER_ACCESS_HOOK:",
                "invalid server.access.hook in your configuration:",
            ];
            for (policy, source) in everywhere(&given).into_iter().zip(sources) {
                let err = policy.unwrap_err();
                let said = format!("{err:#}");
                assert!(said.contains(source), "{said}");
                assert!(!format!("{said}{err:?}").contains("s3cret"), "{said}");
            }
        }
    }

    #[test]
    fn a_blank_setting_is_not_an_unset_one() {
        for name in [
            "user_header",
            "capability_header",
            "capability",
            "level",
            "hook",
            "hook_headers",
        ] {
            for blank in ["", "  "] {
                for policy in everywhere(&[(name, blank)]) {
                    assert!(policy.is_err(), "{name}: {policy:?}");
                }
            }
            // Even where a flag replaces it.
            let variable = env_key(&format!("server.access.{name}"));
            let given = flags(&[("user_header", USER), ("level", "read")]);
            let blank = |key: &str| (key == variable).then(OsString::new);
            let said = access_policy(&given, blank, None).unwrap_err().to_string();
            assert!(said.contains(&variable), "{said}");
        }
        // One that is a number in the configuration.
        let blank = |key: &str| (key == "RDM_SERVER_ACCESS_HOOK_TIMEOUT").then(|| " ".into());
        let given = flags(&[("hook_timeout", "9")]);
        let said = access_policy(&given, blank, None).unwrap_err().to_string();
        assert!(said.contains("RDM_SERVER_ACCESS_HOOK_TIMEOUT"), "{said}");

        let capability = [
            ("user_header", USER),
            ("capability_header", CAPABILITIES),
            ("capability", " "),
        ];
        for policy in everywhere(&capability) {
            assert!(policy.is_err(), "{policy:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_variable_that_is_not_utf_8_is_refused() {
        use std::os::unix::ffi::OsStringExt;

        let variable = |key: &str| {
            (key == "RDM_SERVER_ACCESS_USER_HEADER").then(|| OsString::from_vec(vec![0xff]))
        };
        let said = access_policy(&flags(&[]), variable, None).unwrap_err();
        assert!(said.to_string().contains("RDM_SERVER_ACCESS_USER_HEADER"));
    }

    #[test]
    fn a_plan_repo_s_settings_are_said_to_have_no_effect() {
        assert_eq!(repo_server_notice("default_project = \"p\"\n"), None);
        let said = repo_server_notice("[server.access]\nlevel = \"sync\"\n").unwrap();
        assert!(
            said.starts_with("WARN: rdm.toml sets server.access.level, which has no effect: "),
            "{said}"
        );
        assert!(!said.contains("sync"), "{said}");
    }
}

#[cfg(test)]
mod sync {
    use super::*;

    fn flags(allow_sync: bool, sync_timeout: Option<&str>) -> SyncArgs {
        SyncArgs {
            allow_sync,
            sync_timeout: sync_timeout.map(str::to_string),
        }
    }

    fn configured(allow_sync: Option<bool>, sync_timeout: Option<u64>) -> GlobalServerConfig {
        GlobalServerConfig {
            allow_sync,
            sync_timeout,
            ..Default::default()
        }
    }

    /// The limit in seconds with these variables' values, `None` when no
    /// request may sync.
    fn resolved(
        flags: &SyncArgs,
        (allow, timeout): (Option<&str>, Option<&str>),
        configured: &GlobalServerConfig,
    ) -> Result<Option<u64>> {
        let env = |key: &str| {
            let value = match key {
                "RDM_SERVER_ALLOW_SYNC" => allow,
                "RDM_SERVER_SYNC_TIMEOUT" => timeout,
                other => panic!("{other}"),
            };
            value.map(OsString::from)
        };
        Ok(sync_limit(flags, env, Some(configured))?.map(|limit| limit.as_secs()))
    }

    #[test]
    fn a_flag_wins_over_a_variable_over_the_configuration() {
        let (no_flags, no_env, no_config) =
            (flags(false, None), (None, None), configured(None, None));
        let of = |flags: &SyncArgs, env, config: &GlobalServerConfig| {
            resolved(flags, env, config).unwrap()
        };
        assert_eq!(of(&no_flags, no_env, &no_config), None);
        assert_eq!(of(&flags(true, None), no_env, &no_config), Some(45));
        for on in ["1", "true"] {
            assert_eq!(of(&no_flags, (Some(on), None), &no_config), Some(45));
        }
        let config = configured(Some(true), Some(100));
        assert_eq!(of(&no_flags, no_env, &config), Some(100));
        assert_eq!(of(&no_flags, (None, Some("200")), &config), Some(200));
        assert_eq!(
            of(&flags(false, Some("300")), (None, Some("200")), &config),
            Some(300)
        );
        for off in ["0", "false"] {
            assert_eq!(of(&no_flags, (Some(off), None), &config), None);
            assert_eq!(
                of(&flags(true, None), (Some(off), None), &config),
                Some(100)
            );
        }
        // A limit alone lets nobody sync.
        assert_eq!(of(&flags(false, Some("300")), no_env, &no_config), None);
    }

    #[test]
    fn a_value_that_is_not_clear_stops_the_start() {
        let refused = |flags: &SyncArgs, env, config: &GlobalServerConfig, source: &str| {
            let said = resolved(flags, env, config).expect_err(source).to_string();
            assert!(said.contains(source), "{said}");
        };
        let none = configured(None, None);
        for value in ["", " ", "yes", "TRUE", "on"] {
            // Even where a flag replaces it.
            for flags in [flags(false, None), flags(true, None)] {
                refused(&flags, (Some(value), None), &none, "RDM_SERVER_ALLOW_SYNC");
            }
        }
        for value in ["", "0", "3601", "-1", "1.5", "45s"] {
            let env = (None, Some(value));
            refused(
                &flags(true, Some("9")),
                env,
                &none,
                "RDM_SERVER_SYNC_TIMEOUT",
            );
            refused(
                &flags(true, Some(value)),
                (None, None),
                &none,
                "--sync-timeout",
            );
        }
        for secs in [0, 3601] {
            let config = configured(Some(true), Some(secs));
            refused(
                &flags(false, None),
                (None, None),
                &config,
                "server.sync_timeout",
            );
        }
    }

    #[test]
    fn an_open_server_that_syncs_says_so() {
        assert_eq!(
            access_notice(&AccessPolicy::Open(AccessLevel::Sync)),
            "rdm serve: every request may read, write, commit and sync"
        );
        assert!(sync_notice(Duration::from_secs(45)).contains("at most 45 s"));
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
