# Privacy · YMUX

YMUX is made by Eris Labs. Last updated December 6, 2026. HTML version: https://www.ymux.site/privacy

## The app

Release builds of YMUX (version 0.1.1 and later) send one small anonymous ping to `ymux.site` when the app starts, and every 30 minutes while it runs. It lets us count how many people use YMUX and see how much prompt caching saves. Each ping contains only:

- a random install ID, created on first run and stored on your computer
- the YMUX version
- your operating system (Windows, macOS or Linux) and CPU architecture
- from the next release on: how many tokens went through YMUX's cache proxy, for all time and for today. That means the number of requests, token counts (uncached, read from cache, written to cache, output), what they would cost at the API's list prices with and without the cache, and token counts per agent (such as Claude Code or Codex) and per model name

It never contains file names, paths, commands, prompts, responses, terminal content, usernames, API keys or anything from your projects. We keep the usage numbers under the random install ID, which isn't linked to you, and we don't store IP addresses.

To turn it off, start YMUX with `--no-telemetry`, or set `YMUX_NO_TELEMETRY=1` or `DO_NOT_TRACK=1`. Everything else YMUX does stays on your computer. Your agents talk to their own providers (for example Anthropic or OpenAI) under those providers' terms.

## This website

ymux.site uses Vercel Web Analytics to count visitors and page views. It doesn't use cookies and doesn't identify you. When you click a download button we add one to a download counter before sending you to the file on GitHub.

## Source code

YMUX is open source under the MIT license. The ping is in [src/telemetry.rs](https://github.com/AwaisSDev/Ymux/blob/HEAD/src/telemetry.rs), so you can check exactly what it sends.

Questions: [open an issue on GitHub](https://github.com/AwaisSDev/Ymux/issues).
