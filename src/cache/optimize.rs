//! Cache breakpoint placement for programs that send none.
//!
//! The same layout as the Codeply harness (`harness/src/request.rs`), applied
//! by the proxy to a request it did not build:
//!
//! ```text
//! tools + system                       [BP1 prefix ttl]  shared by every conversation
//! messages ... previous request's tail [BP2 5m]          guaranteed read point
//!              newest block            [BP3 5m]          write point
//! ```
//!
//! A body that already carries any `cache_control` is left byte-for-byte
//! alone (Claude Code, the Codeply harness and most SDK users place their
//! own). Only cache-unaware programs are rewritten, and only in `optimize`
//! mode.

use serde_json::{Value, json};

pub const MAX_BREAKPOINTS: usize = 4;

/// FNV-1a: stable across runs, unlike `DefaultHasher`.
pub fn fnv(bytes: &[u8]) -> u64 {
  let mut h: u64 = 0xcbf29ce484222325;
  for b in bytes {
    h ^= *b as u64;
    h = h.wrapping_mul(0x100000001b3);
  }
  h
}

fn hash_value(v: &Value) -> u64 {
  fnv(serde_json::to_string(v).unwrap_or_default().as_bytes())
}

/// Identifies one conversation: model, system, tools and first message.
pub fn lineage(body: &Value) -> u64 {
  let first = body["messages"].get(0).cloned().unwrap_or(Value::Null);
  hash_value(&json!([body["model"], normalized(&body["system"]), normalized(&body["tools"]), normalized(&first)]))
}

/// Hash of the first `n` messages, to tell whether a request extends the
/// previous one.
pub fn messages_prefix_hash(body: &Value, n: usize) -> u64 {
  let msgs = body["messages"].as_array().map(|m| &m[..n.min(m.len())]).unwrap_or(&[]);
  hash_value(&normalized(&Value::Array(msgs.to_vec())))
}

pub fn count_breakpoints(v: &Value) -> usize {
  match v {
    Value::Object(map) => usize::from(map.contains_key("cache_control")) + map.values().map(count_breakpoints).sum::<usize>(),
    Value::Array(a) => a.iter().map(count_breakpoints).sum(),
    _ => 0,
  }
}

/// `strip_cache_control` plus string contents in block form, so a body and
/// its optimized copy hash the same.
fn normalized(v: &Value) -> Value {
  let mut v = strip_cache_control(v);
  fn walk(v: &mut Value) {
    match v {
      Value::Object(map) => {
        if let Some(Value::String(s)) = map.get("content") {
          let s = s.clone();
          map.insert("content".into(), json!([{"type": "text", "text": s}]));
        }
        map.values_mut().for_each(walk);
      }
      Value::Array(a) => a.iter_mut().for_each(walk),
      _ => {}
    }
  }
  walk(&mut v);
  if let Value::String(s) = &v {
    return json!([{"type": "text", "text": s}]);
  }
  v
}

pub fn strip_cache_control(v: &Value) -> Value {
  match v {
    Value::Object(map) => Value::Object(map.iter().filter(|(k, _)| k.as_str() != "cache_control").map(|(k, v)| (k.clone(), strip_cache_control(v))).collect()),
    Value::Array(a) => Value::Array(a.iter().map(strip_cache_control).collect()),
    other => other.clone(),
  }
}

/// The longest TTL among the body's breakpoints: how long its cache lives.
pub fn body_ttl_secs(body: &Value) -> u64 {
  fn walk(v: &Value, best: &mut u64) {
    match v {
      Value::Object(map) => {
        if let Some(cc) = map.get("cache_control") {
          let t = if cc["ttl"] == "1h" { 3600 } else { 300 };
          *best = (*best).max(t);
        }
        map.values().for_each(|x| walk(x, best));
      }
      Value::Array(a) => a.iter().for_each(|x| walk(x, best)),
      _ => {}
    }
  }
  let mut best = 0;
  walk(body, &mut best);
  if best == 0 { 300 } else { best }
}

pub fn cache_control(one_hour: bool) -> Value {
  if one_hour { json!({"type": "ephemeral", "ttl": "1h"}) } else { json!({"type": "ephemeral"}) }
}

