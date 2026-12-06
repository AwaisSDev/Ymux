//! Keys from the window: app shortcuts (the same set the web UI had), and
//! everything else encoded for the program in the focused pane through
//! `keys::encode`, the encoder the terminal UI uses.

use crossterm::event::{KeyCode, KeyEvent as CtKey, KeyModifiers};
use rune::{Key, KeyEvent, Mods};

use crate::layout::Dir;

/// What a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
  Palette,
  FontBigger,
  FontSmaller,
  FontReset,
  SplitRight,
  SplitDown,
  NewWorkspace,
  Agents,
  Browser,
  ClosePane,
  JumpToAttention,
  ToggleSidebar,
  Zoom,
  ToggleTheme,
  Workspace(u8),
  Focus(Dir),
  Copy,
  Paste,
}

/// The letter of a key typed with modifiers, lowercased: a `Command`
/// chord off macOS, or text.
fn letter(k: &Key) -> Option<char> {
  match k {
    Key::Command(c) => Some(c.to_ascii_lowercase()),
    Key::Text(t) => {
      let mut it = t.chars();
      let c = it.next()?;
      it.next().is_none().then(|| c.to_ascii_lowercase())
    }
    _ => None,
  }
}

/// The app's shortcuts. `primary` is Ctrl, or Cmd on macOS. Ctrl+C copies
/// only while there is a selection; otherwise it goes to the program.
pub fn shortcut(ev: &KeyEvent, mac: bool, has_selection: bool) -> Option<Shortcut> {
  let m = ev.mods;
  let primary = if mac { m.logo || m.cmd && !m.ctrl } else { m.ctrl };
  let l = letter(&ev.key);
  if primary && m.alt && !m.shift {
    let dir = match ev.key {
      Key::Left => Some(Dir::Left),
      Key::Right => Some(Dir::Right),
      Key::Up => Some(Dir::Up),
      Key::Down => Some(Dir::Down),
      _ => None,
    };
    if let Some(d) = dir {
      return Some(Shortcut::Focus(d));
    }
  }
  if m.alt && !m.ctrl && !m.logo && !m.shift {
    if let Some(d @ '1'..='9') = l {
      return Some(Shortcut::Workspace(d as u8 - b'0'));
    }
  }
  if ev.key == Key::Insert && m.shift && !primary && !m.alt {
    return Some(Shortcut::Paste);
  }
  if !primary || m.alt {
    return None;
  }
  let l = l?;
  if !m.shift {
    return match l {
      'k' => Some(Shortcut::Palette),
      '=' | '+' => Some(Shortcut::FontBigger),
      '-' => Some(Shortcut::FontSmaller),
      '0' => Some(Shortcut::FontReset),
      'c' if has_selection || mac => Some(Shortcut::Copy),
      'v' => Some(Shortcut::Paste),
      _ => None,
    };
  }
  match l {
    'd' => Some(Shortcut::SplitRight),
    'e' => Some(Shortcut::SplitDown),
    't' => Some(Shortcut::NewWorkspace),
    'a' => Some(Shortcut::Agents),
    'b' => Some(Shortcut::Browser),
    'w' => Some(Shortcut::ClosePane),
    'u' => Some(Shortcut::JumpToAttention),
    's' => Some(Shortcut::ToggleSidebar),
    'z' => Some(Shortcut::Zoom),
    'p' => Some(Shortcut::Palette),
    'l' => Some(Shortcut::ToggleTheme),
    'c' => Some(Shortcut::Copy),
    'v' => Some(Shortcut::Paste),
    '+' | '=' => Some(Shortcut::FontBigger),
    '_' | '-' => Some(Shortcut::FontSmaller),
    _ => None,
  }
}

/// Points of precise (trackpad) Ctrl + wheel delta per font step.
pub const FONT_WHEEL_STEP: f32 = 40.0;

/// Font steps for one Ctrl + wheel event (up is bigger, as the web UI's
/// `deltaY < 0`): a notched wheel steps once per event; precise deltas
/// gather in `acc` and step once per [`FONT_WHEEL_STEP`] points.
pub fn font_wheel_steps(acc: &mut f32, dy: f32, precise: bool) -> i32 {
  if !precise {
    *acc = 0.0;
    return if dy > 0.0 { 1 } else if dy < 0.0 { -1 } else { 0 };
  }
  if *acc != 0.0 && acc.signum() != dy.signum() {
    *acc = 0.0;
  }
  *acc += dy;
  let n = (*acc / FONT_WHEEL_STEP).trunc();
  *acc -= n * FONT_WHEEL_STEP;
  n as i32
}

