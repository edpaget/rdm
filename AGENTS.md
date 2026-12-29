# Working on rdm

rdm is a Rust CLI and server for roadmaps, phases and tasks. This repository is the tool. The plans, those for rdm's own development too, are in a separate git repository, the plan repo. "Zero-dependency" means that users need only the binary. Cargo dependencies are fine.

## Run the rdm that you build

**Never run an installed `rdm`.** Run the build of the checkout that you are editing, as `"$RDM_BIN" <command>`:

```bash
cargo build                                # first, and after each change to rdm's source
export RDM_BIN="$PWD/target/debug/rdm"     # again in each worktree
```

`.mise.toml` sets `RDM_BIN` to the checkout in which the session began, which is wrong in a worktree. An export may not last until your next command. `scripts/rdm-dev.sh` can stand in for the binary: it builds before each command, and needs `RDM_ROOT` and `RDM_SESSION`.

## Reach the plan repo only through rdm

**Do not read, search, list or change files under `$RDM_ROOT`,** with any tool. Everything goes through `"$RDM_BIN"`. If it cannot do what you need, that is a bug to fix in rdm.

- `"$RDM_BIN" agent-config agents-md --project rdm` prints how to use the commands.
- `rdm commit` commits what your session changed in the plan repo. Do not use `rdm commit --all` or `rdm discard --force`: other sessions work there too.
- Setting an item to `reviewed` needs an approved plan and review. [The override](docs/specs/review/gate-settings.md#the-override) is for people.

## Before you change something

Print the rules for the paths you will change, and follow them:

```bash
"$RDM_BIN" guidance show --stage implement --path <path> --project rdm
```

They are the documents in [`docs/standards/`](docs/standards/README.md). Some files are generated: [change the source and run its generator](docs/standards/generated-files.md). [`docs/README.md`](docs/README.md) leads to everything else.

The phases of a roadmap share [one worktree](docs/specs/review/worktrees.md#one-worktree-per-roadmap). `"$RDM_BIN" worktree add <roadmap>` makes it, or prints the path of the one that is there. Look at the work already in it before you edit.

## Tests and checks

Write a failing test first. In a new clone, run `mise install` and `git config core.hooksPath .githooks`. Before a review or a merge, these pass:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run
cargo test --doc --workspace
cargo deny check
shellcheck $(git ls-files '*.sh')
shfmt -d $(git ls-files '*.sh')
```

`.github/workflows/ci.yml` decides what has to pass. [Which checks run where](docs/guides/dev-harnesses.md#which-checks-run-where) lists the rest.

## Commits

Use Conventional Commits, with the `CHANGELOG.md` entry in the same commit when users notice the change ([the rule](docs/standards/commits.md)). Others may work in the same checkout: stage only your own files, and leave the rest as it is. Merge to `main` [only when you are asked to land](docs/specs/review/landing.md).

## Your own tools

[Changing the lane](docs/guides/changing-the-lane.md) says which skills and workflow scripts run here, and [Codex setup](docs/guides/codex-support.md#working-on-rdm-with-codex) what Codex needs. This file is loaded into every agent, so what concerns one agent or one topic goes into `docs/`.
