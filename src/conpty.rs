//! Windows: use a current ConPTY instead of the one in Windows 10.
//!
//! The inbox ConPTY of Windows 10 reflows and repaints its buffer on every
//! resize in ways that garble full-screen programs (Claude Code's prompt box,
//! status lines, the header). Windows Terminal and VS Code ship their own
//! `conpty.dll` + `OpenConsole.exe`; ymux embeds the same pair (see
//! `vendor/conpty/README.md`), unpacks it once, and points the DLL search path
//! at it. `portable-pty` loads a `conpty.dll` found there in preference to
//! `kernel32`, so this must run before the first pane is created.

use std::path::PathBuf;

/// "bundled" when the embedded ConPTY is active, "system" otherwise.
pub fn kind() -> &'static str {
  if ACTIVE.load(std::sync::atomic::Ordering::Relaxed) { "bundled" } else { "system" }
}

static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(all(windows, target_arch = "x86_64"))]
mod imp {
  pub const VERSION: &str = "1.25.261109001";
  pub static DLL: &[u8] = include_bytes!("../vendor/conpty/x64/conpty.dll");
  pub static HOST: &[u8] = include_bytes!("../vendor/conpty/x64/OpenConsole.exe");
}

/// Unpacks and activates the bundled ConPTY. Returns its folder, or None
/// when the system ConPTY stays in use.
pub fn install() -> Option<PathBuf> {
  #[cfg(all(windows, target_arch = "x86_64"))]
  {
    use std::os::windows::ffi::OsStrExt;
    if std::env::var_os("YMUX_SYSTEM_CONPTY").is_some_and(|v| v != "0") {
      return None;
    }
    let dir = crate::hooks::data_dir().join("conpty").join(imp::VERSION);
    let write = |path: PathBuf, bytes: &[u8]| -> std::io::Result<()> {
      if std::fs::metadata(&path).map(|m| m.len() as usize == bytes.len()).unwrap_or(false) {
        return Ok(());
      }
      if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
      }
      let tmp = path.with_extension("tmp");
      std::fs::write(&tmp, bytes)?;
      std::fs::rename(&tmp, &path)
    };
    // conpty.dll looks for OpenConsole.exe in <its dir>\<arch>\ (and next to
    // itself on older builds).
    let ok = write(dir.join("conpty.dll"), imp::DLL).is_ok()
      && write(dir.join("x64").join("OpenConsole.exe"), imp::HOST).is_ok()
      && write(dir.join("OpenConsole.exe"), imp::HOST).is_ok();
    if !ok {
      return None;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let set = unsafe { windows_sys::Win32::System::LibraryLoader::SetDllDirectoryW(wide.as_ptr()) };
    if set == 0 {
      return None;
    }
    ACTIVE.store(true, std::sync::atomic::Ordering::Relaxed);
    Some(dir)
  }
  #[cfg(not(all(windows, target_arch = "x86_64")))]
  {
    None
  }
}

/// The Windows build number (e.g. 19045), for xterm.js's ConPTY heuristics.
pub fn windows_build() -> Option<u32> {
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("cmd").args(["/c", "ver"]).creation_flags(0x0800_0000).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    // "Microsoft Windows [Version 10.0.19045.5737]"
    let v = s.split("Version ").nth(1)?;
    v.split('.').nth(2)?.trim_end_matches(']').parse().ok()
  }
  #[cfg(not(windows))]
  {
    None
  }
}
