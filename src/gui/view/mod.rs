//! The window's element tree, rebuilt from `Gui` on every change. It follows
//! the old web UI's index.html and CSS: sidebar, top bar, then the stage with the
//! active workspace's split tree.

mod onboard;
pub mod palette;
mod sidebar;
mod topbar;
mod usage;

use rune::{Cursor, Cx, El, Icon, KeyEvent, Tx, col, el, icon, row, text};

use crate::gui::icons;
use crate::gui::model::{self, BrowserV, Node, PaneV, Ws};
use crate::gui::term_view::{self, GridLook};
use crate::gui::theme::{self, Ui, mono_font, rgb, ui_font};
use crate::gui::{Gui, MAC};
use crate::layout::Split;

/// A pane's header, as `.pane-head` in app.css.
pub const PANE_HEAD: f32 = 34.0;
/// The terminal's padding inside its pane (`.term .xt`): 8 top, 12 left,
/// 4 right, 6 bottom.
pub const TERM_PAD_L: f32 = 12.0;
pub const TERM_PAD_T: f32 = 8.0;
pub const TERM_PAD_X: f32 = 16.0;
pub const TERM_PAD_Y: f32 = 14.0;
pub const SIDEBAR_W: f32 = 252.0;
pub const TOPBAR_H: f32 = 48.0;

/// "Ctrl" off macOS, "⌘" on it, for key hints.
pub fn primary() -> &'static str {
  if MAC { "⌘" } else { "Ctrl" }
}

pub fn root(s: &Gui, cx: &mut Cx<Gui>) -> El {
  let ui = theme::ui(s.dark);
  let main = col()
    .key("main")
    .grow(1.0)
    .min_w(0.0)
    .h_full()
    .child(topbar::topbar(s, &ui))
    .child(stage(s, &ui));
  let mut r = row().key("root").w_full().h_full().fill(ui.bg).color(ui.text).on_paste(|s: &mut Gui, t, _| s.paste(t));
  if s.sidebar {
    r = r.child(sidebar::sidebar(s, &ui));
  }
  r = r.child(main);
  if !s.toasts.is_empty() {
    r = r.child(toasts(s, &ui, cx));
  }
  if s.onboard.is_some() {
    r = r.child(onboard::view(s, &ui, cx));
  } else if s.palette.is_some() {
    r = r.child(palette::view(s, &ui, cx));
  } else if s.usage {
    r = r.child(usage::view(s, &ui, cx));
  }
  r
}

// ---------------------------------------------------------------- widgets

/// A square icon button (`.ib`): 28 points, or 22 for `.ib.sm`.
pub fn ib(ui: &Ui, ic: &'static Icon, size: f32) -> El {
  let (radius, glyph) = if size >= 28.0 { (6.0, 16.0) } else if size >= 24.0 { (6.0, 14.0) } else { (5.0, 14.0) };
  row()
    .w(size)
    .h(size)
    .radius(radius)
    .continuous_corners()
    .items_center()
    .justify_center()
    .cursor(Cursor::Pointer)
    .hover(ui.hover)
    .hover_group()
    .child(icon(ic, glyph).color(ui.text3).group_color(ui.text))
}

/// A key hint (`.kbd`).
pub fn kbd(ui: &Ui, keys: &str) -> El {
  row()
    .px(6.0)
    .py(1.0)
    .radius(4.0)
    .continuous_corners()
    .fill(ui.kbd)
    .child(text(keys.to_string()).font(ui_font(11.0, 500.0)).color(ui.text3).nowrap())
}

/// A red count (`.count`): panes that need you.
pub fn count(ui: &Ui, n: usize) -> El {
  row()
    .min_w(20.0)
    .h(18.0)
    .px(5.0)
    .radius(5.0)
    .continuous_corners()
    .fill(ui.attn_soft)
    .items_center()
    .justify_center()
    .child(text(n.to_string()).font(ui_font(11.0, 600.0)).color(ui.attn).nowrap())
}

// ---------------------------------------------------------------- stage

fn stage(s: &Gui, ui: &Ui) -> El {
  let w = s.ui.active_ws();
  let content = match w {
    None => empty(ui),
    Some(w) => match (&w.layout, s.zoomed.then(|| w.focus.clone()).flatten()) {
      (Some(_), Some(z)) => slot_child(s, ui, w, &z),
      (Some(l), None) => node(s, ui, w, l),
      (None, _) => empty(ui),
    },
  };
  row()
    .key("stage")
    .grow(1.0)
    .min_h(0.0)
    .min_w(0.0)
    .on_layout(|s: &mut Gui, r| s.stage_laid_out(r[2], r[3]))
    .child(content.grow(1.0))
}

