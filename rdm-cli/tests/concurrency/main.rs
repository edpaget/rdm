//! Session identity, scoped commits and the concurrency races, driven through
//! real, separate `rdm` processes against per-test temp plan repos: rung-2
//! leases and rung-3 derivation ([`session_identity`]), the changeset journal
//! under concurrent writers ([`journal_race`]), content-checked flushes,
//! commits and deletes ([`lost_update`]), a pull beside other processes
//! ([`pull`]), and session-scoped commit/status/discard ([`scoped_commit`]).
//!
//! Rust owns every fixture, spawn, barrier release, wait, assertion and
//! teardown ([`support`]); `sh` appears only as the modelled process topology.
//! All but [`pull`] were ported from four retired shell harnesses (session identity, scoped commit,
//! lost update and the journal truncation race); see
//! `docs/test-migration-inventory.md` § 9.

#[macro_use]
#[path = "../common/workflow_support.rs"]
mod workflow_support;

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/plan_fixture.rs"]
mod plan_fixture;

mod journal_race;
mod lost_update;
mod pull;
mod scoped_commit;
mod session_identity;
mod support;
