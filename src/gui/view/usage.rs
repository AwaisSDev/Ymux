//! The Usage dialog (`#usage`): four cards, then tokens and cost per pane.

use rune::{Cx, El, ScrollSpec, col, row, text};

use crate::gui::Gui;
use crate::gui::icons;
use crate::gui::model::{self, USAGE_COLUMNS};
use crate::gui::theme::{Ui, ui_font};
use crate::gui::view::ib;
use crate::gui::view::palette::overlay;

const FOOT: &str = "Costs are what the same tokens would cost on the Anthropic API at list prices. A Claude subscription is not charged per token. Closed panes count until YMUX restarts.";

/// Small caps label (`.k`, `th`): 11 points, uppercase, tracked.
fn caps(ui: &Ui, t: &str) -> El {
  text(t.to_uppercase()).font(rune::TextStyle { tracking: 11.0 * 0.06, ..ui_font(11.0, 500.0) }).color(ui.text3).nowrap()
}

pub fn view(s: &Gui, ui: &Ui, cx: &mut Cx<Gui>) -> El {
  let (ww, wh) = cx.window_size();
  let u = model::usage(&s.ui);
  let head = row()
    .pt(14.0)
    .pr(12.0)
    .pb(12.0)
    .pl(20.0)
    .gap(10.0)
    .items_center()
    .border_sides([0.0, 0.0, 1.0, 0.0], ui.line)
    .child(text("Usage").font(ui_font(15.0, 600.0)).color(ui.text))
    .child(text(u.sub.clone()).font(ui_font(12.5, 400.0)).color(ui.text3).grow(1.0).nowrap().truncate())
    .child(ib(ui, &icons::CLOSE, 28.0).help("Close  Esc").on_press(|s: &mut Gui| s.close_overlays()));
  let mut cards = row().border_sides([0.0, 0.0, 1.0, 0.0], ui.line);
  let n = u.cards.len();
  for (i, (k, v, note)) in u.cards.iter().enumerate() {
    let mut c = col()
      .grow(1.0)
      .min_w(0.0)
      .px(20.0)
      .py(14.0)
      .child(caps(ui, k))
      .child(text(v.clone()).font(rune::TextStyle { tracking: -0.2, ..ui_font(20.0, 600.0) }).color(ui.text).mt(4.0).nowrap());
    if !note.is_empty() {
      c = c.child(text(note.clone()).font(ui_font(12.0, 400.0)).color(ui.text3).mt(2.0));
    }
    if i + 1 < n {
      c = c.border_sides([0.0, 1.0, 0.0, 0.0], ui.line);
    }
    cards = cards.child(c);
  }
  // The table sizes each number column to its widest cell, as an HTML
  // table does; the first column takes the room left.
  let caps_font = rune::TextStyle { tracking: 11.0 * 0.06, ..ui_font(11.0, 500.0) };
  let widths: Vec<f32> = (1..USAGE_COLUMNS.len())
    .map(|i| {
      let head = rune::text::advance(&USAGE_COLUMNS[i].to_uppercase(), caps_font.clone());
      let cells = u.rows.iter().map(|r| &r.cells[i - 1]).chain(u.total.iter().map(|t| &t[i - 1]));
      let body = cells.map(|c| rune::text::advance(c, ui_font(13.0, 600.0))).fold(0.0, f32::max);
      head.max(body).ceil() + 28.0
    })
    .collect();
  let cell = |e: El, i: usize| if i == 0 { row().grow(1.0).min_w(0.0).pl(20.0).pr(14.0).child(e) } else { row().w(widths[i - 1]).pr(14.0).justify_end().child(e) };
  let mut table = col();
  let mut header = row().pt(12.0).pb(8.0);
  for (i, h) in USAGE_COLUMNS.iter().enumerate() {
    header = header.child(cell(caps(ui, h), i));
  }
  table = table.child(header);
  let num = |t: &str, strong: bool| text(t.to_string()).font(ui_font(13.0, if strong { 600.0 } else { 400.0 })).color(if strong { ui.text } else { ui.text2 }).nowrap();
  if u.rows.is_empty() {
    table = table.child(row().py(8.0).pl(20.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(text("No API requests yet.").font(ui_font(13.0, 400.0)).color(ui.text3)));
  }
  for r in &u.rows {
    let mut name = row().gap(4.0).min_w(0.0);
    if !r.name.is_empty() {
      name = name.child(text(r.name.clone()).font(ui_font(13.0, 400.0)).color(ui.text).nowrap());
    }
    name = name.child(text(r.muted.clone()).font(ui_font(13.0, 400.0)).color(ui.text3).nowrap().truncate().shrink());
    if r.warnings > 0 {
      name = name.child(text(format!("{} miss", r.warnings)).font(ui_font(11.5, 400.0)).color(ui.attn).ml(6.0).help("Cache misses inside the TTL"));
    }
    let mut line = row().py(8.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(cell(name, 0));
    for (i, c) in r.cells.iter().enumerate() {
      line = line.child(cell(num(c, false), i + 1));
    }
    table = table.child(line);
  }
  if let Some(t) = &u.total {
    let mut line = row().py(8.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line2).child(cell(num("All panes", true), 0));
    for (i, c) in t.iter().enumerate() {
      line = line.child(cell(num(c, true), i + 1));
    }
    table = table.child(line);
  }
  let foot = row().pt(10.0).px(20.0).pb(14.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(text(FOOT).font(ui_font(12.0, 400.0)).color(ui.text3).wrap().grow(1.0).min_w(0.0));
  let bx = col()
    .key("usage")
    .w(780.0_f32.min(ww * 0.94))
    .max_h(wh * 0.8)
    .fill(ui.raise)
    .radius(12.0)
    .continuous_corners()
    .border(1.0, ui.line)
    .shadow(18.0, 50.0, ui.shadow)
    .clip_rounded(12.0)
    .child(head)
    .child(cards)
    // Natural height, giving way to the 80% cap (`grow` would start it at 0).
    .child(col().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(table))
    .child(foot);
  overlay(ui, ww, wh, bx).modal(true, |s: &mut Gui| s.close_overlays())
}
