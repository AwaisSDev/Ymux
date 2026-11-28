//! `ymux` with no subcommand: the desktop app.
//!
//! Starts the hub, serves the GUI on 127.0.0.1, and opens it in a
//! chromeless app window: Microsoft Edge (installed on every Windows 10 and
//! 11 machine) or Chrome/Chromium in `--app` mode with a private profile,
//! so the window is its own process and closing it quits ymux. Without
//! either browser it opens the default browser and runs until "Quit".

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::server::ServerOptions;
use crate::web::{Web, random_token, start_first};

pub struct AppOptions {
  pub ui_port: u16,
  pub open_window: bool,
  pub first: Vec<String>,
}

fn candidates() -> Vec<PathBuf> {
  let mut v = Vec::new();
  #[cfg(windows)]
  {
    for base in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
      if let Some(b) = std::env::var_os(base) {
        let b = PathBuf::from(b);
        v.push(b.join(r"Microsoft\Edge\Application\msedge.exe"));
        v.push(b.join(r"Google\Chrome\Application\chrome.exe"));
        v.push(b.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
      }
    }
  }
  #[cfg(target_os = "macos")]
  {
    v.push(PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"));
    v.push(PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"));
    v.push(PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"));
  }
  #[cfg(all(unix, not(target_os = "macos")))]
  {
    for n in ["microsoft-edge", "google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "brave-browser"] {
      if let Some(p) = crate::pane::which(n) {
        v.push(p);
      }
    }
  }
  v
}

/// Opens `url` as an app window. Returns the window's process when it is
/// one ymux can wait on.
pub fn open_window(url: &str) -> Option<Child> {
  let profile = crate::hooks::data_dir().join("window");
  let _ = std::fs::create_dir_all(&profile);
  for exe in candidates().into_iter().filter(|p| p.is_file()) {
    let child = Command::new(&exe)
      .arg(format!("--app={url}"))
      .arg(format!("--user-data-dir={}", profile.display()))
      .args(["--no-first-run", "--no-default-browser-check", "--window-size=1440,900", "--disable-features=Translate,msEdgeSidebarV2"])
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn();
    if let Ok(c) = child {
      return Some(c);
    }
  }
  // Fallback: the default browser (no process to wait on).
  #[cfg(windows)]
  let _ = Command::new("cmd").args(["/c", "start", "", url]).spawn();
  #[cfg(target_os = "macos")]
  let _ = Command::new("open").arg(url).spawn();
  #[cfg(all(unix, not(target_os = "macos")))]
  let _ = Command::new("xdg-open").arg(url).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
  None
}

/// Double-clicking ymux.exe gives it a console window of its own. The app
/// does not need it, so it lets go of it (a console shared with a shell is
/// kept).
#[cfg(windows)]
pub fn hide_own_console() {
  use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
  let mut list = [0u32; 4];
  let n = unsafe { GetConsoleProcessList(list.as_mut_ptr(), list.len() as u32) };
  if n == 1 {
    unsafe {
      FreeConsole();
    }
  }
}

#[cfg(not(windows))]
pub fn hide_own_console() {}

pub fn run(server: &ServerOptions, app: AppOptions) -> Result<()> {
  let running = crate::server::start(server)?;
  let hub = running.hub.clone();
  let token = random_token();
  let quit = Arc::new(tokio::sync::Notify::new());
  // The first pane starts when the window reports its size (see web.rs);
  // without a window, after a short wait.
  let web = Web { hub: hub.clone(), token: token.clone(), quit: quit.clone(), first: Arc::new(std::sync::Mutex::new(Some(app.first.clone()))) };
  {
    let w = web.clone();
    let wait = if app.open_window { 15 } else { 10 };
    running.runtime.spawn(async move {
      tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
      start_first(&w);
    });
  }
  let listener = running.runtime.block_on(tokio::net::TcpListener::bind(("127.0.0.1", app.ui_port))).with_context(|| format!("binding the UI on 127.0.0.1:{}", app.ui_port))?;
  let port = listener.local_addr()?.port();
  running.runtime.spawn(crate::web::serve(listener, web));
  let url = format!("http://127.0.0.1:{port}/?token={token}");
  println!("{}", serde_json::json!({"ymux": "app", "url": url, "socket": server.socket, "proxy_url": hub.cfg.proxy_url}));
  let window = if app.open_window { open_window(&url) } else { None };
  if app.open_window {
    hide_own_console();
  }
  let q = quit.clone();
  running.runtime.block_on(async move {
    match window {
      Some(mut child) => {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
          let _ = child.wait();
          let _ = tx.send(());
        });
        tokio::select! {
          _ = rx => {}
          _ = q.notified() => {}
          _ = tokio::signal::ctrl_c() => {}
        }
      }
      None => {
        tokio::select! {
          _ = q.notified() => {}
          _ = tokio::signal::ctrl_c() => {}
        }
      }
    }
  });
  for (_, _, _, panes) in hub.sidebar() {
    for p in panes {
      p.kill();
    }
  }
  running.runtime.shutdown_timeout(std::time::Duration::from_millis(300));
  Ok(())
}
