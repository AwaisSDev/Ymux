// ymux app UI. Talks to the hub over one WebSocket (see src/web.rs).
"use strict";

const TOKEN = new URLSearchParams(location.search).get("token") || "";
const $ = (s, el = document) => el.querySelector(s);
const h = (tag, attrs = {}, ...kids) => {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") el.className = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) el.setAttribute(k, v);
  }
  for (const kid of kids.flat()) if (kid !== null && kid !== undefined && kid !== false) el.append(kid.nodeType ? kid : document.createTextNode(String(kid)));
  return el;
};
const svg = (paths, extra = "") => {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.innerHTML = paths + extra;
  return s;
};
const ICON = {
  term: '<path d="M5 8l4 4-4 4M12 16h7"/>',
  claude: '<path d="M12 3l2.2 6.2L20 12l-5.8 2.8L12 21l-2.2-6.2L4 12l5.8-2.8z"/>',
  globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.5 2.6 2.5 14.4 0 17M12 3.5c-2.5 2.6-2.5 14.4 0 17"/>',
  right: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M12 4.5v15"/>',
  down: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M3.5 12h17"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  zoom: '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
  back: '<path d="M15 5l-7 7 7 7"/>',
  fwd: '<path d="M9 5l7 7-7 7"/>',
  reload: '<path d="M20 11a8 8 0 1 0-2.3 5.7M20 5v6h-6"/>',
  ext: '<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>',
  bolt: '<path d="M13 3L5 14h6l-1 7 8-11h-6z"/>',
  spark: '<path d="M12 3v4M12 17v4M3 12h4M17 12h4M6 6l2.5 2.5M15.5 15.5L18 18M6 18l2.5-2.5M15.5 8.5L18 6"/>',
};
const XTERM_THEME = {
  background: "#19191b", foreground: "#e6e6e9", cursor: "#3d9bff", cursorAccent: "#19191b",
  selectionBackground: "rgba(10,132,255,0.35)",
  black: "#1e1e22", red: "#ff6b6b", green: "#5fd38d", yellow: "#f7c75a", blue: "#4ea1ff", magenta: "#c792ea", cyan: "#4fd6e4", white: "#d4d4d8",
  brightBlack: "#6b6b73", brightRed: "#ff8787", brightGreen: "#7ee2a5", brightYellow: "#ffd97a", brightBlue: "#7cb9ff", brightMagenta: "#d8aef5", brightCyan: "#7fe5ef", brightWhite: "#ffffff",
};

// ---------------------------------------------------------------- state
let ws = null;
let state = null;
let callId = 1;
const calls = new Map();
const terms = new Map(); // pane id -> {el, term, fit, ro, size, wrap}
const browsers = new Map(); // browser id -> {el, frame, input, url}
let layoutKey = "";
let lastServerFocus = null;
let sideHidden = false;

function send(obj) {
  if (ws && ws.readyState === 1) ws.send(JSON.stringify(obj));
}
function call(method, params = {}) {
  return new Promise((resolve, reject) => {
    const id = callId++;
    calls.set(id, { resolve, reject });
    send({ t: "call", id, method, params });
  });
}
const b64ToBytes = (b64) => {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
};

