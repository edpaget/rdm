# A script without a binary runs `rdm`

| | |
|---|---|
| **Decided** | 2026-08-03 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

When a workflow script gets no `rdmBin`, it uses `rdm`, which the shell looks up in `PATH`. It does not look whether that exists. A value that is not text is refused.

## Why

- **It is right for nearly everyone.** Who installs rdm has it in `PATH`, and has no other path to give.
- **A check would hide the one case that matters.** Where an older rdm is installed beside the one that is meant, the check finds the older one and is content. A command that fails says more.
- **A wrong type is a mistake in the call.** Falling back to `rdm` would run another binary than the caller meant, and not say so.

The danger that remains is in rdm's own repository, where an installed rdm is older than the one being worked on. It is dealt with there, by the setting of `RDM_BIN`, and not in the scripts of everyone.

## Rejected

**Refusing to start without a binary.** This was the rule for a day. It made every user pay for a danger of one repository.

## What would reopen this

None was recorded.