fn ct_mods(m: Mods, mac: bool) -> KeyModifiers {
  let mut k = KeyModifiers::NONE;
  if m.shift {
    k |= KeyModifiers::SHIFT;
  }
  if m.ctrl {
    k |= KeyModifiers::CONTROL;
  }
  // Option types characters on macOS; elsewhere Alt is Meta (ESC prefix).
  if m.alt && !mac {
    k |= KeyModifiers::ALT;
  }
  k
}

/// The bytes a key sends to the program, or None when it is not for the
/// terminal (Cmd chords on macOS, modifier keys, media keys).
pub fn encode(ev: &KeyEvent, app_cursor: bool, mac: bool) -> Option<Vec<u8>> {
  let m = ev.mods;
  if mac && (m.logo || m.cmd && !m.ctrl) {
    return None;
  }
  let mods = ct_mods(m, mac);
  let code = match &ev.key {
    Key::Text(t) => {
      let mut it = t.chars();
      let (Some(c), None) = (it.next(), it.clone().next()) else {
        // Several characters at once (an input method's commit): as typed.
        return (!t.is_empty()).then(|| t.as_bytes().to_vec());
      };
      // AltGr (Ctrl+Alt on Windows) typed a character: send the character.
      if !mac && m.ctrl && m.alt && !c.is_ascii_alphabetic() {
        return Some(t.as_bytes().to_vec());
      }
      KeyCode::Char(c)
    }
    Key::Command(c) => KeyCode::Char(*c),
    Key::Enter => KeyCode::Enter,
    Key::Backspace => KeyCode::Backspace,
    Key::Delete => KeyCode::Delete,
    Key::Left => KeyCode::Left,
    Key::Right => KeyCode::Right,
    Key::Up => KeyCode::Up,
    Key::Down => KeyCode::Down,
    Key::Home => KeyCode::Home,
    Key::End => KeyCode::End,
    Key::PageUp => KeyCode::PageUp,
    Key::PageDown => KeyCode::PageDown,
    Key::Insert => KeyCode::Insert,
    Key::Escape => KeyCode::Esc,
    Key::Tab if m.shift => KeyCode::BackTab,
    Key::Tab => KeyCode::Tab,
    Key::Function(n) => KeyCode::F(*n),
    _ => return None,
  };
  let bytes = crate::keys::encode(CtKey::new(code, mods), app_cursor);
  (!bytes.is_empty()).then_some(bytes)
}

/// Focus in / out reports, for programs that asked (`CSI ? 1004 h`).
pub fn focus_report(focused: bool) -> &'static [u8] {
  if focused { b"\x1b[I" } else { b"\x1b[O" }
}

/// Watches a pane's raw output for the modes vt100 does not track: focus
/// reporting (`?1004`). Sequences split across reads are carried over.
#[derive(Default, Debug)]
pub struct ModeScanner {
  tail: Vec<u8>,
  pub focus_reports: bool,
}

impl ModeScanner {
  pub fn feed(&mut self, bytes: &[u8]) {
    let mut buf = std::mem::take(&mut self.tail);
    buf.extend_from_slice(bytes);
    let mut i = 0;
    while let Some(p) = find(&buf[i..], b"\x1b[?") {
      let start = i + p + 3;
      let mut j = start;
      while j < buf.len() && (buf[j].is_ascii_digit() || buf[j] == b';') {
        j += 1;
      }
      if j == buf.len() {
        // Unfinished: keep it for the next read (bounded).
        if buf.len() - (i + p) < 64 {
          self.tail = buf[i + p..].to_vec();
        }
        return;
      }
      let on = match buf[j] {
        b'h' => Some(true),
        b'l' => Some(false),
        _ => None,
      };
      if let Some(on) = on {
        if std::str::from_utf8(&buf[start..j]).unwrap_or("").split(';').any(|x| x == "1004") {
          self.focus_reports = on;
        }
      }
      i = j;
    }
    // A lone ESC or "ESC [" at the very end may start a sequence.
    let keep = buf.len().saturating_sub(2);
    if let Some(p) = buf[keep..].iter().position(|&b| b == 0x1b) {
      self.tail = buf[keep + p..].to_vec();
    }
  }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
  hay.windows(needle.len()).position(|w| w == needle)
}

