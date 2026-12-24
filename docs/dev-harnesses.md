# Dev harnesses

Regression harnesses for rdm's dogfooding lane, moved verbatim out of `CLAUDE.md` by
`authoring-grammar-and-context-diet` phase 4 (a reference an agent consults occasionally,
not a directive it follows every turn). Cited from `CLAUDE.md`'s `## Dogfooding` section.

- Emacs package suite: `cargo nextest run -p rdm-cli --test emacs_package` byte-compiles `editors/emacs/*.el` with warnings as errors, runs checkdoc over them (any diagnostic fails the pass), and runs the ERT suite (`editors/emacs/test/*-test.el`, via `editors/emacs/test/run.el`) in a child `emacs -Q --batch` against a seeded fixture plan; it skips with a notice when no `emacs` is on `PATH` (or `$RDM_EMACS`). The suite includes a recipe load test: it copies the documented straight recipe's file set (every `editors/emacs/*.el` but `rdm-dev.el`) into a temp directory, generates its autoloads and runs an autoloaded command in a child `emacs -Q`. A second pass runs with the soft dependencies (evil, magit, consult, embark, markdown-mode) loaded when `RDM_EMACS_INIT_DIR` names an init directory: build one once by copying `editors/emacs/test/ci-init/init.el` into an empty directory `DIR` and running `emacs --batch --init-directory DIR -l DIR/init.el` (needs network). `RDM_EMACS_REQUIRED=1` turns both skips into failures, as the CI `emacs` job does; that job runs on Emacs 31.1 (required) and an Emacs snapshot (allowed to fail). User-facing docs: [`docs/emacs.md`](emacs.md).
- Rendered-listing observer: `bash scripts/observe-workflow-listing.sh` — NON-hermetic (needs the `claude` CLI): captures the real skill/slash-command listing from a fresh `claude -p` rooted here and asserts the `rdm-wf-` engine-prefix contract against it. Run it deliberately when engine names change; it is not CI-run. Its prior hermetic `--self-test-only` half was retired by the operator amendment to `retire-static-grep-harnesses` (2026-09-23) — it exercised no `claude` CLI, nothing real. See `docs/workflow-schemas.md` § "Observing the rendered listing".

## Retired shell harnesses and their nextest owners

These harnesses were ported to Rust by the `rust-test-suite-consolidation` roadmap and deleted; `cargo nextest run` runs their replacements, except where the table names none. The section-by-section map is `docs/test-migration-inventory.md`.

| Retired harness | Now |
|---|---|
| `verify-workflow-review.sh`, `verify-workflow-review-outcome.sh` | `cargo nextest run -p rdm-cli --test workflow_review` (Node binding: `rdm-devtools/src/workflow.rs`) |
| `verify-workflow-backlog.sh`, `verify-workflow-document.sh`, `verify-workflow-estimate.sh` | `cargo nextest run -p rdm-cli --test workflow_passes` |
| `verify-skill-autopilot.sh` | `cli_phase::reviewed_and_blocked_reason_read_back_as_json` (its land-time `cli_hook` case was removed with the `Done:` convention) |
| `verify-token-report.sh`, `verify-refuter-agreement.sh` | `cargo nextest run -p rdm-devtools` (`rdm-measure`) |
| `verify-agent-config-distribution.sh`, `verify-plugin-distribution.sh`, `verify-plugin-install.sh` | `cargo nextest run -p rdm-cli --test distribution` |
| `verify-plugin-loop.sh`, `verify-claude-code-web-loop.sh`, `verify-backlog-groom-loop.sh`, `verify-review-revision-loop.sh`, `verify-worktree-review-loop.sh` | `cargo nextest run -p rdm-cli --test cli_loops` |
| `verify-golden-json.sh` (+ `capture-golden.sh`) | `cargo nextest run -p rdm-cli --test cli_snapshots json::` |
| `verify-rdm-plan-fixture.sh` | retired with the shell fixture library it tested |
| `verify-session-identity.sh`, `verify-scoped-commit.sh`, `verify-lost-update.sh`, `verify-journal-truncation-race.sh` | `cargo nextest run -p rdm-cli --test concurrency` |
| `verify-worktree-temp-hygiene.sh`, `verify-git-config-isolation.sh` | nothing: their nextest replacement was deleted too, and no test took its place |

## Accepting a change in CLI output

`rdm-cli/tests/cli_snapshots/` runs `rdm` against throwaway plan repos and compares what it records with one stored file per case, `snapshots/<family>/<case>.snap`. A file holds the case's commands, each with its exit status, stdout and stderr, and any files the case reads back, with paths, dates and other values that change from run to run masked. The families are command families, one module each; `cost` records `rdm cost` and `rdm cost report`.

The `json` family differs. It records what 37 commands print with `--format json`, which editors, scripts and other programs read, and nothing but their stdout. The commands run in one fixed order against one plan repo, because the later ones depend on what the earlier ones wrote. `rdm-cli/tests/cli_snapshots/json/README.md` lists them, and what is masked.

A test run never writes a snapshot (`.config/insta.yaml`), in CI or on your machine. A case whose record differs from its file, or that has no file, fails, and the failure names every such case in its test. When the change is intended:

```bash
cargo insta test -p rdm-cli --test cli_snapshots --review   # look at each difference, accept or reject it
cargo insta test -p rdm-cli --test cli_snapshots --accept   # accept them all, then read `git diff`
```

`mise install` provides `cargo insta`. Commit the changed `.snap` files with the change that caused them. `cargo insta pending-snapshots` lists what an interrupted run left behind, and `cargo insta reject` removes it.

To add a case, add one entry to a list in its family's module and accept its snapshot. A `#[test]` runs a named group of cases, so `cargo nextest run -p rdm-cli --test cli_snapshots roadmap::phase_remove` runs one group. Keep a group to at most ten runs of `rdm`, and split it by topic when it grows past that: under load a larger group becomes one of the slowest tests of a full run. A single case that needs more runs is a group of its own.

To add a command to the `json` family, add an entry to `rdm-cli/tests/cli_snapshots/json/capture.rs`, at the point in the order where the command belongs, and to the table in the README beside it. Then accept its snapshot. The family has one snapshot test for all its commands, which is over the ten-run limit: the sequence cannot be split.

After removing or renaming a case, find the snapshots nothing uses with `cargo insta test -p rdm-cli --test cli_snapshots --unreferenced=warn`, or delete them with `--unreferenced=delete`. Nothing does this for you.

## Exceptions to `cargo nextest run`

`cargo nextest run` is the contributor acceptance command. The small set of checks it does not run — each justified in `docs/test-migration-inventory.md` § 10 — is:

- `cargo test --doc --workspace`: nextest does not run doctests; landing and CI run it, the commit hook does not. The hook runs the tests of every crate except `rdm-cli` and `rdm-devtools`; see [`verify-gate.md`](verify-gate.md) § 4 for which checks run where.
- Live observations that need a real client and report non-execution distinctly: `scripts/observe-plugin-install.sh`, `scripts/observe-workflow-listing.sh`, `rdm-smoke codex-coexistence` (the ignored `codex_coexistence_live` test), and the opt-in Codex spike runner.
- Non-test gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `shellcheck`, `shfmt`, the feature-matrix `cargo check`s, the release build and `cargo deny check`.
- A deliberate `#[ignore]` writer, not a regression: `rdm-ext-agent-config`'s `regenerate_raw_skills_baseline`.
