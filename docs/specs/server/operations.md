# Operations

Every operation of rdm and of the trusted [extensions](../extensions/operations.md) has an address under `/ops`. It does what `rdm op call` does. [Some are not served](operation-policy.md).

## Routes

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/ops` | read | Lists the operations, and the extensions that were refused |
| `GET` | `/ops/{name}` | read | Describes one: its input and output, and whether it changes something |
| `POST` | `/ops/{name}` | the operation's | Runs it |

`GET /ops` has what `rdm op list --format json` prints, and `GET /ops/{name}` one entry of it. Both are pages for a browser too. In HAL the list has `rdm:operation` for each operation, and an operation has `collection`, the list.

The level is [that of the operation](operation-policy.md#other-operations): `read` or `write` for most.

## Calling

The body is the input of the operation, a JSON object with `Content-Type: application/json`. An operation without input takes `{}`. The input is checked against the [schema](../extensions/schemas.md), so an unknown property is refused.

```console
$ curl -s -X POST http://127.0.0.1:8400/ops/task.update -H 'Content-Type: application/json' -d '{"project": "demo", "slug": "fix-login", "title": "Fix the login"}' | jq .output.task.title
"Fix the login"
$ curl -s -X POST http://127.0.0.1:8400/ops/task.update -H 'Content-Type: application/json' -d '{"project": "demo", "slug": "fix-login", "titel": "Fix"}' | jq -r .detail
invalid input for operation `task.update` — /titel: property is not allowed; nothing ran
```

- `project` in the input also says whose [source repository](item-fields.md#which-source-repository-is-read) the operation reads. An operation that needs a checkout, such as `review.source`, fails.
- The [actor](item-fields.md#who-makes-a-change) and the [changeset](staging.md#what-happens-to-a-change) are those of any other request.
- A call that needs an extension that is a program [waits for its turn](../extensions/shared-processes.md#waiting).

## Answer

The answer is 200 and JSON, whatever `Accept` says:

| Member | Value |
|---|---|
| `output` | What the operation returned |
| `warnings` | A list of `code` and `message`, mostly empty |

An operation that is declared to change something sends [`x-rdm-staged`](staging.md#headers) too.

## Refusals

They are [problem details](errors.md#the-form), also for a browser.

| Status | Cause |
|---|---|
| 400 | The body is not valid JSON, or does not fit the schema. The message names the property |
| 403 | The [level is too low](access-levels.md#refusals), or the operation is [not served](operation-policy.md#refusals) |
| 404 | There is no such operation |
| 415 | The body is of another type than JSON |
| Others | [By the class of the error](errors.md#statuses) |
