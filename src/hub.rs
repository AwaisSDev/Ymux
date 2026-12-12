//! The hub owns workspaces, panes, mailboxes and notifications, and answers
//! every control-socket method. The TUI talks to it in-process; agents and
//! scripts talk to it over the socket.
//!
//! Lock order: `state` -> `pane.meta` -> `pane.term`. Code holding a pane
//! lock never takes `state`.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::cache::proxy::{CacheBook, Mode};
use crate::hooks;
use crate::layout::{Layout, Rect, Split};
use crate::pane::{Agent, Pane, PaneSink, Pill, Reported, SpawnSpec, State, TermEvent};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

static WINDOWS_BUILD: std::sync::LazyLock<Option<u32>> = std::sync::LazyLock::new(crate::conpty::windows_build);

#[derive(Clone, Debug)]
pub struct HubConfig {
  pub socket: String,
  pub exe: PathBuf,
  pub data_dir: PathBuf,
  pub proxy_url: Option<String>,
  pub inject_hooks: bool,
  /// Appended to the system prompt of agents ymux starts (read once, so
  /// every pane gets the same bytes and shares one cached prefix).
  pub agent_prompt: Option<String>,
  /// Output quiet for this long means "idle".
  pub quiet_ms: u64,
  pub cwd: PathBuf,
}

