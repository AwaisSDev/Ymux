// ymux app UI: a sidebar, a top bar and terminals. Talks to the hub over one
// WebSocket (see src/web.rs).
"use strict";

const TOKEN = new URLSearchParams(location.search).get("token") || "";
const $ = (s, el = document) => el.querySelector(s);
const NS = "http://www.w3.org/2000/svg";

function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") el.className = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) el.setAttribute(k, v);
  }
  for (const kid of kids.flat()) if (kid !== null && kid !== undefined && kid !== false) el.append(kid.nodeType ? kid : document.createTextNode(String(kid)));
  return el;
}
const store = {
  get(k, d) { try { const v = localStorage.getItem(k); return v === null ? d : v; } catch { return d; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch {} },
};

// ---------------------------------------------------------------- icons
// The user's OpenAI icon pack first, Lucide for what it doesn't have.
const OAI = {
  sidebar: "sidebar", search: "search", plus: "plus", terminal: "svgexport-11", bell: "notifications",
  close: "console", more: "more", settings: "settings", folder: "files", external: "launch",
  "chevron-right": "arrowR", pencil: "newChat", cache: "data", trash: "delete",
};
function icon(name) {
  const s = document.createElementNS(NS, "svg");
  const o = typeof OAI_ICONS !== "undefined" && OAI[name] && OAI_ICONS[OAI[name]];
  if (o) {
    s.setAttribute("viewBox", o.viewBox);
    s.setAttribute("class", "i oai");
    s.innerHTML = o.body;
  } else {
    s.setAttribute("viewBox", "0 0 24 24");
    s.setAttribute("class", "i");
    s.innerHTML = (typeof LUCIDE !== "undefined" && LUCIDE[name]) || "";
  }
  return s;
}
function hydrateIcons(root = document) {
  for (const el of root.querySelectorAll("[data-icon]")) {
    if (el.dataset.done) continue;
    el.dataset.done = "1";
    el.prepend(icon(el.dataset.icon));
  }
}
const AGENT_NAME = { claude: "Claude Code", codex: "Codex", gemini: "Gemini CLI", opencode: "OpenCode", aider: "Aider", codeply: "Codeply" };
const AGENTS = [
  { cmd: ["claude"], label: "Claude Code" },
  { cmd: ["codex"], label: "Codex" },
  { cmd: ["gemini"], label: "Gemini CLI" },
  { cmd: ["opencode"], label: "OpenCode" },
  { cmd: ["aider"], label: "Aider" },
];
// What a pane is called: its own name, else the agent, else the program.
function paneName(p) {
  if (p.name) return p.name;
  if (AGENT_NAME[p.agent]) return AGENT_NAME[p.agent];
  return p.display;
}
const STATE_TEXT = { working: "Running", done: "Done", "needs-input": "Needs you", exited: "Exited", idle: "" };

// ---------------------------------------------------------------- theme and type
const THEMES = {
  dark: {
    background: "#121212", foreground: "#e4e4e4", cursor: "#e4e4e4", cursorAccent: "#121212", selectionBackground: "rgba(255,255,255,0.16)",
    black: "#262626", red: "#e06c62", green: "#7fb98a", yellow: "#d6b26a", blue: "#7aa2e8", magenta: "#b996d8", cyan: "#76b9c2", white: "#d4d4d4",
    brightBlack: "#6b6b6b", brightRed: "#ee8a80", brightGreen: "#97c9a1", brightYellow: "#e3c386", brightBlue: "#97b7ef", brightMagenta: "#cbaee3", brightCyan: "#93cad1", brightWhite: "#f5f5f5",
  },
  light: {
    background: "#ffffff", foreground: "#37352f", cursor: "#37352f", cursorAccent: "#ffffff", selectionBackground: "rgba(35,131,226,0.16)",
    black: "#37352f", red: "#c4473a", green: "#3b7d4f", yellow: "#a1701b", blue: "#2a64c5", magenta: "#8a4fb0", cyan: "#277a86", white: "#a5a29a",
    brightBlack: "#787774", brightRed: "#d65c4f", brightGreen: "#4a9161", brightYellow: "#b88229", brightBlue: "#3a78d8", brightMagenta: "#9c62c2", brightCyan: "#318e9b", brightWhite: "#37352f",
  },
};
const theme = () => (document.documentElement.dataset.theme === "light" ? "light" : "dark");
function setTheme(t) {
  document.documentElement.dataset.theme = t;
  store.set("ymux-theme", t);
  for (const x of terms.values()) x.term.options.theme = THEMES[t];
  $("#btn-theme").replaceChildren(icon(t === "light" ? "moon" : "sun"));
}
const FONT_MIN = 9, FONT_MAX = 24, FONT_DEFAULT = 13;
let fontSize = Math.min(FONT_MAX, Math.max(FONT_MIN, parseFloat(store.get("ymux-font-size", FONT_DEFAULT)) || FONT_DEFAULT));
const TERM_OPTS = () => ({
  fontFamily: '"Geist Mono", "Cascadia Mono", "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", monospace',
  fontSize, lineHeight: 1.0, letterSpacing: 0, fontWeight: "400", fontWeightBold: "600",
});
function setFontSize(n) {
  fontSize = Math.min(FONT_MAX, Math.max(FONT_MIN, n));
  store.set("ymux-font-size", String(fontSize));
  for (const t of terms.values()) {
    t.term.options.fontSize = fontSize;
    scheduleFit(t);
  }
  clearTimeout(helloTimer);
  helloTimer = setTimeout(sendHello, 250);
  toast("Terminal text", `${fontSize}px  ·  Ctrl 0 resets`);
}

// ---------------------------------------------------------------- state
let ws = null;
let state = null;
let callId = 1;
const calls = new Map();
const terms = new Map(); // pane id -> {wrap, term, fit, ro, size, id, webgl}
const browsers = new Map();
const openWs = new Map();
let layoutKey = "";
let lastServerFocus = null;
let zoomed = false;
let helloTimer = null;

function send(o) {
  if (ws && ws.readyState === 1) ws.send(JSON.stringify(o));
}
function call(method, params = {}) {
  return new Promise((resolve, reject) => {
    const id = callId++;
    calls.set(id, { resolve, reject });
    send({ t: "call", id, method, params });
  });
}
function b64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
function connect() {
  ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws?token=${encodeURIComponent(TOKEN)}`);
  ws.onopen = () => {
    $("#conn").classList.add("hidden");
    for (const id of terms.keys()) send({ t: "sub", p: id });
    sendHello();
  };
  ws.onclose = () => {
    $("#conn").classList.remove("hidden");
    setTimeout(connect, 1000);
  };
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.t === "state") onState(m.s);
    else if (m.t === "out") onOutput(m);
    else if (m.t === "res") {
      const c = calls.get(m.id);
      if (c) {
        calls.delete(m.id);
        m.error ? c.reject(new Error(m.error)) : c.resolve(m.result);
      }
    } else if (m.t === "event") onEvent(m.e);
  };
}

// ---------------------------------------------------------------- helpers
const activeWs = () => state && state.workspaces.find((w) => w.id === state.active);
function paneById(id) {
  for (const w of state ? state.workspaces : []) {
    const p = w.panes.find((x) => x.id === id);
    if (p) return p;
  }
  return null;
}
function browserById(id) {
  for (const w of state ? state.workspaces : []) {
    const b = (w.browsers || []).find((x) => x.id === id);
    if (b) return b;
  }
  return null;
}
const tilde = (p) => (p ? String(p).replace(/^\/home\/[^/]+|^\/Users\/[^/]+|^[A-Za-z]:\\Users\\[^\\]+/, "~") : "");
const hostOf = (u) => { try { return new URL(u).host || u; } catch { return u; } };
const fmtTok = (n) => (n >= 1e6 ? (n / 1e6).toFixed(2) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(n || 0));
const fmtUsd = (n) => "$" + (n || 0).toFixed(2);

// ---------------------------------------------------------------- terminals
function windowsPty() {
  const p = state && state.platform;
  if (!p || p.os !== "windows") return undefined;
  return { backend: "conpty", buildNumber: p.windows_build || 19045 };
}
// The terminal size of a pane filling the whole stage, measured with a
// hidden probe laid out exactly like a real pane.
function measureStage() {
  const probe = h("div", { class: "pane", style: "position:absolute;inset:0;visibility:hidden;pointer-events:none" }, h("div", { class: "pane-head" }), h("div", { class: "term" }));
  $("#stage").append(probe);
  try {
    const t = new Terminal(TERM_OPTS());
    const fit = new FitAddon.FitAddon();
    t.loadAddon(fit);
    t.open(probe.querySelector(".term"));
    const d = fit.proposeDimensions();
    t.dispose();
    return d && d.rows > 0 && d.cols > 0 ? d : null;
  } catch {
    return null;
  } finally {
    probe.parentNode && probe.parentNode.removeChild(probe);
  }
}
// The server starts the first pane (and sizes new ones) from this, so
// programs start at their final size instead of being resized right away.
function sendHello() {
  const d = measureStage();
  send(d ? { t: "hello", rows: d.rows, cols: d.cols } : { t: "hello", rows: 30, cols: 100 });
}
// WebGL draws box-drawing and block characters as exact cell-sized shapes,
// so TUIs (Claude Code's mascot, borders, progress bars) have no gaps. One
// context per visible pane; parked panes fall back to the DOM renderer.
function attachWebgl(t) {
  if (t.webgl || typeof WebglAddon === "undefined") return;
  try {
    const a = new WebglAddon.WebglAddon();
    a.onContextLoss(() => { try { a.dispose(); } catch {} t.webgl = null; });
    t.term.loadAddon(a);
    t.webgl = a;
    // The addon sizes its canvas in CSS pixels until the next resize, so on
    // a high-DPI screen everything is drawn 2x and overflows ("zoomed in").
    // Ask the renderer to size itself for the device pixel ratio now.
    // It has not measured yet when loadAddon returns: do it a frame later,
    // and once more after layout settles.
    const fix = () => {
      if (t.webgl !== a) return;
      const { cols, rows } = t.term;
      try {
        t.term._core._renderService.handleResize(cols, rows);
      } catch {
        if (cols > 2) { t.term.resize(cols - 1, rows); t.term.resize(cols, rows); }
      }
    };
    requestAnimationFrame(() => requestAnimationFrame(fix));
    setTimeout(fix, 150);
  } catch {
    t.webgl = null;
  }
}
// Watchdog for the same problem: the renderer can fall back to a CSS-pixel
// canvas after later internal resizes (new panes, font load, moving the
// window to a screen with another scale). Correct any canvas whose pixel
// size doesn't match the display.
setInterval(() => {
  const dpr = window.devicePixelRatio || 1;
  if (dpr === 1) return;
  for (const t of terms.values()) {
    if (!t.webgl || t.wrap.closest("#parking")) continue;
    const c = [...t.wrap.querySelectorAll("canvas")].find((x) => !x.className);
    if (!c) continue;
    const css = parseFloat(c.style.width) || c.clientWidth;
    if (css > 0 && c.width < css * dpr - 2) {
      try { t.term._core._renderService.handleResize(t.term.cols, t.term.rows); } catch {}
    }
  }
}, 400);
function detachWebgl(t) {
  if (!t.webgl) return;
  try { t.webgl.dispose(); } catch {}
  t.webgl = null;
}
function ensureTerm(id) {
  if (terms.has(id)) return terms.get(id);
  const wrap = h("div", { class: "term" });
  const term = new Terminal({
    ...TERM_OPTS(), cursorBlink: true, cursorStyle: "bar", cursorWidth: 2,
    scrollback: 10000, theme: THEMES[theme()], allowProposedApi: true, customGlyphs: true,
    windowsPty: windowsPty(),
  });
  const fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new WebLinksAddon.WebLinksAddon((e, uri) => window.open(uri, "_blank")));
  term.open(wrap);
  term.onData((d) => send({ t: "in", p: id, d }));
  term.attachCustomKeyEventHandler((e) => {
    if (e.type !== "keydown") return true;
    const k = e.key.toLowerCase();
    if (e.ctrlKey && k === "c" && (e.shiftKey || term.hasSelection())) {
      navigator.clipboard.writeText(term.getSelection()).catch(() => {});
      term.clearSelection();
      e.preventDefault();
      return false;
    }
    if (e.ctrlKey && k === "v" && !e.altKey) {
      navigator.clipboard.readText().then((x) => x && term.paste(x)).catch(() => {});
      e.preventDefault();
      return false;
    }
    return !isAppShortcut(e);
  });
  term.textarea && term.textarea.addEventListener("focus", () => {
    if (activeWs()?.focus !== id) call("pane.focus", { pane: id }).catch(() => {});
  });
  const t = { wrap, term, fit, size: "", id, webgl: null };
  t.ro = new ResizeObserver(() => scheduleFit(t));
  t.ro.observe(wrap);
  terms.set(id, t);
  $("#parking").append(wrap);
  send({ t: "sub", p: id });
  return t;
}
function scheduleFit(t) {
  clearTimeout(t.fitTimer);
  t.fitTimer = setTimeout(() => {
    if (!t.wrap.isConnected || t.wrap.closest("#parking") || t.wrap.clientWidth < 40 || t.wrap.clientHeight < 30) return;
    try { t.fit.fit(); } catch { return; }
    // Keep the WebGL canvas at device-pixel size (see attachWebgl).
    if (t.webgl) { try { t.term._core._renderService.handleResize(t.term.cols, t.term.rows); } catch {} }
    const size = `${t.term.rows}x${t.term.cols}`;
    if (size !== t.size) {
      t.size = size;
      send({ t: "resize", p: t.id, rows: t.term.rows, cols: t.term.cols });
    }
  }, 90);
}
function onOutput(m) {
  const t = terms.get(m.p);
  if (!t) return;
  if (m.replay) t.term.reset();
  t.term.write(b64ToBytes(m.d));
}
function dropTerm(id) {
  const t = terms.get(id);
  if (!t) return;
  send({ t: "unsub", p: id });
  detachWebgl(t);
  t.ro.disconnect();
  t.term.dispose();
  t.wrap.parentNode && t.wrap.parentNode.removeChild(t.wrap);
  terms.delete(id);
}

// ---------------------------------------------------------------- browser panes
function ensureBrowser(id, url) {
  let b = browsers.get(id);
  if (b) {
    if (b.url !== url) { b.url = url; b.frame.src = url; b.input.value = url; }
    return b;
  }
  const frame = h("iframe", { class: "browser-frame", src: url, sandbox: "allow-scripts allow-same-origin allow-forms allow-popups allow-modals allow-downloads" });
  const input = h("input", { value: url, spellcheck: "false" });
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") call("browser.navigate", { pane: id, url: input.value.trim() }).catch(toastError); });
  const btn = (ic, title, fn) => h("button", { class: "ib", title, onclick: fn }, icon(ic));
  const bar = h("div", { class: "browser-bar" },
    btn("arrow-left", "Back", () => { try { frame.contentWindow.history.back(); } catch {} }),
    btn("arrow-right", "Forward", () => { try { frame.contentWindow.history.forward(); } catch {} }),
    btn("rotate-cw", "Reload", () => { frame.src = frame.src; }),
    input,
    btn("external", "Open in your browser", () => window.open(b.url, "_blank")));
  const el = h("div", { style: "display:flex;flex-direction:column;flex:1;min-height:0" }, bar, frame);
  b = { el, frame, input, url };
  browsers.set(id, b);
  return b;
}

// ---------------------------------------------------------------- layout
function renderLayout() {
  const w = activeWs();
  const stage = $("#stage");
  const zoomTarget = zoomed && w && w.focus;
  const key = w ? JSON.stringify([w.id, zoomTarget || w.layout]) : "";
  if (key !== layoutKey) {
    layoutKey = key;
    for (const t of terms.values()) { detachWebgl(t); $("#parking").append(t.wrap); }
    stage.replaceChildren();
    if (!w || !w.layout) stage.append(emptyState());
    else if (zoomTarget) stage.append(buildPane(zoomTarget));
    else stage.append(buildNode(w.layout, w.id));
    for (const el of stage.querySelectorAll(".pane[data-id]")) {
      const t = terms.get(el.dataset.id);
      if (t) { attachWebgl(t); scheduleFit(t); }
    }
  }
  updatePanes();
}
function buildNode(node, wsId) {
  if (node.pane !== undefined) return buildPane(node.pane);
  const el = h("div", { class: `split ${node.split}` });
  const a = h("div", { class: "slot", style: `flex:${node.ratio} 1 0px` }, buildNode(node.a, wsId));
  const b = h("div", { class: "slot", style: `flex:${1 - node.ratio} 1 0px` }, buildNode(node.b, wsId));
  const g = h("div", { class: "gutter" });
  g.addEventListener("pointerdown", (e) => startDrag(e, el, a, b, g, node, wsId));
  el.append(a, g, b);
  return el;
}
function startDrag(e, el, a, b, g, node, wsId) {
  e.preventDefault();
  g.setPointerCapture(e.pointerId);
  g.classList.add("drag");
  const r = el.getBoundingClientRect();
  let ratio = node.ratio;
  const move = (ev) => {
    const pos = node.split === "right" ? (ev.clientX - r.left) / r.width : (ev.clientY - r.top) / r.height;
    ratio = Math.min(0.92, Math.max(0.08, pos));
    a.style.flex = `${ratio} 1 0px`;
    b.style.flex = `${1 - ratio} 1 0px`;
  };
  const up = () => {
    g.classList.remove("drag");
    g.removeEventListener("pointermove", move);
    g.removeEventListener("pointerup", up);
    node.ratio = ratio;
    call("layout.ratio", { workspace: wsId, path: node.path, ratio }).catch(() => {});
  };
  g.addEventListener("pointermove", move);
  g.addEventListener("pointerup", up);
}
function buildPane(id) {
  const isBrowser = id.startsWith("b");
  const pane = h("div", { class: "pane", "data-id": id }, h("div", { class: "pane-head" }));
  pane.addEventListener("mousedown", () => {
    if (activeWs()?.focus !== id) call("pane.focus", { pane: id }).catch(() => {});
    if (!isBrowser) setTimeout(() => terms.get(id)?.term.focus(), 0);
  });
  if (isBrowser) {
    const b = browserById(id);
    pane.append(ensureBrowser(id, b ? b.url : "about:blank").el);
  } else {
    pane.append(ensureTerm(id).wrap);
  }
  return pane;
}
function paneActions(id) {
  const b = (ic, title, fn) => h("button", { class: "ib", title, onclick: (e) => { e.stopPropagation(); fn(); } }, icon(ic));
  return h("div", { class: "acts" },
    b("columns-2", "Split right", () => newPane({ target: id, split: "right" })),
    b("rows-2", "Split down", () => newPane({ target: id, split: "down" })),
    b("close", "Close", () => call("pane.close", { pane: id }).catch(toastError)));
}
function updatePanes() {
  const w = activeWs();
  for (const el of document.querySelectorAll("#stage .pane")) {
    const id = el.dataset.id;
    const focused = w && w.focus === id;
    el.classList.toggle("focused", !!focused);
    const head = el.querySelector(".pane-head");
    if (id.startsWith("b")) {
      const b = browserById(id);
      const sig = `b|${b && b.url}`;
      if (head.dataset.sig !== sig) {
        head.dataset.sig = sig;
        head.replaceChildren(h("span", { class: "ag" }, icon("globe")), h("span", { class: "ttl" }, hostOf(b ? b.url : "")), h("span", { class: "sub" }), paneActions(id));
      }
      el.classList.remove("attn");
      continue;
    }
    const p = paneById(id);
    if (!p) continue;
    el.classList.toggle("attn", !!p.attention && !focused);
    const pills = Object.entries(p.status || {}).filter(([k]) => k !== "cache");
    const st = p.attention && !focused ? "Needs you" : STATE_TEXT[p.state] || "";
    const sig = JSON.stringify([paneName(p), p.state, p.attention, focused, p.branch, p.cwd, pills, p.unread, p.exit_code]);
    if (head.dataset.sig !== sig) {
      head.dataset.sig = sig;
      head.replaceChildren(...[
        h("span", { class: "ag" }, icon("terminal")),
        h("span", { class: "ttl" }, paneName(p)),
        h("span", { class: "sub" }, [p.branch, tilde(p.cwd)].filter(Boolean).join("  ·  ")),
        ...pills.map(([k, v]) => h("span", { class: "tag", title: k }, v.value)),
        p.unread ? h("span", { class: "tag", title: "Unread messages from other agents" }, `${p.unread} message${p.unread > 1 ? "s" : ""}`) : null,
        st ? h("span", { class: `stt ${p.attention && !focused ? "needs-input" : p.state}` }, st) : null,
        paneActions(id),
      ].filter(Boolean));
    }
    const t = terms.get(id);
    const bar = t && t.wrap.querySelector(".exited-bar");
    if (p.state === "exited" && t && !bar) {
      t.wrap.append(h("div", { class: "exited-bar" }, `Exited with code ${p.exit_code ?? "?"}`, h("button", { onclick: () => call("pane.close", { pane: id }) }, "Close")));
    } else if (p.state !== "exited" && bar) bar.parentNode.removeChild(bar);
  }
  if (w && w.focus !== lastServerFocus) {
    lastServerFocus = w.focus;
    const t = w.focus && terms.get(w.focus);
    if (t && document.activeElement !== t.term.textarea && overlaysClosed()) setTimeout(() => t.term.focus(), 0);
  }
}
function emptyState() {
  return h("div", { class: "empty" }, h("div", {},
    h("h2", {}, "Nothing open"),
    h("div", {}, "Start a terminal, or an agent like Claude Code."),
    h("div", { class: "row2" },
      h("button", { class: "btn dark", onclick: () => newPane({}) }, "New terminal"),
      h("button", { class: "btn", onclick: () => openPalette("agents") }, "New agent"))));
}

// ---------------------------------------------------------------- sidebar
function renderSidebar() {
  const rows = [];
  for (const w of state.workspaces) {
    if (!openWs.has(w.id)) openWs.set(w.id, true);
    const open = openWs.get(w.id);
    const attn = w.panes.filter((p) => p.attention).length;
    const twisty = h("span", { class: "tw", onclick: (e) => { e.stopPropagation(); openWs.set(w.id, !open); renderSidebar(); } }, icon("chevron-right"));
    const add = h("button", { class: "ib sm add", title: "New terminal here", onclick: (e) => { e.stopPropagation(); newPane({ workspace: w.id, split: "right" }); } }, icon("plus"));
    const head = h("div", { class: "ws-row", onclick: () => call("workspace.select", { workspace: w.id }), ondblclick: () => renameWorkspace(w), title: tilde(w.cwd) },
      twisty, h("span", { class: "ico" }, icon("folder")), h("span", { class: "nm" }, w.name), add, attn ? h("span", { class: "count" }, attn) : null);
    const sub = h("div", { class: "ws-sub" });
    for (const p of w.panes) {
      const focused = w.id === state.active && w.focus === p.id;
      const st = p.attention ? "Needs you" : STATE_TEXT[p.state] || "";
      sub.append(h("div", { class: `p-row${focused ? " focused" : ""}`, title: `${p.id} · ${tilde(p.cwd)}`, onclick: () => call("pane.focus", { pane: p.id }) },
        icon("terminal"), h("span", { class: "nm" }, paneName(p)), st ? h("span", { class: `st ${p.attention ? "attn" : p.state}` }, st) : null));
    }
    for (const b of w.browsers || []) {
      sub.append(h("div", { class: "p-row", onclick: () => call("pane.focus", { pane: b.id }) }, icon("globe"), h("span", { class: "nm" }, hostOf(b.url))));
    }
    rows.push(h("div", { class: `ws${open ? " open" : ""}${w.id === state.active ? " current" : ""}` }, head, sub));
  }
  $("#tree").replaceChildren(...rows);
  const attnTotal = state.workspaces.reduce((n, w) => n + w.panes.filter((p) => p.attention).length, 0);
  $("#attn-count").textContent = attnTotal || "";
  $("#sb-version").textContent = `v${state.version}`;
  renderUsageCard();
}
function renderUsageCard() {
  const c = state.cache;
  const prompt = (c.cache_read || 0) + (c.cache_write || 0) + (c.uncached_input || 0);
  const hit = prompt ? Math.round((c.cache_read / prompt) * 100) : 0;
  const card = $("#usage-card");
  if (!state.proxy_url) {
    card.replaceChildren(h("div", { class: "uc-top" }, h("span", {}, "Prompt cache"), h("span", {}, "off")), h("div", { class: "uc-foot" }, "Started with --no-proxy"));
    return;
  }
  card.replaceChildren(
    h("div", { class: "uc-top" }, h("span", {}, "Prompt cache"), h("span", {}, prompt ? `${hit}%` : "")),
    h("div", { class: "uc-big" }, h("b", {}, fmtUsd(c.cost_usd)), h("span", {}, "API-equivalent")),
    h("div", { class: "uc-bar" }, h("i", { style: `width:${hit}%` })),
    h("div", { class: "uc-foot" }, prompt ? `${fmtTok(c.cache_read)} read · ${fmtTok(c.cache_write)} written · ${c.requests || 0} request${c.requests === 1 ? "" : "s"}` : "No API requests yet"));
}
function renderTopbar() {
  const w = activeWs();
  const p = w && paneById(w.focus);
  const b = w && browserById(w.focus);
  const crumbs = [];
  if (w) {
    crumbs.push(h("span", { class: "c click", title: "Double-click to rename", ondblclick: () => renameWorkspace(w) }, w.name));
    if (p || b) {
      crumbs.push(h("span", { class: "sep" }, "/"));
      crumbs.push(h("span", { class: "c strong" }, p ? paneName(p) : hostOf(b.url)));
    }
    if (p && p.branch) crumbs.push(h("span", { class: "meta" }, icon("git-branch"), p.branch));
  }
  $("#crumbs").replaceChildren(...crumbs);
  $("[data-act=zoom]").classList.toggle("on", zoomed);
  document.title = w ? `${w.name} · ymux` : "ymux";
}
function onState(s) {
  const first = !state;
  state = s;
  const live = new Set(s.workspaces.flatMap((w) => w.panes.map((p) => p.id)));
  for (const id of [...terms.keys()]) if (!live.has(id)) dropTerm(id);
  for (const id of live) ensureTerm(id);
  const liveB = new Set(s.workspaces.flatMap((w) => (w.browsers || []).map((b) => b.id)));
  for (const id of [...browsers.keys()]) if (!liveB.has(id)) browsers.delete(id);
  for (const w of s.workspaces) for (const b of w.browsers || []) if (browsers.has(b.id)) ensureBrowser(b.id, b.url);
  const w = activeWs();
  if (zoomed && (!w || !w.focus)) zoomed = false;
  renderSidebar();
  renderTopbar();
  renderLayout();
  if (!$("#usage").classList.contains("hidden")) renderUsage();
  if (first) {
    if (w && w.focus) setTimeout(() => terms.get(w.focus)?.term.focus(), 50);
    if ("Notification" in window && Notification.permission === "default") Notification.requestPermission().catch(() => {});
  }
}

// ---------------------------------------------------------------- usage
function openUsage() {
  closePalette(false);
  $("#usage").classList.remove("hidden");
  renderUsage();
}
function closeUsage() {
  $("#usage").classList.add("hidden");
  refocus();
}
function renderUsage() {
  if (!state) return;
  const c = state.cache;
  const prompt = (c.cache_read || 0) + (c.cache_write || 0) + (c.uncached_input || 0);
  const hit = prompt ? Math.round((c.cache_read / prompt) * 100) : 0;
  const saved = c.no_cache_cost_usd > 0 ? Math.round((1 - c.cost_usd / c.no_cache_cost_usd) * 100) : 0;
  $("#usage-sub").textContent = state.proxy_url ? `All panes since ymux started · ${c.requests || 0} requests` : "The cache proxy is off";
  const card = (k, v, s) => h("div", { class: "usage-card-i" }, h("div", { class: "k" }, k), h("div", { class: "v" }, v), s ? h("div", { class: "s" }, s) : null);
  $("#usage-cards").replaceChildren(
    card("Cache read", fmtTok(c.cache_read), `${hit}% of input`),
    card("Cache write", fmtTok(c.cache_write), prompt ? `${Math.round(((c.cache_write || 0) / prompt) * 100)}% of input` : ""),
    card("Uncached / output", `${fmtTok(c.uncached_input)} / ${fmtTok(c.output)}`, ""),
    card("Cost", fmtUsd(c.cost_usd), c.no_cache_cost_usd > 0 ? `${fmtUsd(c.no_cache_cost_usd)} without cache, ${saved}% saved` : "API-equivalent"));
  const rows = [];
  for (const w of state.workspaces) for (const p of w.panes) if (p.cache && p.cache.requests > 0) rows.push({ p, w });
  rows.sort((a, b) => b.p.cache.cost_usd - a.p.cache.cost_usd);
  const headRow = h("tr", {}, ...["Pane", "Requests", "Hit", "Cache read", "Cache write", "Uncached", "Output", "Cost"].map((t) => h("th", {}, t)));
  const body = rows.map(({ p, w }) => h("tr", {},
    h("td", {}, `${paneName(p)} `, h("span", { class: "muted" }, `${p.id} · ${w.name}`), p.cache.warnings ? h("span", { class: "warn", title: "Cache misses inside the TTL" }, `${p.cache.warnings} miss`) : null),
    h("td", {}, p.cache.requests), h("td", {}, `${Math.round(p.cache.hit_rate * 100)}%`),
    h("td", {}, fmtTok(p.cache.cache_read)), h("td", {}, fmtTok(p.cache.cache_write)),
    h("td", {}, fmtTok(p.cache.uncached_input)), h("td", {}, fmtTok(p.cache.output)), h("td", {}, fmtUsd(p.cache.cost_usd))));
  const sumOf = (k) => rows.reduce((n, r) => n + (r.p.cache[k] || 0), 0);
  const gone = { requests: (c.requests || 0) - sumOf("requests"), cache_read: (c.cache_read || 0) - sumOf("cache_read"), cache_write: (c.cache_write || 0) - sumOf("cache_write"), uncached_input: (c.uncached_input || 0) - sumOf("uncached_input"), output: (c.output || 0) - sumOf("output"), cost_usd: (c.cost_usd || 0) - sumOf("cost_usd") };
  if (gone.requests > 0) {
    const gp = gone.cache_read + gone.cache_write + gone.uncached_input;
    body.push(h("tr", {}, h("td", {}, h("span", { class: "muted" }, "Closed panes")), h("td", {}, gone.requests), h("td", {}, gp ? `${Math.round((gone.cache_read / gp) * 100)}%` : "-"),
      h("td", {}, fmtTok(gone.cache_read)), h("td", {}, fmtTok(gone.cache_write)), h("td", {}, fmtTok(gone.uncached_input)), h("td", {}, fmtTok(gone.output)), h("td", {}, fmtUsd(gone.cost_usd))));
  }
  const total = h("tr", { class: "total" }, h("td", {}, "All panes"), h("td", {}, c.requests || 0), h("td", {}, `${hit}%`),
    h("td", {}, fmtTok(c.cache_read)), h("td", {}, fmtTok(c.cache_write)), h("td", {}, fmtTok(c.uncached_input)), h("td", {}, fmtTok(c.output)), h("td", {}, fmtUsd(c.cost_usd)));
  $("#usage-table").replaceChildren(h("thead", {}, headRow), h("tbody", {}, ...(body.length ? body : [h("tr", {}, h("td", { colspan: "8", class: "muted" }, "No API requests yet."))]), body.length ? total : null));
  $("#usage-foot").textContent = "Costs are what the same tokens would cost on the Anthropic API at list prices. A Claude subscription is not charged per token. Closed panes count until ymux restarts.";
}

// ---------------------------------------------------------------- notifications
function onEvent(e) {
  if (e.type === "notification") {
    const n = e.notification;
    toast(n.title, n.body, () => n.pane && call("pane.focus", { pane: n.pane }));
    if (document.hidden && "Notification" in window && Notification.permission === "granted") {
      const dn = new Notification(n.title, { body: n.body, tag: n.pane || "ymux" });
      dn.onclick = () => { window.focus(); n.pane && call("pane.focus", { pane: n.pane }); };
    }
  } else if (e.type === "cache.warning") {
    toast("Prompt cache miss", e.message, () => call("pane.focus", { pane: e.pane }), true);
  }
}
function toast(title, body, onclick, err = false) {
  const el = h("div", { class: `toast${err ? " err" : ""}`, onclick: () => { onclick && onclick(); el.parentNode && el.parentNode.removeChild(el); } }, h("b", {}, title), body ? h("span", {}, body) : null);
  $("#toasts").prepend(el);
  setTimeout(() => el.parentNode && el.parentNode.removeChild(el), 5000);
  while ($("#toasts").children.length > 3) $("#toasts").lastChild.remove();
}
const toastError = (err) => toast("Couldn't do that", String(err.message || err), null, true);

// ---------------------------------------------------------------- actions
function newPane({ cmd = [], target, split, workspace } = {}) {
  const w = activeWs();
  const tgt = target || (!workspace && w && w.focus && !w.focus.startsWith("b") ? w.focus : undefined);
  const fp = tgt && paneById(tgt);
  zoomed = false;
  return call("pane.new", { cmd, target: tgt, split, workspace, cwd: fp ? fp.cwd : undefined, focus: true }).catch(toastError);
}
function newBrowser(url) {
  const u = url || prompt("Open URL", "http://localhost:3000");
  if (!u) return;
  const w = activeWs();
  call("browser.open", { url: u, target: w && w.focus, split: "right", focus: true }).catch(toastError);
}
function newWorkspace(cmd = []) {
  const w = activeWs();
  const fp = w && paneById(w.focus);
  call("workspace.new", { cmd, cwd: fp ? fp.cwd : undefined, select: true }).catch(toastError);
}
function renameWorkspace(w) {
  const name = prompt("Rename workspace", w.name);
  if (name) call("workspace.rename", { workspace: w.id, name });
}
function renamePane() {
  const w = activeWs();
  const p = w && paneById(w.focus);
  const n = p && prompt("Rename pane", paneName(p));
  if (n) call("pane.rename", { pane: p.id, name: n });
}
function jumpToAttention() {
  for (const w of state.workspaces) {
    const p = w.panes.find((x) => x.attention);
    if (p) return call("pane.focus", { pane: p.id });
  }
  toast("Nothing needs you", "No pane is waiting on you right now.");
}
function toggleZoom() {
  zoomed = !zoomed;
  renderTopbar();
  renderLayout();
}
function toggleSidebar() {
  $("#app").classList.toggle("collapsed");
}
function moveFocus(dir) {
  const w = activeWs();
  const cur = w && document.querySelector(`#stage .pane[data-id="${w.focus}"]`);
  if (!cur) return;
  const r = cur.getBoundingClientRect();
  const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
  let best = null, bestD = Infinity;
  for (const el of document.querySelectorAll("#stage .pane")) {
    if (el === cur) continue;
    const o = el.getBoundingClientRect();
    const ok = dir === "left" ? o.right <= r.left + 2 : dir === "right" ? o.left >= r.right - 2 : dir === "up" ? o.bottom <= r.top + 2 : o.top >= r.bottom - 2;
    if (!ok) continue;
    const d = Math.abs(o.left + o.width / 2 - cx) + Math.abs(o.top + o.height / 2 - cy);
    if (d < bestD) { bestD = d; best = el; }
  }
  if (best) call("pane.focus", { pane: best.dataset.id });
}
const overlaysClosed = () => $("#palette").classList.contains("hidden") && $("#usage").classList.contains("hidden");
function refocus() {
  const w = activeWs();
  w && w.focus && terms.get(w.focus)?.term.focus();
}

// ---------------------------------------------------------------- shortcuts
function isAppShortcut(e) {
  const k = e.key.toLowerCase();
  if (e.ctrlKey && !e.shiftKey && !e.altKey && (k === "k" || k === "=" || k === "+" || k === "-" || k === "0")) return true;
  if (e.ctrlKey && e.shiftKey && ["d", "e", "t", "a", "b", "w", "u", "s", "z", "p", "l", "+", "_"].includes(k)) return true;
  if (e.altKey && !e.ctrlKey && /^[1-9]$/.test(e.key)) return true;
  if (e.ctrlKey && e.altKey && k.startsWith("arrow")) return true;
  return false;
}
document.addEventListener("keydown", (e) => {
  if (!overlaysClosed() || !isAppShortcut(e)) return;
  e.preventDefault();
  e.stopPropagation();
  const k = e.key.toLowerCase();
  const w = activeWs();
  if (e.ctrlKey && !e.altKey && (k === "=" || k === "+")) return setFontSize(fontSize + 1);
  if (e.ctrlKey && !e.altKey && (k === "-" || k === "_")) return setFontSize(fontSize - 1);
  if (e.ctrlKey && !e.shiftKey && k === "0") return setFontSize(FONT_DEFAULT);
  if (e.ctrlKey && !e.shiftKey && k === "k") return openPalette();
  if (e.altKey && /^[1-9]$/.test(e.key)) { const t = state.workspaces[+e.key - 1]; return t && call("workspace.select", { workspace: t.id }); }
  if (e.ctrlKey && e.altKey) return moveFocus(k.replace("arrow", ""));
  ({
    d: () => newPane({ split: "right" }),
    e: () => newPane({ split: "down" }),
    t: () => newWorkspace(),
    a: () => openPalette("agents"),
    b: () => newBrowser(),
    w: () => w && w.focus && call("pane.close", { pane: w.focus }),
    u: jumpToAttention,
    s: toggleSidebar,
    z: toggleZoom,
    p: () => openPalette(),
    l: () => setTheme(theme() === "dark" ? "light" : "dark"),
  })[k]?.();
}, true);
// Ctrl + wheel changes the terminal text size instead of zooming the window.
window.addEventListener("wheel", (e) => {
  if (!e.ctrlKey) return;
  e.preventDefault();
  setFontSize(fontSize + (e.deltaY < 0 ? 1 : -1));
}, { passive: false });

// ---------------------------------------------------------------- palette
function commands(mode) {
  const agents = AGENTS.map((a) => ({ group: "New agent", icon: "terminal", label: a.label, run: () => newPane({ cmd: a.cmd, split: "right" }) }));
  agents.push({ group: "New agent", icon: "terminal", label: "Another command…", run: () => { const c = prompt("Command to run", ""); if (c) newPane({ cmd: c.match(/(?:[^\s"']+|"[^"]*"|'[^']*')+/g).map((s) => s.replace(/^["']|["']$/g, "")), split: "right" }); } });
  if (mode === "agents") return agents;
  return [
    { group: "New", icon: "plus", label: "Terminal", key: "Ctrl ⇧ D", run: () => newPane({ split: "right" }) },
    { group: "New", icon: "rows-2", label: "Terminal below", key: "Ctrl ⇧ E", run: () => newPane({ split: "down" }) },
    { group: "New", icon: "folder", label: "Workspace", key: "Ctrl ⇧ T", run: () => newWorkspace() },
    { group: "New", icon: "globe", label: "Browser pane…", key: "Ctrl ⇧ B", run: () => newBrowser() },
    ...agents,
    { group: "Go", icon: "bell", label: "Jump to what needs you", key: "Ctrl ⇧ U", run: jumpToAttention },
    { group: "Go", icon: "cache", label: "Usage", run: openUsage },
    { group: "Pane", icon: "maximize-2", label: zoomed ? "Unzoom pane" : "Zoom pane", key: "Ctrl ⇧ Z", run: toggleZoom },
    { group: "Pane", icon: "pencil", label: "Rename pane…", run: renamePane },
    { group: "Pane", icon: "pencil", label: "Rename workspace…", run: () => activeWs() && renameWorkspace(activeWs()) },
    { group: "Pane", icon: "close", label: "Close pane", key: "Ctrl ⇧ W", run: () => { const w = activeWs(); w && w.focus && call("pane.close", { pane: w.focus }); } },
    { group: "View", icon: "sidebar", label: "Toggle sidebar", key: "Ctrl ⇧ S", run: toggleSidebar },
    { group: "View", icon: theme() === "dark" ? "sun" : "moon", label: theme() === "dark" ? "Light theme" : "Dark theme", key: "Ctrl ⇧ L", run: () => setTheme(theme() === "dark" ? "light" : "dark") },
    { group: "View", icon: "plus", label: "Larger terminal text", key: "Ctrl +", run: () => setFontSize(fontSize + 1) },
    { group: "View", icon: "minus", label: "Smaller terminal text", key: "Ctrl −", run: () => setFontSize(fontSize - 1) },
    { group: "View", icon: "rotate-cw", label: "Reset terminal text size", key: "Ctrl 0", run: () => setFontSize(FONT_DEFAULT) },
    { group: "Cache", icon: "cache", label: "Optimize requests that have no cache breakpoints", run: () => call("cache.config", { mode: "optimize" }).then(() => toast("Prompt cache", "Optimize mode on")) },
    { group: "Cache", icon: "cache", label: "Observe only", run: () => call("cache.config", { mode: "observe" }).then(() => toast("Prompt cache", "Observe mode on")) },
    { group: "Cache", icon: "cache", label: "Keep idle panes' cache warm", run: () => call("cache.config", { keepalive: true }).then(() => toast("Prompt cache", "Keep-alive on")) },
    { group: "Cache", icon: "cache", label: "Stop keep-alive", run: () => call("cache.config", { keepalive: false }).then(() => toast("Prompt cache", "Keep-alive off")) },
    { group: "ymux", icon: "close", label: "Quit ymux", run: () => { if (confirm("Quit ymux and close every terminal?")) send({ t: "call", id: callId++, method: "app.quit", params: {} }); } },
  ];
}
let palMode = null;
let palSel = 0;
let palItems = [];
function openPalette(mode = null) {
  palMode = mode;
  $("#usage").classList.add("hidden");
  $("#palette").classList.remove("hidden");
  const input = $("#palette-input");
  input.value = "";
  input.placeholder = mode === "agents" ? "Start an agent" : "Search commands, run a program, or open a URL";
  palSel = 0;
  renderPalette();
  setTimeout(() => input.focus(), 0);
}
function closePalette(focus = true) {
  $("#palette").classList.add("hidden");
  if (focus) refocus();
}
function renderPalette() {
  const q = $("#palette-input").value.trim();
  const ql = q.toLowerCase();
  palItems = commands(palMode).filter((c) => !ql || `${c.group} ${c.label}`.toLowerCase().includes(ql));
  if (q) {
    if (/^(https?:\/\/|localhost|127\.0\.0\.1)/i.test(q)) palItems.unshift({ group: "Open", icon: "globe", label: `Open ${q}`, run: () => newBrowser(q) });
    palItems.push({ group: "Run", icon: "terminal", label: `Run “${q}”`, run: () => newPane({ cmd: q.match(/(?:[^\s"']+|"[^"]*"|'[^']*')+/g).map((s) => s.replace(/^["']|["']$/g, "")), split: "right" }) });
  }
  palSel = Math.min(palSel, Math.max(0, palItems.length - 1));
  const out = [];
  let group = null;
  palItems.forEach((c, i) => {
    if (c.group !== group) { group = c.group; out.push(h("div", { class: "pal-group" }, group)); }
    out.push(h("div", {
      class: `pal-item${i === palSel ? " sel" : ""}`,
      onmousemove: () => { if (palSel !== i) { palSel = i; renderPalette(); } },
      onmousedown: (e) => { e.preventDefault(); closePalette(); c.run(); },
    }, icon(c.icon), c.label, c.key ? h("span", { class: "k kbd" }, c.key) : null));
  });
  $("#palette-list").replaceChildren(...out);
  const sel = $("#palette-list .pal-item.sel");
  sel && sel.scrollIntoView({ block: "nearest" });
}
$("#palette-input").addEventListener("input", () => { palSel = 0; renderPalette(); });
$("#palette-input").addEventListener("keydown", (e) => {
  if (e.key === "Escape") return closePalette();
  if (e.key === "ArrowDown") { palSel = Math.min(palSel + 1, palItems.length - 1); renderPalette(); e.preventDefault(); }
  if (e.key === "ArrowUp") { palSel = Math.max(palSel - 1, 0); renderPalette(); e.preventDefault(); }
  if (e.key === "Enter") { const c = palItems[palSel]; closePalette(); c && c.run(); }
});
$("#palette").addEventListener("mousedown", (e) => { if (e.target.id === "palette") closePalette(); });

// ---------------------------------------------------------------- wiring
hydrateIcons();
setTheme(theme());
$("#nav-search").onclick = () => openPalette();
$("#nav-new").onclick = () => newPane({ split: "right" });
$("#nav-agent").onclick = () => openPalette("agents");
$("#nav-inbox").onclick = jumpToAttention;
$("#btn-new-ws").onclick = () => newWorkspace();
$("#btn-collapse").onclick = toggleSidebar;
$("#btn-expand").onclick = toggleSidebar;
$("#btn-theme").onclick = () => setTheme(theme() === "dark" ? "light" : "dark");
$("#usage-card").onclick = openUsage;
$("#usage-close").onclick = closeUsage;
$("#usage").addEventListener("mousedown", (e) => { if (e.target.id === "usage") closeUsage(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("#usage").classList.contains("hidden")) { e.preventDefault(); closeUsage(); } }, true);
for (const b of document.querySelectorAll("[data-act]")) {
  b.onclick = () => ({
    "split-right": () => newPane({ split: "right" }),
    "split-down": () => newPane({ split: "down" }),
    zoom: toggleZoom,
    new: () => openPalette(),
  })[b.dataset.act]?.();
}
window.addEventListener("resize", () => {
  for (const t of terms.values()) scheduleFit(t);
  clearTimeout(helloTimer);
  helloTimer = setTimeout(sendHello, 300);
});
// Measure with the real fonts: wait until they are loaded.
Promise.all([document.fonts.load(`${fontSize}px "Geist Mono"`), document.fonts.load(`600 ${fontSize}px "Geist Mono"`), document.fonts.load('14px "Inter Variable"')])
  .catch(() => {})
  .then(connect);
