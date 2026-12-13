//! A local Anthropic API proxy that measures (and optionally improves)
//! prompt caching per pane.
//!
//! Every pane gets `ANTHROPIC_BASE_URL=http://127.0.0.1:<port>/p/<pane>`,
//! so Claude Code, the Codeply harness, Aider, or any Anthropic SDK program
//! started in that pane sends its requests here. The proxy forwards them
//! upstream unchanged, reads `usage` from the response (JSON or SSE stream,
//! without buffering the stream) and keeps a ledger per pane: hit rate,
//! cost, savings against no caching, and the harness's cache-health check.
//!
//! Two opt-in behaviours from the harness:
//! - `optimize` mode: requests with no `cache_control` get the harness's
//!   breakpoint layout (see `optimize.rs`). Cache-aware bodies are never
//!   touched; in `observe` mode (the default) nothing is.
//! - keep-alive: while a pane is idle, its last request is re-sent with
//!   `max_tokens: 0` at 80% of the cache TTL, so coming back costs a cache
//!   read instead of a full re-write. Off by default: it spends the user's
//!   tokens, and it stops after `keepalive_max_idle`.

use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskCx, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper::{Request, Response, StatusCode};
use serde::Serialize;
use serde_json::{Value, json};

use super::optimize;
use super::usage::{Ledger, LedgerSnapshot, Usage};

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Body = UnsyncBoxBody<Bytes, BoxError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
  Observe,
  Optimize,
}

impl Mode {
  pub fn parse(s: &str) -> Option<Mode> {
    match s {
      "observe" => Some(Mode::Observe),
      "optimize" => Some(Mode::Optimize),
      _ => None,
    }
  }
}

#[derive(Clone, Debug)]
pub struct ProxyConfig {
  pub upstream: String,
  pub mode: Mode,
  pub keepalive: bool,
  pub keepalive_max_idle: Duration,
  pub prefix_one_hour: bool,
}

struct LastRequest {
  url: String,
  headers: HeaderMap,
  body: Value,
  lineage: u64,
  model: String,
  ttl: Duration,
}

struct PaneCache {
  ledger: Ledger,
  mode: Mode,
  keepalive: bool,
  /// lineage -> (message count, hash of those messages) of the last request
  prev: HashMap<u64, (usize, u64)>,
  last: Option<LastRequest>,
  generation: u64,
  last_activity: Instant,
}

pub type WarningSink = Arc<dyn Fn(&str, &str) + Send + Sync>;
/// Hears every response: pane, model, its usage, and whether it was a keep-alive.
pub type UsageSink = Arc<dyn Fn(&str, &str, &Usage, bool) + Send + Sync>;

pub struct CacheBook {
  cfg: Mutex<ProxyConfig>,
  panes: Mutex<HashMap<String, PaneCache>>,
  /// The client for upstream requests. Building it fails on a system with no CA certificates;
  /// YMUX still runs then, and proxied requests answer with why.
  client: Result<reqwest::Client, String>,
  on_warning: Mutex<Option<WarningSink>>,
  on_usage: Mutex<Option<UsageSink>>,
}

#[derive(Serialize, Debug, Clone)]
pub struct PaneCacheView {
  pub pane: String,
  pub mode: Mode,
  pub keepalive: bool,
  #[serde(flatten)]
  pub ledger: LedgerSnapshot,
}

impl CacheBook {
  pub fn new(cfg: ProxyConfig) -> Arc<CacheBook> {
    let client = reqwest::Client::builder()
      .connect_timeout(Duration::from_secs(30))
      .pool_idle_timeout(Duration::from_secs(90))
      .build()
      .map_err(|e| {
        let why = format!("no HTTPS client ({e}); install your system's CA certificates (ca-certificates)");
        eprintln!("ymux: the cache proxy can't forward requests: {why}");
        why
      });
    Arc::new(CacheBook { cfg: Mutex::new(cfg), panes: Mutex::new(HashMap::new()), client, on_warning: Mutex::new(None), on_usage: Mutex::new(None) })
  }

  pub fn set_warning_sink(&self, sink: WarningSink) {
    *self.on_warning.lock().unwrap() = Some(sink);
  }

  pub fn set_usage_sink(&self, sink: UsageSink) {
    *self.on_usage.lock().unwrap() = Some(sink);
  }

  pub fn config(&self) -> ProxyConfig {
    self.cfg.lock().unwrap().clone()
  }

