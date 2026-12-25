# Content negotiation

One address answers a browser with a page and a program with JSON. The header `Accept` of the request decides which.

## What a client gets

Each address has a list of formats that it can answer in:

| Address | Formats, the default first |
|---|---|
| [Projects, roadmaps, phases](roadmaps.md), [tasks](tasks.md), [search](search.md), [annotations](annotations.md), and `/` | `text/html`, `application/hal+json`, `application/json` |
| `GET` of [`/ops`](operations.md) and of [documents](documents.md) | The same |
| [Reviews](reviews.md) | `application/hal+json`, `application/json` |
| [Review forms](review-forms.md) | `text/html`, `application/json` |
| `POST /ops/<operation>` | `application/json` |
| Routes of [other extensions](../extensions/routes.md#declaring-a-route), such as the [tour](tour.md) | What they declare |

- **The client's favourite wins** among these: the highest `q`, and with the same `q` the one that the client names first.
- **Otherwise it is the default:** without `Accept`, with `*/*`, and when nothing in `Accept` fits. The status is not 406.

So `curl` gets a page unless it asks for JSON. A format has to be given without parameters: `application/json; charset=utf-8` fits nothing.

```console
$ curl -s -o /dev/null -w '%{content_type}\n' http://127.0.0.1:8400/projects/demo/tasks
text/html; charset=utf-8
$ curl -s -o /dev/null -w '%{content_type}\n' http://127.0.0.1:8400/projects/demo/tasks -H 'Accept: application/json'
application/json
$ curl -s -o /dev/null -w '%{content_type}\n' http://127.0.0.1:8400/projects/demo/tasks -H 'Accept: image/png'
text/html; charset=utf-8
```

[Errors](errors.md#the-form) follow the same choice at most addresses.

## Links

HAL is JSON with links. An object has its links in `_links`, and the objects that belong to it in `_embedded`. Plain JSON is the same without `_links`, so a list is in `_embedded` there too. [Operations](operations.md) and [documents](documents.md#representations) are different: in plain JSON they are what the operation returned.

```console
$ curl -s http://127.0.0.1:8400/projects/demo/roadmaps/auth/phases/design -H 'Accept: application/hal+json' | jq ._links
{
  "rdm:history": {
    "href": "/projects/demo/docs/phase/auth/design?view=history"
  },
  "roadmap": {
    "href": "/projects/demo/roadmaps/auth"
  },
  "self": {
    "href": "/projects/demo/roadmaps/auth/phases/design"
  }
}
```

| Link | Leads to |
|---|---|
| `self` | The object itself |
| `rdm:link`, `rdm:backlink` | A document that it links to, or that links to it. `title` has the link or the title |
| `rdm:annotations` | The [annotations](annotations.md) of a place in the source code that it links to |
| `rdm:history` | [Its history](document-history.md), if the plan repo has one |

A link with several targets is a list, and with one it is an object. The page of each address names its other links. `project` in the links of an item is the exception: nothing is served at `/projects/<project>`. `/`, the start page, has links to the projects in HAL, and is `{}` in plain JSON.

## Pages

A change made with `text/html` is answered with 303 and leads to the page of what was changed. With JSON it is 201 with `Location` for something new, and 200 otherwise. Both have the document as it is now.

The forms on the pages that edit a roadmap, phase or task need JavaScript, and those for [reviews](review-forms.md) do not. Pages carry the [parts of extensions](../extensions/pages.md#slots).

## Bodies

- A change of an item, a review or a comment takes a JSON object with `Content-Type: application/json`, or another type that ends in `+json`. A [review form](review-forms.md) takes `application/x-www-form-urlencoded`.
- A property or a parameter of the query that the address does not know is ignored, and nothing tells the client. [`/ops`](operations.md#calling) refuses an unknown property.
- A body has at most 2 MiB.
- `HEAD` is answered like `GET`, without the body.
