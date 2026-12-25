# Schemas

The input and output of an operation, and a [contributed field](contributed-fields.md), are described with a part of JSON Schema. rdm enforces all of this part and refuses the rest, so a rule that stands in a schema is one that holds.

## Keywords

| Keyword | Value |
|---|---|
| `type` | `object`, `array`, `string`, `integer`, `number`, `boolean`, `null`, or a list of them |
| `properties` | A schema for each named property |
| `required` | The names of the properties that have to be there |
| `additionalProperties` | `false` to allow no others, or a schema for them |
| `items` | One schema for all elements of a list |
| `enum`, `const` | The allowed values, or the only one |
| `minLength`, `minItems`, `minimum`, `maximum` | A number |

`title`, `description`, `default`, `examples`, `$comment` and `$schema` can be there and check nothing. `description` is the help text of a flag. A [generated command](generated-commands.md) sends the `default` of a property that is not given. `rdm op call` does not.

- **Unnamed properties are allowed** unless `additionalProperties` says otherwise. For the input of a command it hardly matters, because a flag exists only for a named property.
- **A place without `type` takes any value.** `{}` accepts everything.
- **`1.0` is an integer**, as in JSON Schema.
- **rdm checks before it asks the extension,** and with a message of its own. What needs a better message, or a look at the plan data, is for the program to check. Leave it out of the schema then.

## Where a problem is

A message names the place as a JSON pointer, `/tags/0` for the first element of `tags`:

```console
$ rdm op call acme.words --input '{"project": 1, "task": "fix-login"}'
error: invalid input for operation `acme.words` — /project: expected string, found number; nothing ran
# exit 1
```

## What is refused

A schema that rdm does not understand completely is no schema to it. The extension is then [refused](registration.md#refusals), and the message names the place.

| Message | Cause |
|---|---|
| `keyword <keyword> is not in the supported JSON Schema subset …` | For example `pattern`, `oneOf`, `$ref`, `format` or `maxLength` |
| `<keyword> must be …` | The value has the wrong form, such as `"type": "text"` |
| `a schema must be a JSON object` | Also for `true` and `false`, which JSON Schema allows |
