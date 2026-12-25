# Shared processes

`rdm serve` starts each extension once and keeps the process for all requests. An extension sees no difference in the messages, but should know what follows from it.

- It can keep something in memory between requests, such as a connection. It has to be able to lose it.
- Its answers have to depend on the request and the plan repo, not on the request before.
- The server reads which extensions are [trusted](trust.md) when it starts. A change needs a restart.

## One call at a time

A process works on one call at a time, with all that belongs to it. Other requests that need the same extension wait, first come first served. Requests that need other extensions, or none, do not.

So a slow operation makes everybody wait who uses that extension.

## Waiting

A request waits at most as long as [its own limit](deadlines.md#the-limits) allows, and a part of a page for half of its time. When its turn comes, an operation has its full time.

After that it is refused with [`host.extension-busy`](errors.md#codes-of-the-host), status 409. Nothing was sent to the extension, and trying again is fine. An event that gets no turn counts as [a subscriber that failed](events.md#when-a-subscriber-fails).

Two extensions that call each other could wait for each other for ever: one request is in the first and wants the second, another the other way round. rdm notices this and refuses one of them at once.

## A replaced program

After an update of the program, the running process goes on until the server ends it, or until it crashes. To use the new version at once, restart the server.

If a new process gives another [manifest](manifest.md) than the server knows, that one call fails. The next request uses the new manifest.

## After a fault

A process that crashed or was [stopped](deadlines.md#after-a-fault) is started again by the next request that needs it. Requests that were waiting are not lost.
