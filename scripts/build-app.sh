#!/bin/sh
# Builds "dist/Claude Tracker.app" and a .dmg of it.
#   scripts/build-app.sh                          this Mac's architecture
#   scripts/build-app.sh x86_64-apple-darwin      Intel
set -eu
cd "$(dirname "$0")/.."

target="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=12.0

cargo build --release --locked --target "$target"

app="dist/Claude Tracker.app"
rm -rf dist
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist/icon.iconset
cp "target/$target/release/claude-tracker" "$app/Contents/MacOS/"

for size in 16 32 128 256 512; do
    sips -z $size $size assets/icon.png --out "dist/icon.iconset/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "dist/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns dist/icon.iconset -o "$app/Contents/Resources/icon.icns"
rm -rf dist/icon.iconset

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Claude Tracker</string>
    <key>CFBundleDisplayName</key><string>Claude Tracker</string>
    <key>CFBundleExecutable</key><string>claude-tracker</string>
    <key>CFBundleIdentifier</key><string>com.claudetracker.app</string>
    <key>CFBundleIconFile</key><string>icon.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>12.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Ad hoc signature: not notarized, same as before.
codesign --force --sign - "$app"

mkdir dist/dmg
cp -R "$app" dist/dmg/
ln -s /Applications dist/dmg/Applications
hdiutil create -quiet -volname "Claude Tracker" -srcfolder dist/dmg -ov -format UDZO \
    "dist/Claude Tracker-$version-${target%%-*}.dmg"
rm -rf dist/dmg

du -sh "$app" dist/*.dmg
