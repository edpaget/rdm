# Command hints

The `hints` of an [operation](manifest.md#an-operation) say what its command looks like: which properties are arguments, how flags are spelled, and where the command stands. Without them there is a command too, with [a flag for each property](generated-commands.md#arguments). Hints do not change the operation itself, and `rdm op call` ignores them.

```python
manifest["operations"].append({
    "name": "acme.note",
    "summary": "Say something about a task",
    "input": {
        "type": "object",
        "required": ["project", "task", "text"],
        "properties": {
            "project": {"type": "string"},
            "task": {"type": "string", "description": "The task"},
            "text": {"type": "string"},
            "due_date": {"type": "string", "description": "When to look again"},
        },
    },
    "output": {},
    "hints": {
        "project": "project",
        "positional": ["task"],
        "body": "text",
        "flags": {"due_date": {"long": "due", "short": "d", "value_name": "DATE"}},
        "command": {"aliases": ["say"]},
    },
})
operations["acme.note"] = lambda input: input
```

```console
$ rdm acme note fix-login --body "Ask first." -d 2026-03-01
due_date: 2026-03-01
project: demo
task: fix-login
text: Ask first.
$ rdm acme note --help
Say something about a task

Usage: rdm acme note [OPTIONS] <TASK>

Arguments:
  <TASK>  The task
…
  -d, --due <DATE>         When to look again
…
```

## Hints

| Hint | Value | Does |
|---|---|---|
| `project` | A property | Its flag can be left out. rdm then fills in the [default project](../plan-data/configuration.md#keys) |
| `positional` | A list of properties | They are given without a flag, in this order. A list can only be the last |
| `body` | A property | It is given with `--body` |
| `body_input` | `flag`, `piped`, `editor`, `flag-or-editor` | [Where else](generated-commands.md#the-body) the body can come from |
| `env` | `{"<property>": "<variable>"}` | An environment variable stands in for a missing flag |
| `flags` | `{"<property>": {…}}` | [How its flag looks](#one-propertys-flag) |
| `conflicts` | Pairs `["a", "b"]` | The two cannot be given together. When one of them has an `env`, its variable does not count as given |
| `requires` | Pairs `["a", "b"]` | `a` is given only together with `b` |
| `requires_one_of` | Entries `["a", ["b", "c"]]` | `a` is given only together with one of the others |
| `required_unless` | Pairs `["a", "b"]` | `a` has to be given if `b` is not. The schema must not have `a` as `required` |
| `adapter_flags` | A list | [Flags that are not input](#flags-of-the-adapter) |
| `command` | An object | [Where the command stands](#the-command), and how it ends |
| `local` | `true` | The operation works on the user's machine: it writes files outside of the plan repo, changes a git repository or starts programs. The server does not offer it |

The names in `conflicts` and the three below it can also be flags of the adapter, or `no-edit` when the body can come from an editor.

## One property's flag

| Member | Does |
|---|---|
| `long` | The name of the flag. Otherwise it is the property, with `-` for `_` |
| `short` | One letter or digit for a short form, such as `d` for `-d`. Not `h` or `V`. Without effect on a positional argument and on the body |
| `value_name` | What stands for the value in the help |
| `comma_separated` | `false`: a list is not split at commas |
| `multiple_values` | `true`: one flag takes several values, as `--from a b` |
| `hyphen_values` | `true`: the value can begin with `-` |

## Flags of the adapter

Such a flag is not part of the input. Each has `flag`, its name, an `action`, and perhaps `help`:

| `action` | Further members | Does |
|---|---|---|
| `context` | `key`, `value_name` | Its value becomes the entry `key` of the [call context](call-context.md) |
| `value` | `property` | Prints only this property of the output, whatever `--format` says |
| `numbered` | `property` | Prints only this property, with a number before each line. Not with `--format json` or `table` |
| `ignored` | | Nothing. It keeps an old command line working |

## The command

| Member | Value |
|---|---|
| `path` | The words of the command. `["acme"]` is a command of one word, `["acme", "count"]` one in a group, and `[]` is no command. Without it the words are the group and the verb |
| `aliases` | Other names for the last word |
| `about` | A longer help text, for `--help` |
| `group_about` | The line that `rdm --help` shows for the group |
| `fails_when` | A property of the output, `true` or `false`. If it is `true`, the output is printed and the command exits with 1 |
| `exits_with` | A property of the output, a whole number from 0 to 255. The output is printed and the command exits with it |
| `without_plan_repo` | `true`: the command also works where there is no plan repo. It has no source repository and no checkout there. Outside of a git repository it can only read: a write fails with `no plan repo at <dir>: nothing was written` |
| `warnings_on_stderr` | `true`: with `--format json`, warnings go to stderr and the output is not wrapped |
| `command_reference` | `true`: the call context has the entry [`adapter.commands`](call-context.md#entries), with every operation and its command |

## Refusals

A hint that names something wrong is an error in the [manifest](registration.md#refusals), and the extension is refused:

| Message | Cause |
|---|---|
| `operation <operation> hints property <name>, which its input schema does not declare …` | Also for a name in `conflicts` and the like that is no flag |
| `operation <operation> hints output property <name>, which its output schema does not declare …` | In `fails_when`, `exits_with`, or the `property` of a flag |
| `… command hint sets both fails_when and exits_with …` | |

If the hints and the schema fit, but do not make a command, the extension is registered and [the operation has no command](generated-commands.md#names-that-are-taken). `rdm ext doctor` then says why:

| Message | Cause |
|---|---|
| `… input schema is not an object schema …` | The input has another type than `object` |
| `… cannot be a flag …` | The property has a character other than a lowercase letter, digit, `-` or `_` |
| `… would both be …` | Two properties would have the same flag |
| `… which the command line reserves …` | `--format`, `--help`, `--no-index`, or `--body` for a property that is not the body |
| `… is already a flag of the command …`, `… is not a flag name …` | A flag of the adapter |
| `… hints optional positional <name> before required positional …`, `… before another positional …` | |
| `… as both the body and a positional …` | |
| `… would be --no-edit …` | The body comes from an editor, which adds this flag |
| `… cannot be -h …` | The short form is reserved or used twice |
| `… is not at most two lowercase kebab-case words` | The `path` |
| `… required unless another is given, but its input schema requires …` | |
