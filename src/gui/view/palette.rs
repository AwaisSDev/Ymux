//! The command palette (Ctrl K): commands in groups, an agents mode, and
//! questions the web UI asked with `prompt()` / `confirm()` (a command to
//! run, a URL, a new name, quitting).

use rune::{Cursor, Cx, El, Icon, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, icon, row, text, text_input};
use serde_json::{Value, json};

use crate::gui::icons;
use crate::gui::model::{self, AGENTS};
use crate::gui::theme::{Ui, ui_font};
use crate::gui::view::{kbd, primary};
use crate::gui::Gui;
use crate::layout::Split;

/// What the palette asks for instead of listing commands.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
  Command,
  Url,
  RenamePane(String),
  RenameWorkspace(String),
  Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
  Commands,
  Agents,
  Ask(Ask),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
  NewPane(Vec<String>, Split),
  NewWorkspace,
  OpenUrl(String),
  Ask(Ask),
  Jump,
  Usage,
  Walkthrough,
  Welcome,
  Zoom,
  ClosePane,
  ToggleSidebar,
  Theme,
  FontBigger,
  FontSmaller,
  FontReset,
  Cache(Value, &'static str),
  Rename(Ask, String),
  Quit,
  Cancel,
}

#[derive(Clone, Debug)]
pub struct Item {
  pub group: &'static str,
  pub icon: &'static Icon,
  pub label: String,
  pub key: Option<String>,
  pub action: Action,
}

pub struct Palette {
  pub mode: Mode,
  pub query: TextEdit,
  pub sel: usize,
}

impl Palette {
  pub fn new(agents: bool, query: &str) -> Palette {
    Palette { mode: if agents { Mode::Agents } else { Mode::Commands }, query: TextEdit::new(query), sel: 0 }
  }

  pub fn ask(ask: Ask, value: &str) -> Palette {
    Palette { mode: Mode::Ask(ask), query: TextEdit::new(value), sel: 0 }
  }

  pub fn placeholder(&self) -> &'static str {
    match &self.mode {
      Mode::Commands => "Search commands, run a program, or open a URL",
      Mode::Agents => "Start an agent",
      Mode::Ask(Ask::Command) => "Command to run",
      Mode::Ask(Ask::Url) => "Open URL",
      Mode::Ask(Ask::RenamePane(_)) => "Rename pane",
      Mode::Ask(Ask::RenameWorkspace(_)) => "Rename workspace",
      Mode::Ask(Ask::Quit) => "Quit YMUX and close every terminal?",
    }
  }
}

/// What the app looks like right now, for the labels that change with it.
pub struct Ctx {
  pub zoomed: bool,
  pub dark: bool,
}

fn item(group: &'static str, icon: &'static Icon, label: impl Into<String>, key: Option<&str>, action: Action) -> Item {
  Item { group, icon, label: label.into(), key: key.map(|k| k.replace("Ctrl", primary())), action }
}

fn agents() -> Vec<Item> {
  let mut v: Vec<Item> = AGENTS.iter().map(|(cmd, label)| item("New agent", &icons::TERMINAL, *label, None, Action::NewPane(vec![cmd.to_string()], Split::Right))).collect();
  v.push(item("New agent", &icons::TERMINAL, "Another command…", None, Action::Ask(Ask::Command)));
  v
}

fn commands(c: &Ctx) -> Vec<Item> {
  let mut v = vec![
    item("New", &icons::PLUS, "Terminal", Some("Ctrl ⇧ D"), Action::NewPane(vec![], Split::Right)),
    item("New", &icons::ROWS_2, "Terminal below", Some("Ctrl ⇧ E"), Action::NewPane(vec![], Split::Down)),
    item("New", &icons::FOLDER, "Workspace", Some("Ctrl ⇧ T"), Action::NewWorkspace),
    item("New", &icons::GLOBE, "Browser pane…", Some("Ctrl ⇧ B"), Action::Ask(Ask::Url)),
  ];
  v.extend(agents());
  v.extend([
    item("Go", &icons::BELL, "Jump to what needs you", Some("Ctrl ⇧ U"), Action::Jump),
    item("Go", &icons::CACHE, "Usage", None, Action::Usage),
    item("Pane", &icons::MAXIMIZE_2, if c.zoomed { "Unzoom pane" } else { "Zoom pane" }, Some("Ctrl ⇧ Z"), Action::Zoom),
    item("Pane", &icons::PENCIL, "Rename pane…", None, Action::Ask(Ask::RenamePane(String::new()))),
    item("Pane", &icons::PENCIL, "Rename workspace…", None, Action::Ask(Ask::RenameWorkspace(String::new()))),
    item("Pane", &icons::CLOSE, "Close pane", Some("Ctrl ⇧ W"), Action::ClosePane),
    item("View", &icons::SIDEBAR, "Toggle sidebar", Some("Ctrl ⇧ S"), Action::ToggleSidebar),
    item("View", if c.dark { &icons::SUN } else { &icons::MOON }, if c.dark { "Light theme" } else { "Dark theme" }, Some("Ctrl ⇧ L"), Action::Theme),
    item("View", &icons::PLUS, "Larger terminal text", Some("Ctrl +"), Action::FontBigger),
    item("View", &icons::MINUS, "Smaller terminal text", Some("Ctrl −"), Action::FontSmaller),
    item("View", &icons::ROTATE_CW, "Reset terminal text size", Some("Ctrl 0"), Action::FontReset),
    item("Cache", &icons::CACHE, "Optimize requests that have no cache breakpoints", None, Action::Cache(json!({"mode": "optimize"}), "Optimize mode on")),
    item("Cache", &icons::CACHE, "Observe only", None, Action::Cache(json!({"mode": "observe"}), "Observe mode on")),
    item("Cache", &icons::CACHE, "Keep idle panes' cache warm", None, Action::Cache(json!({"keepalive": true}), "Keep-alive on")),
    item("Cache", &icons::CACHE, "Stop keep-alive", None, Action::Cache(json!({"keepalive": false}), "Keep-alive off")),
    item("YMUX", &icons::PLAY, "Watch the walkthrough", None, Action::Walkthrough),
    item("YMUX", &icons::PLAY, "Show the welcome again", None, Action::Welcome),
    item("YMUX", &icons::CLOSE, "Quit YMUX", None, Action::Ask(Ask::Quit)),
  ]);
  v
}

