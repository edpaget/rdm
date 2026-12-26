---
title: Workflows and skills
kind: architecture
stages: [plan, implement, review]
scope: [".claude/{agents,skills,workflows}/**", ".agents/skills/**", "plugins/rdm/**", "rdm-ext-agent-config/src/templates/**"]
reviewers: [correctness, architecture, architectural-fit]
---

A workflow is a script the Claude Code Workflow tool runs. A skill is prose an agent follows. What the shipped scripts take and return is in [their specs](../specs/lane/engines.md).

### LANE-1 — A workflow script is deterministic, and shared logic lives once

A script reads no clock and uses no randomness: no `Date.now()`, no `Math.random()`. The same input gives the same agent calls and the same output.

Logic that more than one script needs, or that a test drives, lives once in `.claude/workflows/lib/*.mjs`. The workflow runtime cannot `import` or `require` a module, so a generator copies the logic into each script: see [`GEN-1`](generated-files.md#gen-1--a-generated-file-is-never-edited-by-hand).

#### Why

A stopped run resumes from cached agent results, and a cached result is reused only when the same call is made again. Tests also compare the output of two runs. A second copy of the logic, kept by hand, would drift from the first.

### LANE-2 — A shipped file assumes nothing about this repository

A shipped file names no fixed binary path and no project name. Both reach it as arguments, or are filled in when `rdm agent-config` emits it.

The shipped files are the templates in `rdm-ext-agent-config/src/templates/`, the plugin tree `plugins/rdm/` and the workflow scripts, which are shipped as they stand in `.claude/workflows/`. The local copies in `.claude/skills/` and `.agents/skills/` are not shipped: they are this repository's own, and name its binary or its project on purpose.

A shipped file names a document of this repository by its whole web address, or not at all, because other projects do not have it. The rule binds new and changed text.

#### Why

These files run in other people's projects, where a path or name from this one fails, or reaches the wrong plan data.

### LANE-3 — Headless fan-out is a workflow, the rest is a skill

A unit of work is a workflow when all of these hold:

- **It runs many agents at once,** over a set whose size comes from the data, such as findings or phases. A few steps that could also run at once are no such set.
- **It is mechanism, not policy.** Its procedure is fixed. When to stop, retry or ask, and what to tell the user, is policy.
- **It asks nobody in the middle.** Handing its result to a person at the end does not make it a skill.
- **The same input gives the same agent calls** ([`LANE-1`](#lane-1--a-workflow-script-is-deterministic-and-shared-logic-lives-once)).
- **It can be tested without a model.** Where only the judgment of an agent is worth testing, a script gains nothing.

The review pipeline, a sweep of existing code, rating the phases of a roadmap and a grooming pass over the backlog are workflows. Everything else is a skill, also a sequence of a few steps that runs unattended, [such as the drive through a roadmap](../decisions/drivers-are-skills.md).

`workflow()` nests one level: a script may start another, and that one may start none. pi does not have it at all. Work that needs more belongs in a skill.

#### Why

Policy changes often and is cheap to change in prose. In a script, each change costs a generator run and new tests. Fan-out is what the workflow runtime is good at, and prose is not.

### LANE-4 — A script's name, arguments and calls keep one form

- **Name.** The script `rdm-wf-<name>.js` declares that name as `meta.name`, and `meta` is a plain literal. Files in `lib/` have no prefix.
- **Arguments** are read and refused before the first agent starts. A message begins with `<name>:`.
- **Missing data** that the caller has to supply stops the run, and the message names the command that prints it. No agent fetches it.
- **Writes** are returned as commands for the caller to run.
- **Options of `agent()`** are `label`, `phase`, `schema`, `model` and `effort`, and no others. `effort` is passed only when there is one.
- **An agent that returns nothing has failed.** It is never read as an empty result.

Some existing scripts break this rule. It binds new and changed code.

#### Why

A script and a skill stand in one list, where [the prefix tells them apart](../decisions/engine-names-keep-their-prefix.md). A call that is refused at the start costs nothing, and one that fails after the agents ran costs all of them. [Only agents that judge](../decisions/workflows-hold-only-judging-agents.md) belong in a script, so reading and writing is the caller's.

pi runs the same scripts and [fails on an option it does not know](../decisions/a-wrong-setting-fails-the-call.md). Claude Code accepts an effort that does not exist and runs at another. When a model does not exist, it returns nothing for the agent: read as "no findings", that would approve a change nobody looked at.
