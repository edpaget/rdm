# Reviews

The addresses of reviews and their comments. [Review lifecycle](../review/review-lifecycle.md) says what a review is and how it goes from a draft to its end. These addresses have no page: [the forms](review-forms.md) are what the pages use.

## Routes

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/projects/{project}/reviews` | read | Lists reviews, the newest first |
| `POST` | `/projects/{project}/reviews` | write | Starts a draft |
| `GET` | `/projects/{project}/reviews/{review_id}` | read | One review |
| `PATCH` | `/projects/{project}/reviews/{review_id}` | write | Closes it: `state` is `addressed` or `dismissed` |
| `DELETE` | `/projects/{project}/reviews/{review_id}` | write | Deletes a draft. The answer is 204 |
| `POST` | `/projects/{project}/reviews/{review_id}/submit` | write | Submits it, with `verdict` and optionally `summary` |
| `POST` | `/projects/{project}/reviews/{review_id}/comments` | write | Adds a comment to a draft |
| `PATCH` | `/projects/{project}/reviews/{review_id}/comments/{comment_id}` | write | Changes a comment |

A new review takes `target`, which is required, and optionally `author` and `summary`. The author is what the client writes, also where [access settings](access-settings.md) name the user, and `api` when it writes none. `target` is a roadmap, phase, task or plan, such as `task/fix-login`.

```console
$ review=$(curl -s -X POST http://127.0.0.1:8400/projects/demo/reviews -H 'Content-Type: application/json' -d '{"target": "task/fix-login", "author": "sam"}' | jq -r .id)
$ curl -s -X POST http://127.0.0.1:8400/projects/demo/reviews/$review/comments -H 'Content-Type: application/json' -d '{"body": "Five in a row?", "line": "1"}' | jq -c '.comments[0] | [.id, .anchor.snippet, .status]'
[1,"Lock the account after five wrong passwords.","open"]
$ curl -s -X POST http://127.0.0.1:8400/projects/demo/reviews/$review/submit -H 'Content-Type: application/json' -d '{"verdict": "request-changes"}' | jq -r .state
submitted
$ curl -s -X PATCH http://127.0.0.1:8400/projects/demo/reviews/$review/comments/1 -H 'Content-Type: application/json' -d '{"status": "addressed", "reply": "Yes."}' | jq -r '.comments[0].status'
addressed
$ curl -s -X PATCH http://127.0.0.1:8400/projects/demo/reviews/$review -H 'Content-Type: application/json' -d '{"state": "addressed"}' | jq -r .state
addressed
```

## Filters

| In the query | Shows reviews |
|---|---|
| `on=<target>` | Of this target, such as `task/fix-login` or `change/<sha>` |
| `state=<state>` | In this state: `draft`, `submitted`, `addressed`, `dismissed` |
| `verdict=<verdict>` | With this verdict: `approve`, `request-changes`, `comment` |
| `author=<name>` | By this author |
| `open_comments=true` | With a comment that is neither `addressed` nor `wont-fix` |

With several, a review has to fit all. A target that does not exist has no reviews.

## Comments

A new comment takes `body`, and one of these to say what it is about. Without any of them it is about the whole target.

| Property | Value | In a review of |
|---|---|---|
| `line` | Lines of the text, `"3"` or `"3-5"`, counted as in [review comments](../plan-data/review-comments.md#anchors) | A roadmap, phase, task or plan |
| `anchor` | A `text-quote` or a `file-quote`, [as it is stored](../plan-data/review-comments.md#anchors) | A document or a change |
| `anchor_state`, `intended_path` | [Why there is no place](../plan-data/review-comments.md#why-an-anchor-is-missing), and the file that is meant | Any, but `intended_path` only for a change |
| `document` | A plan document that the comment is about, such as `task/fix-login` | A change |

- **`doc`**, `{"kind": "phase", "stem": "design"}`, points a comment on a roadmap at one of its phases. It can stand beside `line` or `anchor`.
- **An `anchor` is stored as it is given.** The server does not look whether the quote is there. The answer says so: `resolution` is then [`unresolved`](../review/drift.md).
- **While the review is a draft**, a `PATCH` changes `body`, `anchor` and `doc`. `null` removes `anchor` or `doc`.
- **After it is submitted**, a `PATCH` changes `status`, `applied_commit` and `reply`, as [`rdm review update`](../review/review-lifecycle.md#resolving-comments) does.

## What an answer has

Each answer but that to `DELETE` has the whole review, also after a change of one comment, and a list has whole reviews too. The fields are those of `rdm review show --format json`. In HAL, the links are `project`, `target` and, for a follow-up, `follows`. `target` leads to the page of what is reviewed, and for a change to its plan's phase or task.

## Follow-ups

A [review of a change](../review/change-reviews.md) cannot be started here: it needs a base and a plan, which this address does not take. Use `rdm review start`, or the operation [`review.start`](operations.md). The same holds for marking a comment as [gating](../review/gating-comments.md). Everything else works here for such a review too, except that a comment gets no place in a commit that [nothing leads to](source-revisions.md#reviews-of-such-a-commit).

A [follow-up](../review/follow-ups.md) has the id of the review before it in `follows`, and the gating comments that it checked again in `rechecked`. `guidance` has the revision and the paths of the [guidance](../review/guidance-documents.md) that a review was judged by. What a review does not have is not in the answer.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 404 | `review not found: <review>`, `comment <n> not found in review …`, `review target not found: …`, `document not found: …` | There is none |
| 400 | `invalid review target '<text>' …` | `target`, `on` or `document` is no reference |
| 400 | `not inside a recognized phase or task worktree …` | `target` is a change |
| 400 | `invalid line range: '<text>' …`, `line <n> out of range …` | `line` has another form, or goes past the end of the text |
| 400 | `an anchored comment cannot also carry an anchor state …`, `` `line` only applies to … ``, `` `document` only applies to … `` | Properties do not fit each other or the target |
| 400 | `a comment about a plan-repo document is a whole-document comment …` | `document` stands beside a place |
| 400 | `a line-range anchor is captured by rdm …` | `anchor` is a `line-range`. Give `line` |
| 400 | `comment doc out of scope: …`, `'doc' can only be set on a roadmap review …` | The phase is not in the roadmap, or the target is no roadmap |
| 400 | `invalid comment id '<text>' …` | It is no number |
| 400 | `review '<review>' cannot be submitted without a verdict …`, `refusing to replace the review's non-empty summary …` | `verdict` is missing, or `summary` is blank although there is one |
| 400 | `` `applied_commit` '<text>' does not resolve to a commit … `` | The commit is not there, or no branch or tag of the source repository leads to it |
| 404 | `` the revision `<sha>` is not in the history of … `` | `anchor` or `intended_path` in a review whose head or base [nothing leads to](source-revisions.md#reviews-of-such-a-commit) |
| 409 | `review '<review>' is not a draft …`, `… has not been submitted …`, `… has <n> open comment(s) …`, `… cannot move from … to …` | The [state](../review/review-lifecycle.md#refusals) of the review does not allow it |
| 422 | ``… missing field `target` …`` | `target`, `body` or `state` is missing |
