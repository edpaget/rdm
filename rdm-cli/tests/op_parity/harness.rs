//! Copies of the template, the two parity comparisons, and the row macros.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Output;

use regex::Regex;
use serde_json::Value;
use tempfile::TempDir;

use crate::fixture::template;
use crate::redact::Redactor;
use crate::sandbox::Sandbox;
use crate::seeded_plan::SESSION;

/// The sandbox directories a copy carries over from the template.
const SANDBOX_DIRS: &[&str] = &["home", "xdg-config", "xdg-data", "xdg-state", "xdg-cache"];

/// One copy of the template plan repo with its own sandbox. The code repo
/// is not copied: every copy shares the template's, read-only.
pub struct Repo {
    /// The copy's root.
    pub dir: TempDir,
    /// `<dir>/plan`.
    pub plan: PathBuf,
    /// The copy's user context.
    pub sandbox: Sandbox,
}

/// A fresh copy of the template: the plan repo (`.git` included, so HEAD
/// and every SHA are the template's) and the sandbox directories.
pub fn fresh() -> Repo {
    let template = template();
    let dir = TempDir::new().expect("a temp dir");
    copy_dir(&template.plan, &dir.path().join("plan"));
    for name in SANDBOX_DIRS {
        let from = template.root.join(name);
        if from.exists() {
            copy_dir(&from, &dir.path().join(name));
        }
    }
    let sandbox = Sandbox::new(dir.path()).unwrap_or_else(|f| panic!("{f}"));
    Repo {
        plan: dir.path().join("plan"),
        dir,
        sandbox,
    }
}

/// Copies directory `from` to `to`, recursively, symlinks as symlinks.
pub fn copy_dir(from: &Path, to: &Path) {
    copy_dir_with(from, to, || {});
}

/// [`copy_dir`], calling `listed` once `from` has been listed and before any
/// of its entries is copied.
pub fn copy_dir_with(from: &Path, to: &Path, listed: impl FnOnce()) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("create {}: {e}", to.display()));
    let entries: Vec<_> = std::fs::read_dir(from)
        .unwrap_or_else(|e| panic!("read {}: {e}", from.display()))
        .map(|entry| entry.expect("a directory entry"))
        .collect();
    listed();
    for entry in entries {
        let kind = entry.file_type().expect("a file type");
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target);
        } else if kind.is_symlink() {
            let link = std::fs::read_link(entry.path()).expect("a symlink target");
            std::os::unix::fs::symlink(link, &target).expect("a symlink");
        } else {
            std::fs::copy(entry.path(), &target)
                .unwrap_or_else(|e| panic!("copy {}: {e}", entry.path().display()));
        }
    }
}

/// How a row runs beyond its arguments.
#[derive(Debug, Clone, Default)]
pub struct Opts {
    /// The working directory (the copy's root when `None`; a relative path
    /// is taken from the copy's root, so `plan` is the copy's plan repo).
    pub cwd: Option<PathBuf>,
    /// `--context KEY=VALUE` entries for the operation.
    pub context: Vec<(String, String)>,
    /// Extra environment for both sides.
    pub env: Vec<(String, String)>,
    /// Whether the command may exit nonzero after printing its JSON, as
    /// `rdm link check` does on a broken link (the exit is the adapter's).
    pub cli_may_fail: bool,
}

impl Opts {
    /// Runs from `cwd`.
    pub fn cwd(mut self, cwd: impl Into<PathBuf>) -> Opts {
        self.cwd = Some(cwd.into());
        self
    }

    /// Adds the context entry `key=value` to the operation's call.
    pub fn context(mut self, key: &str, value: &str) -> Opts {
        self.context.push((key.to_string(), value.to_string()));
        self
    }

    /// Lets the command exit nonzero after printing its JSON.
    pub fn cli_may_fail(mut self) -> Opts {
        self.cli_may_fail = true;
        self
    }

    /// Sets `key=value` in both sides' environment.
    pub fn env(mut self, key: &str, value: &str) -> Opts {
        self.env.push((key.to_string(), value.to_string()));
        self
    }
}

