//! Colours and type, copied from the web UI (web/app.css and THEMES in
//! web/app.js) so the window looks the same.

use rune::{Color, Family, TextStyle};

use crate::gui::grid::{Rgb, TermPalette};

/// sRGB bytes (and alpha) to Rune's linear colour.
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
  let lin = |v: u8| {
    let c = v as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
  };
  Color { r: lin(r), g: lin(g), b: lin(b), a }
}

pub fn rgb(c: Rgb) -> Color {
  rgba(c[0], c[1], c[2], 1.0)
}

const fn hexrgb(v: u32) -> Rgb {
  [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// The UI's semantic colours (CSS variables in app.css).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ui {
  pub dark: bool,
  pub bg: Color,
  pub side: Color,
  pub pane: Color,
  pub raise: Color,
  pub text: Color,
  pub text2: Color,
  pub text3: Color,
  pub line: Color,
  pub line2: Color,
  pub hover: Color,
  pub active: Color,
  pub field: Color,
  pub attn: Color,
  pub attn_soft: Color,
  pub focus: Color,
  pub kbd: Color,
  pub overlay: Color,
  pub shadow: Color,
}

pub fn ui(dark: bool) -> Ui {
  let c = |v: u32| rgb(hexrgb(v));
  if dark {
    let w = |a: f32| rgba(255, 255, 255, a);
    Ui {
      dark,
      bg: c(0x121212),
      side: c(0x171717),
      pane: c(0x121212),
      raise: c(0x1c1c1c),
      text: c(0xececec),
      text2: c(0xa3a3a3),
      text3: c(0x6b6b6b),
      line: w(0.07),
      line2: w(0.12),
      hover: w(0.05),
      active: w(0.08),
      field: w(0.04),
      attn: c(0xe5655b),
      attn_soft: rgba(229, 101, 91, 0.14),
      focus: c(0x5b8def),
      kbd: w(0.06),
      overlay: rgba(0, 0, 0, 0.45),
      shadow: rgba(0, 0, 0, 0.5),
    }
  } else {
    let k = |a: f32| rgba(55, 53, 47, a);
    Ui {
      dark,
      bg: c(0xffffff),
      side: c(0xf7f7f5),
      pane: c(0xffffff),
      raise: c(0xffffff),
      text: c(0x37352f),
      text2: c(0x787774),
      text3: c(0xa5a29a),
      line: k(0.09),
      line2: k(0.16),
      hover: k(0.05),
      active: k(0.08),
      field: k(0.04),
      attn: c(0xd44c47),
      attn_soft: rgba(212, 76, 71, 0.1),
      focus: c(0x2383e2),
      kbd: k(0.07),
      overlay: rgba(15, 15, 15, 0.25),
      shadow: rgba(15, 15, 15, 0.12),
    }
  }
}

pub fn term(dark: bool) -> TermPalette {
  let h = hexrgb;
  if dark {
    TermPalette {
      fg: h(0xe4e4e4),
      bg: h(0x121212),
      cursor: h(0xe4e4e4),
      cursor_accent: h(0x121212),
      selection: [255, 255, 255, 41],
      ansi: [
        h(0x262626), h(0xe06c62), h(0x7fb98a), h(0xd6b26a), h(0x7aa2e8), h(0xb996d8), h(0x76b9c2), h(0xd4d4d4),
        h(0x6b6b6b), h(0xee8a80), h(0x97c9a1), h(0xe3c386), h(0x97b7ef), h(0xcbaee3), h(0x93cad1), h(0xf5f5f5),
      ],
    }
  } else {
    TermPalette {
      fg: h(0x37352f),
      bg: h(0xffffff),
      cursor: h(0x37352f),
      cursor_accent: h(0xffffff),
      selection: [35, 131, 226, 41],
      ansi: [
        h(0x37352f), h(0xc4473a), h(0x3b7d4f), h(0xa1701b), h(0x2a64c5), h(0x8a4fb0), h(0x277a86), h(0xa5a29a),
        h(0x787774), h(0xd65c4f), h(0x4a9161), h(0xb88229), h(0x3a78d8), h(0x9c62c2), h(0x318e9b), h(0x37352f),
      ],
    }
  }
}

/// Geist Mono (variable, 100–900), embedded so terminals look the same on
/// every machine. SIL Open Font License (assets/fonts/GEIST-MONO-LICENSE).
pub static GEIST_MONO: &[u8] = include_bytes!("../../assets/fonts/GeistMono.ttf");

pub const FONT_MIN: f32 = 9.0;
pub const FONT_MAX: f32 = 24.0;
pub const FONT_DEFAULT: f32 = 13.0;

/// Registered at startup (`add_font`); Inter is built into Rune.
pub const MONO: Family = Family::Mono;
pub const SANS: Family = Family::Sans;

/// The web UI's body line height (`font: 14px/1.45`).
pub const UI_LINE: f32 = 1.45;

/// UI text: Inter at `size` and `weight`, with the web UI's
/// `"cv11", "ss01"` features and line height.
pub const fn ui_font(size: f32, weight: f32) -> TextStyle {
  TextStyle { features: "'cv11' 1, 'ss01' 1", line_height: size * UI_LINE, ..TextStyle::new(size, weight).family(SANS) }
}

pub const fn mono_font(size: f32, weight: f32) -> TextStyle {
  TextStyle::new(size, weight).family(MONO)
}
