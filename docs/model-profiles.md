# Model + effort profiles

`rdm model resolve <step>` turns a dispatch step into a **profile**: a model id
plus a reasoning effort, for one host. The policy lives in the `models`
extension's crate, `rdm-ext-models/src/policy.rs`; the CLI is a thin view
over it.

Where the effort is consumed: `rdm-dispatch-phase` resolves every role with
`--format json` and runs the planner and implementer as the `rdm-effort-<effort>`
agent definitions plus the resolved model, and passes `findEffort`/`verifyEffort`
to the review engines' finders and refuters; the Codex runtime runs every
judgment at the `--host codex` profile's model and effort
([`codex-runtime.md`](codex-runtime.md)). For pi, the caller resolves with
`--host pi` and passes the model and effort to the same review engines.

## Tiers

Four tiers, smallest first: `small < medium < large < frontier`. Phases and
tasks keep storing `model: small|medium|large` (no migration); `frontier` is
accepted wherever a tier is parsed (`--tier`, phase `--model`,
`[models.steps]`, `review_floor`) but **no built-in default and no difficulty
ever resolves to it** — reaching it takes an explicit operator choice.

## Default table

| Tier | claude | codex | pi |
|---|---|---|---|
| small | opus @ low | gpt-6-sol @ medium | acp/claude/opus @ low |
| medium | opus @ medium | gpt-6-sol @ high | acp/claude/opus @ medium |
| large | opus @ high | gpt-6-astra @ medium | acp/claude/opus @ high |
| frontier | opus @ xhigh | gpt-6-astra @ xhigh | acp/claude/opus @ xhigh |

Each host's four rungs are points on that host's own cost/quality frontier,
with effort as the main axis; tiers are not aligned across hosts. The
rationale, and why no default is Sonnet, Fable, Haiku or `gpt-6-luna`, is the
`model-effort-profiles` roadmap's "Benchmark evidence" section. An operator can
still map any model in config.

The Codex ids were confirmed against the installed catalog: `codex-cli
0.155.1`, `codex debug models`, 2026-09-23 — `gpt-6-astra`, `gpt-6-sol` and
`gpt-6-luna` listed (no `gpt-6-terra`), each supporting efforts `low`,
`medium`, `high`, `xhigh`, `max`.

A `pi` model is named as pi names it, `<provider>/<id>`. The defaults are
Claude over ACP at the `claude` host's efforts; set `[models.profiles.pi]` to
run on any other model pi offers.

## Efforts per host

- `claude`: `low`, `medium`, `high`, `xhigh`, `max` (`claude --effort`).
- `codex`: `low`, `medium`, `high`, `xhigh`. `max` is refused because the
  shipped Codex runtime's process guard rejects it, and rdm never emits an
  effort its runtime will not run.
- `pi`: `low`, `medium`, `high`, `xhigh`, `max`. pi's own two lowest thinking
  levels, `off` and `minimal`, are not rdm efforts. Which of the five a model
  runs at depends on the model.

An unknown effort fails when `rdm.toml` loads (the error lists the five valid
values); a host-unsupported one fails validation with
`invalid value 'max' for 'models.profiles.codex.<tier>.effort' — valid values:
low, medium, high, xhigh`. `rdm model` refuses to run over such a config rather
than falling back to defaults.

## Choosing the host

`rdm model resolve` and `rdm model show` take `--host claude|codex|pi`, default
`claude`. There is no config key: each runtime knows which host it is.

```bash
rdm model resolve plan --tier small --format json
# {"step":"plan","host":"claude","preset":null,"tier":"medium","model":"opus","effort":"medium","provider":"opus","agent":"rdm-effort-medium"}
rdm model resolve review-verify --host codex     # gpt-6-astra
rdm model show --host codex
rdm model resolve implement --host pi           # acp/claude/opus
```

Plain-text `resolve` output stays a bare model id, so
`model=$(rdm model resolve …)` consumers are unaffected.

## Configuration

