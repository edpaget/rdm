//! Resolution of parsed [`Link`]s and backlink discovery.
//!
//! [`crate::link::extract_links`] finds `rdm:` links inside a markdown body;
//! this module turns each parsed [`Link`] into something a consumer can act
//! on ([`Resolved`]), and inverts the relationship — given a plan item,
//! finds every document that references it ([`backlinks`]), and given a
//! code location, every document and review comment annotating it
//! ([`code_annotations`]). Both inversions are answered from the
//! [edge table](crate::edge::EdgeTable) ([`project_edges`] is the whole
//! table); `rdm link check` ([`check_project`]) still walks bodies, since
//! it reports the links that do not parse.
//!
//! Every operation runs over the [`KindRegistry`] it is given and names no
//! kind: a kind's own pieces arrive through its registration — its parts,
//! its reference keys, its commit role, its reference fields' backlink
//! roles (see [`crate::kind`]) — and through the hooks registered beside it
//! in [`crate::kind_links`] (structural commit references, code anchors, its
//! not-found error).

use std::collections::HashMap;
use std::ops::Range;

use crate::edge::{Edge, EdgeFilter, EdgeTable, LINKS_TO, Locator};
use crate::error::{Error, Result};
use crate::kernel::Doc;
use crate::kind::{Backlink, DocRef, Found, Kind, KindRegistry, SRC};
use crate::kind_links::TargetLevel;
use crate::kind_links::{AnnotationQuery, PartAnnotation, link_hooks};
use crate::link::Link;
use crate::model::Project;
use crate::source::{
    Presence, SourceObjectKind, SourceObjectLookup, SourceRepo, commit_presence, path_presence,
};
use crate::store::Store;
use serde::Serialize;

/// The outcome of resolving a [`Link`] against a project's store — what a
/// consumer (CLI/server) needs to act on it.
///
/// Produced by [`crate::ops::links::resolve_link`] and its narrower
/// [`crate::ops::links::resolve_item_link`] /
/// [`crate::ops::links::resolve_code_link`] entry points.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Resolved {
    /// A resolved item reference.
    Item {
        /// The document reference that was resolved.
        target: DocRef,
        /// Whether the target currently exists in the store. `false` for a
        /// dangling reference (never an error — see
        /// [`crate::ops::links::resolve_item_link`]'s doc comment).
        exists: bool,
    },
    /// A resolved code reference.
    Code {
        /// Path to the file, relative to the source repository root.
        path: String,
        /// The resolved revision, per the precedence documented on
        /// [`crate::ops::links::resolve_code_link`]. `None` when neither an
        /// explicit `@rev` nor a stamped commit was available (the web URL,
        /// if any, then falls back further to the project's default branch).
        rev: Option<String>,
        /// The line range carried over from the link, unvalidated.
        lines: Option<(u32, Option<u32>)>,
        /// The GitHub-style web URL for this reference, or `None` when the
        /// project has no `source` configured.
        web_url: Option<String>,
    },
    /// A resolved commit reference (`rdm:src@<sha>`).
    Commit {
        /// The commit SHA exactly as the link wrote it.
        rev: String,
        /// The GitHub-style `/commit/<sha>` web URL, or `None` when the
        /// project has no `source` configured.
        web_url: Option<String>,
    },
    /// A link that could not be resolved for a reason other than "the
    /// target doesn't exist" (that case is [`Resolved::Item`] with
    /// `exists: false`): a document reference whose kind the registry
    /// resolved against does not register, so it has no path to look for.
    Broken {
        /// Why resolution could not proceed.
        reason: String,
    },
}

/// What `rdm backlinks` searches for references to: a plan item, a commit
/// in the project's source repository, or a source path.
///
/// This is the backlinks target's single home. An item is answered by the
/// store-only [`crate::ops::links::backlinks`]; a commit or a path is a code
/// location, answered by [`crate::ops::links::code_annotations`], which also
/// reads the source repository. The enum stays `#[non_exhaustive]` so a
/// further target kind is not a breaking change for downstream matchers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BacklinkTarget {
    /// A plan-repo document (`roadmap/…`, `phase/…`, `task/…`, `plan/…`).
    Item(DocRef),
    /// A source-repository commit, as named by an `rdm:src@<sha>` link —
    /// abbreviated or full, exactly as the caller wrote it.
    Commit {
        /// The commit SHA as given (7–64 hex characters).
        rev: String,
    },
    /// A source path, optionally at a revision, optionally a line range —
    /// the `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` grammar, reused verbatim.
    ///
    /// A missing `rev` or `lines` means "no narrowing": any revision, and
    /// the whole file.
    Code {
        /// Repo-relative path, normalized by
        /// [`crate::paths::normalize_source_path`].
        path: String,
        /// Revision (SHA, branch or tag) to narrow to, as written.
        rev: Option<String>,
        /// Line range to narrow to: `(start, None)` for a single line,
        /// `(start, Some(end))` for an inclusive range.
        lines: Option<(u32, Option<u32>)>,
    },
}

impl From<DocRef> for BacklinkTarget {
    fn from(doc: DocRef) -> Self {
        BacklinkTarget::Item(doc)
    }
}

impl BacklinkTarget {
    /// A human label for the target: [`DocRef::label`] for a document
    /// (`task/<slug>`, …), `src@<rev>` for a commit, and
    /// `src/<path>[@<rev>][#L<a>[-L<b>]]` for a path — each the same
    /// reference syntax `rdm backlinks` accepts.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            BacklinkTarget::Item(doc) => doc.label(),
            BacklinkTarget::Commit { rev } => format!("src@{rev}"),
            BacklinkTarget::Code { path, rev, lines } => {
                let link = Link::Code {
                    path: path.clone(),
                    rev: rev.clone(),
                    lines: *lines,
                }
                .to_string();
                link.strip_prefix("rdm:").unwrap_or(&link).to_string()
            }
        }
    }
}

/// A document that references a [`BacklinkTarget`], found by
/// [`crate::ops::links::backlinks`] or
/// [`crate::ops::links::code_annotations`], or the document a `link check`
/// finding is in: a document, or one numbered part of it (a review's
/// comment).
///
/// It is spelled from the kind registry it was built over
/// ([`ReferringDoc::new`]): in JSON as `kind`, then each of the kind's ID
/// variables under its [reference key](crate::kind::Roles::ref_keys) (a
/// task's `slug`, a phase's `roadmap` and `stem`, a review's `id`), then,
/// for a kind with parts, the part's number under the
/// [part name](crate::kind::Parts::name) (`comment`), `null` for the
/// document itself. Referring documents order by their kind's registration
/// order, then their ID values in template order, then their part.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::builtin;
/// use rdm_core::kind::DocRef;
/// use rdm_core::ops::links::ReferringDoc;
///
/// let doc = DocRef::new("phase", "auth/phase-1-core");
/// let phase = ReferringDoc::new(builtin(), &doc, None).unwrap();
/// assert_eq!(phase.label(), "phase/auth/phase-1-core");
/// assert_eq!(
///     serde_json::to_value(&phase).unwrap(),
///     serde_json::json!({"kind": "phase", "roadmap": "auth", "stem": "phase-1-core"})
/// );
/// let comment = ReferringDoc::new(builtin(), &DocRef::new("review", "r1"), Some(2)).unwrap();
/// assert_eq!(comment.label(), "review/r1#comment-2");
/// assert_eq!(comment.binding("id"), Some("r1"));
/// assert!(ReferringDoc::new(builtin(), &DocRef::new("nope", "x"), None).is_none());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferringDoc {
    /// The document.
    doc: DocRef,
    /// The part of it, if one.
    part: Option<u32>,
    /// The kind's place in its registry's registration order.
    index: usize,
    /// Each ID variable's value under its reference key, in template order.
    bindings: Vec<(&'static str, String)>,
    /// The kind's part name, when the kind has parts.
    part_name: Option<&'static str>,
}

impl ReferringDoc {
    /// The referring document `doc`, or its part `part`, as `kinds`
    /// registers its kind; `None` when its kind is not registered or its ID
    /// does not match the kind's ID template.
    #[must_use]
    pub fn new(kinds: &KindRegistry, doc: &DocRef, part: Option<u32>) -> Option<ReferringDoc> {
        let (index, kind) = kinds
            .kinds()
            .enumerate()
            .find(|(_, kind)| kind.name() == doc.kind())?;
        let roles = kind.roles();
        let bindings = kind
            .bind_id(doc.id())?
            .into_iter()
            .enumerate()
            .map(|(i, (var, value))| (roles.ref_key(i, var), value))
            .collect();
        Some(ReferringDoc {
            doc: doc.clone(),
            part,
            index,
            bindings,
            part_name: kind.parts().map(|parts| parts.name),
        })
    }

    /// The document.
    #[must_use]
    pub fn doc(&self) -> &DocRef {
        &self.doc
    }

    /// The number of the part the reference is in, or `None` for the
    /// document itself.
    #[must_use]
    pub fn part(&self) -> Option<u32> {
        self.part
    }

    /// The value of the ID variable spelled under reference key `key`.
    #[must_use]
    pub fn binding(&self, key: &str) -> Option<&str> {
        self.bindings
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, value)| value.as_str())
    }

    /// The label `<kind>/<id>`, then `#<part name>-<n>` for a part.
    #[must_use]
    pub fn label(&self) -> String {
        match (self.part, self.part_name) {
            (Some(n), Some(name)) => format!("{}#{name}-{n}", self.doc.label()),
            _ => self.doc.label(),
        }
    }
}

impl PartialOrd for ReferringDoc {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ReferringDoc {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let values = |doc: &ReferringDoc| {
            doc.bindings
                .iter()
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>()
        };
        self.index
            .cmp(&other.index)
            .then_with(|| self.doc.kind().cmp(other.doc.kind()))
            .then_with(|| values(self).cmp(&values(other)))
            .then_with(|| self.part.cmp(&other.part))
    }
}

impl Serialize for ReferringDoc {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("kind", self.doc.kind())?;
        for (key, value) in &self.bindings {
            map.serialize_entry(key, value)?;
        }
        if let Some(name) = self.part_name {
            map.serialize_entry(name, &self.part)?;
        }
        map.end()
    }
}

/// One reference to a target found while scanning a project for backlinks.
///
/// Ordered (via [`ReferringDoc`]'s [`Ord`]) by document kind, in
/// registration order (roadmap < phase < task < plan < review), then by the
/// document's own identity (slug/id, and comment index within a review), then — as a tiebreaker within the
/// very same document — body links by their byte offset, and frontmatter
/// references after them by field name, so output is deterministic across
/// runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BacklinkEntry {
    /// The document the reference was found in.
    pub document: ReferringDoc,
    /// Where in that document the reference lives, and how it got there.
    pub reference: BacklinkRef,
}

/// The provenance of one reference (a backlink, a code annotation, or a
/// `link check` finding): an `rdm:` link written in a document's markdown
/// body, a structural reference carried in its frontmatter, or a review
/// comment's own anchor.
///
/// Frontmatter references (a plan's `implements`, a change review's
/// `implements`, and a change review's `head`/`base`/`applied_commit`
/// commits) are just as real as body links but have no byte range —
/// modeling them as a variant rather than a synthetic `0..0` range keeps
/// consumers from rendering a meaningless offset. The same holds for
/// [`BacklinkRef::Anchor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "via_kind", rename_all = "kebab-case")]
pub enum BacklinkRef {
    /// An `rdm:` link found in the document's markdown body.
    Body {
        /// The byte range of the link within that body.
        byte_range: Range<usize>,
    },
    /// A reference carried in the document's frontmatter.
    Field {
        /// The frontmatter field name (`"implements"`, or a change review's
        /// `"head"`, `"base"`, or `"applied_commit"`).
        field: &'static str,
        /// The intermediate document this reference was reached *through*,
        /// for a transitive backlink. `None` for a direct one.
        via: Option<DocRef>,
    },
    /// The review comment's own anchor, i.e. its coarsest true target (see
    /// [`crate::comment_target::comment_target`]). Only a code annotation
    /// ([`CodeAnnotation`]) carries it; it is distinct from an `rdm:src`
    /// link written in that comment's body, and both can occur on one
    /// comment as two entries.
    Anchor,
}

impl BacklinkRef {
    /// The byte range of a body link, or `None` for a frontmatter reference
    /// or an anchor.
    #[must_use]
    pub fn byte_range(&self) -> Option<Range<usize>> {
        match self {
            BacklinkRef::Body { byte_range } => Some(byte_range.clone()),
            BacklinkRef::Field { .. } | BacklinkRef::Anchor => None,
        }
    }

    /// A stable sort key within one document: body links order by their
    /// offset and precede frontmatter references, which order by field name
    /// then by the `via` document's label; an anchor comes last.
    #[must_use]
    pub fn sort_key(&self) -> (usize, usize, String, String) {
        match self {
            BacklinkRef::Body { byte_range } => (0, byte_range.start, String::new(), String::new()),
            BacklinkRef::Field { field, via } => (
                1,
                0,
                (*field).to_string(),
                via.as_ref().map(DocRef::label).unwrap_or_default(),
            ),
            BacklinkRef::Anchor => (2, 0, String::new(), String::new()),
        }
    }
}

impl BacklinkEntry {
    /// The byte range of a body link, or `None` for a frontmatter
    /// reference — see [`BacklinkRef::byte_range`].
    #[must_use]
    pub fn byte_range(&self) -> Option<Range<usize>> {
        self.reference.byte_range()
    }

    /// A stable sort key within one document — see
    /// [`BacklinkRef::sort_key`].
    #[must_use]
    pub fn sort_key(&self) -> (usize, usize, String, String) {
        self.reference.sort_key()
    }
}

/// One document or review comment annotating a code location, found by
/// [`crate::ops::links::code_annotations`].
///
/// The level, reason and unverified fields reuse
/// [`crate::comment_target`]'s vocabulary, so a document link and a review
/// comment's anchor are described in the same terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeAnnotation {
    /// The document (or review comment) that annotates the location.
    pub document: ReferringDoc,
    /// Where in that document: a body link ([`BacklinkRef::Body`]), a
    /// change review's structural commit field ([`BacklinkRef::Field`]), or
    /// a review comment's own anchor ([`BacklinkRef::Anchor`]).
    pub reference: BacklinkRef,
    /// The code location it annotates, always a resolvable `rdm:src` link.
    /// A document link carries the revision it resolves at (its own `@rev`,
    /// else its document's stamped commit), or none when it is floating.
    pub link: Link,
    /// How specific the annotation is: [`TargetLevel::Range`],
    /// [`TargetLevel::File`] or [`TargetLevel::Commit`] — never
    /// [`TargetLevel::PlanItem`].
    ///
    /// [`TargetLevel::Range`]: crate::kind_links::TargetLevel::Range
    /// [`TargetLevel::File`]: crate::kind_links::TargetLevel::File
    /// [`TargetLevel::Commit`]: crate::kind_links::TargetLevel::Commit
    /// [`TargetLevel::PlanItem`]: crate::kind_links::TargetLevel::PlanItem
    pub level: crate::kind_links::TargetLevel,
    /// Why a review comment's target is coarser than an intact anchor;
    /// `None` for an intact anchor and for every document link.
    pub reason: Option<crate::kind_links::TargetReason>,
    /// `true` when the comment's rung was chosen fail-open because the
    /// source repository could not say whether its path exists at the head.
    pub unverified: bool,
}

