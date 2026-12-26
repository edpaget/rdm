//! `bench/scbench/agent/claude-rdm.sh`, the rdm arms' agent binary, run
//! with SlopCodeBench's argument shape against fake `claude` and `rdm`
//! executables in a temp dir. Nothing here touches a real plan repo, a real
//! `claude` or Docker; every assertion reads the fakes' recorded argv and
//! environment, the files they and the wrapper wrote, and the wrapper's
//! exit status and output.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The fake credential the wrapper must pass through and never print.
const TOKEN: &str = "fake-oauth-token-do-not-print";
/// The prompt SlopCodeBench passes after `--`.
const PROMPT: &str = "PROMPT";
/// The `RDM_SCBENCH_VERIFY` the harness sets unless a scenario overrides it:
/// shell syntax, so a word-splitting wrapper would mangle it.
const VERIFY: &str = "(/workspace/.venv/bin/python -m pytest -q || [ $? -eq 5 ]) && uvx ruff check";

/// SlopCodeBench's argv for a fresh checkpoint attempt.
fn scbench_args() -> Vec<String> {
    [
        "--output-format",
        "stream-json",
        "--verbose",
        "--model",
        "m",
        "--max-turns",
        "1000",
        "--permission-mode",
        "bypassPermissions",
        "--plugin-dir",
        "/opt/rdm/plugin",
        "--print",
        "--",
        PROMPT,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// SlopCodeBench's argv for its own `retry()` of the attempt.
fn scbench_retry_args() -> Vec<String> {
    let mut args = scbench_args();
    args.insert(3, "--continue".to_owned());
    args
}

/// `rdm phase list --format json`'s shape for `phases` `(number, status)`.
fn phases_json(phases: &[(u32, &str)]) -> String {
    let rows: Vec<serde_json::Value> = phases
        .iter()
        .map(|(n, status)| {
            let stem = format!("phase-{n}-checkpoint-{n}");
            serde_json::json!({
                "number": n,
                "stem": stem,
                "ref": format!("solution/{stem}"),
                "review_ref": format!("phase/solution/{stem}"),
                "title": format!("Checkpoint {n}"),
                "status": status,
            })
        })
        .collect();
    serde_json::to_string_pretty(&rows).expect("phases json")
}

/// `rdm roadmap list --format json`'s shape for `roadmaps`.
fn roadmaps_json(roadmaps: &[Roadmap]) -> String {
    let rows: Vec<serde_json::Value> = roadmaps
        .iter()
        .map(|(slug, phases)| {
            serde_json::json!({
                "done_phases": phases.iter().filter(|p| p.1 == "done").count(),
                "progress": "n/n done",
                "ref": slug,
                "review_ref": format!("roadmap/{slug}"),
                "slug": slug,
                "status": "in-progress",
                "title": format!("A title that quotes \"slug\": \"not-{slug}\""),
                "total_phases": phases.len(),
            })
        })
        .collect();
    serde_json::to_string_pretty(&rows).expect("roadmaps json")
}

/// Writes what the fake `rdm` lists for `roadmaps` into `dir`.
fn write_roadmaps(dir: &Path, roadmaps: &[Roadmap]) {
    std::fs::create_dir_all(dir).expect("mkdir");
    std::fs::write(dir.join("roadmaps.json"), roadmaps_json(roadmaps)).expect("roadmaps");
    for (slug, phases) in roadmaps {
        std::fs::write(dir.join(format!("phases.{slug}.json")), phases_json(phases))
            .expect("roadmap phases");
    }
}

/// A roadmap's slug and its `(number, status)` phases.
type Roadmap = (&'static str, Vec<(u32, &'static str)>);

/// One scenario: the plan repo's phases before the first call, the phases
/// each call leaves (`None` leaves them as they are) and each call's exit.
#[derive(Default)]
struct Scenario {
    /// The plan repo's roadmaps before the first call, for a wrapper that
    /// looks for each checkpoint's own roadmap.
    initial_roadmaps: Vec<Roadmap>,
    /// All roadmaps each call leaves; `None` leaves them as they are.
    roadmaps_after_call: Vec<Option<Vec<Roadmap>>>,
    /// Shell each call runs, with `$r` as the harness's root.
    call_scripts: Vec<&'static str>,
    initial: Option<Vec<(u32, &'static str)>>,
    after_call: Vec<Option<Vec<(u32, &'static str)>>>,
    exits: Vec<i32>,
    env: Vec<(&'static str, &'static str)>,
    /// Variables removed from the harness's defaults.
    unset: Vec<&'static str>,
    baseline: Option<&'static str>,
    /// Creates `$RDM_ROOT/.git` first, as an earlier checkpoint's call did.
    initialized: bool,
}

struct Harness {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Harness {
    fn new(s: &Scenario) -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(tmp.path()).expect("canonical tmp");
        for d in ["bin", "home", "plan", "tmp", "log", "script"] {
            std::fs::create_dir_all(root.join(d)).expect("mkdir");
        }
        if let Some(p) = &s.initial {
            std::fs::write(root.join("plan/phases.json"), phases_json(p)).expect("initial");
        }
        for (i, p) in s.after_call.iter().enumerate() {
            if let Some(p) = p {
                std::fs::write(
                    root.join(format!("script/phases.{}.json", i + 1)),
                    phases_json(p),
                )
                .expect("phases script");
            }
        }
        if !s.initial_roadmaps.is_empty() {
            write_roadmaps(&root.join("plan"), &s.initial_roadmaps);
        }
        for (i, roadmaps) in s.roadmaps_after_call.iter().enumerate() {
            if let Some(roadmaps) = roadmaps {
                write_roadmaps(&root.join(format!("script/repo.{}", i + 1)), roadmaps);
            }
        }
        for (i, script) in s.call_scripts.iter().enumerate() {
            std::fs::write(root.join(format!("script/call.{}.sh", i + 1)), script)
                .expect("call script");
        }
        for (i, e) in s.exits.iter().enumerate() {
            std::fs::write(root.join(format!("script/exit.{}", i + 1)), e.to_string())
                .expect("exit script");
        }
        if s.initialized {
            std::fs::create_dir_all(root.join("plan/.git")).expect("initialized plan repo");
        }
        if let Some(b) = s.baseline {
            std::fs::write(root.join("tmp/claude-rdm.baseline"), format!("{b}\n"))
                .expect("baseline");
        }
        let r = root.display();
        write_exe(
            &root.join("bin/claude"),
            &format!(
                r#"#!/bin/sh
r='{r}'
k=$(( $(cat "$r/count" 2>/dev/null || echo 0) + 1 ))
echo "$k" >"$r/count"
echo "claude $k" >>"$r/log/events"
printf '%s\0' "$@" >"$r/log/claude.$k"
printf 'CEILING=%s\nFORCE=%s\n' "${{CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS-unset}}" \
    "${{FORCE_AUTO_BACKGROUND_TASKS-unset}}" >"$r/log/claude.$k.env"
: >"$r/plan/call-$k"
if [ -f "$r/script/phases.$k.json" ]; then
    cp "$r/script/phases.$k.json" "$r/plan/phases.json"
fi
if [ -d "$r/script/repo.$k" ]; then
    cp "$r/script/repo.$k/"* "$r/plan/"
fi
if [ -f "$r/script/call.$k.sh" ]; then
    . "$r/script/call.$k.sh" >&2
fi
echo '{{"type":"result","call":'"$k"'}}'
e=0
if [ -f "$r/script/exit.$k" ]; then e=$(cat "$r/script/exit.$k"); fi
exit "$e"
"#
            ),
        );
        write_exe(
            &root.join("bin/rdm"),
            &format!(
                r#"#!/bin/sh
r='{r}'
log_rdm() {{
    n=$(( $(cat "$r/rdm-count" 2>/dev/null || echo 0) + 1 ))
    echo "$n" >"$r/rdm-count"
    printf '%s\0' "$@" >"$r/log/rdm.$n"
    echo "rdm $n" >>"$r/log/events"
}}
if [ "$1" = --root ] && [ "$3" = init ]; then
    log_rdm "$@"
    mkdir -p "$2/.git"
    printf '# init\n' >"$2/rdm.toml"
    echo "fake rdm: initialized $2"
    exit 0
fi
if [ "$1" = --root ] && [ "$3" = config ] && [ "$4" = set ] && [ "$#" -eq 6 ]; then
    log_rdm "$@"
    cp "$2/rdm.toml" "$r/log/rdm.$n.toml"
    echo "fake rdm: set $5"
    exit 0
fi
if [ "$1" = --root ] && [ "$3" = commit ] && [ "$4" = -m ] && [ "$#" -eq 5 ]; then
    log_rdm "$@"
    echo "fake rdm: committed"
    exit 0
fi
if [ "$*" = "--root $r/plan phase list --roadmap solution --project bench --format json" ]; then
    if [ -f "$r/plan/phases.json" ]; then
        cat "$r/plan/phases.json"
        exit 0
    fi
    echo "error: failed to list phases: roadmap not found: solution" >&2
    exit 1
fi
if [ "$*" = "--root $r/plan roadmap list --project bench --format json" ]; then
    if [ -f "$r/fail-roadmap-list" ]; then
        echo "error: cannot list roadmaps" >&2
        exit 1
    fi
    cat "$r/plan/roadmaps.json" 2>/dev/null || echo "[]"
    exit 0
fi
if [ "$*" = "--root $r/plan phase list --roadmap $6 --project bench --format json" ]; then
    if [ -f "$r/plan/phases.$6.json" ] && [ ! -f "$r/fail-phase-list.$6" ]; then
        cat "$r/plan/phases.$6.json"
        exit 0
    fi
    echo "error: cannot list the phases of $6" >&2
    exit 1
fi
echo "fake rdm: unexpected arguments: $*" >&2
exit 2
"#
            ),
        );
        Self { _tmp: tmp, root }
    }

    fn run(&self, args: &[String], s: &Scenario) -> Output {
        let before = self.calls();
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../bench/scbench/agent/claude-rdm.sh");
        let mut cmd = Command::new("sh");
        cmd.arg(script)
            .args(args)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.root.join("bin").display()),
            )
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("RDM_ROOT", self.root.join("plan"))
            .env("RDM_PROJECT", "bench")
            .env("RDM_ROADMAP", "solution")
            .env("RDM_PLAN_EXPORT_SUBDIR", "projects/-workspace/rdm-plan")
            .env("FORCE_AUTO_BACKGROUND_TASKS", "1")
            .env("RDM_SCBENCH_VERIFY", VERIFY)
            .env("CLAUDE_CODE_OAUTH_TOKEN", TOKEN);
        for (k, v) in &s.env {
            cmd.env(k, v);
        }
        for k in &s.unset {
            cmd.env_remove(k);
        }
        let out = cmd.output().expect("run claude-rdm.sh");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stdout.contains(TOKEN), "stdout leaks the token: {stdout}");
        assert!(!stderr.contains(TOKEN), "stderr leaks the token: {stderr}");
        let want: String = (before + 1..=self.calls())
            .map(|k| format!("{{\"type\":\"result\",\"call\":{k}}}\n"))
            .collect();
        assert_eq!(
            stdout, want,
            "stdout holds only claude's stream; stderr: {stderr}"
        );
        out
    }

    fn calls(&self) -> usize {
        std::fs::read_to_string(self.root.join("count"))
            .map_or(0, |s| s.trim().parse().expect("count"))
    }

    fn argv(&self, k: usize) -> Vec<String> {
        let raw = std::fs::read(self.root.join(format!("log/claude.{k}"))).expect("argv log");
        raw.split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8(s.to_vec()).expect("utf8 arg"))
            .collect()
    }

    /// Every fake-rdm call that set up the plan repo (init, config set,
    /// commit), each as its argv, in call order.
    fn rdm_setup_calls(&self) -> Vec<Vec<String>> {
        let n: usize = std::fs::read_to_string(self.root.join("rdm-count"))
            .map_or(0, |s| s.trim().parse().expect("rdm count"));
        (1..=n)
            .map(|k| {
                let raw =
                    std::fs::read(self.root.join(format!("log/rdm.{k}"))).expect("rdm argv log");
                raw.split(|b| *b == 0)
                    .filter(|s| !s.is_empty())
                    .map(|s| String::from_utf8(s.to_vec()).expect("utf8 arg"))
                    .collect()
            })
            .collect()
    }

    /// The fakes' calls in order, as `claude <k>` / `rdm <k>` lines.
    fn events(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.join("log/events"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn env_log(&self, k: usize) -> String {
        std::fs::read_to_string(self.root.join(format!("log/claude.{k}.env"))).expect("env log")
    }

    fn export_dir(&self) -> PathBuf {
        self.root.join("home/.claude/projects/-workspace/rdm-plan")
    }
}

fn write_exe(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).expect("write fake");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Call `k`'s argv is the resume of `original`: `--continue` (unless
/// `original` holds one), `original` up to `--`, then `--` and a
/// continuation prompt other than [`PROMPT`].
fn assert_resume_argv(argv: &[String], original: &[String], add_continue: bool) {
    let sep = original.iter().position(|a| a == "--").expect("--");
    let mut want: Vec<String> = Vec::new();
    if add_continue {
        want.push("--continue".to_owned());
    }
    want.extend_from_slice(&original[..sep]);
    want.push("--".to_owned());
    assert_eq!(argv.len(), want.len() + 1, "{argv:?}");
    assert_eq!(&argv[..want.len()], want.as_slice(), "{argv:?}");
    let prompt = &argv[want.len()];
    assert!(!prompt.is_empty() && prompt != PROMPT, "{prompt}");
}

#[test]
fn resumes_once_until_the_phase_settles() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "in-progress")]), Some(vec![(1, "done")])],
        exits: vec![0, 0],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    let args = scbench_args();
    let out = h.run(&args, &s);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(h.calls(), 2);
    assert_eq!(h.argv(1), args);
    assert_resume_argv(&h.argv(2), &args, true);
    assert!(
        stderr(&out).contains("claude-rdm: phase 1 is in-progress; resuming (1/6)"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn scbench_retry_is_not_given_a_second_continue() {
    // The previous attempt created phase 2 over a baseline of 1; a
    // recomputed baseline (2) would never see phase 2 settle.
    let s = Scenario {
        initial: Some(vec![(1, "done"), (2, "in-progress")]),
        after_call: vec![None, Some(vec![(1, "done"), (2, "done")])],
        exits: vec![0, 0],
        baseline: Some("1"),
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    let args = scbench_retry_args();
    let out = h.run(&args, &s);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(h.calls(), 2);
    let argv = h.argv(2);
    assert_eq!(argv.iter().filter(|a| *a == "--continue").count(), 1);
    assert_resume_argv(&argv, &args, false);
    assert_eq!(
        std::fs::read_to_string(h.root.join("tmp/claude-rdm.baseline")).expect("baseline"),
        "1\n"
    );
}

#[test]
fn a_checkpoint_without_its_new_phase_resumes() {
    let s = Scenario {
        initial: Some(vec![(1, "done")]),
        after_call: vec![None, Some(vec![(1, "done"), (2, "done")])],
        exits: vec![0, 0],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(h.calls(), 2);
    assert!(
        stderr(&out).contains("claude-rdm: phase none is missing; resuming (1/6)"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn raises_the_print_background_ceiling_only_when_unset() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "done")])],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(h.env_log(1), "CEILING=7200000\nFORCE=1\n");

    let preset = Scenario {
        after_call: vec![Some(vec![(1, "done")])],
        env: vec![("CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS", "5")],
        ..Scenario::default()
    };
    let h = Harness::new(&preset);
    ok_status(&h.run(&scbench_args(), &preset));
    assert_eq!(h.env_log(1), "CEILING=5\nFORCE=1\n");
}

fn ok_status(out: &Output) {
    assert_eq!(out.status.code(), Some(0), "{}", stderr(out));
}

/// AC2's scenario: never settles, `RDM_RESUME_MAX=2`, exits 11, 12, 13.
fn never_settles() -> Scenario {
    Scenario {
        after_call: vec![Some(vec![(1, "in-progress")])],
        exits: vec![11, 12, 13],
        env: vec![("RDM_RESUME_MAX", "2")],
        ..Scenario::default()
    }
}

#[test]
fn stops_after_resume_max_with_the_last_exit_status() {
    let s = never_settles();
    let h = Harness::new(&s);
    let args = scbench_args();
    let out = h.run(&args, &s);
    assert_eq!(out.status.code(), Some(13), "{}", stderr(&out));
    assert_eq!(h.calls(), 3);
    assert_resume_argv(&h.argv(2), &args, true);
    assert_resume_argv(&h.argv(3), &args, true);
    assert!(
        stderr(&out).contains("claude-rdm: checkpoint not settled after 2 resume(s)"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_settled_first_call_does_not_resume() {
    for status in ["done", "blocked", "wont-fix"] {
        let s = Scenario {
            after_call: vec![Some(vec![(1, status)])],
            ..Scenario::default()
        };
        let h = Harness::new(&s);
        let out = h.run(&scbench_args(), &s);
        assert_eq!(out.status.code(), Some(0), "{status}: {}", stderr(&out));
        assert_eq!(h.calls(), 1, "{status}");
        assert!(
            !stderr(&out).contains("resuming"),
            "{status}: {}",
            stderr(&out)
        );
    }
}

#[test]
fn a_reviewed_phase_does_not_settle() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "reviewed")]), Some(vec![(1, "done")])],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(h.calls(), 2);
    assert!(
        stderr(&out).contains("claude-rdm: phase 1 is reviewed; resuming (1/6)"),
        "{}",
        stderr(&out)
    );
}

