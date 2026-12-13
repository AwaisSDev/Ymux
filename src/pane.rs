//! One pane: a child process on a pseudo-terminal (ConPTY on Windows) and
//! the emulated screen it draws on.
//!
//! A reader thread feeds the child's output into a `vt100` parser. The
//! parser's callbacks pick up what an agent multiplexer cares about:
//! notifications (OSC 9 / 777 / 99), bells, titles (OSC 0/2), the working
//! directory (OSC 7), progress (OSC 9;4) and terminal queries that need an
//! answer (cursor position, device attributes, colours), which programs such
//! as PowerShell's PSReadLine and Ink-based CLIs wait on.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context, Result};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;

pub const SCROLLBACK: usize = 5000;
/// Raw output kept per pane so a GUI that attaches later can replay it.
pub const RAW_LOG: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct RawLog {
  buf: std::collections::VecDeque<u8>,
  total: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Agent {
  Claude,
  Codex,
  Gemini,
  Opencode,
  Aider,
  Codeply,
  OtherAgent,
  Shell,
  Program,
}

impl Agent {
  pub fn detect(argv: &[String]) -> Agent {
    let Some(first) = argv.first() else { return Agent::Shell };
    // Split on both separators: a Windows path is checked on any platform.
    let file = first.rsplit(['/', '\\']).next().unwrap_or(first).to_ascii_lowercase();
    let base = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".cmd")).or_else(|| file.strip_suffix(".bat")).or_else(|| file.strip_suffix(".ps1")).unwrap_or(&file).to_string();
    match base.as_str() {
      "claude" => Agent::Claude,
      "codex" => Agent::Codex,
      "gemini" => Agent::Gemini,
      "opencode" => Agent::Opencode,
      "aider" => Agent::Aider,
      "codeply-harness" | "codeply" => Agent::Codeply,
      "cursor-agent" | "amp" | "goose" | "qwen" | "crush" | "kimi" | "droid" => Agent::OtherAgent,
      "bash" | "zsh" | "fish" | "sh" | "dash" | "pwsh" | "powershell" | "cmd" | "nu" | "elvish" | "xonsh" => Agent::Shell,
      _ => Agent::Program,
    }
  }
  pub fn is_agent(self) -> bool {
    !matches!(self, Agent::Shell | Agent::Program)
  }
  pub fn label(self) -> &'static str {
    match self {
      Agent::Claude => "claude",
      Agent::Codex => "codex",
      Agent::Gemini => "gemini",
      Agent::Opencode => "opencode",
      Agent::Aider => "aider",
      Agent::Codeply => "codeply",
      Agent::OtherAgent => "agent",
      Agent::Shell => "shell",
      Agent::Program => "program",
    }
  }
}

/// What the agent told us through hooks or escape sequences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reported {
  None,
  Working,
  NeedsInput,
  Done,
}

#[derive(Clone, Debug, Serialize)]
pub struct Pill {
  pub value: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub color: Option<String>,
}

#[derive(Debug)]
pub struct PaneMeta {
  pub name: Option<String>,
  pub argv: Vec<String>,
  pub agent: Agent,
  pub cwd: PathBuf,
  pub title: String,
  pub reported: Reported,
  pub attention: bool,
  pub status: BTreeMap<String, Pill>,
  pub parent: Option<String>,
  pub exit_code: Option<u32>,
  pub exited: bool,
  pub last_output: Instant,
  pub last_input: Instant,
  /// Last keystroke from a person at the TUI (the draft guard uses it).
  pub last_human: Option<Instant>,
  pub started: Instant,
  pub progress: Option<u8>,
  pub branch: Option<String>,
  pub branch_checked: Option<Instant>,
  pub proxied: bool,
  pub last_notification: Option<String>,
  /// `sent_at` of the newest hook applied (micros since the epoch).
  pub last_hook: u64,
}