fn node(s: &Gui, ui: &Ui, w: &Ws, n: &Node) -> El {
  match n {
    Node::Leaf { pane } => slot_child(s, ui, w, pane),
    Node::Split { split, ratio, path, a, b } => {
      let right = split == "right";
      let key = format!("{}/{}", w.id, path);
      let container = if right { row() } else { col() };
      let slot = |child: El, grow: f32| row().grow(grow).min_w(0.0).min_h(0.0).child(child.grow(1.0));
      let (k2, ws, p) = (key.clone(), w.id.clone(), path.clone());
      container
        .key(format!("split-{key}"))
        .min_w(0.0)
        .min_h(0.0)
        .on_layout(move |s: &mut Gui, r| {
          s.split_rects.insert(k2.clone(), r);
        })
        .child(slot(node(s, ui, w, a), *ratio))
        .child(gutter(ui, right, &ws, &p))
        .child(slot(node(s, ui, w, b), 1.0 - *ratio))
    }
  }
}

/// The 1-point line between two panes, draggable over 9 points.
fn gutter(ui: &Ui, right: bool, ws: &str, path: &str) -> El {
  let (ws, path) = (ws.to_string(), path.to_string());
  let line = el().fill(ui.line).group_fill(ui.focus);
  let line = if right { line.w(1.0).h_full() } else { line.h(1.0).w_full() };
  let hit = if right { row().w(9.0).h_full().justify_center().absolute(-4.0, 0.0) } else { col().h(9.0).w_full().justify_center().absolute(0.0, -4.0) };
  let hit = hit
    .key(format!("gutter-{}", if path.is_empty() { "root" } else { path.as_str() }))
    .hover_group()
    .cursor(if right { Cursor::ResizeColumn } else { Cursor::ResizeRow })
    .on_drag(move |s: &mut Gui, d, _| s.divider_drag(&ws, &path, right, d))
    .child(line);
  let g = el().paint_order(3).child(hit);
  if right { g.w(1.0).h_full() } else { g.h(1.0).w_full() }
}

fn slot_child(s: &Gui, ui: &Ui, w: &Ws, id: &str) -> El {
  let focused = w.focus.as_deref() == Some(id);
  if let Some(p) = w.panes.iter().find(|p| p.id == id) {
    pane(s, ui, p, focused)
  } else if let Some(b) = w.browsers.iter().find(|b| b.id == id) {
    browser(ui, b, focused)
  } else {
    el().fill(ui.pane)
  }
}

fn empty(ui: &Ui) -> El {
  let btn = |label: &str, dark: bool| {
    let b = row().h(32.0).px(12.0).radius(8.0).continuous_corners().items_center().cursor(Cursor::Pointer);
    let b = if dark { b.fill(ui.text).hover_brightness(0.92) } else { b.border(1.0, ui.line2).hover(ui.hover) };
    b.child(text(label.to_string()).font(ui_font(14.0, 500.0)).color(if dark { ui.bg } else { ui.text }).nowrap())
  };
  col().key("empty").grow(1.0).items_center().justify_center().child(
    col()
      .items_center()
      .child(text("Nothing open").font(ui_font(17.0, 600.0)).color(ui.text))
      .child(text("Start a terminal, or an agent like Claude Code.").font(ui_font(14.0, 400.0)).color(ui.text2).mt(6.0))
      .child(
        row()
          .gap(8.0)
          .mt(16.0)
          .child(btn("New terminal", true).on_press(|s: &mut Gui| s.new_pane(vec![], None, None, None)))
          .child(btn("New agent", false).on_press(|s: &mut Gui| s.open_palette(true))),
      ),
  )
}

/// Split / split / close, shown while the pointer is over the pane.
fn pane_actions(ui: &Ui, id: &str) -> El {
  let (a, b, c) = (id.to_string(), id.to_string(), id.to_string());
  row()
    .group_opacity(0.0, 1.0)
    .child(ib(ui, &icons::COLUMNS_2, 24.0).help("Split right").on_press(move |s: &mut Gui| s.new_pane(vec![], Some(a.clone()), Some(Split::Right), None)))
    .child(ib(ui, &icons::ROWS_2, 24.0).help("Split down").on_press(move |s: &mut Gui| s.new_pane(vec![], Some(b.clone()), Some(Split::Down), None)))
    .child(ib(ui, &icons::CLOSE, 24.0).help("Close").on_press(move |s: &mut Gui| s.close_pane(&c)))
}

/// A tag in a pane header (`.tag`): a status pill or unread messages.
fn tag(ui: &Ui, label: &str, title: &str) -> El {
  row()
    .px(7.0)
    .py(1.0)
    .radius(5.0)
    .continuous_corners()
    .border(1.0, ui.line2)
    .help(title.to_string())
    .child(text(label.to_string()).font(ui_font(11.5, 400.0)).color(ui.text2).nowrap())
}

