//! The window's element tree, rebuilt from `Gui` on every change.

pub mod palette;

use rune::{Cursor, Cx, El, KeyEvent, Tx, col, el, row, text};

use crate::gui::model::{self, PaneV};
use crate::gui::term_view::{self, GridLook};
use crate::gui::theme::{self, Ui, rgb, ui_font};
use crate::gui::Gui;

/// A pane's header, as `.ph` in app.css.
pub const PANE_HEAD: f32 = 34.0;
/// The terminal's padding inside its pane (`.xt`): 8 top, 12 left, 4 right,
/// 6 bottom.
pub const TERM_PAD_L: f32 = 12.0;
pub const TERM_PAD_T: f32 = 8.0;
pub const TERM_PAD_X: f32 = 16.0;
pub const TERM_PAD_Y: f32 = 14.0;

pub fn root(s: &Gui, _cx: &mut Cx<Gui>) -> El {
  let ui = theme::ui(s.dark);
  let stage = el()
    .key("stage")
    .grow(1.0)
    .min_h(0.0)
    .min_w(0.0)
    .on_layout(|s: &mut Gui, r| s.stage_laid_out(r[2], r[3]))
    .child(match s.active_focus().and_then(|f| s.ui.pane(&f).cloned()) {
      Some(p) => pane(s, &ui, &p, true).w_full().h_full(),
      None => empty(&ui),
    });
  col().key("root").w_full().h_full().fill(ui.bg).color(ui.text).on_paste(|s: &mut Gui, t, _| s.paste(t)).child(stage)
}

fn empty(ui: &Ui) -> El {
  el().w_full().h_full().items_center().justify_center().child(text("Starting…").font(ui_font(13.0, 400.0)).color(ui.text3))
}

/// A pane: header, then its terminal.
pub fn pane(s: &Gui, ui: &Ui, p: &PaneV, focused: bool) -> El {
  col().key(format!("pane-{}", p.id)).min_w(0.0).min_h(0.0).fill(ui.pane).child(header(ui, p, focused)).child(terminal(s, &p.id, focused))
}

fn header(ui: &Ui, p: &PaneV, focused: bool) -> El {
  let mut h = row()
    .key(format!("ph-{}", p.id))
    .h(PANE_HEAD)
    .pl(12.0)
    .pr(6.0)
    .gap(8.0)
    .items_center()
    .border_sides([0.0, 0.0, 1.0, 0.0], ui.line)
    .child(text(model::pane_name(p)).font(ui_font(13.0, 500.0)).color(if focused { ui.text } else { ui.text2 }).nowrap().truncate().min_w(40.0));
  let sub: Vec<String> = [p.branch.clone(), Some(model::tilde(&p.cwd)).filter(|c| !c.is_empty())].into_iter().flatten().collect();
  h = h.child(text(sub.join("  ·  ")).font(theme::mono_font(12.0, 400.0)).color(ui.text3).nowrap().truncate().min_w(0.0).grow(1.0));
  let state = model::state_text(&p.state);
  if !state.is_empty() {
    let c = if p.state == "needs-input" { ui.attn } else { ui.text3 };
    h = h.child(text(state).font(ui_font(12.0, 400.0)).color(c).nowrap());
  }
  h
}

fn terminal(s: &Gui, id: &str, focused: bool) -> El {
  let Some(t) = s.terms.get(id) else { return el().grow(1.0).fill(rgb(s.pal.bg)) };
  let look = GridLook::from(&s.pal);
  let blink_on = (s.now / 0.53) as u64 % 2 == 0;
  let g = term_view::grid(id, &t.snap, &t.rows, &s.metrics, &look, t.sel.as_ref(), focused && s.window_focused, blink_on);
  let (i1, i2, i3) = (id.to_string(), id.to_string(), id.to_string());
  el()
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
      let (rows, cols) = s.terms.get(&i3).map(|t| (t.snap.rows, t.snap.cols)).unwrap_or((1, 1));
      let (r, c) = s.metrics.cell_at(ev.x - TERM_PAD_L, ev.y - TERM_PAD_T, rows, cols);
      s.wheel(&i3, ev.dy, r, c);
      true
    })
    .child(g.absolute(TERM_PAD_L, TERM_PAD_T))
}

/// Keys while an overlay (palette, usage) is open.
pub fn overlay_key(s: &mut Gui, ev: &KeyEvent, tx: &mut Tx) -> bool {
  if s.usage {
    if matches!(ev.key, rune::Key::Escape) {
      s.usage = false;
      return true;
    }
    return false;
  }
  palette::key(s, ev, tx)
}
