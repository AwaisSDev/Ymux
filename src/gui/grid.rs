//! A pane's screen as the window draws it: resolved colours, attributes and
//! the cursor, taken from the pane's vt100 emulator under its lock, plus how
//! one line splits into background spans, text runs, drawn glyphs and
//! underlines. Nothing here depends on Rune, so it is unit tested directly.

use crate::gui::glyphs;

pub type Rgb = [u8; 3];

/// A terminal colour scheme (THEMES in the old web UI).
#[derive(Clone, Debug, PartialEq)]
pub struct TermPalette {
  pub fg: Rgb,
  pub bg: Rgb,
  pub cursor: Rgb,
  pub cursor_accent: Rgb,
  /// Selection fill, sRGB with alpha.
  pub selection: [u8; 4],
  /// black, red, green, yellow, blue, magenta, cyan, white, then the bright eight.
  pub ansi: [Rgb; 16],
}

impl TermPalette {
  /// xterm's 256 colours: the scheme's 16, a 6×6×6 cube, 24 greys.
  pub fn indexed(&self, i: u8) -> Rgb {
    match i {
      0..=15 => self.ansi[i as usize],
      16..=231 => {
        let i = i - 16;
        let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        [level(i / 36), level((i / 6) % 6), level(i % 6)]
      }
      _ => {
        let v = 8 + (i - 232) * 10;
        [v, v, v]
      }
    }
  }

  fn resolve(&self, c: vt100::Color, default: Rgb) -> Rgb {
    match c {
      vt100::Color::Default => default,
      vt100::Color::Idx(i) => self.indexed(i),
      vt100::Color::Rgb(r, g, b) => [r, g, b],
    }
  }
}

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
/// The first cell of a double-width character.
pub const WIDE: u8 = 8;
/// The second cell of a double-width character (draws nothing itself).
pub const CONT: u8 = 16;

/// One cell: its text is `line.text[start..start + len]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
  pub start: u32,
  pub len: u8,
  pub fg: Rgb,
  /// None: the terminal background (not drawn).
  pub bg: Option<Rgb>,
  pub flags: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Line {
  pub text: String,
  pub cells: Vec<Cell>,
}

