use std::io::{self, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use is_terminal::IsTerminal;

use crate::{AppStore, OutputFormat};

#[cfg(feature = "ext-agent-config")]
pub mod agent_config;
pub mod backlinks;
#[cfg(feature = "ext-search")]
pub mod backlog;
pub mod config;
#[cfg(feature = "ext-runs")]
pub mod cost;
#[cfg(feature = "ext-runs")]
pub mod cost_report;
pub mod describe;
pub mod ext;
pub mod generated;
pub mod info;
pub mod init;
pub mod link;
pub mod list;
pub mod migrate;
#[cfg(feature = "ext-models")]
pub mod model;
pub mod next;
pub mod op;
pub mod phase;
#[cfg(feature = "ext-plans")]
pub mod plan;
pub mod project;
pub mod promote;
pub mod roadmap;
#[cfg(feature = "ext-runs")]
pub mod run;
#[cfg(feature = "ext-search")]
pub mod search;
pub mod session;
pub mod tag;
pub mod task;
pub mod tree;

#[cfg(feature = "git")]
pub mod bootstrap;
#[cfg(feature = "git")]
pub mod commit;
#[cfg(feature = "git")]
pub mod conflicts;
#[cfg(feature = "git")]
pub mod discard;
#[cfg(feature = "git")]
pub mod hook;
#[cfg(feature = "git")]
pub mod remote;
#[cfg(feature = "git")]
pub(crate) mod report_json;
#[cfg(feature = "git")]
pub mod resolve;
#[cfg(all(feature = "git", feature = "ext-reviews"))]
pub mod review;
#[cfg(feature = "git")]
pub mod status;
/// `rdm verify resolve` / `rdm verify run` — the CLI surface over the
/// `dispatch.verify` key, resolved for the command's project.
#[cfg(feature = "git")]
pub mod verify;
#[cfg(feature = "ext-worktrees")]
pub mod worktree;

#[cfg(feature = "server")]
pub mod serve;

/// The environment variable Claude Code sets to the running session's uuid.
///
/// Read raw by `rdm cost` (its default session) and `rdm run record` (the
/// session a run is recorded against); neither hashes it or consults any
/// other harness variable.
#[cfg(feature = "ext-runs")]
pub const CLAUDE_SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";

/// Opens a store for an existing plan repo.
pub fn make_store(root: &Path) -> Result<AppStore> {
    #[cfg(feature = "git")]
    {
        rdm_store_git::GitStore::new(root)
            .map(|s| s.with_kinds(rdm_core::builtin_kinds::builtin()))
            .context("failed to open git repository")
    }
    #[cfg(not(feature = "git"))]
    {
        Ok(rdm_store_fs::FsStore::new(root).with_kinds(rdm_core::builtin_kinds::builtin()))
    }
}

/// Creates a store for initializing a new plan repo.
pub fn make_init_store(root: &Path) -> Result<AppStore> {
    #[cfg(feature = "git")]
    {
        rdm_store_git::GitStore::init(root)
            .map(|s| s.with_kinds(rdm_core::builtin_kinds::builtin()))
            .context("failed to initialize git repository")
    }
    #[cfg(not(feature = "git"))]
    {
        Ok(rdm_store_fs::FsStore::new(root).with_kinds(rdm_core::builtin_kinds::builtin()))
    }
}

/// Resolve body content from `--body` flag, piped stdin, or interactive editor.
///
/// `--body` is authoritative: when `body_flag` is `Some`, stdin is not read
/// at all. This avoids fragile interactions with background and other
/// non-interactive runners that may leave bytes on stdin even when the
/// caller intended to pass the body inline.
pub fn resolve_body(body_flag: Option<String>, no_edit: bool) -> Result<Option<String>> {
    if let Some(b) = body_flag {
        return Ok(Some(b));
    }

    let is_tty = io::stdin().is_terminal();
    let stdin_body = if !is_tty {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        let trimmed = buf.trim_end_matches('\n');
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    } else {
        None
    };

    match stdin_body {
        Some(s) => Ok(Some(s)),
        None => {
            if no_edit || !is_tty {
                Ok(None)
            } else {
                open_editor()
            }
        }
    }
}

/// Resolve body content for a `review start`/`comment`/`submit` invocation.
///
/// Unlike [`resolve_body`] (used by the `create`-family commands, where a
/// piped-heredoc body is documented ergonomics), this helper **never reads
/// stdin**. That's the fix: `resolve_body` unconditionally blocked on
/// `io::stdin().read_to_string(...)` whenever stdin was not a TTY, *before*
/// `no_edit` was even consulted — under an agent's Bash tool stdin is a
/// non-TTY pipe that is never closed, so the read never returned, and
/// `--no-edit` could not save you because the hang happened first.
///
/// `--body` remains authoritative. Otherwise, on a genuine TTY with
/// `--no-edit` absent, the interactive `$EDITOR`/`$VISUAL` flow still runs —
/// that path never blocked (it's real human input at a real terminal) and
/// dropping it would be an unrelated UX regression. In every other case
/// (non-TTY, or `--no-edit` passed) this returns `None` rather than reading
/// anything from stdin.
///
/// This also doesn't reuse `BodyUpdate`'s Keep/Set/Clear shape (the fix for
/// the same class of bug in `task`/`phase`/`roadmap update`): `start`,
/// `comment`, and `submit` have no existing value to "keep", so that type
/// doesn't fit here.
#[cfg(all(feature = "git", feature = "ext-reviews"))]
pub fn resolve_review_body(body_flag: Option<String>, no_edit: bool) -> Result<Option<String>> {
    if let Some(b) = body_flag {
        return Ok(Some(b));
    }

    if !no_edit && io::stdin().is_terminal() {
        open_editor()
    } else {
        Ok(None)
    }
}

/// Map a [`rdm_core::error::Error::BodyClobberRefused`] into an actionable
/// CLI error message that points at `--clear-body`.
pub fn map_body_clobber(err: anyhow::Error) -> anyhow::Error {
    let refused = matches!(
        err.downcast_ref::<rdm_core::error::Error>(),
        Some(rdm_core::error::Error::BodyClobberRefused)
    );
    // `plan update`'s refusal arrives wrapped by the plans extension.
    #[cfg(feature = "ext-plans")]
    let refused = refused
        || matches!(
            err.downcast_ref::<rdm_ext_plans::Error>(),
            Some(rdm_ext_plans::Error::Core(
                rdm_core::error::Error::BodyClobberRefused
            ))
        );
    if refused {
        return anyhow::anyhow!(
            "refusing to clear an existing body; pass `--clear-body` to confirm or `--body <text>` to replace it"
        );
    }
    err
}

/// Launch `$VISUAL` / `$EDITOR` / `vi` to interactively edit body content.
/// Returns `None` if the user saves an empty file.
pub fn open_editor() -> Result<Option<String>> {
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".to_string());

    let mut tmp = tempfile::Builder::new()
        .suffix(".md")
        .tempfile()
        .context("failed to create temp file for editor")?;

    writeln!(
        tmp,
        "<!-- Enter body content below. This comment will be removed. -->"
    )?;
    tmp.flush()?;

    let path = tmp.path().to_owned();

    let status = std::process::Command::new(&editor)
        .arg(&path)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .status()
        .with_context(|| format!("failed to launch editor '{editor}'"))?;

    if !status.success() {
        bail!("editor exited with non-zero status");
    }

    let content = std::fs::read_to_string(&path).context("failed to read editor temp file")?;

    let body: String = content
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !(trimmed.starts_with("<!--") && trimmed.ends_with("-->"))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let body = body.trim().to_string();

    if body.is_empty() {
        Ok(None)
    } else {
        Ok(Some(body))
    }
}

pub fn reject_non_human(format: OutputFormat, command_name: &str) -> Result<()> {
    if format != OutputFormat::Human {
        bail!(
            "--format {format} is not supported for '{command_name}'; use --format human or omit --format"
        );
    }
    Ok(())
}

/// The worktree side of a `phase update`/`task update` status write of
/// `item`, over the workspace `owner` discovered: the explicit source
/// binding's identity, the validated `--start-commit`, and — when `observe`
/// — the `reviewed` gate's observation of the item's worktree, through
/// `rdm_ext_worktrees::status::worktree_status`.
///
/// A build without the `ext-worktrees` feature refuses a binding or a start
/// commit (nothing is there to read the checkout), and observes nothing:
/// the gate then evaluates without an observation, as it does for any call
/// with no checkout attached.
///
/// # Errors
///
/// The worktree side's refusal with its own message, or its core error.
#[allow(clippy::too_many_arguments)]
pub(crate) fn worktree_status(
    store: &AppStore,
    project: &str,
    owner: &crate::workspace::WorkspaceOwner,
    item: &rdm_core::item_ref::ItemRef,
    binding: &rdm_core::ops::status_write::SourceBinding,
    default_branch: &str,
    start_commit: Option<String>,
    observe: bool,
) -> Result<rdm_core::ops::status_write::WorktreeStatus> {
    #[cfg(feature = "ext-worktrees")]
    {
        let request = rdm_ext_worktrees::status::StatusRequest {
            item: item.clone(),
            source: binding.clone(),
            default_branch: default_branch.to_string(),
            started_head: rdm_core::ops::status_write::recorded_started_head(store, project, item),
            start_commit,
            observe,
        };
        rdm_ext_worktrees::status::worktree_status(&owner.worktree_ports(), &request).map_err(
            |err| match err {
                rdm_ext_worktrees::Error::Refused(message) => anyhow::anyhow!("{message}"),
                other => anyhow::Error::new(other),
            },
        )
    }
    #[cfg(not(feature = "ext-worktrees"))]
    {
        let _ = (store, project, owner, item, default_branch, observe);
        if binding.is_explicit() {
            bail!("explicit source binding requires the worktrees extension");
        }
        if start_commit.is_some() {
            bail!("--start-commit requires the worktrees extension");
        }
        Ok(rdm_core::ops::status_write::WorktreeStatus::default())
    }
}

/// Prepares a `phase update`/`task update` status write from the invoking
/// checkout and the `worktree` side's answer, through
/// [`rdm_core::ops::status_write::prepare_status_write`].
///
/// # Errors
///
/// As `prepare_status_write`: a refusal with its own message, or the core
/// error.
pub(crate) fn prepare_status_write(
    store: &AppStore,
    project: &str,
    owner: &crate::workspace::WorkspaceOwner,
    request: &rdm_core::ops::status_write::StatusWriteRequest<'_>,
    worktree: &rdm_core::ops::status_write::WorktreeStatus,
) -> Result<rdm_core::ops::status_write::PreparedStatusWrite> {
    use rdm_core::ops::status_write::StatusWriteError;
    let env = owner.status_env();
    rdm_core::ops::status_write::prepare_status_write(store, project, request, &env, worktree)
        .map_err(|err| match err {
            StatusWriteError::Core(err) => anyhow::Error::new(err),
            StatusWriteError::Refused(message) => anyhow::anyhow!("{message}"),
        })
}

/// The `gate_override` update a `phase update`/`task update` write of
/// `item` stamps, as the `reviewed` gate decides it.
///
/// `reviewed` says whether the write sets status `reviewed`; `enabled`
/// whether the gate is enabled for `project`; `observed` is the worktree
/// observation [`worktree_status`] took, handed to the gate only when it is
/// enabled and the write lands on `reviewed`. The operator's
/// `--override-gate` reason and its actor reach the gate as an operation
/// would hand them: a `gate.override` entry in a call context of that
/// actor.
///
/// This is the one place the CLI names `rdm_ext_gates`, as
/// [`worktree_status`] is the one place that observes the gate's worktree:
/// a build without the `ext-gates` feature refuses an override (nothing is
/// there to record it) and fails closed on an enabled gate — a path the
/// requirement check already closes, since a repo that enables the gate
/// requires the extension.
///
/// # Errors
///
/// The gate's refusal, as its own error; in a build without `ext-gates`,
/// a refusal of the override or of the enabled gate.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reviewed_gate_update(
    store: &AppStore,
    project: &str,
    item: &rdm_core::item_ref::ItemRef,
    reviewed: bool,
    enabled: bool,
    observed: Option<rdm_core::worktree::WorktreeObservation>,
    override_reason: Option<&str>,
    actor: Option<&str>,
) -> Result<rdm_core::ops::GateOverrideUpdate> {
    #[cfg(feature = "ext-gates")]
    {
        let mut context = rdm_host::CallContext::new(actor.map(str::to_string));
        if let Some(reason) = override_reason {
            context = context.with_entry(
                rdm_ext_gates::GATE_OVERRIDE,
                serde_json::Value::String(reason.to_string()),
            )?;
        }
        let observed = (enabled && reviewed).then_some(observed).flatten();
        let gate = rdm_ext_gates::ReviewedGate::from_context(enabled, observed, &context)?;
        Ok(rdm_ext_gates::decide(
            store, project, item, reviewed, &gate,
        )?)
    }
    #[cfg(not(feature = "ext-gates"))]
    {
        let _ = (store, item, observed, actor);
        if override_reason.is_some() {
            bail!(
                "--override-gate has nothing to bypass: this rdm was built without the gates \
                 extension"
            );
        }
        if reviewed && enabled {
            bail!(
                "the `reviewed` gate is enabled for project `{project}` but this rdm was built \
                 without the gates extension to enforce it — use an rdm built with the `gates` \
                 extension"
            );
        }
        Ok(rdm_core::ops::GateOverrideUpdate::ClearOnLeavingReviewed)
    }
}

