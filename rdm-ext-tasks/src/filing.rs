//! Filing a deviation once: a task is created only when no task of the
//! project that is not `done` carries one of its fingerprints already.
//!
//! [`create_task`](crate::ops::create_task) creates a task without looking;
//! `task.create` comes here when it is given fingerprints.

use rdm_core::document::Document;
use rdm_kernel::store::Store;

use crate::error::{Error, Result};
use crate::model::{Task, TaskStatus};
use crate::ops::{CreateTask, create_task_with};

/// A task that carries some of the given fingerprints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carrier {
    /// The task's slug.
    pub slug: String,
    /// Its title.
    pub title: String,
    /// Its status.
    pub status: TaskStatus,
    /// The given fingerprints it carries, in the order they were given.
    pub fingerprints: Vec<String>,
}

/// What [`file_task`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum Filing {
    /// No fingerprint was known, and a task was created with all of them.
    Created {
        /// The new task.
        doc: Box<Document<Task>>,
        /// The `done` tasks that carry one of the fingerprints, in slug
        /// order.
        earlier: Vec<Carrier>,
    },
    /// At least one fingerprint was known, and nothing was written.
    Exists {
        /// The tasks that are not `done` and carry one, in slug order.
        carriers: Vec<Carrier>,
        /// The fingerprints a carrier has, in the order they were given.
        known: Vec<String>,
        /// The others, in the order they were given.
        unknown: Vec<String>,
    },
}

/// Creates the task `req` describes with `fingerprints`, unless a task of
/// the project that is not `done` carries one of them.
///
/// A fingerprint is compared exactly, and one given twice counts once. A
/// match is looked for before the slug is checked, so the same call made
/// again succeeds again. With no fingerprints nothing can match, and the
/// task is created as [`create_task`](crate::ops::create_task) does.
///
/// # Errors
///
/// [`Error::BlankFingerprint`] if a fingerprint is empty or only
/// whitespace. As [`list_tasks`](crate::io::list_tasks): the project does
/// not exist, or one of its tasks cannot be read, which could be the one
/// that carries the fingerprint. As
/// [`create_task`](crate::ops::create_task) when no fingerprint is known:
/// the slug is taken, or the task cannot be written.
pub fn file_task(
    store: &mut impl Store,
    req: CreateTask<'_>,
    fingerprints: Vec<String>,
) -> Result<Filing> {
    if fingerprints.iter().any(|given| given.trim().is_empty()) {
        return Err(Error::BlankFingerprint);
    }
    let mut given: Vec<String> = Vec::new();
    for fingerprint in fingerprints {
        if !given.contains(&fingerprint) {
            given.push(fingerprint);
        }
    }

    let mut carriers = Vec::new();
    let mut earlier = Vec::new();
    for (slug, doc) in crate::io::list_tasks(store, req.project)? {
        let task = doc.frontmatter;
        let own = task.fingerprints.unwrap_or_default();
        let carried: Vec<String> = given.iter().filter(|g| own.contains(g)).cloned().collect();
        if carried.is_empty() {
            continue;
        }
        // docs/specs/plan-data/task-file.md#known-fingerprints
        // `wont-fix` counts as carrying, which is what makes a dismissal last.
        let found = if task.status == TaskStatus::Done {
            &mut earlier
        } else {
            &mut carriers
        };
        found.push(Carrier {
            slug,
            title: task.title,
            status: task.status,
            fingerprints: carried,
        });
    }

    if carriers.is_empty() {
        let given = (!given.is_empty()).then_some(given);
        let doc = Box::new(create_task_with(store, req, given)?);
        return Ok(Filing::Created { doc, earlier });
    }
    let (known, unknown) = given
        .into_iter()
        .partition(|g| carriers.iter().any(|task| task.fingerprints.contains(g)));
    Ok(Filing::Exists {
        carriers,
        known,
        unknown,
    })
}
