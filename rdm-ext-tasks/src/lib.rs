#![warn(missing_docs)]
//! rdm-ext-tasks: rdm's built-in `tasks` extension, and the task domain it
//! serves.
//!
//! The crate owns tasks' logic: the task operations ([`ops`]: create,
//! update with its transition stamping, close reasons, merge, the fold of a
//! consolidated task, and the list filter), the filing of a deviation once
//! for each of its fingerprints ([`filing`]), their refusals ([`Error`]), and their
//! JSON ([`json`]) and the views of their output ([`display`]).
//!
//! It offers the task commands as host operations — `task.list`,
//! `task.show`, `task.history`, `task.create`, `task.update`, and
//! `task.merge` ([`TasksExtension`]) — over its [`ops`] functions. Each
//! operation runs them over a [`rdm_host::HostStore`], so every read and
//! write goes through the host, and carries the adapter hints and the view
//! from which `rdm task …` is generated: its JSON is the operation's
//! output.
//!
//! Four operations have no command; they are how every other extension
//! reads and writes a task (through `rdm_extkit::items::PlanItems`), never
//! through `rdm_core`:
//!
//! - `task.get` reads one task and nothing else (no implementing plans) —
//!   so a document elsewhere in the project that does not parse cannot fail
//!   the read — and answers its record ([`json::TaskRecordJson`]: the task
//!   with its review stamp).
//! - `task.records` answers every task of a project as a record, sorted by
//!   slug, for the readers that need bodies and stamps (search, the
//!   backlog report, the needs-review queue).
//! - `task.stamp-review` sets a task `needs-review` stamped with a given
//!   SHA and branch, what `rdm review restamp` writes.
//! - `task.fold-into` marks a task done as consolidated into a phase, its
//!   body ending with a pointer there — what `rdm promote --into` writes to
//!   the task once the roadmaps extension has created the phase.
//!
//! No tasks operation calls a `task.*` operation through the host: the
//! extension reads its own kind directly. Nor does it read a roadmap or a
//! phase: promoting a task to a roadmap, and the phase it is consolidated
//! into, are the roadmaps extension's (`roadmap.promote`), which writes
//! the task through `task.fold-into`.
//!
//! The extension declares the `task` kind ([`rdm_host::Extension::kinds`]),
//! and the crate holds its declaration and typed view: the spec
//! [`kind::TASK_KIND`] with its path builder [`kind::task_path`], the
//! frontmatter [`model::Task`] and its [`model::TaskStatus`] (with the
//! status metadata `rdm describe` declares), the readers and writer
//! [`io::load_task`], [`io::load_task_at`], [`io::write_task`] and
//! [`io::list_tasks`], and the error [`Error::TaskNotFound`] those readers
//! raise. A registry knows the kind only once this extension is on its
//! host: `rdm_core::vocabulary::base_registry()` alone does not. What more
//! than one kind uses stays in `rdm-core`: `rdm_core::model::Priority`, the
//! shared field-update vocabulary `rdm_core::ops::update::*`, and
//! `rdm_core::json::PlanRefJson`, which phase output embeds too.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary
//! compiles it in behind its default `ext-tasks` cargo feature.

pub mod display;
pub mod error;
mod extension;
pub mod filing;
pub mod io;
pub mod json;
pub mod kind;
pub mod model;
pub mod ops;

pub use error::{Error, Result};
pub use extension::TasksExtension;
