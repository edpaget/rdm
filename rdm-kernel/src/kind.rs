//! The kind registry: for each kind of document, where its documents live,
//! how they are identified, which frontmatter field can stand in for part
//! of an identifier, which fields carry its title and status, and which
//! fields refer to other documents.
//!
//! A kind is declared as data, a [`KindSpec`](crate::kind::KindSpec), and
//! registered on a [`KindRegistry`](crate::kind::KindRegistry). The registry
//! then locates a document of the kind
//! ([`KindRegistry::path`](crate::kind::KindRegistry::path)), enumerates the
//! documents of the kind in a store
//! ([`KindRegistry::enumerate`](crate::kind::KindRegistry::enumerate)), tells
//! which kind a path belongs to
//! ([`KindRegistry::classify`](crate::kind::KindRegistry::classify)) and
//! resolves an alias to the identifier it stands for
//! ([`KindRegistry::resolve_alias`](crate::kind::KindRegistry::resolve_alias)). Nothing in this module
//! knows any particular kind: registering a new kind with its own layout
//! makes its documents locatable and enumerable without changing it.
//!
//! A reference to one document is a [`DocRef`](crate::kind::DocRef), its
//! kind's name and its ID;
//! [`KindRegistry::doc_ref`](crate::kind::KindRegistry::doc_ref) checks one
//! against the registered kinds and
//! [`KindRegistry::doc_path`](crate::kind::KindRegistry::doc_path) locates
//! it. A registry can also reserve a name
//! ([`KindRegistry::reserve`](crate::kind::KindRegistry::reserve)) so that no
//! kind takes it.
//!
//! # Templates
//!
//! A kind's ID and each of its layouts are templates of `/`-separated
//! segments. A segment is either a literal (`widgets`), or a single
//! variable with optional literal text before and after it (`{widget}`,
//! `{widget}.md`, `w-{widget}.md`). A variable name is made of `a`–`z` and
//! `_`, and appears at most once in a template.
//!
//! Every layout binds the reserved scope variable `{project}` plus exactly
//! the variables of the ID template; no ID template may use `{project}`.
//!
//! A segment matches an entry name that starts with its leading text and
//! ends with its trailing text; the variable's value is what lies between,
//! and may be empty. When a path matches layouts of more than one kind, it
//! belongs to the layout with the most literal bytes, and among equals, to
//! the one registered first.

use std::collections::BTreeMap;
use std::fmt;

use crate::doc::Doc;
use crate::error::{Error, Result, ViewError};
use crate::store::{DirEntryKind, RelPath, Store, read_listed};

/// The reserved scope variable every layout binds and no ID may use.
const SCOPE: &str = "project";

/// The variable a reference field's relative template substitutes the
/// entry's value for.
const VALUE: &str = "value";

/// The name of the source repository in a link (`rdm:src/<path>`,
/// `rdm:src@<sha>`): never a kind, so no registration may take it.
pub const SRC: &str = "src";

/// Kind names no registration may take.
const RESERVED_NAMES: &[&str] = &[SRC];

/// A check run over a document's stored text before its alias field is
/// read, so a document the kind's typed view refuses fails the lookup the
/// way loading it would.
///
/// A refusal is a [`ViewError`] carrying the registrant's own error; the
/// kernel raises it as [`Error::ViewRefused`].
pub type ViewCheck = fn(&RelPath, &str) -> std::result::Result<(), ViewError>;

/// The pieces of link checking and backlinks a kind's owner supplies as
/// code rather than as data. A kind with neither has no structural commit
/// references, and whoever reads a registry names a missing document of it
/// generically.
///
/// A hook's error is a [`ViewError`] carrying the owner's own error, as a
/// [`ViewCheck`]'s is. Like a view check, hooks are functions, so they are
/// not sent to an out-of-process extension.
///
/// # Examples
///
/// ```
/// use rdm_kernel::error::ViewError;
/// use rdm_kernel::kind::{DocRef, KindHooks};
///
/// fn missing(doc: &DocRef) -> ViewError {
///     ViewError::new(format!("no widget called {}", doc.id()))
/// }
/// let hooks = KindHooks { missing: Some(missing), ..KindHooks::NONE };
/// let error = hooks.missing.unwrap()(&DocRef::new("widget", "bolt"));
/// assert_eq!(error.to_string(), "no widget called bolt");
/// assert!(hooks.commit_refs.is_none());
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct KindHooks {
    /// The error naming a missing document of the kind.
    pub missing: Option<fn(&DocRef) -> ViewError>,
    /// The documents' structural source-commit references.
    pub commit_refs: Option<CommitRefs>,
    /// What the kind's documents look like, as `rdm describe` lists it. A
    /// kind without one is not listed.
    pub describe: Option<fn() -> crate::describe::EntityInfo>,
    /// Every top-level frontmatter key the kind's typed view reads, in the
    /// order it writes them. A kind without one has no typed view whose
    /// keys a reader of its raw documents could tell from unknown ones.
    pub declared_keys: Option<fn() -> &'static [&'static str]>,
}

/// The structural source-commit references of the document stored at a path
/// with the given text, in a fixed order.
pub type CommitRefs = fn(&RelPath, &str) -> std::result::Result<Vec<FieldCommit>, ViewError>;

impl KindHooks {
    /// No hooks: the default, usable in a `const` or `static` spec.
    pub const NONE: KindHooks = KindHooks {
        missing: None,
        commit_refs: None,
        describe: None,
        declared_keys: None,
    };
}

/// One source-repository commit a document references in its frontmatter,
/// outside its declared reference fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldCommit {
    /// The frontmatter field the value lives in.
    pub field: &'static str,
    /// The number of the part carrying it, or `None` for the document's own
    /// field.
    pub part: Option<u32>,
    /// The stored revision, verbatim.
    pub rev: String,
}

/// A kind of document, declared as data.
#[derive(Clone, Copy, Debug)]
pub struct KindSpec {
    /// The kind's name: the first segment of its labels (`<name>/<id>`).
    pub name: &'static str,
    /// The ID template, e.g. `{widget}` or `{shelf}/{widget}`.
    pub id: &'static str,
    /// Where the kind's documents live, one named template per location.
    pub layouts: &'static [Layout],
    /// Frontmatter fields that can stand in for an ID variable.
    pub aliases: &'static [Alias],
    /// Which fields present the document.
    pub roles: Roles,
    /// Top-level frontmatter fields that refer to other documents.
    pub references: &'static [ReferenceField],
    /// Checks a stored document of the kind before [`KindRegistry::resolve_alias`]
    /// reads its alias field, and before an
    /// [`EdgeTable`](crate::edge::EdgeTable) reads its edges.
    pub view_check: Option<ViewCheck>,
    /// What link checking and backlinks ask the kind's owner for.
    pub hooks: KindHooks,
    /// The numbered sub-documents the kind's documents hold, if any.
    pub parts: Option<Parts>,
}

/// Whether two optional function pointers are the same function, or both
/// absent. The compiler may give one function two addresses, so `false` is
/// no proof.
macro_rules! same_fn {
    ($a:expr, $b:expr) => {
        match ($a, $b) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            _ => false,
        }
    };
}

impl KindSpec {
    /// Whether `other` declares the same kind.
    fn same_declaration(&self, other: &KindSpec) -> bool {
        // Every field is named, so a new one has to be compared too.
        let KindSpec {
            name,
            id,
            layouts,
            aliases,
            roles,
            references,
            view_check,
            hooks:
                KindHooks {
                    missing,
                    commit_refs,
                    describe,
                    declared_keys,
                },
            parts,
        } = *self;
        name == other.name
            && id == other.id
            && layouts == other.layouts
            && aliases == other.aliases
            && roles == other.roles
            && references == other.references
            && parts == other.parts
            && same_fn!(view_check, other.view_check)
            && same_fn!(missing, other.hooks.missing)
            && same_fn!(commit_refs, other.hooks.commit_refs)
            && same_fn!(describe, other.hooks.describe)
            && same_fn!(declared_keys, other.hooks.declared_keys)
    }
}

/// A top-level list field whose items are numbered sub-documents, each item
/// a mapping whose `number` key holds a `u32` and whose `body` key holds
/// markdown.
///
/// An item whose `number` value is missing or is not a `u32` is not a part.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Parts, Roles};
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
///     parts: Some(Parts { field: "notes", name: "note", number: "n", body: "text", fragment: None }),
/// }).unwrap();
/// assert_eq!(registry.kind("widget").unwrap().parts().unwrap().field, "notes");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    /// The top-level frontmatter key holding the list of parts.
    pub field: &'static str,
    /// What one part is called: the key a reference to a part of a document
    /// spells the part's number under, and the label suffix
    /// `#<name>-<number>` naming one part.
    pub name: &'static str,
    /// The key, within each item, holding the part's number.
    pub number: &'static str,
    /// The key, within each item, holding the part's markdown body.
    pub body: &'static str,
    /// What a link names one part with: `Some("c")` makes part 2 of a
    /// document `rdm:<kind>/<id>#c2`, and refuses any other text after a
    /// `#`. ASCII letters. `None` when parts are not linkable, and a `#` is
    /// then part of the ID.
    pub fragment: Option<&'static str>,
}

/// One named location of a kind's documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The layout's name, unique within its kind.
    pub name: &'static str,
    /// The path template, binding `{project}` and the ID's variables.
    pub template: &'static str,
}

/// A spelling that can stand in for an ID variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alias {
    /// The ID variable the alias stands in for.
    pub var: &'static str,
    /// Which spellings are alias values rather than values of `var`, and
    /// what each stands for.
    pub form: AliasForm,
}

/// The spellings an [`Alias`] accepts, and what each stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AliasForm {
    /// Text `str::parse::<u32>` accepts; stands for the document whose
    /// frontmatter `field` holds that number.
    U32 {
        /// The frontmatter field holding each document's number.
        field: &'static str,
    },
    /// `<prefix><digits>-<rest>`, one or more ASCII digits and a non-empty
    /// `rest`; stands for the document stored under the value itself, else
    /// the one stored under `rest`, else for itself. The digits are ignored.
    NumberedPrefix {
        /// The literal text before the digits.
        prefix: &'static str,
    },
}

impl AliasForm {
    /// Whether `value` is spelled in this form.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::AliasForm;
    ///
    /// let number = AliasForm::U32 { field: "n" };
    /// assert!(number.matches("7"));
    /// assert!(!number.matches("w-7-bolt"));
    /// let prefixed = AliasForm::NumberedPrefix { prefix: "w-" };
    /// assert!(prefixed.matches("w-7-bolt"));
    /// assert!(!prefixed.matches("w-7-"));
    /// ```
    #[must_use]
    pub fn matches(&self, value: &str) -> bool {
        match self {
            AliasForm::U32 { .. } => value.parse::<u32>().is_ok(),
            AliasForm::NumberedPrefix { .. } => self.remainder(value).is_some(),
        }
    }

    /// `rest` for a `NumberedPrefix` value, `None` for a value not in that
    /// form and for every `U32` form: the one parser of the prefixed shape.
    /// The prefix is stripped once, never repeatedly.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::AliasForm;
    ///
    /// let prefixed = AliasForm::NumberedPrefix { prefix: "w-" };
    /// assert_eq!(prefixed.remainder("w-1-w-2-bolt"), Some("w-2-bolt"));
    /// assert_eq!(prefixed.remainder("bolt"), None);
    /// ```
    #[must_use]
    pub fn remainder<'a>(&self, value: &'a str) -> Option<&'a str> {
        let AliasForm::NumberedPrefix { prefix } = self else {
            return None;
        };
        let after = value.strip_prefix(prefix)?;
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let rest = after[digits..].strip_prefix('-')?;
        (!rest.is_empty()).then_some(rest)
    }
}

/// Which fields present a document of a kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Roles {
    /// The field holding the document's title, if it has one.
    pub title: Option<&'static str>,
    /// The field holding the document's status, if it has one.
    pub status: Option<&'static str>,
    /// Whether the kind's documents are searched.
    pub searchable: bool,
    /// The keys a reference to a document of the kind spells its ID
    /// variables under, one per variable in ID-template order. Empty means
    /// each variable is spelled under its own name.
    pub ref_keys: &'static [&'static str],
    /// The field holding the source commit a document of the kind was
    /// stamped with, if the kind stamps one: a code link in its body that
    /// names no revision resolves at that commit.
    pub commit: Option<&'static str>,
    /// The values the kind's [`status`](Self::status) field takes, each on
    /// the shared [`Lifecycle`]. Empty when the kind declares none: a
    /// reader outside its owner then compares stored spellings.
    pub statuses: &'static [StatusValue],
}

/// The generic stage of a document's lifecycle, which every kind's own
/// status values map onto.
///
/// A reader outside a kind's owner asks a stage, not the kind's own status
/// type, whether a document is terminal, done or awaiting review. A stage is
/// never written to a document: the stored value is the kind's own spelling,
/// and [`Kind::stage_of`] maps it here.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::Lifecycle;
///
/// assert!(Lifecycle::WontFix.is_terminal());
/// assert!(!Lifecycle::WontFix.is_done());
/// assert!(Lifecycle::NeedsReview.awaits_review());
/// assert_eq!(serde_json::to_string(&Lifecycle::InProgress).unwrap(), "\"in-progress\"");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Lifecycle {
    /// Not yet begun.
    Pending,
    /// Underway.
    InProgress,
    /// Finished and awaiting review.
    NeedsReview,
    /// Reviewed, awaiting merge.
    Reviewed,
    /// Complete.
    Done,
    /// Waiting on something outside it.
    Blocked,
    /// Closed without completing.
    WontFix,
}