impl Repo {
    /// Runs `rdm --root <plan> <args>` under the copy's sandbox.
    pub fn run(&self, args: &[String], opts: &Opts) -> Output {
        let mut cmd = self.sandbox.rdm();
        cmd.arg("--root")
            .arg(&self.plan)
            .args(args)
            .env("RDM_SESSION", SESSION)
            .current_dir(match &opts.cwd {
                Some(cwd) if cwd.is_relative() => self.dir.path().join(cwd),
                Some(cwd) => cwd.clone(),
                None => self.dir.path().to_path_buf(),
            });
        for (key, value) in &opts.env {
            cmd.env(key, value);
        }
        cmd.output()
            .unwrap_or_else(|e| panic!("running rdm {args:?}: {e}"))
    }

    /// [`run`](Self::run), requiring success; returns stdout.
    pub fn ok(&self, args: &[String], opts: &Opts) -> String {
        let out = self.run(args, opts);
        assert!(
            out.status.success(),
            "`rdm {}` failed ({:?}):\n{}",
            args.join(" "),
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf-8 stdout")
    }

    /// `rdm --format json <cli>`.
    pub fn cli_json(&self, cli: &[String], opts: &Opts) -> String {
        let mut args = vec!["--format".to_string(), "json".to_string()];
        args.extend(cli.iter().cloned());
        if opts.cli_may_fail {
            let out = self.run(&args, opts);
            return String::from_utf8(out.stdout).expect("utf-8 stdout");
        }
        self.ok(&args, opts)
    }

    /// `rdm op call <op> --input <input>`, with `opts`' context entries.
    pub fn op(&self, op: &str, input: &Value, opts: &Opts) -> String {
        let mut args = vec![
            "op".to_string(),
            "call".to_string(),
            op.to_string(),
            "--input".to_string(),
            input.to_string(),
        ];
        for (key, value) in &opts.context {
            args.extend(["--context".to_string(), format!("{key}={value}")]);
        }
        self.ok(&args, opts)
    }

    /// `rdm --format json op call <op> --input <input>`, with `opts`'
    /// context entries: the output, or — when the call warned — the
    /// `{output, warnings}` envelope.
    pub fn op_json(&self, op: &str, input: &Value, opts: &Opts) -> String {
        let mut args = vec!["--format".to_string(), "json".to_string()];
        args.extend([
            "op".to_string(),
            "call".to_string(),
            op.to_string(),
            "--input".to_string(),
            input.to_string(),
        ]);
        for (key, value) in &opts.context {
            args.extend(["--context".to_string(), format!("{key}={value}")]);
        }
        self.ok(&args, opts)
    }

    /// What this copy's session has staged: each changed path, its change
    /// kind and, for a path that still exists, its bytes.
    pub fn staged(&self) -> Vec<Staged> {
        let status: Value = parse(&self.ok(
            &[
                "status".to_string(),
                "--format".to_string(),
                "json".to_string(),
            ],
            &Opts::default(),
        ));
        let mut staged: Vec<Staged> = status["changes"]["user"]
            .as_array()
            .expect("status lists the session's changes")
            .iter()
            .map(|change| {
                let path = change["path"].as_str().expect("a path").to_string();
                let bytes = std::fs::read_to_string(self.plan.join(&path)).ok();
                Staged {
                    path,
                    change: change["change"].as_str().expect("a change").to_string(),
                    bytes,
                }
            })
            .collect();
        staged.sort_by(|a, b| a.path.cmp(&b.path));
        staged
    }

    /// `text` with this copy's root, datetimes and minted ids redacted.
    pub fn redact(&self, text: &str) -> String {
        let golden = Redactor::for_root(self.dir.path()).redact(text);
        let datetime = Regex::new(
            r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}(:[0-9]{2}(\.[0-9]+)?)?(Z|[+-][0-9]{2}:[0-9]{2})",
        )
        .expect("a valid pattern");
        let id = Regex::new(r"[0-9]{4}-[0-9]{2}-[0-9]{2}-[0-9]{4}-[0-9a-f]{4,}")
            .expect("a valid pattern");
        let text = datetime.replace_all(&golden, "<DATETIME>");
        id.replace_all(&text, "<ID>").into_owned()
    }
}

