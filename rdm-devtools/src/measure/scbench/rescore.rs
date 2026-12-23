//! The dependency trap: detecting it in a unit's checkpoint snapshots and
//! re-scoring the trapped checkpoints beside the official score.
//!
//! SCBench's grader launches a Python program as `uv run <entry>.py`. When
//! the snapshot holds a `pyproject.toml`, `uv` builds the environment from it
//! and ignores `requirements.txt`, so a `pyproject.toml` that only configures
//! tools (`[tool.pytest.ini_options]`, no `[project]` dependencies) leaves
//! every requirement uninstalled and every test fails on the import. The
//! task prompt asks for dependencies in `requirements.txt`. On the manifest's
//! environment a spec that shows a launch command shows `uv run`, but nothing
//! says that `uv` ignores `requirements.txt`. Running that command does not
//! show it either: in a workspace whose `.venv` already holds the
//! dependencies it succeeds, and only the grader's fresh one fails. So a
//! careful agent can still fall into this without the code being wrong.
//!
//! A checkpoint **hits the dependency trap** ([`snapshot_trapped`]) when its
//! [`SNAPSHOT_DIR`] has a [`PYPROJECT_FILE`] that declares no project
//! dependencies (no `[project]` table, or one whose `dependencies` is
//! missing or empty) and a [`REQUIREMENTS_FILE`] naming at least one
//! requirement. The rule reads only those two files; it runs nothing.
//!
//! The **re-score** copies the unit's SCBench output directory to its
//! sibling [`RESCORED_DIR`] (leaving out every prior `evaluation*` and
//! `quality_analysis` entry, so the eval does not skip the copy as already
//! evaluated), deletes the trapping `pyproject.toml` from the trapped
//! snapshots only ([`prepare`]), and runs the unit's own `slop-code eval`
//! invocation against the copy ([`plan::eval_command`]). A finished re-score
//! leaves [`MARKER_FILE`] in the copy; `scbench report` reads re-scored
//! evaluations only beside it. The original output is never written to, so
//! the official score never changes: the re-scored figures are a sensitivity
//! figure reported next to it.
//!
//! `scbench run` re-scores each unit after its eval; `scbench rescore`
//! ([`run`]) re-scores an existing run's finished units without running any
//! agent. Either way the eval runs SCBench's Docker graders and makes no
//! model call.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::exec::{self, Ran};
use super::lane;
use super::outputs::SNAPSHOT_DIR;
use super::plan::{self, CommandSpec};
use super::redact;
use super::report;

/// The file whose missing dependencies make the trap.
pub const PYPROJECT_FILE: &str = "pyproject.toml";
/// The file whose requirements `uv run` then ignores.
pub const REQUIREMENTS_FILE: &str = "requirements.txt";
/// The re-scored copy's directory name, beside the unit's `output`.
pub const RESCORED_DIR: &str = "rescored";
/// Written into the re-scored copy once its eval exits 0.
pub const MARKER_FILE: &str = "rdm-rescore.json";
/// [`Marker::schema`].
pub const MARKER_SCHEMA: u32 = 1;

/// One trapped checkpoint of a unit.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Trapped {
    /// The problem.
    pub problem: String,
    /// The checkpoint's directory name.
    pub checkpoint: String,
}

impl Trapped {
    /// `<problem>/<checkpoint>`.
    pub fn label(&self) -> String {
        format!("{}/{}", self.problem, self.checkpoint)
    }
}

/// What a finished re-score records in [`MARKER_FILE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    /// [`MARKER_SCHEMA`].
    pub schema: u32,
    /// The checkpoints whose `pyproject.toml` was removed.
    pub trapped: Vec<Trapped>,
    /// The eval's argv.
    pub eval: Vec<String>,
    /// RFC 3339 time the eval exited 0.
    pub finished: String,
}

/// Reads `path` as UTF-8 text: `None` when it is not a regular file or is
/// not UTF-8.
///
/// # Errors
///
/// When a regular file cannot be read, naming it.
fn read_text(path: &Path) -> Result<Option<String>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(String::from_utf8(bytes).ok())
}

