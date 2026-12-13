# YMUX

A terminal multiplexer for AI coding agents. Windows first (ConPTY), and it also runs on Linux and macOS.

Run Claude Code, Codex, Gemini, the Codeply harness or any CLI in split panes. YMUX shows which agent is working, which one is done and which one needs you. Agents can start, message and drive each other over a local socket. A local Anthropic proxy measures prompt caching per pane and can improve it.

```
 ymux  default               │┏ p1 claude ⎇ main ━━━━━━━━━━━━━━━━━━━━━━━┓╭ p2 worker-1 ───────────────────╮
                             │┃                                          ┃│                                │
▸ 1 ws1 w1                   │┃  ...                                     ┃│  ...                           │
▌  ⠹ p1 claude               │┃                                          ┃│                                │
       ⎇ main · 96% $0.41    │┃                                          ┃╰────────────────────────────────╯
   ✓ p2 worker-1             │┃                                          ┃╭ p3 worker-2 ───────────────────╮
▌  ◆ p3 needs you            │┃                                          ┃│  Allow `rm -rf build`? (y/n)   │
       review                │┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛╰────────────────────────────────╯
 ^b ? help                                                     cache 94% · 1.2M read · $0.512
```

![ymux app](docs/app.png)

## Install

**macOS and Linux**, one line (installs to `~/.local/bin`, no security prompt):

```bash
curl -fsSL https://ymux.site/install.sh | sh
```

On Linux (x86_64) YMUX runs on any distribution with glibc 2.31 or newer: Ubuntu 20.04, Debian 11, Fedora 32 and later.

**Homebrew** (macOS, and Linux on x86_64):

```bash
brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
brew install ymux
```

