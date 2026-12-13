//! First launch: what to call you, then the walkthrough, with pause, back, next, watch again,
//! skip and Continue. The palette's "Watch the walkthrough" opens the walkthrough again later. The
//! name stays in window.json in the data folder; nothing here is sent anywhere.
//!
//! The walkthrough is the 30-second video (assets/onboarding/walkthrough.mp4) as captioned
//! slides, one per step, taken from the video itself (assets/onboarding/slides). They play in the
//! window on every platform with nothing but the image decoder: the window does not run a video
//! player, whose platform backends (Media Foundation, AVFoundation) could stall or take down the
//! whole window. "Watch as video" hands the file to the system's own player instead.

use std::path::PathBuf;

use rune::{Key, KeyEvent, TextEdit, Tx};

use crate::gui::Gui;
use crate::gui::view::primary;

static VIDEO: &[u8] = include_bytes!("../../assets/onboarding/walkthrough.mp4");

/// One step of the walkthrough: its frame (with the step's caption in it) and that caption, for
/// screen readers.
pub struct Slide {
  pub image: &'static [u8],
  pub caption: &'static str,
}

macro_rules! slide {
  ($n:literal, $caption:literal) => {
    Slide { image: include_bytes!(concat!("../../assets/onboarding/slides/", $n, ".jpg")), caption: $caption }
  };
}

pub static SLIDES: [Slide; 14] = [
  slide!("01", "Click New agent"),
  slide!("02", "Pick Claude Code"),
  slide!("03", "Choose your account, then press Enter"),
  slide!("04", "Signed in. Press Enter"),
  slide!("05", "Tell it what to do"),
  slide!("06", "Now add another"),
  slide!("07", "Press Ctrl Shift A"),
  slide!("08", "OpenCode runs free models"),
  slide!("09", "Split a pane, start Codex"),
  slide!("10", "Again for Gemini"),
  slide!("11", "Four agents, side by side"),
  slide!("12", "Red means it needs you"),
  slide!("13", "Answer it, and it carries on"),
  slide!("14", "That's it. Press Continue"),
];

/// Seconds each slide shows while playing.
pub const SLIDE_SECS: f64 = 3.0;

/// Longest name kept, in characters.
const NAME_MAX: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
  Name,
  Tour,
}

pub struct Onboard {
  pub step: Step,
  pub name: TextEdit,
  /// Opened from the palette: the walkthrough alone, and closing it saves nothing.
  pub again: bool,
  /// The slide showing.
  pub slide: usize,
  /// The slide whose picture is on screen: the one before, until the slide showing has decoded,
  /// so a jump never flashes an empty frame.
  pub drawn: usize,
  /// Moving on by itself. It stops at the last slide.
  pub playing: bool,
  /// When the slide showing came up (or play resumed), on the window's clock.
  pub since: f64,
  /// Decoded slides: the one showing and its neighbours, so stepping never waits on a decode.
  pub images: Vec<Option<rune::Image>>,
}

impl Onboard {
  pub fn new(step: Step, name: &str, again: bool) -> Onboard {
    Onboard { step, name: TextEdit::new(name), again, slide: 0, drawn: 0, playing: false, since: 0.0, images: (0..SLIDES.len()).map(|_| None).collect() }
  }

  pub fn last(&self) -> bool {
    self.slide + 1 >= SLIDES.len()
  }

  /// Shows slide `i` (clamped) from `now`.
  pub fn go(&mut self, i: usize, now: f64) {
    self.slide = i.min(SLIDES.len() - 1);
    self.since = now;
    if self.last() {
      self.playing = false;
    }
  }

  /// Play or pause; at the end, play from the start.
  pub fn toggle(&mut self, now: f64) {
    if self.playing {
      self.playing = false;
    } else {
      if self.last() {
        self.slide = 0;
      }
      self.playing = true;
      self.since = now;
    }
  }

  /// Moves on when the slide has had its time. True when the slide changed.
  pub fn tick(&mut self, now: f64) -> bool {
    if !self.playing || now - self.since < SLIDE_SECS {
      return false;
    }
    self.go(self.slide + 1, now);
    true
  }

