#!/usr/bin/env bash
set -euo pipefail
target="$1"
version="$2"
src="$3"
out="$4"
core="$(printf '%s' "$version" | sed 's/-.*//')"
root="$(mktemp -d)/root"
scripts="$(mktemp -d)"
mkdir -p "$root/usr/local/lib/overture" "$root/usr/local/bin" "$out"
shopt -s nullglob
for f in "$src"/overture "$src"/liboverture_*.a "$src"/libskia*.a; do [ -f "$f" ] && cp "$f" "$root/usr/local/lib/overture/"; done
chmod 755 "$root/usr/local/lib/overture/overture"
ln -s ../lib/overture/overture "$root/usr/local/bin/overture"
cat > "$scripts/postinstall" <<'POST'
#!/bin/sh
xattr -dr com.apple.quarantine /usr/local/lib/overture 2>/dev/null || true
exit 0
POST
chmod +x "$scripts/postinstall"
pkgbuild --root "$root" --scripts "$scripts" --identifier dev.overture.cli --version "$core" --install-location / "$out/overture-$target.pkg"
