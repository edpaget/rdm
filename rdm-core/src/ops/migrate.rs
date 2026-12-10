//! `rdm migrate links`: respell a whole plan repo's bare references as
//! `rdm:` links.
//!
//! The reference fields are the top-level frontmatter keys that name a plan
//! item and whose reader already accepts the `rdm:` spelling: a roadmap's
//! `phases` and `dependencies` (active and archived roadmaps), a plan's
//! `implements` and `supersedes`, and a review's `implements`.
//!
//! The migration is surgical. Each bare entry is respelled where it is
//! written in the file, and nothing else is: key order, the quoting of
//! other values, comments, keys rdm does not know, line endings and the
//! body all stay byte for byte as they were. The new spelling is the one
//! rdm writes those fields in, so an entry no link can spell, and an entry
//! already written as an `rdm:` link, are left alone — which is also why a
//! second run finds nothing to do.

use std::ops::Range;

use semver::Version;

use crate::document::Document;
use crate::error::Result;
use crate::frontmatter::{ReferenceScalar, ReferenceStyle};
use crate::model::{Plan, Review, ReviewTarget, Roadmap};
use crate::store::{DirEntryKind, RelPath, Store};

/// The kind of document a [`MigratedDocument`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigratedKind {
    /// A roadmap, active or archived.
    Roadmap,
    /// An implementation plan.
    Plan,
    /// A review.
    Review,
}

impl MigratedKind {
    /// The kind's lowercase name: `roadmap`, `plan` or `review`.
    pub fn as_str(self) -> &'static str {
        match self {
            MigratedKind::Roadmap => "roadmap",
            MigratedKind::Plan => "plan",
            MigratedKind::Review => "review",
        }
    }
}

/// One document a link migration respells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedDocument {
    /// The document's path in the plan repo.
    pub path: RelPath,
    /// The project the document belongs to.
    pub project: String,
    /// What kind of document it is.
    pub kind: MigratedKind,
    /// The roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference fields respelled in it, in the order they are written.
    pub fields: Vec<&'static str>,
}

/// What a link migration changes: the documents it respells and the
/// `min_rdm_version` it raises `rdm.toml` to.
#[derive(Debug, Clone)]
pub struct LinkMigration {
    /// Every document respelled, projects in name order and, within a
    /// project, roadmaps, archived roadmaps, plans and reviews, each in
    /// name order.
    pub documents: Vec<MigratedDocument>,
    /// The `min_rdm_version` `rdm.toml` is raised to, when it is raised: a
    /// roadmap is respelled and the declared value is lower than the first
    /// release that reads link-spelled roadmaps.
    pub min_rdm_version: Option<Version>,
    /// The new text of each of `documents`, in the same order.
    texts: Vec<String>,
    /// The new text of `rdm.toml`, when it is raised.
    config: Option<String>,
}

impl LinkMigration {
    /// Whether the migration changes nothing.
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty() && self.config.is_none()
    }
}

