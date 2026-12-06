//! Characters drawn as exact cell geometry instead of font glyphs, as
//! xterm.js's `customGlyphs` did: block elements (Claude Code's mascot is
//! made of ▐▛█▜▌▝▘ and must be solid, with no gaps between cells), box
//! drawing (borders join across cells), braille (spinners) and the powerline
//! arrows. Coordinates are in the cell's own points; `px` is one device
//! pixel in points, so lines land on whole pixels.

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
  /// `[x, y, w, h]` filled at `alpha` (shades are partial).
  Rect([f32; 4], f32),
  /// A filled polygon.
  Fill(Vec<[f32; 2]>),
  /// A stroked open path of `width`.
  Stroke(Vec<[f32; 2]>, f32),
}

pub fn is_drawn(ch: char) -> bool {
  matches!(ch as u32, 0x23BF | 0x23FA | 0x2500..=0x259F | 0x2801..=0x28FF | 0xE0B0..=0xE0B3)
}

/// Box drawing U+2500–U+257F: arms up, right, down, left. 0 none, 1 light,
/// 2 heavy, 3 double; `d` dashed (light, heavy by the next digit), `a` an
/// arc corner, `x` a diagonal.
const BOX: [&str; 128] = [
  "0101", "0202", "1010", "2020", "d1h3", "d2h3", "d1v3", "d2v3", "d1h4", "d2h4", "d1v4", "d2v4", "0110", "0210", "0120", "0220", // 2500
  "0011", "0012", "0021", "0022", "1100", "1200", "2100", "2200", "1001", "1002", "2001", "2002", "1110", "1210", "2110", "1120", // 2510
  "2120", "2210", "1220", "2220", "1011", "1012", "2011", "1021", "2021", "2012", "1022", "2022", "0111", "0112", "0211", "0212", // 2520
  "0121", "0122", "0221", "0222", "1101", "1102", "1201", "1202", "2101", "2102", "2201", "2202", "1111", "1112", "1211", "1212", // 2530
  "2111", "1121", "2121", "2112", "2211", "1122", "1221", "2212", "1222", "2122", "2221", "2222", "d1h2", "d2h2", "d1v2", "d2v2", // 2540
  "0303", "3030", "0310", "0130", "0330", "0013", "0031", "0033", "1300", "3100", "3300", "1003", "3001", "3003", "1310", "3130", // 2550
  "3330", "1013", "3031", "3033", "0313", "0131", "0333", "1303", "3101", "3303", "1313", "3131", "3333", "a0", "a1", "a2", // 2560
  "a3", "x0", "x1", "x2", "0001", "1000", "0100", "0010", "0002", "2000", "0200", "0020", "0102", "1020", "0201", "2010", // 2570
];

/// Pixel-aligned: rounds `v` points to whole device pixels.
fn snap(v: f32, px: f32) -> f32 {
  (v / px).round() * px
}

/// The shapes for `ch` in a `w` × `h` cell. Empty when `ch` is not drawn.
pub fn prims(ch: char, w: f32, h: f32, px: f32) -> Vec<Prim> {
  let c = ch as u32;
  match c {
    // Claude Code's tool-result elbow and status dot: drawn, so they never
    // fall back to an emoji or to a font that lacks them.
    0x23BF => box_drawing("1100", w, h, px),
    0x23FA => dot(w, h),
    0x2500..=0x257F => box_drawing(BOX[(c - 0x2500) as usize], w, h, px),
    0x2580..=0x259F => blocks(c, w, h),
    0x2801..=0x28FF => braille((c - 0x2800) as u8, w, h, px),
    0xE0B0..=0xE0B3 => powerline(c, w, h, px),
    _ => Vec::new(),
  }
}

/// A filled circle in the middle of the cell, as wide as a lowercase letter.
fn dot(w: f32, h: f32) -> Vec<Prim> {
  let r = (w * 0.38).min(h * 0.3);
  let (cx, cy) = (w / 2.0, h / 2.0);
  let pts = (0..32)
    .map(|i| {
      let a = i as f32 / 32.0 * std::f32::consts::TAU;
      [cx + r * a.cos(), cy + r * a.sin()]
    })
    .collect();
  vec![Prim::Fill(pts)]
}

