# YMUX website

The landing page for [YMUX](https://github.com/AwaisSDev/Ymux). One static page, no build step.

- `index.html`: the page. The skies and hills are pixel art drawn by a small script in it.
- `app.webp`, `app.jpg`: the app with four agents, rendered from the walkthrough that recreates the real window
- `og.jpg`: the link preview image
- `docs.html`, `privacy.html`, `404.html`: the other pages (see below)

Download buttons point at `https://github.com/AwaisSDev/Ymux/releases/latest/download/<file>`,
so they always serve the newest release without editing this page.

## SEO, AI search and AI agents

The canonical address is **https://www.ymux.site** (`ymux.site` and `ymux.vercel.app` redirect to it).
Every page has a canonical link, Open Graph and Twitter tags, and JSON-LD.

- `robots.txt`: everything public is open to search engines, AI search (OAI-SearchBot, ChatGPT-User, Claude-SearchBot, Claude-User, PerplexityBot, ...) and AI training crawlers (GPTBot, ClaudeBot, Google-Extended, ...). Only `/admin` and `/api/` are closed, so crawlers never count fake downloads. A crawler that matches a named group ignores `*`, so each group repeats the rules.
- `sitemap.xml`: the three pages, with the app screenshots as images.
- `404.html`: the "not found" page. Vercel serves it with a 404 status for any unknown path.
- `docs.md` → `docs.html`: the documentation at `/docs`. Edit `docs.md`, never `docs.html`.
- `llms.txt`: a short Markdown guide to YMUX for AI agents ([llmstxt.org](https://llmstxt.org)). `llms-full.txt` is the whole site in one file.
- `index.md`, `docs.md`, `privacy.md`: Markdown versions of each page, linked with `rel="alternate" type="text/markdown"` in the HTML and in `Link` headers (`vercel.json`), with a canonical header back to the HTML page.
- JSON-LD in `index.html`: Organization, WebSite, WebPage, SoftwareApplication, SoftwareSourceCode and FAQPage. `/docs` has TechArticle and BreadcrumbList, `/privacy` WebPage and BreadcrumbList.
- `site.webmanifest`, `.well-known/security.txt` (renew `Expires` before the end of 2027).
- `<32 hex>.txt`: the IndexNow key. `sh tools/indexnow.sh` tells Bing (and through it ChatGPT search and Copilot), Yandex, Seznam and Naver that pages changed.

After editing `docs.md`, `index.md`, `privacy.md` or the FAQ in `index.html`, run:

```bash
pip install markdown
python3 tools/build_docs.py
```

It rebuilds `docs.html` and `llms-full.txt`, regenerates the FAQPage JSON-LD from the visible FAQ (Google requires them to match), and updates the dates in the JSON-LD and `sitemap.xml`. Keep `index.md` in step with the page's text by hand.

On a new release, update the version (`1.0.1`) in `index.html` (`softwareVersion`), `docs.md`, `index.md` and `llms.txt`, then run the script.

One-time setup, outside this repo:

1. [Google Search Console](https://search.google.com/search-console): add `https://www.ymux.site`, verify it (DNS record), and submit `https://www.ymux.site/sitemap.xml`.
2. [Bing Webmaster Tools](https://www.bing.com/webmasters): import the site from Search Console and submit the sitemap. Bing's index feeds ChatGPT search, Copilot and DuckDuckGo.
3. In Vercel, under Firewall, keep "AI bots" set to allow, or the crawlers this site invites get blocked before they reach `robots.txt`.
4. Check the structured data with the [Rich Results Test](https://search.google.com/test/rich-results) and [Schema Markup Validator](https://validator.schema.org).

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