/// One staged change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    /// The changed path, relative to the plan root.
    pub path: String,
    /// `added`, `modified` or `deleted`.
    pub change: String,
    /// The path's content, when it still exists.
    pub bytes: Option<String>,
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}):\n{text}"))
}

/// What a write row compares beyond the staged changes.
#[derive(Debug, Clone, Copy)]
pub struct Compare {
    /// Whether the command prints JSON to compare with the operation's.
    pub output: bool,
    /// Whether the command must stage something.
    pub change: bool,
}

impl Compare {
    /// The staged changes and the printed JSON.
    pub fn output() -> Compare {
        Compare {
            output: true,
            change: true,
        }
    }

    /// The staged changes only: the command prints no JSON.
    pub fn staged() -> Compare {
        Compare {
            output: false,
            change: true,
        }
    }

    /// The printed JSON, and that neither side staged anything.
    pub fn output_unstaged() -> Compare {
        Compare {
            output: true,
            change: false,
        }
    }
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

/// Runs `rdm --format json <cli>` and `rdm op call <op> --input <input>`
/// against one copy and asserts the outputs are equal JSON values.
pub fn read_parity(cli: &[&str], op: &str, input: Value, opts: &Opts) {
    let repo = fresh();
    let cli = owned(cli);
    let expected = parse(&repo.cli_json(&cli, opts));
    let actual = parse(&repo.op(op, &input, opts));
    assert_eq!(
        actual,
        expected,
        "`{op}` {input} differs from `rdm --format json {}`",
        cli.join(" ")
    );
}

/// Runs the command and the operation against one copy each and asserts
/// both refuse: the command exits nonzero, the operation fails, and
/// neither stages anything. (Error text is not held to parity.)
pub fn refusal_parity(cli: &[&str], op: &str, input: Value, opts: &Opts) {
    let (a, b) = (fresh(), fresh());
    let cli = owned(cli);
    let out = a.run(&cli, opts);
    assert!(
        !out.status.success(),
        "`rdm {}` succeeded; the row expects a refusal",
        cli.join(" ")
    );
    let mut args = vec![
        "op".to_string(),
        "call".to_string(),
        op.to_string(),
        "--input".to_string(),
        input.to_string(),
    ];
    for (key, value) in &opts.context {
        args.extend(["--context".to_string(), format!("{key}={value}")]);
    }
    let out = b.run(&args, opts);
    assert!(
        !out.status.success(),
        "`{op}` {input} succeeded where `rdm {}` refused",
        cli.join(" ")
    );
    assert!(
        a.staged().is_empty(),
        "`rdm {}` staged changes",
        cli.join(" ")
    );
    assert!(b.staged().is_empty(), "`{op}` staged changes");
}

/// Runs the command in one copy and the operation in another, and asserts
/// both staged the same changes and, under `compare.output`, printed the
/// same JSON, after redaction. Returns the two copies for further checks.
pub fn write_parity(
    cli: &[&str],
    op: &str,
    input: Value,
    compare: Compare,
    opts: &Opts,
) -> (Repo, Repo) {
    let (a, b) = (fresh(), fresh());
    write_parity_in(&a, &b, cli, op, input, compare, opts);
    (a, b)
}

/// [`write_parity`] on two copies the caller prepared identically.
pub fn write_parity_in(
    a: &Repo,
    b: &Repo,
    cli: &[&str],
    op: &str,
    input: Value,
    compare: Compare,
    opts: &Opts,
) {
    let cli = owned(cli);
    let cli_out = if compare.output {
        a.cli_json(&cli, opts)
    } else {
        a.ok(&cli, opts)
    };
    // Both sides print the `{output, warnings}` envelope when the call
    // warned, as `rdm review comment --on-anchor-failure whole-document`
    // does on a refused anchor.
    let op_out = if compare.output {
        b.op_json(op, &input, opts)
    } else {
        b.op(op, &input, opts)
    };
    let redacted = |repo: &Repo| -> Vec<Staged> {
        let mut staged: Vec<Staged> = repo
            .staged()
            .into_iter()
            .map(|s| Staged {
                path: repo.redact(&s.path),
                change: s.change,
                bytes: s.bytes.map(|bytes| repo.redact(&bytes)),
            })
            .collect();
        // Redaction can make two paths equal (two minted ids): order by
        // what remains.
        staged.sort_by(|x, y| (&x.path, &x.bytes).cmp(&(&y.path, &y.bytes)));
        staged
    };
    let (staged_a, staged_b) = (redacted(a), redacted(b));
    if compare.change {
        assert!(
            !staged_a.is_empty(),
            "`rdm {}` staged nothing; the row expects a change",
            cli.join(" ")
        );
    } else {
        assert!(
            staged_a.is_empty(),
            "`rdm {}` staged {staged_a:?}",
            cli.join(" ")
        );
    }
    assert_eq!(
        staged_b,
        staged_a,
        "`{op}` {input} staged differently from `rdm {}`",
        cli.join(" ")
    );
    if compare.output {
        assert_eq!(
            parse(&b.redact(&op_out)),
            parse(&a.redact(&cli_out)),
            "`{op}` {input} printed differently from `rdm --format json {}`",
            cli.join(" ")
        );
    }
}

/// Read rows: `name: [command args…] => "op" {input}`, each its own test.
/// A row may end with `; opts_expr` to set its [`Opts`].
macro_rules! read_rows {
    ($($name:ident: [$($arg:expr),* $(,)?] => $op:literal $input:tt $(; $opts:expr)?),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                let args: Vec<String> = vec![$($arg.to_string()),*];
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                #[allow(unused_mut, unused_assignments)]
                let mut opts = $crate::harness::Opts::default();
                $(opts = $opts;)?
                $crate::harness::read_parity(&args, $op, serde_json::json!($input), &opts);
            }
        )*
    };
}

