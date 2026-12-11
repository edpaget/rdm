//! Tags as a kernel facility: the [`TAGS`] field of a document of any
//! registered kind, read, written, normalised, filtered, counted and
//! renamed.
//!
//! [`matches_all_tags`] is the single source of truth for tag filtering on
//! every list surface, so AND semantics, case sensitivity, and the
//! empty-filter contract cannot drift between them. [`normalize_tags`] is
//! what every write path runs its tags through.
//!
//! Over a generic [`Doc`], [`read`] reports a document's tags as stored and
//! [`write`] sets them. Over a [`KindRegistry`] and a [`Store`], [`list`]
//! is the document list with a tag filter, [`tag_counts`] the tags in use,
//! and [`rename`] rewrites one tag to another. None of them names a kind:
//! which kinds to read is the caller's choice.
//!
//! No tag is special to this code: every tag is a user-facing label, and
//! nothing here stamps or clears one on the caller's behalf.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::doc::Doc;
use crate::error::{Error, Result};
use crate::frontmatter;
use crate::kind::{DocRef, Kind, KindRegistry};
use crate::store::{RelPath, Store};

/// The frontmatter field holding a document's tags, on every kind.
pub const TAGS: &str = "tags";

/// Returns whether `item_tags` carries **every** tag in `required` (logical
/// AND).
///
/// This is the single source of truth for tag filtering on every list
/// surface, so the semantics below cannot drift between them:
///
/// - An empty `required` imposes no constraint and always matches — zero
///   `--tag` flags is the identity filter, never "items with no tags".
/// - An item with `None` tags, or an empty tag list, never matches a
///   non-empty `required`.
/// - Matching is **exact and case-sensitive**: `--tag Bug` does not match an
///   item tagged `bug`. This deliberately differs from the fuzzy matching
///   `search` applies to its query text; tags are a hard pre-filter.
/// - Repeating a tag in `required` is idempotent.
///
/// # Examples
///
/// ```
/// use rdm_kernel::tags::matches_all_tags;
///
/// let item = vec!["bug".to_string(), "ui".to_string()];
/// assert!(matches_all_tags(Some(&item), &[]));
/// assert!(matches_all_tags(Some(&item), &["bug".to_string()]));
/// assert!(matches_all_tags(
///     Some(&item),
///     &["bug".to_string(), "ui".to_string()]
/// ));
/// assert!(!matches_all_tags(
///     Some(&item),
///     &["bug".to_string(), "perf".to_string()]
/// ));
/// assert!(!matches_all_tags(None, &["bug".to_string()]));
/// ```
#[must_use]
pub fn matches_all_tags(item_tags: Option<&[String]>, required: &[String]) -> bool {
    if required.is_empty() {
        return true;
    }
    match item_tags {
        None => false,
        Some(tags) => required.iter().all(|t| tags.iter().any(|it| it == t)),
    }
}

