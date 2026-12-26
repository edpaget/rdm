//! What a sweep for violations looks at: each rule in each module its document
//! covers, ranked by how often the module changes and how large it is.
//!
//! [`plan`] makes the list from one revision and the commits before it. It has
//! no clock, no environment and no host, so one revision and one [`Query`]
//! always give the same list.

use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rdm_extkit::source::location;
use rdm_extkit::text::visible;
use rdm_kernel::source::{SourceHistory, SourceRepo};

use crate::document::{Anchor, GuidanceDocument, Kind, Stage};
use crate::error::{Error, NotSwept, RevisionRole};
use crate::json::{AnchorJson, LeftOutJson, LeftOutReason, RuleDocumentJson, UnitJson};
use crate::tree::Tree;

/// What a list of units is asked for with.
#[derive(Debug, Clone)]
pub(crate) struct Query {
    /// The IDs of the rules to look at; every rule with a scope when empty.
    pub(crate) rules: Vec<String>,
    /// How many directories of a path name its module; at least 1.
    pub(crate) depth: usize,
    /// How many days before the revision a commit counts.
    pub(crate) days: u32,
    /// How many units to give; all when `None`.
    pub(crate) top: Option<usize>,
}

/// The units of a revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sweep {
    /// The units, the most promising first, after the cut.
    pub(crate) units: Vec<UnitJson>,
    /// How many there were before it.
    pub(crate) total: usize,
    /// The rules looked at that have no unit, by document path and in the
    /// order of the document.
    pub(crate) left_out: Vec<LeftOutJson>,
}

