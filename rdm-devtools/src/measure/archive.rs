//! `rdm-measure archive-transcripts`: an add-only copy of every session that
//! holds Workflow runs, so transcripts outlive `~/.claude/projects`' cleanup.
//!
//! A *session with workflow runs* is a `<from>/<slug>/<sid>/` directory whose
//! `workflows/` holds at least one `wf_*.json` sidecar. Archiving it copies
//! every regular file under `<sid>/` (sidecars, `subagents/`, `tool-results/`,
//! …) and the sibling main transcript `<slug>/<sid>.jsonl`, each to the same
//! relative path under `--to`, so the archive is itself a valid `--root` for
//! the miners. Symlinks are never followed (they are counted instead).
//!
//! **Add-only.** A destination that already exists is never opened for
//! writing, truncated, renamed over or removed: it is counted as kept (and as
//! differing when its size no longer matches the source, as for a session
//! that was still running at the previous archive). A new file is copied to
//! `<dest>.archive-partial` and published with a hard link, which fails
//! rather than replace an existing file; the partial file is then removed.
//! Nothing else under `--to` is ever deleted, so a session cleaned out of the
//! projects root survives in the archive.
//!
//! **Exclusion.** `--exclude-project-slug` prefixes drop matching project
//! directories (their `--worktrees-` slugs share the prefix) before they are
//! opened, and drop a session in a kept project when any of its runs records
//! an `args.source` that slugifies to an excluded prefix.
//!
//! Projects, sessions and files are walked in sorted order.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::sidecar::{SlugFilter, io_message, locate_session_dirs_in, recorded_source, slugify};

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
    /// Files already archived, left untouched.
    pub kept: usize,
    /// Of `kept`, those whose size differs from the source.
    pub kept_differing: usize,
    /// Project directories skipped by `--exclude-project-slug`.
    pub excluded_projects: usize,
    /// Sessions skipped because a run's recorded source is excluded.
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

/// Copies `src` to `dest` unless `dest` exists.
fn copy_add_only(src: &Path, dest: &Path, summary: &mut ArchiveSummary) -> Result<(), String> {
    let src_meta = fs::metadata(src).map_err(|e| err_at("cannot read", src, &e))?;
    let keep = |dest_meta: &fs::Metadata, summary: &mut ArchiveSummary| {
        summary.kept += 1;
        if dest_meta.len() != src_meta.len() {
            summary.kept_differing += 1;
        }
    };
    match fs::symlink_metadata(dest) {
        Ok(m) => {
            keep(&m, summary);
            return Ok(());
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(err_at("cannot inspect", dest, &e)),
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| err_at("cannot create", parent, &e))?;
    }
    let mut partial = dest.as_os_str().to_owned();
    partial.push(PARTIAL_SUFFIX);
    let partial = PathBuf::from(partial);
    match fs::remove_file(&partial) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(err_at("cannot remove stale", &partial, &e)),
    }
    {
        let mut input = fs::File::open(src).map_err(|e| err_at("cannot read", src, &e))?;
        let mut output =
            fs::File::create_new(&partial).map_err(|e| err_at("cannot create", &partial, &e))?;
        io::copy(&mut input, &mut output).map_err(|e| err_at("cannot copy", src, &e))?;
        if let Ok(mtime) = src_meta.modified() {
            output
                .set_modified(mtime)
                .map_err(|e| err_at("cannot set the mtime of", &partial, &e))?;
        }
    }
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
/// `dest`, add-only, never following a symlink.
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
            copy_add_only(&path, &target, summary)?;
        }
    }
    Ok(())
}

/// Archives every session with workflow runs under `opts.from` into
/// `opts.to`.
///
/// # Errors
///
/// When the roots are the same or nested, a root or a kept project directory
/// cannot be read, or a file cannot be copied.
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
    fs::create_dir_all(&to).map_err(|e| err_at("cannot create --to", &opts.to, &e))?;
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
    for session in locate_session_dirs_in(&from, &filter)? {
        let runs = sidecars(&session.session_dir);
        if runs.is_empty() {
            continue;
        }
        if runs
            .iter()
            .filter_map(|r| recorded_source(r))
            .any(|src| filter.excludes(&slugify(&src)))
        {
            summary.excluded_sessions += 1;
            continue;
        }
        let dest_project = to.join(&session.project_slug);
        let dest_session = dest_project.join(&session.session_id);
        if fs::symlink_metadata(&dest_session).is_ok() {
            summary.sessions_present += 1;
        } else {
            summary.sessions_new += 1;
        }
        copy_tree(&session.session_dir, &dest_session, &mut summary)?;
        let main_name = format!("{}.jsonl", session.session_id);
        let main = from.join(&session.project_slug).join(&main_name);
        match fs::symlink_metadata(&main) {
            Ok(m) if m.file_type().is_symlink() => summary.skipped_symlinks += 1,
            Ok(m) if m.is_file() => {
                copy_add_only(&main, &dest_project.join(&main_name), &mut summary)?
            }
            _ => {}
        }
    }
    Ok(summary)
}

/// The stderr summary line.
pub fn summary_line(s: &ArchiveSummary) -> String {
    format!(
        "archive-transcripts: sessionsNew={} sessionsPresent={} filesCopied={} kept={} keptDiffering={} excludedProjects={} excludedSessions={} skippedSymlinks={}",
        s.sessions_new,
        s.sessions_present,
        s.files_copied,
        s.kept,
        s.kept_differing,
        s.excluded_projects,
        s.excluded_sessions,
        s.skipped_symlinks
    )
}
