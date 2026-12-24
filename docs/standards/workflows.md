---
title: Workflows and skills
kind: architecture
stages: [plan, implement, review]
scope: [".claude/{agents,skills,workflows}/**", ".agents/skills/**", "plugins/rdm/**", "rdm-ext-agent-config/src/templates/**"]
reviewers: [correctness, architecture, architectural-fit]
---

A workflow is a script the Claude Code Workflow tool runs. A skill is prose an agent follows. [The `.claude/workflows/` convention](../workflow-schemas.md#the-claudeworkflows-convention) says how scripts are named and laid out.

### LANE-1 — A workflow script is deterministic, and shared logic lives once

A script reads no clock and uses no randomness: no `Date.now()`, no `Math.random()`. The same input gives the same agent calls and the same output.

Logic that more than one script needs, or that a test drives, lives once in `.claude/workflows/lib/*.mjs`. The workflow runtime cannot `import` or `require` a module, so a generator copies the logic into each script: see [`GEN-1`](generated-files.md#gen-1--a-generated-file-is-never-edited-by-hand).

#### Why

A stopped run resumes from cached agent results, and a cached result is reused only when the same call is made again. Tests also compare the output of two runs. A second copy of the logic, kept by hand, would drift from the first.

### LANE-2 — A shipped file assumes nothing about this repository

A shipped file names no fixed binary path and no project name. Both reach it as arguments, or are filled in when `rdm agent-config` emits it.

The shipped files are the templates in `rdm-ext-agent-config/src/templates/`, the plugin tree `plugins/rdm/` and the workflow scripts, which are shipped as they stand in `.claude/workflows/`. The local copies in `.claude/skills/` and `.agents/skills/` are not shipped: they are this repository's own, and name its binary or its project on purpose.

Some shipped skills link documents of this repository, which other projects do not have. The rule binds new and changed text.

#### Why

These files run in other people's projects, where a path or name from this one fails, or reaches the wrong plan data.

### LANE-3 — Headless fan-out is a workflow, the rest is a skill

- **A workflow** runs many agents at once over a set of items, by a fixed procedure, with no person in the middle: the review pipeline, rating the phases of a roadmap, a grooming pass over the backlog.
- **A skill** holds policy, such as when to stop, retry or ask, and anything with a person in the loop. A sequence of a few steps that is mostly policy is a skill too, even when it runs unattended.

[The rule](../workflow-vs-prose-boundary.md#the-rule) gives the criteria in full.

#### Why

Policy changes often and is cheap to change in prose. In a script, each change costs a generator run and new tests. Fan-out is what the workflow runtime is good at, and prose is not.
