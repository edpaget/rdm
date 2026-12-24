use std::path::{Path, PathBuf};
use std::sync::Arc;

use rdm_host::{EdgeCache, ExtensionHost, HistoryIndex};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::session::SessionId;
use rdm_kernel::store::VersionedStore;
use rdm_kernel::store::repo::Unattended;
use rdm_store_fs::FsStore;

use crate::access::AccessPolicy;
use crate::forgery::AllowedHost;
use crate::host::ServerHost;

/// Constructs a fresh [`VersionedStore`] instance rooted at the given path,
/// attributing its writes to the given changeset and reading documents
/// through the given kinds (the server host's, [`AppState::kinds`]).
///
/// Called once per request/lookup by [`AppState::store`]; defaults to
/// [`default_store_factory`], which prefers a real git-backed
/// [`rdm_store_git::GitStore`] when the plan root is a git repository
/// (built with the `git` feature) and falls back to [`FsStore`] otherwise.
/// Tests may override it via [`AppState::with_store_factory`] for
/// deterministic control over which backend serves the `?at=<sha>`
/// historical-read path.
///
/// The changeset argument is what keeps the id the server *advertises*
/// (`X-Rdm-Changeset`, the boot notice, the reconciliation command) and the
/// id its writes are *journaled to* the same id. Passing it down rather than
/// exporting `RDM_SESSION` is deliberate: mutating process-global
/// environment state is `unsafe` on a running server and racy besides.
pub type StoreFactory = Arc<
    dyn Fn(
            &Path,
            Option<&SessionId>,
            &'static KindRegistry,
        ) -> Box<dyn VersionedStore + Send + Sync>
        + Send
        + Sync,
>;

/// Shared application state for the rdm server.
#[derive(Clone)]
pub struct AppState {
    /// Root path of the plan repository.
    pub plan_root: PathBuf,
    /// Constructs the [`VersionedStore`] backend used by [`AppState::store`].
    ///
    /// Defaults to [`default_store_factory`]: a real git-backed
    /// [`rdm_store_git::GitStore`] when the plan root is a git repository
    /// (built with the `git` feature), falling back to [`FsStore`]
    /// otherwise. This field is `pub` (rather than crate-private) so that
    /// `AppState { .. , ..Default::default() }` struct-update syntax — used
    /// pervasively by production call sites and test fixtures across crate
    /// boundaries (`rdm-cli`, `rdm-server`'s own `tests/` integration
    /// binaries) — type-checks regardless of module or crate visibility.
    /// Prefer [`AppState::with_store_factory`] over setting this directly
    /// for deterministic test control (e.g. forcing `FsStore` or a
    /// non-default backend); it reads as intent ("inject a store backend")
    /// rather than a raw field assignment.
    pub store_factory: StoreFactory,
    /// What happens to a mutation's writes after they are flushed to disk.
    ///
    /// See [`MutationPolicy`]. The shipped default is
    /// [`MutationPolicy::StagingOnly`].
    pub mutation_policy: MutationPolicy,
    /// The changeset every mutation this process makes is attributed to.
    ///
    /// Resolved once at startup, because a long-lived server is **one
    /// session**: every request shares this id. That is the correct model
    /// (one server = one session), and it is surfaced — at boot, and on every
    /// response as `X-Rdm-Changeset` — so an operator can always name the
    /// changeset to reconcile.
    ///
    /// It is not merely advertised: [`AppState::store`] passes it to the
    /// [`StoreFactory`], so the writes really do journal here.
    pub changeset: Option<String>,
    /// Whether the server is bound to loopback only.
    ///
    /// While it is set, the request-forgery layer refuses (403) a request of
    /// any method whose `Host` header names neither a loopback host
    /// (`localhost`, `127.0.0.1`, `[::1]`) nor one of
    /// [`allowed_hosts`](Self::allowed_hosts), on any port, which defeats
    /// DNS rebinding. Defaults to `true`; `rdm serve` clears it when
    /// `--bind` names a non-loopback address, the operator opting into
    /// network exposure.
    pub loopback_only: bool,
    /// The hostnames a server bound to loopback answers for besides its
    /// loopback ones, for reads and writes, on any port.
    ///
    /// Empty by default; `rdm serve` fills it from `--allowed-host`. It
    /// lifts the hostname check only: a cross-site form post to an allowed
    /// host is still refused. It has no effect while
    /// [`loopback_only`](Self::loopback_only) is unset.
    pub allowed_hosts: Vec<AllowedHost>,
    /// What each request may do, asked once per request in front of every
    /// route but `/healthz` ([`crate::access`]).
    ///
    /// By default every request that passes the request-forgery check may
    /// read, write and commit; `rdm serve` sets it from its `--access-*`
    /// flags. A policy that [believes a proxy](AccessPolicy::believes_proxy)
    /// refuses every request while [`loopback_only`](Self::loopback_only) is
    /// unset.
    pub access: AccessPolicy,
    /// Whether requests may fetch, pull and push the plan repo's remotes, and
    /// if so for how long a remote is waited for, and the flag that stops
    /// that wait when the server shuts down.
    ///
    /// `None`, the default, refuses every one, whatever
    /// [`access`](Self::access) grants. With it, one takes
    /// [`AccessLevel::Sync`](rdm_host::adapter::AccessLevel::Sync), which
    /// the default access does not give. `rdm serve` sets it from
    /// `--allow-sync`.
    pub sync: Option<Unattended>,
    /// The host every request is served by, and the kinds it registers.
    ///
    /// Given by the embedder — `rdm serve` hands over the CLI's host, every
    /// compiled built-in then the trusted executables. Defaults to
    /// [`ServerHost::kernel_only`].
    pub host: ServerHost,
    /// The edge tables of the plan repo's projects, kept between requests.
    ///
    /// Every clone of the state shares it, so every request of a server
    /// does. Defaults to an empty one.
    pub edge_cache: Arc<EdgeCache>,
    /// The last commit of every document of the plan repo, which
    /// [`Host::last_changes`](rdm_host::Host::last_changes) answers from.
    ///
    /// Every clone of the state shares it. `None`, the default, has a call
    /// answered that there is no index; `rdm serve` sets it with
    /// [`with_history_index`](Self::with_history_index).
    pub history: Option<HistoryIndex>,
}