  /// Keeps the slide showing, its neighbours and the picture on screen decoded, and lets the
  /// others go.
  pub fn load(&mut self, cache: Option<&rune::ImageCache>) {
    let Some(cache) = cache else { return };
    let keep = self.slide.saturating_sub(1)..=(self.slide + 1).min(SLIDES.len() - 1);
    for (i, img) in self.images.iter_mut().enumerate() {
      if !keep.contains(&i) && i != self.drawn {
        *img = None;
      } else if img.is_none() {
        *img = Some(cache.load(SLIDES[i].image));
      }
    }
  }
}

/// The name as kept: trimmed, on one line, at most `NAME_MAX` characters.
pub fn clean_name(s: &str) -> String {
  s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect()
}

/// The video as a file the system's player can open, written to the data folder the first time
/// (and again when a new version of YMUX brings a different one).
pub fn video_file() -> std::io::Result<PathBuf> {
  video_file_in(&crate::hooks::data_dir().join("onboarding"))
}

fn video_file_in(dir: &std::path::Path) -> std::io::Result<PathBuf> {
  let path = dir.join("walkthrough.mp4");
  if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(VIDEO.len() as u64) {
    std::fs::create_dir_all(dir)?;
    let part = dir.join("walkthrough.mp4.part");
    std::fs::write(&part, VIDEO)?;
    std::fs::rename(&part, &path)?;
  }
  Ok(path)
}

impl Gui {
  /// The first step's Continue: keep the name (an empty one keeps the last), then the walkthrough.
  pub fn onboard_next(&mut self) {
    let Some(o) = self.onboard.as_mut() else { return };
    let name = clean_name(&o.name.text);
    if !name.is_empty() {
      self.name = name;
    }
    self.start_tour();
  }

  /// The name step's Skip: the walkthrough, with no name asked.
  pub fn onboard_skip_name(&mut self) {
    self.start_tour();
  }

  fn start_tour(&mut self) {
    let now = self.now;
    let Some(o) = self.onboard.as_mut() else { return };
    o.step = Step::Tour;
    o.go(0, now);
    o.playing = true;
    o.load(self.images.as_ref());
  }

  /// Shows slide `i`, pausing there (a person chose it).
  pub fn onboard_go(&mut self, i: usize) {
    let now = self.now;
    let Some(o) = self.onboard.as_mut() else { return };
    o.go(i, now);
    o.playing = false;
    o.load(self.images.as_ref());
  }

  /// The previous or next slide.
  pub fn onboard_step(&mut self, forward: bool) {
    let Some(i) = self.onboard.as_ref().map(|o| o.slide) else { return };
    let to = if forward { i + 1 } else { i.saturating_sub(1) };
    self.onboard_go(to);
  }

  /// Play or pause; at the end, play from the start.
  pub fn onboard_toggle(&mut self) {
    let now = self.now;
    let Some(o) = self.onboard.as_mut() else { return };
    o.toggle(now);
    o.load(self.images.as_ref());
  }

  /// Watch again: from the start.
  pub fn onboard_restart(&mut self) {
    let now = self.now;
    let Some(o) = self.onboard.as_mut() else { return };
    o.go(0, now);
    o.playing = true;
    o.load(self.images.as_ref());
  }

  /// Moves the walkthrough on with the clock, and puts a slide's picture up once it has decoded.
  /// True when it changed.
  pub fn onboard_tick(&mut self) -> bool {
    let now = self.now;
    let Some(o) = self.onboard.as_mut().filter(|o| o.step == Step::Tour) else { return false };
    let mut changed = o.tick(now);
    if o.drawn != o.slide && o.images.get(o.slide).and_then(Option::as_ref).is_some_and(rune::Image::is_ready) {
      o.drawn = o.slide;
      changed = true;
    }
    if changed {
      o.load(self.images.as_ref());
    }
    changed
  }

  /// The video in the system's own player.
  pub fn open_video_elsewhere(&mut self, tx: &mut Tx) {
    if let Some(o) = self.onboard.as_mut() {
      o.playing = false;
    }
    let opened = video_file().map_err(|e| e.to_string()).and_then(|path| tx.open_path(&path).map_err(|e| e.to_string()));
    if let Err(e) = opened {
      self.toast("Could not open the video", e, None, true);
    }
  }