```toml
[models]
small = "opus"                 # legacy form: claude model only, default effort
review_floor = "medium"
plan_floor = "medium"          # floor for plan and plan-revise (default medium)
[models.steps]
implement = "large"
[models.escalation]
cap = "xhigh"                  # highest effort an escalated round reaches (default xhigh)
enabled = true                 # false: escalating steps stay at rung 0 (default true)
[models.profiles.claude.large]
effort = "xhigh"
[models.profiles.codex.frontier]
model = "gpt-6-astra"
effort = "xhigh"
[models.profiles.pi.medium]
model = "openai/gpt-x"         # <provider>/<id>, as pi names it
[models.cross_find]            # turns on the review-find-cross step
model = "openai/gpt-x"
effort = "high"                # optional; must be valid on every host
[models.providers]             # model-id prefix -> provider label
"openai/" = "openai"
"claude-" = "anthropic"
```

Per host and tier:

- **model**: profile `model` → (claude only) legacy `[models] small/medium/large`
  → built-in table.
- **effort**: profile `effort` → built-in table.

A partial profile keeps the other field's fallback. The legacy keys set only
the `claude` host's model at the tier's default effort; they never affect
`codex` or `pi` (they have always held Claude aliases, which Codex rejects and
pi names differently). There is no legacy key for `frontier`.

## Tier resolution

1. The caller's `--tier` hint, else the `[models.steps]` override, else the
   step's default (`plan`/`implement`/`review-find` medium, `review-verify`
   and `review-consolidate` large, `mechanical` small). `plan-revise` and
   `implement-rework` fall back to their base step's `[models.steps]`
   override (`plan` / `implement`) and default. `review-find-cross` has no
   `[models.steps]` key of its own: its tier is `review-find`'s, always.
2. Clamp up to the step's floor: `plan` and `plan-revise` to `plan_floor`
   (default **medium**, so planning below medium is an explicit opt-in:
   `[models] plan_floor = "small"`);
   `review-find`/`review-find-cross`/`review-verify`/`review-consolidate` to
   `review_floor` (default medium);
   `implement` and `implement-rework` follow the item tier and `mechanical`
   is unfloored.
3. Map the tier to the host's profile.

An invalid `plan_floor` (not a tier name) fails when `rdm.toml` loads.

## Cross-provider finder (`review-find-cross`)

`review-find-cross` sizes a review finder that runs **in addition to** the
`review-find` finders, on a different provider's model. A tier alone would
resolve to the same model as `review-find`, so the step is on **only when a
model is configured for it**:

- `[models.cross_find] model` (host-agnostic: it applies on every host), or
- a preset role override `[models.presets.<name>.<host>.steps.review-find-cross]`
  with a `model`.

`[models.steps]` cannot turn it on, and it does **not** inherit
`review-find`'s preset role override, so the built-in `fable` preset leaves
it off.

When on:

