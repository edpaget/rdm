# The tour of a change

Shows a change of the project's source code in the order of the documents that it cites. [Tours](../plan-data/tours.md) says what is in one, and [tour output](../plan-data/tour-output.md) what the page and the JSON hold.

## Route

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/x/citations/projects/{project}/tour` | read | Shows the change from `?base=` to `head=` |

- **As a page**, without `base` and `head`, it is a form that asks for both. The navigation of a project's pages links to it.
- **As JSON** it is what `rdm tour --format json` prints. Without `base` and `head` it is the tour of `HEAD` in the source repository. There is no HAL: a client that asks for it alone gets the page.

A revision that is left out or empty stands for [what the command takes](../plan-data/tours.md#which-range-it-shows) then. `POST /ops/tour.show` gives the same JSON.

## What a reader gets to see

A tour has source code: the changed lines between any two commits that the client names. A file that was added or deleted is there in full while there is room for it, so an early `base` shows much of the repository. Whoever has the level [`read`](access-levels.md#the-levels) can see that. Give a project a local `source.repo` on a server only if its readers may see the code.

What no branch or tag leads to is not shown, such as a stash. [Source revisions](source-revisions.md#what-a-client-may-name) has the rule.

A large change is shown without [some of its details and names](../plan-data/tour-bounds.md). So the size of an answer is limited, but for what [Limits](../plan-data/tour-bounds.md#limits) excepts. The memory to make it is not limited as a whole, and the server makes several tours at once when it is asked for them.

## Refusals

| Status | Cause |
|---|---|
| 400 | A revision has [a form that a client may not use](source-revisions.md#what-a-client-may-name) |
| 404 | There is no such project, or a revision is not there, or nothing leads to it |
| 409 | The server cannot read a source repository, or there is no `base` and [none can be found](../plan-data/tour-output.md#errors) |

The page shows the form with the message. The form without revisions comes with 200, also for a project that does not exist.