/// Normalizes a tag list: trims each element, drops empty (or
/// whitespace-only) elements, and removes duplicates, keeping the first
/// occurrence.
///
/// Order is otherwise preserved, and de-duplication is exact and
/// case-sensitive, matching [`matches_all_tags`]. Every write path runs its
/// tags through this, so frontends can pass raw user text without cleaning
/// it.
///
/// # Examples
///
/// ```
/// use rdm_kernel::tags::normalize_tags;
///
/// let raw = vec![" a".to_string(), " ".to_string(), "b".to_string(), "a".to_string()];
/// assert_eq!(normalize_tags(raw), vec!["a".to_string(), "b".to_string()]);
/// ```
#[must_use]
pub fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tags.len());
    for tag in tags {
        let trimmed = tag.trim();
        if !trimmed.is_empty() && !out.iter().any(|t| t == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Normalizes an optional tag list with [`normalize_tags`], mapping a list
/// that normalizes to empty to `None` (the empty-is-`None` storage
/// convention).
pub fn normalize_optional_tags(tags: Option<Vec<String>>) -> Option<Vec<String>> {
    tags.map(normalize_tags).filter(|t| !t.is_empty())
}

/// The [`TAGS`] field read on its own, as a typed view reads it.
#[derive(Deserialize)]
struct TagsField {
    #[serde(default)]
    tags: Option<Vec<String>>,
}

/// The [`TAGS`] field written on its own, as a typed view writes it.
#[derive(Serialize)]
struct TagsEntry<'a> {
    tags: &'a [String],
}

/// The tags of `doc`, as stored: `None` when it has no [`TAGS`] entry or
/// its value is null, `Some` of the list otherwise, even an empty one.
///
/// The value is read by the reader the typed views use, over the same YAML,
/// so every spelling — a flow or block list, an alias to an anchor defined
/// elsewhere in the document — reads as a typed view's `tags` reads it.
/// Nothing is normalised: values are reported verbatim, in stored order.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] if the value is not a list of
/// strings, or if an entry refers by alias to an anchor no entry defines.
///
/// # Examples
///
/// ```
/// use rdm_kernel::doc::Doc;
/// use rdm_kernel::tags;
///
/// let doc = Doc::parse("---\ntitle: W\ntags: [b, a, b]\n---\n").unwrap();
/// assert_eq!(tags::read(&doc).unwrap(), Some(vec!["b".into(), "a".into(), "b".into()]));
/// assert_eq!(tags::read(&Doc::parse("---\ntitle: W\n---\n").unwrap()).unwrap(), None);
/// ```
pub fn read(doc: &Doc) -> Result<Option<Vec<String>>> {
    let text = frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
    let yaml = text.strip_suffix('\n').unwrap_or(&text);
    let field: TagsField = frontmatter::from_frontmatter(yaml)
        .map_err(|err| Error::FrontmatterParse(err.after_lines(1)))?;
    Ok(field.tags)
}

/// Sets the tags of `doc` to `tags`, normalised with [`normalize_tags`].
///
/// A list that normalises to something is written as a typed view writes
/// it, in place of the document's first [`TAGS`] entry or, when it has
/// none, after its last entry. `None`, or a list that normalises to
/// nothing, removes every [`TAGS`] entry. No other entry changes.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] if the list cannot be written as
/// YAML.
///
/// # Examples
///
/// ```
/// use rdm_kernel::doc::Doc;
/// use rdm_kernel::tags;
///
/// let mut doc = Doc::parse("---\ntitle: W\n---\n").unwrap();
/// tags::write(&mut doc, Some(vec![" a".into(), "b".into(), "a".into()])).unwrap();
/// assert_eq!(doc.render().unwrap(), "---\ntitle: W\ntags:\n- a\n- b\n---\n");
/// tags::write(&mut doc, None).unwrap();
/// assert_eq!(doc.render().unwrap(), "---\ntitle: W\n---\n");
/// ```
pub fn write(doc: &mut Doc, tags: Option<Vec<String>>) -> Result<()> {
    let entry = match normalize_optional_tags(tags) {
        Some(list) => frontmatter::serialized_entries(&TagsEntry { tags: &list })
            .map_err(Error::FrontmatterParse)?
            .into_iter()
            .next(),
        None => None,
    };
    doc.set_entry(TAGS, entry);
    Ok(())
}

/// A document [`list`] returned, with its tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaggedDoc {
    /// The document.
    pub doc: DocRef,
    /// Where it is stored.
    pub path: RelPath,
    /// Its tags as stored, in stored order; empty when it has none.
    pub tags: Vec<String>,
}

