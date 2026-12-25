# Distribution

`rdm agent-config <host> --skills` installs what an agent needs to work with rdm: [skills](README.md#driving-work), workflow scripts, agent definitions or a runtime, depending on the host. Without `--skills` it writes only the general instructions for agents.

```console
$ rdm agent-config pi --skills --out code
Wrote code/.pi/skills/rdm-roadmap/SKILL.md
Wrote code/.pi/skills/rdm-do/SKILL.md
…
Withheld rdm-autopilot (pi cannot run it yet)
Withheld rdm-backlog (pi cannot run it yet)
Withheld rdm-document (pi cannot run it yet)
…
```

`--out <dir>` installs into a project, and `--user` into the user's own directory for all projects. With `--project <name>` the commands in the skills name that project. `--format json` lists the paths.

## What each host gets

| Host | With `--skills` | In a project | With `--user` |
|---|---|---|---|
| `claude` | 11 skills, five [workflow scripts](engines.md), six [agent definitions](agent-definitions.md), and further ones for models without a short name | `.claude/` | `~/.claude/`, the skills alone |
| `codex` | Four skills, and [a runtime](codex-runtime.md) for reviews and estimates | `.agents/` | `~/.agents/` |
| `pi` | Eight skills, and [an extension](pi.md) with three of the workflow scripts | `.pi/` | `~/.pi/agent/` |

| Skill | Claude Code | pi | Codex |
|---|---|---|---|
| `rdm-roadmap`, `rdm-do`, `rdm-revise`, `rdm-land` | yes | yes | A version of its own |
| `rdm-dispatch-phase`, `rdm-plan-review`, `rdm-review`, `rdm-estimate` | yes | yes | no |
| `rdm-autopilot`, `rdm-backlog`, `rdm-document` | yes | no | no |

The skill `rdm-do` for Codex ends at `needs-review`. It leaves the review of the plan and of the change to a person or to another host.

Without `--skills`, a host gets one file of instructions, such as `CLAUDE.md` or `AGENTS.md`. For `agents-md`, `cursor` and `copilot` that is all there is.

## Names

Each workflow script begins with `rdm-wf-`, and [no skill does](../../decisions/engine-names-keep-their-prefix.md).

In [the plugin](#the-plugin) Claude Code puts `rdm:` in front of each name. The skills [lose their `rdm-`](../../decisions/plugin-skills-drop-the-prefix.md), and the scripts and the agents keep theirs:

| Installed with `--skills` | In the plugin |
|---|---|
| `rdm-autopilot` | `rdm:autopilot` |
| `rdm-wf-plan-review` | `rdm:rdm-wf-plan-review` |
| `rdm-effort-high` | `rdm:rdm-effort-high` |

## Superseded files

Installing again writes each file anew, and a changed copy of one is lost. Files with other names stay.

A workflow script that rdm no longer ships is removed if it is just as rdm wrote it. One that was changed stays, and the output says so: `Skipped <path> (content modified since emission; left in place)`.

A skill that pi does not get is [never removed](pi.md#skills), and only named.

## The plugin

`claude plugin marketplace add edpaget/rdm` and `claude plugin install rdm@rdm` install rdm as a plugin of Claude Code. It has the 11 skills, the five scripts and the five definitions for efforts. `rdm agent-config claude --plugin --out <dir>` writes the same tree.

Some things are left to those who use the plugin:

- **The binary.** A skill that starts a script [looks for it](engines.md#the-binary-and-the-project). If there is none, it stops and says how to set one.
- **The project** is found [as for any command](../plan-data/configuration.md). `RDM_ROOT` and `RDM_PROJECT` have no effect on the tree that is written. `--project` does.
- **Models without a short name** need definitions that [the plugin does not have](../../decisions/the-plugin-ships-static-agents.md). `rdm agent-config claude --agents --out <dir>` writes [these alone](agent-definitions.md#other-models).

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `unknown platform '<host>'; expected one of: …` | There is no such host | 1 |
| `--skills is only supported for the claude, codex and pi platforms` | Another host with `--skills` | 1 |
| `--skills requires --out or --user …` | Neither is given | 1 |
| `--plugin requires --out …` | It is missing | 1 |
| `--plugin is only supported for the claude platform by rdm.` | Another host with `--plugin`. For `codex` the message is `Codex plugin emission is not implemented …` | 1 |
| `--agents is only supported for the claude platform` | Another host with `--agents` | 1 |
| `the argument '--skills' cannot be used with '--plugin'` | Both are given. The same holds for `--user` with `--out` | 2 |
