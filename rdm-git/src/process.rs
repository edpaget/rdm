//! Single git-subprocess spawner shared by every git call site in the crate.
//!
//! All process spawning routes through [`git_command`], through
//! [`git_command_with_input`] where git reads its standard input, through
//! [`git_command_split`] where its output is taken as it comes, or through
//! [`crate::network`] where it may have to be stopped. All build the `git`
//! command in one place, which scrubs the ambient `GIT_DIR`/`GIT_WORK_TREE`/
//! `GIT_INDEX_FILE` environment variables once, and hardens every child to be
//! strictly non-interactive. The two error domains in this crate
//! ([`rdm_kernel::error::Error`] for the primitives and the source port, and
//! [`WorktreeError`](crate::worktree::WorktreeError) for worktrees) each map
//! the raw [`std::io::Result`] themselves, so behavior is identical to the
//! previously duplicated spawners.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Spawns `git` with `args`, optionally in `cwd`, returning the raw output.
///
/// The ambient `GIT_DIR`, `GIT_WORK_TREE`, and `GIT_INDEX_FILE` environment
/// variables are removed so the command operates on the intended repository
/// rather than one inherited from the caller's environment.
///
/// `GIT_EXTERNAL_DIFF` and `GIT_CONFIG_PARAMETERS` are removed for a related
/// but distinct reason: they are the two configuration layers a command-line
/// flag cannot reach. `rdm-git`'s diff reads pass `--no-ext-diff`
/// `--no-textconv`, which override `diff.external` and a `textconv` filter
/// wherever they were *configured* — but `GIT_EXTERNAL_DIFF` is an
/// environment variable git consults directly, and
/// `GIT_CONFIG_PARAMETERS` is the serialized `-c key=value` list an outer
/// `git` (a hook, an alias, a wrapper script) smuggles into every child,
/// which can reintroduce `diff.external` underneath the flag. Removing both
/// makes rdm's git reads independent of the invoking process's environment,
/// not merely of the on-disk config files. A caller's own `git -c` is an
/// argument, so nothing relies on `GIT_CONFIG_PARAMETERS` being inherited.
///
/// Every rdm-invoked git subprocess is non-interactive by construction; this
/// must never depend on the caller's terminal state, `core.editor`,
/// `GIT_EDITOR`/`VISUAL`/`EDITOR`, or credential-helper configuration. Without
/// this, a `git merge` that needs a real merge commit message can invoke an
/// interactive editor (a terminal editor opening `/dev/tty` directly, or a
/// GUI editor that ignores stdin entirely), and a `git fetch`/`push` against
/// an authentication-required remote can block on a credential or host-key
/// prompt — both indefinite hangs with no output, requiring a manual
/// `SIGTERM`. Accordingly, every child spawned here has:
///
/// - `GIT_EDITOR=true` / `GIT_SEQUENCE_EDITOR=true` — `true` is a no-op binary
///   present on every POSIX system, so any git operation that would otherwise
///   launch an editor accepts the default (usually auto-generated) message
///   instead of blocking.
/// - `GIT_TERMINAL_PROMPT=0` — disables git's own terminal credential/host-key
///   prompts, causing them to fail fast with an error instead of blocking.
/// - `GIT_ASKPASS=true` — belt-and-suspenders: if some code path still invokes
///   an askpass helper, it returns empty input immediately rather than
///   blocking. `PATH` is left untouched so `true` resolves normally.
pub(crate) fn git_command(cwd: Option<&Path>, args: &[&str]) -> std::io::Result<Output> {
    command(cwd, args).output()
}

/// Spawns `git` as [`git_command`] does, with `input` as its standard input,
/// returning the raw output.
///
/// The input is written while the output is read, so neither pipe can fill up
/// and leave both sides waiting. A git that ends without reading all of it
/// says why in its status and its error output, so that is no error here.
pub(crate) fn git_command_with_input(
    cwd: Option<&Path>,
    args: &[&str],
    input: &[u8],
) -> std::io::Result<Output> {
    let mut child = command(cwd, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    std::thread::scope(|scope| {
        scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(input)));
        child.wait_with_output()
    })
}

/// Spawns `git` as [`git_command_with_input`] does, and gives `each` every part
/// of its output that `end` terminates while git prints it, without the `end`.
/// So an output of any size is never held as a whole. Returns the status and the
/// error output, and an empty standard output.
///
/// The input is written and the error output read meanwhile, so no pipe can
/// fill up and leave both sides waiting. What `each` was given before a git that
/// fails may be only a part of what there is.
pub(crate) fn git_command_split(
    cwd: Option<&Path>,
    args: &[&str],
    input: &[u8],
    end: u8,
    mut each: impl FnMut(&[u8]),
) -> std::io::Result<Output> {
    let mut child = command(cwd, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    std::thread::scope(|scope| {
        scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(input)));
        let ended = scope.spawn(move || child.wait_with_output());
        // The pipe is closed after this, also when a read fails: a git that
        // still prints then ends, and with it the thread.
        let read = stdout.map_or(Ok(()), |stdout| {
            split(BufReader::new(stdout), end, &mut each)
        });
        let output = match ended.join() {
            Ok(output) => output,
            Err(panic) => std::panic::resume_unwind(panic),
        };
        read.and(output)
    })
}