/// Puts `cache_control` on the last block of a message that can carry one.
fn mark_last_cacheable(msg: &mut Value, cc: &Value) -> bool {
  if let Some(s) = msg["content"].as_str() {
    if s.is_empty() {
      return false;
    }
    msg["content"] = json!([{"type": "text", "text": s}]);
  }
  let Some(blocks) = msg.get_mut("content").and_then(Value::as_array_mut) else { return false };
  for block in blocks.iter_mut().rev() {
    let t = block["type"].as_str().unwrap_or_default();
    if matches!(t, "thinking" | "redacted_thinking") {
      continue;
    }
    if t == "text" && block["text"].as_str().is_some_and(str::is_empty) {
      continue;
    }
    if t == "tool_result" && block.get("caller").is_some() {
      continue;
    }
    block["cache_control"] = cc.clone();
    return true;
  }
  false
}

/// Adds breakpoints to a cache-unaware body. `previous_tail` is the index of
/// the last message of the previous request when this one extends it.
/// Returns false (and leaves the body alone) when it already has markers.
pub fn place_breakpoints(body: &mut Value, previous_tail: Option<usize>, prefix_one_hour: bool) -> bool {
  if count_breakpoints(body) > 0 {
    return false;
  }
  let prefix_cc = cache_control(prefix_one_hour);
  let tail_cc = cache_control(false);
  let mut placed = 0;
  // BP1: end of the static prefix (system, else the last tool).
  if let Some(s) = body["system"].as_str().map(str::to_string) {
    if !s.is_empty() {
      body["system"] = json!([{"type": "text", "text": s, "cache_control": prefix_cc}]);
      placed += 1;
    }
  } else if let Some(last) = body["system"].as_array_mut().and_then(|a| a.last_mut()) {
    last["cache_control"] = prefix_cc;
    placed += 1;
  } else if let Some(last) = body["tools"].as_array_mut().and_then(|a| a.last_mut()) {
    last["cache_control"] = prefix_cc;
    placed += 1;
  }
  let Some(msgs) = body["messages"].as_array_mut() else { return placed > 0 };
  // Mid-conversation system messages cannot carry cache_control.
  let last = msgs.iter().rposition(|m| m["role"] != "system");
  if let (Some(prev), Some(last)) = (previous_tail, last) {
    if prev < last && placed < MAX_BREAKPOINTS - 1 && msgs[prev]["role"] != "system" && mark_last_cacheable(&mut msgs[prev], &tail_cc) {
      placed += 1;
    }
  }
  if let Some(last) = last {
    if placed < MAX_BREAKPOINTS && mark_last_cacheable(&mut msgs[last], &tail_cc) {
      placed += 1;
    }
  }
  placed > 0
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn places_three_breakpoints_on_a_bare_body() {
    let mut b = json!({
      "model": "claude-sonnet-5-5", "system": "You are helpful.",
      "tools": [{"name": "a"}],
      "messages": [
        {"role": "user", "content": "hi"},
        {"role": "assistant", "content": [{"type": "thinking", "thinking": "", "signature": "s"}, {"type": "text", "text": "yo"}]},
        {"role": "user", "content": [{"type": "text", "text": "more"}]}
      ]
    });
    assert!(place_breakpoints(&mut b, Some(0), true));
    assert_eq!(b["system"][0]["cache_control"]["ttl"], "1h");
    assert_eq!(b["messages"][0]["content"][0]["cache_control"]["type"], "ephemeral");
    assert!(b["messages"][2]["content"][0]["cache_control"].is_object());
    assert_eq!(count_breakpoints(&b), 3);
    assert!(b["tools"][0].get("cache_control").is_none());
  }

  #[test]
  fn leaves_cache_aware_bodies_alone() {
    let orig = json!({"system": [{"type": "text", "text": "S", "cache_control": {"type": "ephemeral"}}], "messages": [{"role": "user", "content": "x"}]});
    let mut b = orig.clone();
    assert!(!place_breakpoints(&mut b, None, true));
    assert_eq!(b, orig);
  }

  #[test]
  fn lineage_ignores_markers_and_later_turns() {
    let a = json!({"model": "m", "system": "S", "messages": [{"role": "user", "content": "q"}]});
    let mut b = json!({"model": "m", "system": "S", "messages": [{"role": "user", "content": "q"}, {"role": "assistant", "content": "a"}]});
    assert_eq!(lineage(&a), lineage(&b));
    place_breakpoints(&mut b, None, false);
    assert_eq!(lineage(&a), lineage(&b));
    assert_eq!(messages_prefix_hash(&a, 1), messages_prefix_hash(&b, 1));
  }

  #[test]
  fn ttl_detection() {
    assert_eq!(body_ttl_secs(&json!({"messages": []})), 300);
    assert_eq!(body_ttl_secs(&json!({"system": [{"cache_control": {"type": "ephemeral", "ttl": "1h"}}]})), 3600);
  }
}
