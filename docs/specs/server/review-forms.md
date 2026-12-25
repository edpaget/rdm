# Review forms

The pages of roadmaps, phases and tasks have a panel to write a review in. It works with plain forms, so it needs no JavaScript. With JavaScript, a comment can also be put on selected text, and the panel changes without a new page.

## Routes

The fields are sent as `application/x-www-form-urlencoded`.

| Method | Address | Level | Does | Fields |
|---|---|---|---|---|
| `POST` | `/projects/{project}/reviews/form` | write | Starts a draft, or goes on with one | `target`, `author` |
| `POST` | `/projects/{project}/reviews/{review_id}/form/comments` | write | Adds a comment on the whole text | `body`, `doc_stem` |
| `POST` | `/projects/{project}/reviews/{review_id}/form/comments/anchor` | write | Adds a comment on selected text | `body`, `doc_stem`, `sel_start`, `sel_end`, `rendered_text` |
| `POST` | `/projects/{project}/reviews/{review_id}/form/comments/{comment_id}/edit` | write | Changes the text of a comment | `body`, `doc_stem` |
| `POST` | `/projects/{project}/reviews/{review_id}/form/comments/{comment_id}/remove` | write | Removes a comment | |
| `POST` | `/projects/{project}/reviews/{review_id}/form/submit` | write | Submits the review | `verdict`, `summary` |
| `POST` | `/projects/{project}/reviews/{review_id}/form/dismiss` | write | Closes it as `dismissed` | |
| `POST` | `/projects/{project}/reviews/{review_id}/form/delete` | write | Deletes the draft | |

- **`doc_stem`** is the phase that a comment on a roadmap is about.
- **`sel_start` and `sel_end`** are where the selection begins and ends in the text of the document, in bytes, and `rendered_text` is what the reader saw. When the two do not fit together, the comment is about the whole text.
- **`summary`** that is blank keeps the summary there is.

## Whose review

Starting a review needs a name. The browser keeps it in the cookie `rdm_author` for a year, and the page shows the draft of that name. When there is a draft of the same author on the same target, starting goes on with that one.

The name is only what somebody typed. Whoever has the level `write` can change, submit, dismiss or delete the review of anybody.

## Answers

Without `Accept: application/json` a form is answered with 303, which leads back to the page of the roadmap, phase or task. If something was wrong, the message is on that page, and in its address as `draft_error`.

With `Accept: application/json`:

| The form | Works | Fails |
|---|---|---|
| Adds, edits or removes a comment | 200 with `panel_html`, the new panel. For selected text also `outcome`: `anchored`, or `fallback` when it is about the whole text | 400 with `error`, the message |
| Starts, submits, dismisses or deletes a review | 303 | 400 with `error` |

```console
$ curl -s -i http://127.0.0.1:8400/projects/demo/reviews/form -d target=task/fix-login -d author=Sam | grep -iE '^(HTTP|location|set-cookie)'
HTTP/1.1 303 See Other
location: /projects/demo/tasks/fix-login#review-draft
set-cookie: rdm_author=Sam; …
$ curl -s http://127.0.0.1:8400/projects/demo/reviews/form -d target=task/fix-login -d author= -H 'Accept: application/json'
{"error":"your name is required to start a review — enter it and try again"}
```

## Refusals

These are answered with [an error](errors.md#the-form) and not with the page:

| Status | Cause |
|---|---|
| 400 | `target` is no reference |
| 404 | There is no such review, or `{comment_id}` is no number |
| 409 | An extension refuses the change |
| 415 | The body is of another type |

With `draft_error` or `error` come: no name, no target of that name, an empty comment, no comment of that number, a missing verdict, and a review that is [no longer a draft](../review/review-lifecycle.md#refusals).