impl Lifecycle {
    /// Whether the stage ends the lifecycle: [`Done`](Self::Done) or
    /// [`WontFix`](Self::WontFix).
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, Lifecycle::Done | Lifecycle::WontFix)
    }

    /// Whether the stage is [`Done`](Self::Done).
    #[must_use]
    pub fn is_done(self) -> bool {
        self == Lifecycle::Done
    }

    /// Whether the stage is [`NeedsReview`](Self::NeedsReview).
    #[must_use]
    pub fn awaits_review(self) -> bool {
        self == Lifecycle::NeedsReview
    }
}

/// One status value a kind declares, and the [`Lifecycle`] stage it stands
/// for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusValue {
    /// The value as the status field stores it.
    pub value: &'static str,
    /// The stage it stands for.
    pub stage: Lifecycle,
}

impl Roles {
    /// The key a reference to a document of the kind spells ID variable
    /// `var`, the `index`-th of its ID template, under: its
    /// [`ref_keys`](Self::ref_keys) entry, or `var` itself when there are
    /// none.
    #[must_use]
    pub fn ref_key(&self, index: usize, var: &'static str) -> &'static str {
        self.ref_keys.get(index).copied().unwrap_or(var)
    }
}

/// How a reference field's entries show in a target's backlinks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backlink {
    /// Not listed among the target's backlinks.
    #[default]
    Hidden,
    /// Listed; and a document whose entry in this field names the target is
    /// a waypoint: the [`Onward`](Backlink::Onward) references naming that
    /// document are listed too, through it.
    Waypoint,
    /// Listed; and followed one hop from a waypoint.
    Onward,
}

/// A top-level frontmatter field that refers to other documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReferenceField {
    /// The frontmatter key.
    pub field: &'static str,
    /// The relation the field's entries express.
    pub rel: &'static str,
    /// The `<kind>/<id>` a bare entry stands for: a template over `{value}`,
    /// the entry, and the variables of the referring document's ID.
    pub relative: &'static str,
    /// How the field's entries show in their targets' backlinks.
    pub backlinks: Backlink,
    /// Whether respelling a bare entry of the field as a link needs a reader
    /// new enough to read the field's links, so the plan repo's
    /// `min_rdm_version` must rise to the links floor.
    pub link_floor: bool,
}

impl ReferenceField {
    /// The `<kind>/<id>` a bare entry `value` stands for, in a document
    /// whose ID binds `id_bindings`, or `None` when the template needs a
    /// variable `id_bindings` does not bind.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{Backlink, ReferenceField};
    ///
    /// let parts = ReferenceField {
    ///     field: "parts",
    ///     rel: "contains",
    ///     relative: "part/{shelf}/{value}",
    ///     backlinks: Backlink::Hidden,
    ///     link_floor: false,
    /// };
    /// assert_eq!(
    ///     parts.relative_ref(&[("shelf", "top")], "bolt").as_deref(),
    ///     Some("part/top/bolt")
    /// );
    /// assert_eq!(parts.relative_ref(&[], "bolt"), None);
    /// ```
    #[must_use]
    pub fn relative_ref(&self, id_bindings: &[(&str, &str)], value: &str) -> Option<String> {
        let mut out = String::new();
        let mut rest = self.relative;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let close = open + rest[open..].find('}')?;
            let var = &rest[open + 1..close];
            if var == VALUE {
                out.push_str(value);
            } else {
                out.push_str(lookup(id_bindings, var)?);
            }
            rest = &rest[close + 1..];
        }
        out.push_str(rest);
        Some(out)
    }
}

/// Why a [`KindSpec`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KindError {
    /// The kind's name is reserved.
    ReservedName(String),
    /// A kind of this name is already registered.
    DuplicateKind(String),
    /// A template does not follow the template grammar.
    MalformedTemplate {
        /// The kind declaring the template.
        kind: String,
        /// The template.
        template: String,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// The ID template uses the reserved scope variable `{project}`.
    ScopeInId(String),
    /// A layout's variables are not `{project}` plus the ID's variables.
    MismatchedVariables {
        /// The kind declaring the layout.
        kind: String,
        /// The layout's name.
        layout: String,
    },
    /// Two layouts of the kind share a name.
    DuplicateLayoutName {
        /// The kind declaring the layouts.
        kind: String,
        /// The repeated name.
        layout: String,
    },
    /// A layout is identical, up to variable names, to one already
    /// registered, so no path could tell the two apart.
    DuplicateLayout {
        /// The kind declaring the refused layout.
        kind: String,
        /// The refused layout's name.
        layout: String,
        /// The kind owning the identical layout.
        existing_kind: String,
        /// The identical layout's name.
        existing_layout: String,
    },
    /// An alias stands in for a variable the ID does not have.
    UnknownAliasVariable {
        /// The kind declaring the alias.
        kind: String,
        /// The variable.
        var: String,
    },
    /// A reference field's relative template uses a variable other than
    /// `{value}` and the ID's variables, or does not use `{value}`.
    MalformedReference {
        /// The kind declaring the field.
        kind: String,
        /// The field.
        field: String,
    },
    /// The kind's [`Parts`] list field is also a declared reference field,
    /// or its `number` and `body` keys are empty or equal, or its `name` is
    /// empty, or its `fragment` is anything but ASCII letters.
    MalformedParts {
        /// The kind declaring the parts.
        kind: String,
        /// The parts' list field.
        field: String,
    },
    /// The kind's [`Roles::ref_keys`] is neither empty nor one key per ID
    /// variable.
    MalformedRefKeys(String),
    /// The kind's [`Roles::statuses`] declares a value twice.
    DuplicateStatus {
        /// The kind declaring the values.
        kind: String,
        /// The repeated value.
        value: String,
    },
    /// A field is contributed to a kind that is not registered.
    UnknownKind(String),
    /// A field is contributed under a name the kind itself uses
    /// ([`Kind::own_field`]).
    OwnField {
        /// The kind.
        kind: String,
        /// The field.
        field: String,
    },
    /// A field is contributed that another contribution already added.
    DuplicateField {
        /// The kind.
        kind: String,
        /// The field.
        field: String,
        /// The extension that contributed it first.
        extension: String,
    },
}

impl fmt::Display for KindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KindError::ReservedName(name) => write!(f, "kind name `{name}` is reserved"),
            KindError::DuplicateKind(name) => write!(f, "kind `{name}` is already registered"),
            KindError::MalformedTemplate {
                kind,
                template,
                problem,
            } => write!(f, "kind `{kind}`: template `{template}`: {problem}"),
            KindError::ScopeInId(kind) => write!(
                f,
                "kind `{kind}`: the ID template must not use the scope variable `{{{SCOPE}}}`"
            ),
            KindError::MismatchedVariables { kind, layout } => write!(
                f,
                "kind `{kind}`: layout `{layout}` must bind `{{{SCOPE}}}` and exactly the ID's variables"
            ),
            KindError::DuplicateLayoutName { kind, layout } => {
                write!(f, "kind `{kind}`: layout `{layout}` is declared twice")
            }
            KindError::DuplicateLayout {
                kind,
                layout,
                existing_kind,
                existing_layout,
            } => write!(
                f,
                "kind `{kind}`: layout `{layout}` is identical to layout `{existing_layout}` of kind `{existing_kind}`"
            ),
            KindError::UnknownAliasVariable { kind, var } => write!(
                f,
                "kind `{kind}`: alias for `{{{var}}}`, which the ID does not have"
            ),
            KindError::MalformedReference { kind, field } => write!(
                f,
                "kind `{kind}`: reference field `{field}` must use `{{{VALUE}}}` and only the ID's variables"
            ),
            KindError::MalformedParts { kind, field } => write!(
                f,
                "kind `{kind}`: parts field `{field}` must not be a reference field, its name must be non-empty, its number and body keys must be distinct and non-empty, and its fragment, if any, must be ASCII letters"
            ),
            KindError::MalformedRefKeys(kind) => write!(
                f,
                "kind `{kind}`: reference keys must be empty or name one key per ID variable"
            ),
            KindError::DuplicateStatus { kind, value } => {
                write!(f, "kind `{kind}`: status value `{value}` is declared twice")
            }
            KindError::UnknownKind(kind) => write!(f, "no kind `{kind}` is registered"),
            KindError::OwnField { kind, field } => {
                write!(f, "kind `{kind}` declares the field `{field}` itself")
            }
            KindError::DuplicateField {
                kind,
                field,
                extension,
            } => write!(
                f,
                "extension `{extension}` already contributes the field `{field}` to kind `{kind}`"
            ),
        }
    }
}

impl std::error::Error for KindError {}

/// One parsed template segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment {
    /// A literal entry name.
    Literal(&'static str),
    /// A variable between literal leading and trailing text.
    Var {
        prefix: &'static str,
        var: &'static str,
        suffix: &'static str,
    },
}

impl Segment {
    /// The value this segment binds when it matches `name`, `Some("")` for a
    /// matching literal, or `None` when it does not match.
    fn matches<'a>(&self, name: &'a str) -> Option<&'a str> {
        match *self {
            Segment::Literal(literal) => (name == literal).then_some(""),
            Segment::Var { prefix, suffix, .. } => name
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(suffix)),
        }
    }

    /// The literal bytes this segment fixes.
    fn literal_len(&self) -> usize {
        match *self {
            Segment::Literal(literal) => literal.len(),
            Segment::Var { prefix, suffix, .. } => prefix.len() + suffix.len(),
        }
    }

    /// The segment with its variable named `value`, rendered as an entry
    /// name.
    fn render(&self, value: &str) -> String {
        match *self {
            Segment::Literal(literal) => literal.to_string(),
            Segment::Var { prefix, suffix, .. } => format!("{prefix}{value}{suffix}"),
        }
    }

    /// The segment with its variable name erased, for comparing templates
    /// up to variable names.
    fn shape(&self) -> (&'static str, Option<&'static str>) {
        match *self {
            Segment::Literal(literal) => (literal, None),
            Segment::Var { prefix, suffix, .. } => (prefix, Some(suffix)),
        }
    }
}

/// A parsed template.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Template {
    segments: Vec<Segment>,
}

impl Template {
    /// Parses `template`, refusing anything outside the template grammar.
    fn parse(template: &'static str) -> std::result::Result<Template, &'static str> {
        let mut segments = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for segment in template.split('/') {
            if segment.is_empty() {
                return Err("a segment is empty");
            }
            let Some(open) = segment.find('{') else {
                if segment.contains('}') {
                    return Err("a `}` has no `{`");
                }
                segments.push(Segment::Literal(segment));
                continue;
            };
            let Some(close) = segment.find('}') else {
                return Err("a `{` is not closed");
            };
            if close < open {
                return Err("a `}` has no `{`");
            }
            let (prefix, var, suffix) = (
                &segment[..open],
                &segment[open + 1..close],
                &segment[close + 1..],
            );
            if suffix.contains(['{', '}']) || var.contains('{') {
                return Err("a segment holds more than one variable");
            }
            if var.is_empty() || !var.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return Err("a variable name is not made of `a`-`z` and `_`");
            }
            if seen.contains(&var) {
                return Err("a variable appears more than once");
            }
            seen.push(var);
            segments.push(Segment::Var {
                prefix,
                var,
                suffix,
            });
        }
        Ok(Template { segments })
    }

    /// The template's variables, in order.
    fn vars(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.segments.iter().filter_map(|segment| match *segment {
            Segment::Var { var, .. } => Some(var),
            Segment::Literal(_) => None,
        })
    }

    /// The literal bytes the template fixes.
    fn literal_len(&self) -> usize {
        self.segments.iter().map(Segment::literal_len).sum()
    }

    /// The template with its variable names erased.
    fn shape(&self) -> Vec<(&'static str, Option<&'static str>)> {
        self.segments.iter().map(Segment::shape).collect()
    }

    /// The template rendered with `bindings`, or `None` when a variable is
    /// unbound.
    fn render(&self, bindings: &[(&str, &str)]) -> Option<String> {
        let mut parts = Vec::with_capacity(self.segments.len());
        for segment in &self.segments {
            let value = match *segment {
                Segment::Var { var, .. } => lookup(bindings, var)?,
                Segment::Literal(_) => "",
            };
            parts.push(segment.render(value));
        }
        Some(parts.join("/"))
    }

    /// The bindings `segments` give this template, or `None` when they do
    /// not match it.
    fn bind(&self, segments: &[&str]) -> Option<Bindings> {
        if segments.len() != self.segments.len() {
            return None;
        }
        let mut bindings = Vec::new();
        for (segment, name) in self.segments.iter().zip(segments) {
            let value = segment.matches(name)?;
            if let Segment::Var { var, .. } = *segment {
                bindings.push((var, value.to_string()));
            }
        }
        Some(bindings)
    }
}

/// The values a path binds to a template's variables, in template order.
type Bindings = Vec<(&'static str, String)>;

/// The value `bindings` gives `var`.
fn lookup<'a>(bindings: &[(&str, &'a str)], var: &str) -> Option<&'a str> {
    bindings
        .iter()
        .find(|(name, _)| *name == var)
        .map(|(_, value)| *value)
}

