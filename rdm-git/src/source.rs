//! [`GitSourceRepo`]: the git-backed implementation of the kernel's
//! read-only [`SourceRepo`] port, and of its history extension
//! [`ChangeSource`].
//!
//! Every method here spawns `git` with a **read-only** subcommand —
//! `rev-parse`, `merge-base`, `ls-tree`, `show`, or `diff` — but that list is only the
//! starting point. Revision operands are rejected if option-shaped, command-
//! specific option boundaries prevent reinterpretation, and file/diff reads
//! resolve operands to commits before constructing object/range expressions.

use std::path::{Path, PathBuf};

use rdm_kernel::error::{Error, Result};
use rdm_kernel::source::{
    ChangeSource, ListedFile, ListedKind, SourceEntry, SourceListing, SourceObjectKind, SourceRepo,
    listing_dir,
};

use crate::run_git_at;

/// A source repository rooted at a filesystem path, read through `git`.
#[derive(Debug, Clone)]
pub struct GitSourceRepo {
    root: PathBuf,
}

impl GitSourceRepo {
    /// Wraps the repository containing `root`.
    ///
    /// No validation happens here — a path that is not inside a git
    /// repository surfaces as an [`Error::Git`] from the first call.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The filesystem path this repository is rooted at.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// The argv [`GitSourceRepo::rev_parse`] builds for `rev`.
///
/// Split out (with its siblings below) so the read-only command allow-list
/// is testable without spawning git.
#[must_use]
pub fn rev_parse_argv(rev: &str) -> Vec<String> {
    vec![
        "rev-parse".to_string(),
        "--verify".to_string(),
        "--quiet".to_string(),
        "--end-of-options".to_string(),
        format!("{rev}^{{commit}}"),
    ]
}

/// The argv [`GitSourceRepo`]'s [`ChangeSource::merge_base`] builds.
#[must_use]
pub fn merge_base_argv(a: &str, b: &str) -> Vec<String> {
    vec![
        "merge-base".to_string(),
        "--".to_string(),
        a.to_string(),
        b.to_string(),
    ]
}

/// The argv [`GitSourceRepo::read_at`] builds to read a blob's bytes, after
/// resolving `rev` to a commit and classifying `path` as a blob.
///
/// The blob is read by `<commit>:<path>` — git's object-name syntax, which
/// resolves `path` from the repository root except that a `./` or `../`
/// prefix resolves against the invoking directory — and not by the object id
/// `ls-tree` printed. `ls-tree` normalises spellings such as `a//b` and
/// `a/./b`, while object-name syntax does not, so reading by `<commit>:<path>`
/// keeps such a spelling unreadable, as it always was. [`object_name_argv`]
/// holds a directory or submodule to the same syntax.
///
/// The trailing `--` makes git refuse an unresolvable `<commit>:<path>`
/// outright. Without it, `git show` reads a spelling containing `*`, `?` or
/// `[` as a pathspec instead and exits 0 with no output, so a missing
/// `src/a*.rs` would read as an empty file.
#[must_use]
pub fn blob_at_argv(rev: &str, path: &str) -> Vec<String> {
    vec![
        "show".to_string(),
        "--end-of-options".to_string(),
        format!("{rev}:{path}"),
        "--".to_string(),
    ]
}

/// The argv [`GitSourceRepo::read_at`] builds to confirm a directory's or
/// submodule's spelling, after resolving `rev` to a commit and classifying
/// `path` as a tree or a gitlink.
///
/// It resolves `<commit>:<path>` — the object-name syntax [`blob_at_argv`]
/// reads a blob by — without opening the object it names, so a gitlink, whose
/// commit is not in this repository, still resolves. `ls-tree` normalises
/// spellings such as `a//b` and `a/./b` while object-name syntax does not, so
/// without this a directory or submodule spelled that way would be found
/// where a file spelled the same way is not.
#[must_use]
pub fn object_name_argv(rev: &str, path: &str) -> Vec<String> {
    vec![
        "rev-parse".to_string(),
        "--verify".to_string(),
        "--quiet".to_string(),
        "--end-of-options".to_string(),
        format!("{rev}:{path}"),
    ]
}

/// Whether `path` is spelled relative to the invoking directory in git's
/// object-name syntax: a `./` or `../` prefix.
fn is_dot_relative(path: &str) -> bool {
    path.starts_with("./") || path.starts_with("../")
}

/// The argv [`GitSourceRepo::read_at`] builds to classify `path`, after
/// resolving `rev` to a commit.
///
/// `git ls-tree <tree> -- <path>` reports a tree entry's recorded mode/type
/// directly from the tree object, with **no need for the entry's own object
/// to exist locally** — the one property that makes this usable for a
/// gitlink: the commit it names lives in the *submodule's* object database,
/// essentially never the superproject's, so `git cat-file -t <rev>:<path>`
/// (which requires actually opening that object) reliably fails on exactly
/// the gitlink case this method exists to detect. `--full-tree` is required
/// for the same reason [`unified_diff_argv`] needs `:(top)`/`--no-relative`:
/// without it, `ls-tree`'s pathspec is matched relative to the invoking cwd,
/// silently returning nothing for a path that does exist when `GitSourceRepo`
/// is rooted at a subdirectory of the checkout.
///
/// The one exception is a `./`- or `../`-prefixed path, which omits
/// `--full-tree` so that it resolves against the invoking directory — the
/// same directory [`blob_at_argv`]'s `<commit>:<path>` resolves it against,
/// so the classification and the read agree about which entry is meant.
#[must_use]
pub fn ls_tree_kind_argv(rev: &str, path: &str) -> Vec<String> {
    let mut argv = vec!["ls-tree".to_string()];
    if !is_dot_relative(path) {
        argv.push("--full-tree".to_string());
    }
    argv.extend([
        "--end-of-options".to_string(),
        rev.to_string(),
        "--".to_string(),
        path.to_string(),
    ]);
    argv
}

/// Parses one `git ls-tree` output line (`<mode> <type> <sha>\t<path>`) into
/// its [`SourceObjectKind`], returning `None` for an empty result (the path
/// does not exist in the tree) or an unrecognized type.
///
/// Both `None` cases are folded into [`SourceEntry::PathMissing`] by
/// [`GitSourceRepo::read_at`]: git emits only `blob`/`tree`/`commit`,
/// so an unrecognized type is unreachable, and treating it as an ineligible
/// path is the fail-safe reading.
fn parse_ls_tree_kind(bytes: &[u8]) -> Option<SourceObjectKind> {
    let line = String::from_utf8_lossy(bytes);
    let line = line.lines().next()?;
    let kind = line.split_whitespace().nth(1)?;
    match kind {
        "blob" => Some(SourceObjectKind::Blob),
        "tree" => Some(SourceObjectKind::Tree),
        "commit" => Some(SourceObjectKind::Gitlink),
        _ => None,
    }
}

/// The argv [`GitSourceRepo::list_at`] builds to list every file beneath
/// `dir` — a directory [`ls_tree_kind_argv`] has classified, or `""` for the
/// repository root — after resolving `commit`.
///
/// `-r` prints files only, at any depth, and never enters a submodule.
/// `-z` prints each path raw and ends it with NUL, where git would otherwise
/// quote a name holding a space-like or non-ASCII byte. `--full-tree` reads
/// `dir` and prints paths from the repository root whatever directory the
/// repository is rooted at. `ls-tree` takes `dir` literally, so a `[` or `*`
/// in it is no pattern.
#[must_use]
pub fn ls_tree_files_argv(commit: &str, dir: &str) -> Vec<String> {
    let mut argv: Vec<String> = [
        "ls-tree",
        "-r",
        "-z",
        "--full-tree",
        "--end-of-options",
        commit,
    ]
    .map(str::to_string)
    .to_vec();
    if !dir.is_empty() {
        argv.extend(["--".to_string(), format!("{dir}/")]);
    }
    argv
}

/// Parses `git ls-tree -r -z` output — `<mode> <type> <sha>\t<path>` entries,
/// each ended by NUL — into the entries it lists, by mode.
///
/// # Errors
///
/// Returns [`Error::Git`] naming an entry of any other shape, so an entry is
/// never silently left out of the listing.
fn parse_ls_tree_files(bytes: &[u8]) -> Result<Vec<ListedFile>> {
    let mut files = Vec::new();
    for entry in bytes.split(|byte| *byte == 0).filter(|e| !e.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        let (mode, path) = entry
            .split_once('\t')
            .and_then(|(meta, path)| Some((meta.split_once(' ')?.0, path)))
            .ok_or_else(|| Error::Git(format!("unexpected `git ls-tree` entry: {entry}")))?;
        let kind = match mode {
            "120000" => ListedKind::Symlink,
            "160000" => ListedKind::Gitlink,
            _ => ListedKind::File,
        };
        files.push(ListedFile {
            path: path.to_string(),
            kind,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The argv [`GitSourceRepo::unified_diff`] builds after resolving both commits.
///
/// FOUR guards make this agree with [`blob_at_argv`] about what `path` means,
/// and every one of them is required. The first two defend against the
/// invoking *directory*, the last two against the invoking *configuration* —
/// and in both pairs a missing guard produces the same confidently false
/// answer about a file the change really does modify, or about which file was
/// read at all.
///
/// `git show <rev>:<path>` always resolves from the **repository root**, but
/// `GitSourceRepo` is routinely rooted at a subdirectory of the checkout — it
/// is built from the invoking cwd, so a linked worktree's own HEAD is what
/// `change/HEAD` pins. Unless the diff agrees, a comment anchored from a
/// subdirectory reads its file successfully but computes an empty hunk set,
/// and is refused as "not touched by `<base>..<head>`" for a file the change
/// really does modify.
///
/// - `:(top)` on the pathspec anchors it at the repository root, since git
///   otherwise resolves a `diff` pathspec relative to the current directory.
///   It is a no-op when the root already is the top level.
/// - `--no-relative` overrides the user's `diff.relative` config. With
///   `diff.relative = true` set in `~/.gitconfig`, git restricts the diff to
///   the current directory and strips the rest — which re-opens exactly the
///   empty-hunk-set bug even with the `:(top)` pathspec, because the output
///   is filtered after the pathspec is matched. rdm's git subprocesses do not
///   clear `GIT_CONFIG_GLOBAL`/`GIT_CONFIG_SYSTEM`, so ambient user config
///   reaches this command and the flag is what makes the result independent
///   of it.
/// - `--no-ext-diff` overrides `diff.external` (and any `diff.<driver>.command`
///   selected through a `.gitattributes` `diff=<driver>` attribute). An
///   external diff driver replaces git's own diff machinery entirely: it is
///   *executed*, and whatever it writes is the output. A driver that prints
///   nothing in git's unified format — a `difftool`-style wrapper, a
///   graphical differ, a linting script — makes `rdm_ext_reviews::change::parse_hunks`-shaped
///   output come back empty, so a genuinely
///   modified file is refused as "not touched by `<base>..<head>`"; a driver
///   that exits non-zero fails the diff outright. Executing an
///   operator-configured script during a read rdm documents as read-only is
///   the security half of the same flag.
/// - `--no-textconv` overrides a `.gitattributes` `diff=<driver>` filter whose
///   `diff.<driver>.textconv` program rewrites the blob before diffing. Same
///   two failures — a script rdm executes on the operator's behalf, and hunk
///   line numbers that index the *converted* text rather than the file
///   [`blob_at_argv`] reads, so an anchor's `start_line`/`end_line` and its
///   `rdm:src/` permalink would point at lines that do not exist in the file.
///
/// The pathspec is additionally `literal`, not merely `top`: `git show
/// <rev>:<path>` (the content read) treats its path literally, while a diff
/// pathspec is a glob by default, so `a?b.txt` matched — and returned the
/// hunks of — a sibling `axb.txt`. That is the same class of bug the `:(top)`
/// and `--no-relative` entries above guard, one axis over: the two reads
/// disagreeing about WHICH file is under discussion. `--literal-pathspecs` is
/// deliberately NOT used for this, because it disables *all* pathspec magic
/// including `:(top)`, reopening the subdirectory empty-hunk-set bug.
#[must_use]
pub fn unified_diff_argv(base: &str, head: &str, path: &str) -> Vec<String> {
    vec![
        "diff".to_string(),
        "--unified=0".to_string(),
        "--no-color".to_string(),
        "--no-ext-diff".to_string(),
        "--no-textconv".to_string(),
        "--no-relative".to_string(),
        "--end-of-options".to_string(),
        format!("{base}..{head}"),
        "--".to_string(),
        format!(":(top,literal){path}"),
    ]
}

/// Runs `argv` in this repository, returning `None` on a non-zero exit.
fn run_ok(root: &Path, argv: &[String]) -> Result<Option<Vec<u8>>> {
    let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
    let out = run_git_at(root, &borrowed)?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(Some(out.stdout))
}

/// Runs `argv` in this repository, a non-zero exit being an [`Error::Git`]
/// with git's stderr: for a command whose operands are already known to
/// exist, so that a failure is never read as a miss.
fn run_or_fail(root: &Path, argv: &[String]) -> Result<Vec<u8>> {
    let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
    let out = run_git_at(root, &borrowed)?;
    if !out.status.success() {
        return Err(Error::Git(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    Ok(out.stdout)
}

/// Trims trailing whitespace off a single-line git result, mapping an empty
/// result to `None`.
fn single_line(bytes: Vec<u8>) -> Option<String> {
    let s = String::from_utf8_lossy(&bytes).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

// Reject before any subprocess, including before resolving the other operand.
fn validate_revision_input(rev: &str) -> Result<()> {
    if rev.starts_with('-') {
        return Err(Error::InvalidRevisionInput(rev.to_string()));
    }
    Ok(())
}

impl SourceRepo for GitSourceRepo {
    fn rev_parse(&self, rev: &str) -> Result<Option<String>> {
        validate_revision_input(rev)?;
        Ok(run_ok(&self.root, &rev_parse_argv(rev))?.and_then(single_line))
    }

    fn read_at(&self, rev: &str, path: &str) -> Result<SourceEntry> {
        validate_revision_input(rev)?;
        // The two misses are reported apart: a rev this checkout cannot
        // resolve is an environmental skip, while a resolvable rev holding
        // nothing at the path is a statement about the path.
        let Some(commit) = self.rev_parse(rev)? else {
            return Ok(SourceEntry::RevMissing);
        };
        let kind = run_ok(&self.root, &ls_tree_kind_argv(&commit, path))?
            .and_then(|bytes| parse_ls_tree_kind(&bytes));
        let entry = match kind {
            None => return Ok(SourceEntry::PathMissing),
            Some(SourceObjectKind::Blob) => {
                return Ok(run_ok(&self.root, &blob_at_argv(&commit, path))?
                    .map_or(SourceEntry::PathMissing, SourceEntry::Blob));
            }
            Some(SourceObjectKind::Tree) => SourceEntry::Tree,
            Some(SourceObjectKind::Gitlink) => SourceEntry::Gitlink,
        };
        // A spelling object-name syntax cannot resolve is missing, whatever
        // `ls-tree` found under it.
        let named = run_ok(&self.root, &object_name_argv(&commit, path))?;
        Ok(if named.is_some() {
            entry
        } else {
            SourceEntry::PathMissing
        })
    }

    fn list_at(&self, rev: &str, dir: &str) -> Result<SourceListing> {
        validate_revision_input(rev)?;
        let Some(commit) = self.rev_parse(rev)? else {
            return Ok(SourceListing::RevMissing);
        };
        let Some(dir) = listing_dir(dir) else {
            return Ok(SourceListing::PathMissing);
        };
        if !dir.is_empty() {
            // The commit resolves and `ls-tree` exits 0 on a path it does not
            // hold, so a failure here is a failure to read the repository.
            let kind =
                parse_ls_tree_kind(&run_or_fail(&self.root, &ls_tree_kind_argv(&commit, dir))?);
            match kind {
                None => return Ok(SourceListing::PathMissing),
                Some(SourceObjectKind::Blob | SourceObjectKind::Gitlink) => {
                    return Ok(SourceListing::NotADirectory);
                }
                Some(SourceObjectKind::Tree) => {}
            }
        }
        let listed = run_or_fail(&self.root, &ls_tree_files_argv(&commit, dir))?;
        Ok(SourceListing::Files(parse_ls_tree_files(&listed)?))
    }

    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        validate_revision_input(base)?;
        validate_revision_input(head)?;
        let Some(base) = self.rev_parse(base)? else {
            return Ok(None);
        };
        let Some(head) = self.rev_parse(head)? else {
            return Ok(None);
        };
        let Some(bytes) = run_ok(&self.root, &unified_diff_argv(&base, &head, path))? else {
            return Ok(None);
        };
        let text = String::from_utf8_lossy(&bytes).to_string();
        // `git diff` exits 0 with empty output when the range does not touch
        // the path at all — report that as "untouched", not "empty diff".
        if text.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(text))
    }

    fn location(&self) -> Option<String> {
        Some(self.root.display().to_string())
    }
}

impl ChangeSource for GitSourceRepo {
    fn merge_base(&self, a: &str, b: &str) -> Result<Option<String>> {
        validate_revision_input(a)?;
        validate_revision_input(b)?;
        Ok(run_ok(&self.root, &merge_base_argv(a, b))?.and_then(single_line))
    }

    fn current_branch(&self) -> Result<Option<String>> {
        crate::current_branch_at(&self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_test_support;
    use rdm_kernel::source::SourceObjectLookup;
    use tempfile::TempDir;

    /// The complete set of git subcommands this module is permitted to run.
    /// Adding to it is a deliberate act: the port is read-only by
    /// construction, and this is where that construction is enforced.
    const READ_ONLY_COMMANDS: &[&str] = &["rev-parse", "merge-base", "show", "diff", "ls-tree"];

    #[test]
    fn every_built_argv_starts_with_a_read_only_subcommand() {
        let argvs = vec![
            rev_parse_argv("HEAD"),
            merge_base_argv("main", "topic"),
            blob_at_argv("abc123", "src/lib.rs"),
            unified_diff_argv("base", "head", "src/lib.rs"),
            ls_tree_kind_argv("abc123", "src/lib.rs"),
            ls_tree_kind_argv("abc123", "./src/lib.rs"),
            object_name_argv("abc123", "src/dir"),
            ls_tree_files_argv("abc123", "src/dir"),
        ];
        assert_eq!(argvs.len(), 8);
        let mut diff_argvs = 0;
        for argv in &argvs {
            let subcommand = argv.first().map(String::as_str).unwrap_or_default();
            assert!(
                READ_ONLY_COMMANDS.contains(&subcommand),
                "git subcommand {subcommand:?} is not in the read-only allow-list"
            );
            // `diff` is the one read-only subcommand that can EXECUTE an
            // operator-configured program: `diff.external` replaces git's diff
            // machinery outright, and a `.gitattributes` `textconv` filter
            // rewrites the blob before diffing. Both also make a modified file
            // read as untouched. Asserted over the argv LIST rather than over
            // `unified_diff_argv` alone, so a second diff builder added later
            // is covered by construction rather than by remembering to.
            if subcommand == "diff" {
                diff_argvs += 1;
                for flag in ["--no-ext-diff", "--no-textconv"] {
                    assert!(
                        argv.iter().any(|a| a == flag),
                        "a `diff` argv must carry {flag}: {argv:?}"
                    );
                }
            }
        }
        assert!(
            diff_argvs >= 1,
            "the clause above is vacuous unless at least one built argv is a diff"
        );
    }

    #[test]
    fn no_built_argv_mentions_a_mutating_subcommand() {
        let joined = [
            rev_parse_argv("HEAD"),
            merge_base_argv("a", "b"),
            blob_at_argv("a", "p"),
            unified_diff_argv("a", "b", "p"),
            ls_tree_kind_argv("a", "p"),
            ls_tree_kind_argv("a", "../p"),
            object_name_argv("a", "p"),
            ls_tree_files_argv("a", "p"),
        ]
        .concat()
        .join(" ");
        for forbidden in ["add", "commit", "checkout", "write-tree", "reset", "push"] {
            assert!(
                !joined.split_whitespace().any(|tok| tok == forbidden),
                "argv unexpectedly contains {forbidden:?}: {joined}"
            );
        }
    }

    /// A `git` command in `dir`, isolated from the developer's real
    /// global/system git config — see `git_test_support`'s module doc.
    fn git(dir: &Path, args: &[&str]) {
        git_test_support::git(dir, args);
    }

    fn seed() -> TempDir {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::write(p.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "base"]);
        git(p, &["checkout", "-b", "topic"]);
        std::fs::write(p.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "edit"]);
        dir
    }

    #[test]
    fn rev_parse_resolves_symbolic_and_abbreviated_revs() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(head.len(), 40);
        assert_eq!(repo.rev_parse(&head[..7]).unwrap().unwrap(), head);
        assert_eq!(repo.rev_parse("topic").unwrap().unwrap(), head);
        assert_eq!(repo.current_branch().unwrap().unwrap(), "topic");
    }

    #[test]
    fn rev_parse_returns_none_for_an_unknown_rev() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(repo.rev_parse("no-such-rev").unwrap(), None);
    }

    #[test]
    fn merge_base_and_diff_and_file_reads_work() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let base = repo.merge_base("main", "topic").unwrap().unwrap();
        let head = repo.rev_parse("topic").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap(),
            SourceEntry::Blob(b"one\nTWO\nthree\n".to_vec())
        );
        assert_eq!(
            repo.read_at(&base, "a.txt").unwrap(),
            SourceEntry::Blob(b"one\ntwo\nthree\n".to_vec())
        );
        let diff = repo.unified_diff(&base, &head, "a.txt").unwrap().unwrap();
        assert!(diff.contains("@@"), "expected hunk headers in {diff}");
        // An untouched path is `None`, not an empty diff.
        assert_eq!(
            repo.unified_diff(&base, &head, "missing.txt").unwrap(),
            None
        );
    }

    /// `GitSourceRepo` is rooted at the invoking cwd (so a linked worktree's own
    /// HEAD is what `change/HEAD` pins), which means the root is very often a
    /// SUBDIRECTORY of the checkout rather than its top level. `git show
    /// <rev>:<path>` resolves its path from the repository root, so `read_at`
    /// works from anywhere; a bare `git diff -- <path>` pathspec is resolved
    /// relative to the CWD instead. Unless the two agree, a comment anchored
    /// from a subdirectory reads the file fine but sees an empty hunk set and
    /// is refused as "not touched by <base>..<head>" — a confidently false
    /// error about a file the change really does modify.
    #[test]
    fn unified_diff_finds_hunks_from_a_subdirectory_of_the_checkout() {
        let dir = seed();
        let top = dir.path();
        // A sibling directory to stand in. `seed` leaves HEAD on `topic`, so
        // this commit lands only there — it just needs to exist in the working
        // tree for `GitSourceRepo` to be rooted at it.
        std::fs::create_dir_all(top.join("other")).unwrap();
        std::fs::write(top.join("other/keep.txt"), "x\n").unwrap();
        git(top, &["add", "."]);
        git(top, &["commit", "-m", "sibling"]);
        // `diff.relative = true` is a real thing users set. It restricts a diff
        // to the cwd, re-opening the empty-hunk-set bug even with the `:(top)`
        // pathspec — so pin it here in the repo's LOCAL config, and the
        // assertions below fail if `--no-relative` is dropped.
        git(top, &["config", "diff.relative", "true"]);

        // Pin the same setting again, but sourced from the GLOBAL config
        // layer instead — the layer the `2c55784` bug report actually named
        // ("a real config users set" in `~/.gitconfig`). Never touches a real
        // `~/.gitconfig`: the scratch file lives in its own `TempDir`.
        let global_dir = TempDir::new().unwrap();
        let hostile_global =
            git_test_support::write_global_config(global_dir.path(), "[diff]\n\trelative = true\n");
        // Confirm the scratch file is genuinely read as the GLOBAL layer
        // through `GIT_CONFIG_GLOBAL`, not silently ignored.
        let read_back = git_test_support::git_with_global(
            top,
            &["config", "--global", "--get", "diff.relative"],
            &hostile_global,
        );
        assert_eq!(
            String::from_utf8_lossy(&read_back.stdout).trim(),
            "true",
            "the hostile file must be read as the GLOBAL config layer"
        );

        let from_top = GitSourceRepo::new(top);
        let base = from_top.merge_base("main", "topic").unwrap().unwrap();
        let head = from_top.rev_parse("topic").unwrap().unwrap();

        // Rooted at a subdirectory — what `discover_source_repo` hands us when
        // the operator runs rdm from anywhere but the checkout's top level.
        let from_sub = GitSourceRepo::new(top.join("other"));

        // The control: reading the file at head already works from here.
        assert_eq!(
            from_sub.read_at(&head, "a.txt").unwrap(),
            SourceEntry::Blob(b"one\nTWO\nthree\n".to_vec()),
            "read_at resolves from the repo root, so this half always worked"
        );

        // Exercise the production diff path itself with the hostile setting
        // reaching it through `GIT_CONFIG_GLOBAL`, on top of the LOCAL config
        // already pinned above — proving the guard survives both layers at
        // once, not just whichever one happened to be set.
        //
        // SAFETY: cargo-nextest isolates each test into its own OS process
        // (the same invariant `process.rs`'s `spawn_and_parse_env` relies on),
        // so mutating the process-wide `GIT_CONFIG_GLOBAL` here cannot race
        // with any other test.
        let previous_global = std::env::var_os("GIT_CONFIG_GLOBAL");
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", &hostile_global);
        }
        let diff_result = from_sub.unified_diff(&base, &head, "a.txt");
        let missing_result = from_sub.unified_diff(&base, &head, "missing.txt");
        unsafe {
            match &previous_global {
                Some(v) => std::env::set_var("GIT_CONFIG_GLOBAL", v),
                None => std::env::remove_var("GIT_CONFIG_GLOBAL"),
            }
        }

        let diff = diff_result
            .unwrap()
            .expect("a.txt IS modified by base..head, so the diff must not be None");
        assert!(
            diff.contains("@@"),
            "expected hunk headers when diffing from a subdirectory, got: {diff}"
        );

        // And an untouched path is still None from here, not a false positive.
        assert_eq!(missing_result.unwrap(), None);
    }

    #[test]
    fn read_at_returns_path_missing_for_a_missing_path() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "nope.txt").unwrap(),
            SourceEntry::PathMissing
        );
    }

    #[test]
    fn read_at_distinguishes_blob_and_tree() {
        let dir = seed();
        let p = dir.path();
        std::fs::create_dir_all(p.join("sub")).unwrap();
        std::fs::write(p.join("sub/nested.txt"), "nested\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "add subdirectory"]);
        let repo = GitSourceRepo::new(p);
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap().lookup(),
            SourceObjectLookup::Kind(SourceObjectKind::Blob)
        );
        assert_eq!(repo.read_at(&head, "sub").unwrap(), SourceEntry::Tree);
        // A resolvable head holding nothing at the path is a missing PATH,
        // never a missing commit — the tri-state distinction defect 5 closes.
        assert_eq!(
            repo.read_at(&head, "nope.txt").unwrap(),
            SourceEntry::PathMissing
        );
    }

    /// `git ls-tree`'s pathspec is matched relative to the invoking cwd by
    /// default — exactly the same trap [`unified_diff_argv`] works around —
    /// so `read_at` must keep working when `GitSourceRepo` is rooted
    /// at a subdirectory of the checkout rather than its top level.
    #[test]
    fn read_at_resolves_from_a_subdirectory_of_the_checkout() {
        let dir = seed();
        let top = dir.path();
        std::fs::create_dir_all(top.join("sub")).unwrap();
        std::fs::write(top.join("sub/nested.txt"), "nested\n").unwrap();
        std::fs::create_dir_all(top.join("other")).unwrap();
        std::fs::write(top.join("other/keep.txt"), "x\n").unwrap();
        git(top, &["add", "."]);
        git(top, &["commit", "-m", "add subdirectories"]);
        let repo = GitSourceRepo::new(top.join("other"));
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap().lookup(),
            SourceObjectLookup::Kind(SourceObjectKind::Blob)
        );
        assert_eq!(repo.read_at(&head, "sub").unwrap(), SourceEntry::Tree);
    }

    /// A gitlink (mode 160000) is a tree entry recording another
    /// repository's commit — built by hand via `update-index --cacheinfo` so
    /// this needs no real submodule content or network access, and the
    /// referenced commit is never fetched into this repository's object
    /// database (exactly the real-world shape: a submodule's commits live in
    /// its own separate repository). `git ls-tree` must still resolve the
    /// entry's recorded type (`commit`) straight from the tree object,
    /// without dereferencing into the submodule to look it up.
    #[test]
    fn read_at_reports_a_gitlink() {
        let dir = seed();
        let p = dir.path();
        let fake_submodule_sha = "a".repeat(40);
        git(
            p,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{fake_submodule_sha},vendor/lib"),
            ],
        );
        git(p, &["commit", "-m", "add gitlink"]);
        let repo = GitSourceRepo::new(p);
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "vendor/lib").unwrap(),
            SourceEntry::Gitlink
        );
    }

    /// Defect 2 (AC2), at the adapter level. A diff pathspec is a GLOB by
    /// default, so `a?b.txt` matched the sibling `axb.txt` and returned ITS
    /// hunks — an anchor whose recorded line range and `rdm:src/` permalink
    /// pointed at a file the reviewed range never touched. `git show
    /// <rev>:<path>`, the content read, has always been literal, so the two
    /// reads disagreed about which file was under discussion.
    #[test]
    fn unified_diff_pathspec_is_literal_not_a_glob() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        // The glob-shaped name is committed once and NEVER modified; only its
        // would-be match is.
        std::fs::write(p.join("a?b.txt"), "glob-shaped name\n").unwrap();
        std::fs::write(p.join("axb.txt"), "one\ntwo\nthree\n").unwrap();
        // A filesystem that rejects `?` in a name would make this test pass
        // vacuously, so prove the file exists before relying on it.
        assert!(
            p.join("a?b.txt").exists(),
            "this filesystem rejected '?' in a filename — the glob fixture cannot be built"
        );
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "base"]);
        let repo = GitSourceRepo::new(p);
        let base = repo.rev_parse("HEAD").unwrap().unwrap();
        std::fs::write(p.join("axb.txt"), "one\nTWO\nthree\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "edit axb only"]);
        let head = repo.rev_parse("HEAD").unwrap().unwrap();

        // The control: the file that really changed still produces hunks.
        let real = repo.unified_diff(&base, &head, "axb.txt").unwrap().unwrap();
        assert!(real.contains("@@"), "expected hunks for axb.txt: {real}");

        // The fix: the untouched glob-shaped name returns NONE of them.
        assert_eq!(
            repo.unified_diff(&base, &head, "a?b.txt").unwrap(),
            None,
            "a glob metacharacter in a filename must not anchor into a sibling file's hunks"
        );
    }

    /// Defect 1 (AC1), at the adapter level, covering the layer a FLAG cannot
    /// reach: `GIT_EXTERNAL_DIFF` is read straight from the environment, so
    /// only `git_command`'s `env_remove` closes it. With the driver live, git
    /// would execute the script (firing the marker) and emit no unified diff,
    /// which `derive_change_anchor` reports as "path not touched".
    #[test]
    fn a_configured_external_diff_driver_neither_runs_nor_suppresses_the_diff() {
        let dir = seed();
        let p = dir.path();
        let repo = GitSourceRepo::new(p);
        let base = repo.merge_base("main", "topic").unwrap().unwrap();
        let head = repo.rev_parse("topic").unwrap().unwrap();

        let scratch = TempDir::new().unwrap();
        let marker = scratch.path().join("external-diff-ran");
        let driver = scratch.path().join("driver.sh");
        std::fs::write(
            &driver,
            format!("#!/bin/sh\n: > '{}'\nexit 0\n", marker.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&driver, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        // (a) Configured in the repo's own config, where `--no-ext-diff` is
        //     what overrides it.
        git(p, &["config", "diff.external", driver.to_str().unwrap()]);
        // (b) And via a `.gitattributes` textconv filter, which
        //     `--no-textconv` overrides. Committed so it applies to the diff.
        let textconv_marker = scratch.path().join("textconv-ran");
        let textconv = scratch.path().join("textconv.sh");
        std::fs::write(
            &textconv,
            format!(
                "#!/bin/sh\n: > '{}'\ncat \"$1\"\n",
                textconv_marker.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&textconv, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        git(
            p,
            &[
                "config",
                "diff.hostile.textconv",
                textconv.to_str().unwrap(),
            ],
        );
        std::fs::write(p.join(".gitattributes"), "a.txt diff=hostile\n").unwrap();
        git(p, &["add", ".gitattributes"]);
        git(p, &["commit", "-m", "hostile attributes"]);

        // (c) And through the ENVIRONMENT, the layer no flag can reach.
        //
        // SAFETY: cargo-nextest isolates each test into its own OS process (the
        // same invariant `process.rs`'s `spawn_and_parse_env` relies on), so
        // mutating the process-wide variable here cannot race with any other
        // test. It is restored before the assertions.
        let previous = std::env::var_os("GIT_EXTERNAL_DIFF");
        unsafe {
            std::env::set_var("GIT_EXTERNAL_DIFF", &driver);
        }
        let result = repo.unified_diff(&base, &head, "a.txt");
        unsafe {
            match &previous {
                Some(v) => std::env::set_var("GIT_EXTERNAL_DIFF", v),
                None => std::env::remove_var("GIT_EXTERNAL_DIFF"),
            }
        }

        let diff = result
            .unwrap()
            .expect("a.txt IS modified by base..head, so a configured driver must not hide it");
        assert!(
            diff.contains("@@"),
            "expected real hunk headers, got: {diff}"
        );
        assert!(
            !marker.exists(),
            "the configured external diff driver EXECUTED — rdm's read is not read-only"
        );
        assert!(
            !textconv_marker.exists(),
            "the configured textconv filter EXECUTED — rdm's read is not read-only"
        );
    }

    fn listed(entries: &[(&str, ListedKind)]) -> SourceListing {
        SourceListing::Files(
            entries
                .iter()
                .map(|(path, kind)| ListedFile {
                    path: (*path).to_string(),
                    kind: *kind,
                })
                .collect(),
        )
    }

    #[test]
    fn list_at_reads_the_commit_not_the_working_tree() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::create_dir_all(p.join("docs/deep")).unwrap();
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(p.join("docs/a.md"), "a\n").unwrap();
        std::fs::write(p.join("docs/deep/b.md"), "b\n").unwrap();
        std::fs::write(p.join("src/lib.rs"), "\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "base"]);
        let repo = GitSourceRepo::new(p);
        let commit = repo.rev_parse("HEAD").unwrap().unwrap();

        std::fs::remove_file(p.join("docs/a.md")).unwrap();
        std::fs::write(p.join("docs/staged.md"), "staged\n").unwrap();
        git(p, &["add", "docs/staged.md"]);
        std::fs::write(p.join("docs/new.md"), "untracked\n").unwrap();

        assert_eq!(
            repo.list_at(&commit, "docs").unwrap(),
            listed(&[
                ("docs/a.md", ListedKind::File),
                ("docs/deep/b.md", ListedKind::File),
            ])
        );
    }

    /// `docs/a.md`, a symlink `docs/link` naming `deep`, `docs/deep/b é.md`,
    /// a directory `docs/[x]`, and a submodule `vendor/lib` whose commit is
    /// not in this repository.
    fn every_listed_kind() -> TempDir {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::create_dir_all(p.join("docs/deep")).unwrap();
        std::fs::create_dir_all(p.join("docs/[x]")).unwrap();
        std::fs::write(p.join("docs/a.md"), "a\n").unwrap();
        std::fs::write(p.join("docs/deep/b é.md"), "b\n").unwrap();
        std::fs::write(p.join("docs/[x]/c.md"), "c\n").unwrap();
        git(p, &["add", "-A"]);
        // A symlink is a blob holding its target, recorded by mode: written
        // to the index directly, so the fixture needs no symlink on disk.
        std::fs::write(p.join("target"), "deep").unwrap();
        let blob = git_test_support::git(p, &["hash-object", "-w", "target"]).stdout;
        let blob = String::from_utf8(blob).unwrap().trim().to_string();
        std::fs::remove_file(p.join("target")).unwrap();
        for entry in [
            format!("120000,{blob},docs/link"),
            format!("160000,{},vendor/lib", "a".repeat(40)),
        ] {
            git(p, &["update-index", "--add", "--cacheinfo", &entry]);
        }
        git(p, &["commit", "-m", "every kind"]);
        dir
    }

    #[test]
    fn list_at_reports_symlinks_and_submodules_without_entering_them() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(
            repo.list_at("main", "").unwrap(),
            listed(&[
                ("docs/[x]/c.md", ListedKind::File),
                ("docs/a.md", ListedKind::File),
                ("docs/deep/b é.md", ListedKind::File),
                ("docs/link", ListedKind::Symlink),
                ("vendor/lib", ListedKind::Gitlink),
            ])
        );
        assert_eq!(
            repo.list_at("main", "vendor/").unwrap(),
            listed(&[("vendor/lib", ListedKind::Gitlink)])
        );
        // A directory's name is taken literally, not as a pattern.
        assert_eq!(
            repo.list_at("main", "docs/[x]").unwrap(),
            listed(&[("docs/[x]/c.md", ListedKind::File)])
        );
    }

    #[test]
    fn list_at_tells_its_misses_apart() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path());
        for (rev, path, listing) in [
            ("no-such-rev", "docs", SourceListing::RevMissing),
            ("no-such-rev", "../x", SourceListing::RevMissing),
            ("main", "nope", SourceListing::PathMissing),
            ("main", "docs/a.md/x", SourceListing::PathMissing),
            ("main", "vendor/lib/src", SourceListing::PathMissing),
            ("main", "../x", SourceListing::PathMissing),
            ("main", "docs//deep", SourceListing::PathMissing),
            ("main", "./docs", SourceListing::PathMissing),
            ("main", "/docs", SourceListing::PathMissing),
            ("main", "docs/a.md", SourceListing::NotADirectory),
            ("main", "docs/link", SourceListing::NotADirectory),
            ("main", "vendor/lib", SourceListing::NotADirectory),
        ] {
            assert_eq!(repo.list_at(rev, path).unwrap(), listing, "{rev}:{path}");
        }
    }

    #[test]
    fn list_at_from_a_subdirectory_lists_root_relative_paths() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path().join("docs/deep"));
        assert_eq!(
            repo.list_at("main", "docs/deep").unwrap(),
            listed(&[("docs/deep/b é.md", ListedKind::File)])
        );
        // No invoking-directory-relative reading of a directory.
        assert_eq!(
            repo.list_at("main", "deep").unwrap(),
            SourceListing::PathMissing
        );
    }

    #[test]
    fn list_at_refuses_an_option_shaped_rev() {
        let dir = every_listed_kind();
        assert!(matches!(
            GitSourceRepo::new(dir.path()).list_at("--output=x", "docs"),
            Err(Error::InvalidRevisionInput(value)) if value == "--output=x"
        ));
    }

    /// A commit whose tree this repository does not hold resolves, and cannot
    /// be listed: a failure, not an absent directory.
    #[test]
    fn list_at_fails_when_the_tree_cannot_be_read() {
        let dir = seed();
        let p = dir.path();
        let tree = git_test_support::git(p, &["rev-parse", "HEAD^{tree}"]).stdout;
        let tree = String::from_utf8(tree).unwrap().trim().to_string();
        let object = p.join(".git/objects").join(&tree[..2]).join(&tree[2..]);
        std::fs::remove_file(object).unwrap();
        let repo = GitSourceRepo::new(p);
        for dir in ["", "docs"] {
            assert!(
                matches!(repo.list_at("HEAD", dir), Err(Error::Git(_))),
                "{dir:?}"
            );
        }
    }

    /// Defect 5, at the adapter level: a revision this checkout cannot resolve
    /// and a path absent at a resolvable revision are DIFFERENT answers. Both
    /// used to be `Ok(None)`, so every caller reported the path as missing.
    #[test]
    fn read_at_distinguishes_a_missing_rev_from_a_missing_path() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        let absent = "0".repeat(40);
        assert_eq!(repo.rev_parse(&absent).unwrap(), None, "fixture sanity");

        assert_eq!(
            repo.read_at(&absent, "a.txt").unwrap(),
            SourceEntry::RevMissing,
            "a commit this checkout does not have is a missing COMMIT"
        );
        assert_eq!(
            repo.read_at(&head, "nope.txt").unwrap(),
            SourceEntry::PathMissing,
            "a resolvable commit holding nothing at the path is a missing PATH"
        );
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap().lookup(),
            SourceObjectLookup::Kind(SourceObjectKind::Blob)
        );
    }

    /// `location()` is what lets core name the checkout it consulted in
    /// `ChangeHeadNotInSource` without the CLI re-composing the message.
    #[test]
    fn location_names_the_root_the_repository_was_read_from() {
        let dir = TempDir::new().unwrap();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(repo.location(), Some(dir.path().display().to_string()));
    }

    #[test]
    fn reading_never_mutates_the_repository() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let before_head = repo.rev_parse("HEAD").unwrap().unwrap();
        let porcelain = |dir: &Path| git_test_support::git(dir, &["status", "--porcelain"]).stdout;
        let status_before = porcelain(dir.path());

        let base = repo.merge_base("main", "topic").unwrap().unwrap();
        let _ = repo.read_at(&before_head, "a.txt").unwrap();
        let _ = repo.read_at("main", ".").unwrap();
        let _ = repo.list_at("main", "").unwrap();
        let _ = repo.unified_diff(&base, &before_head, "a.txt").unwrap();
        let _ = repo.current_branch().unwrap();
        let _ = repo.location();

        assert_eq!(repo.rev_parse("HEAD").unwrap().unwrap(), before_head);
        let status_after = porcelain(dir.path());
        assert_eq!(status_before, status_after);
    }
    #[test]
    fn revision_boundaries_are_command_specific() {
        assert_eq!(
            rev_parse_argv("HEAD"),
            [
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                "HEAD^{commit}"
            ]
        );
        assert_eq!(
            merge_base_argv("main", "topic"),
            ["merge-base", "--", "main", "topic"]
        );
        assert_eq!(
            unified_diff_argv("base", "head", "a.txt"),
            [
                "diff",
                "--unified=0",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-relative",
                "--end-of-options",
                "base..head",
                "--",
                ":(top,literal)a.txt"
            ]
        );
        assert_eq!(
            ls_tree_kind_argv("head", "a.txt"),
            [
                "ls-tree",
                "--full-tree",
                "--end-of-options",
                "head",
                "--",
                "a.txt"
            ]
        );
        assert_eq!(
            ls_tree_kind_argv("head", "./a.txt"),
            ["ls-tree", "--end-of-options", "head", "--", "./a.txt"]
        );
        assert_eq!(
            ls_tree_kind_argv("head", "../a.txt"),
            ["ls-tree", "--end-of-options", "head", "--", "../a.txt"]
        );
        assert_eq!(
            blob_at_argv("head", "a.txt"),
            ["show", "--end-of-options", "head:a.txt", "--"]
        );
        assert_eq!(
            object_name_argv("head", "src/dir"),
            [
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                "head:src/dir"
            ]
        );
    }

    #[test]
    fn hostile_revision_operands_never_create_or_overwrite_files() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let outside = TempDir::new().unwrap();
        for preexisting in [false, true] {
            let output = outside.path().join("output");
            // Include the names produced by the old show/range concatenation.
            let sentinels = [
                output.clone(),
                outside.path().join("output:a.txt"),
                outside.path().join("output..HEAD"),
            ];
            for path in &sentinels {
                if preexisting {
                    std::fs::write(path, b"protected sentinel").unwrap();
                }
            }
            let attack = format!("--output={}", output.display());
            for operand in [attack.as_str(), "--all", "--help", "-p", "--"] {
                let results: [rdm_core::error::Result<Option<String>>; 5] = [
                    repo.rev_parse(operand).map_err(Into::into),
                    repo.merge_base(operand, "HEAD").map_err(Into::into),
                    repo.merge_base("HEAD", operand).map_err(Into::into),
                    repo.unified_diff(operand, "HEAD", "a.txt")
                        .map_err(Into::into),
                    repo.unified_diff("HEAD", operand, "a.txt")
                        .map_err(Into::into),
                ];
                for path in &sentinels {
                    if preexisting {
                        assert_eq!(std::fs::read(path).unwrap(), b"protected sentinel");
                    } else {
                        assert!(!path.exists(), "unexpected output at {}", path.display());
                    }
                }
                for result in results {
                    assert!(
                        matches!(result, Err(rdm_core::error::Error::InvalidChangeRevisionInput(value)) if value == operand)
                    );
                }
                assert!(matches!(
                    repo.read_at(operand, "a.txt"),
                    Err(Error::InvalidRevisionInput(value)) if value == operand
                ));
            }
        }
        // Invalid operands must be rejected even if a subprocess could not run
        // in this root, including when the invalid operand is second.
        let missing = GitSourceRepo::new(outside.path().join("absent"));
        assert!(matches!(
            missing.unified_diff("HEAD", "--output=x", "a.txt"),
            Err(Error::InvalidRevisionInput(_))
        ));
        assert!(matches!(
            missing
                .merge_base("HEAD", "--all")
                .map_err(rdm_core::error::Error::from),
            Err(rdm_core::error::Error::InvalidChangeRevisionInput(_))
        ));
    }

    #[test]
    fn object_resolution_requires_commits_and_peels_annotated_tags() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        git(
            dir.path(),
            &["tag", "-a", "release", "-m", "release", "HEAD"],
        );
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(repo.rev_parse("release").unwrap(), Some(head.clone()));
        assert_eq!(
            repo.read_at("release", "a.txt").unwrap(),
            repo.read_at(&head, "a.txt").unwrap()
        );
        assert!(
            repo.unified_diff("main", "release", "a.txt")
                .unwrap()
                .is_some()
        );
        for expression in ["HEAD^{tree}", "HEAD:a.txt"] {
            let output = git_test_support::git(dir.path(), &["rev-parse", expression]);
            let oid = String::from_utf8(output.stdout).unwrap().trim().to_string();
            assert_eq!(oid.len(), 40);
            for rev in [
                oid.as_str(),
                expression,
                "ffffffffffffffffffffffffffffffffffffffff",
            ] {
                assert_eq!(repo.rev_parse(rev).unwrap(), None);
                assert_eq!(repo.read_at(rev, "a.txt").unwrap(), SourceEntry::RevMissing);
                assert_eq!(repo.unified_diff(rev, "HEAD", "a.txt").unwrap(), None);
                assert_eq!(repo.unified_diff("main", rev, "a.txt").unwrap(), None);
            }
            let tag = if expression.contains("tree") {
                "tree-tag"
            } else {
                "blob-tag"
            };
            git(dir.path(), &["tag", "-a", tag, "-m", tag, &oid]);
            assert_eq!(repo.rev_parse(tag).unwrap(), None);
            assert_eq!(repo.read_at(tag, "a.txt").unwrap(), SourceEntry::RevMissing);
        }
    }

    /// A repository holding one of every entry kind, with `main` checked
    /// out: `src/lib.rs`, `src/dir/a.rs`, a non-UTF-8 `bin.dat`, a file
    /// literally named `src/a*.rs`, `gone.rs`, a file `turned`, and a gitlink
    /// `vendor/lib`. `topic` edits `src/lib.rs`, deletes `gone.rs`, and turns
    /// `turned` into a directory.
    fn entry_kinds() -> TempDir {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::create_dir_all(p.join("src/dir")).unwrap();
        std::fs::write(p.join("src/lib.rs"), "fn lib() {}\n").unwrap();
        std::fs::write(p.join("src/dir/a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(p.join("bin.dat"), [0x00_u8, 0xff]).unwrap();
        std::fs::write(p.join("src/a*.rs"), "glob\n").unwrap();
        std::fs::write(p.join("gone.rs"), "gone\n").unwrap();
        std::fs::write(p.join("turned"), "turned\n").unwrap();
        git(p, &["add", "-A"]);
        git(
            p,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{},vendor/lib", "a".repeat(40)),
            ],
        );
        git(p, &["commit", "-m", "base"]);
        git(p, &["checkout", "-b", "topic"]);
        std::fs::write(p.join("src/lib.rs"), "fn lib() { changed }\n").unwrap();
        git(p, &["rm", "-q", "gone.rs", "turned"]);
        std::fs::create_dir_all(p.join("turned")).unwrap();
        std::fs::write(p.join("turned/inner"), "inner\n").unwrap();
        git(p, &["add", "src/lib.rs", "turned/inner"]);
        git(p, &["commit", "-m", "topic"]);
        git(p, &["checkout", "main"]);
        dir
    }

    #[test]
    fn read_at_reports_every_entry_kind_and_both_misses() {
        let dir = entry_kinds();
        let absent = "0".repeat(40);
        for root in [dir.path().to_path_buf(), dir.path().join("src")] {
            let repo = GitSourceRepo::new(&root);
            let at = |rev: &str, path: &str| repo.read_at(rev, path).unwrap();
            assert_eq!(
                at("main", "src/lib.rs"),
                SourceEntry::Blob(b"fn lib() {}\n".to_vec())
            );
            assert_eq!(
                at("topic", "src/lib.rs"),
                SourceEntry::Blob(b"fn lib() { changed }\n".to_vec())
            );
            assert_eq!(at("main", "bin.dat"), SourceEntry::Blob(vec![0x00, 0xff]));
            assert_eq!(
                at("main", "src/a*.rs"),
                SourceEntry::Blob(b"glob\n".to_vec())
            );
            assert_eq!(at("main", "src/dir"), SourceEntry::Tree);
            assert_eq!(at("topic", "turned"), SourceEntry::Tree);
            assert_eq!(at("main", "vendor/lib"), SourceEntry::Gitlink);
            assert_eq!(at("main", "never.rs"), SourceEntry::PathMissing);
            assert_eq!(at("topic", "gone.rs"), SourceEntry::PathMissing);
            assert_eq!(at(&absent, "src/lib.rs"), SourceEntry::RevMissing);
            assert_eq!(at("no-such-branch", "src/lib.rs"), SourceEntry::RevMissing);
            assert!(matches!(
                repo.read_at("--output=x", "src/lib.rs"),
                Err(Error::InvalidRevisionInput(value)) if value == "--output=x"
            ));
        }
    }

    /// `<commit>:<path>` resolves a `./` or `../` prefix against the
    /// directory the repository is rooted at, so the classification must
    /// too: both halves of the read agree about which entry is meant.
    #[test]
    fn read_at_resolves_dot_relative_paths_against_its_working_directory() {
        let dir = entry_kinds();
        let repo = GitSourceRepo::new(dir.path().join("src"));
        assert_eq!(
            repo.read_at("main", "./dir/a.rs").unwrap(),
            SourceEntry::Blob(b"fn a() {}\n".to_vec())
        );
        assert_eq!(
            repo.read_at("main", "../src/lib.rs").unwrap(),
            SourceEntry::Blob(b"fn lib() {}\n".to_vec())
        );
        assert_eq!(repo.read_at("main", "./dir").unwrap(), SourceEntry::Tree);
        assert_eq!(
            repo.read_at("main", "./src/lib.rs").unwrap(),
            SourceEntry::PathMissing
        );
        let from_root = GitSourceRepo::new(dir.path());
        assert_eq!(
            from_root.read_at("main", "./src/lib.rs").unwrap(),
            SourceEntry::Blob(b"fn lib() {}\n".to_vec())
        );
        assert_eq!(
            from_root.read_at("main", "../src/lib.rs").unwrap(),
            SourceEntry::PathMissing
        );
    }

    /// Without the trailing `--`, `git show` reads a glob-shaped spelling it
    /// cannot resolve as a pathspec and exits 0 with no output.
    #[test]
    fn read_at_never_reads_a_spelling_as_a_pathspec() {
        let dir = entry_kinds();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(
            repo.read_at("main", "src//a*.rs").unwrap(),
            SourceEntry::PathMissing
        );
        assert_eq!(
            repo.read_at("main", "nope*.rs").unwrap(),
            SourceEntry::PathMissing
        );
        assert_eq!(
            repo.read_at("main", "src/a?.rs").unwrap(),
            SourceEntry::PathMissing
        );
    }

    /// A directory or submodule is held to the object-name syntax a file is
    /// read by: `ls-tree` finds `src//dir` and `vendor//lib`, but
    /// `<commit>:<path>` does not, so they are missing — as a file spelled
    /// `src//lib.rs` is. A `./` or `../` prefix still resolves against the
    /// directory the repository is rooted at.
    #[test]
    fn read_at_holds_directory_and_submodule_spellings_to_object_name_syntax() {
        let dir = entry_kinds();
        for root in [dir.path().to_path_buf(), dir.path().join("src")] {
            let repo = GitSourceRepo::new(&root);
            let at = |path: &str| repo.read_at("main", path).unwrap();
            for path in [
                "src//dir",
                "src/./dir",
                "src//dir/",
                "vendor//lib",
                "vendor/./lib",
                "vendor/lib/",
            ] {
                assert_eq!(at(path), SourceEntry::PathMissing, "{path}");
            }
            assert_eq!(at("src/dir"), SourceEntry::Tree);
            assert_eq!(at("vendor/lib"), SourceEntry::Gitlink);
            // A trailing-slash directory is classified by its first entry.
            assert_eq!(at("vendor/"), SourceEntry::Gitlink);
        }
        let from_src = GitSourceRepo::new(dir.path().join("src"));
        let at = |path: &str| from_src.read_at("main", path).unwrap();
        assert_eq!(at("./dir"), SourceEntry::Tree);
        assert_eq!(at("../src/dir"), SourceEntry::Tree);
        assert_eq!(at("../vendor/lib"), SourceEntry::Gitlink);
        assert_eq!(at("./src/dir"), SourceEntry::PathMissing);
        // Object-name syntax normalises a dot-relative spelling, so it is
        // found wherever it resolves.
        assert_eq!(at("../src//dir"), SourceEntry::Tree);
        let from_root = GitSourceRepo::new(dir.path());
        assert_eq!(
            from_root.read_at("main", "./src//dir").unwrap(),
            SourceEntry::Tree
        );
    }
}
