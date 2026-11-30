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
