//! Path globs over a source repository, and the paths an operation is asked
//! about.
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
    /// use rdm_extkit::glob::Pattern;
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

/// A queried path that is not a path of the repository, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    /// The path as given.
    pub path: String,
    /// Why it was refused, worded to follow the path.
    pub reason: String,
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}` {}", self.path, self.reason)
    }
}

impl std::error::Error for PathError {}

/// `raw`, a path a caller names, as a path from the repository root: less a
/// leading `./`, with a trailing `/` kept.
///
/// # Errors
///
/// [`PathError`] when `raw` names no path, is absolute, or has an empty, `.`
/// or `..` segment.
///
/// # Examples
///
/// ```
/// use rdm_extkit::glob::queried_path;
///
/// assert_eq!(queried_path("./src/lib.rs").unwrap(), "src/lib.rs");
/// assert_eq!(queried_path("src/").unwrap(), "src/");
/// assert!(queried_path("/src").is_err());
/// assert!(queried_path("src/../docs").is_err());
/// ```
pub fn queried_path(raw: &str) -> Result<String, PathError> {
    let refused = |reason: &str| PathError {
        path: raw.to_string(),
        reason: reason.to_string(),
    };
    let path = raw.strip_prefix("./").unwrap_or(raw);
    if path.is_empty() {
        return Err(refused("names no path"));
    }
    if path.starts_with('/') {
        return Err(refused("is absolute"));
    }
    let named = path.strip_suffix('/').unwrap_or(path);
    if named
        .split('/')
        .any(|segment| matches!(segment, "" | "." | ".."))
    {
        return Err(refused("has an empty, `.` or `..` segment"));
    }
    Ok(path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, path: &str) -> bool {
        Pattern::new(pattern).unwrap().matches(path)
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
        for (pattern, literal) in [("src/lib.rs", true), ("docs/", false), ("docs/*", false)] {
            assert_eq!(
                Pattern::new(pattern).unwrap().is_literal(),
                literal,
                "{pattern}"
            );
        }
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
    }

    #[test]
    fn a_queried_path_is_one_from_the_repository_root() {
        for (raw, path) in [
            ("src/lib.rs", "src/lib.rs"),
            ("./src/lib.rs", "src/lib.rs"),
            ("src/", "src/"),
            (".github/ci.yml", ".github/ci.yml"),
        ] {
            assert_eq!(queried_path(raw).unwrap(), path);
        }
        for raw in [
            "",
            "./",
            "/src",
            "../src",
            "src//lib.rs",
            "src/./a",
            "src//",
        ] {
            let err = queried_path(raw).unwrap_err();
            assert_eq!(err.path, raw);
            assert!(!err.reason.is_empty());
        }
    }
}