/// A scenario whose phase never settles, whose first call exits 7, with
/// `env` over the defaults.
fn never_settles_with(env: Vec<(&'static str, &'static str)>) -> Scenario {
    Scenario {
        after_call: vec![Some(vec![(1, "in-progress")])],
        exits: vec![7, 8, 9],
        env,
        ..Scenario::default()
    }
}

#[test]
fn an_invalid_resume_max_does_not_resume() {
    let s = never_settles_with(vec![("RDM_RESUME_MAX", "abc")]);
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    assert_eq!(out.status.code(), Some(7), "{}", stderr(&out));
    assert_eq!(h.calls(), 1);
    assert!(
        stderr(&out)
            .contains("claude-rdm: RDM_RESUME_MAX=abc is not a non-negative integer; not resuming"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_zero_resume_max_does_not_resume() {
    let s = never_settles_with(vec![("RDM_RESUME_MAX", "0")]);
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    assert_eq!(out.status.code(), Some(7), "{}", stderr(&out));
    assert_eq!(h.calls(), 1);
    assert!(
        stderr(&out).contains("claude-rdm: checkpoint not settled after 0 resume(s)"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn arguments_without_a_separator_are_not_resumed() {
    let s = never_settles_with(Vec::new());
    let h = Harness::new(&s);
    let args: Vec<String> = ["--model", "m", "--print", PROMPT]
        .map(str::to_owned)
        .to_vec();
    let out = h.run(&args, &s);
    assert_eq!(out.status.code(), Some(7), "{}", stderr(&out));
    assert_eq!(h.calls(), 1);
    assert_eq!(h.argv(1), args);
    assert!(
        stderr(&out)
            .contains("claude-rdm: phase 1 is in-progress; no -- in the arguments, not resuming"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn every_claude_exit_exports_the_plan_repo() {
    let s = never_settles();
    let h = Harness::new(&s);
    h.run(&scbench_args(), &s);
    let mut names: Vec<String> = std::fs::read_dir(h.export_dir())
        .expect("export dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["000001.tar", "000002.tar", "000003.tar"]);
    for k in 1..=3 {
        let into = h.root.join(format!("extract-{k}"));
        std::fs::create_dir_all(&into).expect("mkdir");
        let status = Command::new("tar")
            .arg("-xf")
            .arg(h.export_dir().join(format!("{k:06}.tar")))
            .arg("-C")
            .arg(&into)
            .status()
            .expect("tar");
        assert!(status.success(), "tar -xf {k}");
        assert!(
            into.join(format!("call-{k}")).exists(),
            "export {k} holds call-{k}"
        );
        assert!(
            !into.join(format!("call-{}", k + 1)).exists(),
            "export {k} was written before call {}",
            k + 1
        );
        assert!(
            into.join(".git").is_dir(),
            "export {k} holds the plan repo's .git"
        );
    }
}

/// `rdm --root <plan> <rest>` as the fake rdm logs it.
fn rdm_argv(h: &Harness, rest: &[&str]) -> Vec<String> {
    let mut v = vec![
        "--root".to_owned(),
        h.root.join("plan").display().to_string(),
    ];
    v.extend(rest.iter().map(|s| (*s).to_owned()));
    v
}

#[test]
fn first_call_sets_the_verify_gate_and_commits_before_claude_runs() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "in-progress")]), Some(vec![(1, "done")])],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(
        h.rdm_setup_calls(),
        [
            rdm_argv(&h, &["init", "--default-project", "bench"]),
            rdm_argv(&h, &["config", "set", "dispatch.verify", VERIFY]),
            rdm_argv(&h, &["commit", "-m", "chore(bench): initialize plan repo"]),
        ]
    );
    assert_eq!(
        h.events(),
        ["rdm 1", "rdm 2", "rdm 3", "claude 1", "claude 2"],
        "set up once, before the first claude call, never on a resume"
    );
}

#[test]
fn a_later_call_never_resets_the_verify_gate() {
    let s = Scenario {
        initial: Some(vec![(1, "done")]),
        after_call: vec![Some(vec![(1, "done"), (2, "done")])],
        initialized: true,
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(h.rdm_setup_calls(), Vec::<Vec<String>>::new());
    assert_eq!(h.events(), ["claude 1"]);
}

#[test]
fn without_a_verify_command_the_wrapper_only_inits_and_commits() {
    for (env, unset) in [
        (vec![("RDM_SCBENCH_VERIFY", "")], vec![]),
        (vec![], vec!["RDM_SCBENCH_VERIFY"]),
    ] {
        let s = Scenario {
            after_call: vec![Some(vec![(1, "done")])],
            env,
            unset,
            ..Scenario::default()
        };
        let h = Harness::new(&s);
        ok_status(&h.run(&scbench_args(), &s));
        assert_eq!(
            h.rdm_setup_calls(),
            [
                rdm_argv(&h, &["init", "--default-project", "bench"]),
                rdm_argv(&h, &["commit", "-m", "chore(bench): initialize plan repo"]),
            ]
        );
    }
}

#[test]
fn first_call_applies_each_config_override_after_the_gate_and_before_the_commit() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "done")])],
        env: vec![("RDM_SCBENCH_CONFIG", "default_branch=0")],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(
        h.rdm_setup_calls(),
        [
            rdm_argv(&h, &["init", "--default-project", "bench"]),
            rdm_argv(&h, &["config", "set", "dispatch.verify", VERIFY]),
            rdm_argv(&h, &["config", "set", "default_branch", "0"]),
            rdm_argv(&h, &["commit", "-m", "chore(bench): initialize plan repo"]),
        ]
    );
    assert_eq!(h.events(), ["rdm 1", "rdm 2", "rdm 3", "rdm 4", "claude 1"]);
}

#[test]
fn a_config_value_holding_an_equals_sign_is_passed_whole_and_blank_lines_are_skipped() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "done")])],
        env: vec![("RDM_SCBENCH_CONFIG", "a.b=x=y z\n\ndefault_branch=2\n")],
        unset: vec!["RDM_SCBENCH_VERIFY"],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(
        h.rdm_setup_calls(),
        [
            rdm_argv(&h, &["init", "--default-project", "bench"]),
            rdm_argv(&h, &["config", "set", "a.b", "x=y z"]),
            rdm_argv(&h, &["config", "set", "default_branch", "2"]),
            rdm_argv(&h, &["commit", "-m", "chore(bench): initialize plan repo"]),
        ]
    );
}

