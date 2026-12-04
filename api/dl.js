// GET /api/dl?os=windows|macos|linux: counts a download from the website,
// then sends the visitor to the file on the latest GitHub release.
const { ready, pipe, day, KEEP } = require("./_lib/store");
const FILES = { windows: "ymux.exe", macos: "ymux-macos", linux: "ymux-linux" };
const REL = "https://github.com/AwaisSDev/Ymux/releases/latest";

module.exports = async (req, res) => {
  const os = String((req.query && req.query.os) || "");
  const file = FILES[os];
  if (file && ready()) {
    const d = day();
    try {
      await pipe([["INCR", "dl"], ["INCR", `dl:${os}`], ["INCR", `dl:${d}`], ["EXPIRE", `dl:${d}`, KEEP], ["INCR", `dl:${d}:${os}`], ["EXPIRE", `dl:${d}:${os}`, KEEP]]);
    } catch {}
  }
  res.setHeader("cache-control", "no-store");
  res.writeHead(302, { location: file ? `${REL}/download/${file}` : REL });
  res.end();
};
