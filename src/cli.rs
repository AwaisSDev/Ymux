//! Command-line interface. With no subcommand, `ymux` starts the TUI; every
//! other subcommand talks to a running server over the control socket.
//! Inside a pane, `self` and `parent` name the calling pane and the pane
//! that spawned it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};

use crate::cache::proxy::Mode;
use crate::ipc::{self, Client};
use crate::server::ServerOptions;

#[derive(Parser, Debug)]
#[command(name = "ymux", version, about = "A terminal multiplexer for AI coding agents (Windows-first, cache-aware, agents can talk to each other)")]
pub struct Cli {
  #[command(flatten)]
  pub global: Global,
  #[command(subcommand)]
  pub cmd: Option<Cmd>,
  /// Command for the first pane (default: your shell), e.g. `ymux -- claude`.
  #[arg(last = true)]
  pub first: Vec<String>,
}

#[derive(Args, Debug, Clone)]
pub struct Global {
  /// Session name (one server per session).
  #[arg(long, global = true, default_value = "default", env = "YMUX_SESSION")]
  pub session: String,
  /// Control socket path or pipe name (default: from YMUX_SOCKET or the session).
  #[arg(long, global = true)]
  pub socket: Option<String>,
  /// Print JSON instead of text.
  #[arg(long, global = true)]
  pub json: bool,
  #[command(flatten)]
  pub server: ServerArgs,
}

