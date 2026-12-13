# Copy of the formula in mattbirchler/homebrew-tap. On release: run
# Scripts/release.sh, attach the zip to the GitHub release, then update the
# version, both URLs, and both sha256 values here and in the tap.
class Birchfeed < Formula
  desc "The Birchfeed News Stream in your terminal"
  homepage "https://github.com/mattbirchler/birchfeed-cli"
  version "0.2.0"
  license "MIT"

  # macOS gets the signed, notarized universal binary from the release. Linux
  # builds from the tagged source, so one formula still serves both.
  on_macos do
    url "https://github.com/mattbirchler/birchfeed-cli/releases/download/v0.2.0/birchfeed-0.2.0.zip"
    sha256 "99d6ea8bb0652e8cb501500af973f68b46818924dab1ac5a5858930c96af906a"
  end

  on_linux do
    url "https://github.com/mattbirchler/birchfeed-cli/archive/refs/tags/v0.2.0.tar.gz"
    sha256 "3987ad317c583df62fe00ebe8ec9cd2e2cb9d789312a375c1a55d0f99a297e46"
    depends_on "rust" => :build
  end

  def install
    if OS.mac?
      bin.install "birchfeed"
    else
      system "cargo", "install", *std_cargo_args
    end
    bin.install_symlink "birchfeed" => "bf"
  end

  test do
    assert_match "birchfeed", shell_output("#{bin}/birchfeed --help")
    assert_match version.to_s, shell_output("#{bin}/bf --version")
  end
end
