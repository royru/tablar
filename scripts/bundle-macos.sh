#!/usr/bin/env bash
# Builds target/release/tablar.app (unsigned) from the Rust workspace.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release -p tablar
version=$(cargo metadata --no-deps --format-version 1 | python3 -I -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="tablar"))')

app=target/release/tablar.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/tablar "$app/Contents/MacOS/tablar"
cp crates/tablar/assets/icon.icns "$app/Contents/Resources/icon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>tablar</string>
  <key>CFBundleDisplayName</key><string>tablar</string>
  <key>CFBundleIdentifier</key><string>ch.royru.tablar</string>
  <key>CFBundleExecutable</key><string>tablar</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
echo "built $app"