/// Resolves a document reference (`rdm:roadmap/...`, `rdm:phase/...`,
/// `rdm:task/...`, `rdm:plan/...`, or any other kind `kinds` registers)
/// against the store.
///
/// Existence is a direct [`Store::exists`] check of the path
/// [`item_ref_path`] gives — except that an ID value written in the form of
/// one of its kind's aliases (a phase's bare number) is first resolved to
/// the value it stands for ([`KindRegistry::resolve_alias`]), matching
/// `rdm phase show`/`update`'s own lookup convention.
///
/// A target that does not exist — including a *renamed* target: this store
/// has no redirect/alias mechanism, so a rename is indistinguishable from a
/// deletion — resolves to `Resolved::Item { exists: false, .. }`, never an
/// error. This is a deliberate, permanent contract: a dangling link is
/// normal (the author renamed or deleted the thing it pointed at), not
/// exceptional, so callers that want to warn about it inspect `exists`
/// themselves rather than handling an `Err`. A reference to a kind `kinds`
/// does not register resolves to [`Resolved::Broken`].
///
/// # Errors
///
/// Returns an error only for a genuine store failure while resolving an
/// aliased ID value — e.g. [`crate::error::Error::Io`] if a directory
/// cannot be listed, or the error loading a document along the way would
/// raise when its kind's typed view refuses it — or
/// [`crate::error::Error::InvalidPath`] when the reference's ID makes no
/// valid path. An alias that matches no document is *not* one of these
/// errors — it folds into `exists: false` per the contract above.
pub fn resolve_item_link(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<Resolved> {
    let path = match item_ref_path(kinds, store, project, target) {
        Ok(path) => path,
        Err(err @ Error::UnregisteredKind(_)) => {
            return Ok(Resolved::Broken {
                reason: err.to_string(),
            });
        }
        Err(err) => return Err(err),
    };
    let (_, found) = resolve_aliases(kinds, store, project, target)?;
    Ok(Resolved::Item {
        target: target.clone(),
        exists: found && store.exists(&path),
    })
}

/// `doc` with each ID value written in the form of one of its kind's
/// aliases resolved, through [`KindRegistry::resolve_alias`] in the kind's
/// primary layout, to the value it stands for, and whether every such value
/// resolved. A value that resolves to nothing is kept as written, so the
/// reference simply names no document — the leniency [`resolve_item_link`]
/// has always applied. A reference whose kind is not registered, or whose
/// ID does not match its kind's ID template, is returned unchanged.
///
/// Shared by [`resolve_item_link`] (existence), [`item_ref_path`] (path
/// lookup), backlinks' reference normalization and [`load_document_body`]
/// so alias resolution lives in one place.
///
/// # Errors
///
/// Propagates [`KindRegistry::resolve_alias`]'s errors: a store failure, or
/// a document of the kind its typed view refuses.
fn resolve_aliases(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    doc: &DocRef,
) -> Result<(DocRef, bool)> {
    let Some(kind) = kinds.kind(doc.kind()) else {
        return Ok((doc.clone(), true));
    };
    let Some(mut bindings) = kind.bind_id(doc.id()) else {
        return Ok((doc.clone(), true));
    };
    let Some(layout) = kind.layouts().first() else {
        return Ok((doc.clone(), true));
    };
    let mut found = true;
    for index in 0..bindings.len() {
        let (var, value) = bindings[index].clone();
        if kind.alias_for(var, &value).is_none() {
            continue;
        }
        let resolved = {
            let mut bound: Vec<(&str, &str)> = vec![("project", project)];
            bound.extend(
                bindings
                    .iter()
                    .filter(|(other, _)| *other != var)
                    .map(|(other, value)| (*other, value.as_str())),
            );
            kinds.resolve_alias(store, kind.name(), layout.name, &bound, var, &value)?
        };
        match resolved {
            Some(resolved) => bindings[index].1 = resolved,
            None => found = false,
        }
    }
    let pairs: Vec<(&str, &str)> = bindings
        .iter()
        .map(|(var, value)| (*var, value.as_str()))
        .collect();
    let id = kind
        .render_id(&pairs)
        .unwrap_or_else(|| doc.id().to_string());
    Ok((DocRef::new(kind.name(), id), found))
}

/// Computes the plan-repo-relative path a [`DocRef`] names — the single
/// authoritative implementation of "what path does this reference resolve
/// to", shared by [`resolve_item_link`]'s own existence check and any
/// caller that additionally wants the path itself (`rdm-cli`'s `link
/// resolve`/`link list`, which pass it through to
/// [`crate::json::resolved_to_json`] since
/// [`Resolved::Item`](crate::ops::links::Resolved::Item) doesn't carry one — see
/// that type's doc comment).
///
/// An aliased ID value (a phase's bare number) is resolved first (see
/// [`resolve_item_link`]); the path is then that of the kind's
/// first-declared layout in `kinds` (see
/// [`crate::kind::KindRegistry::doc_path`]).
///
/// This does not check whether the resulting path exists — see
/// [`resolve_item_link`] for that. An alias that matches no document is
/// never an error: resolution falls back to the value exactly as written,
/// mirroring `resolve_item_link`'s never-errors-on-dangling contract, so the
/// returned path may not correspond to any real file.
///
/// # Errors
///
/// Propagates a store failure or a refused document met while resolving an
/// aliased ID value. Returns [`crate::error::Error::UnregisteredKind`] when
/// `target` names a kind `kinds` does not register, and
/// [`crate::error::Error::InvalidPath`] when its ID makes no valid path.
pub fn item_ref_path(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<crate::store::RelPath> {
    if kinds.kind(target.kind()).is_none() {
        return Err(Error::UnregisteredKind(target.label()));
    }
    let (resolved, _) = resolve_aliases(kinds, store, project, target)?;
    kinds
        .doc_path(&resolved, project)
        .ok_or_else(|| Error::InvalidPath(target.label()))
}

/// Builds a GitHub-style web URL for a source location.
///
/// `repo` may or may not end with a trailing `/` — exactly one is trimmed
/// before appending `/blob/{rev}/{path}`, so
/// `https://github.com/org/repo` and `https://github.com/org/repo/` produce
/// byte-identical output. `lines` appends a `#L<start>[-L<end>]` fragment in
/// GitHub's own format (1-based, inclusive): omitted when `lines` is
/// `None`, `#L<start>` (not `#L<start>-L<start>`) when the range's start and
/// end are equal, `#L<start>-L<end>` otherwise.
#[must_use]
pub fn build_web_url(
    repo: &str,
    rev: &str,
    path: &str,
    lines: Option<(u32, Option<u32>)>,
) -> String {
    let repo = repo.strip_suffix('/').unwrap_or(repo);
    let mut url = format!("{repo}/blob/{rev}/{path}");
    if let Some((start, end)) = lines {
        match end {
            Some(end) if end != start => url.push_str(&format!("#L{start}-L{end}")),
            _ => url.push_str(&format!("#L{start}")),
        }
    }
    url
}

/// Resolves a code reference (`rdm:src/...`) against a project's `source`
/// configuration.
///
/// Revision precedence, most to least specific: an explicit `@<rev>` on the
/// link wins; otherwise the containing phase/task's stamped `commit`
/// (`containing_commit`, which the caller — the ops-layer function that
/// already has that `Phase`/`Task` loaded — passes in); otherwise `None`.
///
/// Deliberately **not** in this chain: `review_sha`. It is also present on
/// `Phase`/`Task`, but it stamps the source-repo HEAD at the moment the item
/// entered `needs-review` — a different, possibly-superseded lifecycle
/// event from `commit` (the SHA that actually landed). Falling back to it
/// would point a resolved code link at a snapshot that may no longer be
/// reachable from the item's real landed history.
///
/// `web_url` is built from `project.source` (see
/// [`crate::model::Source`]) — deliberately distinct from, and never
/// reading, [`crate::config::Config`]'s unrelated plan-repo-wide
/// `default_branch` field (that one is the review/land base, one value per
/// plan repo; this one is per-project, for
/// `rdm:src/` resolution). When `project.source` is `None`, `web_url` is
/// `None` unconditionally. When it is `Some`, a URL is always built: using
/// the resolved `rev` above when `Some`, else `project.source`'s own
/// `default_branch`, else the hardcoded literal `"main"` — a pragmatic
/// default for a project that configured a `source.repo` but never set a
/// `default_branch`, documented here as a planning decision rather than
/// derived from anywhere else.
///
/// # Errors
///
/// Does not fail today — path/rev validity is out of scope here: this
/// resolves from `project.source` alone and reads no repository. Verifying a
/// path against a source repository is [`verify_source_links`]'s job, when a
/// caller hands it a [`SourceRepo`]. Returns [`Result`] for API symmetry with
/// [`resolve_item_link`]/[`resolve_link`] and so a future validating
/// variant is a non-breaking change.
#[allow(clippy::unnecessary_wraps)]
pub fn resolve_code_link(
    project: &Project,
    containing_commit: Option<&str>,
    path: &str,
    explicit_rev: Option<&str>,
    lines: Option<(u32, Option<u32>)>,
) -> Result<Resolved> {
    let rev = explicit_rev
        .map(String::from)
        .or_else(|| containing_commit.map(String::from));
    let web_url = project.source.as_ref().map(|source| {
        let rev_or_default = rev
            .clone()
            .or_else(|| source.default_branch.clone())
            .unwrap_or_else(|| "main".to_string());
        build_web_url(&source.repo, &rev_or_default, path, lines)
    });
    Ok(Resolved::Code {
        path: path.to_string(),
        rev,
        lines,
        web_url,
    })
}

/// Builds a GitHub-style web URL for a whole commit: `{repo}/commit/{rev}`.
///
/// Exactly one trailing `/` on `repo` is trimmed first, matching
/// [`build_web_url`], so both spellings of a repo URL produce identical
/// output.
#[must_use]
pub fn build_commit_web_url(repo: &str, rev: &str) -> String {
    let repo = repo.strip_suffix('/').unwrap_or(repo);
    format!("{repo}/commit/{rev}")
}

/// Resolves a commit reference (`rdm:src@<sha>`) against a project's
/// `source` configuration.
///
/// The revision is mandatory in the link, so — unlike
/// [`resolve_code_link`] — there is no precedence chain and no
/// `containing_commit` fallback. `web_url` is
/// [`build_commit_web_url`] over `project.source.repo`, or `None` when the
/// project has no `source` configured.
///
/// Like [`resolve_code_link`], this reads no repository: whether the commit
/// actually exists is verified by [`verify_source_links`] when a caller hands
/// it a [`SourceRepo`], which records a miss in
/// [`LinkCheckReport::unresolved_commits`].
///
/// # Errors
///
/// Does not fail today; returns [`Result`] for symmetry with
/// [`resolve_code_link`] and so a future validating variant is a
/// non-breaking change.
#[allow(clippy::unnecessary_wraps)]
pub fn resolve_commit_link(project: &Project, rev: &str) -> Result<Resolved> {
    let web_url = project
        .source
        .as_ref()
        .map(|source| build_commit_web_url(&source.repo, rev));
    Ok(Resolved::Commit {
        rev: rev.to_string(),
        web_url,
    })
}

/// Resolves any [`Link`] — item, code, or commit — against the store. The single
/// entry point later CLI/server phases dispatch through regardless of
/// link kind.
///
/// `containing_commit` is the stamped `commit` of the document the link was
/// found in (a `Phase` or `Task`'s `commit` field), used only for
/// [`Link::Code`]'s rev-default precedence — see [`resolve_code_link`]; a
/// [`Link::Commit`] ignores it. Pass
/// `None` for links found in a roadmap body or a review, neither of which
/// carries a stamped commit.
///
/// # Errors
///
/// For [`Link::Doc`], delegates to [`resolve_item_link`] — see its `#
/// Errors`. For [`Link::Code`], the project's `source` config must be loaded
/// first (to build a `web_url`) via [`crate::io::load_project`], which can
/// return [`crate::error::Error::ProjectNotFound`] if `project` doesn't
/// exist, [`crate::error::Error::Io`] if the project file cannot be read, or
/// [`crate::error::Error::FrontmatterMissing`]/
/// [`crate::error::Error::FrontmatterParse`] if its frontmatter is invalid —
/// all propagated unmodified via `?`; otherwise see [`resolve_code_link`],
/// which does not fail today. [`Link::Commit`] loads the project the same
/// way (same errors), then delegates to [`resolve_commit_link`], which does
/// not fail today.
pub fn resolve_link(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    containing_commit: Option<&str>,
    link: &Link,
) -> Result<Resolved> {
    match link {
        Link::Doc(target) => resolve_item_link(kinds, store, project, target),
        Link::Code { path, rev, lines } => {
            let project_doc = crate::io::load_project(store, project)?;
            resolve_code_link(
                &project_doc.frontmatter,
                containing_commit,
                path,
                rev.as_deref(),
                *lines,
            )
        }
        Link::Commit { rev } => {
            let project_doc = crate::io::load_project(store, project)?;
            resolve_commit_link(&project_doc.frontmatter, rev)
        }
    }
}

/// Scans every document of every kind `kinds` registers in `project` (and
/// each part of one, such as a review's comments) for references to
/// `target`, returning one [`BacklinkEntry`] per occurrence.
///
/// The two target kinds search different things:
///
/// - [`BacklinkTarget::Item`]: `rdm:` item links in every body and part,
///   plus the entries of every reference field whose kind declares it
///   [listed in backlinks](crate::kind::Backlink) (a plan's or a change
///   review's `implements`), plus one transitive hop through a waypoint
///   field's referrer (a plan) — see [`item_backlinks`].
/// - [`BacklinkTarget::Commit`]: `rdm:src@<sha>` commit links in every body
///   ([`BacklinkRef::Body`]), plus each structural source-commit reference
///   a kind's [`CommitRefs`](crate::kind_links::CommitRefs) hook reports — a
///   `change/<sha>` review's `head` and `base` and a review comment's
///   source-repository `applied_commit` ([`BacklinkRef::Field`]). Revisions
///   match case-insensitively when the shorter is a prefix of the longer;
///   this function reads no repository, so an abbreviation cannot be
///   expanded, and an ambiguous abbreviation can match references to more
///   than one commit — pass the full SHA to disambiguate. `rdm backlinks`
///   answers a commit with [`code_annotations`] instead, which resolves the
///   SHA in the source repository first and also lists the commit-level
///   review comments on it.
///
/// A [`BacklinkTarget::Code`] (a source path) is not answered here: it
/// needs the source repository, so it goes to [`code_annotations`].
///
/// The same target referenced twice in one document produces two distinct
/// entries with different byte ranges — occurrences are never
/// deduplicated. A document whose own target is dangling is scanned like
/// any other; a dangling reference is never an error.
///
/// Results are sorted by [`ReferringDoc`]'s order (document kind, then the
/// document's own identity), then by byte offset within the same document,
/// so output is deterministic.
///
/// An aliased ID value (a phase's bare number) is resolved before matching
/// — both `target` itself and every item link found — so a link written as
/// `rdm:phase/auth/1` and a caller-supplied `rdm:phase/auth/phase-1-design`
/// target are the same reference, exactly as [`resolve_item_link`] treats
/// the two forms.
///
/// # Errors
///
/// Returns [`crate::error::Error::ProjectNotFound`] if the project doesn't
/// exist, [`crate::error::Error::Io`] if a directory cannot be listed or a
/// file cannot be read, or the error loading a document would raise when
/// its kind's typed view refuses it — including while resolving an aliased
/// ID value found in a link.
///
/// Returns [`crate::error::Error::InvalidBacklinkTarget`] for a
/// [`BacklinkTarget::Code`]: a source path is answered by
/// [`code_annotations`], which reads the source repository.
pub fn backlinks(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &BacklinkTarget,
) -> Result<Vec<BacklinkEntry>> {
    let mut entries = match target {
        BacklinkTarget::Item(item) => item_backlinks(kinds, store, project, item)?,
        BacklinkTarget::Commit { rev } => commit_backlinks(kinds, store, project, rev)?,
        BacklinkTarget::Code { .. } => {
            return Err(Error::InvalidBacklinkTarget {
                reference: target.label(),
                reason: "a source path is answered by code_annotations, which reads the source repository"
                    .to_string(),
            });
        }
    };
    entries.sort_by(|a, b| {
        a.document
            .cmp(&b.document)
            .then_with(|| a.sort_key().cmp(&b.sort_key()))
    });
    Ok(entries)
}

/// Every edge of project `project`'s documents, over `kinds`: the whole
/// [`EdgeTable`] for an [`EdgeFilter`](crate::edge::EdgeFilter) to read.
///
/// # Errors
///
/// Returns [`crate::error::Error::ProjectNotFound`] if the project doesn't
/// exist, or whatever [`EdgeTable::build`] returns — a store failure, or a
/// document its kind's typed view refuses.
pub fn project_edges(kinds: &KindRegistry, store: &impl Store, project: &str) -> Result<EdgeTable> {
    ensure_project(store, project)?;
    Ok(EdgeTable::build(kinds, store, project)?)
}

/// [`crate::error::Error::ProjectNotFound`] unless `project` has a
/// `project.md`.
fn ensure_project(store: &impl Store, project: &str) -> Result<()> {
    if store.exists(&crate::paths::project_md_path(project)) {
        Ok(())
    } else {
        Err(Error::ProjectNotFound(project.to_string()))
    }
}

/// Whether two commit revisions name the same commit as far as core can
/// tell without a repository: compared case-insensitively, they match when
/// the shorter is a prefix of the longer.
///
/// Both sides are at least 7 hex characters by construction (the
/// `rdm:src@<sha>` grammar, or a stored full SHA). An ambiguous abbreviation
/// therefore matches every commit sharing that prefix; only the full SHA is
/// unambiguous.
pub(crate) fn revs_match(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.get(..short.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(short))
}

/// [`backlinks`] for a [`BacklinkTarget::Commit`]: body commit links and
/// structural commit references whose revision [`revs_match`]es `rev`.
/// Unsorted — [`backlinks`] sorts.
fn commit_backlinks(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    rev: &str,
) -> Result<Vec<BacklinkEntry>> {
    Ok(commit_refs(kinds, store, project, rev)?
        .into_iter()
        .map(|(entry, _found)| entry)
        .collect())
}

/// The documents of `kind` in `project`, in its primary layout, in ID
/// order, each with its stored text, checked with the kind's view check.
///
/// # Errors
///
/// What [`KindRegistry::enumerate`] or [`Store::read`] returns, or the
/// error a view check refuses a document with.
fn documents_of(
    kinds: &KindRegistry,
    store: &impl Store,
    kind: &Kind,
    bound: &[(&str, &str)],
) -> Result<Vec<(Found, String)>> {
    let Some(layout) = kind.layouts().first() else {
        return Ok(Vec::new());
    };
    let mut found = kinds.enumerate(store, kind.name(), Some(layout.name), bound)?;
    found.sort_by(|a, b| a.at.id().cmp(b.at.id()));
    let mut out = Vec::with_capacity(found.len());
    for doc in found {
        let text = store.read(&doc.path)?;
        if let Some(check) = kind.view_check() {
            check(&doc.path, &text).map_err(crate::kernel::Error::ViewRefused)?;
        }
        out.push((doc, text));
    }
    Ok(out)
}

/// Every structural source-commit reference in `project`, each with the
/// document (or part) carrying it: each kind's
/// [`CommitRefs`](crate::kind_links::CommitRefs) hook over its documents,
/// kinds in registration order, documents in ID order.
///
/// # Errors
///
/// As [`documents_of`], or what a hook returns.
fn field_commits(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
) -> Result<Vec<(ReferringDoc, crate::kind_links::FieldCommit)>> {
    let mut out = Vec::new();
    for kind in kinds.kinds() {
        let Some(hook) = link_hooks(kind.name()).and_then(|hooks| hooks.commit_refs) else {
            continue;
        };
        for (found, text) in documents_of(kinds, store, kind, &[("project", project)])? {
            for commit in hook(&found.path, &text)? {
                if let Some(document) = ReferringDoc::new(kinds, &found.at.doc_ref(), commit.part) {
                    out.push((document, commit));
                }
            }
        }
    }
    Ok(out)
}

/// The scan behind [`commit_backlinks`], also yielding each match's
/// revision exactly as it was written (a body link) or stored (a field),
/// which [`code_annotations`] carries into its link.
///
/// Body links come from the [edge table](crate::edge): `src` edges under
/// [`LINKS_TO`] — a document's body or a part's — whose commit
/// [`revs_match`]es `rev`. An undeclared frontmatter `rdm:src@…` value is
/// an edge too, but not a backlink.
fn commit_refs(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    rev: &str,
) -> Result<Vec<(BacklinkEntry, String)>> {
    let mut entries = Vec::new();
    let table = project_edges(kinds, store, project)?;
    for edge in table.read(&EdgeFilter::new().rel(LINKS_TO).target_kind(SRC)) {
        let Link::Commit { rev: found } = &edge.target else {
            continue;
        };
        if !revs_match(found, rev) {
            continue;
        }
        let Some((document, byte_range)) = body_link(kinds, edge) else {
            continue;
        };
        entries.push((
            BacklinkEntry {
                document,
                reference: BacklinkRef::Body { byte_range },
            },
            found.clone(),
        ));
    }
    for (document, commit) in field_commits(kinds, store, project)? {
        if revs_match(&commit.rev, rev) {
            entries.push((
                BacklinkEntry {
                    document,
                    reference: BacklinkRef::Field {
                        field: commit.field,
                        via: None,
                    },
                },
                commit.rev,
            ));
        }
    }
    Ok(entries)
}

/// The referring document and byte range of an edge written in a markdown
/// body — a document's ([`Locator::Body`]) or a part's ([`Locator::Part`])
/// — or `None` for a frontmatter edge, or one whose source `kinds` does not
/// register.
fn body_link(kinds: &KindRegistry, edge: &Edge) -> Option<(ReferringDoc, Range<usize>)> {
    match &edge.locator {
        Locator::Body { byte_range } => Some((
            ReferringDoc::new(kinds, &edge.source, None)?,
            byte_range.clone(),
        )),
        Locator::Part { number, byte_range } => Some((
            ReferringDoc::new(kinds, &edge.source, Some(*number))?,
            byte_range.clone(),
        )),
        Locator::Field { .. } => None,
    }
}

/// Lists every document and review comment annotating a code location —
/// a commit or a source path — as [`CodeAnnotation`]s: the reverse lookup
/// an editor or a web view makes, starting from code rather than from an
/// rdm document.
///
/// This is the source-side sibling of [`backlinks`], which answers a plan
/// item from the store alone; a code location needs the source repository
/// too, so `source` is taken beside `store`. Every question about the
/// source repository goes through the [`SourceRepo`] port — nothing here
/// touches the filesystem.
///
/// The parts anchored on the location — review comments — are `parts`,
/// computed by their owner for [`annotation_query`]'s answer (the reviews
/// extension's `comment_annotations`), each labelled with its document and
/// part number at [`BacklinkRef::Anchor`].
///
/// **Matching rules.** A review comment is described by its coarsest true
/// target (`rdm_ext_reviews::comment_target::comment_target`):
///
/// - a path query matches range-level and file-level comments on that path,
///   plus every `rdm:src/<path>…` link written in any body;
/// - a commit-level comment (no recorded path, or a path absent, a directory
///   or a submodule at the review's head) matches only a commit query;
/// - a match is never inferred from a change's diff.
///
/// **Commit query** ([`BacklinkTarget::Commit`]): the revision is resolved in
/// `source` first, then every `rdm:src@<sha>` body link, change-review
/// `head`/`base` and source-repository `applied_commit` naming it is returned (as [`backlinks`]
/// finds them, at [`TargetLevel::Commit`]), plus every commit-level comment
/// of a change review whose head is that commit ([`BacklinkRef::Anchor`]).
///
/// **Path query** ([`BacklinkTarget::Code`]):
///
/// - Without a revision it means **any revision**: annotations are pinned to
///   many commits, and each entry carries its own `rev` so the consumer
///   decides staleness. A document link's revision is its own `@rev`, else
///   its document's stamped `commit` (the [`resolve_code_link`] precedence);
///   one with neither is *floating* and carries none.
/// - `@<rev>` narrows to annotations pinned at exactly that commit, both
///   sides resolved through [`SourceRepo::rev_parse`] at query time; a
///   floating document link is excluded.
/// - `#L<a>[-L<b>]` keeps a range-level entry whose inclusive range overlaps
///   the query's, and always keeps a file-level entry (it annotates every
///   line). Ranges are compared by number as recorded, never translated
///   across revisions.
/// - A path with no annotations is `Ok(vec![])` only when it is a file at
///   the query's revision (or the source's `HEAD`); see `# Errors` for the
///   rest. Existence is checked only for an empty answer, so a path absent
///   at `HEAD` but annotated at an older commit still returns its entries.
///
/// Results are sorted like [`backlinks`]: by [`ReferringDoc`], then within one
/// document body links, then fields, then the anchor.
///
/// [`TargetLevel::Commit`]: crate::kind_links::TargetLevel::Commit
///
/// # Errors
///
/// - [`crate::error::Error::InvalidBacklinkTarget`] for a
///   [`BacklinkTarget::Item`]: a plan item is not a code location — use
///   [`backlinks`].
/// - [`crate::error::Error::SourceRevisionNotFound`] when the queried
///   revision (a commit query's SHA, or a path query's `@rev`) does not
///   resolve in `source`, or when an empty path query falls back to an
///   unborn `HEAD`.
/// - [`crate::error::Error::SourcePathNotFound`] when a path query finds
///   nothing and the path does not exist at the checked revision.
/// - [`crate::error::Error::SourcePathNotAFile`] when a path query finds
///   nothing and the path is a directory or a submodule there.
/// - Any error `source` itself returns (the repository is unreadable), and
///   the store errors [`backlinks`] documents.
pub fn code_annotations(
    kinds: &KindRegistry,
    store: &impl Store,
    source: &impl SourceRepo,
    project: &str,
    target: &BacklinkTarget,
    parts: Vec<PartAnnotation>,
) -> Result<Vec<CodeAnnotation>> {
    let query = annotation_query(source, target)?;
    let parts = part_annotations(kinds, parts);
    let mut entries = match (target, query) {
        (BacklinkTarget::Commit { .. }, AnnotationQuery::Commit { rev }) => {
            commit_annotations(kinds, store, project, rev, parts)?
        }
        (BacklinkTarget::Code { lines, .. }, AnnotationQuery::Path { path, pinned }) => {
            path_annotations(kinds, store, source, project, &path, pinned, *lines, parts)?
        }
        // `annotation_query` answers a commit for a commit and a path for a
        // path, and refuses an item.
        _ => unreachable!("annotation_query keeps the target's shape"),
    };
    entries.sort_by(|a, b| {
        a.document
            .cmp(&b.document)
            .then_with(|| a.reference.sort_key().cmp(&b.reference.sort_key()))
    });
    Ok(entries)
}

/// Resolves `rev` in `source`, or [`Error::SourceRevisionNotFound`].
fn resolve_source_rev(source: &impl SourceRepo, rev: &str) -> Result<String> {
    source
        .rev_parse(rev)?
        .ok_or_else(|| Error::SourceRevisionNotFound {
            rev: rev.to_string(),
            location: source.location(),
        })
}

/// The code location `target` names, as the part owners are asked about
/// it: a commit resolved to its full SHA, or a source path with its
/// `@<rev>` resolved, if any.
///
/// # Errors
///
/// - [`crate::error::Error::InvalidBacklinkTarget`] for a
///   [`BacklinkTarget::Item`]: a plan item is not a code location — use
///   [`backlinks`].
/// - [`crate::error::Error::SourceRevisionNotFound`] when the queried
///   revision does not resolve in `source`.
/// - Any error `source` itself returns.
pub fn annotation_query(
    source: &impl SourceRepo,
    target: &BacklinkTarget,
) -> Result<AnnotationQuery> {
    match target {
        BacklinkTarget::Item(_) => Err(Error::InvalidBacklinkTarget {
            reference: target.label(),
            reason: "a plan item is not a code location — list what references it with backlinks"
                .to_string(),
        }),
        BacklinkTarget::Commit { rev } => Ok(AnnotationQuery::Commit {
            rev: resolve_source_rev(source, rev)?,
        }),
        BacklinkTarget::Code { path, rev, .. } => Ok(AnnotationQuery::Path {
            path: path.clone(),
            // Checked first: the revision defines what matches.
            pinned: rev
                .as_deref()
                .map(|rev| resolve_source_rev(source, rev))
                .transpose()?,
        }),
    }
}

/// [`code_annotations`] for a [`BacklinkTarget::Commit`] resolved to `full`.
/// Unsorted.
fn commit_annotations(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    full: String,
    parts: Vec<CodeAnnotation>,
) -> Result<Vec<CodeAnnotation>> {
    let mut out: Vec<CodeAnnotation> = commit_refs(kinds, store, project, &full)?
        .into_iter()
        .map(|(entry, found)| CodeAnnotation {
            document: entry.document,
            reference: entry.reference,
            link: Link::Commit { rev: found },
            level: TargetLevel::Commit,
            reason: None,
            unverified: false,
        })
        .collect();
    out.extend(parts);
    Ok(out)
}

/// Each part annotation as a [`BacklinkRef::Anchor`] code annotation on
/// its document's part, in the order given. A part of a kind with no
/// [`Parts`](crate::kind::Parts) declaration has no label, and is skipped.
fn part_annotations(kinds: &KindRegistry, parts: Vec<PartAnnotation>) -> Vec<CodeAnnotation> {
    parts
        .into_iter()
        .filter_map(|found| {
            let document = ReferringDoc::new(kinds, &found.document, Some(found.part))?;
            Some(CodeAnnotation {
                document,
                reference: BacklinkRef::Anchor,
                link: found.target.link,
                level: found.target.level,
                reason: found.target.reason,
                unverified: found.target.unverified,
            })
        })
        .collect()
}

/// [`code_annotations`] for a [`BacklinkTarget::Code`]. Unsorted.
#[allow(clippy::too_many_arguments)]
fn path_annotations(
    kinds: &KindRegistry,
    store: &impl Store,
    source: &impl SourceRepo,
    project: &str,
    path: &str,
    pinned: Option<String>,
    lines: Option<(u32, Option<u32>)>,
    parts: Vec<CodeAnnotation>,
) -> Result<Vec<CodeAnnotation>> {
    let mut out = Vec::new();

    // Documents: every body `rdm:src/<path>` link on this path — a
    // document's or a review comment's, never an undeclared frontmatter
    // value.
    let mut resolved_revs: HashMap<String, Option<String>> = HashMap::new();
    let mut stamped: HashMap<DocRef, Option<String>> = HashMap::new();
    let table = project_edges(kinds, store, project)?;
    for edge in table.read(&EdgeFilter::new().rel(LINKS_TO).target_kind(SRC)) {
        let Link::Code {
            path: found,
            rev: found_rev,
            lines: found_lines,
        } = &edge.target
        else {
            continue;
        };
        if crate::paths::normalize_source_path(found).ok().as_deref() != Some(path) {
            continue;
        }
        let Some((document, range)) = body_link(kinds, edge) else {
            continue;
        };
        let found_lines = *found_lines;
        let effective = match found_rev {
            Some(found_rev) => Some(found_rev.clone()),
            None => match stamped.get(&edge.source) {
                Some(commit) => commit.clone(),
                None => {
                    let commit = stamped_commit(kinds, store, project, &edge.source)?;
                    stamped.insert(edge.source.clone(), commit.clone());
                    commit
                }
            },
        };
        if let Some(pinned) = &pinned {
            // A floating link is pinned to nothing.
            let Some(effective) = &effective else {
                continue;
            };
            let resolved = match resolved_revs.get(effective) {
                Some(resolved) => resolved.clone(),
                None => {
                    let resolved = match source.rev_parse(effective) {
                        Ok(resolved) => resolved,
                        Err(rdm_kernel::Error::InvalidRevisionInput(_)) => None,
                        Err(e) => return Err(e.into()),
                    };
                    resolved_revs.insert(effective.clone(), resolved.clone());
                    resolved
                }
            };
            if !resolved.is_some_and(|r| r.eq_ignore_ascii_case(pinned)) {
                continue;
            }
        }
        out.push(CodeAnnotation {
            document,
            reference: BacklinkRef::Body { byte_range: range },
            link: Link::Code {
                path: path.to_string(),
                rev: effective,
                lines: found_lines,
            },
            level: if found_lines.is_some() {
                TargetLevel::Range
            } else {
                TargetLevel::File
            },
            reason: None,
            unverified: false,
        });
    }

    // Parts: range- and file-level anchors on this path.
    out.extend(parts);

    if let Some(query) = lines {
        let query = inclusive_lines(query);
        out.retain(|entry| match (entry.level, &entry.link) {
            (
                TargetLevel::Range,
                Link::Code {
                    lines: Some(found), ..
                },
            ) => {
                let found = inclusive_lines(*found);
                found.0 <= query.1 && query.0 <= found.1
            }
            // A file-level entry annotates every line.
            _ => true,
        });
    }

    if out.is_empty() {
        classify_empty_path(source, path, pinned)?;
    }
    Ok(out)
}

/// A `(start, end?)` line range as an inclusive `(start, end)` pair — a
/// single line `L<n>` is `(n, n)`.
fn inclusive_lines((start, end): (u32, Option<u32>)) -> (u32, u32) {
    (start, end.unwrap_or(start))
}

/// Tells an empty path query's "nothing annotates this file" apart from
/// "there is no such file": `Ok(())` only when `path` is a file at `pinned`
/// (or, with no revision, at the source's `HEAD`).
fn classify_empty_path(source: &impl SourceRepo, path: &str, pinned: Option<String>) -> Result<()> {
    let rev = match pinned {
        Some(pinned) => pinned,
        None => source
            .rev_parse("HEAD")?
            .ok_or_else(|| Error::SourceRevisionNotFound {
                rev: "HEAD".to_string(),
                location: source.location(),
            })?,
    };
    match source.read_at(&rev, path)?.lookup() {
        SourceObjectLookup::Kind(SourceObjectKind::Blob) => Ok(()),
        SourceObjectLookup::Kind(found) => Err(Error::SourcePathNotAFile {
            path: path.to_string(),
            rev,
            found,
        }),
        SourceObjectLookup::PathMissing => Err(Error::SourcePathNotFound {
            path: path.to_string(),
            rev,
        }),
        SourceObjectLookup::RevMissing => Err(Error::SourceRevisionNotFound {
            rev,
            location: source.location(),
        }),
    }
}

/// Parses an `rdm backlinks` reference into a [`BacklinkTarget`], so the
/// CLI stays a thin dispatch.
///
/// An optional `rdm:` prefix is stripped first. A remainder of `src`, or
/// one starting with `src@` or `src/`, names the source repository and is
/// parsed with the link grammar over `kinds`: a commit link (`src@<sha>`,
/// abbreviated or full) becomes [`BacklinkTarget::Commit`], and a code link
/// (`src/<path>[@<rev>][#L<a>[-L<b>]]`) becomes [`BacklinkTarget::Code`]
/// with its path normalized by [`crate::paths::normalize_source_path`].
/// Anything else is a document reference, parsed by `item` — the caller's
/// input parser (rdm's adapters pass
/// [`crate::model::parse_review_target_ref`], so a phase may be
/// named by number) — and wrapped in [`BacklinkTarget::Item`].
///
/// # Errors
///
/// Returns [`crate::error::Error::InvalidBacklinkTarget`] for a
/// source-repository reference that fails to parse — e.g. `src@main`, whose
/// message carries the commit grammar's rev hint — or whose path does not
/// normalize (`..`, an absolute path, an `@`/`#` in the path), or whose
/// revision after `@` is empty. Otherwise returns whatever `item` returns.
pub fn parse_backlink_target(
    kinds: &KindRegistry,
    reference: &str,
    item: impl FnOnce(&str) -> Result<DocRef>,
) -> Result<BacklinkTarget> {
    let rest = reference.strip_prefix("rdm:").unwrap_or(reference);
    if rest == SRC || rest.starts_with("src@") || rest.starts_with("src/") {
        let invalid = |reason: String| Error::InvalidBacklinkTarget {
            reference: reference.to_string(),
            reason,
        };
        return match crate::kernel::link::parse_in(kinds, &format!("rdm:{rest}")) {
            Ok(Link::Commit { rev }) => Ok(BacklinkTarget::Commit { rev }),
            Ok(Link::Code { path, rev, lines }) => {
                if rev.as_deref() == Some("") {
                    return Err(invalid("empty revision after '@'".to_string()));
                }
                let path = crate::paths::normalize_source_path(&path)
                    .map_err(|e| invalid(e.to_string()))?;
                Ok(BacklinkTarget::Code { path, rev, lines })
            }
            Ok(Link::Doc(_)) => Err(invalid(
                "not a source-repository reference — expected rdm:src@<sha> or rdm:src/<path>"
                    .to_string(),
            )),
            Err(e) => Err(invalid(e.to_string())),
        };
    }
    Ok(BacklinkTarget::Item(item(rest)?))
}

/// [`backlinks`] for a [`BacklinkTarget::Item`], read from the
/// [edge table](crate::edge). Unsorted — [`backlinks`] sorts.
///
/// Every edge whose target [resolves](resolve_aliases) to `target` is one
/// entry when it is a body link — a document's or a part's, under
/// [`LINKS_TO`] — or the entry of a reference field its kind lists in
/// backlinks ([`Backlink::Waypoint`] or [`Backlink::Onward`]: a plan's or a
/// change review's `implements`). A [`Backlink::Hidden`] field's entry (a
/// roadmap's `phases`/`dependencies`, a plan's `supersedes`), a part's
/// frontmatter reference and an undeclared frontmatter link are edges, but
/// not backlinks.
///
/// On top of the direct references, exactly one transitive hop: for each
/// document whose waypoint field names `target`, the documents whose onward
/// field names that document, tagged with `via`, so the chain is legible
/// rather than looking direct — for rdm's kinds, the change reviews
/// implementing a plan that implements `target`.
///
/// **Depth is fixed at one hop and will stay that way.** Following a second
/// level would make backlink output depend on chain length and could
/// revisit a document; one hop is enough to answer the question this exists
/// for — "what code reviews cover this phase?" — and is trivially
/// loop-free.
///
/// A frontmatter reference is emitted once per `(document, field, via)`
/// triple and duplicates are dropped, so ordering stays deterministic.
fn item_backlinks(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<Vec<BacklinkEntry>> {
    // Resolve the caller's target the same way `resolve_item_link` would,
    // so a caller passing an aliased ID value matches links written with
    // the canonical one, and vice versa.
    let (target, _) = resolve_aliases(kinds, store, project, target)?;
    let table = project_edges(kinds, store, project)?;
    let mut entries = Vec::new();
    let push_field = |document: ReferringDoc,
                      field: &'static str,
                      via: Option<DocRef>,
                      out: &mut Vec<BacklinkEntry>| {
        let entry = BacklinkEntry {
            document,
            reference: BacklinkRef::Field { field, via },
        };
        if !out.contains(&entry) {
            out.push(entry);
        }
    };

    let mut waypoints: Vec<DocRef> = Vec::new();
    for edge in table.read(&EdgeFilter::new().target_kind(target.kind())) {
        let Link::Doc(found) = &edge.target else {
            continue;
        };
        if let Some((document, byte_range)) = body_link(kinds, edge) {
            if edge.rel != LINKS_TO || resolve_aliases(kinds, store, project, found)?.0 != target {
                continue;
            }
            entries.push(BacklinkEntry {
                document,
                reference: BacklinkRef::Body { byte_range },
            });
            continue;
        }
        let Some(reference) = listed_field(kinds, edge) else {
            continue;
        };
        if resolve_aliases(kinds, store, project, found)?.0 != target {
            continue;
        }
        let Some(document) = ReferringDoc::new(kinds, &edge.source, edge.part()) else {
            continue;
        };
        if reference.backlinks == Backlink::Waypoint && !waypoints.contains(&edge.source) {
            waypoints.push(edge.source.clone());
        }
        push_field(document, reference.field, None, &mut entries);
    }

    // One hop: target → waypoint → onward referrer.
    if !waypoints.is_empty() {
        for edge in table.edges() {
            let Link::Doc(waypoint) = &edge.target else {
                continue;
            };
            let Some(reference) = listed_field(kinds, edge) else {
                continue;
            };
            if reference.backlinks != Backlink::Onward {
                continue;
            }
            if let Some(waypoint) = waypoints.iter().find(|w| *w == waypoint)
                && let Some(document) = ReferringDoc::new(kinds, &edge.source, None)
            {
                push_field(
                    document,
                    reference.field,
                    Some(waypoint.clone()),
                    &mut entries,
                );
            }
        }
    }

    Ok(entries)
}

/// The reference field a frontmatter edge is an entry of, when its source's
/// kind declares the field and lists it in backlinks; `None` for a body
/// link, an undeclared frontmatter link, a part's frontmatter value and a
/// [`Backlink::Hidden`] field's entry.
fn listed_field(kinds: &KindRegistry, edge: &Edge) -> Option<&'static crate::kind::ReferenceField> {
    let Locator::Field { path, part: None } = &edge.locator else {
        return None;
    };
    let field = path.field()?;
    let reference = kinds.kind(edge.source.kind())?.reference(field)?;
    (reference.rel == edge.rel && reference.backlinks != Backlink::Hidden).then_some(reference)
}

/// The source commit stamped on `doc` — the revision a code link in its
/// body without an `@rev` resolves at — read through its kind's
/// [`commit`](crate::kind::Roles::commit) role; `None` for a kind with no
/// such role, or a document whose field is absent.
///
/// # Errors
///
/// Returns the error loading the document would raise: its kind's
/// [`missing`](crate::kind_links::missing) error when it does not exist, a
/// store failure, or what its kind's typed view refuses it with.
fn stamped_commit(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    doc: &DocRef,
) -> Result<Option<String>> {
    let Some(kind) = kinds.kind(doc.kind()) else {
        return Ok(None);
    };
    if kind.roles().commit.is_none() {
        return Ok(None);
    }
    let (_, read) = read_document(kinds, store, project, doc)?;
    Ok(commit_of(kind, &read))
}

/// The value of `kind`'s [`commit`](crate::kind::Roles::commit) field in
/// `doc`, when the kind has the role and the document the field.
fn commit_of(kind: &Kind, doc: &Doc) -> Option<String> {
    let field = kind.roles().commit?;
    let entry = doc.entry(field)?;
    crate::kernel::frontmatter::from_frontmatter::<std::collections::BTreeMap<String, Option<String>>>(entry)
        .ok()?
        .remove(field)
        .flatten()
}

/// Reads the stored document `doc` of `project`, checked with its kind's
/// view check and parsed: its path and its [`Doc`].
///
/// # Errors
///
/// Returns [`crate::error::Error::UnregisteredKind`] for a kind `kinds`
/// does not register, [`crate::error::Error::InvalidPath`] for an ID that
/// makes no path, the kind's [`missing`](crate::kind_links::missing) error
/// when the document does not exist, a store failure, or what the kind's
/// typed view refuses it with.
fn read_document(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    doc: &DocRef,
) -> Result<(crate::store::RelPath, Doc)> {
    let kind = kinds
        .kind(doc.kind())
        .ok_or_else(|| Error::UnregisteredKind(doc.label()))?;
    let path = kinds
        .doc_path(doc, project)
        .ok_or_else(|| Error::InvalidPath(doc.label()))?;
    if !store.exists(&path) {
        return Err(crate::kind_links::missing(doc));
    }
    let text = store.read(&path)?;
    let read = parse_checked(kind, &path, &text)?;
    Ok((path, read))
}

/// `text`, stored at `path`, checked with `kind`'s view check and parsed.
fn parse_checked(kind: &Kind, path: &crate::store::RelPath, text: &str) -> Result<Doc> {
    if let Some(check) = kind.view_check() {
        check(path, text).map_err(crate::kernel::Error::ViewRefused)?;
    }
    Doc::parse(text).map_err(|err| match err {
        crate::kernel::Error::FrontmatterParse(problem) => {
            Error::FrontmatterParse(problem.in_document(path.as_str()))
        }
        other => other.into(),
    })
}

/// Walks every document of every kind `kinds` registers in `project`, and
/// every part of one, invoking `f` once per document and once per part with
/// its [`ReferringDoc`] identity, its markdown body, and its stamped
/// commit (see [`stamped_commit`]) — the `containing_commit`
/// [`resolve_link`] needs to resolve a code link's revision precedence.
///
/// Kinds are walked in registration order, each in its primary layout and
/// in its [document order](KindRegistry::ordered). A contained kind (a
/// phase, contained by its roadmap — see [`KindRegistry::container_of`]) is
/// walked right after each of its container's documents, over those whose
/// leading ID values are the container's; a contained document whose
/// container does not exist is not walked. Every document is checked with
/// its kind's view check before any of its kind's documents is visited.
///
/// Its only caller is [`check_project`], which resolves every link it finds
/// and reports the ones that do not parse — diagnostics, which are not
/// edges — in walk order. Backlinks are read from the
/// [edge table](crate::edge) instead.
///
/// # Errors
///
/// Returns [`crate::error::Error::ProjectNotFound`] if the project doesn't
/// exist, [`crate::error::Error::Io`] if a directory cannot be listed or a
/// file cannot be read, the error loading a document would raise when its
/// kind's typed view refuses it, or whatever error `f` itself returns.
fn walk_project_bodies<F>(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    mut f: F,
) -> Result<()>
where
    F: FnMut(ReferringDoc, &str, Option<&str>) -> Result<()>,
{
    ensure_project(store, project)?;
    let bound = [("project", project)];
    for kind in kinds.kinds() {
        if kinds.container_of(kind.name()).is_none() {
            walk_kind(kinds, store, kind, &bound, &mut f)?;
        }
    }
    Ok(())
}

/// [`walk_project_bodies`] over the documents of `kind` agreeing with
/// `bound`, and the kinds it contains.
fn walk_kind<F>(
    kinds: &KindRegistry,
    store: &impl Store,
    kind: &Kind,
    bound: &[(&str, &str)],
    f: &mut F,
) -> Result<()>
where
    F: FnMut(ReferringDoc, &str, Option<&str>) -> Result<()>,
{
    let Some(layout) = kind.layouts().first() else {
        return Ok(());
    };
    let mut read = Vec::new();
    for found in kinds.enumerate(store, kind.name(), Some(layout.name), bound)? {
        let text = store.read(&found.path)?;
        let doc = parse_checked(kind, &found.path, &text)?;
        read.push((found, doc));
    }
    let contained: Vec<&Kind> = kinds
        .kinds()
        .filter(|other| kinds.container_of(other.name()).map(Kind::name) == Some(kind.name()))
        .collect();
    for (found, doc) in kinds.ordered(kind.name(), read) {
        let doc_ref = found.at.doc_ref();
        let commit = commit_of(kind, &doc);
        if let Some(document) = ReferringDoc::new(kinds, &doc_ref, None) {
            f(document, doc.body(), commit.as_deref())?;
        }
        if let Some(parts) = kind.parts() {
            for (number, body) in crate::edge::part_bodies(parts, &doc)? {
                if let Some(document) = ReferringDoc::new(kinds, &doc_ref, Some(number)) {
                    f(document, &body, commit.as_deref())?;
                }
            }
        }
        if contained.is_empty() {
            continue;
        }
        let mut inner: Vec<(&str, &str)> = vec![("project", bound_project(bound))];
        inner.extend(
            found
                .at
                .bindings()
                .iter()
                .filter(|(var, _)| *var != "project")
                .map(|(var, value)| (*var, value.as_str())),
        );
        for child in &contained {
            walk_kind(kinds, store, child, &inner, f)?;
        }
    }
    Ok(())
}

/// The project `bound` binds.
fn bound_project<'a>(bound: &[(&str, &'a str)]) -> &'a str {
    bound
        .iter()
        .find(|(var, _)| *var == "project")
        .map_or("", |(_, value)| *value)
}

