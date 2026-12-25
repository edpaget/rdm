# Rust tests run the shipped JavaScript under Node

| | |
|---|---|
| **Decided** | 2026-09-23 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/test-migration-inventory.md` |
|  | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/codex-test-migration.md` |

## Decision

The workflow scripts and the Codex runtime are JavaScript. Their tests are Rust tests that run the real files in a Node process.

- **Rust holds the test:** the scenario, the replies of the pretended agents, the expected values, the deadlines and the cleanup. An expected value is written out in the test, never worked out again by a copy of the logic.
- **The JavaScript on the test side only carries messages.** It holds no scenario, no expected value and no assertion.
- **A prompt is checked for what is passed through it,** such as a marker the test supplies, and not for its wording.
- **Node missing is a failure,** never a skipped test.
- **No test uses a live model, an account or the user's configuration.**

[Running the scripts under Node](../guides/changing-the-lane.md#running-the-scripts-under-node) says how Node is found.

## Why

Tests that Rust owns run with `cargo nextest run`, the one command that accepts a change, and each has a name of its own.

Node was already needed by other tests and by CI, adds no crate, and belongs to the same family of engines as the program that runs the workflows.

**Pretended agents and live runs show different things.** A test with pretended agents shows that the logic does what it should. It does not show that Claude's or Codex's own program behaves that way, or that a model follows a prompt. A live run shows that once, for one version. So neither replaces the other: a test is not dropped because its agents are pretended, and a live check that did not run is reported as not run. The live checks are listed in [Dev harnesses](../guides/dev-harnesses.md#exceptions-to-cargo-nextest-run).

## Rejected

**A JavaScript engine inside the Rust tests** (`rquickjs` or `boa`):

- each adds a C toolchain or a large engine to every test build;
- each needs its own module loading and handling of promises;
- each differs from the engine the workflows run on, so a missing feature would fail tests of correct code.

The engines were compared from their documentation. None was tried.

## What would reopen this

None was recorded. The decision rests on the workflows running on an engine of Node's family.