  /// Continue, or Skip on the walkthrough: into the app. The first time, it is saved as done, and
  /// the window says hello.
  pub fn onboard_done(&mut self) {
    let Some(o) = self.onboard.take() else { return };
    if o.again {
      // Shown again from the sidebar or palette: keep a changed name.
      self.save_prefs();
    } else {
      self.onboarded = true;
      self.save_prefs();
      let hello = if self.name.is_empty() { "Welcome to YMUX".to_string() } else { format!("Welcome, {}", self.name) };
      let k = primary();
      self.toast(hello, format!("{k} ⇧ A starts an agent. {k} K opens the palette, where the walkthrough is too."), None, false);
    }
    self.refocus();
  }

  /// The whole welcome again (your name, then the walkthrough), from the sidebar's button or
  /// the palette: for after it was skipped.
  pub fn open_welcome(&mut self) {
    self.close_overlays();
    self.onboard = Some(Onboard::new(Step::Name, &self.name, true));
  }

  /// The palette's "Watch the walkthrough".
  pub fn open_walkthrough(&mut self) {
    self.close_overlays();
    self.onboard = Some(Onboard::new(Step::Tour, &self.name, true));
    self.start_tour();
  }

  /// Keys while onboarding is open. Typing goes to the name field (returning false).
  pub fn onboard_key(&mut self, ev: &KeyEvent) -> bool {
    let Some(step) = self.onboard.as_ref().map(|o| o.step) else { return false };
    match (step, &ev.key) {
      (Step::Name, Key::Enter) => self.onboard_next(),
      (Step::Name, Key::Escape) => self.onboard_skip_name(),
      (Step::Name, _) => return false,
      (Step::Tour, Key::Enter | Key::Escape) => self.onboard_done(),
      (Step::Tour, Key::Text(t)) if t == " " => self.onboard_toggle(),
      (Step::Tour, Key::Left) => self.onboard_step(false),
      (Step::Tour, Key::Right) => self.onboard_step(true),
      (Step::Tour, Key::Home) => self.onboard_go(0),
      (Step::Tour, Key::End) => self.onboard_go(SLIDES.len() - 1),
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
  fn every_slide_is_a_jpeg_of_the_video_frame() {
    for (i, s) in SLIDES.iter().enumerate() {
      assert!(s.image.starts_with(&[0xFF, 0xD8, 0xFF]), "slide {} is not a JPEG", i + 1);
      assert!(s.image.len() > 10_000, "slide {} is empty", i + 1);
      assert!(!s.caption.is_empty());
    }
    assert!(VIDEO.len() > 100_000 && &VIDEO[4..8] == b"ftyp", "the video is an MP4");
  }

  #[test]
  fn the_walkthrough_plays_to_the_end_and_stops() {
    let mut o = Onboard::new(Step::Tour, "", false);
    o.go(0, 10.0);
    o.playing = true;
    assert!(!o.tick(10.0 + SLIDE_SECS - 0.1), "not before its time");
    assert!(o.tick(10.0 + SLIDE_SECS));
    assert_eq!(o.slide, 1);
    let mut t = 10.0 + SLIDE_SECS;
    for _ in 0..100 {
      t += SLIDE_SECS;
      o.tick(t);
    }
    assert_eq!(o.slide, SLIDES.len() - 1);
    assert!(!o.playing, "stops on the last slide");
    assert!(!o.tick(t + 100.0));
  }

  #[test]
  fn play_at_the_end_starts_over_and_pause_holds() {
    let mut o = Onboard::new(Step::Tour, "", false);
    o.go(SLIDES.len() - 1, 0.0);
    o.toggle(5.0);
    assert!(o.playing && o.slide == 0 && o.since == 5.0);
    o.toggle(6.0);
    assert!(!o.playing);
    assert!(!o.tick(1000.0), "paused stays put");
    assert_eq!(o.slide, 0);
    o.go(999, 0.0);
    assert_eq!(o.slide, SLIDES.len() - 1, "clamped");
  }

  #[test]
  fn a_written_video_is_reused() {
    let dir = std::env::temp_dir().join(format!("ymux-onboard-{}", std::process::id()));
    let a = video_file_in(&dir).expect("written");
    assert_eq!(std::fs::metadata(&a).unwrap().len(), VIDEO.len() as u64);
    // A stale or cut-short copy is replaced.
    std::fs::write(&a, b"old").unwrap();
    let b = video_file_in(&dir).expect("rewritten");
    assert_eq!((a.clone(), std::fs::metadata(&b).unwrap().len()), (b, VIDEO.len() as u64));
    let _ = std::fs::remove_dir_all(dir);
  }
}
