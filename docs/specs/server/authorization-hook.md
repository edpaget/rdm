# Authorization hook

A hook is a small web service of your own that decides about each request. The server asks it before it does anything. `--access-hook` gives its address and `--access-hook-headers` what it is sent. [Running the server](../../guides/running-the-server.md#asking-a-service-of-your-own) says when to use one.

This hook lets everybody read, and whoever knows the token do everything:

```python
import json
from http.server import BaseHTTPRequestHandler, HTTPServer

class Hook(BaseHTTPRequestHandler):
    def do_POST(self):
        question = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.headers.get("Authorization") == "Bearer letmein":
            answer = {"allow": True, "user": "sam"}
        else:
            answer = {"allow": question["level"] == "read"}
        body = json.dumps(answer).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

HTTPServer(("127.0.0.1", 9000), Hook).serve_forever()
```

It goes with `rdm serve --access-hook http://127.0.0.1:9000/authorize --access-hook-headers Authorization`.

## The question

The question is a `POST` with a JSON object:

| Member | Value |
|---|---|
| `level` | The [level](access-levels.md#the-levels) that the request needs |
| `operation` | The operation that it runs, or `null` |

| The request | `level` | `operation` |
|---|---|---|
| `POST /ops/<operation>` | [That of the operation](operation-policy.md) | Its name, such as `task.update` |
| A page, or another route of an extension | `write` if it changes something, else `read` | The route's own, such as `web.task-update` |
| Anything else: a file, a document, `GET /ops`, and what does not exist or [is not served](operation-policy.md) | `read` | `null` |

- With `--autocommit` the level is `commit` instead of `write`.
- **For a page there are more questions,** once the page is allowed: `commit`, and `sync` if the server runs with `--allow-sync`, with `operation` `null`. They only decide [which buttons the page has](access-levels.md#what-a-page-offers).
- A later version of rdm may send more members. Ignore what you do not know.

## What it is sent

- **The headers that you named,** as the request has them. One that the request does not have is left out, and the hook is asked all the same. So it can allow requests without a user.
- **`Content-Type` and `Accept`,** both `application/json`.

The hook runs on the same machine, because it is sent secrets: its address begins with `http://` and has `localhost` or a loopback address. The server does not follow a redirect, and does not use a proxy from the environment.

To ask a service on another machine, let the hook do it.

If the address itself has a secret, put it into a [variable or the user's configuration](../plan-data/configuration.md#keys). Others on the machine can see the arguments of a program. rdm shows the address without its path and query.

## The answer

| The hook answers | The request |
|---|---|
| 200 with `{"allow": true}` | Runs, without an actor |
| 200 with `{"allow": true, "user": "sam"}` | Runs, with this [actor](item-fields.md#who-makes-a-change) |
| 200 with `{"allow": false}`, or 401 or 403 | Is refused |
| Anything else, or nothing in time | Is refused |

- **It is asked about every request,** also about the files of a page. No answer is kept, so a right that you take away is gone at the next request. It should be quick.
- **An allowed request may do what was asked, and no more.** An operation that is declared to read and writes is refused.
- **Allow the levels below too.** Who may `write` but not `read` sees no page to write on.
- **Never answer with a secret as `user`.** It is stored and shown.

`/healthz`, and what the [check of the sender](request-forgery.md) refuses, do not reach the hook.

## Refusals

Each is a 403, and nothing was read or run.

| Message | Cause |
|---|---|
| `The authorization hook did not allow this request.` | It said no |
| `The authorization hook gave no answer this server can use …` | It cannot be reached, took too long, or answered with another status, over 4 KiB, or something else than the object above. A member that is unknown or there twice counts as that, and so does a `user` that is blank, over 256 bytes, or has a control character or line break |
| ``This server could not read this request's `<header>` header …`` | A header for the hook is there twice. The hook is not asked |

For the last two the server prints a `WARN:` line with the reason. While the hook is down, nobody gets in.