#[derive(Args, Debug, Clone)]
pub struct ServerArgs {
  /// Do not start the cache proxy (panes talk to the API directly).
  #[arg(long, global = true)]
  pub no_proxy: bool,
  /// Port for the cache proxy (0 picks a free one).
  #[arg(long, global = true, default_value_t = 0)]
  pub proxy_port: u16,
  /// Where the proxy forwards to (default: ANTHROPIC_BASE_URL or api.anthropic.com).
  #[arg(long, global = true)]
  pub upstream: Option<String>,
  /// observe: measure only. optimize: add cache breakpoints to requests that have none.
  #[arg(long, global = true, default_value = "observe")]
  pub cache_mode: String,
  /// Re-send each idle pane's last request with max_tokens 0 before its cache expires.
  #[arg(long, global = true)]
  pub keepalive: bool,
  #[arg(long, global = true, default_value_t = 60)]
  pub keepalive_max_idle_mins: u64,
  /// TTL for the static prefix breakpoint in optimize mode: 5m or 1h.
  #[arg(long, global = true, default_value = "1h")]
  pub prefix_ttl: String,
  /// Do not inject ymux hooks into agents ymux starts.
  #[arg(long, global = true)]
  pub no_hooks: bool,
  /// Do not append the ymux system prompt to agents ymux starts
  /// (edit it in <data dir>/agent-prompt.md; `ymux agent-prompt` prints it).
  #[arg(long, global = true)]
  pub no_agent_prompt: bool,
  /// Use the browser-based UI (served on 127.0.0.1) instead of the native
  /// window, while the native one catches up.
  #[arg(long, global = true)]
  pub web: bool,
  /// Port for the web UI (0 picks a free one; with --web).
  #[arg(long, global = true, default_value_t = 0)]
  pub ui_port: u16,
  /// With --web: start without opening a window (print the URL instead).
  #[arg(long, global = true)]
  pub no_window: bool,
  /// Milliseconds without output after which a pane counts as idle.
  #[arg(long, global = true, default_value_t = 1500)]
  pub quiet_ms: u64,
  /// Do not send anonymous usage pings (install id, version, OS). Also: YMUX_NO_TELEMETRY=1 or DO_NOT_TRACK=1.
  #[arg(long, global = true)]
  pub no_telemetry: bool,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
  /// The terminal UI instead of the app window.
  Tui {
    #[arg(last = true)]
    first: Vec<String>,
  },
  /// Run the server without the TUI (for scripts, CI, or a GUI front end).
  Server {
    #[arg(last = true)]
    first: Vec<String>,
  },
  /// Server status.
  Info,
  /// Open a pane: `ymux new --agent claude --prompt "..."` or `ymux new -- htop`.
  New(NewArgs),
  /// Open a workspace (a sidebar tab) with one pane.
  NewWorkspace(NewWsArgs),
  /// List panes.
  #[command(alias = "ls")]
  List {
    #[arg(long)]
    workspace: Option<String>,
  },
  /// List workspaces.
  Workspaces,
  /// Show a workspace.
  SelectWorkspace { workspace: String },
  /// Type into a pane.
  Send {
    pane: String,
    text: Option<String>,
    /// Press Enter afterwards (as a separate keystroke).
    #[arg(short, long)]
    enter: bool,
    /// Keys to press: Enter, Tab, Esc, Up, C-c, M-x ... (repeatable)
    #[arg(short, long = "key")]
    keys: Vec<String>,
    /// Type even if someone is typing in that pane right now.
    #[arg(long)]
    force: bool,
  },
  /// Print a pane's screen (or scrollback).
  Read {
    pane: String,
    #[arg(short = 'n', long)]
    lines: Option<usize>,
    #[arg(long)]
    scrollback: bool,
  },
  /// Wait until a pane is idle, done (agent turn finished), exited, or shows a text.
  Wait {
    pane: String,
    #[arg(long, default_value = "idle")]
    until: String,
    #[arg(long)]
    pattern: Option<String>,
    /// Seconds.
    #[arg(long, default_value_t = 600)]
    timeout: u64,
    #[arg(long)]
    quiet_ms: Option<u64>,
  },
  Close { pane: String },
  Focus { pane: String },
  Rename { pane: String, name: String },
  /// Raise a notification (the pane gets an attention ring).
  Notify {
    body: String,
    #[arg(long)]
    title: Option<String>,
    #[arg(long, default_value = "self")]
    pane: String,
  },
  /// Set (or with no value, clear) a status pill on a pane in the sidebar.
  Status {
    key: String,
    value: Option<String>,
    #[arg(long)]
    color: Option<String>,
    #[arg(long, default_value = "self")]
    pane: String,
  },
  /// Message another pane (`--to parent`, `--to p3`, `--to worker-2`, `--to '*'`).
  Msg {
    #[arg(long)]
    to: String,
    text: Option<String>,
    /// Send a file's contents.
    #[arg(long)]
    file: Option<PathBuf>,
    /// auto (type into an idle agent, else queue), inbox (always queue), type (always type).
    #[arg(long, default_value = "auto")]
    mode: String,
  },
  /// Drive another agent's session: `ymux ctl p2 model opus`, `effort high`,
  /// `mode plan`, `compact`, `clear`, `slash "/review"`, `run "cargo test"`, `interrupt`.
  /// Waits for the agent's prompt first, then prints the end of its screen.
  Ctl {
    pane: String,
    /// model, effort, mode, compact, clear, fast, slash, run, interrupt
    action: String,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    arg: Vec<String>,
    /// Seconds to wait for a busy agent to reach its prompt.
    #[arg(long, default_value_t = 120)]
    wait: u64,
  },
  /// Read this pane's messages.
  Inbox {
    #[arg(long, default_value = "self")]
    pane: String,
    /// Seconds to wait for a message.
    #[arg(long, default_value_t = 0)]
    wait: u64,
    /// Leave them in the inbox.
    #[arg(long)]
    keep: bool,
  },
  /// Fan a task out to several agents that share a cached prefix, and collect their reports.
  Fanout(FanoutArgs),
  /// Prompt-cache stats and proxy settings.
  Cache {
    #[command(subcommand)]
    cmd: Option<CacheCmd>,
  },
  /// Stream events (notifications, messages, state changes) as JSON lines.
  Events,
  /// Call any socket method: `ymux rpc pane.list '{}'`.
  Rpc { method: String, params: Option<String> },
  /// List socket methods.
  Methods,
  /// Hook entry point for agents (`ymux hook claude`, `ymux hook codex <json>`).
  #[command(hide = true)]
  Hook { source: String, payload: Option<String> },
  /// Install ymux hooks into Claude Code settings and the ymux skill.
  Setup {
    /// Use ./.claude instead of ~/.claude.
    #[arg(long)]
    project: bool,
    #[arg(long)]
    remove: bool,
    #[arg(long)]
    dry_run: bool,
  },
  /// Print the agent skill (SKILL.md) that teaches agents to use ymux.
  Skill,
  /// Print the system prompt appended to agents ymux starts, and where to override it.
  AgentPrompt,
}

