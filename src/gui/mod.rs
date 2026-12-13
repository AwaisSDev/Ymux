//! `ymux` with no subcommand: the native desktop window, drawn with Rune.
//!
//! The window runs in the same process as the hub and calls it directly. A
//! task per pane feeds the pane's output to the window's own emulator for it
//! (emu.rs, which reflows on resize) and wakes the window; `poll` then
//! re-reads that screen. The hub's `ui_state()` snapshot (the
//! same one the web UI used) drives the sidebar, top bar and pane headers.

pub mod emu;
pub mod glyphs;
pub mod grid;
pub mod icons;
pub mod input;
pub mod model;
pub mod notify;
pub mod onboard;
pub mod term_view;
pub mod theme;
mod view;
pub mod window;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use rune::{App, AppSpec, KeyEvent, Tx, Waker};
use serde_json::Value;

use crate::gui::grid::{Selection, Snapshot, TermPalette};
use crate::gui::emu::Emu;
use crate::gui::input::Shortcut;
use crate::gui::model::UiState;
use crate::gui::term_view::Metrics;
use crate::hub::{Hub, NewPane};
use crate::layout::Split;
use crate::server::ServerOptions;

pub const MAC: bool = cfg!(target_os = "macos");

/// The app's icon, as ymux.site has it.
static APP_ICON: &[u8] = include_bytes!("../../assets/icons/ymux-512.png");

/// Seconds between two reads of the hub's snapshot while it keeps changing.
const UI_MIN_GAP: f64 = 0.06;
/// Seconds between two redraws of terminals that only stream output (about 30 a second): an
/// agent printing flat out would otherwise redraw the whole window at the display's rate. Right
/// after the person types, scrolls or clicks, terminals redraw at once.
const STREAM_GAP: f64 = 0.033;
/// How long after the person's last input terminals redraw at once.
const INPUT_HOT: f64 = 0.3;

/// One pane's terminal as the window has it.
pub struct Term {
  pub snap: Snapshot,
  /// Lines scrolled back.
  pub offset: usize,
  pub sel: Option<Selection>,
  /// Size last sent to the pane.
  pub size: (u16, u16),
  /// Wheel travel not yet a whole line.
  pub wheel: f32,
  pub rows: term_view::RowCache,
  dirty: Arc<AtomicBool>,
  emu: Arc<Mutex<Emu>>,
  task: tokio::task::JoinHandle<()>,
}

impl Drop for Term {
  fn drop(&mut self) {
    self.task.abort();
  }
}

pub struct Toast {
  pub id: u64,
  pub title: String,
  pub body: String,
  pub pane: Option<String>,
  pub err: bool,
  pub until: f64,
}

pub struct Gui {
  pub hub: Arc<Hub>,
  rt: tokio::runtime::Handle,
  waker: Option<Waker>,
  events: std::sync::mpsc::Receiver<Value>,
  events_tx: std::sync::mpsc::Sender<Value>,
  pub ui: UiState,
  ui_json: String,
  ui_at: f64,
  pub terms: HashMap<String, Term>,
  pub dark: bool,
  pub pal: TermPalette,
  pub font_size: f32,
  pub metrics: Metrics,
  scale: f32,
  pub now: f64,
  pub window_focused: bool,
  notifier: notify::Notifier,
  /// The pane that last had keyboard focus, for focus in/out reports.
  focus_pane: Option<String>,
  first: Option<Vec<String>>,
  pub sidebar: bool,
  pub zoomed: bool,
  pub toasts: Vec<Toast>,
  next_toast: u64,
  /// Workspaces folded in the sidebar.
  pub folded: std::collections::HashSet<String>,
  pub palette: Option<view::palette::Palette>,
  pub usage: bool,
  /// The Usage dialog's period, and the history read for it (with when).
  pub usage_period: model::Period,
  pub history: Option<(model::Period, crate::history::Report, f64)>,
  /// A split divider being dragged: (workspace, path, ratio).
  pub drag_ratio: Option<(String, String, f32)>,
  drag_until: f64,
  /// Precise Ctrl + wheel delta not yet turned into a font step, and when the wheel last
  /// stepped the font.
  font_wheel: f32,
  font_wheel_at: f64,
  /// When the person last typed, clicked or scrolled, and when terminals were last redrawn.
  input_at: f64,
  snap_at: f64,
  /// Rows and columns of a pane filling the stage (new panes start at it).
  stage_size: (u16, u16),
  /// Where each visible pane is, in window points (for moving focus).
  pub pane_rects: HashMap<String, [f32; 4]>,
  /// Where each split is, by `workspace/path` (for dragging its divider).
  pub split_rects: HashMap<String, [f32; 4]>,
  title: String,
  /// What to call you (window.json), and whether onboarding was done.
  pub name: String,
  onboarded: bool,
  /// Onboarding, or the walkthrough opened again from the palette.
  pub onboard: Option<onboard::Onboard>,
  /// Takes edits meant for a text field that has just gone.
  pub spare_edit: rune::TextEdit,
  /// Decodes images (the walkthrough's slides); made in setup.
  images: Option<rune::ImageCache>,
  /// Where the window is (window.json keeps it), and since when it is unsaved.
  placement: Option<rune::WindowPlacement>,
  placement_changed: Option<f64>,
}

fn prefs_path() -> std::path::PathBuf {
  crate::hooks::data_dir().join("window.json")
}

/// window.json's layout. 2: the window's placement, and text sizes from before pinch-zoom was
/// tamed are not trusted.
const PREFS_VERSION: u64 = 2;