**Windows 10/11:** download `ymux.exe` from [ymux.site](https://ymux.site) or the [latest release](../../releases/latest) and double-click it. Until the Microsoft Store listing is live, Windows shows "Windows protected your PC" for the unsigned file: click **More info → Run anyway**. YMUX needs Windows 10 1809 or later for ConPTY. The default shell is `pwsh`, then `powershell`, then `cmd`. Set `YMUX_SHELL` to change it.

Nothing to install beyond the one file: run it and YMUX opens in its own window.

From source: `cargo install --git https://github.com/AwaisSDev/Ymux`

## Use

```bash
ymux                      # the app window, with your shell
ymux -- claude            # the app with Claude Code in the first pane
ymux tui                  # the terminal UI instead of a window
ymux setup                # optional: hooks in ~/.claude/settings.json + the ymux skill
```

### The app

`ymux` opens a native window (built with [Rune](https://github.com/anomalyco/rune)) in the same process as the server: no browser and no local web server. Closing the window quits ymux. The terminals draw on the GPU in Geist Mono, with 16, 256 and true colours, wide characters and emoji, and block and box characters drawn as exact shapes. Text reflows when a pane changes width: long lines wrap when it gets narrower and join again when it gets wider, scrollback included.

`ymux --no-window` starts without the window: it runs the server and the first pane headless, as `ymux server` does. A build without the `gui` feature opens the terminal UI instead.

- **Onboarding:** the first time the window opens it asks what to call you (it stays in `window.json` in the data dir, never uploaded), then plays a short walkthrough, one captioned step at a time, that you can pause, step through with the arrow keys, replay or skip. "Watch as video" opens the same walkthrough as a 30-second video in your system's player. The ▶ button at the bottom of the sidebar (or `Ctrl+K` → "Show the welcome again" / "Watch the walkthrough") shows it again.
- **Window:** it opens centred and never bigger than the screen (on a laptop with display scaling it fits itself to the screen), then reopens where you left it: size, position and maximized. Text size is `Ctrl+=` / `Ctrl+-` / `Ctrl+0`, or `Ctrl` + wheel; a touchpad pinch steps it slowly instead of jumping to the largest size.
- **Sidebar:** one card per workspace, showing its latest notification, branch and folder, a chip per pane with a state dot, and a blue badge for panes that want you.
- **Panes:** each has a header with the agent icon, title, branch and folder, status pills, cache hit rate and cost, unread messages, a state chip (Working / Done / Needs you), and split and close buttons. A pane that wants you gets a pulsing blue ring.
- **Browser panes** (`Ctrl+Shift+B`, or `ymux rpc browser.open '{"url":"localhost:3000"}'`): the page opens in your browser, and the pane keeps an "Open again" button.
- **Toasts** in the window, and desktop notifications when the window is in the background.
- **Splits:** drag the gaps between panes to resize.
- **Command palette** (`Ctrl+K`): new terminal, Claude, Codex or Gemini panes, browser, workspace, rename, close, cache mode and keep-alive, the walkthrough, quit. Type a URL to open it in a browser pane, or a command to run it in a new pane.

| Shortcut | Action |
|---|---|
| `Ctrl+K` | command palette |
| `Ctrl+Shift+D` / `E` | split right / down |
| `Ctrl+Shift+A` | new Claude Code pane |
| `Ctrl+Shift+B` | browser pane |
| `Ctrl+Shift+T` | new workspace |
| `Ctrl+Shift+W` | close pane |
| `Ctrl+Shift+U` | jump to the pane that needs you |
| `Ctrl+Alt+arrows` | move focus |
| `Alt+1`-`9` | switch workspace |
| `Ctrl+Shift+S` | toggle sidebar |
| `Ctrl+C` / `Ctrl+V` | copy (when text is selected) / paste |

### The terminal UI (`ymux tui`)

The prefix is `Ctrl-b` (set `YMUX_PREFIX=C-a` to change it). After the prefix:

| Key | Action |
|---|---|
| `\|` `%` / `-` `"` | split right / down |
| `a` | new agent pane (asks for the command, `claude` by default) |
| `c` | new workspace (a sidebar tab) |
| `n` `p` `1`-`9` | switch workspace |
| arrows, `hjkl` / `HJKL` | move focus / resize |
| `z` | zoom pane |
| `u` | jump to the pane that needs you |
| `[` | scroll mode (mouse wheel works too) |
| `r` `R` | rename pane / workspace |
| `x` | close pane |
| `b` | toggle sidebar |
| `?` | help |
| `q` | quit |

Sidebar icons: spinner = working, `○` idle, `✓` done, `◆` needs you, `✗` exited. A yellow ring (blinking border and `▌` marker) means the pane wants your attention. `✉N` means unread messages.

## How agents know their state

| Source | What it gives |
|---|---|
| Claude Code hooks | prompt submitted → working, permission prompt → needs you, Stop → done (with the last message as the notification). When ymux starts `claude` it passes `--settings <generated file>`, so your own settings stay untouched. |
| Codex | `-c notify=[ymux, hook, codex]` on launch: turn complete → done |
| Escape sequences from any program | OSC 9, OSC 777 `notify`, OSC 99 (kitty) → notification. OSC 9;4 → progress. OSC 7 → working directory. OSC 0/2 → title. BEL → attention. |
| Output | quiet for `--quiet-ms` (1500 ms) → idle |

YMUX also answers terminal queries that some programs wait on: cursor position, device attributes and colours. PSReadLine on Windows and Ink-based CLIs need these.

## Agents talking to each other

Every pane gets `YMUX_SOCKET`, `YMUX_PANE_ID`, `YMUX_WORKSPACE_ID`, `YMUX_PARENT_PANE` (when another pane started it), `ymux` on `PATH`, and `ANTHROPIC_BASE_URL` pointing at the cache proxy.

```bash
ymux new --agent claude --name tests --prompt "run the tests and fix failures"
ymux wait tests --until done
ymux read tests -n 40
ymux msg --to tests "also cover the Windows path case"
ymux msg --to parent --file report.md
ymux inbox --wait 60
ymux send p4 "cargo build" --enter
ymux notify "ready for review"
ymux status phase testing --color yellow
ymux events                     # JSON lines: notifications, messages, state changes
ymux rpc pane.list '{}'         # any socket method; `ymux methods` lists them
```

How a message reaches the target depends on its state:
- **Claude Code that is busy:** the message is queued, and Claude's `PostToolUse` hook adds it as context at its next step. If Claude is about to stop, the `Stop` hook blocks the stop with the messages, so Claude keeps going and answers them.
- **Agent sitting idle at its prompt:** the message is typed in, labelled `[ymux message from p2 (name), not the user]`.
- **Agent waiting on a permission dialog:** never typed into. The message waits in the inbox.
- **Shells and other programs:** the inbox (`ymux inbox`).

`ymux send` refuses to type into a pane where the person typed in the last 2.5 s, unless `--force`.

### Driving another agent's session

Agents can do more than send text: `ymux ctl` changes another Claude Code session's settings and runs commands in it. It waits until that agent is at its prompt (never typing into a permission dialog), then prints the end of its screen so the caller sees the result.

```bash
ymux ctl tests model sonnet          # /model
ymux ctl tests effort xhigh          # /effort: low, medium, high, xhigh, max
ymux ctl tests mode plan             # manual, acceptEdits, plan, auto (Shift+Tab until the footer matches)
ymux ctl tests run "cargo test"      # !cargo test: runs in that session's shell, output lands in its context
ymux ctl tests compact "keep the API notes"
ymux ctl tests slash "/review"       # any slash command (Claude Code, Codex, Gemini, OpenCode)
ymux ctl tests interrupt             # Esc (Ctrl+C in a shell)
ymux new --agent claude --model haiku --effort low --prompt "rename the fixtures"
```

`ctl` will not switch an agent to `bypassPermissions` or `dontAsk`: only the person can turn off permission prompts. Claude Code saves `/model` and `/effort` as your default for new sessions.

### The agent system prompt

Agents that ymux starts get a short system prompt about the `ymux` commands (`claude --append-system-prompt`). It is read once when the server starts and has no pane-specific values, so every pane sends the same bytes and shares one cached prefix. `ymux agent-prompt` prints it. To change it, write `<data dir>/agent-prompt.md`: `%LOCALAPPDATA%\ymux` on Windows, `~/.ymux` elsewhere. `--no-agent-prompt` turns it off. Agents started some other way can use the skill instead: `ymux setup` installs it, and `ymux skill` prints it.

### Fan-out (deep research)

```bash
ymux fanout --agent claude --brief @brief.md \
  --task "survey prior art" --task "trace our code paths" --task "list the risks" --wait
```

Each worker's prompt is the brief, byte for byte, followed by its own task and where to write its report (`.ymux/fanout/<run>/worker-N.md`). Workers message the caller when they finish. YMUX starts worker 1 first and waits until the proxy has seen its first request. By then the shared prefix (system prompt, tools, project context) is in the prompt cache, so the other workers read it at 0.1x instead of each writing it at 1.25x. `--no-stagger` starts them all at once.

## Prompt caching

This comes from the Codeply Rust harness (`harness/src/request.rs` and `usage.rs` in codeply-haze) and Haze's cache-aware request layout.

Every pane's Anthropic traffic goes through `http://127.0.0.1:<port>/p/<pane>`, which forwards to `ANTHROPIC_BASE_URL` or `api.anthropic.com`. The proxy streams responses through without buffering, reads `usage` from them, and keeps a ledger per pane:

```bash
ymux cache
# proxy http://127.0.0.1:43581 -> https://api.anthropic.com · mode observe · keep-alive off
# p1      38 req  hit  96.1%  read   1.21M  write   48.2k  uncached   1.1k  out  31.0k  $0.4123 (no-cache $2.9010, saved 86%)
```

- **Cache-health check (harness):** inside the TTL, a request should read from cache everything the previous request of the same conversation cached. A big drop means something before the breakpoint changed. The pane gets a red `cache miss!` pill and `ymux cache` shows the reason. Requests are grouped into conversations by a hash of model, system, tools and first message, so Claude Code's subagents and small-model calls don't raise false alarms.
- **`--cache-mode optimize` (harness layout):** for programs that send no `cache_control`, ymux adds the harness breakpoints: the end of tools and system (`--prefix-ttl`, 1h by default), the previous request's tail as a guaranteed read point, and the newest block as the write point. Never more than 4. Bodies that already carry markers are forwarded byte for byte; Claude Code and the harness place their own. You can switch per pane: `ymux cache mode optimize --pane p3`.
- **`--keepalive` (harness):** while a pane is idle, its last request is re-sent with `max_tokens: 0` at 80% of the TTL. Coming back then costs a cache read instead of a full re-write. It is off by default because it spends tokens. It stops after `--keepalive-max-idle-mins` (60), and turns itself off for a pane if the API rejects the ping.
- **Cache-stable panes (Haze):** the agent system prompt is the same in every pane, hooks are passed through a settings file and not written into the prompt, and fan-out puts the shared brief first. These keep the cached prefix identical across panes and turns.

`--no-proxy` turns the proxy off, and `ymux new --no-proxy` does it for one pane.

## Architecture

```
ymux (TUI) ──in-process──┐
ymux <cmd> ──socket──────┤      Hub: workspaces, split trees, panes, inboxes, notifications
agents' hooks ──socket───┘        │
                                  ├─ Pane: ConPTY / Unix pty → vt100 emulator (OSC/CSI callbacks)
                                  └─ CacheBook ← proxy (hyper) → upstream Anthropic API
```

- Control socket: `\\.\pipe\ymux-<user>-<session>` on Windows. On Unix, `$XDG_RUNTIME_DIR/ymux/<session>.sock` (or `/tmp/ymux-<uid>/`) in a 0700 directory. The protocol is JSON lines: `{"id":1,"method":"pane.send","params":{...}}` → `{"id":1,"result":...}`.
- `ymux server` (or `ymux --no-window`) runs the same hub without a UI, for scripts and CI.
- Run several independent servers with `--session NAME`.

## Tests

```bash
cargo test
```

- Unit tests: layout, OSC parsing, key encoding, hook output, settings merge, cache accounting, breakpoint placement, SSE parsing.
- `tests/e2e.rs`: a real server and real panes driven through the CLI. Covers OSC notifications, messages, the Claude hook protocol, scrollback, parent links, and the proxy in front of a mock API (streamed and JSON responses, optimize mode, passthrough).
- `tests/tui.rs`: the real TUI on a pty, driven by keys and checked through a vt100 screen.
- `src/gui`: unit tests for the terminal grid, reflow, drawn glyphs, key and mouse encoding, the palette's commands and the usage report. The window itself was driven with Rune's headless scripts (typing, splits, divider drags, the palette, rename, mouse reports, notifications) and compared in screenshots, light and dark, with the browser UI it replaced.
- `tests/windows_smoke.rs`: a named pipe plus a ConPTY `cmd.exe` pane. It runs in CI on `windows-latest`.

## Not done yet

- Panes live as long as the app (or TUI). There is no detach/attach like tmux yet.
- Browser panes open in your browser rather than inside the window. Agents can't drive the browser yet; cmux can.
- Gemini, OpenCode and others report state through escape sequences and output only. They have no native hook integration yet.
- Desktop notifications on Windows (toasts, under the MSIX package's identity or `YMUX.Desktop` for a plain ymux.exe) are built but untested on a real Windows machine.
- Not tested on a real Windows machine yet. It cross-compiles cleanly, and the Windows smoke test runs in CI.

## Telemetry

Release builds send one small anonymous ping to `https://ymux.site/api/ping` when the app starts, and then every 30 minutes while it runs, so the project can count installs and active users and see how much the cache helps. Each ping holds exactly:

- a random install id, made on first run and kept in the data dir (`install-id`)
- the YMUX version, the OS (`windows`, `macos`, `linux`) and the CPU architecture
- this install's token usage, from the usage history: for all time and for today, the number of requests, token counts (uncached, cache read, cache write, output), the API-equivalent cost and what it would have cost without the cache; and tokens per agent (`claude`, `codex`, ...) and per model name

Nothing else: no file paths, commands, prompts, responses, terminal content, usernames or API keys. The site keeps these numbers against the random install id, and no IP addresses.

Turn it off with `--no-telemetry`, or set `YMUX_NO_TELEMETRY=1` or `DO_NOT_TRACK=1`. Debug builds and CI never send it. The code is in [`src/telemetry.rs`](src/telemetry.rs).

## License

[MIT](LICENSE). Bundled third-party files keep their own licenses: ConPTY and OpenConsole in `vendor/conpty` (MIT, Microsoft), alacritty_terminal for the window's terminals (Apache-2.0, a Cargo dependency), the Lucide icons in `assets/icons` (ISC), and the Geist Mono font in `assets/fonts` (SIL Open Font License).