/// The source binding `args` asks for.
pub(crate) fn source_binding(
    args: &crate::cli::ReviewSourceArgs,
) -> rdm_core::ops::status_write::SourceBinding {
    rdm_core::ops::status_write::SourceBinding {
        path: args.source.clone(),
        base: args.base.clone(),
        expected_head: args.expected_head.clone(),
        expected_branch: args.expected_branch.clone(),
        no_code: args.no_code,
    }
}

/// Runs a mutating op as a single transaction and prints the staging hint.
///
/// Runs `f`, then flushes the store once, as [`rdm_core::ops::mutate`] does,
/// so the entity write and the single staged flush happen together.
/// `context` labels any failure. `f` may fail with any error type — a core
/// error, or an extension's own — and the failure's chain prints as that
/// error's own.
///
/// The trailing `rdm commit` hint is always printed — staging is the only
/// workflow, and the hint names the caller's *changeset* rather than the
/// working tree because that is what the eventual `rdm commit` will land:
/// this is the first place an agent meets the concept, so it must not imply
/// the whole plan repo is about to be swept up.
pub fn commit_mutation<T, E>(
    store: &mut AppStore,
    context: &str,
    f: impl FnOnce(&mut AppStore) -> std::result::Result<T, E>,
) -> Result<T>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let out = f(store).with_context(|| context.to_string())?;
    rdm_core::store::Store::commit(store)
        .map_err(rdm_core::error::Error::from)
        .with_context(|| context.to_string())?;
    #[cfg(feature = "git")]
    eprintln!("  (staged in this session's changeset — run `rdm commit` to persist)");
    Ok(out)
}

