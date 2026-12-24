//! The source paths a plan item's body cites.

use std::collections::BTreeSet;

use pulldown_cmark::{Event, Parser};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::link::{Link, extract_links_in};

use crate::tree::Tree;

/// The source paths `body` cites, from the repository root.
///
/// - The path of each `rdm:src/` link, whatever revision or lines it names,
///   and whether or not `tree` holds it: a plan may cite a file it is about
///   to create. A link to a commit or a document cites no path.
/// - Each inline code span that names a path of `tree`, less a leading
///   `./`, a trailing `/` and a `:<line>` or `:<line>-<line>` suffix. Any
///   other inline code is ignored, and a code block is not inline code.
///
/// # Examples
///
/// ```
/// use rdm_ext_guidance::citations::cited_paths;
/// use rdm_ext_guidance::tree::Tree;
/// use rdm_kernel::kind::KindRegistry;
/// use rdm_kernel::source::{ListedFile, ListedKind};
///
/// let tree = Tree::new(
///     "a".repeat(40),
///     vec![ListedFile { path: "src/lib.rs".to_string(), kind: ListedKind::File, id: None }],
/// );
/// let body = "Edit `src/lib.rs:12`, not `cargo test`; add [it](rdm:src/src/new.rs).";
/// let cited = cited_paths(&KindRegistry::new(), body, &tree);
/// assert_eq!(cited.into_iter().collect::<Vec<_>>(), ["src/lib.rs", "src/new.rs"]);
/// ```
#[must_use]
pub fn cited_paths(kinds: &KindRegistry, body: &str, tree: &Tree) -> BTreeSet<String> {
    let (links, _) = extract_links_in(kinds, body);
    let linked = links.into_iter().filter_map(|(_, link)| match link {
        Link::Code { path, .. } => Some(path),
        Link::Commit { .. } | Link::Doc(_) | Link::Part { .. } => None,
    });
    let named = Parser::new_ext(body, crate::markdown_options()).filter_map(|event| match event {
        Event::Code(code) => {
            let path = spelled_path(&code);
            tree.exists(path).then(|| path.to_string())
        }
        _ => None,
    });
    linked.chain(named).collect()
}

/// Inline code `code` as the path it may name.
fn spelled_path(code: &str) -> &str {
    let path = code.trim();
    let path = path.strip_prefix("./").unwrap_or(path);
    let path = without_lines(path);
    path.strip_suffix('/').unwrap_or(path)
}

/// `path` without a `:<line>` or `:<line>-<line>` suffix.
fn without_lines(path: &str) -> &str {
    let number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    match path.rsplit_once(':') {
        Some((before, lines))
            if number(lines)
                || lines
                    .split_once('-')
                    .is_some_and(|(start, end)| number(start) && number(end)) =>
        {
            before
        }
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_kernel::source::{ListedFile, ListedKind};

    fn cited(body: &str) -> Vec<String> {
        let tree = Tree::new(
            "a".repeat(40),
            ["src/lib.rs", "docs/a b.md", "Cargo.toml"]
                .map(|path| ListedFile {
                    path: path.to_string(),
                    kind: ListedKind::File,
                    id: None,
                })
                .to_vec(),
        );
        cited_paths(rdm_core::vocabulary::base_registry(), body, &tree)
            .into_iter()
            .collect()
    }

    #[test]
    fn a_source_link_cites_its_path_whether_or_not_it_exists() {
        assert_eq!(
            cited(
                "[a](rdm:src/src/lib.rs@deadbee#L3-L9) and [b](rdm:src/src/new.rs) in \
                 [c](rdm:src/docs/) under [d](rdm:src/docs/guide.md#usage)"
            ),
            ["docs/", "docs/guide.md", "src/lib.rs", "src/new.rs"]
        );
    }

    #[test]
    fn a_commit_document_or_unreadable_link_cites_nothing() {
        assert!(
            cited(
                "[a](rdm:src@deadbeef) [b](rdm:task/x) [c](rdm:src/) \
                 [d](https://example.com/src/lib.rs) [e](src/lib.rs)"
            )
            .is_empty()
        );
    }

    #[test]
    fn inline_code_cites_a_path_that_exists() {
        for code in [
            "`src/lib.rs`",
            "`./src/lib.rs`",
            "` src/lib.rs `",
            "`src/lib.rs:12`",
            "`src/lib.rs:12-40`",
        ] {
            assert_eq!(cited(code), ["src/lib.rs"], "{code}");
        }
        assert_eq!(cited("`src/` and `docs`"), ["docs", "src"]);
        assert_eq!(cited("`docs/a b.md`"), ["docs/a b.md"]);
    }

    #[test]
    fn other_code_cites_nothing() {
        for body in [
            "`src/nope.rs`",
            "`cargo test`",
            "`/src/lib.rs`",
            "`src/../src/lib.rs`",
            "`` ` ``",
            "`/`",
            "`src/lib.rs:12:3`",
            "src/lib.rs",
            "```\nsrc/lib.rs\n```",
            "    src/lib.rs",
        ] {
            assert!(cited(body).is_empty(), "{body}: {:?}", cited(body));
        }
    }
}
