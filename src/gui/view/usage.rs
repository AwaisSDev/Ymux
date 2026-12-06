//! The Usage dialog (`#usage`). "This run" is the web UI's dialog: four
//! cards, then tokens and cost per pane. The other periods read the history
//! kept on disk: four cards, a daily chart, and usage by agent and model.

use rune::{Cx, El, ScrollSpec, col, el, row, text};

use crate::gui::Gui;
use crate::gui::icons;
use crate::gui::model::{self, BREAK_COLUMNS, Period, USAGE_COLUMNS};
use crate::gui::theme::{Ui, ui_font};
use crate::gui::view::ib;
use crate::gui::view::palette::overlay;

const FOOT: &str = "Costs are what the same tokens would cost on the Anthropic API at list prices. A Claude subscription is not charged per token. Closed panes count until YMUX restarts.";
const HISTORY_FOOT: &str = "Kept on this computer in the YMUX data folder (usage/), for every session. Costs are API list prices; a Claude subscription is not charged per token.";
const CHART_H: f32 = 120.0;

/// Small caps label (`.k`, `th`): 11 points, uppercase, tracked.
fn caps(ui: &Ui, t: &str) -> El {
  text(t.to_uppercase()).font(caps_font()).color(ui.text3).nowrap()
}

fn caps_font() -> rune::TextStyle {
  rune::TextStyle { tracking: 11.0 * 0.06, ..ui_font(11.0, 500.0) }
}

/// The period switcher: a segmented control.
fn periods(s: &Gui, ui: &Ui) -> El {
  let mut r = row().gap(2.0).padding(2.0).radius(8.0).continuous_corners().fill(ui.field);
  for p in Period::ALL {
    let on = s.usage_period == p;
    let mut b = row()
      .key(format!("period-{}", p.label()))
      .h(24.0)
      .px(9.0)
      .radius(6.0)
      .continuous_corners()
      .items_center()
      .cursor(rune::Cursor::Pointer)
      .child(text(p.label()).font(ui_font(12.5, if on { 500.0 } else { 400.0 })).color(if on { ui.text } else { ui.text2 }).nowrap())
      .on_press(move |s: &mut Gui| s.set_usage_period(p));
    b = if on { b.fill(ui.raise).shadow(1.0, 2.0, ui.shadow) } else { b.hover(ui.hover) };
    r = r.child(b);
  }
  r
}

