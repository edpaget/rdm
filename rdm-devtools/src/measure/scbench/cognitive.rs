//! Cognitive Complexity (Campbell 2018, SonarSource rule S3776) of the
//! Python a checkpoint's snapshot holds, per thousand source lines.
//!
//! SCBench computes no Cognitive Complexity, and its per-symbol figures
//! (cyclomatic complexity, branches, nesting depth) cannot be recombined
//! into the metric's nesting-weighted increments. SCBench keeps every
//! checkpoint's code under `<checkpoint>/snapshot/`
//! ([`super::outputs::SNAPSHOT_DIR`]), so the report scores it here, which
//! also applies to every earlier run that kept its snapshots. Each file is
//! parsed with tree-sitter's Python grammar, which tolerates the syntax an
//! agent writes (`match`, PEP 695) and reports a parse error rather than
//! guessing; a file with any error is counted as unparsed and scores
//! nothing.
//!
//! The rules, read for Python:
//!
//! | construct | increment |
//! | --- | --- |
//! | `if`, `for` / `async for`, `while`, `except`, `match`, a conditional expression (`a if c else b`) | +1, plus the current nesting |
//! | `elif`, and an `if`'s `else` | +1 (no nesting) |
//! | a run of one boolean operator (`a and b and c`) | +1 per run: `a and b or c` is 2 |
//! | a loop's or a `try`'s `else`, `finally`, `try`, `with`, `class`, comprehension clauses, recursion | none |
//!
//! Nesting rises by one inside the bodies of `if`/`elif`/`else`, the loops,
//! `except`, `match` and a conditional expression, and inside a function or
//! lambda nested in another function. A top-level function or a method
//! starts at nesting 0; module-level code counts too.
//!
//! Source lines are the lines that hold any token but a comment: blank and
//! comment-only lines are left out, docstring lines are kept. A snapshot's
//! files are split into application and test code by
//! [`super::outputs::is_test_file`].

use std::path::Path;

use tree_sitter::{Node, Parser};

use super::outputs::is_test_file;

/// One parsed file's score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileScore {
    /// Its Cognitive Complexity.
    pub cognitive: u64,
    /// Its source lines.
    pub sloc: u64,
}

/// A set of files' Cognitive Complexity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Density {
    /// Cognitive Complexity summed over the parsed files.
    pub cognitive: u64,
    /// Source lines summed over the parsed files.
    pub sloc: u64,
    /// Files parsed.
    pub files: u64,
    /// Files that are not UTF-8 or do not parse, left out of both sums.
    pub unparsed_files: u64,
}

impl Density {
    /// Cognitive Complexity per thousand source lines; `None` with no line.
    pub fn per_kloc(&self) -> Option<f64> {
        #[allow(clippy::cast_precision_loss)]
        (self.sloc > 0).then(|| self.cognitive as f64 * 1000.0 / self.sloc as f64)
    }

    fn add(&mut self, score: Option<FileScore>) {
        match score {
            Some(s) => {
                self.cognitive += s.cognitive;
                self.sloc += s.sloc;
                self.files += 1;
            }
            None => self.unparsed_files += 1,
        }
    }
}

/// A snapshot's Cognitive Complexity, split by [`is_test_file`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SnapshotScore {
    /// Application code.
    pub application: Density,
    /// Test code.
    pub tests: Density,
}

/// Whether a structure's child `field` is a header (scored at the
/// structure's own nesting) rather than a body.
fn is_header(field: Option<&str>) -> bool {
    matches!(field, Some("condition" | "left" | "right" | "subject"))
}

/// A boolean operator's `and` or `or` (its kind id).
fn operator(n: Node<'_>) -> Option<u16> {
    n.child_by_field_name("operator").map(|o| o.kind_id())
}

/// Node `n`'s own increment at `nesting`.
fn increment(n: Node<'_>, nesting: u64) -> u64 {
    let parent_kind = n.parent().map(|p| p.kind());
    match n.kind() {
        "if_statement"
        | "for_statement"
        | "while_statement"
        | "except_clause"
        | "match_statement"
        | "conditional_expression" => 1 + nesting,
        "elif_clause" => 1,
        "else_clause" if parent_kind == Some("if_statement") => 1,
        "boolean_operator" => {
            let same_run = n
                .parent()
                .is_some_and(|p| p.kind() == "boolean_operator" && operator(p) == operator(n));
            u64::from(!same_run)
        }
        _ => 0,
    }
}

