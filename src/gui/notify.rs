//! Desktop notifications while the window is in the background, as the web
//! UI posted them while its page was hidden: one per pane (a newer one
//! replaces it), and a click brings the window forward on that pane.
//!
//! `rune-notify` posts through the notification server on Linux,
//! `UNUserNotificationCenter` from a bundled app on macOS, and toasts on
//! Windows under the identity `register` gives the process.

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

/// The Windows identity for a copy of ymux.exe that isn't in the MSIX
/// package (its `AppUserModelID`).
#[cfg(windows)]
const WINDOWS_ID: &str = "YMUX.Desktop";

/// Gives the process the identity its notifications come from. Called before
/// the window opens, so on Windows the taskbar groups the window under it.
///
/// - Linux: names the app (and its `ymux.desktop` entry) in each one.
/// - Windows, from the MSIX package: the package's own app
///   (`<family>!YMUX`, as AppxManifest.xml declares it), nothing written.
/// - Windows otherwise: `YMUX.Desktop`, with its name and icon under
///   `HKEY_CURRENT_USER\Software\Classes\AppUserModelId`, which Windows
///   needs before it shows an unpackaged app's toasts. The icon is written to
///   the data dir.
/// - macOS: the bundle already says who it is.
pub fn register(data_dir: &std::path::Path) {
  #[cfg(target_os = "linux")]
  {
    let _ = data_dir;
    let _ = rune_notify::register(&rune_notify::Identity::new("ymux", "YMUX"));
  }
  #[cfg(windows)]
  {
    let result = match package_family() {
      Some(family) => rune_notify::adopt(&rune_notify::Identity::new(format!("{family}!YMUX"), "YMUX")),
      None => {
        let mut id = rune_notify::Identity::new(WINDOWS_ID, "YMUX");
        let icon = data_dir.join("ymux-notify.png");
        if std::fs::create_dir_all(data_dir).and_then(|_| std::fs::write(&icon, ICON)).is_ok() {
          id = id.icon(icon);
        }
        rune_notify::register(&id)
      }
    };
    if let Err(e) = result {
      eprintln!("ymux: desktop notifications are off: {e}");
    }
  }
  #[cfg(not(any(target_os = "linux", windows)))]
  let _ = data_dir;
}

#[cfg(windows)]
static ICON: &[u8] = include_bytes!("../../assets/icons/ymux-150.png");

/// The MSIX package's family name when this process runs from it.
#[cfg(windows)]
fn package_family() -> Option<String> {
  use windows_sys::Win32::Foundation::ERROR_SUCCESS;
  use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
  let mut buf = [0u16; 256];
  let mut len = buf.len() as u32;
  // SAFETY: `len` is the buffer's size in characters; Windows writes at most that many.
  let r = unsafe { GetCurrentPackageFamilyName(&mut len, buf.as_mut_ptr()) };
  // Without a package this is APPMODEL_ERROR_NO_PACKAGE.
  (r == ERROR_SUCCESS && len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
}

impl Notifier {
  /// Starts asking for a server and hands clicks back as
  /// `{"type": "notification.click", "pane": …}` events.
  pub fn start(events: Sender<Value>, wake: impl Fn() + Send + Sync + 'static) -> Notifier {
    let n = Notifier::default();
    let ready = n.ready.clone();
    let _ = std::thread::Builder::new().name("ymux-notify".into()).spawn(move || {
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