/// Works out what [`migrate_links`] would change in the plan repo behind
/// `store`, writing nothing.
///
/// # Errors
///
/// Returns [`Error::Io`](crate::error::Error::Io) if a document cannot be
/// read, [`Error::FrontmatterMissing`](crate::error::Error::FrontmatterMissing)
/// or [`Error::FrontmatterParse`](crate::error::Error::FrontmatterParse) if a
/// roadmap, plan or review does not parse, and — only when a roadmap would
/// be respelled —
/// [`Error::LinksFloorConfigParse`](crate::error::Error::LinksFloorConfigParse)
/// if `rdm.toml` is not valid TOML or
/// [`Error::InvalidConfigValue`](crate::error::Error::InvalidConfigValue) if
/// its `min_rdm_version` is malformed.
pub fn plan_link_migration(store: &impl Store) -> Result<LinkMigration> {
    let mut documents = Vec::new();
    let mut texts = Vec::new();
    for project in crate::ops::project::list_projects(store)? {
        let mut found = Vec::new();
        for slug in dirs(store, &crate::paths::roadmaps_dir(&project))? {
            let path = crate::paths::roadmap_path(&project, &slug);
            if store.exists(&path) {
                found.push((path, MigratedKind::Roadmap, slug));
            }
        }
        for slug in dirs(store, &crate::paths::archived_roadmaps_dir(&project))? {
            let path = crate::paths::archived_roadmap_path(&project, &slug);
            if store.exists(&path) {
                found.push((path, MigratedKind::Roadmap, slug));
            }
        }
        for slug in markdown_files(store, &crate::paths::plans_dir(&project))? {
            found.push((
                crate::paths::plan_path(&project, &slug),
                MigratedKind::Plan,
                slug,
            ));
        }
        for id in markdown_files(store, &crate::paths::reviews_dir(&project))? {
            found.push((
                crate::paths::review_path(&project, &id),
                MigratedKind::Review,
                id,
            ));
        }
        for (path, kind, id) in found {
            let content = store.read(&path)?;
            if let Some((text, fields)) = respelled(&path, kind, &content)? {
                documents.push(MigratedDocument {
                    path,
                    project: project.clone(),
                    kind,
                    id,
                    fields,
                });
                texts.push(text);
            }
        }
    }
    let roadmap_respelled = documents
        .iter()
        .any(|doc| doc.kind == MigratedKind::Roadmap);
    let config = if roadmap_respelled {
        crate::io::links_floor_raise(store)?
    } else {
        None
    };
    Ok(LinkMigration {
        documents,
        min_rdm_version: config
            .as_ref()
            .map(|_| crate::config::links_min_rdm_version()),
        texts,
        config,
    })
}

/// Respells every bare reference in the plan repo behind `store` as an
/// `rdm:` link, staging each changed document — and `rdm.toml`, when a
/// roadmap is respelled and its `min_rdm_version` must rise — through
/// `store`, and returns what it changed.
///
/// Only the reference entries change; see the [module docs](self). A repo
/// with nothing to respell stages nothing.
///
/// # Errors
///
/// Returns every error [`plan_link_migration`] does, before anything is
/// staged, and [`Error::Io`](crate::error::Error::Io) if staging a write
/// fails.
pub fn migrate_links(store: &mut impl Store) -> Result<LinkMigration> {
    let migration = plan_link_migration(store)?;
    if let Some(config) = &migration.config {
        store.write(&crate::paths::config_path(), config.clone())?;
    }
    for (doc, text) in migration.documents.iter().zip(&migration.texts) {
        store.write(&doc.path, text.clone())?;
    }
    Ok(migration)
}

/// The names of the subdirectories of `dir`, sorted; none when it does not
/// exist.
fn dirs(store: &impl Store, dir: &RelPath) -> Result<Vec<String>> {
    entries(store, dir, DirEntryKind::Dir)
}

/// The stems of the `.md` files in `dir`, sorted; none when it does not
/// exist.
fn markdown_files(store: &impl Store, dir: &RelPath) -> Result<Vec<String>> {
    Ok(entries(store, dir, DirEntryKind::File)?
        .into_iter()
        .filter_map(|name| name.strip_suffix(".md").map(str::to_string))
        .collect())
}

fn entries(store: &impl Store, dir: &RelPath, kind: DirEntryKind) -> Result<Vec<String>> {
    let mut names: Vec<String> = store
        .list(dir)?
        .into_iter()
        .filter(|entry| entry.kind == kind)
        .map(|entry| entry.name)
        .collect();
    names.sort();
    Ok(names)
}

