// Tiny client for Upstash Redis over its REST API (what Vercel's
// "Upstash for Redis" integration provides). No dependencies.
// Finds the database whatever prefix it was connected with (KV_, STORAGE_, ...):
// any <prefix>REST_API_URL with a matching <prefix>REST_API_TOKEN (read-write,
// not the read-only one), or Upstash's own UPSTASH_REDIS_REST_URL/_TOKEN.
function findStore(env) {
  const pairs = [["KV_REST_API_URL", "KV_REST_API_TOKEN"], ["UPSTASH_REDIS_REST_URL", "UPSTASH_REDIS_REST_TOKEN"]];
  for (const k of Object.keys(env).sort()) {
    const m = k.match(/^(.*)(REST_API_URL|REDIS_REST_URL)$/);
    if (m) pairs.push([k, m[1] + (m[2] === "REST_API_URL" ? "REST_API_TOKEN" : "REDIS_REST_TOKEN")]);
  }
  for (const [u, t] of pairs) if (env[u] && env[t]) return { url: env[u], token: env[t], from: u };
  // Only a connection string (rediss://default:<token>@<host>:6379)? Upstash
  // serves the REST API on the same host, with that password as the token.
  for (const k of Object.keys(env).sort()) {
    const v = String(env[k] || "");
    if (!/^rediss?:\/\//.test(v)) continue;
    try {
      const u = new URL(v);
      if (u.hostname.endsWith("upstash.io") && u.password) return { url: "https://" + u.hostname, token: decodeURIComponent(u.password), from: k };
    } catch {}
  }
  return { url: "", token: "", from: "" };
}
// Names (never values) of settings that look like a database, for /admin's hint.
const storeHints = (env = process.env) => Object.keys(env).filter((k) => /REDIS|UPSTASH|KV_|STORAGE|_REST_API_|^KV/i.test(k)).sort();
const found = findStore(process.env);
const BASE = found.url.replace(/\/$/, "");
const TOKEN = found.token;

const ready = () => Boolean(BASE && TOKEN);

// Runs several commands in one round trip; returns each command's result.
async function pipe(cmds) {
  const r = await fetch(BASE + "/pipeline", {
    method: "POST",
    headers: { authorization: "Bearer " + TOKEN, "content-type": "application/json" },
    body: JSON.stringify(cmds),
  });
  if (!r.ok) throw new Error("store answered " + r.status);
  const out = await r.json();
  return out.map((x) => (x && "result" in x ? x.result : null));
}

const day = (d = new Date()) => d.toISOString().slice(0, 10);
const daysBack = (n) => Array.from({ length: n }, (_, i) => day(new Date(Date.now() - (n - 1 - i) * 86400000)));
const KEEP = 86400 * 400; // per-day keys live a little over a year

module.exports = { ready, pipe, day, daysBack, KEEP, findStore, storeHints, storeFrom: () => found.from };
