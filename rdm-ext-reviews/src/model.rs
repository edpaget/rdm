//! The review frontmatter: the [`Review`] document, its
//! [`ReviewComment`]s and their [`Anchor`]s, the [`ReviewState`],
//! [`Verdict`] and [`ReviewCommentStatus`] they move through, and the
//! [`CommitRepo`] an applied commit lives in.
//!
//! What a review targets ([`ReviewTarget`]) and why a comment has no anchor
//! ([`AnchorState`]) stay in `rdm_core::model`: they are the shared
//! reference grammar and the code-annotation vocabulary, which crates that
//! do not depend on this one read.

use std::fmt;
use std::str::FromStr;

use rdm_core::document::DeclaredKeys;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{AnchorState, ParseError, ReviewGuidance, ReviewTarget, StatusNote};
use rdm_kernel::Timestamp;
use rdm_kernel::frontmatter::{Nested, NestedKeys, Same, struct_fields};
use serde::{Deserialize, Serialize};

/// Lifecycle state of a review.
///
/// A review starts as a `draft`, becomes `submitted` when the reviewer
/// finalizes it (stamping a [`Verdict`]), and ends as `addressed` (every
/// comment resolved) or `dismissed` (closed without being acted on).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewState {
    /// The review is being written and has not been submitted.
    Draft,
    /// The review has been submitted with a verdict.
    Submitted,
    /// Every comment has been resolved and the review is closed.
    Addressed,
    /// The review was closed without being acted on.
    Dismissed,
}

impl ReviewState {
    /// Returns `true` for terminal states (`Addressed` or `Dismissed`).
    ///
    /// Terminal reviews accept no further state transitions. Mirrors the
    /// roadmaps extension's `PhaseStatus::is_terminal` and the tasks
    /// extension's `TaskStatus::is_terminal`.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, ReviewState::Addressed | ReviewState::Dismissed)
    }
}

impl fmt::Display for ReviewState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewState::Draft => write!(f, "draft"),
            ReviewState::Submitted => write!(f, "submitted"),
            ReviewState::Addressed => write!(f, "addressed"),
            ReviewState::Dismissed => write!(f, "dismissed"),
        }
    }
}

impl FromStr for ReviewState {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "draft" => Ok(ReviewState::Draft),
            "submitted" => Ok(ReviewState::Submitted),
            "addressed" => Ok(ReviewState::Addressed),
            "dismissed" => Ok(ReviewState::Dismissed),
            other => Err(ParseError::new(
                "review state",
                other,
                "draft, submitted, addressed, or dismissed",
            )),
        }
    }
}

/// Overall verdict a reviewer attaches when submitting a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// The target is approved as-is.
    Approve,
    /// Changes are requested before the target can be accepted.
    RequestChanges,
    /// Neutral feedback with no approval or rejection.
    Comment,
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Approve => write!(f, "approve"),
            Verdict::RequestChanges => write!(f, "request-changes"),
            Verdict::Comment => write!(f, "comment"),
        }
    }
}

impl FromStr for Verdict {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "approve" => Ok(Verdict::Approve),
            "request-changes" => Ok(Verdict::RequestChanges),
            "comment" => Ok(Verdict::Comment),
            other => Err(ParseError::new(
                "verdict",
                other,
                "approve, request-changes, or comment",
            )),
        }
    }
}

/// Resolution status of a single review comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewCommentStatus {
    /// The comment has not been acted on yet.
    Open,
    /// The comment has been addressed (see
    /// [`ReviewComment::applied_commit`]).
    Addressed,
    /// The comment was closed without a change.
    WontFix,
}

impl ReviewCommentStatus {
    /// Returns `true` for terminal states (`Addressed` or `WontFix`) — i.e.
    /// comments that no longer need attention. Mirrors the roadmaps
    /// extension's `PhaseStatus::is_terminal` and the tasks extension's
    /// `TaskStatus::is_terminal`.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            ReviewCommentStatus::Addressed | ReviewCommentStatus::WontFix
        )
    }

    /// The note this status records, if any: `Addressed` records a
    /// [`StatusNote::AppliedCommit`] (`review update --applied-commit`).
    #[must_use]
    pub fn note(&self) -> Option<StatusNote> {
        match self {
            ReviewCommentStatus::Addressed => Some(StatusNote::AppliedCommit),
            ReviewCommentStatus::Open | ReviewCommentStatus::WontFix => None,
        }
    }
}

impl fmt::Display for ReviewCommentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewCommentStatus::Open => write!(f, "open"),
            ReviewCommentStatus::Addressed => write!(f, "addressed"),
            ReviewCommentStatus::WontFix => write!(f, "wont-fix"),
        }
    }
}

impl FromStr for ReviewCommentStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "open" => Ok(ReviewCommentStatus::Open),
            "addressed" => Ok(ReviewCommentStatus::Addressed),
            "wont-fix" => Ok(ReviewCommentStatus::WontFix),
            other => Err(ParseError::new(
                "review comment status",
                other,
                "open, addressed, or wont-fix",
            )),
        }
    }
}

/// The repository a review comment's applied commit was resolved in.
///
/// A fix lands wherever the thing being fixed lives, which is not always the
/// repository the review targets: a code-review finding about an acceptance
/// criterion is fixed by a plan-repo commit, and a plan-review finding is
/// often fixed by a source commit. Recording the repository lets every
/// reader tell a source commit (linkable as `rdm:src@<sha>`) from a plan-repo
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommitRepo {
    /// The project's source repository.
    Source,
    /// The plan repository.
    Plan,
}

impl fmt::Display for CommitRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommitRepo::Source => write!(f, "source"),
            CommitRepo::Plan => write!(f, "plan"),
        }
    }
}

impl FromStr for CommitRepo {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "source" => Ok(CommitRepo::Source),
            "plan" => Ok(CommitRepo::Plan),
            other => Err(ParseError::new("commit repo", other, "source or plan")),
        }
    }
}

