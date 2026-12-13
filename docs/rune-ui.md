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
| Onboarding walkthrough | Captioned slides taken from the video (`assets/onboarding/slides`): `ImageCache::load` + `El::pixels_fit`, the slide showing and its neighbours decoded; "Watch as video" is `Tx::open_path` on the MP4 |
| Window size and place | `App::centered`, `App::on_window` (fit to `WindowHandle::display().work_area()`), `App::on_placement` saved to `window.json`, `App::window_placement` on the next launch (`src/gui/window.rs`) |
| macOS title bar | `App::chrome(Chrome { full_size_content: false, .. })`: a standard title bar, so the traffic lights don't cover the sidebar |
| Panics | `App::recover_panics(true)`: a panic in the window's code shows a Reload screen instead of ending the process (and every pane) |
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
- **The window does not play video.** Rune's `Player` (Media Foundation, AVFoundation) ran in the
  window's process, and the walkthrough video could stall or break the whole window with it. The
  walkthrough is captioned slides instead, the same on every platform, and "Watch as video" opens the
  MP4 in the system's player (`Tx::open_path`; `Tx::open_url` refuses `file:` URLs).
- **The system's player reads a file, not bytes.** The video is embedded in the binary and written
  to `<data dir>/onboarding/walkthrough.mp4` the first time "Watch as video" is pressed.

## Milestones

1. Window + one terminal pane: grid, colours, attributes, cursor, wide chars, block elements, keys,
   paste, resize.
2. Splits with draggable dividers, sidebar, top bar, pane headers, states, attention ring, toasts.
3. Command palette, usage modal, light and dark themes, every shortcut. Then delete the web UI (done).
4. Onboarding on first run: your name, then the walkthrough with play/pause, back and next, watch
   again, Skip and Continue. The palette's "Watch the walkthrough" opens it again (done).
5. Fixes after 0.3.0, released as 1.0.0: the window fits the screen and reopens where it was left; the
   walkthrough no longer runs a video player in the window; a touchpad pinch no longer blows up the
   text; terminals that only stream output redraw about 30 times a second (at once while you type,
   scroll or click), and the hub's snapshot is read at most every 60 ms, which cut the window's CPU
   time with one streaming pane by about three quarters; a second `ymux` brings the open window
   forward; a panic in the window's code shows a Reload screen instead of ending every pane (done).
6. 1.0.1: the Linux binary is linked against glibc 2.31 (cargo-zigbuild), so it runs on Ubuntu
   20.04 / Debian 11 and newer; the window has the YMUX icon (`rune::set_app_icon`, and an icon
   resource in ymux.exe); the pane in front of you is never left marked "Needs you"; panes answer
   colour queries with the theme showing, and the light theme was redone; the welcome can be
   shown again from the sidebar; usage reaches the site within minutes; without a display, Linux
   falls back to the terminal UI (done).

   Rune's newer `dev` (3b47d28) was tried and left out: it builds with one rename
   (`on_press_tx` → `on_press`), but a streaming terminal cost about four times as long per frame
   (text re-shaped every frame), measured with the headless frame statistics.