- **tier**: `review-find`'s resolved tier (hint, else `[models.steps]
  review-find`, else medium), floored by `review_floor`.
- **model**: the preset override's `model`, else `[models.cross_find] model`.
- **effort**: the preset override's `effort`, else `[models.cross_find]
  effort`, else that tier's profile effort.

When unset, `rdm model resolve review-find-cross --format json` reports the
tier it would run at with `"model": null, "effort": null, "provider": null`;
the text form prints nothing on stdout (so `model=$(rdm model resolve
review-find-cross)` is empty), a one-line note on stderr, and exits 0.
`rdm model show` lists it as `review-find-cross: unset` (JSON: nulls).

A `[models.cross_find] effort` must be accepted by **every** host, since the
table applies on all of them: `max` fails at load with `invalid value 'max'
for 'models.cross_find.effort'`. A per-host `max` is still available through
a preset's `claude.steps.review-find-cross` or `pi.steps.review-find-cross`.

```bash
rdm model resolve review-find-cross --format json
# {"step":"review-find-cross","host":"claude","preset":null,"tier":"medium","model":null,"effort":null,"provider":null}
```

## Provider labels

Every resolved profile carries a `provider` label, in `rdm model resolve
--format json` and in each `rdm model show` `steps` entry. It comes from
`[models.providers]`, a map from model-id prefix to label:

```toml
[models.providers]
"openai/" = "openai"
"openai/o" = "openai-reasoning"
"claude-" = "anthropic"
```

The label of the **longest** prefix the model id starts with wins, so
nested prefixes are deterministic. An unmapped id reports `provider` equal to
the full model id; with no map (the default), every model is its own
provider (`"provider": "opus"`). Keys containing `/` must be quoted in TOML.
An empty label fails at load. Labels are for routing and recording only:
rdm attaches no behavior to them.

## Refuter clamp

A refuter weaker than the generator it checks degrades it (arXiv
2607.21656), so `rdm model resolve review-verify` takes `--item-tier <T>`:
the tier of the item under review. It is distinct from `--tier`, which is a
hint that outranks `[models.steps]`; `--item-tier` never replaces the
configured refuter tier, it only raises it:

```
tier = max(resolve_tier(review-verify, hint), resolve_tier(implement, T))
```

The refuter's resolved tier is therefore never below the implementer's for
that item. The shipped defaults pass for every item tier — a frontier item
gets a frontier refuter — and a `[models.steps] review-verify = "small"` pin
(with `review_floor = "small"`) still yields a `large` refuter for a `large`
item. Without `--item-tier`, `review-verify` resolves exactly as before.

```bash
rdm model resolve review-verify --item-tier frontier --format json
# {"step":"review-verify","host":"claude","preset":null,"tier":"frontier","model":"opus","effort":"xhigh","provider":"opus","agent":"rdm-effort-xhigh"}
```

The clamp acts on **tiers only**. A preset role override that pins
`review-verify`'s or `implement`'s model or effort is applied after the
clamp and sits outside it: the profile is the clamped tier's profile with the
`review-verify` override layered on, so an override can still put the
refuter on a different model or effort than the implementer's.

`--item-tier` on any other step fails with `--item-tier applies only to
review-verify, not '<step>'` (`rdm_ext_models::Error::ItemTierNotApplicable`).

## Escalating steps (plan-revise, implement-rework)

Two steps resolve a profile for a **retry round** rather than a first pass:

| Step | Base step | Used for |
|---|---|---|
| `plan-revise` | `plan` | a plan-revise round after a plan review |
| `implement-rework` | `implement` | a code-rework round after a code review or a failed verification gate |

With no escalation (rung 0) each resolves to its base step's profile at the
item tier: the base step's preset role override applies, then the escalating
step's own preset override (`steps.plan-revise` / `steps.implement-rework`)
is layered on top, field by field. Tier choice uses the `--tier` hint, else
`[models.steps] plan-revise|implement-rework`, else the base step's
`[models.steps]` key, else the base step's default, then the base step's
floor.

### The escalation count

The ladder is a pure function of the **escalation count**: the number of
rounds so far, including this one, that carried an external escalating
signal. A signal is a surviving blocking finding from the plan or code
review, or a failed verification gate — never a model's self-assessment.
The caller passes the earlier rounds' count and this round's signals; core
adds them:

- `--prior-escalations <n>`: escalating rounds before this one (default 0).
- `--blocking-finding`: this round follows a surviving blocking review
  finding.
- `--verify-failed`: this round follows a failed verification gate.

`count = prior + 1` if either signal is set, else `prior`. Both signals in
one round count once. A round with no signal therefore resolves to the same
profile as the round before it, and a round with one climbs one rung past
it.

Passing any of the three to a step that does not escalate fails with
`step '<step>' does not escalate — only plan-revise and implement-rework take
an escalation count` (`rdm_ext_models::Error::StepDoesNotEscalate`).

### The ladder

Each rung of the count:

1. If the effort is below the cap, raise it to the host's next accepted
   effort (`low < medium < high < xhigh < max`).
2. Otherwise, if a higher tier exists, move to it: take that tier's rung-0
   model, with effort the higher of that tier's effort and the effort reached
   so far — a tier climb never lowers effort — bounded by the cap.
3. Otherwise (frontier, at the cap) the ladder is exhausted: further rungs
   resolve to the same profile, never past it.

An escalated profile never exceeds the cap, even when a configured base
effort did.

**The cap** is `[models.escalation] cap`, default `xhigh`, so nothing
escalates to `max` unless configured. It is clamped per host to the host's
highest accepted effort: `cap = "max"` reaches `max` on `claude` and `pi` and
stays `xhigh` on `codex`. An unknown effort fails when `rdm.toml` loads.

**Turning escalation off.** `[models.escalation] enabled = false` stops the
ladder: `plan-revise` and `implement-rework` resolve their rung-0 profile on
every round, whatever the count. The count is still computed and reported
(`escalations` in the JSON), and a non-zero count on a non-escalating step is
still an error. The number of rounds does not depend on it; only the profile
each round runs on stays put. The key defaults to `true`; a non-boolean value
fails when `rdm.toml` loads.

Worked example, `implement-rework --tier medium` on the default `claude`
table:

| Count | Tier | Profile |
|---|---|---|
| 0 | medium | opus @ medium |
| 1 | medium | opus @ high |
| 2 | medium | opus @ xhigh |
| 3 | large | opus @ xhigh |
| 4+ | frontier | opus @ xhigh (exhausted) |

```bash
rdm model resolve implement-rework --tier medium --blocking-finding --format json
# {"step":"implement-rework","host":"claude","preset":null,"tier":"medium","model":"opus","effort":"high","provider":"opus","agent":"rdm-effort-high","escalations":1}
```

`--format json` carries `escalations` (the count, `0` included) for the two
escalating steps only; the other steps' JSON is unchanged. `tier` is the
tier the ladder ended on. The text form stays a bare model id.

## Presets

A **preset** is a named, sparse overlay on the profile table. It changes what
a tier or a role *runs on*, never which tier is picked: tier resolution above
(hint, `[models.steps]`, defaults, `plan_floor`, `review_floor`) is untouched.

With no preset the policy is exactly the one described above. How a run picks
a preset is under [Selecting a preset](#selecting-a-preset).

```toml
[models.presets.fable-build.claude.steps.plan]
model = "fable"
[models.presets.fable-build.claude.steps.implement]
model = "fable"
effort = "high"
[models.presets.cheap.claude.tiers.large]
model = "opus"
effort = "medium"
```

Per host, a preset holds `tiers.<tier>` overrides (applied to every step that
resolves to that tier) and `steps.<step>` overrides (applied to that role at
whatever tier it resolves to; step keys use the kebab-case names `plan`,
`implement`, `review-find`, `review-verify`, `review-consolidate`,
`mechanical`, `plan-revise`, `implement-rework`, `review-find-cross`;
`plan-revise` and `implement-rework` are layered over their base step's
override, while `review-find-cross` is layered over `[models.cross_find]` and
does not inherit `review-find`'s — see
[Cross-provider finder](#cross-provider-finder-review-find-cross)). Each field of the resolved profile layers independently:

- **model**: preset `steps.<step>.model` → preset `tiers.<tier>.model` →
  the configured-or-default profile model.
- **effort**: preset `steps.<step>.effort` → preset `tiers.<tier>.effort` →
  the configured-or-default profile effort.

So a preset that only says "implement runs on fable" inherits its effort from
the tier the item resolved to, and a role override that sets only `model`
still picks up a tier override's `effort`.

### Built-in presets

Core ships two presets for the `claude` host; the `codex` and `pi`
hosts have none.

| Preset | Roles on `fable` (claude) | Left on the profile table |
|---|---|---|
| `fable` | `plan`, `implement`, `review-find`, `review-verify`, `review-consolidate` | `mechanical` |
| `fable-build` | `plan`, `implement` | the three review roles, `mechanical` |

Neither sets an effort, so each role keeps the effort of its resolved tier.
Neither sets `plan-revise` or `implement-rework`: those inherit `fable` through
their base steps' (`plan` / `implement`) role overrides.

A `[models.presets.<name>]` table whose name is a built-in's **replaces** that
built-in entirely; the two are not merged. Asking for a name that is neither
built in nor configured fails (see below).

### Selecting a preset

`rdm model resolve` and `rdm model show` pick at most one preset per run. The
first of these that applies wins:

1. `--preset <name>` on the command line.
2. A non-blank `RDM_MODEL_PRESET` environment variable.
3. The `preset` key of the `[models]` table.
4. Otherwise, no preset.

```toml
[models]
preset = "fable-build"   # the default for every model command in this repo
```

Some details:

- **`--no-preset`** selects no preset for that one invocation, whatever the
  env var or config key say. It is a separate flag rather than a reserved
  value such as `none`, so every string stays a usable preset name. It
  cannot be combined with `--preset`.
- **A blank env var** (empty or whitespace only) counts as unset and falls
  through to the config key. A parent session can export `RDM_MODEL_PRESET=`
  to go back to the config default. The env var has no "none" value; use
  `--no-preset`.
- **The `preset` key** lives in `[models]`, so it follows the wholesale repo
  vs global rule below: a repo `[models]` table hides the global one's
  `preset` too. It is set by editing `[models]`, not through
  `rdm config get/set`. `rdm model show` displays the active selection.
- **Only the winning layer is checked.** An unknown name fails the command
  and names where it came from and the presets that exist, e.g.
  `unknown model preset 'nope' (from the RDM_MODEL_PRESET environment
  variable) — available presets: fable, fable-build`. The other sources read
  `--preset flag` and `[models] preset config key`. A bad config key does not
  fail a run whose flag or env var names a valid preset. An empty
  `--preset ""` is an unknown name, not "no preset".

What the output shows:

- `rdm model resolve <step> --format json` carries `"preset"`: the active
  preset's name, or `null` when none is selected. The text form stays a bare
  model id, so `model=$(rdm model resolve …)` consumers are unaffected.
- `rdm model show --format json` carries `"preset"` (name or `null`) and
  `"presets"`, every selectable name, built in and configured, sorted. The
  list does not depend on the selection.
- `rdm model show` text output starts with `preset: <name> (from
  flag|env|config)` (or `preset: none`) and `presets: fable, fable-build, …`.
- `rdm model show` lists `plan_floor: <tier>`, `escalation_cap: <effort>`
  and `escalation_enabled: true|false` after `review_floor:` (JSON:
  `plan_floor`, `escalation_cap`, the configured cap before the per-host
  clamp, and `escalation_enabled`, a boolean), and its per-step lines and `steps` entries
  include `plan-revise` and `implement-rework` at rung 0.
- In `model show`, the per-step lines and `steps` entries include the
  preset's role overrides. The tier lines (`small:` … `frontier:`, and the
  JSON `profiles` / `small` … `frontier` fields) show the tier layer only:
  the configured-or-default profile with the preset's `tiers` overrides,
  without its `steps` overrides.

### Global vs repo config

Presets live inside `[models]`, so they follow its existing wholesale
precedence: a repo `rdm.toml` `[models]` table — even one with no presets —
hides every preset in the global config's `[models]`; a repo with no
`[models]` table inherits the global presets. There is no deep merge.

### Validation

Preset efforts are validated when the config loads, like profile efforts. A
host-unsupported effort fails naming the key, e.g.
`invalid value 'max' for 'models.presets.<name>.codex.steps.review-find.effort'`
or `… 'models.presets.<name>.codex.tiers.small.effort' — valid values: low,
medium, high, xhigh`.

## Agent definitions for non-alias models

Claude Code's `Agent` tool takes a per-call `model`, but only one of the four
aliases `opus`, `sonnet`, `haiku` and `fable`. It refuses anything else on
the client side, including a full id such as `claude-opus-5-5` or a gateway id
such as `openai/gpt-x`. A custom agent definition's `model:` and `effort:`
frontmatter, by contrast, carry any id and any effort verbatim. So a role
dispatched through the `Agent` tool (the planner, implementer, plan-reviser
and rework implementer) runs on a non-alias id only through a definition that
names that id.

### The `agent` field

On the `claude` host, `rdm model resolve --format json` reports `agent`, the
definition the dispatch goes through. Core names it from the resolved model
id and effort alone:

- **Alias model**: `rdm-effort-<effort>`, the static effort definition. The
  caller still passes the alias as the per-call `model`.
- **Any other id**: `rdm-m-<slug>-<hash8>-<effort>`, a generated definition
  that carries the id. The caller dispatches it by `subagent_type` with no
  per-call `model`. `<slug>` is the id lowercased, with each run of
  characters outside `[a-z0-9]` replaced by one `-`, trimmed and cut to 32
  characters. `<hash8>` is the first 8 hex digits of the id's SHA-256, so two
  ids that slug alike (`openai/gpt-5.1`, `openai/gpt-5-1`) still get
  different names.

```bash
rdm model resolve implement --format json
# {"step":"implement","host":"claude","preset":null,"tier":"medium","model":"openai/gpt-x","effort":"medium","provider":"openai/gpt-x","agent":"rdm-m-openai-gpt-x-61cc9c80-medium"}
```

`agent` is absent on the `codex` and `pi` hosts and for an unset `review-find-cross`.
The text form stays a bare model id.

### The generated definitions

Each generated definition has `name`, `description`, `model:` (the id, JSON
quoted so ids containing `:` or `#` survive) and `effort:` frontmatter, and
the same body as the `rdm-effort-*` definitions. rdm writes one per
(non-alias model, effort) pair the `[models]` policy can resolve to on
`claude`. That covers every step, tier hint, `--item-tier`, preset (none,
each built-in, each configured) and escalation rung up to the cap, so every
`agent` that `rdm model resolve` reports has a definition. A policy that uses
only aliases, such as the default one, generates none.

