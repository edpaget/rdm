# Model profiles

`rdm model resolve <step>` says which model does a step of the work, and how hard it thinks. A step gets a [tier](#tiers), and on each host a tier stands for a model and an effort. rdm starts no model itself: whoever starts the agent passes on what this command says.

```console
$ rdm model resolve plan
opus
$ rdm model resolve plan --format json
{
  "agent": "rdm-effort-medium",
  "effort": "medium",
  "host": "claude",
  "model": "opus",
  "preset": null,
  "provider": "opus",
  "step": "plan",
  "tier": "medium"
}
```

## Default table

[Model settings](model-settings.md) change it.

| Tier | `claude` | `codex` | `pi` |
|---|---|---|---|
| `small` | `opus`, `low` | `gpt-6-sol`, `medium` | `acp/claude/opus`, `low` |
| `medium` | `opus`, `medium` | `gpt-6-sol`, `high` | `acp/claude/opus`, `medium` |
| `large` | `opus`, `high` | `gpt-6-astra`, `medium` | `acp/claude/opus`, `high` |
| `frontier` | `opus`, `xhigh` | `gpt-6-astra`, `xhigh` | `acp/claude/opus`, `xhigh` |

A model is named as its host names it, for pi `<provider>/<id>`. A tier need not be equally strong on two hosts.

## Steps

| Step | Tier without `--tier` | Lowest tier | The work |
|---|---|---|---|
| `plan` | `medium` | `medium` | Writing a plan |
| `plan-revise` | `medium` | `medium` | Changing it after a review |
| `implement` | `medium` | `small` | Carrying it out |
| `implement-rework` | `medium` | `small` | Changing the result after a review or a failed verification |
| `review-find` | `medium` | `medium` | Looking for problems, as a reviewer |
| `review-verify` | `large` | `medium` | Checking what reviewers found, as the refuter |
| `review-consolidate` | `large` | `medium` | Merging findings that say the same |
| `estimate` | `small` | `small` | Rating how hard a phase is |
| `mechanical` | `small` | `small` | Running commands and copying their output. No skill or workflow that rdm installs asks for it |
| `review-find-cross` | none | none | Looking for problems with a model of [a second provider](model-settings.md#a-second-provider) |

`review-find-cross` has the tier of `review-find`, but no model until one is set.

A project can set other tiers and lowest tiers. `plan-revise` and `implement-rework` [escalate](escalating-steps.md): rounds that failed raise their effort, and then their tier.

## Tiers

`small`, `medium`, `large` and `frontier`, from the weakest to the strongest. A phase can record [the tier that suits it](../plan-data/phase-file.md#fields), but this command reads no phase. The caller passes the tier on. Tasks record none.

By default no step starts at `frontier`, and no difficulty gives it. It takes `--tier`, a phase's own `model`, a setting, or several failed rounds of a step that escalates.

## Which tier a step gets

The first of these that is given:

1. `--tier <tier>`.
2. The step's key in [`[models.steps]`](model-settings.md#keys). `plan-revise` and `implement-rework` have keys of their own, and fall back on those of `plan` and `implement`. `review-find-cross` uses that of `review-find`.
3. The tier in the table above.

If that is below the lowest tier of the step, the step gets the lowest tier. `plan --tier small` is therefore planned at `medium`.

## The refuter's floor

`review-verify` also takes `--item-tier <tier>`, the tier of the phase under review. The refuter then gets at least the tier that implements such a phase. The option only raises the tier.

```console
$ rdm model resolve review-verify --item-tier small --format json | jq -c '[.tier, .effort]'
["large","high"]
$ rdm model resolve review-verify --item-tier frontier --format json | jq -c '[.tier, .effort]'
["frontier","xhigh"]
```

It compares tiers, not models. A [preset](model-settings.md#presets) that names a model or effort for one of the two steps is applied afterwards, and can still make the refuter the weaker one.

## The host

`--host` is `claude`, `codex` or `pi`, and `claude` when it is left out. No setting changes that, because each host knows which one it is.

| Host | Efforts |
|---|---|
| `claude`, `pi` | `low`, `medium`, `high`, `xhigh`, `max` |
| `codex` | `low`, `medium`, `high`, `xhigh` |

Which of these a model has is for the host to say. rdm does not check it, nor that the host offers the model.

## What the commands print

`rdm model resolve` prints the model alone, so that a script can write `model=$(rdm model resolve plan)`. `RDM_FORMAT` and [`default_format`](../plan-data/configuration.md#keys) change that as for other commands. A script that may run where they are set passes `--format human`.

In JSON, `step`, `host`, `tier`, `model` and `effort` say what was asked and answered. The others are:

- `preset`: the [preset](model-settings.md#choosing-a-preset) in use, or `null`.
- `provider`: the [label](model-settings.md#provider-labels) of the model's provider.
- `agent`: the [agent definition](agent-definitions.md) to start it through, for `claude` alone.
- `escalations`: the [count](escalating-steps.md#the-count), for the two steps that escalate.

`rdm model show` prints the table of one host, the settings, and what each step gets without `--tier`. In JSON `profiles` holds the table, `steps` the steps, and each setting has a key of its own.

Both work without a plan repo, from the user's own settings and the defaults.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `invalid dispatch step: '<step>' (expected …)` | There is no such step | 1 |
| `invalid host: '<host>' (expected claude, codex or pi)` | There is no such host | 1 |
| `invalid model tier: '<tier>' (expected small, medium, large, or frontier)` | `--tier` or `--item-tier` is no tier | 1 |
| `--item-tier applies only to review-verify, not '<step>'` | It was given for another step | 1 |
| `the following required arguments were not provided: <STEP>` | The step is missing | 2 |

[Model settings](model-settings.md#refusals) lists what is refused in the settings and for a preset, and [escalating steps](escalating-steps.md#refusals) what is for a count.
