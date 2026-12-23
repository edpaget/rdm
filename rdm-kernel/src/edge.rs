//! The edge table: every link from a document, or from a place inside it,
//! to a target, read in bulk and filtered.
//!
//! An [`Edge`] runs from a [`DocRef`] to a [`Link`] — another document, a
//! source path or a commit — under a relation, and records where in the
//! source document it was written ([`Locator`]). [`document_edges`] reads
//! the edges of one document's text from three sources:
//!
//! - its markdown body: every `rdm:` link, under [`LINKS_TO`];
//! - its declared [reference fields](crate::kind::ReferenceField): each
//!   entry, an `rdm:` link or a bare value expanded through the field's
//!   relative template, under the field's own relation;
//! - every other frontmatter string, at any depth, that parses whole as an
//!   `rdm:` link, under [`REFERS_TO`], or under the relation of the
//!   [contributed reference field](crate::kind::ContributedField) it is in.
//!
//! A kind may declare [`Parts`](crate::kind::Parts): numbered
//! sub-documents in a frontmatter list, each with its own markdown body.
//! The links in a part's body are [`Locator::Part`] edges, and a link in
//! any other value inside a part carries the part's number too.
//!
//! [`EdgeTable::build`] reads the edges of every document of one project
//! over the registered kinds, and [`EdgeTable::read`] filters them with an
//! [`EdgeFilter`]. Nothing here knows any particular kind: the only names
//! it uses are the registry's reserved [`SRC`] and its two relations.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

use crate::error::{Error, Result};
use crate::frontmatter;
use crate::kind::{DocRef, Kind, KindRegistry, Parts, ReferenceField, SRC};
use crate::link::{self, Link};
use crate::markdown::{self, lines_before};
use crate::store::{RelPath, Store, read_listed};

/// The relation of a link written in a markdown body, a document's or a
/// part's.
pub const LINKS_TO: &str = "links-to";

/// The relation of an `rdm:` link written as a frontmatter value no
/// reference field, declared or contributed, holds.
pub const REFERS_TO: &str = "refers-to";

/// One link from a document, or from a place inside it, to its target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The document the link is written in.
    pub source: DocRef,
    /// What the link names: a document, one part of one, a source path or a
    /// commit, as written.
    pub target: Link,
    /// The relation: a declared or contributed reference field's,
    /// [`LINKS_TO`] or [`REFERS_TO`].
    pub rel: &'static str,
    /// Where in the source document the link is written.
    pub locator: Locator,
}

impl Edge {
    /// The target's kind: its document's kind, or [`SRC`] for a source path
    /// or a commit.
    #[must_use]
    pub fn target_kind(&self) -> &str {
        self.target.doc().map_or(SRC, DocRef::kind)
    }

    /// The top-level frontmatter key the link is written under, or `None`
    /// for a link in a body.
    #[must_use]
    pub fn field(&self) -> Option<&str> {
        match &self.locator {
            Locator::Field { path, .. } => path.field(),
            Locator::Body { .. } | Locator::Part { .. } => None,
        }
    }

    /// The number of the part the link is written in, or `None` when it is
    /// not inside a part.
    #[must_use]
    pub fn part(&self) -> Option<u32> {
        match &self.locator {
            Locator::Body { .. } => None,
            Locator::Part { number, .. } => Some(*number),
            Locator::Field { part, .. } => *part,
        }
    }
}

/// Where in its source document an [`Edge`] is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locator {
    /// A link in the document's markdown body.
    Body {
        /// The link's byte range within the body.
        byte_range: Range<usize>,
    },
    /// A link in the markdown body of a part.
    Part {
        /// The part's number.
        number: u32,
        /// The link's byte range within the part's body.
        byte_range: Range<usize>,
    },
    /// A frontmatter value.
    Field {
        /// Where the value sits in the frontmatter.
        path: FieldPath,
        /// The number of the part the value sits inside, if any.
        part: Option<u32>,
    },
}

/// The place of a value in a frontmatter: the keys and list indexes
/// leading to it from the top-level mapping.
///
/// # Examples
///
/// ```
/// use rdm_kernel::edge::{FieldPath, PathSegment};
///
/// let path = FieldPath::new(vec![
///     PathSegment::Key("notes".to_string()),
///     PathSegment::Index(0),
///     PathSegment::Key("see".to_string()),
/// ]);
/// assert_eq!(path.field(), Some("notes"));
/// assert_eq!(path.to_string(), "notes[0].see");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldPath(Vec<PathSegment>);

