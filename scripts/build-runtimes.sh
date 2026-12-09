#!/usr/bin/env bash
set -euo pipefail
profile="${1:-release}"
target="${2:-$(rustc -vV | sed -n 's/^host: //p')}"
want="${3:-all}"
flag=(--release)
dir=release
if [ "$profile" != "release" ]; then flag=(--profile "$profile"); dir="$profile"; fi
out="target/$target/$dir"
case "$target" in
  *windows*) lib=overture_dynrt.lib; intl=overture_dynrt-intl.lib; lean=overture_dynrt-lean.lib; leanintl=overture_dynrt-lean-intl.lib;;
  *) lib=liboverture_dynrt.a; intl=liboverture_dynrt-intl.a; lean=liboverture_dynrt-lean.a; leanintl=liboverture_dynrt-lean-intl.a;;
esac

wanted() {
  case " ${want//,/ } " in *" all "*|*" $1 "*) return 0;; esac
  return 1
}

variant() {
  local name="$1" dest="$2"
  shift 2
  wanted "$name" || return 0
  cargo build "${flag[@]}" -p overture-dynrt "$@" --target "$target"
  if [ "$dest" != "$lib" ]; then cp "$out/$lib" "$out/$dest"; fi
}

variant lean-intl "$leanintl" --no-default-features --features intl
variant lean "$lean" --no-default-features
variant intl "$intl" --features intl
variant full "$lib"
if ! wanted full; then rm -f "$out/$lib"; fi
if wanted rt; then cargo build "${flag[@]}" -p overture-rt --target "$target"; fi
