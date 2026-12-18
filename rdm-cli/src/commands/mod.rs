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
#[cfg(feature = "ext-roadmaps")]
pub mod list;
pub mod migrate;
#[cfg(feature = "ext-models")]
pub mod model;
#[cfg(feature = "ext-roadmaps")]
pub mod next;
pub mod op;
#[cfg(feature = "ext-plans")]
pub mod plan;
pub mod project;
#[cfg(feature = "ext-roadmaps")]
pub mod promote;
#[cfg(feature = "ext-runs")]
pub mod run;
#[cfg(feature = "ext-search")]
pub mod search;
pub mod session;
pub mod tag;
#[cfg(feature = "ext-roadmaps")]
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
            .map(|s| s.with_kinds(crate::extensions::kinds()))
            .context("failed to open git repository")
    }
    #[cfg(not(feature = "git"))]
    {
        Ok(rdm_store_fs::FsStore::new(root).with_kinds(crate::extensions::kinds()))
    }
}

/// Creates a store for initializing a new plan repo.
pub fn make_init_store(root: &Path) -> Result<AppStore> {
    #[cfg(feature = "git")]
    {
        rdm_store_git::GitStore::init(root)
            .map(|s| s.with_kinds(crate::extensions::kinds()))
            .context("failed to initialize git repository")
    }
    #[cfg(not(feature = "git"))]
    {
        Ok(rdm_store_fs::FsStore::new(root).with_kinds(crate::extensions::kinds()))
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
#[cfg(feature = "ext-plans")]
pub fn map_body_clobber(err: anyhow::Error) -> anyhow::Error {
    let refused = matches!(
        err.downcast_ref::<rdm_core::error::Error>(),
        Some(rdm_core::error::Error::BodyClobberRefused)
    );
    // `plan update`'s refusal arrives wrapped by the plans extension.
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

/// The source binding `args` asks for.
#[cfg(all(feature = "git", feature = "ext-reviews"))]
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

/// `store` joined to `host`: how a command hands a function both the store
/// it writes and the host it reads plan items through — every task read
/// goes through the host's `task.*` operations, whoever serves them (see
/// `rdm_extkit::items::Hosted`). `host` is this build's
/// ([`crate::extensions::host`]).
#[cfg(any(
    feature = "ext-plans",
    feature = "ext-roadmaps",
    feature = "ext-runs",
    feature = "ext-search",
    all(feature = "git", feature = "ext-reviews")
))]
pub(crate) fn hosted<'a, S: rdm_core::store::VersionedStore>(
    store: &'a mut S,
    host: &'a mut rdm_host::ExtensionHost<'static>,
) -> rdm_extkit::items::Hosted<'a, 'static, S> {
    rdm_extkit::items::Hosted::new(store, host, rdm_host::CallContext::new(None))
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
        assert_eq!(stale_item("projects/demo/tasks/fix-bug.md"), "task/fix-bug");
    }

    /// So is a stale document of a kind an extension declares.
    #[cfg(feature = "ext-runs")]
    #[test]
    fn make_store_names_a_stale_run_by_kind_and_id() {
        assert_eq!(
            stale_item("projects/demo/runs/2026-09-24-1530-a1b2.md"),
            "run/2026-09-24-1530-a1b2"
        );
    }

    /// What a commit over a changed `path` calls the stale document.
    fn stale_item(path: &str) -> String {
        let dir = tempfile::TempDir::new().unwrap();
        drop(make_init_store(dir.path()).unwrap());
        let mut store = make_store(dir.path()).unwrap();

        let rel = RelPath::new(path).unwrap();
        let abs = dir.path().join(path);
        std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
        std::fs::write(&abs, "before").unwrap();
        assert_eq!(store.read(&rel).unwrap(), "before");
        store.write(&rel, "mine".to_string()).unwrap();
        std::fs::write(&abs, "theirs").unwrap();

        match store.commit().unwrap_err() {
            Error::StaleWrite { item, .. } => item,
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
) -> Result<(String, rdm_ext_reviews::model::CommitRepo)> {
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
// (validated by the `phase.update`/`task.update` operations, which exist in
// every build), `--applied-commit` is only reachable through the `review update`
// subcommand, which is itself gated on `git` and `ext-reviews` in its
// entirety (see `Command::Review` in `cli.rs`) — there is no other call
// site for a stub to serve.
