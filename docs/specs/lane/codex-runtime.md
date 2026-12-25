# Codex runtime

Codex runs no [workflow scripts](engines.md). For it rdm installs a program that reviews a change, reviews a plan or estimates a roadmap, with Codex as the agent. It needs Node.js, and `codex` in `PATH` with a login that works. `node .agents/rdm-runtime/rdm-codex.mjs /absolute/path/to/spec.json` starts it.

It prints the result as JSON when it is done. No skill starts it: a person or an agent does.

## Who does what

| Who | Does |
|---|---|
| The caller | Decides when to review, and what follows from the findings |
| The runtime | Reads the item, checks that nothing changed meanwhile, works out the outcome, and does all the writing |
| Codex | Judges. Each agent is a call of `codex exec` of its own, with no memory of the others |

The runtime takes a review through the [stages](review-pipeline.md#the-stages) up to the outcome and returns a report. **What differs from the scripts:**

- It stores no review, sets no status and never lands anything. `reportOnly` in the result is `true`, except for an estimate that was applied.
- Each review of a change is a full one. There are no [re-reviews](re-reviews.md), no [late reviews](outcomes.md#late-reviews) and no settled findings, and no [second provider](review-pipeline.md#a-second-providers-reviewers).
- An [old violation](old-violations.md) comes back as an observation, without a command that files it.
- Of documents it reviews only a plan in a file.
- What a reviewer of a change is told contains the text of the item and the whole diff.
- **A change can come out `reviewed` though its criteria were not judged**: when `ac` is not among the reviewers, or when the table has a criterion twice. The script would say `escalated`. Leave out `reviewers`, and look at `acTable` before you rely on the outcome.
- [A reviewer that fails](#failures) mostly ends the review with an error.

A Codex agent can read files and run commands, but not change the checkout. The user's own configuration, web search, apps, plugins, hooks and further agents are switched off for it. MCP servers set up by an administrator or by the project are not.

## The specification

The argument is the path of a JSON file with one object:

| Key | Needed | Meaning |
|---|---|---|
| `operation` | yes | `code-review`, `plan-review` or `estimate` |
| `sourceDir` | yes | The checkout, as an absolute path. A branch has to be checked out |
| `planRoot` | yes | The plan repo, likewise |
| `rdmBin` | yes | The rdm binary, likewise |
| `project` | yes | The project |
| `session` | yes | The [session](../plan-data/sessions.md) of the caller. It is only recorded, since a run writes in [one of its own](codex-runs.md#files) |
| `runDir` | yes | A directory that does not exist yet, for [the files of the run](codex-runs.md). Put it outside the checkout |
| `concurrency` | no | How many agents run at once, from 1 to 8. The default is 3 |
| `agentTimeoutMs` | no | The limit of one agent, up to an hour. By default it is 3 minutes, and 30 for one that runs reproductions |
| `rdmTimeoutMs` | no | The limit of one rdm command, up to 10 minutes. The default is 2 |

The rest depends on [the operation](#targets). A key that the runtime does not know is ignored.

## Models

Each agent has the [profile](model-profiles.md) that `rdm model resolve <step> --host codex` prints. An estimate uses the step `estimate`.

- `tier` is the tier to ask for. That of the phase in `item` comes first.
- `host` can list the models and efforts that may be used: `{"capabilities": {"gpt-6-sol": ["high"]}}`. Any other combination is then refused.

## Targets

**A change** (`code-review`). The checkout has to be clean, also of new files, and to stand at `head`.

| Key | Needed | Meaning |
|---|---|---|
| `base`, `head` | yes | The commits, as full ids. `base` has to be an ancestor |
| `item` | One of the two | A phase: `{"type": "phase", "roadmap": "auth", "phase": "design"}`. The checkout has to be the worktree of the roadmap |
| `target` | One of the two | The criteria as text, for anything else, such as a task |
| `planSlug` | no | The approved plan. With `item` it has to implement that phase |
| `reviewers` | no | [Which reviewers run](reviewers.md#choosing-them) |

**A plan** (`plan-review`). It may not change during the review.

| Key | Needed | Meaning |
|---|---|---|
| `planFile` | yes | The file, as an absolute path |
| `roadmap` | no | The roadmap whose intent the plan has to serve |
| `item` | no | The phase it is for. `base` and `head` may then be given too, and are else the commit that is checked out |
| `priorReviews` | no | Earlier reviews of the plan, from `rdm review list --on plan/<plan> --format json`. Without them this is the first round |
| `reviewers` | no | As above |

**An estimate** (`estimate`) rates each phase of `roadmap` that has neither a difficulty nor a model. Only `"apply": true` stores the ratings and commits them. With any other value, such as the text `"true"`, it is a preview, which only `applied: false` and `reportOnly: true` in the result tell.

The project's rules are read with `rdm guidance list`. If that fails, the review goes on as if no rule were of the kind `architecture`, and [security](reviewers.md#security) is reviewed. Only the journal of the run says so, with `review-rules-unavailable`.

Without a trust model `reviewers: ["security"]` leaves nobody to run. The outcome is then `escalated`, since nobody looked at the change, and `reason` says why.

## Reproductions

They run only with `executeReproductions: true`, which [the caller must have reason for](reproductions.md#who-allows-it). Without it a claimed defect is `could-not-run`, and a review that has one is `escalated` if nothing makes it `rework`. The reason names the setting.

The runtime makes the worktree, resets it before each refuter and removes it at the end, also when it is stopped. The refuter may write in it and in temporary directories, has no network, and cannot commit. A project whose build writes elsewhere cannot be built there.

## Failures

`reviewed`, `rework` and `escalated` are results, and exit with 0. Everything else is printed as `Codex runtime failed: <message>` and exits with 1:

| Message | Cause |
|---|---|
| `Unsupported runtime operation` | `operation` is none of the three |
| `<key> must be explicit and absolute` | A path is missing or relative |
| `EEXIST: file already exists …` | `runDir` is there already |
| `Unsupported model/effort for <step>/<tier>` | The model is one of Claude's, the effort is `max`, or `host.capabilities` does not list them |
| `Code review requires a clean checkout`, `Review head must equal checkout HEAD`, `Review range is empty` | The checkout or the commits do not fit |
| `Explicit target/acceptance criteria required` | Neither `item` nor `target` has text |
| `Supported item is an explicit phase and roadmap` | `item` is a task, for example |
| `Absolute implementation planFile required` | It is missing or relative |
| `Approved plan does not implement the review item` | `planSlug` is the plan of something else |
| `review: the caller-supplied reviewer set resolved to NO reviewer …` | [`reviewers`](reviewers.md#refusals) is empty, or names none there is |
| `Unable to start Codex subprocess`, `Codex call timed out`, `Codex stream reported failure` | An agent failed |
| `… returned null after one retry` | A reviewer gave no usable reply, twice |
| `Review incomplete: missing coverage or AC evidence` | The reviewer `ac` returned no criterion |
| `Review target changed during review`, `Implementation plan changed during review` | Someone changed it while it was reviewed |

One failed reviewer ends the whole review, whatever the others found. A refuter that fails is tried once more, and what it had to check then counts as [unchecked](verdicts.md#what-each-verdict-means). A reviewer that reports that it could not read what it was to review is asked once more, and then the outcome is `escalated`.