`[models]` is plan-repo-wide: it is the repo `rdm.toml`'s table, falling back
to the global config's, and `--project` does not change the set. Both are
loaded strictly, as `rdm model` loads them, so an invalid `[models]` table
fails the emit.

### Emitting them

Run either command in the dispatching repo, with `RDM_ROOT` (or `--root`)
naming the plan repo:

```bash
# Raw-skills channel: writes them into .claude/agents/ beside the static definitions.
rdm agent-config claude --skills --out .
# Plugin channel: writes only the generated definitions into .claude/agents/.
rdm agent-config claude --agents --out .
```

`--agents` is for a plugin install, which never runs `--skills`. It is
Claude-only and requires `--out`.

**Re-run after any change to `[models]`**, in the repo or the global config.
That includes profiles, the legacy tier keys, `[models.steps]`, the floors,
the escalation cap, `[models.cross_find]`, presets and the `[models] preset`
key. Re-running does not delete definitions for ids that are no longer
configured. They are harmless, but to prune them, delete
`.claude/agents/rdm-m-*.md` before re-running.

**Restart caveat.** Claude Code watches only the `agents` directories that
existed when the session started. If the definitions are the first files in a
new `.claude/agents/` directory, they resolve only after a restart.

**Plugin-channel names.** The generated definitions are project-scoped, so
their names have no `rdm:` prefix on either channel. The static
`rdm-effort-*` definitions shipped by the plugin load as
`rdm:rdm-effort-<effort>`.

### The alias-remapping fallback

To avoid generating definitions, remap the aliases instead:
`ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`,
`ANTHROPIC_DEFAULT_HAIKU_MODEL` and `ANTHROPIC_DEFAULT_FABLE_MODEL` point an
alias at another id, and `[models]` keeps naming the alias. This allows at
most four ids per session, and it remaps the main session's model too, not
only the dispatched roles.
