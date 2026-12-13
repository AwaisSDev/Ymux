//! Colours and type, copied from the old web UI (its CSS and THEMES in
//! its app.js) so the window looks the same.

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
    // Crisp, cool neutrals (ink on paper) rather than warm greys, so text stays sharp on
    // bright and washed-out screens alike; the website's blue for focus.
    let k = |a: f32| rgba(17, 18, 20, a);
    Ui {
      dark,
      bg: c(0xffffff),
      side: c(0xf4f4f5),
      pane: c(0xffffff),
      raise: c(0xffffff),
      text: c(0x111214),
      text2: c(0x4b4f57),
      text3: c(0x80848c),
      line: k(0.10),
      line2: k(0.17),
      hover: k(0.05),
      active: k(0.08),
      field: k(0.035),
      attn: c(0xd92d2a),
      attn_soft: rgba(217, 45, 42, 0.10),
      focus: c(0x1d55e3),
      kbd: k(0.06),
      overlay: rgba(17, 18, 20, 0.28),
      shadow: rgba(17, 18, 20, 0.14),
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
    // Every colour readable on white (yellow is amber, "white" is a mid grey), as GitHub's light
    // terminal does, so programs written for dark terminals stay legible.
    TermPalette {
      fg: h(0x1f2328),
      bg: h(0xffffff),
      cursor: h(0x1f2328),
      cursor_accent: h(0xffffff),
      selection: [29, 85, 227, 46],
      ansi: [
        h(0x24292f), h(0xcf222e), h(0x116329), h(0x9a6700), h(0x0969da), h(0x8250df), h(0x1b7c83), h(0x6e7781),
        h(0x424a53), h(0xa40e26), h(0x1a7f37), h(0x7d4e00), h(0x0550ae), h(0x6639ba), h(0x1b6872), h(0x57606a),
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