/// One step of a [`FieldPath`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSegment {
    /// A mapping key.
    Key(String),
    /// A list index, from 0.
    Index(usize),
}

impl FieldPath {
    /// The path made of `segments`.
    #[must_use]
    pub fn new(segments: Vec<PathSegment>) -> FieldPath {
        FieldPath(segments)
    }

    /// The path's segments, outermost first.
    #[must_use]
    pub fn segments(&self) -> &[PathSegment] {
        &self.0
    }

    /// The top-level key the path starts at, or `None` for a path that does
    /// not start at a key.
    #[must_use]
    pub fn field(&self) -> Option<&str> {
        match self.0.first() {
            Some(PathSegment::Key(key)) => Some(key),
            _ => None,
        }
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, segment) in self.0.iter().enumerate() {
            match segment {
                PathSegment::Key(key) if i == 0 => write!(f, "{key}")?,
                PathSegment::Key(key) => write!(f, ".{key}")?,
                PathSegment::Index(index) => write!(f, "[{index}]")?,
            }
        }
        Ok(())
    }
}

/// The edges of a markdown `body` of `source`: one [`Locator::Body`] edge
/// under [`LINKS_TO`] per `rdm:` link that parses against `registry`, in
/// byte order. A malformed link is not an edge.
///
/// # Examples
///
/// ```
/// use rdm_kernel::edge::{Locator, LINKS_TO, body_edges};
/// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
/// use rdm_kernel::link::Link;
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
/// let source = DocRef::new("widget", "a");
/// let edges = body_edges(&registry, &source, "See [b](rdm:widget/b) and [x](rdm:nope/x).");
/// assert_eq!(edges.len(), 1);
/// assert_eq!(edges[0].target, Link::Doc(DocRef::new("widget", "b")));
/// assert_eq!(edges[0].rel, LINKS_TO);
/// assert_eq!(edges[0].locator, Locator::Body { byte_range: 4..21 });
/// ```
#[must_use]
pub fn body_edges(registry: &KindRegistry, source: &DocRef, body: &str) -> Vec<Edge> {
    let (links, _diagnostics) = link::extract_links_in(registry, body);
    links
        .into_iter()
        .map(|(byte_range, target)| Edge {
            source: source.clone(),
            target,
            rel: LINKS_TO,
            locator: Locator::Body { byte_range },
        })
        .collect()
}

/// The edges of `text`, the stored markdown document `source`: its body's
/// edges first ([`body_edges`]), then its frontmatter's in file order, a
/// part's body edges at that part's place.
///
/// A frontmatter value is an edge when:
///
/// - it is a declared reference field's value, or an item directly in its
///   list: an `rdm:` link, or a bare value expanded through the field's
///   [relative template](ReferenceField::relative_ref) over `source`'s ID,
///   naming a registered kind and an ID matching it. The edge takes the
///   field's relation;
/// - it is the body of a part: each `rdm:` link in it is a
///   [`Locator::Part`] edge under [`LINKS_TO`];
/// - it is any other value and parses whole as an `rdm:` link: a
///   [`Locator::Field`] edge under [`REFERS_TO`] or, when it is in a
///   contributed reference field, at any depth, under that field's
///   relation. Text that only contains a link is not one.
///
/// # Errors
///
/// Returns [`Error::FrontmatterMissing`] if `text` has no frontmatter, or
/// [`Error::FrontmatterParse`] if the frontmatter is not YAML, its line
/// counted from the top of `text`.
pub fn document_edges(registry: &KindRegistry, source: &DocRef, text: &str) -> Result<Vec<Edge>> {
    let (yaml, body) = markdown::split_frontmatter(text)?;
    let scalars = frontmatter::scalars(yaml)
        .map_err(|err| Error::FrontmatterParse(err.after_lines(lines_before(text, yaml))))?;
    let mut edges = body_edges(registry, source, body);

    let kind = registry.kind(source.kind());
    let parts = kind.and_then(Kind::parts);
    let bindings = registry.id_bindings(source).unwrap_or_default();
    let bound: Vec<(&str, &str)> = bindings
        .iter()
        .map(|(var, value)| (*var, value.as_str()))
        .collect();
    let numbers = part_numbers(parts, &scalars);

    for scalar in scalars {
        let segments = scalar.path.segments();
        let part = match (parts, segments) {
            (Some(parts), [PathSegment::Key(field), PathSegment::Index(index), ..])
                if field == parts.field =>
            {
                numbers.get(index).copied()
            }
            _ => None,
        };
        if let (
            Some(kind),
            [PathSegment::Key(field)] | [PathSegment::Key(field), PathSegment::Index(_)],
        ) = (kind, segments)
            && let Some(reference) = kind.reference(field)
        {
            if let Some(target) = reference_link(registry, reference, &bound, &scalar.value) {
                edges.push(Edge {
                    source: source.clone(),
                    target,
                    rel: reference.rel,
                    locator: Locator::Field {
                        path: scalar.path,
                        part,
                    },
                });
            }
            continue;
        }
        if let (Some(parts), Some(number), [_, _, PathSegment::Key(key)]) = (parts, part, segments)
            && key == parts.body
        {
            let (links, _diagnostics) = link::extract_links_in(registry, &scalar.value);
            edges.extend(links.into_iter().map(|(byte_range, target)| Edge {
                source: source.clone(),
                target,
                rel: LINKS_TO,
                locator: Locator::Part { number, byte_range },
            }));
            continue;
        }
        if let Ok(target) = link::parse_in(registry, &scalar.value) {
            let contributed = match (kind, part, segments) {
                (Some(kind), None, [PathSegment::Key(field), ..]) => kind.contributed_field(field),
                _ => None,
            };
            let rel = contributed.and_then(|field| field.rel);
            edges.push(Edge {
                source: source.clone(),
                target,
                rel: rel.unwrap_or(REFERS_TO),
                locator: Locator::Field {
                    path: scalar.path,
                    part,
                },
            });
        }
    }
    Ok(edges)
}

