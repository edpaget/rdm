//! Runs a family's cases and compares what each records with its snapshot.
//!
//! Each test builds the repos of its [`Suite`] once, as a template in a
//! temporary directory, and gives every [`Case`] its own copy. A case is a list of [`Step`]s; the text
//! they record, with everything that differs from run to run masked, is the
//! snapshot `snapshots/<family>/<case>.snap`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::LazyLock;

use gix::date::{Time, time::format::SHORT};
use regex::{Captures, Regex};
use tempfile::TempDir;

use crate::process::isolated;

/// The binary under test.
const RDM: &str = env!("CARGO_BIN_EXE_rdm");

/// The last line of every record. insta ignores trailing newlines, so without
/// a line after them an extra one at the end of the output would not show.
const END: &str = "--- end\n";

/// The date of the fixtures' commits, and of every `git` step.
pub const DATE: &str = "2026-01-08T00:00:00Z";

/// Plan files: paths relative to a directory of the plan repo, and texts.
pub type Files<'a> = &'a [(&'static str, &'static str)];

/// One command family's cases: what they run against, and what is masked.
pub struct Suite {
    /// The directory of its snapshots, and part of its `RDM_SESSION`.
    pub name: &'static str,
    /// Variables its `rdm` runs have set.
    pub env: &'static [(&'static str, &'static str)],
    /// Fills the world a case gets a copy of. The files are the case's own
    /// ([`Case::files`]), for a template that writes them.
    pub template: fn(&mut World, Files<'_>),
    /// What to replace in a record of this world.
    pub masks: fn(&World) -> Masks,
}

impl Suite {
    /// Runs every case and compares its record with its snapshot.
    ///
    /// # Panics
    ///
    /// Panics if a record differs from its snapshot, or has none, naming
    /// every such case.
    pub fn check(&self, cases: &[Case]) {
        let mut templates = BTreeMap::new();
        let mut differing = Vec::new();
        for case in cases {
            let template = templates.entry(&case.files).or_insert_with(|| {
                let mut template = World::new(self);
                (self.template)(&mut template, &case.files);
                template
            });
            let world = template.copy(self);
            let text = world.record(case);
            let masks = (self.masks)(&world);
            differing.extend(compare(self.name, &masks, &[(&case.name, text)]));
        }
        assert!(
            differing.is_empty(),
            "{} of {} cases differ from their snapshots:\n  {}",
            differing.len(),
            cases.len(),
            differing.join("\n  "),
        );
    }
}

/// Compares each named text, masked, with the snapshot
/// `snapshots/<family>/<name>.snap`, and returns the `<family>/<name>` of each
/// that differs.
pub fn compare(family: &str, masks: &Masks, texts: &[(&str, String)]) -> Vec<String> {
    let mut settings = insta::Settings::new();
    settings.set_snapshot_path(format!("snapshots/{family}"));
    settings.set_prepend_module_to_snapshot(false);
    settings.set_omit_expression(true);
    for (pattern, placeholder) in &masks.0 {
        settings.add_filter(pattern, placeholder);
    }
    let mut differing = Vec::new();
    for (name, text) in texts {
        // insta compares line endings loosely too.
        let text = format!("{text}{END}").replace('\r', "␍");
        let compared = catch_unwind(AssertUnwindSafe(|| {
            settings.bind(|| insta::assert_snapshot!(*name, text));
        }));
        if compared.is_err() {
            differing.push(format!("{family}/{name}"));
        }
    }
    differing
}

/// One snapshot: the steps it records, against its own copy of the template.
pub struct Case {
    name: String,
    files: Vec<(&'static str, &'static str)>,
    setup: Vec<Step>,
    steps: Vec<Step>,
}

impl Case {
    /// The case recorded in `<name>.snap`.
    pub fn new(name: &str, steps: Vec<Step>) -> Case {
        Case {
            name: name.to_string(),
            files: Vec::new(),
            setup: Vec::new(),
            steps,
        }
    }

    /// Has the template hold `files` too, from before its commit.
    pub fn files(mut self, files: Files<'_>) -> Case {
        self.files = files.to_vec();
        self
    }