/// `content`, the document of `kind` at `path`, with its bare reference
/// entries respelled, and the fields that changed — or `None` when none
/// did.
fn respelled(
    path: &RelPath,
    kind: MigratedKind,
    content: &str,
) -> Result<Option<(String, Vec<&'static str>)>> {
    let replacements = match kind {
        MigratedKind::Roadmap => {
            let doc: Document<Roadmap> = crate::io::parse_stored(path, content)?;
            let roadmap = doc.frontmatter.roadmap;
            replacements(path, content, &["phases", "dependencies"], |found| {
                let value = &found.value;
                Some(if found.field == "phases" {
                    crate::model::phase_entry_on_disk(&roadmap, value)
                } else {
                    crate::model::dependency_entry_on_disk(value)
                })
            })?
        }
        MigratedKind::Plan => {
            let doc: Document<Plan> = crate::io::parse_stored(path, content)?;
            let plan = doc.frontmatter;
            replacements(path, content, &["implements", "supersedes"], |found| {
                if found.field == "implements" {
                    Some(link(&plan.implements))
                } else {
                    plan.supersedes.as_ref().map(link)
                }
            })?
        }
        MigratedKind::Review => {
            let doc: Document<Review> = crate::io::parse_stored(path, content)?;
            let implements = doc.frontmatter.implements;
            replacements(path, content, &["implements"], |_| {
                implements.as_ref().map(link)
            })?
        }
    };
    if replacements.is_empty() {
        return Ok(None);
    }
    let mut fields: Vec<&'static str> = Vec::new();
    for (_, _, field) in &replacements {
        if !fields.contains(field) {
            fields.push(field);
        }
    }
    let mut text = content.to_string();
    for (at, with, _) in replacements.into_iter().rev() {
        text.replace_range(at, &with);
    }
    Ok(Some((text, fields)))
}

/// The `rdm:` link rdm writes for `target`.
fn link(target: &ReviewTarget) -> String {
    format!("rdm:{}", target.label())
}

