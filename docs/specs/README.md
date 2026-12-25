# Specs

What rdm does now, one page per capability. A page says what a caller can rely on: what goes in, what comes out, what always holds and how it fails. [Decisions](../decisions/README.md) say why, and [guides](../guides/README.md) how to do a task.

| Area | Covers |
|---|---|
| [Architecture](architecture/README.md) | What rdm is made of: its crates, the kernel, the shared layer, how changes are stored, and how a command or a request is handled |
| [Extensions](extensions/README.md) | How to write an extension: a program that adds operations, commands, fields, checks and pages to rdm |
| [The server](server/README.md) | `rdm serve`: which addresses it has, what they answer, who may use them, and when a change is committed |
| [Plan data](plan-data/README.md) | The files of a plan repo, how they are named and linked, and how changes to them are committed |
| [Review](review/README.md) | Which rules a review judges by, how it is written and closed, and what is required before work lands |
| [Agent sessions](agents/README.md) | `rdm agent`: starting Claude Code, Codex or pi in tmux, in the background or in an editor, and finding the session again |
| [The autonomous lane](lane/README.md) | How agents work through a roadmap, which model does which part, how plans and changes are reviewed, what it costs, and what each host gets |

[Spec pages](../standards/spec-pages.md) says how a page is written.
