# Errors

An error has a status and says in words what was wrong.

## The form

A program gets the JSON object of [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457), with the type `application/problem+json`:

| Member | Value |
|---|---|
| `type` | `about:blank` |
| `title` | The name of the status |
| `status` | The status |
| `detail` | What was wrong, and often what to do about it. It is not there with 500 |

```console
$ curl -s http://127.0.0.1:8400/projects/demo/tasks/none -H 'Accept: application/json'
{"type":"about:blank","title":"Not Found","status":404,"detail":"task not found: none"}
```

A browser gets a page with the same status, title and detail. Which of the two it is follows from [the format of the address](content-negotiation.md#what-a-client-gets): a client that would get a page gets the error as a page. So does one that asks for `application/problem+json`, if a page is the default there.

These answer with the JSON object, also to a client that asks for HTML:

- `/ops/<operation>`, and everything below `/projects/<project>/docs/`;
- [reviews](reviews.md), which have no pages;
- the [check of the sender](request-forgery.md#refusals);
- a body or query that cannot be read: 415, 422, and some 400.

A [review form](review-forms.md#answers) has a form of its own for most errors. A document's address answers in plain text when a parameter is there twice, or when the path cannot be decoded.

The details name the properties of the input. Some also name a command to run instead, which is for the people who can use a shell of the server.

## Statuses

When an operation fails, the status follows from the [class of its error](../extensions/errors.md#classes). The server has some more reasons:

| Status | Cause |
|---|---|
| 400 | A value in the query or the body is not allowed, or belongs with others that are not there |
| 403 | The [sender](request-forgery.md) is refused, the [level](access-levels.md) is too low, or the [operation](operation-policy.md) is not served |
| 404 | Nothing is served at the address, or it names a document or revision that does not exist |
| 405 | The address does not take the method. The header `Allow` has those that it takes. `/healthz`, `/ops`, and the addresses of operations and documents send no body with it |
| 409 | A rule or the state of things does not allow it: a name is taken, a review is closed, or [somebody else was first](#lost-updates) |
| 413 | The body has more than [2 MiB](content-negotiation.md#bodies) |
| 415 | `/ops` or a form gets a body of another type |
| 422 | A body for an item or a review is of another type, is not valid JSON, lacks a required property, or has one of the wrong type |
| 500 | A fault in the server or an extension, or a document that cannot be read |
| 502 | A git remote [failed or did not answer](syncing.md#refusals) |

The server gives no reason for a 500, neither in the answer nor in what it prints. The `rdm` command that does the same usually prints it: `rdm task list` names the file that cannot be read.

```console
$ curl -s -i -X DELETE http://127.0.0.1:8400/projects/demo/tasks | grep -i '^allow'
allow: GET, HEAD, POST
```

## Lost updates

When a document changed while a request was working on it, the answer is 409. Nothing was written or committed. Read the document again, and repeat the request if it is still right. The same holds when a commit finds that another session changed a file, and when another rdm process held the plan repo for too long. [Commit and discard](../plan-data/commit-and-discard.md#refusals) has the messages.

The server compares with what this request read, and not with what the client read before it. A client that sends a body it read an hour ago [overwrites](concurrent-writes.md#one-after-the-other) what came since.

## The gate for `reviewed`

If the plan repo [requires records](../review/reviewed-gate.md) for the status `reviewed`, a `PATCH` that sets it without them is answered with 409. The detail says what is missing. The server knows no worktree, so `HEAD` and uncommitted changes are not checked.

`override_gate` with a reason [passes the gate](item-fields.md#who-makes-a-change).