/// The body of each part of `doc`, in file order, with its number: each
/// item of `parts`' list field whose `number` reads as a `u32`, with the
/// markdown its `body` key holds. A part with no body is left out.
///
/// It reads parts exactly as [`document_edges`] does.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] if the document's frontmatter is not
/// YAML.
///
/// # Examples
///
/// ```
/// use rdm_kernel::Doc;
/// use rdm_kernel::edge::part_bodies;
/// use rdm_kernel::kind::Parts;
///
/// let parts = Parts { field: "notes", name: "note", number: "n", body: "text", fragment: None };
/// let doc = Doc::parse("---\nnotes:\n- n: 2\n  text: Second.\n- n: x\n  text: Skipped.\n- n: 1\n---\n").unwrap();
/// assert_eq!(part_bodies(&parts, &doc).unwrap(), [(2, "Second.".to_string())]);
/// ```
pub fn part_bodies(parts: &Parts, doc: &crate::doc::Doc) -> Result<Vec<(u32, String)>> {
    let yaml = frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
    let scalars = frontmatter::scalars(&yaml).map_err(Error::FrontmatterParse)?;
    let numbers = part_numbers(Some(parts), &scalars);
    Ok(scalars
        .into_iter()
        .filter_map(|scalar| match scalar.path.segments() {
            [
                PathSegment::Key(field),
                PathSegment::Index(index),
                PathSegment::Key(key),
            ] if *field == parts.field && *key == parts.body => numbers
                .get(index)
                .map(|number| (*number, scalar.value.clone())),
            _ => None,
        })
        .collect())
}

/// Whether `doc` has a part numbered `number`: an item of `parts`' list
/// field whose `number` value reads as that `u32`, whether or not it has a
/// body.
///
/// It reads parts exactly as [`document_edges`] does.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] if the document's frontmatter is not
/// YAML.
///
/// # Examples
///
/// ```
/// use rdm_kernel::Doc;
/// use rdm_kernel::edge::has_part;
/// use rdm_kernel::kind::Parts;
///
/// let parts = Parts { field: "notes", name: "note", number: "n", body: "text", fragment: None };
/// let doc = Doc::parse("---\nnotes:\n- n: 2\n  text: Second.\n- n: 5\n---\n").unwrap();
/// assert!(has_part(&parts, &doc, 5).unwrap());
/// assert!(!has_part(&parts, &doc, 1).unwrap());
/// ```
pub fn has_part(parts: &Parts, doc: &crate::doc::Doc, number: u32) -> Result<bool> {
    let yaml = frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
    let scalars = frontmatter::scalars(&yaml).map_err(Error::FrontmatterParse)?;
    Ok(part_numbers(Some(parts), &scalars)
        .into_values()
        .any(|found| found == number))
}

