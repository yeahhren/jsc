#!/usr/bin/env bash
set -uo pipefail
target="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
profile="${PROFILE:-release}"
bin="target/$target/$profile/overture"
case "$target" in *windows*) bin="$bin.exe"; ext=.exe;; *) ext=;; esac
tmp="$(mktemp -d)"
fail=0
for src in tests/smoke/*.ts tests/smoke/*.tsx tests/smoke/*.js; do
  name="${src%.*}"
  expected="$name.expected"
  [ -f "$expected" ] || continue
  lines=$(wc -l < "$expected")
  "$bin" run "$src" 2>&1 | tr -d '\r' | head -n "$lines" > "$tmp/run.out"
  if ! diff -u "$expected" "$tmp/run.out"; then echo "FAIL run   $src"; fail=1; else echo "ok   run   $src"; fi
  exe="$tmp/$(basename "$name")$ext"
  if "$bin" build "$src" -o "$exe" > "$tmp/build.log" 2>&1; then
    "$exe" 2>&1 | tr -d '\r' | head -n "$lines" > "$tmp/exe.out"
    if ! diff -u "$expected" "$tmp/exe.out"; then echo "FAIL build $src"; fail=1; else echo "ok   build $src"; fi
  else
    cat "$tmp/build.log"; echo "FAIL build $src (compile)"; fail=1
  fi
done
rm -rf "$tmp"
exit $fail
