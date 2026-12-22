//! Document queries: the documents of chosen kinds in one project, kept by
//! tag and field predicates.
//!
//! [`list`] is the one walk over a project's documents that every
//! filtered read goes through: [`tags::list`](crate::tags::list) is
//! [`list`] with tag predicates only. A field predicate compares one
//! top-level field's value, read with [`scalar`], against a string.
//!
//! [`scalar`] is the only place a field's value is read without a typed
//! view: it reads one top-level value, and only when that value is a single
//! YAML scalar, into its string form. [`Doc`] itself still parses no
//! value; every other entry stays source text.

use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use crate::doc::Doc;
use crate::error::{Error, Result};
use crate::frontmatter;
use crate::kind::{DocRef, Kind, KindRegistry};
use crate::store::{RelPath, Store, read_listed};
use crate::tags::{self, matches_all_tags};

/// What [`list`] reads and keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocQuery {
    /// The project whose documents are read.
    pub project: String,
    /// The kinds read, in the order given; empty reads every registered
    /// kind in registration order. A name no kind is registered under
    /// reads nothing.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Tags a document must carry, every one of them, by
    /// [`matches_all_tags`]; empty keeps every document.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Field predicates a document must satisfy, every one of them; empty
    /// keeps every document.
    #[serde(default)]
    pub fields: Vec<FieldPredicate>,
}

impl DocQuery {
    /// A query reading every kind of project `project`, with no predicate.
    #[must_use]
    pub fn new(project: impl Into<String>) -> DocQuery {
        DocQuery {
            project: project.into(),
            ..DocQuery::default()
        }
    }
}

/// A predicate on one top-level field: its value, read with [`scalar`],
/// equals [`equals`](Self::equals).
///
/// A document without the field, or whose value is a sequence, a mapping
/// or null, never satisfies it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPredicate {
    /// The top-level frontmatter key.
    pub field: String,
    /// The value the field must hold, in [`scalar`]'s string form.
    pub equals: String,
}

/// A document [`list`] returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedDoc {
    /// The document.
    pub doc: DocRef,
    /// Where it is stored.
    pub path: RelPath,
    /// Its tags as stored, in stored order; empty when it has none.
    pub tags: Vec<String>,
    /// The document itself.
    pub content: Doc,
}

/// The value of the first top-level entry of `doc` whose key is `key`, in
/// string form, when that value is a single YAML scalar.
///
/// The value is read by the reader the typed views use, over the whole
/// frontmatter, so an alias to an anchor defined elsewhere reads as a
/// typed view reads it, and quoting is removed: `"done"` and `done` both
/// give `done`. A number or boolean gives the string the reader's value
/// prints as (`1.10` gives `1.1`). `None` when no entry has the key, or
/// the value is null, a sequence or a mapping.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] if the frontmatter cannot be read,
/// or an entry refers by alias to an anchor no entry defines.
///
/// # Examples
///
/// ```
/// use rdm_kernel::doc::Doc;
/// use rdm_kernel::query;
///
/// let doc = Doc::parse("---\nstatus: \"done\"\nn: 7\ntags: [a]\n---\n").unwrap();
/// assert_eq!(query::scalar(&doc, "status").unwrap().as_deref(), Some("done"));
/// assert_eq!(query::scalar(&doc, "n").unwrap().as_deref(), Some("7"));
/// assert_eq!(query::scalar(&doc, "tags").unwrap(), None);
/// assert_eq!(query::scalar(&doc, "missing").unwrap(), None);
/// ```
pub fn scalar(doc: &Doc, key: &str) -> Result<Option<String>> {
    let text = frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
    let yaml = text.strip_suffix('\n').unwrap_or(&text);
    let top: TopLevel = frontmatter::from_frontmatter(yaml)
        .map_err(|err| Error::FrontmatterParse(err.after_lines(1)))?;
    Ok(top
        .0
        .into_iter()
        .find(|(k, _)| matches!(k, Shape::Scalar(k) if k == key))
        .and_then(|(_, value)| match value {
            Shape::Scalar(value) => Some(value),
            Shape::Null | Shape::Compound => None,
        }))
}

