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

/// The Usage dialog's numbers, as the old web UI's renderUsage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
  pub sub: String,
  /// (label, value, note)
  pub cards: Vec<(&'static str, String, String)>,
  /// Pane, its id and workspace, cache misses, then the seven numbers.
  pub rows: Vec<UsageRow>,
  pub total: Option<[String; 7]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
  pub name: String,
  pub muted: String,
  pub warnings: u64,
  pub cells: [String; 7],
}

pub const USAGE_COLUMNS: [&str; 8] = ["Pane", "Requests", "Hit", "Cache read", "Cache write", "Uncached", "Output", "Cost"];

fn pct(a: u64, b: u64) -> u64 {
  if b == 0 { 0 } else { (a as f64 / b as f64 * 100.0).round() as u64 }
}

pub fn usage(s: &UiState) -> Usage {
  let c = &s.cache;
  let prompt = c.cache_read + c.cache_write + c.uncached_input;
  let hit = pct(c.cache_read, prompt);
  let saved = if c.no_cache_cost_usd > 0.0 { ((1.0 - c.cost_usd / c.no_cache_cost_usd) * 100.0).round() } else { 0.0 };
  let sub = if s.proxy_url.is_some() { format!("All panes since YMUX started · {} requests", c.requests) } else { "The cache proxy is off".into() };
  let cards = vec![
    ("Cache read", fmt_tok(c.cache_read), format!("{hit}% of input")),
    ("Cache write", fmt_tok(c.cache_write), if prompt > 0 { format!("{}% of input", pct(c.cache_write, prompt)) } else { String::new() }),
    ("Uncached / output", format!("{} / {}", fmt_tok(c.uncached_input), fmt_tok(c.output)), String::new()),
    (
      "Cost",
      fmt_usd(c.cost_usd),
      if c.no_cache_cost_usd > 0.0 { format!("{} without cache, {saved}% saved", fmt_usd(c.no_cache_cost_usd)) } else { "API-equivalent".into() },
    ),
  ];
  let mut panes: Vec<(&PaneV, &Ws, &PaneCache)> =
    s.workspaces.iter().flat_map(|w| w.panes.iter().filter_map(move |p| p.cache.as_ref().filter(|c| c.requests > 0).map(|c| (p, w, c)))).collect();
  panes.sort_by(|a, b| b.2.cost_usd.total_cmp(&a.2.cost_usd));
  let mut rows: Vec<UsageRow> = panes
    .iter()
    .map(|(p, w, c)| UsageRow {
      name: pane_name(p),
      muted: format!("{} · {}", p.id, w.name),
      warnings: c.warnings,
      cells: [
        c.requests.to_string(),
        format!("{}%", (c.hit_rate * 100.0).round()),
        fmt_tok(c.cache_read),
        fmt_tok(c.cache_write),
        fmt_tok(c.uncached_input),
        fmt_tok(c.output),
        fmt_usd(c.cost_usd),
      ],
    })
    .collect();
  let sum = |f: fn(&PaneCache) -> u64| panes.iter().map(|(_, _, c)| f(c)).sum::<u64>();
  let gone_req = c.requests.saturating_sub(sum(|c| c.requests));
  if gone_req > 0 {
    let (r, w, u, o) = (
      c.cache_read.saturating_sub(sum(|c| c.cache_read)),
      c.cache_write.saturating_sub(sum(|c| c.cache_write)),
      c.uncached_input.saturating_sub(sum(|c| c.uncached_input)),
      c.output.saturating_sub(sum(|c| c.output)),
    );
    let cost = c.cost_usd - panes.iter().map(|(_, _, c)| c.cost_usd).sum::<f64>();
    let gp = r + w + u;
    rows.push(UsageRow {
      name: String::new(),
      muted: "Closed panes".into(),
      warnings: 0,
      cells: [gone_req.to_string(), if gp > 0 { format!("{}%", pct(r, gp)) } else { "-".into() }, fmt_tok(r), fmt_tok(w), fmt_tok(u), fmt_tok(o), fmt_usd(cost.max(0.0))],
    });
  }
  let total = (!rows.is_empty()).then(|| {
    [c.requests.to_string(), format!("{hit}%"), fmt_tok(c.cache_read), fmt_tok(c.cache_write), fmt_tok(c.uncached_input), fmt_tok(c.output), fmt_usd(c.cost_usd)]
  });
  Usage { sub, cards, rows, total }
}

/// What the Usage dialog shows: this run (the proxy's ledger), or the
/// history kept on disk over a range of days.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
  #[default]
  Run,
  Today,
  Week,
  Month,
  All,
}

