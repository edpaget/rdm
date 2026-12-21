//! Path globs: a document's scope, and the location guidance is read from.
//!
//! # Syntax
//!
//! A pattern matches a whole path from the repository root, case-sensitively,
//! dot files like any other.
//!
//! | Pattern | Matches |
//! |---|---|
//! | `*`, `?` | any characters, or one, but not `/` |
//! | `**` as a whole segment | any number of segments |
//! | `[ab]`, `{a,b}` | one of the characters, or one of the alternatives |
//! | `docs/` | everything beneath `docs`, as `docs/**` |
//! | `src/lib.rs` | that path only; a directory's name matches nothing beneath it |
//!
//! A `\` takes the next character literally.

use globset::{GlobBuilder, GlobMatcher};

use crate::tree::Tree;

/// A pattern that can never match a path of the repository, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError {
    /// The pattern as written.
    pub pattern: String,
    /// Why it was refused, worded to follow the pattern.
    pub reason: String,
}

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pattern `{}` {}", self.pattern, self.reason)
    }
}

impl std::error::Error for PatternError {}

/// One glob, in the module's [syntax](self#syntax).
#[derive(Debug, Clone)]
pub struct Pattern {
    text: String,
    matcher: GlobMatcher,
}

impl Pattern {
    /// Compiles `text`.
    ///
    /// # Errors
    ///
    /// [`PatternError`] when `text` is not a valid glob, or could never
    /// match: it starts with `/` or `!`, or has an empty, `.` or `..`
    /// segment.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_guidance::scope::Pattern;
    ///
    /// let docs = Pattern::new("docs/guidance/*.md").unwrap();
    /// assert!(docs.matches("docs/guidance/testing.md"));
    /// assert!(!docs.matches("docs/guidance/old/testing.md"));
    /// assert!(Pattern::new("/docs").is_err());
    /// ```
    pub fn new(text: &str) -> Result<Pattern, PatternError> {
        let refused = |reason: String| PatternError {
            pattern: text.to_string(),
            reason,
        };
        if text.starts_with('/') {
            return Err(refused(
                "starts with `/` — write it relative to the repository root".to_string(),
            ));
        }
        if text.starts_with('!') {
            return Err(refused(
                "starts with `!` — a pattern cannot exclude paths".to_string(),
            ));
        }
        let beneath = text.strip_suffix('/');
        if let Some(segment) = beneath
            .unwrap_or(text)
            .split('/')
            .find(|segment| matches!(*segment, "" | "." | ".."))
        {
            let segment = if segment.is_empty() {
                "an empty".to_string()
            } else {
                format!("a `{segment}`")
            };
            return Err(refused(format!(
                "has {segment} segment, which no repository path has"
            )));
        }
        let glob = beneath.map_or_else(|| text.to_string(), |dir| format!("{dir}/**"));
        let matcher = GlobBuilder::new(&glob)
            .literal_separator(true)
            .backslash_escape(true)
            .build()
            .map_err(|err| refused(format!("is not a valid glob: {}", err.kind())))?
            .compile_matcher();
        Ok(Pattern {
            text: text.to_string(),
            matcher,
        })
    }

    /// The pattern as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Whether the pattern matches `path`, as a whole.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        self.matcher.is_match(path)
    }

    /// Whether the pattern has no wildcard and no trailing `/`, so it names
    /// one path.
    #[must_use]
    pub fn is_literal(&self) -> bool {
        !self.text.ends_with('/') && !self.text.contains(['*', '?', '[', '{', '\\'])
    }
}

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
        self.patterns
            .iter()
            .any(|pattern| paths.iter().any(|path| pattern.matches(path)))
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

    fn matches(pattern: &str, path: &str) -> bool {
        Pattern::new(pattern).unwrap().matches(path)
    }

    fn tree() -> Tree {
        let file = |path: &str, kind| ListedFile {
            path: path.to_string(),
            kind,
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
    fn a_star_stays_in_its_segment() {
        assert!(matches("src/*.rs", "src/lib.rs"));
        assert!(!matches("src/*.rs", "src/a/lib.rs"));
        assert!(matches("src/?.rs", "src/a.rs"));
        assert!(!matches("src?lib.rs", "src/lib.rs"));
        assert!(!matches("lib.rs", "src/lib.rs"), "a whole path");
        assert!(!matches("src/lib", "src/lib.rs"), "a whole path");
    }

    #[test]
    fn a_double_star_segment_crosses_directories() {
        assert!(matches("src/**", "src/a/b/lib.rs"));
        assert!(!matches("src/**", "src-gen/lib.rs"));
        assert!(matches("**/*.md", "a.md"));
        assert!(matches("**/*.md", "docs/deep/a.md"));
        assert!(matches("rdm-*/**", "rdm-core/src/lib.rs"));
        assert!(!matches("rdm-*/**", "docs/rdm-core.md"));
        assert!(matches("a/**/z.rs", "a/z.rs"));
        assert!(matches("a/**/z.rs", "a/b/c/z.rs"));
    }

    #[test]
    fn classes_alternatives_case_and_dot_files() {
        assert!(matches("src/[ab].rs", "src/b.rs"));
        assert!(!matches("src/[ab].rs", "src/c.rs"));
        assert!(matches("{src,docs}/**", "docs/a.md"));
        assert!(!matches("SRC/**", "src/lib.rs"));
        assert!(matches("*", ".gitignore"));
        assert!(matches(".github/**", ".github/workflows/ci.yml"));
        assert!(matches(r"src/\[x\].rs", "src/[x].rs"));
    }

    #[test]
    fn a_trailing_slash_is_everything_beneath() {
        assert!(matches("editors/emacs/", "editors/emacs/lisp/rdm.el"));
        assert!(!matches("editors/emacs/", "editors/emacs"));
        assert!(!matches("editors/emacs/", "editors/emacs-old/rdm.el"));
    }

    #[test]
    fn a_pattern_without_a_wildcard_names_one_path() {
        assert!(matches("src/lib.rs", "src/lib.rs"));
        assert!(!matches("rdm-core", "rdm-core/src/lib.rs"));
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
    fn a_pattern_that_cannot_match_is_refused() {
        for pattern in [
            "",
            "/",
            "/src",
            "!src/**",
            "./src",
            "src/../docs",
            "src/.",
            "a//b",
            "a[",
            "{a",
        ] {
            let err = Pattern::new(pattern).unwrap_err();
            assert_eq!(err.pattern, pattern);
            assert!(!err.reason.is_empty());
        }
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