/// The `(nesting, in_function)` node `n`'s children are scored at, given
/// its own; `field` is the child's field name.
fn child_context(
    n: Node<'_>,
    nesting: u64,
    in_function: bool,
    field: Option<&str>,
    child_kind: &str,
) -> (u64, bool) {
    let raised = (nesting + 1, in_function);
    let same = (nesting, in_function);
    match n.kind() {
        "if_statement" | "for_statement" | "while_statement" | "match_statement" => {
            if is_header(field) || matches!(child_kind, "elif_clause" | "else_clause") {
                same
            } else {
                raised
            }
        }
        "elif_clause" | "except_clause" => {
            if child_kind == "block" {
                raised
            } else {
                same
            }
        }
        "else_clause" => match n.parent().map(|p| p.kind()) {
            Some("if_statement" | "for_statement" | "while_statement") => raised,
            _ => same,
        },
        "conditional_expression" => raised,
        "function_definition" | "lambda" => {
            if in_function {
                raised
            } else {
                (0, true)
            }
        }
        _ => same,
    }
}

/// The Cognitive Complexity and source lines of `src`; `None` when it does
/// not parse.
pub fn score_source(src: &str) -> Option<FileScore> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(src, None)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut cognitive = 0u64;
    let mut rows = std::collections::BTreeSet::new();
    // An explicit stack: agent code can nest deeper than the call stack.
    let mut stack = vec![(root, 0u64, false)];
    while let Some((n, nesting, in_function)) = stack.pop() {
        cognitive += increment(n, nesting);
        // A string's every line holds its text, escape sequences or not.
        let spans = n.kind() == "string" || (n.child_count() == 0 && n.kind() != "comment");
        if spans && n.start_byte() < n.end_byte() {
            rows.extend(n.start_position().row..=n.end_position().row);
        }
        let mut cursor = n.walk();
        if cursor.goto_first_child() {
            loop {
                let child = cursor.node();
                let (cn, cf) =
                    child_context(n, nesting, in_function, cursor.field_name(), child.kind());
                stack.push((child, cn, cf));
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
    }
    Some(FileScore {
        cognitive,
        sloc: rows.len() as u64,
    })
}

/// Directories a snapshot walk skips: hidden ones and installed packages.
fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "__pycache__" | "venv" | "site-packages")
}

