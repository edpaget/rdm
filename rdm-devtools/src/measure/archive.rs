//! `rdm-measure archive-transcripts`: a durable copy of the sessions under
//! `~/.claude/projects`, so transcripts outlive its cleanup.
//!
//! By default a session is archived when it *holds Workflow runs*: it is a
//! `<from>/<slug>/<sid>/` directory whose `workflows/` holds at least one
//! `wf_*.json` sidecar. With `--all-sessions` it is any `<slug>/<sid>.jsonl`,
//! or a `<slug>/<sid>/` holding `workflows/` or `subagents/` (so a project's
//! `memory/` is no session). Archiving one copies every regular file under
//! `<sid>/` (sidecars, `subagents/`, `tool-results/`, …) and the sibling main
//! transcript `<slug>/<sid>.jsonl`, each to the same relative path under
//! `--to`, so the archive is itself a valid `--root` for the miners. Symlinks
//! are never followed (they are counted instead).
//!
//! **Nothing archived is lost.** Nothing under `--to` is ever deleted, so a
//! session cleaned out of the projects root survives in the archive, and an
//! archived file is replaced in one case only: the source is longer and
//! starts with exactly the archived bytes, as for a transcript that was still
//! being written at the previous archive. It is then counted as updated. Any
//! other existing destination is never opened for writing, truncated or
//! renamed over: it is counted as kept, and as differing when its size does
//! not match the source.
//!
//! Every file is staged in `<dest>.archive-partial`. A new one is published
//! with a hard link, which fails rather than replace an existing file. A
//! grown one is compared with the archived bytes while it is staged, so what
//! was compared is what is published, and is then renamed over them.
//!
//! **Only the owner can read what it writes.** A transcript holds whatever its
//! session read, so on Unix every file is staged with mode 0600, whatever the
//! source and the umask allow, and every directory is created with 0700. The
//! mode of anything already in the archive is left as it is.
//!
//! **Exclusion.** `--exclude-project-slug` prefixes drop matching project
//! directories (their `--worktrees-` slugs share the prefix) before they are
//! opened, and drop a session in a kept project when any of its runs records
//! an `args.source` that slugifies to an excluded prefix. A session without
//! runs is dropped when a line of its main transcript has such a `cwd`.
//!
//! Projects, sessions and files are walked in sorted order.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, BufRead as _};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::sidecar::{
    SessionDir, SlugFilter, io_message, kept_projects, locate_session_dirs_in, recorded_source,
    slugify,
};

/// The suffix of the temporary file a new archive file is staged in.
pub const PARTIAL_SUFFIX: &str = ".archive-partial";

/// Archive options.
#[derive(Debug, Clone, Default)]
pub struct ArchiveOptions {
    /// The projects root.
    pub from: PathBuf,
    /// The archive root (created if absent).
    pub to: PathBuf,
    /// Project-slug prefixes to exclude.
    pub exclude: Vec<String>,
    /// Also archive the sessions that hold no Workflow run.
    pub all_sessions: bool,
}

/// What one archive pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchiveSummary {
    /// Sessions archived for the first time.
    pub sessions_new: usize,
    /// Sessions already present in the archive (new files may be added).
    pub sessions_present: usize,
    /// Files copied.
    pub files_copied: usize,
    /// Archived files brought up to date with a source that had grown.
    pub files_updated: usize,
    /// Files already archived, left untouched.
    pub kept: usize,
    /// Of `kept`, those whose size differs from the source.
    pub kept_differing: usize,
    /// Project directories skipped by `--exclude-project-slug`.
    pub excluded_projects: usize,
    /// Sessions skipped because a run's recorded source, or the working
    /// directory of a session without runs, is excluded.
    pub excluded_sessions: usize,
    /// Symlinks not followed.
    pub skipped_symlinks: usize,
}

fn err_at(what: &str, path: &Path, e: &io::Error) -> String {
    format!("{what} \"{}\": {}", path.display(), io_message(e))
}

/// `path` made absolute and canonical, resolving a not-yet-existing tail
/// through its nearest existing ancestor.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(path).map_err(|e| err_at("cannot resolve", path, &e))?;
    let mut existing = abs.as_path();
    let mut tail = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize() {
            return Ok(tail
                .iter()
                .rev()
                .fold(canonical, |acc: PathBuf, part| acc.join(part)));
        }
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_owned());
                existing = parent;
            }
            _ => return Err(format!("cannot resolve \"{}\"", path.display())),
        }
    }
}