/// Prints a hint about uncommitted changes.
///
/// Called after read-only commands (list, show, search) so the user is aware
/// that the data they see includes uncommitted staged mutations.
///
/// Counts `report.user`. rdm has no generated-path class, so in the
/// whole-tree view that is every dirty path — a stale tracked `INDEX.md` left
/// over from a plan repo that predates the removal of `rdm index` now counts
/// toward the hint like any other uncommitted file, and `rdm status` lists it
/// by name.
#[cfg(feature = "git")]
pub fn maybe_print_uncommitted_hint(store: &AppStore) {
    if let Ok(report) = store.git().git_status_report()
        && !report.user.is_empty()
    {
        eprintln!(
            "\n  ({} uncommitted change(s) — run `rdm status` for details)",
            report.user.len()
        );
    }
}

#[cfg(not(feature = "git"))]
pub fn maybe_print_uncommitted_hint(_store: &AppStore) {}

#[cfg(test)]
mod resolve_body_tests {
    use super::*;

    /// `--body` is authoritative: when it is `Some`, `resolve_body` must
    /// return the content verbatim without touching stdin, regardless of
    /// backticks, em-dashes, or other special characters it contains. This
    /// is not gated behind the `git` feature — `resolve_body` has no git
    /// dependency, so this must hold in every build (including
    /// `--no-default-features`).
    #[test]
    fn resolve_body_returns_special_character_body_verbatim() {
        let special =
            "backtick `code` em-dash — curly “quotes” ellipsis … shell $!\\;|<>*~&& --no-edit";

        let result = resolve_body(Some(special.to_string()), true).unwrap();

        assert_eq!(result, Some(special.to_string()));
    }

