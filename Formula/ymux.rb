# Homebrew formula for YMUX. Updated by CI on every release (scripts/update_formula.py).
#   brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
#   brew install ymux
class Ymux < Formula
  desc "Terminal multiplexer for Claude Code, Codex and any agent CLI"
  homepage "https://ymux.site"
  version "1.0.0"
  license "MIT"

  on_macos do
    url "https://github.com/AwaisSDev/Ymux/releases/download/v1.0.0/ymux-macos"
    sha256 "c4106787a3cdeafae5fb2d619ce0d1cef109d9200cca3199bf04a25fe17be6fd"
  end

  on_linux do
    on_intel do
      url "https://github.com/AwaisSDev/Ymux/releases/download/v1.0.0/ymux-linux"
      sha256 "29c2842893eb227b8b05df507fd012ad92f3642e64ef1fa590d97fb20f83c51a"
    end
  end

  def install
    bin.install Dir["ymux-*"].first => "ymux"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ymux --version")
  end
end