/// What the server does with a mutation's writes once they are on disk.
///
/// **The operator decision this phase records.** A server mutation must
/// either reach a commit or fail loudly; what it must never do is sit on disk
/// forever, readable by everyone and landed by no one, with nothing said
/// about it. See `docs/scoping-model-decision.md` §
/// "Which Interaction Layers Are Covered".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MutationPolicy {
    /// **The default.** Writes are flushed and journaled to the server's
    /// startup changeset, never committed by the server itself.
    ///
    /// Loud rather than silent, on three surfaces, so a staged mutation can
    /// never pass unremarked: the changeset id and the reconciliation
    /// command are printed at boot ([`AppState::boot_notice`]), printed
    /// again on **every individual mutation** ([`AppState::post_mutate`]),
    /// and returned on every mutating response as `X-Rdm-Staged` alongside
    /// `X-Rdm-Changeset`. Reconcile with:
    ///
    /// ```text
    /// rdm commit --changeset <id>
    /// ```
    #[default]
    StagingOnly,
    /// Opt-in: commit this session's changeset (scoped) after every mutation.
    ///
    /// Chosen with `--autocommit` / `RDM_SERVER_AUTOCOMMIT=1`. Still scoped —
    /// a server commit can no more sweep a CLI session's dirty paths than a
    /// CLI commit can sweep the server's.
    Autocommit,
}

/// The operator's startup decision, resolved from `rdm serve`'s flags and
/// the environment.
///
/// Split out of the command so the precedence rules are testable without
/// spawning a process: the command is then a two-line extractor
/// (`ServerOptions::resolve` → `AppState`), and every edge case below is
/// covered by unit tests rather than by hoping.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerOptions {
    /// What happens to a mutation's writes once they are flushed to disk.
    pub mutation_policy: MutationPolicy,
    /// An explicitly-named changeset id, or `None` to resolve the ordinary
    /// rung chain against the plan repo at startup.
    pub changeset: Option<String>,
}