/// The documents of `kinds` in project `project` of `store` that carry
/// every tag in `required`, by [`matches_all_tags`]: an empty `required`
/// keeps every document.
///
/// `kinds` are read in the order given; an empty slice reads every kind
/// `registry` holds, in registration order, and a name no kind is
/// registered under reads nothing. A kind's documents are those
/// [`KindRegistry::enumerate`] finds in its first-declared layout — its
/// primary one — with `{project}` bound to `project`, in ID order. Each
/// document's text is checked with its kind's
/// [`view_check`](crate::kind::KindSpec::view_check), when it declares
/// one, before its tags are read with [`read`].
///
/// Whether `project` exists is not checked: a project with no documents
/// lists nothing.
///
/// # Errors
///
/// Returns what [`KindRegistry::enumerate`] or [`Store::read`] returns,
/// the first error a view check returns, [`Error::FrontmatterMissing`] for
/// a document without frontmatter, or [`Error::FrontmatterParse`] naming
/// the path of a document whose frontmatter or tags do not parse.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
/// use rdm_kernel::tags;
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     parts: None,
/// }).unwrap();
/// let mut store = MemoryStore::new();
/// for (id, tags) in [("a", "[ui, bug]"), ("b", "[ui]"), ("c", "[]")] {
///     let path = RelPath::new(&format!("projects/p/widgets/{id}.md")).unwrap();
///     store.write(&path, format!("---\ntags: {tags}\n---\n")).unwrap();
/// }
///
/// let ids = |required: &[&str]| -> Vec<String> {
///     let required: Vec<String> = required.iter().map(|t| t.to_string()).collect();
///     tags::list(&registry, &store, "p", &[], &required)
///         .unwrap()
///         .into_iter()
///         .map(|tagged| tagged.doc.id().to_string())
///         .collect()
/// };
/// assert_eq!(ids(&[]), ["a", "b", "c"]);
/// assert_eq!(ids(&["ui"]), ["a", "b"]);
/// assert_eq!(ids(&["ui", "bug"]), ["a"]);
/// ```
pub fn list(
    registry: &KindRegistry,
    store: &impl Store,
    project: &str,
    kinds: &[&str],
    required: &[String],
) -> Result<Vec<TaggedDoc>> {
    let mut out = Vec::new();
    for kind in kinds_to_read(registry, kinds) {
        let Some(layout) = kind.layouts().first() else {
            continue;
        };
        let mut found = registry.enumerate(
            store,
            kind.name(),
            Some(layout.name),
            &[("project", project)],
        )?;
        found.sort_by(|a, b| a.at.id().cmp(b.at.id()));
        for found in found {
            let text = store.read(&found.path)?;
            if let Some(check) = kind.view_check() {
                check(&found.path, &text)?;
            }
            let tags = Doc::parse(&text)
                .and_then(|doc| read(&doc))
                .map_err(|err| match err {
                    Error::FrontmatterParse(problem) => {
                        Error::FrontmatterParse(problem.in_document(found.path.as_str()))
                    }
                    other => other,
                })?
                .unwrap_or_default();
            if matches_all_tags(Some(&tags), required) {
                out.push(TaggedDoc {
                    doc: found.at.doc_ref(),
                    path: found.path,
                    tags,
                });
            }
        }
    }
    Ok(out)
}

/// The registered kinds named in `kinds`, in the order given, or every
/// registered kind when `kinds` is empty.
fn kinds_to_read<'r>(registry: &'r KindRegistry, kinds: &[&str]) -> Vec<&'r Kind> {
    if kinds.is_empty() {
        registry.kinds().collect()
    } else {
        kinds
            .iter()
            .filter_map(|name| registry.kind(name))
            .collect()
    }
}

/// One tag in use, with the number of documents carrying it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagUse {
    /// The tag, verbatim as stored.
    pub tag: String,
    /// How many documents carry it.
    pub count: usize,
    /// How many documents of each kind read carry it, in the order the
    /// kinds were read; zero for a kind none of whose documents does.
    pub by_kind: Vec<(&'static str, usize)>,
}

impl TagUse {
    /// How many documents of `kind` carry the tag: zero when `kind` was not
    /// read.
    #[must_use]
    pub fn of_kind(&self, kind: &str) -> usize {
        self.by_kind
            .iter()
            .find(|(name, _)| *name == kind)
            .map_or(0, |(_, count)| *count)
    }
}

