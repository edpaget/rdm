# Agent definitions

Claude Code starts an agent from a definition, a file in `.claude/agents/` with a name, a model and an effort. rdm writes the definitions through which a planner or an implementer gets the [profile](model-profiles.md) that was resolved for it. `rdm model resolve --format json` names the one to use as `agent`.

The call that starts an agent in Claude Code can name one of the models `opus`, `sonnet`, `haiku` and `fable`. Another model comes from a definition, and so does [the effort](../../decisions/effort-comes-from-agent-definitions.md). The workflow scripts that rdm installs pass both themselves and use no definition, and nothing on the other hosts uses one.

## Efforts

Five definitions stand for an effort each and name no model: `rdm-effort-low`, `rdm-effort-medium`, `rdm-effort-high`, `rdm-effort-xhigh` and `rdm-effort-max`. When the resolved model is one of the four names above, the agent is started through one of these, and the call names the model.

The definition limits none of the agent's tools. Its instructions say to do the task in the prompt and to report the result.

## Other models

A model of any other name, such as `openai/gpt-x`, runs through a definition of its own that names both the model and the effort. The call then names no model, because that would come before the one in the definition.

```toml rdm.toml
default_project = "demo"

[models.profiles.claude.large]
model = "openai/gpt-x"
```

```console
$ rdm model resolve implement --tier large --format json | jq -r .agent
rdm-m-openai-gpt-x-61cc9c80-high
$ rdm agent-config claude --agents --out .
Wrote ./.claude/agents/rdm-m-openai-gpt-x-61cc9c80-high.md
Wrote ./.claude/agents/rdm-m-openai-gpt-x-61cc9c80-xhigh.md
```

The name is `rdm-m-`, the model, a hash and the effort. The model is in lower case, with `-` for each run of other characters than letters and digits, and cut to 32 characters. The hash keeps apart models whose names become the same.

rdm writes one for each such model and effort that a step can get on `claude`: at each tier, with each preset, and on each rung of the [escalation](escalating-steps.md). So there is one for each `agent` that `rdm model resolve` can name with the same settings.

## `rdm-mechanical`

This definition runs one command and copies its output, without judging it. It has two tools, `Bash` and `StructuredOutput`, and names no model. No skill or workflow that rdm installs uses it. It is there for scripts of your own.

## Writing them

| Command | Writes |
|---|---|
| `rdm agent-config claude --skills --out <dir>` | The six fixed ones and those for other models, next to the skills |
| `rdm agent-config claude --agents --out <dir>` | Those for other models alone. It is meant for users of rdm's plugin, which has the five for efforts |
| `rdm agent-config claude --plugin --out <dir>` | The five for efforts, as part of the plugin |
| `rdm agent-config claude --skills --user` | None |

- **Run it again after a change of [`[models]`](model-settings.md),** in the plan repo or in the global file.
- **Files of the same name are overwritten.** Those for models that are no longer in the settings stay and do no harm. To be rid of them, delete `.claude/agents/rdm-m-*.md` first.
- **The settings are those of the plan repo that the command uses,** for all its projects.
- **In the plugin** the five are called `rdm:rdm-effort-<effort>`, because Claude Code puts the plugin's name before them. Those that `--agents` writes belong to the project and keep their names.

Claude Code's own variables, such as `ANTHROPIC_DEFAULT_OPUS_MODEL`, make one of the four names stand for another model. That needs no definition, but changes the model of the main session too.

## When one is missing

- **One for another model:** [the dispatch skill](dispatch.md) [parks the item](escalation.md#the-reason) and says which definition is missing. It does not go on with another model.
- **One for an effort:** the skill starts a general agent with the right model, and reports that it could not set the effort.

Claude Code finds new definitions in a directory it already watches. If `.claude/agents/` did not exist when the session began, start a new session.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `--agents is only supported for the claude platform` | Another host was named, or none | 1 |
| `--agents requires --out` | `--out` is missing | 1 |
| `the argument '--agents' cannot be used with '…'` | It was combined with `--skills`, `--plugin`, `--user` or `--guidance` | 2 |

A wrong value in the settings [is refused](model-settings.md#refusals) before anything is written. When the settings name none but the four models, `--agents` writes nothing, warns that `no model-specific agent definitions are needed`, and exits with 0.
