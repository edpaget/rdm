//! What a sweep for violations looks at: each rule in each module its document
//! covers, ranked by how often the module changes and how large it is.
//!
//! [`plan`] makes the list from one revision and the commits before it. It has
//! no clock, no environment and no host, so one revision and one [`Query`]
//! always give the same list.

use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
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
    /// How many lines a unit may have, unless it is one file; no limit when
    /// `None`.
    pub(crate) max_lines: Option<u64>,
    /// Whether `top` takes units of different modules and rules, and not the
    /// first.
    pub(crate) spread: bool,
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

/// The files of a module that one agent is to read. Each rule of the module
/// makes a unit of it.
struct Part<'m, 'a> {
    module: &'m Module<'a>,
    /// Which part of the module it is, from 1.
    number: usize,
    /// How many parts the module has.
    of: usize,
    files: Vec<&'a str>,
    commits: u64,
    lines: u64,
}

/// A rule in a part of a module, in the order of the whole list.
struct Ranked<'p, 'm, 'a> {
    rank: usize,
    score: u64,
    part: &'p Part<'m, 'a>,
    rule: &'a Anchor,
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
// and into one part of it, so each rule has every file its document covers in
// exactly one unit.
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
    let parts: Vec<Part<'_, '_>> = modules
        .iter()
        .flat_map(|module| parts(module, &commits, &lines, query.max_lines))
        .collect();
    let mut found: Vec<(u64, &Part<'_, '_>, usize, &Anchor)> = Vec::new();
    for part in &parts {
        let score = score(part.commits, part.lines);
        let rules = part.module.rules.iter();
        found.extend(rules.map(|(place, rule)| (score, part, *place, *rule)));
    }
    // docs/specs/review/sweep-units.md#the-order
    // No two units agree in module, document, part and place, so the order
    // does not depend on the one they were found in.
    found.sort_by_key(|(score, part, place, _)| {
        let module = part.module;
        let document = &module.document.path;
        (Reverse(*score), &module.name, document, part.number, *place)
    });
    let total = found.len();
    let ranked = found
        .into_iter()
        .enumerate()
        .map(|(before, (score, part, _, rule))| Ranked {
            rank: before + 1,
            score,
            part,
            rule,
        });
    let units = match query.top {
        Some(top) if query.spread && top < total => spread(ranked.collect(), top),
        top => ranked.take(top.unwrap_or(total)).collect(),
    };
    let units = units
        .into_iter()
        .map(|unit| UnitJson {
            rank: unit.rank,
            rule: AnchorJson::from(unit.rule),
            document: RuleDocumentJson::from(unit.part.module.document),
            module: unit.part.module.name.clone(),
            part: unit.part.number,
            parts: unit.part.of,
            files: unit.part.files.iter().map(ToString::to_string).collect(),
            commits: unit.part.commits,
            lines: unit.part.lines,
            score: unit.score,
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

/// The parts of `module`, none with more than `max_lines` lines but for a
/// single file; the module as it is when there is no such limit.
// docs/specs/review/sweep-units.md#parts-of-a-module
// The files are sorted by their own score before they are cut, so the first
// part has what changes most, and each part is read in that order.
fn parts<'m, 'a>(
    module: &'m Module<'a>,
    commits: &BTreeMap<&str, Vec<usize>>,
    lines: &BTreeMap<&str, u64>,
    max_lines: Option<u64>,
) -> Vec<Part<'m, 'a>> {
    /// How many files a part has at most, so that the list of many small or
    /// binary ones has an end too. The workflow script `rdm-wf-standards-sweep`
    /// refuses a unit with more, by the same limit.
    const MAX_FILES: usize = 100;
    let commits_of = |path: &str| commits.get(path).map(Vec::as_slice).unwrap_or_default();
    let lines_of = |path: &str| lines.get(path).copied().unwrap_or_default();
    let cut = match max_lines {
        None => vec![module.files.clone()],
        Some(max_lines) => {
            let mut files = module.files.clone();
            files.sort_by_key(|path| {
                let own = score(commits_of(path).len() as u64, lines_of(path));
                (Reverse(own), *path)
            });
            let mut cut: Vec<Vec<&str>> = Vec::new();
            let mut held = 0;
            for path in files {
                let with_it = lines_of(path).saturating_add(held);
                match cut.last_mut() {
                    Some(part) if with_it <= max_lines && part.len() < MAX_FILES => {
                        part.push(path);
                        held = with_it;
                    }
                    _ => {
                        cut.push(vec![path]);
                        held = lines_of(path);
                    }
                }
            }
            cut
        }
    };
    let of = cut.len();
    let part = |(before, files): (usize, Vec<&'a str>)| {
        let touched = files.iter().flat_map(|path| commits_of(path));
        Part {
            module,
            number: before + 1,
            of,
            commits: touched.collect::<BTreeSet<_>>().len() as u64,
            lines: files.iter().map(|path| lines_of(path)).sum(),
            files,
        }
    };
    cut.into_iter().enumerate().map(part).collect()
}

/// `top` of `ranked`, of as many modules and rules as there are, by rank.
// docs/specs/review/sweep-units.md#spreading-the-units
// Round after round over the modules, in the order of their best unit. The
// first unit of each rule is all that a pick can be, so the rest is not
// compared.
fn spread<'p, 'm, 'a>(ranked: Vec<Ranked<'p, 'm, 'a>>, top: usize) -> Vec<Ranked<'p, 'm, 'a>> {
    type Waiting<'p, 'm, 'a> = BTreeMap<&'a str, VecDeque<Ranked<'p, 'm, 'a>>>;
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let mut modules: Vec<Waiting<'p, 'm, 'a>> = Vec::new();
    for unit in ranked {
        let place = *places
            .entry(unit.part.module.name.as_str())
            .or_insert_with(|| {
                modules.push(BTreeMap::new());
                modules.len() - 1
            });
        let rule = modules[place].entry(unit.rule.id.as_str());
        rule.or_default().push_back(unit);
    }
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    let mut picked = Vec::new();
    while picked.len() < top && !modules.is_empty() {
        for module in &mut modules {
            if picked.len() == top {
                break;
            }
            let next = module
                .iter()
                .filter_map(|(rule, units)| {
                    let times = taken.get(rule).copied().unwrap_or_default();
                    units.front().map(|unit| (times, unit.rank, *rule))
                })
                .min();
            if let Some((_, _, rule)) = next {
                picked.extend(module.get_mut(rule).and_then(VecDeque::pop_front));
                *taken.entry(rule).or_default() += 1;
            }
        }
        modules.retain(|module| module.values().any(|units| !units.is_empty()));
    }
    picked.sort_by_key(|unit| unit.rank);
    picked
}