/// Refusal rows: `name: [command args…] => "op" {input}`, each its own
/// test asserting both sides refuse and stage nothing.
macro_rules! refusal_rows {
    ($($name:ident: [$($arg:expr),* $(,)?] => $op:literal $input:tt $(; $opts:expr)?),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                let args: Vec<String> = vec![$($arg.to_string()),*];
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                #[allow(unused_mut, unused_assignments)]
                let mut opts = $crate::harness::Opts::default();
                $(opts = $opts;)?
                $crate::harness::refusal_parity(&args, $op, serde_json::json!($input), &opts);
            }
        )*
    };
}

/// Write rows: `name(mode): [command args…] => "op" {input}`, `mode` one of
/// [`Compare`]'s constructors, each its own test. A row may end with
/// `; opts_expr` to set its [`Opts`].
macro_rules! write_rows {
    ($($name:ident($mode:ident): [$($arg:expr),* $(,)?] => $op:literal $input:tt $(; $opts:expr)?),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                let args: Vec<String> = vec![$($arg.to_string()),*];
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                #[allow(unused_mut, unused_assignments)]
                let mut opts = $crate::harness::Opts::default();
                $(opts = $opts;)?
                $crate::harness::write_parity(
                    &args,
                    $op,
                    serde_json::json!($input),
                    $crate::harness::Compare::$mode(),
                    &opts,
                );
            }
        )*
    };
}

/// The commit date every git commit a row's setup makes carries, so the
/// two copies' commits have the same SHA.
const FIXED_DATE: &str = "2026-01-01T00:00:00+00:00";

impl Repo {
    /// This copy's own code repo (see [`fresh_env`]).
    pub fn code(&self) -> PathBuf {
        self.dir.path().join("code")
    }

