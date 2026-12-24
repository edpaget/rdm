# Each Codex judgment is a fresh `codex exec`

| | |
|---|---|
| **Decided** | 2026-09-15 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/codex-orchestration-spike.md` |
|  | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/codex-orchestration-evidence.json` |

## Decision

When rdm has Codex judge something, a Node program starts `codex exec` once for each judgment, with no memory of earlier calls. That parent program runs every command that writes plan data. [Codex runtime](../codex-runtime.md#operations-and-ownership) describes what it runs and with which permissions.

## Why

An experiment ran the real review and estimate logic through `codex exec`, with Codex CLI 0.154.0. It found a planted defect, checked each finding in a separate process, and wrote two estimates through rdm.

- **Fresh processes** keep the agent that checks a finding from having seen how it was found.
- **Writes by the parent** can be checked as a whole before the first one is made, and can be stopped when the outcome is uncertain.
- **The command line** was the smallest change to tooling that already ran on Node.

**A limit it found.** `codex exec` started from inside a sandboxed Codex session could not initialize ("Operation not permitted") until the person at the host approved it. The approved process kept its own sandbox. An agent running in Codex cannot start a review without that approval.

The experiment tried one model at one effort. It makes no claim about cost or speed next to Claude.

## Rejected

- **The Codex SDK.**
- **A client of our own for the Codex app server.**

Both were compared from their documentation and neither was tried. Neither was needed for judgments that ask a person nothing.

## What would reopen this

A production run that has to ask a person for approval while it judges. That is what the app server is for.
