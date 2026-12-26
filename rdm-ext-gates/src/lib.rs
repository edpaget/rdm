#![warn(missing_docs)]
//! rdm-ext-gates: rdm's built-in `gates` extension, and the `reviewed`
//! transition gate it serves.
//!
//! The crate owns the gate: its rule ([`check_reviewed_gate`]), the
//! decision a write stamps ([`decide`]), its refusals ([`Error`]), and the
//! [`ReviewedGate`] a write is evaluated against, which reads an operator's
//! override from an operation's call context
//! ([`ReviewedGate::from_context`]). See
//! `docs/specs/review/reviewed-gate.md#conditions` and
//! `docs/specs/review/gate-settings.md#the-override`.
//!
//! The gate is reached three ways, all through the same function:
//!
//! - **`gate.check`**, a read-only host operation. `phase.update` and
//!   `task.update` call it with the worktree observation they took before
//!   the write, and stamp its decision in their single write.
//! - **A `validate` subscription on `phase` and `task`.** It is the
//!   fail-closed backstop for any host-run changeset that moves an existing
//!   phase or task into `reviewed`, whoever wrote it: it checks the record
//!   preconditions, and that an override in the call's context is recorded
//!   in the document's `gate_override`.
//! - **Direct calls** by the adapters that do not run through the host:
//!   the `rdm phase update`/`rdm task update` commands and the HTTP
//!   server's `PATCH` handlers.
//!
//! **`gate.approvals`**, a read-only host operation too, gives the change
//! reviews that approve some items by the same rule ([`approvals`]), for an
//! extension that has to know which commits were approved.
//!
//! On every path the gate reads plans through the plans extension's
//! `plan.list` and reviews through the reviews extension's
//! `review.records` — host operations, so it links neither crate.
//!
//! Whether the gate is enabled (`gates.reviewed`) stays resolved in
//! `rdm-core`, which also makes a repo that enables it require this
//! extension: a build without it refuses the repo rather than letting
//! every `reviewed` write through.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary
//! compiles it in behind its default `ext-gates` cargo feature.

pub mod error;
mod extension;
pub mod gate;
mod validate;

pub use error::{Error, Result};
pub use extension::GatesExtension;
pub use gate::{
    FollowUpChainProblem, GATE_OVERRIDE, GateDecision, GateOverrideRequest, ReviewedGate,
    approvals, check_reviewed_gate, decide, ungated,
};