fn looks_like_url(q: &str) -> bool {
  let l = q.to_ascii_lowercase();
  l.starts_with("http://") || l.starts_with("https://") || l.starts_with("localhost") || l.starts_with("127.0.0.1")
}

/// The palette's rows for `mode` and what is typed, as the old web UI's
/// renderPalette: matching commands, "Open <url>" first for a URL, and
/// "Run “…”" last for anything typed.
pub fn items(mode: &Mode, query: &str, c: &Ctx) -> Vec<Item> {
  let q = query.trim();
  if let Mode::Ask(ask) = mode {
    return match ask {
      Ask::Quit => vec![item("Quit", &icons::CLOSE, "Quit YMUX", None, Action::Quit), item("Quit", &icons::CLOSE, "Cancel", None, Action::Cancel)],
      _ if q.is_empty() => vec![],
      Ask::Command => vec![item("Run", &icons::TERMINAL, format!("Run “{q}”"), None, Action::NewPane(model::split_command(q), Split::Right))],
      Ask::Url => vec![item("Open", &icons::GLOBE, format!("Open {q}"), None, Action::OpenUrl(q.to_string()))],
      Ask::RenamePane(_) | Ask::RenameWorkspace(_) => vec![item("Rename", &icons::PENCIL, format!("Rename to “{q}”"), None, Action::Rename(ask.clone(), q.to_string()))],
    };
  }
  let all = if *mode == Mode::Agents { agents() } else { commands(c) };
  let ql = q.to_lowercase();
  let mut v: Vec<Item> = all.into_iter().filter(|i| ql.is_empty() || format!("{} {}", i.group, i.label).to_lowercase().contains(&ql)).collect();
  if !q.is_empty() {
    if looks_like_url(q) {
      v.insert(0, item("Open", &icons::GLOBE, format!("Open {q}"), None, Action::OpenUrl(q.to_string())));
    }
    v.push(item("Run", &icons::TERMINAL, format!("Run “{q}”"), None, Action::NewPane(model::split_command(q), Split::Right)));
  }
  v
}

fn current_items(s: &Gui) -> Vec<Item> {
  match &s.palette {
    Some(p) => items(&p.mode, &p.query.text, &Ctx { zoomed: s.zoomed, dark: s.dark }),
    None => vec![],
  }
}

/// Runs the selected row (or the row at `at`).
pub fn run_selected(s: &mut Gui, at: Option<usize>, tx: &mut Tx) {
  let list = current_items(s);
  let Some(p) = s.palette.as_ref() else { return };
  let Some(it) = list.get(at.unwrap_or(p.sel)).cloned() else { return };
  s.palette = None;
  s.run_action(it.action, tx);
}

pub fn key(s: &mut Gui, ev: &KeyEvent, tx: &mut Tx) -> bool {
  let n = current_items(s).len();
  let Some(p) = s.palette.as_mut() else { return false };
  match ev.key {
    Key::Escape => {
      s.palette = None;
      s.refocus();
      true
    }
    Key::Down => {
      p.sel = (p.sel + 1).min(n.saturating_sub(1));
      tx.scroll_into_view(format!("pal-{}", p.sel));
      true
    }
    Key::Up => {
      p.sel = p.sel.saturating_sub(1);
      tx.scroll_into_view(format!("pal-{}", p.sel));
      true
    }
    Key::Enter => {
      run_selected(s, None, tx);
      true
    }
    _ => false,
  }
}

