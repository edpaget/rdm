//! When an item last changed, as the read operations of the extensions that
//! own items show it: the date of its last commit under `last_changed`, and
//! `uncommitted` beside it while the item has changes nobody committed.
//!
//! [`Kit::last_changed`] asks the host for any number of documents in one
//! call, [`LastChanged::newest`] makes one answer of several, and
//! [`LastChanged::insert_into`] adds the keys to an operation's output, whose
//! schema [`with_last_changed`](crate::schema::with_last_changed) extends.

use jiff::tz::Offset;
use rdm_host::{ExtensionError, Host, LastChange, LastChanges};
use rdm_kernel::kind::DocRef;
use serde_json::{Value, json};

use crate::Kit;

/// What is known of an item's last change; the default is nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LastChanged {
    /// The day of the last commit, in UTC; `None` when no commit has the item
    /// or nothing is known.
    pub date: Option<jiff::civil::Date>,
    /// Whether the item is known to have changes that are not committed.
    pub uncommitted: bool,
}

impl From<&LastChange> for LastChanged {
    fn from(change: &LastChange) -> LastChanged {
        LastChanged {
            date: change.commit.as_ref().map(|commit| {
                Offset::UTC
                    .to_datetime(commit.committed_at.as_jiff())
                    .date()
            }),
            uncommitted: change.uncommitted,
        }
    }
}

impl LastChanged {
    /// The last change of an item made of several documents: the latest date
    /// of them, uncommitted when any of them is.
    #[must_use]
    pub fn newest(of: impl IntoIterator<Item = LastChanged>) -> LastChanged {
        of.into_iter()
            .fold(LastChanged::default(), |newest, next| LastChanged {
                date: newest.date.max(next.date),
                uncommitted: newest.uncommitted || next.uncommitted,
            })
    }

    /// Adds to `output`, a JSON object describing the item, the keys that are
    /// known: `last_changed` as `YYYY-MM-DD`, and `uncommitted` only when it
    /// is `true`. Any other output is left alone.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_extkit::last_changed::LastChanged;
    /// use serde_json::json;
    ///
    /// let mut task = json!({ "slug": "t" });
    /// LastChanged::default().insert_into(&mut task);
    /// assert_eq!(task, json!({ "slug": "t" }));
    ///
    /// let date = Some("2026-03-02".parse()?);
    /// LastChanged { date, uncommitted: true }.insert_into(&mut task);
    /// assert_eq!(
    ///     task,
    ///     json!({ "slug": "t", "last_changed": "2026-03-02", "uncommitted": true })
    /// );
    /// # Ok::<(), jiff::Error>(())
    /// ```
    pub fn insert_into(&self, output: &mut Value) {
        let Some(output) = output.as_object_mut() else {
            return;
        };
        if let Some(date) = self.date {
            output.insert("last_changed".to_string(), json!(date.to_string()));
        }
        if self.uncommitted {
            output.insert("uncommitted".to_string(), json!(true));
        }
    }
}

impl Kit {
    /// The last change of each of `docs` of `project`, in order, from one
    /// host call.
    ///
    /// All are blank when the host does not know: it keeps no index of the
    /// history, or is still reading it. They are blank too when it fails,
    /// which is recorded as the warning `<ns>.last-changed-unavailable`
    /// rather than returned: an item is shown without its date.
    pub fn last_changed(
        self,
        host: &mut dyn Host,
        project: &str,
        docs: &[DocRef],
    ) -> Vec<LastChanged> {
        let blank = || vec![LastChanged::default(); docs.len()];
        if docs.is_empty() {
            return blank();
        }
        match host.last_changes(project, docs) {
            Ok(LastChanges::Known(changes)) => changes.iter().map(LastChanged::from).collect(),
            Ok(LastChanges::NotIndexed | LastChanges::Reading) => blank(),
            Err(err) => {
                let reason = ExtensionError::from(err).message;
                host.warn(self.warning(
                    "last-changed-unavailable",
                    format!("the dates of the last commits are not known: {reason}"),
                ));
                blank()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rdm_kernel::store::Revision;

    use super::*;

    fn committed(at: &str) -> LastChanged {
        LastChanged::from(&LastChange {
            commit: Some(Revision {
                sha: "a".repeat(40),
                committed_at: at.parse().unwrap(),
                summary: "Change it".to_string(),
            }),
            uncommitted: false,
        })
    }

    fn dated(date: &str) -> LastChanged {
        LastChanged {
            date: Some(date.parse().unwrap()),
            uncommitted: false,
        }
    }

    const MARKED: LastChanged = LastChanged {
        date: None,
        uncommitted: true,
    };

    #[test]
    fn a_commit_s_date_is_its_day_in_utc() {
        assert_eq!(committed("2026-03-01T23:30:00-05:00"), dated("2026-03-02"));
        assert_eq!(committed("2026-03-02T00:30:00+05:00"), dated("2026-03-01"));
        assert_eq!(committed("2026-03-01T12:00:00Z"), dated("2026-03-01"));
    }

    #[test]
    fn what_no_commit_has_is_only_marked() {
        let never = LastChange {
            commit: None,
            uncommitted: true,
        };
        assert_eq!(LastChanged::from(&never), MARKED);
    }

    #[test]
    fn the_newest_has_the_latest_date_and_any_marker() {
        let (old, new) = (dated("2026-03-01"), dated("2026-04-01"));
        let newest = LastChanged::newest([old.clone(), new.clone(), old.clone()]);
        assert_eq!(newest, new);

        let newest = LastChanged::newest([MARKED, old.clone()]);
        assert_eq!(newest.date, old.date);
        assert!(newest.uncommitted);

        assert_eq!(LastChanged::newest([MARKED, MARKED]), MARKED);
        assert_eq!(LastChanged::newest([]), LastChanged::default());
    }

    #[test]
    fn only_what_is_known_is_inserted() {
        let inserted = |changed: &LastChanged| {
            let mut output = json!({});
            changed.insert_into(&mut output);
            output
        };
        assert_eq!(inserted(&LastChanged::default()), json!({}));
        assert_eq!(
            inserted(&dated("2026-03-01")),
            json!({ "last_changed": "2026-03-01" })
        );
        assert_eq!(inserted(&MARKED), json!({ "uncommitted": true }));

        let mut list = json!([]);
        MARKED.insert_into(&mut list);
        assert_eq!(list, json!([]));
    }
}
