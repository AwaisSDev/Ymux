# YMUX website

The landing page for [YMUX](https://github.com/AwaisSDev/Ymux). One static page, no build step.

- `index.html`: the page (light and dark follow the visitor's system setting)
- `app-light.webp`, `app-dark.webp`: the app, shot from the real YMUX in each theme
- `os-windows.png`, `os-linux.png`: download card logos

Download buttons point at `https://github.com/AwaisSDev/Ymux/releases/latest/download/<file>`,
so they always serve the newest release without editing this page.

## Deploy

Any static host works. On Vercel: import the repo, pick the `website` branch,
framework preset "Other", no build command, output directory `.`.
On GitHub Pages: Settings → Pages → deploy from branch `website`, folder `/`.

## Stats and /admin

- `api/ping.js`: the YMUX app posts an anonymous ping here on start and every 30 minutes (random install id, version, OS).
- `api/dl.js`: the download buttons go through here, so each click is counted before the redirect to GitHub.
- `api/stats.js`: the numbers behind `/admin`, only with the admin password (env var `pass`).
- `admin.html`: the dashboard at `/admin`.
- `install.sh`: the macOS/Linux one-line installer (`curl -fsSL https://ymux.site/install.sh | sh`).
- `privacy.html`: the privacy policy at `/privacy` (also the Microsoft Store listing's privacy URL).

Setup in Vercel:
1. Storage → Create → **Upstash for Redis** (free) → connect it to this project. It adds `KV_REST_API_URL` and `KV_REST_API_TOKEN`.
2. Settings → Environment Variables → add **`pass`** (the admin password; `PASS` also works).
3. Optional: `GITHUB_TOKEN` (any read-only token) for higher GitHub API limits.
4. Redeploy.

Website visitors and page views come from Vercel Web Analytics (Analytics tab in Vercel).
