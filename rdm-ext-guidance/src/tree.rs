//! [`Tree`]: every file of the source repository at one revision.

use std::collections::BTreeMap;

use rdm_kernel::source::{ListedFile, ListedKind, SourceEntry, SourceRepo};

/// How many symlinks [`Tree::resolve`] follows before giving up.
const MAX_HOPS: usize = 8;

/// The files of a source repository at one revision, as one
/// [`SourceRepo::list_at`] of its root lists them.
#[derive(Debug, Clone)]
pub struct Tree {
    revision: String,
    files: BTreeMap<String, Listed>,
}

/// What the listing says of one path.
#[derive(Debug, Clone)]
struct Listed {
    kind: ListedKind,
    /// What names its content, when the repository says.
    id: Option<String>,
}

impl Tree {
    /// The tree of `files` at `revision`.
    #[must_use]
    pub fn new(revision: impl Into<String>, files: Vec<ListedFile>) -> Tree {
        Tree {
            revision: revision.into(),
            files: files
                .into_iter()
                .map(|ListedFile { path, kind, id }| (path, Listed { kind, id }))
                .collect(),
        }
    }

    /// What `path` is, when the listing has it.
    fn kind(&self, path: &str) -> Option<ListedKind> {
        self.files.get(path).map(|listed| listed.kind)
    }

    /// The revision it was listed at.
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Every file and symlink, in path order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .filter(|(_, listed)| listed.kind != ListedKind::Gitlink)
            .map(|(path, _)| path.as_str())
    }

    /// Every file that is no symlink, in path order.
    pub(crate) fn regular_files(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .filter(|(_, listed)| listed.kind == ListedKind::File)
            .map(|(path, _)| path.as_str())
    }

    /// Whether `path` names anything: a file, a symlink, a submodule or a
    /// directory. The root itself is not a path.
    #[must_use]
    pub fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.is_directory(path)
    }

    /// Whether `path` is a directory: something is beneath it.
    #[must_use]
    pub fn is_directory(&self, path: &str) -> bool {
        self.beneath(path).next().is_some()
    }

    /// Whether `path` is a submodule.
    #[must_use]
    pub fn is_submodule(&self, path: &str) -> bool {
        self.kind(path) == Some(ListedKind::Gitlink)
    }

    /// Everything beneath directory `dir`, in path order; nothing when `dir`
    /// is no directory.
    pub fn beneath(&self, dir: &str) -> impl Iterator<Item = &str> {
        let prefix = format!("{dir}/");
        self.files
            .range(prefix.clone()..)
            .map(|(path, _)| path.as_str())
            .take_while(move |path| path.starts_with(&prefix))
    }

    /// The bytes of the listed file or symlink at `path`, not followed, read
    /// from `source`; `None` when it does not have them.
    ///
    /// They are read by what names them in the listing, which also reads a
    /// file whose name is not UTF-8 and so is not spelled as it is stored.
    ///
    /// # Errors
    ///
    /// The source's error when they cannot be read.
    pub(crate) fn content(
        &self,
        source: &impl SourceRepo,
        path: &str,
    ) -> rdm_kernel::Result<Option<Vec<u8>>> {
        if let Some(id) = self.files.get(path).and_then(|listed| listed.id.as_ref()) {
            return source.read_object(id);
        }
        Ok(match source.read_at(&self.revision, path)? {
            SourceEntry::Blob(bytes) => Some(bytes),
            _ => None,
        })
    }

    /// The content of the file at `path`, read from `source` at the tree's
    /// revision.
    ///
    /// A symlink is followed by its target's spelling, for up to eight
    /// links. `None` when `path` is no file, or the link leads to none in the
    /// repository: it is absolute, leaves the repository, dangles, loops, or
    /// ends at a directory or a submodule.
    ///
    /// # Errors
    ///
    /// The source's error when a file cannot be read.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_guidance::tree::Tree;
    /// use rdm_kernel::source::{MemorySourceRepo, SourceListing, SourceRepo};
    ///
    /// let sha = "a".repeat(40);
    /// let source = MemorySourceRepo::new()
    ///     .with_file(&sha, "AGENTS.md", "Be brief.\n")
    ///     .with_symlink(&sha, "CLAUDE.md", "AGENTS.md");
    /// let SourceListing::Files(files) = source.list_at(&sha, "").unwrap() else {
    ///     unreachable!()
    /// };
    /// let tree = Tree::new(sha, files);
    /// assert_eq!(
    ///     tree.resolve(&source, "CLAUDE.md").unwrap().unwrap(),
    ///     b"Be brief.\n"
    /// );
    /// ```
    pub fn resolve(
        &self,
        source: &impl SourceRepo,
        path: &str,
    ) -> rdm_kernel::Result<Option<Vec<u8>>> {
        let mut path = path.to_string();
        for _ in 0..=MAX_HOPS {
            let linked = match self.kind(&path) {
                Some(ListedKind::File) => false,
                Some(ListedKind::Symlink) => true,
                Some(ListedKind::Gitlink) | None => return Ok(None),
            };
            let SourceEntry::Blob(bytes) = source.read_at(&self.revision, &path)? else {
                return Ok(None);
            };
            if !linked {
                return Ok(Some(bytes));
            }
            let Some(target) = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|target| target_of(&path, target))
            else {
                return Ok(None);
            };
            path = target;
        }
        Ok(None)
    }
}

