//! The executable extension protocol: newline-delimited JSON-RPC 2.0 over
//! a child process's stdin and stdout, carrying the same API as the
//! built-in transport. The form of a message is in
//! `docs/specs/extensions/protocol.md#lines`, which links each message.
//!
//! This module is I/O-free: the messages ([`Message`], [`RpcError`]),
//! their one-line encoding ([`encode_line`], [`decode_line`]), the method
//! names ([`method`]), each method's params and result ([`methods`]) and
//! the wire forms of the kernel types the [`Host`](crate::host_api::Host)
//! speaks ([`wire`]). The child side, [`serve`] and [`serve_on`], runs any
//! [`Extension`](crate::extension::Extension) over a reader and a writer —
//! stdin and stdout, in an extension's executable — so an extension
//! written in Rust runs on either transport unchanged.
//!
//! The protocol version is the host API version,
//! [`API_VERSION`](crate::manifest::API_VERSION): the wire is that API's
//! encoding, so the two cannot move apart. Version 0.1.2 adds the optional
//! `warnings` member of an `op/call` response ([`Message::Response`]).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::extension::Warning;

mod child;
pub(crate) mod host_side;
pub mod methods;
pub mod wire;

pub use child::{serve, serve_on};

/// The `jsonrpc` member every message carries.
pub const JSONRPC: &str = "2.0";

/// JSON-RPC's own error codes, and the protocol's two.
pub mod code {
    /// The line is not JSON.
    pub const PARSE_ERROR: i64 = -32700;
    /// The line is JSON but not a request or a response this protocol
    /// accepts: not an object, no integer `id`, a `jsonrpc` other than
    /// `"2.0"`, or a notification.
    pub const INVALID_REQUEST: i64 = -32600;
    /// The method is not one the receiver answers.
    pub const METHOD_NOT_FOUND: i64 = -32601;
    /// The params do not decode as the method's.
    pub const INVALID_PARAMS: i64 = -32602;
    /// The receiver failed in a way that is no host or extension error.
    pub const INTERNAL_ERROR: i64 = -32603;
    /// A `host/*` request failed; `data` is the host error as a
    /// [`WireError`](super::wire::WireError).
    pub const HOST_ERROR: i64 = -32000;
    /// An extension's `op/call`, `event` or `initialize` failed; `data` is
    /// its [`ExtensionError`](crate::extension::ExtensionError).
    pub const EXTENSION_ERROR: i64 = -32001;
}

/// The method names.
pub mod method {
    /// Host to extension: read the manifest.
    pub const INITIALIZE: &str = "initialize";
    /// Host to extension: run an operation.
    pub const OP_CALL: &str = "op/call";
    /// Host to extension: handle an event.
    pub const EVENT: &str = "event";
    /// Host to extension: render an operation's output in a format its
    /// spec declares (protocol 0.1.1).
    pub const OP_RENDER: &str = "op/render";
    /// Host to extension: describe an operation's output in the shared
    /// rendering vocabulary (protocol 0.1.7).
    pub const OP_VIEW: &str = "op/view";
    /// Reserved: UI contributions are not part of this protocol version.
    pub const UI_RENDER: &str = "ui/render";
    /// Reserved: UI contributions are not part of this protocol version.
    pub const UI_ASSET: &str = "ui/asset";