impl Line {
  pub fn cell_text(&self, c: &Cell) -> &str {
    &self.text[c.start as usize..c.start as usize + c.len as usize]
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorShape {
  Block,
  Bar,
  Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CursorDraw {
  pub row: u16,
  pub col: u16,
  pub shape: CursorShape,
  pub blink: bool,
  /// Two cells wide (on a wide character).
  pub wide: bool,
}

/// Everything the window needs from one pane's emulator.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
  pub rows: u16,
  pub cols: u16,
  pub lines: Vec<Line>,
  /// None when hidden or scrolled back.
  pub cursor: Option<CursorDraw>,
  /// Lines scrolled back from the live screen.
  pub offset: usize,
  pub scrollback_len: usize,
  pub alt_screen: bool,
  pub app_cursor: bool,
  pub bracketed_paste: bool,
  /// The program asked for mouse reports.
  pub mouse: bool,
  pub mouse_sgr: bool,
  /// It wants releases too (VT200 mode and up).
  pub mouse_release: bool,
  /// It wants motion while a button is held (button- or any-motion mode).
  pub mouse_motion: bool,
}

/// The cursor the web UI used when a program asks for none: a blinking bar.
const DEFAULT_CURSOR: (CursorShape, bool) = (CursorShape::Bar, true);

fn cursor_shape(s: vt100::CursorStyle) -> (CursorShape, bool) {
  use vt100::CursorStyle as C;
  match s {
    C::Default => DEFAULT_CURSOR,
    C::BlinkBlock => (CursorShape::Block, true),
    C::SteadyBlock => (CursorShape::Block, false),
    C::BlinkUnderline => (CursorShape::Underline, true),
    C::SteadyUnderline => (CursorShape::Underline, false),
    C::BlinkVerticalBar => (CursorShape::Bar, true),
    C::SteadyVerticalBar => (CursorShape::Bar, false),
  }
}

/// Reads the screen `offset` lines back into the scrollback, leaving the
/// emulator where it was. Bold draws the bright variant of the first eight
/// colours (as xterm.js did), dim halves the colour toward the background,
/// inverse swaps foreground and background.
pub fn snapshot(screen: &mut vt100::Screen, offset: usize, pal: &TermPalette) -> Snapshot {
  let saved = screen.scrollback();
  screen.set_scrollback(offset);
  let offset = screen.scrollback();
  let (rows, cols) = screen.size();
  let (rows, cols) = (rows.get(), cols.get());
  let mut lines = Vec::with_capacity(rows as usize);
  for r in 0..rows {
    let mut line = Line { text: String::with_capacity(cols as usize), cells: Vec::with_capacity(cols as usize) };
    for c in 0..cols {
      let Some(cell) = screen.cell(r, c) else {
        line.cells.push(Cell { start: line.text.len() as u32, len: 0, fg: pal.fg, bg: None, flags: 0 });
        continue;
      };
      let mut fg_c = cell.fgcolor();
      if cell.bold() {
        if let vt100::Color::Idx(i @ 0..=7) = fg_c {
          fg_c = vt100::Color::Idx(i + 8);
        }
      }
      let mut fg = pal.resolve(fg_c, pal.fg);
      let mut bg = match cell.bgcolor() {
        vt100::Color::Default => None,
        b => Some(pal.resolve(b, pal.bg)),
      };
      if cell.inverse() {
        let new_bg = fg;
        fg = bg.unwrap_or(pal.bg);
        bg = Some(new_bg);
      }
      if cell.dim() {
        let under = bg.unwrap_or(pal.bg);
        fg = [0, 1, 2].map(|i| ((fg[i] as u16 + under[i] as u16) / 2) as u8);
      }
      let mut flags = 0;
      if cell.bold() {
        flags |= BOLD;
      }
      if cell.italic() {
        flags |= ITALIC;
      }
      if cell.underline() {
        flags |= UNDERLINE;
      }
      if cell.is_wide() {
        flags |= WIDE;
      }
      if cell.is_wide_continuation() {
        flags |= CONT;
      }
      let start = line.text.len() as u32;
      let s = cell.contents();
      // A cell holds one grapheme; cap pathological combining runs.
      let s = if s.len() > 255 { &s[..s.char_indices().take_while(|(i, _)| *i < 250).last().map(|(i, ch)| i + ch.len_utf8()).unwrap_or(0)] } else { s };
      line.text.push_str(s);
      line.cells.push(Cell { start, len: s.len() as u8, fg, bg, flags });
    }
    lines.push(line);
  }
  let (cr, cc) = screen.cursor_position();
  let cursor = (offset == 0 && !screen.hide_cursor() && cr < rows && cc < cols).then(|| {
    let (shape, blink) = cursor_shape(screen.cursor_style());
    let wide = lines.get(cr as usize).and_then(|l| l.cells.get(cc as usize)).is_some_and(|c| c.flags & WIDE != 0);
    CursorDraw { row: cr, col: cc, shape, blink, wide }
  });
  let scrollback_len = if screen.alternate_screen() { 0 } else { screen.scrollback_len() };
  use vt100::MouseProtocolMode as M;
  let mode = screen.mouse_protocol_mode();
  let mouse = mode != M::None;
  let mouse_sgr = screen.mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr;
  let snap = Snapshot {
    rows,
    cols,
    lines,
    cursor,
    offset,
    scrollback_len,
    alt_screen: screen.alternate_screen(),
    app_cursor: screen.application_cursor(),
    bracketed_paste: screen.bracketed_paste(),
    mouse,
    mouse_sgr,
    mouse_release: matches!(mode, M::PressRelease | M::ButtonMotion | M::AnyMotion),
    mouse_motion: matches!(mode, M::ButtonMotion | M::AnyMotion),
  };
  screen.set_scrollback(saved);
  snap
}

/// Columns `[start, end)` of a row's line drawn in one style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleRun {
  pub start: u16,
  pub end: u16,
  pub fg: Rgb,
  pub bold: bool,
  pub italic: bool,
}

/// A character drawn on its own at its column (`width` columns wide): wide
/// characters, emoji and anything outside ASCII, which may come from a
/// fallback font with another advance and must not move the columns after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pinned {
  pub col: u16,
  pub width: u16,
  pub text: String,
  pub fg: Rgb,
  pub bold: bool,
  pub italic: bool,
}