    /// `<copy>/code__worktrees/<name>`, where `rdm worktree add` puts a
    /// worktree of [`Repo::code`].
    pub fn worktree(&self, name: &str) -> PathBuf {
        self.dir.path().join("code__worktrees").join(name)
    }

    /// `git <args>` in `cwd` under the sandbox, with fixed dates; returns
    /// stdout.
    pub fn git(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self
            .sandbox
            .command("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_DATE", FIXED_DATE)
            .env("GIT_COMMITTER_DATE", FIXED_DATE)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf-8 stdout")
    }

    /// Commits a change to `file` in `checkout`; returns the commit's SHA.
    pub fn commit_in(&self, checkout: &Path, file: &str, content: &str) -> String {
        std::fs::write(checkout.join(file), content).expect("write");
        self.git(checkout, &["add", file]);
        self.git(
            checkout,
            &["commit", "--quiet", "-m", &format!("feat: {file}")],
        );
        self.git(checkout, &["rev-parse", "HEAD"])
            .trim()
            .to_string()
    }
}

/// A fresh copy with its own code repo, which project `fbm`'s source now
/// names, and two worktrees of it registered with `rdm worktree add` on
/// `main`: `roadmap-second-roadmap` (for `second-roadmap`'s phases) and
/// `task-review-task`. The source path edit is made on disk, not staged, so
/// it is in neither side's staged changes.
pub fn fresh_env() -> Repo {
    let template = template();
    let repo = fresh();
    copy_dir(&template.code, &repo.code());
    let project = repo.plan.join("projects/fbm/project.md");
    let text = std::fs::read_to_string(&project).expect("project.md");
    let from = template.code.display().to_string();
    assert!(text.contains(&from), "project.md names no template source");
    std::fs::write(
        &project,
        text.replace(&from, &repo.code().display().to_string()),
    )
    .expect("write project.md");
    let opts = Opts::default().cwd(repo.code());
    for item in ["second-roadmap", "task/review-task"] {
        repo.ok(
            &[
                "worktree",
                "add",
                item,
                "--base",
                "main",
                "--project",
                "fbm",
            ]
            .map(String::from),
            &opts,
        );
    }
    repo
}

/// [`write_parity_in`] for a status write: also compares the warning the
/// command prints on stderr with the operation's — the host's warnings, in
/// the `{output, warnings}` envelope `rdm --format json op call` prints
/// when there are any (a command prints each as `warning: <message>`).
pub fn status_parity_in(
    a: &Repo,
    b: &Repo,
    cli: &[&str],
    op: &str,
    input: Value,
    opts_a: &Opts,
    opts_b: &Opts,
) {
    let cli = owned(cli);
    let out = a.run(&cli, opts_a);
    assert!(
        out.status.success(),
        "`rdm {}` failed: {}",
        cli.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    let cli_warnings: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|line| line.starts_with("warning:"))
        .map(|line| a.redact(line))
        .collect();
    let document = parse(&b.op_json(op, &input, opts_b));
    let op_warnings: Vec<String> = document["warnings"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|w| {
            b.redact(&format!(
                "warning: {}",
                w["message"].as_str().expect("a warning's message")
            ))
        })
        .collect();
    assert_eq!(op_warnings, cli_warnings, "`{op}` warned differently");
    let redacted = |repo: &Repo| -> Vec<Staged> {
        let mut staged: Vec<Staged> = repo
            .staged()
            .into_iter()
            .map(|s| Staged {
                path: repo.redact(&s.path),
                change: s.change,
                bytes: s.bytes.map(|bytes| repo.redact(&bytes)),
            })
            .collect();
        // Redaction can make two paths equal (two minted ids): order by
        // what remains.
        staged.sort_by(|x, y| (&x.path, &x.bytes).cmp(&(&y.path, &y.bytes)));
        staged
    };
    let (staged_a, staged_b) = (redacted(a), redacted(b));
    assert!(
        !staged_a.is_empty(),
        "`rdm {}` staged nothing",
        cli.join(" ")
    );
    assert_eq!(staged_b, staged_a, "`{op}` staged differently");
}

