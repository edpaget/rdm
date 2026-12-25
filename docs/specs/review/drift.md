# Drift

The document or code under a comment goes on changing. When a review is read, rdm says of each anchored comment whether its place is still there. It changes nothing in the review: the anchor stays as it was written, and the command succeeds whatever it finds.

| State | Meaning |
|---|---|
| `resolved` | The place is still there |
| `drifted` | It was there when the review was written, and is not any longer |
| `unresolved` | There is nothing to compare: the comment has no anchor, the file is gone, or the source was not read |

`rdm review show` prints the state after the status of the comment, and `show`, `list` and `requests` have it in JSON as `resolution.state`.

## Which revision it is compared with

- **A document** is compared with the text it has now, committed or not.
- **Code** is compared with the newest commit of the branch the review was started on, `change_branch` in the review file. Uncommitted edits do not count. Without that branch, or when the review was started on no branch, it is compared with `HEAD` of [the repository that is read](source-repository.md#where-rdm-looks).

## Documents

[Review comments](../plan-data/review-comments.md#anchors) says when a quote or a line range is `resolved`.

## Code

A quoted passage is `resolved` when both hold for the file as it is now:

- it has the passage at least as many times as at the `head` of the change;
- one of these is between the same two lines as the quoted one was.

So code that moves together with its neighbors is `resolved`, and so is a passage beside which something was added on the same line. An edit of the line before or after it makes it `drifted`. At the start or the end of the file, only the neighbor that exists is compared.

```console
$ cd code__worktrees/task-fix-login
$ id=$(rdm review start --on change/HEAD --no-edit --format json | jq -r .id)
$ rdm review comment $id --path src/login.rs --quote "self.failures >= 5" --body "Test this." --no-edit
Added comment 1 to review '<id>'
$ sed -i.bak '1s/^/\/\/ Counts failures.\n/' src/login.rs && git commit -q -m "Say what it does" src/login.rs
$ rdm review show $id --format json | jq -r '.comments[0].resolution.state'
resolved
$ sed -i.bak 's/>= 5/>= LIMIT/' src/login.rs && git commit -q -m "Name the limit" src/login.rs
$ rdm review show $id --format json | jq -r '.comments[0].resolution.state'
drifted
```

An anchor written by hand can name a path that is no file at the `head`. It is `unresolved`, and `unresolved_reason` in JSON says why.

## Reading without the source

A review of a change can be read where its source repository cannot, or does not have the reviewed commit. Its comments are then `unresolved`, and one note for the whole review says why: a `Note:` line, or `source_verification_skipped` in JSON. The links stay as they are.

```console
$ rdm project update demo --source-repo https://example.com/demo.git
…
$ cd ../.. && rdm review show $id
…
### Comment 1 — open (unresolved)
…
Source: rdm:src/src/login.rs@<sha>#L5
…
```

The web pages do the same. So `unresolved` alone does not mean that the code is gone.

[Commenting](code-anchors.md) does need the source.
