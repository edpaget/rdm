//! Tag inventory: which tags are in use across a project, and how many items
//! carry each one.
//!
//! This is a read-only sensor — it never writes. The scan is the kernel's,
//! [`tags::tag_counts`], over the [`TASK`] and [`ROADMAP`] kinds; this module
//! chooses those kinds and shapes the result. Scope decisions, made
//! deliberately rather than by accident:
//!
//! - **Roadmaps and tasks only.** Phase tags are *not* counted, nor are the
//!   tags of plans, reviews or runs. A later phase could extend the scan
//!   behind a flag.
//! - **Archived roadmaps are excluded**, because the kernel reads only a
//!   kind's primary layout, never the archive.
//! - **Every task status is counted**, including terminal (`done`,
//!   `wont-fix`) and `blocked` ones. This is an inventory of tags in use, not
//!   an active-work view — a deliberate divergence from the backlog report
//!   ([`crate::backlog`]), which filters to active tasks.
//! - **Every tag is counted alike.** A tag a workflow treats as reserved by
//!   convention (`depends-unlanded`, say) is a real tag in use and is not
//!   special-cased or filtered.
//! - **Tag strings are compared verbatim.** No case folding and no trimming:
//!   `CLI` and `cli` are two distinct tags. Normalizing here would silently
//!   misreport the user's data.

use serde::Serialize;

use rdm_core::error::{Error, Result};
use rdm_core::vocabulary::{ROADMAP, TASK};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::store::Store;
use rdm_kernel::tags;

/// One tag in use, with the number of items carrying it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagCount {
    /// The tag, verbatim as written in the documents' frontmatter.
    pub tag: String,
    /// Total number of items (roadmaps + tasks) carrying this tag.
    pub count: usize,
    /// Number of roadmaps carrying this tag.
    pub roadmaps: usize,
    /// Number of tasks carrying this tag.
    pub tasks: usize,
}

/// Lists every tag in use across `project`'s roadmaps and tasks, with counts,
/// reading each through its kind in `kinds`.
///
/// A tag listed more than once within a single document's frontmatter is
/// counted once for that document. The returned vec is sorted by `count`
/// descending, ties broken by `tag` ascending — a deterministic,
/// most-used-first order that callers and tests may rely on.
///
/// See the [module docs](self) for what is and is not scanned.
///
/// # Errors
///
/// Returns [`rdm_core::error::Error::ProjectNotFound`] if `project` does not
/// exist. Propagates [`rdm_core::error::Error::Io`] from the underlying
/// directory/file reads, and
/// [`rdm_core::error::Error::FrontmatterMissing`] /
/// [`rdm_core::error::Error::FrontmatterParse`] from malformed documents rather
/// than silently skipping them.
pub fn tag_list(kinds: &KindRegistry, store: &impl Store, project: &str) -> Result<Vec<TagCount>> {
    // An unknown project fails before any document is read.
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(Error::ProjectNotFound(project.to_string()));
    }
    // Tasks first, as they always were read, so the first malformed
    // document reported is the same one.
    let used = tags::tag_counts(kinds, store, project, &[TASK, ROADMAP])?;
    Ok(used
        .into_iter()
        .map(|used| TagCount {
            count: used.count,
            roadmaps: used.of_kind(ROADMAP),
            tasks: used.of_kind(TASK),
            tag: used.tag,
        })
        .collect())
}
