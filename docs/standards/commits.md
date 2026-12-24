---
title: Commits and the changelog
kind: practice
stages: [plan, implement, review]
reviewers: [changelog, architecture, architectural-fit]
---

### PRINCIPLE-13 — Conventional Commits and Changelogs

Every commit follows the [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) format. Every user-facing change gets a changelog entry.

- **Commit format: `type(scope): description`.** Types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`. The scope is the crate without its `rdm-` prefix (`core`, `cli`, `ext-tasks`) or the area (`workflows`, `review`, `emacs`, `deps`). A cross-cutting change omits it.
- **Changelog follows Keep a Changelog.** An `[Unreleased]` section collects pending changes. Categories: Added, Changed, Deprecated, Removed, Fixed, Security. Entries move to a versioned section on release.
- **The entry lands in the same commit as the change.** A user-facing change and its changelog entry are one commit — entries are never deferred to a follow-up or batched at release time.
- **Commits tell *why*, not *what*.** The diff shows what changed. The commit message explains the motivation.
- **Entries describe changes from a user's perspective.** What can users now do? What was fixed? Describe outcomes, not implementation details.
- **No test, harness, or CI step may assert on `CHANGELOG.md`.** Never assert that `[Unreleased]` contains a word, names a file, or describes a feature; never assert it is co-staged with a code change; never write a planted-mutation self-test over the changelog body. Release automation moves the whole `[Unreleased]` body into a versioned section, so any such check goes red on `main` the moment a release lands. The changelog rule is enforced by review, not by a gate. Assert on the code or the emitted artifact, never on the prose describing it.

#### Why

Structured commits enable automated changelog generation, semantic versioning, and bisect-friendly history. A developer reading `git log` can quickly understand the intent behind each change without reading the diff. Entries are kept current by review and developer discipline. A test over changelog prose goes red on `main` the moment a release moves `[Unreleased]` into a versioned section, blocking the release — the very failure this rule exists to prevent.
