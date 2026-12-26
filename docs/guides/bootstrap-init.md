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
- Global config at `~/.config/rdm/config.toml`, which holds the default format. Without `--default-format`, one that exists is left as it is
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

`RDM_ROOT` is not required after init. [Which value wins](../specs/plan-data/configuration.md#which-value-wins) says where rdm looks for the plan repo, and [Keys](../specs/plan-data/configuration.md#keys) has the default location.

### Managing configuration

```bash
rdm config list                                  # all settings with sources
rdm config get default_format                    # single setting
rdm config set default_project myproject         # set in repo config
rdm config set --global default_format json      # set in global config
```

A new setup needs the keys `root`, `default_project`, `default_format` and `remote.default`. [Configuration](../specs/plan-data/configuration.md) describes every key, where it can be set, and which value wins when several are.

## Limitations

- No interactive wizard — all options are passed as flags.
- Custom templates and hook scripts are not supported during init.
