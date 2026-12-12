use clap::Parser;
use ymux::cli::{Cli, Cmd};
use ymux::hub::NewPane;

fn main() {
  // Before any pane exists: the bundled ConPTY must win the DLL search.
  let _ = ymux::conpty::install();
  let cli = Cli::parse();
  let code = match run(cli) {
    Ok(c) => c,
    Err(e) => {
      eprintln!("ymux: {e:#}");
      1
    }
  };
  std::process::exit(code);
}

/// Inside a pane, YMUX_SOCKET names the server we are in; a nested UI needs
/// its own session.
fn check_not_nested(cli: &Cli, socket: Option<&str>) -> anyhow::Result<()> {
  if std::env::var("YMUX_PANE_ID").is_ok() && socket.is_none() && cli.global.session == "default" {
    anyhow::bail!("already inside ymux (pane {}). Use `ymux new` to open a pane, or `ymux --session other` for a separate server.", std::env::var("YMUX_PANE_ID").unwrap_or_default());
  }
  Ok(())
}

fn tui(cli: &Cli, opts: &ymux::server::ServerOptions, argv: Vec<String>) -> anyhow::Result<i32> {
  let running = ymux::server::start(opts)?;
  let hub = running.hub.clone();
  hub.new_workspace(None, None, NewPane { argv, focus: true, proxy: true, ..Default::default() }, true)?;
  let prefix = std::env::var("YMUX_PREFIX").unwrap_or_else(|_| "C-b".into());
  let result = ymux::tui::Tui::new(hub.clone(), &prefix, &cli.global.session).run();
  for (_, _, _, panes) in hub.sidebar() {
    for p in panes {
      p.kill();
    }
  }
  running.runtime.shutdown_timeout(std::time::Duration::from_millis(200));
  result.map(|_| 0)
}

/// Asks a server already on `socket` to bring its window forward. True when one did.
#[cfg(feature = "gui")]
fn raise_running(socket: &str) -> bool {
  let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return false };
  rt.block_on(async {
    let ask = async {
      let mut c = ymux::ipc::Client::connect(socket).await?;
      c.call("app.raise", serde_json::json!({})).await
    };
    matches!(tokio::time::timeout(std::time::Duration::from_secs(2), ask).await, Ok(Ok(v)) if v == serde_json::json!(true))
  })
}

fn run(cli: Cli) -> anyhow::Result<i32> {
  let socket_explicit = cli.global.socket.clone();
  match &cli.cmd {
    None => {
      check_not_nested(&cli, socket_explicit.as_deref())?;
      let socket = socket_explicit.unwrap_or_else(|| ymux::ipc::default_socket(&cli.global.session));
      let opts = cli.global.server.options(socket)?;
      if cli.global.server.no_window {
        // As `ymux server`, with the first pane the window would have opened.
        ymux::server::run_headless(&opts, Some(cli.first.clone()))?;
        return Ok(0);
      }
      #[cfg(feature = "gui")]
      {
        // Opened again (a second double-click, the Dock, a shortcut) while the window is open:
        // bring that window forward instead of failing on the busy socket.
        if raise_running(&opts.socket) {
          println!("{}", serde_json::json!({"ymux": "app", "socket": opts.socket, "already_open": true}));
          return Ok(0);
        }
        return ymux::gui::run(&opts, cli.first.clone()).map(|_| 0);
      }
      // Built without the window: the terminal UI.
      #[cfg(not(feature = "gui"))]
      return tui(&cli, &opts, cli.first.clone());
    }
    Some(Cmd::Tui { first }) => {
      check_not_nested(&cli, socket_explicit.as_deref())?;
      let socket = socket_explicit.unwrap_or_else(|| ymux::ipc::default_socket(&cli.global.session));
      let opts = cli.global.server.options(socket)?;
      let argv = if first.is_empty() { cli.first.clone() } else { first.clone() };
      tui(&cli, &opts, argv)
    }
    Some(Cmd::Server { first }) => {
      let socket = socket_explicit.unwrap_or_else(|| ymux::ipc::default_socket(&cli.global.session));
      let opts = cli.global.server.options(socket)?;
      let first = if first.is_empty() { None } else { Some(first.clone()) };
      ymux::server::run_headless(&opts, first)?;
      Ok(0)
    }
    Some(cmd) => {
      let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
      rt.block_on(ymux::cli::run_client(&cli, cmd))
    }
  }
}
