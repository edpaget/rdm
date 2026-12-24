//! Which guidance documents apply.

use std::collections::BTreeSet;

use rdm_host::Warning;

use crate::KIT;
use crate::document::{GuidanceDocument, Reviewer, Stage};
use crate::scope::expand;
use crate::tree::Tree;

/// What a selection asks for. A dimension left `None` does not filter.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// The stage a document must apply to.
    pub stage: Option<Stage>,
    /// The reviewers a document must be routed to one of.
    pub reviewers: Option<Vec<Reviewer>>,
    /// The paths a scoped document must match one of. An empty set, unlike
    /// `None`, keeps only the unscoped documents.
    pub paths: Option<BTreeSet<String>>,
}

/// The `documents` that match every dimension of `filter`, in path order.
///
/// A document without a scope matches whatever paths are asked for; one with
/// a scope matches when a pattern matches a queried path, as
/// [`expand`] reads it at `tree`'s revision.
#[must_use]
pub fn select(
    documents: Vec<GuidanceDocument>,
    filter: &Filter,
    tree: &Tree,
) -> Vec<GuidanceDocument> {
    let paths: Option<Vec<String>> = filter
        .paths
        .as_ref()
        .map(|paths| paths.iter().flat_map(|path| expand(path, tree)).collect());
    let mut selected: Vec<GuidanceDocument> = documents
        .into_iter()
        .filter(|document| {
            filter
                .stage
                .is_none_or(|stage| document.stages.contains(&stage))
                && filter.reviewers.as_ref().is_none_or(|reviewers| {
                    reviewers
                        .iter()
                        .any(|reviewer| document.reviewers.contains(reviewer))
                })
                && match (&document.scope, &paths) {
                    (Some(scope), Some(paths)) => scope.matches(paths),
                    (None, _) | (_, None) => true,
                }
        })
        .collect();
    selected.sort_by(|a, b| a.path.cmp(&b.path));
    selected
}

/// A warning for each scope pattern of `documents` that names a directory of
/// `tree` without a trailing `/`, and so matches nothing in it.
#[must_use]
pub fn directory_scopes(documents: &[GuidanceDocument], tree: &Tree) -> Vec<Warning> {
    documents
        .iter()
        .filter_map(|document| Some((document, document.scope.as_ref()?)))
        .flat_map(|(document, scope)| {
            scope.directories(tree).into_iter().map(|pattern| {
                KIT.warning(
                    "directory-scope",
                    format!(
                        "{}: scope `{pattern}` names a directory and matches nothing in it — \
                         write `{pattern}/` to match everything beneath it",
                        document.path
                    ),
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{fallback, parse};
    use rdm_kernel::source::{ListedFile, ListedKind};

    fn tree() -> Tree {
        Tree::new(
            "a".repeat(40),
            ["docs/a.md", "src/lib.rs", "src/deep/x.rs"]
                .map(|path| ListedFile {
                    path: path.to_string(),
                    kind: ListedKind::File,
                    id: None,
                })
                .to_vec(),
        )
    }

    fn document(path: &str, frontmatter: &str) -> GuidanceDocument {
        parse(
            path,
            &format!("---\ntitle: T\nkind: practice\n{frontmatter}---\n"),
        )
        .unwrap()
        .document
    }

    /// Out of path order, so a selection has to order them.
    fn documents() -> Vec<GuidanceDocument> {
        vec![
            document("src.md", "stages: [review]\nscope: ['src/**']\n"),
            document("docs.md", "stages: [review]\nscope: [docs/]\n"),
            document(
                "all.md",
                "stages: [plan, review]\nreviewers: [tests, security]\n",
            ),
        ]
    }

    fn paths(filter: &Filter) -> Vec<String> {
        select(documents(), filter, &tree())
            .into_iter()
            .map(|document| document.path)
            .collect()
    }

    fn touching(cited: &[&str]) -> Filter {
        Filter {
            paths: Some(cited.iter().map(ToString::to_string).collect()),
            ..Filter::default()
        }
    }

    #[test]
    fn no_filter_keeps_every_document_in_path_order() {
        assert_eq!(paths(&Filter::default()), ["all.md", "docs.md", "src.md"]);
    }

    #[test]
    fn a_stage_and_a_reviewer_each_filter() {
        let stage = Filter {
            stage: Some(Stage::Plan),
            ..Filter::default()
        };
        assert_eq!(paths(&stage), ["all.md"]);
        let reviewer = Filter {
            reviewers: Some(vec![Reviewer::Architecture]),
            ..Filter::default()
        };
        assert_eq!(paths(&reviewer), ["docs.md", "src.md"]);
        let either = Filter {
            reviewers: Some(vec![Reviewer::Security, Reviewer::Architecture]),
            ..Filter::default()
        };
        assert_eq!(paths(&either), ["all.md", "docs.md", "src.md"]);
        let both = Filter {
            stage: Some(Stage::Plan),
            reviewers: Some(vec![Reviewer::Architecture]),
            paths: None,
        };
        assert!(paths(&both).is_empty());
    }

    #[test]
    fn paths_keep_unscoped_documents_and_the_scopes_they_touch() {
        assert_eq!(paths(&touching(&["src/lib.rs"])), ["all.md", "src.md"]);
        assert_eq!(paths(&touching(&["src/new.rs"])), ["all.md", "src.md"]);
        assert_eq!(
            paths(&touching(&["docs", "src/lib.rs"])),
            ["all.md", "docs.md", "src.md"]
        );
        assert_eq!(paths(&touching(&["README.md"])), ["all.md"]);
        assert_eq!(paths(&touching(&[])), ["all.md"], "an empty set of paths");
    }

    #[test]
    fn the_fallback_passes_every_filter() {
        for stage in Stage::ALL {
            for reviewer in Reviewer::ALL {
                let filter = Filter {
                    stage: Some(*stage),
                    reviewers: Some(vec![*reviewer]),
                    paths: Some(BTreeSet::new()),
                };
                let kept = select(vec![fallback("CLAUDE.md", String::new())], &filter, &tree());
                assert_eq!(kept.len(), 1, "{stage} {reviewer}");
            }
        }
    }

    #[test]
    fn a_scope_naming_a_directory_warns() {
        let documents = [
            document("a.md", "stages: [plan]\nscope: [src, docs/]\n"),
            document("b.md", "stages: [plan]\n"),
        ];
        let found = directory_scopes(&documents, &tree());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].code, "guidance.directory-scope");
        assert!(found[0].message.contains("a.md") && found[0].message.contains("`src/`"));
    }
}