    /// Extension to host: [`Host::kinds`](crate::host_api::Host::kinds).
    pub const KINDS: &str = "host/kinds";
    /// [`Host::list`](crate::host_api::Host::list).
    pub const LIST: &str = "host/list";
    /// [`Host::get`](crate::host_api::Host::get).
    pub const GET: &str = "host/get";
    /// [`Host::put`](crate::host_api::Host::put).
    pub const PUT: &str = "host/put";
    /// [`Host::delete`](crate::host_api::Host::delete).
    pub const DELETE: &str = "host/delete";
    /// [`Host::relocate`](crate::host_api::Host::relocate).
    pub const RELOCATE: &str = "host/relocate";
    /// [`Host::edges`](crate::host_api::Host::edges).
    pub const EDGES: &str = "host/edges";
    /// [`Host::tag_counts`](crate::host_api::Host::tag_counts).
    pub const TAG_COUNTS: &str = "host/tag-counts";
    /// [`Host::last_changes`](crate::host_api::Host::last_changes) (protocol
    /// 0.1.12).
    pub const LAST_CHANGES: &str = "host/last-changes";
    /// [`Host::contributed`](crate::host_api::Host::contributed) (protocol
    /// 0.1.10).
    pub const CONTRIBUTED: &str = "host/contributed";
    /// [`Host::fragments`](crate::host_api::Host::fragments) (protocol
    /// 0.1.11).
    pub const FRAGMENTS: &str = "host/fragments";
    /// [`Host::repo_attached`](crate::host_api::Host::repo_attached).
    pub const REPO_ATTACHED: &str = "host/repo-attached";
    /// [`Host::repo_location`](crate::host_api::Host::repo_location).
    pub const REPO_LOCATION: &str = "host/repo-location";
    /// [`Host::repo_distinct_error`](crate::host_api::Host::repo_distinct_error).
    pub const REPO_DISTINCT_ERROR: &str = "host/repo-distinct-error";
    /// [`Host::repo_item`](crate::host_api::Host::repo_item).
    pub const REPO_ITEM: &str = "host/repo-item";
    /// [`Host::plan_location`](crate::host_api::Host::plan_location).
    pub const PLAN_LOCATION: &str = "host/plan-location";
    /// [`Host::repo_rev_parse`](crate::host_api::Host::repo_rev_parse).
    pub const REPO_REV_PARSE: &str = "host/repo-rev-parse";
    /// [`Host::repo_read`](crate::host_api::Host::repo_read).
    pub const REPO_READ: &str = "host/repo-read";
    /// [`Host::repo_list`](crate::host_api::Host::repo_list) (protocol
    /// 0.1.9).
    pub const REPO_LIST: &str = "host/repo-list";
    /// [`Host::repo_read_object`](crate::host_api::Host::repo_read_object)
    /// (protocol 0.1.15).
    pub const REPO_READ_OBJECT: &str = "host/repo-read-object";
    /// [`Host::repo_diff`](crate::host_api::Host::repo_diff).
    pub const REPO_DIFF: &str = "host/repo-diff";
    /// [`Host::repo_history`](crate::host_api::Host::repo_history) (protocol
    /// 0.1.16).
    pub const REPO_HISTORY: &str = "host/repo-history";
    /// [`Host::repo_merge_base`](crate::host_api::Host::repo_merge_base).
    pub const REPO_MERGE_BASE: &str = "host/repo-merge-base";
    /// [`Host::repo_current_branch`](crate::host_api::Host::repo_current_branch).
    pub const REPO_CURRENT_BRANCH: &str = "host/repo-current-branch";
    /// [`Host::repo_reachable`](crate::host_api::Host::repo_reachable)
    /// (protocol 0.1.15).
    pub const REPO_REACHABLE: &str = "host/repo-reachable";
    /// [`Host::worktree_list`](crate::host_api::Host::worktree_list).
    pub const WORKTREE_LIST: &str = "host/worktree-list";
    /// [`Host::worktree_status`](crate::host_api::Host::worktree_status).
    pub const WORKTREE_STATUS: &str = "host/worktree-status";
    /// [`Host::worktree_branch`](crate::host_api::Host::worktree_branch).
    pub const WORKTREE_BRANCH: &str = "host/worktree-branch";
    /// [`Host::worktree_head`](crate::host_api::Host::worktree_head).
    pub const WORKTREE_HEAD: &str = "host/worktree-head";
    /// [`Host::worktree_resolve_commit`](crate::host_api::Host::worktree_resolve_commit).
    pub const WORKTREE_RESOLVE_COMMIT: &str = "host/worktree-resolve-commit";
    /// [`Host::worktree_is_ancestor`](crate::host_api::Host::worktree_is_ancestor).
    pub const WORKTREE_IS_ANCESTOR: &str = "host/worktree-is-ancestor";
    /// [`Host::worktree_merge_base`](crate::host_api::Host::worktree_merge_base).
    pub const WORKTREE_MERGE_BASE: &str = "host/worktree-merge-base";
    /// [`Host::worktree_changed_paths`](crate::host_api::Host::worktree_changed_paths).
    pub const WORKTREE_CHANGED_PATHS: &str = "host/worktree-changed-paths";
    /// [`Host::worktree_diff`](crate::host_api::Host::worktree_diff).
    pub const WORKTREE_DIFF: &str = "host/worktree-diff";
    /// [`Host::worktree_common_dir`](crate::host_api::Host::worktree_common_dir).
    pub const WORKTREE_COMMON_DIR: &str = "host/worktree-common-dir";
    /// [`Host::worktree_canonical_path`](crate::host_api::Host::worktree_canonical_path).
    pub const WORKTREE_CANONICAL_PATH: &str = "host/worktree-canonical-path";
    /// [`Host::read_path`](crate::host_api::Host::read_path).
    pub const READ_PATH: &str = "host/read-path";
    /// [`Host::path_exists`](crate::host_api::Host::path_exists).
    pub const PATH_EXISTS: &str = "host/path-exists";
    /// [`Host::list_dir`](crate::host_api::Host::list_dir).
    pub const LIST_DIR: &str = "host/list-dir";
    /// [`Host::write_path`](crate::host_api::Host::write_path).
    pub const WRITE_PATH: &str = "host/write-path";
    /// [`Host::delete_path`](crate::host_api::Host::delete_path).
    pub const DELETE_PATH: &str = "host/delete-path";
    /// [`Host::head`](crate::host_api::Host::head).
    pub const HEAD: &str = "host/head";
    /// [`Host::read_path_at`](crate::host_api::Host::read_path_at).
    pub const READ_PATH_AT: &str = "host/read-path-at";
    /// [`Host::resolve_revision`](crate::host_api::Host::resolve_revision).
    pub const RESOLVE_REVISION: &str = "host/resolve-revision";
    /// [`Host::path_revisions`](crate::host_api::Host::path_revisions).
    pub const PATH_REVISIONS: &str = "host/path-revisions";
    /// [`Host::call`](crate::host_api::Host::call).
    pub const CALL: &str = "host/call";
}

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    /// One of the [`code`] constants.
    pub code: i64,
    /// What went wrong.
    pub message: String,
    /// The structured error, for [`code::HOST_ERROR`] and
    /// [`code::EXTENSION_ERROR`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    /// An error of `code` and `message`, with no data.
    pub fn new(code: i64, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The error with `data`.
    #[must_use]
    pub fn with_data(mut self, data: Value) -> RpcError {
        self.data = Some(data);
        self
    }

    /// A [`code::INVALID_PARAMS`] error.
    pub fn invalid_params(message: impl Into<String>) -> RpcError {
        RpcError::new(code::INVALID_PARAMS, message)
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (JSON-RPC error {})", self.message, self.code)
    }
}

