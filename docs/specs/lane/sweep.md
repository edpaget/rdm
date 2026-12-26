# Sweeps

A sweep looks for places where existing code breaks a written rule of the project, whether or not anybody is changing that code. The script `rdm-wf-standards-sweep` runs it over some [units](../review/sweep-units.md), each one rule and some files of one module. It returns the breaches that a second agent confirmed, as commands that file them as tasks. The skill `rdm-sweep` starts it, shows what it proposes, and files what the user chooses. The script files nothing itself, because [a person accepts or declines each task](../../decisions/standing-deviations-become-proposed-tasks.md).

What a review of a change does with a breach that was there before is in [old violations](old-violations.md).

## Arguments

[Workflow scripts](engines.md#what-the-caller-supplies) says what every script takes. A sweep also gets:

| Argument | Required | Value |
|---|---|---|
| `units` | Yes | What `rdm guidance units --format json` prints, usually with `--top`, `--max-lines` and `--spread` |
| `knownDeviations` | Yes | What `rdm task list --status all --format json` prints. Entries without `fingerprints` can be left out, and `[]` means that there are none |
| `source` | Yes | The absolute path of a checkout of the source repository |
| `worktreeId` | No | Allows [reproductions](reproductions.md#who-allows-it), and names the worktree they run in |

## What the agents read

One agent, the finder, looks at each unit. It is told one rule and the files to read, in the order of the unit. It reports breaches of that rule in those files and nothing else.

Every agent reads the code and the rules at the `revision` of the units. What the checkout has at the moment makes no difference. An agent that does not find the commit in `source` stops, and its unit has failed.

The script writes the command that reads each of these files, quoted for the shell, so that no file name can add a command of its own. A file with a control character in its name, such as a line break, is given to no agent and stands in `notRead`.

### Rules for new code only

A document can limit its rule to new and changed code, text or documents. [Such a rule](old-violations.md#how-far-a-rule-reaches) reaches the lines that a change adds or edits. A sweep looks at no change, so the rule reaches nothing in it, and its unit is `not-applicable`. A project that wants its old breaches filed takes the limit out of the document.

## How a finding is checked

A finder reports a [`violation`](finding.md#kinds), which reading shows, a `defect`, which only running something shows, or an `observation`. The rule and its document come from the unit. A second agent then checks each violation and each defect:

| Kind | Checked by | Verdicts |
|---|---|---|
| `violation` | Reading the code and the rule, one agent for each unit | `confirmed`, `not-reproduced` |
| `defect` | Running its [reproduction](reproductions.md) in a throwaway worktree | The same, `could-not-run` and `not-behavioral` |

How old a breach is plays no part. What is `confirmed` is proposed. What is `not-reproduced` is only counted.

A sweep needs no [trust model](../review/guidance-documents.md#trust-model), and does not say whether there is one. Without one it proposes the breaches of a rule about security like any others, and the user decides which are filed. When there is one, it can [explain a breach](#what-is-only-reported) like every premise, and that breach is only reported.

A breach whose fingerprint is [known](../plan-data/task-file.md#known-fingerprints) is dropped before anybody checks it, so one that was dismissed is not proposed again. One that a `done` task carries has come back, and is proposed.

### What is only reported

These findings are in `reported`, each with the reason in `why`, and are never proposed:

- an observation, and a claim without the evidence for its kind;
- one that a [premise](verdicts.md#premises) of the project explains;
- one about a file outside the unit, about another rule, or without a symbol;
- one that nobody could check, such as a defect when reproductions are not allowed.

## Proposals

### What becomes one task

One more agent says which confirmed breaches have the same cause, so that one piece of work would fix them. They become one task when they are also of one rule and one kind. Breaches of two rules are never in one task, whatever the agent says.

Breaches with the same fingerprint are always in one task, also when they are of two kinds, because rdm would not create a second task for it.

When that agent fails twice, or its answer does not place each breach once, each breach is a task of its own. `summary` says so.

### A cause in many places

The places of one task have at most 20,000 characters together, so that an agent can repeat the command and a shell takes it. A cause with more becomes several tasks:

- each place stands whole in one of them, with all of its evidence;
- each task has the fingerprints of its own places and no others;
- places with one fingerprint stay together;
- a place that is longer than the limit has a task of its own.

Their titles end in `(part 1 of 3)` and so on, and each body names the other tasks.

### The order of the proposals

A proposal has the highest score among the units its places were found in. The highest score comes first. Equal ones follow the order of the units and of their findings.

### The command

`command` is one `rdm task create`, [formed as for an old violation](old-violations.md#the-command). Its body has the rule with each sentence of it that a place breaks, and for each place the path, the symbol, the code, what is wrong and what the second agent found. For a defect the reproduction follows.

## Result

| Key | Holds |
|---|---|
| `outcome` | `proposals`, `no-proposals`, `nothing-to-sweep`, or `failed` when no unit was read |
| `complete` | True when every given unit was read whole or is `not-applicable`, and every claim was checked |
| `summary` | How many proposals there are, how many of all units were swept, and what was not read |
| `reason` | What is incomplete, or why there was nothing to sweep |
| `revision`, `total` | The commit that was swept, and the number of units in the whole ranking |
| `units` | What became of [each unit](#units) |
| `proposals` | For each: `id`, `score`, `part`, `parts`, `rule`, `slug`, `title`, `fingerprints`, `places` and `command` |
| `reported` | The findings that are [only reported](#what-is-only-reported) |
| `known` | The known fingerprints that were found again, with their tasks |
| `counts` | `found`, `observations`, `known`, `confirmed`, `notReproduced`, `notChecked`, `proposals` |
| `consolidation` | How many breaches became how many groups, and whether the grouping worked |
| `worktreeCleanupScript` | With `worktreeId` alone, and then with every outcome: the command that removes the worktree |

No proposals does not mean that the project keeps its rules. A sweep covers the units it was given, and `total` says how many there are.

### Units

| `status` | Meaning | Also has |
|---|---|---|
| `read` | The finder read every file to the end | |
| `partial` | It left some out, or [was not given them](#what-the-agents-read) | `notRead`: each file and why |
| `not-applicable` | The rule holds [for new code only](#rules-for-new-code-only) | `limit`: the sentence that says so |
| `failed` | There was no answer, also when asked once more, or no file that an agent can be given | `error` |

## Refusals

Each is an error that begins with `standards-sweep:`, and no agent has started. [The binary, the project and the efforts](engines.md#refused-arguments) are refused as by every script, under this name.

| Message | Cause |
|---|---|
| `units must be the object that … prints (<what is wrong>)` | `units` is missing, or is not that output |
| `unit <n> (<rule> in <module>) has <n> files …` | The unit is over [the limit of files](../review/sweep-units.md#parts-of-a-module). `--max-lines` cuts it into parts |
| `knownDeviations must be the array that "rdm task list --status all --format json" prints …` | It is missing, or is not that output |
| `source must be the absolute path of a checkout …` | It is missing or relative. `git rev-parse --show-toplevel` prints it |
| `worktreeId must be 1 to 64 lowercase letters, digits and "-" …` | The id has another form |
