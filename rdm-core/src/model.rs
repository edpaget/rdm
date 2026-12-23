/// Data model types for roadmaps, phases, and tasks.
use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use rdm_kernel::frontmatter::{Nested, NestedKeys, Same, struct_fields};

use crate::document::DeclaredKeys;
use crate::item_ref::ItemRef;

/// Error returned when a string cannot be parsed into one of the model enums.
///
/// Unlike a bare `String`, this implements [`std::error::Error`], so it
/// composes with `?` and `anyhow` without a `.map_err(|e| anyhow!(e))` wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    kind: &'static str,
    value: String,
    expected: std::borrow::Cow<'static, str>,
}

impl ParseError {
    /// Creates a parse error for `kind` (e.g. `"priority"`) from the rejected
    /// `value`, listing the `expected` accepted values.
    ///
    /// `expected` is usually a literal, but may be built at run time from a
    /// single source of truth (see [`AnchorState::KNOWN`]). Public so a
    /// parser outside `rdm-core` words its refusals exactly like core's.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::model::ParseError;
    ///
    /// let err = ParseError::new("colour", "teal", "red or blue");
    /// assert_eq!(err.to_string(), "invalid colour: 'teal' (expected red or blue)");
    /// ```
    #[must_use]
    pub fn new(
        kind: &'static str,
        value: &str,
        expected: impl Into<std::borrow::Cow<'static, str>>,
    ) -> Self {
        Self {
            kind,
            value: value.to_string(),
            expected: expected.into(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid {}: '{}' (expected {})",
            self.kind, self.value, self.expected
        )
    }
}

impl std::error::Error for ParseError {}

/// A note a status transition records alongside the status itself.
///
/// The one declaration of which status records which note: each status
/// type's `note()` maps its statuses here, and `rdm describe` projects that
/// mapping (as `value_flags`) so a client learns the flag from rdm instead
/// of hard-coding a status name.
///
/// # Examples
///
/// ```
/// use rdm_core::model::StatusNote;
///
/// assert_eq!(StatusNote::Reason.flag(), "reason");
/// assert_eq!(StatusNote::AppliedCommit.flag(), "applied-commit");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusNote {
    /// A free-form reason (why the item was parked or closed).
    Reason,
    /// The commit that applied a change (a review comment's fix).
    AppliedCommit,
}

impl StatusNote {
    /// The CLI long flag (without the leading `--`) that records this note.
    #[must_use]
    pub fn flag(self) -> &'static str {
        match self {
            StatusNote::Reason => "reason",
            StatusNote::AppliedCommit => "applied-commit",
        }
    }
}

/// Priority level for a task or roadmap.
///
/// Variants are ordered from lowest to highest: `Low < Medium < High < Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Priority {
    /// Low priority.
    Low,
    /// Medium priority.
    Medium,
    /// High priority.
    High,
    /// Critical priority.
    Critical,
}

/// Estimated difficulty of a roadmap phase.
///
/// Variants are ordered from lowest to highest:
/// `Trivial < Easy < Moderate < Hard`. Phase 3's estimator maps a difficulty
/// to a [`ModelTier`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Difficulty {
    /// Trivial work (e.g. a one-line change).
    Trivial,
    /// Easy work.
    Easy,
    /// Moderate work.
    Moderate,
    /// Hard work.
    Hard,
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Difficulty::Trivial => write!(f, "trivial"),
            Difficulty::Easy => write!(f, "easy"),
            Difficulty::Moderate => write!(f, "moderate"),
            Difficulty::Hard => write!(f, "hard"),
        }
    }
}

impl FromStr for Difficulty {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "trivial" => Ok(Difficulty::Trivial),
            "easy" => Ok(Difficulty::Easy),
            "moderate" => Ok(Difficulty::Moderate),
            "hard" => Ok(Difficulty::Hard),
            other => Err(ParseError::new(
                "difficulty",
                other,
                "trivial, easy, moderate, or hard",
            )),
        }
    }
}

impl Difficulty {
    /// Maps this difficulty to the model tier that should run the phase: the
    /// phase estimate's default tier.
    ///
    /// This is the single source of truth for the difficulty→tier default:
    /// `Trivial`/`Easy` → [`ModelTier::Small`], `Moderate` →
    /// [`ModelTier::Medium`], `Hard` → [`ModelTier::Large`]. It backs the
    /// auto-derive in
    /// the roadmaps extension's `set_phase_estimate`, which
    /// fills the model tier when a difficulty is set without an explicit model.
    #[must_use]
    pub fn model_tier(self) -> ModelTier {
        match self {
            Difficulty::Trivial | Difficulty::Easy => ModelTier::Small,
            Difficulty::Moderate => ModelTier::Medium,
            Difficulty::Hard => ModelTier::Large,
        }
    }
}

/// Model tier that should run a roadmap phase.
///
/// Variants are ordered from smallest to largest:
/// `Small < Medium < Large < Frontier`. It is the field vocabulary of a
/// phase's `model`; the models extension's policy resolves each tier, per
/// host, to a model id plus a reasoning [`Effort`]. `Frontier` is never
/// produced by a built-in default or by [`Difficulty::model_tier`]; it is
/// reached only when an operator writes it explicitly (a `--tier` hint, a
/// phase `model`, `[models.steps]`, or `review_floor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelTier {
    /// Small (cheapest, least capable) tier.
    Small,
    /// Medium tier.
    Medium,
    /// Large tier.
    Large,
    /// Frontier (most capable, most expensive) tier; opt-in only.
    Frontier,
}

impl fmt::Display for ModelTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelTier::Small => write!(f, "small"),
            ModelTier::Medium => write!(f, "medium"),
            ModelTier::Large => write!(f, "large"),
            ModelTier::Frontier => write!(f, "frontier"),
        }
    }
}

impl FromStr for ModelTier {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "small" => Ok(ModelTier::Small),
            "medium" => Ok(ModelTier::Medium),
            "large" => Ok(ModelTier::Large),
            "frontier" => Ok(ModelTier::Frontier),
            other => Err(ParseError::new(
                "model tier",
                other,
                "small, medium, large, or frontier",
            )),
        }
    }
}

/// Reasoning effort a model runs at.
///
/// The union of the effort levels both supported hosts' CLIs accept
/// (`claude --effort`, `codex -c model_reasoning_effort`), and the field
/// vocabulary of a run round's `effort`. Not every host accepts every level;
/// which host accepts which is the models extension's policy.
/// Variants are ordered from least to most effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// Low effort.
    Low,
    /// Medium effort.
    Medium,
    /// High effort.
    High,
    /// Extra-high effort.
    Xhigh,
    /// Maximum effort.
    Max,
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Effort::Low => write!(f, "low"),
            Effort::Medium => write!(f, "medium"),
            Effort::High => write!(f, "high"),
            Effort::Xhigh => write!(f, "xhigh"),
            Effort::Max => write!(f, "max"),
        }
    }
}

