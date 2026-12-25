# Output

An operation returns JSON. How a command prints it is decided by rdm, unless the extension says more: it can describe the output in blocks, or write the text itself. `rdm op call` prints JSON in every case.

| `--format` | Prints |
|---|---|
| `human`, `markdown` | The [blocks](#blocks) if the operation has a `view`. Else [its own text](#its-own-text) if `renders` names the format. Else [what rdm makes of it](#without-a-declaration) |
| `table` | Its own text if `renders` has `table`. Else the view, if that is a single table. Else a table that rdm makes |
| `json` | The output as it is |

`human` is the default, unless the [configuration](../plan-data/configuration.md#keys) names another.

## Without a declaration

| Output | As text |
|---|---|
| A list of objects | A table with a column for each key, sorted by name |
| An object | One line for each key, sorted by name: `words: 7` |
| A list of other values | One line for each |
| A text, number or truth value | The value |
| `null`, an empty list or object | `(none)` |

A nested list of plain values is joined with commas. Any other nested value is printed as JSON.

## Blocks

An operation with `"view": true` is asked for a view of its output, with [`op/view`](messages.md#opview). The view is a list of blocks, and rdm prints them in the format that the user chose. The extension does not have to care about widths or markdown.

| `block` | Members | As text |
|---|---|---|
| `heading` | `level`, `text` | `# text` |
| `fields` | `fields`, a list of `label` and `value` | `label: value` |
| `table` | `columns`, `rows`, and `empty`, the text for no rows | Aligned columns |
| `list` | `items` | One line each, with `- ` in markdown |
| `tree` | `items`, each with `text` and perhaps `note` and `children` | Lines with branches |
| `quote` | `text` | Each line after `>` |
| `text`, `body` | `text` | As it is |
| `hint` | `text`, and perhaps `next` and `label` | What to do next |

All values are texts. `next` names an operation and its input, as `{"op": "task.show", "input": {"slug": "fix-login"}}`. rdm prints the command for it after `label`, which is `Next` if it is not given. If the operation has no command, it prints `text`.

```python
manifest["operations"][0]["view"] = True

def view(params):
    count = params["output"]["words"]
    return {"view": {"blocks": [
        {"block": "heading", "level": 1, "text": "Size"},
        {"block": "fields", "fields": [{"label": "Words", "value": str(count)}]},
        {"block": "hint", "text": "list the tasks", "next": {"op": "task.list", "input": {}}},
    ]}}

methods["op/view"] = view
```

```console
$ rdm acme words fix-login
# Size

Words: 7

Next: rdm task list
$ rdm acme words fix-login --format markdown
# Size

- **Words:** 7

> **Next:** `rdm task list`
```

## Its own text

An operation names in `renders` the formats that it writes itself: `human`, `table` or `markdown`. rdm asks for the text with [`op/render`](messages.md#oprender) and prints it as it comes, so it should end with a line break.

Prefer blocks. Text of one's own is for output that no block fits, or for a table of a special form. With both, the blocks are used for `human` and `markdown`.

```python
manifest["operations"][0]["renders"] = ["table"]
methods["op/render"] = lambda params: {"text": f"{params['output']['words']} words\n"}
```

```console
$ rdm acme words fix-login --format table
7 words
```

## When rendering fails

The extension is asked after the operation has succeeded and its changes are written. So a failure to describe the output does not undo anything. rdm warns, prints the output in its own way, and exits with 0:

```console
$ sed -i.bak 's/"level": 1/"level": "x"/' acme
$ rdm acme words fix-login
warning: extension `acme` could not describe `acme.words`'s output: …
words: 7
```

While it renders, an extension cannot ask rdm for anything. What it needs has to be in the output.
