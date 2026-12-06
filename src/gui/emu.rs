//! The window's own emulator for one pane, fed the bytes the pane prints.
//!
//! The pane keeps its vt100 screen for the CLI, `ymux wait` and the TUI.
//! The window draws from this one instead (alacritty_terminal), because it
//! reflows: lines that wrapped join again when the pane gets wider, and long
//! lines wrap instead of being cut when it gets narrower, scrollback
//! included. It also honours synchronized updates, so a program's frame is
//! drawn whole.

use std::time::Instant;

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line as Row};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape as Shape, CursorStyle, NamedColor, Processor, StdSyncHandler};

use crate::gui::grid::{BOLD, CONT, Cell, CursorDraw, CursorShape, ITALIC, Line, Rgb, Snapshot, TermPalette, UNDERLINE, WIDE};

/// As much scrollback as the pane's own screen keeps.
const HISTORY: usize = crate::pane::SCROLLBACK;

#[derive(Clone, Copy)]
struct Size {
  rows: usize,
  cols: usize,
}

impl Size {
  fn new(rows: u16, cols: u16) -> Size {
    Size { rows: rows.max(1) as usize, cols: cols.max(2) as usize }
  }
}

impl Dimensions for Size {
  fn total_lines(&self) -> usize {
    self.rows
  }
  fn screen_lines(&self) -> usize {
    self.rows
  }
  fn columns(&self) -> usize {
    self.cols
  }
}

pub struct Emu {
  term: Term<VoidListener>,
  parser: Processor<StdSyncHandler>,
}

impl Emu {
  pub fn new(rows: u16, cols: u16) -> Emu {
    // A program that asks for no cursor shape gets the web UI's blinking bar.
    let config = Config { scrolling_history: HISTORY, default_cursor_style: CursorStyle { shape: Shape::Beam, blinking: true }, ..Config::default() };
    Emu { term: Term::new(config, &Size::new(rows, cols), VoidListener), parser: Processor::new() }
  }

  /// Answers to queries (cursor position, colours) are dropped: the pane's
  /// program already has a terminal answering it.
  pub fn feed(&mut self, bytes: &[u8]) {
    self.parser.advance(&mut self.term, bytes);
  }

  pub fn size(&self) -> (u16, u16) {
    (self.term.screen_lines() as u16, self.term.columns() as u16)
  }

  pub fn resize(&mut self, rows: u16, cols: u16) {
    let before = self.term.history_size();
    let size = Size::new(rows, cols);
    self.term.resize(size);
    // Rewrapping keeps the screen's bottom rows, so new rows push the top
    // into the scrollback even with blank rows under the cursor. Take those
    // rows back (dropping only blank rows at the bottom, then pulling the
    // same number from the scrollback), as a terminal with room would.
    let pushed = self.term.history_size().saturating_sub(before);
    if pushed == 0 || self.term.mode().contains(TermMode::ALT_SCREEN) {
      return;
    }
    let grid = self.term.grid();
    let cursor = grid.cursor.point.line.0.max(0) as usize;
    let blank = (cursor + 1..size.rows).rev().take_while(|&r| grid[Row(r as i32)].is_clear()).count();
    let back = pushed.min(blank);
    if back > 0 {
      self.term.resize(Size { rows: size.rows - back, cols: size.cols });
      self.term.resize(size);
    }
  }

  /// While a synchronized update is open: when to draw it anyway.
  pub fn sync_deadline(&self) -> Option<Instant> {
    self.parser.sync_timeout().sync_timeout()
  }

  pub fn end_sync(&mut self) {
    self.parser.stop_sync(&mut self.term);
  }

  /// The program asked for focus in/out reports (`?1004`).
  pub fn focus_reports(&self) -> bool {
    self.term.mode().contains(TermMode::FOCUS_IN_OUT)
  }

  fn rgb(&self, c: Color, bold: bool, pal: &TermPalette) -> Option<Rgb> {
    let indexed = |i: u8| {
      // Bold draws the bright variant of the first eight colours.
      let i = if bold && i < 8 { i + 8 } else { i };
      self.term.colors()[i as usize].map(|c| [c.r, c.g, c.b]).unwrap_or_else(|| pal.indexed(i))
    };
    match c {
      Color::Spec(c) => Some([c.r, c.g, c.b]),
      Color::Indexed(i) => Some(indexed(i)),
      Color::Named(n) => match n as usize {
        i @ 0..=15 => Some(indexed(i as u8)),
        // The dim eight, as their normal colour (DIM blends it below).
        i @ 259..=266 => Some(indexed((i - 259) as u8)),
        _ if n == NamedColor::Background => None,
        _ => Some(pal.fg),
      },
    }
  }

