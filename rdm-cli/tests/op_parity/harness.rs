//! Copies of the template, the two parity comparisons, and the row macros.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Output;

use regex::Regex;
use serde_json::Value;
use tempfile::TempDir;

use crate::fixture::template;
use crate::plan_fixture::Sandbox;
use crate::redact::Redactor;
use crate::seeded_plan::SESSION;

/// The sandbox directories a copy carries over from the template.
const SANDBOX_DIRS: &[&str] = &["home", "xdg-config", "xdg-data", "xdg-state"];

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
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("create {}: {e}", to.display()));
    for entry in std::fs::read_dir(from).unwrap_or_else(|e| panic!("read {}: {e}", from.display()))
    {
        let entry = entry.expect("a directory entry");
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
    let op_out = b.op(op, &input, opts);
    let redacted = |repo: &Repo| -> Vec<Staged> {
        repo.staged()
            .into_iter()
            .map(|s| Staged {
                path: repo.redact(&s.path),
                change: s.change,
                bytes: s.bytes.map(|bytes| repo.redact(&bytes)),
            })
            .collect()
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
