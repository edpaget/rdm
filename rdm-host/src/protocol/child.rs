//! The child side of the executable transport: run any [`Extension`] over
//! a reader and a writer, answering the host's requests and forwarding the
//! extension's [`Host`] calls back over the same pipe.

use std::cell::{OnceCell, RefCell};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use rdm_kernel::Doc;
use rdm_kernel::edge::Edge;
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::query::{DocQuery, ListedDoc};
use rdm_kernel::source::{LinkedWorktree, SourceEntry, SourceHistory, SourceListing};
use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::tags::TagUse;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::methods::{
    CallParams, ContributedParams, DeleteParams, DeletePathParams, EdgesParams, EventParams,
    FragmentsParams, GetParams, InitializeResult, LastChangesParams, ListDirParams, ListParams,
    NoParams, OpCallParams, OpRenderParams, OpRenderResult, OpViewParams, OpViewResult,
    PathExistsParams, PathRevisionsParams, PutParams, ReadPathAtParams, ReadPathParams,
    RelocateParams, RepoAttachedParams, RepoCurrentBranchParams, RepoDiffParams,
    RepoDistinctErrorParams, RepoHistoryParams, RepoItemParams, RepoListParams, RepoLocationParams,
    RepoMergeBaseParams, RepoReachableParams, RepoReadObjectParams, RepoReadParams,
    RepoRevParseParams, ResolveRevisionParams, TagCountsParams, WireResult, WorktreeBranchParams,
    WorktreeCanonicalPathParams, WorktreeChangedPathsParams, WorktreeCommonDirParams,
    WorktreeDiffParams, WorktreeHeadParams, WorktreeIsAncestorParams, WorktreeListParams,
    WorktreeMergeBaseParams, WorktreeResolveCommitParams, WorktreeStatusParams, WritePathParams,
};
use super::wire::{
    WireDirEntry, WireEdge, WireError, WireLastChanges, WireLinkedWorktree, WireListedDoc,
    WireRegistry, WireRevision, WireSourceEntry, WireSourceHistory, WireSourceListing, WireTagUse,
    decode_doc, decode_doc_ref, decode_path, encode_doc, encode_doc_ref, encode_path,
};
use super::{Message, RpcError, code, decode_line, encode_line, method};
use crate::context::CallContext;
use crate::contributed::Contributed;
use crate::error::{Error, Result};
use crate::extension::{Extension, ExtensionError, RenderRequest, ViewRequest, Warning};
use crate::history_index::LastChanges;
use crate::host_api::{EdgeQuery, Host};
use crate::ui::{Fragment, SlotQuery};
use crate::workspace::{RepoFacet, RepoLocation, RepoRole};

/// Runs `extension` as the child side of an executable extension, over
/// this process's stdin and stdout, until stdin reaches end of file: the
/// host's shutdown.
///
/// stdout belongs to the protocol: anything else written to it — a stray
/// `println!` — corrupts it, and the host stops the child. Write
/// diagnostics to stderr (`eprintln!`), which the host passes through.
///
/// # Errors
///
/// As [`serve_on`].
pub fn serve(extension: impl Extension) -> io::Result<()> {
    serve_on(extension, io::stdin().lock(), io::stdout().lock())
}