    /// Does `step` before the case's own steps, after any added before it.
    pub fn after(mut self, step: impl Into<Step>) -> Case {
        self.setup.push(step.into());
        self
    }

    /// Does `step` after the case's other steps.
    pub fn then(mut self, step: impl Into<Step>) -> Case {
        self.steps.push(step.into());
        self
    }
}

/// The runs `steps` in order, each [`in_project`] outside any checkout.
pub fn steps(name: &str, steps: &[&[&str]]) -> Case {
    let run = |args: &&[&str]| in_project("{outside}", args).into();
    Case::new(name, steps.iter().map(run).collect())
}

/// One run, [`in_project`] outside any checkout.
pub fn case(name: &str, args: &[&str]) -> Case {
    steps(name, &[args])
}

/// [`case`] once per format, named `<name>.<format>`.
pub fn formats(name: &str, args: &[&str], formats: &[&str]) -> Vec<Case> {
    formats_of(case, name, args, formats)
}

/// Every output format.
pub const ALL_FORMATS: &[&str] = &["human", "json", "markdown", "table"];

/// The case `case` makes of `args` once per format, named `<name>.<format>`.
pub fn formats_of(
    case: fn(&str, &[&str]) -> Case,
    name: &str,
    args: &[&str],
    formats: &[&str],
) -> Vec<Case> {
    formats
        .iter()
        .map(|format| {
            let mut full = args.to_vec();
            full.extend_from_slice(&["--format", format]);
            case(&format!("{name}.{format}"), &full)
        })
        .collect()
}

/// One thing a case does. Every text and path in it may name a value of its
/// [`World`] as `{name}`.
pub enum Step {
    /// Runs a process.
    Run(Run),
    /// Writes a file, and any directory it needs.
    Write { path: String, text: String },
    /// Records the text of a file under `label`, or that it is absent.
    File { label: String, path: String },
    /// Records every file under a directory, or that it is absent.
    Tree { label: String, path: String },
}

/// Writes `text` to `path`.
pub fn write(path: &str, text: &str) -> Step {
    Step::Write {
        path: path.to_string(),
        text: text.to_string(),
    }
}

/// Records the file at `path` as `label`.
pub fn file(label: &str, path: &str) -> Step {
    Step::File {
        label: label.to_string(),
        path: path.to_string(),
    }
}

/// Records every file under `path`, each as `label` and its relative path.
pub fn tree(label: &str, path: &str) -> Step {
    Step::Tree {
        label: label.to_string(),
        path: path.to_string(),
    }
}

/// The programs a case runs.
#[derive(Clone, Copy)]
enum Program {
    Rdm,
    Git,
}

/// One run of a program in a case.
pub struct Run {
    program: Program,
    cwd: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    place: &'static str,
    heading: Option<String>,
    only_lines_with: Option<&'static str>,
    recorded: bool,
}

/// `rdm` in the directory `cwd`, against the world's plan repo.
pub fn rdm(cwd: &str, args: &[&str]) -> Run {
    Run::new(Program::Rdm, cwd, args)
}

/// `rdm` in the directory `cwd` with `--project test` added, unless the
/// arguments name a project or the command takes none.
pub fn in_project(cwd: &str, args: &[&str]) -> Run {
    let mut args = args.to_vec();
    if !args.contains(&"--project") && !matches!(args[0], "status" | "commit") {
        args.extend_from_slice(&["--project", "test"]);
    }
    rdm(cwd, &args)
}

/// `git` in the directory `cwd`.
pub fn git(cwd: &str, args: &[&str]) -> Run {
    Run::new(Program::Git, cwd, args)
}

impl Run {
    fn new(program: Program, cwd: &str, args: &[&str]) -> Run {
        Run {
            program,
            cwd: cwd.to_string(),
            args: args.iter().map(ToString::to_string).collect(),
            env: Vec::new(),
            place: "",
            heading: None,
            only_lines_with: None,
            recorded: true,
        }
    }

    /// Sets an environment variable.
    pub fn env(mut self, key: &str, value: &str) -> Run {
        self.env.push((key.to_string(), value.to_string()));
        self
    }

    /// Records `place` before the command line.
    pub fn place(mut self, place: &'static str) -> Run {
        self.place = place;
        self
    }