/// Gives `each` every part of `from` that `end` terminates, and what follows the
/// last `end` when that is anything.
fn split(mut from: impl BufRead, end: u8, each: &mut impl FnMut(&[u8])) -> std::io::Result<()> {
    let mut part = Vec::new();
    while from.read_until(end, &mut part)? > 0 {
        each(part.strip_suffix(&[end]).unwrap_or(&part));
        part.clear();
    }
    Ok(())
}

/// `git` with `args` in `cwd`, in the environment [`git_command`] describes.
pub(crate) fn command(cwd: Option<&Path>, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_EXTERNAL_DIFF")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tempfile::TempDir;

    /// Writes a fake `git` executable that ignores its arguments and dumps
    /// its own environment (one `KEY=VALUE` line per variable) to stdout,
    /// then exits 0. Returns the directory containing it, which callers
    /// prepend to `PATH` so `Command::new("git")` resolves to this shim
    /// instead of the real `git` binary.
    fn fake_git_env_echo_dir() -> TempDir {
        let dir = TempDir::new().unwrap();
        let script = dir.path().join("git");
        std::fs::write(&script, "#!/bin/sh\nenv\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        dir
    }

    /// Runs `git_command` with `PATH` overridden to the fake env-echoing
    /// `git` shim and parses its stdout into a `KEY -> VALUE` map. Restores
    /// `PATH` before returning.
    fn spawn_and_parse_env() -> HashMap<String, String> {
        let fake_bin = fake_git_env_echo_dir();
        let original_path = std::env::var("PATH").unwrap_or_default();
        let new_path = format!("{}:{original_path}", fake_bin.path().display());
        // SAFETY: this test runs in its own process (cargo-nextest isolates
        // each test into a separate OS process), so mutating the
        // process-wide PATH here cannot race with other tests.
        unsafe {
            std::env::set_var("PATH", &new_path);
        }
        let output = git_command(None, &["status"]).expect("fake git should spawn");
        // SAFETY: same invariant as above — nextest process isolation means
        // restoring the process-wide PATH cannot race with other tests.
        unsafe {
            std::env::set_var("PATH", original_path);
        }
        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        stdout
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn git_command_sets_non_interactive_editor_env() {
        let env = spawn_and_parse_env();
        assert_eq!(env.get("GIT_EDITOR").map(String::as_str), Some("true"));
        assert_eq!(
            env.get("GIT_SEQUENCE_EDITOR").map(String::as_str),
            Some("true")
        );
    }

    /// `--no-ext-diff` / `--no-textconv` override the two config *files*.
    /// `GIT_EXTERNAL_DIFF` is consulted straight from the environment and
    /// `GIT_CONFIG_PARAMETERS` re-injects arbitrary `-c` settings into every
    /// child, so neither is reachable by a flag — only by scrubbing the
    /// child's environment, which is what this pins.
    #[test]
    fn git_command_scrubs_the_config_layers_a_flag_cannot_reach() {
        let previous_driver = std::env::var_os("GIT_EXTERNAL_DIFF");
        let previous_params = std::env::var_os("GIT_CONFIG_PARAMETERS");
        // SAFETY: cargo-nextest isolates each test into its own OS process
        // (the same invariant `spawn_and_parse_env` relies on for `PATH`), so
        // mutating these process-wide variables cannot race with any other
        // test.
        unsafe {
            std::env::set_var("GIT_EXTERNAL_DIFF", "/bin/false");
            std::env::set_var("GIT_CONFIG_PARAMETERS", "'diff.external=/bin/false'");
        }
        let env = spawn_and_parse_env();
        unsafe {
            match &previous_driver {
                Some(v) => std::env::set_var("GIT_EXTERNAL_DIFF", v),
                None => std::env::remove_var("GIT_EXTERNAL_DIFF"),
            }
            match &previous_params {
                Some(v) => std::env::set_var("GIT_CONFIG_PARAMETERS", v),
                None => std::env::remove_var("GIT_CONFIG_PARAMETERS"),
            }
        }
        assert!(
            !env.contains_key("GIT_EXTERNAL_DIFF"),
            "GIT_EXTERNAL_DIFF reached the child — an ambient external diff driver would run"
        );
        assert!(
            !env.contains_key("GIT_CONFIG_PARAMETERS"),
            "GIT_CONFIG_PARAMETERS reached the child — an outer `git -c` could reintroduce diff.external"
        );
    }

    #[test]
    fn git_command_sets_terminal_prompt_and_askpass_env() {
        let env = spawn_and_parse_env();
        assert_eq!(
            env.get("GIT_TERMINAL_PROMPT").map(String::as_str),
            Some("0")
        );
        assert_eq!(env.get("GIT_ASKPASS").map(String::as_str), Some("true"));
    }
}