/// For each file of `modules`, which commits of the `days` days before the
/// revision of `tree` changed it, each by its place in the history. A file
/// that none changed is not in it.
fn commits<'a>(
    modules: &[Module<'a>],
    tree: &Tree,
    source: &impl SourceRepo,
    days: u32,
) -> Result<BTreeMap<&'a str, Vec<usize>>, Error> {
    if modules.is_empty() {
        return Ok(BTreeMap::new());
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
    let files = modules.iter().flat_map(|module| &module.files);
    let mut changed: BTreeMap<&str, Vec<usize>> = files.map(|path| (*path, Vec::new())).collect();
    for (at, commit) in history.iter().enumerate() {
        for path in &commit.paths {
            if let Some(commits) = changed.get_mut(path.as_str())
                && commits.last() != Some(&at)
            {
                commits.push(at);
            }
        }
    }
    changed.retain(|_, commits| !commits.is_empty());
    Ok(changed)
}

/// How many lines each file of `modules` has. Each file is read once, however
/// many documents cover it, and only its count is kept.
fn lines<'a>(
    modules: &[Module<'a>],
    tree: &Tree,
    source: &impl SourceRepo,
) -> Result<BTreeMap<&'a str, u64>, Error> {
    let mut known: BTreeMap<&str, u64> = BTreeMap::new();
    for path in modules.iter().flat_map(|module| &module.files) {
        if let Entry::Vacant(entry) = known.entry(path) {
            let bytes = tree.content(source, path)?.ok_or_else(|| {
                rdm_kernel::Error::Git(format!(
                    "`{}` is listed at {} and cannot be read there",
                    visible(path),
                    tree.revision()
                ))
            })?;
            entry.insert(line_count(&bytes));
        }
    }
    Ok(known)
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
            max_lines: None,
            spread: false,
        }
    }

    /// Cut into parts of at most `lines` lines.
    fn cut(lines: u64) -> Query {
        Query {
            max_lines: Some(lines),
            ..all()
        }
    }

    /// The first `top` units, spread.
    fn spread_over(top: usize) -> Query {
        Query {
            top: Some(top),
            spread: true,
            ..all()
        }
    }

    /// The parts of the rule `id`, each as `<part>/<parts> <lines> <files>`.
    fn parts_of(sweep: &Sweep, id: &str) -> Vec<String> {
        let units = sweep.units.iter().filter(|unit| unit.rule.id == id);
        units
            .map(|unit| {
                let files = unit.files.join(" ");
                format!("{}/{} {} {files}", unit.part, unit.parts, unit.lines)
            })
            .collect()
    }

    /// The rank, the rule and the module of each unit.
    fn picked(sweep: &Sweep) -> Vec<(usize, String)> {
        let units = sweep.units.iter();
        units
            .map(|unit| (unit.rank, format!("{} {}", unit.rule.id, unit.module)))
            .collect()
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
    fn parts_keep_to_the_lines_asked_for_and_a_longer_file_is_alone() {
        let mut source = one_commit();
        for (name, lines) in [("a", 2), ("b", 9), ("c", 4), ("d", 3), ("e", 0), ("f", 5)] {
            source = source.with_file("tip", &format!("src/{name}"), &"x\n".repeat(lines));
        }
        let rule = [covering("rules", "[src/]", &["R-1", "R-2"])];
        let found = sweep(&source, &rule, &cut(6));
        for rule in ["R-1", "R-2"] {
            assert_eq!(
                parts_of(&found, rule),
                [
                    "1/4 9 src/b",
                    "2/4 5 src/f",
                    "4/4 5 src/d src/a src/e",
                    "3/4 4 src/c"
                ]
            );
        }
        assert_eq!((found.total, found.units.len()), (8, 8));
        // A file without lines is not put to one that is over the limit.
        let long = one_commit()
            .with_file("tip", "src/a", "1\n2\n")
            .with_file("tip", "src/b", "");
        assert_eq!(
            parts_of(&sweep(&long, &rule, &cut(1)), "R-1"),
            ["1/2 2 src/a", "2/2 0 src/b"]
        );
        // One that fits as a whole is not cut, and reads as with no limit.
        assert_eq!(
            parts_of(&sweep(&source, &rule, &cut(23)), "R-1"),
            ["1/1 23 src/b src/f src/c src/d src/a src/e"]
        );
        assert_eq!(
            parts_of(&sweep(&source, &rule, &all()), "R-1"),
            ["1/1 23 src/a src/b src/c src/d src/e src/f"]
        );
    }

    #[test]
    fn a_part_has_at_most_a_hundred_files() {
        let names: Vec<String> = (0..250).map(|at| format!("src/{at:03}")).collect();
        let empty = |source: MemorySourceRepo, name: &String| source.with_file("tip", name, "");
        let source = names.iter().fold(one_commit(), empty);
        let rule = [covering("rules", "[src/]", &["R-1"])];
        let found = sweep(&source, &rule, &cut(1));
        let sizes: Vec<_> = found.units.iter().map(|unit| unit.files.len()).collect();
        assert_eq!(sizes, [100, 100, 50]);
        let files: Vec<_> = found.units.iter().flat_map(|unit| &unit.files).collect();
        assert_eq!(files, names.iter().collect::<Vec<_>>());
        assert_eq!(sweep(&source, &rule, &all()).units[0].files.len(), 250);
    }

    #[test]
    fn a_part_has_its_own_commits_and_starts_with_what_changes_most() {
        let source = MemorySourceRepo::new()
            .with_commit("root", &[], TIP - DAY)
            .with_file("root", "src/long", "1\n2\n3\n4\n5\n")
            .with_file("root", "src/often", "1\n2\n")
            .with_file("root", "src/small", "1\n")
            .with_commit("one", &["root"], TIP - DAY)
            .with_file("one", "src/often", "1\n3\n")
            .with_file("one", "src/small", "2\n")
            .with_commit("tip", &["one"], TIP)
            .with_file("tip", "src/often", "1\n4\n");
        let rule = [covering("rules", "[src/]", &["R-1"])];
        let found = sweep(&source, &rule, &cut(5));
        // often 3x2, long 1x5, small 2x1. `often` cannot take `long`.
        assert_eq!(units(&found), ["R-1 src 3x2", "R-1 src 1x5", "R-1 src 2x1"]);
        assert_eq!(
            parts_of(&found, "R-1"),
            ["1/3 2 src/often", "2/3 5 src/long", "3/3 1 src/small"]
        );
        // `small` changed only in commits that changed `often` too.
        let two = sweep(&source, &rule, &cut(7));
        assert_eq!(units(&two), ["R-1 src 3x7", "R-1 src 2x1"]);
        let whole = sweep(&source, &rule, &cut(8));
        assert_eq!(units(&whole), ["R-1 src 3x8"]);
        assert_eq!(units(&whole), units(&sweep(&source, &rule, &all())));
    }

    /// `a/`, `b/` and `c/` with a file of nine, six and three lines.
    fn three_modules() -> MemorySourceRepo {
        [("a", 9), ("b", 6), ("c", 3)]
            .into_iter()
            .fold(one_commit(), |source, (name, lines)| {
                let file = |at| format!("{name}/{at}");
                (0..3).fold(source, |source, at| {
                    source.with_file("tip", &file(at), &"x\n".repeat(lines / 3))
                })
            })
    }

    #[test]
    fn spread_takes_other_modules_and_other_rules_while_there_are_any() {
        let source = three_modules();
        let rules = [covering("rules", "['*/*']", &["R-1", "R-2", "R-3"])];
        let spread = |top| {
            let found = sweep(&source, &rules, &spread_over(top));
            assert_eq!(found.total, 9);
            picked(&found)
        };
        let unit = |rank, name: &str| (rank, name.to_string());
        // The plain cut has three rules of the one module `a`.
        let first = [unit(1, "R-1 a"), unit(5, "R-2 b"), unit(9, "R-3 c")];
        assert_eq!(spread(3), first);
        // The second round starts with the best module again, and with the
        // better one of two rules that were taken once.
        assert_eq!(spread(4), {
            let [a, b, c] = first;
            [a, unit(2, "R-2 a"), b, c]
        });
        let whole = picked(&sweep(&source, &rules, &all()));
        assert_eq!(spread(9), whole);
        assert_eq!(spread(90), whole);
        let uncut = Query {
            top: None,
            ..spread_over(1)
        };
        assert_eq!(picked(&sweep(&source, &rules, &uncut)), whole);
    }

    #[test]
    fn spread_gives_as_many_as_asked_for_with_one_rule_and_with_one_module() {
        let source = three_modules();
        let ranks = |scope: &str, rules: &[&str], top| {
            let query = Query {
                max_lines: Some(3),
                ..spread_over(top)
            };
            let documents = [covering("rules", scope, rules)];
            picked(&sweep(&source, &documents, &query))
        };
        let unit = |rank, name: &str| (rank, name.to_string());
        // `a` and `b` have three parts each, and `c` one with the score of a
        // part of `a`.
        assert_eq!(
            ranks("['*/*']", &["R-1"], 4),
            [
                unit(1, "R-1 a"),
                unit(2, "R-1 a"),
                unit(4, "R-1 c"),
                unit(5, "R-1 b"),
            ]
        );
        assert_eq!(
            ranks("[a/]", &["R-1", "R-2"], 3),
            [unit(1, "R-1 a"), unit(2, "R-2 a"), unit(3, "R-1 a")]
        );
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
