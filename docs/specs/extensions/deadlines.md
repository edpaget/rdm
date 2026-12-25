# Deadlines

An extension that does not answer in time is stopped. Otherwise a command would hang, and a server would keep others waiting.

## The limits

| rdm waits for | Seconds |
|---|---|
| The manifest, when it reads it | 10 |
| An operation, `op/render` or `op/view` | 60 |
| An [event](events.md) | 10 |
| One [part of a page](pages.md#slots) | 3 |

They cannot be configured. `deadline_ms` in the request says how much is left when it is sent, in milliseconds. If the program had to be started for the request, that time is gone already.

## Whose time counts

An extension is judged by its own time. While rdm answers one of its requests, its clock stands still. An operation that it calls has 60 seconds of its own, and the clock of the caller stands still until it returns.

So `deadline_ms` is the least that the extension has. A program that counts from it gives up too early, never too late.

For work that takes longer, do a part of it in each call, or start a process of your own that goes on after the answer.

## Parts of a page

Filling a [slot](pages.md#slots) is different, because somebody waits for the page. Its three seconds never stand still: requests to rdm, called operations and the start of the program count too. An operation that is called there has only the rest of the time, and is refused with `host.call-not-served` when nothing is left.

All parts of one page together have six seconds. When less than half of a part's time is left, the remaining extensions are not asked.

## After a fault

A program is stopped when it has missed a deadline. It counts the same as one that crashed:

| While it worked on | What happens |
|---|---|
| An operation | It fails with [`host.deadline-exceeded`](errors.md#codes-of-the-host) or `host.extension-crashed`, and nothing is written |
| An event | See [When a subscriber fails](events.md#when-a-subscriber-fails) |
| `op/render`, `op/view` | [The output is printed without it](output.md#when-rendering-fails) |
| A part of a page | [The page is shown without it](pages.md#when-a-part-fails) |

For the rest of the command, or of the request to the server, the extension is not started again. A call to it is refused with `host.extension-unavailable`. The next command or request starts it afresh.
