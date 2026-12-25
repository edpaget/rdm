# Escalating steps

A plan or an implementation that was sent back is worked on again, in the step `plan-revise` or `implement-rework`. Each round that failed moves the [profile](model-profiles.md) of the next one up [a ladder](#the-ladder) of efforts and tiers. Without such a round the two steps get the profile of `plan` and `implement`, unless [the settings](model-settings.md) say something else for them.

## The count

The count is how many rounds were sent back so far. The caller keeps it, and rdm adds the round at hand:

| Option | Meaning |
|---|---|
| `--prior-escalations <n>` | How many earlier rounds counted. `0` when left out |
| `--blocking-finding` | This round follows a review with a finding that holds the work back |
| `--verify-failed` | This round follows a failed [verification](../review/verify-gate.md) |

With either or both of the last two, the count is one higher than `n`. With neither it is `n`, so the round gets the profile of the one before.

An agent's own opinion of its work is no reason to count a round. rdm takes the caller's word for the numbers.

## The ladder

The step starts with the profile it has [at its tier](model-profiles.md#which-tier-a-step-gets). For each one in the count, the first of these that is possible is done:

1. While the effort is below the cap, it goes up to the next one of the host.
2. Otherwise the tier goes up by one. The model is that of the new tier. The effort is the higher of the new tier's and the one reached, but not above the cap.
3. At `frontier` and the cap, nothing changes any more.

```console
$ for n in 0 1 2 3 4 5; do rdm model resolve implement-rework --prior-escalations $n --format json | jq -c '[.escalations, .tier, .model, .effort]'; done
[0,"medium","opus","medium"]
[1,"medium","opus","high"]
[2,"medium","opus","xhigh"]
[3,"large","opus","xhigh"]
[4,"frontier","opus","xhigh"]
[5,"frontier","opus","xhigh"]
$ rdm model resolve implement-rework --host codex --blocking-finding --verify-failed --prior-escalations 1 --format json
{
  "effort": "xhigh",
  "escalations": 2,
  "host": "codex",
  "model": "gpt-6-astra",
  "preset": null,
  "provider": "gpt-6-astra",
  "step": "implement-rework",
  "tier": "large"
}
```

`tier` is the one the ladder ended on. A [preset](model-settings.md#presets) that names a model for the step keeps it on every tier.

## Caps

`[models.escalation]` in the [model settings](model-settings.md#keys) has two keys:

| Key | Default | Meaning |
|---|---|---|
| `cap` | `xhigh` | The highest effort that the ladder reaches |
| `enabled` | `true` | With `false` each round has the profile of the first. The count is still printed. How many rounds there are does not change |

- **A cap that the host does not have** stands for the highest effort the host has. With `cap = "max"` the ladder ends at `max` on `claude` and `pi`, and at `xhigh` on `codex`.
- **A cap below the effort the step starts with** lowers it: from the first failed round on, the step thinks only as hard as the cap allows.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `step '<step>' does not escalate — only plan-revise and implement-rework take an escalation count` | A count above `0`, `--blocking-finding` or `--verify-failed` was given for another step | 1 |
| ``invalid input for `rdm model resolve` — nothing ran: … is not an integer`` | `--prior-escalations` is no whole number | 1 |
| ``failed to parse config: … unknown variant `<cap>`, expected one of …`` | `cap` is no effort. [Other settings](model-settings.md#refusals) are refused in the same way | 1 |