/// The terminal text size window.json keeps. Before version 2 a touchpad pinch (Ctrl + wheel on
/// Windows) could blow the text up by accident and it was kept; such a size goes back to the
/// default once.
fn saved_font_size(prefs: &Value) -> f32 {
  let size = prefs["font_size"].as_f64().map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(theme::FONT_DEFAULT).clamp(theme::FONT_MIN, theme::FONT_MAX);
  let old = prefs["version"].as_u64().unwrap_or(1) < 2;
  if old && size > theme::FONT_DEFAULT + 3.0 { theme::FONT_DEFAULT } else { size }
}

fn load_prefs() -> Value {
  std::fs::read(prefs_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or_default()
}

impl Gui {
  fn new(hub: Arc<Hub>, rt: tokio::runtime::Handle, first: Vec<String>) -> Gui {
    let prefs = load_prefs();
    let dark = prefs["theme"].as_str() != Some("light");
    let font_size = saved_font_size(&prefs);
    let (events_tx, events) = std::sync::mpsc::channel();
    let name = onboard::clean_name(prefs["name"].as_str().unwrap_or(""));
    let onboarded = prefs["onboarded"].as_bool().unwrap_or(false);
    let first_run = (!onboarded).then(|| onboard::Onboard::new(onboard::Step::Name, &name, false));
    let pal = theme::term(dark);
    crate::pane::set_reported_colors(pal.fg, pal.bg);
    Gui {
      hub,
      rt,
      waker: None,
      events,
      events_tx,
      ui: UiState::default(),
      ui_json: String::new(),
      ui_at: -1.0,
      terms: HashMap::new(),
      dark,
      pal,
      font_size,
      metrics: Metrics::new(font_size, 1.0, font_size * term_view::ADVANCE_EM),
      scale: 0.0,
      now: 0.0,
      window_focused: true,
      notifier: notify::Notifier::default(),
      focus_pane: None,
      first: Some(first),
      sidebar: prefs["sidebar"].as_bool().unwrap_or(true),
      zoomed: false,
      toasts: Vec::new(),
      next_toast: 1,
      folded: Default::default(),
      palette: None,
      usage: false,
      usage_period: model::Period::Run,
      history: None,
      drag_ratio: None,
      drag_until: 0.0,
      font_wheel: 0.0,
      font_wheel_at: f64::MIN,
      input_at: f64::MIN,
      snap_at: f64::MIN,
      stage_size: (0, 0),
      pane_rects: HashMap::new(),
      split_rects: HashMap::new(),
      title: String::new(),
      name,
      onboarded,
      onboard: first_run,
      spare_edit: rune::TextEdit::new(""),
      images: None,
      placement: window::placement_from(&prefs["window"]),
      placement_changed: None,
    }
  }

  fn save_prefs(&self) {
    let mut v = serde_json::json!({"version": PREFS_VERSION, "theme": if self.dark { "dark" } else { "light" }, "font_size": self.font_size, "sidebar": self.sidebar, "onboarded": self.onboarded});
    if !self.name.is_empty() {
      v["name"] = self.name.clone().into();
    }
    if let Some(p) = &self.placement {
      v["window"] = window::placement_json(p);
    }
    let _ = std::fs::create_dir_all(crate::hooks::data_dir());
    // Written whole, then moved over the old file, so a crash never leaves half a file.
    let tmp = prefs_path().with_extension("json.tmp");
    if std::fs::write(&tmp, v.to_string()).is_ok() && std::fs::rename(&tmp, prefs_path()).is_err() {
      let _ = std::fs::remove_file(&tmp);
    }
  }

  /// The window moved, resized or was maximized: saved a moment after it settles.
  fn placement_moved(&mut self, p: rune::WindowPlacement) {
    // A minimized window's frame is off screen (-32000 on Windows); keep the last real one.
    if p.minimized || p.content_size.0 == 0 || p.content_size.1 == 0 {
      return;
    }
    if self.placement != Some(p) {
      self.placement = Some(p);
      self.placement_changed = Some(self.now);
    }
  }

  fn wake(&self) {
    if let Some(w) = &self.waker {
      w();
    }
  }

  fn setup(&mut self, waker: Waker) {
    self.waker = Some(waker.clone());
    self.images = Some(rune::ImageCache::new(waker.clone()));
    let w = waker.clone();
    self.notifier = notify::Notifier::start(self.events_tx.clone(), move || w());
    let hub = self.hub.clone();
    let tx = self.events_tx.clone();
    let w = waker.clone();
    self.rt.spawn(async move {
      let mut rx = hub.subscribe();
      loop {
        match rx.recv().await {
          Ok(ev) => {
            if tx.send(ev).is_err() {
              break;
            }
            w();
          }
          Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
          Err(_) => break,
        }
      }
    });
    // States change with time too ("working" becomes "idle" when output
    // stops), and the cursor blinks.
    self.rt.spawn(async move {
      let mut tick = tokio::time::interval(Duration::from_millis(265));
      loop {
        tick.tick().await;
        waker();
      }
    });
  }

  pub fn active_focus(&self) -> Option<String> {
    self.ui.active_ws().and_then(|w| w.focus.clone())
  }

  pub fn focused_term(&self) -> Option<&Term> {
    self.terms.get(&self.active_focus()?)
  }

  /// Starts the first pane, sized to fill the stage.
  fn start_first(&mut self) {
    let Some(argv) = self.first.take() else { return };
    if self.hub.workspace_count() == 0 {
      if let Err(e) = self.hub.new_workspace(None, None, NewPane { argv, focus: true, proxy: true, ..Default::default() }, true) {
        self.hub.notify(None, "could not start the first pane", &format!("{e:#}"));
      }
    }
    self.ui_at = -1.0;
  }

  /// The stage (where panes go) is `w` × `h` points: a pane filling it is
  /// the size new panes start at.
  pub fn stage_laid_out(&mut self, w: f32, h: f32) {
    let (rows, cols) = self.metrics.fit(w - view::TERM_PAD_X, h - view::PANE_HEAD - view::TERM_PAD_Y);
    if (rows, cols) != self.stage_size {
      self.stage_size = (rows, cols);
      self.hub.set_gui_size(rows, cols);
    }
    if self.first.is_some() {
      self.start_first();
      self.wake();
    }
  }

  /// A pane's terminal area is `w` × `h` points.
  pub fn term_laid_out(&mut self, id: &str, w: f32, h: f32) {
    let (rows, cols) = self.metrics.fit(w - view::TERM_PAD_X, h - view::TERM_PAD_Y);
    let Some(t) = self.terms.get_mut(id) else { return };
    if t.size != (rows, cols) {
      t.size = (rows, cols);
      if let Some(p) = self.hub.pane(id) {
        p.resize(rows, cols);
        let (rows, cols) = p.size();
        t.emu.lock().unwrap().resize(rows, cols);
      }
      t.dirty.store(true, Ordering::Relaxed);
      self.wake();
    }
  }

  fn watch(&self, id: &str) -> Option<Term> {
    let pane = self.hub.pane(id)?;
    let size = pane.size();
    let dirty = Arc::new(AtomicBool::new(true));
    let emu = Arc::new(Mutex::new(Emu::new(size.0, size.1)));
    let (d, e, w) = (dirty.clone(), emu.clone(), self.waker.clone());
    let task = self.rt.spawn(async move {
      // Once per burst: the next frame reads everything.
      let wake = || {
        if !d.swap(true, Ordering::AcqRel) {
          if let Some(w) = &w {
            w();
          }
        }
      };
      loop {
        // From the start (or the pane's screen, past its replay log), into
        // a fresh emulator at the size the window last gave it.
        let (replay, mut rx) = pane.attach();
        {
          let mut e = e.lock().unwrap();
          let (rows, cols) = e.size();
          *e = Emu::new(rows, cols);
          e.feed(&replay);
        }
        wake();
        loop {
          let deadline = e.lock().unwrap().sync_deadline();
          let got = match deadline {
            Some(t) => tokio::time::timeout_at(tokio::time::Instant::from_std(t), rx.recv()).await.ok(),
            None => Some(rx.recv().await),
          };
          match got {
            // A synchronized update that never ended: draw it now.
            None => e.lock().unwrap().end_sync(),
            Some(Ok(b)) => e.lock().unwrap().feed(&b),
            Some(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => break,
            Some(Err(_)) => return,
          }
          wake();
        }
      }
    });
    Some(Term { snap: Snapshot::default(), offset: 0, sel: None, size, wheel: 0.0, rows: Default::default(), dirty, emu, task })
  }

  /// Re-reads the hub's snapshot; true when anything changed.
  fn refresh_ui(&mut self) -> bool {
    let v = self.hub.ui_state();
    let s = v.to_string();
    if s == self.ui_json {
      return false;
    }
    self.ui_json = s;
    self.ui = serde_json::from_value(v).unwrap_or_default();
    if let Some((ws, path, r)) = self.drag_ratio.clone() {
      let layout = self.ui.workspaces.iter_mut().find(|x| x.id == ws).and_then(|x| x.layout.as_mut());
      match layout {
        Some(l) if self.now < self.drag_until && l.ratio_at(&path).is_some_and(|h| (h - r).abs() > 1e-3) => l.set_ratio(&path, r),
        _ => self.drag_ratio = None,
      }
    }
    let live: Vec<String> = self.ui.workspaces.iter().flat_map(|w| w.panes.iter().map(|p| p.id.clone())).collect();
    self.terms.retain(|id, _| live.contains(id));
    for id in live {
      if !self.terms.contains_key(&id) {
        if let Some(t) = self.watch(&id) {
          self.terms.insert(id, t);
        }
      }
    }
    if self.zoomed && self.active_focus().is_none() {
      self.zoomed = false;
    }
    self.sync_focus();
    true
  }

  /// Focus in/out reports when keyboard focus moves between panes or the
  /// window gains or loses focus.
  fn sync_focus(&mut self) {
    let now = if self.window_focused && self.palette.is_none() && !self.usage { self.active_focus() } else { None };
    if now == self.focus_pane {
      return;
    }
    for (id, on) in [(self.focus_pane.clone(), false), (now.clone(), true)] {
      if let Some(id) = id {
        if let (Some(t), Some(p)) = (self.terms.get(&id), self.hub.pane(&id)) {
          if t.emu.lock().unwrap().focus_reports() {
            let _ = p.write_input(input::focus_report(on));
          }
        }
      }
    }
    self.focus_pane = now;
  }

  fn snapshot_dirty(&mut self) -> bool {
    let mut changed = false;
    for (id, t) in self.terms.iter_mut() {
      if !t.dirty.swap(false, Ordering::AcqRel) {
        continue;
      }
      let Some(p) = self.hub.pane(id) else { continue };
      let snap = {
        let mut e = t.emu.lock().unwrap();
        // Follow the pane if something else resized it.
        let (rows, cols) = p.size();
        if (rows, cols) != e.size() && rows > 0 && cols > 0 {
          e.resize(rows, cols);
        }
        e.snapshot(t.offset, &self.pal)
      };
      t.offset = snap.offset;
      if snap != t.snap {
        t.snap = snap;
        changed = true;
      }
      t.rows.update(&t.snap, &self.metrics);
    }
    changed
  }

  fn mark_all_dirty(&self) {
    for t in self.terms.values() {
      t.dirty.store(true, Ordering::Relaxed);
    }
  }

  fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    let blink = |t: f64| (t / 0.53) as u64 % 2;
    if blink(now) != blink(self.now) {
      changed = self.focused_term().is_some_and(|t| t.snap.cursor.is_some_and(|c| c.blink));
    }
    self.now = now;
    let scale = tx.scale();
    if scale != self.scale {
      self.scale = scale;
      self.set_font_size(self.font_size);
      changed = true;
    }
    while let Ok(ev) = self.events.try_recv() {
      if ev["type"] == "app.raise" {
        // `ymux` was started again: this window comes forward rather than a second app.
        rune_notify::bring_to_front();
        tx.focus_window("main");
        changed = true;
        continue;
      }
      if ev["type"] == "notification.click" {
        // A desktop notification clicked: the window comes forward on its pane.
        rune_notify::bring_to_front();
        if let Some(p) = ev["pane"].as_str() {
          self.focus_pane(p);
        }
        changed = true;
        continue;
      }
      changed |= self.on_event(&ev);
    }
    // The hub's snapshot: at once after an action (ui_at < 0), every quarter second for states
    // that change with time, and when the hub says something changed, but at most every
    // UI_MIN_GAP: output marks the hub dirty on every write, and an agent streaming into a
    // pane would otherwise rebuild it every frame.
    let since = now - self.ui_at;
    let hub_dirty = self.hub.dirty.load(Ordering::Relaxed);
    if self.ui_at < 0.0 || since > 0.25 || (hub_dirty && since >= UI_MIN_GAP) {
      self.hub.dirty.store(false, Ordering::Relaxed);
      self.ui_at = now;
      changed |= self.refresh_ui();
    } else if hub_dirty {
      tx.wake_after(Duration::from_secs_f64((UI_MIN_GAP - since).max(0.005)));
    }
    // The pane the person is looking at has been seen: an agent that finishes (or pings) while
    // it is in front of them doesn't stay marked "Needs you", as the terminal UI does it.
    if self.window_focused && self.onboard.is_none() {
      if let Some(id) = self.active_focus().filter(|id| self.ui.pane(id).is_some_and(|p| p.attention)) {
        self.hub.mark_seen(&id);
        self.ui_at = now;
        changed |= self.refresh_ui();
      }
    }
    // Headless runs and windows that never lay out still get a first pane.
    if self.first.is_some() && now > 3.0 {
      self.start_first();
    }
    // Terminals: at once while the person is at the keys, else paced (STREAM_GAP).
    let since = now - self.snap_at;
    if now - self.input_at < INPUT_HOT || since >= STREAM_GAP {
      if self.snapshot_dirty() {
        self.snap_at = now;
        changed = true;
      }
    } else if self.terms.values().any(|t| t.dirty.load(Ordering::Relaxed)) {
      tx.wake_after(Duration::from_secs_f64((STREAM_GAP - since).max(0.002)));
    }
    if self.usage {
      changed |= self.refresh_history(false);
    }
    let title = self.ui.active_ws().map(|w| format!("{} · YMUX", w.name)).unwrap_or_else(|| "YMUX".into());
    if title != self.title {
      tx.set_title(title.clone());
      self.title = title;
    }
    // The walkthrough moves on by itself while it plays.
    changed |= self.onboard_tick();
    if self.placement_changed.is_some_and(|t| now - t > 1.0) {
      self.placement_changed = None;
      self.save_prefs();
    }
    let before = self.toasts.len();
    self.toasts.retain(|t| t.until > now);
    changed | (self.toasts.len() != before)
  }

  pub fn toast(&mut self, title: impl Into<String>, body: impl Into<String>, pane: Option<String>, err: bool) {
    let id = self.next_toast;
    self.next_toast += 1;
    self.toasts.insert(0, Toast { id, title: title.into(), body: body.into(), pane, err, until: self.now + 5.0 });
    self.toasts.truncate(3);
  }

  fn on_event(&mut self, ev: &Value) -> bool {
    match ev["type"].as_str() {
      Some("notification") => {
        let n = &ev["notification"];
        let pane = n["pane"].as_str().map(str::to_string);
        let (title, body) = (n["title"].as_str().unwrap_or(""), n["body"].as_str().unwrap_or(""));
        if !self.window_focused {
          self.notifier.post(title, body, pane.as_deref());
        }
        self.toast(title, body, pane, false);
        true
      }
      Some("ui.error") => {
        self.toast("Couldn't do that", ev["message"].as_str().unwrap_or(""), None, true);
        true
      }
      Some("cache.warning") => {
        self.toast("Prompt cache miss", ev["message"].as_str().unwrap_or(""), ev["pane"].as_str().map(str::to_string), true);
        true
      }
      _ => false,
    }
  }

  pub fn set_font_size(&mut self, size: f32) {
    let size = size.clamp(theme::FONT_MIN, theme::FONT_MAX);
    let size_changed = size != self.font_size;
    self.font_size = size;
    let adv = rune::text::advance("0000000000", theme::mono_font(size, 400.0)) / 10.0;
    let adv = if adv > 0.0 { adv } else { size * term_view::ADVANCE_EM };
    self.metrics = Metrics::new(size, if self.scale > 0.0 { self.scale } else { 1.0 }, adv);
    self.mark_all_dirty();
    if size_changed {
      self.save_prefs();
      self.toast("Terminal text", format!("{size}px  ·  {} 0 resets", if MAC { "Cmd" } else { "Ctrl" }), None, false);
    }
  }

  pub fn set_dark(&mut self, dark: bool) {
    self.dark = dark;
    self.pal = theme::term(dark);
    // Programs started from now on (and any that ask again) pick colours for this theme.
    crate::pane::set_reported_colors(self.pal.fg, self.pal.bg);
    self.mark_all_dirty();
    self.save_prefs();
  }

  // ----- actions (the web UI's) -----

  pub fn call(&mut self, method: &str, params: Value) {
    self.call_inner(method, params, None);
  }

  /// `call`, then a toast saying it worked.
  pub fn call_then(&mut self, method: &str, params: Value, done: (&str, &str)) {
    self.call_inner(method, params, Some((done.0.to_string(), done.1.to_string())));
  }

  fn call_inner(&mut self, method: &str, params: Value, done: Option<(String, String)>) {
    let hub = self.hub.clone();
    let tx = self.events_tx.clone();
    let w = self.waker.clone();
    let method = method.to_string();
    self.rt.spawn(async move {
      match hub.call(&method, &params, None).await {
        Err(e) => {
          let _ = tx.send(serde_json::json!({"type": "ui.error", "message": format!("{e:#}")}));
        }
        Ok(_) => {
          if let Some((title, body)) = done {
            let _ = tx.send(serde_json::json!({"type": "notification", "notification": {"title": title, "body": body}}));
          }
        }
      }
      if let Some(w) = w {
        w();
      }
    });
  }

  pub fn new_pane(&mut self, cmd: Vec<String>, target: Option<String>, split: Option<Split>, workspace: Option<String>) {
    let tgt = target.or_else(|| if workspace.is_none() { self.active_focus().filter(|f| !f.starts_with('b')) } else { None });
    let cwd = tgt.as_deref().and_then(|t| self.ui.pane(t)).map(|p| p.cwd.clone());
    self.zoomed = false;
    let split = split.map(|s| if s == Split::Right { "right" } else { "down" });
    self.call("pane.new", serde_json::json!({"cmd": cmd, "target": tgt, "split": split, "workspace": workspace, "cwd": cwd, "focus": true}));
  }

  pub fn new_workspace(&mut self) {
    let cwd = self.active_focus().and_then(|f| self.ui.pane(&f).map(|p| p.cwd.clone()));
    self.call("workspace.new", serde_json::json!({"cmd": [], "cwd": cwd, "select": true}));
  }

  pub fn focus_pane(&mut self, id: &str) {
    if self.active_focus().as_deref() != Some(id) {
      // Show it at once; the hub's snapshot follows.
      if let Some(w) = self.ui.workspaces.iter_mut().find(|w| w.panes.iter().any(|p| p.id == id) || w.browsers.iter().any(|b| b.id == id)) {
        w.focus = Some(id.to_string());
        self.ui.active = Some(w.id.clone());
      }
      let _ = self.hub.focus(id);
      self.sync_focus();
    }
  }

  pub fn close_pane(&mut self, id: &str) {
    self.call("pane.close", serde_json::json!({"pane": id}));
  }

  pub fn jump_to_attention(&mut self) {
    let id = self.ui.workspaces.iter().flat_map(|w| &w.panes).find(|p| p.attention).map(|p| p.id.clone());
    match id {
      Some(id) => self.focus_pane(&id),
      None => self.toast("Nothing needs you", "No pane is waiting on you right now.", None, false),
    }
  }

  /// Focus the nearest pane on screen in `dir`, as the web UI did.
  pub fn move_focus(&mut self, dir: crate::layout::Dir) {
    use crate::layout::Dir;
    let Some(cur) = self.active_focus() else { return };
    let Some(&[x, y, w, h]) = self.pane_rects.get(&cur) else { return };
    let visible: Vec<String> = self.ui.active_ws().and_then(|w| w.layout.as_ref()).map(|l| l.panes()).unwrap_or_default();
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let best = visible
      .iter()
      .filter(|id| **id != cur)
      .filter_map(|id| self.pane_rects.get(id).map(|r| (id, *r)))
      .filter(|(_, [ox, oy, ow, oh])| match dir {
        Dir::Left => ox + ow <= x + 2.0,
        Dir::Right => *ox >= x + w - 2.0,
        Dir::Up => oy + oh <= y + 2.0,
        Dir::Down => *oy >= y + h - 2.0,
      })
      .map(|(id, [ox, oy, ow, oh])| (id.clone(), (ox + ow / 2.0 - cx).abs() + (oy + oh / 2.0 - cy).abs()))
      .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, _)) = best {
      self.focus_pane(&id);
    }
  }

  /// Dragging the divider of split `path` in workspace `ws`.
  pub fn divider_drag(&mut self, ws: &str, path: &str, right: bool, d: &mut rune::Drag) {
    let key = format!("{ws}/{path}");
    let Some(&[_, _, w, h]) = self.split_rects.get(&key) else { return };
    let cur = self.ui.workspaces.iter().find(|x| x.id == ws).and_then(|x| x.layout.as_ref()).and_then(|l| l.ratio_at(path)).unwrap_or(0.5);
    if d.phase == rune::Phase::Down {
      d.data = cur;
    }
    let (travel, span) = if right { (d.dx, w) } else { (d.dy, h) };
    let ratio = (d.data + travel / span.max(1.0)).clamp(0.08, 0.92);
    if let Some(l) = self.ui.workspaces.iter_mut().find(|x| x.id == ws).and_then(|x| x.layout.as_mut()) {
      l.set_ratio(path, ratio);
    }
    // Held over the hub's snapshot until it has the new ratio (or a second).
    self.drag_ratio = Some((ws.to_string(), path.to_string(), ratio));
    self.drag_until = if d.phase == rune::Phase::Up { self.now + 1.0 } else { f64::MAX };
    if d.phase == rune::Phase::Up {
      self.call("layout.ratio", serde_json::json!({"workspace": ws, "path": path, "ratio": ratio}));
    }
  }

  pub fn toast_click(&mut self, id: u64) {
    let pane = self.toasts.iter().find(|t| t.id == id).and_then(|t| t.pane.clone());
    self.toasts.retain(|t| t.id != id);
    if let Some(p) = pane {
      self.focus_pane(&p);
    }
  }

  pub fn select_workspace(&mut self, id: &str) {
    let _ = self.hub.select_workspace(id);
    self.ui.active = Some(id.to_string());
    self.ui_at = -1.0;
  }

  pub fn open_browser(&mut self, url: &str, tx: &mut Tx) {
    let url = if url.contains("://") { url.to_string() } else { format!("http://{url}") };
    // No webview in Rune yet: open it in the system browser, and keep a
    // browser pane so agents' `browser.open` still shows up.
    let _ = tx.open_url(&url);
    let focus = self.active_focus();
    self.call("browser.open", serde_json::json!({"url": url, "target": focus, "split": "right", "focus": false}));
  }

  pub fn toggle_sidebar(&mut self) {
    self.sidebar = !self.sidebar;
    self.save_prefs();
  }

  // ----- terminal input -----

  /// Bytes typed by the person into the focused pane.
  fn type_bytes(&mut self, bytes: &[u8]) {
    let Some(id) = self.active_focus() else { return };
    let Some(p) = self.hub.pane(&id) else { return };
    p.meta.lock().unwrap().last_human = Some(std::time::Instant::now());
    let _ = p.write_input(bytes);
    if let Some(t) = self.terms.get_mut(&id) {
      t.sel = None;
      if t.offset != 0 {
        t.offset = 0;
        t.dirty.store(true, Ordering::Relaxed);
      }
    }
  }

  pub fn paste(&mut self, text: &str) {
    self.input_at = self.now;
    let Some(id) = self.active_focus() else { return };
    if text.is_empty() {
      return;
    }
    if let Some(p) = self.hub.pane(&id) {
      p.meta.lock().unwrap().last_human = Some(std::time::Instant::now());
      let _ = p.paste(text);
    }
    if let Some(t) = self.terms.get_mut(&id) {
      t.offset = 0;
      t.dirty.store(true, Ordering::Relaxed);
    }
  }

  fn copy_selection(&mut self, tx: &mut Tx) -> bool {
    let Some(t) = self.focused_term() else { return false };
    let Some(sel) = t.sel.filter(|s| !s.is_empty()) else { return false };
    tx.copy(sel.text(&t.snap));
    if let Some(t) = self.active_focus().and_then(|id| self.terms.get_mut(&id)) {
      t.sel = None;
    }
    true
  }

  pub fn run_shortcut(&mut self, sc: Shortcut, tx: &mut Tx) {
    match sc {
      Shortcut::Palette => self.open_palette(false),
      Shortcut::Agents => self.open_palette(true),
      Shortcut::FontBigger => self.set_font_size(self.font_size + 1.0),
      Shortcut::FontSmaller => self.set_font_size(self.font_size - 1.0),
      Shortcut::FontReset => self.set_font_size(theme::FONT_DEFAULT),
      Shortcut::SplitRight => self.new_pane(vec![], None, Some(Split::Right), None),
      Shortcut::SplitDown => self.new_pane(vec![], None, Some(Split::Down), None),
      Shortcut::NewWorkspace => self.new_workspace(),
      Shortcut::Browser => self.ask(view::palette::Ask::Url),
      Shortcut::ClosePane => {
        if let Some(f) = self.active_focus() {
          self.close_pane(&f);
        }
      }
      Shortcut::JumpToAttention => self.jump_to_attention(),
      Shortcut::ToggleSidebar => self.toggle_sidebar(),
      Shortcut::Zoom => self.zoomed = !self.zoomed,
      Shortcut::ToggleTheme => self.set_dark(!self.dark),
      Shortcut::Workspace(n) => {
        if let Some(w) = self.ui.workspaces.get(n as usize - 1).map(|w| w.id.clone()) {
          self.select_workspace(&w);
        }
      }
      Shortcut::Focus(d) => self.move_focus(d),
      Shortcut::Copy => {
        self.copy_selection(tx);
      }
      Shortcut::Paste => tx.read_clipboard(|s: &mut Gui, c, _| s.paste(c.text())),
    }
  }

  pub fn open_usage(&mut self) {
    self.palette = None;
    self.usage = true;
    self.history = None;
    self.sync_focus();
  }

  pub fn set_usage_period(&mut self, p: model::Period) {
    self.usage_period = p;
    self.refresh_history(true);
  }

  /// Reads the history for the dialog's period: now when `force`, else
  /// every 2 s while it is open (other sessions write to it too).
  fn refresh_history(&mut self, force: bool) -> bool {
    let Some(days) = self.usage_period.days() else { return false };
    let fresh = self.history.as_ref().is_some_and(|(p, _, at)| *p == self.usage_period && self.now - at < 2.0);
    if fresh && !force {
      return false;
    }
    let rep = self.hub.history.report(days);
    let changed = self.history.as_ref().is_none_or(|(p, r, _)| *p != self.usage_period || *r != rep);
    self.history = Some((self.usage_period, rep, self.now));
    changed
  }

  pub fn open_palette(&mut self, agents: bool) {
    self.usage = false;
    self.palette = Some(view::palette::Palette::new(agents, ""));
    self.sync_focus();
  }

  /// The palette asking for a command, a URL, a name or a confirmation.
  pub fn ask(&mut self, ask: view::palette::Ask) {
    use view::palette::Ask;
    let focus = self.active_focus();
    let (ask, value) = match ask {
      Ask::RenamePane(_) => {
        let Some(p) = focus.as_deref().and_then(|f| self.ui.pane(f)) else { return };
        (Ask::RenamePane(p.id.clone()), model::pane_name(p))
      }
      // A workspace by id (a double-clicked row), else the one shown.
      Ask::RenameWorkspace(id) => {
        let w = if id.is_empty() { self.ui.active_ws() } else { self.ui.workspaces.iter().find(|w| w.id == id) };
        let Some(w) = w else { return };
        (Ask::RenameWorkspace(w.id.clone()), w.name.clone())
      }
      Ask::Url => (Ask::Url, "http://localhost:3000".to_string()),
      a => (a, String::new()),
    };
    self.usage = false;
    self.palette = Some(view::palette::Palette::ask(ask, &value));
    self.sync_focus();
  }

  pub fn close_overlays(&mut self) {
    self.palette = None;
    self.usage = false;
    self.refocus();
  }

  /// Keyboard focus back on the terminal (and its focus-in report).
  pub fn refocus(&mut self) {
    self.sync_focus();
  }

  pub fn run_action(&mut self, a: view::palette::Action, tx: &mut Tx) {
    use view::palette::{Action, Ask};
    match a {
      Action::NewPane(cmd, split) => self.new_pane(cmd, None, Some(split), None),
      Action::NewWorkspace => self.new_workspace(),
      Action::OpenUrl(u) => self.open_browser(&u, tx),
      Action::Ask(k) => self.ask(k),
      Action::Jump => self.jump_to_attention(),
      Action::Usage => self.open_usage(),
      Action::Walkthrough => self.open_walkthrough(),
      Action::Welcome => self.open_welcome(),
      Action::Zoom => self.zoomed = !self.zoomed,
      Action::ClosePane => {
        if let Some(f) = self.active_focus() {
          self.close_pane(&f);
        }
      }
      Action::ToggleSidebar => self.toggle_sidebar(),
      Action::Theme => self.set_dark(!self.dark),
      Action::FontBigger => self.set_font_size(self.font_size + 1.0),
      Action::FontSmaller => self.set_font_size(self.font_size - 1.0),
      Action::FontReset => self.set_font_size(theme::FONT_DEFAULT),
      Action::Cache(params, done) => self.call_then("cache.config", params, ("Prompt cache", done)),
      Action::Rename(Ask::RenamePane(id), name) => self.call("pane.rename", serde_json::json!({"pane": id, "name": name})),
      Action::Rename(Ask::RenameWorkspace(id), name) => self.call("workspace.rename", serde_json::json!({"workspace": id, "name": name})),
      Action::Rename(..) | Action::Cancel => {}
      Action::Quit => tx.quit(),
    }
    self.refocus();
  }

  fn on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
    self.input_at = self.now;
    if self.onboard.is_some() {
      return self.onboard_key(ev);
    }
    if self.palette.is_some() || self.usage {
      return view::overlay_key(self, ev, tx);
    }
    let has_sel = self.focused_term().is_some_and(|t| t.sel.is_some_and(|s| !s.is_empty()));
    if let Some(sc) = input::shortcut(ev, MAC, has_sel) {
      self.run_shortcut(sc, tx);
      return true;
    }
    let Some(t) = self.focused_term() else { return false };
    let app_cursor = t.snap.app_cursor;
    match input::encode(ev, app_cursor, MAC) {
      Some(bytes) => {
        self.type_bytes(&bytes);
        true
      }
      None => false,
    }
  }

  /// Pointer presses and drags on a pane's terminal: focus, then select
  /// (a double click selects a word, a triple click the line).
  /// A press or drag on a pane's grid. A program that asked for mouse
  /// reports gets them, unless Shift is held (Shift selects, as in
  /// xterm.js); otherwise the drag selects, by words on a double click and
  /// lines on a triple. `Drag::data` holds `-(1 + cell)` for a reported
  /// gesture, so motion is reported once per cell.
  pub fn term_drag(&mut self, id: &str, d: &mut rune::Drag) {
    self.input_at = self.now;
    let m = self.metrics;
    if d.phase == rune::Phase::Down {
      self.focus_pane(id);
    }
    let Some(t) = self.terms.get_mut(id) else { return };
    let (rows, cols) = (t.snap.rows, t.snap.cols);
    let at = m.cell_at(d.x - view::TERM_PAD_L, d.y - view::TERM_PAD_T, rows, cols);
    let mods = d.press_mods();
    let cell = 1.0 + (at.0 as u32 * 4096 + at.1 as u32) as f32;
    let reporting = match d.phase {
      rune::Phase::Down => t.snap.mouse && !mods.shift,
      _ => d.data < 0.0,
    };
    if reporting {
      let snap = &t.snap;
      let act = match d.phase {
        rune::Phase::Down => Some(input::MouseAct::Press),
        rune::Phase::Move if snap.mouse_motion && -d.data != cell => Some(input::MouseAct::Motion),
        rune::Phase::Up if snap.mouse_release => Some(input::MouseAct::Release),
        _ => None,
      };
      d.data = -cell;
      if d.phase == rune::Phase::Down {
        t.sel = None;
        t.dirty.store(true, Ordering::Relaxed);
      }
      if let (Some(a), Some(p)) = (act, self.hub.pane(id)) {
        let _ = p.write_input(&input::mouse_button(a, at.0, at.1, snap.mouse_sgr, mods));
      }
      return;
    }
    match d.phase {
      rune::Phase::Down => {
        d.data = 0.0;
        t.sel = match d.clicks {
          2 => {
            let (a, b) = t.snap.lines.get(at.0 as usize).map(|l| grid::word_at(l, at.1)).unwrap_or((at.1, at.1));
            Some(Selection { anchor: (at.0, a), head: (at.0, b) })
          }
          n if n >= 3 => Some(Selection { anchor: (at.0, 0), head: (at.0, cols.saturating_sub(1)) }),
          _ => Some(Selection { anchor: at, head: at }),
        };
      }
      rune::Phase::Move => {
        if let Some(s) = t.sel.as_mut() {
          s.head = at;
        }
      }
      rune::Phase::Up => {}
    }
  }

  /// Ctrl + wheel: a step per notch; precise deltas (trackpads, and pinches on Windows) gather
  /// [`input::FONT_WHEEL_STEP`] points a step, and steps come at most every
  /// [`input::FONT_WHEEL_GAP`], so one gesture can't race the text to its largest size.
  pub fn wheel_font(&mut self, dy: f32, precise: bool) {
    let steps = input::font_wheel_steps(&mut self.font_wheel, dy, precise, self.now - self.font_wheel_at);
    if steps != 0 {
      self.font_wheel_at = self.now;
      self.set_font_size(self.font_size + steps as f32);
    }
  }

  /// Mouse wheel over a pane: scrollback, or arrow keys / wheel reports for
  /// full-screen programs (as xterm.js).
  pub fn wheel(&mut self, id: &str, dy: f32, row: u16, col: u16) {
    self.input_at = self.now;
    let ch = self.metrics.cell_h;
    let Some(t) = self.terms.get_mut(id) else { return };
    t.wheel += dy / ch;
    let lines = t.wheel.trunc() as i32;
    if lines == 0 {
      return;
    }
    t.wheel -= lines as f32;
    let up = lines > 0;
    let n = lines.unsigned_abs() as usize;
    let snap = &t.snap;
    let send: Option<Vec<u8>> = if snap.mouse {
      Some((0..n).flat_map(|_| input::mouse_wheel(up, row, col, snap.mouse_sgr)).collect())
    } else if snap.alt_screen {
      let k: &[u8] = match (up, snap.app_cursor) {
        (true, true) => b"\x1bOA",
        (true, false) => b"\x1b[A",
        (false, true) => b"\x1bOB",
        (false, false) => b"\x1b[B",
      };
      Some(k.repeat(n))
    } else {
      let max = snap.scrollback_len;
      t.offset = if up { (t.offset + n).min(max) } else { t.offset.saturating_sub(n) };
      t.dirty.store(true, Ordering::Relaxed);
      None
    };
    if let (Some(b), Some(p)) = (send, self.hub.pane(id)) {
      let _ = p.write_input(&b);
    }
  }
}

