# Pages

An extension can add pages to the web interface, and show something on the pages of rdm. Both are HTML from an operation. [Routes](routes.md) has the forms of request and response.

## A page of one's own

A `GET` route with a `title` is a page. Its operation answers with the content alone, and the server puts it into the frame of the other pages:

```python
import html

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
    "produces": ["text/html"],
    "title": "Board",
}]

def board(request):
    project = request["params"]["project"]
    found = ask("host/list", {"query": {"project": project, "kinds": ["task"]}})
    items = "".join(f"<li>{html.escape(task['doc'])}</li>" for task in found)
    text = f"<h1>Board of {html.escape(project)}</h1><ul>{items}</ul>"
    return {"status": 200, "body": {"media_type": "text/html", "text": text}}

operations["acme.board"] = board
```

- **The title** is in the browser's tab. It is also in the navigation at the top of the other pages: everywhere if the path has no parameter, and on the pages of a project if `{project}` is the only one. A route with other parameters is not there, and neither is one with [`page`](routes.md#links-to-documents), because links lead to it.
- **The content** begins with the `<h1>`.
- **An answer of another status** is put into the frame too, so the extension can say "no such board" with 404. The headers `etag` and `last-modified` are left out.
- **Not put into the frame** are answers of another media type, redirects, and answers without a body. A route for a script that fetches a part of a page needs no title.

Declare `produces`. Without it, `media_type` in the request can be a form of JSON, and a page that answers in HTML all the same sends HTML to a client that asked for JSON.

Error pages, and the pages that the server makes itself, such as those under `/projects/<project>/docs`, have no navigation and no slots.

To make a page the one that links to documents of a kind lead to, see [`page`](routes.md#links-to-documents).

## Slots

A slot is a place on a page of rdm that extensions can fill:

| Slot | Where | In the input |
|---|---|---|
| `task.aside` | The page of a task | `project`, `doc` |
| `phase.aside` | The page of a phase | `project`, `doc` |
| `roadmap.header` | The page of a roadmap, below its fields | `project`, `doc` |
| `nav` | Below the navigation of every page that has one | `project`, if the page belongs to one |
| `search.result` | Each document that a search has found | `project`, and `docs`, the names of all of them |

The manifest names an operation for each:

```python
manifest["operations"].append({
    "name": "acme.aside",
    "summary": "Show how long a task is",
    "input": {"type": "object"},
    "output": {"type": "object"},
})
manifest["slots"] = [{"slot": "task.aside", "op": "acme.aside"}]

def aside(request):
    count = words({"project": request["project"], "task": request["doc"].split("/")[1]})
    return {"html": f"<p>{count['words']} words</p>"}

operations["acme.aside"] = aside
```

```text exchange
→ {"jsonrpc": "2.0", "id": 2, "method": "op/call", "params": {
     "op": "acme.aside",
     "input": {"slot": "task.aside", "project": "demo", "doc": "task/fix-login", "mount": "/x/acme", "pages": {"…": "…"}},
     "context": {"entries": {"…": "…"}}, "deadline_ms": 3000}}
← {"jsonrpc": "2.0", "id": 2, "result": {"html": "<p>7 words</p>"}}
```

- **The input** has the name of the `slot`, [`mount` and `pages`](routes.md#the-request) too. If the page shows an earlier revision, `at` has it.
- **The answer** is `html`. With `{}` nothing is shown. For `search.result` it is `docs`, an object with the HTML for each document: `{"docs": {"task/fix-login": "<p>7 words</p>"}}`. One that is left out shows nothing.
- **The operation only reads.** It cannot have `mutates` or the hint `local`. An extension can fill a slot once.
- **The name of the extension** is shown above what it fills in. Several extensions stand below each other.
- **It is asked for each view of the page in HTML,** and has [three seconds](deadlines.md#parts-of-a-page). The page waits for it, so be quick.

## Markup and scripts

What an extension answers goes into the page as it is. So it has to escape every text that it did not write itself, such as the title of a task. Otherwise somebody who may edit a task can run a script in the browser of everybody who opens the page, and the script can do what that person may do.

Scripts and stylesheets are [files](routes.md#files) of the extension. Link them below the `mount` of the request, which gives `<link rel="stylesheet" href="/x/acme/board.css">`. They act on the whole page, so use names that nobody else has.

## When a part fails

A page is shown even if an extension cannot fill its slot. A notice is in its place, and the reason is only in the output of the server, on a line with `WARN:`:

| Notice | Cause |
|---|---|
| `acme answered with an error.` | It failed, or its answer does not have the form above |
| `acme stopped working when this page asked it.` | It crashed |
| `acme did not answer in time.` | It took more than three seconds, and was stopped |
| `acme was not asked, because it failed earlier on this page.` | It crashed or was stopped at another slot |
| `acme was not asked, because other extensions used up the time.` | All slots of a page together have [six seconds](deadlines.md#parts-of-a-page) |
| `acme is busy with other requests …` | [Another request](shared-processes.md#waiting) uses the program |

If the operation behind a page of the extension's own fails, the server answers with an error and not with the page.
