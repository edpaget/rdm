# Configuration

A setting has a key, such as `default_branch`. It can come from an option, an environment variable, the plan repo or the user's own configuration, and [one order](#which-value-wins) decides which value counts. `rdm config set` refuses a key that rdm does not know, and most values that a key cannot have. It does not check that a project, a branch or a remote of that name exists, or that a glob closes its brackets.

## Files

| File | Holds |
|---|---|
| `rdm.toml`, at the root of the plan repo | The settings of the plan repo, for everyone who uses it. Without this file a directory is no plan repo |
| `$XDG_CONFIG_HOME/rdm/config.toml`, else `~/.config/rdm/config.toml` | The user's own settings, called global |

```toml rdm.toml
default_project = "demo"

[gates]
reviewed = true

[projects.demo.dispatch]
verify = "npm test"
```

In both files a dot in a key separates a table from the key in it.

## Keys

`repo` means `rdm.toml`, `global` the user's file, and `project` a value [for one project](#per-project) in `rdm.toml`.

| Key | Scope | Default | Environment variable | Meaning |
|---|---|---|---|---|
| `default_project` | repo, global | none | `RDM_PROJECT` | The project of a command without `--project`, except [`rdm search`](tags.md#finding) |
| `default_format` | repo, global | `human` | `RDM_FORMAT` | The output of a command without `--format`: `human`, `json`, `table` or `markdown` |
| `remote.default` | repo, global | none | none | The git remote that the plan repo is synced with |
| `root` | global | `$XDG_DATA_HOME/rdm`, else `~/.local/share/rdm` | `RDM_ROOT` | Where the plan repo is |
| `default_branch` | repo, global, project | `main` | `RDM_DEFAULT_BRANCH` | The branch of the source repository that changes are compared with. The [project's own](project-file.md#fields) `source.default_branch` comes first |
| `server.quick_filters` | repo | none | `RDM_SERVER_QUICK_FILTERS` | The [quick filters](tags.md#quick-filters) of the web pages |
| `dispatch.verify` | repo, project | none | `RDM_DISPATCH_VERIFY` | The command that [verifies](../review/verify-gate.md) an implementation |
| `gates.reviewed` | repo, project | `false` | `RDM_REVIEWED_GATE`, then `RDM_GATES_REVIEWED` | Whether the status `reviewed` [requires a review](../review/reviewed-gate.md) |
| `guidance.documents` | repo, project | `docs/guidance/*.md` | `RDM_GUIDANCE_DOCUMENTS` | A glob for the project's [guidance documents](../review/guidance-documents.md#where-documents-are) |
| `citations.documents` | repo, project | `docs/**/*.md` | `RDM_CITATIONS_DOCUMENTS` | A glob for the documents that [code can cite](citations.md#which-documents-can-be-cited) |
| `min_rdm_version` | repo | none | none | The oldest rdm that [may open the plan repo](repo-requirements.md#minimum-version) |
| `server.access.user_header` | global | none | `RDM_SERVER_ACCESS_USER_HEADER` | The header in which a proxy on this machine names the user |
| `server.access.capability_header` | global | none | `RDM_SERVER_ACCESS_CAPABILITY_HEADER` | The header with what the user was granted |
| `server.access.capability` | global | none | `RDM_SERVER_ACCESS_CAPABILITY` | The capability in it that holds the user's level |
| `server.access.level` | global | none | `RDM_SERVER_ACCESS_LEVEL` | One level for every named user: `read`, `write`, `commit` or `sync` |
| `server.access.cloudflare` | global | `false` | `RDM_SERVER_ACCESS_CLOUDFLARE` | Whether [Cloudflare Access](../server/proxy-headers.md#cloudflare-access) names the user |
| `server.access.hook` | global | none | `RDM_SERVER_ACCESS_HOOK` | The address of the [authorization hook](../server/authorization-hook.md#the-question) that is asked about each request |
| `server.access.hook_headers` | global | none | `RDM_SERVER_ACCESS_HOOK_HEADERS` | The headers the hook is sent, separated by commas |
| `server.access.hook_timeout` | global | `5` | `RDM_SERVER_ACCESS_HOOK_TIMEOUT` | How many seconds the hook has to answer, 1 to 60 |
| `server.allow_sync` | global | `false` | `RDM_SERVER_ALLOW_SYNC` | Whether requests to the server may [fetch, pull and push](../server/syncing.md#switching-it-on) |
| `server.sync_timeout` | global | `45` | `RDM_SERVER_SYNC_TIMEOUT` | How many seconds each of those may take, 1 to 3600 |

[Access settings](../server/access-settings.md#which-go-together) says which of the `server.access` keys go together.

The value of a key that is true or false is `true` or `false`. The variables `RDM_SERVER_ACCESS_CLOUDFLARE` and `RDM_SERVER_ALLOW_SYNC` also take `1` and `0`.

The two globs begin at the root of the source repository. One that begins with `/` or `!`, or has an empty, `.` or `..` part, can match nothing and is refused.

The keys `plan_review`, `hook_timeout_secs` and `max_refutations` are retired. A file that has one still loads, and the value has no effect. The line goes when rdm next writes the file.

## Which value wins

The first of these that has a value:

1. The option of the command, such as `--project`, `--format`, `--root` or an option of `rdm serve`.
2. The environment variable.
3. `rdm.toml`, for the project.
4. `rdm.toml`, for the whole plan repo.
5. The global file.
6. The default.

A value counts only in the files that the key's scope names. If a `server.access` key, `server.allow_sync` or `server.sync_timeout` is in `rdm.toml`, `rdm serve` warns that it has no effect: who may do what on a machine is not for a plan repo to say.

A blank `dispatch.verify`, `guidance.documents` or `citations.documents` counts as not set.

rdm looks for the plan repo only at the path these give, and never in the working directory or above it.

## Per project

`rdm config set <key> <value> --project <project>` sets a key for one project, in the table `[projects.<project>]`. The project need not exist.

`--project` has to be given to `rdm config`: it takes the project neither from `RDM_PROJECT` nor from `default_project`.

## Reading and setting

| Command | What it does |
|---|---|
| `rdm config list` | Prints every key with its value, and where that comes from |
| `rdm config get <key>` | The same for one key |
| `rdm config set <key> <value>` | Sets it in `rdm.toml`. That is a change of the plan repo, to be [committed](commit-and-discard.md) |
| `rdm config set <key> <value> --global` | Sets it in the global file |
| `rdm info` | Prints the plan repo, project, branch and format in use |

```console
$ rdm config set default_branch trunk --project demo
Set default_branch = trunk in project config for 'demo'
$ rdm config get default_branch --project demo
trunk  (source: project config)
$ rdm config get default_branch
(not set)
$ RDM_DEFAULT_BRANCH=next rdm config get default_branch --project demo
next  (source: environment variable)
$ rdm config set gates.reviewed maybe
error: invalid boolean value: maybe — use 'true' or 'false'
# exit 1
```

A key that is nowhere set is shown as `(not set)`, without its default. To remove a key, delete its line in the file. Setting `server.quick_filters` to `""` has the same effect, but the key then has an empty value and is not `(not set)`.

`rdm config set` writes the whole file anew. Comments, and keys that rdm does not know, are lost. The table `[models]`, and `[agents]` in the global file, are kept as they are, with keys in them that rdm does not know.

`rdm init` creates the global file when there is none, and leaves one that exists as it is. With `--default-format` it writes the file as `rdm config set --global` does.

`rdm config get` and `rdm config list` read `RDM_DEFAULT_PROJECT`, `RDM_DEFAULT_FORMAT`, `RDM_REMOTE_DEFAULT` and `RDM_MIN_RDM_VERSION`, which no other command does. They do not read `RDM_PROJECT` and `RDM_FORMAT`. `rdm info` reports the project and format that apply.

The path and query of `server.access.hook` can hold a secret, and are shown as `(hidden)`. An address that is not a plain `http://<host>` one, such as one with `https` or a password, is hidden whole.

## Tables that are not keys

`rdm config` neither shows nor sets these:

| Table | File | Holds |
|---|---|---|
| `[projects.<project>]` | `rdm.toml` | The values [for one project](#per-project) |
| `[extensions.required]` | `rdm.toml` | The extensions the plan repo [needs](repo-requirements.md#required-extensions) |
| `[extensions.trusted.<extension>]` | Global | The extensions the user [trusts](repo-requirements.md#trusted-extensions) |
| `[agents]` | Global | The [default agent and place](../agents/places.md#defaults) of `rdm agent launch`, and the [editor commands](../agents/editors.md#the-commands) |
| `[models]` | Both | Which model does which [step of a dispatch](../lane/model-settings.md) |

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `unknown config key: <key> …` | There is no such key. The message lists all | 1 |
| `unknown config key '<key>': it is retired …` | The key has no effect any longer | 1 |
| `'<key>' can only be set in repo config …`, `… global config …` | It is set in a file that its scope does not name | 1 |
| `'<key>' cannot be set per project …` | Its scope does not name `project` | 1 |
| `invalid value '<value>' for '<key>' …`, `invalid boolean value: <value> …`, `invalid <key>: …`, `<key> must …`, `'<key>' requires a non-empty command …` | The key cannot have this value | 1 |
| `invalid value '<value>' for '<variable>' — valid values: true …` | The variable of a key that is true or false holds something else. Every command that needs the key is refused | 1 |
| `no plan repo found at <dir> …` | There is no `rdm.toml` | 1 |
| `<path> was left as it is, because it could not be read …`, `invalid config at <path>: …` | A command would change the global file, and that has an error in it | 1 |

A file that is not valid TOML, or has a value of the wrong kind, does not stop the other commands. They print `warning: ignoring malformed config …` and go on as if the file were empty. Six cases differ:

- `rdm serve` does not start when the global file is malformed, because access to the server may depend on it.
- `rdm model` is refused when either file is malformed, or a value under `[models]` is [wrong](../lane/model-settings.md#refusals). So is `rdm agent-config claude` where it writes definitions for models.
- `rdm agent launch` is refused when the global file is malformed and the launch needs a [default](../agents/places.md#defaults) or an [editor command](../agents/editors.md#the-commands) from it.
- `rdm config set` replaces a malformed `rdm.toml` by one that holds the new key alone.
- A command that writes a roadmap [is refused](repo-requirements.md#when-rdm-raises-it) when `rdm.toml` is not valid TOML.
- A wrong `min_rdm_version` or `[extensions]` in `rdm.toml` [refuses every command](repo-requirements.md#refusals).

Any other key that rdm does not know is ignored in a file. For one under `[models]`, `rdm model` prints a warning, and for one under `[agents]`, `rdm agent launch` does when it reads the [defaults](../agents/places.md#defaults). Only under `[server]` and `[extensions]` of the global file it makes the file malformed.