pub fn view(s: &Gui, ui: &Ui, cx: &mut Cx<Gui>) -> El {
  let Some(p) = &s.palette else { return el() };
  let (ww, wh) = cx.window_size();
  let list = current_items(s);
  let sel = p.sel.min(list.len().saturating_sub(1));
  let field = text_input(&p.query, ui_font(15.0, 400.0))
    .key("palette-input")
    .single_line()
    .autofocus()
    .grow(1.0)
    .color(ui.text)
    .placeholder(p.placeholder(), ui.text3)
    .on_edit(|s: &mut Gui| &mut s.palette.as_mut().expect("palette open").query)
    .on_input_change(|s: &mut Gui, _| {
      if let Some(p) = s.palette.as_mut() {
        p.sel = 0;
      }
    });
  let input = row()
    .h(51.0)
    .px(16.0)
    .gap(10.0)
    .items_center()
    .border_sides([0.0, 0.0, 1.0, 0.0], ui.line)
    .child(icon(&icons::SEARCH, 16.0).color(ui.text3))
    .child(field);
  let mut rows = col().padding(6.0);
  let mut group = "";
  for (i, it) in list.iter().enumerate() {
    if it.group != group {
      group = it.group;
      rows = rows.child(row().pt(8.0).px(10.0).pb(4.0).child(text(group).font(ui_font(11.5, 500.0)).color(ui.text3)));
    }
    let on = i == sel;
    let mut r = row()
      .key(format!("pal-{i}"))
      .h(34.0)
      .px(10.0)
      .gap(10.0)
      .radius(6.0)
      .continuous_corners()
      .items_center()
      .cursor(Cursor::Pointer)
      .on_hover(move |s: &mut Gui| {
        if let Some(p) = s.palette.as_mut() {
          p.sel = i;
        }
      })
      .on_press_tx(move |s: &mut Gui, tx| run_selected(s, Some(i), tx))
      .child(icon(it.icon, 15.0).color(if on { ui.text2 } else { ui.text3 }))
      .child(text(it.label.clone()).font(ui_font(14.0, 400.0)).color(if on { ui.text } else { ui.text2 }).nowrap().truncate().grow(1.0));
    if on {
      r = r.fill(ui.active);
    }
    if let Some(k) = &it.key {
      r = r.child(kbd(ui, k));
    }
    rows = rows.child(r);
  }
  let w = 600.0_f32.min(ww * 0.92);
  let bx = col()
    .key("palette")
    .w(w)
    .fill(ui.raise)
    .radius(12.0)
    .continuous_corners()
    .border(1.0, ui.line)
    .shadow(18.0, 50.0, ui.shadow)
    .clip_rounded(12.0)
    .child(input)
    .child(col().max_h(wh * 0.52).scroll(ScrollSpec::default()).child(rows));
  overlay(ui, ww, wh, bx).modal(true, |s: &mut Gui| {
    s.palette = None;
    s.refocus();
  })
}

/// The dimmed layer behind a dialog (`.overlay`): the dialog 13% down,
/// centred.
pub fn overlay(ui: &Ui, ww: f32, wh: f32, child: El) -> El {
  col().key("overlay").w(ww).h(wh).fill(ui.overlay).items_center().pt(wh * 0.13).raise().clip_rounded(0.0).absolute(0.0, 0.0).child(child)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn labels(v: &[Item]) -> Vec<String> {
    v.iter().map(|i| i.label.clone()).collect()
  }

  const C: Ctx = Ctx { zoomed: false, dark: true };

  #[test]
  fn groups_and_filter_match_the_web_ui() {
    let all = items(&Mode::Commands, "", &C);
    let groups: Vec<&str> = all.iter().map(|i| i.group).fold(Vec::new(), |mut v, g| {
      if v.last() != Some(&g) {
        v.push(g);
      }
      v
    });
    assert_eq!(groups, ["New", "New agent", "Go", "Pane", "View", "Cache", "YMUX"]);
    assert!(labels(&all).contains(&"Light theme".to_string()));
    let v = items(&Mode::Commands, "zoom", &C);
    assert_eq!(labels(&v), ["Zoom pane", "Run “zoom”"]);
    assert_eq!(items(&Mode::Commands, "", &Ctx { zoomed: true, dark: false }).iter().find(|i| i.group == "Pane").unwrap().label, "Unzoom pane");
  }

  #[test]
  fn typed_urls_open_and_anything_runs() {
    let v = items(&Mode::Commands, "localhost:3000", &C);
    assert_eq!(v[0].action, Action::OpenUrl("localhost:3000".into()));
    assert_eq!(v.last().unwrap().action, Action::NewPane(vec!["localhost:3000".into()], Split::Right));
    let v = items(&Mode::Agents, "claude", &C);
    assert_eq!(labels(&v), ["Claude Code", "Run “claude”"]);
    assert_eq!(v[0].action, Action::NewPane(vec!["claude".into()], Split::Right));
  }

  #[test]
  fn questions() {
    assert!(items(&Mode::Ask(Ask::Command), "  ", &C).is_empty());
    let v = items(&Mode::Ask(Ask::Command), "npm run dev", &C);
    assert_eq!(v[0].action, Action::NewPane(vec!["npm".into(), "run".into(), "dev".into()], Split::Right));
    let v = items(&Mode::Ask(Ask::RenamePane("p2".into())), "tests", &C);
    assert_eq!(v[0].action, Action::Rename(Ask::RenamePane("p2".into()), "tests".into()));
    assert_eq!(items(&Mode::Ask(Ask::Quit), "", &C)[0].action, Action::Quit);
  }
}
