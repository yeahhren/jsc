#!/usr/bin/env bash
set -euo pipefail
target="$1"
version="$2"
src="$3"
out="$4"
name="overture-$version-$target"
stage="$(mktemp -d)/$name"
mkdir -p "$stage" "$out"
shopt -s nullglob
for f in "$src"/overture "$src"/overture.exe "$src"/*overture_rt.* "$src"/*overture_dynrt*.* "$src"/skia.lib "$src"/skia-bindings.lib "$src"/libskia.a "$src"/libskia-bindings.a; do
  [ -f "$f" ] || continue
  case "$f" in *.pdb|*.d|*.exp) continue;; esac
  cp "$f" "$stage/"
done
[ -f "$stage/overture" ] || [ -f "$stage/overture.exe" ] || { echo "no overture binary in $src" >&2; exit 1; }
chmod +x "$stage"/overture "$stage"/overture.exe 2>/dev/null || true
cp LICENSE* README.md "$stage/" 2>/dev/null || true
printf '%s\n' "$version" > "$stage/VERSION"
tar -C "$(dirname "$stage")" -czf "$out/overture-$target.tar.gz" "$name"
ls -la "$out/overture-$target.tar.gz"
