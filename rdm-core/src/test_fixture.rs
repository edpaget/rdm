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

/// Core's kinds and a `ticket` kind — one layout,
/// `projects/{project}/tickets/{ticket}.md`, referred to by `slug` — that no
/// rdm extension declares: what tests over a referring document name it by.
pub(crate) fn kinds_with_ticket() -> &'static crate::kind::KindRegistry {
    use crate::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    static KINDS: std::sync::LazyLock<KindRegistry> = std::sync::LazyLock::new(|| {
        let mut kinds = crate::builtin_kinds::builtin().clone();
        kinds
            .register(KindSpec {
                name: "ticket",
                id: "{ticket}",
                layouts: &[Layout {
                    name: crate::builtin_kinds::ACTIVE,
                    template: "projects/{project}/tickets/{ticket}.md",
                }],
                aliases: &[],
                roles: Roles {
                    ref_keys: &["slug"],
                    ..Roles::default()
                },
                references: &[],
                view_check: None,
                hooks: KindHooks::NONE,
                parts: None,
            })
            .expect("the ticket kind is well formed");
        kinds
    });
    &KINDS
}