/// The number of each item of `parts`' list field that is a part, by its
/// index: the item's `number` value, when it reads as a `u32`.
fn part_numbers(parts: Option<&Parts>, scalars: &[frontmatter::Scalar]) -> HashMap<usize, u32> {
    let Some(parts) = parts else {
        return HashMap::new();
    };
    scalars
        .iter()
        .filter_map(|scalar| match scalar.path.segments() {
            [
                PathSegment::Key(field),
                PathSegment::Index(index),
                PathSegment::Key(key),
            ] if field == parts.field && key == parts.number => scalar
                .value
                .parse::<u32>()
                .ok()
                .map(|number| (*index, number)),
            _ => None,
        })
        .collect()
}

/// The link a declared reference field's entry `value` makes in a document
/// whose ID binds `bound`, or `None` when it names nothing.
fn reference_link(
    registry: &KindRegistry,
    reference: &ReferenceField,
    bound: &[(&str, &str)],
    value: &str,
) -> Option<Link> {
    if value.starts_with("rdm:") {
        return link::parse_in(registry, value).ok();
    }
    let label = reference.relative_ref(bound, value)?;
    let (kind, id) = label.split_once('/')?;
    registry.doc_ref(kind, id).map(Link::Doc)
}

/// Every edge of one project's documents, in table order: kind by kind,
/// within a kind document by document in ID order, within a document as
/// [`document_edges`] gives them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EdgeTable {
    edges: Vec<Edge>,
}

impl EdgeTable {
    /// The table of `edges`, in the order given: what a caller that has them
    /// already — from a host, say — hands to a function that reads a table.
    #[must_use]
    pub fn from_edges(edges: Vec<Edge>) -> EdgeTable {
        EdgeTable { edges }
    }

    /// Reads the edges of every document of every kind registered on
    /// `registry` in project `project` of `store`, kinds in registration
    /// order. See [`build_for`](Self::build_for).
    ///
    /// # Errors
    ///
    /// As [`build_for`](Self::build_for).
    pub fn build(registry: &KindRegistry, store: &impl Store, project: &str) -> Result<EdgeTable> {
        let kinds: Vec<&str> = registry.kinds().map(Kind::name).collect();
        EdgeTable::build_for(registry, store, project, &kinds)
    }

    /// Reads the edges of the documents of `kinds`, in the order given, in
    /// project `project` of `store`. A name no kind is registered under
    /// reads nothing.
    ///
    /// It reads the documents [`DocumentEdges::list`] lists, each as
    /// [`DocumentEdges::read`] does. A document deleted while the table is
    /// read has no edges.
    ///
    /// # Errors
    ///
    /// Returns what [`DocumentEdges::list`] or [`Store::read`] returns, or
    /// the first error [`DocumentEdges::read`] returns.
    pub fn build_for(
        registry: &KindRegistry,
        store: &impl Store,
        project: &str,
        kinds: &[&str],
    ) -> Result<EdgeTable> {
        let mut edges = Vec::new();
        for document in DocumentEdges::list(registry, store, project, kinds)? {
            if let Some(text) = document.text(store)? {
                edges.extend(document.read(registry, &text)?);
            }
        }
        Ok(EdgeTable { edges })
    }

    /// The edges `filter` matches, in table order.
    #[must_use]
    pub fn read(&self, filter: &EdgeFilter) -> Vec<&Edge> {
        self.edges
            .iter()
            .filter(|edge| filter.matches(edge))
            .collect()
    }

    /// Every edge, in table order.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
}

/// One document an [`EdgeTable`] is read from: the unit a table is put
/// together from, and a caller that keeps one reads again when the document
/// changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentEdges {
    path: RelPath,
    source: DocRef,
}

impl DocumentEdges {
    /// The documents of `kinds`, in the order given, in project `project` of
    /// `store`: those [`KindRegistry::enumerate`] finds in each kind's
    /// first-declared layout — its primary one — with `{project}` bound to
    /// `project`, in ID order. A name no kind is registered under lists
    /// nothing.
    ///
    /// # Errors
    ///
    /// Returns what [`KindRegistry::enumerate`] returns.
    pub fn list(
        registry: &KindRegistry,
        store: &impl Store,
        project: &str,
        kinds: &[&str],
    ) -> Result<Vec<DocumentEdges>> {
        let mut documents = Vec::new();
        for name in kinds {
            let Some(layout) = registry.kind(name).and_then(|kind| kind.layouts().first()) else {
                continue;
            };
            let mut found =
                registry.enumerate(store, name, Some(layout.name), &[("project", project)])?;
            found.sort_by(|a, b| a.at.id().cmp(b.at.id()));
            documents.extend(found.into_iter().map(|doc| DocumentEdges {
                source: doc.at.doc_ref(),
                path: doc.path,
            }));
        }
        Ok(documents)
    }

