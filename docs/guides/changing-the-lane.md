# Changing the lane

How to change a skill, a workflow script or an agent definition of [the lane](../specs/lane/README.md) in this repository. The rules for them are in [Workflows and skills](../standards/workflows.md).

## Which copy runs

There are three copies of the lane here, and they are not the same:

| Copy | Where | Who runs it |
|---|---|---|
| The shipped one | `rdm-ext-agent-config/src/templates/` | It is built into the binary. `rdm agent-config <host> --skills` writes it into a project |
| The plugin | `plugins/rdm/` | Everyone who installs the plugin `rdm@rdm`. A command writes it from the first |
| The local one | `.claude/` | Sessions in this repository |

- **Workflow scripts and agent definitions** are the same in all three. The plugin has no `rdm-mechanical`.
- **The skills in `.claude/skills/` are edited by hand.** They run `./target/debug/rdm` and hold what is true for this repository alone. A change to a shipped skill does not reach them. Decide for each change whether it belongs in both.

A session here should run the local copy. [This repository does not install its own plugin](../decisions/this-repository-does-not-install-its-plugin.md). If you have it installed for yourself, its skills and scripts are listed beside the local ones: those that begin with `rdm:` are the plugin's.

## What copies what

A workflow script cannot load another file, [so shared code is copied into it](../decisions/shared-logic-is-copied-into-scripts.md). This is the way of the code review, the longest one. `templates/` is the directory of the shipped copy:

```mermaid
flowchart TD
  lib[".claude/workflows/lib/review.mjs"]
  local[".claude/workflows/rdm-wf-review-refute-fix.js"]
  template["templates/workflows/"]
  plugin["plugins/rdm/workflows/"]
  skills["templates/skill-review-cli.md"]
  localskills[".claude/skills/rdm-review/"]
  pluginskills["plugins/rdm/skills/"]
  codex["templates/codex-runtime/shared/"]
  lib -->|the marked block| local
  local -->|the whole file| template
  local -->|the whole file| plugin
  lib -->|the prose lines| skills
  lib -->|the prose lines| localskills
  skills -->|agent-config| pluginskills
  lib -->|the whole file| codex
```

Edit the source at the top, then run the generators. [`GEN-1`](../standards/generated-files.md#gen-1--a-generated-file-is-never-edited-by-hand) lists them in the order in which they have to run. Commit the copies together with the source. A test fails when one is out of date.

**Marked blocks.** Everything between `// >>> <name>:begin` and `// >>> <name>:end` in a script comes from the module in `lib/`. What is outside belongs to the script and is edited there.

**Prose lines.** Lines of `review.mjs` that begin with `//|` are text for skills. The generator takes off the mark and puts them between `<!-- rdm:review-spec:begin … -->` and its end in the skill. What follows the mark says which skill gets the line:

| Line begins with | Goes into |
|---|---|
| `//\|` and a space | The skills for code reviews and for plan reviews |
| `//\|code\|` | The one for code reviews |
| `//\|plan\|` | The one for plan reviews |

`{rdm_bin}` in such a line becomes `rdm` in a shipped skill and `./target/debug/rdm` in a local one. The rules for writing a plan are not prose lines but the constant `AUTHORING` of the same module. The skill for roadmaps gets them too.

**Skills for two hosts.** A shipped skill can hold text for Claude Code alone, between `{{claude}}` and `{{/}}`, or for pi alone, between `{{pi}}` and `{{/}}`.

## Running the scripts under Node

The tests run the real scripts, with invented agents, [under Node](../decisions/workflow-javascript-is-tested-under-node.md). They take the first of these:

1. the program that `RDM_TEST_NODE` names;
2. `node` in `PATH`, unless it is one of mise's stand-ins;
3. what `mise which node` finds.

If there is none, the tests fail. `mise install` provides it. For a change of the review, this is enough while you work:

```bash
cargo nextest run -p rdm-cli --test workflow_review
```

`--test workflow_passes` covers the other scripts, `--test codex_runtime` the runtime for Codex, and `--test pi_workflow_host` the extension for pi.

## Trying it in Claude Code

A session looks for changes only in directories that were there when it began. After you add the first file to a new directory, such as `.claude/agents/`, start a new session.

Claude Code finds the agent definitions of a project from the current directory upwards. A session started outside this repository does not see the ones here.

## Looking at the listing

Claude Code makes the list of skills and scripts itself, so no test here can check it. After a change of names, ask a real client:

```bash
scripts/observe-workflow-listing.sh
```

It needs the `claude` command with a login, and calls a model. It starts a new session here and fails if

- a script or a skill of this repository is missing from the list,
- a script stands there without `rdm-wf-`,
- a name has a prefix twice.

`scripts/observe-plugin-install.sh` does the same for the plugin. It installs `plugins/rdm/` with `claude` into a temporary directory and compares what arrives there. It leaves your own configuration alone and calls no model.
