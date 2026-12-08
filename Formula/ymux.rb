# Homebrew formula for YMUX. Updated by CI on every release (scripts/update_formula.py).
#   brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
#   brew install ymux
class Ymux < Formula
  desc "Terminal multiplexer for Claude Code, Codex and any agent CLI"
  homepage "https://ymux.site"
  version "0.3.0"
  license "MIT"

  on_macos do
    url "https://github.com/AwaisSDev/Ymux/releases/download/v0.3.0/ymux-macos"
    sha256 "5b095dbc39532a99a9b339bd7b2e5e25391f3e8950e03f7d6b3b38b23d8533d7"
  end

  on_linux do
    on_intel do
      url "https://github.com/AwaisSDev/Ymux/releases/download/v0.3.0/ymux-linux"
      sha256 "c4371b431d9cfb7a976f4530c5779cd6f5e14bb79809a63435f08bc7a83f7807"
    end
  end

  def install
    bin.install Dir["ymux-*"].first => "ymux"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ymux --version")
  end
end
