//! End-to-end: a real headless server, real panes on a pty, the real CLI,
//! and the cache proxy in front of a mock Anthropic API.

#![cfg(unix)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Server {
  child: Child,
  socket: String,
  dir: PathBuf,
}

impl Drop for Server {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
    let _ = std::fs::remove_dir_all(&self.dir);
  }
}

fn exe() -> &'static str {
  env!("CARGO_BIN_EXE_ymux")
}

fn start(name: &str, extra: &[&str]) -> Server {
  let dir = std::env::temp_dir().join(format!("ymux-e2e-{name}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  let socket = dir.join("s.sock").to_string_lossy().into_owned();
  let mut args = vec!["--socket", socket.as_str(), "server"];
  args.splice(0..0, extra.iter().copied());
  let child = Command::new(exe()).args(&args).env("YMUX_DATA_DIR", &dir).env("YMUX_SHELL", "/bin/sh").env_remove("YMUX_PANE_ID").env_remove("YMUX_SOCKET").stderr(Stdio::null()).spawn().unwrap();
  let s = Server { child, socket, dir };
  let t = Instant::now();
  while t.elapsed() < Duration::from_secs(10) {
    if ymux(&s, &["info"]).0 == 0 {
      return s;
    }
    std::thread::sleep(Duration::from_millis(100));
  }
  panic!("server did not start");
}

fn ymux_env(s: &Server, args: &[&str], env: &[(&str, &str)], stdin: Option<&str>) -> (i32, String, String) {
  let mut c = Command::new(exe());
  c.args(["--socket", &s.socket]).args(args).env_remove("YMUX_PANE_ID").env_remove("YMUX_PARENT_PANE").env_remove("YMUX_SOCKET");
  for (k, v) in env {
    c.env(k, v);
  }
  c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child = c.spawn().unwrap();
  if let Some(input) = stdin {
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
  }
  let out = child.wait_with_output().unwrap();
  (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn ymux(s: &Server, args: &[&str]) -> (i32, String, String) {
  ymux_env(s, args, &[], None)
}

fn ok(s: &Server, args: &[&str]) -> String {
  let (code, out, err) = ymux(s, args);
  assert_eq!(code, 0, "ymux {args:?} failed: {err}");
  out
}

fn json_of(s: &Server, args: &[&str]) -> Value {
  let mut a = vec!["--json"];
  a.extend_from_slice(args);
  serde_json::from_str(&ok(s, &a)).unwrap()
}

fn pane_state(s: &Server, id: &str) -> Value {
  json_of(s, &["list"]).as_array().unwrap().iter().find(|p| p["id"] == id).cloned().unwrap_or(Value::Null)
}

#[test]
fn panes_send_read_wait_notify_messages_and_hooks() {
  let s = start("core", &["--no-proxy"]);
  let p1 = ok(&s, &["new", "--name", "box", "--", "/bin/sh"]).trim().to_string();
  assert_eq!(p1, "p1");
  ok(&s, &["send", "box", "echo hello-$((40+2))", "--enter"]);
  let w = json_of(&s, &["wait", "p1", "--until", "text", "--pattern", "hello-42", "--timeout", "10"]);
  assert_eq!(w["timed_out"], false, "{w}");
  assert!(ok(&s, &["read", "p1"]).contains("hello-42"));

  // The pane sees the ymux environment and can call back into ymux.
  ok(&s, &["send", "p1", "echo pane=$YMUX_PANE_ID ws=$YMUX_WORKSPACE_ID", "--enter"]);
  json_of(&s, &["wait", "p1", "--until", "text", "--pattern", "pane=p1 ws=w1", "--timeout", "10"]);
  ok(&s, &["send", "p1", "ymux status phase testing --color yellow && echo status-set", "--enter"]);
  json_of(&s, &["wait", "p1", "--until", "text", "--pattern", "status-set", "--timeout", "10"]);
  assert_eq!(pane_state(&s, "p1")["status"]["phase"]["value"], "testing");

  // OSC 777 from a program becomes a notification and an attention ring.
  let p2 = ok(&s, &["new", "--", "/bin/sh", "-c", "printf '\\033]777;notify;Build;all green\\007'; sleep 30"]).trim().to_string();
  let t = Instant::now();
  while pane_state(&s, &p2)["attention"] != true && t.elapsed() < Duration::from_secs(5) {
    std::thread::sleep(Duration::from_millis(100));
  }
  assert_eq!(pane_state(&s, &p2)["attention"], true);

  // Messages: a shell is not an agent, so messages are queued.
  let d = json_of(&s, &["msg", "--to", "box", "ping from test"]);
  assert_eq!(d["deliveries"][0]["delivery"], "queued");
  assert_eq!(pane_state(&s, "p1")["unread"], 1);
  let inbox = json_of(&s, &["inbox", "--pane", "p1"]);
  assert_eq!(inbox["messages"][0]["text"], "ping from test");
  assert_eq!(pane_state(&s, "p1")["unread"], 0);

  // Claude Code hook: queued messages block the Stop so Claude keeps going.
  ok(&s, &["msg", "--to", "p1", "--mode", "inbox", "please also update the docs"]);
  let (code, out, _) = ymux_env(&s, &["hook", "claude"], &[("YMUX_PANE_ID", "p1")], Some(r#"{"hook_event_name":"Stop","session_id":"x"}"#));
  assert_eq!(code, 0);
  let v: Value = serde_json::from_str(out.trim()).expect("hook prints JSON");
  assert_eq!(v["decision"], "block");
  assert!(v["reason"].as_str().unwrap().contains("please also update the docs"));
  assert_eq!(pane_state(&s, "p1")["state"], "working");
  // With nothing queued, Stop marks the pane done and raises a notification.
  let (_, out, _) = ymux_env(&s, &["hook", "claude"], &[("YMUX_PANE_ID", "p1")], Some(r#"{"hook_event_name":"Stop"}"#));
  assert!(out.trim().is_empty());
  assert_eq!(pane_state(&s, "p1")["state"], "done");
  // Typing into the pane (the person answered) clears "done".
  ok(&s, &["send", "p1", "true", "--enter"]);
  assert_ne!(pane_state(&s, "p1")["state"], "done");
  // PostToolUse delivers as additional context.
  ok(&s, &["msg", "--to", "p1", "--mode", "inbox", "fyi"]);
  let (_, out, _) = ymux_env(&s, &["hook", "claude"], &[("YMUX_PANE_ID", "p1")], Some(r#"{"hook_event_name":"PostToolUse","tool_name":"Bash"}"#));
  let v: Value = serde_json::from_str(out.trim()).unwrap();
  assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PostToolUse");
  // Outside ymux the hook does nothing and exits 0.
  let (code, out, _) = ymux_env(&s, &["hook", "claude"], &[], Some("{}"));
  assert_eq!((code, out.as_str()), (0, ""));

  // Workspaces and closing.
  let ws = json_of(&s, &["new-workspace", "--name", "second", "--", "/bin/sh"]);
  assert_eq!(ws["workspace"], "w2");
  assert_eq!(json_of(&s, &["workspaces"]).as_array().unwrap().len(), 2);
  ok(&s, &["close", &p2]);
  assert!(pane_state(&s, &p2).is_null());

  // A shell that exits 0 closes its pane; a command that fails stays.
  let p = ok(&s, &["new", "--", "/bin/sh", "-c", "exit 3"]).trim().to_string();
  json_of(&s, &["wait", &p, "--until", "exit", "--timeout", "10"]);
  let st = pane_state(&s, &p);
  assert_eq!(st["state"], "exited");
  assert_eq!(st["exit_code"], 3);
  let (code, _, err) = ymux(&s, &["send", "nope", "x"]);
  assert_ne!(code, 0);
  assert!(err.contains("no pane nope"));
}

#[test]
fn scrollback_read_and_parent_links() {
  let s = start("scroll", &["--no-proxy"]);
  let p = ok(&s, &["new", "--", "/bin/sh", "-c", "for i in $(seq 1 300); do echo line-$i; done; sleep 30"]).trim().to_string();
  json_of(&s, &["wait", &p, "--until", "text", "--pattern", "line-300", "--timeout", "10"]);
  let all = ok(&s, &["read", &p, "--scrollback"]);
  assert!(all.contains("line-1\n") && all.contains("line-300"), "{}", &all[..200.min(all.len())]);
  let last = ok(&s, &["read", &p, "-n", "3"]);
  assert_eq!(last.trim().lines().count(), 3);
  // A pane started from another pane has it as parent.
  let child = ymux_env(&s, &["new", "--", "/bin/sh"], &[("YMUX_PANE_ID", &p)], None).1.trim().to_string();
  assert_eq!(pane_state(&s, &child)["parent"], p.as_str());
  let (_, out, _) = ymux_env(&s, &["msg", "--to", "parent", "done here"], &[("YMUX_PANE_ID", &child), ("YMUX_PARENT_PANE", &p)], None);
  assert!(out.contains(&p));
}

// ----- the proxy -----

#[derive(Default)]
struct Mock {
  bodies: Vec<Value>,
  paths: Vec<String>,
}

fn mock_upstream() -> (String, Arc<Mutex<Mock>>) {
  let state = Arc::new(Mutex::new(Mock::default()));
  let st = state.clone();
  let (tx, rx) = std::sync::mpsc::channel();
  std::thread::spawn(move || {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async move {
      let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
      tx.send(l.local_addr().unwrap().port()).unwrap();
      loop {
        let (sock, _) = l.accept().await.unwrap();
        let st = st.clone();
        tokio::spawn(async move {
          let svc = hyper::service::service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
            let st = st.clone();
            async move {
              use http_body_util::BodyExt;
              let path = req.uri().path().to_string();
              let auth = req.headers().get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
              let body = req.into_body().collect().await.unwrap().to_bytes();
              let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
              let n = {
                let mut m = st.lock().unwrap();
                m.bodies.push(v.clone());
                m.paths.push(path);
                m.bodies.len()
              };
              assert_eq!(auth, "test-key", "headers are forwarded");
              // First request writes 5000 tokens; later ones read them.
              let usage = if n == 1 { json!({"input_tokens": 10, "cache_creation_input_tokens": 5000, "cache_read_input_tokens": 0, "output_tokens": 1}) } else { json!({"input_tokens": 10, "cache_creation_input_tokens": 200, "cache_read_input_tokens": 5000, "output_tokens": 1}) };
              let resp = if v["stream"] == true {
                let sse = format!(
                  "event: message_start\ndata: {}\n\nevent: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"text_delta\",\"text\":\"hi\"}}}}\n\nevent: message_delta\ndata: {{\"type\":\"message_delta\",\"usage\":{{\"output_tokens\":42}}}}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n",
                  json!({"type": "message_start", "message": {"model": v["model"], "usage": usage}})
                );
                hyper::Response::builder().header("content-type", "text/event-stream").body(http_body_util::Full::new(bytes::Bytes::from(sse))).unwrap()
              } else {
                let body = json!({"type": "message", "model": v["model"], "content": [{"type": "text", "text": "hi"}], "usage": usage});
                hyper::Response::builder().header("content-type", "application/json").body(http_body_util::Full::new(bytes::Bytes::from(body.to_string()))).unwrap()
              };
              Ok::<_, std::convert::Infallible>(resp)
            }
          });
          let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(sock), svc).await;
        });
      }
    });
  });
  let port = rx.recv().unwrap();
  (format!("http://127.0.0.1:{port}"), state)
}

fn post(url: &str, body: &Value) -> String {
  let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
  rt.block_on(async {
    let r = reqwest::Client::new().post(url).header("x-api-key", "test-key").header("content-type", "application/json").body(body.to_string()).send().await.unwrap();
    assert!(r.status().is_success(), "{}", r.status());
    String::from_utf8_lossy(&r.bytes().await.unwrap()).into_owned()
  })
}

#[test]
fn proxy_measures_streams_and_optimizes_cache_unaware_bodies() {
  let (upstream, mock) = mock_upstream();
  let s = start("proxy", &["--upstream", &upstream]);
  let info = json_of(&s, &["info"]);
  let proxy = info["proxy_url"].as_str().unwrap().to_string();
  // The pane gets ANTHROPIC_BASE_URL pointing at its own proxy path.
  let p = ok(&s, &["new", "--", "/bin/sh"]).trim().to_string();
  ok(&s, &["send", &p, "echo base=$ANTHROPIC_BASE_URL", "--enter"]);
  json_of(&s, &["wait", &p, "--until", "text", "--pattern", &format!("base={proxy}/p/{p}"), "--timeout", "10"]);

  // Observe mode: a streamed request passes through untouched and is counted.
  let body = json!({"model": "claude-sonnet-5-5", "max_tokens": 100, "stream": true, "system": "You are terse.", "messages": [{"role": "user", "content": "hi"}]});
  let text = post(&format!("{proxy}/p/{p}/v1/messages"), &body);
  assert!(text.contains("message_stop") && text.contains("\"hi\""), "stream passed through");
  assert_eq!(mock.lock().unwrap().bodies[0], body, "observe mode forwards the body unchanged");
  assert_eq!(mock.lock().unwrap().paths[0], "/v1/messages");
  let t = Instant::now();
  let mut stats = Value::Null;
  while t.elapsed() < Duration::from_secs(5) {
    stats = json_of(&s, &["cache", "stats", "--pane", &p]);
    if stats["requests"] == 1 {
      break;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  assert_eq!(stats["requests"], 1, "{stats}");
  assert_eq!(stats["cache_write"], 5000);
  assert_eq!(stats["output"], 42);

  // Second turn (JSON, not streamed) reads the cache: hit rate goes up.
  let mut body2 = body.clone();
  body2["stream"] = json!(false);
  body2["messages"] = json!([{"role": "user", "content": "hi"}, {"role": "assistant", "content": "hi"}, {"role": "user", "content": "more"}]);
  post(&format!("{proxy}/p/{p}/v1/messages"), &body2);
  let stats = json_of(&s, &["cache", "stats", "--pane", &p]);
  assert_eq!(stats["requests"], 2);
  assert!(stats["hit_rate"].as_f64().unwrap() > 0.45, "{stats}");
  assert!(stats["saved_pct"].as_f64().unwrap() > 0.0);

  // Optimize mode adds the harness breakpoints to a cache-unaware body...
  ok(&s, &["cache", "mode", "optimize", "--pane", &p]);
  let mut body3 = body2.clone();
  body3["messages"].as_array_mut().unwrap().extend([json!({"role": "assistant", "content": "ok"}), json!({"role": "user", "content": "again"})]);
  post(&format!("{proxy}/p/{p}/v1/messages"), &body3);
  let sent = mock.lock().unwrap().bodies[2].clone();
  assert_eq!(sent["system"][0]["cache_control"]["ttl"], "1h");
  assert!(sent["messages"][2]["content"][0]["cache_control"].is_object(), "previous tail is a read point: {sent}");
  assert!(sent["messages"][4]["content"][0]["cache_control"].is_object(), "newest block is the write point");
  // ...and leaves a cache-aware body byte for byte alone.
  let aware = json!({"model": "claude-sonnet-5-5", "max_tokens": 10, "system": [{"type": "text", "text": "S", "cache_control": {"type": "ephemeral"}}], "messages": [{"role": "user", "content": "x"}]});
  post(&format!("{proxy}/p/{p}/v1/messages"), &aware);
  assert_eq!(mock.lock().unwrap().bodies[3], aware);

  // Non-messages endpoints pass through.
  post(&format!("{proxy}/p/{p}/v1/messages/count_tokens"), &json!({"model": "m", "messages": []}));
  assert_eq!(mock.lock().unwrap().paths[4], "/v1/messages/count_tokens");
  let all = json_of(&s, &["cache"]);
  assert_eq!(all["panes"].as_array().unwrap().len(), 1);

  // Every response is also kept on disk, by day, agent and model.
  let h: Value = serde_json::from_str(&ok(&s, &["rpc", "usage.history", r#"{"days":7}"#])).unwrap();
  assert_eq!(h["days"].as_array().unwrap().len(), 7);
  assert_eq!(h["total"]["requests"], 4, "{h}");
  assert_eq!(h["days"][6]["requests"], 4, "today is last");
  assert_eq!(h["agents"][0]["name"], "shell");
  assert_eq!(h["models"][0]["name"], "claude-sonnet-5-5");
  assert!(h["total"]["saved_usd"].as_f64().unwrap() > 0.0, "{h}");
  let files: Vec<_> = std::fs::read_dir(s.dir.join("usage")).unwrap().flatten().collect();
  assert_eq!(files.len(), 1);
}

#[test]
fn no_window_runs_the_server_with_the_first_pane() {
  let dir = std::env::temp_dir().join(format!("ymux-e2e-nowin-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  let socket = dir.join("s.sock").to_string_lossy().into_owned();
  let child = Command::new(exe()).args(["--socket", &socket, "--no-proxy", "--no-window", "--", "/bin/sh"]).env("YMUX_DATA_DIR", &dir).env_remove("YMUX_PANE_ID").env_remove("YMUX_SOCKET").stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
  let mut s = Server { child, socket, dir };
  // Like `ymux server`: one JSON line on stderr, then the socket answers.
  let mut line = String::new();
  std::io::BufRead::read_line(&mut std::io::BufReader::new(s.child.stderr.take().unwrap()), &mut line).unwrap();
  let v: Value = serde_json::from_str(&line).unwrap();
  assert_eq!(v["ymux"], "server", "{line}");
  assert_eq!(v["socket"], s.socket.as_str());
  let ws = json_of(&s, &["workspaces"]);
  assert_eq!(ws.as_array().unwrap().len(), 1, "{ws}");
  ok(&s, &["send", "p1", "echo no-window-$((6*7))", "--enter"]);
  json_of(&s, &["wait", "p1", "--until", "text", "--pattern", "no-window-42", "--timeout", "10"]);
}

#[test]
fn a_server_without_a_window_says_so_when_asked_to_raise_it() {
  let s = start("raise", &["--no-proxy"]);
  // A second `ymux` asks the running one to bring its window forward; a headless server has
  // none, so the caller reports the busy socket instead of quietly doing nothing.
  let v: Value = serde_json::from_str(&ok(&s, &["rpc", "app.raise", "{}"])).unwrap();
  assert_eq!(v, json!(false));
  let (code, _, err) = ymux(&s, &["--no-window"]);
  assert_ne!(code, 0);
  assert!(err.contains("already running"), "{err}");
}

#[test]
fn without_a_display_the_window_says_what_to_run_instead() {
  let dir = std::env::temp_dir().join(format!("ymux-e2e-nodisplay-{}", std::process::id()));
  let _ = std::fs::create_dir_all(&dir);
  let socket = dir.join("s.sock").to_string_lossy().into_owned();
  // Not a terminal and no DISPLAY / WAYLAND_DISPLAY (SSH, a service): a clear error, no window.
  let out = Command::new(exe())
    .args(["--socket", &socket, "--no-proxy"])
    .env("YMUX_DATA_DIR", &dir)
    .env_remove("DISPLAY")
    .env_remove("WAYLAND_DISPLAY")
    .env_remove("YMUX_PANE_ID")
    .env_remove("YMUX_SOCKET")
    .stdin(Stdio::null())
    .output()
    .unwrap();
  let err = String::from_utf8_lossy(&out.stderr);
  assert_ne!(out.status.code(), Some(0));
  assert!(err.contains("no graphical display") && err.contains("ymux tui"), "{err}");
  let _ = std::fs::remove_dir_all(dir);
}