impl FromStr for Effort {
    type Err = ParseError;

    /// Parses a lowercase reasoning-effort name.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] if `s` is not one of `low`, `medium`, `high`,
    /// `xhigh`, or `max`.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "low" => Ok(Effort::Low),
            "medium" => Ok(Effort::Medium),
            "high" => Ok(Effort::High),
            "xhigh" => Ok(Effort::Xhigh),
            "max" => Ok(Effort::Max),
            other => Err(ParseError::new(
                "reasoning effort",
                other,
                "low, medium, high, xhigh, or max",
            )),
        }
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Priority::Low => write!(f, "low"),
            Priority::Medium => write!(f, "medium"),
            Priority::High => write!(f, "high"),
            Priority::Critical => write!(f, "critical"),
        }
    }
}

impl FromStr for Priority {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "low" => Ok(Priority::Low),
            "medium" => Ok(Priority::Medium),
            "high" => Ok(Priority::High),
            "critical" => Ok(Priority::Critical),
            other => Err(ParseError::new(
                "priority",
                other,
                "low, medium, high, or critical",
            )),
        }
    }
}

/// Frontmatter for a project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Project slug identifier (used in directory names and references).
    pub name: String,
    /// Human-readable title.
    pub title: String,
    /// A code repository this project's `rdm:src/` links resolve against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

impl DeclaredKeys for Project {
    fn declared_keys() -> &'static [&'static str] {
        struct_fields::<Self>()
    }

    fn nested() -> &'static [Nested] {
        &[Nested {
            key: "source",
            keys: NestedKeys::Struct(struct_fields::<Source>),
            same: Same::Keys(&["repo"]),
            nested: &[],
        }]
    }
}

/// A code repository a project's `rdm:src/` links resolve against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// Repository location (e.g. a clone URL or filesystem path).
    pub repo: String,
    /// Branch `rdm:src/` links resolve against when no `@<rev>` is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
}

/// An operator's recorded bypass of the `reviewed` transition gate.
///
/// Stamped on a phase or task by `--override-gate "<reason>"`, which waives
/// the gate's *record* preconditions — an approved implementation plan and an
/// approving `change/` review — but never its worktree-cleanliness
/// precondition. It exists so a bypass is an audited act rather than an
/// invisible one: the reason, who did it, and when are all part of the item.
///
/// It is cleared whenever the item leaves `reviewed` (see
/// [`GateOverrideUpdate`](crate::ops::update::GateOverrideUpdate)), so a stale
/// override can never authorize a later `reviewed` write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateOverride {
    /// Why the gate was bypassed, verbatim as the operator typed it.
    pub reason: String,
    /// Who bypassed it, resolved the same way a review's author is.
    pub actor: String,
    /// The date the bypass was recorded.
    #[serde(deserialize_with = "calendar_date::deserialize")]
    pub at: Date,
}

/// Serde shim reading a frontmatter calendar date.
///
/// rdm writes dates as `YYYY-MM-DD`, but the files are hand-editable, so a
/// part may lack its leading zeros or have spaces around it (`2026-3-4`).
/// Anything else is refused, a date with a time included: reading only its
/// date would drop the time on the next write. Serialization is
/// [`jiff::civil::Date`]'s own.
pub mod calendar_date {
    use jiff::civil::Date;
    use serde::{Deserialize, Deserializer};

    /// Reads `raw` as year, month and day, separated by `-`.
    fn parse(raw: &str) -> Option<Date> {
        fn number(part: &str, max_digits: usize) -> Option<i16> {
            let part = part.trim();
            let digits = (1..=max_digits).contains(&part.len())
                && part.bytes().all(|byte| byte.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        }

        let mut parts = raw.split('-');
        let year = number(parts.next()?, 4)?;
        let month = i8::try_from(number(parts.next()?, 2)?).ok()?;
        let day = i8::try_from(number(parts.next()?, 2)?).ok()?;
        if parts.next().is_some() {
            return None;
        }
        Date::new(year, month, day).ok()
    }

    fn parse_or_refuse<E: serde::de::Error>(raw: &str) -> Result<Date, E> {
        parse(raw).ok_or_else(|| {
            E::custom(format!(
                "invalid date '{raw}': expected a calendar date written YYYY-MM-DD"
            ))
        })
    }

    /// Deserializes a calendar date.
    ///
    /// # Errors
    ///
    /// The deserializer's, or a custom one naming the value and the expected
    /// form when it is not a calendar date.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_or_refuse(&raw)
    }

    /// The `Option` flavor, for a date a document may not have.
    pub mod option {
        use jiff::civil::Date;
        use serde::{Deserialize, Deserializer};

        /// Deserializes an optional calendar date.
        ///
        /// # Errors
        ///
        /// Those of [`calendar_date::deserialize`](super::deserialize).
        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<Date>, D::Error> {
            let raw: Option<String> = Option::deserialize(deserializer)?;
            raw.map(|raw| super::parse_or_refuse(&raw)).transpose()
        }
    }
}

impl GateOverride {
    /// How a task or phase declares its `gate_override` value: another
    /// override is another mapping, so it takes over none of the unknown
    /// keys the one before it held.
    pub const NESTED: Nested = Nested {
        key: "gate_override",
        keys: NestedKeys::Struct(struct_fields::<GateOverride>),
        same: Same::Keys(&["reason", "actor", "at"]),
        nested: &[],
    };
}

