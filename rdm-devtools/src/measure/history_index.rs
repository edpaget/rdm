//! `rdm-measure history-index`: what the index of last commits costs.
//!
//! [`measure`] writes a made-up history into a temporary git repo with one
//! `git fast-import`, the same one for the same options, and checks its files
//! out. It then keeps a [`HistoryIndex`] over the repo, as `rdm serve` does,
//! and times the first walk, the first read after each of some new commits,
//! and reads of every document while HEAD stands still. Every answer is
//! checked, so a figure is never of a wrong one.
//!
//! Nothing of the caller's is written, and the history is made without their
//! git configuration. The temporary directory is deleted when the measurement
//! ends.

use std::fmt::Write as _;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rdm_host::{HistoryIndex, LastChange, LastChanges};
use rdm_kernel::store::RelPath;
use rdm_store_git::{GitCommitLog, GitStore};

use super::scbench::stats::SplitMix64;
use super::task_page::percentile;

/// How long after the last write the files are read for the uncommitted
/// check: the store tells a file written less than two seconds ago apart by
/// its content, not its metadata, which is not what most reads meet.
const SETTLE: Duration = Duration::from_secs(3);

/// How long the first walk may take.
const PATIENCE: Duration = Duration::from_secs(600);

/// How often every document is read after the first time.
const READS: usize = 20;

/// The time of the first commit, in seconds since the epoch; each next one is
/// ten minutes later.
const EPOCH: usize = 1_700_000_000;

/// What to measure.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// How many commits the history has before the first walk.
    pub commits: usize,
    /// How many documents it makes and then edits.
    pub documents: usize,
    /// How many commits are made after the walk, with a read after each.
    pub updates: usize,
}

/// One measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How many commits were walked first.
    pub commits: usize,
    /// How many of them are merges.
    pub merges: usize,
    /// How many documents were each found to have a last commit.
    pub documents: usize,
    /// How many new commits were each named by the first read after it.
    pub updates: usize,
    /// How long the first walk took, from [`HistoryIndex::start`] until a
    /// read was answered.
    pub walk: Duration,
    /// The median of the first reads after a new commit, each of the document
    /// the commit changed.
    pub update_median: Duration,
    /// The 90th percentile of the same reads (nearest rank).
    pub update_p90: Duration,
    /// The first read of every document, which reads every file.
    pub first_read: Duration,
    /// The median of the later reads of every document.
    pub read_median: Duration,
    /// The 90th percentile of the same reads (nearest rank).
    pub read_p90: Duration,
}

impl Report {
    /// The report as text, one line per figure.
    #[must_use]
    pub fn render(&self) -> String {
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let mut out = format!(
            "{} commits ({} merges), {} documents, {} updates\n",
            self.commits, self.merges, self.documents, self.updates
        );
        let _ = writeln!(out, "first walk                {:8.1} ms", ms(self.walk));
        let _ = writeln!(
            out,
            "read after a new commit   median {:8.1} ms   p90 {:8.1} ms",
            ms(self.update_median),
            ms(self.update_p90)
        );
        let _ = writeln!(
            out,
            "read of every document    median {:8.1} ms   p90 {:8.1} ms   first {:8.1} ms",
            ms(self.read_median),
            ms(self.read_p90),
            ms(self.first_read)
        );
        out
    }
}

