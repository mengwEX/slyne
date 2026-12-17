#!/usr/bin/env bash
set -euo pipefail
bin=$1
version=$2
out=$3
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/usr/local/bin" "$(dirname "$out")"
install -m 755 "$bin" "$root/usr/local/bin/relay-rs"
pkgbuild --root "$root" --identifier io.github.mengwex.relay-rs --version "$version" \
  --install-location / "$out"
