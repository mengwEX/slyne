#!/usr/bin/env bash
set -euo pipefail
cli=$1 desktop=$2 app_version=$3 out=$4
# Debian-only revision: allow a package-runtime fix to upgrade an installed app version.
version="${app_version}-1"
assets="$(cd "$(dirname "${BASH_SOURCE[0]}")/../desktop/assets" && pwd)"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/icons/hicolor/scalable/apps" "$(dirname "$out")"
install -m 755 "$cli" "$root/usr/bin/relay-rs"
install -m 755 "$desktop" "$root/usr/bin/relay-rs-desktop"
install -m 644 "$assets/relay-mark.svg" "$root/usr/share/icons/hicolor/scalable/apps/io.github.mengwex.relay-rs.svg"
cat > "$root/usr/share/applications/io.github.mengwex.relay-rs.desktop" <<ENTRY
[Desktop Entry]
Name=Slyne
Comment=Manage proxy sources, exit nodes and routing rules
Exec=/usr/bin/relay-rs-desktop
Icon=io.github.mengwex.relay-rs
Terminal=false
Type=Application
Categories=Network;
ENTRY
cat > "$root/DEBIAN/control" <<CONTROL
Package: relay-rs
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: Meng Wang <mengw.ex@gmail.com>
Section: net
Priority: optional
Depends: libc6 (>= 2.35), libxkbcommon0, libxkbcommon-x11-0, libvulkan1
Homepage: https://github.com/mengwEX/slyne
Description: Slyne desktop and CLI for local proxy routing
 Native window and agent-friendly command line.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out"