/// Whether the `pyproject.toml` text `text` declares at least one project
/// dependency (`[project] dependencies` a non-empty array). Text that is not
/// TOML declares none it can be shown to, so it counts as declaring some:
/// the trap is claimed only when the file says so.
fn declares_dependencies(text: &str) -> bool {
    let Ok(doc) = text.parse::<toml::Table>() else {
        return true;
    };
    doc.get("project")
        .and_then(toml::Value::as_table)
        .and_then(|p| p.get("dependencies"))
        .and_then(toml::Value::as_array)
        .is_some_and(|deps| !deps.is_empty())
}

/// Whether the `requirements.txt` text `text` names a requirement: a line
/// that, with its `#` comment and surrounding space removed, is not empty and
/// is not an option (`-r`, `--index-url`, ...).
fn names_a_requirement(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line
            .split_once('#')
            .map_or(line, |(before, _)| before)
            .trim();
        !line.is_empty() && !line.starts_with('-')
    })
}

/// Whether the checkpoint snapshot at `snapshot` hits the dependency trap: a
/// [`PYPROJECT_FILE`] that declares no project dependencies beside a
/// [`REQUIREMENTS_FILE`] naming at least one requirement. A missing file, or
/// one that is not UTF-8, is no trap.
///
/// # Errors
///
/// When either file exists but cannot be read, naming it.
pub fn snapshot_trapped(snapshot: &Path) -> Result<bool, String> {
    let Some(pyproject) = read_text(&snapshot.join(PYPROJECT_FILE))? else {
        return Ok(false);
    };
    if declares_dependencies(&pyproject) {
        return Ok(false);
    }
    Ok(read_text(&snapshot.join(REQUIREMENTS_FILE))?.is_some_and(|r| names_a_requirement(&r)))
}

/// Every trapped checkpoint of `problems` under the unit's output directory
/// `run_dir`, problem by problem in `(order, name)` order.
///
/// # Errors
///
/// When a checkpoint directory or its `checkpoint.yaml` cannot be read, or a
/// snapshot file cannot be read.
pub fn find_traps(run_dir: &Path, problems: &[String]) -> Result<Vec<Trapped>, String> {
    let mut out = Vec::new();
    for problem in problems {
        for (_, checkpoint, dir) in lane::checkpoints(&run_dir.join(problem))? {
            if snapshot_trapped(&dir.join(SNAPSHOT_DIR))? {
                out.push(Trapped {
                    problem: problem.clone(),
                    checkpoint,
                });
            }
        }
    }
    Ok(out)
}

/// The re-scored copy of the unit output directory `run_dir`: its sibling
/// [`RESCORED_DIR`].
pub fn rescored_dir(run_dir: &Path) -> PathBuf {
    run_dir.parent().unwrap_or(run_dir).join(RESCORED_DIR)
}

/// Whether the copy leaves out the output entry at `rel` (relative to the
/// unit's output directory): an `evaluation*` file or directory, or
/// `quality_analysis`, at the top (`evaluation.log`) or directly in a
/// checkpoint directory (`<problem>/<checkpoint>/evaluation.json`). Anything
/// deeper, such as the agent's own snapshot files, is always copied.
pub fn excluded(rel: &Path) -> bool {
    let depth = rel.components().count();
    let Some(name) = rel.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    matches!(depth, 1 | 3) && (name.starts_with("evaluation") || name == "quality_analysis")
}

