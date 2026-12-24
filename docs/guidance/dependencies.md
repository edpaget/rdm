---
title: Workspace dependencies
kind: architecture
stages: [plan, implement, review]
scope: ["Cargo.toml", "Cargo.lock", "deny.toml", "rdm-*/Cargo.toml"]
---

### PRINCIPLE-12 — Workspace Dependency Management

All crate dependencies are declared in the workspace root `Cargo.toml` under `[workspace.dependencies]`. Individual crates reference them with `dep.workspace = true`.

- **Versions are pinned once.** A dependency's version appears in exactly one place — the workspace root. Individual crates inherit it. This prevents version skew between `rdm-core`, `rdm-cli`, and `rdm-server`.
- **Features are specified at the usage site.** If only one crate needs `serde/derive`, that crate activates the feature. The workspace root declares the base dependency; crates add features as needed.
- **Optional dependencies use feature flags.** If `rdm-server` becomes optional for CLI-only users, it is gated behind a cargo feature flag. Users who don't need the server skip its dependency tree entirely.
- **First-party extensions are cargo features of the binary crate.** Each built-in extension crate is an optional dependency of `rdm-cli` behind its own feature (`ext-tasks`, `ext-projects`, `ext-search`, `ext-plans`, `ext-runs`, `ext-links`, `ext-roadmaps`, `ext-reviews`, `ext-agent-config`, `ext-models`, `ext-gates`, `ext-worktrees`, `ext-web`, `ext-guidance`, `ext-citations`, `ext-agents`), each on by default, so the default build is still one binary with nothing to install.

#### Why

Centralized dependency management prevents the "works on my crate" problem where two crates in the same workspace use different versions of the same library. It also makes dependency auditing (`cargo deny`) straightforward — there's one place to check.
