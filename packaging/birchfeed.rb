# Draft Homebrew formula. On release: zip bin/ src/ package.json README.md
# LICENSE as birchfeed-<version>.zip, attach it to the GitHub release, fill in
# url + sha256, and copy this file to mattbirchler/homebrew-tap/Formula/.
class Birchfeed < Formula
  desc "The Birchfeed News Stream in your terminal"
  homepage "https://github.com/mattbirchler/birchfeed-cli"
  url "https://github.com/mattbirchler/birchfeed-cli/releases/download/v0.1.0/birchfeed-0.1.0.zip"
  sha256 "REPLACE_ON_RELEASE"
  license "MIT"

  # Runs TypeScript directly via Node's native type stripping, which needs 26.
  # No :macos dependency: the token falls back to a 0600 config file and the
  # clipboard to OSC 52 / wl-copy / xclip, so Linux is fully supported.
  depends_on "node"

  def install
    libexec.install "bin", "src", "package.json", "README.md", "LICENSE"

    # Point at Homebrew's node explicitly rather than relying on the shebang,
    # so an older node earlier in PATH cannot break the install.
    %w[birchfeed bf].each do |name|
      (bin/name).write <<~SH
        #!/bin/bash
        exec "#{formula_opt_bin("node")}/node" "#{libexec}/bin/birchfeed.ts" "$@"
      SH
      chmod 0755, bin/name
    end
  end

  test do
    assert_match "birchfeed", shell_output("#{bin}/birchfeed --help")
    assert_match version.to_s, shell_output("#{bin}/bf --version")
  end
end
