param([string]$Profile = "release", [string]$Target = "x86_64-pc-windows-msvc")

$ErrorActionPreference = "Stop"
$flag = if ($Profile -eq "release") { @("--release") } else { @("--profile", $Profile) }
$dir = if ($Profile -eq "dev") { "debug" } else { $Profile }
$out = Join-Path "target" (Join-Path $Target $dir)
$windows = $Target -like "*windows*"
$lib = if ($windows) { "overture_dynrt.lib" } else { "liboverture_dynrt.a" }
$intl = if ($windows) { "overture_dynrt-intl.lib" } else { "liboverture_dynrt-intl.a" }

cargo build @flag -p overture-dynrt --features intl --target $Target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Copy-Item (Join-Path $out $lib) (Join-Path $out $intl) -Force

cargo build @flag -p overture-dynrt --target $Target
exit $LASTEXITCODE
