# Workflow scripts dispatch only agents that judge

| | |
|---|---|
| **Decided** | 2026-09-21 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/mechanical-agent-inventory.md` |

## Decision

An agent started by a workflow script judges something: it finds, checks, merges or rates. No agent of a workflow only fetches, copies or writes.

- **The caller reads and writes.** It has a shell. It passes a workflow short values, such as names, commit ids, paths and lists of titles, and it runs the commands a workflow returns.
- **An agent that needs a document reads it itself,** by the command its prompt names. No document passes from one agent to another through a script.

[Arguments the caller supplies](../workflow-schemas.md#arguments-the-caller-supplies) says what each workflow must be given.

## Why

A script has no shell, so it once used agents to fetch documents and to write results. A model that copies text changes it. Short values survived and documents did not:

| What an agent copied | What happened |
|---|---|
| A plan of 32 kB, read twice to confirm it had not changed | The two copies differed by one newline, twice. Two reviews were aborted, at about 855,000 tokens, with no result |
| The `path` field of a finding | Dropped, so no comment of two reviews was attached to its place in the code |
| A plan of 19,717 characters | Had to be written out again in full by the agent that asked for the review |
| The name of a model tier | Came back as a JSON object once in five times |
| A roadmap of 19,559 characters | Its "Intent" section was lost. Three reviews in a row skipped the check against it and did not say so |

The last one is the worst. A copy that fails loudly costs tokens; one that fails silently costs a check that nobody knows is missing.

**It is not clearly cheaper.** Several reviewers now each run the same command, where one agent used to run it once for about 28,000 tokens. The gain is that a document is read where it is used and never written out again, so these failures cannot happen.

## Rejected

- **A second read to confirm the first.** This is what aborted the two reviews.
- **Checks on what an agent copied.** They were built, and grew with each new failure. The lost section still went unnoticed.
- **An exception for an experiment.** The rule is worth more without one.

## What would reopen this

None was recorded. The decision rests on scripts having no shell and models not copying long text exactly.
