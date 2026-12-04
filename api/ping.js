// POST /api/ping: the YMUX app reports that it is running.
// Body: { id: 32 hex chars (random per install), v: "0.1.1", os: "windows"|"macos"|"linux", arch, event: "start"|"heartbeat" }
// Stored as counts only (HyperLogLogs and counters); no IP addresses are kept.
const { ready, pipe, day, KEEP } = require("./_lib/store");
const OS = new Set(["windows", "macos", "linux"]);

module.exports = async (req, res) => {
  res.setHeader("cache-control", "no-store");
  if (req.method !== "POST") return res.status(405).json({ ok: false, error: "POST only" });
  let b = req.body;
  if (typeof b === "string") { try { b = JSON.parse(b); } catch { b = null; } }
  b = b || {};
  const id = String(b.id || "");
  if (!/^[0-9a-f]{32}$/.test(id)) return res.status(400).json({ ok: false, error: "bad id" });
  const os = OS.has(b.os) ? b.os : "other";
  const v = /^\d{1,3}\.\d{1,3}\.\d{1,4}$/.test(String(b.v || "")) ? b.v : "other";
  if (!ready()) return res.status(200).json({ ok: false, error: "store not connected" });
  const now = Date.now(), d = day(), m = d.slice(0, 7);
  try {
    const r = await pipe([
      ["PFADD", "installs", id],
      ["PFADD", `installs:${os}`, id],
      ["ZADD", "live", now, id],
      ["ZREMRANGEBYSCORE", "live", "-inf", now - 86400000],
      ["PFADD", `dau:${d}`, id], ["EXPIRE", `dau:${d}`, KEEP],
      ["PFADD", `dau:${d}:${os}`, id], ["EXPIRE", `dau:${d}:${os}`, KEEP],
      ["PFADD", `mau:${m}`, id], ["EXPIRE", `mau:${m}`, KEEP * 2],
      ["PFADD", `ver:${v}`, id], ["SADD", "versions", v],
      ...(b.event === "start" ? [["INCR", "starts"], ["INCR", `starts:${d}`], ["EXPIRE", `starts:${d}`, KEEP]] : []),
    ]);
    if (r[0] === 1) await pipe([["INCR", `new:${d}`], ["EXPIRE", `new:${d}`, KEEP]]);
    return res.status(200).json({ ok: true });
  } catch (e) {
    return res.status(200).json({ ok: false, error: "store error" });
  }
};
