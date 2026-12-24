# Bootstrap and Init

## Overview

`rdm init` sets up everything you need in one command: repo directory, configuration files, and optional git remote. No environment variables or manual file editing required.

Configuration follows XDG conventions, separating user-wide preferences (global config) from plan repo data. Settings can be overridden per repo, by an environment variable, or per command.

## Usage

### First-time setup

Create a plan repo at the default location, `$XDG_DATA_HOME/rdm`, or `~/.local/share/rdm` when that variable is not set:

```bash
rdm init
```

With a default project and output format:

```bash
rdm init --default-project myproject --default-format json
```

This creates:
- The plan repo directory (with `rdm.toml`)
- Global config at `~/.config/rdm/config.toml`, which holds the default format
- The `myproject` project directory

### Custom repo location

```bash
rdm --root ~/Documents/my-plans init --default-project work
rdm config set --global root ~/Documents/my-plans
```

The second command makes later rdm commands use that repo. Without it, each needs `--root` or `RDM_ROOT`.

### Cloning a shared plan repo

Bootstrap from an existing remote repo:

```bash
rdm init --remote git@github.com:team/plans.git
```

The remote is validated and configured for future push/pull. Combine with other flags as needed:

```bash
rdm init --remote git@github.com:team/plans.git --default-format table
```

### Repo resolution

`RDM_ROOT` is not required after init. The repo location resolves through:

1. `--root` CLI flag
2. `RDM_ROOT` environment variable
3. `root` in global config
4. The default location (`$XDG_DATA_HOME/rdm`, else `~/.local/share/rdm`)

### Managing configuration

```bash
rdm config list                                  # all settings with sources
rdm config get default_format                    # single setting
rdm config set default_project myproject         # set in repo config
rdm config set --global default_format json      # set in global config
```

#### Configuration keys

These are the keys a new setup needs. `rdm config list` prints all of them.

| Key | Scope | Description |
|-----|-------|-------------|
| `root` | global only | Path to the default plan repo |
| `default_project` | repo or global | Default project for commands |
| `default_format` | repo or global | Output format: `human`, `json`, `table`, `markdown` |
| `remote.default` | repo | Default remote name for push/pull |

#### Configuration hierarchy

Highest precedence first:

1. **CLI flags** (`--root`, `--format`, `--project`)
2. **Environment variables** (`RDM_ROOT`, `RDM_FORMAT`, `RDM_PROJECT`)
3. **Repo config** (`<repo>/rdm.toml`)
4. **Global config** (`$XDG_CONFIG_HOME/rdm/config.toml`)
5. **Built-in defaults**

## Limitations

- No interactive wizard — all options are passed as flags.
- Custom templates and hook scripts are not supported during init.