/// Every tag in use on the documents [`list`] returns for `kinds` with no
/// tag filter, with how many documents carry it.
///
/// A tag written more than once in one document counts once for it. Tags
/// are compared verbatim: no case folding, no trimming. The result is
/// sorted by `count` descending, ties by `tag` ascending.
///
/// # Errors
///
/// As [`list`].
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
/// use rdm_kernel::tags;
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     parts: None,
/// }).unwrap();
/// let mut store = MemoryStore::new();
/// for (id, tags) in [("a", "[ui, bug, ui]"), ("b", "[ui]")] {
///     let path = RelPath::new(&format!("projects/p/widgets/{id}.md")).unwrap();
///     store.write(&path, format!("---\ntags: {tags}\n---\n")).unwrap();
/// }
///
/// let used = tags::tag_counts(&registry, &store, "p", &["widget"]).unwrap();
/// let counts: Vec<(&str, usize)> = used.iter().map(|u| (u.tag.as_str(), u.count)).collect();
/// assert_eq!(counts, [("ui", 2), ("bug", 1)]);
/// assert_eq!(used[0].by_kind, [("widget", 2)]);
/// ```
pub fn tag_counts(
    registry: &KindRegistry,
    store: &impl Store,
    project: &str,
    kinds: &[&str],
) -> Result<Vec<TagUse>> {
    let read: Vec<&'static str> = kinds_to_read(registry, kinds)
        .into_iter()
        .map(Kind::name)
        .collect();
    let mut counts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for tagged in list(registry, store, project, kinds, &[])? {
        let Some(at) = read.iter().position(|name| *name == tagged.doc.kind()) else {
            continue;
        };
        let distinct: BTreeSet<&str> = tagged.tags.iter().map(String::as_str).collect();
        for tag in distinct {
            counts
                .entry(tag.to_string())
                .or_insert_with(|| vec![0; read.len()])[at] += 1;
        }
    }
    let mut out: Vec<TagUse> = counts
        .into_iter()
        .map(|(tag, per_kind)| TagUse {
            tag,
            count: per_kind.iter().sum(),
            by_kind: read.iter().copied().zip(per_kind).collect(),
        })
        .collect();
    // The map yields tags ascending; a stable sort by count descending
    // leaves ties in that order.
    out.sort_by(|a, b| b.count.cmp(&a.count));
    Ok(out)
}

