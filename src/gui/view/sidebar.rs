//! The sidebar (`#sidebar` in the old web UI): brand, search, the four
//! rows, the workspace tree, version and theme.

use rune::{Cursor, El, Icon, ScrollSpec, col, el, icon, row, text};

use crate::gui::Gui;
use crate::gui::icons;
use crate::gui::model::{self, Ws};
use crate::gui::theme::{Ui, ui_font};
use crate::gui::view::{SIDEBAR_W, count, ib, kbd, primary};

/// The mark: a squircle (superellipse, n = 5) with a Y whose arms run to the
/// corners and whose stem runs to the bottom edge, in the theme's text colour
/// on the sidebar colour.
static LOGO_DARK: Icon = Icon::svg("ymux-dark", r##"<svg viewBox="0 0 32 32"><defs><clipPath id="c"><path d="M32 16L31.99 21.37L31.95 23.09L31.88 24.32L31.78 25.32L31.65 26.16L31.50 26.90L31.32 27.55L31.11 28.13L30.86 28.65L30.59 29.12L30.27 29.54L29.93 29.93L29.54 30.27L29.12 30.59L28.65 30.86L28.13 31.11L27.55 31.32L26.90 31.50L26.16 31.65L25.32 31.78L24.32 31.88L23.09 31.95L21.37 31.99L16 32L10.63 31.99L8.91 31.95L7.68 31.88L6.68 31.78L5.84 31.65L5.10 31.50L4.45 31.32L3.87 31.11L3.35 30.86L2.88 30.59L2.46 30.27L2.07 29.93L1.73 29.54L1.41 29.12L1.14 28.65L0.89 28.13L0.68 27.55L0.50 26.90L0.35 26.16L0.22 25.32L0.12 24.32L0.05 23.09L0.01 21.37L0 16L0.01 10.63L0.05 8.91L0.12 7.68L0.22 6.68L0.35 5.84L0.50 5.10L0.68 4.45L0.89 3.87L1.14 3.35L1.41 2.88L1.73 2.46L2.07 2.07L2.46 1.73L2.88 1.41L3.35 1.14L3.87 0.89L4.45 0.68L5.10 0.50L5.84 0.35L6.68 0.22L7.68 0.12L8.91 0.05L10.63 0.01L16 0L21.37 0.01L23.09 0.05L24.32 0.12L25.32 0.22L26.16 0.35L26.90 0.50L27.55 0.68L28.13 0.89L28.65 1.14L29.12 1.41L29.54 1.73L29.93 2.07L30.27 2.46L30.59 2.88L30.86 3.35L31.11 3.87L31.32 4.45L31.50 5.10L31.65 5.84L31.78 6.68L31.88 7.68L31.95 8.91L31.99 10.63Z"/></clipPath></defs><g clip-path="url(#c)"><rect width="32" height="32" fill="#ececec"/><path d="M-1 -1L16 16L33 -1M16 16V33" fill="none" stroke="#171717" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/></g></svg>"##);
static LOGO_LIGHT: Icon = Icon::svg("ymux-light", r##"<svg viewBox="0 0 32 32"><defs><clipPath id="c"><path d="M32 16L31.99 21.37L31.95 23.09L31.88 24.32L31.78 25.32L31.65 26.16L31.50 26.90L31.32 27.55L31.11 28.13L30.86 28.65L30.59 29.12L30.27 29.54L29.93 29.93L29.54 30.27L29.12 30.59L28.65 30.86L28.13 31.11L27.55 31.32L26.90 31.50L26.16 31.65L25.32 31.78L24.32 31.88L23.09 31.95L21.37 31.99L16 32L10.63 31.99L8.91 31.95L7.68 31.88L6.68 31.78L5.84 31.65L5.10 31.50L4.45 31.32L3.87 31.11L3.35 30.86L2.88 30.59L2.46 30.27L2.07 29.93L1.73 29.54L1.41 29.12L1.14 28.65L0.89 28.13L0.68 27.55L0.50 26.90L0.35 26.16L0.22 25.32L0.12 24.32L0.05 23.09L0.01 21.37L0 16L0.01 10.63L0.05 8.91L0.12 7.68L0.22 6.68L0.35 5.84L0.50 5.10L0.68 4.45L0.89 3.87L1.14 3.35L1.41 2.88L1.73 2.46L2.07 2.07L2.46 1.73L2.88 1.41L3.35 1.14L3.87 0.89L4.45 0.68L5.10 0.50L5.84 0.35L6.68 0.22L7.68 0.12L8.91 0.05L10.63 0.01L16 0L21.37 0.01L23.09 0.05L24.32 0.12L25.32 0.22L26.16 0.35L26.90 0.50L27.55 0.68L28.13 0.89L28.65 1.14L29.12 1.41L29.54 1.73L29.93 2.07L30.27 2.46L30.59 2.88L30.86 3.35L31.11 3.87L31.32 4.45L31.50 5.10L31.65 5.84L31.78 6.68L31.88 7.68L31.95 8.91L31.99 10.63Z"/></clipPath></defs><g clip-path="url(#c)"><rect width="32" height="32" fill="#111214"/><path d="M-1 -1L16 16L33 -1M16 16V33" fill="none" stroke="#f4f4f5" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/></g></svg>"##);

pub fn logo(dark: bool) -> &'static Icon {
  if dark { &LOGO_DARK } else { &LOGO_LIGHT }
}

pub fn sidebar(s: &Gui, ui: &Ui) -> El {
  let top = row()
    .h(48.0)
    .pl(14.0)
    .pr(8.0)
    .items_center()
    .justify_between()
    .child(
      row()
        .gap(9.0)
        .items_center()
        .child(icon(logo(ui.dark), 22.0))
        .child(text("YMUX").font(rune::TextStyle { tracking: 13.0 * 0.08, ..ui_font(13.0, 650.0) }).color(ui.text).nowrap()),
    )
    .child(ib(ui, &icons::SIDEBAR, 28.0).help(format!("Hide sidebar  {} Shift S", primary())).on_press(|s: &mut Gui| s.toggle_sidebar()));
  let search = row()
    .mt(2.0)
    .mx(10.0)
    .mb(8.0)
    .h(32.0)
    .gap(8.0)
    .pl(10.0)
    .pr(8.0)
    .radius(8.0)
    .continuous_corners()
    .fill(ui.field)
    .border(1.0, ui.line)
    .hover_border(ui.line2)
    .items_center()
    .cursor(Cursor::Pointer)
    .on_press(|s: &mut Gui| s.open_palette(false))
    .child(icon(&icons::SEARCH, 15.0).color(ui.text3))
    .child(text("Search").font(ui_font(13.5, 400.0)).color(ui.text3).grow(1.0))
    .child(kbd(ui, &format!("{} K", primary())));
  let attn = s.ui.attention_count();
  let usage = s.ui.usage_meta();
  let nav = col()
    .px(6.0)
    .pb(4.0)
    .child(nav_row(ui, &icons::PLUS, "New terminal", None).on_press(|s: &mut Gui| s.new_pane(vec![], None, Some(crate::layout::Split::Right), None)))
    .child(nav_row(ui, &icons::TERMINAL, "New agent", None).on_press(|s: &mut Gui| s.open_palette(true)))
    .child(nav_row(ui, &icons::BELL, "Needs you", (attn > 0).then(|| count(ui, attn))).on_press(|s: &mut Gui| s.jump_to_attention()))
    .child(
      nav_row(ui, &icons::CACHE, "Usage", (!usage.is_empty()).then(|| text(usage).font(ui_font(12.0, 400.0)).color(ui.text3).nowrap()))
        .key("nav-usage")
        .help("Tokens and cost for every pane")
        .on_press(|s: &mut Gui| s.open_usage()),
    );
  let label = row()
    .pt(16.0)
    .pr(10.0)
    .pb(4.0)
    .pl(16.0)
    .items_center()
    .justify_between()
    .child(text("Workspaces").font(ui_font(12.0, 500.0)).color(ui.text3))
    .child(ib(ui, &icons::PLUS, 22.0).group_opacity(0.0, 1.0).help(format!("New workspace  {} Shift T", primary())).on_press(|s: &mut Gui| s.new_workspace()));
  let mut tree = col().px(6.0).pb(10.0);
  for w in &s.ui.workspaces {
    tree = tree.child(workspace(s, ui, w));
  }
  let tree = col().key("tree").grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(tree);
  let theme_icon = if ui.dark { &icons::SUN } else { &icons::MOON };
  let foot = row()
    .h(34.0)
    .mx(10.0)
    .mb(4.0)
    .pl(4.0)
    .gap(6.0)
    .items_center()
    .child(text(format!("v{}", s.ui.version)).font(ui_font(12.0, 400.0)).color(ui.text3))
    .child(el().grow(1.0))
    .child(ib(ui, &icons::PLAY, 22.0).key("welcome").help("Welcome and walkthrough").on_press(|s: &mut Gui| s.open_welcome()))
    .child(ib(ui, theme_icon, 22.0).help(format!("Light / dark  {} Shift L", primary())).on_press(|s: &mut Gui| s.set_dark(!s.dark)));
  col()
    .key("sidebar")
    .w(SIDEBAR_W)
    .h_full()
    .min_h(0.0)
    .fill(ui.side)
    .border_sides([0.0, 1.0, 0.0, 0.0], ui.line)
    .hover_group()
    .child(top)
    .child(search)
    .child(nav)
    .child(label)
    .child(tree)
    .child(foot)
}

/// A row of the nav list (`.row`): icon, label, and a count or meta on the right.
fn nav_row(ui: &Ui, ic: &'static Icon, label: &str, right: Option<El>) -> El {
  let mut r = row()
    .h(30.0)
    .gap(10.0)
    .px(8.0)
    .radius(6.0)
    .continuous_corners()
    .items_center()
    .cursor(Cursor::Pointer)
    .hover(ui.hover)
    .hover_group()
    .child(icon(ic, 16.0).color(ui.text3).group_color(ui.text2))
    .child(text(label.to_string()).font(ui_font(14.0, 400.0)).color(ui.text2).group_color(ui.text).nowrap().grow(1.0));
  if let Some(e) = right {
    r = r.child(e);
  }
  r
}

fn workspace(s: &Gui, ui: &Ui, w: &Ws) -> El {
  let open = !s.folded.contains(&w.id);
  let current = s.ui.active.as_deref() == Some(w.id.as_str());
  let attn = w.panes.iter().filter(|p| p.attention).count();
  let (id1, id2, id3, id4) = (w.id.clone(), w.id.clone(), w.id.clone(), w.id.clone());
  let twisty = row()
    .w(18.0)
    .h(18.0)
    .radius(4.0)
    .items_center()
    .justify_center()
    .hover(ui.hover)
    .on_press(move |s: &mut Gui| {
      if !s.folded.remove(&id1) {
        s.folded.insert(id1.clone());
      }
    })
    .child(icon(&icons::CHEVRON_RIGHT, 12.0).color(ui.text3).icon_rotation(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }));
  let add = ib(ui, &icons::PLUS, 22.0)
    .group_opacity(0.0, 1.0)
    .help("New terminal here")
    .on_press(move |s: &mut Gui| s.new_pane(vec![], None, Some(crate::layout::Split::Right), Some(id2.clone())));
  let mut head = row()
    .key(format!("ws-{}", w.id))
    .h(30.0)
    .gap(6.0)
    .pl(4.0)
    .pr(6.0)
    .radius(6.0)
    .continuous_corners()
    .items_center()
    .cursor(Cursor::Pointer)
    .hover_group()
    .help(model::tilde(&w.cwd))
    .on_press(move |s: &mut Gui| s.select_workspace(&id3))
    .on_double_press(move |s: &mut Gui| s.ask(crate::gui::view::palette::Ask::RenameWorkspace(id4.clone())))
    .child(twisty)
    .child(icon(&icons::FOLDER, 15.0).color(ui.text3))
    .child(text(w.name.clone()).font(ui_font(14.0, 500.0)).color(if current { ui.text } else { ui.text2 }).group_color(ui.text).nowrap().truncate().grow(1.0))
    .child(add);
  head = if current { head.fill(ui.active) } else { head.hover(ui.hover) };
  if attn > 0 {
    head = head.child(count(ui, attn).key("count"));
  }
  let mut c = col().key(format!("wsc-{}", w.id)).mb(1.0).child(head);
  if open {
    let mut sub = col().pl(22.0);
    for p in &w.panes {
      let focused = current && w.focus.as_deref() == Some(p.id.as_str());
      let st = if p.attention { "Needs you" } else { model::state_text(&p.state) };
      let id = p.id.clone();
      let mut r = pane_row(ui, &icons::TERMINAL, model::pane_name(p), focused).key(format!("pr-{}", p.id)).help(format!("{} · {}", p.id, model::tilde(&p.cwd))).on_press(move |s: &mut Gui| s.focus_pane(&id));
      if !st.is_empty() {
        r = r.child(text(st).key("state").font(ui_font(12.0, 400.0)).color(if p.attention { ui.attn } else { ui.text3 }).nowrap());
      }
      sub = sub.child(r);
    }
    for b in &w.browsers {
      let focused = current && w.focus.as_deref() == Some(b.id.as_str());
      let id = b.id.clone();
      sub = sub.child(pane_row(ui, &icons::GLOBE, model::host_of(&b.url), focused).key(format!("pr-{}", b.id)).on_press(move |s: &mut Gui| s.focus_pane(&id)));
    }
    c = c.child(sub);
  }
  c
}

/// A pane under its workspace (`.p-row`).
fn pane_row(ui: &Ui, ic: &'static Icon, name: String, focused: bool) -> El {
  let r = row()
    .h(28.0)
    .gap(9.0)
    .px(8.0)
    .radius(6.0)
    .continuous_corners()
    .items_center()
    .cursor(Cursor::Pointer)
    .hover_group()
    .child(icon(ic, 14.0).color(ui.text3))
    .child(text(name).font(ui_font(13.5, 400.0)).color(if focused { ui.text } else { ui.text2 }).group_color(ui.text).nowrap().truncate().grow(1.0));
  if focused { r.fill(ui.hover) } else { r.hover(ui.hover) }
}