    /// Records `heading`, exactly as given, in place of the command line.
    pub fn heading(mut self, heading: String) -> Run {
        self.heading = Some(heading);
        self
    }

    /// Records only the stdout lines containing `text`.
    pub fn only_lines_with(mut self, text: &'static str) -> Run {
        self.only_lines_with = Some(text);
        self
    }

    /// Runs the command without recording it. It must succeed.
    pub fn unrecorded(mut self) -> Run {
        self.recorded = false;
        self
    }
}

impl From<Run> for Step {
    fn from(run: Run) -> Step {
        Step::Run(run)
    }
}

/// What to replace in a record, in order.
#[derive(Default)]
pub struct Masks(Vec<(String, String)>);

impl Masks {
    /// Replaces `text` with `placeholder`.
    pub fn text(mut self, text: &str, placeholder: &str) -> Masks {
        self.0.push((regex::escape(text), placeholder.to_string()));
        self
    }

    /// Replaces a timestamp of `today` with `<now>`, then the date itself with
    /// `<today>`.
    pub fn dates(self, today: &str) -> Masks {
        let now = format!(r"{today}T\d{{2}}:\d{{2}}:\d{{2}}(\.\d+)?Z");
        self.pattern(&now, "<now>").text(today, "<today>")
    }

    /// Replaces a commit's SHA, in full or in its first 7 digits.
    pub fn commit(self, sha: &str, placeholder: &str) -> Masks {
        self.text(sha, placeholder).text(&sha[..7], placeholder)
    }

    /// Replaces what the regular expression `pattern` matches.
    pub fn pattern(mut self, pattern: &str, placeholder: &str) -> Masks {
        self.0.push((pattern.to_string(), placeholder.to_string()));
        self
    }
}

/// The temporary directories one case runs in, with nothing of the machine's
/// in reach:
///
/// - `{plan}`: the plan repo's root;
/// - `{repo}`: a source repo, or an empty directory if the suite makes none;
/// - `{source}`: the directory `{repo}` is in;
/// - `{outside}`: an empty directory in no repository;
/// - `{config}`: `XDG_CONFIG_HOME`.
///
/// `{wt:<dir>}` is the worktree `rdm` made of `{repo}` in the directory
/// `<dir>`, and `{head:<place>}` the SHA checked out in `<place>`, which is
/// `repo` or `wt:<dir>`, when the step runs.
pub struct World {
    dir: TempDir,
    family: &'static str,
    env: &'static [(&'static str, &'static str)],
    /// The date the case runs on.
    pub today: String,
    /// What `{name}` stands for in a case's texts and paths.
    values: BTreeMap<&'static str, String>,
}

impl World {
    fn new(suite: &Suite) -> World {
        let dir = TempDir::new().expect("create a temp dir");
        fs::create_dir(dir.path().join("state")).expect("create the state dir");
        let mut values = BTreeMap::new();
        for (name, path) in [
            ("plan", "plan"),
            ("source", "source"),
            ("repo", "source/repo"),
            ("outside", "outside"),
            ("config", "config"),
        ] {
            let path = dir.path().join(path);
            fs::create_dir(&path).expect("create a world's directory");
            values.insert(name, path.display().to_string());
        }
        World {
            dir,
            family: suite.name,
            env: suite.env,
            today: Time::now_utc().format_or_unix(SHORT),
            values,
        }
    }

    /// A new world with this one's repos and named values.
    fn copy(&self, suite: &Suite) -> World {
        let mut world = World::new(suite);
        for repo in ["{plan}", "{repo}"] {
            copy_dir(&self.path(repo), &world.path(repo));
        }
        for (name, value) in &self.values {
            world.values.entry(name).or_insert_with(|| value.clone());
        }
        world
    }

    /// Makes `{name}` stand for `value` in the cases' texts and paths.
    pub fn set(&mut self, name: &'static str, value: String) {
        self.values.insert(name, value);
    }

    /// What `{name}` stands for.
    pub fn value(&self, name: &str) -> &str {
        &self.values[name]
    }