  fn with_pane<R>(&self, pane: &str, f: impl FnOnce(&mut PaneCache) -> R) -> R {
    let cfg = self.config();
    let mut panes = self.panes.lock().unwrap();
    let pc = panes.entry(pane.to_string()).or_insert_with(|| PaneCache {
      ledger: Ledger::default(),
      mode: cfg.mode,
      keepalive: cfg.keepalive,
      prev: HashMap::new(),
      last: None,
      generation: 0,
      last_activity: Instant::now(),
    });
    f(pc)
  }

  /// Changes mode / keep-alive for one pane, or the defaults (and every
  /// pane) when `pane` is None.
  pub fn configure(&self, pane: Option<&str>, mode: Option<Mode>, keepalive: Option<bool>) {
    match pane {
      Some(p) => self.with_pane(p, |pc| {
        if let Some(m) = mode {
          pc.mode = m;
        }
        if let Some(k) = keepalive {
          pc.keepalive = k;
          if !k {
            pc.generation += 1;
          }
        }
      }),
      None => {
        {
          let mut c = self.cfg.lock().unwrap();
          if let Some(m) = mode {
            c.mode = m;
          }
          if let Some(k) = keepalive {
            c.keepalive = k;
          }
        }
        for pc in self.panes.lock().unwrap().values_mut() {
          if let Some(m) = mode {
            pc.mode = m;
          }
          if let Some(k) = keepalive {
            pc.keepalive = k;
            if !k {
              pc.generation += 1;
            }
          }
        }
      }
    }
  }

  pub fn view(&self, pane: &str) -> Option<PaneCacheView> {
    let panes = self.panes.lock().unwrap();
    panes.get(pane).map(|pc| PaneCacheView { pane: pane.to_string(), mode: pc.mode, keepalive: pc.keepalive, ledger: pc.ledger.snapshot() })
  }

  pub fn views(&self) -> Vec<PaneCacheView> {
    let panes = self.panes.lock().unwrap();
    let mut v: Vec<_> = panes.iter().map(|(p, pc)| PaneCacheView { pane: p.clone(), mode: pc.mode, keepalive: pc.keepalive, ledger: pc.ledger.snapshot() }).collect();
    v.sort_by(|a, b| a.pane.cmp(&b.pane));
    v
  }

  /// Stops keep-alive pings for a pane that closed.
  pub fn forget_activity(&self, pane: &str) {
    if let Some(pc) = self.panes.lock().unwrap().get_mut(pane) {
      pc.generation += 1;
      pc.last = None;
    }
  }

  fn record(self: &Arc<Self>, pane: &str, model: &str, lineage: u64, u: &Usage, started: Instant, ttl: Duration, keepalive: bool) {
    let warning = self.with_pane(pane, |pc| pc.ledger.record(model, lineage, u, started, ttl, keepalive));
    if let Some(sink) = self.on_usage.lock().unwrap().clone() {
      sink(pane, model, u, keepalive);
    }
    if let Some(w) = warning {
      if let Some(sink) = self.on_warning.lock().unwrap().clone() {
        sink(pane, &w);
      }
    }
  }
}

/// Splits `/p/<pane>/v1/messages` into ("<pane>", "/v1/messages").
pub fn split_pane_path(path: &str) -> (String, String) {
  if let Some(rest) = path.strip_prefix("/p/") {
    let (pane, tail) = rest.split_once('/').unwrap_or((rest, ""));
    return (pane.to_string(), format!("/{tail}"));
  }
  ("-".to_string(), path.to_string())
}

const HOP_BY_HOP: &[&str] = &["host", "connection", "content-length", "transfer-encoding", "accept-encoding", "keep-alive", "proxy-connection", "proxy-authorization", "te", "trailer", "upgrade"];

fn forward_headers(h: &HeaderMap) -> HeaderMap {
  let mut out = HeaderMap::new();
  for (k, v) in h {
    if !HOP_BY_HOP.contains(&k.as_str()) {
      out.append(k.clone(), v.clone());
    }
  }
  out
}

fn full(b: impl Into<Bytes>) -> Body {
  Full::new(b.into()).map_err(|never: Infallible| match never {}).boxed_unsync()
}

fn error_response(status: StatusCode, msg: &str) -> Response<Body> {
  let body = json!({"type": "error", "error": {"type": "api_error", "message": format!("ymux proxy: {msg}")}});
  let mut r = Response::new(full(body.to_string()));
  *r.status_mut() = status;
  r.headers_mut().insert("content-type", HeaderValue::from_static("application/json"));
  r
}