/// Runs the measurement `options` describes.
///
/// # Errors
///
/// A message when there are no documents or updates, or not fewer documents
/// than commits, when git or the index fails, or when an answer is not the one the history
/// was written to have.
pub fn measure(options: &Options) -> Result<Report, String> {
    if options.documents == 0 || options.updates == 0 {
        return Err("--documents and --updates must be at least 1".to_string());
    }
    if options.documents >= options.commits {
        return Err("--documents must be less than --commits".to_string());
    }
    let dir = tempfile::tempdir().map_err(|e| format!("no temporary directory: {e}"))?;
    let root = dir.path().join("plan");
    std::fs::create_dir(&root).map_err(|e| format!("could not make the repo: {e}"))?;
    let mut rng = SplitMix64::new(0);
    let merges = write_history(&root, options, &mut rng)?;

    let store = GitStore::new(&root).map_err(|e| e.to_string())?;
    let log = GitCommitLog::open(&root).map_err(|e| e.to_string())?;
    let index = HistoryIndex::new(Arc::new(log));
    let paths: Vec<Vec<RelPath>> = (0..options.documents)
        .map(|document| RelPath::new(&path(document)).map(|path| vec![path]))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("a document path is refused: {e}"))?;

    let started = Instant::now();
    index.start();
    let walk = loop {
        match index.read(&store, &[]).map_err(|e| e.to_string())? {
            LastChanges::Known(_) => break started.elapsed(),
            _ if started.elapsed() > PATIENCE => {
                return Err("the first walk never ended".to_string());
            }
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    };

    let known = |paths: &[Vec<RelPath>]| -> Result<(Duration, Vec<LastChange>), String> {
        let started = Instant::now();
        let answer = index.read(&store, paths).map_err(|e| e.to_string())?;
        let took = started.elapsed();
        match answer {
            LastChanges::Known(changes) => Ok((took, changes)),
            other => Err(format!("a read after the walk was answered {other:?}")),
        }
    };

    let mut updates = Vec::with_capacity(options.updates);
    for update in 0..options.updates {
        let document = rng.index(options.documents);
        let text = content(document, options.commits + update, &mut rng);
        std::fs::write(root.join(path(document)), text)
            .map_err(|e| format!("could not write a document: {e}"))?;
        git(&root, &["commit", "--quiet", "--all", "-m", "update"])?;
        let head = git(&root, &["rev-parse", "HEAD"])?;
        let (took, changes) = known(&paths[document..=document])?;
        let change = &changes[0];
        let named = change.commit.as_ref().map(|commit| commit.sha.as_str());
        if named != Some(head.trim()) || change.uncommitted {
            return Err(format!(
                "commit {} is not the last: {change:?}",
                head.trim()
            ));
        }
        updates.push(took);
    }
    updates.sort_unstable();

    std::thread::sleep(SETTLE);
    let mut reads = Vec::with_capacity(READS);
    let (first_read, _) = known(&paths)?;
    for _ in 0..READS {
        let (took, changes) = known(&paths)?;
        if let Some(wrong) = changes.iter().find(|c| c.commit.is_none() || c.uncommitted) {
            return Err(format!("a committed document is answered {wrong:?}"));
        }
        reads.push(took);
    }
    reads.sort_unstable();

    Ok(Report {
        commits: options.commits,
        merges,
        documents: paths.len(),
        updates: updates.len(),
        walk,
        update_median: percentile(&updates, 50),
        update_p90: percentile(&updates, 90),
        first_read,
        read_median: percentile(&reads, 50),
        read_p90: percentile(&reads, 90),
    })
}

/// The path of document `document`.
fn path(document: usize) -> String {
    format!("projects/measured/tasks/task-{document:05}.md")
}

/// The text of `document` as commit `commit` leaves it, about 500 bytes and
/// unlike any other commit's.
fn content(document: usize, commit: usize, rng: &mut SplitMix64) -> String {
    let mut text = format!("---\ntitle: Task {document}\nstatus: open\n---\n\nAs of {commit}.\n");
    while text.len() < 480 {
        let _ = writeln!(text, "{:016x} {:016x}", rng.next_u64(), rng.next_u64());
    }
    text
}

