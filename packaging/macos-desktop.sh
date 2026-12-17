#!/usr/bin/env bash
set -euo pipefail
cli=$1 desktop=$2 version=$3 out=$4
assets="$(cd "$(dirname "${BASH_SOURCE[0]}")/../desktop/assets" && pwd)"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
app="$root/Applications/Relay RS.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$root/usr/local/bin" "$(dirname "$out")"
install -m 755 "$cli" "$app/Contents/MacOS/relay-rs"
install -m 755 "$desktop" "$app/Contents/MacOS/relay-rs-desktop"
ln -s '/Applications/Relay RS.app/Contents/MacOS/relay-rs' "$root/usr/local/bin/relay-rs"
install -m 644 "$assets/Relay.icns" "$app/Contents/Resources/Relay.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>io.github.mengwex.relay-rs.desktop</string>
<key>CFBundleExecutable</key><string>relay-rs-desktop</string>
<key>CFBundleIconFile</key><string>Relay.icns</string>
<key>CFBundleName</key><string>Slyne</string>
<key>CFBundleDisplayName</key><string>Slyne</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app/Contents/MacOS/relay-rs"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
pkgbuild --root "$root" --identifier io.github.mengwex.relay-rs --version "$version" --install-location / "$out"
