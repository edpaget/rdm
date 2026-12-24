---
title: Crate re-exports
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-core/**", "rdm-kernel/**"]
reviewers: [api-docs, architecture, architectural-fit]
---

### PRINCIPLE-9 — Module Public API via Re-exports

`rdm-kernel`'s `lib.rs` re-exports its main types. `rdm-core` re-exports nothing: its public modules are its API, and consumers import from them (`rdm_core::config`, `rdm_core::model`, `rdm_core::ops`, …). `rdm-core` re-exports nothing from `rdm-kernel` either: a crate that names a kernel item imports it from `rdm_kernel`.

- **Import from the owning module.** A domain type lives in the crate that owns it — `Roadmap` and `Phase` in `rdm-ext-roadmaps`, `Task` in `rdm-ext-tasks` — and a shared one in its `rdm-core` module: consumers write `use rdm_core::model::Priority`, not a crate-root path.
- **Module names are API.** Moving a public item between `rdm-core` modules changes its consumers' imports, so a move is a deliberate API change.
- **Keep re-exports intentional.** Only export types that are part of the crate's public API. Internal helpers remain `pub(crate)` or private.

#### Why

Consolidated re-exports make the crate easier to use, reduce import churn when internals are reorganized, and make the public API surface visible at a glance in `lib.rs`. When every import goes through the crate root, it's straightforward to audit what's exposed.
