// GET /api/health: is the stats database reachable? No numbers, no secrets.
const { ready, pipe, storeHints, storeFrom } = require("./_lib/store");

module.exports = async (req, res) => {
  res.setHeader("cache-control", "no-store");
  if (!ready()) return res.status(200).json({ store: false, reason: "no database settings found", seen: storeHints() });
  try {
    const [pong] = await pipe([["PING"]]);
    return res.status(200).json({ store: pong === "PONG", using: storeFrom() });
  } catch (e) {
    return res.status(200).json({ store: false, using: storeFrom(), reason: String(e.message || e) });
  }
};