    /// A body made up entirely of special characters (no alphanumerics)
    /// should also round-trip verbatim.
    #[test]
    fn resolve_body_returns_only_special_characters_verbatim() {
        let special = "`—“”‘’…$!\\;|<>*~&&";

        let result = resolve_body(Some(special.to_string()), true).unwrap();

        assert_eq!(result, Some(special.to_string()));
    }
}

#[cfg(test)]
mod make_store_tests {
    use super::*;
    use rdm_core::kernel::error::Error;
    use rdm_core::store::{RelPath, Store};

    /// The store `make_store` opens (git-backed by default, `FsStore` under
    /// `--no-default-features`) names a stale task by kind and slug, not by
    /// its raw path — whichever arm this build compiled.
    #[test]
    fn make_store_names_a_stale_task_by_kind_and_slug() {
        let dir = tempfile::TempDir::new().unwrap();
        drop(make_init_store(dir.path()).unwrap());
        let mut store = make_store(dir.path()).unwrap();

        let path = "projects/demo/tasks/fix-bug.md";
        let rel = RelPath::new(path).unwrap();
        let abs = dir.path().join(path);
        std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
        std::fs::write(&abs, "before").unwrap();
        assert_eq!(store.read(&rel).unwrap(), "before");
        store.write(&rel, "mine".to_string()).unwrap();
        std::fs::write(&abs, "theirs").unwrap();

        match store.commit().unwrap_err() {
            Error::StaleWrite { item, .. } => assert_eq!(item, "task/fix-bug"),
            other => panic!("expected StaleWrite, got {other:?}"),
        }
    }
}

