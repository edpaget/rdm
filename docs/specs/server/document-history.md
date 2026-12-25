# Document history

The history of a document is the list of commits that changed it, each with what it changed. It belongs to the address of the document, for every kind of document.

## Route

`GET /projects/{project}/docs/{kind}/{id}?view=history` is the history of [a document](documents.md#routes). As JSON it is what [`doc.history`](../extensions/kernel-operations.md#dochistory) returns:

```console
$ curl -s 'http://127.0.0.1:8400/projects/demo/docs/task/fix-login?view=history' -H 'Accept: application/json' | jq '.revisions[0].summary, .uncommitted, .next'
"Example plans"
false
null
```

It is not at `…/history`, because that is the address of a phase with the name `history`.

HAL adds these links:

| Link | Leads to |
|---|---|
| `collection` | The documents of the same kind |
| `rdm:document` | The document, if it still exists |
| `rdm:revision` | The document at each commit where it can be shown. `title` has the commit |
| `next` | The older commits, if there are more |

The page shows the same, and links each commit to the document as it was then.

## An entry

| The commit | Its entry |
|---|---|
| Changed the document | `diff` against the entry below. The first one adds the whole text |
| Archived it, or brought it back | `moved_from`, and mostly an empty diff |
| Deleted it | No `path`. The document itself is then 404, and its history is still there |
| Left it in a form that cannot be read | `problem` with the reason. It has no link to the document |

A merge is an entry when it differs from all its parents. A file that was renamed is a new document: its history begins there. What is not committed is no entry: `uncommitted` says that there is something.

## Pages

An answer has [at most 20 commits](../extensions/kernel-operations.md#dochistory), and fewer when their diffs are long. `next` names the commit to go on from: add `&before=<sha>`.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 400 | ``the only `view` of a document is `history` `` | `view` has another value |
| 400 | `` `before` goes with `view=history` only ``, `` `at` does not go with `view=history` … `` | These do not belong together |
| 400 | `` `<sha>` is no commit of the history of <document> … `` | `before` is another commit, or is not its full id |
| 404 | ``no <kind> `<id>` in project `<project>`, and no commit ever had one`` | There never was such a document |
| 404 | `the store has no history available …` | The plan repo has no commits or no git, or the server was built without git |

Without commits, no page links to a history.
