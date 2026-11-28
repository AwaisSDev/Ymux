//! Agent integrations: Claude Code and Codex hooks, and the `ymux setup`
//! installer.
//!
//! When ymux starts `claude` itself it adds `--settings <file>` pointing at
//! a generated settings file whose hooks call `ymux hook claude`. Nothing in
//! the user's own settings changes. `ymux setup` installs the same hooks
//! into `~/.claude/settings.json` (with a backup) so a `claude` typed in a
//! shell pane reports too; outside ymux the hook exits silently.
//!
//! The hook does two jobs:
//! 1. Lifecycle: prompt submitted -> working, notification -> needs input,
//!    stop -> done. The sidebar and `pane.wait` use this.
//! 2. Message delivery: on `PostToolUse` and `UserPromptSubmit` queued
//!    messages from other agents are added as context; on `Stop` they block
//!    the stop so Claude keeps going and answers them. Messages never have to
//!    be typed into a busy terminal.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};

/// The exe path as a hook command argument (forward slashes work in both
/// Git Bash, which Claude Code uses on Windows, and cmd).
pub fn exe_for_command(exe: &Path) -> String {
  let s = exe.to_string_lossy().replace('\\', "/");
  format!("\"{s}\"")
}

pub const CLAUDE_EVENTS: &[(&str, bool)] = &[
  // (event, needs a matcher)
  ("SessionStart", false),
  ("UserPromptSubmit", false),
  ("PostToolUse", true),
  ("Notification", false),
  ("Stop", false),
  ("SubagentStop", false),
];

pub fn claude_hooks(exe: &Path) -> Value {
  let cmd = format!("{} hook claude", exe_for_command(exe));
  let mut hooks = serde_json::Map::new();
  for (ev, matcher) in CLAUDE_EVENTS {
    let mut entry = json!({"hooks": [{"type": "command", "command": cmd, "timeout": 10}]});
    if *matcher {
      entry["matcher"] = json!("*");
    }
    hooks.insert(ev.to_string(), json!([entry]));
  }
  Value::Object(hooks)
}

/// The settings file passed with `claude --settings`.
pub fn write_claude_settings(data_dir: &Path, exe: &Path) -> Result<PathBuf> {
  std::fs::create_dir_all(data_dir)?;
  let path = data_dir.join("claude-hooks.json");
  let body = json!({"hooks": claude_hooks(exe)});
  std::fs::write(&path, serde_json::to_string_pretty(&body)?)?;
  Ok(path)
}

/// `-c notify=[...]` for Codex (TOML literal strings keep Windows paths
/// intact).
pub fn codex_notify_override(exe: &Path) -> String {
  format!("notify=['{}','hook','codex']", exe.to_string_lossy())
}

fn is_ours(entry: &Value) -> bool {
  entry["hooks"].as_array().is_some_and(|hs| hs.iter().any(|h| h["command"].as_str().is_some_and(|c| c.contains("ymux") && c.contains(" hook claude"))))
}

/// Merges ymux hooks into a Claude settings object: earlier ymux entries are
/// replaced, everything else is kept in order.
pub fn merge_claude_settings(mut settings: Value, exe: &Path) -> Value {
  if !settings.is_object() {
    settings = json!({});
  }
  let ours = claude_hooks(exe);
  let hooks = settings.as_object_mut().unwrap().entry("hooks").or_insert_with(|| json!({}));
  if !hooks.is_object() {
    *hooks = json!({});
  }
  let hooks = hooks.as_object_mut().unwrap();
  for (ev, entries) in ours.as_object().unwrap() {
    let list = hooks.entry(ev.clone()).or_insert_with(|| json!([]));
    if !list.is_array() {
      *list = json!([]);
    }
    let arr = list.as_array_mut().unwrap();
    arr.retain(|e| !is_ours(e));
    arr.extend(entries.as_array().unwrap().iter().cloned());
  }
  settings
}

pub fn remove_claude_settings(mut settings: Value) -> Value {
  if let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
    for list in hooks.values_mut() {
      if let Some(arr) = list.as_array_mut() {
        arr.retain(|e| !is_ours(e));
      }
    }
    hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
  }
  settings
}