impl CommitRepo {
    /// The repository a commit about `target` lives in:
    /// [`CommitRepo::Source`] for a `change/` review, [`CommitRepo::Plan`]
    /// for every other kind.
    ///
    /// This is the single statement of that rule. It decides which
    /// repository an applied commit is looked for in first, and which one a
    /// comment recorded without [`ReviewComment::applied_commit_repo`] is
    /// read as naming.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    /// use rdm_core::model::ReviewTarget;
    /// use rdm_ext_reviews::model::CommitRepo;
    ///
    /// let task: ReviewTarget = ItemRef::Task { slug: "fix-login".into() }.into();
    /// assert_eq!(CommitRepo::implied_by(&task), CommitRepo::Plan);
    /// ```
    #[must_use]
    pub fn implied_by(target: &ReviewTarget) -> CommitRepo {
        match target {
            ReviewTarget::Change { .. } => CommitRepo::Source,
            ReviewTarget::Item(_) => CommitRepo::Plan,
        }
    }
}

/// Kind of document a [`CommentDoc`] points at.
///
/// Only `phase` is meaningful today: a roadmap review may scope a comment
/// to one of the roadmap's phases. Modeled as an enum so future kinds are
/// non-breaking additions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentDocKind {
    /// A roadmap phase.
    Phase,
}

/// Document scope for a comment within a multi-document review.
///
/// A roadmap review may point an individual comment at one of the
/// roadmap's phases rather than at the roadmap body itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentDoc {
    /// The kind of document the comment points at.
    pub kind: CommentDocKind,
    /// File stem of the document (e.g. `phase-1-design`).
    pub stem: String,
}

/// Location a review comment is anchored to within the target's body.
///
/// Serialized as a tagged union keyed on `anchor_type`: `text-quote` for a
/// quoted span of a plan-repo document body, `line-range` for a range of
/// that body's lines, `file-quote` for a file in the project's source
/// repository (a `change/<sha>` review). Any other `anchor_type` written by a newer rdm
/// round-trips as [`Anchor::Unknown`] with every field and value, so an older binary never
/// corrupts reviews it does not fully understand; so does a `line-range`
/// mapping whose fields are missing or malformed. Future variants
/// (`heading-path`, `ast-node`) are non-breaking structural additions.
#[derive(Debug, Clone, PartialEq)]
pub enum Anchor {
    /// A quoted span of the target's body, disambiguated by surrounding
    /// context (the [W3C text-quote selector](https://www.w3.org/TR/annotation-model/#text-quote-selector)
    /// approach).
    TextQuote {
        /// The exact quoted text the comment refers to.
        quote: String,
        /// Up to ~32 characters immediately before the quote, to
        /// disambiguate duplicate occurrences.
        prefix: String,
        /// Up to ~32 characters immediately after the quote.
        suffix: String,
    },
    /// A range of 1-based lines of a plan-repo document's body (frontmatter
    /// excluded) as it existed at the review's `created_commit`, for any
    /// review target except [`ReviewTarget::Change`].
    ///
    /// Serialized as `anchor_type: line-range`.
    ///
    /// Line numbering is exactly [`rdm_core::display::body_lines`]'s, the same
    /// numbering `show --numbered` prints. `snippet` is the text of lines
    /// `start_line..=end_line` (interior newlines kept, the final line
    /// terminator dropped), captured by rdm at write time — a caller never
    /// supplies it. The range is never remapped through later edits: it
    /// resolves only where the same-numbered lines still equal `snippet`
    /// (see `rdm_ext_reviews::anchor::resolve`).
    ///
    /// Well-formed means all three fields are present and typed,
    /// `start_line >= 1` and `end_line >= start_line`; any other
    /// `line-range` mapping loads as [`Anchor::Unknown`] and keeps every
    /// field and value.
    LineRange {
        /// 1-based first line of the range.
        start_line: u32,
        /// 1-based last line of the range (inclusive).
        end_line: u32,
        /// The text of the range at `created_commit`.
        snippet: String,
    },
    /// A quoted span of a **source-repository** file, for a review whose
    /// target is a [`ReviewTarget::Change`].
    ///
    /// Serialized as `anchor_type: file-quote`.
    ///
    /// Deliberately carries **no** `prefix`/`suffix` context, unlike
    /// [`Anchor::TextQuote`]: a review file lives in the plan repo, and the
    /// invariant that it embeds no source-repository content beyond the
    /// quote the reviewer chose is only literally true if nothing else from
    /// the file is copied in. Duplicate occurrences are therefore
    /// disambiguated with `occurrence` (1-based, exactly the vocabulary
    /// `rdm_ext_reviews::anchor::derive_text_quote` already uses) plus the recorded
    /// `start_line`/`end_line`, rather than with surrounding text.
    ///
    /// The line range is the range the quote occupied in `path` at the
    /// review target's `head`, recorded so
    /// `rdm_ext_reviews::change::permalink_for` can emit an
    /// `rdm:src/<path>@<head>#L<start>-L<end>` permalink with no source
    /// checkout present.
    FileQuote {
        /// Repo-relative path of the file within the source repository.
        path: String,
        /// The exact quoted text the comment refers to.
        quote: String,
        /// 1-based occurrence of `quote` within the file at `head`.
        occurrence: u32,
        /// 1-based first line the quote spans at `head`.
        start_line: u32,
        /// 1-based last line the quote spans at `head` (inclusive).
        end_line: u32,
    },
    /// An anchor whose `anchor_type` this build does not recognize.
    ///
    /// The whole original mapping (including the `anchor_type` key) is kept
    /// in `raw` and re-emitted on serialization, so every field and value
    /// survives re-writing the review file. Key order is not preserved:
    /// the keys are written back sorted.
    Unknown {
        /// The unrecognized `anchor_type` discriminator.
        anchor_type: String,
        /// The complete original mapping: every field with its value.
        raw: serde_json::Value,
    },
}

