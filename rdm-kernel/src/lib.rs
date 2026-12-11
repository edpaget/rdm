#![warn(missing_docs)]
//! rdm-kernel: the document kernel rdm is built on.
//!
//! The kernel holds mechanism, never domain: the storage traits and their
//! in-memory backend, the per-session changeset journal and lease
//! machinery, and the advisory file lock. It names no domain kind and
//! depends on no other rdm crate; the kinds rdm ships, and every rule about
//! them, live in `rdm-core`, which builds on this crate.

/// The kernel's error type.
pub mod error;
/// A best-effort, age-bounded advisory file lock, shared by the store's flush
/// precondition and the scoped-commit path.
pub mod lock;
/// Session identity and the per-session changeset journal.
pub mod session;
/// Storage abstraction: the store traits, store-relative paths and an
/// in-memory backend.
pub mod store;

pub use error::{Error, Result};
pub use lock::AdvisoryLock;
pub use session::{SessionId, SessionPaths};
pub use store::{MemoryStore, RelPath, Store, VersionedStore};
