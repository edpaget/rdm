# The autonomous lane

rdm comes with skills and workflow scripts with which a coding agent does planned work: it plans a phase or task, has the plan reviewed, implements it and has the change reviewed. These pages say what they take, what they return and how they fail.

## Driving work

| Page | Covers |
|---|---|
| [Autopilot](autopilot.md) | How one roadmap is worked through without a person, and what stops it |
| [Dispatching a phase](dispatch.md) | The way of one phase or task from its plan to `reviewed` |
| [Triage](triage.md) | What becomes of each comment of a review |
| [Escalation](escalation.md) | When a person is asked, and where the question is found |

## Models

| Page | Covers |
|---|---|
| [Model profiles](model-profiles.md) | Which model does a step of the work, and how hard it thinks |
| [Escalating steps](escalating-steps.md) | How a step that has to be repeated gets a stronger profile |
| [Model settings](model-settings.md) | The `[models]` table: other models, presets and reviewers of a second provider |
| [Agent definitions](agent-definitions.md) | The files through which Claude Code runs an agent on such a profile |

## The review

| Page | Covers |
|---|---|
| [Review pipeline](review-pipeline.md) | The way from reviewers to an outcome, and what happens when an agent fails |
| [Reviewers](reviewers.md) | Who looks for what, and which of them run |
| [Findings](finding.md) | What a reviewer reports, and the evidence it has to give |
| [Judging criteria](criteria.md) | The table that says whether each acceptance criterion holds |
| [Verdicts](verdicts.md) | How each finding is checked, and what the check can say |
| [Outcomes](outcomes.md) | What holds the work back, and when a person has to decide |
| [Old violations](old-violations.md) | What becomes of a rule that a touched file broke before the change |
| [Reproductions](reproductions.md) | When the code under review is run, and where |
| [Re-reviews](re-reviews.md) | What is reviewed again after more commits |
| [Recorded reviews](recorded-reviews.md) | The commands that store a review in the plan repo |
| [Comment format](comment-format.md) | The form of the comments that agents leave |

## The engines

| Page | Covers |
|---|---|
| [Workflow scripts](engines.md) | The six scripts, what they are given, and the commands they return |
| [The code review script](code-review-engine.md) | Arguments and result of `rdm-wf-review-refute-fix` |
| [The plan review script](plan-review-engine.md) | Arguments and result of `rdm-wf-plan-review` |
| [Sweeps](sweep.md) | How `rdm-wf-standards-sweep` looks for broken rules in code that nobody is changing, and proposes tasks |
| [Scripts for estimates, tasks and documentation](batch-engines.md) | The same for `rdm-wf-estimate`, `rdm-wf-backlog` and `rdm-wf-document` |

## What it costs

| Page | Covers |
|---|---|
| [Run costs](run-costs.md) | How `rdm cost` counts the tokens of a Claude Code session |
| [Roadmap costs](roadmap-costs.md) | What a roadmap took, phase by phase |

## Hosts and installing

| Page | Covers |
|---|---|
| [Distribution](distribution.md) | What `rdm agent-config` installs for each host, and as a plugin |
| [Codex runtime](codex-runtime.md) | Reviews and estimates on Codex |
| [Codex runs](codex-runs.md) | What such a run leaves behind, and what to do when it was cut off |
| [pi](pi.md) | The skills and tools that pi gets, and what it lacks |
| [Agents in pi](pi-agents.md) | How pi runs the agents: models, time limits, trust and failures |

## The example plan repo

The examples run in the plan repo this script makes, each page in a fresh copy and its commands in order in one shell. The working directory holds the plan repo, `plans/`, and a home directory, `home/`, in which Claude Code has recorded a session. The numbers in it are invented.

```sh setup
export HOME="$PWD/home" RDM_ROOT="$PWD/plans" RDM_SESSION=example
rdm init --default-project demo
rdm roadmap create auth --title "Auth" --no-edit
rdm phase create design --title "Design" --no-edit --roadmap auth
rdm phase create build --title "Build" --no-edit --roadmap auth
rdm task create fix-login --title "Fix login" --no-edit --body "Lock the account after five wrong passwords."
rdm commit -m "Example plans"

# A Claude Code session with two requests, and a run of the phase `design` in it.
session=11111111-2222-4333-8444-555555555555
mkdir -p "$HOME/.claude/projects/example"
cat > "$HOME/.claude/projects/example/$session.jsonl" <<'END'
{"type":"assistant","sessionId":"11111111-2222-4333-8444-555555555555","timestamp":"2026-01-05T10:00:00.000Z","requestId":"r1","message":{"model":"claude-opus-4","usage":{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200}}}
{"type":"assistant","sessionId":"11111111-2222-4333-8444-555555555555","timestamp":"2026-01-05T10:05:00.000Z","requestId":"r2","message":{"model":"claude-opus-4","usage":{"input_tokens":50,"output_tokens":30,"cache_read_input_tokens":1200,"cache_creation_input_tokens":0}}}
END
```