impl Anchor {
    /// The keys a stored anchor holds, by its `anchor_type`.
    pub const KEYS: NestedKeys = NestedKeys::Tagged {
        tag: "anchor_type",
        variants: &[
            ("text-quote", &["quote", "prefix", "suffix"]),
            ("line-range", &["start_line", "end_line", "snippet"]),
            (
                "file-quote",
                &["path", "quote", "occurrence", "start_line", "end_line"],
            ),
        ],
    };
}

impl Serialize for Anchor {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Anchor::TextQuote {
                quote,
                prefix,
                suffix,
            } => {
                #[derive(Serialize)]
                struct TextQuoteFields<'a> {
                    anchor_type: &'static str,
                    quote: &'a str,
                    prefix: &'a str,
                    suffix: &'a str,
                }
                TextQuoteFields {
                    anchor_type: "text-quote",
                    quote,
                    prefix,
                    suffix,
                }
                .serialize(serializer)
            }
            Anchor::LineRange {
                start_line,
                end_line,
                snippet,
            } => {
                #[derive(Serialize)]
                struct LineRangeFields<'a> {
                    anchor_type: &'static str,
                    start_line: u32,
                    end_line: u32,
                    snippet: &'a str,
                }
                LineRangeFields {
                    anchor_type: "line-range",
                    start_line: *start_line,
                    end_line: *end_line,
                    snippet,
                }
                .serialize(serializer)
            }
            Anchor::FileQuote {
                path,
                quote,
                occurrence,
                start_line,
                end_line,
            } => {
                #[derive(Serialize)]
                struct FileQuoteFields<'a> {
                    anchor_type: &'static str,
                    path: &'a str,
                    quote: &'a str,
                    occurrence: u32,
                    start_line: u32,
                    end_line: u32,
                }
                FileQuoteFields {
                    anchor_type: "file-quote",
                    path,
                    quote,
                    occurrence: *occurrence,
                    start_line: *start_line,
                    end_line: *end_line,
                }
                .serialize(serializer)
            }
            // Re-emit the original mapping (it already carries its own
            // `anchor_type` key).
            Anchor::Unknown { raw, .. } => raw.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Anchor {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        // Buffer the whole mapping first so an unrecognized variant keeps
        // every field and value.
        let value = serde_json::Value::deserialize(deserializer)?;
        let anchor_type = match value.get("anchor_type") {
            None => return Err(D::Error::missing_field("anchor_type")),
            Some(v) => v
                .as_str()
                .ok_or_else(|| D::Error::custom("anchor_type must be a string"))?
                .to_string(),
        };
        match anchor_type.as_str() {
            "text-quote" => {
                #[derive(Deserialize)]
                struct TextQuoteFields {
                    quote: String,
                    prefix: String,
                    suffix: String,
                }
                let fields: TextQuoteFields =
                    serde_json::from_value(value).map_err(D::Error::custom)?;
                Ok(Anchor::TextQuote {
                    quote: fields.quote,
                    prefix: fields.prefix,
                    suffix: fields.suffix,
                })
            }
            "line-range" => {
                // Unlike `text-quote`, a malformed `line-range` mapping is
                // preserved as `Unknown` rather than rejected, so a review
                // written with a different line-range shape loses no field.
                #[derive(Deserialize)]
                struct LineRangeFields {
                    start_line: u32,
                    end_line: u32,
                    snippet: String,
                }
                match serde_json::from_value::<LineRangeFields>(value.clone()) {
                    Ok(f) if f.start_line >= 1 && f.end_line >= f.start_line => {
                        Ok(Anchor::LineRange {
                            start_line: f.start_line,
                            end_line: f.end_line,
                            snippet: f.snippet,
                        })
                    }
                    _ => Ok(Anchor::Unknown {
                        anchor_type,
                        raw: value,
                    }),
                }
            }
            "file-quote" => {
                #[derive(Deserialize)]
                struct FileQuoteFields {
                    path: String,
                    quote: String,
                    occurrence: u32,
                    start_line: u32,
                    end_line: u32,
                }
                let fields: FileQuoteFields =
                    serde_json::from_value(value).map_err(D::Error::custom)?;
                Ok(Anchor::FileQuote {
                    path: fields.path,
                    quote: fields.quote,
                    occurrence: fields.occurrence,
                    start_line: fields.start_line,
                    end_line: fields.end_line,
                })
            }
            _ => Ok(Anchor::Unknown {
                anchor_type,
                raw: value,
            }),
        }
    }
}

/// A single inline comment within a [`Review`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewComment {
    /// Ordinal identifier, unique within the review.
    pub id: u32,
    /// Optional document scope: a roadmap review may point this comment at
    /// one of the roadmap's phases. `None` targets the review's own target
    /// document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<CommentDoc>,
    /// Resolution status of the comment.
    pub status: ReviewCommentStatus,
    /// Commit SHA recorded when `status` moved to
    /// [`ReviewCommentStatus::Addressed`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_commit: Option<String>,
    /// The repository [`Self::applied_commit`] was resolved in.
    ///
    /// `None` means "not recorded" — a comment with no applied commit, or a
    /// record written before this field existed. Read it through
    /// [`Self::effective_applied_commit_repo`], which supplies the repository
    /// the review's target kind implies for such a record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_commit_repo: Option<CommitRepo>,
    /// Where in the target body the comment points. `None` means the
    /// comment has no anchor; [`Self::anchor_state`] says whether that was
    /// deliberate or why the anchor was lost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Why an anchorless comment has no anchor:
    /// [`AnchorState::WholeDocument`] when it was written without a quote on
    /// purpose, otherwise the reason the wanted anchor was lost.
    ///
    /// Always `None` on an anchored comment — the anchor itself is
    /// authoritative. `None` on an anchorless comment means "not recorded"
    /// (a review written before this field existed) and is never read as
    /// whole-document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<AnchorState>,
    /// The normalized repo-relative source path an anchorless `change/`
    /// review comment was about, when it named one. `None` on an anchored
    /// comment and on every other review kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intended_path: Option<String>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about — the reviewed item's own document or its implementation plan,
    /// for a finding about that document rather than a source file. Stored
    /// as an `rdm:<kind>/<id>` reference. `None` on an anchored comment and
    /// on every other review kind.
    #[serde(
        default,
        with = "rdm_core::model::item_ref_uri::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub document: Option<ItemRef>,
    /// Whether this comment holds the reviewed change back until a later
    /// review checks it again: that review's [`Review::rechecked`] then
    /// names it. Only on a comment of a [`ReviewTarget::Change`] review, set
    /// when the comment is written and never changed afterwards. Omitted
    /// when false, so every pre-existing review file re-serializes unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gating: bool,
    /// The comment text (Markdown).
    pub body: String,
    /// Agent note set when the comment is addressed or needs clarification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