fn sorted_entries(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    Ok(entries)
}

/// The session's `workflows/wf_*.json` sidecars, sorted.
fn sidecars(session_dir: &Path) -> Vec<PathBuf> {
    sorted_entries(&session_dir.join("workflows"))
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("wf_")
                && name.ends_with(".json")
                && e.file_type().is_ok_and(|t| t.is_file())
        })
        .map(|e| e.path())
        .collect()
}

/// The sessions of every project `filter` keeps, with Workflow runs or
/// without: each `<sid>.jsonl`, and each `<sid>/` holding `workflows/` or
/// `subagents/`.
fn locate_all_sessions(root: &Path, filter: &SlugFilter) -> Result<Vec<SessionDir>, String> {
    let mut sessions = Vec::new();
    for (project_slug, children) in kept_projects(root, filter)? {
        let ids: BTreeSet<String> = children
            .iter()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let kind = entry.file_type().ok()?;
                if kind.is_file() {
                    name.strip_suffix(".jsonl").map(str::to_owned)
                } else {
                    let holds = |sub: &str| entry.path().join(sub).is_dir();
                    (kind.is_dir() && (holds("workflows") || holds("subagents"))).then_some(name)
                }
            })
            .collect();
        let project = root.join(&project_slug);
        sessions.extend(ids.into_iter().map(|session_id| SessionDir {
            project_slug: project_slug.clone(),
            session_dir: project.join(&session_id),
            session_id,
        }));
    }
    Ok(sessions)
}

/// Whether a line of the main transcript `main` has a `cwd` that `filter`
/// excludes. A line that is not a JSON object with a `cwd` string is passed
/// over, and a transcript that does not exist has no such line.
fn worked_in_excluded(main: &Path, filter: &SlugFilter) -> Result<bool, String> {
    #[derive(Deserialize)]
    struct Line {
        cwd: String,
    }
    let file = match fs::File::open(main) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(err_at("cannot read", main, &e)),
    };
    for line in io::BufReader::new(file).split(b'\n') {
        let line = line.map_err(|e| err_at("cannot read", main, &e))?;
        if serde_json::from_slice::<Line>(&line).is_ok_and(|l| filter.excludes(&slugify(&l.cwd))) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Copies into `output` as many bytes of `input` as `archived` holds, as long
/// as they are the same bytes; whether they all were.
fn copy_same_prefix(
    input: &mut impl io::Read,
    archived: &mut impl io::Read,
    output: &mut impl io::Write,
) -> io::Result<bool> {
    let (mut old, mut new) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    loop {
        let n = archived.read(&mut old)?;
        if n == 0 {
            return Ok(true);
        }
        match input.read_exact(&mut new[..n]) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
        }
        if old[..n] != new[..n] {
            return Ok(false);
        }
        output.write_all(&new[..n])?;
    }
}

/// Creates directory `dir`, and any missing one above it, open to its owner
/// only. One that exists keeps its mode.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Creates file `path`, which must not exist, open to its owner only.
fn create_private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Creates the file `dest` is staged in, dropping one an earlier pass left.
fn create_partial(dest: &Path) -> Result<(PathBuf, fs::File), String> {
    let mut partial = dest.as_os_str().to_owned();
    partial.push(PARTIAL_SUFFIX);
    let partial = PathBuf::from(partial);
    match fs::remove_file(&partial) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(err_at("cannot remove stale", &partial, &e)),
    }
    // docs/guides/refuter-benchmark.md#1-archive-the-transcripts: the
    // staged file becomes the archived one, so its mode is set as it is
    // created, before it holds anything.
    let file = create_private_file(&partial).map_err(|e| err_at("cannot create", &partial, &e))?;
    Ok((partial, file))
}

/// Copies the rest of `input` into `output` and gives it the mtime of
/// `src_meta`.
fn finish_copy(
    input: &mut fs::File,
    output: &mut fs::File,
    src: &Path,
    src_meta: &fs::Metadata,
) -> Result<(), String> {
    io::copy(input, output).map_err(|e| err_at("cannot copy", src, &e))?;
    if let Ok(mtime) = src_meta.modified() {
        output
            .set_modified(mtime)
            .map_err(|e| err_at("cannot set the mtime of the copy of", src, &e))?;
    }
    Ok(())
}