pub async fn handle(book: Arc<CacheBook>, req: Request<Incoming>) -> Result<Response<Body>, Infallible> {
  let started = Instant::now();
  let (parts, body) = req.into_parts();
  let (pane, rest) = split_pane_path(parts.uri.path());
  let query = parts.uri.query().map(|q| format!("?{q}")).unwrap_or_default();
  let cfg = book.config();
  let url = format!("{}{}{}", cfg.upstream.trim_end_matches('/'), rest, query);
  let bytes = match body.collect().await {
    Ok(b) => b.to_bytes(),
    Err(e) => return Ok(error_response(StatusCode::BAD_REQUEST, &format!("reading request: {e}"))),
  };
  let is_messages = parts.method == hyper::Method::POST && rest.trim_end_matches('/').ends_with("/v1/messages");
  let mut out_bytes = bytes.clone();
  let mut tracked: Option<(String, u64, Duration, Value)> = None;
  if is_messages {
    if let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) {
      let lineage = optimize::lineage(&v);
      let model = v["model"].as_str().unwrap_or("unknown").to_string();
      let n = v["messages"].as_array().map_or(0, Vec::len);
      let (mode, prev) = book.with_pane(&pane, |pc| {
        pc.last_activity = Instant::now();
        pc.generation += 1; // a real request supersedes pending keep-alives
        (pc.mode, pc.prev.get(&lineage).copied())
      });
      let previous_tail = prev.filter(|(pn, ph)| *pn > 0 && *pn <= n && optimize::messages_prefix_hash(&v, *pn) == *ph).map(|(pn, _)| pn - 1);
      let prefix_hash = optimize::messages_prefix_hash(&v, n);
      book.with_pane(&pane, |pc| {
        pc.prev.insert(lineage, (n, prefix_hash));
      });
      if mode == Mode::Optimize && optimize::place_breakpoints(&mut v, previous_tail, cfg.prefix_one_hour) {
        out_bytes = Bytes::from(serde_json::to_vec(&v).unwrap_or_else(|_| bytes.to_vec()));
      }
      let ttl = Duration::from_secs(optimize::body_ttl_secs(&v));
      tracked = Some((model, lineage, ttl, v));
    }
  }
  let headers = forward_headers(&parts.headers);
  let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);
  let client = match &book.client {
    Ok(c) => c,
    Err(why) => return Ok(error_response(StatusCode::BAD_GATEWAY, &format!("upstream {url}: {why}"))),
  };
  let mut rb = client.request(method, &url).body(out_bytes);
  for (k, v) in &headers {
    rb = rb.header(k.as_str(), v.as_bytes());
  }
  let resp = match rb.send().await {
    Ok(r) => r,
    Err(e) => return Ok(error_response(StatusCode::BAD_GATEWAY, &format!("upstream {url}: {e}"))),
  };
  let status = resp.status();
  let mut builder = Response::builder().status(status.as_u16());
  let is_sse = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|ct| ct.starts_with("text/event-stream"));
  for (k, v) in resp.headers() {
    let name = k.as_str();
    if matches!(name, "connection" | "transfer-encoding" | "content-length" | "keep-alive") {
      continue;
    }
    if let (Ok(hn), Ok(hv)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_bytes(v.as_bytes())) {
      builder = builder.header(hn, hv);
    }
  }
  let ok = status.is_success();
  match tracked {
    Some((model, lineage, ttl, sent)) if ok && is_sse => {
      let tap = UsageTap {
        inner: Box::pin(resp.bytes_stream()),
        sse: SseUsage::default(),
        done: false,
        on_done: Some(Box::new({
          let book = book.clone();
          let pane = pane.clone();
          let url = url.clone();
          move |usage: Option<(String, Usage)>| {
            if let Some((m, u)) = usage {
              let model = if m.is_empty() { model } else { m };
              book.record(&pane, &model, lineage, &u, started, ttl, false);
              remember_and_schedule(&book, &pane, url, headers, sent, lineage, model, ttl);
            }
          }
        })),
      };
      let body = BodyExt::boxed_unsync(StreamBody::new(tap.map(|r| r.map(Frame::data).map_err(|e| Box::new(e) as BoxError))));
      Ok(builder.body(body).unwrap_or_else(|_| error_response(StatusCode::BAD_GATEWAY, "bad upstream headers")))
    }
    Some((model, lineage, ttl, sent)) if ok => {
      let data = resp.bytes().await.unwrap_or_default();
      if let Ok(v) = serde_json::from_slice::<Value>(&data) {
        let u = Usage::from_value(&v["usage"]);
        let m = v["model"].as_str().map(str::to_string).unwrap_or(model);
        book.record(&pane, &m, lineage, &u, started, ttl, false);
        remember_and_schedule(&book, &pane, url, headers, sent, lineage, m, ttl);
      }
      Ok(builder.body(full(data)).unwrap_or_else(|_| error_response(StatusCode::BAD_GATEWAY, "bad upstream headers")))
    }
    _ => {
      // Pass through untouched (and unbuffered).
      let body = BodyExt::boxed_unsync(StreamBody::new(resp.bytes_stream().map(|r| r.map(Frame::data).map_err(|e| Box::new(e) as BoxError))));
      Ok(builder.body(body).unwrap_or_else(|_| error_response(StatusCode::BAD_GATEWAY, "bad upstream headers")))
    }
  }
}

