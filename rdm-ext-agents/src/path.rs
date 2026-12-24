//! The search for a program on `PATH`.
//!
//! The crate keeps its own. The one in `rdm-cli` (`rdm bootstrap`) is private
//! to that adapter, which no extension may depend on, and takes any regular
//! file: here a file that cannot be run must not pass, because tmux would
//! open a window for it that vanishes and report success.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The absolute path of the first executable regular file called `name` in
/// the directories of `path`, a `PATH` value. An absolute `name` is that file
/// itself, whatever `path` holds.
pub(crate) fn find(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let file = Path::new(name);
    if file.is_absolute() {
        return is_executable_file(file).then(|| file.to_path_buf());
    }
    std::env::split_paths(path?)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable_file(candidate))
        .and_then(|found| std::path::absolute(found).ok())
}

fn is_executable_file(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::Permissions;

    fn file(path: &Path, mode: u32) {
        std::fs::write(path, "").unwrap();
        std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn only_an_executable_regular_file_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let [first, second, third] = ["first", "second", "third"].map(|name| dir.path().join(name));
        for path in [&first, &second, &third] {
            std::fs::create_dir(path).unwrap();
        }
        file(&first.join("agent"), 0o644);
        std::fs::create_dir(second.join("agent")).unwrap();
        let path = std::env::join_paths([&first, &second]).unwrap();
        assert_eq!(find("agent", Some(&path)), None);

        file(&third.join("agent"), 0o755);
        let path = std::env::join_paths([&first, &second, &third]).unwrap();
        assert_eq!(find("agent", Some(&path)), Some(third.join("agent")));
        assert_eq!(find("other", Some(&path)), None);
        assert_eq!(find("agent", None), None);
    }

    #[test]
    fn an_absolute_path_is_taken_without_a_search() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("editor");
        let name = program.to_str().unwrap();
        assert_eq!(find(name, None), None);
        file(&program, 0o644);
        assert_eq!(find(name, None), None);
        std::fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find(name, None), Some(program.clone()));
    }
}
