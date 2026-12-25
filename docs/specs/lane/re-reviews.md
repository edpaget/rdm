# Re-reviews

When a change was reviewed and commits followed, it needs another review, but seldom a whole one. The script [`rdm-wf-review-refute-fix`](code-review-engine.md) gets the last review of the item in its argument `prior`, and works out which one the present commit still needs.

This page does not apply to Codex, where [each review of a change is a full one](codex-runtime.md#who-does-what).

## Which review is needed

| `reReview` | When | What happens |
|---|---|---|
| `none` | The last review approved, `HEAD` is where it was, and the plan is not known to be another | No agent runs, and the approval stands |
| `follow-up` | `HEAD` moved, and the last review approved, or asked for changes with [gating comments](../review/gating-comments.md) that the script can read | The commits since then are reviewed, and what held the work back is checked again |
| `full` | Anything else | The whole change is reviewed, and what held the work back is checked again |

So these get a `full` review:

- the last review asked for changes and `HEAD` did not move, as when only the plan or the item was corrected;
- the change follows another plan than it did then, which is noticed when both the call and `prior` name one in `implements`;
- the last review asked for changes without a gating comment, was `escalated`, or has a gating comment that a person wrote;
- `prior` does not say what the last review was, or has an id, verdict or commit that cannot be used.

The result has the answer in `reReview`. Without `prior` it has no such key, the review is whole, and nothing is checked again.

## The follow-up

A follow-up is recorded as [one](../review/follow-ups.md), with the review it follows and the comments that were checked again. It differs from a full review in this:

- **One reviewer runs,** [`follow-up`](reviewers.md#reviewers-of-a-change), with its double if there is [a second provider](review-pipeline.md#a-second-providers-reviewers). It reads the last review, looks whether the fixes do what the replies say, and whether the new commits break something.
- **What they did not touch is out of scope.** A new defect there is recorded, and holds nothing back. A fix that a reply claims, and that is missing or different, is in scope.
- **There is no table of criteria,** and none is asked for.
- **[Old violations](old-violations.md) are not looked for.** A broken rule is new when any commit of the item broke it, also one that the last review covered.
- **The rules are those of the last review.** The guidance is read [as it was then](../review/guidance-selection.md#which-revision-is-read), since the change may have edited it.

## Earlier findings

Each finding that held an earlier review of the item back goes to a refuter again, in a follow-up and in a full review. The caller hands them over in `prior.gating`. It is one finding however many reviews recorded it. The refuter reads all its records with `rdm review gating`:

| The refuter finds | What follows |
|---|---|
| It no longer fails | Its new comment is stored closed, as fixed |
| It fails as it did in one of the records | [`escalated`](outcomes.md#what-follows) |
| It fails in another way | `rework`, like a new finding |
| A comment on it was closed `wont-fix` and is in `settled`, and its reason still holds | It is an observation |

In a [late review](outcomes.md#late-reviews) one that is not serious is let through instead.

A claim that nobody could check before is checked like a new one, against the whole change. Gate comments and comments of a person are passed over. A gating comment that looks like a finding and cannot be read is not checked, and the summary names it.

## What is handed over

| Key of `prior` | Holds | From |
|---|---|---|
| `review` | The id of the last change review of the item | `rdm review show --format json` |
| `verdict` | Its verdict | The same |
| `head` | The commit it reviewed | The same, `target.head` |
| `implements` | The plan it goes with | The same |
| `gating` | The list as it was printed, with comments of all reviews | `rdm review gating --on <item> --format json` |
| `reviews` | The entries of `change_reviews` of every plan of the item, superseded ones too, in one list | `rdm plan show <plan> --format json` |

`reviews` is what [the fix rounds](outcomes.md#late-reviews) are counted from. The result has their number in `fixRounds`, or `null` when `reviews` was left out. With `none` it has no such key.

`settled`, an argument beside `prior`, takes the links that `rdm review settled --on <item> --format json` prints as `comment`. Reviewers and refuters then read these comments, and mark [what repeats one](verdicts.md#premises). It works in a first review too.

## When a follow-up cannot be recorded

`rdm review start` [refuses a follow-up](../review/follow-ups.md#refusals) when the commit of the last review is no longer behind the new one, as after a rebase. The remedy is another call with `gating` and `reviews` alone in `prior`. It gives a full review that still checks the earlier findings again.