#[derive(Args, Debug)]
pub struct NewArgs {
  /// Shortcut for the command: claude, codex, gemini, codeply-harness, ...
  #[arg(long)]
  pub agent: Option<String>,
  #[arg(long)]
  pub prompt: Option<String>,
  /// Model for a Claude Code pane (opus, sonnet, haiku or a full id).
  #[arg(long)]
  pub model: Option<String>,
  /// Effort for a Claude Code pane: low, medium, high, xhigh, max.
  #[arg(long)]
  pub effort: Option<String>,
  #[arg(long)]
  pub name: Option<String>,
  /// right or down (default: by shape).
  #[arg(long)]
  pub split: Option<String>,
  /// Pane to split (default: the focused one in that workspace).
  #[arg(long)]
  pub target: Option<String>,
  #[arg(long)]
  pub workspace: Option<String>,
  #[arg(long)]
  pub cwd: Option<PathBuf>,
  /// Move focus to the new pane.
  #[arg(long)]
  pub focus: bool,
  /// Do not route this pane's Anthropic traffic through the cache proxy.
  #[arg(long)]
  pub no_proxy: bool,
  /// KEY=VALUE (repeatable)
  #[arg(long = "env")]
  pub env: Vec<String>,
  #[arg(last = true)]
  pub cmd: Vec<String>,
}

#[derive(Args, Debug)]
pub struct NewWsArgs {
  #[arg(long)]
  pub name: Option<String>,
  #[arg(long)]
  pub cwd: Option<PathBuf>,
  #[arg(long)]
  pub agent: Option<String>,
  #[arg(long)]
  pub prompt: Option<String>,
  #[arg(long)]
  pub select: bool,
  #[arg(last = true)]
  pub cmd: Vec<String>,
}

#[derive(Args, Debug)]
pub struct FanoutArgs {
  /// Agent command for every worker.
  #[arg(long, default_value = "claude")]
  pub agent: String,
  /// The shared brief (text, or @file). It goes first in every prompt, byte for byte.
  #[arg(long)]
  pub brief: String,
  /// One task per worker (repeatable).
  #[arg(long = "task", required = true)]
  pub tasks: Vec<String>,
  #[arg(long, default_value = "fanout")]
  pub name: String,
  #[arg(long)]
  pub cwd: Option<PathBuf>,
  /// Start all workers at once instead of letting the first one write the shared cache.
  #[arg(long)]
  pub no_stagger: bool,
  /// Wait for every report and print them.
  #[arg(long)]
  pub wait: bool,
  /// Seconds to wait for reports.
  #[arg(long, default_value_t = 1800)]
  pub timeout: u64,
}

#[derive(Subcommand, Debug)]
pub enum CacheCmd {
  /// Per-pane hit rate, cost and savings.
  Stats {
    #[arg(long)]
    pane: Option<String>,
  },
  /// observe | optimize
  Mode {
    mode: String,
    #[arg(long)]
    pane: Option<String>,
  },
  /// on | off
  Keepalive {
    state: String,
    #[arg(long)]
    pane: Option<String>,
  },
}

impl ServerArgs {
  pub fn options(&self, socket: String) -> Result<ServerOptions> {
    Ok(ServerOptions {
      socket,
      proxy: !self.no_proxy,
      proxy_port: self.proxy_port,
      upstream: self.upstream.clone(),
      cache_mode: Mode::parse(&self.cache_mode).ok_or_else(|| anyhow!("--cache-mode must be observe or optimize"))?,
      keepalive: self.keepalive,
      keepalive_max_idle_mins: self.keepalive_max_idle_mins,
      prefix_ttl_1h: match self.prefix_ttl.as_str() {
        "1h" => true,
        "5m" => false,
        _ => bail!("--prefix-ttl must be 5m or 1h"),
      },
      hooks: !self.no_hooks,
      agent_prompt: !self.no_agent_prompt,
      telemetry: !self.no_telemetry,
      quiet_ms: self.quiet_ms,
    })
  }
}

/// `self` / `parent` -> pane ids from the environment.
pub fn pane_ref(r: &str) -> Result<String> {
  match r {
    "self" | "." => std::env::var("YMUX_PANE_ID").map_err(|_| anyhow!("`self` only works inside a ymux pane (YMUX_PANE_ID is not set); pass a pane id")),
    "parent" | ".." => std::env::var("YMUX_PARENT_PANE").map_err(|_| anyhow!("this pane has no parent (YMUX_PARENT_PANE is not set)")),
    other => Ok(other.to_string()),
  }
}

fn self_pane() -> Option<String> {
  std::env::var("YMUX_PANE_ID").ok().filter(|s| !s.is_empty())
}

