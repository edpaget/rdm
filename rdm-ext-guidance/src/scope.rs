//! A document's scope: the path globs it applies to, in the
//! [syntax](rdm_extkit::glob#syntax) the extensions share.

use rdm_extkit::glob::{Pattern, PatternError};

use crate::tree::Tree;

/// The paths a document applies to: one or more patterns.
#[derive(Debug, Clone)]
pub struct Scope {
    patterns: Vec<Pattern>,
}

impl Scope {
    /// Compiles `patterns`.
    ///
    /// # Errors
    ///
    /// Every pattern [`Pattern::new`] refuses.
    pub fn new(patterns: Vec<String>) -> Result<Scope, Vec<PatternError>> {
        let mut compiled = Vec::new();
        let mut refused = Vec::new();
        for pattern in &patterns {
            match Pattern::new(pattern) {
                Ok(pattern) => compiled.push(pattern),
                Err(err) => refused.push(err),
            }
        }
        if refused.is_empty() {
            Ok(Scope { patterns: compiled })
        } else {
            Err(refused)
        }
    }

    /// The patterns as written.
    #[must_use]
    pub fn patterns(&self) -> Vec<&str> {
        self.patterns.iter().map(Pattern::as_str).collect()
    }

    /// Whether any pattern matches any of `paths`, each spelled as
    /// [`expand`] gives it.
    #[must_use]
    pub fn matches(&self, paths: &[String]) -> bool {
        paths.iter().any(|path| self.covers(path))
    }

    /// Whether any pattern matches `path`, spelled as [`expand`] gives it.
    #[must_use]
    pub fn covers(&self, path: &str) -> bool {
        self.patterns.iter().any(|pattern| pattern.matches(path))
    }

    /// The patterns that name a directory of `tree` as if it were a file,
    /// and so match nothing in it: the author most likely meant the pattern
    /// with a trailing `/`.
    #[must_use]
    pub fn directories(&self, tree: &Tree) -> Vec<&str> {
        self.patterns
            .iter()
            .filter(|pattern| pattern.is_literal() && tree.is_directory(pattern.as_str()))
            .map(Pattern::as_str)
            .collect()
    }
}

/// The paths queried path `path` stands for, matched against a scope.
///
/// - A directory at `tree`'s revision, or any path written with a trailing
///   `/`, stands for the directory (`P/`) and every file beneath it, so a
///   scope on part of a cited directory matches.
/// - A submodule stands for itself and for the directory it is checked out
///   as (`P` and `P/`).
/// - Any other path, there or not, stands for itself.
#[must_use]
pub fn expand(path: &str, tree: &Tree) -> Vec<String> {
    let directory = path.trim_end_matches('/');
    if directory.len() < path.len() || tree.is_directory(directory) {
        std::iter::once(format!("{directory}/"))
            .chain(tree.beneath(directory).map(str::to_string))
            .collect()
    } else if tree.is_submodule(path) {
        vec![path.to_string(), format!("{path}/")]
    } else {
        vec![path.to_string()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_kernel::source::{ListedFile, ListedKind};

    fn tree() -> Tree {
        let file = |path: &str, kind| ListedFile {
            path: path.to_string(),
            kind,
            id: None,
        };
        Tree::new(
            "a".repeat(40),
            vec![
                file("docs/a.md", ListedKind::File),
                file("docs/deep/b.md", ListedKind::File),
                file("docs-old/c.md", ListedKind::File),
                file("src/lib.rs", ListedKind::File),
                file("vendor/lib", ListedKind::Gitlink),
            ],
        )
    }

    #[test]
    fn a_pattern_naming_a_directory_as_a_file_is_reported() {
        let scope = Scope::new(
            [
                "docs",
                "docs/",
                "docs/*",
                "src/lib.rs",
                "nope",
                "vendor/lib",
            ]
            .map(str::to_string)
            .to_vec(),
        )
        .unwrap();
        assert_eq!(scope.directories(&tree()), ["docs"]);
    }

    #[test]
    fn every_pattern_that_cannot_match_is_refused() {
        let refused = Scope::new(vec!["/a".into(), "ok".into(), "b[".into()]).unwrap_err();
        let patterns: Vec<&str> = refused.iter().map(|err| err.pattern.as_str()).collect();
        assert_eq!(patterns, ["/a", "b["]);
    }

    #[test]
    fn any_pattern_matching_any_path_matches() {
        let scope = Scope::new(vec!["src/**".into(), "docs/**".into()]).unwrap();
        assert!(scope.matches(&["README.md".into(), "docs/a.md".into()]));
        assert!(!scope.matches(&["README.md".into()]));
        assert!(!scope.matches(&[]));
    }

    #[test]
    fn a_queried_directory_stands_for_what_is_beneath_it() {
        let tree = tree();
        for spelled in ["docs", "docs/"] {
            assert_eq!(
                expand(spelled, &tree),
                ["docs/", "docs/a.md", "docs/deep/b.md"]
            );
        }
        // One that is not there yet still stands for a directory when it is
        // written as one.
        assert_eq!(expand("new/", &tree), ["new/"]);
        assert_eq!(expand("new", &tree), ["new"]);
        assert_eq!(expand("src/lib.rs", &tree), ["src/lib.rs"]);
        assert_eq!(expand("vendor/lib", &tree), ["vendor/lib", "vendor/lib/"]);
        let new = Scope::new(vec!["new/".into()]).unwrap();
        assert!(new.matches(&expand("new/", &tree)));
        let part = Scope::new(vec!["docs/deep/**".into()]).unwrap();
        assert!(part.matches(&expand("docs", &tree)));
        let vendored = Scope::new(vec!["vendor/**".into()]).unwrap();
        assert!(vendored.matches(&expand("vendor/lib", &tree)));
        let inside = Scope::new(vec!["vendor/lib/".into()]).unwrap();
        assert!(inside.matches(&expand("vendor/lib", &tree)));
    }
}