/// Serde shim serializing an [`ItemRef`] as the canonical `rdm:`-prefixed
/// URI string (`rdm:phase/auth/phase-1-design`) rather than as a tagged
/// mapping.
///
/// Deserialization reads the item-reference grammar itself
/// ([`ItemRef::from_uri`]), with no registry: frontmatter is read without
/// the registry a host assembles. A plan's `implements`/`supersedes` and a
/// review's `implements` and comment `document` share it. A bare
/// `phase/auth/phase-1-design` (no `rdm:` prefix) is also accepted, for
/// hand-edited files; serialization always emits the `rdm:` form.
pub mod item_ref_uri {
    use crate::item_ref::ItemRef;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Parses either the canonical `rdm:<kind>/…` form or a bare
    /// `<kind>/…` item reference.
    ///
    /// # Errors
    ///
    /// `E::custom` naming what `raw` is instead: a source-code or review
    /// reference, a malformed item reference, or what the link grammar
    /// refuses in it.
    pub fn parse_ref<E: serde::de::Error>(raw: &str) -> Result<ItemRef, E> {
        use crate::vocabulary::{PHASE, PLAN, REVIEW, ROADMAP, TASK};
        use rdm_kernel::link::LinkParseError;

        let uri = if raw.starts_with("rdm:") {
            raw.to_string()
        } else {
            format!("rdm:{raw}")
        };
        if let Some(item) = ItemRef::from_uri(&uri) {
            return Ok(item);
        }
        let refused = |what: &str| {
            E::custom(format!(
                "'{raw}' is a {what} reference; expected an item reference like rdm:phase/<roadmap>/<stem>, rdm:task/<slug>, or rdm:plan/<slug>"
            ))
        };
        let rest = &uri["rdm:".len()..];
        let kind = rest.split_once('/').map_or(rest, |(kind, _)| kind);
        let shape = match kind {
            ROADMAP => "<roadmap>",
            PHASE => "<roadmap>/<stem>",
            TASK => "<task>",
            PLAN => "<plan>",
            REVIEW => return Err(refused(REVIEW)),
            _ => {
                // A source link, a reserved name or a kind no item names:
                // what the link grammar says of it, over the base registry
                // (no kind) and naming the kinds the grammar spells.
                return Err(
                    match rdm_kernel::link::parse_in(crate::vocabulary::base_registry(), &uri) {
                        Ok(_) => refused("source-code"),
                        Err(LinkParseError::UnknownKind { uri, kind, .. }) => {
                            E::custom(LinkParseError::UnknownKind {
                                uri,
                                kind,
                                known: [ROADMAP, PHASE, TASK, PLAN, REVIEW]
                                    .map(str::to_string)
                                    .to_vec(),
                            })
                        }
                        Err(e) => E::custom(e),
                    },
                );
            }
        };
        Err(E::custom(LinkParseError::InvalidDocRef {
            uri: uri.clone(),
            kind: kind.to_string(),
            expected: format!("{kind}/{shape}"),
        }))
    }

    /// Serializes a reference as `rdm:<kind>/…`.
    ///
    /// # Errors
    ///
    /// The serializer's.
    pub fn serialize<S: Serializer>(value: &ItemRef, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("rdm:{}", value.label()))
    }

    /// Deserializes a reference from either accepted string form.
    ///
    /// # Errors
    ///
    /// The deserializer's, or [`parse_ref`]'s.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ItemRef, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_ref(&raw)
    }

    /// The `Option` flavor, for the optional `supersedes` field.
    pub mod option {
        use crate::item_ref::ItemRef;
        use serde::{Deserialize, Deserializer, Serializer};

        /// Serializes `Some(ref)` as `rdm:<kind>/…`; `None` is skipped by
        /// the field's `skip_serializing_if`.
        ///
        /// # Errors
        ///
        /// The serializer's.
        pub fn serialize<S: Serializer>(
            value: &Option<ItemRef>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            match value {
                Some(v) => serializer.serialize_str(&format!("rdm:{}", v.label())),
                None => serializer.serialize_none(),
            }
        }

        /// Deserializes an optional reference from either accepted string form.
        ///
        /// # Errors
        ///
        /// The deserializer's, or [`parse_ref`](super::parse_ref)'s.
        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<ItemRef>, D::Error> {
            let raw: Option<String> = Option::deserialize(deserializer)?;
            match raw {
                Some(raw) => super::parse_ref(&raw).map(Some),
                None => Ok(None),
            }
        }
    }
}

/// What a review targets: a plan item, or a change in the project's source
/// repository.
///
/// Stored as a tagged mapping keyed on `kind` (`roadmap` | `phase` | `task`
/// | `plan` | `change`). Target existence is deliberately **not** validated
/// at parse time — a review whose target has been renamed or deleted (a
/// dangling target) still loads, so renames never corrupt the review store.
/// Existence is checked when a review is *created*, by the operations
/// layer.
///
/// A plan item is held as the typed [`ItemRef`]; [`ReviewTarget::doc_ref`]
/// gives the generic [`DocRef`](rdm_kernel::kind::DocRef) for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "TargetRepr", into = "TargetRepr")]
pub enum ReviewTarget {
    /// A roadmap, phase, task or implementation plan.
    Item(ItemRef),
    /// A set of commits in the project's **source** repository — the code
    /// change itself, rather than any plan-repo document.
    ///
    /// Persisted `head` and `base` are full, lowercase 40-character commit
    /// identities. Raw serde and `FromStr` remain structural and may contain
    /// unresolved input; they do not confer trusted persisted identity.
    /// Creation resolves user revisions through the source adapter, and
    /// core loading/writing validates identity syntax without source access.
    /// `base` is the other end of the
    /// reviewed range — normally the merge-base with the project's default
    /// branch — and is recorded as provenance only: it is **not** part of
    /// the target's identity (see [`ReviewTarget::same_item`]) and does not
    /// appear in the `change/<head>` reference grammar.
    Change {
        /// Full 40-character commit SHA of the reviewed tip.
        head: String,
        /// The base the change is diffed against, when known.
        base: Option<String>,
    },
}

/// The project guidance a review was judged by: which documents its reviewers
/// were handed, and the one source revision they were read at.
///
/// Recorded when a review is started and never changed, so that a review
/// following it can be judged by the same text.
///
/// # Examples
///
/// ```
/// use rdm_core::model::ReviewGuidance;
///
/// let guidance: ReviewGuidance = serde_json::from_value(serde_json::json!({
///     "revision": "1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e",
///     "documents": ["docs/guidance/testing.md"]
/// }))
/// .unwrap();
/// assert_eq!(guidance.documents, ["docs/guidance/testing.md"]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewGuidance {
    /// Full SHA of the source-repository commit the documents were read at.
    pub revision: String,
    /// The paths, in the source repository, of the documents selected for the
    /// review's reviewers. Empty when no document applied.
    pub documents: Vec<String>,
}

/// [`ReviewTarget`] as it is stored: one flat tagged mapping per kind.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum TargetRepr {
    Roadmap {
        roadmap: String,
    },
    Phase {
        roadmap: String,
        stem: String,
    },
    Task {
        slug: String,
    },
    Plan {
        slug: String,
    },
    Change {
        head: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
}

impl ReviewTarget {
    /// The keys a stored target holds, by its `kind`.
    pub const KEYS: NestedKeys = NestedKeys::Tagged {
        tag: "kind",
        variants: &[
            ("roadmap", &["roadmap"]),
            ("phase", &["roadmap", "stem"]),
            ("task", &["slug"]),
            ("plan", &["slug"]),
            ("change", &["head", "base"]),
        ],
    };
}