/// One line split for drawing as a grid row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineParts {
  /// One character per column: the ASCII text, a space for every other cell.
  pub text: String,
  pub styles: Vec<StyleRun>,
  pub pinned: Vec<Pinned>,
  /// Background spans `[col_start, col_end)`.
  pub bgs: Vec<(u16, u16, Rgb)>,
  /// Characters drawn as geometry (blocks, box drawing, braille).
  pub glyphs: Vec<(u16, char, Rgb)>,
  /// Underlines `[col_start, col_end)`.
  pub underlines: Vec<(u16, u16, Rgb)>,
}

/// Splits a line. ASCII is the row's own text, styled by runs (a run spans
/// the spaces between cells of its style); every other character is pinned
/// to its column or drawn as geometry.
pub fn line_parts(line: &Line) -> LineParts {
  let mut out = LineParts { text: String::with_capacity(line.cells.len()), ..Default::default() };
  for (i, cell) in line.cells.iter().enumerate() {
    let col = i as u16;
    if let Some(bg) = cell.bg {
      match out.bgs.last_mut() {
        Some((_, end, c)) if *end == col && *c == bg => *end = col + 1,
        _ => out.bgs.push((col, col + 1, bg)),
      }
    }
    if cell.flags & CONT != 0 {
      continue;
    }
    let w = if cell.flags & WIDE != 0 { 2 } else { 1 };
    if cell.flags & UNDERLINE != 0 {
      match out.underlines.last_mut() {
        Some((_, end, c)) if *end == col && *c == cell.fg => *end = col + w,
        _ => out.underlines.push((col, col + w, cell.fg)),
      }
    }
    let text = line.cell_text(cell);
    let bold = cell.flags & BOLD != 0;
    let italic = cell.flags & ITALIC != 0;
    let mut chars = text.chars();
    let (first, more) = (chars.next(), chars.next().is_some());
    match first {
      None | Some(' ') if !more => out.text.push(' '),
      Some(ch) if !more && glyphs::is_drawn(ch) => {
        out.text.push(' ');
        out.glyphs.push((col, ch, cell.fg));
      }
      Some(ch) if !more && ch.is_ascii_graphic() => {
        out.text.push(ch);
        match out.styles.last_mut() {
          Some(r) if r.fg == cell.fg && r.bold == bold && r.italic == italic => r.end = col + 1,
          _ => out.styles.push(StyleRun { start: col, end: col + 1, fg: cell.fg, bold, italic }),
        }
      }
      _ => {
        for _ in 0..w {
          out.text.push(' ');
        }
        out.pinned.push(Pinned { col, width: w, text: text.to_string(), fg: cell.fg, bold, italic });
      }
    }
  }
  out
}

/// A text selection in screen cells, inclusive at both ends, in the order
/// the mouse made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
  pub anchor: (u16, u16),
  pub head: (u16, u16),
}

impl Selection {
  fn ordered(&self) -> ((u16, u16), (u16, u16)) {
    if self.anchor <= self.head { (self.anchor, self.head) } else { (self.head, self.anchor) }
  }

  pub fn is_empty(&self) -> bool {
    self.anchor == self.head
  }

  /// The columns `[start, end)` selected on `row`.
  pub fn cols(&self, row: u16, cols: u16) -> Option<(u16, u16)> {
    let ((r0, c0), (r1, c1)) = self.ordered();
    if row < r0 || row > r1 {
      return None;
    }
    let start = if row == r0 { c0 } else { 0 };
    let end = if row == r1 { c1 + 1 } else { cols };
    (start < end).then_some((start, end.min(cols)))
  }