/// Runs `extension` as the child side of an executable extension, reading
/// the host's requests from `reader` one per line and writing each
/// response, and each request of its own, to `writer` as one flushed line,
/// until `reader` reaches end of file.
///
/// It answers `initialize` with the extension's
/// [`manifest`](Extension::manifest), `op/call` by
/// [`call`](Extension::call), `event` by [`event`](Extension::event),
/// `op/render` by [`render`](Extension::render) and `op/view` by
/// [`view`](Extension::view), the last two with no [`Host`];
/// an extension's failure is error `-32001` carrying its
/// [`ExtensionError`], and any other method is `-32601`. While the
/// extension runs, its [`Host`] forwards each method as a `host/*` request
/// and reads lines until the matching response; [`Host::context`] and
/// [`Host::deadline`] come from the request itself, and [`Host::kinds`] is
/// fetched once and kept. The registry's view checks do not cross: every
/// kind's is `None`. The warnings an operation records through
/// [`Host::warn`] go out with its `op/call` result, in its `warnings`
/// member, and only when the call succeeded; those recorded while an
/// `event` is handled are dropped.
///
/// # Errors
///
/// An I/O error reading or writing, or [`io::ErrorKind::InvalidData`] when
/// the host breaks the protocol: a line that is not a message, a response
/// when none is awaited or with another ID, a request while one of the
/// child's own is awaited. A host method the extension called when that
/// happened failed, and the extension's answer is not sent.
pub fn serve_on(
    mut extension: impl Extension,
    reader: impl BufRead,
    writer: impl Write,
) -> io::Result<()> {
    let conn = RefCell::new(Conn {
        reader,
        writer,
        next_id: 1,
        fatal: None,
    });
    let kinds = OnceCell::new();
    loop {
        let Some(line) = conn.borrow_mut().read_line()? else {
            return Ok(());
        };
        let (id, method, params) = match decode_line(&line) {
            Ok(Message::Request { id, method, params }) => (id, method, params),
            Ok(Message::Response { id, .. }) => {
                return Err(violation(format!(
                    "the host sent a response (id {id}) when no request of the child's was awaited"
                )));
            }
            Err(err) => return Err(violation(format!("the host sent {line:?}: {err}"))),
        };
        let (outcome, warnings) = answer(&mut extension, &conn, &kinds, &method, params);
        let mut conn = conn.borrow_mut();
        if let Some(fatal) = conn.fatal.take() {
            return Err(fatal);
        }
        conn.send(&Message::Response {
            id,
            outcome,
            warnings,
        })?;
    }
}

/// An [`io::ErrorKind::InvalidData`] error saying how the host broke the
/// protocol.
fn violation(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// The params of a request, decoded as `T`.
fn params<T: DeserializeOwned>(params: Value) -> std::result::Result<T, RpcError> {
    serde_json::from_value(params).map_err(|err| RpcError::invalid_params(err.to_string()))
}

/// `err` as the `-32001` error that carries it.
fn extension_error(err: &ExtensionError) -> RpcError {
    RpcError::new(code::EXTENSION_ERROR, err.message.clone())
        .with_data(serde_json::to_value(err).unwrap_or(Value::Null))
}

/// `value` as a result.
fn result(value: impl Serialize) -> std::result::Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|err| RpcError::new(code::INTERNAL_ERROR, err.to_string()))
}

/// Answers one request of the host's, with the warnings its answer
/// carries: an `op/call` that succeeded carries those its operation
/// recorded, and every other answer none.
fn answer<R: BufRead, W: Write>(
    extension: &mut impl Extension,
    conn: &RefCell<Conn<R, W>>,
    kinds: &OnceCell<&'static KindRegistry>,
    method_name: &str,
    raw: Value,
) -> (std::result::Result<Value, RpcError>, Vec<Warning>) {
    if method_name == method::OP_CALL {
        return answer_op_call(extension, conn, kinds, raw);
    }
    (
        answer_other(extension, conn, kinds, method_name, raw),
        Vec::new(),
    )
}

/// When a request's `deadline_ms` falls, from now.
fn deadline_of(ms: u64) -> Option<Instant> {
    Instant::now().checked_add(Duration::from_millis(ms))
}

/// Answers an `op/call`, with the warnings the operation recorded when it
/// succeeded.
fn answer_op_call<R: BufRead, W: Write>(
    extension: &mut impl Extension,
    conn: &RefCell<Conn<R, W>>,
    kinds: &OnceCell<&'static KindRegistry>,
    raw: Value,
) -> (std::result::Result<Value, RpcError>, Vec<Warning>) {
    let OpCallParams {
        op,
        input,
        context,
        deadline_ms,
    } = match params(raw) {
        Ok(params) => params,
        Err(err) => return (Err(err), Vec::new()),
    };
    let mut host = RemoteHost {
        conn,
        kinds,
        context,
        deadline: deadline_of(deadline_ms),
        warnings: Vec::new(),
    };
    match extension.call(&op, input, &mut host) {
        Ok(output) => (Ok(output), host.warnings),
        Err(err) => (Err(extension_error(&err)), Vec::new()),
    }
}

