# Architecture

What rdm is made of, and how the parts work together. These pages describe what is there now. [Layering](../../standards/layering.md) and [Storage and locks](../../standards/storage.md) are the rules for changing it.

- [Components](components.md): the crates, what each one does and depends on, and the features that a build can leave out.
- [The kernel](kernel.md): documents, kinds, links and tags, without knowing what they are used for.
- [The shared layer](shared-layer.md): what the extensions have to agree on, and who uses it.
- [Storage](storage.md): how a change gets from an operation to the disk and into a commit.
- [Requests](requests.md): how a command or an HTTP request becomes an operation, and what the host does with it.
- [Built-in extensions](built-in-extensions.md): what each one owns, whom it calls, and what a program of your own cannot do.