impl std::error::Error for RpcError {}

/// One protocol message: a request, or the response to one.
///
/// IDs are integers, each side numbering its own requests. A request
/// without an `id` — a notification — is not part of the protocol.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A request.
    Request {
        /// Its ID, unique among the sender's requests.
        id: u64,
        /// The method.
        method: String,
        /// The params; `null` when absent.
        params: Value,
    },
    /// The response to the request with `id`.
    Response {
        /// The request's ID.
        id: u64,
        /// The `result`, or the `error`.
        outcome: Result<Value, RpcError>,
        /// The warnings an `op/call` result carries (protocol 0.1.2), as
        /// its `warnings` member; empty on every other response. Encoded
        /// only beside a `result`, and only when there are any, so a
        /// response without warnings is the line protocol 0.1.1 sent.
        warnings: Vec<Warning>,
    },
}

/// `message` as one line of JSON, without the line feed.
///
/// # Panics
///
/// Never: every message is JSON-serialisable.
#[must_use]
pub fn encode_line(message: &Message) -> String {
    let mut object = Map::new();
    object.insert("jsonrpc".to_string(), Value::from(JSONRPC));
    match message {
        Message::Request { id, method, params } => {
            object.insert("id".to_string(), Value::from(*id));
            object.insert("method".to_string(), Value::from(method.as_str()));
            object.insert("params".to_string(), params.clone());
        }
        Message::Response {
            id,
            outcome,
            warnings,
        } => {
            object.insert("id".to_string(), Value::from(*id));
            match outcome {
                Ok(result) => {
                    object.insert("result".to_string(), result.clone());
                    if !warnings.is_empty() {
                        object.insert(
                            "warnings".to_string(),
                            serde_json::to_value(warnings).expect("a Warning serialises"),
                        );
                    }
                }
                Err(error) => {
                    object.insert(
                        "error".to_string(),
                        serde_json::to_value(error).expect("an RpcError serialises"),
                    );
                }
            }
        }
    }
    Value::Object(object).to_string()
}

