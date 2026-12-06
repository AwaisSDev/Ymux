//! Draws a pane's snapshot with Rune's terminal `grid`: each row is the
//! line's ASCII text with style spans, pinned cells for everything else,
//! background fills, and a vector layer for drawn glyphs and underlines.
//! Rows are built once and handed back unchanged while their line is, so
//! output that changes one line reshapes one line.

use std::rc::Rc;

use rune::{Color, El, GridRow, Shape, Span, TextStyle, canvas, el, text};

use crate::gui::glyphs::{self, Prim};
use crate::gui::grid::{CursorShape, Line, Selection, Snapshot, line_parts};
use crate::gui::theme::{mono_font, rgb, rgba};

/// Cell size in points, rounded to whole device pixels so rows and columns
/// never fall between pixels (no seams between backgrounds or blocks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
  pub size: f32,
  pub cell_w: f32,
  pub cell_h: f32,
  /// Letter spacing that makes the font's advance exactly `cell_w`.
  pub tracking: f32,
  /// One device pixel in points.
  pub px: f32,
}

/// Geist Mono's advance is 0.6 em and its line (ascent + descent) 1.3 em;
/// `line height 1.0` means the cell is the font's own line, as xterm.js.
pub const ADVANCE_EM: f32 = 0.6;
pub const LINE_EM: f32 = 1.3;

impl Metrics {
  pub fn new(size: f32, scale: f32, advance: f32) -> Metrics {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let px = 1.0 / scale;
    // xterm.js floors the advance to device pixels; so does the window, so
    // text sets as tightly as it did in the web UI.
    let cell_w = ((advance * scale).floor() / scale).max(px);
    let cell_h = ((size * LINE_EM * scale).round() / scale).max(px);
    Metrics { size, cell_w, cell_h, tracking: cell_w - advance, px }
  }

  /// Rows and columns that fit `w` × `h` points.
  pub fn fit(&self, w: f32, h: f32) -> (u16, u16) {
    let rows = (h / self.cell_h).floor().max(1.0) as u16;
    let cols = (w / self.cell_w).floor().max(1.0) as u16;
    (rows, cols)
  }

  /// The cell under a point, clamped into the grid.
  pub fn cell_at(&self, x: f32, y: f32, rows: u16, cols: u16) -> (u16, u16) {
    let r = (y / self.cell_h).floor().clamp(0.0, rows.saturating_sub(1) as f32) as u16;
    let c = (x / self.cell_w).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
    (r, c)
  }

  pub fn font(&self, bold: bool, italic: bool) -> TextStyle {
    let mut f = mono_font(self.size, if bold { 600.0 } else { 400.0 });
    f.line_height = self.cell_h;
    f.tracking = self.tracking;
    f.italic = italic;
    f
  }
}

fn push(shape: Shape, p: Prim, dx: f32, color: Color) -> Shape {
  match p {
    Prim::Rect(r, a) => shape.rect([r[0] + dx, r[1], r[2], r[3]], if a < 1.0 { color.alpha(color.a * a) } else { color }),
    Prim::Fill(pts) => shape.fill(pts.into_iter().map(|[x, y]| [x + dx, y]).collect::<Vec<_>>(), color),
    Prim::Stroke(pts, w) => shape.stroke(pts.into_iter().map(|[x, y]| [x + dx, y]).collect::<Vec<_>>(), w, color),
  }
}

/// One terminal row.
pub fn row(line: &Line, m: &Metrics) -> GridRow {
  let parts = line_parts(line);
  let spans = parts
    .styles
    .iter()
    .map(|r| {
      let mut sp = Span::new(r.start as usize, r.end as usize).color(rgb(r.fg));
      if r.bold {
        sp = sp.bold();
      }
      if r.italic {
        sp = sp.italic();
      }
      sp
    })
    .collect();
  let mut row = GridRow::new(parts.text, spans, m.font(false, false));
  for p in parts.pinned {
    row = row.cell(p.col, p.width, p.text, m.font(p.bold, p.italic), rgb(p.fg));
  }
  for (a, b, c) in &parts.bgs {
    row = row.fill(*a, *b, rgb(*c));
  }
  let mut shape = Shape::new();
  for (col, ch, c) in &parts.glyphs {
    for p in glyphs::prims(*ch, m.cell_w, m.cell_h, m.px) {
      shape = push(shape, p, *col as f32 * m.cell_w, rgb(*c));
    }
  }
  let uy = (m.cell_h - m.px * 2.0).max(0.0);
  for (a, b, c) in &parts.underlines {
    shape = shape.rect([*a as f32 * m.cell_w, uy, (*b - *a) as f32 * m.cell_w, m.px.max(1.0)], rgb(*c));
  }
  row.shape(shape)
}

/// Built rows of one pane, kept while their lines are unchanged.
#[derive(Default)]
pub struct RowCache {
  key: Option<[u32; 4]>,
  rows: Vec<(Line, Rc<GridRow>)>,
}

