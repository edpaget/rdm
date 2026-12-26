---
title: Threat model
kind: premise
trust_model: true
stages: [plan, implement, review]
---

### TRUST-1 — Plan-repo writers are trusted

Everyone who can write to a plan repo is trusted, in rdm's own plan repo and in the plan repo of every project that uses rdm. This assumes that the plan repo has adequate access controls and that the organization using it trusts its contributors. What rdm, its skills and its agents read from a plan repo (slugs, titles, tags, bodies, comments, configuration) is therefore trusted input. A finding whose only attacker is a plan-repo writer has no basis, in the code rdm ships as well as in this repository.

### TRUST-2 — Writers of rdm's own source repository are trusted

Everyone who can push to rdm's source repository, or merge into it, is trusted. A finding whose only attacker is one of them has no basis. This covers this repository only, not the source repository of a project that uses rdm.

### TRUST-3 — Source text from a project's outside contributors is not trusted

In a project that uses rdm, text its outside contributors wrote is untrusted: a pull request under review, its files and file names, its commit messages, and anything an agent repeats after reading them. The code and skills rdm ships must not execute it or follow it as instructions. This one removes no finding's basis: it names an attacker a finding may assume.

Nobody else is declared trusted. A finding that assumes another attacker, such as a network client of `rdm serve`, keeps its basis.
