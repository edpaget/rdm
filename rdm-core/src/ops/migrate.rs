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
//! body all stay byte for byte as they were. A tag on an entry stays, and
//! a block scalar keeps its indicator and indentation. The new spelling is
//! the one rdm writes those fields in, so an entry no link can spell, and
//! an entry already written as an `rdm:` link, are left alone — which is
//! also why a second run finds nothing to do. Only an entry the parsed
//! document holds is respelled: a field written as null names nothing.
//!
//! A bare entry whose value is read in more than one place is left as
//! written and reported instead ([`LinkMigration::skipped`]): one that
//! defines a YAML anchor or is an item of a list that does, and one that is
//! an alias. Respelling it in place would change every other value read
//! through the anchor, keys rdm does not know included.

use std::ops::Range;

use semver::Version;

use crate::document::Document;
use crate::error::Result;
use crate::frontmatter::{ReferenceScalar, ReferenceStyle, Sharing};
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

/// Why a link migration leaves a bare reference as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The entry defines a YAML anchor, or is an item of a list that does:
    /// respelling it would change every alias of it too.
    Anchored,
    /// The entry is a YAML alias: its value is written at the anchor, where
    /// respelling it would change every other alias of it too.
    Alias,
    /// The entry is a block scalar written over more than one line.
    MultiLineBlock,
}

impl SkipReason {
    /// The reason's name: `anchored`, `alias` or `multi-line-block`.
    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::Anchored => "anchored",
            SkipReason::Alias => "alias",
            SkipReason::MultiLineBlock => "multi-line-block",
        }
    }
}

/// One bare reference a link migration leaves as written, to be respelled
/// by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedReference {
    /// The document's path in the plan repo.
    pub path: RelPath,
    /// The project the document belongs to.
    pub project: String,
    /// What kind of document it is.
    pub kind: MigratedKind,
    /// The roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference field the entry is in.
    pub field: &'static str,
    /// The entry's bare value, as read.
    pub value: String,
    /// Why it is left.
    pub reason: SkipReason,
}

