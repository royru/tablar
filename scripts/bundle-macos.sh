#!/usr/bin/env bash
# Builds and signs target/release/Tablar.app from the Rust workspace.
#
# CODESIGN_IDENTITY  certificate to sign with, as listed by
#                    `security find-identity -v -p codesigning`
#                    (default: "-", an ad-hoc signature for use on this Mac)
set -euo pipefail
cd "$(dirname "$0")/.."

identity=${CODESIGN_IDENTITY:--}
export MACOSX_DEPLOYMENT_TARGET=26.0

# keep the local home and repo paths out of the binary (\x1f separates the flags)
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home"$'\x1f'"--remap-path-prefix=$PWD=/tablar"

cargo build --release --locked -p tablar
version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -I -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="tablar"))')

app=target/release/Tablar.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/tablar "$app/Contents/MacOS/tablar"
cp crates/tablar/assets/icon.icns "$app/Contents/Resources/icon.icns"
# the layered icon has light and dark colors; icon.icns is for whatever cannot read it
actool_output=$(xcrun actool crates/tablar/assets/Tablar.icon --compile "$app/Contents/Resources" \
    --app-icon Tablar --output-partial-info-plist "$PWD/target/release/icon-info.plist" \
    --platform macosx --minimum-deployment-target "$MACOSX_DEPLOYMENT_TARGET" --errors --warnings) ||
    { echo "$actool_output" >&2; exit 1; }
rm -f "$app/Contents/Resources/Tablar.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Tablar</string>
  <key>CFBundleDisplayName</key><string>Tablar</string>
  <key>CFBundleIdentifier</key><string>ch.royru.tablar</string>
  <key>CFBundleExecutable</key><string>tablar</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundleIconName</key><string>Tablar</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>$(sed -n 's/^Copyright (c)/©/p' LICENSE). MIT License.</string>
</dict>
</plist>
PLIST

# notarization requires the hardened runtime and a secure timestamp
sign=(codesign --force --options runtime --sign "$identity")
[[ "$identity" == "-" ]] || sign+=(--timestamp)
"${sign[@]}" "$app"
codesign --verify --strict "$app"

echo "built $app ($version, signed with: $identity)"
