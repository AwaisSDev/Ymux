// node --test test/*.test.js  (no dependencies)
const test = require("node:test");
const assert = require("node:assert");
const { cleanUsage, usageCommands, readTotals } = require("../api/_lib/usage");

const ping = (all, extra = {}) => ({ all, today: all, day: "2026-12-06", agents: { claude: 100 }, models: { "claude-opus-5-5": 100 }, ...extra });

test("cleans numbers, money and names", () => {
  const u = cleanUsage(ping({ req: 3, in: 10.7, cr: "900", cw: -5, out: 1e20, cost: 0.1234567, nc: "x" }, { agents: { claude: 5, "Bad Name": 9, "../x": 1 }, day: "today" }));
  assert.deepStrictEqual(u.all, { req: 3, in: 10, cr: 900, cw: 0, out: 0, cost: 123457, nc: 0 });
  assert.deepStrictEqual(u.agents, { claude: 5 });
  assert.strictEqual(u.day, null);
  assert.strictEqual(cleanUsage(null), null);
  assert.strictEqual(cleanUsage({ all: "no" }), null);
});

test("adds only what grew since the last ping", () => {
  const first = cleanUsage(ping({ req: 2, in: 10, cr: 90, cw: 0, out: 5, cost: 1, nc: 3 }));
  const c1 = usageCommands("a".repeat(32), first, [], { os: "linux", v: "0.2.0", now: 1, d: "2026-12-06" });
  assert.ok(c1.some((c) => c.join() === "HINCRBY,usage,cr,90"));
  assert.ok(c1.some((c) => c.join() === "HINCRBY,usage:agents,claude,100"));
  assert.ok(c1.some((c) => c[0] === "ZADD" && c[2] === 105));
  // The stored hash, as Upstash returns it, then a later ping with more usage.
  const stored = c1.find((c) => c[0] === "HSET" && c[1].startsWith("u:")).slice(2);
  const later = cleanUsage(ping({ req: 3, in: 15, cr: 190, cw: 0, out: 7, cost: 1.5, nc: 5 }, { agents: { claude: 150 } }));
  const c2 = usageCommands("a".repeat(32), later, stored, { os: "linux", v: "0.2.0", now: 2, d: "2026-12-06" });
  assert.ok(c2.some((c) => c.join() === "HINCRBY,usage,cr,100"));
  assert.ok(c2.some((c) => c.join() === "HINCRBY,usage,cost,500000"));
  assert.ok(c2.some((c) => c.join() === "HINCRBY,usage:agents,claude,50"));
  assert.ok(!c2.some((c) => c.join().startsWith("HINCRBY,usage:models")), "models did not grow");
  // A history that was cleared adds nothing.
  const reset = cleanUsage(ping({ req: 1, in: 1, cr: 0, cw: 0, out: 1, cost: 0, nc: 0 }));
  const c3 = usageCommands("a".repeat(32), reset, stored, { os: "linux", v: "0.2.0", now: 3, d: "2026-12-06" });
  assert.ok(!c3.some((c) => c[0] === "HINCRBY" && c[1] === "usage"));
  assert.deepStrictEqual(readTotals(stored).t, { req: 2, in: 10, cr: 90, cw: 0, out: 5, cost: 1000000, nc: 3000000 });
});
