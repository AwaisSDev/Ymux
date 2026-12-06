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

fn run(cli: Cli) -> anyhow::Result<i32> {
  let socket_explicit = cli.global.socket.clone();
  match &cli.cmd {
    None => {
      check_not_nested(&cli, socket_explicit.as_deref())?;
      let socket = socket_explicit.unwrap_or_else(|| ymux::ipc::default_socket(&cli.global.session));
      let opts = cli.global.server.options(socket)?;
      let s = &cli.global.server;
      if s.web || s.no_window || !cfg!(feature = "gui") {
        ymux::app::run(&opts, ymux::app::AppOptions { ui_port: s.ui_port, open_window: !s.no_window, first: cli.first.clone() })?;
      } else {
        #[cfg(feature = "gui")]
        ymux::gui::run(&opts, cli.first.clone())?;
      }
      Ok(0)
    }
    Some(Cmd::Tui { first }) => {
      check_not_nested(&cli, socket_explicit.as_deref())?;
      let socket = socket_explicit.unwrap_or_else(|| ymux::ipc::default_socket(&cli.global.session));
      let opts = cli.global.server.options(socket)?;
      let running = ymux::server::start(&opts)?;
      let hub = running.hub.clone();
      let argv = if first.is_empty() { cli.first.clone() } else { first.clone() };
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