/// The files a document covers in one module. Its rules share them.
struct Module<'a> {
    document: &'a GuidanceDocument,
    /// The rules to look for, each with its place in the document.
    rules: Rc<[(usize, &'a Anchor)]>,
    name: String,
    /// In path order.
    files: Vec<&'a str>,
}

/// The units of `documents`, which are those of `tree`, read from `source` at
/// the revision of `tree`.
///
/// # Errors
///
/// - [`Error::RuleNotFound`] and [`Error::RuleNotSwept`] for the first rule of
///   `query` that no document has or that is not to be looked for;
/// - [`Error::HistoryIncomplete`] when `source` lacks some of the commits;
/// - [`Error::Core`] when a file or the history cannot be read.
// docs/specs/review/sweep-units.md#which-files-and-modules
// A file is put into the one module that its path names, whatever the depth,
// so each rule has every file its document covers in exactly one unit.
pub(crate) fn plan(
    documents: &[GuidanceDocument],
    tree: &Tree,
    source: &impl SourceRepo,
    query: &Query,
) -> Result<Sweep, Error> {
    let mut modules: Vec<Module<'_>> = Vec::new();
    let mut left_out = Vec::new();
    for (document, rules) in rules_to_look_for(documents, &query.rules)? {
        let mut leave_out = |reason| {
            left_out.extend(rules.iter().map(|(_, rule)| LeftOutJson {
                rule: AnchorJson::from(*rule),
                document: RuleDocumentJson::from(document),
                reason,
            }));
        };
        if document.scope.is_none() && query.rules.is_empty() {
            leave_out(LeftOutReason::NoScope);
            continue;
        }
        let mut covered: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for path in tree.regular_files() {
            if document
                .scope
                .as_ref()
                .is_none_or(|scope| scope.covers(path))
            {
                covered
                    .entry(module_of(path, query.depth))
                    .or_default()
                    .push(path);
            }
        }
        if covered.is_empty() {
            leave_out(LeftOutReason::NoFile);
        }
        modules.extend(covered.into_iter().map(|(name, files)| Module {
            document,
            rules: Rc::clone(&rules),
            name,
            files,
        }));
    }
    let commits = commits(&modules, tree, source, query.days)?;
    let lines = lines(&modules, tree, source)?;
    let mut ranked: Vec<(u64, usize, usize, &Anchor)> = Vec::new();
    for (at, module) in modules.iter().enumerate() {
        let score = score(commits[at], lines[at]);
        let rules = module.rules.iter();
        ranked.extend(rules.map(|(place, rule)| (score, at, *place, *rule)));
    }
    // docs/specs/review/sweep-units.md#the-order
    // No two units agree in module, document and place, so the order does not
    // depend on the one they were found in.
    ranked.sort_by_key(|(score, at, place, _)| {
        let module = &modules[*at];
        (Reverse(*score), &module.name, &module.document.path, *place)
    });
    let total = ranked.len();
    let units = ranked
        .into_iter()
        .take(query.top.unwrap_or(total))
        .enumerate()
        .map(|(before, (score, at, _, rule))| UnitJson {
            rank: before + 1,
            rule: AnchorJson::from(rule),
            document: RuleDocumentJson::from(modules[at].document),
            module: modules[at].name.clone(),
            files: modules[at].files.iter().map(ToString::to_string).collect(),
            commits: commits[at],
            lines: lines[at],
            score,
        })
        .collect();
    Ok(Sweep {
        units,
        total,
        left_out,
    })
}

/// A document and the rules of it to look for, each with its place in it.
type Rules<'a> = (&'a GuidanceDocument, Rc<[(usize, &'a Anchor)]>);

/// The rules to look for in `documents`: those `named`, or all when none is.
///
/// # Errors
///
/// As [`plan`] for the first of `named` that cannot be looked for.
// docs/specs/review/sweep-units.md#which-rules
// A rule that is not looked for is passed over when none is named, and refused
// when it is, since the list would lack what was asked for.
fn rules_to_look_for<'a>(
    documents: &'a [GuidanceDocument],
    named: &[String],
) -> Result<Vec<Rules<'a>>, Error> {
    for name in named {
        let document = documents
            .iter()
            .find(|document| document.anchors.iter().any(|rule| rule.id == *name))
            .ok_or_else(|| Error::RuleNotFound { rule: name.clone() })?;
        if let Some(why) = not_swept(document) {
            return Err(Error::RuleNotSwept {
                rule: name.clone(),
                document: document.path.clone(),
                why,
            });
        }
    }
    let wanted = |rule: &Anchor| named.is_empty() || named.contains(&rule.id);
    Ok(documents
        .iter()
        .filter(|document| not_swept(document).is_none())
        .map(|document| {
            let rules = document.anchors.iter().enumerate();
            let rules: Rc<[_]> = rules.filter(|(_, rule)| wanted(rule)).collect();
            (document, rules)
        })
        .filter(|(_, rules)| !rules.is_empty())
        .collect())
}

/// Why no rule of `document` is looked for, if so.
fn not_swept(document: &GuidanceDocument) -> Option<NotSwept> {
    if document.kind == Kind::Premise {
        Some(NotSwept::Premise)
    } else if document.stages.contains(&Stage::Review) {
        None
    } else {
        Some(NotSwept::NotForReview)
    }
}

/// The module of the file at `path`: its first `depth` directories, or `.`,
/// which no directory is called, for a file in none.
fn module_of(path: &str, depth: usize) -> String {
    let directories: Vec<&str> = path
        .rsplit_once('/')
        .map(|(directory, _)| directory.split('/').take(depth).collect())
        .unwrap_or_default();
    if directories.is_empty() {
        ".".to_string()
    } else {
        directories.join("/")
    }
}

/// For each of `modules`, how many commits changed one of its files in the
/// `days` days before the revision of `tree`.
fn commits(
    modules: &[Module<'_>],
    tree: &Tree,
    source: &impl SourceRepo,
    days: u32,
) -> Result<Vec<u64>, Error> {
    let mut counts = vec![0; modules.len()];
    if modules.is_empty() {
        return Ok(counts);
    }
    let history = match source.history_at(tree.revision(), days)? {
        SourceHistory::Commits(commits) => commits,
        SourceHistory::Incomplete => {
            return Err(Error::HistoryIncomplete {
                revision: tree.revision().to_string(),
                days,
            });
        }
        // The files were listed at it, so it went missing since.
        SourceHistory::RevMissing => {
            return Err(Error::RevisionMissing {
                rev: tree.revision().to_string(),
                role: RevisionRole::At,
                location: location(source),
            });
        }
    };
    let mut holders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (at, module) in modules.iter().enumerate() {
        for path in &module.files {
            holders.entry(path).or_default().push(at);
        }
    }
    for commit in &history {
        let paths = commit.paths.iter();
        let touched: BTreeSet<usize> = paths
            .filter_map(|path| holders.get(path.as_str()))
            .flatten()
            .copied()
            .collect();
        for at in touched {
            counts[at] += 1;
        }
    }
    Ok(counts)
}

/// For each of `modules`, how many lines its files have. Each file is read
/// once, however many documents cover it, and only its count is kept.
fn lines(modules: &[Module<'_>], tree: &Tree, source: &impl SourceRepo) -> Result<Vec<u64>, Error> {
    let mut known: BTreeMap<&str, u64> = BTreeMap::new();
    let mut sums = Vec::with_capacity(modules.len());
    for module in modules {
        let mut sum = 0;
        for path in &module.files {
            let lines = match known.entry(path) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    let bytes = tree.content(source, path)?.ok_or_else(|| {
                        rdm_kernel::Error::Git(format!(
                            "`{}` is listed at {} and cannot be read there",
                            visible(path),
                            tree.revision()
                        ))
                    })?;
                    *entry.insert(line_count(&bytes))
                }
            };
            sum += lines;
        }
        sums.push(sum);
    }
    Ok(sums)
}

/// How many lines `bytes` have, an unfinished last one included; none for a
/// binary file.
// docs/specs/review/sweep-units.md#the-score
// What makes a file binary is git's own test: a NUL near its start.
fn line_count(bytes: &[u8]) -> u64 {
    const LOOKED_AT: usize = 8_000;
    if bytes.iter().take(LOOKED_AT).any(|byte| *byte == 0) {
        return 0;
    }
    let ended = bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
    ended + u64::from(bytes.last().is_some_and(|last| *last != b'\n'))
}

/// What a unit is ranked by.
fn score(commits: u64, lines: u64) -> u64 {
    commits.saturating_mul(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{fallback, parse};
    use crate::json::LeftOutReason;
    use rdm_kernel::source::{MemorySourceRepo, SourceListing, SourceObjectKind};

    const DAY: i64 = 24 * 60 * 60;
    /// When the revision a list is read at was committed.
    const TIP: i64 = 1_000 * DAY;

    /// The document at `docs/<name>.md` with these frontmatter lines and a
    /// rule for each ID.
    fn document(name: &str, frontmatter: &str, rules: &[&str]) -> GuidanceDocument {
        let rules: String = rules
            .iter()
            .map(|id| format!("### {id} — The rule {id}\n\nDo it.\n\n"))
            .collect();
        let text = format!("---\ntitle: {name}\n{frontmatter}\n---\n\n{rules}");
        parse(&format!("docs/{name}.md"), &text).unwrap().document
    }

    /// A practice for reviews that covers `scope`, with a rule for each ID.
    fn covering(name: &str, scope: &str, rules: &[&str]) -> GuidanceDocument {
        let frontmatter = format!("kind: practice\nstages: [review]\nscope: {scope}");
        document(name, &frontmatter, rules)
    }

    fn all() -> Query {
        Query {
            rules: Vec::new(),
            depth: 1,
            days: 180,
            top: None,
        }
    }

    fn naming(rules: &[&str]) -> Query {
        Query {
            rules: rules.iter().map(ToString::to_string).collect(),
            ..all()
        }
    }

    fn try_sweep(
        source: &MemorySourceRepo,
        documents: &[GuidanceDocument],
        query: &Query,
    ) -> Result<Sweep, Error> {
        let SourceListing::Files(files) = source.list_at("tip", "").unwrap() else {
            panic!("the root lists its files");
        };
        plan(documents, &Tree::new("tip", files), source, query)
    }

    fn sweep(source: &MemorySourceRepo, documents: &[GuidanceDocument], query: &Query) -> Sweep {
        try_sweep(source, documents, query).unwrap()
    }

    /// Each unit as `<rule> <module> <commits>x<lines>`.
    fn units(sweep: &Sweep) -> Vec<String> {
        sweep
            .units
            .iter()
            .map(|unit| {
                let UnitJson {
                    rule,
                    module,
                    commits,
                    lines,
                    ..
                } = unit;
                format!("{} {module} {commits}x{lines}", rule.id)
            })
            .collect()
    }

    /// One commit `tip`, to seed the files of.
    fn one_commit() -> MemorySourceRepo {
        MemorySourceRepo::new().with_commit("tip", &[], TIP)
    }

    /// `a/` and `b/` with a file of three lines each, both added at `root`,
    /// after which `b/` is changed twice more, `ago` days before `tip`.
    fn b_changed_twice_more(ago: i64) -> MemorySourceRepo {
        MemorySourceRepo::new()
            .with_commit("root", &[], TIP - 300 * DAY)
            .with_file("root", "a/file", "1\n2\n3\n")
            .with_file("root", "b/file", "1\n2\n3\n")
            .with_commit("one", &["root"], TIP - ago * DAY)
            .with_file("one", "b/file", "1\n2\n4\n")
            .with_commit("two", &["one"], TIP - ago * DAY)
            .with_file("two", "b/file", "1\n2\n5\n")
            .with_commit("tip", &["two"], TIP)
            .with_file("tip", "a/file", "1\n2\n6\n")
            .with_file("tip", "b/file", "1\n2\n6\n")
    }

    #[test]
    fn a_module_with_more_commits_in_the_window_ranks_above_one_of_equal_size() {
        let rule = [covering("rules", "[a/, b/]", &["R-1"])];
        let inside = sweep(&b_changed_twice_more(180), &rule, &all());
        assert_eq!(units(&inside), ["R-1 b 3x3", "R-1 a 1x3"]);
        let ranked: Vec<_> = inside.units.iter().map(|u| (u.rank, u.score)).collect();
        assert_eq!(ranked, [(1, 9), (2, 3)]);
        // The same commits before the window leave the order to the path.
        let before = sweep(&b_changed_twice_more(181), &rule, &all());
        assert_eq!(units(&before), ["R-1 a 1x3", "R-1 b 1x3"]);
        let longer = Query { days: 181, ..all() };
        let longer = sweep(&b_changed_twice_more(181), &rule, &longer);
        assert_eq!(units(&longer), ["R-1 b 3x3", "R-1 a 1x3"]);
    }

    #[test]
    fn a_unit_says_what_to_look_for_and_where() {
        let source = one_commit()
            .with_file("tip", "src/b.rs", "1\n")
            .with_file("tip", "src/a.rs", "1\n");
        let rules = covering("rules", "[src/]", &["R-1"]);
        let mut found = sweep(&source, &[rules], &all());
        let unit = found.units.pop().unwrap();
        assert_eq!(
            (unit.rule.id.as_str(), unit.rule.title.as_str()),
            ("R-1", "The rule R-1")
        );
        assert_eq!(unit.document.path, "docs/rules.md");
        assert_eq!(unit.document.title, "rules");
        assert_eq!(unit.document.kind, "practice");
        assert_eq!(unit.files, ["src/a.rs", "src/b.rs"]);
        assert!(found.units.is_empty() && found.left_out.is_empty());
    }

    #[test]
    fn lines_are_counted_as_an_editor_numbers_them_and_a_binary_file_has_none() {
        // git looks for a NUL in the first 8000 bytes.
        let nul_at = |at: usize| {
            let mut bytes = vec![b'\n'; at];
            bytes.extend([0, b'\n']);
            bytes
        };
        for (content, lines) in [
            (&b""[..], 0),
            (b"\n", 1),
            (b"one\ntwo\n", 2),
            (b"one\ntwo", 2),
            (b"\xff\xfe\n", 1),
            (b"one\n\0\ntwo\n", 0),
            (&nul_at(7_999), 0),
            (&nul_at(8_000), 8_001),
        ] {
            let source = one_commit().with_bytes("tip", "src/file", content);
            let found = sweep(&source, &[covering("rules", "[src/]", &["R-1"])], &all());
            assert_eq!(found.units[0].lines, lines, "{} bytes", content.len());
        }
    }

    #[test]
    fn a_commit_counts_once_for_a_unit_and_only_for_files_its_document_covers() {
        let source = MemorySourceRepo::new()
            .with_commit("root", &[], TIP - DAY)
            .with_file("root", "src/a.rs", "1\n")
            .with_file("root", "src/b.rs", "1\n2\n")
            .with_file("root", "src/notes.md", "1\n2\n3\n4\n")
            .with_file("root", "src/gone.rs", "1\n")
            .with_commit("notes", &["root"], TIP - DAY)
            .with_file("notes", "src/notes.md", "1\n2\n3\n5\n")
            .with_commit("tip", &["notes"], TIP)
            // No longer there, so no unit has it.
            .without_file("tip", "src/gone.rs");
        let rule = covering("rules", "['src/**/*.rs']", &["R-1"]);
        let found = sweep(&source, &[rule], &all());
        assert_eq!(units(&found), ["R-1 src 1x3"]);
        assert_eq!(found.units[0].files, ["src/a.rs", "src/b.rs"]);
    }

    #[test]
    fn a_symlink_and_a_submodule_are_in_no_unit() {
        let source = one_commit()
            .with_file("tip", "src/a.rs", "1\n")
            .with_symlink("tip", "src/link.rs", "a.rs")
            .with_symlink("tip", "links/a.rs", "../src/a.rs")
            .with_object_kind("tip", "vendor/lib", SourceObjectKind::Gitlink);
        let documents = [
            covering("a", "['**']", &["R-1"]),
            covering("b", "[links/, vendor/lib]", &["R-2"]),
        ];
        let found = sweep(&source, &documents, &all());
        assert_eq!(units(&found), ["R-1 src 1x1"]);
        assert_eq!(found.units[0].files, ["src/a.rs"]);
        assert_eq!(found.left_out[0].reason, LeftOutReason::NoFile);
    }

    #[test]
    fn a_module_is_the_first_directories_of_a_path_as_deep_as_asked() {
        let source = one_commit()
            .with_file("tip", "top", "1\n")
            .with_file("tip", "a/file", "1\n")
            .with_file("tip", "a/b/file", "1\n")
            .with_file("tip", "a/b/c/file", "1\n");
        let rule = [covering("rules", "['**']", &["R-1"])];
        for (depth, modules) in [
            (1, &["R-1 a 1x3", "R-1 . 1x1"][..]),
            (2, &["R-1 a/b 1x2", "R-1 . 1x1", "R-1 a 1x1"]),
            (
                usize::MAX,
                &["R-1 . 1x1", "R-1 a 1x1", "R-1 a/b 1x1", "R-1 a/b/c 1x1"],
            ),
        ] {
            let found = sweep(&source, &rule, &Query { depth, ..all() });
            assert_eq!(units(&found), modules, "{depth}");
        }
    }

    #[test]
    fn equal_scores_are_in_the_order_of_module_document_and_rule() {
        let source = one_commit()
            .with_file("tip", "Z/file", "1\n")
            .with_file("tip", "a/file", "1\n")
            .with_file("tip", "a-b/file", "1\n")
            .with_file("tip", "empty/file", "");
        let documents = [
            covering("b", "['*/file']", &["R-9", "R-1"]),
            covering("a", "[a/]", &["R-5"]),
        ];
        assert_eq!(
            units(&sweep(&source, &documents, &all())),
            [
                "R-9 Z 1x1",
                "R-1 Z 1x1",
                "R-5 a 1x1",
                "R-9 a 1x1",
                "R-1 a 1x1",
                "R-9 a-b 1x1",
                "R-1 a-b 1x1",
                // Listed all the same, so that no covered file is lost.
                "R-9 empty 1x0",
                "R-1 empty 1x0",
            ]
        );
    }

    #[test]
    fn top_cuts_after_the_ranking_and_the_total_is_from_before() {
        let source = one_commit()
            .with_file("tip", "a/file", "1\n")
            .with_file("tip", "b/file", "1\n2\n");
        let rule = [covering("rules", "['*/file']", &["R-1", "R-2"])];
        let top = |top| {
            let found = sweep(
                &source,
                &rule,
                &Query {
                    top: Some(top),
                    ..all()
                },
            );
            (units(&found), found.total)
        };
        assert_eq!(
            top(3),
            (
                ["R-1 b 1x2", "R-2 b 1x2", "R-1 a 1x1"]
                    .map(String::from)
                    .to_vec(),
                4
            )
        );
        assert_eq!(top(9).0.len(), 4);
    }

    #[test]
    fn a_score_too_large_to_hold_is_the_largest_one() {
        assert_eq!(score(3, 4), 12);
        assert_eq!(score(u64::MAX, 2), u64::MAX);
    }

    #[test]
    fn only_rules_to_look_for_in_a_review_make_units() {
        let source = one_commit().with_file("tip", "src/a.rs", "1\n");
        let documents = [
            document(
                "a",
                "kind: architecture\nstages: [plan, review]\nscope: [src/]",
                &["A-1"],
            ),
            document(
                "b",
                "kind: premise\nstages: [review]\nscope: [src/]",
                &["B-1"],
            ),
            document(
                "c",
                "kind: practice\nstages: [plan, implement]\nscope: [src/]",
                &["C-1"],
            ),
            document("d", "kind: practice\nstages: [implement]", &["D-1"]),
        ];
        let found = sweep(&source, &documents, &all());
        assert_eq!(units(&found), ["A-1 src 1x1"]);
        // Neither is a rule that was left out: they are none of a review.
        assert!(found.left_out.is_empty(), "{:?}", found.left_out);
        for (id, document) in [
            ("B-1", "docs/b.md"),
            ("C-1", "docs/c.md"),
            ("D-1", "docs/d.md"),
        ] {
            let refused = try_sweep(&source, &documents, &naming(&["A-1", id]));
            let Err(Error::RuleNotSwept {
                rule, document: of, ..
            }) = refused
            else {
                panic!("{id}: {refused:?}");
            };
            assert_eq!((rule.as_str(), of.as_str()), (id, document));
        }
    }

    #[test]
    fn a_rule_without_a_unit_is_named_with_the_reason() {
        let source = one_commit().with_file("tip", "src/a.rs", "1\n");
        let documents = [
            document("a", "kind: practice\nstages: [review]", &["A-1", "A-2"]),
            covering("b", "[gone/]", &["B-1"]),
            covering("c", "[src/]", &["C-1"]),
        ];
        let left_out = |query: &Query| -> Vec<(String, LeftOutReason)> {
            sweep(&source, &documents, query)
                .left_out
                .into_iter()
                .map(|left| {
                    (
                        format!("{} {}", left.rule.id, left.document.path),
                        left.reason,
                    )
                })
                .collect()
        };
        let no_file = ("B-1 docs/b.md".to_string(), LeftOutReason::NoFile);
        assert_eq!(
            left_out(&all()),
            [
                ("A-1 docs/a.md".to_string(), LeftOutReason::NoScope),
                ("A-2 docs/a.md".to_string(), LeftOutReason::NoScope),
                no_file.clone(),
            ]
        );
        assert_eq!(left_out(&naming(&["B-1", "C-1"])), [no_file]);
        assert_eq!(left_out(&naming(&["A-1"])), []);
    }

    #[test]
    fn a_named_rule_is_looked_for_once_and_in_every_file_without_a_scope() {
        let source = one_commit()
            .with_file("tip", "top", "1\n")
            .with_file("tip", "src/a.rs", "1\n");
        let documents = [
            document("a", "kind: practice\nstages: [review]", &["A-1", "A-2"]),
            covering("b", "[src/]", &["B-1"]),
        ];
        let named = sweep(&source, &documents, &naming(&["B-1", "A-2", "A-2", "B-1"]));
        assert_eq!(units(&named), ["A-2 . 1x1", "A-2 src 1x1", "B-1 src 1x1"]);
        for unknown in ["b-1", "B", "", "A-1,A-2"] {
            let refused = try_sweep(&source, &documents, &naming(&["B-1", unknown]));
            assert!(
                matches!(&refused, Err(Error::RuleNotFound { rule }) if rule == unknown),
                "{unknown}: {refused:?}"
            );
        }
    }

    #[test]
    fn the_file_that_stands_in_for_guidance_has_no_rules() {
        let source = one_commit().with_file("tip", "CLAUDE.md", "### R-1 — A rule\n");
        let documents = [fallback("CLAUDE.md", "### R-1 — A rule\n".to_string())];
        let found = sweep(&source, &documents, &all());
        assert_eq!(
            (found.units.len(), found.total, found.left_out.len()),
            (0, 0, 0)
        );
        let refused = try_sweep(&source, &documents, &naming(&["R-1"]));
        assert!(
            matches!(refused, Err(Error::RuleNotFound { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn a_history_cut_in_the_window_is_refused_and_not_asked_for_in_vain() {
        let cut = MemorySourceRepo::new()
            .with_commit("tip", &["not cloned"], TIP)
            .with_file("tip", "src/a.rs", "1\n");
        let refused = try_sweep(&cut, &[covering("rules", "[src/]", &["R-1"])], &all());
        let Err(Error::HistoryIncomplete { revision, days }) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!((revision.as_str(), days), ("tip", 180));
        // Without a unit there is nothing to count commits for.
        let none = sweep(&cut, &[covering("rules", "[gone/]", &["R-1"])], &all());
        assert_eq!(none.total, 0);
    }

    #[test]
    fn a_listed_file_that_cannot_be_read_is_an_error() {
        let listed = one_commit().with_file("tip", "src/a.rs", "1\n");
        let SourceListing::Files(mut files) = listed.list_at("tip", "").unwrap() else {
            panic!("the root lists its files");
        };
        let rules = [covering("rules", "[src/]", &["R-1"])];
        // Without an ID it is read by its name.
        files[0].id = None;
        let tree = Tree::new("tip", files);
        assert_eq!(
            units(&plan(&rules, &tree, &listed, &all()).unwrap()),
            ["R-1 src 1x1"]
        );
        let emptied = one_commit();
        let err = plan(&rules, &tree, &emptied, &all())
            .unwrap_err()
            .to_string();
        assert!(err.contains("src/a.rs") && err.contains("tip"), "{err}");
    }
}