impl From<TargetRepr> for ReviewTarget {
    fn from(repr: TargetRepr) -> Self {
        match repr {
            TargetRepr::Roadmap { roadmap } => ItemRef::Roadmap { roadmap }.into(),
            TargetRepr::Phase { roadmap, stem } => ItemRef::Phase { roadmap, stem }.into(),
            TargetRepr::Task { slug } => ItemRef::Task { slug }.into(),
            TargetRepr::Plan { slug } => ItemRef::Plan { slug }.into(),
            TargetRepr::Change { head, base } => ReviewTarget::Change { head, base },
        }
    }
}

impl From<ReviewTarget> for TargetRepr {
    fn from(target: ReviewTarget) -> Self {
        match target {
            ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => TargetRepr::Roadmap { roadmap },
            ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
                TargetRepr::Phase { roadmap, stem }
            }
            ReviewTarget::Item(ItemRef::Task { slug }) => TargetRepr::Task { slug },
            ReviewTarget::Item(ItemRef::Plan { slug }) => TargetRepr::Plan { slug },
            ReviewTarget::Change { head, base } => TargetRepr::Change { head, base },
        }
    }
}

impl From<ItemRef> for ReviewTarget {
    fn from(item: ItemRef) -> Self {
        ReviewTarget::Item(item)
    }
}

/// Returns `true` when `s` is exactly 40 lowercase ASCII hexadecimal
/// characters — the shape of a fully-resolved git commit SHA as rdm
/// persists it.
///
/// This is a pure shape check with no repository access: it does not prove
/// the SHA names an existing commit, only that it has the right form to be
/// one.
#[must_use]
pub fn is_full_commit_sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether two commit revisions name the same commit as far as core can
/// tell without a repository: compared case-insensitively, they match when
/// the shorter is a prefix of the longer.
///
/// Both sides are at least 7 hex characters by construction (the
/// `rdm:src@<sha>` grammar, or a stored full SHA). An ambiguous abbreviation
/// therefore matches every commit sharing that prefix; only the full SHA is
/// unambiguous.
#[must_use]
pub fn revs_match(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.get(..short.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(short))
}

impl ReviewTarget {
    /// Validates the syntax of resolved identities before persistence or source use.
    ///
    /// Change head and each present base must be exactly 40 lowercase ASCII
    /// hexadecimal characters. Missing base and non-change targets are accepted.
    /// This does not prove object existence or commit type; source adapters
    /// verify those when queried. Raw deserialization and reference parsing
    /// deliberately do not perform this validation.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::InvalidStoredChangeRevision`] naming "head" or "base".
    pub fn validate_stored_identity(&self) -> crate::error::Result<()> {
        if let Self::Change { head, base } = self {
            Self::validate_change_identity(head, base.as_deref())?;
        }
        Ok(())
    }

