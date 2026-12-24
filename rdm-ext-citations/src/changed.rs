//! Which files two revisions differ in, and how.
//!
//! docs/tours.md#which-changes-it-shows names every kind of change. The files
//! of both revisions are listed and compared by path, kind and object id, so
//! only what changed is read.

use std::collections::{BTreeSet, HashMap, HashSet};

use rdm_kernel::source::{ListedKind, SourceRepo};

use crate::diff::cost;
use crate::error::Result;
use crate::scan::{Listed, Scan};
use crate::tour_json::{WholeChange, WholeFileJson};

/// A file with changed lines.
#[derive(Debug)]
pub(crate) struct ChangedFile<'s> {
    pub(crate) path: &'s str,
    pub(crate) symlink: bool,
    /// Whether the base has it.
    pub(crate) base: bool,
    /// Whether the head has it.
    pub(crate) head: bool,
    /// What finding its changed lines costs.
    pub(crate) cost: u64,
}

/// The files with changed lines and those that changed as a whole, each by
/// path. A path whose file became something else is two changes.
pub(crate) fn changed_files<'s, S: SourceRepo>(
    base: &'s Scan<'_, S>,
    head: &'s Scan<'_, S>,
) -> Result<(Vec<ChangedFile<'s>>, Vec<WholeFileJson>)> {
    let paths: BTreeSet<&String> = base.files().keys().chain(head.files().keys()).collect();
    let mut pairs: Vec<Pair<'_>> = Vec::new();
    for path in paths {
        let (was, is) = (base.files().get(path), head.files().get(path));
        match (was, is) {
            (Some(was), Some(is)) if was.kind == is.kind => {
                if !(was.id.is_some() && was.id == is.id) {
                    pairs.push(Pair {
                        path,
                        was: Some(was),
                        is: Some(is),
                    });
                }
            }
            _ => {
                pairs.extend(was.map(|was| Pair {
                    path,
                    was: Some(was),
                    is: None,
                }));
                pairs.extend(is.map(|is| Pair {
                    path,
                    was: None,
                    is: Some(is),
                }));
            }
        }
    }

    let mut whole = moved(base, &pairs)?;
    let gone: HashSet<String> = whole.iter().filter_map(|file| file.from.clone()).collect();
    let came: HashSet<String> = whole.iter().map(|file| file.path.clone()).collect();
    let mut files = Vec::new();
    for Pair { path, was, is } in pairs {
        if (is.is_none() && gone.contains(path)) || (was.is_none() && came.contains(path)) {
            continue;
        }
        let mut changed = |change| {
            whole.push(WholeFileJson {
                path: path.clone(),
                change,
                from: None,
                base: was.and_then(|file| file.id.clone()),
                head: is.and_then(|file| file.id.clone()),
            });
        };
        let known = [was, is].iter().flatten().all(|file| file.id.is_some());
        let kind = was.or(is).map(|file| file.kind);
        if kind == Some(ListedKind::Gitlink) {
            // Another repository's commit: there is nothing to compare.
            changed(if known {
                WholeChange::Submodule
            } else {
                WholeChange::Unknown
            });
            continue;
        }
        let read = |scan: &Scan<'_, S>, there: Option<&Listed>| {
            there.map(|_| scan.content(path)).transpose()
        };
        let old = read(base, was)?;
        let new = read(head, is)?;
        if matches!(old, Some(None)) || matches!(new, Some(None)) {
            changed(WholeChange::Unknown);
            continue;
        }
        let (old, new) = (old.flatten(), new.flatten());
        let sides = || [&old, &new].into_iter().flatten();
        if old == new {
            // The IDs that differ are those of files whose names read the same.
            if known {
                changed(WholeChange::Unknown);
            }
            continue;
        }
        if sides().any(|content| content.contains(&0)) {
            changed(WholeChange::Binary);
        } else if sides().all(Vec::is_empty) {
            changed(WholeChange::Empty);
        } else {
            files.push(ChangedFile {
                path,
                symlink: kind == Some(ListedKind::Symlink),
                base: old.is_some(),
                head: new.is_some(),
                cost: match (&old, &new) {
                    (Some(old), Some(new)) => cost(old, new),
                    _ => 0,
                },
            });
        }
    }
    whole.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((files, whole))
}

/// One path, with what is there on both sides, or on one.
struct Pair<'a> {
    path: &'a String,
    was: Option<&'a Listed>,
    is: Option<&'a Listed>,
}

/// The files that only moved: the content of the one removed is that of the
/// one added, and of no other of either, and there is some.
fn moved<S: SourceRepo>(base: &Scan<'_, S>, pairs: &[Pair<'_>]) -> Result<Vec<WholeFileJson>> {
    /// The paths with one content; `None` when there are several.
    type ByContent<'a> = HashMap<(bool, &'a str), Option<&'a String>>;
    let mut removed = ByContent::new();
    let mut added = ByContent::new();
    for Pair { path, was, is } in pairs {
        let (file, paths) = match (was, is) {
            (Some(was), None) => (was, &mut removed),
            (None, Some(is)) => (is, &mut added),
            _ => continue,
        };
        if let Some(id) = file
            .id
            .as_deref()
            .filter(|_| file.kind != ListedKind::Gitlink)
        {
            paths
                .entry((file.kind == ListedKind::Symlink, id))
                .and_modify(|path| *path = None)
                .or_insert(Some(path));
        }
    }
    let mut moved = Vec::new();
    for (content, from) in removed {
        let (Some(from), Some(Some(path))) = (from, added.get(&content)) else {
            continue;
        };
        if base
            .content(from)?
            .is_some_and(|content| !content.is_empty())
        {
            let id = Some(content.1.to_string());
            moved.push(WholeFileJson {
                path: (*path).clone(),
                change: WholeChange::Moved,
                from: Some(from.clone()),
                base: id.clone(),
                head: id,
            });
        }
    }
    Ok(moved)
}
