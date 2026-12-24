# Codex setup

rdm gives Codex four manual skills, which plan, implement, revise and land work.
They leave each review to a person or to another host. rdm also installs a [runtime](../codex-runtime.md)
that reviews a plan or a change and estimates a roadmap when you start it
yourself. The skills do not call the runtime. The [support matrix](#support-matrix)
says what each skill does under Codex.

## Installation and discovery

```sh
rdm agent-config codex --project my-project --out /path/to/source
rdm agent-config codex --skills --project my-project --out /path/to/source
```

The first command writes `AGENTS.md`; inspect existing instructions before
emission because the generator overwrites its output files. The second writes
four `.agents/skills/<name>/SKILL.md` files and reports the seven withheld
skills. It also installs the explicit runtime and shared modules under
`.agents/rdm-runtime`; see [runtime setup](../codex-runtime.md). This does not enable
automated skills, install Claude workflows/custom agents/plugins, or remove
unrelated or previously installed skills. Node and authenticated Codex are
needed only when executing runtime judgment, not for ordinary CLI use.

`--user` writes instructions to `$CODEX_HOME/AGENTS.md` (default
`~/.codex/AGENTS.md`) but skills to `~/.agents/skills` and the runtime to
`~/.agents/rdm-runtime`, independently of
`CODEX_HOME`. rdm preserves relative environment paths: a relative `CODEX_HOME`
is resolved against the invoking process's working directory. Prefer absolute
values when switching checkouts. The `agents-md` platform does not use these
paths: use `codex` for them. Codex plugin generation by rdm is not
implemented: use `--skills --out`, not the Claude plugin tree.

Codex discovers repository skills from the current directory up to the git
root. Start a fresh session in the emitted repository, inspect `/skills`,
then explicitly request `$rdm-roadmap` or `$rdm-do` with a scoped task. In
noninteractive mode, include that same explicit skill request in the prompt.
An `AGENTS.override.md` can replace `AGENTS.md` at its level. Duplicate skill
names in project, user, or plugin locations are not merged: inspect the
selected path and use the repository `.agents/skills` copy for dogfooding.
For example, explicitly request `$rdm-roadmap` **from the absolute path to
the repository's `.agents/skills/rdm-roadmap/SKILL.md`**, not just the bare
name. Installed plugin skills may be namespaced (the fixture below exposes
`rdm-coexistence:rdm-roadmap`); user/repository copies can still share a name.
Do not uninstall other copies without permission. Restart if newly generated
skills are not visible.

Codex documents these rules in its
[skills documentation](https://learn.chatgpt.com/docs/build-skills) and
[AGENTS.md documentation](https://learn.chatgpt.com/docs/agent-configuration/agents-md).

## Developing rdm itself

The checked-in `AGENTS.md` is repository guidance, not generated downstream
CLI documentation. The four local skills are generated from the downstream
templates, with `--project rdm`:

```sh
sh scripts/gen-codex-skills.sh
```

That command refreshes generated runtime templates from their canonical
production modules before building. Validate Codex distribution with
`cargo nextest run -p rdm-ext-agent-config -E 'test(codex)'` and
`cargo nextest run -p rdm-cli --test cli_agent_config --test codex_distribution`.
They check that the generated files are current and run the installed runtime
in an unrelated source and plan repository.

Set explicit values before launching Codex, or repeat them on every shell
tool invocation. Replace the paths and choose a unique session ID once for
the conversation:

```sh
export RDM_ROOT=/absolute/path/to/rdm-plan-repo
export RDM_PROJECT=rdm
export RDM_SESSION=codex-your-unique-conversation-id
export RDM_BIN=/absolute/path/to/rdm/scripts/rdm-dev.sh
"$RDM_BIN" session id
"$RDM_BIN" roadmap show <roadmap> --project rdm
```

The wrapper uses Cargo to rebuild the checkout it lives in before every
command. Build failures stop execution; no stale installed binary fallback
is used. It honors Cargo's target configuration and never assumes all
worktrees share `target/debug`. It requires an existing, readable absolute
plan path and a stable session identity. Set these explicitly rather than
relying on this repository's personal `.mise.toml` defaults. Cargo, the
repository toolchain, and normal write access to build output are required.

To start a phase, use `"$RDM_BIN" worktree add <roadmap> --project rdm --format
json`, inspect its returned path and existing work, then set `RDM_BIN` to that
worktree's `scripts/rdm-dev.sh`. Keep `RDM_ROOT` and `RDM_SESSION` unchanged.
Use explicit working directories in tool calls. Check `session id` across two
separate calls if the harness creates a new shell each time. `rdm status` and
`rdm commit` take no project flag; never use `--all` to collect another
session's changes.

An external plan repo or sibling worktree may lie outside the host's writable
roots. Request narrowly scoped normal approval when needed. A `codex exec`
that is started from a sandboxed Codex session, as the runtime does, also needs
the host's approval before it can initialize; see
[the decision to use it](../decisions/codex-judgments-run-through-codex-exec.md#why). An unreadable
plan repo is not permission to create a replacement, silently switch projects,
or disable sandboxing. Missing toolchain, authentication, or approval should
be reported with the failed command and the action needed to continue.

## Support matrix

The two Claude columns say how a skill works there: as prose, or by starting a
workflow script. Codex has nothing that runs those scripts, so skills that need
one are withheld, and `rdm agent-config codex --skills` names them. The Codex
`rdm-do` is an alternative with fewer steps, and not a port of Claude's.

The Codex skills are generated from
`rdm-ext-agent-config/src/templates/codex/rdm-<name>.md`. They use ordinary shell
and file tools, the text of your request, and the host's approvals, where the
Claude skills use Claude's tool names, `$ARGUMENTS` and permission flags.

| Skill | Distributed Claude | This repository's Claude | Codex |
| --- | --- | --- | --- |
| rdm-roadmap | Prose | Prose | Manual planning; independent review handoff |
| rdm-do | Hands over to rdm-dispatch-phase | Hands over to rdm-dispatch-phase | Manual implementation → needs-review |
| rdm-revise | Prose | Prose | Document revision with per-comment provenance |
| rdm-land | Prose | Prose | Explicit reviewed landing |
| rdm-review | Review workflow | Review workflow | Withheld; independent human/working host |
| rdm-plan-review | Plan-review workflow | Plan-review workflow | Withheld; independent human/working host |
| rdm-estimate | Estimate workflow | Estimate workflow | Withheld; inspect/estimate manually |
| rdm-backlog | Backlog workflow | Backlog workflow | Withheld; inspect and propose manually |
| rdm-document | Document workflow | Document workflow | Withheld; author docs manually |
| rdm-dispatch-phase | Prose orchestrator (two Workflow calls) | Prose orchestrator (two Workflow calls) | Withheld; one manual rdm-do item. The procedure is prose, but its plan-review and code-review stages are `Workflow` calls Codex has no runtime for. |
| rdm-autopilot | Estimate workflow + prose orchestrator | Estimate workflow + prose orchestrator | Withheld; one manual rdm-do item |

Codex's own review, agent delegation and external tools do not stand in for
the withheld review workflows.
The manual implementation skill provides a precise review handoff and leaves
status `needs-review` until independent review evidence exists. Landing is
never implied by permission to implement.

## Checking that copies coexist

The opt-in `rdm-smoke codex-coexistence` (repository-only crate `rdm-devtools`,
never shipped) creates an isolated temporary HOME and CODEX_HOME, installs a
local skills-only plugin, seeds a distinguishable same-name user skill, and
emits the real repository skill. It asks Codex's actual skill catalog (the
`initialize` / `initialized` / `skills/list` protocol over
`codex app-server --stdio`) to confirm all three enabled copies, then — only
with `--copy-auth-from <login file>`, the explicit credentials consent — starts a
fresh read-only CLI session that explicitly selects the repository path. It
verifies the selected path and plan-review gate, and checks the user skill,
plugin source/cache, marketplace, and repository skill bytes were preserved (on
success and on failure alike). Children see only the temporary HOME/CODEX_HOME,
`/dev/null` git config, and no `RDM_*` variable. Fixtures and non-secret
evidence remain in the printed temp directory (mode 0700; evidence files 0600);
the private login copy (mode 0600) is deleted even when the live check fails,
and catchable interrupts (SIGINT/SIGTERM) and the exec deadline stop the child
process group and delete the copy too. Without `--copy-auth-from` the live
invocation is reported **NOT RUN**, never as passed, and `result.json` records
`liveInvocation: false`. Exit codes: 0 pass, 1 a check failed, 124 a deadline
passed, 130/143 interrupted. SIGKILL or machine failure cannot guarantee
cleanup: if that occurs, remove only `config/auth.json` inside the printed test
directory before keeping or sharing the evidence. No real user/plugin
installation is modified.

```sh
# Discovery/preservation only; no login copied and no live model invocation:
cargo run -q -p rdm-devtools --bin rdm-smoke -- codex-coexistence \
    --rdm /absolute/path/to/rdm --codex /absolute/path/to/codex
# Full live check: explicitly opt in to copying this login into the temp config:
cargo run -q -p rdm-devtools --bin rdm-smoke -- codex-coexistence \
    --rdm /absolute/path/to/rdm --codex /absolute/path/to/codex \
    --copy-auth-from /absolute/path/to/auth.json
# Deadlines (defaults shown): --discovery-timeout-secs 30 --exec-timeout-secs 120
```

`cargo nextest run -p rdm-devtools --test codex_coexistence` exercises the
whole flow hermetically — catalog failures, a discovery timeout, a wrong or
competing live answer, a protected-byte change, the exec timeout, SIGINT and
SIGTERM — against fake `codex`/`rdm` roles of the `rdm-devtools-fixture`
binary and a non-secret login marker, with no Codex, account or network. The
real check is the ignored `codex_coexistence_live` test (set `RDM_CODEX_BIN` and
`RDM_BIN`, optionally `RDM_CODEX_AUTH_FILE`, and run it with
`--run-ignored only`); it fails rather than passing when its prerequisites are
missing. The general-purpose bounded runner stays available as
`cargo run -q -p rdm-devtools --bin rdm-smoke -- run --timeout-secs 120 --private-copy SRC:DEST -- <program> <args>`.

The check keeps `catalog.json`, `events.jsonl`, `answer.json` and `result.json`
for inspection. It shows that asking for a skill by its path works on the command
line. It does not show which copy Codex picks by itself, or what its app and IDE
extension do. Fixture manifests follow the official
[plugin packaging guidance](https://learn.chatgpt.com/docs/build-plugins).
