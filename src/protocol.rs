//! Wire format of the control socket.
//!
//! One JSON object per line in each direction:
//!
//! ```text
//! -> {"id": 1, "method": "pane.send", "params": {"pane": "p2", "text": "ls", "enter": true}}
//! <- {"id": 1, "result": {...}}
//! <- {"id": 1, "error": {"message": "no pane p9"}}
//! ```
//!
//! `events.subscribe` turns the connection into a stream: after the result,
//! the server writes `{"event": {...}}` lines until the client disconnects.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
  #[serde(default)]
  pub id: u64,
  pub method: String,
  #[serde(default)]
  pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
  pub id: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub result: Option<Value>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub error: Option<ErrorBody>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
  pub message: String,
}

impl Response {
  pub fn ok(id: u64, result: Value) -> Response {
    Response { id, result: Some(result), error: None }
  }
  pub fn err(id: u64, message: impl Into<String>) -> Response {
    Response { id, result: None, error: Some(ErrorBody { message: message.into() }) }
  }
}

/// Every method the server answers, with a one-line description. `ymux
/// methods` prints this table, and the skill file documents the same set.
pub const METHODS: &[(&str, &str)] = &[
  ("ping", "liveness check"),
  ("info", "version, socket, proxy url, counts"),
  ("app.raise", "bring the app window forward; false when this server has no window"),
  ("workspace.list", "all workspaces with their panes"),
  ("workspace.new", "{name?, cwd?} create a workspace (with a shell pane unless cmd is given)"),
  ("workspace.select", "{workspace} make it the visible one"),
  ("workspace.rename", "{workspace, name}"),
  ("workspace.close", "{workspace} close it and every pane in it"),
  ("pane.list", "{workspace?} panes with state, agent, attention, status pills"),
  ("pane.new", "{workspace?, target?, split?, cmd?, cwd?, name?, env?, prompt?, parent?, focus?, proxy?}"),
  ("pane.close", "{pane}"),
  ("pane.focus", "{pane}"),
  ("pane.rename", "{pane, name}"),
  ("pane.send", "{pane, text?, keys?, enter?} type into a pane"),
  ("pane.control", "{pane, action, arg?, wait_ms?} model/effort/mode/compact/clear/fast/slash/run/interrupt in an agent"),
  ("pane.read", "{pane, lines?, scrollback?} screen text"),
  ("pane.wait", "{pane, until: idle|done|exit|text, pattern?, quiet_ms?, timeout_ms?}"),
  ("pane.resize", "{pane, rows, cols}"),
  ("browser.open", "{url, workspace?, target?, split?, focus?} open a browser pane"),
  ("browser.navigate", "{pane, url}"),
  ("layout.ratio", "{workspace?, path, ratio} set a split's ratio (paths from ui.state)"),
  ("ui.state", "everything the GUI draws, in one snapshot"),
  ("notify", "{pane?, title?, body} raise a notification (attention ring)"),
  ("status.set", "{pane, key, value?, color?} sidebar status pill; no value removes it"),
  ("msg.send", "{from?, to, text, type?} message another pane (or * for the workspace)"),
  ("msg.inbox", "{pane, wait_ms?, keep?} read (and by default drain) a pane's messages"),
  ("hook", "{pane, source, payload} agent hook event (Claude Code, Codex)"),
  ("cache.stats", "{pane?} prompt-cache usage seen by the proxy"),
  ("cache.config", "{pane?, mode?: observe|optimize, keepalive?} proxy behaviour"),
  ("usage.history", "{days?} tokens, cache hit rate, cost and savings per day, agent and model, kept across runs"),
  ("events.subscribe", "stream notifications, messages and state changes"),
];