/// The path a symlink at `link` naming `target` leads to, from the
/// repository root; `None` when it is absolute or leaves the repository.
fn target_of(link: &str, target: &str) -> Option<String> {
    if target.starts_with('/') {
        return None;
    }
    let mut segments: Vec<&str> = link.split('/').collect();
    segments.pop();
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    Some(segments.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_kernel::source::{MemorySourceRepo, SourceListing, SourceObjectKind};

    const SHA: &str = "1111111111111111111111111111111111111111";

    fn tree(source: &MemorySourceRepo) -> Tree {
        let SourceListing::Files(files) = source.list_at(SHA, "").unwrap() else {
            panic!("the root lists its files");
        };
        Tree::new(SHA, files)
    }

    #[test]
    fn a_path_is_a_file_a_link_a_submodule_or_a_directory() {
        let source = MemorySourceRepo::new()
            .with_file(SHA, "docs/a.md", "a")
            .with_file(SHA, "docs-old/b.md", "b")
            .with_symlink(SHA, "link", "docs")
            .with_object_kind(SHA, "vendor/lib", SourceObjectKind::Gitlink);
        let tree = tree(&source);
        for path in ["docs/a.md", "link", "vendor/lib", "docs", "vendor"] {
            assert!(tree.exists(path), "{path}");
        }
        for path in ["", "doc", "docs/", "/docs", "docs/nope", "vendor/lib/x"] {
            assert!(!tree.exists(path), "{path}");
        }
        assert!(tree.is_directory("docs") && !tree.is_directory("link"));
        assert!(tree.is_submodule("vendor/lib") && !tree.is_submodule("vendor"));
        assert_eq!(tree.beneath("docs").collect::<Vec<_>>(), ["docs/a.md"]);
        assert_eq!(
            tree.files().collect::<Vec<_>>(),
            ["docs-old/b.md", "docs/a.md", "link"]
        );
    }

    #[test]
    fn a_symlink_is_followed_inside_the_repository_only() {
        let mut source = MemorySourceRepo::new()
            .with_file(SHA, "docs/real.md", "real")
            .with_file(SHA, "top.md", "top")
            .with_symlink(SHA, "docs/near.md", "real.md")
            .with_symlink(SHA, "docs/up.md", "../top.md")
            .with_symlink(SHA, "docs/chain.md", "./near.md")
            .with_symlink(SHA, "docs/absolute.md", "/top.md")
            .with_symlink(SHA, "docs/outside.md", "../../top.md")
            .with_symlink(SHA, "docs/dangling.md", "nope.md")
            .with_symlink(SHA, "docs/loop.md", "loop.md")
            .with_symlink(SHA, "docs/dir.md", "../docs")
            .with_symlink(SHA, "docs/submodule.md", "../vendor/lib")
            .with_object_kind(SHA, "vendor/lib", SourceObjectKind::Gitlink)
            .with_symlink(SHA, "hop0", "top.md");
        for hop in 1..=8 {
            source = source.with_symlink(SHA, &format!("hop{hop}"), &format!("hop{}", hop - 1));
        }
        let tree = tree(&source);
        let read = |path: &str| {
            tree.resolve(&source, path)
                .unwrap()
                .map(|bytes| String::from_utf8(bytes).unwrap())
        };
        assert_eq!(read("docs/real.md").as_deref(), Some("real"));
        assert_eq!(read("docs/near.md").as_deref(), Some("real"));
        assert_eq!(read("docs/up.md").as_deref(), Some("top"));
        assert_eq!(read("docs/chain.md").as_deref(), Some("real"));
        for none in [
            "docs/absolute.md",
            "docs/outside.md",
            "docs/dangling.md",
            "docs/loop.md",
            "docs/dir.md",
            "docs/submodule.md",
            "vendor/lib",
            "docs",
            "nope",
        ] {
            assert_eq!(read(none), None, "{none}");
        }
        // Eight links are followed, and a ninth is not.
        assert_eq!(read("hop7").as_deref(), Some("top"));
        assert_eq!(read("hop8"), None);
    }
}