/// Makes a repo of the history `options` describes at `root`, with its files
/// checked out, and returns how many of the commits are merges.
fn write_history(root: &Path, options: &Options, rng: &mut SplitMix64) -> Result<usize, String> {
    git(root, &["init", "--quiet"])?;
    git(root, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
    for (key, value) in [
        ("user.name", "measured"),
        ("user.email", "measured@example.com"),
        ("commit.gpgSign", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
    ] {
        git(root, &["config", key, value])?;
    }
    let mut import = git_command(root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start git: {e}"))?;
    let mut history = History {
        out: BufWriter::new(import.stdin.take().expect("its stdin is a pipe")),
        rng,
        options,
        commits: 0,
        made: 0,
    };
    // Also when the write failed, since git then says why on stderr.
    let written = history.write();
    let flushed = history.out.flush();
    drop(history);
    let status = import
        .wait()
        .map_err(|e| format!("could not wait for git: {e}"))?;
    if !status.success() {
        return Err(format!("git fast-import failed: {status}"));
    }
    let merges = written.map_err(|e| format!("could not write the history: {e}"))?;
    flushed.map_err(|e| format!("could not write the history: {e}"))?;
    git(root, &["reset", "--quiet", "--hard"])?;
    Ok(merges)
}

/// The history while it is streamed to `git fast-import`. Commit `n`, counted
/// from 1, has the mark `n`.
struct History<'a, W: Write> {
    out: W,
    rng: &'a mut SplitMix64,
    options: &'a Options,
    /// How many commits are written.
    commits: usize,
    /// How many documents are made.
    made: usize,
}

/// A document and the text a commit gives it.
type Change = (usize, String);

impl<W: Write> History<'_, W> {
    /// Writes every commit and returns how many are merges. About one in
    /// fifty merges a side branch of one to three commits, beside which the
    /// main branch has gone on by one.
    fn write(&mut self) -> io::Result<usize> {
        let (mut tip, mut merges) = (0, 0);
        while self.commits < self.options.commits {
            let beside = 1 + self.rng.index(3);
            let left = self.options.commits - self.commits;
            if tip == 0 || left < beside + 2 || self.rng.index(46) != 0 {
                tip = self.commit("main", tip, None)?.0;
                continue;
            }
            let (mut side, mut brought) = (tip, Vec::new());
            for _ in 0..beside {
                let (mark, changes) = self.commit("side", side, None)?;
                side = mark;
                brought.extend(changes);
            }
            let ours = self.commit("main", tip, None)?.0;
            tip = self.commit("main", ours, Some((side, brought)))?.0;
            merges += 1;
        }
        Ok(merges)
    }

    /// Writes one commit on `branch` after `parent`, none when 0: a merge of
    /// `merged`, which takes the changes given with it, or else one that
    /// changes one to three documents. Returns its mark and what it changed.
    fn commit(
        &mut self,
        branch: &str,
        parent: usize,
        merged: Option<(usize, Vec<Change>)>,
    ) -> io::Result<(usize, Vec<Change>)> {
        self.commits += 1;
        let mark = self.commits;
        let out = &mut self.out;
        let time = EPOCH + mark * 600;
        writeln!(out, "commit refs/heads/{branch}\nmark :{mark}")?;
        writeln!(
            out,
            "committer measured <measured@example.com> {time} +0000"
        )?;
        let message = format!("change {mark}");
        writeln!(out, "data {}\n{message}", message.len())?;
        if parent != 0 {
            writeln!(out, "from :{parent}")?;
        }
        let changes = match merged {
            Some((side, changes)) => {
                writeln!(out, "merge :{side}")?;
                changes
            }
            None => self.changes(mark),
        };
        for (document, text) in &changes {
            let path = path(*document);
            writeln!(self.out, "M 100644 inline {path}\ndata {}", text.len())?;
            writeln!(self.out, "{text}")?;
        }
        writeln!(self.out)?;
        Ok((mark, changes))
    }

    /// What commit `mark`, which is no merge, changes. The documents are
    /// made at an even pace, the last one by the last such commit.
    fn changes(&mut self, mark: usize) -> Vec<Change> {
        let options = self.options;
        let due = (options.documents * mark).div_ceil(options.commits);
        let count = (1 + self.rng.index(3)).max(due - self.made);
        (0..count)
            .map(|_| {
                let document = if self.made < due {
                    self.made += 1;
                    self.made - 1
                } else {
                    self.rng.index(self.made)
                };
                (document, content(document, mark, self.rng))
            })
            .collect()
    }
}

/// `git` at `root` with none of the caller's environment or configuration.
fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env_clear()
        .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

/// Runs `git <args>` at `root` and returns what it printed.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(root)
        .args(args)
        .output()
        .map_err(|e| format!("could not start git: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {} failed: {}", args.join(" "), said.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
