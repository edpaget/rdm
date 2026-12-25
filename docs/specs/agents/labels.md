# Labels

A label says what a session is for, such as `task/fix-login`. It makes `rdm agent launch` safe to repeat: while a session with the label is running, a launch with it starts nothing. So a script or a key binding can launch without looking first, even twice at the same moment.

## A second launch

It answers with the session that is running, and exits with 0. The first line is then `Session <id> already runs under that label: nothing was started.` In JSON `started` is `false`.

**Of the second launch only the label counts.** Its prompt, directory, agent, place and other options are not used. So a launch with `--agent codex` can be answered with a session of Claude Code, and what is printed describes that session.

**It has to be a valid launch all the same.** An option, a directory or a prompt that would be refused for a new session is refused here too. Only when a session is to start does rdm look whether the agent is installed, tmux is there, and the prompt is [short enough](prompts.md#how-long-it-can-be).

## When a label is free

- **Once its session has ended,** the next launch starts a new one. The ended session goes off the list then, unless the new one could not be started.
- **If rdm cannot find out** whether the session has ended, it refuses the launch rather than start a second one.
- **In an editor** rdm can never find that out. A launch with the label is refused until the session is off the list. Go to it, or [unregister](editors.md#when-a-session-ends) it once it has ended.

```console
$ rdm agent launch --dir code --prompt "Fix the login" --place editor --label task/fix-login
Started session <id>.

Agent: claude
Place: editor
Directory: <dir>/code
Label: task/fix-login
$ rdm agent launch --dir code --prompt "Fix the login" --place editor --label task/fix-login
error: session <id> has the label `task/fix-login` and is in an editor, where rdm cannot tell whether it still runs, …
# exit 1
```

[`rdm agent register`](editors.md#registering-a-session) never answers with another session, because the editor's own is there already. It is refused while a session with its label is running or may be, in whichever place.

## Refusals

Nothing is started or recorded then. Each exits with 1. A [record that cannot be read](list.md#refusals) can hold a label too.

| Message | Cause |
|---|---|
| `` session <id> is running under the label `<label>` … `` | `register` was given the label of a session that is running |
| `` session <id> has the label `<label>` and is in an editor … `` | rdm cannot tell whether it still runs |
| `` session <id> has the label `<label>` and may still be running … `` | The state is [`unknown`](list.md#states). The message has the reason |