/// Every `*.py` file under `dir`, as `(relative path with '/', path)`, in
/// sorted order.
fn python_files(dir: &Path) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let mut out = Vec::new();
    let mut pending = vec![(String::new(), dir.to_path_buf())];
    while let Some((rel, path)) = pending.pop() {
        let entries = std::fs::read_dir(&path)
            .map_err(|e| format!("cannot read the snapshot directory {}: {e}", path.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                format!("cannot read the snapshot directory {}: {e}", path.display())
            })?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let kind = entry
                .file_type()
                .map_err(|e| format!("cannot read {}: {e}", entry.path().display()))?;
            if kind.is_dir() {
                if !skipped_dir(&name) {
                    pending.push((child_rel, entry.path()));
                }
            } else if kind.is_file() && name.ends_with(".py") {
                out.push((child_rel, entry.path()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Scores every Python file of the snapshot at `dir`; `Ok(None)` when there
/// is no such directory. A file that is not UTF-8 or does not parse is
/// counted in `unparsed_files`.
///
/// # Errors
///
/// When a directory or a file cannot be read, naming it.
pub fn score_snapshot(dir: &Path) -> Result<Option<SnapshotScore>, String> {
    if !dir.is_dir() {
        return Ok(None);
    }
    let mut score = SnapshotScore::default();
    for (rel, path) in python_files(dir)? {
        let bytes =
            std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let file = std::str::from_utf8(&bytes).ok().and_then(score_source);
        if is_test_file(&rel) {
            score.tests.add(file);
        } else {
            score.application.add(file);
        }
    }
    Ok(Some(score))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cognitive(src: &str) -> u64 {
        score_source(src).expect("parses").cognitive
    }

    const HAND_COMPUTED: &str = "\
def f(xs, flag):
    total = 0
    for x in xs:              # +1
        if x > 0 and flag:    # +2 (nesting 1), +1 (and)
            total += x
        elif x < 0:           # +1
            total -= x
        else:                 # +1
            pass
    return total if flag else 0   # +1
";

    #[test]
    fn scores_the_hand_computed_function() {
        assert_eq!(cognitive(HAND_COMPUTED), 7);
        // A method starts at nesting 0 like a top-level function.
        let method = format!(
            "class C:\n{}",
            HAND_COMPUTED
                .lines()
                .map(|l| format!("    {l}\n"))
                .collect::<String>()
        );
        assert_eq!(cognitive(&method), 7);
    }

    #[test]
    fn nested_functions_and_lambdas_raise_nesting() {
        let nested = "\
def outer(x):
    def inner():
        while x:
            x -= 1
    try:
        inner()
    except ValueError:
        pass
";
        assert_eq!(cognitive(nested), 3);
        let lambda = "\
def f(xs):
    return sorted(xs, key=lambda x: x if x else 0)
";
        assert_eq!(cognitive(lambda), 2);
        let deep = "\
def f(a, b):
    if a:
        while b:
            if a:
                b -= 1
";
        // 1 + 2 + 3.
        assert_eq!(cognitive(deep), 6);
    }

    #[test]
    fn boolean_sequences_count_once_per_operator_run() {
        assert_eq!(cognitive("x = a and b and c\n"), 1);
        assert_eq!(cognitive("y = a and b or c\n"), 2);
        assert_eq!(cognitive("z = a or b or c or d\n"), 1);
    }

    #[test]
    fn comprehensions_and_try_add_nothing() {
        let src = "\
def f(xs, p):
    try:
        ys = [x for x in xs if x]
        zs = {x: 1 for x in ys for _ in xs}
    finally:
        pass
    with open(p) as h:
        h.read()
    class Local:
        pass
    return ys, zs
";
        assert_eq!(cognitive(src), 0);
        // A loop's and a try's else add nothing; a match counts once.
        let elses = "\
def g(xs, v):
    for x in xs:
        pass
    else:
        pass
    try:
        pass
    except OSError:
        pass
    else:
        pass
    match v:
        case 1:
            pass
        case _:
            pass
";
        // for 1, except 1, match 1.
        assert_eq!(cognitive(elses), 3);
    }

    #[test]
    fn sloc_skips_blank_and_comment_lines() {
        let src = "\
# a comment line

def f():
    \"\"\"A docstring
    over two lines.\"\"\"

    # another comment
    return 1  # trailing comment
";
        assert_eq!(
            score_source(src),
            Some(FileScore {
                cognitive: 0,
                sloc: 4
            })
        );
        assert_eq!(
            score_source(""),
            Some(FileScore {
                cognitive: 0,
                sloc: 0
            })
        );
    }

    #[test]
    fn a_syntax_error_is_unparsed_not_fatal() {
        assert_eq!(score_source("def f(:\n    return\n"), None);
        let tmp = tempfile::tempdir().expect("tempdir");
        let snap = tmp.path().join("snapshot");
        std::fs::create_dir_all(snap.join("tests")).expect("mkdir");
        std::fs::create_dir_all(snap.join(".venv/lib")).expect("mkdir");
        std::fs::create_dir_all(snap.join("__pycache__")).expect("mkdir");
        std::fs::write(snap.join("app.py"), HAND_COMPUTED).expect("write");
        std::fs::write(snap.join("broken.py"), "def f(:\n").expect("write");
        std::fs::write(snap.join("latin1.py"), [0x78, 0x3d, 0xe9, 0x0a]).expect("write");
        std::fs::write(snap.join("notes.txt"), "if if if").expect("write");
        std::fs::write(snap.join("tests/test_app.py"), "assert a and b\n").expect("write");
        std::fs::write(snap.join(".venv/lib/dep.py"), "if x:\n    pass\n").expect("write");
        std::fs::write(snap.join("__pycache__/app.py"), "if x:\n    pass\n").expect("write");
        let score = score_snapshot(&snap).expect("scored").expect("a snapshot");
        assert_eq!(
            score.application,
            Density {
                cognitive: 7,
                sloc: 10,
                files: 1,
                unparsed_files: 2
            }
        );
        assert_eq!(
            score.tests,
            Density {
                cognitive: 1,
                sloc: 1,
                files: 1,
                unparsed_files: 0
            }
        );
        assert_eq!(score_snapshot(&tmp.path().join("missing")), Ok(None));
    }

    #[test]
    fn density_is_per_thousand_source_lines() {
        let d = Density {
            cognitive: 7,
            sloc: 14,
            files: 1,
            unparsed_files: 0,
        };
        assert_eq!(d.per_kloc(), Some(500.0));
        assert_eq!(Density::default().per_kloc(), None);
    }
}
