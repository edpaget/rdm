# Focus and stop

`rdm agent focus <session>` brings a session to the front, or says how to attach to it. `rdm agent stop <session>` ends one and takes it off the list. Neither has options of its own.

## Which session is meant

`<session>` is an id, a label or a name, in full. rdm looks for it in that order, and stops at the first that fits. This holds for `rdm agent unregister` too.

If several sessions fit, the one that is `alive` is meant. One in an editor counts as `alive` here, because it may be. If that does not leave a single one, the command lists their ids and does nothing.

## Going to it

- **In tmux** `focus` selects the session's window. If you are in another tmux session of the same server, your client is switched to the one with the window. A window that is linked into your session as well is selected there. If the switch fails, the window is selected all the same, and a warning says so.
- **From outside that tmux server,** or from another one, `focus` works too. It selects the window, and you attach to that tmux to see it.
- **In the background** there is no window. `focus` changes nothing, and prints the command that attaches to the session, for you to run: `Session <id> runs without a window. Attach to it with: claude attach 7c5dcf5d`. In JSON that is `command`, which is `null` in the other places.
- **In an editor** `focus` runs the [command that shows the session](editors.md#showing-a-session), and says that the editor was asked. rdm does not learn what the editor did.

## Ending it

- **In tmux** `stop` closes the agent's pane. That ends a Codex session too, although Codex can have a server that several windows share: rdm starts Codex so that the session is in its own window ([how, and for which versions](../../decisions/codex-sessions-stay-in-their-window.md)). `codex agents` therefore does not show it as a running one.
- **In the background** it runs `claude stop`, which keeps the conversation, and waits up to about 10 seconds until Claude Code lists the session as ended.
- **In an editor** it is refused. Such a session belongs to the editor, so end it there.

A session that does not end stays on the list, and `stop` fails. One that had ended before is only taken off the list.

`stop` leaves the directory alone, with its branch and all that is in it. That includes a worktree that Claude Code made for itself: rdm never runs `claude rm`, which may delete one.

It ends only sessions that `rdm agent launch` started. A window or a background session that you opened yourself is not found, whatever it is called.

In JSON `stopped` is `true` when this command ended the session. It is `false` when the session had ended before, with the state `gone`, or when [nobody can say](launching.md#when-a-start-is-not-certain), with the state `unknown`.

## Refusals

After each of these the session is still on the list, if it was there.

| Message | Cause | Exit |
|---|---|---|
| `the following required arguments were not provided: …` | `<session>` is missing. Also from `unregister` | 2 |
| `` no session on the list has the id, label or name `<session>` … `` | `focus` or `unregister` found none | 1 |
| `` no launched session has the id, label or name `<session>` … `` | `stop` found none | 1 |
| `` `<session>` names more than one session … `` | See [above](#which-session-is-meant) | 1 |
| `session <id> has ended …` | There is nothing for `focus` to go to | 1 |
| `cannot tell whether session <id> is running: …` | The [state](list.md#states) is `unknown`, for the reason in the message | 1 |
| `cannot bring session <id> to the front: …` | tmux failed. Or the editor's command is not there, failed, or took longer than 10 seconds | 1 |
| `session <id> is in an editor, and no command that shows it was recorded …` | `editor_focus_command` was not set at the launch, or `register` was given no command | 1 |
| `session <id> belongs to the editor that shows it …` | `stop` was asked to end a session in an editor | 1 |
| `session <id> did not end: …` | It is still running after `stop`, `claude` could not be run, or rdm cannot find out | 1 |
