---
title: Testing
kind: practice
stages: [plan, implement, review]
reviewers: [tests, confirmation, architectural-fit]
---

### PRINCIPLE-4 — Tests Observe Behavior; Be Honest About Gaps

Every behavior a test can observe must be covered by automated tests. A test runs the code and observes what it does. Tests never assert that a string is present in or absent from a source, template, prose, or `CHANGELOG.md` file — planted-mutation self-tests do not make such a check evidence of behavior. Regenerating a generated artifact and comparing it to a committed copy is not a text check. A test that breaks on a correct refactor is a defect.

When behavior cannot be exercised (a model following a prompt, the real Claude host runtime, a live account), state the gap where the item's review will see it — e.g. "verified by dogfooding" or "not covered" — rather than writing a vacuous test.

- **Follow TDD.** Write a failing test first, then the minimum code to make it pass, then refactor.
- **Unit tests live next to the code.** Use `#[cfg(test)] mod tests` in the same file. Test internal logic through the module's public interface.
- **Core tests use `MemoryStore`.** Since core's plan-data path is I/O-free, tests of it run against the in-memory `Store` implementation. This makes tests fast, deterministic, and free of filesystem setup/cleanup. No mocking — `MemoryStore` is a real `Store` implementation, not a mock. The PRINCIPLE-1 direct-I/O carve-outs are the exception, and necessarily so: they test against a `TempDir`, because real filesystem behavior — an interrupted lock holder, a stale lease, a partially written journal — is the thing under test.
- **Integration tests use real artifacts.** CLI integration tests spawn the compiled binary with `assert_cmd`, write to a `TempDir`, and assert on stdout/stderr with `predicates`. Server integration tests start a real TCP listener and make HTTP requests with `reqwest`. These tests exercise the full stack including real filesystem I/O through `FsStore`/`GitStore`.
- **Doctests are encouraged for public API.** Examples in `///` doc comments are compiled and run by `cargo test`. They serve as both documentation and regression tests.

#### Why

Tests are the primary defense against regressions. A test that asserts file text in lieu of exercising behavior is vacuous — it confirms the test exists, not that the code works. Core's `Store` abstraction lets unit tests run entirely in-memory — fast and deterministic — while CLI and server integration tests exercise the real filesystem and HTTP stack to catch I/O bugs. TDD keeps the design testable from the start. When behavior cannot be exercised (e.g., a prompt reaching Claude's host runtime, a live user account), stating the gap is more useful than a cheated test — it is an actionable record of what the item's review must cover outside automated tests.

### PRINCIPLE-14 — No Guards Verifying Something Else Is Still True

A gate that only confirms a value already fetched or a guard keeping hand-written prose in sync with code is a form of vacuous test. Two specific shapes are banned.

- **One:** a second read across an agent boundary to confirm a value already fetched elsewhere. The value was authoritative at the first read. A concurrent change will expose the gap in the same way whether the check exists or not — it is pretense of protection rather than the real thing.
- **Two:** a guard that keeps hand-written prose (comments, documentation, type annotations) in sync with code. Stale prose is accepted and the project learns from practice; a defect that results from it is a real bug and belongs in the backlog as a task, not hidden in a test.
- **Exception:** regenerating a generated artifact (e.g. a skill template, a plugin tree, golden JSON snapshots in `rdm-cli/tests/cli_snapshots/snapshots/json/`) and comparing it to the committed copy is **not** this pattern. The regeneration runs the generator function — exercising behavior per PRINCIPLE-4 — and the comparison is the assertion, not the guard. A `--check` drift gate is valid.

#### Why

Guards that re-read a value betray a false premise — that a second read is cheaper or more reliable than the first. Hand-written-prose guards are pretense that stale docs are worse than a brittle test; the test breaks on every refactor that doesn't touch the prose, and the prod bug happens anyway. Learning from defects (including documentation defects) is the right response; encoding the prose state in a test is not.

### TEST-1 — Regression tests run under `cargo nextest run`

`cargo nextest run` runs every regression test. Doctests are the exception, and run with `cargo test --doc --workspace`. There are no new shell test harnesses: a test that needs Node, Emacs or another program starts it from Rust.

#### Why

One command tells a contributor whether the change works. A harness beside it is forgotten, and repeats the setup and the reporting that the Rust tests already have.

### TEST-2 — Tests pass on Linux and macOS, and touch only their own repositories

A test creates the temporary repositories it needs and touches no other: not this repository, not the plan repo of the person who runs it.

#### Why

CI runs on Linux and much development happens on macOS, where tools such as `sed` behave differently. A test that reaches a real repository can destroy work, or pass only on one machine.

### TEST-3 — The prose of a skill is not tested

No test asserts what a skill says or runs an agent to see whether it obeys. The files generated from a skill's source are tested: they are generated again and compared, as [`GEN-1`](generated-files.md#gen-1--a-generated-file-is-never-edited-by-hand) needs.

#### Why

A check of the wording breaks when the wording improves, and says nothing about what an agent does with it. Using the skills shows that. A stale generated copy is a real defect that a comparison finds.
