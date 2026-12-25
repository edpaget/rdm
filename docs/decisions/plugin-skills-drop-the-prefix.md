# Skills in the plugin have no `rdm-`

| | |
|---|---|
| **Decided** | 2026-08-03 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/plugin-distribution.md` |

## Decision

A skill that is `rdm-roadmap` when installed as a file is `rdm:roadmap` in the plugin. `rdm agent-config` changes the names, and the references between skills, when it writes the plugin. [Names](../specs/lane/distribution.md#names) shows both forms.

## Why

The prefix keeps rdm's skills apart from those of the user and of other projects. In a plugin Claude Code does that itself, with the plugin's name. `rdm:rdm-roadmap` would say it twice.

People type these names, so a short one is worth more than the same name in both places.

## Rejected

- **Keeping `rdm-` in the plugin.**
- **Dropping it everywhere.** Installed as a file, a skill called `review` or `document` would clash with others.

## What would reopen this

None was recorded.
