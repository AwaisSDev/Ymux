//! `ymux ctl`: drive another agent's session controls (model, effort,
//! permission mode, slash commands, shell commands) instead of only sending
//! it text. This file turns an action into keystrokes; the hub does the
//! waiting and the typing.

use anyhow::{Result, bail};

use crate::pane::Agent;

/// What to do in the pane.
#[derive(Debug, PartialEq, Eq)]
pub enum Act {
  /// Type this line at the agent's prompt and submit it.
  Line(String),
  /// Press these bytes (no waiting for the prompt).
  Keys(&'static [u8]),
  /// Cycle Claude Code's permission mode (Shift+Tab) until the footer shows this one.
  Mode(&'static str),
}

impl Act {
  /// Long-running commands get more time to finish before the result is read.
  pub fn settle_ms(&self) -> u64 {
    match self {
      Act::Line(l) if l.starts_with('!') || l.starts_with("/compact") => 120_000,
      Act::Line(_) => 5_000,
      Act::Keys(_) => 2_000,
      Act::Mode(_) => 0,
    }
  }
}

pub const ACTIONS: &str = "model, effort, mode, compact, clear, fast, slash, run, interrupt";
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Permission modes `ctl` may switch to. bypassPermissions and dontAsk are
/// left out on purpose: one agent must not be able to lift another's
/// permission prompts. Only the person can turn those on.
const MODES: [(&str, &[&str]); 4] = [
  ("manual", &["manual", "default", "normal", "ask"]),
  ("acceptEdits", &["acceptedits", "accept-edits", "accept", "edits"]),
  ("plan", &["plan"]),
  ("auto", &["auto"]),
];

fn takes_slash(a: Agent) -> bool {
  matches!(a, Agent::Claude | Agent::Codex | Agent::Gemini | Agent::Opencode | Agent::Codeply)
}

pub fn plan(agent: Agent, action: &str, arg: &str) -> Result<Act> {
  let arg = arg.trim();
  let label = agent.label();
  let unsupported = || anyhow::anyhow!("`{action}` is not supported in a {label} pane (try `ymux ctl <pane> slash \"/...\"` or `ymux send`)");
  let need = |what: &str| -> Result<()> {
    if arg.is_empty() {
      bail!("`{action}` needs {what}");
    }
    Ok(())
  };
  let one_line = |s: &str| -> Result<()> {
    if s.contains(['\n', '\r']) {
      bail!("`{action}` takes a single line");
    }
    Ok(())
  };
  one_line(arg)?;
  Ok(match action {
    "interrupt" | "stop" | "esc" => match agent {
      Agent::Shell | Agent::Program => Act::Keys(b"\x03"),
      _ => Act::Keys(b"\x1b"),
    },
    "run" | "bash" | "shell" => {
      need("a shell command")?;
      match agent {
        // Claude Code and Gemini CLI run a line starting with ! in the shell.
        Agent::Claude | Agent::Gemini => Act::Line(format!("!{arg}")),
        Agent::Shell => Act::Line(arg.to_string()),
        _ => return Err(unsupported()),
      }
    }
    "model" => {
      need("a model name or alias (e.g. opus, sonnet, haiku)")?;
      if agent != Agent::Claude {
        return Err(unsupported());
      }
      Act::Line(format!("/model {arg}"))
    }
    "effort" => {
      let lvl = arg.to_ascii_lowercase();
      if !EFFORTS.contains(&lvl.as_str()) {
        bail!("effort is one of: {}", EFFORTS.join(", "));
      }
      if agent != Agent::Claude {
        return Err(unsupported());
      }
      Act::Line(format!("/effort {lvl}"))
    }
    "mode" | "permission-mode" => {
      if agent != Agent::Claude {
        return Err(unsupported());
      }
      let want = arg.to_ascii_lowercase().replace('_', "-");
      if matches!(want.as_str(), "bypasspermissions" | "bypass-permissions" | "bypass" | "yolo" | "dontask" | "dont-ask") {
        bail!("ctl does not switch an agent to {arg}: only the person can turn off permission prompts");
      }
      match MODES.iter().find(|(_, names)| names.contains(&want.as_str())) {
        Some((m, _)) => Act::Mode(m),
        None => bail!("mode is one of: manual, acceptEdits, plan, auto"),
      }
    }
    "fast" => {
      if agent != Agent::Claude {
        return Err(unsupported());
      }
      Act::Line("/fast".into())
    }
    "compact" | "clear" => {
      if !takes_slash(agent) {
        return Err(unsupported());
      }
      if action == "compact" && !arg.is_empty() { Act::Line(format!("/compact {arg}")) } else { Act::Line(format!("/{action}")) }
    }
    "slash" | "command" | "cmd" => {
      need("a slash command, e.g. \"/compact keep the API notes\"")?;
      if !takes_slash(agent) {
        return Err(unsupported());
      }
      let line = if arg.starts_with('/') { arg.to_string() } else { format!("/{arg}") };
      Act::Line(line)
    }
    other => bail!("unknown action `{other}` (actions: {ACTIONS})"),
  })
}

/// Claude Code's permission mode, read from the footer under its prompt.
pub fn claude_mode(screen: &str) -> &'static str {
  let tail: Vec<&str> = screen.lines().rev().filter(|l| !l.trim().is_empty()).take(4).collect();
  let has = |s: &str| tail.iter().any(|l| l.contains(s));
  if has("plan mode on") {
    "plan"
  } else if has("accept edits on") {
    "acceptEdits"
  } else if has("auto mode on") {
    "auto"
  } else if has("bypass permissions on") {
    "bypassPermissions"
  } else {
    "manual"
  }
}

/// The last `n` non-empty lines of a screen, for the caller to see the result.
pub fn tail(screen: &str, n: usize) -> String {
  let lines: Vec<&str> = screen.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
  lines[lines.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn claude_actions_become_slash_commands() {
    assert_eq!(plan(Agent::Claude, "model", " opus ").unwrap(), Act::Line("/model opus".into()));
    assert_eq!(plan(Agent::Claude, "effort", "XHigh").unwrap(), Act::Line("/effort xhigh".into()));
    assert_eq!(plan(Agent::Claude, "run", "cargo test").unwrap(), Act::Line("!cargo test".into()));
    assert_eq!(plan(Agent::Claude, "compact", "").unwrap(), Act::Line("/compact".into()));
    assert_eq!(plan(Agent::Claude, "compact", "keep API notes").unwrap(), Act::Line("/compact keep API notes".into()));
    assert_eq!(plan(Agent::Codex, "slash", "status").unwrap(), Act::Line("/status".into()));
    assert_eq!(plan(Agent::Claude, "mode", "accept-edits").unwrap(), Act::Mode("acceptEdits"));
    assert_eq!(plan(Agent::Shell, "interrupt", "").unwrap(), Act::Keys(b"\x03"));
    assert_eq!(plan(Agent::Claude, "interrupt", "").unwrap(), Act::Keys(b"\x1b"));
  }

  #[test]
  fn refuses_what_it_cannot_or_must_not_do() {
    assert!(plan(Agent::Claude, "effort", "huge").is_err());
    assert!(plan(Agent::Claude, "mode", "bypassPermissions").is_err());
    assert!(plan(Agent::Claude, "mode", "dontAsk").is_err());
    assert!(plan(Agent::Codex, "effort", "high").is_err());
    assert!(plan(Agent::Program, "slash", "/x").is_err());
    assert!(plan(Agent::Claude, "run", "a\nb").is_err());
    assert!(plan(Agent::Claude, "model", "").is_err());
  }

  #[test]
  fn reads_the_mode_footer() {
    assert_eq!(claude_mode("> \n\n  ⏸ plan mode on (shift+tab to cycle)\n"), "plan");
    assert_eq!(claude_mode("> \n  ⏵⏵ accept edits on\n"), "acceptEdits");
    assert_eq!(claude_mode("> \n  ⏸ manual mode on · ? for shortcuts\n"), "manual");
    assert_eq!(claude_mode("plan mode on\nline\nline\nline\nline\n  ? for shortcuts"), "manual");
  }
}