pub struct Workspace {
  pub id: String,
  pub name: String,
  pub cwd: PathBuf,
  pub layout: Option<Layout>,
  pub focus: Option<String>,
  pub zoom: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Message {
  pub id: u64,
  pub from: Option<String>,
  pub from_name: String,
  pub to: String,
  pub text: String,
  pub at: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Notification {
  pub pane: Option<String>,
  pub workspace: Option<String>,
  pub title: String,
  pub body: String,
  pub at: u64,
}

struct HubState {
  next_pane: u64,
  next_ws: u64,
  next_msg: u64,
  workspaces: Vec<Workspace>,
  active: usize,
  panes: HashMap<String, Arc<Pane>>,
  inbox: HashMap<String, Vec<Message>>,
  notifications: VecDeque<Notification>,
  viewport: Rect,
  /// Browser panes: id -> url. They live in layouts like terminals.
  browsers: HashMap<String, String>,
  next_browser: u64,
  /// Set by the GUI: the terminal size (rows, cols) of a pane that fills the
  /// whole stage. New panes start at their final size, because a resize
  /// right after start garbles full-screen programs on older ConPTY.
  gui_size: Option<(u16, u16)>,
}

pub struct Hub {
  pub cfg: HubConfig,
  state: Mutex<HubState>,
  pub cache: Arc<CacheBook>,
  /// Every response the proxy saw, kept across runs.
  pub history: Arc<crate::history::History>,
  events: broadcast::Sender<Value>,
  pub dirty: AtomicBool,
  /// Set when a notification should ring the outer terminal.
  pub ring: Mutex<Vec<Notification>>,
  me: Weak<Hub>,
}

fn now_secs() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Options for a new pane.
#[derive(Default, Clone, Debug)]
pub struct NewPane {
  pub workspace: Option<String>,
  pub target: Option<String>,
  pub split: Option<Split>,
  pub argv: Vec<String>,
  pub cwd: Option<PathBuf>,
  pub name: Option<String>,
  pub env: Vec<(String, String)>,
  pub prompt: Option<String>,
  pub parent: Option<String>,
  pub focus: bool,
  pub proxy: bool,
}

impl NewPane {
  pub fn from_params(p: &Value) -> Result<NewPane> {
    let s = |k: &str| p[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let argv = match &p["cmd"] {
      Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
      Value::String(s) if !s.trim().is_empty() => split_command(s),
      _ => vec![],
    };
    let env = p["env"].as_object().map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect()).unwrap_or_default();
    Ok(NewPane {
      workspace: s("workspace"),
      target: s("target"),
      split: match s("split") {
        Some(x) => Some(Split::parse(&x).ok_or_else(|| anyhow!("split must be right or down"))?),
        None => None,
      },
      argv,
      cwd: s("cwd").map(PathBuf::from),
      name: s("name"),
      env,
      prompt: s("prompt"),
      parent: s("parent"),
      focus: p["focus"].as_bool().unwrap_or(false),
      proxy: p["proxy"].as_bool().unwrap_or(true),
    })
  }
}

/// Splits a command line into words, honouring single and double quotes.
pub fn split_command(s: &str) -> Vec<String> {
  let mut out = Vec::new();
  let mut cur = String::new();
  let mut quote: Option<char> = None;
  let mut any = false;
  for c in s.chars() {
    match (quote, c) {
      (Some(q), c) if c == q => quote = None,
      (Some(_), c) => cur.push(c),
      (None, '"' | '\'') => {
        quote = Some(c);
        any = true;
      }
      (None, c) if c.is_whitespace() => {
        if !cur.is_empty() || any {
          out.push(std::mem::take(&mut cur));
          any = false;
        }
      }
      (None, c) => cur.push(c),
    }
  }
  if !cur.is_empty() || any {
    out.push(cur);
  }
  out
}

/// Text for a key name used by `pane.send` (`Enter`, `C-c`, `Up`, ...).
pub fn key_bytes(name: &str) -> Option<Vec<u8>> {
  let k = name.trim();
  let lower = k.to_ascii_lowercase();
  let s: &[u8] = match lower.as_str() {
    "enter" | "return" | "cr" => b"\r",
    "tab" => b"\t",
    "s-tab" | "backtab" => b"\x1b[Z",
    "esc" | "escape" => b"\x1b",
    "backspace" | "bs" => b"\x7f",
    "space" => b" ",
    "up" => b"\x1b[A",
    "down" => b"\x1b[B",
    "right" => b"\x1b[C",
    "left" => b"\x1b[D",
    "home" => b"\x1b[H",
    "end" => b"\x1b[F",
    "pageup" | "pgup" => b"\x1b[5~",
    "pagedown" | "pgdn" => b"\x1b[6~",
    "delete" | "del" => b"\x1b[3~",
    "insert" => b"\x1b[2~",
    _ => {
      if let Some(c) = lower.strip_prefix("c-").or_else(|| lower.strip_prefix("ctrl-")).or_else(|| lower.strip_prefix("ctrl+")) {
        let ch = c.chars().next()?;
        if c.len() == 1 && ch.is_ascii_alphabetic() {
          return Some(vec![(ch as u8) & 0x1f]);
        }
        return match c {
          "[" => Some(vec![0x1b]),
          "\\" => Some(vec![0x1c]),
          "]" => Some(vec![0x1d]),
          "space" | "@" => Some(vec![0]),
          _ => None,
        };
      }
      if let Some(c) = lower.strip_prefix("m-").or_else(|| lower.strip_prefix("alt-")) {
        let mut v = vec![0x1b];
        v.extend_from_slice(c.as_bytes());
        return Some(v);
      }
      return None;
    }
  };
  Some(s.to_vec())
}

impl Hub {
  pub fn new(cfg: HubConfig, cache: Arc<CacheBook>) -> Arc<Hub> {
    let history = Arc::new(crate::history::History::new(&cfg.data_dir));
    let (events, _) = broadcast::channel(512);
    let hub = Arc::new_cyclic(|me| Hub {
      cfg,
      state: Mutex::new(HubState {
        next_pane: 1,
        next_ws: 1,
        next_msg: 1,
        workspaces: Vec::new(),
        active: 0,
        panes: HashMap::new(),
        inbox: HashMap::new(),
        notifications: VecDeque::new(),
        viewport: Rect::new(0, 0, 160, 45),
        browsers: HashMap::new(),
        next_browser: 1,
        gui_size: None,
      }),
      cache,
      history,
      events,
      dirty: AtomicBool::new(true),
      ring: Mutex::new(Vec::new()),
      me: me.clone(),
    });
    let weak = Arc::downgrade(&hub);
    hub.cache.set_usage_sink(Arc::new({
      let weak = weak.clone();
      move |pane: &str, model: &str, u: &crate::cache::usage::Usage, keepalive: bool| {
        if let Some(h) = weak.upgrade() {
          let agent = h.pane(pane).map(|p| p.meta.lock().unwrap().agent.label()).unwrap_or("other");
          h.history.record(agent, model, u, keepalive);
          h.dirty.store(true, Ordering::Relaxed);
        }
      }
    }));
    hub.cache.set_warning_sink(Arc::new(move |pane: &str, w: &str| {
      if let Some(h) = weak.upgrade() {
        if let Some(p) = h.pane(pane) {
          p.meta.lock().unwrap().status.insert("cache".into(), Pill { value: "miss!".into(), color: Some("red".into()) });
        }
        h.emit(json!({"type": "cache.warning", "pane": pane, "message": w}));
      }
    }));
    hub
  }

  fn arc(&self) -> Arc<Hub> {
    self.me.upgrade().expect("hub alive")
  }

  pub fn emit(&self, ev: Value) {
    let _ = self.events.send(ev);
    self.dirty.store(true, Ordering::Relaxed);
  }

  pub fn subscribe(&self) -> broadcast::Receiver<Value> {
    self.events.subscribe()
  }

  pub fn pane(&self, id: &str) -> Option<Arc<Pane>> {
    self.state.lock().unwrap().panes.get(id).cloned()
  }

  /// Resolves `p3`, `3` or a pane name.
  pub fn resolve(&self, r: &str) -> Result<Arc<Pane>> {
    let st = self.state.lock().unwrap();
    if let Some(p) = st.panes.get(r) {
      return Ok(p.clone());
    }
    if r.chars().all(|c| c.is_ascii_digit()) {
      if let Some(p) = st.panes.get(&format!("p{r}")) {
        return Ok(p.clone());
      }
    }
    let named: Vec<_> = st.panes.values().filter(|p| p.meta.lock().unwrap().name.as_deref() == Some(r)).cloned().collect();
    match named.len() {
      1 => Ok(named[0].clone()),
      0 => bail!("no pane {r}"),
      _ => bail!("more than one pane is named {r}; use its id"),
    }
  }

  fn resolve_ws(st: &HubState, r: Option<&str>) -> Result<usize> {
    match r {
      None => {
        if st.workspaces.is_empty() {
          bail!("no workspaces");
        }
        Ok(st.active.min(st.workspaces.len() - 1))
      }
      Some(r) => {
        if let Some(i) = st.workspaces.iter().position(|w| w.id == r || w.name == r) {
          return Ok(i);
        }
        if r.chars().all(|c| c.is_ascii_digit()) {
          if let Some(i) = st.workspaces.iter().position(|w| w.id == format!("w{r}")) {
            return Ok(i);
          }
        }
        bail!("no workspace {r}")
      }
    }
  }

  // ----- workspaces -----

  pub fn new_workspace(&self, name: Option<String>, cwd: Option<PathBuf>, first: NewPane, select: bool) -> Result<(String, String)> {
    let ws_id = {
      let mut st = self.state.lock().unwrap();
      let id = format!("w{}", st.next_ws);
      st.next_ws += 1;
      let n = st.workspaces.len() + 1;
      st.workspaces.push(Workspace {
        id: id.clone(),
        name: name.unwrap_or_else(|| format!("ws{n}")),
        cwd: cwd.clone().unwrap_or_else(|| self.cfg.cwd.clone()),
        layout: None,
        focus: None,
        zoom: false,
      });
      if select || st.workspaces.len() == 1 {
        st.active = st.workspaces.len() - 1;
      }
      id
    };
    let pane = self.new_pane(NewPane { workspace: Some(ws_id.clone()), focus: true, cwd: first.cwd.clone().or(cwd), ..first });
    match pane {
      Ok(p) => {
        self.emit(json!({"type": "workspace.created", "workspace": ws_id}));
        Ok((ws_id, p))
      }
      Err(e) => {
        let mut st = self.state.lock().unwrap();
        st.workspaces.retain(|w| w.id != ws_id);
        st.active = st.active.min(st.workspaces.len().saturating_sub(1));
        Err(e)
      }
    }
  }

  pub fn select_workspace(&self, r: &str) -> Result<()> {
    let mut st = self.state.lock().unwrap();
    let i = Self::resolve_ws(&st, Some(r))?;
    st.active = i;
    drop(st);
    self.dirty.store(true, Ordering::Relaxed);
    Ok(())
  }

  pub fn cycle_workspace(&self, delta: i64) {
    let mut st = self.state.lock().unwrap();
    let n = st.workspaces.len() as i64;
    if n > 0 {
      st.active = ((st.active as i64 + delta).rem_euclid(n)) as usize;
    }
    self.dirty.store(true, Ordering::Relaxed);
  }

  pub fn close_workspace(&self, r: &str) -> Result<()> {
    let panes = {
      let st = self.state.lock().unwrap();
      let i = Self::resolve_ws(&st, Some(r))?;
      st.workspaces[i].layout.as_ref().map(|l| l.panes()).unwrap_or_default()
    };
    for p in panes {
      let _ = self.close_pane(&p);
    }
    let mut st = self.state.lock().unwrap();
    if let Ok(i) = Self::resolve_ws(&st, Some(r)) {
      st.workspaces.remove(i);
      st.active = st.active.min(st.workspaces.len().saturating_sub(1));
    }
    self.dirty.store(true, Ordering::Relaxed);
    Ok(())
  }

  // ----- panes -----

  pub fn new_pane(&self, mut o: NewPane) -> Result<String> {
    // Reserve the id and the layout slot.
    let (id, ws_id, cwd, rows, cols) = {
      let mut st = self.state.lock().unwrap();
      if st.workspaces.is_empty() {
        let id = format!("w{}", st.next_ws);
        st.next_ws += 1;
        st.workspaces.push(Workspace { id, name: "ws1".into(), cwd: self.cfg.cwd.clone(), layout: None, focus: None, zoom: false });
      }
      let wi = Self::resolve_ws(&st, o.workspace.as_deref())?;
      let id = format!("p{}", st.next_pane);
      st.next_pane += 1;
      let viewport = st.viewport;
      let gui = st.gui_size;
      let target_size = {
        let ws = &st.workspaces[wi];
        o.target.clone().or_else(|| ws.focus.clone()).and_then(|t| st.panes.get(&t).map(|p| p.size()))
      };
      let target_rect = {
        let ws = &st.workspaces[wi];
        let target = o.target.clone().or_else(|| ws.focus.clone());
        ws.layout.as_ref().and_then(|l| l.rects(viewport).into_iter().find(|(p, _)| Some(p) == target.as_ref()))
      };
      if let Some(t) = &o.target {
        let tp = st.panes.get(t).cloned().ok_or_else(|| anyhow!("no pane {t}"))?;
        if !st.workspaces[wi].layout.as_ref().is_some_and(|l| l.contains(&tp.id)) {
          bail!("pane {t} is not in workspace {}", st.workspaces[wi].id);
        }
      }
      let ws = &mut st.workspaces[wi];
      let split = o.split.unwrap_or(match (gui, target_size, target_rect) {
        (Some(_), Some((r, c)), _) if (c as u32) < (r as u32) * 2 + 10 => Split::Down,
        (Some(_), _, _) => Split::Right,
        (None, _, Some((_, r))) if (r.w as u32) < (r.h as u32) * 2 + 10 => Split::Down,
        _ => Split::Right,
      });
      match (&mut ws.layout, o.target.clone().or_else(|| ws.focus.clone())) {
        (Some(l), Some(t)) if l.contains(&t) => {
          l.split(&t, &id, split);
        }
        (Some(l), _) => {
          let first = l.panes()[0].clone();
          l.split(&first, &id, split);
        }
        (None, _) => ws.layout = Some(Layout::leaf(&id)),
      }
      if o.focus || ws.focus.is_none() {
        ws.focus = Some(id.clone());
        ws.zoom = false;
      }
      let rect = ws.layout.as_ref().unwrap().rects(viewport).into_iter().find(|(p, _)| *p == id).map(|(_, r)| r).unwrap_or(viewport);
      let cwd = o.cwd.clone().unwrap_or_else(|| ws.cwd.clone());
      let (rows, cols) = match (gui, target_size, ws.layout.as_ref().map(|l| l.panes().len()).unwrap_or(0)) {
        // GUI: half of the pane being split (a gutter and a pane header
        // are taken out), or the whole stage for a workspace's first pane.
        (Some((gr, gc)), _, 1) => (gr, gc),
        (Some(_), Some((r, c)), _) => match split {
          Split::Right => (r, c.saturating_sub(1) / 2),
          Split::Down => (r.saturating_sub(3) / 2, c),
        },
        (Some((gr, gc)), None, _) => (gr, gc),
        (None, _, _) => (rect.h.saturating_sub(2), rect.w.saturating_sub(2)),
      };
      (id, ws.id.clone(), cwd, rows, cols)
    };

    let agent = Agent::detect(&o.argv);
    let mut argv = o.argv.clone();
    let mut typed_prompt = None;
    if self.cfg.inject_hooks {
      match agent {
        Agent::Claude => {
          if let Ok(path) = hooks::write_claude_settings(&self.cfg.data_dir, &self.cfg.exe) {
            argv.insert(1, "--settings".into());
            argv.insert(2, path.to_string_lossy().into_owned());
          }
        }
        Agent::Codex => {
          argv.insert(1, "-c".into());
          argv.insert(2, hooks::codex_notify_override(&self.cfg.exe));
        }
        _ => {}
      }
    }
    // Windows npm shims (claude.cmd) go through cmd.exe, which cuts
    // arguments at newlines.
    let single_line = cfg!(windows) && argv.first().and_then(|a| crate::pane::which(a)).is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat")));
    let fit = |s: String| if single_line { s.replace("\r\n", " ").replace('\n', " ") } else { s };
    if agent == Agent::Claude {
      if let Some(sp) = &self.cfg.agent_prompt {
        argv.insert(1, "--append-system-prompt".into());
        argv.insert(2, fit(sp.clone()));
      }
    }
    if let Some(prompt) = o.prompt.take().map(fit) {
      match agent {
        Agent::Claude | Agent::Codex => argv.push(prompt),
        Agent::Gemini => {
          argv.push("-i".into());
          argv.push(prompt);
        }
        _ => typed_prompt = Some(prompt),
      }
    }
    if !cwd.is_dir() {
      self.abandon_slot(&ws_id, &id);
      bail!("working directory {} does not exist", cwd.display());
    }
    let env = self.pane_env(&id, &ws_id, o.parent.as_deref(), o.proxy, &o.env);
    let spec = SpawnSpec { argv, cwd, env, rows, cols, name: o.name.clone(), parent: o.parent.clone(), proxied: o.proxy && self.cfg.proxy_url.is_some() };
    let sink: Arc<dyn PaneSink> = self.arc();
    let pane = match Pane::spawn(&id, &ws_id, spec, sink) {
      Ok(p) => p,
      Err(e) => {
        self.abandon_slot(&ws_id, &id);
        return Err(e);
      }
    };
    self.state.lock().unwrap().panes.insert(id.clone(), pane.clone());
    self.relayout_all();
    if let Some(prompt) = typed_prompt {
      let p = pane.clone();
      std::thread::spawn(move || {
        // Wait for the program to draw its first screen and go quiet.
        let start = Instant::now();
        std::thread::sleep(Duration::from_millis(800));
        while start.elapsed() < Duration::from_secs(20) {
          if p.meta.lock().unwrap().last_output.elapsed() > Duration::from_millis(1200) {
            break;
          }
          std::thread::sleep(Duration::from_millis(200));
        }
        let _ = p.paste(&prompt);
        std::thread::sleep(Duration::from_millis(150));
        let _ = p.write_input(b"\r");
      });
    }
    self.emit(json!({"type": "pane.created", "pane": id, "workspace": ws_id, "parent": o.parent}));
    Ok(id)
  }

  fn abandon_slot(&self, ws_id: &str, id: &str) {
    let mut st = self.state.lock().unwrap();
    if let Some(ws) = st.workspaces.iter_mut().find(|w| w.id == ws_id) {
      ws.layout = ws.layout.take().and_then(|l| l.remove(id));
      if ws.focus.as_deref() == Some(id) {
        ws.focus = ws.layout.as_ref().map(|l| l.panes()[0].clone());
      }
    }
  }

  fn pane_env(&self, id: &str, ws: &str, parent: Option<&str>, proxy: bool, extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut env = vec![
      ("YMUX".to_string(), "1".to_string()),
      ("YMUX_SOCKET".into(), self.cfg.socket.clone()),
      ("YMUX_PANE_ID".into(), id.to_string()),
      ("YMUX_WORKSPACE_ID".into(), ws.to_string()),
      ("TERM".into(), "xterm-256color".into()),
      ("COLORTERM".into(), "truecolor".into()),
      ("TERM_PROGRAM".into(), "ymux".into()),
      ("TERM_PROGRAM_VERSION".into(), VERSION.into()),
    ];
    if let Some(p) = parent {
      env.push(("YMUX_PARENT_PANE".into(), p.to_string()));
    }
    if let Some(dir) = self.cfg.exe.parent() {
      let mut paths = vec![dir.to_path_buf()];
      if let Some(p) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&p));
      }
      if let Ok(joined) = std::env::join_paths(paths) {
        env.push(("PATH".into(), joined.to_string_lossy().into_owned()));
      }
    }
    if proxy {
      if let Some(url) = &self.cfg.proxy_url {
        env.push(("ANTHROPIC_BASE_URL".into(), format!("{url}/p/{id}")));
      }
    }
    env.extend(extra.iter().cloned());
    env
  }

  pub fn close_pane(&self, r: &str) -> Result<()> {
    if self.state.lock().unwrap().browsers.remove(r).is_some() {
      self.remove_pane(r);
      return Ok(());
    }
    let pane = self.resolve(r)?;
    pane.kill();
    self.remove_pane(&pane.id);
    Ok(())
  }

  fn remove_pane(&self, id: &str) {
    {
      let mut st = self.state.lock().unwrap();
      st.panes.remove(id);
      st.inbox.remove(id);
      for ws in st.workspaces.iter_mut() {
        if ws.layout.as_ref().is_some_and(|l| l.contains(id)) {
          ws.layout = ws.layout.take().and_then(|l| l.remove(id));
          if ws.focus.as_deref() == Some(id) {
            ws.focus = ws.layout.as_ref().map(|l| l.panes().last().cloned().unwrap_or_default());
            ws.zoom = false;
          }
        }
      }
      // Drop empty workspaces, but keep the list non-empty while panes exist.
      let before = st.workspaces.len();
      st.workspaces.retain(|w| w.layout.is_some());
      if st.workspaces.len() != before {
        st.active = st.active.min(st.workspaces.len().saturating_sub(1));
      }
    }
    self.cache.forget_activity(id);
    self.relayout_all();
    self.emit(json!({"type": "pane.closed", "pane": id}));
  }

  pub fn focus(&self, r: &str) -> Result<()> {
    {
      let mut st = self.state.lock().unwrap();
      if st.browsers.contains_key(r) {
        if let Some(i) = st.workspaces.iter().position(|w| w.layout.as_ref().is_some_and(|l| l.contains(r))) {
          st.active = i;
          st.workspaces[i].focus = Some(r.to_string());
        }
        drop(st);
        self.emit(json!({"type": "focus", "pane": r}));
        return Ok(());
      }
    }
    let pane = self.resolve(r)?;
    let mut st = self.state.lock().unwrap();
    if let Some(i) = st.workspaces.iter().position(|w| w.layout.as_ref().is_some_and(|l| l.contains(&pane.id))) {
      st.active = i;
      st.workspaces[i].focus = Some(pane.id.clone());
    }
    drop(st);
    pane.meta.lock().unwrap().attention = false;
    self.dirty.store(true, Ordering::Relaxed);
    Ok(())
  }

  /// The visible, focused pane (what the person is looking at).
  pub fn focused(&self) -> Option<Arc<Pane>> {
    let st = self.state.lock().unwrap();
    let ws = st.workspaces.get(st.active)?;
    st.panes.get(ws.focus.as_ref()?).cloned()
  }

  pub fn is_focused(&self, id: &str) -> bool {
    self.focused().is_some_and(|p| p.id == id)
  }

  pub fn set_viewport(&self, r: Rect) {
    let changed = {
      let mut st = self.state.lock().unwrap();
      let c = st.viewport != r;
      st.viewport = r;
      c
    };
    if changed {
      self.relayout_all();
    }
  }

  /// Resizes every pane to its rectangle (minus the border).
  pub fn relayout_all(&self) {
    let jobs: Vec<(Arc<Pane>, Rect)> = {
      let st = self.state.lock().unwrap();
      // In the GUI each terminal reports its own size; laying panes out on
      // the TUI grid here would resize them behind its back.
      if st.gui_size.is_some() {
        drop(st);
        self.dirty.store(true, Ordering::Relaxed);
        return;
      }
      let vp = st.viewport;
      st.workspaces
        .iter()
        .flat_map(|ws| {
          let rects = match (&ws.layout, ws.zoom, &ws.focus) {
            (Some(_), true, Some(f)) => vec![(f.clone(), vp)],
            (Some(l), _, _) => l.rects(vp),
            _ => vec![],
          };
          rects.into_iter().filter_map(|(id, r)| st.panes.get(&id).map(|p| (p.clone(), r))).collect::<Vec<_>>()
        })
        .collect()
    };
    for (p, r) in jobs {
      p.resize(r.h.saturating_sub(2), r.w.saturating_sub(2));
    }
    self.dirty.store(true, Ordering::Relaxed);
  }

  /// What the TUI draws: the active workspace's rectangles.
  pub fn visible(&self) -> (Vec<(Arc<Pane>, Rect)>, Option<String>) {
    let st = self.state.lock().unwrap();
    let vp = st.viewport;
    let Some(ws) = st.workspaces.get(st.active) else { return (vec![], None) };
    let rects = match (&ws.layout, ws.zoom, &ws.focus) {
      (Some(_), true, Some(f)) => vec![(f.clone(), vp)],
      (Some(l), _, _) => l.rects(vp),
      _ => vec![],
    };
    (rects.into_iter().filter_map(|(id, r)| st.panes.get(&id).map(|p| (p.clone(), r))).collect(), ws.focus.clone())
  }

  pub fn move_focus(&self, dir: crate::layout::Dir) {
    let mut st = self.state.lock().unwrap();
    let vp = st.viewport;
    let active = st.active;
    let Some(ws) = st.workspaces.get_mut(active) else { return };
    let (Some(l), Some(f)) = (&ws.layout, &ws.focus) else { return };
    if let Some(n) = crate::layout::neighbor(&l.rects(vp), f, dir) {
      ws.focus = Some(n);
    }
    self.dirty.store(true, Ordering::Relaxed);
  }

  pub fn toggle_zoom(&self) {
    {
      let mut st = self.state.lock().unwrap();
      let a = st.active;
      if let Some(ws) = st.workspaces.get_mut(a) {
        ws.zoom = !ws.zoom;
      }
    }
    self.relayout_all();
  }

  pub fn resize_focused(&self, axis: Split, delta: f32) {
    {
      let mut st = self.state.lock().unwrap();
      let a = st.active;
      if let Some(ws) = st.workspaces.get_mut(a) {
        if let (Some(l), Some(f)) = (&mut ws.layout, &ws.focus) {
          l.resize(f, axis, delta);
        }
      }
    }
    self.relayout_all();
  }

  /// Sidebar model: (workspace id, name, active, panes).
  pub fn sidebar(&self) -> Vec<(String, String, bool, Vec<Arc<Pane>>)> {
    let st = self.state.lock().unwrap();
    st.workspaces
      .iter()
      .enumerate()
      .map(|(i, ws)| {
        let panes = ws.layout.as_ref().map(|l| l.panes()).unwrap_or_default().iter().filter_map(|id| st.panes.get(id).cloned()).collect();
        (ws.id.clone(), ws.name.clone(), i == st.active, panes)
      })
      .collect()
  }

  pub fn pane_count(&self) -> usize {
    self.state.lock().unwrap().panes.len()
  }

  pub fn unread(&self, id: &str) -> usize {
    self.state.lock().unwrap().inbox.get(id).map_or(0, Vec::len)
  }

  pub fn last_notification(&self) -> Option<Notification> {
    self.state.lock().unwrap().notifications.back().cloned()
  }

  /// Jumps to the most recent pane that wants attention.
  pub fn jump_to_attention(&self) -> bool {
    let target = {
      let st = self.state.lock().unwrap();
      st.notifications.iter().rev().filter_map(|n| n.pane.clone()).find(|p| st.panes.get(p).is_some_and(|p| p.meta.lock().unwrap().attention)).or_else(|| {
        st.panes.values().find(|p| p.meta.lock().unwrap().attention).map(|p| p.id.clone())
      })
    };
    match target {
      Some(t) => self.focus(&t).is_ok(),
      None => false,
    }
  }

  /// Marks a pane as seen by the person (clears its attention ring).
  pub fn mark_seen(&self, id: &str) {
    if let Some(p) = self.pane(id) {
      let mut m = p.meta.lock().unwrap();
      if m.attention {
        m.attention = false;
        self.dirty.store(true, Ordering::Relaxed);
      }
    }
  }

  pub fn notify(&self, pane: Option<&str>, title: &str, body: &str) {
    let ws = pane.and_then(|p| self.pane(p)).map(|p| p.workspace.lock().unwrap().clone());
    let title = if title.is_empty() {
      pane.and_then(|p| self.pane(p)).map(|p| p.meta.lock().unwrap().display_name(p.id.as_str())).unwrap_or_else(|| "YMUX".into())
    } else {
      title.to_string()
    };
    let n = Notification { pane: pane.map(str::to_string), workspace: ws, title, body: body.to_string(), at: now_secs() };
    if let Some(p) = pane.and_then(|p| self.pane(p)) {
      let mut m = p.meta.lock().unwrap();
      m.attention = true;
      m.last_notification = Some(if n.body.is_empty() { n.title.clone() } else { n.body.clone() });
    }
    {
      let mut st = self.state.lock().unwrap();
      st.notifications.push_back(n.clone());
      while st.notifications.len() > 200 {
        st.notifications.pop_front();
      }
    }
    self.ring.lock().unwrap().push(n.clone());
    self.emit(json!({"type": "notification", "notification": n}));
  }

  // ----- messages -----

  /// `ymux ctl`: wait for the agent's prompt, then switch its model, effort
  /// or permission mode, or run a slash or shell command in it. Returns the
  /// last lines of its screen so the caller sees what happened.
  async fn control(&self, pane: &Arc<Pane>, action: &str, arg: &str, wait: Duration, from: Option<&str>) -> Result<Value> {
    use crate::control::{Act, claude_mode, plan, tail};
    let agent = pane.meta.lock().unwrap().agent;
    let act = plan(agent, action, arg)?;
    if from.is_some_and(|f| f == pane.id) {
      bail!("{} is your own pane; ctl drives other panes", pane.id);
    }
    let typing = pane.meta.lock().unwrap().last_human.is_some_and(|t| t.elapsed() < Duration::from_millis(2500));
    if typing && self.is_focused(&pane.id) {
      bail!("someone is typing in {} right now; retry in a few seconds", pane.id);
    }
    // Everything but an interrupt waits for the agent to be at its prompt.
    if !matches!(act, Act::Keys(_)) {
      let start = Instant::now();
      loop {
        let state = pane.meta.lock().unwrap().state(self.cfg.quiet_ms);
        match state {
          State::Idle | State::Done => break,
          State::Exited => bail!("{} has exited", pane.id),
          State::NeedsInput => bail!("{} is waiting on a permission prompt or a question; answer it first (ymux read {})", pane.id, pane.id),
          State::Working if start.elapsed() >= wait => bail!("{} is still working after {}s; `ymux ctl {} interrupt` stops it", pane.id, wait.as_secs(), pane.id),
          State::Working => tokio::time::sleep(Duration::from_millis(200)).await,
        }
      }
    }
    let settle = |max_ms: u64| async move {
      let start = Instant::now();
      tokio::time::sleep(Duration::from_millis(700)).await;
      while start.elapsed() < Duration::from_millis(max_ms) && pane.meta.lock().unwrap().last_output.elapsed() < Duration::from_millis(600) {
        tokio::time::sleep(Duration::from_millis(150)).await;
      }
    };
    let mut sent = String::new();
    match &act {
      Act::Keys(b) => {
        pane.write_input(b)?;
        settle(act.settle_ms()).await;
      }
      Act::Line(line) => {
        pane.paste(line)?;
        tokio::time::sleep(Duration::from_millis(150)).await;
        pane.write_input(b"\r")?;
        sent = line.clone();
        settle(act.settle_ms()).await;
      }
      Act::Mode(want) => {
        let mut now = claude_mode(&pane.screen_text());
        let mut presses = 0;
        while now != *want && presses < 6 {
          pane.write_input(b"\x1b[Z")?;
          presses += 1;
          tokio::time::sleep(Duration::from_millis(350)).await;
          now = claude_mode(&pane.screen_text());
        }
        if now != *want {
          bail!("could not switch {} to {want} mode (it shows {now}); the mode may be disabled in that session", pane.id);
        }
        sent = format!("shift+tab x{presses}");
      }
    }
    let screen = tail(&pane.screen_text(), 8);
    self.emit(json!({"type": "pane.control", "pane": pane.id, "from": from, "action": action, "arg": arg}));
    Ok(json!({"pane": pane.id, "action": action, "sent": sent, "screen": screen}))
  }

  pub fn send_message(&self, from: Option<&str>, to: &str, text: &str, mode: &str) -> Result<Vec<Value>> {
    let from_pane = from.and_then(|f| self.resolve(f).ok());
    let from_id = from_pane.as_ref().map(|p| p.id.clone());
    let from_name = from_pane.as_ref().map(|p| p.meta.lock().unwrap().display_name(&p.id)).unwrap_or_else(|| "user".into());
    let targets: Vec<Arc<Pane>> = if to == "*" || to == "all" {
      let ws = from_pane.as_ref().map(|p| p.workspace.lock().unwrap().clone());
      let st = self.state.lock().unwrap();
      let mut v: Vec<_> = st.panes.values().filter(|p| Some(&p.id) != from_id.as_ref()).filter(|p| ws.as_ref().is_none_or(|w| *p.workspace.lock().unwrap() == *w)).cloned().collect();
      v.sort_by(|a, b| a.id.cmp(&b.id));
      v
    } else {
      vec![self.resolve(to)?]
    };
    let mut out = Vec::new();
    for t in targets {
      let (state, agent, exited) = {
        let m = t.meta.lock().unwrap();
        (m.state(self.cfg.quiet_ms), m.agent, m.exited)
      };
      if exited {
        out.push(json!({"pane": t.id, "delivery": "skipped (exited)"}));
        continue;
      }
      // Type it in only when the agent is sitting at its prompt; a busy one
      // gets it from its hooks, and a permission dialog must never receive
      // keystrokes meant as a message.
      let typed = match mode {
        "type" => true,
        "inbox" => false,
        _ => agent.is_agent() && matches!(state, State::Idle | State::Done),
      };
      let id = {
        let mut st = self.state.lock().unwrap();
        let id = st.next_msg;
        st.next_msg += 1;
        if !typed {
          st.inbox.entry(t.id.clone()).or_default().push(Message { id, from: from_id.clone(), from_name: from_name.clone(), to: t.id.clone(), text: text.to_string(), at: now_secs() });
        }
        id
      };
      if typed {
        let label = match &from_id {
          Some(f) if from_name != *f => format!("[ymux message from {f} ({from_name}), not the user] "),
          Some(f) => format!("[ymux message from {f}, not the user] "),
          None => "[ymux message] ".to_string(),
        };
        let p = t.clone();
        let msg = format!("{label}{text}");
        std::thread::spawn(move || {
          let _ = p.paste(&msg);
          std::thread::sleep(Duration::from_millis(200));
          let _ = p.write_input(b"\r");
        });
      }
      self.emit(json!({"type": "message", "id": id, "from": from_id, "to": t.id, "delivery": if typed { "typed" } else { "queued" }}));
      out.push(json!({"pane": t.id, "id": id, "delivery": if typed { "typed" } else { "queued" }}));
    }
    Ok(out)
  }

  fn take_inbox(&self, id: &str, keep: bool) -> Vec<Message> {
    let mut st = self.state.lock().unwrap();
    if keep { st.inbox.get(id).cloned().unwrap_or_default() } else { st.inbox.remove(id).unwrap_or_default() }
  }

  // ----- hooks -----

  pub fn hook(&self, pane: &str, source: &str, payload: &Value, sent_at: u64) -> Result<Value> {
    let p = self.resolve(pane)?;
    let event = payload["hook_event_name"].as_str().or_else(|| payload["type"].as_str()).unwrap_or("").to_string();
    // A hook that started before the last one applied is stale for state
    // purposes (e.g. UserPromptSubmit arriving after a fast Stop); its
    // messages are still delivered.
    let stale = {
      let mut m = p.meta.lock().unwrap();
      let stale = sent_at != 0 && sent_at < m.last_hook;
      if !stale {
        m.last_hook = sent_at;
      }
      stale
    };
    if stale {
      let deliver = if matches!(event.as_str(), "UserPromptSubmit" | "PostToolUse") { self.take_inbox(&p.id, false) } else { vec![] };
      return Ok(json!({"event": event, "messages": deliver, "stale": true}));
    }
    let mut deliver: Vec<Message> = Vec::new();
    let mut notify: Option<(String, String)> = None;
    match (source, event.as_str()) {
      ("claude", "UserPromptSubmit") => {
        let mut m = p.meta.lock().unwrap();
        m.reported = Reported::Working;
        m.attention = false;
        drop(m);
        deliver = self.take_inbox(&p.id, false);
      }
      ("claude", "PostToolUse") => {
        p.meta.lock().unwrap().reported = Reported::Working;
        deliver = self.take_inbox(&p.id, false);
      }
      ("claude", "Stop") => {
        deliver = self.take_inbox(&p.id, false);
        let mut m = p.meta.lock().unwrap();
        if deliver.is_empty() {
          m.reported = Reported::Done;
          notify = Some(("Claude finished".into(), payload["last_assistant_message"].as_str().map(|s| s.chars().take(200).collect()).unwrap_or_else(|| "Turn complete".into())));
        } else {
          // The hook blocks the stop: Claude keeps working on the messages.
          m.reported = Reported::Working;
        }
      }
      ("claude", "Notification") => {
        let msg = payload["message"].as_str().unwrap_or("Claude needs your attention").to_string();
        let waiting_on_permission = msg.to_lowercase().contains("permission") || payload["notification_type"] == "permission_prompt";
        p.meta.lock().unwrap().reported = if waiting_on_permission { Reported::NeedsInput } else { Reported::Done };
        notify = Some((if waiting_on_permission { "Claude needs permission".into() } else { "Claude is waiting".into() }, msg));
      }
      ("claude", "SessionStart") => {
        p.meta.lock().unwrap().reported = Reported::None;
      }
      ("codex", "agent-turn-complete") => {
        p.meta.lock().unwrap().reported = Reported::Done;
        let last = payload["last-assistant-message"].as_str().unwrap_or("Turn complete");
        notify = Some(("Codex finished".into(), last.chars().take(200).collect()));
      }
      _ => {}
    }
    if let Some((t, b)) = notify {
      self.notify(Some(&p.id), &t, &b);
    }
    self.emit(json!({"type": "pane.state", "pane": p.id, "event": event}));
    Ok(json!({"event": event, "messages": deliver}))
  }

  // ----- browser panes -----

  pub fn open_browser(&self, workspace: Option<&str>, target: Option<&str>, split: Option<Split>, url: &str, focus: bool) -> Result<String> {
    let url = if url.contains("://") || url.starts_with("about:") { url.to_string() } else { format!("http://{url}") };
    let mut st = self.state.lock().unwrap();
    if st.workspaces.is_empty() {
      bail!("no workspace to open a browser in");
    }
    let wi = Self::resolve_ws(&st, workspace)?;
    let id = format!("b{}", st.next_browser);
    st.next_browser += 1;
    let ws = &mut st.workspaces[wi];
    let tgt = target.map(str::to_string).or_else(|| ws.focus.clone());
    match (&mut ws.layout, tgt) {
      (Some(l), Some(t)) if l.contains(&t) => {
        l.split(&t, &id, split.unwrap_or(Split::Right));
      }
      (Some(l), _) => {
        let first = l.panes()[0].clone();
        l.split(&first, &id, split.unwrap_or(Split::Right));
      }
      (None, _) => ws.layout = Some(Layout::leaf(&id)),
    }
    if focus {
      ws.focus = Some(id.clone());
    }
    let ws_id = ws.id.clone();
    st.browsers.insert(id.clone(), url.clone());
    drop(st);
    self.emit(json!({"type": "browser.opened", "pane": id, "workspace": ws_id, "url": url}));
    Ok(id)
  }

  pub fn set_gui_size(&self, rows: u16, cols: u16) {
    self.state.lock().unwrap().gui_size = Some((rows.max(4), cols.max(20)));
  }

  pub fn workspace_count(&self) -> usize {
    self.state.lock().unwrap().workspaces.len()
  }

  /// Everything a GUI draws, in one snapshot.
  pub fn ui_state(&self) -> Value {
    let (wss, active, browsers, notes) = {
      let st = self.state.lock().unwrap();
      let wss: Vec<(String, String, PathBuf, Option<Value>, Option<String>, Vec<Arc<Pane>>, Vec<String>)> = st
        .workspaces
        .iter()
        .map(|w| {
          let ids = w.layout.as_ref().map(|l| l.panes()).unwrap_or_default();
          let panes = ids.iter().filter_map(|id| st.panes.get(id).cloned()).collect();
          (w.id.clone(), w.name.clone(), w.cwd.clone(), w.layout.as_ref().map(|l| l.to_json()), w.focus.clone(), panes, ids)
        })
        .collect();
      let active = st.workspaces.get(st.active).map(|w| w.id.clone());
      (wss, active, st.browsers.clone(), st.notifications.iter().rev().take(50).cloned().collect::<Vec<_>>())
    };
    let workspaces: Vec<Value> = wss
      .into_iter()
      .map(|(id, name, cwd, layout, focus, panes, ids)| {
        let bs: Vec<Value> = ids.iter().filter_map(|i| browsers.get(i).map(|u| json!({"id": i, "url": u}))).collect();
        json!({"id": id, "name": name, "cwd": cwd, "layout": layout, "focus": focus, "panes": panes.iter().map(|p| self.pane_view(p)).collect::<Vec<_>>(), "browsers": bs})
      })
      .collect();
    let views = self.cache.views();
    let (spent, without, read, prompt) = views.iter().fold((0.0, 0.0, 0u64, 0u64), |a, v| (a.0 + v.ledger.cost_usd, a.1 + v.ledger.no_cache_cost_usd, a.2 + v.ledger.cache_read, a.3 + v.ledger.prompt_tokens));
    let sum = |f: &dyn Fn(&crate::cache::usage::LedgerSnapshot) -> u64| views.iter().map(|v| f(&v.ledger)).sum::<u64>();
    let (requests, write, uncached, output) = (sum(&|l| l.requests), sum(&|l| l.cache_write), sum(&|l| l.uncached_input), sum(&|l| l.output));
    json!({
      "version": VERSION,
      "active": active,
      "workspaces": workspaces,
      "notifications": notes,
      "proxy_url": self.cfg.proxy_url,
      "platform": {"os": std::env::consts::OS, "conpty": crate::conpty::kind(), "windows_build": *WINDOWS_BUILD},
      "cache": {
        "cost_usd": spent, "no_cache_cost_usd": without, "cache_read": read, "prompt_tokens": prompt,
        "requests": requests, "cache_write": write, "uncached_input": uncached, "output": output,
        "mode": self.cache.config().mode, "keepalive": self.cache.config().keepalive,
      },
    })
  }

  // ----- views -----

  pub fn pane_view(&self, p: &Pane) -> Value {
    let focused = self.is_focused(&p.id);
    let unread = self.unread(&p.id);
    let cache = self.cache.view(&p.id);
    let mut m = p.meta.lock().unwrap();
    refresh_branch(&mut m);
    json!({
      "id": p.id,
      "name": m.name,
      "display": m.display_name(&p.id),
      "workspace": *p.workspace.lock().unwrap(),
      "agent": m.agent,
      "argv": m.argv,
      "cwd": m.cwd,
      "branch": m.branch,
      "title": m.title,
      "state": m.state(self.cfg.quiet_ms),
      "attention": m.attention,
      "focused": focused,
      "status": m.status,
      "progress": m.progress,
      "parent": m.parent,
      "exit_code": m.exit_code,
      "unread": unread,
      "size": {"rows": p.size().0, "cols": p.size().1},
      "proxied": m.proxied,
      "cache": cache.map(|c| json!({
        "requests": c.ledger.requests, "hit_rate": c.ledger.hit_rate, "cost_usd": c.ledger.cost_usd, "saved_pct": c.ledger.saved_pct,
        "no_cache_cost_usd": c.ledger.no_cache_cost_usd, "cache_read": c.ledger.cache_read, "cache_write": c.ledger.cache_write,
        "uncached_input": c.ledger.uncached_input, "output": c.ledger.output, "keepalives": c.ledger.keepalives, "warnings": c.ledger.cache_warnings,
      })),
    })
  }

  fn workspaces_view(&self) -> Value {
    let sb = self.sidebar();
    Value::Array(
      sb.into_iter()
        .map(|(id, name, active, panes)| json!({"id": id, "name": name, "active": active, "panes": panes.iter().map(|p| self.pane_view(p)).collect::<Vec<_>>()}))
        .collect(),
    )
  }

  // ----- the socket API -----

  pub async fn call(self: &Arc<Self>, method: &str, p: &Value, ctx: Option<crate::ipc::ConnCtx>) -> Result<Value> {
    let s = |k: &str| p[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let need = |k: &str| s(k).ok_or_else(|| anyhow!("missing parameter {k}"));
    match method {
      "ping" => Ok(json!("pong")),
      // `ymux` again while the window is open: that window comes forward instead.
      "app.raise" => {
        let window = self.state.lock().unwrap().gui_size.is_some();
        if window {
          self.emit(json!({"type": "app.raise"}));
        }
        Ok(json!(window))
      }
      "info" => Ok(json!({
        "version": VERSION,
        "protocol": crate::protocol::PROTOCOL_VERSION,
        "socket": self.cfg.socket,
        "proxy_url": self.cfg.proxy_url,
        "pid": std::process::id(),
        "panes": self.pane_count(),
        "workspaces": self.sidebar().len(),
        "platform": std::env::consts::OS,
      })),
      "workspace.list" => Ok(self.workspaces_view()),
      "workspace.new" => {
        let mut first = NewPane::from_params(p)?;
        first.name = s("pane_name");
        let (ws, pane) = self.new_workspace(s("name"), s("cwd").map(PathBuf::from), first, p["select"].as_bool().unwrap_or(false))?;
        Ok(json!({"workspace": ws, "pane": pane}))
      }
      "workspace.select" => {
        self.select_workspace(&need("workspace")?)?;
        Ok(json!(true))
      }
      "workspace.rename" => {
        let name = need("name")?;
        let mut st = self.state.lock().unwrap();
        let i = Self::resolve_ws(&st, Some(&need("workspace")?))?;
        st.workspaces[i].name = name;
        drop(st);
        self.dirty.store(true, Ordering::Relaxed);
        Ok(json!(true))
      }
      "workspace.close" => {
        self.close_workspace(&need("workspace")?)?;
        Ok(json!(true))
      }
      "browser.open" => {
        let split = match s("split") {
          Some(x) => Some(Split::parse(&x).ok_or_else(|| anyhow!("split must be right or down"))?),
          None => None,
        };
        let id = self.open_browser(s("workspace").as_deref(), s("target").as_deref(), split, &need("url")?, p["focus"].as_bool().unwrap_or(false))?;
        Ok(json!({"pane": id}))
      }
      "browser.navigate" => {
        let id = need("pane")?;
        let mut url = need("url")?;
        if !url.contains("://") && !url.starts_with("about:") {
          url = format!("http://{url}");
        }
        let mut st = self.state.lock().unwrap();
        let slot = st.browsers.get_mut(&id).ok_or_else(|| anyhow!("no browser pane {id}"))?;
        *slot = url.clone();
        drop(st);
        self.emit(json!({"type": "browser.navigate", "pane": id, "url": url}));
        Ok(json!(true))
      }
      "layout.ratio" => {
        let ratio = p["ratio"].as_f64().ok_or_else(|| anyhow!("missing ratio"))? as f32;
        let path = p["path"].as_str().unwrap_or("").to_string();
        let mut st = self.state.lock().unwrap();
        let i = Self::resolve_ws(&st, s("workspace").as_deref())?;
        let ok = st.workspaces[i].layout.as_mut().is_some_and(|l| l.set_ratio_at(&path, ratio));
        drop(st);
        self.dirty.store(true, Ordering::Relaxed);
        Ok(json!(ok))
      }
      "ui.state" => Ok(self.ui_state()),
      "pane.list" => {
        let ws = s("workspace");
        let all = self.workspaces_view();
        let panes: Vec<Value> = all.as_array().unwrap().iter().filter(|w| ws.as_ref().is_none_or(|x| w["id"] == *x || w["name"] == *x)).flat_map(|w| w["panes"].as_array().cloned().unwrap_or_default()).collect();
        Ok(Value::Array(panes))
      }
      "pane.new" => {
        let o = NewPane::from_params(p)?;
        let id = self.new_pane(o)?;
        Ok(json!({"pane": id}))
      }
      "pane.close" => {
        self.close_pane(&need("pane")?)?;
        Ok(json!(true))
      }
      "pane.focus" => {
        self.focus(&need("pane")?)?;
        Ok(json!(true))
      }
      "pane.rename" => {
        let pane = self.resolve(&need("pane")?)?;
        pane.meta.lock().unwrap().name = s("name");
        self.dirty.store(true, Ordering::Relaxed);
        Ok(json!(true))
      }
      "pane.send" => {
        let pane = self.resolve(&need("pane")?)?;
        let force = p["force"].as_bool().unwrap_or(false);
        if !force {
          let typing = pane.meta.lock().unwrap().last_human.is_some_and(|t| t.elapsed() < Duration::from_millis(2500));
          if typing && self.is_focused(&pane.id) {
            bail!("someone is typing in {} right now; retry in a few seconds or pass force", pane.id);
          }
        }
        if let Some(text) = p["text"].as_str() {
          if !text.is_empty() {
            pane.paste(text)?;
          }
        }
        if let Some(keys) = p["keys"].as_array() {
          for k in keys {
            let name = k.as_str().unwrap_or("");
            let b = key_bytes(name).ok_or_else(|| anyhow!("unknown key {name}"))?;
            tokio::time::sleep(Duration::from_millis(30)).await;
            pane.write_input(&b)?;
          }
        }
        if p["enter"].as_bool().unwrap_or(false) {
          // A separate write: Ink-based CLIs treat text+CR in one chunk as
          // a paste and do not submit it.
          tokio::time::sleep(Duration::from_millis(150)).await;
          pane.write_input(b"\r")?;
        }
        Ok(json!(true))
      }
      "pane.control" => {
        let pane = self.resolve(&need("pane")?)?;
        let action = need("action")?;
        let arg = s("arg").unwrap_or_default();
        let wait = Duration::from_millis(p["wait_ms"].as_u64().unwrap_or(120_000));
        self.control(&pane, &action, &arg, wait, s("from").as_deref()).await
      }
      "pane.read" => {
        let pane = self.resolve(&need("pane")?)?;
        let lines = p["lines"].as_u64().map(|n| n as usize);
        let text = if p["scrollback"].as_bool().unwrap_or(false) || lines.is_some() {
          pane.history_text(lines)
        } else {
          pane.screen_text()
        };
        Ok(json!({"pane": pane.id, "text": text}))
      }
      "pane.wait" => {
        let pane = self.resolve(&need("pane")?)?;
        let until = s("until").unwrap_or_else(|| "idle".into());
        let quiet = p["quiet_ms"].as_u64().unwrap_or(self.cfg.quiet_ms);
        let timeout = Duration::from_millis(p["timeout_ms"].as_u64().unwrap_or(600_000));
        let pattern = s("pattern");
        if until == "text" && pattern.is_none() {
          bail!("until=text needs a pattern");
        }
        let start = Instant::now();
        // Give a just-sent prompt time to start producing output.
        if until == "idle" {
          tokio::time::sleep(Duration::from_millis(quiet.min(1500))).await;
        }
        loop {
          let state = pane.meta.lock().unwrap().state(quiet);
          let hit = match until.as_str() {
            "idle" => state != State::Working,
            "done" => matches!(state, State::Done | State::NeedsInput | State::Exited),
            "exit" => state == State::Exited,
            "text" => pane.history_text(Some(500)).contains(pattern.as_deref().unwrap()),
            other => bail!("unknown until={other} (idle, done, exit, text)"),
          };
          if hit {
            return Ok(json!({"pane": pane.id, "state": state, "timed_out": false, "waited_ms": start.elapsed().as_millis() as u64}));
          }
          if start.elapsed() > timeout {
            return Ok(json!({"pane": pane.id, "state": state, "timed_out": true, "waited_ms": start.elapsed().as_millis() as u64}));
          }
          if self.pane(&pane.id).is_none() {
            return Ok(json!({"pane": pane.id, "state": "closed", "timed_out": false}));
          }
          tokio::time::sleep(Duration::from_millis(100)).await;
        }
      }
      "pane.resize" => {
        let pane = self.resolve(&need("pane")?)?;
        let rows = p["rows"].as_u64().ok_or_else(|| anyhow!("missing rows"))? as u16;
        let cols = p["cols"].as_u64().ok_or_else(|| anyhow!("missing cols"))? as u16;
        pane.resize(rows, cols);
        Ok(json!(true))
      }
      "notify" => {
        let pane = match s("pane") {
          Some(r) => Some(self.resolve(&r)?.id.clone()),
          None => None,
        };
        let body = s("body").unwrap_or_default();
        self.notify(pane.as_deref(), &s("title").unwrap_or_default(), &body);
        Ok(json!(true))
      }
      "status.set" => {
        let pane = self.resolve(&need("pane")?)?;
        let key = need("key")?;
        let mut m = pane.meta.lock().unwrap();
        match s("value") {
          Some(v) => {
            m.status.insert(key, Pill { value: v, color: s("color") });
          }
          None => {
            m.status.remove(&key);
          }
        }
        drop(m);
        self.dirty.store(true, Ordering::Relaxed);
        Ok(json!(true))
      }
      "msg.send" => {
        let text = need("text")?;
        let mode = s("mode").unwrap_or_else(|| if p["type"].as_bool() == Some(true) { "type".into() } else { "auto".into() });
        let r = self.send_message(s("from").as_deref(), &need("to")?, &text, &mode)?;
        Ok(json!({"deliveries": r}))
      }
      "msg.inbox" => {
        let pane = self.resolve(&need("pane")?)?;
        let keep = p["keep"].as_bool().unwrap_or(false);
        let wait = Duration::from_millis(p["wait_ms"].as_u64().unwrap_or(0));
        let start = Instant::now();
        loop {
          let msgs = self.take_inbox(&pane.id, keep);
          if !msgs.is_empty() || start.elapsed() >= wait {
            self.dirty.store(true, Ordering::Relaxed);
            return Ok(json!({"pane": pane.id, "messages": msgs}));
          }
          tokio::time::sleep(Duration::from_millis(150)).await;
        }
      }
      "hook" => self.hook(&need("pane")?, &s("source").unwrap_or_else(|| "claude".into()), &p["payload"], p["sent_at"].as_u64().unwrap_or(0)),
      "cache.stats" => match s("pane") {
        Some(r) => {
          let id = self.resolve(&r).map(|p| p.id.clone()).unwrap_or(r);
          Ok(serde_json::to_value(self.cache.view(&id))?)
        }
        None => Ok(json!({"proxy_url": self.cfg.proxy_url, "config": {"mode": self.cache.config().mode, "keepalive": self.cache.config().keepalive, "upstream": self.cache.config().upstream}, "panes": self.cache.views()})),
      },
      "usage.history" => {
        // days: a number of days ending today; leave it out for all time.
        let days = p["days"].as_u64().map(|n| n.clamp(1, 3660) as usize);
        Ok(self.history.report(days).to_json())
      }
      "cache.config" => {
        let mode = match s("mode") {
          Some(m) => Some(Mode::parse(&m).ok_or_else(|| anyhow!("mode must be observe or optimize"))?),
          None => None,
        };
        let pane = match s("pane") {
          Some(r) => Some(self.resolve(&r)?.id.clone()),
          None => None,
        };
        self.cache.configure(pane.as_deref(), mode, p["keepalive"].as_bool());
        Ok(json!(true))
      }
      "events.subscribe" => {
        let ctx = ctx.ok_or_else(|| anyhow!("events.subscribe needs a socket connection"))?;
        let mut rx = self.subscribe();
        tokio::spawn(async move {
          loop {
            match rx.recv().await {
              Ok(ev) => {
                if ctx.stream_tx.send(ev).is_err() {
                  break;
                }
              }
              Err(broadcast::error::RecvError::Lagged(_)) => continue,
              Err(_) => break,
            }
          }
        });
        Ok(json!({"subscribed": true}))
      }
      other => bail!("unknown method {other}; run `ymux methods` for the list"),
    }
  }
}

