//! The terminal UI: a sidebar of workspaces and agents (with attention
//! rings), the active workspace's split panes, and a status line.
//!
//! Keys go to the focused pane, except after the prefix (Ctrl-b by default):
//!
//! ```text
//! | %  split right       - "  split down        a  new agent pane (claude)
//! c    new workspace     n p  next/prev ws      1-9  go to workspace
//! arrows / hjkl  move    H J K L  resize        z  zoom
//! u    jump to the pane that needs you          [  scroll mode
//! r    rename pane       R  rename workspace    x  close pane
//! b    toggle sidebar    ?  help                q  quit
//! ```

use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use crossterm::execute;
use ratatui::layout::{Position, Rect as TRect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::cache::usage::human;
use crate::hub::{Hub, NewPane, refresh_branch};
use crate::layout::{Dir, Rect, Split};
use crate::pane::{Pane, State};

const SIDEBAR_W: u16 = 30;
const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

enum Modal {
  None,
  Help,
  ConfirmQuit,
  Input { prompt: String, buf: String, action: InputAction },
}

#[derive(Clone)]
enum InputAction {
  RenamePane(String),
  RenameWorkspace(String),
  NewAgent { split: Split },
}

pub struct Tui {
  hub: Arc<Hub>,
  prefix: KeyEvent,
  prefix_pending: bool,
  modal: Modal,
  sidebar: bool,
  scroll: HashMap<String, usize>,
  scroll_mode: bool,
  started: Instant,
  /// Sidebar rows that select a pane: (y, pane id).
  sidebar_hits: Vec<(u16, String)>,
  quit: bool,
  session: String,
}

pub fn parse_prefix(s: &str) -> KeyEvent {
  let lower = s.to_ascii_lowercase();
  let c = lower.strip_prefix("c-").or_else(|| lower.strip_prefix("ctrl-")).and_then(|r| r.chars().next()).unwrap_or('b');
  KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn to_color(c: vt100::Color) -> Color {
  match c {
    vt100::Color::Default => Color::Reset,
    vt100::Color::Idx(i) => Color::Indexed(i),
    vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
  }
}

fn pill_color(name: Option<&str>) -> Color {
  match name.unwrap_or("") {
    "red" => Color::Red,
    "green" => Color::Green,
    "yellow" => Color::Yellow,
    "blue" => Color::Blue,
    "magenta" | "purple" => Color::Magenta,
    "cyan" => Color::Cyan,
    "gray" | "grey" => Color::DarkGray,
    s if s.starts_with('#') && s.len() == 7 => {
      let h = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(128);
      Color::Rgb(h(1), h(3), h(5))
    }
    _ => Color::Cyan,
  }
}

impl Tui {
  pub fn new(hub: Arc<Hub>, prefix: &str, session: &str) -> Tui {
    Tui {
      hub,
      prefix: parse_prefix(prefix),
      prefix_pending: false,
      modal: Modal::None,
      sidebar: true,
      scroll: HashMap::new(),
      scroll_mode: false,
      started: Instant::now(),
      sidebar_hits: Vec::new(),
      quit: false,
      session: session.to_string(),
    }
  }

  pub fn run(mut self) -> Result<()> {
    let mut terminal = ratatui::try_init()?;
    let _ = execute!(std::io::stdout(), crossterm::event::EnableMouseCapture, crossterm::event::EnableBracketedPaste);
    let result = self.event_loop(&mut terminal);
    let _ = execute!(std::io::stdout(), crossterm::event::DisableMouseCapture, crossterm::event::DisableBracketedPaste);
    ratatui::restore();
    result
  }

  fn event_loop(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    loop {
      if self.quit || self.hub.pane_count() == 0 {
        return Ok(());
      }
      let ring: Vec<_> = std::mem::take(&mut *self.hub.ring.lock().unwrap());
      if !ring.is_empty() {
        // Let the outer terminal flash / badge the window.
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x07");
        let _ = out.flush();
      }
      let dirty = self.hub.dirty.swap(false, Ordering::Relaxed);
      if dirty || last_draw.elapsed() > Duration::from_millis(120) {
        terminal.draw(|f| self.draw(f))?;
        last_draw = Instant::now();
      }
      if event::poll(Duration::from_millis(16))? {
        // Drain everything that is ready before drawing again.
        loop {
          let ev = event::read()?;
          self.handle(ev);
          if !event::poll(Duration::from_millis(0))? {
            break;
          }
        }
        self.hub.dirty.store(true, Ordering::Relaxed);
      }
    }
  }

  // ----- input -----

  fn handle(&mut self, ev: Event) {
    match ev {
      // Windows reports key releases too; only presses (and repeats) type.
      Event::Key(k) if k.kind == KeyEventKind::Release => {}
      Event::Key(k) => self.on_key(k),
      Event::Paste(s) => {
        if let Modal::Input { buf, .. } = &mut self.modal {
          buf.push_str(&s);
        } else if let Some(p) = self.hub.focused() {
          p.meta.lock().unwrap().last_human = Some(Instant::now());
          let _ = p.paste(&s);
        }
      }
      Event::Mouse(m) => self.on_mouse(m),
      Event::Resize(..) => self.hub.dirty.store(true, Ordering::Relaxed),
      _ => {}
    }
  }

  fn on_key(&mut self, k: KeyEvent) {
    match &mut self.modal {
      Modal::None => {}
      Modal::Help => {
        self.modal = Modal::None;
        return;
      }
      Modal::ConfirmQuit => {
        if matches!(k.code, KeyCode::Char('y') | KeyCode::Char('Y')) {
          self.quit = true;
        }
        self.modal = Modal::None;
        return;
      }
      Modal::Input { buf, action, .. } => {
        match k.code {
          KeyCode::Esc => self.modal = Modal::None,
          KeyCode::Enter => {
            let (buf, action) = (buf.clone(), action.clone());
            self.modal = Modal::None;
            self.finish_input(action, buf);
          }
          KeyCode::Backspace => {
            buf.pop();
          }
          KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => buf.push(c),
          _ => {}
        }
        return;
      }
    }
    if self.scroll_mode {
      self.on_scroll_key(k);
      return;
    }
    if self.prefix_pending {
      self.prefix_pending = false;
      self.on_command(k);
      return;
    }
    if k.code == self.prefix.code && k.modifiers.contains(KeyModifiers::CONTROL) {
      self.prefix_pending = true;
      return;
    }
    if let Some(p) = self.hub.focused() {
      self.scroll.remove(&p.id);
      let app_cursor = p.term.lock().unwrap().screen().application_cursor();
      let bytes = crate::keys::encode(k, app_cursor);
      if !bytes.is_empty() {
        p.meta.lock().unwrap().last_human = Some(Instant::now());
        let _ = p.write_input(&bytes);
      }
    }
  }

  fn spawn_split(&mut self, split: Split, argv: Vec<String>) {
    let focused = self.hub.focused().map(|p| p.id.clone());
    let cwd = self.hub.focused().map(|p| p.meta.lock().unwrap().cwd.clone());
    let r = self.hub.new_pane(NewPane { target: focused, split: Some(split), argv, cwd, focus: true, proxy: true, ..Default::default() });
    if let Err(e) = r {
      self.hub.notify(None, "could not open pane", &format!("{e:#}"));
    }
  }

  fn on_command(&mut self, k: KeyEvent) {
    let focused = self.hub.focused();
    match k.code {
      KeyCode::Char(c) if c == match self.prefix.code {
        KeyCode::Char(p) => p,
        _ => 'b',
      } && k.modifiers.contains(KeyModifiers::CONTROL) =>
      {
        // Prefix twice: send it through.
        if let Some(p) = focused {
          let _ = p.write_input(&crate::keys::encode(self.prefix, false));
        }
      }
      KeyCode::Char('|') | KeyCode::Char('%') | KeyCode::Char('\\') => self.spawn_split(Split::Right, vec![]),
      KeyCode::Char('-') | KeyCode::Char('"') | KeyCode::Char('_') => self.spawn_split(Split::Down, vec![]),
      KeyCode::Char('a') => self.modal = Modal::Input { prompt: "agent command".into(), buf: "claude".into(), action: InputAction::NewAgent { split: Split::Right } },
      KeyCode::Char('c') => {
        let cwd = focused.as_ref().map(|p| p.meta.lock().unwrap().cwd.clone());
        if let Err(e) = self.hub.new_workspace(None, cwd, NewPane { proxy: true, ..Default::default() }, true) {
          self.hub.notify(None, "could not open workspace", &format!("{e:#}"));
        }
      }
      KeyCode::Char('n') => self.hub.cycle_workspace(1),
      KeyCode::Char('p') => self.hub.cycle_workspace(-1),
      KeyCode::Char(d @ '1'..='9') => {
        let i = d as usize - '1' as usize;
        if let Some((id, ..)) = self.hub.sidebar().get(i) {
          let _ = self.hub.select_workspace(id);
        }
      }
      KeyCode::Left | KeyCode::Char('h') => self.hub.move_focus(Dir::Left),
      KeyCode::Right | KeyCode::Char('l') => self.hub.move_focus(Dir::Right),
      KeyCode::Up | KeyCode::Char('k') => self.hub.move_focus(Dir::Up),
      KeyCode::Down | KeyCode::Char('j') => self.hub.move_focus(Dir::Down),
      KeyCode::Char('H') => self.hub.resize_focused(Split::Right, -0.05),
      KeyCode::Char('L') => self.hub.resize_focused(Split::Right, 0.05),
      KeyCode::Char('K') => self.hub.resize_focused(Split::Down, -0.05),
      KeyCode::Char('J') => self.hub.resize_focused(Split::Down, 0.05),
      KeyCode::Char('z') => self.hub.toggle_zoom(),
      KeyCode::Char('u') => {
        self.hub.jump_to_attention();
      }
      KeyCode::Char('[') => self.scroll_mode = true,
      KeyCode::Char('x') => {
        if let Some(p) = focused {
          let _ = self.hub.close_pane(&p.id);
        }
      }
      KeyCode::Char('r') => {
        if let Some(p) = focused {
          let cur = p.meta.lock().unwrap().name.clone().unwrap_or_default();
          self.modal = Modal::Input { prompt: format!("rename {}", p.id), buf: cur, action: InputAction::RenamePane(p.id.clone()) };
        }
      }
      KeyCode::Char('R') => {
        if let Some((id, name, ..)) = self.hub.sidebar().into_iter().find(|w| w.2) {
          self.modal = Modal::Input { prompt: format!("rename {id}"), buf: name, action: InputAction::RenameWorkspace(id) };
        }
      }
      KeyCode::Char('b') => self.sidebar = !self.sidebar,
      KeyCode::Char('?') => self.modal = Modal::Help,
      KeyCode::Char('q') | KeyCode::Char('d') => self.modal = Modal::ConfirmQuit,
      _ => {}
    }
  }

  fn finish_input(&mut self, action: InputAction, buf: String) {
    let rt = || tokio::runtime::Builder::new_current_thread().enable_all().build();
    match action {
      InputAction::RenamePane(id) => {
        if let Ok(rt) = rt() {
          let _ = rt.block_on(self.hub.call("pane.rename", &serde_json::json!({"pane": id, "name": buf}), None));
        }
      }
      InputAction::RenameWorkspace(id) => {
        if let Ok(rt) = rt() {
          let _ = rt.block_on(self.hub.call("workspace.rename", &serde_json::json!({"workspace": id, "name": buf}), None));
        }
      }
      InputAction::NewAgent { split } => {
        let argv = crate::hub::split_command(&buf);
        if !argv.is_empty() {
          self.spawn_split(split, argv);
        }
      }
    }
  }

  fn on_scroll_key(&mut self, k: KeyEvent) {
    let Some(p) = self.hub.focused() else {
      self.scroll_mode = false;
      return;
    };
    let rows = p.size().0 as usize;
    let cur = *self.scroll.get(&p.id).unwrap_or(&0);
    let next = match k.code {
      KeyCode::Up | KeyCode::Char('k') => cur + 1,
      KeyCode::Down | KeyCode::Char('j') => cur.saturating_sub(1),
      KeyCode::PageUp | KeyCode::Char('b') => cur + rows.saturating_sub(1).max(1),
      KeyCode::PageDown | KeyCode::Char('f') | KeyCode::Char(' ') => cur.saturating_sub(rows.saturating_sub(1).max(1)),
      KeyCode::Char('g') | KeyCode::Home => usize::MAX,
      KeyCode::Char('G') | KeyCode::End => 0,
      KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => {
        self.scroll_mode = false;
        0
      }
      _ => cur,
    };
    self.set_scroll(&p, next);
  }

  fn set_scroll(&mut self, p: &Pane, offset: usize) {
    let max = {
      let mut t = p.term.lock().unwrap();
      let s = t.screen_mut();
      s.set_scrollback(usize::MAX);
      let m = s.scrollback();
      s.set_scrollback(0);
      m
    };
    let v = offset.min(max);
    if v == 0 {
      self.scroll.remove(&p.id);
    } else {
      self.scroll.insert(p.id.clone(), v);
    }
  }

  fn on_mouse(&mut self, m: crossterm::event::MouseEvent) {
    let (x, y) = (m.column, m.row);
    match m.kind {
      MouseEventKind::Down(MouseButton::Left) => {
        if self.sidebar && x < SIDEBAR_W {
          if let Some((_, id)) = self.sidebar_hits.iter().find(|(row, _)| *row == y) {
            let _ = self.hub.focus(id);
          }
          return;
        }
        let (rects, _) = self.hub.visible();
        if let Some((p, _)) = rects.iter().find(|(_, r)| r.contains(x, y)) {
          let _ = self.hub.focus(&p.id);
        }
      }
      MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
        let (rects, _) = self.hub.visible();
        if let Some((p, _)) = rects.iter().find(|(_, r)| r.contains(x, y)) {
          let alt = p.term.lock().unwrap().screen().alternate_screen();
          if alt {
            // Full-screen programs scroll themselves.
            let key = if matches!(m.kind, MouseEventKind::ScrollUp) { b"\x1b[A" } else { b"\x1b[B" };
            for _ in 0..3 {
              let _ = p.write_input(key);
            }
            return;
          }
          let cur = *self.scroll.get(&p.id).unwrap_or(&0);
          let next = if matches!(m.kind, MouseEventKind::ScrollUp) { cur + 3 } else { cur.saturating_sub(3) };
          self.set_scroll(&p.clone(), next);
        }
      }
      _ => {}
    }
  }

  // ----- drawing -----

  fn draw(&mut self, f: &mut Frame) {
    let area = f.area();
    let side = if self.sidebar && area.width > SIDEBAR_W + 20 { SIDEBAR_W } else { 0 };
    let main = TRect::new(area.x + side, area.y, area.width - side, area.height.saturating_sub(1));
    self.hub.set_viewport(Rect::new(main.x, main.y, main.width, main.height));
    if side > 0 {
      self.draw_sidebar(f, TRect::new(area.x, area.y, side, area.height.saturating_sub(1)));
    }
    let (rects, focus) = self.hub.visible();
    let blink = (self.started.elapsed().as_millis() / 500) % 2 == 0;
    for (p, r) in &rects {
      let is_focus = focus.as_deref() == Some(p.id.as_str());
      if is_focus {
        self.hub.mark_seen(&p.id);
      }
      self.draw_pane(f, p, TRect::new(r.x, r.y, r.w, r.h), is_focus, blink);
    }
    self.draw_status(f, TRect::new(area.x, area.y + area.height.saturating_sub(1), area.width, 1));
    match &self.modal {
      Modal::None => {}
      Modal::Help => self.draw_help(f, area),
      Modal::ConfirmQuit => {
        let n = self.hub.pane_count();
        self.draw_box(f, area, " quit ", &format!("Quit ymux and close {n} pane(s)? y / n"));
      }
      Modal::Input { prompt, buf, .. } => {
        self.draw_box(f, area, &format!(" {prompt} "), &format!("{buf}▏"));
      }
    }
  }

  fn draw_pane(&self, f: &mut Frame, p: &Arc<Pane>, r: TRect, focused: bool, blink: bool) {
    let (title, attention, state) = {
      let mut m = p.meta.lock().unwrap();
      refresh_branch(&mut m);
      let mut t = format!(" {} {} ", p.id, m.display_name(&p.id));
      if let Some(b) = &m.branch {
        t.push_str(&format!("⎇ {b} "));
      }
      if let Some(pr) = m.progress {
        t.push_str(&format!("{pr}% "));
      }
      (t, m.attention, m.state(self.hub.cfg.quiet_ms))
    };
    let scrolled = self.scroll.get(&p.id).copied().unwrap_or(0);
    let border = if attention && !focused {
      if blink { Color::Yellow } else { Color::Rgb(120, 90, 0) }
    } else if focused {
      Color::Cyan
    } else {
      Color::DarkGray
    };
    let mut block = Block::default().borders(Borders::ALL).border_type(if focused { BorderType::Thick } else { BorderType::Rounded }).border_style(Style::default().fg(border)).title(Span::styled(title, Style::default().fg(if focused { Color::Cyan } else { Color::Gray }).add_modifier(Modifier::BOLD)));
    if state == State::Exited {
      block = block.title_bottom(Span::styled(" exited ", Style::default().fg(Color::Red)));
    } else if scrolled > 0 {
      block = block.title_bottom(Span::styled(format!(" scroll -{scrolled} (q to leave) "), Style::default().fg(Color::Yellow)));
    }
    let inner = block.inner(r);
    f.render_widget(block, r);
    let mut t = p.term.lock().unwrap();
    if scrolled > 0 {
      t.screen_mut().set_scrollback(scrolled);
    }
    let screen = t.screen();
    let buf = f.buffer_mut();
    for row in 0..inner.height {
      let mut col = 0;
      while col < inner.width {
        let (x, y) = (inner.x + col, inner.y + row);
        match screen.cell(row, col) {
          Some(cell) if cell.is_wide_continuation() => {}
          Some(cell) => {
            let mut style = Style::default().fg(to_color(cell.fgcolor())).bg(to_color(cell.bgcolor()));
            let mut m = Modifier::empty();
            if cell.bold() {
              m |= Modifier::BOLD;
            }
            if cell.dim() {
              m |= Modifier::DIM;
            }
            if cell.italic() {
              m |= Modifier::ITALIC;
            }
            if cell.underline() {
              m |= Modifier::UNDERLINED;
            }
            if cell.inverse() {
              m |= Modifier::REVERSED;
            }
            style = style.add_modifier(m);
            let sym = if cell.has_contents() { cell.contents() } else { " " };
            buf[(x, y)].set_symbol(sym).set_style(style);
            if cell.is_wide() && col + 1 < inner.width {
              buf[(x + 1, y)].reset();
              col += 1;
            }
          }
          None => {
            buf[(x, y)].set_symbol(" ");
          }
        }
        col += 1;
      }
    }
    if focused && scrolled == 0 && !screen.hide_cursor() && self.modal_is_none() {
      let (cr, cc) = screen.cursor_position();
      if cr < inner.height && cc < inner.width {
        f.set_cursor_position(Position::new(inner.x + cc, inner.y + cr));
      }
    }
    if scrolled > 0 {
      t.screen_mut().set_scrollback(0);
    }
  }

  fn modal_is_none(&self) -> bool {
    matches!(self.modal, Modal::None)
  }

  fn draw_sidebar(&mut self, f: &mut Frame, r: TRect) {
    self.sidebar_hits.clear();
    let tick = (self.started.elapsed().as_millis() / 100) as usize;
    let mut lines: Vec<Line> = vec![
      Line::from(vec![Span::styled(" ymux ", Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)), Span::styled(format!(" {}", self.session), Style::default().fg(Color::DarkGray))]),
      Line::from(""),
    ];
    let focused = self.hub.focused().map(|p| p.id.clone());
    for (i, (id, name, active, panes)) in self.hub.sidebar().into_iter().enumerate() {
      let any_attention = panes.iter().any(|p| p.meta.lock().unwrap().attention);
      let ws_style = if active { Style::default().fg(Color::White).add_modifier(Modifier::BOLD) } else { Style::default().fg(Color::Gray) };
      lines.push(Line::from(vec![
        Span::styled(if active { "▸ " } else { "  " }, Style::default().fg(Color::Cyan)),
        Span::styled(format!("{} {}", i + 1, name), ws_style),
        Span::styled(format!(" {id}"), Style::default().fg(Color::DarkGray)),
        Span::styled(if any_attention && !active { " ●" } else { "" }, Style::default().fg(Color::Yellow)),
      ]));
      for p in panes {
        let (icon, icon_style, label, detail, pills, attention) = {
          let mut m = p.meta.lock().unwrap();
          refresh_branch(&mut m);
          let state = m.state(self.hub.cfg.quiet_ms);
          let (icon, style) = match state {
            State::Working => (SPINNER[tick % SPINNER.len()], Style::default().fg(Color::Green)),
            State::Idle => ("○", Style::default().fg(Color::DarkGray)),
            State::Done => ("✓", Style::default().fg(Color::Blue)),
            State::NeedsInput => ("◆", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
            State::Exited => ("✗", Style::default().fg(Color::Red)),
          };
          let mut detail = Vec::new();
          if let Some(b) = &m.branch {
            detail.push(format!("⎇ {b}"));
          }
          if let Some(c) = self.hub.cache.view(&p.id) {
            if c.ledger.requests > 0 {
              detail.push(format!("{:.0}% ${:.2}", c.ledger.hit_rate * 100.0, c.ledger.cost_usd));
            }
          }
          let pills: Vec<(String, Color)> = m.status.iter().map(|(k, v)| (if k == "cache" { format!("cache {}", v.value) } else { v.value.clone() }, pill_color(v.color.as_deref()))).collect();
          let label = match state {
            State::NeedsInput => "needs you".to_string(),
            _ => m.display_name(&p.id),
          };
          (icon, style, label, detail.join(" · "), pills, m.attention)
        };
        let unread = self.hub.unread(&p.id);
        let is_focus = focused.as_deref() == Some(p.id.as_str());
        let row = r.y + lines.len() as u16;
        self.sidebar_hits.push((row, p.id.clone()));
        let mark = if attention { Span::styled("▌", Style::default().fg(Color::Yellow)) } else if is_focus && active { Span::styled("▌", Style::default().fg(Color::Cyan)) } else { Span::raw(" ") };
        let name_style = if attention { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else if is_focus { Style::default().fg(Color::White) } else { Style::default().fg(Color::Gray) };
        let mut spans = vec![mark, Span::raw("  "), Span::styled(icon, icon_style), Span::raw(" "), Span::styled(format!("{} {}", p.id, label), name_style)];
        if unread > 0 {
          spans.push(Span::styled(format!(" ✉{unread}"), Style::default().fg(Color::Magenta)));
        }
        lines.push(Line::from(spans));
        if !detail.is_empty() {
          self.sidebar_hits.push((r.y + lines.len() as u16, p.id.clone()));
          let max = r.width.saturating_sub(8) as usize;
          let detail = if detail.chars().count() > max { format!("{}…", detail.chars().take(max.saturating_sub(1)).collect::<String>()) } else { detail };
          lines.push(Line::from(Span::styled(format!("      {detail}"), Style::default().fg(Color::DarkGray))));
        }
        if !pills.is_empty() {
          let mut s = vec![Span::raw("      ")];
          for (v, c) in pills {
            s.push(Span::styled(format!(" {v} "), Style::default().fg(Color::Black).bg(c)));
            s.push(Span::raw(" "));
          }
          lines.push(Line::from(s));
        }
      }
      lines.push(Line::from(""));
    }
    if let Some(n) = self.hub.last_notification() {
      lines.push(Line::from(Span::styled("─".repeat(r.width.saturating_sub(1) as usize), Style::default().fg(Color::DarkGray))));
      lines.push(Line::from(Span::styled(format!(" {}", n.title), Style::default().fg(Color::Yellow))));
      if !n.body.is_empty() {
        lines.push(Line::from(Span::styled(format!(" {}", n.body), Style::default().fg(Color::Gray))));
      }
    }
    let block = Block::default().borders(Borders::RIGHT).border_style(Style::default().fg(Color::DarkGray));
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), r);
  }

  fn draw_status(&self, f: &mut Frame, r: TRect) {
    let prefix_name = match self.prefix.code {
      KeyCode::Char(c) => format!("^{c}"),
      _ => "^b".into(),
    };
    let left = if self.prefix_pending {
      Span::styled(" PREFIX ", Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD))
    } else if self.scroll_mode {
      Span::styled(" SCROLL ", Style::default().fg(Color::Black).bg(Color::Magenta).add_modifier(Modifier::BOLD))
    } else {
      Span::styled(format!(" {prefix_name} ? help "), Style::default().fg(Color::DarkGray))
    };
    let views = self.hub.cache.views();
    let (spent, read, prompt) = views.iter().fold((0.0, 0u64, 0u64), |a, v| (a.0 + v.ledger.cost_usd, a.1 + v.ledger.cache_read, a.2 + v.ledger.prompt_tokens));
    let cache = match &self.hub.cfg.proxy_url {
      Some(_) if prompt > 0 => format!("cache {:.0}% · {} read · ${spent:.3} ", read as f64 / prompt as f64 * 100.0, human(read)),
      Some(u) => format!("proxy {} ", u.trim_start_matches("http://")),
      None => "proxy off ".into(),
    };
    let width = r.width as usize;
    let left_w = left.content.chars().count();
    let pad = width.saturating_sub(left_w + cache.chars().count());
    let line = Line::from(vec![left, Span::raw(" ".repeat(pad)), Span::styled(cache, Style::default().fg(Color::DarkGray))]);
    f.render_widget(Paragraph::new(line), r);
  }

  fn draw_box(&self, f: &mut Frame, area: TRect, title: &str, text: &str) {
    let w = (text.chars().count() as u16 + 6).clamp(30, area.width.saturating_sub(4));
    let r = TRect::new(area.x + (area.width.saturating_sub(w)) / 2, area.y + area.height / 3, w, 3);
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(text.to_string()).block(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::default().fg(Color::Cyan)).title(title.to_string())), r);
  }

  fn draw_help(&self, f: &mut Frame, area: TRect) {
    let p = match self.prefix.code {
      KeyCode::Char(c) => format!("Ctrl-{c}"),
      _ => "Ctrl-b".into(),
    };
    let text = format!(
      "Prefix: {p}, then\n\n\
       |  %     split right          -  \"     split down\n\
       a        new agent pane       c        new workspace\n\
       n  p     next / prev ws       1-9      go to workspace\n\
       arrows   move focus           H J K L  resize\n\
       z        zoom pane            u        jump to pane that needs you\n\
       [        scroll mode          x        close pane\n\
       r  R     rename pane / ws     b        toggle sidebar\n\
       q        quit                 {p} twice  send {p}\n\n\
       Mouse: click to focus, wheel to scroll.\n\
       From any pane: ymux list | send | read | msg | fanout | notify  (ymux --help)\n\n\
       any key to close"
    );
    let w = 70.min(area.width.saturating_sub(2));
    let h = 18.min(area.height.saturating_sub(2));
    let r = TRect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h);
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(text).block(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::default().fg(Color::Cyan)).title(" ymux help ")), r);
  }
}