/// Replaces the archived file `dest` with `src` when `src` starts with the
/// archived bytes; whether it did.
fn extend_archived(src: &Path, src_meta: &fs::Metadata, dest: &Path) -> Result<bool, String> {
    let mut input = fs::File::open(src).map_err(|e| err_at("cannot read", src, &e))?;
    let mut archived = fs::File::open(dest).map_err(|e| err_at("cannot read", dest, &e))?;
    let (partial, mut output) = create_partial(dest)?;
    if !copy_same_prefix(&mut input, &mut archived, &mut output)
        .map_err(|e| err_at("cannot copy", src, &e))?
    {
        fs::remove_file(&partial).map_err(|e| err_at("cannot remove", &partial, &e))?;
        return Ok(false);
    }
    finish_copy(&mut input, &mut output, src, src_meta)?;
    // The rename replaces what may be the only other copy, so these bytes
    // must reach the disk before it does.
    output
        .sync_all()
        .map_err(|e| err_at("cannot write", &partial, &e))?;
    fs::rename(&partial, dest).map_err(|e| err_at("cannot publish", dest, &e))?;
    Ok(true)
}

/// Archives `src` as `dest`: copies it when `dest` does not exist, replaces a
/// `dest` that `src` extends, and leaves any other `dest` alone.
fn archive_file(src: &Path, dest: &Path, summary: &mut ArchiveSummary) -> Result<(), String> {
    let src_meta = fs::metadata(src).map_err(|e| err_at("cannot read", src, &e))?;
    let keep = |dest_meta: &fs::Metadata, summary: &mut ArchiveSummary| {
        summary.kept += 1;
        if dest_meta.len() != src_meta.len() {
            summary.kept_differing += 1;
        }
    };
    match fs::symlink_metadata(dest) {
        Ok(m) => {
            // docs/guides/refuter-benchmark.md#1-archive-the-transcripts:
            // a grown source replaces the archived file. Its length only makes it a
            // candidate; the bytes, compared as they are copied, decide.
            let grown = m.is_file() && m.len() < src_meta.len();
            if grown && extend_archived(src, &src_meta, dest)? {
                summary.files_updated += 1;
            } else {
                keep(&m, summary);
            }
            return Ok(());
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(err_at("cannot inspect", dest, &e)),
    }
    if let Some(parent) = dest.parent() {
        create_private_dir(parent).map_err(|e| err_at("cannot create", parent, &e))?;
    }
    let mut input = fs::File::open(src).map_err(|e| err_at("cannot read", src, &e))?;
    let (partial, mut output) = create_partial(dest)?;
    finish_copy(&mut input, &mut output, src, &src_meta)?;
    let linked = fs::hard_link(&partial, dest);
    let removed = fs::remove_file(&partial);
    match linked {
        Ok(()) => summary.files_copied += 1,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let m = fs::symlink_metadata(dest).map_err(|e| err_at("cannot inspect", dest, &e))?;
            keep(&m, summary);
        }
        Err(e) => return Err(err_at("cannot publish", dest, &e)),
    }
    removed.map_err(|e| err_at("cannot remove", &partial, &e))
}

/// Copies every regular file under `src` to the same relative path under
/// `dest`, as [`archive_file`] does, never following a symlink.
fn copy_tree(src: &Path, dest: &Path, summary: &mut ArchiveSummary) -> Result<(), String> {
    for entry in sorted_entries(src).map_err(|e| err_at("cannot read", src, &e))? {
        let path = entry.path();
        let target = dest.join(entry.file_name());
        let kind = fs::symlink_metadata(&path)
            .map_err(|e| err_at("cannot inspect", &path, &e))?
            .file_type();
        if kind.is_symlink() {
            summary.skipped_symlinks += 1;
        } else if kind.is_dir() {
            copy_tree(&path, &target, summary)?;
        } else if kind.is_file() {
            archive_file(&path, &target, summary)?;
        }
    }
    Ok(())
}

