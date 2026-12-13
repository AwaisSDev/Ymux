# YMUX documentation

YMUX is a free, open-source terminal multiplexer for AI coding agents. It runs Claude Code, Codex, Gemini CLI, OpenCode, Aider and any other command-line program side by side in one native window on Windows, macOS and Linux. It shows which agent is working, which one is done and which one needs you, lets agents message and drive each other, and measures prompt caching per pane through a local proxy.

Current version: 1.0.1. License: MIT. Source code: [github.com/AwaisSDev/Ymux](https://github.com/AwaisSDev/Ymux).

## Install

### macOS and Linux

One line. It installs the latest release to `~/.local/bin` (set `YMUX_INSTALL_DIR` to change it):

```bash
curl -fsSL https://ymux.site/install.sh | sh
```

On Linux (x86_64), YMUX runs on any distribution with glibc 2.31 or newer: Ubuntu 20.04, Debian 11, Fedora 32 and later.

### Homebrew

For macOS, and Linux on x86_64:

```bash
brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
brew install ymux
```

### Windows 10 and 11

Download `ymux.exe` from [the latest release](https://github.com/AwaisSDev/Ymux/releases/latest) and double-click it. Until the Microsoft Store listing is live, Windows shows "Windows protected your PC" for the unsigned file: click **More info**, then **Run anyway**. YMUX needs Windows 10 version 1809 or later for ConPTY. The default shell is `pwsh`, then `powershell`, then `cmd`. Set `YMUX_SHELL` to change it.

### From source

```bash
cargo install --git https://github.com/AwaisSDev/Ymux
```

There is nothing else to install: YMUX is one file. Run it and it opens in its own window.

## Quick start

```bash
ymux                      # the app window, with your shell
ymux -- claude            # the app with Claude Code in the first pane
ymux tui                  # the terminal UI instead of a window
ymux setup                # optional: hooks in ~/.claude/settings.json + the ymux skill
```

Press `Ctrl+Shift+A` to add an agent pane, or `Ctrl+K` to open the command palette. When a pane needs a decision, press `Ctrl+Shift+U` to jump to it.

## The app window

`ymux` opens a native window in the same process as the server: no browser, no Electron and no local web server. Closing the window quits YMUX. Terminals draw on the GPU in Geist Mono, with 16, 256 and true colours, wide characters and emoji. Text reflows when a pane changes width, scrollback included.

`ymux --no-window` runs the server and the first pane headless, as `ymux server` does.

- **Sidebar:** one card per workspace, with its latest notification, git branch and folder, a chip per pane with a state dot, and a badge for panes that want you.
- **Panes:** each has a header with the agent icon, title, branch and folder, the cache hit rate and cost, unread messages and a state chip: Working, Done or Needs you.
- **Notifications:** toasts in the window, and desktop notifications when the window is in the background.
- **Splits:** drag the gaps between panes to resize them.
- **Browser panes** (`Ctrl+Shift+B`): open a page such as `localhost:3000` in your browser, with an "Open again" button in the pane.
- **Command palette** (`Ctrl+K`): new terminal, Claude, Codex or Gemini panes, browser, workspace, rename, close, cache mode and keep-alive. Type a URL to open it, or a command to run it in a new pane.
- **Text size:** `Ctrl+=`, `Ctrl+-`, `Ctrl+0`, or `Ctrl` with the mouse wheel.

### Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Command palette |
| `Ctrl+Shift+D` / `Ctrl+Shift+E` | Split right / down |
| `Ctrl+Shift+A` | New agent pane |
| `Ctrl+Shift+B` | Browser pane |
| `Ctrl+Shift+T` | New workspace |
| `Ctrl+Shift+W` | Close pane |
| `Ctrl+Shift+U` | Jump to the pane that needs you |
| `Ctrl+Alt+arrows` | Move focus |
| `Alt+1` to `Alt+9` | Switch workspace |
| `Ctrl+Shift+S` | Toggle sidebar |
| `Ctrl+C` / `Ctrl+V` | Copy (when text is selected) / paste |

## The terminal UI

`ymux tui` runs YMUX inside your current terminal, like tmux. The prefix is `Ctrl-b` (set `YMUX_PREFIX=C-a` to change it). After the prefix:

| Key | Action |
|---|---|
| <code>&#124;</code> or `%` / `-` or `"` | Split right / down |
| `a` | New agent pane (asks for the command, `claude` by default) |
| `c` | New workspace |
| `n`, `p`, `1` to `9` | Switch workspace |
| Arrows or `hjkl` / `HJKL` | Move focus / resize |
| `z` | Zoom pane |
| `u` | Jump to the pane that needs you |
| `[` | Scroll mode (the mouse wheel works too) |
| `r` / `R` | Rename pane / workspace |
| `x` | Close pane |
| `b` | Toggle sidebar |
| `?` | Help |
| `q` | Quit |

## How YMUX knows an agent needs you

| Source | What it reports |
|---|---|
| Claude Code hooks | Prompt submitted: working. Permission prompt: needs you. Stop: done, with the last message as the notification. YMUX passes its hooks with `--settings`, so your own settings stay untouched. |
| Codex | `notify` on launch: turn complete means done. |
| Escape sequences from any program | OSC 9, OSC 777 and OSC 99 notifications, OSC 9;4 progress, OSC 7 working directory, OSC 0/2 title, and BEL for attention. |
| Output | Quiet for 1.5 seconds (`--quiet-ms`) means idle. |

A pane waiting on a decision gets a red line, a count in the sidebar and a desktop notification.

## Agents talking to each other

Every pane gets `YMUX_SOCKET`, `YMUX_PANE_ID`, `YMUX_WORKSPACE_ID`, `YMUX_PARENT_PANE` (when another pane started it), `ymux` on its `PATH`, and `ANTHROPIC_BASE_URL` pointing at the cache proxy. So an agent can start, watch and message other agents:

```bash
ymux new --agent claude --name tests --prompt "run the tests and fix failures"
ymux wait tests --until done
ymux read tests -n 40
ymux msg --to tests "also cover the Windows path case"
ymux msg --to parent --file report.md
ymux inbox --wait 60
ymux send p4 "cargo build" --enter
ymux notify "ready for review"
ymux events                     # JSON lines: notifications, messages, state changes
```

How a message reaches its target depends on the target's state:

- **Claude Code while busy:** the message is queued and added as context at its next step through the `PostToolUse` hook. If Claude is about to stop, the `Stop` hook hands it the messages so it keeps going and answers them.
- **An agent idle at its prompt:** the message is typed in, labelled as coming from a peer and not from the user.
- **An agent waiting on a permission dialog:** never typed into. The message waits in its inbox.
- **Shells and other programs:** the inbox (`ymux inbox`).

### Driving another agent's session

`ymux ctl` changes another Claude Code session's settings and runs commands in it. It waits until that agent is at its prompt, then prints the end of its screen.

```bash
ymux ctl tests model sonnet          # /model
ymux ctl tests effort xhigh          # /effort
ymux ctl tests mode plan             # permission mode
ymux ctl tests run "cargo test"      # runs in that session's shell
ymux ctl tests slash "/review"       # any slash command
ymux ctl tests interrupt             # Esc
```

`ctl` will never switch an agent to `bypassPermissions` or `dontAsk`: only you can turn off permission prompts.

## Fan-out research

`ymux fanout` splits one question across several agents:

```bash
ymux fanout --agent claude --brief @brief.md \
  --task "survey prior art" --task "trace our code paths" --task "list the risks" --wait
```

Each worker's prompt is the same brief, byte for byte, followed by its own task and where to write its report. YMUX starts the first worker and waits until its prompt prefix is in the cache, so the other workers read that prefix at a tenth of the price instead of each writing it again. Workers message the caller when they finish.

## Prompt caching, measured

Every pane's Anthropic API traffic goes through a local proxy that streams responses through unchanged and records their usage, per pane:

```bash
ymux cache
# p1  38 req  hit 96.1%  read 1.21M  write 48.2k  uncached 1.1k  out 31.0k  $0.4123 (no-cache $2.9010, saved 86%)
```

- **Cache-health check:** when a request reads much less from the cache than the previous request of the same conversation cached, the pane shows a red `cache miss!` pill and `ymux cache` explains why.
- **`--cache-mode optimize`:** for programs that send no `cache_control`, YMUX adds cache breakpoints (never more than four). Requests that already have them, such as Claude Code's, are forwarded byte for byte.
- **`--keepalive`:** keeps an idle pane's cache warm, so coming back costs a cache read instead of a full re-write. Off by default because it spends tokens.
- **Cache-stable panes:** every pane gets the same agent system prompt, so they share one cached prefix.

`--no-proxy` turns the proxy off, and `ymux new --no-proxy` does it for one pane.

## Architecture

- One process holds the hub: workspaces, split trees, panes, inboxes and notifications.
- Panes run on ConPTY on Windows and a Unix pty elsewhere.
- The control socket is a named pipe on Windows and a Unix socket in a private directory elsewhere. The protocol is JSON lines; `ymux methods` lists every method.
- `ymux server` runs the hub without a UI, for scripts and CI. `--session NAME` runs several independent servers.

## Not done yet

- Panes live as long as the app. There is no detach and attach like tmux yet.
- Browser panes open in your browser rather than inside the window.
- Gemini CLI, OpenCode and other agents report state through escape sequences and output only, without native hooks yet.

## Privacy and telemetry

Release builds send one small anonymous ping when the app starts and every 30 minutes: a random install ID, the version, the OS and CPU architecture, and token counts from the cache proxy. Never file names, paths, commands, prompts, responses, terminal content, usernames or API keys. Turn it off with `--no-telemetry`, `YMUX_NO_TELEMETRY=1` or `DO_NOT_TRACK=1`. Details: [Privacy](https://www.ymux.site/privacy).

## License

YMUX is open source under the [MIT license](https://github.com/AwaisSDev/Ymux/blob/HEAD/LICENSE). Bundled third-party files keep their own licenses.