#[cfg(all(test, feature = "git"))]
mod resolve_review_body_tests {
    use super::*;

    /// `--body` is authoritative for review write commands too, verbatim
    /// through special characters.
    #[test]
    fn resolve_review_body_returns_special_character_body_verbatim() {
        let special =
            "backtick `code` em-dash — curly “quotes” ellipsis … shell $!\\;|<>*~&& --no-edit";

        let result = resolve_review_body(Some(special.to_string()), true).unwrap();

        assert_eq!(result, Some(special.to_string()));
    }

    /// With `--no-edit` and no `--body`, the result is `None` regardless of
    /// whether the test process's own stdin happens to be a TTY — `no_edit`
    /// short-circuits before the TTY check.
    #[test]
    fn resolve_review_body_no_edit_without_body_is_none() {
        let result = resolve_review_body(None, true).unwrap();

        assert_eq!(result, None);
    }
}

/// Resolves and validates a `--applied-commit <sha>` value for `review
/// update --comment <n>`, before it is threaded into
/// [`rdm_ext_reviews::ops::UpdateComment`].
///
/// Unlike `--start-commit` (which requires a full 40-hex SHA already
/// resolved by the caller), `sha` may be an abbreviated SHA, `HEAD`, a
/// branch, or a tag — [`rdm_core::source::SourceRepo::rev_parse`] resolves
/// it, and the **resolved full SHA** is returned, not the operator's literal
/// input. This is a deliberate departure from `--start-commit`'s stricter
/// contract: `applied_commit` is provenance documentation resolved fresh at
/// write time, not a stored identity used for range comparisons, so letting
/// git do the expansion is strictly safer than requiring pre-expansion by
/// hand (the concrete bug this exists to close was exactly that: a
/// hand-expanded short SHA, typed wrong).
///
/// Two repositories are candidates, tried in order: the one the review's
/// target kind implies first — the project's configured **source repo** (via
/// [`crate::source_repo::discover_source_repo`], the same discovery
/// `review show`/`review source` already use) for
/// [`rdm_core::model::ReviewTarget::Change`], the **plan repo** rooted at
/// `root` for every other kind (`roadmap`, `phase`, `task`, `plan`) — then
/// the other one. A fix does not always land in the repository the review
/// targets: a code-review finding about an acceptance criterion is fixed by a
/// plan-repo commit, and a plan-review finding is often fixed by a source
/// commit. The repository the commit resolved in is returned with it, so the
/// comment records where its fix lives. A SHA present in both resolves in the
/// first.
///
/// A candidate that cannot be discovered, or is not a git checkout, is not
/// fatal on its own: the other one is still tried, so a plan review in a
/// project with no source repo still accepts a plan-repo SHA.
///
/// Only a commit-shaped `sha` (a hex SHA or SHA prefix) is looked for in the
/// second repository. A name such as `HEAD` or a branch means a different
/// commit in each repository, so it resolves in the first repository or is
/// refused — including when that repository is unavailable, where falling
/// through would record the other repository's unrelated `HEAD` as the fix.
///
/// This is a hard refusal, not a best-effort default: `--applied-commit` is
/// an explicit instruction recording provenance (and, for a source commit,
/// minting a public `rdm:src@<sha>` link), so a SHA that cannot be verified
/// in either repository is refused rather than accepted silently or degraded
/// with a warning.
///
/// The refusal names every place looked, first one first, and tells the
/// causes apart rather than collapsing them into "does not resolve":
/// [`rdm_git::discover_git_dir`] checks a candidate is actually a git
/// checkout *before* `rev_parse` ever runs, since
/// [`SourceRepo::rev_parse`](rdm_core::source::SourceRepo::rev_parse) maps
/// every non-zero git exit — including "not a git repository" and an
/// ambiguous abbreviated SHA — to the same `Ok(None)`, and reporting that as
/// "no such commit" would send an operator with a correct SHA to go recheck
/// it instead of fixing the repository.
///
/// # Errors
///
/// Returns an error when `sha` resolves in no repository looked in. The
/// message names each one by role and path and says what happened there: the
/// SHA did not resolve (with a hint that an abbreviated SHA may be
/// ambiguous), the path is not a git checkout, or — when a repository could
/// not be discovered at all — that discovery failure's own actionable text.
#[cfg(all(feature = "git", feature = "ext-reviews"))]
pub fn resolve_applied_commit(
    store: &AppStore,
    project: &str,
    root: &Path,
    target: &rdm_core::model::ReviewTarget,
    sha: &str,
) -> Result<(String, rdm_core::model::CommitRepo)> {
    use rdm_core::source::SourceRepo;
    use rdm_ext_reviews::ops::AppliedCommitCandidate;

    let plan_repo = rdm_git::GitSourceRepo::new(root);
    let plan_resolve =
        |rev: &str| -> rdm_core::error::Result<Option<String>> { Ok(plan_repo.rev_parse(rev)?) };
    let plan = if rdm_git::discover_git_dir(root).is_ok() {
        AppliedCommitCandidate::Checkout {
            path: root.display().to_string(),
            resolve: &plan_resolve,
        }
    } else {
        AppliedCommitCandidate::NotAGitCheckout(root.display().to_string())
    };
    let source_repo = crate::source_repo::discover_source_repo(store, project);
    let source_resolve = |rev: &str| -> rdm_core::error::Result<Option<String>> {
        match &source_repo {
            Ok(repo) => Ok(repo.rev_parse(rev)?),
            Err(_) => Ok(None),
        }
    };
    let source = match &source_repo {
        Ok(repo) if rdm_git::discover_git_dir(repo.root()).is_ok() => {
            AppliedCommitCandidate::Checkout {
                path: repo.root().display().to_string(),
                resolve: &source_resolve,
            }
        }
        Ok(repo) => AppliedCommitCandidate::NotAGitCheckout(repo.root().display().to_string()),
        Err(e) => AppliedCommitCandidate::Unavailable(format!("{e:#}")),
    };
    match rdm_ext_reviews::ops::resolve_applied_commit(target, sha, plan, source)
        .map_err(|e| anyhow::anyhow!("{e}"))?
    {
        Ok(found) => Ok(found),
        Err(refusal) => bail!("{refusal}"),
    }
}