/// One line as a message.
///
/// # Errors
///
/// [`code::PARSE_ERROR`] when the line is not JSON;
/// [`code::INVALID_REQUEST`] when it is not an object with `jsonrpc`
/// `"2.0"` and an integer `id`, carrying either a string `method` or one of
/// `result` and `error`, or when a response's `warnings` is not an array of
/// `{code, message}` string objects.
pub fn decode_line(line: &str) -> Result<Message, RpcError> {
    let value: Value = serde_json::from_str(line)
        .map_err(|err| RpcError::new(code::PARSE_ERROR, format!("not JSON: {err}")))?;
    let invalid = |why: &str| RpcError::new(code::INVALID_REQUEST, why.to_string());
    let Value::Object(mut object) = value else {
        return Err(invalid("a message must be a JSON object"));
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC) {
        return Err(invalid("a message must carry \"jsonrpc\": \"2.0\""));
    }
    let id = match object.get("id") {
        None | Some(Value::Null) => {
            return Err(invalid(
                "a message must carry an integer id: notifications are not part of the protocol",
            ));
        }
        Some(id) => id
            .as_u64()
            .ok_or_else(|| invalid("a message's id must be a non-negative integer"))?,
    };
    if let Some(method) = object.remove("method") {
        let Value::String(method) = method else {
            return Err(invalid("a request's method must be a string"));
        };
        let params = object.remove("params").unwrap_or(Value::Null);
        return Ok(Message::Request { id, method, params });
    }
    match (object.remove("result"), object.remove("error")) {
        (Some(result), None) => {
            let warnings = match object.remove("warnings") {
                None => Vec::new(),
                Some(warnings) => serde_json::from_value(warnings).map_err(|err| {
                    invalid(&format!("a response's warnings are malformed: {err}"))
                })?,
            };
            Ok(Message::Response {
                id,
                outcome: Ok(result),
                warnings,
            })
        }
        (None, Some(error)) => {
            let error: RpcError = serde_json::from_value(error)
                .map_err(|err| invalid(&format!("a response's error is malformed: {err}")))?;
            Ok(Message::Response {
                id,
                outcome: Err(error),
                warnings: Vec::new(),
            })
        }
        _ => Err(invalid(
            "a message must carry a method (a request) or exactly one of result and error (a \
             response)",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_round_trip_through_a_line() {
        let messages = [
            Message::Request {
                id: 1,
                method: method::OP_CALL.to_string(),
                params: json!({ "op": "a.b" }),
            },
            Message::Response {
                id: 1,
                outcome: Ok(Value::Null),
                warnings: Vec::new(),
            },
            Message::Response {
                id: 7,
                outcome: Err(RpcError::new(code::HOST_ERROR, "no").with_data(json!({"x": 1}))),
                warnings: Vec::new(),
            },
        ];
        for message in messages {
            let line = encode_line(&message);
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(decode_line(&line).unwrap(), message, "{line}");
        }
    }

    #[test]
    fn a_null_result_is_a_result() {
        let decoded = decode_line(r#"{"jsonrpc":"2.0","id":3,"result":null}"#).unwrap();
        assert_eq!(
            decoded,
            Message::Response {
                id: 3,
                outcome: Ok(Value::Null),
                warnings: Vec::new(),
            }
        );
    }

    #[test]
    fn a_response_without_warnings_encodes_and_decodes_as_in_0_1_1() {
        let line = r#"{"id":4,"jsonrpc":"2.0","result":{"ok":true}}"#;
        let message = Message::Response {
            id: 4,
            outcome: Ok(json!({ "ok": true })),
            warnings: Vec::new(),
        };
        assert_eq!(encode_line(&message), line);
        assert_eq!(decode_line(line).unwrap(), message);
    }

    #[test]
    fn warnings_round_trip_through_a_response_line() {
        let message = Message::Response {
            id: 5,
            outcome: Ok(json!(1)),
            warnings: vec![
                Warning::new("a.first", "the first"),
                Warning::new("a.second", "the second"),
            ],
        };
        let line = encode_line(&message);
        assert_eq!(
            line,
            r#"{"id":5,"jsonrpc":"2.0","result":1,"warnings":[{"code":"a.first","message":"the first"},{"code":"a.second","message":"the second"}]}"#
        );
        assert_eq!(decode_line(&line).unwrap(), message);
    }

    #[test]
    fn malformed_lines_decode_to_the_right_code() {
        let cases = [
            ("not json", code::PARSE_ERROR),
            ("[1, 2]", code::INVALID_REQUEST),
            (
                r#"{"jsonrpc":"1.0","id":1,"method":"x"}"#,
                code::INVALID_REQUEST,
            ),
            (r#"{"id":1,"method":"x"}"#, code::INVALID_REQUEST),
            (r#"{"jsonrpc":"2.0","method":"x"}"#, code::INVALID_REQUEST),
            (
                r#"{"jsonrpc":"2.0","id":null,"method":"x"}"#,
                code::INVALID_REQUEST,
            ),
            (
                r#"{"jsonrpc":"2.0","id":"a","method":"x"}"#,
                code::INVALID_REQUEST,
            ),
            (
                r#"{"jsonrpc":"2.0","id":-1,"method":"x"}"#,
                code::INVALID_REQUEST,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":3}"#,
                code::INVALID_REQUEST,
            ),
            (r#"{"jsonrpc":"2.0","id":1}"#, code::INVALID_REQUEST),
            (
                r#"{"jsonrpc":"2.0","id":1,"result":1,"error":{"code":1,"message":"m"}}"#,
                code::INVALID_REQUEST,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"error":{"message":"m"}}"#,
                code::INVALID_REQUEST,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"result":1,"warnings":3}"#,
                code::INVALID_REQUEST,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"result":1,"warnings":[{"code":"a.b"}]}"#,
                code::INVALID_REQUEST,
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(decode_line(line).unwrap_err().code, expected, "{line}");
        }
    }
}
