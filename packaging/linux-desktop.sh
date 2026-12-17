#!/usr/bin/env bash
set -euo pipefail
cli=$1 desktop=$2 version=$3 out=$4
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/applications" "$(dirname "$out")"
install -m 755 "$cli" "$root/usr/bin/relay-rs"
install -m 755 "$desktop" "$root/usr/bin/relay-rs-desktop"
cat > "$root/usr/share/applications/io.github.mengwex.relay-rs.desktop" <<ENTRY
[Desktop Entry]
Name=Relay RS
Comment=Manage per-application network routing
Exec=/usr/bin/relay-rs-desktop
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
Depends: libc6 (>= 2.35), libxkbcommon0, libvulkan1
Homepage: https://github.com/mengwEX/relay-rs
Description: Per-application proxy desktop and CLI
 Native window and agent-friendly command line.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out"
