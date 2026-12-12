//! Where the window opens and how big it is.
//!
//! The window asks for 1440 × 900 points. On a laptop with display scaling (1920 × 1080 at 150 %
//! is 1280 × 720 points, less the taskbar) that is bigger than the screen: the window hangs off
//! the bottom and right, the terminals' last rows are hidden and the frame is hard to grab. So:
//!
//! - the first time, the window opens centred, and is shrunk to fit the screen it opens on;
//! - after that it opens where it was left (size, position, maximized), as `window.json` keeps it,
//!   unless that no longer fits (another monitor, a new scaling), when it is fitted again.

use serde_json::{Value, json};

/// The size the window asks for, in points, before it is fitted to the screen.
pub const DEFAULT_SIZE: (f32, f32) = (1440.0, 900.0);
/// The smallest the window can be made, in points.
pub const MIN_SIZE: (f32, f32) = (640.0, 420.0);
/// How much of the screen's usable area a fitted window takes at most.
const FILL: f32 = 0.92;

/// `want` shrunk to fit a usable area of `work` points (each side at most [`FILL`] of it),
/// never below `min` unless the screen itself is smaller.
pub fn fit_size(want: (f32, f32), work: (f32, f32), min: (f32, f32)) -> (f32, f32) {
  let side = |want: f32, work: f32, min: f32| {
    if !(work.is_finite() && work > 0.0) {
      return want;
    }
    let room = (work * FILL).floor();
    if want <= room { want } else { room.max(min.min(work)) }
  };
  (side(want.0, work.0, min.0), side(want.1, work.1, min.1))
}

/// A placement as `window.json` keeps it.
pub fn placement_json(p: &rune::WindowPlacement) -> Value {
  json!({
    "position": [p.position.0, p.position.1],
    "content_size": [p.content_size.0, p.content_size.1],
    "scale": p.scale,
    "maximized": p.maximized,
    "full_screen": p.full_screen,
    "restore": p.restore.map(|((x, y), (w, h))| json!([x, y, w, h])),
    "work_area": p.work_area.map(|((x, y), (w, h))| json!([x, y, w, h])),
  })
}

fn pair_i32(v: &Value) -> Option<(i32, i32)> {
  Some((i32::try_from(v.get(0)?.as_i64()?).ok()?, i32::try_from(v.get(1)?.as_i64()?).ok()?))
}

fn pair_u32(v: &Value) -> Option<(u32, u32)> {
  Some((u32::try_from(v.get(0)?.as_u64()?).ok()?, u32::try_from(v.get(1)?.as_u64()?).ok()?))
}

fn rect(v: &Value) -> Option<((i32, i32), (u32, u32))> {
  let a = v.as_array()?;
  if a.len() != 4 {
    return None;
  }
  Some((pair_i32(&json!([a[0], a[1]]))?, pair_u32(&json!([a[2], a[3]]))?))
}

/// The placement saved in `window.json`, when there is a sound one: a real size and scale, and a
/// frame that fitted the screen it was on (a window saved bigger than its screen opens fitted).
pub fn placement_from(v: &Value) -> Option<rune::WindowPlacement> {
  let scale = v["scale"].as_f64().filter(|s| s.is_finite() && *s > 0.0 && *s <= 8.0)?;
  let content_size = pair_u32(&v["content_size"]).filter(|(w, h)| *w >= 100 && *h >= 100)?;
  let p = rune::WindowPlacement {
    position: pair_i32(&v["position"])?,
    content_size,
    scale,
    maximized: v["maximized"].as_bool().unwrap_or(false),
    full_screen: v["full_screen"].as_bool().unwrap_or(false),
    restore: rect(&v["restore"]),
    work_area: rect(&v["work_area"]),
    ..Default::default()
  };
  let (w, h) = p.restore.map(|(_, s)| s).unwrap_or(p.content_size);
  if let Some((_, (ww, wh))) = p.work_area
    && (w > ww || h > wh)
  {
    return None;
  }
  Some(p)
}

/// Whether the platform reports a screen's usable area in a way the window can be fitted to.
/// Wayland compositors place and size windows themselves.
fn can_fit() -> bool {
  if cfg!(any(target_os = "linux", target_os = "freebsd")) {
    return std::env::var_os("WAYLAND_DISPLAY").is_none();
  }
  true
}

