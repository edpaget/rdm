# Search

Finds roadmaps, phases, tasks and reviews of a project by their words, as `rdm search` does. A word is found too when letters of it are left out, such as `lgin` for `login`.

## Route

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/projects/{project}/search` | read | Searches titles and texts |

## Parameters

| In the query | Value |
|---|---|
| `q` | What to look for. It is required |
| `type` | One or more of `roadmap`, `phase`, `task` and `review`, with commas between them |
| `status` | A status of a phase or a task |
| `limit` | How many results at most, 20 if it is not given |
| `min_score_ratio` | From 0 to 1: leaves out results whose score is below this part of the best one. It is 0.25 if it is not given, and 0 shows them all |

## Answer

`query` repeats the words, and `total` is the number of results. The results are in `_embedded.results`, the best first:

```console
$ curl -s 'http://127.0.0.1:8400/projects/demo/search?q=lgin' -H 'Accept: application/json' | jq -c '._embedded.results[] | [.ref, .title, .status]'
["task/fix-login","Fix login","open"]
```

The page shows [what extensions add](../extensions/pages.md#slots) to a result. A project that does not exist has no results.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 400 | `missing required query parameter: q` | `q` is missing or blank |
| 400 | `… expected one of "roadmap", "phase", "task", "review" …` | `type` has another value |
| 400 | `invalid status: '<status>' …` | It is no status |
| 400 | `… /min_score_ratio: expected at most 1 …`, `Failed to deserialize query string: …` | A number is out of range, or is none |
