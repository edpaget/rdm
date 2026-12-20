//! Frontmatter types for core's generic tests: stand-ins that are no kind
//! rdm declares, so those tests do not change when a kind moves to its
//! owner.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::document::DeclaredKeys;
use crate::model::Priority;

/// The fixture's status, in kebab-case like every kind's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum TicketStatus {
    Open,
    InProgress,
    NeedsReview,
    Reviewed,
    Done,
    Blocked,
    WontFix,
}

/// A ticket's frontmatter: the keys in the order it writes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ticket {
    pub project: String,
    pub title: String,
    pub status: TicketStatus,
    pub priority: Priority,
    pub created: NaiveDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_reason: Option<String>,
}

impl DeclaredKeys for Ticket {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}

/// A step's status: the seven kebab-case spellings a phase's status has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum StepStatus {
    NotStarted,
    InProgress,
    NeedsReview,
    Reviewed,
    Done,
    Blocked,
    WontFix,
}

/// A step's frontmatter: a phase-shaped stand-in, with the field names and
/// types the generic tests read, in the order it writes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Step {
    pub phase: u32,
    pub title: String,
    pub status: StepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
}

impl DeclaredKeys for Step {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}
