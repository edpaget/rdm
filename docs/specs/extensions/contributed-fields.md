# Contributed fields

An extension can add fields to the frontmatter of documents that another extension owns, such as an estimate to tasks. rdm then checks their values when they are written, and shows them with the document. A key that no extension declares can be in a document too, but is [neither checked nor shown](../plan-data/undeclared-keys.md).

## Declaring a field

Each entry of `fields` in the manifest is one field of one kind:

| Member | Required | Value |
|---|---|---|
| `kind` | Yes | The kind of document, such as `task`. For the same field on two kinds there are two entries |
| `field` | Yes | The key: lowercase letters, digits and `_`. It begins with the first word of the extension's name and `_`, such as `acme_estimate`, also for an extension called `acme-tools` |
| `schema` | Yes | A [schema](schemas.md) for the value |
| `reference` | No | `{"rel": "<relation>"}`, if the field holds [links](#links-in-a-field) |

This lets tasks have an estimate, and adds an operation that sets it:

```python
manifest["fields"] = [
    {"kind": "task", "field": "acme_estimate", "schema": {"type": "integer", "minimum": 1}},
    {"kind": "task", "field": "acme_blocks", "reference": {"rel": "blocks"},
     "schema": {"type": "array", "items": {"type": "string"}}},
]
manifest["operations"].append({
    "name": "acme.estimate",
    "summary": "Set the estimate of a task",
    "input": {
        "type": "object",
        "required": ["project", "task", "hours"],
        "properties": {
            "project": {"type": "string"}, "task": {"type": "string"}, "hours": {"type": "integer"},
        },
    },
    "output": {},
    "mutates": True,
    "hints": {"positional": ["task", "hours"], "project": "project"},
})

def estimate(input):
    document = {"project": input["project"], "doc": "task/" + input["task"]}
    head, front, body = ask("host/get", document).split("---\n", 2)
    lines = [line for line in front.splitlines() if not line.startswith("acme_estimate:")]
    front = "\n".join([*lines, f"acme_estimate: {input['hours']}", ""])
    ask("host/put", {**document, "content": "---\n".join([head, front, body])})
    return {"hours": input["hours"]}

operations["acme.estimate"] = estimate
```

```console
$ rdm acme estimate fix-login 3
hours: 3
$ rdm task show fix-login
# Fix login

Slug: fix-login
Status: open
Priority: medium
Created: <date>
acme_estimate (acme): 3

Lock the account after five wrong passwords.
```

## Reading

`rdm task show`, `rdm phase show` and the like show these fields with the name of the extension. In JSON they are under `contributed`, also in the answers of `doc.get` and `doc.list`. Lists such as `rdm task list` leave them out.

| Key | Holds |
|---|---|
| `extension` | The extension that declares the field |
| `field` | The key |
| `value` | The value, in the type that the schema asks for |
| `problems` | A list of what is wrong with it, each with `pointer`, the place in the value, and `problem`. Only there if something is |

An extension that has read a document asks for the same list with [`host/contributed`](document-requests.md#documents).

## Writing

A field is checked when a write adds or changes it, whichever extension writes:

```console
$ rdm acme estimate fix-login 0
error: cannot write `task/fix-login`: its field `acme_estimate`, which extension `acme` adds, is invalid — (root): expected at least 1, found 0; the write was not staged. Correct the value, or remove the field
# exit 1
```

- **A value that was wrong before stops nothing.** Somebody may have edited the file, or the schema may have changed. A write that leaves the field alone goes through, and the document is shown with the problem.
- **A field can always be taken out.** It is never required.
- **`1.10` is a number** if the schema asks for one, and otherwise a text, also when the schema names no `type`. A value in quotes is always a text, and an empty one is `null`. The file keeps it as it was written.
- **A task that is promoted to a new roadmap** takes its fields along to the phase. They are checked there if the extension declares them for phases too. With `rdm promote --into` they stay behind, with the closed task.

## Links in a field

With `reference`, every text in the value has to be a whole [`rdm:` link](../plan-data/links.md), such as `rdm:task/other`. Each one is an [edge](values.md#an-edge) with the given relation, and `rdm backlinks` finds it. A bare `other` is refused.

The relation is a word such as `blocks`: lowercase letters, digits and single hyphens. It can be one that rdm uses, such as `depends-on`, but not `links-to` or `refers-to`.

## When the extension is missing

Its fields stay in the documents, and are neither checked nor shown. Links in them are still edges, with the relation `refers-to`.

## Refusals

| Message | Cause |
|---|---|
| `cannot write <document>: its field <field> … is invalid …` | The value does not fit the schema, a text is no link, or the key is there twice. The error has the code `host.invalid-field` and the class `invalid-input` |
| `refused to write <path> …` | The same, when the document was written [by its path](repository-requests.md#paths-of-the-plan-repo) |

The document is then not written. The operation can go on, and write it with a right value.

A field that cannot be declared makes rdm refuse the extension: see [registration](registration.md#refusals).
