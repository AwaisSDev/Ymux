// Tiny client for Upstash Redis over its REST API (what Vercel's
// "Upstash for Redis" integration provides). No dependencies.
const BASE = (process.env.KV_REST_API_URL || process.env.UPSTASH_REDIS_REST_URL || "").replace(/\/$/, "");
const TOKEN = process.env.KV_REST_API_TOKEN || process.env.UPSTASH_REDIS_REST_TOKEN || "";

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

module.exports = { ready, pipe, day, daysBack, KEEP };
