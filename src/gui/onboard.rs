//! First launch: what to call you, then the walkthrough video (assets/onboarding), with
//! pause, watch again, skip and Continue. The palette's "Watch the walkthrough" opens the video
//! again later. The name stays in window.json in the data folder; nothing here is sent anywhere.
//!
//! Rune plays video with Media Foundation on Windows and AVFoundation on macOS. On other
//! platforms its player fails, so Linux shows a still from the video and opens the file in the
//! system's video player instead.

use std::path::PathBuf;

use rune::{Key, KeyEvent, Player, PlayerState, TextEdit};

use crate::gui::Gui;
use crate::gui::view::primary;

static VIDEO: &[u8] = include_bytes!("../../assets/onboarding/walkthrough.mp4");
pub static STILL: &[u8] = include_bytes!("../../assets/onboarding/walkthrough.jpg");

/// Whether Rune can play the video here.
pub const PLAYS_VIDEO: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// Longest name kept, in characters.
const NAME_MAX: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
  Name,
  Video,
}

pub struct Onboard {
  pub step: Step,
  pub name: TextEdit,
  /// Opened from the palette: the video alone, and closing it saves nothing.
  pub again: bool,
  pub player: Option<Player>,
  /// A frame of the video: shown in its place on Linux, and where the player fails.
  pub still: Option<rune::Image>,
  /// Why the video can't be shown, when it can't.
  pub error: Option<String>,
}

impl Onboard {
  pub fn new(step: Step, name: &str, again: bool) -> Onboard {
    Onboard { step, name: TextEdit::new(name), again, player: None, still: None, error: None }
  }

  /// Seconds played and the length, once the player knows it.
  pub fn progress(&self) -> Option<(f64, f64)> {
    let p = self.player.as_ref()?;
    let d = p.duration().filter(|d| *d > 0.0)?;
    let t = if p.state() == PlayerState::Ended { d } else { p.time().clamp(0.0, d) };
    Some((t, d))
  }

  pub fn playing(&self) -> bool {
    self.player.as_ref().is_some_and(|p| p.is_playing())
  }

  /// Why the player could not play the video, once it says so.
  pub fn failed(&self) -> Option<String> {
    match self.player.as_ref()?.state() {
      PlayerState::Failed(why) => Some(why),
      _ => None,
    }
  }
}

/// The name as kept: trimmed, on one line, at most `NAME_MAX` characters.
pub fn clean_name(s: &str) -> String {
  s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect()
}

/// "0:07".
pub fn clock(seconds: f64) -> String {
  let s = seconds.max(0.0).round() as u64;
  format!("{}:{:02}", s / 60, s % 60)
}

/// The video as a file the platform player can open, written to the data folder the first time
/// (and again when a new version of YMUX brings a different one).
pub fn video_file() -> std::io::Result<PathBuf> {
  let dir = crate::hooks::data_dir().join("onboarding");
  let path = dir.join("walkthrough.mp4");
  if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(VIDEO.len() as u64) {
    std::fs::create_dir_all(&dir)?;
    let part = dir.join("walkthrough.mp4.part");
    std::fs::write(&part, VIDEO)?;
    std::fs::rename(&part, &path)?;
  }
  Ok(path)
}

impl Gui {
  /// The first step's Continue: keep the name (an empty one keeps the last), then the video.
  pub fn onboard_next(&mut self) {
    let Some(o) = self.onboard.as_mut() else { return };
    let name = clean_name(&o.name.text);
    if !name.is_empty() {
      self.name = name;
    }
    o.step = Step::Video;
    self.start_video();
  }

  /// The name step's Skip: the video, with no name asked.
  pub fn onboard_skip_name(&mut self) {
    if let Some(o) = self.onboard.as_mut() {
      o.step = Step::Video;
    }
    self.start_video();
  }

  fn start_video(&mut self) {
    let still = self.images.as_ref().map(|c| c.load(STILL));
    let Some(o) = self.onboard.as_mut() else { return };
    if PLAYS_VIDEO {
      match video_file() {
        Ok(path) => {
          let p = Player::file(path);
          p.set_muted(true);
          p.play();
          o.player = Some(p);
        }
        Err(e) => o.error = Some(format!("The walkthrough could not be saved to the data folder: {e}")),
      }
    }
    o.still = still;
  }

  /// Play or pause; at the end, play from the start.
  pub fn onboard_toggle(&mut self) {
    let Some(p) = self.onboard.as_ref().and_then(|o| o.player.clone()) else { return };
    if p.state() == PlayerState::Ended {
      p.seek(0.0);
      p.play();
    } else if p.is_playing() {
      p.pause();
    } else {
      p.play();
    }
  }

  /// Watch again: from the start.
  pub fn onboard_restart(&mut self) {
    if let Some(p) = self.onboard.as_ref().and_then(|o| o.player.clone()) {
      p.seek(0.0);
      p.play();
    }
  }

  /// Linux: the video in the system's player.
  pub fn open_video_elsewhere(&mut self) {
    let opened = video_file().and_then(|path| std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ()));
    if let Err(e) = opened {
      self.toast("Could not open the video", format!("{e}"), None, true);
    }
  }

  /// Continue, or Skip on the video: into the app. The first time, it is saved as done, and the
  /// window says hello.
  pub fn onboard_done(&mut self) {
    let Some(o) = self.onboard.take() else { return };
    if let Some(p) = &o.player {
      p.pause();
    }
    if !o.again {
      self.onboarded = true;
      self.save_prefs();
      let hello = if self.name.is_empty() { "Welcome to YMUX".to_string() } else { format!("Welcome, {}", self.name) };
      let k = primary();
      self.toast(hello, format!("{k} ⇧ A starts an agent. {k} K opens the palette, where the walkthrough is too."), None, false);
    }
    self.refocus();
  }

  /// The palette's "Watch the walkthrough".
  pub fn open_walkthrough(&mut self) {
    self.close_overlays();
    self.onboard = Some(Onboard::new(Step::Video, &self.name, true));
    self.start_video();
  }

  /// Keys while onboarding is open. Typing goes to the name field (returning false).
  pub fn onboard_key(&mut self, ev: &KeyEvent) -> bool {
    let Some(step) = self.onboard.as_ref().map(|o| o.step) else { return false };
    match (step, &ev.key) {
      (Step::Name, Key::Enter) => self.onboard_next(),
      (Step::Name, Key::Escape) => self.onboard_skip_name(),
      (Step::Video, Key::Enter | Key::Escape) => self.onboard_done(),
      (Step::Video, Key::Text(t)) if t == " " => self.onboard_toggle(),
      (Step::Name, _) => return false,
      _ => {}
    }
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn names_are_trimmed_to_one_line() {
    assert_eq!(clean_name("  Ines \n Sato "), "Ines Sato");
    assert_eq!(clean_name("   "), "");
    assert_eq!(clean_name(&"a".repeat(60)).len(), NAME_MAX);
  }

  #[test]
  fn clock_reads_minutes_and_seconds() {
    assert_eq!(clock(0.0), "0:00");
    assert_eq!(clock(7.4), "0:07");
    assert_eq!(clock(30.0), "0:30");
    assert_eq!(clock(75.0), "1:15");
  }
}
