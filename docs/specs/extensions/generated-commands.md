# Generated commands

rdm makes a command from an operation: its arguments become the input, and its output is printed. An extension does not have to do anything for this. [Hints](command-hints.md) make the command nicer.

## Commands

| Operation of | Is a command |
|---|---|
| A program | Yes, unless its name is [taken](#names-that-are-taken) or its hint `command` has an empty `path` |
| A built-in extension | If it has the hint `command` |

The operation `acme.words` is `rdm acme words`: the group, then the verb. `rdm --help` lists the group, and `rdm acme --help` its verbs. If `path` is one word that is also a group, the operation is what the group does without a verb, and then it takes no positional arguments.

## Arguments

Each property of the input has a flag, `--due-date` for `due_date`. Its [schema](schemas.md) decides what is accepted:

| Property | On the command line |
|---|---|
| In `required`, without a `default` | Has to be given. The [body](#the-body), and the property of the hint `project`, are checked later |
| `string` | As it is. An empty one, `""`, is passed on too |
| `integer`, `number` | A number |
| `boolean` | A flag without a value, which means `true`. If it is required or has an `env`, it takes `true` or `false` |
| `enum` | One of its values |
| A list of plain values | `--tags a,b`, or the flag several times. As an argument without a flag, several arguments |
| `object`, other lists | JSON |
| Without `type` | JSON if it can be read as that, otherwise text |
| With `default` | The default is filled in, if the flag is not given |

rdm checks all of this before it starts the extension.

`--project` is filled in only for an operation with the hint `project`. Without the hint, a required `project` is a flag that has to be given.

## The body

A property with the hint `body` is given with `--body`, whatever its name is. `body_input` says where it comes from if there is no `--body`:

| `body_input` | Then |
|---|---|
| `flag` | It is missing |
| `piped` | It is read from stdin, if that is not a terminal |
| `editor` | It is read from stdin if that is not a terminal. Otherwise the user's editor opens, unless `--no-edit` is given |
| `flag-or-editor` | The editor opens at a terminal, unless `--no-edit` is given. stdin is not read |

Without `body_input`, it is `piped` for a required body, and `flag` for another one.

- Line breaks at the end of piped text are removed. `--body` is taken as it is.
- If the hint `requires` lets the body come only with another flag, stdin and the editor are used only when that flag is given.

## Top-level commands

These commands of built-in extensions are one word, and not a group and a verb:

| Command | Operation |
|---|---|
| `rdm list` | `roadmap.overview` |
| `rdm next` | `phase.next` |
| `rdm tree` | `tree.show` |
| `rdm search` | `search.query` |
| `rdm describe` | `describe.show` |
| `rdm backlinks` | `link.backlinks` |
| `rdm promote` | `roadmap.promote` |
| `rdm cost` | `cost.session` |
| `rdm tour` | `tour.show` |
| `rdm agent-config` | `agent-config.emit` |
| `rdm status` | `repo.status` |
| `rdm commit` | `repo.commit` |
| `rdm discard` | `repo.discard` |
| `rdm conflicts` | `repo.conflicts` |
| `rdm resolve` | `repo.resolve` |

## The CLI's own commands

These are not generated from an operation:

| Command | Does |
|---|---|
| `rdm init` | Makes a new plan repo |
| `rdm bootstrap` | Clones a plan repo, or brings a clone up to date |
| `rdm op` | [Calls an operation by its name](operations.md#rdm-op) |
| `rdm ext` | [Trusts and checks extensions](trust.md#rdm-ext) |
| `rdm hook` | Removes git hooks that an older rdm installed |
| `rdm serve` | Starts the server |
| `rdm info` | Prints which plan repo, project and settings rdm uses |

`rdm help` belongs to the command line itself.

## Names that are taken

An operation of a program has no command if:

- its group, or its command of one word, is a command of rdm, such as `task`, `list` or `serve`;
- its group is `help`, `ext` or `op`, or its verb is `help`;
- another program's operation has the command already, or one of its `aliases` is taken;
- its input [cannot be made into arguments](command-hints.md#refusals).

`rdm ext doctor` names each such operation with the reason. It can still be called:

```python
manifest["operations"][0]["name"] = "task.words"
operations["task.words"] = words
```

```console
$ rdm ext doctor
acme  ok  1.0.0  api ^0.1.7  task.words  …
  task.words is not a command: its group `task` is the rdm command `rdm task`, which an extension never extends — call it with rdm op call task.words --input '…'
$ rdm op call task.words --input '{"project": "demo", "task": "fix-login"}'
{
  "words": 7
}
```

## Exit statuses

| Exit | When |
|---|---|
| 0 | The operation succeeded |
| 1 | It failed, rdm refused it, or a value does not fit the schema in another way than below. Also if `fails_when` says so |
| 2 | The command line is wrong: an unknown command or flag, a missing argument, flags that do not go together, or a value that is not in the `enum` |
| Another | What `exits_with` names |

A value that does not fit is named by its flag:

```console
$ rdm task create other --title "Other" --priority huge --no-edit
error: invalid value 'huge' for '--priority <PRIORITY>'
…
# exit 2
```
