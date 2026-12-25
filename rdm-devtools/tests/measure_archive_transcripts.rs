//! `rdm-measure archive-transcripts`: the durable transcript archive, driven
//! as a real child process over projects roots built in a tempdir.

mod measure_support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, SystemTime};

use measure_support::{fails, measure_bin, ok, stderr};
use rdm_devtools::measure::sidecar::slugify;
use serde_json::json;

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

/// A session with one workflow run recording `source`, a refuter
/// transcript, a tool result and its sibling main transcript.
fn run_session(root: &Path, slug: &str, sid: &str, source: &str) {
    let dir = root.join(slug).join(sid);
    write(
        &dir.join("workflows/wf_1.json"),
        &json!({"runId": "wf_1", "workflowName": "rdm-wf-review-refute-fix", "args": {"source": source}})
            .to_string(),
    );
    write(
        &dir.join("subagents/workflows/wf_1/agent-a.jsonl"),
        &format!("{{\"type\":\"user\",\"session\":\"{sid}\"}}\n"),
    );
    write(
        &dir.join("tool-results/t.txt"),
        &format!("tool output of {sid}\n"),
    );
    write(
        &root.join(slug).join(format!("{sid}.jsonl")),
        &format!("main {sid}\n"),
    );
}

/// Every regular file under `dir` (symlinks not followed), relative path →
/// bytes.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).expect("read dir") {
            let p = e.expect("entry").path();
            let meta = std::fs::symlink_metadata(&p).expect("meta");
            if meta.is_dir() {
                walk(base, &p, out);
            } else if meta.is_file() {
                let rel = p.strip_prefix(base).expect("under base");
                out.insert(
                    rel.to_string_lossy().into_owned(),
                    std::fs::read(&p).expect("read"),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    if dir.exists() {
        walk(dir, dir, &mut out);
    }
    out
}

fn archive(from: &Path, to: &Path, extra: &[&str]) -> Output {
    archive_by(Command::new(measure_bin()), from, to, extra)
}

/// [`archive`] under a umask that takes no permission away, so that only the
/// command itself can.
fn archive_with_open_umask(from: &Path, to: &Path, extra: &[&str]) -> Output {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "umask 000 && exec \"$0\" \"$@\"", measure_bin()]);
    archive_by(cmd, from, to, extra)
}

fn archive_by(mut cmd: Command, from: &Path, to: &Path, extra: &[&str]) -> Output {
    cmd.args(["archive-transcripts", "--from", s(from), "--to", s(to)])
        .args(extra)
        .env("HOME", from)
        .stdin(Stdio::null())
        .output()
        .expect("rdm-measure runs")
}

/// A projects root (`<tmp>/projects`) and an archive path (`<tmp>/archive`).
fn roots() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let from = tmp.path().join("projects");
    let to = tmp.path().join("archive");
    std::fs::create_dir_all(&from).expect("mkdir");
    (tmp, from, to)
}

