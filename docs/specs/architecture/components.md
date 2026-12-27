# Components

rdm is a Rust workspace. The program `rdm` is built from most of its crates. This page says what each one does and what it depends on now. [Layering](../../standards/layering.md#what-each-crate-may-depend-on) says what a crate may depend on, and where a new rule belongs.

## Layers

An arrow leads from a crate to one it depends on. A dashed arrow is a dependency of the one extension it names. Two kinds of arrow are left out: those of `rdm-devtools`, and those to `rdm-kernel` from a crate that has another arrow.

```mermaid
flowchart TD
    cli["rdm-cli"] --> server["rdm-server"]
    cli --> ext["rdm-ext-*"]
    cli --> core["rdm-core"]
    cli --> host["rdm-host"]
    cli --> storegit["rdm-store-git"]
    cli --> storefs["rdm-store-fs"]
    cli --> git["rdm-git"]
    server --> core
    server --> host
    server --> html["rdm-html"]
    server --> storegit
    server --> storefs
    server --> git
    ext --> extkit["rdm-extkit"]
    ext --> core
    ext --> host
    ext -. "rdm-ext-web" .-> html
    ext -. "rdm-ext-worktrees" .-> git
    ext -. "rdm-ext-agents" .-> process["rdm-process"]
    ext -. "rdm-ext-runs" .-> transcript["rdm-transcript"]
    extkit --> core
    extkit --> host
    html --> host
    storegit --> storefs
    storegit --> git
    core --> kernel["rdm-kernel"]
    host --> kernel
    storefs --> kernel
    git --> process
```

An operation of an extension reaches another extension through the [host](requests.md#one-operation-through-the-host), so there is no arrow between extensions.

## What each component does

| Crate | What it does |
|---|---|
| `rdm-cli` | The program `rdm`: reads the command line, runs operations and prints what they return |
| `rdm-server` | The HTTP server that `rdm serve` runs. It is a library, and there is no program of that name |
| `rdm-ext-*` | One feature each, such as tasks or reviews. See [built-in extensions](built-in-extensions.md) |
| `rdm-extkit` | What the built-in extensions have in common: reading input, reporting errors, reading each other's items. See [the shared layer](shared-layer.md#the-extension-toolkit) |
| `rdm-html` | Markdown, links and the page frame, for the pages of the server and those of `rdm-ext-web` |
| `rdm-host` | Registers extensions and runs their operations, whether they are built in or programs of their own |
| `rdm-core` | [What several features have to agree on](shared-layer.md#what-is-shared) |
| `rdm-kernel` | [Documents, links, tags and changesets](kernel.md), without knowing any kind of document |
| `rdm-store-fs` | Plan data in a directory |
| `rdm-store-git` | Plan data in a git repository, and its commits, merges and remotes |
| `rdm-git` | Runs `git`, and reads source repositories and their worktrees |
| `rdm-process` | Runs a program until it ends, a limit is over or it is told to stop, and returns what it printed |
| `rdm-transcript` | Reads the session transcripts of Claude Code and counts their tokens |
| `rdm-devtools` | Tools for the development of rdm. They are not shipped |

## Dependencies

These are the rdm crates that each crate is built with. The crates that only its tests use are not listed.

| Crate | Always | With a feature |
|---|---|---|
| `rdm-cli` | `rdm-core`, `rdm-host`, `rdm-kernel`, `rdm-store-fs` | `rdm-ext-agent-config`, `rdm-ext-agents`, `rdm-ext-citations`, `rdm-ext-gates`, `rdm-ext-guidance`, `rdm-ext-links`, `rdm-ext-models`, `rdm-ext-plans`, `rdm-ext-projects`, `rdm-ext-reviews`, `rdm-ext-roadmaps`, `rdm-ext-runs`, `rdm-ext-search`, `rdm-ext-tasks`, `rdm-ext-web`, `rdm-ext-worktrees`, `rdm-git`, `rdm-server`, `rdm-store-git` |
| `rdm-core` | `rdm-kernel` | none |
| `rdm-devtools` | `rdm-core`, `rdm-ext-models`, `rdm-ext-plans`, `rdm-ext-reviews`, `rdm-ext-roadmaps`, `rdm-ext-runs`, `rdm-ext-tasks`, `rdm-ext-worktrees`, `rdm-host`, `rdm-kernel`, `rdm-server`, `rdm-store-fs`, `rdm-store-git`, `rdm-transcript` | none |
| `rdm-ext-agent-config` | `rdm-core`, `rdm-extkit`, `rdm-host` | none |
| `rdm-ext-agents` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel`, `rdm-process` | none |
| `rdm-ext-citations` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-gates` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-guidance` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-links` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-models` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-plans` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-projects` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-reviews` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-roadmaps` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-runs` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel`, `rdm-transcript` | none |
| `rdm-ext-search` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-tasks` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-kernel` | none |
| `rdm-ext-web` | `rdm-core`, `rdm-extkit`, `rdm-host`, `rdm-html`, `rdm-kernel` | none |
| `rdm-ext-worktrees` | `rdm-core`, `rdm-extkit`, `rdm-git`, `rdm-host`, `rdm-kernel` | none |
| `rdm-extkit` | `rdm-core`, `rdm-host`, `rdm-kernel` | none |
| `rdm-git` | `rdm-kernel`, `rdm-process` | none |
| `rdm-host` | `rdm-kernel` | none |
| `rdm-html` | `rdm-host`, `rdm-kernel` | none |
| `rdm-kernel` | none | none |
| `rdm-process` | none | none |
| `rdm-server` | `rdm-core`, `rdm-host`, `rdm-html`, `rdm-kernel`, `rdm-store-fs` | `rdm-git`, `rdm-store-git` |
| `rdm-store-fs` | `rdm-kernel` | none |
| `rdm-store-git` | `rdm-git`, `rdm-kernel`, `rdm-store-fs` | none |
| `rdm-transcript` | none | none |

## Optional features

Cargo features of `rdm-cli` decide what a build of `rdm` contains. All of them are on by default.

| Feature | Without it |
|---|---|
| `server` | There is no `rdm serve` |
| `git` | The plan repo is a plain directory. There is no `rdm commit`, `rdm status`, `rdm discard`, `rdm conflicts`, `rdm resolve`, `rdm session`, `rdm remote`, `rdm bootstrap` or `rdm hook`. No document can be read at an earlier revision, and rdm finds no source repository. The extension `worktrees` is missing too |
| `ext-<name>` | The built-in extension `<name>` is [missing](built-in-extensions.md#leaving-one-out) |

Some features bring others with them: `ext-worktrees` brings `git`, `ext-reviews`, `ext-roadmaps` and `ext-tasks`, and `ext-runs` and `ext-agent-config` bring `ext-models`. `rdm-server` has a feature `git` of its own, which `git` switches on when `server` is on too.
