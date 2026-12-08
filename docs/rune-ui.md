# The native UI (Rune)

`ymux` opens a native window drawn with [Rune](https://github.com/anomalyco/rune), Anomaly's GPU UI
framework, in the same process as the hub. The UI calls the hub directly: no HTTP server, no
WebSocket, no browser. It replaced the browser UI (Edge/Chrome in app mode), which has been removed;
`ymux --no-window` runs the hub headless, as `ymux server` does.

## Rune APIs used

| Need | Rune API |
|---|---|
| Window, event loop | `App::new(AppSpec)`, `App::init`, `App::run`; `AppSpec::fonts`/`families` (Geist Mono + Inter) |
| Hub → UI wake-ups | `AppSpec::setup` hands over a `Waker` (`Arc<dyn Fn() + Send + Sync>`); PTY output and hub events call it; `AppSpec::poll` takes snapshots |
| Terminal backgrounds, block elements, box drawing, braille, cursor, selection, underlines | `canvas(Shape)` with `Shape::rect` (exact cell geometry, no gaps) |
| Terminal glyphs | `text()` runs with `.absolute(col * cell_w, 0)`, one element per run of same-styled ASCII cells and one per wide/non-ASCII cell, so a fallback font can never shift the columns after it |
| Terminal state | The window's own emulator per pane (`src/gui/emu.rs`, alacritty_terminal), fed the pane's output from `Pane::attach`; it reflows on resize. The pane's vt100 screen still serves the CLI and TUI |
| Cell metrics | `rune::text::advance` / `measure` on Geist Mono |
| Keys | `App::on_key_capture` (`KeyEvent { key: Key, mods: Mods }`) → `crossterm::KeyEvent` → `keys::encode` |
| Paste | `El::on_paste` (Ctrl+V / Shift+Insert) → `Pane::paste` (bracketed when the program asked) |
| Copy | `Tx::copy` |
| Mouse | `El::on_drag` (selection, split dividers), `El::on_wheel` (scrollback), `El::on_press` |
| Pane sizes | `Cx::layout_size(key)` → rows/cols → `Pane::resize` |
| Focus in/out | `App::on_focus` → `ESC [ I` / `ESC [ O` when the program enabled focus reports |
| Squircles | `El::continuous_corners()` for buttons, cards and dialogs; the logo and New button are a superellipse (n = 5) drawn with `canvas` |
| Icons | `Icon::svg` with the same Lucide / OpenAI icon paths the web UI used (`assets/icons`, `tools/gen_icons.py`) |
| Overlays | `El::modal`, `.absolute`, `.anchored` (palette, usage, toasts) |
| Open a URL | `Tx::open_url` (browser panes open in the system browser) |
| Onboarding video | `rune::Player::file` + `El::video` (Windows and macOS); `ImageCache::load` + `El::pixels_fit` for the still frame |
| Name field | `TextEdit` + `text_input(..).single_line().autofocus()` |
| Screenshots in CI / here | Rune's headless `--snap` (debug builds), lavapipe on Linux |

## Gaps in Rune and the workarounds

- **No superellipse corner style.** `continuous_corners()` (Apple's continuous curve) is the closest
  built-in. Exact n = 5 squircles are drawn as `Shape` polygons where it matters most (logo, New
  button).
- **No webview.** Browser panes show their URL and open in the system browser (`Tx::open_url`).
- **No terminal widget and no per-cell glyph API.** The grid is built from absolutely positioned text
  runs over one canvas. Text that a fallback font draws wider than a cell is clipped to its cells.
- **Fonts must be TTF/OTF** (no WOFF2), so the app embeds Geist Mono as TTF.
- **No video on Linux.** `Player` uses Media Foundation (Windows) and AVFoundation (macOS) and
  reports `Failed` elsewhere. On Linux the onboarding shows a still frame and a "Play video" button
  that hands the file to the system player (`xdg-open`); `Tx::open_url` refuses `file:` URLs.
- **`Player` reads a file, not bytes.** The walkthrough is embedded in the binary and written to
  `<data dir>/onboarding/walkthrough.mp4` the first time it plays.

## Milestones

1. Window + one terminal pane: grid, colours, attributes, cursor, wide chars, block elements, keys,
   paste, resize.
2. Splits with draggable dividers, sidebar, top bar, pane headers, states, attention ring, toasts.
3. Command palette, usage modal, light and dark themes, every shortcut. Then delete the web UI (done).
4. Onboarding on first run: your name, then a 30-second walkthrough video with play/pause, watch
   again, Skip and Continue. The palette's "Watch the walkthrough" opens it again (done).
