// ymux app UI: terminals, a sidebar and a top bar. Talks to the hub over
// one WebSocket (see src/web.rs).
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

// ---------------------------------------------------------------- icons
// The OpenAI icon pack first, Lucide for anything it doesn't have.
const OAI = {
  sidebar: "sidebar", "panel-left": "sidebar", search: "search", plus: "plus", new: "plus",
  terminal: "svgexport-11", "square-terminal": "svgexport-11", sparkles: "starts-1", agents: "svgexport-31",
  bell: "notifications", close: "console", x: "console", more: "more", ellipsis: "more", settings: "settings",
  folder: "files", external: "launch", "arrow-up-right": "launch", openai: "openai-logo", research: "deepSearch",
  "chevron-right": "arrowR", "chevron-down": "downArrow", pencil: "newChat", cache: "data", zap: "data",
  trash: "delete", messages: "messages", "arrow-up": "arrowUp", reload: "svgexport-12",
};
function icon(name, cls = "") {
  const s = document.createElementNS(NS, "svg");
  const o = typeof OAI_ICONS !== "undefined" && OAI[name] && OAI_ICONS[OAI[name]];
  if (o) {
    s.setAttribute("viewBox", o.viewBox);
    s.setAttribute("class", `i oai ${cls}`);
    s.innerHTML = o.body;
  } else {
    s.setAttribute("viewBox", "0 0 24 24");
    s.setAttribute("class", `i ${cls}`);
    s.innerHTML = (typeof LUCIDE !== "undefined" && LUCIDE[name]) || "";
  }
  return s;
}
function brand(name) {
  const b = typeof BRANDS !== "undefined" && BRANDS[name];
  if (!b) return null;
  const s = document.createElementNS(NS, "svg");
  s.setAttribute("viewBox", b.viewBox);
  s.setAttribute("class", "brand");
  s.setAttribute("fill-rule", "evenodd");
  s.innerHTML = b.body;
  return s;
}
function agentIcon(agent) {
  if (agent === "claude") return brand("claude") || icon("sparkles");
  if (agent === "codex") return brand("codex") || icon("openai");
  if (agent === "gemini") return brand("gemini") || icon("sparkles");
  if (agent === "shell" || agent === "program") return icon("terminal");
  return icon("agents");
}
function hydrateIcons(root = document) {
  for (const el of root.querySelectorAll("[data-icon]")) {
    if (el.dataset.done) continue;
    el.dataset.done = "1";
    el.prepend(icon(el.dataset.icon));
  }
}

// ---------------------------------------------------------------- theme
const THEMES = {
  dark: {
    background: "#191919", foreground: "#e6e6e4", cursor: "#e6e6e4", cursorAccent: "#191919", selectionBackground: "rgba(255,255,255,0.16)",
    black: "#2a2a2a", red: "#e5675c", green: "#5fb878", yellow: "#d9a74a", blue: "#5b9bf0", magenta: "#b78bd6", cyan: "#5bb7c4", white: "#d6d6d3",
    brightBlack: "#6f6f6c", brightRed: "#f0847a", brightGreen: "#7ccb93", brightYellow: "#e8bd6a", brightBlue: "#7fb2f5", brightMagenta: "#c9a3e2", brightCyan: "#7ccad5", brightWhite: "#ffffff",
  },
  light: {
    background: "#ffffff", foreground: "#2f2f2d", cursor: "#2f2f2d", cursorAccent: "#ffffff", selectionBackground: "rgba(35,131,226,0.18)",
    black: "#2f2f2d", red: "#c4473a", green: "#2f8a4f", yellow: "#a8751a", blue: "#2160c4", magenta: "#8a4fb0", cyan: "#1f7f8c", white: "#a3a29e",
    brightBlack: "#787774", brightRed: "#d65c4f", brightGreen: "#3a9e5f", brightYellow: "#bf8a2a", brightBlue: "#2f74d8", brightMagenta: "#9c62c2", brightCyan: "#2a92a0", brightWhite: "#37352f",
  },
};
const theme = () => (document.documentElement.dataset.theme === "light" ? "light" : "dark");
function setTheme(t) {
  document.documentElement.dataset.theme = t;
  try { localStorage.setItem("ymux-theme", t); } catch {}
  for (const x of terms.values()) x.term.options.theme = THEMES[t];
  const b = $("#btn-theme");
  b.replaceChildren(icon(t === "light" ? "moon" : "sun"));
}