fn agent_argv(agent: Option<&str>, cmd: &[String]) -> Vec<String> {
  match (agent, cmd.is_empty()) {
    (_, false) => cmd.to_vec(),
    (Some(a), true) => crate::hub::split_command(a),
    (None, true) => vec![],
  }
}

/// Adds --model / --effort to a Claude Code command line.
fn with_model(mut argv: Vec<String>, model: Option<&str>, effort: Option<&str>) -> Result<Vec<String>> {
  if model.is_none() && effort.is_none() {
    return Ok(argv);
  }
  if crate::pane::Agent::detect(&argv) != crate::pane::Agent::Claude {
    bail!("--model and --effort work with Claude Code panes (--agent claude); for others pass flags after --");
  }
  if let Some(e) = effort {
    if !crate::control::EFFORTS.contains(&e) {
      bail!("--effort is one of: {}", crate::control::EFFORTS.join(", "));
    }
  }
  let mut extra = Vec::new();
  if let Some(m) = model {
    extra.extend(["--model".to_string(), m.to_string()]);
  }
  if let Some(e) = effort {
    extra.extend(["--effort".to_string(), e.to_string()]);
  }
  argv.splice(1..1, extra);
  Ok(argv)
}

fn read_text_arg(s: &str) -> Result<String> {
  match s.strip_prefix('@') {
    Some(path) => std::fs::read_to_string(path).with_context(|| format!("reading {path}")),
    None => Ok(s.to_string()),
  }
}

fn print(json_mode: bool, v: &Value, human: impl FnOnce(&Value) -> String) {
  if json_mode {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
  } else {
    let s = human(v);
    if !s.is_empty() {
      println!("{s}");
    }
  }
}

fn pane_line(p: &Value) -> String {
  let mut pills = String::new();
  if let Some(st) = p["status"].as_object() {
    for (k, v) in st {
      pills.push_str(&format!(" [{k}: {}]", v["value"].as_str().unwrap_or("")));
    }
  }
  let cache = match &p["cache"] {
    Value::Object(c) if c["requests"].as_u64().unwrap_or(0) > 0 => format!(" cache {:.0}% ${:.3}", c["hit_rate"].as_f64().unwrap_or(0.0) * 100.0, c["cost_usd"].as_f64().unwrap_or(0.0)),
    _ => String::new(),
  };
  format!(
    "{:<5} {:<4} {:<16} {:<8} {:<11}{}{}{}{}",
    p["id"].as_str().unwrap_or(""),
    p["workspace"].as_str().unwrap_or(""),
    p["display"].as_str().unwrap_or(""),
    p["agent"].as_str().unwrap_or(""),
    p["state"].as_str().unwrap_or(""),
    if p["attention"] == true { " (!)" } else { "" },
    if p["unread"].as_u64().unwrap_or(0) > 0 { format!(" {} msg", p["unread"]) } else { String::new() },
    cache,
    pills
  )
}

