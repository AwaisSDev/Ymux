# YMUX: many agents, one window

> YMUX is a free, open-source (MIT) terminal multiplexer for AI coding agents. It runs Claude Code, Codex, Gemini CLI, OpenCode, Aider and any other command-line program side by side in one native window on Windows, macOS and Linux, and tells you which agent needs you.

- Website: https://www.ymux.site/
- Documentation: https://www.ymux.site/docs
- Source code: https://github.com/AwaisSDev/Ymux
- Latest release: https://github.com/AwaisSDev/Ymux/releases/latest (version 1.0.1)
- Made by Eris Labs. Price: free. No account and no subscription.

## Works with the agents you already use

Claude Code, Codex, Gemini CLI, OpenCode, Aider, and any command.

Run every coding agent side by side, see at a glance which one needs you, and answer it without hunting for the right tab.

## How it works

1. **Add an agent.** Claude Code, Codex, Gemini CLI, OpenCode or Aider, or any command. Each opens in its own pane (`Ctrl+Shift+A`).
2. **Sign in, or go free.** Claude Code asks you to sign in once. No subscription? OpenCode can run free models.
3. **Answer when asked.** A pane that needs a decision turns red and sends a notification. One shortcut takes you there (`Ctrl+Shift+U`).

## Features

- **Knows who needs you.** Agent hooks report every turn. A pane waiting on a decision gets a red line, a count in the sidebar and a desktop notification.
- **Agents message each other.** A busy agent gets messages at its next step through its hooks. An idle one gets them typed in, labelled as coming from a peer.
- **Agents steer agents.** Switch another session's model, effort or permission mode, or run a command in it. Turning off permission prompts stays with you.
- **Fan out research.** Split one question across several agents with `ymux fanout`. Every worker starts from the same brief and reads one cached prefix.
- **Prompt cache, measured.** A local proxy reads each response's usage: cache reads, writes and API-equivalent cost per pane, with a warning when a cache breaks.
- **A native window.** No browser tab and no Electron. One small file that opens its own window, with its fonts built in.

## Download

One file, no installer. YMUX opens in its own native window.

- Windows 10/11: https://github.com/AwaisSDev/Ymux/releases/latest/download/ymux.exe
- macOS: https://github.com/AwaisSDev/Ymux/releases/latest/download/ymux-macos
- Linux (x86_64, glibc 2.31+): https://github.com/AwaisSDev/Ymux/releases/latest/download/ymux-linux

macOS and Linux, one line:

```bash
curl -fsSL https://ymux.site/install.sh | sh
```

Homebrew:

```bash
brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
brew install ymux
```

## FAQ

### What is YMUX?

YMUX is a terminal multiplexer built for AI coding agents. It runs Claude Code, Codex, Gemini CLI, OpenCode, Aider or any command side by side in one native window on Windows, macOS and Linux, shows which agent is working, done or waiting on you, and lets agents message each other.

### Is YMUX free?

Yes. It's open source under the MIT license, with no account and no subscription. Your agents still use their own plans and keys.

### How do I install YMUX?

On macOS or Linux, run `curl -fsSL https://ymux.site/install.sh | sh`, or `brew install ymux` after `brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux`. On Windows 10 or 11, download `ymux.exe` and double-click it. There is nothing else to install.

### Which agents does it work with?

Claude Code, Codex, Gemini CLI, OpenCode and Aider are in the agent list. Any other command runs in a pane too, so a new CLI works on day one.

### How does it know an agent needs me?

Agent hooks report every turn. When one waits on a decision, its pane gets a red line, the sidebar shows a count and you get a desktop notification. `Ctrl+Shift+U` takes you to it.

### Can agents talk to each other?

Yes. Every pane has the `ymux` command, so an agent can start other agents, wait for them, read their screens and send them messages. A busy Claude Code gets a message at its next step; an idle agent gets it typed in, labelled as coming from a peer. `ymux ctl` can also change another session's model, effort or permission mode.

### How is YMUX different from tmux?

tmux is a general-purpose terminal multiplexer for Unix. YMUX is made for AI coding agents: it runs natively on Windows as well as macOS and Linux, opens its own window, knows each agent's state from its hooks, lets agents message each other and measures prompt caching. It also has a tmux-style terminal UI (`ymux tui`, prefix `Ctrl-b`). Unlike tmux, it can't detach and reattach sessions yet.

### Does YMUX help with prompt caching and API costs?

It measures them. A local proxy records each pane's cache reads, cache writes and API-equivalent cost, and warns when a cache breaks. For programs that set no cache breakpoints, `--cache-mode optimize` adds them, and `ymux fanout` workers share one cached prefix instead of each writing it again.

### Do I need a browser or an installer?

No. YMUX is one file that opens its own native window on Windows, macOS and Linux. To run it without a window, start it with `--no-window`.

### Does it send my data anywhere?

One small anonymous ping when it starts and every 30 minutes: a random install ID, the version, your OS and token counts from the cache proxy. Never file names, prompts or terminal content. Turn it off with `--no-telemetry`. The details are on the privacy page: https://www.ymux.site/privacy