/// Archives the sessions under `opts.from` into `opts.to`: those with
/// workflow runs, or every one with `opts.all_sessions`.
///
/// # Errors
///
/// - The roots are the same or nested.
/// - `opts.from`, or a project directory under it that is kept, cannot be
///   read, or `opts.to` cannot be resolved or created.
/// - With `opts.all_sessions` and `opts.exclude`, the main transcript of a
///   session without runs exists but cannot be read to tell where the session
///   worked.
/// - A file or directory of an archived session cannot be read, or cannot be
///   written to the archive.
pub fn archive(opts: &ArchiveOptions) -> Result<ArchiveSummary, String> {
    let from = opts
        .from
        .canonicalize()
        .map_err(|e| err_at("cannot read --from", &opts.from, &e))?;
    let to = resolve(&opts.to)?;
    if to == from || to.starts_with(&from) || from.starts_with(&to) {
        return Err(format!(
            "--to \"{}\" and --from \"{}\" must not be the same directory or inside one another",
            opts.to.display(),
            opts.from.display()
        ));
    }
    create_private_dir(&to).map_err(|e| err_at("cannot create --to", &opts.to, &e))?;
    let filter = SlugFilter {
        include: Vec::new(),
        exclude: opts.exclude.clone(),
    };
    let mut summary = ArchiveSummary {
        excluded_projects: sorted_entries(&from)
            .map_err(|e| err_at("cannot read --from", &opts.from, &e))?
            .iter()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && filter.excludes(&e.file_name().to_string_lossy())
            })
            .count(),
        ..ArchiveSummary::default()
    };
    let sessions = if opts.all_sessions {
        locate_all_sessions(&from, &filter)?
    } else {
        locate_session_dirs_in(&from, &filter)?
    };
    for session in sessions {
        let runs = sidecars(&session.session_dir);
        if runs.is_empty() && !opts.all_sessions {
            continue;
        }
        let main_name = format!("{}.jsonl", session.session_id);
        let main = from.join(&session.project_slug).join(&main_name);
        // docs/guides/refuter-benchmark.md#1-archive-the-transcripts: a run
        // names the checkout it read; without a run, only the lines' `cwd` tells.
        let excluded = if filter.exclude.is_empty() {
            false
        } else if runs.is_empty() {
            worked_in_excluded(&main, &filter)?
        } else {
            runs.iter()
                .filter_map(|r| recorded_source(r))
                .any(|src| filter.excludes(&slugify(&src)))
        };
        if excluded {
            summary.excluded_sessions += 1;
            continue;
        }
        let dest_project = to.join(&session.project_slug);
        let dest_session = dest_project.join(&session.session_id);
        let dest_main = dest_project.join(&main_name);
        if [&dest_session, &dest_main]
            .iter()
            .any(|p| fs::symlink_metadata(p).is_ok())
        {
            summary.sessions_present += 1;
        } else {
            summary.sessions_new += 1;
        }
        // Without a run, the main transcript may be all there is.
        if fs::symlink_metadata(&session.session_dir).is_ok_and(|m| m.is_dir()) {
            copy_tree(&session.session_dir, &dest_session, &mut summary)?;
        }
        match fs::symlink_metadata(&main) {
            Ok(m) if m.file_type().is_symlink() => summary.skipped_symlinks += 1,
            Ok(m) if m.is_file() => archive_file(&main, &dest_main, &mut summary)?,
            _ => {}
        }
    }
    Ok(summary)
}

/// The stderr summary line.
pub fn summary_line(s: &ArchiveSummary) -> String {
    format!(
        "archive-transcripts: sessionsNew={} sessionsPresent={} filesCopied={} filesUpdated={} kept={} keptDiffering={} excludedProjects={} excludedSessions={} skippedSymlinks={}",
        s.sessions_new,
        s.sessions_present,
        s.files_copied,
        s.files_updated,
        s.kept,
        s.kept_differing,
        s.excluded_projects,
        s.excluded_sessions,
        s.skipped_symlinks
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn a_file_is_owner_only_from_the_moment_it_is_staged() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("s1.jsonl");
        // One that an earlier pass left is not written into.
        let stale = dir.path().join(format!("s1.jsonl{PARTIAL_SUFFIX}"));
        fs::write(&stale, "stale").unwrap();
        fs::set_permissions(&stale, fs::Permissions::from_mode(0o644)).unwrap();
        let (partial, file) = create_partial(&dest).unwrap();
        assert_eq!(partial, stale);
        let meta = file.metadata().unwrap();
        assert_eq!((meta.permissions().mode() & 0o777, meta.len()), (0o600, 0));
    }
}
