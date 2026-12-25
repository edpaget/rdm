# Repo requirements

A plan repo can say in `rdm.toml` which rdm it needs: the oldest version, and the extensions. An rdm that does not meet this refuses to work on the plan repo, even to read it, rather than misread a file.

## Minimum version

```toml
min_rdm_version = "0.25.0"
```

The value is a whole semantic version, such as `0.25.0`, and not `0.25` or `v0.25.0`. A pre-release is older than its release, so `0.25.0-dev` does not meet `0.25.0`. Build metadata is ignored.

An older rdm names the version it would have to be. `rdm serve` checks this once, when it starts. The check comes before anything else in `rdm.toml` is read, so other settings of a newer rdm do not hide it. Releases from before the key existed ignore it, so upgrade every rdm that works on a shared plan repo.

`rdm config set min_rdm_version <version>` sets it. A version newer than the running rdm is refused, so that nobody locks themselves out by mistake. Name a released version, because a development build reports the version of its source, and would be locked out by a later one.

`rdm --version` and `--help` work with any plan repo.

## When rdm raises it

Commands that write a roadmap file write its `phases` and `dependencies` as [links](reference-fields.md), which releases before `0.24.2` misread. So each of them makes sure that the minimum version is at least `0.24.2`:

- A lower value is raised, and a missing one is added as the first line. An equal or higher one stays.
- Nothing else in `rdm.toml` changes, comments included.
- The change belongs to the same changeset as the roadmap.

`rdm migrate links` does so once, and only if it changes a roadmap.

```console
$ rdm config set min_rdm_version 0.1.0
Set min_rdm_version = 0.1.0 in repo config
$ rdm roadmap update auth --title "Accounts" --no-edit
Updated roadmap 'auth'.
$ grep min_rdm_version plans/rdm.toml
min_rdm_version = "0.24.2"
```

If `rdm.toml` is not valid TOML, a command that writes a roadmap is refused, and writes nothing. Creating or removing a phase, reordering, splitting, promoting and changing dependencies write one too, and so does archiving or deleting a roadmap that another one depends on. Other commands go on with a [warning](configuration.md#refusals).

## Required extensions

```toml
[extensions.required]
acme = "^1.2"
```

Each entry has the name of an extension and a range of semantic versions. The [extension host](../../extension-host.md#required-extensions) says when it is met, which few commands work while it is not, and what else the table may hold.

A plan repo that turns on [`gates.reviewed`](configuration.md#keys) needs the extension `gates`, also without an entry.

rdm never writes this table, and does not raise the minimum version for it. Release 0.25.0 and older ones do not know the table and work on, so set `min_rdm_version` to a later release beside it.

## Trusted extensions

`rdm ext trust <extension> --path <executable>` allows an executable to run as an extension. It is recorded in the user's [global file](configuration.md#files), and nowhere in the plan repo:

```toml
[extensions.trusted.acme]
path = "/opt/acme/bin/rdm-ext-acme"
```

`path` is the only key, and is an absolute path. It is kept as given, also when it is a symbolic link, so a new version of the program at the same place needs no new trust. With a relative path, a wrong name or another key in the table, the whole file counts as malformed: rdm warns, and trusts nothing.

`rdm ext untrust <extension>` removes the entry. [Trust](../../extension-host.md#trust) says what a trusted program may do.

## Refusals

Each refuses every command on the plan repo but `rdm --version` and `--help`, and exits with 1. Under the last three, `rdm ext` works too.

| Message | Cause |
|---|---|
| `this plan repo requires rdm <version> or newer …` | This rdm is older than `min_rdm_version`. `rdm ext` is refused too |
| `invalid value '<value>' for 'min_rdm_version' …` | It is no semantic version, or no text |
| `this plan repo requires extensions this machine does not provide …` | A required extension is not trusted here, cannot run, or has a version outside the range. Or `gates.reviewed` is on, and this rdm was built without `gates` |
| `invalid value '<value>' for 'extensions.required.<extension>' …` | The name or the range is malformed |
| `'extensions.<key>' is not allowed in rdm.toml …` | There is a key other than `required` under `[extensions]` |

These refuse a single command:

| Message | Cause | Exit |
|---|---|---|
| `refusing to set min_rdm_version to <version> …` | The version is newer than this rdm | 1 |
| `refused to write the roadmap …` | `rdm.toml` is not valid TOML, so the minimum version cannot be raised | 1 |
