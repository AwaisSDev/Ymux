//! The GUI: a local web app (xterm.js terminals, cmux-style sidebar) served
//! on 127.0.0.1 and shown in a chromeless app window.
//!
//! Security: the server only answers requests whose Host is 127.0.0.1 or
//! localhost (no DNS rebinding), and the WebSocket that can type into panes
//! needs the random per-run token that is only in the URL ymux opened.
//!
//! WebSocket protocol (JSON text frames):
//!
//! ```text
//! <- {"t":"state","s":{...ui.state...}}         on change
//! <- {"t":"event","e":{...}}                    hub events (notifications, ...)
//! <- {"t":"out","p":"p1","d":"<base64>","replay":bool}
//! -> {"t":"sub","p":"p1"} / {"t":"unsub","p":"p1"}
//! -> {"t":"in","p":"p1","d":"text"}
//! -> {"t":"resize","p":"p1","rows":40,"cols":120}
//! -> {"t":"call","id":7,"method":"pane.new","params":{...}}
//! <- {"t":"res","id":7,"result":...} | {"t":"res","id":7,"error":"..."}
//! ```

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use crate::hub::Hub;

const INDEX: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const APP_CSS: &str = include_str!("../web/app.css");
const XTERM_JS: &str = include_str!("../web/vendor/xterm.js");
const XTERM_CSS: &str = include_str!("../web/vendor/xterm.css");
const FIT_JS: &str = include_str!("../web/vendor/addon-fit.js");
const LINKS_JS: &str = include_str!("../web/vendor/addon-web-links.js");
const LUCIDE_JS: &str = include_str!("../web/vendor/lucide.js");
const BRANDS_JS: &str = include_str!("../web/vendor/brands.js");
const OAI_JS: &str = include_str!("../web/vendor/oai-icons.js");
const WEBGL_JS: &str = include_str!("../web/vendor/addon-webgl.js");
const FONT_INTER: &[u8] = include_bytes!("../web/vendor/fonts/inter.woff2");
const FONT_MONO_400: &[u8] = include_bytes!("../web/vendor/fonts/geist-mono-400.woff2");
const FONT_MONO_600: &[u8] = include_bytes!("../web/vendor/fonts/geist-mono-600.woff2");

#[derive(Clone)]
pub struct Web {
  pub hub: Arc<Hub>,
  pub token: String,
  pub quit: Arc<Notify>,
  /// The first pane's command, started once the window has measured itself
  /// (so it starts at its final size).
  pub first: Arc<std::sync::Mutex<Option<Vec<String>>>>,
}

/// A random token from the OS (no extra crate: the std hasher's keys are
/// seeded from the OS RNG).
pub fn random_token() -> String {
  use std::hash::{BuildHasher, Hasher};
  let mut out = String::new();
  for i in 0..4u64 {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(i ^ std::process::id() as u64);
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    out.push_str(&format!("{:016x}", h.finish()));
  }
  out
}

fn host_ok(headers: &HeaderMap) -> bool {
  let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
  let name = host.rsplit_once(':').map_or(host, |(h, _)| h);
  matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

fn asset(ct: &'static str, body: &'static str) -> Response {
  ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}

fn font(body: &'static [u8]) -> Response {
  ([(header::CONTENT_TYPE, "font/woff2"), (header::CACHE_CONTROL, "max-age=31536000, immutable")], body).into_response()
}

pub fn router(web: Web) -> Router {
  Router::new()
    .route("/", get(index))
    .route("/app.js", get(|| async { asset("text/javascript; charset=utf-8", APP_JS) }))
    .route("/app.css", get(|| async { asset("text/css; charset=utf-8", APP_CSS) }))
    .route("/vendor/xterm.js", get(|| async { asset("text/javascript; charset=utf-8", XTERM_JS) }))
    .route("/vendor/xterm.css", get(|| async { asset("text/css; charset=utf-8", XTERM_CSS) }))
    .route("/vendor/addon-fit.js", get(|| async { asset("text/javascript; charset=utf-8", FIT_JS) }))
    .route("/vendor/addon-web-links.js", get(|| async { asset("text/javascript; charset=utf-8", LINKS_JS) }))
    .route("/vendor/lucide.js", get(|| async { asset("text/javascript; charset=utf-8", LUCIDE_JS) }))
    .route("/vendor/brands.js", get(|| async { asset("text/javascript; charset=utf-8", BRANDS_JS) }))
    .route("/vendor/oai-icons.js", get(|| async { asset("text/javascript; charset=utf-8", OAI_JS) }))
    .route("/vendor/addon-webgl.js", get(|| async { asset("text/javascript; charset=utf-8", WEBGL_JS) }))
    .route("/fonts/inter.woff2", get(|| async { font(FONT_INTER) }))
    .route("/fonts/geist-mono-400.woff2", get(|| async { font(FONT_MONO_400) }))
    .route("/fonts/geist-mono-600.woff2", get(|| async { font(FONT_MONO_600) }))
    .route("/ws", get(ws))
    .layer(axum::middleware::from_fn(|req: axum::extract::Request, next: axum::middleware::Next| async move {
      if !host_ok(req.headers()) {
        return (StatusCode::FORBIDDEN, "ymux: bad host").into_response();
      }
      next.run(req).await
    }))
    .with_state(web)
}

async fn index(State(web): State<Web>, Query(q): Query<HashMap<String, String>>) -> Response {
  if q.get("token") != Some(&web.token) {
    return (StatusCode::FORBIDDEN, axum::response::Html("<body style='font:15px system-ui;background:#111;color:#ddd;padding:40px'>Open ymux from its app window (the link ymux printed has the access token).</body>")).into_response();
  }
  ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], INDEX).into_response()
}