  /// The screen `offset` lines back into the scrollback (clamped), in the
  /// window's terms. Bold draws the bright variant of the first eight
  /// colours (as xterm.js did), dim halves the colour toward the
  /// background, inverse swaps foreground and background.
  pub fn snapshot(&self, offset: usize, pal: &TermPalette) -> Snapshot {
    let grid = self.term.grid();
    let mode = *self.term.mode();
    let alt = mode.contains(TermMode::ALT_SCREEN);
    let scrollback_len = if alt { 0 } else { grid.history_size() };
    let offset = offset.min(scrollback_len);
    let (rows, cols) = (grid.screen_lines(), grid.columns());
    let mut lines = Vec::with_capacity(rows);
    for r in 0..rows {
      let row = &grid[Row(r as i32 - offset as i32)];
      let mut line = Line { text: String::with_capacity(cols), cells: Vec::with_capacity(cols) };
      for c in 0..cols {
        let cell = &row[Column(c)];
        let f = cell.flags;
        let bold = f.contains(Flags::BOLD);
        let mut fg = self.rgb(cell.fg, bold, pal).unwrap_or(pal.fg);
        let mut bg = self.rgb(cell.bg, false, pal);
        if f.contains(Flags::INVERSE) {
          let new_bg = fg;
          fg = bg.unwrap_or(pal.bg);
          bg = Some(new_bg);
        }
        if f.contains(Flags::DIM) {
          let under = bg.unwrap_or(pal.bg);
          fg = [0, 1, 2].map(|i| ((fg[i] as u16 + under[i] as u16) / 2) as u8);
        }
        let mut flags = 0;
        if bold {
          flags |= BOLD;
        }
        if f.contains(Flags::ITALIC) {
          flags |= ITALIC;
        }
        if f.intersects(Flags::ALL_UNDERLINES) {
          flags |= UNDERLINE;
        }
        if f.contains(Flags::WIDE_CHAR) {
          flags |= WIDE;
        }
        if f.contains(Flags::WIDE_CHAR_SPACER) {
          flags |= CONT;
        }
        let start = line.text.len() as u32;
        // Blank cells (and tab stops, the spacer before a wrapped wide
        // character, hidden text) hold no text, as vt100's did.
        let blank = f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) || (matches!(cell.c, ' ' | '\t') && cell.zerowidth().is_none());
        if !blank {
          line.text.push(cell.c);
          // A cell holds one grapheme; cap pathological combining runs.
          for &z in cell.zerowidth().unwrap_or(&[]) {
            if line.text.len() - start as usize + z.len_utf8() > 250 {
              break;
            }
            line.text.push(z);
          }
        }
        line.cells.push(Cell { start, len: (line.text.len() - start as usize) as u8, fg, bg, flags });
      }
      lines.push(line);
    }
    let point = grid.cursor.point;
    let style = self.term.cursor_style();
    let shape = match style.shape {
      Shape::Block | Shape::HollowBlock => Some(CursorShape::Block),
      Shape::Underline => Some(CursorShape::Underline),
      Shape::Beam => Some(CursorShape::Bar),
      Shape::Hidden => None,
    };
    let (cr, mut cc) = (point.line.0, point.column.0);
    if lines.get(cr.max(0) as usize).and_then(|l| l.cells.get(cc)).is_some_and(|c| c.flags & CONT != 0) {
      cc = cc.saturating_sub(1);
    }
    let cursor = shape.filter(|_| offset == 0 && mode.contains(TermMode::SHOW_CURSOR) && cr >= 0 && (cr as usize) < rows && cc < cols).map(|shape| {
      let wide = lines[cr as usize].cells[cc].flags & WIDE != 0;
      CursorDraw { row: cr as u16, col: cc as u16, shape, blink: style.blinking, wide }
    });
    Snapshot {
      rows: rows as u16,
      cols: cols as u16,
      lines,
      cursor,
      offset,
      scrollback_len,
      alt_screen: alt,
      app_cursor: mode.contains(TermMode::APP_CURSOR),
      bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
      mouse: mode.intersects(TermMode::MOUSE_MODE),
      mouse_sgr: mode.contains(TermMode::SGR_MOUSE),
      // xterm's 1000 and up all report releases.
      mouse_release: mode.intersects(TermMode::MOUSE_MODE),
      mouse_motion: mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn pal() -> TermPalette {
    TermPalette { fg: [228; 3], bg: [18; 3], cursor: [228; 3], cursor_accent: [18; 3], selection: [255, 255, 255, 41], ansi: [[0; 3]; 16] }
  }

  fn text(e: &Emu, offset: usize) -> Vec<String> {
    e.snapshot(offset, &pal()).lines.iter().map(|l| crate::gui::grid::line_parts(l).text.trim_end().to_string()).collect()
  }

  #[test]
  fn narrowing_then_widening_keeps_long_lines() {
    let mut e = Emu::new(4, 20);
    e.feed(b"$ echo 0123456789abcdef\r\n0123456789abcdef\r\n$ ");
    assert_eq!(text(&e, 0), ["$ echo 0123456789abc", "def", "0123456789abcdef", "$"]);
    e.resize(4, 8);
    assert_eq!(text(&e, 0), ["9abcdef", "01234567", "89abcdef", "$"], "rewrapped, not cut");
    assert_eq!(e.snapshot(0, &pal()).scrollback_len, 2, "the top went into the scrollback, rewrapped too");
    assert_eq!(text(&e, 2), ["$ echo 0", "12345678", "9abcdef", "01234567"]);
    e.resize(4, 20);
    assert_eq!(text(&e, 0), ["$ echo 0123456789abc", "def", "0123456789abcdef", "$"]);
    e.resize(4, 30);
    assert_eq!(text(&e, 0), ["$ echo 0123456789abcdef", "0123456789abcdef", "$", ""]);
    let c = e.snapshot(0, &pal()).cursor.unwrap();
    assert_eq!((c.row, c.col), (2, 2), "the cursor moves with its line");
  }

  #[test]
  fn rewrapping_uses_the_room_below_first() {
    let mut e = Emu::new(8, 20);
    e.feed(b"0123456789abcdefghi\r\n0123456789abcdefghi\r\n$ ");
    e.resize(8, 10);
    assert_eq!(text(&e, 0), ["0123456789", "abcdefghi", "0123456789", "abcdefghi", "$", "", "", ""], "nothing pushed into the scrollback");
    assert_eq!(e.snapshot(0, &pal()).scrollback_len, 0);
    let c = e.snapshot(0, &pal()).cursor.unwrap();
    assert_eq!((c.row, c.col), (4, 2));
    e.resize(8, 20);
    assert_eq!(text(&e, 0), ["0123456789abcdefghi", "0123456789abcdefghi", "$", "", "", "", "", ""]);
  }

  #[test]
  fn rewrapping_keeps_what_is_drawn_under_the_cursor() {
    // A prompt box drawn below the cursor, as some agents' UIs do.
    let mut e = Emu::new(6, 20);
    e.feed(b"0123456789abcdefghi\r\n> \r\n\r\n\r\nstatus line\x1b[2;3H");
    e.resize(6, 10);
    let t = text(&e, 0);
    assert_eq!(t.iter().filter(|l| l.as_str() == "status lin").count(), 1, "{t:?}");
    assert!(t.iter().any(|l| l == ">"), "{t:?}");
  }

  #[test]
  fn synchronized_updates_draw_whole() {
    let mut e = Emu::new(2, 10);
    e.feed(b"\x1b[?2026hhalf");
    assert_eq!(text(&e, 0)[0], "");
    assert!(e.sync_deadline().is_some());
    e.feed(b" done\x1b[?2026l");
    assert_eq!(text(&e, 0)[0], "half done");
    e.feed(b"\x1b[?2026h!");
    e.end_sync();
    assert_eq!(text(&e, 0)[0], "half done!", "drawn when the update times out");
  }

  #[test]
  fn modes() {
    let mut e = Emu::new(2, 10);
    let s = e.snapshot(0, &pal());
    assert!(!s.mouse && !s.app_cursor && !s.bracketed_paste && !s.alt_screen && !e.focus_reports());
    e.feed(b"\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1004h\x1b[?1049h");
    let s = e.snapshot(0, &pal());
    assert!(s.app_cursor && s.bracketed_paste && s.alt_screen && e.focus_reports());
    assert!(s.mouse && s.mouse_sgr && s.mouse_release && s.mouse_motion);
    e.feed(b"\x1b[?1002l\x1b[?1000h");
    let s = e.snapshot(0, &pal());
    assert!(s.mouse && s.mouse_release && !s.mouse_motion);
  }
}
