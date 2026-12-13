#!/bin/bash
# Builds, signs, notarizes, and packages the birchfeed CLI for distribution.
#
#   ./Scripts/release.sh <version>        e.g. ./Scripts/release.sh 0.2.0
#
# birchfeed is a Rust binary. This produces one universal binary for Apple
# silicon and Intel, the same way chapterize does.
#
# Requirements:
#   - rustup with both macOS targets (the script adds them if missing).
#   - A "Developer ID Application" certificate in the login keychain.
#   - Notarization credentials: the App Store Connect API key env vars from
#     ChapterPod's fastlane/.env (ASC_KEY_ID, ASC_ISSUER_ID, ASC_KEY_PATH)
#     are used automatically when that file exists; otherwise a keychain
#     profile named by NOTARY_PROFILE (default "birchfeed-notary").
#
# Output: build/birchfeed-<version>.zip, notarized and ready to attach to a
# GitHub release. Prints the sha256 for the Homebrew formula. Linux installs
# build from the tagged source tarball instead (see packaging/birchfeed.rb).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:?Usage: ./Scripts/release.sh <version>}"
NOTARY_PROFILE="${NOTARY_PROFILE:-birchfeed-notary}"
ENV_FILE="${ENV_FILE:-$HOME/Apps/ChapterPod/fastlane/.env}"
ZIP_PATH="build/birchfeed-${VERSION}.zip"
STAGE="build/stage"

# Homebrew's rustup is keg-only, so cargo is not on PATH by default.
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

if [[ -f "$ENV_FILE" ]]; then
  set -a
  source "$ENV_FILE"
  set +a
fi

CRATE_VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [[ "$CRATE_VERSION" != "$VERSION" ]]; then
  echo "Cargo.toml says $CRATE_VERSION but you asked for $VERSION. Bump it first." >&2
  exit 1
fi

echo "Running tests..."
cargo test --quiet

echo "Building birchfeed ${VERSION} (release, universal)..."
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --target "$target"
done

rm -rf "$STAGE"
mkdir -p "$STAGE"
BIN="$STAGE/birchfeed"
lipo -create -output "$BIN" \
  target/aarch64-apple-darwin/release/birchfeed \
  target/x86_64-apple-darwin/release/birchfeed
lipo -info "$BIN"

BUILT_VERSION=$("$BIN" --version)
if [[ "$BUILT_VERSION" != "$VERSION" ]]; then
  echo "Built binary reports ${BUILT_VERSION}, expected ${VERSION}." >&2
  exit 1
fi

echo "Signing with Developer ID..."
codesign --force --options runtime --timestamp \
  --sign "Developer ID Application" \
  "$BIN"
codesign --verify --strict "$BIN"

echo "Zipping..."
rm -f "$ZIP_PATH"
cp README.md LICENSE "$STAGE/"
(cd "$STAGE" && ditto -c -k . "../birchfeed-${VERSION}.zip")

echo "Submitting to the Apple notary service (this can take a few minutes)..."
if [[ -n "${ASC_KEY_PATH:-}" ]]; then
  xcrun notarytool submit "$ZIP_PATH" \
    --key "$ASC_KEY_PATH" \
    --key-id "$ASC_KEY_ID" \
    --issuer "$ASC_ISSUER_ID" \
    --wait
else
  xcrun notarytool submit "$ZIP_PATH" \
    --keychain-profile "$NOTARY_PROFILE" \
    --wait
fi

# Command-line tools cannot be stapled (no bundle). Gatekeeper checks the
# ticket online, and Homebrew installs skip quarantine anyway.

SHA256=$(shasum -a 256 "$ZIP_PATH" | awk '{print $1}')
echo ""
echo "Done: $ZIP_PATH"
echo "  sha256: $SHA256"
echo ""
echo "Next steps:"
echo "  1. Create a GitHub release with human-readable notes and attach the zip."
echo "  2. Update Formula/birchfeed.rb in homebrew-tap: the zip's URL and sha256 for"
echo "     macOS, the tag's source tarball URL and sha256 for Linux."
