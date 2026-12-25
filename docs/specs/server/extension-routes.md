# Extension routes

The server answers for extensions too. The routes and files of the extension `acme` are under `/x/acme/`. [Routes](../extensions/routes.md) says how an extension declares them.

The pages of projects, roadmaps, tasks and reviews are the routes of the built-in extension `web`, the only one whose routes begin at `/`. The [tour](tour.md) belongs to the built-in extension `citations`.

## What holds for each

- The [check of the sender](request-forgery.md) comes first. The server sends no header that lets the scripts of other sites read an answer.
- The [level](access-levels.md#the-levels) is `read` for a route that is declared to read, and `write` for one that changes something. A file needs `read`.
- One request is one [change](../extensions/changesets.md): all that it writes, or nothing. An answer of 400 or more writes nothing.
- The [policy](operation-policy.md#at-every-depth) holds for every operation that the route calls.
- [Extensions that check changes](../extensions/events.md) are asked, as for a command.
- `HEAD` is answered as `GET`, and `OPTIONS` with 405.

[Pages](../extensions/pages.md#a-page-of-ones-own) of an extension look like the other pages, and are in their navigation.

## Files of the pages

| Method | Address | Level | What it is |
|---|---|---|---|
| `GET` | `/static/styles.css` | read | The style of the pages |
| `GET` | `/static/edit.js` | read | Saving the forms of an item |
| `GET` | `/static/review-highlight.js` | read | Showing the places of comments |
| `GET` | `/static/review-anchor.js` | read | Commenting on selected text |
| `GET` | `/static/uncommitted.js` | read | Committing and discarding |
| `GET` | `/static/sync.js` | read | Fetching, pulling and pushing |
| `GET` | `/favicon.ico` | read | The icon |

A file has an `ETag`. A browser that sends it back in `If-None-Match` gets 304 if it has not changed. It asks each time, except for the icon, which it may keep for a day.

```console
$ tag=$(curl -s -D - -o /dev/null http://127.0.0.1:8400/static/edit.js | tr -d '\r' | sed -n 's/^etag: //p')
$ curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8400/static/edit.js -H "If-None-Match: $tag"
304
```

## Refusals

| Status | Cause |
|---|---|
| 400 | `Content-Type` is there twice, or cannot be read. The extension is not asked |
| 400 | A part of the path is not valid text when it is decoded |
| Others | [Refusals of routes](../extensions/routes.md#refusals) |

An extension whose route or file would answer for an address that is taken is refused as a whole. `GET /ops` lists it under `refused`, with the reason.
