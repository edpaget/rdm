use std::io::{self, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use is_terminal::IsTerminal;

use crate::{AppStore, OutputFormat};

pub mod agent_config;
pub mod backlinks;
pub mod backlog;
pub mod config;
pub mod cost;
pub mod cost_report;
pub mod describe;
pub mod info;
pub mod init;
pub mod link;
pub mod list;
pub mod migrate;
pub mod model;
pub mod next;
pub mod op;
pub mod phase;
pub mod plan;
pub mod project;
pub mod promote;
pub mod roadmap;
pub mod run;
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
#[cfg(feature = "git")]
pub mod review;
#[cfg(feature = "git")]
pub mod status;
/// `rdm verify resolve` / `rdm verify run` — the CLI surface over the
/// `dispatch.verify` key, resolved for the command's project.
#[cfg(feature = "git")]
pub mod verify;
#[cfg(feature = "git")]
pub mod worktree;

#[cfg(feature = "server")]
pub mod serve;

/// The environment variable Claude Code sets to the running session's uuid.
///
/// Read raw by `rdm cost` (its default session) and `rdm run record` (the
/// session a run is recorded against); neither hashes it or consults any
/// other harness variable.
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
#[cfg(feature = "git")]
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
    if let Some(rdm_core::error::Error::BodyClobberRefused) =
        err.downcast_ref::<rdm_core::error::Error>()
    {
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

/// The concrete [`WorktreeProbe`](rdm_core::worktree::WorktreeProbe) the CLI's
/// `reviewed` gate reads through.
///
/// Aliased rather than named inline so the phase and task `update` arms stay
/// feature-agnostic: without the `git` feature there is no worktree to probe,
/// and the always-empty in-memory double stands in so the call sites need no
/// second code path.
#[cfg(feature = "git")]
pub type GateProbe = rdm_core::worktree::RepoWorktreeProbe<rdm_git::worktree::GitWorktreeRepo>;
/// See the `git`-enabled alias above.
#[cfg(not(feature = "git"))]
pub type GateProbe = rdm_core::worktree::MemoryWorktreeProbe;

/// Builds the [`GateProbe`] the `reviewed` gate's worktree precondition (c)
/// reads through, or `None` when there is nothing to probe.
///
/// The single place the `git`/non-`git` split is spelled out, so the `phase
/// update` and `task update` arms stay feature-agnostic — the contract
/// [`GateProbe`] itself documents. Without the `git` feature rdm cannot
/// resolve a worktree at all, so precondition (c) is never applicable and the
/// probe is always `None`; preconditions (a) and (b) are unaffected and still
/// enforce.
///
/// With `git`, the probe degrades to `None` when the cwd is not a distinct
/// project repo: rule (c) is "if `rdm worktree` knows one", and from outside a
/// project checkout it knows nothing. A deliberate fail-open on (c) alone.
///
/// # Errors
///
/// Never returns an error: an undiscoverable project repo is reported as
/// "no worktree to check", not as a failure.
#[cfg(feature = "git")]
#[must_use]
pub fn build_gate_probe(enabled: bool, root: &Path) -> Option<GateProbe> {
    if !enabled {
        return None;
    }
    std::env::current_dir()
        .ok()
        .and_then(|cwd| rdm_git::worktree::discover_distinct_project_repo(&cwd, root).ok())
        .map(rdm_git::worktree::GitWorktreeRepo::new)
        .map(GateProbe::new)
}

/// See the `git`-enabled builder above: without `git` there is no worktree to
/// resolve, so precondition (c) is never applicable.
#[cfg(not(feature = "git"))]
#[must_use]
pub fn build_gate_probe(_enabled: bool, _root: &Path) -> Option<GateProbe> {
    None
}

/// Assembles the [`ReviewedGate`](rdm_core::ops::ReviewedGate) one `phase
/// update` / `task update` invocation is evaluated against.
///
/// Shared by both arms so the two can never drift in *when* the gate enforces,
/// which probe it reads through, or how an operator override is attached.
///
/// An operator override is attached even when `enabled` is `false`, so core
/// can *refuse* it rather than silently drop it: an override honored as a
/// no-op would discard the reason and actor the operator supplied, and the
/// override exists precisely so that a bypass is an audited act. See
/// [`Error::GateOverrideGateDisabled`](rdm_core::error::Error::GateOverrideGateDisabled).
pub fn build_reviewed_gate<'a>(
    enabled: bool,
    probe: Option<&'a GateProbe>,
    reason: Option<&'a str>,
    actor: Option<&'a str>,
) -> rdm_core::ops::ReviewedGate<'a> {
    let gate = if enabled {
        rdm_core::ops::ReviewedGate::enforcing(
            probe.map(|p| p as &dyn rdm_core::worktree::WorktreeProbe),
        )
    } else {
        rdm_core::ops::ReviewedGate::disabled()
    };
    match (reason, actor) {
        (Some(r), Some(a)) => gate.with_override(r, a),
        _ => gate,
    }
}

