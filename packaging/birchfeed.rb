# Draft Homebrew formula. On release: tag vX.Y.Z, fill in the url for that
# tag's source tarball and its sha256, and copy this file to
# mattbirchler/homebrew-tap/Formula/.
class Birchfeed < Formula
  desc "The Birchfeed News Stream in your terminal"
  homepage "https://github.com/mattbirchler/birchfeed-cli"
  url "https://github.com/mattbirchler/birchfeed-cli/archive/refs/tags/vX.Y.Z.tar.gz"
  sha256 "FILL_IN_ON_RELEASE"
  license "MIT"

  # Built from source so one formula serves macOS and Linux alike. No :macos
  # dependency: the token falls back to a 0600 config file and the clipboard
  # to OSC 52 / wl-copy / xclip, so Linux is fully supported.
  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args
    bin.install_symlink "birchfeed" => "bf"
  end

  test do
    assert_match "birchfeed", shell_output("#{bin}/birchfeed --help")
    assert_match version.to_s, shell_output("#{bin}/bf --version")
  end
end