/// Answers any request but `op/call`.
fn answer_other<R: BufRead, W: Write>(
    extension: &mut impl Extension,
    conn: &RefCell<Conn<R, W>>,
    kinds: &OnceCell<&'static KindRegistry>,
    method_name: &str,
    raw: Value,
) -> std::result::Result<Value, RpcError> {
    match method_name {
        method::INITIALIZE => match extension.manifest() {
            Ok(manifest) => result(InitializeResult { manifest }),
            Err(err) => Err(extension_error(&err)),
        },
        method::EVENT => {
            let EventParams { event, deadline_ms } = params(raw)?;
            // Warnings recorded while an event is handled are dropped with
            // this host: an `event` answer carries none.
            let mut host = RemoteHost {
                conn,
                kinds,
                context: event.context.clone(),
                deadline: deadline_of(deadline_ms),
                warnings: Vec::new(),
            };
            match extension.event(&event, &mut host) {
                Ok(verdict) => result(verdict),
                Err(err) => Err(extension_error(&err)),
            }
        }
        method::OP_RENDER => {
            let OpRenderParams {
                op,
                format,
                output,
                deadline_ms,
            } = params(raw)?;
            let request = RenderRequest {
                op: &op,
                format,
                output: &output,
                // A deadline too far off to represent is as good as none:
                // a year away.
                deadline: deadline_of(deadline_ms)
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(365 * 24 * 3600)),
            };
            match extension.render(&request) {
                Ok(text) => result(OpRenderResult { text }),
                Err(err) => Err(extension_error(&err)),
            }
        }
        method::OP_VIEW => {
            let OpViewParams {
                op,
                output,
                deadline_ms,
            } = params(raw)?;
            let request = ViewRequest {
                op: &op,
                output: &output,
                deadline: deadline_of(deadline_ms)
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(365 * 24 * 3600)),
            };
            match extension.view(&request) {
                Ok(view) => result(OpViewResult { view }),
                Err(err) => Err(extension_error(&err)),
            }
        }
        other => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("the extension does not answer `{other}`"),
        )),
    }
}

/// The pipe, from the child's side.
struct Conn<R, W> {
    reader: R,
    writer: W,
    /// The ID of the child's next request.
    next_id: u64,
    /// The first transport failure while the extension ran: it ends
    /// [`serve_on`].
    fatal: Option<io::Error>,
}

impl<R: BufRead, W: Write> Conn<R, W> {
    /// The next line, without its line feed; `None` at end of file.
    fn read_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line.ends_with('\n') {
            line.pop();
            if line.ends_with('\r') {
                line.pop();
            }
        }
        Ok(Some(line))
    }

    /// Writes `message` as one line and flushes it.
    fn send(&mut self, message: &Message) -> io::Result<()> {
        let mut line = encode_line(message);
        line.push('\n');
        self.writer.write_all(line.as_bytes())?;
        self.writer.flush()
    }

    /// Sends request `method` with `params`, and reads lines until its
    /// response.
    fn request(&mut self, method_name: &str, params: Value) -> std::result::Result<Value, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        let request = Message::Request {
            id,
            method: method_name.to_string(),
            params,
        };
        self.send(&request).map_err(|err| self.fail(err))?;
        let line = match self.read_line() {
            Ok(Some(line)) => line,
            Ok(None) => {
                return Err(self.fail(violation(format!(
                    "the host closed the pipe before answering `{method_name}`"
                ))));
            }
            Err(err) => return Err(self.fail(err)),
        };
        match decode_line(&line) {
            Ok(Message::Response {
                id: answered,
                outcome,
                ..
            }) if answered == id => outcome.map_err(Failure::from_rpc),
            Ok(_) => Err(self.fail(violation(format!(
                "the host answered `{method_name}` (id {id}) with {line:?}"
            )))),
            Err(err) => Err(self.fail(violation(format!(
                "the host answered `{method_name}` with {line:?}: {err}"
            )))),
        }
    }

    /// Records `err` as the transport failure that ends [`serve_on`],
    /// keeping the first, and returns it as a [`Failure`].
    fn fail(&mut self, err: io::Error) -> Failure {
        let message = err.to_string();
        self.fatal.get_or_insert(err);
        Failure::Transport(message)
    }
}

