# Verification

A project names one command that tells whether a change is sound, such as a script that runs its tests. `rdm verify run` runs it in the worktree of an item, and its exit status is the answer. A [change review](change-reviews.md) then starts from work that is known to pass.

## The command

It is the key `dispatch.verify` of `rdm.toml`: one line of shell, for the plan repo or for one project.

```toml
[dispatch]
verify = "bash scripts/ci.sh"

[projects.demo.dispatch]
verify = "npm test"
```

The value of the project comes before that of the plan repo, and `RDM_DISPATCH_VERIFY` before both. A blank value counts as none, so the next one applies. See [configuration](../plan-data/configuration.md#keys) for the key itself.

Set the command with `rdm config set dispatch.verify "bash scripts/ci.sh"`, with `--project <project>` for one project. For a script, `rdm config get dispatch.verify --raw` prints the bare value, and nothing if there is none.

rdm does not look for a command when none is set, in the project's CI configuration for example. An agent that does so [leaves the configuration alone](../../decisions/guessed-verify-commands-are-not-configured.md).

## `verify resolve`

`rdm verify resolve` prints the command that would run for the project, or `unresolved`. It runs nothing, and exits with 0 either way. `--format json` gives `resolved` and `command`.

## `verify run`

`rdm verify run` runs the command with `sh -c` in the current directory. With `--item <item>`, given in the source repository or one of its worktrees, it runs in the [worktree](worktrees.md) of the item. For a phase that is the one of its roadmap.

`<item>` is `task/<slug>`, `<roadmap>`, `<roadmap>/<phase>`, `roadmap/<slug>` or `phase/<roadmap>/<phase>`.

It prints the last 4,000 characters of what the command wrote, standard output first and standard error after it, and a line with the result. `--format json` gives:

| Field | Meaning |
|---|---|
| `resolved` | `false` if no command is set |
| `command` | The command, or `null` |
| `exit` | The exit status of the command. `null` if it did not run, or was stopped by a signal |
| `status` | The exit status of `rdm verify run` |
| `tail` | The last 4,000 characters. `null` if the command did not run |

```console
$ rdm config set dispatch.verify 'grep "failures >=" src/login.rs'
Set dispatch.verify = grep "failures >=" src/login.rs in repo config
$ cd code
$ rdm verify run --item task/fix-login
        self.failures >= 5
verify: passed (grep "failures >=" src/login.rs)
$ rdm verify run --format json
{
  "command": "grep \"failures >=\" src/login.rs",
  "exit": 1,
  "resolved": true,
  "status": 1,
  "tail": ""
}
# exit 1
$ rdm verify run --item auth/design
warning: no rdm worktree for 'auth' — create one with `rdm worktree add auth`, or omit --item to run in the current directory
verify: FAILED — the command was not run to completion (grep "failures >=" src/login.rs)
# exit 3
```

`rdm verify run` changes no status, and a status change does not run it. Who drives the work decides what follows from the result; [Verification](../lane/dispatch.md#verification) says what rdm's own skills do.

## Not a task runner

rdm runs [one command, and runs it whole](../../decisions/one-verify-command.md). It has no steps, no timeout, no retries and nothing that runs in parallel, and it takes no meaning from the output. All that belongs into the script, or the tool, that the command calls.

## Exit codes

| Situation | Exit | `resolved` | `exit` |
|---|---|---|---|
| The command ran to its end | That of the command | `true` | The same |
| No command is set, whatever `--item` says | 2 | `false` | `null` |
| `--item` names no known item, or one without a worktree here | 3 | `true` | `null` |
| A signal stopped the command | 1 | `true` | `null` |

A command can exit with 1, 2 or 3 as well. So read `resolved` and `exit` of the JSON output to tell these cases apart. With 3 the command is known, but not where to run it, and `warning:` on standard error says why.

A value of more than one line is refused, before `--item` is looked at. `rdm verify resolve` prints it all the same.

| Message | Cause | Exit |
|---|---|---|
| `'dispatch.verify' is multi-line, which rdm refuses to run …` | The value has a line break | 1 |
| `'dispatch.verify' requires a non-empty command …` | `rdm config set dispatch.verify ""` | 1 |
| `'dispatch.verify' can only be set in repo config …` | `rdm config set dispatch.verify "npm test" --global` | 1 |