pub async fn run_client(cli: &Cli, cmd: &Cmd) -> Result<i32> {
  let g = &cli.global;
  let addr = ipc::resolve_socket(g.socket.as_deref(), &g.session);
  let js = g.json;
  if let Cmd::Hook { source, payload } = cmd {
    return Ok(run_hook(&addr, source, payload.as_deref()).await);
  }
  if let Cmd::Methods = cmd {
    for (m, d) in crate::protocol::METHODS {
      println!("{m:<18} {d}");
    }
    return Ok(0);
  }
  if let Cmd::AgentPrompt = cmd {
    let custom = crate::hooks::data_dir().join("agent-prompt.md");
    eprintln!("# {} (override: {})", if custom.exists() { "custom" } else { "built-in" }, custom.display());
    println!("{}", crate::server::agent_prompt());
    return Ok(0);
  }
  if let Cmd::Skill = cmd {
    print!("{}", crate::skill::SKILL_MD);
    return Ok(0);
  }
  if let Cmd::Setup { project, remove, dry_run } = cmd {
    return setup(*project, *remove, *dry_run).map(|_| 0);
  }
  let mut c = Client::connect(&addr).await?;
  match cmd {
    Cmd::Info => {
      let v = c.call("info", json!({})).await?;
      print(js, &v, |v| format!("ymux {} on {} · proxy {} · {} panes in {} workspaces", v["version"].as_str().unwrap_or(""), v["socket"].as_str().unwrap_or(""), v["proxy_url"].as_str().unwrap_or("off"), v["panes"], v["workspaces"]));
    }
    Cmd::New(a) => {
      let env: serde_json::Map<String, Value> = a.env.iter().filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.to_string(), json!(v)))).collect();
      let v = c
        .call(
          "pane.new",
          json!({
            "cmd": with_model(agent_argv(a.agent.as_deref(), &a.cmd), a.model.as_deref(), a.effort.as_deref())?, "prompt": a.prompt, "name": a.name, "split": a.split,
            "target": a.target.as_deref().map(pane_ref).transpose()?, "workspace": a.workspace, "cwd": a.cwd, "focus": a.focus,
            "proxy": !a.no_proxy, "env": env, "parent": self_pane(),
          }),
        )
        .await?;
      print(js, &v, |v| v["pane"].as_str().unwrap_or("").to_string());
    }
    Cmd::NewWorkspace(a) => {
      let v = c.call("workspace.new", json!({"name": a.name, "cwd": a.cwd, "cmd": agent_argv(a.agent.as_deref(), &a.cmd), "prompt": a.prompt, "select": a.select, "parent": self_pane()})).await?;
      print(js, &v, |v| format!("{} {}", v["workspace"].as_str().unwrap_or(""), v["pane"].as_str().unwrap_or("")));
    }
    Cmd::List { workspace } => {
      let v = c.call("pane.list", json!({"workspace": workspace})).await?;
      print(js, &v, |v| v.as_array().map(|a| a.iter().map(pane_line).collect::<Vec<_>>().join("\n")).unwrap_or_default());
    }
    Cmd::Workspaces => {
      let v = c.call("workspace.list", json!({})).await?;
      print(js, &v, |v| {
        v.as_array()
          .map(|a| a.iter().map(|w| format!("{} {:<14} {} panes{}", w["id"].as_str().unwrap_or(""), w["name"].as_str().unwrap_or(""), w["panes"].as_array().map_or(0, Vec::len), if w["active"] == true { " (visible)" } else { "" })).collect::<Vec<_>>().join("\n"))
          .unwrap_or_default()
      });
    }
    Cmd::SelectWorkspace { workspace } => {
      c.call("workspace.select", json!({"workspace": workspace})).await?;
    }
    Cmd::Send { pane, text, enter, keys, force } => {
      c.call("pane.send", json!({"pane": pane_ref(pane)?, "text": text, "enter": enter, "keys": keys, "force": force})).await?;
    }
    Cmd::Read { pane, lines, scrollback } => {
      let v = c.call("pane.read", json!({"pane": pane_ref(pane)?, "lines": lines, "scrollback": scrollback})).await?;
      print(js, &v, |v| v["text"].as_str().unwrap_or("").to_string());
    }
    Cmd::Wait { pane, until, pattern, timeout, quiet_ms } => {
      let v = c.call("pane.wait", json!({"pane": pane_ref(pane)?, "until": until, "pattern": pattern, "timeout_ms": timeout * 1000, "quiet_ms": quiet_ms})).await?;
      print(js, &v, |v| format!("{} {}{}", v["pane"].as_str().unwrap_or(""), v["state"].as_str().unwrap_or(""), if v["timed_out"] == true { " (timed out)" } else { "" }));
      if v["timed_out"] == true {
        return Ok(2);
      }
    }
    Cmd::Close { pane } => {
      c.call("pane.close", json!({"pane": pane_ref(pane)?})).await?;
    }
    Cmd::Focus { pane } => {
      c.call("pane.focus", json!({"pane": pane_ref(pane)?})).await?;
    }
    Cmd::Rename { pane, name } => {
      c.call("pane.rename", json!({"pane": pane_ref(pane)?, "name": name})).await?;
    }
    Cmd::Notify { body, title, pane } => {
      let pane = pane_ref(pane).ok();
      c.call("notify", json!({"pane": pane, "title": title, "body": body})).await?;
    }
    Cmd::Status { key, value, color, pane } => {
      c.call("status.set", json!({"pane": pane_ref(pane)?, "key": key, "value": value, "color": color})).await?;
    }
    Cmd::Msg { to, text, file, mode } => {
      let text = match (text, file) {
        (_, Some(f)) => std::fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?,
        (Some(t), None) => t.clone(),
        (None, None) => bail!("give the message text or --file"),
      };
      let to = if to == "*" || to == "all" { to.clone() } else { pane_ref(to)? };
      let v = c.call("msg.send", json!({"from": self_pane(), "to": to, "text": text, "mode": mode})).await?;
      print(js, &v, |v| v["deliveries"].as_array().map(|a| a.iter().map(|d| format!("{}: {}", d["pane"].as_str().unwrap_or(""), d["delivery"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")).unwrap_or_default());
    }
    Cmd::Ctl { pane, action, arg, wait } => {
      let v = c.call("pane.control", json!({"pane": pane_ref(pane)?, "action": action, "arg": arg.join(" "), "wait_ms": wait * 1000, "from": self_pane()})).await?;
      print(js, &v, |v| v["screen"].as_str().unwrap_or("").to_string());
    }
    Cmd::Inbox { pane, wait, keep } => {
      let v = c.call("msg.inbox", json!({"pane": pane_ref(pane)?, "wait_ms": wait * 1000, "keep": keep})).await?;
      print(js, &v, |v| {
        let msgs = v["messages"].as_array().cloned().unwrap_or_default();
        if msgs.is_empty() {
          return "(no messages)".into();
        }
        msgs.iter().map(|m| format!("--- #{} from {} ({}) ---\n{}", m["id"], m["from"].as_str().unwrap_or("user"), m["from_name"].as_str().unwrap_or(""), m["text"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")
      });
    }
    Cmd::Fanout(a) => return fanout(&mut c, a, js).await,
    Cmd::Cache { cmd } => match cmd {
      None | Some(CacheCmd::Stats { .. }) => {
        let pane = match cmd {
          Some(CacheCmd::Stats { pane: Some(p) }) => Some(pane_ref(p)?),
          _ => None,
        };
        let v = c.call("cache.stats", json!({"pane": pane})).await?;
        print(js, &v, cache_human);
      }
      Some(CacheCmd::Mode { mode, pane }) => {
        c.call("cache.config", json!({"mode": mode, "pane": pane.as_deref().map(pane_ref).transpose()?})).await?;
      }
      Some(CacheCmd::Keepalive { state, pane }) => {
        let on = matches!(state.as_str(), "on" | "true" | "1" | "yes");
        c.call("cache.config", json!({"keepalive": on, "pane": pane.as_deref().map(pane_ref).transpose()?})).await?;
      }
    },
    Cmd::Events => {
      c.call("events.subscribe", json!({})).await?;
      while let Some(ev) = c.next_event().await? {
        println!("{}", serde_json::to_string(&ev)?);
      }
    }
    Cmd::Rpc { method, params } => {
      let p: Value = match params {
        Some(s) => serde_json::from_str(s).context("params must be JSON")?,
        None => json!({}),
      };
      let v = c.call(method, p).await?;
      println!("{}", serde_json::to_string_pretty(&v)?);
    }
    Cmd::Server { .. } | Cmd::Tui { .. } | Cmd::Hook { .. } | Cmd::Methods | Cmd::Skill | Cmd::AgentPrompt | Cmd::Setup { .. } => unreachable!(),
  }
  Ok(0)
}

fn cache_human(v: &Value) -> String {
  let row = |p: &Value| {
    format!(
      "{:<6} {:>5} req  hit {:>5.1}%  read {:>8}  write {:>8}  uncached {:>7}  out {:>7}  ${:.4} (no-cache ${:.4}, saved {:.0}%){}{}",
      p["pane"].as_str().unwrap_or(""),
      p["requests"],
      p["hit_rate"].as_f64().unwrap_or(0.0) * 100.0,
      crate::cache::usage::human(p["cache_read"].as_u64().unwrap_or(0)),
      crate::cache::usage::human(p["cache_write"].as_u64().unwrap_or(0)),
      crate::cache::usage::human(p["uncached_input"].as_u64().unwrap_or(0)),
      crate::cache::usage::human(p["output"].as_u64().unwrap_or(0)),
      p["cost_usd"].as_f64().unwrap_or(0.0),
      p["no_cache_cost_usd"].as_f64().unwrap_or(0.0),
      p["saved_pct"].as_f64().unwrap_or(0.0),
      if p["keepalives"].as_u64().unwrap_or(0) > 0 { format!("  keep-alive {} (${:.4})", p["keepalives"], p["keepalive_cost_usd"].as_f64().unwrap_or(0.0)) } else { String::new() },
      if p["cache_warnings"].as_u64().unwrap_or(0) > 0 { format!("\n       {} warning(s), last: {}", p["cache_warnings"], p["last_warning"].as_str().unwrap_or("")) } else { String::new() },
    )
  };
  if v.is_null() {
    return "no requests from that pane yet".into();
  }
  if v.get("panes").is_none() {
    return row(v);
  }
  let mut out = format!(
    "proxy {} -> {} · mode {} · keep-alive {}\n",
    v["proxy_url"].as_str().unwrap_or("off"),
    v["config"]["upstream"].as_str().unwrap_or(""),
    v["config"]["mode"].as_str().unwrap_or(""),
    if v["config"]["keepalive"] == true { "on" } else { "off" }
  );
  let panes = v["panes"].as_array().cloned().unwrap_or_default();
  if panes.is_empty() {
    out.push_str("no API requests seen yet");
  }
  let (mut spent, mut without) = (0.0, 0.0);
  for p in &panes {
    out.push_str(&row(p));
    out.push('\n');
    spent += p["cost_usd"].as_f64().unwrap_or(0.0);
    without += p["no_cache_cost_usd"].as_f64().unwrap_or(0.0);
  }
  if !panes.is_empty() {
    let sum = |k: &str| panes.iter().map(|p| p[k].as_u64().unwrap_or(0)).sum::<u64>();
    let (req, read, write, unc, out_t) = (sum("requests"), sum("cache_read"), sum("cache_write"), sum("uncached_input"), sum("output"));
    let prompt = read + write + unc;
    let h = crate::cache::usage::human;
    out.push_str(&format!(
      "total  {:>5} req  hit {:>5.1}%  read {:>8}  write {:>8}  uncached {:>7}  out {:>7}  ${spent:.4} (no-cache ${without:.4}, saved {:.0}%)",
      req,
      if prompt > 0 { read as f64 / prompt as f64 * 100.0 } else { 0.0 },
      h(read),
      h(write),
      h(unc),
      h(out_t),
      if without > 0.0 { (1.0 - spent / without) * 100.0 } else { 0.0 }
    ));
  }
  out.trim_end().to_string()
}

/// Builds worker `k`'s prompt: the brief first and identical for every
/// worker (so the shared part of the conversation is one cache prefix), the
/// worker's own part last.
pub fn worker_prompt(brief: &str, task: &str, k: usize, n: usize, names: &[String], report: &str, has_parent: bool) -> String {
  let others: Vec<&String> = names.iter().enumerate().filter(|(i, _)| *i + 1 != k).map(|(_, n)| n).collect();
  let mut s = format!("{}\n\n---\nYou are worker {k} of {n} in a ymux fan-out. Your part:\n{task}\n\nWhen you finish, write your report to {report}", brief.trim_end());
  if has_parent {
    s.push_str(" and then send it to the coordinator with: ymux msg --to parent --file \"{REPORT}\"".replace("{REPORT}", report).as_str());
  }
  s.push('.');
  if !others.is_empty() {
    s.push_str(&format!(" The other workers are {}; message one with `ymux msg --to <name> \"...\"` only if you find something it needs.", others.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
  }
  s
}

async fn fanout(c: &mut Client, a: &FanoutArgs, js: bool) -> Result<i32> {
  let brief = read_text_arg(&a.brief)?;
  let cwd = a.cwd.clone().unwrap_or(std::env::current_dir()?);
  let run = format!("{}-{}", a.name, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs());
  let dir = cwd.join(".ymux").join("fanout").join(&run);
  std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
  let parent = self_pane();
  let n = a.tasks.len();
  let names: Vec<String> = (1..=n).map(|k| format!("worker-{k}")).collect();
  let argv = crate::hub::split_command(&a.agent);
  let mut panes = Vec::new();
  let mut ws = String::new();
  let info = c.call("info", json!({})).await?;
  let proxied = !info["proxy_url"].is_null();
  for (i, task) in a.tasks.iter().enumerate() {
    let k = i + 1;
    let report = dir.join(format!("worker-{k}.md"));
    let prompt = worker_prompt(&brief, read_text_arg(task)?.as_str(), k, n, &names, &report.to_string_lossy(), parent.is_some());
    let pane = if i == 0 {
      let v = c.call("workspace.new", json!({"name": a.name, "pane_name": names[0], "cwd": cwd, "cmd": argv, "prompt": prompt, "parent": parent, "select": parent.is_none()})).await?;
      ws = v["workspace"].as_str().unwrap_or("").to_string();
      v["pane"].as_str().unwrap_or("").to_string()
    } else {
      let v = c.call("pane.new", json!({"workspace": ws, "name": names[i], "cmd": argv, "prompt": prompt, "cwd": cwd, "parent": parent})).await?;
      v["pane"].as_str().unwrap_or("").to_string()
    };
    if !js {
      eprintln!("started {} as {pane} ({})", names[i], task.chars().take(60).collect::<String>());
    }
    panes.push(pane.clone());
    // Let the first worker write the shared prefix (system, tools, project
    // context) to the cache, so the others read it instead of all paying
    // the write at once.
    if i == 0 && n > 1 && proxied && !a.no_stagger {
      let start = Instant::now();
      while start.elapsed() < Duration::from_secs(60) {
        let v = c.call("cache.stats", json!({"pane": pane})).await?;
        if v["requests"].as_u64().unwrap_or(0) > 0 {
          if !js {
            eprintln!("shared prefix cached by {} after {:.1}s; starting the rest", names[0], start.elapsed().as_secs_f32());
          }
          break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
      }
    }
  }
  let summary = json!({"workspace": ws, "panes": panes, "names": names, "reports": dir});
  if !a.wait {
    print(js, &summary, |v| format!("workspace {} · panes {} · reports in {}", v["workspace"].as_str().unwrap_or(""), panes.join(" "), v["reports"].as_str().unwrap_or("")));
    return Ok(0);
  }
  let deadline = Instant::now() + Duration::from_secs(a.timeout);
  let mut done = vec![false; n];
  while Instant::now() < deadline && done.iter().any(|d| !d) {
    for (i, pane) in panes.iter().enumerate() {
      if done[i] {
        continue;
      }
      let report = dir.join(format!("worker-{}.md", i + 1));
      let exited = c.call("pane.list", json!({"workspace": ws})).await?.as_array().is_some_and(|ps| ps.iter().any(|p| p["id"] == *pane && p["state"] == "exited"));
      if report.exists() || exited {
        done[i] = true;
        if !js {
          eprintln!("{} reported", names[i]);
        }
      }
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
  }
  let mut reports = Vec::new();
  for (i, pane) in panes.iter().enumerate() {
    let path = dir.join(format!("worker-{}.md", i + 1));
    let text = std::fs::read_to_string(&path).ok();
    reports.push(json!({"worker": names[i], "pane": pane, "report": path, "text": text, "done": done[i]}));
  }
  let out = json!({"workspace": ws, "reports": reports});
  print(js, &out, |v| {
    v["reports"]
      .as_array()
      .unwrap()
      .iter()
      .map(|r| format!("=== {} ({}) ===\n{}", r["worker"].as_str().unwrap_or(""), r["pane"].as_str().unwrap_or(""), r["text"].as_str().unwrap_or("(no report)")))
      .collect::<Vec<_>>()
      .join("\n\n")
  });
  Ok(if done.iter().all(|d| *d) { 0 } else { 2 })
}

/// The hook entry point. Never fails loudly and never blocks the agent for
/// long: outside ymux it exits at once.
async fn run_hook(addr: &str, source: &str, payload: Option<&str>) -> i32 {
  let Some(pane) = self_pane() else { return 0 };
  // When the hook started: hooks run as separate processes and can reach
  // the server out of order, so the server orders them by this.
  let sent_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0);
  let payload = crate::hooks::read_payload(source, payload);
  let fut = async {
    let mut c = Client::connect(addr).await?;
    c.call("hook", json!({"pane": pane, "source": source, "payload": payload, "sent_at": sent_at})).await
  };
  let Ok(Ok(v)) = tokio::time::timeout(Duration::from_secs(5), fut).await else { return 0 };
  if source == "claude" {
    let event = v["event"].as_str().unwrap_or("");
    let msgs = v["messages"].as_array().cloned().unwrap_or_default();
    if let Some(out) = crate::hooks::claude_hook_output(event, &msgs) {
      println!("{out}");
    }
  }
  0
}

fn setup(project: bool, remove: bool, dry_run: bool) -> Result<()> {
  let exe = std::env::current_exe()?;
  let base = if project { std::env::current_dir()?.join(".claude") } else { crate::hooks::home_dir().ok_or_else(|| anyhow!("no home directory"))?.join(".claude") };
  let settings = base.join(if project { "settings.local.json" } else { "settings.json" });
  println!("{}", crate::hooks::install_claude_hooks(&settings, &exe, remove, dry_run)?);
  println!("{}", crate::skill::install(&base.join("skills"), remove, dry_run)?);
  Ok(())
}