/// A top-level frontmatter field an extension adds to a kind it does not
/// own ([`KindRegistry::contribute`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContributedField {
    /// The extension contributing it.
    pub extension: &'static str,
    /// The frontmatter key.
    pub field: &'static str,
    /// For a reference field, the relation of the links it holds; `None` for
    /// any other.
    pub rel: Option<&'static str>,
}

/// A registered kind: its spec, with its templates parsed, and the fields
/// extensions contribute to it.
#[derive(Clone, Debug)]
pub struct Kind {
    spec: KindSpec,
    id: Template,
    layouts: Vec<(&'static str, Template)>,
    contributed: Vec<ContributedField>,
}

impl Kind {
    /// The kind's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.spec.name
    }

    /// The kind's layouts, in declaration order.
    #[must_use]
    pub fn layouts(&self) -> &'static [Layout] {
        self.spec.layouts
    }

    /// The spec the kind was registered from, so a registry can be sent
    /// as data.
    #[must_use]
    pub fn spec(&self) -> &KindSpec {
        &self.spec
    }

    /// The kind's presentation roles.
    #[must_use]
    pub fn roles(&self) -> &Roles {
        &self.spec.roles
    }

    /// The kind's reference fields, in declaration order.
    #[must_use]
    pub fn references(&self) -> &'static [ReferenceField] {
        self.spec.references
    }

    /// The kind's numbered sub-documents, if it declares any.
    #[must_use]
    pub fn parts(&self) -> Option<&Parts> {
        self.spec.parts.as_ref()
    }

    /// The check run over a stored document of the kind before it is read.
    #[must_use]
    pub fn view_check(&self) -> Option<ViewCheck> {
        self.spec.view_check
    }

    /// What the kind's owner supplies to link checking and backlinks.
    #[must_use]
    pub fn hooks(&self) -> &KindHooks {
        &self.spec.hooks
    }

    /// The status values the kind declares, each with its [`Lifecycle`]
    /// stage; empty when it declares none.
    #[must_use]
    pub fn status_values(&self) -> &'static [StatusValue] {
        self.spec.roles.statuses
    }

    /// The [`Lifecycle`] stage of stored status `value`, or `None` when the
    /// kind does not declare it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Lifecycle, Roles, StatusValue};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles {
    ///         status: Some("status"),
    ///         statuses: &[
    ///             StatusValue { value: "fresh", stage: Lifecycle::Pending },
    ///             StatusValue { value: "shipped", stage: Lifecycle::Done },
    ///         ],
    ///         ..Roles::default()
    ///     },
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let widget = registry.kind("widget").unwrap();
    /// assert_eq!(widget.stage_of("shipped"), Some(Lifecycle::Done));
    /// assert_eq!(widget.stage_of("lost"), None);
    /// ```
    #[must_use]
    pub fn stage_of(&self, value: &str) -> Option<Lifecycle> {
        self.status_values()
            .iter()
            .find(|status| status.value == value)
            .map(|status| status.stage)
    }

    /// The fields extensions contribute to the kind, in the order they were
    /// contributed.
    #[must_use]
    pub fn contributed(&self) -> &[ContributedField] {
        &self.contributed
    }

    /// The contributed field under frontmatter key `field`.
    #[must_use]
    pub fn contributed_field(&self, field: &str) -> Option<&ContributedField> {
        self.contributed.iter().find(|c| c.field == field)
    }

    /// Whether the kind itself uses the top-level frontmatter key `field`:
    /// its typed view declares it ([`KindHooks::declared_keys`]), its title,
    /// status or commit role, an alias, a reference field or its parts name
    /// it, or it is `tags`, which every kind has.
    #[must_use]
    pub fn own_field(&self, field: &str) -> bool {
        let spec = &self.spec;
        let roles = [spec.roles.title, spec.roles.status, spec.roles.commit];
        field == "tags"
            || roles.contains(&Some(field))
            || self.reference(field).is_some()
            || spec.parts.is_some_and(|parts| parts.field == field)
            || spec
                .aliases
                .iter()
                .any(|alias| matches!(alias.form, AliasForm::U32 { field: own } if own == field))
            || spec
                .hooks
                .declared_keys
                .is_some_and(|keys| keys().contains(&field))
    }

    /// The reference field declared for frontmatter key `field`.
    #[must_use]
    pub fn reference(&self, field: &str) -> Option<&'static ReferenceField> {
        self.spec.references.iter().find(|r| r.field == field)
    }

    /// The first alias declared on ID variable `var` whose form `value` is
    /// spelled in ([`AliasForm::matches`]), or `None` when `value` is in no
    /// alias form and stands for itself.
    #[must_use]
    pub fn alias_for(&self, var: &str, value: &str) -> Option<&'static Alias> {
        self.spec
            .aliases
            .iter()
            .find(|alias| alias.var == var && alias.form.matches(value))
    }

    /// The kind's ID template, as declared.
    #[must_use]
    pub fn id_template(&self) -> &'static str {
        self.spec.id
    }

    /// The kind's ID template with each `{var}` written `<var>`: the shape
    /// an ID of the kind takes, for messages.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{shelf}/{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/shelves/{shelf}/{widget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// assert_eq!(registry.kind("widget").unwrap().id_shape(), "<shelf>/<widget>");
    /// ```
    #[must_use]
    pub fn id_shape(&self) -> String {
        self.id
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::Literal(literal) => literal.to_string(),
                Segment::Var {
                    prefix,
                    var,
                    suffix,
                } => format!("{prefix}<{var}>{suffix}"),
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    /// The values `id` binds to the kind's ID variables, in template order,
    /// or `None` when `id` does not match the ID template segment for
    /// segment or binds any variable to empty text.
    ///
    /// `id` is split on `/`, so no bound value holds one.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{shelf}/{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/shelves/{shelf}/{widget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let widget = registry.kind("widget").unwrap();
    /// assert_eq!(
    ///     widget.bind_id("top/bolt"),
    ///     Some(vec![("shelf", "top".to_string()), ("widget", "bolt".to_string())])
    /// );
    /// assert_eq!(widget.bind_id("top"), None);
    /// assert_eq!(widget.bind_id("top/"), None);
    /// ```
    #[must_use]
    pub fn bind_id(&self, id: &str) -> Option<Vec<(&'static str, String)>> {
        let segments: Vec<&str> = id.split('/').collect();
        let bindings = self.id.bind(&segments)?;
        if bindings.iter().any(|(_, value)| value.is_empty()) {
            return None;
        }
        Some(bindings)
    }

    /// The ID `bindings` give the kind's ID template, or `None` when it
    /// leaves one of the template's variables unbound.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{shelf}/{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/shelves/{shelf}/{widget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let widget = registry.kind("widget").unwrap();
    /// assert_eq!(widget.render_id(&[("shelf", "top"), ("widget", "bolt")]).as_deref(), Some("top/bolt"));
    /// assert_eq!(widget.render_id(&[("shelf", "top")]), None);
    /// ```
    #[must_use]
    pub fn render_id(&self, bindings: &[(&str, &str)]) -> Option<String> {
        self.id.render(bindings)
    }

    /// The parsed template of layout `name`.
    fn layout(&self, name: &str) -> Option<&Template> {
        self.layouts
            .iter()
            .find(|(layout, _)| *layout == name)
            .map(|(_, template)| template)
    }
}

/// Where a path sits among the registered kinds: the kind and layout it
/// matches and the values it binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    kind: &'static str,
    layout: &'static str,
    bindings: Bindings,
    id: String,
}

impl Located {
    /// The kind's name.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        self.kind
    }

    /// The layout's name.
    #[must_use]
    pub fn layout(&self) -> &'static str {
        self.layout
    }

    /// The value the path binds to `name`.
    #[must_use]
    pub fn var(&self, name: &str) -> Option<&str> {
        self.bindings
            .iter()
            .find(|(var, _)| *var == name)
            .map(|(_, value)| value.as_str())
    }

    /// Every value the path binds, in template order.
    #[must_use]
    pub fn bindings(&self) -> &[(&'static str, String)] {
        &self.bindings
    }

    /// The document's ID: the kind's ID template rendered.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The document's label, `<kind>/<id>`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind, self.id)
    }

    /// The reference to the document: its kind and ID.
    #[must_use]
    pub fn doc_ref(&self) -> DocRef {
        DocRef::new(self.kind, self.id.clone())
    }
}

/// A reference to one document: its kind's name and its ID, as an `rdm:`
/// link (`rdm:<kind>/<id>`) names it.
///
/// [`DocRef::new`] is structural and checks nothing;
/// [`KindRegistry::doc_ref`] builds one only for a registered kind and an ID
/// matching that kind's ID template.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::DocRef;
///
/// let doc = DocRef::new("widget", "top/bolt");
/// assert_eq!(doc.kind(), "widget");
/// assert_eq!(doc.id(), "top/bolt");
/// assert_eq!(doc.label(), "widget/top/bolt");
/// assert_eq!(doc.to_string(), "widget/top/bolt");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct DocRef {
    kind: String,
    id: String,
}

impl DocRef {
    /// A reference to the document of `kind` with ID `id`, unchecked.
    #[must_use]
    pub fn new(kind: impl Into<String>, id: impl Into<String>) -> DocRef {
        DocRef {
            kind: kind.into(),
            id: id.into(),
        }
    }

    /// The kind's name.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The document's ID.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The reference's label, `<kind>/<id>`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind, self.id)
    }
}

impl fmt::Display for DocRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.kind, self.id)
    }
}

/// A document [`KindRegistry::enumerate`] found: its path and where it sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The document's path.
    pub path: RelPath,
    /// The kind, layout and bindings of the path.
    pub at: Located,
}

/// The registered kinds, and the names reserved against registration.
#[derive(Clone, Debug, Default)]
pub struct KindRegistry {
    kinds: Vec<Kind>,
    /// Names no kind may take, each with the note saying what it names.
    reserved: Vec<(&'static str, &'static str)>,
}

impl KindRegistry {
    /// A registry with no kinds.
    #[must_use]
    pub fn new() -> KindRegistry {
        KindRegistry::default()
    }

    /// Registers `spec`.
    ///
    /// # Errors
    ///
    /// Returns a [`KindError`] when the name is reserved (always `src`, plus
    /// any name [`reserve`](Self::reserve)d on this registry) or taken, a
    /// template is malformed, the ID uses `{project}`, a layout's variables
    /// are not `{project}` plus the ID's, two layouts of the kind share a
    /// name, a layout is identical up to variable names to one already
    /// registered, an alias names a variable the ID lacks, or a reference
    /// field's relative template uses a variable other than `{value}` and
    /// the ID's or omits `{value}`, the kind's [`Parts`] list field is also
    /// a reference field, its `name` is empty, its `number` and `body` keys
    /// are empty or equal, or its `fragment` is anything but ASCII letters,
    /// or the kind's [`Roles::ref_keys`] is neither empty nor one key per ID
    /// variable, or its [`Roles::statuses`] declares a value twice.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindError, KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let widget = KindSpec {
    ///     name: "widget",
    ///     id: "{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// };
    /// let mut registry = KindRegistry::new();
    /// registry.register(widget).unwrap();
    /// assert_eq!(
    ///     registry.register(widget),
    ///     Err(KindError::DuplicateKind("widget".to_string()))
    /// );
    /// ```
    pub fn register(&mut self, spec: KindSpec) -> std::result::Result<(), KindError> {
        let kind_name = || spec.name.to_string();
        if RESERVED_NAMES.contains(&spec.name) || self.reserved(spec.name).is_some() {
            return Err(KindError::ReservedName(kind_name()));
        }
        if self.kind(spec.name).is_some() {
            return Err(KindError::DuplicateKind(kind_name()));
        }
        let parse = |template: &'static str| {
            Template::parse(template).map_err(|problem| KindError::MalformedTemplate {
                kind: kind_name(),
                template: template.to_string(),
                problem,
            })
        };
        let id = parse(spec.id)?;
        let mut id_vars: Vec<&str> = id.vars().collect();
        if id_vars.contains(&SCOPE) {
            return Err(KindError::ScopeInId(kind_name()));
        }
        let mut layout_vars_expected = id_vars.clone();
        layout_vars_expected.push(SCOPE);
        layout_vars_expected.sort_unstable();