async fn ws(State(web): State<Web>, Query(q): Query<HashMap<String, String>>, upgrade: WebSocketUpgrade) -> Response {
  if q.get("token") != Some(&web.token) {
    return StatusCode::FORBIDDEN.into_response();
  }
  upgrade.max_message_size(16 * 1024 * 1024).on_upgrade(move |socket| session(web, socket))
}

fn b64(b: &[u8]) -> String {
  base64::engine::general_purpose::STANDARD.encode(b)
}

async fn session(web: Web, socket: WebSocket) {
  let (mut sink, mut stream) = socket.split();
  let (tx, mut rx) = mpsc::unbounded_channel::<String>();
  let writer = tokio::spawn(async move {
    while let Some(m) = rx.recv().await {
      if sink.send(Message::Text(m.into())).await.is_err() {
        break;
      }
    }
  });

  // State: pushed whenever it changes (checked every 250 ms, so spinners
  // and "working -> idle" transitions show up without events).
  let hub = web.hub.clone();
  let stx = tx.clone();
  let state_task = tokio::spawn(async move {
    let mut last = String::new();
    let mut events = hub.subscribe();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
      tokio::select! {
        _ = tick.tick() => {}
        ev = events.recv() => {
          if let Ok(ev) = ev {
            if stx.send(json!({"t": "event", "e": ev}).to_string()).is_err() { break; }
          }
        }
      }
      let s = hub.ui_state().to_string();
      if s != last {
        if stx.send(format!("{{\"t\":\"state\",\"s\":{s}}}")).is_err() {
          break;
        }
        last = s;
      }
    }
  });

  let mut subs: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
  while let Some(Ok(msg)) = stream.next().await {
    let text = match msg {
      Message::Text(t) => t.to_string(),
      Message::Close(_) => break,
      _ => continue,
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
    let pane_id = v["p"].as_str().unwrap_or("").to_string();
    match v["t"].as_str().unwrap_or("") {
      "sub" => {
        if subs.contains_key(&pane_id) {
          continue;
        }
        let Some(pane) = web.hub.pane(&pane_id) else { continue };
        let otx = tx.clone();
        let id = pane_id.clone();
        let handle = tokio::spawn(async move {
          loop {
            let (replay, mut live) = pane.attach();
            if otx.send(json!({"t": "out", "p": id, "d": b64(&replay), "replay": true}).to_string()).is_err() {
              return;
            }
            loop {
              match live.recv().await {
                Ok(first) => {
                  // Coalesce bursts into one frame.
                  let mut buf = first.to_vec();
                  let start = Instant::now();
                  while buf.len() < 256 * 1024 && start.elapsed() < Duration::from_millis(4) {
                    match live.try_recv() {
                      Ok(b) => buf.extend_from_slice(&b),
                      Err(_) => break,
                    }
                  }
                  if otx.send(json!({"t": "out", "p": id, "d": b64(&buf)}).to_string()).is_err() {
                    return;
                  }
                }
                // Too far behind: start over from a fresh replay.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break,
                Err(_) => return,
              }
            }
          }
        });
        subs.insert(pane_id, handle);
      }
      "unsub" => {
        if let Some(h) = subs.remove(&pane_id) {
          h.abort();
        }
      }
      "in" => {
        if let (Some(p), Some(d)) = (web.hub.pane(&pane_id), v["d"].as_str()) {
          p.meta.lock().unwrap().last_human = Some(Instant::now());
          let _ = p.write_input(d.as_bytes());
        }
      }
      "hello" => {
        let rows = v["rows"].as_u64().unwrap_or(30) as u16;
        let cols = v["cols"].as_u64().unwrap_or(100) as u16;
        web.hub.set_gui_size(rows, cols);
        start_first(&web);
      }
      "resize" => {
        if let Some(p) = web.hub.pane(&pane_id) {
          let rows = v["rows"].as_u64().unwrap_or(24) as u16;
          let cols = v["cols"].as_u64().unwrap_or(80) as u16;
          p.resize(rows, cols);
        }
      }
      "call" => {
        let id = v["id"].clone();
        let method = v["method"].as_str().unwrap_or("").to_string();
        if method == "app.quit" {
          web.quit.notify_waiters();
          continue;
        }
        let hub = web.hub.clone();
        let ctx = tx.clone();
        let params = v["params"].clone();
        tokio::spawn(async move {
          let r = match hub.call(&method, &params, None).await {
            Ok(res) => json!({"t": "res", "id": id, "result": res}),
            Err(e) => json!({"t": "res", "id": id, "error": format!("{e:#}")}),
          };
          let _ = ctx.send(r.to_string());
        });
      }
      _ => {}
    }
  }
  for (_, h) in subs {
    h.abort();
  }
  state_task.abort();
  writer.abort();
}

/// Opens the first workspace if it is still pending.
pub fn start_first(web: &Web) {
  let argv = web.first.lock().unwrap().take();
  if let Some(argv) = argv {
    if web.hub.workspace_count() == 0 {
      let r = web.hub.new_workspace(None, None, crate::hub::NewPane { argv, focus: true, proxy: true, ..Default::default() }, true);
      if let Err(e) = r {
        web.hub.notify(None, "could not start the first pane", &format!("{e:#}"));
      }
    }
  }
}

pub async fn serve(listener: tokio::net::TcpListener, web: Web) {
  let _ = axum::serve(listener, router(web)).await;
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn host_check() {
    let mut h = HeaderMap::new();
    h.insert(header::HOST, "127.0.0.1:4000".parse().unwrap());
    assert!(host_ok(&h));
    h.insert(header::HOST, "evil.example:4000".parse().unwrap());
    assert!(!host_ok(&h));
  }

  #[test]
  fn tokens_differ() {
    let a = random_token();
    assert_eq!(a.len(), 64);
    assert_ne!(a, random_token());
  }
}
