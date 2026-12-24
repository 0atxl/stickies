#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
    echo "Build this prototype on an Apple Silicon Mac." >&2
    exit 1
fi

export MACOSX_DEPLOYMENT_TARGET=15.0
export CARGO_TARGET_DIR="$PWD/target"
export CARGO_PROFILE_DEV_DEBUG=0
pkg-config --modversion gtk4 libadwaita-1 pango
cargo +stable build --locked --example macos-prototype --config 'profile.dev.package.stickies.opt-level=2'

out="$CARGO_TARGET_DIR/macos"
app="$out/Stickies Edge Prototype.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources/Fonts"
cp examples/macos-prototype/Info.plist "$contents/"
cp "$CARGO_TARGET_DIR/debug/examples/macos-prototype" "$contents/MacOS/"
cp assets/fonts/*.ttf assets/fonts/*-LICENSE.txt "$contents/Resources/Fonts/"
cp LICENSE examples/macos-prototype/README.md "$contents/Resources/"
otool -L "$contents/MacOS/macos-prototype"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" "$out/stickies-macos-prototype-arm64.zip"
