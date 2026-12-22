//! The template cache: one directory per key, built once and shared by every
//! process that asks for it.
//!
//! `<key>.lock` is held shared for as long as a process uses the template and
//! exclusive while it is built, rebuilt or pruned. A process takes it only
//! under `<key>.turn`, which it holds until it has the template, so at most
//! one waits for `<key>.lock`. Several could not: macOS grants a shared lock
//! to those waiting for it one at a time, each when the one before releases
//! it, which here is when that process exits.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use crate::workflow_support::{Failure, infra};

/// The file whose presence says a template is complete.
const MANIFEST: &str = "template.json";

/// A published template. Nothing replaces or prunes it while this is alive.
pub struct Held {
    /// What the build step returned when the template was built.
    pub manifest: String,
    /// Locked shared.
    _lock: File,
}

fn open(path: &Path) -> Result<File, Failure> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(infra)
}

fn lock_shared(file: &File, on_wait: &impl Fn()) -> Result<(), Failure> {
    match file.try_lock_shared() {
        Ok(()) => Ok(()),
        Err(TryLockError::WouldBlock) => {
            on_wait();
            file.lock_shared().map_err(infra)
        }
        Err(TryLockError::Error(e)) => Err(infra(e)),
    }
}

fn lock_exclusive(file: &File, on_wait: &impl Fn()) -> Result<(), Failure> {
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(TryLockError::WouldBlock) => {
            on_wait();
            file.lock().map_err(infra)
        }
        Err(TryLockError::Error(e)) => Err(infra(e)),
    }
}

/// The template `key` names, under `cache/<key>`, held for use. When there is
/// none, `build` fills that directory and returns the manifest. `on_wait` is
/// called before each wait for another process.
pub fn acquire(
    cache: &Path,
    key: &str,
    on_wait: impl Fn(),
    build: impl Fn(&Path) -> Result<String, Failure>,
) -> Result<Held, Failure> {
    std::fs::create_dir_all(cache).map_err(infra)?;
    let dir = cache.join(key);
    let manifest = dir.join(MANIFEST);
    let turn = open(&cache.join(format!("{key}.turn")))?;
    lock_exclusive(&turn, &on_wait)?;
    let lock = open(&cache.join(format!("{key}.lock")))?;
    // An exclusive lock cannot become a shared one atomically, so a template
    // just built is looked up again like any other.
    loop {
        lock_shared(&lock, &on_wait)?;
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            return Ok(Held {
                manifest: text,
                _lock: lock,
            });
        }
        lock.unlock().map_err(infra)?;

        lock_exclusive(&lock, &on_wait)?;
        prune(cache, key);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(infra)?;
        }
        std::fs::create_dir_all(&dir).map_err(infra)?;
        let text = build(&dir)?;
        std::fs::write(&manifest, text).map_err(infra)?;
        lock.unlock().map_err(infra)?;
    }
}

/// Removes the templates of other builds no process is using. Their lock
/// files stay: another process may have one open, and a new file at that path
/// would be a second lock for the same template.
fn prune(cache: &Path, key: &str) {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(other) = name.strip_suffix(".lock") else {
            continue;
        };
        if other == key {
            continue;
        }
        if let Ok(file) = open(&entry.path())
            && file.try_lock().is_ok()
        {
            let _ = std::fs::remove_dir_all(cache.join(other));
        }
    }
}