/// The documents `query` selects in `store`.
///
/// Kinds are read in the order given, or every registered kind in
/// registration order when [`DocQuery::kinds`] is empty. A kind's documents
/// are those [`KindRegistry::enumerate`] finds in its first-declared
/// layout — its primary one — with `{project}` bound to the project, in ID
/// order. Each document's text is checked with its kind's
/// [`view_check`](crate::kind::KindSpec::view_check), when it declares one,
/// before it is parsed. A document is kept when it carries every tag in
/// [`DocQuery::tags`], by [`matches_all_tags`], and every field predicate's
/// field holds, by [`scalar`], exactly the predicate's value.
///
/// Whether the project exists is not checked: a project with no documents
/// lists nothing. A document deleted while the listing is read is left out.
///
/// # Errors
///
/// Returns what [`KindRegistry::enumerate`] or [`Store::read`] returns, the
/// first error a view check returns, [`Error::FrontmatterMissing`] for a
/// document without frontmatter, or [`Error::FrontmatterParse`] naming the
/// path of a document whose frontmatter, tags or predicated fields do not
/// parse.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::query::{self, DocQuery, FieldPredicate};
/// use rdm_kernel::store::{MemoryStore, RelPath, Store};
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
///     hooks: KindHooks::default(),
///     parts: None,
/// }).unwrap();
/// let mut store = MemoryStore::new();
/// for (id, status, tags) in [("a", "open", "[ui]"), ("b", "done", "[ui]"), ("c", "open", "[]")] {
///     let path = RelPath::new(&format!("projects/p/widgets/{id}.md")).unwrap();
///     store.write(&path, format!("---\nstatus: {status}\ntags: {tags}\n---\n")).unwrap();
/// }
///
/// let query = DocQuery {
///     tags: vec!["ui".to_string()],
///     fields: vec![FieldPredicate { field: "status".to_string(), equals: "open".to_string() }],
///     ..DocQuery::new("p")
/// };
/// let ids: Vec<String> = query::list(&registry, &store, &query)
///     .unwrap()
///     .into_iter()
///     .map(|listed| listed.doc.id().to_string())
///     .collect();
/// assert_eq!(ids, ["a"]);
/// ```
pub fn list(
    registry: &KindRegistry,
    store: &impl Store,
    query: &DocQuery,
) -> Result<Vec<ListedDoc>> {
    let mut out = Vec::new();
    for kind in kinds_to_read(registry, &query.kinds) {
        let Some(layout) = kind.layouts().first() else {
            continue;
        };
        let mut found = registry.enumerate(
            store,
            kind.name(),
            Some(layout.name),
            &[("project", query.project.as_str())],
        )?;
        found.sort_by(|a, b| a.at.id().cmp(b.at.id()));
        for found in found {
            let Some(text) = read_listed(store, &found.path)? else {
                continue;
            };
            if let Some(check) = kind.view_check() {
                check(&found.path, &text)?;
            }
            let in_document = |err: Error| match err {
                Error::FrontmatterParse(problem) => {
                    Error::FrontmatterParse(problem.in_document(found.path.as_str()))
                }
                other => other,
            };
            let content = Doc::parse(&text).map_err(in_document)?;
            let doc_tags = tags::read(&content)
                .map_err(in_document)?
                .unwrap_or_default();
            if !matches_all_tags(Some(&doc_tags), &query.tags) {
                continue;
            }
            if !satisfies(&content, &query.fields).map_err(in_document)? {
                continue;
            }
            out.push(ListedDoc {
                doc: found.at.doc_ref(),
                path: found.path,
                tags: doc_tags,
                content,
            });
        }
    }
    Ok(out)
}

/// Whether `doc` satisfies every predicate in `fields`.
fn satisfies(doc: &Doc, fields: &[FieldPredicate]) -> Result<bool> {
    for predicate in fields {
        if scalar(doc, &predicate.field)?.as_deref() != Some(predicate.equals.as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The registered kinds named in `kinds`, in the order given, or every
/// registered kind when `kinds` is empty.
pub(crate) fn kinds_to_read<'r, S: AsRef<str>>(
    registry: &'r KindRegistry,
    kinds: &[S],
) -> Vec<&'r Kind> {
    if kinds.is_empty() {
        registry.kinds().collect()
    } else {
        kinds
            .iter()
            .filter_map(|name| registry.kind(name.as_ref()))
            .collect()
    }
}

/// A frontmatter's top-level entries, each key and value classified.
struct TopLevel(Vec<(Shape, Shape)>);

/// What a YAML value is, as far as [`scalar`] cares.
enum Shape {
    /// A single scalar, in string form.
    Scalar(String),
    /// Null.
    Null,
    /// A sequence or a mapping.
    Compound,
}

impl<'de> Deserialize<'de> for TopLevel {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct TopVisitor;
        impl<'de> Visitor<'de> for TopVisitor {
            type Value = TopLevel;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a mapping of keys to values")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<TopLevel, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<Shape, Shape>()? {
                    entries.push(entry);
                }
                Ok(TopLevel(entries))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<TopLevel, E> {
                Ok(TopLevel(Vec::new()))
            }
        }
        deserializer.deserialize_map(TopVisitor)
    }
}

