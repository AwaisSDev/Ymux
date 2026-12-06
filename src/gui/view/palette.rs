//! The command palette (Ctrl K): commands, panes and agents in groups.

use rune::{KeyEvent, Tx};

use crate::gui::Gui;

pub struct Palette {
  pub agents: bool,
  pub query: String,
  pub sel: usize,
}

impl Palette {
  pub fn new(agents: bool, query: &str) -> Palette {
    Palette { agents, query: query.to_string(), sel: 0 }
  }
}

pub fn key(s: &mut Gui, ev: &KeyEvent, _tx: &mut Tx) -> bool {
  if matches!(ev.key, rune::Key::Escape) {
    s.palette = None;
    return true;
  }
  false
}
