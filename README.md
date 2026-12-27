<p align="center">
  <img src="logo-blue.png" alt="rdm logo" width="300">
</p>

[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](https://www.gnu.org/licenses/gpl-3.0)

A tool for managing project roadmaps, phases, and tasks as git-tracked markdown files — designed to be driven by your LLM coding assistant.

Work with your assistant to plan and implement large changes in a structured, repeatable way. You only need to allowlist a single CLI tool. Plans are stored in a separate repo to keep your codebase free of planning artifacts.

`rdm` offers CLI and REST interfaces.

## Installation

```bash
# Quick install (Linux x86_64, macOS aarch64) — downloads a signed release binary
curl -fsSL https://github.com/edpaget/rdm/releases/latest/download/install.sh | sh

# Pin a specific release
curl -fsSL https://github.com/edpaget/rdm/releases/download/v0.18.2/install.sh | sh

# Homebrew (macOS)
brew install edpaget/rdm/rdm-cli

# npm / npx (macOS x64/arm64, Linux x64/arm64) — downloads the matching release binary on install
npx -y @edpaget/rdm --help        # run any rdm CLI command without installing globally
npm install -g @edpaget/rdm       # or install globally so `rdm` is on PATH

# From source (needs a C compiler besides Rust, for the parsers rdm reads source code with)
cargo install --path rdm-cli
```

### Wire it into your coding assistant

For Claude Code, install the plugin — it is the recommended distribution path and needs no per-project file generation:

```bash
claude plugin marketplace add edpaget/rdm
claude plugin install rdm@rdm
```

This installs skills (`rdm:roadmap`, `rdm:do`, `rdm:dispatch-phase`, …), workflow scripts and agent definitions, namespaced so they cannot collide with your own. The skills invoke the `rdm` binary you installed above via `PATH`; see [Claude Code Plugin Marketplace](#claude-code-plugin-marketplace-recommended) for overriding that and for the fallback path.

For other assistants, or if you cannot use the plugin marketplace, ask your assistant to run `rdm --help` and initialize the tool.

### Manual Initialization

Initialize your plan repo:

```bash
rdm init
```

By default, rdm stores data in `~/.local/share/rdm` (the XDG data directory). To use a custom location, pass `--root`:

```bash
rdm --root ~/Projects/my-plans init
```

## Quick Start

If you initialized using your coding assistant, it should have prompted you to create a project. The examples below show what happens under the hood — you typically won't need to run these manually.

```bash
# Create a project
rdm project create fbm --title "Fantasy Baseball Manager"

# Create a roadmap with phases
rdm roadmap create two-way-players --project fbm --title "Two-Way Player Identity"
rdm phase create two-way-players/core-valuation --project fbm --title "Core valuation layer"
rdm phase create two-way-players/keeper-service --project fbm --title "Keeper service threading"

# Track progress
rdm phase update two-way-players/core-valuation --project fbm --status done
rdm roadmap show two-way-players --project fbm

# One-off work items
rdm task create fix-barrel-nulls --project fbm --title "Fix barrel column NULL for 2024" --priority high
rdm task update fix-barrel-nulls --project fbm --status done
```

## AI Agent Integration

rdm is designed to work with AI coding agents. Instead of granting filesystem access to your plan repo, you allowlist the `rdm` binary and the agent reads and writes roadmaps through the CLI.

### Claude Code Plugin Marketplace (Recommended)

Install rdm as a Claude Code plugin for automatic skill and workflow discovery:

```bash
# Add the marketplace (if not already configured)
claude plugin marketplace add edpaget/rdm

# Install the plugin
claude plugin install rdm@rdm
```

This installs skills (`rdm:roadmap`, `rdm:dispatch-phase`, `rdm:do`, etc.), workflow scripts and agent definitions, with automatic namespace prefixing and workflow discovery. The spec lists [what is in it](docs/specs/lane/distribution.md#the-plugin).

The plugin shims resolve the `rdm` binary at runtime, using the first of these that resolves:

1. an explicitly supplied `--rdm-bin <path>`;
2. the `RDM_BIN` environment variable;
3. a plain `rdm` on `PATH`.

So a normally installed `rdm` needs no configuration — the flag and env var are overrides for a non-`PATH` binary (a repo-local build, say). If none resolves, the shim stops with an actionable error rather than guessing a path.

**This is the recommended distribution path for downstream Claude Code consumers.**

### Emacs

`editors/emacs/` ships an Emacs package (Emacs 31.1+) that drives the `rdm` CLI from Emacs. You can pick and view roadmaps, phases and tasks, change status, tags and bodies, author and resolve reviews, manage worktrees, and commit the plan repo. Install it with straight from this repo. See [docs/guides/emacs.md](docs/guides/emacs.md) for the recipe, the environment contract, `rdm-doctor` and the keymaps.

### Codex: manual, review-gated lane

```sh
rdm agent-config codex --project my-project --out /path/to/source
rdm agent-config codex --skills --project my-project --out /path/to/source
```

This writes `AGENTS.md` and four `.agents/skills` entries: `rdm-roadmap`,
`rdm-do`, `rdm-revise`, and `rdm-land`. Implementation stops at `needs-review`
for independent review; automated review/dispatch and Codex plugin emission
are not yet supported. Inspect existing instruction files before overwriting
them. See [Codex setup, support matrix, and repository dogfooding](docs/guides/codex-support.md).

### CLI Agent Config (Fallback)

For Claude users unable to use the plugin marketplace, or for Pi users, generate instructions and skill definitions manually:

```bash
# Generate CLAUDE.md instructions for a target project
rdm agent-config claude --project fbm > ~/Projects/fbm/.claude/rdm.md

# Generate Claude Code skill definitions (fallback: raw skills emission)
rdm agent-config claude --skills --project fbm --out ~/Projects/fbm

# Or install skills, and the extension they need, for the pi coding agent
rdm agent-config pi --skills --project fbm --out ~/Projects/fbm

# Write starter guidance documents (practices and a threat model) for the project to edit
rdm agent-config --guidance --project fbm --out ~/Projects/fbm
```

For Claude Code, the raw skills emission (`--skills --out <dir>`) is a fallback for environments without plugin marketplace access. It emits the same skills and workflow scripts, and the [agent definitions](docs/specs/lane/distribution.md#what-each-host-gets), to a target directory, but as loose file copies with no collision protection and no namespace prefixing, and you manage workflow discovery yourself. The emitted shims bake in the `--project` you passed and invoke a bare `rdm`, so they assume rdm is on `PATH`; unlike the plugin shims they carry no `--rdm-bin`/`RDM_BIN` resolution section.

rdm ships with Claude Code skills covering the full lifecycle: planning (`rdm-roadmap`), reviewing a plan before implementation begins (`rdm-plan-review`), implementation and task work (`rdm-do`), review (`rdm-review`), acting on document reviews that request changes (`rdm-revise`) — which works a submitted review comment by comment, applying edits through rdm and landing each with `rdm commit`, recording per-comment commit provenance until the review is `addressed` — documentation generation (`rdm-document`), autonomous roadmap execution (`rdm-autopilot`) — which drives one roadmap to `reviewed` unattended (see [`docs/specs/lane/autopilot.md`](docs/specs/lane/autopilot.md)) — and landing (`rdm-land`), which integrates a reviewed item into `main` with linear history and then prunes its worktree (see [Landing](docs/specs/review/landing.md)). There is also backlog grooming (`rdm-backlog`), a propose-only pass that reads `rdm backlog report` and emits a batched, human-reviewable plan of consolidate/merge/retire/archive actions — each paired with the exact `rdm` command that would carry it out — without mutating the plan repo. `rdm-sweep` looks through existing code for places that break the project's written rules and proposes a task for each confirmed cause, of which you choose what is filed (see [Sweeps](docs/specs/lane/sweep.md)).

For Claude Code, `--skills --out <dir>` also writes a `.claude/workflows/` directory alongside `.claude/skills/`, containing the [workflow scripts](docs/specs/lane/engines.md) that the skills start. The scripts are project- and binary-agnostic: they name no rdm executable and no rdm project of their own, taking an optional `rdmBin` runtime argument (the exact executable to invoke — an explicit value is used verbatim, and omitting it falls back to a plain `rdm` on `PATH`) and an optional `project` applied only to project-scoped subcommands — the emitted skill shims supply both from the `--project` you passed at emission time. This only applies with `--out` (not `--user`, since the scripts are project-scoped).

For the [pi coding agent](https://github.com/earendil-works/pi), `--skills` writes the ten skills pi can run (`rdm-roadmap`, `rdm-do`, `rdm-dispatch-phase`, `rdm-autopilot`, `rdm-plan-review`, `rdm-review`, `rdm-estimate`, `rdm-revise`, `rdm-land` and `rdm-sweep`) and an extension with the tools they need, which runs rdm's review, estimate and sweep scripts and starts planners and implementers, with `--out` and with `--user`. It also prints the settings for running Claude behind pi. See [Using rdm with pi](docs/guides/pi-support.md).

#### Plan-review Stop hook (retired)

`rdm agent-config claude/pi --hooks` — the Claude Code Stop hook / Pi `agent_end` extension that reprompted the agent until newly created items had been plan-reviewed — has been retired now that plan review runs in-flow on the implementation-plan lane (`rdm-dispatch-phase`, `rdm-do`). The `--hooks` flag no longer exists.

An earlier auto-review Stop hook / Pi extension pair, which reprompted whenever an item was left in `needs-review` after implementation, was retired for the same reason: the `rdm-do`, `rdm-dispatch-phase`, and `rdm-autopilot` finalize paths now actively run the canonical code review on every finalize, so nothing is left unreviewed for a passive net to catch. See [Dispatching a phase](docs/specs/lane/dispatch.md).

#### Headless / unattended runs

pi can implement a phase or task (`/skill:rdm-do … --auto`), work through a roadmap (`/skill:rdm-autopilot …`), review and estimate unattended in a non-interactive mode (`pi -p "<prompt>"`, or `--mode json` / `--mode rpc` for structured I/O). [Unattended runs](docs/guides/pi-roadmap.md#unattended-runs) has the command, and how to go on after a stop. Add `--approve`, without which it does not load the project's skills. pi does not ask before it runs a command, so run it in a sandbox (OpenShell, Gondolin, or Docker; see [Running pi in a container](docs/guides/pi-in-a-container.md)).

### Claude Code web sandbox

Run Claude Code web sessions against your plan repo from a source-repo sandbox. A session-start hook installs rdm, clones the plan repo into the sandbox, and points rdm's global config at it. Drop the template into your source repo:

```bash
# From a checkout of the rdm repo:
scripts/install-claude-code-web-template.sh /path/to/your/source-repo
```

See [docs/guides/claude-code-web.md](docs/guides/claude-code-web.md) for the full setup, required env vars, and troubleshooting.

## Core Workflow: Plan, Implement, Done

rdm is built around a three-step cycle for shipping work incrementally.

### Plan

Break work into roadmaps, each containing ordered phases. Phase bodies typically include context, implementation steps, and acceptance criteria — everything someone (or an AI agent) needs to start working.

```bash
rdm roadmap create search-feature --project fbm --title "Full-Text Search"
rdm phase create search-feature/indexing --project fbm --title "Build search index"
rdm phase create search-feature/query-api --project fbm --title "Query API endpoint"
rdm commit -m "feat(plan): add search-feature roadmap"  # land the roadmap + phases
```

Mutations stage to disk and `rdm commit` lands them, scoped to your own session's changeset — a teammate or agent working concurrently in the same plan repo never has their uncommitted work swept into your commit (`--all` and `--changeset <id>` are the escape hatches; `rdm session list` names them).

For one-off work that doesn't warrant a full roadmap, create a task:

```bash
rdm task create fix-edge-case --project fbm --title "Handle empty query gracefully"
```

### Implement

Work through phases in order. Read the spec, mark it in-progress, and build:

```bash
rdm phase show search-feature/indexing --project fbm
rdm phase update search-feature/indexing --project fbm --status in-progress
rdm commit -m "chore(plan): start indexing phase"  # land the status change
```

If you discover bugs or side-work during implementation, capture them as tasks rather than fixing inline:

```bash
rdm task create unicode-tokenizer --project fbm --title "Tokenizer breaks on CJK characters"
```

### Done

After the implementation lands, mark the item done explicitly and record the commit that shipped it:

```bash
rdm phase update phase-1-indexing --roadmap search-feature --project fbm --status done --commit <sha> --no-edit
rdm task update fix-edge-case --project fbm --status done --commit <sha>   # for a task
rdm commit -m "chore(plan): mark indexing done"
```

The recorded SHA is the traceable link from the item back to the commit that shipped it. In the autonomous lane, `rdm-land` does this itself after it lands a reviewed item.

If an older rdm release installed post-merge/post-commit hook shims in a repository, run `rdm hook uninstall` there to remove them — it is the only remaining `rdm hook` command.


## Worktrees

`rdm worktree` manages git worktrees in your **project (code) repo** — the git repo you invoke rdm from — keyed to plan items. It lets you (or an agent harness) spin up an isolated checkout per roadmap, phase, or task without depending on the harness's own worktree support. These commands operate on the project repo discovered from the current directory, **not** the plan repo (`RDM_ROOT`); running them from inside the plan repo is refused.

```bash
# Create (or reuse) one worktree per roadmap, shared by its phases — prints the path
rdm worktree add my-roadmap --project fbm

# Create (or reuse) a worktree for a phase — prints the worktree path
rdm worktree add my-roadmap/phase-1-indexing --project fbm

# Phase numbers are resolved against the plan repo
rdm worktree add my-roadmap/1 --project fbm

# Branch from a specific base instead of the current HEAD
rdm worktree add my-roadmap/1 --base main --project fbm

# Worktrees for standalone tasks
rdm worktree add task/fix-edge-case --project fbm

# List rdm-managed worktrees (item · branch · path · dirty)
rdm worktree list

# Whether the branch of a roadmap or task can land; exits 1 and names the
# commits when no approving review covers some of them
rdm worktree land-check my-roadmap/phase-1-indexing

# After the merge: set what landed to done, and record what was reviewed and
# what landed; --base is the commit main was at before
rdm worktree land-record my-roadmap/phase-1-indexing --base <commit>

# Remove a worktree by item or path; refuses a dirty tree without --force
rdm worktree remove my-roadmap/phase-1-indexing
rdm worktree remove my-roadmap/phase-1-indexing --delete-branch

# A phase without a worktree of its own: the one its roadmap's phases share,
# once its branch has landed and no other phase is in work
rdm worktree remove my-roadmap/phase-2-ranking --delete-branch

# By path
rdm worktree remove /path/to/worktree --force

# A throwaway worktree of one commit, for no plan item — prints the path
rdm worktree throwaway repro-1 --head "$(git rev-parse HEAD)"
rdm worktree throwaway-remove repro-1
```

**Branch naming:** roadmaps use `roadmap/<slug>`; phases use `phase/<roadmap>/<stem>`; tasks use `task/<slug>`.

**Location:** worktrees are created as siblings of the project repo under `<parent>/<repo-name>__worktrees/<branch-with-slashes-as-dashes>` (e.g. `../myrepo__worktrees/phase-my-roadmap-phase-1-indexing`).

`add` is idempotent — re-running it for an existing item prints the existing path instead of erroring. Only worktrees created by rdm (tracked via an internal marker file) are listed or removable; `remove` refuses worktrees it didn't create.

**Throwaway worktrees:** `throwaway <id>` checks out the commit `--head` names (its full id) in a worktree on no branch, for trying something out. Running it again with the same id resets the worktree: edits, untracked files and the contents of submodules go, while ignored files such as build output stay. `throwaway-remove <id>` deletes it, and succeeds when there is none. Both take `--source <checkout>` when run from elsewhere. The worktree is locked, `list`, `current`, `remove` and `prune` ignore it, and one left behind for more than 24 hours is removed when another is created. It shares branches and the stash with the repository, so a commit or stash made in it is not undone. Needs git 2.33 or later.


## Agent sessions

`rdm agent` opens an interactive coding agent on a prompt, in a directory you name, and finds it again later. That is Claude Code, in a new window when you are inside tmux and in the background when you are not; `--agent` and `--place` or your configuration choose otherwise. Codex and Pi do not run in the background. With `--place editor`, a command you configure opens the session in your editor:

```bash
# Start an agent; a second launch with the same label answers with the running session
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test in parser.rs" --label task/fix-parser

# Sessions, whether each is alive and what it is doing
rdm agent list

# Go to its window or see how to attach to it, or end it (its directory stays as it is)
rdm agent focus task/fix-parser
rdm agent stop task/fix-parser
```

See [Agent sessions](docs/specs/agents/README.md) for the options each agent takes, the states, where rdm keeps them, and what an editor has to do. [Starting agents](docs/guides/agent-sessions.md) shows how to set it up, with an example for Emacs.

## REST API

For programmatic integrations beyond the CLI, `rdm serve` starts a REST API that mirrors the CLI commands, and a web UI in which to read and edit the plan repo. See [Running the server](docs/guides/running-the-server.md) for how to run it on your own machine or share it over Tailscale, and [The server](docs/specs/server/README.md) for its routes, content negotiation and errors.

```bash
rdm serve --port 8400
```

## Documentation

[The documentation index](docs/README.md) lists every document. Good places to start:

- [Plan data](docs/specs/plan-data/README.md) — every file of a plan repo and its fields, configuration, links, tags, sessions and commits
- [Architecture](docs/specs/architecture/README.md) — what the kernel knows, what is an extension, and how plan data is stored
- [Standards](docs/standards/README.md) — the rules, practices and premises that govern the codebase, one document per topic
- [Running the server](docs/guides/running-the-server.md) — the web UI on your own machine, or shared over Tailscale
- [Citing documents from code](docs/specs/plan-data/citations.md) — how a code comment names the document section it implements, and how to look the citations up
- [Tours of a change](docs/specs/plan-data/tours.md) — `rdm tour`: a change in the order of the document sections that explain it, and what no section explains
- [Agent sessions](docs/specs/agents/README.md) — starting an interactive coding agent in tmux or in the background, and finding it again
- [Extensions](docs/specs/extensions/README.md) — how a program of your own adds operations, commands, checks, fields and pages
- [The server](docs/specs/server/README.md) — the REST API and web pages of `rdm serve`: routes, content negotiation, errors and access
- [Bootstrap & Init](docs/guides/bootstrap-init.md) — detailed guide to initializing and configuring a plan repo
- [Emacs package](docs/guides/emacs.md) — installing and using the in-repo Emacs integration

## Contributing

rdm uses [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/), TDD, and `cargo nextest run` for testing. See [CLAUDE.md](CLAUDE.md) for development practices and build instructions.

### Release prerequisites

The release workflow publishes the `@edpaget/rdm` npm package via
[npm trusted publishing (OIDC)](https://docs.npmjs.com/trusted-publishers/),
so no long-lived `NPM_TOKEN` secret is required. Setup is one-time per
package:

1. Create the `@edpaget` scope on npmjs.com (only needed once for the
   whole org).
2. Bootstrap the package: npm requires a Trusted Publisher to point at
   an *existing* package, so the very first release of `@edpaget/rdm`
   has to be published manually (`npm publish --access public ...`) or
   via a one-off token. Subsequent versions go through OIDC.
3. On the `@edpaget/rdm` package settings page → Trusted Publishers,
   add a publisher pointing at `edpaget/rdm` with workflow file
   `release.yml`, environment left blank.

Once that's in place, tagging a release triggers
`.github/workflows/release.yml`, which dispatches to
`.github/workflows/publish-npm-oidc.yml` and publishes with
`npm publish --provenance` using the GitHub-issued OIDC token.

## License

This project is licensed under the [GNU General Public License v3.0](LICENSE).