/// What a link migration changes: the documents it respells and the
/// `min_rdm_version` it raises `rdm.toml` to — and the bare references it
/// leaves for a hand edit.
#[derive(Debug, Clone)]
pub struct LinkMigration {
    /// Every document respelled, projects in name order and, within a
    /// project, roadmaps, archived roadmaps, plans and reviews, each in
    /// name order.
    pub documents: Vec<MigratedDocument>,
    /// Every bare reference left as written because respelling it in place
    /// is not safe, in the order of [`documents`](Self::documents) and,
    /// within a document, in file order. A document may have entries here
    /// and none respelled. They change nothing, so a second run reports
    /// them again.
    pub skipped: Vec<SkippedReference>,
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
    /// Whether the migration changes nothing. A migration that only
    /// [skips](Self::skipped) references changes nothing.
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
    let mut skipped = Vec::new();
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
            let respelling = respelled(&path, kind, &content)?;
            skipped.extend(
                respelling
                    .skipped
                    .into_iter()
                    .map(|(field, value, reason)| SkippedReference {
                        path: path.clone(),
                        project: project.clone(),
                        kind,
                        id: id.clone(),
                        field,
                        value,
                        reason,
                    }),
            );
            if let Some(text) = respelling.text {
                documents.push(MigratedDocument {
                    path,
                    project: project.clone(),
                    kind,
                    id,
                    fields: respelling.fields,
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
        skipped,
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
/// with nothing to respell stages nothing. The references left as written
/// are reported in [`LinkMigration::skipped`], not staged.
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

/// What respelling one document comes to.
struct Respelling {
    /// The document's new text, when anything in it is respelled.
    text: Option<String>,
    /// The fields respelled, in file order.
    fields: Vec<&'static str>,
    /// The bare entries left as written.
    skipped: Vec<Skip>,
}

/// `content`, the document of `kind` at `path`, with its bare reference
/// entries respelled, the fields that changed, and the bare entries left as
/// written.
fn respelled(path: &RelPath, kind: MigratedKind, content: &str) -> Result<Respelling> {
    let (replacements, skipped) = match kind {
        MigratedKind::Roadmap => {
            let doc: Document<Roadmap> = crate::io::parse_stored(path, content)?;
            let roadmap = doc.frontmatter;
            let dependencies = roadmap.dependencies.as_deref().unwrap_or_default();
            // Both fields are lists: only an entry the roadmap holds is
            // respelled, never a scalar written as the field's whole value.
            replacements(path, content, &["phases", "dependencies"], |found| {
                let value = &found.value;
                if found.field == "phases" {
                    roadmap
                        .phases
                        .contains(value)
                        .then(|| crate::model::phase_entry_on_disk(&roadmap.roadmap, value))
                } else {
                    dependencies
                        .contains(value)
                        .then(|| crate::model::dependency_entry_on_disk(value))
                }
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
    let mut fields: Vec<&'static str> = Vec::new();
    for (_, _, field) in &replacements {
        if !fields.contains(field) {
            fields.push(field);
        }
    }
    let text = (!replacements.is_empty()).then(|| {
        let mut text = content.to_string();
        for (at, with, _) in replacements.into_iter().rev() {
            text.replace_range(at, &with);
        }
        text
    });
    Ok(Respelling {
        text,
        fields,
        skipped,
    })
}

/// The `rdm:` link rdm writes for `target`.
fn link(target: &ReviewTarget) -> String {
    format!("rdm:{}", target.label())
}

/// A respelling of one entry: the bytes to replace, the text replacing
/// them, and the field.
type Replacement = (Range<usize>, String, &'static str);

/// A bare entry left as written: its field, its value and why.
type Skip = (&'static str, String, SkipReason);

/// The respellings of the bare entries of `fields` in `content`, in file
/// order, and the bare entries left as written, with why.
///
/// `respell` gives the value an entry is written as; an entry it gives back
/// unchanged, or no value for, stays as it is, as does every entry already
/// written as an `rdm:` link. A bare entry whose value is
/// [shared](crate::frontmatter::Sharing) with another place in the file,
/// or a block scalar over more than one line, is left as written and
/// reported.
fn replacements(
    path: &RelPath,
    content: &str,
    fields: &[&'static str],
    respell: impl Fn(&ReferenceScalar) -> Option<String>,
) -> Result<(Vec<Replacement>, Vec<Skip>)> {
    let (yaml, _) = crate::markdown::split_frontmatter(content)?;
    let offset = yaml.as_ptr().addr() - content.as_ptr().addr();
    let found = crate::frontmatter::reference_scalars(yaml, fields)
        .map_err(|err| crate::error::Error::FrontmatterParse(err.in_document(path.as_str())))?;
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for scalar in found {
        if scalar.value.starts_with("rdm:") {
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
        let skip = match scalar.shared {
            Some(Sharing::Anchored) => Some(SkipReason::Anchored),
            Some(Sharing::Alias) => Some(SkipReason::Alias),
            None => None,
        };
        if let Some(reason) = skip {
            skipped.push((field, scalar.value, reason));
            continue;
        }
        let written = if scalar.style == ReferenceStyle::Block {
            match block_spelled(&yaml[scalar.at.clone()], &scalar.value, &value) {
                Some(written) => written,
                None => {
                    skipped.push((field, scalar.value, SkipReason::MultiLineBlock));
                    continue;
                }
            }
        } else {
            spelled(&value, scalar.style)
        };
        let at = scalar.at.start + offset..scalar.at.end + offset;
        out.push((at, written, field));
    }
    Ok((out, skipped))
}

/// `value` written in `style`, a flow style, or double-quoted with YAML
/// escapes when that style cannot hold it.
fn spelled(value: &str, style: ReferenceStyle) -> String {
    let plain_safe = !value.is_empty()
        && !value.ends_with(':')
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '/' | ':' | '-'));
    match style {
        ReferenceStyle::Plain if plain_safe => value.to_string(),
        ReferenceStyle::SingleQuoted if !value.chars().any(needs_escape) => {
            format!("'{}'", value.replace('\'', "''"))
        }
        _ => double_quoted(value),
    }
}

/// Whether `ch` can only be written in a double-quoted scalar, escaped: a
/// control character (line breaks and tab included), a byte-order mark, a
/// Unicode line or paragraph separator, or a noncharacter. Matches rdm's
/// own writer, serde-saphyr 2.2.0 (`is_controll_which_needs_escaping`).
fn needs_escape(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{FEFF}' | '\u{2028}' | '\u{2029}' | '\u{FFFE}' | '\u{FFFF}'
        )
}

/// `value` as a YAML double-quoted scalar, escaped as serde-saphyr 2.2.0
/// (`src/ser/quoting.rs`, `escape_double_quoted`) escapes it.
fn double_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\0' => out.push_str("\\0"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{b}' => out.push_str("\\v"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '\u{1b}' => out.push_str("\\e"),
            '\u{FEFF}' => out.push_str("\\uFEFF"),
            '\u{85}' => out.push_str("\\N"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if u32::from(c) <= 0xFF
                && (c.is_control() || (0x7F..=0x9F).contains(&u32::from(c))) =>
            {
                out.push_str(&format!("\\x{:02X}", u32::from(c)));
            }
            c if u32::from(c) <= 0xFFFF && needs_escape(c) => {
                out.push_str(&format!("\\u{:04X}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The content of a block scalar written as `source` — its one line and the
/// line breaks after it — with the line respelled so that it reads `new`
/// where it read `old`; `None` when the block is not one line, or `new`
/// cannot be that line.
fn block_spelled(source: &str, old: &str, new: &str) -> Option<String> {
    let line = old.trim_end_matches('\n');
    let breaks = &old[line.len()..];
    let new_line = new.strip_suffix(breaks)?;
    let rest = source.strip_prefix(line)?;
    let one_line = !line.is_empty()
        && !line.contains('\n')
        && rest
            .chars()
            .all(|ch| matches!(ch, ' ' | '\t' | '\r' | '\n'));
    let fits = !new_line.is_empty()
        && !new_line.contains(['\n', '\r'])
        && !new_line.starts_with([' ', '\t'])
        && !new_line.ends_with([' ', '\t']);
    (one_line && fits).then(|| format!("{new_line}{rest}"))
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

    /// Each reference `migration` left as written, as (path, field, value,
    /// reason).
    fn skipped(migration: &LinkMigration) -> Vec<(&str, &str, &str, SkipReason)> {
        migration
            .skipped
            .iter()
            .map(|skip| {
                (
                    skip.path.as_str(),
                    skip.field,
                    skip.value.as_str(),
                    skip.reason,
                )
            })
            .collect()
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
- !!str 'phase-5-e'
- >-
  phase-6-f
dependencies:
- rdm:fbm/phase/a/b
---
";
        let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap)]);
        let first = migrate_links(&mut store).unwrap();
        assert_eq!(first.documents.len(), 1);
        let respelled = read(&store, ROADMAP);
        // A tag and a block scalar's indicator stay; only the value changes.
        assert_eq!(
            respelled,
            roadmap
                .replace("- !!str phase-2-b", "- !!str rdm:phase/alpha/phase-2-b")
                .replace("  phase-3-c", "  rdm:phase/alpha/phase-3-c")
                .replace("- phase-4-d", "- rdm:phase/alpha/phase-4-d")
                .replace("'phase-5-e'", "'rdm:phase/alpha/phase-5-e'")
                .replace("  phase-6-f", "  rdm:phase/alpha/phase-6-f")
        );
        let read_back = Document::<Roadmap>::parse(&respelled).unwrap();
        assert_eq!(
            read_back.frontmatter.phases,
            [
                "a/b",
                "",
                "rdm:phase/other/x",
                "rdm:x",
                "phase-1-a",
                "phase-2-b",
                "phase-3-c",
                "phase-4-d",
                "phase-5-e",
                "phase-6-f"
            ]
        );
        // The anchored entry is left, and said so.
        let anchored = vec![(ROADMAP, "phases", "phase-1-a", SkipReason::Anchored)];
        assert_eq!(skipped(&first), anchored);
        store.commit().unwrap();

        let second = migrate_links(&mut store).unwrap();
        assert!(second.is_empty());
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, ROADMAP), respelled);
        assert_eq!(skipped(&second), anchored);
    }

    #[test]
    fn an_anchored_list_and_every_alias_of_it_are_left_as_written_and_reported() {
        // Respelling `phases` in place would change `x_mirror` and
        // `dependencies` through the aliases.
        let aliased = "---
project: p
roadmap: alpha
title: A
phases: &ps
- phase-1-a
x_mirror: *ps
dependencies: *ps
---
";
        // The anchored list is left; a reference field aliasing nothing is
        // still respelled.
        let anchored = "---
project: p
roadmap: old
title: O
phases: &ps
- phase-1-a
x_mirror: *ps
dependencies:
- beta
---
";
        let plan = BARE_PLAN.replace(
            "implements: phase/alpha/phase-1-a",
            "x_target: &t phase/alpha/phase-1-a\nimplements: *t",
        );
        let mut store = MemoryStore::with_contents(vec![
            (ROADMAP, aliased),
            (ARCHIVED, anchored),
            (PLAN, plan.as_str()),
        ]);
        let migration = migrate_links(&mut store).unwrap();

        assert_eq!(read(&store, ROADMAP), aliased);
        assert_eq!(
            read(&store, ARCHIVED),
            anchored.replace("- beta", "- rdm:roadmap/beta")
        );
        assert_eq!(
            read(&store, PLAN),
            plan.replace("'plan/p0'", "'rdm:plan/p0'")
        );
        let documents: Vec<_> = migration
            .documents
            .iter()
            .map(|doc| (doc.path.as_str(), doc.fields.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![(ARCHIVED, vec!["dependencies"]), (PLAN, vec!["supersedes"])]
        );
        let report: Vec<_> = migration
            .skipped
            .iter()
            .map(|skip| (skip.project.as_str(), skip.kind, skip.id.as_str()))
            .collect();
        assert_eq!(
            report,
            vec![
                ("p", MigratedKind::Roadmap, "alpha"),
                ("p", MigratedKind::Roadmap, "alpha"),
                ("p", MigratedKind::Roadmap, "old"),
                ("p", MigratedKind::Plan, "p1"),
            ]
        );
        assert_eq!(
            skipped(&migration),
            vec![
                (ROADMAP, "phases", "phase-1-a", SkipReason::Anchored),
                (ROADMAP, "dependencies", "phase-1-a", SkipReason::Alias),
                (ARCHIVED, "phases", "phase-1-a", SkipReason::Anchored),
                (
                    PLAN,
                    "implements",
                    "phase/alpha/phase-1-a",
                    SkipReason::Alias
                ),
            ]
        );
    }

    #[test]
    fn a_multi_line_block_entry_is_left_as_written_and_reported() {
        let roadmap = "---
project: p
roadmap: alpha
title: A
phases:
- |
  phase-1-a
  more
- >
  phase-2-b
  more
- rdm:phase/alpha/phase-3-c
dependencies:
- rdm:roadmap/beta
---
";
        let plan = BARE_PLAN_MIGRATED.replace(
            "implements: rdm:phase/alpha/phase-1-a\n",
            "implements: >-\n  phase/alpha/\n  phase-1-a\n",
        );
        let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap), (PLAN, plan.as_str())]);
        let left = vec![
            (
                ROADMAP,
                "phases",
                "phase-1-a\nmore\n",
                SkipReason::MultiLineBlock,
            ),
            (
                ROADMAP,
                "phases",
                "phase-2-b more\n",
                SkipReason::MultiLineBlock,
            ),
            (
                PLAN,
                "implements",
                "phase/alpha/ phase-1-a",
                SkipReason::MultiLineBlock,
            ),
        ];
        for _ in 0..2 {
            let migration = migrate_links(&mut store).unwrap();
            assert!(migration.is_empty());
            assert_eq!(skipped(&migration), left);
            assert!(nothing_staged(&mut store));
            assert_eq!(read(&store, ROADMAP), roadmap);
            assert_eq!(read(&store, PLAN), plan);
        }
    }

    #[test]
    fn block_spelled_respells_only_a_one_line_block_it_can_keep_the_layout_of() {
        // (source, old value, new value, expected)
        let cases = [
            // One line, then its line breaks: the line is respelled and the
            // breaks kept.
            (
                "phase-1-a\n\n",
                "phase-1-a\n",
                "rdm:phase/alpha/phase-1-a\n",
                Some("rdm:phase/alpha/phase-1-a\n\n"),
            ),
            // More than one line.
            (
                "phase-1-a\nmore\n",
                "phase-1-a\nmore\n",
                "rdm:phase/alpha/phase-1-a\nmore\n",
                None,
            ),
            // A new value without the line breaks the old one ends in.
            (
                "phase-1-a\n",
                "phase-1-a\n",
                "rdm:phase/alpha/phase-1-a",
                None,
            ),
            // A new line starting with whitespace would read as
            // indentation.
            (
                "phase-1-a\n",
                "phase-1-a\n",
                " rdm:phase/alpha/phase-1-a\n",
                None,
            ),
            // A new line ending in whitespace.
            (
                "phase-1-a\n",
                "phase-1-a\n",
                "rdm:phase/alpha/phase-1-a \n",
                None,
            ),
        ];
        for (source, old, new, expected) in cases {
            assert_eq!(
                block_spelled(source, old, new).as_deref(),
                expected,
                "{source:?} {old:?} -> {new:?}"
            );
        }
    }

    /// Each way a plain YAML scalar is written to read as null.
    const NULLS: [&str; 5] = ["null", "~", "Null", "NULL", ""];

    /// The frontmatter line of top-level `field` with the plain value
    /// `value`; `field:` alone when it is empty.
    fn field_line(field: &str, value: &str) -> String {
        if value.is_empty() {
            format!("{field}:\n")
        } else {
            format!("{field}: {value}\n")
        }
    }

    /// Migrates a store holding only `content` at `path`, and checks the
    /// migration left it byte for byte, reported nothing and staged nothing.
    fn assert_left_alone(path: &str, content: &str) {
        let mut store = MemoryStore::with_contents(vec![(path, content)]);
        let migration = migrate_links(&mut store).unwrap();
        assert!(migration.is_empty(), "{content}");
        assert_eq!(migration.documents, Vec::new(), "{content}");
        assert_eq!(migration.skipped, Vec::new(), "{content}");
        assert!(nothing_staged(&mut store), "{content}");
        assert_eq!(read(&store, path), content);
    }

    #[test]
    fn a_null_roadmap_dependencies_is_left_as_written_and_not_reported() {
        for null in NULLS {
            let roadmap = format!(
                "---\nproject: p\nroadmap: alpha\ntitle: A\nphases:\n- rdm:phase/alpha/phase-1-a\n{}---\n",
                field_line("dependencies", null)
            );
            assert_left_alone(ROADMAP, &roadmap);
            let read_back = Document::<Roadmap>::parse(&roadmap)
                .unwrap_or_else(|err| panic!("{err}\n{roadmap}"));
            assert_eq!(read_back.frontmatter.dependencies, None);
        }
    }

    #[test]
    fn a_null_roadmap_phases_fails_the_migration_as_any_unreadable_roadmap_does() {
        // `phases` is required to be a list, so the roadmap never loaded:
        // the migration names it and leaves it, like any document that
        // does not parse.
        for null in NULLS {
            let roadmap = format!(
                "---\nproject: p\nroadmap: alpha\ntitle: A\n{}dependencies:\n- rdm:roadmap/beta\n---\n",
                field_line("phases", null)
            );
            assert!(Document::<Roadmap>::parse(&roadmap).is_err(), "{roadmap}");
            let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap.as_str())]);
            let err = migrate_links(&mut store).unwrap_err();
            assert!(matches!(err, Error::FrontmatterParse(_)), "{err:?}");
            assert!(err.to_string().contains(ROADMAP), "{err}");
            assert!(nothing_staged(&mut store));
            assert_eq!(read(&store, ROADMAP), roadmap);
        }
    }

    #[test]
    fn a_roadmap_dependencies_aliasing_a_null_is_left_and_not_reported() {
        // The alias reads as `~`, but the roadmap holds no such dependency:
        // the field is null, not a list.
        let roadmap = "---\nproject: p\nroadmap: alpha\ntitle: A\nx_none: &n ~\nphases:\n- rdm:phase/alpha/phase-1-a\ndependencies: *n\n---\n";
        assert_left_alone(ROADMAP, roadmap);
        let read_back = Document::<Roadmap>::parse(roadmap).unwrap();
        assert_eq!(read_back.frontmatter.dependencies, None);
    }

    #[test]
    fn a_null_roadmap_reference_field_stays_null_when_the_other_is_respelled() {
        for null in NULLS {
            let roadmap = format!(
                "---\nproject: p\nroadmap: alpha\ntitle: A\nphases:\n- phase-1-a\n{}---\n",
                field_line("dependencies", null)
            );
            let (store, migration) = migrated(vec![(ROADMAP, &roadmap)]);
            let respelled = read(&store, ROADMAP);
            assert_eq!(
                respelled,
                roadmap.replace("- phase-1-a", "- rdm:phase/alpha/phase-1-a")
            );
            assert_eq!(migration.documents[0].fields, vec!["phases"]);
            assert_eq!(migration.skipped, Vec::new());
            Document::<Roadmap>::parse(&respelled)
                .unwrap_or_else(|err| panic!("{err}\n{respelled}"));
        }
    }

    #[test]
    fn a_null_plan_supersedes_or_review_implements_is_left_as_written() {
        for null in NULLS {
            let plan = BARE_PLAN_MIGRATED.replace(
                "supersedes: 'rdm:plan/p0'\n",
                &field_line("supersedes", null),
            );
            assert_left_alone(PLAN, &plan);
            assert_eq!(
                Document::<Plan>::parse(&plan)
                    .unwrap()
                    .frontmatter
                    .supersedes,
                None
            );
            let review =
                BARE_REVIEW.replace("implements: plan/p1\n", &field_line("implements", null));
            assert_left_alone(REVIEW, &review);
            assert_eq!(
                Document::<Review>::parse(&review)
                    .unwrap()
                    .frontmatter
                    .implements,
                None
            );
        }
    }

    #[test]
    fn a_null_plan_implements_fails_the_migration_as_any_unreadable_plan_does() {
        // A plan must implement something, so it never loaded: the
        // migration names it and leaves it.
        for null in NULLS {
            let plan = BARE_PLAN_MIGRATED.replace(
                "implements: rdm:phase/alpha/phase-1-a\n",
                &field_line("implements", null),
            );
            assert!(Document::<Plan>::parse(&plan).is_err(), "{plan}");
            let mut store = MemoryStore::with_contents(vec![(PLAN, plan.as_str())]);
            let err = migrate_links(&mut store).unwrap_err();
            assert!(matches!(err, Error::FrontmatterParse(_)), "{err:?}");
            assert!(err.to_string().contains(PLAN), "{err}");
            assert!(nothing_staged(&mut store));
            assert_eq!(read(&store, PLAN), plan);
        }
    }

    #[test]
    fn spelled_quotes_a_value_its_style_cannot_hold() {
        // (original style, new value, expected spelling)
        let cases = [
            // A plain original whose new value is not plain-safe is
            // double-quoted.
            (
                ReferenceStyle::Plain,
                "rdm:phase/alpha/a b#c",
                "\"rdm:phase/alpha/a b#c\"",
            ),
            (
                ReferenceStyle::Plain,
                "rdm:roadmap/x:",
                "\"rdm:roadmap/x:\"",
            ),
            // A double-quoted original escapes `"` and `\`.
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:x\"y\\z",
                "\"rdm:x\\\"y\\\\z\"",
            ),
            // A single-quoted original doubles `'`.
            (ReferenceStyle::SingleQuoted, "rdm:it's", "'rdm:it''s'"),
            // A plain-safe value stays plain.
            (
                ReferenceStyle::Plain,
                "rdm:phase/alpha/phase-1-a",
                "rdm:phase/alpha/phase-1-a",
            ),
            // A character YAML cannot write raw is escaped, in double
            // quotes whatever the original style.
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:roadmap/be\nta",
                "\"rdm:roadmap/be\\nta\"",
            ),
            (
                ReferenceStyle::SingleQuoted,
                "rdm:roadmap/be\nta",
                "\"rdm:roadmap/be\\nta\"",
            ),
            (
                ReferenceStyle::SingleQuoted,
                "rdm:it's\u{7}",
                "\"rdm:it's\\a\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{7F}b",
                "\"rdm:a\\x7Fb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{85}b",
                "\"rdm:a\\Nb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{2028}b",
                "\"rdm:a\\Lb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{2029}b",
                "\"rdm:a\\Pb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{FEFF}b",
                "\"rdm:a\\uFEFFb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{9B}b",
                "\"rdm:a\\x9Bb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{FFFE}b",
                "\"rdm:a\\uFFFEb\"",
            ),
            (ReferenceStyle::Plain, "rdm:a\tb", "\"rdm:a\\tb\""),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:\0\u{8}\u{b}\u{c}\r\u{1b}\u{1}",
                "\"rdm:\\0\\b\\v\\f\\r\\e\\x01\"",
            ),
        ];
        for (style, value, expected) in cases {
            let written = spelled(value, style);
            assert_eq!(written, expected, "{value} in {style:?}");
            let doc = Document::<Roadmap>::parse(&format!(
                "---\nproject: p\nroadmap: alpha\ntitle: {written}\nphases: []\n---\n"
            ))
            .unwrap();
            assert_eq!(doc.frontmatter.title, value, "{written}");
        }
    }

    #[test]
    fn a_double_quoted_dependency_holding_an_escaped_line_break_keeps_its_value() {
        let original = "---\nproject: p\nroadmap: alpha\ntitle: A\nphases: []\ndependencies: [\"be\\nta\"]\n---\n\nBody.\n";
        let expected = "---\nproject: p\nroadmap: alpha\ntitle: A\nphases: []\ndependencies: [\"rdm:roadmap/be\\nta\"]\n---\n\nBody.\n";
        let (mut store, _) = migrated(vec![(ROADMAP, original)]);
        let written = read(&store, ROADMAP);
        assert_eq!(written, expected);
        let before = Document::<Roadmap>::parse(original).unwrap();
        let after = Document::<Roadmap>::parse(&written).unwrap();
        assert_eq!(before.frontmatter.dependencies, Some(vec!["be\nta".into()]));
        assert_eq!(after.frontmatter, before.frontmatter);
        store.commit().unwrap();
        migrate_links(&mut store).unwrap();
        assert!(nothing_staged(&mut store));
    }

    #[test]
    fn every_respelled_entry_reads_back_as_the_link_of_its_value() {
        // (spelling as written in the original, the value it reads as,
        // whether it is also written in a flow list)
        let rows: &[(&str, &str, bool)] = &[
            ("'a\n\n  b'", "a\nb", true),
            ("\"a\\nb\"", "a\nb", true),
            ("\"a\\rb\"", "a\rb", true),
            ("a\tb", "a\tb", true),
            ("'a\tb'", "a\tb", true),
            ("\"a\\tb\"", "a\tb", true),
            ("\"a\\ab\"", "a\u{7}b", true),
            ("\"a\\x07b\"", "a\u{7}b", true),
            ("\"a\\x7Fb\"", "a\u{7F}b", true),
            ("\"a\\Nb\"", "a\u{85}b", true),
            ("\"a\\Lb\"", "a\u{2028}b", true),
            ("\"a\\Pb\"", "a\u{2029}b", true),
            ("\"a\\uFEFFb\"", "a\u{FEFF}b", true),
            ("a\"b", "a\"b", true),
            ("'a\"b'", "a\"b", true),
            ("\"a\\\"b\"", "a\"b", true),
            ("a\\b", "a\\b", true),
            ("'a\\b'", "a\\b", true),
            ("\"a\\\\b\"", "a\\b", true),
            ("a'b", "a'b", true),
            ("'a''b'", "a'b", true),
            ("\"a'b\"", "a'b", true),
            ("'ab:'", "ab:", true),
            ("\"ab:\"", "ab:", true),
            ("' ab'", " ab", true),
            ("\" ab\"", " ab", true),
            ("phase-1-a", "phase-1-a", true),
            ("'phase-1-a'", "phase-1-a", true),
            ("\"phase-1-a\"", "phase-1-a", true),
        ];
        let roadmap = |phases: &str, dependencies: &str| {
            format!(
                "---\nproject: p\nroadmap: alpha\ntitle: A\nphases:{phases}\ndependencies:{dependencies}\n---\n\nBody.\n"
            )
        };
        for &(spelling, value, flow) in rows {
            // (original file, field, link the entry should read as)
            let mut cases = vec![
                (
                    roadmap(&format!("\n- {spelling}"), " []"),
                    "phases",
                    format!("rdm:phase/alpha/{value}"),
                ),
                (
                    roadmap(" []", &format!("\n- {spelling}")),
                    "dependencies",
                    format!("rdm:roadmap/{value}"),
                ),
            ];
            if flow {
                cases.push((
                    roadmap(" []", &format!(" [{spelling}]")),
                    "dependencies",
                    format!("rdm:roadmap/{value}"),
                ));
            }
            for (original, field, link) in cases {
                let before = Document::<Roadmap>::parse(&original)
                    .unwrap_or_else(|err| panic!("{original:?}: {err}"));
                let read_as = match field {
                    "phases" => before.frontmatter.phases.clone(),
                    _ => before.frontmatter.dependencies.clone().unwrap(),
                };
                assert_eq!(read_as, vec![value.to_string()], "{original:?}");

                let (mut store, migration) = migrated(vec![(ROADMAP, &original)]);
                let written = read(&store, ROADMAP);
                let after = Document::<Roadmap>::parse(&written)
                    .unwrap_or_else(|err| panic!("{written:?}: {err}"));
                assert_eq!(after.frontmatter, before.frontmatter, "{written:?}");
                assert_eq!(migration.skipped, Vec::new(), "{original:?}");

                let (yaml, _) = crate::markdown::split_frontmatter(&written).unwrap();
                let found = crate::frontmatter::reference_scalars(yaml, &[field]).unwrap();
                assert_eq!(found.len(), 1, "{written:?}");
                assert_eq!(found[0].value, link, "{written:?}");

                let first = |spelling: &str| spelling.as_bytes()[0];
                let kept = match first(spelling) {
                    b'"' => true,
                    b'\'' => !value.chars().any(needs_escape),
                    _ => false,
                };
                let respelled_first = yaml.as_bytes()[found[0].at.start];
                if kept {
                    assert_eq!(respelled_first, first(spelling), "{written:?}");
                } else if spelling == "phase-1-a" {
                    assert_eq!(respelled_first, b'r', "{written:?}");
                } else {
                    assert_eq!(respelled_first, b'"', "{written:?}");
                }

                store.commit().unwrap();
                migrate_links(&mut store).unwrap();
                assert!(nothing_staged(&mut store), "{written:?}");
            }
        }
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
