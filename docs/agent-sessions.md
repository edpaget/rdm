# Agent sessions

`rdm agent` opens an interactive coding agent on a prompt, in a directory you
name, and finds the session again later: you can list the sessions, go to one,
and end one. The agent runs in a tmux window of its own, in the background
without a terminal until you attach to it, or [in your
editor](#sessions-in-an-editor). In all of them you can read along, answer its
questions and type.

The agent is Claude Code (`claude`), Codex (`codex`) or Pi (`pi`), and the one
you launch must be installed. Codex and Pi do not run in the background. tmux is
needed only for sessions in tmux. The commands need no plan repo and no project,
and they change nothing in the plan repo.

This page covers starting the agents and finding them again. Which of rdm's
skills work inside Codex or Pi is another matter, and the subject of roadmaps
of their own: `codex-drives-rdm-items`, `codex-autopilot` and
`pi-agent-support`.

| Command | What it does |
|---|---|
| `rdm agent launch` | starts an agent in a new tmux window, in the background or in your editor |
| `rdm agent list` | lists the sessions, whether each is alive and what it is doing |
| `rdm agent focus <session>` | goes to a session's window, asks your editor to show it, or prints the command that attaches to it |
| `rdm agent stop <session>` | ends a session and leaves its directory as it is |
| `rdm agent register` | puts a session your editor started by itself on the list |
| `rdm agent unregister <session>` | takes a session in your editor off the list, once it has ended there |

## Launching

```bash
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test in parser.rs"
```

```text
Started session 9818143d-a6b0-47ae-80d8-d0d9c71b4481.

Agent: claude
Place: tmux
Directory: /home/me/fbm-parser
```

This was run inside tmux, so the agent got a new window there. You stay in the
window you are in. The agent's window closes when the agent ends.

The prompt reaches the agent as you wrote it: quotes, line breaks and `$` stay
as they are, once your own shell has passed them on. For a long prompt, keep it
in a file and pass `--prompt "$(cat prompt.md)"`.

What a `/` at the start does depends on the agent. Claude Code runs the skill or
command of that name. Pi does so for its skills (`/skill:<name>`), its prompt
templates and the commands of its extensions. For Codex it is plain text; name a
skill with `$` there. A few other prompts are refused, see [Limits](#limits).

**The prompt is not secret.** The agent gets it as an argument of its command,
so for as long as the session runs, other users of the machine can read it in
the process list (`ps`). Put a password or a token in a file that only you can
read, and name that file in the prompt instead.

| Option | Meaning |
|---|---|
| `--dir <DIR>` | the directory to run in; it must exist, and you must be able to enter it |
| `--prompt <PROMPT>` | what the agent is to do |
| `--name <NAME>` | a name for the session, and for its window if it has one |
| `--label <LABEL>` | makes the launch safe to repeat, see [Labels](#labels) |
| `--model <MODEL>` | the model to use, as the agent's own `--model` takes it; not in your editor |
| `--permission-mode <MODE>` | the permission mode to start in, for Claude Code only and not in your editor: `acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk` or `plan` |
| `--agent <AGENT>` | the agent: `claude`, `codex` or `pi`, see [Agents](#agents) |
| `--place <PLACE>` | where to run it: `tmux`, `background` or `editor`, see [Places](#places) |

rdm passes no model and no permission mode unless you give one, so the agent
uses its own defaults. It does not check that the agent knows the model.

### Places

| Place | What it is | Agents |
|---|---|---|
| `tmux` | a new window of the tmux session you are in | `claude`, `codex`, `pi` |
| `background` | the agent's own background mode, without a terminal; for Claude Code that is `claude --bg` | `claude` |
| `editor` | your editor, which a [command you configured](#sessions-in-an-editor) asks to open the session | `claude`, `codex`, `pi` |

Which one a launch uses is decided by the first of these that says something:

1. `--place`
2. `default_place` in your [configuration](#your-defaults)
3. `tmux` if you are inside tmux (`TMUX` is set and not empty), otherwise
   `background`

`editor` is used only if one of the first two names it.

An agent and a place that do not go together are refused, and the message lists
the places that agent can run in. rdm never picks another place for you. So
outside tmux `--agent codex` alone is refused, because the place is then
`background`. `--place tmux` is refused there too: launch Codex and Pi from
[inside tmux](#which-tmux), or with `--place editor`.

**In the background, Claude Code may work in another directory.** Before a
background session edits files in the main checkout of a git repository, it
moves to a worktree of its own under `.claude/worktrees/`. One that you launch
in a linked worktree stays there. `rdm agent list` shows the directory you
launched it in.

### Agents

| | `claude` | `codex` | `pi` |
|---|---|---|---|
| `--place tmux` | yes | yes | yes |
| `--place background` | yes | no, [see below](#why-codex-has-no-background-place) | no, Pi has no background mode |
| `--place editor` | yes | yes | yes |
| `--dir`, `--prompt`, `--label` | yes | yes | yes |
| `--name` | names the session and the window | names the window and the session in rdm's list; Codex does not learn it | names the session and the window |
| `--model` | yes | yes | yes, also a pattern, or a model with `:<thinking>` |
| `--permission-mode` | yes | refused: Codex has a sandbox and an approval policy, two settings, and none of the modes is known to equal a pair of them | refused: Pi has no permission modes |
| [Activity](#activity) in `rdm agent list` | yes | always `unknown` | always `unknown` |

An option that an agent has no equivalent for is refused by its name, and
nothing is started: rdm does not guess at something similar. Set Codex's
sandbox and approval policy in Codex's own configuration.

The table says what holds in tmux and in the background. In your editor,
`--model` and `--permission-mode` are refused for every agent, because the
[command](#sessions-in-an-editor) does not carry them, what becomes of the name
is up to the editor, and the activity is always `unknown`.

The columns for Codex and Pi hold for Codex 0.155.1 and Pi 1.11.0. They were
taken from the programs' help, documentation and source.

#### Why Codex has no background place

Codex has no supported way to start an interactive session without a terminal,
find it again from a script and end it. These come near:

| Command | Why it does not serve |
|---|---|
| `codex agents` | a screen of the sessions on Codex's shared server, for a person; it takes no prompt |
| `codex app-server daemon`, `codex remote-control` | experimental, and they manage the shared server, not a session |
| `codex queue` | adds a prompt to a session that exists already |
| "Run in background" inside Codex | leaves a session on the shared server, but only by hand from its window |
| `codex exec` | does one task without a person and ends; you cannot answer it or type to it |

Codex 0.180.0 is no different in this. If a later one gains such a mode, rdm can
offer the place for it.

### Your defaults

`~/.config/rdm/config.toml` can name the agent and the place for launches that
give no flag:

```toml
[agents]
default_agent = "claude"
default_place = "background"
```

`default_agent` is `claude`, `codex` or `pi`, and `claude` when you do not set
it. `default_place` is `tmux`, `background` or `editor`. With Codex or Pi as the
default agent, `background` as the default place refuses every launch without a
flag.

The same table holds `editor_command` and `editor_focus_command`, the commands
for [sessions in an editor](#sessions-in-an-editor).

Edit the file by hand; `rdm config set` does not know these keys. A plan repo's
`rdm.toml` cannot set them: there rdm ignores the defaults, and an editor
command refuses launches in the editor. If your file cannot be read, or a value
is no name rdm knows, a launch starts nothing and names the file and the key.
With both `--agent` and `--place` the defaults are not read, and the file only
for a launch in the editor.

### Directories the agent does not trust

In a tmux window, an agent that wants to know whether you trust the directory
asks there. It does not start on the prompt until you answer, so go to the
window and do that first. Claude Code and Codex ask in a directory you have not
decided about. Pi asks only where a project brings settings or extensions of its
own. rdm never answers for you.

In the background, where only Claude Code runs, nobody would see the question,
so Claude Code refuses and nothing is started. Run `claude` in that directory
once, accept the trust prompt, and launch again. Trust in your home directory
is not remembered: launch in a project's directory instead, or with `--place
tmux`. Claude Code before version 2.1.281 does not check trust in the
background at all.

In your editor, it depends on how the editor runs the agent whether you are
asked.

### When nothing is started

A launch that cannot work is refused before anything opens, and the message
says why. Among the reasons: the agent is not on your `PATH`, it does not take
an option you gave or would [misread the prompt](#limits), the directory does
not exist or you cannot enter it, or you chose `tmux` and are not inside it or
it is not installed. If tmux itself refuses the window, or something fails
after it opened, rdm closes what it opened. If it cannot, the message names the
window that may still be open, so that you can close it.

In your editor, rdm does not look for the agent, because the editor starts it.
There a launch starts nothing if the command is not configured, cannot be run
or fails; if it fails, the message holds what it printed.

### When a start is not certain

In the background rdm depends on what `claude` answers. Sometimes that does not
say whether a session is running: `claude` succeeds with words rdm does not
know, does not end within 150 seconds, or names a session that it does not list
within 10 seconds.

The launch then fails, says that the start is not certain and what `claude`
answered, and keeps the session in the list as `unknown`. Its label is not
given to another session, because that could make a second one. Look in `claude
agents` whether it runs. Then clear it:

```bash
rdm agent stop <id>
```

If `claude` had named the session, `stop` also ends it. Otherwise rdm cannot,
and only removes it from its list: a session that does run has to be ended with
`claude stop`. If nobody can confirm that it ended, a warning says so, and in
JSON `stopped` is `false` and `state` is `unknown`.

In your editor a start is not certain if the command is still running after 20
seconds; rdm then ends it. Look in the editor whether the session is open. If it
is not, clear it with `rdm agent unregister <id>`.

### While a session starts

A launch in the background waits until `claude` has started the session, which
can take a while when its service has to start first. A launch in your editor
waits up to 20 seconds for the command. Another `launch`, `stop`, `register` or
`unregister` waits meanwhile, for up to 30 seconds, and then says that another
command is still running. Run it again.

### Labels

A label says what a session is for. While a session with a label is running, a
second launch with that label starts nothing and answers with the running one:

```bash
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test" --label task/fix-parser
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test" --label task/fix-parser
```

```text
Session 9818143d-a6b0-47ae-80d8-d0d9c71b4481 already runs under that label: nothing was started.

Agent: claude
Place: tmux
Directory: /home/me/fbm-parser
Label: task/fix-parser
```

That lets a script or a key binding launch without looking first, even twice at
the same moment. In JSON, `started` is `false`.

Of the second launch, only the label counts. Its prompt, directory, agent,
place, model and other options are not used, so a launch with `--agent codex`
can be answered with a Claude Code session that is running. The lines above
describe that session, not the launch. The second launch must still be a valid
one.

Once the session has ended, the label is free and the next launch starts a new
one. If rdm cannot find out whether the session has ended, it refuses the
launch rather than start a second one.

That is always so for a session in your editor. A launch with its label is
refused until the session is off the list: go to it with `rdm agent focus`, or
remove it with `rdm agent unregister` once it has ended.

`rdm agent register` never answers with another session. It is refused while a
session with its label is running or may be, wherever that one runs.

## Listing

```bash
rdm agent list
rdm agent list --format json
```

```json
{
  "sessions": [
    {
      "activity": "busy",
      "agent": "claude",
      "directory": "/home/me/fbm-parser",
      "id": "9818143d-a6b0-47ae-80d8-d0d9c71b4481",
      "label": "task/fix-parser",
      "name": "parser",
      "place": "tmux",
      "started_at": "2026-12-24T17:29:31.544359Z",
      "state": "alive"
    }
  ]
}
```

`name` and `label` are `null` for a session without one. The state is asked of
tmux, or of Claude Code for a session in the background, each time:

| State | In tmux | In the background |
|---|---|---|
| `alive` | the agent is running in its window | it is working, waits for you, or has finished and its process still runs |
| `gone` | the agent ended, its window was closed, or its tmux server is not running any more | it has finished and has no process any more, it failed, it was stopped, or Claude Code no longer lists it |
| `unknown` | tmux could not be asked | Claude Code could not be asked or gave an unexpected answer, or the [start is not certain](#when-a-start-is-not-certain) |

A session in your editor is always `unknown`, because only the editor knows
whether it still runs. It stays in the list until it is
[unregistered](#sessions-in-an-editor).

For the other places a warning says why a state is unknown. A session there that
is gone stays in the list until you stop it, or launch again with its label.

Claude Code may end the process of a background session that has been waiting
for an hour. Such a session still is `alive`: its work is not over, attaching
resumes it, and a launch with its label must not start a second one. A session
that has *finished* is `gone` once its process has ended, although `claude
attach` can still resume the conversation, because its label should be free
once the work is done.

### Activity

What an alive session is doing, as far as its agent says:

| Activity | Meaning |
|---|---|
| `busy` | it is working |
| `waiting` | it waits for you, for an answer or a permission |
| `idle` | it is done with what it was asked, and waits for the next prompt |
| `unknown` | the agent did not say, or the session is not alive |

Codex and Pi sessions are always `unknown`, which says nothing is wrong: neither
agent has a supported way for rdm to ask. Codex tells it only over a protocol it
calls experimental, and Pi only to its own terminal. Whether such a session is
`alive` or `gone` is known as for any other.

For Claude Code it comes from `claude agents --json`, in both places. If that
fails, sessions in tmux keep their state and lose only their activity, and a
warning says so. Only `list` asks for the activity of a session in tmux;
`launch` and `focus` give `unknown` for it.

## Going to a session and ending it

```bash
rdm agent focus task/fix-parser
rdm agent stop task/fix-parser
```

Both take a session's id, its label or its name, looked for in that order. If
several sessions match, the one that is alive is meant; if that does not leave
one, the command lists their ids and does nothing.

`focus` selects the session's window. If that window is in another tmux session
than the one you run the command from, your client is switched to it. A window
that is in your session as well is selected there.

A session in the background has no window. `focus` changes nothing then and
prints the command that attaches to it, for you to run where you want it:

```text
Session 5b0c6a52-54f3-4d6e-9d2a-0f6f1f7f8f55 runs without a window. Attach to it with: claude attach 7c5dcf5d
```

In JSON that is `command`, which is `null` for a session in another place.

For a session in your editor, `focus` runs the editor's [focus
command](#sessions-in-an-editor) and says that the editor was asked to show the
session. It fails if there is no such command, or if the command fails or takes
longer than 10 seconds.

`stop` ends the agent and removes the session from the list. In tmux it closes
the agent's pane, which ends a Codex session too, even while Codex's shared
server is running: rdm starts Codex so that the session is in the window and
not on that server. The price is that `codex agents` does not show it as a
running one.

In the background `stop` runs `claude stop`, which keeps the conversation, and
waits up to 10 seconds until Claude Code lists the session as ended. If the
session does not end, `stop` fails and the session stays in the list.

A session in your editor belongs to the editor, so `stop` refuses it: end it
there.

`stop` does not touch the directory, its branch or anything in it. That holds
for a worktree Claude Code made for itself too: rdm never runs `claude rm`,
which may delete one. It ends only sessions that `rdm agent launch` started: a
window or a background session you opened yourself is not found, whatever it is
called.

## Sessions in an editor

With `--place editor`, or `editor` as your default place, rdm runs a command of
yours, and that command makes your editor open the session. rdm starts no agent
itself and knows no editor: this section is all the two have to agree on.

### The commands

They are set in your `~/.config/rdm/config.toml`:

```toml
[agents]
editor_command = ["emacsclient", "--eval", "--", "(my-agent-open)"]
editor_focus_command = ["emacsclient", "--eval", "--", "(my-agent-focus)"]
```

`editor_command` opens a session and is needed for every launch in the editor.
`editor_focus_command` shows one that is open; without it `rdm agent focus`
fails for these sessions.

Each is a list of strings, a program and its first arguments. The program is a
name on your `PATH` or an absolute path; `~` is not expanded. No shell is
involved, so quotes, `$` and `|` mean nothing special. If you need a shell,
write a script and name that.

A plan repo cannot set these commands. A command runs a program, so it belongs
to a person and a machine, not to a repo that others share. If the `[agents]`
table of the plan repo's `rdm.toml` has one of the two keys, rdm refuses every
launch in the editor, even if your own file has a command, and says to move it.

### Opening a session

rdm adds exactly five arguments to `editor_command`, always in this order:

| | Argument | |
|---|---|---|
| 1 | directory | the full path the agent is to run in |
| 2 | agent | `claude`, `codex` or `pi` |
| 3 | name | the `--name`, or an empty argument if there was none |
| 4 | prompt | exactly as given; it may hold quotes and line breaks |
| 5 | session id | rdm's id for the session, needed to show it and to unregister it |

Any of them may begin with `-`. If the command reads options, make `--` the last
one you configure, as above. The editor must keep it that way: pass the prompt to
the agent as one argument, not through a shell, and after a `--`.

The command runs in the session's directory with the environment you run rdm in,
and without input. It should tell the editor to open the session and end, not
wait until the session is over. What it does decides the launch:

| The command | The launch |
|---|---|
| exits with 0 | the session is open and in the list |
| exits with anything else | nothing was opened: the launch fails with what the command printed, and nothing is in the list |
| still runs after 20 seconds | rdm ends the command; the [start is not certain](#when-a-start-is-not-certain) |

So a command must not fail once the session is open.

### Showing a session

rdm adds the session id to `editor_focus_command` and keeps the result with the
session when it launches it. Changing your configuration later does not change
the sessions you already have.

The command has 10 seconds. It should bring the session to the front and exit
with 0, or exit with something else if the editor has no such session.

### Registering a session the editor started

You may also start an agent from the editor's own menu, without rdm. The editor
can put that session on the list:

```bash
rdm agent register --dir ~/fbm-parser --agent claude --name "Parser" -- emacsclient --eval -- '(my-agent-focus)' 17
```

```text
Registered session 3f1c9a52-7f0e-4e0b-9a55-2a4c1f6d8b10.

Agent: claude
Place: editor
Directory: /home/me/fbm-parser
Name: Parser
```

The id is rdm's, and the editor needs it to unregister the session. With
`--format json`, given before the `--`, it is `id`. `--name` and `--label` are
optional. rdm starts nothing, so `--agent` may name an agent it does not know.

What follows `--` is the command that shows the session. `rdm agent focus` runs
it exactly as given: the id is **not** added, because the editor did not know it
yet, so the command has to name the session in the editor's own way, such as the
`17` above. Its program follows [the same rules](#the-commands) as the
configured ones. Without a command, `rdm agent focus` fails for this session.

Register only what the editor started by itself. A session that `rdm agent
launch` opened is on the list already.

### When a session ends

rdm cannot see that. The editor has to say so:

```bash
rdm agent unregister <id>
```

That only removes the session from rdm's list; it ends nothing. It takes
sessions in an editor only. If the editor crashes or forgets to call it, the
session stays in the list until you run the command yourself.

### Do not wait for rdm

A launch lets no other `launch`, `stop`, `register` or `unregister` in until
`editor_command` has ended. So the command must not run one of these and wait for
it.

Nor must the editor itself. It may be asked to open one session just as another
ends. If it then stands still until `rdm agent unregister` is done, each waits
for the other until the 20 seconds are over. Have the editor start `rdm agent`
commands and go on without waiting for them.

### An example for Emacs

This opens each session in a terminal buffer. It needs Emacs 30 or newer, with
its server running (`M-x server-start`), and `rdm` and the agent must be on the
`PATH` that Emacs has. The configuration is the one [above](#the-commands). Load
this file in Emacs:

```elisp
;;; my-agent.el --- Agent sessions of rdm in Emacs  -*- lexical-binding: t -*-

(require 'server)
(require 'term)

(defun my-agent-open ()
  "Open the session that `rdm agent launch' describes."
  (pcase-let ((`(,directory ,agent ,name ,prompt ,id) server-eval-args-left))
    ;; What is left here, Emacs evaluates as Lisp.
    (setq server-eval-args-left nil)
    (unless (executable-find agent)
      (error "%s is not installed" agent))
    (let* ((default-directory (file-name-as-directory directory))
           (options (unless (or (string-empty-p name) (equal agent "codex"))
                      (list "--name" name)))
           (buffer (apply #'make-term (format "agent %s" id) agent nil
                          (append options (list "--" prompt)))))
      (with-current-buffer buffer
        (term-mode)
        (term-char-mode))
      (add-function :after (process-sentinel (get-buffer-process buffer))
                    (lambda (process _event)
                      (unless (process-live-p process)
                        (my-agent-unregister id)))))))

(defun my-agent-unregister (id)
  "Take the session ID off rdm's list, without waiting for rdm."
  (let ((default-directory temporary-file-directory))
    (start-process "rdm" nil "rdm" "agent" "unregister" id)))

(defun my-agent-focus ()
  "Show the session that `rdm agent focus' names."
  (let ((buffer (get-buffer (format "*agent %s*" (car server-eval-args-left)))))
    (setq server-eval-args-left nil)
    (unless buffer
      (error "This Emacs has no such session"))
    (pop-to-buffer buffer)
    (select-frame-set-input-focus (selected-frame))))
```

`emacsclient --eval` puts the arguments that follow the expression in
`server-eval-args-left`. Taking them from there, rather than writing them into
the expression, keeps a prompt with quotes in it from being read as Lisp. An
older Emacs has no such variable.

An editor without anything like it can be reached through a script that you name
in `editor_command`. This one passes the values on in a file:

```sh
#!/bin/sh
# my-editor-open <directory> <agent> <name> <prompt> <id>
umask 077
request=$(mktemp) || exit 1
printf '%s\0' "$@" >"$request" || exit 1
exec my-editor --run open-agent-session "$request"
```

`my-editor` stands for your editor's own way to run one of its functions. That
function reads the five values, which a zero byte ends each, and deletes the
file.

## Which tmux

With the place `tmux`, `launch` uses the tmux server you are in, the one the
`TMUX` variable names. Outside tmux that place is refused; start tmux first, or
attach to a session.

rdm remembers which server each session is on, so `list`, `focus` and `stop`
also work from another tmux server or from outside tmux. `focus` from outside
selects the window, but you still have to attach to that tmux to see it.

## Which agent configuration

An agent in a tmux window has the environment of the tmux server, and only its
`PATH` is yours. A variable that you set in your shell alone does not reach it,
such as `CODEX_HOME`, `PI_CODING_AGENT_DIR` or `CLAUDE_CONFIG_DIR`. Set it for
tmux first, with `tmux set-environment`.

In the background the variables are yours. Claude Code keeps the sessions of
each configuration directory apart, and `CLAUDE_CONFIG_DIR` selects one. rdm
remembers its value for each background session. Under another value `claude`
would answer for other sessions, so `list` gives the state `unknown` and
`focus` and `stop` refuse; the message names the variable. Run the command
again with the value the session was launched with.

Set `CLAUDE_CONFIG_DIR` to a full path. rdm takes a relative value from the
directory you run rdm in, whatever `--dir` says, so the same value names another
configuration when you run rdm elsewhere. A `claude` command that rdm prints for
you to run, such as `claude attach`, needs that same directory then.

In your editor, the editor starts the agent, so the environment is what the
editor gives it.

## Where the state lives

What rdm knows of the sessions is kept on this machine, in no plan repo:
`$XDG_STATE_HOME/rdm/agents`, or `~/.local/state/rdm/agents` when that variable
is not set. There is one JSON file for each session, which only you can read,
and a file `lock` that lets one command at a time change them.

A session's file holds its id, agent, place, directory, name, label, the time
it was launched or registered, and what finds it again: the path of its tmux
server's socket, Claude Code's id for it and the `CLAUDE_CONFIG_DIR` it was
launched with, or the editor's focus command. It holds neither the prompt nor
the state, though others can see the prompt [while the session
runs](#launching). If you delete the file, rdm forgets the session; the agent
goes on running.

`rdm serve` refuses all of these operations: they act on the machine they run on,
so run the commands there.

## Limits

- **tmux 3.0 or newer** is needed for the place `tmux`.
- **Claude Code 2.1.281 or newer** is needed for the place `background` to
  refuse a [directory you have not
  trusted](#directories-the-agent-does-not-trust). An older one starts there
  without checking, and rdm does not look at the version.
- **Long prompts.** tmux takes a command of about 16 kB, and the prompt is part
  of it. In the background and in your editor the limit is the operating system's
  for a command. A longer prompt is refused. Write it to a file and tell the
  agent to read that file.
- **Refused prompts.** The three that follow are refused in your editor too: rdm
  cannot know how the editor passes a prompt on.
- **One-word prompts.** Claude Code takes a prompt that is a single lowercase
  word, such as `status`, for one of its subcommands, so rdm refuses it. Add a
  word.
- **Prompts for Pi that begin with `@`.** Pi takes one for the name of a file to
  include, so rdm refuses it. Put a word before it. A prompt that is exactly
  `--offline` reaches Pi, but also switches it to its offline mode.
- **Prompts for Codex that begin with `!`.** Codex would run the rest as a shell
  command at once, outside its sandbox and without asking, so rdm refuses such a
  prompt. Put a word before it. This was seen with Codex 0.155.1, and is in the
  source of 0.156.0, 0.157.0 and 0.180.0 too.
- **Codex versions.** What keeps a Codex session [in its
  window](#going-to-a-session-and-ending-it) is not documented by Codex. It was
  read in the source of 0.155.1, 0.156.0, 0.157.0 and 0.180.0. If another
  version puts the session on its shared server, `stop` closes the window and
  the agent may go on.