/// Why a `host/*` request failed.
enum Failure {
    /// The host answered with a host error.
    Host(WireError),
    /// The host answered with another error, or the pipe failed; the
    /// message says which.
    Transport(String),
}

impl Failure {
    fn from_rpc(err: RpcError) -> Failure {
        if err.code == code::HOST_ERROR
            && let Some(data) = err.data.clone()
            && let Ok(wire) = serde_json::from_value::<WireError>(data)
        {
            return Failure::Host(wire);
        }
        Failure::Transport(err.to_string())
    }

    /// The failure as a host error.
    fn host(self) -> Error {
        match self {
            Failure::Host(wire) => wire.into(),
            Failure::Transport(message) => {
                Error::Kernel(rdm_kernel::Error::Io(io::Error::other(message)))
            }
        }
    }

    /// The failure as a kernel error, for a store-port method.
    fn kernel(self) -> rdm_kernel::Error {
        match self {
            Failure::Host(wire) => wire.into(),
            Failure::Transport(message) => rdm_kernel::Error::Io(io::Error::other(message)),
        }
    }
}

/// The [`Host`] the extension is handed in the child: every method is
/// a `host/*` request over the pipe, but those the request it serves answers:
/// its context, its deadline and its warnings.
struct RemoteHost<'c, R, W> {
    conn: &'c RefCell<Conn<R, W>>,
    kinds: &'c OnceCell<&'static KindRegistry>,
    context: CallContext,
    deadline: Option<Instant>,
    /// The warnings the extension recorded while it served this request.
    warnings: Vec<Warning>,
}

/// An empty registry, what [`Host::kinds`] returns when the host's cannot
/// be fetched (the transport failure then ends [`serve_on`]).
static NO_KINDS: LazyLock<KindRegistry> = LazyLock::new(KindRegistry::new);

impl<R: BufRead, W: Write> RemoteHost<'_, R, W> {
    /// Request `method` with `params`, its result decoded as `T`.
    fn ask<P: Serialize, T: DeserializeOwned>(
        &self,
        method_name: &str,
        params: &P,
    ) -> std::result::Result<T, Failure> {
        let mut conn = self.conn.borrow_mut();
        let params = serde_json::to_value(params)
            .map_err(|err| Failure::Transport(format!("cannot encode params: {err}")))?;
        let value = conn.request(method_name, params)?;
        serde_json::from_value(value).map_err(|err| {
            conn.fail(violation(format!(
                "the host's answer to `{method_name}` does not decode: {err}"
            )))
        })
    }

    /// Request `method`, failing with a host error.
    fn host<P: Serialize, T: DeserializeOwned>(&self, method_name: &str, params: &P) -> Result<T> {
        self.ask(method_name, params).map_err(Failure::host)
    }

    /// Request `method`, failing with a kernel error.
    fn kernel<P: Serialize, T: DeserializeOwned>(
        &self,
        method_name: &str,
        params: &P,
    ) -> rdm_kernel::Result<T> {
        self.ask(method_name, params).map_err(Failure::kernel)
    }

    /// Request `method`, which cannot fail; `T::default()` when the
    /// transport does (which then ends [`serve_on`]).
    fn infallible<P: Serialize, T: DeserializeOwned + Default>(
        &self,
        method_name: &str,
        params: &P,
    ) -> T {
        self.ask(method_name, params).unwrap_or_default()
    }

    /// Records a host answer that does not decode as a transport failure.
    fn bad_answer(&self, method_name: &str, why: &str) -> Error {
        let message = self.conn.borrow_mut().fail(violation(format!(
            "the host's answer to `{method_name}` does not decode: {why}"
        )));
        Failure::host(message)
    }
}

