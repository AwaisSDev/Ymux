//! Starting a hub: control socket, proxy, and (optionally) the TUI.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::json;

use crate::cache::proxy::{CacheBook, Mode, ProxyConfig};
use crate::hub::{Hub, HubConfig, NewPane};
use crate::ipc;
use crate::protocol::Response;

#[derive(Clone, Debug)]
pub struct ServerOptions {
  pub socket: String,
  pub proxy: bool,
  pub proxy_port: u16,
  pub upstream: Option<String>,
  pub cache_mode: Mode,
  pub keepalive: bool,
  pub keepalive_max_idle_mins: u64,
  pub prefix_ttl_1h: bool,
  pub hooks: bool,
  pub agent_prompt: bool,
  pub quiet_ms: u64,
  /// Send anonymous usage pings (see telemetry.rs).
  pub telemetry: bool,
}

pub const DEFAULT_UPSTREAM: &str = "https://api.anthropic.com";

/// Upstream for the proxy: explicit, else the ANTHROPIC_BASE_URL ymux was
/// started with (unless it points at a ymux proxy), else Anthropic.
pub fn pick_upstream(explicit: Option<&str>) -> String {
  if let Some(u) = explicit {
    return u.trim_end_matches('/').to_string();
  }
  match std::env::var("ANTHROPIC_BASE_URL") {
    Ok(u) if !u.is_empty() && !(u.contains("127.0.0.1") && u.contains("/p/")) => u.trim_end_matches('/').to_string(),
    _ => DEFAULT_UPSTREAM.to_string(),
  }
}

pub const BUILTIN_AGENT_PROMPT: &str = include_str!("agent_prompt.md");

/// The agent system prompt: `<data dir>/agent-prompt.md` if the user wrote
/// one, else the built-in text.
pub fn agent_prompt() -> String {
  let custom = crate::hooks::data_dir().join("agent-prompt.md");
  match std::fs::read_to_string(&custom) {
    Ok(s) if !s.trim().is_empty() => s.trim_end().to_string(),
    _ => BUILTIN_AGENT_PROMPT.trim_end().to_string(),
  }
}

pub struct Running {
  pub hub: Arc<Hub>,
  pub runtime: tokio::runtime::Runtime,
}

pub fn start(opts: &ServerOptions) -> Result<Running> {
  let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(4).thread_name("ymux-rt").build()?;
  let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ymux"));
  let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
  let book = CacheBook::new(ProxyConfig {
    upstream: pick_upstream(opts.upstream.as_deref()),
    mode: opts.cache_mode,
    keepalive: opts.keepalive,
    keepalive_max_idle: Duration::from_secs(opts.keepalive_max_idle_mins * 60),
    prefix_one_hour: opts.prefix_ttl_1h,
  });
  let (listener, proxy) = runtime.block_on(async {
    let listener = ipc::bind(&opts.socket).await?;
    let proxy = if opts.proxy {
      let l = tokio::net::TcpListener::bind(("127.0.0.1", opts.proxy_port)).await.with_context(|| format!("binding the cache proxy on 127.0.0.1:{}", opts.proxy_port))?;
      Some(l)
    } else {
      None
    };
    anyhow::Ok((listener, proxy))
  })?;
  let proxy_url = proxy.as_ref().and_then(|l| l.local_addr().ok()).map(|a| format!("http://{a}"));
  let hub = Hub::new(
    HubConfig {
      socket: opts.socket.clone(),
      exe,
      data_dir: crate::hooks::data_dir(),
      proxy_url,
      inject_hooks: opts.hooks,
      agent_prompt: if opts.agent_prompt { Some(agent_prompt()) } else { None },
      quiet_ms: opts.quiet_ms,
      cwd,
    },
    book.clone(),
  );
  let h = hub.clone();
  let handler: ipc::Handler = Arc::new(move |req, ctx| {
    let h = h.clone();
    Box::pin(async move {
      match h.call(&req.method, &req.params, Some(ctx)).await {
        Ok(v) => Response::ok(req.id, v),
        Err(e) => Response::err(req.id, format!("{e:#}")),
      }
    })
  });
  runtime.spawn(ipc::serve(listener, handler));
  if crate::telemetry::enabled(!opts.telemetry) {
    crate::telemetry::spawn(&runtime, crate::hooks::data_dir());
  }
  if let Some(l) = proxy {
    runtime.spawn(crate::cache::proxy::serve(l, book));
  }
  Ok(Running { hub, runtime })
}

/// `ymux server`: no TUI, runs until Ctrl-C.
pub fn run_headless(opts: &ServerOptions, first: Option<Vec<String>>) -> Result<()> {
  let r = start(opts)?;
  if let Some(argv) = first {
    r.hub.new_workspace(None, None, NewPane { argv, focus: true, proxy: true, ..Default::default() }, true)?;
  }
  eprintln!("{}", json!({"ymux": "server", "socket": opts.socket, "proxy_url": r.hub.cfg.proxy_url, "pid": std::process::id()}));
  r.runtime.block_on(async {
    let _ = tokio::signal::ctrl_c().await;
  });
  for (_, _, _, panes) in r.hub.sidebar() {
    for p in panes {
      p.kill();
    }
  }
  Ok(())
}
