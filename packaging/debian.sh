#!/usr/bin/env bash
set -euo pipefail
bin=$1
version=$2
out=$3
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
arch=$(dpkg --print-architecture)
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$(dirname "$out")"
install -m 755 "$bin" "$root/usr/bin/relay-rs"
cat > "$root/DEBIAN/control" <<CONTROL
Package: relay-rs
Version: $version
Architecture: $arch
Maintainer: Meng Wang <mengw.ex@gmail.com>
Section: net
Priority: optional
Depends: libc6 (>= 2.35)
Homepage: https://github.com/mengwEX/relay-rs
Description: Direct-by-default proxy launcher for development tools
 Configure a separately installed Mihomo
 core and a subscription or manual node before using the loopback listener.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out"
