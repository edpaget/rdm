//! The plan kind's typed view: the frontmatter of an implementation-plan
//! file ([`Plan`]) and its status ([`PlanStatus`]).

use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;
use rdm_core::document::DeclaredKeys;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ParseError;
use serde::{Deserialize, Serialize};

/// Lifecycle status of an implementation [`Plan`] document.
///
/// A plan starts `draft`. It is never set directly by a status flag: it is
/// **derived from reviews** — submitting a review on `plan/<slug>` with
/// verdict `approve` marks it `approved`, `request-changes` marks it
/// `changes-requested`, and creating a later plan whose `supersedes` names
/// it marks it `superseded`. `superseded` is terminal and is never
/// downgraded by a later verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanStatus {
    /// Written but not yet reviewed.
    Draft,
    /// A review on this plan was submitted with verdict `approve`.
    Approved,
    /// A review on this plan was submitted with verdict `request-changes`.
    ChangesRequested,
    /// A later plan named this one in its `supersedes` field. Terminal.
    Superseded,
}

impl PlanStatus {
    /// Returns `true` for terminal states (`Superseded` only).
    ///
    /// A superseded plan is closed for good: a later review verdict never
    /// downgrades it back to `approved`/`changes-requested`. Mirrors
    /// the tasks extension's `TaskStatus::is_terminal` and
    /// the roadmaps extension's `PhaseStatus::is_terminal`.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, PlanStatus::Superseded)
    }
}

impl fmt::Display for PlanStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanStatus::Draft => write!(f, "draft"),
            PlanStatus::Approved => write!(f, "approved"),
            PlanStatus::ChangesRequested => write!(f, "changes-requested"),
            PlanStatus::Superseded => write!(f, "superseded"),
        }
    }
}

impl FromStr for PlanStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "draft" => Ok(PlanStatus::Draft),
            "approved" => Ok(PlanStatus::Approved),
            "changes-requested" => Ok(PlanStatus::ChangesRequested),
            "superseded" => Ok(PlanStatus::Superseded),
            other => Err(ParseError::new(
                "plan status",
                other,
                "draft, approved, changes-requested, or superseded",
            )),
        }
    }
}

/// Frontmatter for an implementation-plan file.
///
/// A plan is a first-class document describing how one phase or task will
/// be implemented, so it can be reviewed with anchored comments, superseded
/// by a later attempt, and linked from the item it implements. It lives at
/// `projects/<project>/plans/<slug>.md`.
///
/// `implements` is required and names exactly one phase or task;
/// `supersedes`, when present, names the earlier plan this one replaces.
/// Both round-trip through the shared `rdm:` item-reference grammar (see
/// [`item_ref_uri`](rdm_core::model::item_ref_uri)). Neither is validated at parse time — a plan whose target
/// was renamed or deleted still loads, mirroring [`ReviewTarget`](rdm_core::model::ReviewTarget)'s
/// dangling-target policy. Existence is checked when a plan is *created*,
/// by the operations layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Project this plan belongs to.
    pub project: String,
    /// Plan slug identifier (matches the file stem).
    pub plan: String,
    /// Human-readable title.
    pub title: String,
    /// The phase or task this plan implements. Exactly one target.
    #[serde(with = "rdm_core::model::item_ref_uri")]
    pub implements: ItemRef,
    /// The earlier plan this one replaces, if any.
    #[serde(
        default,
        with = "rdm_core::model::item_ref_uri::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub supersedes: Option<ItemRef>,
    /// Current status, derived from reviews rather than set directly.
    pub status: PlanStatus,
    /// Date the plan was created.
    #[serde(deserialize_with = "rdm_core::model::calendar_date::deserialize")]
    pub created: Date,
    /// Date the plan was last modified.
    #[serde(deserialize_with = "rdm_core::model::calendar_date::deserialize")]
    pub updated: Date,
}

impl DeclaredKeys for Plan {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}