impl ReviewComment {
    /// The repository this comment's applied commit lives in, or `None` when
    /// the comment has no applied commit.
    ///
    /// A recorded [`Self::applied_commit_repo`] is returned as is. A record
    /// without one (written before the field existed) reads as the repository
    /// the review's target kind implies
    /// ([`CommitRepo::implied_by`]).
    #[must_use]
    pub fn effective_applied_commit_repo(&self, target: &ReviewTarget) -> Option<CommitRepo> {
        self.applied_commit.as_ref()?;
        Some(
            self.applied_commit_repo
                .unwrap_or_else(|| CommitRepo::implied_by(target)),
        )
    }
}

/// Frontmatter for a review file (`reviews/<id>.md`).
///
/// The file body below the frontmatter is the overall review summary; all
/// metadata — including the full comment list — lives in the frontmatter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    /// Timestamp-based identifier, unique within the project (e.g.
    /// `2026-07-01-1430-a1b2`); also the file stem.
    pub id: String,
    /// Who authored the review — a free-form string (email, agent name,
    /// etc.).
    pub author: String,
    /// The plan item under review.
    pub target: ReviewTarget,
    /// Lifecycle state of the review.
    pub state: ReviewState,
    /// Verdict stamped on submit; absent while the review is a draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When the review was started.
    pub created: Timestamp,
    /// When the review was submitted; absent on drafts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<Timestamp>,
    /// Plan-repo HEAD when the review started — the version of the target
    /// the reviewer saw. Optional so files from older formats still load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_commit: Option<String>,
    /// The implementation plan this review's change implements, as a
    /// `rdm:plan/<slug>` reference, or the roadmap whose rebased commits it
    /// reviews, as `rdm:roadmap/<slug>`.
    ///
    /// Only meaningful on a [`ReviewTarget::Change`] review — it is what
    /// links the reviewed code back to the plan it was written against, and
    /// what `rdm plan show` and `rdm backlinks` traverse. Absent on every
    /// other kind (and on change reviews started before the link existed),
    /// so every pre-existing review file still loads.
    #[serde(
        default,
        with = "rdm_core::model::item_ref_uri::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub implements: Option<ItemRef>,
    /// Source-repository branch the reviewed change was on when the review
    /// started, when the checkout had one (`None` on a detached HEAD, or on
    /// any non-`change` review).
    ///
    /// Used only to pick the "tip" drift is measured against: a later
    /// commit on this branch is what turns a resolved anchor into a drifted
    /// one. A deleted or renamed branch degrades to the repo's current HEAD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_branch: Option<String>,
    /// Id of the change review this one follows, making this review a
    /// **follow-up**.
    ///
    /// Only meaningful on a [`ReviewTarget::Change`] review. A follow-up
    /// covers the commits from the followed review's head to its own head
    /// (`followed.head..head`), and its `target.base` is the followed
    /// review's head. Written only at creation
    /// (`rdm_ext_reviews::ops::create_review`) and never changed afterwards.
    /// Absent on a review that follows nothing, so every pre-existing review
    /// file still loads and re-serializes unchanged.
    ///
    /// The `reviewed` gate accepts an approving follow-up only through its
    /// chain — see `rdm_ext_gates::check_reviewed_gate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The [`gating`](ReviewComment::gating) comments of earlier reviews
    /// that this follow-up checked again, each as its canonical
    /// `rdm:review/<id>#c<n>` link.
    ///
    /// Written only at creation, beside [`Self::follows`]. Absent when there
    /// is none, so every pre-existing review file still loads and
    /// re-serializes unchanged. The `reviewed` gate reads it of the approving
    /// follow-up — see `rdm_ext_gates::check_reviewed_gate`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rechecked: Vec<String>,
    /// The project guidance the review was judged by, when its author
    /// recorded any.
    ///
    /// Written only at creation (`rdm_ext_reviews::ops::create_review`), on
    /// any kind of target. Absent when none was recorded, so every
    /// pre-existing review file still loads and re-serializes unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<ReviewGuidance>,
    /// The inline comments attached to this review.
    pub comments: Vec<ReviewComment>,
}

impl DeclaredKeys for Review {
    fn declared_keys() -> &'static [&'static str] {
        struct_fields::<Self>()
    }

    fn nested() -> &'static [Nested] {
        &[
            Nested {
                key: "target",
                keys: ReviewTarget::KEYS,
                same: Same::Keys(&["kind", "roadmap", "stem", "slug", "head", "base"]),
                nested: &[],
            },
            Nested {
                key: "guidance",
                keys: NestedKeys::Struct(struct_fields::<ReviewGuidance>),
                same: Same::Keys(&["revision"]),
                nested: &[],
            },
            Nested {
                key: "comments",
                keys: NestedKeys::Struct(struct_fields::<ReviewComment>),
                same: Same::Keys(&["id"]),
                nested: &[
                    Nested {
                        key: "doc",
                        keys: NestedKeys::Struct(struct_fields::<CommentDoc>),
                        same: Same::Keys(&["kind", "stem"]),
                        nested: &[],
                    },
                    // An anchor quoting other text is another anchor: a
                    // comment moved to it drops the keys of the old one.
                    Nested {
                        key: "anchor",
                        keys: Anchor::KEYS,
                        same: Same::Keys(&["anchor_type", "quote", "path", "snippet"]),
                        nested: &[],
                    },
                ],
            },
        ]
    }
}

