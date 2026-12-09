#!/usr/bin/env bash
set -euo pipefail
target="$1"
version="$2"
src="$3"
out="$4"
case "$target" in
  x86_64-*) arch=amd64;;
  aarch64-*) arch=arm64;;
  *) echo "unsupported target $target" >&2; exit 1;;
esac
deb_version="$(printf '%s' "$version" | sed 's/-/~/')"
root="$(mktemp -d)/pkg"
mkdir -p "$root/DEBIAN" "$root/usr/lib/overture" "$root/usr/bin" "$out"
shopt -s nullglob
for f in "$src"/overture "$src"/liboverture_*.a "$src"/libskia*.a; do [ -f "$f" ] && cp "$f" "$root/usr/lib/overture/"; done
chmod 755 "$root/usr/lib/overture/overture"
ln -s ../lib/overture/overture "$root/usr/bin/overture"
cat > "$root/DEBIAN/control" <<CTRL
Package: overture
Version: $deb_version
Section: devel
Priority: optional
Architecture: $arch
Maintainer: Overture <noreply@users.noreply.github.com>
Depends: libc6, clang | gcc
Description: Ahead-of-time JavaScript and TypeScript compiler and runtime
 Compiles JavaScript and TypeScript to native executables.
CTRL
dpkg-deb --build --root-owner-group "$root" "$out/overture-$target.deb"
