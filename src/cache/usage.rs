//! Token usage, cost and cache-health accounting.
//!
//! Ported from the Codeply Rust harness (`harness/src/usage.rs`). The proxy
//! sees requests from many programs at once (Claude Code alone sends main
//! loop, subagent and small-model requests), so the health check is keyed by
//! *lineage*: a hash of model, system, tools and first message. A request is
//! only compared with the previous request of the same conversation.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Usage {
  pub input: u64,
  pub cache_read: u64,
  pub cache_write_5m: u64,
  pub cache_write_1h: u64,
  pub output: u64,
}

impl Usage {
  pub fn from_value(v: &Value) -> Usage {
    let n = |k: &str| v[k].as_u64().unwrap_or(0);
    let write = n("cache_creation_input_tokens");
    let w5 = v["cache_creation"]["ephemeral_5m_input_tokens"].as_u64();
    let w1 = v["cache_creation"]["ephemeral_1h_input_tokens"].as_u64();
    let (cache_write_5m, cache_write_1h) = match (w5, w1) {
      (None, None) => (write, 0),
      (a, b) => (a.unwrap_or(0), b.unwrap_or(0)),
    };
    Usage { input: n("input_tokens"), cache_read: n("cache_read_input_tokens"), cache_write_5m, cache_write_1h, output: n("output_tokens") }
  }

  /// Merges a later usage report of the same response (streaming sends
  /// input counts in `message_start` and output in `message_delta`; a delta
  /// may repeat input counts, so non-zero values win).
  pub fn merge(&mut self, o: &Usage) {
    let pick = |a: &mut u64, b: u64| {
      if b > 0 {
        *a = b;
      }
    };
    pick(&mut self.input, o.input);
    pick(&mut self.cache_read, o.cache_read);
    pick(&mut self.cache_write_5m, o.cache_write_5m);
    pick(&mut self.cache_write_1h, o.cache_write_1h);
    pick(&mut self.output, o.output);
  }

  pub fn prompt_tokens(&self) -> u64 {
    self.input + self.cache_read + self.cache_write_5m + self.cache_write_1h
  }

  pub fn hit_rate(&self) -> f64 {
    let p = self.prompt_tokens();
    if p == 0 { 0.0 } else { self.cache_read as f64 / p as f64 }
  }

  pub fn add(&mut self, o: &Usage) {
    self.input += o.input;
    self.cache_read += o.cache_read;
    self.cache_write_5m += o.cache_write_5m;
    self.cache_write_1h += o.cache_write_1h;
    self.output += o.output;
  }
}

/// USD per million tokens: input, output, 5m write, 1h write, cache read.
pub fn prices(model: &str) -> (f64, f64, f64, f64, f64) {
  if model.starts_with("claude-haiku-5-5") {
    (0.10, 0.50, 0.125, 0.20, 0.01)
  } else if model.starts_with("claude-opus-5-5") {
    (4.0, 20.0, 5.0, 8.0, 0.20)
  } else if model.starts_with("claude-fable-5-2") || model.starts_with("claude-mythos-5-2") {
    (8.0, 40.0, 10.0, 16.0, 0.20)
  } else {
    // claude-sonnet-5-5 and unknown models.
    (2.0, 10.0, 2.50, 4.0, 0.10)
  }
}

fn tier(model: &str, u: &Usage) -> f64 {
  // Claude Haiku 5.5 bills a prompt over 100K tokens at 5x its base rates.
  if model.starts_with("claude-haiku-5-5") && u.prompt_tokens() > 100_000 { 5.0 } else { 1.0 }
}

pub fn cost(model: &str, u: &Usage) -> f64 {
  cost_parts(model, u).iter().sum()
}

/// (uncached input, cache writes, cache reads, output) in USD.
pub fn cost_parts(model: &str, u: &Usage) -> [f64; 4] {
  let (i, o, w5, w1, r) = prices(model);
  let m = tier(model, u) / 1_000_000.0;
  [
    u.input as f64 * i * m,
    (u.cache_write_5m as f64 * w5 + u.cache_write_1h as f64 * w1) * m,
    u.cache_read as f64 * r * m,
    u.output as f64 * o * m,
  ]
}

/// What the same tokens would have cost with no caching at all.
pub fn uncached_cost(model: &str, u: &Usage) -> f64 {
  let (i, o, ..) = prices(model);
  tier(model, u) * (u.prompt_tokens() as f64 * i + u.output as f64 * o) / 1_000_000.0
}

pub fn human(n: u64) -> String {
  if n >= 1_000_000 {
    format!("{:.2}M", n as f64 / 1e6)
  } else if n >= 1000 {
    format!("{:.1}k", n as f64 / 1e3)
  } else {
    n.to_string()
  }
}

/// Per-pane accounting.
#[derive(Default, Debug)]
pub struct Ledger {
  pub requests: u64,
  pub keepalives: u64,
  pub total: Usage,
  pub spent: f64,
  pub uncached: f64,
  pub keepalive_spent: f64,
  pub warnings: u64,
  pub last_warning: Option<String>,
  pub last: Option<(String, Usage)>,
  pub by_model: HashMap<String, Usage>,
  lineages: HashMap<u64, (u64, Instant)>,
}

#[derive(Serialize, Debug, Clone)]
pub struct LedgerSnapshot {
  pub requests: u64,
  pub keepalives: u64,
  pub prompt_tokens: u64,
  pub cache_read: u64,
  pub cache_write: u64,
  pub uncached_input: u64,
  pub output: u64,
  pub hit_rate: f64,
  pub cost_usd: f64,
  pub no_cache_cost_usd: f64,
  pub saved_pct: f64,
  pub keepalive_cost_usd: f64,
  pub cache_warnings: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub last_warning: Option<String>,
  pub models: Vec<String>,
}