        let mut layouts: Vec<(&'static str, Template)> = Vec::new();
        for layout in spec.layouts {
            let template = parse(layout.template)?;
            let mut vars: Vec<&str> = template.vars().collect();
            vars.sort_unstable();
            if vars != layout_vars_expected {
                return Err(KindError::MismatchedVariables {
                    kind: kind_name(),
                    layout: layout.name.to_string(),
                });
            }
            if layouts.iter().any(|(name, _)| *name == layout.name) {
                return Err(KindError::DuplicateLayoutName {
                    kind: kind_name(),
                    layout: layout.name.to_string(),
                });
            }
            let shape = template.shape();
            let existing = self
                .kinds
                .iter()
                .flat_map(|kind| {
                    kind.layouts
                        .iter()
                        .map(move |(name, template)| (kind.name(), *name, template))
                })
                .chain(layouts.iter().map(|(name, t)| (spec.name, *name, t)))
                .find(|(_, _, template)| template.shape() == shape);
            if let Some((existing_kind, existing_layout, _)) = existing {
                return Err(KindError::DuplicateLayout {
                    kind: kind_name(),
                    layout: layout.name.to_string(),
                    existing_kind: existing_kind.to_string(),
                    existing_layout: existing_layout.to_string(),
                });
            }
            layouts.push((layout.name, template));
        }
        for alias in spec.aliases {
            if !id_vars.contains(&alias.var) {
                return Err(KindError::UnknownAliasVariable {
                    kind: kind_name(),
                    var: alias.var.to_string(),
                });
            }
        }
        id_vars.push(VALUE);
        for reference in spec.references {
            let refused = || KindError::MalformedReference {
                kind: kind_name(),
                field: reference.field.to_string(),
            };
            let template = Template::parse(reference.relative).map_err(|_| refused())?;
            let vars: Vec<&str> = template.vars().collect();
            if !vars.contains(&VALUE) || vars.iter().any(|var| !id_vars.contains(var)) {
                return Err(refused());
            }
        }
        if !spec.roles.ref_keys.is_empty() && spec.roles.ref_keys.len() != id.vars().count() {
            return Err(KindError::MalformedRefKeys(kind_name()));
        }
        let statuses = spec.roles.statuses;
        if let Some((_, repeated)) = statuses
            .iter()
            .enumerate()
            .find(|(i, status)| statuses[..*i].iter().any(|s| s.value == status.value))
        {
            return Err(KindError::DuplicateStatus {
                kind: kind_name(),
                value: repeated.value.to_string(),
            });
        }
        if let Some(parts) = &spec.parts
            && (spec.references.iter().any(|r| r.field == parts.field)
                || parts.name.is_empty()
                || parts.number.is_empty()
                || parts.body.is_empty()
                || parts.number == parts.body
                || parts
                    .fragment
                    .is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_alphabetic())))
        {
            return Err(KindError::MalformedParts {
                kind: kind_name(),
                field: parts.field.to_string(),
            });
        }
        self.kinds.push(Kind {
            spec,
            id,
            layouts,
            contributed: Vec::new(),
        });
        Ok(())
    }

    /// Adds `field` to the registered kind `kind`, which the contributing
    /// extension does not own. A link in a contributed reference field is an
    /// edge under the field's relation; without the contribution it is one
    /// under [`REFERS_TO`](crate::edge::REFERS_TO).
    ///
    /// # Errors
    ///
    /// Returns [`KindError::UnknownKind`] when no such kind is registered,
    /// [`KindError::OwnField`] when the kind itself uses the key
    /// ([`Kind::own_field`]), or [`KindError::DuplicateField`] when it is
    /// contributed already.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{
    ///     ContributedField, KindError, KindHooks, KindRegistry, KindSpec, Layout, Roles,
    /// };
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles { title: Some("title"), ..Roles::default() },
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let blocks = ContributedField {
    ///     extension: "acme-dag",
    ///     field: "acme_blocks",
    ///     rel: Some("blocks"),
    /// };
    /// registry.contribute("widget", blocks).unwrap();
    /// assert_eq!(registry.kind("widget").unwrap().contributed(), [blocks]);
    /// assert!(matches!(
    ///     registry.contribute("widget", ContributedField { field: "title", ..blocks }),
    ///     Err(KindError::OwnField { .. })
    /// ));
    /// ```
    pub fn contribute(
        &mut self,
        kind: &str,
        field: ContributedField,
    ) -> std::result::Result<(), KindError> {
        let Some(found) = self.kinds.iter_mut().find(|found| found.name() == kind) else {
            return Err(KindError::UnknownKind(kind.to_string()));
        };
        if found.own_field(field.field) {
            return Err(KindError::OwnField {
                kind: kind.to_string(),
                field: field.field.to_string(),
            });
        }
        if let Some(first) = found.contributed_field(field.field) {
            return Err(KindError::DuplicateField {
                kind: kind.to_string(),
                field: field.field.to_string(),
                extension: first.extension.to_string(),
            });
        }
        found.contributed.push(field);
        Ok(())
    }

    /// The registered kind named `name`.
    #[must_use]
    pub fn kind(&self, name: &str) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.name() == name)
    }

    /// Every registered kind, in registration order.
    pub fn kinds(&self) -> impl Iterator<Item = &Kind> {
        self.kinds.iter()
    }

    /// The kind containing documents of kind `kind`: the registered kind
    /// whose ID template is a proper prefix of `kind`'s, ending where one of
    /// `kind`'s segments begins — the longest such, when more than one is.
    /// `None` when `kind` is unknown or no kind contains it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let spec = |name, id, template| KindSpec {
    ///     name,
    ///     id,
    ///     layouts: Box::leak(Box::new([Layout { name: "active", template }])),
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// };
    /// let mut registry = KindRegistry::new();
    /// registry.register(spec("shelf", "{shelf}", "projects/{project}/shelves/{shelf}/shelf.md")).unwrap();
    /// registry.register(spec("widget", "{shelf}/{widget}", "projects/{project}/shelves/{shelf}/{widget}.md")).unwrap();
    /// assert_eq!(registry.container_of("widget").map(|k| k.name()), Some("shelf"));
    /// assert!(registry.container_of("shelf").is_none());
    /// ```
    #[must_use]
    pub fn container_of(&self, kind: &str) -> Option<&Kind> {
        let id = self.kind(kind)?.id_template();
        self.kinds
            .iter()
            .filter(|other| {
                id.strip_prefix(other.id_template())
                    .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|other| other.id_template().len())
    }

    /// `found`, documents of kind `kind` each with its parsed text, in the
    /// kind's document order: by the value of the field of its first
    /// numeric ([`AliasForm::U32`]) alias, a document without one first,
    /// then in the order given; in the order given when the kind declares no
    /// numeric alias. Other alias forms play no part.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::Doc;
    /// use rdm_kernel::kind::{Alias, AliasForm, KindHooks, KindRegistry, KindSpec, Layout, Roles};
    /// use rdm_kernel::store::{MemoryStore, RelPath, Store};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
    ///     aliases: &[Alias { var: "widget", form: AliasForm::U32 { field: "n" } }],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let mut store = MemoryStore::new();
    /// for (name, n) in [("a", 10), ("b", 2)] {
    ///     let path = format!("projects/p/widgets/{name}.md");
    ///     store.write(&RelPath::new(&path).unwrap(), format!("---\nn: {n}\n---\n")).unwrap();
    /// }
    /// let found = registry.enumerate(&store, "widget", None, &[("project", "p")]).unwrap();
    /// let docs = found
    ///     .into_iter()
    ///     .map(|f| {
    ///         let doc = Doc::parse(&store.read(&f.path).unwrap()).unwrap();
    ///         (f, doc)
    ///     })
    ///     .collect();
    /// let ids: Vec<String> = registry
    ///     .ordered("widget", docs)
    ///     .into_iter()
    ///     .map(|(f, _)| f.at.id().to_string())
    ///     .collect();
    /// assert_eq!(ids, ["b", "a"]);
    /// ```
    #[must_use]
    pub fn ordered(&self, kind: &str, mut found: Vec<(Found, Doc)>) -> Vec<(Found, Doc)> {
        let field = self.kind(kind).and_then(|kind| {
            kind.spec.aliases.iter().find_map(|alias| match alias.form {
                AliasForm::U32 { field } => Some(field),
                AliasForm::NumberedPrefix { .. } => None,
            })
        });
        if let Some(field) = field {
            found.sort_by_key(|(_, doc)| alias_number(doc, field));
        }
        found
    }

    /// Reserves `name` so no kind may be registered under it; `note` says
    /// what the name stands for instead, for a link that names it.
    ///
    /// # Errors
    ///
    /// Returns [`KindError::ReservedName`] when `name` is `src` or already
    /// reserved, or [`KindError::DuplicateKind`] when a kind of that name is
    /// registered.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindError, KindRegistry};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.reserve("gizmo", "a gizmo, not a document").unwrap();
    /// assert_eq!(registry.reserved("gizmo"), Some("a gizmo, not a document"));
    /// assert_eq!(
    ///     registry.reserve("gizmo", "again"),
    ///     Err(KindError::ReservedName("gizmo".to_string()))
    /// );
    /// ```
    pub fn reserve(
        &mut self,
        name: &'static str,
        note: &'static str,
    ) -> std::result::Result<(), KindError> {
        if RESERVED_NAMES.contains(&name) || self.reserved(name).is_some() {
            return Err(KindError::ReservedName(name.to_string()));
        }
        if self.kind(name).is_some() {
            return Err(KindError::DuplicateKind(name.to_string()));
        }
        self.reserved.push((name, note));
        Ok(())
    }

    /// Whether `other` has the same kinds, registered in the same order from
    /// the same declarations, with the same contributed fields, and the same
    /// reserved names: whether what was
    /// read over one registry can stand for a read over the other.
    ///
    /// Declarations are compared by value, and the functions they carry by
    /// address, so two registries built by the same code are the same. It
    /// can be `false` for two that behave alike, never `true` for two that
    /// do not.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let registry = |name| {
    ///     let mut kinds = KindRegistry::new();
    ///     kinds.register(KindSpec {
    ///         name,
    ///         id: "{item}",
    ///         layouts: &[Layout { name: "active", template: "projects/{project}/items/{item}.md" }],
    ///         aliases: &[],
    ///         roles: Roles::default(),
    ///         references: &[],
    ///         view_check: None,
    ///         hooks: KindHooks::NONE,
    ///         parts: None,
    ///     }).unwrap();
    ///     kinds
    /// };
    /// assert!(registry("widget").same_declarations(&registry("widget")));
    /// assert!(!registry("widget").same_declarations(&registry("gadget")));
    /// ```
    #[must_use]
    pub fn same_declarations(&self, other: &KindRegistry) -> bool {
        self.reserved == other.reserved
            && self.kinds.len() == other.kinds.len()
            && (self.kinds.iter().zip(&other.kinds))
                .all(|(a, b)| a.contributed == b.contributed && a.spec().same_declaration(b.spec()))
    }

    /// The note `name` was [`reserve`](Self::reserve)d with, or `None` when
    /// this registry has not reserved it.
    #[must_use]
    pub fn reserved(&self, name: &str) -> Option<&'static str> {
        self.reserved
            .iter()
            .find(|(reserved, _)| *reserved == name)
            .map(|(_, note)| *note)
    }

    /// Every [`reserve`](Self::reserve)d name with its note, in the order
    /// they were reserved; `src`, reserved on every registry, is not among
    /// them.
    pub fn reservations(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        self.reserved.iter().copied()
    }

    /// A reference to the document of `kind` with ID `id`, or `None` when no
    /// such kind is registered or `id` does not match its ID template (see
    /// [`Kind::bind_id`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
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
    /// assert_eq!(registry.doc_ref("widget", "a"), Some(DocRef::new("widget", "a")));
    /// assert_eq!(registry.doc_ref("widget", "a/b"), None);
    /// assert_eq!(registry.doc_ref("gadget", "a"), None);
    /// ```
    #[must_use]
    pub fn doc_ref(&self, kind: &str, id: &str) -> Option<DocRef> {
        let found = self.kind(kind)?;
        found.bind_id(id)?;
        Some(DocRef::new(found.name(), id))
    }

    /// The values `doc`'s ID binds to its kind's ID variables, or `None` when
    /// its kind is not registered or its ID does not match the kind's ID
    /// template.
    #[must_use]
    pub fn id_bindings(&self, doc: &DocRef) -> Option<Vec<(&'static str, String)>> {
        self.kind(doc.kind())?.bind_id(doc.id())
    }

    /// The path of `doc` in project `project`, in its kind's first-declared
    /// layout — a kind declares its primary layout first — or `None` when
    /// its kind is not registered, its ID does not match the kind's ID
    /// template, or the result is not a valid [`RelPath`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{widget}",
    ///     layouts: &[
    ///         Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" },
    ///         Layout { name: "archive", template: "projects/{project}/old/{widget}.md" },
    ///     ],
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let path = registry.doc_path(&DocRef::new("widget", "a"), "p").unwrap();
    /// assert_eq!(path.as_str(), "projects/p/widgets/a.md");
    /// ```
    #[must_use]
    pub fn doc_path(&self, doc: &DocRef, project: &str) -> Option<RelPath> {
        let kind = self.kind(doc.kind())?;
        let bindings = kind.bind_id(doc.id())?;
        let (_, template) = kind.layouts.first()?;
        let mut pairs: Vec<(&str, &str)> = vec![(SCOPE, project)];
        pairs.extend(bindings.iter().map(|(var, value)| (*var, value.as_str())));
        RelPath::new(&template.render(&pairs)?).ok()
    }

    /// Each of `doc`'s kind's layouts, in declaration order, with the path
    /// it gives `doc` in project `project`, or `None` when its kind is not
    /// registered, its ID does not match the kind's ID template, or a path
    /// is not a valid [`RelPath`].
    #[must_use]
    pub fn layout_paths(
        &self,
        doc: &DocRef,
        project: &str,
    ) -> Option<Vec<(&'static str, RelPath)>> {
        let kind = self.kind(doc.kind())?;
        let bindings = kind.bind_id(doc.id())?;
        let mut pairs: Vec<(&str, &str)> = vec![(SCOPE, project)];
        pairs.extend(bindings.iter().map(|(var, value)| (*var, value.as_str())));
        kind.layouts
            .iter()
            .map(|(layout, template)| {
                Some((*layout, RelPath::new(&template.render(&pairs)?).ok()?))
            })
            .collect()
    }

    /// Where `doc` is stored in project `project` now: the first of its
    /// kind's layout paths ([`KindRegistry::layout_paths`]) that exists, or
    /// `None` when there is none.
    #[must_use]
    pub fn locate(&self, store: &impl Store, doc: &DocRef, project: &str) -> Option<RelPath> {
        self.layout_paths(doc, project)?
            .into_iter()
            .map(|(_, path)| path)
            .find(|path| store.exists(path))
    }

    /// The path of the document of `kind` in `layout` whose variables
    /// `bindings` binds, or `None` when the kind or layout is unknown, a
    /// variable is unbound, or the result is not a valid [`RelPath`].
    ///
    /// A value holding `/` spans several path segments.
    #[must_use]
    pub fn path(&self, kind: &str, layout: &str, bindings: &[(&str, &str)]) -> Option<RelPath> {
        let template = self.kind(kind)?.layout(layout)?;
        RelPath::new(&template.render(bindings)?).ok()
    }

    /// Where `path` sits among the registered kinds, or `None` when it
    /// matches no layout.
    ///
    /// Total over any `&str`: it only splits and compares, so an empty,
    /// `.`, `..` or `\`-holding segment is matched like any other text.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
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
    ///
    /// let at = registry.classify("projects/p/widgets/a.md").unwrap();
    /// assert_eq!(at.label(), "widget/a");
    /// assert_eq!(at.var("project"), Some("p"));
    /// assert!(registry.classify("projects/p/gadgets/a.md").is_none());
    /// ```
    #[must_use]
    pub fn classify(&self, path: &str) -> Option<Located> {
        let segments: Vec<&str> = path.split('/').collect();
        self.locate_segments(&segments)
    }

    /// Whether `path` is where a document of `kind` in `layout` is stored:
    /// [`classify`](Self::classify) assigns it to that kind and layout. A
    /// path another kind's more specific layout claims is not held, even
    /// when `kind`'s template would render it.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    /// use rdm_kernel::store::RelPath;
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
    /// // A more specific layout in the same directory.
    /// registry.register(KindSpec {
    ///     name: "gadget",
    ///     id: "{gadget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/gadget-{gadget}.md" }],
    ///     aliases: &[],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    ///
    /// let path = |p| RelPath::new(p).unwrap();
    /// assert!(registry.holds("widget", "active", &path("projects/p/widgets/a.md")));
    /// assert!(!registry.holds("widget", "active", &path("projects/p/widgets/gadget-a.md")));
    /// assert!(registry.holds("gadget", "active", &path("projects/p/widgets/gadget-a.md")));
    /// ```
    #[must_use]
    pub fn holds(&self, kind: &str, layout: &str, path: &RelPath) -> bool {
        self.classify(path.as_str())
            .is_some_and(|at| at.kind == kind && at.layout == layout)
    }

    /// A human label for a plan-repo path: `<kind>/<id>` when the path sits
    /// in one of this registry's layouts, the path itself otherwise.
    ///
    /// Used to name a document in error messages (`StaleWrite`,
    /// `ChangesetPathOverwritten`, ...). Total over any `&str`, like
    /// [`KindRegistry::classify`], which it is built on: it never constructs
    /// a `RelPath`, so a malformed path falls back to the raw text instead of
    /// panicking.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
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
    ///
    /// assert_eq!(registry.label_path("projects/p/widgets/a.md"), "widget/a");
    /// assert_eq!(registry.label_path("rdm.toml"), "rdm.toml");
    /// ```
    #[must_use]
    pub fn label_path(&self, path: &str) -> String {
        self.classify(path)
            .map_or_else(|| path.to_string(), |at| at.label())
    }

    /// Where a path made of `segments` sits: the most specific layout they
    /// match, segment for segment.
    fn locate_segments(&self, segments: &[&str]) -> Option<Located> {
        let mut best: Option<(usize, &Kind, &'static str, Bindings)> = None;
        for kind in &self.kinds {
            for (layout, template) in &kind.layouts {
                let Some(bindings) = template.bind(segments) else {
                    continue;
                };
                let specificity = template.literal_len();
                if best.as_ref().is_none_or(|(most, ..)| specificity > *most) {
                    best = Some((specificity, kind, layout, bindings));
                }
            }
        }
        let (_, kind, layout, bindings) = best?;
        let id = {
            let pairs: Vec<(&str, &str)> = bindings.iter().map(|(k, v)| (*k, v.as_str())).collect();
            kind.id.render(&pairs).unwrap_or_default()
        };
        Some(Located {
            kind: kind.name(),
            layout,
            bindings,
            id,
        })
    }

    /// The documents of `kind` in `store`, in layout `layout` or, for
    /// `None`, every layout of the kind, among those whose variables agree
    /// with `bound`.
    ///
    /// Results come layout by layout in declaration order; within a layout,
    /// in the order of the directory entries that name them, compared
    /// segment by segment as whole entry names. A path counts only when
    /// [`classify`](Self::classify) assigns it to this kind and layout,
    /// taking a bound value as one segment even when it holds `/`. An
    /// unknown kind or layout, or a missing directory, yields nothing.
    ///
    /// # Errors
    ///
    /// Returns what [`Store::list`] returns when a directory cannot be read.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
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
    /// for path in ["projects/p/widgets/b.md", "projects/p/widgets/a.md", "projects/p/widgets/x.txt"] {
    ///     store.write(&RelPath::new(path).unwrap(), "---\n---\n".to_string()).unwrap();
    /// }
    ///
    /// let found = registry.enumerate(&store, "widget", None, &[("project", "p")]).unwrap();
    /// let ids: Vec<&str> = found.iter().map(|f| f.at.id()).collect();
    /// assert_eq!(ids, ["a", "b"]);
    /// ```
    pub fn enumerate(
        &self,
        store: &impl Store,
        kind: &str,
        layout: Option<&str>,
        bound: &[(&str, &str)],
    ) -> Result<Vec<Found>> {
        let Some(found_kind) = self.kind(kind) else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for (name, template) in &found_kind.layouts {
            if layout.is_some_and(|wanted| wanted != *name) {
                continue;
            }
            let mut candidates = Vec::new();
            walk(
                store,
                &template.segments,
                RelPath::root(),
                &mut Vec::new(),
                bound,
                &mut candidates,
            )?;
            for (path, names) in candidates {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let Some(at) = self.locate_segments(&names) else {
                    continue;
                };
                if at.kind == found_kind.name() && at.layout == *name {
                    found.push(Found { path, at });
                }
            }
        }
        Ok(found)
    }

    /// The value of ID variable `var` that `value` stands for among the
    /// documents of `kind` in `layout` agreeing with `bound`.
    ///
    /// When the kind declares no alias on `var` whose form `value` has
    /// ([`Kind::alias_for`]), `value` stands for itself and is returned
    /// unchanged without reading the store.
    ///
    /// For an [`AliasForm::U32`] value every such document is read, checked
    /// with the kind's [`view_check`](KindSpec::view_check) and parsed, and
    /// the first, in [`enumerate`](Self::enumerate) order, whose alias field
    /// holds the value gives the answer; `None` when no document does. A
    /// document without the field, or whose field holds something else,
    /// does not match.
    ///
    /// For an [`AliasForm::NumberedPrefix`] value, `<prefix><digits>-<rest>`,
    /// no document is read and the answer is never `None`: the value itself
    /// when a document of the kind is stored under it in `layout`, else
    /// `rest` when one is stored under that, else the value itself. "Stored
    /// under" means the path exists and the kind holds it
    /// ([`holds`](Self::holds)), so another kind's file is never the answer.
    /// The prefix is stripped from the value once; a value outside the form
    /// is never extended with one, so the alias runs one way only.
    ///
    /// # Errors
    ///
    /// Returns what [`enumerate`](Self::enumerate) or [`Store::read`]
    /// returns, the first error the view check returns for any of the
    /// documents, or [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`]
    /// naming the document whose frontmatter does not parse. A
    /// `NumberedPrefix` value never fails.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::kind::{Alias, AliasForm, KindHooks, KindRegistry, KindSpec, Layout, Roles};
    /// use rdm_kernel::store::{MemoryStore, RelPath, Store};
    ///
    /// let mut registry = KindRegistry::new();
    /// registry.register(KindSpec {
    ///     name: "widget",
    ///     id: "{widget}",
    ///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
    ///     aliases: &[
    ///         Alias { var: "widget", form: AliasForm::U32 { field: "n" } },
    ///         Alias { var: "widget", form: AliasForm::NumberedPrefix { prefix: "w-" } },
    ///     ],
    ///     roles: Roles::default(),
    ///     references: &[],
    ///     view_check: None,
    ///     hooks: KindHooks::default(),
    ///     parts: None,
    /// }).unwrap();
    /// let mut store = MemoryStore::new();
    /// store.write(&RelPath::new("projects/p/widgets/bolt.md").unwrap(), "---\nn: 7\n---\n".to_string()).unwrap();
    ///
    /// let bound = [("project", "p")];
    /// let resolve = |value| registry.resolve_alias(&store, "widget", "active", &bound, "widget", value);
    /// assert_eq!(resolve("7").unwrap().as_deref(), Some("bolt"));
    /// assert_eq!(resolve("8").unwrap(), None);
    /// assert_eq!(resolve("nut").unwrap().as_deref(), Some("nut"));
    /// assert_eq!(resolve("w-3-bolt").unwrap().as_deref(), Some("bolt"));
    /// assert_eq!(resolve("w-3-nut").unwrap().as_deref(), Some("w-3-nut"));
    /// ```
    pub fn resolve_alias(
        &self,
        store: &impl Store,
        kind: &str,
        layout: &str,
        bound: &[(&str, &str)],
        var: &str,
        value: &str,
    ) -> Result<Option<String>> {
        let Some(found_kind) = self.kind(kind) else {
            return Ok(Some(value.to_string()));
        };
        let Some(alias) = found_kind.alias_for(var, value) else {
            return Ok(Some(value.to_string()));
        };
        let field = match alias.form {
            AliasForm::U32 { field } => field,
            AliasForm::NumberedPrefix { .. } => {
                let stored = |candidate: &str| {
                    let mut bindings: Vec<(&str, &str)> = bound.to_vec();
                    bindings.push((var, candidate));
                    self.path(kind, layout, &bindings)
                        .is_some_and(|path| store.exists(&path) && self.holds(kind, layout, &path))
                };
                let rest = alias.form.remainder(value);
                let answer = match rest {
                    Some(rest) if !stored(value) && stored(rest) => rest,
                    _ => value,
                };
                return Ok(Some(answer.to_string()));
            }
        };
        let wanted = value.parse::<u32>().ok();
        let mut resolved = None;
        // Every document is checked, not only those before the first
        // match, so a malformed one fails the lookup wherever it sorts.
        for found in self.enumerate(store, kind, Some(layout), bound)? {
            let Some(text) = read_listed(store, &found.path)? else {
                continue;
            };
            if let Some(check) = found_kind.view_check() {
                check(&found.path, &text)?;
            }
            let doc = Doc::parse(&text).map_err(|err| match err {
                Error::FrontmatterParse(problem) => {
                    Error::FrontmatterParse(problem.in_document(found.path.as_str()))
                }
                other => other,
            })?;
            if resolved.is_some() {
                continue;
            }
            let held = alias_number(&doc, field);
            if held.is_some() && held == wanted {
                resolved = found.at.var(var).map(str::to_string);
            }
        }
        Ok(resolved)
    }
}

