# Comment format

Each comment that agents leave in a [recorded review](recorded-reviews.md) begins with six lines of a fixed form. From these a later review, or the agent that answers the comments, reads what was found and what became of it. The finding follows, for people.

```markdown
kind: defect
verdict: confirmed
dimension: correctness
finding-id: lock-limit
anchor: path
disposition: confirmed

correctness
What fails: The account is locked after six wrong passwords, not five.
Why: The failure is counted after the check.
Recommendation: Count it first.
Location: src/login.rs:5
Reproduction: cargo test locks_after_five
Expected: ok
Observed: FAILED
Refuter: The test failed. The fifth attempt was let in.
Serious: acceptance-criterion: Lock the account after five wrong passwords.
```

## The first lines

All six are there, in this order, each on one line:

| Key | Values |
|---|---|
| `kind` | The [kind](finding.md#kinds) of the finding, or `gate` |
| `verdict` | [The refuter's](verdicts.md#what-each-verdict-means), or `none` when there was none |
| `dimension` | The [reviewer](reviewers.md). Of a merged finding, that of the first |
| `finding-id` | The `id` of the finding. A correction has `.correction` after the id of the finding it came from |
| `anchor` | What place the comment was [meant to have](#anchors) |
| `disposition` | [What became of it](outcomes.md#what-holds-the-work-back), or `correction` or `gate` |

An empty line comes next. Whoever writes a comment by hand need not follow the form. A comment without these lines counts as a person's.

## Lines that follow

After the text of the finding there can be, among others:

| Line begins with | Says |
|---|---|
| `Criterion (failed):`, `Criterion (not-demonstrable):` | Which [criterion](criteria.md) it is about |
| `Reproduction:`, `Expected:`, `Observed:` | The evidence of a defect. Of a merged one, once for each member |
| `Rule:` | The broken rule, with its kind |
| `Problem:`, `Missing:`, `Place:` | The other evidence |
| `Refuter:`, `Evidence:` | What the refuter saw, and what it quoted |
| `Serious:`, `Let through:` | What makes it [serious](outcomes.md#late-reviews), or that it is not and was let through |
| `Plan change:`, `Plan text:` | What the approved plan would have to say, and what it says |
| `Contradicts: the recorded Intent` | A person has to decide |
| `Claimed as:` | The kind it had before it became an observation |
| `Premise:`, `Repeats:` | The [premise or settled comment](verdicts.md#premises) that made it one |
| `Assumed attacker:` | Who would use the weakness, and what access they have |
| `Attacker assumed by:` | Of a merged finding: `every member` or `some members` depend on an attacker. `not recorded` when an earlier comment did not say |
| `No trust model:` | It depends on an attacker, in a project that [does not say whom it trusts](verdicts.md#without-a-trust-model). That made it an observation |
| `Consolidated:`, `Grouped because:`, `Member <id>:` | What was [merged](review-pipeline.md#merging), and why |
| `Re-check of:`, `Fails as before` | The earlier records of the finding, as links, and that nothing changed |
| `Correction of:` | The finding that a narrower claim came from |
| `Not acted on:` | Why it was closed at once |
| `Fingerprint:` | The [fingerprint](old-violations.md#what-a-finding-gets) of an old violation |
| `Not filed:` | Why there is no command for it |
| `File with:` | That the rest of the comment is [the command](old-violations.md#the-command) that files it |

The last three stand at the end, `File with:` directly after `Fingerprint:`, and begin in the first column. Text that an agent wrote or copied can have a line that begins like one of them. Such a line gets a space in front, whichever control character ends the line before it, so only the script can write a genuine one.

## Anchors

| `anchor` | The place that was asked for |
|---|---|
| `path` | A passage of a file of the change |
| `line` | Lines of the document |
| `quote` | A passage of the document. In older comments only |
| `document` | None. The comment of a change is [about a plan document](recorded-reviews.md#findings-about-plan-documents) |
| `wholeDocumentIntended` | None. The finding named none, or the refuter found it wrong, or the comment was closed at once. A correction and the gate comment have none either |
| `degraded` | A passage, but the finding named no file for it, or there are no commits under review |

This is what was asked for, and it is not changed when rdm refuses the place. Whether the comment has one is told by its `anchor` and [`anchor_state`](../plan-data/review-comments.md#why-an-anchor-is-missing) in the review file.

## The gate comment

An `escalated` review has one comment with `kind: gate`, `finding-id: review-gate` and `disposition: gate`. After `What fails: The review escalated:` it says what a person has to decide, or which error ended the review. When an error ended it, the whole text follows after `Why:`. For a change `Why:` is always there, and repeats the reason when there was no error. No agent can check it again, so the review after it is [a full one](re-reviews.md#which-review-is-needed).

## Older comments

Reviews from before findings had a kind begin with `severity:` instead, and have six to nine lines with other keys. They are still recognized as written by agents. Nothing writes that form any more, and a gating comment in it [is not checked again](re-reviews.md#earlier-findings).