impl ServerOptions {
    /// Resolves the startup options from the `--autocommit` and
    /// `--changeset` flags and an env lookup.
    ///
    /// Precedence, highest first:
    ///
    /// - autocommit: the `--autocommit` flag, else `RDM_SERVER_AUTOCOMMIT`
    ///   set to `1` or `true`. Any other value (or an unset variable) keeps
    ///   the [`MutationPolicy::StagingOnly`] default — this is an opt-in,
    ///   so an unparseable value never silently opts in.
    /// - changeset: `--changeset <id>`, else `RDM_SESSION`.
    ///
    /// A blank id from either source resolves to `None` — fall back to the
    /// rung chain rather than name a changeset `""`, which no `rdm commit
    /// --changeset` could ever address.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_server::state::{MutationPolicy, ServerOptions};
    ///
    /// let options = ServerOptions::resolve(false, None, |key| {
    ///     (key == "RDM_SESSION").then(|| "cs-1".to_string())
    /// });
    /// assert_eq!(options.mutation_policy, MutationPolicy::StagingOnly);
    /// assert_eq!(options.changeset.as_deref(), Some("cs-1"));
    /// ```
    #[must_use]
    pub fn resolve<F>(autocommit: bool, changeset: Option<String>, env: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let autocommit =
            autocommit || matches!(env("RDM_SERVER_AUTOCOMMIT").as_deref(), Some("1" | "true"));
        let changeset = changeset
            .or_else(|| env("RDM_SESSION"))
            .filter(|s| !s.trim().is_empty());
        Self {
            mutation_policy: if autocommit {
                MutationPolicy::Autocommit
            } else {
                MutationPolicy::StagingOnly
            },
            changeset,
        }
    }
}

/// Constructs the server's default [`VersionedStore`] backend for `root`.
///
/// Tries a real, git-backed [`rdm_store_git::GitStore`] first (the normal
/// case, since every rdm plan repo is git-managed) so `?at=<sha>` and
/// review-anchor drift resolution see real committed history. Falls back
/// to the non-versioned [`FsStore`] — whose [`VersionedStore`] impl always
/// reports [`rdm_core::error::Error::HistoryUnavailable`] — when `root` is
/// not (yet) a git repository, or when built without the `git` feature. Any
/// `GitStore::new` failure (not just "not a git repo") deliberately falls
/// back silently — the server is a best-effort viewer and treats missing
/// history as a degraded capability, not a fatal error.
fn default_store_factory(
    root: &Path,
    changeset: Option<&SessionId>,
    kinds: &'static KindRegistry,
) -> Box<dyn VersionedStore + Send + Sync> {
    #[cfg(feature = "git")]
    {
        if let Ok(store) = rdm_store_git::GitStore::new(root).map(|s| s.with_kinds(kinds)) {
            return match changeset {
                Some(id) => Box::new(store.with_session_id(id.clone())),
                None => Box::new(store),
            };
        }
    }
    let _ = changeset;
    Box::new(FsStore::new(root).with_kinds(kinds))
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("plan_root", &self.plan_root)
            .finish_non_exhaustive()
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            plan_root: PathBuf::new(),
            store_factory: Arc::new(default_store_factory),
            mutation_policy: MutationPolicy::default(),
            changeset: None,
            loopback_only: true,
            allowed_hosts: Vec::new(),
            access: AccessPolicy::default(),
            sync: None,
            host: ServerHost::kernel_only(),
            edge_cache: Arc::default(),
            history: None,
        }
    }
}

impl AppState {
    /// Opens the configured [`VersionedStore`] backend at the plan root.
    ///
    /// Defaults to [`default_store_factory`]: a real git-backed store when
    /// the plan root is a git repository (with the `git` feature enabled),
    /// falling back to [`FsStore`] (no history) otherwise. Overridden by
    /// [`AppState::with_store_factory`] for deterministic test control
    /// (e.g. forcing a specific backend) rather than as the only way to
    /// get real history.
    ///
    /// Its plan repo is unattended when requests may [`sync`](Self::sync):
    /// nobody is there to answer a prompt or to resolve a conflict.
    pub fn store(&self) -> Box<dyn VersionedStore + Send + Sync> {
        let mut store =
            (self.store_factory)(&self.plan_root, self.session_id().as_ref(), self.kinds());
        if let Some(sync) = &self.sync
            && let Some(repo) = store.plan_repo()
        {
            repo.set_unattended(sync.clone());
        }
        store
    }