/// Coarse state shown in the sidebar and used by `pane.wait`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
  Working,
  Idle,
  NeedsInput,
  Done,
  Exited,
}

impl PaneMeta {
  pub fn state(&self, quiet_ms: u64) -> State {
    if self.exited {
      return State::Exited;
    }
    match self.reported {
      Reported::NeedsInput => State::NeedsInput,
      Reported::Done => State::Done,
      Reported::Working => State::Working,
      Reported::None => {
        if self.last_output.elapsed().as_millis() < quiet_ms as u128 {
          State::Working
        } else {
          State::Idle
        }
      }
    }
  }

  pub fn display_name(&self, id: &str) -> String {
    if let Some(n) = &self.name {
      return n.clone();
    }
    if self.agent.is_agent() {
      return self.agent.label().to_string();
    }
    if !self.title.is_empty() {
      return self.title.chars().take(24).collect();
    }
    self.argv.first().map(|a| Path::new(a).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_else(|| id.to_string())
  }
}

/// Events the terminal emulator reports to the hub.
#[derive(Debug, Clone, PartialEq)]
pub enum TermEvent {
  /// Bytes to write back to the child (answers to terminal queries).
  Reply(Vec<u8>),
  Notify { title: String, body: String },
  Bell,
  Title(String),
  Cwd(PathBuf),
  /// OSC 9;4 progress: None clears it.
  Progress(Option<u8>),
}

#[derive(Default)]
pub struct Recorder {
  pub events: Vec<TermEvent>,
}

impl vt100::Callbacks for Recorder {
  fn audible_bell(&mut self, _: &mut vt100::Screen) {
    self.events.push(TermEvent::Bell);
  }

  fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
    self.events.push(TermEvent::Title(String::from_utf8_lossy(title).into_owned()));
  }

  fn unhandled_csi(&mut self, screen: &mut vt100::Screen, i1: Option<u8>, _i2: Option<u8>, params: &[&[u16]], c: char) {
    let p0 = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
    let reply = match (c, i1, p0) {
      // Device status report: cursor position.
      ('n', None, 6) => {
        let (r, col) = screen.cursor_position();
        Some(format!("\x1b[{};{}R", r + 1, col + 1))
      }
      ('n', Some(b'?'), 6) => {
        let (r, col) = screen.cursor_position();
        Some(format!("\x1b[?{};{}R", r + 1, col + 1))
      }
      ('n', None, 5) => Some("\x1b[0n".to_string()),
      // Primary and secondary device attributes.
      ('c', None, 0) => Some("\x1b[?62;22c".to_string()),
      ('c', Some(b'>'), 0) => Some("\x1b[>0;10;1c".to_string()),
      // Window size in characters / pixels.
      ('t', None, 18) => {
        let (rows, cols) = screen.size();
        Some(format!("\x1b[8;{};{}t", rows, cols))
      }
      ('t', None, 14) => {
        let (rows, cols) = screen.size();
        Some(format!("\x1b[4;{};{}t", rows.get() as u32 * 16, cols.get() as u32 * 8))
      }
      _ => None,
    };
    if let Some(r) = reply {
      self.events.push(TermEvent::Reply(r.into_bytes()));
    }
  }

  fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
    if let Some(ev) = parse_osc(params) {
      self.events.push(ev);
    }
  }
}

/// Interprets the OSC sequences an agent multiplexer cares about.
/// The foreground and background panes report when a program asks (OSC 10 / 11), packed as
/// 0xRRGGBB each. Dark until a window says otherwise (the terminal UI is dark).
static REPORTED_FG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0xd0d0d0);
static REPORTED_BG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x141414);

/// The window's theme changed: programs that ask from now on hear these colours.
pub fn set_reported_colors(fg: [u8; 3], bg: [u8; 3]) {
  let pack = |c: [u8; 3]| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
  REPORTED_FG.store(pack(fg), std::sync::atomic::Ordering::Relaxed);
  REPORTED_BG.store(pack(bg), std::sync::atomic::Ordering::Relaxed);
}

