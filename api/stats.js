// GET /api/stats with "Authorization: Bearer <pass>" (env var `pass`, or `PASS`): everything /admin shows.
// GET /api/stats?user=<install id>: that install's token usage, for /admin's detail view.
const crypto = require("crypto");
const { ready, pipe, day, daysBack, storeHints, storeFrom } = require("./_lib/store");
const { readTotals, tokens } = require("./_lib/usage");
const OSES = ["windows", "macos", "linux"];
const REPO = "AwaisSDev/Ymux";

const same = (a, b) => crypto.timingSafeEqual(crypto.createHash("sha256").update(String(a)).digest(), crypto.createHash("sha256").update(String(b)).digest());
const n = (x) => Number(x) || 0;

async function github() {
  const headers = { accept: "application/vnd.github+json", "user-agent": "ymux-site" };
  if (process.env.GITHUB_TOKEN) headers.authorization = "Bearer " + process.env.GITHUB_TOKEN;
  const r = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=30`, { headers });
  if (!r.ok) throw new Error("GitHub answered " + r.status);
  const rel = await r.json();
  const repo = await fetch(`https://api.github.com/repos/${REPO}`, { headers }).then((x) => (x.ok ? x.json() : {}));
  return {
    stars: repo.stargazers_count || 0, forks: repo.forks_count || 0,
    releases: rel.map((x) => ({ tag: x.tag_name, nightly: x.tag_name === "nightly", published: x.published_at, assets: x.assets.map((a) => ({ name: a.name, downloads: a.download_count })) })),
  };
}

module.exports = async (req, res) => {
  res.setHeader("cache-control", "no-store");
  res.setHeader("x-robots-tag", "noindex");
  const pass = process.env.pass || process.env.PASS;
  if (!pass) return res.status(503).json({ error: "Set the pass environment variable in Vercel, then redeploy." });
  const ipKey = "fail:" + crypto.createHash("sha256").update(String(req.headers["x-forwarded-for"] || "").split(",")[0]).digest("hex").slice(0, 16);
  const given = String(req.headers.authorization || "").replace(/^Bearer\s+/i, "");
  if (ready()) {
    const [fails] = await pipe([["GET", ipKey]]).catch(() => [0]);
    if (n(fails) >= 20) return res.status(429).json({ error: "Too many wrong passwords. Try again in 15 minutes." });
  }
  if (!given || !same(given, pass)) {
    if (ready()) await pipe([["INCR", ipKey], ["EXPIRE", ipKey, 900]]).catch(() => {});
    return res.status(401).json({ error: "Wrong password." });
  }

  // GitHub numbers, cached for 10 minutes so the API's rate limit is never hit.
  let gh = null, ghError = null;
  try {
    if (ready()) { const [c] = await pipe([["GET", "cache:github"]]); if (c) gh = JSON.parse(c); }
    if (!gh) { gh = await github(); if (ready()) await pipe([["SET", "cache:github", JSON.stringify(gh), "EX", 600]]); }
  } catch (e) { ghError = String(e.message || e); }

  const out = { store: ready(), storeFrom: storeFrom(), github: gh, githubError: ghError, generated: new Date().toISOString() };
  if (!ready()) { out.storeHints = storeHints(); return res.status(200).json(out); }
  try { await pipe([["PING"]]); } catch (e) { out.store = false; out.storeError = String(e.message || e); return res.status(200).json(out); }

  const days = daysBack(30), today = day(), month = today.slice(0, 7);

  // One install's usage: its totals and its last 30 days (by its own local day).
  const user = String((req.query && req.query.user) || "");
  if (user) {
    if (!/^[0-9a-f]{32}$/.test(user)) return res.status(400).json({ error: "bad id" });
    const r = await pipe([["HGETALL", `u:${user}`], ...days.map((d) => ["HGETALL", `ud:${user}:${d}`])]);
    if (!r[0] || (Array.isArray(r[0]) && !r[0].length)) return res.status(404).json({ error: "No usage from that install." });
    const u = readTotals(r[0]);
    return res.status(200).json({ ...out, user: { id: user, ...u, days: days.map((d, k) => ({ day: d, ...readTotals(r[k + 1]).t })) } });
  }
  const prev = new Date(); prev.setUTCDate(1); prev.setUTCMonth(prev.getUTCMonth() - 1);
  const lastMonth = prev.toISOString().slice(0, 7);
  const now = Date.now();
  const cmds = [
    ["ZCOUNT", "live", now - 45 * 60000, "+inf"],
    ["PFCOUNT", "installs"], ...OSES.map((o) => ["PFCOUNT", `installs:${o}`]),
    ["PFCOUNT", ...daysBack(7).map((d) => `dau:${d}`)],
    ["PFCOUNT", `mau:${month}`], ["PFCOUNT", `mau:${lastMonth}`],
    ["GET", "dl"], ...OSES.map((o) => ["GET", `dl:${o}`]),
    ["GET", "starts"], ["SMEMBERS", "versions"],
    ...OSES.map((o) => ["PFCOUNT", `dau:${today}:${o}`]),
    ...days.flatMap((d) => [["PFCOUNT", `dau:${d}`], ["GET", `dl:${d}`], ["GET", `new:${d}`]]),
  ];
  const r = await pipe(cmds);
  let i = 0;
  const take = () => r[i++];
  out.activeNow = n(take());
  out.installs = n(take());
  out.installsByOs = Object.fromEntries(OSES.map((o) => [o, n(take())]));
  out.weekly = n(take());
  out.monthly = n(take());
  out.lastMonth = n(take());
  out.siteDownloads = n(take());
  out.siteDownloadsByOs = Object.fromEntries(OSES.map((o) => [o, n(take())]));
  out.starts = n(take());
  const versions = take() || [];
  out.todayByOs = Object.fromEntries(OSES.map((o) => [o, n(take())]));
  out.days = days.map((d) => ({ day: d, active: n(take()), downloads: n(take()), newInstalls: n(take()) }));
  out.today = out.days[out.days.length - 1].active;
  // Token usage: totals, per day, by agent and model, and the installs that use the most.
  const ur = await pipe([
    ["HGETALL", "usage"], ["HGETALL", "usage:agents"], ["HGETALL", "usage:models"], ["ZCARD", "users"],
    ["ZREVRANGE", "users", 0, 199, "WITHSCORES"],
    ...days.map((d) => ["HGETALL", `usage:${d}`]),
  ]);
  const pairs = (h) => { const o = {}; if (Array.isArray(h)) for (let k = 0; k + 1 < h.length; k += 2) o[h[k]] = n(h[k + 1]); else Object.assign(o, h || {}); return o; };
  const top = ur[4] || [];
  const ids = []; for (let k = 0; k < top.length; k += 2) ids.push(top[k]);
  const users = ids.length ? await pipe(ids.map((id) => ["HGETALL", `u:${id}`])) : [];
  out.usage = {
    total: readTotals(ur[0]).t,
    agents: pairs(ur[1]), models: pairs(ur[2]),
    installs: n(ur[3]),
    days: days.map((d, k) => ({ day: d, ...readTotals(ur[5 + k]).t })),
    users: ids.map((id, k) => { const u = readTotals(users[k]); return { id, os: u.os, v: u.v, first: u.first, last: u.last, ...u.t, tokens: tokens(u.t), agents: u.agents }; }),
  };
  if (versions.length) {
    const vr = await pipe(versions.map((v) => ["PFCOUNT", `ver:${v}`]));
    out.versions = versions.map((v, k) => ({ version: v, installs: n(vr[k]) })).sort((a, b) => b.installs - a.installs);
  } else out.versions = [];
  return res.status(200).json(out);
};
