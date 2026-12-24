---
title: What gets built
kind: practice
stages: [plan, implement, review]
reviewers: [architecture, scope, architectural-fit]
---

### PRINCIPLE-16 — Nothing Is Built for the rdm Repo Alone

If it isn't shipped in the same unit of work, it isn't built. This applies to features the repo uses but does not ship: dogfood-only workflows, unpublished skill or agent definitions, and autonomous-lane engines. **Tests, generators, and CI verification harnesses that exercise the shipped code are not covered by this rule.**

#### Why

Dogfood-only work rots into hardcoded forks that diverge from the shipped path. Building twice — once for internal use and once for distribution — is a recipe for drift. Ship early, use what's shipped, and iterate on one codebase.