impl Review {
    /// The number of comments whose anchor was lost: comments with no anchor
    /// whose stored [`ReviewComment::anchor_state`] is a degradation
    /// ([`AnchorState::is_degradation`], so a value this build does not
    /// recognize counts).
    ///
    /// An anchored comment, a deliberate [`AnchorState::WholeDocument`]
    /// comment and an anchorless comment with no recorded state (a review
    /// written before the field existed) do not count.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_ext_reviews::model::Review;
    ///
    /// let review = Document::<Review>::parse(
    ///     "---
    /// id: r1
    /// author: a
    /// target:
    ///   kind: task
    ///   slug: t
    /// state: draft
    /// created: 2026-07-01T00:00:00Z
    /// comments:
    /// - id: 1
    ///   status: open
    ///   anchor_state: quote-not-found
    ///   body: lost its anchor
    /// - id: 2
    ///   status: open
    ///   anchor_state: whole-document
    ///   body: whole-document on purpose
    /// ---
    /// ",
    /// )
    /// .unwrap()
    /// .frontmatter;
    /// assert_eq!(review.degraded_anchor_count(), 1);
    /// ```
    #[must_use]
    pub fn degraded_anchor_count(&self) -> usize {
        self.comments
            .iter()
            .filter(|c| {
                c.anchor.is_none()
                    && c.anchor_state
                        .as_ref()
                        .is_some_and(AnchorState::is_degradation)
            })
            .count()
    }

    /// Counts this review's open comments: those whose status is not
    /// terminal ([`ReviewCommentStatus::is_terminal`]), i.e. neither
    /// `addressed` nor `wont-fix`.
    ///
    /// This is the single definition of "open" shared by the
    /// `open_comments` list filter
    /// (`rdm_ext_reviews::ops::ReviewFilter`), the check that
    /// refuses to close a review as `addressed`, and the open-review counts,
    /// so they cannot disagree.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_ext_reviews::model::Review;
    ///
    /// let review = Document::<Review>::parse(
    ///     "---
    /// id: r1
    /// author: a
    /// target:
    ///   kind: task
    ///   slug: t
    /// state: submitted
    /// created: 2026-07-01T00:00:00Z
    /// comments:
    /// - id: 1
    ///   status: open
    ///   body: still open
    /// - id: 2
    ///   status: wont-fix
    ///   body: declined
    /// ---
    /// ",
    /// )
    /// .unwrap()
    /// .frontmatter;
    /// assert_eq!(review.open_comment_count(), 1);
    /// ```
    #[must_use]
    pub fn open_comment_count(&self) -> usize {
        self.comments
            .iter()
            .filter(|c| !c.status.is_terminal())
            .count()
    }
}

/// One source-repository commit a review references structurally — a
/// `change/<sha>` review target's `head` or `base`, or, on a review of any
/// kind, a comment's `applied_commit` that lives in the source repository —
/// as found by [`Review::commit_refs`].
///
/// The stored value is kept verbatim: the on-disk review format does not
/// change, and the `rdm:src@<sha>` commit link is derived from it on read
/// (see [`ReviewCommitRef::link`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewCommitRef {
    /// The ordinal id of the comment carrying the reference, or `None` for
    /// the target's `head`/`base`.
    pub comment: Option<u32>,
    /// The frontmatter field the value lives in: `"head"`, `"base"`, or
    /// `"applied_commit"`.
    pub field: &'static str,
    /// The stored value, verbatim.
    pub rev: String,
}

impl ReviewCommitRef {
    /// The `rdm:src@<rev>` commit link this reference derives —
    /// [`Link::Commit`](rdm_kernel::link::Link::Commit) over [`Self::rev`].
    #[must_use]
    pub fn link(&self) -> rdm_kernel::link::Link {
        rdm_kernel::link::Link::Commit {
            rev: self.rev.clone(),
        }
    }
}