    /// Validates resolved change identity syntax without repository access.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::InvalidStoredChangeRevision`] if head or a present
    /// base is not exactly 40 lowercase ASCII hexadecimal characters.
    pub fn validate_change_identity(head: &str, base: Option<&str>) -> crate::error::Result<()> {
        for (field, value) in std::iter::once(("head", head)).chain(base.map(|b| ("base", b))) {
            if !is_full_commit_sha(value) {
                return Err(crate::error::Error::InvalidStoredChangeRevision {
                    field,
                    value: value.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Renders the target in the CLI's `<kind>/<id>` reference syntax:
    /// `roadmap/<slug>`, `phase/<roadmap-slug>/<stem>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<head>`.
    ///
    /// The `change` form is deliberately head-only: `base` is provenance,
    /// not identity, so it is never rendered even when `self` carries one.
    ///
    /// This is the same syntax `rdm review start --on` and `rdm review list
    /// --on` accept, so labels round-trip as command arguments.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            ReviewTarget::Item(item) => item.label(),
            // Deliberately head-only: `base` is provenance, not identity.
            ReviewTarget::Change { head, .. } => format!("change/{head}"),
        }
    }

    /// Renders a roadmap, phase, or task target in the item-reference
    /// grammar: a bare `<roadmap>`, `<roadmap>/<stem>`, or `task/<slug>`.
    ///
    /// This is the grammar `rdm worktree` accepts and the `ref` field of
    /// item JSON, as distinct from [`Self::label`]'s
    /// kind-prefixed review grammar. Plans and changes are not items and
    /// return `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    /// use rdm_core::model::ReviewTarget;
    ///
    /// let phase = ReviewTarget::Item(ItemRef::Phase {
    ///     roadmap: "alpha".into(),
    ///     stem: "phase-1-setup".into(),
    /// });
    /// assert_eq!(phase.item_ref().as_deref(), Some("alpha/phase-1-setup"));
    /// assert_eq!(phase.label(), "phase/alpha/phase-1-setup");
    /// ```
    #[must_use]
    pub fn item_ref(&self) -> Option<String> {
        match self {
            ReviewTarget::Item(item) => item.item_ref(),
            ReviewTarget::Change { .. } => None,
        }
    }

    /// Whether `self` and `other` name the same reviewable item.
    ///
    /// Structural equality for every kind except
    /// [`ReviewTarget::Change`], where only `head` is compared: a target
    /// parsed from the `change/<head>` reference grammar carries no `base`,
    /// while the stored target normally does, so derived [`PartialEq`]
    /// would make `rdm review list --on change/<sha>` match nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::model::ReviewTarget;
    ///
    /// let stored = ReviewTarget::Change {
    ///     head: "a".repeat(40),
    ///     base: Some("b".repeat(40)),
    /// };
    /// let typed: ReviewTarget = format!("change/{}", "a".repeat(40)).parse().unwrap();
    /// assert!(stored.same_item(&typed));
    /// assert_ne!(stored, typed);
    /// ```
    #[must_use]
    pub fn same_item(&self, other: &ReviewTarget) -> bool {
        match (self, other) {
            (ReviewTarget::Change { head: a, .. }, ReviewTarget::Change { head: b, .. }) => a == b,
            (a, b) => a == b,
        }
    }

    /// Returns the target's kind discriminant, for kind-only filtering (see
    /// `rdm_ext_reviews::ops::ReviewFilter`).
    #[must_use]
    pub fn kind(&self) -> ReviewTargetKind {
        match self {
            ReviewTarget::Item(item) => item.kind(),
            ReviewTarget::Change { .. } => ReviewTargetKind::Change,
        }
    }

    /// The plan item the target names, or `None` for a change.
    #[must_use]
    pub fn item(&self) -> Option<&ItemRef> {
        match self {
            ReviewTarget::Item(item) => Some(item),
            ReviewTarget::Change { .. } => None,
        }
    }

    /// The generic reference to the plan item the target names, or `None`
    /// for a change.
    #[must_use]
    pub fn doc_ref(&self) -> Option<rdm_kernel::kind::DocRef> {
        self.item().map(ItemRef::doc_ref)
    }

    /// The plan item the target names, for a caller that needs a plan-repo
    /// document.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::ChangeTargetHasNoDocument`] for a
    /// change: it names source-repository commits, not a document in the
    /// plan repo.
    pub fn document(&self) -> crate::error::Result<&ItemRef> {
        self.item()
            .ok_or_else(|| crate::error::Error::ChangeTargetHasNoDocument(self.label()))
    }
}

impl FromStr for ReviewTarget {
    type Err = ParseError;

    /// Parses the shared item-reference syntax: `roadmap/<slug>`,
    /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<sha>`.
    ///
    /// This is purely syntactic — it does not touch the store, so a
    /// numeric phase identifier (`phase/x/2`) is kept verbatim in `stem`,
    /// unresolved against any real phase. Resolving that against store
    /// content (via the roadmaps extension's `resolve_phase_stem`,
    /// `rdm_ext_roadmaps::io`) is the caller's job.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] when `s` matches none of the accepted forms.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let invalid = || {
            ParseError::new(
                "item reference",
                s,
                "roadmap/<slug>, phase/<roadmap-slug>/<stem-or-number>, task/<slug>, plan/<slug>, or change/<sha>",
            )
        };
        let (kind, rest) = s.split_once('/').ok_or_else(invalid)?;
        if kind == crate::vocabulary::CHANGE {
            // Purely syntactic, like a numeric phase stem: `<rev>` is kept
            // verbatim and the resulting target carries no `base`. The CLI
            // rev-parses the revision against the source repo and fills the
            // merge-base in before anything is stored.
            if rest.is_empty() || rest.contains('/') {
                return Err(invalid());
            }
            return Ok(ReviewTarget::Change {
                head: rest.to_string(),
                base: None,
            });
        }
        ItemRef::from_doc_ref(&rdm_kernel::kind::DocRef::new(kind, rest))
            .map(ReviewTarget::Item)
            .ok_or_else(invalid)
    }
}

impl fmt::Display for ReviewTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// The kind discriminant of a [`ReviewTarget`], without its identifying
/// fields — what a caller filters on when it cares about "reviews of tasks"
/// rather than one specific task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewTargetKind {
    /// A whole roadmap.
    Roadmap,
    /// A single phase within a roadmap.
    Phase,
    /// A standalone task.
    Task,
    /// An implementation plan.
    Plan,
    /// A set of commits in the project's source repository.
    Change,
}

impl fmt::Display for ReviewTargetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewTargetKind::Roadmap => write!(f, "roadmap"),
            ReviewTargetKind::Phase => write!(f, "phase"),
            ReviewTargetKind::Task => write!(f, "task"),
            ReviewTargetKind::Plan => write!(f, "plan"),
            ReviewTargetKind::Change => write!(f, "change"),
        }
    }
}

impl FromStr for ReviewTargetKind {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "roadmap" => Ok(ReviewTargetKind::Roadmap),
            "phase" => Ok(ReviewTargetKind::Phase),
            "task" => Ok(ReviewTargetKind::Task),
            "plan" => Ok(ReviewTargetKind::Plan),
            "change" => Ok(ReviewTargetKind::Change),
            other => Err(ParseError::new(
                "review target kind",
                other,
                "roadmap, phase, task, plan, or change",
            )),
        }
    }
}

/// Why a review comment carries no anchor (`rdm_ext_reviews::model::Anchor`)
/// — or that it deliberately never asked for one.
///
/// This is the single source of truth for the anchor-state vocabulary: the
/// review file's `anchor_state` key, `rdm review comment --anchor-state`, the
/// REST add-comment endpoint and the persist ladder in
/// `.claude/workflows/lib/review.mjs` all speak exactly these strings.
///
/// [`Self::WholeDocument`] is the one non-degraded value — a comment written
/// without a quote on purpose. Every other known value is a reason an
/// anchor that *was* wanted could not be kept: the run-time refusals core
/// reports when it derives an anchor (see
/// `rdm_ext_reviews::ops::anchor_refusal_reason`) plus the build-time drops a
/// writer decides before asking (`path-missing`, `outside-hunk`,
/// `start-fallback`).
///
/// Serialized as a flat kebab-case string. A value written by a newer rdm
/// loads as [`Self::Unknown`] and re-serializes verbatim, as an
/// unrecognised anchor (`rdm_ext_reviews::model::Anchor::Unknown`) keeps its
/// mapping, so an older binary never corrupts a newer review.
/// [`FromStr`] deliberately rejects anything outside [`Self::KNOWN`], so
/// [`Self::Unknown`] is reachable only by deserialization.
///
/// The absence of a stored state is **not** a variant: on an anchorless
/// comment it means "not recorded" (every review written before the field
/// existed), and it is never read as [`Self::WholeDocument`].
///
/// # Examples
///
/// ```
/// use rdm_core::model::AnchorState;
///
/// let state: AnchorState = "outside-hunk".parse().unwrap();
/// assert_eq!(state, AnchorState::OutsideHunk);
/// assert!(state.is_degradation());
/// assert!(!AnchorState::WholeDocument.is_degradation());
/// assert!("not-recorded".parse::<AnchorState>().is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AnchorState {
    /// Written without a quote on purpose: the comment is about the whole
    /// document (or, with an intended path, the whole file).
    WholeDocument,
    /// The quote was not found in the document or file.
    QuoteNotFound,
    /// The quote occurs more than once and no occurrence was chosen.
    Ambiguous,
    /// The requested occurrence exceeds the number of matches.
    OccurrenceOutOfRange,
    /// The quote lies outside every hunk the reviewed change touches (or the
    /// writer had no hunk to anchor into).
    OutsideHunk,
    /// The path does not exist at the reviewed head, is not repo-relative, or
    /// the writer had no usable path at all.
    PathMissing,
    /// The path names a directory or a submodule, not a file.
    PathNotAFile,
    /// The path contains a character the `rdm:src/` permalink grammar
    /// reserves (`@` or `#`).
    PathNotLinkable,
    /// The source repository does not contain the reviewed head.
    HeadNotInSource,
    /// The writer fell back to the start of the finding's span.
    StartFallback,
    /// The requested line range runs past the end of the document at the
    /// review's `created_commit`.
    LineOutOfRange,
    /// A value this build does not recognize, preserved verbatim.
    Unknown(String),
}

impl AnchorState {
    /// Every value this build recognizes, in documentation order.
    ///
    /// [`FromStr`]'s error lists exactly these, so the accepted-values text
    /// can never drift from the enum.
    pub const KNOWN: &'static [AnchorState] = &[
        AnchorState::WholeDocument,
        AnchorState::QuoteNotFound,
        AnchorState::Ambiguous,
        AnchorState::OccurrenceOutOfRange,
        AnchorState::OutsideHunk,
        AnchorState::PathMissing,
        AnchorState::PathNotAFile,
        AnchorState::PathNotLinkable,
        AnchorState::HeadNotInSource,
        AnchorState::StartFallback,
        AnchorState::LineOutOfRange,
    ];

    /// The serialized form: kebab-case for a known value, verbatim for
    /// [`Self::Unknown`].
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            AnchorState::WholeDocument => "whole-document",
            AnchorState::QuoteNotFound => "quote-not-found",
            AnchorState::Ambiguous => "ambiguous",
            AnchorState::OccurrenceOutOfRange => "occurrence-out-of-range",
            AnchorState::OutsideHunk => "outside-hunk",
            AnchorState::PathMissing => "path-missing",
            AnchorState::PathNotAFile => "path-not-a-file",
            AnchorState::PathNotLinkable => "path-not-linkable",
            AnchorState::HeadNotInSource => "head-not-in-source",
            AnchorState::StartFallback => "start-fallback",
            AnchorState::LineOutOfRange => "line-out-of-range",
            AnchorState::Unknown(raw) => raw,
        }
    }