fn reported_colors() -> ([u8; 3], [u8; 3]) {
  let unpack = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8];
  (unpack(REPORTED_FG.load(std::sync::atomic::Ordering::Relaxed)), unpack(REPORTED_BG.load(std::sync::atomic::Ordering::Relaxed)))
}

/// `ESC ] code ; rgb:RRRR/GGGG/BBBB ST`, as xterm answers.
fn color_reply(code: &str, c: [u8; 3]) -> Vec<u8> {
  format!("\x1b]{code};rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x1b\\", c[0], c[1], c[2]).into_bytes()
}

pub fn parse_osc(params: &[&[u8]]) -> Option<TermEvent> {
  let s = |i: usize| params.get(i).map(|p| String::from_utf8_lossy(p).into_owned()).unwrap_or_default();
  let rest = |i: usize| params.get(i..).map(|ps| ps.iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect::<Vec<_>>().join(";")).unwrap_or_default();
  match s(0).as_str() {
    // ConEmu / Windows Terminal progress: 9;4;state;percent
    "9" if s(1) == "4" => {
      let state: u8 = s(2).parse().unwrap_or(0);
      let pct: u8 = s(3).parse().unwrap_or(0);
      Some(TermEvent::Progress(if state == 0 { None } else { Some(pct.min(100)) }))
    }
    // iTerm2 growl-style notification: 9;message
    "9" => Some(TermEvent::Notify { title: String::new(), body: rest(1) }),
    // rxvt / Ghostty / WezTerm: 777;notify;title;body
    "777" if s(1) == "notify" => Some(TermEvent::Notify { title: s(2), body: rest(3) }),
    // kitty: 99;metadata;payload. Only the payload is used.
    "99" => {
      let meta = s(1);
      let payload = rest(2);
      let is_title = meta.split(':').any(|kv| kv == "p=title");
      Some(TermEvent::Notify { title: if is_title { payload.clone() } else { String::new() }, body: if is_title { String::new() } else { payload } })
    }
    // Working directory: 7;file://host/path
    "7" => {
      let url = rest(1);
      let path = url.strip_prefix("file://").map(|p| match p.find('/') {
        Some(i) => &p[i..],
        None => p,
      })?;
      let mut decoded = percent_decode(path);
      // file:///C:/Users/x on Windows.
      if cfg!(windows) && decoded.len() > 2 && decoded.as_bytes()[0] == b'/' && decoded.as_bytes()[2] == b':' {
        decoded.remove(0);
      }
      Some(TermEvent::Cwd(PathBuf::from(decoded)))
    }
    // Foreground / background colour queries.
    // Answered with the colours the person sees (the window's theme), so a program that picks
    // its own colours by the background (Claude Code, Codex, vim) picks the right ones.
    "10" if s(1) == "?" => Some(TermEvent::Reply(color_reply("10", reported_colors().0))),
    "11" if s(1) == "?" => Some(TermEvent::Reply(color_reply("11", reported_colors().1))),
    _ => None,
  }
}

fn percent_decode(s: &str) -> String {
  let b = s.as_bytes();
  let mut out = Vec::with_capacity(b.len());
  let mut i = 0;
  while i < b.len() {
    if b[i] == b'%' && i + 2 < b.len() {
      if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
        out.push(v);
        i += 3;
        continue;
      }
    }
    out.push(b[i]);
    i += 1;
  }
  String::from_utf8_lossy(&out).into_owned()
}

/// Receives what the reader thread sees. Implemented by the hub.
pub trait PaneSink: Send + Sync {
  fn on_output(&self, pane: &str);
  fn on_events(&self, pane: &str, events: Vec<TermEvent>);
  fn on_exit(&self, pane: &str, code: Option<u32>);
}

