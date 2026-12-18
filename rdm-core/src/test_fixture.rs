//! Frontmatter types and kinds for core's generic tests: stand-ins that
//! are no kind rdm declares, so those tests do not change when a kind moves
//! to its owner.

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
        crate::frontmatter::struct_fields::<Self>()
    }
}

/// The base registry and three kinds no rdm extension declares, for tests
/// over a referring document:
///
/// - `ticket`: one layout, `projects/{project}/tickets/{ticket}.md`,
///   referred to by `slug`;
/// - `step`: a two-segment ID, `{shelf}/{step}`, stored at
///   `projects/{project}/shelves/{shelf}/{step}.md` and archived under
///   `projects/{project}/archive/shelves/`;
/// - `note`: `projects/{project}/notes/{note}.md`, referred to by `id`,
///   whose `comments` are its numbered parts (`comment`, `#c<n>`).
pub(crate) fn fixture_kinds() -> &'static crate::kind::KindRegistry {
    use crate::kind::{KindHooks, KindRegistry, KindSpec, Layout, Parts, Roles};
    use crate::vocabulary::ACTIVE;

    /// A kind named `name` with ID `id`, stored under `layouts`, referred
    /// to by `ref_keys`, with `parts`.
    fn spec(
        name: &'static str,
        id: &'static str,
        layouts: &'static [Layout],
        ref_keys: &'static [&'static str],
        parts: Option<Parts>,
    ) -> KindSpec {
        KindSpec {
            name,
            id,
            layouts,
            aliases: &[],
            roles: Roles {
                ref_keys,
                ..Roles::default()
            },
            references: &[],
            view_check: None,
            hooks: KindHooks::NONE,
            parts,
        }
    }

    static KINDS: std::sync::LazyLock<KindRegistry> = std::sync::LazyLock::new(|| {
        let mut kinds = crate::vocabulary::base_registry().clone();
        for spec in [
            spec(
                "ticket",
                "{ticket}",
                &[Layout {
                    name: ACTIVE,
                    template: "projects/{project}/tickets/{ticket}.md",
                }],
                &["slug"],
                None,
            ),
            spec(
                "step",
                "{shelf}/{step}",
                &[
                    Layout {
                        name: ACTIVE,
                        template: "projects/{project}/shelves/{shelf}/{step}.md",
                    },
                    Layout {
                        name: crate::vocabulary::ARCHIVE,
                        template: "projects/{project}/archive/shelves/{shelf}/{step}.md",
                    },
                ],
                &[],
                None,
            ),
            spec(
                "note",
                "{note}",
                &[Layout {
                    name: ACTIVE,
                    template: "projects/{project}/notes/{note}.md",
                }],
                &["id"],
                Some(Parts {
                    field: "comments",
                    name: "comment",
                    number: "id",
                    body: "body",
                    fragment: Some("c"),
                }),
            ),
        ] {
            kinds
                .register(spec)
                .expect("the fixture kinds are well formed");
        }
        kinds
    });
    &KINDS
}