#[test]
fn archive_copies_every_session_with_workflow_runs_under_its_project_slug() {
    let (_tmp, from, to) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    run_session(&from, "-p-two", "s-b", "/src/two");
    // No workflows/ at all, an empty workflows/, and no wf_*.json in it.
    write(&from.join("-p-one/s-none/subagents/x.jsonl"), "x\n");
    write(&from.join("-p-one/s-none.jsonl"), "main none\n");
    std::fs::create_dir_all(from.join("-p-one/s-empty/workflows")).expect("mkdir");
    write(&from.join("-p-one/s-empty/tool-results/t.txt"), "t\n");
    write(&from.join("-p-one/s-notes/workflows/notes.json"), "{}\n");
    std::os::unix::fs::symlink(from.join("-p-two"), from.join("-p-one/s-a/link")).expect("symlink");
    let past = set_mtime(&from.join("-p-one/s-a.jsonl"), 1_700_000_000);

    let out = archive(&from, &to, &[]);
    ok(&out);
    let got = files(&to);
    let source = files(&from);
    let expected: Vec<&str> = vec![
        "-p-one/s-a.jsonl",
        "-p-one/s-a/subagents/workflows/wf_1/agent-a.jsonl",
        "-p-one/s-a/tool-results/t.txt",
        "-p-one/s-a/workflows/wf_1.json",
        "-p-two/s-b.jsonl",
        "-p-two/s-b/subagents/workflows/wf_1/agent-a.jsonl",
        "-p-two/s-b/tool-results/t.txt",
        "-p-two/s-b/workflows/wf_1.json",
    ];
    assert_eq!(got.keys().map(String::as_str).collect::<Vec<_>>(), expected);
    for (rel, bytes) in &got {
        assert_eq!(Some(bytes), source.get(rel), "{rel} is byte-identical");
    }
    assert!(
        std::fs::symlink_metadata(to.join("-p-one/s-a/link")).is_err(),
        "symlinks are not followed or copied"
    );
    assert_eq!(
        mtime(&to.join("-p-one/s-a.jsonl")),
        past,
        "the source mtime is kept"
    );
    let e = stderr(&out);
    assert!(
        e.contains(
            "sessionsNew=2 sessionsPresent=0 filesCopied=8 filesUpdated=0 kept=0 keptDiffering=0"
        ),
        "{e}"
    );
    assert!(e.contains("skippedSymlinks=1"), "{e}");
    assert!(
        !files(&to).keys().any(|k| k.ends_with(".archive-partial")),
        "no partial file is left behind"
    );
}

#[test]
fn rearchive_keeps_archived_files_extends_grown_ones_and_adds_new_sessions() {
    let (_tmp, from, to) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    run_session(&from, "-p-one", "s-b", "/src/one");
    ok(&archive(&from, &to, &[]));
    let mut snapshot = files(&to);
    assert_eq!(snapshot.len(), 8);

    // A is cleaned from the projects root, B grows, C is new.
    std::fs::remove_dir_all(from.join("-p-one/s-a")).expect("rm A");
    std::fs::remove_file(from.join("-p-one/s-a.jsonl")).expect("rm A main");
    let grown_rel = "-p-one/s-b/subagents/workflows/wf_1/agent-a.jsonl";
    let grown = from.join(grown_rel);
    let mut text = std::fs::read_to_string(&grown).expect("read");
    text.push_str("{\"type\":\"assistant\"}\n");
    write(&grown, &text);
    snapshot.insert(grown_rel.to_owned(), text.into_bytes());
    run_session(&from, "-p-one", "s-c", "/src/one");
    write(&to.join("notes.txt"), "operator notes\n");

    let out = archive(&from, &to, &[]);
    ok(&out);
    let after = files(&to);
    for (rel, bytes) in &snapshot {
        assert_eq!(after.get(rel), Some(bytes), "{rel}");
    }
    assert_eq!(
        after.get("notes.txt").map(Vec::as_slice),
        Some(&b"operator notes\n"[..])
    );
    for rel in [
        "-p-one/s-c.jsonl",
        "-p-one/s-c/workflows/wf_1.json",
        "-p-one/s-c/subagents/workflows/wf_1/agent-a.jsonl",
        "-p-one/s-c/tool-results/t.txt",
    ] {
        assert!(after.contains_key(rel), "{rel} is added");
    }
    assert_eq!(after.len(), snapshot.len() + 4 + 1);
    let e = stderr(&out);
    assert!(
        e.contains(
            "sessionsNew=1 sessionsPresent=1 filesCopied=4 filesUpdated=1 kept=3 keptDiffering=0"
        ),
        "{e}"
    );
    // Idempotent: a third pass copies and updates nothing.
    let again = archive(&from, &to, &[]);
    ok(&again);
    assert!(
        stderr(&again).contains("filesCopied=0 filesUpdated=0"),
        "{}",
        stderr(&again)
    );
}

