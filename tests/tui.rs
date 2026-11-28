//! Runs the real TUI on a pseudo-terminal, drives it with keys and the CLI,
//! and checks what it draws (through a vt100 emulator, like a person's
//! terminal would).

#![cfg(unix)]

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

struct Screen {
  parser: Arc<Mutex<vt100::Parser>>,
  writer: Box<dyn Write + Send>,
}

impl Screen {
  fn text(&self) -> String {
    self.parser.lock().unwrap().screen().contents()
  }
  fn wait_for(&self, needle: &str, secs: u64) -> String {
    let t = Instant::now();
    loop {
      let s = self.text();
      if s.contains(needle) {
        return s;
      }
      if t.elapsed() > Duration::from_secs(secs) {
        panic!("screen never showed {needle:?}:\n{s}");
      }
      std::thread::sleep(Duration::from_millis(50));
    }
  }
  fn keys(&mut self, b: &[u8]) {
    self.writer.write_all(b).unwrap();
    self.writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(150));
  }
}

#[test]
fn tui_draws_sidebar_splits_rings_and_quits() {
  let dir = std::env::temp_dir().join(format!("ymux-tui-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  let socket = dir.join("s.sock").to_string_lossy().into_owned();
  let pty = native_pty_system();
  let pair = pty.openpty(PtySize { rows: 40, cols: 140, pixel_width: 0, pixel_height: 0 }).unwrap();
  let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_ymux"));
  cmd.args(["--socket", &socket, "--no-proxy", "--session", "tuitest", "tui"]);
  cmd.env("YMUX_SHELL", "/bin/sh");
  cmd.env("YMUX_DATA_DIR", dir.to_string_lossy().as_ref());
  cmd.env("TERM", "xterm-256color");
  cmd.env_remove("YMUX_PANE_ID");
  cmd.env_remove("YMUX_SOCKET");
  let mut child = pair.slave.spawn_command(cmd).unwrap();
  drop(pair.slave);
  let parser = Arc::new(Mutex::new(vt100::Parser::new(NonZeroU16::new(40).unwrap(), NonZeroU16::new(140).unwrap(), 0)));
  let mut reader = pair.master.try_clone_reader().unwrap();
  let p = parser.clone();
  std::thread::spawn(move || {
    let mut buf = [0u8; 65536];
    while let Ok(n) = reader.read(&mut buf) {
      if n == 0 {
        break;
      }
      p.lock().unwrap().process(&buf[..n]);
    }
  });
  let mut s = Screen { parser, writer: pair.master.take_writer().unwrap() };
  let cli = |args: &[&str]| {
    let out = Command::new(env!("CARGO_BIN_EXE_ymux")).args(["--socket", &socket]).args(args).env_remove("YMUX_PANE_ID").output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
  };

  s.wait_for("tuitest", 10);
  s.wait_for("p1", 5);
  // Typing goes to the focused pane.
  s.keys(b"echo typed-into-p1\r");
  s.wait_for("typed-into-p1", 5);
  // Ctrl-b | splits right.
  s.keys(b"\x02|");
  s.wait_for("p2", 5);
  // A pane opened over the socket shows up, and a notification rings it.
  let p3 = cli(&["new", "--name", "worker", "--", "/bin/sh", "-c", "sleep 1; printf '\\033]9;need a decision\\007'; sleep 60"]);
  assert_eq!(p3.trim(), "p3");
  let screen = s.wait_for("need a decision", 10);
  assert!(screen.contains("worker"), "{screen}");
  // Status pills and help render.
  cli(&["status", "phase", "review", "--pane", "p3", "--color", "magenta"]);
  s.wait_for("review", 5);
  s.keys(b"\x02?");
  s.wait_for("ymux help", 5);
  s.keys(b"x");
  // Ctrl-b u jumps to the pane that wants attention: worker becomes focused.
  s.keys(b"\x02u");
  let t = Instant::now();
  loop {
    let list = cli(&["--json", "list"]);
    let v: serde_json::Value = serde_json::from_str(&list).unwrap();
    let p3 = v.as_array().unwrap().iter().find(|p| p["id"] == "p3").unwrap().clone();
    if p3["focused"] == true && p3["attention"] == false {
      break;
    }
    assert!(t.elapsed() < Duration::from_secs(5), "jump to attention failed: {p3}");
    std::thread::sleep(Duration::from_millis(100));
  }
  // A second workspace.
  s.keys(b"\x02c");
  s.wait_for("2 ws2", 5);
  let snapshot = s.text();
  std::fs::write(dir.join("..").join("ymux-tui-snapshot.txt"), &snapshot).ok();
  // Ctrl-b q, y quits and closes everything.
  s.keys(b"\x02q");
  s.wait_for("Quit ymux", 5);
  s.keys(b"y");
  let t = Instant::now();
  loop {
    if child.try_wait().unwrap().is_some() {
      break;
    }
    assert!(t.elapsed() < Duration::from_secs(5), "TUI did not exit");
    std::thread::sleep(Duration::from_millis(50));
  }
  let _ = std::fs::remove_dir_all(&dir);
}