/// Runs a mutating op as a single transaction and prints the staging hint.
///
/// Wraps `f` in [`rdm_core::ops::mutate`], so the entity write and the single
/// staged flush happen together. `context` labels any failure.
///
/// The trailing `rdm commit` hint is always printed — staging is the only
/// workflow, and the hint names the caller's *changeset* rather than the
/// working tree because that is what the eventual `rdm commit` will land:
/// this is the first place an agent meets the concept, so it must not imply
/// the whole plan repo is about to be swept up.
pub fn commit_mutation<T>(
    store: &mut AppStore,
    context: &str,
    f: impl FnOnce(&mut AppStore) -> rdm_core::error::Result<T>,
) -> Result<T> {
    let out = rdm_core::ops::mutate(store, f).with_context(|| context.to_string())?;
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

/// Resolve explicit source arguments for thin phase/task/review adapters.
///
/// Loads `item`'s recorded `started_head` from `store` (best-effort: a load
/// failure — e.g. the item vanished between resolution and this call — maps
/// to `None` rather than aborting the source resolution) and threads it into
/// the [`rdm_core::ReviewSourceRequest`], so [`rdm_core::resolve_review_source`]
/// can default an unset `--base` to it instead of the merge-base with
/// `default_branch`. An explicit `--base` still overrides.
///
/// The source repository is the one
/// [`crate::source_repo::discover_source_repo`] selects — the cwd's checkout
/// when it is (or may be) the project's source, otherwise the project's
/// local `source.repo` — so the command reads the same repository from any
/// working directory. With `root` (the status-write callers), that
/// repository is additionally refused when it is the plan repo itself.
///
/// `report_moved_head` is threaded into the request: `true` only for the
/// read-only `review source --no-code` report, where a HEAD that differs
/// from `--expected-head` is reported on the result instead of refused. A
/// status write passes `false`, and the returned probe re-resolves with the
/// same request, so a bound gate stays strict.
#[cfg(feature = "git")]
pub fn resolve_source_args(
    store: &AppStore,
    project: &str,
    args: &crate::cli::ReviewSourceArgs,
    item: &rdm_core::item_ref::ItemRef,
    default_branch: &str,
    root: Option<&Path>,
    report_moved_head: bool,
) -> Result<(GateProbe, rdm_core::ReviewSource)> {
    let selected = crate::source_repo::discover_source_repo(store, project)?
        .root()
        .to_path_buf();
    let repo = match root {
        Some(root) => rdm_git::worktree::discover_distinct_project_repo(&selected, root)?,
        None => selected,
    };
    let started_head = match item {
        rdm_core::item_ref::ItemRef::Phase { roadmap, stem } => {
            rdm_core::io::load_phase(store, project, roadmap, stem)
                .ok()
                .and_then(|doc| doc.frontmatter.started_head)
        }
        rdm_core::item_ref::ItemRef::Task { slug } => rdm_core::io::load_task(store, project, slug)
            .ok()
            .and_then(|doc| doc.frontmatter.started_head),
        _ => None,
    };
    let request = rdm_core::ReviewSourceRequest {
        path: args.source.clone(),
        base: args.base.clone(),
        expected_head: args.expected_head.clone(),
        expected_branch: args.expected_branch.clone(),
        default_branch: default_branch.to_string(),
        no_code: args.no_code,
        started_head,
        report_moved_head,
    };
    let probe = GateProbe::new(rdm_git::worktree::GitWorktreeRepo::new(repo));
    let identity = rdm_core::resolve_review_source(&probe, item, &request)?;
    Ok((probe.with_source(item.clone(), request), identity))
}

/// Resolves and validates a `--start-commit <sha>` value for `phase update`/
/// `task update`, before it is threaded into the write-once `started_head`
/// apply in `rdm-core`.
///
/// Format is checked first, reusing the same shape check already applied to
/// stored change identities
/// ([`rdm_core::model::ReviewTarget::validate_change_identity`]) rather than
/// writing a second regex — `sha` must be a full 40-lowercase-hex-character
/// commit SHA. Existence is then checked against a repository: `source_path`
/// when an explicit `--source <path>` was also given on the same update
/// (matching how other explicit-source flags override auto-resolution in
/// `phase update`/`task update`), otherwise the item's registered roadmap/
/// task worktree — the same "which worktree serves this item" composition
/// (`discover_distinct_project_repo` → `registered_worktree_for`)
/// `rdm-cli/src/commands/verify.rs`'s `item_worktree` uses for `rdm verify
/// run --item`. This checks only that the object exists and is a commit
/// (`git cat-file -e <sha>^{commit}`), not that it is reachable from any
/// particular branch — ancestry is `review source`'s concern at read time,
/// not this write's.
///
/// Unlike the old automatic `started_head` resolution this replaces, there is
/// no best-effort path: `--start-commit` is an explicit instruction, so a
/// resolution failure is always a hard error naming the rejected value (and,
/// for the existence check, the repository path it was checked against)
/// rather than a silent skip.
///
/// # Errors
///
/// Returns an error naming `sha` when it is not a full 40-lowercase-hex-character
/// commit SHA, when no worktree is registered for `item` and no explicit
/// `--source` was given, or when `sha` does not resolve to a commit in the
/// resolved repository.
#[cfg(feature = "git")]
pub fn resolve_start_commit(
    root: &Path,
    item: &rdm_git::worktree::ItemRef,
    sha: &str,
    source_path: Option<&str>,
) -> Result<String> {
    rdm_core::model::ReviewTarget::validate_change_identity(sha, None)
        .map_err(|e| anyhow::anyhow!("invalid --start-commit '{sha}': {e}"))?;
    let repo_path: std::path::PathBuf = match source_path {
        Some(path) => std::path::PathBuf::from(path),
        None => {
            let cwd = std::env::current_dir()?;
            let repo = rdm_git::worktree::discover_distinct_project_repo(&cwd, root)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            crate::worktree_item::registered_worktree_for(&repo, item)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .map(|w| w.path)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "cannot validate --start-commit '{sha}': no rdm worktree is registered \
                         for this item — create one with `rdm worktree add`, or pass --source to \
                         validate against an explicit checkout"
                    )
                })?
        }
    };
    let exists = rdm_git::commit_exists_at(&repo_path, sha).map_err(|e| anyhow::anyhow!("{e}"))?;
    if !exists {
        anyhow::bail!(
            "--start-commit '{sha}' does not resolve to a commit in '{}'",
            repo_path.display()
        );
    }
    Ok(sha.to_string())
}