// ---------------------------------------------------------------------------
// `link check` — project- or document-wide validation
// ---------------------------------------------------------------------------

/// One `rdm:` item link found to be dangling — its target doesn't exist.
///
/// Never constructed for a code link: per [`resolve_item_link`]'s contract a
/// dangling *item* reference is a normal, expected outcome (the author
/// renamed or deleted the thing it pointed at), which is exactly what
/// `link check` exists to surface; a code link's path/rev validity is a
/// separate concern (see [`MissingAtRevFinding`]), answered only against a
/// source repository (see [`verify_source_links`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DanglingLink {
    /// The document the link was found in.
    pub document: ReferringDoc,
    /// Byte range of the link within that document's body.
    pub byte_range: Range<usize>,
    /// The raw `rdm:` URI text, as written in the document.
    pub uri: String,
    /// The missing target.
    pub target: DocRef,
}

/// One `rdm:src/` code link found while checking a project or document,
/// carried forward so [`verify_source_links`] can additionally verify the
/// path exists at the pinned revision, when the caller has a source
/// repository to hand it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeLinkFinding {
    /// The document the link was found in.
    pub document: ReferringDoc,
    /// Byte range of the link within that document's body.
    pub byte_range: Range<usize>,
    /// Path to the file, relative to the source repository root.
    pub path: String,
    /// The resolved revision (see [`resolve_code_link`]'s precedence), or
    /// `None` when neither an explicit `@rev` nor a stamped commit was
    /// available.
    pub rev: Option<String>,
}

