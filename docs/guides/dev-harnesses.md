# Dev harnesses

How to run the checks that need more than `cargo nextest run`, and how to accept a change in what rdm prints.

- Emacs package suite: `cargo nextest run -p rdm-cli --test emacs_package` byte-compiles `editors/emacs/*.el` with warnings as errors, runs checkdoc over them (any diagnostic fails the pass), and runs the ERT suite (`editors/emacs/test/*-test.el`, via `editors/emacs/test/run.el`) in a child `emacs -Q --batch` against a seeded fixture plan; it skips with a notice when no `emacs` is on `PATH` (or `$RDM_EMACS`). The suite includes a recipe load test: it copies the documented straight recipe's file set (every `editors/emacs/*.el` but `rdm-dev.el`) into a temp directory, generates its autoloads and runs an autoloaded command in a child `emacs -Q`. A second pass runs with the soft dependencies (evil, magit, consult, embark, markdown-mode) loaded when `RDM_EMACS_INIT_DIR` names an init directory: build one once by copying `editors/emacs/test/ci-init/init.el` into an empty directory `DIR` and running `emacs --batch --init-directory DIR -l DIR/init.el` (needs network). `RDM_EMACS_REQUIRED=1` turns both skips into failures, as the CI `emacs` job does; that job runs on Emacs 31.1 (required) and an Emacs snapshot (allowed to fail). User-facing docs: [Emacs package](emacs.md).
- Rendered-listing observer: `bash scripts/observe-workflow-listing.sh` — NON-hermetic (needs the `claude` CLI): captures the real skill/slash-command listing from a fresh `claude -p` rooted here and asserts the `rdm-wf-` engine-prefix contract against it. Run it deliberately when engine names change; it is not CI-run. See `docs/workflow-schemas.md` § "Observing the rendered listing".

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

## Stopping rdm at a chosen point

A test of two rdm processes needs one of them to wait at a point it passes in less than a millisecond. Set one of these variables to the path of a file. rdm stops at that point until the file exists, and for 60 seconds at most:

| Variable | rdm stops |
|---|---|
| `RDM_HARNESS_FLUSH_BARRIER` | Before a command that has read its documents takes the lock to write them |
| `RDM_HARNESS_APPEND_BARRIER` | After its files are written, before they are recorded in the changeset. It holds the lock of the plan repo |
| `RDM_HARNESS_JOURNAL_BARRIER` | Before a commit, `rdm discard` or `rdm session discard` records what has left the changeset |
| `RDM_HARNESS_COMPACT_BARRIER` | Before `rdm session gc` or `rdm session discard` replaces a journal. It keeps other processes from adding to it |
| `RDM_HARNESS_PULL_BARRIER` | Before a pull changes its first file. It holds the lock of the plan repo |

When rdm has stopped, it creates `<file>.parked`, so a test can wait for that instead of for some time. A variable that is not set, or empty, does nothing.

These are for tests of rdm and are no part of what it promises its users. No spec describes them, and this table is their only description.

## Which checks run where

The commit hook is `hk.pkl`. The verify column is this repository's own [verify command](../specs/review/verify-gate.md), which runs once for each phase or task. Landing runs its checks again on the rebased branch.

| Check | Commit | Verify | Landing | CI (`ci.yml`) |
|---|---|---|---|---|
| `cargo fmt --check` | Yes | Yes | Yes | Yes |
| Clippy, warnings denied | Workspace, all targets | Without `--all-targets`, so not test code | Workspace, all targets | Workspace, all targets |
| Tests | Every crate except `rdm-cli` and `rdm-devtools` | Full suite | Full suite | Full suite |
| Doctests | No | No | Yes | Yes |
| `shellcheck`, `shfmt` | Staged scripts | All scripts | Not in its list | All scripts |
| Feature-matrix `cargo check` | No | Yes | Not in its list | Yes |
| Feature-matrix tests, release build | No | No | Not in its list | Yes |
| `cargo deny check` | No | Yes | Not in its list | Yes |

A check of the commit hook runs only when a file it covers is staged. CI runs its column as the jobs `lint` (formatting, clippy, the shell checks, the feature matrix and `cargo deny check`), `test` (the full suite and the doctests) and `release-build`, side by side. The Emacs package has a job of its own, `emacs`.

The slow checks are [kept out of the hook on purpose](../decisions/slow-checks-stay-out-of-the-commit-hook.md).

## Exceptions to `cargo nextest run`

`cargo nextest run` is the contributor acceptance command. The checks it does not run are:

- `cargo test --doc --workspace`: nextest does not run doctests; landing and CI run it, the commit hook does not. See [which checks run where](#which-checks-run-where).
- Live observations that need a real client and report non-execution distinctly: `scripts/observe-plugin-install.sh`, `scripts/observe-workflow-listing.sh`, `rdm-smoke codex-coexistence` (the ignored `codex_coexistence_live` test), and the opt-in Codex spike runner.
- Non-test gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `shellcheck`, `shfmt`, the feature-matrix `cargo check`s, the release build and `cargo deny check`.
- A deliberate `#[ignore]` writer, not a regression: `rdm-ext-agent-config`'s `regenerate_raw_skills_baseline`.

No check looks at a whole run for leaked worktrees, dependence on your git configuration, or writes to the real repository. Each test's own fixture keeps it away from them, so a new test must use one.
