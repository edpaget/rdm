# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- **Hidden `rdm op list` / `rdm op call <name> --input '<json>'`: the operations rdm's compiled-in extensions register.** `rdm op list` prints each operation with its extension, whether it mutates, and its summary (`--format json`: the full specs, input and output schemas and adapter hints included, plus `refused`, any extension the host refused to register and why); `rdm op call` validates the input against the operation's schema, runs it as one changeset over the plan repo, and prints its JSON output. The built-in operations are the kernel's queries — `doc.list` (filter by kind, tags and field values), `doc.get` (now or `at` a revision), `edge.list`, `doc.tags` — and the task family's JSON commands — `task.list`, `task.show`, `task.history` and `task.create` — whose output equals the matching `rdm task … --format json`. `op` is hidden from `rdm --help` and is now a reserved command-group name; no existing command's behaviour or output changes. `rdm op call --context <namespace>.<name>=<value>` (repeatable) adds an entry to the call's context, the value read as JSON when it parses and as a string otherwise (a malformed entry or key exits 1 naming it); the context's actor is the review author. A `post-write` subscriber's failure is printed as `warning: …` on stderr; no built-in extension subscribes to anything, so the output is unchanged.
- **`rdm-host` library: the extension host.** The extension API (`Manifest` with `api` and `requires`, `OperationSpec` with JSON Schema input and output, a `mutates` flag and `AdapterHints`, the `Extension` and `Host` traits, `ExtensionError`), the operation registry (`ExtensionHost::builder(..).extension(..).build()`, registering in dependency order and reporting each `Refusal` with a `RefusalReason`), the dispatcher (`ExtensionHost::call`: one top-level operation is one changeset, committed once or discarded whole; re-entry into an extension on the call stack is refused; a nested call that fails after writing fails the whole call), a documented JSON Schema subset (`schema::Schema`), `HostStore` (a `Store` over a `Host`), and the built-in `kernel` extension. It depends on `rdm-kernel` only. See `docs/extension-host.md`. **Write-path events:** a `Manifest` declares `subscriptions` (`Subscription { event, kinds, detail }`) to `pre-write` (each document write, before it is staged), `validate` (once per successful mutating operation, over its whole changeset, before the flush), `post-write` (after the flush) and `post-commit` (after a commit lands, through the new `ExtensionHost::committed` with a `CommitInfo`), handled by the new `Extension::event`, which answers a `Verdict`; its default body fails, so an unimplemented subscription refuses. Every refusing subscriber runs, in dependency order then by name, and the caller gets every failure in `Error::Refused`; a subscriber that refuses, errors, panics (`Crashed`, after which the extension is unavailable for the host's life and its operations fail with `ExtensionUnavailable`), answers after the deadline (`DeadlineExceeded`; `DEFAULT_EVENT_DEADLINE`, 10 s, or `ExtensionHostBuilder::event_deadline`) or is unavailable counts as a refusal. `pre-write` is not delivered to an extension on the call stack, and a refusal is sticky (`Error::WriteRefused`). Subscribers read and never write (`Error::WriteInEvent`). `post-*` failures are reported and undo nothing. Payload types: `Event`, `Change`, `Delta`, `ChangeAction`, `EventDetail`, `EventName`, `Reason`, `SubscriberFailure`, `EventFailure`. **The call context:** `CallContext` (an actor and `<namespace>.<name>` entries; `ContextError`) travels in `Ports::context` to every operation (`Host::context`) and subscriber (`Event::context`). `ExtensionHost::call` now returns a `CallOutcome` (`output`, plus the `post-write` failures in `reports`); `ExtensionHost::subscriptions` lists the subscriptions, and a subscription to an unregistered kind refuses the extension (`RefusalReason::UnknownKind`). **`post-commit` is delivered by the host operation `repo.commit`** once a commit lands, wherever it is called (`rdm commit`, `rdm op call`, rdm-server's `/ops`), and `rdm commit` prints any failure as a warning on stderr; no built-in subscribes, so its output is unchanged.
- **`rdm-ext-tasks` library and `rdm-cli`'s `ext-tasks` feature.** The built-in `tasks` extension wraps the existing `rdm_core` task functions as `task.list`, `task.show`, `task.history` and `task.create`; `rdm` compiles it in behind the `ext-tasks` cargo feature, on by default (`--no-default-features --features git` builds without it). It also offers `task.merge` (`rdm task merge`: `{survivor, closed}`, the survivor and how many tasks it folded) and `roadmap.promote` (`rdm promote`, now the roadmaps extension's: the new roadmap, or with `into` the phase and the closed task).
- **`rdm-extkit` library: the glue rdm's built-in extensions share.** Decoding an operation's input into a typed struct, parsing its string values, serialising its output, mapping an `rdm_core` error to an `ExtensionError` with one class table (`not-found`, `conflict`, `refused`, `invalid-input`, `internal`), adapter hints and JSON Schema fragments, all namespaced by the extension (`Kit::new("tasks")`). It is not itself an extension; extension crates may share it and still never depend on each other. `rdm-ext-tasks` now uses it, with no change to its operations' output.
- **`rdm-ext-projects` library and `rdm-cli`'s `ext-projects` feature.** The built-in `projects` extension offers the project-level commands as host operations: `project.create`, `project.show`, `project.update`, `project.list`, `config.get` (`{key, value, source}`, or `null` when unset), `config.list` (`[{key, value?, source?, error?}]`), `config.set` (repo-wide, `project`-scoped, or `global`: a local operation writing the global config file, which lies outside the plan repo), `model.resolve`, `model.show`, `verify.resolve` and `describe.show`. Each returns what the matching command prints with `--format json`, and reads `rdm.toml` through the host's store, the global config through the CLI's own reader and the `RDM_*` overrides from the environment. `rdm` compiles it in behind the `ext-projects` cargo feature, on by default, and generates `rdm describe` from `describe.show` (see the generated-commands entry). For `rdm-core` library consumers, the logic those commands composed in the CLI is now public core API they share: `config::{validate_key, resolve_key, resolve_keys, check_settable, set_key, resolve_verify, resolve_unscoped, repo_value, global_value, env_key, is_scopable, is_global_only, RETIRED_KEYS}`, `model_policy::{select_policy, show_view, resolve_view}`, `root::{read_global_config, GlobalConfigFile}`, the JSON types `json::{ConfigValueJson, ConfigEntryJson, VerifyResolveJson, ResolvedModelJson, ModelPolicyJson, ModelProfilesJson, ModelStepJson}` with their constructors, and the `Error` variants `UnknownConfigKey`, `RetiredConfigKey`, `ConfigKeyGlobalOnly`, `InvalidConfigBool`, `EmptyVerifyCommand`, `InvalidQuickFilters` and `MinRdmVersionTooNew`.
- **`rdm-ext-search` library and `rdm-cli`'s `ext-search` feature.** The built-in `search` extension offers `search.query` (`rdm search`), `backlog.report` (`rdm backlog report`) and `tag.list` (`rdm tag list`) as operations wrapping the same `rdm_core` calls, each returning exactly what the command prints with `--format json`; `rdm` compiles it in by default, and generates `rdm search`, `rdm tag list` and `rdm backlog report` from these operations (see the generated-commands entry).
- **`rdm-ext-models` library and `rdm-cli`'s `ext-models` feature.** The built-in `models` extension owns model policy and offers it as operations: `model.resolve` (`rdm model resolve`) and `model.show` (`rdm model show`), which move here from the `projects` extension (`model show` now also names the active preset's source), and two new operations other extensions call through the host: `model.step`, which checks a dispatch step name and returns its canonical form (`{"step": …}`), refusing an unknown one as invalid input with the step list, and `model.agents`, every model-specific agent the `[models]` policy dispatches through on the Claude host under no preset and under every available preset (`{"agents": [{"name", "model", "effort"}]}`, sorted by name). `run.round` now checks its step through `model.step`, and `rdm agent-config claude --skills`/`--agents` render the agents `model.agents` returns, so neither extension links model policy; their output is unchanged. `rdm` compiles the extension in by default; `ext-runs` and `ext-agent-config` imply `ext-models`. `rdm op list` and the agent guide's `rdm op call` line now list `model.agents` and `model.step`.
- **`rdm-ext-plans` library and `rdm-cli`'s `ext-plans` feature.** The built-in `plans` extension offers `plan.create`, `plan.show`, `plan.list`, `plan.update` and `plan.delete` as operations wrapping the same `rdm_core` calls as `rdm plan …`: `plan.create`, `plan.show` and `plan.list` return what the command prints with `--format json`, `plan.update` the updated plan and `plan.delete` `{deleted}`; `plan.delete` requires `force`, as the command requires `--force`. `rdm` compiles it in by default. No command's behaviour or output changes. For `rdm-core` library consumers, `plan show`'s composition is now shared core API: `ops::plan::{plan_view, reviews_on_plan}` and `json::plan_detail_to_json`.
- **`rdm-ext-runs` library and `rdm-cli`'s `ext-runs` feature.** The built-in `runs` extension offers the run-record and spend commands as operations: `run.record`, `run.unit-start`, `run.unit-end`, `run.round`, `run.close`, `run.list`, `run.show`, `cost.session` (`rdm cost`, by `session` or `workflow_run`) and `cost.report`, each returning what the command prints with `--format json`. The commands' `CLAUDE_CODE_SESSION_ID` fallbacks are adapter hints; transcripts are read from `CLAUDE_CONFIG_DIR` (else `HOME`) as the commands read them. `rdm` compiles it in by default, and generates `rdm run …` and `rdm cost …` from these operations (see the generated-commands entry). For `rdm-core` library consumers, `rdm cost report`'s JSON document is now `json::CostReportJson` (`json::cost_report_to_json`).
- **`rdm-ext-links` library and `rdm-cli`'s `ext-links` feature.** The built-in `links` extension offers `link.check`, `link.list`, `link.resolve`, `link.backlinks` (`rdm backlinks`) and `migrate.links` as operations wrapping the same `rdm_core` calls, each returning what the command prints with `--format json`; `link.check` returns its report whatever it finds, with `broken` saying whether anything is (the command's nonzero exit on a broken link stays the adapter's), and a source-repository backlinks target reads the source the caller attached. `rdm` compiles it in by default, and generates `rdm link …`, `rdm backlinks` and `rdm migrate links` from these operations (see the generated-commands entry). For `rdm-host` library consumers, `HostStore::host_ref` lends the host shared; for `rdm-core` consumers, `ops::links::{verify_links_in_environment, item_path_for}` are the link-check source decision and item-path lookup the CLI used to hold.
- **`rdm-ext-roadmaps` library and `rdm-cli`'s `ext-roadmaps` feature.** The built-in `roadmaps` extension offers the roadmap and phase commands as operations: `roadmap.create`, `roadmap.show`, `roadmap.update`, `roadmap.list`, `roadmap.overview` (`rdm list`), `roadmap.depend`, `roadmap.undepend`, `roadmap.deps` (each roadmap with dependencies and the roadmaps it depends on), `roadmap.delete` (requires `force`), `roadmap.split`, `roadmap.archive`, `roadmap.unarchive`, `phase.create`, `phase.list`, `phase.show`, `phase.history`, `phase.remove`, `phase.next` (`rdm next`) and `tree.show` (`rdm tree`). Each returns what the command prints with `--format json`; where the command prints only a line of text, the operation returns the roadmap it wrote or names what it deleted, archived, restored or removed. `rdm` compiles it in by default, and generates every `rdm roadmap` and `rdm phase` command, `rdm list`, `rdm next`, `rdm tree` and `rdm promote` from these operations (see the generated-commands entry). For `rdm-core` library consumers, the compositions those commands held are now core API: `ops::roadmap::{roadmaps_with_phases, RoadmapQuery, ListWithPhasesError, roadmap_view}` and `ops::phase::{phase_view, phase_detail_json, neighbours, resolve_phase_stem_or_archived}`.
- **`rdm-ext-reviews` library and `rdm-cli`'s `ext-reviews` feature.** The built-in `reviews` extension offers `review.blocked`, `review.list`, `review.requests`, `review.show`, `review.start`, `review.comment`, `review.submit`, `review.update` and `review.delete` as operations wrapping the same `rdm_core` calls as `rdm review …`. Each returns what the command prints with `--format json`; `review.submit` returns the submitted review, `review.comment` the comment it added and `review.delete` `{deleted}`. The author is the `author` input, else the call's actor (`review.list`'s `mine` too). `review.update`'s `applied_commit` resolves as the command's `--applied-commit` does — in the plan repo through the store and in the workspace's source repository, refused with the command's own text naming each place looked. `review.start` starts and follows `change/` reviews (`base`, `follows`, and `implements`, inferred from the invoking worktree when omitted) and `review.comment` anchors a `change/` review's comments in source (`quote`, `path`), through the workspace's source repository. `review.source`, `review.pending` and `review.restamp` read the invoking checkout as the commands do: the source identity a review binds, the needs-review items in scope (by branch, else by reachability of the stamped SHA), and their restamping to the checkout's `HEAD`. `rdm` compiles it in by default. No command's behaviour or output changes. For `rdm-core` library consumers, `ops::reviews::{read_review, review_view, nonblank, blank_summary_refused, resolve_applied_commit, AppliedCommitCandidate, is_commit_shaped, change_target}`, `ops::review::{filter_in_scope, pending_item_json, restamps, restamp, restamps_json, Restamp}`, `PendingReviewKind::as_str`, and `rdm-extkit`'s `replay` (a source's answers recorded and replayed) and `json::review_reading_to_json` are the per-review read and the blank-text rules the CLI held.
- **`task.update` and `phase.update` operations.** The `tasks` and `roadmaps` extensions offer `rdm task update` and `rdm phase update` as operations staging exactly what the commands stage: the `review_sha`/`review_branch` stamp from the invoking checkout, the explicit source binding (`source`, `base`, `expected_head`, `expected_branch`, `no_code`), `start_commit` validated against the item's registered worktree, the conditional estimate (`expected_estimate_snapshot`), and the `reviewed` gate over the checkout's worktrees, all read through the workspace ports. The operator override is the call context's `gate.override` entry (with the call's actor), not an input. Each returns `{task|phase}` and reports the needs-review warning the command prints on stderr as a host warning. No command's behaviour or output changes. For `rdm-core` library consumers, the composition both commands held is `ops::status_write::{prepare_status_write, StatusWriteRequest, StatusWriteEnv, SourceBinding, PreparedStatusWrite, StatusWriteError, validate_start_commit, bind_source, ObservedProbe, DynWorktreeRepo}` and `ReviewedGate::for_update`; `rdm-extkit` gains `status`, the environment over a host's workspace ports.
- **`rdm-host` library: workspace ports.** An adapter attaches the repositories an operation may read beyond the plan repo as a `Workspace` of two roles (`RepoRole::Source`, the project's source repository; `RepoRole::Checkout`, the checkout the adapter runs in), each with a `changes` facet (a `ChangeSource`) and a `worktrees` facet (a `WorktreeRepo`), plus recorded facts: where each repository is or why it was not found (`RepoLocation`), why one was refused as distinct from the plan repo, which plan item the checkout is a worktree for, and where the plan repo is. `Host` reads them by role (`repo_rev_parse`, `repo_read`, `repo_diff`, `repo_merge_base`, `repo_current_branch`, `worktree_list`, `worktree_status`, `worktree_branch`, `worktree_head`, `worktree_resolve_commit`, `worktree_is_ancestor`, `worktree_merge_base`, `worktree_changed_paths`, `worktree_diff`, `worktree_common_dir`, `worktree_canonical_path`, `repo_attached`, `repo_location`, `repo_distinct_error`, `repo_item`, `plan_location`), an absent facet failing with `Error::NoRepository { role, facet }`; `HostChangeSource` and `HostWorktreeRepo` are the kernel traits over them, so `rdm_core`'s worktree probe runs inside an operation. `rdm op call` attaches the workspace the commands discover; `link.check` now verifies code links from inside the project's source checkout and a `change/` review read reports why no source was found, as the commands do. `Host::resolve_revision` and `HostStore` resolve a revision in the plan repo.
- **`rdm-kernel` library:** `VersionedStore::resolve_revision` resolves a revision to its full id in the store's history (`None` when it names none; `HistoryUnavailable` by default). `MemoryStore` resolves its `mem-N` tokens and `HEAD`; `rdm-store-git`'s `GitStore` resolves through git.
- **`rdm-kernel` library:** `frontmatter::Entry::key` and `Entry::text` are public, so a consumer can read a `Doc`'s entries (`Doc::entries`) one by one.
- **`rdm-kernel` library: document queries with field and tag predicates.** `rdm_kernel::query` (re-exported as `rdm_core::query`) lists the documents of chosen kinds in one project, kept by tags (AND) and by field predicates (`DocQuery`, `FieldPredicate`, `query::list` returning `ListedDoc`s, each with its parsed `Doc`). `query::scalar(&doc, key)` reads one top-level value when it is a single YAML scalar, in string form with quoting removed; `Doc` itself still parses no value. `tags::list` now runs on the same walk, with unchanged output. No command's behaviour or output changes.
- **`rdm review comment --near-line <n>` anchors a repeated quote at the occurrence nearest a line.** When `--quote` occurs more than once, `--near-line` picks the occurrence whose first line is nearest `n` (the earlier one on a tie): a line of the document as numbered by `show --numbered` at the review's `created_commit`, or on a `change/` review a line of `--path` at the reviewed head, where the touched-hunk rule then applies to the picked occurrence. A quote that occurs once anchors as without it. It is mutually exclusive with `--occurrence` (passing both is a usage error), and the ambiguous-quote error now suggests either. The review engine's persist ladder passes the finding's line from its `location` (`<path>:<line>`) on a path-anchored change comment, so a quote repeated in a file anchors at the finding's line instead of being stored whole-document as `ambiguous`. **Release note: the review engine now requires an `rdm` binary that accepts `--near-line`.** Library: `anchor::QuoteSelector` is new; `anchor::derive_text_quote`, `change::derive_file_quote` and `change::derive_change_anchor` take `Option<QuoteSelector>` in place of `Option<usize>`, and `ops::reviews::AnchorRequest::occurrence` is replaced by `selector`.
- **`rdm-host` library: call deadlines and typed transport faults.** Every operation call now has a deadline, `DEFAULT_CALL_DEADLINE` (60 s) or what `ExtensionHostBuilder::call_deadline` sets (`ExtensionHost::call_deadline` reads it), and every request an extension handles exposes its own through the new provided method `Host::deadline()`; a nested call gets a fresh one, and its caller's clock stops while it runs, so the caller's deadline moves back by the time the nested call took. A built-in's call deadline is advisory (it runs on the caller's thread and is not judged by it); its event deadline is applied as before, leaving out the time its nested calls took. The new provided method `Extension::take_fault()` lets a transport report a `Fault` (`DeadlineExceeded { deadline_ms, elapsed_ms }` or `Crashed { message }`) after a call or event: the call then fails with the new `Error::DeadlineExceeded` (`host.deadline-exceeded`) or `Error::ExtensionCrashed` (`host.extension-crashed`), an event with `SubscriberFailure::DeadlineExceeded` or `Crashed`, every write is discarded, and the extension is unavailable for the rest of the host's life. `ExtensionUnavailable`'s message now reads "crashed or was stopped earlier". See `docs/extension-host.md` § "Deadlines and transport faults".
- **`rdm-kernel` library:** `Kind::spec` returns the `KindSpec` a kind was registered from and `KindRegistry::reservations` lists the reserved names with their notes, so a registry can be sent as data; `EdgeFilter` is `Serialize + Deserialize` (every dimension defaulting to empty), as `DocQuery` already is.
- **`rdm-host` library: the executable protocol's messages and wire forms.** `rdm_host::protocol` holds the I/O-free half of the executable extension transport: newline-delimited JSON-RPC 2.0 messages (`Message`, `RpcError`, `encode_line`/`decode_line`, the JSON-RPC error codes plus `-32000` host error and `-32001` extension error in `protocol::code`), the method names (`protocol::method`: `initialize`, `op/call`, `event`, and one `host/*` method per `Host` method), each method's typed params and result (`protocol::methods`), and the wire forms of the kernel types the `Host` speaks (`protocol::wire`: documents as source text, references as `<kind>/<id>`, edges, tag counts, source entries with base64 blobs, worktrees, directory entries, revisions in RFC 3339, the kind registry), with `WireError`/`WireKernelError`, every host and kernel error as data, converting both ways. The protocol version is the host API version, `API_VERSION`.
- **`rdm-host` library: the child side of an executable extension.** `rdm_host::protocol::serve(extension)` runs any `Extension` as an executable extension over stdin and stdout, and `protocol::serve_on(extension, reader, writer)` over any reader and writer: it answers `initialize`, `op/call` and `event`, and hands the extension a `Host` that forwards every method as a `host/*` request over the same pipe (`context()` and `deadline()` come from the request, and `kinds()` is fetched once). An extension's failure crosses as its `ExtensionError`, and a host error reaches the extension as the same `rdm_host::Error` variant, so an extension written once runs as a built-in or as an executable. stdout belongs to the protocol: write diagnostics to stderr.
- **`rdm-host` library: executable extensions.** `ExecutableExtension::new(path)` registers an executable as an extension (`ExtensionHost::builder(kinds).extension(Box::new(ExecutableExtension::new(path).with_cache(cache)))`): the host runs it as a child process (no arguments, inherited environment and working directory, stderr passed through) and speaks the executable protocol to it over its stdin and stdout, answering its `host/*` requests inline while it handles an `op/call` or `event`. The child starts lazily — on the first operation or event delivered to it, or at registration when the new `ManifestCache` (one file per executable under a directory the adapter chooses, keyed by the executable's canonical path, size and modification time) has no entry — and lives for the host's life, so with a cached manifest a command that involves none of its operations or events never starts it. Every request carries its deadline, and the child is judged on its own time: its deadline moves back by the time the host spends answering each of its `host/*` requests, and `DeadlineExceeded`'s `elapsed_ms` leaves that time out. A child that misses it is killed and reaped and the call fails with `Error::DeadlineExceeded` (an event with `SubscriberFailure::DeadlineExceeded`); one that exits, closes its output or breaks the protocol fails `ExtensionCrashed`; either way it stays unavailable for the host's life. Reading the manifest at registration is bounded by `ExecutableExtension::startup_deadline` (default 10 s), and a missing executable, a failed spawn or a failed `initialize` refuses only that extension (`ManifestFailed`, with `host.executable-not-found`, `host.extension-start-failed` or `host.initialize-failed`). A manifest that changed behind an unchanged cache stamp fails the lazy start and drops the entry. Dropping the host closes each child's stdin and kills it after a one-second grace. `rdm` registers an executable extension only once the user trusts it by path (`rdm ext trust`).
- **`docs/extension-protocol.md`: the executable extension protocol.** The versioned contract a third-party executable extension implements — protocol version `0.1.0` (the host API version, matched by the manifest's `api` and sent with `initialize`), the process model, NDJSON framing, nesting rules, deadlines, error codes, every message with a JSON Schema for its params and result (`initialize`, `op/call`, `event`, and every `host/*` method), the wire forms of the kernel types, the manifest cache and its invalidation, the reserved `ui/*` names, and a worked transcript. `docs/extension-host.md` gains an "Executable extensions" section.
- **`rdm-core` library: trusted executables and required extensions in config.** `GlobalConfig` gains `extensions: Option<GlobalExtensionsConfig>`, the global config's `[extensions.trusted.<name>] path = "<absolute path>"` tables (`TrustedExtension`), with `trusted_extensions()`, `trust(name, path)` (returning the path it replaces) and `untrust(name)`; a trust entry whose name is not lowercase kebab-case or whose path is not absolute fails validation, so a relative path is never looked up on `PATH`. `Config` gains `extensions: Option<RepoExtensionsConfig>`, a repo's `[extensions.required] <name> = "<version range>"`, carried through `with_global_defaults` and config round trips unchanged. `config::required_extensions(rdm_toml)` and `root::required_extensions(plan_root)` read the requirements from the raw TOML, refusing any other key under `[extensions]` with the new `Error::RepoExtensionKeyNotAllowed` and a value that is not a version range string with `InvalidConfigValue`; `root::extension_cache_dir()` is `$XDG_CACHE_HOME/rdm/extensions`, else `~/.cache/rdm/extensions`. `Error::ExtensionNotTrusted` is new too; rdm-server maps it to 404 and `RepoExtensionKeyNotAllowed` to 500, and `rdm-extkit` classes them `not-found` and `invalid-input`.
- **`rdm-host` library: a named extension, and required extensions checked against the registry.** `ExtensionHostBuilder::named_extension(name, extension)` adds an extension under the name its configuration gives it and holds it to that name: when an extension of the name was given before it, it is refused as `DuplicateExtension` without its manifest being read (an executable is not started, and the earlier one, a built-in say, stays registered); when its manifest cannot be read it is refused under its name rather than as `#<n>`; and when its manifest gives another name it is refused with the new `RefusalReason::NameMismatch { expected, found }`. Refused either of those two ways, the name counts as refused, so an extension requiring it gets `RequirementRefused`. `ExtensionHost::unmet_requirements(&BTreeMap<String, VersionReq>)` returns each required extension the host does not satisfy as an `UnmetRequirement { name, range, reason }`, the reason an `Unmet`: `Absent`, `Refused(RefusalReason)` or `OutOfRange { found }`; a built-in and an executable satisfy a requirement alike.
- **`rdm ext list|trust|untrust|doctor`: executable extensions, trusted by path.** `rdm ext trust <name> --path <executable>` records the executable's absolute path, as given (symlinks are not resolved), as `[extensions.trusted.<name>]` in the global config, and reminds you that it runs with your authority (warning when the name is a built-in's, which wins); a relative `--path` is made absolute against the working directory and refused unless a file is there, and nothing is started. `rdm ext untrust <name>` removes the entry; both read the global config strictly and refuse to rewrite a malformed one. `rdm ext list` lists the trusted extensions and the plan repo's required ones, starting nothing. `rdm ext doctor` starts every trusted extension with no manifest cache and reports each one's manifest (version, api range, operations) or why it was refused, then each required extension's state, and exits 1 if anything failed (`--format json` for all four). Trusted executables now join the extension host after the built-ins, each under the name it is trusted as, so `rdm op list` and `rdm op call` reach their operations and `rdm commit` delivers `post-commit` to them; an executable on `PATH` is never picked up, a trusted one named like a built-in is refused without being started, and replacing the file at a trusted path needs no re-trust. Their manifests are cached in `$XDG_CACHE_HOME/rdm/extensions`, else `~/.cache/rdm/extensions`. `docs/extension-host.md` gains a "Trust" section.
- **A plan repo's required extensions refuse every command but `rdm ext` while unmet.** A repo's `rdm.toml` may declare `[extensions.required] <name> = "<version range>"`. A requirement is met when an extension of that name is registered at a version in the range: a built-in this build compiled in, or an executable trusted on this machine. While one is unmet — not trusted, trusted but missing at its path, failing to start or naming itself otherwise, or out of range — every command on the repo, reads included, refuses with an error listing each unmet extension, its range and why, then the `rdm ext trust <name> --path <executable>` command for each a trusted executable could meet. A built-in out of range is named as the cause, even when an executable is trusted under its name, with no trust command: a built-in wins. `rdm ext …`, `--help`, `--version` and bare `rdm cost` are exempt, and `rdm ext doctor` reports each requirement's state. Any other key under `[extensions]`, or a requirement that is not a version range string, refuses every command but `rdm ext` the same way, so a repo can never name the path or command that runs an extension. A repo that declares no requirement is unaffected and builds no extension host. Older rdm binaries ignore the table: set `min_rdm_version` alongside it (see `docs/file-formats.md`).
- **`rdm-host` library: an operation may render its own output, over both transports (API and protocol `0.1.1`).** `OperationSpec::renders` lists the `RenderFormat`s (`human`, `table`, `markdown`) an extension renders an operation's output in itself (serde default empty, left out of the JSON when empty, so `rdm op list --format json` is unchanged for every built-in). `ExtensionHost::render(op, format, &output)` asks the extension through the new provided method `Extension::render(&RenderRequest { op, format, output, deadline })` only for a declared format, returning `Ok(None)` without asking for any other; it hands the extension no `Host`, so rendering reads and writes nothing. The default `Extension::render` fails with `host.render-not-handled`. A render's deadline is the call deadline; an extension's own failure is `Error::Extension`, and a transport fault fails it with `Error::DeadlineExceeded` or `Error::ExtensionCrashed` and makes the extension unavailable, as a faulted call does. The executable protocol carries it as the new host-to-extension method `op/render` (`protocol::method::OP_RENDER`, `protocol::methods::{OpRenderParams, OpRenderResult}`), answered by `protocol::serve_on` through `Extension::render`; like `initialize` it takes no `host/*` request. `API_VERSION` is now `0.1.1`: the change is additive, so every existing `api: "^0.1"` still matches, and an extension that declares `renders` should require `^0.1.1` so an older host refuses it rather than never asking it to render. See `docs/extension-protocol.md` § "`op/render`".
- **`rdm-host` library: an operation as a command, and generic output rendering (`rdm_host::adapter`).** `CommandShape::new(&spec, reserved_flags)` turns an operation into an adapter-neutral command — `<group> <verb>` and its `Param`s (`property`, `flag`, `source`: `ParamSource::{Flag, Positional(n), Body}`, `kind`: `ParamKind::{Switch, Text, Integer, Number, Boolean, Json, JsonOrText, List}`, `required`, `possible_values`, `env`, `help`) — from its input schema and adapter hints: every property is a parameter (and every `required` name the schema does not declare, untyped); hinted positionals in order, the hinted body read from `--body`, every other property a flag `--<property>` with `_` read as `-`; enums give possible values, an array of a scalar is a list, a required body is left to the host's validation so an adapter may read it from elsewhere. An operation that cannot be shaped fails with a `ShapeError` saying what to rename or reorder (`InputNotObject`, `UnflaggableProperty`, `FlagClash`, `ReservedFlag`, `OptionalBeforeRequired`, `ListPositionalNotLast`, `BodyIsPositional`). `CommandShape::input` converts each argument's `Raw` text to the operation's input, each failure an `InputError` naming the argument (`--count: `abc` is not an integer`), and `CommandShape::param_for(pointer)` maps a schema violation back to its argument. `Generic::from_output(output_schema, &output)` renders an output an extension does not render itself — an array of objects as a table (columns from the schema's item properties and the rows' keys), an object as a record, an array of scalars as a list — as `human()`, `markdown()` or `columns_and_rows()`. `ExtensionHost::check_input(op, &input)` refuses invalid input exactly as `call` would, before anything runs.
- **A trusted executable extension's operations run as `rdm <group> <verb>`.** Each operation `<group>.<verb>` of a trusted executable extension is now a command, listed in `rdm --help` under its group ("Operations of extension `acme`"), its arguments shaped from its input schema and adapter hints: properties are flags (`due_date` is `--due-date`), hinted positionals are positionals, an `env` hint supplies an absent argument (shown as `[env: VAR=]`), the hinted body is `--body` (a required one falls back to piped stdin, as the create commands do), enums are possible values, and an array of a scalar is a repeatable, comma-separated list. Invalid input is refused naming the argument — clap's errors exit 2; a value that does not convert or that the operation's schema refuses exits 1 with `invalid input for `rdm <group> <verb>` — nothing ran:` — before the plan repo is opened or the extension started. `--format json` prints the operation's output, as `rdm op call` does; `human`, `table` and `markdown` use the extension's own rendering when its spec declares one, and otherwise a generic one (a table for an array of objects, `key: value` lines for an object), falling back to the generic rendering with a warning when the extension fails to render. A generated command is a repo command: refused by a repo too new for this rdm, by unmet required extensions, and without an `rdm.toml`. Built-in operations are not generated, and a group named like an rdm command (or `help`, `ext`, `op`) is not generated, so no derived command, its help or its output changes; derived commands never build the extension host at all, and `rdm --help` and a generated command start an executable only when its manifest is not cached. See `docs/extension-host.md` § "The generated CLI".
- **`rdm ext doctor` reports each trusted operation's command, or why it has none.** For each trusted extension that registers, `rdm ext doctor` lists each of its operations that is not a generated command on its own line — `<op> is not a command: <why> — call it with rdm op call <op> --input '…'` (its group is an rdm command or a reserved name, its verb is `help`, or its spec cannot be shaped as a command, saying what to rename or reorder) — and `--format json` gains `"commands": [{"op", "command"}]` and `"skipped": [{"op", "message"}]` on each such extension. A skipped operation is not a problem: the exit status is unchanged.
- **`rdm-core` library: the helpers an id-keyed kind outside core needs.** `rdm_core::ops::id` is public, with `generate_timestamp_id`, `MAX_ID_ATTEMPTS` and `next_available_id`, now generic over the caller's exhaustion error. `paths::{project_md_path, is_single_component}`, `io::parse_stored` and `display::{meta_bullet, header_cells}` are public too, so an extension's paths, loader and renderers match core's.
- **Search reads the kind registry's `searchable` role.** `rdm_ext_search::search::search` searches every kind its registry marks searchable (`Roles::searchable`), in registration order: roadmaps, phases, tasks and reviews as before, and any other searchable kind registered next to them by its title role's value (else its `<kind>/<id>` label), its body and its tags, with its status role's value as the hit's `status`. Such a kind is skipped under `--type` and `--status`, whose vocabulary names only the four plan kinds, and a document of it that cannot be read fails the search. The `search.query` operation searches over the registry its host was built with. No built-in kind changes: field contributions and kinds declared by an extension's manifest are not part of this.
- **`rdm-core` library: the snippet and table helpers a search renderer outside core needs.** `display::truncate_snippet` (trim, then cut at a char boundary with `...`) and `display::first_col_right` (the right-aligned `#` column of a Markdown table) are public, so an extension's search snippets and ranked tables match core's. `model::ParseError::new` is public too, so a parser outside core words its refusals like core's.
- **`rdm-host` library: operation results carry warnings (API and protocol `0.1.2`).** An operation records a problem it worked around with the new required method `Host::warn(Warning)` — `Warning { code, message }`, a namespaced code and an actionable message, built with `Warning::new` or, in a built-in extension, `rdm_extkit::Kit::warning(code, message)` (`<ns>.<code>`). A successful top-level `ExtensionHost::call` returns them in the new `CallOutcome::warnings`, nested calls' included, each once, in the order the host received them; a failed operation's warnings (and those of the operations it called) are dropped even when its caller handles the failure, a failed call returns none, and a warning recorded while an event is delivered is not recorded. Over the executable protocol a child's own warnings travel as an optional `warnings` member of its `op/call` response (`Message::Response::warnings`), sent only beside a `result` and only when there are any, so a response without them is byte-identical to `0.1.1`; a malformed one is a protocol violation (`ExtensionCrashed`). `API_VERSION` is now `0.1.2`: the change is additive, and an extension that must have its warnings shown should require `^0.1.2`. The CLI prints an operation's warnings on stderr as `warning: <message>` lines before its output (`rdm op call`, generated commands, `rdm agent-config`); under `--format json` they are not printed on stderr, and the document becomes `{"output": <output>, "warnings": [{"code", "message"}, …]}` — only when there are any, so every existing JSON output is unchanged. See `docs/extension-protocol.md` § "`op/call`" and `docs/extension-host.md`.
- **An unknown key in a `[models]` table is reported as a warning.** A key the `[models]` schema does not know (a typo such as `smal = "haiku"`, or `modle` under `[models.profiles.claude.small]`), in the repo `rdm.toml` or the global config, is still ignored and still no error, but `rdm op call model.resolve|model.show|model.agents` and `rdm agent-config` now warn of each one: ``warning: unknown key `models.smal` in rdm.toml is ignored — check its spelling`` (the global file is named by its path), the repo file's keys first, code `models.unknown-key`. `rdm model show|resolve` reaches no operation and prints nothing new. For `rdm-ext-models` library consumers, `config::load_strict` now returns a `Loaded { models, unknown_keys }` (each an `UnknownKey { file, key }`) in place of the bare `ModelsConfig`.
- **`rdm-kernel` library: kinds declare how link checking, backlinks and `migrate links` read them (API and protocol `0.1.3`).** `Parts::name` names one part (the key a reference to a part spells its number under, and the `#<name>-<n>` label suffix; a review's is `comment`); `Roles::ref_keys` lists the keys a reference spells a kind's ID variables under (empty: their own names; a task's and a plan's are `slug`, a review's `id`), with `Roles::ref_key`; `Roles::commit` names the field holding a document's stamped source commit (a phase's and a task's `commit`); `ReferenceField::backlinks` (`Backlink::{Hidden, Waypoint, Onward}`) says how a field's entries show in backlinks (a plan's `implements` is a waypoint, a review's `implements` onward); and `ReferenceField::link_floor` marks a field whose link respelling raises `min_rdm_version` (a roadmap's `phases` and `dependencies`). Registration refuses `ref_keys` that do not name one key per ID variable (`KindError::MalformedRefKeys`) and an empty part name. `KindRegistry::container_of` names the kind whose ID template prefixes another's (a phase's container is the roadmap), and `KindRegistry::ordered` sorts documents of a kind with a numeric alias by that alias field, as phases are listed. The wire kind carries every new declaration as an optional member defaulting to the old behaviour (a part's `name` defaults to its list field), so `rdm_host::API_VERSION` is `0.1.3` and the change is additive. Breaking for direct library consumers: struct literals of `Parts`, `Roles` and `ReferenceField` need the new fields.
- **The `review.annotations` operation.** The `reviews` extension offers the read-only `review.annotations` (input `{project, query}`, where `query` is `{"commit": "<full sha>"}` or `{"path": "<path>", "pinned"?: "<sha>"}`; output `{parts: [{document, part, target}]}`): the review comments anchored on a code location, each named by its review (`review/<id>`) and comment number, with its coarsest true target. `link.backlinks` calls it through the host for a commit or source-path target, so `rdm op call link.backlinks` answers exactly what `rdm backlinks` prints; with no extension offering it, a code location's backlinks are its document links alone. It is listed by `rdm op list` and among the operations the agent guide's `## Command reference` reaches only through `rdm op call`.
- **`rdm-ext-gates` library and `rdm-cli`'s `ext-gates` feature: the `reviewed` transition gate as a built-in extension.** The gate (`docs/core-enforced-gates.md`) now lives in the `gates` extension, which `rdm` compiles in behind its default `ext-gates` feature; distributed binaries are unchanged. It offers the read-only `gate.check` operation (input `{project, item, observed?}`, output `{decision: "not-applicable"|"satisfied"|"overridden", plan?, review_id?, override?}`), which `phase.update` and `task.update` call to decide the gate before their single write; it is listed by `rdm op list` and among the operations the agent guide's `## Command reference` reaches only through `rdm op call`. An operator's override reaches the gate as the `gate.override` call-context entry and the context's actor, on every surface: `rdm phase update`/`rdm task update --override-gate` builds that context. Every refusal and override behaves as before, with the same text.
- **`rdm-ext-worktrees` library and `rdm-cli`'s `ext-worktrees` feature: worktrees, the review-source pin and the worktree side of a status write as a built-in extension.** The worktree probe the `reviewed` gate reads, the review-source pin (`rdm review source`, its base precedence and source binding), `--start-commit` validation and the gate's worktree observation now live in the `worktrees` extension, which `rdm` compiles in behind its default `ext-worktrees` feature (it needs `git`); distributed binaries are unchanged. It offers `review.source` (moved from the `reviews` extension, with the same input and output) and the new read-only `worktree.status` (input `{project, item, source?, start_commit?, started_head?, observe?}`, output `{source: {head, branch}?, start_commit?, observed?}`), which `phase.update` and `task.update` call for the worktree side of their write; `worktree.status` is listed by `rdm op list` and among the operations the agent guide's `## Command reference` reaches only through `rdm op call`. The extension reads plan items only through host operations: each item alone through the new `phase.get`, `task.get` and `roadmap.get`, and a roadmap's done-ness and progress through `roadmap.show`. Every `phase update` and `task update` output, error text and exit status is unchanged, pinned byte for byte by new goldens, but for the failed reads below, and so were `rdm worktree`'s and `rdm verify run`'s, which are now generated (their exit statuses unchanged; see Changed); `rdm review source`'s output now comes from the generated `rdm review` commands, described under Changed.
- **The `roadmap.get`, `phase.get` and `task.get` operations.** The `roadmaps` extension offers the read-only `roadmap.get` (input `{project, slug}`; the roadmap as `roadmap.show` returns it without `phases`, `total_phases`, `done_phases` and `progress`) and `phase.get` (input `{project, roadmap, stem}`, `stem` a stem or a number; the phase as `phase.show` returns it without `prev_phase`, `next_phase`, `plans` and `estimate_snapshot`), and the `tasks` extension `task.get` (input `{project, slug}`; the task as `task.show` returns it without `plans`). Each reads the one document (a phase number is resolved against its roadmap's phases), so a sibling phase or a plan whose file does not parse cannot fail it as it fails the show operations; a missing item is the extension's `roadmaps.roadmap-not-found`, `roadmaps.phase-not-found` or `tasks.task-not-found`. The worktrees extension reads items through them. They are listed by `rdm op list` and among the operations the agent guide's `## Command reference` reaches only through `rdm op call`.
- **A `validate` backstop on phases and tasks.** The `gates` extension subscribes to `validate` on `phase` and `task`: a changeset run through the extension host (`rdm op call`, a generated command, a nested call) that moves an existing phase or task into `reviewed` is now checked against the gate's preconditions (a) and (b), with no worktree observation; an override in the call's context must be recorded in the item's `gate_override` (refused otherwise: `the reviewed gate's override for <item> is not recorded in gate_override`), and an override while the gate is disabled is refused. `phase.update`/`task.update` pass it as before. Before, such a write by any other operation went unchecked.
- **A plan repo that enables `gates.reviewed` requires the `gates` extension.** `gates.reviewed` resolving `true` for the repo or any project (under `RDM_REVIEWED_GATE`/`RDM_GATES_REVIEWED`, an invalid value of which also counts) implies `[extensions.required] gates = "*"`, under any declared range, which wins. A build without the extension therefore refuses every command on such a repo but `rdm ext`, naming `gates *` and that it is `required because `gates.reviewed` is enabled for this repo`; `RDM_REVIEWED_GATE=false` is the escape hatch. `rdm ext list` and `rdm ext doctor` list the implied requirement. In such a repo (rdm's own plan repo among them) every command now builds the extension host for the requirement check. Inside an operation, a `reviewed` write with the gate enabled and no `gates` extension registered is refused, and a `gate.override` is refused as having nothing to bypass; a build without `ext-gates` refuses `--override-gate` the same way. `rdm_core::config::{GATES_EXTENSION, implied_requirements}` and `rdm_core::root::{required_extensions_with_env, implied_requirements}` are new, and `rdm_core::root::required_extensions` includes the implied requirement.
- **`rdm-core` library: `worktree::WorktreeObservation`**, a worktree probe's one answer kept as data (`None`, `Check(WorktreeCheck)` or `Error { message }`, serialised tagged by `kind`), with `observe(probe, item)` and `into_result()`. `WorktreeCheck` is now `Serialize + Deserialize`.
- **rdm-server maps an extension's error by its class.** `ProblemDetail` gains `From<&rdm_host::ExtensionError>` — `invalid-input` 400, `not-found` 404, `conflict` and `refused` 409, `internal` 500 with no detail — and `error::extension_error_response` returns one in the negotiated format. The `reviewed` gate's refusals reach the `PATCH` handlers this way, still 409 with the same detail.
- **`task.records` and `task.stamp-review`: tasks read and stamped through the host.** The `tasks` extension offers the read-only `task.records` (input `{project}`; every task of the project with its body and review stamp, sorted by slug) and the mutating `task.stamp-review` (input `{project, slug, sha, branch?}`; sets the task `needs-review` stamped with that SHA and branch, what `rdm review restamp` writes). Neither has a command. `task.get` now also carries the task's `review_sha` and `review_branch` when set. `rdm_extkit::items` is the one helper every extension reads plan items through: `Calls`, `TopLevel`, `Hosted` (a store joined to a host, for an `rdm` command or rdm-server handler), and `PlanItems` (`task`, `task_exists`, `tasks`, `task_leaves`, `stamp_review`, plus the phase and roadmap reads that moved from rdm-ext-worktrees), with a stand-in item extension behind rdm-extkit's `test-support` feature.
- **`roadmap.records`, `phase.stamp-review` and `task.fold-into`: roadmaps and phases read and stamped, and a consolidated task written, through the host.** The `roadmaps` extension offers the read-only `roadmap.records` (input `{project, lenient?}`; every active roadmap of the project with its title, priority, tags, body, dependencies, its status computed from its phases — `not-started`, `in-progress` or `done` — and its phases in phase order, each with its stamps; strict, a roadmap whose phases do not read fails the call with that error, while `lenient` keeps it with `phases: null`) and the mutating `phase.stamp-review` (input `{project, roadmap, stem, sha, branch?}`; sets the phase `needs-review` stamped with that SHA and branch, what `rdm review restamp` writes). The `tasks` extension offers the mutating `task.fold-into` (input `{project, slug, roadmap, stem}`; marks the task `done` with a pointer to the phase it was consolidated into, what `rdm promote --into` writes to the task). `rdm-extkit`'s `PlanItems` reads and writes through them (`phase_exists`, `roadmaps`, `stamp_phase_review`, `fold_task_into`, with the `RoadmapRecord` and `PhaseRecord` views), and its `test-support` stand-ins answer them; the store-backed stand-in `StoreTasks` is renamed `StoreItems`.
- **A phase stored as `<slug>.md` may be named by a legacy `phase-<n>-<slug>` identifier.** In every command, link and review target — `rdm phase show phase-1-foo`, `rdm:phase/r/phase-1-foo`, `rdm review start --on phase/r/phase-1-foo` — a `phase-<n>-<slug>` identifier names the phase stored under it when there is one, else the bare `<slug>` phase, whatever `<n>` is, with no warning — on an archived roadmap too (`rdm phase history phase-1-foo --roadmap <archived>`). The alias runs one way: `foo` never names a `phase-1-foo.md` file. `rdm-kernel` library: `AliasForm` carries each form's data (`U32 { field }`, replacing `Alias::field`) and gains `NumberedPrefix { prefix }`, with `AliasForm::matches` and `remainder`; `KindRegistry::holds(kind, layout, path)` says whether a path is where a document of a kind is stored. `rdm-core` library: `io::phase_exists`, `vocabulary::legacy_phase_remainder`, and `vocabulary::phase_stem_alias_form`, which says which `stem` alias form — a number or a legacy stem — a phase identifier is in. `rdm-extkit` library: `items::is_phase_number`, while `is_stem_alias` now also holds for a legacy stem, and `PlanItems::resolve_phase_stem` resolves a phase identifier through `phase.get` as `rdm_core::io::resolve_phase_stem` does, keeping a legacy stem that names no phase as written (its test-support stand-in's `phase.get` resolves a legacy stem too).
- **`rdm-host` library: the kind registry carries the legacy phase alias over the executable protocol (API and protocol `0.1.4`).** A registry alias (`host/kinds`) is now `{var, form: "u32", field}` or `{var, form: "numbered-prefix", prefix}`: `field` is required only for `u32`, and a `numbered-prefix` alias strips `<prefix><digits>-` from a value to find the bare document. The phase kind declares one on `stem` (`prefix: "phase-"`) beside its `u32` alias, so an executable extension resolving phase identifiers through the registry resolves a legacy `phase-<n>-<slug>` stem as the CLI does. A `u32` alias is encoded byte for byte as before and a `0.1.3` registry decodes unchanged, but the change is not additive for a child that decodes `host/kinds` against the `0.1.3` schema (`form` only `u32`, `field` required): such a child fails to decode the phase kind. `API_VERSION` is `0.1.4` rather than `0.2.0` because no rdm release has shipped the protocol, so no released extension decodes a `0.1.3` registry, and every `api: "^0.1"` still matches; an extension that resolves legacy phase stems through the registry should require `^0.1.4`, since an older host sends no `numbered-prefix` alias. Breaking for direct library consumers: `rdm_host::protocol::wire::WireAlias::field` is an `Option<String>`, and `WireAlias` gains `prefix: Option<String>`. See `docs/extension-protocol.md` § "Version".
- **`rdm phase renumber` reorders a roadmap's phases without renaming a file.** `rdm phase renumber <stem-or-number> --to <n> --roadmap <slug>` moves one phase to position `n`, shifting the phases between; `rdm phase renumber --order <id> <id> … --roadmap <slug>` sets the whole order and must name every phase exactly once (stems, legacy `phase-<n>-<slug>` identifiers or numbers, each naming the phase that holds it before anything moves). Either way the phases are numbered `1..=N` in the new order, closing any gap. Only each phase's `phase:` field and the roadmap's `phases` list are rewritten — the list then mirrors the phase files in number order — so no file is renamed or deleted and every stem-spelled link and review target keeps naming the same phase; a renumber that changes nothing writes nothing. It prints the resulting phase list as `rdm phase list` does, in every format. An order naming an unknown stem, naming one twice or leaving one out, and a position outside `1..=N`, are refused naming the stem or position, with nothing written. Served as the `phase.renumber` operation (input `{project, roadmap, stem, to}` or `{project, roadmap, order}`; output the phase summaries). `rdm-ext-roadmaps` library: `ops::reorder::{Renumber, renumber_phases}` and `Error::{PhaseOrderUnknownStem, PhaseOrderDuplicateStem, PhaseOrderMissingStem, PhasePositionOutOfRange}` (codes `roadmaps.phase-order-unknown-stem`, `roadmaps.phase-order-duplicate-stem`, `roadmaps.phase-order-missing-stem`, `roadmaps.phase-position-out-of-range`, all `invalid-input`).
- **`rdm phase split` adds a phase beside an existing one, from bodies you give.** `rdm phase split <stem-or-number> --slug <new> --title <title> --body <body> [--source-body <body>] [--before] --roadmap <slug>` creates `<new>.md` right after the source phase (ahead of it with `--before`) and numbers the roadmap's phases `1..=N` — splitting phase 2 of five puts the new phase at 3 and the former 3–5 at 4–6. rdm never decides where to cut the prose: the new phase's body is exactly `--body` (or piped stdin, as for `phase create`), and the source keeps its body unless `--source-body` replaces it. The new phase is `not-started`, inherits the source's tags and has no estimate. Only the new file is added and the others change only in `phase:` (and the source's body when asked), so no file is renamed and the source's reviews and links stay on the source. Splitting a `done` or `wont-fix` phase is refused (reopen it, or add the phase with `rdm phase create --number`), as are the slugs `phase create` refuses and an empty `--source-body` over a non-empty body, with nothing written. It prints `Split phase '<source>' in roadmap '<roadmap>': created phase '<new>' at <n>` (`--format json`: the new phase). Served as the `phase.split` operation. `rdm-ext-roadmaps` library: `ops::reorder::{SplitPhase, split_phase}` and `Error::SplitTerminalPhase` (code `roadmaps.split-terminal-phase`, `conflict`).
- **`rdm-host` library: a built-in extension declares the kinds of document it owns.** `Extension::kinds` (provided, none by default) returns a `KindSpec` for each, and the host registers them after the kinds its builder was given: `ExtensionHost::kinds()` is the base kinds plus those of every registered extension, in the order the extensions were given, so `link check`, backlinks, `doc.list` and `doc.tags` read such a kind's documents, and refuse a malformed one, as they do a base kind's. `ExtensionHost::into_kinds` takes the registry out of the host. An extension declaring a kind that is malformed, reserved, or already registered or declared by an earlier extension is refused with the new `RefusalReason::InvalidKind { kind, error }`, which names the kind, and registers none of its kinds or operations. A subscription may name a kind any registered extension declares, so `UnknownKind` is now decided after requirements are. Executable extensions cannot declare kinds. See `docs/extension-host.md` § "Registration".
- **`rdm:review/<id>#c<n>` links to one comment of a review.** It resolves when the review has a comment `<n>`; otherwise `rdm link check` and rdm-server's pages report it dangling, naming the comment (`review/<id>#c9`). Such a link counts as a link to the review wherever links are listed by target. After `rdm:review/<id>`, a `#` followed by anything but `c` and a number from 1 (`#c`, `#c0`, `#c01`, `#x3`) is now a malformed link, where it used to be a dangling one. `rdm-kernel` library: `kind::Parts` gains `fragment: Option<&'static str>`, which makes any kind's numbered parts linkable; `Link::Part { doc, fragment, part }`, `Link::doc`, `Link::doc_label` and `LinkParseError::InvalidPartFragment`; and `edge::has_part`. A kind whose fragment is not ASCII letters is refused as `KindError::MalformedParts`. Breaking for direct library consumers: an exhaustive match on `Link` needs the new arm, a `Parts` literal the new field, and `rdm_core::ops::links::DanglingLink::target` is the missing target's label, a `String`. `rdm-host` library: API and protocol `0.1.5`, carrying the fragment in the registry and the new link target in an edge (`protocol::wire::WireParts::fragment`, `WireLink::Part`); `EdgeQuery::to` matches links to a document's parts. See `docs/link-grammar.md` and `docs/extension-protocol.md` § "Version".
- **`rdm link resolve` says what a review link points at.** For `rdm:review/<id>` and `rdm:review/<id>#c<n>`, `--format json` adds `reviewed`, the review's target (`task/fix-login`), and for a comment `comment: {id, resolution}`, its anchor's resolution exactly as `rdm review show --format json` reports it. A comment the review does not have gives `exists: false` with `reviewed` and no `comment`. The text form shows the same as its `Reviews` and `Comment` fields. The `link.resolve` operation returns the same. `rdm-ext-links` library: the new module `review_link`. See `docs/link-grammar.md` § "Resolution".
- **`rdm backlinks` takes a document of any registered kind.** `rdm backlinks review/<id>` lists what links to a review or to any of its comments, and `rdm backlinks run/<id>` what links to a run; both used to be refused as invalid review targets. `review/<id>#c<n>` is refused, naming the review to ask about instead. The `link.backlinks` operation takes the same references. See `docs/link-grammar.md` § "Backlinks".
- **`review.records` and `plan.apply-verdict`: reviews read, and a plan review's verdict applied, through the host.** The `reviews` extension offers the read-only `review.records` (input `{project, no_body?}`), every review of a project as its document records it, sorted by id. The `plans` extension offers the mutating `plan.apply-verdict` (input `{project, slug, verdict}`), which sets a plan's status from a review verdict: `approve` makes it `approved`, `request-changes` makes it `changes-requested`, and `comment` changes nothing, nor does any verdict change a `superseded` plan. Neither has a command; both are listed by `rdm op list` and on the agent guide's `rdm op call` line. `rdm-extkit` reaches them, and `plan.list`, through `items::PlanItems::{reviews, apply_verdict, plans_implementing}`, and its `test-support` feature gains `PlanReviewStub`, a stand-in for the plans and reviews extensions.
- **`rdm-kernel` library: the plan-repo port.** `store::repo::PlanRepo` covers the plan repo's version control beyond its documents — the session's changeset (status, commit of a `CommitTarget`, discard), merges and remotes — and a store offers it through the new provided method `VersionedStore::plan_repo` (`None` by default, forwarded by a boxed store). `rdm-store-git`'s `GitStore` implements it. The changeset, merge and remote report types (`StatusReport`, `ScopedCommit`, `ScopedDiscard`, `SyncStatus`, `PullOutcome` and the rest) now live in the kernel, still reachable at their `rdm_store_git::` paths; `ScopedCommit::whole_tree` is now `rdm_store_git::whole_tree_commit`.
- **`rdm-host` library: host operations.** `ExtensionHostBuilder::repo_operations()` registers the host's own `repo` extension (`RepoExtension`) second after `kernel`, with 17 operations over the plan repo's version control: `repo.{status,commit,discard,conflicts,resolve}`, `session.{id,journal,list,adopt,discard,gc}` and `remote.{add,remove,list,fetch,push,pull}`, whose outputs for status, commit and discard are the commands' `--format json` documents. The host serves them itself, top-level only, over the plan repo the store offers (`VersionedStore::plan_repo`), with the new errors `host.top-level-only` (one called from inside an extension's operation or event handler, refused before it runs) and `host.no-plan-repo` (a store that keeps no version-control state). `repo.commit` delivers `post-commit` for the commit it lands. `rdm` registers them in a `git` build, reachable through `rdm op call`, and so does rdm-server with its `git` feature. See `docs/extension-host.md` § "Host operations".
- **`rdm serve` and rdm-server: `POST /ops/<name>` for the plan repo's host operations.** Status, conflicts, the session reads, and commit or discard of the server's own changeset are answered; the rest — remotes (for now, pending `remote-commands-over-http`), `resolve`, the session writes, and the `all`, `changeset` and `fetch` inputs — are refused with 403, naming the command to run at the server's shell. The route accepts only JSON bodies and, while the server is bound to loopback, only a loopback `Host` header. `rdm serve` now resolves its changeset at startup (`RDM_SESSION`, else the session chain), prints it in its boot warning and advertises it as `X-Rdm-Changeset`. See `docs/rest-api.md` § "Plan-repo operations".
- **`rdm-host` library: adapter hints that state a whole command, and a shared rendering vocabulary (API and protocol `0.1.7`).** An operation's `AdapterHints` gain `body_input` (`BodyInput::{Flag, Piped, Editor, FlagOrEditor}`, where the body comes from besides `--body`; `FlagOrEditor` opens an editor at a terminal unless `--no-edit` and never reads stdin), `project` (the property the adapter fills from its own project resolution), `flags` (`FlagHint`: a respelled flag, its value name, whether a list splits at commas, several values per occurrence, a value that may start with `-`, a one-character `short` spelling such as `-m` — an ASCII letter or digit, not `h` or `V`, never shared within an operation, or the operation is no command), `conflicts` (pairs of parameters never given together), `requires` and `required_unless` (pairs where one parameter needs, or stands in for, another), `requires_one_of` (a parameter that needs at least one of several others), `adapter_flags` (`AdapterFlag`, `AdapterAction::{Ignored, Context, Numbered, Value}`: the adapter's own flags, which set no property; a `value` flag prints one output property alone, whatever the format), `local` (an operation that acts on the adapter's own machine — writes files outside the plan repo, mutates a git repository or spawns a process — which an adapter serving remote callers never offers) and `command` (`CommandHint`: the command's words — a top-level verb, or none for no command — its aliases and help, `fails_when`, a boolean output property whose `true` makes the command exit 1 after printing its output, `without_plan_repo`, a command that runs with or without a plan repo, `warnings_on_stderr`, a command whose `--format json` output is printed alone with its warnings on stderr, `exits_with`, an integer output property whose nonzero value is the command's exit status once its output is printed, and `command_reference`, a command whose operation receives the adapter's command reference — every registered operation beside the command that runs it — as call-context entry `adapter.commands`, `rdm_host::adapter::COMMANDS_CONTEXT`). A one-word `path` naming a generated group is that group's own command, run when no verb follows, and an `env` hint on a property in a `conflicts` pair yields to its partner (`adapter::Param::env_yields`). Beside an editor body, a relation hint may name its `no-edit` switch. `Manifest::check` now refuses a hint that names nothing: a `project`, `flags`, `conflicts`, `requires`, `required_unless` or `requires_one_of` entry naming no input property or adapter flag (`ManifestError::InvalidHint`), or a numbered or value adapter flag, `fails_when` or `exits_with` naming no output property (the new `ManifestError::InvalidOutputHint`), and a command hint setting both `fails_when` and `exits_with` (the new `ManifestError::ExclusiveHints`). The new `rdm_host::view` module (`View`, `Block`, `Field`, `NextStep`, `Spell`, `NoSpell`, `TreeItem`) describes an operation's output as headings, fields, tables, lists, text, a body, quoted text (`Block::Quote`), trees (`Block::Tree`) and next-step hints (labelled `Next` unless the hint names another label, such as `Prev`), rendered by the adapter as text or markdown (`adapter::Generic::view` draws the generic rendering as one); an operation whose spec sets `view` answers `Extension::view(&ViewRequest)`, which `ExtensionHost::view(op, &output)` asks, carried over the executable protocol as the new `op/view` method. Every new member is optional and left out of the encoding when empty, so the change is additive, and an extension that relies on any of it should require `^0.1.7`. A trusted executable extension's generated commands honour the new hints — respelled flags, short flags, aliases, top-level verbs, conflicts, requires, required-unless and requires-one-of rules, values starting with `-`, piped, editor and flag-or-editor bodies with `--no-edit` (a body that requires another flag read from stdin or an editor only with it), project resolution (an optional project left out when none resolves), `fails_when`, `without_plan_repo`, `warnings_on_stderr`, `exits_with`, `command_reference`, a group's own command, env defaults that yield to a conflicting flag and value flags. A command that runs without a plan repo now runs over the root's own store when the root is a git checkout, and otherwise over the root's files read-only, failing when its operation writes. Breaking for direct library consumers: an `OperationSpec` literal must name `view`, an `AdapterHints`, `FlagHint`, `adapter::Param` or `adapter::CommandShape` literal the new fields, an exhaustive match on `BodyInput`, `AdapterAction` or `view::Block` the new variants, and an exhaustive match on `ManifestError` or `adapter::ShapeError` the new arms. See `docs/extension-protocol.md` § "Version" and `docs/extension-host.md` § "Operations".

### Changed

- **A trusted executable extension's generated commands print text and markdown through the shared view renderer.** `--format human` and `--format markdown` render the extension's view when its spec declares `view`, else its own rendering when it declares one, else the generic rendering, which is now drawn as a view. A view may draw a tree.
- **`rdm task` commands are generated from the tasks extension's operations.** Every `rdm task` command (`create`, `show`, `history`, `list`, `update`, `merge`) is now built from the `tasks` extension's operation specs and run through the extension host, instead of being a hand-written CLI command; its interface — positionals, flags, `--project` resolution, piped and editor bodies, the four `--format` values — is unchanged. Its output now comes from the operation: text and markdown go through the shared rendering framework (tables are aligned, `task create` ends with a `Next:` hint, the markdown list has no heading, some error messages lose their CLI-specific hint), `--format table` draws a list or history as its table and `task show --format table` prints a field table instead of refusing, `task update` and `task merge` print JSON under `--format json`, and JSON keys are sorted. `task update`'s needs-review warning is printed as a warning (on stderr, or in the JSON envelope) rather than carried in its output.
- **`rdm roadmap` and `rdm phase` commands are generated from the roadmaps extension's operations, `rdm plan` commands from the plans extension's, and `rdm review` commands from the reviews extension's (`rdm review source` from the worktrees extension's); `rdm link`, `rdm backlinks` and `rdm migrate links` from the links extension's; `rdm search`, `rdm tag list` and `rdm backlog report` from the search extension's; `rdm list`, `rdm next`, `rdm tree` and `rdm promote` from the roadmaps extension's, `rdm describe` from the projects extension's, and `rdm run …`, `rdm cost` and `rdm cost report` from the runs extension's; `rdm model` from the models extension's, and `rdm project` and `rdm config` from the projects extension's; `rdm worktree …` and `rdm verify run` from the worktrees extension's, and `rdm verify resolve` from the projects extension's; `rdm agent-config` from the agent-config extension's; and `rdm status`, `rdm commit`, `rdm discard`, `rdm conflicts`, `rdm resolve`, `rdm remote …` and `rdm session …` from the host's own plan-repo operations.** Their interface is unchanged, and `rdm link check` still exits 1 when a link is broken. Their output and error messages now come from the operations and the shared rendering framework, and every one of them takes all four `--format` values. `rdm review comment --on-anchor-failure whole-document` prints the stored comment only under `--format json`, with a refused anchor reported as a warning. `rdm review source` now prints a text summary of the source identity, its changed files and its diff by default, and gives its JSON document only under `--format json`. `rdm link check --format json` carries `broken`, and its findings and `rdm backlinks`' entries name their `document`. The link commands, `rdm backlinks` and `rdm migrate links` now exist only with the `ext-links` feature, and print the hint about uncommitted changes (or, for `migrate links --dry-run`, the staged-changes notice) on stderr as every generated command does. `rdm tag list` now exists only with the `ext-search` feature; it and `rdm backlog report` print that hint too, and now accept `--format table` instead of refusing it, as do `rdm tree` and `rdm next`. `rdm promote --format json` prints the operation's output (the new roadmap, or the phase and the folded task), and `rdm promote --roadmap-slug` refuses `--body` and `--no-edit` as a usage error (exit 2). `rdm list` entries name their project, and `rdm list --all` is one table. `rdm describe` now exists only with the `ext-projects` feature, and still runs without a plan repo. `rdm run record` still prints the bare id, with its missing-session note a warning on stderr and its `--format json` the bare run. `rdm run show` now accepts `--format table`. `rdm cost` and `rdm cost report` print their report's warnings in the text output instead of on stderr; bare `rdm cost` still needs no plan repo, but is now refused, like every command, at a root whose `rdm.toml` requires a newer rdm or an extension this machine lacks. `rdm run round --round` that is not an integer is invalid input (exit 1) rather than a usage error (exit 2). `rdm model resolve` still prints the bare model id (nothing, with a warning on stderr, for an unset step), and its `--prior-escalations` that is not an integer is likewise invalid input (exit 1). `rdm model show`, `rdm project show` and `rdm project list` now accept `--format table`, and `rdm project list` `--format markdown`. `rdm config get --raw` still prints the value alone under every format. `rdm config` now honours `--format` and the default format, and `rdm project` and `rdm config` now exist only with the `ext-projects` feature. `rdm worktree add` still prints the bare path, its existing-worktree note a warning on stderr, and every `rdm worktree` and `rdm verify run` command's `--format json` stays a bare document; `rdm worktree list` prints a table by default, `rdm worktree remove --format json` names its `target`, `rdm worktree prune --format json` its `dry_run` and a failed removal's `error`, and `rdm verify run --format json` its exit `status`. `rdm verify run` keeps its exit codes (2 unconfigured, the command's own, 1 for a signal, 3 for an `--item` with no worktree), and its no-worktree message is now a warning on stderr; in a plan repo with staged changes, the worktree and verify commands print the hint about uncommitted changes on stderr. `rdm verify resolve` now needs the `ext-projects` feature instead of `git`. `rdm agent-config` writes the same files byte for byte, and its `## Command reference` gains a row for each new worktree, verify and agent-config operation; its Codex support note and its no-model-agents note are warnings on stderr, and it now honours `--format` and the default format, so with no destination under `--format json` (or a JSON default format) it prints a JSON document holding the guide rather than the guide itself. `rdm status`, `rdm commit` (`-m` included), `rdm discard` and the `rdm session` and `rdm remote` commands keep their interface and exit statuses, and `rdm status`, `commit`, `discard`, `session id` and `session journal` keep their bare `--format json` documents, key order included; every one of them now honours `--format`, `rdm op call` reaches the same operations, `rdm commit` still delivers `post-commit` to trusted executables, and `rdm remote pull` reports a conflict on stdout (still exiting 1), naming each conflicted document as `<kind>/<id>`. In a default build, `rdm session …` at a plan root that is not a git checkout now exits 1, as every other command there does, instead of falling back to a state directory outside the plan repo.
- **The review workflow reads `review comment`'s JSON output.** The shipped review-refute-fix and plan-review workflows (and the Codex runtime's copy) persist a path- or line-anchored comment with `review comment … --on-anchor-failure whole-document --format json` and read its stored `anchor_state` from that JSON, rather than from the command's default output.
- **A phase's JSON names its project.** `rdm phase show`, `phase create` and `phase split` with `--format json`, and the phase every `phase.*` operation returns, now carry `project`.

- **`rdm phase create --number <n>` on a number a phase already holds inserts the new phase there.** It used to write a second phase with the same number. Now the new phase takes `n`, every phase numbered `n` or higher moves up one (the phases below are not rewritten), and the roadmap's `phases` list is rewritten to mirror the phase files in number order. Only `phase:` fields and that list change, so no file is renamed or deleted and every stem-spelled link and review target keeps naming its phase. An omitted or unoccupied `--number` appends as before. The `phase.create` operation and rdm-server's `POST …/phases` with a `number` insert the same way; the output is unchanged.
- **The agent instructions and roadmap skills rdm emits teach bare phase stems, `phase renumber` and `phase split`.** `rdm agent-config`'s CLI usage guide, the `rdm-roadmap` skill (Claude plugin, raw skills and Codex) no longer say rdm prepends `phase-<number>-` to a phase slug: they say the slug is the phase's file name and its number only the `phase:` field, which slugs are refused, and that legacy `phase-<n>-<slug>` stems keep resolving. The usage guide gains a "Reorganizing phases" block (`phase create --number` inserting, `phase renumber --to`/`--order`, `phase split`), and the roadmap skill a guideline to insert, reorder or split instead of removing and recreating phases. Re-run `rdm agent-config` to refresh an emitted copy.
- **`rdm agent-config`'s instruction output ends with a generated `## Command reference`.** The CLI usage guide it writes (`CLAUDE.md`, `AGENTS.md`, the Cursor, Copilot, Pi and Codex instruction files, and stdout) now closes, before any principles section, with every operation registered with that rdm beside the command that runs it, and the operations no command serves on one `rdm op call` line. It is rendered from the extension host, so a trusted executable extension's generated commands appear too, and a guide emitted on a machine that trusts one names them. The hand-written guide above it, skills, workflows, agents and the plugin tree are unchanged. Library consumers: `rdm_ext_agent_config::AgentConfigOptions` gains a `reference` field (`CommandReference`, with `ReferenceEntry`); `CommandReference::default()` renders no section.
- **Breaking for direct `rdm-core` library consumers: agent-config moves to the `rdm-ext-agent-config` built-in extension crate.** `rdm_core::agent_config` is now the `rdm-ext-agent-config` crate, with the same item names at its root (`rdm_ext_agent_config::generate_agent_config`, `generate_skills`, `generate_plugin_files` and the rest), and the templates it embeds move with it. `rdm agent-config` now comes with the default `ext-agent-config` cargo feature of `rdm-cli`, so a build without that feature has no such command; distributed binaries are unchanged. The crate registers a built-in `agent-config` extension, so an executable extension can no longer be trusted under the name `agent-config`; it now offers `agent-config.emit`, from which the command is generated (see the generated-commands entry), so the command's files are unchanged but its other output is not.
- **Breaking for direct `rdm-core` library consumers: the dispatch agent naming moves to `rdm_core::model_policy`.** `dispatch_agent_name`, `is_claude_agent_alias`, `CLAUDE_AGENT_MODEL_ALIASES` and `MODEL_AGENT_PREFIX` are now at `rdm_core::model_policy` instead of `rdm_core::agent_config`, and the `rdm-effort-` prefix is public there as `EFFORT_AGENT_PREFIX`.
- **Breaking for direct `rdm-core` library consumers: transcript reading and token accounting move to `rdm-transcript`.** `rdm_core::transcript` is now `rdm_transcript::transcript` and `rdm_core::usage` is `rdm_transcript::usage`; the items `rdm-core` re-exported at its root (`TranscriptSource`, `MemoryTranscriptSource`, `SessionReport`, `locate_session`, `reap_session`, `parse_transcript`, `TokenUsage`, `UsageLedger` and the rest) are re-exported at `rdm-transcript`'s root instead, next to `FsTranscriptSource`. `rdm-transcript` no longer depends on `rdm-core`. The move itself changes no command; `rdm cost`'s output changes with its generation (see the generated-commands entry).
- **Breaking for direct `rdm-core` library consumers: run records and cost reporting move to `rdm-ext-runs`.** The run operations `rdm_core::ops::runs` (and `ops::CreateRun`) are now `rdm_ext_runs::ops`, which also holds the run-file I/O that was `rdm_core::io::{load_run, write_run}` and `rdm_core::paths::run_path`. `rdm_core::cost_report` is `rdm_ext_runs::cost_report`; `rdm_core::json::{RunJson, RunUnitJson, RunRoundJson, run_to_json, CostReportJson, cost_report_to_json}` are `rdm_ext_runs::json`; `rdm_core::display::{format_run_detail, format_run_detail_md, format_run_list, format_run_list_md}` are `rdm_ext_runs::display`, and `Run::status_label` is `rdm_ext_runs::display::status_label`. The nine `rdm_core::error::Error::Run*` variants (`RunNotFound`, `RunIdExhausted`, `RunNotOpen`, `RunUnitAlreadyOpen`, `RunNoOpenUnit`, `RunUnitMismatch`, `RunOutcomeEmpty`, `RunRoundModelEmpty`, `RunStopReasonEmpty`) are now variants of `rdm_ext_runs::Error`, which wraps every other core error as `Error::Core` and prints it unchanged; rdm-server no longer maps them, and rdm-extkit no longer classes them (the runs extension's operations keep their error codes and classes). `rdm_core::transcript::model_rows` is public. The `run` kind's declaration — its registry entry and the typed `Run` view — moves too (see the entry on the `runs` extension declaring the `run` kind, below). `rdm run` and `rdm cost` now come with `rdm`'s default `ext-runs` cargo feature, so a build without it has neither command; distributed binaries are unchanged. The commands are now generated from the runs extension's operations (see the generated-commands entry).
- **Breaking for direct `rdm-core` library consumers: search and the backlog report move to `rdm-ext-search`.** The search engine `rdm_core::search::{search, SearchFilter, SearchResult, ItemStatus, StatusFilterError, parse_kinds}` is now `rdm_ext_search::search`; `rdm_core::search::ItemKind` stays in core as `rdm_core::item_ref::ItemKind`, since core's own roadmap, phase and task JSON carry it. The backlog report `rdm_core::ops::backlog` is `rdm_ext_search::backlog`; `rdm_core::json::{SearchResultJson, search_result_to_json}` are `rdm_ext_search::json`; `rdm_core::display::{format_search_results, format_search_results_md}` are removed: the search commands print through `rdm_ext_search::display::view`. `rdm-core` no longer depends on `nucleo-matcher`. `rdm search` and `rdm backlog report` now come with `rdm`'s default `ext-search` cargo feature, so a build without it has neither command; distributed binaries are unchanged. rdm-server now depends on `rdm-ext-search` for its search endpoint. `search` takes the `&KindRegistry` it searches over (`search(store, kinds, query, filter)`), and so does `backlog::report` (`report(store, kinds, project, opts)`); the CLI, rdm-server and the operations pass the registry their host assembled. `SearchResult.kind` and `SearchResultJson.kind` are now the kind's registered name, a `String`, spelled as `ItemKind` serialised.
- **Breaking for direct `rdm-core` library consumers: model policy moves to `rdm-ext-models`.** `rdm_core::model_policy` is now `rdm_ext_models::policy`, whose functions that took a `&Config` (`ModelPolicy::from_config`, `ModelPolicy::for_preset`, `available_presets`, `select_preset`, `select_policy`) take the effective `[models]` table, a `&rdm_ext_models::config::ModelsConfig`; `model_agents` is new there. The `[models]` schema `rdm_core::config::{ModelsConfig, StepTiersConfig, EscalationConfig, PresetConfig, PresetHostConfig, StepProfilesConfig, ProfilesConfig, HostProfilesConfig, ProfileConfig}` is `rdm_ext_models::config`, with `ModelsConfig::from_document` (parse and validate a config document's `[models]` table), `effective` (the repo table, else the global one, else the default) and `load_strict` (both config files' text checked whole, then `effective`; its `LoadError` says whether the repo or the global file was refused); `rdm_core::json::{ResolvedModelJson, ModelPolicyJson, ModelProfilesJson, ModelStepJson}` are `rdm_ext_models::json`; and `rdm_core::error::Error::{UnknownModelPreset, StepDoesNotEscalate, ItemTierNotApplicable}` are variants of `rdm_ext_models::Error`, which wraps every other core error as `Error::Core` and prints it unchanged (rdm-server no longer maps them, and rdm-extkit no longer classes them). `Config.models` and `GlobalConfig.models` are now `Option<toml::Value>`, the table as written, which core never reads or validates, so `Config` and `GlobalConfig` no longer implement `Eq`; `Config::with_global_defaults` keeps the repo's table rather than falling back to the global one. `rdm_core::root::{read_global_config_text, GlobalConfigText}` are new: the global config file's path and text, from the reader `read_global_config` uses. `rdm_ext_agent_config::generate_model_agents(&Config)` is replaced by `render_model_agents(&[ModelAgent])`, and the crate has its own `EFFORT_AGENT_PREFIX`. `rdm_ext_runs::ops::RecordRound.step` is a `&str`, stored as given. `Difficulty`, `ModelTier` and `Effort` stay at `rdm_core::model`. rdm-core now enables `toml`'s `preserve_order` feature, so a `toml::Table` keeps its keys in insertion order — in a consumer's own build too, through feature unification. `rdm model` now comes with `rdm`'s default `ext-models` cargo feature, which `ext-runs` and `ext-agent-config` imply; distributed binaries are unchanged. `model.resolve` and `model.show` belong to the new `models` extension, so their error codes are `models.*`. A `[models]` table only the models extension reads: a malformed one no longer makes other commands warn and ignore `rdm.toml` or the global config, and `rdm model`, `rdm agent-config` and the `model.*` operations report it without that warning first; `rdm config set` and `rdm ext trust` keep a `[models]` table's keys, unknown ones included, in the order written. `rdm model` is now generated from the extension's operations (see the generated-commands entry).
- **Breaking for direct `rdm-host` library consumers (unreleased API):** `Ports.source` is replaced by `Ports.workspace` (build ports with `Ports::new(store, context).with_workspace(..)`), `Host::source_rev_parse`/`source_read`/`source_diff` by the role-parameterised `repo_*` methods, and `Error::NoSourceRepo` by `Error::NoRepository { role, facet }` (code `host.no-repository`).
- **Breaking for direct `rdm-kernel` and `rdm-core` library consumers:** `rdm_kernel::Error` and `rdm_core::Error` gain `WriteRefused { path, reason }`, a write refused before it was staged (by an extension's `pre-write` subscriber, or while an event is delivered); the kernel variant converts into the core one with the same message, and rdm-server maps it to 409 Conflict. Nothing raises it outside an extension call, so no command's behaviour or output changes.
- **A lost review-comment anchor no longer parks a dispatch or blocks the `reviewed` write.** When a code review's comment cannot be anchored (a quote that is missing or ambiguous, a path absent at the reviewed head, and so on), the persist ladder stores the comment whole-document with its `anchor_state`, submits the review, and prints only `reviewId=` and `anchorsDegraded=`. `rdm-dispatch-phase` triages these comments like any other, and whether a finding gates is unchanged. When core reports `head-not-in-source` (the source repository does not hold the reviewed head), the ladder now fails instead. **Breaking for workflow consumers:** the `anchorsParkRequired=` line, the `RDM_PERSIST_ANCHORS_PARK_REQUIRED` gate guard, and the exported `persistDegradationGateLines`, `ANCHOR_REASONS_BENIGN` and `isAnchorReasonBenign` are removed. Resolves rdm:task/park-on-deleted-text-anchor.
- **A change-review finding about any plan-repo document is stored as a comment about that document.** A finding whose path names a roadmap (`roadmap/<slug>`), a phase (`phase/<roadmap>/<stem-or-number>`, or a bare `phase-<n>-<slug>` stem or phase number of the reviewed phase's roadmap), a task (`task/<slug>`) or a plan (`plan/<slug>`), with or without `rdm:` and a `:<line>` suffix, is now persisted with `review comment --document` instead of as a lost `path-missing` anchor; before, only the reviewed item and its implementation plan were recognised. A well-formed ref to a document that does not exist is stored as a whole-document comment instead of failing the persist. The code-mode finder prompt now names any plan-repo document's ref as a valid `path`. See `docs/workflow-schemas.md` § "Findings about plan-repo documents".
- **`rdm-core` library:** `rdm_core::kind::DocRef`, a reference to one document by its kind's name and its ID. The kind registry can now check one (`KindRegistry::doc_ref`, `id_bindings`) and locate it in its kind's first-declared layout (`KindRegistry::doc_path`), and reserve a name no kind may take (`KindRegistry::reserve`, `reserved`); `Kind` gains `id_template`, `id_shape` and `bind_id`, and `Located` gains `doc_ref`. `rdm_core::vocabulary::base_registry()` reserves `change` (`vocabulary::CHANGE`).
- **`rdm:review/<id>` and `rdm:run/<id>` are links.** Every kind of document rdm knows is now linkable as `rdm:<kind>/<id>`, so a body can link a review or a run record. `rdm link resolve` and `rdm link list` report one as an item with its `reviews/` or `runs/` path and whether it exists, `rdm link check` reports a missing one as dangling (before, both forms were parse diagnostics), and rdm-server renders an existing one as a link to the project page, as it renders a plan link. `rdm review --on`, `rdm link list` and `rdm link check --on` still take only roadmap, phase, task, plan and `change/<sha>` references.
- **`rdm-core` library:** `rdm_core::item_ref::ItemRef`, the typed reference to a roadmap, phase, task or plan (`from_doc_ref`, `doc_ref`, `label`); `rdm_core::link::parse_in` and `extract_links_in`, which parse `rdm:` links over any `KindRegistry`, so a kind registered after startup is linkable (`parse` and `extract_links` are the same over the builtin registry); and `Error::UnregisteredKind`, for a `DocRef` whose kind the builtin registry does not know.
- **`rdm-core` library: the edge table.** `rdm_core::edge` reads every link from a project's documents in one pass over the registered kinds (`EdgeTable::build`, `build_for`) and filters it (`EdgeTable::read` with an `EdgeFilter` over source kind, target kind, relation and frontmatter field). An `Edge` runs from a `DocRef` to a `Link` under a relation, with a `Locator`: a body link (`links-to`), a declared reference field's entry (that field's relation; a bare entry is expanded through the field's relative template), any other frontmatter string at any depth that is wholly an `rdm:` link (`refers-to`, with its `FieldPath`), or a link inside a numbered part. `edge::document_edges` and `edge::body_edges` read one document. A kind declares parts with `kind::Parts` (`Kind::parts`); a review's comments are its parts, so an edge inside a comment carries the comment's number. Also: `kind::SRC`, `KindError::MalformedParts`, `ops::links::project_edges` (every edge of a project over the kinds it is given) and `vocabulary::IMPLEMENTS`.
- **`rdm-core` library: tags as a kernel facility.** `rdm_core::tags` reads, writes, filters, counts and renames the `tags` field of a document of any registered kind, over the generic `Doc` and `KindRegistry`: `tags::TAGS`, `read` and `write` (one document), `list` returning `TaggedDoc`s (the documents of the given kinds carrying every listed tag), `tag_counts` returning `TagUse`s (tags in use, per kind), and `rename`. New `Error::InvalidTag`, for a rename to a tag that trims to nothing. Every registered kind may carry `tags`: plan, review and run keep it as a key they do not declare. Normalisation is unchanged, and no command changes.
- **Breaking for direct `rdm-host` library consumers (unreleased API):** an `OperationSpec` literal must now name `renders` (`renders: Vec::new()` for an operation the extension does not render itself).
- **Breaking for direct `rdm-core` library consumers: document history reads every layout of a kind.** `rdm_core::ops::history::phase_history` and `task_history` are replaced by `history::<T>(kinds, store, project, &DocRef)`, which parses each revision as the caller's typed view `T` (`Phase`, `Task`, …) and returns the same `HistoryEntry<T>`s. The revision walk behind it is the new `rdm_kernel::history::revisions`, returning each revision's stored text (`RevisionText::{Text, Removed}`) across every layout of the document's kind: when a layout other than the first has revisions, a removal from the first layout by a commit another layout also records is dropped and the entries are ordered by commit time, exactly as an archived roadmap's phase history was merged before. `rdm phase history`, `rdm task history` and the `phase.history`/`task.history` operations print what they did.
- **Breaking for direct `rdm-core` library consumers: `migrate links` respells over the kind registry.** `rdm_core::ops::migrate::MigratedKind` is removed: `MigratedDocument::kind` and `SkippedReference::kind` are the kind's name (`&'static str`, the same `roadmap`/`plan`/`review` string the JSON report carries), and `SkipReason` is re-exported from `rdm_kernel::migrate`. The migration reads every document of every registered kind that declares a reference field, checks it with its kind's typed view, and respells it with the new `rdm_kernel::migrate::respell` (returning a `Respelling`): an entry of a declared reference field is respelled `rdm:<kind>/<id>` when its field's relative template makes a document link of it, and `rdm.toml`'s `min_rdm_version` is raised when an entry of a `link_floor` field is respelled. A roadmap whose `roadmap:` field disagrees with its directory now has its `phases` respelled under its directory (`rdm:phase/<directory>/<stem>`), its identity everywhere else. An alias of a null anchor (`dependencies: *n` where `x: &n ~`) names nothing and is not reported, as before. Apart from that roadmap's respelled `phases` (see the entry on a roadmap read by its directory, below), `rdm migrate links` writes and prints what it did.
- **Breaking for direct `rdm-core` library consumers: `ops::links::ReferringDoc` is a struct spelled from the kind registry.** The enum (`Roadmap`/`Phase`/`Task`/`Plan`/`Review` variants) is replaced by a struct built with `ReferringDoc::new(kinds, &DocRef, part)`, read with `doc()`, `part()`, `binding(key)` and `label()` (`<kind>/<id>`, then `#<part name>-<n>` for a part — what `display::format_*` printed before). It serializes exactly as the enum did — `kind`, each ID variable under its kind's reference key (`slug`, `roadmap`/`stem`, `id`), and for a kind with parts its part name (`comment`: a number or `null`) — and orders as it did: by its kind's registration order, then its ID values, then its part.
- **Breaking for direct `rdm-core` library consumers: link resolution, link check and backlinks run over a kind registry.** `rdm_core::ops::links`' `resolve_item_link`, `resolve_link`, `item_ref_path`, `item_path_for`, `backlinks`, `code_annotations`, `project_edges`, `check_project`, `check_document`, `document_links` and `load_document_body` take the `&KindRegistry` to run over as their first argument, and the last four take a `&DocRef` instead of an `ItemRef`; `parse_backlink_target(kinds, reference, item)` parses the source-repository forms and a document of a kind that is not a plan item itself, and hands any other reference to the caller's `item` parser (rdm's adapters pass `parse_review_target_ref`, so the plan items they accept and those errors' text are unchanged). Nothing in them names a kind: an aliased ID value resolves through `KindRegistry::resolve_alias`, a floating code link resolves at the kind's `commit` role, backlinks list the reference fields a kind marks `waypoint`/`onward` and follow one hop, and a kind's structural commit references and its not-found error (read with the new `rdm_core::kind_links::missing`) come from the hooks its declaration carries (see the entry on a kind declaring its link hooks, below). The new `rdm_core::kind_links::AnnotationQuery` names the code location a kind's parts are asked about. A missing document of a kind with no not-found error is the new `Error::DocumentNotFound` (`not-found` to an extension, 404 in the server). `rdm_kernel::edge::part_bodies` reads a document's part bodies and `Kind::render_id` renders an ID from its values.
- **`rdm link check` and `rdm backlinks` read every registered kind, run records included.** A run record whose body links a document is now listed among that document's backlinks (`{"kind": "run", "run": "<id>", …}` in JSON, `run/<id>` in the human list), and a run file its typed view refuses now fails both commands, as a malformed roadmap, phase, task, plan or review always has. A numeric phase reference under a roadmap directory with no `roadmap.md` now resolves to the phase of that number in `link resolve`, `link check` and backlinks, rather than reading as missing (the `--on`/`backlinks` argument still reports the roadmap not found). The output of `link check`, `link list`, `link resolve` and `backlinks` is pinned by goldens.
- **A roadmap whose `roadmap:` field disagrees with its directory is read by its directory, its identity everywhere else.** `rdm migrate links` now respells such a roadmap's `phases` under its directory (`rdm:phase/<directory>/<stem>`) where it used the `roadmap:` field, so it writes different links into that roadmap's file, and `rdm link check` labels the roadmap, and walks its phases, by its directory.
- **Breaking for direct `rdm-core` library consumers: the `reviewed` gate moves to `rdm-ext-gates`.** `rdm_core::ops::gate` and its re-exports `rdm_core::ops::{GateDecision, GateOverrideRequest, ReviewedGate, check_reviewed_gate}` are now at the `rdm_ext_gates` crate root, with `FollowUpChainProblem`, the new `decide` (the `GateOverrideUpdate` a write stamps) and `GATE_OVERRIDE`. `ReviewedGate` owns its data: `ReviewedGate::for_update` is replaced by `from_context(enabled, observed, &CallContext)`, which reads the `gate.override` entry and the actor, `enforcing` takes an `Option<WorktreeObservation>` instead of a probe, and `with_override` takes owned strings; `GateOverrideRequest` holds `String`s. The refusals `rdm_core::error::Error::{GateNoApprovedPlan, GateNoApprovedChangeReview, GateWorktreeDirty, GateWorktreeUnobservable, GateStaleChangeReview, GateFollowUpChain, GateOverrideEmptyReason, GateOverrideGateDisabled}` are variants of `rdm_ext_gates::Error`, with the same text, beside the new `GateOverrideNotAString` and `GateOverrideNoActor`; it wraps every other core error as `Error::Core` and prints it unchanged (rdm-extkit no longer classes the gate variants, and rdm-server maps them by class). The core entries `ops::phase::update_phase_gated`, `ops::phase::update_phase_with_estimate_gated` and `ops::task::update_task_gated` are renamed `update_phase_with_gate_override`, `update_phase_with_estimate_and_gate_override` and `update_task_with_gate_override`, and take the decided `GateOverrideUpdate` in place of a `&ReviewedGate`. `ops::status_write::ObservedProbe` is replaced by `worktree::WorktreeObservation`. In rdm-extkit, `status::gate_override` becomes `status::refuse_override_unless_reviewed` (the same refusals, in the same order, returning nothing), and `status::reviewed_gate` and `status::GATE_CHECK` are new, as is `status::context_override`, the one reading of the `gate.override` entry and actor (a `ContextOverride`, or an `OverrideShapeError`) that both `refuse_override_unless_reviewed` and `ReviewedGate::from_context` use; `rdm_ext_gates::GATE_OVERRIDE` re-exports `rdm_extkit::status::GATE_OVERRIDE`, and `GateOverrideNotAString` and `GateOverrideNoActor` convert from `OverrideShapeError` and print its text.
- **Breaking for direct `rdm-core` library consumers: the review kind's shared data moves beside its typed view.** `rdm_core::ops::reviews::parse_review_target_ref` is now `rdm_core::model::parse_review_target_ref` (the item-reference grammar plans, links and backlinks share), `ops::reviews::list_reviews` is `rdm_core::io::list_reviews`, and `ops::reviews::{review_commit_refs, ReviewCommitRef}` are `rdm_core::model::Review::commit_refs` and `rdm_core::model::ReviewCommitRef`. `CommentTarget`, `TargetLevel` and `TargetReason` move from `rdm_core::comment_target` to `rdm_core::kind_links`, and now serialize (`link` as its `rdm:` string, `level` kebab-case, the reason externally tagged); `kind_links::PartAnnotation` is new, and `kind_links::AnnotationQuery` serializes too (as `{"commit": "<sha>"}` or `{"path": "<path>", "pinned"?: "<sha>"}`). `rdm_core::change::normalize_source_path` is `rdm_core::paths::normalize_source_path`, `rdm_core::anchor::body_lines` is `rdm_core::display::body_lines`, and `rdm_core::json::target_reason_json` is public. `rdm_core::ops::links::code_annotations` takes the parts anchored on the queried location (`Vec<PartAnnotation>`) as a new last argument, and the new `ops::links::annotation_query` resolves a backlink target into the location they are computed for. No command's output changes.
- **Breaking for direct `rdm-core` library consumers: review logic, anchoring, change reviews and review output move to `rdm-ext-reviews`.** `rdm_core::ops::reviews` is `rdm_ext_reviews::ops`, `rdm_core::ops::review` (the needs-review queue, restamping, blocked phases) is `rdm_ext_reviews::pending`, and `rdm_core::{anchor, change, comment_target}` are `rdm_ext_reviews::{anchor, change, comment_target}` (the target vocabulary stays in `rdm_core::kind_links`). The review JSON (`ReviewJson`, `ReviewCommentJson`, `ReviewTargetJson`, `CommentTargetJson`, `CommentAddedJson`, `ResolutionJson`, `ResolvedBodyJson`, `CurrentPlacementJson`, `review_to_json`, `review_reading_to_json`, `comment_added_to_json`, `comment_target_to_json`) is in `rdm_ext_reviews::json`, `format_review_detail(_md)` and `format_review_list(_md)` are removed (the generated `rdm review` commands print through `rdm_ext_reviews::display::view`), and `anchor_line_label` is in `rdm_ext_reviews::display`. Their refusals (`ReviewNotDraft`, `CommentNotFound`, `QuoteNotFound`, `QuoteAmbiguous`, `LineRangeOutOfRange`, the `Change*`/`Comment*`/`LineAnchor*` change- and comment-shape refusals, the follow-up and `implements`-inference refusals, and the rest the moved code alone raises) are variants of `rdm_ext_reviews::Error`, with the same text; it wraps every other core error as `Error::Core` and prints it unchanged, and `into_extension_error` gives each refusal the `reviews.<variant>` code and class it had. rdm-extkit's `class_of` no longer classes the moved variants. `rdm_ext_reviews::{code_annotations, comment_annotations}` compose a code location's reverse lookup. What stays in `rdm-core` is the `review` kind's declaration and typed view (`model::Review` and its accessors, `io::{load_review, write_review, list_reviews}`). `rdm_core::ops::mutate_with` (a `mutate` whose error type wraps core's), `ops::links::{ByRef, revs_match}`, `model::is_full_commit_sha`, `ops::BodyUpdate::apply` and `json::ANCHOR_STATE_NOT_RECORDED` are now public. `rdm review` exists only with the default `ext-reviews` feature (like `rdm run` with `ext-runs`); in a build without it, `rdm backlinks rdm:src…` reports document links only. Every `rdm review` command's arguments and flags are unchanged; its output and error text now come from the review operations and their views.
- **Breaking for direct `rdm-core` library consumers: the plan kind's readers move beside its typed view, and review-start inference and the verdict-derived plan status move to `rdm-ext-reviews`.** `rdm_core::ops::plan::{list_plans, plans_implementing, change_reviews_for_plan}` are `rdm_core::io::{list_plans, plans_implementing, change_reviews_for_plan}`, and the numeric-phase folding they share is the new `rdm_core::ops::phase::canonical_item_ref`. `ops::plan::{parse_implements_reference, infer_implemented_plan, set_plan_status}` are `rdm_ext_reviews::ops::{parse_implements_reference, infer_implemented_plan, set_plan_status}`, and the refusals `rdm_core::error::Error::{ReviewImplementsInvalidKind, ReviewImplementsNotApplicable, ReviewImplementsNoApprovedPlan, ReviewImplementsAmbiguous}` are variants of `rdm_ext_reviews::Error`, with the same text, class and `reviews.<variant>` operation code (rdm-extkit no longer classes them, and rdm-server maps them by class, to the same 400). `ops::plan::approved_plans_for` is removed (it was `plans_implementing` narrowed to `approved` plans), and `ops::plan::approving_change_reviews_for_plan`, the `reviewed` gate's approval allowlist, is private to `rdm-ext-gates`. No command's output changes.
- **Breaking for direct `rdm-core` library consumers: plan logic, JSON and output move to `rdm-ext-plans`.** `rdm_core::ops::plan` is gone: `{CreatePlan, PlanFilter, create_plan, plan_matches, filter_plans, reviews_on_plan, plan_view, update_plan, delete_plan}` are in `rdm_ext_plans::ops` (listing is `rdm_core::io::list_plans`), and `rdm_core::ops::CreatePlan` is removed. The plan JSON (`PlanJson`, `PlanSummaryJson`, `PlanReviewRefJson`, `PlanChangeReviewJson`, `plan_to_json`, `plan_detail_to_json`, `plan_summary_to_json`, `plan_change_review_to_json`) is in `rdm_ext_plans::json`, and `format_plan_detail(_md)` and `format_plan_list(_md)` are removed (the generated `rdm plan` commands print through `rdm_ext_plans::display::view`); the `plans` rows of phase and task output (`json::{PlanRefJson, plan_ref_to_json}`, `display::format_{phase,task}_detail(_md)_with_plans`) stay in core. The refusals `rdm_core::error::Error::{PlanExists, PlanImplementsMissing, PlanImplementsInvalidKind, PlanSupersedesMissing, PlanSupersedesInvalidKind, PlanSupersedesSelf}` are variants of `rdm_ext_plans::Error`, with the same text; it wraps every other core error as `Error::Core` and prints it unchanged, and `into_extension_error` gives each refusal the `plans.<variant>` code and class it had, so every `plan.*` error is unchanged (rdm-extkit no longer classes them; rdm-server, which serves no plan route, drops their arms). `PlanNotFound` stays in core. `rdm_core::ops::TitleUpdate::apply` is now public. What stays in `rdm-core` is the `plan` kind's declaration and typed view (`model::{Plan, PlanStatus}`, `io::{load_plan, load_plan_at, write_plan, list_plans, plans_implementing, change_reviews_for_plan}`). `rdm plan` exists only with the default `ext-plans` feature (like `rdm review` with `ext-reviews`); `phase show` and `task show` list implementing plans in every build. Every `rdm plan` command's interface (its arguments, flags and exit status) is unchanged; its output now comes from the plans extension's views, as described above.
- **Breaking for direct `rdm-core` library consumers: the worktree probe, the review-source pin and the worktree side of a status write move to `rdm-ext-worktrees`.** `rdm_core::worktree::{WorktreeProbe, RepoWorktreeProbe, MemoryWorktreeProbe, parse_porcelain, WORKTREE_PATH_CAP, review_worktree_item}` are in `rdm_ext_worktrees::probe`, with `WorktreeCheck::from_porcelain` as `probe::check_from_porcelain` and `WorktreeObservation::observe` as `probe::observe`; `rdm_core::worktree::{ReviewSourceRequest, ReviewSource, resolve_review_source}` (and their `rdm_core` re-exports) are in `rdm_ext_worktrees::source`; `rdm_core::worktree::{item_is_done, resolve_worktree_item, WorktreeItemError}` are `rdm_ext_worktrees::items::{PlanItems::is_done, PlanItems::resolve, WorktreeItemError}`, reading items through the host. `rdm_core::ops::status_write::{bind_source, DynWorktreeRepo, StatusGateProbe}` are in `rdm_ext_worktrees::{source, probe}`, and `{validate_start_commit, CommitCheck}` in `rdm_ext_worktrees::status`. `prepare_status_write` takes the worktree side's answer (the new `WorktreeStatus`, with `SourceStamp`) and returns no probe; `StatusWriteEnv` keeps only `checkout` and `is_ancestor`; `StatusWriteRequest` loses `start_commit`; `SourceBinding` is `Serialize + Deserialize`; the new `check_source_binding` and `recorded_started_head` are public. The refusals `rdm_core::error::Error::{ReviewSourceItemMismatch, ReviewSourceBranchChanged, ReviewSourceDetached}` are variants of `rdm_ext_worktrees::Error`, with the same text and class (`invalid-input`); rdm-extkit no longer classes them, and rdm-server, which never raised them, drops their 409 arm. `rdm_extkit::status::StatusPorts` keeps the checkout and `is_ancestor` only (`source_worktrees()` is gone), and `rdm_extkit::status` gains `prepare_write`, the one preparation of a status write every writer runs (the gate's observation predicate, the recorded `started_head`, the worktree side through `worktree.status`, the stamp, then the gate setting), over a `StatusWriteSite` (implemented for `HostStore`), returning a `PreparedWrite` or a `PrepareError`, with `write_refusal` mapping a `StatusWriteError` for an operation. What stays in `rdm-core` is the observation vocabulary the worktrees and gates extensions exchange (`worktree::{WorktreeCheck, WorktreeObservation}`), the phase/task half of a status write, and `dispatch.verify` resolution. rdm-git's and rdm-host's tests of the probe move to the extension.
- **Breaking for direct `rdm-core` library consumers: the worktree JSON moves to `rdm-ext-worktrees`, with the `rdm worktree` and `rdm verify run` logic.** `rdm_core::json::{ItemRefJson, ItemStateJson, WorktreeJson}` are in `rdm_ext_worktrees::json` (with `WorktreeJson::of`, `ItemStateJson::from_show`, `action_str` and `prune_json`), and `rdm_core::json::item_state_json` is `rdm_ext_worktrees::PlanItems::state`, which reads a phase or task through `phase.get`/`task.get` and a roadmap through `roadmap.show`. The `rdm worktree add/list/current/remove/prune` compositions over `rdm-git` (the base defaulting, item resolution, the numbered-phase `remove` target, prune by done-ness) are `rdm_ext_worktrees::commands`, their human output `rdm_ext_worktrees::display`, and `rdm verify run`'s logic (the exit codes, the multi-line refusal, the `--item` grammar and the worktree it names, running the command and its output tail, the report) `rdm_ext_worktrees::verify`. `dispatch.verify` resolution (`rdm verify resolve`, `rdm_core::config::resolve_verify`, `rdm_core::json::verify_resolve_to_json`) stays in core. `rdm worktree`, `rdm verify run` and `rdm worktree current --format json` read items through the extension host.
- **An item `rdm worktree`, `rdm verify run --item` or `rdm review source` cannot read reports why, instead of "not found".** A phase, task or roadmap whose own file does not parse, or a phase number in a roadmap one of whose phases does not parse, now fails with that parse error (it was reported as `phase '<r>/<stem>' not found`, `task '<slug>' not found`, `roadmap '<slug>' not found` or `unknown item '<r>/<n>'`). A missing item is reported as before. A document elsewhere in the project — a sibling phase, a plan — that does not parse affects none of them, as before the move; `rdm review source` fails on an item it cannot read rather than falling back to the merge-base base as if it had recorded no `started_head`. `rdm_ext_worktrees::items::WorktreeItemError` gains `Lookup`, `PlanItems::started_head` and `PlanItems::roadmap_exists` return a `Result`, and `rdm_ext_worktrees::commands::{resolve_item, add}` return the new `ResolveError`.
- **`rdm op call review.source` and the binding refusals of `phase.update`/`task.update` report `worktrees.*` codes.** `review.source` is now the `worktrees` extension's, so its errors carry `worktrees.<variant>` (they were `reviews.*`), and an unbindable source or invalid `start_commit` through `phase.update`/`task.update` carries `worktrees.refused` (it was `roadmaps.invalid-input`/`tasks.invalid-input`); messages and classes are unchanged. In a host without the `worktrees` extension, `phase.update`/`task.update` refuse a source binding or a start commit as `<roadmaps|tasks>.worktrees-unavailable` (class `refused`; "explicit source binding needs the `worktrees` extension, which is not registered", or "--start-commit needs the `worktrees` extension, which is not registered"), and a `reviewed` write reaches the gate without a worktree observation, as the server and a call with no checkout already do.
- **`rdm review source` and `rdm worktree` exist only with the default `ext-worktrees` feature, as does `rdm verify run` (`rdm verify resolve` stays under `git`).** `phase update`/`task update` now prepare their write through the same sequence as `phase.update`/`task.update` (`rdm_extkit::status::prepare_write`), reaching the worktree side through the `worktree.status` operation as a top-level call, so a build without the feature refuses `--source…` and `--start-commit` with the operations' own refusal, "explicit source binding needs the `worktrees` extension, which is not registered" or "--start-commit needs the `worktrees` extension, which is not registered" (a build without `git` said "requires git support"), unless a trusted executable extension offers `worktree.status`; and a `reviewed` write reaches the gate without a worktree observation. A failure of the worktree side that is not a refusal now prints its message alone, without the underlying error's cause chain. `rdm review source` now runs the `review.source` operation.
- **rdm-server answers the reviews extension's refusals by class.** A review, comment or anchor refusal now maps to its HTTP status the way every extension error does (`docs/principles.md` §5), with its full message as the detail. Changed: an out-of-range comment line (`LineRangeOutOfRange`) is 400, not 422; an unknown `change/` revision or base (`ChangeRevisionNotFound`, `ChangeBaseNotFound`) is 404, not 400; a source repository with no resolvable tip (`ChangeTipUnresolvable`) is 400 with its message, not a detail-less 500; and `ReviewNotDraft`, `ReviewNotSubmitted`, `ReviewOpenComments`, `ReviewMissingVerdict` and `ReviewEmpty` keep their status but carry the CLI's full message (with its remedy) as the detail instead of a shortened one.
- **`rdm op call phase.update|task.update` reports a gate refusal under the `gates` namespace.** A `reviewed` refusal through the operation now carries the code `gates.<variant>` (`gates.gate-no-approved-plan`, …) where it was `roadmaps.*`/`tasks.*`; the message and class are unchanged.
- **rdm-server answers an override of a disabled gate with 409, not 400.** `GateOverrideGateDisabled` has class `refused` — the class `rdm op call` reports for it — so the class mapping answers 409 `Conflict` with the same detail; `GateOverrideEmptyReason` stays 400. Neither is reachable over HTTP today, since the server builds no override.
- **Breaking for direct `rdm-core` library consumers: the task kind's readers move beside its typed view.** `rdm_core::ops::task::list_tasks` is `rdm_core::io::list_tasks`, a reader with no policy. `rdm_core::tree::build_tree` no longer reads tasks: it takes the task leaves as a fourth argument (`&[tree::TaskLeaf]`, each a slug and a status, already narrowed by the caller). `rdm_core::ops::status_write::recorded_started_head` is removed, and `rdm_extkit::status::prepare_write` takes the item's recorded `started_head` from its caller, which owns the item. No command's output changes.
- **Extensions reach tasks only through the host's `task.*` operations.** Review start and comment targets, the needs-review queue (`rdm review pending`/`restamp`), a plan implementing a task, a run on a task, search, the backlog report and the tree read tasks through `task.get`, `task.records` and `task.list` — whoever serves them — and `rdm review restamp` writes a task through `task.stamp-review`; a review anchor's task body is read through the kind registry's path. In a host without the tasks extension (an `rdm` built without `ext-tasks`), search, the backlog report and the tree list no tasks, while starting a review on a task, creating a plan implementing one and recording a run on one fail with `host.unknown-operation`. rdm-server registers the tasks extension for its handlers. With the tasks extension, as in the default build, no command's output changes. Breaking for direct library consumers: `rdm_ext_reviews::ops::{create_review, add_comment, add_comment_with_anchor}`, `rdm_ext_reviews::pending::{pending_review_items, restamp}`, `rdm_ext_plans::ops::create_plan`, `rdm_ext_runs::ops::create_run`, `rdm_ext_search::search::search` and `rdm_ext_search::backlog::report` take `&mut S` where `S` also implements `rdm_extkit::items::Calls` (wrap a plain store in `Hosted`); `backlog::report` returns the new `rdm_ext_search::Error`; the reviews, plans and runs errors gain a `Host` variant carrying the operation's error.
- **Breaking for direct `rdm-core` library consumers: task logic, JSON and output move to `rdm-ext-tasks`.** `rdm_core::ops::task` is gone: `{CreateTask, TaskFilter, task_matches, filter_tasks, create_task, update_task, update_task_with_gate_override, promote_task, consolidate_task_into_roadmap, set_task_close_reason, merge_tasks}` are in `rdm_ext_tasks::ops` (listing is `rdm_core::io::list_tasks`), and `rdm_core::ops::CreateTask` is removed. `rdm_core::model::TaskStatusFilter` is `rdm_ext_tasks::ops::TaskStatusFilter`, `TaskStatus::is_active` is the function `rdm_ext_tasks::ops::is_active`, and the new `rdm_ext_tasks::ops::recorded_started_head` reads the `started_head` a status write passes to `prepare_write`. The task JSON (`TaskJson`, `TaskSummaryJson`, `task_to_json`, `task_summary_to_json`) is in `rdm_ext_tasks::json`, and `format_task_detail(_md)(_with_plans)` and `format_task_list(_md)` are in `rdm_ext_tasks::display`. The refusals `rdm_core::error::Error::{TaskAlreadyConsolidated, TaskMergeIntoSelf, TaskMergeNoSources}` are variants of `rdm_ext_tasks::Error`, with the same text; it wraps every other core error as `Error::Core` and prints it unchanged, and `into_extension_error` gives each refusal the `tasks.<variant>` code and class (`conflict`, `invalid-input`, `invalid-input`) it had (rdm-extkit no longer classes them; rdm-server maps them by class, with the same 409/400/400 statuses). To serve them, `rdm_core::json::refs`, `rdm_core::display::{gate_override_label, plans_label, has_tags, join_tags}`, `rdm_core::io::ensure_links_min_rdm_version` and `apply` on `TagsUpdate`, `ReasonUpdate` and `GateOverrideUpdate` are now public. What stays in `rdm-core` is the `task` kind's declaration and typed view (`vocabulary::TASK`, `model::{Task, TaskStatus, Priority}` with `TaskStatus::is_terminal`/`note`, `io::{load_task, load_task_at, write_task, list_tasks}`, `Error::TaskNotFound`), the shared `ops::update` vocabulary and `json::PlanRefJson`, because the kernel, the other kinds and phase output still use them. `rdm task` exists only with the default `ext-tasks` feature. Its output, error text and exit status were unchanged by the move, pinned byte for byte by the task goldens.
- **Breaking for direct `rdm-core` library consumers: the roadmap and phase kinds' readers move beside their typed view.** `rdm_core::ops::phase::{list_phases, resolve_phase_stem}` are `rdm_core::io::{list_phases, resolve_phase_stem}` and `rdm_core::ops::roadmap::{list_archived_roadmaps, list_archived_phases}` are `rdm_core::io::{list_archived_roadmaps, list_archived_phases}`; `rdm_core::io::list_roadmaps(store, project)` is the roadmap kind's unfiltered, unsorted reader (`ops::roadmap::list_roadmaps` filters and sorts it). The new `rdm_core::io::resolve_archived_phase_stem` resolves an archived roadmap's phase number through the phase kind's `stem` alias over the archive layout, so `rdm phase history <n>` on an archived roadmap no longer has a number rule of its own. `ops::phase::canonical_item_ref` is `rdm_core::item_ref::canonical_item_ref`, and `ops::roadmap::{RESERVED_ROADMAP_SLUGS, is_reserved_roadmap_slug}` are `rdm_core::vocabulary::{RESERVED_ROADMAP_SLUGS, is_reserved_roadmap_slug}`, part of the roadmap kind's ID grammar. `StatusWriteRequest` gains `siblings: Siblings` (`None`, `Unreadable`, `Stamped(Vec<String>)`): the item's owner supplies its siblings' stamps (`ops::phase::sibling_stamps` for a phase), so `ops::status_write` reads no kind of its own, and `prepare_status_write` no longer takes a store and project. `rdm roadmap archive` and `unarchive` move each document through the kernel's relocate primitive (`rdm_core::kernel::relocate`), staged in the caller's one changeset. No command's output changes.
- **Extensions reach roadmaps and phases only through the host's `roadmap.*` and `phase.*` operations.** Review start and comment targets on a roadmap or phase, the needs-review and blocked queues (`rdm review pending`/`restamp`/`blocked`), a plan implementing a phase, a run on a roadmap or phase, search and the backlog report read roadmaps and phases through `roadmap.get`, `phase.get` and `roadmap.records` — whoever serves them — and `rdm review restamp` writes a phase through `phase.stamp-review`; a review anchor's roadmap or phase body is read through the kind registry's path. In a host without the roadmaps extension, search and the backlog report list no roadmaps or phases, while starting or commenting a review on a roadmap or phase, the needs-review and blocked queues, restamping a phase, creating a plan implementing a phase and recording a run, or starting a run unit, on a roadmap or phase fail with `host.unknown-operation`. rdm-server now registers the roadmaps extension for its handlers. With it, as in the default build, no command's output changes.
- **`rdm promote` is the roadmaps extension's: `task.promote` is renamed `roadmap.promote`.** Promoting a task to a new roadmap, or consolidating it into one as a phase, is `rdm_ext_roadmaps::promote::{promote_task, consolidate_task}`, served as `roadmap.promote` with the same input and output; it reads the task through `task.get`, carries its unknown frontmatter onto the phase and deletes its file through the kind registry's path, and writes a consolidated task through `task.fold-into`. `rdm promote` now exists only with the default `ext-roadmaps` feature (it was `ext-tasks`). Consolidating a terminal task through the operation now reports `roadmaps.task-already-consolidated` (it was `tasks.task-already-consolidated`); its message and class (`conflict`) are unchanged. `rdm promote` is now generated from it (see the generated-commands entry). Breaking for direct library consumers: `rdm_ext_tasks::ops::{promote_task, consolidate_task_into_roadmap}` and `rdm_ext_tasks::Error::TaskAlreadyConsolidated` are removed (see `rdm_ext_roadmaps::promote` and `rdm_ext_roadmaps::Error`); `rdm_ext_tasks::ops::fold_task_into` is new; `rdm_ext_reviews::ops::{parse_comment_doc_ref, update_comment}`, `rdm_ext_reviews::pending::blocked_phases` and `rdm_ext_runs::ops::start_unit` now take `&mut S` where `S` also implements `rdm_extkit::items::Calls` (wrap a plain store in `Hosted`), and the functions that already did — review start and comment, `pending_review_items`, `restamp`, `create_plan`, `create_run`, `search` and `backlog::report` — read roadmaps and phases through it too, reporting a failed read as the operation's error (`Error::Host`) rather than a core one.
- **Breaking for direct `rdm-core` library consumers: roadmap and phase logic, JSON and output move to `rdm-ext-roadmaps`.** `rdm_core::ops::{roadmap, phase, next}` are `rdm_ext_roadmaps::ops::{roadmap, phase, next}`, with the same item names (`rdm_core::ops::{CreateRoadmap, CreatePhase}` are `rdm_ext_roadmaps::ops::{CreateRoadmap, CreatePhase}`), and `rdm_core::tree` is `rdm_ext_roadmaps::tree` (its `TaskLeaf` is `rdm_extkit::items::TaskLeaf`, which `PlanItems::task_leaves` returns). `rdm_core::model::RoadmapSort` is `rdm_ext_roadmaps::ops::roadmap::RoadmapSort`; `PhaseStatus::is_active` is the function `rdm_ext_roadmaps::ops::phase::is_active`; `rdm_core::model::phase_stem` and `Phase::stem` are `rdm_ext_roadmaps::ops::phase::{phase_stem, stem}`. The roadmap and phase JSON (`RoadmapJson`, `PhaseJson`, `RoadmapSummaryJson`, `PhaseSummaryJson`, `roadmap_to_json`, `phase_to_json`, `roadmap_summary_to_json`, `phase_summary_to_json`) is in `rdm_ext_roadmaps::json`, with `roadmap_progress_label` (was `rdm_core::display`); `RoadmapWithPhases` is in `rdm_ext_roadmaps::display`; `format_roadmap_list(_md)`, `format_roadmap_summary(_md)`, `format_dependency_graph`, `format_phase_detail(_md)(_with_plans)` and `format_phase_list(_md)` are removed, since the roadmap and phase commands print through the roadmaps extension's views (`rdm_ext_roadmaps::display::view`). The refusals `rdm_core::error::Error::{ReservedRoadmapSlug, CyclicDependency, InvalidPhaseSelection, RoadmapHasIncompletePhases, StartHeadAlreadyRecorded, PhaseEstimateConflict}` are variants of `rdm_ext_roadmaps::Error`, with the same text; it wraps every other core error as `Error::Core` and prints it unchanged, reports a kernel relocate refusal other than a store failure as `Error::Relocate`, and `into_extension_error` gives each refusal the `roadmaps.<variant>` code and the class it had (`invalid-input`, `conflict`, `invalid-input`, `conflict`, `conflict`, `conflict`; rdm-extkit no longer classes them, and rdm-server maps them by class). A task's write-once `started_head` refusal is `rdm_ext_tasks::Error::StartHeadAlreadyRecorded`, with the same text, code `tasks.start-head-already-recorded` and class `conflict`. To serve them, `apply` on `PriorityUpdate`, `DifficultyUpdate` and `ModelTierUpdate` is now public. What stays in `rdm-core` is the roadmap and phase kinds' declaration and typed view (`vocabulary::{ROADMAP, PHASE, ACTIVE, ARCHIVE}` with the reserved roadmap slugs, `model::{Roadmap, Phase, PhaseStatus, GateOverride, Difficulty, ModelTier}` with `PhaseStatus::is_terminal`/`note`, the `io` readers and writers, `Error::{RoadmapNotFound, PhaseNotFound}`), the shared `ops::update` vocabulary, the kind-generic `ops::status_write` and `json::PlanRefJson`, because the kernel and the other kinds still read them. `rdm roadmap`, `rdm phase`, `rdm list`, `rdm next`, `rdm tree` and `rdm promote` exist only with the default `ext-roadmaps` feature. Every such command's interface (its arguments, flags and exit status) is unchanged; its output now comes from the roadmaps extension's views, as described above.
- **A new phase's file is `<slug>.md`.** `rdm phase create <slug>` — and `rdm promote`, `rdm promote --into` and rdm-server's `POST …/phases`, which take the task's or request's slug — now writes `<slug>.md`, with the phase's number only in its `phase:` field, and reports, lists and links the phase as `<slug>`. Existing `phase-<n>-<slug>.md` files are never renamed and keep resolving; a roadmap holding both is supported. `rdm-ext-roadmaps` library: `ops::phase::phase_stem(slug)` takes the slug alone and `ops::phase::stem` is removed.
- **Some phase slugs are refused.** A phase slug that is not a single path segment, such as `a/b` (a phase's file is `<slug>.md` directly in its roadmap's directory — choose a slug with no `/` or `\`), a phase slug of `roadmap` (its file would be the roadmap's own `roadmap.md`; the refusal names the roadmap), a number such as `7` (stored as `7.md`, it could never be named by its stem, since `7` names the phase whose `phase:` field holds 7 — choose a slug with a non-digit), a slug starting `phase-<n>-` (drop the prefix: the number is the `phase:` field), or a slug an existing `phase-<n>-<slug>` phase of the roadmap already claims is refused before anything is written — by `rdm phase create`, and by `rdm promote` and `rdm promote --into`, where the task's slug is the phase's. `rdm-ext-roadmaps` library: `ops::phase::validate_new_phase_slug`, and `Error::{NestedPhaseSlug, ReservedPhaseSlug, NumericPhaseSlug, LegacyShapedPhaseSlug, PhaseSlugShadowsLegacyStem}` (codes `roadmaps.nested-phase-slug`, `roadmaps.reserved-phase-slug`, `roadmaps.numeric-phase-slug`, `roadmaps.legacy-shaped-phase-slug` — all `invalid-input` — and `roadmaps.phase-slug-shadows-legacy-stem`, `conflict`).
- **Breaking for direct `rdm-kernel` and `rdm-core` library consumers: a kind declares its link hooks.** `rdm_kernel::kind::KindSpec` gains `hooks: KindHooks` — `missing`, the error naming a missing document of the kind, and `commit_refs`, its documents' structural source-commit references, each returning a `ViewError` that carries the owner's own error, as a view check does — read through `Kind::hooks`; a `KindSpec` literal adds `hooks: KindHooks::default()` (`KindHooks::NONE` in a `const`). A commit reference is a `rdm_kernel::kind::FieldCommit`. `rdm_core::kind_links::missing(kinds, doc)` reads the not-found error from the registry it is given. Hooks, like view checks, are not sent over the executable protocol. No command's output changes.
- **Breaking for direct `rdm-kernel` library consumers: a kind declares its frontmatter keys.** `rdm_kernel::kind::KindHooks` gains `declared_keys`, the frontmatter keys the kind's typed view reads, so a `KindHooks` literal that spells every field adds it (or ends in `..KindHooks::NONE`). Like the other hooks it is not sent over the executable protocol, and no command's output changes.
- **Breaking for extension authors who use `rdm-extkit`'s `test-support` feature: its task, roadmap, phase and review stand-ins read the registry they are given.** `StoreItems::new` and `seed::set_task_status` take the kind registry they read tasks through (`StoreItems::with_kinds` is gone), `seed::seed_task` returns the path it wrote instead of the typed document, `SeedTask` gains `close_reason`, and `StubPlan.status` is a string. `seed::{seed_roadmap, seed_phase, seed_bare_phase}` return the path they wrote, `seed::{edit_phase, set_phase_status}` take the registry and key edits or a status string, the new `seed::stem_of` names a seeded phase's stem, and `StubReview.state` and `verdict` are strings. The stand-in's `phase.stamp-review` now also clears a gate override, as the roadmaps extension does. No command's output changes.
- **Every kind rdm stores is declared by the extension that owns it.** The `tasks`, `plans`, `roadmaps` and `reviews` extensions declare the `task`, `plan`, `roadmap`, `phase` and `review` kinds. Task, plan, roadmap, phase and review files are unchanged, and a build without the default `ext-tasks`, `ext-plans`, `ext-roadmaps` or `ext-reviews` feature does not know that extension's kinds. Output changes: a missing task, plan, roadmap, phase or review reached through a reference is reported as a missing document (`document not found: task/<slug>`, `document not found: plan/<slug>`, `document not found: roadmap/<slug>`, `document not found: phase/<roadmap>/<stem>`, `document not found: review/<id>`), and per-kind listings such as `rdm describe`, backlinks, `link check`, `migrate links` and search can list the kinds in a different order; in a default build they list review after plan, as before this release. Breaking for direct `rdm-core` library consumers: `rdm_core::model::{Task, TaskStatus, TASK_STATUSES}`, the task functions of `rdm_core::io`, `rdm_core::paths::task_path` and `Error::TaskNotFound` are in `rdm_ext_tasks::{model, io, kind, Error}`; `rdm_core::model::{Plan, PlanStatus}`, the plan functions of `rdm_core::io` (`plans_implementing` among them), `rdm_core::paths::plan_path` and `Error::PlanNotFound` are in `rdm_ext_plans::{model, io, kind, Error}`; `rdm_core::model::{Roadmap, Phase, PhaseStatus, PHASE_STATUSES}`, the roadmap and phase functions of `rdm_core::io`, the six roadmap and phase path builders of `rdm_core::paths` and `Error::{RoadmapNotFound, PhaseNotFound}` are in `rdm_ext_roadmaps::{model, io, kind, Error}`; `rdm_core::model::{Review, ReviewComment, ReviewState, Verdict, ReviewCommentStatus, Anchor, CommentDoc, CommentDocKind, CommitRepo, ReviewCommitRef}`, `rdm_core::io::{load_review, list_reviews, write_review}`, `rdm_core::paths::review_path` and `Error::ReviewNotFound` are in `rdm_ext_reviews::{model, io, kind, Error}`, `ReviewTarget::implied_commit_repo` is `rdm_ext_reviews::model::CommitRepo::implied_by`, and `Review`'s `rdm describe` entry is `rdm_ext_reviews::kind::review_entity`. Breaking for direct `rdm-core` library consumers: `rdm_core::builtin_kinds` is removed. A host builds on `rdm_core::vocabulary::base_registry()`, which declares no kind and reserves `change`, and the kind and layout names, `IMPLEMENTS`, the reserved roadmap slugs and the phase alias helpers are in `rdm_core::vocabulary`.
- **The `runs` extension declares the `run` kind.** Breaking for direct `rdm-core` library consumers: `rdm_core::model::{Run, RunUnit, RunRound, RunDriver, RunStatus, RunTarget}` are in `rdm_ext_runs::model`, and `rdm_core::builtin_kinds::RUN` is `rdm_ext_runs::kind::RUN`, beside the declaration itself (`RUN_KIND`). The base registry, `rdm_core::vocabulary::base_registry()`, declares no kind, so a consumer that reads runs through a registry builds an `ExtensionHost` with `RunsExtension` and takes `ExtensionHost::into_kinds`; `rdm_core::describe::run_entity` replaces `Run::describe`. Run files are unchanged, and in a default build the move changes no command's output but for one message (the run and cost commands' own output changes with their generation, see the generated-commands entry): a plan's `implements`/`supersedes`, or a review's `implements` or comment `document`, is read by the item-reference grammar alone, with no registry, so it knows only the roadmap, phase, task, plan and review kinds. One naming an unknown kind (`implements: my-slug`) is still refused as `unknown link kind 'my-slug' in 'rdm:my-slug' — expected …`, but the list ends `plan, review, or src`, without `run`; and one naming a run (`implements: rdm:run/x`) is refused as that unknown kind rather than as `a run reference; expected an item reference like …`. In a build without the default `ext-runs` feature, `rdm:run/…` is an unknown link kind everywhere, and `rdm link check`, backlinks and the tag list do not read run files.
- **Extensions read plans and reviews through host operations.** The `reviewed` gate, `plan show`, `phase show`, `task show`, search, and review submit and `--implements` inference read plans through the plans extension's `plan.list` and reviews through the reviews extension's `review.records`, and a plan review's verdict reaches its plan through `plan.apply-verdict`, instead of through the kinds' typed views. Plan and review files are read and written as before. When a plan or review cannot be read, the error now names the extension that owns it (`plans.*`, `reviews.*`), and a build without the plans or reviews extension treats their plans or reviews as absent or refuses.
- **Submitting an `approve` or `request-changes` plan review whose plan cannot be read, or whose plan write is refused, now fails and writes nothing.** It used to submit the review and silently leave the plan as it was. A plan that no longer exists is still skipped, so the review lands alone, and a `comment` review still never reads or writes its plan.
- **Breaking for direct library consumers: plan and review reads take a host.** The functions that read plans or reviews take a `rdm_extkit::items::Calls` (a store joined to a host, such as `rdm_extkit::items::Hosted`) where they took a store — `rdm_ext_gates::{check_reviewed_gate, decide}`, `rdm_ext_reviews::ops::{submit_review, infer_implemented_plan}`, `rdm_ext_plans::ops::plan_view` and `rdm_ext_roadmaps::ops::phase::phase_view` — and the JSON and display functions that show an item's plans or a plan's reviews take `rdm_core::json::PlanRefJson`s or `rdm_extkit::items::ReviewRecord`s in place of `(String, Document<_>)` pairs. `rdm_ext_reviews::ops::set_plan_status` is `rdm_ext_plans::ops::set_plan_status`, `rdm_ext_reviews::ops::start_target` leaves `--implements` inference to the new `resolve_implements`, and `rdm_ext_plans::ops::reviews_on_plan` is `plan_reviews`. `rdm_ext_gates::Error`, `rdm_ext_tasks::Error` and the new `rdm_ext_search::Error`, which `rdm_ext_search::search::search` now returns, carry a host read's error as `Host(ExtensionError)`. `rdm_core::io::change_reviews_for_plan` and `rdm_core::json::plan_ref_to_json` are removed.
- **Kinds declare their status values on a shared lifecycle; records, search and describe read the assembled registry (API and protocol `0.1.6`).** A kind's status values each name a lifecycle stage, so extensions, search's `--status` and the review queues read a stage instead of another kind's status type, and the readers that resolve kinds — link, tag and describe among them — take the registry the host assembled from its extensions. Breaking for direct library consumers: those readers take a `KindRegistry`, and the plan-item records carry the stored status as a string plus its `lifecycle`. `rdm-host` library: a kind's `roles` in `host/kinds` carry an optional `statuses` list (each a stored `value` and its lifecycle `stage`) and the `task.get`, `task.records` and `roadmap.records` outputs report each item's `lifecycle`; the change is additive, and an extension that reads another kind's statuses should require `^0.1.6`. See `docs/extension-protocol.md` § "Version".

### Changed

- **Breaking for direct `rdm-core` library consumers — the `rdm-kernel` crate.** The store, session and lock machinery moves to the new `rdm-kernel` crate and stays reachable at `rdm_core::store`, `rdm_core::session` and `rdm_core::lock`. Their fallible functions, and the `Store`/`VersionedStore` trait methods, now return `rdm_kernel::Error` (`rdm_core::kernel::Error`), which converts with `?` or `From` into the like-named `rdm_core::Error` variant. Implementors of `Store`/`VersionedStore` return `rdm_kernel::Result`. Generic documents, the kind registry, `rdm:` link parsing over a registry (`parse_in`, `extract_links_in`), the edge table and tags are in `rdm-kernel` too, re-exported at `rdm_core::doc`, `rdm_core::kind`, `rdm_core::link`, `rdm_core::edge`, `rdm_core::tags` and `rdm_core::markdown`; `rdm_core::link::{parse, extract_links}` (over the builtin registry) stay in rdm-core. `KindSpec::view_check`'s function type returns `Result<(), rdm_kernel::error::ViewError>`: a check wraps its own error with `ViewError::new`, the kernel raises it as `rdm_kernel::Error::ViewRefused`, and converting that into `rdm_core::Error` gives back the error the check raised. `Kind::view_check` is public. The frontmatter reader and writer are public as `rdm_kernel::frontmatter`, and `FrontmatterError` moves to `rdm_kernel::error` (still `rdm_core::error::FrontmatterError`). The read-only source port moves to `rdm-kernel` too (`rdm_core::source` re-exports it); its option-shaped-revision refusal is `rdm_kernel::Error::InvalidRevisionInput`, which converts into `rdm_core::Error::InvalidChangeRevisionInput` with the same message. `MemorySourceRepo::with_merge_base` and `with_branch` move to the new `rdm_core::change::MemoryChangeSource`, which wraps a `MemorySourceRepo` and implements `ChangeSource`; `MemorySourceRepo` no longer implements `ChangeSource`. No command's behaviour or output changes.
- **Breaking for direct `rdm-core` library consumers — backlinks from the edge table:** `Resolved`, `BacklinkTarget`, `ReferringDoc`, `BacklinkEntry`, `BacklinkRef` and `CodeAnnotation` move, unchanged, from `rdm_core::link` to `rdm_core::ops::links`; `link` is now the `rdm:` grammar only. New `ops::links::document_links` returns one document's outgoing body links as edges. `rdm backlinks` (plan items, commits and source paths), rdm-server's backlink and code-annotation views, and `rdm link list` are answered from the edge table; a phase file in a roadmap directory with no `roadmap.md` (which rdm never writes) is now read, and, when several documents are malformed, a backlinks read may name a different one first.
- **Breaking for direct `rdm-core` library consumers:** `rdm_core::kind::KindSpec` gains a `parts` field (`Option<kind::Parts>`); a `KindSpec` literal adds `parts: None`.
- **Breaking for direct `rdm-core` library consumers:** `rdm_core::paths::{roadmaps_dir, tasks_dir, plans_dir, reviews_dir, runs_dir, archived_roadmaps_dir}` are removed. Where each kind of document lives is now declared in the new kind registry, `rdm_core::kind` (`KindRegistry::path`, `classify` and `enumerate` locate, identify and list documents), and each of today's kinds (roadmap, phase, task, plan, review and run) is registered by the extension that owns it, on top of `rdm_core::vocabulary::base_registry()`. Every document is also now read into and written from a generic document: `rdm_core::doc::Doc` (`parse`, `render`, `keys`, `entry`, `body`) and `Document::from_doc` / `Document::to_doc` are new. Apart from the fix for slugs ending in `.md` listed under Fixed, no command's behaviour or output changes. See `docs/extension-architecture.md` § "Migration plan".
- **The unknown-link-kind and malformed-reference messages name the registered kinds.** `rdm link check` diagnostics, `rdm link resolve` errors and rdm-server's broken-link titles for an unknown kind now read `… — expected roadmap, phase, task, plan, review, run, or src`, and a malformed document reference names its kind's ID shape: `invalid item reference in 'rdm:phase/auth': expected phase/<roadmap>/<stem>`. The same text appears when a plan's `implements`/`supersedes` or a change review's `implements` or comment `document` is malformed, except that a run is an unknown kind there and the list leaves it out (see the `runs` extension's entry); one that names a review is refused as `'rdm:review/x' is a review reference; expected an item reference like …`. Every message for `rdm:src` forms and `rdm:change/<sha>` is unchanged.
- **Breaking for direct `rdm-core` library consumers — generic links:** the `rdm:` document link is `Link::Doc(kind::DocRef)` (was `Link::Item(ItemRef)`). `link::ItemRef` is replaced by `item_ref::ItemRef`, no longer an alias of `ReviewTarget` and without a `Change` variant; `ReviewTarget` is now `Item(ItemRef) | Change { head, base }` (its stored form is unchanged), with `item()`, `doc_ref()` and `document()`. `link::DocRef`, the referring-document enum, is renamed `link::ReferringDoc` (variants and serialization unchanged). `Resolved::Item.target`, `BacklinkTarget::Item` and `BacklinkRef::Field.via` hold a `DocRef`. `ops::links::item_ref_path` and `resolve_item_link` take a `&DocRef`; `load_document_body` and `check_document` take an `&ItemRef`, so a caller narrows a `ReviewTarget` with `document()`. `model::Plan.implements`/`supersedes`, `Review.implements` and `ReviewComment.document` hold `ItemRef`s; `ops::plan::CreatePlan.implements`/`supersedes` and `PlanFilter.implements` hold `ReviewTarget`s, and `plans_implementing`, `approved_plans_for` and `infer_implemented_plan` take an `&ItemRef`. `LinkParseError::InvalidItemRef` becomes `InvalidDocRef { uri, kind, expected }`, `UnknownKind` gains `known` and `NotLinkable` gains `note`. `link::is_reserved_roadmap_slug` moves to `ops::roadmap::is_reserved_roadmap_slug`.
- **Breaking for direct `rdm-core` library consumers — the source port.** `SourceRepo` is now `rev_parse`, `read_at` (returning the new `source::SourceEntry`: a blob with its raw bytes, a tree, a gitlink, or which miss occurred), `unified_diff` and `location`. `merge_base` and `current_branch` move to the new `change::ChangeSource: SourceRepo` extension trait, which `rdm_git::GitSourceRepo` and `MemorySourceRepo` implement; `change::resolve_change_target` and `resolve_follow_up_target` take an `&impl ChangeSource`. `file_at`, `object_kind_at` and `head` are removed (`HEAD` is `rev_parse("HEAD")`, which `MemorySourceRepo` answers from its `with_head` seed). New `source::Presence`, `path_presence`, `commit_presence`, `SourceEntry::lookup`, `MemorySourceRepo::with_bytes` and `ops::links::verify_source_links`. `rdm_git::path_exists_at_rev` and `rdm_git::source::file_at_argv` are removed, and `rdm_git::source::blob_at_argv` and `object_name_argv` are new.
- **Breaking for direct `rdm-store-fs`, `rdm-store-git`, `rdm-git` and `rdm-core` library consumers — the adapters depend on `rdm-kernel` only.** `rdm-store-fs`, `rdm-store-git` and `rdm-git` no longer depend on `rdm-core`, only on `rdm-kernel` and each other; the rdm policy they called moves into `rdm-core` or to the caller. Stores: `FsStore::new`, `GitStore::new`, `GitStore::init` and `GitStore::clone_remote` no longer attach a kind registry, so a `StaleWrite`, `ChangesetPathOverwritten` or `ChangesetDeletePathRecreated` error names the raw store-relative path; call the new `FsStore::with_kinds` or `GitStore::with_kinds` with a kind registry to keep the `<kind>/<id>` label (`task/fix-bug`), which the new `KindRegistry::label_path` produces: the one an `ExtensionHost` assembled (`ExtensionHost::into_kinds`), which holds every kind its extensions declare (`task/<id>`, `run/<id>`). `MergeConflictResult::conflicted_files` is now the raw conflicted paths (`Vec<String>`, was `Vec<ConflictItem>`): classify them with `rdm_core::conflict::classify_path`. The `to_json` methods of `FileChange`, `FileStatus`, `StatusReport`, `SyncStatus`, `MergeState`, `StatusView`, `ScopedCommit` and `ScopedDiscard` are removed from `rdm-store-git`, as is `GitError`'s `From<rdm_core::Error>` (`From<rdm_kernel::Error>` stays). Ports: `ChangeSource` moves to `rdm_kernel::source` (`rdm_core::change::ChangeSource` re-exports it) and its methods return `rdm_kernel::Result`; `rdm-kernel` also gains the read-only linked-worktree port `WorktreeRepo` and its `LinkedWorktree`, and exports `ChangeSource`, `LinkedWorktree` and `WorktreeRepo` from its root. `rdm-git`: `GitWorktreeProbe` becomes `GitWorktreeRepo`, which implements the kernel's `WorktreeRepo` in place of core's `WorktreeProbe` and has no `with_source`; the probe is the new `rdm_core::worktree::RepoWorktreeProbe` (`RepoWorktreeProbe::new(GitWorktreeRepo::new(root)).with_source(item, request)`). `resolve_item` is replaced by `rdm_core::worktree::resolve_worktree_item`, over a core `ItemRef` and refusing with the new `WorktreeItemError`; `resolve_target` and `ItemRef::as_review_target` are removed; `registered_worktree_for(root, &item)` becomes `registered_worktree(root, key)`, with the key from `rdm_core::worktree::review_worktree_item`; and `prune` takes an `is_done` predicate in place of a store and project (rdm passes the new `rdm_core::worktree::item_is_done`). `CommitCandidate`, `CommitLookup` and `resolve_commit_in_candidates` are generic over the repository-role type (`rdm_ext_reviews::model::CommitRepo` in rdm's callers). No command's behaviour or output changes.
- **`rdm link check` verifies code and commit links through the read-only source port**; a trailing-slash directory link whose first entry is a submodule (`rdm:src/vendor/`) now reports missing. `rdm backlinks` and rdm-server's annotations resource now report a path with an empty or `.` segment (`src//lib.rs`, `src/./lib.rs`) that nothing annotates as not found, where they returned an empty list. Likewise, `rdm backlinks`, the annotations resource and `rdm review comment --path` now report a directory or submodule spelled with an empty or `.` segment or a trailing slash (`src//dir`, `src/./dir`, `vendor//lib`, `vendor/lib/`) as not found, where they reported it as a directory or submodule; the exit code is unchanged. `rdm review comment --path` now refuses a missing path that contains a glob character (`nope*.rs`) as a missing path, where it reported the quote not found. A path that still begins with `./` after intake strips one (typed `././x`), given from a subdirectory, is now classified from that directory, where its content was already read. See `docs/link-grammar.md` § "`rdm link check`".

### Removed

- **Breaking for direct `rdm-core` and `rdm-store-git` library consumers: the CLI's status, commit and discard JSON types are gone.** `rdm_core::json::{StatusJson, CommitJson, DiscardJson, ChangesJson, FileChangeJson, FileChangeKindJson, MergeStateJson, SyncStatusJson}` and `rdm_store_git::{MergeState, StatusView}` are removed: `rdm status`, `rdm commit` and `rdm discard` are generated from the host's `repo.*` operations, whose outputs carry the same documents. A build of `rdm-cli` without the `git` feature no longer has `rdm session`: `rdm session id` there is a usage error (exit 2) where it used to exit 1.
- **Breaking for direct `rdm-core` and `rdm-ext-links` library consumers: the link text formatters are gone.** `rdm_core::display::{format_resolved, format_outgoing_links, format_backlinks, format_code_annotations, format_link_check_report}` and `rdm_ext_links::review_link::format_review_link` are removed; the link commands print through `rdm_ext_links::display::view`.
- **Breaking for direct `rdm-core` and `rdm-ext-roadmaps` library consumers: the listing text formatters are gone.** `rdm_core::describe::{format_entity_list, format_entity_list_md, format_entity_detail, format_entity_detail_md}`, `rdm_ext_roadmaps::tree::{format_tree, format_tree_md}` and `rdm_ext_roadmaps::display::{format_roadmap_list, format_roadmap_list_md}` are removed; `rdm describe`, `rdm tree` and `rdm list` print through `rdm_ext_projects::display::view` and `rdm_ext_roadmaps::display::view`.
- **Breaking for direct `rdm-ext-runs` library consumers: the run and cost text formatters are gone.** `rdm_ext_runs::display::{format_run_detail, format_run_detail_md, format_run_list, format_run_list_md}` and the `rdm_ext_runs::render` module are removed; the run and cost commands print through `rdm_ext_runs::display::view`.
- **Breaking for direct `rdm-ext-worktrees` library consumers: the worktree and verify text formatters are gone.** `rdm_ext_worktrees::display::{added, list, current, removed, pruned}` and `rdm_ext_worktrees::verify::render` are removed; the worktree and verify commands print through `rdm_ext_worktrees::display::view`.
- **Breaking for direct `rdm-kernel` library consumers: the reference-respelling internals are crate-private.** `rdm_kernel::frontmatter::{reference_scalars, ReferenceScalar, ReferenceStyle, Sharing}` are no longer public; `rdm_kernel::migrate::respell` is the respelling they served.
- **Breaking for direct `rdm-kernel` library consumers: `UnknownKeys::entries` is crate-private.** A typed view writes its document through the new `Doc::from_view(declared, &unknown, body)`, which writes the entries of the keys it declares, then the keys it does not declare as they were read, then the body — what `rdm_core::document::Document::to_doc` now uses.

### Fixed

- **A trusted executable extension can no longer take over a built-in's operation.** An operation name now belongs to the first extension given that declares it — the kernel, then the built-ins, then trusted executables in name order — decided before requirements are resolved. Before, operations were claimed in registration order, so a trusted executable declaring, say, `task.list` whose name sorted before `tasks` took the operation and got the built-in refused. Now the executable is refused with `OperationConflict { op, owner }` (shown by `rdm op list` and `rdm ext doctor`), whether or not the owner itself registers, and an extension requiring it is refused as `RequirementRefused`. `rdm-host` library: `RefusalReason::OperationConflict`'s `owner` is the extension given first that declares the operation, and its message says so.
- **A task, plan or phase whose slug ends in `.md` lists again.** `rdm task create x.md` stores the task as `tasks/x.md.md`, but listing trimmed every trailing `.md` off the file name and then looked for task `x`, so `rdm task list` — and every other command that reads the project's tasks — failed with `task not found: x`. Such a document now lists, and resolves, under its real slug `x.md`. The same held for a plan in `rdm plan list`, and for a phase (`rdm phase create x.md` stores `phase-<n>-x.md.md`) in `rdm phase list`, `rdm roadmap show` and `rdm phase show <number>` on its roadmap.
- **An extension operation's error names its cause again.** When `rdm phase update` or `rdm task update` (or any command or `rdm op call` that reaches an extension operation) failed on an underlying error, the error printed only its outer message — `failed to resolve path: /wt/alpha` — and dropped the cause, as it did not before those commands moved onto the extension host. It now prints the whole chain again: `failed to resolve path: /wt/alpha: permission denied`. Library consumers: `rdm_extkit::Kit::core` and `ExtensionError::from(&rdm_host::Error)` now carry the error's source chain in `message` (a cause the message already ends with is not repeated), and the new `rdm_host::ExtensionError::from_error(code, err, class)` builds such an error from any `std::error::Error`. Codes, classes and the wire shape are unchanged.
- **`roadmap` is never a phase.** `rdm:phase/<roadmap>/roadmap` (and `phase-<n>-roadmap`) no longer resolves to the roadmap's own `roadmap.md`: `rdm link check` reports it broken, and `rdm phase show`/`update`/`remove roadmap` report `phase not found` instead of a frontmatter parse error or a misleading `roadmap not found`.
- **`rdm roadmap split` no longer renames the phases that stay in the source roadmap.** It renumbers them in place — a phase whose number does not change is not written at all — so links and reviews pointing at them keep resolving. Extracted phases keep their file names in the new roadmap (a multi-hyphen stem such as `a-b-c` is no longer truncated); a reference to an extracted phase under its old roadmap is not rewritten.
- **The Codex estimate runtime accepts bare phase stems.** It refused a roadmap's whole phase list as `invalid phase list` when any stem lacked the `phase-` prefix; a stem now only has to start with a letter or digit and hold letters, digits, `.`, `_` and `-`.

## [0.25.0] - 2026-12-10

### Fixed

- **rdm keeps frontmatter keys it does not know.** A roadmap, phase, task, plan, review, run or project file carrying a top-level key rdm does not declare (another tool's annotation, a future rdm field) used to lose it on the next rdm write. The key is now written back with its value exactly as written (`1.10`, `0123456`, `[x, y]`, a nested mapping) after rdm's own keys, in its original order. A file's first write moves such keys once; later writes leave them alone. Comments are still dropped, and so are unknown keys nested inside a review comment or run unit. A value that aliases a YAML anchor on one of rdm's own keys makes the write fail with a message saying how to fix it. A frontmatter indented as a whole is written at column 0, each kept entry shifted left by that indentation, so a block scalar's value and explicit indentation indicator read back the same. `rdm promote` carries a task's unknown keys onto the new roadmap's first phase, except any a phase declares itself; if a carried key aliases an anchor on one of those, the promote fails before writing anything. Library: `Document` gains a public `unknown: UnknownKeys` field (struct literals must set it, `UnknownKeys::default()` for a new document), and `Document::parse` requires the new `DeclaredKeys` trait, implemented for every frontmatter type. See `docs/file-formats.md` § "Keys rdm does not declare".
- **A quoted frontmatter value continued on a line indented less than its key loads again**, as it did before rdm moved to its current YAML reader, which had rejected it as `invalid indentation in multiline quoted scalar`. A quote left open is now reported as `unclosed quote` at the line and column of the quote that opens it, instead of at the line after it. The YAML reader, serde-saphyr, moves to 2.2.0.
- **`rdm-measure scbench run` and `ladder` stop cleanly on Ctrl-C, SIGTERM or SIGHUP** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). Stopping a run used to leave SlopCodeBench's worker processes and its agent container running, and the agent inside the container kept calling the model. Each `slop-code` command now runs in its own process group with `TMPDIR` at a fresh scratch directory. On a signal the runner forwards it to that group, kills the group after a grace period (10 s by default; the new `--stop-grace-secs N` changes it), and removes the Docker containers that mount the scratch directory, which are the ones this run started and never another run's. It then scrubs the credential from the unit's output and exits 1 naming the arm, seed, step and problems. The run record marks the unit `interrupted`, and `scbench report` lists it as `not finished: interrupted by <SIG> during <step>`. `bench/scbench/run.sh` now builds `rdm-measure`, reads the secret with `op read` and `exec`s the binary, so a signal sent to it reaches the runner; it no longer uses `op run`, whose live-output masking it loses. See `bench/scbench/README.md` § "Stopping a run".
- **The SlopCodeBench rdm arms no longer lose a checkpoint when Claude Code's print mode stops their background work** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). Under `claude --print`, Claude Code stops background subagents and Workflows 10 minutes after the last turn, so every full-lane checkpoint of the first smoke run ended with its phase `in-progress` and nothing landed. The rdm image's wrapper `claude-rdm` now raises that ceiling for the rdm arms to 2 h (`CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`, only when unset). After every `claude` exit it reads the checkpoint's phase through `rdm phase list`; until the phase is `done`, `blocked` or `wont-fix` it resumes the same session with `claude --continue`, the original arguments and a fixed continuation prompt, up to `RDM_RESUME_MAX` times (default 6, `0` disables), and exports the plan repo after every exit. It exits with the last `claude`'s status. The rdm agent config's `env` gains `RDM_ROADMAP`. `scbench report`'s token figures now come from the final `result` event's `modelUsage` in each checkpoint's `agent/stdout.jsonl`, in every arm, where SlopCodeBench recorded only the last turn's main-thread usage; cost and steps stay SlopCodeBench's and already cover every resume. The rdm image must be rebuilt (`scbench image build`) before the next rdm-arm run. See `docs/scbench-benchmark.md` § "Headless resumes in the rdm arms".

### Security

- **The `rdm` binary bundles serde_json 1.0.157, past three RustSec advisories.** serde_json moves from 1.0.154 to 1.0.157, fixing RUSTSEC-2026-0649 (deserializing a `RawValue` from a map skipped JSON validation), RUSTSEC-2026-0650 (parsing a `Value` from untrusted input could overflow the stack) and RUSTSEC-2026-0659 (`bool` map-key deserialization could produce a non-UTF-8 error message).
- **The lockfile moves url from 2.5.8 to 2.5.9 (with form_urlencoded 1.2.3), past RUSTSEC-2026-0592** (stack overflow in `Url::origin()` on nested `blob:` URLs). url is only a test-time dependency, reached through `rdm-server`'s dev-dependencies, so it does not reach the shipped `rdm` binary and this changes nothing for users of it.
- **`rdm-measure scbench run`, `ladder` and `image build` scrub the provider's credential from the run output** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). SlopCodeBench logs the whole `docker exec` command line, `--env CLAUDE_CODE_OAUTH_TOKEN=<value>` included, into each problem's `infer.log`, so every run left a plain-text copy of the token under `runs/`. After every `slop-code` call (`run`, `eval`, `docker build-agent`), including a failed one, the runner now rewrites every regular file under that call's directory, replacing each occurrence of the credential's value with `***redacted***`: gzip files are decoded, scrubbed and re-encoded, and tar archives are masked at the value's length so they still extract. An unset or empty credential changes nothing, the run's exit status and errors are unchanged, and a file that cannot be rewritten is named on stderr. `bench/scbench/run.sh` and `bench/scbench/README.md` no longer claim the token never reaches disk. See `bench/scbench/README.md` § "Credential scrub".

### Added

- **`rdm migrate links` respells a whole plan repo's references as `rdm:` links in one changeset.** It rewrites every bare entry of roadmap `phases` and `dependencies` (archived roadmaps included), plan `implements` and `supersedes`, and review `implements`, across every project; it takes no `--project`. Only those values change: key order, the quoting of other values, comments, unknown keys, line endings and bodies are kept byte for byte, and a respelled entry keeps its own quote style, except that a value holding a line break or another character YAML cannot write raw (a control character, DEL, NEL, U+2028/U+2029, a byte-order mark) is written double-quoted with YAML escapes (`\n`, `\t`, `\xNN`, `\uNNNN`, ...), so it reads back unchanged. A tagged entry keeps its tag and a one-line block-scalar entry keeps its indicator and indentation. Entries no link can spell, entries already written as `rdm:` links, and a field left null (`dependencies: null`, `~` or empty) are left as written, so running it again stages nothing. A bare entry whose value is shared through YAML anchors — one that defines an anchor or sits in an anchored list, or one that is an alias — is left as written too, since respelling it would change its aliases (keys rdm does not know included), and every such entry (and a multi-line block-scalar entry) is reported for a hand edit, by path, field, value and reason, in every run, dry or not; with nothing else to do the report reads `No bare references to migrate; N left as written:`. When it respells a roadmap it raises `min_rdm_version` in `rdm.toml` as a roadmap write does, once, in the same changeset, and it is refused with nothing written if `rdm.toml` is not valid TOML. `--dry-run` lists each document and the fields it would respell (`--format json` too: `dry_run`, `documents[]` with `path`/`project`/`kind`/`id`/`fields`, `min_rdm_version`, `skipped[]` with `path`/`project`/`kind`/`id`/`field`/`value`/`reason` — `anchored`, `alias` or `multi-line-block`) and stages nothing. A review's `target` and comment `document` and a run record's references are not respelled. Library: `rdm_core::ops::migrate::{plan_link_migration, migrate_links, LinkMigration, MigratedDocument, MigratedKind, SkippedReference, SkipReason}` and `rdm_core::json::{MigrateLinksJson, MigratedDocumentJson, SkippedReferenceJson}` are new. See `docs/file-formats.md` § "`roadmap.md`".
- **A plan repo can require a minimum rdm version.** `min_rdm_version = "X.Y.Z"` in `rdm.toml` makes every older rdm refuse every command on that repo (and `rdm-server` refuse to start), with an error naming the required version, instead of misreading or rewriting files in a format it does not understand. A malformed value is refused rather than ignored; `rdm config set min_rdm_version` also refuses a version newer than the running rdm, writing nothing, so it cannot lock you out. A repo without the key behaves as before. Releases before this one ignore the key. rdm now raises the key itself when it writes roadmap `phases` and `dependencies` as `rdm:` links (see Changed), so a repo using links locks out guarded binaries that would read those links as missing slugs. Library: `Error` gains `RepoRequiresNewerRdm`, `Config` gains `min_rdm_version`, and `rdm_core::root::ensure_supported_repo` / `rdm_core::config::check_min_rdm_version` are new. See `docs/file-formats.md` § "Minimum rdm version".
- **scbench variants can set the arm's `[models]` table** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). Any `[[arm]]` of `bench/scbench/manifest.toml` on the rdm image (`image = "rdm"`) may carry a `models` table (one on a stock-image arm is refused when the manifest loads, since only the rdm wrapper writes it), which the wrapper writes into the arm plan repo's `rdm.toml` as its `[models]` section, so an arm can run a whole model policy (`plan_floor`, `escalation`, `presets`, `providers`, ...) that no `rdm config set` key reaches. A variant's table deep-merges over its base's. The table is validated strictly when the manifest loads, before anything runs, through rdm-core's own config types: anything rdm's config parser rejects, any key rdm does not read (named by its full path, e.g. `models.plan_flor`), and a `preset` that is neither built in nor defined by the table are refused, so a typo never silently runs the default policy. A sweep may target a key inside the table (`sweep = { setting = "models.plan_floor", values = ["small", "large"] }`). The runner passes the table to the container as a `[models]` TOML document in the new `RDM_SCBENCH_MODELS` env var, and the wrapper appends it to `rdm.toml` right after `rdm init`, before any `rdm config set`, so the plan repo's first commit holds it; the dry-run plan and the run record carry it in each arm's `overrides`. The rdm image must be rebuilt (`scbench image build`) before the first such run, because the wrapper changed. See `bench/scbench/README.md` § "Variants and sweeps".
- **Gateway model ids reach Agent-dispatched roles through generated agent definitions.** Claude Code's `Agent` tool accepts only the `opus`, `sonnet`, `haiku` and `fable` aliases as a per-call model, so a planner or implementer on any other id needs a custom agent definition whose `model:` frontmatter carries it. `rdm model resolve --format json` now reports an `agent` field on the `claude` host: `rdm-effort-<effort>` for an alias model, else `rdm-m-<slug>-<hash8>-<effort>`, a name determined by the model id and effort alone (absent on `codex` and for an unset `review-find-cross`). `rdm agent-config claude --skills --out <dir>` also writes one `rdm-m-*` definition into `<dir>/.claude/agents/` for every (non-alias model, effort) pair the plan repo's `[models]` policy can resolve to, across every step, tier, item tier, preset and escalation rung up to the cap, each with `model:` and `effort:` frontmatter and the `rdm-effort-*` body. The default policy uses only aliases and generates none. A new `rdm agent-config claude --agents --out <dir>` writes only those definitions, for plugin installs, which never run `--skills`. Re-run either after changing `[models]`. Both now load `[models]` strictly, as `rdm model` does, so an invalid `rdm.toml` at the resolved root fails these emits instead of being ignored. The plugin tree is unchanged. See `docs/model-profiles.md` § "Agent definitions for non-alias models".
- **The review engine can run an additive cross-provider finder pass.** `rdm-wf-review-refute-fix` takes optional `crossFindModel`/`crossFindEffort` args (the `rdm model resolve review-find-cross` profile); with a non-blank model it runs one extra finder per selected dimension on that model, and its findings go through the same consolidate, refute and filter path as every other finding, so none bypasses the refuter. The pass is never retried by the pipeline and never gates: a cross finder that returns nothing is recorded in the OUTCOME's `reviewCoverage.cross` (`model`, `selected`, `ran`, `failed`) and named in the summary as ` [cross finder failed: <dims>]`, but it does not block automatic approval or count toward the every-dimension-failed error. Surviving cross findings carry `crossFind: true`. Without `crossFindModel` the engine dispatches exactly the agents it did before.
- **The model policy gains a cross-provider finder step, provider labels, and a refuter that is never weaker than the implementer.** `rdm model resolve` accepts a new `review-find-cross` step, which is on only when a model is configured for it — `[models.cross_find]` (`model`, optional `effort`; host-agnostic, so its effort must be valid on every host) or a preset `steps.review-find-cross` override (which does not inherit `review-find`'s) — and runs at `review-find`'s resolved tier with the override's effort, else that tier's. Unset, `--format json` reports `"model": null, "effort": null, "provider": null` and the text form prints nothing on stdout (a note on stderr, exit 0). Every resolved profile now carries a `provider` label from a new `[models.providers]` model-id-prefix map (longest prefix wins; an unmapped id reports the full model id; an empty label fails at load). `rdm model resolve review-verify --item-tier <T>` clamps the refuter's tier up to at least the implementer's for that item (`max(resolve_tier(review-verify, hint), resolve_tier(implement, T))`), so a frontier item gets a frontier refuter; preset role overrides apply after the clamp and sit outside it; `--item-tier` on any other step fails with `--item-tier applies only to review-verify, not '<step>'`. `rdm model show` lists `review-find-cross` as a ninth step. **Release note: `rdm model resolve --format json` objects and `rdm model show` `steps` entries gain a `provider` field, and their `model`/`effort` may be `null` — only for an unset `review-find-cross`.** Library: `DispatchStep::ReviewFindCross`; `ModelPolicy::resolve` now returns `Option<&Profile>` (`None` only for an unset cross step); `ResolveRequest`, `ModelPolicy::resolve_request` (the one request entry point, replacing the unreleased `resolve_escalated`), `ModelPolicy::provider`, `ResolvedProfile::provider`, `ModelsConfig::{cross_find, providers}`, `StepProfilesConfig::review_find_cross` and `Error::ItemTierNotApplicable` are new. See `docs/model-profiles.md` §§ "Cross-provider finder", "Provider labels" and "Refuter clamp".
- **Run records can carry the profile each round of a unit ran on.** The new `rdm run round <id> --step <step> --model <id> --effort <effort> --round <n> [--provider <label>]` appends a round entry to the run's open unit: the dispatch step (as `rdm model resolve` accepts it), the model id rdm *requested* (never the transcript's `message.model`), the effort, the round number (0 for the unit's initial resolution of a step, higher for revise/rework rounds) and an optional provider. `rdm run show` lists each unit's entries beneath it, and `--format json` gives every unit a `rounds` array (always present, empty when the unit has none). It is refused on a closed or abandoned run, when no unit is open, for an empty `--model`, and for an unknown `--step` or `--effort`. rdm attaches no meaning to an entry — comparing rounds is the reader's job — and a run with no entries is written exactly as before, so older run files load unchanged. **Release note: an older rdm binary that rewrites a run (for example its `rdm run unit-end` or `rdm run close`) drops the run's round entries**, until unknown frontmatter is preserved (rdm:roadmap/plan-repo-format-foundations phase 1). Library: `model::RunRound`, `RunUnit::rounds`, `ops::runs::{RecordRound, record_round}`, `json::RunRoundJson` (and `RunUnitJson::rounds`) and `Error::RunRoundModelEmpty` are new; `Error::RunNoOpenUnit`'s message now reads "has no open unit". See `docs/file-formats.md` § "Round entries".
- **Plan-revise and code-rework rounds can escalate to a stronger model profile, and the plan floor is configurable.** `rdm model resolve` accepts two new steps, `plan-revise` and `implement-rework`, which start from the `plan`/`implement` profile and climb an escalation ladder: `--prior-escalations <n>` (earlier escalating rounds) plus `--blocking-finding` / `--verify-failed` (this round's external signals; both in one round count once) give the escalation count; each rung raises effort one level, and at the cap (`[models.escalation] cap`, default `xhigh`, so nothing escalates to `max` unless configured; clamped to `xhigh` on `codex`) the next rung moves to the next tier without lowering effort, stopping at frontier. `--format json` reports the count as `escalations`. Passing an escalation to any other step fails with `step '<step>' does not escalate`. `[models] plan_floor` (default `medium`) replaces the built-in planner floor, so planning below medium is an explicit opt-in. `[models.steps]` and presets accept the two new step keys; `rdm model show` lists them and the plan floor and escalation cap. Library: `rdm_core::model_policy::PLAN_FLOOR` is replaced by `DEFAULT_PLAN_FLOOR`, `DispatchStep::floor` takes the plan floor, and `ModelPolicy::resolve_request` / `Escalation` / `ResolvedProfile` / `Error::StepDoesNotEscalate` are new. See `docs/model-profiles.md` § "Escalating steps".
- **`rdm-measure mine-estimate-corpus` and `rdm-measure estimate-eval prompts|rate|score` evaluate the difficulty estimator against how phases actually turned out** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). The miner reads finished phases and tasks through rdm's revision history, plans, reviews and runs into a frozen corpus of pre-dispatch bodies and outcomes; `prompts` builds each prompt with the real `buildEstimatorPrompt`, `rate` pipes it blind into a rater command you name (the only step that spends), and `score` reports per-era Spearman correlation with the rework/escalation burden and the misrated items. The baseline of the current prompt is in `docs/estimator-history-eval.md`.
- **`rdm phase history` and `rdm task history` list every committed revision of an item.** One line per revision, oldest first: short sha, commit date, the status and difficulty the item had at that revision, and the commit summary; `--format json` gives each revision's full frontmatter and body. A revision whose stored text no longer parses is listed as unparseable instead of failing the command. Renames are not followed; an archived roadmap's phases, named by stem or number, include their history from before the archive. An unknown task slug is an error that points at `rdm task list --status all`, not an empty history. In rdm-core this is `VersionedStore::revisions_of` and `ops::history::{phase_history, task_history}`.
- **`rdm-measure scbench report` prices quality lift against a baseline arm and splits each rdm arm's cost by lane stage** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). The report moves to schema 3. New `--lift-against ARM` (default `just-solve`; unlike `--baseline`, it names an arm of the same run) sets every other arm against that arm on the hidden-test pass rate, application `cc_mean`, `cc_high_count`, nesting depth and `lint_per_loc`, and SCBench's whole-snapshot erosion, clone percentage and verbosity. For each it gives the lift (turned so positive is better) with its seed-bootstrap interval and seed counts, the extra cost per checkpoint with its interval, and the cost per unit of lift, which is withheld, with the reason, when the lift's interval includes 0, lies below 0, or either side has fewer than 2 seeds. A named arm the run lacks is an error; a missing default leaves `cost_per_lift` `null`. New metrics: `app_`/`tests_`/snapshot `cc_mean` and `lint_per_loc` (per SCBench's own definitions), `scb_erosion_*`, `scb_verbosity_*` and `scb_cloned_pct_*` (read from the unit's `checkpoint_results.jsonl`, labelled as including tests), and `cost_per_checkpoint_usd`. For rdm arms, each checkpoint's recorded cost and tokens are split into planning, plan review, implementation, verification, code review, triage, other and unattributed, from the Claude trace files SCBench copies into the checkpoint, by one documented rule over the dispatch lane's `Agent`, `Workflow`, `Bash` and `Skill` calls, priced from the run's model file; whatever the rule cannot place, untraced models included, is reported as unattributed so the stages sum to the recorded totals. The trace tree is read through `rdm-core`'s transcript reader, so its session layout, `requestId` dedupe and token classes are the ones `rdm cost` uses; for it `rdm-core` gains `transcript::list_sessions` (every session of a projects tree), `SourceReport::anchor_tool_use_id` (the main-thread `tool_use` a subagent is anchored to) and `RequestUsage::tool_uses` (a request's `tool_use` blocks across its lines). See `bench/scbench/README.md` § "Cost per lift and cost by lane stage".
- **The SlopCodeBench rdm arms get a bench-set verify gate, and a `just-solve-lint` control** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). The bench never set `dispatch.verify`, so each rdm arm's gate was whatever command the agent chose, and none ran a linter. The manifest's `[rdm]` table gains a required `verify`, a non-empty single-line command; the committed one is the project's tests plus ruff's default rules, `(/workspace/.venv/bin/python -m pytest -q || [ $? -eq 5 ]) && uvx ruff@0.14.1 check --no-cache`, and deliberately not SlopCodeBench's own `RUFF_CODES`, so the grader's rules stay hidden from every arm. The rdm agent config passes it as `RDM_SCBENCH_VERIFY`, and the wrapper `claude-rdm`, on its first call in a container, runs `rdm config set dispatch.verify` with it after `rdm init` and commits the plan repo. Manifest-rendered prompts gain the `@RDM_VERIFY@` placeholder: the `tracked`, `planned` and `full-lane` prompts write it under `## Checks` and no longer have the agent set `dispatch.verify` itself. The new `just-solve-lint` control (`bench/scbench/prompts/just-solve-lint.jinja`, stock image) is `just-solve` with the same command named as the check to run before finishing. The dry-run plan and the run record carry each arm's `verify` (`null` for an upstream-prompt control); older records still load. The rdm image must be rebuilt (`scbench image build`) before the next rdm-arm run. See `bench/scbench/ladder.md` § "The verify gate".
- **`rdm-measure scbench report` reports application code and agent-written tests separately, with hidden regression outcomes beside them** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). SlopCodeBench scores every file in a checkpoint snapshot, tests the agent wrote included, so arms that write tests and arms that do not were compared on different bodies of code. The report (now schema 2) reads each checkpoint's `quality_analysis/files.jsonl` and `symbols.jsonl` and recomputes the erosion metrics with SlopCodeBench's own rules for two sets split by one documented test-file rule (a `tests`/`test` directory, `test_*.py`, `*_test.py`, `conftest.py`): application code (`app_*`, the headline `## Application code` section) and tests (`tests_*`, context only: test lines, test files, test-to-code ratio, and lint, complexity, nesting and MI over the tests alone). It adds `regression_pass_rate`, `regressions` and `regressions_persisting` and per-checkpoint regression passed/total and new/open regressions; a hidden regression test that fails after passing counts once, not again for each checkpoint it keeps failing. The old erosion keys (`<metric>_final`, `<metric>_change`) keep their meaning as SlopCodeBench's whole-snapshot figures, now marked `scope: "snapshot"` and labelled "SCBench snapshot, includes tests", so old and new reports still compare on them. Checkpoints without the per-file rows report no split, and a baseline saved before the split loads, compares on the snapshot rows and is noted as predating it. See `bench/scbench/README.md` § "Application code, tests and regressions".
- **`rdm-measure scbench run` and `ladder` take `--problems NAME[,NAME...]` to run a subset of the manifest's problems** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). It is repeatable and comma-separated, and the names must come from the manifest's `[problems] subset`: an unknown or empty selection is refused, naming the subset's problems, before anything is read or spawned, before the ladder's preflight and before `--out` is created. The run then behaves as if the subset (and its `checkpoints`) held only those problems: each unit's `run.yaml`, the `--dry-run` projection and the ladder's projected run count, the rdm arms' plan-repo copies and lane classification, and the run record's `manifest` are all narrowed, and the record carries the selection as `problems_filter` (`null` without the flag). `scbench report` over such a run reports only the problems that ran, with no missing-checkpoint, lane-failure or per-checkpoint rows for the others; the report gains `problems` and `problems_filter` and names the problems in its markdown header. A baseline comparison flags a differing problem set as not comparable. A cheap plumbing check is `scbench run --arms just-solve --problems xjq`. See `bench/scbench/README.md` § "Running".
- **SlopCodeBench manifest arms can declare ablation variants and one-setting sweeps** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). An `[[arm]]` with `base = "<plain arm>"` copies that arm and overrides only its rdm `config` (`max_refutations`, `dispatch.verify`), its `dispatch` flags (`max_plan_revise`, `max_code_rework`, `max_refutations`, `models`) and its limits; `sweep = { setting, values }` generates one such arm per value, named `<name or base>.<leaf>-<value>` (for example `full-lane.max_refutations-0`). Unknown bases, variants of variants, unsupported keys or settings, empty sweeps and colliding generated names are refused with the offending name. Config overrides reach the container's plan repo through a new `RDM_SCBENCH_CONFIG` variable that the wrapper `claude-rdm` applies with `rdm config set` before the plan repo's first commit; dispatch flags are rendered into a new `@RDM_DISPATCH_FLAGS@` placeholder, which `full-lane.jinja` and `planned.jinja` now carry, and an arm whose prompt lacks it is refused before anything runs. The dry-run plan and the run record carry each arm's `base` and resolved `overrides`, and each rdm checkpoint's `lane` entry gains `rdm_config`, the config its exported plan repo resolved to with each key's source. Arm names now match `[A-Za-z0-9_.-]+` without a leading `.`. The committed ladder declares no variant. The rdm image must be rebuilt (`scbench image build`) before the next rdm-arm run. See `bench/scbench/README.md` § "Variants and sweeps".

- **`rdm-measure scbench run` drives SlopCodeBench from a pinned manifest** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). `bench/scbench/manifest.toml` pins the SlopCodeBench and `scb-problems` commits, the provider (`claude_code_oauth`), the model (Claude Opus 5.5), the thinking level, the Claude Code version, a two-problem subset and upstream's control arms `just-solve` and `anti_slop`. `bench/scbench/models/opus-5.5.yaml` defines Opus 5.5 for SCBench, which has no entry for it, and the runner copies it into the pinned checkout's `configs/models/`. For each arm, in order, the runner writes the `slop-code` run and agent configs from the manifest alone, then runs one `uv run slop-code run --no-evaluate` and one `uv run slop-code eval`. It stops with a non-zero exit naming the arm when a step fails, and refuses a non-empty `--out`. The run record `<out>/rdm-scbench-run.json` holds the manifest pins, the rdm SHA, the observed `uv`, Docker and `claude` versions, the installed model file's SHA-256 and every command spawned. COST WARNING: without `--dry-run` it runs paid Claude Code agents in Docker (arms × problems × checkpoints); `--dry-run` prints the plan and spawns nothing. See `bench/scbench/README.md`.
- **`rdm-measure scbench image build` and `check` build and smoke-check an rdm-equipped SlopCodeBench agent image** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). A manifest arm runs in it with `image = "rdm"`, which needs the manifest's new `[rdm]` table (`plan_root`, `project`). `image build` refuses a dirty checkout, builds the payload image `rdm-scbench-payload:<HEAD>` from the checkout under test (a Linux `rdm` built in a Docker stage, the checkout's `plugins/rdm`, and HEAD as the `org.rdm.scbench.rdm-sha` label and `/opt/rdm/RDM_SHA`), then has SlopCodeBench build the agent image from `bench/scbench/agent/docker.j2`. `image check` fails, naming each mismatch, when the image's recorded SHA is not HEAD, `rdm --version` fails, or Claude Code's listing of the plugin lacks one of `plugins/rdm`'s skills. An rdm arm's agent config runs a wrapper that initializes a fresh plan repo per problem at `plan_root`, loads the plugin with `--plugin-dir`, and names its image after the rdm SHA, so it never reuses the stock image. `scbench run` refuses a `plan_root` inside SlopCodeBench's graded directory and records that directory per rdm arm, so plan-repo files never count toward the metrics. Neither subcommand makes a paid call; `build` runs a release build of rdm and SlopCodeBench's base image. See `bench/scbench/README.md` § "rdm-equipped image".
- **`rdm-measure scbench run` gains the full rdm lane arm, `full-lane`** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). Its prompt, `bench/scbench/prompts/full-lane.jinja`, turns each SlopCodeBench problem into one roadmap and each checkpoint into one phase. The first checkpoint creates the roadmap and phase 1, and each continuation appends the next phase. The agent drives every phase through the shipped plugin's `rdm:dispatch-phase` and lands it with `rdm:land` on the primary checkout that SlopCodeBench grades. The manifest gains arm-level `step_limit`, `cost_limit` and `net_cost_limit`, which override `[agent]`'s for that arm. It also gains `prompt_from = "manifest"`, which reads an arm's prompt from beside the manifest and writes it, rendered, to `<out>/<arm>/prompt.jinja`. Existing manifests parse and run unchanged. In the rdm-equipped image, the wrapper exports the plan repo after every agent call into SlopCodeBench's Claude trace directory. After an rdm arm's run, the runner extracts each checkpoint's latest export to `<out>/<arm>/plan-repos/<problem>/<checkpoint>/`, next to SlopCodeBench's output. It then classifies each checkpoint in the run record's `lane`: `landed` when its phase reached `done`, or a lane failure with a reason (`parked`, `escalated`, `phase-missing`, `unfinished`, `abandoned`, `plan-repo-missing` or `plan-repo-unreadable`). That lets the report separate "the lane produced worse code" from "the lane did not finish". Nothing here runs the arm. See `bench/scbench/README.md` § "Full-lane arm".
- **The SlopCodeBench manifest's arms become an ablation ladder, with two intermediate rdm rungs and two more upstream controls** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). The ladder lets a result attribute the full lane's effect to tracking, to planning with plan review, or to the rest of the lane. `plan_first` and `plan-and-test` are the pinned SlopCodeBench's own planning prompts, run as controls. The `tracked` rung (`bench/scbench/prompts/tracked.jinja`) makes each checkpoint one phase, as `full-lane` does, then has the agent implement it directly on `main` and mark it `done`. The `planned` rung (`bench/scbench/prompts/planned.jinja`) first runs `rdm:dispatch-phase --plan-only`, then has the agent implement the approved plan directly on `main` and mark the phase `done`. Both rungs share `full-lane`'s setup and limits. Every arm now carries a `group`, `rdm` or `control`, which the report compares by. It defaults from `image`, so existing manifests parse unchanged, and `group = "rdm"` on a stock-image arm is refused. The dry-run plan and the run record carry each arm's resolved `group`. `bench/scbench/ladder.md` lists every rung, the shipped entrypoints it uses, what each comparison attributes, and every dropped rung with its reason. Nothing here runs an arm.
- **`rdm-measure scbench run` runs the SlopCodeBench arms over several seeds, and selects arms by name** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). `--seeds N` runs every selected arm with SlopCodeBench seeds 1 to N (default 1), seed-major, so an interrupted run's finished seeds cover every arm. `--arms NAME[,NAME...]` runs only those arms, always in manifest order; an unknown name is refused before anything runs. Each unit writes `<out>/<arm>/seed-<n>/run.yaml` and lands SlopCodeBench's output in `<out>/<arm>/seed-<n>/output`, and the seed reaches SlopCodeBench as `slop-code --seed <n> run` / `eval`. The manifest gains a required `[problems] checkpoints` map (each subset problem's checkpoint count, pinned with `problems.sha`), and `--dry-run` prints the projected run count from it (`sessions` = arms × seeds × problems, `checkpoint_runs` = arms × seeds × checkpoints). The run record moves to `schema: 2`: it carries `seeds` and `selected_arms`, and one arm entry per arm and seed with its `seed` and `finished` time (`null` until that unit's eval succeeds). A failure names the unit: `arm <name> seed <n>: <run|eval> exited <code>`. COST WARNING: cost scales with arms × seeds × problems × checkpoints. See `bench/scbench/README.md`.
- **`rdm-measure scbench report` reports a SlopCodeBench run per arm with seed-bootstrap confidence intervals, rdm-vs-control deltas and baselines** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). It reads a run's record and each finished unit's SlopCodeBench checkpoint outputs and makes no call. Per arm it shows the checkpoint pass rate (under the manifest's pass policy, with an infrastructure failure or a missing evaluation counted as not passed), the erosion metrics (`cc_max`, `cc_high_count`, mean maintainability index, nesting depth, lint errors, `single_use_functions`, `trivial_wrappers`, with SLOC as context) at the last checkpoint and their change across checkpoints, each of them per checkpoint with its change from the previous checkpoint, cost, tokens, agent wall-clock and the lane-failure count with its reasons. Every figure carries a 95% percentile bootstrap interval over seeds (none with a single seed), drawn from a per-statistic seeded generator, so the report is byte-identical across runs. Every `rdm` arm is set against every `control` arm with an unpaired bootstrap interval on each difference. It writes `rdm-scbench-report.json` and `rdm-scbench-report.md` beside the run record and prints either. A unit that never finished is listed as skipped, and a run record from before seeds is still read. `--save-baseline <name>` writes `bench/scbench/baselines/<name>.json` with the five pins (rdm, SlopCodeBench and `scb-problems` SHAs, model, Claude Code version), refusing a missing pin or an existing name; `--baseline <name>` renders the run beside it and flags any differing non-rdm pin. Nothing gates on the report. See `bench/scbench/README.md` § "Reporting a run".
- **`rdm-measure scbench ladder` is the one command that runs the SlopCodeBench benchmark: a preflight, every manifest arm over the given seeds, then the report** (repository-only `rdm-devtools` tooling; nothing is added to the shipped `rdm` binary). `--seeds N` is required. The preflight stops the ladder with `error: ladder preflight: ...` before any `slop-code` command runs and before `--out` is created, when the provider's credential variable is unset (`CLAUDE_CODE_OAUTH_TOKEN` for `claude_code_oauth`, `ANTHROPIC_API_KEY` for `anthropic`; only whether it is set is read), `uv` is missing, the Docker daemon is not reachable, or, when an arm runs in the rdm image, `scbench image check` fails. A run that fails part-way names the unit and points at `scbench report --run`, which reports the units that finished. `--baseline <name>` passes through to the report. `--dry-run` prints the projected run count (for the committed manifest at 3 seeds, 231 checkpoint runs in 42 problem sessions), the preflight it would run and the run plan, and spawns and creates nothing. COST WARNING: without `--dry-run` the ladder runs paid Claude Code agents in Docker for every arm. The new guide `docs/scbench-benchmark.md` covers the prerequisites, how cost scales with the run count, triggering the ladder on the roadmap branch, reading the report, and recording and comparing a baseline.

### Changed

- **Roadmaps write their `phases` and `dependencies` as `rdm:` links.** Every rdm write of a roadmap now spells each phase as `rdm:phase/<roadmap>/<stem>` and each dependency as `rdm:roadmap/<slug>`. Bare stems and slugs, as earlier rdm wrote them, still read — alone or mixed with links, in their order — and a bare entry becomes a link only when rdm next writes that roadmap; reading never rewrites a file. No command output changes in either spelling. The first roadmap write in a repo also raises `rdm.toml`'s `min_rdm_version` to the first release that reads links (`0.24.2`; a development build below it stamps its own version), editing only that value and staging it with the roadmap. Because a link-spelled roadmap needs that floor, a roadmap write in a repo whose `rdm.toml` is not valid TOML is now refused, writing nothing, with an error naming `rdm.toml`, saying why the roadmap write needs it, and telling you to fix its TOML syntax; other commands keep warning and falling back as before. Binaries built before this release lack the version guard and misread link-spelled roadmaps (dependencies look unmet, `roadmap deps` shows link text), so upgrade every rdm — including other checkouts and worktrees — that works on a shared plan repo. Library: `rdm_core::config` gains `LINKS_MIN_RDM_VERSION`, `links_min_rdm_version` and `raise_min_rdm_version`, and `Error` gains `LinksFloorConfigParse`, returned by every operation that writes a roadmap. See `docs/file-formats.md` § "`roadmap.md`" and § "Minimum rdm version".
- **The agent guide emitted by `rdm agent-config` and the Codex `rdm-land` skill no longer tell agents to write a `Done:` line or rely on the post-merge hook.** The `Done:` commit trailer is being retired. After landing work by hand, mark the item done explicitly: `rdm phase update <stem-or-number> --status done --commit <sha> --roadmap <slug>` for a phase, or `rdm task update <slug> --status done --commit <sha>` for a task. The autonomous lane's `rdm-land` already does this. The Codex `rdm-land` skill no longer calls `rdm hook done-line`; it verifies the landed commit is on the default branch and then runs the same `update --status done --commit` step.
- **The dispatch lane routes every role per round on `rdm model resolve`.** `rdm-dispatch-phase` now:
  - resolves `plan-revise` before each plan-revise round and `implement-rework` before each code-rework round, passing the escalation count and that round's blocking-finding / verify-failed signals, so a retry round after a blocking finding or failed verify gate runs on a stronger profile;
  - runs each plan-revise round's `rdm-revise` in a dispatched plan-reviser agent rather than in the main session;
  - records every role's initial profile as round 0 and each later round on the run (`rdm run round`, with `provider`);
  - resolves the refuter with `--item-tier`;
  - passes a configured `review-find-cross` to the code-review engine;
  - dispatches planner, implementer, plan-reviser and rework implementer through the `agent` definition `rdm model resolve` reports. A gateway id goes through its generated `rdm-m-*` definition with no per-call model, and a missing definition escalates instead of falling back to an alias.

  Re-run `rdm agent-config claude --skills` (or reinstall the plugin) to pick up the skill. See `docs/autonomous-loop.md`.

### Removed

- **The Emacs package no longer inserts or copies `Done:` lines.** The `Done:` commit trailer is being retired. `rdm-insert-done-line`, the magit commit-buffer offer (`rdm-git-commit-mode`, `rdm-git-commit-setup` on `git-commit-setup-hook`, `C-c C-x d` / evil `gd`), `rdm-view-copy-done-line` (`d`, evil `gd`), the embark action `rdm-item-copy-done-line` (`d`) and `rdm-copy-done-line` are removed, and `rdm-git.el` is gone. Remove `rdm-git` from any `require` list and any `SPC r d` binding. To mark an item done after landing by hand, use `rdm-dispatch`'s status suffixes, or `rdm phase update`/`rdm task update --status done --commit <sha>`.
- **The `Done:` hook machinery is gone: `rdm hook install`, `rdm hook post-merge`, `rdm hook post-commit` and `rdm hook done-line` are removed, along with `Done:`-line parsing.** A commit's `Done:` line no longer marks anything done. After landing by hand, run `rdm phase update <stem-or-number> --status done --commit <sha> --roadmap <slug>` or `rdm task update <slug> --status done --commit <sha>`. **To clean up:** an older rdm installed post-merge/post-commit shims into `.git/hooks` (or `core.hooksPath`); those shims now fail silently into `<git_dir>/rdm-hook.log`. Run `rdm hook uninstall` in each repository where you ran `rdm hook install`. It removes only the shims rdm wrote, and now leaves a hook rdm did not write in place and carries on, rather than stopping at the first one. The `hook_timeout_secs` config key is retired: a `rdm.toml` or global config that sets it still loads, the value has no effect, and `rdm config get/set hook_timeout_secs` report the key as retired. rdm git subprocesses no longer set `RDM_GIT_SUBPROCESS`. rdm-core API: `hook` module (`DoneDirective`, `parse_done_directives`, `format_done_directive`, `done_line_json`, `DoneLineJson`, `DoneTargetJson`, `FormatDoneError`) and `ops::{mutate_batch, BatchStep, BatchOutcome}` removed; `Config::hook_timeout_secs`/`GlobalConfig::hook_timeout_secs` removed. rdm-git API: `RDM_GIT_SUBPROCESS_ENV` and `commit_messages_since_at` removed; rdm-store-git API: `GitRepo::commit_messages_since` removed.
- **The `rdm-tui` terminal UI is removed.** It was never distributed (no release artifact or installer shipped it) and TUI work is no longer planned; the workspace no longer builds it or pulls in `ratatui`. Use the `rdm` CLI, the web UI (`rdm serve`) or the Emacs package instead.

## [0.24.1] - 2026-11-12

### Changed

- **Frontmatter errors name the document and the line.** A document whose frontmatter cannot be read now fails with the plan-repo path of the file and the line and column of the problem, counted from the top of the file, each stated once — for a task whose `status` is not a status, `rdm task show fix-login` prints ``error: failed to load task: failed to parse frontmatter in projects/demo/tasks/fix-login.md: unknown variant `nearly`, expected one of open, in-progress, needs-review, reviewed, done, blocked, wont-fix at line 4, column 9`` — where it used to give only the YAML reader's message, with a line counted from the first frontmatter line. A document read at an earlier revision (`--at <sha>`) names that revision as well — `failed to parse frontmatter in <path> at <sha>: …` — because the file as it stands now may be fine. A review comment anchored by an `anchor_type` this build does not recognize still keeps every field and value when the review is rewritten, but its keys are now written back in sorted order rather than as they were. Breaking (rdm-core API): `Error::FrontmatterParse` carries the new `error::FrontmatterError` (`document()`, `revision()`, `problem()`, `line()`, `column()`) instead of `serde_yaml::Error`, and has no `source()` because its own message is the whole of it; `impl From<serde_yaml::Error> for Error` is removed; and `Anchor::Unknown`'s `raw` is a `serde_json::Value` instead of a `serde_yaml::Value`. No `serde_yaml` type is left in rdm-core's public API.
- **Frontmatter is read with `serde-saphyr`.** The unmaintained `serde_yaml` no longer parses plan files. Every file rdm wrote keeps loading to the same data, with one exception: a raw U+2028 or U+2029 inside a frontmatter string (which earlier versions wrote as-is when a title or comment contained one) is read as a line break — a space in a quoted string, a newline in a block one — instead of as that character. The rest differs only at the edges of hand-edited files: a required text field must have a value — a bare `null`, a `~` or nothing after the colon (`title:`) is now an error where it used to load as the text `null`, `~` or an empty string, so write `title: ''` (noted in `docs/file-formats.md`); a value tagged as a non-text type (`commit: !!int 123`) is refused for a text field, as is a `null` mapping key; frontmatter nested more than 64 levels deep or holding more than 250,000 nodes is refused; and a quoted number is now accepted for a numeric field (`phase: '1'`). The problem in a frontmatter error is worded by the new reader and no longer starts with the field's path (`status: `) — the line and column locate it. An unrecognized `anchor_type` mapping keeps a non-finite number (`.inf`, `.nan`) as that text and drops YAML tags.
- **Frontmatter is written with `serde-saphyr`; existing plan files are reformatted once.** rdm now writes frontmatter with `serde-saphyr` as well, so `serde_yaml` and `unsafe-libyaml` (RUSTSEC-2024-0449) are out of the dependency tree and `cargo deny check` passes with nothing ignored. **Existing plan files are reformatted once, the next time rdm writes them**: expect a frontmatter-only diff on each file as it is touched, and none on the write after that. Nothing is rewritten in bulk and there is no migration command. The data does not change; the text does — double quotes where there were single ones (`title: "fix: the parser"`, with an inner `"` or `\` escaped), a handful of strings that are now quoted (`"nan"`, `"1_000"`, `"0X1F"`, `"1e999"`), a block scalar for a multi-line string that used to be one quoted line (one with a line ending in a space, say), and `\L` / `\P` in a quoted string for U+2028 / U+2029. A multi-line value that ends in a line break and comes last in the frontmatter is followed by an empty line before the closing `---`, and now keeps that line break, where it used to lose it on the next read. See "How rdm writes frontmatter" in [`docs/file-formats.md`](docs/file-formats.md).

## [0.24.0] - 2026-11-12

### Added

- **`review list` can keep only reviews with open comments.** `rdm review list --open-comments` (and `open_comments=true` on rdm-server's `GET /projects/:project/reviews`) keeps the reviews holding at least one open comment: one that is neither `addressed` nor `wont-fix`. A review whose comments are all resolved, or that has none, is left out. It combines with `--on`, `--state`, `--verdict`, `--author` and `--mine`, so `rdm review list --on plan/<slug> --open-comments --format json` is one read of what is still unresolved on a plan's reviews. It does not look at the review's state; add `--state submitted` to leave out drafts and dismissed reviews. The output shape is unchanged. rdm-core API: `ReviewFilter::open_comments` and `Review::open_comment_count`, which the filter, the `--state addressed` close check and the open-review counts now share. Breaking (rdm-core API): the new field breaks exhaustive `ReviewFilter` literals.

- **A change-review comment can be about a plan document.** `rdm review comment <id> --document <ref>` (and `document` on rdm-server's comment `POST`) records the plan-repo document a `change/` review comment is about — `phase/<roadmap>/<stem-or-number>`, `task/<slug>`, `plan/<slug>` or `roadmap/<slug>` — for a finding about the item document or its implementation plan rather than a source file. The comment is stored whole-document on purpose, not as a lost anchor. `review show --format json` (and rdm-server's review JSON) reports it as `document` (`rdm:<kind>/<id>`) and gives the comment a `plan-item` target linking that document; the human and markdown views tag the comment `[document: <kind>/<id>]`. It is refused on a review that does not target a change, together with `--quote`, `--path`, `--line`, `--intended-path` or a lost-anchor `--anchor-state`, for a `change/` ref, and for an item that does not exist. Such a comment is no longer a commit-level annotation, so `rdm backlinks rdm:src@<head>` does not list it.
- **`review show` reports how many anchors were lost.** `rdm review show --format json` (and `review list` / `review requests --format json` and rdm-server's review JSON, which share the serializer) carries a review-level `anchors_degraded`: the number of comments with no anchor whose stored `anchor_state` is anything but `whole-document`. It is always present and derived on read, so it is correct for existing reviews. The human and markdown views print `Anchors degraded: <n>` when it is above zero. rdm-core API: `ReviewComment::document`, `AddComment::document`, `Review::degraded_anchor_count`, `ReviewJson::anchors_degraded`, `ReviewCommentJson::document`, and the error variants `CommentDocumentNotApplicable`, `CommentDocumentWithAnchor` and `CommentDocumentIsChange`. Breaking (rdm-core API): the new fields break `ReviewComment`, `ReviewJson` and `ReviewCommentJson` struct literals and exhaustive `AddComment` ones.
- **A change review can follow another.** `rdm review start --on change/<head> --follows <review-id>` starts a follow-up of an earlier change review: one that covers only the commits from that review's head to `<head>`. The new review records the followed review's id as `follows`, takes that review's head as its base, and implements the same plan, so `--implements` can be omitted (nothing is inferred from the worktree); `--base` cannot be combined with it. It is refused, naming the followed review and both heads, when that review's head is not an ancestor of `<head>` (the reviewed commit was amended or rebased away) — start a full review without `--follows` instead. It is also refused when the two heads are the same commit (nothing to review), on a target that is not `change/`, for an id that names no review or names a review of something other than a change, and with an `--implements` that names a different plan. The followed review's verdict and state are not judged at this point. `rdm review show --format json` (and `review list`, `review requests`, `review start --format json` and rdm-server's review JSON, which share the serializer) reports `follows`; the base is the ordinary `target.base` / `base_link`. The human and markdown views print `Follows: <id>` after `Base:`, rdm-server's review resource links the followed review as `_links.follows`, and `rdm describe review` lists the field. rdm-server's review `POST` does not accept `follows`. rdm-core API: `Review::follows`, `ReviewJson::follows`, `CreateReview::follows`, `change::resolve_follow_up_target`, `ops::reviews::followed_review_head`, and the error variants `ReviewFollowsNotApplicable`, `ReviewFollowsNotAChange`, `ReviewFollowsImplementsMismatch`, `ChangeFollowUpNotAncestor` and `ChangeFollowUpEmptyRange`. Breaking (rdm-core API): the new field breaks `Review`, `ReviewJson` and `CreateReview` struct literals.
- **The code-review engine can review only the commits since an earlier review.** `rdm-wf-review-refute-fix` takes an optional `prior: { review, verdict, head }` on a source-bound call (the id of the item's latest change review, its verdict, and the head it reviewed), decides which review the pinned head still needs, and reports the decision as `reReview`. `none`: that review approved this head, so no agent runs and the result carries no outcome, findings or scripts. `full`: that review did not approve, so the ordinary review runs over the whole change. `follow-up`: that review approved and commits were made since, so one dedicated `follow-up` reviewer looks at only the range from `prior.head` to the pinned head and at the earlier review's comments, which it reads itself with `rdm review show`; `reviewers` is not consulted. It checks that each fix does what its comment's reply says and that those commits introduce no defect. A finding about code those commits did not touch is recorded with `inScope: false` and does not gate. A follow-up produces no acceptance-criteria table and is complete without one. Its persist script starts the review with `rdm review start --follows <prior.review>`, so the recorded review follows the earlier one and takes that review's head as its base, and the result carries `follows`. A call without `prior` is unchanged. See `docs/workflow-schemas.md` § "Re-review after triage". rdm's review engine API (`lib/review.mjs`): `reReviewDecision`, `RE_REVIEW`, `FOLLOW_UP_REVIEWERS`, the `followUp` review context key, the `follows` persist option and `coverage.followUp` are new.

### Changed

- **Plan review judges item documents and implementation plans against separate rubrics.** `rdm-wf-plan-review` now selects its reviewers by target type when the caller passes no `reviewers`. A phase or a task runs `scope` (is the item one independently deliverable unit), `specification` (is the outcome stated and nothing about *what* is to be built missing; implementation detail in the document is a finding) and `acceptance-criteria` (is each criterion written so it can be verified). A roadmap body runs `specification`, and each phase of a roadmap sweep runs the phase set. An `--implementation-plan` runs `code-change` (does the plan name what will change, grounded in the tree), `confirmation` (does it say how each of the item's acceptance criteria will be confirmed) and `architectural-fit`. Each reviewer's prompt carries the severity contract of its own document kind: for an item document an acceptance criterion that cannot be verified is `blocking`; for an implementation plan an item acceptance criterion with no stated means of confirmation is. The `coherence`, `restraint` and `unit-of-work` reviewers are gone: a `reviewers` list naming only those is refused, and a mixed list drops them. A `reviewers` list still runs exactly the reviewers it names, whatever the target. The new `intentRecorded: true` argument says the parent roadmap records an Intent and adds `intent-alignment` to each phase unit; without it that reviewer no longer runs by default. An implementation-plan review now reads the acceptance criteria of the item the plan implements when the caller names that item with `task` or `roadmap` + `phase`; the item is reference material and is not itself reviewed. `rdm-dispatch-phase`'s plan review passes no `reviewers` and no longer runs `intent-alignment`, so alignment with a roadmap's Intent is checked only when `rdm-plan-review` reviews the item document. `rdm-wf-review-refute-fix` with `mode: 'plan'` states no target type and runs all seven plan reviewers. rdm's review engine API (`lib/review.mjs`): `resolveReviewers` takes an optional third argument `{ kind, intentRecorded }`, and `PLAN_SEVERITY_CALIBRATION` is replaced by `ITEM_DOCUMENT_SEVERITY_CONTRACT` and `IMPLEMENTATION_PLAN_SEVERITY_CONTRACT`.
- **The plan-review workflow records its reviews by default.** `rdm-wf-plan-review` now returns the persist ladder (`persistCommands` / `persistScript`) on every unit when the caller passes no `persist` argument and the target is a roadmap, a phase, a task, or an `--implementation-plan` named by `planSlug`. Before, an omitted `persist` meant off, and the `rdm-plan-review` skill did not list the argument, so a run that followed the skill recorded no review. Pass `persist: false` for a report-only run; `persist: null` counts as omitted. A plan given as a file (`planFile`) has no document to record a review on and stays report-only: omitting `persist` there returns no ladder and logs nothing, and an explicit `true` / `{ on }` is still dropped with a "persist ignored" log line. A caller that relied on omitting `persist` for a report-only run must now pass `persist: false`. The `rdm-plan-review` skill documents the argument. The code-review workflow is unchanged (still opt-in). rdm's review engine API (`lib/plan-review.mjs`): `resolvePersistArg(value)` is now `resolvePersistArg(value, target)`, where `target` is `{ kind, planSlug }`; called without `target`, an absent value is still off.
- **`rdm-dispatch-phase` hands an approving plan review's open comments to the implementer.** A plan is ready to implement once a review pass has no blocking finding, and the comments that approving review leaves open are no longer left without a fate. The dispatch puts them in the implementer's brief and has the implementer report what it did about each. Before it writes `reviewed` it resolves every comment still open — `addressed` with the source commit that dealt with it, or `wont-fix` with the reason — and closes the plan review as `addressed`. That step writes only to the plan repo. An approving plan review that is still `submitted` with open comments does not send a resumed run to triage. Only the item's current `approved` plan is read, and only its `submitted` approving reviews. A blocking finding still goes through the plan-revise loop, up to `--max-plan-revise`.
- **`rdm-dispatch-phase` re-reviews by rule after triage.** After triaging a code review, the dispatch calls the review engine with that review as `prior` and acts on the answer instead of re-running the whole review and choosing a reviewer set for it. Nothing is reviewed when the review approved and triage committed nothing to source (replies, `wont-fix` resolutions, or plan-repo fixes). A follow-up review of just the triage commits runs after an approve, and is recorded as following the earlier review so the `reviewed` gate accepts it through that review. A full review runs after `request-changes`. A follow-up that leaves comments is triaged like any other review. If the earlier review's head is no longer an ancestor of HEAD, the dispatch falls back to a full review.
- **The `reviewed` gate accepts an approving follow-up review only through its chain.** With `gates.reviewed` on, an approving change review at HEAD that follows another (`follows`) approved only the commits since that review, so `phase update` / `task update --status reviewed` (and rdm-server's `PATCH`) now accept it only when every review behind it holds: each followed review must exist, review a change and implement the same plan, have verdict `approve`, be `addressed` (so every comment on it is resolved), and end at the commit the next review starts from, back to a review that follows nothing. Otherwise the write is refused, naming the broken review, what is wrong with it, and what to do: close a `submitted` one with `rdm review update <id> --state addressed`, or run a full review of the current HEAD. A full approving review at HEAD still satisfies the gate on its own, including beside a broken follow-up, and `--override-gate` waives a chain failure with the other record checks. A follow-up counts on its own on no surface: the chain is also required where no checkout is observed (rdm-server, or a command run outside a project checkout). A review that follows nothing is judged as before. See `docs/core-enforced-gates.md` § "Follow-up chains". rdm-core API: the error variant `GateFollowUpChain` and `ops::gate::FollowUpChainProblem`; rdm-server maps the variant to `409`.
- **The stale-review refusal offers a follow-up and names the latest review.** When the approving change review was recorded at an earlier HEAD, the refusal now also offers `rdm review start --on change/HEAD --follows <review-id>` (to review only the commits since that review) beside the full re-review command. When several approving reviews are stale, it names the one that no other stale review follows — the follow-up rather than the review it follows — instead of the first by id.
- **A code-review finding about the item document or its plan is a document comment, not a lost anchor.** When a persisted code review's finding names the reviewed item's own ref (`phase/<roadmap>/<stem-or-number>`, `task/<slug>`) or the plan the change implements as its path, the persist ladder records it with `rdm review comment --document <ref>` instead of trying to anchor it into source. It is left out of the `anchorsDegraded=` count and no longer raises `anchorsParkRequired=yes`, which used to park the dispatch on a finding that had lost nothing. Code reviewers are told to give that document's ref as `path` for such a finding. A path that names neither a file at the reviewed head nor one of those documents still parks. In triage, a comment on a `change/` review whose `target.level` is `plan-item` is fixed by a plan-repo commit, recorded as its `--applied-commit`.
- **The persist ladder no longer writes a `persist-note: anchors-degraded` comment.** The count of lost anchors is `anchors_degraded` in `review show`, so a persisted review holds only its findings and closes once each of them is resolved. A review persisted earlier keeps its note comment, which is still an ordinary comment to resolve.
- **A `rework` review with no surviving finding carries one comment.** When a code review returns `rework` because an acceptance criterion is unmet and no finding survived, the persisted `request-changes` review now holds one comment naming the criterion (or the evidence gap), so triage has something to resolve. rdm's review engine API (`lib/review.mjs`): `persistDocumentFor`, `persistGateFinding` and the `documents` persist option are new; `persistDegradationNoteBody` is removed; `persistAnchorFor` results carry `document`; `persistRequestsAnchor` takes `opts`; `PERSIST_ANCHOR_STATES` gains `document`. The ladder needs an `rdm` that knows `review comment --document`; the plugin and the binary ship together.
- **An applied commit resolves in either repository.** `rdm review update --applied-commit` (and rdm-server's comment `PATCH`) looks for the SHA in the repository the review's target kind implies (the source repo for `change/`, the plan repo for every other kind), then in the other one, and records which on the comment. A code-review finding fixed by a plan-repo commit, or a plan-review finding fixed by a source commit, is no longer refused — and no longer leaves the comment open so that a `--state addressed` in the same command fails too. `review show --format json` (and rdm-server's review JSON) reports the repository as `applied_commit_repo` (`source` or `plan`), and `applied_commit_link` now follows it: present on a plan-document review fixed by a source commit, absent on a change review fixed by a plan-repo commit; `link check` and `rdm backlinks rdm:src@<sha>` follow the same rule. The human and markdown review detail name the repository (`Applied commit: <sha> (plan repo)`). A SHA found in neither repository is refused, naming both places looked. Only a SHA (7 or more hex characters) is looked for in the second repository: a name such as `HEAD` or a branch resolves in the first repository or is refused, including when that repository is unavailable. A record without the stored field reads as before (the target kind's repository). The shipped dispatch and revise skills no longer tie `--applied-commit` to one repository. rdm-core API: `model::CommitRepo`, `ReviewComment::applied_commit_repo` and `effective_applied_commit_repo`, `UpdateComment::applied_commit_repo`, `ReviewCommentJson::applied_commit_repo`. rdm-git API: `resolve_commit_in_candidates`, `CommitCandidate`, `CommitLookup`, `CandidateMiss`, `is_commit_shaped`. Breaking (rdm-core API): the new fields break `ReviewComment` and `ReviewCommentJson` struct literals, and `review_commit_refs` now yields a source applied commit on any review kind and omits a plan-repo one on a change review.
- **`review source --no-code` reports a moved head instead of refusing.** When the checkout's HEAD differs from `--expected-head`, `rdm review source --no-code` now exits 0 and its JSON report carries the observed `head` and `headMovedFrom`, the pinned value. No committed range is under review in a no-code run, so a neighbouring phase committing in a shared roadmap worktree no longer fails every plan reviewer with `HEAD moved`. `headMovedFrom` is absent when the head did not move, so existing output is unchanged. Every other use still refuses a moved head: `review source` without `--no-code`, and a `--source`-bound `phase update` / `task update` with or without `--no-code`. `--expected-branch` and the empty-range check are not relaxed. rdm-core API: `ReviewSourceRequest::report_moved_head` (default `false`, the strict behaviour) and `ReviewSource::head_moved_from`. Breaking (rdm-core API): the new field breaks `ReviewSource` struct literals and exhaustive `ReviewSourceRequest` ones; a `ReviewSourceRequest` literal that ends in `..Default::default()` is unaffected.
- **`review source` and the `--source` binding find the source repository from the project's configuration.** `rdm review source` and `phase update` / `task update --source` used to look for the item's registered checkout in whatever repository the working directory was in, so a session started elsewhere got `no matching registered checkout in project source repository`. They now resolve the repository the way `review show` and `--applied-commit` do: the working directory's checkout when it is the project's source, otherwise the project's local `source.repo`. The report is the same from inside the source repo, from another repository, and from no repository. Where no source can be selected (a different repository with a remote `source.repo`, the plan repo or no checkout with none configured) the refusal now names the project and what is configured. See `docs/change-reviews.md` § "Source discovery".
- **The Codex `rdm-roadmap` and `rdm-do` skills no longer add or wait on the `needs-plan-review` tag.** `rdm-roadmap` creates items with their topic tags only and still hands the plan to an independent reviewer. `rdm-do` asks for independent plan-review evidence, a review recorded on the item or on its implementation plan (`rdm review list --on <ref>`), instead of checking for a tag.

### Removed

- **Creation no longer stamps `needs-plan-review`.** `rdm roadmap create`, `rdm phase create` and `rdm task create` write exactly the tags passed with `--tags`. Whether a document was reviewed is read from its reviews (`rdm review list --on <ref>`). Items that already carry the tag keep it as an ordinary tag: remove it with `--remove-tag needs-plan-review`, and find leftovers with `rdm search "" --tag needs-plan-review`. Nothing is migrated.
- **Breaking: the `plan_review` config key and `RDM_PLAN_REVIEW` are retired.** A config file that still sets the key (at the top level of `rdm.toml`, under `[projects.<name>]`, or in the global config) loads, and the key is ignored without a warning. The variable is never read, so a value it used to reject (`yes`, `1`, an empty string) no longer fails a create. `rdm config get plan_review` and `rdm config set plan_review <value>` are refused with a message naming the key as retired, and `rdm config list` no longer shows it; `rdm config list --project <name>` lists four keys. `rdm task create --no-plan-review` is still accepted and does nothing.
- **Breaking: `rdm-wf-plan-review` returns no gate.** `gateAction`, `clearsPlanReviewTag`, `gatePendingCount` and the `[gate pending: …]` summary clause are gone, and the `tags` / `phases[].tags` arguments are ignored (a caller that still passes them is not refused). A unit that passed carries its `outcome` and the persist ladder; running the ladder records the review and prints its id. The `rdm-plan-review` skill no longer has a gate step, and the shipped skills no longer pass `--no-plan-review`.
- **Breaking (rdm-core API):** `tags::NEEDS_PLAN_REVIEW_TAG`, `tags::stamp_plan_review_tag`, `tags::clear_plan_review_tag`, `config::resolve_plan_review`, `config::parse_plan_review_env` and the `plan_review` fields of `Config`, `GlobalConfig` and `ProjectOverrides` are removed; `KNOWN_KEYS` and `PROJECT_SCOPABLE_KEYS` lose the entry.
- **Breaking (review engine API, `lib/review.mjs` / `lib/plan-review.mjs`):** `filterPlanReviewTag`, `planGateCommands`, `buildGateAction` and `gatePendingClause` are removed, and `GATE_POLICY` rows no longer carry `clearsPlanReviewTag`.
- **The dispatch skill's stale-review waiver.** `rdm-dispatch-phase` no longer passes `--override-gate` when the approving review was recorded at an earlier HEAD and triage changed only documentation, comments or test names. That delta now gets a follow-up review like any other, so the item reaches `reviewed` through a recorded approve rather than a bypass. `--override-gate` is an operator's flag only: its help text on `rdm phase update` and `rdm task update`, and the generated CLI guide, no longer describe an automated exception. The flag itself is unchanged.

### Fixed

- **Review text may start with a hyphen.** `rdm review start --body`, `review comment --quote` / `--body`, `review submit --body` and `review update --reply` accept a value that begins with `-` (a Markdown bullet such as `- a bullet`) instead of reading it as an unknown flag.
- **A detached checkout is refused by name.** When an item's registered checkout is in detached-HEAD state, `phase update` / `task update --status reviewed` and `rdm review source` used to fail with git's `fatal: ref HEAD is not a symbolic ref`. The refusal now names the checkout, says it is detached, names the branch it was registered on, and gives the fix (`git switch <branch>` in it, or `rdm worktree add`). A checkout that is on a different branch keeps its existing refusal. rdm-core API: the error variant `ReviewSourceDetached`; rdm-server maps it to `409`.

## [0.23.1] - 2026-11-11

## [0.23.0] - 2026-11-11

### Added

- **Model presets in core.** `[models.presets.<name>]` tables (per host, `tiers.<tier>` and `steps.<step>` model/effort overrides) layer over the model policy field by field — role override, then tier override, then the configured-or-default profile — without changing which tier a step resolves to. Built-in `fable` (every judgment role on Fable) and `fable-build` (planner and implementer on Fable) presets for the claude host; a configured preset of the same name replaces a built-in. Preset efforts are validated at load, naming the offending key. Documented in `docs/model-profiles.md` § "Presets". rdm-core API: `ModelPolicy::for_preset`, `model_policy::{builtin_preset, BUILTIN_PRESETS, available_presets}`, `DispatchStep::ALL`, `config::{PresetConfig, PresetHostConfig, StepProfilesConfig}` and `Error::UnknownModelPreset`. Breaking (rdm-core API): `ModelsConfig` gains `presets`, and the new `Error` variant breaks exhaustive matches.
- **Selecting a model preset per run.** `rdm model resolve` and `rdm model show` take `--preset <name>`, or `--no-preset` to use none for that invocation. Without a flag, a non-blank `RDM_MODEL_PRESET` environment variable selects the preset, then the new `[models] preset` key, then none. A blank env var falls through to config. `rdm model resolve` now applies the preset's role overrides (it previously used the tier profile only, which is identical when no preset is selected), and its text output stays a bare model id. JSON output gains `preset` on both commands (the active name, or `null` when none) and `presets` on `show` (every selectable name, built in and configured). `rdm model show` text starts with `preset: <name> (from flag|env|config)` or `preset: none`, plus a `presets:` line. An unknown name fails naming its source and the available presets, e.g. `unknown model preset 'nope' (from the --preset flag) — available presets: fable, fable-build`. The `model-show` JSON golden records the new fields. Documented in `docs/model-profiles.md` § "Selecting a preset". rdm-core API: `model_policy::{select_preset, PresetRequest, PresetSource, SelectedPreset, MODEL_PRESET_ENV}` and `ModelsConfig::preset`. Breaking (rdm-core API): `ModelsConfig` struct literals need `preset`, and `Error::UnknownModelPreset` gains a `source` field, which breaks code that constructs or exhaustively destructures it (rdm-server's own construction in its problem-detail tests included).
- **Model preset per lane run.** `rdm-autopilot`, `rdm-do`, `rdm-dispatch-phase`, `rdm-review` and `rdm-plan-review` take an optional `--models <preset>` argument, which adds `--preset <preset>` to every model resolution the skill runs; autopilot and do forward it unchanged to each dispatch, so one run stays on one preset. Without it, `RDM_MODEL_PRESET` / `[models] preset` still apply. Ships in the installed skills (plugin and `--skills` emission) and this repo's dogfood skills. Documented in `docs/autonomous-loop.md` § "Run modes".

- **Multi-type search with structured hits.** `rdm search --type` is repeatable and takes a comma-separated list (`--type roadmap,phase,task`); the kind set is applied while hits are collected, so `--limit` (and the relevance cutoff) count only hits of those kinds. rdm-server's `GET /projects/:project/search?type=` takes the same comma list (a bad member is a 400). `--status` is read in the vocabulary of the requested kinds, and a set of only roadmaps and/or reviews refuses it with the existing messages. Search JSON keeps `identifier` and adds `status` (phase and task hits), the structured `roadmap`/`stem`/`slug`, and `ref`/`review_ref` (roadmap, phase and task hits; a review hit carries none of them). rdm-core API: `search::parse_kinds`, `ItemStatus::parse_for_kinds` and `search::StatusFilterError`.
- **The active-work group.** `rdm tree --active`, `rdm phase list --active` and `rdm task list --active` (which conflicts with `--status`) keep only in-progress, needs-review and reviewed items; `tree --active` also drops a roadmap with no active phase. The group is core's `PhaseStatus::is_active` / `TaskStatus::is_active`. rdm-core API: `ops::phase::{PhaseFilter, phase_matches, filter_phases}` and `tree::TreeFilter`.
- **Item references in JSON.** Every roadmap, phase and task in `show`, `create`, `list`, `roadmap show`'s `phases`, `tree` and `search --format json` carries `ref`, its item reference (`<roadmap>`, `<roadmap>/<stem>`, `task/<slug>` — the grammar `rdm worktree` and `hook done-line` take), and `review_ref`, the target `rdm review --on` takes (`roadmap/…`, `phase/<roadmap>/<stem>`, `task/…`); the tree's project node has neither. rdm-core's `ReviewTarget::item_ref` is the one formatter of the item grammar, and rdm-git's `ItemRef::canonical` now delegates to it.
- **`roadmap show` progress.** `roadmap show --format json` (and `roadmap create`, which shares it) reports `total_phases`, `done_phases` and `progress`, counted like `roadmap list`: every terminal phase (`done` or `wont-fix`) is done.
- **Structured worktree JSON.** `rdm worktree add`, `list`, `current` and `remove --format json` objects carry the item's structured identity next to the existing `item` string: `kind`, then `roadmap`/`stem`/`slug`, plus `ref` (the item reference, equal to `item`) and `review_ref`. The block is left out, without error, when a stored marker's item does not parse. `worktree current` takes an optional `--project` and, when a project resolves (flag, `RDM_PROJECT` or `default_project`) and the item loads, also reports the item's `status`, or for a roadmap worktree `total_phases`, `done_phases` and `progress` (counted like `roadmap show`); otherwise those fields are absent and the command still succeeds. `rdm worktree remove --format json` prints the removed worktree (`item`, `branch`, `path`, the item fields above and `branch_deleted`); its text output is unchanged. The shape is rdm-core's `json::WorktreeJson` (with `ItemRefJson`, `ItemStateJson` and `item_state_json`). New golden `worktree-remove.json`.
- **Status metadata in `rdm describe`.** The phase and task `status` fields and the review `comments.status` field report `terminal_values` (the statuses `is_terminal` holds for: `done`/`wont-fix`; a comment's `addressed`/`wont-fix`) and `value_flags` (each status that records a note, with the CLI flag recording it: phase `blocked` → `reason`, task `blocked`/`wont-fix` → `reason`, comment `addressed` → `applied-commit`), both computed from the status types themselves and omitted on every other field; the human and markdown formats print `terminal:` and `flags:` lines. `describe task` now also lists the `blocked` task status it was missing. rdm-core API: `model::StatusNote` (with `flag()`), `note()` on `PhaseStatus`, `TaskStatus` and `ReviewCommentStatus`, and `describe::ValueFlagInfo`. Breaking (rdm-core API): `describe::FieldInfo` gains `terminal_values` and `value_flags` (it now derives `Default`).
- **`kind` on item JSON.** Roadmap, phase and task `show` and `create --format json` objects carry `kind` (`roadmap`, `phase`, `task`) as their first key, the spelling tree, search and worktree JSON use. Breaking (rdm-core API): `RoadmapJson`, `PhaseJson` and `TaskJson` gain a `kind` field.
- **Review targets carry their item reference.** A review's `target` in `rdm review list`, `review show` and `review requests --format json` (and rdm-server's review JSON) carries `item_ref`, the target's item reference from `ReviewTarget::item_ref` (`<roadmap>`, `<roadmap>/<stem>`, `task/<slug>`), next to `ref` (its `--on` reference); plan and change targets, which are not items, omit it. Breaking (rdm-core API): `ReviewTargetJson` gains `item_ref`.

- **Review metadata comes from rdm.** `rdm review list --mine` keeps only reviews by the resolved review author — the same resolution `review start` uses (`--author` is not given, so `RDM_REVIEW_AUTHOR`, then `$USER`/`$USERNAME`), erroring when none resolves; it conflicts with `--author`. `rdm describe review` declares the comment statuses as a new `comments.status` row (`open`, `addressed`, `wont-fix`; the last two are terminal). Review JSON (`review show`, `list`, `requests`, `start`, and rdm-server's, which shares the serializer) gains `target.ref`, the target's `--on` reference (`roadmap/…`, `phase/<roadmap>/<stem>`, `task/…`, `plan/…`, `change/<head>`), and a per-comment `closed` boolean, true for a terminal status. `rdm review update --format json` prints the updated review in the `review show --format json` shape (other formats keep the one-line confirmation), and `review update` accepts `--no-edit` as a no-op, like the other mutators. The shipped CLI guide lists `--mine`. The `review-list`, `review-show`, `review-requests` and `describe` goldens record the new fields. rdm-core API: `ops::reviews::query_reviews`, `json::ReviewTargetJson` and `ReviewCommentJson.closed`. Breaking: `ReviewJson.target` is now a `ReviewTargetJson` (the stored `ReviewTarget` is its flattened `target` field), and the new `ReviewCommentJson` field breaks struct literals.
- **`rdm --version` and the running binary in `rdm info`.** `rdm --version` (and `-V`) prints `rdm <version>` and needs no plan repo; this completes task `add-rdm-version-flag`. `rdm info` reports two more fields in every format: `version` (the binary's crate version) and `binary` (its own executable path, omitted when the OS cannot report it — never an error). The JSON golden redacts both values. rdm-core API: `InfoJson.version` and `InfoJson.binary`. Breaking: the new public fields break `InfoJson` struct literals.
- **`--add-tag` / `--remove-tag` on update.** `rdm roadmap update`, `phase update` and `task update` accept `--add-tag <tag>` and `--remove-tag <tag>` (each repeatable and comma-separated, and not combinable with `--tags`), applied in core to the item's current tag list: removals first, then each added tag not already present is appended. Every tag neither flag names — reserved tags such as `needs-plan-review` and `depends-unlanded` included — is left in place, so retro-fitting or dropping a tag no longer needs a read-modify-write of the whole list, and removing an item's last tag leaves it with no tags. `--tags` still replaces the whole list. The shipped CLI guide (`rdm agent-config`) documents both flags in place of its read-modify-write advice. rdm-core API: `TagsUpdate::Edit { add, remove }`, `TagsUpdate::from_parts` and `tags::normalize_tags`. Breaking: the new `TagsUpdate` variant breaks exhaustive matches on it.
- **Review JSON reports each anchor's current-body placement.** Every comment `resolution` in `rdm review list`, `review show` and `review requests --format json` (and rdm-server's review JSON, which shares the serializer) gains a `current` field: `{range_start, range_end}`, byte offsets into the target's *current* body, so a client that displays the current text slices it directly instead of re-resolving `original` anchors itself. It is the range rdm already computes against the current body to decide `drifted` — for a drifted text-quote anchor whose context survives, the fuzzy-bracketed edited span; for a `resolved` anchor with `body: current`, its own range. It is always present and `null` when the anchor does not resolve in the current body: the target was deleted or renamed, the span and its context are gone, the comment is whole-document or unresolved, a line-range anchor's lines changed (line anchors are never remapped), or the comment is on a `change/<sha>` review (its anchors index source-repo content, not a document body). The existing `quote`, `range_start`, `range_end`, `body` and `state` keep their meaning; human and markdown `review show` output and rdm-server's review views are unchanged. The `review-list`, `review-show` and `review-requests` goldens now record both a placed and a `null` `current`, and `review list`/`review show` join the JSON contract test. rdm-core API: `anchor::Resolution::Original.current`, `Resolution::current_range` and `json::CurrentPlacementJson`. Breaking: the new `Original` field breaks struct literals and exhaustive destructuring, and `json::ResolutionJson::Unresolved` becomes a struct variant (`Unresolved { current }`).
- **`hook done-line --format json`.** `rdm hook done-line --format json` prints one JSON object built from the directive, never by re-parsing the line: `{"line", "kind": "phase", "roadmap", "phase"}` for `--roadmap/--phase` and `{"line", "kind": "task", "task"}` for `--task`, with the identifiers trimmed exactly as in `line`. JSON is emitted only when `--format json` is passed explicitly on the command line: `RDM_FORMAT` and `default_format` never change done-line's output, so the bare `Done: …` trailer that callers paste into commit messages is unaffected, and `hook post-commit`/`post-merge` are unchanged. Frozen as the `hook-done-line` golden under `tests/golden/`, and `rdm hook done-line` is no longer listed as a dropped command. rdm-core API: `hook::{DoneLineJson, DoneTargetJson, done_line_json}`.
- **`status`, `commit` and `discard --format json`.** `rdm status`, `rdm commit` and `rdm discard --force` honor `--format json`, printing exactly one JSON document on stdout on every branch — a clean tree, an empty changeset, dirt owned by another session or by none, and a merge in progress. All three share one `changes` object partitioning the uncommitted paths into `user` / `others` / `unattributed`, each entry a `{path, change}` with `change` one of `added`, `modified`, `deleted`. `status` adds `merge` (`{unmerged}`, or `null`) and `sync` (`{remote, branch, ahead, behind}`, or `null` when no `remote.default` is configured, there is no tracking ref, or the query failed); `commit` adds `commit` (the full SHA, or `null` when nothing was committed), `changeset` (`null` under `--all`), `skipped` (journaled paths that vanished) and `advisory` (the harness-continuity advisory, or `null`) — the recovery lists the human output prints are carried by `changes.others` and `changes.unattributed` instead; `discard` adds `merge_aborted`, `restored` and `skipped`. Fetch and sync warnings stay on stderr, `discard` without `--force` still refuses with the same error, and human output is unchanged. Frozen as the `status`, `commit` and `discard` goldens under `tests/golden/`, and `status` is no longer listed as a dropped command. rdm-core API: `json::{FileChangeJson, FileChangeKindJson, ChangesJson, StatusJson, MergeStateJson, SyncStatusJson, CommitJson, DiscardJson}`; rdm-store-git API: `StatusView`, `MergeState`, `to_json` on `FileChange`/`FileStatus`/`StatusReport`/`SyncStatus`/`ScopedCommit`/`ScopedDiscard`, `ScopedCommit::{whole_tree, is_continuity_symptom}`, `ScopedDiscard::whole_tree` and `GitStore::continuity_advisory`.
- **`create --format json`.** `rdm roadmap create`, `phase create` and `task create` honor `--format json`, printing the created item in the same shape as the matching `show --format json` (including the computed phase stem and number), so scripts and editor integrations no longer need to parse the confirmation line. Other formats keep printing the unchanged `Created …` line. Frozen as the `roadmap-create`, `phase-create` and `task-create` goldens under `tests/golden/`.
- **Line-range review anchors.** `rdm review comment --line <start>[-<end>]` (mutually exclusive with `--quote`) anchors a document-review comment to 1-based body lines of the document as it was at the review's `created_commit`, and rdm captures those lines' text as the stored `line-range` anchor's `snippet` — nothing to reproduce byte for byte, so a re-wrapped line no longer breaks the anchor. The range is never remapped: `rdm review show` (text and JSON) and the web UI's Reviews section render the range and the captured snippet, reporting `drifted` once the same-numbered lines change. A range past the end of that document is refused with the new `line-out-of-range` anchor state, which `--on-anchor-failure whole-document` stores anchorless. `--line` is refused on a `change/` review. rdm-server's add-comment endpoint takes the same range as its `line` field.
- **`show --numbered`.** `rdm roadmap show`, `phase show`, `task show` and `plan show` accept `--numbered`, printing only the body with each line prefixed by its 1-based number (`cat -n` style) — exactly the numbering `review comment --line` anchors to. It composes with `--at` and is refused with `--no-body` or an explicit `--format json`/`table`.
- **`rdm plan show --at <sha>`.** `plan show` now accepts `--at <sha>`, like `roadmap`/`phase`/`task show`: the body is read as it was at that revision while metadata, reviews and change reviews reflect the current state, and the SHA is surfaced as a `Revision:` line (text), a `**Revision:**` bullet (markdown) or a `revision` field (JSON). An unknown SHA fails with "is not known to the store", and a SHA at which the plan file did not exist fails with "is not present at revision" — neither falls back to the current body. This lifts the earlier deliberate exclusion of plans from `--at`, so a drifted review anchor on a plan can be read at its `created_commit`. rdm-core API: `io::load_plan_at` and `PlanJson.revision`. Breaking: `json::plan_to_json`, `display::format_plan_detail` and `display::format_plan_detail_md` take a `revision: Option<&str>` argument.
- **Commit links.** A document can now link a whole source-repo commit with `rdm:src@<sha>` (a 7–64 character hex SHA; no `#L` line range, and no branch or tag names — link a file with `rdm:src/<path>@<rev>` for those). `rdm link resolve rdm:src@<sha>` reports kind `commit` with a `<repo>/commit/<sha>` web URL when the project has a `source` configured, and rdm-server renders it as a commit permalink. `rdm link check`, run inside the project's configured source checkout, verifies each commit link exists and reports one that doesn't under the new `unresolved_commits` JSON key (plus `commit_links_checked`), or an `unresolved commit link in …` text line, without failing: the exit status stays 0. A malformed commit link is still a parse error that fails the check. The `rdm:change/<sha>` rejection now names both `rdm:src@<sha>` and `rdm:src/<path>@<sha>`. The form and the decision to put it under `src` rather than a new `rdm:commit/` namespace are documented in `docs/link-grammar.md`. rdm-core API: `Link::Commit`, `Resolved::Commit`, `LinkParseError::{InvalidCommitRev, CommitLineRange}`, `ops::links::{resolve_commit_link, build_commit_web_url, CommitLinkFinding}`, `LinkCheckReport.{commit_links, unresolved_commits}` and `json::UnresolvedCommitJson`; the new enum variants are additive but break exhaustive matches on `Link`, `Resolved` and `LinkParseError`.
- **Review commit references are links.** A `change/<sha>` review's `head`, `base` and every comment's `applied_commit` now surface as `rdm:src@<sha>` commit links: `rdm review show --format json` (and rdm-server's review JSON) gains `head_link`, `base_link` and a per-comment `applied_commit_link`, each resolvable with `rdm link resolve`. A project-wide `rdm link check` run inside the source checkout validates them too; one the checkout lacks is reported under `unresolved_commits` with a `field` key (`head`/`base`/`applied_commit`) in place of the byte range, or a `review/<id>#comment-2 [applied_commit]` text line, and never fails the check. `rdm backlinks rdm:src@<sha>` (or `src@<sha>`, abbreviated or full) resolves the SHA in the project's source checkout — a SHA the checkout lacks is an error, not an empty answer — then lists the change reviews recorded against that commit alongside every body that links it and the commit-level comments of a review whose head it is (see "Reverse lookup from a code location"). A roadmap, phase, task or plan review's `applied_commit` is a plan-repo SHA and is never emitted, checked or matched as a source commit, and a legacy non-hex `applied_commit` keeps its raw value with no link. The on-disk review format is unchanged: links are derived on read, so existing reviews load and check as before; the decision is recorded in `docs/change-reviews.md`. rdm-core API: `link::BacklinkTarget` (`#[non_exhaustive]`), `ops::reviews::{review_commit_refs, ReviewCommitRef}`, `ops::links::parse_backlink_target` and `Error::InvalidBacklinkTarget`. Breaking: `ops::links::backlinks` now takes `&BacklinkTarget` (wrap an `ItemRef` with `.into()`); `CommitLinkFinding.byte_range` is replaced by `reference: BacklinkRef`; `UnresolvedCommitJson`'s `range_start`/`range_end` are now `Option<usize>` and it gains `field`.
- **Review comments record why they have no anchor.** A stored review comment gains two optional fields: `anchor_state` (`whole-document` for a comment written without a quote on purpose, otherwise the reason a wanted anchor was lost — `quote-not-found`, `ambiguous`, `occurrence-out-of-range`, `outside-hunk`, `path-missing`, `path-not-a-file`, `path-not-linkable`, `head-not-in-source`, `start-fallback`) and `intended_path` (the source file an anchorless `change/` review comment was about). Every anchorless comment added from now on records a state — `whole-document` when none is given. A review written before this loads unchanged, and its anchorless comments report `anchor_state: "not-recorded"` in `rdm review show --format json`, never `whole-document`; an anchored comment carries neither field. `rdm review comment` accepts `--anchor-state <STATE>` (an unknown value is refused, listing every accepted one) and `--intended-path <PATH>`, and a new `--on-anchor-failure whole-document` mode stores a comment whose anchor core refuses as whole-document with that refusal's reason and the requested `--path` as its intended path, exits 0, prints one JSON line on stdout (`{"review_id":…,"comment_id":…,"anchored":…,"anchor_state":…,"intended_path":…}`) and reports the refusal on stderr; usage, store, git and discovery errors still fail it. rdm-server's `POST /projects/<p>/reviews/<id>/comments` accepts `anchor_state` and `intended_path` (an unknown state is a 422) and its review JSON reports both. Format: `docs/file-formats.md` § "Comment fields"; behavior: `docs/change-reviews.md` § "Degraded and whole-document comments". rdm-core API: `model::AnchorState`, `ReviewComment.{anchor_state, intended_path}`, `ops::reviews::AddComment.{anchor_state, intended_path}` (and `AddComment` now derives `Default`), `ops::reviews::{add_comment_with_anchor, anchor_refusal_reason, OnAnchorFailure, AnchorRequest, AddedComment}`, `json::{CommentAddedJson, comment_added_to_json}`, `ReviewCommentJson.{anchor_state, intended_path}` and `Error::{CommentAnchorStateWithAnchor, CommentPathNotApplicable, ChangeAnchorNeedsSource}`. Breaking: the new `ReviewComment`/`AddComment` fields break struct literals, and the new `Error` variants break exhaustive matches.
- **A review comment's coarsest true target.** rdm-core's new `comment_target::comment_target(source, review, comment)` returns what a stored comment can honestly link to: on a `change/` review, the anchored line range when its path is a file at the reviewed head, else the whole file when its stored `intended_path` is one, else the head commit; on a roadmap, phase, task or plan review, the reviewed item (a phase-scoped roadmap comment targets that phase). The result carries the reason it is coarser (the stored `anchor_state`, the read-time ineligibility note, or not recorded) and an `unverified` flag set when existence could not be checked and the rung was chosen fail-open. A target is never inferred from the change's diff. Documented in `docs/change-reviews.md` § "The coarsest true target". rdm-core API: `comment_target::{comment_target, CommentTarget, TargetLevel, TargetReason}`.
- **Reverse lookup from a code location.** `rdm backlinks rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` (the `rdm:` prefix is optional) lists every review comment and every document annotating a source file: each `rdm:src/<path>` link in any body, and each `change/` review comment whose coarsest true target is a line range or the whole file on that path — so a comment whose line anchor failed but whose file exists at the review's head is returned as a file-level match. A commit-level comment (no recorded path, or a path absent at the head) answers only `rdm backlinks src@<sha>`, never a path query, and nothing is ever inferred from a change's diff. `--format json` prints an array of entries shaped for a UI: the document, `found_in` (`body`/`field`/`anchor`), a `link` `rdm link resolve` accepts, `path`, the pinned `rev`, `lines` (`{start, end}`), `level` (`range`/`file`/`commit`), `reason` (the stored `anchor_state`, `not-recorded`, or `ineligible` with a `reason_note`) and `unverified`; the text form prints one line per annotation, e.g. `review/<id>#comment-2  [anchor]  rdm:src/src/lib.rs@<sha>  (file: outside-hunk)`. A path without `@<rev>` matches annotations at any revision (each entry carries its own); `@<rev>` narrows to annotations pinned at exactly that commit, a branch or tag resolved at query time, and a document link with no `@rev` and no stamped commit is excluded from it; `#L…` keeps range entries overlapping the query and every file-level entry, comparing line numbers as recorded without translating them across revisions. A file nobody annotates prints `[]` (or `no annotations found.`) and exits 0; a path that does not exist, a directory, an unresolvable revision and an unreadable source repository each exit non-zero with their own message. Source-side targets read the project's source checkout, found the way `rdm review --on change/…` finds it. The matching rules and the revision-semantics decision are recorded in `docs/link-grammar.md` § "Reverse lookup from a code location". rdm-server maps the new errors to 404 (`SourceRevisionNotFound`, `SourcePathNotFound`) and 422 (`SourcePathNotAFile`). rdm-core API: `link::BacklinkTarget::Code`, `link::CodeAnnotation`, `link::BacklinkRef::Anchor` (with `BacklinkRef::{byte_range, sort_key}`), `ops::links::code_annotations`, `json::{CodeAnnotationJson, LineRangeJson, code_annotation_to_json}`, `display::format_code_annotations`, `TargetLevel::as_str` and `Error::{SourceRevisionNotFound, SourcePathNotFound, SourcePathNotAFile}`; `ops::links::backlinks` refuses a path target with `InvalidBacklinkTarget`. Breaking: `BacklinkRef::Anchor` breaks exhaustive matches on `BacklinkRef`, and the new `Error` variants break exhaustive matches on `Error`.
- **Web UI lists what annotates a code location.** rdm-server's new `GET /projects/:project/annotations?target=<reference>` takes the reference `rdm backlinks` takes for a commit or a source path (`rdm:src@<sha>`, `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`) and serves the answer from one call to `code_annotations`: HAL+JSON embeds the `rdm backlinks --format json` entries verbatim under `_embedded.annotations`, with `rdm:backlink` links to the annotating documents and `rdm:code` links to navigable permalinks; HTML lists each annotation with its pinned permalink, a `range`/`file`/`commit` level badge, where it was found, its degradation label and an `unverified` badge, plus a Referenced-by section and "any revision" / "whole file" links widening a pinned query. Every rendered `rdm:src/…` and `rdm:src@…` link is followed by an `annotations` link pinned to the location it resolves to, a change review comment's `applied_commit` renders as a commit link with the same entry point, and phase, task and roadmap HAL resources gain an `rdm:annotations` relation. The commit page's Referenced-by lists the change reviews whose `head`/`base`/`applied_commit` name it and the documents linking it. With no readable local `source.repo` the resource is `200` with `source_verification_skipped` (HAL) or a notice (HTML) and no list; core's errors map to 400/404/422. It returns annotations only, never file contents. Beside a local checkout, where the web UI normally runs, the page works fully and shows each entry's pinned `path@rev` as a non-navigable span (the server reads only a local `source.repo`, whose permalinks are filesystem paths); clickable forge links for deployments served away from the code are the follow-up task `source-repo-web-url-separate-from-local-checkout`. Documented in `docs/rest-api.md` § "Code-location annotations".
- **Every review comment carries a link.** `rdm review show`, `rdm review list` and `rdm review requests` with `--format json`, and rdm-server's review JSON, give every comment a `target` object `{link, level, reason, reason_note, unverified}` — including whole-document and degraded comments and plan-document reviews — so a deliberately whole-document comment and a lost anchor differ by `target.reason`, never by a null. It uses `rdm backlinks --format json`'s vocabulary. It fails open when no source repository is readable or the reviewed head is missing: a comment with an intended path links to that file marked `unverified`, otherwise to the commit. `source_link` is unchanged and stays range-only. Documented in `docs/change-reviews.md` § "Every comment carries a link". rdm-core API: `ops::reviews::{resolve_review, ReviewResolution}`, `json::{CommentTargetJson, comment_target_to_json}` and `ReviewCommentJson.target`. Breaking: `json::review_to_json` takes a fifth `targets: &[CommentTarget]` argument, and `ReviewCommentJson` gains a field.

### Changed

- **Emacs reads create, status, commit, discard and done-line as JSON, and its status rules from rdm.** `rdm-create-item` builds the created item from `create --format json` (its `kind`, `roadmap`/`stem`/`slug`, `ref` and `review_ref`); `rdm--created-stem` and the typed-slug item synthesis are gone. `rdm status`, `rdm commit`, `rdm discard` and `rdm hook done-line` are JSON rows in `rdm--actions` and the `text` action kind is removed (a create is its own `create` kind, carrying `--no-edit` and `--format json`; `rdm-action-read-p` is renamed `rdm-action-json-p`). `rdm-plan-status`, `rdm-plan-commit` and `rdm-plan-discard` return rdm's parsed reply and echo a summary built from it; `rdm-copy-done-line` and `rdm-insert-done-line` use the reply's `line` (`rdm-item-done-line`). `rdm-item-identifier` returns the item's rdm-reported `:ref` (detail buffers opened from a bare item take it from `show`, review-target items from the target's `item_ref`), so a task's identifier — its detail buffer name, `Task:` field, copied identifier and staged messages — is now `task/<slug>` rather than the bare slug. `rdm-confirm-statuses` defaults to nil, meaning the terminal statuses `rdm describe` declares; `rdm-set-status` (its optional argument is now NOTE) asks for the note of any status rdm declares a flag for, so a task's `blocked` and `wont-fix` now ask for a reason; `rdm-review-resolve` asks for the applied commit when rdm declares that flag for the chosen comment status. New `rdm-terminal-values` and `rdm-value-flag` read those declarations. The client-side phase-number check is removed: the number reaches rdm, which reports a bad one.
- **Emacs review comments are line ranges, placed only from rdm's review JSON.** `rdm-review-comment-region` (`c`) anchors a comment on the body lines the selection touches (`review comment --line N` / `--line N-M`, numbered in the draft's `created_commit` body the buffer shows) instead of `--quote`/`--occurrence`; the package's client-side occurrence counting (`rdm-review-occurrence-starts`, `rdm-review-occurrence`) and its refusal of a selection inside an overlapping repeat are gone. A detail buffer places each comment only where the review JSON says: a current-body buffer at the resolution's `current` range, listing the comment un-placed in the Reviews section when rdm reports `current` null (a line range whose lines shifted or changed, or a quote rdm cannot place); the draft buffer at the review's `created_commit` at `range_start`/`range_end` when `body` is `original`, so a drifted comment keeps its original lines there; any other revision lists every anchored comment. Emacs no longer searches a body for a quote or re-locates a drifted comment: `rdm-review--occurrences`, `rdm-review--choose` and the extra `show --at` reads are removed, and `rdm-review-place` takes which body the buffer shows in place of the original body. The Reviews section, `K` and `rdm-review-show` name a line-range comment's lines and snippet.
- **Breaking (rdm-core API): search, tree and item JSON.** `SearchFilter.kinds: Vec<ItemKind>` (empty = every kind) replaces `kind: Option<ItemKind>`; `SearchResult` gains `status` and `item`; `json::phase_summary_to_json` takes the roadmap slug first; `tree::build_tree` takes a `&TreeFilter`; `TreeNode` gains `item_ref`/`review_ref`; `ops::task::TaskFilter` gains `active`; `RoadmapJson`, `PhaseJson`, `TaskJson`, `RoadmapSummaryJson`, `PhaseSummaryJson`, `TaskSummaryJson` and `SearchResultJson` gain the fields above. Each new field breaks struct literals (`TaskFilter { .., ..Default::default() }` keeps compiling). Human, table and markdown output are unchanged.
- **Emacs reads search, active work, item refs and progress from rdm.** `rdm-search` asks rdm for `--type roadmap,phase,task` (a review hit no longer uses up the limit), offers each hit by its `ref` and builds the item from the hit's structured fields, annotated with kind and status; the client-side kind filter, identifier split and duplicate disambiguation are gone. The `Done:` picker makes one `rdm tree --active` call and offers what rdm returns by each node's `ref` — no status list and no reference built in Emacs — and a roadmap worktree's phases come first by their `roadmap`. Every item built from rdm's JSON (pickers, detail buffers and their phase rows, the `Done:` picker, review targets) carries `:ref` and `:review-ref`, and the review layer passes `:review-ref` to `review --on`; `rdm-review-item-target` is removed. The mode line renders a roadmap's `done_phases`/`total_phases` from `roadmap show`, so a `wont-fix` phase now counts as done.
- **Emacs reads worktree fields from rdm.** `rdm-worktree-add` passes the item's rdm-reported `:ref` (a detail buffer's item, a roadmap buffer's phase row, or a picked candidate — a picked roadmap is now a roadmap candidate) and refuses an item without one; the worktree-id encoder `rdm-worktree-id` and decoder `rdm-item-parse-worktree-id` are gone. The modeline fills from one `worktree current` read (now given `--project`), reading the item and its status or roadmap progress from the reply instead of a second `show`. `rdm-insert-done-line`'s preselection and `rdm-next`'s worktree roadmap read the reply's `ref`, `kind` and `roadmap`, and `rdm-git-preselect` takes the reply plist instead of an item string. The `worktree-remove` action is a JSON read, and `rdm-worktree-remove` returns the removed worktree.
- **Breaking (rdm-git API): `worktree::remove` returns the removed worktree.** It returns `Removed { info, branch_deleted }` instead of `()`; `WorktreeInfo` and `CurrentWorktree` gain `item_ref()`, parsing the stored item string.
- **`review list` is newest first.** `rdm review list` and rdm-server's `GET /projects/:project/reviews` sort by `created`, most recent first, with ties broken by review id (descending), so the first entry is the newest match for every filter, `--mine` and `--author` included. `review requests` keeps its id order.
- **Emacs reviews read their metadata from rdm.** The review layer no longer resolves the review author, sorts drafts, hard-codes comment statuses or builds target references: your draft is the first one `review list --mine` returns (or `--author` when `rdm-review-author` is set, which `review start` then also receives — nil leaves both to rdm), a comment is closed when rdm's `closed` says so, the resolve prompt offers the statuses `rdm describe review` declares (so `open` re-opens a comment), and every target reference shown or handed off is rdm's `target.ref`. `review update` is read as JSON: `rdm-review-resolve`, `rdm-review-close` and `rdm-review-dismiss` return the updated review. `rdm-review-target-string` is removed.
- **Emacs `rdm-doctor` and the applied-commit prompt defer to rdm.** `rdm-doctor` reads the version and the binary path from the `rdm info` reply it already makes, naming the rung that located the command (`… (located via RDM_BIN)`), and no longer runs `rdm --version`; when `rdm info` fails the Binary line says so and Version is `unknown`. `rdm-review-resolve`'s applied-commit prompt pre-fills the literal `HEAD` and passes it through unchanged, so rdm resolves it in the review target's repository — the source repo for a `change` review, the plan repo otherwise — instead of the package running `git rev-parse HEAD` in the plan root. `rdm-review-plan-head` is removed.
- **Tag lists are normalized.** Every tag list rdm writes — `roadmap`/`phase`/`task create --tags`, `update --tags`, `--add-tag` and `--remove-tag` (and rdm-server's create and update endpoints, which share the core ops) — is normalized in core: elements are trimmed, empty and whitespace-only elements are dropped, and duplicates are removed (keeping the first occurrence; matching stays exact and case-sensitive). So `--tags "a, ,b"` stores `["a", "b"]`, and a list that normalizes to nothing stores no tags — as a side effect, `update --tags ""` now leaves an item with no tags.
- **Emacs tag edits are one incremental call.** `rdm-edit-tags` issues a single `update --add-tag … --remove-tag …` instead of re-reading the tags with `show` and writing the whole list back, so a concurrent write in between is no longer lost, and it can now remove an item's last tag (the "keep at least one tag" refusal is gone). An edit naming no tags writes nothing and returns nil; otherwise it returns rdm's output rather than the new tag list. Tag text typed into the create and edit-tags prompts is passed to rdm as typed — rdm's normalization replaces the package's own trimming, and `rdm--split-tags` is removed.
- **Plan reviews anchor comments on line ranges.** Plan-mode reviewers read the document under review with `show --numbered` (`cat -n` for a free-form plan) and report the span a finding is about as `start_line`/`end_line` instead of a verbatim `quote`, and the persist ladder records it with `rdm review comment --line <start>-<end> --on-anchor-failure whole-document`, so a finding on a wrapped sentence keeps its anchor. The refuter checks a span like a quote (`lines_ok`; `false` strips it and the comment lands whole-document), a span past the end of the document lands whole-document with `anchor_state: line-out-of-range` and counts in `anchorsDegraded=`/`anchorsParkRequired=`, and the comment header's `anchor` gains the value `line`. Only the reviewed document is numbered; a roadmap unit no longer also gets its own document as `roadmapCommand`. Change reviews are unchanged. Workflow lib (`.claude/workflows/lib/review.mjs`) API: `stripSpan`, `findingLineSpan` and `persistRequestsAnchor`; `persistAnchorFor` also returns `line`. The `rdm-plan-review`, `rdm-revise` and `rdm-dispatch-phase` skills describe line-range anchors. Documented in `docs/workflow-schemas.md` § `FINDING` and § "Persisting a review".
- **The review persist ladder records why an anchor was lost.** A path-anchored finding is now persisted with one `rdm review comment --path … --quote … --on-anchor-failure whole-document` command instead of a shell `if … else` retry: when rdm refuses the anchor, the comment is stored whole-document with rdm's own reason in its `anchor_state` and the requested file in `intended_path`, and the ladder reads the reason from the command's JSON line. `anchorsDegraded=` still counts it, and `anchorsParkRequired=` now classifies it by that reason — only `outside-hunk` is benign; every other reason, including one this build does not know, parks — instead of matching the refusal's stderr text. Build-time drops are recorded with `--anchor-state path-missing` or `--anchor-state outside-hunk` (with `--intended-path` when an empty range dropped a known file — omitted when that path contains `@` or `#`, which rdm refuses there, so the comment is still written instead of aborting the ladder), and a finding with no quote with `--anchor-state whole-document`. The comment body's `anchor` header now records the requested anchor; the stored `anchor_state` is authoritative for whether it degraded. Workflow lib (`.claude/workflows/lib/review.mjs`) API: `ANCHOR_REFUSAL_BENIGN_TAIL_PATTERNS` and `isAnchorRefusalBenign` are removed in favor of `ANCHOR_REASONS_BENIGN` and `isAnchorReasonBenign(reason)`; `PERSIST_DEGRADED_REASONS` is reduced to the build-time reasons (`path-missing`, `outside-hunk`, `start-fallback`); `persistAnchorFor` also returns `intendedPath`. The `rdm-dispatch-phase` skill's persist prose says the same. Documented in `docs/workflow-schemas.md` § "Persisting a review".
- **Review findings evidenced outside the diff drive rework.** A finding whose anchor is refused as `outside-hunk` — its quote sits on a line, or in a file, the change never touched — no longer parks the phase at any severity, and neither does the empty-reviewed-range `outside-hunk` drop: the persist ladder prints `anchorsParkRequired=yes` only when an anchor was lost for another reason (`path-missing`, `ambiguous`, `quote-not-found`, …), whatever the finding's severity. The finding lands whole-document with its `intended_path` and a file-level `target`, and gates like any other: a `blocking` one yields `rework` and verdict `request-changes`. The refuter now grades scope by where the defect is, not where its evidence is, so "this new code is untested" (shown by an unchanged test file) or "you missed this file" stays in scope. `rdm-dispatch-phase` triage treats a comment with a `range`/`file` `target` or an `intended_path` as a SOURCE comment and dispatches it to an implementer with that file and link; its reply permalink needs `#L<line>` only when the fix lands on identifiable lines. The review's degradation note, its summary clause and the park refusal now point at each comment's stored `anchor_state` instead of the comment header. Documented in `docs/workflow-schemas.md` § "The anchor-degraded park signal" and § `VERDICT`.
- **Anchorless review comments show why they are anchorless.** The Reviews section on roadmap, phase and task pages replaces its unconditional "Whole document" label with core's reason (`comment_target`): "Whole document" (or "Whole file …") for a deliberate one, "Anchor lost: <reason>" (with the intended path when recorded) and a warning marker for a lost anchor, and "Anchor not recorded" for a comment written before `anchor_state` existed.

### Fixed

- **rdm-server no longer renders dead code-link hrefs for a local-path `source.repo`.** A code or commit link's permalink is now an `href` only when the project's `source.repo` is an `http(s)` URL; a local path renders the non-navigable span instead of a link that 404s against the server. The raw `_embedded.links` JSON is unchanged.
- **Change-review Referenced-by entries link to where the review renders.** A "Referenced by" entry for a `change/` review now links to the page of the item its plan implements (`#review-<id>` / `#comment-<id>-c<n>`) instead of the project page.
- **Emacs package (core).** `editors/emacs/` ships `rdm-core.el`, the foundation of an in-repo Emacs integration: it resolves the plan root, project, default branch and `rdm` binary for the current buffer (dir-locals, then the buffer's `RDM_*` environment as set by mise.el, then `rdm info`), and runs rdm asynchronously over pipes with JSON parsing and actionable errors. UI commands arrive in later releases.
- **Emacs read UI.** `rdm-roadmap`, `rdm-phase`, `rdm-task` and `rdm-search` pick plan items through `completing-read` (live `rdm search` per input when consult is installed), with candidates in the `rdm-item` completion category annotated with status or kind and tags, and embark actions to open an item, open it in another window, copy its identifier or copy its `Done:` commit line. Items open in read-only `rdm-view-mode` detail buffers that render the body (as Markdown when markdown-mode is installed), list a roadmap's phases as rows that `RET` opens, refresh with `g` and show a historical body with `rdm-view-at` (`--at`). `rdm-next` opens a roadmap's next actionable phase. Under evil the detail buffer starts in normal state with `RET`, `gr`, `q`, `y` and `gd` bindings. consult, embark, evil and markdown-mode are all optional.
- **Emacs write actions.** `rdm-dispatch` (`x` in a detail buffer, with or without evil, and `x` among the embark actions on a picked item) is a transient over the item at point: *Status* offers every status value `rdm describe` declares for the item's kind (`blocked` asks for a reason; `done`, `wont-fix` and discard ask for confirmation), *Edit* adds and removes tags while keeping every tag you did not touch (such as `needs-plan-review`), and *Plan repo* runs `rdm status`, `rdm commit` and `rdm discard --force`. A write rdm refuses shows rdm's own error, and open detail buffers refresh after a write. Every rdm process the package runs carries `RDM_SESSION` (the new `rdm-session` option; one id per Emacs instance by default), so the transient's status, commit and discard cover exactly the changes made from that Emacs.
- **Emacs create and body editing.** `rdm-dispatch` gains a *Create* group, offered with or without an item: create a roadmap, phase or task by answering slug, title and comma-separated tags (and a phase's optional number) in the minibuffer, then write the body in a `*rdm compose*` buffer (Markdown when markdown-mode is installed), which is piped to rdm on stdin. A new phase goes into the roadmap in context (the item's roadmap, or a phase's parent), else one you pick. The *Edit body* suffix opens the item's current body in the compose buffer; submitting writes it, and emptying the buffer clears the body. `C-c C-c` submits and `C-c C-k` aborts; under evil the compose buffer opens in insert state, with `ZZ`/`ZQ` in normal state. The same commands (`rdm-create-roadmap`, `rdm-create-phase`, `rdm-create-task`, `rdm-edit-body`) work without the transient, and `rdm-compose` takes a caller's own submit function.
- **Emacs `Done:` trailer.** `rdm-insert-done-line` picks an in-progress, needs-review or reviewed phase or task and inserts `rdm hook done-line`'s line at the trailer position of a commit message (before the comment lines, appended to an existing trailer block), pre-selecting the current rdm worktree's item. magit commit buffers offer it on `C-c C-x d` (`gd` in normal state under evil); nothing is inserted automatically. It warns, without blocking, when committing off the default branch.
- **Emacs worktrees and modeline.** `rdm-worktree-list` picks one of the code repo's rdm worktrees and opens it, `rdm-worktree-add` creates (or reuses) the worktree for the item at point or a picked task, phase or roadmap and opens it, and `rdm-worktree-remove` / `rdm-worktree-prune` remove one worktree or every done one after confirming (prune shows its dry run first; a prefix argument also deletes branches, two also force). Worktrees open through project.el (`rdm-worktree-open-function`, `project-switch-project` by default), so one-tab-per-project setups dedupe the tab. `rdm-modeline-mode` adds `rdm-modeline-segment` to the mode line: the current worktree's item and its status (a roadmap worktree shows done/total phases), read from the item itself, cached per worktree, filled in the background and refreshed on save, on magit refresh and after every rdm write — it never runs rdm while the mode line redraws. `rdm-modeline-nano-segment` serves nano-modeline. The new `rdm-after-write-hook` runs after every successful write the package makes.
- **Emacs review display and resolution.** Detail buffers now show the item's draft and submitted reviews (`rdm-review-shown-states`): each anchored comment is an overlay with a fringe marker (a margin marker in a terminal), faced as resolved or drifted and dimmed once addressed or won't-fixed, and a trailing *Reviews* section lists each review with its open-comment count plus every whole-document comment, every roadmap-review comment scoped to one of its phases, and every comment whose anchor could not be placed. Anchors indexing the review's `created_commit` body are mapped onto the displayed text by quote search (by anchor context, then nearest the original offset, when the quote repeats), and byte ranges are converted over multibyte text. `K` describes the comment at point, `]c`/`[c` move between comments and `gA` marks one addressed or won't-fix with a reply and an applied commit pre-filled from the plan repo's HEAD (vanilla `K`, `M-n`, `M-p`, `A`). `rdm-review-requests` picks from `rdm review requests` and opens the target with its overlays. `rdm-dispatch` gains a *Review* group to show a review, open the requests queue, close a review as addressed (rdm's refusal while comments are open is shown as is), dismiss one, and hand one to the revision loop: `rdm-review-revise` calls `rdm-review-revise-function` with the review id, target, project and the command (`/rdm:revise <id>` by default, `rdm-review-revise-command-format`), and the default copies the command — the package never starts an agent.
- **Emacs review authoring.** In a detail buffer, select text and press `c` (visual state under evil; vanilla `c` with an active region) to leave a comment anchored to exactly that text: the selection becomes the comment's quote, and when the same text appears more than once in the body the package passes which copy you selected, so you never see rdm's ambiguity error. A selection reaching outside the body (the header, the *Reviews* section) is refused. `C` leaves a whole-document comment, and `gS` (vanilla `S`) submits your draft with a verdict picked from those `rdm describe review` declares, after confirming. Comments are typed in the compose buffer and go into your draft review, which `rdm-review-start` or your first comment starts (as `rdm-review-author`, by default `RDM_REVIEW_AUTHOR`, then `USER`). While you have a draft on an item, its detail buffer shows the text as of the draft's `created_commit`, the version rdm locates quotes in, and its header line says "Reviewing as of <sha>"; if starting the draft changes the text you had selected on (for example, a staged, uncommitted edit), the selection is discarded and you are asked to select again. After submitting, the buffer returns to the current text with the submitted review in its *Reviews* section, and a `request-changes` review shows up in `rdm review requests` and `rdm-review-requests`. `rdm-dispatch`'s *Review* group gains *Start draft review*, *Comment on document* and *Submit with verdict*.
- **Emacs package entry and autoloads.** `editors/emacs/rdm.el` is the package entry (`Package-Requires: ((emacs "31.1"))`), so a straight recipe over `editors/emacs/*.el` excluding the development-only `rdm-dev.el` installs the package, and every user-facing command is autoloaded: `rdm-create-roadmap`, `rdm-create-phase`, `rdm-create-task`, `rdm-plan-status`, `rdm-plan-commit`, `rdm-plan-discard`, `rdm-context-reset`, `rdm-view-at` and `rdm-review-show` join the pickers, `rdm-dispatch`, the worktree and modeline commands and `rdm-insert-done-line`. `(require 'rdm)` loads only the core; every optional package stays optional.
- **`rdm-doctor` for Emacs.** `M-x rdm-doctor` reports how rdm resolves for the current buffer in a `*rdm-doctor*` buffer: the `rdm` binary and where it came from (`rdm-bin`, `RDM_BIN` or `PATH`), its version (`unknown` while `rdm --version` is unavailable), the plan repo root and project and which rung supplied each (`rdm-root`/`rdm-project`, the buffer's `RDM_ROOT`/`RDM_PROJECT`, or `rdm info`), the default branch, whether `rdm info` succeeded, whether the buffer's environment came from mise.el (`mise-mode`), and whether the context resolves — reporting a failure instead of signalling it.
- **Emacs package documentation.** New `docs/emacs.md` covers installing the package with straight (`(rdm :type git :host github :repo "edpaget/rdm" :files ("editors/emacs/*.el" (:exclude "editors/emacs/rdm-dev.el")))`, plus a `:local-repo` form for development), the environment contract (`.mise.toml` and mise.el, dir-locals, the `rdm info` fallback, `rdm-session`, `rdm-doctor`), the command inventory with the evil keymap first and the vanilla bindings second, a suggested `SPC r` leader map, the soft-dependency matrix and how to run the Emacs suite locally. The README links it next to the plugin marketplace.

## [0.22.2] - 2026-09-25

### Added

- **Per-project config overrides.** `rdm.toml` accepts `[projects.<name>]` tables that override `dispatch.verify`, `gates.reviewed`, `plan_review` and `default_branch` for one project, in the same shape as the top-level keys (e.g. `[projects.web.dispatch] verify = "npm test"`). `rdm config set <key> <value> --project <name>` writes one, and `rdm config get <key> --project <name>` / `rdm config list --project <name>` report the value resolved for that project with its source (`project config` when the override applies). Resolution order is the environment override, then the project table, then the plan-repo-wide value, then the global config where the key allows it. Any other key with `--project` is refused with an error naming the project-scopable keys, and `--project` with `--global` is refused. `--project` is never inferred from `RDM_PROJECT` or `default_project`, so a plain `rdm config set` still writes the plan-repo-wide value. `rdm verify`, the `reviewed` gate, the `needs-plan-review` stamp and every `default_branch` consumer read it.

### Changed

- **`max_refutations` is now project-scopable.** `rdm config set max_refutations N --project <name>` writes `[projects.<name>] max_refutations`, and `rdm config get max_refutations --project <name>` / `rdm config list --project <name>` report it with source `project config`. The budget resolves `RDM_MAX_REFUTATIONS`, then `[projects.<name>]`, then the plan-repo-wide value, then the global config; a project `0` still means "grade nothing" and does not fall through. The `rdm-dispatch-phase`, `rdm-review` and `rdm-plan-review` skills and the Codex runtime now pass `--project` on their `config get max_refutations --raw` call, so the reviewed project's budget applies. `rdm config list` now shows a malformed `RDM_MAX_REFUTATIONS` in the shared `(error: …)` row form instead of `(invalid: …)`. rdm-core API: `config::resolve_max_refutations` now takes `(project, repo, global, env)` and returns the resolved value with its source.
- **`default_branch` now resolves per project.** The post-commit `Done:` hook's branch filter, `rdm phase update`/`task update` (the needs-review "nothing to review" warning and `--source` binding), `rdm review source`, the `change/` review merge-base and `rdm info` read `default_branch` for the command's project, so `[projects.<p>] default_branch = "develop"` serves a project whose trunk is `develop`. The hook takes its project from `RDM_PROJECT`, then `default_project`; with neither it uses the plan-repo-wide value, and a commit on a non-default branch still skips cleanly. The project frontmatter's `source.default_branch` still wins for the `change/` merge-base. These consumers now honor `RDM_DEFAULT_BRANCH`, which `rdm info` previously ignored. rdm-core API: `config::resolve_default_branch` is new.

- **The `reviewed` transition gate and the `needs-plan-review` stamp now honor `[projects.<p>]` overrides.** `rdm phase update`/`task update --status reviewed` and rdm-server's `PATCH` to `reviewed` resolve `gates.reviewed` for the item's project (`rdm config set gates.reviewed true --project <p>` gates one project only), and `rdm roadmap|phase|task create` resolve `plan_review` for the project the item is created in. `RDM_REVIEWED_GATE` and `RDM_PLAN_REVIEW` still win over every config layer. One behavior change applies even with no `[projects]` table: the gate now also honors the generic `RDM_GATES_REVIEWED` (below `RDM_REVIEWED_GATE`, which wins when both are set), so `RDM_GATES_REVIEWED=true` enables the gate and an invalid value such as `yes` fails every `phase update`/`task update` and every rdm-server phase/task `PATCH` — not only `reviewed` writes — with an error naming the variable, exactly as an invalid `RDM_REVIEWED_GATE` already did, because the gate is resolved on every update. rdm-core API: `config::resolve_reviewed_gate` now takes `(project, repo, env)` instead of `(env_value, config)`, `config::reviewed_gate_enabled_at` takes the project, and `config::resolve_plan_review` is new.

- **`rdm verify resolve` and `rdm verify run` now use the project's own `dispatch.verify` override** when one is set, falling back to the plan-repo-wide value, and now honor `RDM_DISPATCH_VERIFY` ahead of both (an empty or whitespace-only value — in `RDM_DISPATCH_VERIFY`, a project override, or the plan-repo-wide key — counts as unset and falls through to the next layer, rather than a command that passes without running anything). For a multi-line project override, the refusal suggests the `--project` form of `rdm config set`.

- **`rdm config get gates.reviewed` and `rdm config list` now report `RDM_REVIEWED_GATE`**, the environment variable the `reviewed` gate actually honors, with source `environment variable` — previously they reported only `RDM_GATES_REVIEWED`, so they could disagree with the gate. `RDM_REVIEWED_GATE` now wins over `RDM_GATES_REVIEWED` when both are set, so `config get` always reports what the gate enforces. `RDM_GATES_REVIEWED` and `RDM_PLAN_REVIEW` are now validated too: an invalid value of any of the three (anything but `true`/`false`) makes `config get` of that key fail with an error naming the variable; `config list` instead shows the error on that key's row and still lists every other key.
- **`review-consolidate` model step.** `rdm model resolve review-consolidate` resolves the model and reasoning effort for the review pipeline's new consolidator. It defaults to the `large` tier, is clamped up to `[models] review_floor` like the other review steps, and can be overridden under `[models.steps]` (`review-consolidate = "<tier>"`). `rdm model show` lists it after the existing steps.
- **A persistent, overridable refutation budget.** The new `max_refutations` config key (repo or global, `rdm config set max_refutations N`) and the `RDM_MAX_REFUTATIONS` environment variable set how many consolidated review units (distinct defects) a review run grades with a refuter. `0` is a real value meaning "grade nothing", not "unset". `rdm-do --auto`, `rdm-dispatch-phase`, `rdm-autopilot`, `rdm-review` and `rdm-plan-review` accept `--max-refutations N`, and the skills that call a review engine read the config key when no flag is given. The Codex runtime resolves the budget the same way (spec, then `RDM_MAX_REFUTATIONS`, then config) and records the result in its run journal. Precedence: `docs/file-formats.md` § "`max_refutations` precedence".

### Changed

- **The review pipeline now merges duplicate findings before refuting them.** When several reviewers report the same defect, one consolidator agent groups their findings, so the defect uses one refuter and one refutation-budget slot instead of one per duplicate. The agent only assigns finding ids to groups and never rewrites a finding. Each merged finding keeps the text of its highest-confidence member, takes the most severe member's severity and the highest member confidence, and carries `concerns`, `mergedFrom` and `clusterWhy`. A finding with no duplicate comes through unchanged. If the consolidator fails or returns an invalid grouping, the review continues with every finding separate, as before. The review `budget` gains `consolidated`, `collapsed` and `clustering` (`{ ran, retried, failedOpen, reason }`). `produced` still counts the raw findings. The review engines, `rdm-dispatch-phase`, `rdm-review`, `rdm-plan-review` and the Codex runtime accept the resolved `consolidateModel`/`consolidateEffort` and pass them to the consolidator.
- **A merged review finding now says what was merged and why.** A persisted review comment for a finding the consolidator merged names the dimensions that reported it, the member finding ids and the consolidator's reason for grouping them; a finding with no duplicate is persisted exactly as before. The review OUTCOME's `reviewBudget` carries `consolidated`, `collapsed`, `clustering` and `everFailedOpen` (true when any round's consolidator failed open), and the standalone code review's summary names a collapse (` [consolidated: N findings into M units]`) or a failed consolidator (` [consolidation failed open]`). The `rdm-review` and `rdm-plan-review` skills replace their "dedup" instruction with the same consolidation step: group findings that are one defect after the finders report, refute each group once, and merge by the same rule.

## [0.22.1] - 2026-09-24

### Changed

- **The distributed Claude skills (`rdm agent-config claude --skills` and the plugin) now run the same Workflow engines rdm's own repo does.** `rdm-autopilot` rates unestimated phases with an `rdm-wf-estimate` pre-pass before its drive loop. `rdm-dispatch-phase` (and `rdm-do --auto`) reviews the plan with `rdm-wf-plan-review` instead of waiting for an external approve review; `rdm-do`'s interactive mode still waits for a human. `rdm-review` now reviews only the committed range of the item's existing registered worktree (resolved with `rdm review source` and pinned by base and head — uncommitted changes and the current checkout's history are no longer reviewed, and its `reviewed` gate needs an approved `plan/<slug>`), and delegates find/refute to `rdm-wf-review-refute-fix`, passing the resolved `review-find`/`review-verify` model and effort. `rdm-plan-review`, `rdm-estimate`, `rdm-backlog` and `rdm-document` are thin shims over their shipped engines. Every one of these skills takes optional `--rdm-bin`/`--project` arguments: the binary falls back to `$RDM_BIN`, then `rdm` on `PATH`, and the project falls back to the one given to `agent-config --project`, then rdm's own `RDM_PROJECT`/`default_project` chain. Previously these behaviours existed only in rdm's own `.claude/skills/` copies.

## [0.22.0] - 2026-09-24

### Security

- **A configured external diff driver or `textconv` filter can no longer be executed by rdm, nor make a modified file read as untouched.** `diff.external` (or a `.gitattributes` `diff=<driver>` filter's `textconv` program) replaces git's own diff machinery, so the change-review diff read used to *run* the operator's script during an operation rdm documents as read-only — and, because such a script rarely prints git's unified format, the hunk set came back empty and `rdm review comment --path` refused a genuinely modified file as "not touched by `<base>..<head>`". The diff read now passes `--no-ext-diff --no-textconv`, and rdm's git subprocesses additionally scrub `GIT_EXTERNAL_DIFF` and `GIT_CONFIG_PARAMETERS` from the child environment — the two configuration layers a command-line flag cannot reach.

- **A `--path` whose filename contains a glob metacharacter no longer anchors a comment into a different file's hunks.** A diff pathspec is a glob by default, so `--path 'a?b.txt'` matched a modified sibling `axb.txt` and returned *its* hunks: the comment was accepted against a file the reviewed range never touched, and the stored anchor's `start_line`/`end_line` and `rdm:src/` permalink described that foreign file. The pathspec is now literal, so such a path is correctly refused as untouched, and the content read and the diff read can no longer disagree about which file is under discussion.

- **The review-persist command ladder now creates its scratch JSON with `mktemp` and deletes it.** It previously redirected `rdm review start --format json` into a fixed basename suffixed with the shell's PID under `$TMPDIR` — a predictable path in a world-writable directory, written with `>`, which follows a symlink, so a symlink planted there beforehand turned the redirect into an arbitrary-file overwrite running as the agent's user. `mktemp` creates the file itself with `O_EXCL` and mode 600, and the ladder removes it once the review id has been read.

- Reject malformed stored change-review head/base identities before source access and protect Git revision argument boundaries, preventing option injection and unintended file writes during review reads. Document the public revision-resolution API's matchable error for unsafe revision inputs.

- The review-persist workflow no longer lets a review target containing shell metacharacters (`$(...)`, backticks) execute arbitrary commands when the agent runs the emitted `rdm review start`/`rdm commit` lines — the target is now shell-quoted like every other untrusted value the writer emits.

- Removed the unused, unguarded, unquoted `worktreeRef`-based checkout entry from the review-persist writer (`persistReviewCommands`); no caller ever supplied it, and it was missing the failure guard and shell-quoting the sibling `source` entry has. The only supported checkout-entry path for a persisted review is the existing guarded, quoted `opts.source` branch.

### Added

- **`rdm cost report --roadmap <slug>` reports what a roadmap cost and which phases dominated.** It joins every run record of the roadmap to its Claude Code session by time window: an `Agent` subagent or Workflow agent counts toward the phase whose unit window contains the main-session line that launched or returned it, and the main session's own turns count by their own timestamps, so the orchestrator's spend inside a unit counts toward that phase. It prints roadmap totals per model and token class; one row per phase with tokens by class, attempts (a rework re-dispatch adds to the same phase) and wall clock, ordered by total tokens; the run overhead spent between units; itemised unattributed spend (errored Workflow agents, units that never ended, and sources with no anchor, listed once per session); and a count of the spend in the same sessions that falls outside the roadmap's runs, which is excluded from every total. Each session is read once, even when two runs share it. An open run is labelled incomplete, a run whose session is gone is reported as missing while the rest of the report prints, and a run with no session is reported as unjoinable. `--format json` gives the same data as structured output. Tokens only. See `docs/run-accounting.md`.

- **`rdm run` records what an autonomous-lane run drove, in which session, and when.** A run record (`projects/<project>/runs/<id>.md`) names the driver (`autopilot` or `dispatch-phase`), the roadmap or task it drove, the invocation arguments, the Claude Code session it ran in, its start and end times, its stop reason and its status (`open`, `closed` or `abandoned`), plus one entry per dispatched unit with the phase stem (or task slug), an attempt ordinal (a rework re-dispatch is attempt 2), the outcome, and start and end timestamps. Six commands: `rdm run record` (prints only the new id, so `id=$(rdm run record …)` captures it), `rdm run unit-start` / `rdm run unit-end` around each dispatched unit, `rdm run close --stop-reason … [--status abandoned]`, and `rdm run list [--roadmap <slug> | --task <slug>]` / `rdm run show`, each with `--format json`. The session is `--session-uuid` if given, else the raw `CLAUDE_CODE_SESSION_ID`, else none — and a run with none says it cannot be joined to spend. A run never closed still loads and is labelled incomplete, as is a unit that never ended; a run whose roadmap was later deleted still loads. Every write is staged like any other rdm mutation. Runs are not included in `rdm search`; use `rdm run list`. `rdm describe run` documents the format.

- **Autopilot and dispatch runs now write run records.** `rdm-autopilot` opens a run with `rdm run record` before doing anything else, passes its id to every `rdm-dispatch-phase` unit as `--run <id>`, and closes it with the stop reason on every stop path, committing `chore(plan): close run <id>`. `rdm-dispatch-phase` records a `unit-start`/`unit-end` entry per unit, so a rework re-dispatch shows up as attempt 2. Dispatched standalone or through `rdm-do`, it opens and closes its own single-unit run. Accounting is best-effort: a failed `rdm run` call logs a warning and never changes how the run proceeds. Applies to the shipped skills (`rdm agent-config claude --skills`, the `rdm` plugin) and this repo's dogfood copies.

- **`rdm cost` reports what a Claude Code session spent, in tokens.** `rdm cost --session <uuid>` prints the session's tokens per model and per token class (uncached input, output, 5-minute and 1-hour cache writes, cache reads), plus a per-source breakdown: the main session, each `Agent` subagent (nested ones included) and each Workflow agent, each with the main-transcript timestamp it is anchored to. `rdm cost --workflow-run <wf_id>` narrows the report to one Workflow run's agents, and a bare `rdm cost` reports the current session from `CLAUDE_CODE_SESSION_ID`. `--format json` gives the same report as structured data. The session is found under any project directory, worktree ones included. A request counted by two sources is counted once. Sources that cannot be anchored are still counted and listed as unanchored. Errored and cached Workflow agents are flagged. A malformed Workflow sidecar is skipped with a warning naming its path. The sidecar's `totalTokens` is shown but never counted. It reads only local files under `$CLAUDE_CONFIG_DIR` (or `~/.claude`), needs no plan repo, and reports tokens, not dollars. See `docs/run-accounting.md`.

- **`rdm-core` now exposes per-model, per-token-class token accounting over Claude Code transcript text** (`rdm_core::usage`). `parse_transcript` turns already-read transcript lines into deduped per-request usage across five token classes (uncached input, output, 5-minute and 1-hour cache writes, cache reads), deduping by `requestId` with the last line winning and the first position and timestamp kept. A request whose final usage is all zero is excluded and reported as a `UsageWarning` rather than counted as a zero observation. `UsageLedger` aggregates requests per raw `message.model` string, with request counts and totals, over all requests or only those inside a half-open `[start, end)` time window. Tokens only, no pricing. `rdm-devtools`' measurement instruments now use this implementation instead of their own.
- **New reference document `docs/authoring-grammar.md` specifies the canonical grammar for roadmap and phase body documents, the inventory of sections appended by skills and workflows, and the acceptance-criteria rubric that makes ACs actionable for autonomous implementation.**

- **A phase or task's `reviewed` review is now scoped to its own commits, not every earlier phase's in a shared roadmap worktree.** `rdm phase update`/`task update` gain an explicit, write-once `--start-commit <sha>` flag that records the item's starting commit (`started_head`), independent of `--status` — it may be passed alone or combined with any status transition in the same call. `--start-commit` must be a full 40-lowercase-hex-character SHA that resolves to a commit in the item's registered worktree (or an explicit `--source <path>`, when given); a malformed or unresolvable value is refused before anything is written, naming the rejected value and, for the existence check, the repository it was checked against. A second `--start-commit` against an item that already has a recorded value is refused, naming the existing value; the original is left untouched. `rdm review source` and the gated `reviewed` write default their review `base` to the recorded `started_head` instead of the merge-base with the default branch. With no `started_head` recorded — or with one that is no longer an ancestor of HEAD, e.g. after the roadmap or task branch was rebased or an earlier commit amended — `base` falls back to the merge-base, and the response's `baseNote` field names why. An explicit `--base` still overrides. The `rdm-dispatch-phase` skill records the start commit from its already-pinned head immediately before an item's first implementer dispatch, skipping when one is already recorded.
- Codex skill installation now includes a self-contained explicit runtime at `.agents/rdm-runtime` (also supported by `--user`), with the canonical review, plan-review and estimate dependencies. Automated skills remain disabled. Rust/nextest now owns the migrated review, model, estimate and spike regressions, plus process/session and foreign-installation coverage; no `verify-*.sh` runner is required for these checks.

- **`rdm agent-config claude --skills` and `--plugin` now ship all five Workflow engines, not one.** `rdm-wf-plan-review`, `rdm-wf-estimate`, `rdm-wf-backlog` and `rdm-wf-document` were previously local to rdm's own repo because every rdm command they build or name in an agent's prompt hardcoded rdm's own development build path (`./target/debug/rdm`) and rdm's own project name — commands that would name a binary absent from a downstream tree. All four now take the rdm executable and the project as runtime arguments (`rdmBin`, defaulting to a plain `rdm` on `PATH`; `project`, optional, emitting no `--project` flag at all when omitted), the same contract `rdm-wf-review-refute-fix` and `rdm-wf-estimate` already used, with an invalid value refused before any agent runs. A downstream consumer can now invoke the plan-review, estimate, backlog and documentation passes from the installed plugin or the emitted skills tree. `--skills` emits 17 files (was 13) and `--plugin` 17 (was 13).

- **A code review's refuter now grades whether a surviving finding is within the approved plan's scope, and an out-of-scope finding no longer blocks the review.** When a code-mode review is associated with an approved implementation plan, the refuter that already fetches that plan for its grading is now also asked whether the defect is in behaviour the plan actually changed, and whether an adequate fix stays within what the plan changed. A finding graded `inScope: false` is never dropped — it still survives as a confirmed, real finding and is always recorded — but it can no longer make the outcome `rework`/`escalated`; it must be filed as future work instead of gating this dispatch. Findings with no associated plan, plan-mode reviews, and anything not graded for scope are unaffected. The persisted review comment now carries a seventh header line, `inScope`, alongside the existing six.

- `rdm-dispatch-phase` now resolves the planner and implementer model from the phase or task's own `model` tier (`rdm model resolve plan --tier <T>` / `implement --tier <T>`, or with no `--tier` for an untiered item or a task) instead of silently inheriting the driving session's model — so a `large`-tier phase's planner and implementer both actually run at the cost/capability the tier implies.

- **A single prose procedure now drives one phase or task end to end, and leaves the trail that explains the result.** `rdm-dispatch-phase` is no longer a shim over a fixed pipeline: it plans, has the plan reviewed, implements, verifies, code-reviews, triages every comment with a reasoned reply, and writes the terminal `reviewed` status through rdm's own gate — recording an approved `plan/<slug>`, the review that approved it, a `change/<sha>` review, and one `addressed` (with the fixing commit) or `wont-fix` resolution per comment. A human's review of an agent's change and the review tool's own are read and resolved identically: neither the plan-approval wait nor the triage loop ever asks who wrote the review. Both the resume check and the triage loop read only the reviews that belong to the item being driven — its own document, its plans, and the changes recorded against them — so a pending review on some other roadmap is never picked up, never "fixed" in the wrong worktree, and never blocks this item's terminal write. `rdm-do` (both modes) and `rdm-autopilot` now enter this one procedure instead of carrying their own dispatch wiring.

- **`rdm project update` configures a project's source code repository.** `--source-repo <locator>` records the repository that `rdm:src/` links and `change/<ref>` reviews resolve against, `--source-branch <branch>` sets the branch a link with no `@<rev>` falls back to, and `--clear-source` removes both. `rdm project show --format json` now reports the configured source. Until now nothing in the CLI could write it at all, so a project's permalink trail could only be made resolvable by hand-editing the plan repo.

- An explicit Codex runtime reviews real implementation plans and pinned code ranges through canonical review logic, and previews or applies roadmap estimates using isolated session-scoped plan commits. Host model bindings respect core tiers/review floors and a single guarded review-target snapshot; private durable evidence and conservative recovery stop on incomplete reviews or uncertain writes. `rdm model resolve --format json` exposes the resolved step, tier and model. Estimate completion verifies committed content and a settled session journal rather than trusting commit exit status alone. Conditional estimate updates reject concurrent document edits; cancellation stops direct subprocesses and prevents later writes or successful finalization. Reviewers may recover from ordinary nonzero shell lookups without masking interrupted commands or failed Codex turns. Automated skills and review-gate writes remain outside this runtime.

- An opt-in Codex orchestration spike exercises canonical review and estimation with read-only Codex sessions and isolated plan fixtures, with credential-free process-contract tests. Production Codex automation remains outside the supported manual lane.

- Codex handoffs verify rdm's automatically captured review SHA and branch against the implementation worktree; the documentation distinguishes the manual pending-review lane from the retired automatic stop-hook safety net.

- Codex agent configuration with `AGENTS.md` and four discoverable manual skills: roadmap authoring, implementation with independent-review handoff, document revision, and explicit landing. Repository dogfooding now includes a rebuild-before-use entrypoint and setup guidance; unported workflow skills are reported rather than emitted as working support.
- **Reviews can now target code, not just documents.** `rdm review start --on change/<sha>` (or `--on change/HEAD` from inside a source checkout) opens a review of a *change* in the project's source repository: the revision is rev-parsed to a full 40-character SHA and pinned, the base it is diffed against is recorded (`--base <rev>`, else the merge-base with the project's default branch — a missing merge-base is an error naming `--base`, never a silent fallback), and the branch the change was on is stamped so later drift is measured against it. Comments anchor into the source repo with `rdm review comment <id> --path src/lib.rs --quote "…"`: the quote is located in that file's content *at the reviewed head* (read from git's object database, so a dirty or differently line-ending-normalized checkout can't flip a match) and must overlap a hunk the change touches — a quote outside every touched hunk is refused with the nearest one named, and a path the change never touches gets its own distinct message. `rdm review show` then reports each anchor `resolved` (the tip still has every occurrence the quote had at the reviewed head, so code that merely moved still reads as resolved), `drifted` (the tip holds fewer of them — including the case where the anchored occurrence was edited away while an unrelated duplicate elsewhere in the file survived), or `unresolved` (the path is gone), and emits a head-pinned `rdm:src/<path>@<head>#L<start>-L<end>` permalink per anchored comment that `rdm link resolve` accepts — derived from the stored anchor alone, so it renders with no checkout present. A change review records the implementation plan it implements, either explicitly via `--implements rdm:plan/<slug>` or inferred from the worktree's item when it has exactly one `approved` plan (zero or several is an actionable error naming the candidates); `rdm plan show` lists those reviews under a `change_reviews` list kept distinct from reviews *on* the plan, and `rdm backlinks phase/<roadmap>/<stem>` reaches them through the plan. `rdm review list --on change/<sha>`, `rdm review requests`, and `rdm search --type review` all treat the new kind like any other. Two deliberate boundaries: the plan repo's review files embed **nothing** from the source repository beyond the quote the reviewer chose (a `file-quote` anchor stores no surrounding context — duplicate quotes are disambiguated with `--occurrence` and the recorded line range), and the source repository is **never written to** — every interaction goes through a read-only port that spawns only `git rev-parse`/`merge-base`/`show`/`diff`. When no source checkout is reachable the read path degrades: `rdm review show` still prints the review, reports its change anchors unresolved, and says why in a `source_verification_skipped` note — while `rdm review comment --path` fails loudly rather than storing an anchor nothing checked. One consequence outside the review surface: `rdm roadmap create change` is now rejected as a reserved slug (alongside the existing `task`, `plan`, and `src` reservations) with an actionable error, since `change/<sha>` now names a review target. Design record in `docs/change-reviews.md`.
- **rdm can now refuse to mark work `reviewed` unless the review records actually exist.** Turn it on per plan repo with `rdm config set gates.reviewed true` (repo-only; `RDM_REVIEWED_GATE` overrides it, and it ships **off**, so nothing changes until you opt in). With it on, `rdm phase update --status reviewed` and `rdm task update --status reviewed` refuse unless all three of these hold: an `approved` implementation plan implements the item; a `change/` review with verdict `approve` records `implements` pointing at that same plan; and the item's worktree, if `rdm worktree` knows one, is clean. The three are checked in that fixed order so the first failure you see is the most specific one you can act on, and each refusal names both the record that is missing and the exact command that creates it — a superseded plan, for instance, tells you to write a new plan rather than sending you chasing a change review on a dead one. Worktree checking is fail-closed: a worktree rdm cannot inspect is reported as unobservable, never assumed clean, and because worktrees are keyed per roadmap a sibling phase's uncommitted edit will block your phase — the refusal names the dirty paths so you can tell instantly that the dirt was not yours. The `gates.reviewed` / `RDM_REVIEWED_GATE` answer is resolved by one shared rule, so the CLI and the HTTP server can never disagree about whether the gate is on — an HTTP `PATCH` setting `status: reviewed` against an ungated item comes back `409 Conflict` carrying the same actionable refusal the CLI prints. Only surfaces that accept a caller-supplied status are gated (the CLI and the HTTP server); the `rdm review restamp` path, the `Done:` post-merge/post-commit hook path, and rdm's own task consolidate/merge writes are deliberately left ungated and can never write `reviewed`. In a build with rdm-cli's optional `git` feature disabled there is no worktree to resolve, so the worktree precondition is simply never applicable — preconditions (a) and (b) still enforce, and the `phase update` / `task update` surfaces are identical in both builds. Design record, including the ungated allowlist, in `docs/core-enforced-gates.md`.

- `--override-gate "<reason>"` on `rdm phase update` and `rdm task update`: an operator's audited bypass of the `reviewed` gate. It waives the plan and change-review checks **only** — a dirty worktree still refuses, and the refusal says so — and it requires `--status reviewed`, so passing it on any other transition is rejected rather than silently ignored. It equally requires the gate to actually be enforcing: passing it while `gates.reviewed` is off is refused too, naming both remedies (drop the flag, or turn the gate on), because a bypass rdm cannot record is not a bypass it will pretend to honor. An empty reason is refused. The reason, who did it (resolved the same way a review's author is) and the date are recorded in a `gate_override` block on the item, shown by `rdm phase show` / `rdm task show` in both text and JSON, and cleared automatically the moment the item leaves `reviewed` — so a stale override can never authorize a second `reviewed` write. It is operator-only for a human, with one narrow exception: the `rdm-dispatch-phase` orchestrator may also pass it, but only to override a stale-change-review refusal on a delta that changed no executable behavior since an already-approved review, naming the review id and both HEADs in the reason. The autopilot loop may still never emit it.

- New `rdm verify` command family over the existing `dispatch.verify` key. `rdm verify resolve` reports the configured verification command or the literal `unresolved` (always exit 0 — it is a query). `rdm verify run` executes it and reports `{resolved, command, exit, tail}`, with the last 4000 characters of merged stdout+stderr, running inside a plan item's worktree when you pass `--item <roadmap>/<phase>` / `--item task/<slug>` / `--item <roadmap>`. Exit codes: `2` when nothing is configured, the command's own exit code once it runs (so `rdm verify run && …` composes), and `1` when the command was killed by a signal — fail-closed, because an unrunnable verification is never a pass. A multi-line `dispatch.verify` value is refused with a pointer at putting the steps in a script. Both subcommands read the key through the same accessor `rdm config get dispatch.verify --raw` uses, so the two can never disagree. Discovering a command from CI config or `CLAUDE.md` is deliberately *not* part of this: it stays an agent step whose result is written into the plan document, never into config.

- `rdm phase show` / `rdm task show` (and `rdm describe`) surface the new `gate_override` field. An item that was never overridden serializes exactly as before — the key is omitted entirely — so existing tooling reading these payloads is unaffected.

- `rdm-wf-review-refute-fix`'s opt-in `persist` step now records a code review onto `change/HEAD` — the code itself — instead of onto the phase or task document. It enters the item's worktree first (so `change/HEAD` means the right thing), anchors each finding whose reported location names a real source file with `--path`, and keeps the prefixed item ref (`phase/<roadmap>/<stem>` / `task/<slug>`) as a named fallback that `review start` retries with if the change target is rejected, so a persist never aborts and loses the audit trail. An explicit `persist: { on: '<ref>' }` still overrides both.

- Both review workflows can now **record their findings as a real rdm review** instead of leaving them in an ephemeral run result. Pass `persist: { on: '<ref>' }` (or just `persist: true` to derive the target) to `rdm-wf-plan-review` or `rdm-wf-review-refute-fix` and the run opens a review on the item, writes one comment per surviving finding, submits it with a mapped verdict (`reviewed` → approve, `rework`/`escalated` → request-changes), and commits it — so an agent's review is the same artifact, in the same place, as a human's, readable with `rdm review show`. Findings now carry an optional verbatim `quote`, which becomes a real anchor on the comment (`rdm review show` reports it `resolved`); the refuter checks the quote against the reviewed text and clears a stale one, and a finding with no quote simply becomes a whole-document comment. Comment bodies start with a fixed `severity` / `confidence` / `refuted` / `unrefutedReason` / `dimension` / `finding-id` header so the finding metadata survives the round trip. Persisting is **opt-in and off by default**, so every existing caller is unaffected. Plan review's round number, repeat set, and round-3 escalation cap come from the prior reviews the caller supplies (`priorReviews`, sourced from `rdm review list`) whether or not the current pass itself persists — persisting only determines whether THIS pass adds to that history for a later one to read; the `## Plan Review Round N` note plan review renders is a human-readable log only and is never read back. A unit's result now distinguishes a caller who supplied `priorReviews: []` (looked, found none — genuinely round 1) from one who omitted `priorReviews` entirely (cannot know the round): the latter sets `roundUnknown: true` on the unit and adds a `[round unknown: …]` clause to its summary, so a review that cannot verify its own round number no longer silently reports round 1 as though it had.

- New `rdm plan` command family: `create` (with `--implements phase/<roadmap>/<stem-or-number>` or `--implements task/<slug>`, and an optional `--supersedes plan/<slug>`), `show`, `list` (filterable with `--implements` and `--status`), `update`, and `delete --force`. Every subcommand supports `--format json`, and `plan create --format json` prints the created plan so a script never needs a follow-up `show`. The body contract matches `task` exactly: `--body` is authoritative and stdin is read to EOF on `create` only, `update` never reads stdin at all, `--body ""` against a non-empty body is refused, and `--clear-body` is the explicit opt-in. There is no `--status` flag on `plan update` — a plan's status is derived from reviews and from a later plan's `--supersedes`. `rdm phase show` and `rdm task show` now list the plans implementing them (a `plans` array under `--format json`, omitted entirely when there are none, and a `Plans:` line in the human and markdown views), and `rdm plan show` lists the reviews targeting the plan. Deliberately not included: `rdm search --type plan` (plans are not indexed by search), `plan show --at <sha>` (a review on a plan already reads its historical body, so `rdm review show` covers that need), a `plan` entity in `rdm describe`, and any rdm-server plan routes, detail views, or review forms.

- `rdm-core` can now create, list, filter, update and delete plan documents, and derives a plan's status from reviews rather than keeping a second source of truth. `ops::plan` adds `create_plan`/`list_plans`/`filter_plans`/`plans_implementing`/`update_plan`/`set_plan_status`/`delete_plan`. Creation validates that `implements` names an existing phase or task (a roadmap or plan reference is rejected) and normalizes a numeric phase identifier — `phase/auth/2` — to the roadmap's canonical stem, so `plans_implementing` matches either form. Submitting a review on `plan/<slug>` with verdict `approve` marks the plan `approved`, `request-changes` marks it `changes-requested`, and `comment` leaves it alone; creating a plan that names an earlier one in `supersedes` marks that one `superseded`, flipping only the plan actually named. `superseded` is terminal, so a later approve on a stale plan never downgrades it, and a submit whose plan target has since been deleted still succeeds — the review is the durable record and a derived write that cannot land never fails it. Still `rdm-core`-only in this change — no CLI or server surface creates a plan yet.

- `plan/<slug>` is now a fourth reference kind, recognized everywhere the existing three are: `rdm review start --on plan/<slug>`, `rdm:plan/<slug>` links inside any body, and `rdm link resolve` / `rdm link check` / `rdm link list --on` / `rdm backlinks`. Plan documents live at `projects/<project>/plans/<slug>.md` and carry a required `implements` reference to exactly one phase or task, an optional `supersedes` reference to an earlier plan, and a `draft`/`approved`/`changes-requested`/`superseded` status — the on-disk format is documented in `docs/file-formats.md`. Two consequences are visible right away: `rdm roadmap create plan` is now rejected as a reserved slug (alongside the existing `task` and `src` reservations) with an actionable error, and `rdm review start --on plan/<slug>` now reports a missing plan target rather than an unknown link kind. **No plan document can be created yet** — the `rdm plan` command family arrives in a later change — and `rdm-server` gets compile-keeping stub handling only (a plan-targeted review links to the project page; there are no plan routes, detail views, or review forms).

- Foundation for a new `rdm:` link scheme in `rdm-core`: `rdm:roadmap/<slug>`, `rdm:phase/<roadmap-slug>/<stem>`, and `rdm:task/<slug>` reference plan items using the same syntax as `Done:` lines and `rdm review --on`, and `rdm:src/<path>[@<rev>][#Lstart[-Lend]]` references a location in a project's source repository. A new `source: { repo, default_branch }` block on project frontmatter records the repository `rdm:src/` links resolve against. `rdm roadmap create` now also rejects the reserved slug `src` (alongside the existing `task` reservation) with an actionable error. This phase adds only the data model and parsing — no CLI surface or link resolution yet.

- `rdm-core` can now resolve the `rdm:` links the previous phase parses, and find what references a given item. `resolve_link` (and its narrower `resolve_item_link`/`resolve_code_link`) turns a parsed link into `Resolved::Item { exists }` (a dangling reference is never an error — just `exists: false`) or `Resolved::Code { rev, web_url, .. }`, applying the rev precedence explicit `@rev` > the containing phase/task's stamped `commit` > the project's `source.default_branch` > a hardcoded `"main"`, and building GitHub-style `#L5`/`#L5-L12` web URLs. `backlinks` scans every roadmap, phase, task, and review body/comment in a project for references to a target, returning stably-ordered entries. Still core-only — no CLI or server surface exposes this yet.

- `rdm:` links are now reachable from the CLI. `rdm link check [--on <ref>]` validates every link in a project (or one document — a roadmap scope checks only the roadmap's own body, not its phases), reporting dangling item links, malformed `rdm:` destinations, and code links whose path is missing at its pinned revision as three distinct, separately-labeled categories; it exits nonzero when anything is broken, so it's CI/agent-finalize friendly. Path verification only engages when `cwd` is inside a checkout of the *project's own configured* `source.repo` (matched by canonicalized filesystem path, or by the checkout's `origin` remote for a URL-form source) — never against whichever unrelated git repository (e.g. the plan repo itself) happens to contain the invoking `cwd` — and a pinned revision this checkout cannot resolve (e.g. a shallow CI clone) is treated as inconclusive rather than reported as a deleted file; every skip reason (no checkout, a checkout that doesn't match the configured source, no configured source, or built without git support) is stated explicitly rather than silently omitted. `rdm link list --on <ref>` lists one document's outgoing links, resolved. `rdm link resolve <uri>` resolves a single `rdm:` URI given on the command line — `--format json` emits the flat shape (`kind`, `path`, `rev`, `line`, `end_line`, `web_url`, `exists`, as applicable) the neovim-plugin roadmap's editor integration is built against; a dangling item reference resolves successfully with `exists: false`, never as an error. `rdm backlinks <ref>` lists every document referencing a plan item. All four support `--format text|json` (table/markdown fall back to the text rendering).

- `rdm commit --changeset <id>` commits a *named* changeset instead of your own — the recovery route for work left behind by a session that has gone away. `rdm session list` shows which ones exist and flags the orphans. `rdm commit --all`, `rdm status --all`, and `rdm discard --force --all` are the matching whole-tree opt-ins for the three scoped commands below.

- `rdm-server` now surfaces the changeset its mutations belong to. It resolves one changeset at startup (from `--changeset <id>`, else `RDM_SESSION`, else the usual chain), attributes every write it makes to it, prints it at boot alongside the exact command that lands it, and returns it on every response as the `X-Rdm-Changeset` header. Its default remains staging-only — it never commits on your behalf — so its writes are attributable rather than silently stranded, and it says so on **every** mutation rather than only at boot: a warning on the server's log and the same text back to the client in an `X-Rdm-Staged` response header naming `rdm commit --changeset <id>`. Reads are not tagged. Pass `--autocommit` (or set `RDM_SERVER_AUTOCOMMIT=1`) if you want each mutation committed as it happens; an autocommit that fails, or that finds nothing to land, is reported as an error naming the same recovery command rather than failing your request — and when the reason it landed nothing (or landed only part of what it wrote) is that a file has since disappeared off disk, the log names that path too, so "landed nothing" is never mistaken for "there was nothing to land".

- New `rdm session` command group, and a per-session record of what each session changed. rdm now works out a **changeset identity** for whoever is running it — automatically, with nothing to configure — and writes down exactly which files each of your mutations touched. `rdm session id` prints that identity (`--format json` adds which rung of the resolution chain produced it and how long resolving took); `rdm session journal` prints the exact set of paths your session has written; `rdm session list` shows every changeset, flagging ones whose session is gone; `rdm session adopt <id>` lets you pick an abandoned changeset back up after a crash; `rdm session discard <id> --force` throws one away; and `rdm session gc` cleans up records for processes that have exited. Identity resolves from `RDM_SESSION` if you set it, otherwise from a lease inherited from the shell you are working in, otherwise from a harness variable such as `CLAUDE_CODE_SESSION_ID`, and failing all of those from the process itself — so it always resolves and never errors, including inside a git hook on its bounded timeout. **Commit behavior at the time this landed was unchanged** — it is no longer: `rdm commit`, `rdm status`, `rdm discard`, and the `Done:` hooks now all act on your changeset, described under *Changed* below. All of this state lives inside the repository's `.git` directory, so it never appears in `rdm status` and is never swept into a commit. Details in `docs/session-identity.md`; gated end to end by the new `scripts/verify-session-identity.sh`.

- Agents are now taught the `rdm:` linking vocabulary and use it. The generated `-cli` agent instructions (`rdm agent-config claude|agents-md|cursor|copilot|pi --skills`) gain a `## Linking` section covering the three item-link forms, the pinned `rdm:src/<path>[@<rev>][#Lstart[-Lend]]` code-link form, and the rule to run `rdm link check --on <ref>` before finalizing a body edit. The `rdm-do` skill now composes a `## Key code` list of pinned `rdm:src/` links for touched files at finalize and runs `rdm link check` before invoking the canonical review; `rdm-review`/`rdm-revise` cite finding and reply locations with pinned `rdm:src/` links instead of a bare `file:line`; `rdm-document` emits permalink-resolving `rdm:src/` links instead of bare commit SHAs; `rdm-roadmap` searches for and links related existing items in its drafted bodies. This repo's own dogfooding `CLAUDE.md` and hand-maintained `.claude/skills/` mirror the same guidance, and the shipped `plugins/rdm/` tree is regenerated to match.

- `rdm-server` now renders `rdm:` links in roadmap, phase, and task bodies as live browser navigation instead of leaving them as inert text. The rewrite happens at the pulldown-cmark event level (never by touching the markdown source), so review-anchor byte offsets and the select-to-anchor flow are unaffected, and it applies in every render mode — plain, the select-to-anchor annotated view, and the highlighted-review view. An `rdm:roadmap/…`/`rdm:phase/…`/`rdm:task/…` link to an existing item becomes an anchor to its detail page carrying a `rdm-link-item rdm-status-<status>` class (dimmed/struck-through for `done`/`wont-fix` phase and task targets); a dangling item target renders as a `<span class="rdm-link-broken" title="…">` — never a dead `<a>`. An `rdm:src/…` code link becomes a GitHub-style permalink (`target="_blank" rel="noopener"`) when the project has `source` configured, or a non-navigable `path[@rev]` span otherwise. Roadmap, phase, and task detail pages gain a "Referenced by" section listing every other document that links to them (omitted when there are none), and their JSON responses expose the same resolved outgoing links and backlinks as HAL `_links["rdm:link"]`/`_links["rdm:backlink"]` plus richer `_embedded["links"]`/`_embedded["backlinks"]` detail, in the same field vocabulary as `rdm link resolve --format json`. New styles for all of the above are in `rdm-server/assets/styles.css`. The same rewrite now also applies inside a review's own body: an `rdm:` link in a review comment, a comment's reply, or a review's summary text gets the identical item/code/broken treatment instead of rendering as a raw, non-navigable `rdm:`-scheme href.

- **Model tiers now resolve to a per-host model + reasoning-effort profile, with a fourth `frontier` tier.** `rdm model resolve <step> --format json` now also reports `host` and `effort`, and `rdm model resolve`/`rdm model show` take `--host claude|codex` (default `claude`); plain-text `rdm model resolve` still prints a bare model id. Profiles are configured per host and tier in `rdm.toml` as `[models.profiles.<claude|codex>.<small|medium|large|frontier>]` with optional `model` and `effort` (`low`, `medium`, `high`, `xhigh`, `max`; `codex` accepts up to `xhigh`); an unknown or host-unsupported effort is rejected when the config loads, naming the valid values. Built-in defaults: Claude `opus` at `low`/`medium`/`high`/`xhigh` for small/medium/large/frontier; Codex `gpt-6-sol` at `medium`/`high` and `gpt-6-astra` at `medium`/`xhigh`. The `medium` tier's built-in Claude model is now `opus` (was `sonnet`). `frontier` is accepted wherever a tier is (`--tier`, phase `--model`, `[models.steps]`), but no step or difficulty resolves to it unless configured. The `plan` step now resolves to at least the `medium` tier. Existing `[models] small/medium/large = "<id>"` keys keep working: they set the Claude model for that tier at the tier's default effort.

- The review Workflows (`rdm-wf-review-refute-fix`, `rdm-wf-plan-review`) accept `findEffort`/`verifyEffort` and run each finder and refuter at that reasoning effort; an invalid effort is rejected before any agent runs.

- `rdm-dispatch-phase` now resolves full model + effort profiles and runs the planner, implementer, finders and refuters at their resolved effort. The planner and implementer are dispatched through new `rdm-effort-<level>` agent definitions, installed by `rdm agent-config claude --skills` and shipped in the `rdm` plugin.

### Changed

- **The `RDM_HARNESS_*_BARRIER` test seams now announce when a process has parked, and the session, commit and race regressions run under `cargo nextest run`** (contributor-facing; ordinary use is unaffected — the seams stay inert unless a harness sets them). A process parked at `RDM_HARNESS_FLUSH_BARRIER`, `RDM_HARNESS_JOURNAL_BARRIER`, `RDM_HARNESS_APPEND_BARRIER` or `RDM_HARNESS_COMPACT_BARRIER` now creates the empty file `<marker>.parked` beside the release file it waits for, so a harness can wait for readiness instead of guessing from elapsed time. `scripts/verify-{session-identity,scoped-commit,lost-update,journal-truncation-race}.sh` are deleted; their scenarios, and their planted-mutation checks rebuilt from an isolated copy of the working tree, are the `rdm-cli` test binary `concurrency` (`cargo nextest run -p rdm-cli --test concurrency`).

- **The distribution, plugin, golden-JSON and CLI-loop verification scripts are now `cargo nextest run` tests** (contributor-facing; nothing shipped changes). `scripts/verify-{agent-config-distribution,plugin-distribution,plugin-install,plugin-loop,claude-code-web-loop,rdm-plan-fixture,golden-json,backlog-groom-loop,review-revision-loop,worktree-review-loop}.sh` and their shell libraries are replaced by the `rdm-cli` test binaries `distribution`, `cli_loops` and `golden_json`, which run every emission, generator and CLI loop in a sandboxed temp tree. `scripts/capture-golden.sh` is replaced by the ignored `golden_json::bless` case: re-bless with `cargo nextest run -p rdm-cli --test golden_json --run-ignored only -E 'test(=bless)'`.

- **The token and refuter measurement tools and the Codex coexistence check are now Rust commands in the repository-only `rdm-devtools` crate** (nothing is added to the shipped `rdm` binary). `node scripts/measure-lane-tokens.mjs`, `measure-refuter-severity.mjs`, `mine-refuter-corpus.mjs` and `run-refuter-agreement.mjs` become `cargo run -q -p rdm-devtools --bin rdm-measure -- lane-tokens|refuter-severity|mine-refuter-corpus|refuter-agreement` with the same flags and report schemas, except that each report's `instrument` field names the Rust command and `run-refuter-agreement --dispatch-stub <module>` is replaced by `--claude-bin <path>`. `refuter-severity --audit`, `refuter-agreement --audit`/`--score-only`/`--batch-power` and `mine-refuter-corpus` no longer need a JavaScript runtime; replaying the canonical review decisions still runs the real `review.mjs` (a new `--review-lib` flag points at another copy). `node scripts/verify-codex-coexistence.mjs <rdm> <codex> [auth.json]` becomes `rdm-smoke codex-coexistence --rdm <path> --codex <path> [--copy-auth-from <auth.json>]` with `--discovery-timeout-secs`/`--exec-timeout-secs`, exit codes 0/1/124/130/143, and live invocation reported NOT RUN without `--copy-auth-from`. Date windows (`--since`/`--until`) accept the ECMAScript ISO date-time forms and refuse other formats; a sidecar missing its `runId` no longer crashes `lane-tokens`. `scripts/verify-token-report.sh` and `scripts/verify-refuter-agreement.sh` are replaced by `cargo nextest run -p rdm-devtools` tests.

- The shipped `rdm-dispatch-phase` skill now states up front that the orchestrator is authorized to invoke `--override-gate` for the narrow stale-review waiver case, instead of leading with "operator-only" and correcting it afterward — a framing that had caused a Claude Code auto-mode classifier to deny a legitimate, in-procedure override and force an unnecessary manual approval. The four conditions for the waiver are unchanged, and the audited `<reason>` string must now also cite the authorizing skill section (e.g. "per rdm-dispatch-phase § 'The terminal write' stale-review waiver"), not just the review id and both HEADs. Applies to `.claude/skills/rdm-dispatch-phase/SKILL.md`, the shipped CLI template, and the checked-in plugin tree at `plugins/rdm/skills/dispatch-phase/SKILL.md`.

- **`rdm agent-config claude`'s CLI usage guide gained the generic instructions rdm's own `CLAUDE.md` had accumulated only for itself.** `rdm info`, the `rdm link check|list|resolve`/`rdm backlinks` example commands, `change/<sha>` review-target mechanics, the `gates.reviewed` gate, extra `rdm search` examples plus its available-filters list, and the worktree-vs-main hazard / `depends-unlanded` guidance for a side-task filed from a shared worktree are now part of `rdm-core/src/templates/instructions-cli.md`, so every `rdm agent-config claude` (stdout, or `--out <dir>`, which writes `<dir>/CLAUDE.md`) and `--user` consumer gets them, not just this repo. rdm's own `CLAUDE.md` no longer restates the guide — it cites `rdm agent-config claude` instead — and its kept dev-only directives route through the `$RDM_BIN` convention instead of a hardcoded `./target/debug/rdm` path. **Operator action:** `rdm agent-config claude --user` completely overwrites `~/.claude/CLAUDE.md` with the freshly rendered guide — it does not merge. If that file holds no content of your own, re-run it (no `--project`/`--principles-file` needed) to pick up this change. If it does, back it up first, or run `rdm agent-config claude` (no `--user`) to render the guide to stdout and merge the new sections in by hand — that file is outside any automated regeneration, so it will not pick up the change on its own.

- **Code review no longer blocks on a deferral a phase or task declared outside its criteria, in its own body.** The `ac` dimension's severity contract used to flag ANY criterion the target deferred, caveated, or shipped with acknowledged gaps as a blocking finding, with no distinction between a gap the author scoped out up front (per `docs/authoring-grammar.md`'s authoring rubric — e.g. an "Out of scope: ..." line in the Approach section, with the criterion's own wording already excluding the deferred part) and a caveat an implementer invents at the end of a diff to excuse incomplete work. Such a body-declared, criterion-excluded deferral is now honored as a bounded criterion, rated PASS as scoped. A caveat or exception written inside the criterion text itself (e.g. "supports all operators except regex, deferred to phase 2") is still graded unmet, whether or not the same deferral is also named elsewhere in the body — as is a deferral or caveat that first appears in the implementation diff or its commentary, with no antecedent in the body at all. This applies to code-mode review only; plan-mode review is unaffected.

- **The `rdm-roadmap` skill's phase-create example now writes `Context` / `Approach` / `Acceptance Criteria` sections instead of `Context` / `Steps`.** The old example told authors to write phase bodies as a numbered instruction list, the exact shape `docs/authoring-grammar.md`'s AC rubric and the always-on `restraint` plan dimension penalize, since implementation detail is already derived downstream by `rdm-do`'s plan step and the `rdm-dispatch-phase` skill's planner. The example's `## Approach` section is now described as the strategy or design principle guiding the work rather than a step checklist, and the skill points authors at `docs/authoring-grammar.md`'s AC rubric (observable outcome in positive form, a scope bound carried by the criterion itself, and any known deferral declared in `## Approach` rather than as an in-criterion caveat) for writing each criterion. Both the shipped template (`rdm-core/src/templates/skill-roadmap-cli.md`) and the dogfood copy (`.claude/skills/rdm-roadmap/SKILL.md`) carry the change, and the checked-in plugin copy (`plugins/rdm/skills/roadmap/SKILL.md`) was regenerated to match; the interview step and the `## Intent` grammar are unchanged.

- **The review-persist ladder now distinguishes a correct refusal of a finding on an untouched line, or about a file the diff never modifies at all, from a systemic anchor mismatch, and the dispatch skill parks on that distinction instead of on raw anchor-degradation volume.** A "you missed an edit here" finding necessarily quotes a line the diff did not change, and "you missed editing this file entirely" is an equally legitimate finding about a real, in-range file — both are the same benign refusal (`Error::QuoteOutsideChangedHunks`), and the ladder's existing mechanical retry lands either whole-document with nothing lost. But the ladder's `anchorsDegraded=all` line could not tell that lossless case apart from a systemic one (a path absent at the reviewed head, a quote absent from the file entirely, or an ambiguous quote), so the dispatch skill's park rule fired on both alike. The ladder now also prints `anchorsParkRequired=<yes|no>`, computed from two rules: a build-time or run-time anchor loss for a systemic cause always requires a park; a `blocking` finding losing its anchor always requires a park, even for a benign cause. `anchorsDegraded` keeps printing exactly as before and stays useful (the whole-document-fallback volume is still worth noting in a reply), but is no longer, by itself, a park signal — the dispatch skill (`.claude/skills/rdm-dispatch-phase/SKILL.md` and the shipped `rdm-core/src/templates/skill-dispatch-phase-cli.md`) now parks on `anchorsParkRequired=yes` instead. The headless `gate: true` path's guard is renamed to match: `RDM_PERSIST_ANCHORS_DEGRADED`/`= "all"` is now `RDM_PERSIST_ANCHORS_PARK_REQUIRED`/`= "yes"`.

- **The `rdm-dispatch-phase`, `rdm-autopilot`, and `rdm-land` skill templates are smaller, with no loss of guardrail coverage.** Accreted narrative prose in the shipped templates (`rdm-core/src/templates/skill-{dispatch-phase,autopilot,land}-cli.md`, emitted by `rdm agent-config claude --skills`/`--plugin`) and their dogfood copies (`.claude/skills/{rdm-dispatch-phase,rdm-autopilot,rdm-land}/SKILL.md`) — cases stated more than once, and rationale spelled out at paragraph length where a clause would do — was tightened without softening or dropping any rule. A downstream consumer running those commands now receives smaller skill bodies for the same behavior.

- **`rdm-land` now marks each landed item `done` explicitly instead of writing or amending a `Done:` commit trailer.** Landing used to synthesize a `Done:` line and `git commit --amend` it onto the branch tip before rebasing, so the existing post-commit hook would flip the item `reviewed → done` — but amending rewrites the tip commit's SHA, which the persisted review trail (`--applied-commit`, `rdm:src/…@<sha>` permalinks, gate-override reasons) pins by value, and the skill only ever handled one item even though a bare-roadmap land carries several reviewed phases on the shared branch. After the fast-forward, `rdm-land` now runs `rdm phase update`/`task update --status done --commit <sha> --no-edit` directly for every landed item — every phase that was `reviewed` on the branch, for a bare-roadmap land — recording the landed tip's commit for each. `.claude/skills/rdm-land/SKILL.md`, `rdm-core/src/templates/skill-land-cli.md` (and its regenerated `plugins/rdm/` and raw-skills-baseline copies), the `rdm-autopilot`/`rdm-dispatch-phase`/`rdm-do` skill copies that referenced the old mechanism, and `docs/landing.md` are all updated; the `Done:`-trailer hooks and parsers themselves are untouched (tracked separately as `task/retire-done-trailer-machinery`).

- **`rdm-autopilot` now stops the run, rather than continuing to the next phase, the moment any phase is parked `blocked`.** Previously a park (an `escalated` OUTCOME, an exhausted rework retry, a repeatedly failing advance write, or an unrecognized OUTCOME) left the phase parked and moved on to the next one, so on the shared per-roadmap worktree model a later phase could be implemented and reviewed on top of code already known to be defective. Autopilot's drive loop now stops the run immediately after parking, with a new known-good stop reason, `escalated`, naming the parked stem (rendered as `stop reason: escalated (<stem>)` in the run summary). Both the dogfood `.claude/skills/rdm-autopilot/SKILL.md` and the shipped `rdm-core/src/templates/skill-autopilot-cli.md` (and its regenerated `plugins/rdm/` and raw-skills-baseline artifacts) carry the new policy; the `rdm-dispatch-phase` per-item orchestrator's own park behavior is unchanged.
- Reconcile the Codex runtime with current shared contracts: estimate preview/apply consumes caller-supplied phase lists and typed results, preserves bodies/tags, and writes only unset difficulty with session-scoped commit verification. Report-only reviews forward caller-selected reviewers, parent intent, pinned phase source and approved-plan scope; intentionally omitted AC coverage remains distinct from failed selected coverage. Judgment processes receive the runtime's explicit binary/project/plan/session identity. The opt-in orchestration spike uses plan-file identifiers and the repaired estimate adapter.

- **Estimation records a difficulty and writes nothing to the item body.** Rating a phase used to append a `## Estimate <difficulty> — <justification>` audit note to that phase's body in the same update that set the difficulty — so an estimate pass, whose whole job is to set one enum field, also edited the document being estimated. The `rdm-estimate` skill and the `rdm-wf-estimate` engine now emit ONE command per phase, `rdm phase update <stem> --difficulty <d>`, and the justification is reported to the operator rather than persisted. Nothing in the estimate lane reads, carries or rewrites a body any more, and the model tier still derives in rdm-core from the difficulty.

- **There are now no mechanical agents in any rdm workflow — the estimate, document and backlog engines are the last three, and the agentType spike is deleted.** Each of them wrapped its reads and writes in LLM sub-agents, which is the least deterministic way to run a shell command and the boundary that lost a plan body, a structured path field, and an estimate tier in production. `rdm-wf-estimate` now dispatches only the difficulty **rater**: the caller runs `rdm phase list` and passes `phaseList`, and each rated phase comes back with `writebackCommands` / `writebackScript` — ONE `phase update --difficulty` command, runnable exactly as emitted, with nothing to substitute — for the caller to run. Estimation writes nothing to the phase body at all, and rdm-core derives the model tier from the difficulty. `rdm-wf-document` dispatches only the per-phase gatherers and the synthesizer: the caller runs `rdm roadmap show` and passes `roadmapMeta`, and the draft comes back with `writeCommands` / `writeScript` rather than being written by an agent. (The per-phase gatherer stays an agent, but is no longer classed as mechanical — it reads a commit and judges what the change did.) `rdm-wf-backlog` dispatches only the category analyzers: the caller runs `rdm backlog report --format json` and passes `report`, which does not weaken the propose-only contract because that command is read-only whoever runs it. All three refuse to run without their caller-supplied read and hand back the exact command to use. The three `model:mechanical` bootstrap agents are gone with them — there is no mechanical agent left for a mechanical model to pin. `spike-agent-type.js`, whose whole subject was `agentType` and `effort` on a mechanical call site, is deleted; its result stays recorded in `docs/workflow-schemas.md`. `docs/mechanical-agent-inventory.md` is the sweep record: the live grep, every call site it found, and each one's disposition.

- **The plan-review engine reads nothing and writes nothing either, and phase 32's plan-body transport is gone.** `rdm-wf-plan-review` used to run up to seven mechanical sub-agents around the actual review: `model:mechanical`, `fetch:roadmap` (+ a second `fetch:roadmap-body-check`), `fetch:phase`/`fetch:task`, `fetch:plan` (+ a second `fetch:plan-body-check`), `fetch:roadmap-intent`, `fetch:wontfix`, then `act:*`, `act:round-note:*` and `gate:clear-tag:*`. It now dispatches **finder and refuter agents only** — proven by driving the real driver over every target kind and looking at what it dispatched, not by counting literals. Each reviewer is told the `rdm … show --format json` command for the document it needs and runs it itself, so nothing is transcribed across an agent boundary and there is no second read whose job is to confirm the first. What the caller passes instead is what only the caller knows: which phase stems a `--roadmap` sweep covers (**with none, the roadmap document is reviewed alone — the engine never reads a roadmap to discover its phases**), the item's current tag list, its prior reviews, and the already-dismissed wont-fix titles. Every write comes back as data: `persistCommands`/`persistScript` for the review ladder, `gateAction.commands` for the `needs-plan-review` clear, and `roundNote` for the round audit block — the caller runs them and reports the exit status. A unit whose tag list was not supplied gets **no** gate commands and says so (`tagsUnknown`), because `--tags` replaces the whole list and guessing would silently drop a sibling tag. `planText` and the `planText`/`planSlug` precedence rule are gone: a plan is now named by an **identifier**, either `planSlug` for a persisted `plan/<slug>` document or `planFile` for a free-form plan on disk, and the reviewers read it themselves (`rdm plan show` or `cat`). The two are mutually exclusive, and an `--implementation-plan` target naming *neither* is refused before any reviewer runs rather than grading an empty document. So are `gateMode` (every run now returns the gate action, which was previously the opt-in escape hatch), the `fetched` payload hoist and every shape/fabrication guard that validated a transcription, and the three-id model bootstrap — `findModel` and `verifyModel` are independently optional caller arguments and an omitted one simply inherits the session model.

- **The code-review engine no longer reads or writes anything itself — it reviews, and hands the writes back as commands to run.** `rdm-wf-review-refute-fix` used to wrap five mechanical steps in LLM sub-agents: resolving the source checkout, re-resolving it, resolving the implementation plan, transcribing the item's acceptance criteria, and then persisting the review and writing the status. Every one of them moved a document or a command through an agent boundary, which is where two consecutive real reviews were lost to a single trailing newline. The engine now dispatches **finder and refuter agents only**. It takes the pinned identity (checkout path, base and head SHA, branch) as plain arguments, and each reviewer runs `rdm review source` — and, for acceptance criteria, `rdm phase show` / `rdm task show` — itself, reading the document once in its own context where it is never re-emitted. With `persist` or `gate` set it returns `persistCommands` / `gateCommands` (and a joined `persistScript` / `gateScript`): ready-to-run Bash that the caller executes and whose exit status it reports. The persist acknowledgement round-trip is gone with the agent that produced it, and with it the anchor-degradation accounting that existed only to check that self-report — an outcome is now classified once, before any write is described, and is never re-composed afterwards. What to do when a persist command fails is prose in the calling skill (re-run the one refused comment without its anchor, or park), not a gate.

- **The review pipeline's reviewers are now chosen by whoever invokes it, not inferred from the change.** Both review engines (`rdm-wf-review-refute-fix`, `rdm-wf-plan-review`) and the `rdm-review` / `rdm-plan-review` / `rdm-dispatch-phase` skills take a `reviewers` list naming exactly which reviewers to run; omit it and **every** reviewer for the mode runs, which is the safe default. The engines no longer inspect a diff's shape or a target's type to decide — the diff-shape inference, the per-reviewer trigger predicates, and the transcribed `## Intent` channel are all gone, and the `intent-alignment` reviewer now reads the parent roadmap's `## Intent` section itself. An unrecognised reviewer name is dropped silently and shows up as a gap in the run's reported coverage rather than as an error; nothing refuses a thin set, so an under-reviewed change is a visible choice instead of a blocked one. The one refusal kept is a set that resolves to no reviewer at all. Each reviewer's documentation now carries a cue for when to include it, rendered into every review skill from the same source the engines run.

- **The dispatch's plan review no longer transports the plan body through the orchestrator's own output, and a caller can no longer grade one plan document while persisting the verdict to another.** `rdm-wf-plan-review.js`'s implementation-plan mode used to require `planText` verbatim, which made `rdm-dispatch-phase` reproduce the entire plan document inside its own tool-call arguments — a 19.7 kB plan on the first real dispatch that exercised it. `planSlug` now resolves the body itself: one mechanical `plan show <slug> --format json` read (retried once), plus a second, independent mechanical read that reports only the fetched body's length and first line and must agree with what the first read transcribed — the same fabrication-resistant check `fetch:roadmap-body-check` already applies to a fetched roadmap body. A confirmed identity mismatch, an empty body, or a disagreement between the two reads fails closed to an `escalated` outcome (nothing graded, nothing persisted), never a graded verdict against unverified content. `planSlug` and `planText` are now **mutually exclusive** — supplying both throws, rather than grading the supplied `planText` while persisting to the `planSlug`-derived document (a divergence a corrupted or stale `planText` could previously exploit). `planText` remains the free-form path for a caller with no persisted document at all. *(Superseded within this same unreleased cycle: `planText` and BOTH mechanical `plan show` reads are gone — see the plan-engine entry above. A plan is now named by `planSlug` (persisted) or `planFile` (free-form, by absolute path) and read by the reviewers themselves; supplying both throws, and supplying neither is refused outright.)*

- **The dispatch's plan review now reviews the implementation plan instead of re-reviewing the phase document.** `rdm-dispatch-phase` used to invoke the plan-review engine with the roadmap/phase target, which grades the *item body* — so every finding it could produce was about phase prose that had already been plan-reviewed when the phase was created, while the plan that actually drives implementation went ungraded. It now invokes the engine as an implementation-plan review, naming the plan by `planSlug` (see above — the engine reads the body itself rather than being handed it verbatim), so the coherence, architectural-fit, restraint and intent-alignment dimensions grade the plan's own steps and acceptance criteria. An inaccuracy in a phase body that the plan does not inherit can no longer by itself force a revise round. The engine's implementation-plan mode gains two things to make that possible: a `planSlug` argument, which makes the verdict persist to that `plan/<slug>` document (a free-form plan pasted in with no slug still persists nothing, exactly as before), and acceptance of the parent roadmap's body, from which it extracts the recorded `## Intent` so intent-alignment runs — degrading silently to "no recorded intent" when none is supplied or found. Caller-supplied wont-fix titles now suppress already-dismissed findings on this path too. Standalone plan review over a roadmap, phase or task target is unchanged, including its `needs-plan-review` gate. **One consequence to know about:** because the dispatch no longer reviews the item document, it no longer clears the item's `needs-plan-review` tag — that tag asserts the *item* was plan-reviewed, and clearing it stays a job for the `rdm-plan-review` surface or a manual `rdm search "" --tag needs-plan-review` sweep. *(Superseded within this same unreleased cycle: the engine no longer accepts the roadmap body or extracts `## Intent` from it — the `intent-alignment` reviewer reads the parent roadmap itself. See the reviewer-selection entry above.)*

- **The plan-review engine accepts the parent roadmap's body from its caller, and rdm's own dispatch procedure now supplies everything it already holds.** `rdm-wf-plan-review.js` gains an optional `roadmapBody` argument — the parent roadmap's body verbatim — which replaces the subagent read that a standalone phase target used to make in order to inherit the roadmap's recorded `## Intent`. It is independent of the existing `fetched` argument: the two describe different documents and either may be supplied alone. Omitting it, or supplying a blank or malformed value, simply falls back to the subagent read, so the intent-alignment dimension still runs as it always did; a body that is present but records no `## Intent` yields no intent-alignment dimension, which is the same outcome a failed read has always produced. Neither case blocks the review. The in-repo `rdm-dispatch-phase` procedure now passes the roadmap body, the already-resolved wont-fix corpus and the three review-lane model ids it read in its identity-pin step, instead of letting the engine re-read them. (It also briefly passed the item's own body and tags as `fetched`; the implementation-plan change above — unreleased alongside this one — stopped the dispatch reviewing the item document at all, so it no longer supplies that argument. The `fetched` hoist itself is unchanged and remains available to every other caller.) The distributed skills and the plugin tree are unchanged — they ship no plan-review engine. *(Superseded within this same unreleased cycle: `roadmapBody`, the `fetched` hoist and the mechanical model bootstrap are all gone — the `intent-alignment` reviewer reads the parent roadmap itself, every reviewer fetches the document it needs, and `findModel`/`verifyModel` are two independently optional caller ids rather than an all-or-nothing trio of three. See the plan-engine entry above.)*

- **`rdm agent-config claude --skills` and `--plugin` now emit one Workflow engine instead of two.** The review engine (`rdm-wf-review-refute-fix.js`) is the only one distributed; the per-phase driver ships as the prose `rdm-dispatch-phase` skill, which the emitted skills enter directly. Re-emitting with **either** `--skills` or `--plugin` into a directory that already holds an orphaned `rdm-wf-dispatch-phase.js` from an earlier release **removes it**, reporting the removal — and, in both modes, leaves any file you wrote yourself untouched. A raw-skills emission now writes 13 files (11 skills + 1 engine + 1 agent definition) and the plugin tree 13 (manifest + 11 skills + 1 engine).

- **The `reviewed` gate is now enforcing for rdm's own plan data.** Marking one of rdm's phases or tasks `reviewed` requires what the gate has always asked for — an approved implementation plan, an approving change review at the observed HEAD, and a clean worktree — and a refusal is surfaced verbatim and parked rather than worked around. Other plan repos are unaffected: the gate still ships off by default and is enabled per repo.

- **`rdm-do` and `rdm-autopilot` no longer assemble a dispatch payload.** Both used to gather a phase's body, difficulty tier, five resolved model ids and verification command before handing them to a headless pipeline; the procedure they now enter reads what it needs itself, so that hoisting prose — and the class of silent failure where a partial payload was rejected and the work redone — is gone.

- **The worktree probe behind the `reviewed` gate reports its two caller-visible mismatches distinctly from a query failure.** A probe bound to one item and asked about another, and a registered checkout that has been switched off the branch it was registered on, used to surface through the same opaque git-error variant as "the repository cannot be queried", so a caller could not tell them apart. Each now has its own matchable error naming the two labels or branches and the remedy (`git switch <branch>`, or re-register the checkout), and the HTTP API returns them as 409 Conflict with a detail rather than an opaque error. The gate stays fail-closed: any probe failure still refuses the write, now with a cause that names the real condition.

- Which repository `rdm link check` and `rdm review --on change/…` read from, and which revision a change review's drift is measured against, are now decided by one shared rule in rdm-core instead of two hand-written ladders in the CLI. Both commands keep their existing behavior exactly: change review may still fall back to a configured local `source.repo` and still refuses with an actionable message when it cannot name a source, while `rdm link check` still skips path verification — with the same `path_verification_skipped` wording — in every environment where the checkout you are standing in is not provably the project's source. The two deliberately differ in three of the seven possible environments, and that difference is now documented and tested rather than accidental (see `docs/change-reviews.md` § "Source discovery"). Running from a linked git worktree of the configured source keeps working and still pins that worktree's own HEAD and branch, never the repository's main working tree.

- **`INDEX.md` and `projects/<p>/INDEX.md` are now ordinary files, with no special status anywhere in rdm.** rdm no longer has a notion of a "generated" or "derived" path at all. `rdm status` lists a dirty index as a plain change instead of on a separate `(N generated index file(s) will be included in the next commit: …)` line; `rdm commit` reports `Committed N file(s).` with no `(plus N regenerated index file(s))` suffix; `rdm discard --force` likewise counts every path it restored once, with no split. The post-command `(N uncommitted change(s))` hint counts them too, so a plan repo carrying a stale tracked `INDEX.md` left over from before this roadmap now sees it in that count and in `rdm status` — which is the honest answer for a file nothing maintains any more (a later phase adds an explicit prune). `rdm init` no longer seeds an `INDEX.md`, since nothing maintains it.

  A commit is also no longer rebuilt in memory: previously a scoped commit regenerated the indexes from HEAD-plus-your-changeset rather than taking them off disk, which bought a deliberate one-directional `tree ⊇ index` divergence — a document could land in the tree with no index row for it when its project belonged to another uncommitted session. That mechanism is gone, and the divergence **ceased to exist** rather than being maintained: a commit contains exactly the bytes some session wrote, so there is no reconstructed index for the tree to diverge from. A commit under a project another session has not landed yet still lands, as before, but now because nothing at commit time reads a project — not because an orphan-subtree prune defends against it. Nor does an ordinary mutation write the indexes any more, which takes the plan repo's central write-contention object off the write path — two sessions mutating different files no longer both write the same two derived files.

  One consequence you can hit: a regenerated index is no longer exempt from the overwrite guard. If you ran `rdm index` (now removed, see *Removed* below) and another session rewrote the same file before you committed, your `rdm commit` refused with the ordinary "changed by another session" error naming the path, instead of silently reconciling it away. This is the correct lost-update behavior for a file rdm no longer owns. The same applied to `rdm discard --force`: if another session had rewritten an index since you regenerated it, the discard left it alone and reported it as skipped rather than reverting their rows out from under them.

- **Breaking for direct `rdm-core` library consumers:** `rdm_core::paths::is_derived_path`, `index_path`, `project_index_path` and `is_project_manifest` are removed. The first three named a path class that no longer exists; `is_project_manifest` existed solely to serve the commit-time orphan-subtree prune, which is removed with it. `rdm_core::ops::index` built the two index paths inline; it is itself removed later in this same unreleased cycle, see *Removed* below.

- **Breaking for direct `rdm-store-git` library consumers:** `StatusReport` loses its `derived` bucket — three buckets now (`user` / `others` / `unattributed`) — and `is_clean()`, `is_changeset_clean()`, `total()`, `all()` and `changeset()` no longer account for it. `commit_summary()` and `discard_summary()` return a single unconditional count (`Committed N file(s).` / `Discarded N file(s).`), as does `ScopedDiscard::discard_summary()`. `ChangesetScope` loses its `derived` field, and `GitRepo::reconcile_derived` and the orphan-subtree prune behind it are gone (~230 loc), which also removes `rdm-store-git`'s only production dependency on `rdm_core::ops::index`.

- `rdm discard --force` now leaves a working tree that matches `HEAD` exactly: rdm authors no file of its own into the worktree, so a discard restores your paths and puts nothing back afterwards.

- **Breaking for direct `rdm-core` library consumers:** `rdm_core::ops::mutate` and `rdm_core::ops::mutate_batch` no longer take a `project` argument and no longer regenerate the index — the transaction is one entity write plus one flush, and index regeneration is no longer a failure source inside a mutation or a batch's `finalize_result`. *(Superseded within this same unreleased cycle: `rdm_core::ops::index::generate_index`/`generate_index_for_project`, briefly the only remaining way to regenerate an index, are themselves removed below — nothing regenerates one at all any more.)*
- **Breaking for `rdm backlinks --format json` consumers:** a backlink entry no longer always carries `range_start`/`range_end`. Those two keys describe where a `rdm:` link sits inside the referencing document's *body*, and `rdm backlinks` now also reports **structural** backlinks — references that live in a document's frontmatter rather than its prose, such as the plan that `implements` a phase, the plan that `supersedes` another, and the change review that implements a plan. A structural entry omits both range keys and instead carries `field` (the frontmatter field the reference lives in, e.g. `"implements"`) and, when it was reached transitively through an intermediate document, `via` (that document as an `rdm:` URI). Consumers that read `range_start`/`range_end` unconditionally must treat them as optional and branch on `field` instead. The text and markdown views show the same provenance as a trailing `[implements]` or `[implements via rdm:plan/<slug>]` suffix on the affected line; a plain body link still prints exactly as before. Direct `rdm-core` library consumers see the matching shape change: `BacklinkEntry.byte_range` is replaced by a `BacklinkEntry.reference: BacklinkRef` enum (`Body { byte_range }` | `Field { field, via }`) plus a `byte_range()` accessor returning `Option`.

- **Breaking for `rdm session list --format json` consumers:** The per-changeset `orphaned` boolean field has been removed and replaced by a `liveness` string field with values `"current"`, `"live"`, `"unleased"`, or `"orphaned"`. Scripts checking `orphaned` must migrate to checking `liveness !== "current" && liveness !== "live"` (or equivalent for the specific states they care about). `rdm session list` now distinguishes unleased changesets (no lease file, liveness unknown) from orphaned ones (dead lease, process gone or recycled) in both human and JSON output. Previously, both kinds read as "orphaned" from another session's vantage point, inviting a wrong `rdm session discard` on live work. Changesets with no lease file are now labeled "unleased", while the "orphaned" label is reserved for changesets whose lease exists but whose owning process is gone. The caller's own changeset remains unflagged in all cases.

- **Breaking for direct `rdm-store-git` library consumers:** `StatusReport` gains an `unattributed` bucket alongside `user`/`others` (at the time, also alongside a since-removed `derived`) — `is_clean()`, `total()`, and `all()` now account for it, and `pub(crate) GitRepo::git_status_report_scoped` takes a new `all_owned: &BTreeSet<String>` parameter (the union of every live-or-orphaned changeset's claimed paths) so it can tell a real other changeset's dirt from dirt no changeset claims. `ScopedCommit::unattributed_dirt()`'s name is unchanged but now also fires when only `unattributed` (not `others`) is non-empty — see its doc comment for the corrected meaning.

- `rdm commit` now explains itself when the caller's harness cannot give rdm a stable session. Running under an agent harness that starts a fresh shell for every tool call and publishes no session id, each `rdm` command resolves its own changeset — so a mutation made in one call is "attributed to another changeset" when the next call commits, and nothing lands without `--all`. That was previously silent. The command now exits 0 as before and adds a short block naming the cause (the harness publishes none of the session variables rdm looks for, and gave it no process outliving a single command) and the remedy (`export RDM_HARNESS_SESSION_ID=<stable per-session id>` once in the harness, or `RDM_SESSION=<id>` for a script or CI job). It appears only on the branches that are symptoms — an empty changeset over a tree that is not empty — so a successful commit, and a no-op commit against a clean tree, stay quiet, as does any caller that already has a session id. The same condition is also met, harmlessly, by the very first rdm command in a long-lived interactive shell, so the note states the diagnosis conditionally and names that benign reading rather than asserting a broken harness. `rdm session id --format json` gains a `lease_bootstrapped` field alongside `rung` for the same diagnosis; text output is unchanged.

- **`rdm commit`, `rdm status`, and `rdm discard` are now scoped to your own session.** Previously any of the three acted on the whole working tree, so two people (or two agent sessions) sharing one plan repo could not work at the same time without stepping on each other: your `rdm commit` would sweep up whatever the other session happened to have uncommitted, and your `rdm discard --force` would delete their added files outright. Now `rdm commit` lands only the paths *your* session wrote, `rdm status` shows only your changes (with a line counting what belongs to other sessions), and `rdm discard --force` restores only your paths and leaves everyone else's work — and their rows in the shared `INDEX.md` files — intact. The shared indexes are rebuilt for each commit from the last commit plus your own changes, so your commit's `INDEX.md` never names a file that is not in it, and never rewrites an index you did not touch. Pass `--all` to any of the three for the old whole-tree behavior; `rdm discard --all` additionally requires `--force` and names every other session's changeset before destroying it. If your session has nothing to commit but the tree is dirty anyway — files written outside rdm, or work done before this release — `rdm commit` now tells you which paths those are and how to recover them, instead of either saying "Nothing to commit." or quietly committing them. If a file your session wrote has since disappeared off disk — someone else's `rdm discard --force --all`, a manual `rm`, a crash mid-write — `rdm commit` skips it rather than failing, and now says so on **every** outcome, including the one that lands nothing at all: when the vanished file was the only thing your session had, the commit correctly becomes a no-op, and a bare "Nothing to commit." there would have read as "nothing needed doing" rather than "your work is gone". The path stays in your changeset either way, since the journal is trimmed only by a commit that actually lands. Details in `docs/session-identity.md`; gated by the new `scripts/verify-scoped-commit.sh`.

- The `Done:` hooks (`rdm hook post-merge` / `post-commit`) commit scoped too. This is the committer that fires with nobody deciding to commit — on every merge and every commit to the default branch, including `rdm-land`'s fast-forward — so it was the likeliest to sweep up a colleague's in-progress work. It now lands only its own changeset, and records which changeset and how many paths in the hook log.

- **Every surface that tells an agent how to commit now describes the scoped model.** The instructions `rdm agent-config` emits for Claude, Codex/AGENTS.md, Cursor, Copilot and Pi previously stated outright that "`rdm status`, `rdm commit`, and `rdm discard` operate on the whole plan repo's git state" and that a commit "lands every staged change" — both false since scoping shipped, and read by an agent *before* it ever calls a tool. The CLI instructions now describe the changeset your commit lands, what `rdm status`'s three buckets mean, `RDM_SESSION`, the `rdm session id` / `list` / `journal` observation surface, and the `--all` / `--changeset <id>` escape hatches. Batching guidance is corrected rather than dropped — batching a related group of mutations into one `rdm commit` is still right, and is now safe under concurrency. The `rdm-revise` skill's "commit per comment" rule keeps its conclusion with a corrected premise (it lands every change in *your own* changeset). The runtime hint printed after each mutation now reads `(staged in this session's changeset — run \`rdm commit\` to persist)`, so the first place an agent meets the concept no longer implies a whole-tree sweep. The shipped plugin tree at `plugins/rdm/` is regenerated to match.

- REST API documentation now covers the server's staging model: that mutations are staged and not committed by default, the `x-rdm-changeset` and `x-rdm-staged` response headers and when each is set, `--autocommit` / `RDM_SERVER_AUTOCOMMIT`, how to reconcile what a server staged, and the `409 Conflict` responses returned when a concurrent write would otherwise be lost.

- **Breaking for direct `rdm-store-git` library consumers:** `GitStore::commit_now` is replaced by two explicitly-named entry points — `commit_changeset` (the scoped default) and `commit_whole_tree` (the machine-global escape hatch) — and `GitRepo::git_commit` is now `pub(crate)`, so an out-of-crate caller that tries to sweep the tree fails to compile rather than drifting in silently. `StatusReport` gains an `others` bucket alongside `user`, filled by one partition rather than by a filter stacked on another; `is_clean()` still means "nothing at all differs" and a new `is_changeset_clean()` is the scoped gate. `rdm.toml` is written through the store via the new `rdm_core::io::save_config` rather than by a raw filesystem write, so `rdm init --remote` still lands its config commit.

- *(Superseded within this same unreleased cycle by the generated-path removal above, which collapses the split back into one count. Retained because the diagnosis below is why the split existed.)* `rdm status`, `rdm commit`, `rdm discard`, the post-command "uncommitted changes" hint, and the MCP `rdm_status` / `rdm_commit` / `rdm_discard` tools **counted only changes you authored**, and reported the regenerated `INDEX.md` files separately. Previously every one of them lumped derived output in with your own edits, so after any mutation a session could not tell what its next `rdm commit` would actually sweep up — a read-only `rdm list` would report "3 uncommitted change(s)" when you had edited one file. `rdm status` printed `1 file(s) changed` plus a line naming the generated files, and `rdm commit` / `rdm discard` reported a `(plus N … index file(s))` suffix. Nothing was hidden and nothing was dropped: the generated indexes were still written into every commit and still restored by every discard; only the *reporting* narrowed. What survives into the shipped release is the gating rule that came with it — `rdm commit` and `rdm discard` are gated on whether anything at all differs from HEAD, never on `user` alone — and the decision that a hand-customized `.gitattributes` is a real, committable file you may have edited, so it keeps showing up in `rdm status`.

- **Breaking for direct `rdm-store-git` library consumers:** `GitRepo::git_status` is replaced by `GitRepo::git_status_report`, which returns a `StatusReport` carrying the contract "gate on `is_clean()`/`total()`, report on `user`". The raw unfiltered walk is now `pub(crate) git_status_all` — deliberately unreachable from outside the crate, so no future call site can silently reacquire a list that conflates one session's dirt with another's. *(The report also briefly carried a `derived` bucket backed by `rdm_core::paths::is_derived_path`; both were removed later in this same unreleased cycle.)* `StatusReport` also owns the summary wording every interface prints — `commit_summary()` and `discard_summary()` — so `rdm commit` / `rdm discard` render the same report identically by construction rather than by convention.

- The built-in `small` model tier now resolves to `opus` instead of `haiku` when no `[models] small = …` override is configured — Haiku is no longer reachable anywhere in the default dispatch lane (`rdm model resolve plan|implement --tier small` now print `opus`). An explicit `small` override in `[models]` is unaffected.

- The Codex runtime takes both model and reasoning effort from `rdm model resolve --host codex` instead of its own `host.tiers` bindings and a fixed `medium` effort, and accepts the `frontier` tier. `host.tiers`/`host.steps` are now refused; configure `[models.profiles.codex.<tier>]` / `[models.steps]` instead. `host.capabilities` remains an optional guard.

### Deprecated

- `--no-index` is still accepted but has no effect, since mutations no longer regenerate an index. Passing it prints a one-line deprecation warning on stderr (never on stdout, so `--format json` output stays clean) and is otherwise ignored. It will be removed in a future release.

### Removed

- **The `rdm-wf-dispatch-phase` Workflow engine is gone.** The per-phase driver is now the prose `rdm-dispatch-phase` skill (see *Added*, above — the replacement landed in this same unreleased cycle), so the engine had no caller left. Removed: the engine script itself, its shared source module (`lib/dispatch-phase.mjs`), the shipped template, the copy in the checked-in plugin tree, and its registration in the emission table — plus two instruments that existed only to measure it (`scripts/verify-workflow-dispatch.sh` and `scripts/measure-hoist-delta.mjs`). The prose `rdm-dispatch-phase` skill and every other Workflow engine — review, plan-review, estimate, backlog, document — are untouched. Retirement followed the replacement's functional acceptance; no cost, speed or performance-parity comparison was made, and none is claimed. The static-invariant greps the deleted harness carried over prose and templates are an accepted loss; every behavioral protection it asserted (wrong-checkout selection, gate override, review coverage, anchor accounting, the verification gate, and no completion trailer before landing) is still asserted by `rdm-core`/`rdm-cli` tests and the surviving harnesses.

- Two regression harnesses whose subject no longer exists (`scripts/verify-workflow-do-auto.sh` and `scripts/verify-workflow-do-auto-task.sh`): they asserted the presence of particular sentences describing `rdm-do --auto`'s wiring into the fixed dispatch pipeline, and that wiring has been replaced. The checks that exercise real behavior — the emitted-skill and plugin gates, the review-pipeline gate, and the test suite — are unchanged.

- **The `spike-agent-type` Workflow is gone.** Its whole subject was `agentType: 'rdm-mechanical'` and `effort:` on a mechanical call site, and there are no mechanical call sites left; it disappears from the Workflow/skill listing along with the script. Its result is recorded in `docs/workflow-schemas.md` § "agentType / effort options spike". (See the no-mechanical-agents entry under *Changed* for what replaced the sites it measured.)

- **Two caller-supplied plan-review engine arguments are gone: `planText` and `gateMode`.** `planText` handed `rdm-wf-plan-review` a whole plan document as an argument; a plan is now named by `planSlug` and read by the reviewer itself, so `--implementation-plan` requires a `planSlug` to have anything to review. `gateMode` (with `PLAN_GATE_MODES` / `resolvePlanGateMode`) selected whether the gate wrote or merely reported; the engine writes nothing at all now, so every caller gets the commands back and decides for itself. (See the plan-engine entry under *Changed* for the replacement contract.)

- **The `rdm-index` git merge driver is gone, in both halves.** rdm no longer writes `merge=rdm-index` lines into your `.gitattributes`, and no longer installs a `[merge "rdm-index"]` section in `.git/config`. With mutations no longer regenerating `INDEX.md`, the driver had no job left — it existed only to resolve conflicts on a file rdm rewrote from both sides of a merge. `INDEX.md` now merges the way every other file does, with git's built-in three-way merge: a conflict is an ordinary conflict, with ordinary `<<<<<<<` markers, fixable with `rdm resolve <file>`. *(Superseded within this same unreleased cycle by the full removal below: `rdm index` and the automatic post-merge/post-pull regeneration this entry still describes are both gone.)* See `docs/file-formats.md` § "Legacy merge-driver cleanup" for what a repo configured by an older rdm should clean up by hand.

- `rdm index` no longer accepts the internal `--merge-output` / `--merge-path` flags, which existed solely so git could invoke it as that merge driver. *(Superseded within this same unreleased cycle: `rdm index` itself is removed below, so this distinction no longer applies.)*

- **`rdm index`, and generated `INDEX.md` / `projects/<p>/INDEX.md` files, are gone entirely.** Nothing in rdm generates or reads an index any longer: the `rdm index` command, `rdm resolve`'s post-merge regeneration, and `rdm remote pull`'s post-pull regeneration are all removed, along with `rdm-core::ops::index` and `rdm-core::display::index` (~940 loc). An `INDEX.md` a plan repo tracked from before this removal is left completely untouched — it becomes an ordinary tracked file, just like any other markdown file rdm doesn't own — nothing prunes or migrates it automatically. Use `rdm list --format markdown` for a browsable snapshot instead. This completes the collapse from the roadmap's originally-planned "keep `rdm index` as opt-in porcelain" shape to outright deletion, once it was confirmed nobody browses a plan repo without the rdm binary; see [`docs/index-removal.md`](docs/index-removal.md) for the decision record.

- **BREAKING: rdm's MCP server is retired end to end — the CLI flag, the command, the crate, and every distribution artifact.** This lands as one change across what were three separate stages of removal:

  - `rdm agent-config --mcp` no longer exists on any `agent-config` invocation, so `rdm agent-config claude --skills --mcp` (and every other `--mcp` spelling) now fails with the standard `unexpected argument '--mcp'` error instead of emitting anything. With it go three things it used to produce: the `.mcp.json` file written alongside `--out`/`--user` output, the MCP-flavored instruction file, and the eleven MCP-flavored skill variants that referenced `mcp__rdm__*` tool names instead of `rdm` commands. `rdm agent-config pi --mcp`'s bespoke "Pi does not support MCP natively" rejection is likewise gone — with no flag to reject, Pi now reports the same unknown-argument error as every other platform.
  - The `rdm mcp` command and the in-process MCP server are gone. The `rdm-mcp` crate has been deleted along with the CLI's `mcp` feature, so `rdm mcp` now fails with the standard `unrecognized subcommand` error instead of starting a server, and a build with `mcp` in its feature list no longer compiles (it never existed for `--no-default-features`, and is no longer in `default`). Every tool the server used to expose (`rdm_status`, `rdm_commit`, `rdm_review_requests`, and the rest) is gone with it. The `auto_init` global config key, whose only consumer was the MCP server's auto-initialize-on-first-call behavior, is retired along with it: `rdm config set auto_init <bool> --global` now reports it as an unknown key, and a global config file left over from before this change that still sets `auto_init` continues to parse without error — the key is simply ignored.
  - rdm is no longer distributed or documented as an MCP server. `server.json` and the npm package's `mcpName` field are gone, so the release workflow no longer registers rdm with the MCP Registry and the npm-published package carries no MCP metadata at all. The README's `### MCP Server` section — starting the server, registering it with Claude Code or Cursor, and submitting to the MCP Registry — has been removed, along with `docs/remote-mcp-server.md`.

  **The CLI and `rdm-server` (the HTTP REST API, still started with `rdm serve`) are unaffected by all three stages and continue to work exactly as before.**

  **Migration:** there is no in-process MCP replacement — script against the CLI directly, or drive `rdm-server`'s REST API. Use `rdm agent-config claude --skills --out <dir>` (or `--plugin --out <dir>`) for the agent lane, and `rdm agent-config <platform> --out <dir>` for instructions; both emit the CLI-flavored surface, which is unchanged. If you relied on the generated `.mcp.json`, configure the MCP server through your client's own MCP configuration instead.

  **What still works:** `npx -y @edpaget/rdm` / `npm install -g @edpaget/rdm` remain the documented npm install path for the CLI, `@edpaget/rdm` stays the npm package name, and the CLI and `rdm-server` REST API are unaffected.

### Fixed

- Refresh the packaged Codex review runtime from the canonical shared module after integration with main, so downstream installations receive the current review behavior.

- **`review update --applied-commit` now validates the SHA before storing it, instead of accepting anything typed.** The value is checked for existence against the review's actual target repository — the project's configured source repo for a `change/<sha>` review, the plan repo for a roadmap/phase/task/plan review — and refused, naming that repository, when it does not resolve there. An abbreviated SHA, `HEAD`, a branch, or a tag is now accepted and resolved to its canonical full 40-character form, which is what gets stored — not the operator's literal input. `rdm-server`'s equivalent `PATCH .../comments/:id` endpoint enforces the same check, returning `400 Bad Request` for an unresolvable value. The refusal now tells its cause apart: a checked path that isn't a git checkout at all is reported as such, rather than as a nonexistent commit, and a SHA that genuinely doesn't resolve in a real checkout is reported with a hint that an abbreviated SHA may be ambiguous.

- **An `addressed` or `dismissed` review's `applied_commit` and `reply` can now be corrected, and a genuinely-refused resolution-status change names the review's real state instead of the misleading "has not been submitted".** `review update --comment <n>` previously refused any resolution field once a review closed with that same message, even though the review had in fact been submitted. Only a comment's `status` remains fixed once a review closes; `applied_commit` and `reply` stay correctable through `addressed`/`dismissed`, for fixing a mistaken provenance value or note after the fact.

- **The code-review `changelog` reviewer no longer flags a commit whose entry was corrected by a later commit in the same reviewed range as a missing-changelog blocking finding.** A dispatch review covers a whole range — a phase's implementation commit plus any fix-up commits made while triaging that phase's own review — but the reviewer previously graded each commit individually against `CLAUDE.md`'s same-commit rule, so a review-driven fix-up (behavior changed in one commit, its changelog entry corrected in the next) was still graded blocking even though the range's head carried an accurate entry. It now grades the reviewed range's net entry at its head instead: a user-facing change anywhere in the range with no accurate entry at the head is still `blocking`, but an entry added or corrected by a later commit in the same range is no longer a finding.

- **The review-persist and plan-review-persist command ladders (`rdm-wf-review-refute-fix`, `rdm-wf-plan-review`) no longer fail to parse under macOS's system `/bin/bash` (3.2) when a finding's text contains an apostrophe.** Captured text (comment bodies, quotes, paths, the review summary) previously rode through a quoted heredoc nested inside a `$(...)` command substitution — a construct bash 3.2's parser cannot handle when the heredoc body contains a literal apostrophe ("it's", "don't"), so the emitted ladder failed before it ever ran. Captured values are now assigned through a plain single-quoted string instead, which still carries backticks, `$`, double quotes, em-dashes and embedded newlines through literally.

- **Plan review (`rdm-wf-plan-review`, and the `rdm-dispatch-phase` skill that drives it) can now be pinned to a specific source checkout and commit**, so its finder and refuter agents verify the pinned worktree hasn't moved and read cited files from it instead of the invoking session's own checkout — fixing false findings raised against files or symbols that exist only on an unlanded roadmap branch. Pass the same flat identity the code-review engine already takes (`source`, `base`, `expectedHead`, `expectedBranch`), plus `phase` or `task` to name the item the pin binds to; a roadmap sweep binds each phase unit to its own item independently, and the bare roadmap-body unit is never pinned. `base` and `expectedHead` are both validated as full hex commit ids before any agent runs, matching the code-review engine's own pin check. On a verification failure, the reviewer is told the checkout *could not be verified* — drift since the plan was written, or a bad pin/environment — and quotes the command's actual stderr in its blocking finding, rather than always diagnosing drift outright. The distributed `rdm-dispatch-phase` skill template's optional plan-review "second opinion" call now also names passing this pin from the item's pinned `identity`. Omitting the pin keeps today's behavior unchanged — reads come from the invoking checkout, exactly as before.

- **`rdm verify run --item` no longer misreads a malformed kind-prefixed reference (e.g. `phase/<roadmap>` with the stem omitted) as a phase of a roadmap literally named `phase`.** A malformed `plan/`, `change/`, or `task/` reference is refused up front, naming the grammar `--item` accepts. A malformed `phase/`/`roadmap/` reference is handled differently, because neither is a reserved roadmap slug: it still falls through to the ordinary `<roadmap>/<stem>` resolution first, and only once that resolution genuinely fails — and the leading segment does not itself name an existing roadmap in the project — does it get the same grammar-naming message, in place of the garbled nested "unknown item" error `ItemRef::parse` used to produce. A roadmap genuinely named `roadmap` or `phase` is unaffected either way — it still resolves, or reports its own real "unknown phase" error, through the ordinary grammar.

- **A project roadmap literally named `roadmap` (legal — `roadmap` is not a reserved slug) can now address its own phases through `--item roadmap/<stem>`.** That two-segment reference parses cleanly as an ordinary `roadmap/<slug>` reference, so it previously always collapsed to the bare slug `<stem>` and resolved (or failed to) as an unrelated roadmap literally named `<stem>` — there was no working `roadmap/<stem>` spelling for such a roadmap's own phases at all. `--item roadmap/<stem>` now resolves as a phase of the `roadmap`-named roadmap when `<stem>` genuinely names one of its phases (by stem or number); an ordinary `roadmap/<slug>` reference to any other roadmap is unaffected, even in a project that also has one literally named `roadmap`.

- **`rdm verify run --item <ref>` now exits a distinct code (3) when the item cannot be resolved to a worktree**, instead of the generic exit 1 a failing verification command also produces. The JSON payload reports the command as `resolved: true` with a null `exit`, so a caller can no longer mistake "the command never ran because the item was unresolvable" for either a failing run or an invitation to fall back to a command it reads itself.

- **The plan-review caller prose no longer tells the orchestrator to prepare arguments the engine deleted, or to rewrite a whole body to append one note.** `rdm-dispatch-phase`'s pre-review step still asked for a `roadmapBody` hoist, a `model resolve mechanical` id and a `model:mechanical` engine fallback, and still described a `fetch:*` agent that could re-read anything omitted — every one of which this cycle removed. Followed literally it re-emitted a 19.5 kB roadmap body into the review call's own arguments, the exact transport the change was made to eliminate. The step now gathers only what the session alone can supply (the two judgment-site model ids and the wont-fix corpus), and states plainly that no engine-side fallback exists for any of it. Separately, the plan-review round note is written with a read-modify-write performed in **Bash** — the body stays in a shell variable and never crosses the orchestrator's own output, which is the transport this cycle removed; `--body` remains whole-document-authoritative and there is no patch-shaped write.

- **A plan review that can reach no document is refused instead of reported clean.** `--implementation-plan` with neither `planSlug` nor `planFile` used to dispatch every reviewer against the literal string `(the implementation plan provided in context)` — with no plan in context, because a Workflow agent sees only its own prompt — and then return `reviewed` with `coverage.complete: true`. Coverage could not notice: every reviewer *did* run. That shape is now refused at argument-parse time, before a single agent is dispatched, with an error naming both ways to supply the plan. Free-form plan review itself is restored rather than removed: pass `planFile` with an absolute path and each reviewer reads the file itself, the same contract a `planSlug` gets. The in-repo Codex host lane (`scripts/lib/codex-runtime.mjs`), which reviews a loose plan file and had been silently passing the retired `planText`, now passes the path.

- **An emitted command ladder that a caller pastes into a plain shell can no longer exit 0 after a refused write.** The review-persist ladder (`persistCommands`/`persistScript`), the plan gate's tag-clear pair, the estimate writeback and the document write all ended with a read or a `printf`, and carried no per-line failure handling — so in a shell with no `set -e` (the shape the calling skills explicitly invite) a refused `rdm review start`, `phase update` or tag write was followed by a successful trailing command and the session exited 0. The documented reactions to a failure ("stop and escalate", "a nonzero exit anywhere else is a park") could therefore never trigger, and a persist ladder went on to run its whole comment loop against an empty review id. Every line that can fail now carries `|| exit 1`, the persist ladder additionally stops when it cannot read an id back out of `review start`, and the only unguarded line left is the trailing `printf` that reports the id. This is the same treatment the code engine's status-gate ladder already had.

- **The documentation generator no longer carries phase documents through its agents.** `rdm-wf-document`'s per-phase gatherer was required to return each phase's `body` verbatim, and the engine re-emitted every gathered body into the synthesis prompt — so a whole rdm document crossed one agent boundary as a payload and was re-emitted across a second, which is exactly the transport the rest of this lane removed, and a body that lost a line degraded the generated documentation with no signal. The gatherer now returns its own account of what the phase shipped and no body at all, and the synthesis agent is given each phase's `rdm phase show` command and reads the document itself. Two engine header comments that still described deleted mechanical Bash agents (`rdm-wf-backlog`'s report fetch, `rdm-wf-document`'s draft writer) are corrected to match what the engines do.

- **A code review that ran no `ac` reviewer now says so.** A caller-supplied `reviewers` set omitting `ac` leaves no acceptance-criteria table, which the outcome cannot approve against — so the review escalated with the bare message `required review evidence is incomplete`, while both visibility channels reported full coverage (`acTableAbsent` was computed as "the `ac` reviewer FAILED", which an *unselected* one never did). An unselected `ac` reviewer now counts as absent exactly like a failed one, the summary carries the `NO AC TABLE` clause, and the failure names the missing reviewer. Nothing refuses a thin set — coverage stays visible rather than enforced.

- **A refused status write can no longer leave the code engine's gate ladder exiting 0.** `gateScript`'s last line is a read-back, so a session that pasted the ladder reported the read's success even when the `--status` write before it was refused — by the `reviewed` gate, or by the source binding on a checkout that moved. Every line that can fail now carries `|| exit 1`, and the status the final read-back must show is the returned `status` field.

- **The shipped, plugin, and local `rdm-review` skill no longer instructs writing or obtaining a `Done:` trailer at the review gate.** Its Gate step still described the pre-phase-45 mechanism — "that flip is owned by the merge-to-main hook" and `rdm hook done-line` to synthesize a directive — which `rdm-land` marking a landed item `done` directly, with no trailer, made both wrong and actively misleading. The Gate step now says plainly that `rdm-land` marks a reviewed item `done` itself after a clean fast-forward onto `main`, and that this gate never sets `done` or amends the reviewed commit.

- **A mistyped reviewer name no longer makes a plan review silently review nothing.** `rdm-wf-plan-review` keeps one refusal — a caller-supplied `reviewers` set in which no name resolves throws rather than reporting a clean review over an empty fleet — but it was raised inside the per-unit parallel fan-out, where a thrown thunk degrades to a dropped unit. `reviewers: ['coherance']` (or `[]`) therefore returned `0 unit(s) reviewed` with no outcome and no error: indistinguishable from a sweep that genuinely found nothing. The set is now resolved at argument-parse time, before any agent runs, so the refusal reaches the caller. Independently, a unit lost for **any** reason is now named on `failedUnits` and in the summary, so "reviewed nothing" can never again present as "found nothing".

- **A phase whose acceptance criteria are followed by explanatory prose is no longer reviewed as having no criteria at all.** The review engines parse an item's `## Acceptance criteria` section into the checklist the code review grades against. Any unindented, non-bullet line after the list had started — ordinary trailing prose, such as a note recording what deliberately is *not* a criterion — discarded every criterion already parsed, and the review then escalated with `acceptance criteria missing or ambiguous` before a single dimension had run. Such a line now simply ends the list instead of invalidating it, so the real criteria are graded and the trailing prose is ignored, which is what it is there for.

- **`rdm` can commit again in an environment with no configured git identity.** Since commits became changeset-scoped, `rdm commit` (and every path that lands one — `rdm bootstrap --init`, `rdm init --remote`, the `Done:` hook, the MCP `rdm_commit` tool) updated `HEAD` through a reference edit that resolved the reflog committer from git config alone, and failed the whole commit with `failed to update HEAD: The reflog could not be created or updated` when no `user.name`/`user.email` was set. rdm's own fallback identity (`rdm <rdm@localhost>`) already signed the commit object; it now signs the reflog entry too. This never surfaced on a repo created by `rdm init`, which writes that fallback into `.git/config`, only on one obtained by clone — so a CI runner or a fresh container bootstrapping a plan repo hit it every time.
- **`rdm verify run --item` now resolves a phase to its roadmap's shared worktree instead of never matching.** Under one-worktree-per-roadmap, a registered worktree is keyed by its bare roadmap slug, but `--item <roadmap>/<phase>` matched on the per-phase key and always fell into the "no worktree" arm — whose suggested remedy, `rdm worktree add <roadmap>/<phase>`, would have created exactly the per-phase worktree this project abandoned. `--item` now routes through the same roadmap-collapse policy the `reviewed` gate's worktree probe already uses, and additionally accepts the kind-prefixed `phase/<roadmap>/<stem>`, `roadmap/<slug>`, and `task/<slug>` grammar that `--on`/`--implements` use, alongside the existing unprefixed `rdm worktree add` grammar. A miss now suggests `rdm worktree add <roadmap>` (or `task/<slug>`), never a per-phase worktree. `--item plan/<slug>` or `--item change/<sha>` — neither names a worktree — is now refused up front with a message naming the grammar `--item` actually accepts, instead of being silently misread as a phase of a roadmap literally named `plan`/`change` and failing with a garbled, misleading message.

- **Plan review now recognizes review findings it recorded with older versions of rdm.** Comments persisted before newer header fields existed were being misidentified as human input, so repeated findings from earlier review rounds were reported as new each time; they are now correctly recognized, preserving their original gating behavior.

- **A code review no longer aborts because the implementation plan was read twice.** `rdm-wf-review-refute-fix` used to re-read the approved plan partway through a review and byte-compare the whole document against the copy it read at the start, failing the run with `implementation plan changed during review` on any difference. A Workflow script has no shell of its own, so both reads cross a model-mediated transport that cannot reproduce a large document byte for byte — a single normalized trailing newline was enough to trip it. In practice this aborted reviews of exactly the long, thorough plans the lane is meant to encourage, threw away everything already computed (the abort fires after the source and acceptance stages have run), and reported a cause that had not occurred. Both the comparison and the redundant re-read are gone, so a review proceeds against the plan it resolved at the start.

- **The emitted `rdm-dispatch-phase` skill no longer tells downstream consumers that two Workflow engines ship.** Its "Why there is no plan-review Workflow call here" section still read "only the two engines named above ship" after the shipped set dropped to one, so every fresh `--skills`/`--plugin` tree (and the checked-in `plugins/rdm/`) asserted a capability count that no longer existed; it now names the one engine that ships, `rdm-wf-review-refute-fix`. The same correction reaches the shipped `rdm-mechanical` agent definition ("the one distributed workflow"), `README.md`'s raw-emission description (1 workflow engine; still 13 files), and `docs/codex-support.md`'s support matrix — whose distributed `rdm-dispatch-phase` row now records one Workflow call with a human approve review as the plan gate, which is what the shipped template actually instructs. `docs/plugin-distribution.md`'s runtime-argument and path examples name a surviving engine, and the last present-tense references to the retired engine in `docs/mechanical-agent-inventory.md` and `docs/review-evidence-closeout.md` are now explicitly historical.

- **`rdm agent-config claude --plugin --out <dir>` now prunes retired Workflow engines from the plugin tree it re-emits, instead of leaving them behind as live entrypoints.** Only the `--skills` path ran the superseded-engine cleanup; regenerating a plugin tree rewrote its files but never removed an engine rdm had retired, and an installed plugin lists every `workflows/*.js` as a callable `rdm:<name>` engine — so a consumer who upgraded rdm and re-emitted kept an orphaned, unmaintained engine in their plugin, silently. Both emission modes now run the same cleanup over the same core table and report each removal, so re-emitting is enough and no stale `workflows/<engine>.js` has to be deleted by hand. As with `--skills`, a file whose content you modified, and any file rdm does not know about, is left in place.

- **Starting a change review from inside the plan repo is now refused instead of silently reviewing the plan repo itself.** With a project that configures no `source.repo`, `rdm review start --on change/HEAD` run from the plan repo used to pin the *plan repo's* own `HEAD` and record a review of plan data as though it were the project's code. It now refuses with a message naming both remedies — run it from the project's source checkout, or set `source.repo` in its `project.md`. A project that deliberately configures its `source.repo` at the plan repo is unaffected.

- **A reviewed range with no commits in it is now refused instead of being recorded.** Standing on the project's default branch makes the derived merge base equal the reviewed head, so the range holds nothing and no `--path` anchor can ever land in it. The refusal names `--base` as the way to say what the change is diffed against. An explicit `--base <head>` is still accepted, since that is how an intentionally code-free review, and a review of an orphan branch's root commit, are recorded.

- **A source checkout that does not contain the reviewed commit is now reported as a missing commit, not a missing path.** `rdm review show` used to claim every anchored file "no longer exists at `<head>`" when the checkout simply lacked the commit — a confidently false statement about files the commit does contain. It now reports the reviewed commit as absent in `source_verification_skipped`, with a fetch / `source.repo` remedy, and leaves each comment's `unresolved_reason` empty, because an environmental skip is not a verdict about the reviewer's quote. `rdm review comment --path` likewise names the missing commit rather than blaming the path.

- **The REST API and the web UI no longer report every change-review comment `unresolved` with no explanation.** `GET /projects/<project>/reviews/<id>` reported all of them unresolved with both `unresolved_reason` and `source_verification_skipped` absent — indistinguishable from anchors that genuinely no longer resolve, and contradicting what `rdm review show --format json` said about the same review. Both the REST response and the HTML review section now resolve change-review anchors against the project's configured local `source.repo` and otherwise state why verification was skipped. A change review also now appears on the detail page of the phase or task its implementation plan implements, which is where its anchors are worth reading.

- **A source path containing `@` or `#` is now refused when you anchor a change-review comment to it.** Those are the two characters the `rdm:src/<path>@<rev>#L<n>` permalink grammar reserves, and nothing escapes them, so a comment on (say) `web/app/@modal/page.tsx` used to be accepted and then emit a `Source:` link that resolved back to the path `web/app/` at a nonsense revision. `rdm review comment --path` now rejects such a path up front, naming the offending character, and every path it does accept is guaranteed to round-trip through the link grammar. Characters the grammar does not reserve — `?`, `%`, spaces, non-ASCII names — are still accepted, and anchors already stored with a reserved character still render rather than failing.

- **Change-review drift detection no longer misses an edit that is masked by a fresh copy of the same text.** Drift used to be decided purely by how many occurrences of the quoted text the file held, so one commit that edited the anchored occurrence away *and* introduced an identical copy elsewhere left the count unchanged and the comment reported `resolved` although the line it named was gone. Resolution now also checks that some occurrence at the tip still sits between the same neighbouring lines the anchored one sat between. The count test is kept as the first of the two clauses, so this can only ever *add* drift detections — nothing that reported `drifted` before can start reporting `resolved` — and code that merely moved with its neighbours, or gained a trailing comment beside the quote, still resolves.

- **A dismissed approving change review no longer satisfies the `reviewed` gate.** An approval whose review was *dismissed* — closed without being acted on — used to keep counting as gate evidence forever. Only `submitted` and `addressed` approvals count now; `addressed` still counts, because there the approval stood and its comments were worked. An item already marked `reviewed` on the strength of a dismissed approval keeps that status (the gate is write-time only), but the next `reviewed` write can now refuse.

- **A stale approving change review is now named as stale instead of reported as missing.** When an approving `change/` review exists but was recorded at a different HEAD than the checkout being marked reviewed, the refusal used to be "no approving change review … record one with `rdm review start`" — telling you to create a review that already exists. It now names the review id, both abbreviated SHAs, and the re-review command. In the same change, the HEAD-freshness check runs on **every** observed checkout rather than only a clean one, so a dirty worktree carrying a stale approval reports the stale refusal (the documented (a) → (b) → (c) order) instead of a cleanliness complaint that hid the real cause. This moves only which refusal is reported: every observed-but-not-clean checkout already failed the cleanliness precondition, so no write that was accepted before is refused now, and none that was refused is accepted.

- **The `# Errors` contract on every gated status-write entry point now lists every gate refusal.** All three — `update_phase_gated`, `update_phase_with_estimate_gated` and `update_task_gated` — omitted the disabled-gate refusal (`--override-gate` passed while the gate is off), and two of them scoped it wrongly under "only when the gate is enforcing", which is precisely when it cannot fire. The third delegated by intra-doc pointer plus a hard-coded count of how many gate variants there were, which this release makes false. All three now enumerate the variants directly, and `scripts/verify-reviewed-gate.sh` gains a section that keeps them complete — discovering gated wrappers by signature, pinning the count so a fourth cannot be silently skipped, and rejecting any re-introduced hard-coded count.

- `rdm backlinks`'s and `rdm link check`/`rdm link list`'s `--help` text, `rdm describe`'s `review.target` field, and the shipped Claude Code instructions template now list `plan/<slug>` alongside `roadmap/<slug>`, `phase/<roadmap-slug>/<stem-or-number>`, and `task/<slug>` as an accepted/linkable form (and, where the surface documents a review target rather than a link, `change/<head-sha>` too) — these had not been updated when `plan/<slug>` and `change/<head-sha>` were added as reference kinds.

- A mistyped `--on plan/<slug>` or `--on change/<head-sha>` review target now gets a factually complete error: `rdm`'s "invalid review target" message lists `plan/<slug>` and `change/<head-sha>` alongside `roadmap/<slug>`, `phase/<roadmap-slug>/<stem-or-number>`, and `task/<slug>` as accepted forms, instead of naming only the first three.

- `rdm backlinks change/<head-sha>` now fails with an actionable error ("names commits in the source repository, not a document in the plan repo") instead of silently succeeding with an always-empty result. A change names source-repository commits, not a plan-repo document, so nothing can ever reference it via an `rdm:` link or an `implements` field — `rdm link check --on`/`rdm link list --on`, which resolve the same reference grammar, already rejected a change target the same way; `rdm backlinks` now matches them.

- A source-repository lookup that genuinely fails — git missing, or a malformed stored `change_branch` refused by the revision-safety guard — no longer silently re-points a change review's drift at the repository's HEAD and reports anchors as resolved or drifted against a revision nobody asked for. `rdm review show` now reports those anchors `unresolved` and says why in its `source_verification_skipped` note, the same way it already degrades when no source repository is reachable at all. A branch that was merely renamed or deleted still falls back to HEAD as before.

- A persisted review now reports how each finding was actually recorded, so a degraded code review can no longer read as a clean one. Findings that never carried a quote are counted separately from anchors that were attempted and failed; each failure records why (quote not found, ambiguous, occurrence out of range, outside a changed hunk, missing path, path not a file, path not applicable, start fallback). A review whose attempted anchors all failed, whose counters do not add up, whose target fell back, or whose committed range was empty is escalated for adjudication instead of approved, and the run summary names the degradation. A comment that anchors on a retry stays a clean result. When a change review falls back to its plan-repo document, the emitted commands can no longer carry change-only flags (`--path`, `--base`, `--implements`) that such a target refuses. A quote that cannot be anchored against a code review — because the review declared no committed code change, or because the finding names no file — is now written as a whole-document comment and counted as degraded, instead of producing a command the binary refuses and losing the whole review along with every other finding in it.

- A `change/<sha>` review's `--path`/`--quote` comment can no longer anchor to a directory or a submodule. `rdm review comment --path <directory-or-submodule>` now fails with an actionable error naming the path and what it actually is, and writes no anchor; a comment anchor stored before this check existed (or hand-edited) is re-checked on every read and degrades to `unresolved` with an explanation instead of resolving — `rdm review show` (human, Markdown, and JSON) prints the reason and emits no `rdm:src/...` permalink for it. The `SourceRepo` port gained `object_kind_at`, answering via git's own object typing (`git ls-tree`) rather than guessing from content, so a normal text file whose contents happen to resemble a directory listing still anchors correctly.

- Keep non-Git CLI builds working and bind standalone code approvals to the intended implementation plan and every acceptance criterion. Restore code-comment anchor and source-link regression coverage.


- Standalone code reviews now resolve and pin the existing shared roadmap checkout and exact commit range, including explicit task bindings. `rdm review source` refuses wrong, moved, or unexpectedly empty sources without creating worktrees; source-bound status writes validate the same identity, and the reviewed gate requires approval for the observed head. Automatic reviews cannot approve with missing dimensions, invalid acceptance evidence, unresolved refutation overflow, failed persistence, or failed status readback.

- Fixed Codex implementation handoffs failing when setting `needs-review` by removing the terminal-only `--commit` flag; source provenance remains in the handoff body and pinned code links.
- Clarified that user-level instruction paths preserve relative `CODEX_HOME`/`HOME` values and resolve them against the invoking process's working directory, rather than guaranteeing an absolute path.
- Added an isolated Codex coexistence check for selecting repository skills alongside installed user/plugin copies without changing those copies, with an explicit-path selection recipe.
- `rdm review comment --path` on a `change/` review now works from **any** directory inside the source checkout, not only its top level. The two git reads behind an anchor disagreed about what the path was relative to: the file content was read with `git show <rev>:<path>` (resolved from the repository root) while the touched-hunk set came from a `git diff` pathspec (resolved from the current directory). Run from a subdirectory, the file read succeeded but the hunk set came back empty, so a file the change genuinely modifies was refused with `'<path>' is not touched by <base>..<head>` — a confidently false error whose suggested remedy ("comment on a file the change modifies") was the thing you had already done. In the agent lane this was quieter still: the review workflows' anchoring fallback turns an out-of-hunk refusal into a whole-document comment, so every anchored finding silently lost its anchor. The diff pathspec is now anchored at the repository root and the diff is forced non-relative (`--no-relative`), matching what `--path`'s own documentation always promised. Both guards are needed: anchoring the pathspec alone still came back empty for anyone with `diff.relative = true` in their git config, since git filters the output to the current directory after matching the pathspec.

- **If your `.git/config` still has a `[merge "rdm-index"]` section from an older rdm, remove it yourself:** `git config --remove-section merge.rdm-index`. rdm does not write `.git/config` and does not clean it up. This matters if your `.gitattributes` still maps `INDEX.md` to that driver: the driver command no longer exists, and git treats a failing merge driver as a conflict whose result is your own side, unmodified and with no conflict markers — so the incoming rows are dropped silently.
- A tracked `.gitattributes` carrying `merge=rdm-index` is **left alone** — it is a file you may have edited, and it is harmless without a configured driver: git falls back to its built-in three-way merge, with proper conflict markers and nothing on stderr. Delete the lines if you like; you do not have to.

- The refusal `rdm commit` prints when another session's flush has overwritten a path this changeset journaled (`Error::ChangesetPathOverwritten`) now states plainly what re-running the recommended command actually does: it re-reads current disk, so the retry will fold in whatever content is there now — which may be another session's already-landed edit — before committing under this session's message. Previously the message only said to "re-run the command that produced your change, then commit," without saying what that retry carries. See `docs/lost-update-evaluation.md` § "Retry attribution (phase 16)" for the recorded decision (this is accepted as the changeset model's rebase-onto-current-disk semantics, not a bug) and its rejected alternative (refuse until the other session commits).

- `rdm commit` no longer loses paths journaled by a concurrent process under the same session id. Under an agent harness that publishes one session id for a whole session (`CLAUDE_CODE_SESSION_ID` and friends), every parallel subagent resolves the same changeset, so a `rdm commit` and a `rdm task create` running at the same time were two processes writing one journal — and the commit rewrote that journal wholesale, silently destroying anything recorded while it ran. With 40 parallel creates and 6 concurrent commits under one session, all 40 tasks landed but both `INDEX.md` files were left dirty, `rdm session list` reported the changeset as having journaled no paths, and the next `rdm commit` disowned those indexes as belonging to another changeset with no way to recover them short of `--all`. A commit now records what it landed by appending a single line rather than rewriting the file, and that record names the exact content it landed — so a path a concurrent process rewrote in the meantime (the regenerated `INDEX.md` files, in practice) keeps its entry and the next commit lands it normally.

- `rdm commit --all` no longer strands a path another process journaled while it ran. It used to snapshot the working tree first and only then read each changeset's journal to clear it, so a record appended in between named content the snapshot never captured yet was cleared anyway, leaving its file on disk claimed by nobody. Every journal is now read before the snapshot and cleared from that read, so a record appended afterwards keeps its claim and the next scoped commit lands it.

- `rdm session gc` gains a second sweep that removes changeset journals which are fully committed and owned by no live session, and reports `Removed N fully-committed changeset journal(s).`; `rdm session list` no longer reports a changeset that claims no paths, matching what it showed before. The sweep is safe to run at any time, including from an unrelated shell while other processes are actively writing: rdm cannot generally tell whether anyone is still appending to a shared changeset (a session id pinned with `RDM_SESSION`, or published by a harness, records nothing on disk that would say so), so instead of guessing, every journal write and every sweep take one kernel-enforced lock — writes share it, a sweep needs it alone. A sweep that arrives while a write is in flight skips that changeset; a write that arrives while a sweep is mid-rewrite waits for it to finish and then lands in the rewritten file; and because the kernel releases the lock the instant its holder exits, a killed sweep can never wedge a write. A write that finds the lock held for longer than 10 seconds by a process that is alive but not running gives up *without* writing, so the mutation is named as unattributed by the next `rdm commit` rather than recorded into a file about to be thrown away. A sweep killed between writing its temporary file and renaming it over the journal no longer leaves that temporary file behind: the next sweep of the same changeset removes it.

- `rdm session discard <id> --force` no longer destroys a concurrent process's record along with the changeset. It used to delete the journal file outright, so a `rdm task create` running at the same moment under the same session id lost its record and was left on disk as unattributed dirt that no later commit would claim. A discard now retires exactly what it read, using the same appended record a commit writes, and removes the file afterwards only when nothing else is writing to it: a concurrent write keeps its record and commits normally, while an uncontended `rdm session discard --force` still leaves no journal behind.

- An idempotent write — a status update that re-sets a field to its own existing value, or any other write whose bytes end up matching what's already at HEAD — no longer leaves a stale journal entry behind forever. Previously, `rdm commit` only cleared a path from the journal when that specific commit actually changed its blob, so a no-op write (and a fully no-op changeset, which never even reached the truncation step) kept claiming a path indefinitely; once another session later edited that same path and landed its own commit, the *next*, entirely unrelated `rdm commit` from the first session was wrongly refused with "another session overwrote it" — a failure with no applicable remedy, since the change that supposedly needs re-running was never actually lost. `rdm commit` now truncates every path it can prove is correctly reflected at HEAD, whether or not this specific commit's tree changed, so a no-op update clears itself out of the way immediately. The same fix covers a no-op *delete*: deleting a path another session already deleted and landed first no longer leaves a stale delete entry in the journal, which previously could make a later, unrelated commit fail with "recreated" once a third session recreated that same path. `rdm commit --all` gets an independent fix: it now clears every changeset's journal on disk (live or orphaned) once the whole working tree is confirmed to equal the new HEAD — including when the tree was already clean before `--all` ran — so `rdm session list` correctly reports nothing outstanding once everything has landed, rather than continuing to show changesets holding paths that are already committed.

- `rdm discard` no longer silently overwrites another session's uncommitted edit to a path this session also journaled. It now compares each path's on-disk content against the digest this session recorded when it wrote there (and, for a journaled delete, checks the path is still absent) before restoring it to HEAD — mirroring the guard `rdm commit` already applies. A path another session has since overwritten, or recreated after this session deleted it, is left exactly as it is and named on a new `skipped:` line, instead of being silently reverted or removed; every other path this session legitimately owns in the same batch still discards normally and the command still exits 0. A session's own edits, and a path nobody else has touched, are unaffected. `rdm discard` also now retires from the journal exactly the claims it read and restored: a sibling's record appended under the same session id while the discard was running keeps its claim and commits normally, where previously it was retired unrestored and its file left on disk as unattributed dirt.

- An agent harness that runs each tool call in a fresh shell no longer leaves a dead session lease behind for every `rdm` invocation. Lease creation now sweeps stale leases before it mints one, so a harness that resolves a new changeset per call keeps a bounded lease directory (about one file) instead of one file per command, each naming a process that had already exited. The sweep only ever removes a lease whose owning process is gone or whose pid was recycled, it never runs when the process table cannot be read, and it never touches a changeset journal — so no in-flight work becomes unrecoverable.

- A harness-published session id (e.g. `CLAUDE_CODE_SESSION_ID`) now always wins over an inherited ancestor lease, closing a session-merging bug: previously, once one shell in a session's ancestry had run a single bare (harness-less) `rdm` invocation, every Claude Code session launched under that shell afterward — regardless of its own distinct harness session id — silently inherited that shell's lease and shared a changeset with it, so two independent Claude Code sessions launched from one already-leased terminal could sweep each other's uncommitted work into the same commit. Two sessions launched this way now resolve distinct session ids as expected, while a single session's identity remains stable across repeated invocations.

- `rdm session adopt <id>` now refuses up front, with an actionable error naming the offending variable, when the caller's environment carries a harness session variable (e.g. `CLAUDE_CODE_SESSION_ID`) — instead of reporting success while silently doing nothing. Adoption works by re-pointing the caller's inherited-lease state, but a harness variable now always outranks that lease (see above), so the repointed lease was never being consulted by the caller's own subsequent `rdm session id` calls; the command previously printed "Adopted changeset …" even though the session kept resolving its unchanged harness id. Adopt from a shell with no harness variable set, or pin the id explicitly with `RDM_SESSION=<id>` instead.

- `rdm config set` now stages `rdm.toml` through the plan repo's `Store`, the same path `rdm init` already used, instead of a raw filesystem write that belonged to no changeset. Previously, after `rdm config set`, `rdm status` misreported the change as belonging to "another changeset" and a scoped `rdm commit` (no `--all`) silently landed nothing — only `rdm commit --all` could commit it. `rdm config set` followed by a scoped `rdm commit` now lands `rdm.toml` under the caller's own changeset like any other write. As a narrow, deliberate side effect, `rdm config set` (non-`--global`) against a directory that has never been `rdm init`'d now fails with an actionable error instead of silently writing a git-less `rdm.toml`, matching every other mutating rdm command.

- `rdm status`, `rdm commit`, and `rdm discard` now distinguish two previously-conflated kinds of dirty path outside the caller's own changeset: paths a real other live or orphaned changeset claims ("belong to another changeset", recoverable via `rdm session list` / `rdm commit --changeset <id>` / `--all`) versus paths no changeset claims at all ("are not attributed to any changeset" — a write outside rdm, or dirt predating session-scoped commits — recoverable only via `--all`, since there is no changeset id to target). Previously both were reported as belonging to "another changeset", which was actively wrong for the unattributed case and pointed at a recovery route (`rdm session list`) that could never find anything.

- **`rdm commit` no longer aborts when another session created — but has not yet committed — the project your work lives under.** One session running `rdm project create alt` and leaving it staged, while a second created a task under `alt` and committed first, used to fail that second commit outright with `project not found: alt` — actively misleading, since the project *had* just been created. Your work now lands. The one trade-off, made deliberately: the `INDEX.md` that commit carries has no row for your new document yet, because writing one would mean committing a `projects/alt/INDEX.md` for a project whose `project.md` the commit does not contain. Nothing is lost and nothing needs doing — the rows appear automatically as soon as the other session commits its project. The committed index still never names a file the commit does not contain.

- **Two sessions editing the same item no longer silently drop each other's changes.** Previously, if you and a colleague (or two agent sessions) both ran `rdm task update <slug> --tags …` against the same task, both read the same tags and whoever wrote second simply won — the other's tag was gone, both commands exited 0, and nothing anywhere reported it. Since `--tags` replaces the whole list on update, that is how a reserved tag like `needs-plan-review` or `depends-unlanded` could quietly disappear. rdm now refuses the losing write instead: if an item changed on disk after your command read it, the command fails with an error naming the item (`refusing to write task/fix-bug: it changed on disk after this command read it …`), **nothing at all is written** — not even the unrelated files that command was about to touch — and re-running it applies your change on top of the current content. The same protection covers the gap between writing and committing: `rdm commit` now refuses to land a file another session overwrote after your session wrote it, rather than committing their content under your message. Your own back-to-back commands are unaffected, because the check compares file *content* and never who wrote it; the generated `INDEX.md` files are exempt, since every mutation legitimately rebuilds them. On the `Done:` hook path a conflict is logged and the hook still exits 0, so it can never fail the `git commit` or `git merge` that triggered it. Over HTTP both refusals are `409 Conflict`. Deletions are covered too — see the entry below. The evaluation that chose this mechanism, and every gap it deliberately does not cover, is in `docs/lost-update-evaluation.md`; gated by the new `scripts/verify-lost-update.sh`.

- **A staged deletion no longer wipes a file another session recreated at that path.** rdm's workflow deliberately separates staging from committing, so the gap between `rdm promote` (or `rdm roadmap delete`) staging a deletion and your later `rdm commit` landing it can be arbitrarily long. If another session created a new item at that same path in the meantime, your delayed commit used to remove their file from the landed tree with no error and exit 0 on both sides — their work was gone, and the only trace was that the file still sat on disk while being absent from git. `rdm commit` now refuses instead, naming the item: `refusing to commit the deletion of task/fix-bug: it is present on disk again, so another session recreated it after this changeset deleted it …`, states that nothing was committed, and tells you to re-read the item and re-run your delete if it is still right. Your own staged work is unaffected — a path you wrote and then deleted, or created and then deleted, before committing still commits cleanly, as does a deletion another session already landed — because the check asks only whether the path you emptied is filled again at commit time, never who emptied it. The generated `INDEX.md` files are exempt, since every mutation rebuilds them. Over HTTP the refusal is `409 Conflict`.

- **A code-mode review finding now carries a structured, repo-relative `path` distinct from its free-text `location`, so a persisted change review anchors reliably instead of silently downgrading.** A finder's `location` field is conventionally `<path>:<line>`, but it stays free text and may carry extra human-readable detail past that (e.g. `"src/x.rs:12-18 (mirrored at ...)"`) that defeated the anchor writer's end-anchored suffix-stripping heuristic — the finding's genuine `quote` then silently degraded to an untraceable whole-document comment, indistinguishable from a finding that never asked for a file anchor at all. Code-mode finders are now asked for `path` explicitly whenever they supply `quote`, and the writer tries that structured field first, falling back to the old `location`-parsing heuristic only when it is absent. A persisted comment now records, in a new `anchor` header line, whether its anchor landed (`path`/`quote`), was never requested (`wholeDocumentIntended`), or was dropped at build time (`degraded`) — and a review whose anchors degraded now says so, with a count and reason breakdown, in its own persisted summary.

- **A finder-declared `path` carrying a stray `:<line>` suffix no longer aborts an entire persisted review.** The prompt asks for a bare repo-relative `path`, but a finder that pattern-matches the adjacent `location: <path>:<line>` line sometimes echoed the suffix onto `path` too (e.g. `src/foo.rs:12-18`) — the validity check accepted it anyway (it still looked path-shaped), so the writer emitted an unrefusable `--path`, the real binary refused it outright, and the ladder's `|| exit 1` left a draft review behind with nothing recorded. A trailing `:<line>` or `:<start>-<end>` suffix is now stripped from a declared `path` before it is validated (the same heuristic already applied to `location`), so the finding still lands a real anchor instead of aborting the run. The finder prompt and schema documentation now say explicitly that `path` takes no line suffix.

- **A review whose comment anchors ALL degraded at persist time is now distinguishable, by the caller, from an ordinary clean persist — including an anchor the real binary only refuses once the ladder actually runs.** Previously the all-degraded signal was computed purely at build time, so a finding whose `path` passed every build-time check but whose quote sat outside a hunk the change touches (or whose path fell outside the reviewed range) was invisible: the emitted `--path`/`--quote` line simply aborted the whole ladder. The persist ladder now retries such a refusal itself, mechanically: the same comment is re-emitted whole-document, header-marked `anchor: degraded`, and tallied at run time. The ladder's trailing `printf 'anchorsDegraded=%s\n' "$RDM_PERSIST_ANCHORS_DEGRADED"` line now reports the combined build-time-plus-run-time result — `all`, `partial`, or `none` — rather than a build-time-only preview. `rdm-dispatch-phase` now parks `blocked` by reading that printed line directly, rather than the build-time-only `result.persistDegraded.all` field (still returned, now documented as a preview only), and no longer needs its own prose fallback for a refused anchored comment. The engine's own headless `gate: true` path gained the same protection: its emitted `gateScript` refuses to write `reviewed` when the `RDM_PERSIST_ANCHORS_DEGRADED` environment variable (threaded from the persist ladder's own output) reads `all`. A partially-degraded run still proceeds normally. The persisted review itself now carries the real result too: whenever the combined build-time-plus-run-time degraded total is greater than zero, the ladder appends one whole-document note comment, before submitting the review, stating how many of how many requested anchors could not be placed — a review whose anchors all degraded at run time used to persist with a clean-looking summary and no trace beyond a per-comment header and a stdout line nothing ever wrote back to the document. The all-anchors-degraded gate rule is also single-sourced now, as `persistDegradationGateLines()` in the shared review pipeline, rather than a hand-copied shell block in the engine's driver region.

- **`parseCommentHeader` now accepts a legacy seven-key comment header** (persisted before the `anchor` header line was added) instead of returning `null` and having it misread as an unheadered human comment — which silently broke `priorFindingsFromReviews`'s repeat-finding detection for every review persisted before that change. `anchor` comes back `undefined` (unknown), never guessed, for such a comment.

- **`rdm review start`/`comment`/`submit` no longer hang reading stdin under a non-interactive caller** (e.g. an agent holding stdin open as a never-closing pipe) when `--body` is omitted. They previously blocked on a stdin read before `--no-edit` was even consulted, so `--no-edit` could not save you; they now read a body only from `--body`, or interactively from `$EDITOR`/`$VISUAL` on a real terminal without `--no-edit`. This was deadlocking the very first `review submit` in every persist ladder `rdm-wf-plan-review`/`rdm-wf-review-refute-fix` emit. Independently, every `rdm` line those ladders emit (including `lib/plan-review.mjs`'s tag-clear gate) now redirects stdin from `/dev/null` too, for defense in depth.

- `rdm-dispatch-phase`'s code-review stage now runs its finders and refuters on the resolved `review-find`/`review-verify` models instead of silently inheriting the orchestrating session's model — the same models the plan-review stage already used.

- **A difficulty-only `phase update` no longer strands a stale auto-derived model tier.** Raising (or lowering) `--difficulty` without an explicit `--model` now re-derives the model tier when the previously recorded tier matches what the difficulty being replaced would itself have derived; a tier a human explicitly chose (that doesn't match its own difficulty's derive) is still preserved.

- The shipped review skill no longer claims a `medium`→sonnet built-in default; it points at `rdm model show` and passes the resolved effort.

## [0.21.0] - 2026-09-03

### Added

- rdm's machine-facing `--format json` contract is now frozen as committed golden files under `tests/golden/` — one snapshot per JSON-emitting read command (`info`, `roadmap`/`phase`/`task` list/show, `list`, `search`, `next`, `tree`, `describe`, `tag list`, `backlog report`, `model show`, `review list`/`show`/`requests`, `worktree list`/`current`), captured against a deterministic fixture and redacted so it stays reproducible across machines and days. A new `scripts/verify-golden-json.sh` re-captures and diffs on every CI run, so breaking the JSON contract an editor or plugin integration depends on now fails CI with an actionable re-bless hint (`scripts/capture-golden.sh`) instead of shipping silently. See `tests/golden/README.md`.

- A new `rdm info` subcommand reports what rdm actually resolved for the current environment in a single call: `{root, project, default_branch, default_format}`. This closes the gap for an editor or plugin integration that needs to map its working directory to a plan repo without scraping the text-only `rdm config list` (which ignores `--format json`) or reading `rdm.toml`/`config.toml` directly. `--format json` emits the four fields with `project` omitted entirely (not `null`) when it cannot be resolved, so a plugin can detect "no project selected here" by the key's absence rather than by a special value; `rdm info` (human) and `--format markdown` show the same values each paired with the source it came from (CLI flag, environment variable, repo config, global config, or default), and `--format table` is rejected with the same actionable message shape as `rdm next`/`rdm tree`. Every value follows the exact precedence the rest of the CLI already uses — including that `project` is resolved via `RDM_PROJECT`, not the `RDM_DEFAULT_PROJECT` env var `config list`/`config get` check for the unrelated `default_project` config key, and that `default_branch` has no env-var layer at all. `rdm info` works before `rdm init` (like `rdm describe`/`rdm model`), and root resolution failing (e.g. no `$HOME` and no `RDM_ROOT`) is still a hard error, since only project resolution is made optional. `rdm.toml` is read once per invocation — the repo-vs-global source labels reuse the same `resolve_config_value` precedence helper `rdm config get`/`config list` already use, rather than a second raw parse — so a malformed `rdm.toml` reports its parse-error warning exactly once, not twice.

- A new repo-only `dispatch.verify` config key declares the single command that verifies a project. `rdm config set dispatch.verify "<cmd>"` writes it to the repo `rdm.toml` (`rdm config get dispatch.verify` reads it back, `rdm config list` shows it); it is rejected with `--global` with an actionable error, because a verify command is a property of a project rather than of a user, and an empty or whitespace-only value is refused rather than silently disabling verification. The autonomous dispatch lane (`rdm-wf-dispatch-phase`, and therefore `rdm-do --auto`, `rdm-dispatch-phase` and `rdm-autopilot`) now runs that command once after each implementation attempt, in the item's worktree, and reads its exit code: a non-zero exit — or a verification that could not be run at all — sends the item back through the existing rework budget with the failing command and its output tail handed to the rework implementer, instead of reporting the phase reviewed. The resolved command is also shown to the implementer up front as available tooling, so it is run proactively rather than discovered as a failure. rdm runs the one command and nothing more: it never decomposes, reorders, partially runs, retries, or times out the command — ordering, parallelism and per-tool configuration stay in whatever task runner the command invokes. See `docs/verify-gate.md`.

- `rdm config get <key> --raw` prints the resolved value alone — no `(source: …)` annotation, and no output at all when the key is unset — so a script or agent can consume the value verbatim instead of parsing it out of the human-readable line. The dispatch verify gate reads `dispatch.verify` this way; without it, a value read back through the annotated form would be handed on as `<cmd>  (source: repo config)` and fail as a shell syntax error. The default output is unchanged.

- Plan review now checks a plan against the roadmap's recorded `## Intent`. A new `intent-alignment` dimension asks two questions the other plan lenses structurally cannot: could every acceptance criterion pass while the recorded "Done looks like" stays false (divergence), and does any step pursue something recorded as a non-goal (scope creep)? An acceptance criterion can be internally coherent and still leave the stated goal unmet — that is exactly what this catches. A phase inherits its parent roadmap's intent, so reviewing a roadmap checks the roadmap body and every phase against the same recorded goal. When no intent is recorded — no `## Intent` section, a section reading `(not captured)`, a partially-filled one, or a caller with no roadmap in hand — the check does **not** run: no agent is dispatched, nothing is blocked, and the absence is reported back as a non-blocking suggestion naming the missing input rather than failing the plan. Ships in `rdm-plan-review` (CLI and MCP) and in the distributed workflow engines emitted by `rdm agent-config claude --skills` / `--plugin`. It is also live on the autonomous dispatch path: `rdm-wf-dispatch-phase` reads the parent roadmap's body alongside the phase in its existing Stage-0 fetch (no extra agent), and the three shims that pre-fetch that metadata themselves — `rdm-autopilot`, `rdm-do --auto`, and `rdm-dispatch-phase` — now read it too and hand it over as `roadmapBody`, so a phase dispatched by autopilot is checked against its roadmap's recorded intent rather than silently reported as having none. That field is optional: a failed roadmap read, or a caller still on the older payload shape, degrades to the same non-blocking suggestion.

- The `rdm-roadmap` skill now runs a short, bounded interview with the operator before designing phases — at most 3-5 closed-form questions, one at a time, covering the goal as an observable end state, what is explicitly NOT wanted, and one operator-testable "done looks like" signal. Every answer is recorded verbatim into the roadmap body's new `## Intent` section (with unresolved high-impact questions listed under `Open`); the interview terminates early on an operator signal ("done", "that's it", "no more"), and a headless run with no human present writes `(not captured)` instead of guessing. `rdm-plan-review` now offers the same capture, interactively, for a roadmap or task whose intent was never recorded — skipping silently when it already reads `(not captured)`, a deliberate prior opt-out. Ships in both the CLI and MCP variants of the `rdm-roadmap` and `rdm-plan-review` skill templates (`rdm agent-config claude --skills` output). The `## Intent` section now follows a canonical grammar both skills write as a literal, fill-in-the-blanks template — `**Goal.**`, `**Non-goals.**`, `**Done looks like.**`, and `**Interview.** (captured YYYY-MM-DD)` — so every captured section shapes the same way. `Non-goals`, `Interview`, and an optional `Open` list may be absent; `Goal` and `Done looks like` are what make a section count as captured rather than present-but-empty. This is prose only — no parser, no splice operation, no `rdm intent` command, and no MCP intent tool.

### Changed

- A dispatch that reports an item `reviewed` has now committed everything the run produced. Previously, when the code review fixed a small finding inline, the fix was left uncommitted in the item's worktree and the dispatch still returned `reviewed` — and because landing rebases before merging, that remediation never shipped, so the finding it satisfied was satisfied by nothing. Three changes close that: the review's fix-applying step now commits its own change, with a conventional-commit message whose body carries a `Review-Finding: <id>` line naming each finding that commit closes, and reports the resulting short sha back so the finding **and the commit that closed it** are both visible in the dispatch outcome (on a parked outcome too, not just a clean one); a fix that lands after the verification command already ran now re-runs it, so nothing ships unverified; and a dispatch whose worktree is still dirty at the end comes back as `rework` naming the uncommitted paths instead of reporting the item reviewed. The outcome vocabulary is unchanged (`reviewed | rework | escalated`), the rework budget is not re-entered, and `--plan-only` runs are unaffected. Applies to the autonomous dispatch lane everywhere it runs — `rdm-do --auto`, `rdm-dispatch-phase`, `rdm-autopilot`, and a direct `rdm-wf-dispatch-phase` invocation — both in this repo and in the engines emitted by `rdm agent-config claude --skills` / `--plugin`. See `docs/verify-gate.md` § 8.

- A dispatch that cannot determine how to verify itself now escalates instead of silently reporting success. When `dispatch.verify` is unset, the dispatch first tries to discover a verification command from the project's CI configuration (`.github/workflows/`, `.circleci/config.yml`, `.gitlab-ci.yml`), then `docs/principles.md`, then `CLAUDE.md`/`AGENTS.md`; only if all three yield nothing does it stop — before planning or implementing anything — and report the item `blocked` with a summary naming the config key and every source it checked. A `--plan-only` run is exempt, since it does no implementation. The outcome vocabulary is unchanged (`reviewed | rework | escalated`), and repeated verification failures consume the existing code-rework budget rather than a second one.

- The canonical review's refuter no longer accepts "it's documented / known / already accepted as scope" alone as grounds to dismiss a finding that contradicts the target's stated goal or recorded intent — a recorded deferral is now treated as evidence the defect is real, not evidence it isn't. Genuine technical uncertainty is unaffected: the existing default-to-refuted stance for a finding that can't be verified from the actual code or plan is unchanged. Separately, the always-on acceptance-criteria dimension now requires a criterion the target itself defers, caveats, or ships with acknowledged gaps to be reported as a blocking finding rather than marked PASS, so a "ship with caveats" verdict can no longer read as a clean one. Both changes apply to every surface the canonical review powers — the `rdm-review` and `rdm-plan-review` skills (CLI and MCP) and the `rdm-wf-review-refute-fix` / `rdm-wf-dispatch-phase` / `rdm-wf-plan-review` workflow engines, both distributed (`rdm agent-config claude --skills`/`--plugin`) and local to this repo.

## [0.20.1] - 2026-08-26

### Changed

- The `rdm-do` skill now pre-approves the `EnterWorktree` tool in its `allowed-tools` frontmatter, so a Claude Code user invoking `/rdm-do` no longer has to manually approve the one-time worktree entry the skill's "Get into the roadmap's worktree" step performs. The skill body already told Claude to use `EnterWorktree({path})` on first entry from the main checkout, but the tool was absent from the grant list, so every first-phase run stopped on a permission prompt. Applies to `.claude/skills/rdm-do/SKILL.md`, the shipped CLI template (`rdm agent-config claude --skills` output), and the checked-in plugin tree at `plugins/rdm/skills/do/SKILL.md`. The MCP variant is unchanged — it enters the worktree by `cd`ing into the path `rdm worktree add` returns and never calls `EnterWorktree`.

- The `rdm-do` skill now also pre-approves `ExitWorktree` and knows how to use it. Step 4's **Mismatch** branch (switching from one roadmap's worktree to another's) previously prescribed a relaunch/`cd` as its only path, since `EnterWorktree`'s `path` form is rejected from inside another worktree unless the target lives under `.claude/worktrees/`. It now prefers an in-session path instead: `ExitWorktree({action: "keep"})` back to the session's original launch directory, then `rdm worktree add <slug> --project rdm`, then `EnterWorktree({path})` into the target roadmap's worktree — falling back to relaunch/`cd` only on a host without these tools, or when the current worktree was entered by launch/`cd` rather than by `EnterWorktree` (in which case `ExitWorktree` is a documented no-op). The prose also states two hard rules: always pass `action: "keep"`, never `"remove"` (worktree cleanup belongs to `rdm-land`), and that finalize never auto-exits the worktree — the session stays in place so the next phase of the same roadmap and a subsequent `rdm-land` run both continue in it. Applies to `.claude/skills/rdm-do/SKILL.md`, the shipped CLI template, and the checked-in plugin tree at `plugins/rdm/skills/do/SKILL.md`. The MCP variant is unaffected, as it never calls `EnterWorktree`/`ExitWorktree`.

## [0.20.0] - 2026-08-22
### Changed

- `rdm-wf-plan-review`'s `--roadmap <slug>` sweep (and the equivalent bare positional `<slug>`) now excludes any phase whose status is exactly `done` or `wont-fix` from the review/act/gate pipeline entirely, instead of dispatching the full find-refute-gate fleet against a phase with no implementation left to vet and then attempting to clear `needs-plan-review` on it. The exclusion is fail-open — a phase with a missing, blank, or unrecognized status stays in the fan-out — and reported, never silent: the run's result carries a new `skippedPhases: [{ stem, status }, …]` field, and the roadmap's aggregate summary and final log line both name the skip count and every excluded phase's stem and status. Explicitly targeting a single terminal phase (`--roadmap <slug> <phase>` or the positional `<slug> <phase>` form) is unaffected — it is always reviewed regardless of status; only the roadmap-wide sweep filters. This changes the workflow bytes `rdm agent-config claude --skills` and `--plugin` emit (and the checked-in `plugins/rdm/` tree) since it is local-only (`rdm-wf-plan-review.js` is not a distributed engine), and the `rdm-plan-review` skill's fully-interactive prose (local shim and both shipped CLI/MCP templates) documents the same behavior for a human driving the review without the `Workflow` tool.

- `rdm-wf-plan-review` no longer dispatches a `unit-of-work` finder agent for a task, a roadmap's own body, or an `--implementation-plan` target — only a phase unit has a unit-of-work contract to judge. Previously every review unit passed no `signals` into the shared review pipeline, so its selection step fail-opened to every dimension (correct for a caller with no target-type information, but wasteful here since the target type is always known) and a separate consumer-side filter silently discarded the resulting `unit-of-work` findings afterward. Each review unit now threads a minimal `signals: { targetType }` object, so the dimension is scoped out before its agent is ever dispatched — one fewer judgment-tier agent per task review, per `--implementation-plan` review, and per roadmap-body unit of a `--roadmap` sweep. A phase unit is unaffected: it still runs `unit-of-work` exactly as before. The consumer-side filter remains in place as a defense-in-depth backstop for any other caller of the pipeline that legitimately omits signals.

- `rdm-wf-plan-review`'s `needs-plan-review` gate now explains itself, can be handed back to the caller, and reports a failure loudly. Previously the gate delegated a bare "run these two commands" instruction to a sub-agent, carrying none of the review that justified it; safety classifiers read that as an unmotivated state mutation and blocked it three times across two runs, so units that legitimately reached `reviewed` — including one with zero blocking findings after a full review pass — kept their tag anyway, and the run reported `clearsPlanReviewTag: true` alongside `tagCleared: false` with nothing else to show for it. Three changes: (1) the gate instruction now carries an authorization preamble and the actual review evidence — that the operator invoked the plan-review skill and that clearing on `reviewed` is its specified behavior, which dimension finders ran, how many findings they produced, how many an independent refuter graded, that none survived at blocking severity, the exact tag list about to be written, and that the write touches one reversible metadata tag and no rdm status, code, or land-time directive — and that authorization is honest about its own coverage: refutation is deliberately not total (a non-gating `suggestion` is never refuted, a finding past the per-unit refutation budget passes through un-refuted, and a crashed refuter leaves its finding un-refuted, none of which prevents a `reviewed` outcome), so the gate reports the unit's real graded/un-graded split, itemised by severity and reason, instead of claiming blanket per-finding grading its own evidence block would contradict; (2) a new `gateMode: 'return'` argument makes the workflow compute the gate and write **nothing**, returning `gateAction.commands` (plus the sibling-preserved `remainingTags`) for the caller or a human to apply — the supported checkpoint when the session running the review also authored the plan. Because that hand-back *is* the escalation path, the deferral is self-describing without anyone reading the JSON: the unit's `summary` gains a lowercase `[gate deferred: … — apply: <update> && <commit>]` clause carrying the exact commands, and the run reports a `gateDeferredCount` kept strictly separate from the blocked count, so a surface that only ever logs the summary is already reporting what a human needs to run; (3) a gate that should have cleared the tag and did not is now impossible to miss — an uppercase `[GATE BLOCKED: … apply manually: <commands>]` clause on the unit's and the run's `summary`, a `gateBlocked` flag with a `blockedReason` distinguishing a refusal from a crashed agent, a dedicated log line on both failure paths, and a run-level `gateBlockedCount`. A healthy run's summary is byte-unchanged, and the uppercase/lowercase markers keep a genuine failure separable from a deliberate hand-off by a plain grep. The self-review decision this rests on, its boundary, the verbatim classifier blocks with per-claim rebuttals, and the explicit non-goal (no harness can prove a non-deterministic classifier stops blocking) are recorded in `docs/plan-review-gate-policy.md`.
- The `rdm-plan-review` skill (raw emission via `rdm agent-config claude --skills`, the plugin tree at `plugins/rdm/`, and both CLI/MCP templates) now states the gate's self-review policy in its generated spec: clearing `needs-plan-review` on a `reviewed` unit is specified behavior rather than self-approval and should be stated together with the review evidence that justifies it; a tag write that was supposed to land and did not must be reported at the top of the report with the exact command to run; and a session that authored the plan it is reviewing may decline to perform the write at all and hand back the commands instead. It is written in terms of the write itself, so it applies whether the surface runs the two `rdm` commands from its own prose or a driver runs them — the local-only `rdm-wf-plan-review` workflow's `gateMode`/`gateAction`/`gateBlocked`/`gateDeferred` argument and result fields are deliberately kept out of the shared spec, since a skill that has no such driver could not act on them. Regenerate rather than hand-patch.

### Fixed

- `rdm-wf-plan-review`'s roadmap-body review unit no longer silently accepts a fetch-status sentence (e.g. "Successfully fetched roadmap X with all phase details from the rdm project.") in place of the real roadmap body. A second, independent mechanical call re-reads the roadmap and reports a checkable property of its body (character length and first line), compared against what the primary fetch transcribed; a confirmed mismatch discards the whole fetch and fails closed exactly like the existing empty-body precedent, leaving `needs-plan-review` in place instead of silently reviewing nothing and clearing the tag. An unavailable or erroring check degrades to "proceed unverified" rather than "confirmed corruption," so a flaky verification call can never strand a legitimate roadmap. Scoped strictly to the agent-fetch roadmap path — never the caller-hoisted payload, and never phase/task targets. This does NOT collapse into the tag-clobber fix's `fetchTranscriptionOk` check below (the roadmap's own "Known overlap to resolve at phase 3" directive flagged the two as a possible duplicate): `fetchTranscriptionOk` is deliberately body-content-blind — it validates phase-stem convention and reserved tag tokens, never body text — so it cannot detect a fetch whose body is a fabricated status sentence with otherwise-clean stems/tags, which is exactly this defect's evidence; the two checks are independent, not redundant.
- `rdm-wf-plan-review`'s `needs-plan-review` gate now caches an item's real tags immediately once its fetch is accepted — before any further processing — and writes back only from that cache, never from the copy the review pipeline itself carries internally. Previously the tag write read the same in-flight value the review machinery used for its own unrelated purposes, so the write's safety depended entirely on that value never having been touched downstream; now the write path is structurally decoupled from the review pipeline's internals, closing the last literal gap in the tag-clobber hardening below.
- `rdm-wf-plan-review`'s standalone fetch step (used whenever a caller does not supply pre-fetched `rdm` data) now rejects a transcription that doesn't match `rdm`'s real phase-naming shape or that leaks the fetch prompt's own scaffolding words into tags, retrying once before giving up and leaving the item's tags and `needs-plan-review` status untouched — so a misbehaving fetch can no longer silently overwrite a roadmap's or task's real tags. This closes the last gap left after the fetch-stage redesign described below: that redesign already rejected an identity mismatch (wrong slug/stem/roadmap), but still trusted its own transcription unconditionally once the identity checks passed. The new check is body-content-blind (it only inspects phase stems and tags, never the free-text body), and both previously recorded production corruptions are replayed as regression tests to prove it discriminates them.
- `rdm-wf-plan-review`'s fetch stage no longer asks an LLM agent to interpret or compose `rdm`'s JSON output into a summary object — it now only transcribes the raw command output verbatim, with all parsing, field extraction, and identity validation performed deterministically by the workflow itself. Previously the `fetch:roadmap`/`fetch:<kind>` mechanical agents were handed a schema and asked to fill it in from `rdm ... show --format json`, which twice produced a schema-valid but completely fabricated response in production (run `wf_e3402021-0af`: the roadmap's real body/tags/phases were replaced with prompt-echoed junk and five of six phases vanished into a single phase entry stamped with the roadmap's own slug) — the plan-review gate then faithfully wrote that fabricated tag list over the item's real tags. The redesigned fetch agents transcribe raw stdout only; the workflow's own new identity/collision checks reject a payload whose phase stem collides with the roadmap's own slug, whose phase stems duplicate, or whose phase block disagrees on which roadmap it belongs to — failing the whole fetch closed (leaving `needs-plan-review` in place, no tag write) rather than accepting it. The roadmap fetch stays at exactly **one** mechanical agent call regardless of phase count — it does not become a per-phase fan-out. The standalone phase-identity check also accepts the documented `<roadmap-slug> [phase-number]` positional form: a bare phase number is matched against the fetched response's own numeric `phase` field (not string-compared against the CLI-resolved full stem), so a correctly-fetched numeric phase target is no longer rejected as a false identity mismatch.
- The `rdm-wf-review-refute-fix` and `rdm-wf-plan-review` Workflow engines now correctly handle a stringified `args` payload, which some LLM callers deliver despite the Workflow tool's object-args contract. Previously, `rdm-wf-review-refute-fix` silently fell back to its legacy survivors-only shape and discarded the AC table, outcome, and status whenever `args` arrived as a JSON string instead of an object; it now returns the full outcome in that case too. `rdm-wf-plan-review`'s optional mechanical/find/verify model hoist likewise failed to recognize a stringified `args`, running a redundant bootstrap agent on every such invocation instead of skipping it as designed.
- `rdm-land`'s step 4 ("Re-run the CI-equivalent checks") no longer hardcodes rdm's own `cargo fmt` / `cargo clippy` / `cargo nextest` commands as the operative gate. A downstream consumer in any other language had those three commands fail outright on every landing attempt, since failing checks are an abort condition. The step now instructs discovery of the consuming repo's actual checks, in order: its CI config, else `docs/principles.md`, else `CLAUDE.md`/`AGENTS.md`, keeping rdm's cargo triad only as an illustrative example; when none of those sources name any checks, the skill aborts and escalates rather than silently skipping the gate. Applied to `rdm-core/src/templates/skill-land-{cli,mcp}.md` (and therefore `rdm agent-config claude --skills`/`--plugin` output and the checked-in `plugins/rdm/skills/land/SKILL.md`), `.claude/skills/rdm-land/SKILL.md`, and `docs/landing.md`.
- `rdm-wf-plan-review` no longer misclassifies a roadmap, phase, or task with zero tags as a corrupted fetch. `rdm ... show --format json` omits the `tags` key entirely for an untagged item rather than printing `[]` (rdm-core's real, deliberate wire contract), but the validators guarding both the fetch-agent path and the caller-hoisted path required a real array and rejected the omission outright — an untagged item, or a roadmap with even one untagged phase, could never be plan-reviewed, since the roadmap-wide check is all-or-nothing across every phase. A missing `tags` key is now normalized to `[]` at all five validation sites (the caller-hoisted payload, its per-phase entries, and the standalone roadmap/phase/task extractors); a `tags` key that IS present but malformed (not a string array) is still rejected exactly as before. The `needs-plan-review` gate write is unaffected — an untagged item that reaches `reviewed` still gets a real `--tags ""` from the pre-fetch tag cache, never a fabricated list.

## [0.19.0] - 2026-08-10
### Added

- `rdm agent-config claude --skills --out <dir>` (both the plain CLI and `--mcp` variants) now also emits `.claude/agents/rdm-mechanical.md`, the mechanical-transcription custom-agent definition rdm's local-only Workflow engines resolve against via `agentType`. New public API `rdm_core::agent_config::generate_agents()`, a separate emission surface from `generate_skills`/`generate_workflows`. Neither distributed workflow engine references it yet, so this is a forward-looking emission: `scripts/verify-agent-config-distribution.sh` gained a byte-identity check plus a reference-resolution check (§ 3c) that resolves any future `agentType:` reference in an emitted workflow against the emitted agent-definition set, backed by planted-corruption self-tests. `.claude/agents/` is no longer local-only; see `CLAUDE.md`.
- `rdm-core` can now emit rdm's Claude Code lane as an installable **plugin tree** as well as the existing raw skills tree. New public API in `rdm_core::agent_config`: `generate_plugin_manifest()` returns the `.claude-plugin/plugin.json` manifest (name `rdm`, the crate version, a plugin-facing description, and an author block — deliberately no `workflows` key, since that directory is convention-discovered and the key would replace rather than add to the default), `generate_plugin_skills()` / `generate_plugin_workflows()` return the eleven skills under `skills/<name>/SKILL.md` and the two engines under `workflows/` at the plugin root, and `generate_plugin_files()` returns the whole 14-file tree as `PluginFile { relative_path, content }`. In plugin mode skill names drop their `rdm-` prefix (the `rdm:` plugin namespace already disambiguates, so the skill is `rdm:roadmap` rather than `rdm:rdm-roadmap`), skill bodies name engines by the namespaced form `rdm:rdm-wf-dispatch-phase` instead of by a `.claude/workflows/…` path — **every** mention is rewritten, including the operative "invoke the Workflow with `{ … }`" instructions in the `autopilot`, `dispatch-phase` and `do` shims, so a plugin-installed shim always dispatches through the namespace the runtime actually resolves (engines this distribution does not ship, such as `rdm-wf-estimate`, stay un-namespaced, since namespacing them would name a plugin entry that does not exist) — and every shim that needs an rdm binary carries a note on how to resolve one from a plugin install (`--rdm-bin`, then `RDM_BIN`, then `PATH`, with an actionable error if none resolves). Engine names keep their `rdm-wf-` prefix, which is what keeps the emitted skill names and engine names disjoint. Existing `rdm agent-config claude --skills` output is byte-for-byte unchanged.
- `rdm agent-config claude --plugin --out <dir>` now writes that plugin tree to disk: the manifest at `<dir>/.claude-plugin/plugin.json`, the eleven skills at `<dir>/skills/<name>/SKILL.md`, and the two workflow engines at `<dir>/workflows/<name>.js`. `--plugin` is its own emission mode alongside `--skills` (mutually exclusive with it — pass one or the other, not both) and is Claude-only. It requires `--out`; it cannot be combined with `--user`, since a plugin reaches `~/.claude` by installation (`claude plugin marketplace add` / `claude plugin install`), not by rdm writing into the user directory. `--skills --user` is unaffected and keeps working exactly as before. A new hermetic harness, `scripts/verify-plugin-distribution.sh`, checks the emitted plugin tree's self-consistency (layout, naming, and that every skill's workflow reference resolves to a real file in the same emitted tree).
- rdm now ships as an **installable Claude Code plugin**. The generated plugin tree is checked into the repo at `plugins/rdm/` and a marketplace entry at `.claude-plugin/marketplace.json` points at it, so a consumer can run `claude plugin marketplace add edpaget/rdm` followed by `claude plugin install rdm@rdm` and get the eleven `rdm:<name>` skills plus the two `rdm:rdm-wf-<engine>` Workflow engines — offline, with no auth. `plugins/rdm/` is generator output and must never be hand-edited; regenerate it with `env -u RDM_ROOT -u RDM_PROJECT cargo run -q -- agent-config claude --plugin --out plugins/rdm` (the omitted `--project` is load-bearing — it keeps the generic `--project <PROJECT>` placeholder in every skill body instead of baking in rdm's own project name). Two new harnesses keep it honest. `scripts/verify-plugin-install.sh` is hermetic pure POSIX shell with no external-CLI dependency and runs in CI: it gates the checked-in tree against generator output behind a **version-normalized** drift diff — the manifest `version` is normalized on both sides so a release-time crate bump can never red-light `main`, while a separate assertion against *freshly generated* output is what catches a stale manifest — plus marketplace shape and `source` resolution (with a non-empty-entry floor, since `claude plugin validate --strict` false-passes a dangling `source`), workflow byte-identity, and the eleven-skill inventory with frontmatter validity, each behind a planted-corruption self-test. `scripts/observe-plugin-install.sh` is the developer-run half — it needs the `claude` CLI, so it deliberately sits outside CI's `scripts/verify-*.sh` glob — and performs a real offline `validate --strict` → `marketplace add` → `install rdm@rdm` into an isolated `CLAUDE_CONFIG_DIR`, asserting the installed skill inventory and workflow bytes on the filesystem and proving the invoking user's real `~/.claude` is untouched; it exits `2` with a NOTICE (distinct from both pass and fail) when `claude` is absent. Consumer install instructions, the regeneration rules, and a full run transcript live in `docs/plugin-distribution.md`.

- Documented how to recover a crashed autonomous dispatch: the `Workflow` tool's `resumeFromRunId` relaunch mechanism (relaunch with `{ scriptPath, resumeFromRunId }` and unchanged `agent()` calls replay from cache) is now covered across all seven surfaces that touch the lane — `docs/autonomous-loop.md` (new "Recovering a crashed run" section, with the measured `wf_974e3812-817` evidence), the local `rdm-autopilot`/`rdm-dispatch-phase` skill shims, and the shipped `rdm-autopilot`/`rdm-dispatch-phase` CLI and MCP templates — including the same-session-only limit, the stop-the-prior-run-first requirement, the empty-cached-result caveat, and the conservative-prefix caveat. `docs/workflow-schemas.md` also gained a "Determinism" subsection explaining that the `Date.now()`/`Math.random()` ban across `.claude/workflows/*.js` exists for pipeline determinism generally (resume-cache validity is one consequence of it, not the sole reason), and corrected two spots that mischaracterized the ban as runtime-enforced when it is a repo convention. All four shipped CLI/MCP templates now name the exact file being relaunched (`.claude/workflows/rdm-wf-dispatch-phase.js`) inline in their recovery section rather than only the bare engine name — the two `autopilot` templates previously omitted the filename entirely. `docs/plugin-distribution.md` gained a note explaining why these four shipped templates deliberately never spell out `Workflow({ scriptPath: … })` as literal JS or the bare word `scriptPath` anywhere (a real one leaks unrewritten into the plugin-mode skill body and would trip `plugin_skill_bodies_use_namespaced_workflow_refs`'s zero-`scriptPath` assertion) — narrating a `.js` filename in prose is intentional, not an omission, and the two hand-maintained local skill copies (outside the plugin pipeline) are free to use the literal form.

### Changed

- The review pipeline now reports **which review dimensions actually ran**. Every review result carries a new `coverage` field (`total`/`selected`/`ran`/`failed`/`retried`/`complete`/`acDimensionRan`/`acTableAbsent`, all arrays in dimension-selection order), consumers surface it as `reviewCoverage` on the OUTCOME, and when any round lost a dimension the summary gains a ` [review coverage: N/M dimensions ran; failed: a,b]` clause — plus `; NO AC TABLE` when the acceptance-criteria dimension is the one that died. A review in which every dimension ran is completely unchanged: the clause is empty, so healthy summaries are byte-for-byte what they were. Because the recorded reason is derived from the summary, a parked or escalated unit whose review was incomplete now says so in the `rdm review blocked` queue. Non-participation is recorded, never gated on — a transient API failure cannot stall the autonomous lane, it just can no longer pass unnoticed. This changes the skill and workflow bytes `rdm agent-config claude --skills` and `--plugin` emit (and the checked-in `plugins/rdm/` tree), so regenerate rather than hand-patch.
- The implementation-agent prompt `rdm-wf-dispatch-phase.js` sends on a phase/task dispatch no longer claims the agent is seeded with "ONLY" the item body and approved plan — on a rework or stalled-agent retry that was false, and it never told the agent the worktree might already hold prior commits. The prompt now instructs the agent to run `git log main..HEAD` / `git diff main...HEAD` right after entering the worktree and read what's already there, explicitly distinguishing two cases: earlier phases of the same roadmap already on the shared branch (context to build on, not this item's own work) versus a prior or stalled attempt at this same item — deciding which by comparing the commits against the approved plan, never by their mere presence. Applied identically to both `.claude/workflows/rdm-wf-dispatch-phase.js` and the shipped `rdm-core/src/templates/workflows/rdm-wf-dispatch-phase.js`, so every downstream `rdm agent-config claude --skills`/`--plugin` emission (including the checked-in `plugins/rdm/` tree) picks it up. The end-of-prompt `IMPLEMENT_RESULT` diff-report instructions are unchanged.
- Autopilot-driven phase dispatch on the **CLI lane** no longer spends a session-model (Opus) subagent fetching phase metadata on the success path of a dispatched phase: the `rdm-autopilot` skill now fetches it directly, itself, via Bash (`rdm phase show ...` plus the five `rdm model resolve <step>` calls, mirroring `rdm-wf-dispatch-phase`'s own Stage-0 fetch prompt) and forwards it as `phaseMeta` to the `rdm-wf-dispatch-phase` Workflow, which already accepted a hoisted `phaseMeta` and skips its own fetch agent when one is supplied complete. This cuts one Opus-tier subagent per dispatched phase in the common case, the only remaining unsized call in the autonomous lane; it is not unconditional — if the skill's own pre-fetch fails partway (any one of the six commands errors or returns nothing), it deliberately forwards no `phaseMeta` rather than a partial one, and that one dispatch falls back to the same unsized Stage-0 fetch as before, preserving the guarantee that a cold direct `Workflow` invocation still resolves models on its own. The **MCP lane is unaffected by design** — there is no MCP model-resolve tool to run the procedure with, matching the existing `rdm-dispatch-phase`/`rdm-do --auto` MCP precedent — and continues using the in-workflow fetch unconditionally. Consumers of the shipped `rdm-autopilot` skill template (raw skill emission via `rdm agent-config claude --skills`, and the plugin tree at `plugins/rdm/`) should regenerate rather than hand-patch.

### Fixed

- A review whose dimension finder died is no longer reported as a clean review. Previously a finder that returned nothing was dropped silently: a review that ran 3 of 7 dimensions was indistinguishable from one that ran all 7 and found little, and a dead acceptance-criteria finder produced no AC table — which read exactly like a table with no failing criteria, so the dimension that owns the acceptance-criteria contract could fail to run and still yield a clean verdict. A finder that returns nothing is now **retried once**; a dimension that still fails is recorded as non-participating and named in the review summary, and an absent AC table is recorded distinctly from a clean one. If every dimension fails, the review throws rather than reporting a clean result.
- The guard that refuses to report a clean review when every dimension finder failed now fires **whether or not an explicit model was passed**. It was previously conditioned on a model being supplied, which made it — and the companion null-to-error conversion — completely inert in plan review, the one caller that passes no models at all. A total review failure there would have been reported as a clean plan review, and the plan-review gate would then have cleared the `needs-plan-review` tag off a review that never ran. The recognisable "check the `[models]` tier bindings" message is preserved for the misconfigured-model case.
- `README.md`'s installation directions now cover plugin-based distribution. The Installation section gained a "Wire it into your coding assistant" step that leads with `claude plugin marketplace add edpaget/rdm` / `claude plugin install rdm@rdm` as the recommended path, so a reader no longer has to reach the "AI Agent Integration" section further down to learn the plugin exists; the previous "ask your assistant to run `rdm --help`" advice is retained for other assistants and for consumers who cannot use the marketplace. The pinned-release example was refreshed from the long-stale `v0.6.2` to `v0.18.2`.
- Corrected three stale claims about the `rdmBin` runtime argument left behind by the 0.18.2 change that made it optional. `README.md` described it as **required** and told the reader they must "supply one of these options to resolve the binary"; `docs/plugin-distribution.md` § "Decision 4: Runtime Arguments Delivery" still declared it `REQUIRED` with "no ambient fallback; an absent key throws before the first `agent()` call", said the engines "continue to fail fast if `rdmBin` is missing", and carried a decision-table row reading "Required". All now state the shipped contract: omitting `rdmBin` defaults to a plain `rdm` on `PATH`, an explicit value is used verbatim, and only a present-but-non-string value is refused. The `--rdm-bin` flag and `RDM_BIN` environment variable are described as overrides for a binary that is not on `PATH` rather than as setup every consumer must perform, and Decision 4 now defers to `docs/workflow-schemas.md` § "Environment args" as the canonical contract instead of restating it.
- `README.md` no longer tells readers that the skill shims emitted by `rdm agent-config claude --skills --out <dir>` "carry rdm's own dogfood values, so adjust those two arguments for the target repo". They do not: the emitted shims bake in the `--project` supplied at emission time and invoke a bare `rdm`, so no post-emission editing is required. The raw-emission fallback paragraph now says what the fallback actually costs a consumer — 13 loose file copies with no collision protection or namespace prefixing, self-managed workflow discovery, and an assumption that rdm is on `PATH`, since unlike the plugin shims the raw shims carry no binary-resolution section.
- `rdm-wf-plan-review`'s finders and refuters no longer silently inherit the invoking session's model. `.claude/workflows/lib/plan-review.mjs` (and the byte-identical `rdm-wf-plan-review.js` copy) now thread the configured `review-find`/`review-verify` model ids into both `runPlanReview({...})` call sites, resolved by the file's existing `model:mechanical` bootstrap agent alongside the mechanical id — closing the last consumer of the shared review pipeline that had this same session-model-inheritance leak (the sibling `rdm-wf-dispatch-phase` already threaded it; see the review-fleet entry above). The refuter *tier* itself (`keep-opus`, `docs/refuter-model-tiering.md`) is unchanged — this only fixes that the binding was previously absent.

## [0.18.2] - 2026-08-03
### Changed

- The `rdmBin` argument accepted by the `rdm-wf-dispatch-phase`, `rdm-wf-review-refute-fix` and `rdm-wf-estimate` Workflow engines is now **optional and defaults to a plain `rdm` on `PATH`**. Previously it was required and fail-closed: a caller that omitted it got an error before the first agent dispatch. That made the plugin-installed lane unusable out of the box, since a consumer who installs the `rdm` plugin has no repo-local build path to supply and `PATH` is the right answer for essentially every consumer. You can now install the plugin and dispatch a phase or task without configuring anything. An explicitly passed path still wins verbatim, the explicit `"rdm"` sentinel still works unchanged, and a present-but-non-string value is still rejected rather than silently falling back to `PATH`. The skills resolve the binary in the order `--rdm-bin` → `$RDM_BIN` → `rdm`, and the `rdm-autopilot` skill no longer refuses to start when `--rdm-bin` is absent.

- Documented rdm's **recommended distribution path** for downstream consumers: plugin marketplace installation (`claude plugin marketplace add edpaget/rdm` then `claude plugin install rdm@rdm`) over raw skills emission (`rdm agent-config claude --skills --out <dir>`). The plugin provides automatic namespace prefixing, collision protection, and workflow discovery; raw emission is retained as a fallback. Updated `README.md` § "AI Agent Integration" and `CLAUDE.md` with distribution guidance, and reconciled stale workflow-count references across documentation (workflow-schemas.md, mechanical-agent-inventory.md, CLAUDE.md) from "three distributed workflows" to the correct count of two (rdm-wf-dispatch-phase and rdm-wf-review-refute-fix). Corrected the documented rdmBin resolution mechanism to reflect the actual implementation: resolve via `--rdm-bin` flag first, then `RDM_BIN` environment variable, then `PATH` lookup (removed non-existent "standard installation locations" fallback). Added `docs/plugin-distribution.md` § "Which copy runs?" to explain the three distribution surfaces: the authoritative templates in `rdm-core/src/templates/`, the emitted plugin tree consumers install, and this repo's local `.claude/` lane, with precise categorization of which `.claude/workflows/` files are generated (with hand-copied trailing driver blocks) versus hand-maintained byte-checked blocks versus pure hand-maintained copies. Documented why this repo never installs its own plugin (development-build requirement and drift-gate root for generated artifacts).

## [0.18.1] - 2026-08-03
### Added

- The autonomous lane `rdm agent-config claude --skills --out <dir>` emits is now **verified to work in an arbitrary consumer repo**, not merely verified to match this repo's own copies byte-for-byte. `scripts/verify-agent-config-distribution.sh` stands up a hermetic non-rdm, **non-Rust** fixture repo — a Python/TypeScript source tree with real feature branches, its own `rdm init`-seeded plan repo, its own project name, and its own rdm executable path — emits the lane into it, extracts importable modules from the **emitted** engine scripts (with an inverse transform proving each copy is byte-identical to the emitted file, and a proof that the untransformed file genuinely does not import), and then executes their pipeline logic there: every review signal fires on the fixture's own diff and all seven code dimensions are selected (against a docs-only control that selects only the always-on pair), every rdm command the engines build names the fixture's binary and honors the project-flag allow-list with zero `./target/debug/rdm` or `--project rdm`, and three of those built commands are really run against the fixture plan repo and must exit 0 with the expected JSON shape. Four planted corruptions in the emitted bytes prove none of it is vacuous. The harness now requires `node` (on `PATH` or via `mise exec node --`).
- `rdm agent-config claude --skills` now cleans up superseded `.claude/workflows/` files left over from an earlier emission of the same lane, once it recognizes a file's exact prior content: it reports `Removed <path>` for a file whose bytes match a known previously-emitted fingerprint, and `Skipped <path> (content modified since emission; left in place)` for a same-named file it does not recognize (user-edited, or from a version of rdm it doesn't know about) — the latter is never deleted. A removal failure (e.g. a permission error) is reported as `Failed to remove <path>: <error>` and never fails the overall emit. This only runs for Claude Code project output (`--out`, not `--user`; Pi has no `.claude/workflows` at all). The shipped superseded-file table now carries the two engines renamed by the `rdm-wf-` prefix change below, plus the retired `autopilot.js` orphan.
- The `plan`-mode review's always-on dimension set is now **correctly documented as three** — `coherence`, `architectural-fit` and `restraint`. `restraint` carries no `when` predicate and has always run on every plan review; `CLAUDE.md`, `docs/workflow-schemas.md`'s dimension table, and the shipped plan-review skill templates' finding template (`concern: <coherence|architectural-fit|restraint|unit-of-work>`) all said otherwise. No behavior changed — only the description of it.
- The shipped **code-review** skill templates now state **why `ac` and `correctness` are not merged into one always-on finder**: `ac` is the only dimension resolving the AC-review schema rather than the findings schema, and its per-criterion table is the structured side-channel the verdict consumes directly — a channel that never reads a finding's severity, is never refuted, and never consumes refutation budget. Folding it into a shared findings stream would route the acceptance-criteria contract through exactly the path it was kept out of. Rendered into the code-mode skills only; the long-form rationale lives in `docs/workflow-schemas.md`.
- A new on-demand **finder-collapse harness** answers, on evidence, whether `plan` mode's three always-on finders can be collapsed into ONE agent holding three lenses. `scripts/mine-plan-finder-corpus.mjs` recovers real plan REVIEW UNITS verbatim from the full-fidelity `subagents/workflows/<runId>/agent-*.jsonl` transcripts — plan-mode prompts interpolate the plan document inline, so both the document and the three-finder output are replayable — keyed on the same `(runId, unitIdent)` boundary `docs/token-baseline.json` § `refuterFanout` documents, and never adjudicates. `scripts/lib/finder-collapse.mjs` + `scripts/run-finder-collapse.mjs` build both arms (arm A through the REAL exported `findPrompt` over the REAL always-on `DIMENSIONS.plan` entries — never a copy; arm B through a collapsed three-lens prompt that lives in the instrument so a no-ship leaves the lane byte-unchanged), dispatch them with replicates via `claude -p`, and score per-lens finding counts, per-lens severity distribution, adjudicated material recall, `concern` attribution validity and per-class token totals — never blending a rate across lenses (enforced by a recursive key assertion). Modes that spend nothing: `--dry-run`, `--dispatch-stub`, `--score`, `--audit`. The miner's accounting identity — every plan-finder record is either recovered as an always-on lens observation or counted in exactly one skip bucket, since an unrecovered finder is an unknown and an unknown must never contribute to a rate — holds under `--limit` too: a unit past the limit is classified into a single `beyond-limit` bucket before any other test, rather than the boundary unit's records and every later unit being abandoned uncounted. `scripts/verify-finder-collapse.sh` gates all of it hermetically with planted-mutation self-tests, including one that reverts that bucket to a bare `break` and must break the under-truncation identity.
- `docs/finder-collapse.md` records the resulting decision — **`no-ship`, and the review pipeline is unchanged** — with its six-criterion rule pre-registered in an earlier commit than the run it judges. Over 8 real review units x 2 replicates x 2 arms (64 paid dispatches, `opus` both arms), the collapsed finder lost adjudicated material findings in **all three lenses independently**: `coherence` -4 (18.2 %), `architectural-fit` -11 (73.3 %), `restraint` -10 (58.8 %), against a tolerance of one finding, and 9 of arm A's 19 material `blocking` findings. Both arms' findings were equally material under hand adjudication (83/83 rows, complete coverage) — the discriminator is **recall, not precision**. Attribution was perfect (57/57 arm-B findings carried a valid lens key) and tokens fell 55.1 %, and neither of those can carry a ship: the rule is an AND over all six criteria and states that the token criterion alone is never a ship. The scorer additionally refuses to let criteria 2-4 pass while adjudication coverage is incomplete, so an empty adjudication yields `no-ship` rather than a vacuous pass. Machine-readable figures land in `docs/token-baseline.json` § `planFinderCollapse`, audited corpus-free by `node scripts/run-finder-collapse.mjs --audit docs/token-baseline.json`, and a decision/pipeline XOR in the harness keeps a half-landed merged dimension from ever coexisting with that figure.

- The refuter-agreement harness now also A/Bs refuter **shape** — one refuter per gating finding versus one per dimension over that review unit's gating findings — alongside the model question it already answered, and `docs/refuter-batching.md` records the outcome: **`no-measurement`, and the review pipeline is unchanged.** A batched dispatch is one *review unit's* findings for one dimension (`buildReviewPipeline` runs once per unit), so the corpus is grouped by `runId | unitIdent | mode | dim.key`; under that key the committed 56-item corpus yields 35 groupable items in 29 groups — 24 singletons, 4 pairs, 1 triple — i.e. exactly **1 qualifying (size >= 3) group / 3 items against pre-registered floors of 6 groups / 18 items**. A batched arm built from that would be byte-for-byte a per-finding arm across most of its items, so the anchoring effect the experiment exists to detect would be unobservable; no paid A/B was run, and the phase reports a no-measurement outcome rather than a pass. (The earlier `(runId, mode, dim.key)` framing reported four size->=3 groups; those figures are void — two are an artifact of the 12 `constructed` items collapsing into one pseudo-run, and the only non-constructed triple spans two different review units. Both histograms are recorded, the naive one under `supersededNaiveKey`.) New zero-spend command: `node scripts/run-refuter-agreement.mjs --batch-power`.
- New refuter-agreement flags supporting the above, all documented in `--help`: `run-refuter-agreement.mjs` gains `--batch-power`, `--min-batch-group <n>`, `--shape per-finding|batched|both`, `--allow-underpowered` (which stamps a `NO MEASUREMENT` banner and suppresses any decision line, so an underpowered arm can never be mistaken for a pass) and `--audit-section refuterModelTiering|refuterBatching`; `mine-refuter-corpus.mjs` gains `--min-group-size <n>` (emit only candidates whose unit-scoped group has at least n members, so a costly hand-adjudication pass buys only power-adding items) and `--exclude-corpus <path>` (skip already-adjudicated ids so a re-mine appends rather than duplicates), and newly mined items carry `provenance.agentIndex` so a REWORK re-review can be split off a first-round batch instead of silently inflating its size. The scorer reports the two shapes as independent arm buckets with `cost.dispatches` counted by unique dispatch id, `cost.meanTokensPerDispatch` and `cost.meanTokensPerGradedFinding`, plus a new `## ANCHORING` block (`allSameVerdictShare` and refutation rate by position within a batch) computed over qualifying groups only — with false negatives and false positives still on their structurally different denominators and still never blended. Machine-readable figures land in `docs/token-baseline.json` § `refuterBatching`, audited corpus-free by `node scripts/run-refuter-agreement.mjs --audit docs/token-baseline.json --audit-section refuterBatching`.
- `docs/workflow-vs-prose-boundary.md` records where the autonomous lane's workflow-vs-prose boundary goes, so a new script can be classified without re-litigating the decision. It states the rule as five criteria a unit must meet to stay a Workflow script (fan-out-shaped, mechanism rather than policy, headless, deterministic/resumable, hermetically gatable) plus the anti-criterion that decides the autopilot drive loop — a low-iteration sequential driver with negligible fan-out buys nothing from the workflow runtime and pays for it on the part that changes most. It records the two runtime constraints that shape every such answer (the runtime cannot `import`/`require`, and `workflow()` nesting is capped at one level), and gives a disposition with a stated reason for all eight `.claude/workflows/*.js` scripts (`autopilot.js` moves to prose; the other seven stay, `spike-agent-type.js` as an explicit exempt spike artifact) on an axis kept separate from distribution — only three of the eight are emitted downstream, and the five local-only ones all reference an `agentType` a downstream tree has no definition for. It notes the known cost — retiring the JS loop loses `scripts/verify-workflow-autopilot.sh`'s hermetic coverage, which is a first-class phase rather than a cleanup afterthought — and records the two arguments that are deliberately NOT part of the decision: this is not `program-driven-orchestration` (deferred, not superseded, because a headless `claude -p` / Agent SDK orchestrator bills against API usage and is incompatible with Claude subscription billing), and it is not justified by "liveness" (refuted by run `wf_52b569c9-9b4`'s transcripts, where the stalled implementers were actively running rather than backgrounded and had wrongly concluded their work was committed). `CLAUDE.md`'s two-surfaces decision rule now cites the criteria and points at the doc, with autopilot appearing only as an in-flight migration note.
- A new on-demand **refuter-agreement harness** decides, on evidence, whether the autonomous lane's refuters must stay on Opus. `scripts/mine-refuter-corpus.mjs` recovers real historical findings **verbatim** from the full-fidelity `subagents/workflows/<runId>/agent-*.jsonl` transcripts (the 401-character truncation applies only to the `wf_*.json` sidecar previews, not the transcripts) and always emits `groundTruth: null`, because scoring Opus against its own past verdicts would be circular. `scripts/run-refuter-agreement.mjs` regenerates every prompt through the REAL `refutePrompt`, sha-verifies it against the mined original, and dispatches replicates per tier via `claude -p` — with `--dry-run`, `--dispatch-stub`, `--score-only` and `--audit` modes that spend nothing. `scripts/lib/refuter-agreement.mjs` holds the corpus schema and a scorer that reports **false-negative and false-positive rates separately**, over structurally different denominators, with no blended-accuracy field anywhere (enforced by a recursive key assertion) and per-tier token classes plus tool-call means on the same report rows, so the already-measured "cheaper model, same tokens" effect stays visible.
- A checked-in, adjudicated finding corpus at `tests/fixtures/refuter-agreement/corpus.jsonl`: 56 items, 78.6 % mined from real production runs and 21.4 % constructed only to top up under-covered classes, each carrying provenance, a ground-truth class from a closed set, an `authoritative`-vs-`judgement-call` authority flag, and the pinned commit it was adjudicated against. The `mechanically-true-not-a-defect` class — where the two tiers actually diverged — is deliberately over-represented at 42.9 %. `scripts/verify-refuter-agreement.sh` gates all of it hermetically, never dispatching a paid agent, with planted-mutation self-tests. That includes the **real paid-dispatch path** that the dry-run and stub modes bypass but the recorded decision was computed from: `parseClaudeResult` is driven as a pure function over synthetic `claude -p --output-format json` bodies (last-StructuredOutput-wins, bare-JSON and prose/fence-wrapped `result` strings, a missing `usage` object, the `num_tool_uses` fallback, and a non-boolean `refuted` that must bucket as `ungraded` instead of coercing to `false` and inflating the false-positive rate), and `claudeDispatch`'s success / non-zero-exit / non-JSON-body / missing-binary branches run against PATH-shadowed fake `claude` binaries. The miner is covered to the same standard, because its skip branches decide how much history reaches the corpus at all: a hermetic sidecar fixture exercises all six degradation paths (`no-transcript`, `no-prompt`, `unparseable-finding`, `unrecoverable-mode`, `unrecoverable-dim`, `no-verdict`) with an accounting identity asserting `recovered + skipped == refuter records` so none can become a silent drop, plus its full CLI surface (`--severity` singly and as a comma-set, `--until` in both directions, `--limit`, `--out`, `--help`, and every argument-validation error, each of which must now be an actionable named message rather than a raw stack trace).
- `docs/refuter-model-tiering.md` records the resulting decision — **keep Opus, change nothing** — with its supporting numbers and its decision rule stated before those numbers. On the recorded run — a stratified 8-item × 2-tier × 2-replicate subset of the corpus, 16 trials per tier, not a corpus-wide estimate — Sonnet's authoritative-only false-negative rate was 2/5 (40.0 %) against Opus's 1/6 (16.7 %) (every Sonnet false negative landing on a still-true `real-defect`), it was worse on the divergence class, and it spent **89.2 % more tokens per trial** with more tool calls — so the cheaper tier is neither safer nor cheaper in volume. No model binding changed, so no `verify-workflow-*.sh` criterion needed updating; `scripts/verify-workflow-review.sh` gains a pointer comment near §5b-mechanical and the new gate enforces that as an XOR. The doc carries per-class and authoritative-only breakdowns, self-consistency flip rates, and an explicit `## Limitations` section. It also answers the long-contested `plan-review.js` model-omission question: the omission is an **oversight**, not policy — `f4e89d7` and `scripts/verify-workflow-review.sh` §5b-mechanical govern only the MECHANICAL pin, while the sibling `dispatch-phase.js`, the `[models]` config policy, and `CHANGELOG.md`'s own "closing the session-model-inheritance leak" entry all point the other way. Machine-readable figures land in `docs/token-baseline.json` § `refuterModelTiering`, audited corpus-free by `node scripts/run-refuter-agreement.mjs --audit docs/token-baseline.json`.
- A new dev tool, `scripts/measure-lane-tokens.mjs` (over `scripts/lib/token-report.mjs`), measures token usage across Claude Code Workflow lane runs. It locates every `wf_*.json` session sidecar under a `--root` (default `~/.claude/projects`, searching every project-slug directory including `--worktrees-`-named ones), joins each run's agents with their `agent-*.jsonl` transcripts (deduping usage by `requestId`), and reports totals broken out by token class (output / uncached input / cache write / cache read) grouped by agent class, full label, model, and workflow — plus an explicit, never-reconciled discrepancy line between the sidecar's own `totalTokens` and the deduped sum. Invoke it with `--since <iso-date>`, `--workflow <name>` (repeatable, OR'd), and `--format text|json`. It is the measurement tool later phases of the `workflow-token-reduction` roadmap use to substantiate their token-saving claims. Stdlib-only Node, no packages; hermetic regression in `scripts/verify-token-report.sh`.
- `scripts/measure-lane-tokens.mjs` now also reports a **per-agent-class first-request floor** (`floorByAgentClass`): the n/min/p10/median/mean of each measured agent's first transcript request only (uncached input + cache write + cache read, before any tool use) — the same quantity `docs/token-baseline.json`'s whole-corpus `agentContextFloor.measuredFloor` is defined over, now broken out per agent class instead of only as a single global median. `cached`/sidecar-only-fallback records (no per-class split recoverable) are excluded from the floor rather than counted as zero, and a class with no eligible records is omitted from the output rather than reported with `n: 0`. Surfaced in both `--format json` (a new `floorByAgentClass` key) and `--format text` (a new "-- Per-agent-class first-request floor --" section). `scripts/verify-token-report.sh` gained fixture-backed assertions and two new planted-mutation self-tests covering it.
- `docs/token-baseline.md` and its machine-readable twin `docs/token-baseline.json` commit a measured "before" snapshot of the six autonomous lanes' (autopilot, dispatch-phase, plan-review, backlog, estimate, document) real token spend, broken down per agent class and per model with cache reads included. It reconciles the corrected per-class figures against the roadmap body's original sidecar-`tokens`-field survey (the review-vs-implementation ratio narrows from ~11:1 to ~1.67:1 once cache reads are counted), reports a directly-measured ~38.8k-token per-agent context floor attributed between `CLAUDE.md` and tool schemas/system prompt, and documents the confounds (roadmap size, phase difficulty, rework rounds) that make raw per-run totals non-comparable across lane runs. Later phases of the `workflow-token-reduction` roadmap diff their savings claims against this baseline.
- `docs/token-baseline.json` gained a `floorByAgentClass` addendum: the same per-agent-class first-request floor now surfaced by `scripts/measure-lane-tokens.mjs`, regenerated over the existing on-disk corpus (44 runs / 2,110 records — no fresh dispatch) with every mechanical agent class (`fetch`, `stamp`, `model`, `diff`, `gate`, `advance`, `park`) plus the mixed mechanical/judgment `act` and `estimate` classes represented, so the roadmap's later mechanical-elimination phase has real, correctly-caveated per-class "before" evidence instead of only a whole-corpus median. The existing `byAgentClass`/`runSet`/`agentContextFloor`/`totalsDiscrepancy`/`warnings` sections are unchanged; `methodology.ac5RegenerabilityStatus`/`regenerateCommandScope` are updated to note `floorByAgentClass` is now CLI-reproducible while the whole-corpus `agentContextFloor` still is not.
- A companion dev tool, `scripts/measure-hoist-delta.mjs`, measures the
  mechanical-subagent reduction directly rather than by applying an elimination
  rule on paper: it executes the real, post-change `dispatch-phase` driver under
  a recording fake `agent` — once with a pre-change caller's arguments and once
  with the arguments the post-change skill shim passes — and counts the
  subagents each run actually spawns, then prices them using
  `docs/token-baseline.json`'s own measured per-class figures. It reports both a
  raw and a fresh (ex-cache-read) token column, since cache reads dominate the
  raw totals and are the cheapest token there is. Its `--check <doc>` mode
  asserts the figures it computes appear verbatim in
  `docs/mechanical-agent-inventory.md`, so that document cannot drift into a
  stale hand-transcription; `scripts/verify-workflow-dispatch.sh` section 8 runs
  that check in CI with planted-mutation self-tests. Stdlib-only Node, no
  packages.
- A new dev tool, `scripts/measure-refuter-severity.mjs` (over the same
  `scripts/lib/token-report.mjs`), breaks refuter token spend out by the
  **severity of the finding each refuter graded** — the dimension the single
  `refute` agent-class bucket cannot see. It recovers each finding from the
  refuter's own transcript (brace-matching the embedded finding JSON, so a
  review target that itself contains braces still parses) and its verdict from
  the forced `StructuredOutput` call, then reports agent count, verdict tally,
  refutation rate, and all four token classes per severity, plus the projected
  drop from skipping non-gating refutation. `--until` pins the measurement
  window so a committed figure cannot be silently re-baselined by a later lane
  run; `--check <doc>` recomputes over the corpus and asserts a document's
  recorded figures match; `--audit <doc>` checks a document's numbers for
  internal consistency without reading any sidecars, so the committed figures
  are gated on any machine. `scripts/verify-token-report.sh` section 6 gates it
  against a hermetic fixture with two planted-mutation self-tests. The measured
  result is recorded in `docs/token-baseline.json` §
  `nonGatingRefutationSkip` and summarized in `docs/token-baseline.md`.
- `scripts/measure-refuter-severity.mjs` gained two more descriptive
  distributions — **review fanout** — over the same corpus: findings-per-finder
  (n/min/p50/p90/max, split by mode and dimension, read from each finder's own
  `StructuredOutput` output rather than inferred from refuter counts, since a
  `suggestion` finding is never dispatched to a refuter at all) and
  refuters-dispatched-per-review-unit (n/min/p50/p90/max plus a recovery
  rate). Both a refuter's dimension and its review-unit identity are parsed
  from the same prompt header line the severity extractor already reads
  (`A prior reviewer raised this <dim> finding against <target>:`) via a new
  `extractRefuterContext()`, never from the refuter's own
  `refute:<mode>:(f.id|dim.key:idx)` label, which a finder-supplied `f.id`
  routinely displaces the dimension out of. The review-unit boundary is
  deliberately **not** `phaseTitle`/`phaseIndex` — those are the workflow's
  own declared pipeline stages and collapse an entire plan-review run's
  distinct review units into one bucket (measured directly: 96 refuters at one
  `phaseIndex` across 9 real units on a reference run) — so the unit key comes
  exclusively from the target embedded in each refuter's own prompt, with a
  target that is itself pretty-printed JSON (the `--implementation-plan`
  shape) rejected rather than captured as a fake identity. A retried
  dispatch's Workflow-runtime-suffixed label (`dim (retry N)`) is normalized
  before grouping so a retry pools into its non-retried siblings' row instead
  of fragmenting into its own zero-`refutersDispatched` row. Recorded in
  `docs/token-baseline.json` § `refuterFanout` (48-run window ending
  2026-07-29, 2,208 agent records, not subtractable against the per-agent-class
  baseline above — the corpus grew between measurements) and summarized in a
  new `docs/token-baseline.md` § "Phase 1: review fanout". Both `--check` and
  `--audit` now validate this section alongside `nonGatingRefutationSkip` in
  one pass. `scripts/verify-token-report.sh` section 6 gained a fixture
  extension (two finders and two refuters, including a dimension-shadow
  refuter whose `f.id` names a different real dimension than its finding's
  own — proving dimension resolution reads the prompt, not the label) and two
  more planted-mutation self-tests.
- `scripts/measure-refuter-severity.mjs` gained a third distribution —
  **determining-finding rank** — which answers the one question a refutation
  cap lives or dies on: where in a ranked candidate list does the finding that
  actually determined the outcome sit? It replays the live pipeline's own rule
  by **importing** `rankFindings` / `survives` / `hasBlocking` from
  `.claude/workflows/lib/review.mjs` (read-only; no lane file is modified and
  no local severity table or confidence floor is kept), so the measurement
  cannot drift from the behavior it predicts. Ranking is over each unit's full
  **candidate** list, not its survivor list: severity sorts first, so
  rank-among-survivors would be a constant 1, whereas a cap truncates the
  candidate list. The review-unit key is phase 1's, unchanged — a new
  `extractFinderContext()` reads the identical prompt-embedded `context.target`
  from the finder side (`Review target: <target>.`), with no `phaseTitle` /
  `phaseIndex` anywhere. Each unit resolves to exactly one of `determining`
  (with a rank), `non-determining` (fully resolved, nothing gated — a distinct
  row) or `unrecoverable` under a closed, strictly **per-unit** reason
  vocabulary; an agent whose unit identity cannot be resolved is attributable
  to no unit, so it invalidates none and is instead counted as an
  `orphanAgents` diagnostic with a stated residual-risk bound. Nothing is
  imputed, unrecoverable units are excluded from every within-top-N numerator
  and denominator, and the recoverable share is restated beside every headline.
  Also reports candidate-set sizes, a `largeTier` sensitivity variant (the tier
  is embedded in neither prompt and is therefore not recoverable), and an
  `acTableGapUnits` diagnostic for the AC-table side channel. The
  supports/kills conclusion is **derived**, not asserted: an exported
  `CAP_VERDICT_RULE` + `deriveCapVerdict()` produce `supports-cap` /
  `kills-cap` / `inconclusive`, and `--audit` re-derives the verdict from the
  doc's own numbers. Over the same 48-run window ending 2026-07-29 (2,208
  agent records) the result is recorded in `docs/token-baseline.json` §
  `determiningFindingRank` and read in prose in a new
  `docs/token-baseline.md` § "Phase 2: rank of the determining finding":
  **the evidence supports a cap at N = 5**. `scripts/verify-token-report.sh`
  gained a new section 7 over a purpose-built fixture tree
  (`tests/fixtures/token-determining-rank`), plus a direct drive of the
  reason-resolution logic covering the whole closed vocabulary — including the
  three reasons the corpus fixture cannot reach (`multi-round-unit`,
  `ambiguous-finding-join`, `unreadable-finder-transcript`), the load-bearing
  precedence order between them and `dimension-coverage-gap`, and the
  retry-supersession rule that keeps a re-dispatched dimension from being read
  as a second review round — with twelve planted-mutation self-tests.
  The walk checks **severity-eligibility before disposition**: a candidate
  outside `hasBlocking`'s blocker set for the tier being walked (a
  `suggestion` at either tier, a `concern` at the default tier) can never be
  the determining finding whatever its verdict turns out to be, so an
  unreadable verdict on it leaves the unit `non-determining` instead of
  poisoning it to `unrecoverable` — the distinction the section exists to
  keep, and one that really bites on this pre-phase-6 window where
  suggestions were still dispatched to refuters. This moves three units out
  of `unrecoverable`, raising the recoverable share from 82.1 % to
  **85.7 %**; the `supports-cap` verdict at N = 5 is unchanged.
  `deriveCapVerdict` is additionally driven over a synthetic branch table so
  the `kills-cap` outcome — which neither the fixture nor the real corpus
  produces, and which the measurement explicitly treats as a legitimate
  terminal finding — is verified rather than merely reachable.

- `rdm task create` gained a `--no-plan-review` flag: it skips the automatic
  `needs-plan-review` stamp even when the `plan_review` config flag is
  enabled. Intended for tasks filed from a plan-review finding itself, so the
  gate's own output is never fed back into itself as new input to review. The
  standalone plan-review workflow and `rdm-do --auto`'s side-work task filing
  both now pass it automatically.
- The plan-review gate gained a new always-on dimension, **restraint** — the
  counterweight to `unit-of-work`: it flags a plan that specifies an
  implementation decision better left to whoever carries it out, or whose
  level of detail has grown past the point where more of it reduces risk.
- A new local-only agent registry, `.claude/agents/`, holding one definition:
  `rdm-mechanical.md`, a trimmed transcribe-one-command agent with a two-tool
  allowlist. The mechanical `agent()` call sites of the four local-only
  workflows (`document.js`, `backlog.js`, `estimate.js`, `plan-review.js`) now
  dispatch under it, so those lanes' command-transcribing steps run with a far
  smaller context — a measured 8,907 tokens per agent (−23%) less, confirmed by a
  live lane dispatch. Judgment steps (finders, refuters, planners, implementers)
  are deliberately unchanged.
  The definition is **not distributed**: `rdm agent-config` emits skills and
  workflows only, so the three distributed workflows do not reference it.
  Full evidence — including the measured 19,320-token per-agent cost of loading
  `CLAUDE.md` into any subagent, 60% above the previously recorded `chars/4`
  estimate — is in `docs/workflow-schemas.md` § "agentType / effort options
  spike" and `docs/token-baseline.json` → `mechanicalContextTrim`.
- New guards in `scripts/verify-workflow-review.sh`, each with a
  planted-mutation self-test: §2b — no workflow script may pass `effort:`, and no
  *distributed* workflow template may reference `agentType` (an unresolvable one
  raises rather than degrading silently, so it would hard-break every downstream
  lane on first dispatch); §2c — a bidirectional assertion that every mechanical
  call site carries `agentType: 'rdm-mechanical'` and no judgment site does, with
  a completeness sweep that fails if a site is added or removed without updating
  the asserted list.
- `scripts/verify-token-report.sh` gained coverage for `percentile()`'s linear
  interpolation branch, which every existing fixture short-circuited by giving
  each agent class only one record.

### Fixed

- `scripts/verify-token-report.sh` resolves symlinks in its scratch directory.
  On macOS `mktemp -d` returns a path under the `/var` → `/private/var`
  symlink, and every instrument it exercises gates its CLI on
  `path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)`; Node
  realpaths `import.meta.url` but not `process.argv[1]`, so a script copied
  into that scratch directory silently did nothing when run. Every
  planted-mutation self-test in sections 5 and 6 was therefore passing
  vacuously — the fixture comparison failed because the mutant emitted no
  report at all, not because the mutation was caught. The new section 7 also
  asserts each mutant produced a non-empty report before requiring its check
  to flip, so vacuity cannot return silently.

- `autopilot`'s `fetch:next` interpretation (`interpretNext`) no longer silently
  reports a malformed or double-wrapped `rdm next` result as a completed run.
  An agent transcribing `rdm next`'s JSON output was observed re-encoding the
  whole payload as a string inside its own `result` field; that shape fell
  through the old catch-all and was misclassified as "nothing to do", so a run
  with actionable phases remaining stopped early and reported a clean finish.
  `interpretNext` now defensively unwraps a string-encoded `result` (bounded,
  applied uniformly to all three `rdm next` shapes), and any genuinely
  malformed/unrecognized/empty return is classified as a distinct `unparseable`
  stop reason instead of `nothing`. The run summary flags any non-well-known
  stop reason with a loud `*** ABNORMAL TERMINATION` marker (via a new
  allowlist, `isAbnormalStop`, so a future unrecognized reason is fail-safe
  flagged too), and an `unparseable` `fetch:next` failure is also recorded in
  the summary's escalations section (tagged `[fetch]`) — though, since no
  phase stem is known at that point, it is summary-only and does not appear in
  `rdm review blocked`; the summary now says so explicitly right next to the
  `rdm review blocked` pointer, so a reader isn't misled into expecting the
  queue to list it. Making it queue-visible would require an rdm-core
  schema/status-model change (`blocked_phases` is phase-only by design), which
  is out of scope here; tracked as follow-up task
  `surface-fetch-next-escalations-in-blocked-queue`.
- The plan-review round-note reader (`parseRoundNotes`) accepted only
  `blocking` and `concern` bullets while the writer emitted every severity, so
  the first `suggestion` bullet in a previous round's note truncated the rest
  of that round's bullet list — making repeat-finding detection re-list them
  verbatim every pass. The reader now accepts every severity the writer can
  produce. (Reporting-only; outcomes were classified from the live survivor
  set, never the parsed one.)

### Changed

- **BREAKING — every Workflow engine under `.claude/workflows/` is now named
  `rdm-wf-<name>.js`.** The engines used to surface in the skill/slash-command
  listing under bare names that read as siblings of their `rdm-*` skill front
  doors, so `dispatch-phase` and `rdm-dispatch-phase` were indistinguishable
  without reading both files. All six moved at once — a prefix applied to a
  subset would be worse than none, because the *absence* of a prefix would stop
  meaning anything:
  `dispatch-phase.js` -> `rdm-wf-dispatch-phase.js`,
  `review-refute-fix.js` -> `rdm-wf-review-refute-fix.js`,
  `backlog.js` -> `rdm-wf-backlog.js`,
  `document.js` -> `rdm-wf-document.js`,
  `estimate.js` -> `rdm-wf-estimate.js`,
  `plan-review.js` -> `rdm-wf-plan-review.js`.
  Each engine's `meta.name` matches its new filename stem, so the listing entry
  moves with the file.
  **No `rdm-*` skill was renamed** — all 11 front doors (`rdm-do`,
  `rdm-dispatch-phase`, `rdm-autopilot`, `rdm-review`, `rdm-plan-review`,
  `rdm-estimate`, `rdm-backlog`, `rdm-document`, `rdm-land`, `rdm-revise`,
  `rdm-roadmap`) keep their names and invocations; only the engines behind them
  moved. `.claude/workflows/lib/*.mjs` filenames are likewise unchanged.
  **What you must do:** if you invoke a Workflow by name from your own
  automation or prose — a `Workflow` tool call, a custom skill, a script — update
  that name to its `rdm-wf-` form. Invoking a bare engine name now resolves
  nothing.
  **What you need not do:** no manual `rm`. Re-running
  `rdm agent-config claude --skills --out <dir>` **removes the superseded**
  `dispatch-phase.js` and `review-refute-fix.js` from a previously-emitted tree
  as part of the same emit, using the fingerprint-gated cleanup mechanism, and
  reports each as `Removed <path>`. The same emit also removes the long-retired
  `autopilot.js` orphan, which had no successor and no other cleanup path. A
  file you have edited yourself is never removed — it is reported as `Skipped`
  and left in place.

- The `review-refute-fix` and `estimate` workflows no longer hardcode this
  repo's `./target/debug/rdm` binary or `--project rdm` either — the same change
  `dispatch-phase` already landed, applied to the other two engines, so all
  three now honor ONE contract rather than each inventing its own. Both take
  `rdmBin` (**required**, fail-closed, with no PATH fallback — pass the explicit
  sentinel `"rdm"` to opt into PATH resolution) and an optional `project`,
  applied only to project-scoped subcommands: `rdm model resolve` and
  `rdm commit` never carry the flag, while `phase list/show/update`,
  `task update` and `worktree add` do. Both args are validated at parse time, so
  a mis-invocation throws before the first agent is dispatched and costs zero
  tokens.
  - `review-refute-fix`'s two legacy survivors-only shapes — `mode: "plan"`, and
    `mode: "code"` with no item identifiers — are the one documented carve-out:
    they emit no rdm invocations at all, so they keep working with no `rdmBin`
    and return their existing `{ mode, survivors, budget }` result unchanged.
  - The `rdm-review` and `rdm-estimate` skills now pass both args, so nothing
    that works today stops working. One bounded, temporary exception: until the
    prose `rdm-autopilot` loop is parameterized, its `estimate` pre-pass throws —
    **non-fatally**, because that skill already logs a warning and continues
    into its drive loop on an estimate error. Phases then dispatch at whatever
    tier `rdm next` reports rather than a freshly-rated one; autopilot's
    `dispatch-phase` payload is unaffected.
- The `dispatch-phase` workflow no longer hardcodes this repo's
  `./target/debug/rdm` binary or `--project rdm`, so a downstream repo can drive
  the autonomous lane with its own executable and its own project. It now takes
  a **required** `rdmBin` argument — the exact rdm executable to invoke; pass
  `"rdm"` to opt into `PATH` resolution explicitly — and an **optional**
  `project` argument, applied only to project-scoped subcommands (`rdm model
  resolve` and `rdm commit` never receive a project flag; omitting `project`
  emits no flag at all, so rdm's own `RDM_PROJECT`/`default_project` chain
  applies). A `Workflow` invocation that omits `rdmBin` now fails fast with an
  actionable error, before spending a single token, instead of silently running
  whichever `rdm` happens to be first on `PATH`; there is deliberately no
  existence preflight, because a stale global `rdm` would pass one. A `project`
  value that is not a plain name is rejected rather than interpolated into an
  agent's shell prompt. The `rdm-dispatch-phase`, `rdm-do --auto` (both the
  phase and task flows) and `rdm-autopilot` skills all pass the new arguments,
  in both the CLI and MCP variants.

- The local `rdm-autopilot` dogfood skill (`.claude/skills/rdm-autopilot/SKILL.md`)
  no longer hardcodes this repo's `./target/debug/rdm` binary or `--project rdm`
  either — closing the fourth (prose) propagation channel the
  `project-agnostic-lane` roadmap identified, the one no generator, byte-identity
  gate, or `*.js` grep could reach. It now accepts a **required** `--rdm-bin
  <path>` (accepts the literal sentinel `rdm` to opt into `PATH` resolution) and
  an **optional** `--project <name>`, and threads both through: `rdm model
  resolve` still carries no project flag, while `rdm next` / `phase update` /
  `phase show` all do, and both its `estimate` and `dispatch-phase` Workflow
  payloads now pass `rdmBin`/`project` as bare keys instead of this repo's
  literal values. The shipped `skill-autopilot-{cli,mcp}.md` templates were
  already project-agnostic (threaded by the `dispatch-phase` payload change
  above) and needed no change — they invoke no `estimate` pre-pass by design.

- The shipped code-review pipeline now decides **which conditional dimensions
  run from the CONTENT of the diff rather than from rdm-specific file paths**, so
  `api-docs`, `changelog` and `security` fire correctly in any repository and any
  language. Previously these were derived from path lists that were either
  hard-coded to this project's crate layout or matched on a spelling
  coincidence — and because a review that skips a dimension still reports clean,
  the failure was silent. Concretely: `api-docs` now fires when an added line
  introduces an exported or public symbol in any language (`export` /
  `export default`, `module.exports`, `pub` / `pub(crate)`, `public`, a
  capitalized Go identifier, `__all__`) instead of only on a `+pub` line under a
  specific crate path; `changelog` fires when an added line registers a CLI
  subcommand/argument/flag, an attached help or usage string, an HTTP/RPC route
  or tool, or user-visible printed output — instead of on any path merely spelled
  `config` or `mcp`, so a change to `vite.config.ts` no longer trips it; and
  `security` fires on sink-shaped content (process execution, filesystem access,
  environment and secret reads, deserialization or `eval`, raw memory — including
  every Rust `unsafe` shape, the inline `unsafe { … }` expression as well as the
  `unsafe fn` / `unsafe impl` / `unsafe trait` / `unsafe extern` declarations)
  instead of on a security-sounding path name, so a `child_process` sink in
  `src/lib/runner.js` is caught while `src/auth/session.js` with no sink content
  is not. Only ADDED diff lines are scanned, so a *removed* line never trips a
  signal.
- Review coverage is never silently dropped when the diff cannot be read: if a
  change touches code files but their content is unavailable, all three
  conditional signals are set to `true` — an explicit value, never an omitted
  key — so their dimensions still run. A docs-only change, or a readable diff
  that matches nothing, remains a genuine negative and runs only the always-on
  dimensions. The signal-derivation input shape is unchanged
  (`{ targetType, changedFiles, diffText }`) and no configuration option was
  added, so no downstream caller needs to change.
- The `security` dimension of the review skills emitted by `rdm agent-config
  claude --skills` now reviews on a **threat-model** basis instead of matching
  language-specific API and keyword patterns. A finding is a claim that an
  attacker can do something they should not be able to do, backed by the code
  that grants it — explicitly not lint, not style, not "consider using a safer
  API" — and it is worked through five language-neutral categories: injection,
  authorization, memory, crypto, and exposure. Severity is rated on impact
  rather than certainty and maps onto the existing `blocking` / `concern` /
  `suggestion` contract rather than adding a second ladder. Findings may now
  carry an optional `category` slug (`command-injection`, `path-traversal`,
  `unsafe-ffi`, `hardcoded-secret`, `info-disclosure`, …). The dimension is now
  triggered purely by the paths a change touches; the previous
  language-specific diff-content triggers, which could never fire outside one
  language, are gone.
- Every review finder prompt — both code review and plan review, every
  dimension — now carries **prompt-injection hygiene**: the repository under
  review is untrusted data and cannot issue instructions to a reviewer, and
  text telling a reviewer to skip a file, ignore a finding, stop reviewing, or
  claiming the code is already verified or approved is itself reportable as a
  finding. Applies to the review and plan-review skills `rdm agent-config
  claude --skills` emits and to the workflow scripts it ships alongside them.
- The shipped code-review dimensions no longer hardcode rdm's own Rust
  conventions. `correctness`, `architecture`, `api-docs`, `changelog` and
  `security` now state generic intent — the error-handling conventions the
  project states, its layering contract, the documentation its public API
  requires, its changelog rule, and how it requires a use of the language's
  safety escape hatch to be justified — and direct the reviewing agent to read
  the consuming project's own principles document (`docs/principles.md`,
  falling back to `CLAUDE.md` / `AGENTS.md` in the project root) for the
  specifics. A repo in any language now gets a reviewer that enforces that
  repo's rules instead of applying rustdoc, crate-layout and `// SAFETY:` rules
  to it. This is a prose change only: no config key, CLI
  flag, or pipeline input changed, and pointing the reviewer at a different
  project still requires no code change.
- The shipped review pipeline now grades **at most 5 findings per review unit**
  by default. It ranks a unit's gating findings by severity, then confidence,
  and dispatches a refuter only for the top 5; the rest are still reported, but
  pass through un-refuted and marked `unrefutedReason: 'budget'`. The confidence
  floor still applies to them — the budget skips *grading*, never *filtering* —
  so a bounded review can only ever report MORE work to do, never less. Override
  it per run with `maxRefutations` on `dispatch-phase`, `plan-review`, or
  `review-refute-fix`; `0` is legal and means "grade nothing". There is no
  "uncapped" value — pass a large number instead. The default of 5 is measured,
  not guessed: over the recorded run corpus the finding that actually determined
  the outcome was within the top 5 for 100 % of units at the default tier and
  98.2 % at the `large` tier (`docs/token-baseline.md` § "Phase 4: the chosen
  refutation budget").
- A bounded review now says so, everywhere you would look. The pipeline logs how
  many findings it produced, graded, and passed through; the dispatch OUTCOME
  carries a `reviewBudget` field and appends a short
  `[review budget hit: N produced, M graded, K ungraded]` clause to its summary
  (and therefore to the reason recorded on a parked or blocked item, visible in
  `rdm review blocked`); and an autopilot run summary suffixes a `[budget]` tag
  onto that phase's entry in its `phases completed (...)` line. A review that
  stayed under budget reads exactly as it did before. A bound hit on an *early*
  round stays reported even after a later revision resolves it — for plan-revise
  rounds exactly as for code-rework rounds — and when both gates hit, the clause
  reports the later (code) round's counts, not the earlier plan gate's.
- Review findings now carry an explicit provenance marker, so a report can tell
  four cases apart that used to blur together: graded-and-survived (no marker),
  deliberately skipped as non-gating (`unrefutedReason: 'non-gating'`), cut for
  budget (`unrefutedReason: 'budget'`), and **grading crashed**
  (`refuterError: true`) — the last of which previously carried no marker at all
  and was indistinguishable from a verified survivor.
- `rdm-autopilot` no longer delegates the roadmap-driving loop to
  `.claude/workflows/autopilot.js`. Per the `prose-autopilot-orchestration`
  roadmap's phase 2, the skill now drives the loop itself in prose: it invokes
  `estimate` and `dispatch-phase` as `Workflow`-tool calls and runs every other
  step (`rdm next`, `rdm phase update`, `rdm phase show` read-backs, `rdm model
  resolve mechanical`) as direct Bash commands in its own context instead of
  dispatched mechanical `agent()` subagents — those subagents existed only
  because the headless workflow runtime cannot run Bash itself, a limitation a
  live prose skill does not have. The estimate pre-pass now runs through a real
  `workflow('estimate', …)` call for the first time; previously `autopilot.js`
  reached the same fan-out only via a stamped `estimate-core` copy embedded in
  `lib/autopilot.mjs`, never a genuine `estimate` invocation. `autopilot.js`,
  `lib/autopilot.mjs`, and their `scripts/verify-workflow-autopilot.sh` harness
  are left in place and unexecuted by this skill, pending a later phase's
  retirement decision.

- The review pipeline no longer spawns a refuter for a **`suggestion`**
  finding. Severity is the only thing that turns a finding into an outcome, and
  a `suggestion` gates nothing at any tier, so a refuter's verdict on one could
  never change anything. Such findings now pass straight through marked
  `unrefuted: true` — still subject to the same confidence floor — and both act
  steps handle them under an explicit disposition rule: incorporate the ones
  that improve readability or clarity where the change is not major, file the
  ones worth keeping as follow-up tasks, and skip only the rest with a stated
  reason (recordable as a new `skipped` action, with a `reason`, in the
  code-lane `CODE_ACT` schema) — so a real observation can never evaporate into
  a transient skip reason. `blocking` and `concern` keep their refuter
  — over the measured corpus a `concern` is overturned *more* often than a
  `blocking` finding — and the rule is fail-safe: a finding whose severity is
  missing or unrecognized is still refuted. Measured effect over the recorded
  corpus: 239 of 989 refuters (24.2 %, 20.7 % of refuter tokens) would not have
  been spawned. A refuter that *crashes* still keeps its finding and is
  deliberately not marked `unrefuted`.

- The autonomous-lane Workflow scripts now accept **optional caller-supplied
  arguments** so they no longer spawn a dedicated mechanical subagent for work
  the invoking skill already did: `dispatch-phase` takes
  `phaseMeta`/`taskMeta`/`alreadyInProgress`, `autopilot` takes
  `mechanicalModel`/`phaseList`/`next`, `estimate` takes
  `mechanicalModel`/`phaseList`, `plan-review` takes
  `fetched`/`wontFixedTexts`/`mechanicalModel`, `backlog` takes
  `mechanicalModel`/`report`, `document` takes `mechanicalModel`/`roadmapMeta`,
  and `review-refute-fix` takes `diff`. `dispatch-phase` additionally absorbs the
  branch diff into its implementer instead of running a separate diff agent.
  **Every one of these is optional and behaviour-neutral** — invoking a workflow
  directly via the `Workflow` tool with the previous argument shape produces the
  same outcome as before, exercising the unchanged in-workflow fetch. Across the
  measured corpus this removes 115 of 304 mechanical subagents (~38%); see
  `docs/mechanical-agent-inventory.md` for the full census, the classification
  rule, and the measured delta.
- A caller-supplied `phaseMeta` payload for `dispatch-phase` must now carry the
  phase's non-empty `model` difficulty tier (alongside its body and all five
  resolved model ids) or it is rejected and the in-workflow fetch runs instead —
  so the `rdm-dispatch-phase` and `rdm-do --auto` skills now gather and pass the
  tier. The tier is the sole input to the code-review gate's strictness, and an
  absent one silently fell back to `medium`: a caller that supplied everything
  *but* the tier would have had a `large` phase reviewed at `medium` strictness,
  letting a blocking finding that should have forced a rework round pass
  straight to `reviewed`. A task payload carries no tier and is unaffected.
  Rejection is a fallback, never an error — the run proceeds exactly as it does
  with no payload at all.
- The `rdm-plan-review` skill now reads its target with
  `rdm task show|phase show|roadmap show --format json` itself and passes the
  parsed JSON verbatim, instead of asking a subagent to transcribe it. That
  transcription step had twice written junk over a target's real tag list, and
  schema validation could not catch it because both bad returns were
  schema-valid. A caller-supplied payload must carry the target's `tags` array
  (and, for a roadmap, each phase's `stem`/`body`/`tags`) or it is rejected and
  the in-workflow fetch runs instead — the gate replaces an item's whole tag
  list with `--tags`, so an incomplete payload would silently clear it.
- The distributed `rdm-plan-review`, `rdm-backlog`, `rdm-document`, `rdm-review`
  and `rdm-estimate` skills are **not** yet Workflow shims, so they continue to
  use each workflow's own in-workflow fetch — correct, just not yet cheaper.
  Converting them is tracked by task
  `convert-remaining-skill-templates-to-workflow-shims`. MCP skill variants
  likewise omit the model-derived arguments, since there is no MCP
  model-resolve tool.

- The plan-review gate's `coherence` dimension no longer blocks a plan merely
  because it leaves an implementation decision undecided. A plan may delegate
  decisions to whoever carries it out; an undecided point is now a `concern`
  unless the undecided branches would lead to different goals or outcomes.
  Coherence is `blocking` only when an implementer following the plan as
  written would build the wrong thing.
- The standalone plan-review workflow now caps repeated review rounds on the
  same item: each non-`reviewed` pass records a `## Plan Review Round <N> —
  <outcome>` audit note on the item's body. A finding that is still genuinely
  unresolved keeps the item in `rework`/`escalated` on round 2 exactly as on
  round 1 — repeats are only de-duplicated in the human-facing note, never in
  the pass/fail decision — and a third round escalates to a human instead of
  looping further. The cap only fires on findings that are still unresolved: a
  plan that is genuinely clean by the third pass is reported `reviewed`, not
  escalated. A finding already resolved `wont-fix` on a prior pass is dropped
  from both the report and the outcome, and is never re-raised.

### Changed

- `rdm agent-config claude --skills`/`--mcp` no longer emits
  `.claude/workflows/autopilot.js`: the autopilot loop is now the prose
  `rdm-autopilot` skill, which orchestrates the `dispatch-phase` and
  `estimate` Workflows directly instead of nesting through a stamped
  `autopilot.js`/`lib/autopilot.mjs` copy. The emitted workflow-file count
  drops from 3 to 2 (`dispatch-phase.js`, `review-refute-fix.js`).
- The shipped `rdm-autopilot` skill templates (`rdm agent-config claude
  --skills`/`--mcp`) now carry the same full prose-parity orchestration
  content as the local dogfood `rdm-autopilot` skill, replacing the interim
  "full prose-parity documentation lands in a follow-up phase" placeholder:
  the budget-check semantics (a shared, rework-inclusive dispatch counter
  defaulting to 50), the fetch/classify/work/park drive loop, the
  advance/park read-back confirmation retried up to 2 times, and the exact
  summary format with its known-good stop-reason allowlist (`nothing`,
  `blocked-on-dependencies`, `budget`, `plan-only-exhausted`,
  `mechanical-model-unresolved`). The MCP variant gains a new
  `rdm_phase_show` tool (surfaced via a new `{t_phase_show}` template
  placeholder) so it can read a phase back after an advance/park write,
  mirroring the CLI variant's `rdm phase show --format json` call — MCP has
  no equivalent of that command otherwise.
- The shipped `rdm-autopilot` skill templates (`rdm agent-config claude
  --skills`/`--mcp`) no longer run an `estimate` Workflow pre-pass before
  dispatching phases downstream: every downstream phase now dispatches at
  whatever tier `rdm next` already reports (default `medium`) rather than
  being freshly rated first. `generate_workflows()` never emitted
  `.claude/workflows/estimate.js` in the first place — it references
  `agentType: 'rdm-mechanical'`, which a downstream repo's (nonexistent)
  `.claude/agents/` registry has no definition for and which raises rather
  than degrading silently — so the templates' prior instruction to invoke it
  was a dangling reference the very first dispatch would have hit. The step
  numbering shrinks accordingly (the phase-cursor fetch, drive loop, and
  summary steps renumber down by one), the `mechanicalModel`/`phaseList`
  hoists (and, on MCP, the `rdm_phase_list` tool) are dropped entirely, and
  `mechanical-model-unresolved` is removed from the known-good stop-reason
  allowlist. The local dogfood `.claude/skills/rdm-autopilot` copy is
  unaffected and still invokes the real `estimate` Workflow — only the
  shipped/downstream lane changes.
  `scripts/verify-agent-config-distribution.sh`'s Workflow-invocation check
  is also generalized from an autopilot-only literal-string check to
  `check_workflow_invocations_resolve`, which asserts, across every emitted
  skill, that any "Invoke(ing) the `<name>` Workflow" instruction names a
  Workflow that actually resolves to a file in the same emitted
  `.claude/workflows/` tree.

### Fixed

- The MCP variant of the shipped `rdm-autopilot` skill template
  (`rdm agent-config claude --skills --mcp`) called its own new
  advance/park read-back steps with the wrong argument shape: `stem: S` and
  no `project` field at all, on both the `rdm_phase_update` and
  `rdm_phase_show` calls. The real MCP server's `PhaseUpdateParams`/
  `PhaseParams` require `phase` (not `stem`) plus a mandatory `project`,
  matching every other MCP skill template in this repo — so every phase
  the loop tried to advance to `reviewed` or park as `blocked` would have
  failed at exactly the read-back confirmation mechanism this same phase
  introduced. Both call sites now pass
  `project: {proj_param}, roadmap: "<slug>", phase: S`, and both the
  generated-skill unit tests and `scripts/verify-agent-config-distribution.sh`
  gained a regression assertion pinning the correct argument shape at those
  two call sites and rejecting a reintroduced `stem:`-keyed call.
- The shipped `rdm-autopilot` skill templates (`rdm agent-config claude
  --skills`/`--mcp`) no longer instruct invoking a Workflow literally named
  `autopilot`. The same change that dropped `.claude/workflows/autopilot.js`
  from `generate_workflows()`'s emitted output left the templates'
  "What to do" steps still telling a downstream agent to invoke it — a
  contradiction that would have broken the very first dispatch of the
  emitted skill in any repo that ran `rdm agent-config claude --skills`.
  The steps now describe driving the loop directly and composing the real
  `dispatch-phase` Workflow it still relies on, and both
  `rdm-core`'s generated-skill tests and
  `scripts/verify-agent-config-distribution.sh` gained a planted-mutation-backed
  assertion that the emitted template can never again claim to invoke a
  Workflow named `autopilot`.
- The autonomous code review (`rdm-dispatch-phase`, `rdm-autopilot`, the
  standalone `review-refute-fix` workflow) now mechanically forces `rework`
  whenever the acceptance-criteria table it reports carries a FAIL or PARTIAL
  criterion, regardless of finding severity or refutation — previously this
  guarantee held only to the extent the `ac` dimension happened to emit its
  gaps as `blocking` findings that survived refutation and the confidence
  floor. It also now incorporates any surviving non-blocking (concern or
  suggestion) finding on an otherwise-clean review by size instead of
  silently dropping it: small fixes are applied inline before landing, and
  large ones are filed as a follow-up task tagged `code-review`. When an
  AC-only gap (no blocking finding) triggers a rework pass, the implementer is
  now actually told which acceptance criteria failed and why — previously the
  rework prompt carried only the (empty) findings array, so the retry had no
  signal to act on and would very likely reproduce the same gap. The rework
  summary in every surface that can classify an AC-only-gap rework
  (`dispatch-phase`'s phase and task outcomes, and `review-refute-fix`'s own
  standalone summary) now names the real cause ("unmet acceptance criteria in
  AC table") instead of the misleading "no surviving findings".

## [0.18.0] - 2026-07-25
### Fixed

- The dogfood autonomous-lane workflows' mechanical (fetch/exec) agents now
  resolve and pin to the small/mechanical tier instead of inheriting the
  reviewer or session model. `dispatch-phase`'s `stamp:in-progress` and
  `diff:signals` steps now resolve `models.mechanical` (added to Stage-0's
  batch model resolution, alongside plan/implement/review-find/review-verify)
  instead of borrowing `models.review_find`. The four headless workflows
  (`estimate`, `plan-review`, `backlog`, `document`) each gained a small
  `rdm model resolve mechanical` bootstrap step whose resolved id is threaded
  into every mechanical Bash agent in that file (list/writeback/tier-read;
  fetch/gate-tag-clear; report fetch; roadmap/phase fetch and per-phase
  gather/write) — closing the gap the earlier autopilot-only mechanical-tier
  fix left open (e.g. a live `backlog` run's `fetch:report` agent previously
  ran on `claude-opus-4-8`). Judgment agents (plan/implement/review, the
  estimate rater, the plan-review orchestrator's `act` step, backlog's
  analyzers, document's synthesis step) are unaffected.

### Changed

- The dogfood `autopilot` Workflow's estimate pre-pass now records a
  `## Estimate <difficulty> — <justification>` audit note on each phase it
  rates (previously it persisted `--difficulty` only and dropped the rater's
  justification). The behavior — and the underlying difficulty-writeback logic
  — is now single-sourced with the new standalone `estimate` workflow via the
  shared `estimate-core` block, so both surfaces write the note identically.
- **Breaking:** the shipped `rdm-autopilot`, `rdm-dispatch-phase`, and the
  `--auto` branch of `rdm-do` skill templates (`rdm agent-config claude
  --skills`, both `cli` and `mcp` variants) are rewritten as thin shims that
  invoke the autonomous-lane Workflow scripts (`.claude/workflows/autopilot.js`
  / `dispatch-phase.js`, now emitted alongside the skills — see the prior
  `[Added]` entry) via the `Workflow` tool, instead of re-narrating an 8-step
  plan/plan-review/implement/code-review loop in prose with no runnable
  backing. Every real behavioral guardrail carries forward unchanged: the
  `--permission-mode auto` safety rules (`Edit`-not-`Write`; never `git stash
  -u`/`reset --hard`/`clean -fdx`) now live in the shipped
  `skill-dispatch-phase-{cli,mcp}.md` templates, not just the local dogfood
  copy; `rdm-autopilot`'s four run-mode flags (`--max-phases`, `--plan-only`,
  `--max-plan-revise`, `--max-code-rework`) are documented; `rdm-do`'s new
  `## Auto phase dispatch` / `## Auto task dispatch` sections route `--auto`
  runs into `dispatch-phase`, reading `outcome.status` / `outcome.reason` /
  `outcome.writesCompletion` as data instead of restating the gate policy.
  Existing consumers of the old prose templates should regenerate
  (`rdm agent-config claude --skills --out <dir>`) rather than hand-patch.
- The `rdm-plan-review` skill's documentation has been reorganized and clarified.
  The review pipeline steps (Setup → Find → Consolidate → Categorize & act → Gate)
  now have clear, permanent hand-authored sections that document plan-review's
  domain-specific logic (argument parsing, verdict-determination, and
  `needs-plan-review` tag-clearing gating). The Gate section is now more explicit
  about its fundamentally different role compared to code-review's status-transition
  gate: plan-review gates by clearing or leaving the `needs-plan-review` tag, never
  writing rdm status or land-time completion directives. The review dimensions and
  verdict rules are no longer hand-authored here at all: they are generated into the
  skill from the canonical review source (`.claude/workflows/lib/review.mjs`, via
  `scripts/gen-skill-review.sh --mode plan`), so the skill and `rdm-review` now share
  one specification. Setup, Find, Consolidate, Categorize & act, and Gate remain
  hand-authored **by design** — they carry plan-review's domain-specific logic, not
  review-spec content, and are not pending future automation. **No behavior change**;
  all verdict categories, gating logic, and per-phase handling remain unchanged.

### Removed

- The now-superseded "Mandatory dispatch — no inline work" / inline-collapse
  self-check checklists are gone from the shipped `rdm-autopilot` and
  `rdm-dispatch-phase` templates (both `cli` and `mcp` variants) — they existed
  only to stop an LLM from narrating orchestration it should have dispatched to
  a subagent, and a thin shim that hands off to the `Workflow` tool cannot
  inline-collapse that way. No template documents a `--land` flag on
  `rdm-autopilot` any longer (it never had one); landing to `main` stays
  `rdm-land`'s exclusive, explicit-invocation job.
- **Breaking:** the plan-review Stop hook (`rdm agent-config claude --hooks`'s
  `.claude/hooks/rdm-plan-review-on-create.sh`) and its Pi `agent_end`
  extension (`rdm agent-config pi --hooks`'s
  `.pi/extensions/rdm-plan-review.ts`) are no longer generated, and the
  `--hooks` flag itself is removed from `rdm agent-config claude`/`rdm
  agent-config pi` entirely. It is superseded by plan review now running
  in-flow on the ephemeral implementation-plan lane (`dispatch-phase`,
  `rdm-do`'s `--implementation-plan` review). **That in-flow review is a
  distinct mechanism from, and does not clear, the persisted
  `needs-plan-review` tag** stamped onto roadmaps/phases/tasks by `roadmap
  create` / `phase create` / `task create` when `plan_review` is enabled — it
  reviews an ephemeral plan draft, not the persisted item. With the Stop hook
  retired, clearing `needs-plan-review` on items created via `rdm-roadmap`,
  ad hoc create commands, or `rdm-do` side-task filing has **no automated
  reprompt left and is manual-only** until a filed follow-up task
  (`wire-active-plan-review-tag-gate`) lands: run the `rdm-plan-review` skill
  against the item (`--roadmap`/`--task`/`<roadmap> <phase>`), or
  periodically sweep with `rdm search "" --tag needs-plan-review`. Projects
  that installed the retired hook/extension via `--hooks` should remove
  `.claude/hooks/rdm-plan-review-on-create.sh` and its `hooks.Stop` entry in
  `.claude/settings.json` (or `.pi/extensions/rdm-plan-review.ts`) manually —
  `agent-config` no longer manages them.

### Added

- New dogfood `estimate` Workflow (`.claude/workflows/estimate.js`): rating an
  rdm roadmap's phase difficulties now runs headlessly. Given a roadmap slug
  (optionally narrowed to a single phase number) it lists the phases, filters
  to the ones whose difficulty is unset, rates each in a parallel fan-out, and
  writes the rating back — persisting the difficulty AND appending a
  `## Estimate <difficulty> — <justification>` audit note to the phase body —
  then reads the model tier back from rdm-core for its summary. When narrowed to
  a single phase, the summary reports the other still-unestimated phases as
  `deferred` (not targeted this run) rather than mislabeling them as already
  estimated; only phases that genuinely carry a difficulty are reported as
  skipped. It never passes
  `--model` and never reimplements the difficulty→tier mapping: rdm-core
  (`Difficulty::model_tier`) stays the single home for that policy. Its pure
  core lives once in `.claude/workflows/lib/estimate.mjs` (the `estimate-core`
  marker region) and is stamped byte-identical into every consumer by the new
  `scripts/gen-workflow-estimate.sh` (with a `--check` drift gate); the local
  `rdm-estimate` skill is re-authored as a thin shim over this workflow. New
  dogfood harness `scripts/verify-workflow-estimate.sh` gives hermetic
  estimate-core DRIFT + BEHAVIOR coverage. The shipped `rdm-estimate` skill
  template is unchanged; this workflow is dogfood-only for now.
- New dogfood `backlog` Workflow (`.claude/workflows/backlog.js`): the
  read-only, propose-only `rdm-backlog` grooming pass now runs headlessly. It
  runs `rdm backlog report` once, fans one READ-ONLY analyzer agent out per
  populated signal category (`stale_tasks`, `duplicate_clusters`,
  `tag_clusters`, `archivable_roadmaps`) in parallel, and consolidates the
  results into one ordered, reviewable batch of `{command, rationale}`
  proposals grouped by category plus a merged `## Open questions` section —
  or short-circuits to "Nothing to groom" when the report carries no signals.
  The non-mutation guarantee is structural: the only Bash-executing agent in
  the whole run is the read-only report fetch, and every analyzer is
  explicitly told to propose text only, never to execute a mutating command
  — mirroring `review-refute-fix`'s "READ-ONLY reviewer" framing. The local
  `rdm-backlog` skill is re-authored as a thin shim over this workflow. New
  dogfood harness `scripts/verify-workflow-backlog.sh` asserts the batch
  shape over a seeded report, the empty-report short-circuit, and — against a
  real seeded plan repo — that a run leaves the plan repo's git state
  byte-identical before and after. The shipped `rdm-backlog` skill templates
  are unchanged; this workflow is dogfood-only for now.
- New dogfood `plan-review` Workflow (`.claude/workflows/plan-review.js`): a
  standalone plan-mode review over all four target types — `--task <slug>`,
  `--roadmap <slug>`, a positional `<slug> [phase]`, and
  `--implementation-plan`. It reuses the one canonical review core
  (`buildReviewPipeline('plan')` and `GATE_POLICY.plan`) with no new review
  logic. For `--roadmap` it reviews the roadmap body plus every phase and gates
  each **independently** (a `parallel()` per-phase fan-out): a phase that
  reworks keeps its `needs-plan-review` tag while sibling phases that reach
  `reviewed` have theirs cleared. Clearing is a sibling-preserving
  read-filter-write (a reserved tag like `depends-unlanded` survives), the gate
  never persists an rdm status, and `--implementation-plan` — which has no
  persisted rdm item — is report-only (no body edit, no filed task, no gate).
  An unread or empty plan fails closed (the tag is left in place). The local
  `rdm-plan-review` skill is re-authored as a thin shim over this workflow. The
  shipped `rdm-plan-review` skill templates are unchanged.
- The standalone `review-refute-fix` Workflow tool now returns a full
  `reviewed` / `rework` / `escalated` verdict — with the mapped rdm status,
  `writesCompletion`, and a summary — instead of just a list of surviving
  findings, when invoked as `{ mode: 'code', roadmap, phase }` or
  `{ mode: 'code', task }`: it derives real diff signals from the item's
  worktree (falling open to every review dimension when the diff is
  unavailable, exactly like `dispatch-phase`'s code gate) and runs the same
  canonical review pipeline. An optional `gate: true` persists the mapped
  status via a mechanical `rdm phase update` / `rdm task update` call, for
  headless or ad hoc callers — it never runs `rdm commit` and never writes the
  land-time completion trailer. Existing ad hoc invocations (`mode: 'plan'`, or
  `mode: 'code'` with no roadmap/phase or task) are unaffected and keep
  returning the original `{ mode, survivors }` shape. The interactive
  `rdm-review` skill now delegates its dimension-finding/refuting mechanics to
  this same workflow (invoked with `gate: false`) instead of re-deriving them
  by hand, while keeping its own human-in-the-loop report/act/gate steps
  — including persisting status and amending the completion trailer — exactly
  as before.
- New dogfood harness `scripts/verify-workflow-review-outcome.sh` covers the
  above: the full OUTCOME shape for a clean and a blocking seed, the
  diff-signals fail-open contract, the mutual-exclusion guard on `task` vs
  `roadmap`/`phase`, both legacy backward-compatible shapes, the optional
  headless gate, and that the `rdm-review` skill shim still references the
  workflow while retaining its interactive report/act/gate prose and the
  completion-trailer mechanism.
- New dogfood harness `scripts/verify-agent-config-distribution.sh` proves
  that `rdm agent-config claude --skills` (both the plain CLI and `--mcp`
  variants) emits a self-consistent, working autonomous lane into a
  downstream repo: the 3 workflow scripts land byte-identical to their
  `.claude/workflows/*.js` sources, all 11 skills land with valid
  frontmatter, and every literal `.claude/workflows/<name>.js` reference
  inside an emitted skill resolves to a real file in the same emitted tree —
  with planted-corruption self-tests proving neither gate is vacuous.
- `rdm agent-config claude --skills --out <dir>` now also emits the
  autonomous-lane Workflow-tool scripts (`autopilot.js`, `dispatch-phase.js`,
  `review-refute-fix.js`) under `<dir>/.claude/workflows/`, byte-identical to
  this repo's own dogfood copies in `.claude/workflows/`. Emission is
  Claude-only (Pi has no Workflow-tool runtime) and `--out`-only, not
  `--user` — the scripts still hardcode this repo's own
  `./target/debug/rdm` binary path and `--project rdm` invocation and are
  not yet parameterized for a downstream target repo (tracked as a
  follow-up).
- `rdm hook done-line` prints the land-time `Done:` commit trailer for a phase
  (`--roadmap <slug> --phase <stem>`) or a task (`--task <slug>`). It is now the
  single home of that format string, so the review gate and `rdm-land` amend its
  output onto the branch commit instead of hand-typing the format. It rejects
  both-or-neither of `--phase`/`--task`, an embedded `/`, and `task` used as a
  roadmap slug (a reserved prefix), each with an actionable error.
- The `rdm-review` skill gains a **security** review dimension, triggered when a
  change touches auth, input parsing/validation, path or file handling,
  subprocess/shell invocation, secrets and credentials, deserialization, network
  code, or `unsafe` blocks. It reviews injection, path traversal, secret leakage,
  missing authorization, and unsafe-invariant violations. The pre-existing
  dimensions (`ac`, `correctness`, `tests`, `architecture`, `api-docs`,
  `changelog`) are unchanged, so this is strictly added coverage.

- Tag filtering across the list surfaces. `rdm roadmap list --tag <tag>` and the
  top-level `rdm list --tag <tag>` are new; `rdm task list --tag <tag>` and
  `rdm search --tag <tag>` now accept the flag **repeatedly**, and repeats combine
  with AND (`--tag bug --tag ui` keeps only items carrying both). Matching is
  exact and case-sensitive, passing no `--tag` imposes no constraint, and a filter
  that matches nothing prints the usual empty-state line and exits 0. `--tag`
  composes with the existing `--status`/`--priority`/`--sort` filters, and is
  allowed alongside `roadmap list --archived` (unlike `--sort`/`--priority`).
- List output now surfaces tags when any listed item has them. `rdm task list`
  (text, table, and Markdown) and the Markdown `rdm roadmap list` gain a trailing
  `Tags` column; the default (human) `rdm roadmap list` / `rdm list` view is
  paragraph-shaped and instead appends a ` [tags: bug, ui]` suffix after the
  priority suffix on each tagged line. Untagged items render an empty cell / no
  suffix, and the column is omitted entirely when nothing is tagged. Because
  these renderers are shared, this also changes the MCP `rdm_task_list` and
  `rdm_roadmap_list` tool results. JSON output is unchanged.

- New `rdm tag list --project <name>` command: a read-only inventory of every tag
  in use across a project's roadmaps and tasks, printed most-used-first as
  `cli (3)` / `web-ui (5)` lines (or `No tags in use.` when there are none).
  Counts cover roadmaps and tasks of every status — including `done` and
  `wont-fix` — but not phases or archived roadmaps, and tags are compared
  verbatim, so `CLI` and `cli` are listed separately. Pass `--format json` for a
  machine-readable array of `{"tag", "count", "roadmaps", "tasks"}` objects for
  agent consumption. This answers "which tags exist?"; `rdm search "" --tag <name>`
  answers "what carries this tag?".

- New read-only MCP tool `rdm_backlog_report`, a thin wrapper over the same
  `rdm_core::ops::backlog::report` the CLI's `rdm backlog report` already
  calls, returning the identical four-array JSON shape (`stale_tasks`,
  `duplicate_clusters`, `tag_clusters`, `archivable_roadmaps`). This backs a
  new `rdm-backlog` MCP skill (`rdm agent-config claude --mcp --skills`),
  closing the last cli/mcp skill-set gap: both platforms now emit the same 11
  skills, asserted by a new relative-path parity test
  (`generate_skills_cli_mcp_name_parity`) so a future one-sided addition
  fails CI instead of silently shipping asymmetric skill sets.
- New dogfood `document` Workflow (`.claude/workflows/document.js`): the
  `rdm-document` doc-generation pass now runs headlessly. It validates every
  phase of a roadmap is `done` (aborting with the incomplete-phase list
  otherwise), fans a per-phase git-gather step out in `parallel()` (`git log`
  / `git diff --stat` over each phase's recorded commit SHA, falling back to
  phase-body-only when a phase has no SHA), runs one synthesis agent to draft
  the doc, and a mechanical Bash agent to write it to `--out` (default
  `docs/<slug>.md` — the runtime has no filesystem of its own), returning
  `{ roadmap, aborted, incompletePhases, path, draft }`. It performs no
  status mutation and no approval step of its own: the workflow produces an
  artifact, not a completion signal, and the terminal human review is the
  local `rdm-document` skill's job alone. That skill is re-authored as a thin
  shim over this workflow. New dogfood harness
  `scripts/verify-workflow-document.sh` asserts the draft is produced at the
  expected default/`--out` path, the all-done validation aborts on an
  incomplete roadmap, and a phase with no recorded commit falls back to
  body-only — including against a real seeded plan repo and source repo, not
  just fabricated inputs. The shipped `rdm-document` skill templates are
  unchanged; this workflow is dogfood-only for now.

### Fixed

- The workflow lane's `dispatch-phase` now stamps a phase (or task) `in-progress`
  (best-effort) when it begins working it, right after fetching the item and
  resolving models and before planning starts. Previously a direct `Workflow`
  invocation of `dispatch-phase` — and therefore every autopilot-driven phase —
  jumped straight from `not-started` to `reviewed`/`blocked` with no observable
  in-progress signal in `rdm phase list`, a status search, or the TUI while the
  run was executing, so a crashed or cancelled run looked untouched instead of
  attempted. A `--plan-only` pass is unaffected — it never implements, so it
  never stamps.

- An autonomously produced branch now reaches `rdm-land` ready to land, with no
  manual rebase. `rdm-dispatch-phase` / `rdm-autopilot` deliberately never write
  the `Done:` commit trailer, and their outcome now says so explicitly — it
  carries `writesCompletion: true` on a clean review — so `rdm-land` synthesizes
  the trailer from `rdm hook done-line` and amends it onto the branch tip
  *before* the rebase and fast-forward. Previously the missing trailer had to be
  noticed and repaired by hand after the fact.

- The workflow lane's dispatch outcome classifier no longer marks a phase
  `reviewed` on a failing code review when no rework round ran. It previously
  hard-coded a two-slot "first pass + exactly one rework" shape, so with a
  code-rework budget of 0 the empty post-rework slot made a blocking first-pass
  review classify clean. The classifier now judges the last review round that
  actually ran, however many there were (including zero).

- Removed dangling instructions from the shipped `rdm-review` / `rdm-plan-review`
  skill templates (both `cli` and `mcp` variants) telling the reader to "edit
  `.claude/workflows/lib/review.mjs` and run `scripts/gen-skill-review.sh`" to
  regenerate the review specification section. Those paths are dogfood-only
  tooling in rdm's own source repo and never ship to a consumer repo, so
  following the instruction there was impossible. The generated region is now
  described as fixed content, rendered from rdm's own canonical review source
  at release time, with upstream changes arriving via the next
  `rdm agent-config` regeneration rather than a local edit.

### Changed

- The shipped `rdm-plan-review` skill now carries the same **generated review
  specification** as `rdm-review`: the same severity scale, confidence floor,
  finding format, and `reviewed` / `rework` / `escalated` outcome vocabulary,
  replacing the old PASS / PASS WITH CONCERNS / REWORK verdicts. Its three plan
  dimensions are unchanged (coherence and architectural fit always run;
  unit-of-work runs only for a phase), and the `needs-plan-review` gate is
  unchanged in effect — what used to PASS or PASS WITH CONCERNS now reports
  `reviewed` and clears the tag, and what used to REWORK now reports `rework` or
  `escalated` and leaves it. Per-phase gating under `--roadmap <slug>` and the
  report-only `--implementation-plan` mode (no gate, no mutations) are preserved.
- Plan review now includes a **refute pass**: every finding is graded by a fresh,
  separate read-only agent before it is reported, and refuted or low-confidence
  (<70) findings are dropped. This is deliberate parity with the code review, and
  it means some weakly-evidenced findings that previously held the
  `needs-plan-review` gate closed will no longer do so.
- `rdm-do`'s finalize step now runs an automated code review in **both** modes.
  Previously, interactive `rdm-do` parked the item in `needs-review` for a
  separate review pass to pick up, and `rdm-do --auto --task` finalized with no
  automated review at all. Finalize now invokes the `rdm-review` skill directly
  once the work is committed; the human confirmation gate still decides *whether
  to finalize*, but a review always happens. The review owns the status gate
  (`reviewed` / `in-progress` / `blocked`) and the completion trailer, so
  `needs-review` is now only a transient marker rather than a parking state.
- The autonomous lane's code review now scales to the change. It selects its
  review dimensions from the real branch diff (`git diff main...HEAD`), so
  `tests`, `architecture`, `api-docs`, `changelog`, and `security` run when the
  change actually touches their surface — re-derived on every rework round, so a
  fix that newly touches a public API is reviewed for public API docs. If the
  diff cannot be read, every dimension runs, so coverage only ever fails open.
- The `rdm-review` skill now reports a single outcome — **reviewed**, **rework**,
  or **escalated** — retiring the old PASS / PASS WITH CONCERNS / BLOCKED / FAIL
  quartet. PASS and PASS WITH CONCERNS collapse to `reviewed`, FAIL becomes
  `rework`, and BLOCKED becomes `escalated`; this is the same vocabulary
  `rdm-dispatch-phase` and `rdm-autopilot` already returned, so every surface now
  speaks one language. An **escalated task** is set to `blocked` (with a `[code]`
  reason prefix) rather than being downgraded to `in-progress` — tasks have
  supported `blocked` for some time, and the skill's claim to the contrary was
  stale. Phase behavior is unchanged.
- The `rdm-review` skill's wording is trimmed: the review dimensions, severity
  scale, and verdict rules now live *only* inside the generated "Review
  specification" section (stamped by `scripts/gen-skill-review.sh` from the
  same canonical source `rdm-dispatch-phase`/`rdm-autopilot` use). The
  surrounding Setup/Report/Act/Gate steps no longer restate those definitions
  — they reference the generated section by name instead. No behavior change;
  this only removes duplicated prose that could drift out of sync with the
  canonical definitions.
- `rdm-land` no longer aborts when a reviewed branch is missing its `Done:`
  trailer. Autonomous runs deliberately never write one, so landing now
  synthesizes it via `rdm hook done-line` from the item's identifiers and amends
  it onto the branch tip before rebasing — aborting only when the identifiers are
  unknown or the tip is not the un-landed reviewed commit.

- The autonomous workflow lane's two in-run retry budgets are raised from 1 to 2
  and are now overridable per run. `dispatch-phase` accepts `maxPlanRevise` and
  `maxCodeRework` (default 2 each, counted independently: budget N means N
  reworks after the original attempt, i.e. N + 1 attempts), and autopilot
  forwards them from `--max-plan-revise N` / `--max-code-rework N`. A budget of
  `0` is legal and means "terminate on the first blocking review"; a negative or
  non-integer budget is rejected up front with an actionable message. Autopilot's
  own roadmap-level rework re-dispatch budget (1) and global step budget (50) are
  unchanged. `docs/escalation-protocol.md` § Budgets now documents all four
  budgets, the attempt sequences, and notes that the shipped
  `rdm-core/src/templates/` prose skills remain at 1 pending a follow-up — so
  `agent-config` consumers are unaffected by this change.
- `rdm agent-config` output (both the CLI and `--mcp` variants) now teaches
  tagging as a create-time habit: it tells agents to always pass `--tags` /
  `tags: [...]` when creating a roadmap, phase, or task, warns that `--tags` on
  update *replaces* the existing list, suggests a starting vocabulary of `bug`,
  `enhancement`, `cli`, `core`, `server`, `web-ui`, and `docs` (framed as
  suggestions, not a closed set), and points at `rdm tag list` — instead of the
  previous `rdm search "" --tag <candidate>` — for discovering the tags a project
  already uses before inventing a new one.
- The `rdm-plan-review` skill's Coherence reviewer (CLI and MCP variants) now
  treats a cross-item dependency on unlanded work as non-blocking when the
  target item is annotated: a plan step citing a file or behavior introduced by
  another in-flight (not-yet-landed) roadmap or task is only `blocking` if the
  item does not carry the new reserved `depends-unlanded` tag and does not
  state the dependency explicitly. This closes a false-positive REWORK mode
  where side-tasks filed from inside a roadmap's shared worktree described
  branch-local files as if they already existed on `main`.

### Added

- Tasks can now be `blocked`. `TaskStatus` gains a `blocked` variant, mirroring
  phases: `rdm task update <slug> --status blocked --reason "…"` parks a task with
  a recorded reason (stored in the task's `close_reason`, preserved across later
  status changes and cleared with `--clear-reason`). `blocked` is non-terminal, so
  a blocked task still shows in the default `rdm task list` "active work" view, and
  it is accepted anywhere a task status is parsed (CLI `--status` filter, MCP
  `rdm_task_update`/`rdm_task_list`, and the web status dropdown). This lets the
  autonomous workflow lane park a task the same way it parks a phase.

### Added

- New `autopilot` workflow (`.claude/workflows/autopilot.js`): the active driver
  of the autonomous lane. Given one roadmap slug it runs an estimate pre-pass over
  the roadmap's unestimated phases (one `parallel()` fan-out, persisting each
  difficulty so the model tier auto-derives), then loops `rdm next` → the
  `dispatch-phase` workflow (via the one allowed level of `workflow()` nesting) →
  interpret the OUTCOME → PERSIST status: a `reviewed` phase advances
  (`rdm phase update --status reviewed`), a `rework` phase re-dispatches against a
  per-phase budget and then parks `blocked [code]`, and an `escalated` phase parks
  `blocked [plan]`. It bounds the run with a global step budget and `--max-phases`,
  supports `--plan-only` (each dispatch stops after its plan gate, guarded against
  re-vetting), always ends with a batched summary (phases completed, escalations
  tagged plan/code pointing at `rdm review blocked`, stop reason), and never
  touches `main` — landing stays the separate `rdm-land` skill. `dispatch-phase`
  now accepts a `planOnly` arg and returns early once the plan gate passes. The
  dogfood `rdm-autopilot` skill is rewritten as a thin shim that parses the
  invocation and hands off to the workflow. Gated by
  `scripts/verify-workflow-autopilot.sh` (pure helpers + a state-backed driven
  loop: drive-to-reviewed, rework→park, escalated, budget stops, the estimate
  pre-pass, `--plan-only`, and mid-tier defaulting). Dogfood-only — not emitted by
  `agent-config`.
- New `dispatch-phase` workflow (`.claude/workflows/dispatch-phase.js`): the
  keystone per-phase unit of autonomous execution, a deterministic 4-stage
  pipeline (plan → plan-review → implement → code-review). It seeds a fresh
  implementer with only the phase body plus an independently reviewed plan
  document, runs both review gates through Phase 1's stamped
  `buildReviewPipeline`, bounds itself to at most one plan-revise and one
  code-rework pass, and returns an `{ roadmap, phase, outcome, summary, findings }`
  OUTCOME with `outcome` one of `reviewed` | `rework` | `escalated`. It never
  emits a `Done:` line (landing is a separate, later step). Gated by
  `scripts/verify-workflow-dispatch.sh` (all three outcome branches) plus
  `scripts/verify-workflow-review.sh`. Dogfood-only — not emitted by
  `agent-config`.
- New `rdm-backlog` Claude Code skill: a propose-only backlog grooming pass. It
  reads `rdm backlog report` and emits a single batched, human-reviewable plan
  that pairs each proposed consolidate / merge / retire / archive action with the
  literal `rdm` command that would carry it out and a one-line rationale, framing
  proposed roadmaps to be `/rdm-autopilot`-ready. It performs zero mutations
  (no create/update/merge/archive, no staging, no `rdm commit`), handles the
  empty-backlog case, and surfaces ambiguous or destructive-if-wrong decisions as
  open questions rather than acting on them. `rdm agent-config claude --skills`
  and `rdm agent-config pi --skills` now emit 10 skill files instead of 9; the
  `--mcp` variant is unchanged at 9 pending a dedicated `rdm_backlog_report` MCP
  tool.
- rdm now automatically configures a git merge driver so conflicts on auto-generated `INDEX.md`/`projects/*/INDEX.md` files are resolved by regeneration instead of requiring manual `rdm resolve`. `rdm init` writes the tracked `.gitattributes` entries (which travel with clones); every command that opens the plan repo adds the untracked, repo-local `.git/config` driver definition if missing (best-effort — a read-only `.git/config` warns instead of failing the command). (The previously-documented but never-implemented `rdm install-merge-driver` command reference has been removed from the docs — nothing to migrate.)

- rdm now emits a warning to stderr when the global config (~/.config/rdm/config.toml) or repo config (rdm.toml) contains invalid TOML, instead of silently falling back to defaults.
- New `[models]` config table schema (`small`/`medium`/`large` model ids,
  `review_floor`, and per-step `[models.steps]` overrides) in `rdm.toml` and
  the global config, with repo-over-global merge semantics. Not yet consumed
  by any command — this lays the storage foundation for upcoming model-tier
  resolution.
- `rdm-core::model_policy` module with a `ModelPolicy` resolver that turns a
  dispatch step (`plan`, `implement`, `review-find`, `review-verify`,
  `mechanical`) plus an optional caller tier hint into a concrete model id,
  applying the `[models]` config from `rdm.toml`/global config with built-in
  defaults (`small`→`haiku`, `medium`→`sonnet`, `large`→`opus`, review floor
  `medium`). Review-reasoning steps are clamped up to the review floor;
  `mechanical` is exempt. Not yet wired into any CLI command or skill — this
  is the internal sizing engine upcoming phases will consume.
- `rdm model resolve <step> [--tier <tier>]` and `rdm model show` (`--format
  json` supported) — CLI porcelain over the `[models]` sizing policy,
  resolving a dispatch step (`plan`, `implement`, `review-find`,
  `review-verify`, `mechanical`) to a concrete model id, or inspecting the
  full resolved policy (tier bindings, review floor, per-step models).
- `rdm config set server.quick_filters "Label1:tag1,Label2:tag2"` (plus matching `rdm config get`/`rdm config list` support) configures HTML quick-filter chips without hand-editing `rdm.toml`. An empty value clears all chips; the key is repo-only (`--global` is rejected).
- `rdm backlog report [--older-than <days>] [--tag <tag>] [--project <project>]` — a read-only backlog grooming sensor. Prints stale tasks (`open`/`in-progress` tasks past a staleness threshold, default 60 days), likely-duplicate task clusters (via the existing fuzzy `search` matcher — no new similarity engine), thematic tag clusters among active tasks, and archivable roadmaps (every phase terminal, not yet archived). Supports `--format json` for structured output alongside the default human/markdown rendering. Performs zero writes and requires no plan-repo schema change.
- `rdm bootstrap` gained a `--print-root` flag (prints only the resolved
  plan-repo path to stdout, with all narration moved to stderr) and
  `--format json` support (`{"path", "status", "commits_merged"}`), for
  reliable scripting in session-start hooks instead of parsing the human
  success banner. `--print-root` takes precedence over `--format` when
  both are given. `templates/claude-code-web/.claude/hooks/SessionStart.sh`
  now uses `--print-root` instead of a `sed`-based parse of bootstrap's
  stdout.
- `rdm promote <task-slug> --into <existing-roadmap-slug>` consolidates a task
  into an already-existing roadmap as a new trailing phase (auto-numbered),
  carrying over the task's body (prefixed with a provenance line naming the
  source task) and tags, instead of creating a brand-new 1:1 roadmap. `--body`
  and `--no-edit` are supported to override the phase body content. The
  source task is not deleted — it is closed as `done` with a pointer note
  naming the new roadmap and phase, so it drops out of the active `task
  list` while remaining inspectable. Consolidating into a nonexistent
  roadmap, or a task that is already `done`/`wont-fix`, fails with an
  actionable error. The existing `--roadmap-slug` (create-new-roadmap) form
  is unchanged.
- `rdm task merge <survivor> --from <a> --from <b>` (comma-separated or
  repeated) folds one or more duplicate tasks into a survivor: it unions the
  sources' tags into the survivor, appends each source body under a `## Merged
  from task <slug>` heading (in `--from` order), and closes every source
  `wont-fix` with a `superseded by task/<survivor>` pointer note. Merged
  sources drop out of the active `task list` but stay inspectable with their
  provenance intact. The merge is idempotent — re-running it is a no-op — and
  self-merges, unknown survivors, unknown sources, and empty `--from` all fail
  with actionable errors before any change is written.
- `rdm task update --reason <text>` / `--clear-reason` records (or clears) a
  persisted close reason on a task — e.g. why it was retired as `wont-fix`.
  The reason survives read-back, is shown by `task show` and included in
  `task show --format json` (`close_reason`), and is preserved across later
  status changes until explicitly cleared.
- New `plan_review` config key (`rdm.toml` and global config, `RDM_PLAN_REVIEW`
  env override, default `false`). When enabled, `rdm roadmap create`, `rdm
  phase create`, and `rdm task create` stamp a reserved `needs-plan-review`
  tag onto new items alongside any user-supplied `--tags`, so pending items
  can be listed with `rdm search "" --tag needs-plan-review --type
  phase|task --format json`. Not yet consumed by any skill or hook — this
  lays the sentinel-tag foundation an upcoming plan-review skill will act on.
- New `rdm-plan-review` agent skill (CLI and MCP variants), generated by
  `rdm agent-config --skills` alongside the existing nine skills. Reviews the
  plan of a roadmap, phase, or task (or an in-progress `rdm-do` implementation
  plan via `--implementation-plan`) before implementation begins: it dispatches
  parallel read-only sub-agents for coherence, architectural fit (reading the
  configured principles file, falling back to `CLAUDE.md`/`AGENTS.md`), and,
  for phases, unit-of-work sizing, then consolidates their findings into a
  single **PASS** / **PASS WITH CONCERNS** / **REWORK** verdict. Small findings
  are applied inline to the plan document; large ones are filed as
  `rdm task create ... --tags plan-review` tasks. On PASS or PASS WITH
  CONCERNS it clears the `needs-plan-review` tag (Phase 1's sentinel); on
  REWORK it leaves the tag in place and reports what must change.
- `rdm agent-config claude --hooks` and `rdm agent-config pi --hooks` now also
  emit a plan-review Stop hook/extension (`.claude/hooks/rdm-plan-review-on-create.sh`
  registered in `.claude/settings.json`, or `.pi/extensions/rdm-plan-review.ts`
  for Pi) that reprompts the agent to run the `rdm-plan-review` skill while any
  roadmap, phase, or task carries the `needs-plan-review` sentinel tag (stamped
  when `plan_review` is enabled). It honors `stop_hook_active` the same way the
  existing `needs-review` hook does, and fails open on any query error.
  `merge_stop_hook_into_settings` now composes multiple Stop hooks
  non-destructively and idempotently, so both hooks coexist in the same
  `settings.json`.
- Dogfood the `rdm-plan-review` skill and Stop hook:
  `.claude/skills/rdm-plan-review/SKILL.md` and
  `.claude/hooks/rdm-plan-review-on-create.sh` (registered in
  `.claude/settings.json` alongside the existing
  `rdm-review-on-finalize.sh` Stop hook). Enabled `plan_review = true` for
  rdm's own plan repo, so newly created roadmaps/phases/tasks are tagged
  `needs-plan-review` and gated by `rdm-plan-review` before implementation
  begins, composing with the existing post-implementation
  `rdm-review`/`needs-review` gate.

### Changed

- The generated `rdm-review` skill (CLI and MCP variants) and the dogfood
  `.claude/skills/rdm-review/SKILL.md` now size the review fleet via the
  `[models]` policy instead of inheriting the session's model: step 1 derives
  a `small`/`medium`/`large` tier hint from the diff's blast radius, step 2
  resolves `rdm model resolve review-find --tier <hint>` (or `mechanical` for
  scripted checks) for each dispatched finder agent, and step 3 resolves `rdm
  model resolve review-verify` for the refute pass. Every dispatched agent is
  now given an explicit `model`, closing the session-model-inheritance leak.
- `rdm-autopilot` and `rdm-dispatch-phase` skills now state an explicit **synchronous dispatch contract**: every subagent (per-phase dispatch, planner, plan reviewer, implementer) is spawned synchronously and its returned result is the sole channel back — no background-and-poll, no resume-by-message, and no `SendMessage` to a parent (`"claude"` does not resolve); rework always spawns a fresh subagent.
- `rdm-autopilot` and `rdm-dispatch-phase` skills now make subagent dispatch a
  non-skippable **MUST**: a new "Mandatory dispatch — no inline work" section
  in each skill explicitly prohibits doing the planning/implementation/review
  inline, requires a pre-action declaration of which subagent/role is being
  dispatched, and adds a "Self-check before proceeding" checkpoint restated
  at each dispatch point (`rdm-autopilot` step 2; `rdm-dispatch-phase` steps
  4-6), plus a "mandatory, not best-effort" lead-in on `rdm-dispatch-phase`'s
  Context isolation section and a named negative example
  ("inline-collapse") of the failure this closes. The CLI and MCP-variant
  templates under `rdm-core/src/templates/` are brought into sync with both
  this change and phase 1's synchronous-dispatch wording, which they had
  been missing. See `docs/subagent-dispatch-enforcement.md` for the
  evaluated techniques and rationale.
- `rdm-dispatch-phase` and `rdm-autopilot` skills now include explicit guidance on safe operations under `--permission-mode auto`: use `Edit` (surgical) rather than `Write` (whole-file overwrite) when modifying existing tracked files, and never run destructive git operations (`git stash -u`, `git reset --hard`, `git clean -fdx`) that trigger the auto-mode permission classifier and stall unattended runs. The guidance points to the per-roadmap worktree isolation as the alternative (commit a WIP commit instead of stashing; clean up the worktree after the phase is done).
- `rdm worktree add` without `--base` now defaults the new branch to the invoking checkout's current branch instead of always basing off `main`'s `HEAD`, so a worktree created while on a feature branch builds on that branch's work. Detached HEAD (or the invoking branch matching the item's own target branch) still falls back to the prior `HEAD` default; an explicit `--base <ref>` always takes precedence.
- The `rdm-do` skill now reviews its own drafted implementation plan before execution: after the plan is drafted and before the approval gate, it runs the `rdm-plan-review` skill's new `--implementation-plan` mode (coherence + architectural fit) and surfaces the findings. In `--auto` mode it never waits on the verdict — it folds surviving blocking findings back into the plan text, or files them as a side-work task when they can't be resolved by editing the plan alone. `rdm-plan-review --implementation-plan` is now fully specified: it reviews a plan document handed to it directly (no persisted rdm item), and skips both the tag-gate step and the fix-application half of categorize-and-act, since there is nothing to write to or file against in that mode. The `rdm-roadmap` skill now notes that, when `plan_review` is enabled, newly created roadmaps/phases carry a `needs-plan-review` tag that should be left in place until `rdm-plan-review` clears it.

### Fixed

- The `autopilot` Workflow's estimate pre-pass now persists per-phase difficulty
  and model tiers instead of silently no-opping. Its `[estimate:list]` agent was
  handed a StructuredOutput schema with a top-level `type: 'array'`, which the
  Anthropic tool API rejects (`input_schema.type` must be `'object'`); every call
  400'd, so no tiers were recorded and all phases dispatched at the default
  `medium` tier. The phase-list schema now wraps the array under a `phases` key
  and the pre-pass unwraps it, so a live autopilot run over an unestimated
  roadmap records real Difficulty/Model tiers.
- `rdm roadmap update`, `rdm phase update`, and `rdm task update` no longer read
  stdin or open the interactive editor when neither `--body` nor `--clear-body`
  is given. A tags-only or status-only update (e.g. `rdm task update <slug>
  --status done --no-edit`) previously blocked indefinitely reading stdin when
  stdin was an open pipe that never closed — the exact environment the installed
  `Done:` post-merge/post-commit hooks run in as git subprocesses. Now the body
  is consulted only when explicitly requested: `--body` sets it, `--clear-body`
  clears it, otherwise it is left untouched. **Behavior change:** the previously
  legal `update --tags x < body.md` form (piping a body into an update via stdin)
  is retired — pass `--body` to set body content on an update, which composes
  with `--tags`, `--status`, and the other update flags. `create` is unaffected
  and still accepts a piped-stdin body. The bundled skills and the templates
  emitted by `rdm agent-config --skills` (`rdm-revise`, `rdm-estimate`) that
  previously set a body by piping a heredoc into `update` now pass `--body`
  instead, and the generated agent instructions document the create-vs-update
  body-input difference.
- `rdm serve` now resolves `?at=<sha>` historical-revision requests against the plan repo's real git history by default (when the plan root is a git repository), instead of always returning 404 "the store has no history available." Non-git plan roots keep the previous behavior. Note: this applies to the git-featured build shipped via `rdm-cli` (the default); a standalone `rdm-server` build without the new `git` cargo feature keeps FsStore-only (always-404) behavior.
- `rdm bootstrap doctor` now correctly detects rdm on PATH on Windows by checking for `.exe`, `.bat`, and `.cmd` extensions in addition to the unextended name.
- When running a non-init command against an uninitialized plan repo (no
  `rdm.toml` at the resolved root), the error now clearly guides users to
  `rdm init`: "no plan repo found at {path} — run `rdm init` to create one",
  instead of the opaque "failed to open git repository" error. Commands that
  do not require a repo (`rdm init`, `rdm describe`, `rdm agent-config`, `rdm
  model`, and `rdm bootstrap` and `rdm hook` when git is enabled) proceed
  normally without requiring `rdm.toml`.

### Removed

- **Breaking:** the auto-review Stop hook (`rdm agent-config claude --hooks`'s
  `.claude/hooks/rdm-review-on-finalize.sh`) and its Pi `agent_end` extension
  (`rdm agent-config pi --hooks`'s `.pi/extensions/rdm-review.ts`) are no
  longer generated. Both were a *passive* safety net that re-prompted an agent
  only when an item was left in `needs-review` after implementation; they are
  superseded by *active* review now running on every finalize path
  (`rdm-do`, `dispatch-phase`, and `autopilot` all invoke the canonical review
  before an item can be left in `needs-review`), so the net has nothing left
  to catch. Projects that installed the retired hook/extension via `--hooks`
  should remove `.claude/hooks/rdm-review-on-finalize.sh` and its
  `hooks.Stop` entry in `.claude/settings.json` (or
  `.pi/extensions/rdm-review.ts`) manually — `agent-config` no longer manages
  them. The sibling plan-review Stop hook / Pi extension
  (`rdm-plan-review-on-create.sh` / `rdm-plan-review.ts`), which gates a
  different, still-live concern (the plan, before implementation begins), is
  unaffected and continues to be generated by `--hooks`.

## [0.16.0] - 2026-07-04

### Security

- Upgraded the MCP server's `rmcp` dependency to 2.0.0, which fixes an OAuth
  resource-spoofing vulnerability, a metadata SSRF, and a streamable-HTTP
  session leak, and aligns tool-response content encoding with the MCP
  2025-11-25 specification.

### Changed

- `rdm task list` with no `--status` now shows all active tasks (open,
  in-progress, needs-review, reviewed) instead of only open/in-progress,
  matching the REST server's default. Done and wont-fix remain hidden by default.
- The `post-merge`/`post-commit` hooks now apply all `Done:` directives from a
  single hook invocation as one plan-repo commit (with a single `INDEX.md`
  regeneration) instead of one commit per directive. The commit message
  enumerates every applied `Done: <target>` directive alongside its source
  commit SHA, so per-directive provenance is preserved without a per-directive
  commit. Note: if the shared index-regeneration/commit step fails, no
  directive in that batch is committed (per-directive log lines plus a
  `batch-commit-error` event still record what happened) — previously an
  unrelated failure could not undo an already-committed directive's commit.
- Clarified in `--help` (for `roadmap`/`phase`/`task` `create`/`update`) and in
  the agent-facing docs (`CLAUDE.md`, `rdm agent-config`'s CLI instructions
  template) that `--body` accepts any text verbatim — backticks, em-dashes,
  and other Unicode/punctuation included — and always takes precedence over
  stdin, which is never read once `--body` is set. No behavior changed;
  `--body` was already authoritative (fixed in a prior release) and does not
  hang on special-character content — this is documentation-only, backed by
  new regression tests.
- **BREAKING:** The opt-in staging mode is gone — every mutating `rdm`
  command (`roadmap`/`phase`/`task`/`review`/`promote`/etc. create, update,
  delete) now stages its change to disk and defers the git commit
  **unconditionally**; there is no longer a way to auto-commit per mutation.
  The `--stage` flag, the `RDM_STAGE` environment variable, and the `stage`
  field in `rdm.toml` (both repo-level and global config) are removed —
  passing `--stage` or setting `RDM_STAGE`/`stage` is now a plain unknown-flag
  / ignored-config-key situation rather than a behavior toggle. **Migration:**
  after a batch of mutating commands, run `rdm commit -m "..."` to land them
  as one git commit; `rdm status` shows what's pending and `rdm discard
  --force` reverts it. `rdm hook post-commit`/`post-merge` and `rdm bootstrap`
  are unaffected — they already committed unconditionally through an internal
  always-commit pathway and continue to do so. See the MCP bullet below for
  the equivalent change on the MCP server, which is now stage-only and
  exposes `rdm_status`/`rdm_commit`/`rdm_discard`.
- MCP mutation tools now stage changes to disk and require an explicit
  `rdm_commit` to land them — no more auto-commit per mutation. `*_update`
  responses no longer carry a `Commit:` trailer and
  `rdm_review_address_comment` no longer auto-defaults `applied_commit`;
  thread the SHA from `rdm_commit`'s response instead.
- The `rdm-autopilot` agent skill (CLI and MCP variants) now dispatches each
  phase — including the `rdm-estimate` step when a difficulty is unset — as a
  single isolated `Agent` subagent instead of invoking `rdm-estimate` and
  `rdm-dispatch-phase` inline via the `Skill` tool. Only the structured
  `{roadmap, phase, outcome, summary, findings}` outcome crosses back into the
  loop, so the loop's context stays flat across a multi-phase run instead of
  accumulating every phase's plan/plan-review/implementation/code-review detail.
  No change to how the loop interprets `reviewed`/`rework`/`escalated`, the
  per-phase rework-retry budget, or blocked-parking. See
  [`docs/autonomous-loop.md`](docs/autonomous-loop.md).
- The `rdm-dispatch-phase` agent skill (CLI and MCP variants) now splits the
  planning agent from the implementing agent. The planning subagent (step 4)
  returns a **self-contained plan document** — steps mapped to each acceptance
  criterion, a file/crate navigation map, and a per-AC test list — and the
  independent plan gate (step 5) approves that exact document. Implementation
  (step 6) is then handed to a **new** implementer subagent seeded only with the
  phase body and the approved plan document, rather than reusing the planner's
  accumulated exploration context. The plan document carries the navigation map
  forward so the implementer inherits it instead of re-discovering it. The skill's
  "Context isolation" section now names the planner→implementer boundary
  explicitly alongside the existing planner→reviewer one.
- The `rdm-dispatch-phase` plan gate (step 5, CLI and MCP variants) now scales
  its rigor to the phase's difficulty tier instead of applying one fixed level
  of scrutiny: trivial/easy gets a holistic single-reviewer judgment, moderate
  requires the reviewer to cite per-finding evidence (the specific AC text,
  plan step, or file/crate each checklist judgment rests on), and hard adds a
  refute pass — a third, fresh subagent whose only job is to refute the
  reviewer's verdict, adapted from (not a faithful mirror of) `rdm-review`'s
  verify step: it is deliberately one-directional and can only tighten the
  gate's verdict, never loosen it. The checklist itself is sharpened for every
  tier: acceptance-criteria→step and acceptance-criteria→test mappings, edge
  cases/error paths per AC, and declared cross-phase/cross-crate dependencies,
  alongside the existing scope and architecture checks. The `revise` round now
  explicitly re-checks the revised plan against the same checklist, and an
  un-converged revise round escalates (stage `plan`) rather than silently
  proceeding with a deficient plan.

### Fixed

- The CLI's "staged — run `rdm commit` to persist" and "N uncommitted
  change(s)" hints now print to stderr instead of stdout. Since staging is
  the only workflow (no more opt-in `--stage`), these hints previously fired
  on every mutating and read command, corrupting machine-readable stdout
  (`--format json` and any piped/captured output).
- Roadmap status now treats `needs-review` and `reviewed` phases as active work: a roadmap whose phases are only in review states (no `in-progress` phase) is reported as `in-progress` instead of `not-started`, in the CLI and the server UI's roadmap status badge.
- REST API 400/422 responses for invalid status values in request filters and
  updates now list the complete status set including `needs-review` and
  `reviewed`, derived from the core `ParseError` instead of hand-maintained
  literals. This affects `/projects/:project/tasks?status=` (GET), `PATCH
  /projects/:project/tasks/:task`, `/projects/:project/roadmaps/:roadmap/phases?status=`
  (GET), and `PATCH /projects/:project/roadmaps/:roadmap/phases/:phase`.

### Added

- New `hook_timeout_secs` config option (repo `rdm.toml` and global config,
  same precedence as `default_branch`) bounds how long `rdm hook post-merge`
  / `rdm hook post-commit` may run before giving up. Defaults to 30 seconds
  when unset (a configured `0` is treated the same as unset — an unbounded
  timeout would defeat the point of the guard). A hook that hits its
  deadline logs a `timeout` event and still exits 0, so it can never block
  the invoking `git commit`/`git merge` indefinitely.
- New `rdm_status`, `rdm_commit`, and `rdm_discard` MCP tools mirroring the
  CLI's `status`/`commit`/`discard`: inspect staged changes (path + change
  kind), land a batch as one commit with an explicit or auto-generated
  message, or discard staged changes (requires `confirm: true`). Gated on
  the `git` feature.
- The MCP server now exposes the LLM revision workflow, so an agent can
  discover and act on document reviews entirely over MCP:
  - `rdm_review_requests` — the change-request queue (submitted reviews
    with verdict `request-changes`), each entry carrying its target,
    author, summary, `created_commit`, and `open_comment_count`, with
    optional `target_kind`/`target_id` filters.
  - `rdm_review_show` — the full review in one call: summary, every
    comment with its tagged-union anchor (`anchor_type`) and computed
    resolution (`resolved`/`drifted`/`unresolved` with byte range and
    which body it indexes), plus a `documents` array inlining each
    referenced document's body at the review's `created_commit` and at
    HEAD. Unknown anchor types round-trip verbatim and resolve as
    `unresolved` (whole-document treatment).
  - `rdm_review_address_comment` — flips a comment to `addressed` or
    `wont-fix`, records the `applied_commit` provenance SHA, and stores
    the agent's reply; omit `status` to leave the comment open with a
    clarification reply. `applied_commit` is passed through verbatim
    (including for `wont-fix`) and left `null` if omitted — thread the
    `Commit:` value the `rdm_commit` tool reports for the batch that
    applied the fix.
  - `rdm_review_complete` — closes a review as `addressed`, refusing
    while any comment is open and listing the offending comment ids.
- New `rdm-revise` Claude Code / Pi skill (generated by
  `rdm agent-config --skills` in both CLI and MCP variants, and invocable
  as `/rdm-revise`): walks an agent through the revision loop — read the
  review summary for intent first, dispatch each comment on its
  `anchor_type` (resolved span, drifted span, or whole-document), apply
  edits through `rdm ... update`, record `applied_commit` + reply per
  comment, ask for clarification (leaving the comment open) when an
  anchor drifted beyond recovery, `wont-fix` with reasoning as the escape
  hatch, and close the review once nothing remains open.
- `rdm agent-config` instructions (CLI and MCP variants) now document the
  document-review agent loop and the new MCP review tools.
- New core helper `rdm_core::ops::reviews::change_requests` — the single
  definition of the change-request queue shared by `rdm review requests`
  and the MCP `rdm_review_requests` tool.
- New hermetic regression harness
  `scripts/verify-review-revision-loop.sh` covering the resolved-anchor,
  whole-document, drifted-anchor-clarification (blocks close), wont-fix,
  and completion paths of the revision loop end to end.
- With JavaScript enabled, `rdm-server` detail pages now support
  GitHub-style select-to-anchor review comments: while your draft review
  is open, highlighting text in a rendered roadmap, phase, or task body
  pops an "Add review comment" affordance that attaches a
  text-quote-anchored comment to the draft. The selection is mapped back
  to the markdown source (formatting spans, inline code, lists, tables,
  and multi-byte text included) and re-validated server-side before
  anything is stored, so the anchor always re-resolves to the exact
  selected span and later renders as an inline highlight; selections that
  cannot be mapped confidently degrade to a general comment carrying the
  selected text as a blockquote plus a visible "no anchor attached" note —
  a wrong anchor is never stored. The draft panel now updates in place
  without a full page reload and shows a quote preview on pending
  anchored comments. The plain-HTML review flow keeps working unchanged
  with JavaScript disabled.
- The roadmap detail page now renders each phase's body inside a
  collapsed, keyboard-accessible disclosure (native `<details>` — the
  phase list replaces the old table). Expanding a phase and selecting
  text in its body attaches the comment to the open roadmap draft scoped
  to that phase, so phase-level feedback can be authored from the roadmap
  page. Phase bodies are omitted when viewing a pinned `?at=` revision,
  and inline review highlights still live on the phase pages (the
  existing cross-links).
- `rdm-server`'s roadmap, phase, and task detail pages now support
  authoring reviews entirely through plain HTML forms — no JavaScript
  required. A "Start review" form begins (or resumes, if one is already
  open on the document by the same author) a draft; a server-rendered
  draft panel lets you add whole-document comments (with an optional
  phase-scoped dropdown on roadmap pages), edit or remove pending
  comments, and submit with a required verdict (Comment / Approve /
  Request changes) plus a summary. Draft comments stay private to the
  draft panel and never appear in the public Reviews section until
  submitted. Submitted reviews gain an inline Dismiss control, and drafts
  a Delete button. Author identity comes from the form and is remembered
  across visits via an `rdm_author` cookie so the panel resumes your own
  open draft, not someone else's. Validation and lifecycle errors
  (missing verdict, blank comment, editing after submit, out-of-scope
  phase scope) redirect back to the page with a readable inline banner
  instead of a raw Problem+JSON body.
- `rdm-server`'s roadmap, phase, and task detail pages now render a Reviews
  section: every non-draft review of the document (submitted, addressed, or
  dismissed) with its state and verdict badges, author, relative timestamp,
  summary, and comments in order — drafts are never shown. Anchored
  comments show a quote preview; on the current body, hovering or
  keyboard-focusing the preview highlights the resolved span inline in the
  rendered body (a small new `/static/review-highlight.js` script; pages
  stay fully readable with JavaScript disabled, degrading to the quote
  preview). Anchors that no longer resolve (or, once a history-aware
  backend lands, have drifted) get an "outdated" badge and show the
  original quote instead of a highlight. Roadmap-review comments scoped to
  a phase (`doc`) link through to that phase — where they render and
  highlight — and link back to the roadmap review from there. The roadmaps
  and tasks list pages gain a Reviews column with open-review/open-comment
  counts per item (phase-targeted reviews rolled up into their roadmap,
  matching `INDEX.md`), linking to the item's Reviews section.
- `rdm-core`: `ops::reviews::count_open_reviews` (and its slice-based
  sibling `count_open_reviews_in`) is the single open-review/open-comment
  counting pass shared by `INDEX.md` generation and the web list pages, so
  the two surfaces can never report different numbers.

- `rdm-server` now exposes a REST API for document reviews under
  `/projects/:project/reviews`: `GET` lists reviews as lightweight metadata
  summaries (filterable by `?on=<kind>/<id>`, `?state=`, `?verdict=`, and
  `?author=`); `POST` starts a draft (`{"target": "<kind>/<id>"}` plus
  optional `author` and initial `summary`); `GET /:id` returns the full
  detail — summary, comments, and each comment's anchor resolution
  (resolved / drifted / unresolved, with the quoted text, byte range, and
  which body the range indexes) so clients can highlight without extra
  calls; `POST /:id/comments` adds a comment (optionally anchored via a
  tagged `anchor` object or scoped to a roadmap phase via `doc`); `PATCH
  /:id/comments/:n` edits a draft comment's `body`/`anchor`/`doc` — omit a
  field to keep it, send `null` to clear it, or send a value to replace it
  — or, once submitted, records `status`/`applied_commit`/`reply`; `POST
  /:id/submit` stamps a `verdict` (optionally replacing the `summary`);
  `PATCH /:id` transitions to `addressed` or `dismissed`; and `DELETE /:id`
  removes drafts (submitted reviews are part of the record and return 409).
  All lifecycle rules are enforced by `rdm-core` and surface as RFC 9457
  Problem+JSON with actionable detail, and an anchor with an unrecognized
  `anchor_type` round-trips through the API untouched.
- `rdm-core::anchor::resolve_comments` runs the per-comment anchor
  resolution pass for a whole review in one call — the shared helper behind
  both the CLI's review rendering and the new server review endpoints.

- The full review-authoring loop is now available on the CLI, joining the
  existing needs-review queue commands under `rdm review` (whose `--help`
  now groups the two families): `start --on <kind>/<id>` creates a draft
  review of a roadmap, phase (`phase/<roadmap>/<stem-or-number>`), or task;
  `comment <id>` appends a comment — with `--quote "<text>"` the quoted
  text is located in the document **as of the review's `created_commit`**
  and a text-quote anchor (with ~32 chars of surrounding context) is
  derived automatically, an ambiguous quote fails with a 1-based occurrence
  list to disambiguate via `--occurrence <n>`, and `--doc
  phase/<stem-or-number>` scopes a roadmap-review comment to one of its
  phases; `submit <id> --verdict approve|request-changes|comment` finalizes
  the draft (optionally replacing the summary with `--body`); `list`
  filters by `--on`/`--state`/`--verdict`/`--author`; `show <id>` renders
  the summary and each comment with its anchor quote and resolution state
  (resolved / drifted / unresolved), with `--no-body` to suppress bodies;
  `update <id>` records comment resolutions (`--comment <n> --status
  addressed|wont-fix [--applied-commit <sha>] [--reply "..."]`) and closes
  the review (`--state addressed|dismissed`), validated by the lifecycle
  state machine; `delete <id>` removes drafts (submitted reviews require
  `--force`); and `requests` is the agent work queue (submitted reviews
  requesting changes). `--format json` on `list`, `show`, and `requests`
  includes each comment's full anchor and its resolution (with the quoted
  text and whether the range indexes the original or current body), so
  agents need no second call. All review mutations respect staging mode and
  the `--project`/`RDM_PROJECT`/`default_project` resolution chain.

- `rdm search` now indexes reviews: summaries and comment bodies are
  searchable, and `--type review` narrows results to them. `rdm describe
  review` documents the review entity, and `rdm agent-config` output
  teaches agents the new review commands.

- Anchored review comments can now be located within a target's body and
  re-located after the body is edited: exact-quote matching with
  prefix/suffix disambiguation for repeated text, and a fuzzy context
  fallback that recovers a drifted span from its surviving surrounding
  context. History-aware resolution finds the span in the body the reviewer
  originally saw (at the review's recorded commit), flags whether it has
  since drifted, degrades to the current body when history is unavailable,
  and reports unresolved (never failing) for unknown revisions, deleted
  targets, and unrecognized anchor types. Library-only groundwork
  (`rdm_core::anchor`); no CLI or API surface yet.

- Review operations in `rdm-core`: `create_review`, `add_comment`,
  `update_comment`, `remove_comment`, `submit_review`, `update_review`,
  `get_review`, `delete_review`, and review filtering (by target, state,
  verdict, and author) enforce the review lifecycle (`draft` → `submitted` →
  `addressed` | `dismissed`). Submitting requires a verdict and a non-empty
  review (at least one comment or a summary); comment structure locks after
  submission (only a comment's status, applied commit, and reply may still
  change); `addressed` requires every comment resolved; and terminal states
  reject further transitions. Creating a review validates the target exists
  and stamps the plan-repo HEAD the reviewer saw (`created_commit`), even
  under staging mode. `INDEX.md` now shows, per roadmap and per task, the
  count of open (submitted) reviews and the open comments within them —
  phase-targeted reviews roll up into their roadmap's row. Library-only
  groundwork: no CLI or API surface yet.

- A foundational Review data model in `rdm-core`. Reviews of a roadmap, phase,
  or task are stored as markdown files under a project's `reviews/` directory
  (`reviews/<id>.md`) with the review summary as the body and all metadata —
  state, verdict, timestamps, and the full list of inline comments — in the
  frontmatter. Comments can be anchored to a quoted span of the target's body
  (text-quote anchors with surrounding context), and anchor types this build
  does not recognize round-trip losslessly, so an older rdm never corrupts
  reviews written by a newer one. This is groundwork only: reviews can be
  written, loaded, and listed through the core library, with no CLI or API
  surface yet.

- `roadmap update`, `phase update`, and `task update` now accept `--title
  <TITLE>` to rename an item in place. Only the frontmatter title changes — the
  slug (for roadmaps/tasks) and the stem/number (for phases) are never touched,
  and `INDEX.md` is regenerated as part of the same mutation. An empty or
  whitespace-only `--title` is rejected with an actionable error (titles are
  required and cannot be cleared); omit `--title` to leave the existing title
  unchanged.

### Fixed

- Fixed a class of hangs that could leave a plan-repo mutation (or `rdm hook
  post-merge`/`post-commit`) stuck indefinitely, requiring a manual
  `SIGTERM`, in `--auto`/agent-driven flows:
  - Every git subprocess rdm spawns is now hardened to be strictly
    non-interactive — `GIT_EDITOR`/`GIT_SEQUENCE_EDITOR` are forced to a
    no-op so a merge that would otherwise open an interactive commit-message
    editor can't block on it, and `GIT_TERMINAL_PROMPT`/`GIT_ASKPASS` are
    forced so a `fetch`/`push` against an authentication-required remote
    fails fast instead of hanging on a credential or host-key prompt. This
    holds regardless of the invoking user's `core.editor`/`GIT_EDITOR`/
    `VISUAL`/credential-helper configuration.
  - `rdm remote pull`'s diverged-history merge now also explicitly passes
    `--no-edit` (defense-in-depth alongside the blanket editor hardening
    above).
  - `rdm hook post-merge`/`post-commit` now detect when they were themselves
    spawned as a git subprocess by rdm (as can happen if a real `git commit`
    made by `rdm resolve` re-triggers the plan repo's own installed hooks)
    and short-circuit immediately instead of re-running the `Done:`-directive
    pipeline.
  - `rdm hook post-merge`/`post-commit` execution is now bounded by the new
    `hook_timeout_secs` deadline (see Added, above) as a last-resort backstop.

## [0.15.0] - 2026-07-01

### Added

- A regression harness for the auto-review Stop hook loop,
  `scripts/verify-auto-review-hook-loop.sh`. It drives the real hook scripts
  end-to-end in hermetic temp dirs and asserts all four contract states against
  the concrete `.claude/hooks/rdm-review-on-finalize.sh` — fires
  `{"decision":"block",...}` when an item is `needs-review` on the current
  branch, stays silent on an unrelated branch, stays silent under the
  `stop_hook_active` loop guard, and stays silent once the item is `reviewed` —
  plus the shipped `rdm-core/src/templates/hook-review-on-finalize.sh`'s
  previously-untested loop-guard and reviewed-cleared cases. Auto-picked-up by
  the existing `scripts/verify-*.sh` CI glob.

- `phase update`/`task update --status needs-review` now warns on stderr when
  HEAD carries no committed changes worth reviewing, surfacing items that would
  otherwise be silently stranded in `needs-review` with nothing to review. For a
  phase, the baseline is the previous finalized phase in the same roadmap (so the
  long-lived `roadmap/<slug>` branch in the one-worktree-per-roadmap model is
  handled correctly): it warns when HEAD has not advanced past that phase's
  committed work. For the first phase of a roadmap and for standalone tasks, the
  baseline is the configured `default_branch`: it warns when HEAD has no commits
  beyond it. The transition is not blocked and the check fails open on any git
  error — this is a non-destructive data-integrity nicety, not a gate.

- `rdm review restamp` refreshes `review_sha`/`review_branch` on every in-scope
  `needs-review` item to the current source-repo HEAD and branch. Run it after
  amending or rebasing a commit while an item is still `needs-review`: the
  original stamp would otherwise point at a now-dangling commit and the item
  could silently drop out of `rdm review pending` scope (via the
  SHA-reachability fallback), suppressing the auto-review reprompt. Scope
  matches `review pending` exactly, and it is idempotent (items already stamped
  at the current HEAD/branch are left untouched). The Claude Stop hook, the Pi
  `agent_end` extension, the generated `hook-review-on-finalize.sh` template,
  and the shipped `.claude/hooks/rdm-review-on-finalize.sh` now call it
  automatically before checking `review pending`, so this self-heals
  transparently in the normal finalize → review loop.

- `rdm worktree prune` removes every worktree whose plan item is already `done`
  in one command. Resolves each rdm-managed worktree's item status (phase, task,
  or whole roadmap) and removes the done ones; dirty worktrees are skipped unless
  `--force`, `--delete-branch` also deletes their merged branches, and
  `--dry-run` reports what would be removed without changing anything. See
  [`docs/landing.md`](docs/landing.md).
- `rdm agent-config --skills` now emits an `rdm-land` skill (CLI and MCP
  variants) that lands a `reviewed` item to `main` with **linear history**
  (rebase onto `main`, then `git merge --ff-only` — never a merge commit),
  re-running the CI-equivalent checks on the rebased branch first. The
  fast-forward flips the item to `done` via the existing post-commit hook, and
  the skill then cleans up the worktree (`rdm worktree remove --delete-branch`,
  or `rdm worktree prune` for batch cleanup). On rebase conflict or failing
  checks it aborts cleanly and escalates per `docs/escalation-protocol.md`
  instead of force-merging. Landing runs only on explicit invocation (or
  autopilot's opt-in `--land`); it never auto-lands. See
  [`docs/landing.md`](docs/landing.md).
- `rdm-autopilot` agent skill (shipped by `rdm agent-config --skills`, in both
  CLI and MCP variants). It drives **one named roadmap** from `not-started` to
  `reviewed` unattended: each iteration asks `rdm next` for the next actionable
  phase, estimates it (`rdm-estimate`) if needed, dispatches it on its model
  tier through `rdm-dispatch-phase` (plan gate, implementation, `rdm-review`),
  interprets the `reviewed`/`rework`/`escalated` outcome, and advances —
  parking a phase `blocked` when its rework budget is exhausted so the loop
  steps past it. Decisions and blockers are **batched, not raised mid-run**
  (review them with `rdm review blocked`), and the run is bounded by a global
  step budget. Opt-in `--land` (default OFF — `main` is never touched without
  it) and bounded `--plan-only` / `--max-phases` dry-run modes. See
  [`docs/autonomous-loop.md`](docs/autonomous-loop.md).

### Fixed

- `rdm worktree prune --delete-branch` now reports partial success when a done
  item's worktree is removed but its branch is retained because the branch is not
  merged into HEAD (and `--force` was not passed). Previously the whole operation
  was reported as `failed` even though the worktree removal succeeded, so the
  `removed`/`failed` counts misled and the orphaned branch could not be
  re-cleaned by a later prune. There is now a distinct `removed-branch-kept`
  action with a per-result `reason`, a top-level `branch_kept` count in
  `--format json`, and a matching `N branch kept` figure and `removed, branch
  kept (…)` note in the text summary.
- `rdm worktree prune` now reports a worktree that became dirty between the
  initial scan and its removal as `skipped-dirty` rather than `failed`.
- `rdm worktree add`/`list`/`remove` now work when the project's canonical repo
  is **bare** (no working tree of its own) — whether invoked from a linked
  worktree of the bare repo or from inside the bare directory itself. Previously
  every subcommand failed with "not inside a git repository". Sibling worktrees
  are placed under `<parent>/<repo-name>__worktrees/`, with any `.git`/`.bare`
  suffix stripped from the anchor name so the layout matches the normal-repo
  case.
- `rdm worktree` commands run against a working directory that does not exist (or
  is not a directory) now report an actionable "directory does not exist" error
  instead of the misleading "git is not installed".

### Changed

- The `rdm-do`, `rdm-review`, and `rdm-dispatch-phase` skills emitted by `rdm
  agent-config` (CLI and MCP variants) now describe the split `Done:` line as a
  single deferred two-stage protocol. The finalize step says the `Done:` line is
  withheld _YET_ because `rdm-review` adds it on a passing review, and the review
  gate's `git commit --amend` step says it is _completing_ that deferred
  directive — so neither stage reads as contradicting the other. This stops
  auto-mode agent permission classifiers from denying the review-time amend as a
  violation of the finalize-time "no `Done:` line" instruction.
- The `rdm-review` skill emitted by `rdm agent-config` now runs the full
  **find → verify → filter → report → act → gate** pipeline: an adaptive review
  fleet (base AC-compliance + correctness agents, plus conditional agents gated
  on what the diff touches), a per-finding adversarial refute/verify pass where
  the agent that finds an issue is never the one that confirms it, and a
  confidence filter that drops refuted or low-confidence findings before
  anything is fixed or filed. This brings the generated skill to parity with the
  in-repo dogfooding `rdm-review` skill (previously it shipped an older
  fixed-two-agent find → report → act flow). Both the CLI and MCP flavors are
  updated.
- The `rdm-review` skill emitted by `rdm agent-config` now escalates a review to
  a **BLOCKED** verdict when any surviving finding is `blocking`, matching the
  in-repo skill. It adds an explicit severity scale, a strict verdict-order
  (BLOCKED → FAIL → PASS WITH CONCERNS → PASS), and a gate that routes a BLOCKED
  phase to `blocked` and a BLOCKED task to `in-progress` (tasks have no `blocked`
  status) instead of silently downgrading blockers to "pass with concerns". Both
  the CLI and MCP flavors are updated.

## [0.14.0] - 2026-06-29

### Changed

- _Development:_ the shared `.githooks/pre-commit` gate is now driven by
  [`hk`](https://hk.jdx.dev/) (declared in `hk.pkl`, provisioned by `mise
  install`) instead of a hand-rolled cargo script. The repo's shell scripts are
  now linted (`shellcheck`) and formatted (`shfmt`, 4-space / indented case via
  `.editorconfig`) the same way Rust is, enforced in both pre-commit and CI. CI
  additionally runs the `scripts/verify-*.sh` integration harnesses (on pushes
  to `main` and on pull requests). `post-commit` / `post-merge` (the rdm `Done:`
  hooks) are unchanged.
- The `rdm-dispatch-phase` agent skill now targets **one worktree per roadmap**,
  reused across phases: step 3 creates (or idempotently reuses) the roadmap's
  shared `roadmap/<slug>` worktree via `rdm worktree add <slug>` instead of a
  per-phase `<slug>/<phase-stem>` worktree, so an autonomous roadmap run no
  longer spins up a fresh worktree for every phase. The auto-review Stop hook
  and Pi extension are unchanged in behavior but now document the one-worktree
  model (they fire from the roadmap worktree on the `roadmap/<slug>` branch, so
  the branch-scoped review filter resolves exactly that roadmap's items), and
  the README worktree docs cover roadmap-scoped worktrees.
- Finalizing a phase or task into `needs-review` now also stamps the branch of
  the checkout that produced it (`review_branch`), and `rdm review pending`
  scopes the queue to the current checkout's branch: it keeps only items whose
  stamped branch matches, so a roadmap's review trigger can never pick up
  another roadmap's items even when it fires from a different checkout. Legacy
  items finalized before this change carry no branch and fall back to the
  previous SHA-reachability behavior (fail open), so nothing pre-stamp is
  dropped. The `rdm review pending --format json` output now includes a
  `branch` field.

### Added

- A cross-host worktree-review regression harness,
  `scripts/verify-worktree-review-loop.sh`. It drives the full
  do → finalize → trigger → review loop for the one-worktree-per-roadmap model
  across two roadmaps in hermetic temp dirs and asserts roadmap isolation — a
  roadmap's review trigger fires that roadmap's review and stays silent about
  the other — across both supported host paths (the Claude Stop hook template
  and the Pi `agent_end` contract), including that a trigger from the `main`
  checkout never misfires for an in-flight roadmap review.
- `rdm worktree add <roadmap-slug>` now accepts a bare roadmap reference and
  creates (or idempotently reuses) a single worktree on a `roadmap/<slug>`
  branch — one worktree per roadmap, shared by all its phases — at
  `<repo>__worktrees/roadmap-<slug>`. `rdm worktree current` reports that
  roadmap context (via marker or by inverting the `roadmap/<slug>` branch name),
  and `rdm worktree remove` accepts the bare roadmap form too. Also exposed
  through the `rdm_worktree_add` / `rdm_worktree_current` MCP tools. This is the
  isolation unit for the one-worktree-per-roadmap rdm-do flow.
- `rdm worktree current` reports the plan item the current checkout corresponds
  to — the rdm worktree marker if present, otherwise the item inferred from the
  branch name (`phase/<roadmap>/<stem>` or `task/<slug>`), so a hand-made
  worktree or the main checkout sitting on an item branch is also recognized. It
  prints `Not in an rdm worktree.` (text) / `null` (JSON) and exits 0 when the
  checkout is on neither (e.g. the main checkout on `main`). Exposed as the
  `rdm_worktree_current` MCP tool as well. This is the detection primitive the
  `rdm-do` skill will use to reuse the current worktree instead of creating a
  redundant nested one.
- `rdm-dispatch-phase` agent skill (shipped by `rdm agent-config --skills`, in
  both CLI and MCP variants). It runs a single roadmap phase end-to-end in an
  isolated worktree on the phase's assigned model tier and returns a structured
  outcome (`reviewed` | `rework` | `escalated`) for an orchestrator to act on. A
  fresh implementer subagent is seeded with only that phase's body and the repo,
  drafts a tactical plan, and — because autopilot has no human to approve the
  plan — a *separate*, lightweight reviewer gates the plan against the phase's
  acceptance criteria, scope, and the core/cli/server separation before any code
  is written, returning approve / revise / escalate. The plan gate is bounded
  (one review pass plus at most one revise round); code review is delegated to
  `rdm-review`, and a genuine AC/architecture ambiguity parks the phase as
  `blocked` rather than guessing.
- A phase can now be parked as `blocked` with a recorded escalation reason.
  `rdm phase update <phase> --status blocked --reason "<why>"` stores the reason
  in the phase's frontmatter (`blocked_reason`); `--clear-reason` removes it. The
  reason is shown by `rdm phase show` (human and `--format json`) and is
  preserved across a later resume — moving a phase back to `in-progress` no
  longer loses why it stalled. The MCP `rdm_phase_update` tool gains matching
  `reason` / `clear_reason` parameters.
- `rdm review blocked` lists every phase parked as `blocked` — the escalation
  queue awaiting a human decision — with its recorded reason, so decisions can be
  answered in a batch instead of interrupting a run mid-flight. `--format json`
  emits an array of `{identifier, project, title, reason}`; `--project` selects
  the project.
- Escalation protocol documentation (`docs/escalation-protocol.md`): the single
  shared definition of when an autonomous run interrupts a human versus parks a
  decision. It distinguishes routine findings (never escalate; handled by
  `rdm-review`) from decisions/blockers (escalate), tags each escalation with its
  stage (`plan` vs `code`), specifies the plan-revise and rework-retry budget
  triggers, and defines the auto-handle / park-as-blocked / raise-to-user
  decision rule.

### Changed

- The `rdm-do` skill now uses a **one-worktree-per-roadmap, work-in-place**
  model. A roadmap gets a single worktree (`roadmap/<slug>` branch) and every
  phase is implemented in place in it: the skill reads `rdm worktree current`,
  compares the current worktree's roadmap to the target, and **works in place**
  on a match (the common case for every phase after the first), creates/enters
  the roadmap worktree once from the main checkout on a miss, or switches on a
  mismatch (interactively asking, or automatically under `--auto`). Because entry
  happens at most once and the session never re-enters or nests, `EnterWorktree`
  is now a one-time convenience rather than a correctness dependency — non-Claude
  hosts (Pi, web, MCP) get a fully correct entry path via plain `cd`/launch. The
  MCP variant additionally renders the `rdm_worktree_current` tool. Tasks keep
  their existing per-task worktree.

### Fixed

- `rdm hook post-commit` / `post-merge` now always commit the `Done:`
  phase/task updates they apply, even when staging mode is enabled via
  `--stage`, `RDM_STAGE`, or `stage = true` in `rdm.toml`. Previously the hook
  inherited the resolved staging preference, so the update could be written to
  disk without a commit and silently lost (leaving the plan repo dirty and the
  `Done:` directive unapplied).

## [0.13.0] - 2026-06-19

### Added

- `rdm review pending` lists the `needs-review` phases and tasks that are in
  scope for the current source-repo branch — those whose source-repo SHA
  (stamped when the item entered `needs-review`) is reachable from the current
  HEAD, plus any unstamped/legacy items (which fail open). It is the single
  shared source of truth for the auto-review Stop hook and the `rdm-review`
  skill, so they never disagree about what to review. `--format json` emits an
  array of `{kind, identifier, project, title}`; `--project` selects the
  project. Available when built with the `git` feature.

- `rdm-estimate` agent skill (shipped by `rdm agent-config --skills`, in both
  CLI and MCP variants). Given a roadmap slug or a single phase, it reads each
  phase body, rates its difficulty (`trivial` | `easy` | `moderate` | `hard`)
  with a one-line justification, records that note in the phase body, and sets
  the difficulty via `rdm phase update` — the model tier is assigned
  automatically from the difficulty. Phases that already have a difficulty are
  skipped, so re-running is idempotent and never overwrites a human-set value;
  clear a phase's difficulty to re-estimate it.
- `rdm next --roadmap <slug>` prints the next actionable phase in a roadmap
  (text and JSON): the lowest-numbered phase that is `not-started` or
  `in-progress`, skipping phases under review, done, blocked, or won't-fix.
  Roadmap dependencies are honored — if a dependency roadmap is not yet
  complete, the command reports a distinct `blocked-on-dependencies` result
  listing the unmet slugs; when nothing is actionable it reports `nothing`. All
  three outcomes exit 0. `--roadmap` is required (scope is one roadmap at a
  time; there is no project-wide scan).
- Phases now carry optional `difficulty` (`trivial` | `easy` | `moderate` |
  `hard`) and `model` tier (`small` | `medium` | `large`) fields. Set them at
  creation with `rdm phase create --difficulty <d> --model <m>` or later with
  `rdm phase update --difficulty <d>` / `--model <m>` (and `--clear-difficulty`
  / `--clear-model` to remove them). Both are surfaced in `rdm phase show` and
  `rdm phase list` (text and JSON) and reported by `rdm describe phase`. These
  fields are foundational metadata for upcoming difficulty-aware model
  selection.
- The rdm MCP server now exposes worktree lifecycle tools — `rdm_worktree_add`,
  `rdm_worktree_list`, and `rdm_worktree_remove` — mirroring the `rdm worktree`
  CLI commands. They run against the project (code) repo discovered from the
  server's working directory (refusing to run inside the plan repo) and are
  available when the server is built with the `git` feature. With them, the MCP
  `rdm-do` skill now creates and works inside an isolated git worktree via the
  MCP tool (no Bash), matching the CLI skill's behavior.

- `rdm agent-config pi --hooks` ships the Pi auto-review extension to end-user
  projects. It writes `.pi/extensions/rdm-review.ts`, which Pi auto-discovers
  (no settings registration). The extension subscribes to Pi's `agent_end`
  lifecycle event and re-prompts the agent to run the `rdm-review` skill while
  any item is in `needs-review`; it calls `rdm` on `PATH` with standard project
  resolution (no hard-coded project). The flag is composable with `--skills` and
  honors `--out <dir>` (project `.pi/`) and `--user` (`~/.pi/agent/`).
- `rdm agent-config claude --hooks` ships the auto-review Stop hook to end-user
  projects. It writes a generalized `.claude/hooks/rdm-review-on-finalize.sh`
  (executable; calls `rdm` on `PATH` and uses standard project resolution
  instead of a hard-coded project) and registers it under `hooks.Stop` in
  `.claude/settings.json`, merging non-destructively into any existing settings
  (other keys preserved; re-running is idempotent). The flag is claude-only and
  composable with `--skills`; it honors `--out <dir>` and `--user` (`~/.claude/`).
- `rdm worktree` command family (`add` / `list` / `remove`) for managing git
  worktrees in your project (code) repo, keyed to plan items. `add <item>`
  creates (or idempotently reuses) a worktree and branch for a phase
  (`<roadmap>/<phase-stem-or-number>`) or task (`task/<slug>`); branches are
  named `phase/<roadmap>/<stem>` or `task/<slug>`, and worktrees live as
  siblings of the repo under `<repo>__worktrees/`. `--base <ref>` chooses the
  branch point (default current HEAD); `--format json` emits the item, branch,
  path, and created flag. `list` shows item/branch/path and a dirty flag.
  `remove <item|path>` deletes a worktree (refusing a dirty tree without
  `--force`), with `--delete-branch` to drop the branch too (refusing unmerged
  commits without `--force`). Commands run against the repo discovered from the
  current directory and refuse to run inside the plan repo. Only rdm-created
  worktrees (tracked via an internal marker) are listed or removable.
- New `rdm-tui` crate: a terminal UI binary (`rdm-tui`) that opens an
  interactive screen listing the projects in your plan repo. It resolves the
  plan repo the same way the CLI does (`RDM_ROOT`, global config `root`, then
  the XDG data dir), shows a hint when no projects exist yet, and quits on `q`,
  `Esc`, or `Ctrl-C` while always restoring the terminal — even on a panic.
  This is the foundation for richer roadmap and task browsing in later
  releases; it is read-only and does not yet open roadmaps or tasks.
- The `rdm-tui` terminal UI now navigates: press `Enter` on a project to open
  its roadmap list (showing each roadmap's status, slug, title, priority, and
  `done/total` phase progress), and `Enter` on a roadmap to open its detail
  view (the roadmap body plus its phases with status badges). `Esc`/`h` go back
  one screen — restoring the previous cursor position — and `Esc`/`h` from the
  project list quits. Statuses are shown as text labels with ASCII symbols so
  they remain distinguishable without color.
- The `rdm-tui` terminal UI now opens a phase to a detail screen: press `Enter`
  on a phase to see a metadata block (status, completion date, short commit SHA,
  tags) above the phase body rendered as terminal markdown — headings, bold/
  italic/strikethrough, lists, code blocks, GFM tables, and block quotes are all
  visually distinct without color. Cycle between phases with `n`/`p` (or the
  arrow keys), and scroll long bodies with `j`/`k`, `PageUp`/`PageDown`, and
  `Ctrl-u`/`Ctrl-d`. `Esc`/`h` returns to the phase list with its cursor intact.
- The `rdm-tui` terminal UI now opens a per-project task list: press `t` from the
  project list to browse a project's tasks in columns (slug, title, status,
  priority, tags), and use `t`/`r` to switch between the task and roadmap lists.
  Quick-filter the list by cycling the status filter with `s`
  (`all`→`open`→`in-progress`→`done`→`wont-fix`) and toggling a tag-filter popup
  with `f` (`space` to toggle tags, `enter` to apply, `esc` to cancel). Press
  `Enter` on a task to open a scrollable detail screen with its metadata (status,
  priority, tags, created/completed dates, short commit SHA) above its markdown
  body; `Esc`/`h` returns to the list with the cursor and filters intact.
- `rdm_core::ops::task::filter_tasks` (and the `TaskFilter`/`task_matches`
  building blocks): a reusable task-filtering op over status, priority, and tags
  (AND), now shared by the CLI's `task list` and the TUI's task browser.
### Changed

- `rdm phase update --difficulty <d>` now auto-derives `--model` from the
  difficulty→tier mapping (`trivial`/`easy` → small, `moderate` → medium,
  `hard` → large) when `--model` is omitted and no model is already set. An
  explicit `--model` / `--clear-model` and any previously set model are
  respected — the derive only fills an empty model.
- Each plan-repo mutation (create/update/delete/promote/archive/split of a
  roadmap, phase, task, or project) now records a **single** git commit that
  bundles the entity change with the regenerated `INDEX.md`, instead of two
  separate commits. `INDEX.md` regeneration is now an inherent part of every
  mutation, so the index can no longer drift out of date. `--no-index` still
  skips regeneration (committing the entity change alone) as before.
- Roadmap aggregate-status computation (the overall `not-started` /
  `in-progress` / `done` derived from a roadmap's phases) now lives in
  `rdm-core` so every interface shares one implementation. No behavior change
  to the server or web UI.
- `rdm-do` (the in-repo Claude Code skill plus the shipped CLI and MCP skill
  templates) now does its work in an isolated git worktree created after marking
  the item in-progress instead of the live checkout. The CLI variants use
  `rdm worktree add <item>`; the MCP variant drives the equivalent
  `rdm_worktree_add` MCP tool (it no longer works in the live checkout). All
  three variants (dogfood, CLI, MCP) also gain two run modes: interactive
  (default — plan, approval gate, review-with-user) and `--auto` non-interactive
  (skips the approval and review gates and finalizes autonomously). For
  unattended Claude Code runs, launch with `--permission-mode auto` (or
  `bypassPermissions` in a sandbox) so file edits and bash/tool calls don't
  block on prompts. The finalize contract is unchanged (commit on the branch,
  set `needs-review`); the branch is left for merge to main.
- The MCP server and REST API no longer emit CLI-specific navigation hints
  (`rdm phase show …`) in `roadmap show` / `phase show` output. These
  `Hint:` / `Prev:` / `Next:` lines now live only in the `rdm` CLI, where the
  output is unchanged. Markdown table separators (`--format markdown` and
  generated `INDEX.md`) now render with fixed-width `---` / `---:` cells; column
  alignment is unchanged.

### Fixed

- The auto-review Stop hook (and the `rdm-review` skill) no longer misfire
  across worktrees: an item finalized to `needs-review` on one branch no longer
  reprompts a session finishing an unrelated branch, where that item's diff
  isn't even checked out. The `needs-review` transition now stamps the
  source-repo HEAD SHA, and `rdm review pending` scopes the prompt to items
  reachable from the current HEAD (unstamped/legacy items still fail open).
- Marking a task `wont-fix` now stamps a `completed` date (and records the
  optional commit SHA), matching the behavior of marking it `done`. Previously
  `wont-fix` tasks were left with no completion date.
- `rdm worktree add` run from inside a linked worktree now creates the new
  worktree as a sibling of the main repo instead of nesting it under the current
  worktree. Discovery resolves the repository's main working tree rather than the
  current working tree's top-level.
- Merge-conflict output now shows roadmap/phase context for conflicted phase
  files. Phase conflicts were previously misclassified as generic ("Other")
  paths because the classifier expected a layout the tool never writes, so the
  conflict listing dropped their roadmap and phase names.

## [0.12.0] - 2026-06-12

### Added

- Dogfood Claude Code Stop hook (`.claude/hooks/rdm-review-on-finalize.sh`)
  that reprompts the agent to run the `rdm-review` skill while any rdm item is
  in `needs-review`. The status is the sentinel — there is no marker file — so
  once review moves the item out of `needs-review` the next stop is allowed,
  and `stop_hook_active` prevents reprompt loops. Wires `.claude/` in this repo
  only; shipping equivalent config from `rdm agent-config` is tracked
  separately.
- `needs-review` and `reviewed` statuses for both phases and tasks, accepted
  everywhere statuses are (CLI `--status` on `create`/`update`/`list`/`search`,
  the REST server status selects and request parsing, the MCP tools, the
  `rdm describe` schema, and the web UI status badges).
  `needs-review` means implementation is finalized and awaiting review;
  `reviewed` means review passed and the item is awaiting merge to main (where
  the existing `Done:` merge hook flips it to `done`). Both are non-terminal,
  so they never stamp a completion date. The intended review lifecycle
  (`in-progress → needs-review → reviewed → done`) is documented in the agent
  instructions; status transitions remain unconstrained.

### Changed

- Removed the unmaintained transitive dependency `proc-macro-error2`
  (RUSTSEC-2026-0173) by building CLI tables with tabled's `Builder` API
  instead of its derive feature (and bumping tabled to 0.21). Table output is
  unchanged.
- `rdm-review` (the in-repo Claude Code skill plus the shipped CLI and MCP
  skill templates) now categorizes findings by size and owns the status
  transition. Small findings (localized, low-risk) are fixed inline and amended
  into the implementation commit; large findings (new modules, cross-cutting)
  are filed as rdm tasks instead of being fixed inline. On a passing review the
  skill sets the item to `reviewed` and writes the `Done:` line (the merge hook
  later flips it to `done`); on substantial rework it returns the item to
  `in-progress` with no `Done:` line.
- `rdm agent-config --skills` now emits a single `rdm-do` skill (CLI and MCP)
  in place of the previous `rdm-implement` and `rdm-tasks` skills, so the
  shipped skill set drops from 5 to 4 (`rdm-roadmap`, `rdm-do`, `rdm-review`,
  `rdm-document`). The merged `rdm-do` skill handles both roadmap phases
  (`<roadmap-slug> [phase-number]`) and tasks (`--task <slug>`), and finalizes
  by transitioning the item to `needs-review` (no `Done:` line); `rdm-review`
  produces the `Done:` line on a passing review.
- The in-repo Claude Code skills `rdm-implement` and `rdm-tasks` are merged
  into a single `rdm-do` skill that handles both roadmap phases
  (`<roadmap-slug> [phase-number]`) and tasks (`--task <slug>`). Finalize no
  longer commits a `Done:` line straight to `done`; instead it commits the
  implementation and transitions the item to `needs-review`, leaving it for
  the `rdm-review` skill to produce the `Done:` line on a passing review.

### Fixed

- `rdm search --status <status>` without `--type` now matches both phases and
  tasks for statuses shared by both kinds (`in-progress`, `needs-review`,
  `reviewed`, `done`, `wont-fix`); previously it silently returned phases only.
  Applies to the CLI, the server's `?status=` filter, and the MCP `search`
  tool's `status` argument.

## [0.11.0] - 2026-06-05

### Added

- `rdm agent-config` now supports the `pi` coding agent platform. Writes to
  `.pi/AGENTS.md` for project-local config or `~/.pi/agent/AGENTS.md` with
  `--user`.
- `rdm agent-config --skills` now supports the `pi` platform, writing skill
  files to `.pi/skills/` (project) or `~/.pi/agent/skills/` (user).
- HTTP server now serves the project logo as an SVG favicon at `/favicon.ico`.
  The favicon is linked in the base template, displayed in browser tabs, and
  sent with a `Cache-Control: public, max-age=86400` header so browsers can
  cache it for a day.
- `--clear-body` flag on `phase update`, `task update`, and `roadmap update`.
  Use it to intentionally empty an existing body (it is mutually exclusive
  with `--body`).
- `clear_body` field on `PATCH /projects/:project/roadmaps/:roadmap`,
  `PATCH /projects/:project/roadmaps/:roadmap/phases/:phase`, and
  `PATCH /projects/:project/tasks/:task` (mirrors the new CLI flag).

### Changed

- `rdm agent-config claude --skills --out <dir>` now writes skill files under
  `<dir>/.claude/skills/rdm-*/SKILL.md` (treating `<dir>` as a project root).
  Previously the files were placed directly under `<dir>/rdm-*/SKILL.md`. The
  `--user` path is unchanged.
- Roadmap detail page now lays out its metadata (status, priority, last
  changed, dependencies, tags) in the same definition-list style as the
  task and phase pages, with badges for status and priority, instead of a
  loose run of inline paragraphs.
- `--body` is now authoritative on `phase`, `task`, and `roadmap`
  create/update: rdm no longer reads stdin when `--body` is provided,
  eliminating a fragile interaction with background and other
  non-interactive runners that could overwrite or mix bodies.
- `rdm agent-config pi --mcp` now exits with an actionable error
  pointing users to `--skills` (or omitting `--mcp` for the AGENTS.md
  integration). Pi has no native MCP support, so the previous behavior
  silently produced unusable output.

### Fixed

- `phase update`, `task update`, and `roadmap update` no longer silently
  overwrite a non-empty body with empty content. Passing an explicit
  `--body ""` against an existing body is now rejected with an actionable
  error; use `--clear-body` to confirm.

## [0.10.3] - 2026-05-15

### Fixed

- npm publish step now runs from inside the extracted package directory
  instead of passing the path as an argument, so npm no longer
  misinterprets the relative path as a GitHub `<owner>/<repo>`
  shorthand and fails with `Permission denied (publickey)`.

## [0.10.2] - 2026-05-15

### Fixed

- npm publish workflow now uses Node 24 instead of Node 22 to avoid the
  broken bundled npm in the 22.22.2 runner toolcache image (missing
  `promise-retry` module), which was causing the `npm install -g
  npm@latest` step to crash and prevent the npm package from being
  published on release.

## [0.10.1] - 2026-05-15

## [0.10.0] - 2026-05-15

### Added

- post-commit and post-merge hooks now write a diagnostic log to
  `<git_dir>/rdm-hook.log` on every invocation, recording entry, branch and
  directive decisions, per-directive apply outcomes, and any errors. The file
  is auto-truncated past 256 KB and lives inside `.git/`, so it is never
  committed. Re-run `rdm hook install --force` to pick up the matching shim
  update that also captures native git/binary errors into the same file.
### Added

- Prebuilt binaries for two additional target platforms —
  `x86_64-apple-darwin` (Intel macOS) and `aarch64-unknown-linux-gnu`
  (ARM64 Linux) — generated by cargo-dist on every release, alongside the
  existing `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu` binaries.
- npm install method: `npx -y @edpaget/rdm mcp` (or `npm install -g
  @edpaget/rdm`) downloads the matching prebuilt rdm binary from the
  GitHub Release on install. Generated via the cargo-dist npm installer
  and published from CI on each release tag via
  [npm trusted publishing (OIDC)](https://docs.npmjs.com/trusted-publishers/),
  so no long-lived `NPM_TOKEN` secret is needed. Covers macOS arm64/x64
  and Linux arm64/x64.
- MCP Registry metadata at `io.github.edpaget/rdm` — `server.json`
  committed at the repo root, and the npm publish workflow now injects
  `mcpName: io.github.edpaget/rdm` into every published `package.json`
  so the MCP Registry can verify ownership. README adds Claude Code
  (`claude mcp add rdm -- npx -y @edpaget/rdm mcp`) and Cursor install
  snippets.

## [0.9.0] - 2026-05-15

### Added

- Revision-scoped reads on the storage layer: `Store::head_sha` and
  `Store::fetch_body_at(path, sha)` let callers read a target's body at a
  specific git revision. Backed by `git show` in the git store and a
  snapshot map (synthetic `mem-N` SHAs) in the memory store. Surfaces
  typed errors for unknown SHAs, paths missing at a SHA, and backends with
  no notion of history.
- `--at <sha>` flag on `rdm roadmap show`, `rdm phase show`, and
  `rdm task show` reads the body as it was at the given git revision while
  keeping current metadata. The same capability is exposed as the `?at=<sha>`
  query parameter on the matching `GET /projects/...` detail routes (HTML,
  HAL+JSON, Problem+JSON 404 on unknown/missing-at-revision SHAs). Text and
  Markdown output prepend a `Revision: <sha>` line; HAL+JSON includes a
  `revision` field; HTML detail pages render an `aria-live` "Viewing
  revision …" badge near the title.
- A small embedded JavaScript client (`/static/edit.js`) wired into every
  rdm-server page that intercepts `<form data-rdm-edit>` submissions, PATCHes
  the resource as JSON, reloads on success, and surfaces server validation
  errors inline.
- Inline status editor on the phase- and task-detail HTML pages: a `<select>`
  next to the status badge submits a `PATCH` (via `/static/edit.js`) and
  reloads the page with the new status. Phases include `wont-fix`; tasks
  include all four statuses.
- Inline body editor on roadmap-, phase-, and task-detail HTML pages: a
  collapsible `<details>` block exposes the raw markdown in a `<textarea>`
  and PATCHes the resource (via `/static/edit.js`) on submit. Clearing the
  textarea and saving is supported and round-trips. The rendered HTML body
  remains the default read view.
- Inline tag editor on roadmap-, phase-, and task-detail HTML pages: a
  collapsible `<details>` block exposes the current tags as a
  comma-separated `<input>` with "Save tags" and "Clear tags" buttons;
  submits PATCH the resource (via `/static/edit.js`) and reload.
  Whitespace, empty entries, and duplicates are normalized client-side.
  The phase detail page now also shows tags in the read view (parity with
  task/roadmap).
- Phase status `wont-fix`, treated like `done` for roadmap completion.
  Agent-facing surface area (`Describe` schema, agent-config instruction
  templates, and the CLI's combined-status error message) now lists
  `wont-fix` as a valid phase status and documents the
  `not-started`/`in-progress` → `wont-fix` transitions.

### Changed

- Quick-filter chips render right-aligned on the breadcrumb row as a
  horizontal group with vertical separators on desktop, and stack below
  the breadcrumb on narrow screens. The same placement is used on the
  roadmap list, roadmap detail, and task list pages.
- HTML pages now load their stylesheet from `/static/styles.css` instead
  of an inline `<style>` block, making each rendered page significantly
  smaller and allowing the browser to cache the stylesheet across
  navigations.

### Fixed

- Roadmap, phase, and task detail pages now render GFM pipe tables (and
  strikethrough, task lists, and GitHub-style `[!NOTE]` callouts) as proper
  HTML instead of passing the source syntax through as literal text.

## [0.8.0] - 2026-04-27

### Added

- Tags on roadmaps and phases. `--tags <csv>` on `roadmap create`, `roadmap
  update`, `phase create`, and `phase update` sets/replaces tags. Tags appear
  in `roadmap show`, `phase show`, and JSON output. Promoting a task
  preserves its tags onto the seed phase.
- `rdm search --tag <name>` filters results to items carrying the given tag.
  The flag is repeatable (`--tag bug --tag ui`) and ANDs together — an item
  must carry every listed tag to match. Items with no tags are excluded by
  any non-empty tag filter. Combine with `--type`, `--status`, etc., or use
  `--tag` with an empty query (`rdm search "" --tag bug`) to list every
  item carrying the tag. JSON results include a `tags` field.
- HTTP server tag filtering for roadmaps and phases:
  `GET /projects/<p>/roadmaps?tag=<t>` and the new
  `GET /projects/<p>/roadmaps/<r>/phases?tag=<t>` endpoint return only items
  with the given tag. The roadmap detail page also honors `?tag=<t>` to
  filter the embedded phases section. JSON responses include a `tags` field
  on roadmap and phase summaries/details. `POST` and `PATCH` bodies for
  roadmaps and phases now accept `tags: [...]` (and `clear_tags: true` on
  PATCH) to set, replace, or clear tags.
- `[server.quick_filters]` in `rdm.toml` defines named tag presets that
  render as clickable chips on the roadmap, phase, and task list HTML
  pages. Each chip links to the same page with `?tag=<value>`; the active
  chip is highlighted and an "All" link clears the filter. Override per-run
  via `RDM_SERVER_QUICK_FILTERS="Bugs:bug,UI:ui"` (env) or
  `rdm serve --quick-filter Bugs:bug --quick-filter UI:ui` (repeatable CLI
  flag). CLI flags > env > toml; higher-precedence sources fully replace
  lower ones rather than merging.
- MCP server tag support. `rdm_roadmap_create` and `rdm_phase_create` now
  accept a `tags` array; `rdm_roadmap_update` and `rdm_phase_update`
  accept `tags` (replace) and `clear_tags: true` (remove all). The
  `rdm_roadmap_list` and `rdm_phase_list` tools accept an optional `tag`
  filter, and `rdm_search` accepts a `tags` array (AND semantics) matching
  the CLI `--tag` flag.

### Changed

- `rdm agent-config` instructions (CLI and MCP variants) now demonstrate
  tagging: `--tags`/`tags: [...]` on create/update, `--tag`/`tag: "..."`
  on list, and the `--tag`/`tags: [...]` filter on search. Includes a
  short tagging convention note (lowercase kebab-case; check existing
  tags before inventing one). The `rdm-tasks` and `rdm-roadmap` skills
  (and their embedded templates) inherit the same examples.

## [0.7.1] - 2026-04-24

### Fixed

- `rdm hook post-merge` / `post-commit` no longer panic when a commit message contains a line starting with a multi-byte UTF-8 character (e.g. an em dash). The `Done:` prefix check now operates on bytes instead of slicing the string at a non-char-boundary.

## [0.7.0] - 2026-04-20

### Added

- Claude Code web sandbox template under `templates/claude-code-web/`: a `SessionStart` hook script, a `.claude/settings.json` snippet, and a `devcontainer.json` fragment that together install rdm and bootstrap a plan repo on session start. Drop them into a source repo with `scripts/install-claude-code-web-template.sh <target>` (idempotent; prompts before overwriting differing files). Full setup in `docs/claude-code-web.md`.
- `rdm bootstrap --token <token>` (also `RDM_PLAN_REPO_TOKEN` env) injects an access token into HTTPS clone URLs for private plan repos. SSH URLs are cloned as-is with a warning; plain `http://` URLs with a token are rejected. The token is never echoed to stdout or stderr, including on clone failures.
- `rdm bootstrap doctor` subcommand diagnoses sandbox readiness: rdm on PATH, configured plan-repo root, plan-repo URL, token presence, and — for GitHub HTTPS URLs — token scopes via `GET /repos/:owner/:repo`. Exits non-zero on critical failures so CI can gate on it.
- `docs/claude-code-web.md` now has a "Credentials" section covering fine-grained PATs (minimum scopes) and SSH deploy keys.
- `scripts/verify-claude-code-web-loop.sh` — hermetic end-to-end regression harness for the Claude Code web sandbox loop. Uses temp dirs and bare clones in place of GitHub; confirms the template, bootstrap, and source-repo `Done:` → plan-repo phase update all work together. Exits non-zero on any regression.

## [0.6.2] - 2026-04-12
### Added

- `rdm bootstrap --plan-repo <url> [--path <dir>] [--branch <name>] [--init]` clones a plan repo into a target directory (defaulting to `$XDG_DATA_HOME/rdm/plan-repo`) and fast-forwards it on subsequent runs. Designed for Claude Code web session-start hooks and other sandbox bootstrap scripts that need an idempotent "get me a plan repo" command.
- `install.sh` at repo root: `curl -fsSL https://github.com/edpaget/rdm/releases/latest/download/install.sh | sh` downloads a prebuilt rdm binary for the current platform. Supports `--version <tag>` to pin a specific release and `--dir <path>` to override the install location. Wraps the cargo-dist shell installer, which handles OS/arch detection and sha256 verification.
- CI workflow `install-test.yml` exercises `install.sh` on `ubuntu-latest` and `macos-latest` whenever `install.sh` changes.
- CI workflow `attach-install-sh.yml` attaches `install.sh` to each GitHub Release so the stable `releases/latest/download/install.sh` URL always resolves to the tagged version of the wrapper.

### Changed

- Upgraded rmcp dependency from 0.16 to 1.4
- `GitStore::clone_remote` now takes an optional `branch: Option<&str>` argument to clone a specific branch via `git clone --branch`
- Releases now publish an `x86_64-unknown-linux-gnu` tarball and a cargo-dist `rdm-cli-installer.sh` alongside the existing `aarch64-apple-darwin` tarball and Homebrew formula.

## [0.6.1] - 2026-03-31

## [0.6.0] - 2026-03-31

### Added

- Roadmap priority support in REST API: list/detail responses include priority, create accepts optional priority, new PATCH endpoint for updating priority, `?sort=priority` and `?priority=<level>` query params on list
- Roadmap priority support in MCP tools: `rdm_roadmap_create` accepts optional priority, `rdm_roadmap_list` supports sort and priority filter, new `rdm_roadmap_update` tool for setting/clearing priority and body
- Roadmap priority badges in HTML views: list page shows a Priority column and detail page displays priority next to status

## [0.5.0] - 2026-03-26

### Added

- `rdm_create_project` MCP tool to create new projects from within MCP clients
- Search results are now capped by relevance score, filtering out low-quality matches
- Optional `priority` field on roadmaps (`low`, `medium`, `high`, `critical`) — reuses the existing priority model from tasks
- `rdm roadmap create --priority <level>` and `rdm roadmap update` command for setting/clearing priority via CLI
- `rdm roadmap list --sort priority` sorts roadmaps by priority descending; `--priority <level>` filters by priority level
- `rdm roadmap show` displays priority when set

### Fixed

- `default_branch` is now recognized as a valid config key for `rdm config get` and `rdm config set`
- MCP server logs errors when store construction silently falls back instead of swallowing them

## [0.4.0] - 2026-03-24
### Added

- `rdm agent-config --user` writes agent config to the user-level config directory (e.g. `~/.claude/`) instead of a project directory, enabling global agent integration

## [0.3.1] - 2026-03-21

### Added

- `rdm agent-config --mcp` now generates MCP-oriented agent instructions referencing MCP tool names instead of CLI commands
- `rdm agent-config --mcp --skills` generates MCP-aware Claude Code skills that use `mcp__rdm__*` tools in `allowed-tools`
- When `--mcp --out` is used, `.mcp.json` is written alongside the instructions or skills
- MCP agent instructions include a Searching section with `rdm_search` tool

### Changed

- `--mcp` flag is no longer mutually exclusive with `--skills`; it is now a modifier that switches output to MCP tool references
- Restructured README to lead with installation and quick start, added "Core Workflow: Plan, Implement, Done" section showcasing the plan-implement-done cycle, and moved reference material (architecture, REST API endpoints) to dedicated docs

## [0.3.0] - 2026-03-21

### Added

- `rdm hook post-commit` subcommand: parses `Done:` directives from HEAD on the default branch, enabling automatic phase/task completion for fast-forward merges
- `rdm hook install` now installs both `post-merge` and `post-commit` hooks
- `rdm hook uninstall` now removes both hooks
- `default_branch` config key in both repo (`rdm.toml`) and global config — sets the branch name used by the post-commit hook (defaults to `main`)
- `current_branch_at()` public function in `rdm-store-git` for querying the current branch name
- `rdm_init` MCP tool to initialize a plan repo from within an MCP client (e.g. Cursor); accepts an optional `default_project` parameter to create a project during init
- `auto_init` global config option — when `true`, the MCP server automatically initializes the plan repo on first tool call if not already set up
- Improved MCP error messages for uninitialized repos: errors now mention the `rdm_init` tool instead of the CLI `rdm init` command

## [0.2.0] - 2026-03-20

### Added

- `rdm init --remote <url>` to clone an existing shared plan repo instead of creating an empty one; sets `remote.default = "origin"` and validates the cloned repo has `rdm.toml`
- `GitStore::clone_remote(url, root)` static constructor for cloning remote git repositories
- `rdm init --default-project <name>` flag to set `default_project` in repo config and create the project directory
- `rdm init --default-format <fmt>` flag to set `default_format` in global config
- `rdm init` with `--stage` persists `stage = true` to repo config
- `rdm init` now creates parent directories recursively, creates the global config file, and prints a summary with paths, settings, and next steps
- `PlanRepo::init_with_config()` in rdm-core for initializing with a custom `Config`

- `rdm config get <key>` command to view a config value with its source (CLI flag, env var, repo config, global config, or default)
- `rdm config set <key> <value> [--global]` command to set config values in repo or global config with validation
- `rdm config list` command to display all known config keys with resolved values and sources
- `default_format` config key in both repo (`rdm.toml`) and global config — sets the default output format (human, json, table, markdown)
- Format resolution chain: `--format` flag > `RDM_FORMAT` env var > `default_format` in config > `human`
- `InvalidConfigValue` error variant in rdm-core with actionable error messages
- `ConfigSource` and `ResolvedValue<T>` types in rdm-core for tracking where config values come from
- Config validation: invalid `default_format` values are rejected at parse time with clear error messages

### Changed

- `--format` flag no longer defaults to `human` at the clap level; the default is now resolved through the config hierarchy, allowing `default_format` in config files to take effect

### Fixed

- `--root` and `RDM_ROOT` now expand `~` to the home directory and resolve `.`/`..` segments, fixing silent failures when paths are set in config files like `.mise.toml` where the shell doesn't perform tilde expansion

### Added

- `Done: task/<slug>` directive support in post-merge hook — tasks can now be marked done via commit messages, just like phases
- `commit` and `completed` fields on the Task model — automatically set when a task transitions to done
- `--commit` flag on `rdm task update` for manually associating a commit SHA with a task

- XDG-compliant default paths: `rdm` now works out of the box without `RDM_ROOT` by resolving a plan repo root from `~/.config/rdm/config.toml` (global config) or `$XDG_DATA_HOME/rdm` (default data dir)
- `GlobalConfig` struct in rdm-core for parsing global config files with `root`, `default_project`, `stage`, and `remote` fields
- Config merging: CLI flags > env vars > repo config (`rdm.toml`) > global config (`~/.config/rdm/config.toml`) for project, staging, and remote resolution
- `rdm-review` skill for independent post-implementation review with parallel AC compliance and code quality agents
- `skill_review()` generator function in `rdm-core::agent_config` for generating the review skill via `rdm agent-config --skills`
- `rdm-document` Claude Code skill for generating user documentation from completed roadmaps using phase descriptions and commit SHAs
- `rdm agent-config --skills` now generates the `rdm-document` skill alongside the existing three
- `Done:` commit message convention documented in generated agent configs, `rdm-implement` and `rdm-tasks` skills
- `rdm hook install` / `rdm hook uninstall` to manage the post-merge git hook in the plan repo
- `rdm hook post-merge` subcommand: parses `Done: roadmap/phase` directives from the HEAD commit and marks matching phases done with the commit SHA
- `update_phase` is now idempotent for Done→Done transitions: re-marking a done phase with a new commit SHA updates the SHA while preserving the completed date; omitting `--commit` is a safe no-op
- `HeadCommitInfo`, `head_commit_info()`, `git_dir()`, and `default_branch_name()` on `GitStore`
- `rdm_core::hook` module with `DoneDirective` and `parse_done_directives()` for parsing `Done:` directives from commit messages

### Removed

- `.githooks/post-merge` bash script (replaced by `rdm hook` subcommands)
- `--commit <sha>` flag on `rdm phase update` to associate a git commit SHA with phase completion (requires `--status done`)
- `commit` field in phase frontmatter, phase detail display, and JSON output

### Added

- Merge conflict detection during `rdm remote pull` with rdm-aware item context (roadmap, phase, task classification)
- `rdm conflicts` command to list unresolved merge conflicts with item context
- `rdm resolve <file>` command to mark conflicts resolved and auto-complete merge with INDEX.md regeneration
- `rdm discard --force` now aborts an in-progress merge before discarding changes
- `rdm status` shows merge-in-progress state with conflict count
- `MergeConflictResult`, `PullOutcome`, `ResolveResult` structs and `git_list_unmerged`, `git_is_merge_in_progress`, `git_merge_abort`, `git_resolve_conflict` methods on `GitStore`
- `MergeConflict`, `NoMergeInProgress`, `NotConflicted` error variants in rdm-core
- `classify_path` function and `ConflictItem`/`ConflictItemKind` types in new `rdm-core::conflict` module

### Changed

- `rdm remote pull` now attempts a real merge when branches have diverged instead of rejecting with `BranchesDiverged`; non-conflicting concurrent edits merge cleanly

- Top-level `INDEX.md` now shows a lightweight summary table linking to each project's `INDEX.md` instead of inlining all project details

### Added

- `rdm remote push [name]` command to push local commits to a remote (supports `--force`)
- `rdm remote pull [name]` command to fetch and fast-forward merge from a remote, with automatic INDEX.md regeneration
- `PushResult`, `PullResult` structs and `git_push`/`git_pull` methods on `GitStore`
- `PushRejected` and `BranchesDiverged` error variants with actionable messages
- `rdm remote add <name> <url>` command to register a git remote on the plan repo
- `rdm remote remove <name>` command to remove a git remote
- `rdm remote list` command to display all configured remotes with their URLs
- `rdm remote fetch [name]` command to fetch from a git remote (defaults to `remote.default` in `rdm.toml`)
- `rdm status --fetch` flag to fetch from the default remote before showing sync status
- Sync status display on `rdm status` showing ahead/behind commit counts relative to the default remote's tracking branch
- `SyncStatus` struct and `git_fetch`/`git_sync_status` methods on `GitStore` for programmatic fetch and ahead/behind detection
- `RemoteInfo` struct and `git_remote_add/remove/list` methods on `GitStore` for programmatic remote management
- `RemoteConfig` struct in `rdm-core::config` with `[remote]` section support in `rdm.toml`
- `RemoteNotFound` and `DuplicateRemote` error variants in rdm-core
- `format_top_level_index` function in `rdm-core::display` for the new summary-style root index
- Per-project `INDEX.md` files at `projects/<name>/INDEX.md` with relative links, generated alongside the root index
- `format_project_index` function in `rdm-core::display` for standalone per-project index rendering
- `PlanRepo::generate_project_index` method and `project_index_path` path builder in `rdm-core`
- Web UI hides completed roadmaps by default; toggle link (`?show_completed=true`) reveals them
- `rdm tree` command — hierarchical overview of a project's roadmaps, phases, and tasks with statuses (human, JSON, and Markdown formats)
- `rdm-core::tree` module with `TreeNode` types, `build_tree()`, and formatting functions
- Navigation hints in `roadmap show` output — shows how to drill into individual phases
- Prev/next phase navigation in `phase show` output — human and Markdown formats show commands for adjacent phases; JSON includes `prev_phase`/`next_phase` fields
- `rdm describe` command for model introspection — lists entity types or shows fields for a specific entity (project, roadmap, phase, task)
- `rdm-core::describe` module with `Describe` trait, `EntityInfo`/`FieldInfo` types, and formatting functions
- End-to-end agent workflow integration tests validating the full project → roadmap → phase → body discovery path, JSON parity, schema coverage, and programmatic navigation
- Drift tests that compare serde keys against `Describe` field names to catch struct/describe mismatches at compile time
- `project show` command with `--format human/json/markdown` support
- `--format json` support on all read commands: `roadmap list/show`, `phase list/show`, `task list/show`, `project list/show`, `search`, and top-level `list`
- `rdm-core::json` module with serializable JSON output structs (`RoadmapJson`, `PhaseJson`, `TaskJson`, `ProjectJson`, `SearchResultJson`, and summary variants) for stable machine-readable output

### Changed

- `roadmap show --format json` now nests phase summaries (without body) instead of full phase objects; use `phase show --format json` for full phase content
- `search --format json` now outputs via `SearchResultJson` types from the `json` module for a consistent contract
- `--mcp` flag on `rdm agent-config` to generate `.mcp.json` configuration for MCP-aware clients
- `generate_mcp_config` function in `rdm-core::agent_config` for programmatic MCP config generation
- End-to-end MCP workflow integration test covering the full agent lifecycle
- MCP Server section in README with tool table, config generation, and usage instructions
- `--format markdown` option for clean Markdown output on list, show, and search commands
- `--format table` option for pretty terminal tables on list and search commands (powered by `tabled` crate)
- Global `--format` flag on all read commands (defaults to `human`; `text` accepted as alias for backward compatibility)
- 6 mutation MCP tools: `rdm_roadmap_create`, `rdm_phase_create`, `rdm_phase_update`, `rdm_task_create`, `rdm_task_update`, `rdm_task_promote`
- 8 read-only MCP tools: `rdm_project_list`, `rdm_roadmap_list`, `rdm_roadmap_show`, `rdm_phase_list`, `rdm_phase_show`, `rdm_task_list`, `rdm_task_show`, `rdm_search`
- `rdm roadmap archive <slug>` command with `--force` flag to archive completed roadmaps
- `rdm roadmap list --archived` flag to show archived roadmaps
- `rdm roadmap unarchive <slug>` command to restore archived roadmaps to active status
- `RoadmapHasIncompletePhases` error variant in rdm-core for archive validation
- `rdm roadmap split <slug> --phases <stems-or-numbers>... --into <new-slug> --title "Title"` command to extract selected phases from an existing roadmap into a new one, with automatic renumbering and optional `--depends-on` flag
- `PlanRepo::split_roadmap` method in rdm-core for programmatic roadmap splitting
- `InvalidPhaseSelection` error variant in rdm-core for phase selection validation
- Dark mode support for the web UI with toggle button and system-preference detection
- Theme preference persists to `localStorage` across sessions
- Computed overall status badge (done / in-progress / not-started) on roadmap list and detail pages
- Last-changed timestamp on roadmap list and detail pages, derived from file modification times
- `--stage` global flag and `RDM_STAGE` env var for deferred git commits — files are written to disk but the git commit is skipped until explicitly requested
- `rdm status` command to show uncommitted changes in the plan repo
- `rdm commit -m "message"` command for explicit git commits (auto-generates message if `-m` is omitted)
- `rdm discard --force` command to reset working directory to HEAD state
- `stage` option in `rdm.toml` for persistent staging mode
- `staging_mode` on `GitStore` with `git_commit()`, `git_status()`, and `git_discard()` public methods
- `FileChange` enum and `FileStatus` struct in `rdm-store-git` for working directory status reporting
- Uncommitted changes hint on read-only commands (list, show, search) when staging mode is active
- `rdm-store-git` crate — git-backed Store with automatic commits via gitoxide; every `commit()` builds a tree from the working directory and creates a git commit with an auto-generated message
- `git` feature flag on `rdm-cli` (default-on) — enables `GitStore` for automatic git commits on all plan repo mutations
- `Error::Git(String)` variant in rdm-core for git-specific errors
- `rdm-store-fs` crate: filesystem-backed `Store` with in-memory staging — writes buffer in memory, `commit()` flushes to disk using write-to-temp + rename for best-effort atomicity, `discard()` drops the buffer
- `PlanRepo` mutation methods now auto-commit staged changes, so callers don't need explicit `commit()` calls
- `rdm mcp` subcommand: stdio MCP server (scaffold, no tools yet)
- `mcp` feature flag in rdm-cli (default-enabled)

### Changed

- Refactored all inline CSS colors in `base.html` to use CSS custom properties
- Bump `headers-accept` from 0.1 to 0.3
- Bump `mediatype` from 0.19 to 0.21

## [0.1.1] - 2026-03-18

### Added

- Homebrew tap (`edpaget/homebrew-rdm`) with auto-updated formula on release via cargo-dist
- `sign-release.yml` workflow: Sigstore cosign keyless signing of release artifacts with verification instructions appended to GitHub Release notes
- `prepare-release.yml` workflow: one-click version bump, changelog update, commit, tag, and push via `workflow_dispatch`
- cargo-dist configuration for automated binary releases (`rdm` binary for `aarch64-apple-darwin`)
- GitHub Actions release workflow (`.github/workflows/release.yml`) triggered by version tags
- `[profile.dist]` with thin LTO for optimized release builds

### Changed

- Workspace version centralized in root `Cargo.toml`; all crates now use `version.workspace = true`
- Rust version bumped from 1.87 to 1.94
- `repository` field added to workspace package metadata

### Changed

- `FsStore` moved from `rdm-core::store::FsStore` to `rdm_store_fs::FsStore`; import path updated in `rdm-cli` and `rdm-server`

- `rdm phase update` no longer requires `--status`; omitting it preserves the existing status, enabling content-only updates
- `PlanRepo::update_phase` now accepts `Option<PhaseStatus>` instead of `PhaseStatus`
- Server `PATCH /phases/:phase` endpoint accepts optional `status` field in request body

### Added

- `rdm roadmap delete <slug> --force` command to delete a roadmap and all its phases, with automatic cleanup of dependency references from other roadmaps
- `PlanRepo::delete_roadmap` method in rdm-core for programmatic roadmap deletion
- `rdm-implement` and `rdm-tasks` skills now use plan mode (`EnterPlanMode`/`ExitPlanMode`) for a deliberate plan-then-execute workflow with explicit user approval before finalizing
- Generated skills from `rdm agent-config --skills` include the same plan mode workflow
- `rdm roadmap depend <slug> --on <other>` to add a dependency between roadmaps
- `rdm roadmap undepend <slug> --on <other>` to remove a dependency
- `rdm roadmap deps` to display the dependency graph for all roadmaps in a project
- Circular dependency detection rejects cycles with a clear error message
- `CyclicDependency` error variant in rdm-core for dependency cycle detection
- `add_dependency`, `remove_dependency`, and `dependency_graph` methods on `PlanRepo`
- `format_dependency_graph` display function in rdm-core
- `--skills` flag on `rdm agent-config claude` to generate Claude Code skill files (`rdm-roadmap`, `rdm-implement`, `rdm-tasks`) as reusable slash commands
- `rdm-core::agent_config::SkillFile`, `SkillOptions`, and `generate_skills` public API for skill generation
- `rdm agent-config` command to generate AI agent instruction files for Claude Code, Cursor, GitHub Copilot, and AGENTS.md
- Supports `--project` to embed project name in examples and `--out` to write to platform-conventional file paths
- `rdm-core::agent_config` module with `Platform` enum, `AgentConfigOptions`, and `generate_agent_config` function
- "Planning workflow" section in agent config output teaching agents when and how to use rdm commands
- "Status transitions" section documenting valid phase and task status transitions
- `--principles-file` flag on `rdm agent-config` to reference a project principles file in generated instructions
- CLAUDE.md "Searching the plan" subsection documenting `rdm search` usage for AI agents
- `rdm search <query>` CLI command with fuzzy matching across roadmaps, phases, and tasks
- Search flags: `--type` (roadmap|phase|task), `--status`, `--project`, `--limit`, `--format` (text|json)
- Text output displays ranked table with type, title, identifier, and snippet columns
- JSON output (`--format json`) for agent/programmatic consumption
- `format_search_results()` display function in rdm-core for text table formatting
- `Serialize` derives on `SearchResult` and `ItemKind` for JSON serialization
- `search` module in rdm-core: fuzzy search across roadmaps, phases, and tasks by title and body content using `nucleo-matcher`
- `SearchFilter` for narrowing results by item kind, project, or status
- `SearchResult` with kind, identifier, project, title, snippet, and score
- `rdm serve` command with `--port`, `--bind`, and `--root` options
- Graceful shutdown on SIGINT/SIGTERM for `rdm serve` and `rdm-server` binary
- `server` feature flag on `rdm-cli` (enabled by default; disable with `--no-default-features`)
- Integration tests for all server endpoints using reqwest against real TCP server
- Accessibility smoke tests verifying WCAG landmark structure, heading hierarchy, and ARIA attributes
- POST endpoints for creating projects, roadmaps, phases, and tasks (201 Created + Location header)
- PATCH endpoints for updating phase status and task fields (status, priority, tags, body)
- POST endpoint for promoting tasks to roadmaps (`/projects/{project}/tasks/{task}/promote`)
- Automatic index regeneration after all write operations
- Content negotiation for write responses: HAL+JSON returns resource, HTML returns 303 See Other redirect
- 422 Unprocessable Content for invalid request bodies (RFC 9457 Problem Details format)
- `hal_created_response` and `see_other_response` helpers in `rdm-server::extract`
- `validation_error` and `json_rejection_response` helpers in `rdm-server::error`
- HTML rendering for all endpoints with content negotiation: browsers get accessible HTML pages, API clients get HAL+JSON
- WCAG 2.1 AA accessibility: skip-to-content link, breadcrumb navigation with `aria-label` and `aria-current`, proper `<th scope>`, status conveyed by text (not color alone), focus outlines, sufficient color contrast
- Markdown-to-HTML rendering for phase and task body content using pulldown-cmark (raw HTML stripped)
- Format-aware error pages: HTML requests get styled error pages, HAL+JSON requests get RFC 9457 Problem Details
- Askama compile-time templates for all pages: index, roadmaps, roadmap detail, phase detail, task list, task detail, error
- Read-only HAL+JSON endpoints: `GET /` (root with project links), `GET /projects`, `GET /projects/:project/roadmaps`, `GET /projects/:project/roadmaps/:roadmap` (with embedded phases), `GET /projects/:project/roadmaps/:roadmap/phases/:phase` (with prev/next sibling links), `GET /projects/:project/tasks` (with `?status=`, `?priority=`, `?tag=` filters), `GET /projects/:project/tasks/:task`
- `load_project()` method on `PlanRepo` for loading project documents
- HAL+JSON response helpers (`require_hal_json`, `hal_response`) in `rdm-server::extract`
- Server foundation: `rdm-server` binary with axum, health check endpoint (`GET /healthz`), and shared `AppState`
- HAL (Hypertext Application Language) response types in `rdm-core`: `HalLink` and `HalResource<T>` with builder API
- RFC 9457 Problem Details type in `rdm-core` with mappings from all `rdm-core::Error` variants
- Content negotiation extractor parsing `Accept` header for `application/hal+json` and `text/html` (defaults to HTML)
- `AppError` wrapper in `rdm-server` converting core errors to Problem Details HTTP responses
- `phase remove` command to delete a phase from a roadmap (accepts stem or number)
- Interactive `$EDITOR` fallback when no `--body` or stdin is provided (checks `$VISUAL`, then `$EDITOR`, then `vi`)
- `--no-edit` flag on all `create` and `update` commands to suppress interactive editor
- `--body` flag on all `create` and `update` commands for roadmaps, phases, and tasks
- Piped stdin support: body content can be provided via stdin (e.g., `cat notes.md | rdm task create ...`)
- `rdm roadmap show` now displays document body content after the phase table
- `--no-body` flag on `roadmap show`, `phase show`, and `task show` to suppress body output
- `RDM_PROJECT` environment variable for session-level default project (resolution order: `--project` flag > `RDM_PROJECT` env var > `default_project` in `rdm.toml`)
- Body parameter on core create and update functions for roadmaps, phases, and tasks
- `rdm roadmap list --project P` command to list all roadmaps with phase progress
- `rdm index` command to generate `INDEX.md` from current repo state
- `PlanRepo::generate_index` in rdm-core for full index generation (projects, roadmaps with progress, tasks sorted by priority)
- `format_index` display function with `ProjectIndex` and `RoadmapIndexEntry` structs
- `--no-index` global flag to suppress automatic INDEX.md regeneration after mutations
- Auto-regenerate INDEX.md after all mutation commands (project/roadmap/phase/task create, phase/task update, promote)
- `Ord`/`PartialOrd` derive on `Priority` enum (Low < Medium < High < Critical)
- Integration tests for index generation, idempotency, sorting, dependency graphs, auto-index, and `--no-index`

### Removed

- `require_hal_json()` guard — all endpoints now support both HTML and HAL+JSON via content negotiation

### Changed

- `load_roadmap` and `load_task` now return `RoadmapNotFound`/`TaskNotFound` (404) instead of `Io` error (500) when the resource file does not exist
- `task list --status` now uses `TaskStatusFilter` enum for proper clap validation instead of raw string
- `promote` preserves task metadata (priority, created date, tags) in the roadmap body
- `list_tasks` returns `ProjectNotFound` for nonexistent projects instead of an empty list

### Added

- `TaskStatusFilter` type with `Display`/`FromStr` for type-safe status filtering (accepts `all` or any `TaskStatus`)
- `rdm task create`, `rdm task show`, `rdm task update`, and `rdm task list` CLI commands
- `rdm promote` command to convert a task into a roadmap with an initial phase
- `task list` defaults to showing `open` + `in-progress` tasks; `--status all` shows everything
- `task list` supports `--status`, `--priority`, and `--tag` filters
- `PlanRepo::create_task`, `list_tasks`, `update_task`, `promote_task` in rdm-core
- `Display` and `FromStr` impls for `TaskStatus` and `Priority` (enables CLI arg parsing via clap)
- `format_task_detail` and `format_task_list` display functions in rdm-core
- `TaskNotFound` error variant in rdm-core
- Integration tests for all task CLI commands and promote
- `rdm phase list` command to show phases in a roadmap with number, title, status, and stem
- Phase commands (`phase show`, `phase update`) accept phase number as alternative to stem
- `rdm project create` and `rdm project list` CLI commands
- `rdm roadmap create` and `rdm roadmap show` CLI commands
- `rdm phase create`, `rdm phase show`, and `rdm phase update` CLI commands
- `rdm list` command with `--project` and `--all` flags for roadmap progress summaries
- Project resolution: `--project` flag > `default_project` in `rdm.toml` > actionable error
- `PlanRepo::create_project`, `list_projects` for project management
- `PlanRepo::create_roadmap`, `list_roadmaps` for roadmap management
- `PlanRepo::create_phase`, `list_phases`, `update_phase` for phase management
- Auto-numbering for phases (next available number) with explicit `--number` override
- Auto-set `completed` date when phase status transitions to `Done`; auto-clear on non-`Done`
- `Display` and `FromStr` impls for `PhaseStatus` (enables `--status` CLI arg via clap)
- `rdm-core::display` module with `format_roadmap_summary`, `format_phase_detail`, `format_roadmap_list`
- Error variants: `RoadmapNotFound`, `PhaseNotFound`, `DuplicateSlug`, `ProjectNotSpecified`
- Integration tests for all new CLI commands (`cli_project`, `cli_roadmap`, `cli_phase`, `cli_list`, `cli_project_resolution`)
- Cargo workspace with `rdm-core`, `rdm-cli`, and `rdm-server` crates
- Data model types: `PhaseStatus`, `TaskStatus`, `Priority`, `Phase`, `Task`, `Roadmap`, `Project`
- Markdown frontmatter parsing and rendering (`split_frontmatter`, `join_frontmatter`)
- Generic `Document<T>` wrapper with `parse()` and `render()` methods
- Plan repo configuration (`Config` struct, `rdm.toml` parsing)
- `PlanRepo` with path builders, load/write operations for roadmaps, phases, and tasks
- `PlanRepo::load_config` to read and parse `rdm.toml` from an opened repo
- `PlanRepo::init` to initialize a new plan repo with `rdm.toml`, `projects/`, and `INDEX.md`
- `rdm init` CLI command with `--root` flag and `RDM_ROOT` env var support
- Hand-written error types in `rdm-core` with `Display`/`Error` impls
- `rdm-server` stub binary

### Changed

- `create_project` now returns `Document<Project>` for consistency with other create methods
- `Config::to_toml` now returns `crate::error::Result` instead of leaking `toml::ser::Error`

### Fixed

- `Config::from_toml` now returns `crate::error::Error` instead of leaking `toml::de::Error`
- `rdm list` now propagates phase-loading errors instead of silently swallowing them
- CLI integration tests use `tempfile::TempDir` instead of `.tmp/` in project root
