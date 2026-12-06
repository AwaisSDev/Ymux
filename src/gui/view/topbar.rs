//! The top bar (`#topbar`): breadcrumbs, split right, split down, zoom, New.

use rune::{Cursor, El, el, icon, row, text};

use crate::gui::Gui;
use crate::gui::icons;
use crate::gui::model;
use crate::gui::theme::{Ui, mono_font, ui_font};
use crate::gui::view::{TOPBAR_H, ib, primary};
use crate::layout::Split;

pub fn topbar(s: &Gui, ui: &Ui) -> El {
  let mut bar = row().key("topbar").h(TOPBAR_H).pl(14.0).pr(10.0).gap(6.0).items_center().border_sides([0.0, 0.0, 1.0, 0.0], ui.line);
  if !s.sidebar {
    bar = bar.child(ib(ui, &icons::SIDEBAR, 28.0).help(format!("Show sidebar  {} Shift S", primary())).on_press(|s: &mut Gui| s.toggle_sidebar()));
  }
  bar = bar.child(crumbs(s, ui));
  let p = primary();
  let zoom = ib(ui, &icons::MAXIMIZE_2, 28.0).help(format!("Zoom pane  {p} Shift Z")).on_press(|s: &mut Gui| s.zoomed = !s.zoomed);
  let zoom = if s.zoomed { zoom.fill(ui.active) } else { zoom };
  let new = row()
    .h(28.0)
    .gap(6.0)
    .pl(9.0)
    .pr(10.0)
    .radius(10.0)
    .continuous_corners()
    .border(1.0, ui.line2)
    .items_center()
    .justify_center()
    .cursor(Cursor::Pointer)
    .hover(ui.hover)
    .help("New terminal or agent")
    .on_press(|s: &mut Gui| s.open_palette(false))
    .child(row().w(14.0).h(14.0).items_center().justify_center().child(icon(&icons::PLUS, 14.0).color(ui.text2)))
    .child(text("New").font(ui_font(13.0, 500.0)).color(ui.text).nowrap());
  bar.child(
    row()
      .gap(2.0)
      .items_center()
      .child(ib(ui, &icons::COLUMNS_2, 28.0).help(format!("Split right  {p} Shift D")).on_press(|s: &mut Gui| s.new_pane(vec![], None, Some(Split::Right), None)))
      .child(ib(ui, &icons::ROWS_2, 28.0).help(format!("Split down  {p} Shift E")).on_press(|s: &mut Gui| s.new_pane(vec![], None, Some(Split::Down), None)))
      .child(zoom)
      .child(el().w(1.0).h(18.0).mx(6.0).fill(ui.line2))
      .child(new),
  )
}

fn crumbs(s: &Gui, ui: &Ui) -> El {
  let mut c = row().grow(1.0).min_w(0.0).gap(4.0).items_center();
  let Some(w) = s.ui.active_ws() else { return c };
  let crumb = |t: String, strong: bool| {
    let mut label = text(t).font(ui_font(13.5, if strong { 500.0 } else { 400.0 })).color(if strong { ui.text } else { ui.text3 }).nowrap().truncate();
    if !strong {
      // `.c.click:hover`: the workspace crumb renames on a double click.
      label = label.group_color(ui.text2);
    }
    row().px(6.0).py(3.0).radius(5.0).min_w(0.0).shrink().child(label)
  };
  let id = w.id.clone();
  c = c.child(
    crumb(w.name.clone(), false)
      .key("crumb-ws")
      .hover_group()
      .hover(ui.hover)
      .cursor(rune::Cursor::Pointer)
      .help("Double-click to rename")
      .on_double_press(move |s: &mut Gui| s.ask(crate::gui::view::palette::Ask::RenameWorkspace(id.clone()))),
  );
  let focus = w.focus.as_deref();
  let p = focus.and_then(|f| w.panes.iter().find(|p| p.id == f));
  let b = focus.and_then(|f| w.browsers.iter().find(|b| b.id == f));
  let name = p.map(model::pane_name).or_else(|| b.map(|b| model::host_of(&b.url)));
  if let Some(n) = name {
    c = c.child(text("/").font(ui_font(13.5, 400.0)).color(ui.text3.alpha(ui.text3.a * 0.6))).child(crumb(n, true));
  }
  if let Some(br) = p.and_then(|p| p.branch.clone()) {
    c = c.child(
      row()
        .ml(8.0)
        .gap(5.0)
        .items_center()
        .child(icon(&icons::GIT_BRANCH, 13.0).color(ui.text3))
        .child(text(br).font(mono_font(12.0, 400.0)).color(ui.text3).nowrap()),
    );
  }
  c
}