    /// Where the document is.
    #[must_use]
    pub fn path(&self) -> &RelPath {
        &self.path
    }

    /// The document's text in `store`, or `None` when it has been deleted
    /// since it was listed.
    ///
    /// # Errors
    ///
    /// What [`Store::read`] returns for any other reason.
    pub fn text(&self, store: &impl Store) -> Result<Option<String>> {
        read_listed(store, &self.path)
    }

    /// The edges of the document, whose text is `text`, as
    /// [`document_edges`] reads them, once its kind's
    /// [`view_check`](crate::kind::KindSpec::view_check), when it declares
    /// one, accepts the text.
    ///
    /// # Errors
    ///
    /// Returns the error the view check returns, or what [`document_edges`]
    /// returns, a [`Error::FrontmatterParse`] naming the document's path.
    pub fn read(&self, registry: &KindRegistry, text: &str) -> Result<Vec<Edge>> {
        let kind = registry.kind(self.source.kind());
        if let Some(check) = kind.and_then(Kind::view_check) {
            check(&self.path, text)?;
        }
        document_edges(registry, &self.source, text).map_err(|err| match err {
            Error::FrontmatterParse(problem) => {
                Error::FrontmatterParse(problem.in_document(self.path.as_str()))
            }
            other => other,
        })
    }
}

/// Which edges an [`EdgeTable::read`] returns.
///
/// Each builder call adds one accepted value to its dimension. A dimension
/// with no values accepts every edge; values within a dimension are OR'd,
/// and dimensions are AND'd. A [`field`](Self::field) value matches only a
/// [`Locator::Field`] edge under that top-level key, so a field filter never
/// returns a body or part edge; a [`target_kind`](Self::target_kind) of
/// [`SRC`] selects source-path and commit edges.
///
/// # Examples
///
/// ```
/// use rdm_kernel::edge::{Edge, EdgeFilter, Locator, LINKS_TO, REFERS_TO};
/// use rdm_kernel::kind::DocRef;
/// use rdm_kernel::link::Link;
///
/// let edge = Edge {
///     source: DocRef::new("widget", "a"),
///     target: Link::Commit { rev: "abc1234".to_string() },
///     rel: LINKS_TO,
///     locator: Locator::Body { byte_range: 0..10 },
/// };
/// assert!(EdgeFilter::new().matches(&edge));
/// assert!(EdgeFilter::new().target_kind("src").rel(LINKS_TO).matches(&edge));
/// assert!(EdgeFilter::new().rel(REFERS_TO).rel(LINKS_TO).matches(&edge));
/// assert!(!EdgeFilter::new().source_kind("gadget").matches(&edge));
/// assert!(!EdgeFilter::new().field("see").matches(&edge));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct EdgeFilter {
    source_kinds: Vec<String>,
    target_kinds: Vec<String>,
    rels: Vec<String>,
    fields: Vec<String>,
}

impl EdgeFilter {
    /// A filter accepting every edge.
    #[must_use]
    pub fn new() -> EdgeFilter {
        EdgeFilter::default()
    }

    /// Also accepts edges whose source is of kind `kind`.
    #[must_use]
    pub fn source_kind(mut self, kind: impl Into<String>) -> EdgeFilter {
        self.source_kinds.push(kind.into());
        self
    }

    /// Also accepts edges whose [target kind](Edge::target_kind) is `kind`.
    #[must_use]
    pub fn target_kind(mut self, kind: impl Into<String>) -> EdgeFilter {
        self.target_kinds.push(kind.into());
        self
    }

    /// Also accepts edges under relation `rel`.
    #[must_use]
    pub fn rel(mut self, rel: impl Into<String>) -> EdgeFilter {
        self.rels.push(rel.into());
        self
    }

    /// Also accepts frontmatter edges under top-level key `field`.
    #[must_use]
    pub fn field(mut self, field: impl Into<String>) -> EdgeFilter {
        self.fields.push(field.into());
        self
    }

    /// Whether the filter accepts `edge`.
    #[must_use]
    pub fn matches(&self, edge: &Edge) -> bool {
        let accepts = |values: &[String], value: Option<&str>| {
            values.is_empty() || value.is_some_and(|value| values.iter().any(|v| v == value))
        };
        accepts(&self.source_kinds, Some(edge.source.kind()))
            && accepts(&self.target_kinds, Some(edge.target_kind()))
            && accepts(&self.rels, Some(edge.rel))
            && accepts(&self.fields, edge.field())
    }
}
