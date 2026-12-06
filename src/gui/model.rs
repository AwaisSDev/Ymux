//! The hub's `ui_state()` snapshot as typed data, and the small formatting
//! rules the web UI used (pane names, state words, `~` paths, token counts).

use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct UiState {
  pub version: String,
  pub active: Option<String>,
  pub workspaces: Vec<Ws>,
  pub notifications: Vec<Note>,
  pub proxy_url: Option<String>,
  pub cache: Totals,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ws {
  pub id: String,
  pub name: String,
  pub cwd: String,
  pub layout: Option<Node>,
  pub focus: Option<String>,
  pub panes: Vec<PaneV>,
  pub browsers: Vec<BrowserV>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Node {
  Leaf { pane: String },
  Split { split: String, ratio: f32, path: String, a: Box<Node>, b: Box<Node> },
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pill {
  pub value: String,
  pub color: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PaneCache {
  pub requests: u64,
  pub hit_rate: f64,
  pub cost_usd: f64,
  pub cache_read: u64,
  pub cache_write: u64,
  pub uncached_input: u64,
  pub output: u64,
  pub warnings: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct PaneV {
  pub id: String,
  pub name: Option<String>,
  pub display: String,
  pub agent: String,
  pub cwd: String,
  pub branch: Option<String>,
  pub state: String,
  pub attention: bool,
  pub status: BTreeMap<String, Pill>,
  pub exit_code: Option<u32>,
  pub unread: u64,
  pub cache: Option<PaneCache>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct BrowserV {
  pub id: String,
  pub url: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Note {
  pub pane: Option<String>,
  pub title: String,
  pub body: String,
  pub at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Totals {
  pub cost_usd: f64,
  pub no_cache_cost_usd: f64,
  pub cache_read: u64,
  pub cache_write: u64,
  pub uncached_input: u64,
  pub output: u64,
  pub requests: u64,
}

impl UiState {
  pub fn active_ws(&self) -> Option<&Ws> {
    self.workspaces.iter().find(|w| Some(&w.id) == self.active.as_ref())
  }

  pub fn pane(&self, id: &str) -> Option<&PaneV> {
    self.workspaces.iter().flat_map(|w| &w.panes).find(|p| p.id == id)
  }

  pub fn browser(&self, id: &str) -> Option<&BrowserV> {
    self.workspaces.iter().flat_map(|w| &w.browsers).find(|b| b.id == id)
  }

  /// Panes waiting on the person.
  pub fn attention_count(&self) -> usize {
    self.workspaces.iter().flat_map(|w| &w.panes).filter(|p| p.attention).count()
  }

  /// "98% cached", or "" before any request ("off" without the proxy).
  pub fn usage_meta(&self) -> String {
    if self.proxy_url.is_none() {
      return "off".into();
    }
    let c = &self.cache;
    let prompt = c.cache_read + c.cache_write + c.uncached_input;
    if prompt == 0 { String::new() } else { format!("{}% cached", (c.cache_read as f64 / prompt as f64 * 100.0).round()) }
  }
}

impl Node {
  /// The ratio of the split at `path`.
  pub fn ratio_at(&self, path: &str) -> Option<f32> {
    match self {
      Node::Leaf { .. } => None,
      Node::Split { ratio, path: p, a, b, .. } => {
        if p == path {
          Some(*ratio)
        } else {
          a.ratio_at(path).or_else(|| b.ratio_at(path))
        }
      }
    }
  }

  pub fn set_ratio(&mut self, path: &str, r: f32) {
    if let Node::Split { ratio, path: p, a, b, .. } = self {
      if p == path {
        *ratio = r;
      } else {
        a.set_ratio(path, r);
        b.set_ratio(path, r);
      }
    }
  }

  pub fn panes(&self) -> Vec<String> {
    match self {
      Node::Leaf { pane } => vec![pane.clone()],
      Node::Split { a, b, .. } => {
        let mut v = a.panes();
        v.extend(b.panes());
        v
      }
    }
  }
}

pub const AGENTS: [(&str, &str); 5] = [("claude", "Claude Code"), ("codex", "Codex"), ("gemini", "Gemini CLI"), ("opencode", "OpenCode"), ("aider", "Aider")];

/// What a pane is called: its own name, else the agent, else the program.
pub fn pane_name(p: &PaneV) -> String {
  if let Some(n) = &p.name {
    return n.clone();
  }
  if p.agent == "codeply" {
    return "Codeply".into();
  }
  AGENTS.iter().find(|(a, _)| *a == p.agent).map(|(_, l)| l.to_string()).unwrap_or_else(|| p.display.clone())
}

pub fn state_text(state: &str) -> &'static str {
  match state {
    "working" => "Running",
    "done" => "Done",
    "needs-input" => "Needs you",
    "exited" => "Exited",
    _ => "",
  }
}

/// The home directory as `~`.
pub fn tilde(p: &str) -> String {
  let home = |rest: &str| -> Option<usize> {
    let i = rest.find(['/', '\\']).unwrap_or(rest.len());
    (i > 0).then_some(i)
  };
  for prefix in ["/home/", "/Users/"] {
    if let Some(rest) = p.strip_prefix(prefix) {
      if let Some(i) = home(rest) {
        return format!("~{}", &rest[i..]);
      }
    }
  }
  let b = p.as_bytes();
  if b.len() > 9 && b[1] == b':' && p[2..].to_ascii_lowercase().starts_with("\\users\\") {
    if let Some(i) = home(&p[9..]) {
      return format!("~{}", &p[9 + i..]);
    }
  }
  p.to_string()
}

pub fn fmt_tok(n: u64) -> String {
  if n >= 1_000_000 {
    format!("{:.2}M", n as f64 / 1e6)
  } else if n >= 1_000 {
    format!("{:.1}k", n as f64 / 1e3)
  } else {
    n.to_string()
  }
}

pub fn fmt_usd(n: f64) -> String {
  format!("${n:.2}")
}

pub fn host_of(url: &str) -> String {
  let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
  let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
  if host.is_empty() { url.to_string() } else { host.to_string() }
}

/// Splits a typed command like a shell would, keeping quoted parts whole.
pub fn split_command(s: &str) -> Vec<String> {
  crate::hub::split_command(s)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn reads_the_hub_snapshot() {
    let v = serde_json::json!({
      "version": "0.1.1", "active": "w1",
      "workspaces": [{"id": "w1", "name": "ws1", "cwd": "/home/a/src", "focus": "p2",
        "layout": {"split": "right", "ratio": 0.5, "path": "", "a": {"pane": "p1"}, "b": {"pane": "p2"}},
        "panes": [{"id": "p1", "agent": "claude", "display": "x", "state": "working", "attention": true, "status": {"phase": {"value": "testing"}}},
                  {"id": "p2", "name": "tests", "agent": "shell", "display": "bash", "state": "idle", "cache": {"requests": 3, "hit_rate": 0.5}}],
        "browsers": []}],
      "notifications": [], "proxy_url": "http://127.0.0.1:1",
      "cache": {"cache_read": 98, "cache_write": 1, "uncached_input": 1},
      "platform": {"os": "linux"},
    });
    let s: UiState = serde_json::from_value(v).unwrap();
    let w = s.active_ws().unwrap();
    assert_eq!(w.layout.as_ref().unwrap().panes(), vec!["p1", "p2"]);
    let mut l = w.layout.clone().unwrap();
    assert_eq!(l.ratio_at(""), Some(0.5));
    l.set_ratio("", 0.3);
    assert_eq!(l.ratio_at(""), Some(0.3));
    assert_eq!(l.ratio_at("a"), None);
    assert_eq!(pane_name(&w.panes[0]), "Claude Code");
    assert_eq!(pane_name(&w.panes[1]), "tests");
    assert_eq!(s.attention_count(), 1);
    assert_eq!(s.usage_meta(), "98% cached");
    assert_eq!(w.panes[0].status["phase"].value, "testing");
  }

  #[test]
  fn formatting() {
    assert_eq!(tilde("/home/ann/src/ymux"), "~/src/ymux");
    assert_eq!(tilde("/Users/ann"), "~");
    assert_eq!(tilde("C:\\Users\\ann\\code"), "~\\code");
    assert_eq!(tilde("/opt/x"), "/opt/x");
    assert_eq!(fmt_tok(1_234_567), "1.23M");
    assert_eq!(fmt_tok(48_200), "48.2k");
    assert_eq!(fmt_tok(12), "12");
    assert_eq!(fmt_usd(0.4123), "$0.41");
    assert_eq!(host_of("http://localhost:3000/x"), "localhost:3000");
    assert_eq!(state_text("needs-input"), "Needs you");
  }
}