/// Two [`fresh_env`] copies, each prepared by `setup`.
pub fn env_pair(setup: impl Fn(&Repo)) -> (Repo, Repo) {
    let (a, b) = (fresh_env(), fresh_env());
    setup(&a);
    setup(&b);
    (a, b)
}

/// A status write's parity over an [`env_pair`]: `cli` and `input` are
/// built per copy (they may name the copy's own paths), and both run from
/// `cwd` (relative to the copy) with `env` set; `context` entries go to the
/// operation.
pub fn status_row(
    setup: impl Fn(&Repo),
    cwd: &str,
    env: &[(&str, &str)],
    context: &[(&str, &str)],
    cli: impl Fn(&Repo) -> Vec<String>,
    op: &str,
    input: impl Fn(&Repo) -> Value,
) {
    let (a, b) = env_pair(setup);
    let mut opts = Opts::default().cwd(cwd);
    for (k, v) in env {
        opts = opts.env(k, v);
    }
    let mut op_opts = opts.clone();
    for (k, v) in context {
        op_opts = op_opts.context(k, v);
    }
    let cli = cli(&a);
    let cli: Vec<&str> = cli.iter().map(String::as_str).collect();
    status_parity_in(&a, &b, &cli, op, input(&b), &opts, &op_opts);
}

/// A status write both sides refuse, over an [`env_pair`].
pub fn status_refusal(
    setup: impl Fn(&Repo),
    cwd: &str,
    env: &[(&str, &str)],
    cli: impl Fn(&Repo) -> Vec<String>,
    op: &str,
    input: impl Fn(&Repo) -> Value,
) {
    let (a, b) = env_pair(setup);
    let mut opts = Opts::default().cwd(cwd);
    for (k, v) in env {
        opts = opts.env(k, v);
    }
    let out = a.run(&cli(&a), &opts);
    assert!(
        !out.status.success(),
        "the command succeeded; the row expects a refusal"
    );
    let args = vec![
        "op".to_string(),
        "call".to_string(),
        op.to_string(),
        "--input".to_string(),
        input(&b).to_string(),
    ];
    let out = b.run(&args, &opts);
    assert!(
        !out.status.success(),
        "`{op}` succeeded where the command refused"
    );
    assert!(a.staged().is_empty(), "the command staged changes");
    assert!(b.staged().is_empty(), "`{op}` staged changes");
}

/// `args` as owned strings.
pub fn args(args: &[&str]) -> Vec<String> {
    owned(args)
}

/// A read over one [`fresh_env`] copy prepared by `setup`, run from `cwd`
/// (relative to the copy): the command's JSON against the operation's.
pub fn env_read(
    setup: impl Fn(&Repo),
    cwd: &str,
    cli: impl Fn(&Repo) -> Vec<String>,
    op: &str,
    input: impl Fn(&Repo) -> Value,
) {
    let repo = fresh_env();
    setup(&repo);
    let opts = Opts::default().cwd(cwd);
    let expected = parse(&repo.cli_json(&cli(&repo), &opts));
    let actual = parse(&repo.op(op, &input(&repo), &opts));
    assert_eq!(actual, expected, "`{op}` differs from the command");
}

/// A write over an [`env_pair`], run from `cwd` (relative to each copy):
/// [`write_parity_in`] with the command and input built per copy.
pub fn env_write(
    setup: impl Fn(&Repo),
    cwd: &str,
    cli: impl Fn(&Repo) -> Vec<String>,
    op: &str,
    input: impl Fn(&Repo) -> Value,
    compare: Compare,
) {
    let (a, b) = env_pair(setup);
    let opts = Opts::default().cwd(cwd);
    let cli = cli(&a);
    let cli: Vec<&str> = cli.iter().map(String::as_str).collect();
    write_parity_in(&a, &b, &cli, op, input(&b), compare, &opts);
}
