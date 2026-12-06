// Token usage reported by the YMUX app, per install. Pure helpers, so they can be tested
// without a database: cleanUsage() checks a ping's `usage`, usageCommands() turns it into
// Redis commands, and readTotals() reads a stored hash back.
const FIELDS = ["req", "in", "cr", "cw", "out"];
const MONEY = ["cost", "nc"]; // stored in micro-dollars, so they can be HINCRBY'd
const NAME = /^[a-z0-9._-]{1,48}$/;
const DAY = /^\d{4}-\d{2}-\d{2}$/;
const MAXN = 1e15;

const count = (x) => { const n = Math.floor(Number(x)); return Number.isFinite(n) && n >= 0 && n <= MAXN ? n : 0; };
const micros = (x) => { const n = Number(x); return Number.isFinite(n) && n >= 0 && n <= 1e9 ? Math.round(n * 1e6) : 0; };

function cleanTotals(t) {
  if (!t || typeof t !== "object") return null;
  const o = {};
  for (const k of FIELDS) o[k] = count(t[k]);
  for (const k of MONEY) o[k] = micros(t[k]);
  return o;
}

function cleanNames(m) {
  const o = {};
  if (!m || typeof m !== "object" || Array.isArray(m)) return o;
  for (const [k, v] of Object.entries(m).slice(0, 12)) if (NAME.test(k)) o[k] = count(v);
  return o;
}

// The ping's usage, checked; null when it has none or it doesn't make sense.
function cleanUsage(u) {
  if (!u || typeof u !== "object") return null;
  const all = cleanTotals(u.all);
  if (!all) return null;
  const today = cleanTotals(u.today);
  return { all, today, day: DAY.test(String(u.day || "")) ? u.day : null, agents: cleanNames(u.agents), models: cleanNames(u.models) };
}

const tokens = (t) => t.in + t.cr + t.cw + t.out;

// A stored hash (flat [k, v, k, v...] from Upstash, or an object) as numbers.
function readTotals(h) {
  const o = {};
  if (Array.isArray(h)) for (let i = 0; i + 1 < h.length; i += 2) o[h[i]] = h[i + 1];
  else if (h) Object.assign(o, h);
  const t = {};
  for (const k of [...FIELDS, ...MONEY]) t[k] = Number(o[k]) || 0;
  let agents = {}, models = {};
  try { agents = JSON.parse(o.agents || "{}"); } catch {}
  try { models = JSON.parse(o.models || "{}"); } catch {}
  return { t, agents, models, os: o.os || "", v: o.v || "", first: Number(o.first) || 0, last: Number(o.last) || 0 };
}

// Commands that store this install's new totals and add what grew since its last ping to the
// global counters. A total that went down (the history was cleared) adds nothing and becomes
// the new starting point.
function usageCommands(id, u, oldHash, { os, v, now, d, KEEP = 86400 * 400 }) {
  const old = readTotals(oldHash);
  const cmds = [];
  const inc = (key, field, by) => { if (by > 0) cmds.push(["HINCRBY", key, field, by]); };
  for (const k of [...FIELDS, ...MONEY]) {
    const delta = Math.max(0, u.all[k] - old.t[k]);
    inc("usage", k, delta);
    inc(`usage:${d}`, k, delta);
  }
  cmds.push(["EXPIRE", `usage:${d}`, KEEP]);
  for (const [kind, now_, before] of [["agents", u.agents, old.agents], ["models", u.models, old.models]]) {
    for (const [n, tok] of Object.entries(now_)) inc(`usage:${kind}`, n, Math.max(0, tok - (Number(before[n]) || 0)));
  }
  const h = ["HSET", `u:${id}`];
  for (const k of [...FIELDS, ...MONEY]) h.push(k, String(u.all[k]));
  h.push("agents", JSON.stringify(u.agents), "models", JSON.stringify(u.models), "os", os, "v", v, "last", String(now));
  cmds.push(h);
  cmds.push(["HSETNX", `u:${id}`, "first", String(now)]);
  cmds.push(["ZADD", "users", tokens(u.all), id]);
  if (u.today && u.day) {
    const t = ["HSET", `ud:${id}:${u.day}`];
    for (const k of [...FIELDS, ...MONEY]) t.push(k, String(u.today[k]));
    cmds.push(t, ["EXPIRE", `ud:${id}:${u.day}`, KEEP]);
  }
  return cmds;
}

module.exports = { cleanUsage, usageCommands, readTotals, tokens, FIELDS, MONEY };