/// Resolves and validates a `--applied-commit <sha>` value for `review
/// update --comment <n>`, before it is threaded into
/// [`rdm_core::ops::reviews::UpdateComment`].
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
#[cfg(feature = "git")]
pub fn resolve_applied_commit(
    store: &AppStore,
    project: &str,
    root: &Path,
    target: &rdm_core::model::ReviewTarget,
    sha: &str,
) -> Result<(String, rdm_core::model::CommitRepo)> {
    use rdm_core::model::CommitRepo;
    use rdm_git::{CommitCandidate, CommitLookup};

    let plan = CommitCandidate {
        repo: CommitRepo::Plan,
        location: Ok(root.to_path_buf()),
    };
    let source = CommitCandidate {
        repo: CommitRepo::Source,
        location: crate::source_repo::discover_source_repo(store, project)
            .map(|repo| repo.root().to_path_buf())
            .map_err(|e| format!("{e:#}")),
    };
    let candidates = match target.implied_commit_repo() {
        CommitRepo::Source => [source, plan],
        CommitRepo::Plan => [plan, source],
    };
    match rdm_git::resolve_commit_in_candidates(&candidates, sha)
        .map_err(|e| anyhow::anyhow!("{e}"))?
    {
        CommitLookup::Found { sha, repo } => Ok((sha, repo)),
        CommitLookup::NotFound {
            misses,
            primary_only,
        } => bail!("{}", applied_commit_refusal(sha, &misses, primary_only)),
    }
}