    /// `text` with each `{name}` replaced by the value of that name, and each
    /// `{wt:<dir>}` and `{head:<place>}` as [`World`] says.
    fn expand(&self, text: &str) -> String {
        static PLACEHOLDER: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\{(head:)?(wt:)?([^{}]+)\}").expect("a valid pattern"));
        let value = |found: &Captures<'_>| {
            let name = &found[3];
            if found.get(1).is_some() {
                let kind = found.get(2).map_or("", |kind| kind.as_str());
                self.head(&format!("{{{kind}{name}}}"))
            } else if found.get(2).is_some() {
                format!("{}/repo__worktrees/{name}", self.value("source"))
            } else if let Some(value) = self.values.get(name) {
                value.clone()
            } else {
                // Braces of the text's own.
                found[0].to_string()
            }
        };
        PLACEHOLDER.replace_all(text, value).into_owned()
    }

    /// The path `text` names, once expanded.
    pub fn path(&self, text: &str) -> PathBuf {
        PathBuf::from(self.expand(text))
    }

    /// Writes plan files, their paths relative to `dir` in the plan repo.
    pub fn write_plan(&self, dir: &str, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = self.path("{plan}").join(dir).join(path);
            write_file(&path, &self.expand(text));
        }
    }

    /// Writes files of the source repo, their paths relative to it.
    pub fn write_repo(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            write_file(&self.path("{repo}").join(path), text);
        }
    }

    /// Runs `rdm` for the fixture. It must succeed.
    pub fn rdm(&self, args: &[&str]) -> Output {
        succeed(
            self.rdm_command()
                .args(args)
                .current_dir(self.path("{outside}")),
        )
    }

    /// Runs `git` in `cwd` for the fixture, dated `date`. It must succeed.
    ///
    /// It starts no background maintenance, which could move objects while
    /// the directory is copied.
    pub fn git(&self, cwd: &str, date: &str, args: &[&str]) -> Output {
        succeed(
            self.git_command(date)
                .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"])
                .args(args)
                .current_dir(self.path(cwd)),
        )
    }

    /// Commits everything in the repo `cwd`, dated `date`.
    pub fn commit(&self, cwd: &str, date: &str, message: &str) {
        self.git(cwd, date, &["add", "-A"]);
        self.git(cwd, date, &["commit", "-q", "-m", message]);
    }

    /// The full SHA of the commit checked out in `cwd`.
    pub fn head(&self, cwd: &str) -> String {
        let out = succeed(
            self.git_command(DATE)
                .args(["rev-parse", "HEAD"])
                .current_dir(self.path(cwd)),
        );
        let sha = String::from_utf8(out.stdout).expect("a SHA is UTF-8");
        sha.trim().to_string()
    }

    /// Commits the plan repo, and makes `{fixture}` stand for its commit.
    pub fn commit_plan(&mut self) {
        self.commit("{plan}", DATE, "fixture");
        self.set("fixture", self.head("{plan}"));
    }

    /// Makes `{repo}` a source checkout on a `feature` branch cut from `main`
    /// with no commit of its own, and `{source-head}` stand for its HEAD.
    pub fn source_checkout(&mut self) {
        self.git("{repo}", DATE, &["init", "-q", "-b", "main"]);
        self.write_repo(&[("README", "source\n")]);
        self.commit("{repo}", DATE, "initial");
        self.git("{repo}", DATE, &["checkout", "-q", "-b", "feature"]);
        self.set("source-head", self.head("{repo}"));
    }

    fn command(&self, program: &str) -> Command {
        let mut command = isolated(program);
        command
            .env("TZ", "UTC")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com");
        command
    }

    fn git_command(&self, date: &str) -> Command {
        let mut command = self.command("git");
        command
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date);
        command
    }

    fn rdm_command(&self) -> Command {
        let mut command = self.command(RDM);
        command
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            .env("XDG_CONFIG_HOME", self.path("{config}"))
            .env("RDM_SESSION", format!("cli-{}-render-test", self.family))
            .envs(self.env.iter().copied())
            .arg("--root")
            .arg(self.path("{plan}"));
        command
    }

    /// Masks the temporary directories, each `{name}` by its placeholder, in
    /// their canonical form too.
    pub fn mask_paths(&self, names: &[(&str, &str)]) -> Masks {
        let mut paths = Vec::new();
        for (name, placeholder) in names {
            let path = self.path(name);
            let canonical = path.canonicalize().expect("a world's directory exists");
            paths.push((path.display().to_string(), placeholder));
            paths.push((canonical.display().to_string(), placeholder));
        }
        // One may be the start of another.
        paths.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
        let mut masks = Masks::default();
        for (path, placeholder) in paths {
            masks = masks.text(&path, placeholder);
        }
        masks
    }

    /// Does the case's steps and returns what they record.
    fn record(&self, case: &Case) -> String {
        let mut text = String::new();
        for step in case.setup.iter().chain(&case.steps) {
            match step {
                Step::Run(run) => self.run(run, &mut text),
                Step::Write { path, text } => write_file(&self.path(path), &self.expand(text)),
                Step::File { label, path } => record_file(&mut text, label, &self.path(path)),
                Step::Tree { label, path } => record_tree(&mut text, label, &self.path(path)),
            }
        }
        text
    }

    fn run(&self, run: &Run, text: &mut String) {
        let args: Vec<String> = run.args.iter().map(|arg| self.expand(arg)).collect();
        let (program, mut command) = match run.program {
            Program::Rdm => ("rdm", self.rdm_command()),
            Program::Git => ("git", self.git_command(DATE)),
        };
        command
            .args(&args)
            .current_dir(self.path(&run.cwd))
            .envs(run.env.iter().map(|(key, value)| (key, self.expand(value))));
        if !run.recorded {
            succeed(&mut command);
            return;
        }
        let out = command.output().expect("start the process");
        let status = out
            .status
            .code()
            .map_or_else(|| "signal".to_string(), |code| code.to_string());
        let heading = match &run.heading {
            Some(heading) => heading.clone(),
            None => format!("{}$ {program} {}", run.place, args.join(" ")),
        };
        let mut stdout = String::from_utf8(out.stdout).expect("stdout is UTF-8");
        if let Some(needle) = run.only_lines_with {
            stdout = stdout
                .lines()
                .filter(|line| line.contains(needle))
                .map(|line| format!("{line}\n"))
                .collect();
        }
        let stderr = String::from_utf8(out.stderr).expect("stderr is UTF-8");
        text.push_str(&format!(
            "{heading}\nstatus: {status}\n--- stdout\n{stdout}--- stderr\n{stderr}"
        ));
    }
}

