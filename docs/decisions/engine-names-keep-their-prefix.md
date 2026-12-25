# Workflow scripts are called `rdm-wf-…`

| | |
|---|---|
| **Decided** | 2026-08-02, and 2026-08-03 for the plugin |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/plugin-distribution.md` |

## Decision

Each workflow script begins with `rdm-wf-`, in its file name and in the name it declares. It keeps this in the plugin, where Claude Code puts `rdm:` in front of it as well. [Names](../specs/lane/distribution.md#names) shows both forms.

## Why

Claude Code lists workflow scripts and skills together. A skill `rdm-review` and the script behind it need names that a person can tell apart.

In the plugin the skills [lose their `rdm-`](plugin-skills-drop-the-prefix.md). If the scripts lost their prefix too, a skill and a script could get the same name, and a skill that starts the script would start itself.

The scripts are also the same bytes in the plugin as elsewhere, so their names could not change without a second version of each.

## Rejected

**Dropping the prefix in the plugin.** `rdm:rdm-wf-plan-review` says `rdm` twice. That was accepted: people start skills, and seldom scripts.

## What would reopen this

Lists in Claude Code that keep scripts and skills apart.