/// One `rdm:src@<sha>` commit link found while checking a project or
/// document — the commit counterpart of [`CodeLinkFinding`], carried forward
/// so [`verify_source_links`] can verify the commit exists. Covers both
/// links written in a body and a change review's structural commit
/// references (see [`crate::kind_links::CommitRefs`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitLinkFinding {
    /// The document the link was found in.
    pub document: ReferringDoc,
    /// Where in that document the reference sits: a body link
    /// ([`BacklinkRef::Body`] with its byte range), or a review's
    /// structural `head`/`base`/`applied_commit` field
    /// ([`BacklinkRef::Field`], `via: None`).
    pub reference: BacklinkRef,
    /// The `rdm:` URI, as rendered by [`Link`]'s `Display` (byte-identical
    /// to what was written, since the commit form is never normalized; for a
    /// structural reference, the link derived from the stored value).
    pub uri: String,
    /// The commit SHA exactly as written in the link.
    pub rev: String,
}

/// A malformed `rdm:` link destination found while checking a project or
/// document, tagged with the document it was found in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckDiagnostic {
    /// The document the malformed link was found in.
    pub document: ReferringDoc,
    /// The parse diagnostic itself.
    pub diagnostic: crate::link::LinkDiagnostic,
}

/// A code link whose path does not exist at its pinned revision, found by
/// [`verify_source_links`] (never constructed by
/// [`check_project`]/[`check_document`] themselves — see [`LinkCheckReport`]'s
/// doc comment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingAtRevFinding {
    /// The document the link was found in.
    pub document: ReferringDoc,
    /// Byte range of the link within that document's body.
    pub byte_range: Range<usize>,
    /// Path to the file, relative to the source repository root.
    pub path: String,
    /// The revision the path was checked at.
    pub rev: String,
}

/// The result of checking a project (or one document) for broken `rdm:`
/// links — the aggregation [`check_project`]/[`check_document`] build by
/// resolving every link [`crate::link::extract_links`] finds.
///
/// `missing_at_rev`, `unresolved_commits`, and `path_verification_skipped`
/// are never populated by
/// [`check_project`]/[`check_document`] themselves: they read the plan repo
/// only. A caller with a source repository — `rdm-cli`'s `link check`,
/// behind the `git` feature — hands it to [`verify_source_links`], which
/// fills in `missing_at_rev` and `unresolved_commits` from
/// [`code_links`](Self::code_links) and [`commit_links`](Self::commit_links)
/// through the read-only [`SourceRepo`] port; a caller with none sets
/// `path_verification_skipped` instead. This keeps one
/// report shape and one pair of formatters
/// ([`crate::display::format_link_check_report`] /
/// [`crate::json::link_check_report_to_json`]) serving both the
/// checkout-aware and checkout-less cases.
#[derive(Debug, Clone, Default)]
pub struct LinkCheckReport {
    /// Count of successfully-parsed `rdm:` links resolved (item, code, or
    /// commit), plus — for a project-wide check — every change review's
    /// structural commit reference (`head`/`base`/`applied_commit`) —
    /// distinct from `diagnostics`, which counts links that failed to parse
    /// in the first place.
    pub links_checked: usize,
    /// Item links whose target does not exist.
    pub dangling: Vec<DanglingLink>,
    /// Every code link found, for a caller-side path-verification pass.
    pub code_links: Vec<CodeLinkFinding>,
    /// Every commit link (`rdm:src@<sha>`) found, for a caller-side
    /// commit-existence pass — the commit counterpart of
    /// [`code_links`](Self::code_links). A project-wide check also includes
    /// each change review's `head` and `base`, and every review comment's
    /// source-repository `applied_commit`, here as [`BacklinkRef::Field`]
    /// findings; an `applied_commit` that lives in the plan repo contributes
    /// none.
    pub commit_links: Vec<CommitLinkFinding>,
    /// Malformed `rdm:` destinations found while parsing.
    pub diagnostics: Vec<CheckDiagnostic>,
    /// Code links found missing at their pinned revision by a caller-side
    /// checkout-aware verification pass. Always empty from
    /// [`check_project`]/[`check_document`] themselves.
    pub missing_at_rev: Vec<MissingAtRevFinding>,
    /// Commit links whose revision did not resolve in the verifying
    /// checkout — a dangling rev and an inconclusive one (e.g. a shallow
    /// clone lacking the commit) are the same observation here. **Non-fatal**:
    /// reported, but deliberately excluded from the broken/exit computation
    /// (a link that fails to resolve degrades to a coarser target rather than
    /// disappearing). Like `missing_at_rev`, only a checkout-aware caller
    /// populates it; always empty from [`check_project`]/[`check_document`]
    /// themselves.
    pub unresolved_commits: Vec<CommitLinkFinding>,
    /// Set by a caller when checkout-aware path verification did not run
    /// (not inside a checkout, or built without git support) so the report
    /// can say so explicitly rather than silently omitting `missing_at_rev`.
    /// Always `None` from [`check_project`]/[`check_document`] themselves.
    pub path_verification_skipped: Option<String>,
}

/// Fills in `report`'s source verification the way `rdm link check` does:
/// which repository, if any, to verify the report's code and commit links
/// against is decided by [`crate::source_select::select_source`] under
/// [`SourceFallback::CwdOnly`](crate::source_select::SourceFallback::CwdOnly)
/// over `env`, the caller's classification of where it stands. Link check
/// verifies only inside a checkout that is provably the project's configured
/// source (`cwd_checkout`, the repository the caller reads that checkout
/// through); every other environment records why verification was skipped
/// in `report.path_verification_skipped`.
///
/// A link that carries no revision is checked at the configured source's
/// default branch, else `main`, as [`verify_source_links`] is told.
pub fn verify_links_in_environment(
    report: &mut LinkCheckReport,
    env: &crate::source_select::SourceEnvironment<'_>,
    cwd_checkout: Option<&dyn SourceRepo>,
    source: Option<&crate::model::Source>,
) {
    use crate::source_select::{SourceFallback, SourceSelection, SourceUnavailable, select_source};

    match select_source(env, SourceFallback::CwdOnly) {
        // The only cell link check verifies in: the cwd checkout is
        // provably the project's configured source.
        SourceSelection::ReadCwdCheckout => {}
        SourceSelection::Unavailable(SourceUnavailable::NoSourceConfigured) => {
            report.path_verification_skipped = Some(
                "project has no configured source repo — skipping path verification".to_string(),
            );
            return;
        }
        SourceSelection::Unavailable(SourceUnavailable::CheckoutIsNotConfiguredSource {
            locator,
        }) => {
            report.path_verification_skipped = Some(format!(
                "cwd is inside a git checkout, but not the project's configured source ({locator}) — skipping path verification"
            ));
            return;
        }
        // `NotInCheckout` and `NoCheckoutAndNoSource` are distinct causes
        // that share one message: there is no checkout to verify against
        // either way. `ReadConfiguredLocal` and `ConfiguredSourceNotLocal`
        // are `ConfiguredLocal`-only outcomes and never reach here.
        SourceSelection::ReadConfiguredLocal | SourceSelection::Unavailable(_) => {
            report.path_verification_skipped =
                Some("not inside a source-repo checkout".to_string());
            return;
        }
    }
    let (Some(checkout), Some(source)) = (cwd_checkout, source) else {
        report.path_verification_skipped = Some("not inside a source-repo checkout".to_string());
        return;
    };
    let default_rev = source
        .default_branch
        .clone()
        .unwrap_or_else(|| "main".to_string());
    verify_source_links(&ByRef(checkout), &default_rev, report);
}

/// A [`SourceRepo`] trait object as a sized [`SourceRepo`].
pub(crate) struct ByRef<'a>(pub(crate) &'a dyn SourceRepo);

impl SourceRepo for ByRef<'_> {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.0.rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<crate::source::SourceEntry> {
        self.0.read_at(rev, path)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.0.unified_diff(base, head, path)
    }

    fn location(&self) -> Option<String> {
        self.0.location()
    }
}

/// For an item link, the plan-repo-relative path of the document it names
/// — [`Resolved::Item`] carries none — through [`item_ref_path`]; `None` for
/// a code or commit link, which names no plan-repo document.
///
/// # Errors
///
/// As [`item_ref_path`].
pub fn item_path_for(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    link: &Link,
) -> Result<Option<String>> {
    let target = match link {
        Link::Doc(target) => target,
        Link::Code { .. } | Link::Commit { .. } => return Ok(None),
    };
    let path = item_ref_path(kinds, store, project, target)?;
    Ok(Some(path.as_str().to_string()))
}

/// Verifies a report's code and commit links against a source repository,
/// read only through the [`SourceRepo`] port, filling in
/// [`LinkCheckReport::missing_at_rev`] and
/// [`LinkCheckReport::unresolved_commits`].
///
/// Each code link is checked at its own revision, or at `default_rev` when
/// it carries none, with [`path_presence`]: a missing path, or a submodule,
/// is recorded in `missing_at_rev`. Each commit link is checked with
/// [`commit_presence`]: a revision that does not resolve is recorded in
/// `unresolved_commits`. An inconclusive answer — a revision this repository
/// cannot resolve, or a read that fails — is skipped, fail-open, never
/// reported as missing. Findings keep report order: code links first, then
/// commit links.
///
/// Infallible: a source failure is an inconclusive answer, never an error.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::builtin;
/// use rdm_core::kind::DocRef;
/// use rdm_core::ops::links::{
///     CodeLinkFinding, LinkCheckReport, ReferringDoc, verify_source_links,
/// };
/// use rdm_core::source::MemorySourceRepo;
///
/// let source = MemorySourceRepo::new()
///     .with_rev("main", &"a".repeat(40))
///     .with_file("main", "src/lib.rs", "fn main() {}\n");
/// let link = |path: &str| CodeLinkFinding {
///     document: ReferringDoc::new(builtin(), &DocRef::new("task", "t"), None).unwrap(),
///     byte_range: 0..1,
///     path: path.to_string(),
///     rev: None,
/// };
/// let mut report = LinkCheckReport {
///     code_links: vec![link("src/lib.rs"), link("gone.rs")],
///     ..LinkCheckReport::default()
/// };
/// verify_source_links(&source, "main", &mut report);
/// assert_eq!(report.missing_at_rev.len(), 1);
/// assert_eq!(report.missing_at_rev[0].path, "gone.rs");
/// assert_eq!(report.missing_at_rev[0].rev, "main");
/// ```
pub fn verify_source_links(
    source: &impl SourceRepo,
    default_rev: &str,
    report: &mut LinkCheckReport,
) {
    for link in &report.code_links {
        let rev = link.rev.clone().unwrap_or_else(|| default_rev.to_string());
        if path_presence(source, &rev, &link.path) == Presence::Missing {
            report.missing_at_rev.push(MissingAtRevFinding {
                document: link.document.clone(),
                byte_range: link.byte_range.clone(),
                path: link.path.clone(),
                rev,
            });
        }
    }
    for link in &report.commit_links {
        if commit_presence(source, &link.rev) == Presence::Missing {
            report.unresolved_commits.push(link.clone());
        }
    }
}

/// Resolves every `rdm:` link in `body` and folds the outcome into `report`.
///
/// # Errors
///
/// Propagates whatever [`resolve_link`] returns for a genuine store/project
/// failure (a dangling item target is never one of these — see
/// [`resolve_item_link`]'s contract).
fn check_body(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    doc_ref: &ReferringDoc,
    body: &str,
    containing_commit: Option<&str>,
    report: &mut LinkCheckReport,
) -> Result<()> {
    let (links, diagnostics) = crate::kernel::link::extract_links_in(kinds, body);

    for diagnostic in diagnostics {
        report.diagnostics.push(CheckDiagnostic {
            document: doc_ref.clone(),
            diagnostic,
        });
    }

    for (range, link) in links {
        let resolved = resolve_link(kinds, store, project, containing_commit, &link)?;
        report.links_checked += 1;
        match (&link, resolved) {
            (Link::Doc(target), Resolved::Item { exists: false, .. }) => {
                report.dangling.push(DanglingLink {
                    document: doc_ref.clone(),
                    byte_range: range,
                    uri: link.to_string(),
                    target: target.clone(),
                });
            }
            (Link::Code { .. }, Resolved::Code { path, rev, .. }) => {
                report.code_links.push(CodeLinkFinding {
                    document: doc_ref.clone(),
                    byte_range: range,
                    path,
                    rev,
                });
            }
            (Link::Commit { .. }, Resolved::Commit { rev, .. }) => {
                report.commit_links.push(CommitLinkFinding {
                    document: doc_ref.clone(),
                    reference: BacklinkRef::Body { byte_range: range },
                    uri: link.to_string(),
                    rev,
                });
            }
            // A resolved item link that exists needs no further action; a
            // `Resolved::Broken` names a kind `kinds` does not register,
            // which no link parsed against it can.
            _ => {}
        }
    }

    Ok(())
}

