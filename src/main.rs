use clap::Parser;
use ymux::cli::{Cli, Cmd};
use ymux::hub::NewPane;

fn main() {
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

fn run(cli: Cli) -> anyhow::Result<i32> {
  let socket_explicit = cli.global.socket.clone();
  match &cli.cmd {
    None => {
      // Inside a pane, YMUX_SOCKET names the server we are in; a nested TUI
      // needs its own session.
      if std::env::var("YMUX_PANE_ID").is_ok() && socket_explicit.is_none() && cli.global.session == "default" {
        anyhow::bail!("already inside ymux (pane {}). Use `ymux new` to open a pane, or `ymux --session other` for a separate server.", std::env::var("YMUX_PANE_ID").unwrap_or_default());
      }
      let socket = socket_explicit.unwrap_or_else(|| ymux::ipc::default_socket(&cli.global.session));
      let opts = cli.global.server.options(socket)?;
      let running = ymux::server::start(&opts)?;
      let hub = running.hub.clone();
      hub.new_workspace(None, None, NewPane { argv: cli.first.clone(), focus: true, proxy: true, ..Default::default() }, true)?;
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
