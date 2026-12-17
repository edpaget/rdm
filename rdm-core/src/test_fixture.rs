//! A frontmatter type for core's generic document and frontmatter tests:
//! a stand-in that is no kind core declares, so those tests do not change
//! when a kind moves to its owner.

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
        crate::frontmatter::struct_fields::<Self>()
    }
}
