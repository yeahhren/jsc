#!/usr/bin/env bash
set -euo pipefail
profile="${1:-release}"
target="${2:-$(rustc -vV | sed -n 's/^host: //p')}"
flag=(--release)
dir=release
if [ "$profile" != "release" ]; then flag=(--profile "$profile"); dir="$profile"; fi
out="target/$target/$dir"
case "$target" in *windows*) lib=overture_dynrt.lib; intl=overture_dynrt-intl.lib;; *) lib=liboverture_dynrt.a; intl=liboverture_dynrt-intl.a;; esac
cargo build "${flag[@]}" -p overture-dynrt --features intl --target "$target"
cp "$out/$lib" "$out/$intl"
cargo build "${flag[@]}" -p overture-dynrt --target "$target"
cargo build "${flag[@]}" -p overture-rt --target "$target"
