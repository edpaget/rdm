# Triage of comments

When a review of a change is stored, the driver of [a dispatch](dispatch.md) goes through its comments one by one. It decides what each one leads to, has that done, and closes the comment with a reply. A person's comments are dealt with like an agent's.

## Which comments

The driver takes the review that was just made, whatever its verdict, and every other submitted one that asks for changes to this item: to its document, to its plans, or to commits that implement one of them. It goes through the comments that are open. It [does not use `rdm review requests`](../../decisions/triage-reads-the-items-own-reviews.md).

First a review by agents has to be stored, with [the commands that the script returned](recorded-reviews.md#running-the-commands). If they fail, the item is parked. A place that rdm refuses [is no failure](recorded-reviews.md#anchors-that-do-not-hold).

Comments that the script stored as closed, because their finding did not hold, need nothing more. Those that an approving plan review left open [come last](#before-reviewed).

## The three routes

| Route | For | What is done |
|---|---|---|
| Source | A comment that names a file, by its anchor or as the file it meant; a failed criterion | The [rework implementer](dispatch.md#who-does-what) fixes it and commits |
| Document | A comment about a roadmap, phase, task or plan | The driver changes the text with rdm and commits that alone. No code changes |
| New plan | A comment with a `Plan change:` line: no way to carry out the plan could avoid the problem | A new plan takes the place of the old one. It is reviewed, carried out on the same branch, and reviewed again as a whole |

A new plan is no way out when it would contradict the Intent or change a criterion, or when its own review confirms the same problem. The item is [parked](escalation.md#what-escalates) then.

What a comment of an agent asks for is in [its `disposition`](outcomes.md#what-holds-the-work-back):

| `disposition` | What follows |
|---|---|
| `confirmed` | It is fixed, or gets a new plan |
| `could-not-run` | The implementer looks into it, or it is closed as not checked. The next review checks it again |
| `observation` with a line `File with:` or `Not filed:` | [An old violation](#old-violations): it is filed or closed, and never fixed here |
| `advisory`, any other `observation`, `correction` | It is fixed if that is small and makes the change better, or else filed as a task or closed. One round in a dispatch may be for these alone |
| `out-of-scope` | It is closed as work for later, and may become a task |
| `let-through` | It becomes a task |
| `gate` | A person answers it. Until then the item stays parked |

Four kinds need a closer look:

- **A criterion that no command can show** is closed with the proposed wording as the reply. The driver does not change the criterion, because it was agreed with a person.
- **A finding with a premise or a repeat** (`Premise:`, `Repeats:`) is closed when the text or comment it names says so. If not, it is an ordinary observation.
- **A finding without a trust model** (`No trust model:`) is closed with that reason, and no task is filed for it.
- **A comment without its place** is read as one about the whole document or change. The reply says that the place was lost.

### Old violations

A comment on [an old violation](old-violations.md) leads to no change of the code, and starts no round:

- **With `File with:`** the driver runs the command that follows, if it is an `rdm task create` of the binary in use. The comment is closed with a reply that names the task, whether it was created now or was there.
- **With `Not filed:`** it is closed with the known task, or the reason in the line, as the reply.

Only a line that [the script wrote](comment-format.md#lines-that-follow) counts. One in quoted text is indented, and what follows it is never run.

When a finished task has the name already, the driver adds `-2` to it. Any other failure of the command goes into the reply, and does not park the item.

## Replies

Each comment ends as one of two, both with a reply:

| Status | Needs |
|---|---|
| `addressed` | The commit that did it, in `--applied-commit`, from the source or the plan repo. For source the reply has a [link](../plan-data/links.md) to the place, such as `rdm:src/src/login.rs@<commit>#L5` |
| `wont-fix` | The reason |

rdm does not insist on a reply. The skill does, because a `wont-fix` with one [counts as settled](../review/gating-comments.md#settled-findings), and the next review leaves it alone.

The text of a finding can hold backticks and `$( )`, which a shell would run. So the skill has a reply or a reason put into a variable by way of a quoted heredoc (`<<'RDM_TEXT'`), and only the variable stands in the command.

When no comment is open, the review is closed with `--state addressed`, `rdm link check` looks at the links in the text of the item, and all of it is committed.

## A review that finishes late

After two [fix rounds](outcomes.md#late-reviews) the text of the review has a line that begins with `Late review:`. From then on [little is still changed](../../decisions/late-rounds-hold-back-less.md):

- A `confirmed` comment is fixed as before. It is serious, or it would not hold the work back.
- A `let-through` one becomes a task. It is closed with a reply that names the task and says that the finding was confirmed.
- An `advisory`, `observation` or `correction` becomes a task or is closed, an [old violation](#old-violations) as always. No code is changed for one, even when something else is fixed in the same round.

## Before `reviewed`

When a review approved the present commit, the comments that the approving plan review left open are closed: `addressed` with the commit that dealt with them, or `wont-fix` with the reason. No code is changed any more, since that would make the approval [stale](../review/reviewed-gate.md).

Then the status is written, for the path, branch and commits [that were reviewed](../review/review-source.md#binding-a-status-change), read back and committed.