/// `path` as UTF-8, or the kernel's invalid-path error.
fn utf8(path: &Path) -> Result<String> {
    encode_path(path).map_err(|why| Error::Kernel(rdm_kernel::Error::InvalidPath(why)))
}

impl<R: BufRead, W: Write> Host for RemoteHost<'_, R, W> {
    fn kinds(&self) -> &KindRegistry {
        if let Some(kinds) = self.kinds.get() {
            return kinds;
        }
        let fetched: std::result::Result<WireRegistry, Failure> =
            self.ask(method::KINDS, &NoParams {});
        let Ok(wire) = fetched else {
            return &NO_KINDS;
        };
        match wire.decode() {
            Ok(registry) => self.kinds.get_or_init(|| Box::leak(Box::new(registry))),
            Err(why) => {
                self.bad_answer(method::KINDS, &why);
                &NO_KINDS
            }
        }
    }

    fn context(&self) -> &CallContext {
        &self.context
    }

    fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    fn list(&self, query: &DocQuery) -> Result<Vec<ListedDoc>> {
        let listed: Vec<WireListedDoc> = self.host(
            method::LIST,
            &ListParams {
                query: query.clone(),
            },
        )?;
        listed
            .into_iter()
            .map(|listed| {
                listed
                    .decode()
                    .map_err(|why| self.bad_answer(method::LIST, &why))
            })
            .collect()
    }

    fn get(&self, project: &str, doc: &DocRef, at: Option<&str>) -> Result<Option<Doc>> {
        let text: Option<String> = self.host(
            method::GET,
            &GetParams {
                project: project.to_string(),
                doc: encode_doc_ref(doc),
                at: at.map(str::to_string),
            },
        )?;
        text.map(|text| decode_doc(&text).map_err(Error::Kernel))
            .transpose()
    }

    fn put(&mut self, project: &str, doc: &DocRef, content: &Doc) -> Result<()> {
        let content = encode_doc(content)?;
        self.host(
            method::PUT,
            &PutParams {
                project: project.to_string(),
                doc: encode_doc_ref(doc),
                content,
            },
        )
    }

    fn delete(&mut self, project: &str, doc: &DocRef) -> Result<()> {
        self.host(
            method::DELETE,
            &DeleteParams {
                project: project.to_string(),
                doc: encode_doc_ref(doc),
            },
        )
    }

    fn relocate(&mut self, project: &str, doc: &DocRef, to_layout: &str) -> Result<()> {
        self.host(
            method::RELOCATE,
            &RelocateParams {
                project: project.to_string(),
                doc: encode_doc_ref(doc),
                to_layout: to_layout.to_string(),
            },
        )
    }

    fn edges(&self, project: &str, query: &EdgeQuery) -> Result<Vec<Edge>> {
        let edges: Vec<WireEdge> = self.host(
            method::EDGES,
            &EdgesParams {
                project: project.to_string(),
                filter: query.filter.clone(),
                from: query.from.as_ref().map(encode_doc_ref),
                to: query.to.as_ref().map(encode_doc_ref),
            },
        )?;
        edges
            .into_iter()
            .map(|edge| {
                edge.decode()
                    .map_err(|why| self.bad_answer(method::EDGES, &why))
            })
            .collect()
    }

    fn last_changes(&self, project: &str, docs: &[DocRef]) -> Result<LastChanges> {
        let changes: WireLastChanges = self.host(
            method::LAST_CHANGES,
            &LastChangesParams {
                project: project.to_string(),
                docs: docs.iter().map(encode_doc_ref).collect(),
            },
        )?;
        let bad = |why: &str| self.bad_answer(method::LAST_CHANGES, why);
        match changes.decode().map_err(|why| bad(&why))? {
            LastChanges::Known(changes) if changes.len() != docs.len() => Err(bad(&format!(
                "it has {} answers for {} documents",
                changes.len(),
                docs.len()
            ))),
            changes => Ok(changes),
        }
    }

    fn tag_counts(&self, project: &str, kinds: &[String]) -> Result<Vec<TagUse>> {
        let used: Vec<WireTagUse> = self.host(
            method::TAG_COUNTS,
            &TagCountsParams {
                project: project.to_string(),
                kinds: kinds.to_vec(),
            },
        )?;
        Ok(used.into_iter().map(WireTagUse::decode).collect())
    }

    fn fragments(&mut self, query: &SlotQuery) -> Result<Vec<Fragment>> {
        let query = query.clone();
        self.host(method::FRAGMENTS, &FragmentsParams { query })
    }

    fn contributed(&self, kind: &str, content: &Doc) -> Result<Vec<Contributed>> {
        // The registry answers it alone when nothing is contributed.
        let declared = self.kinds().kind(kind);
        if declared.is_none_or(|kind| kind.contributed().is_empty()) {
            return Ok(Vec::new());
        }
        let content = encode_doc(content)?;
        self.host(
            method::CONTRIBUTED,
            &ContributedParams {
                kind: kind.to_string(),
                content,
            },
        )
    }

    fn repo_attached(&self, role: RepoRole, facet: RepoFacet) -> bool {
        self.infallible(method::REPO_ATTACHED, &RepoAttachedParams { role, facet })
    }

    fn repo_location(&self, role: RepoRole) -> Option<std::result::Result<RepoLocation, String>> {
        let location: Option<WireResult<RepoLocation>> =
            self.infallible(method::REPO_LOCATION, &RepoLocationParams { role });
        location.map(Into::into)
    }

    fn repo_distinct_error(&self, role: RepoRole) -> Option<String> {
        self.infallible(
            method::REPO_DISTINCT_ERROR,
            &RepoDistinctErrorParams { role },
        )
    }

    fn repo_item(&self, role: RepoRole) -> Option<std::result::Result<DocRef, String>> {
        let item: Option<WireResult<String>> =
            self.infallible(method::REPO_ITEM, &RepoItemParams { role });
        match std::result::Result::<String, String>::from(item?) {
            Ok(label) => match decode_doc_ref(&label) {
                Ok(doc) => Some(Ok(doc)),
                Err(why) => {
                    self.bad_answer(method::REPO_ITEM, &why);
                    None
                }
            },
            Err(why) => Some(Err(why)),
        }
    }

    fn plan_location(&self) -> Option<RepoLocation> {
        self.infallible(method::PLAN_LOCATION, &NoParams {})
    }

    fn repo_rev_parse(&self, role: RepoRole, rev: &str) -> Result<Option<String>> {
        self.host(
            method::REPO_REV_PARSE,
            &RepoRevParseParams {
                role,
                rev: rev.to_string(),
            },
        )
    }

    fn repo_read(&self, role: RepoRole, rev: &str, path: &str) -> Result<SourceEntry> {
        let entry: WireSourceEntry = self.host(
            method::REPO_READ,
            &RepoReadParams {
                role,
                rev: rev.to_string(),
                path: path.to_string(),
            },
        )?;
        entry
            .decode()
            .map_err(|why| self.bad_answer(method::REPO_READ, &why))
    }

    fn repo_list(&self, role: RepoRole, rev: &str, dir: &str) -> Result<SourceListing> {
        let listing: WireSourceListing = self.host(
            method::REPO_LIST,
            &RepoListParams {
                role,
                rev: rev.to_string(),
                dir: dir.to_string(),
            },
        )?;
        Ok(listing.decode())
    }

    fn repo_read_object(&self, role: RepoRole, id: &str) -> Result<Option<Vec<u8>>> {
        let entry: Option<WireSourceEntry> = self.host(
            method::REPO_READ_OBJECT,
            &RepoReadObjectParams {
                role,
                id: id.to_string(),
            },
        )?;
        let bad = |why: &str| self.bad_answer(method::REPO_READ_OBJECT, why);
        match entry.map(WireSourceEntry::decode).transpose() {
            Ok(None) => Ok(None),
            Ok(Some(SourceEntry::Blob(content))) => Ok(Some(content)),
            Ok(Some(_)) => Err(bad("the entry is not a blob")),
            Err(why) => Err(bad(&why)),
        }
    }

    fn repo_diff(
        &self,
        role: RepoRole,
        base: &str,
        head: &str,
        path: &str,
    ) -> Result<Option<String>> {
        self.host(
            method::REPO_DIFF,
            &RepoDiffParams {
                role,
                base: base.to_string(),
                head: head.to_string(),
                path: path.to_string(),
            },
        )
    }

    fn repo_history(&self, role: RepoRole, rev: &str, days: u32) -> Result<SourceHistory> {
        let history: WireSourceHistory = self.host(
            method::REPO_HISTORY,
            &RepoHistoryParams {
                role,
                rev: rev.to_string(),
                days,
            },
        )?;
        Ok(history.decode())
    }

    fn repo_merge_base(&self, role: RepoRole, a: &str, b: &str) -> Result<Option<String>> {
        self.host(
            method::REPO_MERGE_BASE,
            &RepoMergeBaseParams {
                role,
                a: a.to_string(),
                b: b.to_string(),
            },
        )
    }

    fn repo_current_branch(&self, role: RepoRole) -> Result<Option<String>> {
        self.host(
            method::REPO_CURRENT_BRANCH,
            &RepoCurrentBranchParams { role },
        )
    }

    fn repo_reachable(&self, role: RepoRole, commit: &str) -> Result<bool> {
        self.host(
            method::REPO_REACHABLE,
            &RepoReachableParams {
                role,
                commit: commit.to_string(),
            },
        )
    }

    fn worktree_list(&self, role: RepoRole) -> Result<Vec<LinkedWorktree>> {
        let listed: Vec<WireLinkedWorktree> =
            self.host(method::WORKTREE_LIST, &WorktreeListParams { role })?;
        Ok(listed.into_iter().map(WireLinkedWorktree::decode).collect())
    }

    fn worktree_status(&self, role: RepoRole, checkout: &Path) -> Result<String> {
        self.host(
            method::WORKTREE_STATUS,
            &WorktreeStatusParams {
                role,
                checkout: utf8(checkout)?,
            },
        )
    }

    fn worktree_branch(&self, role: RepoRole, checkout: &Path) -> Result<Option<String>> {
        self.host(
            method::WORKTREE_BRANCH,
            &WorktreeBranchParams {
                role,
                checkout: utf8(checkout)?,
            },
        )
    }

    fn worktree_head(&self, role: RepoRole, checkout: &Path) -> Result<String> {
        self.host(
            method::WORKTREE_HEAD,
            &WorktreeHeadParams {
                role,
                checkout: utf8(checkout)?,
            },
        )
    }

    fn worktree_resolve_commit(
        &self,
        role: RepoRole,
        checkout: &Path,
        rev: &str,
    ) -> Result<String> {
        self.host(
            method::WORKTREE_RESOLVE_COMMIT,
            &WorktreeResolveCommitParams {
                role,
                checkout: utf8(checkout)?,
                rev: rev.to_string(),
            },
        )
    }

    fn worktree_is_ancestor(
        &self,
        role: RepoRole,
        checkout: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool> {
        self.host(
            method::WORKTREE_IS_ANCESTOR,
            &WorktreeIsAncestorParams {
                role,
                checkout: utf8(checkout)?,
                ancestor: ancestor.to_string(),
                descendant: descendant.to_string(),
            },
        )
    }

    fn worktree_merge_base(
        &self,
        role: RepoRole,
        checkout: &Path,
        a: &str,
        b: &str,
    ) -> Result<String> {
        self.host(
            method::WORKTREE_MERGE_BASE,
            &WorktreeMergeBaseParams {
                role,
                checkout: utf8(checkout)?,
                a: a.to_string(),
                b: b.to_string(),
            },
        )
    }

    fn worktree_changed_paths(
        &self,
        role: RepoRole,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> Result<Vec<String>> {
        self.host(
            method::WORKTREE_CHANGED_PATHS,
            &WorktreeChangedPathsParams {
                role,
                checkout: utf8(checkout)?,
                base: base.to_string(),
                head: head.to_string(),
            },
        )
    }

    fn worktree_diff(
        &self,
        role: RepoRole,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> Result<String> {
        self.host(
            method::WORKTREE_DIFF,
            &WorktreeDiffParams {
                role,
                checkout: utf8(checkout)?,
                base: base.to_string(),
                head: head.to_string(),
            },
        )
    }

    fn worktree_common_dir(&self, role: RepoRole, checkout: &Path) -> Result<PathBuf> {
        let path: String = self.host(
            method::WORKTREE_COMMON_DIR,
            &WorktreeCommonDirParams {
                role,
                checkout: utf8(checkout)?,
            },
        )?;
        Ok(decode_path(&path))
    }

    fn worktree_canonical_path(&self, role: RepoRole, path: &Path) -> Result<PathBuf> {
        let path: String = self.host(
            method::WORKTREE_CANONICAL_PATH,
            &WorktreeCanonicalPathParams {
                role,
                path: utf8(path)?,
            },
        )?;
        Ok(decode_path(&path))
    }

    fn read_path(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.kernel(
            method::READ_PATH,
            &ReadPathParams {
                path: path.as_str().to_string(),
            },
        )
    }

    fn path_exists(&self, path: &RelPath) -> bool {
        self.infallible(
            method::PATH_EXISTS,
            &PathExistsParams {
                path: path.as_str().to_string(),
            },
        )
    }

    fn list_dir(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        let entries: Vec<WireDirEntry> = self.kernel(
            method::LIST_DIR,
            &ListDirParams {
                path: path.as_str().to_string(),
            },
        )?;
        Ok(entries.into_iter().map(WireDirEntry::decode).collect())
    }

    fn write_path(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.kernel(
            method::WRITE_PATH,
            &WritePathParams {
                path: path.as_str().to_string(),
                content,
            },
        )
    }

    fn delete_path(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.kernel(
            method::DELETE_PATH,
            &DeletePathParams {
                path: path.as_str().to_string(),
            },
        )
    }

    fn head(&self) -> rdm_kernel::Result<String> {
        self.kernel(method::HEAD, &NoParams {})
    }

    fn read_path_at(&self, path: &RelPath, rev: &str) -> rdm_kernel::Result<String> {
        self.kernel(
            method::READ_PATH_AT,
            &ReadPathAtParams {
                path: path.as_str().to_string(),
                rev: rev.to_string(),
            },
        )
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.kernel(
            method::RESOLVE_REVISION,
            &ResolveRevisionParams {
                rev: rev.to_string(),
            },
        )
    }

    fn path_revisions(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        let revisions: Vec<WireRevision> = self.kernel(
            method::PATH_REVISIONS,
            &PathRevisionsParams {
                path: path.as_str().to_string(),
            },
        )?;
        revisions
            .into_iter()
            .map(|revision| {
                revision.decode().map_err(|why| {
                    match self.bad_answer(method::PATH_REVISIONS, &why) {
                        Error::Kernel(err) => err,
                        other => rdm_kernel::Error::Io(io::Error::other(other.to_string())),
                    }
                })
            })
            .collect()
    }

    fn call(&mut self, op: &str, input: Value) -> Result<Value> {
        self.host(
            method::CALL,
            &CallParams {
                op: op.to_string(),
                input,
            },
        )
    }

    fn warn(&mut self, warning: Warning) {
        self.warnings.push(warning);
    }
}

#[cfg(test)]
mod tests;
