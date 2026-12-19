#!/bin/sh
# Builds "Claude Usage Bar.app" (universal: Apple silicon and Intel) into macos/dist/, plus a zip for a release.
# Needs only the Xcode command-line tools: xcode-select --install
set -eu
cd "$(dirname "$0")"
VERSION="${1:-0.1.0}"
APP="dist/Claude Usage Bar.app"

# One build per architecture, joined with lipo (a two-arch `swift build` needs the full Xcode).
for arch in arm64 x86_64; do
    swift build -c release --triple "$arch-apple-macosx13.0"
done
BIN=".build/ClaudeUsageBar-universal"
lipo -create -output "$BIN" \
    "$(swift build -c release --triple arm64-apple-macosx13.0 --show-bin-path)/ClaudeUsageBar" \
    "$(swift build -c release --triple x86_64-apple-macosx13.0 --show-bin-path)/ClaudeUsageBar"

rm -rf dist
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/ClaudeUsageBar"
sed "s/VERSION/$VERSION/g" Info.plist > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# Ad-hoc signature: not notarized, but macOS needs some signature to run it on Apple silicon
# and for "Launch at login".
codesign --force --sign - --timestamp=none "$APP"

(cd dist && ditto -c -k --keepParent "Claude Usage Bar.app" "ClaudeUsageBar-$VERSION-macos.zip")
echo "Built $APP and dist/ClaudeUsageBar-$VERSION-macos.zip"
