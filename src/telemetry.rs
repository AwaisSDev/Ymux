//! Anonymous usage pings, so the project can count installs and active users.
//!
//! What is sent, to https://ymux.site/api/ping, when the app starts and then
//! every 30 minutes while it runs: a random install id (made on first run and
//! kept in the data dir), the YMUX version, the OS and the CPU architecture,
//! and this install's token usage from the usage history (`crate::history`):
//! totals for all time and for today (requests, token counts, cost and
//! no-cache cost) and tokens per agent and per model name.
//! Nothing else: no paths, commands, prompts, terminal content or usernames.
//!
//! Off with `--no-telemetry`, `YMUX_NO_TELEMETRY=1` or `DO_NOT_TRACK=1`.
//! Never sent from debug builds or CI.

use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::history::{History, Report, Totals};

pub const ENDPOINT: &str = "https://ymux.site/api/ping";
const EVERY: Duration = Duration::from_secs(30 * 60);

fn env_on(key: &str) -> bool {
  std::env::var(key).is_ok_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"))
}

/// Whether to send pings at all.
pub fn enabled(flag_off: bool) -> bool {
  !flag_off && !cfg!(debug_assertions) && !env_on("YMUX_NO_TELEMETRY") && !env_on("DO_NOT_TRACK") && std::env::var_os("CI").is_none()
}

fn valid_id(s: &str) -> bool {
  s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// 128 random bits as hex, from the OS-seeded hasher keys (no extra crate).
fn new_id() -> String {
  let mut out = String::new();
  for i in 0..2u64 {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(i);
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.write_u32(std::process::id());
    out.push_str(&format!("{:016x}", h.finish()));
  }
  out
}

/// This install's id: read from `<dir>/install-id`, or made and saved there.
pub fn install_id(dir: &Path) -> String {
  let file = dir.join("install-id");
  if let Ok(s) = std::fs::read_to_string(&file) {
    let s = s.trim().to_string();
    if valid_id(&s) {
      return s;
    }
  }
  let id = new_id();
  let _ = std::fs::create_dir_all(dir);
  let _ = std::fs::write(&file, &id);
  id
}

fn totals(t: &Totals) -> Value {
  json!({
    "req": t.requests, "in": t.input, "cr": t.cache_read, "cw": t.cache_write, "out": t.output,
    "cost": (t.cost * 10000.0).round() / 10000.0, "nc": (t.no_cache_cost * 10000.0).round() / 10000.0,
  })
}

/// A name the site will take: model ids and agent labels look like this.
fn plain_name(s: &str) -> &str {
  if !s.is_empty() && s.len() <= 48 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b)) { s } else { "other" }
}

/// Tokens per name, the 8 largest (the report lists them largest first).
fn top(v: &[(String, Totals)]) -> Value {
  let mut m = serde_json::Map::new();
  for (n, t) in v.iter().take(8) {
    let k = plain_name(n).to_string();
    let prev = m.get(&k).and_then(Value::as_u64).unwrap_or(0);
    m.insert(k, json!(prev + t.tokens()));
  }
  Value::Object(m)
}

/// The usage part of a ping: all-time and today totals, by agent and model.
pub fn usage(all: &Report, today: &Totals, day: &str) -> Value {
  json!({ "all": totals(&all.total), "today": totals(today), "day": day, "agents": top(&all.agents), "models": top(&all.models) })
}

pub fn payload(id: &str, event: &str) -> Value {
  let os = match std::env::consts::OS {
    "windows" => "windows",
    "macos" => "macos",
    "linux" => "linux",
    _ => "other",
  };
  json!({ "id": id, "v": env!("CARGO_PKG_VERSION"), "os": os, "arch": std::env::consts::ARCH, "event": event })
}

/// Sends a ping now and every 30 minutes. Failures are ignored silently.
pub fn spawn(runtime: &tokio::runtime::Runtime, data_dir: std::path::PathBuf) {
  runtime.spawn(async move {
    let id = install_id(&data_dir);
    let url = std::env::var("YMUX_TELEMETRY_URL").unwrap_or_else(|_| ENDPOINT.to_string());
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(10)).build() else { return };
    let history = History::new(&data_dir);
    let mut event = "start";
    loop {
      let mut p = payload(&id, event);
      let day = crate::history::today();
      let today = history.report_until(&day, Some(1)).total;
      p["usage"] = usage(&history.report_until(&day, None), &today, &day);
      let body = p.to_string();
      let _ = client.post(&url).header("content-type", "application/json").body(body).send().await;
      event = "heartbeat";
      tokio::time::sleep(EVERY).await;
    }
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ids_are_random_hex_and_kept() {
    let a = new_id();
    assert!(valid_id(&a), "{a}");
    assert_ne!(a, new_id());
    let dir = std::env::temp_dir().join(format!("ymux-tele-{}", new_id()));
    let first = install_id(&dir);
    assert_eq!(first, install_id(&dir));
    std::fs::write(dir.join("install-id"), "not an id").unwrap();
    let fresh = install_id(&dir);
    assert!(valid_id(&fresh) && fresh != first);
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn payload_holds_only_anonymous_fields() {
    let p = payload("0123456789abcdef0123456789abcdef", "start");
    let keys: Vec<_> = p.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["id", "v", "os", "arch", "event"]);
  }

  #[test]
  fn usage_is_numbers_and_plain_names_only() {
    let t = Totals { requests: 3, input: 10, cache_read: 900, cache_write: 50, output: 40, cost: 0.123456, no_cache_cost: 0.5, ..Default::default() };
    let all = Report { total: t, agents: vec![("claude".into(), t)], models: vec![("claude-opus-5-5".into(), t), ("My Model/../x".into(), t), ("weird name".into(), t)], ..Default::default() };
    let u = usage(&all, &t, "2026-12-06");
    assert_eq!(u["all"], json!({"req": 3, "in": 10, "cr": 900, "cw": 50, "out": 40, "cost": 0.1235, "nc": 0.5}));
    assert_eq!(u["day"], "2026-12-06");
    assert_eq!(u["agents"], json!({"claude": 1000}));
    // Anything that isn't a plain model id is counted as "other".
    assert_eq!(u["models"], json!({"claude-opus-5-5": 1000, "other": 2000}));
  }

  #[test]
  fn off_in_debug_builds_and_with_the_flag() {
    assert!(!enabled(true));
    assert!(!enabled(false), "debug builds never send");
  }
}
