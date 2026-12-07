param([string[]]$Names = @("fib","loop","collatz","sieve","objects","methods","closures","strings","arrays","nbody"))
$profile = if ($env:JSC_PROFILE) { $env:JSC_PROFILE } else { "release" }
$jsc = "target/x86_64-pc-windows-msvc/$profile/jsc.exe"
$tmp = Join-Path $env:TEMP "jscbench"
New-Item -ItemType Directory -Force $tmp | Out-Null
"{0,-10} {1,10} {2,10} {3,10}" -f "bench", "jsc", "bun", "node"
foreach ($n in $Names) {
  $src = "bench/js/$n.js"
  & $jsc build $src -o "$tmp/$n" | Out-Null
  $row = @()
  foreach ($cmd in @({ & "$tmp/$n.exe" }, { bun $src }, { node $src })) {
    $out = (& $cmd) | Select-Object -Last 1
    $row += [string]($out -split " ")[-1]
  }
  "{0,-10} {1,10} {2,10} {3,10}" -f $n, $row[0], $row[1], $row[2]
}
