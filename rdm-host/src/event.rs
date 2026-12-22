//! Write-path events: what an extension subscribes to, what it is handed,
//! how it answers, and how a subscriber can fail.
//!
//! Every type here is `Serialize + Deserialize`: the same JSON is what an
//! executable extension will be sent and answer with.

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use rdm_kernel::Doc;
use serde::{Deserialize, Serialize};

use crate::context::CallContext;
use crate::extension::ExtensionError;

/// How long a subscriber may take to answer one event before its answer is
/// discarded and counted as [`SubscriberFailure::DeadlineExceeded`]. A host
/// is built with another deadline by
/// [`ExtensionHostBuilder::event_deadline`](crate::registry::ExtensionHostBuilder::event_deadline).
pub const DEFAULT_EVENT_DEADLINE: Duration = Duration::from_secs(10);

/// How long an operation call may take before an executable extension
/// running it is stopped and the call fails with
/// [`Error::DeadlineExceeded`](crate::error::Error::DeadlineExceeded). A
/// host is built with another deadline by
/// [`ExtensionHostBuilder::call_deadline`](crate::registry::ExtensionHostBuilder::call_deadline).
pub const DEFAULT_CALL_DEADLINE: Duration = Duration::from_secs(60);

/// The four write-path events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventName {
    /// One document is about to be staged. Delivered as the write happens,
    /// before it is staged; a subscriber may refuse it.
    PreWrite,
    /// A top-level operation succeeded; its whole changeset is staged and
    /// about to be flushed. A subscriber may refuse it.
    Validate,
    /// A top-level operation's changeset was flushed. Cannot refuse.
    PostWrite,
    /// A commit landed. Cannot refuse.
    PostCommit,
}

impl EventName {
    /// Whether a subscriber's failure refuses the write (`pre-write`,
    /// `validate`) rather than only being reported.
    #[must_use]
    pub fn refuses(self) -> bool {
        matches!(self, EventName::PreWrite | EventName::Validate)
    }

    /// The event's kebab-case name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            EventName::PreWrite => "pre-write",
            EventName::Validate => "validate",
            EventName::PostWrite => "post-write",
            EventName::PostCommit => "post-commit",
        }
    }
}

impl fmt::Display for EventName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How much of each changed document a subscriber is sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventDetail {
    /// References and changed field names only: [`Delta::old`] and
    /// [`Delta::new`] are left out.
    #[default]
    Refs,
    /// The full source text of each document before and after.
    Full,
}

/// One event an extension subscribes to, for the documents of some kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    /// The event.
    pub event: EventName,
    /// The kinds whose documents wake it; at least one.
    pub kinds: Vec<String>,
    /// How much of each document it is sent.
    #[serde(default)]
    pub detail: EventDetail,
}

/// What a subscriber is handed: the event, the call it comes from, and the
/// changed documents of the kinds it subscribed to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// The event.
    pub event: EventName,
    /// The top-level operation whose writes these are; `None` for
    /// `post-commit`, whose commit may span many operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    /// The call's context; for `post-commit`, the committing caller's.
    pub context: CallContext,
    /// The changed documents of the subscribed kinds, in path order (for
    /// `pre-write`, the one document being staged).
    pub changes: Vec<Change>,
    /// The commit's ID, for `post-commit` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// One changed document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Its kind.
    pub kind: String,
    /// Its ID within the kind.
    pub id: String,
    /// The project it belongs to, when its kind's layout names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The kind's layout its path sits in.
    pub layout: String,
    /// Its store-relative path.
    pub path: String,
    /// What changed; `None` for `post-commit`, which names the committed
    /// documents only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<Delta>,
}

/// What changed in one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delta {
    /// Whether it was created, modified or deleted.
    pub action: ChangeAction,
    /// The top-level frontmatter keys whose source text differs, or that
    /// were added or removed, in key order. A side that does not exist or
    /// does not parse counts as having no keys.
    pub changed_fields: Vec<String>,
    /// Whether the body differs.
    pub body_changed: bool,
    /// The source text before, under [`EventDetail::Full`] when it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    /// The source text after, under [`EventDetail::Full`] unless deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
}