// ---------------------------------------------------------------- state
let ws = null;
let state = null;
let callId = 1;
const calls = new Map();
const terms = new Map(); // pane id -> {wrap, term, fit, ro, size, id}
const browsers = new Map();
const openWs = new Set();
let layoutKey = "";
let lastServerFocus = null;
let zoomed = false;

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
const STATE_LABEL = { working: "Working", idle: "Idle", done: "Done", "needs-input": "Needs you", exited: "Exited" };
const PILL = { red: "#e5675c", green: "#4ec27a", yellow: "#e5a34a", blue: "#2f8cff", magenta: "#b78bd6", purple: "#b78bd6", cyan: "#5bb7c4", gray: "#9b9b98" };
const pillColor = (c) => PILL[c] || (c && c.startsWith("#") ? c : "#9b9b98");
const hostOf = (u) => { try { return new URL(u).host || u; } catch { return u; } };

// ---------------------------------------------------------------- terminals
const TERM_OPTS = () => ({
  fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--mono"),
  fontSize: 13, lineHeight: 1.2,
});
// Tells xterm.js it is behind ConPTY so it leaves reflow to ConPTY.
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
  const go = () => {
    const d = measureStage();
    send(d ? { t: "hello", rows: d.rows, cols: d.cols } : { t: "hello", rows: 30, cols: 100 });
  };
  (document.fonts && document.fonts.ready ? document.fonts.ready : Promise.resolve()).then(go, go);
}
let helloTimer = null;
function ensureTerm(id) {
  if (terms.has(id)) return terms.get(id);
  const wrap = h("div", { class: "term" });
  const term = new Terminal({
    ...TERM_OPTS(), cursorBlink: true, cursorStyle: "bar", cursorWidth: 2,
    scrollback: 10000, theme: THEMES[theme()], allowProposedApi: true,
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
      navigator.clipboard.readText().then((t) => t && term.paste(t)).catch(() => {});
      e.preventDefault();
      return false;
    }
    return !isAppShortcut(e);
  });
  term.textarea && term.textarea.addEventListener("focus", () => {
    if (activeWs()?.focus !== id) call("pane.focus", { pane: id }).catch(() => {});
  });
  const t = { wrap, term, fit, size: "", id };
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
  t.ro.disconnect();
  t.term.dispose();
  t.wrap.remove();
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
    for (const t of terms.values()) $("#parking").append(t.wrap);
    stage.replaceChildren();
    if (!w || !w.layout) stage.append(emptyState());
    else if (zoomTarget) stage.append(buildPane(zoomTarget));
    else stage.append(buildNode(w.layout, w.id));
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
    const t = ensureTerm(id);
    pane.append(t.wrap);
    scheduleFit(t);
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
    const pills = Object.entries(p.status || {});
    const cache = p.cache && p.cache.requests > 0 ? `${Math.round(p.cache.hit_rate * 100)}%` : "";
    const sig = JSON.stringify([p.display, p.agent, p.state, p.branch, p.cwd, pills, cache, p.unread, p.exit_code]);
    if (head.dataset.sig !== sig) {
      head.dataset.sig = sig;
      head.replaceChildren(...[
        h("span", { class: `ag ${p.agent}` }, agentIcon(p.agent)),
        h("span", { class: "ttl" }, p.display),
        h("span", { class: "sub" }, [p.branch, tilde(p.cwd)].filter(Boolean).join("  ·  ")),
        ...pills.map(([k, v]) => h("span", { class: "tag", title: k }, h("span", { class: "sw", style: `background:${pillColor(v.color)}` }), v.value)),
        cache ? h("span", { class: "tag", title: `Prompt cache hit rate · $${p.cache.cost_usd.toFixed(3)}` }, `cache ${cache}`) : null,
        p.unread ? h("span", { class: "tag", title: "Unread messages" }, `${p.unread} msg`) : null,
        p.state !== "idle" ? h("span", { class: `stt ${p.state}` }, h("span", { class: `dot ${p.state}` }), STATE_LABEL[p.state] || p.state) : null,
        paneActions(id),
      ].filter(Boolean));
    }
    const t = terms.get(id);
    const bar = t && t.wrap.querySelector(".exited-bar");
    if (p.state === "exited" && t && !bar) {
      t.wrap.append(h("div", { class: "exited-bar" }, `Exited with code ${p.exit_code ?? "?"}`, h("button", { onclick: () => call("pane.close", { pane: id }) }, "Close")));
    } else if (p.state !== "exited" && bar) bar.remove();
  }
  if (w && w.focus !== lastServerFocus) {
    lastServerFocus = w.focus;
    const t = w.focus && terms.get(w.focus);
    if (t && document.activeElement !== t.term.textarea && $("#palette").classList.contains("hidden")) setTimeout(() => t.term.focus(), 0);
  }
}
function emptyState() {
  return h("div", { class: "empty" }, h("div", {},
    h("h2", {}, "No terminals"),
    h("div", {}, "Open a shell or an agent to get started."),
    h("div", { class: "row2" },
      h("button", { class: "btn", onclick: () => newPane({}) }, icon("terminal"), "Terminal"),
      h("button", { class: "btn", onclick: () => newPane({ cmd: ["claude"] }) }, agentIcon("claude"), "Claude Code"))));
}