pub fn home_dir() -> Option<PathBuf> {
  std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

/// Where ymux keeps generated files.
pub fn data_dir() -> PathBuf {
  if let Some(d) = std::env::var_os("YMUX_DATA_DIR") {
    return PathBuf::from(d);
  }
  #[cfg(windows)]
  if let Some(d) = std::env::var_os("LOCALAPPDATA") {
    return PathBuf::from(d).join("ymux");
  }
  home_dir().map(|h| h.join(".ymux")).unwrap_or_else(|| std::env::temp_dir().join("ymux"))
}

/// Installs (or with `remove`, removes) the hooks in a Claude settings file.
/// Returns a description of what changed.
pub fn install_claude_hooks(settings_path: &Path, exe: &Path, remove: bool, dry_run: bool) -> Result<String> {
  let current: Value = match std::fs::read_to_string(settings_path) {
    Ok(s) if !s.trim().is_empty() => serde_json::from_str(&s).with_context(|| format!("{} is not valid JSON; fix it first", settings_path.display()))?,
    _ => json!({}),
  };
  let next = if remove { remove_claude_settings(current.clone()) } else { merge_claude_settings(current.clone(), exe) };
  if next == current {
    return Ok(format!("{}: already up to date", settings_path.display()));
  }
  let text = serde_json::to_string_pretty(&next)?;
  if dry_run {
    return Ok(format!("would write {}:\n{text}", settings_path.display()));
  }
  if let Some(dir) = settings_path.parent() {
    std::fs::create_dir_all(dir)?;
  }
  if settings_path.exists() {
    let backup = settings_path.with_extension("json.ymux-backup");
    std::fs::copy(settings_path, &backup)?;
  }
  std::fs::write(settings_path, text)?;
  Ok(format!("{} {} (backup: {}.ymux-backup)", if remove { "removed ymux hooks from" } else { "installed ymux hooks in" }, settings_path.display(), settings_path.display()))
}

/// Reads the hook payload: stdin for Claude Code, the last argument for
/// Codex.
pub fn read_payload(source: &str, arg: Option<&str>) -> Value {
  if let Some(a) = arg {
    if let Ok(v) = serde_json::from_str(a) {
      return v;
    }
  }
  if source == "claude" {
    let mut s = String::new();
    let _ = std::io::stdin().take(4 * 1024 * 1024).read_to_string(&mut s);
    return serde_json::from_str(&s).unwrap_or(Value::Null);
  }
  Value::Null
}

/// Formats queued messages for the agent.
pub fn format_messages(msgs: &[Value]) -> String {
  let mut out = String::from("Messages from other agents in ymux (not from the user). Reply with `ymux msg send --to <pane> \"...\"` if a reply is needed:\n");
  for m in msgs {
    let from = m["from"].as_str().unwrap_or("user");
    let name = m["from_name"].as_str().unwrap_or("");
    let label = if name.is_empty() || name == from { from.to_string() } else { format!("{from} ({name})") };
    out.push_str(&format!("\n--- from {label} ---\n{}\n", m["text"].as_str().unwrap_or("")));
  }
  out
}

/// What the Claude hook prints, given the event and the delivered messages.
pub fn claude_hook_output(event: &str, msgs: &[Value]) -> Option<Value> {
  if msgs.is_empty() {
    return None;
  }
  let text = format_messages(msgs);
  match event {
    "Stop" | "SubagentStop" => Some(json!({"decision": "block", "reason": text})),
    "PostToolUse" | "UserPromptSubmit" | "SessionStart" => Some(json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}})),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn merge_is_idempotent_and_keeps_user_hooks() {
    let exe = Path::new("/opt/ymux");
    let user = json!({"model": "x", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}});
    let once = merge_claude_settings(user.clone(), exe);
    let twice = merge_claude_settings(once.clone(), exe);
    assert_eq!(once, twice);
    assert_eq!(once["model"], "x");
    let stop = once["hooks"]["Stop"].as_array().unwrap();
    assert_eq!(stop.len(), 2);
    assert_eq!(stop[0]["hooks"][0]["command"], "say done");
    assert_eq!(once["hooks"]["PostToolUse"][0]["matcher"], "*");
    let removed = remove_claude_settings(once);
    assert_eq!(removed["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert!(removed["hooks"].get("PostToolUse").is_none());
  }

  #[test]
  fn hook_outputs() {
    let m = vec![json!({"from": "p2", "from_name": "researcher", "text": "found it"})];
    let stop = claude_hook_output("Stop", &m).unwrap();
    assert_eq!(stop["decision"], "block");
    assert!(stop["reason"].as_str().unwrap().contains("p2 (researcher)"));
    let post = claude_hook_output("PostToolUse", &m).unwrap();
    assert_eq!(post["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    assert!(claude_hook_output("Stop", &[]).is_none());
  }

  #[test]
  fn windows_paths_in_commands() {
    assert_eq!(exe_for_command(Path::new(r"C:\Users\me\ymux.exe")), "\"C:/Users/me/ymux.exe\"");
    assert_eq!(codex_notify_override(Path::new(r"C:\x\ymux.exe")), r"notify=['C:\x\ymux.exe','hook','codex']");
  }
}