fn head_base(ui: &Ui, id: &str, ic: &'static Icon, title: String, focused: bool) -> El {
  let fid = id.to_string();
  row()
    .key(format!("ph-{id}"))
    .h(PANE_HEAD)
    .pl(12.0)
    .pr(6.0)
    .gap(8.0)
    .items_center()
    .border_sides([0.0, 0.0, 1.0, 0.0], ui.line)
    .on_press(move |s: &mut Gui| s.focus_pane(&fid))
    .child(icon(ic, 16.0).color(ui.text3))
    .child(text(title).font(ui_font(13.0, 500.0)).color(if focused { ui.text } else { ui.text2 }).nowrap().truncate().min_w(40.0).shrink())
}

/// A pane: header, then its terminal; a red line on top while it needs you.
pub fn pane(s: &Gui, ui: &Ui, p: &PaneV, focused: bool) -> El {
  let attn = p.attention && !focused;
  let sub: Vec<String> = [p.branch.clone(), Some(model::tilde(&p.cwd)).filter(|c| !c.is_empty())].into_iter().flatten().collect();
  let mut h = head_base(ui, &p.id, &icons::TERMINAL, model::pane_name(p), focused)
    .child(text(sub.join("  ·  ")).key("sub").font(mono_font(12.0, 400.0)).color(ui.text3).nowrap().truncate().min_w(0.0).grow(1.0));
  for (k, v) in p.status.iter().filter(|(k, _)| *k != "cache") {
    h = h.child(tag(ui, &v.value, k).key(format!("tag-{k}")));
  }
  if p.unread > 0 {
    h = h.child(tag(ui, &format!("{} message{}", p.unread, if p.unread > 1 { "s" } else { "" }), "Unread messages from other agents").key("unread"));
  }
  let state = if attn { "Needs you" } else { model::state_text(&p.state) };
  if !state.is_empty() {
    h = h.child(text(state).key("state").font(ui_font(12.0, 400.0)).color(if attn { ui.attn } else { ui.text3 }).nowrap());
  }
  h = h.child(pane_actions(ui, &p.id).key("actions"));
  let id = p.id.clone();
  let mut c = col()
    .key(format!("pane-{}", p.id))
    .min_w(0.0)
    .min_h(0.0)
    .fill(ui.pane)
    .hover_group()
    .on_layout(move |s: &mut Gui, r| {
      s.pane_rects.insert(id.clone(), r);
    })
    .child(h)
    .child(terminal(s, ui, p, focused));
  if attn {
    c = c.child(el().key("attn").h(2.0).w_full().fill(ui.attn).absolute(0.0, 0.0));
  }
  c
}

/// A browser pane. Rune has no web view, so the page opens in the system
/// browser; the pane keeps its place in the layout and can open it again.
fn browser(ui: &Ui, b: &BrowserV, focused: bool) -> El {
  let (u1, u2, id) = (b.url.clone(), b.url.clone(), b.id.clone());
  let h = head_base(ui, &b.id, &icons::GLOBE, model::host_of(&b.url), focused).child(el().grow(1.0)).child(pane_actions(ui, &b.id));
  let body = col()
    .grow(1.0)
    .items_center()
    .justify_center()
    .gap(10.0)
    .child(text("Opened in your browser").font(ui_font(14.0, 500.0)).color(ui.text))
    .child(text(u1).font(mono_font(12.0, 400.0)).color(ui.text3).nowrap().truncate().max_w(480.0))
    .child(
      row()
        .h(30.0)
        .px(12.0)
        .gap(7.0)
        .radius(8.0)
        .continuous_corners()
        .border(1.0, ui.line2)
        .items_center()
        .cursor(Cursor::Pointer)
        .hover(ui.hover)
        .on_press_tx(move |_: &mut Gui, tx| {
          let _ = tx.open_url(&u2);
        })
        .child(icon(&icons::EXTERNAL, 14.0).color(ui.text2))
        .child(text("Open again").font(ui_font(13.0, 500.0)).color(ui.text)),
    );
  col()
    .key(format!("pane-{id}"))
    .min_w(0.0)
    .min_h(0.0)
    .fill(ui.pane)
    .hover_group()
    .on_layout(move |s: &mut Gui, r| {
      s.pane_rects.insert(id.clone(), r);
    })
    .child(h)
    .child(body)
}