// No `#[cfg(not(feature = "git"))]` counterpart: unlike `--start-commit`
// (validated by call sites in `phase.rs`/`task.rs` that exist in every
// build), `--applied-commit` is only reachable through the `review update`
// subcommand, which is itself gated on `git` and `ext-reviews` in its
// entirety (see `Command::Review` in `cli.rs`) — there is no other call
// site for a stub to serve.

/// review 2026-09-23-1257-1982, finding
/// `tests-start-commit-explicit-source-branch-untested`: the two CLI
/// integration tests that pass `--source` together with `--start-commit`
/// both point it at the item's own registered worktree — the only path the
/// full `phase update`/`task update` `--source` binding (`explicit_source` /
/// `resolve_source_args`) ever accepts, since it independently requires the
/// path to match a registered checkout. That leaves `resolve_start_commit`'s
/// own `source_path.is_some()` branch — "validate against that path's repo
/// instead of the registry lookup" — proven only by a fixture that cannot
/// tell it apart from the registry lookup it's supposed to override.
///
/// `rdm_ext_worktrees::status::validate_start_commit` itself has no
/// such constraint: when `source_path` is `Some`, it never touches the
/// registry (`item` goes unused on that branch), so it can be exercised
/// directly, as a plain function call over the CLI's environment,
/// against two independent repositories that share no objects at all —
/// something no `phase update`/`task update` invocation can construct.
#[cfg(all(test, feature = "ext-worktrees"))]
mod resolve_start_commit_explicit_source_tests {
    use std::path::Path;
    use std::process::Command;
    use tempfile::TempDir;