function connect() {
  const proto = location.protocol === "https:" ? "wss" : "ws";
  ws = new WebSocket(`${proto}://${location.host}/ws?token=${encodeURIComponent(TOKEN)}`);
  ws.onopen = () => {
    $("#conn").classList.add("hidden");
    for (const id of terms.keys()) send({ t: "sub", p: id });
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
const paneById = (id) => {
  if (!state) return null;
  for (const w of state.workspaces) {
    const p = w.panes.find((x) => x.id === id);
    if (p) return p;
  }
  return null;
};
const browserById = (id) => {
  if (!state) return null;
  for (const w of state.workspaces) {
    const b = (w.browsers || []).find((x) => x.id === id);
    if (b) return b;
  }
  return null;
};
const base = (p) => (p ? String(p).replace(/[\\/]+$/, "").split(/[\\/]/).pop() : "");
const tilde = (p) => (p ? String(p).replace(/^\/home\/[^/]+|^\/Users\/[^/]+|^[A-Za-z]:\\Users\\[^\\]+/, "~") : "");
const stateLabel = { working: "Working", idle: "Idle", done: "Done", "needs-input": "Needs you", exited: "Exited" };
const pillColor = (c) => ({ red: "#ff6b6b", green: "#5fd38d", yellow: "#f7c75a", blue: "#4ea1ff", magenta: "#d8aef5", purple: "#d8aef5", cyan: "#4fd6e4", gray: "#a0a0a8" }[c] || (c && c.startsWith("#") ? c : "#4fd6e4"));
const agentClass = (a) => (["claude", "codex", "gemini"].includes(a) ? a : a === "shell" || a === "program" ? "" : "agent");
const iconFor = (a) => (a === "claude" ? ICON.claude : a === "shell" || a === "program" ? ICON.term : ICON.spark);

// ---------------------------------------------------------------- terminals
function ensureTerm(id) {
  if (terms.has(id)) return terms.get(id);
  const wrap = h("div", { class: "term" });
  const term = new Terminal({
    fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--mono"),
    fontSize: 13, lineHeight: 1.18, cursorBlink: true, allowProposedApi: true,
    scrollback: 10000, theme: XTERM_THEME, macOptionIsMeta: true, allowTransparency: false,
    windowsPty: navigator.userAgent.includes("Windows") ? { backend: "conpty" } : undefined,
  });
  const fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new WebLinksAddon.WebLinksAddon((e, uri) => window.open(uri, "_blank")));
  term.open(wrap);
  term.onData((d) => send({ t: "in", p: id, d }));
  term.attachCustomKeyEventHandler((e) => {
    if (e.type !== "keydown") return true;
    const k = e.key.toLowerCase();
    // Copy with Ctrl+C when text is selected, Ctrl+Shift+C always.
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
    if (isAppShortcut(e)) return false;
    return true;
  });
  term.textarea && term.textarea.addEventListener("focus", () => {
    if (!state || activeWs()?.focus !== id) call("pane.focus", { pane: id }).catch(() => {});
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
  }, 40);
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

// ---------------------------------------------------------------- browsers
function ensureBrowser(id, url) {
  let b = browsers.get(id);
  if (b) {
    if (b.url !== url) {
      b.url = url;
      b.frame.src = url;
      b.input.value = url;
    }
    return b;
  }
  const frame = h("iframe", { class: "browser-frame", src: url, sandbox: "allow-scripts allow-same-origin allow-forms allow-popups allow-modals allow-downloads" });
  const input = h("input", { value: url, spellcheck: "false" });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") call("browser.navigate", { pane: id, url: input.value.trim() }).catch(toastError);
  });
  const btn = (icon, title, fn) => h("button", { title, onclick: fn }, svg(icon));
  const bar = h("div", { class: "browser-bar" },
    btn(ICON.back, "Back", () => { try { frame.contentWindow.history.back(); } catch {} }),
    btn(ICON.fwd, "Forward", () => { try { frame.contentWindow.history.forward(); } catch {} }),
    btn(ICON.reload, "Reload", () => { frame.src = frame.src; }),
    input,
    btn(ICON.ext, "Open in your browser", () => window.open(b.url, "_blank")));
  const el = h("div", { class: "browser-body", style: "display:flex;flex-direction:column;flex:1;min-height:0" }, bar, frame);
  b = { el, frame, input, url };
  browsers.set(id, b);
  return b;
}

// ---------------------------------------------------------------- layout
function renderLayout() {
  const w = activeWs();
  const stage = $("#stage");
  const key = w ? JSON.stringify([w.id, w.layout]) : "";
  if (key !== layoutKey) {
    layoutKey = key;
    // Park every terminal, then rebuild the tree and re-adopt them.
    for (const t of terms.values()) $("#parking").append(t.wrap);
    stage.replaceChildren();
    if (!w || !w.layout) {
      stage.append(emptyState());
    } else {
      stage.append(buildNode(w.layout, w.id));
    }
  }
  updatePaneChrome();
}

