//! Desktop notifications while the window is in the background, as the web
//! UI posted them while its page was hidden: one per pane (a newer one
//! replaces it), and a click brings the window forward on that pane.
//!
//! `rune-notify` posts through the notification server on Linux and
//! `UNUserNotificationCenter` from a bundled app on macOS. On Windows it
//! posts only for a process with an app identity, which YMUX doesn't claim
//! yet, so there it does nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use serde_json::{Value, json};

/// Whether a notification server answered; asked off the UI thread, since
/// the first ask can wait seconds for the session bus.
#[derive(Clone, Default)]
pub struct Notifier {
  ready: Arc<AtomicBool>,
}

/// The notification id for a pane, so a pane has at most one.
pub fn id_for(pane: Option<&str>) -> String {
  match pane {
    Some(p) => format!("ymux-{p}"),
    None => "ymux".into(),
  }
}

impl Notifier {
  /// Starts asking for a server and hands clicks back as
  /// `{"type": "notification.click", "pane": …}` events.
  pub fn start(events: Sender<Value>, wake: impl Fn() + Send + Sync + 'static) -> Notifier {
    let n = Notifier::default();
    let ready = n.ready.clone();
    let _ = std::thread::Builder::new().name("ymux-notify".into()).spawn(move || {
      // On Linux this only names the app (and its `ymux.desktop` entry) in
      // each notification; elsewhere it would register an identity.
      #[cfg(target_os = "linux")]
      let _ = rune_notify::register(&rune_notify::Identity::new("ymux", "YMUX"));
      if !rune_notify::available() {
        return;
      }
      let events = std::sync::Mutex::new(events);
      rune_notify::on_click(move |click| {
        let pane = click.get("pane").map(str::to_string);
        if let Ok(tx) = events.lock() {
          let _ = tx.send(json!({ "type": "notification.click", "pane": pane }));
        }
        wake();
      });
      ready.store(true, Ordering::Relaxed);
    });
    n
  }

  pub fn post(&self, title: &str, body: &str, pane: Option<&str>) {
    if !self.ready.load(Ordering::Relaxed) {
      return;
    }
    let mut n = rune_notify::Notification::new(id_for(pane), title).body(body);
    if let Some(p) = pane {
      n = n.info("pane", p);
    }
    rune_notify::post(&n);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn one_notification_per_pane() {
    assert_eq!(id_for(Some("p3")), "ymux-p3");
    assert_eq!(id_for(None), "ymux");
    // Without a server nothing posts, and nothing panics.
    Notifier::default().post("t", "b", Some("p1"));
  }
}
