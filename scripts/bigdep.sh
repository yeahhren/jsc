#!/usr/bin/env bash
set -u
target="${1:-x86_64-pc-windows-msvc}"
profile="${PROFILE:-release}"
root="$(cd "$(dirname "$0")/.." && pwd)"
ext=""
case "$target" in *windows*) ext=".exe";; esac
overture="${OVERTURE:-$root/target/$target/$profile/overture$ext}"
node="${NODE:-node}"
work="${BIGDEP_DIR:-${TMPDIR:-/tmp}/overture-bigdep}"
modules="${BIGDEP_MODULES:-600}"
max_mb="${BIGDEP_MAX_MB:-}"
max_s="${BIGDEP_MAX_S:-}"

"$node" "$root/tests/bigdep/gen.mjs" "$work" "$modules" >/dev/null || { echo "FAIL generate"; exit 1; }
expected="$(cd "$work" && "$node" main.js 2>&1)"
exe="$work/app$ext"
rm -f "$exe"
start=$(date +%s%N)
if ! (cd "$work" && "$overture" build main.js -o "$exe" -q); then echo "FAIL build"; exit 1; fi
end=$(date +%s%N)
[ -f "$exe" ] || { echo "FAIL no executable"; exit 1; }
ms=$(( (end - start) / 1000000 ))
bytes=$(wc -c < "$exe")
mb=$(( bytes / 1048576 ))
got="$(cd "$work" && "$exe" 2>&1)"
status=0
if [ "$got" != "$expected" ]; then
  echo "FAIL output differs"
  diff <(echo "$expected") <(echo "$got") | head -20
  status=1
fi
echo "bigdep modules=$modules build_ms=$ms exe_bytes=$bytes"
if [ -n "$max_mb" ] && [ "$mb" -ge "$max_mb" ]; then echo "FAIL exe ${mb} MiB >= ${max_mb} MiB"; status=1; fi
if [ -n "$max_s" ] && [ "$ms" -ge $(( max_s * 1000 )) ]; then echo "FAIL build ${ms} ms >= ${max_s} s"; status=1; fi
rm -f "$exe"
[ $status -eq 0 ] && echo "ok"
exit $status
