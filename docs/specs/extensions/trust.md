# Trust

An extension is a program that runs as you. rdm starts it only after you have said so, for this program, on this computer.

## What a trusted program can do

Everything that you can. It has your files, your credentials and your environment, and nothing confines it. rdm checks its [input and output](schemas.md), not what it does. Trust one as you would install any other program.

- **Whoever can replace the file can run code as you.** rdm remembers the path and not the content, so an update of the program needs no new trust.
- **Under a server, "you" is the account that runs the server.** A request from anybody who may use the server can make the extension work.
- **What it shows in a page is not checked.** Its markup and scripts are part of the page, with all that the page can do. See [Markup and scripts](pages.md#markup-and-scripts).

Those who call an extension are not trusted. Titles, texts and addresses can hold anything, so an extension has to check and escape what it did not write itself.

## Trusting one

```console
$ rdm ext untrust acme
Untrusted acme (was at <dir>)
$ rdm ext trust acme --path acme
Trusted acme at <dir>
  An executable extension runs with your authority: as you, with your environment, files and credentials, unsandboxed.
  Check that it starts with `rdm ext doctor`.
```

This writes an entry into [your own configuration](../plan-data/repo-requirements.md#trusted-extensions). Nothing else makes a program run:

- A plan repo can ask for an extension by name and version, but cannot say which program it is. So opening somebody's plan repo starts nothing new.
- A program is not found by its name on `PATH`.
- The name has to be the one in the [manifest](manifest.md). A second program under a trusted name replaces the first.

Trusting does not start the program. `rdm ext doctor` does, and says what is wrong with it.

## `rdm ext`

| Command | Does |
|---|---|
| `rdm ext list` | Lists the trusted extensions, and those that the plan repo requires with their range. Starts nothing |
| `rdm ext trust <name> --path <program>` | Trusts a program, or another one for the same name |
| `rdm ext untrust <name>` | Takes the entry out |
| `rdm ext doctor` | Starts each trusted extension and reports its version, its operations, or why it is refused. Names operations that have [no command](generated-commands.md#names-that-are-taken). Ends with exit 1 if an extension or a requirement fails |

All of them work in a plan repo whose requirements are not met, and outside of one.

With `--format json`, `rdm ext list` has `extensions` with `name`, `path` and `required`. `rdm ext doctor` has `extensions` with `ok` and either `manifest`, `commands` and `skipped`, or `refusal` and `message`, and `required`.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `no executable at <path> …` | There is no such file | 1 |
| `invalid value '<name>' for 'extensions.trusted.<name>' …` | A name is lowercase letters, digits and single hyphens, and starts with a letter | 1 |
| `extension '<name>' is not trusted …` | There is no entry to take out | 1 |
| `invalid config at <path> …` | Your configuration cannot be read, and rdm does not write over it | 1 |

A program with the name of a built-in extension is recorded with a warning, but [never started](registration.md#names).