/// A wheel step for a program that asked for mouse reports, at a cell
/// (0-based). SGR encoding when the program asked for it, else X10.
pub fn mouse_wheel(up: bool, row: u16, col: u16, sgr: bool) -> Vec<u8> {
  let b = if up { 64 } else { 65 };
  if sgr {
    format!("\x1b[<{b};{};{}M", col + 1, row + 1).into_bytes()
  } else {
    vec![0x1b, b'[', b'M', 32 + b, 33 + col.min(222) as u8, 33 + row.min(222) as u8]
  }
}

/// What a primary-button report says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseAct {
  Press,
  Release,
  /// Moved to another cell with the button held.
  Motion,
}

/// A primary-button report at a cell (0-based) for a program that asked
/// for mouse reports, with Alt and Ctrl as xterm adds them. SGR when the
/// program asked for it, else X10 (where a release names no button).
pub fn mouse_button(act: MouseAct, row: u16, col: u16, sgr: bool, mods: Mods) -> Vec<u8> {
  let mut b: u8 = match act {
    MouseAct::Press => 0,
    MouseAct::Release => if sgr { 0 } else { 3 },
    MouseAct::Motion => 32,
  };
  if mods.alt {
    b += 8;
  }
  if mods.ctrl {
    b += 16;
  }
  if sgr {
    let end = if act == MouseAct::Release { 'm' } else { 'M' };
    format!("\x1b[<{b};{};{}{end}", col + 1, row + 1).into_bytes()
  } else {
    vec![0x1b, b'[', b'M', 32 + b, 33 + col.min(222) as u8, 33 + row.min(222) as u8]
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn ev(key: Key, f: impl FnOnce(&mut Mods)) -> KeyEvent {
    let mut mods = Mods::default();
    f(&mut mods);
    KeyEvent { key, mods }
  }
  fn ctrl(m: &mut Mods) {
    m.ctrl = true;
    m.cmd = true;
  }

  #[test]
  fn shortcuts_match_the_web_ui() {
    let s = |e: KeyEvent| shortcut(&e, false, false);
    assert_eq!(s(ev(Key::Command('k'), ctrl)), Some(Shortcut::Palette));
    assert_eq!(s(ev(Key::Command('d'), |m| { ctrl(m); m.shift = true })), Some(Shortcut::SplitRight));
    assert_eq!(s(ev(Key::Command('E'), |m| { ctrl(m); m.shift = true })), Some(Shortcut::SplitDown));
    assert_eq!(s(ev(Key::Text("3".into()), |m| m.alt = true)), Some(Shortcut::Workspace(3)));
    assert_eq!(s(ev(Key::Left, |m| { ctrl(m); m.alt = true })), Some(Shortcut::Focus(Dir::Left)));
    assert_eq!(s(ev(Key::Command('0'), ctrl)), Some(Shortcut::FontReset));
    assert_eq!(s(ev(Key::Command('v'), ctrl)), Some(Shortcut::Paste));
    assert_eq!(s(ev(Key::Insert, |m| m.shift = true)), Some(Shortcut::Paste));
    // Ctrl+C goes to the program unless something is selected.
    assert_eq!(s(ev(Key::Command('c'), ctrl)), None);
    assert_eq!(shortcut(&ev(Key::Command('c'), ctrl), false, true), Some(Shortcut::Copy));
    assert_eq!(s(ev(Key::Command('a'), ctrl)), None);
    assert_eq!(s(ev(Key::Text("x".into()), |_| ())), None);
  }

  #[test]
  fn mouse_buttons_encode_as_xterm() {
    let none = Mods::default();
    assert_eq!(mouse_button(MouseAct::Press, 4, 9, true, none), b"\x1b[<0;10;5M");
    assert_eq!(mouse_button(MouseAct::Release, 4, 9, true, none), b"\x1b[<0;10;5m");
    assert_eq!(mouse_button(MouseAct::Motion, 0, 0, true, none), b"\x1b[<32;1;1M");
    let ctrl = Mods { ctrl: true, ..Mods::default() };
    assert_eq!(mouse_button(MouseAct::Press, 0, 0, true, ctrl), b"\x1b[<16;1;1M");
    assert_eq!(mouse_button(MouseAct::Press, 0, 0, false, none), vec![0x1b, b'[', b'M', 32, 33, 33]);
    assert_eq!(mouse_button(MouseAct::Release, 1, 2, false, none), vec![0x1b, b'[', b'M', 35, 35, 34]);
  }

  #[test]
  fn ctrl_wheel_steps_the_font() {
    let mut acc = 0.0;
    assert_eq!(font_wheel_steps(&mut acc, 120.0, false), 1);
    assert_eq!(font_wheel_steps(&mut acc, -3.0, false), -1);
    // A trackpad gathers points before stepping, and a turn starts over.
    assert_eq!(font_wheel_steps(&mut acc, 25.0, true), 0);
    assert_eq!(font_wheel_steps(&mut acc, 25.0, true), 1);
    assert_eq!(font_wheel_steps(&mut acc, -30.0, true), 0);
    assert_eq!(font_wheel_steps(&mut acc, -90.0, true), -3);
  }

  #[test]
  fn mac_uses_cmd() {
    let cmd = |m: &mut Mods| {
      m.cmd = true;
      m.logo = true;
    };
    assert_eq!(shortcut(&ev(Key::Text("k".into()), cmd), true, false), Some(Shortcut::Palette));
    assert_eq!(shortcut(&ev(Key::Text("c".into()), cmd), true, false), Some(Shortcut::Copy));
    assert_eq!(encode(&ev(Key::Text("k".into()), cmd), false, true), None);
    // Ctrl+C on a Mac is ^C for the program.
    assert_eq!(encode(&ev(Key::Text("c".into()), |m| m.ctrl = true), false, true), Some(vec![3]));
  }

  #[test]
  fn keys_reach_the_program() {
    let e = |k: KeyEvent| encode(&k, false, false);
    assert_eq!(e(ev(Key::Text("a".into()), |_| ())), Some(b"a".to_vec()));
    assert_eq!(e(ev(Key::Command('c'), ctrl)), Some(vec![3]));
    assert_eq!(e(ev(Key::Text("x".into()), |m| m.alt = true)), Some(b"\x1bx".to_vec()));
    assert_eq!(e(ev(Key::Enter, |m| m.shift = true)), Some(b"\x1b\r".to_vec()));
    assert_eq!(e(ev(Key::Tab, |m| m.shift = true)), Some(b"\x1b[Z".to_vec()));
    assert_eq!(e(ev(Key::Up, |_| ())), Some(b"\x1b[A".to_vec()));
    assert_eq!(encode(&ev(Key::Up, |_| ()), true, false), Some(b"\x1bOA".to_vec()));
    assert_eq!(e(ev(Key::Function(5), |_| ())), Some(b"\x1b[15~".to_vec()));
    assert_eq!(e(ev(Key::Text("日本".into()), |_| ())), Some("日本".as_bytes().to_vec()));
    assert_eq!(e(ev(Key::Text("@".into()), |m| { ctrl(m); m.alt = true })), Some(b"@".to_vec()), "AltGr");
    assert_eq!(e(ev(Key::Media(rune::MediaKey::PlayPause), |_| ())), None);
  }

  #[test]
  fn focus_mode_scanner() {
    let mut s = ModeScanner::default();
    s.feed(b"hello\x1b[?1004h");
    assert!(s.focus_reports);
    s.feed(b"\x1b[?25;10");
    s.feed(b"04l rest");
    assert!(!s.focus_reports, "split across reads");
    s.feed(b"\x1b");
    s.feed(b"[?1004h");
    assert!(s.focus_reports);
    s.feed(b"\x1b[?2004l");
    assert!(s.focus_reports);
  }

  #[test]
  fn wheel_reports() {
    assert_eq!(mouse_wheel(true, 0, 4, true), b"\x1b[<64;5;1M");
    assert_eq!(mouse_wheel(false, 2, 0, false), vec![0x1b, b'[', b'M', 97, 33, 35]);
  }
}