/// The number `doc`'s frontmatter field `field` holds, or `None` when it
/// has no such field or the field does not hold a `u32`.
fn alias_number(doc: &Doc, field: &str) -> Option<u32> {
    doc.entry(field).and_then(|entry| {
        crate::frontmatter::from_frontmatter::<BTreeMap<String, u32>>(entry)
            .ok()
            .and_then(|map| map.get(field).copied())
    })
}

/// Collects into `out` the paths under `dir` that `segments` match, each
/// with the entry name it gives every template segment, binding variables
/// `bound` names to their values and listing directories for the rest.
/// Entries are visited in name order.
///
/// A bound value is one name even when it holds `/`, so the names line up
/// with the template's segments where the joined path would not.
fn walk(
    store: &impl Store,
    segments: &[Segment],
    dir: RelPath,
    names: &mut Vec<String>,
    bound: &[(&str, &str)],
    out: &mut Vec<(RelPath, Vec<String>)>,
) -> Result<()> {
    let Some((segment, rest)) = segments.split_first() else {
        return Ok(());
    };
    let last = rest.is_empty();
    let fixed = match *segment {
        Segment::Literal(literal) => Some(literal.to_string()),
        Segment::Var { var, .. } => lookup(bound, var).map(|value| segment.render(value)),
    };
    if let Some(name) = fixed {
        let Ok(path) = dir.join(&name) else {
            return Ok(());
        };
        names.push(name);
        if !last {
            walk(store, rest, path, names, bound, out)?;
        } else if store.exists(&path) {
            out.push((path, names.clone()));
        }
        names.pop();
        return Ok(());
    }
    let mut entries = store.list(&dir)?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let wanted = if last {
        DirEntryKind::File
    } else {
        DirEntryKind::Dir
    };
    for entry in entries {
        if entry.kind != wanted || segment.matches(&entry.name).is_none() {
            continue;
        }
        let Ok(path) = dir.join(&entry.name) else {
            continue;
        };
        names.push(entry.name);
        if last {
            out.push((path, names.clone()));
        } else {
            walk(store, rest, path, names, bound, out)?;
        }
        names.pop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::store::MemoryStore;

    const WIDGET_LAYOUTS: &[Layout] = &[
        Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        },
        Layout {
            name: "archive",
            template: "projects/{project}/archive/widgets/{widget}.md",
        },
    ];

    const GADGET_LAYOUTS: &[Layout] = &[Layout {
        name: "active",
        template: "projects/{project}/gadgets/{gadget}.md",
    }];

    /// A kind named `name` with ID `id` and `layouts`, and nothing else.
    fn spec(name: &'static str, id: &'static str, layouts: &'static [Layout]) -> KindSpec {
        KindSpec {
            name,
            id,
            layouts,
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        }
    }

    fn widget() -> KindSpec {
        spec("widget", "{widget}", WIDGET_LAYOUTS)
    }

    fn registry_with(specs: &[KindSpec]) -> KindRegistry {
        let mut registry = KindRegistry::new();
        for spec in specs {
            registry.register(*spec).unwrap();
        }
        registry
    }

    const WIDGET_KEYS: &[&str] = &["title", "status"];

    fn widget_keys() -> &'static [&'static str] {
        WIDGET_KEYS
    }

    #[test]
    fn a_kind_declares_its_frontmatter_keys_through_its_hooks() {
        let declaring = KindSpec {
            hooks: KindHooks {
                declared_keys: Some(widget_keys),
                ..KindHooks::NONE
            },
            ..widget()
        };
        let registry = registry_with(&[declaring]);
        let keys = registry
            .kind("widget")
            .unwrap()
            .hooks()
            .declared_keys
            .expect("the spec's hook is read back");
        assert_eq!(keys(), WIDGET_KEYS);
        assert!(KindHooks::NONE.declared_keys.is_none());
    }

    fn put(store: &mut MemoryStore, path: &str, content: &str) {
        store
            .write(&RelPath::new(path).unwrap(), content.to_string())
            .unwrap();
    }

    fn ids(found: &[Found]) -> Vec<&str> {
        found.iter().map(|found| found.at.id()).collect()
    }

    const WIDGET_STATUSES: &[StatusValue] = &[
        StatusValue {
            value: "fresh",
            stage: Lifecycle::Pending,
        },
        StatusValue {
            value: "turning",
            stage: Lifecycle::InProgress,
        },
        StatusValue {
            value: "checking",
            stage: Lifecycle::NeedsReview,
        },
        StatusValue {
            value: "checked",
            stage: Lifecycle::Reviewed,
        },
        StatusValue {
            value: "shipped",
            stage: Lifecycle::Done,
        },
        StatusValue {
            value: "stuck",
            stage: Lifecycle::Blocked,
        },
        StatusValue {
            value: "scrapped",
            stage: Lifecycle::WontFix,
        },
    ];

    fn with_statuses(statuses: &'static [StatusValue]) -> KindSpec {
        KindSpec {
            roles: Roles {
                status: Some("status"),
                statuses,
                ..Roles::default()
            },
            ..widget()
        }
    }

    #[test]
    fn stage_of_maps_each_declared_value_to_its_stage() {
        let registry = registry_with(&[with_statuses(WIDGET_STATUSES)]);
        let widget = registry.kind("widget").unwrap();
        for status in WIDGET_STATUSES {
            assert_eq!(widget.stage_of(status.value), Some(status.stage));
        }
        assert_eq!(widget.status_values(), WIDGET_STATUSES);
    }

    #[test]
    fn stage_of_an_undeclared_value_is_none() {
        let registry = registry_with(&[with_statuses(WIDGET_STATUSES), gadget_spec()]);
        assert_eq!(registry.kind("widget").unwrap().stage_of("lost"), None);
        assert_eq!(registry.kind("widget").unwrap().stage_of("Fresh"), None);
        let gadget = registry.kind("gadget").unwrap();
        assert!(gadget.status_values().is_empty());
        assert_eq!(gadget.stage_of("fresh"), None);
    }

    fn gadget_spec() -> KindSpec {
        spec("gadget", "{gadget}", GADGET_LAYOUTS)
    }

    #[test]
    fn a_status_value_declared_twice_is_refused() {
        const TWICE: &[StatusValue] = &[
            StatusValue {
                value: "fresh",
                stage: Lifecycle::Pending,
            },
            StatusValue {
                value: "shipped",
                stage: Lifecycle::Done,
            },
            StatusValue {
                value: "fresh",
                stage: Lifecycle::InProgress,
            },
        ];
        let mut registry = KindRegistry::new();
        let refused = registry.register(with_statuses(TWICE)).unwrap_err();
        assert_eq!(
            refused,
            KindError::DuplicateStatus {
                kind: "widget".to_string(),
                value: "fresh".to_string(),
            }
        );
        assert_eq!(
            refused.to_string(),
            "kind `widget`: status value `fresh` is declared twice"
        );
        assert!(registry.kind("widget").is_none());
    }

    #[test]
    fn lifecycle_stages_answer_their_questions() {
        let terminal: Vec<bool> = WIDGET_STATUSES
            .iter()
            .map(|s| s.stage.is_terminal())
            .collect();
        assert_eq!(terminal, [false, false, false, false, true, false, true]);
        let done: Vec<bool> = WIDGET_STATUSES.iter().map(|s| s.stage.is_done()).collect();
        assert_eq!(done, [false, false, false, false, true, false, false]);
        let review: Vec<bool> = WIDGET_STATUSES
            .iter()
            .map(|s| s.stage.awaits_review())
            .collect();
        assert_eq!(review, [false, false, true, false, false, false, false]);
        let spelled: Vec<String> = WIDGET_STATUSES
            .iter()
            .map(|s| serde_json::to_string(&s.stage).unwrap())
            .collect();
        assert_eq!(
            spelled,
            [
                "\"pending\"",
                "\"in-progress\"",
                "\"needs-review\"",
                "\"reviewed\"",
                "\"done\"",
                "\"blocked\"",
                "\"wont-fix\""
            ]
        );
    }

    #[test]
    fn layout_paths_lists_each_layout_in_declaration_order() {
        let registry = registry_with(&[widget()]);
        let paths = registry
            .layout_paths(&DocRef::new("widget", "a"), "p")
            .unwrap();
        let paths: Vec<(&str, &str)> = paths
            .iter()
            .map(|(layout, path)| (*layout, path.as_str()))
            .collect();
        assert_eq!(
            paths,
            [
                ("active", "projects/p/widgets/a.md"),
                ("archive", "projects/p/archive/widgets/a.md"),
            ]
        );
        assert!(
            registry
                .layout_paths(&DocRef::new("gadget", "a"), "p")
                .is_none()
        );
        assert!(
            registry
                .layout_paths(&DocRef::new("widget", "a/b"), "p")
                .is_none()
        );
    }

    #[test]
    fn locate_finds_the_first_layout_that_exists() {
        let registry = registry_with(&[widget()]);
        let doc = DocRef::new("widget", "a");
        let mut store = MemoryStore::new();
        assert_eq!(registry.locate(&store, &doc, "p"), None);
        put(&mut store, "projects/p/archive/widgets/a.md", "archived");
        assert_eq!(
            registry.locate(&store, &doc, "p").unwrap().as_str(),
            "projects/p/archive/widgets/a.md"
        );
        put(&mut store, "projects/p/widgets/a.md", "active");
        assert_eq!(
            registry.locate(&store, &doc, "p").unwrap().as_str(),
            "projects/p/widgets/a.md"
        );
        assert_eq!(
            registry.locate(&store, &DocRef::new("gadget", "a"), "p"),
            None
        );
    }

    #[test]
    fn a_malformed_template_is_refused() {
        for template in [
            "",
            "a//{widget}",
            "a/{widget}/",
            "a/{widget",
            "a/widget}",
            "a/}{widget",
            "a/{widget}{other}",
            "a/{wid}get}",
            "a/{}",
            "a/{Widget}",
            "a/{wid-get}",
            "{widget}/{widget}",
        ] {
            let layouts: &'static [Layout] = Box::leak(Box::new([Layout {
                name: "active",
                template,
            }]));
            let mut registry = KindRegistry::new();
            let result = registry.register(spec("widget", "{widget}", layouts));
            assert!(
                matches!(result, Err(KindError::MalformedTemplate { .. })),
                "{template:?}: {result:?}"
            );
        }
        let mut registry = KindRegistry::new();
        assert!(matches!(
            registry.register(spec("widget", "{widget", WIDGET_LAYOUTS)),
            Err(KindError::MalformedTemplate { .. })
        ));
    }

    #[test]
    fn layout_variables_must_be_the_scope_plus_the_id_variables() {
        for template in [
            "widgets/{widget}.md",
            "projects/{project}/widgets.md",
            "projects/{project}/{shelf}/{widget}.md",
        ] {
            let layouts: &'static [Layout] = Box::leak(Box::new([Layout {
                name: "active",
                template,
            }]));
            let mut registry = KindRegistry::new();
            assert_eq!(
                registry.register(spec("widget", "{widget}", layouts)),
                Err(KindError::MismatchedVariables {
                    kind: "widget".to_string(),
                    layout: "active".to_string()
                }),
                "{template}"
            );
        }
    }

    #[test]
    fn the_id_must_not_use_the_scope() {
        let mut registry = KindRegistry::new();
        assert_eq!(
            registry.register(spec("widget", "{project}/{widget}", WIDGET_LAYOUTS)),
            Err(KindError::ScopeInId("widget".to_string()))
        );
    }

    #[test]
    fn names_must_be_free_and_unreserved() {
        let mut registry = registry_with(&[widget()]);
        assert_eq!(
            registry.register(widget()),
            Err(KindError::DuplicateKind("widget".to_string()))
        );
        let gadget = &[Layout {
            name: "active",
            template: "projects/{project}/gadgets/{src}.md",
        }];
        assert_eq!(
            registry.register(spec("src", "{src}", gadget)),
            Err(KindError::ReservedName("src".to_string()))
        );
    }

    #[test]
    fn a_layout_identical_up_to_variable_names_is_refused() {
        let mut registry = registry_with(&[widget()]);
        let same = &[Layout {
            name: "main",
            template: "projects/{project}/widgets/{gadget}.md",
        }];
        assert_eq!(
            registry.register(spec("gadget", "{gadget}", same)),
            Err(KindError::DuplicateLayout {
                kind: "gadget".to_string(),
                layout: "main".to_string(),
                existing_kind: "widget".to_string(),
                existing_layout: "active".to_string(),
            })
        );
        let twice = &[
            Layout {
                name: "a",
                template: "projects/{project}/gadgets/{gadget}.md",
            },
            Layout {
                name: "b",
                template: "projects/{project}/gadgets/{gadget}.md",
            },
        ];
        assert_eq!(
            registry.register(spec("gadget", "{gadget}", twice)),
            Err(KindError::DuplicateLayout {
                kind: "gadget".to_string(),
                layout: "b".to_string(),
                existing_kind: "gadget".to_string(),
                existing_layout: "a".to_string(),
            })
        );
        let named_twice = &[
            Layout {
                name: "a",
                template: "projects/{project}/gadgets/{gadget}.md",
            },
            Layout {
                name: "a",
                template: "projects/{project}/old-gadgets/{gadget}.md",
            },
        ];
        assert_eq!(
            registry.register(spec("gadget", "{gadget}", named_twice)),
            Err(KindError::DuplicateLayoutName {
                kind: "gadget".to_string(),
                layout: "a".to_string()
            })
        );
        // A refused registration registers nothing.
        assert!(registry.kind("gadget").is_none());
    }

    #[test]
    fn aliases_and_references_must_name_id_variables() {
        let mut registry = KindRegistry::new();
        let mut aliased = widget();
        aliased.aliases = &[Alias {
            var: "shelf",
            form: AliasForm::U32 { field: "n" },
        }];
        assert_eq!(
            registry.register(aliased),
            Err(KindError::UnknownAliasVariable {
                kind: "widget".to_string(),
                var: "shelf".to_string()
            })
        );
        for relative in ["gadget/{shelf}/{value}", "gadget/{widget}", "{value"] {
            let references: &'static [ReferenceField] = Box::leak(Box::new([ReferenceField {
                field: "parts",
                rel: "contains",
                relative,
                backlinks: Backlink::Hidden,
                link_floor: false,
            }]));
            let mut referring = widget();
            referring.references = references;
            assert_eq!(
                registry.register(referring),
                Err(KindError::MalformedReference {
                    kind: "widget".to_string(),
                    field: "parts".to_string()
                }),
                "{relative}"
            );
        }
        let mut referring = widget();
        referring.references = &[ReferenceField {
            field: "parts",
            rel: "contains",
            relative: "gadget/{widget}/{value}",
            backlinks: Backlink::Hidden,
            link_floor: false,
        }];
        registry.register(referring).unwrap();
        let parts = registry.kind("widget").unwrap().reference("parts").unwrap();
        assert_eq!(
            parts.relative_ref(&[("widget", "w")], "bolt").as_deref(),
            Some("gadget/w/bolt")
        );
    }

    #[test]
    fn register_refuses_malformed_parts() {
        let refused = || KindError::MalformedParts {
            kind: "widget".to_string(),
            field: "notes".to_string(),
        };
        for (name, number, body) in [
            ("note", "", "text"),
            ("note", "n", ""),
            ("note", "n", "n"),
            ("", "n", "text"),
        ] {
            let mut noted = widget();
            noted.parts = Some(Parts {
                field: "notes",
                name,
                number,
                body,
                fragment: None,
            });
            assert_eq!(
                KindRegistry::new().register(noted),
                Err(refused()),
                "{name:?} {number:?} {body:?}"
            );
        }
        for fragment in ["", "c1", "c-", "#c"] {
            let mut noted = widget();
            noted.parts = Some(Parts {
                field: "notes",
                name: "note",
                number: "n",
                body: "text",
                fragment: Some(fragment),
            });
            assert_eq!(
                KindRegistry::new().register(noted),
                Err(refused()),
                "{fragment:?}"
            );
        }
        let mut referring = widget();
        referring.references = &[ReferenceField {
            field: "notes",
            rel: "contains",
            relative: "gadget/{value}",
            backlinks: Backlink::Hidden,
            link_floor: false,
        }];
        referring.parts = Some(Parts {
            field: "notes",
            name: "note",
            number: "n",
            body: "text",
            fragment: None,
        });
        assert_eq!(KindRegistry::new().register(referring), Err(refused()));

        let mut noted = widget();
        let parts = Parts {
            field: "notes",
            name: "note",
            number: "n",
            body: "text",
            fragment: Some("c"),
        };
        noted.parts = Some(parts);
        let registry = registry_with(&[noted]);
        assert_eq!(registry.kind("widget").unwrap().parts(), Some(&parts));
        assert_eq!(
            refused().to_string(),
            "kind `widget`: parts field `notes` must not be a reference field, its name must be non-empty, its number and body keys must be distinct and non-empty, and its fragment, if any, must be ASCII letters"
        );
    }

    #[test]
    fn ref_keys_must_spell_every_id_variable() {
        let layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{widget}.md",
        }];
        for keys in [&["shelf"][..], &["a", "b", "c"][..]] {
            let mut keyed = spec("widget", "{shelf}/{widget}", layouts);
            keyed.roles.ref_keys = Box::leak(keys.to_vec().into_boxed_slice());
            assert_eq!(
                KindRegistry::new().register(keyed),
                Err(KindError::MalformedRefKeys("widget".to_string())),
                "{keys:?}"
            );
        }
        let mut keyed = spec("widget", "{shelf}/{widget}", layouts);
        keyed.roles.ref_keys = &["rack", "slug"];
        let registry = registry_with(&[keyed]);
        let roles = registry.kind("widget").unwrap().roles();
        assert_eq!(roles.ref_key(0, "shelf"), "rack");
        assert_eq!(roles.ref_key(1, "widget"), "slug");
        let unkeyed = registry_with(&[spec("widget", "{shelf}/{widget}", layouts)]);
        let roles = unkeyed.kind("widget").unwrap().roles();
        assert_eq!(roles.ref_key(1, "widget"), "widget");
    }

    #[test]
    fn container_of_is_the_kind_whose_id_prefixes_this_one() {
        let shelf_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/shelf.md",
        }];
        let item_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{item}.md",
        }];
        let pin_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{item}/{pin}.md",
        }];
        let prefix_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelf-tops/{shelfx}.md",
        }];
        let registry = registry_with(&[
            spec("shelf", "{shelf}", shelf_layouts),
            spec("item", "{shelf}/{item}", item_layouts),
            spec("pin", "{shelf}/{item}/{pin}", pin_layouts),
            spec("top", "{shelfx}", prefix_layouts),
        ]);
        let container = |kind| registry.container_of(kind).map(Kind::name);
        assert_eq!(container("item"), Some("shelf"));
        assert_eq!(container("pin"), Some("item"));
        assert_eq!(container("shelf"), None);
        assert_eq!(container("top"), None);
        assert_eq!(container("nope"), None);
    }

    #[test]
    fn ordered_sorts_a_numerically_aliased_kind_by_its_alias_field() {
        let mut aliased = widget();
        // A prefix alias declared first plays no part in the order.
        aliased.aliases = &[
            Alias {
                var: "widget",
                form: AliasForm::NumberedPrefix { prefix: "w-" },
            },
            Alias {
                var: "widget",
                form: AliasForm::U32 { field: "n" },
            },
        ];
        let registry = registry_with(&[aliased, spec("gadget", "{gadget}", GADGET_LAYOUTS)]);
        let mut store = MemoryStore::new();
        for (path, n) in [
            ("projects/p/widgets/a.md", "n: 10\n"),
            ("projects/p/widgets/b.md", "n: 2\n"),
            ("projects/p/widgets/c.md", "title: c\n"),
            ("projects/p/widgets/d.md", "n: 2\n"),
            ("projects/p/gadgets/z.md", "n: 1\n"),
            ("projects/p/gadgets/y.md", "n: 2\n"),
        ] {
            put(&mut store, path, &format!("---\n{n}---\n"));
        }
        let ordered = |kind: &str| -> Vec<String> {
            let found = registry
                .enumerate(&store, kind, None, &[("project", "p")])
                .unwrap()
                .into_iter()
                .map(|found| {
                    let doc = Doc::parse(&store.read(&found.path).unwrap()).unwrap();
                    (found, doc)
                })
                .collect();
            registry
                .ordered(kind, found)
                .into_iter()
                .map(|(found, _)| found.at.id().to_string())
                .collect()
        };
        // No alias value first, then by value, ties in ID order.
        assert_eq!(ordered("widget"), ["c", "b", "d", "a"]);
        // A kind with no numeric alias keeps ID order.
        assert_eq!(ordered("gadget"), ["y", "z"]);
    }

    #[test]
    fn the_layout_with_the_most_literal_bytes_wins() {
        let shelf_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/shelf.md",
        }];
        let item_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{item}.md",
        }];
        // Whichever is registered first, the literal file name wins.
        for order in [[0, 1], [1, 0]] {
            let specs = [
                spec("shelf", "{shelf}", shelf_layouts),
                spec("item", "{shelf}/{item}", item_layouts),
            ];
            let registry = registry_with(&[specs[order[0]], specs[order[1]]]);
            let shelf = registry
                .classify("projects/p/shelves/top/shelf.md")
                .unwrap();
            assert_eq!(shelf.label(), "shelf/top");
            let item = registry.classify("projects/p/shelves/top/bolt.md").unwrap();
            assert_eq!(item.label(), "item/top/bolt");
            assert_eq!(item.var("item"), Some("bolt"));
        }
    }

    #[test]
    fn among_equally_specific_layouts_the_first_registered_wins() {
        // Different shapes, 12 literal bytes each, both matching one path.
        let wide_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/w/{x}.md",
        }];
        let deep_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/{y}/a.md",
        }];
        let specs = [
            spec("wide", "{x}", wide_layouts),
            spec("deep", "{y}", deep_layouts),
        ];
        let mut store = MemoryStore::new();
        put(&mut store, "projects/p/w/a.md", "---\n---\n");
        let p = [("project", "p")];
        for (order, winner, loser, label) in [
            ([0, 1], "wide", "deep", "wide/a"),
            ([1, 0], "deep", "wide", "deep/w"),
        ] {
            let registry = registry_with(&[specs[order[0]], specs[order[1]]]);
            assert_eq!(
                registry.classify("projects/p/w/a.md").unwrap().label(),
                label
            );
            let won = registry.enumerate(&store, winner, None, &p).unwrap();
            assert_eq!(won.len(), 1);
            assert_eq!(won[0].at.label(), label);
            assert!(
                registry
                    .enumerate(&store, loser, None, &p)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn a_variable_may_match_empty_text_and_a_suffix_strips_once() {
        let registry = registry_with(&[widget()]);
        assert_eq!(
            registry.classify("projects/p/widgets/.md").unwrap().label(),
            "widget/"
        );
        assert_eq!(
            registry
                .classify("projects//widgets/a.md")
                .unwrap()
                .var("project"),
            Some("")
        );
        assert_eq!(
            registry
                .classify("projects/p/widgets/x.md.md")
                .unwrap()
                .label(),
            "widget/x.md"
        );
    }

    #[test]
    fn label_path_names_a_located_path_by_kind_and_id_and_others_verbatim() {
        let registry = registry_with(&[widget()]);
        assert_eq!(registry.label_path("projects/p/widgets/a.md"), "widget/a");
        for path in ["", "rdm.toml", "a/../b", "projects\\p\\widgets\\a.md"] {
            assert_eq!(registry.label_path(path), path, "{path:?}");
        }
    }

    #[test]
    fn classify_is_total() {
        let registry = registry_with(&[widget()]);
        let long = "a/".repeat(10_000);
        for path in [
            "",
            "/",
            "..",
            ".",
            "\\",
            "projects",
            "projects/p",
            "projects/p/widgets",
            "projects/p/widgets/a",
            "projects/p/widgets/a.md/",
            "projects/p/widgets/sub/a.md",
            long.as_str(),
        ] {
            assert!(registry.classify(path).is_none(), "{path:?}");
        }
        // Text `RelPath` refuses is still matched as text.
        let odd = registry.classify("projects/../widgets/a\\b.md").unwrap();
        assert_eq!(odd.var("project"), Some(".."));
        assert_eq!(odd.id(), "a\\b");
    }

    #[test]
    fn path_renders_a_layout_or_answers_none() {
        let registry = registry_with(&[widget()]);
        let bindings = [("project", "p"), ("widget", "a")];
        assert_eq!(
            registry
                .path("widget", "archive", &bindings)
                .unwrap()
                .as_str(),
            "projects/p/archive/widgets/a.md"
        );
        // A slash in a value spans segments, as text formatting would.
        assert_eq!(
            registry
                .path("widget", "active", &[("project", "p"), ("widget", "a/b")])
                .unwrap()
                .as_str(),
            "projects/p/widgets/a/b.md"
        );
        assert_eq!(registry.path("widget", "active", &[("project", "p")]), None);
        assert_eq!(registry.path("gadget", "active", &bindings), None);
        assert_eq!(registry.path("widget", "attic", &bindings), None);
        assert_eq!(
            registry.path("widget", "active", &[("project", ".."), ("widget", "a")]),
            None
        );
    }

    #[test]
    fn enumerate_walks_entries_in_name_order() {
        let registry = registry_with(&[widget()]);
        let mut store = MemoryStore::new();
        for path in [
            "projects/p/widgets/foo.md",
            "projects/p/widgets/foo-bar.md",
            "projects/p/widgets/x.md.md",
            "projects/p/widgets/notes.txt",
            "projects/p/widgets/sub/deep.md",
            "projects/q/widgets/a.md",
            "projects/p/archive/widgets/z.md",
        ] {
            put(&mut store, path, "---\n---\n");
        }
        let p = [("project", "p")];
        // Whole entry names order the results: `foo-bar.md` < `foo.md`.
        assert_eq!(
            ids(&registry
                .enumerate(&store, "widget", Some("active"), &p)
                .unwrap()),
            ["foo-bar", "foo", "x.md"]
        );
        assert_eq!(
            ids(&registry.enumerate(&store, "widget", None, &p).unwrap()),
            ["foo-bar", "foo", "x.md", "z"]
        );
        let all = registry.enumerate(&store, "widget", None, &[]).unwrap();
        let labelled: Vec<(String, String)> = all
            .iter()
            .map(|f| (f.at.var("project").unwrap().to_string(), f.at.label()))
            .collect();
        assert_eq!(
            labelled,
            [
                ("p".to_string(), "widget/foo-bar".to_string()),
                ("p".to_string(), "widget/foo".to_string()),
                ("p".to_string(), "widget/x.md".to_string()),
                ("q".to_string(), "widget/a".to_string()),
                ("p".to_string(), "widget/z".to_string()),
            ]
        );
        assert!(
            registry
                .enumerate(&store, "gadget", None, &p)
                .unwrap()
                .is_empty()
        );
        assert!(
            registry
                .enumerate(&store, "widget", Some("attic"), &p)
                .unwrap()
                .is_empty()
        );
        assert!(
            registry
                .enumerate(&store, "widget", None, &[("project", "none")])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_bound_value_holding_a_slash_is_one_segment() {
        let shelf_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/shelf.md",
        }];
        let item_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{item}.md",
        }];
        let registry = registry_with(&[
            spec("shelf", "{shelf}", shelf_layouts),
            spec("item", "{shelf}/{item}", item_layouts),
        ]);
        let mut store = MemoryStore::new();
        for path in [
            "projects/a/b/shelves/top/shelf.md",
            "projects/a/b/shelves/top/bolt.md",
        ] {
            put(&mut store, path, "---\n---\n");
        }
        let bound = [("project", "a/b"), ("shelf", "top")];
        let items = registry.enumerate(&store, "item", None, &bound).unwrap();
        assert_eq!(ids(&items), ["top/bolt"]);
        assert_eq!(items[0].at.var("project"), Some("a/b"));
        assert_eq!(
            ids(&registry
                .enumerate(&store, "shelf", None, &[("project", "a/b")])
                .unwrap()),
            ["top"]
        );
    }

    #[test]
    fn enumerate_keeps_only_what_classify_assigns_to_the_kind() {
        let shelf_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/shelf.md",
        }];
        let item_layouts = &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{item}.md",
        }];
        let registry = registry_with(&[
            spec("shelf", "{shelf}", shelf_layouts),
            spec("item", "{shelf}/{item}", item_layouts),
        ]);
        let mut store = MemoryStore::new();
        for path in [
            "projects/p/shelves/top/shelf.md",
            "projects/p/shelves/top/bolt.md",
            "projects/p/shelves/bare/nut.md",
        ] {
            put(&mut store, path, "---\n---\n");
        }
        let bound = [("project", "p"), ("shelf", "top")];
        assert_eq!(
            ids(&registry.enumerate(&store, "item", None, &bound).unwrap()),
            ["top/bolt"]
        );
        // A directory without the literal file holds no shelf.
        assert_eq!(
            ids(&registry
                .enumerate(&store, "shelf", None, &[("project", "p")])
                .unwrap()),
            ["top"]
        );
    }

    const SHELVED_LAYOUTS: &[Layout] = &[
        Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{widget}.md",
        },
        Layout {
            name: "archive",
            template: "projects/{project}/archive/shelves/{shelf}/{widget}.md",
        },
    ];

    /// A kind whose ID has two segments, `{shelf}/{widget}`.
    fn shelved_widget() -> KindSpec {
        spec("widget", "{shelf}/{widget}", SHELVED_LAYOUTS)
    }

    #[test]
    fn doc_ref_accepts_exactly_the_ids_the_template_binds() {
        let registry = registry_with(&[shelved_widget()]);
        assert_eq!(
            registry.doc_ref("widget", "top/bolt"),
            Some(DocRef::new("widget", "top/bolt"))
        );
        for id in ["", "top", "top/", "/bolt", "top/bolt/nut", "top//bolt"] {
            assert_eq!(registry.doc_ref("widget", id), None, "{id:?}");
        }
        assert_eq!(registry.doc_ref("gadget", "top/bolt"), None);
    }

    #[test]
    fn bind_id_and_id_bindings_round_trip() {
        let registry = registry_with(&[shelved_widget()]);
        let kind = registry.kind("widget").unwrap();
        let bindings = kind.bind_id("top/bolt").unwrap();
        assert_eq!(
            bindings,
            [("shelf", "top".to_string()), ("widget", "bolt".to_string())]
        );
        let doc = registry.doc_ref("widget", "top/bolt").unwrap();
        assert_eq!(registry.id_bindings(&doc), Some(bindings.clone()));
        let pairs: Vec<(&str, &str)> = bindings.iter().map(|(k, v)| (*k, v.as_str())).collect();
        assert_eq!(kind.id.render(&pairs).as_deref(), Some("top/bolt"));
        assert_eq!(registry.id_bindings(&DocRef::new("gadget", "a")), None);
        assert_eq!(registry.id_bindings(&DocRef::new("widget", "a")), None);
    }

    #[test]
    fn id_shape_writes_each_variable_in_angle_brackets() {
        let registry = registry_with(&[shelved_widget()]);
        let kind = registry.kind("widget").unwrap();
        assert_eq!(kind.id_template(), "{shelf}/{widget}");
        assert_eq!(kind.id_shape(), "<shelf>/<widget>");
        let decorated = registry_with(&[spec(
            "gadget",
            "g-{gadget}.x",
            &[Layout {
                name: "active",
                template: "projects/{project}/gadgets/{gadget}.md",
            }],
        )]);
        assert_eq!(decorated.kind("gadget").unwrap().id_shape(), "g-<gadget>.x");
    }

    #[test]
    fn doc_path_uses_the_first_declared_layout() {
        let registry = registry_with(&[shelved_widget()]);
        let doc = DocRef::new("widget", "top/bolt");
        assert_eq!(
            registry.doc_path(&doc, "p").unwrap().as_str(),
            "projects/p/shelves/top/bolt.md"
        );
        assert_eq!(registry.doc_path(&DocRef::new("widget", "top"), "p"), None);
        assert_eq!(registry.doc_path(&DocRef::new("gadget", "a"), "p"), None);
        assert_eq!(registry.doc_path(&doc, ".."), None);
    }

    #[test]
    fn reserve_refuses_src_a_registered_name_and_a_repeat() {
        let mut registry = registry_with(&[widget()]);
        assert_eq!(
            registry.reserve("src", "source"),
            Err(KindError::ReservedName("src".to_string()))
        );
        assert_eq!(
            registry.reserve("widget", "a widget"),
            Err(KindError::DuplicateKind("widget".to_string()))
        );
        registry.reserve("gadget", "a gadget").unwrap();
        assert_eq!(
            registry.reserve("gadget", "again"),
            Err(KindError::ReservedName("gadget".to_string()))
        );
        assert_eq!(registry.reserved("gadget"), Some("a gadget"));
        assert_eq!(registry.reserved("widget"), None);
        assert_eq!(registry.reserved("src"), None);
    }

    #[test]
    fn a_reserved_name_refuses_registration() {
        let mut registry = KindRegistry::new();
        registry.reserve("widget", "a widget").unwrap();
        assert_eq!(
            registry.register(widget()),
            Err(KindError::ReservedName("widget".to_string()))
        );
        assert!(registry.kind("widget").is_none());
    }

    #[test]
    fn a_located_document_refers_to_its_bound_doc_ref() {
        let registry = registry_with(&[shelved_widget()]);
        let bindings = [("project", "p"), ("shelf", "top"), ("widget", "bolt")];
        for layout in ["active", "archive"] {
            let path = registry.path("widget", layout, &bindings).unwrap();
            let at = registry.classify(path.as_str()).unwrap();
            assert_eq!(
                Some(at.doc_ref()),
                registry.doc_ref("widget", "top/bolt"),
                "{layout}"
            );
        }
    }

    fn numbered_widget() -> KindSpec {
        let mut spec = widget();
        spec.aliases = &[Alias {
            var: "widget",
            form: AliasForm::U32 { field: "n" },
        }];
        spec
    }

    const PREFIX: AliasForm = AliasForm::NumberedPrefix { prefix: "w-" };

    /// A widget with both alias forms on its one variable.
    fn prefixed_widget() -> KindSpec {
        let mut spec = widget();
        spec.aliases = &[
            Alias {
                var: "widget",
                form: AliasForm::U32 { field: "n" },
            },
            Alias {
                var: "widget",
                form: PREFIX,
            },
        ];
        spec
    }

    /// A kind whose more specific layout sits in the widget directory.
    fn gadget_among_widgets() -> KindSpec {
        spec(
            "gadget",
            "{gadget}",
            &[Layout {
                name: "active",
                template: "projects/{project}/widgets/gadget-{gadget}.md",
            }],
        )
    }

    #[test]
    fn a_form_matches_its_own_spellings_and_strips_the_prefix_once() {
        let number = AliasForm::U32 { field: "n" };
        assert!(number.matches("7"));
        assert!(!number.matches("w-1-foo"));
        assert_eq!(number.remainder("7"), None);
        assert!(PREFIX.matches("w-1-foo"));
        assert!(PREFIX.matches("w-12-a-b"));
        for value in ["w-1-", "w-x-foo", "w--foo", "w-1", "foo", "7", "x-1-foo"] {
            assert!(!PREFIX.matches(value), "{value}");
            assert_eq!(PREFIX.remainder(value), None, "{value}");
        }
        assert_eq!(PREFIX.remainder("w-1-foo"), Some("foo"));
        assert_eq!(PREFIX.remainder("w-1-w-2-foo"), Some("w-2-foo"));
    }

    #[test]
    fn alias_for_picks_the_form_a_value_is_spelled_in() {
        let registry = registry_with(&[prefixed_widget()]);
        let kind = registry.kind("widget").unwrap();
        let form = |value: &str| kind.alias_for("widget", value).map(|alias| alias.form);
        assert_eq!(form("7"), Some(AliasForm::U32 { field: "n" }));
        assert_eq!(form("w-1-foo"), Some(PREFIX));
        for value in ["w-1-", "w-x-foo", "w--foo", "foo"] {
            assert_eq!(form(value), None, "{value}");
        }
    }

    #[test]
    fn a_prefixed_value_stands_for_itself_then_its_remainder_then_itself() {
        let registry = registry_with(&[prefixed_widget(), gadget_among_widgets()]);
        let mut store = MemoryStore::new();
        put(&mut store, "projects/p/widgets/foo.md", "---\nn: 3\n---\n");
        put(
            &mut store,
            "projects/p/widgets/w-1-bar.md",
            "---\nn: 1\n---\n",
        );
        put(&mut store, "projects/p/widgets/bar.md", "---\nn: 2\n---\n");
        put(
            &mut store,
            "projects/p/widgets/w-4-baz.md",
            "---\nn: 4\n---\n",
        );
        put(&mut store, "projects/p/widgets/gadget-x.md", "---\n---\n");
        let bound = [("project", "p")];
        let resolve = |value: &str| {
            registry
                .resolve_alias(&store, "widget", "active", &bound, "widget", value)
                .unwrap()
        };
        // The remainder, whatever the stripped number.
        assert_eq!(resolve("w-1-foo").as_deref(), Some("foo"));
        assert_eq!(resolve("w-9-foo").as_deref(), Some("foo"));
        // An exact match wins over the remainder.
        assert_eq!(resolve("w-1-bar").as_deref(), Some("w-1-bar"));
        // Neither stored: a pass-through, never `None`.
        assert_eq!(resolve("w-5-nope").as_deref(), Some("w-5-nope"));
        // Another kind's file is never the answer.
        assert_eq!(resolve("w-1-gadget-x").as_deref(), Some("w-1-gadget-x"));
        // One way only: a value in no form is never extended with a prefix.
        assert_eq!(resolve("baz").as_deref(), Some("baz"));
        // The number alias still reads the field.
        assert_eq!(resolve("3").as_deref(), Some("foo"));
        // The archive layout holds none of them.
        assert_eq!(
            registry
                .resolve_alias(&store, "widget", "archive", &bound, "widget", "w-1-foo")
                .unwrap()
                .as_deref(),
            Some("w-1-foo")
        );
    }

    #[test]
    fn holds_is_classify_agreeing_on_kind_and_layout() {
        let registry = registry_with(&[widget(), gadget_among_widgets()]);
        let path = |p: &str| RelPath::new(p).unwrap();
        assert!(registry.holds("widget", "active", &path("projects/p/widgets/a.md")));
        assert!(!registry.holds("widget", "archive", &path("projects/p/widgets/a.md")));
        assert!(registry.holds(
            "widget",
            "archive",
            &path("projects/p/archive/widgets/a.md")
        ));
        assert!(!registry.holds("widget", "active", &path("projects/p/widgets/gadget-a.md")));
        assert!(registry.holds("gadget", "active", &path("projects/p/widgets/gadget-a.md")));
        assert!(!registry.holds("widget", "active", &path("elsewhere/a.md")));
    }

    #[test]
    fn an_alias_resolves_to_the_first_document_holding_it() {
        let registry = registry_with(&[numbered_widget()]);
        let mut store = MemoryStore::new();
        put(&mut store, "projects/p/widgets/b.md", "---\nn: 7\n---\n");
        put(&mut store, "projects/p/widgets/a.md", "---\nn: 7\n---\n");
        put(
            &mut store,
            "projects/p/widgets/c.md",
            "---\nother: 8\n---\n",
        );
        put(&mut store, "projects/p/widgets/d.md", "---\nn: nine\n---\n");
        let bound = [("project", "p")];
        let resolve = |value: &str| {
            registry
                .resolve_alias(&store, "widget", "active", &bound, "widget", value)
                .unwrap()
        };
        assert_eq!(resolve("7").as_deref(), Some("a"));
        assert_eq!(resolve("+7").as_deref(), Some("a"));
        assert_eq!(resolve("8"), None);
        assert_eq!(resolve("bolt").as_deref(), Some("bolt"));
        assert_eq!(resolve("4294967296").as_deref(), Some("4294967296"));
        // No alias on the variable, or no such kind: the value stands for
        // itself.
        assert_eq!(
            registry
                .resolve_alias(&store, "widget", "active", &bound, "project", "7")
                .unwrap()
                .as_deref(),
            Some("7")
        );
        assert_eq!(
            registry
                .resolve_alias(&store, "gadget", "active", &bound, "widget", "7")
                .unwrap()
                .as_deref(),
            Some("7")
        );
    }

    #[test]
    fn an_alias_lookup_checks_every_document() {
        fn refuse_bad(path: &RelPath, text: &str) -> std::result::Result<(), ViewError> {
            if text.contains("bad") {
                return Err(ViewError::new(Error::InvalidPath(
                    path.as_str().to_string(),
                )));
            }
            Ok(())
        }
        let mut spec = numbered_widget();
        spec.view_check = Some(refuse_bad);
        let registry = registry_with(&[spec]);
        let mut store = MemoryStore::new();
        put(&mut store, "projects/p/widgets/a.md", "---\nn: 1\n---\n");
        put(
            &mut store,
            "projects/p/widgets/b.md",
            "---\nn: 2\nbad: 1\n---\n",
        );
        let bound = [("project", "p")];
        // The match sorts first; the failing document after it still fails
        // the lookup.
        let result = registry.resolve_alias(&store, "widget", "active", &bound, "widget", "1");
        assert!(
            matches!(
                result,
                Err(Error::ViewRefused(ref refusal))
                    if matches!(
                        refusal.get_ref().downcast_ref::<Error>(),
                        Some(Error::InvalidPath(path)) if path == "projects/p/widgets/b.md"
                    )
            ),
            "{result:?}"
        );

        // A frontmatter that does not parse fails it too, naming the file.
        let registry = registry_with(&[numbered_widget()]);
        put(&mut store, "projects/p/widgets/b.md", "---\nn: [2\n---\n");
        let result = registry.resolve_alias(&store, "widget", "active", &bound, "widget", "1");
        let Err(Error::FrontmatterParse(problem)) = result else {
            panic!("expected a FrontmatterParse error, got {result:?}");
        };
        assert_eq!(problem.document(), Some("projects/p/widgets/b.md"));
    }
}
