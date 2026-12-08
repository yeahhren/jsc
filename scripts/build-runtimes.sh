#!/usr/bin/env bash
set -euo pipefail
profile="${1:-release}"
target="${2:-$(rustc -vV | sed -n 's/^host: //p')}"
flag=(--release)
dir=release
if [ "$profile" != "release" ]; then flag=(--profile "$profile"); dir="$profile"; fi
out="target/$target/$dir"
case "$target" in
  *windows*) lib=overture_dynrt.lib; intl=overture_dynrt-intl.lib; lean=overture_dynrt-lean.lib; leanintl=overture_dynrt-lean-intl.lib;;
  *) lib=liboverture_dynrt.a; intl=liboverture_dynrt-intl.a; lean=liboverture_dynrt-lean.a; leanintl=liboverture_dynrt-lean-intl.a;;
esac
# Lean runtimes omit TLS, SQLite, zlib/brotli, password hashing and FFI; the compiler
# links them for programs that never reach those host ops.
cargo build "${flag[@]}" -p overture-dynrt --no-default-features --features intl --target "$target"
cp "$out/$lib" "$out/$leanintl"
cargo build "${flag[@]}" -p overture-dynrt --no-default-features --target "$target"
cp "$out/$lib" "$out/$lean"
cargo build "${flag[@]}" -p overture-dynrt --features intl --target "$target"
cp "$out/$lib" "$out/$intl"
cargo build "${flag[@]}" -p overture-dynrt --target "$target"
cargo build "${flag[@]}" -p overture-rt --target "$target"