/// The refusal text for an applied commit that resolved in none of the
/// repositories looked in (`misses`, in the order they were tried).
#[cfg(feature = "git")]
fn applied_commit_refusal(
    sha: &str,
    misses: &[(rdm_core::model::CommitRepo, rdm_git::CandidateMiss)],
    primary_only: bool,
) -> String {
    use rdm_core::model::CommitRepo;
    use rdm_git::CandidateMiss;

    let role = |repo: &CommitRepo| match repo {
        CommitRepo::Plan => "the plan repo",
        CommitRepo::Source => "the project's configured source repo",
    };
    let places: Vec<String> = misses
        .iter()
        .map(|(repo, miss)| match miss {
            CandidateMiss::DidNotResolve(path) => format!("{} at '{}'", role(repo), path.display()),
            CandidateMiss::NotAGitCheckout(path) => format!(
                "{} at '{}' (which is not a git checkout)",
                role(repo),
                path.display()
            ),
            CandidateMiss::Unavailable(reason) => {
                format!("{} (not available: {reason})", role(repo))
            }
        })
        .collect();
    let mut message = format!(
        "--applied-commit '{sha}' does not resolve to a commit in {}",
        places.join(" or in ")
    );
    if primary_only {
        message.push_str(
            " — a name such as HEAD or a branch is resolved only in the repository the review targets; pass the commit's SHA to have the other repository checked too",
        );
    } else if misses
        .iter()
        .any(|(_, miss)| matches!(miss, CandidateMiss::DidNotResolve(_)))
    {
        message.push_str(
            " — if this is an abbreviated SHA, it may be ambiguous; try a longer prefix or the full SHA",
        );
    }
    message
}

// No `#[cfg(not(feature = "git"))]` counterpart: unlike `--start-commit`
// (validated by call sites in `phase.rs`/`task.rs` that exist in every
// build), `--applied-commit` is only reachable through the `review update`
// subcommand, which is itself `#[cfg(feature = "git")]`-gated in its
// entirety (see `Command::Review` in `cli.rs`) — there is no non-git call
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
/// `resolve_start_commit` itself has no such constraint: when `source_path`
/// is `Some`, it never touches the registry (`root`/`item` go unused on that
/// branch), so it can be exercised directly, as a plain function call,
/// against two independent repositories that share no objects at all —
/// something no `phase update`/`task update` invocation can construct.
#[cfg(all(test, feature = "git"))]
mod resolve_start_commit_explicit_source_tests {
    use super::*;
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

    /// `root`/`item` are irrelevant on the `source_path.is_some()` branch;
    /// any dummy value proves the point, since the branch never reads them.
    fn dummy_item() -> rdm_git::worktree::ItemRef {
        rdm_git::worktree::ItemRef::Task {
            slug: "unused".to_string(),
        }
    }

    #[test]
    fn explicit_source_succeeds_for_a_sha_that_exists_only_in_that_checkout() {
        let (repo_a, sha_a, _repo_b, sha_b) = two_independent_repos();

        // A SHA that exists only in `repo_a` succeeds when `--source` points
        // at `repo_a` — proving resolution used that path's repo, not some
        // other source (a registry that was never consulted, or a shared
        // object database, since none exists here).
        let resolved = resolve_start_commit(
            Path::new("/nonexistent-root"),
            &dummy_item(),
            &sha_a,
            Some(repo_a.path().to_str().unwrap()),
        )
        .unwrap();
        assert_eq!(resolved, sha_a);

        // The reciprocal: a SHA that exists only in `repo_b` does NOT exist
        // in `repo_a`, so the same call with that SHA fails.
        let err = resolve_start_commit(
            Path::new("/nonexistent-root"),
            &dummy_item(),
            &sha_b,
            Some(repo_a.path().to_str().unwrap()),
        )
        .unwrap_err();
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
        let err = resolve_start_commit(
            Path::new("/nonexistent-root"),
            &dummy_item(),
            &sha_a,
            Some(repo_b.path().to_str().unwrap()),
        )
        .unwrap_err();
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