#[allow(clippy::too_many_arguments)]
fn remember_and_schedule(book: &Arc<CacheBook>, pane: &str, url: String, headers: HeaderMap, body: Value, lineage: u64, model: String, ttl: Duration) {
  let (enabled, generation) = book.with_pane(pane, |pc| {
    pc.last = Some(LastRequest { url, headers, body, lineage, model, ttl });
    (pc.keepalive, pc.generation)
  });
  if enabled {
    let book = book.clone();
    let pane = pane.to_string();
    tokio::spawn(async move { keepalive_loop(book, pane, generation).await });
  }
}

/// Turns a body into a `max_tokens: 0` keep-alive: same prefix, no
/// streaming, no output billed.
pub fn as_keepalive(body: &Value) -> Value {
  let mut b = body.clone();
  b["max_tokens"] = json!(0);
  if let Some(o) = b.as_object_mut() {
    o.remove("stream");
  }
  b
}

async fn keepalive_loop(book: Arc<CacheBook>, pane: String, generation: u64) {
  let max_idle = book.config().keepalive_max_idle;
  loop {
    let Some(ttl) = book.with_pane(&pane, |pc| (pc.generation == generation && pc.keepalive).then(|| pc.last.as_ref().map(|l| l.ttl)).flatten()) else { return };
    tokio::time::sleep(ttl.mul_f32(0.8)).await;
    let job = book.with_pane(&pane, |pc| {
      if pc.generation != generation || !pc.keepalive || pc.last_activity.elapsed() > max_idle {
        return None;
      }
      pc.last.as_ref().map(|l| (l.url.clone(), l.headers.clone(), as_keepalive(&l.body), l.lineage, l.model.clone(), l.ttl))
    });
    let Some((url, headers, body, lineage, model, ttl)) = job else { return };
    let started = Instant::now();
    let Ok(client) = &book.client else { return };
    let mut rb = client.post(&url).body(serde_json::to_vec(&body).unwrap_or_default());
    for (k, v) in &headers {
      if k.as_str() != "accept" {
        rb = rb.header(k.as_str(), v.as_bytes());
      }
    }
    match rb.send().await {
      Ok(r) if r.status().is_success() => {
        if let Some(v) = r.bytes().await.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
          book.record(&pane, &model, lineage, &Usage::from_value(&v["usage"]), started, ttl, true);
        }
      }
      Ok(r) => {
        let status = r.status();
        book.with_pane(&pane, |pc| pc.keepalive = false);
        if let Some(sink) = book.on_warning.lock().unwrap().clone() {
          sink(&pane, &format!("keep-alive got HTTP {status}; disabled it for this pane"));
        }
        return;
      }
      Err(_) => return,
    }
  }
}

/// Incremental SSE reader that picks `usage` out of `message_start` and
/// `message_delta` events.
#[derive(Default)]
pub struct SseUsage {
  buf: Vec<u8>,
  pub usage: Option<Usage>,
  pub model: String,
}

impl SseUsage {
  pub fn feed(&mut self, chunk: &[u8]) {
    self.buf.extend_from_slice(chunk);
    while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
      let line: Vec<u8> = self.buf.drain(..=pos).collect();
      let line = String::from_utf8_lossy(&line);
      let line = line.trim_end_matches(['\r', '\n']);
      let Some(data) = line.strip_prefix("data:") else { continue };
      let Ok(v) = serde_json::from_str::<Value>(data.trim_start()) else { continue };
      match v["type"].as_str() {
        Some("message_start") => {
          if let Some(m) = v["message"]["model"].as_str() {
            self.model = m.to_string();
          }
          self.usage = Some(Usage::from_value(&v["message"]["usage"]));
        }
        Some("message_delta") if v.get("usage").is_some() => {
          let mut u = Usage::from_value(&v["usage"]);
          // A delta that repeats only the total `cache_creation_input_tokens`
          // (no 5m/1h breakdown) must not override the split message_start
          // gave: `from_value` would book that total as 5m writes on top of
          // the 1h writes already counted, doubling cache writes.
          let cur = self.usage.unwrap_or_default();
          if v["usage"].get("cache_creation").is_none() && cur.cache_write_5m + cur.cache_write_1h > 0 {
            u.cache_write_5m = 0;
            u.cache_write_1h = 0;
          }
          self.usage.get_or_insert_with(Usage::default).merge(&u);
        }
        _ => {}
      }
    }
  }
}