pub struct Pane {
  pub id: String,
  pub workspace: Mutex<String>,
  pub meta: Mutex<PaneMeta>,
  pub term: Mutex<vt100::Parser<Recorder>>,
  writer: Mutex<Box<dyn Write + Send>>,
  master: Mutex<Box<dyn MasterPty + Send>>,
  killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
  size: Mutex<(u16, u16)>,
  raw: Mutex<RawLog>,
  raw_tx: tokio::sync::broadcast::Sender<bytes::Bytes>,
}

pub struct SpawnSpec {
  pub argv: Vec<String>,
  pub cwd: PathBuf,
  pub env: Vec<(String, String)>,
  pub rows: u16,
  pub cols: u16,
  pub name: Option<String>,
  pub parent: Option<String>,
  pub proxied: bool,
}

fn nz(v: u16) -> NonZeroU16 {
  NonZeroU16::new(v.max(1)).unwrap()
}

impl Pane {
  pub fn spawn(id: &str, workspace: &str, spec: SpawnSpec, sink: Arc<dyn PaneSink>) -> Result<Arc<Pane>> {
    let pty = native_pty_system();
    let size = PtySize { rows: spec.rows.max(2), cols: spec.cols.max(10), pixel_width: 0, pixel_height: 0 };
    let pair = pty.openpty(size).context("opening a pseudo-terminal")?;
    let argv = if spec.argv.is_empty() { default_shell() } else { spec.argv.clone() };
    let mut cmd = CommandBuilder::from_argv(argv.iter().map(Into::into).collect());
    cmd.cwd(&spec.cwd);
    // Started from inside a Claude Code session? Its markers would make every
    // agent in a pane think it is a nested child (no transcripts, warnings).
    for k in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_CHILD_NOTES_DIR"] {
      cmd.env_remove(k);
    }
    for (k, v) in &spec.env {
      cmd.env(k, v);
    }
    let mut child = pair.slave.spawn_command(cmd).with_context(|| format!("starting {}", argv.join(" ")))?;
    drop(pair.slave);
    let killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let now = Instant::now();
    let pane = Arc::new(Pane {
      id: id.to_string(),
      workspace: Mutex::new(workspace.to_string()),
      meta: Mutex::new(PaneMeta {
        name: spec.name,
        agent: Agent::detect(&argv),
        argv,
        cwd: spec.cwd,
        title: String::new(),
        reported: Reported::None,
        attention: false,
        status: BTreeMap::new(),
        parent: spec.parent,
        exit_code: None,
        exited: false,
        last_output: now,
        last_input: now,
        last_human: None,
        started: now,
        progress: None,
        branch: None,
        branch_checked: None,
        proxied: spec.proxied,
        last_notification: None,
        last_hook: 0,
      }),
      term: Mutex::new(vt100::Parser::new_with_callbacks(nz(size.rows), nz(size.cols), SCROLLBACK, Recorder::default())),
      writer: Mutex::new(writer),
      master: Mutex::new(pair.master),
      killer: Mutex::new(killer),
      size: Mutex::new((size.rows, size.cols)),
      raw: Mutex::new(RawLog::default()),
      raw_tx: tokio::sync::broadcast::channel(1024).0,
    });