fn cards(ui: &Ui, cards: &[(&'static str, String, String)]) -> El {
  let mut r = row().border_sides([0.0, 0.0, 1.0, 0.0], ui.line);
  let n = cards.len();
  for (i, (k, v, note)) in cards.iter().enumerate() {
    let mut c = col()
      .grow(1.0)
      .min_w(0.0)
      .px(20.0)
      .py(14.0)
      .child(caps(ui, k))
      .child(text(v.clone()).font(rune::TextStyle { tracking: -0.2, ..ui_font(20.0, 600.0) }).color(ui.text).mt(4.0).nowrap());
    if !note.is_empty() {
      c = c.child(text(note.clone()).font(ui_font(12.0, 400.0)).color(ui.text3).mt(2.0).nowrap().truncate());
    }
    if i + 1 < n {
      c = c.border_sides([0.0, 1.0, 0.0, 0.0], ui.line);
    }
    r = r.child(c);
  }
  r
}

/// Width of each number column: its widest cell, as an HTML table sizes it.
fn widths(heads: &[&str], rows: &[&[String]]) -> Vec<f32> {
  (0..heads.len())
    .map(|i| {
      let head = rune::text::advance(&heads[i].to_uppercase(), caps_font());
      let body = rows.iter().filter_map(|r| r.get(i)).map(|c| rune::text::advance(c, ui_font(13.0, 600.0))).fold(0.0, f32::max);
      head.max(body).ceil() + 28.0
    })
    .collect()
}

fn foot(ui: &Ui, t: &'static str) -> El {
  row().pt(10.0).px(20.0).pb(14.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(text(t).font(ui_font(12.0, 400.0)).color(ui.text3).wrap().grow(1.0).min_w(0.0))
}

pub fn view(s: &Gui, ui: &Ui, cx: &mut Cx<Gui>) -> El {
  let (ww, wh) = cx.window_size();
  let (sub, body) = match (s.usage_period, &s.history) {
    (Period::Run, _) => run(s, ui),
    (p, Some((hp, rep, _))) if *hp == p => history(ui, &model::history_view(rep, p), rep.total.requests + rep.total.keepalives == 0),
    _ => (String::new(), col()),
  };
  let head = row()
    .pt(14.0)
    .pr(12.0)
    .pb(12.0)
    .pl(20.0)
    .gap(10.0)
    .items_center()
    .border_sides([0.0, 0.0, 1.0, 0.0], ui.line)
    .child(text("Usage").font(ui_font(15.0, 600.0)).color(ui.text))
    .child(periods(s, ui).ml(4.0))
    .child(text(sub).font(ui_font(12.5, 400.0)).color(ui.text3).grow(1.0).nowrap().truncate())
    .child(ib(ui, &icons::CLOSE, 28.0).help("Close  Esc").on_press(|s: &mut Gui| s.close_overlays()));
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
    .child(body);
  overlay(ui, ww, wh, bx).modal(true, |s: &mut Gui| s.close_overlays())
}

/// This run, as the web UI's dialog.
fn run(s: &Gui, ui: &Ui) -> (String, El) {
  let u = model::usage(&s.ui);
  let rows: Vec<&[String]> = u.rows.iter().map(|r| &r.cells[..]).chain(u.total.iter().map(|t| &t[..])).collect();
  let widths = widths(&USAGE_COLUMNS[1..], &rows);
  let cell = |e: El, i: usize| if i == 0 { row().grow(1.0).min_w(0.0).pl(20.0).pr(14.0).child(e) } else { row().w(widths[i - 1]).pr(14.0).justify_end().child(e) };
  let mut table = col();
  let mut header = row().pt(12.0).pb(8.0);
  for (i, h) in USAGE_COLUMNS.iter().enumerate() {
    header = header.child(cell(caps(ui, h), i));
  }
  table = table.child(header);
  let num = |t: &str, strong: bool| text(t.to_string()).font(ui_font(13.0, if strong { 600.0 } else { 400.0 })).color(if strong { ui.text } else { ui.text2 }).nowrap();
  if u.rows.is_empty() {
    table = table.child(row().py(8.0).pl(20.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(text("No API requests yet.").font(ui_font(13.0, 400.0)).color(ui.text)));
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
  let body = col()
    .shrink()
    .min_h(0.0)
    .child(cards(ui, &u.cards))
    // Natural height, giving way to the 80% cap (`grow` would start it at 0).
    .child(col().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(table))
    .child(foot(ui, FOOT));
  (u.sub, body)
}

/// The daily chart: per day (or week), tokens read from the cache under
/// the rest. Hovering a bar names its day and numbers.
fn chart(ui: &Ui, bars: &[model::Bar]) -> El {
  let max = bars.iter().map(|b| b.cached + b.rest).max().unwrap_or(0).max(1) as f32;
  let rest_c = ui.text3.alpha(ui.text3.a * 0.45);
  let swatch = |c: rune::Color, t: &'static str| row().gap(6.0).items_center().child(el().w(9.0).h(9.0).radius(2.0).fill(c)).child(text(t).font(ui_font(12.0, 400.0)).color(ui.text2).nowrap());
  let legend = row()
    .gap(14.0)
    .items_center()
    .child(caps(ui, "Tokens per day").grow(1.0))
    .child(swatch(ui.focus, "Read from cache"))
    .child(swatch(rest_c, "Sent, written or output"));
  let gap = if bars.len() > 40 { 1.0 } else { 3.0 };
  let mut plot = row().h(CHART_H).gap(gap).items_end().border_sides([0.0, 0.0, 1.0, 0.0], ui.line);
  for (i, b) in bars.iter().enumerate() {
    let total = (b.cached + b.rest) as f32;
    let h = |v: u64| if v == 0 { 0.0 } else { (v as f32 / max * (CHART_H - 4.0)).max(1.5) };
    let stack = col().w_full().radius(2.0).clip_rounded(2.0).child(el().w_full().h(h(b.rest)).fill(rest_c)).child(el().w_full().h(h(b.cached)).fill(ui.focus));
    let mut slot = col().key(format!("bar-{i}")).grow(1.0).min_w(0.0).h(CHART_H).justify_end().radius(3.0).hover(ui.hover).help(b.help.clone());
    if total > 0.0 {
      slot = slot.child(stack);
    }
    plot = plot.child(slot);
  }
  let first = bars.first().map(|b| b.label.clone()).unwrap_or_default();
  let last = bars.last().map(|b| b.label.clone()).unwrap_or_default();
  let axis = row().pt(6.0).justify_between().child(text(first).font(ui_font(11.5, 400.0)).color(ui.text3).nowrap()).child(text(last).font(ui_font(11.5, 400.0)).color(ui.text3).nowrap());
  col().px(20.0).pt(14.0).pb(12.0).gap(10.0).border_sides([0.0, 0.0, 1.0, 0.0], ui.line).child(legend).child(col().child(plot).child(axis))
}

/// Usage by agent or by model.
fn breakdown(ui: &Ui, title: &str, rows: &[model::BreakRow]) -> El {
  let cells: Vec<&[String]> = rows.iter().map(|r| &r.cells[..]).collect();
  let widths = widths(&BREAK_COLUMNS, &cells);
  let mut header = row().pt(12.0).pb(8.0).child(row().grow(1.0).min_w(0.0).pl(20.0).pr(14.0).child(caps(ui, title)));
  for (i, h) in BREAK_COLUMNS.iter().enumerate() {
    header = header.child(row().w(widths[i]).pr(14.0).justify_end().child(caps(ui, h)));
  }
  let mut t = col().child(header);
  for r in rows {
    let mut line = row().py(8.0).border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(
      row().grow(1.0).min_w(0.0).pl(20.0).pr(14.0).child(text(r.name.clone()).font(ui_font(13.0, 400.0)).color(ui.text).nowrap().truncate()),
    );
    for (i, c) in r.cells.iter().enumerate() {
      line = line.child(row().w(widths[i]).pr(14.0).justify_end().child(text(c.clone()).font(ui_font(13.0, 400.0)).color(ui.text2).nowrap()));
    }
    t = t.child(line);
  }
  t
}

/// A period of the history kept on disk.
fn history(ui: &Ui, v: &model::HistoryView, empty: bool) -> (String, El) {
  let mut scroll = col();
  if empty {
    scroll = scroll.child(row().py(14.0).px(20.0).child(text("No API requests in this period.").font(ui_font(13.0, 400.0)).color(ui.text)));
  } else {
    if !v.bars.is_empty() {
      scroll = scroll.child(chart(ui, &v.bars));
    }
    scroll = scroll.child(breakdown(ui, "Agent", &v.by_agent)).child(col().border_sides([1.0, 0.0, 0.0, 0.0], ui.line).child(breakdown(ui, "Model", &v.by_model)));
  }
  let body = col().shrink().min_h(0.0).child(cards(ui, &v.cards)).child(col().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(scroll)).child(foot(ui, HISTORY_FOOT));
  (v.sub.clone(), body)
}