impl RowCache {
  /// Rebuilds the rows whose line changed (all of them when the metrics did).
  pub fn update(&mut self, snap: &Snapshot, m: &Metrics) {
    let key = [m.size.to_bits(), m.cell_w.to_bits(), m.cell_h.to_bits(), m.px.to_bits()];
    if self.key != Some(key) {
      self.key = Some(key);
      self.rows.clear();
    }
    self.rows.truncate(snap.lines.len());
    for (i, line) in snap.lines.iter().enumerate() {
      match self.rows.get_mut(i) {
        Some((l, _)) if l == line => {}
        Some(slot) => *slot = (line.clone(), Rc::new(row(line, m))),
        None => self.rows.push((line.clone(), Rc::new(row(line, m)))),
      }
    }
  }

  pub fn rows(&self) -> Vec<Rc<GridRow>> {
    self.rows.iter().map(|(_, r)| r.clone()).collect()
  }
}

/// The cursor: a block (with the character under it in the accent colour),
/// a 2-point bar, or an underline. `on` is the blink phase.
fn cursor(snap: &Snapshot, m: &Metrics, color: Color, accent: Color, focused: bool, on: bool) -> Option<El> {
  let c = snap.cursor?;
  if focused && c.blink && !on {
    return None;
  }
  let x = c.col as f32 * m.cell_w;
  let y = c.row as f32 * m.cell_h;
  let w = if c.wide { m.cell_w * 2.0 } else { m.cell_w };
  // An unfocused pane shows a hollow block, as xterm.js did.
  if !focused {
    return Some(el().key("cursor").w(w).h(m.cell_h).border(m.px.max(1.0), color).absolute(x, y));
  }
  Some(match c.shape {
    CursorShape::Bar => el().key("cursor").w(2.0_f32.max(m.px)).h(m.cell_h).fill(color).absolute(x, y),
    CursorShape::Underline => el().key("cursor").w(w).h(2.0).fill(color).absolute(x, y + m.cell_h - 2.0),
    CursorShape::Block => {
      let line = &snap.lines[c.row as usize];
      let cell = line.cells.get(c.col as usize);
      let mut b = el().key("cursor").w(w).h(m.cell_h).fill(color).absolute(x, y);
      if let Some(cell) = cell {
        let t = line.cell_text(cell);
        if !t.is_empty() && t != " " {
          b = b.child(text(t.to_string()).font(m.font(cell.flags & crate::gui::grid::BOLD != 0, false)).color(accent).nowrap().h(m.cell_h).absolute(0.0, 0.0));
        }
      }
      b
    }
  })
}

pub struct GridLook {
  pub cursor: Color,
  pub accent: Color,
  pub selection: Color,
}

impl GridLook {
  pub fn from(p: &crate::gui::grid::TermPalette) -> GridLook {
    GridLook { cursor: rgb(p.cursor), accent: rgb(p.cursor_accent), selection: rgba(p.selection[0], p.selection[1], p.selection[2], p.selection[3] as f32 / 255.0) }
  }
}

/// The grid of one pane at its top-left.
pub fn grid(id: &str, snap: &Snapshot, rows: &RowCache, m: &Metrics, look: &GridLook, sel: Option<&Selection>, focused: bool, blink_on: bool) -> El {
  let w = snap.cols as f32 * m.cell_w;
  let h = snap.rows as f32 * m.cell_h;
  let mut screen = rune::grid(snap.cols, m.cell_w, m.cell_h, rows.rows()).w(w).h(h).absolute(0.0, 0.0);
  if let Some(c) = snap.cursor {
    screen = screen.grid_caret(c.col, c.row);
  }
  let mut g = el().key(format!("grid-{id}")).w(w).h(h).child(screen);
  if let Some(sel) = sel.filter(|s| !s.is_empty()) {
    let mut shape = Shape::new();
    for r in 0..snap.rows {
      if let Some((a, b)) = sel.cols(r, snap.cols) {
        shape = shape.rect([a as f32 * m.cell_w, r as f32 * m.cell_h, (b - a) as f32 * m.cell_w, m.cell_h], look.selection);
      }
    }
    g = g.child(canvas(shape).w(w).h(h).absolute(0.0, 0.0));
  }
  if let Some(c) = cursor(snap, m, look.cursor, look.accent, focused, blink_on) {
    g = g.child(c);
  }
  g
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn metrics_land_on_device_pixels() {
    let m = Metrics::new(13.0, 1.0, 7.8);
    assert_eq!((m.cell_w, m.cell_h), (7.0, 17.0));
    assert!((m.tracking + 0.8).abs() < 1e-5);
    let m = Metrics::new(13.0, 1.5, 7.8);
    assert!(((m.cell_w * 1.5) - (m.cell_w * 1.5).round()).abs() < 1e-4);
    assert!(((m.cell_h * 1.5) - (m.cell_h * 1.5).round()).abs() < 1e-4);
    let m = Metrics::new(13.0, 2.0, 7.8);
    assert_eq!((m.cell_w, m.cell_h), (7.5, 17.0));
    assert_eq!(m.fit(750.0, 340.0), (20, 100));
    assert_eq!(m.cell_at(14.9, 17.1, 20, 100), (1, 1));
    assert_eq!(m.cell_at(-3.0, 9999.0, 20, 100), (19, 0));
  }
}
