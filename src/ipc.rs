//! Control socket: a named pipe on Windows, a Unix socket in a private
//! directory elsewhere.
//!
//! Windows: `\\.\pipe\ymux-<user>-<session>` (the default pipe ACL only
//! lets the creating user and administrators write to it).
//! Unix: `$XDG_RUNTIME_DIR/ymux/<session>.sock`, or
//! `<tmp>/ymux-<uid>/<session>.sock`, in a 0700 directory. Abstract
//! namespace sockets are not used: any local user could connect to them.

#![allow(deprecated)] // interprocess marks split() deprecated; halves are what we want here
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use interprocess::local_socket::tokio::{Stream, prelude::*};
use interprocess::local_socket::{GenericFilePath, GenericNamespaced, ListenerOptions, Name};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::protocol::{Request, Response};

pub const ENV_SOCKET: &str = "YMUX_SOCKET";

/// The default socket address for a session name.
pub fn default_socket(session: &str) -> String {
  #[cfg(windows)]
  {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    format!("ymux-{}-{}", sanitize(&user), sanitize(session))
  }
  #[cfg(not(windows))]
  {
    let dir = match std::env::var_os("XDG_RUNTIME_DIR") {
      Some(d) if !d.is_empty() => std::path::PathBuf::from(d).join("ymux"),
      _ => std::env::temp_dir().join(format!("ymux-{}", unsafe { libc::getuid() })),
    };
    dir.join(format!("{}.sock", sanitize(session))).to_string_lossy().into_owned()
  }
}

fn sanitize(s: &str) -> String {
  s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// Socket address from the environment (inside a pane) or the session.
pub fn resolve_socket(explicit: Option<&str>, session: &str) -> String {
  if let Some(s) = explicit {
    return s.to_string();
  }
  match std::env::var(ENV_SOCKET) {
    Ok(s) if !s.is_empty() => s,
    _ => default_socket(session),
  }
}

fn is_path(addr: &str) -> bool {
  addr.contains('/') || addr.contains('\\')
}

fn to_name(addr: &str) -> Result<Name<'_>> {
  Ok(if is_path(addr) && !addr.starts_with(r"\\.\pipe\") {
    addr.to_fs_name::<GenericFilePath>()?
  } else {
    let short = addr.strip_prefix(r"\\.\pipe\").unwrap_or(addr);
    short.to_ns_name::<GenericNamespaced>()?
  })
}

pub type Handler = Arc<dyn Fn(Request, ConnCtx) -> futures_util::future::BoxFuture<'static, Response> + Send + Sync>;

/// Lets a handler turn its connection into an event stream.
#[derive(Clone)]
pub struct ConnCtx {
  pub stream_tx: tokio::sync::mpsc::UnboundedSender<Value>,
}

/// Binds the socket. Fails when another server already answers on it.
pub async fn bind(addr: &str) -> Result<interprocess::local_socket::tokio::Listener> {
  if connect(addr).await.is_ok() {
    bail!("a ymux server is already running on {addr} (use --session NAME to start another)");
  }
  #[cfg(unix)]
  if is_path(addr) {
    use std::os::unix::fs::PermissionsExt;
    let p = std::path::Path::new(addr);
    if let Some(dir) = p.parent() {
      std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
      std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    // A stale socket file from a crashed server: nobody answered above.
    let _ = std::fs::remove_file(p);
  }
  let name = to_name(addr)?;
  ListenerOptions::new().name(name).create_tokio().with_context(|| format!("binding control socket {addr}"))
}

pub async fn serve(listener: interprocess::local_socket::tokio::Listener, handler: Handler) {
  loop {
    let conn = match listener.accept().await {
      Ok(c) => c,
      Err(_) => {
        tokio::time::sleep(Duration::from_millis(50)).await;
        continue;
      }
    };
    let h = handler.clone();
    tokio::spawn(async move {
      let _ = handle_conn(conn, h).await;
    });
  }
}

async fn handle_conn(conn: Stream, handler: Handler) -> Result<()> {
  let (r, mut w) = conn.split();
  let mut lines = BufReader::new(r).lines();
  let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
  let ctx = ConnCtx { stream_tx: tx };
  loop {
    tokio::select! {
      line = lines.next_line() => {
        let Some(line) = line? else { break };
        if line.trim().is_empty() { continue; }
        let resp = match serde_json::from_str::<Request>(&line) {
          Ok(req) => handler(req, ctx.clone()).await,
          Err(e) => Response::err(0, format!("invalid request: {e}")),
        };
        let mut s = serde_json::to_string(&resp)?;
        s.push('\n');
        w.write_all(s.as_bytes()).await?;
      }
      ev = rx.recv() => {
        let Some(ev) = ev else { continue };
        let mut s = serde_json::to_string(&json!({"event": ev}))?;
        s.push('\n');
        w.write_all(s.as_bytes()).await?;
      }
    }
  }
  Ok(())
}

pub async fn connect(addr: &str) -> Result<Stream> {
  let name = to_name(addr)?;
  let s = tokio::time::timeout(Duration::from_secs(3), Stream::connect(name))
    .await
    .map_err(|_| anyhow!("timed out connecting to {addr}"))??;
  Ok(s)
}

/// A connected control client.
pub struct Client {
  lines: tokio::io::Lines<BufReader<interprocess::local_socket::tokio::RecvHalf>>,
  w: interprocess::local_socket::tokio::SendHalf,
  next_id: u64,
}

impl Client {
  pub async fn connect(addr: &str) -> Result<Client> {
    let s = connect(addr).await.with_context(|| {
      format!("no ymux server on {addr}. Start one with `ymux` (or `ymux server` for headless).")
    })?;
    let (r, w) = s.split();
    Ok(Client { lines: BufReader::new(r).lines(), w, next_id: 1 })
  }

  pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
    let id = self.next_id;
    self.next_id += 1;
    let req = Request { id, method: method.to_string(), params };
    let mut s = serde_json::to_string(&req)?;
    s.push('\n');
    self.w.write_all(s.as_bytes()).await?;
    loop {
      let line = self.lines.next_line().await?.ok_or_else(|| anyhow!("server closed the connection"))?;
      let v: Value = serde_json::from_str(&line)?;
      if v.get("event").is_some() {
        continue;
      }
      let resp: Response = serde_json::from_value(v)?;
      if resp.id != id {
        continue;
      }
      if let Some(e) = resp.error {
        bail!("{}", e.message);
      }
      return Ok(resp.result.unwrap_or(Value::Null));
    }
  }

  /// Next streamed event (after `events.subscribe`).
  pub async fn next_event(&mut self) -> Result<Option<Value>> {
    while let Some(line) = self.lines.next_line().await? {
      let v: Value = serde_json::from_str(&line)?;
      if let Some(ev) = v.get("event") {
        return Ok(Some(ev.clone()));
      }
    }
    Ok(None)
  }
}
