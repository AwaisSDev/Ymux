# Homebrew formula for YMUX. Updated by CI on every release (scripts/update_formula.py).
#   brew tap awaissdev/ymux https://github.com/AwaisSDev/Ymux
#   brew install ymux
class Ymux < Formula
  desc "Terminal multiplexer for Claude Code, Codex and any agent CLI"
  homepage "https://ymux.site"
  version "0.1.1"
  license "MIT"

  on_macos do
    url "https://github.com/AwaisSDev/Ymux/releases/download/v0.1.1/ymux-macos"
    sha256 "ce18ec6d72c422d01d024a9bf69709c1710dce1a1f56bf1581b69a5d27fb3aea"
  end

  on_linux do
    on_intel do
      url "https://github.com/AwaisSDev/Ymux/releases/download/v0.1.1/ymux-linux"
      sha256 "7c6dfdb342f68e907931d7f5cd4d9e4340dc87bb7ba6ef5ca38c8cab739c1137"
    end
  end

  def install
    bin.install Dir["ymux-*"].first => "ymux"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ymux --version")
  end
end
