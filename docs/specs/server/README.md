# The server

`rdm serve` opens a plan repo over HTTP. A browser gets pages, and a program gets JSON, both from the same addresses. [Running the server](../../guides/running-the-server.md) is a guide to setting it up.

## The server

| Page | Covers |
|---|---|
| [Starting](starting.md) | `rdm serve`, its flags, and what it prints |
| [Content negotiation](content-negotiation.md) | Which format a client gets |
| [Errors](errors.md) | What an error looks like, and what each status means |

## Plan data

| Page | Covers |
|---|---|
| [Item fields](item-fields.md) | What roadmaps, phases and tasks have in common |
| [Roadmaps](roadmaps.md) | Projects, roadmaps and phases |
| [Tasks](tasks.md) | Listing, changing and promoting tasks |
| [Reviews](reviews.md) | Reviews and their comments |
| [Review forms](review-forms.md) | How the pages write a review |
| [Search](search.md) | Searching a project |
| [Annotations](annotations.md) | What the plan repo says about a place in the source code |
| [Tour](tour.md) | A change of the source code, explained by the documents it cites |
| [Documents](documents.md) | Documents of every kind, at addresses of one form |
| [Document history](document-history.md) | The commits that changed a document |

## The example server

The examples ask a server that was started with `rdm serve --port 8400`, in the plan repo that this script makes. A page that needs other flags says so. Each page starts from a fresh copy.

```sh setup
export HOME="$PWD/home" RDM_ROOT="$PWD/plans" RDM_SESSION=example
rdm init --default-project demo
rdm roadmap create auth --title "Auth" --no-edit
rdm phase create design --title "Design" --no-edit --roadmap auth
rdm task create fix-login --title "Fix login" --no-edit --body "Lock the account after five wrong passwords."
rdm commit -m "Example plans"
```

```console
$ curl -s http://127.0.0.1:8400/projects/demo/tasks -H 'Accept: application/json' | jq -r '._embedded.tasks[].slug'
fix-login
```