/// The output of `command`, which must succeed.
fn succeed(command: &mut Command) -> Output {
    let out = command.output().expect("start the process");
    assert!(
        out.status.success(),
        "{command:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn write_file(path: &Path, text: &str) {
    let dir = path.parent().expect("a file has a parent");
    fs::create_dir_all(dir).expect("create the file's directory");
    fs::write(path, text).expect("write the file");
}

fn record_file(text: &mut String, label: &str, path: &Path) {
    match fs::read_to_string(path) {
        Ok(contents) => text.push_str(&format!("--- file {label}\n{contents}")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            text.push_str(&format!("--- file {label}: absent\n"));
        }
        Err(err) => panic!("read {}: {err}", path.display()),
    }
}

fn record_tree(text: &mut String, label: &str, dir: &Path) {
    if !dir.is_dir() {
        text.push_str(&format!("--- tree {label}: absent\n"));
        return;
    }
    let mut files = files_under(dir);
    files.sort();
    for file in files {
        let label = format!("{label}/{}", file.display());
        record_file(text, &label, &dir.join(&file));
    }
}

/// Every file under `dir`, relative to it.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).expect("read a directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path.strip_prefix(dir).expect("under dir").to_path_buf());
            }
        }
    }
    files
}

/// Copies what `from` holds into the existing directory `to`.
pub fn copy_dir(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).expect("read a directory") {
        let entry = entry.expect("a directory entry");
        let copy = to.join(entry.file_name());
        if entry.file_type().expect("an entry's type").is_dir() {
            fs::create_dir(&copy).expect("create a directory");
            copy_dir(&entry.path(), &copy);
        } else {
            fs::copy(entry.path(), &copy).expect("copy a file");
        }
    }
}
