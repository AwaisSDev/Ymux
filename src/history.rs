//! Token usage kept across runs: every response the cache proxy sees is one
//! line in `<data dir>/usage/YYYY-MM.jsonl`, with the local day, the agent
//! and model, token counts and what it cost (and would have cost without
//! the cache). Nothing else: no prompts, paths or content.
//!
//! The files are the only source of truth. Lines are appended whole, so
//! several YMUX sessions can write at once, and a reader picks up every
//! session's lines by reading each file from where it last stopped.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cache::usage::{Usage, cost, uncached_cost};

/// One response, as stored.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
  /// Unix seconds.
  pub t: u64,
  /// Local day, `YYYY-MM-DD`.
  pub d: String,
  /// Agent label (`claude`, `codex`, ... or `shell` / `program`).
  pub a: String,
  /// Model id.
  pub m: String,
  #[serde(rename = "in")]
  pub input: u64,
  pub cr: u64,
  pub w5: u64,
  pub w1: u64,
  pub out: u64,
  /// Cost in USD at API list prices.
  pub c: f64,
  /// What the same tokens would have cost with no cache.
  pub nc: f64,
  /// A keep-alive ping, not a request.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub ka: bool,
}

impl Record {
  pub fn new(t: u64, day: String, agent: &str, model: &str, u: &Usage, keepalive: bool) -> Record {
    Record {
      t,
      d: day,
      a: agent.to_string(),
      m: model.to_string(),
      input: u.input,
      cr: u.cache_read,
      w5: u.cache_write_5m,
      w1: u.cache_write_1h,
      out: u.output,
      c: cost(model, u),
      nc: uncached_cost(model, u),
      ka: keepalive,
    }
  }
}

/// Sums over some records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Totals {
  pub requests: u64,
  pub keepalives: u64,
  /// Prompt tokens sent without the cache.
  pub input: u64,
  pub cache_read: u64,
  pub cache_write: u64,
  pub output: u64,
  pub cost: f64,
  pub no_cache_cost: f64,
}

impl Totals {
  pub fn add(&mut self, r: &Record) {
    if r.ka {
      self.keepalives += 1;
    } else {
      self.requests += 1;
    }
    self.input += r.input;
    self.cache_read += r.cr;
    self.cache_write += r.w5 + r.w1;
    self.output += r.out;
    self.cost += r.c;
    self.no_cache_cost += r.nc;
  }

  pub fn merge(&mut self, o: &Totals) {
    self.requests += o.requests;
    self.keepalives += o.keepalives;
    self.input += o.input;
    self.cache_read += o.cache_read;
    self.cache_write += o.cache_write;
    self.output += o.output;
    self.cost += o.cost;
    self.no_cache_cost += o.no_cache_cost;
  }

  pub fn prompt(&self) -> u64 {
    self.input + self.cache_read + self.cache_write
  }

  /// Every token processed: prompt and output.
  pub fn tokens(&self) -> u64 {
    self.prompt() + self.output
  }

  /// Share of prompt tokens read from the cache, 0–1.
  pub fn hit_rate(&self) -> f64 {
    let p = self.prompt();
    if p == 0 { 0.0 } else { self.cache_read as f64 / p as f64 }
  }

  /// Dollars the cache saved.
  pub fn saved(&self) -> f64 {
    (self.no_cache_cost - self.cost).max(0.0)
  }

  pub fn to_json(&self) -> Value {
    json!({
      "requests": self.requests, "keepalives": self.keepalives,
      "input": self.input, "cache_read": self.cache_read, "cache_write": self.cache_write, "output": self.output,
      "tokens": self.tokens(), "hit_rate": self.hit_rate(),
      "cost_usd": self.cost, "no_cache_cost_usd": self.no_cache_cost, "saved_usd": self.saved(),
    })
  }
}

#[derive(Clone, Debug, Default)]
struct Day {
  total: Totals,
  agents: BTreeMap<String, Totals>,
  models: BTreeMap<String, Totals>,
}

/// Totals over a range of days, with a row per day (days without usage
/// included, so a chart has no gaps) and breakdowns by agent and model,
/// largest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
  pub days: Vec<(String, Totals)>,
  pub total: Totals,
  pub agents: Vec<(String, Totals)>,
  pub models: Vec<(String, Totals)>,
}

