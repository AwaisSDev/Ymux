//! Key events from the outer terminal to the bytes a program in a pane
//! expects (xterm encoding).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn modifier_param(m: KeyModifiers) -> u8 {
  1 + u8::from(m.contains(KeyModifiers::SHIFT)) + 2 * u8::from(m.contains(KeyModifiers::ALT)) + 4 * u8::from(m.contains(KeyModifiers::CONTROL))
}

/// `app_cursor`: the program enabled DECCKM (arrows send `ESC O A`).
pub fn encode(key: KeyEvent, app_cursor: bool) -> Vec<u8> {
  let m = key.modifiers;
  let alt = m.contains(KeyModifiers::ALT);
  let ctrl = m.contains(KeyModifiers::CONTROL);
  let shift = m.contains(KeyModifiers::SHIFT);
  let modp = modifier_param(m);
  let csi_mod = |base: &str, final_: char| -> Vec<u8> {
    if modp > 1 { format!("\x1b[1;{modp}{final_}").into_bytes() } else { base.as_bytes().to_vec() }
  };
  let tilde = |n: u8| -> Vec<u8> {
    if modp > 1 { format!("\x1b[{n};{modp}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
  };
  let mut out = match key.code {
    KeyCode::Char(c) => {
      if ctrl {
        let b = match c.to_ascii_lowercase() {
          c @ 'a'..='z' => (c as u8) & 0x1f,
          ' ' | '@' | '2' => 0,
          '[' | '3' => 0x1b,
          '\\' | '4' => 0x1c,
          ']' | '5' => 0x1d,
          '^' | '6' => 0x1e,
          '_' | '-' | '7' => 0x1f,
          '/' => 0x1f,
          '8' | '?' => 0x7f,
          other => other as u8,
        };
        vec![b]
      } else {
        let mut s = [0u8; 4];
        c.encode_utf8(&mut s).as_bytes().to_vec()
      }
    }
    // Shift+Enter: ESC CR, which Claude Code and most agent CLIs read as a
    // newline in the prompt rather than submit.
    KeyCode::Enter if shift => return b"\x1b\r".to_vec(),
    KeyCode::Enter => b"\r".to_vec(),
    KeyCode::Tab => b"\t".to_vec(),
    KeyCode::BackTab => return b"\x1b[Z".to_vec(),
    KeyCode::Backspace => {
      if ctrl {
        vec![0x08]
      } else {
        vec![0x7f]
      }
    }
    KeyCode::Esc => vec![0x1b],
    KeyCode::Up => return if app_cursor && modp == 1 { b"\x1bOA".to_vec() } else { csi_mod("\x1b[A", 'A') },
    KeyCode::Down => return if app_cursor && modp == 1 { b"\x1bOB".to_vec() } else { csi_mod("\x1b[B", 'B') },
    KeyCode::Right => return if app_cursor && modp == 1 { b"\x1bOC".to_vec() } else { csi_mod("\x1b[C", 'C') },
    KeyCode::Left => return if app_cursor && modp == 1 { b"\x1bOD".to_vec() } else { csi_mod("\x1b[D", 'D') },
    KeyCode::Home => return if app_cursor && modp == 1 { b"\x1bOH".to_vec() } else { csi_mod("\x1b[H", 'H') },
    KeyCode::End => return if app_cursor && modp == 1 { b"\x1bOF".to_vec() } else { csi_mod("\x1b[F", 'F') },
    KeyCode::PageUp => return tilde(5),
    KeyCode::PageDown => return tilde(6),
    KeyCode::Delete => return tilde(3),
    KeyCode::Insert => return tilde(2),
    KeyCode::F(n) => {
      return match n {
        1..=4 => {
          let c = [b'P', b'Q', b'R', b'S'][(n - 1) as usize] as char;
          if modp > 1 { format!("\x1b[1;{modp}{c}").into_bytes() } else { format!("\x1bO{c}").into_bytes() }
        }
        5 => tilde(15),
        6 => tilde(17),
        7 => tilde(18),
        8 => tilde(19),
        9 => tilde(20),
        10 => tilde(21),
        11 => tilde(23),
        12 => tilde(24),
        _ => vec![],
      };
    }
    _ => vec![],
  };
  if alt && !out.is_empty() {
    out.insert(0, 0x1b);
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn k(code: KeyCode, m: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, m)
  }

  #[test]
  fn encodes_common_keys() {
    assert_eq!(encode(k(KeyCode::Char('c'), KeyModifiers::CONTROL), false), vec![3]);
    assert_eq!(encode(k(KeyCode::Char('x'), KeyModifiers::ALT), false), b"\x1bx");
    assert_eq!(encode(k(KeyCode::Up, KeyModifiers::NONE), false), b"\x1b[A");
    assert_eq!(encode(k(KeyCode::Up, KeyModifiers::NONE), true), b"\x1bOA");
    assert_eq!(encode(k(KeyCode::Right, KeyModifiers::CONTROL), true), b"\x1b[1;5C");
    assert_eq!(encode(k(KeyCode::Enter, KeyModifiers::SHIFT), false), b"\x1b\r");
    assert_eq!(encode(k(KeyCode::Char('é'), KeyModifiers::NONE), false), "é".as_bytes());
    assert_eq!(encode(k(KeyCode::Delete, KeyModifiers::NONE), false), b"\x1b[3~");
    assert_eq!(encode(k(KeyCode::F(5), KeyModifiers::NONE), false), b"\x1b[15~");
  }
}
