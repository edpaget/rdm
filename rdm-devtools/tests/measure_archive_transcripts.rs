//! `rdm-measure archive-transcripts`: the add-only transcript archive, driven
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
    Command::new(measure_bin())
        .args(["archive-transcripts", "--from", s(from), "--to", s(to)])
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
    let past = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let main = from.join("-p-one/s-a.jsonl");
    std::fs::File::options()
        .write(true)
        .open(&main)
        .and_then(|f| f.set_modified(past))
        .expect("set mtime");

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
    let archived_mtime = std::fs::metadata(to.join("-p-one/s-a.jsonl"))
        .and_then(|m| m.modified())
        .expect("mtime");
    assert_eq!(archived_mtime, past, "the source mtime is kept");
    let e = stderr(&out);
    assert!(
        e.contains("sessionsNew=2 sessionsPresent=0 filesCopied=8 kept=0 keptDiffering=0"),
        "{e}"
    );
    assert!(e.contains("skippedSymlinks=1"), "{e}");
    assert!(
        !files(&to).keys().any(|k| k.ends_with(".archive-partial")),
        "no partial file is left behind"
    );
}

#[test]
fn rearchive_keeps_archived_files_and_adds_new_sessions() {
    let (_tmp, from, to) = roots();
    run_session(&from, "-p-one", "s-a", "/src/one");
    run_session(&from, "-p-one", "s-b", "/src/one");
    ok(&archive(&from, &to, &[]));
    let snapshot = files(&to);
    assert_eq!(snapshot.len(), 8);

    // A is cleaned from the projects root, B grows, C is new.
    std::fs::remove_dir_all(from.join("-p-one/s-a")).expect("rm A");
    std::fs::remove_file(from.join("-p-one/s-a.jsonl")).expect("rm A main");
    let grown = from.join("-p-one/s-b/subagents/workflows/wf_1/agent-a.jsonl");
    let mut text = std::fs::read_to_string(&grown).expect("read");
    text.push_str("{\"type\":\"assistant\"}\n");
    write(&grown, &text);
    run_session(&from, "-p-one", "s-c", "/src/one");
    write(&to.join("notes.txt"), "operator notes\n");

    let out = archive(&from, &to, &[]);
    ok(&out);
    let after = files(&to);
    for (rel, bytes) in &snapshot {
        assert_eq!(after.get(rel), Some(bytes), "{rel} is untouched");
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
        e.contains("sessionsNew=1 sessionsPresent=1 filesCopied=4 kept=4 keptDiffering=1"),
        "{e}"
    );
    // Idempotent: a third pass copies nothing.
    let again = archive(&from, &to, &[]);
    ok(&again);
    assert!(
        stderr(&again).contains("filesCopied=0"),
        "{}",
        stderr(&again)
    );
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