impl Report {
  pub fn to_json(&self) -> Value {
    let named = |v: &[(String, Totals)]| v.iter().map(|(n, t)| { let mut j = t.to_json(); j["name"] = json!(n); j }).collect::<Vec<_>>();
    json!({
      "total": self.total.to_json(),
      "days": self.days.iter().map(|(d, t)| { let mut j = t.to_json(); j["day"] = json!(d); j }).collect::<Vec<_>>(),
      "agents": named(&self.agents),
      "models": named(&self.models),
    })
  }
}

#[derive(Default)]
struct Inner {
  days: BTreeMap<String, Day>,
  /// Bytes of each file already counted.
  read: HashMap<PathBuf, u64>,
}

pub struct History {
  dir: PathBuf,
  inner: Mutex<Inner>,
}

/// Today in local time, `YYYY-MM-DD`.
pub fn today() -> String {
  chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// `n` days ending with `last` (`YYYY-MM-DD`), oldest first.
pub fn days_ending(last: &str, n: usize) -> Vec<String> {
  let Ok(end) = chrono::NaiveDate::parse_from_str(last, "%Y-%m-%d") else { return vec![] };
  (0..n).rev().filter_map(|i| end.checked_sub_days(chrono::Days::new(i as u64))).map(|d| d.format("%Y-%m-%d").to_string()).collect()
}

fn valid_day(d: &str) -> bool {
  chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()
}

fn sorted(m: BTreeMap<String, Totals>) -> Vec<(String, Totals)> {
  let mut v: Vec<_> = m.into_iter().collect();
  v.sort_by(|a, b| b.1.tokens().cmp(&a.1.tokens()).then(a.0.cmp(&b.0)));
  v
}

impl History {
  pub fn new(data_dir: &Path) -> History {
    History { dir: data_dir.join("usage"), inner: Mutex::new(Inner::default()) }
  }

  /// Appends one record to its month's file.
  pub fn append(&self, r: &Record) -> std::io::Result<()> {
    let month = r.d.get(..7).filter(|_| valid_day(&r.d)).unwrap_or("unknown");
    std::fs::create_dir_all(&self.dir)?;
    let mut line = serde_json::to_vec(r).map_err(std::io::Error::other)?;
    line.push(b'\n');
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join(format!("{month}.jsonl")))?;
    // One write per line: appends from several processes don't interleave.
    f.write_all(&line)
  }

  /// Records a response now.
  pub fn record(&self, agent: &str, model: &str, u: &Usage, keepalive: bool) {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = self.append(&Record::new(t, today(), agent, model, u, keepalive));
  }

  /// Counts lines written since the last read (by any session).
  fn refresh(&self, inner: &mut Inner) {
    let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
    for e in entries.flatten() {
      let path = e.path();
      if path.extension().and_then(|x| x.to_str()) != Some("jsonl") {
        continue;
      }
      let from = inner.read.get(&path).copied().unwrap_or(0);
      let Ok(mut f) = std::fs::File::open(&path) else { continue };
      if f.metadata().map(|m| m.len()).unwrap_or(0) <= from || f.seek(SeekFrom::Start(from)).is_err() {
        continue;
      }
      let mut buf = Vec::new();
      if f.read_to_end(&mut buf).is_err() {
        continue;
      }
      // Only whole lines: a line being written is counted next time.
      let Some(end) = buf.iter().rposition(|&b| b == b'\n') else { continue };
      for line in buf[..end].split(|&b| b == b'\n') {
        let Ok(r) = serde_json::from_slice::<Record>(line) else { continue };
        if !valid_day(&r.d) {
          continue;
        }
        let day = inner.days.entry(r.d.clone()).or_default();
        day.total.add(&r);
        day.agents.entry(r.a.clone()).or_default().add(&r);
        day.models.entry(r.m.clone()).or_default().add(&r);
      }
      inner.read.insert(path, from + end as u64 + 1);
    }
  }

  /// Usage over `days` days ending today, or every day with usage.
  pub fn report(&self, days: Option<usize>) -> Report {
    self.report_until(&today(), days)
  }

  pub fn report_until(&self, last: &str, days: Option<usize>) -> Report {
    let mut inner = self.inner.lock().unwrap();
    self.refresh(&mut inner);
    let range: Vec<String> = match days {
      Some(n) => days_ending(last, n.max(1)),
      None => match inner.days.keys().next() {
        Some(first) if first.as_str() <= last => {
          let n = chrono::NaiveDate::parse_from_str(last, "%Y-%m-%d").ok().zip(chrono::NaiveDate::parse_from_str(first, "%Y-%m-%d").ok()).map(|(l, f)| (l - f).num_days() + 1).unwrap_or(1);
          days_ending(last, n.clamp(1, 3660) as usize)
        }
        _ => days_ending(last, 1),
      },
    };
    let mut rep = Report::default();
    let (mut agents, mut models) = (BTreeMap::<String, Totals>::new(), BTreeMap::<String, Totals>::new());
    for d in range {
      let day = inner.days.get(&d).cloned().unwrap_or_default();
      rep.total.merge(&day.total);
      for (k, t) in &day.agents {
        agents.entry(k.clone()).or_default().merge(t);
      }
      for (k, t) in &day.models {
        models.entry(k.clone()).or_default().merge(t);
      }
      rep.days.push((d, day.total));
    }
    rep.agents = sorted(agents);
    rep.models = sorted(models);
    rep
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ymux-history-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
  }

  fn rec(day: &str, agent: &str, model: &str, u: Usage) -> Record {
    Record::new(0, day.into(), agent, model, &u, false)
  }

  #[test]
  fn records_add_up_by_day_agent_and_model() {
    let d = dir("sum");
    let h = History::new(&d);
    let u = Usage { input: 100, cache_read: 900, cache_write_5m: 50, output: 20, ..Default::default() };
    h.append(&rec("2026-12-05", "claude", "claude-opus-5-5", u)).unwrap();
    h.append(&rec("2026-12-06", "claude", "claude-opus-5-5", u)).unwrap();
    h.append(&rec("2026-12-06", "codex", "claude-sonnet-5-5", u)).unwrap();
    h.append(&Record { ka: true, ..rec("2026-12-06", "claude", "claude-opus-5-5", Usage { cache_read: 10, ..Default::default() }) }).unwrap();
    let r = h.report_until("2026-12-06", Some(7));
    assert_eq!(r.days.len(), 7);
    assert_eq!(r.days[0].0, "2026-11-30");
    assert_eq!(r.days[5].1.requests, 1);
    assert_eq!(r.days[6].1.requests, 2);
    assert_eq!(r.total.requests, 3);
    assert_eq!(r.total.keepalives, 1);
    assert_eq!(r.total.tokens(), 3 * 1070 + 10);
    assert_eq!(r.agents[0].0, "claude");
    assert_eq!(r.agents[0].1.requests, 2);
    assert_eq!(r.models.len(), 2);
    assert!((r.total.hit_rate() - 2710.0 / 3160.0).abs() < 1e-9);
    assert!(r.total.saved() > 0.0 && r.total.cost < r.total.no_cache_cost);
    // A narrower range counts only its days.
    assert_eq!(h.report_until("2026-12-06", Some(1)).total.requests, 2);
    let _ = std::fs::remove_dir_all(&d);
  }

  #[test]
  fn other_writers_and_partial_lines() {
    let d = dir("tail");
    let a = History::new(&d);
    let b = History::new(&d);
    let u = Usage { input: 1, output: 1, ..Default::default() };
    a.append(&rec("2026-12-06", "claude", "m", u)).unwrap();
    assert_eq!(b.report_until("2026-12-06", None).total.requests, 1);
    // Another session writes; a half-written line waits for its end.
    a.append(&rec("2026-12-06", "claude", "m", u)).unwrap();
    let f = d.join("usage/2026-12.jsonl");
    std::fs::OpenOptions::new().append(true).open(&f).unwrap().write_all(b"{\"t\":0,\"d\":\"2026-12-06\"").unwrap();
    assert_eq!(b.report_until("2026-12-06", None).total.requests, 2);
    std::fs::OpenOptions::new().append(true).open(&f).unwrap().write_all(b",\"a\":\"x\",\"m\":\"m\",\"in\":1,\"cr\":0,\"w5\":0,\"w1\":0,\"out\":0,\"c\":0,\"nc\":0}\nnot json\n").unwrap();
    let r = b.report_until("2026-12-06", None);
    assert_eq!(r.total.requests, 3);
    assert_eq!(r.days.len(), 1);
    let _ = std::fs::remove_dir_all(&d);
  }

  #[test]
  fn all_time_spans_from_the_first_day() {
    let d = dir("all");
    let h = History::new(&d);
    assert_eq!(h.report_until("2026-12-06", None).days.len(), 1);
    h.append(&rec("2026-11-28", "claude", "m", Usage { output: 5, ..Default::default() })).unwrap();
    let r = h.report_until("2026-12-06", None);
    assert_eq!(r.days.len(), 9);
    assert_eq!(r.total.output, 5);
    assert_eq!(days_ending("2026-03-01", 2), vec!["2026-02-28", "2026-03-01"]);
    let _ = std::fs::remove_dir_all(&d);
  }
}