    /// Whether this state records a lost anchor — every value except
    /// [`Self::WholeDocument`], including an [`Self::Unknown`] one.
    #[must_use]
    pub fn is_degradation(&self) -> bool {
        !matches!(self, AnchorState::WholeDocument)
    }

    /// The known variant spelled `s`, if any.
    fn known(s: &str) -> Option<AnchorState> {
        Self::KNOWN.iter().find(|k| k.as_str() == s).cloned()
    }
}

impl fmt::Display for AnchorState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AnchorState {
    type Err = ParseError;

    /// Parses a known anchor state.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] listing every [`AnchorState::KNOWN`] value when
    /// `s` is not one of them — including the reserved `not-recorded`
    /// reading of an absent state.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::known(s).ok_or_else(|| {
            let names: Vec<&str> = Self::KNOWN.iter().map(AnchorState::as_str).collect();
            let expected = match names.split_last() {
                Some((last, rest)) if !rest.is_empty() => {
                    format!("{}, or {last}", rest.join(", "))
                }
                _ => names.join(", "),
            };
            ParseError::new("anchor state", s, expected)
        })
    }
}

impl Serialize for AnchorState {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AnchorState {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::known(&raw).unwrap_or(AnchorState::Unknown(raw)))
    }
}

/// Parses a review target reference into a [`ReviewTarget`]: the shared
/// item-reference grammar `rdm review`, `rdm link`, `rdm backlinks` and
/// plans' `implements`/`supersedes` all read.
///
/// Accepted forms:
///
/// - `roadmap/<slug>`
/// - `phase/<roadmap-slug>/<stem-or-number>` — the phase may be named by its
///   file stem or its number, resolved through the phase kind's aliases in
///   `kinds` (via
///   [`resolve_phase_stem_in`](crate::item_ref::resolve_phase_stem_in))
/// - `task/<slug>`
/// - `plan/<slug>`
/// - `change/<head-sha>`
///
/// Existence of the target itself is *not* checked here — that stays with
/// the operation that uses it (`rdm_ext_reviews::ops::create_review`, say)
/// — but resolving a phase *number* requires listing the roadmap's phases,
/// so an unknown roadmap or number surfaces from that lookup.
///
/// # Errors
///
/// Returns [`Error::InvalidReviewTargetRef`](crate::error::Error::InvalidReviewTargetRef)
/// when `reference` matches none of the accepted forms; for a phase number,
/// the error its kind in `kinds` names a missing roadmap or phase with
/// ([`crate::kind_links::missing`]), or whatever
/// [`resolve_phase_stem_in`](crate::item_ref::resolve_phase_stem_in)
/// returns.
pub fn parse_review_target_ref(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &impl rdm_kernel::store::Store,
    project: &str,
    reference: &str,
) -> crate::error::Result<ReviewTarget> {
    let target: ReviewTarget = reference
        .parse()
        .map_err(|_| crate::error::Error::InvalidReviewTargetRef(reference.to_string()))?;
    match target {
        ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
            match crate::item_ref::resolve_phase_stem_in(kinds, store, project, &roadmap, &stem)? {
                Ok(stem) => Ok(ReviewTarget::Item(ItemRef::Phase { roadmap, stem })),
                Err(missing) => Err(crate::kind_links::missing(kinds, &missing)),
            }
        }
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn change_target_round_trips_through_yaml() {
        let target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        let yaml = rdm_kernel::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: change"), "{yaml}");
        assert!(
            yaml.contains(&format!("head: {}", "a".repeat(40))),
            "{yaml}"
        );
        let parsed: ReviewTarget = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
        assert_eq!(parsed, target);

        // A base-less target simply omits the key.
        let bare = ReviewTarget::Change {
            head: "c".repeat(40),
            base: None,
        };
        let yaml = rdm_kernel::frontmatter::to_string(&bare).unwrap();
        assert!(!yaml.contains("base"), "{yaml}");
        assert_eq!(
            rdm_kernel::frontmatter::from_frontmatter::<ReviewTarget>(&yaml).unwrap(),
            bare
        );
    }

    #[test]
    fn change_target_label_and_from_str_round_trip_on_the_head() {
        let target: ReviewTarget = "change/abc123".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Change {
                head: "abc123".to_string(),
                base: None,
            }
        );
        assert_eq!(target.label(), "change/abc123");
        assert_eq!(target.kind(), ReviewTargetKind::Change);
        assert_eq!(target.to_string().parse::<ReviewTarget>().unwrap(), target);
    }

    #[test]
    fn change_target_label_omits_the_base() {
        let target = ReviewTarget::Change {
            head: "abc123".to_string(),
            base: Some("def456".to_string()),
        };
        assert_eq!(target.label(), "change/abc123");
    }

    #[test]
    fn change_from_str_rejects_an_empty_or_nested_rev() {
        for bad in ["change/", "change/a/b"] {
            assert!(
                bad.parse::<ReviewTarget>().is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn same_item_compares_change_targets_on_head_only() {
        let stored = ReviewTarget::Change {
            head: "abc".to_string(),
            base: Some("def".to_string()),
        };
        let typed = ReviewTarget::Change {
            head: "abc".to_string(),
            base: None,
        };
        // Derived equality would say no — which is exactly the trap.
        assert_ne!(stored, typed);
        assert!(stored.same_item(&typed));
        assert!(typed.same_item(&stored));

        let other = ReviewTarget::Change {
            head: "zzz".to_string(),
            base: Some("def".to_string()),
        };
        assert!(!stored.same_item(&other));
    }

    #[test]
    fn same_item_is_plain_equality_for_every_other_kind() {
        let a = ReviewTarget::Item(ItemRef::Task {
            slug: "x".to_string(),
        });
        let b = ReviewTarget::Item(ItemRef::Task {
            slug: "x".to_string(),
        });
        let c = ReviewTarget::Item(ItemRef::Task {
            slug: "y".to_string(),
        });
        assert!(a.same_item(&b));
        assert!(!a.same_item(&c));
        assert!(!a.same_item(&ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "x".to_string()
        })));
    }

    #[test]
    fn review_target_kind_change_round_trips() {
        assert_eq!(ReviewTargetKind::Change.to_string(), "change");
        assert_eq!(
            "change".parse::<ReviewTargetKind>().unwrap(),
            ReviewTargetKind::Change
        );
    }

    #[test]
    fn every_known_anchor_state_parses_from_its_own_spelling() {
        for state in AnchorState::KNOWN {
            assert_eq!(&state.as_str().parse::<AnchorState>().unwrap(), state);
            assert_eq!(state.to_string(), state.as_str());
        }
    }

    #[test]
    fn anchor_state_from_str_rejects_unknown_values_listing_every_known_one() {
        for rejected in ["bogus", "not-recorded", "path-not-applicable", "other"] {
            let err = rejected.parse::<AnchorState>().unwrap_err().to_string();
            assert!(err.contains(rejected), "{err}");
            for state in AnchorState::KNOWN {
                assert!(
                    err.contains(state.as_str()),
                    "{err} omits {}",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn review_target_item_ref_per_kind() {
        let rm = ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".into(),
        });
        let ph = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".into(),
            stem: "phase-2-impl".into(),
        });
        let task = ReviewTarget::Item(ItemRef::Task {
            slug: "fix-bug".into(),
        });
        let plan = ReviewTarget::Item(ItemRef::Plan { slug: "p".into() });
        let change = ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        };
        assert_eq!(rm.item_ref().as_deref(), Some("alpha"));
        assert_eq!(ph.item_ref().as_deref(), Some("alpha/phase-2-impl"));
        assert_eq!(task.item_ref().as_deref(), Some("task/fix-bug"));
        assert_eq!(plan.item_ref(), None);
        assert_eq!(change.item_ref(), None);
    }

    #[test]
    fn priority_display_from_str_round_trip() {
        let variants = [
            (Priority::Low, "low"),
            (Priority::Medium, "medium"),
            (Priority::High, "high"),
            (Priority::Critical, "critical"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Priority = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn priority_from_str_invalid() {
        assert!("invalid".parse::<Priority>().is_err());
    }

    #[test]
    fn difficulty_display_from_str_round_trip() {
        let variants = [
            (Difficulty::Trivial, "trivial"),
            (Difficulty::Easy, "easy"),
            (Difficulty::Moderate, "moderate"),
            (Difficulty::Hard, "hard"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Difficulty = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn difficulty_from_str_invalid_is_matchable_parse_error() {
        let err = "impossible".parse::<Difficulty>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid difficulty: 'impossible' (expected trivial, easy, moderate, or hard)"
        );
    }

    #[test]
    fn difficulty_ordering() {
        assert!(Difficulty::Hard > Difficulty::Moderate);
        assert!(Difficulty::Moderate > Difficulty::Easy);
        assert!(Difficulty::Easy > Difficulty::Trivial);
    }

    #[test]
    fn model_tier_display_from_str_round_trip() {
        let variants = [
            (ModelTier::Small, "small"),
            (ModelTier::Medium, "medium"),
            (ModelTier::Large, "large"),
            (ModelTier::Frontier, "frontier"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: ModelTier = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn model_tier_from_str_invalid_is_matchable_parse_error() {
        let err = "xl".parse::<ModelTier>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid model tier: 'xl' (expected small, medium, large, or frontier)"
        );
    }

    #[test]
    fn model_tier_ordering() {
        assert!(ModelTier::Large > ModelTier::Medium);
        assert!(ModelTier::Medium > ModelTier::Small);
        assert!(ModelTier::Frontier > ModelTier::Large);
    }

    #[test]
    fn no_difficulty_maps_to_frontier() {
        let expected = [
            (Difficulty::Trivial, ModelTier::Small),
            (Difficulty::Easy, ModelTier::Small),
            (Difficulty::Moderate, ModelTier::Medium),
            (Difficulty::Hard, ModelTier::Large),
        ];
        for (difficulty, tier) in expected {
            assert_eq!(difficulty.model_tier(), tier);
            assert_ne!(difficulty.model_tier(), ModelTier::Frontier);
        }
    }

    #[test]
    fn frontier_tier_yaml_round_trip() {
        let yaml = rdm_kernel::frontmatter::to_string(&ModelTier::Frontier).unwrap();
        assert_eq!(yaml.trim(), "frontier");
        let parsed: ModelTier = rdm_kernel::frontmatter::from_frontmatter("frontier").unwrap();
        assert_eq!(parsed, ModelTier::Frontier);
    }

    #[test]
    fn effort_display_from_str_round_trip() {
        let variants = [
            (Effort::Low, "low"),
            (Effort::Medium, "medium"),
            (Effort::High, "high"),
            (Effort::Xhigh, "xhigh"),
            (Effort::Max, "max"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Effort = expected.parse().unwrap();
            assert_eq!(parsed, variant);
            let json = serde_json::to_string(&variant).unwrap();
            assert_eq!(json, format!("\"{expected}\""));
        }
    }

    #[test]
    fn effort_from_str_invalid_names_valid_values() {
        let err = "ultra".parse::<Effort>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid reasoning effort: 'ultra' (expected low, medium, high, xhigh, or max)"
        );
    }

    #[test]
    fn difficulty_maps_to_model_tier() {
        assert_eq!(Difficulty::Trivial.model_tier(), ModelTier::Small);
        assert_eq!(Difficulty::Easy.model_tier(), ModelTier::Small);
        assert_eq!(Difficulty::Moderate.model_tier(), ModelTier::Medium);
        assert_eq!(Difficulty::Hard.model_tier(), ModelTier::Large);
    }

    #[test]
    fn difficulty_model_tier_yaml_round_trip() {
        let yaml = rdm_kernel::frontmatter::to_string(&Difficulty::Hard).unwrap();
        assert_eq!(yaml.trim(), "hard");
        let yaml = rdm_kernel::frontmatter::to_string(&ModelTier::Large).unwrap();
        assert_eq!(yaml.trim(), "large");
    }

    #[test]
    fn priority_round_trip() {
        let variants = [
            (Priority::Low, "low"),
            (Priority::Medium, "medium"),
            (Priority::High, "high"),
            (Priority::Critical, "critical"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = rdm_kernel::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: Priority = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn project_round_trip() {
        let yaml = r#"
name: fbm
title: Fantasy Baseball Manager
"#;
        let project: Project = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
        assert_eq!(project.name, "fbm");
        assert_eq!(project.title, "Fantasy Baseball Manager");

        let serialized = rdm_kernel::frontmatter::to_string(&project).unwrap();
        let parsed: Project = rdm_kernel::frontmatter::from_frontmatter(&serialized).unwrap();
        assert_eq!(parsed, project);
    }

    #[test]
    fn priority_ordering() {
        assert!(Priority::Critical > Priority::High);
        assert!(Priority::High > Priority::Medium);
        assert!(Priority::Medium > Priority::Low);
        assert!(Priority::Low < Priority::Medium);
    }

    #[test]
    fn a_date_serializes_as_yyyy_mm_dd() {
        let date = date(2026, 3, 14);
        let yaml = rdm_kernel::frontmatter::to_string(&date).unwrap();
        assert_eq!(yaml.trim(), "2026-03-14");
    }

    /// A frontmatter struct with a required and an optional date.
    #[derive(Debug, Deserialize)]
    struct Dated {
        #[serde(deserialize_with = "calendar_date::deserialize")]
        on: Date,
        #[serde(default, deserialize_with = "calendar_date::option::deserialize")]
        maybe: Option<Date>,
    }

    #[test]
    fn a_calendar_date_is_read_with_or_without_padding() {
        for (raw, expected) in [
            ("2026-03-14", date(2026, 3, 14)),
            ("2026-3-4", date(2026, 3, 4)),
            ("26-03-14", date(26, 3, 14)),
            ("' 2026 - 03 - 14 '", date(2026, 3, 14)),
            ("2028-02-29", date(2028, 2, 29)),
        ] {
            let read: Dated =
                rdm_kernel::frontmatter::from_frontmatter(&format!("on: {raw}\nmaybe: {raw}\n"))
                    .unwrap_or_else(|err| panic!("{raw}: {err}"));
            assert_eq!(read.on, expected, "{raw}");
            assert_eq!(read.maybe, Some(expected), "{raw}");
        }
    }

    #[test]
    fn a_calendar_date_in_any_other_form_is_refused_by_value_and_expected_form() {
        for raw in [
            "2026-02-30",
            "2026-13-01",
            "2026-00-10",
            "2026-03-14T10:00:00",
            "2026-03-14-1",
            "2026-03",
            "20260314",
            "2026-003-14",
            "12026-03-14",
            "+2026-03-14",
            "-0001-01-01",
            "2026/03/14",
            "today",
            "",
        ] {
            for yaml in [
                format!("on: '{raw}'\n"),
                format!("on: 2026-03-14\nmaybe: '{raw}'\n"),
            ] {
                let err = rdm_kernel::frontmatter::from_frontmatter::<Dated>(&yaml)
                    .unwrap_err()
                    .to_string();
                let expected =
                    format!("invalid date '{raw}': expected a calendar date written YYYY-MM-DD");
                assert!(err.contains(&expected), "{yaml}{err}");
            }
        }
    }

    #[test]
    fn an_optional_calendar_date_may_be_null_or_absent() {
        for yaml in ["on: 2026-03-14\n", "on: 2026-03-14\nmaybe: ~\n"] {
            let read: Dated = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
            assert_eq!(read.maybe, None, "{yaml}");
        }
    }

    #[test]
    fn review_target_roadmap_round_trip() {
        let target = ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "auth".to_string(),
        });
        let yaml = rdm_kernel::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: roadmap"));
        assert!(yaml.contains("roadmap: auth"));
        let parsed: ReviewTarget = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
        assert_eq!(parsed, target);
    }

    #[test]
    fn review_target_phase_round_trip() {
        let target = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-1-design".to_string(),
        });
        let yaml = rdm_kernel::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: phase"));
        assert!(yaml.contains("roadmap: auth"));
        assert!(yaml.contains("stem: phase-1-design"));
        let parsed: ReviewTarget = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
        assert_eq!(parsed, target);
    }

    #[test]
    fn review_target_task_round_trip() {
        let target = ReviewTarget::Item(ItemRef::Task {
            slug: "fix-login".to_string(),
        });
        let yaml = rdm_kernel::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: task"));
        assert!(yaml.contains("slug: fix-login"));
        let parsed: ReviewTarget = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
        assert_eq!(parsed, target);
    }

    #[test]
    fn review_target_from_str_roadmap() {
        let target: ReviewTarget = "roadmap/auth".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "auth".to_string()
            })
        );
    }

    #[test]
    fn review_target_from_str_phase_keeps_raw_stem() {
        let target: ReviewTarget = "phase/auth/phase-1-design".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            })
        );
        // A numeric identifier is kept verbatim — resolution is the caller's job.
        let numeric: ReviewTarget = "phase/auth/2".parse().unwrap();
        assert_eq!(
            numeric,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "2".to_string(),
            })
        );
    }

    #[test]
    fn review_target_from_str_task() {
        let target: ReviewTarget = "task/fix-login".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string()
            })
        );
    }

    #[test]
    fn review_target_from_str_rejects_malformed() {
        for bad in ["", "bogus/x", "roadmap/", "phase/only-roadmap", "task/a/b"] {
            let err = bad.parse::<ReviewTarget>().unwrap_err();
            assert!(err.to_string().contains("item reference"));
        }
    }

    #[test]
    fn review_target_display_round_trips_item_refs() {
        for label in [
            "roadmap/auth",
            "phase/auth/phase-1-design",
            "task/fix-login",
        ] {
            let target: ReviewTarget = label.parse().unwrap();
            assert_eq!(target.to_string(), label);
            let round_tripped: ReviewTarget = target.to_string().parse().unwrap();
            assert_eq!(round_tripped, target);
        }
    }

    #[test]
    fn project_round_trips_with_source() {
        let doc = crate::document::Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: Some(Source {
                    repo: "https://github.com/acme/repo".to_string(),
                    default_branch: Some("main".to_string()),
                }),
            },
            body: "Body text.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        let parsed = crate::document::Document::<Project>::parse(&rendered).unwrap();
        assert_eq!(parsed, doc);
    }

    #[test]
    fn project_round_trips_without_source() {
        let doc = crate::document::Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: None,
            },
            body: "Body text.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        assert!(
            !rendered.contains("source:"),
            "expected no source: key, got:\n{rendered}"
        );
        let parsed = crate::document::Document::<Project>::parse(&rendered).unwrap();
        assert_eq!(parsed, doc);
    }
}
