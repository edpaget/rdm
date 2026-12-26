# Working through a roadmap with pi

With rdm [installed for pi](pi-support.md), one command takes the phases of a roadmap in order, each from its plan to `reviewed`. Nobody is asked: agents review the plans. What the skill does in detail is in [Autopilot](../specs/lane/autopilot.md).

## In a session

```
/skill:rdm-autopilot <roadmap> [--max-phases <n>]
```

pi rates the phases that have no difficulty yet, then works on one after the other until none is left or something stops it. At the end it prints which phases are done, which are parked and why it stopped.

- **It stays on this roadmap and does not touch `main`.** The reviewed phases are on the branch `roadmap/<roadmap>` until you ask for `/skill:rdm-land`.
- **`--max-phases <n>` limits the phases of one run.** Without it a run ends after 50.

All phases are led from one session. pi summarizes it when it gets long. rdm's extension then [names the skills in use](../specs/lane/pi.md#after-a-compaction), so that the model loads them again and finds its place in the record of the run. To avoid it, give `--max-phases 1` and start a new session for each phase. No run over several phases has been measured yet.

## Unattended runs

This does the same without a session on the screen, for hours in which nobody looks:

```bash
pi -p --approve --model acp/claude/opus "/skill:rdm-autopilot <roadmap>" < /dev/null > autopilot.log 2>&1
```

- **`-p`** has pi print its last message, the summary, and end. The log stays empty until then.
- **`< /dev/null`** gives it an empty input. Some schedulers and scripts leave the input open, and pi would wait for its end before it does anything.
- **`--approve`** lets pi load the skills and the extension from the project's `.pi`. You can leave it out if you installed them for all projects, or [trusted the project](pi-support.md#trusting-a-project).
- **`--model`** is the model that leads the run. The agents get theirs [from rdm](pi-support.md#choosing-models).

For one phase or task the prompt is `"/skill:rdm-do <roadmap> <phase> --auto"` or `"/skill:rdm-do --task <task> --auto"`.

### Before you start it

- **Start `pi` once without `-p`,** so that it knows [the models](pi-support.md#the-model-list).
- **Raise Claude's own time limits,** if Claude is behind pi, with [the settings that rdm prints](../specs/lane/pi.md#settings-for-claude-behind-pi). Without them Claude gives up on a long review or implementation while pi runs it to its end. The skill then [asks for the result once more](../specs/lane/dispatch.md#when-the-tools-fail), and the run stops when Claude gives up again.
- **Keep the machine awake.** Sleep cuts the connection to the model.
- **Decide what it may reach.** It has all the rights of your account and asks nothing. [In a container](pi-in-a-container.md#a-run-without-questions) it reaches only what you mount.

## How it ended

Read the summary in the log. `rdm run list --roadmap <roadmap>` lists the runs, and `rdm run show <run>` prints the phases of one, how each ended and why the run stopped.

| Stop reason | What to do |
|---|---|
| `nothing` | Land the reviewed work |
| `escalated (<phase>)` | Look at the reason with `rdm review blocked` and [deal with it](../specs/lane/escalation.md#resuming). Then have the phase finished with `/skill:rdm-do <roadmap> <phase> --auto`, or set it back to `in-progress` and start the roadmap again. Until then every run stops there |
| `budget` | Start again for more phases |
| `blocked-on-dependencies` | Finish and land the roadmap that this one depends on |
| `plan-only-exhausted` | Start again without `--plan-only`, to have the plan carried out |
| `tool-failure (<phase>)` | Remove the cause, such as a usage limit, and start again |
| `unparseable` | Run `rdm next --roadmap <roadmap>` and look at what it says |

[When it stops](../specs/lane/autopilot.md#when-it-stops) explains each. `rdm cost report --roadmap <roadmap>` shows what Claude used in the runs, on the computer where they ran, and [which runs it could not count](../specs/lane/roadmap-costs.md#runs-that-cannot-be-joined).

**The exit status says only how pi ended:**

| Status | Meaning |
|---|---|
| 0 | The leading model finished its last message, also when the roadmap is not done |
| 1 | That message ended with an error, such as a usage limit of the leading model itself. The log then ends with the error and has no summary. It is also 1 when the message was cut off |
| 143, 129 | pi got the signal SIGTERM or SIGHUP |

These are the ones of pi 1.11.0.

## Going on after a stop

Give the same command again. That holds after a failure of the tools, and also when pi was killed or the machine went down. The new run finds in rdm and in the worktree what is there, the files included that a stopped agent left uncommitted, and [goes on from it](../specs/lane/dispatch.md#when-the-tools-fail). Only a parked phase needs you first.

An ended run can leave things behind. None of them stops the next one:

| Left over | What to do |
|---|---|
| A run record that stays `open` | Nothing |
| A draft review, from a save that was cut off | It holds nothing back. Look at it, and delete it with `rdm review delete <review>` |
| Changes in the plan repo that the ended session did not commit | The new run sees them and does not commit them. Find them with `rdm session list`, and commit them with `rdm commit --changeset <id>` |
| A throwaway worktree of a review | Nothing. rdm deletes it when it makes another more than a day later |
