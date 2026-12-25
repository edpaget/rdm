# Routes

An extension can answer HTTP requests to the server, and send files from it. It declares both in its [manifest](manifest.md). [Pages](pages.md) is about routes that people open in a browser.

## Declaring a route

This route shows the open tasks of a project:

```python
manifest["operations"].append({
    "name": "acme.board",
    "summary": "Show the open tasks",
    "input": {"type": "object"},
    "output": {"type": "object"},
})
manifest["routes"] = [{
    "method": "GET",
    "path": "/projects/{project}/board",
    "op": "acme.board",
    "produces": ["application/json"],
}]

def board(request):
    found = ask("host/list", {"query": {
        "project": request["params"]["project"], "kinds": ["task"], "fields": [{"field": "status", "equals": "open"}]}})
    text = json.dumps([task["doc"] for task in found])
    return {"status": 200, "body": {"media_type": "application/json", "text": text}}

operations["acme.board"] = board
```

`rdm serve` reads which extensions are trusted when it starts. After that, `curl http://127.0.0.1:3000/x/acme/projects/demo/board` prints `["task/fix-login"]`.

| Field | Required | Values | Meaning |
|---|---|---|---|
| `method` | Yes | `GET`, `POST`, `PUT`, `PATCH`, `DELETE` | The operation behind `GET` cannot have `mutates`. The server answers `HEAD` by means of it |
| `path` | Yes | Text | Where it is, [below the extension's own place](#where-it-is-mounted) |
| `op` | Yes | Name | An operation of this manifest, without the hint `local` |
| `produces` | No | List | The media types that it answers in, the best first. Without it: `text/html`, `application/hal+json` and `application/json` |
| `cookies` | No | List of names | The cookies that it reads and sets |
| `context` | No | Object | Entries of the [call context](call-context.md) that a client can set. `{"gate.override": "reason"}` takes `gate.override` from the text `reason` of a JSON body. Names with `repo.` and `adapter.` cannot be used |
| `title` | No | Text | Makes it a [page of its own](pages.md#a-page-of-ones-own) |
| `page` | No | `{"document": <kind>}` or `"source"` | Makes it the page that [links to documents](#links-to-documents) of a kind, or to source code, lead to |

A part of a `path` is one of these:

- a fixed word of letters, digits, `.`, `_`, `~` and `-`;
- `{name}`, which stands for one part with any text;
- `{*name}`, only at the end, which stands for one part or more.

If several routes fit, the fixed word goes before `{name}`, and that before `{*name}`.

## The request

The operation gets the request as its input:

```text exchange
→ {"jsonrpc": "2.0", "id": 2, "method": "op/call", "params": {
     "op": "acme.board",
     "input": {
       "method": "GET", "path": "/x/acme/projects/demo/board", "mount": "/x/acme",
       "params": {"project": "demo"}, "query": [["sort", "title"]],
       "media_type": "application/json", "cookies": {}, "pages": {"…": "…"}},
     "context": {"entries": {"…": "…"}}, "deadline_ms": 60000}}
```

| Member | Value |
|---|---|
| `method`, `path` | As the client sent them. The path is not decoded |
| `mount` | Where the paths of the extension begin. Build links to your own routes from it |
| `params` | The parts of the path that have a name, decoded |
| `query` | A list of pairs, because a name can be there twice |
| `media_type` | The one of `produces` that the client likes best, or the first if it likes none. Answer in this one |
| `cookies` | Those of the declared cookies that the client sent |
| `body` | Not there without a body. Else `media_type`, and `text`, or `base64` if it is not UTF-8 |
| `pages` | [Where documents are shown](#links-to-documents) |

The server does not read a form or a JSON body: take `text` apart yourself. The schema of the input can ask for more than is here, but a request that does not fit it is refused with 400.

The [source repository](repository-requests.md#the-source-repository) is that of `project` in the path or the query.

## The response

The output of the operation is the response:

| Member | Required | Value |
|---|---|---|
| `status` | Yes | 200 to 599. The statuses 301, 302, 303, 307 and 308 need the header `location` |
| `headers` | No | An object. Allowed are `cache-control`, `content-disposition`, `content-language`, `etag`, `last-modified`, `link`, `location`, `retry-after` and `vary`, with values in ASCII |
| `cookies` | No | A list of `name`, `value` and optionally `max_age` in seconds. Only declared names |
| `body` | No | `media_type`, and either `text` or `base64` |

- **A response of 400 or more writes nothing:** what the operation wrote is dropped. After a redirect it stays. So a form that redirects back with a message must not have written before.
- **An operation can fail instead,** with an [error](errors.md). The server then answers with the status of its class, and its message.
- **A cookie** is sent back only below `mount`, and scripts cannot read it. It is `SameSite=Lax`, so a browser does not send it with a form of another site. Its value can be any text, which the server encodes and decodes.

What is written is staged as after a command, or committed at once [if the server does that](../plan-data/commit-and-discard.md#the-servers-session). [Events](events.md) are sent for it.

## Links to documents

`pages` says where the pages of documents are:

| Member | Value |
|---|---|
| `documents` | For a kind of document the pattern of its page: `"task": "/projects/{project}/tasks/{task}"` |
| `fallback` | The pattern for the other kinds, with `{project}`, `{kind}` and `{id}` |
| `source` | The page for source code, if there is one. Add `?target=` and what follows `rdm:` in a [link](../plan-data/links.md#source-links) |
| `navigation` | The pages of extensions that have a [title](pages.md#a-page-of-ones-own), each with `extension`, `title` and `path` |

To fill a pattern of `documents`, put the project for `{project}`, and the parts of the id between its `/` for the others, in their order. Encode each for a URL. In `{id}` the `/` stays. The `fallback` page of a document with `?view=history` added shows its history, if the plan repo has commits.

A route with `page` adds its pattern here. It needs `{project}` in its path, and for a document a parameter for each part of the id. For a kind that has a page already, such as a task, nothing changes.

## Files

A file is sent without asking the program, for example a script or a stylesheet:

```python
manifest["assets"] = [{
    "path": "/board.css",
    "media_type": "text/css",
    "text": "li { list-style: none }",
}]
```

| Field | Required | Values |
|---|---|---|
| `path` | Yes | A path of fixed words |
| `media_type` | Yes | Such as `text/css` |
| `text` or `base64` | One of them | The content |
| `max_age` | No | For how many seconds a browser can keep it without asking |

The server sends it with an `ETag`, and answers 304 to a browser that has it already. The content is part of the manifest, so a change is seen after a restart of the server at the latest.

## Where it is mounted

The paths begin with `/x/` and the name of the extension: `/x/acme/board.css`. That cannot be changed for a program. Always use `mount` nevertheless, and not a path that you have put together yourself.

## Refusals

A wrong route, file or slot refuses the whole extension when it is registered. `rdm ext doctor` prints the reason:

| Message | Cause |
|---|---|
| `its operation <operation> mutates, and a GET route only reads …` | Use another method |
| `its operation <operation> is not one this manifest declares` | |
| `its operation <operation> is local …` | It has the hint `local` |
| `its path …` | It has no `/` at the start, one at the end, a part with other characters, or a name twice |
| `GET /{a} is declared too, for the same paths` | Two routes cannot be told apart |
| `it is a page, and its path has no {project} parameter` | |
| `its content is not given as exactly one of text and base64` | For a file |

These concern a single request:

| Status | Cause |
|---|---|
| 404 | No route or file has the path. A `/` at the end counts |
| 405 | There is a route, but for other methods |
| 400 | The input does not fit the schema of the operation |
| 403 | The client may not [do this](call-context.md#entries), for example write |
| 500 | The response is not as described above, or the program crashed or took [too long](deadlines.md). Nothing is written |