/// Sets `path`'s modification time to `secs` after the epoch.
fn set_mtime(path: &Path, secs: u64) -> SystemTime {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(at))
        .expect("set mtime");
    at
}

fn mtime(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .expect("mtime")
}

#[test]
fn only_a_source_that_extends_the_archived_bytes_replaces_them() {
    let (_tmp, from, to) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    let tool = |name: &str| format!("-p-one/s-a/tool-results/{name}.txt");
    // Longer than one read of the comparison, so a difference is also found
    // past the first chunk.
    let archived = "0123456789abcde\n".repeat(20_000);
    for name in ["grown", "edited-early", "edited-late", "shrunk", "same"] {
        write(&from.join(tool(name)), &archived);
        set_mtime(&from.join(tool(name)), 1_700_000_000);
    }
    write(&from.join(tool("empty")), "");
    ok(&archive(&from, &to, &[]));

    let longer = format!("{archived}more\n");
    let last = archived.len() - 1;
    write(&from.join(tool("grown")), &longer);
    let grown_at = set_mtime(&from.join(tool("grown")), 1_700_000_500);
    write(
        &from.join(tool("edited-early")),
        &format!("X{}", &longer[1..]),
    );
    write(
        &from.join(tool("edited-late")),
        &format!("{}X{}", &longer[..last], &longer[last + 1..]),
    );
    write(&from.join(tool("shrunk")), &archived[..last]);
    write(&from.join(tool("empty")), "no longer\n");

    let out = archive(&from, &to, &[]);
    ok(&out);
    let got = files(&to);
    let text = |name: &str| std::str::from_utf8(&got[&tool(name)]).expect("utf-8");
    assert!(
        text("grown") == longer,
        "the grown file is brought up to date"
    );
    assert_eq!(mtime(&to.join(tool("grown"))), grown_at);
    assert_eq!(text("empty"), "no longer\n");
    for name in ["edited-early", "edited-late", "shrunk", "same"] {
        assert!(text(name) == archived, "{name} keeps its archived bytes");
        assert_ne!(mtime(&to.join(tool(name))), grown_at);
    }
    assert!(!got.keys().any(|k| k.ends_with(".archive-partial")));
    let e = stderr(&out);
    // The session's own 4 files and `same` are kept as they are.
    assert!(
        e.contains("filesCopied=0 filesUpdated=2 kept=8 keptDiffering=3"),
        "{e}"
    );
}