fn terminal(s: &Gui, ui: &Ui, p: &PaneV, focused: bool) -> El {
  let id = p.id.as_str();
  let Some(t) = s.terms.get(id) else { return el().grow(1.0).fill(rgb(s.pal.bg)) };
  let look = GridLook::from(&s.pal);
  let blink_on = (s.now / 0.53) as u64 % 2 == 0;
  let active = focused && s.window_focused && s.palette.is_none() && !s.usage;
  let g = term_view::grid(id, &t.snap, &t.rows, &s.metrics, &look, t.sel.as_ref(), active, blink_on);
  let (i1, i2, i3) = (id.to_string(), id.to_string(), id.to_string());
  let mut e = el()
    .key(format!("term-{id}"))
    .grow(1.0)
    .min_h(0.0)
    .min_w(0.0)
    .fill(rgb(s.pal.bg))
    .clip_rounded(0.0)
    .cursor(Cursor::Text)
    .on_layout(move |s: &mut Gui, r| s.term_laid_out(&i1, r[2], r[3]))
    .on_drag(move |s: &mut Gui, d, _tx| s.term_drag(&i2, d))
    .on_wheel(move |s: &mut Gui, ev, _tx| {
      // Ctrl + wheel sizes the terminal text, as in the web UI.
      if ev.mods.ctrl {
        s.wheel_font(ev.dy, ev.precise);
        return true;
      }
      let (rows, cols) = s.terms.get(&i3).map(|t| (t.snap.rows, t.snap.cols)).unwrap_or((1, 1));
      let (r, c) = s.metrics.cell_at(ev.x - TERM_PAD_L, ev.y - TERM_PAD_T, rows, cols);
      s.wheel(&i3, ev.dy, r, c);
      true
    })
    .child(g.absolute(TERM_PAD_L, TERM_PAD_T));
  if p.state == "exited" {
    e = e.child(exited_bar(s, ui, p).key("exited"));
  }
  e
}

/// "Exited with code N  [Close]" over the bottom of an exited pane.
fn exited_bar(s: &Gui, ui: &Ui, p: &PaneV) -> El {
  let id = p.id.clone();
  let w = s.pane_rects.get(&p.id).map(|r| r[2]).unwrap_or(400.0);
  let h = s.pane_rects.get(&p.id).map(|r| r[3] - PANE_HEAD).unwrap_or(300.0);
  let code = p.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "?".into());
  row()
    .w((w - 24.0).max(0.0))
    .h(38.0)
    .pl(12.0)
    .pr(8.0)
    .gap(10.0)
    .items_center()
    .radius(8.0)
    .continuous_corners()
    .fill(ui.raise)
    .border(1.0, ui.line)
    .shadow(18.0, 50.0, ui.shadow)
    .cursor(Cursor::Default)
    .absolute(12.0, (h - 48.0).max(0.0))
    .child(text(format!("Exited with code {code}")).font(ui_font(12.5, 400.0)).color(ui.text2).grow(1.0))
    .child(
      row()
        .px(10.0)
        .py(3.0)
        .radius(6.0)
        .continuous_corners()
        .border(1.0, ui.line2)
        .cursor(Cursor::Pointer)
        .hover(ui.hover)
        .on_press(move |s: &mut Gui| s.close_pane(&id))
        .child(text("Close").font(ui_font(12.5, 400.0)).color(ui.text)),
    )
}

// ---------------------------------------------------------------- toasts

fn toasts(s: &Gui, ui: &Ui, cx: &mut Cx<Gui>) -> El {
  let (ww, wh) = cx.window_size();
  let h = cx.layout_size("toasts").map(|[_, h]| h).unwrap_or(s.toasts.len() as f32 * 64.0);
  let mut c = col().key("toasts").w(320.0).gap(8.0).paint_order(50);
  // Newest at the bottom, as `flex-direction: column-reverse`.
  for t in s.toasts.iter().rev() {
    let id = t.id;
    let mut card = col()
      .key(format!("toast-{id}"))
      .px(12.0)
      .py(10.0)
      .radius(10.0)
      .continuous_corners()
      .fill(ui.raise)
      .border(1.0, ui.line)
      .shadow(18.0, 50.0, ui.shadow)
      .cursor(Cursor::Pointer)
      .on_press(move |s: &mut Gui| s.toast_click(id))
      .child(text(t.title.clone()).font(ui_font(13.0, 600.0)).color(if t.err { ui.attn } else { ui.text }));
    if !t.body.is_empty() {
      card = card.child(text(t.body.clone()).font(ui_font(12.5, 400.0)).color(ui.text2).max_lines(3));
    }
    c = c.child(card);
  }
  c.absolute(ww - 16.0 - 320.0, (wh - 16.0 - h).max(0.0))
}

/// Keys while an overlay (palette, usage) is open.
pub fn overlay_key(s: &mut Gui, ev: &KeyEvent, tx: &mut Tx) -> bool {
  if s.usage {
    if matches!(ev.key, rune::Key::Escape) {
      s.close_overlays();
      return true;
    }
    return false;
  }
  palette::key(s, ev, tx)
}
