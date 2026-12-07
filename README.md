# YMUX website

The landing page for [YMUX](https://github.com/AwaisSDev/Ymux). One static page, no build step.

- `index.html`: the page. The skies and hills are pixel art drawn by a small script in it.
- `app.webp`, `app.jpg`: the app with four agents, rendered from the walkthrough that recreates the real window
- `og.jpg`: the link preview image

Download buttons point at `https://github.com/AwaisSDev/Ymux/releases/latest/download/<file>`,
so they always serve the newest release without editing this page.

## Deploy

Any static host works. On Vercel: import the repo, pick the `website` branch,
framework preset "Other", no build command, output directory `.`.
On GitHub Pages: Settings → Pages → deploy from branch `website`, folder `/`.

## Stats and /admin

- `api/ping.js`: the YMUX app posts an anonymous ping here on start and every 30 minutes (random install id, version, OS, and from the next release the install's token usage).
- `api/_lib/usage.js`: checks a ping's usage and turns it into Redis commands: the install's totals (`u:<id>`, `ud:<id>:<day>`), its rank (`users`), and the growth since its last ping added to the global counters (`usage`, `usage:<day>`, `usage:agents`, `usage:models`). Tests: `node --test test/*.test.js`.
- `api/dl.js`: the download buttons go through here, so each click is counted before the redirect to GitHub.
- `api/stats.js`: the numbers behind `/admin`, only with the admin password (env var `pass`); `?user=<install id>` gives one install's usage.
- `admin.html`: the dashboard at `/admin`: people, token usage (tokens, cache hit rate, cost, savings, by agent and model, per install with a detail view), downloads.
- `install.sh`: the macOS/Linux one-line installer (`curl -fsSL https://ymux.site/install.sh | sh`).
- `privacy.html`: the privacy policy at `/privacy` (also the Microsoft Store listing's privacy URL).

Setup in Vercel:
1. Storage → Create → **Upstash for Redis** (free) → connect it to this project. It adds `KV_REST_API_URL` and `KV_REST_API_TOKEN`.
2. Settings → Environment Variables → add **`pass`** (the admin password; `PASS` also works).
3. Optional: `GITHUB_TOKEN` (any read-only token) for higher GitHub API limits.
4. Redeploy.

Website visitors and page views come from Vercel Web Analytics (Analytics tab in Vercel).

## Icons

The icons inside `index.html` are from Lunicons (https://lunicons.app) and are not covered by this project's license. You may use them as part of this project and its forks. To use them anywhere else, get a license at https://lunicons.app/license.

The agent logos (Claude, OpenAI, Gemini, OpenCode) are drawn from Lobe Icons (https://github.com/lobehub/lobe-icons, MIT). The marks are trademarks of their owners and appear only to say which agents YMUX runs.
