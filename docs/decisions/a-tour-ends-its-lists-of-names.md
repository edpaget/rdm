# A tour ends its lists of names

| | |
|---|---|
| **Decided** | 2026-12-25 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/tours.md` |

## Decision

The names in a tour are limited, as its text is. A list that has no more room ends, and says how many names it leaves out, with the first and the last of them. [Names](../specs/plan-data/tour-bounds.md#names) has the limit.

## Why

A tour once named every file that changed, because leaving one out hides a change. Then its size depended on the paths. In a repository made for the purpose, 20,000 files moved between paths of 3,800 characters gave a page of 155 MB and took 1.3 GB of memory. A server makes tours of repositories that [others write to](../standards/threat-model.md#trust-3--source-text-from-a-projects-outside-contributors-is-not-trusted), so anybody who can get such files into one could exhaust it.

What is lost is small. Nobody reads that many names, and the count tells the reader that the list is not whole. A list ends at the first name without room, and does not go on with shorter ones. So what is missing is one stretch, which its two ends describe.

## Rejected

**No limit on names, only on text and other detail.** This was the rule before. It holds the promise that every change is named, at a size that the author of the change decides.

## What would reopen this

None was recorded.