fn blocks(c: u32, w: f32, h: f32) -> Vec<Prim> {
  let r = |x0: f32, y0: f32, x1: f32, y1: f32| Prim::Rect([x0 * w, y0 * h, (x1 - x0) * w, (y1 - y0) * h], 1.0);
  let eighth = |n: u32| n as f32 / 8.0;
  // Quadrants: upper-left, upper-right, lower-left, lower-right.
  let quads = |ul: bool, ur: bool, ll: bool, lr: bool| {
    let mut v = Vec::new();
    if ul {
      v.push(r(0.0, 0.0, 0.5, 0.5));
    }
    if ur {
      v.push(r(0.5, 0.0, 1.0, 0.5));
    }
    if ll {
      v.push(r(0.0, 0.5, 0.5, 1.0));
    }
    if lr {
      v.push(r(0.5, 0.5, 1.0, 1.0));
    }
    v
  };
  match c {
    0x2580 => vec![r(0.0, 0.0, 1.0, 0.5)],
    0x2581..=0x2588 => vec![r(0.0, 1.0 - eighth(c - 0x2580), 1.0, 1.0)],
    0x2589..=0x258F => vec![r(0.0, 0.0, eighth(0x2590 - c), 1.0)],
    0x2590 => vec![r(0.5, 0.0, 1.0, 1.0)],
    0x2591..=0x2593 => vec![Prim::Rect([0.0, 0.0, w, h], 0.25 * (c - 0x2590) as f32)],
    0x2594 => vec![r(0.0, 0.0, 1.0, 0.125)],
    0x2595 => vec![r(0.875, 0.0, 1.0, 1.0)],
    0x2596 => quads(false, false, true, false),
    0x2597 => quads(false, false, false, true),
    0x2598 => quads(true, false, false, false),
    0x2599 => quads(true, false, true, true),
    0x259A => quads(true, false, false, true),
    0x259B => quads(true, true, true, false),
    0x259C => quads(true, true, false, true),
    0x259D => quads(false, true, false, false),
    0x259E => quads(false, true, true, false),
    0x259F => quads(false, true, true, true),
    _ => Vec::new(),
  }
}

