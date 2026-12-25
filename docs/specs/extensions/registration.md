# Registration

Before a command or a request runs, rdm reads the manifests of the extensions and takes those that fit. An extension that does not fit is left out as a whole, with a reason. The others work on without it.

A trusted program is asked for its manifest only when a command needs it. [Which commands do](required-extensions.md#which-commands-ask-an-extension) is on its own page.

## Order

1. The built-in extensions come first, then trusted programs by name.
2. Names, operations, fields and addresses are given out in this order.
3. Then an extension is registered after those that it requires, and otherwise by name. This is the order in which [events](events.md) are sent.

## Names

- **The first one keeps the name.** A trusted program with the name of a built-in extension is not started at all.
- **An operation belongs to the first extension that declares it.** So a program cannot replace `task.list`. The same goes for a field of a kind, and for an address on the server. It holds also when the first one is refused itself.
- **The group of an operation is free.** An extension can add operations to a group that others use too, such as `task.words`. In the group of a built-in command it gets [no command](generated-commands.md#names-that-are-taken), but `rdm op call` and other extensions can call it.
- **The manifest has to give the name** under which the program is trusted.

## Requirements

`requires` names other extensions, built-in ones included, with a range of versions. The built-in ones have the version of rdm. An extension is refused when one that it requires is missing, has another version, or was refused itself. So are all extensions that require each other in a circle.

Without `requires`, an extension can still call the operations of another one. It then finds out at the call that the other is not there.

## Kinds of a built-in

Only a built-in extension can declare a kind of document, such as `task`. A program cannot: a kind comes with checks that rdm runs as part of itself. It can [add fields](contributed-fields.md) to the kinds that there are.

A subscription can name a kind of any registered extension. Not requiring that extension is fine. But if no registered extension has the kind, yours is refused as a whole.

## Refusals

`rdm ext doctor` and `rdm op list` show for each refused extension:

| Message | Cause |
|---|---|
| `it requires host API <range>, but this host implements <version> …` | `api` does not include the version of this rdm |
| `it requires extension …` | A required one is missing, has another version, or was refused |
| `its requirements form a cycle …` | |
| `an extension of the same name was given first …` | It has the name of a built-in extension |
| `it was registered as <name>, but its manifest names it <other> …` | |
| `its operation <operation> is already declared by extension <other> …` | |
| `it contributes the field …` | The kind has the field, another extension adds it already, or there is no such kind |
| `the field <field> it contributes to kind <kind> has an invalid schema …` | |
| `its <event> subscription names kind <kind>, which this rdm does not register …` | |
| `operation <operation> has an invalid schema …` | It uses something outside of [the subset](schemas.md) |
| `its <route> answers a path that …` | On the server: the address belongs to the server or to another extension |
| `its manifest is invalid …` | A name is malformed, an operation, event or field is there twice, a [hint](command-hints.md#refusals) names no property, or a [route, a file](routes.md#refusals) or a slot cannot be as declared |
| `it failed to describe itself …` | The program is not there, did not start, ended, took more than [ten seconds](deadlines.md#the-limits), or answered with something that is no manifest |

What the user sees of it depends on the command:

| Command | With a refused extension |
|---|---|
| Its own, such as `rdm acme words` | `unrecognized subcommand`, exit 2 |
| One that changes plan data | Runs, and warns that the extension `does not see this write` |
| One that only reads | Runs, and says nothing |
| `rdm ext doctor` | Names the reason, exit 1 |
| Any, in a plan repo that [requires](../plan-data/repo-requirements.md#required-extensions) the extension | Is refused, exit 1 |
| `rdm serve` | Starts, and prints the reason |