/// Renames tag `from` to `to` on every document of `kinds` in project
/// `project` that carries it, staging each rewrite in `store`, and returns
/// the documents changed, in [`list`] order.
///
/// Both tags are trimmed, then compared verbatim. Each occurrence of
/// `from` becomes `to` and the list is written back with [`write`], so a
/// document already carrying `to` keeps it once, at its first position.
/// Nothing but the [`TAGS`] entry of a changed document changes. Renaming a
/// tag to itself changes nothing.
///
/// # Errors
///
/// Returns [`Error::InvalidTag`] if `to` trims to nothing, before anything
/// is read or written; otherwise what [`list`] or [`Store::read`] returns,
/// [`Error::FrontmatterParse`] naming the path of a document whose
/// rewritten frontmatter cannot be rendered (for instance, an entry
/// elsewhere in it refers by alias to an anchor on its [`TAGS`] entry), or
/// what [`Store::write`] returns.
///
/// Every carrying document is rewritten and rendered before any is staged,
/// so a failure while reading, parsing, rewriting or rendering any of them
/// leaves `store` unchanged: the rename is all-or-nothing up to staging.
/// Only a [`Store::write`] failure can leave some rewrites staged.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
/// use rdm_kernel::tags;
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[],
///     view_check: None,
///     parts: None,
/// }).unwrap();
/// let mut store = MemoryStore::new();
/// let path = RelPath::new("projects/p/widgets/a.md").unwrap();
/// store.write(&path, "---\ntitle: A\ntags: [ui, bug]\n---\n".to_string()).unwrap();
///
/// let changed = tags::rename(&registry, &mut store, "p", &[], "ui", "frontend").unwrap();
/// assert_eq!(changed[0].label(), "widget/a");
/// assert_eq!(store.read(&path).unwrap(), "---\ntitle: A\ntags:\n- frontend\n- bug\n---\n");
/// ```
pub fn rename(
    registry: &KindRegistry,
    store: &mut impl Store,
    project: &str,
    kinds: &[&str],
    from: &str,
    to: &str,
) -> Result<Vec<DocRef>> {
    let (from, trimmed_to) = (from.trim(), to.trim());
    if trimmed_to.is_empty() {
        return Err(Error::InvalidTag(to.to_string()));
    }
    let to = trimmed_to;
    if from == to {
        return Ok(Vec::new());
    }
    let carrying = list(registry, &*store, project, kinds, &[from.to_string()])?;
    // Every rewrite is rendered before any is staged, so a document that
    // cannot be rewritten leaves the store unchanged.
    let mut rewrites = Vec::with_capacity(carrying.len());
    for tagged in carrying {
        let renamed = tagged
            .tags
            .into_iter()
            .map(|tag| if tag == from { to.to_string() } else { tag })
            .collect();
        let text = store.read(&tagged.path)?;
        let rendered = Doc::parse(&text)
            .and_then(|mut doc| {
                write(&mut doc, Some(renamed))?;
                doc.render()
            })
            .map_err(|err| match err {
                Error::FrontmatterParse(problem) => {
                    Error::FrontmatterParse(problem.in_document(tagged.path.as_str()))
                }
                other => other,
            })?;
        rewrites.push((tagged.doc, tagged.path, rendered));
    }
    let mut changed = Vec::with_capacity(rewrites.len());
    for (doc, path, rendered) in rewrites {
        store.write(&path, rendered)?;
        changed.push(doc);
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn normalize_tags_trims_drops_empty_and_dedupes() {
        assert_eq!(
            normalize_tags(tags(&["a", " ", "b ", "", " a", "c", "b"])),
            tags(&["a", "b", "c"])
        );
    }

    #[test]
    fn normalize_tags_is_case_sensitive() {
        assert_eq!(normalize_tags(tags(&["Bug", "bug"])), tags(&["Bug", "bug"]));
    }

    #[test]
    fn normalize_optional_tags_maps_empty_to_none() {
        assert_eq!(normalize_optional_tags(None), None);
        assert_eq!(normalize_optional_tags(Some(tags(&["", "  "]))), None);
        assert_eq!(
            normalize_optional_tags(Some(tags(&[" x "]))),
            Some(tags(&["x"]))
        );
    }

    #[test]
    fn matches_all_tags_empty_required_always_matches() {
        assert!(matches_all_tags(None, &[]));
        assert!(matches_all_tags(Some(&[]), &[]));
        assert!(matches_all_tags(Some(&tags(&["bug"])), &[]));
    }

    #[test]
    fn matches_all_tags_single_tag_match() {
        assert!(matches_all_tags(
            Some(&tags(&["bug", "ui"])),
            &tags(&["ui"])
        ));
    }

    #[test]
    fn matches_all_tags_requires_every_tag() {
        let item = tags(&["ui", "bug", "perf"]);
        assert!(matches_all_tags(Some(&item), &tags(&["bug", "ui"])));
        // Partial match is not enough.
        assert!(!matches_all_tags(
            Some(&tags(&["bug"])),
            &tags(&["bug", "ui"])
        ));
    }

    #[test]
    fn matches_all_tags_none_item_tags_never_match_non_empty_filter() {
        assert!(!matches_all_tags(None, &tags(&["bug"])));
    }

    #[test]
    fn matches_all_tags_empty_item_tags_never_match_non_empty_filter() {
        assert!(!matches_all_tags(Some(&[]), &tags(&["bug"])));
    }

    #[test]
    fn matches_all_tags_duplicate_required_is_idempotent() {
        let item = tags(&["bug"]);
        assert_eq!(
            matches_all_tags(Some(&item), &tags(&["bug"])),
            matches_all_tags(Some(&item), &tags(&["bug", "bug"])),
        );
        assert!(matches_all_tags(Some(&item), &tags(&["bug", "bug"])));
    }

    #[test]
    fn matches_all_tags_is_case_sensitive() {
        assert!(!matches_all_tags(Some(&tags(&["bug"])), &tags(&["Bug"])));
    }

    // --- The kernel facility, over kinds registered here ---

    use crate::error::ViewError;
    use crate::kind::{KindSpec, Layout, Roles};
    use crate::store::MemoryStore;

    /// Refuses a document whose text mentions `refused`.
    fn refuse_marked(path: &RelPath, text: &str) -> std::result::Result<(), ViewError> {
        if text.contains("refused") {
            return Err(ViewError::new(Error::InvalidTag(path.as_str().to_string())));
        }
        Ok(())
    }

    /// A registry of `widget` (an `active` and an `archive` layout, the
    /// view check [`refuse_marked`]) and then `gadget`.
    fn registry() -> KindRegistry {
        let mut registry = KindRegistry::new();
        for spec in [
            KindSpec {
                name: "widget",
                id: "{widget}",
                layouts: &[
                    Layout {
                        name: "active",
                        template: "projects/{project}/widgets/{widget}.md",
                    },
                    Layout {
                        name: "archive",
                        template: "projects/{project}/archive/widgets/{widget}.md",
                    },
                ],
                aliases: &[],
                roles: Roles::default(),
                references: &[],
                view_check: Some(refuse_marked),
                parts: None,
            },
            KindSpec {
                name: "gadget",
                id: "{gadget}",
                layouts: &[Layout {
                    name: "active",
                    template: "projects/{project}/gadgets/{gadget}.md",
                }],
                aliases: &[],
                roles: Roles::default(),
                references: &[],
                view_check: None,
                parts: None,
            },
        ] {
            registry.register(spec).unwrap();
        }
        registry
    }

    /// `projects/p/<rel>`.
    fn at(rel: &str) -> RelPath {
        RelPath::new(&format!("projects/p/{rel}")).unwrap()
    }

    /// A store holding `files`, each `(path under projects/p, text)`.
    fn store_of(files: &[(&str, &str)]) -> MemoryStore {
        let mut store = MemoryStore::new();
        for (rel, text) in files {
            store.write(&at(rel), (*text).to_string()).unwrap();
        }
        store
    }

    fn labels(listed: &[TaggedDoc]) -> Vec<String> {
        listed.iter().map(|tagged| tagged.doc.label()).collect()
    }

    fn read_text(content: &str) -> Option<Vec<String>> {
        read(&Doc::parse(content).unwrap()).unwrap()
    }

    #[test]
    fn read_reports_tags_as_written() {
        assert_eq!(
            read_text("---\ntags: [a, b]\n---\n"),
            Some(tags(&["a", "b"]))
        );
        assert_eq!(
            read_text("---\ntitle: T\ntags:\n- a\n- b\nother: 1\n---\n"),
            Some(tags(&["a", "b"]))
        );
        assert_eq!(read_text("---\ntags: []\n---\n"), Some(Vec::new()));
        assert_eq!(read_text("---\ntags: ~\n---\n"), None);
        assert_eq!(read_text("---\ntitle: T\n---\n"), None);
        assert_eq!(
            read_text("---\nbase: &b [p, q]\ntags: *b\n---\n"),
            Some(tags(&["p", "q"]))
        );
        // Verbatim: no trimming, case folding or de-duplication.
        assert_eq!(
            read_text("---\ntags: [Bug, bug, Bug, ' x ']\n---\n"),
            Some(tags(&["Bug", "bug", "Bug", " x "]))
        );
    }

    #[test]
    fn read_refuses_a_non_list_value() {
        for content in ["---\ntags: {a: b}\n---\n", "---\ntags: [[a]]\n---\n"] {
            let doc = Doc::parse(content).unwrap();
            assert!(
                matches!(read(&doc), Err(Error::FrontmatterParse(_))),
                "{content:?}"
            );
        }
    }

    #[test]
    fn write_replaces_in_place_appends_when_absent_and_removes_on_none() {
        let mut doc = Doc::parse("---\ntitle: T\ntags: [old]\nafter: 1\n---\n\nBody.\n").unwrap();
        write(&mut doc, Some(tags(&["a", "b"]))).unwrap();
        assert_eq!(
            doc.render().unwrap(),
            "---\ntitle: T\ntags:\n- a\n- b\nafter: 1\n---\n\nBody.\n"
        );

        let mut doc = Doc::parse("---\ntitle: T\nafter: 1\n---\n\nBody.\n").unwrap();
        write(&mut doc, Some(tags(&["a"]))).unwrap();
        assert_eq!(
            doc.render().unwrap(),
            "---\ntitle: T\nafter: 1\ntags:\n- a\n---\n\nBody.\n"
        );

        let mut doc = Doc::parse("---\ntags: [x]\ntitle: T\ntags: [y]\n---\n").unwrap();
        write(&mut doc, None).unwrap();
        assert_eq!(doc.render().unwrap(), "---\ntitle: T\n---\n");
    }

    #[test]
    fn write_normalises() {
        let mut doc = Doc::parse("---\ntitle: T\ntags: [old]\n---\n").unwrap();
        write(&mut doc, Some(tags(&[" a", "", "b ", "a", "B"]))).unwrap();
        assert_eq!(read(&doc).unwrap(), Some(tags(&["a", "b", "B"])));

        write(&mut doc, Some(tags(&[" ", ""]))).unwrap();
        assert_eq!(doc.render().unwrap(), "---\ntitle: T\n---\n");
    }

    #[test]
    fn list_keeps_documents_carrying_every_tag() {
        let store = store_of(&[
            ("widgets/b.md", "---\ntags: [ui, bug]\n---\n"),
            ("widgets/a.md", "---\ntags: [bug]\n---\n"),
            ("widgets/c.md", "---\ntitle: C\n---\n"),
            ("gadgets/z.md", "---\ntags: [bug, ui, perf]\n---\n"),
            ("gadgets/y.md", "---\ntags: [Bug, ui]\n---\n"),
        ]);
        let registry = registry();
        let listed = |kinds: &[&str], required: &[&str]| {
            labels(&list(&registry, &store, "p", kinds, &tags(required)).unwrap())
        };

        // Every kind, registration order then ID order; no filter keeps all.
        assert_eq!(
            listed(&[], &[]),
            ["widget/a", "widget/b", "widget/c", "gadget/y", "gadget/z"]
        );
        // AND across kinds, case-sensitive.
        assert_eq!(listed(&[], &["bug", "ui"]), ["widget/b", "gadget/z"]);
        assert_eq!(listed(&[], &["Bug"]), ["gadget/y"]);
        // The kinds named, in the order given; an unknown name reads nothing.
        assert_eq!(
            listed(&["gadget", "nope", "widget"], &["ui"]),
            ["gadget/y", "gadget/z", "widget/b"]
        );

        let b = &list(&registry, &store, "p", &["widget"], &tags(&["ui"])).unwrap()[0];
        assert_eq!(b.path, at("widgets/b.md"));
        assert_eq!(b.tags, tags(&["ui", "bug"]));
    }

    #[test]
    fn list_reads_only_the_first_declared_layout() {
        let store = store_of(&[
            ("widgets/a.md", "---\ntags: [x]\n---\n"),
            ("archive/widgets/old.md", "---\ntags: [x]\n---\n"),
        ]);
        let listed = list(&registry(), &store, "p", &[], &tags(&["x"])).unwrap();
        assert_eq!(labels(&listed), ["widget/a"]);
    }

    #[test]
    fn list_fails_on_a_document_its_view_check_refuses() {
        let store = store_of(&[
            ("widgets/a.md", "---\ntags: [x]\n---\n"),
            ("widgets/b.md", "---\ntags: [x]\n---\nrefused\n"),
        ]);
        let err = list(&registry(), &store, "p", &[], &[]).unwrap_err();
        assert!(
            matches!(
                &err,
                Error::ViewRefused(refusal)
                    if matches!(
                        refusal.get_ref().downcast_ref::<Error>(),
                        Some(Error::InvalidTag(path)) if path == "projects/p/widgets/b.md"
                    )
            ),
            "{err}"
        );
    }

    #[test]
    fn list_tags_a_frontmatter_error_with_the_path() {
        let store = store_of(&[("gadgets/a.md", "---\ntags: {a: b}\n---\n")]);
        let err = list(&registry(), &store, "p", &[], &[]).unwrap_err();
        assert!(matches!(err, Error::FrontmatterParse(_)), "{err}");
        assert!(err.to_string().contains("projects/p/gadgets/a.md"), "{err}");
    }

    #[test]
    fn tag_counts_counts_once_per_document_and_sorts_count_desc_then_tag() {
        let store = store_of(&[
            ("widgets/a.md", "---\ntags: [zeta, alpha, zeta]\n---\n"),
            ("widgets/b.md", "---\ntags: [zeta, solo]\n---\n"),
            ("gadgets/a.md", "---\ntags: [alpha, Zeta]\n---\n"),
        ]);
        let used = tag_counts(&registry(), &store, "p", &["gadget", "widget"]).unwrap();
        let row = |tag: &str, count: usize, gadgets: usize, widgets: usize| TagUse {
            tag: tag.to_string(),
            count,
            by_kind: vec![("gadget", gadgets), ("widget", widgets)],
        };
        assert_eq!(
            used,
            [
                row("alpha", 2, 1, 1),
                row("zeta", 2, 0, 2),
                row("Zeta", 1, 1, 0),
                row("solo", 1, 0, 1),
            ]
        );
        assert_eq!(used[1].of_kind("widget"), 2);
        assert_eq!(used[1].of_kind("nope"), 0);
    }

    #[test]
    fn rename_rewrites_only_documents_carrying_the_tag() {
        let mut store = store_of(&[
            ("widgets/a.md", "---\ntags: [ui, bug]\n---\n"),
            ("widgets/b.md", "---\ntags: [bug]\n---\n"),
            ("gadgets/c.md", "---\ntags: [ui]\n---\n"),
        ]);
        let changed = rename(&registry(), &mut store, "p", &[], " ui ", "frontend").unwrap();
        let changed: Vec<String> = changed.iter().map(DocRef::label).collect();
        assert_eq!(changed, ["widget/a", "gadget/c"]);
        assert_eq!(
            store.read(&at("widgets/a.md")).unwrap(),
            "---\ntags:\n- frontend\n- bug\n---\n"
        );
        assert_eq!(
            store.read(&at("widgets/b.md")).unwrap(),
            "---\ntags: [bug]\n---\n"
        );
        assert_eq!(
            store.read(&at("gadgets/c.md")).unwrap(),
            "---\ntags:\n- frontend\n---\n"
        );
        // Renaming a tag to itself changes nothing.
        assert!(
            rename(&registry(), &mut store, "p", &[], "bug", " bug")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store.read(&at("widgets/b.md")).unwrap(),
            "---\ntags: [bug]\n---\n"
        );
    }

    /// A `tags` entry carrying an anchor another entry refers to by alias.
    const ANCHORED_TAGS: &str = "---\ntags: &t [ui]\nrelated: *t\n---\n";

    #[test]
    fn write_over_an_aliased_tags_anchor_fails_to_render() {
        for tags in [Some(tags(&["x"])), None] {
            let mut doc = Doc::parse(ANCHORED_TAGS).unwrap();
            write(&mut doc, tags.clone()).unwrap();
            assert!(
                matches!(doc.render(), Err(Error::FrontmatterParse(_))),
                "{tags:?}"
            );
        }
    }

    #[test]
    fn rename_is_all_or_nothing_and_names_the_failing_document() {
        let first = "---\ntags: [ui]\n---\n";
        let mut store = store_of(&[("widgets/a.md", first), ("widgets/b.md", ANCHORED_TAGS)]);
        let err = rename(&registry(), &mut store, "p", &[], "ui", "frontend").unwrap_err();
        assert!(matches!(err, Error::FrontmatterParse(_)), "{err}");
        assert!(err.to_string().contains("projects/p/widgets/b.md"), "{err}");
        assert_eq!(store.read(&at("widgets/a.md")).unwrap(), first);
        assert_eq!(store.read(&at("widgets/b.md")).unwrap(), ANCHORED_TAGS);
    }

    #[test]
    fn rename_dedupes_when_target_present() {
        let mut store = store_of(&[("widgets/a.md", "---\ntags: [new, x, old]\n---\n")]);
        rename(&registry(), &mut store, "p", &[], "old", "new").unwrap();
        assert_eq!(
            store.read(&at("widgets/a.md")).unwrap(),
            "---\ntags:\n- new\n- x\n---\n"
        );
    }

    #[test]
    fn rename_to_empty_is_invalid_tag_and_writes_nothing() {
        let original = "---\ntags: [ui]\n---\n";
        let mut store = store_of(&[("widgets/a.md", original)]);
        let err = rename(&registry(), &mut store, "p", &[], "ui", "  ").unwrap_err();
        assert!(
            matches!(&err, Error::InvalidTag(tag) if tag == "  "),
            "{err}"
        );
        assert_eq!(err.to_string(), "invalid tag '  ': a tag cannot be empty");
        assert_eq!(store.read(&at("widgets/a.md")).unwrap(), original);
    }

    #[test]
    fn rename_leaves_every_other_byte_unchanged() {
        let before = "---\ntitle: 'Quoted: yes'\nver: 1.10\ntags: [ui, bug]\nmeta:\n  ids: [0123, yes]\nnote: |\n  two\n  lines\n---\n\nBody with tags: [ui].\n";
        let mut store = store_of(&[("widgets/a.md", before)]);
        rename(&registry(), &mut store, "p", &[], "ui", "frontend").unwrap();
        assert_eq!(
            store.read(&at("widgets/a.md")).unwrap(),
            before.replace("tags: [ui, bug]\n", "tags:\n- frontend\n- bug\n")
        );
    }
}
