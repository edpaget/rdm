# Codex setup

rdm gives Codex four skills, which plan, implement, revise and land work. They leave each review to a person or to another host. rdm also installs a [runtime](../specs/lane/codex-runtime.md) that reviews a plan or a change and estimates a roadmap when you start it yourself. No skill starts it. The [support matrix](#support-matrix) says what each skill does under Codex.

## Installing

```sh
rdm agent-config codex --project my-project --out /path/to/source
rdm agent-config codex --skills --project my-project --out /path/to/source
```

The first command writes `AGENTS.md`, over one that is there: look at yours first. The second writes the skills to `.agents/skills/`, names those that Codex does not get, and writes the runtime to `.agents/rdm-runtime/`.

With `--user` in place of `--out`, they go to:

| What | Where |
|---|---|
| Instructions | `$CODEX_HOME/AGENTS.md`, by default `~/.codex/AGENTS.md` |
| Skills | `~/.agents/skills` |
| Runtime | `~/.agents/rdm-runtime` |

Set `CODEX_HOME` to an absolute path. A relative one counts from the directory the command runs in. rdm makes no plugin for Codex.

## Starting a skill

Start a new session in the repository and look at `/skills`. Then ask for a skill by name, such as `$rdm-do`, with the phase or task it is for. Do the same in the prompt of a run without a terminal. If a new skill is missing from the list, start Codex again.

Codex looks for skills from the current directory up to the root of the repository. It does not merge skills of the same name from the project, your own directory and a plugin. If there are several, ask for the one you want by its path: `$rdm-do` from `/path/to/source/.agents/skills/rdm-do/SKILL.md`. An `AGENTS.override.md` takes the place of the `AGENTS.md` beside it. Codex describes these rules under [skills](https://learn.chatgpt.com/docs/build-skills) and [AGENTS.md](https://learn.chatgpt.com/docs/agent-configuration/agents-md).

Give every command the same `RDM_SESSION`, or set it before you start Codex. Otherwise `rdm commit` may not find what an earlier command wrote. [Sessions](../specs/plan-data/sessions.md#giving-a-harness-an-identity) says why.

## Running a review or an estimate

You need Node.js, and `codex` in `PATH` with a login that works.

1. Write [a specification](../specs/lane/codex-runtime.md#the-specification) to a file. This one has a plan reviewed:

   ```json
   {
     "operation": "plan-review",
     "sourceDir": "/work/shop",
     "planRoot": "/work/shop-plans",
     "rdmBin": "/usr/local/bin/rdm",
     "project": "demo",
     "session": "codex-monday",
     "runDir": "/work/runs/plan-1",
     "planFile": "/work/plan.md"
   }
   ```
2. Run it. The directory `/work/runs` has to exist, without a symbolic link in its path, and `/work/runs/plan-1` must not.

   ```sh
   node .agents/rdm-runtime/rdm-codex.mjs /work/spec.json
   ```
3. Read `outcome` in the result, and decide what follows from the findings. The runtime stores no review and changes no status.

To choose other models, set the [profiles](../specs/lane/model-settings.md#profiles) of the host `codex`. `rdm model show --host codex` prints what each step gets.

If a run fails, its message is in [the list of failures](../specs/lane/codex-runtime.md#failures), and what it did is in `runDir`. A run is never continued. [Recovery](../specs/lane/codex-runs.md#recovery) says when you can start it again, and what to look at first after an estimate.

## Support matrix

Codex has nothing that runs workflow scripts, so the skills that need one are withheld.

| Skill | Claude Code | Codex |
|---|---|---|
| `rdm-roadmap` | Text | Plans a roadmap by hand, and hands it over for review |
| `rdm-do` | Hands over to `rdm-dispatch-phase` | Implements one item, up to `needs-review` |
| `rdm-revise` | Text | Works through the comments on a document |
| `rdm-land` | Text | Lands a reviewed item when you ask for it |
| `rdm-review`, `rdm-plan-review` | A workflow | Withheld. Use the runtime, a person or another host |
| `rdm-estimate` | A workflow | Withheld. Use the runtime, or rate by hand |
| `rdm-sweep`, `rdm-backlog`, `rdm-document` | A workflow | Withheld. Do it by hand |
| `rdm-dispatch-phase`, `rdm-autopilot` | Text that starts workflows | Withheld. Do one item at a time with `rdm-do` |

Codex's `rdm-do` has fewer steps than that of Claude Code. Codex's own review and its own agents do not stand in for the withheld skills. A result of the runtime is a report: to count as a review, someone has to record it.

## Working on rdm with Codex

The `AGENTS.md` of this repository is written by hand. The skills in `.agents/skills` are generated: change their templates and run [the command for them](../standards/generated-files.md#gen-1--a-generated-file-is-never-edited-by-hand). These tests check that they are current, and run the installed runtime in a repository of its own:

```sh
cargo nextest run -p rdm-ext-agent-config -E 'test(codex)'
cargo nextest run -p rdm-cli --test cli_agent_config --test codex_distribution
```

Set these before you start Codex, or in every command:

```sh
export RDM_ROOT=/absolute/path/to/plan-repo
export RDM_PROJECT=rdm
export RDM_SESSION=codex-a-name-of-your-own
export RDM_BIN=/absolute/path/to/checkout/scripts/rdm-dev.sh
```

`rdm-dev.sh` builds the checkout it lies in before each command, and stops if that fails. In a worktree, set `RDM_BIN` to the script there, and keep the other three.

If the plan repo or a worktree is outside the directories that Codex may write to, allow just that. A `codex exec` inside a sandboxed session [needs approval too](../decisions/codex-judgments-run-through-codex-exec.md#why).

`rdm-smoke codex-coexistence` checks with the real Codex that a skill of the project, one of the user and one of a plugin can have the same name. It works in a temporary directory. Without `--copy-auth-from` it only looks at the list of skills, and calls no model. With it, it copies that login there for the run and deletes the copy:

```sh
cargo run -q -p rdm-devtools --bin rdm-smoke -- codex-coexistence \
    --rdm /absolute/path/to/rdm --codex /absolute/path/to/codex
```