mod tests {
    use std::io::{BufRead, BufReader, Read};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdout, Command, Stdio};

    use tempfile::TempDir;

    use super::{Held, MANIFEST, acquire};
    use crate::fixture::template;
    use crate::harness::{Repo, copy_dir, copy_dir_with, fresh};
    use crate::workflow_support::{Failure, infra};

    const CACHE_VAR: &str = "OP_PARITY_CACHE_DIR";
    const KEY_VAR: &str = "OP_PARITY_CACHE_KEY";
    /// Starts each line the other process reports on.
    const MARK: &str = "op-parity-cache: ";

    /// A small template, in a new directory each time as the real one is;
    /// its manifest is that directory's path.
    fn build_small(dir: &Path) -> Result<String, Failure> {
        let root = TempDir::new_in(dir).map_err(infra)?.keep();
        for (path, bytes) in small_files() {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("a parent")).map_err(infra)?;
            std::fs::write(path, bytes).map_err(infra)?;
        }
        Ok(root.display().to_string())
    }

    fn small_files() -> Vec<(String, String)> {
        ["00", "17", "ff"]
            .iter()
            .flat_map(|d| (0..3).map(move |n| (format!("objects/{d}/{n}"), format!("{d}-{n}"))))
            .collect()
    }

    fn root(held: &Held) -> PathBuf {
        PathBuf::from(&held.manifest)
    }

    fn assert_complete(copy: &Path) {
        for (path, bytes) in small_files() {
            let copied = std::fs::read_to_string(copy.join(&path))
                .unwrap_or_else(|e| panic!("the copy lacks {path}: {e}"));
            assert_eq!(copied, bytes, "{path}");
        }
    }

    /// Another process acquiring a template: this binary, running only
    /// [`other_process`].
    struct Other {
        child: Child,
        out: BufReader<ChildStdout>,
    }

    impl Other {
        fn start(cache: &Path, key: &str) -> Other {
            let mut child = Command::new(std::env::current_exe().expect("this binary"))
                .args(["--exact", "cache::tests::other_process"])
                .args(["--ignored", "--nocapture"])
                .env(CACHE_VAR, cache)
                .env(KEY_VAR, key)
                .stdout(Stdio::piped())
                .spawn()
                .expect("the other process starts");
            let out = BufReader::new(child.stdout.take().expect("piped stdout"));
            Other { child, out }
        }

        /// The next thing it reports; blocks until it does.
        fn next_report(&mut self) -> String {
            let mut line = String::new();
            while self.out.read_line(&mut line).expect("its output") > 0 {
                if let Some(report) = line.trim_end().strip_prefix(MARK) {
                    return report.to_string();
                }
                line.clear();
            }
            panic!("the other process ended without a report");
        }

        /// Waits for it to succeed; returns the rest of its output.
        fn finish(mut self) -> String {
            let mut rest = String::new();
            self.out.read_to_string(&mut rest).expect("its output");
            let status = self.child.wait().expect("the other process ends");
            assert!(status.success(), "the other process failed:\n{rest}");
            rest
        }
    }

    #[test]
    #[ignore = "the second process of the tests below"]
    fn other_process() {
        let (Some(cache), Ok(key)) = (std::env::var_os(CACHE_VAR), std::env::var(KEY_VAR)) else {
            return;
        };
        // libtest may have left a line open, so each report starts a new one.
        let report = |what: &str| println!("\n{MARK}{what}");
        acquire(
            Path::new(&cache),
            &key,
            || report("waiting"),
            |dir| {
                let manifest = build_small(dir)?;
                report("built");
                Ok(manifest)
            },
        )
        .unwrap_or_else(|f| panic!("{f}"));
    }

    fn acquire_small(cache: &Path, key: &str) -> Held {
        acquire(cache, key, || {}, build_small).unwrap_or_else(|f| panic!("{f}"))
    }

    #[test]
    fn a_copy_survives_another_process_pruning() {
        let dir = TempDir::new().expect("a temp dir");
        let (cache, copy) = (dir.path().join("cache"), dir.path().join("copy"));
        let held = acquire_small(&cache, "a");
        copy_dir_with(&root(&held), &copy, || {
            Other::start(&cache, "b").finish();
        });
        assert_complete(&copy);

        // Once nothing uses it, it is pruned.
        drop(held);
        Other::start(&cache, "c").finish();
        assert!(
            !cache.join("a").exists(),
            "the unused template is still there"
        );
    }

    #[test]
    fn a_copy_survives_another_process_rebuilding() {
        let dir = TempDir::new().expect("a temp dir");
        let (cache, copy) = (dir.path().join("cache"), dir.path().join("copy"));
        let held = acquire_small(&cache, "a");
        let old = root(&held);
        let mut started = None;
        copy_dir_with(&old, &copy, || {
            std::fs::remove_file(cache.join("a").join(MANIFEST)).expect("remove the manifest");
            let mut other = Other::start(&cache, "a");
            started = Some((other.next_report(), other));
        });
        assert_complete(&copy);
        let (report, other) = started.expect("the hook ran");
        assert_eq!(report, "waiting");

        // Once nothing uses it, the other process rebuilds it.
        drop(held);
        let rest = other.finish();
        assert!(
            rest.contains(&format!("{MARK}built")),
            "no rebuild:\n{rest}"
        );
        assert!(!old.exists(), "the old template is still there");
        assert_ne!(root(&acquire_small(&cache, "a")), old);
    }

    /// Commits in `checkout` with git's maintenance in the foreground and
    /// due at the first loose object; returns how many objects it packed.
    fn packed_by_a_commit(repo: &Repo, checkout: &Path, config: &[&str]) -> usize {
        // Git estimates the loose objects from `objects/17` alone; these
        // blobs' ids start with 17.
        for content in ["32", "119"] {
            let file = repo.dir.path().join(content);
            std::fs::write(&file, content).expect("write");
            let id = repo.git(
                checkout,
                &["hash-object", "-w", &file.display().to_string()],
            );
            assert!(id.starts_with("17"), "{content} is {id}");
        }
        let mut args = Vec::new();
        for setting in [
            "gc.auto=1",
            "maintenance.geometric-repack.auto=-1",
            "maintenance.autoDetach=false",
            "gc.autoDetach=false",
        ]
        .iter()
        .chain(config)
        {
            args.extend(["-c", setting]);
        }
        args.extend(["commit", "--quiet", "--allow-empty", "-m", "chore: empty"]);
        repo.git(checkout, &args);
        let counts = repo.git(checkout, &["count-objects", "-v"]);
        counts
            .lines()
            .find_map(|line| line.strip_prefix("in-pack: "))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no in-pack count:\n{counts}"))
    }

    #[test]
    fn git_does_not_pack_the_template() {
        let copy = || {
            let repo = fresh();
            copy_dir(&template().code, &repo.code());
            repo
        };
        let (quiet, forced) = (copy(), copy());
        for name in ["plan", "code"] {
            let packed = |repo: &Repo, config: &[&str]| {
                packed_by_a_commit(repo, &repo.dir.path().join(name), config)
            };
            assert_eq!(packed(&quiet, &[]), 0, "git packed {name}");
            assert_ne!(
                packed(&forced, &["maintenance.auto=true"]),
                0,
                "maintenance does not pack {name} even when it is on"
            );
        }
    }
}
