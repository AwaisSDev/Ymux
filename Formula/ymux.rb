# Homebrew formula for YMUX. Updated by CI on every release (scripts/update_formula.py).
#   brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
#   brew install ymux
class Ymux < Formula
  desc "Terminal multiplexer for Claude Code, Codex and any agent CLI"
  homepage "https://ymux.site"
  version "0.2.0"
  license "MIT"

  on_macos do
    url "https://github.com/AwaisSDev/Ymux/releases/download/v0.2.0/ymux-macos"
    sha256 "fcd82323c3ef21123b82e1c8605accd83a280a4a7c57bbc05855b6654a2b7dcb"
  end

  on_linux do
    on_intel do
      url "https://github.com/AwaisSDev/Ymux/releases/download/v0.2.0/ymux-linux"
      sha256 "df0b2fcd79ca29ec7ad13b1e7e7e180946427a8b15fcad845cf4e18d83b010b3"
    end
  end

  def install
    bin.install Dir["ymux-*"].first => "ymux"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ymux --version")
  end
end
