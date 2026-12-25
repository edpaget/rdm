# Model settings

The `[models]` table changes [which model does a step](model-profiles.md) and how hard it thinks. It is in `rdm.toml` of the plan repo, or in the user's [global file](../plan-data/configuration.md#files), and is edited by hand: `rdm config` does not set it. The table of the plan repo replaces the global one as a whole, presets included.

```toml rdm.toml
default_project = "demo"

[models]
plan_floor = "small"
preset = "careful"

[models.steps]
implement = "large"

[models.profiles.claude.large]
effort = "xhigh"

[models.presets.careful.claude.steps.implement]
model = "fable"

[models.cross_find]
model = "openai/gpt-x"

[models.providers]
"openai/" = "openai"
```

```console
$ rdm model show
preset: careful (from config)
presets: careful, fable, fable-build
host: claude
small: opus @ low
medium: opus @ medium
large: opus @ xhigh
frontier: opus @ xhigh
review_floor: medium
plan_floor: small
escalation_cap: xhigh
escalation_enabled: true
Step                Model         Effort
plan                opus          medium
implement           fable         xhigh
review-find         opus          medium
review-verify       opus          xhigh
mechanical          opus          low
review-consolidate  opus          xhigh
plan-revise         opus          medium
implement-rework    fable         xhigh
review-find-cross   openai/gpt-x  medium
estimate            opus          low
```

`rdm model show` prints the tiers with what the preset changes in them, and the steps with all of it.

## Keys

All are optional, and all are under `[models]`.

| Key | Values | Meaning |
|---|---|---|
| `steps.<step>` | A tier | The [tier of a step](model-profiles.md#which-tier-a-step-gets). There is none for `review-find-cross` |
| `plan_floor` | A tier, `medium` by default | The lowest tier of `plan` and `plan-revise` |
| `review_floor` | A tier, `medium` by default | The lowest tier of the four `review-…` steps |
| `profiles.<host>.<tier>` | `model`, `effort` | See [profiles](#profiles) |
| `small`, `medium`, `large` | A model | An older form of the same, for `claude` |
| `escalation.cap`, `escalation.enabled` | An effort; `true` or `false` | See [escalating steps](escalating-steps.md#caps) |
| `presets.<name>.<host>.tiers.<tier>`, `presets.<name>.<host>.steps.<step>` | `model`, `effort` | See [presets](#presets) |
| `preset` | The name of a preset | See [choosing a preset](#choosing-a-preset) |
| `cross_find` | `model`, `effort` | See [a second provider](#a-second-provider) |
| `providers` | A label for each beginning of a model's name | See [provider labels](#provider-labels) |

Claude Code runs some models only through a file that rdm writes. After a change of `[models]`, [write them again](agent-definitions.md#writing-them).

## Profiles

A profile is the model and the effort of one tier on one host. Each of the two comes from the first of these that has it:

1. `profiles.<host>.<tier>`.
2. For a model on `claude`: `small`, `medium` or `large`.
3. The [default table](model-profiles.md#default-table).

So a profile with a model alone keeps the effort of the default.

## Presets

A preset is a named set of changes that a run can choose. It changes what a tier or a step runs on, and not which tier a step gets. A model and an effort each come from the first of these that has one:

1. `steps.<step>` of the preset, whatever the tier of the step.
2. `tiers.<tier>` of the preset, for every step at that tier.
3. The [profile](#profiles).

`plan-revise` and `implement-rework` take over what the preset says for `plan` and `implement`, unless it says something for them. `review-find-cross` does not take over what it says for `review-find`.

Two presets are built in. Both are for `claude` and set no effort:

| Preset | Steps that run on `fable` |
|---|---|
| `fable` | `plan`, `implement`, `review-find`, `review-verify`, `review-consolidate`, and so `plan-revise` and `implement-rework` |
| `fable-build` | `plan` and `implement`, and so `plan-revise` and `implement-rework` |

Neither changes `estimate`, so a costlier model for the work does not raise the cost of rating it.

A preset of the same name in the settings replaces the built-in one as a whole.

## Choosing a preset

The first of these that is given decides:

1. `--preset <name>`, or `--no-preset` for none.
2. `RDM_MODEL_PRESET`, unless it is blank.
3. The key `preset`.

Without any there is no preset. A wrong name is refused only where it decides: a wrong `preset` in the settings does no harm to a command with `--preset`.

## A second provider

`review-find-cross` stands for reviewers that look at a change in addition to the others, on a model of another provider. The step is off until it has a model, from `cross_find` or from `steps.review-find-cross` of the preset in use. The preset comes first. A tier or an effort does not turn it on.

It gets the tier of `review-find`, and the effort of that tier unless one is set. `cross_find` holds for every host, so its effort has to be one that each host has, and `max` is refused. A preset can set `max` for `claude` or `pi`.

While it is off, `rdm model resolve review-find-cross` prints no model, or `null` in JSON. It writes a warning to stderr and exits with 0.

```console
$ rdm model resolve review-find-cross
openai/gpt-x
$ rdm config set default_format human
Set default_format = human in repo config
$ RDM_MODEL_PRESET=fable rdm model resolve plan-revise
fable
```

## Provider labels

`providers` maps the beginning of a model's name to a label, which `rdm model resolve --format json` prints as `provider`. The longest beginning that fits counts. A model that none fits is its own label. A label changes nothing in what rdm resolves.

## Refusals

`rdm model` checks the whole table, and so does `rdm agent-config claude` when it [writes definitions for models](agent-definitions.md#writing-them). They then exit with 1. Other commands do not check it.

| Message | Cause |
|---|---|
| `unknown model preset '<name>' (from the …) — available presets: …` | The preset in use does not exist. The message says where the name is from. `rdm agent-config` does not refuse this |
| `invalid value '<effort>' for 'models.<key>.effort' — valid values: …` | The host does not have the effort |
| `invalid value '' for 'models.providers."<beginning>"' …` | The label is empty |
| `failed to parse config: …` | `rdm.toml` is not valid TOML, or a value in it is of the wrong kind, such as a tier or an effort that does not exist |
| `invalid config at <path>: …`, `failed to read <path>: …` | The same in the global file, or it cannot be read. This is refused also when the plan repo has its own table |

`--preset` together with `--no-preset` exits with 2.

A key that rdm does not know has no effect. The commands above print ``warning: unknown key `models.<key>` in <file> is ignored`` and go on.