/// Double-clicking ymux.exe gives it a console window of its own. The app
/// does not need it, so it lets go of it (a console shared with a shell is
/// kept).
#[cfg(windows)]
fn hide_own_console() {
  use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
  let mut list = [0u32; 4];
  let n = unsafe { GetConsoleProcessList(list.as_mut_ptr(), list.len() as u32) };
  if n == 1 {
    unsafe {
      FreeConsole();
    }
  }
}

#[cfg(not(windows))]
fn hide_own_console() {}

/// Runs the window until it closes, then stops every pane.
pub fn run(server: &ServerOptions, first: Vec<String>) -> Result<()> {
  let running = crate::server::start(server)?;
  let hub = running.hub.clone();
  let rt = running.runtime.handle().clone();
  println!("{}", serde_json::json!({"ymux": "app", "socket": server.socket, "proxy_url": hub.cfg.proxy_url}));
  hide_own_console();
  notify::register(&hub.cfg.data_dir);
  rune::text::add_font(theme::GEIST_MONO.to_vec());
  // The window's icon: title bar, taskbar and Alt+Tab on Windows, the Dock on macOS, the window
  // switcher on Linux. Without it Windows shows a blank one.
  if let Err(e) = rune::set_app_icon(APP_ICON.to_vec()) {
    eprintln!("ymux: no window icon: {e}");
  }
  let saved = window::placement_from(&load_prefs()["window"]);
  let mut spec = AppSpec::new("YMUX", window::DEFAULT_SIZE, || unreachable!(), view::root);
  spec.min_size = Some(window::MIN_SIZE);
  spec.families = ("Inter", "Geist Mono");
  spec.setup = Some(|s: &mut Gui, w| s.setup(w));
  spec.poll = Some(|s: &mut Gui, t, tx| s.poll(t, tx));
  // Rune's own flags (`--snap`, `--tree`, ...) come from YMUX_RUNE_ARGS: the
  // command line is ymux's.
  let rune_args: Vec<String> = std::env::var("YMUX_RUNE_ARGS").map(|v| v.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
  let h = hub.clone();
  let app = App::new(spec).args(rune_args).init(move || Gui::new(h, rt, first));
  // Where it was left, else centred; either way no bigger than the screen.
  let app = match saved {
    Some(p) => app.window_placement(p),
    None => app.centered(),
  };
  app
    // A standard title bar on macOS too. Rune's default lays the view under a transparent one,
    // where the traffic lights would cover the sidebar's logo and only a bare strip at the top
    // would move the window. Windows and Linux keep their native frame either way.
    .chrome(rune::Chrome { full_size_content: false, ..rune::Chrome::DEFAULT })
    // A panic in the window's code shows Rune's Reload screen instead of ending the process,
    // which would take every pane's program with it.
    .recover_panics(true)
    .on_window(window::fit_to_display)
    .on_placement(|s: &mut Gui, p, _| {
      s.placement_moved(p);
      false
    })
    .on_quit(|s: &mut Gui, _| {
      if s.placement_changed.take().is_some() {
        s.save_prefs();
      }
    })
    .on_key_capture(|s: &mut Gui, ev, tx| s.on_key(ev, tx))
    .on_focus(|s: &mut Gui, focused, _| {
      s.window_focused = focused;
      s.sync_focus();
    })
    .run();
  for (_, _, _, panes) in hub.sidebar() {
    for p in panes {
      p.kill();
    }
  }
  running.runtime.shutdown_timeout(Duration::from_millis(300));
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn blown_up_text_from_old_versions_resets_once() {
    let size = |v: Value| saved_font_size(&v);
    assert_eq!(size(serde_json::json!({"font_size": 24.0})), theme::FONT_DEFAULT, "an old pinch");
    assert_eq!(size(serde_json::json!({"font_size": 15.0})), 15.0, "a small change is kept");
    assert_eq!(size(serde_json::json!({"version": 2, "font_size": 24.0})), 24.0, "chosen since");
    assert_eq!(size(serde_json::json!({"version": 2, "font_size": 400.0})), theme::FONT_MAX);
    assert_eq!(size(Value::Null), theme::FONT_DEFAULT);
  }
}
