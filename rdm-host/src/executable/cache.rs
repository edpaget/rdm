//! The manifest cache: an executable extension's manifest, kept between
//! commands so a command that involves no operation or event of the
//! extension never starts it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::manifest::Manifest;

/// The cache entry format this host reads and writes.
///
/// 4 is the first written by a host that reads a manifest's slots and its
/// routes' titles: an entry of an older format may have lost them, one of
/// format 2 its contributed fields too, and one of format 1 its routes and
/// assets.
const FORMAT: u32 = 4;

/// Manifests cached on disk, one file per executable:
/// `<dir>/<sha256 of the canonical path>.json`.
///
/// An entry is a hit only while the executable's canonical path, size and
/// modification time all match what they were when the manifest was read,
/// so replacing, rebuilding or touching the executable, or pointing a
/// symlink elsewhere, makes it a miss. A file rewritten with the same size
/// and modification time is not noticed here; the manifest check at a lazy
/// start catches it.
///
/// The cache is an optimisation: a failure to read or write it is a miss,
/// and a failure is never cached, so a broken extension is retried on the
/// next command. Writes go to a temporary file renamed into place, so
/// concurrent rdm processes never see a torn entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestCache {
    dir: PathBuf,
}

/// What identifies one build of an executable: its canonical path, size
/// and modification time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    /// The canonical path.
    pub path: PathBuf,
    /// The size in bytes.
    pub size: u64,
    /// The modification time since the Unix epoch.
    pub mtime: Mtime,
}

/// A modification time since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mtime {
    /// Whole seconds.
    pub secs: u64,
    /// Nanoseconds past them.
    pub nanos: u32,
}

impl Stamp {
    /// The stamp of the executable at `path`, as it is now.
    ///
    /// # Errors
    ///
    /// When `path` cannot be canonicalized or read, or its modification
    /// time is unknown or before the epoch.
    pub fn of(path: &Path) -> io::Result<Stamp> {
        let canonical = fs::canonicalize(path)?;
        let metadata = fs::metadata(&canonical)?;
        let since = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        Ok(Stamp {
            path: canonical,
            size: metadata.len(),
            mtime: Mtime {
                secs: since.as_secs(),
                nanos: since.subsec_nanos(),
            },
        })
    }
}

/// One cache file.
#[derive(Serialize, Deserialize)]
struct Entry {
    format: u32,
    #[serde(flatten)]
    stamp: Stamp,
    manifest: Manifest,
}

impl ManifestCache {
    /// A cache in directory `dir`, created when the first entry is stored.
    pub fn new(dir: impl Into<PathBuf>) -> ManifestCache {
        ManifestCache { dir: dir.into() }
    }

    /// The directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file the entry for the executable at canonical path `canonical`
    /// is kept in.
    fn file(&self, canonical: &Path) -> PathBuf {
        let digest: String = Sha256::digest(canonical.as_os_str().as_encoded_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.dir.join(format!("{digest}.json"))
    }

    /// The cached manifest of the executable at `path`, when its entry
    /// matches the executable as it is now; `None` on any miss.
    #[must_use]
    pub fn lookup(&self, path: &Path) -> Option<Manifest> {
        let stamp = Stamp::of(path).ok()?;
        let text = fs::read_to_string(self.file(&stamp.path)).ok()?;
        let entry: Entry = serde_json::from_str(&text).ok()?;
        (entry.format == FORMAT && entry.stamp == stamp).then_some(entry.manifest)
    }

    /// Stores `manifest` as the manifest of the executable `stamp` names,
    /// as it was stamped — before it was started, so an executable
    /// replaced while its manifest was read misses next time.
    ///
    /// # Errors
    ///
    /// When the directory or the entry cannot be written; the caller may
    /// ignore it, the entry then being a miss.
    pub fn store(&self, stamp: &Stamp, manifest: &Manifest) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let file = self.file(&stamp.path);
        let entry = Entry {
            format: FORMAT,
            stamp: stamp.clone(),
            manifest: manifest.clone(),
        };
        let mut temp = tempfile_in(&self.dir)?;
        let written = serde_json::to_vec_pretty(&entry)
            .map_err(io::Error::other)
            .and_then(|bytes| temp.1.write_all(&bytes))
            .and_then(|()| temp.1.sync_all());
        let renamed = written.and_then(|()| fs::rename(&temp.0, &file));
        if renamed.is_err() {
            let _ = fs::remove_file(&temp.0);
        }
        renamed
    }

    /// Drops the entry of the executable at `path`, if any.
    pub fn forget(&self, path: &Path) {
        if let Ok(canonical) = fs::canonicalize(path) {
            let _ = fs::remove_file(self.file(&canonical));
        }
    }
}