impl Ledger {
  /// Records one response. Returns a warning when, inside the TTL, the
  /// cache read covers far less than the previous request of the same
  /// conversation left in cache.
  pub fn record(&mut self, model: &str, lineage: u64, u: &Usage, started: Instant, ttl: Duration, keepalive: bool) -> Option<String> {
    let c = cost(model, u);
    if keepalive {
      self.keepalives += 1;
      self.keepalive_spent += c;
    } else {
      self.requests += 1;
    }
    self.total.add(u);
    self.spent += c;
    self.uncached += uncached_cost(model, u);
    self.by_model.entry(model.to_string()).or_default().add(u);
    self.last = Some((model.to_string(), *u));
    let warning = self.check(lineage, u, started, ttl);
    self.lineages.insert(lineage, (u.prompt_tokens(), started));
    if let Some(w) = &warning {
      self.warnings += 1;
      self.last_warning = Some(w.clone());
    }
    warning
  }

  fn check(&self, lineage: u64, u: &Usage, started: Instant, ttl: Duration) -> Option<String> {
    let (prev_tokens, prev_start) = *self.lineages.get(&lineage)?;
    // Leave a margin: entries can expire a little early under load.
    if started.saturating_duration_since(prev_start) + Duration::from_secs(10) > ttl || prev_tokens < 1024 {
      return None;
    }
    if (u.cache_read as f64) < 0.8 * prev_tokens as f64 {
      return Some(format!(
        "cache miss: read {} of ~{} tokens the previous request of this conversation cached (inside the TTL); something before the breakpoint changed",
        human(u.cache_read),
        human(prev_tokens)
      ));
    }
    None
  }

  pub fn snapshot(&self) -> LedgerSnapshot {
    let t = &self.total;
    LedgerSnapshot {
      requests: self.requests,
      keepalives: self.keepalives,
      prompt_tokens: t.prompt_tokens(),
      cache_read: t.cache_read,
      cache_write: t.cache_write_5m + t.cache_write_1h,
      uncached_input: t.input,
      output: t.output,
      hit_rate: t.hit_rate(),
      cost_usd: self.spent,
      no_cache_cost_usd: self.uncached,
      saved_pct: if self.uncached > 0.0 { (1.0 - self.spent / self.uncached) * 100.0 } else { 0.0 },
      keepalive_cost_usd: self.keepalive_spent,
      cache_warnings: self.warnings,
      last_warning: self.last_warning.clone(),
      models: {
        let mut m: Vec<String> = self.by_model.keys().cloned().collect();
        m.sort();
        m
      },
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn parses_usage_with_ttl_breakdown() {
    let u = Usage::from_value(&json!({
      "input_tokens": 10, "cache_read_input_tokens": 900, "cache_creation_input_tokens": 100,
      "cache_creation": {"ephemeral_5m_input_tokens": 40, "ephemeral_1h_input_tokens": 60}, "output_tokens": 5
    }));
    assert_eq!((u.cache_write_5m, u.cache_write_1h, u.prompt_tokens()), (40, 60, 1010));
    let legacy = Usage::from_value(&json!({"input_tokens": 1, "cache_creation_input_tokens": 7}));
    assert_eq!(legacy.cache_write_5m, 7);
  }

  #[test]
  fn sonnet_cost_and_haiku_long_prompt_tier() {
    let u = Usage { input: 1_000_000, cache_read: 1_000_000, ..Default::default() };
    assert!((cost("claude-sonnet-5-5", &u) - 2.10).abs() < 1e-9);
    let long = Usage { input: 1_000, cache_read: 149_000, output: 1_000, ..Default::default() };
    let base = (1_000.0 * 0.10 + 149_000.0 * 0.01 + 1_000.0 * 0.50) / 1e6;
    assert!((cost("claude-haiku-5-5", &long) - 5.0 * base).abs() < 1e-12);
  }

  #[test]
  fn health_check_is_per_lineage_and_inside_ttl() {
    let mut l = Ledger::default();
    let t0 = Instant::now();
    let ttl = Duration::from_secs(300);
    let first = Usage { input: 50, cache_write_5m: 5000, ..Default::default() };
    assert!(l.record("m", 1, &first, t0, ttl, false).is_none());
    // A different conversation in the same pane (a subagent) is not a miss.
    let other = Usage { input: 50, cache_write_5m: 3000, ..Default::default() };
    assert!(l.record("m", 2, &other, t0 + Duration::from_secs(1), ttl, false).is_none());
    let good = Usage { input: 20, cache_read: 5050, cache_write_5m: 300, ..Default::default() };
    assert!(l.record("m", 1, &good, t0 + Duration::from_secs(5), ttl, false).is_none());
    let bad = Usage { input: 20, cache_write_5m: 5400, ..Default::default() };
    assert!(l.record("m", 1, &bad, t0 + Duration::from_secs(10), ttl, false).is_some());
    let late = Usage { input: 20, cache_write_5m: 5400, ..Default::default() };
    assert!(l.record("m", 1, &late, t0 + Duration::from_secs(400), ttl, false).is_none());
    assert_eq!(l.warnings, 1);
    assert_eq!(l.requests, 5);
  }

  #[test]
  fn merge_keeps_stream_counts() {
    let mut u = Usage::from_value(&json!({"input_tokens": 5, "cache_read_input_tokens": 100, "output_tokens": 1}));
    u.merge(&Usage::from_value(&json!({"output_tokens": 42})));
    assert_eq!((u.input, u.cache_read, u.output), (5, 100, 42));
  }
}
