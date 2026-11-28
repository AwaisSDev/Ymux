//! Split-tree layout for the panes of one workspace.
//!
//! A workspace is a binary tree: leaves are panes, inner nodes split their
//! area left/right or top/bottom. The tree knows nothing about terminals or
//! the TUI; it only turns an area into one rectangle per pane.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rect {
  pub x: u16,
  pub y: u16,
  pub w: u16,
  pub h: u16,
}

impl Rect {
  pub fn new(x: u16, y: u16, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
  }
  pub fn contains(&self, x: u16, y: u16) -> bool {
    x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
  }
  fn center(&self) -> (i32, i32) {
    (self.x as i32 * 2 + self.w as i32, self.y as i32 * 2 + self.h as i32)
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Split {
  /// New pane to the right (side by side).
  Right,
  /// New pane below (stacked).
  Down,
}

impl Split {
  pub fn parse(s: &str) -> Option<Split> {
    match s.to_ascii_lowercase().as_str() {
      "right" | "r" | "h" | "horizontal" | "vertical-line" => Some(Split::Right),
      "down" | "d" | "v" | "vertical" | "below" => Some(Split::Down),
      _ => None,
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
  Left,
  Right,
  Up,
  Down,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
  Leaf(String),
  Node { split: Split, ratio: f32, a: Box<Layout>, b: Box<Layout> },
}

impl Layout {
  pub fn leaf(id: &str) -> Layout {
    Layout::Leaf(id.to_string())
  }

  pub fn panes(&self) -> Vec<String> {
    let mut out = Vec::new();
    self.collect(&mut out);
    out
  }

  fn collect(&self, out: &mut Vec<String>) {
    match self {
      Layout::Leaf(id) => out.push(id.clone()),
      Layout::Node { a, b, .. } => {
        a.collect(out);
        b.collect(out);
      }
    }
  }

  pub fn contains(&self, id: &str) -> bool {
    match self {
      Layout::Leaf(x) => x == id,
      Layout::Node { a, b, .. } => a.contains(id) || b.contains(id),
    }
  }

  /// Splits the leaf `target` so that `new` appears next to it. Returns false
  /// when `target` is not in the tree.
  pub fn split(&mut self, target: &str, new: &str, split: Split) -> bool {
    match self {
      Layout::Leaf(id) if id == target => {
        let old = std::mem::replace(self, Layout::leaf(""));
        *self = Layout::Node { split, ratio: 0.5, a: Box::new(old), b: Box::new(Layout::leaf(new)) };
        true
      }
      Layout::Leaf(_) => false,
      Layout::Node { a, b, .. } => a.split(target, new, split) || b.split(target, new, split),
    }
  }

  /// Removes a leaf, collapsing its parent. Returns `None` when the tree
  /// becomes empty (the removed leaf was the root).
  pub fn remove(self, id: &str) -> Option<Layout> {
    match self {
      Layout::Leaf(x) if x == id => None,
      leaf @ Layout::Leaf(_) => Some(leaf),
      Layout::Node { split, ratio, a, b } => match (a.remove(id), b.remove(id)) {
        (Some(a), Some(b)) => Some(Layout::Node { split, ratio, a: Box::new(a), b: Box::new(b) }),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
      },
    }
  }

  /// One rectangle per pane. A one-cell gap is left between siblings for
  /// the border the TUI draws (borders are drawn inside the rectangles, so
  /// the gap is zero here; panes own their full rectangle).
  pub fn rects(&self, area: Rect) -> Vec<(String, Rect)> {
    let mut out = Vec::new();
    self.rects_into(area, &mut out);
    out
  }

  fn rects_into(&self, area: Rect, out: &mut Vec<(String, Rect)>) {
    match self {
      Layout::Leaf(id) => out.push((id.clone(), area)),
      Layout::Node { split, ratio, a, b } => {
        let (ra, rb) = match split {
          Split::Right => {
            let wa = ((area.w as f32) * ratio).round().clamp(1.0, area.w.saturating_sub(1).max(1) as f32) as u16;
            (Rect::new(area.x, area.y, wa, area.h), Rect::new(area.x + wa, area.y, area.w.saturating_sub(wa), area.h))
          }
          Split::Down => {
            let ha = ((area.h as f32) * ratio).round().clamp(1.0, area.h.saturating_sub(1).max(1) as f32) as u16;
            (Rect::new(area.x, area.y, area.w, ha), Rect::new(area.x, area.y + ha, area.w, area.h.saturating_sub(ha)))
          }
        };
        a.rects_into(ra, out);
        b.rects_into(rb, out);
      }
    }
  }

  /// Grows or shrinks the split that directly contains `id` on the given
  /// axis. `delta` is a fraction of the parent (e.g. 0.05).
  pub fn resize(&mut self, id: &str, axis: Split, delta: f32) -> bool {
    match self {
      Layout::Leaf(_) => false,
      Layout::Node { split, ratio, a, b } => {
        if a.resize(id, axis, delta) || b.resize(id, axis, delta) {
          return true;
        }
        if *split == axis && (a.contains(id) || b.contains(id)) {
          let d = if a.contains(id) { delta } else { -delta };
          *ratio = (*ratio + d).clamp(0.1, 0.9);
          return true;
        }
        false
      }
    }
  }
}

impl Layout {
  /// JSON for a GUI: leaves are `{"pane": id}`, nodes carry their `path`
  /// ("" for the root, then "a"/"b" per level) for `set_ratio_at`.
  pub fn to_json(&self) -> serde_json::Value {
    self.to_json_at(String::new())
  }

  fn to_json_at(&self, path: String) -> serde_json::Value {
    match self {
      Layout::Leaf(id) => serde_json::json!({"pane": id}),
      Layout::Node { split, ratio, a, b } => serde_json::json!({
        "split": split, "ratio": ratio, "path": path,
        "a": a.to_json_at(format!("{path}a")), "b": b.to_json_at(format!("{path}b")),
      }),
    }
  }

  pub fn set_ratio_at(&mut self, path: &str, value: f32) -> bool {
    match (self, path.chars().next()) {
      (Layout::Node { ratio, .. }, None) => {
        *ratio = value.clamp(0.08, 0.92);
        true
      }
      (Layout::Node { a, .. }, Some('a')) => a.set_ratio_at(&path[1..], value),
      (Layout::Node { b, .. }, Some('b')) => b.set_ratio_at(&path[1..], value),
      _ => false,
    }
  }
}

/// The pane whose rectangle is the nearest neighbour of `from` in `dir`.
pub fn neighbor(rects: &[(String, Rect)], from: &str, dir: Dir) -> Option<String> {
  let (_, cur) = rects.iter().find(|(id, _)| id == from)?;
  let (cx, cy) = cur.center();
  rects
    .iter()
    .filter(|(id, _)| id != from)
    .filter(|(_, r)| match dir {
      Dir::Left => r.x + r.w <= cur.x,
      Dir::Right => r.x >= cur.x + cur.w,
      Dir::Up => r.y + r.h <= cur.y,
      Dir::Down => r.y >= cur.y + cur.h,
    })
    .filter(|(_, r)| match dir {
      // Must overlap on the other axis.
      Dir::Left | Dir::Right => r.y < cur.y + cur.h && cur.y < r.y + r.h,
      Dir::Up | Dir::Down => r.x < cur.x + cur.w && cur.x < r.x + r.w,
    })
    .min_by_key(|(_, r)| {
      let (x, y) = r.center();
      (x - cx).abs() + (y - cy).abs()
    })
    .map(|(id, _)| id.clone())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn split_remove_and_rects() {
    let mut l = Layout::leaf("p1");
    assert!(l.split("p1", "p2", Split::Right));
    assert!(l.split("p2", "p3", Split::Down));
    assert_eq!(l.panes(), vec!["p1", "p2", "p3"]);
    let r = l.rects(Rect::new(0, 0, 100, 40));
    assert_eq!(r[0].1, Rect::new(0, 0, 50, 40));
    assert_eq!(r[1].1, Rect::new(50, 0, 50, 20));
    assert_eq!(r[2].1, Rect::new(50, 20, 50, 20));
    assert_eq!(neighbor(&r, "p1", Dir::Right).as_deref(), Some("p2"));
    assert_eq!(neighbor(&r, "p2", Dir::Down).as_deref(), Some("p3"));
    assert_eq!(neighbor(&r, "p3", Dir::Left).as_deref(), Some("p1"));
    assert_eq!(neighbor(&r, "p1", Dir::Left), None);
    let l = l.remove("p2").unwrap();
    assert_eq!(l.panes(), vec!["p1", "p3"]);
    let l = l.remove("p1").unwrap();
    assert_eq!(l, Layout::leaf("p3"));
    assert!(l.remove("p3").is_none());
  }

  #[test]
  fn json_paths_and_ratios() {
    let mut l = Layout::leaf("a");
    l.split("a", "b", Split::Right);
    l.split("b", "c", Split::Down);
    let j = l.to_json();
    assert_eq!(j["b"]["path"], "b");
    assert!(l.set_ratio_at("b", 0.3));
    assert!(!l.set_ratio_at("a", 0.3));
    assert_eq!(l.to_json()["b"]["ratio"].as_f64().unwrap() as f32, 0.3);
  }

  #[test]
  fn resize_changes_the_containing_split() {
    let mut l = Layout::leaf("a");
    l.split("a", "b", Split::Right);
    assert!(l.resize("a", Split::Right, 0.1));
    let r = l.rects(Rect::new(0, 0, 100, 10));
    assert_eq!(r[0].1.w, 60);
    assert!(!l.resize("a", Split::Down, 0.1));
  }
}