#[test]
fn a_malformed_config_line_stops_the_wrapper_before_init_and_claude() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "done")])],
        env: vec![("RDM_SCBENCH_CONFIG", "default_branch=1\nbogus")],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    assert!(!out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("claude-rdm: malformed RDM_SCBENCH_CONFIG line"),
        "{}",
        stderr(&out)
    );
    assert_eq!(h.calls(), 0, "claude never runs");
    assert_eq!(
        h.events(),
        Vec::<String>::new(),
        "checked before init, so a retry finds no half-set-up plan repo"
    );
}

#[test]
fn a_later_call_applies_no_config_override() {
    let s = Scenario {
        initial: Some(vec![(1, "done")]),
        after_call: vec![Some(vec![(1, "done"), (2, "done")])],
        initialized: true,
        env: vec![("RDM_SCBENCH_CONFIG", "default_branch=0")],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(h.rdm_setup_calls(), Vec::<Vec<String>>::new());
    assert_eq!(h.events(), ["claude 1"]);
}

const MODELS: &str = "[models]\nplan_floor = \"large\"\n";

#[test]
fn first_call_appends_the_models_document_after_init_and_before_the_first_config_set() {
    let s = Scenario {
        after_call: vec![Some(vec![(1, "done")])],
        env: vec![
            ("RDM_SCBENCH_MODELS", MODELS),
            ("RDM_SCBENCH_CONFIG", "default_branch=0"),
        ],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(
        h.rdm_setup_calls(),
        [
            rdm_argv(&h, &["init", "--default-project", "bench"]),
            rdm_argv(&h, &["config", "set", "dispatch.verify", VERIFY]),
            rdm_argv(&h, &["config", "set", "default_branch", "0"]),
            rdm_argv(&h, &["commit", "-m", "chore(bench): initialize plan repo"]),
        ]
    );
    let seen = std::fs::read_to_string(h.root.join("log/rdm.2.toml"))
        .expect("rdm.toml as the first config set saw it");
    assert_eq!(seen, format!("# init\n\n{MODELS}\n"));
}

#[test]
fn a_later_call_appends_no_models_document() {
    let s = Scenario {
        initial: Some(vec![(1, "done")]),
        after_call: vec![Some(vec![(1, "done"), (2, "done")])],
        initialized: true,
        env: vec![("RDM_SCBENCH_MODELS", MODELS)],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    std::fs::write(h.root.join("plan/rdm.toml"), "# committed\n").expect("rdm.toml");
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(h.rdm_setup_calls(), Vec::<Vec<String>>::new());
    assert_eq!(
        std::fs::read_to_string(h.root.join("plan/rdm.toml")).expect("rdm.toml"),
        "# committed\n"
    );
}

// --- One roadmap per checkpoint ---------------------------------------------

/// `s` run as the roadmap-lane arm's wrapper: one roadmap per checkpoint, and
/// no fixed roadmap in the environment.
fn per_checkpoint(mut s: Scenario) -> Scenario {
    s.env.push(("RDM_SCBENCH_ROADMAP_PER", "checkpoint"));
    s.unset.push("RDM_ROADMAP");
    s
}

/// Runs `s` as [`per_checkpoint`] and returns its harness and output.
fn run_per_checkpoint(s: Scenario) -> (Harness, Output) {
    let s = per_checkpoint(s);
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    (h, out)
}

/// A checkpoint whose calls leave `roadmaps`, each with exit 0.
fn calls_leaving(roadmaps: Vec<Vec<Roadmap>>) -> Scenario {
    Scenario {
        roadmaps_after_call: roadmaps.into_iter().map(Some).collect(),
        ..Scenario::default()
    }
}

#[test]
fn without_the_checkpoint_mode_the_resume_prompt_names_the_fixed_roadmap() {
    let want = "Continue this SlopCodeBench checkpoint. Your previous claude process exited \
        before the checkpoint settled: its phase of roadmap `solution` has not reached `done`, \
        `blocked` or `wont-fix`. Any background task, subagent or Workflow that process was \
        running was stopped when it exited, and no result or notification from it will arrive. \
        This is the same checkpoint: if you already created its phase, do not create another. \
        Keep following every rule and step of this session's first prompt. Check where the \
        checkpoint stands with `rdm phase list --roadmap solution --project bench --format \
        json` and the phase's plans and reviews, redo in the foreground any step whose result \
        you never received, and carry on from there. Do not end a turn while a background task \
        you started is still running; wait for its result first. If the first prompt's rules \
        tell you to stop, end with the same one-line summary.";
    for env in [vec![], vec![("RDM_SCBENCH_ROADMAP_PER", "problem")]] {
        let s = Scenario {
            after_call: vec![Some(vec![(1, "in-progress")]), Some(vec![(1, "done")])],
            env,
            ..Scenario::default()
        };
        let h = Harness::new(&s);
        ok_status(&h.run(&scbench_args(), &s));
        assert_eq!(h.calls(), 2);
        assert_eq!(h.argv(2).last().map(String::as_str), Some(want));
    }
}

#[test]
fn a_checkpoint_resumes_until_every_phase_of_its_roadmap_is_done() {
    let (h, out) = run_per_checkpoint(calls_leaving(vec![
        vec![("cp-1", vec![(1, "done"), (2, "done"), (3, "not-started")])],
        vec![("cp-1", vec![(1, "done"), (2, "done"), (3, "done")])],
    ]));
    ok_status(&out);
    assert_eq!(h.calls(), 2);
    assert_resume_argv(&h.argv(2), &scbench_args(), true);
    assert!(
        stderr(&out).contains("claude-rdm: 2/3 phases landed; resuming (1/6)"),
        "{}",
        stderr(&out)
    );
}

/// The identity and configuration git runs with inside a scenario.
const GIT_ENV: [(&str, &str); 6] = [
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_AUTHOR_NAME", "Bench Test"),
    ("GIT_AUTHOR_EMAIL", "bench@example.invalid"),
    ("GIT_COMMITTER_NAME", "Bench Test"),
    ("GIT_COMMITTER_EMAIL", "bench@example.invalid"),
];

#[test]
fn a_parked_phase_ends_the_checkpoint_and_the_landed_commit_stays_on_main() {
    let mut s = calls_leaving(vec![vec![(
        "cp-1",
        vec![(1, "done"), (2, "blocked"), (3, "not-started")],
    )]]);
    s.call_scripts = vec![
        r#"set -e
mkdir "$r/workspace"
cd "$r/workspace"
git init -q -b main
git commit -q --allow-empty -m setup
git checkout -q -b roadmap/cp-1
git commit -q --allow-empty -m landed-phase
git checkout -q main
git merge -q --ff-only roadmap/cp-1
git checkout -q roadmap/cp-1
git commit -q --allow-empty -m parked-phase
git checkout -q main
"#,
    ];
    s.env = GIT_ENV.to_vec();
    let (h, out) = run_per_checkpoint(s);
    ok_status(&out);
    assert_eq!(h.calls(), 1);
    assert!(!stderr(&out).contains("resuming"), "{}", stderr(&out));
    let subjects = |branch: &str| -> Vec<String> {
        let log = Command::new("git")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", h.root.join("home"))
            .envs(GIT_ENV)
            .arg("-C")
            .arg(h.root.join("workspace"))
            .args(["log", "--format=%s", branch])
            .output()
            .expect("git log");
        assert!(log.status.success(), "{}", stderr(&log));
        String::from_utf8_lossy(&log.stdout)
            .lines()
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(subjects("main"), ["landed-phase", "setup"]);
    assert_eq!(
        subjects("roadmap/cp-1"),
        ["parked-phase", "landed-phase", "setup"]
    );
}

#[test]
fn a_continuation_is_settled_by_its_own_roadmap_only() {
    for earlier in [
        vec![(1, "done"), (2, "done")],
        vec![(1, "done"), (2, "blocked"), (3, "not-started")],
        vec![(1, "done"), (2, "in-progress")],
    ] {
        let ctx = format!("{earlier:?}");
        let old = ("cp-1", earlier);
        let with = |new: Vec<(u32, &'static str)>| vec![old.clone(), ("cp-2", new)];

        let mut s = calls_leaving(vec![with(vec![(1, "done"), (2, "done")])]);
        s.initial_roadmaps = vec![old.clone()];
        s.initialized = true;
        let (h, out) = run_per_checkpoint(s);
        ok_status(&out);
        assert_eq!(h.calls(), 1, "{ctx}: a done roadmap settles");

        let mut s = calls_leaving(vec![
            vec![old.clone()],
            with(vec![(1, "done"), (2, "reviewed")]),
            with(vec![(1, "done"), (2, "done")]),
        ]);
        s.initial_roadmaps = vec![old.clone()];
        s.initialized = true;
        let (h, out) = run_per_checkpoint(s);
        ok_status(&out);
        assert_eq!(h.calls(), 3, "{ctx}: {}", stderr(&out));
        let prompt = |k| h.argv(k).pop().expect("prompt");
        for k in [2, 3] {
            assert!(!prompt(k).contains("cp-1"), "{ctx}: {}", prompt(k));
        }
        assert!(!prompt(2).contains("cp-2"), "{ctx}: {}", prompt(2));
        assert!(prompt(3).contains("`cp-2`"), "{ctx}: {}", prompt(3));
    }
}

#[test]
fn a_roadmap_whose_slug_is_part_of_an_earlier_one_is_the_checkpoints_own() {
    let old = ("todo-cli", vec![(1, "done")]);
    let mut s = calls_leaving(vec![vec![old.clone(), ("todo", vec![(1, "done")])]]);
    s.initial_roadmaps = vec![old];
    s.initialized = true;
    let (h, out) = run_per_checkpoint(s);
    ok_status(&out);
    assert_eq!(h.calls(), 1, "{}", stderr(&out));
}

#[test]
fn a_checkpoint_without_a_phase_resumes() {
    for before in [vec![], vec![("cp-1", vec![])]] {
        let (h, out) = run_per_checkpoint(calls_leaving(vec![
            before,
            vec![("cp-1", vec![(1, "done")])],
        ]));
        ok_status(&out);
        assert_eq!(h.calls(), 2);
        assert!(
            stderr(&out).contains("claude-rdm: no phase yet; resuming (1/6)"),
            "{}",
            stderr(&out)
        );
    }
}

#[test]
fn the_phases_of_two_new_roadmaps_count_together() {
    let (h, out) = run_per_checkpoint(calls_leaving(vec![
        vec![
            ("cp-1", vec![(1, "done")]),
            ("cp-1b", vec![(1, "in-progress")]),
        ],
        vec![("cp-1", vec![(1, "done")]), ("cp-1b", vec![(1, "done")])],
    ]));
    ok_status(&out);
    assert_eq!(h.calls(), 2);
    assert!(
        stderr(&out).contains("claude-rdm: 1/2 phases landed; resuming (1/6)"),
        "{}",
        stderr(&out)
    );

    let (h, out) = run_per_checkpoint(calls_leaving(vec![vec![
        ("cp-1", vec![(1, "done")]),
        ("stray", vec![]),
    ]]));
    ok_status(&out);
    assert_eq!(h.calls(), 1, "a stray empty roadmap holds nothing open");
}

#[test]
fn a_wont_fix_phase_settles_only_with_no_open_phase_left() {
    let (h, out) = run_per_checkpoint(calls_leaving(vec![
        vec![("cp-1", vec![(1, "wont-fix"), (2, "not-started")])],
        vec![("cp-1", vec![(1, "wont-fix"), (2, "done")])],
    ]));
    ok_status(&out);
    assert_eq!(h.calls(), 2);
}

#[test]
fn a_listing_that_fails_after_a_call_does_not_settle() {
    let mut s = calls_leaving(vec![vec![
        ("cp-1", vec![(1, "done")]),
        ("cp-1b", vec![(1, "not-started")]),
    ]]);
    s.roadmaps_after_call.push(None);
    s.roadmaps_after_call
        .push(Some(vec![("cp-1b", vec![(1, "done")])]));
    s.call_scripts = vec![
        // The listing of one of the two roadmaps fails.
        "touch \"$r/fail-phase-list.cp-1b\"\n",
        "touch \"$r/fail-roadmap-list\"\n",
        "rm \"$r/fail-phase-list.cp-1b\" \"$r/fail-roadmap-list\"\n",
    ];
    let (h, out) = run_per_checkpoint(s);
    ok_status(&out);
    assert_eq!(h.calls(), 3, "{}", stderr(&out));
}

#[test]
fn scbench_retry_keeps_the_roadmap_baseline() {
    // The attempt before the retry made cp-2, so a baseline taken now would
    // hold it and never see it settle.
    let mut s = per_checkpoint(calls_leaving(vec![vec![
        ("cp-1", vec![(1, "blocked")]),
        ("cp-2", vec![(1, "done")]),
    ]]));
    s.initial_roadmaps = vec![
        ("cp-1", vec![(1, "blocked")]),
        ("cp-2", vec![(1, "in-progress")]),
    ];
    s.baseline = Some("cp-1");
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_retry_args(), &s));
    assert_eq!(h.calls(), 1);
}

/// The names and texts of the baselines the wrapper exported, in order.
fn exported_baselines(h: &Harness) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = std::fs::read_dir(h.export_dir())
        .expect("export dir")
        .map(|e| e.expect("entry"))
        .filter(|e| e.path().extension().is_some_and(|x| x == "baseline"))
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).expect("baseline");
            (e.file_name().to_string_lossy().into_owned(), text)
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_export_has_the_roadmaps_from_before_its_checkpoint_beside_it() {
    let cp1 = || ("cp-1", vec![(1, "blocked")]);
    let cp2 = |status| ("cp-2", vec![(1, status)]);
    let mut s = per_checkpoint(calls_leaving(vec![
        vec![cp1()],
        vec![cp1(), cp2("in-progress")],
        vec![cp1(), cp2("in-progress")],
        vec![cp1(), cp2("done")],
        vec![cp1(), cp2("done"), ("cp-3", vec![(1, "done")])],
    ]));
    s.env.push(("RDM_RESUME_MAX", "1"));
    let h = Harness::new(&s);
    // The second checkpoint stops at the cap in call 3, and its retry in call
    // 4 finds the roadmap that it made before.
    for args in [
        scbench_args(),
        scbench_args(),
        scbench_retry_args(),
        scbench_args(),
    ] {
        ok_status(&h.run(&args, &s));
    }
    assert_eq!(h.calls(), 5);
    let want = ["\n", "cp-1\n", "cp-1\n", "cp-1\n", "cp-1\ncp-2\n"];
    let want: Vec<(String, String)> = (1..)
        .zip(want)
        .map(|(k, text)| (format!("{k:06}.baseline"), text.to_owned()))
        .collect();
    assert_eq!(exported_baselines(&h), want);
}

#[test]
fn a_session_that_empties_the_temp_directory_does_not_lose_the_baseline() {
    let old = || ("cp-1", vec![(1, "blocked")]);
    let mut s = per_checkpoint(calls_leaving(vec![
        vec![old(), ("cp-2", vec![(1, "in-progress")])],
        vec![old(), ("cp-2", vec![(1, "done")])],
    ]));
    s.initial_roadmaps = vec![old()];
    s.initialized = true;
    s.call_scripts = vec!["rm \"$r/tmp/\"*\n"];
    let h = Harness::new(&s);
    ok_status(&h.run(&scbench_args(), &s));
    assert_eq!(h.calls(), 2, "cp-1 is not the checkpoint's");
    let texts: Vec<String> = exported_baselines(&h).into_iter().map(|b| b.1).collect();
    assert_eq!(texts, ["cp-1\n", "cp-1\n"]);
}

#[test]
fn a_failing_first_listing_stops_the_wrapper_and_leaves_no_old_baseline() {
    // The file an earlier checkpoint left lacks that checkpoint's own cp-1.
    let mut s = per_checkpoint(calls_leaving(vec![
        vec![("cp-1", vec![(1, "done")])],
        vec![("cp-1", vec![(1, "done")]), ("cp-2", vec![(1, "done")])],
    ]));
    s.initial_roadmaps = vec![("cp-1", vec![(1, "done")])];
    s.initialized = true;
    s.baseline = Some("");
    let h = Harness::new(&s);
    let fail = h.root.join("fail-roadmap-list");
    std::fs::write(&fail, "").expect("fail the listing");
    let out = h.run(&scbench_args(), &s);
    assert!(!out.status.success(), "{}", stderr(&out));
    assert_eq!(h.calls(), 0, "claude never runs");

    // The retry takes its own baseline, so cp-1 does not settle cp-2's
    // checkpoint.
    std::fs::remove_file(&fail).expect("listing works again");
    let out = h.run(&scbench_retry_args(), &s);
    ok_status(&out);
    assert_eq!(h.calls(), 2, "{}", stderr(&out));
}

#[test]
fn a_baseline_that_cannot_be_written_is_left_out_and_the_tar_is_still_exported() {
    let mut s = per_checkpoint(calls_leaving(vec![vec![("cp-1", vec![(1, "done")])]]));
    s.exits = vec![7];
    let h = Harness::new(&s);
    std::fs::create_dir_all(h.export_dir()).expect("export dir");
    // A link rather than a directory: both stop the write, but `rm -f` cannot
    // remove a directory, so it would hide whether the wrapper clears the path.
    std::os::unix::fs::symlink(
        h.root.join("missing/target"),
        h.export_dir().join("000001.baseline"),
    )
    .expect("dangling link");
    let out = h.run(&scbench_args(), &s);
    assert_eq!(out.status.code(), Some(7), "{}", stderr(&out));
    assert_eq!(h.calls(), 1, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("claude-rdm: baseline export failed"),
        "{}",
        stderr(&out)
    );
    // Listing the directory also shows a link whose target is missing.
    let names: Vec<String> = std::fs::read_dir(h.export_dir())
        .expect("export dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["000001.tar"], "{}", stderr(&out));
}

#[test]
fn the_cap_bounds_the_resumes_since_the_last_landed_phase() {
    let mut s = calls_leaving(vec![vec![("cp-1", vec![(1, "done"), (2, "in-progress")])]]);
    s.env = vec![("RDM_RESUME_MAX", "2")];
    s.exits = vec![0, 0, 5];
    let (h, out) = run_per_checkpoint(s);
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
    assert_eq!(h.calls(), 3, "no progress after the first call");

    let mut s = calls_leaving(vec![
        vec![(
            "cp-1",
            vec![(1, "done"), (2, "not-started"), (3, "not-started")],
        )],
        vec![("cp-1", vec![(1, "done"), (2, "done"), (3, "not-started")])],
        vec![("cp-1", vec![(1, "done"), (2, "done"), (3, "done")])],
    ]);
    s.env = vec![("RDM_RESUME_MAX", "1")];
    let (h, out) = run_per_checkpoint(s);
    ok_status(&out);
    assert_eq!(h.calls(), 3, "each landed phase renews the budget");
    assert!(!stderr(&out).contains("not settled"), "{}", stderr(&out));
}

#[test]
fn a_count_of_landed_phases_that_drops_and_recovers_does_not_renew_the_budget() {
    let mut s = calls_leaving(vec![vec![("cp-1", vec![(1, "done"), (2, "in-progress")])]]);
    s.env = vec![("RDM_RESUME_MAX", "2")];
    // The listing fails after the second call only, so the wrapper counts
    // one landed phase, then none, then one again.
    s.call_scripts = vec![
        "",
        "touch \"$r/fail-phase-list.cp-1\"\n",
        "rm \"$r/fail-phase-list.cp-1\"\n",
    ];
    let (h, out) = run_per_checkpoint(s);
    ok_status(&out);
    let err = stderr(&out);
    assert_eq!(h.calls(), 3, "{err}");
    for line in [
        "claude-rdm: 1/2 phases landed; resuming (1/2)",
        "claude-rdm: the checkpoint's phases could not be read; resuming (2/2)",
        "claude-rdm: checkpoint not settled after 2 resume(s) without a newly landed phase",
    ] {
        assert!(err.contains(line), "{line}: {err}");
    }
}

#[test]
fn an_unknown_roadmap_mode_stops_the_wrapper_before_init_and_claude() {
    let s = Scenario {
        env: vec![("RDM_SCBENCH_ROADMAP_PER", "phase")],
        ..Scenario::default()
    };
    let h = Harness::new(&s);
    let out = h.run(&scbench_args(), &s);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert_eq!(h.events(), Vec::<String>::new());
}
