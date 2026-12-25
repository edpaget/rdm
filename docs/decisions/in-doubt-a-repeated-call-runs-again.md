# In doubt a repeated call runs again

| | |
|---|---|
| **Decided** | 2026-12-25 |

## Decision

In pi, a call of `Workflow` or `Agent` that is made again gets the result of the earlier one only if there is a sign that the agent behind pi did not take it: the agent reported that it had given up, or its turn failed. In every other case it runs. [When the agent behind pi gives up](../specs/lane/pi-agents.md#when-the-agent-behind-pi-gives-up) says which case gives what.

## Why

- **A second run is a legitimate request.** A second review of the same change must not be answered with the first. Running twice by mistake costs time, but a wrong answer from memory goes unnoticed.
- **pi itself does not know.** It is not told that the agent has given up, and it puts the result into its next request in any case.

## Rejected

- **Keeping every result for a while.** That answers a second review with the first.
- **Joining calls whose prompts are nearly the same.** One role could get the result of another.
- **Keeping a failure.** Its cause may have passed.
- **Keeping results in the plan repo, for a later session.** A new session looks at the commits and the stored reviews, and goes on from there.

## What would reopen this

A sign from pi itself that a result was not taken.