pub fn refresh_branch(m: &mut crate::pane::PaneMeta) {
  if m.branch_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
    m.branch = crate::pane::git_branch(&m.cwd);
    m.branch_checked = Some(Instant::now());
  }
}

impl PaneSink for Hub {
  fn on_output(&self, _pane: &str) {
    self.dirty.store(true, Ordering::Relaxed);
  }

  fn on_events(&self, pane: &str, events: Vec<TermEvent>) {
    let Some(p) = self.pane(pane) else { return };
    for ev in events {
      match ev {
        TermEvent::Notify { title, body } => self.notify(Some(pane), &title, &body),
        TermEvent::Bell => {
          if !self.is_focused(pane) {
            p.meta.lock().unwrap().attention = true;
          }
        }
        TermEvent::Title(t) => p.meta.lock().unwrap().title = t,
        TermEvent::Cwd(c) => {
          let mut m = p.meta.lock().unwrap();
          m.cwd = c;
          m.branch_checked = None;
        }
        TermEvent::Progress(pr) => p.meta.lock().unwrap().progress = pr,
        TermEvent::Reply(_) => {}
      }
    }
    self.dirty.store(true, Ordering::Relaxed);
  }

  fn on_exit(&self, pane: &str, code: Option<u32>) {
    let Some(p) = self.pane(pane) else { return };
    let (is_shell, agent, name) = {
      let m = p.meta.lock().unwrap();
      (m.agent == Agent::Shell, m.agent.is_agent(), m.display_name(pane))
    };
    // A shell the person exited closes its pane, like tmux. Agents and
    // commands stay so their output can still be read.
    if is_shell && code == Some(0) {
      self.remove_pane(pane);
      return;
    }
    if agent || !self.is_focused(pane) {
      self.notify(Some(pane), &format!("{name} exited"), &format!("exit code {}", code.map_or("?".into(), |c| c.to_string())));
    }
    self.emit(json!({"type": "pane.exited", "pane": pane, "code": code}));
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn command_splitting() {
    assert_eq!(split_command(r#"claude --model "sonnet x" 'a b' c"#), vec!["claude", "--model", "sonnet x", "a b", "c"]);
    assert_eq!(split_command(r#"echo """#), vec!["echo", ""]);
  }

  #[test]
  fn keys() {
    assert_eq!(key_bytes("C-c"), Some(vec![3]));
    assert_eq!(key_bytes("Enter"), Some(b"\r".to_vec()));
    assert_eq!(key_bytes("M-x"), Some(b"\x1bx".to_vec()));
    assert_eq!(key_bytes("nope"), None);
  }
}