/// Copies the tree `src` to `dst` (which must not exist), leaving out every
/// path [`excluded`] names; `rel` is `src`'s path relative to the copy's
/// root. Symlinks are copied as symlinks.
fn copy_tree(src: &Path, dst: &Path, rel: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("cannot create {}: {e}", dst.display()))?;
    let entries =
        std::fs::read_dir(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", src.display()))?;
        let rel = rel.join(entry.file_name());
        if excluded(&rel) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        if kind.is_symlink() {
            let target = std::fs::read_link(&from)
                .map_err(|e| format!("cannot read {}: {e}", from.display()))?;
            std::os::unix::fs::symlink(&target, &to)
                .map_err(|e| format!("cannot create {}: {e}", to.display()))?;
        } else if kind.is_dir() {
            copy_tree(&from, &to, &rel)?;
        } else {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

/// Builds the re-scored copy `dir` of the unit output directory `run_dir`:
/// removes any earlier copy, copies `run_dir` without the entries
/// [`excluded`] names, then deletes [`PYPROJECT_FILE`] from each `trapped`
/// checkpoint's snapshot, and only those. `run_dir` is only read. Returns the
/// deleted paths.
///
/// # Errors
///
/// When the earlier copy cannot be removed or any file cannot be read,
/// copied or deleted, naming it.
pub fn prepare(run_dir: &Path, dir: &Path, trapped: &[Trapped]) -> Result<Vec<PathBuf>, String> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot remove {}: {e}", dir.display())),
    }
    copy_tree(run_dir, dir, Path::new(""))?;
    let mut removed = Vec::new();
    for t in trapped {
        let path = dir
            .join(&t.problem)
            .join(&t.checkpoint)
            .join(SNAPSHOT_DIR)
            .join(PYPROJECT_FILE);
        std::fs::remove_file(&path)
            .map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
        removed.push(path);
    }
    Ok(removed)
}

/// Writes [`MARKER_FILE`] into the re-scored copy `dir`.
///
/// # Errors
///
/// When it cannot be written, naming it.
pub fn write_marker(dir: &Path, trapped: &[Trapped], eval: &CommandSpec) -> Result<(), String> {
    let marker = Marker {
        schema: MARKER_SCHEMA,
        trapped: trapped.to_vec(),
        eval: eval.argv(),
        finished: format!("{:.3}", rdm_kernel::Timestamp::now()),
    };
    let value = serde_json::to_value(&marker).map_err(|e| e.to_string())?;
    exec::write_json(&dir.join(MARKER_FILE), &value)
}

/// The [`Marker`] of the re-scored copy `dir`; `None` when it has none, so
/// its re-score never finished.
///
/// # Errors
///
/// When the marker exists but cannot be read or parsed, naming it.
pub fn read_marker(dir: &Path) -> Result<Option<Marker>, String> {
    let path = dir.join(MARKER_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("cannot parse {}: {e}", path.display()))
}

// --- `scbench rescore` -----------------------------------------------------

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct RescoreOptions {
    /// The run directory (`scbench run --out`).
    pub run: PathBuf,
    /// The cache the run's SCBench and problem checkouts are in.
    pub cache_dir: PathBuf,
    /// The `uv` executable.
    pub uv: String,
    /// The `docker` executable (to remove an interrupted eval's containers).
    pub docker: String,
    /// Print the plan; spawn nothing and create nothing.
    pub dry_run: bool,
    /// How long a stopped eval gets to exit after the signal is forwarded,
    /// before its process group is killed.
    pub stop_grace: Duration,
}

/// One unit `scbench rescore` re-scores.
#[derive(Debug, Clone, Serialize)]
pub struct RescoreUnit {
    /// The arm.
    pub arm: String,
    /// The seed its eval runs with (a record without seeds ran at 1).
    pub seed: u64,
    /// The unit's official output directory, only read.
    pub run_dir: PathBuf,
    /// Its trapped checkpoints.
    pub trapped: Vec<Trapped>,
    /// The copy the eval scores ([`rescored_dir`]).
    pub dir: PathBuf,
    /// The unit's eval invocation pointed at the copy.
    pub eval: CommandSpec,
}

/// The units of the run at `run` (its record `record`) that have a trapped
/// checkpoint, with the eval each gets, in record order. A unit that did not
/// finish is left out, as `scbench report` leaves it out.
///
/// # Errors
///
/// When the record names no pass policy or a unit's output cannot be read
/// ([`find_traps`]).
pub(super) fn plan_units(
    record: &report::RecordView,
    uv: &str,
    cache_dir: &Path,
) -> Result<Vec<RescoreUnit>, String> {
    let policy = record
        .pass_policy()
        .ok_or("the run record has no manifest.agent.pass_policy")?;
    let mut units = Vec::new();
    for unit in record.finished_units() {
        let trapped = find_traps(&unit.run_dir, record.problems())?;
        if trapped.is_empty() {
            continue;
        }
        let seed = unit.seed.unwrap_or(1);
        let dir = rescored_dir(&unit.run_dir);
        units.push(RescoreUnit {
            arm: unit.name.clone(),
            seed,
            run_dir: unit.run_dir.clone(),
            trapped,
            eval: plan::eval_command(uv, cache_dir, seed, &dir, policy),
            dir,
        });
    }
    Ok(units)
}