impl<'de> Deserialize<'de> for Shape {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ShapeVisitor;
        impl<'de> Visitor<'de> for ShapeVisitor {
            type Value = Shape;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any YAML value")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_i128<E: de::Error>(self, v: i128) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_u128<E: de::Error>(self, v: u128) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_char<E: de::Error>(self, v: char) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v.to_string()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(v))
            }
            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> std::result::Result<Shape, E> {
                Ok(Shape::Scalar(String::from_utf8_lossy(v).into_owned()))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Shape, E> {
                Ok(Shape::Null)
            }
            fn visit_none<E: de::Error>(self) -> std::result::Result<Shape, E> {
                Ok(Shape::Null)
            }
            fn visit_some<D: Deserializer<'de>>(
                self,
                d: D,
            ) -> std::result::Result<Shape, D::Error> {
                Shape::deserialize(d)
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Shape, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Shape::Compound)
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Shape, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Shape::Compound)
            }
        }
        deserializer.deserialize_any(ShapeVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ViewError;
    use crate::kind::{KindHooks, KindSpec, Layout, Roles};
    use crate::store::MemoryStore;

    /// Refuses a document whose text mentions `refused`.
    fn refuse_marked(path: &RelPath, text: &str) -> std::result::Result<(), ViewError> {
        if text.contains("refused") {
            return Err(ViewError::new(Error::InvalidTag(path.as_str().to_string())));
        }
        Ok(())
    }

    /// A registry of `widget` (an `active` and an `archive` layout) and
    /// then `gadget`.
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
                hooks: KindHooks::default(),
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
                hooks: KindHooks::default(),
                parts: None,
            },
        ] {
            registry.register(spec).unwrap();
        }
        registry
    }

    fn store_of(files: &[(&str, &str)]) -> MemoryStore {
        let mut store = MemoryStore::new();
        for (rel, text) in files {
            let path = RelPath::new(&format!("projects/p/{rel}")).unwrap();
            store.write(&path, (*text).to_string()).unwrap();
        }
        store
    }

    /// A store that still lists a document another process has deleted.
    struct Listing(MemoryStore);

    /// What [`Listing`] lists and cannot read.
    const DELETED: &str = "projects/p/widgets/b.md";

    impl Store for Listing {
        fn read(&self, path: &RelPath) -> Result<String> {
            if path.as_str() == DELETED {
                return Err(Error::Io(std::io::ErrorKind::NotFound.into()));
            }
            self.0.read(path)
        }
        fn exists(&self, path: &RelPath) -> bool {
            self.0.exists(path)
        }
        fn list(&self, path: &RelPath) -> Result<Vec<crate::store::DirEntry>> {
            self.0.list(path)
        }
        fn write(&mut self, path: &RelPath, content: String) -> Result<()> {
            self.0.write(path, content)
        }
        fn delete(&mut self, path: &RelPath) -> Result<()> {
            self.0.delete(path)
        }
        fn commit(&mut self) -> Result<()> {
            self.0.commit()
        }
        fn discard(&mut self) {
            self.0.discard();
        }
    }

    #[test]
    fn a_document_deleted_after_the_listing_is_not_listed() {
        use crate::edge::EdgeTable;
        use crate::kind::{Alias, AliasForm};

        let mut registry = KindRegistry::new();
        let widget = KindSpec {
            aliases: &[Alias {
                var: "widget",
                form: AliasForm::U32 { field: "n" },
            }],
            ..*self::registry().kind("widget").unwrap().spec()
        };
        registry.register(widget).unwrap();
        let store = Listing(store_of(&[
            ("widgets/a.md", "---\nn: 1\n---\n"),
            ("widgets/b.md", "---\nn: 2\n---\n"),
            ("widgets/c.md", "---\nn: 3\n---\n[a](rdm:widget/a)\n"),
        ]));

        let listed = list(&registry, &store, &DocQuery::new("p")).unwrap();
        let ids: Vec<&str> = listed.iter().map(|listed| listed.doc.id()).collect();
        assert_eq!(ids, ["a", "c"]);

        let table = EdgeTable::build(&registry, &store, "p").unwrap();
        assert_eq!(table.edges().len(), 1);

        let resolve = |n| {
            let bound = [("project", "p")];
            registry.resolve_alias(&store, "widget", "active", &bound, "widget", n)
        };
        assert_eq!(resolve("3").unwrap().as_deref(), Some("c"));
        assert_eq!(resolve("2").unwrap(), None);
    }

    fn labels(listed: &[ListedDoc]) -> Vec<String> {
        listed.iter().map(|listed| listed.doc.label()).collect()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn equals(field: &str, value: &str) -> FieldPredicate {
        FieldPredicate {
            field: field.to_string(),
            equals: value.to_string(),
        }
    }

    #[test]
    fn tags_are_anded() {
        let store = store_of(&[
            ("widgets/a.md", "---\ntags: [ui, bug]\n---\n"),
            ("widgets/b.md", "---\ntags: [ui]\n---\n"),
            ("gadgets/c.md", "---\ntags: [bug, ui]\n---\n"),
        ]);
        let query = DocQuery {
            tags: strings(&["ui", "bug"]),
            ..DocQuery::new("p")
        };
        let listed = list(&registry(), &store, &query).unwrap();
        assert_eq!(labels(&listed), ["widget/a", "gadget/c"]);
        assert_eq!(listed[0].tags, strings(&["ui", "bug"]));
        assert_eq!(listed[0].path.as_str(), "projects/p/widgets/a.md");
        assert_eq!(listed[0].content.entry("tags"), Some("tags: [ui, bug]"));
    }

    #[test]
    fn field_equality_reads_quoted_and_plain_scalars_alike() {
        let store = store_of(&[
            ("widgets/a.md", "---\nstatus: done\n---\n"),
            ("widgets/b.md", "---\nstatus: \"done\"\n---\n"),
            ("widgets/c.md", "---\nstatus: 'open'\n---\n"),
            ("widgets/d.md", "---\ntitle: none\n---\n"),
        ]);
        let query = DocQuery {
            fields: vec![equals("status", "done")],
            ..DocQuery::new("p")
        };
        assert_eq!(
            labels(&list(&registry(), &store, &query).unwrap()),
            ["widget/a", "widget/b"]
        );
    }

    #[test]
    fn every_field_predicate_must_hold() {
        let store = store_of(&[
            ("widgets/a.md", "---\nstatus: done\nn: 3\n---\n"),
            ("widgets/b.md", "---\nstatus: done\nn: 4\n---\n"),
        ]);
        let query = DocQuery {
            fields: vec![equals("status", "done"), equals("n", "3")],
            ..DocQuery::new("p")
        };
        assert_eq!(
            labels(&list(&registry(), &store, &query).unwrap()),
            ["widget/a"]
        );
    }

    #[test]
    fn a_non_scalar_field_never_matches() {
        let store = store_of(&[
            ("widgets/a.md", "---\nstatus: [done]\n---\n"),
            ("widgets/b.md", "---\nstatus: {done: done}\n---\n"),
            ("widgets/c.md", "---\nstatus:\n---\n"),
        ]);
        for value in ["done", "[done]", "", "~", "null"] {
            let query = DocQuery {
                fields: vec![equals("status", value)],
                ..DocQuery::new("p")
            };
            assert!(
                list(&registry(), &store, &query).unwrap().is_empty(),
                "{value}"
            );
        }
    }

    #[test]
    fn an_unknown_kind_reads_nothing() {
        let store = store_of(&[("widgets/a.md", "---\ntitle: A\n---\n")]);
        let query = DocQuery {
            kinds: strings(&["gizmo"]),
            ..DocQuery::new("p")
        };
        assert!(list(&registry(), &store, &query).unwrap().is_empty());
    }

    #[test]
    fn kinds_are_read_in_the_order_given() {
        let store = store_of(&[
            ("widgets/a.md", "---\ntitle: A\n---\n"),
            ("gadgets/b.md", "---\ntitle: B\n---\n"),
        ]);
        let query = DocQuery {
            kinds: strings(&["gadget", "widget"]),
            ..DocQuery::new("p")
        };
        assert_eq!(
            labels(&list(&registry(), &store, &query).unwrap()),
            ["gadget/b", "widget/a"]
        );
    }

    #[test]
    fn a_malformed_document_error_names_its_path() {
        let store = store_of(&[("gadgets/a.md", "---\ntitle: [unclosed\n---\n")]);
        let err = list(&registry(), &store, &DocQuery::new("p")).unwrap_err();
        assert!(matches!(err, Error::FrontmatterParse(_)), "{err}");
        assert!(err.to_string().contains("projects/p/gadgets/a.md"), "{err}");
    }

    #[test]
    fn a_view_check_refusal_fails_the_list() {
        let store = store_of(&[("widgets/a.md", "---\ntitle: refused\n---\n")]);
        let err = list(&registry(), &store, &DocQuery::new("p")).unwrap_err();
        assert!(matches!(err, Error::ViewRefused(_)), "{err}");
    }

    #[test]
    fn scalar_reads_the_first_entry_and_follows_aliases() {
        let doc = Doc::parse("---\nbase: &b open\nstatus: *b\ndup: 1\ndup: 2\nyes_no: yes\n---\n")
            .unwrap();
        assert_eq!(scalar(&doc, "status").unwrap().as_deref(), Some("open"));
        assert_eq!(scalar(&doc, "dup").unwrap().as_deref(), Some("1"));
        assert_eq!(scalar(&doc, "yes_no").unwrap().as_deref(), Some("yes"));
    }
}