fn mode(path: &Path) -> u32 {
    let meta = std::fs::symlink_metadata(path).expect("meta");
    meta.permissions().mode() & 0o777
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

/// The mode of `dir` and of everything under it, by relative path.
fn modes(dir: &Path) -> BTreeMap<String, u32> {
    fn walk(base: &Path, path: &Path, out: &mut BTreeMap<String, u32>) {
        let rel = path.strip_prefix(base).expect("under base");
        out.insert(rel.to_string_lossy().into_owned(), mode(path));
        if path.is_dir() {
            for e in std::fs::read_dir(path).expect("read dir") {
                walk(base, &e.expect("entry").path(), out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn only_the_owner_can_read_what_a_first_archive_writes() {
    let (tmp, from, _) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    write(&from.join("-p-one/s-main.jsonl"), "{}\n");
    for rel in files(&from).keys() {
        set_mode(&from.join(rel), 0o644);
    }
    // The root is not there yet, nor is the directory above it.
    let above = tmp.path().join("backups");
    ok(&archive_with_open_umask(
        &from,
        &above.join("archive"),
        &["--all-sessions"],
    ));
    let written = files(&above);
    assert_eq!(written.len(), 5);
    for (rel, mode) in modes(&above) {
        let want = if written.contains_key(&rel) {
            0o600
        } else {
            0o700
        };
        assert_eq!(mode, want, "{rel:?} is {mode:o}");
    }
}

#[test]
fn an_update_closes_the_file_it_replaces_and_changes_no_other_mode() {
    let (_tmp, from, to) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    let grown = ["-p-one/s-a.jsonl", "-p-one/s-a/tool-results/t.txt"];
    for rel in grown {
        set_mode(&from.join(rel), 0o644);
    }
    ok(&archive_with_open_umask(&from, &to, &[]));
    // As an archive made by hand may be: one of the two that grow is open.
    let kept = "-p-one/s-a/workflows/wf_1.json";
    let directory = "-p-one/s-a/tool-results";
    set_mode(&to.join(grown[0]), 0o600);
    set_mode(&to.join(grown[1]), 0o644);
    set_mode(&to.join(kept), 0o640);
    set_mode(&to.join(directory), 0o755);
    let mut want = modes(&to);

    for rel in grown {
        let text = std::fs::read_to_string(from.join(rel)).expect("read");
        write(&from.join(rel), &format!("{text}more\n"));
    }
    write(&from.join(directory).join("new.txt"), "new\n");
    let out = archive_with_open_umask(&from, &to, &[]);
    ok(&out);
    assert!(
        stderr(&out).contains("filesCopied=1 filesUpdated=2 kept=2"),
        "{}",
        stderr(&out)
    );
    want.insert(grown[1].to_owned(), 0o600);
    want.insert(format!("{directory}/new.txt"), 0o600);
    assert_eq!(modes(&to), want);
}

/// `-p-one` with one session of each shape a session without Workflow runs
/// has, and the project's `memory/`, which is no session.
fn root_without_runs(from: &Path) {
    write(
        &from.join("-p-one/s-main.jsonl"),
        "{\"type\":\"user\",\"cwd\":\"/src/one\"}\n",
    );
    write(&from.join("-p-one/s-sub/subagents/agent-a.jsonl"), "{}\n");
    write(&from.join("-p-one/s-both.jsonl"), "{}\n");
    write(&from.join("-p-one/s-both/tool-results/t.txt"), "t\n");
    write(&from.join("-p-one/memory/MEMORY.md"), "notes\n");
}

#[test]
fn all_sessions_also_archives_sessions_without_workflow_runs() {
    let (_tmp, from, to) = roots();
    root_without_runs(&from);
    run_session(&from, "-p-one", "s-run", "/src/one");
    ok(&archive(&from, &to, &[]));
    assert!(
        files(&to).keys().all(|k| k.starts_with("-p-one/s-run")),
        "without the flag only the session with a run is archived"
    );

    let out = archive(&from, &to, &["--all-sessions"]);
    ok(&out);
    let got = files(&to);
    let source = files(&from);
    let mut expected = source.clone();
    assert!(expected.remove("-p-one/memory/MEMORY.md").is_some());
    assert_eq!(got, expected);
    let e = stderr(&out);
    assert!(
        e.contains("sessionsNew=3 sessionsPresent=1 filesCopied=4"),
        "{e}"
    );

    // Each is known as present the next time.
    let again = archive(&from, &to, &["--all-sessions"]);
    ok(&again);
    let e = stderr(&again);
    assert!(
        e.contains("sessionsNew=0 sessionsPresent=4 filesCopied=0"),
        "{e}"
    );
}

#[test]
fn all_sessions_drops_a_session_that_worked_in_an_excluded_checkout() {
    let (_tmp, from, to) = roots();
    root_without_runs(&from);
    // It started elsewhere and moved into the excluded checkout's worktree.
    write(
        &from.join("-p-one/s-moved.jsonl"),
        "not json\n{\"type\":\"user\",\"cwd\":\"/src/one\"}\n{\"type\":\"user\",\"cwd\":\"/src/skip__worktrees/z\"}\n",
    );
    write(&from.join("-p-one/s-moved/subagents/agent-a.jsonl"), "{}\n");
    write(&from.join("-src-skip/s-x.jsonl"), "{}\n");
    let out = archive(
        &from,
        &to,
        &["--all-sessions", "--exclude-project-slug", "-src-skip"],
    );
    ok(&out);
    let got: Vec<String> = files(&to).into_keys().collect();
    assert_eq!(
        got,
        [
            "-p-one/s-both.jsonl",
            "-p-one/s-both/tool-results/t.txt",
            "-p-one/s-main.jsonl",
            "-p-one/s-sub/subagents/agent-a.jsonl",
        ]
    );
    let e = stderr(&out);
    assert!(e.contains("excludedProjects=1 excludedSessions=1"), "{e}");
}

#[test]
fn archive_refuses_overlapping_roots() {
    let (_tmp, from, to) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    for (f, t) in [
        (from.clone(), from.clone()),
        (from.clone(), from.join("nested/archive")),
        (from.clone(), from.parent().expect("tmp").to_owned()),
    ] {
        let e = fails(&archive(&f, &t, &[]));
        assert!(e.contains("must not be"), "{e}");
    }
    assert!(
        !from.join("nested").exists(),
        "nothing is created on refusal"
    );
    ok(&archive(&from, &to, &[]));
}

/// Directories made unreadable for a test, restored on drop.
struct Locked(Vec<PathBuf>);

impl Locked {
    /// Locks `dirs`; `None` when one is still readable (running as root), so
    /// the test's precondition does not hold.
    fn new(dirs: Vec<PathBuf>) -> Option<Self> {
        for d in &dirs {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        }
        let locked = Self(dirs);
        if locked.0.iter().any(|d| std::fs::read_dir(d).is_ok()) {
            return None;
        }
        Some(locked)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        for d in &self.0 {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755));
        }
    }
}

/// `-fx-keep` (one ordinary session, one whose run records a source under
/// the excluded `fx-skip` checkout's worktrees), `-fx-skip` and
/// `-fx-skip--worktrees-roadmap-y`, the last two locked.
fn exclusion_root() -> Option<(tempfile::TempDir, PathBuf, PathBuf, Locked)> {
    let (tmp, from, to) = roots();
    let keep_src = tmp.path().join("fx-keep");
    let skip_src = tmp.path().join("fx-skip__worktrees/z");
    run_session(&from, "-fx-keep", "s-keep", s(&keep_src));
    run_session(&from, "-fx-keep", "s-src", s(&skip_src));
    run_session(&from, "-fx-skip", "s1", s(&keep_src));
    run_session(&from, "-fx-skip--worktrees-roadmap-y", "s1", s(&keep_src));
    let locked = Locked::new(vec![
        from.join("-fx-skip"),
        from.join("-fx-skip--worktrees-roadmap-y"),
    ])?;
    Some((tmp, from, to, locked))
}

#[test]
fn archive_never_reads_excluded_projects_or_their_worktrees() {
    let Some((tmp, from, to, _locked)) = exclusion_root() else {
        return;
    };
    let source_prefix = slugify(s(&tmp.path().join("fx-skip")));
    let out = archive(
        &from,
        &to,
        &[
            "--exclude-project-slug",
            "-fx-skip",
            "--exclude-project-slug",
            &source_prefix,
        ],
    );
    ok(&out);
    let got: Vec<String> = files(&to).into_keys().collect();
    assert_eq!(
        got,
        [
            "-fx-keep/s-keep.jsonl",
            "-fx-keep/s-keep/subagents/workflows/wf_1/agent-a.jsonl",
            "-fx-keep/s-keep/tool-results/t.txt",
            "-fx-keep/s-keep/workflows/wf_1.json",
        ]
    );
    let e = stderr(&out);
    assert!(e.contains("excludedProjects=2 excludedSessions=1"), "{e}");
}

#[test]
fn archive_fails_on_an_unreadable_project_it_was_not_told_to_exclude() {
    let Some((_tmp, from, to, _locked)) = exclusion_root() else {
        return;
    };
    let e = fails(&archive(&from, &to, &[]));
    assert!(e.contains("-fx-skip"), "{e}");
}