type Finisher = Box<dyn FnOnce(Option<(String, Usage)>) + Send>;

struct UsageTap {
  inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
  sse: SseUsage,
  done: bool,
  on_done: Option<Finisher>,
}

impl UsageTap {
  fn finish(&mut self) {
    if let Some(f) = self.on_done.take() {
      let model = std::mem::take(&mut self.sse.model);
      f(self.sse.usage.map(|u| (model, u)));
    }
  }
}

impl Stream for UsageTap {
  type Item = reqwest::Result<Bytes>;
  fn poll_next(mut self: Pin<&mut Self>, cx: &mut TaskCx<'_>) -> Poll<Option<Self::Item>> {
    if self.done {
      return Poll::Ready(None);
    }
    match self.inner.as_mut().poll_next(cx) {
      Poll::Ready(Some(Ok(b))) => {
        self.sse.feed(&b);
        Poll::Ready(Some(Ok(b)))
      }
      Poll::Ready(None) => {
        self.done = true;
        self.finish();
        Poll::Ready(None)
      }
      other => other,
    }
  }
}

impl Drop for UsageTap {
  fn drop(&mut self) {
    // A client that hangs up mid-stream still used the tokens it was
    // billed for up to that point.
    self.finish();
  }
}

/// Serves the proxy on an already-bound listener.
pub async fn serve(listener: tokio::net::TcpListener, book: Arc<CacheBook>) {
  loop {
    let Ok((stream, _)) = listener.accept().await else { continue };
    let book = book.clone();
    tokio::spawn(async move {
      let io = hyper_util::rt::TokioIo::new(stream);
      let svc = hyper::service::service_fn(move |req| handle(book.clone(), req));
      let _ = hyper::server::conn::http1::Builder::new().serve_connection(io, svc).await;
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pane_paths() {
    assert_eq!(split_pane_path("/p/p3/v1/messages"), ("p3".into(), "/v1/messages".into()));
    assert_eq!(split_pane_path("/v1/messages"), ("-".into(), "/v1/messages".into()));
  }

  #[test]
  fn sse_usage_across_chunk_boundaries() {
    let mut s = SseUsage::default();
    let stream = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-sonnet-5-5\",\"usage\":{\"input_tokens\":3,\"cache_read_input_tokens\":9000,\"cache_creation_input_tokens\":120,\"output_tokens\":1}}}\r\n\r\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\"}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":77}}\n\n";
    for chunk in stream.as_bytes().chunks(7) {
      s.feed(chunk);
    }
    let u = s.usage.unwrap();
    assert_eq!((u.input, u.cache_read, u.cache_write_5m, u.output), (3, 9000, 120, 77));
    assert_eq!(s.model, "claude-sonnet-5-5");
  }

  #[test]
  fn delta_total_does_not_double_cache_writes() {
    // message_start splits the writes by TTL; message_delta repeats only the
    // total. Writes must stay 362_400 (all 1h), not 362_400 x 2.
    let mut s = SseUsage::default();
    let start = "data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-opus-5-5\",\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":160000,\"cache_creation_input_tokens\":362400,\"cache_creation\":{\"ephemeral_5m_input_tokens\":0,\"ephemeral_1h_input_tokens\":362400},\"output_tokens\":1}}}\n\n";
    let delta = "data: {\"type\":\"message_delta\",\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":160000,\"cache_creation_input_tokens\":362400,\"output_tokens\":575}}\n\n";
    s.feed(start.as_bytes());
    s.feed(delta.as_bytes());
    let u = s.usage.unwrap();
    assert_eq!((u.cache_write_5m, u.cache_write_1h, u.output, u.cache_read), (0, 362_400, 575, 160_000));
    // A delta that does carry a breakdown still wins.
    let mut s = SseUsage::default();
    s.feed(start.as_bytes());
    s.feed(b"data: {\"type\":\"message_delta\",\"usage\":{\"cache_creation_input_tokens\":400000,\"cache_creation\":{\"ephemeral_5m_input_tokens\":0,\"ephemeral_1h_input_tokens\":400000},\"output_tokens\":9}}\n\n");
    assert_eq!(s.usage.unwrap().cache_write_1h, 400_000);
  }

  #[test]
  fn keepalive_body() {
    let k = as_keepalive(&json!({"max_tokens": 32000, "stream": true, "messages": [1]}));
    assert_eq!(k, json!({"max_tokens": 0, "messages": [1]}));
  }
}