fn box_drawing(spec: &str, w: f32, h: f32, px: f32) -> Vec<Prim> {
  let light = snap((w / 8.0).max(px), px).max(px);
  let heavy = light * 2.0;
  // The centre lines sit on pixel boundaries so a 1 px line stays sharp.
  let cx = snap(w / 2.0 - light / 2.0, px) + light / 2.0;
  let cy = snap(h / 2.0 - light / 2.0, px) + light / 2.0;
  let b = spec.as_bytes();
  let mut out = Vec::new();
  match b[0] {
    b'd' => {
      let t = if b[1] == b'2' { heavy } else { light };
      let n = (b[3] - b'0') as usize;
      let horiz = b[2] == b'h';
      let len = if horiz { w } else { h };
      let seg = len / n as f32;
      for i in 0..n {
        let a = i as f32 * seg + seg * 0.15;
        let l = seg * 0.7;
        out.push(Prim::Rect(if horiz { [a, cy - t / 2.0, l, t] } else { [cx - t / 2.0, a, t, l] }, 1.0));
      }
    }
    b'a' => {
      // Rounded corners: a quarter circle from the arm's end to the centre.
      let r = (w.min(h) / 2.0).max(px);
      let (ex, ey, sx, sy) = match b[1] {
        b'0' => (w, cy, cx, h),   // ╭ right and down
        b'1' => (0.0, cy, cx, h), // ╮ left and down
        b'2' => (0.0, cy, cx, 0.0), // ╯ left and up
        _ => (w, cy, cx, 0.0),    // ╰ right and up
      };
      let dx = if ex > cx { 1.0 } else { -1.0 };
      let dy = if sy > cy { 1.0 } else { -1.0 };
      let mut pts = vec![[sx, sy], [cx, cy + dy * r]];
      for i in 0..=12 {
        let t = i as f32 / 12.0 * std::f32::consts::FRAC_PI_2;
        pts.push([cx + dx * r * (1.0 - t.cos()), cy + dy * r * (1.0 - t.sin())]);
      }
      pts.push([ex, ey]);
      out.push(Prim::Stroke(pts, light));
    }
    b'x' => {
      if b[1] != b'1' {
        out.push(Prim::Stroke(vec![[0.0, h], [w, 0.0]], light));
      }
      if b[1] != b'0' {
        out.push(Prim::Stroke(vec![[0.0, 0.0], [w, h]], light));
      }
    }
    _ => {
      let arm = |i: usize| b[i] - b'0';
      let (up, right, down, left) = (arm(0), arm(1), arm(2), arm(3));
      let thick = |k: u8| if k == 2 { heavy } else { light };
      // How far an arm reaches past the centre, so joins are square.
      let reach = |a: u8, bb: u8| {
        let t = thick(a.max(bb).min(2));
        if a == 3 || bb == 3 { light * 1.5 + light / 2.0 } else { t / 2.0 }
      };
      let gap = light * 1.5;
      let hreach = reach(up, down);
      let vreach = reach(left, right);
      let hline = |x0: f32, x1: f32, k: u8, out: &mut Vec<Prim>| match k {
        0 => {}
        3 => {
          out.push(Prim::Rect([x0, cy - gap - light / 2.0, x1 - x0, light], 1.0));
          out.push(Prim::Rect([x0, cy + gap - light / 2.0, x1 - x0, light], 1.0));
        }
        _ => {
          let t = thick(k);
          out.push(Prim::Rect([x0, cy - t / 2.0, x1 - x0, t], 1.0));
        }
      };
      let vline = |y0: f32, y1: f32, k: u8, out: &mut Vec<Prim>| match k {
        0 => {}
        3 => {
          out.push(Prim::Rect([cx - gap - light / 2.0, y0, light, y1 - y0], 1.0));
          out.push(Prim::Rect([cx + gap - light / 2.0, y0, light, y1 - y0], 1.0));
        }
        _ => {
          let t = thick(k);
          out.push(Prim::Rect([cx - t / 2.0, y0, t, y1 - y0], 1.0));
        }
      };
      hline(0.0, cx + if left != 0 && right == 0 { hreach } else { 0.0 }, left, &mut out);
      hline(cx - if right != 0 && left == 0 { hreach } else { 0.0 }, w, right, &mut out);
      vline(0.0, cy + if up != 0 && down == 0 { vreach } else { 0.0 }, up, &mut out);
      vline(cy - if down != 0 && up == 0 { vreach } else { 0.0 }, h, down, &mut out);
    }
  }
  out
}

fn braille(bits: u8, w: f32, h: f32, px: f32) -> Vec<Prim> {
  // Dots 1-3 and 7 down the left column, 4-6 and 8 down the right.
  const POS: [(u8, u8); 8] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
  let d = snap((w / 4.0).max(px), px);
  let mut out = Vec::new();
  for (i, (col, row)) in POS.iter().enumerate() {
    if bits & (1 << i) != 0 {
      let x = snap(w * (0.25 + 0.5 * *col as f32) - d / 2.0, px);
      let y = snap(h * (0.125 + 0.25 * *row as f32) - d / 2.0, px);
      out.push(Prim::Rect([x, y, d, d], 1.0));
    }
  }
  out
}