    /// A `git` command in `dir`, isolated from the developer's real
    /// global/system config and with a fixed author/committer identity, so a
    /// bare `git commit` succeeds unattended. Mirrors
    /// `rdm-cli/tests/git_test_support.rs`'s helper — that copy lives under
    /// `tests/`, a separate compilation unit this `src/`-rooted unit test
    /// cannot import.
    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@test.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@test.com")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed: {out:?}");
    }

    fn rev_parse_head(dir: &Path) -> String {
        let out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Two independent repositories (separate `git init`, no shared
    /// history), each with one commit unique to it.
    fn two_independent_repos() -> (TempDir, String, TempDir, String) {
        let a = TempDir::new().unwrap();
        git(a.path(), &["init", "-b", "main"]);
        std::fs::write(a.path().join("a.txt"), "a\n").unwrap();
        git(a.path(), &["add", "."]);
        git(a.path(), &["commit", "-m", "only in a"]);
        let sha_a = rev_parse_head(a.path());

        let b = TempDir::new().unwrap();
        git(b.path(), &["init", "-b", "main"]);
        std::fs::write(b.path().join("b.txt"), "b\n").unwrap();
        git(b.path(), &["add", "."]);
        git(b.path(), &["commit", "-m", "only in b"]);
        let sha_b = rev_parse_head(b.path());

        (a, sha_a, b, sha_b)
    }

    /// `item` is irrelevant on the `source_path.is_some()` branch; any dummy
    /// value proves the point, since the branch never reads it.
    fn dummy_item() -> rdm_core::item_ref::ItemRef {
        rdm_core::item_ref::ItemRef::Task {
            slug: "unused".to_string(),
        }
    }

    /// `--start-commit` validated over the CLI's environment with no
    /// workspace discovered, so only `--source` can supply the checkout.
    fn resolve_start_commit(
        sha: &str,
        source_path: Option<&str>,
    ) -> rdm_ext_worktrees::Result<String> {
        let workspace = crate::workspace::WorkspaceOwner::default();
        rdm_ext_worktrees::status::validate_start_commit(
            &dummy_item(),
            source_path,
            &workspace.worktree_ports(),
            sha,
        )
    }

    #[test]
    fn explicit_source_succeeds_for_a_sha_that_exists_only_in_that_checkout() {
        let (repo_a, sha_a, _repo_b, sha_b) = two_independent_repos();

        // A SHA that exists only in `repo_a` succeeds when `--source` points
        // at `repo_a` — proving resolution used that path's repo, not some
        // other source (a registry that was never consulted, or a shared
        // object database, since none exists here).
        let resolved = resolve_start_commit(&sha_a, Some(repo_a.path().to_str().unwrap())).unwrap();
        assert_eq!(resolved, sha_a);

        // The reciprocal: a SHA that exists only in `repo_b` does NOT exist
        // in `repo_a`, so the same call with that SHA fails.
        let err = resolve_start_commit(&sha_b, Some(repo_a.path().to_str().unwrap())).unwrap_err();
        assert!(
            err.to_string().contains(&sha_b),
            "error must name the rejected SHA: {err}"
        );
    }

    #[test]
    fn explicit_source_refuses_a_sha_only_in_a_different_checkout_naming_the_source_path() {
        let (_repo_a, sha_a, repo_b, _sha_b) = two_independent_repos();

        // `sha_a` exists only in `repo_a`. Validating it against `repo_b`
        // (an entirely different, unrelated repository) must fail, and the
        // error must name the `--source` path that was actually checked —
        // `repo_b`, not `repo_a` and not some registered worktree.
        let err = resolve_start_commit(&sha_a, Some(repo_b.path().to_str().unwrap())).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains(&sha_a) && msg.contains(repo_b.path().to_str().unwrap()),
            "error must name both the rejected SHA and the --source path it was checked against: {msg}"
        );
    }
}

/// One human-readable line of `phase history` / `task history`: short sha,
/// commit date, status, difficulty and the commit summary. `fields` is the
/// `(status, difficulty)` of a parsed revision; an unparseable or removing
/// revision says so instead.
pub(crate) fn history_line<T>(
    entry: &rdm_core::ops::history::HistoryEntry<T>,
    fields: Option<(String, String)>,
) -> String {
    use rdm_core::ops::history::HistoryEntry;
    let rev = entry.revision();
    let short: String = rev.sha.chars().take(8).collect();
    let date = rev.committed_at.format("%Y-%m-%d %H:%M");
    let middle = match (entry, fields) {
        (HistoryEntry::Removed { .. }, _) => "(removed)".to_string(),
        (HistoryEntry::Unparseable { .. }, _) | (_, None) => "(unparseable)".to_string(),
        (_, Some((status, difficulty))) => format!("{status:<13} {difficulty:<9}"),
    };
    format!("{short}  {date}  {middle}  {}", rev.summary)
}