/// Runs `scbench rescore`: finds every finished unit of the run with a
/// trapped checkpoint, then for each builds its re-scored copy
/// ([`prepare`]), runs its eval there and, once the eval exits 0, writes
/// [`MARKER_FILE`]. Each eval runs as `scbench run` runs one: in its own
/// process group with `TMPDIR` at a fresh scratch directory, forwarding
/// SIGINT, SIGTERM or SIGHUP and removing the containers it started when
/// stopped; the copy is then scrubbed of the provider's credential. With
/// `dry_run`, prints the units and their commands as JSON and creates
/// nothing. Returns the exit code (0).
///
/// # Errors
///
/// When the run record cannot be read, the SCBench checkout is missing from
/// `--cache-dir`, a copy cannot be built, or an eval fails or is stopped
/// (`<arm> seed <n>: rescore eval exited <code>`); the units re-scored
/// before it keep their markers.
pub fn run(
    opts: &RescoreOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let run = std::path::absolute(&opts.run).unwrap_or(opts.run.clone());
    let cache_dir = std::path::absolute(&opts.cache_dir).unwrap_or(opts.cache_dir.clone());
    let record = report::read_record(&run)?;
    let units = plan_units(&record, &opts.uv, &cache_dir)?;
    if opts.dry_run {
        let body = serde_json::to_string_pretty(&json!({
            "run": run,
            "cache_dir": cache_dir,
            "units": units,
        }))
        .map_err(|e| e.to_string())?;
        let _ = writeln!(stdout, "{body}");
        return Ok(0);
    }
    if units.is_empty() {
        let _ = writeln!(
            stderr,
            "scbench rescore: no finished checkpoint hit the dependency trap; nothing to re-score"
        );
        return Ok(0);
    }
    let scbench = plan::scbench_dir(&cache_dir);
    if !scbench.is_dir() {
        return Err(format!(
            "--cache-dir {}: no SCBench checkout at {}; pass the cache the run used",
            cache_dir.display(),
            scbench.display()
        ));
    }
    let interrupts = crate::process::Interrupts::install()
        .map_err(|e| format!("cannot install SIGINT/SIGTERM handling: {e}"))?;
    let secret = record.provider().and_then(redact::Secret::for_provider);
    for unit in &units {
        let name = format!("{} seed {}", unit.arm, unit.seed);
        prepare(&unit.run_dir, &unit.dir, &unit.trapped).map_err(|e| format!("{name}: {e}"))?;
        let ran: Ran = exec::slop_code_once(
            &unit.eval,
            &opts.docker,
            &interrupts,
            opts.stop_grace,
            &unit.dir,
            secret.as_ref(),
            "scbench rescore",
            stderr,
        )
        .map_err(|e| format!("{name}: {e}"))?;
        if let Some(sig) = ran.interrupted {
            return Err(format!(
                "{name}: interrupted by {} during the rescore eval; the copy {} has no {MARKER_FILE}, \
                 so scbench report treats it as not re-scored",
                exec::signal_name(sig),
                unit.dir.display()
            ));
        }
        if !ran.ok() {
            return Err(format!("{name}: rescore eval {}", ran.describe()));
        }
        write_marker(&unit.dir, &unit.trapped, &unit.eval)?;
        let _ = writeln!(
            stderr,
            "scbench rescore: {name}: re-scored {} trapped checkpoint(s) into {}",
            unit.trapped.len(),
            unit.dir.display()
        );
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }

    /// A snapshot holding `pyproject` and `requirements` where given.
    fn snapshot(pyproject: Option<&str>, requirements: Option<&str>) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().expect("tempdir");
        write(&tmp.path().join("app.py"), "print('hi')\n");
        if let Some(text) = pyproject {
            write(&tmp.path().join(PYPROJECT_FILE), text);
        }
        if let Some(text) = requirements {
            write(&tmp.path().join(REQUIREMENTS_FILE), text);
        }
        tmp
    }

    fn trapped(pyproject: Option<&str>, requirements: Option<&str>) -> bool {
        snapshot_trapped(snapshot(pyproject, requirements).path()).expect("readable")
    }

    const TOOL_ONLY: &str = "[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n";

    #[test]
    fn tool_only_pyproject_beside_requirements_is_the_trap() {
        assert!(trapped(Some(TOOL_ONLY), Some("lxml\npytest\n")));
    }

    #[test]
    fn project_without_dependencies_is_the_trap() {
        assert!(trapped(
            Some("[project]\nname = \"app\"\nversion = \"0.1.0\"\n"),
            Some("lxml\n")
        ));
        assert!(trapped(
            Some("[project]\nname = \"app\"\ndependencies = []\n"),
            Some("lxml\n")
        ));
    }

    #[test]
    fn pyproject_declaring_dependencies_is_no_trap() {
        assert!(!trapped(
            Some("[project]\nname = \"app\"\ndependencies = [\"lxml\"]\n"),
            Some("lxml\n")
        ));
    }

    #[test]
    fn no_pyproject_is_no_trap() {
        assert!(!trapped(None, Some("lxml\n")));
    }

    #[test]
    fn pyproject_without_requirements_file_is_no_trap() {
        assert!(!trapped(Some(TOOL_ONLY), None));
    }

    #[test]
    fn requirements_with_only_comments_and_options_is_no_trap() {
        assert!(!trapped(
            Some(TOOL_ONLY),
            Some("# deps\n\n--index-url https://example.invalid/simple\n  # none\n")
        ));
        assert!(trapped(Some(TOOL_ONLY), Some("lxml>=5  # parser\n")));
    }

    #[test]
    fn unparseable_pyproject_is_no_trap() {
        assert!(!trapped(Some("[project\nname ="), Some("lxml\n")));
    }

    /// A unit output tree: problem `p` with two checkpoints, the first
    /// trapped, each evaluated, plus top-level eval output.
    fn unit_output(root: &Path) {
        write(&root.join("config.yaml"), "c\n");
        write(&root.join("evaluation.log"), "old\n");
        write(&root.join("checkpoint_results.jsonl"), "{}\n");
        for (i, (name, pyproject)) in [
            ("checkpoint_1", TOOL_ONLY),
            ("checkpoint_2", "[project]\ndependencies = [\"lxml\"]\n"),
        ]
        .into_iter()
        .enumerate()
        {
            let cp = root.join("p").join(name);
            write(&cp.join("checkpoint.yaml"), &format!("order: {}\n", i + 1));
            write(&cp.join("evaluation.json"), "{}\n");
            write(&cp.join("evaluation.log"), "log\n");
            write(&cp.join("evaluation/report.json"), "{}\n");
            write(&cp.join("quality_analysis/overall_quality.json"), "{}\n");
            write(&cp.join("inference_result.json"), "{}\n");
            let snap = cp.join(SNAPSHOT_DIR);
            write(&snap.join(PYPROJECT_FILE), pyproject);
            write(&snap.join(REQUIREMENTS_FILE), "lxml\n");
            write(&snap.join("evaluation.py"), "# agent code\n");
            write(&snap.join("quality_analysis/x.py"), "# agent code\n");
        }
    }

    #[test]
    fn find_traps_names_only_the_trapped_checkpoint() {
        let tmp = tempfile::tempdir().expect("tempdir");
        unit_output(tmp.path());
        let traps = find_traps(tmp.path(), &["p".to_owned(), "absent".to_owned()]).expect("ok");
        assert_eq!(
            traps,
            [Trapped {
                problem: "p".to_owned(),
                checkpoint: "checkpoint_1".to_owned()
            }]
        );
        assert_eq!(traps[0].label(), "p/checkpoint_1");
    }

    #[test]
    fn excluded_drops_prior_evaluation_only_at_the_top_and_in_checkpoints() {
        for rel in [
            "evaluation.log",
            "p/checkpoint_1/evaluation.json",
            "p/checkpoint_1/evaluation.log",
            "p/checkpoint_1/evaluation",
            "p/checkpoint_1/quality_analysis",
        ] {
            assert!(excluded(Path::new(rel)), "{rel}");
        }
        for rel in [
            "config.yaml",
            "checkpoint_results.jsonl",
            "p",
            "p/checkpoint_1",
            "p/checkpoint_1/snapshot",
            "p/checkpoint_1/inference_result.json",
            "p/checkpoint_1/snapshot/evaluation.py",
            "p/checkpoint_1/snapshot/quality_analysis",
        ] {
            assert!(!excluded(Path::new(rel)), "{rel}");
        }
    }

    #[test]
    fn rescored_dir_is_the_outputs_sibling() {
        assert_eq!(
            rescored_dir(Path::new("/o/arm/seed-2/output")),
            PathBuf::from("/o/arm/seed-2/rescored")
        );
    }

    /// Every file under `root`, relative and sorted.
    fn files(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).expect("read dir") {
                let path = e.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    out.push(
                        path.strip_prefix(root)
                            .expect("under root")
                            .display()
                            .to_string(),
                    );
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn prepare_copies_without_prior_evaluation_and_prunes_only_trapped_snapshots() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let output = tmp.path().join("seed-1/output");
        unit_output(&output);
        let before = files(&output);
        let dir = rescored_dir(&output);
        // A stale copy from an earlier re-score is replaced.
        write(&dir.join("stale.txt"), "old\n");
        write(&dir.join(MARKER_FILE), "{}\n");
        let traps = find_traps(&output, &["p".to_owned()]).expect("ok");
        let removed = prepare(&output, &dir, &traps).expect("prepared");
        assert_eq!(
            removed,
            [dir.join("p/checkpoint_1/snapshot/pyproject.toml")]
        );
        assert_eq!(
            files(&dir),
            [
                "checkpoint_results.jsonl",
                "config.yaml",
                "p/checkpoint_1/checkpoint.yaml",
                "p/checkpoint_1/inference_result.json",
                "p/checkpoint_1/snapshot/evaluation.py",
                "p/checkpoint_1/snapshot/quality_analysis/x.py",
                "p/checkpoint_1/snapshot/requirements.txt",
                "p/checkpoint_2/checkpoint.yaml",
                "p/checkpoint_2/inference_result.json",
                "p/checkpoint_2/snapshot/evaluation.py",
                "p/checkpoint_2/snapshot/pyproject.toml",
                "p/checkpoint_2/snapshot/quality_analysis/x.py",
                "p/checkpoint_2/snapshot/requirements.txt",
            ]
        );
        // The original is untouched.
        assert_eq!(files(&output), before);
        assert!(snapshot_trapped(&output.join("p/checkpoint_1/snapshot")).expect("ok"));
        assert!(read_marker(&dir).expect("ok").is_none());
    }

    #[test]
    fn prepare_keeps_symlinks_as_symlinks() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let output = tmp.path().join("output");
        write(&output.join("p/c/snapshot/real.py"), "x\n");
        std::os::unix::fs::symlink("real.py", output.join("p/c/snapshot/link.py"))
            .expect("symlink");
        let dir = tmp.path().join("rescored");
        prepare(&output, &dir, &[]).expect("prepared");
        let link = dir.join("p/c/snapshot/link.py");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("copied")
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read_link(&link).expect("link"),
            PathBuf::from("real.py")
        );
    }

    #[test]
    fn marker_round_trips() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let traps = vec![Trapped {
            problem: "p".to_owned(),
            checkpoint: "checkpoint_1".to_owned(),
        }];
        let eval = plan::eval_command("uv", Path::new("/c"), 3, tmp.path(), "all-cases");
        write_marker(tmp.path(), &traps, &eval).expect("written");
        let m = read_marker(tmp.path()).expect("ok").expect("present");
        assert_eq!(m.schema, MARKER_SCHEMA);
        assert_eq!(m.trapped, traps);
        assert_eq!(m.eval, eval.argv());
        // `2026-07-01T14:30:05.120Z`: always to the millisecond.
        assert_eq!(m.finished.len(), 24, "{}", m.finished);
        assert!(m.finished.ends_with('Z'), "{}", m.finished);
    }
}