/// Whether a document was created, modified or deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeAction {
    /// It did not exist before.
    Created,
    /// It existed before and after, with different content.
    Modified,
    /// It does not exist after.
    Deleted,
}

impl Delta {
    /// The delta from `old` to `new` (`None` where the document does not
    /// exist), with both texts kept; `None` when the two are the same.
    #[must_use]
    pub(crate) fn between(old: Option<&str>, new: Option<&str>) -> Option<Delta> {
        let action = match (old, new) {
            (None, None) => return None,
            (Some(old), Some(new)) if old == new => return None,
            (None, Some(_)) => ChangeAction::Created,
            (Some(_), None) => ChangeAction::Deleted,
            (Some(_), Some(_)) => ChangeAction::Modified,
        };
        let parsed = |text: Option<&str>| {
            text.and_then(|text| Doc::parse(text).ok())
                .map(|doc| {
                    let entries: Vec<(String, String)> = doc
                        .entries()
                        .iter()
                        .map(|entry| (entry.key().to_string(), entry.text().to_string()))
                        .collect();
                    (entries, doc.body().to_string())
                })
                .unwrap_or_default()
        };
        let (old_entries, old_body) = parsed(old);
        let (new_entries, new_body) = parsed(new);
        let keys: BTreeSet<&str> = old_entries
            .iter()
            .chain(&new_entries)
            .map(|(key, _)| key.as_str())
            .collect();
        let texts = |entries: &[(String, String)], key: &str| -> Vec<String> {
            entries
                .iter()
                .filter(|(k, _)| k == key)
                .map(|(_, text)| text.clone())
                .collect()
        };
        let changed_fields = keys
            .into_iter()
            .filter(|key| texts(&old_entries, key) != texts(&new_entries, key))
            .map(str::to_string)
            .collect();
        Some(Delta {
            action,
            changed_fields,
            body_changed: old_body != new_body,
            old: old.map(str::to_string),
            new: new.map(str::to_string),
        })
    }
}

/// A subscriber's answer to an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// The subscriber has no objection.
    Accept,
    /// The subscriber refuses, for these reasons. For `post-write` and
    /// `post-commit`, which cannot refuse, it is reported as a failure.
    Refuse(Vec<Reason>),
}

/// One reason a subscriber refuses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// The document it is about, `<kind>/<id>`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// What is wrong and what to do about it.
    pub message: String,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.doc {
            Some(doc) => write!(f, "{doc}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// How one subscriber failed one event. The host classifies it the same
/// way whatever the transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "failure", rename_all = "kebab-case")]
pub enum SubscriberFailure {
    /// It answered [`Verdict::Refuse`].
    Refused {
        /// Its reasons.
        reasons: Vec<Reason>,
    },
    /// It returned an error.
    Failed(ExtensionError),
    /// It crashed while handling the event. It is unavailable for the rest
    /// of the host's life.
    Crashed {
        /// What the crash said.
        message: String,
    },
    /// It answered after its deadline; the answer was discarded.
    DeadlineExceeded {
        /// The deadline, in milliseconds.
        deadline_ms: u64,
        /// How long it took, in milliseconds.
        elapsed_ms: u64,
    },
    /// It could not be asked: it crashed earlier.
    Unavailable {
        /// Why.
        reason: String,
    },
}

impl fmt::Display for SubscriberFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubscriberFailure::Refused { reasons } if reasons.is_empty() => {
                f.write_str("refused it, giving no reason")
            }
            SubscriberFailure::Refused { reasons } => write!(
                f,
                "refused it: {}",
                reasons
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            SubscriberFailure::Failed(error) => write!(f, "failed: {error}"),
            SubscriberFailure::Crashed { message } => write!(f, "crashed: {message}"),
            SubscriberFailure::DeadlineExceeded {
                deadline_ms,
                elapsed_ms,
            } => write!(
                f,
                "answered after {elapsed_ms} ms, past its {deadline_ms} ms deadline"
            ),
            SubscriberFailure::Unavailable { reason } => write!(f, "is unavailable: {reason}"),
        }
    }
}