    let p = pane.clone();
    let s = sink.clone();
    std::thread::Builder::new().name(format!("ymux-read-{id}")).spawn(move || {
      let mut buf = vec![0u8; 64 * 1024];
      loop {
        match reader.read(&mut buf) {
          Ok(0) | Err(_) => break,
          Ok(n) => p.feed(&buf[..n], s.as_ref()),
        }
      }
    })?;
    let p = pane.clone();
    std::thread::Builder::new().name(format!("ymux-wait-{id}")).spawn(move || {
      let code = child.wait().ok().map(|st| st.exit_code());
      {
        let mut m = p.meta.lock().unwrap();
        m.exited = true;
        m.exit_code = code;
      }
      sink.on_exit(&p.id, code);
    })?;
    Ok(pane)
  }

  /// Feeds child output into the emulator and dispatches what it reported.
  pub fn feed(&self, bytes: &[u8], sink: &dyn PaneSink) {
    {
      let mut log = self.raw.lock().unwrap();
      log.total += bytes.len() as u64;
      log.buf.extend(bytes);
      let over = log.buf.len().saturating_sub(RAW_LOG);
      log.buf.drain(..over);
      let _ = self.raw_tx.send(bytes::Bytes::copy_from_slice(bytes));
    }
    let events = {
      let mut t = self.term.lock().unwrap();
      t.process(bytes);
      std::mem::take(&mut t.callbacks_mut().events)
    };
    self.meta.lock().unwrap().last_output = Instant::now();
    let (replies, rest): (Vec<_>, Vec<_>) = events.into_iter().partition(|e| matches!(e, TermEvent::Reply(_)));
    for r in replies {
      if let TermEvent::Reply(b) = r {
        let _ = self.write_raw(&b);
      }
    }
    sink.on_output(&self.id);
    if !rest.is_empty() {
      sink.on_events(&self.id, rest);
    }
  }

  /// Live output plus what to replay first, taken atomically so nothing is
  /// lost or doubled in between. When the log overflowed, the replay is the
  /// emulator's current screen state instead of the raw history.
  pub fn attach(&self) -> (Vec<u8>, tokio::sync::broadcast::Receiver<bytes::Bytes>) {
    let log = self.raw.lock().unwrap();
    let rx = self.raw_tx.subscribe();
    let replay = if log.total as usize <= RAW_LOG {
      log.buf.iter().copied().collect()
    } else {
      let t = self.term.lock().unwrap();
      let mut v = b"\x1b[0m\x1b[2J\x1b[H".to_vec();
      v.extend(t.screen().state_formatted().into_bytes());
      v
    };
    (replay, rx)
  }

  fn write_raw(&self, bytes: &[u8]) -> std::io::Result<()> {
    let mut w = self.writer.lock().unwrap();
    w.write_all(bytes)?;
    w.flush()
  }

  /// Input typed by a person or another agent.
  pub fn write_input(&self, bytes: &[u8]) -> std::io::Result<()> {
    // Focus reports and mouse reports (a click to focus the pane, a wheel
    // scroll) are not a person answering the agent.
    if is_terminal_report(bytes) {
      return self.write_raw(bytes);
    }
    {
      let mut m = self.meta.lock().unwrap();
      m.last_input = Instant::now();
      // Someone answered: the agent is no longer waiting on us.
      if matches!(m.reported, Reported::NeedsInput | Reported::Done) {
        m.reported = Reported::None;
      }
    }
    self.write_raw(bytes)
  }

  /// Text pasted as one unit (bracketed if the program asked for it).
  pub fn paste(&self, text: &str) -> std::io::Result<()> {
    let bracketed = self.term.lock().unwrap().screen().bracketed_paste();
    if bracketed {
      let mut b = b"\x1b[200~".to_vec();
      b.extend_from_slice(text.replace("\x1b[201~", "").as_bytes());
      b.extend_from_slice(b"\x1b[201~");
      self.write_input(&b)
    } else {
      self.write_input(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes())
    }
  }

  pub fn resize(&self, rows: u16, cols: u16) {
    let rows = rows.max(2);
    let cols = cols.max(10);
    {
      let mut s = self.size.lock().unwrap();
      if *s == (rows, cols) {
        return;
      }
      *s = (rows, cols);
    }
    let _ = self.master.lock().unwrap().resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    self.term.lock().unwrap().screen_mut().set_size(nz(rows), nz(cols));
  }

  pub fn size(&self) -> (u16, u16) {
    *self.size.lock().unwrap()
  }

  pub fn kill(&self) {
    let _ = self.killer.lock().unwrap().kill();
  }

  /// Visible screen text, trailing blank lines removed.
  pub fn screen_text(&self) -> String {
    let t = self.term.lock().unwrap();
    trim_trailing_blank(&t.screen().contents())
  }

  /// The last `n` lines of scrollback plus screen (all of it when `n` is
  /// None), as plain text.
  pub fn history_text(&self, n: Option<usize>) -> String {
    let mut t = self.term.lock().unwrap();
    let screen = t.screen_mut();
    let saved = screen.scrollback();
    let (rows, cols) = screen.size();
    let rows = rows.get() as usize;
    screen.set_scrollback(usize::MAX);
    let total = screen.scrollback();
    let mut lines: BTreeMap<usize, String> = BTreeMap::new();
    let mut off = total;
    loop {
      screen.set_scrollback(off);
      for (i, row) in screen.rows(0, cols.get()).enumerate().take(rows) {
        lines.entry(total - off + i).or_insert(row);
      }
      if off == 0 {
        break;
      }
      off = off.saturating_sub(rows);
    }
    screen.set_scrollback(saved);
    let all: Vec<String> = lines.into_values().map(|l| l.trim_end().to_string()).collect();
    let text = trim_trailing_blank(&all.join("\n"));
    match n {
      Some(n) => {
        let v: Vec<&str> = text.lines().collect();
        v[v.len().saturating_sub(n)..].join("\n")
      }
      None => text,
    }
  }
}