  /// The selected text: trailing blanks dropped, lines joined with `\n`
  /// except where a long line wrapped.
  pub fn text(&self, snap: &Snapshot) -> String {
    let ((r0, _), (r1, _)) = self.ordered();
    let mut out = String::new();
    for row in r0..=r1.min(snap.rows.saturating_sub(1)) {
      let Some((a, b)) = self.cols(row, snap.cols) else { continue };
      let line = &snap.lines[row as usize];
      let mut s = String::new();
      for cell in &line.cells[a as usize..(b as usize).min(line.cells.len())] {
        if cell.flags & CONT != 0 {
          continue;
        }
        let t = line.cell_text(cell);
        s.push_str(if t.is_empty() { " " } else { t });
      }
      if row > r0 {
        out.push('\n');
      }
      out.push_str(s.trim_end());
    }
    out
  }
}

/// The word around `col` (for a double click): letters, digits and the
/// characters paths and URLs are made of.
pub fn word_at(line: &Line, col: u16) -> (u16, u16) {
  let is_word = |c: &Cell| {
    let t = line.cell_text(c);
    t.chars().next().is_some_and(|ch| ch.is_alphanumeric() || "_-./~:@%+#?=&".contains(ch))
  };
  let n = line.cells.len() as u16;
  if col >= n || !is_word(&line.cells[col as usize]) {
    return (col, col);
  }
  let mut a = col;
  while a > 0 && is_word(&line.cells[a as usize - 1]) {
    a -= 1;
  }
  let mut b = col;
  while b + 1 < n && is_word(&line.cells[b as usize + 1]) {
    b += 1;
  }
  (a, b)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn pal() -> TermPalette {
    TermPalette {
      fg: [228, 228, 228],
      bg: [18, 18, 18],
      cursor: [228, 228, 228],
      cursor_accent: [18, 18, 18],
      selection: [255, 255, 255, 41],
      ansi: [[1, 1, 1], [2, 0, 0], [0, 2, 0], [3, 3, 0], [0, 0, 4], [5, 0, 5], [0, 6, 6], [7, 7, 7], [8, 8, 8], [9, 0, 0], [0, 10, 0], [11, 11, 0], [0, 0, 12], [13, 0, 13], [0, 14, 14], [15, 15, 15]],
    }
  }

  fn screen(bytes: &[u8], rows: u16, cols: u16) -> vt100::Parser {
    let mut p = vt100::Parser::new(std::num::NonZeroU16::new(rows).unwrap(), std::num::NonZeroU16::new(cols).unwrap(), 100);
    p.process(bytes);
    p
  }

  #[test]
  fn indexed_colours() {
    let p = pal();
    assert_eq!(p.indexed(1), [2, 0, 0]);
    assert_eq!(p.indexed(16), [0, 0, 0]);
    assert_eq!(p.indexed(196), [255, 0, 0]);
    assert_eq!(p.indexed(21), [0, 0, 255]);
    assert_eq!(p.indexed(232), [8, 8, 8]);
    assert_eq!(p.indexed(255), [238, 238, 238]);
  }

  #[test]
  fn colours_and_attributes() {
    let mut p = screen(b"\x1b[31mr\x1b[1;32mg\x1b[0;7mi\x1b[0;38;2;10;20;30;48;5;196mt\x1b[0;2;34md\x1b[0;3;4mu", 2, 10);
    let s = snapshot(p.screen_mut(), 0, &pal());
    let c = &s.lines[0].cells;
    assert_eq!(c[0].fg, [2, 0, 0]);
    assert_eq!(c[1].fg, [0, 10, 0], "bold green draws bright green");
    assert_eq!(c[1].flags & BOLD, BOLD);
    assert_eq!((c[2].fg, c[2].bg), ([18, 18, 18], Some([228, 228, 228])), "inverse swaps");
    assert_eq!((c[3].fg, c[3].bg), ([10, 20, 30], Some([255, 0, 0])));
    assert_eq!(c[4].fg, [9, 9, 11], "dim blends toward the background");
    assert_eq!(c[5].flags & (ITALIC | UNDERLINE), ITALIC | UNDERLINE);
  }

  #[test]
  fn cursor_follows_the_program() {
    let mut p = screen(b"ab", 2, 10);
    let s = snapshot(p.screen_mut(), 0, &pal());
    assert_eq!(s.cursor, Some(CursorDraw { row: 0, col: 2, shape: CursorShape::Bar, blink: true, wide: false }));
    p.process(b"\x1b[2 q");
    assert_eq!(snapshot(p.screen_mut(), 0, &pal()).cursor.unwrap().shape, CursorShape::Block);
    p.process(b"\x1b[?25l");
    assert_eq!(snapshot(p.screen_mut(), 0, &pal()).cursor, None);
  }

  #[test]
  fn scrollback_snapshot_leaves_the_screen_live() {
    let mut p = screen(b"1\r\n2\r\n3\r\n4\r\n5", 2, 10);
    let s = snapshot(p.screen_mut(), 2, &pal());
    assert_eq!(s.offset, 2);
    assert_eq!(s.scrollback_len, 3);
    assert_eq!(s.lines[0].text.trim(), "2");
    assert_eq!(s.cursor, None, "no cursor while scrolled back");
    assert_eq!(p.screen().scrollback(), 0);
    let s = snapshot(p.screen_mut(), 99, &pal());
    assert_eq!(s.offset, 3, "clamped to the scrollback");
  }

  #[test]
  fn ascii_is_the_line_others_are_pinned() {
    let mut p = screen("ab c\x1b[31mde\x1b[0m 中x▐▛█ é".as_bytes(), 1, 20);
    let s = snapshot(p.screen_mut(), 0, &pal());
    let parts = line_parts(&s.lines[0]);
    assert_eq!(parts.text.chars().count(), 20, "one character per column");
    assert_eq!(&parts.text[..10], "ab cde   x");
    let styles: Vec<(u16, u16)> = parts.styles.iter().map(|r| (r.start, r.end)).collect();
    assert_eq!(styles, vec![(0, 4), (4, 6), (9, 10)]);
    assert_eq!(parts.styles[1].fg, [2, 0, 0]);
    let pinned: Vec<(u16, u16, &str)> = parts.pinned.iter().map(|r| (r.col, r.width, r.text.as_str())).collect();
    assert_eq!(pinned, vec![(7, 2, "中"), (14, 1, "é")]);
    let glyphs: Vec<(u16, char)> = parts.glyphs.iter().map(|g| (g.0, g.1)).collect();
    assert_eq!(glyphs, vec![(10, '▐'), (11, '▛'), (12, '█')]);
  }

  #[test]
  fn backgrounds_and_underlines_merge() {
    let mut p = screen(b"\x1b[41mabc\x1b[42md\x1b[0m e\x1b[4mfg\x1b[0m", 1, 10);
    let s = snapshot(p.screen_mut(), 0, &pal());
    let parts = line_parts(&s.lines[0]);
    assert_eq!(parts.bgs, vec![(0, 3, [2, 0, 0]), (3, 4, [0, 2, 0])]);
    assert_eq!(parts.underlines, vec![(6, 8, [228, 228, 228])]);
  }

  #[test]
  fn selection_text_and_words() {
    let mut p = screen(b"hello world  \r\nsecond line", 2, 13);
    let s = snapshot(p.screen_mut(), 0, &pal());
    let sel = Selection { anchor: (1, 5), head: (0, 6) };
    assert_eq!(sel.cols(0, 13), Some((6, 13)));
    assert_eq!(sel.cols(1, 13), Some((0, 6)));
    assert_eq!(sel.text(&s), "world\nsecond");
    assert_eq!(word_at(&s.lines[0], 7), (6, 10));
    assert_eq!(word_at(&s.lines[0], 5), (5, 5));
  }

  #[test]
  fn wide_chars_copy_once() {
    let mut p = screen("a中b".as_bytes(), 1, 6);
    let s = snapshot(p.screen_mut(), 0, &pal());
    assert_eq!(s.lines[0].cells[1].flags & WIDE, WIDE);
    assert_eq!(s.lines[0].cells[2].flags & CONT, CONT);
    assert_eq!(Selection { anchor: (0, 0), head: (0, 5) }.text(&s), "a中b");
  }
}