    /// A fresh host for one request: [`ServerHost::host`].
    #[must_use]
    pub fn host(&self) -> ExtensionHost<'static> {
        self.host.host()
    }

    /// The kinds of document the server reads: [`ServerHost::kinds`].
    #[must_use]
    pub fn kinds(&self) -> &'static KindRegistry {
        self.host.kinds()
    }

    /// Serves every request with `host`, and an [`edge_cache`](Self::edge_cache)
    /// of its own.
    #[must_use]
    pub fn with_host(mut self, host: ServerHost) -> Self {
        self.host = host;
        self.edge_cache = Arc::default();
        self
    }

    /// This server's advertised changeset id, parsed.
    ///
    /// `None` when nothing was resolved, or when the configured id is not a
    /// legal changeset name — in which case the store falls back to the rung
    /// chain rather than journaling to a name no `rdm commit --changeset`
    /// could address.
    #[must_use]
    pub fn session_id(&self) -> Option<SessionId> {
        self.changeset.as_deref().and_then(SessionId::new)
    }

    /// Overrides the store backend used by [`AppState::store`].
    ///
    /// Used by integration tests to back the server with a real
    /// git-backed [`rdm_store_git::GitStore`] so the `?at=<sha>`
    /// historical-read path can be exercised end-to-end.
    #[must_use]
    pub fn with_store_factory(mut self, factory: StoreFactory) -> Self {
        self.store_factory = factory;
        self
    }

    /// Resolves this server's changeset id and returns `self`.
    ///
    /// Prefers an explicit id (`--changeset` / `RDM_SESSION`); otherwise
    /// resolves the ordinary rung chain against the plan repo, so the id
    /// matches what a `rdm` CLI run inside the same process tree would use.
    #[must_use]
    pub fn with_resolved_changeset(mut self, explicit: Option<String>) -> Self {
        self.changeset = explicit.or_else(|| self.resolve_changeset());
        self
    }

    /// Keeps an index of the plan repo's [`history`](Self::history), and
    /// begins to read it on a thread of its own: no request waits for that.
    ///
    /// Changes nothing when the plan root is no git repository, or without
    /// the `git` feature.
    #[must_use]
    pub fn with_history_index(self) -> Self {
        #[cfg(feature = "git")]
        if let Ok(log) = rdm_store_git::GitCommitLog::open(&self.plan_root) {
            let index = HistoryIndex::new(Arc::new(log));
            index.start();
            return AppState {
                history: Some(index),
                ..self
            };
        }
        self
    }

    #[cfg(feature = "git")]
    fn resolve_changeset(&self) -> Option<String> {
        let store = rdm_store_git::GitStore::new(&self.plan_root)
            .map(|s| s.with_kinds(self.kinds()))
            .ok()?;
        store.session().map(|s| s.id.to_string())
    }

    #[cfg(not(feature = "git"))]
    fn resolve_changeset(&self) -> Option<String> {
        None
    }

    /// The changeset id this server attributes its mutations to, for display.
    ///
    /// Falls back to `<unresolved>` so a notice never renders an empty id.
    #[must_use]
    pub fn changeset_label(&self) -> &str {
        self.changeset.as_deref().unwrap_or("<unresolved>")
    }

    /// The exact command that lands what this server has staged.
    ///
    /// One source for the boot notice, the per-mutation notice, and the
    /// `X-Rdm-Staged` response header, so an operator is never told three
    /// slightly different things.
    #[must_use]
    pub fn reconcile_command(&self) -> String {
        format!("rdm commit --changeset {}", self.changeset_label())
    }

    /// The one-line notice a `StagingOnly` server prints at boot.
    ///
    /// Returns `None` under [`MutationPolicy::Autocommit`], where nothing is
    /// left pending.
    #[must_use]
    pub fn boot_notice(&self) -> Option<String> {
        if self.mutation_policy == MutationPolicy::Autocommit {
            return None;
        }
        Some(format!(
            "WARN: mutations are staged, not committed. They are attributed to \
             changeset '{}' and are surfaced on every mutating response as \
             X-Rdm-Changeset / X-Rdm-Staged. Reconcile with: {}",
            self.changeset_label(),
            self.reconcile_command()
        ))
    }

    /// The notice a `StagingOnly` server emits for **each** mutation, and the
    /// value of the `X-Rdm-Staged` response header.
    ///
    /// Boot-time-only reporting is not enough: a server that has been up for
    /// a week has scrolled its boot line away, and the acceptance criterion
    /// this policy answers to is that a server mutation either reaches a
    /// commit *or fails loudly* — per mutation, not per process. Returns
    /// `None` under [`MutationPolicy::Autocommit`], where the mutation does
    /// reach a commit.
    #[must_use]
    pub fn staged_notice(&self) -> Option<String> {
        if self.mutation_policy == MutationPolicy::Autocommit {
            return None;
        }
        // Deliberately plain ASCII: this exact string is also an HTTP header
        // value (`X-Rdm-Staged`), and a header value a client cannot read
        // back as a `str` reports nothing at all.
        Some(format!(
            "WARN: mutation staged, NOT committed. Changeset '{}'. Reconcile with: {}",
            self.changeset_label(),
            self.reconcile_command()
        ))
    }

    /// **The one post-mutate helper every handler calls.**
    ///
    /// Deliberately the *only* place in `rdm-server` that can reach a commit
    /// primitive: the 22 `ops::mutate` sites call this, never
    /// `commit_changeset`/`commit_whole_tree` directly, so the commit-call-site
    /// gate stays satisfied and the policy lives in exactly one place.
    ///
    /// Call it **after** `ops::mutate` returns, never inside the closure: the
    /// store holds staged writes in memory until `ops::mutate`'s own
    /// `Store::commit` flushes them, so a commit attempted from inside the
    /// closure would see neither the write nor its journal entry. Call it
    /// **unconditionally** for a mutation, never behind a condition that
    /// governs some *other* part of the request.
    ///
    /// Under [`MutationPolicy::StagingOnly`] this commits nothing — the write
    /// is already flushed and journaled — but it is not silent: it emits
    /// [`AppState::staged_notice`] for *this* mutation, and the router
    /// returns the same text as `X-Rdm-Staged`. Under
    /// [`MutationPolicy::Autocommit`] it lands this session's changeset,
    /// scoped.
    ///
    /// Never fails a request: a commit failure warns on stderr. The write is
    /// on disk and attributed either way, so the mutation is not lost.
    pub fn post_mutate(&self) {
        for notice in self.post_mutate_notices() {
            eprintln!("{notice}");
        }
    }

    /// What [`AppState::post_mutate`] performs and would print, as text.
    ///
    /// [`AppState::post_mutate`] is the printing shell over this: the commit
    /// (under [`MutationPolicy::Autocommit`]) happens here, and the returned
    /// lines are exactly what it writes to stderr, in order. Split out because
    /// stderr from an in-process handler is not capturable from a test, and
    /// the loud-failure branches — "landed nothing", a partially-vanished
    /// changeset, a failed commit — are the whole substance of the "a server
    /// mutation reaches a commit or fails loudly" acceptance criterion. A
    /// branch nothing can assert on is a branch free to regress into silence.
    ///
    /// An empty vector means there was nothing to say: a clean autocommit.
    #[must_use]
    pub fn post_mutate_notices(&self) -> Vec<String> {
        if self.mutation_policy != MutationPolicy::Autocommit {
            return self.staged_notice().into_iter().collect();
        }
        self.autocommit_notices()
    }

    /// Commits this session's changeset and reports what happened.
    #[cfg(feature = "git")]
    fn autocommit_notices(&self) -> Vec<String> {
        match rdm_store_git::GitStore::new(&self.plan_root).map(|s| s.with_kinds(self.kinds())) {
            Ok(store) => {
                // Commit the changeset this server resolved at startup and
                // advertises on every response — not whatever the ambient
                // process environment happens to resolve to now. Under
                // `--changeset <id>` those differ, and committing the
                // wrong one would land nothing while reporting success.
                let id = self
                    .changeset
                    .as_deref()
                    .and_then(rdm_kernel::session::SessionId::new);
                match store.commit_changeset_id(id.as_ref(), None, &[]) {
                    // Another request's commit landed this one's write
                    // along with its own.
                    Ok(commit)
                        if commit.sha.is_none()
                            && commit.skipped_missing.is_empty()
                            && commit.report.unattributed.is_empty() =>
                    {
                        Vec::new()
                    }
                    // A changeset that landed nothing is the "fails
                    // loudly" half of the acceptance criterion: the write
                    // is on disk, attributed to nobody the commit could
                    // see, and would otherwise vanish without a word.
                    Ok(commit) if commit.sha.is_none() => {
                        let mut notices = vec![format!(
                            "ERROR: autocommit landed nothing — changeset '{}' claims no \
                             paths. The write is on disk; land it with {}",
                            self.changeset_label(),
                            self.reconcile_command()
                        )];
                        // Landing nothing *because* the files vanished is a
                        // different situation from landing nothing because the
                        // changeset was empty, and only this note distinguishes
                        // them.
                        notices.extend(self.skipped_notice(&commit));
                        notices
                    }
                    // A commit that landed *and* skipped is a partial
                    // success, and the silent half is the dangerous one:
                    // the skipped path is still claimed by the changeset
                    // (truncation covers only what landed) while the file
                    // backing it is gone. Reporting only on total failure
                    // would let that pass as a clean autocommit.
                    Ok(commit) => self.skipped_notice(&commit).into_iter().collect(),
                    Err(e) => vec![self.failed_notice(&e)],
                }
            }
            Err(e) => vec![format!(
                "ERROR: autocommit could not open the plan repo: {e}. The write is on \
                 disk and journaled — land it with {}",
                self.reconcile_command()
            )],
        }
    }

    /// Without the `git` feature there is no commit primitive to reach, so an
    /// autocommit policy has nothing to do and nothing to report.
    #[cfg(not(feature = "git"))]
    fn autocommit_notices(&self) -> Vec<String> {
        Vec::new()
    }

    /// The ERROR for an autocommit that `err` stopped after its write landed.
    ///
    /// A busy plan repo is worded here: the error's own text says to try
    /// again what was refused, which an operator could take for the write,
    /// and a write that appends would then be applied twice.
    #[cfg(feature = "git")]
    fn failed_notice(&self, err: &rdm_kernel::Error) -> String {
        if let rdm_kernel::Error::PlanRepoBusy { waited_secs } = err {
            return format!(
                "ERROR: autocommit refused: another rdm process has held the plan repo for \
                 {waited_secs} s, so nothing was committed. But the write is on disk and \
                 journaled: do not send it again — land it with {}",
                self.reconcile_command()
            );
        }
        format!(
            "ERROR: autocommit failed: {err}. The write is on disk and \
             journaled — land it with {}",
            self.reconcile_command()
        )
    }

    /// The WARN naming journaled paths whose files vanished before the commit.
    #[cfg(feature = "git")]
    fn skipped_notice(&self, commit: &rdm_store_git::ScopedCommit) -> Option<String> {
        commit.skipped_summary().map(|note| {
            format!(
                "WARN: autocommit {note}. Land them with {} once restored",
                self.reconcile_command()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Resolves options from the `--autocommit` flag, a `--changeset`
    /// value and a fixed environment map.
    fn resolve(autocommit: bool, changeset: Option<&str>, env: &[(&str, &str)]) -> ServerOptions {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        ServerOptions::resolve(autocommit, changeset.map(str::to_string), |key| {
            env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        })
    }

    fn state_with(policy: MutationPolicy, changeset: Option<&str>) -> AppState {
        AppState {
            host: crate::test_ext::host(),
            loopback_only: false,
            mutation_policy: policy,
            changeset: changeset.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn default_policy_is_staging_only() {
        let opts = resolve(false, None, &[]);
        assert_eq!(opts.mutation_policy, MutationPolicy::StagingOnly);
        assert_eq!(opts.changeset, None);
    }

    #[test]
    fn autocommit_flag_opts_in() {
        assert_eq!(
            resolve(true, None, &[]).mutation_policy,
            MutationPolicy::Autocommit
        );
    }

    #[test]
    fn autocommit_env_opts_in_only_for_1_or_true() {
        for value in ["1", "true"] {
            assert_eq!(
                resolve(false, None, &[("RDM_SERVER_AUTOCOMMIT", value)]).mutation_policy,
                MutationPolicy::Autocommit,
                "{value} should opt in"
            );
        }
        // An unparseable value must never silently opt in to committing.
        for value in ["0", "false", "yes", "", "TRUE"] {
            assert_eq!(
                resolve(false, None, &[("RDM_SERVER_AUTOCOMMIT", value)]).mutation_policy,
                MutationPolicy::StagingOnly,
                "{value} must not opt in"
            );
        }
    }

    #[test]
    fn changeset_flag_beats_env() {
        let opts = resolve(false, Some("from-flag"), &[("RDM_SESSION", "from-env")]);
        assert_eq!(opts.changeset.as_deref(), Some("from-flag"));
    }

    #[test]
    fn changeset_falls_back_to_rdm_session() {
        let opts = resolve(false, None, &[("RDM_SESSION", "from-env")]);
        assert_eq!(opts.changeset.as_deref(), Some("from-env"));
    }

    #[test]
    fn the_autocommit_flag_wins_over_an_env_that_does_not_opt_in() {
        assert_eq!(
            resolve(true, None, &[("RDM_SERVER_AUTOCOMMIT", "0")]).mutation_policy,
            MutationPolicy::Autocommit
        );
    }

    #[test]
    fn blank_changeset_from_either_source_resolves_to_none() {
        assert_eq!(resolve(false, None, &[("RDM_SESSION", "")]).changeset, None);
        assert_eq!(
            resolve(false, None, &[("RDM_SESSION", "   ")]).changeset,
            None
        );
        assert_eq!(resolve(false, Some("  "), &[]).changeset, None);
    }

    #[test]
    fn boot_notice_warns_and_names_the_reconcile_command_when_staging_only() {
        let notice = state_with(MutationPolicy::StagingOnly, Some("cs-1"))
            .boot_notice()
            .expect("staging-only must warn at boot");
        assert!(notice.starts_with("WARN:"), "{notice}");
        assert!(notice.contains("cs-1"), "{notice}");
        assert!(notice.contains("rdm commit --changeset cs-1"), "{notice}");
    }

    #[test]
    fn boot_notice_is_silent_under_autocommit() {
        assert_eq!(
            state_with(MutationPolicy::Autocommit, Some("cs-1")).boot_notice(),
            None
        );
    }

    #[test]
    fn staged_notice_is_per_mutation_and_silent_under_autocommit() {
        let notice = state_with(MutationPolicy::StagingOnly, Some("cs-1"))
            .staged_notice()
            .expect("staging-only must warn per mutation");
        assert!(notice.contains("NOT committed"), "{notice}");
        assert!(notice.contains("rdm commit --changeset cs-1"), "{notice}");
        assert_eq!(
            state_with(MutationPolicy::Autocommit, Some("cs-1")).staged_notice(),
            None
        );
    }

    /// The write before the commit landed, so sending it again could apply it
    /// twice: the operator is told to commit it, and nothing else.
    #[cfg(feature = "git")]
    #[test]
    fn a_refused_autocommit_does_not_ask_for_the_write_again() {
        let state = state_with(MutationPolicy::Autocommit, Some("cs-1"));
        let notice = state.failed_notice(&rdm_kernel::Error::PlanRepoBusy { waited_secs: 30 });
        assert!(notice.starts_with("ERROR: autocommit"), "{notice}");
        assert!(notice.contains("30 s"), "{notice}");
        assert!(notice.contains("the write is on disk"), "{notice}");
        assert!(notice.contains("do not send it again"), "{notice}");
        assert!(notice.contains("rdm commit --changeset cs-1"), "{notice}");
        let lower = notice.to_lowercase();
        for untrue in ["nothing was written", "re-run", "try it again"] {
            assert!(!lower.contains(untrue), "{notice}");
        }
    }

    #[test]
    fn unresolved_changeset_renders_a_placeholder_not_an_empty_id() {
        let state = state_with(MutationPolicy::StagingOnly, None);
        assert_eq!(state.changeset_label(), "<unresolved>");
        assert!(state.boot_notice().unwrap().contains("<unresolved>"));
    }
}