/// Focus in/out (`ESC [ I` / `ESC [ O`) and mouse reports (SGR `ESC [ <`
/// and X10 `ESC [ M`), possibly several in one write.
pub fn is_terminal_report(b: &[u8]) -> bool {
  !b.is_empty() && b.starts_with(b"\x1b[") && (b == b"\x1b[I" || b == b"\x1b[O" || b.starts_with(b"\x1b[<") || b.starts_with(b"\x1b[M"))
}

fn trim_trailing_blank(s: &str) -> String {
  let lines: Vec<&str> = s.lines().map(str::trim_end).collect();
  let end = lines.iter().rposition(|l| !l.is_empty()).map_or(0, |i| i + 1);
  lines[..end].join("\n")
}

/// The user's shell: PowerShell 7, then Windows PowerShell, then cmd on
/// Windows; `$SHELL`, then /bin/sh elsewhere.
pub fn default_shell() -> Vec<String> {
  if let Ok(s) = std::env::var("YMUX_SHELL") {
    if !s.trim().is_empty() {
      return s.split_whitespace().map(str::to_string).collect();
    }
  }
  #[cfg(windows)]
  {
    for c in ["pwsh.exe", "powershell.exe"] {
      if let Some(p) = which(c) {
        return vec![p.to_string_lossy().into_owned(), "-NoLogo".into()];
      }
    }
    vec![std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())]
  }
  #[cfg(not(windows))]
  {
    vec![std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())]
  }
}

/// Finds a program on PATH (with PATHEXT on Windows).
pub fn which(prog: &str) -> Option<PathBuf> {
  let p = Path::new(prog);
  if p.components().count() > 1 {
    return p.exists().then(|| p.to_path_buf());
  }
  let path = std::env::var_os("PATH")?;
  let exts: Vec<String> = if cfg!(windows) {
    let mut v = vec![String::new()];
    v.extend(std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into()).split(';').map(|s| s.to_string()));
    v
  } else {
    vec![String::new()]
  };
  for dir in std::env::split_paths(&path) {
    for ext in &exts {
      let cand = dir.join(format!("{prog}{ext}"));
      if cand.is_file() {
        return Some(cand);
      }
    }
  }
  None
}