fn powerline(c: u32, w: f32, h: f32, px: f32) -> Vec<Prim> {
  match c {
    0xE0B0 => vec![Prim::Fill(vec![[0.0, 0.0], [w, h / 2.0], [0.0, h]])],
    0xE0B2 => vec![Prim::Fill(vec![[w, 0.0], [0.0, h / 2.0], [w, h]])],
    0xE0B1 => vec![Prim::Stroke(vec![[0.0, 0.0], [w, h / 2.0], [0.0, h]], px.max(w / 8.0))],
    _ => vec![Prim::Stroke(vec![[w, 0.0], [0.0, h / 2.0], [w, h]], px.max(w / 8.0))],
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn area(p: &[Prim]) -> f32 {
    p.iter().map(|p| if let Prim::Rect(r, a) = p { r[2] * r[3] * a } else { 0.0 }).sum()
  }

  #[test]
  fn claude_elbow_and_dot() {
    // ⎿ is └: up from the middle and on to the right edge.
    assert_eq!(prims('⎿', 8.0, 17.0, 0.5), prims('└', 8.0, 17.0, 0.5));
    let Prim::Fill(pts) = &prims('⏺', 8.0, 17.0, 0.5)[0] else { panic!() };
    assert!(pts.iter().all(|[x, y]| (0.0..=8.0).contains(x) && (0.0..=17.0).contains(y)));
  }

  #[test]
  fn which_characters_are_drawn() {
    for ch in ['▐', '▛', '█', '▜', '▌', '▝', '▘', '─', '╭', '⠋', '\u{e0b0}', '⎿', '⏺'] {
      assert!(is_drawn(ch), "{ch}");
    }
    for ch in ['a', '⠀', '✻', '●', '中'] {
      assert!(!is_drawn(ch), "{ch}");
    }
  }

  #[test]
  fn claude_mascot_blocks_fill_their_cells_exactly() {
    let (w, h) = (8.0, 17.0);
    assert_eq!(prims('█', w, h, 0.5), vec![Prim::Rect([0.0, 0.0, 8.0, 17.0], 1.0)]);
    assert_eq!(prims('▐', w, h, 0.5), vec![Prim::Rect([4.0, 0.0, 4.0, 17.0], 1.0)]);
    assert_eq!(prims('▌', w, h, 0.5), vec![Prim::Rect([0.0, 0.0, 4.0, 17.0], 1.0)]);
    // ▛ is three quadrants: three quarters of the cell, touching every edge but the lower right.
    assert!((area(&prims('▛', w, h, 0.5)) - w * h * 0.75).abs() < 1e-3);
    assert!((area(&prims('▜', w, h, 0.5)) - w * h * 0.75).abs() < 1e-3);
    assert!((area(&prims('▝', w, h, 0.5)) - w * h * 0.25).abs() < 1e-3);
    assert_eq!(prims('▄', w, h, 0.5), vec![Prim::Rect([0.0, 8.5, 8.0, 8.5], 1.0)]);
    assert_eq!(prims('▀', w, h, 0.5), vec![Prim::Rect([0.0, 0.0, 8.0, 8.5], 1.0)]);
  }

  #[test]
  fn box_lines_reach_the_cell_edges() {
    let (w, h) = (8.0, 17.0);
    let p = prims('─', w, h, 1.0);
    assert_eq!(p.len(), 2);
    let (min_x, max_x) = p.iter().fold((f32::MAX, f32::MIN), |(a, b), p| match p {
      Prim::Rect(r, _) => (a.min(r[0]), b.max(r[0] + r[2])),
      _ => (a, b),
    });
    assert_eq!((min_x, max_x), (0.0, 8.0));
    // A corner's arms meet: ┌ covers the centre.
    let p = prims('┌', w, h, 1.0);
    let covers_centre = p.iter().any(|p| matches!(p, Prim::Rect(r, _) if r[0] <= 4.0 && r[0] + r[2] >= 4.0 && r[1] <= 8.5 && r[1] + r[3] >= 8.5));
    assert!(covers_centre);
    assert_eq!(prims('═', w, h, 1.0).len(), 4, "double lines are two lines");
    assert!(matches!(prims('╭', w, h, 1.0)[0], Prim::Stroke(..)));
  }

  #[test]
  fn every_box_entry_is_well_formed() {
    for c in 0x2500..=0x257Fu32 {
      let ch = char::from_u32(c).unwrap();
      assert!(!prims(ch, 8.0, 17.0, 1.0).is_empty(), "U+{c:04X}");
    }
  }

  #[test]
  fn braille_dots() {
    assert_eq!(prims('⠁', 8.0, 16.0, 1.0).len(), 1);
    assert_eq!(prims('⣿', 8.0, 16.0, 1.0).len(), 8);
  }
}
