//! Windows: the YMUX icon in ymux.exe, so Explorer, shortcuts and a pinned taskbar button show
//! it. (The running window gets it from `rune::set_app_icon`, on every platform.)

fn main() {
  println!("cargo:rerun-if-changed=assets/icons/ymux.ico");
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icons/ymux.ico");
    res.set("ProductName", "YMUX");
    res.set("FileDescription", "YMUX");
    if let Err(e) = res.compile() {
      // A build without the resource compiler still works; only the file's icon is missing.
      println!("cargo:warning=ymux.exe has no icon: {e}");
    }
  }
}