function buildNode(node, wsId) {
  if (node.pane !== undefined) return buildPane(node.pane);
  const el = h("div", { class: `split ${node.split}` });
  const a = h("div", { class: "slot", style: `flex:${node.ratio} 1 0px` }, buildNode(node.a, wsId));
  const b = h("div", { class: "slot", style: `flex:${1 - node.ratio} 1 0px` }, buildNode(node.b, wsId));
  const g = h("div", { class: "gutter" });
  g.addEventListener("pointerdown", (e) => startDrag(e, el, a, b, g, node, wsId));
  el.append(a, g, b);
  // Unwrap the slot around a nested split so it fills.
  return el;
}

function startDrag(e, el, a, b, g, node, wsId) {
  e.preventDefault();
  g.setPointerCapture(e.pointerId);
  g.classList.add("drag");
  const rect = el.getBoundingClientRect();
  const horizontal = node.split === "right";
  let ratio = node.ratio;
  const move = (ev) => {
    const pos = horizontal ? (ev.clientX - rect.left) / rect.width : (ev.clientY - rect.top) / rect.height;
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
  const pane = h("div", { class: "pane", "data-id": id });
  const head = h("div", { class: "pane-head" });
  pane.append(head);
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

function headButtons(id) {
  const b = (icon, title, fn, cls = "") => h("button", { title, class: cls, onclick: (e) => { e.stopPropagation(); fn(); } }, svg(icon));
  return h("div", { class: "ph-btns" },
    b(ICON.right, "Split right (Ctrl+Shift+D)", () => newPane({ target: id, split: "right" })),
    b(ICON.down, "Split down (Ctrl+Shift+E)", () => newPane({ target: id, split: "down" })),
    b(ICON.close, "Close (Ctrl+Shift+W)", () => call("pane.close", { pane: id }).catch(toastError), "close"));
}

function updatePaneChrome() {
  const w = activeWs();
  for (const el of document.querySelectorAll("#stage .pane")) {
    const id = el.dataset.id;
    const focused = w && w.focus === id;
    el.classList.toggle("focused", !!focused);
    const head = el.querySelector(".pane-head");
    if (id.startsWith("b")) {
      const b = browserById(id);
      const url = b ? b.url : "";
      const sig = `b|${url}`;
      if (head.dataset.sig !== sig) {
        head.dataset.sig = sig;
        let host = url;
        try { host = new URL(url).host || url; } catch {}
        head.replaceChildren(...[h("span", { class: "ph-icon browser" }, svg(ICON.globe)), h("span", { class: "ph-title" }, host), h("span", { class: "ph-spacer" }), headButtons(id)].filter(Boolean));
      }
      el.classList.remove("attn");
      continue;
    }
    const p = paneById(id);
    if (!p) continue;
    el.classList.toggle("attn", !!p.attention && !focused);
    const pills = Object.entries(p.status || {});
    const cache = p.cache && p.cache.requests > 0 ? `${Math.round(p.cache.hit_rate * 100)}% · $${p.cache.cost_usd.toFixed(2)}` : "";
    const sig = JSON.stringify([p.display, p.agent, p.state, p.branch, p.cwd, pills, cache, p.unread, p.exit_code]);
    if (head.dataset.sig !== sig) {
      head.dataset.sig = sig;
      const sub = [p.branch ? `⎇ ${p.branch}` : "", tilde(p.cwd)].filter(Boolean).join("  ");
      head.replaceChildren(...[
        h("span", { class: `ph-icon ${agentClass(p.agent)}` }, svg(iconFor(p.agent))),
        h("span", { class: "ph-title" }, p.display),
        h("span", { class: "ph-sub" }, sub),
        h("span", { class: "ph-spacer" }),
        ...pills.map(([k, v]) => h("span", { class: "pill", style: `background:${pillColor(v.color)}`, title: k }, v.value)),
        cache ? h("span", { class: "state", title: "prompt cache hit rate · cost" }, svg(ICON.bolt), cache) : null,
        p.unread ? h("span", { class: "state done", title: "unread messages" }, `✉ ${p.unread}`) : null,
        h("span", { class: `state ${p.state}` }, h("span", { class: `dot ${p.state}` }), stateLabel[p.state] || p.state),
        headButtons(id)].filter(Boolean));
    }
    // Exited banner.
    const t = terms.get(id);
    const bar = t && t.wrap.querySelector(".exited-bar");
    if (p.state === "exited" && t && !bar) {
      t.wrap.append(h("div", { class: "exited-bar" }, `Process exited with code ${p.exit_code ?? "?"}`, h("button", { onclick: () => call("pane.close", { pane: id }) }, "Close")));
    } else if (p.state !== "exited" && bar) bar.remove();
  }
  // Focus follows the server (e.g. after "jump to attention").
  if (w && w.focus !== lastServerFocus) {
    lastServerFocus = w.focus;
    const t = w.focus && terms.get(w.focus);
    if (t && document.activeElement !== t.term.textarea) setTimeout(() => t.term.focus(), 0);
  }
}

function emptyState() {
  return h("div", { class: "empty" }, h("div", {},
    h("h2", {}, "Nothing open here"),
    h("div", {}, "Start a terminal or an agent."),
    h("div", { class: "row" },
      h("button", { class: "pill-btn", onclick: () => newPane({}) }, svg(ICON.term), "Terminal"),
      h("button", { class: "pill-btn accent", onclick: () => newPane({ cmd: ["claude"] }) }, svg(ICON.claude), "Claude Code"))));
}

// ---------------------------------------------------------------- sidebar
function renderSidebar() {
  const list = $("#workspaces");
  const cards = [];
  state.workspaces.forEach((w, i) => {
    const panes = w.panes;
    const attn = panes.filter((p) => p.attention).length + panes.reduce((n, p) => n + (p.unread || 0), 0);
    const notes = state.notifications.filter((n) => n.workspace === w.id);
    const working = panes.filter((p) => p.state === "working").length;
    const needs = panes.filter((p) => p.state === "needs-input").length;
    const done = panes.filter((p) => p.state === "done").length;
    let sub = notes.length ? `${notes[0].title}${notes[0].body ? " — " + notes[0].body : ""}` : "";
    if (!sub) {
      const parts = [];
      if (needs) parts.push(`${needs} waiting on you`);
      if (working) parts.push(`${working} working`);
      if (done) parts.push(`${done} done`);
      sub = parts.join(" · ") || `${panes.length} pane${panes.length === 1 ? "" : "s"}`;
    }
    const fp = panes.find((p) => p.id === w.focus) || panes[0];
    const meta = [fp && fp.branch ? fp.branch : "", tilde(fp ? fp.cwd : w.cwd)].filter(Boolean).join(" • ");
    const chips = [...panes.map((p) => h("span", { class: `chip${p.attention ? " attn" : ""}`, title: `${p.id} · ${stateLabel[p.state] || p.state}`, onclick: (e) => { e.stopPropagation(); call("pane.focus", { pane: p.id }); } }, h("span", { class: `dot ${p.state}` }), h("span", { class: "nm" }, p.display))),
      ...(w.browsers || []).map((b) => { let host = b.url; try { host = new URL(b.url).host; } catch {} return h("span", { class: "chip", onclick: (e) => { e.stopPropagation(); call("pane.focus", { pane: b.id }); } }, h("span", { class: "dot browser" }), h("span", { class: "nm" }, host)); })];
    const card = h("div", { class: `card${w.id === state.active ? " active" : ""}`, onclick: () => call("workspace.select", { workspace: w.id }), ondblclick: () => renameWorkspace(w) },
      h("div", { class: "card-top" }, attn ? h("span", { class: "badge" }, attn) : null, h("span", { class: "card-title", title: `${w.name} (${w.id}) · Alt+${i + 1}` }, w.name)),
      h("div", { class: "card-sub" }, sub),
      meta ? h("div", { class: "card-meta" }, meta) : null,
      h("div", { class: "chips" }, chips));
    cards.push(card);
  });
  list.replaceChildren(...cards.filter(Boolean));
  const c = state.cache;
  const saved = c.no_cache_cost_usd > 0 ? Math.round((1 - c.cost_usd / c.no_cache_cost_usd) * 100) : 0;
  $("#side-foot").replaceChildren(...[
    h("div", {}, h("b", {}, state.proxy_url ? "Cache proxy on" : "Cache proxy off"), state.proxy_url ? ` · ${c.mode}${c.keepalive ? " · keep-alive" : ""}` : ""),
    c.prompt_tokens > 0 ? h("div", {}, `$${c.cost_usd.toFixed(3)} spent · saved ${saved}% vs no cache`) : h("div", {}, "No API requests yet")].filter(Boolean));
}

function renderBars() {
  const w = activeWs();
  $("#ws-name").textContent = w ? w.name : "ymux";
  $("#ws-sub").textContent = w ? `${w.panes.length + (w.browsers || []).length} panes · ${tilde(w.cwd)}` : "";
  document.title = w ? `${w.name} — ymux` : "ymux";
  const c = state.cache;
  const hit = c.prompt_tokens ? Math.round((c.cache_read / c.prompt_tokens) * 100) : null;
  const fmt = (n) => (n >= 1e6 ? (n / 1e6).toFixed(2) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(n));
  $("#status").replaceChildren(
    h("span", { class: hit !== null ? "ok" : "" }, svg(ICON.bolt, ""), hit !== null ? ` ${hit}% cache · ${fmt(c.cache_read)} read · $${c.cost_usd.toFixed(3)}` : " cache: waiting for API traffic"),
    h("span", { class: "grow" }),
    h("span", {}, h("span", { class: "kbd" }, "Ctrl K"), " commands"),
    h("span", {}, h("span", { class: "kbd" }, "Ctrl ⇧ U"), " jump to attention"),
    h("span", {}, `ymux ${state.version}`));
}

function onState(s) {
  const first = !state;
  state = s;
  // Drop terminals of closed panes; make sure every live pane is subscribed
  // (inactive workspaces too, so their history is ready when shown).
  const live = new Set(s.workspaces.flatMap((w) => w.panes.map((p) => p.id)));
  for (const id of [...terms.keys()]) if (!live.has(id)) dropTerm(id);
  for (const id of live) ensureTerm(id);
  const liveB = new Set(s.workspaces.flatMap((w) => (w.browsers || []).map((b) => b.id)));
  for (const id of [...browsers.keys()]) if (!liveB.has(id)) browsers.delete(id);
  for (const w of s.workspaces) for (const b of w.browsers || []) if (browsers.has(b.id)) ensureBrowser(b.id, b.url);
  renderSidebar();
  renderBars();
  renderLayout();
  if (first) {
    const w = activeWs();
    if (w && w.focus) setTimeout(() => terms.get(w.focus)?.term.focus(), 50);
    if ("Notification" in window && Notification.permission === "default") Notification.requestPermission().catch(() => {});
  }
}

// ---------------------------------------------------------------- events, toasts
function onEvent(e) {
  if (e.type === "notification") {
    const n = e.notification;
    toast(n.title, n.body, () => n.pane && call("pane.focus", { pane: n.pane }));
    if (document.hidden && "Notification" in window && Notification.permission === "granted") {
      const dn = new Notification(n.title, { body: n.body, tag: n.pane || "ymux" });
      dn.onclick = () => { window.focus(); n.pane && call("pane.focus", { pane: n.pane }); };
    }
  } else if (e.type === "cache.warning") {
    toast("Prompt cache miss", e.message, () => call("pane.focus", { pane: e.pane }), "var(--red)");
  }
}
function toast(title, body, onclick, color) {
  const el = h("div", { class: "toast", style: color ? `border-left-color:${color}` : "", onclick: () => { onclick && onclick(); el.remove(); } }, h("b", {}, title), body ? h("span", {}, body) : null);
  $("#toasts").prepend(el);
  setTimeout(() => el.remove(), 7000);
  while ($("#toasts").children.length > 4) $("#toasts").lastChild.remove();
}
const toastError = (err) => toast("Something went wrong", String(err.message || err), null, "var(--red)");

// ---------------------------------------------------------------- actions
function newPane({ cmd = [], target, split, name, workspace } = {}) {
  const w = activeWs();
  const tgt = target || (w && w.focus && !w.focus.startsWith("b") ? w.focus : undefined);
  const fp = tgt && paneById(tgt);
  return call("pane.new", { cmd, target: tgt, split, name, workspace, cwd: fp ? fp.cwd : undefined, focus: true }).catch(toastError);
}
function newBrowser(url) {
  const w = activeWs();
  const u = url || prompt("Open URL", "http://localhost:3000");
  if (!u) return;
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
function moveFocus(dir) {
  const w = activeWs();
  if (!w || !w.focus) return;
  const cur = document.querySelector(`#stage .pane[data-id="${w.focus}"]`);
  if (!cur) return;
  const r = cur.getBoundingClientRect();
  const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
  let best = null, bestD = Infinity;
  for (const el of document.querySelectorAll("#stage .pane")) {
    if (el === cur) continue;
    const o = el.getBoundingClientRect();
    const ox = o.left + o.width / 2, oy = o.top + o.height / 2;
    const ok = dir === "left" ? o.right <= r.left + 2 : dir === "right" ? o.left >= r.right - 2 : dir === "up" ? o.bottom <= r.top + 2 : o.top >= r.bottom - 2;
    if (!ok) continue;
    const d = Math.abs(ox - cx) + Math.abs(oy - cy);
    if (d < bestD) { bestD = d; best = el; }
  }
  if (best) call("pane.focus", { pane: best.dataset.id });
}

// ---------------------------------------------------------------- shortcuts
function isAppShortcut(e) {
  const k = e.key.toLowerCase();
  if (e.ctrlKey && !e.shiftKey && !e.altKey && k === "k") return true;
  if (e.ctrlKey && e.shiftKey && ["d", "e", "t", "a", "b", "w", "u", "s", "p"].includes(k)) return true;
  if (e.altKey && !e.ctrlKey && /^[1-9]$/.test(e.key)) return true;
  if (e.ctrlKey && e.altKey && ["arrowleft", "arrowright", "arrowup", "arrowdown"].includes(k)) return true;
  return false;
}
document.addEventListener("keydown", (e) => {
  if (!$("#palette").classList.contains("hidden")) return;
  if (!isAppShortcut(e)) return;
  e.preventDefault();
  e.stopPropagation();
  const k = e.key.toLowerCase();
  const w = activeWs();
  if (e.ctrlKey && !e.shiftKey && k === "k") return openPalette();
  if (e.altKey && /^[1-9]$/.test(e.key)) { const t = state.workspaces[+e.key - 1]; return t && call("workspace.select", { workspace: t.id }); }
  if (e.ctrlKey && e.altKey) return moveFocus(k.replace("arrow", ""));
  switch (k) {
    case "d": return newPane({ split: "right" });
    case "e": return newPane({ split: "down" });
    case "t": return newWorkspace();
    case "a": return newPane({ cmd: ["claude"], split: "right" });
    case "b": return newBrowser();
    case "w": return w && w.focus && call("pane.close", { pane: w.focus });
    case "u": return jumpToAttention();
    case "s": sideHidden = !sideHidden; $("#app").classList.toggle("no-side", sideHidden); return;
    case "p": return openPalette();
  }
}, true);

// ---------------------------------------------------------------- palette
const COMMANDS = () => [
  { label: "New terminal (split right)", key: "Ctrl ⇧ D", run: () => newPane({ split: "right" }) },
  { label: "New terminal (split down)", key: "Ctrl ⇧ E", run: () => newPane({ split: "down" }) },
  { label: "New Claude Code pane", key: "Ctrl ⇧ A", run: () => newPane({ cmd: ["claude"], split: "right" }) },
  { label: "New Codex pane", run: () => newPane({ cmd: ["codex"], split: "right" }) },
  { label: "New Gemini pane", run: () => newPane({ cmd: ["gemini"], split: "right" }) },
  { label: "New browser pane…", key: "Ctrl ⇧ B", run: () => newBrowser() },
  { label: "New workspace", key: "Ctrl ⇧ T", run: () => newWorkspace() },
  { label: "New workspace with Claude Code", run: () => newWorkspace(["claude"]) },
  { label: "Jump to the pane that needs you", key: "Ctrl ⇧ U", run: jumpToAttention },
  { label: "Rename workspace…", run: () => activeWs() && renameWorkspace(activeWs()) },
  { label: "Rename pane…", run: () => { const w = activeWs(); const p = w && paneById(w.focus); const n = p && prompt("Rename pane", p.display); if (n) call("pane.rename", { pane: p.id, name: n }); } },
  { label: "Close pane", key: "Ctrl ⇧ W", run: () => { const w = activeWs(); w && w.focus && call("pane.close", { pane: w.focus }); } },
  { label: "Toggle sidebar", key: "Ctrl ⇧ S", run: () => { sideHidden = !sideHidden; $("#app").classList.toggle("no-side", sideHidden); } },
  { label: "Cache: optimize requests without breakpoints", run: () => call("cache.config", { mode: "optimize" }).then(() => toast("Cache", "Optimize mode on for every pane")) },
  { label: "Cache: observe only", run: () => call("cache.config", { mode: "observe" }).then(() => toast("Cache", "Observe mode")) },
  { label: "Cache: keep-alive on", run: () => call("cache.config", { keepalive: true }).then(() => toast("Cache", "Keep-alive on: idle panes keep their cache warm")) },
  { label: "Cache: keep-alive off", run: () => call("cache.config", { keepalive: false }).then(() => toast("Cache", "Keep-alive off")) },
  { label: "Quit ymux", run: () => { if (confirm("Quit ymux and close every pane?")) send({ t: "call", id: callId++, method: "app.quit", params: {} }); } },
];
let palSel = 0;
let palItems = [];
function openPalette() {
  $("#palette").classList.remove("hidden");
  const input = $("#palette-input");
  input.value = "";
  palSel = 0;
  renderPalette();
  setTimeout(() => input.focus(), 0);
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
    if (/^(https?:\/\/|localhost|127\.0\.0\.1)/i.test(q)) palItems.unshift({ label: `Open ${q} in a browser pane`, run: () => newBrowser(q) });
    palItems.push({ label: `Run "${q}" in a new pane`, run: () => newPane({ cmd: q.match(/(?:[^\s"']+|"[^"]*"|'[^']*')+/g).map((s) => s.replace(/^["']|["']$/g, "")), split: "right" }) });
  }
  palSel = Math.min(palSel, Math.max(0, palItems.length - 1));
  $("#palette-list").replaceChildren(...palItems.map((c, i) => h("div", { class: `pal-item${i === palSel ? " sel" : ""}`, onmousedown: (e) => { e.preventDefault(); closePalette(); c.run(); } }, c.label, c.key ? h("span", { class: "k kbd" }, c.key) : null)));
}
$("#palette-input").addEventListener("input", () => { palSel = 0; renderPalette(); });
$("#palette-input").addEventListener("keydown", (e) => {
  if (e.key === "Escape") return closePalette();
  if (e.key === "ArrowDown") { palSel = Math.min(palSel + 1, palItems.length - 1); renderPalette(); e.preventDefault(); }
  if (e.key === "ArrowUp") { palSel = Math.max(palSel - 1, 0); renderPalette(); e.preventDefault(); }
  if (e.key === "Enter") { const c = palItems[palSel]; closePalette(); c && c.run(); }
});
$("#palette").addEventListener("mousedown", (e) => { if (e.target.id === "palette") closePalette(); });

// ---------------------------------------------------------------- buttons
$("#btn-palette").onclick = openPalette;
$("#btn-new-ws").onclick = () => newWorkspace();
for (const b of document.querySelectorAll("[data-act]")) {
  b.onclick = () => ({ "new-term": () => newPane({ split: "right" }), "new-claude": () => newPane({ cmd: ["claude"], split: "right" }), "new-browser": () => newBrowser() })[b.dataset.act]();
}
window.addEventListener("resize", () => { for (const t of terms.values()) scheduleFit(t); });

connect();