/// Loads the body of the document `target` refers to, with its stamped
/// commit (see [`stamped_commit`]) — the revision a code link in it
/// without an `@rev` resolves at.
///
/// Shared by [`check_document`] and [`document_links`], which both need
/// "the one document a [`DocRef`] names" rather than a whole project scan.
/// An aliased ID value (a phase's bare number) is resolved first, so the
/// returned [`ReferringDoc`] names the document by its canonical ID.
///
/// # Errors
///
/// Returns the not-found error of `target`'s kind
/// ([`crate::kind_links::missing`]: [`crate::error::Error::RoadmapNotFound`],
/// [`crate::error::Error::PhaseNotFound`],
/// [`crate::error::Error::TaskNotFound`],
/// [`crate::error::Error::PlanNotFound`], …) if the target doesn't exist or
/// its aliased ID value matches no document,
/// [`crate::error::Error::UnregisteredKind`] for a kind `kinds` does not
/// register, [`crate::error::Error::Io`] on a read failure, or the error
/// loading it would raise when its kind's typed view refuses it.
pub fn load_document_body(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<(ReferringDoc, String, Option<String>)> {
    let kind = kinds
        .kind(target.kind())
        .ok_or_else(|| Error::UnregisteredKind(target.label()))?;
    let (resolved, found) = resolve_aliases(kinds, store, project, target)?;
    if !found {
        return Err(crate::kind_links::missing(target));
    }
    let (_, read) = read_document(kinds, store, project, &resolved)?;
    let document = ReferringDoc::new(kinds, &resolved, None)
        .ok_or_else(|| Error::InvalidPath(resolved.label()))?;
    let commit = commit_of(kind, &read);
    Ok((document, read.body().to_string(), commit))
}

/// The outgoing links of the document `target` refers to, as
/// [`LINKS_TO`] edges of its markdown body in byte order, with the document
/// and its stamped commit as [`load_document_body`] returns them.
///
/// This is `rdm link list`'s read: a malformed link is not an edge, so it
/// is not listed.
///
/// # Errors
///
/// As [`load_document_body`].
pub fn document_links(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<(ReferringDoc, Vec<Edge>, Option<String>)> {
    let (document, body, containing_commit) = load_document_body(kinds, store, project, target)?;
    let edges = crate::edge::body_edges(kinds, document.doc(), &body);
    Ok((document, edges, containing_commit))
}

/// Checks every document of every kind `kinds` registers in `project`, and
/// each part of one, for broken `rdm:` links: dangling item references, and
/// (as a worklist for a checkout-aware caller) every code and commit link
/// found — see [`LinkCheckReport`]. Documents are checked in
/// [`walk_project_bodies`]'s order.
///
/// Each structural source-commit reference a kind's
/// [`CommitRefs`](crate::kind_links::CommitRefs) hook reports (a
/// `change/<sha>` review's `head` and `base`, and a review comment's
/// source-repository `applied_commit`) is checked too, after the walk:
/// each is resolved as an `rdm:src@<sha>` link with no `containing_commit`
/// fallback, counted in `links_checked`, and pushed to `commit_links` as a
/// [`BacklinkRef::Field`] finding.
///
/// # Errors
///
/// Same as [`walk_project_bodies`]/[`resolve_link`]: propagates
/// [`crate::error::Error::ProjectNotFound`], `Io`, the error a document's
/// typed view refuses it with, or (via a `Code` link) `ProjectNotFound`
/// while loading the project's `source` config.
pub fn check_project(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
) -> Result<LinkCheckReport> {
    let mut report = LinkCheckReport::default();
    walk_project_bodies(kinds, store, project, |doc_ref, body, containing_commit| {
        check_body(
            kinds,
            store,
            project,
            &doc_ref,
            body,
            containing_commit,
            &mut report,
        )
    })?;
    for (document, commit) in field_commits(kinds, store, project)? {
        let link = Link::Commit { rev: commit.rev };
        // A structural reference has no `containing_commit` fallback.
        let resolved = resolve_link(kinds, store, project, None, &link)?;
        report.links_checked += 1;
        if let Resolved::Commit { rev, .. } = resolved {
            report.commit_links.push(CommitLinkFinding {
                document,
                reference: BacklinkRef::Field {
                    field: commit.field,
                    via: None,
                },
                uri: link.to_string(),
                rev,
            });
        }
    }
    Ok(report)
}

/// Checks one document for broken `rdm:` links, scoped to just that
/// document's own body (see [`load_document_body`]).
///
/// A roadmap target checks only the roadmap's own body, not its phases —
/// scope it to a specific phase with `phase/<roadmap>/<stem-or-number>` to
/// check that instead. Structural commit references are checked only by
/// [`check_project`].
///
/// # Errors
///
/// Same as [`load_document_body`]/[`resolve_link`]: propagates the
/// target kind's not-found error if the target doesn't exist, `Io`, the
/// error its typed view refuses it with, or `ProjectNotFound` while loading
/// the project's `source` config for a code link.
pub fn check_document(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    target: &DocRef,
) -> Result<LinkCheckReport> {
    let mut report = LinkCheckReport::default();
    let (doc_ref, body, containing_commit) = load_document_body(kinds, store, project, target)?;
    check_body(
        kinds,
        store,
        project,
        &doc_ref,
        &body,
        containing_commit.as_deref(),
        &mut report,
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_kinds::builtin;
    use crate::item_ref::ItemRef;
    use crate::kind_links::TargetReason;
    use crate::model::{Anchor, ReviewTarget};

    // The operations over the builtin registry, in the shape these tests
    // were written against.

    fn resolve_item_link(store: &impl Store, project: &str, target: &DocRef) -> Result<Resolved> {
        super::resolve_item_link(builtin(), store, project, target)
    }

    fn resolve_link(
        store: &impl Store,
        project: &str,
        containing_commit: Option<&str>,
        link: &Link,
    ) -> Result<Resolved> {
        super::resolve_link(builtin(), store, project, containing_commit, link)
    }

    fn item_ref_path(
        store: &impl Store,
        project: &str,
        target: &DocRef,
    ) -> Result<crate::store::RelPath> {
        super::item_ref_path(builtin(), store, project, target)
    }

    fn backlinks(
        store: &impl Store,
        project: &str,
        target: &BacklinkTarget,
    ) -> Result<Vec<BacklinkEntry>> {
        super::backlinks(builtin(), store, project, target)
    }

    fn code_annotations(
        store: &impl Store,
        source: &impl SourceRepo,
        project: &str,
        target: &BacklinkTarget,
    ) -> Result<Vec<CodeAnnotation>> {
        crate::ops::reviews::code_annotations(builtin(), store, source, project, target)
    }

    /// [`super::parse_backlink_target`] with the review-target parser the
    /// adapters pass.
    fn parse_backlink_target(
        store: &impl Store,
        project: &str,
        reference: &str,
    ) -> Result<BacklinkTarget> {
        super::parse_backlink_target(builtin(), reference, |item| {
            Ok(crate::model::parse_review_target_ref(store, project, item)?
                .document()?
                .doc_ref())
        })
    }

    fn check_project(store: &impl Store, project: &str) -> Result<LinkCheckReport> {
        super::check_project(builtin(), store, project)
    }

    fn check_document(
        store: &impl Store,
        project: &str,
        target: &ItemRef,
    ) -> Result<LinkCheckReport> {
        super::check_document(builtin(), store, project, &target.doc_ref())
    }

    fn load_document_body(
        store: &impl Store,
        project: &str,
        target: &ItemRef,
    ) -> Result<(ReferringDoc, String, Option<String>)> {
        super::load_document_body(builtin(), store, project, &target.doc_ref())
    }

    fn project_edges(store: &impl Store, project: &str) -> Result<EdgeTable> {
        super::project_edges(builtin(), store, project)
    }

    /// The referring document of builtin kind `kind`, or its part `part`.
    fn builtin_referring(kind: &str, id: impl Into<String>, part: Option<u32>) -> ReferringDoc {
        ReferringDoc::new(builtin(), &DocRef::new(kind, id), part).unwrap()
    }

    /// The alias resolution backlinks apply to a target.
    fn normalize_item_ref(store: &impl Store, project: &str, doc: &DocRef) -> Result<DocRef> {
        Ok(resolve_aliases(builtin(), store, project, doc)?.0)
    }
    use crate::document::Document;
    use crate::model::{
        AnchorState, CommentDoc, CommentDocKind, Priority, Review, ReviewComment,
        ReviewCommentStatus, ReviewState, Source,
    };
    use crate::ops::CreateTask;
    use crate::source::MemorySourceRepo;
    use crate::store::MemoryStore;
    use chrono::{TimeZone, Utc};

    /// [`backlinks`] over an item target — what every pre-commit-target
    /// test called directly.
    fn backlinks_to_item(
        store: &impl Store,
        project: &str,
        target: &ItemRef,
    ) -> Result<Vec<BacklinkEntry>> {
        backlinks(
            store,
            project,
            &BacklinkTarget::Item(target.clone().doc_ref()),
        )
    }

    fn setup() -> MemoryStore {
        let mut store = MemoryStore::new();
        crate::ops::init::init(&mut store).unwrap();
        crate::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        store
    }

    // --- BacklinkTarget ---

    #[test]
    fn backlink_target_label_for_item_and_commit() {
        let item: BacklinkTarget = DocRef::new("task", "fix-login").into();
        assert_eq!(item.label(), "task/fix-login");
        let commit = BacklinkTarget::Commit {
            rev: "a1b2c3d".to_string(),
        };
        assert_eq!(commit.label(), "src@a1b2c3d");
        let code = BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: Some("main".to_string()),
            lines: Some((3, Some(4))),
        };
        assert_eq!(code.label(), "src/src/lib.rs@main#L3-L4");
        let bare = BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: None,
            lines: None,
        };
        assert_eq!(bare.label(), "src/src/lib.rs");
    }

    #[test]
    fn an_anchor_reference_has_no_range_and_sorts_after_body_and_field() {
        let body = BacklinkRef::Body { byte_range: 9..20 };
        let field = BacklinkRef::Field {
            field: "head",
            via: None,
        };
        assert_eq!(BacklinkRef::Anchor.byte_range(), None);
        assert!(body.sort_key() < field.sort_key());
        assert!(field.sort_key() < BacklinkRef::Anchor.sort_key());
    }

    // --- The edge table over the builtin kinds ---

    /// A change review implementing plan `fix-it-plan`, written by hand: a
    /// change review needs a source repository to start.
    const EDGE_CHANGE_REVIEW: &str = "---
id: 2026-07-01-1430-c0de
author: ed
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  base: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
state: draft
created: 2026-07-01T14:30:00Z
implements: rdm:plan/fix-it-plan
comments:
- id: 1
  status: open
  body: First.
- id: 2
  status: open
  document: rdm:plan/fix-it-plan
  body: See [it](rdm:task/fix-it).
---

Summary.
";

    /// `path` of `store` rewritten by `edit`.
    fn edit_file(store: &mut MemoryStore, path: &str, edit: impl FnOnce(String) -> String) {
        let path = crate::store::RelPath::new(path).unwrap();
        let text = store.read(&path).unwrap();
        store.write(&path, edit(text)).unwrap();
    }

    /// The byte range of `link` within the body of the document at `path`.
    fn body_range(store: &MemoryStore, path: &str, link: &str) -> Range<usize> {
        let text = store
            .read(&crate::store::RelPath::new(path).unwrap())
            .unwrap();
        let (_, body) = crate::markdown::split_frontmatter(&text).unwrap();
        let start = body.find(link).unwrap();
        start..start + link.len()
    }

    fn field_path(segments: &[&str]) -> crate::edge::FieldPath {
        use crate::edge::PathSegment;
        crate::edge::FieldPath::new(
            segments
                .iter()
                .map(|s| match s.parse::<usize>() {
                    Ok(index) => PathSegment::Index(index),
                    Err(_) => PathSegment::Key((*s).to_string()),
                })
                .collect(),
        )
    }

    fn doc(kind: &str, id: &str) -> DocRef {
        DocRef::new(kind, id)
    }

    /// [`store_with_every_kind`](crate::builtin_kinds::every_kind_support) plus roadmap
    /// `next` (phase `phase-1-second`, depending on `live`), plan
    /// `second-plan` superseding `fix-it-plan`, a hand-written change review,
    /// `live`'s `phases` and `next`'s `dependencies` respelled bare, and a
    /// link to `task/fix-it` appended to every body.
    fn store_with_every_reference() -> (MemoryStore, String, String) {
        use crate::ops::{phase, plan, roadmap};
        let (mut store, ids) = crate::builtin_kinds::every_kind_support::store_with_every_kind();
        roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "p",
                slug: "next",
                title: "Next",
                body: Some("Next.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "p",
                roadmap: "next",
                slug: "second",
                title: "Second",
                number: Some(1),
                body: Some("Second.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        roadmap::add_dependency(&mut store, "p", "next", "live").unwrap();
        plan::create_plan(
            &mut store,
            crate::ops::CreatePlan {
                project: "p",
                slug: "second-plan",
                title: "Second plan",
                implements: "task/fix-it".parse().unwrap(),
                supersedes: Some("plan/fix-it-plan".parse().unwrap()),
                body: Some("Again.\n"),
            },
        )
        .unwrap();
        store
            .write(
                &crate::store::RelPath::new("projects/p/reviews/2026-07-01-1430-c0de.md").unwrap(),
                EDGE_CHANGE_REVIEW.to_string(),
            )
            .unwrap();
        edit_file(&mut store, "projects/p/roadmaps/live/roadmap.md", |t| {
            t.replacen("- rdm:phase/live/phase-1-first", "- phase-1-first", 1)
        });
        edit_file(&mut store, "projects/p/roadmaps/next/roadmap.md", |t| {
            t.replacen("- rdm:roadmap/live", "- live", 1)
        });
        let review = format!("projects/p/reviews/{}.md", ids.review);
        let run = format!("projects/p/runs/{}.md", ids.run);
        for path in [
            "projects/p/roadmaps/live/roadmap.md",
            "projects/p/roadmaps/live/phase-1-first.md",
            "projects/p/tasks/fix-it.md",
            "projects/p/plans/fix-it-plan.md",
            review.as_str(),
            run.as_str(),
        ] {
            edit_file(&mut store, path, |t| {
                format!("{t}\nSee [x](rdm:task/fix-it).\n")
            });
        }
        (store, ids.review, ids.run)
    }

    #[test]
    fn project_edges_cover_every_builtin_reference_source() {
        use crate::builtin_kinds::IMPLEMENTS;
        use crate::edge::{Edge, LINKS_TO, Locator, REFERS_TO};
        let (store, review, run) = store_with_every_reference();
        let to_task = || Link::Doc(doc("task", "fix-it"));
        let see = "[x](rdm:task/fix-it)";
        let body = |kind: &str, id: &str, path: &str| Edge {
            source: doc(kind, id),
            target: to_task(),
            rel: LINKS_TO,
            locator: Locator::Body {
                byte_range: body_range(&store, path, see),
            },
        };
        let field = |kind: &str, id: &str, rel: &'static str, path: &[&str], target: DocRef| Edge {
            source: doc(kind, id),
            target: Link::Doc(target),
            rel,
            locator: Locator::Field {
                path: field_path(path),
                part: None,
            },
        };
        let change = "2026-07-01-1430-c0de";
        let change_path = format!("projects/p/reviews/{change}.md");
        let comment_link = {
            let text = store
                .read(&crate::store::RelPath::new(&change_path).unwrap())
                .unwrap();
            assert!(text.contains("See [it](rdm:task/fix-it)."));
            let body = "See [it](rdm:task/fix-it).";
            4..body.len() - 1
        };
        let expected = vec![
            body("roadmap", "live", "projects/p/roadmaps/live/roadmap.md"),
            field(
                "roadmap",
                "live",
                "contains",
                &["phases", "0"],
                doc("phase", "live/phase-1-first"),
            ),
            field(
                "roadmap",
                "next",
                "contains",
                &["phases", "0"],
                doc("phase", "next/phase-1-second"),
            ),
            field(
                "roadmap",
                "next",
                "depends-on",
                &["dependencies", "0"],
                doc("roadmap", "live"),
            ),
            body(
                "phase",
                "live/phase-1-first",
                "projects/p/roadmaps/live/phase-1-first.md",
            ),
            body("task", "fix-it", "projects/p/tasks/fix-it.md"),
            body("plan", "fix-it-plan", "projects/p/plans/fix-it-plan.md"),
            field(
                "plan",
                "fix-it-plan",
                IMPLEMENTS,
                &["implements"],
                doc("task", "fix-it"),
            ),
            field(
                "plan",
                "second-plan",
                IMPLEMENTS,
                &["implements"],
                doc("task", "fix-it"),
            ),
            field(
                "plan",
                "second-plan",
                "supersedes",
                &["supersedes"],
                doc("plan", "fix-it-plan"),
            ),
            field(
                "review",
                change,
                IMPLEMENTS,
                &["implements"],
                doc("plan", "fix-it-plan"),
            ),
            Edge {
                source: doc("review", change),
                target: Link::Doc(doc("plan", "fix-it-plan")),
                rel: REFERS_TO,
                locator: Locator::Field {
                    path: field_path(&["comments", "1", "document"]),
                    part: Some(2),
                },
            },
            Edge {
                source: doc("review", change),
                target: to_task(),
                rel: LINKS_TO,
                locator: Locator::Part {
                    number: 2,
                    byte_range: comment_link,
                },
            },
            body(
                "review",
                &review,
                &format!("projects/p/reviews/{review}.md"),
            ),
            body("run", &run, &format!("projects/p/runs/{run}.md")),
        ];
        let table = project_edges(&store, "p").unwrap();
        assert_eq!(table.edges(), expected.as_slice());

        assert!(matches!(
            project_edges(&store, "no-such-project"),
            Err(Error::ProjectNotFound(name)) if name == "no-such-project"
        ));
    }

    #[test]
    fn an_undeclared_link_on_a_builtin_task_is_an_edge() {
        use crate::edge::{Edge, EdgeFilter, Locator, REFERS_TO};
        let (mut store, _) = crate::builtin_kinds::every_kind_support::store_with_every_kind();
        edit_file(&mut store, "projects/p/tasks/fix-it.md", |t| {
            t.replacen(
                "\n---\n",
                "\nsee_also: rdm:phase/live/1\nextra:\n  refs:\n  - rdm:task/fix-it\n---\n",
                1,
            )
        });
        let table = project_edges(&store, "p").unwrap();
        let undeclared = |path: &[&str], target: DocRef| Edge {
            source: doc("task", "fix-it"),
            target: Link::Doc(target),
            rel: REFERS_TO,
            locator: Locator::Field {
                path: field_path(path),
                part: None,
            },
        };
        let expected = [
            undeclared(&["see_also"], doc("phase", "live/1")),
            undeclared(&["extra", "refs", "0"], doc("task", "fix-it")),
        ];
        let read: Vec<Edge> = table
            .read(&EdgeFilter::new().rel(REFERS_TO))
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(read, expected);

        for target in ["phase/live/phase-1-first", "task/fix-it"] {
            let (kind, id) = target.split_once('/').unwrap();
            let found = backlinks(&store, "p", &BacklinkTarget::Item(doc(kind, id))).unwrap();
            assert!(
                found
                    .iter()
                    .all(|e| e.document != builtin_referring("task", "fix-it".to_string(), None)),
                "{target}: {found:?}"
            );
        }
    }

    #[test]
    fn a_review_with_a_corrupt_target_fails_a_backlinks_read() {
        let (mut store, _) = crate::builtin_kinds::every_kind_support::store_with_every_kind();
        store
            .write(
                &crate::store::RelPath::new("projects/p/reviews/2026-07-01-1430-c0de.md").unwrap(),
                EDGE_CHANGE_REVIEW.replacen("head: aaaa", "head: zzzz", 1),
            )
            .unwrap();
        let err = backlinks(&store, "p", &BacklinkTarget::Item(doc("task", "fix-it"))).unwrap_err();
        assert!(
            matches!(
                err,
                Error::InvalidStoredChangeRevision { field: "head", .. }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn review_comment_edges_carry_the_comment_number() {
        use crate::edge::EdgeFilter;
        let (mut store, _) = crate::builtin_kinds::every_kind_support::store_with_every_kind();
        store
            .write(
                &crate::store::RelPath::new("projects/p/reviews/2026-07-01-1430-c0de.md").unwrap(),
                EDGE_CHANGE_REVIEW.to_string(),
            )
            .unwrap();
        let table = project_edges(&store, "p").unwrap();
        let from_change = EdgeFilter::new().source_kind("review");
        let locators: Vec<(&str, Option<u32>, String)> = table
            .read(&from_change)
            .into_iter()
            .filter(|edge| edge.source.id() == "2026-07-01-1430-c0de")
            .map(|edge| {
                (
                    edge.rel,
                    edge.part(),
                    edge.field().map(str::to_string).unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            locators,
            [
                ("implements", None, "implements".to_string()),
                ("refers-to", Some(2), "comments".to_string()),
                ("links-to", Some(2), String::new()),
            ]
        );
        let document = table
            .read(&from_change.clone().field("comments"))
            .into_iter()
            .next()
            .unwrap()
            .clone();
        assert_eq!(
            document.locator,
            crate::edge::Locator::Field {
                path: field_path(&["comments", "1", "document"]),
                part: Some(2),
            }
        );
        let in_body = table
            .read(&from_change.rel(crate::edge::LINKS_TO))
            .into_iter()
            .find(|edge| edge.source.id() == "2026-07-01-1430-c0de")
            .unwrap()
            .clone();
        assert_eq!(
            in_body.locator,
            crate::edge::Locator::Part {
                number: 2,
                byte_range: 4..25,
            }
        );
    }

    // --- AC1: resolve_item_link never errors on a dangling target ---

    #[test]
    fn resolve_item_link_existing_task() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: true
            }
        );
    }

    #[test]
    fn resolve_item_link_dangling_task_never_errors() {
        let store = setup();
        let target = ItemRef::Task {
            slug: "never-existed".to_string(),
        };
        // .unwrap() here, not .is_ok() — proves the Ok path is a real
        // Resolved::Item, not merely that no panic occurred.
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: false
            }
        );
    }

    #[test]
    fn resolve_item_link_existing_roadmap() {
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        let target = ItemRef::Roadmap {
            roadmap: "auth".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: true
            }
        );
    }

    #[test]
    fn resolve_item_link_dangling_roadmap_never_errors() {
        let store = setup();
        let target = ItemRef::Roadmap {
            roadmap: "ghost".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: false
            }
        );
    }

    #[test]
    fn resolve_item_link_dangling_phase_in_unknown_roadmap_never_errors() {
        let store = setup();
        let target = ItemRef::Phase {
            roadmap: "ghost".to_string(),
            stem: "phase-1-design".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: false
            }
        );
    }

    #[test]
    fn resolve_item_link_dangling_phase_numeric_stem_unknown_roadmap_never_errors() {
        // Mirrors the test above but with a *numeric* stem, which is the
        // one shape that actually drives execution into
        // `resolve_phase_stem`'s `Err(RoadmapNotFound)` arm — a non-numeric
        // stem short-circuits before ever calling `list_phases`.
        let store = setup();
        let target = ItemRef::Phase {
            roadmap: "ghost".to_string(),
            stem: "1".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: false
            }
        );
    }

    #[test]
    fn resolve_item_link_dangling_phase_numeric_stem_not_found_in_known_roadmap_never_errors() {
        // The roadmap exists and has a phase 1, but phase 99 does not —
        // this drives `resolve_phase_stem`'s `Err(PhaseNotFound)` arm,
        // which `resolve_item_link` must also fold into `exists: false`
        // rather than propagating.
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "99".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: false
            }
        );
    }

    #[test]
    fn resolve_item_link_numeric_phase_stem_propagates_frontmatter_parse_error() {
        // A corrupted phase file discovered while resolving a numeric
        // stem is a genuine store failure, not a "doesn't exist" case —
        // it must propagate rather than fold into `exists: false` the way
        // RoadmapNotFound/PhaseNotFound do (see the two tests above).
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        // Overwrite the phase file with a `phase` field of the wrong
        // type — valid YAML syntax, invalid for `Phase::phase: u32` — so
        // `list_phases` (which `resolve_phase_stem` calls to resolve a
        // numeric stem) fails with a real `FrontmatterParse`, not a
        // not-found variant.
        store
            .write(
                &crate::paths::phase_path("demo", "auth", "phase-1-design"),
                "---\nphase: not-a-number\ntitle: Design\nstatus: not-started\n---\n\nBody.\n"
                    .to_string(),
            )
            .unwrap();
        let target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        };
        let err = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap_err();
        assert!(matches!(err, crate::error::Error::FrontmatterParse(_)));
    }

    #[test]
    fn normalize_item_ref_numeric_phase_stem_propagates_frontmatter_parse_error() {
        // Mirrors the `resolve_item_link` test above for
        // `normalize_item_ref`'s identical `Err(e) => Err(e)` fallthrough.
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        store
            .write(
                &crate::paths::phase_path("demo", "auth", "phase-1-design"),
                "---\nphase: not-a-number\ntitle: Design\nstatus: not-started\n---\n\nBody.\n"
                    .to_string(),
            )
            .unwrap();
        let item_ref = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        };
        let err = normalize_item_ref(&store, "demo", &item_ref.doc_ref()).unwrap_err();
        assert!(matches!(err, crate::error::Error::FrontmatterParse(_)));
    }

    #[test]
    fn resolve_item_link_existing_phase_by_stem() {
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-1-design".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: true
            }
        );
    }

    #[test]
    fn resolve_item_link_existing_phase_by_number() {
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        // The link's raw `stem` field is the bare number, unresolved — the
        // way a `Link::Doc` phase id looks when the author
        // wrote `rdm:phase/auth/1` rather than the real stem.
        let target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        };
        let resolved = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(
            resolved,
            Resolved::Item {
                target: target.doc_ref(),
                exists: true
            }
        );
    }

    // --- item_ref_path: the shared path-lookup `resolve_item_link` and
    // `rdm-cli`'s `link resolve`/`link list` both build on ---

    #[test]
    fn item_ref_path_roadmap_and_task() {
        let store = setup();
        assert_eq!(
            item_ref_path(
                &store,
                "demo",
                &ItemRef::Roadmap {
                    roadmap: "auth".to_string()
                }
                .doc_ref()
            )
            .unwrap()
            .as_str(),
            "projects/demo/roadmaps/auth/roadmap.md"
        );
        assert_eq!(
            item_ref_path(
                &store,
                "demo",
                &ItemRef::Task {
                    slug: "fix-login".to_string()
                }
                .doc_ref()
            )
            .unwrap()
            .as_str(),
            "projects/demo/tasks/fix-login.md"
        );
    }

    #[test]
    fn item_ref_path_normalizes_a_numeric_phase_stem_to_the_canonical_one() {
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        // Same path whether the caller names the phase by its canonical
        // stem or by its bare number — mirrors `resolve_item_link`'s own
        // existence check treating the two forms as equivalent.
        let by_number = item_ref_path(
            &store,
            "demo",
            &ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "1".to_string(),
            }
            .doc_ref(),
        )
        .unwrap();
        let by_stem = item_ref_path(
            &store,
            "demo",
            &ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }
            .doc_ref(),
        )
        .unwrap();
        assert_eq!(by_number, by_stem);
        assert_eq!(
            by_stem.as_str(),
            "projects/demo/roadmaps/auth/phase-1-design.md"
        );
    }

    #[test]
    fn item_ref_path_falls_back_to_the_stem_as_written_for_a_dangling_phase_reference() {
        let store = setup();
        // Unknown roadmap: never an error, per `resolve_item_link`'s
        // never-errors-on-dangling contract, which this shares.
        let path = item_ref_path(
            &store,
            "demo",
            &ItemRef::Phase {
                roadmap: "ghost".to_string(),
                stem: "3".to_string(),
            }
            .doc_ref(),
        )
        .unwrap();
        assert_eq!(path.as_str(), "projects/demo/roadmaps/ghost/3.md");
    }

    // --- resolve_link: the single dispatch entry point ---

    #[test]
    fn resolve_link_dispatches_item_links_to_resolve_item_link() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let via_resolve_link =
            resolve_link(&store, "demo", None, &Link::Doc(target.doc_ref())).unwrap();
        let via_resolve_item_link = resolve_item_link(&store, "demo", &target.doc_ref()).unwrap();
        assert_eq!(via_resolve_link, via_resolve_item_link);
        assert_eq!(
            via_resolve_link,
            Resolved::Item {
                target: target.doc_ref(),
                exists: true
            }
        );
    }

    #[test]
    fn resolve_link_dispatches_code_links_and_threads_containing_commit() {
        let store = setup();
        let link = Link::Code {
            path: "src/a.rs".to_string(),
            rev: None,
            lines: Some((5, Some(12))),
        };
        let resolved = resolve_link(&store, "demo", Some("abc123"), &link).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "src/a.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: Some((5, Some(12))),
                web_url: None,
            }
        );
    }

    #[test]
    fn resolve_link_dispatches_code_links_and_lets_explicit_rev_win_over_containing_commit() {
        let store = setup();
        let link = Link::Code {
            path: "src/a.rs".to_string(),
            rev: Some("def456".to_string()),
            lines: None,
        };
        let resolved = resolve_link(&store, "demo", Some("abc123"), &link).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "src/a.rs".to_string(),
                rev: Some("def456".to_string()),
                lines: None,
                web_url: None,
            }
        );
    }

    #[test]
    fn resolve_link_code_link_errors_project_not_found() {
        let store = setup();
        let link = Link::Code {
            path: "src/a.rs".to_string(),
            rev: None,
            lines: None,
        };
        let err = resolve_link(&store, "no-such-project", None, &link).unwrap_err();
        assert!(
            matches!(err, crate::error::Error::ProjectNotFound(name) if name == "no-such-project")
        );
    }

    // --- AC2: code link rev-default precedence ---

    #[test]
    fn resolve_code_link_falls_back_to_containing_commit() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: None,
        };
        let resolved = resolve_code_link(&project, Some("abc123"), "a/b.rs", None, None).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "a/b.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: None,
                web_url: None,
            }
        );
    }

    #[test]
    fn resolve_code_link_explicit_rev_overrides_stamp() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: None,
        };
        let resolved =
            resolve_code_link(&project, Some("abc123"), "a/b.rs", Some("def456"), None).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "a/b.rs".to_string(),
                rev: Some("def456".to_string()),
                lines: None,
                web_url: None,
            }
        );
    }

    #[test]
    fn resolve_code_link_no_stamp_no_explicit_rev_is_none() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: None,
        };
        let resolved = resolve_code_link(&project, None, "a/b.rs", None, None).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: None,
                web_url: None,
            }
        );
    }

    // --- AC3: web_url construction ---

    #[test]
    fn build_web_url_trailing_slash_is_normalized() {
        let with_slash = build_web_url("https://github.com/org/repo/", "main", "a/b.rs", None);
        let without_slash = build_web_url("https://github.com/org/repo", "main", "a/b.rs", None);
        assert_eq!(with_slash, without_slash);
        assert_eq!(with_slash, "https://github.com/org/repo/blob/main/a/b.rs");
    }

    #[test]
    fn build_web_url_line_fragment_formats() {
        assert_eq!(
            build_web_url(
                "https://github.com/org/repo",
                "main",
                "a.rs",
                Some((5, None))
            ),
            "https://github.com/org/repo/blob/main/a.rs#L5"
        );
        assert_eq!(
            build_web_url(
                "https://github.com/org/repo",
                "main",
                "a.rs",
                Some((5, Some(5)))
            ),
            "https://github.com/org/repo/blob/main/a.rs#L5"
        );
        assert_eq!(
            build_web_url(
                "https://github.com/org/repo",
                "main",
                "a.rs",
                Some((5, Some(12)))
            ),
            "https://github.com/org/repo/blob/main/a.rs#L5-L12"
        );
    }

    #[test]
    fn resolve_code_link_no_source_yields_no_web_url() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: None,
        };
        let resolved = resolve_code_link(&project, Some("abc123"), "a/b.rs", None, None).unwrap();
        assert!(matches!(resolved, Resolved::Code { web_url: None, .. }));
    }

    #[test]
    fn resolve_code_link_with_source_and_rev_builds_url() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: Some(Source {
                repo: "https://github.com/org/repo".to_string(),
                default_branch: None,
            }),
        };
        let resolved = resolve_code_link(
            &project,
            Some("abc123"),
            "a/b.rs",
            None,
            Some((5, Some(12))),
        )
        .unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "a/b.rs".to_string(),
                rev: Some("abc123".to_string()),
                lines: Some((5, Some(12))),
                web_url: Some("https://github.com/org/repo/blob/abc123/a/b.rs#L5-L12".to_string()),
            }
        );
    }

    #[test]
    fn resolve_code_link_with_source_no_rev_falls_back_to_default_branch() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: Some(Source {
                repo: "https://github.com/org/repo".to_string(),
                default_branch: Some("develop".to_string()),
            }),
        };
        let resolved = resolve_code_link(&project, None, "a/b.rs", None, None).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: None,
                web_url: Some("https://github.com/org/repo/blob/develop/a/b.rs".to_string()),
            }
        );
    }

    #[test]
    fn resolve_code_link_with_source_no_rev_no_default_branch_falls_back_to_main() {
        let project = Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: Some(Source {
                repo: "https://github.com/org/repo".to_string(),
                default_branch: None,
            }),
        };
        let resolved = resolve_code_link(&project, None, "a/b.rs", None, None).unwrap();
        assert_eq!(
            resolved,
            Resolved::Code {
                path: "a/b.rs".to_string(),
                rev: None,
                lines: None,
                web_url: Some("https://github.com/org/repo/blob/main/a/b.rs".to_string()),
            }
        );
    }

    // --- AC4: backlinks across roadmap/phase/task/review bodies ---

    fn write_review_fixture(store: &mut MemoryStore, project: &str, id: &str, target_body: &str) {
        let doc = Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: None,
                created_commit: None,
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: None,
                    body: target_body.to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: "Whole-document summary, no link here.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(store, project, id, &doc).unwrap();
    }

    #[test]
    fn backlinks_finds_references_across_all_document_kinds_with_stable_order() {
        let mut store = setup();

        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                body: Some("See [the fix](rdm:task/fix-login) for background."),
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("Depends on [fix](rdm:task/fix-login)."),
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "other-task",
                title: "Other",
                priority: Priority::Medium,
                tags: None,
                body: Some("Also mentions [fix](rdm:task/fix-login) in passing."),
            },
        )
        .unwrap();
        write_review_fixture(
            &mut store,
            "demo",
            "2026-07-01-1430-a1b2",
            "Please see [the fix](rdm:task/fix-login) before merging.",
        );

        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let first = backlinks_to_item(&store, "demo", &target).unwrap();
        assert_eq!(first.len(), 4);

        let docs: Vec<&ReferringDoc> = first.iter().map(|e| &e.document).collect();
        assert_eq!(
            docs,
            vec![
                &builtin_referring("roadmap", "auth".to_string(), None),
                &builtin_referring("phase", "auth/phase-1-design", None),
                &builtin_referring("task", "other-task".to_string(), None),
                &builtin_referring("review", "2026-07-01-1430-a1b2".to_string(), Some(1)),
            ]
        );

        // Stability: calling again yields the identical order.
        let second = backlinks_to_item(&store, "demo", &target).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn backlinks_does_not_deduplicate_repeated_references_in_one_document() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "twice",
                title: "Twice",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [fix](rdm:task/fix-login) and again [fix](rdm:task/fix-login)."),
            },
        )
        .unwrap();
        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &target).unwrap();
        assert_eq!(entries.len(), 2);
        assert_ne!(entries[0].byte_range(), entries[1].byte_range());
    }

    #[test]
    fn backlinks_scopes_a_comment_doc_pointer_without_error() {
        // A comment's `doc` field (roadmap-review phase scoping) is
        // orthogonal to backlink scanning, which reads only comment bodies —
        // confirm a comment carrying `doc` doesn't trip anything.
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        let doc = Document {
            frontmatter: Review {
                id: "2026-07-01-0800-cccc".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: Utc.with_ymd_and_hms(2026, 7, 1, 8, 0, 0).unwrap(),
                submitted: None,
                created_commit: None,
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 3,
                    doc: Some(CommentDoc {
                        kind: CommentDocKind::Phase,
                        stem: "phase-1-design".to_string(),
                    }),
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::TextQuote {
                        quote: "quoted".to_string(),
                        prefix: String::new(),
                        suffix: String::new(),
                    }),
                    body: "See [fix](rdm:task/fix-login).".to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(&mut store, "demo", "2026-07-01-0800-cccc", &doc).unwrap();

        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &target).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].document,
            builtin_referring("review", "2026-07-01-0800-cccc".to_string(), Some(3))
        );
    }

    #[test]
    fn backlinks_finds_reference_in_review_summary_body() {
        // The doc comment on `backlinks` promises a scan of "every ...
        // review body (and review comment)" — this covers the review's own
        // top-level body (`ReferringDoc::Review { comment: None, .. }`), which
        // every other review fixture in this file leaves link-free in
        // favor of putting the link in a comment.
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        let doc = Document {
            frontmatter: Review {
                id: "2026-07-01-0900-dddd".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: Utc.with_ymd_and_hms(2026, 7, 1, 9, 0, 0).unwrap(),
                submitted: None,
                created_commit: None,
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: None,
                    body: "No link in this comment.".to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: "Summary references [the fix](rdm:task/fix-login) directly.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(&mut store, "demo", "2026-07-01-0900-dddd", &doc).unwrap();

        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &target).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].document,
            builtin_referring("review", "2026-07-01-0900-dddd".to_string(), None)
        );
    }

    #[test]
    fn backlinks_matches_bare_number_phase_link_against_canonical_stem_target() {
        // Mirrors `resolve_item_link_existing_phase_by_number`: a link
        // written with rdm's bare-number phase shorthand
        // (`rdm:phase/auth/1`) must be found when querying with the
        // phase's canonical stem, which is the form any real caller
        // holding an actual Phase document will have.
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "references-by-number",
                title: "References by number",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [the phase](rdm:phase/auth/1) for background."),
            },
        )
        .unwrap();

        let target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-1-design".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &target).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].document,
            builtin_referring("task", "references-by-number".to_string(), None)
        );

        // And the reverse: querying with the bare-number form still finds
        // a link written with the canonical stem.
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "references-by-stem",
                title: "References by stem",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [the phase](rdm:phase/auth/phase-1-design) for background."),
            },
        )
        .unwrap();
        let numeric_target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "1".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &numeric_target).unwrap();
        assert_eq!(entries.len(), 2);
        let docs: Vec<&ReferringDoc> = entries.iter().map(|e| &e.document).collect();
        assert!(docs.contains(&&builtin_referring(
            "task",
            "references-by-number".to_string(),
            None
        )));
        assert!(docs.contains(&&builtin_referring(
            "task",
            "references-by-stem".to_string(),
            None
        )));
    }

    #[test]
    fn backlinks_numeric_target_in_unknown_roadmap_degrades_gracefully() {
        // Mirrors `resolve_item_link_dangling_phase_numeric_stem_unknown_roadmap_never_errors`
        // for `normalize_item_ref`'s identical fold-to-unchanged branch: a
        // numeric stem against a roadmap that doesn't exist must not error
        // out of `backlinks`, and (having nothing to normalize to) simply
        // finds no matches.
        let store = setup();
        let target = ItemRef::Phase {
            roadmap: "ghost".to_string(),
            stem: "1".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &target).unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn backlinks_numeric_target_not_found_in_known_roadmap_degrades_gracefully() {
        // Mirrors `resolve_item_link_dangling_phase_numeric_stem_not_found_in_known_roadmap_never_errors`:
        // the roadmap exists but has no phase 99, so `normalize_item_ref`
        // folds to the input unchanged instead of erroring, and `backlinks`
        // still completes successfully with no matches.
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: None,
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let target = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "99".to_string(),
        };
        let entries = backlinks_to_item(&store, "demo", &target).unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn backlinks_errors_project_not_found() {
        // Mirrors `resolve_link_code_link_errors_project_not_found`: a
        // genuine store failure (here, from `list_roadmaps`'s own
        // project-existence check) must propagate, not fold into an empty
        // result the way a dangling target does.
        let store = setup();
        let target = ItemRef::Task {
            slug: "fix-login".to_string(),
        };
        let err = backlinks_to_item(&store, "no-such-project", &target).unwrap_err();
        assert!(
            matches!(err, crate::error::Error::ProjectNotFound(name) if name == "no-such-project")
        );
    }

    #[test]
    fn backlinks_rejects_a_change_target() {
        // A change/<sha> target names source-repository commits, not a
        // plan-repo document — `crate::link::parse` already refuses to
        // build a linkable `Link::Doc` for one (`NotLinkable`), and the
        // sibling `link check`/`link list` commands reject it the same
        // actionable way. `backlinks` refuses it at the reference.
        let store = setup();
        let reference = format!("change/{}", "a".repeat(40));
        let err = parse_backlink_target(&store, "demo", &reference).unwrap_err();
        assert!(
            matches!(err, crate::error::Error::ChangeTargetHasNoDocument(_)),
            "expected ChangeTargetHasNoDocument, got {err:?}"
        );
        assert!(
            err.to_string()
                .contains("names commits in the source repository")
        );
    }

    // --- structural `implements` backlinks and the one-hop rule ---

    /// Seeds `demo` with a task, a plan implementing it, a change review
    /// implementing that plan, and a second plan that supersedes the first —
    /// the shape the one-hop and dedup rules are about.
    fn seed_implements_chain(store: &mut MemoryStore) {
        crate::ops::task::create_task(
            store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        crate::ops::plan::create_plan(
            store,
            crate::ops::plan::CreatePlan {
                project: "demo",
                slug: "plan-one",
                title: "Plan one",
                implements: ReviewTarget::from(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                supersedes: None,
                body: Some("Plan body."),
            },
        )
        .unwrap();
    }

    fn write_change_review(store: &mut MemoryStore, id: &str, implements: Option<ItemRef>) {
        let doc = Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "tester".to_string(),
                target: ReviewTarget::Change {
                    head: "a".repeat(40),
                    base: Some("b".repeat(40)),
                },
                state: ReviewState::Draft,
                verdict: None,
                created: chrono::Utc::now(),
                submitted: None,
                created_commit: None,
                implements,
                change_branch: None,
                follows: None,
                comments: Vec::new(),
            },
            body: "Summary.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(store, "demo", id, &doc).unwrap();
    }

    #[test]
    fn backlinks_emit_a_plans_implements_field_as_a_structural_reference() {
        let mut store = setup();
        seed_implements_chain(&mut store);
        let entries = backlinks_to_item(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-login".to_string(),
            },
        )
        .unwrap();
        assert_eq!(
            entries,
            vec![BacklinkEntry {
                document: builtin_referring("plan", "plan-one".to_string(), None),
                reference: BacklinkRef::Field {
                    field: "implements",
                    via: None
                },
            }]
        );
        // A frontmatter reference has no byte range, by construction.
        assert_eq!(entries[0].byte_range(), None);
    }

    #[test]
    fn backlinks_follow_exactly_one_hop_from_an_item_to_its_change_reviews() {
        let mut store = setup();
        seed_implements_chain(&mut store);
        write_change_review(
            &mut store,
            "2026-07-01-1200-aaaa",
            Some(ItemRef::Plan {
                slug: "plan-one".to_string(),
            }),
        );
        // A second-level chain: a review implementing a plan that
        // implements... a plan. Never followed.
        crate::ops::plan::create_plan(
            &mut store,
            crate::ops::plan::CreatePlan {
                project: "demo",
                slug: "plan-two",
                title: "Plan two",
                implements: ReviewTarget::from(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                supersedes: Some(ReviewTarget::from(ItemRef::Plan {
                    slug: "plan-one".to_string(),
                })),
                body: Some("Plan body."),
            },
        )
        .unwrap();

        let entries = backlinks_to_item(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-login".to_string(),
            },
        )
        .unwrap();
        let review_entries: Vec<_> = entries
            .iter()
            .filter(|e| e.document.doc().kind() == "review")
            .collect();
        assert_eq!(
            review_entries.len(),
            1,
            "expected exactly one review entry, got {review_entries:?}"
        );
        assert_eq!(
            review_entries[0].reference,
            BacklinkRef::Field {
                field: "implements",
                via: Some(
                    ItemRef::Plan {
                        slug: "plan-one".to_string()
                    }
                    .doc_ref()
                ),
            }
        );
    }

    #[test]
    fn backlinks_to_a_plan_name_its_change_reviews_directly() {
        let mut store = setup();
        seed_implements_chain(&mut store);
        write_change_review(
            &mut store,
            "2026-07-01-1200-aaaa",
            Some(ItemRef::Plan {
                slug: "plan-one".to_string(),
            }),
        );
        let entries = backlinks_to_item(
            &store,
            "demo",
            &ItemRef::Plan {
                slug: "plan-one".to_string(),
            },
        )
        .unwrap();
        // Direct: `via` is None, because the review names the plan itself.
        assert_eq!(
            entries,
            vec![BacklinkEntry {
                document: builtin_referring("review", "2026-07-01-1200-aaaa".to_string(), None),
                reference: BacklinkRef::Field {
                    field: "implements",
                    via: None
                },
            }]
        );
    }

    #[test]
    fn backlinks_never_emit_the_same_review_twice_through_two_plans() {
        let mut store = setup();
        seed_implements_chain(&mut store);
        // A second plan implementing the SAME task; the review implements
        // only the first, so it must still appear exactly once.
        crate::ops::plan::create_plan(
            &mut store,
            crate::ops::plan::CreatePlan {
                project: "demo",
                slug: "plan-two",
                title: "Plan two",
                implements: ReviewTarget::from(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                supersedes: None,
                body: Some("Plan body."),
            },
        )
        .unwrap();
        write_change_review(
            &mut store,
            "2026-07-01-1200-aaaa",
            Some(ItemRef::Plan {
                slug: "plan-one".to_string(),
            }),
        );
        let entries = backlinks_to_item(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-login".to_string(),
            },
        )
        .unwrap();
        let reviews = entries
            .iter()
            .filter(|e| e.document.doc().kind() == "review")
            .count();
        assert_eq!(
            reviews, 1,
            "expected no duplicate review entries: {entries:?}"
        );
        // Deterministic across repeated calls.
        let again = backlinks_to_item(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "fix-login".to_string(),
            },
        )
        .unwrap();
        assert_eq!(entries, again);
    }

    #[test]
    fn a_change_review_without_implements_contributes_no_backlink() {
        let mut store = setup();
        seed_implements_chain(&mut store);
        write_change_review(&mut store, "2026-07-01-1200-aaaa", None);
        let entries = backlinks_to_item(
            &store,
            "demo",
            &ItemRef::Plan {
                slug: "plan-one".to_string(),
            },
        )
        .unwrap();
        assert!(entries.is_empty(), "{entries:?}");
    }

    #[test]
    fn a_change_target_has_no_plan_repo_document() {
        let target = crate::model::ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        };
        assert!(matches!(
            target.document().unwrap_err(),
            crate::error::Error::ChangeTargetHasNoDocument(_)
        ));
    }

    #[test]
    fn a_doc_ref_of_an_unregistered_kind_resolves_broken() {
        let store = setup();
        let target = DocRef::new("change", "a".repeat(40));
        assert!(matches!(
            resolve_item_link(&store, "demo", &target).unwrap(),
            Resolved::Broken { .. }
        ));
        assert!(matches!(
            item_ref_path(&store, "demo", &target).unwrap_err(),
            crate::error::Error::UnregisteredKind(label) if label == target.label()
        ));
    }

    // --- commit links: rdm:src@<sha> ---

    fn project_with_source(repo: Option<&str>) -> Project {
        Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: repo.map(|repo| Source {
                repo: repo.to_string(),
                default_branch: None,
            }),
        }
    }

    #[test]
    fn resolve_link_commit_with_source_builds_commit_url() {
        for repo in [
            "https://github.com/org/repo",
            "https://github.com/org/repo/",
        ] {
            let resolved =
                resolve_commit_link(&project_with_source(Some(repo)), "a1b2c3d").unwrap();
            assert_eq!(
                resolved,
                Resolved::Commit {
                    rev: "a1b2c3d".to_string(),
                    web_url: Some("https://github.com/org/repo/commit/a1b2c3d".to_string()),
                }
            );
        }
    }

    #[test]
    fn resolve_link_commit_without_source_has_no_web_url() {
        let store = setup();
        let link = Link::Commit {
            rev: "a1b2c3d".to_string(),
        };
        let resolved = resolve_link(&store, "demo", None, &link).unwrap();
        assert_eq!(
            resolved,
            Resolved::Commit {
                rev: "a1b2c3d".to_string(),
                web_url: None,
            }
        );
        assert_eq!(
            resolve_commit_link(&project_with_source(None), "a1b2c3d").unwrap(),
            resolved
        );
    }

    #[test]
    fn resolve_link_commit_ignores_containing_commit() {
        let store = setup();
        let link = Link::Commit {
            rev: "a1b2c3d".to_string(),
        };
        let resolved = resolve_link(&store, "demo", Some("fffffff"), &link).unwrap();
        assert_eq!(
            resolved,
            Resolved::Commit {
                rev: "a1b2c3d".to_string(),
                web_url: None,
            }
        );
    }

    #[test]
    fn check_document_collects_commit_links_separately() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "has-commit",
                title: "Has commit",
                priority: Priority::Medium,
                tags: None,
                body: Some("Landed in [landed](rdm:src@a1b2c3d)."),
            },
        )
        .unwrap();
        let report = check_document(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "has-commit".to_string(),
            },
        )
        .unwrap();
        assert_eq!(report.commit_links.len(), 1);
        let finding = &report.commit_links[0];
        assert_eq!(finding.uri, "rdm:src@a1b2c3d");
        assert_eq!(finding.rev, "a1b2c3d");
        assert_eq!(
            finding.document,
            builtin_referring("task", "has-commit".to_string(), None)
        );
        assert!(report.code_links.is_empty());
        assert!(report.dangling.is_empty());
        assert!(report.diagnostics.is_empty());
        assert!(report.unresolved_commits.is_empty());
        assert_eq!(report.links_checked, 1);
        assert!(
            matches!(finding.reference, BacklinkRef::Body { ref byte_range } if byte_range.start < byte_range.end),
            "{:?}",
            finding.reference
        );
    }

    // --- a review's structural commit references: link check + backlinks ---

    const HEAD_SHA: &str = "aaaaaaa1aaaaaaa1aaaaaaa1aaaaaaa1aaaaaaa1";
    const BASE_SHA: &str = "bbbbbbb2bbbbbbb2bbbbbbb2bbbbbbb2bbbbbbb2";
    const FIX_SHA: &str = "ccccccc3ccccccc3ccccccc3ccccccc3ccccccc3";

    fn comment(id: u32, applied_commit: Option<&str>, body: &str) -> ReviewComment {
        ReviewComment {
            anchor_state: None,
            intended_path: None,
            document: None,
            id,
            doc: None,
            status: if applied_commit.is_some() {
                ReviewCommentStatus::Addressed
            } else {
                ReviewCommentStatus::Open
            },
            applied_commit: applied_commit.map(str::to_string),
            applied_commit_repo: None,
            anchor: None,
            body: body.to_string(),
            reply: None,
        }
    }

    fn write_review_with(
        store: &mut MemoryStore,
        id: &str,
        target: ReviewTarget,
        comments: Vec<ReviewComment>,
    ) {
        let doc = Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "tester".to_string(),
                target,
                state: ReviewState::Submitted,
                verdict: None,
                created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: None,
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                comments,
            },
            body: "Summary.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(store, "demo", id, &doc).unwrap();
    }

    /// A change review with head, base, an open comment and an addressed
    /// one, plus a task review whose addressed comment carries a plan-repo
    /// SHA equal to the change review's fix commit.
    fn seed_commit_reviews(store: &mut MemoryStore) {
        write_review_with(
            store,
            "2026-07-01-1430-chng",
            ReviewTarget::Change {
                head: HEAD_SHA.to_string(),
                base: Some(BASE_SHA.to_string()),
            },
            vec![
                comment(1, None, "Open."),
                comment(2, Some(FIX_SHA), "Fixed."),
            ],
        );
        crate::ops::task::create_task(
            store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        write_review_with(
            store,
            "2026-07-01-1431-task",
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            vec![comment(1, Some(FIX_SHA), "Plan-repo fix.")],
        );
    }

    fn field_ref(field: &'static str) -> BacklinkRef {
        BacklinkRef::Field { field, via: None }
    }

    fn review_doc(id: &str, comment: Option<u32>) -> ReferringDoc {
        builtin_referring("review", id.to_string(), comment)
    }

    #[test]
    fn check_project_collects_change_review_commit_refs_as_field_findings() {
        let mut store = setup();
        seed_commit_reviews(&mut store);
        let report = check_project(&store, "demo").unwrap();
        let found: Vec<(ReferringDoc, BacklinkRef, String, String)> = report
            .commit_links
            .iter()
            .map(|f| {
                (
                    f.document.clone(),
                    f.reference.clone(),
                    f.uri.clone(),
                    f.rev.clone(),
                )
            })
            .collect();
        let id = "2026-07-01-1430-chng";
        assert_eq!(
            found,
            vec![
                (
                    review_doc(id, None),
                    field_ref("head"),
                    format!("rdm:src@{HEAD_SHA}"),
                    HEAD_SHA.to_string()
                ),
                (
                    review_doc(id, None),
                    field_ref("base"),
                    format!("rdm:src@{BASE_SHA}"),
                    BASE_SHA.to_string()
                ),
                (
                    review_doc(id, Some(2)),
                    field_ref("applied_commit"),
                    format!("rdm:src@{FIX_SHA}"),
                    FIX_SHA.to_string()
                ),
            ]
        );
        // No body links anywhere: every checked link is a structural ref.
        assert_eq!(report.links_checked, 3);
        assert!(report.dangling.is_empty());
        assert!(report.diagnostics.is_empty());
    }

    #[test]
    fn check_project_ignores_plan_document_review_applied_commit() {
        let mut store = setup();
        seed_commit_reviews(&mut store);
        let report = check_project(&store, "demo").unwrap();
        assert!(
            report
                .commit_links
                .iter()
                .all(|f| f.document.doc() != &DocRef::new("review", "2026-07-01-1431-task")),
            "{:?}",
            report.commit_links
        );
    }

    /// [`seed_commit_reviews`], with the task review's applied commit
    /// re-recorded as a source-repository commit.
    fn seed_commit_reviews_with_source_fix_on_task_review(store: &mut MemoryStore) {
        seed_commit_reviews(store);
        write_review_with(
            store,
            "2026-07-01-1431-task",
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            vec![ReviewComment {
                applied_commit_repo: Some(crate::model::CommitRepo::Source),
                ..comment(1, Some(FIX_SHA), "Source fix.")
            }],
        );
    }

    #[test]
    fn check_project_collects_a_source_applied_commit_on_a_plan_document_review() {
        let mut store = setup();
        seed_commit_reviews_with_source_fix_on_task_review(&mut store);
        let report = check_project(&store, "demo").unwrap();
        assert!(
            report.commit_links.iter().any(|f| {
                f.document == review_doc("2026-07-01-1431-task", Some(1))
                    && f.reference == field_ref("applied_commit")
            }),
            "{:?}",
            report.commit_links
        );
    }

    #[test]
    fn backlinks_commit_target_finds_a_source_applied_commit_on_a_plan_document_review() {
        let mut store = setup();
        seed_commit_reviews_with_source_fix_on_task_review(&mut store);
        let entries = backlinks(&store, "demo", &commit_target(FIX_SHA)).unwrap();
        assert!(
            entries.contains(&BacklinkEntry {
                document: review_doc("2026-07-01-1431-task", Some(1)),
                reference: field_ref("applied_commit"),
            }),
            "{entries:?}"
        );
    }

    fn commit_target(rev: &str) -> BacklinkTarget {
        BacklinkTarget::Commit {
            rev: rev.to_string(),
        }
    }

    #[test]
    fn backlinks_commit_target_finds_change_review_head_base_and_applied_commit() {
        let mut store = setup();
        seed_commit_reviews(&mut store);
        let id = "2026-07-01-1430-chng";
        for (rev, doc, field) in [
            (HEAD_SHA, review_doc(id, None), "head"),
            (BASE_SHA, review_doc(id, None), "base"),
            (FIX_SHA, review_doc(id, Some(2)), "applied_commit"),
        ] {
            let entries = backlinks(&store, "demo", &commit_target(rev)).unwrap();
            assert_eq!(
                entries,
                vec![BacklinkEntry {
                    document: doc,
                    reference: field_ref(field),
                }],
                "for {field}"
            );
        }
    }

    #[test]
    fn backlinks_commit_target_matches_abbreviations_case_insensitively() {
        let mut store = setup();
        seed_commit_reviews(&mut store);
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "abbrev",
                title: "Abbrev",
                priority: Priority::Medium,
                tags: None,
                body: Some("Landed in [fix](rdm:src@ccccccc3)."),
            },
        )
        .unwrap();

        // A 7-char, upper-cased query matches the full stored head.
        let entries = backlinks(&store, "demo", &commit_target("AAAAAAA")).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].reference, field_ref("head"));

        // A full query matches an abbreviated body link and the stored SHA.
        let entries = backlinks(&store, "demo", &commit_target(FIX_SHA)).unwrap();
        assert_eq!(entries.len(), 2, "{entries:?}");
        assert_eq!(
            entries[0].document,
            builtin_referring("task", "abbrev".to_string(), None)
        );
        assert!(matches!(entries[0].reference, BacklinkRef::Body { .. }));
        assert_eq!(entries[1].reference, field_ref("applied_commit"));

        // A commit sharing no prefix matches nothing.
        let entries = backlinks(&store, "demo", &commit_target("ddddddd4")).unwrap();
        assert!(entries.is_empty(), "{entries:?}");
    }

    #[test]
    fn backlinks_commit_target_finds_body_commit_links() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "landed",
                title: "Landed",
                priority: Priority::Medium,
                tags: None,
                body: Some("Landed in [c](rdm:src@a1b2c3d)."),
            },
        )
        .unwrap();
        write_review_with(
            &mut store,
            "2026-07-01-1432-body",
            ReviewTarget::Item(ItemRef::Task {
                slug: "landed".to_string(),
            }),
            vec![comment(1, None, "See [c](rdm:src@a1b2c3d4).")],
        );
        let entries = backlinks(&store, "demo", &commit_target("a1b2c3d")).unwrap();
        let docs: Vec<&ReferringDoc> = entries.iter().map(|e| &e.document).collect();
        assert_eq!(
            docs,
            vec![
                &builtin_referring("task", "landed".to_string(), None),
                &review_doc("2026-07-01-1432-body", Some(1)),
            ]
        );
        assert!(
            entries
                .iter()
                .all(|e| matches!(e.reference, BacklinkRef::Body { .. }))
        );
    }

    #[test]
    fn backlinks_commit_target_ignores_plan_document_review_applied_commit() {
        let mut store = setup();
        seed_commit_reviews(&mut store);
        let entries = backlinks(&store, "demo", &commit_target(FIX_SHA)).unwrap();
        assert!(
            entries
                .iter()
                .all(|e| e.document.doc() != &DocRef::new("review", "2026-07-01-1431-task")),
            "{entries:?}"
        );
    }

    #[test]
    fn revs_match_is_prefix_and_case_insensitive() {
        assert!(revs_match("a1b2c3d", "A1B2C3D4E5"));
        assert!(revs_match("A1B2C3D4E5", "a1b2c3d"));
        assert!(!revs_match("a1b2c3e", "a1b2c3d4e5"));
    }

    #[test]
    fn parse_backlink_target_accepts_commit_and_item_forms() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "x",
                title: "X",
                priority: Priority::Medium,
                tags: None,
                body: None,
            },
        )
        .unwrap();
        for reference in ["rdm:src@a1b2c3d", "src@a1b2c3d"] {
            assert_eq!(
                parse_backlink_target(&store, "demo", reference).unwrap(),
                commit_target("a1b2c3d"),
                "{reference}"
            );
        }
        for reference in ["task/x", "rdm:task/x"] {
            assert_eq!(
                parse_backlink_target(&store, "demo", reference).unwrap(),
                BacklinkTarget::Item(
                    ItemRef::Task {
                        slug: "x".to_string()
                    }
                    .doc_ref()
                ),
                "{reference}"
            );
        }
    }

    #[test]
    fn parse_backlink_target_accepts_normalized_code_links() {
        let store = setup();
        assert_eq!(
            parse_backlink_target(&store, "demo", "rdm:src/src/lib.rs@main#L3-L4").unwrap(),
            BacklinkTarget::Code {
                path: "src/lib.rs".to_string(),
                rev: Some("main".to_string()),
                lines: Some((3, Some(4))),
            }
        );
        assert_eq!(
            parse_backlink_target(&store, "demo", "src/./src/lib.rs").unwrap(),
            BacklinkTarget::Code {
                path: "src/lib.rs".to_string(),
                rev: None,
                lines: None,
            }
        );
    }

    #[test]
    fn parse_backlink_target_rejects_unnormalizable_code_links_and_bad_commit_revs() {
        let store = setup();
        for reference in ["rdm:src/../x", "src/a.rs@"] {
            let err = parse_backlink_target(&store, "demo", reference).unwrap_err();
            assert!(
                matches!(&err, crate::error::Error::InvalidBacklinkTarget { reference: r, .. } if r == reference),
                "{reference}: {err:?}"
            );
        }
        let err = parse_backlink_target(&store, "demo", "src/a.rs@").unwrap_err();
        assert!(err.to_string().contains("empty revision"), "{err}");

        let err = parse_backlink_target(&store, "demo", "src@main").unwrap_err();
        assert!(
            matches!(err, crate::error::Error::InvalidBacklinkTarget { .. }),
            "{err:?}"
        );
        // Carries phase 1's rev hint.
        assert!(err.to_string().contains("git rev-parse"), "{err}");
    }

    // --- reverse lookup from a code location: `code_annotations` ---

    const H1: &str = "1111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222";
    const REVIEW_H1: &str = "2026-07-02-1000-rvw1";
    const LIB: &str = "src/lib.rs";

    fn anchored_comment(id: u32, path: &str, start_line: u32, end_line: u32) -> ReviewComment {
        ReviewComment {
            anchor_state: None,
            intended_path: None,
            document: None,
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: Some(Anchor::FileQuote {
                path: path.to_string(),
                quote: "fn main() {}".to_string(),
                occurrence: 1,
                start_line,
                end_line,
            }),
            body: "Anchored.".to_string(),
            reply: None,
        }
    }

    fn anchorless_comment(id: u32, state: AnchorState, intended: Option<&str>) -> ReviewComment {
        ReviewComment {
            anchor_state: Some(state),
            intended_path: intended.map(str::to_string),
            document: None,
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: None,
            body: "Anchorless.".to_string(),
            reply: None,
        }
    }

    /// Two heads each holding `src/lib.rs` (plus `README.md` at `H1`), with
    /// `main` → `H1` and `HEAD` at `H1`.
    fn code_source() -> MemorySourceRepo {
        MemorySourceRepo::new()
            .with_rev("main", H1)
            .with_rev(H2, H2)
            .with_file(H1, LIB, "fn main() {}\n")
            .with_file(H2, LIB, "fn main() {}\n")
            .with_file(H1, "README.md", "readme\n")
            .with_head(H1)
    }

    /// A change review at `H1` with a range comment (1), a failed-anchor
    /// file comment (2), a whole-document comment (3) and a comment whose
    /// intended path is gone (4); a task with a floating
    /// `rdm:src/src/lib.rs#L10`; and a phase stamped with `H2` linking the
    /// whole file.
    fn seed_code_annotations(store: &mut MemoryStore) {
        write_review_with(
            store,
            REVIEW_H1,
            ReviewTarget::Change {
                head: H1.to_string(),
                base: Some(BASE_SHA.to_string()),
            },
            vec![
                anchored_comment(1, LIB, 3, 4),
                anchorless_comment(2, AnchorState::OutsideHunk, Some(LIB)),
                anchorless_comment(3, AnchorState::WholeDocument, None),
                anchorless_comment(4, AnchorState::PathMissing, Some("src/gone.rs")),
            ],
        );
        crate::ops::task::create_task(
            store,
            CreateTask {
                project: "demo",
                slug: "floating",
                title: "Floating",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [x](rdm:src/src/lib.rs#L10)."),
            },
        )
        .unwrap();
        crate::ops::roadmap::create_roadmap(
            store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                body: None,
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("Touches [lib](rdm:src/src/lib.rs)."),
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let mut phase = crate::io::load_phase(store, "demo", "auth", "phase-1-design").unwrap();
        phase.frontmatter.commit = Some(H2.to_string());
        crate::io::write_phase(store, "demo", "auth", "phase-1-design", &phase).unwrap();
    }

    fn code_target(
        path: &str,
        rev: Option<&str>,
        lines: Option<(u32, Option<u32>)>,
    ) -> BacklinkTarget {
        BacklinkTarget::Code {
            path: path.to_string(),
            rev: rev.map(str::to_string),
            lines,
        }
    }

    fn lib_link(rev: Option<&str>, lines: Option<(u32, Option<u32>)>) -> Link {
        Link::Code {
            path: LIB.to_string(),
            rev: rev.map(str::to_string),
            lines,
        }
    }

    fn phase_doc() -> ReferringDoc {
        builtin_referring("phase", "auth/phase-1-design", None)
    }

    fn floating_doc() -> ReferringDoc {
        builtin_referring("task", "floating".to_string(), None)
    }

    /// `(document, level, link)` of each entry, for compact assertions.
    fn summarize(entries: &[CodeAnnotation]) -> Vec<(ReferringDoc, TargetLevel, String)> {
        entries
            .iter()
            .map(|e| (e.document.clone(), e.level, e.link.to_string()))
            .collect()
    }

    #[test]
    fn path_query_returns_range_and_file_comments_and_document_links() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        let entries = code_annotations(
            &store,
            &code_source(),
            "demo",
            &code_target(LIB, None, None),
        )
        .unwrap();
        let body = |e: &CodeAnnotation| matches!(e.reference, BacklinkRef::Body { .. });
        assert_eq!(
            entries.iter().map(body).collect::<Vec<_>>(),
            [true, true, false, false]
        );
        assert_eq!(
            entries[0],
            CodeAnnotation {
                document: phase_doc(),
                reference: entries[0].reference.clone(),
                link: lib_link(Some(H2), None),
                level: TargetLevel::File,
                reason: None,
                unverified: false,
            }
        );
        assert_eq!(
            entries[1],
            CodeAnnotation {
                document: floating_doc(),
                reference: entries[1].reference.clone(),
                link: lib_link(None, Some((10, None))),
                level: TargetLevel::Range,
                reason: None,
                unverified: false,
            }
        );
        assert_eq!(
            entries[2..],
            [
                CodeAnnotation {
                    document: review_doc(REVIEW_H1, Some(1)),
                    reference: BacklinkRef::Anchor,
                    link: lib_link(Some(H1), Some((3, Some(4)))),
                    level: TargetLevel::Range,
                    reason: None,
                    unverified: false,
                },
                CodeAnnotation {
                    document: review_doc(REVIEW_H1, Some(2)),
                    reference: BacklinkRef::Anchor,
                    link: lib_link(Some(H1), None),
                    level: TargetLevel::File,
                    reason: Some(TargetReason::Stored(AnchorState::OutsideHunk)),
                    unverified: false,
                },
            ]
        );
    }

    #[test]
    fn commit_query_returns_commit_level_comments_not_path_level_ones() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        let entries = code_annotations(&store, &code_source(), "demo", &commit_target(H1)).unwrap();
        assert_eq!(
            entries,
            vec![
                CodeAnnotation {
                    document: review_doc(REVIEW_H1, None),
                    reference: field_ref("head"),
                    link: Link::Commit {
                        rev: H1.to_string()
                    },
                    level: TargetLevel::Commit,
                    reason: None,
                    unverified: false,
                },
                CodeAnnotation {
                    document: review_doc(REVIEW_H1, Some(3)),
                    reference: BacklinkRef::Anchor,
                    link: Link::Commit {
                        rev: H1.to_string()
                    },
                    level: TargetLevel::Commit,
                    reason: Some(TargetReason::Stored(AnchorState::WholeDocument)),
                    unverified: false,
                },
                CodeAnnotation {
                    document: review_doc(REVIEW_H1, Some(4)),
                    reference: BacklinkRef::Anchor,
                    link: Link::Commit {
                        rev: H1.to_string()
                    },
                    level: TargetLevel::Commit,
                    reason: Some(TargetReason::Stored(AnchorState::PathMissing)),
                    unverified: false,
                },
            ]
        );
    }

    /// A comment about a plan-repo document targets that document, not the
    /// reviewed commit, so a commit query does not list it.
    #[test]
    fn commit_query_does_not_list_a_comment_about_a_plan_document() {
        let mut store = setup();
        let mut about_document = anchorless_comment(1, AnchorState::WholeDocument, None);
        about_document.document = Some(ItemRef::Task {
            slug: "floating".to_string(),
        });
        write_review_with(
            &mut store,
            "2026-07-02-1100-rvw2",
            ReviewTarget::Change {
                head: H2.to_string(),
                base: None,
            },
            vec![
                about_document,
                anchorless_comment(2, AnchorState::WholeDocument, None),
            ],
        );
        let entries = code_annotations(&store, &code_source(), "demo", &commit_target(H2)).unwrap();
        let comments: Vec<Option<u32>> = entries
            .iter()
            .filter(|e| e.document.doc().kind() == "review")
            .map(|e| e.document.part())
            .collect();
        assert_eq!(comments, vec![None, Some(2)], "{entries:?}");
        assert!(
            entries.iter().all(|e| e.level == TargetLevel::Commit),
            "{entries:?}"
        );
    }

    #[test]
    fn commit_query_resolves_its_sha_in_the_source_repository() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        // An abbreviation is expanded exactly by the source repository.
        let source = code_source().with_rev(&H1[..7], H1);
        let entries = code_annotations(&store, &source, "demo", &commit_target(&H1[..7])).unwrap();
        assert_eq!(entries.len(), 3, "{entries:?}");
        // A SHA the checkout lacks is an error, not an empty answer.
        let err =
            code_annotations(&store, &source, "demo", &commit_target("deadbeef")).unwrap_err();
        assert!(
            matches!(&err, crate::error::Error::SourceRevisionNotFound { rev, .. } if rev == "deadbeef"),
            "{err:?}"
        );
    }

    #[test]
    fn path_query_never_infers_from_a_diff() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        let source = code_source().with_diff(BASE_SHA, H1, LIB, "@@ -1 +1 @@\n-a\n+b\n");
        let entries =
            code_annotations(&store, &source, "demo", &code_target(LIB, None, None)).unwrap();
        for absent in [3, 4] {
            assert!(
                entries
                    .iter()
                    .all(|e| e.document != review_doc(REVIEW_H1, Some(absent))),
                "comment {absent} matched a path query: {entries:?}"
            );
        }
    }

    #[test]
    fn revision_narrowing() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        let query = |rev: &str| {
            summarize(
                &code_annotations(
                    &store,
                    &code_source(),
                    "demo",
                    &code_target(LIB, Some(rev), None),
                )
                .unwrap(),
            )
        };
        let at_h1 = vec![
            (
                review_doc(REVIEW_H1, Some(1)),
                TargetLevel::Range,
                format!("rdm:src/src/lib.rs@{H1}#L3-L4"),
            ),
            (
                review_doc(REVIEW_H1, Some(2)),
                TargetLevel::File,
                format!("rdm:src/src/lib.rs@{H1}"),
            ),
        ];
        assert_eq!(query(H1), at_h1);
        // A branch name resolves through `rev_parse`.
        assert_eq!(query("main"), at_h1);
        assert_eq!(
            query(H2),
            vec![(
                phase_doc(),
                TargetLevel::File,
                format!("rdm:src/src/lib.rs@{H2}")
            )]
        );
        // The floating link is pinned to nothing: absent from every revision
        // query, present without one.
        for rev in [H1, "main", H2] {
            assert!(query(rev).iter().all(|(d, ..)| *d != floating_doc()));
        }
        let all = code_annotations(
            &store,
            &code_source(),
            "demo",
            &code_target(LIB, None, None),
        )
        .unwrap();
        assert!(all.iter().any(|e| e.document == floating_doc()));
    }

    #[test]
    fn line_narrowing() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        let docs = |lines| -> Vec<ReferringDoc> {
            code_annotations(
                &store,
                &code_source(),
                "demo",
                &code_target(LIB, None, Some(lines)),
            )
            .unwrap()
            .into_iter()
            .map(|e| e.document)
            .collect()
        };
        // L3-L4 overlaps L4-L8; the file-level comment and whole-file phase
        // link annotate every line.
        assert_eq!(
            docs((4, Some(8))),
            vec![
                phase_doc(),
                review_doc(REVIEW_H1, Some(1)),
                review_doc(REVIEW_H1, Some(2)),
            ]
        );
        // L20 overlaps neither L3-L4 nor the floating L10.
        assert_eq!(
            docs((20, None)),
            vec![phase_doc(), review_doc(REVIEW_H1, Some(2))]
        );
    }

    #[test]
    fn empty_versus_missing_versus_unresolvable() {
        use crate::error::Error;
        let mut store = setup();
        seed_code_annotations(&mut store);
        let source = code_source().with_object_kind(H1, "src", SourceObjectKind::Tree);
        let query = |source: &MemorySourceRepo, target: BacklinkTarget| {
            code_annotations(&store, source, "demo", &target)
        };

        assert_eq!(
            query(&source, code_target("README.md", None, None)).unwrap(),
            vec![]
        );
        let err = query(&source, code_target("src/nope.rs", None, None)).unwrap_err();
        assert!(
            matches!(&err, Error::SourcePathNotFound { path, rev } if path == "src/nope.rs" && rev == H1),
            "{err:?}"
        );
        let err = query(&source, code_target("src", None, None)).unwrap_err();
        assert!(
            matches!(
                &err,
                Error::SourcePathNotAFile {
                    found: SourceObjectKind::Tree,
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(err.to_string().contains("is a directory"), "{err}");
        let err = query(&source, code_target(LIB, Some("deadbeef"), None)).unwrap_err();
        assert!(
            matches!(&err, Error::SourceRevisionNotFound { rev, .. } if rev == "deadbeef"),
            "{err:?}"
        );
        // An unreadable repository propagates, distinct from empty or missing.
        let err = query(
            &source.clone().with_failing_head(),
            code_target("README.md", None, None),
        )
        .unwrap_err();
        assert!(matches!(err, Error::Git(_)), "{err:?}");
        // An unborn HEAD is a missing revision.
        let unborn = MemorySourceRepo::new().with_file(H1, "README.md", "readme\n");
        let err = query(&unborn, code_target("README.md", None, None)).unwrap_err();
        assert!(
            matches!(&err, Error::SourceRevisionNotFound { rev, .. } if rev == "HEAD"),
            "{err:?}"
        );
    }

    #[test]
    fn a_path_absent_at_head_but_annotated_earlier_returns_its_entries() {
        let mut store = setup();
        write_review_with(
            &mut store,
            REVIEW_H1,
            ReviewTarget::Change {
                head: H1.to_string(),
                base: Some(BASE_SHA.to_string()),
            },
            vec![anchorless_comment(
                1,
                AnchorState::OutsideHunk,
                Some("src/old.rs"),
            )],
        );
        // `src/old.rs` exists at H1 only; HEAD is H2.
        let source = MemorySourceRepo::new()
            .with_rev(H1, H1)
            .with_rev(H2, H2)
            .with_file(H1, "src/old.rs", "old\n")
            .with_file(H2, LIB, "lib\n")
            .with_head(H2);
        let entries = code_annotations(
            &store,
            &source,
            "demo",
            &code_target("src/old.rs", None, None),
        )
        .unwrap();
        assert_eq!(
            summarize(&entries),
            vec![(
                review_doc(REVIEW_H1, Some(1)),
                TargetLevel::File,
                format!("rdm:src/src/old.rs@{H1}")
            )]
        );
    }

    #[test]
    fn head_missing_is_an_unverified_file_match() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        let source = code_source().with_missing_rev(H1);
        let entries =
            code_annotations(&store, &source, "demo", &code_target(LIB, None, None)).unwrap();
        let comment_2 = entries
            .iter()
            .find(|e| e.document == review_doc(REVIEW_H1, Some(2)))
            .expect("the intended-path comment is returned");
        assert_eq!(comment_2.level, TargetLevel::File);
        assert!(comment_2.unverified);
    }

    /// Seeds a task whose body is `[x](<uri>)`.
    fn seed_linking_task(store: &mut MemoryStore, slug: &str, uri: &str) {
        let body = format!("See [x]({uri}).");
        crate::ops::task::create_task(
            store,
            CreateTask {
                project: "demo",
                slug,
                title: slug,
                priority: Priority::Medium,
                tags: None,
                body: Some(&body),
            },
        )
        .unwrap();
    }

    fn task_doc(slug: &str) -> ReferringDoc {
        builtin_referring("task", slug.to_string(), None)
    }

    // --- verify_source_links: link check's verification over the port ---

    /// The code-link finding for `path` in `report`, by path and revision.
    fn code_link<'a>(
        report: &'a LinkCheckReport,
        path: &str,
        rev: Option<&str>,
    ) -> &'a CodeLinkFinding {
        report
            .code_links
            .iter()
            .find(|l| l.path == path && l.rev.as_deref() == rev)
            .unwrap_or_else(|| panic!("no code link {path}@{rev:?}"))
    }

    fn missing(link: &CodeLinkFinding, rev: &str) -> MissingAtRevFinding {
        MissingAtRevFinding {
            document: link.document.clone(),
            byte_range: link.byte_range.clone(),
            path: link.path.clone(),
            rev: rev.to_string(),
        }
    }

    #[test]
    fn verify_source_links_records_missing_paths_and_unresolved_commits() {
        let mut store = setup();
        let good = "1".repeat(40);
        let unknown = "2".repeat(40);
        let failing = "3".repeat(40);
        let body = format!(
            "[a](rdm:src/src/lib.rs@main) [b](rdm:src/src@main) \
             [c](rdm:src/vendor/lib@main) [d](rdm:src/gone.rs@main) \
             [e](rdm:src/src/lib.rs@gone-branch) \
             [f](rdm:src@{good}) [g](rdm:src@{unknown}) [h](rdm:src@{failing})"
        );
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "kinds",
                title: "Kinds",
                priority: Priority::Medium,
                tags: None,
                body: Some(&body),
            },
        )
        .unwrap();
        let source = MemorySourceRepo::new()
            .with_rev("main", &good)
            .with_file("main", "src/lib.rs", "fn main() {}\n")
            .with_object_kind("main", "src", SourceObjectKind::Tree)
            .with_object_kind("main", "vendor/lib", SourceObjectKind::Gitlink)
            .with_failing_rev_parse(&failing);

        let mut report = check_project(&store, "demo").unwrap();
        assert!(report.missing_at_rev.is_empty());
        assert!(report.unresolved_commits.is_empty());
        verify_source_links(&source, "main", &mut report);

        assert_eq!(
            report.missing_at_rev,
            vec![
                missing(code_link(&report, "vendor/lib", Some("main")), "main"),
                missing(code_link(&report, "gone.rs", Some("main")), "main"),
            ],
            "a file and a directory are present, an unresolvable rev is skipped"
        );
        let unknown_link = report
            .commit_links
            .iter()
            .find(|l| l.rev == unknown)
            .unwrap()
            .clone();
        assert_eq!(
            report.unresolved_commits,
            vec![unknown_link],
            "a resolvable commit verifies and a failing lookup is skipped"
        );
    }

    #[test]
    fn verify_source_links_uses_the_default_rev_only_for_unpinned_links() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "unpinned",
                title: "Unpinned",
                priority: Priority::Medium,
                tags: None,
                body: Some("[a](rdm:src/gone.rs) [b](rdm:src/gone.rs@main)"),
            },
        )
        .unwrap();
        let source = MemorySourceRepo::new()
            .with_rev("main", &"1".repeat(40))
            .with_rev("topic", &"2".repeat(40))
            .with_file("main", "gone.rs", "gone\n");

        let mut report = check_project(&store, "demo").unwrap();
        verify_source_links(&source, "main", &mut report);
        assert!(
            report.missing_at_rev.is_empty(),
            "{:?}",
            report.missing_at_rev
        );

        let mut report = check_project(&store, "demo").unwrap();
        verify_source_links(&source, "topic", &mut report);
        assert_eq!(
            report.missing_at_rev,
            vec![missing(code_link(&report, "gone.rs", None), "topic")],
            "only the unpinned link is read at the default revision"
        );
    }

    /// A [`MemorySourceRepo`] whose `rev_parse` rejects option-shaped input
    /// with [`Error::InvalidChangeRevisionInput`], the way the real git
    /// adapter does before any subprocess.
    struct RejectsOptionShaped(MemorySourceRepo);

    impl SourceRepo for RejectsOptionShaped {
        fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
            if rev.starts_with('-') {
                return Err(rdm_kernel::Error::InvalidRevisionInput(rev.to_string()));
            }
            self.0.rev_parse(rev)
        }
        fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<crate::source::SourceEntry> {
            if rev.starts_with('-') {
                return Err(rdm_kernel::Error::InvalidRevisionInput(rev.to_string()));
            }
            self.0.read_at(rev, path)
        }
        fn unified_diff(
            &self,
            base: &str,
            head: &str,
            path: &str,
        ) -> rdm_kernel::Result<Option<String>> {
            self.0.unified_diff(base, head, path)
        }
    }

    /// The comments a path query at `H1` returns from the shared seed.
    fn lib_comments_at_h1() -> Vec<ReferringDoc> {
        vec![
            review_doc(REVIEW_H1, Some(1)),
            review_doc(REVIEW_H1, Some(2)),
        ]
    }

    #[test]
    fn revision_query_omits_a_document_whose_revision_does_not_resolve() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        // `gone-branch` is not in the source: `rev_parse` misses (`Ok(None)`).
        seed_linking_task(&mut store, "gone", "rdm:src/src/lib.rs@gone-branch");
        // A resolvable sibling proves the walk carries on past the miss.
        seed_linking_task(&mut store, "on-main", "rdm:src/src/lib.rs@main");
        let entries = code_annotations(
            &store,
            &code_source(),
            "demo",
            &code_target(LIB, Some(H1), None),
        )
        .unwrap();
        let docs: Vec<ReferringDoc> = entries.into_iter().map(|e| e.document).collect();
        let mut expected = vec![task_doc("on-main")];
        expected.extend(lib_comments_at_h1());
        assert_eq!(docs, expected);
    }

    #[test]
    fn revision_query_omits_a_document_whose_revision_is_option_shaped() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        seed_linking_task(&mut store, "optiony", "rdm:src/src/lib.rs@--all");
        seed_linking_task(&mut store, "on-main", "rdm:src/src/lib.rs@main");
        let entries = code_annotations(
            &store,
            &RejectsOptionShaped(code_source()),
            "demo",
            &code_target(LIB, Some(H1), None),
        )
        .unwrap();
        let docs: Vec<ReferringDoc> = entries.into_iter().map(|e| e.document).collect();
        let mut expected = vec![task_doc("on-main")];
        expected.extend(lib_comments_at_h1());
        assert_eq!(docs, expected);
    }

    #[test]
    fn revision_query_propagates_a_document_revision_git_failure() {
        let mut store = setup();
        seed_code_annotations(&mut store);
        seed_linking_task(&mut store, "broken", "rdm:src/src/lib.rs@broken-branch");
        let source = code_source().with_failing_rev_parse("broken-branch");
        let err = code_annotations(&store, &source, "demo", &code_target(LIB, Some(H1), None))
            .unwrap_err();
        assert!(matches!(&err, Error::Git(_)), "{err:?}");
    }

    #[test]
    fn item_and_code_targets_are_refused_by_the_other_function() {
        let store = setup();
        let err = backlinks(&store, "demo", &code_target(LIB, None, None)).unwrap_err();
        assert!(
            matches!(err, crate::error::Error::InvalidBacklinkTarget { .. }),
            "{err:?}"
        );
        let item = BacklinkTarget::Item(
            ItemRef::Task {
                slug: "x".to_string(),
            }
            .doc_ref(),
        );
        let err = code_annotations(&store, &code_source(), "demo", &item).unwrap_err();
        assert!(
            matches!(err, crate::error::Error::InvalidBacklinkTarget { .. }),
            "{err:?}"
        );
    }

    // --- `link check` / `check_project` / `check_document` ---

    #[test]
    fn check_document_clean_task_reports_zero_broken() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "clean",
                title: "Clean",
                priority: Priority::Medium,
                tags: None,
                body: Some("No links here."),
            },
        )
        .unwrap();
        let report = check_document(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "clean".to_string(),
            },
        )
        .unwrap();
        assert!(report.dangling.is_empty());
        assert!(report.diagnostics.is_empty());
        assert!(report.code_links.is_empty());
        assert_eq!(report.links_checked, 0);
    }

    #[test]
    fn check_document_finds_dangling_link_with_uri_and_target() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "has-dangling",
                title: "Has dangling",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [ghost](rdm:task/does-not-exist) for context."),
            },
        )
        .unwrap();
        let target = ItemRef::Task {
            slug: "has-dangling".to_string(),
        };
        let report = check_document(&store, "demo", &target).unwrap();
        assert_eq!(report.dangling.len(), 1);
        let dangling = &report.dangling[0];
        assert_eq!(
            dangling.document,
            builtin_referring("task", "has-dangling".to_string(), None)
        );
        assert_eq!(dangling.uri, "rdm:task/does-not-exist");
        assert_eq!(
            dangling.target,
            ItemRef::Task {
                slug: "does-not-exist".to_string()
            }
            .doc_ref()
        );
        assert_eq!(report.links_checked, 1);
    }

    #[test]
    fn check_document_existing_target_is_not_dangling() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                priority: Priority::Medium,
                tags: None,
                body: Some("Body."),
            },
        )
        .unwrap();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "referrer",
                title: "Referrer",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [fix](rdm:task/fix-login)."),
            },
        )
        .unwrap();
        let report = check_document(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "referrer".to_string(),
            },
        )
        .unwrap();
        assert!(report.dangling.is_empty());
        assert_eq!(report.links_checked, 1);
    }

    #[test]
    fn check_document_roadmap_scope_does_not_fan_out_into_phases() {
        // A dangling link in a phase body must not surface when the check
        // is scoped to the roadmap itself — `--on roadmap/<slug>` checks
        // only the roadmap's own body.
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                body: Some("No links in the roadmap body."),
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("See [ghost](rdm:task/does-not-exist)."),
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let report = check_document(
            &store,
            "demo",
            &ItemRef::Roadmap {
                roadmap: "auth".to_string(),
            },
        )
        .unwrap();
        assert!(report.dangling.is_empty());
        assert_eq!(report.links_checked, 0);
    }

    #[test]
    fn check_document_numeric_phase_stem_resolves_and_reports_canonical_doc_ref() {
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("See [ghost](rdm:task/does-not-exist)."),
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let report = check_document(
            &store,
            "demo",
            &ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "1".to_string(),
            },
        )
        .unwrap();
        assert_eq!(report.dangling.len(), 1);
        assert_eq!(
            report.dangling[0].document,
            builtin_referring("phase", "auth/phase-1-design", None)
        );
    }

    #[test]
    fn check_document_task_not_found_errors() {
        let store = setup();
        let err = check_document(
            &store,
            "demo",
            &ItemRef::Task {
                slug: "never-existed".to_string(),
            },
        )
        .unwrap_err();
        assert!(matches!(err, crate::error::Error::TaskNotFound(slug) if slug == "never-existed"));
    }

    #[test]
    fn check_project_aggregates_dangling_links_and_code_links_across_documents() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "a",
                title: "A",
                priority: Priority::Medium,
                tags: None,
                body: Some("See [ghost](rdm:task/missing) and [src](rdm:src/a/b.rs@abc#L5)."),
            },
        )
        .unwrap();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "b",
                title: "B",
                priority: Priority::Medium,
                tags: None,
                body: Some("Also [ghost2](rdm:task/missing2)."),
            },
        )
        .unwrap();

        let report = check_project(&store, "demo").unwrap();
        assert_eq!(report.dangling.len(), 2);
        assert_eq!(report.code_links.len(), 1);
        assert_eq!(report.code_links[0].path, "a/b.rs");
        assert_eq!(report.code_links[0].rev, Some("abc".to_string()));
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.links_checked, 3);
    }

    #[test]
    fn check_project_collects_parse_diagnostics() {
        let mut store = setup();
        crate::ops::task::create_task(
            &mut store,
            CreateTask {
                project: "demo",
                slug: "bad-link",
                title: "Bad link",
                priority: Priority::Medium,
                tags: None,
                body: Some("A [bad](rdm:foo/bar) link."),
            },
        )
        .unwrap();
        let report = check_project(&store, "demo").unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].diagnostic.uri, "rdm:foo/bar");
        assert!(report.dangling.is_empty());
    }

    #[test]
    fn check_project_errors_project_not_found() {
        let store = setup();
        let err = check_project(&store, "no-such-project").unwrap_err();
        assert!(
            matches!(err, crate::error::Error::ProjectNotFound(name) if name == "no-such-project")
        );
    }

    #[test]
    fn load_document_body_resolves_numeric_phase_stem() {
        let mut store = setup();
        crate::ops::roadmap::create_roadmap(
            &mut store,
            crate::ops::CreateRoadmap {
                project: "demo",
                slug: "auth",
                title: "Auth",
                ..Default::default()
            },
        )
        .unwrap();
        crate::ops::phase::create_phase(
            &mut store,
            crate::ops::CreatePhase {
                project: "demo",
                roadmap: "auth",
                slug: "design",
                title: "Design",
                number: Some(1),
                body: Some("Phase body."),
                tags: None,
                difficulty: crate::ops::DifficultyUpdate::Keep,
                model: crate::ops::ModelTierUpdate::Keep,
            },
        )
        .unwrap();
        let (doc_ref, body, _commit) = load_document_body(
            &store,
            "demo",
            &ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "1".to_string(),
            },
        )
        .unwrap();
        assert_eq!(
            doc_ref,
            builtin_referring("phase", "auth/phase-1-design", None)
        );
        assert_eq!(body.trim(), "Phase body.");
    }
}