// ---------------------------------------------------------------- sidebar
function renderSidebar() {
  const rows = [];
  for (const w of state.workspaces) {
    if (!openWs.has(w.id) && !openWs.has("!" + w.id)) openWs.add(w.id);
    const open = openWs.has(w.id);
    const attn = w.panes.filter((p) => p.attention).length + w.panes.reduce((n, p) => n + (p.unread || 0), 0);
    const note = state.notifications.find((n) => n.workspace === w.id);
    const twisty = h("span", { class: "tw", onclick: (e) => {
      e.stopPropagation();
      if (openWs.has(w.id)) { openWs.delete(w.id); openWs.add("!" + w.id); } else { openWs.delete("!" + w.id); openWs.add(w.id); }
      renderSidebar();
    } }, icon("chevron-right"));
    const head = h("div", { class: "ws-row", onclick: () => call("workspace.select", { workspace: w.id }), ondblclick: () => renameWorkspace(w), title: tilde(w.cwd) },
      twisty, h("span", { class: "nm" }, w.name), attn ? h("span", { class: "count" }, attn) : h("span", { class: "meta" }, w.panes.length + (w.browsers || []).length));
    const sub = h("div", { class: "ws-sub" });
    if (note && w.panes.some((p) => p.attention)) sub.append(h("div", { class: "ws-note" }, note.body || note.title));
    for (const p of w.panes) {
      const focused = w.id === state.active && w.focus === p.id;
      const right = p.attention
        ? h("span", { class: "dot attn" })
        : ["needs-input", "done", "exited"].includes(p.state)
          ? h("span", { class: `st ${p.state}` }, STATE_LABEL[p.state])
          : p.state === "working" ? h("span", { class: "dot working" }) : null;
      sub.append(h("div", { class: `p-row${focused ? " focused" : ""}`, title: `${p.id} · ${tilde(p.cwd)}`, onclick: () => call("pane.focus", { pane: p.id }) },
        agentIcon(p.agent), h("span", { class: "nm" }, p.display), right));
    }
    for (const b of w.browsers || []) {
      sub.append(h("div", { class: "p-row", onclick: () => call("pane.focus", { pane: b.id }) }, icon("globe"), h("span", { class: "nm" }, hostOf(b.url))));
    }
    rows.push(h("div", { class: `ws${open ? " open" : ""}${w.id === state.active ? " current" : ""}` }, head, sub));
  }
  $("#tree").replaceChildren(...rows);
  const attnTotal = state.workspaces.reduce((n, w) => n + w.panes.filter((p) => p.attention).length, 0);
  $("#attn-count").textContent = attnTotal || "";
  const c = state.cache;
  const fmt = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(n));
  const line = !state.proxy_url ? "Cache proxy off" : c.prompt_tokens ? `${Math.round((c.cache_read / c.prompt_tokens) * 100)}% cached · ≈$${c.cost_usd.toFixed(2)} API` : "Cache: no API calls yet";
  $("#cache-line").replaceChildren(icon("cache"), h("span", {}, line));
}
function renderTopbar() {
  const w = activeWs();
  const p = w && paneById(w.focus);
  const b = w && browserById(w.focus);
  const crumbs = [];
  if (w) {
    crumbs.push(h("span", { class: "c click", title: "Rename (double-click)", ondblclick: () => renameWorkspace(w) }, w.name));
    if (p || b) {
      crumbs.push(h("span", { class: "sep" }, "/"));
      crumbs.push(h("span", { class: "c strong" }, p ? p.display : hostOf(b.url)));
    }
    if (p && p.branch) crumbs.push(h("span", { class: "tag" }, icon("git-branch"), p.branch));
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
const fmtTok = (n) => (n >= 1e6 ? (n / 1e6).toFixed(2) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(n || 0));
const fmtUsd = (n) => "$" + (n || 0).toFixed(n >= 100 ? 0 : 2);
function openUsage() {
  $("#usage").classList.remove("hidden");
  renderUsage();
}
function closeUsage() {
  $("#usage").classList.add("hidden");
  const w = activeWs();
  w && w.focus && terms.get(w.focus)?.term.focus();
}
function renderUsage() {
  if (!state) return;
  const c = state.cache;
  const prompt = (c.cache_read || 0) + (c.cache_write || 0) + (c.uncached_input || 0);
  const hit = prompt ? Math.round((c.cache_read / prompt) * 100) : 0;
  const saved = c.no_cache_cost_usd > 0 ? Math.round((1 - c.cost_usd / c.no_cache_cost_usd) * 100) : 0;
  $("#usage-sub").textContent = state.proxy_url ? `all panes since ymux started · ${c.requests || 0} requests` : "cache proxy is off";
  const card = (k, v, s) => h("div", { class: "usage-card" }, h("div", { class: "k" }, k), h("div", { class: "v" }, v), s ? h("div", { class: "s" }, s) : null);
  $("#usage-cards").replaceChildren(
    card("Cache read", fmtTok(c.cache_read), `${hit}% of input`),
    card("Cache write", fmtTok(c.cache_write), prompt ? `${Math.round(((c.cache_write || 0) / prompt) * 100)}% of input` : ""),
    card("Uncached in / out", `${fmtTok(c.uncached_input)} / ${fmtTok(c.output)}`, ""),
    card("Cost (API-equivalent)", fmtUsd(c.cost_usd), c.no_cache_cost_usd > 0 ? `${fmtUsd(c.no_cache_cost_usd)} without cache · saved ${saved}%` : ""));
  const rows = [];
  for (const w of state.workspaces) for (const p of w.panes) if (p.cache && p.cache.requests > 0) rows.push({ p, w });
  rows.sort((a, b) => b.p.cache.cost_usd - a.p.cache.cost_usd);
  const head = h("tr", {}, ...["Pane", "Requests", "Hit", "Cache read", "Cache write", "Uncached", "Output", "Cost"].map((t) => h("th", {}, t)));
  const body = rows.map(({ p, w }) => h("tr", {},
    h("td", {}, `${p.display} `, h("span", { style: "color:var(--text-3)" }, `${p.id} · ${w.name}`), p.cache.warnings ? h("span", { class: "warn", title: "cache misses inside the TTL" }, `${p.cache.warnings} miss`) : null),
    h("td", {}, p.cache.requests), h("td", {}, `${Math.round(p.cache.hit_rate * 100)}%`),
    h("td", {}, fmtTok(p.cache.cache_read)), h("td", {}, fmtTok(p.cache.cache_write)),
    h("td", {}, fmtTok(p.cache.uncached_input)), h("td", {}, fmtTok(p.cache.output)), h("td", {}, fmtUsd(p.cache.cost_usd))));
  // Panes that closed still count in the totals: show them as one row so
  // the table adds up.
  const sumOf = (k) => rows.reduce((n, r) => n + (r.p.cache[k] || 0), 0);
  const gone = { requests: (c.requests || 0) - sumOf("requests"), cache_read: (c.cache_read || 0) - sumOf("cache_read"), cache_write: (c.cache_write || 0) - sumOf("cache_write"), uncached_input: (c.uncached_input || 0) - sumOf("uncached_input"), output: (c.output || 0) - sumOf("output"), cost_usd: (c.cost_usd || 0) - sumOf("cost_usd") };
  if (gone.requests > 0) {
    const gp = gone.cache_read + gone.cache_write + gone.uncached_input;
    body.push(h("tr", {}, h("td", {}, h("span", { style: "color:var(--text-3)" }, "Closed panes")), h("td", {}, gone.requests), h("td", {}, gp ? `${Math.round((gone.cache_read / gp) * 100)}%` : "-"),
      h("td", {}, fmtTok(gone.cache_read)), h("td", {}, fmtTok(gone.cache_write)), h("td", {}, fmtTok(gone.uncached_input)), h("td", {}, fmtTok(gone.output)), h("td", {}, fmtUsd(gone.cost_usd))));
  }
  const total = h("tr", { class: "total" }, h("td", {}, "All panes"), h("td", {}, c.requests || 0), h("td", {}, `${hit}%`),
    h("td", {}, fmtTok(c.cache_read)), h("td", {}, fmtTok(c.cache_write)), h("td", {}, fmtTok(c.uncached_input)), h("td", {}, fmtTok(c.output)), h("td", {}, fmtUsd(c.cost_usd)));
  $("#usage-table").replaceChildren(h("thead", {}, head), h("tbody", {}, ...(body.length ? body : [h("tr", {}, h("td", { colspan: "8", style: "text-align:left;color:var(--text-3)" }, "No API requests yet."))]), body.length ? total : null));
  $("#usage-foot").textContent = "Costs are what the same tokens would cost on the Anthropic API (list prices). On a Claude subscription nothing is charged per token. Panes that closed keep counting toward the totals until ymux restarts.";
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
    toast("Prompt cache miss", e.message, () => call("pane.focus", { pane: e.pane }), "needs-input");
  }
}
function toast(title, body, onclick, kind = "attn") {
  const el = h("div", { class: "toast", onclick: () => { onclick && onclick(); el.remove(); } }, h("span", { class: `dot ${kind}` }), h("div", {}, h("b", {}, title), body ? h("span", {}, body) : null));
  $("#toasts").prepend(el);
  setTimeout(() => el.remove(), 6000);
  while ($("#toasts").children.length > 3) $("#toasts").lastChild.remove();
}
const toastError = (err) => toast("Couldn't do that", String(err.message || err), null, "exited");

// ---------------------------------------------------------------- actions
function newPane({ cmd = [], target, split, workspace } = {}) {
  const w = activeWs();
  const tgt = target || (w && w.focus && !w.focus.startsWith("b") ? w.focus : undefined);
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
function jumpToAttention() {
  for (const w of state.workspaces) {
    const p = w.panes.find((x) => x.attention);
    if (p) return call("pane.focus", { pane: p.id });
  }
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

// ---------------------------------------------------------------- shortcuts
function isAppShortcut(e) {
  const k = e.key.toLowerCase();
  if (e.ctrlKey && !e.shiftKey && !e.altKey && k === "k") return true;
  if (e.ctrlKey && e.shiftKey && ["d", "e", "t", "a", "b", "w", "u", "s", "z", "p", "l"].includes(k)) return true;
  if (e.altKey && !e.ctrlKey && /^[1-9]$/.test(e.key)) return true;
  if (e.ctrlKey && e.altKey && k.startsWith("arrow")) return true;
  return false;
}
document.addEventListener("keydown", (e) => {
  if (!$("#palette").classList.contains("hidden") || !isAppShortcut(e)) return;
  e.preventDefault();
  e.stopPropagation();
  const k = e.key.toLowerCase();
  const w = activeWs();
  if (e.ctrlKey && !e.shiftKey && k === "k") return openPalette();
  if (e.altKey && /^[1-9]$/.test(e.key)) { const t = state.workspaces[+e.key - 1]; return t && call("workspace.select", { workspace: t.id }); }
  if (e.ctrlKey && e.altKey) return moveFocus(k.replace("arrow", ""));
  ({
    d: () => newPane({ split: "right" }),
    e: () => newPane({ split: "down" }),
    t: () => newWorkspace(),
    a: () => newPane({ cmd: ["claude"], split: "right" }),
    b: () => newBrowser(),
    w: () => w && w.focus && call("pane.close", { pane: w.focus }),
    u: jumpToAttention,
    s: toggleSidebar,
    z: toggleZoom,
    p: openPalette,
    l: () => setTheme(theme() === "dark" ? "light" : "dark"),
  })[k]?.();
}, true);

// ---------------------------------------------------------------- palette
const COMMANDS = () => [
  { icon: "new", label: "New terminal", key: "Ctrl ⇧ D", run: () => newPane({ split: "right" }) },
  { icon: "rows-2", label: "New terminal below", key: "Ctrl ⇧ E", run: () => newPane({ split: "down" }) },
  { icon: "sparkles", label: "New Claude Code", key: "Ctrl ⇧ A", run: () => newPane({ cmd: ["claude"], split: "right" }) },
  { icon: "codex", label: "New Codex", run: () => newPane({ cmd: ["codex"], split: "right" }) },
  { icon: "agents", label: "New Gemini CLI", run: () => newPane({ cmd: ["gemini"], split: "right" }) },
  { icon: "folder", label: "New workspace", key: "Ctrl ⇧ T", run: () => newWorkspace() },
  { icon: "bell", label: "Jump to what needs you", key: "Ctrl ⇧ U", run: jumpToAttention },
  { icon: "maximize-2", label: zoomed ? "Unzoom pane" : "Zoom pane", key: "Ctrl ⇧ Z", run: toggleZoom },
  { icon: "globe", label: "Open a URL in a pane…", key: "Ctrl ⇧ B", run: () => newBrowser() },
  { icon: "pencil", label: "Rename workspace…", run: () => activeWs() && renameWorkspace(activeWs()) },
  { icon: "pencil", label: "Rename pane…", run: () => { const w = activeWs(); const p = w && paneById(w.focus); const n = p && prompt("Rename pane", p.display); if (n) call("pane.rename", { pane: p.id, name: n }); } },
  { icon: "close", label: "Close pane", key: "Ctrl ⇧ W", run: () => { const w = activeWs(); w && w.focus && call("pane.close", { pane: w.focus }); } },
  { icon: "sidebar", label: "Toggle sidebar", key: "Ctrl ⇧ S", run: toggleSidebar },
  { icon: theme() === "dark" ? "sun" : "moon", label: theme() === "dark" ? "Light theme" : "Dark theme", key: "Ctrl ⇧ L", run: () => setTheme(theme() === "dark" ? "light" : "dark") },
  { icon: "cache", label: "Usage: tokens and cost, all panes", run: openUsage },
  { icon: "cache", label: "Cache: optimize requests without breakpoints", run: () => call("cache.config", { mode: "optimize" }).then(() => toast("Cache", "Optimize mode on")) },
  { icon: "cache", label: "Cache: observe only", run: () => call("cache.config", { mode: "observe" }).then(() => toast("Cache", "Observe mode")) },
  { icon: "cache", label: "Cache: keep idle panes warm", run: () => call("cache.config", { keepalive: true }).then(() => toast("Cache", "Keep-alive on")) },
  { icon: "cache", label: "Cache: stop keep-alive", run: () => call("cache.config", { keepalive: false }).then(() => toast("Cache", "Keep-alive off")) },
  { icon: "close", label: "Quit ymux", run: () => { if (confirm("Quit ymux and close every terminal?")) send({ t: "call", id: callId++, method: "app.quit", params: {} }); } },
];
let palSel = 0;
let palItems = [];
function openPalette() {
  $("#palette").classList.remove("hidden");
  $("#palette-input").value = "";
  palSel = 0;
  renderPalette();
  setTimeout(() => $("#palette-input").focus(), 0);
}
function closePalette() {
  $("#palette").classList.add("hidden");
  const w = activeWs();
  w && w.focus && terms.get(w.focus)?.term.focus();
}
function renderPalette() {
  const q = $("#palette-input").value.trim();
  const ql = q.toLowerCase();
  palItems = COMMANDS().filter((c) => !ql || c.label.toLowerCase().includes(ql));
  if (q) {
    if (/^(https?:\/\/|localhost|127\.0\.0\.1)/i.test(q)) palItems.unshift({ icon: "globe", label: `Open ${q}`, run: () => newBrowser(q) });
    palItems.push({ icon: "terminal", label: `Run “${q}”`, run: () => newPane({ cmd: q.match(/(?:[^\s"']+|"[^"]*"|'[^']*')+/g).map((s) => s.replace(/^["']|["']$/g, "")), split: "right" }) });
  }
  palSel = Math.min(palSel, Math.max(0, palItems.length - 1));
  $("#palette-list").replaceChildren(...palItems.map((c, i) => h("div", {
    class: `pal-item${i === palSel ? " sel" : ""}`,
    onmousemove: () => { if (palSel !== i) { palSel = i; renderPalette(); } },
    onmousedown: (e) => { e.preventDefault(); closePalette(); c.run(); },
  }, c.icon === "codex" ? (brand("codex") || icon("openai")) : icon(c.icon), c.label, c.key ? h("span", { class: "k kbd" }, c.key) : null)));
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
$("#nav-search").onclick = openPalette;
$("#nav-new").onclick = () => newPane({ split: "right" });
$("#nav-claude").onclick = () => newPane({ cmd: ["claude"], split: "right" });
$("#nav-inbox").onclick = jumpToAttention;
$("#btn-new-ws").onclick = () => newWorkspace();
$("#btn-collapse").onclick = toggleSidebar;
$("#btn-expand").onclick = toggleSidebar;
$("#btn-theme").onclick = () => setTheme(theme() === "dark" ? "light" : "dark");
$("#cache-line").onclick = openUsage;
$("#cache-line").title = "Usage: tokens and cost for every pane (click)";
$("#usage-close").onclick = closeUsage;
$("#usage").addEventListener("mousedown", (e) => { if (e.target.id === "usage") closeUsage(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("#usage").classList.contains("hidden")) { e.preventDefault(); closeUsage(); } }, true);
for (const b of document.querySelectorAll("[data-act]")) {
  b.onclick = () => ({
    "split-right": () => newPane({ split: "right" }),
    "split-down": () => newPane({ split: "down" }),
    zoom: toggleZoom,
    "new-claude": () => newPane({ cmd: ["claude"], split: "right" }),
    palette: openPalette,
  })[b.dataset.act]?.();
}
window.addEventListener("resize", () => {
  for (const t of terms.values()) scheduleFit(t);
  clearTimeout(helloTimer);
  helloTimer = setTimeout(sendHello, 300);
});
connect();