/// The respellings of the bare entries of `fields` in `content`, in file
/// order: the bytes to replace, the text replacing them, and the field.
/// `respell` gives the value an entry is written as; an entry it gives back
/// unchanged, or no value for, stays as it is, as does every entry already
/// written as an `rdm:` link and every entry with an anchor, a tag or a
/// block style.
fn replacements(
    path: &RelPath,
    content: &str,
    fields: &[&'static str],
    respell: impl Fn(&ReferenceScalar) -> Option<String>,
) -> Result<Vec<(Range<usize>, String, &'static str)>> {
    let (yaml, _) = crate::markdown::split_frontmatter(content)?;
    let offset = yaml.as_ptr().addr() - content.as_ptr().addr();
    let found = crate::frontmatter::reference_scalars(yaml, fields)
        .map_err(|err| crate::error::Error::FrontmatterParse(err.in_document(path.as_str())))?;
    let mut out = Vec::new();
    for scalar in found {
        if scalar.decorated
            || scalar.style == ReferenceStyle::Block
            || scalar.value.starts_with("rdm:")
        {
            continue;
        }
        let Some(value) = respell(&scalar) else {
            continue;
        };
        if value == scalar.value {
            continue;
        }
        let Some(&field) = fields.iter().find(|f| **f == scalar.field) else {
            continue;
        };
        let at = scalar.at.start + offset..scalar.at.end + offset;
        out.push((at, spelled(&value, scalar.style), field));
    }
    Ok(out)
}

/// `value` written in `style`, or double-quoted when it cannot be written
/// bare.
fn spelled(value: &str, style: ReferenceStyle) -> String {
    let plain_safe = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '/' | ':' | '-'));
    match style {
        ReferenceStyle::Plain if plain_safe => value.to_string(),
        ReferenceStyle::SingleQuoted => format!("'{}'", value.replace('\'', "''")),
        _ => format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::store::{MemoryStore, VersionedStore};

    const ROADMAP: &str = "projects/p/roadmaps/alpha/roadmap.md";
    const ARCHIVED: &str = "projects/p/archive/roadmaps/old/roadmap.md";
    const PLAN: &str = "projects/p/plans/p1.md";
    const REVIEW: &str = "projects/p/reviews/2026-07-01-1200-ffff.md";
    const CONFIG: &str = "rdm.toml";

    /// A hand-written roadmap: keys out of struct order, a comment, every
    /// quoting style, a flow list, unknown keys between declared ones, an
    /// entry already a link and one no link can spell.
    const HAND_WRITTEN_ROADMAP: &str = "---
roadmap: alpha
# hand-written comment
phases:
- phase-1-a
- 'phase-2-b'
- \"phase-3-c\"
- rdm:phase/alpha/phase-4-d
- a/b
owner_tool: 1.10
dependencies: [beta, 'gamma']
code: 0123456
notes: |
  keep me
extra: [x, y]
tags: [x]
title: Alpha
project: p
---

Body mentions phase-1-a and beta.
";

    /// [`HAND_WRITTEN_ROADMAP`] with only its reference entries respelled.
    const HAND_WRITTEN_ROADMAP_MIGRATED: &str = "---
roadmap: alpha
# hand-written comment
phases:
- rdm:phase/alpha/phase-1-a
- 'rdm:phase/alpha/phase-2-b'
- \"rdm:phase/alpha/phase-3-c\"
- rdm:phase/alpha/phase-4-d
- a/b
owner_tool: 1.10
dependencies: [rdm:roadmap/beta, 'rdm:roadmap/gamma']
code: 0123456
notes: |
  keep me
extra: [x, y]
tags: [x]
title: Alpha
project: p
---

Body mentions phase-1-a and beta.
";

    const BARE_PLAN: &str = "---
project: p
plan: p1
title: Plan one
implements: phase/alpha/phase-1-a
supersedes: 'plan/p0'
status: draft
created: 2026-07-01
updated: 2026-07-01
---

Plan body naming phase/alpha/phase-1-a.
";

    const BARE_PLAN_MIGRATED: &str = "---
project: p
plan: p1
title: Plan one
implements: rdm:phase/alpha/phase-1-a
supersedes: 'rdm:plan/p0'
status: draft
created: 2026-07-01
updated: 2026-07-01
---

Plan body naming phase/alpha/phase-1-a.
";

    /// A review with a bare `implements` and a bare nested
    /// `comments[].document`, which is not a top-level reference field.
    const BARE_REVIEW: &str = "---
id: 2026-07-01-1200-ffff
author: fixture
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: submitted
verdict: comment
created: 2026-07-01T12:00:00Z
implements: plan/p1
comments:
- id: 1
  status: open
  document: phase/alpha/phase-1-a
  body: A comment.
---

Review summary.
";

    const BARE_REVIEW_MIGRATED: &str = "---
id: 2026-07-01-1200-ffff
author: fixture
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: submitted
verdict: comment
created: 2026-07-01T12:00:00Z
implements: rdm:plan/p1
comments:
- id: 1
  status: open
  document: phase/alpha/phase-1-a
  body: A comment.
---

Review summary.
";

    fn read(store: &MemoryStore, path: &str) -> String {
        store.read(&RelPath::new(path).unwrap()).unwrap()
    }

    /// Whether `store` has nothing staged: committing it makes no commit.
    fn nothing_staged(store: &mut MemoryStore) -> bool {
        let before = store.head_sha().unwrap();
        store.commit().unwrap();
        store.head_sha().unwrap() == before
    }

    fn migrated(files: Vec<(&str, &str)>) -> (MemoryStore, LinkMigration) {
        let mut store = MemoryStore::with_contents(files);
        let migration = migrate_links(&mut store).unwrap();
        (store, migration)
    }

    #[test]
    fn migrate_links_changes_only_reference_spellings_byte_for_byte() {
        let (store, _) = migrated(vec![
            (ROADMAP, HAND_WRITTEN_ROADMAP),
            (PLAN, BARE_PLAN),
            (REVIEW, BARE_REVIEW),
        ]);
        assert_eq!(read(&store, ROADMAP), HAND_WRITTEN_ROADMAP_MIGRATED);
        assert_eq!(read(&store, PLAN), BARE_PLAN_MIGRATED);
        assert_eq!(read(&store, REVIEW), BARE_REVIEW_MIGRATED);
    }

    #[test]
    fn migrate_links_keeps_crlf_line_endings() {
        let crlf = |text: &str| text.replace('\n', "\r\n");
        let (store, _) = migrated(vec![(ROADMAP, &crlf(HAND_WRITTEN_ROADMAP))]);
        assert_eq!(read(&store, ROADMAP), crlf(HAND_WRITTEN_ROADMAP_MIGRATED));
    }

    #[test]
    fn migrate_links_respells_a_frontmatter_indented_as_a_whole() {
        let before = "---\n  project: p\n  roadmap: alpha\n  title: A\n  phases:\n  - phase-1-a\n  dependencies:\n  - 'beta'\n---\n";
        let after = "---\n  project: p\n  roadmap: alpha\n  title: A\n  phases:\n  - rdm:phase/alpha/phase-1-a\n  dependencies:\n  - 'rdm:roadmap/beta'\n---\n";
        let (store, _) = migrated(vec![(ROADMAP, before)]);
        assert_eq!(read(&store, ROADMAP), after);
    }

    #[test]
    fn migrate_links_leaves_the_parsed_model_and_unknown_keys_as_they_were() {
        let (store, _) = migrated(vec![(ROADMAP, HAND_WRITTEN_ROADMAP)]);
        let before = Document::<Roadmap>::parse(HAND_WRITTEN_ROADMAP).unwrap();
        let after = Document::<Roadmap>::parse(&read(&store, ROADMAP)).unwrap();
        assert_eq!(after.frontmatter, before.frontmatter);
        assert_eq!(after.unknown, before.unknown);
        assert_eq!(after.body, before.body);
    }

    #[test]
    fn migrate_links_reports_each_document_with_its_fields() {
        let (_, migration) = migrated(vec![
            (ROADMAP, HAND_WRITTEN_ROADMAP),
            (ARCHIVED, &HAND_WRITTEN_ROADMAP.replace("alpha", "old")),
            (PLAN, BARE_PLAN),
            (REVIEW, BARE_REVIEW),
        ]);
        let report: Vec<_> = migration
            .documents
            .iter()
            .map(|doc| {
                (
                    doc.path.as_str(),
                    doc.kind,
                    doc.id.as_str(),
                    doc.fields.clone(),
                )
            })
            .collect();
        assert_eq!(
            report,
            vec![
                (
                    ROADMAP,
                    MigratedKind::Roadmap,
                    "alpha",
                    vec!["phases", "dependencies"]
                ),
                (
                    ARCHIVED,
                    MigratedKind::Roadmap,
                    "old",
                    vec!["phases", "dependencies"]
                ),
                (
                    PLAN,
                    MigratedKind::Plan,
                    "p1",
                    vec!["implements", "supersedes"]
                ),
                (
                    REVIEW,
                    MigratedKind::Review,
                    "2026-07-01-1200-ffff",
                    vec!["implements"]
                ),
            ]
        );
    }

    #[test]
    fn unspellable_and_verbatim_entries_are_left_and_a_second_run_changes_nothing() {
        let roadmap = "---
project: p
roadmap: alpha
title: A
phases:
- a/b
- ''
- rdm:phase/other/x
- rdm:x
- &anchored phase-1-a
- !!str phase-2-b
- |-
  phase-3-c
- phase-4-d
dependencies:
- rdm:fbm/phase/a/b
---
";
        let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap)]);
        let first = migrate_links(&mut store).unwrap();
        assert_eq!(first.documents.len(), 1);
        let respelled = read(&store, ROADMAP);
        assert_eq!(
            respelled,
            roadmap.replace("- phase-4-d", "- rdm:phase/alpha/phase-4-d")
        );
        store.commit().unwrap();

        let second = migrate_links(&mut store).unwrap();
        assert!(second.is_empty());
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, ROADMAP), respelled);
    }

    #[test]
    fn the_floor_is_raised_once_when_roadmaps_are_respelled() {
        let mut store = MemoryStore::with_contents(vec![
            (CONFIG, "min_rdm_version = \"0.1.0\"\n"),
            (ROADMAP, HAND_WRITTEN_ROADMAP),
            (ARCHIVED, &HAND_WRITTEN_ROADMAP.replace("alpha", "old")),
        ]);
        let migration = migrate_links(&mut store).unwrap();
        let floor = crate::config::links_min_rdm_version();
        assert_eq!(migration.min_rdm_version, Some(floor.clone()));
        assert_eq!(
            read(&store, CONFIG),
            format!("min_rdm_version = \"{floor}\"\n")
        );

        // Every change lands in one commit.
        store.commit().unwrap();
        let sha = store.head_sha().unwrap();
        for path in [CONFIG, ROADMAP, ARCHIVED] {
            let revisions = store.revisions_of(&RelPath::new(path).unwrap()).unwrap();
            assert_eq!(revisions.first().map(|r| r.sha.clone()), Some(sha.clone()));
        }
    }

    #[test]
    fn the_floor_is_not_raised_when_nothing_is_respelled() {
        let config = "min_rdm_version = \"0.1.0\"\n";
        let mut store = MemoryStore::with_contents(vec![
            (CONFIG, config),
            (ROADMAP, HAND_WRITTEN_ROADMAP_MIGRATED),
        ]);
        let migration = migrate_links(&mut store).unwrap();
        assert!(migration.is_empty());
        assert_eq!(migration.min_rdm_version, None);
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, CONFIG), config);
    }

    #[test]
    fn the_floor_is_not_raised_for_a_plan_or_review_only_change() {
        let config = "min_rdm_version = \"0.1.0\"\n";
        let (store, migration) = migrated(vec![
            (CONFIG, config),
            (PLAN, BARE_PLAN),
            (REVIEW, BARE_REVIEW),
        ]);
        assert_eq!(migration.documents.len(), 2);
        assert_eq!(migration.min_rdm_version, None);
        assert_eq!(read(&store, CONFIG), config);
    }

    #[test]
    fn an_unparseable_rdm_toml_refuses_a_roadmap_respelling_and_stages_nothing() {
        let mut store = MemoryStore::with_contents(vec![
            (CONFIG, "this is = = not toml\n"),
            (ROADMAP, HAND_WRITTEN_ROADMAP),
        ]);
        let err = migrate_links(&mut store).unwrap_err();
        assert!(
            matches!(err, Error::LinksFloorConfigParse { ref path, .. } if path == CONFIG),
            "{err:?}"
        );
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, ROADMAP), HAND_WRITTEN_ROADMAP);
    }

    #[test]
    fn an_unparseable_rdm_toml_does_not_stop_a_migration_with_nothing_to_do() {
        let mut store = MemoryStore::with_contents(vec![
            (CONFIG, "this is = = not toml\n"),
            (ROADMAP, HAND_WRITTEN_ROADMAP_MIGRATED),
        ]);
        assert!(migrate_links(&mut store).unwrap().is_empty());
        assert!(nothing_staged(&mut store));
    }

    #[test]
    fn plan_link_migration_writes_nothing() {
        let mut store = MemoryStore::with_contents(vec![
            (CONFIG, "min_rdm_version = \"0.1.0\"\n"),
            (ROADMAP, HAND_WRITTEN_ROADMAP),
        ]);
        let migration = plan_link_migration(&store).unwrap();
        assert_eq!(migration.documents.len(), 1);
        assert!(migration.min_rdm_version.is_some());
        assert!(nothing_staged(&mut store));
    }

    #[test]
    fn a_document_that_does_not_parse_fails_the_migration_naming_it() {
        let mut store = MemoryStore::with_contents(vec![
            (ROADMAP, HAND_WRITTEN_ROADMAP),
            ("projects/p/plans/broken.md", "---\nplan: [\n---\n"),
        ]);
        let err = migrate_links(&mut store).unwrap_err();
        assert!(
            err.to_string().contains("projects/p/plans/broken.md"),
            "{err}"
        );
        assert!(nothing_staged(&mut store));
    }
}
