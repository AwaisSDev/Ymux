#!/usr/bin/env python3
"""Writes Formula/ymux.rb for the release matching Cargo.toml's version.

Checksums come from the GitHub API (each release file's sha256 digest), so
nothing is downloaded. Run by CI after a release; also works by hand:
  GITHUB_TOKEN=... python3 scripts/update_formula.py
"""
import json, os, re, sys, urllib.request

REPO = os.environ.get("GITHUB_REPOSITORY", "AwaisSDev/Ymux")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

version = re.search(r'(?m)^version\s*=\s*"([^"]+)"', open(os.path.join(ROOT, "Cargo.toml")).read()).group(1)
req = urllib.request.Request(f"https://api.github.com/repos/{REPO}/releases/tags/v{version}", headers={"accept": "application/vnd.github+json"})
if os.environ.get("GITHUB_TOKEN"):
    req.add_header("authorization", "Bearer " + os.environ["GITHUB_TOKEN"])
assets = {a["name"]: (a.get("digest") or "") for a in json.load(urllib.request.urlopen(req))["assets"]}
need = ["ymux-macos", "ymux-linux"]
missing = [n for n in need if not assets.get(n, "").startswith("sha256:")]
if missing:
    sys.exit(f"v{version} has no sha256 yet for: {', '.join(missing)}")
sha = {n: assets[n].split(":", 1)[1] for n in need}
base = f"https://github.com/{REPO}/releases/download/v{version}"

formula = f'''# Homebrew formula for YMUX. Updated by CI on every release (scripts/update_formula.py).
#   brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
#   brew install ymux
class Ymux < Formula
  desc "Terminal multiplexer for Claude Code, Codex and any agent CLI"
  homepage "https://ymux.site"
  version "{version}"
  license "MIT"

  on_macos do
    url "{base}/ymux-macos"
    sha256 "{sha['ymux-macos']}"
  end

  on_linux do
    on_intel do
      url "{base}/ymux-linux"
      sha256 "{sha['ymux-linux']}"
    end
  end

  def install
    bin.install Dir["ymux-*"].first => "ymux"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/ymux --version")
  end
end
'''
path = os.path.join(ROOT, "Formula", "ymux.rb")
old = open(path).read() if os.path.exists(path) else ""
if old != formula:
    open(path, "w").write(formula)
    print(f"Formula/ymux.rb now points at v{version}")
else:
    print(f"Formula/ymux.rb already at v{version}")
