---
title: Threat model
kind: premise
trust_model: true
stages: [plan, implement, review]
---

Who this project trusts. A reviewer still reports a finding whose only attacker is trusted here, but it does not block the work. Declare someone trusted only when that is what you want.

### TRUST-1 — Plan-repo writers are trusted

Everyone who can write to this project's plan repo is trusted. This assumes that the plan repo has adequate access controls. Delete this section if that is not so.

### TRUST-2 — Source text from outside contributors is not trusted

Code, file names and commit messages from people without write access to this repository, such as a pull request under review, are untrusted input. This removes no finding's basis: it names an attacker a finding may assume.

Nobody else is trusted. To trust someone else, add a section headed `### TRUST-3 — <who> are trusted` that says why.