impl Period {
  pub const ALL: [Period; 5] = [Period::Run, Period::Today, Period::Week, Period::Month, Period::All];

  pub fn label(self) -> &'static str {
    match self {
      Period::Run => "This run",
      Period::Today => "Today",
      Period::Week => "7 days",
      Period::Month => "30 days",
      Period::All => "All time",
    }
  }

  /// Days of history to read: None for this run; Some(None) for all time.
  pub fn days(self) -> Option<Option<usize>> {
    match self {
      Period::Run => None,
      Period::Today => Some(Some(1)),
      Period::Week => Some(Some(7)),
      Period::Month => Some(Some(30)),
      Period::All => Some(None),
    }
  }
}

/// One bar of the daily chart: tokens read from the cache, and the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
  pub label: String,
  pub cached: u64,
  pub rest: u64,
  pub help: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BreakRow {
  pub name: String,
  pub cells: [String; 5],
}

pub const BREAK_COLUMNS: [&str; 5] = ["Tokens", "Share", "Hit", "Cost", "Saved"];

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryView {
  pub sub: String,
  pub cards: Vec<(&'static str, String, String)>,
  /// Empty for a single day.
  pub bars: Vec<Bar>,
  pub by_agent: Vec<BreakRow>,
  pub by_model: Vec<BreakRow>,
}

/// An agent label as people know it.
pub fn agent_name(label: &str) -> String {
  match label {
    "claude" => "Claude Code",
    "codex" => "Codex",
    "gemini" => "Gemini CLI",
    "opencode" => "OpenCode",
    "aider" => "Aider",
    "codeply" => "Codeply",
    "agent" => "Other agents",
    "shell" => "Shell",
    "program" => "Other programs",
    other => return if other == "other" { "Closed panes".into() } else { other.to_string() },
  }
  .into()
}

fn short_day(d: &str) -> String {
  const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  let mut it = d.split('-').skip(1).filter_map(|x| x.parse::<usize>().ok());
  match (it.next(), it.next()) {
    (Some(m @ 1..=12), Some(day)) => format!("{} {day}", M[m - 1]),
    _ => d.to_string(),
  }
}

fn break_rows(v: &[(String, crate::history::Totals)], all: u64, name: fn(&str) -> String) -> Vec<BreakRow> {
  v.iter()
    .filter(|(_, t)| t.tokens() > 0 || t.requests > 0)
    .map(|(n, t)| BreakRow {
      name: name(n),
      cells: [fmt_tok(t.tokens()), format!("{}%", pct(t.tokens(), all)), format!("{}%", pct(t.cache_read, t.prompt())), fmt_usd(t.cost), fmt_usd(t.saved())],
    })
    .collect()
}

/// The history over a period, as the dialog shows it. Long ranges chart
/// a bar per week so bars stay wide enough to read.
pub fn history_view(rep: &crate::history::Report, period: Period) -> HistoryView {
  let t = &rep.total;
  let saved_pct = if t.no_cache_cost > 0.0 { (t.saved() / t.no_cache_cost * 100.0).round() } else { 0.0 };
  let sub = match period {
    Period::All => match rep.days.first() {
      Some((d, _)) => format!("Since {} · {} requests", short_day(d), t.requests),
      None => String::new(),
    },
    p => format!("{} · {} requests", p.label(), t.requests),
  };
  let cards = vec![
    ("Tokens processed", fmt_tok(t.tokens()), format!("{} in · {} out", fmt_tok(t.prompt()), fmt_tok(t.output))),
    ("Cache hit rate", format!("{}%", pct(t.cache_read, t.prompt())), format!("{} read from cache", fmt_tok(t.cache_read))),
    ("Cost", fmt_usd(t.cost), "API-equivalent".into()),
    ("Saved by cache", fmt_usd(t.saved()), if t.no_cache_cost > 0.0 { format!("{saved_pct}% of {}", fmt_usd(t.no_cache_cost)) } else { String::new() }),
  ];
  let mut bars = Vec::new();
  if rep.days.len() > 1 {
    let step = if rep.days.len() > 62 { 7 } else { 1 };
    // Group from the newest day back, so the last bar ends today.
    let n = rep.days.len();
    let first = n % step;
    let mut chunks: Vec<&[(String, crate::history::Totals)]> = Vec::new();
    if first > 0 {
      chunks.push(&rep.days[..first]);
    }
    chunks.extend(rep.days[first..].chunks(step));
    for c in chunks {
      let mut sum = crate::history::Totals::default();
      for (_, d) in c {
        sum.merge(d);
      }
      let (a, b) = (&c[0].0, &c[c.len() - 1].0);
      let label = if a == b { short_day(a) } else { format!("{} – {}", short_day(a), short_day(b)) };
      let help = format!("{label}\n{} tokens · {}% cached · {}", fmt_tok(sum.tokens()), pct(sum.cache_read, sum.prompt()), fmt_usd(sum.cost));
      bars.push(Bar { label, cached: sum.cache_read, rest: sum.tokens() - sum.cache_read, help });
    }
  }
  let all = t.tokens();
  HistoryView { sub, cards, bars, by_agent: break_rows(&rep.agents, all, agent_name), by_model: break_rows(&rep.models, all, |m| m.to_string()) }
}

/// Splits a typed command like a shell would, keeping quoted parts whole.
pub fn split_command(s: &str) -> Vec<String> {
  crate::hub::split_command(s)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn history_cards_bars_and_breakdowns() {
    use crate::history::{Report, Totals};
    let day = |r: u64, cr: u64| Totals { requests: r, input: 100, cache_read: cr, output: 50, cost: 1.0, no_cache_cost: 3.0, ..Default::default() };
    let rep = Report {
      days: vec![("2026-12-05".into(), day(1, 900)), ("2026-12-06".into(), day(2, 400))],
      total: Totals { requests: 3, input: 200, cache_read: 1300, output: 100, cost: 2.0, no_cache_cost: 6.0, ..Default::default() },
      agents: vec![("claude".into(), day(3, 1300)), ("shell".into(), Totals::default())],
      models: vec![("claude-opus-5-5".into(), day(3, 1300))],
    };
    let v = history_view(&rep, Period::Week);
    assert_eq!(v.sub, "7 days · 3 requests");
    assert_eq!(v.cards[0].1, "1.6k");
    assert_eq!(v.cards[1].1, "87%");
    assert_eq!(v.cards[3], ("Saved by cache", "$4.00".to_string(), "67% of $6.00".to_string()));
    assert_eq!(v.bars.len(), 2);
    assert_eq!(v.bars[0].label, "Dec 5");
    assert_eq!((v.bars[0].cached, v.bars[0].rest), (900, 150));
    // Rows without usage are left out; names read as people know them.
    assert_eq!(v.by_agent.len(), 1);
    assert_eq!(v.by_agent[0].name, "Claude Code");
    assert_eq!(v.by_model[0].name, "claude-opus-5-5");
    // One day: no chart. A long range: a bar per week, the last ending today.
    assert!(history_view(&Report { days: vec![("2026-12-06".into(), day(1, 1))], ..rep.clone() }, Period::Today).bars.is_empty());
    let long = Report { days: (0..100).map(|i| (format!("2026-08-{:02}", i % 28 + 1), day(1, 1))).collect(), ..rep };
    let bars = history_view(&long, Period::All).bars;
    assert_eq!(bars.len(), 15);
    assert_eq!(bars[1..].iter().map(|b| b.cached).collect::<Vec<_>>(), vec![7; 14]);
    assert_eq!(bars[0].cached, 2);
  }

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
  fn usage_report() {
    let v = serde_json::json!({
      "proxy_url": "http://127.0.0.1:1",
      "cache": {"cache_read": 900, "cache_write": 50, "uncached_input": 50, "output": 30, "requests": 5, "cost_usd": 0.5, "no_cache_cost_usd": 2.0},
      "workspaces": [{"id": "w1", "name": "ws1", "panes": [
        {"id": "p1", "agent": "claude", "cache": {"requests": 3, "hit_rate": 0.9, "cost_usd": 0.4, "cache_read": 800, "warnings": 1}},
        {"id": "p2", "display": "bash"}]}],
    });
    let u = usage(&serde_json::from_value(v).unwrap());
    assert_eq!(u.sub, "All panes since YMUX started · 5 requests");
    assert_eq!(u.cards[0], ("Cache read", "900".to_string(), "90% of input".to_string()));
    assert_eq!(u.cards[3].2, "$2.00 without cache, 75% saved");
    assert_eq!(u.rows.len(), 2, "the pane with requests, then closed panes");
    assert_eq!((u.rows[0].name.as_str(), u.rows[0].warnings), ("Claude Code", 1));
    assert_eq!(u.rows[1].muted, "Closed panes");
    assert_eq!(u.rows[1].cells[0], "2");
    assert_eq!(u.total.unwrap()[1], "90%");
    assert_eq!(usage(&UiState::default()).sub, "The cache proxy is off");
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