/// One subscriber's failure on one event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventFailure {
    /// The subscriber.
    pub extension: String,
    /// The event.
    pub event: EventName,
    /// How it failed.
    pub failure: SubscriberFailure,
}

impl fmt::Display for EventFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "extension `{}` on `{}` {}",
            self.extension, self.event, self.failure
        )?;
        if matches!(
            self.failure,
            SubscriberFailure::Crashed { .. } | SubscriberFailure::Unavailable { .. }
        ) {
            write!(
                f,
                " — it stays unavailable for the rest of this command (under `rdm serve`, of \
                 this request); report it to the extension's maintainer"
            )?;
        }
        Ok(())
    }
}

/// A commit that landed, as [`ExtensionHost::committed`] is told of it.
///
/// [`ExtensionHost::committed`]: crate::registry::ExtensionHost::committed
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitInfo {
    /// The commit's ID in the store's revision vocabulary.
    pub id: String,
    /// The store-relative paths it committed.
    pub paths: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_names_the_action_and_changed_fields() {
        let a = "---\ntitle: A\nstatus: open\n---\nBody.\n";
        let b = "---\ntitle: B\nstatus: open\ntags: [x]\n---\nBody.\n";
        let created = Delta::between(None, Some(a)).unwrap();
        assert_eq!(created.action, ChangeAction::Created);
        assert_eq!(created.changed_fields, ["status", "title"]);
        assert!(created.body_changed);
        let modified = Delta::between(Some(a), Some(b)).unwrap();
        assert_eq!(modified.action, ChangeAction::Modified);
        assert_eq!(modified.changed_fields, ["tags", "title"]);
        assert!(!modified.body_changed);
        let deleted = Delta::between(Some(a), None).unwrap();
        assert_eq!(deleted.action, ChangeAction::Deleted);
        assert_eq!(deleted.new, None);
        assert_eq!(Delta::between(Some(a), Some(a)), None);
        assert_eq!(Delta::between(None, None), None);
    }

    #[test]
    fn an_unparseable_side_has_no_fields() {
        let delta = Delta::between(Some("no frontmatter"), Some("---\ntitle: A\n---\n")).unwrap();
        assert_eq!(delta.changed_fields, ["title"]);
    }

    #[test]
    fn events_round_trip_through_json() {
        let event = Event {
            event: EventName::PreWrite,
            operation: Some("alpha.write".to_string()),
            context: CallContext::new(Some("ed".to_string())),
            changes: vec![Change {
                kind: "widget".to_string(),
                id: "a".to_string(),
                project: Some("p".to_string()),
                layout: "active".to_string(),
                path: "projects/p/widgets/a.md".to_string(),
                delta: Delta::between(None, Some("---\ntitle: A\n---\n")),
            }],
            commit: None,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["event"], "pre-write");
        assert_eq!(json["changes"][0]["delta"]["action"], "created");
        assert_eq!(serde_json::from_value::<Event>(json).unwrap(), event);
        let failure = SubscriberFailure::DeadlineExceeded {
            deadline_ms: 20,
            elapsed_ms: 200,
        };
        let json = serde_json::to_value(&failure).unwrap();
        assert_eq!(json["failure"], "deadline-exceeded");
        assert_eq!(
            serde_json::from_value::<SubscriberFailure>(json).unwrap(),
            failure
        );
        let verdict = Verdict::Refuse(vec![Reason {
            doc: None,
            message: "no".to_string(),
        }]);
        let json = serde_json::to_value(&verdict).unwrap();
        assert_eq!(serde_json::from_value::<Verdict>(json).unwrap(), verdict);
    }

    #[test]
    fn a_failure_names_the_extension_and_event() {
        let failure = EventFailure {
            extension: "guard".to_string(),
            event: EventName::Validate,
            failure: SubscriberFailure::Refused {
                reasons: vec![Reason {
                    doc: Some("widget/a".to_string()),
                    message: "a widget needs an owner".to_string(),
                }],
            },
        };
        assert_eq!(
            failure.to_string(),
            "extension `guard` on `validate` refused it: widget/a: a widget needs an owner"
        );
    }
}
