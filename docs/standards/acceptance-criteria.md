---
title: Acceptance criteria
kind: practice
stages: [plan, review]
reviewers: [ac, acceptance-criteria, confirmation]
---

### PRINCIPLE-15 — Acceptance Criteria Are Satisfiable from the Artifacts

Acceptance criteria never require a future human-driven run outside the work unit. Everything needed to verify the criterion is either (a) the code, tests, or documentation the work produces, or (b) something already in the repo before the work starts.

#### Why

An AC that requires a human to follow steps after the work lands is a hidden acceptance gate, not a way to verify completion. It delays signoff and is easy to forget. If an AC requires manual verification, the work isn't done.