impl Review {
    /// Every source-repository commit this review references structurally,
    /// in a fixed order: a `change/<sha>` target's `head`, then its `base`
    /// when present, then each comment's source-repository `applied_commit`
    /// in comment order.
    ///
    /// This is the single derivation behind `review show --format json`'s
    /// `head_link`/`base_link`/`applied_commit_link` keys, `link check`'s
    /// review coverage, and `rdm backlinks rdm:src@<sha>` — the stored format
    /// keeps raw SHAs and every consumer derives the link from them here.
    /// It is the review kind's structural-reference declaration, written as
    /// code because the repository rule below is one a field path cannot
    /// state.
    ///
    /// Rules:
    ///
    /// - `head` and `base` exist only on a [`ReviewTarget::Change`] review.
    /// - A comment's `applied_commit` is yielded when its repository
    ///   ([`ReviewComment::effective_applied_commit_repo`]) is
    ///   [`CommitRepo::Source`], on a review of any kind, and never when it is
    ///   [`CommitRepo::Plan`] — a plan-repo commit is not a source-repository
    ///   commit link. A record with no stored repository reads as the one its
    ///   target kind implies: source on a change review, plan on every other.
    /// - A value becomes a reference only if `rdm:src@<value>` parses as a
    ///   commit link ([`rdm_kernel::link::parse`]), so the grammar lives only in
    ///   [`rdm_kernel::link`]. `head` and `base` always pass (they are validated as
    ///   full SHAs at load). A legacy `applied_commit` that is not commit-shaped
    ///   (e.g. `HEAD`, written before the value was validated) is skipped
    ///   silently — it was never written as a link. An abbreviated hex value is
    ///   kept.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_ext_reviews::model::Review;
    ///
    /// let head = "a".repeat(40);
    /// let review = Document::<Review>::parse(&format!(
    ///     "---
    /// id: r1
    /// author: a
    /// target:
    ///   kind: change
    ///   head: {head}
    /// state: draft
    /// created: 2026-07-01T00:00:00Z
    /// comments: []
    /// ---
    /// "
    /// ))
    /// .unwrap()
    /// .frontmatter;
    /// let refs = review.commit_refs();
    /// assert_eq!(refs.len(), 1);
    /// assert_eq!(refs[0].field, "head");
    /// assert_eq!(refs[0].link().to_string(), format!("rdm:src@{head}"));
    /// ```
    #[must_use]
    pub fn commit_refs(&self) -> Vec<ReviewCommitRef> {
        let (head, base) = match &self.target {
            ReviewTarget::Change { head, base } => (Some(head.as_str()), base.as_deref()),
            ReviewTarget::Item(_) => (None, None),
        };
        let candidates = head
            .map(|h| (None, "head", h))
            .into_iter()
            .chain(base.map(|b| (None, "base", b)))
            .chain(self.comments.iter().filter_map(|c| {
                (c.effective_applied_commit_repo(&self.target) == Some(CommitRepo::Source))
                    .then_some(c.applied_commit.as_deref())
                    .flatten()
                    .map(|sha| (Some(c.id), "applied_commit", sha))
            }));
        candidates
            .filter(|(_, _, rev)| {
                matches!(
                    rdm_kernel::link::parse_in(
                        rdm_core::vocabulary::base_registry(),
                        &format!("rdm:src@{rev}")
                    ),
                    Ok(rdm_kernel::link::Link::Commit { .. })
                )
            })
            .map(|(comment, field, rev)| ReviewCommitRef {
                comment,
                field,
                rev: rev.to_string(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_kernel::frontmatter::{from_frontmatter as from_str, to_string};

    #[test]
    fn file_quote_anchor_round_trips_through_yaml() {
        let anchor = Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn main() {}".to_string(),
            occurrence: 2,
            start_line: 7,
            end_line: 9,
        };
        let yaml = to_string(&anchor).unwrap();
        assert!(yaml.contains("anchor_type: file-quote"), "{yaml}");
        // AC6: no surrounding context is ever persisted.
        assert!(!yaml.contains("prefix"), "{yaml}");
        assert!(!yaml.contains("suffix"), "{yaml}");
        assert_eq!(from_str::<Anchor>(&yaml).unwrap(), anchor);
    }

    #[test]
    fn a_review_without_implements_or_change_branch_still_loads() {
        // Exactly the shape every pre-existing review file has.
        let yaml = "id: r1
author: a
target:
  kind: task
  slug: t
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let review: Review = from_str(yaml).unwrap();
        assert!(review.implements.is_none());
        assert!(review.change_branch.is_none());
        // …and round-trips back without gaining the keys.
        let out = to_string(&review).unwrap();
        assert!(!out.contains("implements"), "{out}");
        assert!(!out.contains("change_branch"), "{out}");
    }

    #[test]
    fn a_review_without_follows_loads_and_reserializes_without_the_key() {
        let yaml = "id: r1
author: a
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let review: Review = from_str(yaml).unwrap();
        assert!(review.follows.is_none());
        let out = to_string(&review).unwrap();
        assert!(!out.contains("follows"), "{out}");
    }

    #[test]
    fn a_review_without_guidance_loads_and_reserializes_without_the_key() {
        let without = "id: r1
author: a
target:
  kind: task
  slug: t
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let mut review: Review = from_str(without).unwrap();
        assert!(review.guidance.is_none());
        let out = to_string(&review).unwrap();
        assert_eq!(out, without);

        review.guidance = Some(ReviewGuidance {
            revision: "a".repeat(40),
            documents: vec!["docs/guidance/testing.md".to_string()],
        });
        let out = to_string(&review).unwrap();
        assert_eq!(from_str::<Review>(&out).unwrap(), review, "{out}");
    }

    #[test]
    fn a_review_without_gating_or_rechecked_reserializes_unchanged() {
        let without = "id: r2
author: a
target:
  kind: change
  head: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
state: draft
created: 2026-07-01T00:00:00Z
follows: r1
comments:
- id: 1
  status: open
  body: Fix it.
";
        let mut review: Review = from_str(without).unwrap();
        assert!(!review.comments[0].gating);
        assert!(review.rechecked.is_empty());
        let again: Review = from_str(&to_string(&review).unwrap()).unwrap();
        assert_eq!(again, review);
        let keys = serde_json::to_value(&review).unwrap();
        assert!(keys.get("rechecked").is_none(), "{keys}");
        assert!(keys["comments"][0].get("gating").is_none(), "{keys}");

        review.comments[0].gating = true;
        review.rechecked = vec!["rdm:review/r1#c1".to_string()];
        let out = to_string(&review).unwrap();
        assert_eq!(from_str::<Review>(&out).unwrap(), review, "{out}");
    }

    #[test]
    fn a_follow_up_review_round_trips_its_follows_id() {
        let yaml = "id: r2
author: a
target:
  kind: change
  head: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
  base: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: draft
created: 2026-07-01T00:00:00Z
follows: r1
comments: []
";
        let review: Review = from_str(yaml).unwrap();
        assert_eq!(review.follows.as_deref(), Some("r1"));
        let out = to_string(&review).unwrap();
        assert!(out.contains("follows: r1"), "{out}");
        assert_eq!(from_str::<Review>(&out).unwrap(), review);
    }

    #[test]
    fn comment_anchor_state_and_intended_path_round_trip_through_yaml() {
        let comment = ReviewComment {
            id: 3,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: None,
            anchor_state: Some(AnchorState::OutsideHunk),
            intended_path: Some("src/lib.rs".to_string()),
            document: None,
            gating: false,
            body: "b".to_string(),
            reply: None,
        };
        let yaml = to_string(&comment).unwrap();
        assert!(yaml.contains("anchor_state: outside-hunk"), "{yaml}");
        assert!(yaml.contains("intended_path: src/lib.rs"), "{yaml}");
        assert_eq!(from_str::<ReviewComment>(&yaml).unwrap(), comment);
    }

    #[test]
    fn a_pre_anchor_state_comment_loads_with_both_fields_absent() {
        let yaml = "id: 1\nstatus: open\nbody: legacy\n";
        let comment: ReviewComment = from_str(yaml).unwrap();
        assert_eq!(comment.anchor_state, None);
        assert_eq!(comment.intended_path, None);
        // …and re-serializes without gaining either key.
        let out = to_string(&comment).unwrap();
        assert!(!out.contains("anchor_state"), "{out}");
        assert!(!out.contains("intended_path"), "{out}");
    }

    #[test]
    fn a_comment_document_round_trips_as_an_rdm_reference() {
        let yaml = "id: 1\nstatus: open\nanchor_state: whole-document\ndocument: rdm:phase/auth/phase-2-login\nbody: b\n";
        let comment: ReviewComment = from_str(yaml).unwrap();
        assert_eq!(
            comment.document,
            Some(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-2-login".to_string(),
            })
        );
        let out = to_string(&comment).unwrap();
        assert!(
            out.contains("document: rdm:phase/auth/phase-2-login"),
            "{out}"
        );
        assert_eq!(from_str::<ReviewComment>(&out).unwrap(), comment);
    }

    #[test]
    fn a_comment_without_a_document_loads_as_none_and_does_not_gain_the_key() {
        let yaml = "id: 1\nstatus: open\nbody: legacy\n";
        let comment: ReviewComment = from_str(yaml).unwrap();
        assert_eq!(comment.document, None);
        let out = to_string(&comment).unwrap();
        assert!(!out.contains("document"), "{out}");
    }

    #[test]
    fn degraded_anchor_count_counts_only_anchorless_degraded_comments() {
        let yaml = "id: r1
author: a
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: draft
created: 2026-07-01T00:00:00Z
comments:
- id: 1
  status: open
  anchor_state: outside-hunk
  intended_path: src/lib.rs
  body: degraded
- id: 2
  status: open
  anchor_state: path-missing
  body: degraded
- id: 3
  status: open
  anchor_state: some-future-reason
  body: an unknown reason is still a lost anchor
- id: 4
  status: open
  anchor_state: whole-document
  body: on purpose
- id: 5
  status: open
  body: not recorded
- id: 6
  status: open
  anchor:
    anchor_type: file-quote
    path: src/lib.rs
    quote: fn main
    occurrence: 1
    start_line: 1
    end_line: 1
  body: anchored
";
        let review: Review = from_str(yaml).unwrap();
        assert_eq!(review.comments.len(), 6);
        assert_eq!(review.degraded_anchor_count(), 3);
    }

    #[test]
    fn degraded_anchor_count_is_zero_for_a_review_without_comments() {
        let yaml = "id: r1
author: a
target:
  kind: task
  slug: t
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let review: Review = from_str(yaml).unwrap();
        assert_eq!(review.degraded_anchor_count(), 0);
    }

    #[test]
    fn an_unknown_stored_anchor_state_round_trips_verbatim() {
        let yaml = "id: 1\nstatus: open\nanchor_state: some-future-reason\nbody: b\n";
        let comment: ReviewComment = from_str(yaml).unwrap();
        assert_eq!(
            comment.anchor_state,
            Some(AnchorState::Unknown("some-future-reason".to_string()))
        );
        let out = to_string(&comment).unwrap();
        assert!(out.contains("anchor_state: some-future-reason"), "{out}");
        assert!(
            comment.anchor_state.unwrap().is_degradation(),
            "an unknown reason is still a lost anchor"
        );
    }

    // -- Review model tests --

    #[test]
    fn review_state_display_from_str_round_trip() {
        let variants = [
            (ReviewState::Draft, "draft"),
            (ReviewState::Submitted, "submitted"),
            (ReviewState::Addressed, "addressed"),
            (ReviewState::Dismissed, "dismissed"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: ReviewState = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn review_state_is_terminal() {
        assert!(ReviewState::Addressed.is_terminal());
        assert!(ReviewState::Dismissed.is_terminal());
        assert!(!ReviewState::Draft.is_terminal());
        assert!(!ReviewState::Submitted.is_terminal());
    }

    #[test]
    fn review_comment_status_is_terminal() {
        assert!(ReviewCommentStatus::Addressed.is_terminal());
        assert!(ReviewCommentStatus::WontFix.is_terminal());
        assert!(!ReviewCommentStatus::Open.is_terminal());
    }

    #[test]
    fn review_state_from_str_invalid() {
        let err = "pending".parse::<ReviewState>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid review state: 'pending' (expected draft, submitted, addressed, or dismissed)"
        );
    }

    #[test]
    fn review_state_yaml_round_trip() {
        let variants = [
            (ReviewState::Draft, "draft"),
            (ReviewState::Submitted, "submitted"),
            (ReviewState::Addressed, "addressed"),
            (ReviewState::Dismissed, "dismissed"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: ReviewState = from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn verdict_display_from_str_round_trip() {
        let variants = [
            (Verdict::Approve, "approve"),
            (Verdict::RequestChanges, "request-changes"),
            (Verdict::Comment, "comment"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Verdict = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn verdict_from_str_invalid() {
        let err = "reject".parse::<Verdict>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid verdict: 'reject' (expected approve, request-changes, or comment)"
        );
    }

    #[test]
    fn verdict_yaml_round_trip() {
        let variants = [
            (Verdict::Approve, "approve"),
            (Verdict::RequestChanges, "request-changes"),
            (Verdict::Comment, "comment"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: Verdict = from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn review_comment_status_display_from_str_round_trip() {
        let variants = [
            (ReviewCommentStatus::Open, "open"),
            (ReviewCommentStatus::Addressed, "addressed"),
            (ReviewCommentStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: ReviewCommentStatus = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn review_comment_status_from_str_invalid() {
        let err = "resolved".parse::<ReviewCommentStatus>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid review comment status: 'resolved' (expected open, addressed, or wont-fix)"
        );
    }

    #[test]
    fn review_comment_status_yaml_round_trip() {
        let variants = [
            (ReviewCommentStatus::Open, "open"),
            (ReviewCommentStatus::Addressed, "addressed"),
            (ReviewCommentStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: ReviewCommentStatus = from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn comment_doc_round_trip() {
        let yaml = "kind: phase\nstem: phase-1-design\n";
        let doc: CommentDoc = from_str(yaml).unwrap();
        assert_eq!(doc.kind, CommentDocKind::Phase);
        assert_eq!(doc.stem, "phase-1-design");
        let serialized = to_string(&doc).unwrap();
        let parsed: CommentDoc = from_str(&serialized).unwrap();
        assert_eq!(parsed, doc);
    }

    #[test]
    fn anchor_text_quote_round_trip() {
        let anchor = Anchor::TextQuote {
            quote: "## Acceptance Criteria".to_string(),
            prefix: "right?\n\n".to_string(),
            suffix: "\n\n- [ ] Criterion".to_string(),
        };
        let yaml = to_string(&anchor).unwrap();
        assert!(yaml.contains("anchor_type: text-quote"));
        assert!(yaml.contains("quote:"));
        assert!(yaml.contains("prefix:"));
        assert!(yaml.contains("suffix:"));
        let parsed: Anchor = from_str(&yaml).unwrap();
        assert_eq!(parsed, anchor);
    }

    #[test]
    fn anchor_unknown_type_preserves_raw_yaml() {
        let yaml = "anchor_type: heading-path\nstart: 3\nend: 7\nextra: keep-me\n";
        let parsed: Anchor = from_str(yaml).unwrap();
        match &parsed {
            Anchor::Unknown { anchor_type, raw } => {
                assert_eq!(anchor_type, "heading-path");
                assert_eq!(
                    raw.get("anchor_type").and_then(serde_json::Value::as_str),
                    Some("heading-path")
                );
                assert_eq!(
                    raw.get("start").and_then(serde_json::Value::as_i64),
                    Some(3)
                );
                assert_eq!(raw.get("end").and_then(serde_json::Value::as_i64), Some(7));
                assert_eq!(
                    raw.get("extra").and_then(serde_json::Value::as_str),
                    Some("keep-me")
                );
            }
            other => panic!("expected Anchor::Unknown, got {other:?}"),
        }
        // Serializing an Unknown anchor re-emits the original mapping verbatim.
        let reserialized = to_string(&parsed).unwrap();
        let reparsed: Anchor = from_str(&reserialized).unwrap();
        assert_eq!(reparsed, parsed);
    }

    #[test]
    fn anchor_line_range_round_trip() {
        let anchor = Anchor::LineRange {
            start_line: 3,
            end_line: 4,
            snippet: "third line\nfourth line".to_string(),
        };
        let yaml = to_string(&anchor).unwrap();
        assert!(yaml.contains("anchor_type: line-range"), "{yaml}");
        assert!(yaml.contains("start_line: 3"), "{yaml}");
        assert!(yaml.contains("end_line: 4"), "{yaml}");
        assert_eq!(from_str::<Anchor>(&yaml).unwrap(), anchor);
    }

    #[test]
    fn malformed_line_range_mappings_load_as_unknown_and_round_trip_verbatim() {
        for yaml in [
            // Missing snippet.
            "anchor_type: line-range\nstart_line: 3\nend_line: 4\n",
            // A different (legacy fixture) field shape.
            "anchor_type: line-range\nstart: 3\nend: 7\nextra: keep-me\n",
            // Zero is not a 1-based line.
            "anchor_type: line-range\nstart_line: 0\nend_line: 2\nsnippet: x\n",
            // An inverted range.
            "anchor_type: line-range\nstart_line: 5\nend_line: 3\nsnippet: x\n",
            // A mistyped field.
            "anchor_type: line-range\nstart_line: three\nend_line: 4\nsnippet: x\n",
        ] {
            let parsed: Anchor = from_str(yaml).unwrap();
            match &parsed {
                Anchor::Unknown { anchor_type, raw } => {
                    assert_eq!(anchor_type, "line-range", "{yaml}");
                    let original: serde_json::Value = from_str(yaml).unwrap();
                    assert_eq!(raw, &original, "{yaml}");
                }
                other => panic!("expected Anchor::Unknown for {yaml:?}, got {other:?}"),
            }
            let reserialized = to_string(&parsed).unwrap();
            let original: serde_json::Value = from_str(yaml).unwrap();
            let round: serde_json::Value = from_str(&reserialized).unwrap();
            assert_eq!(round, original, "{yaml}");
        }
    }

    #[test]
    fn line_out_of_range_anchor_state_parses_round_trips_and_degrades() {
        let state: AnchorState = "line-out-of-range".parse().unwrap();
        assert_eq!(state, AnchorState::LineOutOfRange);
        assert!(state.is_degradation());
        let yaml = "id: 1\nstatus: open\nanchor_state: line-out-of-range\nbody: b\n";
        let comment: ReviewComment = from_str(yaml).unwrap();
        assert_eq!(comment.anchor_state, Some(AnchorState::LineOutOfRange));
        let out = to_string(&comment).unwrap();
        assert!(out.contains("anchor_state: line-out-of-range"), "{out}");
    }

    #[test]
    fn anchor_missing_anchor_type_is_error() {
        let yaml = "quote: some text\nprefix: a\nsuffix: b\n";
        let err = from_str::<Anchor>(yaml).unwrap_err();
        assert!(
            err.to_string().contains("anchor_type"),
            "error should mention the missing field, got: {err}"
        );
    }

    #[test]
    fn anchor_non_string_anchor_type_is_type_error_not_missing() {
        let yaml = "anchor_type: 5\nquote: some text\nprefix: a\nsuffix: b\n";
        let err = from_str::<Anchor>(yaml).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("anchor_type must be a string"),
            "error should say the field has the wrong type, got: {msg}"
        );
        assert!(
            !msg.contains("missing field"),
            "a present-but-mistyped field must not be reported as missing, got: {msg}"
        );
    }
}
