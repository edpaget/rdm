//! The history of one document of any kind, with the change each commit made
//! to its text: what the kernel's `doc.history` answers.
//!
//! An entry is one commit, and shows the document as it was after it in
//! whichever of its kind's layouts held it, as `doc.get` reads it at that
//! revision. The change it made is against the next older entry, so the
//! diffs of a history, applied oldest to newest, give its newest text.

use std::io::ErrorKind;

use rdm_kernel::history::{StoredDoc, commits, stored_at};
use rdm_kernel::kind::DocRef;
use rdm_kernel::store::Revision;
use rdm_kernel::{Doc, Store};
use serde_json::{Value, json};

use crate::dispatch::in_document;
use crate::error::Error;
use crate::extension::{ErrorClass, ExtensionError};
use crate::host_api::Host;
use crate::kernel_ops::doc_json;
use crate::store_port::HostStore;
use crate::text_diff::unified;

/// The most revisions one page holds.
const PAGE_REVISIONS: usize = 20;

/// The most bytes of diff one page holds, unless its first diff alone is
/// larger.
const PAGE_DIFF_BYTES: usize = 1024 * 1024;

/// A page of `doc`'s history in project `project`, newest first, from the
/// newest commit or, with `before`, from the one next older than it. `None`
/// when there is no such document and no commit ever had one.
///
/// # Errors
///
/// A document reference its kind has no path for and a `before` that is none
/// of the document's commits are invalid input; a store without history is
/// not found; or what reading the store fails with.
pub(crate) fn read(
    host: &mut dyn Host,
    project: &str,
    doc: &DocRef,
    before: Option<&str>,
) -> Result<Option<Value>, ExtensionError> {
    let store = HostStore::new(host);
    let kinds = store.host_ref().kinds();
    if kinds.layout_paths(doc, project).is_none() {
        return Err(Error::InvalidDocRef { doc: doc.label() }.into());
    }
    let head = store.host_ref().head()?;
    let mut commits = commits(kinds, &store, project, doc)?;
    commits.reverse();
    let stored_at = |sha: &str| stored_at(kinds, &store, project, doc, sha);

    let now = Working::read(&store, project, doc)?;
    if commits.is_empty() && matches!(now, Working::Absent) {
        return Ok(None);
    }
    let listed = match before {
        None => &commits[..],
        Some(before) => match commits.iter().position(|commit| commit.sha == before) {
            Some(at) => &commits[at + 1..],
            None => return Err(unknown_revision(doc, before)),
        },
    };

    let mut entries: Vec<Value> = Vec::new();
    let mut size = 0;
    let mut stored = match listed.first() {
        Some(commit) => stored_at(&commit.sha)?,
        None => None,
    };
    for (at, commit) in listed.iter().enumerate().take(PAGE_REVISIONS) {
        let older = match listed.get(at + 1) {
            Some(older) => stored_at(&older.sha)?,
            None => None,
        };
        let diff = unified(text(older.as_ref()), text(stored.as_ref()));
        if at > 0 && size + diff.len() > PAGE_DIFF_BYTES {
            break;
        }
        size += diff.len();
        entries.push(entry(
            store.host_ref(),
            doc,
            commit,
            older.as_ref(),
            stored.as_ref(),
            diff,
        ));
        stored = older;
    }
    let next = (entries.len() < listed.len())
        .then(|| entries.last().map(|last| last["sha"].clone()))
        .flatten();
    let uncommitted = now.differs_from(stored_at(&head)?.as_ref());
    Ok(Some(json!({
        "kind": doc.kind(),
        "id": doc.id(),
        "path": now.path(),
        "uncommitted": uncommitted,
        "revisions": entries,
        "next": next,
    })))
}

/// The text of a document that may not be there: then none at all.
fn text(stored: Option<&StoredDoc>) -> &str {
    stored.map_or("", |stored| &stored.text)
}

/// The entry of `commit`, which left the document as `stored` where the
/// next older one had left it as `older`.
fn entry(
    host: &dyn Host,
    doc: &DocRef,
    commit: &Revision,
    older: Option<&StoredDoc>,
    stored: Option<&StoredDoc>,
    diff: String,
) -> Value {
    let mut entry = json!({
        "sha": commit.sha,
        "committed_at": commit.committed_at,
        "summary": commit.summary,
        "path": stored.map(|stored| stored.path.as_str()),
        "diff": diff,
    });
    if let Some(stored) = stored {
        if let Some(older) = older.filter(|older| older.path != stored.path) {
            entry["moved_from"] = json!(older.path.as_str());
        }
        if let Err(err) = shown(host, doc, stored) {
            entry["problem"] = json!(err.message);
        }
    }
    entry
}

/// Whether `doc.get` can show `stored`, and why not when it cannot.
fn shown(host: &dyn Host, doc: &DocRef, stored: &StoredDoc) -> Result<(), ExtensionError> {
    let content = Doc::parse(&stored.text).map_err(in_document(&stored.path))?;
    doc_json(host, doc, stored.path.as_str(), &content).map(drop)
}

/// The refusal of a `before` that is none of the commits of `doc`.
fn unknown_revision(doc: &DocRef, before: &str) -> ExtensionError {
    ExtensionError::new(
        "kernel.unknown-revision",
        format!(
            "`{before}` is no commit of the history of {} — `before` takes the full id of one it \
             lists, as `next` gives it",
            doc.label()
        ),
        ErrorClass::InvalidInput,
    )
}

/// The document as it is now, committed or not.
enum Working {
    /// There is none.
    Absent,
    /// It is stored.
    Text(StoredDoc),
    /// It is stored at this path, and is not UTF-8.
    NotText(rdm_kernel::store::RelPath),
}

impl Working {
    /// The document now. A file deleted since it was located is absent.
    ///
    /// # Errors
    ///
    /// Any other failure to read it.
    fn read(
        store: &HostStore<'_>,
        project: &str,
        doc: &DocRef,
    ) -> Result<Working, rdm_kernel::Error> {
        let Some(path) = store.host_ref().kinds().locate(store, doc, project) else {
            return Ok(Working::Absent);
        };
        match store.read(&path) {
            Ok(text) => Ok(Working::Text(StoredDoc { path, text })),
            Err(rdm_kernel::Error::Io(err)) if err.kind() == ErrorKind::NotFound => {
                Ok(Working::Absent)
            }
            Err(rdm_kernel::Error::Io(err)) if err.kind() == ErrorKind::InvalidData => {
                Ok(Working::NotText(path))
            }
            Err(err) => Err(err),
        }
    }

    /// Where it is, if it is stored.
    fn path(&self) -> Option<&str> {
        match self {
            Working::Absent => None,
            Working::Text(stored) => Some(stored.path.as_str()),
            Working::NotText(path) => Some(path.as_str()),
        }
    }

    /// Whether it is stored elsewhere or otherwise than `committed`.
    ///
    /// A committed text that was not UTF-8 is read with a replacement
    /// character for each bad sequence, so such a file is taken for the
    /// committed one when that has any: the two cannot be told apart.
    fn differs_from(&self, committed: Option<&StoredDoc>) -> bool {
        match (self, committed) {
            (Working::Absent, committed) => committed.is_some(),
            (_, None) => true,
            (Working::Text(stored), Some(committed)) => stored != committed,
            (Working::NotText(path), Some(committed)) => {
                *path != committed.path || !committed.text.contains(char::REPLACEMENT_CHARACTER)
            }
        }
    }
}
