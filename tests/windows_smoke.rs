//! Windows: a headless server on a named pipe, a ConPTY pane running cmd,
//! and the CLI round trip. Runs in CI on windows-latest.

#![cfg(windows)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn ymux(pipe: &str, args: &[&str]) -> (i32, String) {
  let out = Command::new(env!("CARGO_BIN_EXE_ymux")).args(["--socket", pipe]).args(args).env_remove("YMUX_PANE_ID").env_remove("YMUX_SOCKET").output().unwrap();
  (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn conpty_pane_round_trip() {
  let pipe = format!("ymux-smoke-{}", std::process::id());
  let mut server = Command::new(env!("CARGO_BIN_EXE_ymux")).args(["--socket", &pipe, "--no-proxy", "server"]).stderr(Stdio::null()).spawn().unwrap();
  let t = Instant::now();
  while ymux(&pipe, &["info"]).0 != 0 {
    assert!(t.elapsed() < Duration::from_secs(15), "server did not start");
    std::thread::sleep(Duration::from_millis(200));
  }
  let (code, pane) = ymux(&pipe, &["new", "--", "cmd.exe", "/k", "echo ready-%YMUX_PANE_ID%"]);
  assert_eq!(code, 0);
  let pane = pane.trim().to_string();
  let (code, _) = ymux(&pipe, &["wait", &pane, "--until", "text", "--pattern", &format!("ready-{pane}"), "--timeout", "20"]);
  assert_eq!(code, 0, "pane never printed its id");
  ymux(&pipe, &["send", &pane, "echo sum-%NUMBER_OF_PROCESSORS%-ok", "--enter"]);
  let (code, _) = ymux(&pipe, &["wait", &pane, "--until", "text", "--pattern=sum-", "--timeout", "20"]);
  assert_eq!(code, 0);
  let (_, text) = ymux(&pipe, &["read", &pane, "-n", "20"]);
  // The expanded output, not just the echoed command line.
  assert!(text.lines().any(|l| l.trim().starts_with("sum-") && l.trim().ends_with("-ok") && !l.contains('%')), "{text}");
  let (code, _) = ymux(&pipe, &["msg", "--to", &pane, "--mode", "inbox", "hello"]);
  assert_eq!(code, 0);
  let (_, inbox) = ymux(&pipe, &["--json", "inbox", "--pane", &pane]);
  assert!(inbox.contains("hello"));
  let _ = server.kill();
}