/// Runs when the native window is made (before it is first shown on Windows, where it stays
/// cloaked until its first frame): a window bigger than its screen's usable area is shrunk to fit
/// and centred.
pub fn fit_to_display(handle: &rune::WindowHandle) {
  if !can_fit() {
    return;
  }
  let Some(display) = handle.display() else { return };
  let placement = handle.placement();
  if placement.is_some_and(|p| p.maximized || p.full_screen) {
    return;
  }
  let scale = if display.scale.is_finite() && display.scale > 0.0 { display.scale } else { 1.0 };
  let (_, (ww, wh)) = display.work_area();
  let work = ((ww as f64 / scale) as f32, (wh as f64 / scale) as f32);
  let current = placement.map(|p| p.logical_content_size()).filter(|(w, h)| *w > 0.0 && *h > 0.0).unwrap_or(DEFAULT_SIZE);
  // A frame's title bar and borders take room too.
  let work = ((work.0 - 16.0).max(0.0), (work.1 - 40.0).max(0.0));
  let fitted = fit_size(current, work, MIN_SIZE);
  if (fitted.0 - current.0).abs() >= 1.0 || (fitted.1 - current.1).abs() >= 1.0 {
    handle.resize_instant(fitted);
    handle.center();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn big_screens_keep_the_default() {
    assert_eq!(fit_size(DEFAULT_SIZE, (2560.0, 1400.0), MIN_SIZE), DEFAULT_SIZE);
    assert_eq!(fit_size(DEFAULT_SIZE, (1920.0, 1040.0), MIN_SIZE), DEFAULT_SIZE);
  }

  #[test]
  fn scaled_laptops_get_a_window_that_fits() {
    // 1920 × 1080 at 150 %, less a 48-pixel taskbar: 1280 × 688 points.
    let (w, h) = fit_size(DEFAULT_SIZE, (1280.0, 688.0), MIN_SIZE);
    assert!(w <= 1280.0 * FILL && h <= 688.0 * FILL, "{w} × {h}");
    assert!(w >= MIN_SIZE.0 && h >= MIN_SIZE.1);
    // 1366 × 768 at 100 %.
    let (w, h) = fit_size(DEFAULT_SIZE, (1366.0, 728.0), MIN_SIZE);
    assert!(w <= 1366.0 && h <= 728.0 * FILL);
  }

  #[test]
  fn tiny_screens_never_get_more_than_the_screen() {
    let (w, h) = fit_size(DEFAULT_SIZE, (600.0, 400.0), MIN_SIZE);
    assert!(w <= 600.0 && h <= 400.0, "{w} × {h}");
  }

  #[test]
  fn unknown_screens_change_nothing() {
    assert_eq!(fit_size(DEFAULT_SIZE, (0.0, f32::NAN), MIN_SIZE), DEFAULT_SIZE);
  }

  #[test]
  fn placements_round_trip_through_window_json() {
    let p = rune::WindowPlacement {
      position: (-1200, 40),
      content_size: (1600, 1000),
      scale: 1.5,
      maximized: true,
      restore: Some(((-1180, 60), (1500, 900))),
      work_area: Some(((-1920, 0), (1920, 1040))),
      ..Default::default()
    };
    let back = placement_from(&placement_json(&p)).expect("sound");
    assert_eq!((back.position, back.content_size, back.scale, back.maximized, back.restore, back.work_area), (p.position, p.content_size, p.scale, p.maximized, p.restore, p.work_area));
  }

  #[test]
  fn unsound_placements_are_dropped() {
    assert!(placement_from(&Value::Null).is_none());
    assert!(placement_from(&json!({"position": [0, 0], "content_size": [10, 10], "scale": 1.0})).is_none(), "too small");
    assert!(placement_from(&json!({"position": [0, 0], "content_size": [1600, 1000], "scale": 0.0})).is_none(), "no scale");
    let too_big = json!({"position": [0, 0], "content_size": [2160, 1350], "scale": 1.5, "work_area": [0, 0, 1920, 1032]});
    assert!(placement_from(&too_big).is_none(), "bigger than its screen");
    let ok = json!({"position": [10, 10], "content_size": [1600, 900], "scale": 1.0, "work_area": [0, 0, 1920, 1032]});
    assert!(placement_from(&ok).is_some());
  }
}
