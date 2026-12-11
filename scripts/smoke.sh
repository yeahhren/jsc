#!/usr/bin/env bash
set -uo pipefail
target="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
profile="${PROFILE:-release}"
bin="target/$target/$profile/overture"
case "$target" in *windows*) bin="$bin.exe"; ext=.exe;; *) ext=;; esac
tmp="$PWD/target/smoke-tmp"
rm -rf "$tmp"
mkdir -p "$tmp"
fail=0
for src in tests/smoke/*.ts tests/smoke/*.tsx tests/smoke/*.js; do
  name="${src%.*}"
  expected="$name.expected"
  case " ${SMOKE_SKIP:-} " in *" $(basename "$src") "*) echo "skip       $src"; continue;; esac
  [ -f "$expected" ] || continue
  lines=$(wc -l < "$expected")
  "$bin" run "$src" 2>&1 | tr -d '\r' | head -n "$lines" > "$tmp/run.out"
  if ! diff -u "$expected" "$tmp/run.out"; then echo "FAIL run   $src"; fail=1; else echo "ok   run   $src"; fi
  exe="$tmp/$(basename "$name")$ext"
  case "$src:$target" in tests/smoke/stack.js:x86_64-pc-windows-msvc) ;; tests/smoke/stack.js:*) echo "skip build $src (native stack walking is Windows x64 only)"; continue;; esac
  if "$bin" build "$src" -o "$exe" > "$tmp/build.log" 2>&1; then
    "$exe" 2>&1 | tr -d '\r' | head -n "$lines" > "$tmp/exe.out"
    if ! diff -u "$expected" "$tmp/exe.out"; then echo "FAIL build $src"; fail=1; else echo "ok   build $src"; fi
  else
    cat "$tmp/build.log"; echo "FAIL build $src (compile)"; fail=1
  fi
done
aot="$tmp/aot$ext"
if "$bin" build tests/smoke/eval_strings.js --aot -o "$aot" > "$tmp/aot.log" 2>&1; then
  "$aot" 2>&1 | tr -d '\r' | head -n 2 > "$tmp/aot.out"
  msg='EvalError: code generation from strings is not linked into this build'
  printf '%s\n%s\n' "$msg" "$msg" > "$tmp/aot.expected"
  if ! diff -u "$tmp/aot.expected" "$tmp/aot.out"; then echo "FAIL aot eval"; fail=1; else echo "ok   aot eval"; fi
  if [ "$(wc -c < "$aot")" -gt 12000000 ]; then echo "FAIL aot size $(wc -c < "$aot")"; fail=1; else echo "ok   aot size"; fi
else
  cat "$tmp/aot.log"; echo "FAIL aot build"; fail=1
fi
if "$bin" build tests/smoke/adce.js -O opt.adce=on -o "$tmp/adce$ext" > "$tmp/adce.log" 2>&1 && [ "$("$tmp/adce$ext" | tr -d '')" = "2" ]; then echo "ok   adce"; else cat "$tmp/adce.log"; echo "FAIL adce"; fail=1; fi
if "$bin" build tests/smoke/noopt_frame.js --no-opt -o "$tmp/noopt$ext" > "$tmp/noopt.log" 2>&1 && [ "$("$tmp/noopt$ext" | tr -d '\r')" = "frame 26130" ]; then echo "ok   noopt frame"; else cat "$tmp/noopt.log"; echo "FAIL noopt frame"; fail=1; fi
rm -rf "$tmp"
exit $fail
