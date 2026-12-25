# Starting agents

`rdm agent` starts Claude Code, Codex or pi on a prompt and finds the session again. This guide sets it up for tmux, for scripts and for an editor. What each command accepts is in [Agent sessions](../specs/agents/README.md).

## Before you start

- **The agent:** install the one you want to start, and log in to it.
- **tmux,** 3.0 or newer: only for sessions in tmux. Codex and pi need it, unless you use an editor.
- **A plan repo:** not needed.

## 1. Start one and go back to it

Inside tmux, this opens a new window for the agent. You stay where you are:

```bash
rdm agent launch --dir ../shop --prompt "Fix the failing test in login.rs" --name login
```

Outside tmux, Claude Code runs [in the background](../specs/agents/places.md#places) instead, without a window.

```bash
rdm agent list          # is it alive, and is it working or waiting for you?
rdm agent focus login   # go to its window, or print the command that attaches to it
rdm agent stop login    # end it; its directory stays as it is
```

[States](../specs/agents/list.md#states) says what the list shows, and [What each agent takes](../specs/agents/places.md#what-each-agent-takes) which options go with which agent.

To start another agent, or in another place, without giving `--agent` and `--place` each time, set your [defaults](../specs/agents/places.md#defaults).

## 2. Accept the trust question once

Claude Code and Codex ask whether you trust a directory that is new to them. In tmux, go to the window and answer. In the background Claude Code refuses instead. Run `claude` in the directory once, accept, and launch again. [Directories that are not trusted](../specs/agents/launching.md#directories-that-are-not-trusted) has the details.

## 3. From a script or a key

Give each piece of work a label. While its session runs, the same launch starts nothing and answers with that session, so the script need not look first:

```bash
rdm agent launch --dir ../shop --label task/fix-login --prompt "$(cat prompt.md)" --format json
```

- **`started`** in the output says whether a session was started, and `session.id` is its id.
- **Keep secrets out of the prompt.** [Others can read it](../specs/agents/prompts.md#who-can-read-it) while the session runs.
- **A very long prompt** is [refused](../specs/agents/prompts.md#how-long-it-can-be). Name the file in the prompt instead.

If a launch fails because the start [is not certain](../specs/agents/launching.md#when-a-start-is-not-certain), look whether the session runs before you clear it.

## 4. Choose how the editor is asked

An editor takes part through two commands in `~/.config/rdm/config.toml`: one opens a session, the other shows it. [Sessions in an editor](../specs/agents/editors.md) says what they are given and what they must do. The next two sections have an example each. Use a session in the editor with `--place editor`, or make it your default:

```toml
[agents]
default_place = "editor"
```

## 5. From Emacs

This opens each session in a terminal buffer. It needs Emacs 30 or newer with its server running (`M-x server-start`), and `rdm` and the agent on the `PATH` that Emacs has. Set the commands, in the `[agents]` table if your file has one already:

```toml
[agents]
editor_command = ["emacsclient", "--eval", "--", "(my-agent-open)"]
editor_focus_command = ["emacsclient", "--eval", "--", "(my-agent-focus)"]
```

Then load this file in Emacs:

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

`emacsclient --eval` puts the arguments that follow the expression in `server-eval-args-left`. The functions take them from there. Written into the expression, a prompt with quotes in it could be read as Lisp. An older Emacs has no such variable.

The session leaves rdm's list when the agent ends, because the buffer then runs `rdm agent unregister`. It does so [without waiting](../specs/agents/editors.md#what-the-editor-must-not-do).

## 6. From another editor

An editor that cannot take arguments in this way can be reached through a script that you name in `editor_command`. This one passes the values on in a file:

```sh
#!/bin/sh
# my-editor-open <directory> <agent> <name> <prompt> <id>
umask 077
request=$(mktemp) || exit 1
printf '%s\0' "$@" >"$request" || exit 1
exec my-editor --run open-agent-session "$request"
```

`my-editor` stands for your editor's own way to run one of its functions. That function has to:

1. Read the five [values](../specs/agents/editors.md#opening-a-session), each ended by a zero byte, and delete the file.
2. Start the agent in the directory, with the prompt as one argument after `--`, and not through a shell.
3. Run `rdm agent unregister <id>` when the agent ends, without waiting for it.

If the editor also starts agents from a menu of its own, it can [register](../specs/agents/editors.md#registering-a-session) them, so that `rdm agent list` shows them too.