/// The git branch of `dir`, read from `.git/HEAD` without running git.
pub fn git_branch(dir: &Path) -> Option<String> {
  let mut d = Some(dir);
  while let Some(cur) = d {
    let git = cur.join(".git");
    let head = if git.is_dir() {
      git.join("HEAD")
    } else if git.is_file() {
      // Worktree: "gitdir: <path>"
      let s = std::fs::read_to_string(&git).ok()?;
      let gd = s.trim().strip_prefix("gitdir:")?.trim().to_string();
      let gd = if Path::new(&gd).is_absolute() { PathBuf::from(gd) } else { cur.join(gd) };
      gd.join("HEAD")
    } else {
      d = cur.parent();
      continue;
    };
    let s = std::fs::read_to_string(head).ok()?;
    let s = s.trim();
    return Some(match s.strip_prefix("ref: refs/heads/") {
      Some(b) => b.to_string(),
      None => s.chars().take(8).collect(),
    });
  }
  None
}

#[cfg(test)]
mod tests {
  use super::*;

  fn osc(s: &str) -> Option<TermEvent> {
    let parts: Vec<&[u8]> = s.split(';').map(str::as_bytes).collect();
    parse_osc(&parts)
  }

  #[test]
  fn colour_queries_answer_with_the_theme() {
    assert_eq!(color_reply("11", [0x12, 0xab, 0xff]), b"\x1b]11;rgb:1212/abab/ffff\x1b\\".to_vec());
    assert!(matches!(osc("11;?"), Some(TermEvent::Reply(_))));
    assert!(matches!(osc("10;?"), Some(TermEvent::Reply(_))));
  }

  #[test]
  fn osc_notifications() {
    assert_eq!(osc("9;Build done"), Some(TermEvent::Notify { title: "".into(), body: "Build done".into() }));
    assert_eq!(osc("777;notify;Claude;Needs input; now"), Some(TermEvent::Notify { title: "Claude".into(), body: "Needs input; now".into() }));
    assert_eq!(osc("9;4;1;40"), Some(TermEvent::Progress(Some(40))));
    assert_eq!(osc("9;4;0;0"), Some(TermEvent::Progress(None)));
    assert_eq!(osc("99;i=1:p=body;hello"), Some(TermEvent::Notify { title: "".into(), body: "hello".into() }));
    assert!(matches!(osc("11;?"), Some(TermEvent::Reply(_))));
    assert_eq!(osc("1234;x"), None);
  }

  #[test]
  fn osc7_cwd() {
    let e = osc("7;file://host/home/me/My%20Dir").unwrap();
    assert_eq!(e, TermEvent::Cwd(PathBuf::from("/home/me/My Dir")));
  }

  #[test]
  fn recorder_answers_queries_and_sees_osc() {
    let mut p = vt100::Parser::new_with_callbacks(nz(24), nz(80), 0, Recorder::default());
    p.process(b"ab\x1b[6n\x1b]9;hi\x07\x07\x1b]2;title\x07\x1b[c");
    let ev = std::mem::take(&mut p.callbacks_mut().events);
    assert_eq!(ev[0], TermEvent::Reply(b"\x1b[1;3R".to_vec()));
    assert_eq!(ev[1], TermEvent::Notify { title: "".into(), body: "hi".into() });
    assert_eq!(ev[2], TermEvent::Bell);
    assert_eq!(ev[3], TermEvent::Title("title".into()));
    assert_eq!(ev[4], TermEvent::Reply(b"\x1b[?62;22c".to_vec()));
  }

  #[test]
  fn reports_are_not_answers() {
    assert!(is_terminal_report(b"\x1b[I"));
    assert!(is_terminal_report(b"\x1b[<0;12;5M\x1b[<0;12;5m"));
    assert!(!is_terminal_report(b"y"));
    assert!(!is_terminal_report(b"\x1b[A"));
  }

  #[test]
  fn agent_detection() {
    assert_eq!(Agent::detect(&["C:\\x\\claude.exe".into()]), Agent::Claude);
    assert_eq!(Agent::detect(&["/usr/bin/codex".into(), "hi".into()]), Agent::Codex);
    assert_eq!(Agent::detect(&["pwsh.exe".into()]), Agent::Shell);
    assert_eq!(Agent::detect(&["htop".into()]), Agent::Program);
  }
}