/// A new file in `dir` no other process will pick, opened for writing.
fn tempfile_in(dir: &Path) -> io::Result<(PathBuf, fs::File)> {
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or_default();
    for attempt in 0..16u32 {
        let path = dir.join(format!(
            ".entry-{}-{nanos}-{attempt}.tmp",
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary file name in the manifest cache",
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::{Duration, SystemTime};

    use semver::{Version, VersionReq};

    use super::*;

    fn manifest(name: &str) -> Manifest {
        Manifest {
            name: name.to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1").unwrap(),
            requires: BTreeMap::new(),
            operations: Vec::new(),
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        }
    }

    /// A temporary directory holding an "executable" `ext` and a cache
    /// directory that does not exist yet.
    fn setup() -> (tempfile::TempDir, PathBuf, ManifestCache) {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("ext");
        fs::write(&exe, "build one").unwrap();
        let cache = ManifestCache::new(dir.path().join("cache").join("extensions"));
        (dir, exe, cache)
    }

    fn cached(cache: &ManifestCache, exe: &Path, name: &str) {
        cache
            .store(&Stamp::of(exe).unwrap(), &manifest(name))
            .unwrap();
    }

    #[test]
    fn a_stored_manifest_is_a_hit_and_the_directory_is_created() {
        let (_dir, exe, cache) = setup();
        assert!(!cache.dir().exists());
        assert_eq!(cache.lookup(&exe), None);
        cached(&cache, &exe, "a");
        assert!(cache.dir().is_dir());
        assert_eq!(cache.lookup(&exe), Some(manifest("a")));
        let files: Vec<_> = fs::read_dir(cache.dir()).unwrap().collect();
        assert_eq!(files.len(), 1, "no temporary file is left behind");
    }

    #[test]
    fn a_size_change_misses() {
        let (_dir, exe, cache) = setup();
        cached(&cache, &exe, "a");
        let modified = fs::metadata(&exe).unwrap().modified().unwrap();
        fs::write(&exe, "build two, longer").unwrap();
        fs::File::options()
            .write(true)
            .open(&exe)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(cache.lookup(&exe), None);
    }

    #[test]
    fn an_mtime_change_misses() {
        let (_dir, exe, cache) = setup();
        cached(&cache, &exe, "a");
        fs::File::options()
            .write(true)
            .open(&exe)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(5))
            .unwrap();
        assert_eq!(cache.lookup(&exe), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_pointed_elsewhere_misses() {
        let (dir, exe, cache) = setup();
        let other = dir.path().join("other");
        fs::copy(&exe, &other).unwrap();
        fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(fs::metadata(&exe).unwrap().modified().unwrap())
            .unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&exe, &link).unwrap();
        cached(&cache, &link, "a");
        assert_eq!(cache.lookup(&link), Some(manifest("a")));
        assert_eq!(
            cache.lookup(&exe),
            Some(manifest("a")),
            "keyed by the target"
        );
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert_eq!(cache.lookup(&link), None);
    }

    #[test]
    fn a_corrupt_or_wrong_format_entry_misses() {
        let (_dir, exe, cache) = setup();
        cached(&cache, &exe, "a");
        let file = cache.file(&fs::canonicalize(&exe).unwrap());
        let text = fs::read_to_string(&file).unwrap();
        // An entry an older rdm wrote may lack what it did not know of.
        for format in ["1", "2", "3", "5"] {
            let other = text.replace("\"format\": 4", &format!("\"format\": {format}"));
            assert_ne!(other, text);
            fs::write(&file, other).unwrap();
            assert_eq!(cache.lookup(&exe), None, "format {format}");
        }
        fs::write(&file, "{ not json").unwrap();
        assert_eq!(cache.lookup(&exe), None);
    }

    #[test]
    fn forget_drops_the_entry_and_a_missing_executable_misses() {
        let (_dir, exe, cache) = setup();
        cached(&cache, &exe, "a");
        cache.forget(&exe);
        assert_eq!(cache.lookup(&exe), None);
        cached(&cache, &exe, "a");
        fs::remove_file(&exe).unwrap();
        assert_eq!(cache.lookup(&exe), None);
    }

    #[test]
    fn a_store_into_an_unwritable_place_fails_without_an_entry() {
        let (dir, exe, _) = setup();
        let blocker = dir.path().join("blocker");
        fs::write(&blocker, "a file, not a directory").unwrap();
        let cache = ManifestCache::new(blocker.join("cache"));
        assert!(
            cache
                .store(&Stamp::of(&exe).unwrap(), &manifest("a"))
                .is_err()
        );
        assert_eq!(cache.lookup(&exe), None);
    }
}
